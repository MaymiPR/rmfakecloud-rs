//! SQLite database (`DATADIR/rmfakecloud.db`) for everything that is not part of the tablet's sync data:
//! activity history, sent emails, shares, paired devices and the archive index.
//!
//! The sync data itself (blobs, profiles) stays in files, in the layout the tablet protocol and the
//! Go server use, so the data directory remains interchangeable.

use anyhow::Result;
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use std::path::Path;
use crate::sync::Mutex;

/// A page found by search: document, page number, typed text, handwriting.
pub type FoundPage = (String, i64, String, Option<String>);

pub struct Db {
    conn: Mutex<Connection>,
}

/// Schema steps; a database at `user_version` n has the first n applied.
const MIGRATIONS: &[&str] = &[
    "CREATE TABLE events (id INTEGER PRIMARY KEY AUTOINCREMENT, at TEXT NOT NULL, uid TEXT NOT NULL, kind TEXT NOT NULL, data TEXT NOT NULL);
     CREATE INDEX events_uid ON events(uid, id);
     CREATE TABLE emails (id INTEGER PRIMARY KEY AUTOINCREMENT, at TEXT NOT NULL, uid TEXT NOT NULL, recipients TEXT NOT NULL, subject TEXT NOT NULL, attachments TEXT NOT NULL, ok INTEGER NOT NULL, error TEXT NOT NULL);
     CREATE INDEX emails_uid ON emails(uid, id);
     CREATE TABLE shares (id INTEGER PRIMARY KEY AUTOINCREMENT, at TEXT NOT NULL, owner TEXT NOT NULL, doc_id TEXT NOT NULL, doc_name TEXT NOT NULL, target TEXT NOT NULL, new_doc_id TEXT NOT NULL);
     CREATE TABLE devices (uid TEXT NOT NULL, device_id TEXT NOT NULL, description TEXT NOT NULL, paired_at TEXT NOT NULL, last_seen TEXT NOT NULL, PRIMARY KEY (uid, device_id));
     CREATE TABLE archive (uid TEXT NOT NULL, doc_id TEXT NOT NULL, name TEXT NOT NULL, doc_type TEXT NOT NULL, archived_at TEXT NOT NULL, size INTEGER NOT NULL, PRIMARY KEY (uid, doc_id));",
    // a name the owner gives a device; what the device calls itself stays in `description`
    "ALTER TABLE devices ADD COLUMN name TEXT NOT NULL DEFAULT ''",
    // the text of every page, for search: typed text, and the handwriting MyScript read (NULL: not read)
    "CREATE TABLE page_text (uid TEXT NOT NULL, doc_id TEXT NOT NULL, page_id TEXT NOT NULL, page_no INTEGER NOT NULL, hash TEXT NOT NULL, typed TEXT NOT NULL, handwriting TEXT, PRIMARY KEY (uid, doc_id, page_id));
     CREATE TABLE doc_index (uid TEXT NOT NULL, doc_id TEXT NOT NULL, mark TEXT NOT NULL, PRIMARY KEY (uid, doc_id));",
    // pages sent to MyScript for search, per month ("2026-12")
    "CREATE TABLE recognition_use (month TEXT PRIMARY KEY, pages INTEGER NOT NULL)",
    // for the tablet's own search: the words read with the strokes of each (json), the page's authors (json), and
    // the account's generation when the page last changed, counted per account
    "ALTER TABLE page_text ADD COLUMN words TEXT;
     ALTER TABLE page_text ADD COLUMN authors TEXT NOT NULL DEFAULT '{}';
     ALTER TABLE page_text ADD COLUMN gen INTEGER NOT NULL DEFAULT 0;
     CREATE TABLE search_gen (uid TEXT PRIMARY KEY, gen INTEGER NOT NULL)",
    // the typed text of a page for the tablet's search (json)
    "ALTER TABLE page_text ADD COLUMN digital TEXT",
    // each account's own key, which stays through a rename and goes with the account: what a tablet's backups are
    // kept for
    "CREATE TABLE accounts (uid TEXT PRIMARY KEY, key TEXT NOT NULL UNIQUE)",
];

/// A page for the tablet's search: handwritten words json, typed words json, authors json.
pub type SearchPage = (Option<String>, Option<String>, String);

/// What is kept of a page: the hash it was read from, its handwriting, its words for the tablet's search.
pub type KnownPage = (String, Option<String>, Option<String>);

fn now() -> String {
    crate::util::now_rfc3339nano()
}

impl Db {
    /// Opens (or makes) the database; it and its journal files are readable by the server alone (0600).
    pub fn open(path: &Path) -> Result<Db> {
        let db = Self::init(Connection::open(path)?)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mut name = path.as_os_str().to_owned();
            for side in ["", "-wal", "-shm"] {
                name.push(side);
                let file = std::path::PathBuf::from(&name);
                if file.exists() {
                    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600))?;
                }
                name = path.as_os_str().to_owned();
            }
        }
        Ok(db)
    }

    #[cfg(test)]
    pub fn memory() -> Db {
        Self::init(Connection::open_in_memory().unwrap()).unwrap()
    }

    fn init(conn: Connection) -> Result<Db> {
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "busy_timeout", 5000)?;
        let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        for (i, step) in MIGRATIONS.iter().enumerate().skip(usize::try_from(version).unwrap_or(0)) {
            conn.execute_batch(&format!("BEGIN; {step}; PRAGMA user_version = {}; COMMIT;", i + 1))?;
        }
        Ok(Db { conn: Mutex::new(conn) })
    }

    fn rows(&self, sql: &str, args: &[&dyn rusqlite::ToSql], map: impl Fn(&rusqlite::Row) -> rusqlite::Result<Value>) -> Result<Vec<Value>> {
        crate::sync::off_worker(|| {
            let conn = self.conn.lock();
            let mut stmt = conn.prepare(sql)?;
            let out = stmt.query_map(args, |r| map(r))?.collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(out)
        })
    }

    // ---- events

    pub fn add_event(&self, uid: &str, kind: &str, data: &Value) -> Result<(i64, String)> {
        crate::sync::off_worker(|| {
            let at = now();
            let conn = self.conn.lock();
            conn.execute("INSERT INTO events (at, uid, kind, data) VALUES (?1, ?2, ?3, ?4)", params![at, uid, kind, data.to_string()])?;
            let id = conn.last_insert_rowid();
            // the history is a convenience, not an audit log: keep the newest 1000 per user
            conn.execute("DELETE FROM events WHERE uid = ?1 AND id <= ?2 - 1000", params![uid, id])?;
            Ok((id, at))
        })
    }

    pub fn events(&self, uid: &str, limit: i64) -> Result<Vec<Value>> {
        self.rows("SELECT id, at, kind, data FROM events WHERE uid = ?1 ORDER BY id DESC LIMIT ?2", &[&uid, &limit], |r| {
            let data: String = r.get(3)?;
            Ok(json!({"id": r.get::<_, i64>(0)?, "at": r.get::<_, String>(1)?, "kind": r.get::<_, String>(2)?, "data": serde_json::from_str::<Value>(&data).unwrap_or(Value::Null)}))
        })
    }

    // ---- emails

    pub fn add_email(&self, uid: &str, recipients: &[String], subject: &str, attachments: &[String], error: Option<&str>) -> Result<()> {
        crate::sync::off_worker(|| {
            self.conn.lock().execute(
                "INSERT INTO emails (at, uid, recipients, subject, attachments, ok, error) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![now(), uid, json!(recipients).to_string(), subject, json!(attachments).to_string(), error.is_none(), error.unwrap_or("")],
            )?;
            Ok(())
        })
    }

    pub fn emails(&self, uid: &str, limit: i64) -> Result<Vec<Value>> {
        self.rows("SELECT id, at, recipients, subject, attachments, ok, error FROM emails WHERE uid = ?1 ORDER BY id DESC LIMIT ?2", &[&uid, &limit], |r| {
            let list = |s: String| serde_json::from_str::<Value>(&s).unwrap_or(json!([]));
            Ok(json!({"id": r.get::<_, i64>(0)?, "at": r.get::<_, String>(1)?, "to": list(r.get(2)?), "subject": r.get::<_, String>(3)?,
                "attachments": list(r.get(4)?), "ok": r.get::<_, bool>(5)?, "error": r.get::<_, String>(6)?}))
        })
    }

    // ---- shares

    pub fn add_share(&self, owner: &str, doc_id: &str, doc_name: &str, target: &str, new_doc_id: &str) -> Result<()> {
        crate::sync::off_worker(|| {
            self.conn.lock().execute("INSERT INTO shares (at, owner, doc_id, doc_name, target, new_doc_id) VALUES (?1, ?2, ?3, ?4, ?5, ?6)", params![now(), owner, doc_id, doc_name, target, new_doc_id])?;
            Ok(())
        })
    }

    /// Shares the user sent or received, newest first.
    pub fn shares(&self, uid: &str, limit: i64) -> Result<Vec<Value>> {
        self.rows("SELECT at, owner, doc_name, target FROM shares WHERE owner = ?1 OR target = ?1 ORDER BY id DESC LIMIT ?2", &[&uid, &limit], |r| {
            Ok(json!({"at": r.get::<_, String>(0)?, "from": r.get::<_, String>(1)?, "name": r.get::<_, String>(2)?, "to": r.get::<_, String>(3)?}))
        })
    }

    // ---- devices

    pub fn device_paired(&self, uid: &str, device_id: &str, description: &str) -> Result<()> {
        crate::sync::off_worker(|| {
            let at = now();
            self.conn.lock().execute(
                "INSERT INTO devices (uid, device_id, description, paired_at, last_seen) VALUES (?1, ?2, ?3, ?4, ?4)
                 ON CONFLICT (uid, device_id) DO UPDATE SET description = ?3, paired_at = ?4, last_seen = ?4",
                params![uid, device_id, description, at],
            )?;
            Ok(())
        })
    }

    /// Records activity of a device; devices paired before the database existed are added on the way.
    pub fn device_seen(&self, uid: &str, device_id: &str, description: &str) -> Result<()> {
        crate::sync::off_worker(|| {
            let at = now();
            self.conn.lock().execute(
                "INSERT INTO devices (uid, device_id, description, paired_at, last_seen) VALUES (?1, ?2, ?3, '', ?4)
                 ON CONFLICT (uid, device_id) DO UPDATE SET last_seen = ?4",
                params![uid, device_id, description, at],
            )?;
            Ok(())
        })
    }

    /// Records activity of a device that has its record; one unpaired stays away.
    pub fn device_active(&self, uid: &str, device_id: &str, _description: &str) -> Result<()> {
        crate::sync::off_worker(|| {
            self.conn.lock().execute("UPDATE devices SET last_seen = ?3 WHERE uid = ?1 AND device_id = ?2", params![uid, device_id, now()])?;
            Ok(())
        })
    }

    /// `description` is the name to show (the owner's, or else the device's own), `model` what the
    /// device calls itself.
    pub fn devices(&self, uid: &str) -> Result<Vec<Value>> {
        self.rows("SELECT device_id, description, paired_at, last_seen, name FROM devices WHERE uid = ?1 ORDER BY last_seen DESC", &[&uid], |r| {
            let (model, name): (String, String) = (r.get(1)?, r.get(4)?);
            let shown = if name.is_empty() { model.clone() } else { name.clone() };
            Ok(json!({"id": r.get::<_, String>(0)?, "description": shown, "model": model, "named": !name.is_empty(), "pairedAt": r.get::<_, String>(2)?, "lastSeen": r.get::<_, String>(3)?}))
        })
    }

    /// The account's own key: made the first time it is asked for, kept through a rename, gone with the account, so
    /// that a new account under a name used before has another.
    pub fn account_key(&self, uid: &str) -> Result<String> {
        crate::sync::off_worker(|| {
            if uid.is_empty() {
                anyhow::bail!("no account");
            }
            let conn = self.conn.lock();
            let mut bytes = [0u8; 16];
            rand::RngCore::fill_bytes(&mut rand::rngs::OsRng, &mut bytes);
            let fresh: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
            conn.execute("INSERT OR IGNORE INTO accounts (uid, key) VALUES (?1, ?2)", params![uid, fresh])?;
            Ok(conn.query_row("SELECT key FROM accounts WHERE uid = ?1", params![uid], |r| r.get(0))?)
        })
    }

    /// Gives a device a name; an empty name returns to the device's own.
    pub fn rename_device(&self, uid: &str, device_id: &str, name: &str) -> Result<bool> {
        crate::sync::off_worker(|| {
            Ok(self.conn.lock().execute("UPDATE devices SET name = ?3 WHERE uid = ?1 AND device_id = ?2", params![uid, device_id, name])? > 0)
        })
    }

    /// Whether the account has a record of the device: it paired it, or the device synced before pairing was recorded.
    pub fn has_device(&self, uid: &str, device_id: &str) -> Result<bool> {
        crate::sync::off_worker(|| {
            Ok(self.conn.lock().query_row("SELECT COUNT(*) FROM devices WHERE uid = ?1 AND device_id = ?2", params![uid, device_id], |r| r.get::<_, i64>(0))? > 0)
        })
    }

    pub fn remove_device(&self, uid: &str, device_id: &str) -> Result<bool> {
        crate::sync::off_worker(|| {
            Ok(self.conn.lock().execute("DELETE FROM devices WHERE uid = ?1 AND device_id = ?2", params![uid, device_id])? > 0)
        })
    }

    // ---- archive index

    pub fn archive_add(&self, uid: &str, doc_id: &str, name: &str, doc_type: &str, size: i64) -> Result<()> {
        crate::sync::off_worker(|| {
            self.conn.lock().execute("INSERT OR REPLACE INTO archive (uid, doc_id, name, doc_type, archived_at, size) VALUES (?1, ?2, ?3, ?4, ?5, ?6)", params![uid, doc_id, name, doc_type, now(), size])?;
            Ok(())
        })
    }

    pub fn archive_list(&self, uid: &str) -> Result<Vec<Value>> {
        self.rows("SELECT doc_id, name, doc_type, archived_at, size FROM archive WHERE uid = ?1 ORDER BY archived_at DESC", &[&uid], |r| {
            Ok(json!({"id": r.get::<_, String>(0)?, "name": r.get::<_, String>(1)?, "type": r.get::<_, String>(2)?, "archivedAt": r.get::<_, String>(3)?, "size": r.get::<_, i64>(4)?}))
        })
    }

    pub fn archive_remove(&self, uid: &str, doc_id: &str) -> Result<bool> {
        crate::sync::off_worker(|| {
            Ok(self.conn.lock().execute("DELETE FROM archive WHERE uid = ?1 AND doc_id = ?2", params![uid, doc_id])? > 0)
        })
    }

    // ---- the text of pages, for search

    /// What a document's pages were last read from (see `search`).
    pub fn doc_indexed(&self, uid: &str, doc_id: &str) -> Result<Option<String>> {
        crate::sync::off_worker(|| {
            let conn = self.conn.lock();
            let mut stmt = conn.prepare("SELECT mark FROM doc_index WHERE uid = ?1 AND doc_id = ?2")?;
            let mut rows = stmt.query(params![uid, doc_id])?;
            Ok(match rows.next()? {
                Some(r) => Some(r.get(0)?),
                None => None,
            })
        })
    }

    pub fn set_doc_indexed(&self, uid: &str, doc_id: &str, mark: &str) -> Result<()> {
        crate::sync::off_worker(|| {
            self.conn.lock().execute("INSERT OR REPLACE INTO doc_index (uid, doc_id, mark) VALUES (?1, ?2, ?3)", params![uid, doc_id, mark])?;
            Ok(())
        })
    }

    /// page id -> (hash of the page it was read from, the handwriting read from it, its words for the tablet)
    pub fn page_hashes(&self, uid: &str, doc_id: &str) -> Result<std::collections::HashMap<String, KnownPage>> {
        crate::sync::off_worker(|| {
            let conn = self.conn.lock();
            let mut stmt = conn.prepare("SELECT page_id, hash, handwriting, words FROM page_text WHERE uid = ?1 AND doc_id = ?2")?;
            let rows = stmt.query_map(params![uid, doc_id], |r| Ok((r.get::<_, String>(0)?, (r.get::<_, String>(1)?, r.get(2)?, r.get(3)?))))?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        })
    }

    /// Keeps the text of a page. When what the tablet's search sees of it changes, the page gets the account's next
    /// generation, so the tablet fetches it again.
    #[allow(clippy::too_many_arguments)]
    pub fn put_page_text(&self, uid: &str, doc_id: &str, page_id: &str, page_no: i64, hash: &str, typed: &str, handwriting: Option<&str>, words: Option<&str>, digital: Option<&str>, authors: &str) -> Result<()> {
        crate::sync::off_worker(|| {
            let conn = self.conn.lock();
            type Old = (String, Option<String>, Option<String>, Option<String>, i64);
            let old: Option<Old> = conn
                .query_row("SELECT typed, handwriting, words, digital, gen FROM page_text WHERE uid = ?1 AND doc_id = ?2 AND page_id = ?3", params![uid, doc_id, page_id], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
                })
                .optional()?;
            let gen = match old {
                Some((t, h, w, d, g)) if t == typed && h.as_deref() == handwriting && w.as_deref() == words && d.as_deref() == digital && g > 0 => g,
                _ => {
                    conn.execute("INSERT INTO search_gen (uid, gen) VALUES (?1, 1) ON CONFLICT(uid) DO UPDATE SET gen = gen + 1", params![uid])?;
                    conn.query_row("SELECT gen FROM search_gen WHERE uid = ?1", params![uid], |r| r.get(0))?
                }
            };
            conn.execute(
                "INSERT OR REPLACE INTO page_text (uid, doc_id, page_id, page_no, hash, typed, handwriting, words, digital, authors, gen) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                params![uid, doc_id, page_id, page_no, hash, typed, handwriting, words, digital, authors, gen],
            )?;
            Ok(())
        })
    }

    /// The account's latest generation of search text.
    pub fn search_generation(&self, uid: &str) -> Result<i64> {
        crate::sync::off_worker(|| {
            Ok(self.conn.lock().query_row("SELECT gen FROM search_gen WHERE uid = ?1", params![uid], |r| r.get(0)).optional()?.unwrap_or(0))
        })
    }

    /// Pages that changed after generation `after` and hold something to search: (document, page, generation).
    pub fn search_changes(&self, uid: &str, after: i64, limit: i64) -> Result<Vec<(String, String, i64)>> {
        crate::sync::off_worker(|| {
            let conn = self.conn.lock();
            let mut stmt = conn.prepare(
                "SELECT doc_id, page_id, gen FROM page_text WHERE uid = ?1 AND gen > ?2 AND ((words IS NOT NULL AND words != '') OR digital IS NOT NULL) ORDER BY gen LIMIT ?3",
            )?;
            let rows = stmt.query_map(params![uid, after, limit], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        })
    }

    /// What the tablet's search gets of a page: (handwritten words json, typed words json, authors json).
    pub fn search_page(&self, uid: &str, doc_id: &str, page_id: &str) -> Result<Option<SearchPage>> {
        Ok(self
            .conn
            .lock()
            .query_row("SELECT words, digital, authors FROM page_text WHERE uid = ?1 AND doc_id = ?2 AND page_id = ?3", params![uid, doc_id, page_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .optional()?)
    }

    /// Forgets the pages of a document that are not in `keep`.
    pub fn drop_pages_except(&self, uid: &str, doc_id: &str, keep: &std::collections::HashSet<String>) -> Result<()> {
        crate::sync::off_worker(|| {
            let have: Vec<String> = self.page_hashes(uid, doc_id)?.into_keys().collect();
            let conn = self.conn.lock();
            for p in have.iter().filter(|p| !keep.contains(*p)) {
                conn.execute("DELETE FROM page_text WHERE uid = ?1 AND doc_id = ?2 AND page_id = ?3", params![uid, doc_id, p])?;
            }
            Ok(())
        })
    }

    /// Forgets the text of documents that are gone.
    pub fn drop_docs_except(&self, uid: &str, keep: &std::collections::HashSet<String>) -> Result<()> {
        crate::sync::off_worker(|| {
            let conn = self.conn.lock();
            let docs: Vec<String> = {
                let mut stmt = conn.prepare("SELECT DISTINCT doc_id FROM page_text WHERE uid = ?1 UNION SELECT doc_id FROM doc_index WHERE uid = ?1")?;
                let rows = stmt.query_map(params![uid], |r| r.get(0))?;
                rows.collect::<rusqlite::Result<_>>()?
            };
            for d in docs.iter().filter(|d| !keep.contains(*d)) {
                conn.execute("DELETE FROM page_text WHERE uid = ?1 AND doc_id = ?2", params![uid, d])?;
                conn.execute("DELETE FROM doc_index WHERE uid = ?1 AND doc_id = ?2", params![uid, d])?;
            }
            Ok(())
        })
    }

    /// Pages whose text holds `needle` (lower case).
    pub fn find_text(&self, uid: &str, needle: &str) -> Result<Vec<FoundPage>> {
        crate::sync::off_worker(|| {
            let pattern = format!("%{}%", needle.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"));
            let conn = self.conn.lock();
            let mut stmt = conn.prepare(
                "SELECT doc_id, page_no, typed, handwriting FROM page_text WHERE uid = ?1 AND (lower(typed) LIKE ?2 ESCAPE '\\' OR lower(handwriting) LIKE ?2 ESCAPE '\\') ORDER BY doc_id, page_no LIMIT 500",
            )?;
            let rows = stmt.query_map(params![uid, pattern], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        })
    }

    /// Pages sent to MyScript for search in `month` ("2026-12").
    pub fn recognition_used(&self, month: &str) -> Result<i64> {
        crate::sync::off_worker(|| {
            let conn = self.conn.lock();
            let mut stmt = conn.prepare("SELECT pages FROM recognition_use WHERE month = ?1")?;
            let mut rows = stmt.query(params![month])?;
            Ok(match rows.next()? {
                Some(r) => r.get(0)?,
                None => 0,
            })
        })
    }

    pub fn add_recognition_use(&self, month: &str, pages: i64) -> Result<()> {
        crate::sync::off_worker(|| {
            self.conn.lock().execute(
                "INSERT INTO recognition_use (month, pages) VALUES (?1, ?2) ON CONFLICT(month) DO UPDATE SET pages = pages + ?2",
                params![month, pages],
            )?;
            Ok(())
        })
    }

    /// History and paired devices follow an account to its new name.
    pub fn rename_user(&self, old: &str, new: &str) -> Result<()> {
        crate::sync::off_worker(|| {
            let conn = self.conn.lock();
            for table in ["events", "emails", "archive", "devices", "page_text", "doc_index", "search_gen", "accounts"] {
                conn.execute(&format!("UPDATE {table} SET uid = ?2 WHERE uid = ?1"), params![old, new])?;
            }
            conn.execute("UPDATE shares SET owner = ?2 WHERE owner = ?1", params![old, new])?;
            conn.execute("UPDATE shares SET target = ?2 WHERE target = ?1", params![old, new])?;
            Ok(())
        })
    }

    /// Everything stored about a user goes with the user.
    pub fn remove_user(&self, uid: &str) -> Result<()> {
        crate::sync::off_worker(|| {
            let conn = self.conn.lock();
            for table in ["events", "emails", "devices", "archive", "page_text", "doc_index", "search_gen", "accounts"] {
                conn.execute(&format!("DELETE FROM {table} WHERE uid = ?1"), params![uid])?;
            }
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn the_database_is_the_servers_alone() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("rmfakecloud.db");
        Db::open(&path).unwrap().add_event("u", "k", &json!({})).unwrap();
        for side in ["rmfakecloud.db", "rmfakecloud.db-wal", "rmfakecloud.db-shm"] {
            let file = dir.path().join(side);
            if file.exists() {
                assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600, "{side}");
            }
        }
    }

    #[test]
    fn migrations_are_applied_once() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("x.db");
        Db::open(&path).unwrap().add_event("u", "k", &json!({})).unwrap();
        let db = Db::open(&path).unwrap();
        assert_eq!(db.events("u", 10).unwrap().len(), 1);
    }

    #[test]
    fn events_are_per_user_and_capped() {
        let db = Db::memory();
        for i in 0..1005 {
            db.add_event("u", "doc.uploaded", &json!({"n": i})).unwrap();
        }
        db.add_event("other", "x", &json!({})).unwrap();
        let ev = db.events("u", 5000).unwrap();
        assert_eq!(ev.len(), 1000);
        assert_eq!(ev[0]["data"]["n"], 1004);
        assert_eq!(db.events("other", 10).unwrap().len(), 1);
    }

    /// An account's key stays through a rename and goes with the account: a new account under a name used before
    /// gets another.
    #[test]
    fn an_accounts_key_follows_it_and_is_never_handed_on() {
        let db = Db::memory();
        let key = db.account_key("alice").unwrap();
        assert_eq!(key.len(), 32);
        assert_eq!(db.account_key("alice").unwrap(), key, "asked again: the same");
        assert_ne!(db.account_key("bob").unwrap(), key);
        db.rename_user("alice", "carol").unwrap();
        assert_eq!(db.account_key("carol").unwrap(), key, "renamed: the same key");
        assert_ne!(db.account_key("alice").unwrap(), key, "the old name, taken anew, has another");
        db.remove_user("carol").unwrap();
        assert_ne!(db.account_key("carol").unwrap(), key, "a new account under a deleted name has another");
        assert!(db.account_key("").is_err());
    }

    #[test]
    fn emails_devices_shares_archive() {
        let db = Db::memory();
        db.add_email("u", &["a@b.c".into()], "hi", &["x.pdf".into()], None).unwrap();
        db.add_email("u", &["a@b.c".into()], "again", &[], Some("refused")).unwrap();
        let mails = db.emails("u", 10).unwrap();
        assert_eq!((mails[0]["ok"].as_bool(), mails[0]["error"].as_str()), (Some(false), Some("refused")));
        assert_eq!(mails[1]["to"][0], "a@b.c");

        db.device_seen("u", "old-tablet", "remarkable").unwrap();
        db.device_paired("u", "tab", "remarkable").unwrap();
        db.device_seen("u", "tab", "remarkable").unwrap();
        let devs = db.devices("u").unwrap();
        assert_eq!(devs.len(), 2);
        assert_eq!(devs.iter().find(|d| d["id"] == "old-tablet").unwrap()["pairedAt"], "");
        // a name given by the owner is shown, survives pairing again, and can be taken back
        assert!(db.rename_device("u", "tab", "Kitchen tablet").unwrap() && !db.rename_device("u", "nope", "x").unwrap());
        db.device_paired("u", "tab", "remarkable").unwrap();
        let tab = db.devices("u").unwrap().into_iter().find(|d| d["id"] == "tab").unwrap();
        assert_eq!((tab["description"].as_str(), tab["named"].as_bool()), (Some("Kitchen tablet"), Some(true)));
        db.rename_device("u", "tab", "").unwrap();
        let tab = db.devices("u").unwrap().into_iter().find(|d| d["id"] == "tab").unwrap();
        assert_eq!(tab["description"], tab["model"]);
        assert!(db.remove_device("u", "tab").unwrap() && !db.remove_device("u", "tab").unwrap());

        db.add_share("alice", "d1", "Paper", "bob", "d2").unwrap();
        assert_eq!(db.shares("bob", 10).unwrap()[0]["from"], "alice");
        assert_eq!(db.shares("alice", 10).unwrap().len(), 1);
        assert!(db.shares("carol", 10).unwrap().is_empty());

        db.archive_add("u", "d1", "Paper", "pdf", 10).unwrap();
        assert_eq!(db.archive_list("u").unwrap()[0]["name"], "Paper");
        assert!(db.archive_list("other").unwrap().is_empty());
        assert!(db.archive_remove("u", "d1").unwrap());
        db.remove_user("u").unwrap();
        assert!(db.emails("u", 10).unwrap().is_empty() && db.devices("u").unwrap().is_empty());
        // a renamed account keeps its history and its devices
        db.add_email("old", &["a@b.c".into()], "kept", &[], None).unwrap();
        db.device_paired("old", "tab", "remarkable").unwrap();
        db.rename_user("old", "new").unwrap();
        assert_eq!(db.emails("new", 10).unwrap().len(), 1);
        assert!(db.emails("old", 10).unwrap().is_empty() && db.devices("new").unwrap().len() == 1 && db.devices("old").unwrap().is_empty());
    }
}
