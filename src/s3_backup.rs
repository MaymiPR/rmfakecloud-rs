//! The whole data folder in the S3 bucket, so that a restore gives a working server.
//!
//! The sync data (`users/<uid>/sync`, `users/<uid>/archive` and the records of renamed and removed accounts) goes to
//! the bucket as it is, under its own path, as it always has. With `RM_S3_PASSPHRASE` set, everything else in the data
//! folder goes too, encrypted, under its path with `.age` after it: the database (a snapshot), the signing key, the
//! profiles, the tablets' link keys, links and backups, the queue, the mods' settings, and the Obsidian and Paprika
//! state. Without a passphrase only the sync data and the profiles are copied.
//!
//! The encryption is the age format (the `age` crate): each file is encrypted to the public half of one key that is
//! made the first time and kept in the bucket as `.rmfakecloud/key.age`, itself encrypted with the passphrase (age's
//! scrypt). The server opens that key once at the start, keeps only its public half, and needs the private half only to
//! restore. Every pass ends with a manifest (`.rmfakecloud/manifest.age`): each file's size and the sha256 of what it
//! holds, which a restore checks every file against.
//!
//! The public half of the key stays inside `key.age` and this process's memory: it is never logged, shown or written
//! anywhere else. Encryption to a recipient does not prove who wrote a file, so whoever held the public half and could
//! write to the bucket could put files and a manifest there that a restore would take.

use crate::s3::S3;
use age::secrecy::{ExposeSecret, SecretString};
use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use crate::sync::{Mutex, RwLock};
use std::sync::Arc;
use std::time::Duration;

/// The bucket's key, encrypted with the passphrase.
pub const KEY_OBJECT: &str = ".rmfakecloud/key.age";
/// The list of what the last pass copied, encrypted to the key.
pub const MANIFEST_OBJECT: &str = ".rmfakecloud/manifest.age";
/// The same without a passphrase, in clear (it holds names, sizes and sums only).
pub const PLAIN_MANIFEST_OBJECT: &str = ".rmfakecloud/manifest.json";
/// What the passes sent, by file, so a pass sends only what changed.
const SENT_FILE: &str = ".s3-sent.json";
const DB_FILE: &str = "rmfakecloud.db";
pub const PASSPHRASE_MIN: usize = 12;
/// How long after the mirror's last file the manifest goes up.
const MANIFEST_AFTER: Duration = Duration::from_secs(3);
/// How often a pass looks for files that changed.
pub const PASS_EVERY: Duration = Duration::from_secs(600);
/// The largest file a restore takes: the largest tablet backup, and some.
const LARGEST_FILE: u64 = 65 << 30;
/// The largest key and manifest read into memory.
const SMALL_OBJECT: usize = 256 << 20;
/// Files up to this size are compared by their sum at each pass (an edit of the same length within the same second
/// keeps size and time); larger ones (tablet backups) by size and time.
const SUMMED_UP_TO: u64 = 16 << 20;

/// The passphrase from `RM_S3_PASSPHRASE` or the file `RM_S3_PASSPHRASE_FILE` names; None when neither is set.
pub fn passphrase_from_env() -> Result<Option<SecretString>> {
    let direct = std::env::var("RM_S3_PASSPHRASE").unwrap_or_default();
    let file = std::env::var("RM_S3_PASSPHRASE_FILE").unwrap_or_default();
    let pass = if !direct.is_empty() {
        direct
    } else if !file.is_empty() {
        let read = std::fs::read_to_string(&file).with_context(|| format!("cannot read RM_S3_PASSPHRASE_FILE {file}"))?;
        read.trim_end_matches(['\r', '\n']).to_string()
    } else {
        return Ok(None);
    };
    if pass.chars().count() < PASSPHRASE_MIN {
        bail!("the S3 passphrase is shorter than {PASSPHRASE_MIN} characters");
    }
    Ok(Some(SecretString::from(pass)))
}

/// How a file goes to the bucket.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// As it is, under its own path.
    Plain,
    /// Encrypted, under its path with `.age` after it.
    Age,
}

/// Files that are never copied: work files, caches, and what is made again.
fn left_out(parts: &[&str]) -> bool {
    let name = parts.last().copied().unwrap_or("");
    if parts.iter().any(|p| p.starts_with(".tmp-")) {
        return true;
    }
    let part_file = name.rsplit_once(".part").is_some_and(|(_, rest)| rest.chars().all(|c| c.is_ascii_digit()));
    if part_file || [".check", ".restore", ".moving", ".swu", ".tmp"].iter().any(|s| name.ends_with(s)) {
        return true;
    }
    if [".transfer-", ".download-", ".installing-", ".write-check.", ".jwt.key.", ".obsidian-"].iter().any(|s| name.starts_with(s)) {
        return true;
    }
    // `rmfakecloud.lock` is the running server's own: a restored folder must not start out claimed
    if [".tree", ".crc32c", "update-check.json", "os-ready.json", "rmfakecloud.lock", SENT_FILE, "rmfakecloud.db-wal", "rmfakecloud.db-shm", "rmfakecloud.db-journal"].contains(&name) {
        return true;
    }
    match parts {
        [".rmfakecloud", ..] => true,
        ["mods", "previews", ..] => true,
        ["mods", n] => n.starts_with("APKINDEX-") || *n == "metadata.json" || *n == "stats.json",
        ["users", _, ".cache", ..] => true,
        ["users", _, "paprika", "photos", ..] => true,
        ["users", _, "paprika", "recipes.json"] => true,
        _ => false,
    }
}

/// How the file at `relative` (below the data folder, with `/`) goes to the bucket, or None when it does not go.
/// `everything` is true with a passphrase.
pub fn classify(relative: &str, everything: bool) -> Option<Kind> {
    let parts: Vec<&str> = relative.split('/').collect();
    if parts.iter().any(|p| p.is_empty() || *p == "." || *p == "..") || left_out(&parts) {
        return None;
    }
    match parts.as_slice() {
        ["users", ".renamed.json" | ".deleted.json"] | ["users", _, "sync" | "archive", _] => Some(Kind::Plain),
        ["users", _, crate::storage::PROFILE_NAME] => Some(if everything { Kind::Age } else { Kind::Plain }),
        _ if everything => Some(Kind::Age),
        _ => None,
    }
}

/// The bucket key of a file (without the configured prefix).
pub fn object_of(relative: &str, kind: Kind) -> String {
    match kind {
        Kind::Plain => relative.to_string(),
        Kind::Age => format!("{relative}.age"),
    }
}

/// A content-addressed sync blob: its contents never change once written.
fn immutable(relative: &str) -> bool {
    let parts: Vec<&str> = relative.split('/').collect();
    matches!(parts.as_slice(), ["users", _, "sync", name] if name.len() == 64 && name.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// Every file below `dir` (not following links), as (path with `/`, size, modified in ns).
fn walk(dir: &Path) -> Vec<(String, u64, u64)> {
    fn go(base: &Path, dir: &Path, out: &mut Vec<(String, u64, u64)>) {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let Ok(meta) = e.path().symlink_metadata() else { continue };
            if meta.is_dir() {
                go(base, &e.path(), out);
            } else if meta.is_file() {
                let Ok(rel) = e.path().strip_prefix(base).map(|r| r.to_string_lossy().replace('\\', "/")) else { continue };
                out.push((rel, meta.len(), stamp(&meta)));
            }
        }
    }
    let mut out = Vec::new();
    go(dir, dir, &mut out);
    out.sort();
    out
}

fn stamp(meta: &std::fs::Metadata) -> u64 {
    meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_nanos() as u64).unwrap_or(0)
}

/// The sha256 and size of a file, read as a stream.
fn sum_file(path: &Path) -> std::io::Result<(String, u64)> {
    let mut f = std::fs::File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    let mut n = 0u64;
    loop {
        let got = f.read(&mut buf)?;
        if got == 0 {
            return Ok((hex::encode(h.finalize()), n));
        }
        h.update(&buf[..got]);
        n += got as u64;
    }
}

/// One file as the bucket has it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub kind: Kind,
    /// The size and sha256 of what the file holds (before encryption).
    pub size: u64,
    pub sha256: String,
    /// The local file's size and time when it was sent (the database's: of the file and its journal), to see a change.
    #[serde(default)]
    pub seen: String,
    /// A library's root (64 bytes) itself: a restore writes the root the manifest covers, whatever the bucket's
    /// object holds by then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inline: Option<String>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Manifest {
    pub time: String,
    /// The fingerprint of the key the encrypted files are encrypted to ("" without a passphrase).
    #[serde(default)]
    pub key: String,
    pub files: BTreeMap<String, Entry>,
}

/// What the passes sent, kept in the data folder (never uploaded).
#[derive(Debug, Default, Serialize, Deserialize)]
struct SentRecord {
    /// The fingerprint of the key the encrypted entries were sent with.
    #[serde(default)]
    key: String,
    #[serde(default)]
    files: BTreeMap<String, Entry>,
}

/// A short sum of the key's public half: tells two keys apart without being the key.
fn fingerprint(to: &age::pq::Recipient) -> String {
    hex::encode(&Sha256::digest(format!("rmfakecloud backup key\n{to}").as_bytes())[..16])
}

/// What the backup does now, for the server page.
#[derive(Clone, Debug, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    /// "documents" (no passphrase), "everything", "wrongPassphrase", or "keyUnreachable" (the bucket's key could not
    /// be read or made yet: only the documents are copied until it can).
    pub scope: String,
    pub last_pass: Option<String>,
    /// The files the last pass could not send, and the first error.
    pub failed: usize,
    pub error: Option<String>,
}

/// Opening the bucket's key with the passphrase.
#[derive(Debug)]
pub enum KeyError {
    WrongPassphrase,
    Other(anyhow::Error),
}

impl std::fmt::Display for KeyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            KeyError::WrongPassphrase => write!(f, "the passphrase does not open this bucket's key"),
            KeyError::Other(e) => write!(f, "{e}"),
        }
    }
}

/// The bucket's key opened with `passphrase`; with `make`, a bucket that answers it has none gets a new one (never after
/// an error or a timeout: a new key would orphan every earlier backup). None: there is none.
pub async fn open_key(s3: &S3, passphrase: &SecretString, make: bool, work_factor: Option<u8>) -> Result<Option<age::pq::Identity>, KeyError> {
    let key = s3.key(KEY_OBJECT);
    match s3.get_bytes(&key, 1 << 20).await.map_err(KeyError::Other)? {
        Some(sealed) => {
            let pass = passphrase.clone();
            let opened = tokio::task::spawn_blocking(move || -> Result<String, KeyError> {
                let dec = age::Decryptor::new_buffered(&sealed[..]).map_err(|e| KeyError::Other(anyhow!("the bucket's key is damaged: {e}")))?;
                if !dec.is_scrypt() {
                    return Err(KeyError::Other(anyhow!("the bucket's key is not sealed with a passphrase")));
                }
                let id = age::scrypt::Identity::new(pass);
                let mut r = dec.decrypt(std::iter::once(&id as &dyn age::Identity)).map_err(|e| match e {
                    age::DecryptError::NoMatchingKeys | age::DecryptError::DecryptionFailed => KeyError::WrongPassphrase,
                    e => KeyError::Other(anyhow!("the bucket's key: {e}")),
                })?;
                let mut text = String::new();
                r.read_to_string(&mut text).map_err(|e| KeyError::Other(anyhow!("the bucket's key: {e}")))?;
                Ok(text)
            })
            .await
            .map_err(|e| KeyError::Other(e.into()))??;
            let id = opened.trim().parse::<age::pq::Identity>().map_err(|e| KeyError::Other(anyhow!("the bucket's key: {e}")))?;
            Ok(Some(id))
        }
        None if !make => Ok(None),
        None => {
            let id = age::pq::Identity::generate();
            let text = id.to_string();
            let pass = passphrase.clone();
            let sealed = tokio::task::spawn_blocking(move || -> Result<Vec<u8>> {
                let mut r = age::scrypt::Recipient::new(pass);
                if let Some(n) = work_factor {
                    r.set_work_factor(n);
                }
                let enc = age::Encryptor::with_recipients(std::iter::once(&r as &dyn age::Recipient))?;
                let mut out = Vec::new();
                let mut w = enc.wrap_output(&mut out)?;
                w.write_all(text.expose_secret().as_bytes())?;
                w.finish()?;
                Ok(out)
            })
            .await
            .map_err(|e| KeyError::Other(e.into()))?
            .map_err(KeyError::Other)?;
            // only after a definite "not found", and only if no other start made one meanwhile
            if !s3.put_bytes_if_absent(&key, sealed).await.map_err(KeyError::Other)? {
                return Box::pin(open_key(s3, passphrase, false, work_factor)).await;
            }
            tracing::info!("S3 backup: made the bucket's key");
            Ok(Some(id))
        }
    }
}

/// Bytes of an encryption, handed on in parts of `part` bytes as they fill.
struct Parts {
    buf: Vec<u8>,
    part: usize,
    sent: usize,
    tx: tokio::sync::mpsc::Sender<Vec<u8>>,
}

impl Parts {
    fn hand(&mut self, chunk: Vec<u8>) -> std::io::Result<()> {
        self.sent += 1;
        self.tx.blocking_send(chunk).map_err(|_| std::io::Error::other("the upload stopped"))
    }

    fn last(mut self) -> std::io::Result<()> {
        if !self.buf.is_empty() || self.sent == 0 {
            let rest = std::mem::take(&mut self.buf);
            self.hand(rest)?;
        }
        Ok(())
    }
}

impl Write for Parts {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.buf.extend_from_slice(data);
        while self.buf.len() >= self.part {
            let rest = self.buf.split_off(self.part);
            let full = std::mem::replace(&mut self.buf, rest);
            self.hand(full)?;
        }
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Encrypts the file at `path` to `to` as it is read, behind the header for `relative`, and uploads it as
/// `key`: whole when it fits one part, otherwise as a multipart upload. Returns the sha256 and size of what the file
/// held (the header left out).
pub async fn put_encrypted(s3: &S3, key: &str, path: &Path, to: &age::pq::Recipient, relative: &str) -> Result<(String, u64)> {
    let (tx, mut rx) = tokio::sync::mpsc::channel::<Vec<u8>>(1);
    let (path, to, part, head) = (path.to_path_buf(), to.clone(), s3.part_size, header(relative));
    let encrypting = tokio::task::spawn_blocking(move || -> Result<(String, u64)> {
        let mut input = std::fs::File::open(&path)?;
        let enc = age::Encryptor::with_recipients(std::iter::once(&to as &dyn age::Recipient))?;
        let mut w = enc.wrap_output(Parts { buf: Vec::new(), part, sent: 0, tx })?;
        w.write_all(&head)?;
        let mut h = Sha256::new();
        let mut buf = vec![0u8; 1 << 16];
        let mut n = 0u64;
        loop {
            let got = input.read(&mut buf)?;
            if got == 0 {
                break;
            }
            h.update(&buf[..got]);
            w.write_all(&buf[..got])?;
            n += got as u64;
        }
        w.finish()?.last()?;
        Ok((hex::encode(h.finalize()), n))
    });
    let first = rx.recv().await;
    let second = rx.recv().await;
    match (first, second) {
        (Some(whole), None) => {
            let summed = encrypting.await??;
            s3.put_bytes(key, whole).await?;
            Ok(summed)
        }
        (Some(a), Some(b)) => {
            let upload = s3.multipart_start(key).await?;
            let sent = async {
                let mut etags = vec![s3.multipart_part(key, &upload, 1, a).await?, s3.multipart_part(key, &upload, 2, b).await?];
                while let Some(next) = rx.recv().await {
                    etags.push(s3.multipart_part(key, &upload, etags.len() + 1, next).await?);
                }
                Ok::<_, anyhow::Error>(etags)
            }
            .await;
            drop(rx);
            let summed = encrypting.await?;
            match (sent, summed) {
                (Ok(etags), Ok(summed)) => match s3.multipart_finish(key, &upload, &etags).await {
                    Ok(()) => Ok(summed),
                    Err(e) => {
                        s3.multipart_abort(key, &upload).await;
                        Err(e)
                    }
                },
                (Err(e), _) | (_, Err(e)) => {
                    s3.multipart_abort(key, &upload).await;
                    Err(e)
                }
            }
        }
        _ => Err(encrypting.await?.err().unwrap_or_else(|| anyhow!("nothing to send"))),
    }
}

/// Encrypts `data` (small: the manifest) to `to`, with the header for `relative`.
fn seal(data: &[u8], to: &age::pq::Recipient, relative: &str) -> Result<Vec<u8>> {
    let enc = age::Encryptor::with_recipients(std::iter::once(to as &dyn age::Recipient))?;
    let mut out = Vec::new();
    let mut w = enc.wrap_output(&mut out)?;
    w.write_all(&header(relative))?;
    w.write_all(data)?;
    w.finish()?;
    Ok(out)
}

/// The first word of the header inside every encrypted object.
const HEADER_WORD: &str = "rmfakecloud-backup 1";

/// The header inside an encrypted object, before the file's bytes: the format, the object's own path (below the data
/// folder) and when it was sent. A restore takes an object only at the path it names, and a copy that differs from the
/// manifest only when it was sent after it.
fn header(relative: &str) -> Vec<u8> {
    format!("{HEADER_WORD}\n{relative}\n{}\n", chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Nanos, true)).into_bytes()
}

/// Reads and checks the header: the time the object was sent, when it names `relative`.
fn read_header(r: &mut impl Read, relative: &str) -> Result<chrono::DateTime<chrono::Utc>> {
    let mut lines = Vec::new();
    let mut line = Vec::new();
    let mut byte = [0u8; 1];
    while lines.len() < 3 {
        if r.read(&mut byte)? == 0 || line.len() > 4096 {
            bail!("no header");
        }
        if byte[0] == b'\n' {
            lines.push(String::from_utf8(std::mem::take(&mut line))?);
        } else {
            line.push(byte[0]);
        }
    }
    if lines[0] != HEADER_WORD {
        bail!("an unknown format");
    }
    if lines[1] != relative {
        bail!("made for another path");
    }
    Ok(chrono::DateTime::parse_from_rfc3339(&lines[2])?.to_utc())
}

/// A small sealed object (the manifest): its bytes, checked to be the one for `relative`.
fn open_sealed(data: &[u8], id: &age::pq::Identity, relative: &str) -> Result<Vec<u8>> {
    let dec = age::Decryptor::new_buffered(data)?;
    let mut r = dec.decrypt(std::iter::once(id as &dyn age::Identity))?;
    read_header(&mut r, relative)?;
    let mut out = Vec::new();
    r.read_to_end(&mut out)?;
    Ok(out)
}

/// The database as of now, by SQLite's own `VACUUM INTO` (the file itself is never copied while it is open), into
/// `to`, made empty first with only the owner allowed to read it: it holds every account's key.
fn snapshot_db(db: &Path, to: &Path) -> Result<()> {
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
    drop(o.open(to)?);
    let conn = rusqlite::Connection::open_with_flags(db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
    conn.busy_timeout(Duration::from_secs(10))?;
    conn.execute("VACUUM INTO ?1", [to.to_string_lossy()])?;
    Ok(())
}

/// The size and time of the database and its journal together: they change when the database does.
fn db_seen(data_dir: &Path) -> Option<String> {
    let meta = std::fs::metadata(data_dir.join(DB_FILE)).ok()?;
    let wal = std::fs::metadata(data_dir.join(format!("{DB_FILE}-wal"))).ok();
    Some(format!("{}:{}:{}:{}", meta.len(), stamp(&meta), wal.as_ref().map(|m| m.len()).unwrap_or(0), wal.as_ref().map(stamp).unwrap_or(0)))
}

/// A file removed when this is dropped.
struct Removed(PathBuf);

impl Drop for Removed {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// `relative` is a regular file below `dir`, with no link on the way to it.
fn regular_inside(dir: &Path, relative: &str) -> bool {
    let mut p = dir.to_path_buf();
    for part in relative.split('/') {
        p.push(part);
        match p.symlink_metadata() {
            Ok(m) if m.file_type().is_symlink() => return false,
            Ok(_) => {}
            Err(_) => return false,
        }
    }
    p.symlink_metadata().is_ok_and(|m| m.is_file())
}

/// The copy of the data folder in the bucket: the passes that send what changed, and the mirror of each file as it is
/// written.
pub struct Backup {
    pub s3: Arc<S3>,
    data_dir: PathBuf,
    passphrase: Option<SecretString>,
    /// The public half of the bucket's key, once it is open.
    recipient: RwLock<Option<age::pq::Recipient>>,
    wrong_passphrase: std::sync::atomic::AtomicBool,
    sent: Mutex<BTreeMap<String, Entry>>,
    /// The fingerprint of the key `sent`'s encrypted entries were sent with.
    sent_key: Mutex<String>,
    /// Whether the bucket has a key (0 not known yet, 1 no, 2 yes): once it has, no profile goes up in clear.
    sealed: std::sync::atomic::AtomicU8,
    /// One pass at a time.
    pass_lock: tokio::sync::Mutex<()>,
    /// Held (shared) by each mirrored copy from the start of its upload until its entry is recorded; a manifest is
    /// built only when none is between the two, so it never lists an older sum for an object sent before it. A
    /// manifest waits at most one upload, which the request timeout (600 s) bounds; copies after it wait behind it.
    sending: tokio::sync::RwLock<()>,
    status: RwLock<Status>,
    /// scrypt's work factor for a new key (tests make it small); None: age's own.
    pub work_factor: Option<u8>,
    /// The plain profile copies already taken out of the bucket.
    plain_profiles_gone: Mutex<HashSet<String>>,
}

/// What a pass did.
#[derive(Debug, Default, PartialEq)]
pub struct PassReport {
    pub sent: usize,
    pub unchanged: usize,
    pub failed: usize,
    /// Files that wait for the bucket's key.
    pub held: usize,
}

impl Backup {
    pub fn new(s3: Arc<S3>, data_dir: PathBuf, passphrase: Option<SecretString>) -> Backup {
        // a pass killed while it sent the database leaves its snapshot behind
        for e in std::fs::read_dir(&data_dir).into_iter().flatten().flatten() {
            if e.file_name().to_string_lossy().starts_with(".tmp-s3-") {
                let _ = std::fs::remove_file(e.path());
            }
        }
        let record = std::fs::read(data_dir.join(SENT_FILE)).ok().and_then(|b| serde_json::from_slice::<SentRecord>(&b).ok()).unwrap_or_default();
        let scope = if passphrase.is_some() { "keyUnreachable" } else { "documents" };
        Backup {
            s3,
            data_dir,
            passphrase,
            recipient: RwLock::new(None),
            wrong_passphrase: Default::default(),
            sent: Mutex::new(record.files),
            sent_key: Mutex::new(record.key),
            sealed: Default::default(),
            pass_lock: Default::default(),
            sending: Default::default(),
            status: RwLock::new(Status { scope: scope.into(), ..Default::default() }),
            work_factor: None,
            plain_profiles_gone: Default::default(),
        }
    }

    pub fn everything(&self) -> bool {
        self.passphrase.is_some()
    }

    pub fn status(&self) -> Status {
        self.status.read().clone()
    }

    fn recipient(&self) -> Option<age::pq::Recipient> {
        self.recipient.read().clone()
    }

    /// Opens (or makes) the bucket's key, when there is a passphrase and it is not open yet. A wrong passphrase is
    /// told once and never tried again: the key in the bucket is never replaced.
    pub async fn ensure_key(&self) {
        let Some(pass) = &self.passphrase else { return };
        if self.recipient().is_some() || self.wrong_passphrase.load(std::sync::atomic::Ordering::Relaxed) {
            return;
        }
        match open_key(&self.s3, pass, true, self.work_factor).await {
            Ok(Some(id)) => {
                let to = id.to_public();
                let print = fingerprint(&to);
                let mut known = self.sent_key.lock();
                if *known != print {
                    // another key than the one the record was sent with: every encrypted file goes again
                    if !known.is_empty() {
                        tracing::warn!("S3 backup: the bucket's key is not the one the last copies were made with; sending everything again");
                    }
                    self.sent.lock().retain(|_, e| e.kind == Kind::Plain);
                    *known = print;
                }
                drop(known);
                self.sealed.store(2, std::sync::atomic::Ordering::Relaxed);
                *self.recipient.write() = Some(to);
                self.status.write().scope = "everything".into();
            }
            Ok(None) => {}
            Err(KeyError::WrongPassphrase) => {
                self.sealed.store(2, std::sync::atomic::Ordering::Relaxed);
                self.wrong_passphrase.store(true, std::sync::atomic::Ordering::Relaxed);
                self.status.write().scope = "wrongPassphrase".into();
                tracing::error!("S3 backup: the passphrase does not open this bucket's key; only the documents are copied");
            }
            Err(KeyError::Other(e)) => {
                self.status.write().scope = "keyUnreachable".into();
                tracing::warn!("S3 backup: cannot open the bucket's key yet ({e}); only the documents are copied");
            }
        }
    }

    /// Whether the bucket has a key; None while that cannot be read (then no profile goes up in clear either).
    async fn sealed(&self) -> Option<bool> {
        use std::sync::atomic::Ordering::Relaxed;
        match self.sealed.load(Relaxed) {
            1 => return Some(false),
            2 => return Some(true),
            _ => {}
        }
        let has = self.s3.get_bytes(&self.s3.key(KEY_OBJECT), 1 << 20).await.ok()?.is_some();
        self.sealed.store(if has { 2 } else { 1 }, Relaxed);
        Some(has)
    }

    /// Sends one file, by its path below the data folder; Ok(None) when it does not go (or waits for the key).
    async fn send(&self, relative: &str) -> Result<Option<Entry>> {
        let Some(kind) = classify(relative, self.everything()) else { return Ok(None) };
        // a regular file reached without a link: nothing outside the data folder goes up
        if !regular_inside(&self.data_dir, relative) {
            return Ok(None);
        }
        // once the bucket has a key, a profile never goes up in clear again, whatever the passphrase
        if kind == Kind::Plain && relative.ends_with(&format!("/{}", crate::storage::PROFILE_NAME)) && self.sealed().await != Some(false) {
            return Ok(None);
        }
        let path = self.data_dir.join(relative);
        let meta = tokio::fs::symlink_metadata(&path).await?;
        let seen = format!("{}:{}", meta.len(), stamp(&meta));
        let mut inline = None;
        let (sha256, size) = match kind {
            // a small file is summed from the very bytes that go up: a file renamed over it meanwhile (a root) cannot
            // make the sum and the object differ
            Kind::Plain if meta.len() <= SUMMED_UP_TO => {
                let bytes = tokio::fs::read(&path).await?;
                let summed = (hex::encode(Sha256::digest(&bytes)), bytes.len() as u64);
                if relative.ends_with("/sync/root") {
                    inline = String::from_utf8(bytes.clone()).ok();
                }
                self.s3.put_bytes(&self.s3.key(relative), bytes).await?;
                summed
            }
            Kind::Plain => {
                let p = path.clone();
                let summed = tokio::task::spawn_blocking(move || sum_file(&p)).await??;
                self.s3.put_file(&self.s3.key(relative), &path).await?;
                summed
            }
            Kind::Age => {
                let Some(to) = self.recipient() else { return Ok(None) };
                let summed = put_encrypted(&self.s3, &self.s3.key(&object_of(relative, kind)), &path, &to, relative).await?;
                self.take_out_plain_profile(relative).await;
                summed
            }
        };
        Ok(Some(Entry { kind, size, sha256, seen, inline }))
    }

    /// Once a profile is in the bucket encrypted, its plain copy from before the passphrase is taken out.
    async fn take_out_plain_profile(&self, relative: &str) {
        if !relative.ends_with(&format!("/{}", crate::storage::PROFILE_NAME)) || self.plain_profiles_gone.lock().contains(relative) {
            return;
        }
        match self.s3.delete(&self.s3.key(relative)).await {
            Ok(()) => {}
            Err(e) => tracing::warn!("S3 backup: cannot take the plain copy of {relative} out of the bucket: {e}"),
        }
        // asked once per run: a bucket that refuses is told once
        self.plain_profiles_gone.lock().insert(relative.to_string());
    }

    /// The mirror: a file the server just wrote. Retried, then left to the next pass.
    pub async fn mirror(&self, relative: &str) {
        let mut delay = Duration::from_secs(1);
        for attempt in 1..=4 {
            let sent = {
                let _sending = self.sending.read().await;
                self.send(relative).await.map(|entry| entry.map(|e| self.sent.lock().insert(relative.to_string(), e)))
            };
            match sent {
                Ok(_) => return,
                Err(e) if attempt == 4 => tracing::error!("s3 mirror: giving up on {relative}: {e} (the next pass sends it)"),
                Err(e) => {
                    tracing::warn!("s3 mirror: {relative}: {e}, retrying");
                    tokio::time::sleep(delay).await;
                    delay *= 4;
                }
            }
        }
    }

    /// One pass: sends every file that changed since it was last sent, the database's snapshot when it changed, and
    /// the manifest. With `full`, the bucket's list is read first, so blobs it already has are not sent again.
    pub async fn pass(&self, full: bool) -> PassReport {
        let _one = self.pass_lock.lock().await;
        self.ensure_key().await;
        let mut report = PassReport::default();
        let mut first_error: Option<String> = None;
        let fresh = self.sent.lock().is_empty();
        let in_bucket: HashSet<String> = if full || fresh {
            match self.s3.list().await {
                Ok(keys) => keys.into_iter().collect(),
                Err(e) => {
                    self.finish(&report, Some(format!("cannot list the bucket: {e}")));
                    return PassReport { failed: 1, ..report };
                }
            }
        } else {
            HashSet::new()
        };
        let everything = self.everything();
        let recipient = self.recipient();
        let mut present = HashSet::new();
        for (relative, size, time) in walk(&self.data_dir) {
            if relative == DB_FILE {
                continue;
            }
            let Some(kind) = classify(&relative, everything) else { continue };
            if kind == Kind::Age && recipient.is_none() {
                report.held += 1;
                continue;
            }
            present.insert(relative.clone());
            let seen = format!("{size}:{time}");
            let known = self.sent.lock().get(&relative).cloned().filter(|k| k.kind == kind);
            if let Some(k) = &known {
                if immutable(&relative) || size > SUMMED_UP_TO {
                    if k.seen == seen {
                        report.unchanged += 1;
                        continue;
                    }
                } else {
                    let p = self.data_dir.join(&relative);
                    if let Ok(Ok((sha256, n))) = tokio::task::spawn_blocking(move || sum_file(&p)).await {
                        if sha256 == k.sha256 && n == k.size {
                            self.sent.lock().insert(relative, Entry { seen, ..k.clone() });
                            report.unchanged += 1;
                            continue;
                        }
                    }
                }
            }
            if kind == Kind::Plain && immutable(&relative) && in_bucket.contains(&self.s3.key(&relative)) {
                let p = self.data_dir.join(&relative);
                if let Ok(Ok((sha256, size))) = tokio::task::spawn_blocking(move || sum_file(&p)).await {
                    self.sent.lock().insert(relative, Entry { kind, size, sha256, seen, inline: None });
                    report.unchanged += 1;
                    continue;
                }
            }
            match self.send(&relative).await {
                Ok(Some(entry)) => {
                    self.sent.lock().insert(relative, entry);
                    report.sent += 1;
                }
                Ok(None) => {}
                Err(e) => {
                    report.failed += 1;
                    tracing::warn!("S3 backup: {relative}: {e}");
                    first_error.get_or_insert_with(|| format!("{relative}: {e}"));
                }
            }
        }
        if let Some(to) = &recipient {
            match self.send_db(to).await {
                Ok(Some(true)) => {
                    present.insert(DB_FILE.into());
                    report.sent += 1;
                }
                Ok(Some(false)) => {
                    present.insert(DB_FILE.into());
                    report.unchanged += 1;
                }
                Ok(None) => {}
                Err(e) => {
                    // the copy sent before stays in the manifest: a restore still has a database
                    present.insert(DB_FILE.into());
                    report.failed += 1;
                    tracing::warn!("S3 backup: the database: {e}");
                    first_error.get_or_insert_with(|| format!("the database: {e}"));
                }
            }
        }
        // a file removed here leaves the manifest (its copy stays in the bucket, but a restore does not bring it back)
        let manifest = {
            let _settled = self.sending.write().await;
            let mut sent = self.sent.lock();
            // a file removed here leaves; one the mirror sent while the pass walked stays
            sent.retain(|k, _| present.contains(k) || self.data_dir.join(k).is_file());
            Manifest { time: chrono::Utc::now().to_rfc3339(), key: self.sent_key.lock().clone(), files: sent.clone() }
        };
        if let Err(e) = self.send_manifest(&manifest, recipient.as_ref()).await {
            report.failed += 1;
            first_error.get_or_insert_with(|| format!("the manifest: {e}"));
        }
        let record = SentRecord { key: manifest.key.clone(), files: manifest.files };
        if let Ok(json) = serde_json::to_vec(&record) {
            if let Err(e) = crate::storage::write_atomic(&self.data_dir.join(SENT_FILE), &json) {
                tracing::warn!("S3 backup: cannot keep the record of what was sent: {e}");
            }
        }
        if !everything && self.sealed().await == Some(true) {
            self.status.write().scope = "needsPassphrase".into();
        }
        self.finish(&report, first_error);
        report
    }

    fn finish(&self, report: &PassReport, error: Option<String>) {
        let mut s = self.status.write();
        s.last_pass = Some(chrono::Utc::now().to_rfc3339());
        s.failed = report.failed;
        s.error = error;
    }

    /// Sends a snapshot of the database when it changed since the last one: Some(true) sent, Some(false) unchanged,
    /// None when there is no database.
    async fn send_db(&self, to: &age::pq::Recipient) -> Result<Option<bool>> {
        let Some(seen) = db_seen(&self.data_dir) else { return Ok(None) };
        if self.sent.lock().get(DB_FILE).is_some_and(|e| e.seen == seen) {
            return Ok(Some(false));
        }
        // a work file (`.tmp-`, never copied), removed on every way out
        let snap = Removed(self.data_dir.join(format!(".tmp-s3-{}", uuid::Uuid::new_v4())));
        let (db, out) = (self.data_dir.join(DB_FILE), snap.0.clone());
        tokio::task::spawn_blocking(move || snapshot_db(&db, &out)).await??;
        let (sha256, size) = put_encrypted(&self.s3, &self.s3.key(&object_of(DB_FILE, Kind::Age)), &snap.0, to, DB_FILE).await?;
        self.sent.lock().insert(DB_FILE.into(), Entry { kind: Kind::Age, size, sha256, seen, inline: None });
        Ok(Some(true))
    }

    /// Sends the manifest as the record stands, after the mirror sent files: a root and its manifest go up seconds
    /// apart, not a pass apart. It waits for a pass, so an older manifest from that pass never lands after it.
    pub async fn publish_manifest(&self) {
        let _one = self.pass_lock.lock().await;
        let manifest = {
            let _settled = self.sending.write().await;
            Manifest { time: chrono::Utc::now().to_rfc3339(), key: self.sent_key.lock().clone(), files: self.sent.lock().clone() }
        };
        if let Err(e) = self.send_manifest(&manifest, self.recipient().as_ref()).await {
            tracing::warn!("S3 backup: the manifest: {e}");
        }
    }

    async fn send_manifest(&self, manifest: &Manifest, to: Option<&age::pq::Recipient>) -> Result<()> {
        let json = serde_json::to_vec(manifest)?;
        match to {
            Some(to) => {
                let to = to.clone();
                let sealed = tokio::task::spawn_blocking(move || seal(&json, &to, MANIFEST_OBJECT)).await??;
                self.s3.put_bytes(&self.s3.key(MANIFEST_OBJECT), sealed).await
            }
            // with a passphrase but no key yet, the manifest from before stays
            None if self.everything() => Ok(()),
            None => self.s3.put_bytes(&self.s3.key(PLAIN_MANIFEST_OBJECT), json).await,
        }
    }
}

/// Starts the mirror of written files and the passes. The sender takes paths below the data folder.
pub fn start(backup: Arc<Backup>) -> tokio::sync::mpsc::UnboundedSender<String> {
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<String>();
    let mirror = backup.clone();
    tokio::spawn(async move {
        // a panic in one file's copy is logged and counted, and the mirror goes on
        while let Some(relative) = rx.recv().await {
            crate::supervise::pass("s3 mirror", mirror.mirror(&relative)).await;
            // the manifest follows once nothing more came for a few seconds
            loop {
                match tokio::time::timeout(MANIFEST_AFTER, rx.recv()).await {
                    Ok(Some(next)) => {
                        crate::supervise::pass("s3 mirror", mirror.mirror(&next)).await;
                    }
                    Ok(None) => return,
                    Err(_) => {
                        crate::supervise::pass("s3 mirror", mirror.publish_manifest()).await;
                        break;
                    }
                }
            }
        }
    });
    tokio::spawn(async move {
        loop {
            if let Some(r) = crate::supervise::pass("s3 backup", backup.pass(false)).await {
                if r.sent > 0 || r.failed > 0 {
                    tracing::info!("S3 backup: sent {}, failed {}", r.sent, r.failed);
                }
            }
            tokio::time::sleep(PASS_EVERY).await;
        }
    });
    tx
}

/// What a restore did.
#[derive(Debug, Default)]
pub struct RestoreReport {
    pub restored: usize,
    /// Files the folder already had, kept as they are.
    pub kept: usize,
    /// Files that did not pass the check (their authentication, or their sum against the manifest), not written.
    pub failed: Vec<String>,
    /// Files the manifest lists that the bucket does not have.
    pub missing: Vec<String>,
    /// Encrypted files left out for want of the passphrase.
    pub skipped_encrypted: usize,
    /// The time of the manifest checked against, if there was one.
    pub manifest_time: Option<String>,
    /// What makes the whole restore unsure: an encrypted bucket without a manifest, or without the passphrase.
    pub problem: Option<String>,
    /// Objects of an encrypted bucket its manifest does not list (or lists in the other form): not written.
    pub unlisted: Vec<String>,
    /// Encrypted files sent after the manifest, taken in their newer form.
    pub newer: usize,
    /// Sync files sent after the manifest that nothing it covers needs, and history lines after it: left out.
    pub newer_left_out: usize,
    /// Encrypted objects of files removed before the manifest: left out.
    pub removed: usize,
}

impl RestoreReport {
    pub fn line(&self) -> String {
        let against = match &self.manifest_time {
            Some(t) => format!("checked against the manifest of {t}"),
            None => "no manifest to check against".into(),
        };
        let mut line = format!("restored {}, already there {}, {against}, failed {}, missing {}", self.restored, self.kept, self.failed.len(), self.missing.len());
        if self.newer > 0 {
            line.push_str(&format!(", {} newer than the manifest", self.newer));
        }
        if self.newer_left_out > 0 {
            line.push_str(&format!(", {} sync files newer than the manifest left out", self.newer_left_out));
        }
        if !self.unlisted.is_empty() {
            line.push_str(&format!(", {} objects the manifest does not list not written ({})", self.unlisted.len(), self.unlisted.join(", ")));
        }
        if self.skipped_encrypted > 0 {
            line.push_str(&format!(", {} encrypted files left out (set RM_S3_PASSPHRASE to restore them)", self.skipped_encrypted));
        }
        if let Some(p) = &self.problem {
            line.push_str(&format!("; {p}"));
        }
        line
    }

    pub fn ok(&self) -> bool {
        self.failed.is_empty() && self.missing.is_empty() && self.unlisted.is_empty() && self.skipped_encrypted == 0 && self.problem.is_none()
    }
}

/// A key from the bucket that may be written below the data folder: never one that points outside it.
fn safe_relative(relative: &str) -> bool {
    !relative.is_empty() && !relative.contains('\\') && !relative.contains(':') && !relative.split('/').any(|c| c.is_empty() || c == "." || c == "..")
}

/// Restores the data folder from the bucket. Files the folder has are kept. With a passphrase, a wrong one stops the
/// restore before anything is written.
pub async fn restore(s3: &S3, data_dir: &Path, passphrase: Option<&SecretString>) -> Result<RestoreReport> {
    let identity = match passphrase {
        Some(p) => match open_key(s3, p, false, None).await {
            Ok(id) => id,
            Err(KeyError::WrongPassphrase) => bail!("the passphrase does not open this bucket's key: nothing was written"),
            Err(KeyError::Other(e)) => return Err(e),
        },
        None => None,
    };
    let mut report = RestoreReport::default();
    let keys: Vec<String> = s3.list().await?;
    let sealed = keys.iter().any(|k| *k == s3.key(KEY_OBJECT));
    let manifest: Option<Manifest> = match &identity {
        Some(id) => match s3.get_bytes(&s3.key(MANIFEST_OBJECT), SMALL_OBJECT).await? {
            Some(sealed) => Some(serde_json::from_slice(&open_sealed(&sealed, id, MANIFEST_OBJECT).context("the manifest does not open with the bucket's key")?)?),
            None => None,
        },
        None => None,
    };
    let manifest = match manifest {
        Some(m) => Some(m),
        None if identity.is_none() => match s3.get_bytes(&s3.key(PLAIN_MANIFEST_OBJECT), SMALL_OBJECT).await? {
            Some(json) => Some(serde_json::from_slice(&json)?),
            None => None,
        },
        None => None,
    };
    report.manifest_time = manifest.as_ref().map(|m| m.time.clone());
    if sealed && identity.is_none() {
        report.problem = Some("the bucket is encrypted: set RM_S3_PASSPHRASE to restore all of it".into());
    } else if sealed && manifest.is_none() {
        report.problem = Some("the bucket is encrypted but has no manifest: nothing could be checked".into());
    }
    // an encrypted bucket whose manifest opened: only what it lists, in the form it lists
    let strict = sealed && identity.is_some() && manifest.is_some();
    let manifest_at = manifest.as_ref().and_then(|m| chrono::DateTime::parse_from_rfc3339(&m.time).ok()).map(|t| t.to_utc());
    let strip = s3.key_prefix();
    let all: HashSet<&str> = keys.iter().map(String::as_str).collect();
    let mut done: HashSet<String> = HashSet::new();
    std::fs::create_dir_all(data_dir)?;
    for key in &keys {
        let Some(name) = key.strip_prefix(&strip) else { continue };
        if name.starts_with(".rmfakecloud/") {
            continue;
        }
        let (relative, kind) = match name.strip_suffix(".age") {
            Some(r) => (r, Kind::Age),
            None => (name, Kind::Plain),
        };
        // never outside the data folder, and never a work file
        if !safe_relative(relative) || classify(relative, true).is_none() && relative != DB_FILE {
            tracing::warn!("s3pull: skipping unexpected key {key}");
            continue;
        }
        if kind == Kind::Age && identity.is_none() {
            report.skipped_encrypted += 1;
            continue;
        }
        let expected = manifest.as_ref().and_then(|m| m.files.get(relative));
        // a root the manifest holds is written from it, below, whatever the bucket's object says by now
        if expected.is_some_and(|e| e.inline.is_some() && e.kind == kind) {
            continue;
        }
        if strict {
            match expected {
                // blobs and roots a sync sent after the manifest: what the manifest's root names does not need them
                None if kind == Kind::Plain && in_sync_folder(relative) => {
                    report.newer_left_out += 1;
                    continue;
                }
                // a file removed here since (only this server holds the key that encrypted it): it stays removed
                None if kind == Kind::Age => {
                    report.removed += 1;
                    continue;
                }
                None => {
                    report.unlisted.push(name.to_string());
                    continue;
                }
                Some(e) if e.kind != kind => {
                    report.unlisted.push(name.to_string());
                    continue;
                }
                Some(_) => {}
            }
        } else {
            // a profile in both forms: the encrypted one is the newer
            if kind == Kind::Plain && identity.is_some() && all.contains(format!("{key}.age").as_str()) {
                continue;
            }
            // an encrypted file the manifest no longer lists was removed here
            if kind == Kind::Age && manifest.is_some() && expected.is_none() {
                continue;
            }
        }
        let path = data_dir.join(relative);
        if path.exists() {
            report.kept += 1;
            done.insert(relative.to_string());
            continue;
        }
        let dir = path.parent().ok_or_else(|| anyhow!("no parent"))?;
        private_dirs(dir)?;
        let tmp = dir.join(format!(".tmp-{}", uuid::Uuid::new_v4()));
        let got = match kind {
            Kind::Plain => fetch_plain(s3, key, &tmp).await.map(|o| o.map(|(sha, n)| (sha, n, None))),
            Kind::Age => fetch_encrypted(s3, key, &tmp, identity.as_ref().expect("checked above"), relative).await.map(|o| o.map(|(sha, n, t)| (sha, n, Some(t)))),
        };
        let checked = match (got, expected) {
            (Err(e), _) => Err(e),
            (Ok(None), _) => Ok(false),
            (Ok(Some(_)), None) => Ok(true),
            (Ok(Some((sha, size, sent))), Some(e)) => {
                if sha == e.sha256 && size == e.size {
                    Ok(true)
                } else if kind == Kind::Plain && relative.ends_with("/.root.history") {
                    // append-only: the part the manifest covers
                    take_prefix(&tmp, e).map(|()| {
                        report.newer_left_out += 1;
                        true
                    })
                } else if sent.zip(manifest_at).is_some_and(|(sent, at)| sent > at) {
                    report.newer += 1;
                    Ok(true)
                } else {
                    Err(anyhow!("does not match the manifest"))
                }
            }
        };
        match checked {
            Ok(true) => {
                restrict(&tmp);
                std::fs::rename(&tmp, &path)?;
                report.restored += 1;
                done.insert(relative.to_string());
            }
            Ok(false) => {
                let _ = std::fs::remove_file(&tmp);
            }
            Err(e) => {
                let _ = std::fs::remove_file(&tmp);
                tracing::error!("s3pull: {relative}: {e:#}");
                report.failed.push(relative.to_string());
            }
        }
    }
    if let Some(m) = &manifest {
        // the roots the manifest covers, from the manifest itself
        for (relative, e) in m.files.iter().filter(|(_, e)| e.inline.is_some()) {
            let content = e.inline.as_deref().unwrap_or_default();
            let path = data_dir.join(relative);
            if !safe_relative(relative) || classify(relative, true) != Some(Kind::Plain) {
                report.failed.push(relative.clone());
            } else if path.exists() {
                report.kept += 1;
                done.insert(relative.clone());
            } else if hex::encode(Sha256::digest(content.as_bytes())) != e.sha256 || content.len() as u64 != e.size {
                report.failed.push(relative.clone());
            } else {
                private_dirs(path.parent().ok_or_else(|| anyhow!("no parent"))?)?;
                crate::storage::write_atomic(&path, content.as_bytes())?;
                report.restored += 1;
                done.insert(relative.clone());
            }
        }
        report.missing = m.files.keys().filter(|r| !done.contains(*r) && !report.failed.contains(r)).cloned().collect();
    }
    Ok(report)
}

/// `users/<uid>/sync/<name>`.
fn in_sync_folder(relative: &str) -> bool {
    matches!(relative.split('/').collect::<Vec<_>>().as_slice(), ["users", _, "sync", _])
}

/// Cuts the downloaded file at `tmp` to the part the manifest's entry covers, when that part is what it summed.
fn take_prefix(tmp: &Path, e: &Entry) -> Result<()> {
    let mut f = std::fs::OpenOptions::new().read(true).write(true).open(tmp)?;
    if f.metadata()?.len() < e.size {
        bail!("shorter than the manifest");
    }
    let mut h = Sha256::new();
    std::io::copy(&mut (&mut f).take(e.size), &mut h)?;
    if hex::encode(h.finalize()) != e.sha256 {
        bail!("does not match the manifest");
    }
    f.set_len(e.size)?;
    Ok(())
}

/// Folders as the server makes them: only its own user enters them.
fn private_dirs(dir: &Path) -> std::io::Result<()> {
    let mut b = std::fs::DirBuilder::new();
    b.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
    b.create(dir)
}

/// Only the server's own user reads what a restore writes.
fn restrict(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }
    #[cfg(not(unix))]
    let _ = path;
}

/// A plain object to `tmp`: its sha256 and size, None when the bucket does not have it.
async fn fetch_plain(s3: &S3, key: &str, tmp: &Path) -> Result<Option<(String, u64)>> {
    if !s3.get_to_file(key, tmp).await? {
        return Ok(None);
    }
    let p = tmp.to_path_buf();
    Ok(Some(tokio::task::spawn_blocking(move || sum_file(&p)).await??))
}

/// An encrypted object decrypted to `tmp` as it arrives: the sha256 and size of what it holds. Fails, writing
/// nothing that stays, when any part of it does not authenticate.
async fn fetch_encrypted(s3: &S3, key: &str, tmp: &Path, id: &age::pq::Identity, relative: &str) -> Result<Option<(String, u64, chrono::DateTime<chrono::Utc>)>> {
    use futures::TryStreamExt;
    let Some(resp) = s3.get_response(key).await? else { return Ok(None) };
    let body = tokio_util::io::StreamReader::new(resp.bytes_stream().map_err(std::io::Error::other));
    let (tmp, id, relative) = (tmp.to_path_buf(), id.clone(), relative.to_string());
    let summed = tokio::task::spawn_blocking(move || -> Result<(String, u64, chrono::DateTime<chrono::Utc>)> {
        let input = tokio_util::io::SyncIoBridge::new(body);
        let dec = age::Decryptor::new(input)?;
        let mut r = dec.decrypt(std::iter::once(&id as &dyn age::Identity))?;
        let sent = read_header(&mut r, &relative)?;
        let mut out = std::fs::OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        let mut h = Sha256::new();
        let mut buf = vec![0u8; 1 << 16];
        let mut n = 0u64;
        loop {
            let got = r.read(&mut buf)?;
            if got == 0 {
                break;
            }
            n += got as u64;
            if n > LARGEST_FILE {
                bail!("larger than {} GiB", LARGEST_FILE >> 30);
            }
            h.update(&buf[..got]);
            out.write_all(&buf[..got])?;
        }
        out.sync_all()?;
        Ok((hex::encode(h.finalize()), n, sent))
    })
    .await??;
    Ok(Some(summed))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::s3::tests::{fake_config, fake_s3, Store};
    use serde_json::json;

    const PASS: &str = "CHANGE_ME correct horse";

    fn pass(p: &str) -> SecretString {
        SecretString::from(p.to_string())
    }

    /// A bucket and a backup of `dir`, parts of 64 KiB, a quick scrypt.
    async fn bucket() -> (Arc<S3>, Store) {
        let (endpoint, store) = fake_s3().await;
        let mut s3 = S3::new(fake_config(endpoint)).unwrap();
        s3.part_size = 64 << 10;
        (Arc::new(s3), store)
    }

    fn backup_of(s3: &Arc<S3>, dir: &Path, p: Option<&str>) -> Backup {
        let mut b = Backup::new(s3.clone(), dir.to_path_buf(), p.map(pass));
        b.work_factor = Some(8);
        b
    }

    fn put(dir: &Path, rel: &str, data: &[u8]) {
        let p = dir.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, data).unwrap();
    }

    /// The files a restore must give back: everything copied but the database (compared through a server instead).
    fn copied(dir: &Path) -> BTreeMap<String, Vec<u8>> {
        walk(dir).into_iter().filter(|(r, _, _)| r != DB_FILE && classify(r, true).is_some()).map(|(r, _, _)| (r.clone(), std::fs::read(dir.join(&r)).unwrap())).collect()
    }

    #[test]
    fn what_goes_and_how() {
        let plain = ["users/u/sync/root", "users/u/sync/.root.history", "users/u/archive/d.rmdoc", "users/.renamed.json", "users/.deleted.json"];
        for p in plain {
            assert_eq!(classify(p, true), Some(Kind::Plain), "{p}");
            assert_eq!(classify(p, false), Some(Kind::Plain), "{p}");
        }
        assert_eq!(classify("users/u/.userprofile", false), Some(Kind::Plain));
        assert_eq!(classify("users/u/.userprofile", true), Some(Kind::Age));
        let secret = ["jwt.key", "rmfakecloud.db", "tablets/t/id_ed25519", "tablets/t/link.json", "tablets/t/backups/20260101T000000Z.tar", "tablets/t/backups/20260101T000000Z.tar.owner", "queue.json", "mods/settings.json", "users/u/obsidian/config.json", "users/u/paprika/session", "users/u/notes/records.json", "templates/a.template", "tablets/.timeline/t.jsonl"];
        for p in secret {
            assert_eq!(classify(p, true), Some(Kind::Age), "{p}");
            assert_eq!(classify(p, false), None, "{p} needs the passphrase");
        }
        let out = [
            "users/u/sync/.tmp-1",
            "users/u/.tree",
            "users/u/.crc32c",
            "users/u/.cache/x-annotated.pdf",
            "users/u/paprika/photos/a.png",
            "users/u/paprika/recipes.json",
            "users/u/.obsidian-1.pdf",
            "users/u/sync/aa.moving",
            "tablets/t/backups/x.tar.part",
            "tablets/t/backups/x.tar.check",
            "tablets/t/backups/x.tar.restore",
            "tablets/t/.transfer-0123",
            "tablets/t/.download-0123",
            "tablets/t/.os-ready.swu",
            "mods/previews/abc",
            "mods/previews/abc.part123",
            "mods/APKINDEX-aarch64.tar.gz",
            "mods/metadata.json",
            "rmfakecloud.db-wal",
            "rmfakecloud.db-shm",
            ".s3-sent.json",
            "update-check.json",
            ".write-check.1.2",
            "rmfakecloud.lock",
            "users/../jwt.key",
        ];
        for p in out {
            assert_eq!(classify(p, true), None, "{p}");
        }
        assert_eq!(object_of("jwt.key", Kind::Age), "jwt.key.age");
    }

    /// The whole folder goes to the bucket and comes back into an empty folder; a server started from it has the
    /// account, its sessions, its document, the linked tablet and that tablet's backup.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_restored_folder_starts_a_working_server() {
        let (s3, store) = bucket().await;
        let old = tempfile::tempdir().unwrap();
        let (secret, _) = crate::config::stored_secret(old.path()).unwrap();
        let mut cfg = crate::config::Config::for_tests();
        cfg.data_dir = old.path().to_path_buf();
        cfg.jwt_secret_key = crate::config::derive_key(secret.as_bytes());
        let app = crate::api::App::new(Arc::new(cfg)).unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let router = crate::api::router(app.clone()).into_make_service_with_connect_info::<std::net::SocketAddr>();
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        let http = reqwest::Client::new();
        let token = http.post(format!("{base}/ui/api/login")).json(&json!({"email": "owner", "password": "a-test-password"})).send().await.unwrap().text().await.unwrap();
        let form = reqwest::multipart::Form::new().text("parent", "root").part("file", reqwest::multipart::Part::bytes(crate::pages::tests::tiny_pdf(1)).file_name("Kept note.pdf"));
        assert!(http.post(format!("{base}/ui/api/documents/upload")).bearer_auth(&token).multipart(form).send().await.unwrap().status().is_success());
        let listed = |base: String, token: String| async move { http_get(&base, &token, "/ui/api/documents").await };
        assert!(listed(base.clone(), token.clone()).await.contains("Kept note"));

        // a linked tablet, its key and a backup (larger than a part) the account owns
        let account = app.db.account_key("owner").unwrap();
        let host_key = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAICHANGEME";
        std::fs::create_dir_all(old.path().join("tablets/tablet1/backups")).unwrap();
        app.links.save("tablet1", &crate::link::LinkInfo { linked: true, account: "owner".into(), host_key: host_key.into(), address: "192.0.2.10".into(), ..Default::default() }).unwrap();
        // a stand-in for the link key, put together so no key header sits in the source
        put(old.path(), "tablets/tablet1/id_ed25519", format!("-----BEGIN {} KEY-----\nCHANGE_ME\n", "OPENSSH PRIVATE").as_bytes());
        let tar: Vec<u8> = (0..200_000u32).map(|i| (i % 253) as u8).collect();
        put(old.path(), "tablets/tablet1/backups/20260101T000000Z.tar", &tar);
        put(old.path(), "tablets/tablet1/backups/20260101T000000Z.tar.owner", json!({"account_key": account, "host_key": host_key}).to_string().as_bytes());
        put(old.path(), "queue.json", b"[]");
        put(old.path(), "mods/settings.json", b"{}");
        put(old.path(), "users/owner/obsidian/config.json", br#"{"link":{"couchDB_PASSWORD":"CHANGE_ME"}}"#);
        put(old.path(), "users/owner/paprika/config.json", br#"{"email":"me@example.com","password":"CHANGE_ME"}"#);
        put(old.path(), "users/owner/paprika/session", b"CHANGE_ME");
        // work files and caches, left out
        put(old.path(), "users/owner/sync/.tmp-123", b"half");
        put(old.path(), "tablets/tablet1/.transfer-0123456789abcdef", b"image");
        put(old.path(), "mods/previews/abc", b"cache");

        let backup = backup_of(&s3, old.path(), Some(PASS));
        let first = backup.pass(true).await;
        assert_eq!((first.failed, first.held), (0, 0), "{first:?}");
        assert_eq!(backup.status().scope, "everything");
        {
            let objects = store.objects.lock();
            assert!(objects.contains_key("backup/.rmfakecloud/key.age") && objects.contains_key("backup/.rmfakecloud/manifest.age"));
            assert!(objects.contains_key("backup/rmfakecloud.db.age") && objects.contains_key("backup/jwt.key.age"));
            assert!(objects.contains_key("backup/tablets/tablet1/backups/20260101T000000Z.tar.age"));
            for (k, v) in objects.iter() {
                assert!(!k.contains(".tmp-") && !k.contains(".transfer-") && !k.contains("previews") && !k.ends_with("/.tree"), "{k} is left out");
                if !k.contains("/sync/") && !k.contains("/archive/") {
                    assert!(k.ends_with(".age"), "{k} goes encrypted");
                }
                for clear in [b"CHANGE_ME".as_slice(), b"PRIVATE KEY", secret.as_bytes()] {
                    assert!(!v.windows(clear.len()).any(|w| w == clear), "{k} holds a secret in clear");
                }
            }
        }
        assert!(store.multiparts.load(std::sync::atomic::Ordering::Relaxed) > 0, "the tablet backup went up in parts");
        let again = backup.pass(false).await;
        assert_eq!((again.failed, again.unchanged > 0), (0, true), "{again:?}");

        let fresh = tempfile::tempdir().unwrap();
        let restored = fresh.path().join("data");
        let report = restore(&s3, &restored, Some(&pass(PASS))).await.unwrap();
        assert!(report.ok(), "{}", report.line());
        assert!(report.manifest_time.is_some());
        let mut want = copied(old.path());
        want.retain(|r, _| classify(r, true).is_some());
        assert_eq!(copied(&restored), want);
        assert!(restored.join(DB_FILE).is_file());

        // a server started from the restored folder
        let (kept, _) = crate::config::stored_secret(&restored).unwrap();
        assert_eq!(kept, secret, "the signing key came back: sessions and tablets stay valid");
        let mut cfg = crate::config::Config::for_tests();
        cfg.data_dir = restored.clone();
        cfg.jwt_secret_key = crate::config::derive_key(kept.as_bytes());
        let back = crate::api::App::new(Arc::new(cfg)).unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base2 = format!("http://{}", listener.local_addr().unwrap());
        let router = crate::api::router(back.clone()).into_make_service_with_connect_info::<std::net::SocketAddr>();
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        assert!(listed(base2.clone(), token.clone()).await.contains("Kept note"), "the old session opens the restored server");
        let relogin = http.post(format!("{base2}/ui/api/login")).json(&json!({"email": "owner", "password": "a-test-password"})).send().await.unwrap();
        assert!(relogin.status().is_success());
        assert_eq!(back.db.account_key("owner").unwrap(), account, "the account's key came back with the database");
        assert!(back.links.link_of("tablet1", "owner").is_some_and(|l| l.linked && l.host_key == host_key));
        let backups = back.links.backup_list("tablet1", &account);
        assert_eq!(backups["backups"][0]["name"], "20260101T000000Z.tar", "{backups}");
    }

    async fn http_get(base: &str, token: &str, path: &str) -> String {
        reqwest::Client::new().get(format!("{base}{path}")).bearer_auth(token).send().await.unwrap().text().await.unwrap()
    }

    /// A wrong passphrase: a restore writes nothing, and a server copies the documents only and leaves the key alone.
    #[tokio::test]
    async fn a_wrong_passphrase_writes_nothing() {
        let (s3, store) = bucket().await;
        let dir = tempfile::tempdir().unwrap();
        put(dir.path(), "users/u/sync/root", b"r");
        put(dir.path(), "jwt.key", b"0123456789abcdef0123456789abcdef");
        assert_eq!(backup_of(&s3, dir.path(), Some(PASS)).pass(true).await.failed, 0);
        let key_before = store.objects.lock()["backup/.rmfakecloud/key.age"].clone();

        let fresh = tempfile::tempdir().unwrap();
        let err = restore(&s3, fresh.path(), Some(&pass("CHANGE_ME wrong passphrase"))).await.unwrap_err().to_string();
        assert!(err.contains("does not open") && !err.contains("wrong passphrase"), "{err}");
        assert_eq!(std::fs::read_dir(fresh.path()).unwrap().count(), 0, "nothing was written");

        let other = tempfile::tempdir().unwrap();
        put(other.path(), "users/v/sync/root", b"v");
        put(other.path(), "queue.json", b"[]");
        let wrong = backup_of(&s3, other.path(), Some("CHANGE_ME wrong passphrase"));
        let r = wrong.pass(false).await;
        assert_eq!(wrong.status().scope, "wrongPassphrase");
        assert_eq!((r.sent, r.held), (1, 1), "{r:?}");
        assert_eq!(store.objects.lock()["backup/.rmfakecloud/key.age"], key_before, "the key is never replaced");
        assert!(!store.objects.lock().contains_key("backup/queue.json") && !store.objects.lock().contains_key("backup/queue.json.age"));
        assert!(!format!("{:?}", wrong.status()).contains("wrong passphrase"));
    }

    /// One changed byte in the bucket fails that file, encrypted or plain; the rest is restored.
    #[tokio::test]
    async fn a_changed_byte_fails_that_file() {
        let (s3, store) = bucket().await;
        let dir = tempfile::tempdir().unwrap();
        put(dir.path(), "users/u/sync/root", b"root hash");
        put(dir.path(), "users/u/archive/d.rmdoc", b"archived");
        put(dir.path(), "queue.json", b"[1,2,3]");
        put(dir.path(), "mods/settings.json", b"{}");
        assert_eq!(backup_of(&s3, dir.path(), Some(PASS)).pass(true).await.failed, 0);
        for key in ["backup/queue.json.age", "backup/users/u/archive/d.rmdoc", "backup/users/u/sync/root"] {
            let mut objects = store.objects.lock();
            let o = objects.get_mut(key).unwrap();
            let last = o.len() - 1;
            o[last] ^= 1;
        }
        let fresh = tempfile::tempdir().unwrap();
        let report = restore(&s3, fresh.path(), Some(&pass(PASS))).await.unwrap();
        assert!(!report.ok());
        let mut failed = report.failed.clone();
        failed.sort();
        assert_eq!(failed, ["queue.json", "users/u/archive/d.rmdoc"]);
        assert!(!fresh.path().join("queue.json").exists() && !fresh.path().join("users/u/archive/d.rmdoc").exists());
        // the root is the one the manifest itself holds, whatever the bucket's object says
        assert_eq!(std::fs::read(fresh.path().join("users/u/sync/root")).unwrap(), b"root hash");
        assert!(fresh.path().join("mods/settings.json").exists());
    }

    /// Without a passphrase only the documents and profiles go, as before; a bucket from before restores as before,
    /// and turning the passphrase on moves the profile to its encrypted copy.
    #[tokio::test]
    async fn without_a_passphrase_and_from_before() {
        let (s3, store) = bucket().await;
        let dir = tempfile::tempdir().unwrap();
        put(dir.path(), "users/u/.userprofile", b"profile");
        put(dir.path(), "users/u/sync/root", b"r");
        put(dir.path(), "tablets/t/id_ed25519", b"key");
        put(dir.path(), "jwt.key", b"0123456789abcdef0123456789abcdef");
        let plain = backup_of(&s3, dir.path(), None);
        let r = plain.pass(true).await;
        assert_eq!((r.sent, r.failed), (2, 0), "{r:?}");
        assert_eq!(plain.status().scope, "documents");
        let keys: Vec<String> = store.objects.lock().keys().cloned().collect();
        assert_eq!(keys, ["backup/.rmfakecloud/manifest.json", "backup/users/u/.userprofile", "backup/users/u/sync/root"]);

        // a bucket from before, restored with or without a passphrase
        store.objects.lock().remove("backup/.rmfakecloud/manifest.json");
        for p in [None, Some(pass(PASS))] {
            let fresh = tempfile::tempdir().unwrap();
            let report = restore(&s3, fresh.path(), p.as_ref()).await.unwrap();
            assert!(report.ok() && report.restored == 2 && report.manifest_time.is_none(), "{}", report.line());
            assert_eq!(std::fs::read(fresh.path().join("users/u/.userprofile")).unwrap(), b"profile");
        }

        // the passphrase turned on: everything goes, and the plain profile leaves the bucket
        let all = backup_of(&s3, dir.path(), Some(PASS));
        let r = all.pass(false).await;
        assert_eq!(r.failed, 0, "{r:?}");
        let objects = store.objects.lock().clone();
        assert!(objects.contains_key("backup/users/u/.userprofile.age") && objects.contains_key("backup/jwt.key.age") && objects.contains_key("backup/tablets/t/id_ed25519.age"));
        assert!(!objects.contains_key("backup/users/u/.userprofile"), "the plain profile was taken out");
        assert_eq!(*store.deleted.lock(), ["backup/users/u/.userprofile"]);
        let fresh = tempfile::tempdir().unwrap();
        let report = restore(&s3, fresh.path(), Some(&pass(PASS))).await.unwrap();
        assert!(report.ok(), "{}", report.line());
        assert_eq!(std::fs::read(fresh.path().join("tablets/t/id_ed25519")).unwrap(), b"key");
        // without the passphrase, the encrypted part is left out and said so
        let fresh = tempfile::tempdir().unwrap();
        let report = restore(&s3, fresh.path(), None).await.unwrap();
        assert!(report.skipped_encrypted >= 3 && report.line().contains("RM_S3_PASSPHRASE"), "{}", report.line());
    }

    /// A file removed here leaves the manifest, and a restore does not bring it back.
    #[tokio::test]
    async fn a_removed_file_stays_removed() {
        let (s3, _store) = bucket().await;
        let dir = tempfile::tempdir().unwrap();
        put(dir.path(), "tablets/gone/link.json", b"{}");
        put(dir.path(), "queue.json", b"[]");
        let b = backup_of(&s3, dir.path(), Some(PASS));
        assert_eq!(b.pass(true).await.sent, 2);
        std::fs::remove_file(dir.path().join("tablets/gone/link.json")).unwrap();
        b.pass(false).await;
        let fresh = tempfile::tempdir().unwrap();
        let report = restore(&s3, fresh.path(), Some(&pass(PASS))).await.unwrap();
        assert!(report.ok(), "{}", report.line());
        assert!(fresh.path().join("queue.json").exists() && !fresh.path().join("tablets/gone").exists());
    }

    /// A read of the key that fails makes no new key: the backup waits, and holds the encrypted part back.
    #[tokio::test]
    async fn a_failed_read_of_the_key_makes_no_new_key() {
        let (s3, store) = bucket().await;
        store.failing.lock().push("backup/.rmfakecloud/key.age".into());
        let dir = tempfile::tempdir().unwrap();
        put(dir.path(), "queue.json", b"[]");
        put(dir.path(), "users/u/.userprofile", b"profile");
        let b = backup_of(&s3, dir.path(), Some(PASS));
        let r = b.pass(true).await;
        assert_eq!((r.sent, r.held), (0, 2), "{r:?}");
        assert_eq!(b.status().scope, "keyUnreachable");
        assert!(store.objects.lock().keys().all(|k| !k.contains("key.age") && !k.contains("userprofile")));
        // once the store answers, the key is made and everything goes
        store.failing.lock().clear();
        assert_eq!(b.pass(false).await.sent, 2);
    }

    /// Another key in the bucket than the one the record was made with: every encrypted file goes again.
    #[tokio::test]
    async fn another_key_sends_everything_again() {
        let (s3, store) = bucket().await;
        let dir = tempfile::tempdir().unwrap();
        put(dir.path(), "queue.json", b"[]");
        put(dir.path(), "tablets/t/link.json", b"{}");
        put(dir.path(), "users/u/sync/root", b"r");
        assert_eq!(backup_of(&s3, dir.path(), Some(PASS)).pass(true).await.sent, 3);
        assert_eq!(backup_of(&s3, dir.path(), Some(PASS)).pass(false).await.sent, 0, "the record holds across starts");
        store.objects.lock().remove("backup/.rmfakecloud/key.age");
        let r = backup_of(&s3, dir.path(), Some(PASS)).pass(false).await;
        assert_eq!((r.sent, r.unchanged), (2, 1), "{r:?}");
        let fresh = tempfile::tempdir().unwrap();
        let report = restore(&s3, fresh.path(), Some(&pass(PASS))).await.unwrap();
        assert!(report.ok() && report.restored == 3, "{}", report.line());
    }

    /// Once the bucket has a key, a profile never goes up in clear: not without the passphrase, not with a wrong one.
    #[tokio::test]
    async fn an_encrypted_bucket_takes_no_plain_profile() {
        let (s3, store) = bucket().await;
        let dir = tempfile::tempdir().unwrap();
        put(dir.path(), "users/u/.userprofile", b"profile");
        put(dir.path(), "users/u/sync/root", b"r");
        assert_eq!(backup_of(&s3, dir.path(), Some(PASS)).pass(true).await.failed, 0);
        for p in [None, Some("CHANGE_ME wrong passphrase")] {
            std::fs::write(dir.path().join("users/u/.userprofile"), format!("profile {p:?}")).unwrap();
            let b = backup_of(&s3, dir.path(), p);
            b.pass(false).await;
            b.mirror("users/u/.userprofile").await;
            assert!(!store.objects.lock().contains_key("backup/users/u/.userprofile"), "{p:?}");
            assert_eq!(b.status().scope, if p.is_none() { "needsPassphrase" } else { "wrongPassphrase" });
        }
    }

    /// An edit of the same length within the same second (a password in a config) is still seen.
    #[tokio::test]
    async fn an_edit_of_the_same_length_is_seen() {
        let (s3, _store) = bucket().await;
        let dir = tempfile::tempdir().unwrap();
        put(dir.path(), "users/u/paprika/config.json", br#"{"password":"CHANGE_ME_1"}"#);
        let b = backup_of(&s3, dir.path(), Some(PASS));
        assert_eq!(b.pass(true).await.sent, 1);
        let p = dir.path().join("users/u/paprika/config.json");
        let then = std::fs::metadata(&p).unwrap().modified().unwrap();
        std::fs::write(&p, br#"{"password":"CHANGE_ME_2"}"#).unwrap();
        std::fs::File::options().write(true).open(&p).unwrap().set_modified(then).unwrap();
        assert_eq!(b.pass(false).await.sent, 1);
        assert_eq!(b.pass(false).await.sent, 0);
    }

    /// An encrypted bucket restored without its manifest, or without the passphrase, is no good restore.
    #[tokio::test]
    async fn a_restore_without_a_manifest_fails() {
        let (s3, store) = bucket().await;
        let dir = tempfile::tempdir().unwrap();
        put(dir.path(), "users/u/sync/root", b"r");
        put(dir.path(), "queue.json", b"[]");
        backup_of(&s3, dir.path(), Some(PASS)).pass(true).await;
        let fresh = tempfile::tempdir().unwrap();
        let without = restore(&s3, fresh.path(), None).await.unwrap();
        assert!(!without.ok() && without.line().contains("RM_S3_PASSPHRASE"), "{}", without.line());
        store.objects.lock().remove("backup/.rmfakecloud/manifest.age");
        let fresh = tempfile::tempdir().unwrap();
        let report = restore(&s3, fresh.path(), Some(&pass(PASS))).await.unwrap();
        assert!(!report.ok() && report.line().contains("no manifest"), "{}", report.line());
    }

    /// A link in the data folder is not followed: what it points at never goes up.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_link_is_not_followed() {
        let (s3, store) = bucket().await;
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        put(outside.path(), "secret", b"outside");
        put(outside.path(), "d/inner", b"outside");
        put(dir.path(), "queue.json", b"[]");
        std::os::unix::fs::symlink(outside.path().join("secret"), dir.path().join("mods.json")).unwrap();
        std::fs::create_dir_all(dir.path().join("users/u")).unwrap();
        std::os::unix::fs::symlink(outside.path().join("d"), dir.path().join("users/u/sync")).unwrap();
        let b = backup_of(&s3, dir.path(), Some(PASS));
        assert_eq!(b.pass(true).await.sent, 1);
        b.mirror("users/u/sync/inner").await;
        assert!(store.objects.lock().keys().all(|k| !k.contains("mods.json") && !k.contains("inner")));
    }

    /// Objects the manifest does not list, or lists in the other form, are not written, and the restore says so.
    #[tokio::test]
    async fn what_the_manifest_does_not_list_is_not_written() {
        let (s3, store) = bucket().await;
        let dir = tempfile::tempdir().unwrap();
        put(dir.path(), "users/u/.userprofile", b"profile");
        put(dir.path(), "users/u/sync/root", b"r");
        backup_of(&s3, dir.path(), Some(PASS)).pass(true).await;
        {
            let mut objects = store.objects.lock();
            objects.insert("backup/users/intruder/.userprofile".into(), b"is_admin: true".to_vec());
            objects.insert("backup/queue.json".into(), b"[]".to_vec());
            objects.insert("backup/users/u/.userprofile".into(), b"is_admin: true".to_vec());
            objects.insert("backup/users/u/sync/0123".into(), b"a blob after the manifest".to_vec());
        }
        let fresh = tempfile::tempdir().unwrap();
        let report = restore(&s3, fresh.path(), Some(&pass(PASS))).await.unwrap();
        assert!(!report.ok(), "{}", report.line());
        let mut unlisted = report.unlisted.clone();
        unlisted.sort();
        assert_eq!(unlisted, ["queue.json", "users/intruder/.userprofile", "users/u/.userprofile"]);
        assert!(!fresh.path().join("users/intruder").exists() && !fresh.path().join("queue.json").exists());
        assert_eq!(std::fs::read(fresh.path().join("users/u/.userprofile")).unwrap(), b"profile", "the listed, encrypted profile");
        assert!(!fresh.path().join("users/u/sync/0123").exists() && report.newer_left_out == 1);
    }

    /// An encrypted object at another path than its own, or an older copy put back, is refused.
    #[tokio::test]
    async fn a_moved_or_older_copy_is_refused() {
        let (s3, store) = bucket().await;
        let dir = tempfile::tempdir().unwrap();
        put(dir.path(), "users/u/.userprofile", b"u's profile");
        put(dir.path(), "users/v/.userprofile", b"v's profile");
        put(dir.path(), "queue.json", b"[1]");
        let b = backup_of(&s3, dir.path(), Some(PASS));
        b.pass(true).await;
        let old_queue = store.objects.lock()["backup/queue.json.age"].clone();
        std::fs::write(dir.path().join("queue.json"), b"[2]").unwrap();
        b.pass(false).await;
        {
            let mut objects = store.objects.lock();
            let v = objects["backup/users/v/.userprofile.age"].clone();
            objects.insert("backup/users/u/.userprofile.age".into(), v);
            objects.insert("backup/queue.json.age".into(), old_queue);
        }
        let fresh = tempfile::tempdir().unwrap();
        let report = restore(&s3, fresh.path(), Some(&pass(PASS))).await.unwrap();
        let mut failed = report.failed.clone();
        failed.sort();
        assert_eq!(failed, ["queue.json", "users/u/.userprofile"], "{}", report.line());
        assert!(!fresh.path().join("queue.json").exists() && !fresh.path().join("users/u/.userprofile").exists());
        assert_eq!(std::fs::read(fresh.path().join("users/v/.userprofile")).unwrap(), b"v's profile");
    }

    /// The server dies after a sync and before the manifest that covers it: the restore gives the root and history
    /// the manifest covers, the newer profile, and an ok run.
    #[tokio::test]
    async fn a_sync_after_the_manifest_restores_cleanly() {
        let (s3, _store) = bucket().await;
        let dir = tempfile::tempdir().unwrap();
        let blob = "ab".repeat(32);
        put(dir.path(), &format!("users/u/sync/{blob}"), b"tree");
        put(dir.path(), "users/u/sync/root", blob.as_bytes());
        put(dir.path(), "users/u/sync/.root.history", format!("1 {blob}\n").as_bytes());
        put(dir.path(), "users/u/.userprofile", b"profile 1");
        let b = backup_of(&s3, dir.path(), Some(PASS));
        assert_eq!(b.pass(true).await.failed, 0);
        // a sync: a new blob, a new root, a history line, the profile; mirrored, and no manifest after them
        let newer = "cd".repeat(32);
        put(dir.path(), &format!("users/u/sync/{newer}"), b"newer tree");
        put(dir.path(), "users/u/sync/root", newer.as_bytes());
        put(dir.path(), "users/u/sync/.root.history", format!("1 {blob}\n2 {newer}\n").as_bytes());
        put(dir.path(), "users/u/.userprofile", b"profile 2");
        for f in [format!("users/u/sync/{newer}"), "users/u/sync/root".into(), "users/u/sync/.root.history".into(), "users/u/.userprofile".into()] {
            b.mirror(&f).await;
        }
        let fresh = tempfile::tempdir().unwrap();
        let report = restore(&s3, fresh.path(), Some(&pass(PASS))).await.unwrap();
        assert!(report.ok(), "{}", report.line());
        assert_eq!(std::fs::read_to_string(fresh.path().join("users/u/sync/root")).unwrap(), blob, "the root the manifest covers");
        assert_eq!(std::fs::read_to_string(fresh.path().join("users/u/sync/.root.history")).unwrap(), format!("1 {blob}\n"));
        assert!(fresh.path().join(format!("users/u/sync/{blob}")).exists());
        assert_eq!(std::fs::read(fresh.path().join("users/u/.userprofile")).unwrap(), b"profile 2", "the newer profile");
        assert_eq!((report.newer, report.newer_left_out), (1, 2), "{}", report.line());
        // once the manifest follows the mirror, the newest state restores
        b.publish_manifest().await;
        let fresh = tempfile::tempdir().unwrap();
        let report = restore(&s3, fresh.path(), Some(&pass(PASS))).await.unwrap();
        assert!(report.ok() && report.newer == 0, "{}", report.line());
        assert_eq!(std::fs::read_to_string(fresh.path().join("users/u/sync/root")).unwrap(), newer);
    }

    /// The running server's lock file never goes up, and one planted in the bucket is never written by a restore.
    #[tokio::test]
    async fn the_server_s_lock_stays_out() {
        let (s3, store) = bucket().await;
        let dir = tempfile::tempdir().unwrap();
        put(dir.path(), "rmfakecloud.lock", b"1234");
        put(dir.path(), "queue.json", b"[]");
        let b = backup_of(&s3, dir.path(), Some(PASS));
        assert_eq!(b.pass(true).await.sent, 1);
        b.mirror("rmfakecloud.lock").await;
        assert!(store.objects.lock().keys().all(|k| !k.contains("rmfakecloud.lock")));
        store.objects.lock().insert("backup/rmfakecloud.lock".into(), b"1".to_vec());
        store.objects.lock().insert("backup/rmfakecloud.lock.age".into(), b"1".to_vec());
        let fresh = tempfile::tempdir().unwrap();
        let report = restore(&s3, fresh.path(), Some(&pass(PASS))).await.unwrap();
        assert!(report.ok(), "{}", report.line());
        assert!(!fresh.path().join("rmfakecloud.lock").exists());
    }

    /// Without a passphrase, a root sent after the plain manifest: the manifest's root is written and the run is ok.
    #[tokio::test]
    async fn a_newer_root_without_a_passphrase_restores_cleanly() {
        let (s3, _store) = bucket().await;
        let dir = tempfile::tempdir().unwrap();
        put(dir.path(), "users/u/sync/root", b"first");
        let b = backup_of(&s3, dir.path(), None);
        b.pass(true).await;
        put(dir.path(), "users/u/sync/root", b"second");
        b.mirror("users/u/sync/root").await;
        let fresh = tempfile::tempdir().unwrap();
        let report = restore(&s3, fresh.path(), None).await.unwrap();
        assert!(report.ok(), "{}", report.line());
        assert_eq!(std::fs::read(fresh.path().join("users/u/sync/root")).unwrap(), b"first");
    }

    /// A manifest waits for a mirrored copy between its upload and its record, so it never lists the older sum of
    /// an object sent before it.
    #[tokio::test]
    async fn a_manifest_waits_for_a_copy_in_flight() {
        let (s3, _store) = bucket().await;
        let dir = tempfile::tempdir().unwrap();
        put(dir.path(), "queue.json", b"[1]");
        let b = Arc::new(backup_of(&s3, dir.path(), Some(PASS)));
        b.pass(true).await;
        let held = b.sending.read().await;
        let publishing = tokio::spawn({
            let b = b.clone();
            async move { b.publish_manifest().await }
        });
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert!(!publishing.is_finished(), "the manifest waits while a copy is between upload and record");
        drop(held);
        publishing.await.unwrap();
    }

    #[test]
    fn keys_from_the_bucket_stay_inside() {
        for bad in ["../x", "a/../b", "/abs", "a//b", "c:/x", "a\\b", ""] {
            assert!(!safe_relative(bad), "{bad}");
        }
        assert!(safe_relative("tablets/t/link.json"));
    }
}
