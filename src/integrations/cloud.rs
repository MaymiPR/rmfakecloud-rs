//! Dropbox, Google Drive and OneDrive as storage integrations, connected with OAuth.
//!
//! An administrator registers an app with the provider once and gives the server its id and secret
//! (`RM_DROPBOX_APP_KEY` and `RM_DROPBOX_APP_SECRET`, `RM_GOOGLE_CLIENT_ID` and `RM_GOOGLE_CLIENT_SECRET`,
//! `RM_ONEDRIVE_CLIENT_ID` and `RM_ONEDRIVE_CLIENT_SECRET`). Each user then connects their own account in the web ui:
//! the server sends the browser to the provider's sign-in, the provider sends it back with a code, and the server
//! keeps the long-lived refresh token in the user's profile. Access tokens live in memory only.
//!
//! Dropbox and OneDrive address files by path, like WebDAV. Google Drive addresses them by id, so an entry's path is
//! `/<id>/<name>` and a folder is listed by the id in its path. Google Docs, Sheets and Slides are offered as PDF.

use super::{clean_rooted, DirEntry, Download};
use anyhow::{anyhow, bail, Context, Result};
use chrono::{DateTime, Utc};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::OnceLock;
use crate::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Dropbox,
    Google,
    OneDrive,
}

impl Kind {
    pub fn of(provider: &str) -> Option<Kind> {
        match provider {
            super::DROPBOX => Some(Kind::Dropbox),
            super::GOOGLE => Some(Kind::Google),
            super::ONEDRIVE => Some(Kind::OneDrive),
            _ => None,
        }
    }

    pub fn provider(self) -> &'static str {
        match self {
            Kind::Dropbox => super::DROPBOX,
            Kind::Google => super::GOOGLE,
            Kind::OneDrive => super::ONEDRIVE,
        }
    }

    fn env(self) -> (&'static str, &'static str) {
        match self {
            Kind::Dropbox => ("RM_DROPBOX_APP_KEY", "RM_DROPBOX_APP_SECRET"),
            Kind::Google => ("RM_GOOGLE_CLIENT_ID", "RM_GOOGLE_CLIENT_SECRET"),
            Kind::OneDrive => ("RM_ONEDRIVE_CLIENT_ID", "RM_ONEDRIVE_CLIENT_SECRET"),
        }
    }

    pub fn all() -> [Kind; 3] {
        [Kind::Dropbox, Kind::Google, Kind::OneDrive]
    }
}

/// The app registered with a provider.
#[derive(Clone, Debug)]
pub struct OAuthApp {
    pub client_id: String,
    pub secret: String,
}

/// The provider's app as the server's settings give it; None when they are not set.
pub fn app(kind: Kind) -> Option<OAuthApp> {
    let (id, secret) = kind.env();
    let get = |k: &str| std::env::var(k).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
    Some(OAuthApp { client_id: get(id)?, secret: get(secret)? })
}

/// Where a provider answers. Tests point these at a stand-in server.
#[derive(Clone, Debug)]
pub struct Urls {
    pub authorize: String,
    pub token: String,
    pub api: String,
    pub content: String,
}

pub fn urls(kind: Kind) -> Urls {
    #[cfg(test)]
    if let Some(u) = TEST_URLS.get() {
        return u.clone();
    }
    match kind {
        Kind::Dropbox => Urls {
            authorize: "https://www.dropbox.com/oauth2/authorize".into(),
            token: "https://api.dropboxapi.com/oauth2/token".into(),
            api: "https://api.dropboxapi.com/2".into(),
            content: "https://content.dropboxapi.com/2".into(),
        },
        Kind::Google => Urls {
            authorize: "https://accounts.google.com/o/oauth2/v2/auth".into(),
            token: "https://oauth2.googleapis.com/token".into(),
            api: "https://www.googleapis.com/drive/v3".into(),
            content: "https://www.googleapis.com/upload/drive/v3".into(),
        },
        Kind::OneDrive => Urls {
            authorize: format!("https://login.microsoftonline.com/{}/oauth2/v2.0/authorize", onedrive_tenant()),
            token: format!("https://login.microsoftonline.com/{}/oauth2/v2.0/token", onedrive_tenant()),
            api: "https://graph.microsoft.com/v1.0".into(),
            content: "https://graph.microsoft.com/v1.0".into(),
        },
    }
}

#[cfg(test)]
pub static TEST_URLS: OnceLock<Urls> = OnceLock::new();

/// Which Microsoft accounts sign in: `common` (work, school and personal, the default), `consumers` (an app for
/// personal accounts only), `organizations`, or a tenant id. `RM_ONEDRIVE_TENANT`.
fn onedrive_tenant() -> String {
    std::env::var("RM_ONEDRIVE_TENANT").ok().map(|t| t.trim().to_string()).filter(|t| !t.is_empty() && t.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.')).unwrap_or_else(|| "common".into())
}

/// The address of the provider's sign-in page for this app.
pub fn authorize_url(kind: Kind, app: &OAuthApp, redirect: &str, state: &str) -> String {
    let e = |s: &str| urlencoding::encode(s).into_owned();
    let base = urls(kind).authorize;
    let (id, r, st) = (e(&app.client_id), e(redirect), e(state));
    match kind {
        Kind::Dropbox => format!("{base}?client_id={id}&response_type=code&token_access_type=offline&redirect_uri={r}&state={st}"),
        Kind::Google => format!(
            "{base}?client_id={id}&response_type=code&access_type=offline&prompt=consent&include_granted_scopes=true&scope={}&redirect_uri={r}&state={st}",
            e("https://www.googleapis.com/auth/drive")
        ),
        Kind::OneDrive => format!("{base}?client_id={id}&response_type=code&response_mode=query&scope={}&redirect_uri={r}&state={st}", e("Files.ReadWrite offline_access")),
    }
}

#[derive(Debug, Clone)]
pub struct Tokens {
    pub access: String,
    /// None when the provider did not hand out a new one (it keeps the old one valid)
    pub refresh: Option<String>,
    pub expires_in: u64,
}

fn http() -> reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| reqwest::Client::builder().connect_timeout(Duration::from_secs(15)).timeout(Duration::from_secs(600)).build().expect("http client")).clone()
}

async fn token_request(kind: Kind, app: &OAuthApp, form: &[(&str, &str)]) -> Result<Tokens> {
    let mut all: Vec<(&str, &str)> = form.to_vec();
    all.push(("client_id", &app.client_id));
    all.push(("client_secret", &app.secret));
    if kind == Kind::OneDrive {
        all.push(("scope", "Files.ReadWrite offline_access"));
    }
    let resp = http().post(urls(kind).token).form(&all).send().await?;
    let status = resp.status();
    let body: Value = super::net::read_capped(resp, super::net::SMALL_REPLY).await.ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null);
    if !status.is_success() {
        bail!("{}: the provider refused the token request ({status}): {}", kind.provider(), body.get("error_description").or(body.get("error")).unwrap_or(&body));
    }
    Ok(Tokens {
        access: body["access_token"].as_str().ok_or_else(|| anyhow!("no access token in the answer"))?.to_string(),
        refresh: body["refresh_token"].as_str().map(str::to_string),
        expires_in: body["expires_in"].as_u64().unwrap_or(3600),
    })
}

/// Trades the code the provider sent the browser back with for tokens.
pub async fn exchange_code(kind: Kind, app: &OAuthApp, code: &str, redirect: &str) -> Result<Tokens> {
    token_request(kind, app, &[("grant_type", "authorization_code"), ("code", code), ("redirect_uri", redirect)]).await
}

// ---------------------------------------------------------------- tokens kept while the server runs

type Saver = Box<dyn Fn(&str, &str, &str) + Send + Sync>;
static SAVE_REFRESH: Mutex<Vec<Saver>> = Mutex::new(Vec::new());

/// Called with (user, integration id, refresh token) when a provider hands out a new refresh token; the server
/// writes it into the user's profile (Microsoft replaces them as they are used). Every function given is called, so
/// a second server in the same process (as in the tests) does not take the place of the first.
pub fn on_new_refresh_token(f: impl Fn(&str, &str, &str) + Send + Sync + 'static) {
    SAVE_REFRESH.lock().push(Box::new(f));
}

struct Cached {
    access: String,
    until: Instant,
    refresh: String,
}

fn cache() -> &'static Mutex<HashMap<String, Cached>> {
    static C: OnceLock<Mutex<HashMap<String, Cached>>> = OnceLock::new();
    C.get_or_init(Default::default)
}

/// One connected account of one user.
#[derive(Clone)]
pub struct CloudDrive {
    pub kind: Kind,
    pub uid: String,
    pub integration_id: String,
    /// from the profile
    pub refresh: String,
    /// a token the user pasted instead of connecting (Dropbox's old long-lived tokens)
    pub fixed_access: String,
}

impl CloudDrive {
    fn key(&self) -> String {
        format!("{}/{}", self.uid, self.integration_id)
    }

    /// A valid access token: from memory, else from the refresh token.
    async fn token(&self) -> Result<String> {
        if self.refresh.is_empty() {
            if self.fixed_access.is_empty() {
                bail!("{} is not connected: connect it again in the web ui", self.kind.provider());
            }
            return Ok(self.fixed_access.clone());
        }
        if let Some(c) = cache().lock().get(&self.key()) {
            if c.until > Instant::now() + Duration::from_secs(60) {
                return Ok(c.access.clone());
            }
        }
        let app = app(self.kind).ok_or_else(|| anyhow!("the server has no {} app configured", self.kind.provider()))?;
        // a refresh token handed out while the server runs is newer than the profile's
        let refresh = cache().lock().get(&self.key()).map(|c| c.refresh.clone()).unwrap_or_else(|| self.refresh.clone());
        let t = token_request(self.kind, &app, &[("grant_type", "refresh_token"), ("refresh_token", &refresh)]).await?;
        let newest = t.refresh.clone().unwrap_or(refresh.clone());
        if newest != refresh {
            for save in SAVE_REFRESH.lock().iter() {
                save(&self.uid, &self.integration_id, &newest);
            }
        }
        cache().lock().insert(self.key(), Cached { access: t.access.clone(), until: Instant::now() + Duration::from_secs(t.expires_in), refresh: newest });
        Ok(t.access)
    }

    pub async fn read_dir(&self, path: &str) -> Result<Vec<DirEntry>> {
        let token = self.token().await?;
        match self.kind {
            Kind::Dropbox => dropbox::list(&token, path).await,
            Kind::Google => google::list(&token, path).await,
            Kind::OneDrive => onedrive::list(&token, path).await,
        }
    }

    pub async fn download(&self, path: &str) -> Result<Download> {
        let token = self.token().await?;
        let data = match self.kind {
            Kind::Dropbox => dropbox::download(&token, path).await?,
            Kind::Google => google::download(&token, path).await?,
            Kind::OneDrive => onedrive::download(&token, path).await?,
        };
        Ok(Download::Bytes(data))
    }

    /// Saves `name` into the folder at `folder`; returns the path of the new file.
    pub async fn upload(&self, folder: &str, name: &str, data: Vec<u8>) -> Result<String> {
        let token = self.token().await?;
        match self.kind {
            Kind::Dropbox => dropbox::upload(&token, folder, name, data).await,
            Kind::Google => google::upload(&token, folder, name, data).await,
            Kind::OneDrive => onedrive::upload(&token, folder, name, data).await,
        }
    }
}

fn parse_time(s: Option<&str>) -> DateTime<Utc> {
    s.and_then(|s| DateTime::parse_from_rfc3339(s).ok()).map(|t| t.to_utc()).unwrap_or_default()
}

/// An answer's body as JSON, or an error naming what was asked and what the provider said.
async fn json_of(resp: reqwest::Response, what: &str) -> Result<Value> {
    let status = resp.status();
    let text = super::net::text_capped(resp, super::net::SMALL_REPLY).await?;
    if !status.is_success() {
        bail!("{what}: {status} {}", text.chars().take(300).collect::<String>());
    }
    serde_json::from_str(&text).with_context(|| format!("{what}: not JSON"))
}

async fn bytes_of(resp: reqwest::Response, what: &str) -> Result<Vec<u8>> {
    let status = resp.status();
    if !status.is_success() {
        bail!("{what}: {status} {}", super::net::text_capped(resp, 64 << 10).await.unwrap_or_default().chars().take(300).collect::<String>());
    }
    super::net::read_capped(resp, super::net::FILE_REPLY).await
}

// ---------------------------------------------------------------- Dropbox

mod dropbox {
    use super::*;

    /// JSON for the `Dropbox-API-Arg` header: HTTP headers carry ascii only, so everything else is escaped.
    pub fn header_json(v: &Value) -> String {
        let mut out = String::new();
        for c in v.to_string().chars() {
            if c.is_ascii() {
                out.push(c);
            } else {
                let mut buf = [0u16; 2];
                for unit in c.encode_utf16(&mut buf) {
                    out.push_str(&format!("\\u{unit:04x}"));
                }
            }
        }
        out
    }

    /// Dropbox names the root "", every other folder by its path.
    fn path_arg(path: &str) -> String {
        let p = clean_rooted(path);
        if p == "/" { String::new() } else { p }
    }

    pub async fn list(token: &str, path: &str) -> Result<Vec<DirEntry>> {
        let api = urls(Kind::Dropbox).api;
        let mut out = Vec::new();
        let mut body = json!({"path": path_arg(path), "recursive": false, "include_deleted": false});
        let mut url = format!("{api}/files/list_folder");
        loop {
            let v = json_of(http().post(&url).bearer_auth(token).json(&body).send().await?, "dropbox list_folder").await?;
            for e in v["entries"].as_array().into_iter().flatten() {
                let name = e["name"].as_str().unwrap_or("").to_string();
                match e[".tag"].as_str() {
                    Some("folder") => out.push(DirEntry { name, is_dir: true, size: 0, modified: DateTime::default(), key: None }),
                    Some("file") => out.push(DirEntry { name, is_dir: false, size: e["size"].as_i64().unwrap_or(0), modified: parse_time(e["server_modified"].as_str()), key: None }),
                    _ => {}
                }
            }
            if v["has_more"].as_bool() != Some(true) {
                return Ok(out);
            }
            body = json!({"cursor": v["cursor"]});
            url = format!("{api}/files/list_folder/continue");
        }
    }

    pub async fn download(token: &str, path: &str) -> Result<Vec<u8>> {
        let arg = header_json(&json!({"path": path_arg(path)}));
        bytes_of(http().post(format!("{}/files/download", urls(Kind::Dropbox).content)).bearer_auth(token).header("Dropbox-API-Arg", arg).send().await?, "dropbox download").await
    }

    pub async fn upload(token: &str, folder: &str, name: &str, data: Vec<u8>) -> Result<String> {
        let target = clean_rooted(&format!("{folder}/{name}"));
        let arg = header_json(&json!({"path": target, "mode": "add", "autorename": true, "mute": false}));
        let resp = http()
            .post(format!("{}/files/upload", urls(Kind::Dropbox).content))
            .bearer_auth(token)
            .header("Dropbox-API-Arg", arg)
            .header("Content-Type", "application/octet-stream")
            .body(data)
            .send()
            .await?;
        let v = json_of(resp, "dropbox upload").await?;
        // a file of that name was there: Dropbox picked another name
        Ok(v["path_display"].as_str().map(clean_rooted).unwrap_or(target))
    }
}

// ---------------------------------------------------------------- Google Drive

mod google {
    use super::*;

    const FOLDER: &str = "application/vnd.google-apps.folder";
    /// Google's own documents, which have no file to download and are offered as PDF
    const NATIVE: [&str; 3] = ["application/vnd.google-apps.document", "application/vnd.google-apps.spreadsheet", "application/vnd.google-apps.presentation"];

    /// The Drive id in a path `/<id>/<name>`; the root is "root".
    pub fn id_of(path: &str) -> String {
        clean_rooted(path).split('/').nth(1).filter(|s| !s.is_empty()).unwrap_or("root").to_string()
    }

    pub async fn list(token: &str, path: &str) -> Result<Vec<DirEntry>> {
        let id = id_of(path);
        if !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
            bail!("not a Drive id: {id}");
        }
        let q = format!("'{id}' in parents and trashed = false");
        let mut out = Vec::new();
        let mut page: Option<String> = None;
        loop {
            let mut query = vec![("q", q.as_str()), ("fields", "nextPageToken,files(id,name,mimeType,size,modifiedTime)"), ("pageSize", "1000")];
            if let Some(p) = &page {
                query.push(("pageToken", p.as_str()));
            }
            let v = json_of(http().get(format!("{}/files", urls(Kind::Google).api)).bearer_auth(token).query(&query).send().await?, "drive files.list").await?;
            for f in v["files"].as_array().into_iter().flatten() {
                let (Some(fid), Some(name), mime) = (f["id"].as_str(), f["name"].as_str(), f["mimeType"].as_str().unwrap_or("")) else { continue };
                // a name with a slash would read as two path parts
                let name = name.replace(['/', '\\'], "_");
                let modified = parse_time(f["modifiedTime"].as_str());
                if mime == FOLDER {
                    out.push(DirEntry { name, is_dir: true, size: 0, modified, key: Some(fid.to_string()) });
                } else if NATIVE.contains(&mime) {
                    out.push(DirEntry { name: format!("{name}.pdf"), is_dir: false, size: 0, modified, key: Some(fid.to_string()) });
                } else {
                    let size = f["size"].as_str().and_then(|s| s.parse().ok()).unwrap_or(0);
                    out.push(DirEntry { name, is_dir: false, size, modified, key: Some(fid.to_string()) });
                }
            }
            match v["nextPageToken"].as_str() {
                Some(p) => page = Some(p.to_string()),
                None => return Ok(out),
            }
        }
    }

    pub async fn download(token: &str, path: &str) -> Result<Vec<u8>> {
        let id = id_of(path);
        let api = urls(Kind::Google).api;
        let resp = http().get(format!("{api}/files/{id}")).bearer_auth(token).query(&[("alt", "media")]).send().await?;
        if resp.status().as_u16() == 403 {
            // a Google document: exported as PDF instead
            return bytes_of(http().get(format!("{api}/files/{id}/export")).bearer_auth(token).query(&[("mimeType", "application/pdf")]).send().await?, "drive export").await;
        }
        bytes_of(resp, "drive download").await
    }

    pub async fn upload(token: &str, folder: &str, name: &str, data: Vec<u8>) -> Result<String> {
        let parent = id_of(folder);
        let boundary = format!("rmfakecloud{}", uuid::Uuid::new_v4().simple());
        let meta = json!({"name": name, "parents": [parent]});
        let mut body = format!("--{boundary}\r\nContent-Type: application/json; charset=UTF-8\r\n\r\n{meta}\r\n--{boundary}\r\nContent-Type: application/octet-stream\r\n\r\n").into_bytes();
        body.extend_from_slice(&data);
        body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
        let resp = http()
            .post(format!("{}/files", urls(Kind::Google).content))
            .bearer_auth(token)
            .query(&[("uploadType", "multipart"), ("fields", "id,name")])
            .header("Content-Type", format!("multipart/related; boundary={boundary}"))
            .body(body)
            .send()
            .await?;
        let v = json_of(resp, "drive upload").await?;
        let id = v["id"].as_str().ok_or_else(|| anyhow!("drive upload: no id in the answer"))?;
        Ok(format!("/{id}/{}", v["name"].as_str().unwrap_or(name).replace(['/', '\\'], "_")))
    }
}

// ---------------------------------------------------------------- OneDrive

mod onedrive {
    use super::*;

    /// Files above this go in an upload session, in pieces.
    const SIMPLE_MAX: usize = 4 << 20;
    /// A piece of an upload session: a multiple of 320 KiB, as Microsoft asks.
    const PIECE: usize = 320 * 1024 * 16;

    /// `/me/drive/root` or `/me/drive/root:/a/b:` for a path.
    pub fn item(path: &str) -> String {
        let p = clean_rooted(path);
        if p == "/" {
            return "/me/drive/root".into();
        }
        let enc: Vec<String> = p.split('/').filter(|s| !s.is_empty()).map(|s| urlencoding::encode(s).into_owned()).collect();
        format!("/me/drive/root:/{}:", enc.join("/"))
    }

    pub async fn list(token: &str, path: &str) -> Result<Vec<DirEntry>> {
        let mut url = format!("{}{}/children?$select=name,size,folder,file,lastModifiedDateTime&$top=200", urls(Kind::OneDrive).api, item(path));
        let mut out = Vec::new();
        loop {
            let v = json_of(http().get(&url).bearer_auth(token).send().await?, "onedrive children").await?;
            for e in v["value"].as_array().into_iter().flatten() {
                let name = e["name"].as_str().unwrap_or("").to_string();
                let modified = parse_time(e["lastModifiedDateTime"].as_str());
                if e.get("folder").is_some() {
                    out.push(DirEntry { name, is_dir: true, size: 0, modified, key: None });
                } else if e.get("file").is_some() {
                    out.push(DirEntry { name, is_dir: false, size: e["size"].as_i64().unwrap_or(0), modified, key: None });
                }
            }
            match v["@odata.nextLink"].as_str() {
                Some(next) => url = next.to_string(),
                None => return Ok(out),
            }
        }
    }

    pub async fn download(token: &str, path: &str) -> Result<Vec<u8>> {
        bytes_of(http().get(format!("{}{}/content", urls(Kind::OneDrive).api, item(path))).bearer_auth(token).send().await?, "onedrive download").await
    }

    pub async fn upload(token: &str, folder: &str, name: &str, data: Vec<u8>) -> Result<String> {
        let target = clean_rooted(&format!("{folder}/{name}"));
        let api = urls(Kind::OneDrive).api;
        let saved = if data.len() <= SIMPLE_MAX {
            let resp = http().put(format!("{api}{}/content?@microsoft.graph.conflictBehavior=rename", item(&target))).bearer_auth(token).body(data).send().await?;
            json_of(resp, "onedrive upload").await?
        } else {
            let session = json_of(
                http().post(format!("{api}{}/createUploadSession", item(&target))).bearer_auth(token).json(&json!({"item": {"@microsoft.graph.conflictBehavior": "rename"}})).send().await?,
                "onedrive upload session",
            )
            .await?;
            let upload_url = session["uploadUrl"].as_str().ok_or_else(|| anyhow!("onedrive: no upload address"))?.to_string();
            let total = data.len();
            let mut last = Value::Null;
            for (i, piece) in data.chunks(PIECE).enumerate() {
                let start = i * PIECE;
                let end = start + piece.len() - 1;
                // the upload address carries its own authorisation
                let resp = http().put(&upload_url).header("Content-Range", format!("bytes {start}-{end}/{total}")).body(piece.to_vec()).send().await?;
                last = json_of(resp, "onedrive upload piece").await?;
            }
            last
        };
        // a file of that name was there: OneDrive picked another name
        let name = saved["name"].as_str().unwrap_or(name);
        Ok(clean_rooted(&format!("{folder}/{name}")))
    }
}

// ---------------------------------------------------------------- the round trip through the provider's sign-in

/// What the server signs into the `state` it sends the browser off with.
#[derive(serde::Serialize, serde::Deserialize, Debug, PartialEq)]
pub struct State {
    pub uid: String,
    pub provider: String,
    pub name: String,
    /// the web ui's address as the browser knows it: the provider sends the browser back there
    pub origin: String,
    /// also in a cookie of the browser that started it, and usable once
    pub nonce: String,
    pub exp: i64,
}

fn nonces() -> &'static Mutex<HashMap<String, Instant>> {
    static N: OnceLock<Mutex<HashMap<String, Instant>>> = OnceLock::new();
    N.get_or_init(Default::default)
}

/// A new nonce, good for ten minutes.
pub fn new_nonce() -> String {
    let n = uuid::Uuid::new_v4().simple().to_string();
    let mut map = nonces().lock();
    map.retain(|_, until| *until > Instant::now());
    map.insert(n.clone(), Instant::now() + Duration::from_secs(600));
    n
}

/// Uses a nonce up: true the first time, within its ten minutes.
pub fn take_nonce(n: &str) -> bool {
    nonces().lock().remove(n).is_some_and(|until| until > Instant::now())
}

/// The address the provider sends the browser back to; it must be registered with the provider's app exactly so.
pub fn redirect_uri(origin: &str) -> String {
    format!("{}/ui/api/integrations/oauth/callback", origin.trim_end_matches('/'))
}

/// Keeps the cached tokens of one integration from being used after it is removed or connected again.
pub fn forget(uid: &str, integration_id: &str) {
    cache().lock().remove(&format!("{uid}/{integration_id}"));
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::extract::{Query, State as AxState};
    use axum::http::HeaderMap;
    use axum::routing::{get, post, put};
    use axum::{Json, Router};
    use std::sync::Arc;

    #[test]
    fn dropbox_header_is_ascii() {
        assert_eq!(dropbox::header_json(&json!({"path": "/A\u{f1}o \u{1f600}"})), "{\"path\":\"/A\\u00f1o \\ud83d\\ude00\"}");
    }

    #[test]
    fn paths_and_ids() {
        assert_eq!(google::id_of("/"), "root");
        assert_eq!(google::id_of("/1AbC-_x/Name.pdf"), "1AbC-_x");
        assert_eq!(onedrive::item("/"), "/me/drive/root");
        assert_eq!(onedrive::item("/Books/Año.pdf"), "/me/drive/root:/Books/A%C3%B1o.pdf:");
        let app = OAuthApp { client_id: "id".into(), secret: "s".into() };
        let u = authorize_url(Kind::Dropbox, &app, "https://r.example.com/cb", "st");
        assert!(u.contains("token_access_type=offline") && u.contains("redirect_uri=https%3A%2F%2Fr.example.com%2Fcb") && u.contains("state=st"));
        assert!(authorize_url(Kind::Google, &app, "x", "y").contains("access_type=offline"));
        assert!(authorize_url(Kind::OneDrive, &app, "x", "y").contains("offline_access"));
        assert_eq!(redirect_uri("https://rm.example.com/"), "https://rm.example.com/ui/api/integrations/oauth/callback");
    }

    #[test]
    fn nonces_are_used_once() {
        let n = new_nonce();
        assert!(take_nonce(&n));
        assert!(!take_nonce(&n));
        assert!(!take_nonce("made-up"));
    }

    /// One stand-in server answering the three providers' calls, keeping what was uploaded.
    #[derive(Default)]
    struct Fake {
        files: Mutex<HashMap<String, Vec<u8>>>,
        refreshes: Mutex<u32>,
        headers: Mutex<Vec<String>>,
    }

    async fn fake() -> (String, Arc<Fake>) {
        let state = Arc::new(Fake::default());
        let s = state.clone();
        let app = Router::new()
            .route("/token", post(|AxState(f): AxState<Arc<Fake>>, body: String| async move {
                *f.refreshes.lock() += 1;
                assert!(body.contains("grant_type=refresh_token") && body.contains("client_secret=sec"), "{body}");
                Json(json!({"access_token": "acc", "refresh_token": "rotated", "expires_in": 3600}))
            }))
            // Dropbox
            .route("/files/list_folder", post(|Json(b): Json<Value>| async move {
                assert_eq!(b["path"], "");
                Json(json!({"entries": [{".tag": "folder", "name": "Books"}], "has_more": true, "cursor": "c1"}))
            }))
            .route("/files/list_folder/continue", post(|Json(b): Json<Value>| async move {
                assert_eq!(b["cursor"], "c1");
                Json(json!({"entries": [{".tag": "file", "name": "a.pdf", "size": 3, "server_modified": "2026-01-02T03:04:05Z"}], "has_more": false}))
            }))
            .route("/files/upload", post(|AxState(f): AxState<Arc<Fake>>, h: HeaderMap, body: axum::body::Bytes| async move {
                let arg = h["dropbox-api-arg"].to_str().unwrap().to_string();
                f.headers.lock().push(arg.clone());
                let v: Value = serde_json::from_str(&arg).unwrap();
                f.files.lock().insert(v["path"].as_str().unwrap().into(), body.to_vec());
                Json(json!({"path_display": format!("{} (1)", v["path"].as_str().unwrap())}))
            }))
            .route("/files/download", post(|AxState(f): AxState<Arc<Fake>>, h: HeaderMap| async move {
                let v: Value = serde_json::from_str(h["dropbox-api-arg"].to_str().unwrap()).unwrap();
                f.files.lock().get(v["path"].as_str().unwrap()).cloned().unwrap_or_default()
            }))
            // Google Drive
            .route("/files", get(|Query(q): Query<HashMap<String, String>>| async move {
                assert_eq!(q["q"], "'root' in parents and trashed = false");
                if !q.contains_key("pageToken") {
                    return Json(json!({"files": [{"id": "F1", "name": "Books", "mimeType": "application/vnd.google-apps.folder"}], "nextPageToken": "p2"}));
                }
                Json(json!({"files": [
                    {"id": "D1", "name": "Plan", "mimeType": "application/vnd.google-apps.document", "modifiedTime": "2026-01-02T03:04:05Z"},
                    {"id": "P1", "name": "a/b.pdf", "mimeType": "application/pdf", "size": "7"}]}))
            }).post(|AxState(f): AxState<Arc<Fake>>, h: HeaderMap, body: axum::body::Bytes| async move {
                assert!(h["content-type"].to_str().unwrap().starts_with("multipart/related; boundary="));
                let text = String::from_utf8_lossy(&body).to_string();
                assert!(text.contains(r#""parents":["F1"]"#), "{text}");
                f.files.lock().insert("NEW".into(), body.to_vec());
                Json(json!({"id": "NEW", "name": "Notes.pdf"}))
            }))
            .route("/files/{id}", get(|axum::extract::Path(id): axum::extract::Path<String>| async move {
                if id == "D1" { (axum::http::StatusCode::FORBIDDEN, "fileNotDownloadable") } else { (axum::http::StatusCode::OK, "pdf-bytes") }
            }))
            .route("/files/{id}/export", get(|Query(q): Query<HashMap<String, String>>| async move {
                assert_eq!(q["mimeType"], "application/pdf");
                "exported"
            }))
            // OneDrive
            .route("/me/drive/root/children", get(|| async {
                Json(json!({"value": [{"name": "Books", "folder": {}}, {"name": "x.epub", "file": {}, "size": 9}], "@odata.nextLink": null}))
            }))
            .route("/me/drive/root:/{*rest}", put(|AxState(f): AxState<Arc<Fake>>, axum::extract::Path(rest): axum::extract::Path<String>, body: axum::body::Bytes| async move {
                f.files.lock().insert(rest.clone(), body.to_vec());
                Json(json!({"name": "Notes 1.pdf"}))
            }).get(|AxState(f): AxState<Arc<Fake>>, axum::extract::Path(rest): axum::extract::Path<String>| async move {
                f.files.lock().get(&rest.replace("/content", "")).cloned().unwrap_or(b"onedrive-bytes".to_vec())
            }))
            .with_state(s);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (format!("http://{addr}"), state)
    }

    fn drive(kind: Kind, n: &str) -> CloudDrive {
        CloudDrive { kind, uid: "me".into(), integration_id: n.into(), refresh: "orig".into(), fixed_access: String::new() }
    }

    #[tokio::test]
    async fn three_providers_against_a_stand_in() {
        let (base, f) = fake().await;
        let _ = TEST_URLS.set(Urls { authorize: format!("{base}/authorize"), token: format!("{base}/token"), api: base.clone(), content: base.clone() });
        // SAFETY of the test: env vars are read on demand; no other test sets these names
        unsafe {
            for k in Kind::all() {
                std::env::set_var(k.env().0, "cid");
                std::env::set_var(k.env().1, "sec");
            }
        }
        let saved = Arc::new(Mutex::new(Vec::new()));
        let s = saved.clone();
        on_new_refresh_token(move |u, i, r| s.lock().push(format!("{u}/{i}/{r}")));

        // Dropbox: paged listing, an upload Dropbox renames, a download
        let d = drive(Kind::Dropbox, "dbx");
        let entries = d.read_dir("/").await.unwrap();
        assert_eq!(entries.iter().map(|e| (e.name.as_str(), e.is_dir, e.size)).collect::<Vec<_>>(), [("Books", true, 0), ("a.pdf", false, 3)]);
        assert_eq!(d.upload("/Books", "Año.pdf", b"pdf".to_vec()).await.unwrap(), "/Books/Año.pdf (1)");
        assert!(f.headers.lock()[0].is_ascii());
        assert_eq!(d.read_dir("/").await.map(|e| e.len()).unwrap(), 2, "the token is reused");
        assert_eq!(*f.refreshes.lock(), 1);
        assert_eq!(saved.lock().as_slice(), ["me/dbx/rotated"], "a rotated refresh token is saved");

        // Google Drive: ids in paths, a Google document offered as PDF, a name with a slash
        let g = drive(Kind::Google, "gd");
        let e = g.read_dir("/").await.unwrap();
        assert_eq!(e.iter().map(|e| (e.name.as_str(), e.key.as_deref().unwrap_or(""))).collect::<Vec<_>>(), [("Books", "F1"), ("Plan.pdf", "D1"), ("a_b.pdf", "P1")]);
        let Download::Bytes(b) = g.download("/D1/Plan.pdf").await.unwrap() else { panic!() };
        assert_eq!(b, b"exported");
        let Download::Bytes(b) = g.download("/P1/a_b.pdf").await.unwrap() else { panic!() };
        assert_eq!(b, b"pdf-bytes");
        assert_eq!(g.upload("/F1/Books", "Notes.pdf", b"x".to_vec()).await.unwrap(), "/NEW/Notes.pdf");
        assert!(g.read_dir("/'; drop/x").await.is_err(), "an id is checked before it goes into a query");

        // OneDrive: path addressing, a renamed upload
        let o = drive(Kind::OneDrive, "od");
        assert_eq!(o.read_dir("/").await.unwrap().len(), 2);
        assert_eq!(o.upload("/Books", "Notes.pdf", b"y".to_vec()).await.unwrap(), "/Books/Notes 1.pdf");
        assert!(f.files.lock().contains_key("Books/Notes.pdf:/content"));

        // without a refresh token and without a pasted one there is nothing to do
        let none = CloudDrive { refresh: String::new(), ..drive(Kind::Dropbox, "x") };
        assert!(none.read_dir("/").await.unwrap_err().to_string().contains("connect it again"));
        forget("me", "dbx");
    }
}
