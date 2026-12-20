//! Sync 1.5 blob storage: content addressed files plus the `root` pointer with its generation.
//!
//! The generation is derived from the size of `.root.history`: every root update appends one
//! 86 byte line (`<RFC3339 time> <64 hex hash>\n`).

use super::{file_stamp, tree, write_atomic, Storage};
use crate::config::STORAGE_EXPIRATION_MINUTES;
use crate::util::{crc_to_b64, sanitize};
use anyhow::{anyhow, bail, Result};
use chrono::{DateTime, Utc};
use hmac::{Hmac, Mac};
use sha2::Sha256;
use std::io::{Read, Write};

/// The largest blob read as an index to check its schema 3 name; a real index is far smaller.
const MAX_INDEX_CHECK: u64 = 64 << 20;

/// Whether the file at `path` holds what the blob name `id` says: its SHA-256, or for a schema 3 index the hash of
/// its rows' hashes. `None` when the name is not a hash (64 lowercase hex), so there is nothing to compare.
pub fn content_matches(id: &str, path: &Path) -> Result<Option<bool>> {
    use sha2::Digest;
    if id.len() != 64 || !id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        return Ok(None);
    }
    let mut f = std::fs::File::open(path)?;
    let mut h = Sha256::new();
    std::io::copy(&mut f, &mut h)?;
    if hex::encode(h.finalize()) == id {
        return Ok(Some(true));
    }
    if std::fs::metadata(path)?.len() > MAX_INDEX_CHECK {
        return Ok(Some(false));
    }
    let data = std::fs::read(path)?;
    Ok(Some(match rmapi::sync::Index::parse(&data) {
        Ok(mut ix) if ix.schema == rmapi::sync::Schema::V3 => rmapi::sync::index::hash_of_hashes(&mut ix.entries).is_ok_and(|x| x == id),
        _ => false,
    }))
}
use std::path::{Path, PathBuf};

/// Blobs refused since the server started because another blob is stored under their name.
static TAKEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// How many blobs were refused since the server started because another blob is stored under their name.
#[cfg(test)]
pub fn taken_count() -> u64 {
    TAKEN.load(std::sync::atomic::Ordering::Relaxed)
}

/// Whether two indexes list the same rows (id, hash and type) in the same schema. Under schema 3 an index is named
/// by its rows' hashes only, so a root or a document index whose sizes are corrected keeps its name, and one of them
/// may replace the other. Rows with other ids under the same name are another document's index.
pub fn same_rows(a: &[u8], b: &[u8]) -> bool {
    let rows = |d: &[u8]| {
        rmapi::sync::Index::parse(d).ok().map(|ix| {
            let mut v: Vec<(String, String, String)> = ix.entries.into_iter().map(|e| (e.id, e.hash, e.kind)).collect();
            v.sort();
            (ix.schema, v)
        })
    };
    matches!((rows(a), rows(b)), (Some(x), Some(y)) if x == y)
}

/// A blob about to be stored: its bytes, or a file that holds them.
#[derive(Clone, Copy)]
pub enum NewBlob<'a> {
    Bytes(&'a [u8]),
    File(&'a Path),
}

pub const ROOT_BLOB: &str = "root";
const HISTORY_FILE: &str = ".root.history";
const CACHED_TREE: &str = ".tree";
pub const READ_SCOPE: &str = "read";
pub const WRITE_SCOPE: &str = "write";
const HISTORY_LINE: i64 = 86;
/// A device's root waiting for the owner's OK: `<hash> <documents before> <documents after> <time>`.
const HELD_FILE: &str = ".root.held";

/// A root hash: 64 lowercase hex characters, as every client and this server write it.
pub fn is_root_hash(h: &[u8]) -> bool {
    h.len() == 64 && h.iter().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(b))
}

/// The hours of root history a device's new root is compared with ([`Storage::check_device_root`]).
pub const HOLD_WINDOW_HOURS: i64 = 24;
/// The fewest roots of the history a device's new root is compared with, however old.
pub const HOLD_WINDOW_ROOTS: usize = 20;

/// Whether a root that goes from `before` to `after` documents waits for the owner: one that takes away every
/// document of five or more, or nine in ten of fifty or more.
pub fn root_drop_held(before: usize, after: usize) -> bool {
    (after == 0 && before >= 5) || (before >= 50 && after * 10 < before)
}

/// One line of the root history.
#[derive(Debug, Clone, PartialEq)]
pub struct HistoryLine {
    pub generation: i64,
    pub time: String,
    pub hash: String,
}

#[derive(Debug, PartialEq)]
pub enum BlobError {
    NotFound,
    /// The root moved on; carries the current generation.
    WrongGeneration(i64),
    /// A device's root that would take away every document, or nearly every one, waits for the owner.
    Held { before: usize, after: usize },
    /// Another blob, which is what the name says, is stored under this name.
    Taken,
}
impl std::fmt::Display for BlobError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BlobError::NotFound => write!(f, "not found"),
            BlobError::WrongGeneration(g) => write!(f, "wrong generation, current is {g}"),
            BlobError::Held { before, after } => write!(f, "a root that keeps {after} of {before} documents waits for the owner's OK"),
            BlobError::Taken => write!(f, "another blob is stored under this name"),
        }
    }
}
impl std::error::Error for BlobError {}

#[derive(Debug)]
pub struct LoadedBlob {
    pub path: PathBuf,
    pub generation: i64,
    pub size: u64,
    /// `crc32c=<base64>`
    pub hash: String,
}

/// What a blob url's signature covers, so it is told from every other use of the key.
const URL_MAC_LABEL: &[u8] = b"rmfakecloud-rs signed blob url v2\0";

/// The HMAC over the label and the url parameters, each preceded by its length, so no two lists of parameters give
/// the same input.
fn url_mac(parts: &[&str], key: &[u8]) -> Result<Hmac<Sha256>> {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).map_err(|e| anyhow!("{e}"))?;
    mac.update(URL_MAC_LABEL);
    mac.update(&(parts.len() as u64).to_be_bytes());
    for (i, s) in parts.iter().enumerate() {
        if s.is_empty() {
            bail!("index {i} is empty");
        }
        mac.update(&(s.len() as u64).to_be_bytes());
        mac.update(s.as_bytes());
    }
    Ok(mac)
}

/// HMAC over the url parameters, hex encoded.
pub fn sign_url_params(parts: &[&str], key: &[u8]) -> Result<String> {
    Ok(hex::encode(url_mac(parts, key)?.finalize().into_bytes()))
}

pub fn verify_url_params(parts: &[&str], exp: &str, signature: &str, key: &[u8]) -> Result<()> {
    let mac = url_mac(parts, key)?;
    let expiration: i64 = exp.parse()?;
    if expiration < Utc::now().timestamp() {
        bail!("expired");
    }
    let sig = hex::decode(signature).map_err(|_| anyhow!("wrong signature"))?;
    mac.verify_slice(&sig).map_err(|_| anyhow!("wrong signature"))
}

/// A user id that a signed url may carry: one path component that cleaning leaves as it is (dots stay, as in an
/// e-mail address).
pub fn is_url_uid(uid: &str) -> bool {
    crate::util::is_safe_component(uid) && crate::util::sanitize_uid(uid) == uid
}

/// A blob id that a signed url may carry: not empty, and with nothing that cleaning removes.
pub fn is_url_blob_id(id: &str) -> bool {
    !id.is_empty() && crate::util::sanitize(id) == id && !id.contains('\0')
}

pub fn file_crc32c(path: &Path) -> Result<u32> {
    let mut f = std::fs::File::open(path)?;
    let mut buf = vec![0u8; 1 << 16];
    let mut crc = 0u32;
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        crc = crc32c::crc32c_append(crc, &buf[..n]);
    }
    Ok(crc)
}

impl Storage {
    pub(crate) fn blob_path(&self, uid: &str, id: &str) -> Result<PathBuf> {
        let id = sanitize(id);
        if id.is_empty() {
            bail!("empty blob id");
        }
        Ok(self.blob_dir(uid)?.join(id))
    }

    pub fn blob_url(&self, uid: &str, blob_id: &str, write: bool) -> Result<(String, DateTime<Utc>)> {
        let exp = Utc::now() + chrono::Duration::minutes(STORAGE_EXPIRATION_MINUTES);
        let str_exp = exp.timestamp().to_string();
        let scope = if write { WRITE_SCOPE } else { READ_SCOPE };
        if !is_url_uid(uid) || !is_url_blob_id(blob_id) {
            bail!("invalid id");
        }
        let signature = sign_url_params(&[uid, blob_id, &str_exp, scope], &self.cfg.jwt_secret_key)?;
        let e = urlencoding::encode;
        // parameter order is the Go url.Values order (sorted by key)
        let url = format!(
            "{}/blobstorage?blobid={}&exp={}&scope={}&signature={}&uid={}",
            self.cfg.storage_url,
            e(blob_id),
            str_exp,
            scope,
            signature,
            e(uid)
        );
        Ok((url, exp))
    }

    /// Where a blob lives on disk (whether or not it exists yet).
    pub fn blob_file(&self, uid: &str, id: &str) -> Result<PathBuf> {
        self.blob_path(uid, id)
    }

    pub fn blob_exists(&self, uid: &str, id: &str) -> bool {
        self.blob_path(uid, id).map(|p| p.is_file()).unwrap_or(false)
    }

    fn history_generation(&self, uid: &str) -> Result<i64> {
        let p = self.blob_dir(uid)?.join(HISTORY_FILE);
        Ok(std::fs::metadata(p).map(|m| m.len() as i64 / HISTORY_LINE).unwrap_or(0))
    }

    /// Current generation of the root, 0 when nothing was ever stored.
    pub fn root_generation(&self, uid: &str) -> Result<i64> {
        let lock = self.root_lock(uid);
        let _g = lock.lock().unwrap();
        self.history_generation(uid)
    }

    /// The root hash and its generation, read together; an empty hash when there is no root yet.
    pub fn read_root(&self, uid: &str) -> Result<(String, i64)> {
        let lock = self.root_lock(uid);
        let _g = lock.lock().unwrap();
        let generation = self.history_generation(uid)?;
        match self.read_blob(uid, ROOT_BLOB) {
            Ok(b) => Ok((String::from_utf8_lossy(&b).trim().to_string(), generation)),
            Err(e) if e.downcast_ref::<BlobError>() == Some(&BlobError::NotFound) => Ok((self.restore_root_locked(uid)?.unwrap_or_default(), generation)),
            Err(e) => Err(e),
        }
    }

    /// The root history, oldest first.
    pub fn root_history(&self, uid: &str) -> Result<Vec<HistoryLine>> {
        let p = self.blob_dir(uid)?.join(HISTORY_FILE);
        let text = match std::fs::read_to_string(&p) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e.into()),
        };
        Ok(text
            .lines()
            .enumerate()
            .filter_map(|(i, l)| {
                let (time, hash) = l.split_once(' ')?;
                Some(HistoryLine { generation: i as i64 + 1, time: time.to_string(), hash: hash.trim().to_string() })
            })
            .collect())
    }

    /// When `root` is missing but its history is not: points `root` at the newest root of the history whose index is
    /// still stored, and logs it. None when there is no such root. Called with the root lock held.
    fn restore_root_locked(&self, uid: &str) -> Result<Option<String>> {
        let found = self.root_history(uid)?.into_iter().rev().find(|l| is_root_hash(l.hash.as_bytes()) && self.blob_exists(uid, &l.hash));
        let Some(line) = found else { return Ok(None) };
        let root_path = self.blob_dir(uid)?.join(ROOT_BLOB);
        write_atomic(&root_path, line.hash.as_bytes())?;
        self.mirrored(&root_path);
        tracing::warn!("the root of {uid} was missing: restored the root of generation {} ({}) from its history", line.generation, line.time);
        Ok(Some(line.hash))
    }

    /// Whether the account has a root history (a root was ever stored).
    pub fn has_root_history(&self, uid: &str) -> Result<bool> {
        Ok(self.history_generation(uid)? > 0)
    }

    /// The number of documents in a stored root index; an error when it is not a readable index.
    pub fn root_documents(&self, uid: &str, hash: &str) -> Result<usize> {
        Ok(self.root_rows(uid, hash)?.len())
    }

    /// The rows of the root index `hash`: (document id, its index's hash).
    pub(crate) fn root_rows(&self, uid: &str, hash: &str) -> Result<Vec<(String, String)>> {
        let data = self.read_blob(uid, hash)?;
        let index = rmapi::sync::Index::parse(&data).map_err(|e| anyhow!("the root index {hash} can not be read: {e}"))?;
        Ok(index.entries.into_iter().map(|e| (e.id, e.hash)).collect())
    }

    /// Whether the document whose index is `doc_hash` is in the trash, as its metadata says.
    fn in_trash(&self, uid: &str, doc_hash: &str) -> bool {
        let Ok(index) = self.read_blob(uid, doc_hash).map_err(|_| ()).and_then(|d| rmapi::sync::Index::parse(&d).map_err(|_| ())) else { return false };
        index.entries.iter().filter(|e| e.id.ends_with(".metadata")).any(|e| {
            self.read_blob(uid, &e.hash).ok().and_then(|m| serde_json::from_slice::<serde_json::Value>(&m).ok()).is_some_and(|v| v["parent"] == "trash")
        })
    }

    /// The roots a new root is compared with: those of the last [`HOLD_WINDOW_HOURS`] hours, and at least the last
    /// [`HOLD_WINDOW_ROOTS`], with the current root; each once.
    fn window_roots(&self, uid: &str) -> Result<Vec<String>> {
        let hist = self.root_history(uid)?;
        let since = (Utc::now() - chrono::Duration::hours(HOLD_WINDOW_HOURS)).format("%Y-%m-%dT%H:%M:%SZ").to_string();
        // the history's times are written in this one format, so they compare as text
        let recent = hist.iter().position(|l| l.time >= since).unwrap_or(hist.len());
        let start = recent.min(hist.len().saturating_sub(HOLD_WINDOW_ROOTS));
        let mut roots: Vec<String> = Vec::new();
        let current = self.read_root(uid)?.0;
        for h in hist[start..].iter().map(|l| l.hash.clone()).chain(std::iter::once(current)) {
            if is_root_hash(h.as_bytes()) && !roots.contains(&h) {
                roots.push(h);
            }
        }
        Ok(roots)
    }

    /// Holds a device's new root when it takes away every document or nearly all ([`root_drop_held`]) of a root of
    /// the recent window ([`Storage::window_roots`]), counting the documents outside the trash in that root and,
    /// of those, the ones the new root still has (in the trash or not). So a library emptied in steps, or moved to
    /// the trash and then emptied, is held; moving documents to the trash is not, and neither is emptying a trash
    /// whose documents were not outside it within the window. A held root is kept in `.root.held` for the owner
    /// (the web page or the `root allow` command) and logged.
    pub fn check_device_root(&self, uid: &str, hash: &str) -> Result<()> {
        if !is_root_hash(hash.as_bytes()) {
            bail!("'{hash}' is not a root hash");
        }
        let after_rows = self.root_rows(uid, hash)?;
        let kept: std::collections::HashSet<&str> = after_rows.iter().map(|(id, _)| id.as_str()).collect();
        let window: Vec<Vec<(String, String)>> = self.window_roots(uid)?.iter().filter_map(|r| self.root_rows(uid, r).ok()).collect();
        // the common case: every document of the window is still there (documents are read only past this)
        if window.iter().all(|rows| rows.iter().all(|(id, _)| kept.contains(id.as_str()))) {
            return Ok(());
        }
        // a document index is named by its content, so whether it is in the trash is read once per index
        let mut trashed: std::collections::HashMap<&str, bool> = std::collections::HashMap::new();
        let mut held: Option<(usize, usize)> = None;
        for rows in &window {
            let live: Vec<&str> = rows.iter().filter(|(_, h)| !*trashed.entry(h.as_str()).or_insert_with(|| self.in_trash(uid, h))).map(|(id, _)| id.as_str()).collect();
            let (before, after) = (live.len(), live.iter().filter(|id| kept.contains(*id)).count());
            if root_drop_held(before, after) && held.is_none_or(|(b, _)| before > b) {
                held = Some((before, after));
            }
        }
        if let Some((before, after)) = held {
            let held = self.blob_dir(uid)?.join(HELD_FILE);
            write_atomic(&held, format!("{hash} {before} {after} {}\n", Utc::now().format("%Y-%m-%dT%H:%M:%SZ")).as_bytes())?;
            tracing::warn!("a device of {uid} sent a root that keeps {after} of {before} documents of a recent root: held; `root allow {uid}` takes it, `root history {uid}` lists the roots");
            return Err(BlobError::Held { before, after }.into());
        }
        Ok(())
    }

    /// The held root, if any: (hash, documents before, documents after, time).
    pub fn held_root(&self, uid: &str) -> Result<Option<(String, usize, usize, String)>> {
        let p = self.blob_dir(uid)?.join(HELD_FILE);
        let Ok(text) = std::fs::read_to_string(&p) else { return Ok(None) };
        let f: Vec<&str> = text.split_whitespace().collect();
        match f[..] {
            [h, b, a, t] => Ok(Some((h.to_string(), b.parse().unwrap_or(0), a.parse().unwrap_or(0), t.to_string()))),
            _ => Ok(None),
        }
    }

    /// Forgets the held root: the current one stays.
    pub fn discard_held_root(&self, uid: &str) -> Result<()> {
        match std::fs::remove_file(self.blob_dir(uid)?.join(HELD_FILE)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        }
    }

    /// Makes a root of the history, or the held one, the current root: a new generation, so every device syncs it.
    pub fn set_root(&self, uid: &str, hash: &str) -> Result<i64> {
        let generation = self.root_generation(uid)?;
        let g = self.store_root(uid, hash.as_bytes(), generation)?;
        if self.held_root(uid)?.is_some_and(|h| h.0 == hash) {
            let _ = std::fs::remove_file(self.blob_dir(uid)?.join(HELD_FILE));
        }
        Ok(g)
    }

    pub fn load_blob(&self, uid: &str, id: &str) -> Result<LoadedBlob> {
        let mut generation = 0;
        if id == ROOT_BLOB {
            generation = self.root_generation(uid)?;
        }
        let path = self.blob_path(uid, id)?;
        let meta = match std::fs::metadata(&path) {
            Ok(m) if m.is_file() => m,
            _ => return Err(BlobError::NotFound.into()),
        };
        // the root changes in place; every other blob is content addressed, and its crc is kept
        let crc = if id == ROOT_BLOB { file_crc32c(&path)? } else { self.blob_crc(uid, id, &path, &meta)? };
        Ok(LoadedBlob { path, generation, size: meta.len(), hash: format!("crc32c={}", crc_to_b64(crc)) })
    }

    pub fn read_blob(&self, uid: &str, id: &str) -> Result<Vec<u8>> {
        let path = self.blob_path(uid, id)?;
        match std::fs::read(&path) {
            Ok(b) => Ok(b),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err(BlobError::NotFound.into()),
            Err(e) => Err(e.into()),
        }
    }

    /// Refuses to store `new` under `id` where another blob is stored that is what the name says: a blob is never
    /// replaced by other bytes, except an index whose rows stay the same and whose sizes change. A stored blob that
    /// is not what its name says (damaged, or under a name that is no hash) gives way. Each refusal is counted and
    /// logged.
    pub fn check_name_free(&self, uid: &str, id: &str, new: NewBlob) -> Result<()> {
        let p = self.blob_path(uid, id)?;
        if !p.is_file() || content_matches(id, &p)? != Some(true) {
            return Ok(());
        }
        let old_len = std::fs::metadata(&p)?.len();
        let new_bytes: Option<std::borrow::Cow<[u8]>> = match new {
            NewBlob::Bytes(b) => Some(b.into()),
            NewBlob::File(f) if std::fs::metadata(f)?.len() <= MAX_INDEX_CHECK => Some(std::fs::read(f)?.into()),
            NewBlob::File(_) => None,
        };
        let same = match (&new_bytes, new) {
            // what the name says: the bytes of the stored blob, which is what its name says too
            (Some(b), _) if rmapi::sync::index::sha256_hex(b) == id => true,
            (Some(b), _) if old_len <= MAX_INDEX_CHECK => {
                let old = std::fs::read(&p)?;
                old == **b || same_rows(&old, b)
            }
            (Some(_), _) => false,
            (None, NewBlob::File(f)) => content_matches(id, f)? == Some(true),
            (None, NewBlob::Bytes(_)) => unreachable!("bytes are always at hand"),
        };
        if same {
            return Ok(());
        }
        let n = TAKEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
        tracing::warn!("blob {id} of {uid}: another blob is stored under this name; refused ({n} refused since the start)");
        Err(BlobError::Taken.into())
    }

    /// Stores a (non root) blob from memory.
    pub fn store_blob(&self, uid: &str, id: &str, data: &[u8]) -> Result<()> {
        if id == ROOT_BLOB {
            bail!("the root needs a generation");
        }
        self.check_name_free(uid, id, NewBlob::Bytes(data))?;
        std::fs::create_dir_all(self.blob_dir(uid)?)?;
        let p = self.blob_path(uid, id)?;
        write_atomic(&p, data)?;
        self.remember_crc(uid, id, &p, crc32c::crc32c(data));
        self.mirrored(&p);
        Ok(())
    }

    /// Whether the blob named `id` is already stored with the content its name says; such a blob is kept, never
    /// replaced by an upload.
    pub fn blob_verifies(&self, uid: &str, id: &str) -> bool {
        self.blob_path(uid, id).is_ok_and(|p| p.is_file() && content_matches(id, &p).unwrap_or(None) == Some(true))
    }

    /// Stores a (non root) blob by moving an uploaded temp file in place.
    pub fn store_blob_file(&self, uid: &str, id: &str, tmp: &Path) -> Result<()> {
        self.store_blob_file_crc(uid, id, tmp, None)
    }

    /// The same, with the crc32c of the file when the caller computed it while writing it.
    pub fn store_blob_file_crc(&self, uid: &str, id: &str, tmp: &Path, crc: Option<u32>) -> Result<()> {
        if id == ROOT_BLOB {
            bail!("the root needs a generation");
        }
        self.check_name_free(uid, id, NewBlob::File(tmp))?;
        let p = self.blob_path(uid, id)?;
        // on disk before it has its name: a root names it only after this, so a power cut cannot leave a root that
        // names a short blob (the server's own blobs are written the same way, by write_atomic)
        std::fs::OpenOptions::new().write(true).open(tmp)?.sync_data()?;
        move_file(tmp, &p)?;
        if let Some(crc) = crc {
            self.remember_crc(uid, id, &p, crc);
        }
        self.mirrored(&p);
        Ok(())
    }

    /// Compare-and-set of the root hash. `last_gen` is the generation the client based its change on.
    /// Returns the new generation, or `BlobError::WrongGeneration` when somebody else synced in between.
    pub fn store_root(&self, uid: &str, root_hash: &[u8], last_gen: i64) -> Result<i64> {
        if !is_root_hash(root_hash) {
            bail!("'{}' is not a root hash", String::from_utf8_lossy(root_hash));
        }
        let hash = std::str::from_utf8(root_hash)?;
        if !self.blob_exists(uid, hash) {
            bail!("the root index {hash} is not stored");
        }
        let lock = self.root_lock(uid);
        let _g = lock.lock().unwrap();
        let dir = self.blob_dir(uid)?;
        std::fs::create_dir_all(&dir)?;
        let history_path = dir.join(HISTORY_FILE);
        // a root that went missing comes back from its history first, so a device can not start over from nothing
        // (before the history file is locked, which its reading would meet)
        if !dir.join(ROOT_BLOB).exists() && self.history_generation(uid)? > 0 {
            self.restore_root_locked(uid)?;
        }
        // read access as well: on Windows, locking a handle opened only for appending is refused (os error 5)
        let mut hist = std::fs::OpenOptions::new().read(true).append(true).create(true).open(&history_path)?;
        // cross process lock, other tools (and the Go server) lock the history file too
        hist.lock()?;
        let current = hist.metadata()?.len() as i64 / HISTORY_LINE;
        let root_path = dir.join(ROOT_BLOB);
        if current != last_gen && current > 0 && root_path.exists() {
            tracing::warn!("wrong generation, currentGen {current}, lastGen {last_gen}");
            return Err(BlobError::WrongGeneration(current).into());
        }
        let mut line = Vec::with_capacity(HISTORY_LINE as usize);
        line.extend_from_slice(Utc::now().format("%Y-%m-%dT%H:%M:%SZ ").to_string().as_bytes());
        line.extend_from_slice(root_hash);
        line.push(b'\n');
        hist.write_all(&line)?;
        hist.sync_data().ok();
        let generation = hist.metadata()?.len() as i64 / HISTORY_LINE;
        write_atomic(&root_path, root_hash)?;
        self.mirrored(&root_path);
        self.mirrored(&history_path);
        Ok(generation)
    }

    /// What a blob collector would find, without removing anything: the blobs that none of the last `keep` roots of
    /// the history (and the current root) reaches. A root or index that can not be read keeps everything (the
    /// report then says so), so a damaged history never makes blobs look unused.
    pub fn unreachable_blobs(&self, uid: &str, keep: usize) -> Result<BlobReport> {
        use rmapi::sync::index::{Index, DOC_TYPE};
        let mut roots: Vec<String> = self.root_history(uid)?.into_iter().rev().take(keep).map(|l| l.hash).collect();
        roots.push(self.read_root(uid)?.0);
        let mut reached: std::collections::HashSet<String> = std::collections::HashSet::new();
        let mut unreadable = 0usize;
        for root in roots.iter().filter(|r| !r.is_empty()) {
            if !reached.insert(root.clone()) {
                continue;
            }
            let Ok(index) = self.read_blob(uid, root).map_err(|e| e.to_string()).and_then(|d| Index::parse(&d).map_err(|e| e.to_string())) else {
                unreadable += 1;
                continue;
            };
            for doc in index.entries {
                if !reached.insert(doc.hash.clone()) || doc.kind != DOC_TYPE {
                    continue;
                }
                match self.read_blob(uid, &doc.hash).map_err(|e| e.to_string()).and_then(|d| Index::parse(&d).map_err(|e| e.to_string())) {
                    Ok(files) => reached.extend(files.entries.into_iter().map(|f| f.hash)),
                    Err(_) => unreadable += 1,
                }
            }
        }
        let mut report = BlobReport { roots: roots.iter().filter(|r| !r.is_empty()).count(), unreadable, ..Default::default() };
        for e in std::fs::read_dir(self.blob_dir(uid)?)? {
            let e = e?;
            let name = e.file_name().to_string_lossy().to_string();
            if !is_root_hash(name.as_bytes()) {
                continue;
            }
            let size = e.metadata().map(|m| m.len()).unwrap_or(0);
            report.blobs += 1;
            report.bytes += size;
            if !reached.contains(&name) {
                report.unreachable += 1;
                report.unreachable_bytes += size;
            }
        }
        if report.unreadable > 0 {
            report.unreachable = 0;
            report.unreachable_bytes = 0;
        }
        Ok(report)
    }

    pub fn blobs<'a>(&'a self, uid: &'a str) -> UserBlobs<'a> {
        UserBlobs { st: self, uid }
    }

    fn tree_cache_path(&self, uid: &str) -> Result<PathBuf> {
        Ok(self.user_path(uid)?.join(CACHED_TREE))
    }

    /// The user's tree, refreshed from the blobs when the root changed. It is kept in memory, and read from `.tree`
    /// again only when that file is not the one last read or written here.
    pub fn cached_tree(&self, uid: &str) -> Result<tree::HashTree> {
        let cache = self.tree_cache_path(uid)?;
        // one refresh at a time per user: after a commit every reader finds the cache behind and would save it
        let lock = self.tree_lock(uid);
        let mut kept = lock.lock().unwrap();
        let stamp = file_stamp(&cache);
        let mut t = match kept.take() {
            Some((s, t)) if Some(s) == stamp => t,
            _ => tree::HashTree::load(&cache),
        };
        t.schema_version = self.cfg.hash_schema_version.clone();
        let stamp = if t.mirror(&self.blobs(uid))? {
            t.save(&cache)?;
            file_stamp(&cache)
        } else {
            stamp
        };
        if let Some(s) = stamp {
            *kept = Some((s, t.clone()));
        }
        Ok(t)
    }

}

/// What [`Storage::unreachable_blobs`] found.
#[derive(Debug, Default, PartialEq)]
pub struct BlobReport {
    /// roots looked at
    pub roots: usize,
    /// roots and document indexes that could not be read (then nothing counts as unreachable)
    pub unreadable: usize,
    pub blobs: usize,
    pub bytes: u64,
    pub unreachable: usize,
    pub unreachable_bytes: u64,
}

/// One user's view of the blob store.
pub struct UserBlobs<'a> {
    pub st: &'a Storage,
    pub uid: &'a str,
}

impl UserBlobs<'_> {
    /// (root hash, generation); an empty hash when there is no root yet.
    pub fn root_index(&self) -> Result<(String, i64)> {
        self.st.read_root(self.uid)
    }
    pub fn read(&self, hash: &str) -> Result<Vec<u8>> {
        self.st.read_blob(self.uid, hash)
    }
    /// A blob of at most `max` bytes as it is on disk, whatever an index says its size is; None when it is larger.
    pub fn read_at_most(&self, hash: &str, max: u64) -> Result<Option<Vec<u8>>> {
        let path = self.st.blob_path(self.uid, hash)?;
        match std::fs::metadata(&path) {
            Ok(m) if m.is_file() && m.len() > max => return Ok(None),
            Ok(m) if m.is_file() => {}
            _ => return Err(BlobError::NotFound.into()),
        }
        let mut data = Vec::new();
        std::io::Read::read_to_end(&mut std::io::Read::take(std::fs::File::open(&path)?, max + 1), &mut data)?;
        Ok((data.len() as u64 <= max).then_some(data))
    }
}

#[cfg(test)]
mod tests {
    use super::super::testutil::storage;
    use super::*;

    fn wrong_gen(r: Result<i64>) -> Option<i64> {
        match r.unwrap_err().downcast_ref::<BlobError>() {
            Some(BlobError::WrongGeneration(g)) => Some(*g),
            _ => None,
        }
    }

    #[test]
    fn root_generation_cas() {
        let (_d, s) = storage();
        let h1 = "a".repeat(64);
        let h2 = "b".repeat(64);
        s.store_blob("u", &h1, b"one").unwrap();
        s.store_blob("u", &h2, b"two").unwrap();
        assert_eq!(s.root_generation("u").unwrap(), 0);
        // first write: any generation is accepted, even a stale non-zero one
        assert_eq!(s.store_root("u", h1.as_bytes(), 0).unwrap(), 1);
        assert_eq!(wrong_gen(s.store_root("u", h2.as_bytes(), 0)), Some(1));
        assert_eq!(wrong_gen(s.store_root("u", h2.as_bytes(), 5)), Some(1));
        assert_eq!(s.store_root("u", h2.as_bytes(), 1).unwrap(), 2);
        let b = s.load_blob("u", ROOT_BLOB).unwrap();
        assert_eq!(b.generation, 2);
        assert_eq!(std::fs::read_to_string(b.path).unwrap(), h2);
        let hist = std::fs::read_to_string(s.blob_dir("u").unwrap().join(HISTORY_FILE)).unwrap();
        assert_eq!(hist.len(), 172);
        assert!(hist.lines().all(|l| l.len() == 85 && l.split(' ').count() == 2));
    }

    #[test]
    fn history_exists_but_root_missing_accepts_generation_zero() {
        // upstream #429: a root that vanished must not lock the account out
        // (when no root of its history is stored any more)
        let (_d, s) = storage();
        let (a, c) = ("a".repeat(64), "c".repeat(64));
        s.store_blob("u", &a, b"a").unwrap();
        s.store_blob("u", &c, b"c").unwrap();
        s.store_root("u", a.as_bytes(), 0).unwrap();
        std::fs::remove_file(s.blob_dir("u").unwrap().join(ROOT_BLOB)).unwrap();
        std::fs::remove_file(s.blob_path("u", &a).unwrap()).unwrap();
        assert_eq!(s.store_root("u", c.as_bytes(), 0).unwrap(), 2);
    }

    /// A root that went missing comes back from its history, so a device syncs it instead of starting over.
    #[test]
    fn a_missing_root_comes_back_from_its_history() {
        let (_d, s) = storage();
        let (a, b) = ("a".repeat(64), "b".repeat(64));
        s.store_blob("u", &a, b"a").unwrap();
        s.store_blob("u", &b, b"b").unwrap();
        s.store_root("u", a.as_bytes(), 0).unwrap();
        s.store_root("u", b.as_bytes(), 1).unwrap();
        std::fs::remove_file(s.blob_dir("u").unwrap().join(ROOT_BLOB)).unwrap();
        // the newest root whose index is stored
        std::fs::remove_file(s.blob_path("u", &b).unwrap()).unwrap();
        assert_eq!(s.read_root("u").unwrap(), (a.clone(), 2));
        assert!(s.blob_dir("u").unwrap().join(ROOT_BLOB).is_file());
        // a device that starts from generation 0 is told to sync first
        std::fs::remove_file(s.blob_dir("u").unwrap().join(ROOT_BLOB)).unwrap();
        s.store_blob("u", &b, b"b").unwrap();
        assert_eq!(wrong_gen(s.store_root("u", b.as_bytes(), 0)), Some(2));
        assert_eq!(s.root_history("u").unwrap().iter().map(|l| l.generation).collect::<Vec<_>>(), [1, 2]);
    }

    /// Only a stored root index of 64 hex characters becomes the root.
    #[test]
    fn a_root_is_a_stored_hash() {
        let (_d, s) = storage();
        let a = "a".repeat(64);
        for bad in ["", "abc", &"A".repeat(64), &format!("{a}\n"), &"g".repeat(64)] {
            assert!(s.store_root("u", bad.as_bytes(), 0).is_err(), "{bad:?}");
        }
        assert!(s.store_root("u", a.as_bytes(), 0).unwrap_err().to_string().contains("not stored"));
        assert_eq!(s.root_generation("u").unwrap(), 0, "nothing was written");
        assert!(root_drop_held(5, 0) && !root_drop_held(4, 0) && root_drop_held(50, 4) && !root_drop_held(50, 5) && !root_drop_held(20, 1));
    }

    #[test]
    fn blobs_and_crc() {
        let (_d, s) = storage();
        s.store_blob("u", "abc", b"123456789").unwrap();
        let b = s.load_blob("u", "abc").unwrap();
        assert_eq!((b.size, b.hash.as_str(), b.generation), (9, "crc32c=4waSgw==", 0));
        assert!(s.blob_exists("u", "abc"));
        assert!(!s.blob_exists("u", "nope"));
        assert_eq!(s.load_blob("u", "nope").unwrap_err().downcast_ref::<BlobError>(), Some(&BlobError::NotFound));
        // path separators are stripped from blob ids, nothing escapes the sync dir
        s.store_blob("u", "../../x", b"1").unwrap();
        assert!(s.blob_dir("u").unwrap().join("x").exists());
        assert!(s.store_blob("u", "..", b"1").is_err());
    }

    #[test]
    fn signed_urls() {
        let key = b"key";
        let exp = (Utc::now().timestamp() + 60).to_string();
        let sig = sign_url_params(&["u", "b", &exp, "read"], key).unwrap();
        assert!(verify_url_params(&["u", "b", &exp, "read"], &exp, &sig, key).is_ok());
        assert!(verify_url_params(&["u", "b", &exp, "write"], &exp, &sig, key).is_err());
        assert!(verify_url_params(&["u", "b", "1", "read"], "1", &sig, key).is_err());
        assert!(sign_url_params(&["u", "", &exp, "read"], key).is_err());
        assert_eq!(sign_url_params(&["u", "b", "100", "read"], key).unwrap().len(), 64);
        // the fields are told apart: moving a character from one field to the next changes the signature
        assert_ne!(sign_url_params(&["ab", "c", "100", "read"], key).unwrap(), sign_url_params(&["a", "bc", "100", "read"], key).unwrap());
        assert!(verify_url_params(&["a", "bc", &exp, "read"], &exp, &sign_url_params(&["ab", "c", &exp, "read"], key).unwrap(), key).is_err());
    }
}

/// Moves a file; when the two places are on different disks (a temp folder outside a Docker volume, say), where a
/// rename can not go, it is copied and the original removed.
pub fn move_file(from: &Path, to: &Path) -> std::io::Result<()> {
    match std::fs::rename(from, to) {
        Err(e) if e.kind() == std::io::ErrorKind::CrossesDevices => {
            let tmp = to.with_extension("moving");
            std::fs::copy(from, &tmp)?;
            std::fs::rename(&tmp, to)?;
            std::fs::remove_file(from)
        }
        other => other,
    }
}

#[cfg(test)]
mod move_tests {
    #[test]
    fn a_move_leaves_one_file() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (dir.path().join("a"), dir.path().join("b"));
        std::fs::write(&a, b"pdf").unwrap();
        super::move_file(&a, &b).unwrap();
        assert!(!a.exists() && std::fs::read(&b).unwrap() == b"pdf");
        // across disks (os error 18) it copies: the same file is left either way, which this shows where /dev/shm is
        // its own disk
        let shm = std::path::Path::new("/dev/shm");
        if shm.is_dir() {
            let far = shm.join(format!("rmfakecloud-move-{}", std::process::id()));
            std::fs::write(&far, b"far").unwrap();
            super::move_file(&far, &b).unwrap();
            assert!(!far.exists() && std::fs::read(&b).unwrap() == b"far");
        }
    }
}
