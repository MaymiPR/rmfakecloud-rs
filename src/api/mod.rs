//! HTTP layer: router, shared state, authentication extractors and the embedded web ui.

mod device;
mod features;
// Forget this tablet unpairs as Unpair does, without telling the tablet
pub(crate) use features::unpair_here;
mod oauth;
pub(crate) mod ui;

use crate::auth::{self, UserClaims, WebUserClaims};
use crate::config::Config;
use crate::hub::Hub;
use crate::mqtt::Broker;
use crate::state::{CodeConnector, PasscodeStore, RoomManager};
use crate::storage::Storage;
use crate::util::sanitize_uid;
use axum::body::Body;
use axum::extract::{DefaultBodyLimit, FromRequestParts, State};
use axum::http::request::Parts;
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode, Uri};
use tower_http::compression::Predicate;
use axum::response::{IntoResponse, Response};
use axum::Json;
use futures::StreamExt;
use serde_json::json;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use crate::sync::Mutex;
use tokio::io::AsyncWriteExt;

/// Largest upload the tablet is told it may send.
pub const MAX_REQUEST_SIZE: usize = 7_000_000_000;
/// Limit for ordinary (json) request bodies, which are held in memory.
const SMALL_BODY: usize = 4 << 20;

/// Lifts the body limit for a route that takes documents or attachments.
pub fn big<T>(r: axum::routing::MethodRouter<T>) -> axum::routing::MethodRouter<T>
where
    T: Clone + Send + Sync + 'static,
{
    r.layer(DefaultBodyLimit::max(MAX_REQUEST_SIZE))
}
const COOKIE_NAME: &str = ".Authrmfakecloud";

pub struct App {
    pub cfg: Arc<Config>,
    pub st: Arc<Storage>,
    pub hub: Arc<Hub>,
    pub codes: CodeConnector,
    pub passcodes: PasscodeStore,
    pub rooms: Arc<RoomManager>,
    pub mqtt: Arc<Broker>,
    pub db: Arc<crate::db::Db>,
    pub events: Arc<crate::events::Events>,
    /// The optional S3 mirror of the sync data.
    pub s3: Option<Arc<crate::s3::S3>>,
    /// The optional copy of the whole data folder in that bucket.
    pub backup: Option<Arc<crate::s3_backup::Backup>>,
    /// With no users at all, the first login creates the admin.
    pub create_first_user: AtomicBool,
    /// The one-time code the first account is created with, printed in the log at the start.
    pub setup_code: String,
    pub obsidian: Arc<crate::obsidian::Manager>,
    pub paprika: Arc<crate::paprika::Manager>,
    /// The opt-in SSH links to tablets.
    pub links: Arc<crate::link::Links>,
    /// The package manager for the tablets' mods.
    pub mods: Arc<crate::mods::Manager>,
    /// Actions that wait until a tablet can take them.
    pub queue: Arc<crate::queue::Queue>,
    /// each tablet's run of its update plan
    pub update_runs: Arc<crate::queue::plan::Runs>,
    /// Failed sign-ins, by address and by account, for the limits on new tries.
    pub logins: ui::LoginLimits,
    /// The requests open at once from each client behind a trusted proxy.
    pub proxied: Mutex<std::collections::HashMap<std::net::IpAddr, usize>>,
}

pub type S = Arc<App>;

impl App {
    pub fn new(cfg: Arc<Config>) -> anyhow::Result<S> {
        let st = Arc::new(Storage::new(cfg.clone())?);
        crate::integrations::drop_retired(&st);
        let no_users = no_accounts(&cfg.data_dir.join(crate::storage::USER_DIR));
        let setup_code = new_setup_code();
        if no_users {
            // straight to stderr, so no log level hides it; once there is an account it is never written again
            eprintln!("No account yet: create the first one, the administrator, on the sign-in page with the setup code {setup_code}");
        }
        let db = Arc::new(crate::db::Db::open(&cfg.data_dir.join("rmfakecloud.db"))?);
        let events = crate::events::Events::new(db.clone(), std::env::var("RM_NATS_URL").ok());
        let (s3, backup) = match crate::s3::S3Config::from_env()? {
            Some(c) => {
                let passphrase = crate::s3_backup::passphrase_from_env()?;
                let scope = if passphrase.is_some() { "the whole data folder, encrypted" } else { "documents and profiles only (no RM_S3_PASSPHRASE)" };
                tracing::info!("S3 backup: {} bucket {}: {scope}", c.endpoint, c.bucket);
                let s3 = Arc::new(crate::s3::S3::new(c)?);
                let backup = Arc::new(crate::s3_backup::Backup::new(s3.clone(), cfg.data_dir.clone(), passphrase));
                let _ = st.mirror.set(crate::s3_backup::start(backup.clone()));
                (Some(s3), Some(backup))
            }
            None => (None, None),
        };
        // a provider that replaces refresh tokens as they are used (Microsoft): keep the newest in the profile
        let saver = st.clone();
        crate::integrations::cloud::on_new_refresh_token(move |uid, id, token| {
            let saved = saver.modify_user(uid, |u| {
                if let Some(i) = u.integrations.iter_mut().find(|i| i.id == id) {
                    i.refreshtoken = token.to_string();
                }
                Ok(())
            });
            if let Err(e) = saved {
                tracing::error!("cannot keep the new refresh token of {uid}: {e}");
            }
        });
        for kind in crate::integrations::cloud::Kind::all() {
            if crate::integrations::cloud::app(kind).is_some() {
                tracing::info!("{} accounts can be connected", kind.provider());
            }
        }
        let rooms = RoomManager::new();
        let key = cfg.jwt_secret_key.clone();
        let signed = st.clone();
        let mqtt = Broker::new(Box::new(move |token| validate_mqtt_token(token, &key, &signed)), rooms.clone(), cfg.ice_servers.clone());
        let hub = Hub::new();
        let obsidian = crate::obsidian::Manager::new(st.clone(), hub.clone(), db.clone());
        let paprika = crate::paprika::Manager::new(st.clone());
        crate::link::home::set_listed(cfg.home_networks.clone());
        let links = Arc::new(crate::link::Links::new(&cfg.data_dir));
        links.note_interrupted();
        // backups no account owns yet: a record that named an account gets its key; the rest go to the one account
        // a server with only one has, and otherwise wait for the administrator's `backups assign`
        let accounts = st.get_users().map(|u| u.into_iter().map(|u| u.id).collect::<Vec<_>>()).unwrap_or_default();
        let sole = match accounts.as_slice() {
            [only] => db.account_key(only).ok(),
            _ => None,
        };
        links.sweep_transfers();
        links.settle_backups(sole.as_deref(), |name, written| name_record_key(&st, &db, name, written));
        let mods = crate::mods::Manager::new(&cfg.data_dir, crate::mods::Manager::link_runner(links.clone()))?;
        // a queued package action runs only while who asked is still an administrator and the tablet still theirs
        let gate: crate::mods::Gate = {
            let (st, db, links) = (st.clone(), db.clone(), links.clone());
            Arc::new(move |by, device| {
                if !st.get_user(by).is_ok_and(|u| u.is_admin) {
                    return Some("the account that asked is no longer an administrator".into());
                }
                let paired = db.devices(by).unwrap_or_default().iter().any(|d| d["id"].as_str() == Some(device));
                if !paired || crate::link::unpaired(device) || !links.info(device).is_some_and(|i| i.linked) {
                    return Some("the tablet is no longer paired and linked to that account".into());
                }
                None
            })
        };
        let dispatcher: crate::mods::Dispatcher = {
            let links = links.clone();
            Arc::new(move |device| links.info(device).map_or(0, |i| i.dispatcher))
        };
        mods.set_checks(crate::mods::Checks { gate, dispatcher });
        let queue = crate::queue::Queue::kept_in(&cfg.data_dir, chrono::Utc::now())?;
        let app = Arc::new(App {
            cfg,
            st,
            hub,
            obsidian,
            paprika,
            links,
            mods,
            queue,
            update_runs: Arc::default(),
            proxied: Default::default(),
            codes: CodeConnector::default(),
            passcodes: PasscodeStore::default(),
            rooms,
            mqtt,
            db,
            events,
            s3,
            backup,
            create_first_user: AtomicBool::new(no_users),
            setup_code,
            logins: ui::LoginLimits::default(),
        });
        app.queue.start(Arc::new(crate::queue::api::AppBackend(Arc::downgrade(&app))));
        Ok(app)
    }
}

/// The key a backup record that held an account's name (written at `written`) belongs to: the account of that name
/// today, following a rename, only when it was made before the record. An account deleted and made again under the
/// name since gets nothing of it.
fn name_record_key(st: &Storage, db: &crate::db::Db, name: &str, written: std::time::SystemTime) -> Option<String> {
    let user = st.get_user(&st.current_uid(name)).ok()?;
    (std::time::SystemTime::from(user.created_at) < written).then(|| db.account_key(&user.id).ok()).flatten()
}

/// Whether the server has no account at all: no folder in `users/`, whether its profile parses or not. A folder that
/// cannot be read counts as accounts, so the first-account window never opens by mistake.
pub(crate) fn no_accounts(users: &std::path::Path) -> bool {
    match std::fs::read_dir(users) {
        Ok(entries) => !entries.flatten().any(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(true)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => true,
        Err(e) => {
            tracing::error!("cannot read {}: {e}; the first account can not be created from the sign-in page", users.display());
            false
        }
    }
}

/// A one-time code of 12 letters and digits without look-alikes, in three groups: ABCD-EFGH-JKLM.
fn new_setup_code() -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    let c: Vec<char> = (0..12).map(|_| ALPHABET[rand::random::<usize>() % ALPHABET.len()] as char).collect();
    format!("{}-{}-{}", c[..4].iter().collect::<String>(), c[4..8].iter().collect::<String>(), c[8..].iter().collect::<String>())
}

/// Whether a setup code as typed is the server's: case, spaces and dashes do not count; compared in constant time.
pub(crate) fn setup_code_matches(typed: &str, code: &str) -> bool {
    let norm = |s: &str| s.chars().filter(|c| c.is_ascii_alphanumeric()).map(|c| c.to_ascii_uppercase()).collect::<Vec<char>>();
    let (a, b) = (norm(typed), norm(code));
    a.len() == b.len() && !b.is_empty() && a.iter().zip(&b).fold(0u32, |d, (x, y)| d | (*x as u32 ^ *y as u32)) == 0
}

/// MQTT clients authenticate with either a device user token or the web ui token, by the same rule as the http
/// api: the account still exists, a device's token was not made before the device was unpaired, and a web session
/// was not ended by a password change. The account and the device (empty for the web ui).
fn validate_mqtt_token(token: &str, key: &[u8], st: &Storage) -> Option<(String, String)> {
    if token.is_empty() {
        return None;
    }
    // a web ui token parses as UserClaims too, with no profile: only a device token with its profile is one here,
    // anything else goes on to the web ui's check
    if let Some(c) = auth::parse::<UserClaims>(token, key).ok().filter(|c| !c.profile.user_id.is_empty() && c.version == auth::TOKEN_VERSION) {
        let uid = st.current_uid(&sanitize_uid(c.profile.user_id.trim_start_matches("auth0|")));
        // a token with no device can not be unpaired, so it is never taken
        if c.device_id.is_empty() {
            return None;
        }
        let user = st.get_user(&uid).ok()?;
        if user.is_device_token_revoked(&c.device_id, c.iat) {
            tracing::info!("MQTT: a token of the removed device {} is refused", c.device_id);
            return None;
        }
        return Some((uid, c.device_id));
    }
    match auth::parse::<WebUserClaims>(token, key) {
        Ok(c) if !c.user_id.is_empty() && c.aud.contains(auth::WEB_USAGE) => {
            let uid = st.current_uid(&sanitize_uid(&c.user_id));
            let user = st.get_user(&uid).ok()?;
            user.session_valid(c.iat).then_some((uid, String::new()))
        }
        _ => None,
    }
}

// ---- responses

pub fn status(code: StatusCode) -> Response {
    code.into_response()
}

pub fn bad_req(msg: impl std::fmt::Display) -> Response {
    (StatusCode::BAD_REQUEST, Json(json!({ "error": msg.to_string() }))).into_response()
}

pub fn err500(e: impl std::fmt::Display) -> Response {
    tracing::error!("{e}");
    StatusCode::INTERNAL_SERVER_ERROR.into_response()
}

/// Json body parsing with the Go server's failure mode: 400 and an error message.
pub fn parse_json<T: serde::de::DeserializeOwned>(body: &[u8]) -> Result<T, Response> {
    serde_json::from_slice(body).map_err(|e| {
        tracing::warn!("bad request body: {e}");
        bad_req(e)
    })
}

pub fn file_response(path: &Path, size: Option<u64>, content_type: &str) -> Response {
    let file = match std::fs::File::open(path) {
        Ok(f) => tokio::fs::File::from_std(f),
        Err(e) => return err500(e),
    };
    let mut resp = Response::new(Body::from_stream(tokio_util::io::ReaderStream::with_capacity(file, 1 << 16)));
    if let Ok(v) = HeaderValue::from_str(content_type) {
        resp.headers_mut().insert(header::CONTENT_TYPE, v);
    }
    if let Some(s) = size {
        resp.headers_mut().insert(header::CONTENT_LENGTH, HeaderValue::from(s));
    }
    resp
}

pub fn bytes_response(data: Vec<u8>, content_type: &str) -> Response {
    ([(header::CONTENT_TYPE, content_type.to_string())], data).into_response()
}

/// A temporary file that is removed when it goes out of scope: when its request ends, is refused, or is dropped half
/// way (a client that resets its HTTP/2 stream). What took the file away (stored, renamed) leaves nothing to remove.
pub struct TempFile(std::path::PathBuf);

impl TempFile {
    pub fn new(path: std::path::PathBuf) -> Self {
        TempFile(path)
    }
}

impl std::ops::Deref for TempFile {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.0
    }
}

impl AsRef<Path> for TempFile {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        match std::fs::remove_file(&self.0) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => tracing::warn!("a temporary file was not removed: {}: {e}", self.0.display()),
            _ => {}
        }
    }
}

/// Removes the temporary files of uploads and imports that a server stopped in the middle of (killed, or past its
/// shutdown wait) left in the accounts' blob folders; run at start, before anything listens. Returns how many.
pub fn sweep_temp_files(st: &Storage) -> usize {
    let mut removed = 0;
    for user in st.get_users().unwrap_or_default() {
        let Ok(dir) = st.blob_dir(&user.id) else { continue };
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for e in entries.flatten() {
            let left = e.file_name().to_string_lossy().starts_with(".tmp-") && e.file_type().is_ok_and(|t| t.is_file());
            if left && std::fs::remove_file(e.path()).is_ok() {
                removed += 1;
            }
        }
    }
    if removed > 0 {
        tracing::info!("removed {removed} temporary files that uploads left when the server stopped");
    }
    removed
}

/// The answer to an upload the size cap or the disk floor refuses: 413 over the cap, 507 below the floor.
pub fn no_room_status(e: &crate::storage::NoRoom) -> StatusCode {
    match e {
        crate::storage::NoRoom::DiskFull(_) => StatusCode::INSUFFICIENT_STORAGE,
        crate::storage::NoRoom::TooLarge(_) => StatusCode::PAYLOAD_TOO_LARGE,
    }
}

/// Streams a chunked upload into `path`, counted by `upload` (which may span several files of one request), so that
/// it stops at the size cap and at the disk floor, answered by `refused`; returns this file's size and crc32c. The
/// partial file is removed when it fails.
pub async fn receive_counted<St, E>(
    upload: &mut crate::storage::Upload<'_>,
    stream: St,
    path: &Path,
    refused: impl Fn(crate::storage::NoRoom) -> Response,
) -> Result<(u64, u32), Response>
where
    St: futures::Stream<Item = Result<axum::body::Bytes, E>>,
    E: std::fmt::Display,
{
    let res: Result<(u64, u32), Response> = async {
        let mut f = tokio::fs::File::create(path).await.map_err(err500)?;
        futures::pin_mut!(stream);
        let (mut n, mut crc) = (0u64, 0u32);
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(bad_req)?;
            upload.take(chunk.len() as u64).map_err(&refused)?;
            n += chunk.len() as u64;
            crc = crc32c::crc32c_append(crc, &chunk);
            f.write_all(&chunk).await.map_err(err500)?;
        }
        f.flush().await.map_err(err500)?;
        Ok((n, crc))
    }
    .await;
    if res.is_err() {
        let _ = tokio::fs::remove_file(path).await;
    }
    res
}

// ---- authentication

/// A tablet / app authenticated with a user token.
pub struct Device {
    pub uid: String,
    pub device_id: String,
    pub device_desc: String,
    pub sync15: bool,
}

impl FromRequestParts<S> for Device {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, app: &S) -> Result<Self, Response> {
        let unauthorized = || (StatusCode::UNAUTHORIZED, "Unauthorized").into_response();
        let token = auth::bearer(&parts.headers).map_err(|_| unauthorized())?;
        let claims: UserClaims = auth::parse(&token, &app.cfg.jwt_secret_key).map_err(|e| {
            tracing::warn!("[auth-middleware] token parsing: {e}");
            unauthorized()
        })?;
        // a token with no device can not be unpaired, so it is never taken
        if claims.profile.user_id.is_empty() || claims.device_id.is_empty() || claims.version != auth::TOKEN_VERSION {
            return Err(unauthorized());
        }
        let agent = parts.headers.get(header::USER_AGENT).and_then(|v| v.to_str().ok()).unwrap_or("");
        if needs_new_sign_in(crate::search::handwriting_enabled(&app.cfg), agent, &claims.scopes) {
            // the tablet keeps its token until it is refused, and only then asks for a new one
            tracing::info!("the reMarkable's sign-in is older than handwriting search: asking it to sign in again");
            return Err(unauthorized());
        }
        let sync15 = claims.scopes.split_whitespace().any(|s| s == auth::SYNC_NEW || s == auth::SYNC_NEW_LIMITED);
        // the account's profile is read on every tablet request: off the async workers
        let uid = crate::sync::off_worker(|| {
            // the account may have been renamed since the token was signed
            let uid = app.st.current_uid(&sanitize_uid(claims.profile.user_id.trim_start_matches("auth0|")));
            // the account still exists, and the device was not removed after this token was issued
            let Ok(user) = app.st.get_user(&uid) else { return Err(unauthorized()) };
            if user.is_device_token_revoked(&claims.device_id, claims.iat) {
                tracing::info!("a token of the removed device {} is refused", claims.device_id);
                return Err(unauthorized());
            }
            seen(app, &uid, &claims.device_id, &claims.device_desc);
            Ok(uid)
        })?;
        Ok(Device { uid, device_id: claims.device_id, device_desc: claims.device_desc, sync15 })
    }
}

/// Records that a device used the sync api, at most once a minute for each device, so the Devices page shows when
/// it was last active and not only when it last renewed its token (every few hours). It never adds a device.
fn seen(app: &S, uid: &str, device_id: &str, desc: &str) {
    static LAST: std::sync::LazyLock<crate::sync::Mutex<std::collections::HashMap<String, std::time::Instant>>> = std::sync::LazyLock::new(Default::default);
    if device_id.is_empty() {
        return;
    }
    let key = format!("{uid}/{device_id}");
    {
        let mut last = LAST.lock();
        if last.get(&key).is_some_and(|t| t.elapsed() < std::time::Duration::from_secs(60)) {
            return;
        }
        last.insert(key, std::time::Instant::now());
    }
    let _ = app.db.device_active(uid, device_id, desc);
}

/// A reMarkable whose token was signed before handwriting search was turned on lacks the scope that turns on its
/// search: it is refused once, so it asks for a new token (other clients are left alone).
fn needs_new_sign_in(search_on: bool, agent: &str, scopes: &str) -> bool {
    search_on && agent.starts_with("xochitl/") && !scopes.split_whitespace().any(|s| s == "hws")
}

/// A browser session of the web ui.
pub struct Web {
    pub uid: String,
    pub browser_id: String,
    pub admin: bool,
    pub sync15: bool,
}

fn cookie(headers: &HeaderMap, name: &str) -> Option<String> {
    headers.get_all(header::COOKIE).iter().filter_map(|v| v.to_str().ok()).flat_map(|v| v.split(';')).find_map(|kv| {
        let (k, v) = kv.trim().split_once('=')?;
        (k == name).then(|| v.to_string())
    })
}

impl FromRequestParts<S> for Web {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, app: &S) -> Result<Self, Response> {
        let unauthorized = || (StatusCode::UNAUTHORIZED, Json(json!({"error": "missing or incorrect token"}))).into_response();
        let token = match cookie(&parts.headers, COOKIE_NAME) {
            Some(t) => t,
            None => auth::bearer(&parts.headers).map_err(|_| unauthorized())?,
        };
        let claims: WebUserClaims = auth::parse(&token, &app.cfg.jwt_secret_key).map_err(|e| {
            tracing::warn!("[ui-authmiddleware] token verification, {e}");
            unauthorized()
        })?;
        if !claims.aud.contains(auth::WEB_USAGE) {
            return Err(unauthorized());
        }
        // the account as it is now: removed, signed out by a password change or no longer an administrator is
        // seen at the next request, not when the token ends
        let uid = app.st.current_uid(&sanitize_uid(&claims.user_id));
        let Ok(user) = app.st.get_user(&uid) else { return Err(unauthorized()) };
        if !user.session_valid(claims.iat) {
            return Err(unauthorized());
        }
        Ok(Web { uid, browser_id: claims.browser_id, admin: user.is_admin, sync15: user.sync15 })
    }
}

/// A web session with the admin role.
pub struct Admin(pub Web);

impl FromRequestParts<S> for Admin {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, app: &S) -> Result<Self, Response> {
        let web = Web::from_request_parts(parts, app).await?;
        if !web.admin {
            return Err(status(StatusCode::FORBIDDEN));
        }
        Ok(Admin(web))
    }
}

// ---- embedded web ui

#[derive(rust_embed::RustEmbed)]
#[folder = "ui/dist/"]
#[allow_missing = true]
struct UiAssets;

fn asset(path: &str) -> Response {
    match UiAssets::get(path) {
        Some(f) => {
            let mime = match path.rsplit('.').next().unwrap_or("") {
                "html" => "text/html; charset=utf-8",
                "js" | "mjs" => "text/javascript; charset=utf-8",
                "css" => "text/css; charset=utf-8",
                "json" | "map" => "application/json",
                "svg" => "image/svg+xml",
                "png" => "image/png",
                "ico" => "image/x-icon",
                "jpg" | "jpeg" => "image/jpeg",
                "woff" => "font/woff",
                "woff2" => "font/woff2",
                "ttf" => "font/ttf",
                "wasm" => "application/wasm",
                "txt" => "text/plain; charset=utf-8",
                _ => "application/octet-stream",
            };
            // vite fingerprints everything below /assets, the entry page must always be fresh
            let cache = if path.starts_with("assets/") { "public, max-age=31536000, immutable" } else { "no-cache" };
            ([(header::CONTENT_TYPE, mime), (header::CACHE_CONTROL, cache)], f.data.into_owned()).into_response()
        }
        None => status(StatusCode::NOT_FOUND),
    }
}

async fn fallback(method: Method, uri: Uri, headers: axum::http::HeaderMap) -> Response {
    let path = uri.path();
    // the reMarkable's integrations API (/integrations/<kind> is a page of the web ui): what it asks for and this
    // server does not serve is logged as a warning, when it comes with a token as the reMarkable's requests do
    if path.starts_with("/integrations/v1/") || path.starts_with("/integrations/v2/") {
        if headers.contains_key(header::AUTHORIZATION) {
            let ua = headers.get(header::USER_AGENT).and_then(|v| v.to_str().ok()).unwrap_or("");
            tracing::warn!("the reMarkable ({ua}) asked for {method} {path}, which this server does not serve");
        }
        return status(StatusCode::NOT_FOUND);
    }
    if method != Method::GET || path.starts_with("/api") || path.starts_with("/ui/api") {
        // the tablet asking for something new (a feature of a newer software version): logged, so a device test shows it
        if !path.starts_with("/ui/") {
            tracing::info!("not known to this server: {method} {path}");
        }
        return status(StatusCode::NOT_FOUND);
    }
    if let Some(p) = path.strip_prefix("/assets/") {
        return asset(&format!("assets/{p}"));
    }
    match path {
        // files next to index.html (favicon, robots.txt)
        p if p.len() > 1 && !p.ends_with(".html") && UiAssets::get(&p[1..]).is_some() => asset(&p[1..]),
        // the react router owns every other path
        _ => match UiAssets::get("index.html") {
            Some(_) => asset("index.html"),
            None => (StatusCode::OK, [(header::CONTENT_TYPE, "text/html; charset=utf-8")], "<html><body>rmfakecloud: the web ui was not built into this binary (run `pnpm build` in ui/)</body></html>").into_response(),
        },
    }
}

/// The commit the program was built from, when the build said (the published images do).
pub const REVISION: Option<&str> = option_env!("RM_REVISION");
/// "edge" for an image built from main between releases; none for a release.
const CHANNEL: Option<&str> = option_env!("RM_CHANNEL");
/// When the commit it was built from was made (RFC 3339).
const BUILT: Option<&str> = option_env!("RM_BUILT");

/// What runs: shown in the web ui's sidebar.
async fn version() -> Json<serde_json::Value> {
    let set = |v: Option<&'static str>| v.filter(|r| !r.is_empty());
    Json(json!({"name": "rmfakecloud-rs", "version": env!("CARGO_PKG_VERSION"), "revision": set(REVISION), "channel": set(CHANNEL), "built": set(BUILT)}))
}

/// The S3 backup's state, for the server page: off, or what it copies and how its last pass went.
async fn backup_status(State(app): State<S>, _: Admin) -> Json<serde_json::Value> {
    Json(match &app.backup {
        None => json!({"scope": "off"}),
        Some(b) => serde_json::to_value(b.status()).unwrap_or_default(),
    })
}

async fn health(State(app): State<S>) -> String {
    let unread = crate::kept::problems().len();
    match unread {
        0 => format!("Working, {} clients", app.hub.client_count()),
        n => format!("Working, {} clients; {n} kept files could not be read (see Needs you)", app.hub.client_count()),
    }
}

/// A request's path as the log shows it: a sync 1.0 storage path carries its token, which is left out.
fn logged_path(path: &str) -> String {
    match path.strip_prefix("/storage/") {
        Some(rest) if !rest.is_empty() => "/storage/<redacted>".to_string(),
        _ => path.to_string(),
    }
}

/// One log line per request: failures always, everything with LOGLEVEL=debug.
/// Only the path is logged; query strings carry signatures, and a storage path its token.
async fn access_log(req: axum::extract::Request, next: axum::middleware::Next) -> Response {
    crate::logging::REQUEST.scope(crate::logging::request_id(), logged(req, next)).await
}

async fn logged(req: axum::extract::Request, next: axum::middleware::Next) -> Response {
    let method = req.method().clone();
    let path = logged_path(req.uri().path());
    let agent = req.headers().get(header::USER_AGENT).and_then(|v| v.to_str().ok()).unwrap_or("-").chars().take(60).collect::<String>();
    let started = std::time::Instant::now();
    let resp = next.run(req).await;
    let (code, ms) = (resp.status().as_u16(), started.elapsed().as_millis());
    // the screen share page asks for a room every two seconds; "none yet" is its normal answer
    let expected = code == 404 && path == "/ui/api/screenshare/room";
    // open pages ask for passcode resets every few seconds; that would crowd everything else out of the log
    let poll = code < 400 && path == "/ui/api/passcode/resets";
    if code >= 400 && !expected {
        tracing::warn!("{code} {method} {path} ({ms}ms) agent: {agent}");
    } else if !poll {
        tracing::debug!("{code} {method} {path} ({ms}ms) agent: {agent}");
    }
    resp
}

/// Whether a request that changes something comes from this server's own page. A browser request signed in by the
/// cookie alone (no Authorization header) to `/ui/api/` must name this server as its Origin when it names one, and
/// carry JSON or the web ui's own header, which a page of another site cannot send without asking first. The forwarded
/// host counts only when the request came from a trusted proxy (`from_proxy`).
pub(crate) fn from_own_page(method: &Method, path: &str, headers: &HeaderMap, cloud_host: &str, from_proxy: bool) -> bool {
    if matches!(*method, Method::GET | Method::HEAD | Method::OPTIONS) || !path.starts_with("/ui/api/") || headers.contains_key(header::AUTHORIZATION) {
        return true;
    }
    let value = |name: &str| headers.get(name).and_then(|v| v.to_str().ok()).map(str::trim).filter(|v| !v.is_empty());
    if let Some(origin) = headers.get(header::ORIGIN) {
        let Some(origin) = origin.to_str().ok().and_then(|o| o.split_once("://")).map(|(_, h)| h.trim_end_matches('/').to_ascii_lowercase()) else {
            return false;
        };
        // the address the browser used: as the proxy passed it on, as it reached this server, or the configured one
        let forwarded = value("x-forwarded-host").filter(|_| from_proxy).map(|h| h.split(',').next().unwrap_or("").trim().to_string());
        let ours = [value("host").map(str::to_string), forwarded, Some(cloud_host.to_string())];
        if !ours.iter().flatten().any(|h| h.eq_ignore_ascii_case(&origin)) {
            return false;
        }
    }
    value("content-type").is_some_and(|t| t.to_ascii_lowercase().starts_with("application/json")) || headers.contains_key(UI_HEADER)
}

/// The header the web ui puts on its own requests (`ui/src/index.jsx`).
pub const UI_HEADER: &str = "x-rm-request";

/// The policy of the web ui's page: its own scripts only, never framed, and the one other place it reads (the pinned
/// rmObsidian file on GitHub).
const PAGE_POLICY: &str = "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob: https:; font-src 'self' data:; connect-src 'self' https://raw.githubusercontent.com; worker-src 'self' blob:; frame-src 'self' blob:; media-src 'self' blob:; object-src 'none'; base-uri 'self'; form-action 'self'; frame-ancestors 'none'";

/// Requests that change something come from this server's own page; every answer says not to guess its type and not
/// to be framed, and the page gets its content policy.
async fn request_origin(State(app): State<S>, req: axum::extract::Request, next: axum::middleware::Next) -> Response {
    let peer = req.extensions().get::<axum::extract::ConnectInfo<std::net::SocketAddr>>().map(|c| c.0.ip());
    let from_proxy = peer.is_some_and(|p| app.cfg.is_trusted_proxy(p));
    if !from_own_page(req.method(), req.uri().path(), req.headers(), &app.cfg.cloud_host, from_proxy) {
        tracing::warn!("{} {} refused: it did not come from this server's page", req.method(), req.uri().path());
        return (StatusCode::FORBIDDEN, Json(json!({ "error": "the request did not come from this server's page" }))).into_response();
    }
    let mut resp = next.run(req).await;
    let h = resp.headers_mut();
    h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    h.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    if h.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).is_some_and(|t| t.starts_with("text/html")) {
        h.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static(PAGE_POLICY));
    }
    resp
}

/// One open request of a client behind a trusted proxy; given back when it ends.
struct ProxiedRequest(S, std::net::IpAddr);

impl Drop for ProxiedRequest {
    fn drop(&mut self) {
        let mut open = self.0.proxied.lock();
        if let Some(n) = open.get_mut(&self.1) {
            *n -= 1;
            if *n == 0 {
                open.remove(&self.1);
            }
        }
    }
}

/// A trusted proxy's connections count toward the listener's cap only, so each client behind it has a cap of its own
/// here, on the requests it has open at once (`RM_MAX_CONNECTIONS_PER_ADDRESS`), by its forwarded address. A request
/// past it is answered 429.
async fn per_proxied_client(State(app): State<S>, req: axum::extract::Request, next: axum::middleware::Next) -> Response {
    let Some(peer) = req.extensions().get::<axum::extract::ConnectInfo<std::net::SocketAddr>>().map(|c| c.0) else { return next.run(req).await };
    if !app.cfg.is_trusted_proxy(peer.ip()) {
        return next.run(req).await;
    }
    // an IPv6 client counts by its /64, as on the listener
    let client = crate::listen::address_key(ui::client_ip(&app, &peer, req.headers()).parse().unwrap_or(peer.ip()));
    {
        let mut open = app.proxied.lock();
        let n = open.entry(client).or_insert(0);
        if *n >= app.cfg.max_connections_per_address {
            drop(open);
            tracing::debug!("{client} behind the proxy has RM_MAX_CONNECTIONS_PER_ADDRESS requests open; one more is refused");
            return (StatusCode::TOO_MANY_REQUESTS, [(header::RETRY_AFTER, "5")], Json(json!({"error": "too many requests at once from this address"}))).into_response();
        }
        *n += 1;
    }
    let _open = ProxiedRequest(app.clone(), client);
    next.run(req).await
}

pub fn router(app: S) -> axum::Router {
    router_with(app, axum::Router::new())
}

/// A request whose handler panicked: answered 500, and the connection and every other request go on. The panic is in
/// the log already ([`crate::supervise::log_panics`]).
fn panicked(_: Box<dyn std::any::Any + Send + 'static>) -> Response {
    (StatusCode::INTERNAL_SERVER_ERROR, "Internal Server Error").into_response()
}

/// The router, with `extra` routes beside the server's own (the tests' routes).
fn router_with(app: S, extra: axum::Router<S>) -> axum::Router {
    let guard = axum::middleware::from_fn_with_state(app.clone(), request_origin);
    let per_client = axum::middleware::from_fn_with_state(app.clone(), per_proxied_client);
    axum::Router::new()
        .route("/health", axum::routing::get(health))
        .route("/ui/api/version", axum::routing::get(version))
        .route("/ui/api/admin/backup", axum::routing::get(backup_status))
        .merge(device::routes())
        .merge(ui::routes())
        .merge(features::routes())
        .merge(oauth::routes())
        .merge(crate::obsidian::routes())
        .merge(crate::paprika::routes())
        .merge(crate::mods::routes())
        .merge(crate::smb::routes())
        .merge(crate::tablet::routes())
        .merge(crate::link::api::routes())
        .merge(crate::queue::api::routes())
        .merge(crate::updates::routes())
        .merge(crate::needs::routes())
        .merge(crate::health::routes())
        .merge(crate::find::routes())
        .merge(extra)
        .fallback(fallback)
        .layer(DefaultBodyLimit::max(SMALL_BODY))
        // gzip for pages, scripts and json; document and blob downloads (octet-stream), PDFs (compressed already, and
        // sent in byte ranges, which need their length) and event streams are left alone
        .layer(tower_http::compression::CompressionLayer::new().compress_when(
            tower_http::compression::DefaultPredicate::new()
                .and(tower_http::compression::predicate::NotForContentType::const_new("application/octet-stream"))
                .and(tower_http::compression::predicate::NotForContentType::const_new("application/pdf")),
        ))
        .layer(guard)
        .layer(per_client)
        .layer(tower_http::catch_panic::CatchPanicLayer::custom(panicked))
        .layer(axum::middleware::from_fn(access_log))
        .with_state(app)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A handler that panics while it holds a lock every request shares is answered 500; the server goes on serving,
    /// and the lock is taken again by the next request instead of failing it.
    #[tokio::test]
    async fn a_panicking_handler_leaves_the_server_serving() {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = crate::config::Config::for_tests();
        cfg.data_dir = dir.path().to_path_buf();
        let app = App::new(Arc::new(cfg)).unwrap();
        let panics = axum::Router::new().route(
            "/test/panic",
            axum::routing::get(|State(app): State<S>| async move {
                let _held = app.proxied.lock();
                panic!("a handler that panics with a shared lock held");
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let router = router_with(app.clone(), panics).into_make_service_with_connect_info::<std::net::SocketAddr>();
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        let http = reqwest::Client::new();
        for _ in 0..2 {
            assert_eq!(http.get(format!("{base}/test/panic")).send().await.unwrap().status(), 500);
        }
        let health = http.get(format!("{base}/health")).send().await.unwrap();
        assert_eq!(health.status(), 200);
        assert!(health.text().await.unwrap().starts_with("Working"));
        assert!(app.proxied.lock().is_empty(), "the lock the panic held is taken again as it was");
    }

    /// A backup record by name belongs to the account of that name only when it was made before the record: a
    /// renamed account keeps it, an account deleted and made again under the name since gets nothing.
    #[test]
    fn a_name_record_goes_only_to_an_account_older_than_it() {
        let (_d, st) = crate::storage::testutil::storage();
        let db = crate::db::Db::memory();
        let at = |s: &str| std::time::SystemTime::from(chrono::DateTime::parse_from_rfc3339(s).unwrap());
        let mut alice = crate::user::User::new("alice", "pw").unwrap();
        alice.created_at = chrono::DateTime::parse_from_rfc3339("2026-12-01T00:00:00Z").unwrap();
        st.update_user(&alice).unwrap();
        let key = db.account_key("alice").unwrap();
        assert_eq!(name_record_key(&st, &db, "alice", at("2026-12-18T10:00:00Z")), Some(key.clone()));
        assert_eq!(name_record_key(&st, &db, "alice", at("2026-11-30T00:00:00Z")), None, "a record older than the account");
        // renamed since: the record follows it
        st.rename_user("alice", "carol").unwrap();
        db.rename_user("alice", "carol").unwrap();
        assert_eq!(name_record_key(&st, &db, "alice", at("2026-12-18T10:00:00Z")), Some(key.clone()));
        // deleted, and made again under the name after the record
        st.remove_user("carol").unwrap();
        db.remove_user("carol").unwrap();
        assert_eq!(name_record_key(&st, &db, "dave", at("2026-12-18T10:00:00Z")), None, "no such account");
        let mut again = crate::user::User::new("bob", "pw").unwrap();
        again.created_at = chrono::DateTime::parse_from_rfc3339("2026-12-18T11:00:00Z").unwrap();
        st.update_user(&again).unwrap();
        assert_eq!(name_record_key(&st, &db, "bob", at("2026-12-18T10:00:00Z")), None, "made after the record");
    }

    fn hm(pairs: &[(&str, &str)]) -> HeaderMap {
        let mut h = HeaderMap::new();
        for (k, v) in pairs {
            h.insert(axum::http::HeaderName::from_bytes(k.as_bytes()).unwrap(), HeaderValue::from_str(v).unwrap());
        }
        h
    }

    #[test]
    fn a_change_comes_from_the_own_page() {
        let own = |m: Method, path: &str, h: &[(&str, &str)]| from_own_page(&m, path, &hm(h), "cloud.example.com", false);
        let proxied = |m: Method, path: &str, h: &[(&str, &str)]| from_own_page(&m, path, &hm(h), "cloud.example.com", true);
        let json = ("content-type", "application/json");
        // reads, other paths and token-carrying clients are not judged
        assert!(own(Method::GET, "/ui/api/users", &[]));
        assert!(own(Method::POST, "/sync/v3/root", &[("content-type", "text/plain")]));
        assert!(own(Method::POST, "/ui/api/users", &[("authorization", "Bearer x"), ("content-type", "text/plain")]));
        // a form or text post, as another site's page can send it, is refused
        assert!(!own(Method::POST, "/ui/api/users", &[("content-type", "text/plain")]));
        assert!(!own(Method::POST, "/ui/api/users", &[("content-type", "multipart/form-data; boundary=x")]));
        assert!(!own(Method::DELETE, "/ui/api/users/a", &[]));
        // JSON or the page's own header passes, from this server's address
        assert!(own(Method::POST, "/ui/api/users", &[json]));
        assert!(own(Method::PUT, "/ui/api/tablets/d/files", &[("x-rm-request", "web"), ("content-type", "application/octet-stream")]));
        assert!(own(Method::POST, "/ui/api/users", &[json, ("origin", "https://cloud.example.com"), ("host", "localhost:3000")]));
        assert!(own(Method::POST, "/ui/api/users", &[json, ("origin", "http://pi.local:3000"), ("host", "pi.local:3000")]));
        // the forwarded host counts from a trusted proxy only
        assert!(proxied(Method::POST, "/ui/api/users", &[json, ("origin", "https://rm.example.org"), ("x-forwarded-host", "rm.example.org")]));
        assert!(!own(Method::POST, "/ui/api/users", &[json, ("origin", "https://rm.example.org"), ("x-forwarded-host", "rm.example.org"), ("host", "localhost:3000")]));
        // another origin on the same host or the parent domain is refused, JSON or not
        assert!(!own(Method::POST, "/ui/api/users", &[json, ("origin", "http://pi.local:8080"), ("host", "pi.local:3000")]));
        assert!(!own(Method::POST, "/ui/api/users", &[("x-rm-request", "web"), ("origin", "https://other.example.com"), ("host", "cloud.example.com")]));
        assert!(!own(Method::POST, "/ui/api/users", &[json, ("origin", "null")]));
    }

    /// Through the router: a foreign request is refused before anything runs, every answer carries the headers, and
    /// the page its content policy.
    #[tokio::test]
    async fn the_router_guards_changes_and_sets_the_headers() {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = crate::config::Config::for_tests();
        cfg.data_dir = dir.path().to_path_buf();
        let app = App::new(Arc::new(cfg)).unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let router = router(app).into_make_service_with_connect_info::<std::net::SocketAddr>();
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        let http = reqwest::Client::new();
        let r = http.post(format!("{base}/ui/api/users")).header("content-type", "text/plain").body("{}").send().await.unwrap();
        assert_eq!(r.status(), 403);
        let r = http.post(format!("{base}/ui/api/users")).header("origin", "http://evil.example.net").json(&json!({})).send().await.unwrap();
        assert_eq!(r.status(), 403);
        let r = http.post(format!("{base}/ui/api/users")).json(&json!({})).send().await.unwrap();
        assert_eq!(r.status(), 401, "the page's own kind of request reaches the sign-in check");
        assert_eq!(r.headers()["x-content-type-options"], "nosniff");
        assert_eq!(r.headers()["x-frame-options"], "DENY");
        let page = http.get(format!("{base}/documents")).send().await.unwrap();
        let policy = page.headers()["content-security-policy"].to_str().unwrap().to_string();
        assert!(policy.contains("frame-ancestors 'none'") && policy.contains("script-src 'self'"), "{policy}");
        // a forwarded host from a peer that is not a trusted proxy does not make another origin this server's
        let forwarded = |base: String| http.post(format!("{base}/ui/api/users")).header("origin", "https://rm.example.org").header("x-forwarded-host", "rm.example.org").json(&json!({})).send();
        assert_eq!(forwarded(base).await.unwrap().status(), 403);
        let mut cfg = crate::config::Config::for_tests();
        cfg.data_dir = dir.path().join("behind-proxy");
        cfg.trust_proxy = true;
        cfg.trusted_proxies = vec![("127.0.0.1".parse().unwrap(), 32)];
        let app = App::new(Arc::new(cfg)).unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let proxied = format!("http://{}", listener.local_addr().unwrap());
        let behind = super::router(app).into_make_service_with_connect_info::<std::net::SocketAddr>();
        tokio::spawn(async move { axum::serve(listener, behind).await.unwrap() });
        assert_eq!(forwarded(proxied).await.unwrap().status(), 401, "from a trusted proxy it counts");
    }

    /// What a stopped upload left is removed at start; the account's other files stay.
    #[test]
    fn leftover_temporary_files_are_swept() {
        let (_dir, st) = crate::storage::testutil::storage();
        st.register_user(&crate::user::User::new("u", "a-test-password").unwrap()).unwrap();
        let blobs = st.blob_dir("u").unwrap();
        std::fs::create_dir_all(&blobs).unwrap();
        std::fs::write(blobs.join(".tmp-0f0e0d0c"), b"half").unwrap();
        let tmp = st.temp_path("u").unwrap();
        std::fs::write(&tmp, b"half").unwrap();
        std::fs::write(blobs.join("abcdef"), b"kept").unwrap();
        assert_eq!(sweep_temp_files(&st), 2);
        assert!(!tmp.exists() && blobs.join("abcdef").exists());
        assert_eq!(sweep_temp_files(&st), 0);
    }

    /// Behind a trusted proxy each client has its own cap on the requests it has open; another client is not held up.
    #[tokio::test]
    async fn a_client_behind_the_proxy_has_a_cap_of_its_own() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = crate::config::Config::for_tests();
        cfg.data_dir = dir.path().to_path_buf();
        cfg.trust_proxy = true;
        cfg.trusted_proxies = vec![("127.0.0.1".parse().unwrap(), 32)];
        cfg.max_connections_per_address = 2;
        let app = App::new(Arc::new(cfg)).unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let svc = router(app.clone()).into_make_service_with_connect_info::<std::net::SocketAddr>();
        tokio::spawn(async move { axum::serve(listener, svc).await.unwrap() });
        let token = reqwest::Client::new().post(format!("http://{addr}/ui/api/login")).json(&json!({"email": "owner", "password": "a-test-password"})).send().await.unwrap().text().await.unwrap();
        // two uploads from one client that stay open, their bodies half sent
        let mut open = Vec::new();
        for _ in 0..2 {
            let mut c = tokio::net::TcpStream::connect(addr).await.unwrap();
            let head = format!("POST /ui/api/documents/upload HTTP/1.1\r\nHost: localhost\r\nX-Forwarded-For: 198.51.100.1\r\nAuthorization: Bearer {token}\r\nContent-Type: multipart/form-data; boundary=b\r\nContent-Length: 100000\r\n\r\n--b\r\n");
            c.write_all(head.as_bytes()).await.unwrap();
            open.push(c);
        }
        for _ in 0..100 {
            if app.proxied.lock().values().sum::<usize>() == 2 {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        let health = |client: &'static str| async move {
            let mut c = tokio::net::TcpStream::connect(addr).await.unwrap();
            c.write_all(format!("GET /health HTTP/1.1\r\nHost: localhost\r\nX-Forwarded-For: {client}\r\nConnection: close\r\n\r\n").as_bytes()).await.unwrap();
            let mut answer = Vec::new();
            c.read_to_end(&mut answer).await.unwrap();
            String::from_utf8_lossy(&answer).split_whitespace().nth(1).unwrap_or("").to_string()
        };
        assert_eq!(health("198.51.100.1").await, "429", "the third request at once from that client");
        assert_eq!(health("198.51.100.2").await, "200", "another client behind the proxy");
        drop(open);
        for _ in 0..100 {
            if app.proxied.lock().is_empty() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        assert_eq!(health("198.51.100.1").await, "200", "its requests ended, the client is let in again");
    }

    #[test]
    fn a_storage_token_is_not_logged() {
        assert_eq!(logged_path("/storage/eyJhbGciOi.secret.part"), "/storage/<redacted>");
        assert_eq!(logged_path("/storage/"), "/storage/");
        assert_eq!(logged_path("/sync/v3/root"), "/sync/v3/root");
        assert_eq!(logged_path("/ui/api/screenshare/room"), "/ui/api/screenshare/room");
    }

    #[test]
    fn an_old_tablet_token_is_renewed_for_search() {
        assert!(needs_new_sign_in(true, "xochitl/3.29.1.0 (codex 6.0.112)", "intgr screenshare sync:tortoise"));
        assert!(!needs_new_sign_in(true, "xochitl/3.29.1.0", "intgr hws sync:tortoise"));
        assert!(!needs_new_sign_in(false, "xochitl/3.29.1.0", "intgr"), "nothing changes with search off");
        assert!(!needs_new_sign_in(true, "rmapi", "intgr"), "other clients keep their tokens");
    }
}
