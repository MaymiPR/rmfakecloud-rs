//! An Obsidian vault in CouchDB, read and written the way Self-hosted LiveSync does (as its DirectFileManipulator,
//! livesync-commonlib src/API/DirectFileManipulatorV2.ts).
//!
//! A file is a document with the file's path, times, size and the ids of its chunks; each chunk is a `leaf`
//! document holding a piece of the content: text as it is, binary as base64. With end-to-end encryption on, chunks
//! are encrypted, and with path obfuscation the path, times, size and chunk list travel encrypted in `path`.
//! A deleted file keeps its document with `deleted: true`.

use super::livesync::{self, Settings, PREFIX_META};
use anyhow::{anyhow, bail, Context, Result};
use base64::Engine;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use crate::sync::Mutex;

/// Text up to this many characters per chunk; binary this many bytes.
/// Most bytes of an answer of the vault's database, whose address the account chose. An answer is held in memory
/// and parsed there, on a server that may be a Raspberry Pi, so each kind has a limit near what a vault needs. A
/// larger answer is an error, as one that cannot be read is: never an empty vault.
///
/// A list names each file with the ids of its pieces, not its content: about 300 bytes a file and 50 a piece, so a
/// note of 10 kB is about 1 kB of list and a vault of 20,000 such notes about 20 MB.
#[cfg(not(test))]
const LIST_REPLY: u64 = 64 << 20;
/// The pieces of a file are asked for some at a time. A piece is about 140 kB as LiveSync writes it (100 kB of a
/// file), so an answer with [`PIECES`] of them is about 9 MB; where pieces are larger, fewer are asked for at once.
#[cfg(not(test))]
const PIECES_REPLY: u64 = 32 << 20;
const PIECES: usize = 64;
/// Small in the tests, so that an answer over the limit is cheap to make.
#[cfg(test)]
const LIST_REPLY: u64 = 2 << 20;
#[cfg(test)]
const PIECES_REPLY: u64 = 256 << 10;

/// The largest file of the vault this server reads: a file is whole in memory while it is read and made into a
/// document, at about three times its size, so the limit is a quarter of the memory that is free (`available`, in
/// bytes; 256 MB where the system does not say), and never over 1 GB.
fn file_limit(available: Option<u64>) -> u64 {
    available.map_or(256 << 20, |a| (a / 4).clamp(16 << 20, 1 << 30))
}

/// The pieces a vault has read, by id, so that a file read again, or one that shares pieces with another, is not
/// fetched twice (a piece never changes). It holds at most `cap` bytes: over that, the pieces used longest ago go.
struct Pieces {
    held: HashMap<String, (String, u64)>,
    bytes: usize,
    cap: usize,
    used: u64,
}

impl Pieces {
    /// A sixteenth of the memory that is free (a quarter of the largest file), between 4 MB and 256 MB.
    fn new(available: Option<u64>) -> Pieces {
        Pieces { held: HashMap::new(), bytes: 0, cap: (file_limit(available) / 4) as usize, used: 0 }
    }

    fn get(&mut self, id: &str) -> Option<String> {
        self.used += 1;
        let (piece, used) = self.held.get_mut(id)?;
        *used = self.used;
        Some(piece.clone())
    }

    /// Lets the pieces go, so that the next read fetches them from the vault.
    fn forget(&mut self, ids: &[String]) {
        for id in ids {
            if let Some((gone, _)) = self.held.remove(id) {
                self.bytes -= gone.len();
            }
        }
    }

    fn put(&mut self, id: String, piece: String) {
        self.used += 1;
        self.bytes += piece.len();
        if let Some((old, _)) = self.held.insert(id, (piece, self.used)) {
            self.bytes -= old.len();
        }
        if self.bytes > self.cap {
            // down to three quarters at once, so that not every piece put in sorts the lot again
            let mut by_use: Vec<(u64, String)> = self.held.iter().map(|(id, (_, used))| (*used, id.clone())).collect();
            by_use.sort_unstable();
            for (_, id) in by_use {
                if self.bytes <= self.cap / 4 * 3 {
                    break;
                }
                if let Some((gone, _)) = self.held.remove(&id) {
                    self.bytes -= gone.len();
                }
            }
        }
    }
}

/// The memory that is free for new work: what is left under the limit of the container the server runs in (its
/// control group: version 2's `memory.max`, then version 1's `memory.limit_in_bytes`), and what the system says is
/// free (Linux's MemAvailable), whichever is less. A container with no limit of its own has the system's.
fn memory_available() -> Option<u64> {
    memory_available_in(std::path::Path::new("/sys/fs/cgroup"), std::path::Path::new("/proc/meminfo"))
}

fn memory_available_in(group: &std::path::Path, meminfo: &std::path::Path) -> Option<u64> {
    let number = |file: &str| std::fs::read_to_string(group.join(file)).ok()?.trim().parse::<u64>().ok();
    // version 1 names a limit near the largest number where there is none
    let left = |limit: &str, used: &str| Some(number(limit).filter(|l| *l < 1 << 60)?.saturating_sub(number(used).unwrap_or(0)));
    let container = left("memory.max", "memory.current").or_else(|| left("memory/memory.limit_in_bytes", "memory/memory.usage_in_bytes"));
    let system = std::fs::read_to_string(meminfo).ok().and_then(|info| {
        let kb: u64 = info.lines().find_map(|l| l.strip_prefix("MemAvailable:"))?.trim().trim_end_matches("kB").trim().parse().ok()?;
        Some(kb << 10)
    });
    match (container, system) {
        (Some(c), Some(s)) => Some(c.min(s)),
        (c, s) => c.or(s),
    }
}

/// An answer that says only whether something changed or was written.
const SHORT_REPLY: u64 = 1 << 20;

/// The body of an answer, given up as soon as it passes `cap` bytes.
async fn body(r: reqwest::Response, cap: u64) -> Result<Vec<u8>> {
    crate::integrations::net::read_capped(r, cap).await.map_err(|e| match e.downcast_ref::<crate::integrations::net::TooLarge>() {
        Some(_) => anyhow::Error::new(TooLarge(cap)),
        None => e,
    })
}

/// An answer of the vault's database that passed its limit.
#[derive(Debug)]
struct TooLarge(u64);
impl std::fmt::Display for TooLarge {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.0 >> 20 {
            0 => write!(f, "the vault's database sent an answer larger than {} kB", self.0 >> 10),
            mb => write!(f, "the vault's database sent an answer larger than {mb} MB"),
        }
    }
}
impl std::error::Error for TooLarge {}

const TEXT_CHUNK: usize = 1000;
const BINARY_CHUNK: usize = 100 * 1024;
const SYNC_PARAMETERS: &str = "_local/obsidian_livesync_sync_parameters";
const VERSION_DOC: &str = "obsydian_livesync_version";
/// The newest database generation LiveSync writes (livesync-commonlib src/pouchdb/remoteFeatureCompatibility.ts),
/// and the features of it this server reads and writes correctly.
const GENERATION: i64 = 13;
const FEATURES: [&str; 3] = ["encrypted-internal-metadata-v1", "independent-id-derivation-v1", "nfc-path-identity-v1"];

/// Refuses a database of a newer LiveSync than this server was written against.
fn check_version(doc: &Value) -> Result<()> {
    let version = doc["version"].as_i64().unwrap_or(0);
    if version > GENERATION {
        bail!("this vault was set up by a newer LiveSync (database generation {version}); this server knows up to {GENERATION}");
    }
    let unknown: Vec<&str> = doc["used_features"].as_array().map(|a| a.iter().filter_map(|f| f.as_str()).filter(|f| !FEATURES.contains(f)).collect()).unwrap_or_default();
    if !unknown.is_empty() {
        bail!("this vault uses LiveSync features this server does not know: {}", unknown.join(", "));
    }
    Ok(())
}

/// A file of the vault as the database lists it.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub id: String,
    pub rev: String,
    pub path: String,
    pub ctime: i64,
    pub mtime: i64,
    pub size: i64,
    /// "plain" (text) or "newnote" (binary)
    pub kind: String,
    pub children: Vec<String>,
    pub deleted: bool,
}

/// Waits for changes to a vault's database without holding the vault (long polling).
#[derive(Clone)]
pub struct Poller {
    http: reqwest::Client,
    db: String,
    user: String,
    password: String,
}

impl Poller {
    /// True when the database changed after `since` within `secs` seconds.
    pub async fn wait(&self, since: &str, secs: u64) -> Result<bool> {
        let url = format!("{}/_changes?feed=longpoll&timeout={}&since={}&limit=1", self.db, secs * 1000, urlencoding::encode(since));
        let r = self.http.get(url).timeout(std::time::Duration::from_secs(secs + 30)).basic_auth(&self.user, Some(&self.password)).send().await?;
        let v: Value = serde_json::from_slice(&body(r.error_for_status()?, SHORT_REPLY).await?)?;
        Ok(v["results"].as_array().is_some_and(|a| !a.is_empty()))
    }
}

/// Files LiveSync keeps as text (livesync-commonlib isPlainText); the rest is binary.
pub fn is_text(path: &str) -> bool {
    [
        ".md", ".txt", ".svg", ".html", ".csv", ".css", ".js", ".xml", ".canvas",
    ]
    .iter()
    .any(|e| path.ends_with(e))
}

pub struct Vault {
    http: reqwest::Client,
    db: String,
    user: String,
    password: String,
    pub settings: Settings,
    /// the database generation LiveSync marked the database with (its "obsydian_livesync_version" document)
    pub generation: i64,
    key: Option<[u8; 32]>,
    /// the pieces read, up to a share of the memory
    chunks: Mutex<Pieces>,
}

use super::livesync::b64;

impl Vault {
    /// Opens the vault's database. With encryption on, reads the vault's salt (made by LiveSync, or here when the
    /// database is new) and derives the key once.
    ///
    /// `reach` is what the account may reach: only an administrator's vault may be in the server's own network. The
    /// address is checked before anything is sent, and again for every name resolved and every redirect.
    pub async fn open(settings: Settings, reach: crate::integrations::net::Reach) -> Result<Vault> {
        crate::integrations::net::check_url(&settings.couchdb_uri, reach)?;
        let db = format!(
            "{}/{}",
            settings.couchdb_uri.trim_end_matches('/'),
            urlencoding::encode(&settings.couchdb_dbname)
        );
        let http = crate::integrations::net::client(false, reach, std::time::Duration::from_secs(60))?;
        let mut v = Vault {
            http,
            db,
            user: settings.couchdb_user.clone(),
            password: settings.couchdb_password.clone(),
            settings,
            generation: 0,
            key: None,
            chunks: Mutex::new(Pieces::new(memory_available())),
        };
        let info = v
            .get_json("")
            .await
            .map_err(|e| anyhow!("cannot open the vault's database: {e}"))?;
        if info.get("db_name").is_none() {
            bail!("the address does not lead to a CouchDB database");
        }
        // LiveSync marks a database it set up; one without the mark is refused by LiveSync once it holds files, so
        // nothing is written into it before LiveSync has been there
        let version = v.get_json(VERSION_DOC).await.map_err(|_| {
            anyhow!("LiveSync has not set up this database yet: open Obsidian, let LiveSync sync once, then connect again")
        })?;
        check_version(&version)?;
        v.generation = version["version"].as_i64().unwrap_or(0);
        // a database that declares NFC paths has them, whatever an older setup URI says
        if version["used_features"].as_array().is_some_and(|f| f.iter().any(|x| x == "nfc-path-identity-v1")) {
            v.settings.path_normalization_version = Some(1);
        }
        if v.settings.encrypt {
            let salt = match v.get_json(SYNC_PARAMETERS).await {
                Ok(p) => p["pbkdf2salt"].as_str().unwrap_or("").to_string(),
                Err(_) => String::new(),
            };
            let salt = if salt.is_empty() {
                v.make_salt().await?
            } else {
                salt
            };
            let raw = b64()
                .decode(&salt)
                .context("the vault's salt is not valid")?;
            let passphrase = v.settings.passphrase.clone();
            v.key = Some(
                tokio::task::spawn_blocking(move || livesync::master_key(&passphrase, &raw))
                    .await?,
            );
        }
        Ok(v)
    }

    pub fn poller(&self) -> Poller {
        Poller { http: self.http.clone(), db: self.db.clone(), user: self.user.clone(), password: self.password.clone() }
    }

    async fn make_salt(&self) -> Result<String> {
        let mut raw = [0u8; 32];
        rand::RngCore::fill_bytes(&mut rand::thread_rng(), &mut raw);
        let salt = b64().encode(raw);
        let doc = json!({"_id": SYNC_PARAMETERS, "type": "sync-parameters", "protocolVersion": 2, "pbkdf2salt": salt});
        self.put_json(SYNC_PARAMETERS, &doc).await?;
        Ok(salt)
    }

    fn url(&self, path: &str) -> String {
        if path.is_empty() {
            self.db.clone()
        } else if let Some(rest) = path.strip_prefix("_local/") {
            format!("{}/_local/{}", self.db, urlencoding::encode(rest))
        } else if path.starts_with('_') && !path.starts_with("_design") {
            format!("{}/{path}", self.db)
        } else {
            format!("{}/{}", self.db, urlencoding::encode(path))
        }
    }

    async fn get_json(&self, path: &str) -> Result<Value> {
        let r = self
            .http
            .get(self.url(path))
            .basic_auth(&self.user, Some(&self.password))
            .send()
            .await?;
        let status = r.status();
        let v = answer(status, &body(r, LIST_REPLY).await?)?;
        if !status.is_success() {
            bail!(
                "{} {}",
                status.as_u16(),
                v["reason"].as_str().or(v["error"].as_str()).unwrap_or("")
            );
        }
        Ok(v)
    }

    /// PUT a document; Ok(None) on a conflict (someone else wrote it first).
    async fn put_json(&self, path: &str, doc: &Value) -> Result<Option<String>> {
        let r = self
            .http
            .put(self.url(path))
            .basic_auth(&self.user, Some(&self.password))
            .json(doc)
            .send()
            .await?;
        let status = r.status();
        let v = answer(status, &body(r, SHORT_REPLY).await?)?;
        if status.as_u16() == 409 {
            return Ok(None);
        }
        if !status.is_success() {
            bail!(
                "{} {}",
                status.as_u16(),
                v["reason"].as_str().or(v["error"].as_str()).unwrap_or("")
            );
        }
        Ok(Some(v["rev"].as_str().unwrap_or("").to_string()))
    }

    /// POST `doc` and read an answer of at most `cap` bytes.
    async fn post_json(&self, path: &str, doc: &Value, cap: u64) -> Result<Value> {
        let r = self
            .http
            .post(self.url(path))
            .basic_auth(&self.user, Some(&self.password))
            .json(doc)
            .send()
            .await?;
        let status = r.status();
        let v = answer(status, &body(r, cap).await?)?;
        if !status.is_success() {
            bail!(
                "{} {}",
                status.as_u16(),
                v["reason"].as_str().or(v["error"].as_str()).unwrap_or("")
            );
        }
        Ok(v)
    }

    /// A file's entry from its document, decrypting what is encrypted. None for documents that are not files.
    fn entry_of(&self, doc: &Value) -> Result<Option<Entry>> {
        let id = doc["_id"].as_str().unwrap_or("");
        let kind = doc["type"].as_str().unwrap_or("");
        if !(kind == "plain" || kind == "newnote") || id.starts_with("h:") || id.starts_with('_') {
            return Ok(None);
        }
        let mut path = doc["path"].as_str().unwrap_or("").to_string();
        let (mut ctime, mut mtime, mut size) = (
            doc["ctime"].as_i64().unwrap_or(0),
            doc["mtime"].as_i64().unwrap_or(0),
            doc["size"].as_i64().unwrap_or(0),
        );
        let mut children: Vec<String> = doc["children"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|c| c.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default();
        if let Some(sealed) = path.strip_prefix(PREFIX_META) {
            let key = self
                .key
                .as_ref()
                .ok_or_else(|| anyhow!("the vault is encrypted, and no passphrase is set"))?;
            let meta: Value = serde_json::from_str(&livesync::decrypt(key, sealed)?)?;
            path = meta["path"].as_str().unwrap_or("").to_string();
            ctime = meta["ctime"].as_i64().unwrap_or(0);
            mtime = meta["mtime"].as_i64().unwrap_or(0);
            size = meta["size"].as_i64().unwrap_or(0);
            if let Some(c) = meta["children"].as_array() {
                children = c
                    .iter()
                    .filter_map(|c| c.as_str().map(String::from))
                    .collect();
            }
        } else if path.is_empty() {
            path = id.strip_prefix('/').unwrap_or(id).to_string();
        }
        if path.is_empty() || id.starts_with("i:") || id.starts_with("ix:") || id.starts_with("ps:")
        {
            return Ok(None);
        }
        Ok(Some(Entry {
            id: id.to_string(),
            rev: doc["_rev"].as_str().unwrap_or("").to_string(),
            path,
            ctime,
            mtime,
            size,
            kind: kind.to_string(),
            children,
            deleted: doc["deleted"].as_bool().unwrap_or(false)
                || doc["_deleted"].as_bool().unwrap_or(false),
        }))
    }

    /// Every file of the vault, deleted ones included (with `deleted`), and the database's sequence to follow
    /// changes from.
    pub async fn list(&self) -> Result<(Vec<Entry>, String)> {
        let seq = seq_of(&self.get_json("").await?["update_seq"])?;
        let mut out = Vec::new();
        // chunks ("h:...") are left out: every key below "h:" and every key above its range
        for range in [json!({"endkey": "h:"}), json!({"startkey": "h:\u{fff0}"})] {
            let mut q = vec![("include_docs", "true".to_string())];
            for (k, v) in range.as_object().unwrap() {
                q.push((k.as_str(), v.to_string()));
            }
            let qs: Vec<String> = q
                .iter()
                .map(|(k, v)| format!("{k}={}", urlencoding::encode(v)))
                .collect();
            let v = self
                .get_json(&format!("_all_docs?{}", qs.join("&")))
                .await?;
            // a list that cannot be read is not an empty vault, and a file that cannot be read is not a deleted one
            for row in rows_of(&v, "rows")? {
                if let Some(e) = self.readable(&row["doc"])? {
                    out.push(e);
                }
            }
        }
        Ok((out, seq))
    }

    /// A file's entry, or an error that names the document: one that cannot be read (another passphrase, a format
    /// this server does not know) must not be taken for a file that is gone. A deleted one is passed over.
    fn readable(&self, doc: &Value) -> Result<Option<Entry>> {
        match self.entry_of(doc) {
            Ok(e) => Ok(e),
            Err(_) if doc["deleted"].as_bool() == Some(true) || doc["_deleted"].as_bool() == Some(true) => Ok(None),
            Err(e) => bail!("a file of the vault cannot be read (document {}): {e}", doc["_id"].as_str().unwrap_or("?")),
        }
    }

    /// Files changed since `since`, and the sequence to ask from next time. With `wait`, waits up to that many
    /// seconds for a change first (long polling). The feed is asked for names only, and the changed files'
    /// documents are fetched after it: the pieces of the files (most of what changes) are never downloaded here.
    pub async fn changes(&self, since: &str, wait: Option<u64>) -> Result<(Vec<Entry>, String)> {
        let mut url = format!("_changes?since={}", urlencoding::encode(since));
        if let Some(s) = wait {
            url.push_str(&format!("&feed=longpoll&timeout={}", s * 1000));
        }
        let v = self.get_json(&url).await?;
        let seq = seq_of(&v["last_seq"])?;
        let mut out = Vec::new();
        let mut ids: Vec<String> = Vec::new();
        let gone = |id: &str| Entry { id: id.to_string(), rev: String::new(), path: String::new(), ctime: 0, mtime: 0, size: 0, kind: String::new(), children: vec![], deleted: true };
        for row in rows_of(&v, "results")? {
            let id = row["id"].as_str().unwrap_or("");
            if id.is_empty() || id.starts_with("h:") || id.starts_with('_') {
                continue;
            }
            if row["deleted"].as_bool() == Some(true) {
                // removed from the database (not LiveSync's own way of deleting): known only by its id
                out.push(gone(id));
            } else if !ids.iter().any(|i| i == id) {
                ids.push(id.to_string());
            }
        }
        for part in ids.chunks(500) {
            let v = self.post_json("_all_docs?include_docs=true", &json!({"keys": part}), LIST_REPLY).await?;
            for row in rows_of(&v, "rows")? {
                if row["doc"].is_object() {
                    if let Some(e) = self.readable(&row["doc"])? {
                        out.push(e);
                    }
                } else if let Some(id) = row["key"].as_str().or(row["id"].as_str()) {
                    // removed between the two requests
                    out.push(gone(id));
                }
            }
        }
        Ok((out, seq))
    }

    /// The pieces of a file in their order, or nothing where they come to more than `most` bytes together: the
    /// bytes that arrive are counted, a piece as often as the file names it, and the fetching ends at the limit.
    async fn chunks(&self, ids: &[String], most: u64) -> Result<Option<Vec<String>>> {
        let mut times: HashMap<&str, u64> = HashMap::new();
        for i in ids {
            *times.entry(i).or_default() += 1;
        }
        let mut bytes = 0u64;
        let mut count = |id: &str, piece: &str| {
            bytes = bytes.saturating_add((piece.len() as u64).saturating_mul(times.get(id).copied().unwrap_or(0)));
            bytes <= most
        };
        // what this file is made of is held here until it is put together: the remembered pieces may go meanwhile
        let mut have: HashMap<String, String> = HashMap::new();
        let mut missing: Vec<String> = Vec::new();
        {
            let mut cache = self.chunks.lock();
            for i in times.keys() {
                match cache.get(i) {
                    Some(piece) => {
                        if !count(i, &piece) {
                            return Ok(None);
                        }
                        have.insert(i.to_string(), piece);
                    }
                    None => missing.push(i.to_string()),
                }
            }
        }
        // some at a time, and fewer where an answer passes its limit: one piece alone that does is an error
        let (mut at, mut some) = (0, PIECES);
        while at < missing.len() {
            let part = &missing[at..missing.len().min(at + some)];
            let v = match self.post_json("_all_docs?include_docs=true", &json!({"keys": part}), PIECES_REPLY).await {
                Err(e) if e.downcast_ref::<TooLarge>().is_some() && part.len() > 1 => {
                    some = part.len() / 2;
                    continue;
                }
                answer => answer?,
            };
            at += part.len();
            let mut got: Vec<(String, String)> = Vec::new();
            for row in rows_of(&v, "rows")? {
                let doc = &row["doc"];
                let Some(id) = doc["_id"].as_str() else {
                    continue;
                };
                let mut data = doc["data"].as_str().unwrap_or("").to_string();
                if doc["e_"].as_bool() == Some(true) || data.starts_with(livesync::PREFIX_HKDF) {
                    let key = self.key.as_ref().ok_or_else(|| {
                        anyhow!("the vault is encrypted, and no passphrase is set")
                    })?;
                    data = livesync::decrypt(key, &data)?;
                }
                got.push((id.to_string(), data));
            }
            let mut cache = self.chunks.lock();
            for (id, piece) in got {
                if !count(&id, &piece) {
                    return Ok(None);
                }
                cache.put(id.clone(), piece.clone());
                have.insert(id, piece);
            }
        }
        ids.iter()
            .map(|i| {
                have.get(i)
                    .cloned()
                    .ok_or_else(|| anyhow!("a piece of the file is missing in the vault ({i})"))
            })
            .collect::<Result<Vec<String>>>()
            .map(Some)
    }

    /// The content of a file.
    pub async fn read(&self, e: &Entry) -> Result<Vec<u8>> {
        #[cfg(not(test))]
        let limit = file_limit(memory_available());
        #[cfg(test)]
        let limit = 1 << 20;
        if e.size.max(0) as u64 > limit {
            bail!("{}: too large for this server ({} MB; it reads files up to {} MB with the memory it has)", e.path, e.size >> 20, limit >> 20);
        }
        // the size is what the vault says; what it sends is counted too (a binary file comes as base64, a third more)
        let most = if e.kind == "plain" { limit } else { limit / 3 * 4 + 4 * e.children.len() as u64 };
        let Some(pieces) = self.chunks(&e.children, most).await? else {
            bail!("{}: too large for this server (the vault sent more than the {} MB it reads with the memory it has)", e.path, limit >> 20);
        };
        if e.kind == "plain" {
            return Ok(pieces.concat().into_bytes());
        }
        let mut out = Vec::new();
        for p in pieces {
            if p.starts_with('%') {
                bail!("{}: stored in an encoding of older LiveSync versions; open and save it in Obsidian once", e.path);
            }
            out.extend(b64().decode(p.trim())?);
        }
        Ok(out)
    }

    /// A file as the vault holds it now: its document and every piece fetched again, none taken from what this
    /// server remembers. For reading back what was just written.
    pub async fn read_back(&self, path: &str) -> Result<Option<(Entry, Vec<u8>)>> {
        let Some(e) = self.find(path).await?.filter(|e| !e.deleted) else { return Ok(None) };
        self.chunks.lock().forget(&e.children);
        let data = self.read(&e).await?;
        Ok(Some((e, data)))
    }

    /// The current document of a path, if any.
    pub async fn find(&self, path: &str) -> Result<Option<Entry>> {
        let id = self.settings.document_id(path)?;
        match self.get_json(&id).await {
            Ok(doc) => self.entry_of(&doc),
            Err(e) if e.to_string().starts_with("404") => Ok(None),
            Err(e) => Err(e),
        }
    }

    fn chunk_id(&self, piece: &str) -> String {
        let mut h = Sha256::new();
        if self.settings.encrypt {
            h.update(self.settings.passphrase.as_bytes());
            h.update([0u8]);
        }
        h.update(piece.as_bytes());
        let digest = hex::encode(h.finalize());
        // "h:" for chunks, "h:+" for encrypted ones, as LiveSync names them (the rest is ours: a hash of the piece)
        format!(
            "h:{}rmf{}",
            if self.settings.encrypt { "+" } else { "" },
            &digest[..32]
        )
    }

    /// Writes a file (made or replaced), whatever the vault holds there. `mtime` in milliseconds.
    #[cfg(test)]
    pub async fn write(&self, path: &str, data: &[u8], mtime: i64) -> Result<()> {
        self.write_over(path, data, mtime, Over::Any).await
    }

    /// Writes a file over what the writer knows to be there, and nothing else: with a file in the vault that the
    /// writer has not seen (an edit that arrived a moment ago), nothing is written and the error says so.
    pub async fn write_over(&self, path: &str, data: &[u8], mtime: i64, over: Over<'_>) -> Result<()> {
        let text = is_text(path);
        let pieces: Vec<String> = if text {
            split_text(&String::from_utf8_lossy(data), TEXT_CHUNK)
        } else if data.is_empty() {
            Vec::new()
        } else {
            data.chunks(BINARY_CHUNK).map(|c| b64().encode(c)).collect()
        };
        let mut children = Vec::new();
        let mut docs = Vec::new();
        for p in &pieces {
            let id = self.chunk_id(p);
            if !children.contains(&id) {
                let mut doc = json!({"_id": id, "type": "leaf", "data": p});
                if let Some(key) = &self.key {
                    doc["data"] = Value::String(livesync::encrypt(key, p));
                    doc["e_"] = Value::Bool(true);
                }
                docs.push(doc);
            }
            children.push(id);
        }
        if !docs.is_empty() {
            // a chunk that exists already has the same content: its conflict is ignored. Any other refusal means a
            // piece of the file is not in the vault, and the file is not written
            let v = self.post_json("_bulk_docs", &json!({"docs": docs}), LIST_REPLY).await?;
            for row in rows_of(&v, "")? {
                if let Some(error) = row["error"].as_str().filter(|e| *e != "conflict") {
                    bail!("{path}: the vault refused a piece of the file ({error}: {})", row["reason"].as_str().unwrap_or(""));
                }
            }
            let mut cache = self.chunks.lock();
            for (id, p) in children.iter().zip(&pieces) {
                cache.put(id.clone(), p.clone());
            }
        }
        let id = self.settings.document_id(path)?;
        let kind = if text { "plain" } else { "newnote" };
        for _ in 0..3 {
            let old = self.find(path).await?;
            over.check(path, old.as_ref())?;
            let ctime = old
                .as_ref()
                .filter(|o| !o.deleted)
                .map(|o| o.ctime)
                .unwrap_or(mtime);
            let mut doc = json!({"_id": id, "path": path, "children": children, "ctime": ctime, "mtime": mtime, "size": data.len(), "type": kind, "eden": {}});
            if let Some(o) = &old {
                doc["_rev"] = Value::String(o.rev.clone());
            }
            self.seal_meta(&mut doc)?;
            if self.put_json(&id, &doc).await?.is_some() {
                return Ok(());
            }
            // it changed between the look and the write: the next look says whether that is one the writer knows
        }
        bail!("{path}: the vault kept changing while it was being written")
    }

    /// With hidden paths, path, times, size and chunk list go into `path`, encrypted, as LiveSync stores them.
    fn seal_meta(&self, doc: &mut Value) -> Result<()> {
        let id = doc["_id"].as_str().unwrap_or("");
        if !id.starts_with(livesync::PREFIX_OBFUSCATED) {
            return Ok(());
        }
        let key = self
            .key
            .as_ref()
            .ok_or_else(|| anyhow!("hidden paths need the vault's passphrase"))?;
        let meta = json!({"path": doc["path"], "mtime": doc["mtime"], "ctime": doc["ctime"], "size": doc["size"], "children": doc["children"]});
        doc["path"] = Value::String(format!(
            "{PREFIX_META}{}",
            livesync::encrypt(key, &meta.to_string())
        ));
        doc["mtime"] = json!(0);
        doc["ctime"] = json!(0);
        doc["size"] = json!(0);
        doc["children"] = json!([]);
        Ok(())
    }

    /// Deletes a file as LiveSync does: the document stays, marked deleted.
    #[cfg(test)]
    pub async fn delete(&self, path: &str) -> Result<bool> {
        self.delete_over(path, Over::Any).await
    }

    /// Deletes a file as LiveSync does (the document stays, marked deleted), when it is the one the caller knows
    /// to be there: one that changed since is left.
    pub async fn delete_over(&self, path: &str, over: Over<'_>) -> Result<bool> {
        for _ in 0..3 {
            let Some(old) = self.find(path).await? else {
                return Ok(false);
            };
            if old.deleted {
                return Ok(false);
            }
            over.check(path, Some(&old))?;
            let now = chrono::Utc::now().timestamp_millis();
            let mut doc = json!({"_id": old.id, "_rev": old.rev, "path": old.path, "children": old.children, "ctime": old.ctime, "mtime": now, "size": old.size, "type": old.kind, "eden": {}, "deleted": true});
            self.seal_meta(&mut doc)?;
            if self.put_json(&old.id, &doc).await?.is_some() {
                return Ok(true);
            }
        }
        bail!("{path}: the vault kept changing while it was being deleted")
    }
}

/// What a writer knows of the file it is about to write over or delete.
#[derive(Clone, Copy, Debug)]
pub enum Over<'a> {
    /// nothing: whatever is there is replaced
    Any,
    /// the revision it read
    Rev(&'a str),
    /// that the vault has no file there
    Absent,
}

/// How the error of a write that found a newer file starts.
pub const CHANGED: &str = "changed in the vault a moment ago";

impl Over<'_> {
    pub fn check(&self, path: &str, now: Option<&Entry>) -> Result<()> {
        let there = now.filter(|e| !e.deleted);
        let same = match self {
            Over::Any => true,
            Over::Rev(rev) => there.is_some_and(|e| e.rev == *rev),
            Over::Absent => there.is_none(),
        };
        if !same {
            bail!("{path} {CHANGED}: it is left as it is there, and read again at the next pass");
        }
        Ok(())
    }
}

/// An answer's body as JSON. An answer that says it went well and is not JSON is an error, never "nothing there".
fn answer(status: reqwest::StatusCode, body: &[u8]) -> Result<Value> {
    match serde_json::from_slice(body) {
        Ok(v) => Ok(v),
        Err(_) if !status.is_success() => Ok(Value::Null),
        Err(e) => bail!("the vault's database answered {} with something that is not JSON ({} bytes: {e})", status.as_u16(), body.len()),
    }
}

/// The list an answer must hold (`key` "" for an answer that is the list itself).
fn rows_of<'a>(v: &'a Value, key: &str) -> Result<&'a [Value]> {
    let list = if key.is_empty() { v } else { &v[key] };
    list.as_array().map(|a| a.as_slice()).ok_or_else(|| anyhow!("the vault's database answered without its list{}", if key.is_empty() { String::new() } else { format!(" of {key}") }))
}

/// Where the database's changes stand. An answer without it is an error: read as "from the start", it would bring
/// the whole database again.
fn seq_of(v: &Value) -> Result<String> {
    match v {
        Value::String(s) if !s.is_empty() => Ok(s.clone()),
        Value::Number(n) => Ok(n.to_string()),
        _ => bail!("the vault's database did not say where its changes stand"),
    }
}

/// Text in pieces of at most `max` characters, cut after a line break where there is one.
fn split_text(text: &str, max: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut count = 0;
    for line in text.split_inclusive('\n') {
        for c in line.chars() {
            if count == max {
                out.push(std::mem::take(&mut cur));
                count = 0;
            }
            cur.push(c);
            count += 1;
        }
        if count > max / 2 {
            out.push(std::mem::take(&mut cur));
            count = 0;
        }
    }
    if !cur.is_empty() || out.is_empty() {
        out.push(cur);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A vault in the server's own network opens for an administrator and is refused for any other account, before
    /// a request is sent and whatever the address is written as.
    #[tokio::test]
    async fn only_an_administrator_s_vault_may_be_in_the_server_s_network() {
        use crate::integrations::net::Reach;
        let url = super::super::fakecouch::start().await;
        let db = format!("reach-{}", uuid::Uuid::new_v4().simple());
        reqwest::Client::new().put(format!("{url}/{db}")).basic_auth("admin", Some("admin")).send().await.unwrap();
        reqwest::Client::new().put(format!("{url}/{db}/obsydian_livesync_version")).basic_auth("admin", Some("admin")).json(&json!({"version": 12, "type": "versioninfo"})).send().await.unwrap();
        let s = Settings { couchdb_uri: url.clone(), couchdb_user: "admin".into(), couchdb_password: "admin".into(), couchdb_dbname: db, ..Default::default() };
        let mut admin = crate::user::User::new("owner", "pw").unwrap();
        admin.is_admin = true;
        let guest = crate::user::User::new("guest", "pw").unwrap();
        assert!(Vault::open(s.clone(), Reach::of(&admin)).await.is_ok(), "an administrator's vault on the server's network opens");
        let by_address = Vault::open(s.clone(), Reach::of(&guest)).await;
        assert!(by_address.is_err(), "another account's is refused");
        let by_name = Vault::open(Settings { couchdb_uri: url.replace("127.0.0.1", "localhost"), ..s }, Reach::of(&guest)).await;
        assert!(by_name.is_err(), "by name too");
    }

    /// A file whose document cannot be read is not taken for a file that is gone: the listing and the change feed
    /// stop with its name. The feed brings the changed files without their documents in it.
    #[tokio::test]
    async fn a_file_that_cannot_be_read_stops_the_listing() {
        let url = super::super::fakecouch::start().await;
        let db = format!("unreadable-{}", uuid::Uuid::new_v4().simple());
        reqwest::Client::new().put(format!("{url}/{db}")).basic_auth("admin", Some("admin")).send().await.unwrap();
        // as LiveSync marks a database it sets up
        reqwest::Client::new().put(format!("{url}/{db}/obsydian_livesync_version")).basic_auth("admin", Some("admin")).json(&json!({"version": 12, "type": "versioninfo"})).send().await.unwrap();
        let s = Settings { couchdb_uri: url, couchdb_user: "admin".into(), couchdb_password: "admin".into(), couchdb_dbname: db, encrypt: true, passphrase: "vault-pass".into(), use_path_obfuscation: true, e2ee_algorithm: "v2".into(), ..Default::default() };
        let v = Vault::open(s, crate::integrations::net::Reach::ANY).await.unwrap();
        v.write("Notes/Good.md", b"good", 1_700_000_000_000).await.unwrap();
        let (files, since) = v.list().await.unwrap();
        assert_eq!(files.iter().map(|e| e.path.as_str()).collect::<Vec<_>>(), ["Notes/Good.md"]);
        // the feed: the file that changed, with its pieces, and nothing for the pieces themselves
        v.write("Notes/Good.md", b"good, and changed", 1_700_000_001_000).await.unwrap();
        let (changed, next) = v.changes(&since, None).await.unwrap();
        assert!(changed.len() == 1 && v.read(&changed[0]).await.unwrap() == b"good, and changed" && next != since, "{changed:?}");
        assert!(v.changes(&next, None).await.unwrap().0.is_empty());
        // written with another passphrase
        let mut doc = json!({"_id": "f:0123", "type": "plain", "path": format!("{PREFIX_META}not what this passphrase opens"), "children": [], "ctime": 0, "mtime": 0, "size": 0, "eden": {}});
        let rev = v.put_json("f:0123", &doc).await.unwrap().unwrap();
        let said = v.list().await.unwrap_err().to_string();
        assert!(said.contains("cannot be read") && said.contains("f:0123"), "{said}");
        assert!(v.changes(&next, None).await.unwrap_err().to_string().contains("f:0123"));
        // deleted, it is passed over
        doc["_rev"] = rev.into();
        doc["deleted"] = true.into();
        v.put_json("f:0123", &doc).await.unwrap().unwrap();
        assert_eq!(v.list().await.unwrap().0.len(), 1);
        assert!(v.changes(&next, None).await.unwrap().0.is_empty());
    }

    /// An answer larger than its limit is given up while it arrives and is an error that says so: the list of a
    /// vault, the wait for a change, and the pieces of one file.
    #[tokio::test]
    async fn an_answer_over_its_limit_is_an_error() {
        use axum::routing::get;
        let url = super::super::fakecouch::start().await;
        let db = format!("large-{}", uuid::Uuid::new_v4().simple());
        reqwest::Client::new().put(format!("{url}/{db}")).basic_auth("admin", Some("admin")).send().await.unwrap();
        reqwest::Client::new().put(format!("{url}/{db}/obsydian_livesync_version")).basic_auth("admin", Some("admin")).json(&json!({"version": 12, "type": "versioninfo"})).send().await.unwrap();
        let s = Settings { couchdb_uri: url, couchdb_user: "admin".into(), couchdb_password: "admin".into(), couchdb_dbname: db, ..Default::default() };
        let writer = Vault::open(s.clone(), crate::integrations::net::Reach::ANY).await.unwrap();
        // no two pieces alike, so each piece is its own document
        let bytes = |n: u32| (0..n).map(|i: u32| (i ^ (i >> 8) ^ (i >> 16).wrapping_mul(31)) as u8).collect::<Vec<u8>>();
        // six pieces that pass the limit of one answer together: they are asked for fewer at a time, and the file reads
        let several = bytes(600 << 10);
        writer.write("Media/several.bin", &several, 1_700_000_000_000).await.unwrap();
        // a file larger than this server reads (1 MB in the tests) is refused by its size, before a piece is asked for
        writer.write("Media/big.bin", &bytes((1 << 20) + (200 << 10)), 1_700_000_000_000).await.unwrap();
        writer.write("Notes/Small.md", b"small", 1_700_000_000_000).await.unwrap();
        // opened again, so no piece is remembered from the writing
        let mut v = Vault::open(s, crate::integrations::net::Reach::ANY).await.unwrap();
        let (files, _) = v.list().await.unwrap();
        let of = |p: &str| files.iter().find(|e| e.path == p).unwrap().clone();
        assert_eq!(v.read(&of("Notes/Small.md")).await.unwrap(), b"small");
        assert!(of("Media/several.bin").children.len() as u64 * (130 << 10) > PIECES_REPLY, "the pieces pass one answer's limit");
        assert!(v.read(&of("Media/several.bin")).await.unwrap() == several);
        let said = v.read(&of("Media/big.bin")).await.map(|d| format!("read {} bytes", d.len())).unwrap_or_else(|e| e.to_string());
        assert_eq!(said, "Media/big.bin: too large for this server (1 MB; it reads files up to 1 MB with the memory it has)");
        assert!(v.chunks.lock().held.len() <= 7, "no piece of the refused file was fetched");
        // the limit follows the memory that is free: a quarter of it, between 16 MB and 1 GB
        assert_eq!(file_limit(None), 256 << 20);
        assert_eq!(file_limit(Some(2 << 30)), 512 << 20);
        assert_eq!(file_limit(Some(32 << 20)), 16 << 20);
        assert_eq!(file_limit(Some(64 << 30)), 1 << 30);
        // what the vault sends is counted, whatever size the entry names: the same file under a small size, and a file
        // that names its pieces again and again
        let said = v.read(&Entry { size: 10, ..of("Media/big.bin") }).await.map(|d| format!("read {} bytes", d.len())).unwrap_or_else(|e| e.to_string());
        assert_eq!(said, "Media/big.bin: too large for this server (the vault sent more than the 1 MB it reads with the memory it has)");
        let again = Entry { size: 10, children: std::iter::repeat_n(of("Media/several.bin").children, 3).flatten().collect(), ..of("Media/several.bin") };
        assert!(v.read(&again).await.unwrap_err().to_string().contains("the vault sent more than the 1 MB"));
        // the memory: the container's limit before the system's, and the lesser of the two
        let dir = tempfile::tempdir().unwrap();
        let (group, meminfo) = (dir.path().join("group"), dir.path().join("meminfo"));
        std::fs::create_dir_all(group.join("memory")).unwrap();
        assert_eq!(memory_available_in(&group, &meminfo), None);
        std::fs::write(&meminfo, "MemTotal:  8000000 kB\nMemAvailable:    4194304 kB\n").unwrap();
        assert_eq!(memory_available_in(&group, &meminfo), Some(4 << 30));
        std::fs::write(group.join("memory/memory.limit_in_bytes"), "9223372036854771712\n").unwrap();
        assert_eq!(memory_available_in(&group, &meminfo), Some(4 << 30), "version 1 with no limit");
        std::fs::write(group.join("memory/memory.limit_in_bytes"), "1073741824\n").unwrap();
        std::fs::write(group.join("memory/memory.usage_in_bytes"), "268435456\n").unwrap();
        assert_eq!(memory_available_in(&group, &meminfo), Some(768 << 20), "version 1");
        std::fs::write(group.join("memory.max"), "max\n").unwrap();
        assert_eq!(memory_available_in(&group, &meminfo), Some(768 << 20), "version 2 with no limit");
        std::fs::write(group.join("memory.max"), "536870912\n").unwrap();
        std::fs::write(group.join("memory.current"), "134217728\n").unwrap();
        assert_eq!(memory_available_in(&group, &meminfo), Some(384 << 20), "version 2 before version 1");
        std::fs::write(&meminfo, "MemAvailable:    102400 kB\n").unwrap();
        assert_eq!(memory_available_in(&group, &meminfo), Some(100 << 20), "the system has less");
        assert!(memory_available().is_none_or(|m| m > 0));
        assert_eq!((Pieces::new(None).cap, Pieces::new(Some(2 << 30)).cap, Pieces::new(Some(1 << 20)).cap), (64 << 20, 128 << 20, 4 << 20));

        // a database that never stops answering: the list and the wait end at their limits
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endless = format!("http://{}", listener.local_addr().unwrap());
        let stream = || async { axum::body::Body::from_stream(futures::stream::repeat_with(|| Ok::<_, std::io::Error>(bytes::Bytes::from(vec![b' '; 64 << 10])))) };
        tokio::spawn(async move { axum::serve(listener, axum::Router::new().fallback(get(stream))).await.unwrap() });
        let poller = Poller { db: format!("{endless}/db"), ..v.poller() };
        assert!(poller.wait("0", 1).await.unwrap_err().to_string().contains("larger than 1 MB"));
        v.db = format!("{endless}/db");
        let said = v.list().await.unwrap_err().to_string();
        assert_eq!(said, format!("the vault's database sent an answer larger than {} MB", LIST_REPLY >> 20));
    }

    /// The pieces a vault remembers stay under their limit however many files are read, the ones used longest ago
    /// going first, and a file larger than the limit still reads whole.
    #[tokio::test]
    async fn the_remembered_pieces_stay_under_their_limit() {
        let url = super::super::fakecouch::start().await;
        let db = format!("pieces-{}", uuid::Uuid::new_v4().simple());
        reqwest::Client::new().put(format!("{url}/{db}")).basic_auth("admin", Some("admin")).send().await.unwrap();
        reqwest::Client::new().put(format!("{url}/{db}/obsydian_livesync_version")).basic_auth("admin", Some("admin")).json(&json!({"version": 12, "type": "versioninfo"})).send().await.unwrap();
        let s = Settings { couchdb_uri: url, couchdb_user: "admin".into(), couchdb_password: "admin".into(), couchdb_dbname: db, ..Default::default() };
        let v = Vault::open(s, crate::integrations::net::Reach::ANY).await.unwrap();
        let cap = 300 << 10;
        v.chunks.lock().cap = cap;
        // forty files of about 150 kB each, no two pieces alike: twenty times the limit in all
        let content = |n: u32| (0..110u32 << 10).map(|i| (i ^ (i >> 8) ^ n.wrapping_mul(131)) as u8).collect::<Vec<u8>>();
        for n in 0..40 {
            v.write(&format!("Media/{n}.bin"), &content(n), 1_700_000_000_000).await.unwrap();
            assert!(v.chunks.lock().bytes <= cap, "after writing file {n}");
        }
        let (files, _) = v.list().await.unwrap();
        assert_eq!(files.len(), 40);
        for e in &files {
            let n: u32 = e.path.trim_start_matches("Media/").trim_end_matches(".bin").parse().unwrap();
            assert!(v.read(e).await.unwrap() == content(n), "{}", e.path);
            let held = v.chunks.lock();
            assert!(held.bytes <= cap && held.bytes == held.held.values().map(|(p, _)| p.len()).sum::<usize>(), "after reading {}", e.path);
        }
        // the file read last is still remembered, the first one is not
        let (last, first) = (files.last().unwrap(), &files[0]);
        {
            let mut held = v.chunks.lock();
            assert!(last.children.iter().all(|c| held.get(c).is_some()) && first.children.iter().any(|c| held.get(c).is_none()));
        }
        // a file of more than the limit: read whole, though not all of it is remembered
        let large = (0..600u32 << 10).map(|i| (i ^ (i >> 8) ^ (i >> 16).wrapping_mul(31)) as u8).collect::<Vec<u8>>();
        v.write("Media/large.bin", &large, 1_700_000_000_000).await.unwrap();
        let e = v.find("Media/large.bin").await.unwrap().unwrap();
        assert!(v.read(&e).await.unwrap() == large && v.chunks.lock().bytes <= cap);
    }

    /// An answer that cannot be read is an error, never an empty vault or "from the start".
    #[test]
    fn answers_that_cannot_be_read_are_errors() {
        let ok = reqwest::StatusCode::OK;
        assert_eq!(answer(ok, br#"{"rows": []}"#).unwrap(), json!({"rows": []}));
        assert!(answer(ok, b"<html>the proxy is restarting</html>").unwrap_err().to_string().contains("not JSON"));
        assert!(answer(ok, b"").is_err());
        // a refusal keeps its own status and reason, with or without a body that reads
        assert_eq!(answer(reqwest::StatusCode::BAD_GATEWAY, b"<html>").unwrap(), Value::Null);
        assert!(rows_of(&json!({"rows": [1, 2]}), "rows").unwrap().len() == 2 && rows_of(&json!([{"ok": true}]), "").unwrap().len() == 1);
        assert!(rows_of(&json!({}), "rows").is_err() && rows_of(&Value::Null, "results").is_err() && rows_of(&json!({"error": "x"}), "").is_err());
        assert_eq!(seq_of(&json!("12-abc")).unwrap(), "12-abc");
        assert_eq!(seq_of(&json!(7)).unwrap(), "7");
        assert!(seq_of(&Value::Null).is_err() && seq_of(&json!("")).is_err());
    }

    #[test]
    fn newer_vaults_are_refused() {
        assert!(check_version(&json!({"version": 12, "type": "versioninfo"})).is_ok());
        assert!(check_version(&json!({"version": 13, "used_features": ["nfc-path-identity-v1"]})).is_ok());
        assert!(check_version(&json!({"version": 14})).is_err());
        assert!(check_version(&json!({"version": 13, "used_features": ["something-new-v1"]})).unwrap_err().to_string().contains("something-new-v1"));
    }

    #[test]
    fn text_is_cut_at_lines_and_put_back_whole() {
        let text = "line one\n".repeat(300) + "end ✔";
        let pieces = split_text(&text, 1000);
        assert!(pieces.len() > 1 && pieces.iter().all(|p| p.chars().count() <= 1000));
        assert_eq!(pieces.concat(), text);
        assert_eq!(split_text("", 1000), [""]);
        assert!(
            is_text("a/b.md")
                && is_text("x.svg")
                && !is_text("x.pdf")
                && !is_text("rMObsidian settings.json")
        );
    }

    /// Against a CouchDB named in RM_TEST_COUCHDB (http://admin:admin@127.0.0.1:5984), with LiveSync's own code
    /// reading and writing the same database (tests/livesync/xcheck.sh): skipped when it is not set.
    #[tokio::test]
    #[ignore]
    async fn vault_against_couchdb() {
        let Ok(url) = std::env::var("RM_TEST_COUCHDB") else {
            return;
        };
        let db = std::env::var("RM_TEST_COUCHDB_DB").unwrap_or_else(|_| "vault".into());
        let (user, pass) = (
            std::env::var("RM_TEST_COUCHDB_USER").unwrap_or_else(|_| "admin".into()),
            std::env::var("RM_TEST_COUCHDB_PASSWORD").unwrap_or_else(|_| "admin".into()),
        );
        let s = Settings {
            couchdb_uri: url,
            couchdb_user: user,
            couchdb_password: pass,
            couchdb_dbname: db,
            encrypt: true,
            passphrase: "vault-pass".into(),
            use_path_obfuscation: true,
            e2ee_algorithm: "v2".into(),
            ..Default::default()
        };
        let v = Vault::open(s, crate::integrations::net::Reach::ANY).await.unwrap();
        v.write(
            "From rmfakecloud/Note.md",
            "# From the server ✔\n".as_bytes(),
            1_700_000_000_000,
        )
        .await
        .unwrap();
        v.write(
            "From rmfakecloud/pic.bin",
            &[9, 8, 7, 6, 5],
            1_700_000_000_000,
        )
        .await
        .unwrap();
        let (files, _) = v.list().await.unwrap();
        let note = files
            .iter()
            .find(|e| e.path == "From rmfakecloud/Note.md")
            .unwrap();
        assert_eq!(
            v.read(note).await.unwrap(),
            "# From the server ✔\n".as_bytes()
        );
        // what LiveSync wrote, if the cross-check put it there
        if let Some(e) = files.iter().find(|e| e.path == "Notes/Hello.md") {
            assert_eq!(
                String::from_utf8(v.read(e).await.unwrap()).unwrap(),
                "# Hi\nfrom LiveSync ✔"
            );
        }
        if let Some(e) = files.iter().find(|e| e.path == "img.bin") {
            assert_eq!(v.read(e).await.unwrap(), [0, 1, 2, 3, 4, 5]);
        }
        // a deletion LiveSync made shows as deleted; one made here too
        if let Some(e) = files.iter().find(|e| e.path == "Gone.md") {
            assert!(e.deleted, "{e:?}");
        }
        assert!(v.delete("From rmfakecloud/pic.bin").await.unwrap());
        assert!(
            v.find("From rmfakecloud/pic.bin")
                .await
                .unwrap()
                .unwrap()
                .deleted
        );
        assert!(
            !v.delete("From rmfakecloud/pic.bin").await.unwrap(),
            "deleting twice changes nothing"
        );
        // the changes feed brings what changed since a sequence
        let (_, seq) = v.list().await.unwrap();
        v.write("From rmfakecloud/Later.md", b"later", 1_700_000_000_001)
            .await
            .unwrap();
        let (changed, _) = v.changes(&seq, None).await.unwrap();
        assert_eq!(
            changed.iter().map(|e| e.path.as_str()).collect::<Vec<_>>(),
            ["From rmfakecloud/Later.md"]
        );
    }
}
