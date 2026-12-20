//! The NAS source: a folder on an SMB share that the reMarkable lists under Import files, read only. The server
//! itself speaks SMB 2 and 3 (the `smb` crate, in Rust), so nothing is mounted on the host. SMB1 is never spoken:
//! a NAS that offers only SMB1 is named as such and refused. The password stays in the profile like the other
//! integrations' passwords, and is never logged or sent to the browser.
//!
//! Every network step has a time limit, so a NAS that is off or unreachable answers a request with a plain reason
//! within seconds instead of holding it. The reMarkable reaches files only by a path below the chosen folder, and
//! only PDF and EPUB files, the kinds Import files takes.

#[cfg(test)]
mod fake;
#[cfg(test)]
mod tests;

use crate::api::{parse_json, Web, S};
use crate::integrations::DirEntry;
use crate::user::IntegrationConfig;
use axum::body::Bytes;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use smb2::{ClientConfig, SmbClient, Tree};
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;
use crate::sync::Mutex;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// The integration kind in the profile.
pub const PROVIDER: &str = "smb";
const DEFAULT_PORT: u16 = 445;
/// The largest file the reMarkable may import from the NAS.
/// The whole file is held in memory on its way to the tablet, so this stays well below what a Raspberry Pi has.
const MAX_FILE: u64 = 256 * 1024 * 1024;

/// The time limits: for one answer of the NAS, and for whole steps.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// an answer to one message, and the TCP connection
    pub message: Duration,
    /// connecting and signing in
    pub connect: Duration,
    /// listing one folder
    pub list: Duration,
    /// reading one file
    pub download: Duration,
    /// the largest file read
    pub max_file: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Limits { message: Duration::from_secs(8), connect: Duration::from_secs(15), list: Duration::from_secs(30), download: Duration::from_secs(600), max_file: MAX_FILE }
    }
}

/// Why the NAS could not be used, in the owner's words.
#[derive(Debug, Clone, PartialEq)]
pub enum Failure {
    NoAddress,
    NoShare,
    UnknownName(String),
    /// the NAS is in this server's own network and the account is not an administrator
    Internal(String),
    NoAnswer(String),
    Refused(String),
    NotSmb(String),
    Smb1Only,
    Login,
    /// the form leaves the password empty but names another NAS, share or user than the saved one
    PasswordNeeded,
    GuestRefused,
    AccountLocked,
    PasswordExpired,
    ShareMissing(String),
    Denied,
    FolderMissing(String),
    BadPath,
    NotImportable,
    TooBig,
    Other(String),
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Failure::NoAddress => write!(f, "Enter the NAS's address."),
            Failure::NoShare => write!(f, "Enter the share's name."),
            Failure::UnknownName(h) => write!(f, "The name {h} is not known on this network. Enter the NAS's IP address instead."),
            Failure::Internal(h) => write!(f, "{h} is in this server's own network: only an administrator's NAS may be there."),
            Failure::NoAnswer(at) => write!(f, "The NAS does not answer at {at}. Check that it is on and that file sharing (SMB) is switched on."),
            Failure::Smb1Only => write!(f, "The NAS offers only SMB1, which is not safe and is not used. Switch on SMB2 or SMB3 on the NAS."),
            Failure::Refused(at) => write!(f, "The NAS at {at} refuses the connection. Switch on file sharing (SMB) on the NAS, or add its port to the address."),
            Failure::NotSmb(at) => write!(f, "Something answers at {at}, but not as an SMB 2 or 3 file server. Check the address and the port."),
            Failure::Login => write!(f, "The NAS did not accept the user name or password."),
            Failure::PasswordNeeded => write!(f, "Enter the password again: the saved one is used only with the NAS address, share and user it was saved for."),
            Failure::GuestRefused => write!(f, "The NAS does not let guests in. Enter a user of the NAS and its password."),
            Failure::AccountLocked => write!(f, "The NAS account is locked or switched off. Unlock it on the NAS."),
            Failure::PasswordExpired => write!(f, "The NAS account's password has expired. Change it on the NAS."),
            Failure::ShareMissing(s) => write!(f, "The NAS has no share named {s}."),
            Failure::Denied => write!(f, "This user may not open that share or folder."),
            Failure::FolderMissing(p) => write!(f, "The folder {p} is not on the share."),
            Failure::BadPath => write!(f, "That path is outside the chosen folder."),
            Failure::NotImportable => write!(f, "Only PDF and EPUB files can be imported."),
            Failure::TooBig => write!(f, "The file is larger than 256 MB, the most the server brings over from a NAS."),
            Failure::Other(m) => write!(f, "The NAS answered with an error: {m}"),
        }
    }
}

impl std::error::Error for Failure {}

/// The NAS settings of one integration.
#[derive(Clone)]
pub struct Source {
    host: String,
    port: u16,
    share: String,
    folder: Vec<String>,
    user: String,
    password: String,
    limits: Limits,
    /// whether the NAS may be in this server's own network (an administrator's integration)
    reach: crate::integrations::net::Reach,
    conn: Arc<tokio::sync::Mutex<Option<(SmbClient, Tree)>>>,
}

impl std::fmt::Debug for Source {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // the password is left out
        f.debug_struct("Source").field("host", &self.host).field("port", &self.port).field("share", &self.share).field("folder", &self.folder).finish()
    }
}

/// The parts of a path the owner or the reMarkable gave, below a root: `..` never climbs above it, and a part that
/// SMB would read as something else (a stream after `:`, a wildcard, a control character) is refused.
pub fn path_parts(p: &str) -> Result<Vec<String>, Failure> {
    let mut parts: Vec<String> = Vec::new();
    for c in p.split(['/', '\\']) {
        match c.trim() {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            c => {
                if c.chars().any(|ch| ch.is_control() || matches!(ch, ':' | '*' | '?' | '"' | '<' | '>' | '|')) {
                    return Err(Failure::BadPath);
                }
                parts.push(c.to_string());
            }
        }
    }
    Ok(parts)
}

/// The host and port of what the owner typed as the NAS's address: `nas.example.com`, `192.0.2.10:4450`,
/// `smb://nas/share` or `\\nas\share` (the share part is ignored here).
pub fn host_port(address: &str) -> Result<(String, u16), Failure> {
    let a = address.trim();
    let a = a.strip_prefix("smb://").or_else(|| a.strip_prefix("cifs://")).unwrap_or(a);
    let a = a.trim_start_matches(['\\', '/']);
    let a = a.split(['\\', '/']).next().unwrap_or("").trim();
    let a = a.rsplit('@').next().unwrap_or("");
    if a.is_empty() {
        return Err(Failure::NoAddress);
    }
    // [v6]:port, v6, host:port, host
    if let Some(rest) = a.strip_prefix('[') {
        let (h, tail) = rest.split_once(']').ok_or(Failure::NoAddress)?;
        let port = tail.strip_prefix(':').map(|p| p.parse().map_err(|_| Failure::NoAddress)).transpose()?.unwrap_or(DEFAULT_PORT);
        return Ok((h.to_string(), port));
    }
    if a.matches(':').count() > 1 {
        return Ok((a.to_string(), DEFAULT_PORT));
    }
    match a.split_once(':') {
        Some((h, p)) => Ok((h.to_string(), p.parse().map_err(|_| Failure::NoAddress)?)),
        None => Ok((a.to_string(), DEFAULT_PORT)),
    }
}

/// Whether a file name is one the reMarkable imports.
pub fn importable(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".pdf") || lower.ends_with(".epub")
}

/// The failure an error of the SMB client stands for.
fn failure(e: &smb2::Error, at: &str, what: &str) -> Failure {
    use smb2::ErrorKind as K;
    match e.status().map(|s| s.0) {
        // STATUS_ACCOUNT_LOCKED_OUT, STATUS_ACCOUNT_DISABLED, STATUS_ACCOUNT_EXPIRED
        Some(0xC000_0234 | 0xC000_0072 | 0xC000_0193) => return Failure::AccountLocked,
        // STATUS_PASSWORD_EXPIRED, STATUS_PASSWORD_MUST_CHANGE
        Some(0xC000_0071 | 0xC000_0224) => return Failure::PasswordExpired,
        _ => {}
    }
    match e.kind() {
        // a wrong password on a NAS that maps unknown logins to guest comes back as a guest session
        K::GuestSessionRefused => Failure::Login,
        K::AuthRequired => Failure::Login,
        K::AccessDenied => Failure::Denied,
        K::NotFound | K::NotADirectory | K::IsADirectory => Failure::FolderMissing(what.to_string()),
        K::TimedOut | K::ConnectionLost | K::Io | K::Cancelled | K::SessionExpired => Failure::NoAnswer(at.to_string()),
        K::HostLookupFailed => Failure::UnknownName(at.to_string()),
        K::TooLarge => Failure::TooBig,
        _ => match e {
            smb2::Error::Auth { .. } => Failure::Login,
            _ => Failure::Other(e.to_string()),
        },
    }
}

/// Asks a server that does not answer SMB 2 whether it speaks SMB1: one SMB1 NEGOTIATE that offers SMB 2 too. An
/// SMB 2 server answers in SMB 2; one that answers in SMB1 offers nothing else. Nothing more is sent. The answer is
/// the first bytes that came back, if any did.
async fn probe_smb1(addr: SocketAddr, limit: Duration) -> Option<[u8; 8]> {
    let probe = async {
        let mut s = tokio::net::TcpStream::connect(addr).await.ok()?;
        let mut m = vec![0xff, b'S', b'M', b'B', 0x72, 0, 0, 0, 0, 0x18, 0x01, 0x28];
        m.resize(32, 0);
        m[26] = 0xfe; // pid
        let mut dialects = Vec::new();
        for d in ["NT LM 0.12", "SMB 2.002", "SMB 2.???"] {
            dialects.push(0x02);
            dialects.extend_from_slice(d.as_bytes());
            dialects.push(0);
        }
        m.push(0); // word count
        m.extend_from_slice(&(dialects.len() as u16).to_le_bytes());
        m.extend_from_slice(&dialects);
        let n = m.len() as u32;
        let mut frame = vec![0, (n >> 16) as u8, (n >> 8) as u8, n as u8];
        frame.extend_from_slice(&m);
        s.write_all(&frame).await.ok()?;
        let mut head = [0u8; 8];
        s.read_exact(&mut head).await.ok()?;
        Some(head)
    };
    tokio::time::timeout(limit, probe).await.ok().flatten()
}

impl Source {
    pub fn from_config(cfg: &IntegrationConfig) -> Result<Source, Failure> {
        Source::new(&cfg.address, &cfg.share, &cfg.path, &cfg.username, &cfg.password)
    }

    pub fn new(address: &str, share: &str, folder: &str, user: &str, password: &str) -> Result<Source, Failure> {
        let (host, port) = host_port(address)?;
        let share = share.trim().trim_matches(['\\', '/']).to_string();
        if share.is_empty() {
            return Err(Failure::NoShare);
        }
        if path_parts(&share)?.len() != 1 {
            return Err(Failure::NoShare);
        }
        Ok(Source { host, port, share, folder: path_parts(folder)?, user: user.trim().to_string(), password: password.to_string(), limits: Limits::default(), reach: crate::integrations::net::Reach::PUBLIC, conn: Default::default() })
    }

    /// Lets the source reach a NAS in this server's own network (an administrator's integration).
    pub fn with_reach(mut self, reach: crate::integrations::net::Reach) -> Self {
        self.reach = reach;
        self
    }

    #[cfg(test)]
    pub fn with_limits(mut self, limits: Limits) -> Self {
        self.limits = limits;
        self
    }

    fn at(&self) -> String {
        if self.port == DEFAULT_PORT {
            self.host.clone()
        } else {
            format!("{}:{}", self.host, self.port)
        }
    }

    /// The share's path of `rooted`, a path below the chosen folder.
    fn smb_path(&self, rooted: &str) -> Result<String, Failure> {
        let mut parts = self.folder.clone();
        parts.extend(path_parts(rooted)?);
        Ok(parts.join("/"))
    }

    async fn resolve(&self) -> Result<SocketAddr, Failure> {
        let found = tokio::time::timeout(self.limits.message, crate::integrations::net::resolve(&self.host, self.port, self.reach)).await;
        let addrs: Vec<SocketAddr> = match found {
            Ok(Ok(a)) => a,
            Ok(Err(e)) if e.downcast_ref::<crate::integrations::net::Internal>().is_some() => return Err(Failure::Internal(self.host.clone())),
            Ok(Err(_)) | Err(_) => return Err(Failure::UnknownName(self.host.clone())),
        };
        addrs.iter().find(|a| a.is_ipv4()).or(addrs.first()).copied().ok_or_else(|| Failure::UnknownName(self.host.clone()))
    }

    async fn open(&self) -> Result<(SmbClient, Tree), Failure> {
        let addr = self.resolve().await?;
        // the TCP connection alone first, so a NAS that refuses is told from one that does not answer
        match tokio::time::timeout(self.limits.connect, tokio::net::TcpStream::connect(addr)).await {
            Ok(Ok(_)) => {}
            Ok(Err(e)) if e.kind() == std::io::ErrorKind::ConnectionRefused => return Err(Failure::Refused(self.at())),
            _ => return Err(Failure::NoAnswer(self.at())),
        }
        let (domain, user) = match self.user.split_once('\\') {
            Some((d, u)) => (d.to_string(), u.to_string()),
            None => (String::new(), self.user.clone()),
        };
        let config = ClientConfig {
            addr: addr.to_string(),
            timeout: self.limits.message,
            username: user,
            password: self.password.clone(),
            domain,
            auto_reconnect: false,
            compression: false,
            dfs_enabled: false,
            response_timeout: Some(self.limits.message),
            ..Default::default()
        };
        // the client speaks SMB 2 and 3 only: it never offers SMB1
        let mut client = match tokio::time::timeout(self.limits.connect, SmbClient::connect(config)).await {
            Ok(Ok(c)) => c,
            Ok(Err(e)) => {
                let f = failure(&e, &self.at(), "");
                if matches!(f, Failure::Login | Failure::Denied | Failure::UnknownName(_) | Failure::AccountLocked | Failure::PasswordExpired) {
                    return Err(if f == Failure::Login && self.user.is_empty() { Failure::GuestRefused } else { f });
                }
                return Err(self.not_smb2(addr).await);
            }
            Err(_) => return Err(self.not_smb2(addr).await),
        };
        match tokio::time::timeout(self.limits.connect, client.connect_share(&self.share)).await {
            Ok(Ok(tree)) => Ok((client, tree)),
            Ok(Err(e)) => Err(match e.kind() {
                smb2::ErrorKind::NotFound => Failure::ShareMissing(self.share.clone()),
                _ => match failure(&e, &self.at(), "") {
                    // STATUS_BAD_NETWORK_NAME
                    Failure::Other(_) if e.status().map(|s| s.0) == Some(0xC000_00CC) => Failure::ShareMissing(self.share.clone()),
                    f => f,
                },
            }),
            Err(_) => Err(Failure::NoAnswer(self.at())),
        }
    }

    /// Why a server that took the TCP connection did not go on in SMB 2: it offers only SMB1, it answered in
    /// something else, or it went quiet.
    async fn not_smb2(&self, addr: SocketAddr) -> Failure {
        match probe_smb1(addr, self.limits.message).await {
            Some(h) if &h[4..8] == b"\xffSMB" => Failure::Smb1Only,
            Some(h) if &h[4..8] == b"\xfeSMB" => Failure::NoAnswer(self.at()),
            Some(_) => Failure::NotSmb(self.at()),
            None => Failure::NoAnswer(self.at()),
        }
    }

    /// The connection, made at the first use and kept for the life of this value (one request of the reMarkable).
    async fn session(&self) -> Result<tokio::sync::MappedMutexGuard<'_, (SmbClient, Tree)>, Failure> {
        let mut g = self.conn.lock().await;
        if g.is_none() {
            *g = Some(self.open().await?);
        }
        Ok(tokio::sync::MutexGuard::map(g, |c| c.as_mut().expect("just connected")))
    }

    /// What is in the folder `rooted` below the chosen folder: its folders, and its PDF and EPUB files.
    pub async fn read_dir(&self, rooted: &str) -> Result<Vec<DirEntry>, Failure> {
        let path = self.smb_path(rooted)?;
        let shown = format!("/{path}");
        let list = async {
            let mut s = self.session().await?;
            let (client, tree) = &mut *s;
            let entries = client.list_directory(tree, &path).await.map_err(|e| failure(&e, &self.at(), &shown))?;
            let mut out = Vec::new();
            for e in entries {
                let a = e.attributes.0;
                let hidden = a & (smb2::FileAttributes::HIDDEN | smb2::FileAttributes::SYSTEM) != 0;
                if e.name == "." || e.name == ".." || e.name.starts_with('.') || hidden || path_parts(&e.name).map(|p| p.len() != 1).unwrap_or(true) {
                    continue;
                }
                if !e.is_directory && !importable(&e.name) {
                    continue;
                }
                let modified: DateTime<Utc> = e.modified.to_system_time().map(DateTime::<Utc>::from).unwrap_or_default();
                out.push(DirEntry { name: e.name, is_dir: e.is_directory, size: if e.is_directory { 0 } else { e.size as i64 }, modified, key: None });
            }
            out.sort_by_key(|e| (!e.is_dir, e.name.to_lowercase()));
            Ok(out)
        };
        match tokio::time::timeout(self.limits.list, list).await {
            Ok(r) => r,
            Err(_) => Err(Failure::NoAnswer(self.at())),
        }
    }

    /// The PDF or EPUB file `rooted`, a path below the chosen folder.
    pub async fn download(&self, rooted: &str) -> Result<Vec<u8>, Failure> {
        if path_parts(rooted)?.is_empty() {
            return Err(Failure::BadPath);
        }
        let path = self.smb_path(rooted)?;
        if !importable(&path) {
            return Err(Failure::NotImportable);
        }
        let shown = format!("/{path}");
        let read = async {
            let mut s = self.session().await?;
            let (client, tree) = &mut *s;
            let mut d = client.download(tree, &path).await.map_err(|e| failure(&e, &self.at(), &shown))?;
            if d.size() > self.limits.max_file {
                return Err(Failure::TooBig);
            }
            let mut data = Vec::with_capacity(d.size() as usize);
            while let Some(chunk) = d.next_chunk().await {
                data.extend_from_slice(&chunk.map_err(|e| failure(&e, &self.at(), &shown))?);
                if data.len() as u64 > self.limits.max_file {
                    return Err(Failure::TooBig);
                }
            }
            Ok(data)
        };
        match tokio::time::timeout(self.limits.download, read).await {
            Ok(r) => r,
            Err(_) => Err(Failure::NoAnswer(self.at())),
        }
    }

    /// Signs in and lists the chosen folder: what "Test connection" shows.
    pub async fn check(&self) -> Checked {
        let r = self.read_dir("/").await;
        self.close().await;
        match r {
            Ok(list) => {
                let files = list.iter().filter(|e| !e.is_dir).count();
                let folders = list.len() - files;
                Checked::ok(format!("Connected. {} and {} to import here.", count(folders, "folder"), count(files, "file")))
            }
            Err(f) => Checked::failed(&f),
        }
    }

    /// Ends the connection, if one was made.
    pub async fn close(&self) {
        if let Some((mut c, tree)) = self.conn.lock().await.take() {
            let _ = tokio::time::timeout(self.limits.message, c.disconnect_share(&tree)).await;
        }
    }
}

fn count(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

/// The last thing known about a NAS integration: whether it worked, in words, and when.
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Checked {
    pub ok: bool,
    pub message: String,
    pub at: DateTime<Utc>,
}

impl Checked {
    fn ok(message: String) -> Checked {
        Checked { ok: true, message, at: Utc::now() }
    }
    fn failed(f: &Failure) -> Checked {
        Checked { ok: false, message: f.to_string(), at: Utc::now() }
    }
}

fn checks() -> &'static Mutex<HashMap<String, Checked>> {
    static C: std::sync::OnceLock<Mutex<HashMap<String, Checked>>> = std::sync::OnceLock::new();
    C.get_or_init(Default::default)
}

/// The last check or use of the integration `id`, while the server runs.
pub fn last_check(id: &str) -> Option<Checked> {
    checks().lock().get(id).cloned()
}

/// Notes how a use of the integration `id` by the reMarkable went.
pub fn note<T>(id: &str, r: &Result<T, Failure>) {
    let c = match r {
        Ok(_) => Checked::ok("Working.".into()),
        Err(f) => Checked::failed(f),
    };
    checks().lock().insert(id.to_string(), c);
}

/// Checks the settings of an integration before they are saved: the parts the owner must fill in.
pub fn validate(cfg: &IntegrationConfig) -> Result<(), String> {
    host_port(&cfg.address).map_err(|f| f.to_string())?;
    Source::from_config(cfg).map(|_| ()).map_err(|f| f.to_string())
}

// ---------------------------------------------------------------- the web ui

#[derive(Deserialize)]
struct TestForm {
    /// an integration already saved: its password is used when none is typed
    #[serde(default)]
    id: String,
    #[serde(default)]
    address: String,
    #[serde(default)]
    share: String,
    #[serde(default)]
    path: String,
    #[serde(default)]
    username: String,
    #[serde(default)]
    password: String,
}

/// The saved password of `saved`, for a test with the form's address, share and user: only when they are the saved
/// ones, so the password is never sent to another NAS.
pub fn saved_password(address: &str, share: &str, user: &str, saved: &IntegrationConfig) -> Result<String, Failure> {
    let same_host = matches!((host_port(address), host_port(&saved.address)), (Ok(a), Ok(b)) if a.0.eq_ignore_ascii_case(&b.0) && a.1 == b.1);
    let clean = |s: &str| s.trim().trim_matches(['\\', '/']).to_lowercase();
    if same_host && clean(share) == clean(&saved.share) && user.trim() == saved.username.trim() {
        Ok(saved.password.clone())
    } else {
        Err(Failure::PasswordNeeded)
    }
}

/// POST /ui/api/smb/test: connects to the NAS with the settings in the form and lists the chosen folder.
async fn test_connection(State(app): State<S>, web: Web, body: Bytes) -> Response {
    let f: TestForm = match parse_json(&body) {
        Ok(f) => f,
        Err(r) => return r,
    };
    let mut password = Ok(f.password.clone());
    let id = crate::util::sanitize(&f.id);
    if f.password.is_empty() && !id.is_empty() {
        if let Ok(u) = app.st.get_user(&web.uid) {
            if let Some(i) = u.integrations.iter().find(|i| i.id == id && i.provider == PROVIDER) {
                password = saved_password(&f.address, &f.share, &f.username, i);
            }
        }
    }
    let checked = match password.and_then(|pw| Source::new(&f.address, &f.share, &f.path, &f.username, &pw)) {
        Ok(s) => s.with_reach(crate::integrations::net::Reach { internal: web.admin }).check().await,
        Err(e) => Checked::failed(&e),
    };
    if !id.is_empty() {
        checks().lock().insert(id, checked.clone());
    }
    tracing::info!("[ui] {} tested a NAS connection: {}", web.uid, if checked.ok { "it works" } else { checked.message.as_str() });
    Json(json!(checked)).into_response()
}

/// Checks the saved NAS integration `id` of `user` with its saved settings, as the tablet would reach it, and notes the
/// result for the row's dot. None when the user has no such integration.
pub async fn check_saved(user: &crate::user::User, id: &str) -> Option<Checked> {
    let cfg = user.integrations.iter().find(|i| i.id == id && i.provider == PROVIDER)?;
    let checked = match Source::from_config(cfg) {
        Ok(s) => s.with_reach(crate::integrations::net::Reach::of(user)).check().await,
        Err(e) => Checked::failed(&e),
    };
    checks().lock().insert(cfg.id.clone(), checked.clone());
    Some(checked)
}

#[derive(Deserialize)]
struct CheckForm {
    #[serde(default)]
    id: String,
}

/// POST /ui/api/smb/check: checks a saved NAS, when the page opens and after a save, so its dot says how it is doing
/// without a press on Test connection.
async fn check_connection(State(app): State<S>, web: Web, body: Bytes) -> Response {
    let f: CheckForm = match parse_json(&body) {
        Ok(f) => f,
        Err(r) => return r,
    };
    let Ok(user) = app.st.get_user(&web.uid) else { return axum::http::StatusCode::NOT_FOUND.into_response() };
    match check_saved(&user, &crate::util::sanitize(&f.id)).await {
        Some(checked) => {
            tracing::info!("[ui] {} checked a saved NAS: {}", web.uid, if checked.ok { "it works" } else { checked.message.as_str() });
            Json(json!(checked)).into_response()
        }
        None => axum::http::StatusCode::NOT_FOUND.into_response(),
    }
}

pub fn routes() -> Router<S> {
    Router::new().route("/ui/api/smb/test", post(test_connection)).route("/ui/api/smb/check", post(check_connection))
}
