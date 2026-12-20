//! Filesystem storage. The on-disk layout is the Go server's, so an existing DATADIR can be reused:
//!
//! ```text
//! DATADIR/users/<uid>/.userprofile        yaml profile
//!                     <id>.metadata|.zip  sync 1.0 documents
//!                     .trash/ .cache/
//!                     .tree               cached sync 1.5 tree
//!                     sync/<hash>         sync 1.5 blobs, `root` and `.root.history`
//! ```

pub mod blob;
mod crc;
pub mod docs15;
pub mod remote;
pub mod tree;

use crate::auth::{self, Audience, StorageClaims};
use crate::config::{Config, STORAGE_EXPIRATION_MINUTES};
use crate::user::User;
use crate::util::{base_name, is_safe_component, lenient_bool, lenient_i64, lenient_string, now_rfc3339nano, sanitize, sanitize_uid};
use anyhow::{anyhow, bail, Context, Result};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

pub const USER_DIR: &str = "users";
pub const PROFILE_NAME: &str = ".userprofile";
pub const TRASH_DIR: &str = ".trash";
pub const CACHE_DIR: &str = ".cache";
pub const SYNC_FOLDER: &str = "sync";

pub const ZIP_EXT: &str = ".zip";
pub const PDF_EXT: &str = ".pdf";
pub const EPUB_EXT: &str = ".epub";
pub const RMDOC_EXT: &str = ".rmdoc";
pub const PAGE_EXT: &str = ".pagedata";

/// A document as the legacy (sync 1.0) api sees it.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct RawMetadata {
    #[serde(rename = "ID", default, deserialize_with = "lenient_string")]
    pub id: String,
    #[serde(rename = "Version", default, deserialize_with = "lenient_i64")]
    pub version: i64,
    #[serde(rename = "Message", default, deserialize_with = "lenient_string")]
    pub message: String,
    #[serde(rename = "Success", default, deserialize_with = "lenient_bool")]
    pub success: bool,
    #[serde(rename = "BlobURLGet", default, deserialize_with = "lenient_string")]
    pub blob_url_get: String,
    #[serde(rename = "BlobURLGetExpires", default, deserialize_with = "lenient_string")]
    pub blob_url_get_expires: String,
    #[serde(rename = "ModifiedClient", default, deserialize_with = "lenient_string")]
    pub modified_client: String,
    #[serde(rename = "Type", default, deserialize_with = "lenient_string")]
    pub typ: String,
    #[serde(rename = "VissibleName", default, deserialize_with = "lenient_string")]
    pub vissible_name: String,
    #[serde(rename = "CurrentPage", default, deserialize_with = "lenient_i64")]
    pub current_page: i64,
    #[serde(rename = "Bookmarked", default, deserialize_with = "lenient_bool")]
    pub bookmarked: bool,
    #[serde(rename = "Parent", default, deserialize_with = "lenient_string")]
    pub parent: String,
}

/// What document creation hands back to the api layer.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Document {
    #[serde(rename = "ID")]
    pub id: String,
    #[serde(rename = "Type")]
    pub typ: String,
    #[serde(rename = "Parent")]
    pub parent: String,
    #[serde(rename = "Name")]
    pub name: String,
    #[serde(rename = "Version")]
    pub version: i64,
}

pub struct Storage {
    pub cfg: Arc<Config>,
    /// Queue of freshly written files (relative to the data directory) for the optional S3 mirror.
    pub mirror: std::sync::OnceLock<tokio::sync::mpsc::UnboundedSender<String>>,
    /// One lock per user guards the root generation check-and-set.
    root_locks: Mutex<HashMap<String, Arc<Mutex<()>>>>,
    /// One lock per user guards a profile's read, change and write, so two changes at once (an unpair and a password
    /// change) both stay.
    profile_locks: Mutex<HashMap<String, Arc<Mutex<()>>>>,
    /// Former user names and the account each one belongs to now (`users/.renamed.json`). Tokens are
    /// signed with the name an account had at the time, so paired tablets keep working after a rename.
    renamed: std::sync::RwLock<HashMap<String, String>>,
    /// Names of removed accounts (`users/.deleted.json`): never given to a new account, so a tablet paired with the
    /// removed one does not sync into it.
    deleted: std::sync::RwLock<std::collections::BTreeSet<String>>,
    /// One lock per user guards the refresh of the `.tree` cache, and holds the tree as it was last read or written,
    /// with the size and modification time the file had then.
    tree_locks: Mutex<HashMap<String, Arc<Mutex<KeptTree>>>>,
    /// Each user's library as the last commit left it (see `remote`).
    libraries: Mutex<HashMap<String, Arc<Mutex<rmapi::sync::Tree>>>>,
    /// Each user's blob crcs, read from `.crc32c` when first needed (see `crc`).
    crcs: Mutex<HashMap<String, crc::Crcs>>,
    /// The free space tests pretend the data disk has.
    #[cfg(test)]
    pub fake_free: Mutex<Option<u64>>,
    /// The upload cap tests set.
    #[cfg(test)]
    pub fake_cap: Mutex<Option<u64>>,
}

/// An upload that can not be taken: over the size cap, or the data disk is down to its floor.
#[derive(Debug, PartialEq)]
pub enum NoRoom {
    TooLarge(u64),
    /// below the floor, in bytes
    DiskFull(u64),
}

impl std::fmt::Display for NoRoom {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            NoRoom::TooLarge(cap) => write!(f, "the upload is larger than {} MB, the most this server takes", cap >> 20),
            NoRoom::DiskFull(floor) => write!(f, "the server's disk has less than {} MB free", floor >> 20),
        }
    }
}
impl std::error::Error for NoRoom {}

/// The free space uploads leave on the data disk: `RM_DISK_FLOOR_MB`, 1024 by default.
pub fn disk_floor() -> u64 {
    std::env::var("RM_DISK_FLOOR_MB").ok().and_then(|v| v.trim().parse::<u64>().ok()).unwrap_or(1024) << 20
}

/// The largest single upload: `RM_MAX_UPLOAD_MB`, 4096 by default (far above any document a reMarkable holds).
pub fn max_upload() -> u64 {
    std::env::var("RM_MAX_UPLOAD_MB").ok().and_then(|v| v.trim().parse::<u64>().ok()).filter(|v| *v > 0).unwrap_or(4096) << 20
}

/// Free bytes on the disk of `dir`; as much as can be when it can not be read.
pub(crate) fn free_bytes(dir: &Path) -> u64 {
    unlimited_unless_read(fs4::available_space(dir))
}

/// A free space that could not be read counts as unlimited: a failed reading never refuses an upload.
fn unlimited_unless_read(free: std::io::Result<u64>) -> u64 {
    free.unwrap_or(u64::MAX)
}

/// How often, in bytes received, an upload looks at the free space again.
const ROOM_CHECK_EVERY: u64 = 32 << 20;

/// Counts an upload as it arrives: refuses it past the size cap, and when the data disk goes below its floor.
pub struct Upload<'a> {
    st: &'a Storage,
    cap: u64,
    floor: u64,
    pub received: u64,
    next_check: u64,
}

impl Upload<'_> {
    /// Takes `n` more bytes.
    pub fn take(&mut self, n: u64) -> std::result::Result<(), NoRoom> {
        self.received += n;
        if self.received > self.cap {
            return Err(NoRoom::TooLarge(self.cap));
        }
        if self.received >= self.next_check {
            self.next_check = self.received + ROOM_CHECK_EVERY;
            if self.st.free_space() < self.floor {
                tracing::warn!("an upload was stopped: {}", NoRoom::DiskFull(self.floor));
                return Err(NoRoom::DiskFull(self.floor));
            }
        }
        Ok(())
    }
}

const RENAMED_FILE: &str = ".renamed.json";
const DELETED_FILE: &str = ".deleted.json";

/// A file's size and modification time: while both are unchanged, a copy read from it is still the file.
pub(crate) type FileStamp = (u64, std::time::SystemTime);

/// A user's tree as `.tree` held it when it was last read or written here.
pub(crate) type KeptTree = Option<(FileStamp, tree::HashTree)>;

pub(crate) fn file_stamp(path: &Path) -> Option<FileStamp> {
    let m = std::fs::metadata(path).ok()?;
    Some((m.len(), m.modified().ok()?))
}

pub fn ext_of(name: &str) -> &str {
    let base = name.rsplit('/').next().unwrap_or(name);
    base.rfind('.').map(|i| &base[i..]).unwrap_or("")
}

pub fn create_content(ext: &str) -> String {
    let file_type = ext.trim_start_matches('.');
    format!(
        r#"
{{
	"dummyDocument": false,
	"extraMetadata": {{
		"LastPen": "Finelinerv2",
		"LastTool": "Finelinerv2",
		"ThicknessScale": "",
		"LastFinelinerv2Size": "1"
	}},
	"fileType": "{file_type}",
	"fontName": "",
	"lastOpenedPage": 0,
	"lineHeight": -1,
	"margins": 180,
	"orientation": "portrait",
	"pageCount": 0,
	"pages": [],
	"textScale": 1,
	"transform": {{
		"m11": 1,
		"m12": 0,
		"m13": 0,
		"m21": 0,
		"m22": 1,
		"m23": 0,
		"m31": 0,
		"m32": 0,
		"m33": 1
	}}
}}
"#
    )
}

/// Writes atomically: temp file in the same directory, then rename.
pub fn write_atomic(path: &Path, data: &[u8]) -> Result<()> {
    let dir = path.parent().ok_or_else(|| anyhow!("no parent"))?;
    let tmp = dir.join(format!(".tmp-{}", uuid::Uuid::new_v4()));
    let res = (|| -> Result<()> {
        let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        set_private(&f);
        f.write_all(data)?;
        f.sync_data().ok();
        std::fs::rename(&tmp, path)?;
        Ok(())
    })();
    if res.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    res
}

#[cfg(unix)]
fn set_private(f: &std::fs::File) {
    use std::os::unix::fs::PermissionsExt;
    let _ = f.set_permissions(std::fs::Permissions::from_mode(0o600));
}
#[cfg(not(unix))]
fn set_private(_f: &std::fs::File) {}

fn mkdir_private(p: &Path) -> Result<()> {
    std::fs::create_dir_all(p)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o700));
    }
    Ok(())
}

impl Storage {
    pub fn new(cfg: Arc<Config>) -> Result<Storage> {
        let s = Storage { cfg, mirror: Default::default(), root_locks: Mutex::new(HashMap::new()), profile_locks: Default::default(), renamed: Default::default(), deleted: Default::default(), tree_locks: Default::default(), libraries: Default::default(), crcs: Default::default(),
            #[cfg(test)]
            fake_free: Default::default(),
            #[cfg(test)]
            fake_cap: Default::default(),
        };
        let users = s.cfg.data_dir.join(USER_DIR);
        mkdir_private(&users).with_context(|| format!("cannot create the user path {}", users.display()))?;
        if let Ok(data) = std::fs::read(users.join(RENAMED_FILE)) {
            *s.renamed.write().unwrap() = serde_json::from_slice(&data).context("users/.renamed.json is damaged")?;
        }
        if let Ok(data) = std::fs::read(users.join(DELETED_FILE)) {
            *s.deleted.write().unwrap() = serde_json::from_slice(&data).context("users/.deleted.json is damaged")?;
        }
        Ok(s)
    }

    /// Free bytes on the data disk; as much as can be when it can not be read (an unsupported filesystem), so that
    /// uploads are never refused for a reading that failed.
    pub fn free_space(&self) -> u64 {
        #[cfg(test)]
        if let Some(v) = *self.fake_free.lock().unwrap() {
            return v;
        }
        free_bytes(&self.cfg.data_dir)
    }

    /// Starts counting an upload: refused at once when the disk is already below its floor.
    pub fn upload(&self) -> std::result::Result<Upload<'_>, NoRoom> {
        #[allow(unused_mut)]
        let mut cap = max_upload();
        #[cfg(test)]
        if let Some(c) = *self.fake_cap.lock().unwrap() {
            cap = c;
        }
        self.upload_up_to(cap)
    }

    /// Starts counting an upload with a cap of its own instead of the largest upload.
    pub fn upload_up_to(&self, cap: u64) -> std::result::Result<Upload<'_>, NoRoom> {
        let floor = disk_floor();
        if self.free_space() < floor {
            tracing::warn!("an upload was refused: {}", NoRoom::DiskFull(floor));
            return Err(NoRoom::DiskFull(floor));
        }
        Ok(Upload { st: self, cap, floor, received: 0, next_check: ROOM_CHECK_EVERY })
    }

    /// The account a user name from a token stands for today.
    pub fn current_uid(&self, uid: &str) -> String {
        if let Some(to) = self.renamed.read().unwrap().get(uid) {
            return to.clone();
        }
        // a token issued for the name as typed ("Admin Test") opens the account saved under its kept characters
        // (AdminTest) when no account has the typed name
        let saved = crate::user::sanitize_email(uid);
        if saved != uid && !saved.is_empty() && !self.user_exists(uid) {
            if let Some(to) = self.renamed.read().unwrap().get(&saved) {
                return to.clone();
            }
            if self.user_exists(&saved) {
                return saved;
            }
        }
        uid.to_string()
    }

    pub(crate) fn user_exists(&self, uid: &str) -> bool {
        self.path_from_user(uid, PROFILE_NAME).map(|p| p.is_file()).unwrap_or(false)
    }

    /// True for a name an account used to have: it stays reserved, or old tokens would open the wrong account.
    pub fn is_former_name(&self, uid: &str) -> bool {
        self.renamed.read().unwrap().keys().any(|k| k.eq_ignore_ascii_case(uid)) || self.deleted.read().unwrap().iter().any(|k| k.eq_ignore_ascii_case(uid))
    }

    /// Tells the S3 backup (when there is one) that a file was written.
    pub(crate) fn mirrored(&self, path: &Path) {
        if let (Some(tx), Ok(rel)) = (self.mirror.get(), path.strip_prefix(&self.cfg.data_dir)) {
            let _ = tx.send(rel.to_string_lossy().replace('\\', "/"));
        }
    }

    pub fn archive_dir(&self, uid: &str) -> Result<PathBuf> {
        Ok(self.user_path(uid)?.join("archive"))
    }

    pub(crate) fn tree_lock(&self, uid: &str) -> Arc<Mutex<KeptTree>> {
        self.tree_locks.lock().unwrap().entry(uid.to_string()).or_default().clone()
    }

    pub(crate) fn root_lock(&self, uid: &str) -> Arc<Mutex<()>> {
        self.root_locks.lock().unwrap().entry(uid.to_string()).or_default().clone()
    }

    /// An account's folder. The id is taken as it is: one that is not a single clean path component is refused, so
    /// no id reaches another account's folder.
    pub fn user_path(&self, uid: &str) -> Result<PathBuf> {
        if !is_safe_component(uid) || sanitize_uid(uid) != uid {
            bail!("invalid user id");
        }
        Ok(self.cfg.data_dir.join(USER_DIR).join(uid))
    }

    pub fn blob_dir(&self, uid: &str) -> Result<PathBuf> {
        Ok(self.user_path(uid)?.join(SYNC_FOLDER))
    }

    pub fn path_from_user(&self, uid: &str, name: &str) -> Result<PathBuf> {
        let name = base_name(name);
        if !is_safe_component(&name) {
            bail!("invalid file name");
        }
        Ok(self.user_path(uid)?.join(name))
    }

    // ---- users

    pub fn get_user(&self, uid: &str) -> Result<User> {
        if uid.is_empty() {
            bail!("empty user");
        }
        let p = self.path_from_user(uid, PROFILE_NAME)?;
        let content = std::fs::read_to_string(&p).with_context(|| format!("cannot read profile: {}", p.display()))?;
        User::deserialize(&content).with_context(|| format!("cannot parse profile: {}", p.display()))
    }

    pub fn get_users(&self) -> Result<Vec<User>> {
        let mut users = Vec::new();
        for entry in std::fs::read_dir(self.cfg.data_dir.join(USER_DIR))? {
            let entry = entry?;
            if entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                if let Ok(u) = self.get_user(&entry.file_name().to_string_lossy()) {
                    users.push(u);
                }
            }
        }
        users.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(users)
    }

    /// Creates a new profile, fails when the user exists.
    pub fn register_user(&self, u: &User) -> Result<()> {
        if u.id.is_empty() {
            bail!("empty id");
        }
        if self.is_former_name(&u.id) {
            bail!("the name {} belonged to an account that was renamed or removed and can not be used again", u.id);
        }
        mkdir_private(&self.blob_dir(&u.id)?)?;
        let p = self.path_from_user(&u.id, PROFILE_NAME)?;
        let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(&p)?;
        set_private(&f);
        f.write_all(u.serialize()?.as_bytes())?;
        self.mirrored(&p);
        Ok(())
    }

    /// The lock of an account's profile, keyed on the account's current name in lower case: a former name, or the
    /// name in other letters (one folder on a file system that ignores case), finds the same lock.
    fn profile_lock(&self, uid: &str) -> Arc<Mutex<()>> {
        let key = self.current_uid(uid).to_lowercase();
        self.profile_locks.lock().unwrap().entry(key).or_default().clone()
    }

    pub fn update_user(&self, u: &User) -> Result<()> {
        if u.id.is_empty() {
            bail!("empty id");
        }
        let lock = self.profile_lock(&u.id);
        let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
        self.write_user(u)
    }

    /// Reads the account's profile, changes it with `change` and writes it, while no other change of that profile
    /// runs: what another change wrote meanwhile is kept. Nothing is written when `change` fails. Every change of a
    /// profile goes through here (or [`Storage::modify_user_or`]); `update_user` is for a profile made new.
    pub fn modify_user<T>(&self, uid: &str, change: impl FnOnce(&mut User) -> Result<T>) -> Result<T> {
        self.modify_user_or(uid, change)?
    }

    /// As [`Storage::modify_user`], for a change that may refuse with its own error `E`: then nothing is written and
    /// the refusal comes back inside. The outer error is a profile that could not be read or written.
    pub fn modify_user_or<T, E>(&self, uid: &str, change: impl FnOnce(&mut User) -> std::result::Result<T, E>) -> Result<std::result::Result<T, E>> {
        let lock = self.profile_lock(uid);
        let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut user = self.get_user(uid)?;
        match change(&mut user) {
            Ok(out) => {
                self.write_user(&user)?;
                Ok(Ok(out))
            }
            Err(refused) => Ok(Err(refused)),
        }
    }

    fn write_user(&self, u: &User) -> Result<()> {
        if u.id.is_empty() {
            bail!("empty id");
        }
        mkdir_private(&self.blob_dir(&u.id)?)?;
        let p = self.path_from_user(&u.id, PROFILE_NAME)?;
        write_atomic(&p, u.serialize()?.as_bytes())?;
        self.mirrored(&p);
        Ok(())
    }

    /// Gives an account another name: its folder moves and its profile is rewritten. The old name is
    /// remembered, so sessions and paired devices that were signed with it keep working.
    pub fn rename_user(&self, old: &str, new: &str) -> Result<()> {
        let new = new.trim();
        if new.is_empty() || new.len() > 64 || new.starts_with('.') || sanitize_uid(new) != new {
            bail!("that user name can not be used");
        }
        // the profile is changed under the locks of both names (one lock for a change of letter case only), taken in
        // one order so two renames can not wait on each other
        let (a, b) = (self.profile_lock(old), self.profile_lock(new));
        let (first, second) = if Arc::ptr_eq(&a, &b) { (a, None) } else if self.current_uid(old).to_lowercase() < new.to_lowercase() { (a, Some(b)) } else { (b, Some(a)) };
        let _held = first.lock().unwrap_or_else(|e| e.into_inner());
        let _held_too = second.as_ref().map(|l| l.lock().unwrap_or_else(|e| e.into_inner()));
        let mut user = self.get_user(old)?;
        let old = user.id.clone();
        let (from, to) = (self.user_path(&old)?, self.user_path(new)?);
        // a name that differs only in case is the same folder on some file systems
        if to.exists() || self.get_users()?.iter().any(|u| u.id.eq_ignore_ascii_case(new) && u.id != old) {
            bail!("a user named {new} already exists");
        }
        // going back to a name the same account had before is fine, taking somebody else's old name is not
        let mut names = self.renamed.read().unwrap().clone();
        if names.iter().any(|(k, v)| k.eq_ignore_ascii_case(new) && *v != old) || self.deleted.read().unwrap().iter().any(|k| k.eq_ignore_ascii_case(new)) {
            bail!("the name {new} belonged to another account and can not be used again");
        }
        std::fs::rename(&from, &to)?;
        user.id = new.to_string();
        user.updated_at = chrono::Utc::now().fixed_offset();
        if let Err(e) = self.write_user(&user) {
            // do not leave a folder whose profile names somebody else
            let _ = std::fs::rename(&to, &from);
            return Err(e);
        }
        names.retain(|k, _| !k.eq_ignore_ascii_case(new));
        names.values_mut().filter(|v| **v == old).for_each(|v| *v = new.to_string());
        names.insert(old, new.to_string());
        let file = self.cfg.data_dir.join(USER_DIR).join(RENAMED_FILE);
        write_atomic(&file, &serde_json::to_vec_pretty(&names)?)?;
        self.mirrored(&file);
        *self.renamed.write().unwrap() = names;
        Ok(())
    }

    pub fn remove_user(&self, uid: &str) -> Result<()> {
        if uid.is_empty() {
            bail!("empty id");
        }
        let p = self.user_path(uid)?;
        // the name is kept first: a removal that stops halfway still leaves it reserved
        let mut names = self.deleted.read().unwrap().clone();
        if names.insert(sanitize_uid(uid)) {
            let file = self.cfg.data_dir.join(USER_DIR).join(DELETED_FILE);
            write_atomic(&file, &serde_json::to_vec_pretty(&names)?)?;
            self.mirrored(&file);
            *self.deleted.write().unwrap() = names;
        }
        if p.exists() {
            std::fs::remove_dir_all(p)?;
        }
        Ok(())
    }

    // ---- sync 1.0 metadata

    pub fn get_all_metadata(&self, uid: &str) -> Result<Vec<RawMetadata>> {
        let mut result = Vec::new();
        let Ok(rd) = std::fs::read_dir(self.user_path(uid)?) else { return Ok(result) };
        let mut names: Vec<String> = rd.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        for name in names {
            if let Some(id) = name.strip_suffix(tree::METADATA_EXT) {
                match self.get_metadata(uid, id) {
                    Ok(d) => result.push(d),
                    Err(e) => tracing::error!("{e}"),
                }
            }
        }
        Ok(result)
    }

    pub fn get_metadata(&self, uid: &str, id: &str) -> Result<RawMetadata> {
        let p = self.path_from_user(uid, &format!("{id}{}", tree::METADATA_EXT))?;
        Ok(serde_json::from_slice(&std::fs::read(p)?)?)
    }

    pub fn update_metadata(&self, uid: &str, r: &RawMetadata) -> Result<()> {
        let p = self.path_from_user(uid, &format!("{}{}", r.id, tree::METADATA_EXT))?;
        write_atomic(&p, &serde_json::to_vec(r)?)
    }

    // ---- sync 1.0 documents

    pub fn document_path(&self, uid: &str, id: &str) -> Result<PathBuf> {
        self.path_from_user(uid, &format!("{id}{ZIP_EXT}"))
    }

    /// Moves an uploaded temp file in place as the document zip.
    pub fn store_document_file(&self, uid: &str, id: &str, tmp: &Path) -> Result<()> {
        blob::move_file(tmp, &self.document_path(uid, id)?)?;
        Ok(())
    }

    pub fn remove_document(&self, uid: &str, id: &str) -> Result<()> {
        let trash = self.path_from_user(uid, TRASH_DIR)?;
        mkdir_private(&trash)?;
        for ext in [tree::METADATA_EXT, ZIP_EXT] {
            let name = base_name(&format!("{id}{ext}"));
            std::fs::rename(self.path_from_user(uid, &name)?, trash.join(&name))?;
        }
        Ok(())
    }

    pub fn storage_url(&self, uid: &str, id: &str) -> Result<(String, DateTime<Utc>)> {
        let exp = Utc::now() + chrono::Duration::minutes(STORAGE_EXPIRATION_MINUTES);
        let claims = StorageClaims {
            document_id: id.to_string(),
            user_id: uid.to_string(),
            aud: Audience::Many(vec![auth::STORAGE_USAGE.into()]),
            exp: exp.timestamp(),
        };
        let token = auth::sign(&claims, &self.cfg.jwt_secret_key)?;
        Ok((format!("{}/storage/{}", self.cfg.storage_url, urlencoding::encode(&token)), exp))
    }

    fn raw_metadata(id: &str, name: &str, parent: &str, typ: &str) -> RawMetadata {
        RawMetadata {
            id: id.into(),
            vissible_name: name.into(),
            version: 1,
            modified_client: now_rfc3339nano(),
            typ: typ.into(),
            parent: parent.into(),
            ..Default::default()
        }
    }

    pub fn create_folder(&self, uid: &str, name: &str, parent: &str) -> Result<Document> {
        let id = uuid::Uuid::new_v4().to_string();
        let meta = Self::raw_metadata(&id, name, parent, tree::COLLECTION_TYPE);
        let mut buf = std::io::Cursor::new(Vec::new());
        {
            let mut w = zip::ZipWriter::new(&mut buf);
            w.start_file(format!("{id}{}", tree::CONTENT_EXT), zip::write::SimpleFileOptions::default())?;
            w.write_all(br#"{"tags":[]}"#)?;
            w.finish()?;
        }
        write_atomic(&self.document_path(uid, &id)?, buf.get_ref())?;
        self.update_metadata(uid, &meta)?;
        Ok(Document { id, typ: meta.typ, parent: String::new(), name: name.into(), version: 1 })
    }

    /// Wraps an uploaded pdf/epub (at `payload`) into a sync 1.0 document zip.
    pub fn create_document(&self, uid: &str, filename: &str, parent: &str, payload: &Path) -> Result<Document> {
        let ext = ext_of(filename).to_string();
        if ext != PDF_EXT && ext != EPUB_EXT {
            bail!("unsupported extension: {ext}");
        }
        let id = uuid::Uuid::new_v4().to_string();
        let zip_path = self.document_path(uid, &id)?;
        let tmp = zip_path.with_extension("tmp");
        let res = (|| -> Result<()> {
            let mut w = zip::ZipWriter::new(std::fs::File::create(&tmp)?);
            let opts = zip::write::SimpleFileOptions::default().large_file(true);
            w.start_file(format!("{id}{ext}"), opts)?;
            std::io::copy(&mut std::fs::File::open(payload)?, &mut w)?;
            w.start_file(format!("{id}{PAGE_EXT}"), opts)?;
            w.start_file(format!("{id}{}", tree::CONTENT_EXT), opts)?;
            w.write_all(create_content(&ext).as_bytes())?;
            w.finish()?;
            std::fs::rename(&tmp, &zip_path)?;
            Ok(())
        })();
        if res.is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
        res?;
        let name = filename.strip_suffix(&ext).unwrap_or(filename);
        let meta = Self::raw_metadata(&id, name, parent, tree::DOCUMENT_TYPE);
        self.update_metadata(uid, &meta)?;
        Ok(Document { id, typ: meta.typ, parent: String::new(), name: name.into(), version: 1 })
    }

    /// Sync 1.0 pdf export with a cache next to the user's files.
    pub fn export_document(&self, uid: &str, id: &str) -> Result<PathBuf> {
        let cache = self.path_from_user(uid, CACHE_DIR)?;
        mkdir_private(&cache)?;
        let id = sanitize(id);
        let zip_path = self.document_path(uid, &id)?;
        let raw = std::fs::metadata(&zip_path).map_err(|e| anyhow!("cant find raw document {e}"))?;
        let out = cache.join(format!("{id}-annotated.pdf"));
        if let (Ok(o), Ok(r)) = (std::fs::metadata(&out).and_then(|m| m.modified()), raw.modified()) {
            if r <= o {
                return Ok(out);
            }
        }
        let archive = rmapi::export::Archive::from_zip(&zip_path)?;
        write_atomic(&out, &crate::pages::render_pdf(&archive)?)?;
        Ok(out)
    }

    /// A fresh temp file path inside the user's blob directory (same filesystem, so renames are atomic).
    pub fn temp_path(&self, uid: &str) -> Result<PathBuf> {
        let dir = self.blob_dir(uid)?;
        mkdir_private(&dir)?;
        Ok(dir.join(format!(".tmp-{}", uuid::Uuid::new_v4())))
    }
}

#[cfg(test)]
pub(crate) mod testutil {
    use super::*;

    pub fn storage() -> (tempfile::TempDir, Storage) {
        let dir = tempfile::tempdir().unwrap();
        std::env::set_var("JWT_SECRET_KEY", "a test key of at least thirty-two bytes");
        let mut cfg = Config::from_env().unwrap();
        cfg.data_dir = dir.path().to_path_buf();
        cfg.storage_url = "http://localhost".into();
        (dir, Storage::new(Arc::new(cfg)).unwrap())
    }
}

#[cfg(test)]
mod tests {
    /// One profile has one lock, however its name is written: in other letters (one folder where the file system
    /// ignores case) or by a former name after a rename; a change made meanwhile stays through the rename.
    #[test]
    fn a_profile_has_one_lock_by_any_of_its_names() {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = crate::config::Config::for_tests();
        cfg.data_dir = dir.path().to_path_buf();
        let st = super::Storage::new(std::sync::Arc::new(cfg)).unwrap();
        st.update_user(&crate::user::User::new("alice", "CHANGE_ME").unwrap()).unwrap();
        assert!(std::sync::Arc::ptr_eq(&st.profile_lock("alice"), &st.profile_lock("ALICE")));
        assert!(!std::sync::Arc::ptr_eq(&st.profile_lock("alice"), &st.profile_lock("bob")));
        st.modify_user("alice", |u| {
            u.revoke_device("tablet1");
            Ok(())
        })
        .unwrap();
        st.rename_user("alice", "alicia").unwrap();
        assert!(std::sync::Arc::ptr_eq(&st.profile_lock("alice"), &st.profile_lock("Alicia")), "the former name finds the new name's lock");
        let u = st.get_user("alicia").unwrap();
        assert!(u.revoked_devices.contains_key("tablet1"), "the unpair stays through the rename");
        // a rename back takes the two locks in the same order, and is not held up by them
        st.rename_user("alicia", "alice").unwrap();
        assert!(st.get_user("alice").unwrap().revoked_devices.contains_key("tablet1"));
    }

    /// Every change of a stored profile reads it, changes it and writes it under its lock: outside the tests only the
    /// command line, a process of its own that makes or replaces an account, writes a profile with `update_user`.
    #[test]
    fn every_profile_change_takes_the_lock() {
        let mut found = Vec::new();
        let mut stack = vec![std::path::PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/src"))];
        while let Some(d) = stack.pop() {
            for e in std::fs::read_dir(&d).unwrap() {
                let p = e.unwrap().path();
                let name = p.file_name().unwrap().to_string_lossy().to_string();
                if p.is_dir() {
                    stack.push(p);
                } else if name.ends_with(".rs") && !name.ends_with("tests.rs") && !name.ends_with("_test.rs") {
                    let text = std::fs::read_to_string(&p).unwrap();
                    let code = text.split("#[cfg(test)]\nmod tests").next().unwrap();
                    let code = code.split("#[cfg(test)]\nmod ").next().unwrap();
                    for (n, line) in code.lines().enumerate() {
                        if line.contains(".update_user(") {
                            found.push(format!("{}:{}", p.strip_prefix(env!("CARGO_MANIFEST_DIR")).unwrap().display(), n + 1));
                        }
                    }
                }
            }
        }
        assert!(found.len() == 1 && found[0].replace('\\', "/").trim_start_matches('/').starts_with("src/cli.rs:"), "a profile written without its lock: {found:?}");
    }
    use super::testutil::storage;
    use super::*;

    /// A free space that can not be read (an unsupported filesystem) refuses no upload.
    #[test]
    fn an_unreadable_free_space_refuses_nothing() {
        assert_eq!(unlimited_unless_read(Err(std::io::Error::other("not supported"))), u64::MAX);
        assert!(free_bytes(&std::env::temp_dir()) < u64::MAX);
    }

    #[test]
    fn users_crud() {
        let (_d, s) = storage();
        let u = User::new("alice", "pw").unwrap();
        s.register_user(&u).unwrap();
        assert!(s.register_user(&u).is_err(), "register must not overwrite");
        assert_eq!(s.get_users().unwrap().len(), 1);
        assert!(s.get_user("alice").unwrap().check_password("pw").unwrap());
        assert!(s.get_user("../alice").is_err() && s.get_user("x/alice").is_err(), "an id with a path is refused, not cut");
        assert!(s.get_user("..").is_err());
        assert!(s.user_path("..").is_err());
        s.remove_user("alice").unwrap();
        assert!(s.get_user("alice").is_err());
    }

    #[test]
    fn renaming_a_user_moves_everything() {
        let (_d, st) = storage();
        st.register_user(&User::new("ana", "pass1234").unwrap()).unwrap();
        st.register_user(&User::new("ben", "pass1234").unwrap()).unwrap();
        std::fs::write(st.path_from_user("ana", "note.txt").unwrap(), b"kept").unwrap();
        st.rename_user("ana", "anabel").unwrap();
        assert!(st.get_user("ana").is_err());
        let u = st.get_user("anabel").unwrap();
        assert_eq!(u.id, "anabel");
        assert!(u.check_password("pass1234").unwrap_or(false), "the password travels along");
        assert_eq!(std::fs::read(st.path_from_user("anabel", "note.txt").unwrap()).unwrap(), b"kept");
        // taken names, the same name in another case, and unusable names are refused
        for bad in ["ben", "BEN", "", "../x", ".hidden", "a/b"] {
            assert!(st.rename_user("anabel", bad).is_err(), "{bad:?}");
        }
        assert!(st.rename_user("nobody", "somebody").is_err());
        assert_eq!(st.get_users().unwrap().len(), 2);
        // tokens signed for "ana" find the account under its new name, also after a second rename and a restart
        assert_eq!(st.current_uid("ana"), "anabel");
        st.rename_user("anabel", "bella").unwrap();
        assert_eq!((st.current_uid("ana"), st.current_uid("anabel"), st.current_uid("ben")), ("bella".into(), "bella".into(), "ben".into()));
        let again = Storage::new(st.cfg.clone()).unwrap();
        assert_eq!(again.current_uid("ana"), "bella");
        // a former name is not handed to somebody else, but its owner may take it back
        assert!(st.register_user(&User::new("ana", "pass1234").unwrap()).is_err());
        assert!(st.rename_user("ben", "Anabel").is_err());
        st.rename_user("bella", "ana").unwrap();
        assert_eq!((st.current_uid("bella"), st.current_uid("ana")), ("ana".into(), "ana".into()));
    }

    #[test]
    fn tokens_for_the_typed_name_open_the_saved_account() {
        let (_d, st) = storage();
        // created as "Admin Example", saved as AdminExample; a device paired earlier carries the typed name
        st.register_user(&User::new("Admin Example", "pass1234").unwrap()).unwrap();
        assert_eq!(st.current_uid("Admin Example"), "AdminExample");
        assert_eq!(st.get_user(&st.current_uid("Admin Example")).unwrap().id, "AdminExample");
        assert_eq!(st.current_uid("AdminExample"), "AdminExample");
        // the saved account's later renames are followed too
        st.rename_user("AdminExample", "admin2").unwrap();
        assert_eq!(st.current_uid("Admin Example"), "admin2");
        // an account that really has the typed name keeps its tokens, and unknown names stay unknown
        std::fs::create_dir_all(st.user_path("Odd Name").unwrap()).unwrap();
        std::fs::write(st.path_from_user("Odd Name", PROFILE_NAME).unwrap(), b"x").unwrap();
        st.register_user(&User::new("OddName", "pass1234").unwrap()).unwrap();
        assert_eq!(st.current_uid("Odd Name"), "Odd Name");
        assert_eq!(st.current_uid("No Body"), "No Body");
    }

    #[test]
    fn sync10_documents() {
        let (d, s) = storage();
        s.register_user(&User::new("bob", "pw").unwrap()).unwrap();
        let payload = d.path().join("in.pdf");
        std::fs::write(&payload, b"%PDF-1.4 fake").unwrap();
        let doc = s.create_document("bob", "My File.pdf", "", &payload).unwrap();
        assert_eq!(doc.name, "My File");
        let folder = s.create_folder("bob", "Folder", "").unwrap();
        let all = s.get_all_metadata("bob").unwrap();
        assert_eq!(all.len(), 2);
        let mut z = zip::ZipArchive::new(std::fs::File::open(s.document_path("bob", &doc.id).unwrap()).unwrap()).unwrap();
        assert!(z.by_name(&format!("{}.pdf", doc.id)).is_ok());
        assert!(z.by_name(&format!("{}.content", doc.id)).is_ok());
        s.remove_document("bob", &folder.id).unwrap();
        assert_eq!(s.get_all_metadata("bob").unwrap().len(), 1);
        assert!(s.create_document("bob", "x.txt", "", &payload).is_err());
        let (url, _) = s.storage_url("bob", &doc.id).unwrap();
        assert!(url.starts_with("http://localhost/storage/"));
    }
}
