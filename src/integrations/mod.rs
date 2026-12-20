//! Third party integrations a user configures in the profile: storage (webdav, ftp, local directory,
//! dropbox), messaging (webhook) and calendar (ics).

pub mod cloud;
pub mod heartbeat;
pub mod ics;
pub mod net;

use crate::user::{IntegrationConfig, User};
use anyhow::{anyhow, bail, Result};
use base64::Engine;
use chrono::{DateTime, Utc};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const WEBHOOK: &str = "webhook";
pub const SLACK: &str = "slack";
pub const FTP: &str = "ftp";
pub const WEBDAV: &str = "webdav";
pub const DROPBOX: &str = "dropbox";
pub const GOOGLE: &str = "google";
pub const ONEDRIVE: &str = "onedrive";
pub const LOCALFS: &str = "localfs";
pub const ICS: &str = "ics";
pub const SMB: &str = crate::smb::PROVIDER;
/// Kinds no longer offered, taken off every account at start by [`drop_retired`]: the Obsidian vault inbox, whose job
/// Send to vault does.
pub const RETIRED: &[&str] = &["vaultinbox"];
/// The user's Obsidian vault as storage: "Import files" lists and opens its files through the Obsidian engine,
/// and what the reMarkable saves to it goes into `Inbox/reMarkable/`.
pub const OBSIDIAN_FILES: &str = "obsidianfiles";
pub(crate) const ROOT_FOLDER: &str = "root";

#[derive(Clone, Debug, Serialize)]
pub struct Integration {
    pub added: DateTime<Utc>,
    pub id: String,
    pub issues: String,
    pub name: String,
    pub provider: String,
    #[serde(rename = "providerType")]
    pub provider_type: String,
    #[serde(rename = "userID")]
    pub user_id: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct IntegrationFile {
    #[serde(rename = "dateChanged")]
    pub date_changed: DateTime<Utc>,
    #[serde(rename = "fileExtension")]
    pub file_extension: String,
    #[serde(rename = "fileID")]
    pub file_id: String,
    #[serde(rename = "fileType")]
    pub file_type: String,
    pub id: String,
    pub name: String,
    #[serde(rename = "providedFileType")]
    pub provided_file_type: String,
    #[serde(rename = "supportedFileTypes")]
    pub supported_file_types: Vec<String>,
    pub size: i64,
    #[serde(rename = "sourceFileType")]
    pub source_file_type: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct IntegrationFolder {
    #[serde(rename = "folderID")]
    pub folder_id: String,
    pub id: String,
    pub name: String,
    pub path: String,
    pub files: Vec<IntegrationFile>,
    #[serde(rename = "subFolders")]
    pub sub_folders: Vec<IntegrationFolder>,
}

impl IntegrationFolder {
    pub fn new(id: &str, name: &str) -> Self {
        IntegrationFolder { folder_id: id.into(), id: id.into(), name: name.into(), path: String::new(), files: vec![], sub_folders: vec![] }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct IntegrationMetadata {
    pub id: String,
    pub name: String,
    /// base64 of a png (always empty for now)
    pub thumbnail: String,
    #[serde(rename = "sourceFileType")]
    pub source_file_type: String,
    #[serde(rename = "providedFileType")]
    pub provided_file_type: String,
    #[serde(rename = "fileType")]
    pub file_type: String,
}

/// The tablet only knows the official providers, so ours are reported under their names.
fn tablet_provider_name(n: &str) -> &str {
    match n {
        WEBHOOK | SLACK => "Slack",
        FTP | DROPBOX => "Dropbox",
        GOOGLE | LOCALFS | WEBDAV | OBSIDIAN_FILES | SMB => "GoogleDrive",
        ONEDRIVE => "OneDrive",
        ICS => "IcsCalendar",
        other => other,
    }
}

pub fn provider_type(n: &str) -> &str {
    match n {
        WEBHOOK | SLACK => "Messaging",
        FTP | DROPBOX | LOCALFS | WEBDAV | GOOGLE | ONEDRIVE | OBSIDIAN_FILES | SMB => "Storage",
        ICS => "Calendar",
        other => other,
    }
}

pub fn list(user: &User) -> Vec<Integration> {
    user.integrations
        .iter()
        .map(|i| Integration {
            added: zero_time(),
            id: i.id.clone(),
            issues: String::new(),
            name: i.name.clone(),
            provider: tablet_provider_name(&i.provider).into(),
            provider_type: provider_type(&i.provider).into(),
            user_id: user.id.clone(),
        })
        .collect()
}

/// Takes the [`RETIRED`] kinds off every account. The reMarkable drops one at its next fetch of the list; until then,
/// what it sends there is answered 404.
pub fn drop_retired(st: &crate::storage::Storage) {
    let Ok(users) = st.get_users() else { return };
    for u in users {
        if !u.integrations.iter().any(|i| RETIRED.contains(&i.provider.as_str())) {
            continue;
        }
        let dropped = st.modify_user_or(&u.id, |u| {
            let before = u.integrations.len();
            u.integrations.retain(|i| !RETIRED.contains(&i.provider.as_str()));
            match before - u.integrations.len() {
                0 => Err(()),
                gone => Ok(gone),
            }
        });
        match dropped {
            Ok(Ok(gone)) => tracing::info!("took {gone} retired integration(s) (the Obsidian vault inbox) off the account {}", u.id),
            Ok(Err(())) => {}
            Err(e) => tracing::error!("cannot take the retired integrations off the account {}: {e}", u.id),
        }
    }
}

/// Whether the reMarkable lists the account's Obsidian vault under Import files.
pub fn vault_files(u: &User) -> bool {
    u.integrations.iter().any(|i| i.provider == OBSIDIAN_FILES)
}

/// The vault's integration id: the same every time for one account. The reMarkable fetches the list only when it
/// starts or wakes, so a vault listed again under a new id would be missing there until it wakes again.
fn vault_files_id(uid: &str) -> String {
    use sha2::{Digest, Sha256};
    let h = Sha256::digest(format!("obsidian vault files of {uid}").as_bytes());
    let mut b = [0u8; 16];
    b.copy_from_slice(&h[..16]);
    uuid::Builder::from_random_bytes(b).into_uuid().to_string()
}

/// Lists the Obsidian vault under Import files, as one integration named Obsidian, or takes it away. Whether
/// anything changed.
pub fn set_vault_files(u: &mut User, on: bool) -> bool {
    if on == vault_files(u) {
        return false;
    }
    if on {
        u.integrations.push(IntegrationConfig { id: vault_files_id(&u.id), provider: OBSIDIAN_FILES.into(), name: "Obsidian".into(), ..Default::default() });
    } else {
        u.integrations.retain(|i| i.provider != OBSIDIAN_FILES);
    }
    true
}

fn zero_time() -> DateTime<Utc> {
    DateTime::parse_from_rfc3339("0001-01-01T00:00:00Z").unwrap().to_utc()
}

pub fn find<'a>(user: &'a User, id: &str) -> Result<&'a IntegrationConfig> {
    user.integrations.iter().find(|i| i.id == id).ok_or_else(|| anyhow!("integration not found or no implementation {id}"))
}

pub fn encode_name(n: &str) -> String {
    base64::engine::general_purpose::URL_SAFE.encode(n)
}

pub fn decode_name(n: &str) -> Result<String> {
    Ok(String::from_utf8(base64::engine::general_purpose::URL_SAFE.decode(n)?)?)
}

fn content_type_from_ext(ext: &str) -> &'static str {
    match ext {
        ".pdf" => "application/pdf",
        ".epub" => "application/epub+zip",
        _ => "",
    }
}

fn ext(name: &str) -> &str {
    crate::storage::ext_of(name)
}

fn base(p: &str) -> String {
    crate::util::base_name(p)
}

/// Lexically cleans a path below a virtual root: `..` never climbs above it. Returns it with a leading `/`.
pub fn clean_rooted(p: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for c in p.split(['/', '\\']) {
        match c {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            c => parts.push(c),
        }
    }
    format!("/{}", parts.join("/"))
}

fn join(folder: &str, name: &str) -> String {
    clean_rooted(&format!("{folder}/{name}"))
}

fn file_metadata(file_id: &str) -> Result<IntegrationMetadata> {
    let decoded = decode_name(file_id)?;
    let e = ext(&decoded);
    let ct = content_type_from_ext(e);
    Ok(IntegrationMetadata {
        id: file_id.into(),
        name: base(&decoded),
        thumbnail: String::new(),
        source_file_type: ct.into(),
        provided_file_type: ct.into(),
        file_type: e.trim_start_matches('.').into(),
    })
}

/// A directory entry as the providers report it.
#[derive(Debug)]
pub struct DirEntry {
    pub name: String,
    pub is_dir: bool,
    pub size: i64,
    pub modified: DateTime<Utc>,
    /// for providers that address files by id (Google Drive): the entry's path is `/<key>/<name>`
    pub key: Option<String>,
}

fn add_entries(folder: &mut IntegrationFolder, current: &str, entries: Vec<DirEntry>) -> Vec<(usize, String)> {
    let mut subdirs = Vec::new();
    for d in entries {
        let entry_path = match &d.key {
            Some(k) => clean_rooted(&format!("/{k}/{}", d.name)),
            None => join(current, &d.name),
        };
        let encoded = encode_name(&entry_path);
        if d.is_dir {
            subdirs.push((folder.sub_folders.len(), entry_path));
            folder.sub_folders.push(IntegrationFolder::new(&encoded, &d.name));
        } else {
            let e = ext(&d.name);
            let ct = content_type_from_ext(e);
            if ct.is_empty() {
                continue;
            }
            let extension = e.trim_start_matches('.').to_string();
            folder.files.push(IntegrationFile {
                provided_file_type: ct.into(),
                supported_file_types: vec![ct.into()],
                date_changed: d.modified,
                file_extension: extension.clone(),
                file_type: extension,
                id: encoded.clone(),
                file_id: encoded,
                name: d.name.strip_suffix(e).unwrap_or(&d.name).to_string(),
                size: d.size,
                source_file_type: ct.into(),
            });
        }
    }
    subdirs
}

pub enum Download {
    File(PathBuf, u64),
    Bytes(Vec<u8>),
    Response(reqwest::Response, Option<u64>),
}

pub enum StorageProvider {
    LocalFs { root: PathBuf },
    WebDav(WebDav),
    Ftp(IntegrationConfig, net::Reach),
    Cloud(cloud::CloudDrive),
    Vault { obsidian: std::sync::Arc<crate::obsidian::Manager>, uid: String },
    /// a folder on a NAS, read only; `id` is the integration's, for its status mark
    Smb { source: crate::smb::Source, id: String },
}

pub fn storage_provider(user: &User, id: &str, obsidian: &std::sync::Arc<crate::obsidian::Manager>) -> Result<StorageProvider> {
    let cfg = find(user, id)?;
    let reach = net::Reach::of(user);
    Ok(match cfg.provider.as_str() {
        OBSIDIAN_FILES => StorageProvider::Vault { obsidian: obsidian.clone(), uid: user.id.clone() },
        LOCALFS => StorageProvider::LocalFs { root: PathBuf::from(&cfg.path) },
        WEBDAV => StorageProvider::WebDav(WebDav::new(cfg, reach)?),
        FTP => StorageProvider::Ftp(cfg.clone(), reach),
        SMB => StorageProvider::Smb { source: crate::smb::Source::from_config(cfg)?.with_reach(reach), id: cfg.id.clone() },
        DROPBOX | GOOGLE | ONEDRIVE => StorageProvider::Cloud(cloud::CloudDrive {
            kind: cloud::Kind::of(&cfg.provider).expect("a cloud provider"),
            uid: user.id.clone(),
            integration_id: cfg.id.clone(),
            refresh: cfg.refreshtoken.clone(),
            fixed_access: cfg.accesstoken.clone(),
        }),
        _ => bail!("provider {id:?} is not a storage provider"),
    })
}

fn folder_and_name(folder_id: &str, root_name: &str) -> Result<(String, IntegrationFolder)> {
    let mut response = IntegrationFolder::new(folder_id, "");
    let folder = if folder_id == ROOT_FOLDER {
        response.name = root_name.into();
        "/".to_string()
    } else {
        let decoded = clean_rooted(&decode_name(folder_id)?);
        response.name = base(&decoded);
        decoded
    };
    Ok((folder, response))
}

fn upload_target(folder_id: &str, name: &str, file_type: &str) -> Result<String> {
    let folder = if folder_id == ROOT_FOLDER { "/".to_string() } else { decode_name(folder_id)? };
    // the name comes from the tablet user, keep it a single path element
    let file = format!("{}.{}", name.replace(['/', '\\'], "_"), file_type.replace(['/', '\\'], "_"));
    Ok(join(&folder, &file))
}

impl StorageProvider {
    pub fn metadata(&self, file_id: &str) -> Result<IntegrationMetadata> {
        file_metadata(file_id)
    }

    async fn read_dir(&self, path: &str) -> Result<Vec<DirEntry>> {
        match self {
            StorageProvider::LocalFs { root } => local_read_dir(&local_path(root, path)),
            StorageProvider::WebDav(w) => w.read_dir(path).await,
            StorageProvider::Ftp(cfg, reach) => {
                let to = ftp::check(cfg, *reach).await?;
                let (cfg, path) = (cfg.clone(), path.to_string());
                tokio::task::spawn_blocking(move || ftp::read_dir(&cfg, &to, &path)).await?
            }
            StorageProvider::Cloud(c) => c.read_dir(path).await,
            StorageProvider::Smb { source, id } => {
                let r = source.read_dir(path).await;
                crate::smb::note(id, &r);
                Ok(r?)
            }
            StorageProvider::Vault { obsidian, uid } => Ok(obsidian
                .vault_listing(uid, clean_rooted(path).trim_start_matches('/'))
                .await?
                .into_iter()
                .map(|(name, is_dir, size, mtime)| DirEntry { name, is_dir, size, modified: DateTime::from_timestamp_millis(mtime).unwrap_or(zero_time()), key: None })
                .collect()),
        }
    }

    pub async fn list(&self, folder_id: &str, depth: i64) -> Result<IntegrationFolder> {
        let root_name = match self {
            StorageProvider::LocalFs { .. } => "LocalFS root",
            StorageProvider::WebDav(_) => "WebDav root",
            StorageProvider::Ftp(..) => "FTP root",
            StorageProvider::Vault { .. } => "Obsidian",
            StorageProvider::Smb { .. } => "NAS",
            StorageProvider::Cloud(c) => match c.kind {
                cloud::Kind::Dropbox => "Dropbox",
                cloud::Kind::Google => "Google Drive",
                cloud::Kind::OneDrive => "OneDrive",
            },
        };
        let (start, mut response) = folder_and_name(folder_id, root_name)?;
        // breadth first, `depth` levels deep
        let mut level: Vec<(Vec<usize>, String)> = vec![(vec![], start)];
        for _ in 0..depth.clamp(0, 8) {
            let mut next = Vec::new();
            for (at, path) in level {
                let entries = self.read_dir(&path).await?;
                let mut folder = &mut response;
                for i in &at {
                    folder = &mut folder.sub_folders[*i];
                }
                for (i, sub) in add_entries(folder, &path, entries) {
                    let mut at = at.clone();
                    at.push(i);
                    next.push((at, sub));
                }
            }
            level = next;
        }
        Ok(response)
    }

    pub async fn download(&self, file_id: &str) -> Result<Download> {
        let path = clean_rooted(&decode_name(file_id)?);
        match self {
            StorageProvider::LocalFs { root } => {
                let p = local_path(root, &path);
                let size = std::fs::metadata(&p)?.len();
                Ok(Download::File(p, size))
            }
            StorageProvider::WebDav(w) => w.download(&path).await,
            StorageProvider::Ftp(cfg, reach) => {
                let to = ftp::check(cfg, *reach).await?;
                let cfg = cfg.clone();
                Ok(Download::Bytes(tokio::task::spawn_blocking(move || ftp::download(&cfg, &to, &path)).await??))
            }
            StorageProvider::Cloud(c) => c.download(&path).await,
            StorageProvider::Vault { obsidian, uid } => Ok(Download::Bytes(obsidian.vault_read(uid, path.trim_start_matches('/')).await?)),
            StorageProvider::Smb { source, id } => {
                let r = source.download(&path).await;
                crate::smb::note(id, &r);
                Ok(Download::Bytes(r?))
            }
        }
    }

    pub async fn upload(&self, folder_id: &str, name: &str, file_type: &str, data: Vec<u8>) -> Result<String> {
        if let StorageProvider::Smb { .. } = self {
            bail!("the NAS is a source for Import files and is not written to");
        }
        if let StorageProvider::Cloud(c) = self {
            // the provider may pick another name (or, Google, another path) when one is taken
            let folder = if folder_id == ROOT_FOLDER { "/".to_string() } else { clean_rooted(&decode_name(folder_id)?) };
            let file = format!("{}.{}", name.replace(['/', '\\'], "_"), file_type.replace(['/', '\\'], "_"));
            return Ok(encode_name(&c.upload(&folder, &file, data).await?));
        }
        if let StorageProvider::Vault { obsidian, uid } = self {
            // whatever folder the reMarkable chose: the inbox, under a name of its own, never over a file
            let file = format!("{}.{}", name.replace(['/', '\\'], "_"), file_type.replace(['/', '\\'], "_"));
            let written = obsidian.save_to_inbox(uid, &[(file, data)], "a document the reMarkable saved to the vault").await?;
            return Ok(encode_name(&format!("/{}", written.first().cloned().unwrap_or_default())));
        }
        let target = upload_target(folder_id, name, file_type)?;
        match self {
            StorageProvider::LocalFs { root } => crate::storage::write_atomic(&local_path(root, &target), &data)?,
            StorageProvider::WebDav(w) => w.upload(&target, data).await?,
            StorageProvider::Ftp(cfg, reach) => {
                let to = ftp::check(cfg, *reach).await?;
                let (cfg, t) = (cfg.clone(), target.clone());
                tokio::task::spawn_blocking(move || ftp::upload(&cfg, &to, &t, data)).await??
            }
            StorageProvider::Cloud(_) | StorageProvider::Vault { .. } | StorageProvider::Smb { .. } => unreachable!("handled above"),
        }
        Ok(encode_name(&target))
    }
}

fn local_path(root: &Path, rooted: &str) -> PathBuf {
    root.join(clean_rooted(rooted).trim_start_matches('/'))
}

fn local_read_dir(p: &Path) -> Result<Vec<DirEntry>> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(p)? {
        let e = e?;
        // follow symlinks like the Go server did, but skip what can not be read
        let Ok(m) = std::fs::metadata(e.path()) else { continue };
        out.push(DirEntry {
            name: e.file_name().to_string_lossy().into_owned(),
            is_dir: m.is_dir(),
            size: m.len() as i64,
            modified: m.modified().map(DateTime::<Utc>::from).unwrap_or(zero_time()),
            key: None,
        });
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

// ---- webdav

pub struct WebDav {
    base: String,
    username: String,
    password: String,
    client: reqwest::Client,
}

fn http_client(insecure: bool) -> Result<reqwest::Client> {
    Ok(reqwest::Client::builder().danger_accept_invalid_certs(insecure).connect_timeout(Duration::from_secs(15)).build()?)
}

impl WebDav {
    pub(crate) fn new(cfg: &IntegrationConfig, reach: net::Reach) -> Result<Self> {
        net::check_url(&cfg.address, reach)?;
        Ok(WebDav {
            base: cfg.address.trim_end_matches('/').to_string(),
            username: cfg.username.clone(),
            password: cfg.password.clone(),
            client: net::client(cfg.insecure, reach, Duration::from_secs(600))?,
        })
    }

    fn url(&self, path: &str) -> String {
        let encoded: Vec<String> = path.split('/').filter(|s| !s.is_empty()).map(|s| urlencoding::encode(s).into_owned()).collect();
        format!("{}/{}", self.base, encoded.join("/"))
    }

    fn req(&self, method: &str, path: &str) -> reqwest::RequestBuilder {
        let r = self.client.request(reqwest::Method::from_bytes(method.as_bytes()).unwrap(), self.url(path));
        if self.username.is_empty() {
            r
        } else {
            r.basic_auth(&self.username, Some(&self.password))
        }
    }

    async fn read_dir(&self, path: &str) -> Result<Vec<DirEntry>> {
        let mut url_path = path.to_string();
        if !url_path.ends_with('/') {
            url_path.push('/');
        }
        const BODY: &str = r#"<?xml version="1.0" encoding="utf-8"?><d:propfind xmlns:d="DAV:"><d:prop><d:displayname/><d:resourcetype/><d:getcontentlength/><d:getlastmodified/></d:prop></d:propfind>"#;
        // Depth is always 1; some servers reject anything else (upstream #496)
        let resp = self.req("PROPFIND", &url_path).header("Depth", "1").header("Content-Type", "application/xml; charset=utf-8").body(BODY).send().await?;
        if !resp.status().is_success() {
            bail!("webdav PROPFIND {}: {}", path, resp.status());
        }
        let text = net::text_capped(resp, net::SMALL_REPLY).await?;
        let self_path = url_path_of(&self.url(&url_path));
        Ok(parse_multistatus(&text)?.into_iter().filter(|(href, _)| trim_slash(href) != trim_slash(&self_path)).map(|(_, e)| e).collect())
    }

    async fn download(&self, path: &str) -> Result<Download> {
        let resp = self.req("GET", path).send().await?;
        if !resp.status().is_success() {
            bail!("webdav GET {}: {}", path, resp.status());
        }
        let len = resp.content_length();
        Ok(Download::Response(resp, len))
    }

    async fn upload(&self, path: &str, data: Vec<u8>) -> Result<()> {
        // a plain PUT with a Content-Length; chunked uploads and lock probing break some servers (upstream #461)
        let resp = self.req("PUT", path).header("Content-Type", "application/octet-stream").body(data).send().await?;
        if !resp.status().is_success() {
            bail!("webdav PUT {}: {}", path, resp.status());
        }
        Ok(())
    }
}

fn trim_slash(s: &str) -> &str {
    s.trim_end_matches('/')
}

/// The decoded path part of a url or href.
fn url_path_of(u: &str) -> String {
    let p = match u.find("://") {
        Some(i) => u[i + 3..].find('/').map(|j| &u[i + 3 + j..]).unwrap_or("/"),
        None => u,
    };
    urlencoding::decode(p).map(|c| c.into_owned()).unwrap_or_else(|_| p.to_string())
}

/// The text an XML event adds to its element: text, CDATA, or an entity or character reference, resolved.
pub(crate) fn xml_text(e: &quick_xml::events::Event) -> Option<String> {
    use quick_xml::events::Event;
    match e {
        Event::Text(t) => Some(t.xml10_content().into_owned()),
        Event::CData(c) => Some(c.to_string()),
        Event::GeneralRef(r) => match r.resolve_char_ref() {
            Ok(Some(c)) => Some(c.to_string()),
            _ => quick_xml::escape::resolve_predefined_entity(r).map(str::to_string),
        },
        _ => None,
    }
}

/// Parses a PROPFIND multistatus into (href path, entry).
pub fn parse_multistatus(xml: &str) -> Result<Vec<(String, DirEntry)>> {
    use quick_xml::events::Event;
    let mut reader = quick_xml::Reader::from_str(xml);
    let mut out = Vec::new();
    let (mut tag, mut text) = (String::new(), String::new());
    let (mut href, mut is_dir, mut size, mut modified) = (String::new(), false, 0i64, zero_time());
    loop {
        let event = reader.read_event()?;
        if let Some(t) = xml_text(&event) {
            text.push_str(&t);
            continue;
        }
        match event {
            Event::Start(e) | Event::Empty(e) => {
                tag = e.local_name().as_ref().to_lowercase();
                text.clear();
                match tag.as_str() {
                    "response" => (href, is_dir, size, modified) = (String::new(), false, 0, zero_time()),
                    "collection" => is_dir = true,
                    _ => {}
                }
            }
            Event::End(e) => {
                let t = text.trim();
                match tag.as_str() {
                    "href" if href.is_empty() => href = url_path_of(t),
                    "getcontentlength" => size = t.parse().unwrap_or(0),
                    "getlastmodified" => modified = DateTime::parse_from_rfc2822(t).map(|d| d.to_utc()).unwrap_or(modified),
                    _ => {}
                }
                text.clear();
                if e.local_name().as_ref().eq_ignore_ascii_case("response") && !href.is_empty() {
                    out.push((href.clone(), DirEntry { name: base(trim_slash(&href)), is_dir, size, modified, key: None }));
                }
                tag.clear();
            }
            Event::Eof => break,
            _ => {}
        }
    }
    Ok(out)
}

// ---- ftp

mod ftp {
    use super::*;
    use std::sync::Arc;
    use suppaftp::rustls::{ClientConfig, RootCertStore};
    use suppaftp::{FtpStream, RustlsConnector, RustlsFtpStream};
    use std::io::Read;

    enum Mode {
        Plain,
        Explicit,
        Implicit,
    }

    /// The server's addresses, each checked: one in this server's own network is refused for an account that may
    /// not reach it. The session connects to these, never to the name again, so a name that answers differently
    /// the second time can not lead it elsewhere.
    pub async fn check(cfg: &IntegrationConfig, reach: super::net::Reach) -> Result<Vec<std::net::SocketAddr>> {
        let (_, addr, host) = target(cfg);
        let port = addr.rsplit_once(':').and_then(|(_, p)| p.parse().ok()).unwrap_or(21);
        super::net::resolve(&host, port, reach).await
    }

    fn target(cfg: &IntegrationConfig) -> (Mode, String, String) {
        let (mode, rest) = if let Some(r) = cfg.address.strip_prefix("ftps://") {
            (Mode::Implicit, r)
        } else if let Some(r) = cfg.address.strip_prefix("ftpes://") {
            (Mode::Explicit, r)
        } else {
            (Mode::Plain, cfg.address.strip_prefix("ftp://").unwrap_or(&cfg.address))
        };
        let rest = rest.trim_end_matches('/');
        let host = rest.rsplit_once(':').map(|x| x.0).unwrap_or(rest).to_string();
        let addr = if rest.contains(':') { rest.to_string() } else { format!("{rest}:{}", if matches!(mode, Mode::Implicit) { 990 } else { 21 }) };
        (mode, addr, host)
    }

    /// Accepts any certificate: for a server with a self-signed one, when the integration says so.
    #[derive(Debug)]
    struct AnyCertificate(Arc<suppaftp::rustls::crypto::CryptoProvider>);

    impl suppaftp::rustls::client::danger::ServerCertVerifier for AnyCertificate {
        fn verify_server_cert(
            &self,
            _end_entity: &suppaftp::rustls::pki_types::CertificateDer<'_>,
            _intermediates: &[suppaftp::rustls::pki_types::CertificateDer<'_>],
            _server_name: &suppaftp::rustls::pki_types::ServerName<'_>,
            _ocsp_response: &[u8],
            _now: suppaftp::rustls::pki_types::UnixTime,
        ) -> Result<suppaftp::rustls::client::danger::ServerCertVerified, suppaftp::rustls::Error> {
            Ok(suppaftp::rustls::client::danger::ServerCertVerified::assertion())
        }
        fn verify_tls12_signature(
            &self,
            message: &[u8],
            cert: &suppaftp::rustls::pki_types::CertificateDer<'_>,
            dss: &suppaftp::rustls::DigitallySignedStruct,
        ) -> Result<suppaftp::rustls::client::danger::HandshakeSignatureValid, suppaftp::rustls::Error> {
            suppaftp::rustls::crypto::verify_tls12_signature(message, cert, dss, &self.0.signature_verification_algorithms)
        }
        fn verify_tls13_signature(
            &self,
            message: &[u8],
            cert: &suppaftp::rustls::pki_types::CertificateDer<'_>,
            dss: &suppaftp::rustls::DigitallySignedStruct,
        ) -> Result<suppaftp::rustls::client::danger::HandshakeSignatureValid, suppaftp::rustls::Error> {
            suppaftp::rustls::crypto::verify_tls13_signature(message, cert, dss, &self.0.signature_verification_algorithms)
        }
        fn supported_verify_schemes(&self) -> Vec<suppaftp::rustls::SignatureScheme> {
            self.0.signature_verification_algorithms.supported_schemes()
        }
    }

    #[allow(deprecated)]
    fn tls(insecure: bool) -> RustlsConnector {
        let config = if insecure {
            let provider = Arc::new(suppaftp::rustls::crypto::ring::default_provider());
            ClientConfig::builder().dangerous().with_custom_certificate_verifier(Arc::new(AnyCertificate(provider))).with_no_client_auth()
        } else {
            let roots = RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
            ClientConfig::builder().with_root_certificates(roots).with_no_client_auth()
        };
        RustlsConnector::from(Arc::new(config))
    }

    /// Runs `$body` with a logged in session bound to `$ftp`, whatever the transport is, connected to the checked
    /// addresses `$to` (the name is used only to check the server's certificate).
    macro_rules! session {
        ($cfg:expr, $to:expr, $ftp:ident, $body:block) => {{
            let (mode, _, host) = target($cfg);
            let (user, pass) = if $cfg.username.is_empty() { ("anonymous", "anonymous") } else { (plain(&$cfg.username, "user name")?, plain(&$cfg.password, "password")?) };
            let addr: &[std::net::SocketAddr] = $to;
            if addr.is_empty() {
                bail!("the FTP server's address was not checked");
            }
            let active = $cfg.active_transfers;
            match mode {
                Mode::Plain => {
                    let mut $ftp = FtpStream::connect(addr)?;
                    $ftp.get_ref().set_read_timeout(Some(TIMEOUT))?;
                    $ftp.get_ref().set_write_timeout(Some(TIMEOUT))?;
                    // passive transfers go to the address the session is connected to, never one the server names
                    $ftp.set_passive_nat_workaround(true);
                    if active {
                        $ftp = $ftp.active_mode(Duration::from_secs(30));
                    }
                    $ftp.login(user, pass)?;
                    $ftp.transfer_type(suppaftp::types::FileType::Binary)?;
                    let r = $body;
                    let _ = $ftp.quit();
                    r
                }
                secure => {
                    let mut $ftp = match secure {
                        Mode::Implicit => RustlsFtpStream::connect_secure_implicit(addr, tls($cfg.insecure), &host)?,
                        _ => RustlsFtpStream::connect(addr)?.into_secure(tls($cfg.insecure), &host)?,
                    };
                    $ftp.get_ref().set_read_timeout(Some(TIMEOUT))?;
                    $ftp.get_ref().set_write_timeout(Some(TIMEOUT))?;
                    // passive transfers go to the address the session is connected to, never one the server names
                    $ftp.set_passive_nat_workaround(true);
                    if active {
                        $ftp = $ftp.active_mode(Duration::from_secs(30));
                    }
                    $ftp.login(user, pass)?;
                    $ftp.transfer_type(suppaftp::types::FileType::Binary)?;
                    let r = $body;
                    let _ = $ftp.quit();
                    r
                }
            }
        }};
    }

    /// A server that does not answer within this is given up on.
    const TIMEOUT: Duration = Duration::from_secs(60);

    /// The path as the server takes it: relative to the folder the login starts in. A server that locks the user
    /// into their folder takes `/` as that folder, but one that does not (vsftpd's default) would read an absolute
    /// path from the root of its disk.
    pub(super) fn rel(path: &str) -> Result<String> {
        plain(super::clean_rooted(path).trim_start_matches('/'), "path").map(str::to_string)
    }

    /// Refuses a path, name or login with a control character (CR and LF end an FTP command): none goes to the
    /// server.
    pub(super) fn plain<'a>(s: &'a str, what: &str) -> Result<&'a str> {
        if s.chars().any(char::is_control) {
            bail!("the FTP {what} has a control character");
        }
        Ok(s)
    }

    pub fn read_dir(cfg: &IntegrationConfig, to: &[std::net::SocketAddr], path: &str) -> Result<Vec<DirEntry>> {
        let p = rel(path)?;
        let lines: Vec<String> = session!(cfg, to, ftp, { ftp.list(if p.is_empty() { None } else { Some(p.as_str()) })? });
        Ok(lines
            .iter()
            .filter_map(|l| suppaftp::list::File::try_from(l.as_str()).ok())
            .filter(|f| f.name() != "." && f.name() != "..")
            .map(|f| DirEntry { name: f.name().to_string(), is_dir: f.is_directory(), size: f.size() as i64, modified: DateTime::<Utc>::from(f.modified()), key: None })
            .collect())
    }

    pub fn download(cfg: &IntegrationConfig, to: &[std::net::SocketAddr], path: &str) -> Result<Vec<u8>> {
        let p = rel(path)?;
        Ok(session!(cfg, to, ftp, {
            ftp.retr(&p, |r| {
                let mut data = Vec::new();
                r.take(super::net::FILE_REPLY + 1).read_to_end(&mut data).map_err(suppaftp::FtpError::ConnectionError)?;
                Ok(data)
            })?
        }))
        .and_then(|d: Vec<u8>| if d.len() as u64 > super::net::FILE_REPLY { Err(super::net::TooLarge(super::net::FILE_REPLY).into()) } else { Ok(d) })
    }

    pub fn upload(cfg: &IntegrationConfig, to: &[std::net::SocketAddr], path: &str, data: Vec<u8>) -> Result<()> {
        let p = rel(path)?;
        session!(cfg, to, ftp, { ftp.put_file(&p, &mut std::io::Cursor::new(data))? });
        Ok(())
    }
}

// ---- webhook (messaging)

/// Sends a page the tablet shared to a messaging integration; returns what the tablet is told (an id).
pub async fn send_message(cfg: &IntegrationConfig, reach: net::Reach, data_json: String, png: Vec<u8>) -> Result<String> {
    match cfg.provider.as_str() {
        WEBHOOK => send_webhook(cfg, reach, data_json, png).await,
        SLACK => slack::post(cfg, png, &slack::api()).await,
        _ => bail!("provider {:?} is not a messaging provider", cfg.id),
    }
}

/// Slack: the page is posted to a channel by a bot of your workspace, with Slack's upload api
/// (files.getUploadURLExternal, the upload, files.completeUploadExternal).
pub mod slack {
    use super::*;
    use serde_json::{json, Value};

    pub fn api() -> String {
        #[cfg(test)]
        if let Some(u) = TEST_API.get() {
            return u.clone();
        }
        "https://slack.com/api".into()
    }

    #[cfg(test)]
    pub static TEST_API: std::sync::OnceLock<String> = std::sync::OnceLock::new();

    async fn ok(resp: reqwest::Response, what: &str) -> Result<Value> {
        let body = net::read_capped(resp, net::SMALL_REPLY).await.map_err(|e| anyhow!("slack {what}: {e}"))?;
        let v: Value = serde_json::from_slice(&body).map_err(|e| anyhow!("slack {what}: {e}"))?;
        if v["ok"].as_bool() != Some(true) {
            bail!("slack {what}: {}", v["error"].as_str().unwrap_or("refused"));
        }
        Ok(v)
    }

    pub async fn post(cfg: &IntegrationConfig, png: Vec<u8>, api: &str) -> Result<String> {
        if cfg.accesstoken.is_empty() || cfg.channel.is_empty() {
            bail!("the Slack integration needs a bot token and a channel");
        }
        let http = http_client(false)?;
        let len = png.len().to_string();
        let start = ok(
            http.post(format!("{api}/files.getUploadURLExternal")).bearer_auth(&cfg.accesstoken).form(&[("filename", "reMarkable.png"), ("length", len.as_str())]).send().await?,
            "upload address",
        )
        .await?;
        let (Some(url), Some(id)) = (start["upload_url"].as_str(), start["file_id"].as_str()) else { bail!("slack: no upload address in the answer") };
        let sent = http.post(url).header("Content-Type", "image/png").body(png).timeout(Duration::from_secs(120)).send().await?;
        if !sent.status().is_success() {
            bail!("slack upload: {}", sent.status());
        }
        let body = json!({
            "files": [{"id": id, "title": "Page from the reMarkable"}],
            "channel_id": cfg.channel,
            "initial_comment": "A page from the reMarkable",
        });
        ok(http.post(format!("{api}/files.completeUploadExternal")).bearer_auth(&cfg.accesstoken).json(&body).send().await?, "posting").await?;
        Ok(id.to_string())
    }
}

/// Posts the tablet's screenshot and message data to the configured endpoint; returns the response body.
pub async fn send_webhook(cfg: &IntegrationConfig, reach: net::Reach, data_json: String, png: Vec<u8>) -> Result<String> {
    if cfg.provider != WEBHOOK {
        bail!("provider {:?} is not a messaging provider", cfg.id);
    }
    let part = reqwest::multipart::Part::bytes(png).file_name("reMarkable.png").mime_str("application/octet-stream")?;
    let form = reqwest::multipart::Form::new().text("data", data_json).part("attachment", part);
    net::check_url(&cfg.endpoint, reach)?;
    let resp = net::client(false, reach, Duration::from_secs(60))?.post(&cfg.endpoint).multipart(form).send().await?;
    net::text_capped(resp, 1 << 20).await
}

#[cfg(test)]
mod slack_tests {
    use super::*;
    use axum::routing::post;
    use axum::{Json, Router};
    use serde_json::{json, Value};
    use std::sync::Arc;
    use crate::sync::Mutex;

    #[tokio::test]
    async fn a_page_reaches_a_slack_channel() {
        let seen = Arc::new(Mutex::new(Vec::<String>::new()));
        let (s1, s2, s3) = (seen.clone(), seen.clone(), seen.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let upload = format!("{base}/upload/abc");
        let app = Router::new()
            .route("/files.getUploadURLExternal", post(move |h: axum::http::HeaderMap, body: String| async move {
                s1.lock().push(format!("start {} {body}", h["authorization"].to_str().unwrap()));
                Json(json!({"ok": true, "upload_url": upload, "file_id": "F123"}))
            }))
            .route("/upload/abc", post(move |body: axum::body::Bytes| async move {
                s2.lock().push(format!("bytes {}", body.len()));
                "OK"
            }))
            .route("/files.completeUploadExternal", post(move |Json(v): Json<Value>| async move {
                s3.lock().push(format!("done {} {}", v["channel_id"], v["files"][0]["id"]));
                if v["channel_id"] == "C-bad" { Json(json!({"ok": false, "error": "channel_not_found"})) } else { Json(json!({"ok": true})) }
            }));
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let cfg = IntegrationConfig { provider: SLACK.into(), accesstoken: "xoxb-CHANGE_ME".into(), channel: "C1".into(), ..Default::default() };
        assert_eq!(slack::post(&cfg, vec![1, 2, 3], &base).await.unwrap(), "F123");
        let log = seen.lock().clone();
        assert_eq!(log[0], "start Bearer xoxb-CHANGE_ME filename=reMarkable.png&length=3");
        assert_eq!(&log[1..], ["bytes 3", "done \"C1\" \"F123\""]);
        let bad = IntegrationConfig { channel: "C-bad".into(), ..cfg.clone() };
        assert!(slack::post(&bad, vec![1], &base).await.unwrap_err().to_string().contains("channel_not_found"));
        let empty = IntegrationConfig { channel: String::new(), ..cfg };
        assert!(slack::post(&empty, vec![1], &base).await.is_err());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ftp_paths_are_relative_to_the_login_folder() {
        assert_eq!(ftp::rel("/").unwrap(), "");
        assert_eq!(ftp::rel("/Books/a b.pdf").unwrap(), "Books/a b.pdf");
        assert_eq!(ftp::rel("/../../etc/x").unwrap(), "etc/x");
    }

    /// The session goes to the address that was checked, never to the name again: here a name that can not be
    /// found, and a server on the checked address that refuses the login.
    #[test]
    fn ftp_connects_to_the_checked_address() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let to = [listener.local_addr().unwrap()];
        let server = std::thread::spawn(move || {
            use std::io::{BufRead, Write};
            let (mut c, _) = listener.accept().unwrap();
            c.write_all(b"220 ready\r\n").unwrap();
            let mut line = String::new();
            std::io::BufReader::new(c.try_clone().unwrap()).read_line(&mut line).unwrap();
            c.write_all(b"530 no\r\n").unwrap();
            line
        });
        let cfg = IntegrationConfig { provider: FTP.into(), address: "ftp://ftp.example.invalid:21".into(), username: "u".into(), password: "CHANGE_ME".into(), ..Default::default() };
        assert!(ftp::read_dir(&cfg, &to, "/").is_err(), "the login is refused");
        // the login reached the checked address, though the name can not be found
        assert_eq!(server.join().unwrap().trim_end(), "USER u");
        assert!(ftp::read_dir(&cfg, &[], "/").unwrap_err().to_string().contains("not checked"));
    }

    /// A path, file name, user name or password with a line break or another control character is refused before
    /// anything is sent: it would end the FTP command and start another.
    #[test]
    fn ftp_refuses_control_characters() {
        for p in ["/Books/a.pdf\r\nDELE x", "/a\nb", "/a\rb", "/a\u{0}b", "/a\tb"] {
            assert!(ftp::rel(p).is_err(), "{p:?}");
        }
        // an address nothing answers: the refusal comes before any connection
        let cfg = IntegrationConfig { provider: FTP.into(), address: "ftp://192.0.2.1:21".into(), username: "u".into(), password: "CHANGE_ME".into(), ..Default::default() };
        let to: [std::net::SocketAddr; 1] = ["192.0.2.1:21".parse().unwrap()];
        let started = std::time::Instant::now();
        let e = ftp::read_dir(&cfg, &to, "/a\r\nRMD b").unwrap_err();
        assert!(e.to_string().contains("control character"), "{e}");
        let e = ftp::upload(&cfg, &to, "/Books/x\r\n.pdf", Vec::new()).unwrap_err();
        assert!(e.to_string().contains("control character"), "{e}");
        let e = ftp::read_dir(&IntegrationConfig { username: "u\r\nSITE x".into(), ..cfg.clone() }, &to, "/").unwrap_err();
        assert!(e.to_string().contains("user name"), "{e}");
        let e = ftp::read_dir(&IntegrationConfig { password: "p\nQUIT".into(), ..cfg }, &to, "/").unwrap_err();
        assert!(e.to_string().contains("password"), "{e}");
        assert!(started.elapsed() < std::time::Duration::from_secs(2));
    }

    #[test]
    fn rooted_paths_never_escape() {
        assert_eq!(clean_rooted("../../etc/passwd"), "/etc/passwd");
        assert_eq!(clean_rooted("/a/./b/../c/"), "/a/c");
        assert_eq!(clean_rooted(""), "/");
        assert_eq!(local_path(Path::new("/srv/books"), "/../../etc/passwd"), PathBuf::from("/srv/books/etc/passwd"));
        assert_eq!(upload_target("root", "../evil", "pdf").unwrap(), "/.._evil.pdf");
    }

    #[tokio::test]
    async fn localfs_list_download_upload() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("sub/deeper")).unwrap();
        std::fs::write(dir.path().join("a.pdf"), b"pdf").unwrap();
        std::fs::write(dir.path().join("notes.txt"), b"skip me").unwrap();
        std::fs::write(dir.path().join("sub/b.epub"), b"epub").unwrap();
        std::fs::write(dir.path().join("sub/deeper/c.pdf"), b"deep").unwrap();
        let p = StorageProvider::LocalFs { root: dir.path().to_path_buf() };

        let root = p.list("root", 2).await.unwrap();
        assert_eq!(root.name, "LocalFS root");
        assert_eq!(root.files.len(), 1);
        assert_eq!((root.files[0].name.as_str(), root.files[0].file_type.as_str(), root.files[0].size), ("a", "pdf", 3));
        assert_eq!(root.sub_folders[0].files[0].name, "b");
        assert_eq!(root.sub_folders[0].sub_folders.len(), 1);
        assert!(root.sub_folders[0].sub_folders[0].files.is_empty(), "depth 2 stops here");

        let sub = p.list(&root.sub_folders[0].id, 1).await.unwrap();
        assert_eq!(sub.name, "sub");
        let Download::File(path, size) = p.download(&sub.files[0].id).await.unwrap() else { panic!() };
        assert_eq!((std::fs::read(path).unwrap().as_slice(), size), (b"epub".as_slice(), 4));

        let id = p.upload(&root.sub_folders[0].id, "new", "pdf", b"x".to_vec()).await.unwrap();
        assert_eq!(decode_name(&id).unwrap(), "/sub/new.pdf");
        assert!(dir.path().join("sub/new.pdf").exists());
        let m = p.metadata(&id).unwrap();
        assert_eq!((m.name.as_str(), m.file_type.as_str(), m.source_file_type.as_str()), ("new.pdf", "pdf", "application/pdf"));
        // an escaping id resolves inside the root
        assert!(p.download(&encode_name("../../../etc/hostname")).await.is_err());
    }

    #[test]
    fn multistatus_parsing() {
        let xml = r#"<?xml version="1.0"?><D:multistatus xmlns:D="DAV:">
<D:response><D:href>/dav/books/</D:href><D:propstat><D:prop><D:resourcetype><D:collection/></D:resourcetype></D:prop></D:propstat></D:response>
<D:response><D:href>/dav/books/My%20Book.pdf</D:href><D:propstat><D:prop><D:resourcetype/><D:getcontentlength>1234</D:getcontentlength><D:getlastmodified>Mon, 12 Jan 2026 10:00:00 GMT</D:getlastmodified></D:prop></D:propstat></D:response>
<D:response><D:href>/dav/books/sub/</D:href><D:propstat><D:prop><D:resourcetype><D:collection/></D:resourcetype></D:prop></D:propstat></D:response>
</D:multistatus>"#;
        let e = parse_multistatus(xml).unwrap();
        assert_eq!(e.len(), 3);
        assert_eq!((e[1].1.name.as_str(), e[1].1.is_dir, e[1].1.size), ("My Book.pdf", false, 1234));
        assert_eq!(e[1].1.modified.to_rfc3339(), "2026-01-12T10:00:00+00:00");
        assert!(e[2].1.is_dir && e[2].1.name == "sub");
    }

    /// Entity and character references and CDATA in a listing come out as the text they stand for.
    #[test]
    fn multistatus_text_is_unescaped() {
        let xml = r#"<D:multistatus xmlns:D="DAV:"><D:response><D:href>/dav/Tom &amp; Jerry&#32;&#x41;.pdf</D:href><D:propstat><D:prop><D:getcontentlength><![CDATA[42]]></D:getcontentlength></D:prop></D:propstat></D:response></D:multistatus>"#;
        let e = parse_multistatus(xml).unwrap();
        assert_eq!((e[0].0.as_str(), e[0].1.size), ("/dav/Tom & Jerry A.pdf", 42));
        let (keys, next) = crate::s3::parse_list("<ListBucketResult><Key>a&amp;b&lt;c</Key><NextContinuationToken>t&#61;1</NextContinuationToken></ListBucketResult>").unwrap();
        assert_eq!((keys, next.as_deref()), (vec!["a&b<c".to_string()], Some("t=1")));
    }

    #[test]
    fn provider_names_for_the_tablet() {
        let mut u = User::new("u", "p").unwrap();
        for (i, p) in [WEBDAV, FTP, LOCALFS, WEBHOOK, ICS, OBSIDIAN_FILES].iter().enumerate() {
            u.integrations.push(IntegrationConfig { id: i.to_string(), provider: p.to_string(), name: p.to_string(), ..Default::default() });
        }
        let l = list(&u);
        let got: Vec<(&str, &str)> = l.iter().map(|i| (i.provider.as_str(), i.provider_type.as_str())).collect();
        assert_eq!(got, [("GoogleDrive", "Storage"), ("Dropbox", "Storage"), ("GoogleDrive", "Storage"), ("Slack", "Messaging"), ("IcsCalendar", "Calendar"), ("GoogleDrive", "Storage")]);
        assert_eq!(serde_json::to_value(&l[0]).unwrap()["added"], "0001-01-01T00:00:00Z");
    }

    #[test]
    fn the_vault_under_import_files_is_one_switch() {
        let mut u = User::new("u", "p").unwrap();
        assert!(!vault_files(&u) && !set_vault_files(&mut u, false));
        assert!(set_vault_files(&mut u, true) && !set_vault_files(&mut u, true));
        assert_eq!(u.integrations.len(), 1);
        assert_eq!((u.integrations[0].provider.as_str(), u.integrations[0].name.as_str()), (OBSIDIAN_FILES, "Obsidian"));
        assert!(set_vault_files(&mut u, false) && u.integrations.is_empty());
    }

    #[test]
    fn the_vault_keeps_its_id_when_it_is_switched_off_and_on() {
        // the reMarkable holds the list it fetched when it last woke: a vault listed again under a new id is
        // missing there (answered 404) until it wakes again, so it comes back under the id it had
        let mut u = User::new("u", "p").unwrap();
        set_vault_files(&mut u, true);
        let first = u.integrations[0].id.clone();
        set_vault_files(&mut u, false);
        set_vault_files(&mut u, true);
        assert_eq!(u.integrations[0].id, first);
        let mut other = User::new("v", "p").unwrap();
        set_vault_files(&mut other, true);
        assert_ne!(other.integrations[0].id, first, "each account has its own");
        assert_eq!(first.len(), 36, "shaped as the other integrations' ids: {first}");
    }

    #[test]
    fn the_vault_inbox_is_taken_off_every_account() {
        let (_dir, st) = crate::storage::testutil::storage();
        let mut u = User::new("u", "p").unwrap();
        for (i, p) in ["vaultinbox", WEBHOOK, OBSIDIAN_FILES].iter().enumerate() {
            u.integrations.push(IntegrationConfig { id: i.to_string(), provider: p.to_string(), name: p.to_string(), ..Default::default() });
        }
        st.register_user(&u).unwrap();
        drop_retired(&st);
        let kept: Vec<String> = st.get_user("u").unwrap().integrations.into_iter().map(|i| i.provider).collect();
        assert_eq!(kept, [WEBHOOK, OBSIDIAN_FILES]);
    }
}
