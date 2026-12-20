//! Backup and restore (dispatcher 26): a tablet's documents and settings kept on the server as a tar, and put back
//! over what the tablet has. A backup holds the tablet's settings with their secrets (the developer password and the
//! cloud's tokens; from dispatcher 40 the Wi-Fi networks stay on the tablet), so it is kept like the link's key:
//! readable by the server alone.

use super::{restrict, status, steady, tested, valid_device, Conn, LinkError, Links};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

/// The dispatcher that has Backup and restore.
pub const BACKUP_DISPATCHER: u32 = 26;
/// The dispatcher that receives a put back whole and checks it before it unpacks anything: an older one is not sent
/// one.
pub const RESTORE_DISPATCHER: u32 = 31;
/// The dispatcher that swaps a put back in document by document with a journal, keeps what each put back replaced
/// in a folder of its own, and takes those back.
pub const REPLACED_DISPATCHER: u32 = 37;
/// The dispatcher that finishes a put back cut off before any other action, says one is pending, and finishes it on
/// its own (`swap-finish`).
pub const SWAP_FINISH_DISPATCHER: u32 = 42;
/// Taking back the documents a put back replaced: moves on the tablet, with the interface restarted.
const TAKE_BACK: Duration = Duration::from_secs(10 * 60);

/// A folder of replaced documents as the tablet names it: the time of its put back and its run, 20261217T165439Z.123
pub fn replaced_name(name: &str) -> bool {
    let Some((time, run)) = name.split_once('.') else { return false };
    time.len() == 16 && time.as_bytes()[8] == b'T' && time.ends_with('Z') && time[..8].bytes().chain(time[9..15].bytes()).all(|b| b.is_ascii_digit()) && !run.is_empty() && run.bytes().all(|b| b.is_ascii_digit())
}

/// The tablet's list of replaced folders ("r NAME DOCUMENTS KB" lines), newest first.
pub fn replaced_of(said: &str) -> Vec<Value> {
    said.lines()
        .filter_map(|l| {
            let mut w = l.strip_prefix("r ")?.split(' ');
            let (name, documents, kb) = (w.next()?, w.next()?.parse::<u64>().ok()?, w.next()?.parse::<u64>().ok()?);
            replaced_name(name).then(|| json!({"name": name, "documents": documents, "size": kb * 1024}))
        })
        .collect()
}

/// A backup or a restore of a full tablet over Wi-Fi.
const TRANSFER: Duration = Duration::from_secs(60 * 60);

/// The most a backup may bring, from what the tablet said its documents take (`used`) and the room it has left
/// (`free`), in bytes: a quarter more than `used`, plus 64 MiB of tar's own headers and padding, and never more than
/// its storage holds (`used` and `free` together, plus those 64 MiB) nor [`LARGEST_BACKUP`]. A tablet that said
/// neither gets no backup.
pub fn backup_cap(used: u64, free: u64) -> Option<u64> {
    let storage = used.saturating_add(free);
    if storage == 0 {
        return None;
    }
    let holds = storage.saturating_add(64 << 20);
    let said = if used == 0 { holds } else { used.saturating_add(used / 4).saturating_add(64 << 20) };
    Some(said.min(holds).min(LARGEST_BACKUP))
}

/// The most any backup may bring, whatever the tablet says: a reMarkable's largest storage, 64 GB.
pub const LARGEST_BACKUP: u64 = 64 << 30;

/// How often a backup being received looks at the server's free disk space again.
const FLOOR_CHECK: Duration = if cfg!(test) { Duration::from_millis(20) } else { Duration::from_secs(1) };

const DOCS: &str = ".local/share/remarkable/xochitl";
const CONF: &str = ".config/remarkable/xochitl.conf";
/// The name the settings have in a backup from dispatcher 40: a copy without the Wi-Fi networks.
const CONF_SENT: &str = ".homecloud/send/xochitl.conf";

/// A backup or a restore running on a tablet, as its page shows it.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Job {
    pub kind: &'static str,
    #[serde(skip)]
    pub bytes: Arc<AtomicU64>,
    /// the bytes moved so far, when the page reads it
    pub done: u64,
    /// what a restore sends, or what the tablet said a backup holds, in bytes
    pub total: u64,
    pub started: String,
    /// how it ended: empty while it runs
    pub ended: String,
    pub error: String,
    /// the step it is at (from 1), of `steps`, named in a few words; `done` and `total` count the bytes of the
    /// step that moves them
    pub step: u32,
    pub steps: u32,
    pub step_name: &'static str,
    /// it may be cancelled now: a put back no longer once the tablet has all of it
    pub cancellable: bool,
    /// the files and folders of the documents it holds, once its check has read them (0 until then)
    pub files: u64,
    #[serde(skip)]
    pub abort: Option<tokio::task::AbortHandle>,
    /// The key of the account that started it: only that account sees it, its state and its error, and cancels it.
    #[serde(skip)]
    pub account: String,
}

impl Job {
    pub fn new(kind: &'static str) -> Job {
        Job { kind, bytes: Arc::default(), done: 0, total: 0, started: chrono::Utc::now().to_rfc3339(), ended: String::new(), error: String::new(), step: 0, steps: 0, step_name: "", cancellable: false, files: 0, abort: None, account: String::new() }
    }
}

/// The steps of a backup and of a put back, as the page names them.
const BACKUP_STEPS: [&str; 3] = ["Reaching the tablet", "Receiving the documents", "Checking the backup"];
const RESTORE_STEPS: [&str; 4] = ["Checking the backup", "Reaching the tablet", "Sending the backup", "Swapping the documents in"];
/// The step of a put back from which it runs to its end on the tablet.
const RESTORE_ON_TABLET: u32 = 4;

/// A file of the server's own work, removed when it is dropped, whatever way the work ends.
struct Leftover(PathBuf);
impl Drop for Leftover {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// A backup's name, as the server makes them: `<time>Z.tar`.
pub fn backup_name(n: &str) -> bool {
    n.len() == 20 && n.ends_with("Z.tar") && n[..15].bytes().enumerate().all(|(i, b)| if i == 8 { b == b'T' } else { b.is_ascii_digit() })
}

/// The time in an uploaded backup's file name, as the server names its downloads (`tablet-<time>Z.tar`).
pub fn uploaded_name(file: &str) -> Option<String> {
    let base = file.rsplit(['/', '\\']).next()?.trim_start_matches("tablet-");
    let base = base.get(base.len().checked_sub(20)?..)?;
    backup_name(base).then(|| base.to_string())
}

/// Whose a kept backup is, in `<name>.owner` beside it: the account that made or loaded it and the host key of the
/// tablet it came from (empty for a backup kept before records, when its tablet was not linked).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BackupOwner {
    /// The account's own key (`Db::account_key`), which a rename keeps and a deleted account takes with it.
    #[serde(default)]
    pub account_key: String,
    /// The account's name, as records before keys held it; read once to find its key, then dropped.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub account: String,
    #[serde(default)]
    pub host_key: String,
}

/// The largest backup the server takes as an upload: the most a backup the server makes may be.
pub const BACKUP_UPLOAD_MAX: u64 = LARGEST_BACKUP;

fn now_name() -> String {
    chrono::Utc::now().format("%Y%m%dT%H%M%SZ").to_string()
}

/// The path of an entry as it is put back, when it is one a restore may write: under the documents folder, with no
/// `..`; the settings file becomes a copy for Settings named after the backup's time. Others are left out.
fn restored_name(name: &str, time: &str) -> Option<String> {
    let name = name.trim_start_matches("./").trim_end_matches('/');
    if name.split('/').any(|p| p.is_empty() || p == "." || p == "..") {
        return None;
    }
    if name == CONF || name == CONF_SENT {
        return Some(format!(".homecloud/backup/xochitl.conf.{time}.0"));
    }
    (name == DOCS || name.starts_with(&format!("{DOCS}/"))).then(|| name.to_string())
}

fn header_field(h: &[u8], from: usize, to: usize) -> String {
    let f = &h[from..to];
    let end = f.iter().position(|b| *b == 0).unwrap_or(f.len());
    String::from_utf8_lossy(&f[..end]).into_owned()
}

/// A ustar header with a new name (a name of up to 255 bytes is split into prefix and name) and its checksum again.
fn renamed(header: &[u8; 512], name: &str) -> Option<[u8; 512]> {
    let mut h = *header;
    let (prefix, base) = if name.len() <= 100 {
        ("", name)
    } else {
        let at = name.char_indices().filter(|(i, c)| *c == '/' && *i <= 155 && name.len() - i - 1 <= 100).map(|(i, _)| i).next_back()?;
        (&name[..at], &name[at + 1..])
    };
    h[0..100].fill(0);
    h[..base.len()].copy_from_slice(base.as_bytes());
    h[345..500].fill(0);
    h[345..345 + prefix.len()].copy_from_slice(prefix.as_bytes());
    h[257..263].copy_from_slice(b"ustar\0");
    h[263..265].copy_from_slice(b"00");
    h[148..156].fill(b' ');
    let sum: u32 = h.iter().map(|b| *b as u32).sum();
    h[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
    Some(h)
}

#[cfg(test)]
pub fn renamed_for_tests(header: &[u8; 512], name: &str) -> [u8; 512] {
    renamed(header, name).unwrap()
}

/// The longest name a GNU long-name entry may give.
const LONG_NAME: u64 = 4096;

/// A GNU long-name entry (`././@LongLink`, type `L`) that carries `name` for the header after it.
fn long_name_entry(header: &[u8; 512], name: &str) -> Option<Vec<u8>> {
    let mut h = renamed(header, "././@LongLink")?;
    h[156] = b'L';
    h[124..136].copy_from_slice(format!("{:011o}\0", name.len() + 1).as_bytes());
    h[148..156].fill(b' ');
    let sum: u32 = h.iter().map(|b| *b as u32).sum();
    h[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
    let mut out = h.to_vec();
    out.extend_from_slice(name.as_bytes());
    out.push(0);
    out.resize(512 + (name.len() + 1).div_ceil(512) * 512, 0);
    Some(out)
}

/// What a restore sends, made from a kept backup: only its folders and regular files under the documents folder,
/// and its settings as a copy for Settings. A name too long for a ustar header comes as a GNU long-name entry (`L`)
/// before it, as the tablet's tar writes it, and is checked like any other; the name a link points to (`K`) is read
/// and passed over. An entry of another kind (a link) refuses the whole backup, as one the server did not make.
/// Returns the bytes written.
#[cfg(test)]
pub fn restore_stream(backup: &Path, out: &Path, time: &str) -> Result<u64, String> {
    restore_counted(backup, out, time).map(|(written, _)| written)
}

/// `restore_stream`, with the number of entries (files and folders) it sends.
fn restore_counted(backup: &Path, out: &Path, time: &str) -> Result<(u64, u64), String> {
    restore_into(backup, std::fs::File::create(out).map_err(|e| e.to_string())?, time)
}

/// Reads a backup through as `restore_stream` does and keeps nothing of it: the check that it reads back whole,
/// with its documents, without a second copy on the disk. Returns how many entries (files and folders) it holds.
pub fn reads_back(backup: &Path) -> Result<u64, String> {
    restore_into(backup, std::io::sink(), "00000000T000000Z").map(|(_, entries)| entries)
}

/// The bytes written and the entries kept.
fn restore_into(backup: &Path, out: impl Write, time: &str) -> Result<(u64, u64), String> {
    let mut src = std::io::BufReader::new(std::fs::File::open(backup).map_err(|e| e.to_string())?);
    let mut dst = std::io::BufWriter::new(out);
    let mut written = 0u64;
    let mut header = [0u8; 512];
    let mut entries = 0u64;
    // the name a long-name entry gave the next header
    let mut long: Option<String> = None;
    loop {
        src.read_exact(&mut header).map_err(|_| "the backup is cut short".to_string())?;
        if header.iter().all(|b| *b == 0) {
            if long.is_some() {
                return Err("the backup ends with a long name and no entry for it".into());
            }
            break;
        }
        let stored: u32 = u32::from_str_radix(header_field(&header, 148, 156).trim(), 8).map_err(|_| "the backup is not a tar")?;
        let mut check = header;
        check[148..156].fill(b' ');
        if check.iter().map(|b| *b as u32).sum::<u32>() != stored {
            return Err("the backup is damaged".into());
        }
        let size = u64::from_str_radix(header_field(&header, 124, 136).trim(), 8).map_err(|_| "the backup is not a tar")?;
        let padded = size.div_ceil(512) * 512;
        let kind = header[156];
        let prefix = if &header[257..262] == b"ustar" { header_field(&header, 345, 500) } else { String::new() };
        if kind == b'L' || kind == b'K' {
            if size > LONG_NAME || long.is_some() && kind == b'L' {
                return Err("the backup holds a long name the server does not take".into());
            }
            let mut data = vec![0u8; padded as usize];
            src.read_exact(&mut data).map_err(|_| "the backup is cut short".to_string())?;
            data.truncate(size as usize);
            let end = data.iter().position(|b| *b == 0).unwrap_or(data.len());
            if kind == b'L' {
                long = Some(String::from_utf8(data[..end].to_vec()).map_err(|_| "the backup holds a long name that is not text")?);
            }
            continue;
        }
        let name = match long.take() {
            Some(n) => n,
            None if prefix.is_empty() => header_field(&header, 0, 100),
            None => format!("{prefix}/{}", header_field(&header, 0, 100)),
        };
        let keep = match kind {
            b'0' | 0 | b'5' => restored_name(&name, time),
            _ => return Err(format!("the backup holds an entry the server does not make ({})", kind as char)),
        };
        // a name that fits no ustar header goes before it as a long-name entry, its header keeping the name's end
        let fitted = keep.and_then(|n| match renamed(&header, &n) {
            Some(h) => Some((Vec::new(), h)),
            None => {
                let short: String = n.chars().rev().take(99).collect::<Vec<_>>().into_iter().rev().collect();
                Some((long_name_entry(&header, &n)?, renamed(&header, short.trim_start_matches('/'))?))
            }
        });
        match fitted {
            Some((before, h)) => {
                dst.write_all(&before).map_err(|e| e.to_string())?;
                written += before.len() as u64;
                dst.write_all(&h).map_err(|e| e.to_string())?;
                std::io::copy(&mut (&mut src).take(padded), &mut dst).map_err(|e| e.to_string())?;
                written += 512 + padded;
                entries += 1;
            }
            None => {
                src.seek(SeekFrom::Current(padded as i64)).map_err(|e| e.to_string())?;
            }
        }
    }
    if entries == 0 {
        return Err("the backup holds no documents".into());
    }
    dst.write_all(&[0u8; 1024]).map_err(|e| e.to_string())?;
    dst.flush().map_err(|e| e.to_string())?;
    Ok((written + 1024, entries))
}

impl Links {
    fn backups(&self, device: &str) -> PathBuf {
        self.folder(device).join("backups")
    }

    fn owner_file(&self, device: &str, name: &str) -> PathBuf {
        self.backups(device).join(format!("{name}.owner"))
    }

    /// Whose the backup `name` is, as recorded beside it.
    pub fn backup_owner(&self, device: &str, name: &str) -> Option<BackupOwner> {
        serde_json::from_slice(&std::fs::read(self.owner_file(device, name)).ok()?).ok()
    }

    /// Records the backup `name` as the account's whose key is `account`, from the tablet linked now (its pinned host
    /// key), or with the host key it was recorded with before.
    fn record_owner(&self, device: &str, name: &str, account: &str) -> Result<(), LinkError> {
        let pinned = self.info(device).filter(|i| i.linked).map(|i| i.host_key).unwrap_or_default();
        let host_key = self.backup_owner(device, name).map(|r| r.host_key).filter(|k| !k.is_empty()).unwrap_or(pinned);
        let record = BackupOwner { account_key: account.to_string(), account: String::new(), host_key };
        let path = self.owner_file(device, name);
        std::fs::write(&path, serde_json::to_vec(&record).unwrap_or_default()).map_err(|e| LinkError::Failed(format!("cannot keep the backup: {e}")))?;
        restrict(&path, 0o600);
        Ok(())
    }

    /// The backup `name` is the account's whose key is `account`: its record holds the key. A backup with no record,
    /// or a record without a key, is no one's.
    pub fn backup_owned(&self, device: &str, name: &str, account: &str) -> bool {
        !account.is_empty() && self.backup_owner(device, name).is_some_and(|r| r.account_key == account)
    }

    /// The backup `name` came from another tablet than the one linked now under this id: the one before a reset or
    /// a replacement, whose host key was another. Only a linked tablet with a known key on both sides is compared.
    pub fn backup_from_other_tablet(&self, device: &str, name: &str) -> bool {
        let pinned = self.info(device).filter(|i| i.linked).map(|i| i.host_key).unwrap_or_default();
        self.backup_owner(device, name).is_some_and(|r| !pinned.is_empty() && !r.host_key.is_empty() && r.host_key != pinned)
    }

    /// At start, before anything listens: the link's work files a server stopped mid-way left (a transfer's
    /// `.transfer-*` in a tablet's folder, a backup's `.part` and `.check`, a put back's `.restore`), removed; no job
    /// runs yet to own them. Returns how many.
    pub fn sweep_transfers(&self) -> usize {
        let mut swept = 0;
        let devices: Vec<PathBuf> = std::fs::read_dir(&self.dir)
            .map(|d| d.flatten().filter(|e| e.file_name().to_str().is_some_and(valid_device)).map(|e| e.path()).collect())
            .unwrap_or_default();
        for folder in devices {
            let work = |dir: &Path, is_work: &dyn Fn(&str) -> bool| -> Vec<PathBuf> {
                std::fs::read_dir(dir)
                    .map(|d| d.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_file()) && e.file_name().to_str().is_some_and(is_work)).map(|e| e.path()).collect())
                    .unwrap_or_default()
            };
            let mut left = work(&folder, &|n| n.starts_with(".transfer-"));
            left.extend(work(&folder.join("backups"), &|n| [".part", ".check", ".restore"].iter().any(|x| n.ends_with(x))));
            for path in left {
                if std::fs::remove_file(&path).is_ok() {
                    swept += 1;
                }
            }
        }
        if swept > 0 {
            tracing::info!("tablet link: {swept} work files a stopped server left were removed");
        }
        swept
    }

    /// The backups no account owns: kept before records, or recorded by an account's name before keys. Each as its
    /// device, its name and the account name its record held, if any.
    pub fn unowned_backups(&self) -> Vec<(String, String, String)> {
        let mut out = Vec::new();
        let devices: Vec<String> = std::fs::read_dir(&self.dir).map(|d| d.flatten().filter_map(|e| e.file_name().into_string().ok()).collect()).unwrap_or_default();
        for device in devices.into_iter().filter(|d| valid_device(d)) {
            let mut names: Vec<String> = std::fs::read_dir(self.backups(&device))
                .map(|d| d.flatten().filter_map(|e| e.file_name().into_string().ok()).filter(|n| backup_name(n)).collect())
                .unwrap_or_default();
            names.sort();
            for n in names {
                let record = self.backup_owner(&device, &n).unwrap_or_default();
                if record.account_key.is_empty() {
                    out.push((device.clone(), n, record.account));
                }
            }
        }
        out
    }

    /// Gives the backups of `device` that no account owns to the account whose key is `account`, as the server's
    /// administrator assigns them on the host. Returns their names.
    pub fn assign_backups(&self, device: &str, account: &str) -> Result<Vec<String>, LinkError> {
        if account.is_empty() || !valid_device(device) {
            return Err(LinkError::Refused("no such account or device".into()));
        }
        let mut given = Vec::new();
        for (_, name, _) in self.unowned_backups().into_iter().filter(|(d, _, _)| d == device) {
            self.record_owner(device, &name, account)?;
            tracing::info!(target: "audit", "tablet link: backup {name} of device {device} assigned to an account by the administrator");
            given.push(name);
        }
        Ok(given)
    }

    /// At start: the backups no account owns get one where that is certain, and stay unreachable where it is not.
    /// A record that held an account's name gets the key of the account of that name only when that account was made
    /// before the record was written (`key_of(name, written)`, which follows a rename and finds nothing for an account
    /// deleted since or made again after); otherwise it waits, even on a server of one account. A backup kept with no
    /// record goes to the server's one account when it has only one (`sole`). The rest wait for the administrator's
    /// `backups assign`, and the log says which.
    pub fn settle_backups(&self, sole: Option<&str>, key_of: impl Fn(&str, std::time::SystemTime) -> Option<String>) {
        for (device, name, was) in self.unowned_backups() {
            let key = if was.is_empty() {
                sole.map(str::to_string)
            } else {
                std::fs::metadata(self.owner_file(&device, &name)).and_then(|m| m.modified()).ok().and_then(|written| key_of(&was, written))
            };
            let key = key.filter(|k| !k.is_empty());
            match key {
                Some(key) => match self.record_owner(&device, &name, &key) {
                    Ok(()) => tracing::info!(target: "audit", "tablet link: backup {name} of device {device} recorded for its account"),
                    Err(e) => tracing::error!("tablet link: backup {name} of device {device}: {e}"),
                },
                None => tracing::warn!(
                    "tablet link: backup {name} of device {device} has no owner and no page shows it; the administrator gives it to an account with: rmfakecloud-rs backups assign {device} <account>"
                ),
            }
        }
    }

    /// The backups of `account` kept for a tablet, newest first, and what runs on it now.
    pub fn backup_list(&self, device: &str, account: &str) -> Value {
        let mut list: Vec<(String, u64)> = std::fs::read_dir(self.backups(device))
            .map(|d| {
                d.filter_map(Result::ok)
                    .filter_map(|e| Some((e.file_name().into_string().ok().filter(|n| backup_name(n) && self.backup_owned(device, n, account))?, e.metadata().ok()?.len())))
                    .collect()
            })
            .unwrap_or_default();
        list.sort();
        list.reverse();
        let job = self.jobs.lock().unwrap().get(device).filter(|j| !matches!(j.kind, "os-install" | "os-download") && !account.is_empty() && j.account == account).cloned().map(|mut j| {
            j.done = j.bytes.load(Ordering::Relaxed);
            j
        });
        json!({
            "backups": list.into_iter().map(|(name, size)| json!({"otherTablet": self.backup_from_other_tablet(device, &name), "name": name, "size": size})).collect::<Vec<_>>(),
            "job": job,
        })
    }

    /// How `account`'s last backup of the tablet failed, while the server keeps that job: its error, or None when the
    /// last one did not fail (or there is none). Only what the server holds is read.
    pub fn backup_failed(&self, device: &str, account: &str) -> Option<String> {
        let jobs = self.jobs.lock().unwrap();
        let j = jobs.get(device).filter(|j| j.kind == "backup" && j.ended == "failed" && !account.is_empty() && j.account == account)?;
        Some(j.error.clone())
    }

    /// A backup of `account`'s that failed, as a job that ended so leaves it, for tests elsewhere.
    #[cfg(test)]
    pub fn fake_failed_backup(&self, device: &str, account: &str, error: &str) {
        let mut j = Job::new("backup");
        j.ended = "failed".into();
        j.error = error.into();
        j.account = account.into();
        self.jobs.lock().unwrap().insert(device.into(), j);
    }

    /// One of `account`'s backups deleted, with its record.
    pub fn backup_delete(&self, device: &str, name: &str, account: &str) -> Result<(), LinkError> {
        if !backup_name(name) {
            return Err(LinkError::Refused("not a backup".into()));
        }
        if !self.backup_owned(device, name, account) {
            return Err(LinkError::Refused("no such backup".into()));
        }
        std::fs::remove_file(self.backups(device).join(name)).map_err(|_| LinkError::Refused("no such backup".into()))?;
        let _ = std::fs::remove_file(self.owner_file(device, name));
        tracing::info!(target: "audit", "tablet link: backup {name} of device {device} deleted");
        Ok(())
    }

    /// The running backup, or put back still being sent, cancelled: its task is stopped, which lets the tablet go
    /// and removes what it left here; a put back the tablet has whole runs to its end.
    /// Only the account that started it (its key, `account`) cancels it.
    pub fn backup_cancel(&self, device: &str, account: &str) -> Result<(), LinkError> {
        let mut jobs = self.jobs.lock().unwrap();
        let Some(j) = jobs.get_mut(device).filter(|j| !matches!(j.kind, "os-install" | "os-download") && j.ended.is_empty() && !account.is_empty() && j.account == account) else {
            return Err(LinkError::Refused("no backup or put back runs".into()));
        };
        if !j.cancellable {
            return Err(LinkError::Refused("the tablet has the whole backup and is swapping the documents in; it finishes on its own".into()));
        }
        if let Some(a) = j.abort.take() {
            a.abort();
        }
        j.ended = "failed".into();
        j.error = "cancelled".into();
        tracing::info!(target: "audit", "tablet link: {} of device {device} cancelled", j.kind);
        Ok(())
    }

    /// A backup downloaded before, uploaded from `upload` (a file of the server's) and checked by the rules a
    /// backup the server makes is kept by: it reads back whole as a tar the server makes, with its documents.
    /// It is named after the time in its file name, or now, and is `account`'s, from the tablet linked now. Returns its
    /// name.
    pub async fn backup_import(&self, device: &str, file: &str, upload: &Path, account: &str) -> Result<String, LinkError> {
        let _gone = Leftover(upload.to_path_buf());
        if self.info(device).filter(|i| i.linked).is_none() {
            return Err(LinkError::NotLinked);
        }
        let dir = self.backups(device);
        std::fs::create_dir_all(&dir).map_err(|e| LinkError::Failed(format!("cannot keep the backup: {e}")))?;
        restrict(&dir, 0o700);
        let from = upload.to_path_buf();
        tokio::task::spawn_blocking(move || reads_back(&from))
            .await
            .map_err(|e| LinkError::Failed(e.to_string()))?
            .map_err(|e| LinkError::Refused(format!("this is not a backup the server can put back: {e}")))?;
        let name = uploaded_name(file).unwrap_or_else(|| format!("{}.tar", now_name()));
        let kept = dir.join(&name);
        if kept.exists() {
            return Err(LinkError::Refused(format!("a backup from that time is already here ({name})")));
        }
        restrict(upload, 0o600);
        self.record_owner(device, &name, account)?;
        if let Err(e) = std::fs::rename(upload, &kept) {
            let _ = std::fs::remove_file(self.owner_file(device, &name));
            return Err(LinkError::Failed(format!("cannot keep the backup: {e}")));
        }
        tracing::info!(target: "audit", "tablet link: backup {name} of device {device} uploaded");
        Ok(name)
    }

    /// The path of one of `account`'s kept backups, for a download.
    pub fn backup_path(&self, device: &str, name: &str, account: &str) -> Option<PathBuf> {
        let path = self.backups(device).join(name);
        (backup_name(name) && path.is_file() && self.backup_owned(device, name, account)).then_some(path)
    }

    /// A connection to a linked tablet whose dispatcher has Backup and restore.
    async fn backup_conn(&self, device: &str) -> Result<Conn, LinkError> {
        let info = self.info(device).filter(|i| i.linked).ok_or(LinkError::NotLinked)?;
        let key = self.key(device)?;
        let mut conn = Self::reach(&info).await?;
        conn.key(&key).await?;
        // a backup only reads, on any software; a restore checks the software before it writes
        let (_, dispatcher, _) = status(&mut conn).await?;
        if dispatcher < BACKUP_DISPATCHER {
            conn.close().await;
            return Err(LinkError::Outdated);
        }
        Ok(conn)
    }

    /// Starts a backup or a restore on its own, holding the tablet until it ends; its state is in `backup_list`.
    /// A second one, or any action while it runs, is refused as busy. A backup is `account`'s; a restore puts back
    /// one of `account`'s.
    pub fn backup_start(self: &Arc<Self>, device: &str, restore: Option<String>, account: &str) -> Result<(), LinkError> {
        self.backup_start_confirmed(device, restore, account, false)
    }

    /// `backup_start`; a backup from another tablet than the one linked now (`backup_from_other_tablet`) is put back
    /// only with `other_tablet`, the owner's second confirmation that names it.
    pub fn backup_start_confirmed(self: &Arc<Self>, device: &str, restore: Option<String>, account: &str, other_tablet: bool) -> Result<(), LinkError> {
        if let Some(name) = &restore {
            if self.backup_path(device, name, account).is_none() {
                return Err(LinkError::Refused("no such backup".into()));
            }
            if !other_tablet && self.backup_from_other_tablet(device, name) {
                return Err(LinkError::Refused("this backup was made before this tablet was reset or replaced: confirm that to put it back".into()));
            }
        }
        if self.info(device).filter(|i| i.linked).is_none() {
            return Err(LinkError::NotLinked);
        }
        // held from here until the task ends, whatever way: a press made meanwhile is refused at once
        self.take(device, if restore.is_some() { "a put back" } else { "a backup" })?;
        struct Owned(Arc<Links>, String);
        impl Drop for Owned {
            fn drop(&mut self) {
                self.0.give_back(&self.1);
            }
        }
        let held = Owned(self.clone(), device.to_string());
        // what a job cut off before left here (a server stopped mid-way): no job runs now to own it
        if let Ok(d) = std::fs::read_dir(self.backups(device)) {
            for e in d.filter_map(Result::ok) {
                let n = e.file_name().to_string_lossy().into_owned();
                if [".part", ".check", ".restore"].iter().any(|x| n.ends_with(x)) {
                    let _ = std::fs::remove_file(e.path());
                }
            }
        }
        let kind = if restore.is_some() { "restore" } else { "backup" };
        let mut job = Job::new(kind);
        job.account = account.to_string();
        job.steps = (if restore.is_some() { RESTORE_STEPS.len() } else { BACKUP_STEPS.len() }) as u32;
        job.cancellable = true;
        let bytes = job.bytes.clone();
        // the job is in the list before its task can set a step
        let mut jobs = self.jobs.lock().unwrap();
        jobs.insert(device.to_string(), job);
        let (links, device, account) = (self.clone(), device.to_string(), account.to_string());
        let key = device.clone();
        let task = tokio::spawn(async move {
            let _held = held;
            // a last limit over every step's own
            let ended = tokio::time::timeout(TRANSFER + TAKE_BACK, async {
                match &restore {
                    Some(name) => links.restore(&device, name, &account, &bytes).await,
                    None => links.backup(&device, &account, &bytes).await,
                }
            })
            .await
            .unwrap_or_else(|_| Err(LinkError::Failed("it did not end in time".into())));
            drop(_held);
            tracing::info!(target: "audit", "tablet link: {kind} of device {device}: {}", if ended.is_ok() { "ok" } else { "failed" });
            links.note_job(&device, kind, &ended);
            if let Some(j) = links.jobs.lock().unwrap().get_mut(&device) {
                j.done = bytes.load(Ordering::Relaxed);
                (j.cancellable, j.abort) = (false, None);
                match ended {
                    Ok(said) => j.ended = said,
                    Err(e) => {
                        j.ended = "failed".into();
                        j.error = e.to_string();
                    }
                }
            }
        });
        if let Some(j) = jobs.get_mut(&key) {
            j.abort = Some(task.abort_handle());
        }
        Ok(())
    }

    fn set_total(&self, device: &str, total: u64) {
        if let Some(j) = self.jobs.lock().unwrap().get_mut(device) {
            j.total = total;
        }
    }

    /// The files and folders the job's backup holds, once its check read them.
    fn set_files(&self, device: &str, files: u64) {
        if let Some(j) = self.jobs.lock().unwrap().get_mut(device) {
            j.files = files;
        }
    }

    /// Free bytes on the server's data disk.
    pub(crate) fn server_free(&self) -> u64 {
        #[cfg(test)]
        {
            let mut fake = self.fake_free.lock().unwrap();
            if fake.len() > 1 {
                return fake.remove(0);
            }
            if let Some(v) = fake.first() {
                return *v;
            }
        }
        crate::storage::free_bytes(&self.dir)
    }

    /// Ends once the server's disk is down to `floor` free, with the reason; until then it looks again and again.
    async fn down_to(&self, floor: u64) -> LinkError {
        loop {
            if self.server_free() < floor {
                tracing::warn!("tablet link: a backup was stopped: {}", crate::storage::NoRoom::DiskFull(floor));
                return LinkError::Failed(crate::storage::NoRoom::DiskFull(floor).to_string());
            }
            tokio::time::sleep(FLOOR_CHECK).await;
        }
    }

    /// The job's step, from 1, named from its kind's list; from `RESTORE_ON_TABLET` a put back is not cancelled.
    fn set_step(&self, device: &str, step: u32) {
        if let Some(j) = self.jobs.lock().unwrap().get_mut(device) {
            let names: &[&'static str] = if j.kind == "restore" { &RESTORE_STEPS } else { &BACKUP_STEPS };
            j.step = step;
            j.step_name = names.get(step as usize - 1).copied().unwrap_or("");
            if j.kind == "restore" && step >= RESTORE_ON_TABLET {
                j.cancellable = false;
            }
        }
    }

    /// What the tablet sends may be at most a quarter more than it said its documents take, and 64 MiB of tar's own
    /// headers and padding ([`backup_cap`]); a stream past that is stopped, and nothing of it is kept.
    async fn backup(&self, device: &str, account: &str, bytes: &AtomicU64) -> Result<String, LinkError> {
        let dir = self.backups(device);
        std::fs::create_dir_all(&dir).map_err(|e| LinkError::Failed(format!("cannot keep the backup: {e}")))?;
        restrict(&dir, 0o700);
        let name = format!("{}.tar", now_name());
        let part = dir.join(format!("{name}.part"));
        let _part = Leftover(part.clone());
        self.set_step(device, 1);
        let mut conn = self.backup_conn(device).await?;
        let result = async {
            let size = conn.run("backup-size", b"").await?;
            let said = |key: &str| -> u64 { size.stdout.split_whitespace().find_map(|kv| kv.strip_prefix(key)).and_then(|v| v.parse::<u64>().ok()).unwrap_or(0).saturating_mul(1024) };
            let (used, free) = (said("used="), said("free="));
            let cap = backup_cap(used, free).ok_or_else(|| LinkError::Failed("the tablet did not say how much its documents take".into()))?;
            // room for it, before it comes: what the tablet said (or its cap), with the floor left free
            let floor = crate::storage::disk_floor();
            let needs = if used == 0 { cap } else { used.min(cap) };
            if self.server_free() < needs.saturating_add(floor) {
                return Err(LinkError::Failed(format!("the server's disk has no room for a backup of about {} MB and {} MB left free", needs >> 20, floor >> 20)));
            }
            self.set_total(device, used);
            self.set_step(device, 2);
            let mut file = tokio::fs::File::create(&part).await.map_err(|e| LinkError::Failed(format!("cannot keep the backup: {e}")))?;
            restrict(&part, 0o600);
            // and while it comes: stopped once the disk is down to the floor
            let out = tokio::select! {
                out = conn.run_into("backup", b"", &mut file, bytes, cap, TRANSFER) => out?,
                full = self.down_to(floor) => return Err(full),
            };
            drop(file);
            if out.code != Some(0) {
                return Err(LinkError::Failed(format!("the tablet did not send its documents: {}", one_line(&out.stderr))));
            }
            // a backup is kept only when it reads back whole, with its documents
            self.set_step(device, 3);
            let from = part.clone();
            let read = tokio::task::spawn_blocking(move || reads_back(&from)).await.map_err(|e| LinkError::Failed(e.to_string()))?;
            let files = read.map_err(|e| LinkError::Failed(format!("the tablet's backup is not whole: {e}")))?;
            self.set_files(device, files);
            self.record_owner(device, &name, account)?;
            if let Err(e) = std::fs::rename(&part, dir.join(&name)) {
                let _ = std::fs::remove_file(self.owner_file(device, &name));
                return Err(LinkError::Failed(format!("cannot keep the backup: {e}")));
            }
            Ok(name.clone())
        }
        .await;
        conn.close().await;
        result
    }

    /// The folders of documents put backs replaced, kept on the tablet until they are 30 days old.
    pub async fn replaced_list(&self, device: &str) -> Result<Value, LinkError> {
        let _held = self.hold_as(device, "a read of the replaced folders")?;
        let mut conn = self.backup_conn(device).await?;
        let out = async {
            if status(&mut conn).await?.1 < REPLACED_DISPATCHER {
                return Err(LinkError::Outdated);
            }
            conn.run("replaced-list", b"").await
        }
        .await;
        conn.close().await;
        let out = out?;
        if out.code != Some(0) {
            return Err(LinkError::Failed(format!("the tablet did not list them: {}", out.stderr.trim().trim_start_matches("homecloud-link: "))));
        }
        Ok(json!({"replaced": replaced_of(&out.stdout), "pending": out.stdout.lines().any(|l| l == "swap pending")}))
    }

    /// A put back that was cut off (a battery gone flat, a dropped link), finished: the rest of its documents
    /// swapped in, with the interface stopped for it.
    pub async fn swap_finish(&self, device: &str) -> Result<(), LinkError> {
        let _held = self.hold_after_reads(device, "finishing a put back").await?;
        let mut conn = self.backup_conn(device).await?;
        let out = async {
            if status(&mut conn).await?.1 < SWAP_FINISH_DISPATCHER {
                return Err(LinkError::Outdated);
            }
            conn.run_for("swap-finish", b"", TAKE_BACK).await
        }
        .await;
        conn.close().await;
        let out = out?;
        tracing::info!(target: "audit", "tablet link: swap-finish of device {device}: {}", if out.code == Some(0) { "ok" } else { "failed" });
        if out.code == Some(0) && out.stdout.trim() == "homecloud-link swap-finish done" {
            Ok(())
        } else {
            Err(LinkError::Failed(format!("the tablet did not finish the put back: {}", out.stderr.trim().trim_start_matches("homecloud-link: "))))
        }
    }

    /// The documents a put back replaced, taken back the same way: swapped in, and the ones there now kept in a
    /// folder of their own.
    pub async fn replaced_restore(&self, device: &str, name: &str) -> Result<Value, LinkError> {
        if !replaced_name(name) {
            return Err(LinkError::Refused("not a folder of replaced documents".into()));
        }
        let _held = self.hold_after_reads(device, "taking documents back").await?;
        let mut conn = self.backup_conn(device).await?;
        let out = async {
            let info = self.info(device).ok_or(LinkError::NotLinked)?;
            if status(&mut conn).await?.1 < REPLACED_DISPATCHER {
                return Err(LinkError::Outdated);
            }
            if !tested(&info.version) {
                return Err(LinkError::Untested(info.version));
            }
            steady(&mut conn).await?;
            conn.run_for(&format!("replaced-restore {name}"), b"", TAKE_BACK).await
        }
        .await;
        conn.close().await;
        let out = out?;
        tracing::info!(target: "audit", "tablet link: replaced-restore {name} of device {device}: {}", if out.code == Some(0) { "ok" } else { "failed" });
        if out.code == Some(3) {
            return Err(LinkError::Failing);
        }
        let said = out.stdout.trim().strip_prefix("homecloud-link replaced-restore ").filter(|_| out.code == Some(0));
        let Some(said) = said else {
            let e = out.stderr.trim().trim_start_matches("homecloud-link: ").to_string();
            return Err(if out.code == Some(2) { LinkError::Refused(e) } else { LinkError::Failed(format!("the tablet did not take them back: {e}")) });
        };
        let read: std::collections::BTreeMap<&str, &str> = said.split_whitespace().filter_map(|kv| kv.split_once('=')).collect();
        Ok(json!({
            "complete": read.get("code") == Some(&"0"),
            "mods": read.get("mods"),
            "replaced": read.get("replaced").filter(|r| !r.is_empty()),
        }))
    }

    async fn restore(&self, device: &str, name: &str, account: &str, bytes: &AtomicU64) -> Result<String, LinkError> {
        let backup = self.backup_path(device, name, account).ok_or_else(|| LinkError::Refused("no such backup".into()))?;
        let stream = self.backups(device).join(format!("{name}.restore"));
        let _stream = Leftover(stream.clone());
        let time = name.trim_end_matches(".tar").to_string();
        let result = async {
            self.set_step(device, 1);
            // the stream sent is at most the backup's size: room for it, with the floor left free
            let floor = crate::storage::disk_floor();
            let needs = std::fs::metadata(&backup).map(|m| m.len()).unwrap_or(0);
            if self.server_free() < needs.saturating_add(floor) {
                return Err(LinkError::Failed(format!("the server's disk has no room to send a backup of {} MB with {} MB left free", needs >> 20, floor >> 20)));
            }
            let (from, to) = (backup.clone(), stream.clone());
            let (size, files) = tokio::task::spawn_blocking(move || restore_counted(&from, &to, &time))
                .await
                .map_err(|e| LinkError::Failed(e.to_string()))?
                .map_err(|e| LinkError::Failed(format!("this backup cannot be put back: {e}")))?;
            self.set_total(device, size);
            self.set_files(device, files);
            let (_, sum) = super::file_sum(&stream).await.map_err(|e| LinkError::Failed(e.to_string()))?;
            self.set_step(device, 2);
            let mut conn = self.backup_conn(device).await?;
            let out = async {
                let info = self.info(device).ok_or(LinkError::NotLinked)?;
                if status(&mut conn).await?.1 < RESTORE_DISPATCHER {
                    return Err(LinkError::Outdated);
                }
                if !tested(&info.version) {
                    return Err(LinkError::Untested(info.version));
                }
                steady(&mut conn).await?;
                let file = tokio::fs::File::open(&stream).await.map_err(|e| LinkError::Failed(e.to_string()))?;
                self.set_step(device, 3);
                conn.run_sending(&format!("restore {size} {sum}"), file, bytes, || self.set_step(device, RESTORE_ON_TABLET), TAKE_BACK, TRANSFER).await
            }
            .await;
            conn.close().await;
            let out = out?;
            if out.code == Some(3) {
                return Err(LinkError::Failing);
            }
            let said = out.stdout.trim().strip_prefix("homecloud-link restore ").filter(|_| out.code == Some(0)).map(str::to_string);
            let said = said.ok_or_else(|| LinkError::Failed(format!("the tablet did not put the backup back: {}", one_line(&out.stderr))))?;
            let read: std::collections::BTreeMap<&str, &str> = said.split_whitespace().filter_map(|kv| kv.split_once('=')).collect();
            if read.get("code") != Some(&"0") {
                return Err(LinkError::Failed("some documents could not be swapped in and stay as they were; the interface runs again".into()));
            }
            Ok(if matches!(read.get("mods"), Some(&"yes") | Some(&"none")) { "restored".to_string() } else { "restored, mods not loaded".to_string() })
        }
        .await;
        result
    }
}

/// What the dispatcher said on its standard error, as one line for the page.
fn one_line(said: &str) -> String {
    let line = said.lines().map(|l| l.trim().trim_start_matches("homecloud-link: ")).rfind(|l| !l.is_empty()).unwrap_or("it gave no reason");
    line.chars().filter(|c| !c.is_control()).take(300).collect()
}
