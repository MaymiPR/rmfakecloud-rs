//! One user's integration: a port of the rmObsidian Server's pass (rmobsidian_server.py). Each pass reads the
//! settings, carries out what was asked for, sends notes, keeps notebooks that were switched to editing in step,
//! brings handwriting back, imports notebooks and sends edits of their page notes, then settles conflicts and
//! removals and writes the status file. The flows live in `notebooks` (reMarkable to vault) and `notes` (vault to
//! reMarkable).

use super::account::{Account, Listing};
use super::livesync::Settings as Link;
use super::state::*;
use super::vault::{Entry, Vault};
use anyhow::{anyhow, Result};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;

pub const VERSION: &str = concat!("rmfakecloud-rs ", env!("CARGO_PKG_VERSION"));
pub const EDIT_TAG: &str = "Edit";
pub const SEND_ROOT: &str = "Obsidian";
pub const ARCHIVE: &str = "Obsidian/Archive";
pub const VAULT_TRASH: &str = "reMarkable/Trash";
/// Where what the reMarkable sends to the vault arrives: "Send by email" to the vault address.
pub const INBOX: &str = "Inbox/reMarkable";
/// The one folder that holds the page images of the notes [`Engine::save_pages_to_inbox`] makes. The reMarkable's
/// Import files does not list it.
pub const ATTACHMENTS: &str = "Inbox/reMarkable/attachments";

/// The vault folder that holds [`INBOX`]: what the reMarkable sends to the vault. It is never sent back.
pub fn in_inbox(path: &str) -> bool {
    let top = INBOX.split('/').next().unwrap_or(INBOX);
    path == top || path.starts_with(&format!("{top}/"))
}
/// Folders on the reMarkable that are never brought into the vault: the notes sent from the vault, and the recipes
/// of rmPaprika (as rmObsidian has it).
pub const EXCLUDED_TOP: [&str; 2] = ["Obsidian", "Kitchen"];
pub const REMOVAL_BRAKE: usize = 5;
const STATUS_EVERY: f64 = 300.0;
const STATUS_LOG_EVERY: f64 = 20.0;
pub const WRITEBACK_SETTLE: f64 = 3.0;
/// The name this integration's records carry in the server's note records.
pub const CLIENT: &str = "obsidian";
pub const SEND_SETTLE: f64 = 10.0;
/// How long a switch asked for from the plugin waits for its note to reach the reMarkable.
pub const SWITCH_WAIT: f64 = 600.0;
pub const FORMAT_DELAY: f64 = 10.0;
pub const OLD_IMAGE_GRACE: f64 = 600.0;

/// A notebook on the reMarkable: id, name, folder, stamp.
pub type NotebookRow = (String, String, String, String);

/// A removal planned in this pass, carried out at its end (or held for an OK when there are many).
#[derive(Clone, Debug)]
pub enum Removal {
    /// a note whose copy was deleted on the reMarkable: kept, no longer sent
    DropNote(String),
    /// a note whose copy was deleted on the reMarkable: deleted too
    DeleteNote(String),
    /// the copy on the reMarkable of a note that is gone
    Copy { rel: String, path: String },
    /// the notes of a notebook deleted on the reMarkable
    NotebookNotes { id: String, dir: String },
    /// a notebook whose notes were deleted in the vault: kept, no longer imported
    DropNotebook(String),
    /// a notebook whose notes were deleted in the vault: deleted too
    DeleteNotebook { id: String, path: String },
    /// a note whose folder is no longer sent: its copy leaves the reMarkable, a notebook goes to Archive
    Unsend(String),
    /// a notebook whose folder is no longer imported: its notes leave the vault
    Unimport { id: String, dir: String },
}

/// What passes remember of vault files between each other, each keyed by the file's revision in the database.
#[derive(Default)]
pub struct Seen {
    /// note -> its hash for sending, with what else the hash depends on
    pub hashes: HashMap<String, NoteHash>,
    /// page note -> (its revision, a digest of the page text it was found in step with)
    pub pages: HashMap<String, (String, u64)>,
    /// the settings file's revision when it was last read
    pub settings: String,
}

pub struct NoteHash {
    pub rev: String,
    pub hash: String,
    pub text_size: String,
    pub paths_gen: u64,
    /// the files the note shows, with their times
    pub used: Vec<(String, i64)>,
}

pub struct Engine {
    pub uid: String,
    pub acc: Account,
    pub vault: Vault,
    /// the vault's files (not deleted), by path
    pub index: BTreeMap<String, Entry>,
    since: String,
    pub settings: Settings,
    pub settings_raw: Value,
    pub settings_from_file: bool,
    /// the settings file was read (or written) since this start. Until then nothing is sent, imported or removed:
    /// what is chosen is not known, and "nothing chosen" would take every note and notebook off the other side
    pub settings_known: bool,
    /// the wait for the settings file was said
    settings_wait_said: bool,
    /// when the reMarkable's menu last asked this server, and for what: for the status file, which the plugin shows
    pub menu: Option<(i64, String)>,
    pub state: State,
    /// the sent notes: one record each in the server's note records
    pub notes: Notes,
    state_path: PathBuf,
    /// the state file as it was last read or written
    state_on_disk: crate::sync::Mutex<Option<Vec<u8>>>,
    /// how often the state file was written
    pub state_writes: std::sync::atomic::AtomicUsize,
    pub state_bytes: std::sync::atomic::AtomicU64,
    /// the files and bytes written up to the last pass's end, for the pass's line in the log
    written_before: (usize, u64),
    /// how many files were read from the vault
    pub vault_reads: std::sync::atomic::AtomicUsize,
    /// counts every change to which files the vault has (not to what they hold): a note's embeds resolve against them
    pub(super) paths_gen: u64,
    /// what was worked out from a vault file at one revision of it, so a pass that finds the revision unchanged
    /// does not read the file again. Kept in memory only.
    pub(super) seen: crate::sync::Mutex<Seen>,
    #[cfg(test)]
    pub read_paths: crate::sync::Mutex<Vec<String>>,
    pub log: VecDeque<String>,
    pub listing: Listing,
    pub rm_folders: Vec<String>,
    plan: Vec<(String, String, Removal)>,
    pub found_conflicts: Vec<(String, String)>,
    status_stable: Option<Value>,
    status_written: f64,
    status_lines: usize,
    pub status: Value,
    pub ok: bool,
    passes: u64,
    /// switches the plugin asked for of notes that are not on the reMarkable yet: request id -> when first seen
    switch_waits: std::collections::HashMap<String, f64>,
    /// files in the requests folder that are not requests: said once each, and left alone
    not_requests: BTreeSet<String>,
}

/// `[\\/:*?"<>|#^\[\]]` become "-", spaces and dots at the ends go.
/// The document a page image the reMarkable sent belongs to: its name without the extension and a " - page N".
pub fn document_of_page(file: &str) -> String {
    let base = base_of(&file.replace('\\', "/")).to_string();
    let stem = base.rsplit_once('.').map(|(s, _)| s.to_string()).unwrap_or(base);
    let lower = stem.to_ascii_lowercase();
    let cut = lower.rfind(" page ").filter(|i| lower[i + 6..].trim().chars().all(|c| c.is_ascii_digit()) && !lower[i + 6..].trim().is_empty());
    let name = match cut {
        Some(i) => stem[..i].trim_end().trim_end_matches(['-', '_', ',']).trim_end().to_string(),
        None => stem,
    };
    if name.is_empty() { "reMarkable pages".into() } else { name }
}

pub fn safe_name(name: &str) -> String {
    let s: String = name.chars().map(|c| if r#"\/:*?"<>|#^[]"#.contains(c) { '-' } else { c }).collect();
    let s = s.trim().trim_matches('.');
    if s.is_empty() {
        "Untitled".into()
    } else {
        s.to_string()
    }
}

pub fn parent_of(path: &str) -> &str {
    path.rsplit_once('/').map(|x| x.0).unwrap_or("")
}

pub fn base_of(path: &str) -> &str {
    path.rsplit_once('/').map(|x| x.1).unwrap_or(path)
}

pub fn stem_of(path: &str) -> &str {
    let b = base_of(path);
    b.strip_suffix(".md").unwrap_or(b)
}

pub fn join(a: &str, b: &str) -> String {
    if a.is_empty() {
        b.to_string()
    } else if b.is_empty() {
        a.to_string()
    } else {
        format!("{a}/{b}")
    }
}

/// Runs drawing work (a PDF, a page's image) so that it does not hold up the other requests the server answers on
/// the same worker threads: the worker it runs on is handed over for the time it takes. On a runtime with one
/// thread (the tests) it runs in place.
pub fn heavy<T>(work: impl FnOnce() -> T) -> T {
    match tokio::runtime::Handle::try_current().map(|h| h.runtime_flavor()) {
        Ok(tokio::runtime::RuntimeFlavor::MultiThread) => tokio::task::block_in_place(work),
        _ => work(),
    }
}

fn stamp_now() -> String {
    chrono::Local::now().format("%Y-%m-%d %H%M").to_string()
}

impl Engine {
    pub async fn open(st: Arc<crate::storage::Storage>, hub: Arc<crate::hub::Hub>, db: Option<Arc<crate::db::Db>>, uid: &str, link: Link, state_path: PathBuf) -> Result<Engine> {
        let vault = Vault::open(link, super::reach(&st, uid)).await?;
        let mut notes = Notes::open(Notes::file(&st.user_path(uid)?), CLIENT);
        let state = load_state(&state_path, &mut notes, uid)?;
        // what the settings file last held, until it is read again
        let last = state.settings.clone().filter(|v| v.is_object());
        Ok(Engine {
            state_on_disk: crate::sync::Mutex::new(std::fs::read(&state_path).ok()),
            state_writes: Default::default(),
            state_bytes: Default::default(),
            written_before: (0, 0),
            vault_reads: Default::default(),
            paths_gen: 0,
            seen: Default::default(),
            #[cfg(test)]
            read_paths: Default::default(),
            uid: uid.to_string(),
            acc: Account::new(st, uid, hub, db),
            vault,
            index: BTreeMap::new(),
            since: String::new(),
            settings: last.as_ref().map(Settings::from_json).unwrap_or_default(),
            settings_raw: last.unwrap_or_else(|| json!({})),
            settings_from_file: false,
            settings_known: false,
            settings_wait_said: false,
            menu: None,
            state,
            notes,
            state_path,
            log: VecDeque::new(),
            listing: Listing::default(),
            rm_folders: Vec::new(),
            plan: Vec::new(),
            found_conflicts: Vec::new(),
            status_stable: None,
            status_written: 0.0,
            status_lines: 0,
            status: Value::Null,
            ok: true,
            passes: 0,
            switch_waits: Default::default(),
            not_requests: Default::default(),
        })
    }

    /// Names what the changes from here on are made for (a pass, or a request and where it came from); every line
    /// of the log carries it, so each change can be traced to what asked for it.
    pub fn begin(&mut self, origin: impl Into<String>) {
        self.acc.origin = origin.into();
    }

    /// A line for the log only: a request as it came in, or how it was answered.
    pub fn audit(&self, msg: impl std::fmt::Display) {
        tracing::info!(target: crate::logging::AUDIT, "obsidian ({}) [{}]: {msg}", self.uid, self.acc.origin);
    }

    /// A line for the recent activity the user reads, and for the log.
    pub fn say(&mut self, msg: impl Into<String>) {
        let msg = msg.into();
        self.audit(&msg);
        let line = format!("{} {msg}", chrono::Local::now().format("%H:%M:%S"));
        self.log.push_back(line);
        while self.log.len() > 30 {
            self.log.pop_front();
        }
    }

    /// Saves the state and the note records. Each file is written only when it would differ from what it holds:
    /// this is called after every note of every pass, and most passes change nothing.
    pub fn save_state(&self) {
        if let Ok(data) = serde_json::to_vec_pretty(&self.state) {
            let mut on_disk = self.state_on_disk.lock();
            if on_disk.as_deref() != Some(data.as_slice()) {
                if let Some(dir) = self.state_path.parent() {
                    let _ = std::fs::create_dir_all(dir);
                }
                match crate::storage::write_atomic(&self.state_path, &data) {
                    Ok(()) => {
                        self.state_writes.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        self.state_bytes.fetch_add(data.len() as u64, std::sync::atomic::Ordering::Relaxed);
                        *on_disk = Some(data);
                    }
                    Err(e) => tracing::warn!("obsidian ({}): the state cannot be saved: {e}", self.uid),
                }
            }
        }
        if let Err(e) = self.notes.save() {
            tracing::warn!("obsidian ({}): the note records cannot be saved: {e}", self.uid);
        }
    }

    // ---------------------------------------------------------------- the vault

    /// Brings the list of the vault's files up to date: all of it the first time, then what changed.
    pub async fn refresh_index(&mut self) -> Result<()> {
        if self.since.is_empty() {
            let (all, seq) = self.vault.list().await?;
            self.index = all.into_iter().filter(|e| !e.deleted).map(|e| (e.path.clone(), e)).collect();
            self.paths_gen += 1;
            self.since = seq;
            return Ok(());
        }
        let (changed, seq) = self.vault.changes(&self.since, None).await?;
        for e in changed {
            if e.deleted && e.path.is_empty() {
                // removed from the database altogether: known only by its id
                self.index.retain(|_, old| old.id != e.id);
                self.paths_gen += 1;
            } else if e.deleted {
                if self.index.get(&e.path).is_some_and(|old| old.id == e.id) {
                    self.index.remove(&e.path);
                    self.paths_gen += 1;
                }
            } else if !self.index.contains_key(&e.path) {
                // a new name; when it is a document the index holds under another (a file renamed, its letter case
                // changed on a device), that entry goes: one document, one name
                let id = e.id.clone();
                self.index.retain(|_, old| old.id != id);
                self.index.insert(e.path.clone(), e);
                self.paths_gen += 1;
            } else {
                self.index.insert(e.path.clone(), e);
            }
        }
        self.since = seq;
        Ok(())
    }

    pub fn since(&self) -> String {
        self.since.clone()
    }

    /// Seconds until a file that changed lately has been still long enough to be sent, or a formatting step is due.
    pub fn next_due(&self) -> Option<f64> {
        let t = now();
        let young = self.index.values().map(|e| t - e.mtime as f64 / 1000.0).filter(|a| *a >= 0.0 && *a < SEND_SETTLE + 1.0).fold(f64::MAX, f64::min);
        let settle = if young < f64::MAX { Some(SEND_SETTLE + 1.0 - young) } else { None };
        let steps = self
            .notes
            .notebooks
            .values()
            .flat_map(|n| n.pages.values().filter_map(|p| p.format_after))
            .chain(self.notes.values().filter_map(|k| k.format_after))
            .map(|f| (f - t).max(0.5))
            .fold(f64::MAX, f64::min);
        let steps = if steps < f64::MAX { Some(steps) } else { None };
        match (settle, steps) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    pub fn exists(&self, path: &str) -> bool {
        self.index.contains_key(path)
    }

    /// Seconds since the file last changed (a very large number for a file not there).
    pub fn age(&self, path: &str) -> f64 {
        self.index.get(path).map(|e| now() - e.mtime as f64 / 1000.0).unwrap_or(f64::MAX)
    }

    pub async fn read(&self, path: &str) -> Result<Vec<u8>> {
        let e = self.index.get(path).ok_or_else(|| anyhow!("{path} is not in the vault"))?;
        self.vault_reads.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        #[cfg(test)]
        self.read_paths.lock().push(path.to_string());
        self.vault.read(e).await
    }

    pub async fn read_text(&self, path: &str) -> Result<String> {
        Ok(String::from_utf8_lossy(&self.read(path).await?).into_owned())
    }

    /// A note's own text: what is in the vault without the handwriting section the server keeps at its end.
    pub async fn read_note(&self, path: &str) -> Result<String> {
        Ok(super::inknote::body(&self.read_text(path).await?))
    }

    /// Writes a note's own text, keeping the handwriting section the note has.
    pub async fn write_note(&mut self, path: &str, text: &str) -> Result<bool> {
        let section = match self.exists(path) {
            true => super::inknote::split(&self.read_text(path).await?).1,
            false => String::new(),
        };
        self.write(path, super::inknote::join(text, &section).as_bytes()).await
    }

    /// Writes a file when its content differs. True when it was written.
    pub async fn write(&mut self, path: &str, data: &[u8]) -> Result<bool> {
        if self.exists(path) {
            if let Ok(old) = self.read(path).await {
                if old == data {
                    return Ok(false);
                }
            }
        }
        self.own_rev(path).await?;
        let mtime = chrono::Utc::now().timestamp_millis();
        self.vault.write_over(path, data, mtime, self.known(path)).await?;
        let kind = if super::vault::is_text(path) { "plain" } else { "newnote" };
        if !self.index.contains_key(path) {
            self.paths_gen += 1;
        }
        self.index.insert(path.to_string(), Entry { id: String::new(), rev: String::new(), path: path.to_string(), ctime: mtime, mtime, size: data.len() as i64, kind: kind.into(), children: vec![], deleted: false });
        // the chunk list is read again from the database next time
        if let Ok(Some(e)) = self.vault.find(path).await {
            self.index.insert(path.to_string(), e);
        }
        Ok(true)
    }

    /// What this pass knows of a vault file: a write or a delete goes over that and nothing newer, so an edit that
    /// reached the vault after the pass read it is never written over.
    fn known(&self, path: &str) -> super::vault::Over<'_> {
        match self.index.get(path) {
            Some(e) if !e.rev.is_empty() => super::vault::Over::Rev(&e.rev),
            // never reached by a write, a delete or a move: `own_rev` gives the file its revision first, or refuses
            Some(_) => super::vault::Over::Any,
            None => super::vault::Over::Absent,
        }
    }

    /// A file this pass wrote whose new revision could not be read back then: its revision is read now, before
    /// anything goes over it. It is this pass's own write only while the vault still holds the time that write
    /// gave it; anything else there is someone's edit, and is not written over.
    async fn own_rev(&mut self, path: &str) -> Result<()> {
        let Some(mine) = self.index.get(path).filter(|e| e.rev.is_empty()).map(|e| e.mtime) else { return Ok(()) };
        match self.vault.find(path).await? {
            Some(e) if !e.deleted && e.mtime == mine => {
                self.index.insert(path.to_string(), e);
                Ok(())
            }
            _ => anyhow::bail!("{path} {}: it is left as it is there, and read again at the next pass", super::vault::CHANGED),
        }
    }

    pub async fn delete(&mut self, path: &str) -> Result<()> {
        self.own_rev(path).await?;
        self.vault.delete_over(path, self.known(path)).await?;
        self.index.remove(path);
        self.paths_gen += 1;
        Ok(())
    }

    pub async fn rename(&mut self, from: &str, to: &str) -> Result<()> {
        // what is moved is what the vault holds now, not what the pass read a while ago
        self.own_rev(from).await?;
        let now = self.vault.find(from).await?;
        self.known(from).check(from, now.as_ref())?;
        let data = self.read(from).await?;
        self.write(to, &data).await?;
        self.delete(from).await
    }

    /// The files at `path` or inside it.
    pub fn under(&self, path: &str) -> Vec<String> {
        let prefix = format!("{path}/");
        self.index.keys().filter(|p| *p == path || p.starts_with(&prefix)).cloned().collect()
    }

    pub fn is_dir(&self, path: &str) -> bool {
        path.is_empty() || self.index.keys().any(|p| p.starts_with(&format!("{path}/")))
    }

    /// Moves a file or a folder of files.
    pub async fn move_path(&mut self, from: &str, to: &str) -> Result<()> {
        for p in self.under(from) {
            let rest = &p[from.len()..];
            self.rename(&p, &format!("{to}{rest}")).await?;
        }
        Ok(())
    }

    /// A folder made for one note and its ink: "Trip/" holding "Trip.md".
    /// A folder made for one note and its ink: "Trip/" holding "Trip.md" and its ink note ("Trip (ink).md", or one
    /// under "Trip/Ink/"). A folder of your own that only happens to hold a note of its name is an ordinary folder.
    pub fn is_note_folder(&self, dir: &str) -> bool {
        if dir.is_empty() || !self.exists(&format!("{dir}/{}.md", base_of(dir))) {
            return false;
        }
        if self.state.note_folders.contains(dir) {
            return true;
        }
        let (ink, sub) = (format!("{dir}/{} (ink", base_of(dir)), format!("{dir}/Ink/"));
        self.index.keys().any(|p| p.starts_with(&ink) || p.starts_with(&sub))
    }

    /// Vault folders that can be sent: all but hidden ones, the reMarkable import, the inbox and note folders.
    pub fn vault_folders(&self) -> BTreeSet<String> {
        let mut holding = BTreeSet::new();
        for p in self.index.keys() {
            let parts: Vec<&str> = p.split('/').collect();
            if parts.iter().any(|x| x.starts_with('.')) || parts[0] == IMPORT_DIR || in_inbox(p) {
                continue;
            }
            for k in 1..parts.len() {
                holding.insert(parts[..k].join("/"));
            }
        }
        holding
            .into_iter()
            .filter(|f| {
                let parts: Vec<&str> = f.split('/').collect();
                !(1..=parts.len()).any(|k| self.is_note_folder(&parts[..k].join("/")))
            })
            .collect()
    }

    // ---------------------------------------------------------------- settings and status

    /// The vault file named `name` whatever the case of its letters: `name` itself when it is there, else another
    /// spelling of it ("rMObsidian settings.json" for "rmObsidian settings.json").
    pub fn spelling_of(&self, name: &str) -> Option<String> {
        if self.exists(name) {
            return Some(name.to_string());
        }
        self.other_spelling(name)
    }

    /// A vault file whose name is `name` in other letter case, not `name` itself.
    fn other_spelling(&self, name: &str) -> Option<String> {
        let low = name.to_lowercase();
        self.index.keys().find(|k| k.as_str() != name && k.to_lowercase() == low).cloned()
    }

    /// True when the two names are one document in the vault: LiveSync by default ignores letter case in its ids.
    fn one_document(&self, a: &str, b: &str) -> bool {
        matches!((self.vault.settings.document_id(a), self.vault.settings.document_id(b)), (Ok(x), Ok(y)) if x == y)
    }

    /// Gives the file `from` the name `to`, which differs only in letter case and is the same document: one write
    /// of the same document, over the revision this pass read, with `data` and the new name. Nothing is deleted, so
    /// nothing can be half done: the vault holds the document under one name or the other. The write is read back
    /// under the new name before the index changes; any difference is an error, and the next pass reads the vault
    /// again.
    async fn respell(&mut self, from: &str, to: &str, data: &[u8]) -> Result<()> {
        self.own_rev(from).await?;
        let rev = self.index.get(from).map(|e| e.rev.clone()).ok_or_else(|| anyhow!("{from} is not in the vault"))?;
        let mtime = chrono::Utc::now().timestamp_millis();
        self.vault.write_over(to, data, mtime, super::vault::Over::Rev(&rev)).await?;
        let (now, back) = self.vault.read_back(to).await?.filter(|(e, _)| e.path == to).ok_or_else(|| anyhow!("{to} is not in the vault under its new name after the write"))?;
        if back != data {
            anyhow::bail!("{to} does not read back as written");
        }
        self.index.remove(from);
        self.index.insert(to.to_string(), now);
        self.paths_gen += 1;
        Ok(())
    }

    /// The settings file under another spelling, given `SETTINGS_FILE`'s.
    ///
    /// One document (the vault ignores case, LiveSync's default): renamed in place once (`respell`), never deleted.
    /// A device that writes the old spelling back later keeps it: the file is found whatever its case.
    ///
    /// Two files (a vault that keeps case): only the other spelling: written under the new one, read back, and only
    /// then the other removed. Both: equal, the other is removed; different, the newer (by the vault's time; one that
    /// is not settings always loses to one that is) is the settings and the other is kept once as `SETTINGS_KEPT`. A
    /// move cut off after the write leaves both equal, which the next pass finishes. One that can not be read, or is
    /// not settings while there is no other, is left as it is.
    /// True when the vault, read again without what this server remembers of it, holds `data` at `path`.
    async fn reads_back(&self, path: &str, data: &[u8]) -> Result<bool> {
        Ok(self.vault.read_back(path).await?.is_some_and(|(e, back)| e.path == path && back == data))
    }

    pub async fn settle_settings_name(&mut self) -> Result<()> {
        let Some(other) = self.other_spelling(SETTINGS_FILE) else { return Ok(()) };
        if self.one_document(&other, SETTINGS_FILE) {
            if self.state.settings_respelled {
                return Ok(());
            }
            let data = self.read(&other).await?;
            self.respell(&other, SETTINGS_FILE, &data).await?;
            self.state.settings_respelled = true;
            self.save_state();
            self.say(format!("Settings: {other} is now named {SETTINGS_FILE}"));
            return Ok(());
        }
        let old = self.read(&other).await?;
        let is_settings = |d: &[u8]| serde_json::from_slice::<Value>(d).map(|v| v.is_object()).unwrap_or(false);
        let old_ok = is_settings(&old);
        if !self.exists(SETTINGS_FILE) {
            if !old_ok {
                return Ok(());
            }
            self.write(SETTINGS_FILE, &old).await?;
            if !self.reads_back(SETTINGS_FILE, &old).await? {
                anyhow::bail!("{SETTINGS_FILE} does not read back as {other}; both stay");
            }
            self.delete(&other).await?;
            self.say(format!("Settings: moved from {other} to {SETTINGS_FILE}"));
            return Ok(());
        }
        let new = self.read(SETTINGS_FILE).await?;
        if new == old {
            self.delete(&other).await?;
            self.say(format!("Settings: {other} removed, {SETTINGS_FILE} holds the same"));
            return Ok(());
        }
        let old_newer = old_ok && (!is_settings(&new) || self.age(&other) < self.age(SETTINGS_FILE));
        let (kept, winner) = if old_newer { (new, Some(old)) } else { (old, None) };
        // a name no file has: an earlier kept copy is never written over
        let keep = (1..).map(|n| if n == 1 { SETTINGS_KEPT.to_string() } else { format!("{SETTINGS_KEPT}.{n}") }).find(|p| self.spelling_of(p).is_none()).unwrap_or_default();
        self.write(&keep, &kept).await?;
        if !self.reads_back(&keep, &kept).await? {
            anyhow::bail!("{keep} does not read back as written; both settings files stay");
        }
        if let Some(winner) = winner {
            self.write(SETTINGS_FILE, &winner).await?;
            if !self.reads_back(SETTINGS_FILE, &winner).await? {
                anyhow::bail!("{SETTINGS_FILE} does not read back as {other}; both stay");
            }
        }
        self.delete(&other).await?;
        self.say(if old_newer {
            format!("Settings: {other} was newer and is now {SETTINGS_FILE}; the one it replaced is kept as {keep}")
        } else {
            format!("Settings: {SETTINGS_FILE} was newer; {other} is kept as {keep}")
        });
        Ok(())
    }

    pub async fn read_settings(&mut self) {
        if let Err(e) = self.settle_settings_name().await {
            self.say(format!("Settings: the settings file keeps its old name for now ({e}); tried again next pass"));
        }
        let file = self.spelling_of(SETTINGS_FILE).unwrap_or_else(|| SETTINGS_FILE.to_string());
        self.read_settings_from(&file).await
    }

    async fn read_settings_from(&mut self, file: &str) {
        if !self.exists(file) {
            if self.settings_from_file {
                self.say(format!("{file} is gone: back to the last settings it held"));
            }
            self.settings_from_file = false;
            return;
        }
        // read once per revision: what it held is in `settings` already
        let rev = self.index.get(file).map(|e| e.rev.clone()).unwrap_or_default();
        if self.settings_from_file && !rev.is_empty() && self.seen.lock().settings == rev {
            return;
        }
        let raw = match self.read(file).await {
            Ok(r) => r,
            Err(e) => {
                self.say(format!("{file} cannot be read ({e}); keeping the last settings"));
                return;
            }
        };
        match serde_json::from_slice::<Value>(&raw) {
            Ok(v) if v.is_object() => {
                let s = Settings::from_json(&v);
                if !self.settings_from_file {
                    self.say(format!("Settings: read from {file}"));
                } else if s.paused != self.settings.paused {
                    self.say(if s.paused { "Settings: paused" } else { "Settings: no longer paused" });
                }
                self.settings = s;
                self.state.settings = Some(v.clone());
                self.settings_raw = v;
                self.settings_from_file = true;
                self.settings_known = true;
                self.seen.lock().settings = rev;
            }
            _ => self.say(format!("{file} cannot be read (not a JSON object); keeping the last settings")),
        }
    }

    /// Writes the settings file (from the web ui), keeping what else the plugin keeps in it.
    pub async fn write_settings(&mut self, s: Settings) -> Result<()> {
        let v = s.to_json(&self.settings_raw);
        let mut data = serde_json::to_vec_pretty(&v)?;
        data.push(b'\n');
        // the file wherever it is, whatever the case of its name: a new one only when no spelling of it is there
        let file = self.spelling_of(SETTINGS_FILE).unwrap_or_else(|| SETTINGS_FILE.to_string());
        self.write(&file, &data).await?;
        self.settings = s;
        self.state.settings = Some(v.clone());
        self.settings_raw = v;
        self.settings_from_file = true;
        self.settings_known = true;
        Ok(())
    }

    pub fn status_value(&self) -> Value {
        let vault_folders: Vec<String> = {
            let mut v: Vec<String> = self.vault_folders().into_iter().collect();
            v.sort_by_key(|a| a.to_lowercase());
            v
        };
        let mut rm = self.rm_folders.clone();
        rm.sort_by_key(|a| a.to_lowercase());
        let explicit = |m: &BTreeMap<String, bool>| json!(m);
        let not_synced: Vec<Value> = self
            .notes
            .iter()
            .filter(|(_, k)| k.dropped)
            .map(|(rel, k)| json!({"kind": "note", "target": rel, "name": rel, "archived": k.archived}))
            .chain(self.notes.notebooks.iter().filter(|(_, k)| k.dropped || k.archived).map(|(id, k)| json!({"kind": "notebook", "target": id, "name": k.name.clone().or(k.dir.clone()).unwrap_or(id.clone()), "archived": k.archived})))
            .take(100)
            .collect();
        let as_notebook: Vec<&String> = self.notes.iter().filter(|(_, k)| k.notebook()).map(|(r, _)| r).collect();
        json!({
            "version": 1,
            "server": VERSION,
            "ok": self.ok,
            "paused": self.settings.paused,
            "settingsFrom": if self.settings_from_file { "file" } else { "note" },
            // true while a start waits for the settings file: nothing is sent, imported or removed until then
            "waitingForSettings": !self.settings_known,
            "remarkableFolders": rm,
            "vaultFolders": vault_folders,
            "choices": {"send": explicit(&self.settings.send), "import": explicit(&self.settings.import)},
            "counts": {
                "notebooks": self.notes.notebooks.values().filter(|k| k.dir.is_some()).count(),
                "notes": self.notes.len(),
                "asNotebook": as_notebook.len(),
            },
            "waiting": self.state.waiting,
            "conflicts": self.state.conflicts.iter().rev().take(50).rev().collect::<Vec<_>>(),
            "asNotebook": as_notebook,
            "trash": self.state.trash.iter().rev().take(100).rev().collect::<Vec<_>>(),
            "notSynced": not_synced,
            "done": self.state.done,
            // the plugin writes its requests as files in the requests folder only when this says the server reads
            // them; without it, it keeps them in the settings file's list
            "requestFiles": true,
            "trashDays": TRASH_DAYS,
            // shown by the plugin, never read back: whether the reMarkable lists the vault under Import files, and
            // the last use of the reMarkable's menu entries since the server started
            "importFiles": self.import_files(),
            "keepHandwriting": self.state.keep_handwriting,
            "menu": self.menu.as_ref().map(|(at, what)| json!({"at": at, "what": what})),
        })
    }

    /// Tells the plugin (and the web ui) how things stand. The file is written when something it shows changed,
    /// otherwise only as a heartbeat.
    pub async fn write_status(&mut self) {
        let stable = self.status_value();
        let t = now();
        let new_lines = self.log.len() != self.status_lines;
        let mut body = stable.clone();
        body["time"] = chrono::Local::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, false).into();
        body["log"] = json!(self.log.iter().rev().take(15).rev().collect::<Vec<_>>());
        self.status = body.clone();
        let due = Some(&stable) != self.status_stable.as_ref() || t - self.status_written >= STATUS_EVERY || (new_lines && t - self.status_written >= STATUS_LOG_EVERY);
        if !due {
            return;
        }
        let mut data = serde_json::to_vec_pretty(&body).unwrap_or_default();
        data.push(b'\n');
        // the status is the server's own file: one under another spelling ("rMObsidian status.json") gets the new
        // name with this write when it is the same document, and is removed after it when it is another file. That
        // happens once (`status_respelled`)
        let written = match self.other_spelling(STATUS_FILE) {
            None => self.write(STATUS_FILE, &data).await.map(|_| ()),
            // renamed once already, and a device brought the other spelling back: written where it is, not renamed
            // again, so the server and a device never rename it back and forth
            Some(other) if self.state.status_respelled => {
                let to = if self.one_document(&other, STATUS_FILE) { other } else { STATUS_FILE.to_string() };
                self.write(&to, &data).await.map(|_| ())
            }
            Some(other) => {
                let w = if self.one_document(&other, STATUS_FILE) {
                    self.respell(&other, STATUS_FILE, &data).await
                } else {
                    let w = self.write(STATUS_FILE, &data).await.map(|_| ());
                    if w.is_ok() {
                        if let Err(e) = self.delete(&other).await {
                            tracing::warn!("obsidian ({}): {other} cannot be removed: {e}", self.uid);
                        }
                    }
                    w
                };
                if w.is_ok() {
                    self.state.status_respelled = true;
                    self.save_state();
                }
                w
            }
        };
        if let Err(e) = written {
            tracing::warn!("obsidian ({}): the status file cannot be written: {e}", self.uid);
            return;
        }
        self.status_stable = Some(stable);
        self.status_written = t;
        self.status_lines = self.log.len();
    }

    // ---------------------------------------------------------------- removals and the trash

    pub fn put_in_trash(&mut self, r#where: &str, path: &str, from: &str) {
        self.state.trash.push(TrashItem { id: uuid::Uuid::new_v4().simple().to_string()[..10].to_string(), r#where: r#where.into(), path: path.into(), from: from.into(), at: now() as i64 });
    }

    /// Takes a document off the reMarkable. Returns what was done, in words.
    pub fn remove_remarkable_doc(&mut self, path: &str, keep_ink: bool) -> Result<String> {
        let Some(node) = self.listing.docs.get(path).cloned() else { return Ok("already gone from the reMarkable".into()) };
        let top = path.split('/').next().unwrap_or("");
        let folder = parent_of(path);
        let below = if top == SEND_ROOT && folder.starts_with(top) { folder[top.len()..].trim_matches('/').to_string() } else { folder.to_string() };
        if keep_ink && self.state.keep_handwriting && self.acc.annotated(&node.id)? {
            let moved = self.remarkable_move(path, &join(ARCHIVE, &below))?;
            return Ok(format!("it has your handwriting, so it is kept in {}", parent_of(&moved)));
        }
        if self.settings.permanent() {
            self.acc.delete(&mut self.listing, path)?;
            return Ok("deleted from the reMarkable".into());
        }
        self.acc.trash(&mut self.listing, path)?;
        Ok("moved to the reMarkable's trash".into())
    }

    /// Moves a reMarkable document into `folder`, adding the date when that name is taken there.
    pub fn remarkable_move(&mut self, path: &str, folder: &str) -> Result<String> {
        let name = base_of(path);
        let mut target = join(folder, name);
        if self.listing.docs.contains_key(&target) {
            target = join(folder, &format!("{name} ({})", stamp_now()));
        }
        self.acc.move_doc(&mut self.listing, path, &target)?;
        Ok(target)
    }

    /// Takes a note, or a notebook's folder of notes, out of the vault: into reMarkable/Trash, or deleted when that
    /// was chosen.
    pub async fn remove_vault_path(&mut self, rel: &str) -> Result<String> {
        let files = self.under(rel);
        if files.is_empty() {
            return Ok("already gone from the vault".into());
        }
        if self.settings.permanent() {
            for f in files {
                self.delete(&f).await?;
            }
            return Ok("deleted from the vault".into());
        }
        let inside = rel.strip_prefix(&format!("{IMPORT_DIR}/")).unwrap_or(rel);
        let mut target = join(VAULT_TRASH, inside);
        if self.exists(&target) || self.is_dir(&target) {
            let (stem, ext) = match base_of(&target).rsplit_once('.') {
                Some((s, e)) if !self.is_dir(&target) => (s.to_string(), format!(".{e}")),
                _ => (base_of(&target).to_string(), String::new()),
            };
            target = join(parent_of(&target), &format!("{stem} ({}){ext}", stamp_now()));
        }
        self.move_path(rel, &target).await?;
        self.put_in_trash("vault", &target, rel);
        Ok(format!("moved to {} in the vault", parent_of(&target)))
    }

    pub fn plan_removal(&mut self, key: String, label: String, what: Removal) {
        self.plan.push((key, label, what));
    }

    async fn carry_out(&mut self, what: Removal) -> Result<String> {
        match what {
            Removal::DropNote(rel) => {
                if let Some(k) = self.notes.get_mut(&rel) {
                    k.dropped = true;
                }
                Ok("the note is kept and no longer sent".into())
            }
            Removal::DeleteNote(rel) => {
                self.notes.remove(&rel);
                self.notes.text.remove(&rel);
                self.remove_vault_path(&rel).await
            }
            Removal::Copy { rel, path } => {
                // a note deleted in the vault: its document leaves the reMarkable as any removed document does: to
                // the trash, or deleted when that was chosen. With handwriting kept, a notebook or a document
                // written on goes to Archive instead. What this server keeps of the note follows with the next sweep
                let known = self.notes.remove(&rel);
                self.notes.text.remove(&rel);
                let mut ids: Vec<String> = self.listing.docs.get(&path).map(|n| n.id.clone()).into_iter().collect();
                if let Some(k) = &known {
                    ids.extend(k.id.iter().chain(k.replaced.iter()).chain(k.taken.iter()).cloned());
                }
                ids.sort();
                ids.dedup();
                let notebook = known.as_ref().is_some_and(|k| k.notebook());
                let mut said = Vec::new();
                for id in &ids {
                    let Some(at) = self.listing.docs.iter().find(|(_, n)| &n.id == id).map(|(p, _)| p.clone()) else { continue };
                    let what = if self.state.keep_handwriting && notebook && known.as_ref().is_some_and(|k| k.id.as_ref() == Some(id)) {
                        let top = at.split('/').next().unwrap_or("");
                        let folder = parent_of(&at);
                        let below = if top == SEND_ROOT && folder.starts_with(top) { folder[top.len()..].trim_matches('/').to_string() } else { folder.to_string() };
                        let moved = self.remarkable_move(&at, &join(ARCHIVE, &below))?;
                        format!("its notebook is kept in {}", parent_of(&moved))
                    } else {
                        self.remove_remarkable_doc(&at, true)?
                    };
                    if !said.contains(&what) {
                        said.push(what);
                    }
                }
                Ok(if said.is_empty() { "nothing on the reMarkable".into() } else { said.join("; ") })
            }
            Removal::NotebookNotes { id, dir } => {
                self.notes.notebooks.remove(&id);
                self.remove_vault_path(&dir).await
            }
            Removal::DropNotebook(id) => {
                if let Some(k) = self.notes.notebooks.get_mut(&id) {
                    k.dropped = true;
                }
                Ok("the notebook is kept and no longer imported".into())
            }
            Removal::DeleteNotebook { id, path } => {
                self.notes.notebooks.remove(&id);
                self.remove_remarkable_doc(&path, false)
            }
            Removal::Unsend(rel) => {
                let Some(known) = self.notes.get(&rel).cloned() else { return Ok("no longer sent".into()) };
                let path = known.path.clone();
                let said = if self.state.keep_handwriting && known.notebook() && self.listing.docs.contains_key(&path) {
                    // a notebook may hold edits that have not reached the note: kept when handwriting is kept
                    let folder = path[SEND_ROOT.len().min(path.len())..].rsplit_once('/').map(|x| x.0).unwrap_or("").trim_matches('/').to_string();
                    let moved = self.remarkable_move(&path, &join(ARCHIVE, &folder))?;
                    format!("no longer sent; its notebook is now in {}", parent_of(&moved))
                } else if path.is_empty() {
                    "no longer sent; the reMarkable copy: nothing on the reMarkable".to_string()
                } else {
                    format!("no longer sent; the reMarkable copy: {}", self.remove_remarkable_doc(&path, true)?)
                };
                self.notes.remove(&rel);
                Ok(said)
            }
            Removal::Unimport { id, dir } => {
                let w = self.remove_vault_path(&dir).await?;
                self.notes.notebooks.remove(&id);
                Ok(format!("its folder is no longer imported; the notes: {w}"))
            }
        }
    }

    /// Carries out this pass's planned removals, or holds them for an OK when there are more than a few: a fault (the
    /// vault briefly empty) looks just like "everything was deleted", and must not empty the other side.
    pub async fn settle_removals(&mut self) {
        let plan = std::mem::take(&mut self.plan);
        if plan.is_empty() {
            self.state.waiting = None;
            return;
        }
        let mut keys: Vec<&str> = plan.iter().map(|p| p.0.as_str()).collect();
        keys.sort();
        let wid = sha1_hex(keys.join("\n").as_bytes())[..12].to_string();
        if plan.len() > REMOVAL_BRAKE && !self.state.approved.contains(&wid) {
            if self.state.waiting.as_ref().map(|w| w.id.as_str()) != Some(wid.as_str()) {
                self.say(format!("Removal: {} removals are waiting for your OK (more than {REMOVAL_BRAKE} at once could be a fault, not your doing)", plan.len()));
            }
            self.state.waiting = Some(Waiting { id: wid, count: plan.len(), items: plan.iter().map(|p| p.1.clone()).take(50).collect() });
            return;
        }
        for (_, label, what) in plan {
            match self.carry_out(what).await {
                Ok(m) => self.say(format!("Removal: {label}: {m}")),
                Err(e) => self.say(format!("Removal: {label}: ERROR {e}")),
            }
        }
        self.state.approved.retain(|a| a != &wid);
        self.state.waiting = None;
    }

    /// Forgets trash entries moved away by hand, and empties what is older than the trash keeps (or all of it).
    pub async fn tidy_trash(&mut self, everything: bool) {
        let mut kept = Vec::new();
        for t in std::mem::take(&mut self.state.trash) {
            if t.r#where == "remarkable" {
                // from before the reMarkable's own trash was used: handed over to that trash now
                if self.listing.docs.contains_key(&t.path) {
                    match self.acc.trash(&mut self.listing, &t.path) {
                        Ok(()) => self.say(format!("Trash: {}: moved to the reMarkable's trash", t.path)),
                        Err(e) => {
                            self.say(format!("Trash: {}: ERROR {e}", t.path));
                            kept.push(t);
                        }
                    }
                }
                continue;
            }
            if self.under(&t.path).is_empty() {
                continue;
            }
            if everything || now() - t.at as f64 > TRASH_DAYS * 86400.0 {
                let mut ok = true;
                for f in self.under(&t.path) {
                    if let Err(e) = self.delete(&f).await {
                        self.say(format!("Trash: {}: ERROR {e}", t.path));
                        ok = false;
                        break;
                    }
                }
                if ok {
                    self.say(format!("Trash: {}: deleted for good", t.path));
                    continue;
                }
            }
            kept.push(t);
        }
        self.state.trash = kept;
    }

    /// Moves a trashed note back where it was (the plugin's "Restore").
    pub async fn restore(&mut self, id: &str) -> Result<String> {
        let t = self.state.trash.iter().find(|t| t.id == id).cloned().ok_or_else(|| anyhow!("that item is no longer in the trash"))?;
        if self.under(&t.path).is_empty() {
            return Err(anyhow!("that item is no longer in the trash"));
        }
        if !self.under(&t.from).is_empty() {
            return Err(anyhow!("something is already at {}; move it away first", t.from));
        }
        self.move_path(&t.path, &t.from).await?;
        self.state.trash.retain(|x| x.id != id);
        self.say(format!("Trash: {} restored", t.from));
        Ok(t.from)
    }

    /// Removes folders under Obsidian/ on the reMarkable that hold nothing any more.
    pub fn tidy_remarkable_folders(&mut self) {
        if self.listing.docs.is_empty() {
            return;
        }
        let root = format!("{SEND_ROOT}/");
        let mut dirs: Vec<String> = self.listing.dirs.keys().filter(|d| d.starts_with(&root)).cloned().collect();
        dirs.sort_by_key(|d| std::cmp::Reverse(d.matches('/').count()));
        for d in dirs {
            let inside = format!("{d}/");
            if self.listing.docs.keys().any(|p| p.starts_with(&inside)) || self.listing.dirs.keys().any(|o| o.starts_with(&inside)) {
                continue;
            }
            match self.acc.remove_dir(&mut self.listing, &d) {
                Ok(()) => self.say(format!("reMarkable: removed the empty folder {d}")),
                Err(e) => {
                    self.say(format!("reMarkable: could not remove the empty folder {d}: {e}"));
                    self.listing.dirs.remove(&d);
                }
            }
        }
    }

    // ---------------------------------------------------------------- the inbox

    /// Writes files the reMarkable sent into [`INBOX`], each under its own name made safe, never over a file that is
    /// there: a second "Week.pdf" becomes "Week 2.pdf". The paths written, in order.
    pub async fn save_to_inbox(&mut self, files: &[(String, Vec<u8>)]) -> Result<Vec<String>> {
        let mut out = Vec::new();
        for (name, data) in files {
            let name = safe_name(base_of(&name.replace('\\', "/")));
            let (stem, ext) = match name.rsplit_once('.') {
                Some((s, e)) if !s.is_empty() && !e.is_empty() => (s.to_string(), format!(".{e}")),
                _ => (name.clone(), String::new()),
            };
            let mut path = join(INBOX, &format!("{stem}{ext}"));
            let mut n = 2;
            while self.exists(&path) {
                path = join(INBOX, &format!("{stem} {n}{ext}"));
                n += 1;
            }
            self.write(&path, data).await?;
            self.say(format!("Inbox: {path} came from the reMarkable ({} bytes)", data.len()));
            out.push(path);
        }
        Ok(out)
    }

    /// What one email to the vault brought: more than one image is the pages of one document, written as one note
    /// that shows them in order ([`Self::save_pages_to_inbox`]); a single image and every other file is written as
    /// it came ([`Self::save_to_inbox`]). The paths written, the note first.
    pub async fn save_sent_to_inbox(&mut self, files: &[(String, Vec<u8>)]) -> Result<Vec<String>> {
        let is_image = |n: &str| n.rsplit_once('.').is_some_and(|(_, e)| ["png", "jpg", "jpeg", "svg"].contains(&e.to_ascii_lowercase().as_str()));
        let (images, rest): (Vec<_>, Vec<_>) = files.iter().cloned().partition(|(n, _)| is_image(n));
        if images.len() < 2 {
            return self.save_to_inbox(files).await;
        }
        let mut out = self.save_pages_to_inbox(&document_of_page(&images[0].0), &images).await?;
        out.extend(self.save_to_inbox(&rest).await?);
        Ok(out)
    }

    /// The pages of one document as one note, `Inbox/reMarkable/<name>.md`, that embeds them in order, one a line.
    /// The images go into the one folder [`ATTACHMENTS`] as `<name> page 1.png` and on. A name taken by a note or by
    /// any page image puts the same number after the name of the note and of every page. The paths written, the note
    /// first.
    pub async fn save_pages_to_inbox(&mut self, name: &str, pages: &[(String, Vec<u8>)]) -> Result<Vec<String>> {
        let name = safe_name(base_of(&name.replace('\\', "/")));
        let ext = |page: &str| page.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_else(|| "png".into());
        let taken = |e: &Self, stem: &str| e.exists(&join(INBOX, &format!("{stem}.md"))) || pages.iter().enumerate().any(|(i, (p, _))| e.exists(&join(ATTACHMENTS, &format!("{stem} page {}.{}", i + 1, ext(p)))));
        let mut stem = name.clone();
        let mut n = 2;
        while taken(self, &stem) {
            stem = format!("{name} {n}");
            n += 1;
        }
        let note = join(INBOX, &format!("{stem}.md"));
        let mut paths = Vec::new();
        for (i, (page, data)) in pages.iter().enumerate() {
            let path = join(ATTACHMENTS, &format!("{stem} page {}.{}", i + 1, ext(page)));
            self.write(&path, data).await?;
            paths.push(path);
        }
        // each page its own paragraph, so Obsidian leaves a gap between the images in both views
        let body = paths.iter().map(|p| format!("![[{p}]]\n")).collect::<Vec<_>>().join("\n");
        self.write(&note, body.as_bytes()).await?;
        self.say(format!("Inbox: {note} came from the reMarkable, {} page(s) in {ATTACHMENTS}", paths.len()));
        paths.insert(0, note);
        Ok(paths)
    }

    // ---------------------------------------------------------------- the vault as a tablet's storage

    /// Whether the reMarkable may see a vault path: nothing in a folder or a file whose name starts with a dot
    /// (`.obsidian/`, `.trash/`), and nothing in [`ATTACHMENTS`], the page images of the inbox's notes.
    pub fn shown_to_tablet(path: &str) -> bool {
        !path.is_empty() && path.split('/').all(|c| !c.is_empty() && !c.starts_with('.')) && path != ATTACHMENTS && !path.starts_with(&format!("{ATTACHMENTS}/"))
    }

    /// What is directly in the vault folder `dir` ("" for the top), as the reMarkable's "Import files" lists it:
    /// (name, is a folder, size, last change in ms), folders first, then by name. Hidden paths are left out.
    pub fn tablet_listing(&self, dir: &str) -> Result<Vec<(String, bool, i64, i64)>> {
        if !dir.is_empty() && (!Self::shown_to_tablet(dir) || !self.is_dir(dir)) {
            anyhow::bail!("{dir} is not a folder of the vault");
        }
        let prefix = if dir.is_empty() { String::new() } else { format!("{dir}/") };
        let mut files: BTreeMap<String, (i64, i64)> = BTreeMap::new();
        let mut folders: BTreeMap<String, i64> = BTreeMap::new();
        for (path, e) in self.index.iter().filter(|(p, _)| Self::shown_to_tablet(p)) {
            let Some(rest) = path.strip_prefix(&prefix) else { continue };
            match rest.split_once('/') {
                Some((folder, _)) => {
                    let at = folders.entry(folder.to_string()).or_insert(0);
                    *at = (*at).max(e.mtime);
                }
                None => {
                    files.insert(rest.to_string(), (e.size, e.mtime));
                }
            }
        }
        Ok(folders.into_iter().map(|(n, m)| (n, true, 0, m)).chain(files.into_iter().map(|(n, (s, m))| (n, false, s, m))).collect())
    }

    /// A vault file the reMarkable opens from "Import files": only a path it may see.
    pub async fn tablet_read(&self, path: &str) -> Result<Vec<u8>> {
        if !Self::shown_to_tablet(path) || !self.exists(path) {
            anyhow::bail!("{path} is not a file of the vault");
        }
        self.read(path).await
    }

    // ---------------------------------------------------------------- conflicts

    /// Keeps the Obsidian side of a conflict beside the note, which holds the reMarkable's.
    pub async fn save_obsidian_copy(&mut self, note: &str) -> Result<String> {
        let dir = parent_of(note);
        let stem = stem_of(note);
        let mut copy = join(dir, &format!("{stem} (copy).md"));
        if self.exists(&copy) {
            copy = join(dir, &format!("{stem} (copy {}).md", stamp_now()));
        }
        let text = self.read_note(note).await?;
        self.write(&copy, text.as_bytes()).await?;
        self.found_conflicts.push((note.to_string(), copy.clone()));
        Ok(copy)
    }

    /// At the end of a pass: lists each new conflict, or lets one side win, as the setting says. Conflicts whose copy
    /// is gone were settled and are forgotten.
    pub async fn settle_conflicts(&mut self) {
        let mut listed: Vec<Conflict> = std::mem::take(&mut self.state.conflicts).into_iter().filter(|c| self.exists(&c.copy) && self.exists(&c.note)).collect();
        let found = std::mem::take(&mut self.found_conflicts);
        let mode = self.settings.conflicts.clone();
        for (note, copy) in found {
            if !(self.exists(&note) && self.exists(&copy)) {
                continue;
            }
            let res: Result<()> = async {
                match mode.as_str() {
                    "remarkable" => {
                        let w = self.remove_vault_path(&copy).await?;
                        self.say(format!("Conflict: {note}: the reMarkable's version is kept; yours: {w}"));
                    }
                    "obsidian" => {
                        let aside = join(parent_of(&note), &format!("{} (reMarkable version).md", stem_of(&note)));
                        let rm = self.read_note(&note).await?;
                        let mine = self.read_note(&copy).await?;
                        self.write(&aside, rm.as_bytes()).await?;
                        self.write_note(&note, &mine).await?;
                        self.delete(&copy).await?;
                        let w = self.remove_vault_path(&aside).await?;
                        self.say(format!("Conflict: {note}: your Obsidian version is kept and goes to the reMarkable; the reMarkable's version: {w}"));
                    }
                    _ => {
                        listed.push(Conflict { id: uuid::Uuid::new_v4().simple().to_string()[..10].to_string(), note: note.clone(), copy, at: now() as i64 });
                        self.say(format!("Conflict: {note}: both versions are kept; choose which to keep"));
                    }
                }
                Ok(())
            }
            .await;
            if let Err(e) = res {
                self.say(format!("Conflict: {note}: ERROR {e}"));
            }
        }
        self.state.conflicts = listed;
    }

    /// Settles a conflict from the web ui: keep the reMarkable's version, this vault's, or both (every line of either
    /// version, once, in order).
    pub async fn settle(&mut self, id: &str, choice: &str) -> Result<()> {
        let c = self.state.conflicts.iter().find(|c| c.id == id).cloned().ok_or_else(|| anyhow!("that conflict is settled already"))?;
        let rm = self.read_note(&c.note).await?;
        let mine = self.read_note(&c.copy).await?;
        match choice {
            "remarkable" => {}
            "obsidian" => {
                self.write_note(&c.note, &mine).await?;
            }
            "both" => {
                self.write_note(&c.note, &keep_both(&rm, &mine)).await?;
            }
            _ => return Err(anyhow!("choose remarkable, obsidian or both")),
        }
        let w = self.remove_vault_path(&c.copy).await?;
        self.state.conflicts.retain(|x| x.id != id);
        self.say(format!("Conflict: {}: settled ({choice}); the other version: {w}", c.note));
        Ok(())
    }

    // ---------------------------------------------------------------- requests

    /// Does what the plugin asked for, once each: first the settings file's `requests` list (the older way), then
    /// the request files in [`REQUESTS_DIR`] by their `at` (and id). The ids go into the status file's `done`, which
    /// tells the plugin a request is done; a request file is deleted once done. Of several switches of one kind
    /// ([`SWITCHES`]) the newest stands: the older are done without being run. A request file with no `at`, one
    /// older than [`DONE_DAYS`] or one dated more than a day ahead of this server's clock, is done without being run,
    /// so that one whose id has aged out of `done` never runs twice.
    pub async fn handle_requests(&mut self) {
        let t = now();
        self.state.age_done(t);
        for r in self.settings.requests.clone() {
            if !self.state.done.contains(&r.id) && self.run_request(&r).await {
                self.state.mark_done(&r.id, now());
            }
        }
        let files = self.request_files().await;
        let mut newest: HashMap<String, (f64, String)> = HashMap::new();
        for (_, r) in files.iter().filter(|(_, r)| SWITCHES.contains(&r.typ.as_str())) {
            let key = (r.at.unwrap_or(0.0), r.id.clone());
            let slot = newest.entry(r.typ.clone()).or_insert_with(|| key.clone());
            if key > *slot {
                *slot = key;
            }
        }
        for (path, r) in files {
            let done = self.state.done.contains(&r.id);
            if !done {
                let outrun = SWITCHES.contains(&r.typ.as_str()) && newest.get(&r.typ).is_some_and(|(_, id)| *id != r.id);
                // a file from before the done window (a device offline for a month, a sync tool restoring deleted
                // files) may be one already run whose id has gone from `done`: it is closed, never run. So is one
                // dated more than a day ahead (a device's clock that is wrong), which would never grow old
                let stale = r.at.is_none_or(|at| t - at > DONE_DAYS * 86400.0 || at - t > 86400.0);
                if stale {
                    self.say(format!("Requests: {} has no time, is older than {DONE_DAYS} days or is dated ahead; it is closed without being run", r.typ));
                } else if outrun {
                    self.say(format!("Requests: {} {} gives way to a newer request of the same kind", r.typ, r.target.as_deref().unwrap_or("")));
                } else if !self.run_request(&r).await {
                    continue;
                }
                self.state.mark_done(&r.id, now());
            }
            // the server is the only one that deletes a request: a file that cannot be deleted now is tried again
            // next pass, and its id in `done` keeps it from running twice
            if self.delete(&path).await.is_err() {
                tracing::warn!("obsidian: request {} is done but its file stays; it is deleted next pass", r.id);
            }
        }
    }

    /// The request files in [`REQUESTS_DIR`], oldest first by `at`, then id. A file that is not a request is left as it
    /// is and said once.
    async fn request_files(&mut self) -> Vec<(String, Request)> {
        let prefix = format!("{REQUESTS_DIR}/");
        // what is in a folder inside it is not the plugin's (a reMarkable folder of the same name brought in)
        let paths: Vec<String> = self.index.keys().filter(|p| p.strip_prefix(&prefix).is_some_and(|n| !n.contains('/'))).cloned().collect();
        let mut out = Vec::new();
        for path in paths {
            let name = &path[prefix.len()..];
            let read = self.read_text(&path).await.map_err(|_| "it cannot be read".to_string());
            match read.and_then(|text| request_file(name, &text)) {
                Ok(r) => out.push((path, r)),
                Err(why) => {
                    if self.not_requests.insert(path.clone()) {
                        self.say(format!("Requests: {path} is left as it is: {why}"));
                    }
                }
            }
        }
        out.sort_by(|a, b| (a.1.at.unwrap_or(0.0), &a.1.id).partial_cmp(&(b.1.at.unwrap_or(0.0), &b.1.id)).unwrap_or(std::cmp::Ordering::Equal));
        out
    }

    /// Runs one request; false when it waits for a later pass (a switch of a note not yet on the reMarkable).
    async fn run_request(&mut self, r: &Request) -> bool {
        let pass = std::mem::replace(&mut self.acc.origin, format!("plugin request {}", r.id.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').take(40).collect::<String>()));
        let waited = self.switch_waits.get(&r.id).copied();
        if waited.is_none() {
            self.audit(format!("asked for: {}{}{}", r.typ, r.target.as_ref().map(|t| format!(" \"{t}\"")).unwrap_or_default(), r.to.as_ref().map(|t| format!(" to {t}")).unwrap_or_default()));
        }
        // a note the plugin's command was used on before it reached the reMarkable: the plugin has said the
        // switch follows, so it does, once the note is sent
        if let Some(t) = r.target.as_deref().filter(|t| r.typ == "switch" && self.switch_waits_for(t)) {
            if waited.is_none_or(|since| now() - since < SWITCH_WAIT) {
                if waited.is_none() {
                    self.switch_waits.insert(r.id.clone(), now());
                    self.say(format!("Edit: {t}: not on the reMarkable yet; it is switched as soon as it is sent"));
                }
                self.acc.origin = pass;
                return false;
            }
        }
        self.switch_waits.remove(&r.id);
        self.request(&r.typ, r.target.as_deref(), r.kind.as_deref(), r.to.as_deref(), "the plugin").await;
        self.acc.origin = pass;
        true
    }

    /// A note that is about to be sent (it is in a folder that is sent, and syncing is not paused) and is not on the
    /// reMarkable yet: a switch of it can only be carried out after the send.
    fn switch_waits_for(&self, rel: &str) -> bool {
        if self.settings.paused || !rel.ends_with(".md") || !self.exists(rel) {
            return false;
        }
        let ticked = chosen(&self.settings.send, self.vault_folders());
        if !ticked.contains(parent_of(rel)) && !ticked.contains(parent_of(parent_of(rel))) {
            return false;
        }
        match self.notes.get(rel) {
            None => true,
            Some(k) => !k.dropped && !k.archived && !self.listing.docs.contains_key(&k.path),
        }
    }

    /// Whether the reMarkable lists the vault under Import files.
    fn import_files(&self) -> bool {
        self.acc.st.get_user(&self.uid).map(|u| crate::integrations::vault_files(&u)).unwrap_or(false)
    }

    pub async fn request(&mut self, typ: &str, target: Option<&str>, kind: Option<&str>, to: Option<&str>, from: &str) {
        match (typ, target) {
            // a request, not a setting, as Import files below: only "on" and "off" are taken
            ("keepHandwriting", Some(t @ ("on" | "off"))) => {
                let on = t == "on";
                if self.state.keep_handwriting == on {
                    self.say(format!("Keep handwriting: already {t}; the request from {from} changes nothing"));
                } else {
                    self.state.keep_handwriting = on;
                    self.save_state();
                    self.audit(format!("keep handwriting is {t}"));
                    self.say(format!("Keep handwriting: {t}, asked for from {from}"));
                }
            }
            // the pass that reads the request is the sync it asks for
            ("sync", _) => self.say(format!("Sync: asked for from {from}")),
            // a request, not a setting: a settings file written without it (by an older plugin, on another device)
            // changes nothing, and only "on" and "off" are taken
            ("importFiles", Some(t @ ("on" | "off"))) => {
                let on = t == "on";
                match self.acc.st.modify_user_or(&self.uid, |u| if crate::integrations::set_vault_files(u, on) { Ok(()) } else { Err(()) }) {
                    Ok(Ok(())) => {
                        self.audit(format!("the vault is {} Import files", if on { "listed under" } else { "taken off" }));
                        self.say(format!("Import files: the vault is {}, asked for from {from}", if on { "listed" } else { "no longer listed" }));
                    }
                    Ok(Err(())) => self.say(format!("Import files: already {t}; the request from {from} changes nothing")),
                    Err(e) => self.say(format!("Import files: could not be changed: {e}")),
                }
            }
            ("allow", Some(t)) => {
                self.state.approved.push(t.to_string());
                self.say(format!("Removal: allowed from {from}"));
            }
            ("resume", Some(t)) => {
                if kind == Some("notebook") && self.notes.notebooks.contains_key(t) {
                    let name = self.notes.notebooks[t].dir.clone().unwrap_or(t.to_string());
                    self.notes.notebooks.insert(t.to_string(), Notebook::default());
                    self.say(format!("{name}: syncing again"));
                } else if self.notes.contains_key(t) {
                    let key = self.notes[t].key.clone();
                    self.notes.insert(t.to_string(), Record { key, ..Default::default() });
                    self.say(format!("Send: {t}: syncing again"));
                }
            }
            ("emptyTrash", _) => self.tidy_trash(true).await,
            ("archive", Some(t)) => {
                let res = match self.doc_for_note(t) {
                    Some(id) => self.archive_doc(&id),
                    None => Err(anyhow!("it has no copy on the reMarkable")),
                };
                match res {
                    Ok(m) => self.say(format!("Archive: {t}: {m}, asked for from {from}")),
                    Err(e) => self.say(format!("Archive: {t}: could not be archived: {e}")),
                }
            }
            ("switch", Some(t)) if matches!(to, Some("notebook" | "pdf" | "toggle")) => match self.switch_note(t, to.unwrap()).await {
                Ok((mode, _, true)) => self.say(format!("Edit: {t}: {} on the reMarkable, asked for from {from}", if mode == "notebook" { "a notebook" } else { "a PDF" })),
                Ok((mode, _, false)) => self.say(format!("Edit: {t}: already a {}; the request from {from} changes nothing", if mode == "notebook" { "notebook" } else { "PDF" })),
                Err(e) => self.say(format!("Edit: {t}: could not be switched: {e}")),
            },
            _ => {}
        }
    }

    // ---------------------------------------------------------------- archiving

    /// The reMarkable document a vault note belongs to: the copy of a sent note, or the notebook a page note or
    /// cover note was made from.
    pub fn doc_for_note(&self, rel: &str) -> Option<String> {
        if let Some(k) = self.notes.get(rel) {
            return k.id.clone().or_else(|| self.listing.docs.get(&k.path).map(|n| n.id.clone()));
        }
        self.notes.notebooks.iter().find(|(_, n)| n.dir.as_deref().is_some_and(|d| rel.starts_with(&format!("{d}/")))).map(|(id, _)| id.clone())
    }

    /// A chosen folder that is gone (every note in it deleted in the vault, or the folder deleted on the reMarkable)
    /// is no longer chosen: made again later, it starts switched off. Not while a side lists nothing at all, which is
    /// more likely a fault than everything deleted.
    pub async fn forget_gone_folders(&mut self, rm_folders: &[String]) {
        let vault: BTreeSet<String> = self.vault_folders();
        let tablet: BTreeSet<&str> = rm_folders.iter().map(|f| f.as_str()).collect();
        let mut s = self.settings.clone();
        let mut gone = Vec::new();
        if !self.index.is_empty() {
            s.send.retain(|f, _| {
                let keep = f.is_empty() || vault.contains(f);
                if !keep {
                    gone.push(format!("Send: the vault folder {f} is gone, so it is no longer chosen"));
                }
                keep
            });
        }
        if !self.listing.docs.is_empty() {
            s.import.retain(|f, _| {
                let keep = f.is_empty() || tablet.contains(f.as_str());
                if !keep {
                    gone.push(format!("{f}: the reMarkable folder is gone, so it is no longer chosen"));
                }
                keep
            });
        }
        if gone.is_empty() {
            return;
        }
        match self.write_settings(s).await {
            Ok(()) => gone.into_iter().for_each(|g| self.say(g)),
            Err(e) => self.say(format!("Settings: could not be written: {e}")),
        }
    }

    /// Archived documents that were restored (from the web app's Archive) are back on the reMarkable with their own
    /// id: their sent notes and notebooks sync again, as they did before.
    pub fn revive_restored(&mut self) {
        let mut back = Vec::new();
        for (rel, k) in self.notes.iter_mut() {
            // archived, or no longer synced after its copy was deleted: the same document back (restored from Archive
            // or from the reMarkable's trash) means it is wanted again
            if (k.archived || k.dropped) && k.id.as_ref().is_some_and(|id| self.listing.by_id.get(id).is_some_and(|n| n.parent != super::account::TRASH)) {
                let id = k.id.clone().unwrap_or_default();
                if let Some(path) = self.listing.path_of(&id) {
                    k.path = path;
                }
                k.archived = false;
                k.dropped = false;
                back.push(rel.clone());
            }
        }
        for (id, n) in self.notes.notebooks.iter_mut() {
            if n.archived && self.listing.by_id.get(id).is_some_and(|x| x.parent != super::account::TRASH) {
                n.archived = false;
                back.push(n.dir.clone().unwrap_or(id.clone()));
            }
        }
        for b in back {
            self.say(format!("Archive: {b}: restored, and syncs again"));
        }
    }

    /// Puts a reMarkable document in this server's archive: off the reMarkable, restorable from the web app's
    /// Archive page. What came from or went to the vault stays there and no longer syncs.
    pub fn archive_doc(&mut self, id: &str) -> Result<String> {
        self.listing = self.acc.list()?;
        if self.listing.dirs.values().any(|d| d == id) {
            anyhow::bail!("a folder can not be archived; archive the documents in it");
        }
        if !self.listing.by_id.contains_key(id) {
            anyhow::bail!("the server has not seen this document yet; let the reMarkable sync and try again");
        }
        let sent = self.sent_for_doc(id);
        let name = self.acc.archive(&mut self.listing, id)?;
        if let Some(rel) = sent {
            if let Some(k) = self.notes.get_mut(&rel) {
                k.dropped = true;
                k.archived = true;
            }
            self.notes.text.remove(&rel);
        }
        if let Some(n) = self.notes.notebooks.get_mut(id) {
            n.archived = true;
            if let Some(dir) = n.dir.clone() {
                return Ok(format!("\"{name}\" is in this server's archive; its notes stay in {dir}"));
            }
        }
        Ok(format!("\"{name}\" is in this server's archive"))
    }

    // ---------------------------------------------------------------- one pass

    /// The reMarkable's folders that can be imported, and its notebooks: (id, name, folder, stamp).
    pub fn remarkable_notebooks(&self) -> (Vec<String>, Vec<NotebookRow>) {
        let mut folders = Vec::new();
        for p in self.listing.dirs.keys() {
            if EXCLUDED_TOP.contains(&p.split('/').next().unwrap_or("")) {
                continue;
            }
            folders.push(p.clone());
        }
        let mut notebooks = Vec::new();
        for (p, n) in &self.listing.docs {
            let folder = parent_of(p).to_string();
            if !folder.is_empty() && EXCLUDED_TOP.contains(&folder.split('/').next().unwrap_or("")) {
                continue;
            }
            notebooks.push((n.id.clone(), n.name.clone(), folder, n.stamp.clone()));
        }
        notebooks.sort_by(|a, b| a.2.cmp(&b.2).then(a.1.cmp(&b.1)));
        (folders, notebooks)
    }

    /// How many of its own files (the state, the note records) the server has written, and their bytes.
    pub fn written(&self) -> (usize, u64) {
        use std::sync::atomic::Ordering::Relaxed;
        (self.state_writes.load(Relaxed) + self.notes.writes.load(Relaxed), self.state_bytes.load(Relaxed) + self.notes.bytes.load(Relaxed))
    }

    /// One pass. Its last act is a line at debug level saying what it wrote of its own files: a pass that found
    /// nothing changed writes none.
    pub async fn run_once(&mut self) -> Result<()> {
        // on the heap: a pass is a large future, and callers that hold their own (the tests) run out of stack
        let res = Box::pin(self.pass()).await;
        let now = self.written();
        tracing::debug!("obsidian ({}): pass {}: wrote {} files, {} bytes", self.uid, self.passes, now.0 - self.written_before.0, now.1 - self.written_before.1);
        self.written_before = now;
        res
    }

    async fn pass(&mut self) -> Result<()> {
        self.passes += 1;
        self.begin(format!("pass {}", self.passes));
        // a state brought over while running still holds its notebooks: the records take them, saved first
        if !self.state.notebooks.is_empty() {
            adopt_notebooks(&mut self.state, &mut self.notes);
            if let Err(e) = self.notes.save() {
                tracing::warn!("obsidian ({}): the note records cannot be saved: {e}", self.uid);
            }
            self.save_state();
        }
        self.refresh_index().await?;
        self.listing = self.acc.list()?;
        // before anything finds a document by its place: a copy sent back shares the place of the one that replaced it
        if !self.settings.paused {
            self.old_forms_back();
        }
        self.revive_restored();
        let (folders, notebooks) = self.remarkable_notebooks();
        self.rm_folders = folders.clone();
        self.read_settings().await;
        self.handle_requests().await;
        let ticked = chosen(&self.settings.import, folders.clone());
        if self.settings.paused {
            self.save_state();
            self.ok = true;
            self.write_status().await;
            return Ok(());
        }
        if !self.settings_known {
            // a start that has not read the settings file does not know what is chosen. Going on with nothing
            // chosen would take every sent note off the reMarkable and every imported notebook's notes out of the
            // vault, so the pass ends here until the file is read
            if !self.settings_wait_said {
                self.say(format!("Settings: waiting for the settings file ({SETTINGS_FILE}); nothing is sent, imported or removed until it is read"));
                self.settings_wait_said = true;
            }
            self.save_state();
            self.ok = true;
            self.write_status().await;
            return Ok(());
        }
        self.settings_wait_said = false;
        // once: the earlier PDFs kept so far, of which only the ones with something of their own stay
        if !self.state.earlier_sorted {
            for rel in self.notes.keys().cloned().collect::<Vec<_>>() {
                self.drop_covered_pdfs(&rel, None);
            }
            self.state.earlier_sorted = true;
            self.save_state();
        }
        if let Err(e) = self.send_notes().await {
            self.say(format!("Send: ERROR {e}"));
        }
        if !self.switch_waits.is_empty() {
            // what was just sent can be switched now, before the reMarkable has fetched the PDF
            self.handle_requests().await;
        }
        if let Err(e) = self.edit_switch().await {
            self.say(format!("Edit: ERROR {e}"));
        }
        if self.settings.bring_back {
            if let Err(e) = self.ink_back().await {
                self.say(format!("Ink: ERROR {e}"));
            }
        }
        self.notebooks(&notebooks, &ticked, &folders).await;
        self.forget_gone_folders(&folders).await;
        self.settle_conflicts().await;
        self.settle_removals().await;
        self.sweep_kept();
        self.tidy_trash(false).await;
        self.tidy_remarkable_folders();
        self.acc.notify();
        self.save_state();
        self.ok = true;
        self.write_status().await;
        Ok(())
    }

    /// What was kept for a note whose record is gone (the note was deleted, or is no longer sent) follows the note:
    /// to the reMarkable's trash, or deleted when that was chosen for removals. With handwriting kept it goes to
    /// this server's archive instead.
    pub fn sweep_kept(&mut self) {
        let keep = self.state.keep_handwriting;
        let permanent = self.settings.permanent();
        for (dir, files) in self.notes.orphans() {
            for f in files {
                if !keep && permanent {
                    match std::fs::remove_file(&f) {
                        Ok(()) => self.say("Removal: a document kept with a note that is no longer sent: deleted".to_string()),
                        Err(e) => self.audit(format!("a document kept with a note that is gone could not be deleted ({e}); it stays in the note records")),
                    }
                    continue;
                }
                let res = std::fs::read(&f).map_err(anyhow::Error::from).and_then(|data| if keep { self.acc.archive_kept(&mut self.listing, &data) } else { self.acc.trash_kept(&data) });
                match res {
                    Ok(name) if !keep => {
                        let _ = std::fs::remove_file(&f);
                        self.say(format!("Removal: \"{name}\": it was kept with a note that is no longer sent, and is in the reMarkable's trash now"));
                    }
                    Ok(name) => {
                        let _ = std::fs::remove_file(&f);
                        self.say(format!("Archive: \"{name}\": it was kept with a note that is no longer sent, and is in Archive now"));
                    }
                    Err(e) => self.audit(format!("a document kept with a note that is gone could not go to the archive ({e:#}); it stays in the note records")),
                }
            }
            let _ = std::fs::remove_dir(dir);
        }
    }

    /// A pass failed before it could report: say so, keeping what the status held.
    pub async fn failed(&mut self, e: &anyhow::Error) {
        self.say(format!("Run failed: {e}"));
        self.ok = false;
        self.status_stable = None;
        let _ = self.refresh_index().await;
        self.write_status().await;
    }

}

/// Reads the state file. One from before the note records has its sent notes and its notebooks moved into `notes`, once: the records
/// are saved first, then the state without them, and the file as it was stays beside it.
pub fn load_state(state_path: &std::path::Path, notes: &mut Notes, uid: &str) -> Result<State> {
    // a file that is there and cannot be read is not taken for an empty state: with one, every notebook would be
    // brought in again, and the next save would write over the file
    if let Some(why) = notes.unreadable() {
        anyhow::bail!(why);
    }
    let unread = |why: String| anyhow!("{} cannot be read ({why}). It is left as it is. Put a good copy in its place, or move it away to start without a state", state_path.display());
    let raw: Option<Value> = match std::fs::read(state_path) {
        Ok(data) => Some(serde_json::from_slice::<Value>(&data).ok().filter(|v| v.is_object()).ok_or_else(|| unread("it is not a state file".into()))?),
        Err(_) => None,
    };
    let mut state: State = match raw.clone() {
        Some(v) => serde_json::from_value(v).map_err(|e| unread(e.to_string()))?,
        None => State::default(),
    };
    let mut kept_whole = false;
    if let Some(old) = raw.as_ref().filter(|v| !notes.exists() && v.get("sent").is_some()) {
        let n = notes.take_old(old.get("sent"), old.get("edit_base"))?;
        // the copy first: a stop between the two leaves the state as it was, to be moved at the next start
        let kept = state_path.with_file_name("state-before-records.json");
        std::fs::copy(state_path, &kept)?;
        notes.save()?;
        kept_whole = true;
        crate::storage::write_atomic(state_path, &serde_json::to_vec_pretty(&state)?)?;
        tracing::info!(target: crate::logging::AUDIT, "obsidian ({uid}) [start]: {n} sent note(s) of the state moved to the server's note records; the state as it was is kept as {}", kept.file_name().and_then(|f| f.to_str()).unwrap_or_default());
    }
    // and so have its notebooks: the records first, then the state without them
    if !state.notebooks.is_empty() {
        let n = adopt_notebooks(&mut state, notes);
        let kept = state_path.with_file_name("state-before-notebook-records.json");
        if !kept_whole {
            std::fs::copy(state_path, &kept)?;
        }
        notes.save()?;
        crate::storage::write_atomic(state_path, &serde_json::to_vec_pretty(&state)?)?;
        tracing::info!(target: crate::logging::AUDIT, "obsidian ({uid}) [start]: {n} notebook(s) of the state moved to the server's note records");
    }
    Ok(state)
}

/// Moves the notebooks a state still holds into the note records. One the records know already stays as the records
/// have it. Returns how many were moved.
pub fn adopt_notebooks(state: &mut State, notes: &mut Notes) -> usize {
    let mut n = 0;
    for (id, nb) in std::mem::take(&mut state.notebooks) {
        if let std::collections::btree_map::Entry::Vacant(e) = notes.notebooks.entry(id) {
            e.insert(nb);
            n += 1;
        }
    }
    n
}

/// The note's own folder layout for an imported notebook.
pub fn cover_of(dir: &str) -> String {
    format!("{dir}/{}.md", base_of(dir))
}

pub fn pages_dir(dir: &str) -> String {
    format!("{dir}/{} Pages", base_of(dir))
}

pub fn images_dir(dir: &str) -> String {
    format!("{dir}/{} Images", base_of(dir))
}

/// Every line of either version, once, in order.
pub fn keep_both(a: &str, b: &str) -> String {
    let la: Vec<&str> = a.split('\n').collect();
    let lb: Vec<&str> = b.split('\n').collect();
    let mut out: Vec<&str> = Vec::new();
    for (tag, i1, i2, j1, j2) in super::difflib::opcodes(&la, &lb) {
        match tag {
            super::difflib::Tag::Equal => out.extend(&la[i1..i2]),
            _ => {
                out.extend(&la[i1..i2]);
                out.extend(&lb[j1..j2]);
            }
        }
    }
    out.join("\n")
}

/// The note's folder choices with what syncs and what is a choice of its own, for the web ui.
pub fn folder_rows(explicit: &BTreeMap<String, bool>, folders: &[String]) -> Vec<Value> {
    let on = chosen(explicit, folders.iter().cloned());
    let mut all: Vec<String> = folders.to_vec();
    if !all.iter().any(|f| f.is_empty()) {
        all.push(String::new());
    }
    all.sort_by_key(|f| (!f.is_empty(), f.to_lowercase()));
    all.into_iter().map(|f| json!({"path": f, "on": on.contains(&f), "own": explicit.contains_key(&f)})).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert_eq!(safe_name(" a/b:c?. "), "a-b-c-");
        assert_eq!(safe_name(" .. "), "Untitled");
        assert_eq!(document_of_page("Untitled - page 1.png"), "Untitled");
        assert_eq!(document_of_page("Trip plan page 12.png"), "Trip plan");
        assert_eq!(document_of_page("Sketch.png"), "Sketch");
        assert_eq!(document_of_page("a page of notes.png"), "a page of notes");
        assert_eq!(document_of_page(" - page 3.png"), "reMarkable pages");
        assert_eq!(cover_of("reMarkable/Work/Plan"), "reMarkable/Work/Plan/Plan.md");
        assert_eq!(pages_dir("reMarkable/Plan"), "reMarkable/Plan/Plan Pages");
        assert_eq!(keep_both("a\nb\nc", "a\nx\nc"), "a\nb\nx\nc");
        assert_eq!((parent_of("a/b/c.md"), base_of("a/b/c.md"), stem_of("a/b/c.md")), ("a/b", "c.md", "c"));
    }
}
