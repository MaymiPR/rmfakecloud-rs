//! Backend of the web ui (`/ui/api`): login, documents, users, integrations, pairing codes, screenshare.

use super::device::{download_response, DirectMessage};
use super::{bad_req, big, bytes_response, err500, file_response, parse_json, status, Admin, Web, COOKIE_NAME, S};
use crate::auth::{self, Audience, WebUserClaims};
use crate::hub::{DocumentNotification, DOC_ADDED, DOC_DELETED};
use crate::integrations;
use crate::storage::docs15::chain_end;
use crate::storage::tree::{self, DocumentExists, HashTree};
use crate::storage::Document;
use crate::user::{IntegrationConfig, User};
use crate::util::{rfc3339nano, sanitize};
use axum::body::Bytes;
use axum::extract::{ConnectInfo, Multipart, Path, Query, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, head, post};
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::atomic::Ordering;
use std::time::Duration;

const WEB_DEVICE: &str = "web";
const TRASH_ID: &str = "trash";
/// What the web ui calls the top level, which the metadata spells "".
const TOP_ID: &str = crate::storage::docs15::OLD_TOP;

/// A parent as the web ui sends it, as the metadata spells it: the top level is "".
fn parent_id(p: &str) -> &str {
    if p == TOP_ID { "" } else { p }
}

pub fn routes() -> Router<S> {
    Router::new()
        .route("/ui/api/register", post(register))
        .route("/ui/api/login", post(login))
        .route("/ui/api/setup", get(setup))
        .route("/ui/api/logout", get(logout))
        .route("/ui/api/", head(|_: Web| async { StatusCode::OK }))
        .route("/ui/api/sync", get(sync))
        .route("/ui/api/newcode", get(new_code))
        .route("/ui/api/passcode/resets", get(list_passcode_resets))
        .route("/ui/api/passcode/resets/{uuid}/approve", post(approve_passcode_reset))
        .route("/ui/api/passcode/resets/{uuid}", delete(dismiss_passcode_reset))
        .route("/ui/api/profile", post(change_password))
        .route("/ui/api/documents", get(list_documents).put(update_document))
        .route("/ui/api/documents/upload", big(post(create_document)))
        .route("/ui/api/documents/{docid}", get(get_document).delete(delete_document).patch(rename_document))
        .route("/ui/api/documents/{docid}/parent", axum::routing::patch(move_document))
        .route("/ui/api/documents/{docid}/thumbnail", get(document_thumbnail))
        .route("/ui/api/documents/{docid}/file", get(document_file))
        .route("/ui/api/trash/empty", post(empty_trash))
        .route("/ui/api/documents/{docid}/metadata", get(|_: Web| async { Json("TODO") }))
        .route("/ui/api/folders", post(create_folder))
        .route("/ui/api/integrations", get(list_integrations).post(create_integration))
        .route("/ui/api/integrations/{intid}", get(get_integration).put(update_integration).delete(delete_integration))
        .route("/ui/api/integrations/{intid}/explore/{*path}", get(explore_integration))
        .route("/ui/api/integrations/{intid}/metadata/{*path}", get(metadata_integration))
        .route("/ui/api/integrations/{intid}/download/{*path}", get(download_integration))
        .route("/ui/api/screenshare/room", get(screenshare_join_active))
        .route("/ui/api/screenshare/room/{room}", get(screenshare_get_room).delete(screenshare_delete_room))
        .route("/ui/api/screenshare/offer", get(screenshare_get_offer))
        .route("/ui/api/screenshare/room/{room}/answer", post(screenshare_send_answer))
        .route("/ui/api/users", get(get_users).put(update_user).post(create_user))
        .route("/ui/api/users/{userid}", get(get_user).delete(delete_user))
}

/// Failed sign-ins in the last window, by address and by account. An address gets 10 tries in 15 minutes; an account
/// 50 from all addresses together, which slows guessing from many places without letting one place lock its owner
/// out. A good sign-in clears the account's count and its address's.
#[derive(Default)]
pub struct LoginLimits {
    failed: std::sync::Mutex<HashMap<String, (u32, std::time::Instant)>>,
}

const LOGIN_WINDOW: std::time::Duration = std::time::Duration::from_secs(15 * 60);
const TRIES_PER_ADDRESS: u32 = 10;
const TRIES_PER_ACCOUNT: u32 = 50;

impl LoginLimits {
    fn keys(ip: &str, account: &str) -> [(String, u32); 2] {
        [(format!("ip {ip}"), TRIES_PER_ADDRESS), (format!("account {}", crate::user::sanitize_email(account).to_lowercase()), TRIES_PER_ACCOUNT)]
    }

    /// How long until a new try is taken, when one of the two is used up.
    pub fn wait(&self, ip: &str, account: &str) -> Option<std::time::Duration> {
        let failed = self.failed.lock().unwrap_or_else(|p| p.into_inner());
        Self::keys(ip, account)
            .iter()
            .filter_map(|(k, most)| failed.get(k).filter(|(n, since)| n >= most && since.elapsed() < LOGIN_WINDOW).map(|(_, since)| LOGIN_WINDOW.saturating_sub(since.elapsed())))
            .max()
    }

    pub fn failed(&self, ip: &str, account: &str) {
        let mut failed = self.failed.lock().unwrap_or_else(|p| p.into_inner());
        // a full table drops what is past its window first; past that, the oldest
        if failed.len() > 50_000 {
            failed.retain(|_, (_, since)| since.elapsed() < LOGIN_WINDOW);
        }
        for (k, _) in Self::keys(ip, account) {
            let e = failed.entry(k).or_insert((0, std::time::Instant::now()));
            if e.1.elapsed() >= LOGIN_WINDOW {
                *e = (0, std::time::Instant::now());
            }
            e.0 += 1;
        }
    }

    pub fn succeeded(&self, ip: &str, account: &str) {
        let mut failed = self.failed.lock().unwrap_or_else(|p| p.into_inner());
        for (k, _) in Self::keys(ip, account) {
            failed.remove(&k);
        }
    }
}

/// A refusal as the web ui reads it: `{"error": msg}` with `code`.
pub(crate) fn err_json(code: StatusCode, msg: impl std::fmt::Display) -> Response {
    (code, Json(json!({ "error": msg.to_string() }))).into_response()
}

/// The client's address: the connection's, or behind a trusted proxy the rightmost forwarded address that is not
/// itself a trusted proxy (what a client writes into the header itself is further left and is not taken).
pub(crate) fn client_ip(app: &S, addr: &SocketAddr, headers: &HeaderMap) -> String {
    forwarded_client(&app.cfg, addr.ip(), headers).to_string()
}

/// Says once which address a forwarded request came from that is no trusted proxy: the one to add when it is the
/// reverse proxy.
fn untrusted_proxy_once(peer: std::net::IpAddr) {
    static SAID: std::sync::Once = std::sync::Once::new();
    SAID.call_once(|| {
        tracing::warn!(
            "a request from {peer} carries X-Forwarded-For, but {peer} is not in RM_TRUSTED_PROXIES, so the client's address \
             is taken as {peer}. If {peer} is the reverse proxy, add RM_TRUSTED_PROXIES={peer}"
        );
    });
}

fn forwarded_client(cfg: &crate::config::Config, peer: std::net::IpAddr, headers: &HeaderMap) -> std::net::IpAddr {
    let peer = peer.to_canonical();
    if !cfg.is_trusted_proxy(peer) {
        if cfg.trust_proxy && headers.contains_key("x-forwarded-for") {
            untrusted_proxy_once(peer);
        }
        return peer;
    }
    let hops: Vec<&str> = headers.get_all("x-forwarded-for").iter().filter_map(|v| v.to_str().ok()).flat_map(|v| v.split(',')).map(str::trim).collect();
    if hops.is_empty() {
        return headers.get("x-real-ip").and_then(|v| v.to_str().ok()).and_then(|v| v.trim().parse::<std::net::IpAddr>().ok()).map_or(peer, |ip| ip.to_canonical());
    }
    let mut client = peer;
    for hop in hops.iter().rev() {
        // a hop that is no address ends the chain: what is left of it can not be told apart from what a client wrote
        let Ok(ip) = hop.parse::<std::net::IpAddr>() else { break };
        client = ip.to_canonical();
        if !cfg.is_trusted_proxy(client) {
            break;
        }
    }
    client
}

// ---- accounts

#[derive(Deserialize)]
struct LoginForm {
    #[serde(default)]
    email: String,
    #[serde(default)]
    password: String,
    /// creating the first account: its e-mail address, the sender of what the tablet e-mails (optional)
    #[serde(default)]
    address: String,
    /// creating the first account: the one-time code the server printed in its log
    #[serde(default)]
    setup_code: String,
}

async fn register(State(app): State<S>, ConnectInfo(addr): ConnectInfo<SocketAddr>, headers: HeaderMap, body: Bytes) -> Response {
    if !app.cfg.registration_open {
        return status(StatusCode::BAD_REQUEST);
    }
    // this machine only: the connection comes from it, and behind a proxy on it the client is this machine too (a
    // forwarded address alone never opens it)
    if !addr.ip().to_canonical().is_loopback() || !forwarded_client(&app.cfg, addr.ip(), &headers).is_loopback() {
        return err_json(StatusCode::FORBIDDEN, "Registrations are closed");
    }
    let Ok(form) = serde_json::from_slice::<LoginForm>(&body) else { return status(StatusCode::BAD_REQUEST) };
    if app.st.get_user(&form.email).is_ok() {
        return bad_req("already taken");
    }
    let user = match User::new(&form.email, &form.password) {
        Ok(u) if !u.id.is_empty() => u,
        _ => return status(StatusCode::BAD_REQUEST),
    };
    match app.st.register_user(&user) {
        Ok(()) => Json(user.to_ui_json()).into_response(),
        Err(e) => err500(e),
    }
}

/// Whether the server has no account yet: the sign-in page then asks for the first one, its administrator.
async fn setup(State(app): State<S>) -> Response {
    Json(json!({ "needs_account": app.create_first_user.load(Ordering::SeqCst), "needs_code": true })).into_response()
}

async fn login(State(app): State<S>, ConnectInfo(addr): ConnectInfo<SocketAddr>, headers: HeaderMap, body: Bytes) -> Response {
    let Ok(form) = serde_json::from_slice::<LoginForm>(&body) else { return status(StatusCode::BAD_REQUEST) };
    let ip = client_ip(&app, &addr, &headers);
    // with an empty user directory the first login becomes the admin account
    let address = form.address.trim().to_string();
    if !address.is_empty() && crate::email::parse_address(&address).is_err() {
        return bad_req("email is not a valid address");
    }
    // the first account only with the code from the server's log: whoever reaches the port first does not own it
    if app.cfg.first_account_needs_code && app.create_first_user.load(Ordering::SeqCst) && !crate::api::setup_code_matches(&form.setup_code, &app.setup_code) {
        tracing::warn!("[ui] the first account needs the setup code from the log, login failed ip: {ip}");
        return err_json(StatusCode::FORBIDDEN, "setup code");
    }
    if let Some(wait) = app.logins.wait(&ip, &form.email) {
        tracing::warn!("[ui] too many failed sign-ins, login failed ip: {ip}");
        let secs = wait.as_secs().max(1).to_string();
        return (StatusCode::TOO_MANY_REQUESTS, [(header::RETRY_AFTER, secs)], Json(json!({"error": "too many failed sign-ins: try again later"}))).into_response();
    }
    if app.create_first_user.compare_exchange(true, false, Ordering::SeqCst, Ordering::SeqCst).is_ok() {
        tracing::info!("Creating an admin user");
        let created = User::new(&form.email, &form.password).and_then(|mut u| {
            u.is_admin = true;
            if !address.is_empty() {
                u.email = address.clone();
            }
            app.st.register_user(&u)
        });
        if let Err(e) = created {
            app.create_first_user.store(true, Ordering::SeqCst);
            return err500(format!("[login] Register {e}"));
        }
    }
    // an account name keeps only some characters ("Admin Test" is saved as AdminTest): the name as typed finds it too
    let user = match app.st.get_user(&form.email).or_else(|e| {
        let saved = crate::user::sanitize_email(&form.email);
        if saved != form.email { app.st.get_user(&saved) } else { Err(e) }
    }) {
        Ok(u) => u,
        Err(e) => {
            // a name with no account is not logged: it may be a password typed into the wrong field
            if e.chain().any(|c| c.downcast_ref::<std::io::Error>().is_some_and(|io| io.kind() == std::io::ErrorKind::NotFound)) {
                tracing::warn!("[ui] no such account, login failed ip: {ip}");
            } else {
                tracing::error!("[ui] {e:#} cannot load user, login failed ip: {ip}");
            }
            let pw = form.password.clone();
            let _ = tokio::task::spawn_blocking(move || User::check_no_account(&pw)).await;
            app.logins.failed(&ip, &form.email);
            return status(StatusCode::UNAUTHORIZED);
        }
    };
    // argon2 is deliberately slow, keep it off the async workers
    let (u, pw) = (user.clone(), form.password.clone());
    let ok = tokio::task::spawn_blocking(move || u.check_password(&pw)).await.ok().and_then(|r| r.ok()).unwrap_or(false);
    if !ok {
        tracing::warn!("[ui] wrong password for: {}, login failed ip: {ip}", user.id);
        app.logins.failed(&ip, &form.email);
        return status(StatusCode::UNAUTHORIZED);
    }
    app.logins.succeeded(&ip, &form.email);
    // a password stored with older parameters is stored again with the current ones, now that it is known
    if user.needs_rehash() {
        let (st, id, pw) = (app.st.clone(), user.id.clone(), form.password.clone());
        // read again: what changed in the profile meanwhile is kept
        let stored = tokio::task::spawn_blocking(move || st.modify_user(&id, |u| u.set_password(&pw))).await;
        if !matches!(stored, Ok(Ok(()))) {
            tracing::warn!("[ui] the password of {} is kept with its older parameters", user.id);
        }
    }
    let (claims, token, cookie) = match session(&app, &user, uuid::Uuid::new_v4().to_string()) {
        Ok(s) => s,
        Err(e) => return err500(e),
    };
    // the web ui asks for JSON and gets the claims only: the token stays in the HttpOnly cookie, out of the page's
    // reach; other clients get the token, as from the Go server
    let wants_json = headers.get(header::ACCEPT).and_then(|v| v.to_str().ok()).is_some_and(|a| a.contains("application/json"));
    if wants_json {
        return ([(header::SET_COOKIE, cookie)], Json(claims)).into_response();
    }
    ([(header::SET_COOKIE, cookie)], token).into_response()
}

/// A web ui session for the account, for 24 hours: its claims, its token and the cookie that carries it.
fn session(app: &S, user: &User, browser_id: String) -> anyhow::Result<(WebUserClaims, String, String)> {
    let lifetime = chrono::Duration::hours(24);
    let claims = WebUserClaims {
        user_id: user.id.clone(),
        browser_id,
        email: user.email.clone(),
        scopes: if user.sync15 { "sync15".into() } else { String::new() },
        roles: vec![if user.is_admin { auth::ADMIN_ROLE.to_string() } else { "User".to_string() }],
        iss: "rmFake WEB".into(),
        aud: Audience::Many(vec![auth::WEB_USAGE.into()]),
        exp: (Utc::now() + lifetime).timestamp(),
        iat: user.session_iat(),
    };
    let token = auth::sign(&claims, &app.cfg.jwt_secret_key)?;
    let secure = if app.cfg.https_cookie { "; Secure" } else { "" };
    let cookie = format!("{COOKIE_NAME}={token}; Path=/; Max-Age={}; HttpOnly{secure}; SameSite=Strict", lifetime.num_seconds());
    Ok((claims, token, cookie))
}

async fn logout(State(app): State<S>) -> Response {
    let secure = if app.cfg.https_cookie { "; Secure" } else { "" };
    ([(header::SET_COOKIE, format!("{COOKIE_NAME}=; Path=/; Max-Age=0; HttpOnly{secure}; SameSite=Strict"))], StatusCode::OK).into_response()
}

#[derive(Deserialize)]
struct ResetPasswordForm {
    #[serde(default)]
    userid: String,
    #[serde(rename = "currentPassword", default)]
    current_password: String,
    #[serde(rename = "newPassword", default)]
    new_password: String,
}

async fn change_password(State(app): State<S>, web: Web, body: Bytes) -> Response {
    let req: ResetPasswordForm = match parse_json(&body) {
        Ok(r) => r,
        Err(r) => return r,
    };
    let Ok(mut user) = app.st.get_user(&req.userid) else { return status(StatusCode::BAD_REQUEST) };
    if user.id != web.uid {
        return bad_req("cant do that");
    }
    if !user.check_password(&req.current_password).unwrap_or(false) {
        return bad_req("Invalid email or password");
    }
    let changed = !req.new_password.is_empty();
    let saved = app.st.modify_user(&user.id, |u| {
        if changed {
            u.set_password(&req.new_password)?;
            // every other session ends; this browser gets a new one
            u.end_sessions();
        }
        u.updated_at = Utc::now().fixed_offset();
        Ok(u.clone())
    });
    user = match saved {
        Ok(u) => u,
        Err(e) => return err500(e),
    };
    if changed {
        close_web_mqtt(&app, &user.id);
    }
    if !changed {
        return Json(user.to_ui_json()).into_response();
    }
    match session(&app, &user, web.browser_id) {
        Ok((_, _, cookie)) => ([(header::SET_COOKIE, cookie)], Json(user.to_ui_json())).into_response(),
        Err(e) => err500(e),
    }
}

async fn new_code(State(app): State<S>, web: Web) -> Response {
    match app.st.get_user(&web.uid) {
        Ok(user) => Json(app.codes.new_code(&user.id)).into_response(),
        Err(e) => err_json(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

async fn sync(State(app): State<S>, web: Web) -> StatusCode {
    app.hub.notify_sync(&web.uid, &web.browser_id);
    StatusCode::OK
}

// ---- passcode reset approval

async fn list_passcode_resets(State(app): State<S>, web: Web) -> Response {
    Json(app.passcodes.list_for_user(&web.uid)).into_response()
}

async fn dismiss_passcode_reset(State(app): State<S>, web: Web, Path(uuid): Path<String>) -> StatusCode {
    if app.passcodes.delete(&web.uid, &uuid) {
        StatusCode::OK
    } else {
        StatusCode::NOT_FOUND
    }
}

async fn approve_passcode_reset(State(app): State<S>, web: Web, Path(uuid): Path<String>) -> StatusCode {
    match app.passcodes.approve(&web.uid, &uuid) {
        Some(reset) => {
            app.hub.notify_passcode_reset(&web.uid, &reset.device_id, &reset.device_name, &reset.request_id);
            tracing::info!("[ui-passcode] approved reset request {} for device {}", reset.request_id, reset.device_id);
            StatusCode::OK
        }
        None => StatusCode::NOT_FOUND,
    }
}

// ---- documents

struct InternalDoc {
    id: String,
    last_modified: String,
    typ: String,
    file_type: String,
    name: String,
    parent: String,
    size: i64,
    /// the row may show a picture of the first page (`HashDoc::may_have_first_page_picture`)
    thumb: bool,
}

fn zero_time() -> String {
    "0001-01-01T00:00:00Z".into()
}

/// The tablet stores timestamps as milliseconds since the epoch.
fn millis_to_time(ms: &str) -> String {
    ms.parse::<i64>().ok().and_then(DateTime::<Utc>::from_timestamp_millis).filter(|t| chrono::Datelike::year(t) <= 9999).map(rfc3339nano).unwrap_or_else(zero_time)
}

/// Builds the nested tree the ui renders: folders first, then by name; orphans go to the trash.
fn document_tree(mut docs: Vec<InternalDoc>) -> Value {
    docs.sort_by(|a, b| (a.typ != tree::COLLECTION_TYPE).cmp(&(b.typ != tree::COLLECTION_TYPE)).then_with(|| a.name.cmp(&b.name)));
    let folders: std::collections::HashSet<&str> = docs.iter().filter(|d| d.typ == tree::COLLECTION_TYPE).map(|d| d.id.as_str()).collect();
    let ids: std::collections::HashSet<&str> = docs.iter().map(|d| d.id.as_str()).collect();
    let mut children: HashMap<&str, Vec<usize>> = HashMap::new();
    let (mut root, mut trash) = (Vec::new(), Vec::new());
    for (i, d) in docs.iter().enumerate() {
        match d.parent.as_str() {
            TRASH_ID => trash.push(i),
            // "root": written by this server's web ui for a folder made at the top level before that was fixed
            "" | TOP_ID => root.push(i),
            p if folders.contains(p) && p != d.id => children.entry(p).or_default().push(i),
            // an orphan: its parent is in no entry. The reMarkable shows it in its trash, and emptying the trash
            // removes it
            p if !ids.contains(p) => trash.push(i),
            _ => root.push(i),
        }
    }
    fn build(i: usize, docs: &[InternalDoc], children: &HashMap<&str, Vec<usize>>, depth: usize) -> Value {
        let d = &docs[i];
        if d.typ == tree::COLLECTION_TYPE {
            // the depth limit only guards against parent cycles in corrupt metadata
            let kids: Vec<Value> = if depth > 64 { vec![] } else { children.get(d.id.as_str()).map(|c| c.iter().map(|k| build(*k, docs, children, depth + 1)).collect()).unwrap_or_default() };
            json!({"id": d.id, "name": d.name, "children": kids, "lastModified": d.last_modified, "isFolder": true})
        } else {
            let mut doc = json!({"id": d.id, "name": d.name, "type": d.file_type, "lastModified": d.last_modified, "size": d.size});
            // only when there is one, so the answer stays the Go server's for every other document
            if d.thumb {
                doc["thumb"] = json!(true);
            }
            doc
        }
    }
    let list = |ids: &[usize]| -> Vec<Value> { ids.iter().map(|i| build(*i, &docs, &children, 0)).collect() };
    json!({"Entries": list(&root), "Trash": list(&trash)})
}

fn tree_from_hash_tree(t: &HashTree) -> Value {
    document_tree(
        t.docs
            .iter()
            .filter(|d| !d.meta.deleted)
            .map(|d| InternalDoc {
                id: d.entry.entry_name.clone(),
                parent: d.meta.parent.clone(),
                name: d.meta.document_name.clone(),
                typ: d.meta.collection_type.clone(),
                last_modified: millis_to_time(&d.meta.last_modified),
                file_type: d.shown_type(),
                size: d.display_size(),
                thumb: d.may_have_first_page_picture(),
            })
            .collect(),
    )
}

async fn list_documents(State(app): State<S>, web: Web) -> Response {
    let tree = if web.sync15 {
        app.st.cached_tree(&web.uid).map(|t| tree_from_hash_tree(&t))
    } else {
        app.st.get_all_metadata(&web.uid).map(|docs| {
            document_tree(
                docs.into_iter()
                    .map(|d| InternalDoc {
                        last_modified: DateTime::parse_from_rfc3339(&d.modified_client).map(|t| rfc3339nano(t.to_utc())).unwrap_or_else(|_| zero_time()),
                        id: d.id,
                        parent: d.parent,
                        name: d.vissible_name,
                        typ: d.typ,
                        file_type: "TODO".into(),
                        size: 0,
                        thumb: false,
                    })
                    .collect(),
            )
        })
    };
    match tree {
        Ok(t) => Json(t).into_response(),
        Err(e) => err500(e),
    }
}

async fn get_document(State(app): State<S>, web: Web, Path(docid): Path<String>, Query(q): Query<HashMap<String, String>>) -> Response {
    let docid = sanitize(&docid);
    let export_type = q.get("type").map(|s| s.as_str()).unwrap_or("pdf");
    tracing::info!("exporting {docid} as {export_type}");
    if !web.sync15 {
        if export_type != "pdf" {
            return err500("only pdf export is supported for sync 1.0 documents");
        }
        let st = app.st.clone();
        let uid = web.uid.clone();
        return match tokio::task::spawn_blocking(move || st.export_document(&uid, &docid)).await {
            Ok(Ok(path)) => file_response(&path, None, "application/octet-stream"),
            Ok(Err(e)) => err500(e),
            Err(e) => err500(e),
        };
    }
    let st = app.st.clone();
    let (uid, id, rmdoc) = (web.uid.clone(), docid.clone(), export_type == "rmdoc");
    let result = tokio::task::spawn_blocking(move || if rmdoc { st.export_rmdoc(&uid, &id) } else { st.export_blob_pdf(&uid, &id) }).await;
    match result {
        Ok(Ok(data)) => {
            let mut resp = bytes_response(data, "application/octet-stream");
            if rmdoc {
                if let Ok(v) = format!("attachment; filename=\"{docid}.rmdoc\"").parse() {
                    resp.headers_mut().insert(header::CONTENT_DISPOSITION, v);
                }
            }
            resp
        }
        Ok(Err(e)) => err500(e),
        Err(e) => err500(e),
    }
}

/// The picture of a document's first page, for its row in the list: the tablet's own stored PNG, else for a
/// notebook its first page drawn here as an SVG (see `first_page_picture`). Found only in the signed-in user's own
/// documents. Its validator is the hash of the file it is made from, known before anything is read or drawn, so a
/// picture the browser has is never drawn again; 404 when there is none, and the row keeps its plain tile.
async fn document_thumbnail(State(app): State<S>, web: Web, Path(docid): Path<String>, headers: HeaderMap) -> Response {
    // pages drawn at once, and how long one may take: the Pi is small, and a long list asks for many. A turn is held
    // by the drawing itself, so a drawing that outlives its answer still counts until it ends.
    static DRAWING: std::sync::LazyLock<std::sync::Arc<tokio::sync::Semaphore>> = std::sync::LazyLock::new(|| std::sync::Arc::new(tokio::sync::Semaphore::new(2)));
    const DRAW_TIME: Duration = Duration::from_secs(10);
    if !web.sync15 || !crate::storage::docs15::is_document_id(&docid) {
        return status(StatusCode::NOT_FOUND);
    }
    let (st, uid, id) = (app.st.clone(), web.uid.clone(), docid.clone());
    let which = match tokio::task::spawn_blocking(move || st.first_page_picture(&uid, &id)).await {
        Ok(Ok(Some(w))) => w,
        // none, no such document of this user's, or a file of it missing: the same answer
        Ok(Ok(None)) | Ok(Err(_)) => return status(StatusCode::NOT_FOUND),
        Err(e) => return err500(e),
    };
    let etag = which.etag();
    let validators = |resp: &mut Response| {
        let h = resp.headers_mut();
        if let Ok(v) = HeaderValue::from_str(&etag) {
            h.insert(header::ETAG, v);
        }
        h.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, no-cache"));
    };
    if headers.get(header::IF_NONE_MATCH).and_then(|v| v.to_str().ok()).is_some_and(|v| v.split(',').any(|t| t.trim() == etag)) {
        let mut resp = status(StatusCode::NOT_MODIFIED);
        validators(&mut resp);
        return resp;
    }
    let drawn = matches!(which, crate::storage::docs15::FirstPage::Drawn(_));
    let turn = if drawn {
        match tokio::time::timeout(DRAW_TIME, DRAWING.clone().acquire_owned()).await {
            Ok(Ok(t)) => Some(t),
            _ => return status(StatusCode::SERVICE_UNAVAILABLE),
        }
    } else {
        None
    };
    let (st, uid) = (app.st.clone(), web.uid.clone());
    let read = tokio::task::spawn_blocking(move || {
        let _turn = turn;
        st.read_first_page_picture(&uid, &which)
    });
    let (data, kind) = match tokio::time::timeout(DRAW_TIME, read).await {
        Ok(Ok(Ok(Some(p)))) => p,
        Ok(Ok(Ok(None))) | Ok(Ok(Err(_))) => return status(StatusCode::NOT_FOUND),
        Ok(Err(e)) => return err500(e),
        Err(_) => {
            tracing::warn!("drawing the first page of {docid} took longer than {DRAW_TIME:?}");
            return status(StatusCode::SERVICE_UNAVAILABLE);
        }
    };
    let mut resp = bytes_response(data, kind);
    validators(&mut resp);
    if drawn {
        // an image only: opened on its own it runs nothing and loads nothing
        resp.headers_mut().insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static("default-src 'none'; style-src 'unsafe-inline'; sandbox"));
    }
    resp
}

/// The one byte range of a `Range` header over a file of `len` bytes, as (first, last), inclusive: `bytes=a-b`,
/// `bytes=a-` or `bytes=-n`. Ok(None) for no header or one this answer ignores (several ranges, another unit): the
/// whole file is sent. Err for a range past the end, answered 416.
fn byte_range(value: Option<&str>, len: u64) -> Result<Option<(u64, u64)>, ()> {
    let Some(spec) = value.and_then(|v| v.trim().strip_prefix("bytes=")) else { return Ok(None) };
    if spec.contains(',') {
        return Ok(None);
    }
    let Some((a, b)) = spec.split_once('-') else { return Ok(None) };
    let (a, b) = (a.trim(), b.trim());
    let num = |s: &str| s.parse::<u64>().map_err(|_| ());
    let range = match (a.is_empty(), b.is_empty()) {
        (true, true) => return Ok(None),
        (true, false) => {
            let n = num(b)?.min(len);
            if n == 0 {
                return Err(());
            }
            (len - n, len - 1)
        }
        (false, true) => (num(a)?, len.saturating_sub(1)),
        (false, false) => (num(a)?, num(b)?.min(len.saturating_sub(1))),
    };
    if len == 0 || range.0 >= len || range.0 > range.1 {
        return Err(());
    }
    Ok(Some(range))
}

/// A PDF document's own file, as the tablet uploaded it, for the web ui to draw its first page in the list: pdf.js
/// asks for the byte ranges it needs, so a large PDF is not fetched whole for a small picture. Found only in the
/// signed-in user's own documents; 404 for any other document. Sent as a download, never shown on its own, and only
/// ever read from the file on disk (the server draws nothing).
async fn document_file(State(app): State<S>, web: Web, Path(docid): Path<String>, headers: HeaderMap) -> Response {
    if !web.sync15 || !crate::storage::docs15::is_document_id(&docid) {
        return status(StatusCode::NOT_FOUND);
    }
    let (st, uid, id) = (app.st.clone(), web.uid.clone(), docid.clone());
    let (hash, path, len) = match tokio::task::spawn_blocking(move || st.document_pdf(&uid, &id)).await {
        Ok(Ok(Some(f))) => f,
        Ok(Ok(None)) | Ok(Err(_)) => return status(StatusCode::NOT_FOUND),
        Err(e) => return err500(e),
    };
    let etag = format!("\"{hash}\"");
    let header_of = |name| headers.get(name).and_then(|v: &HeaderValue| v.to_str().ok());
    let fresh = header_of(header::IF_NONE_MATCH).is_some_and(|v| v.split(',').any(|t| t.trim() == etag));
    // a range of an older file is not one of this file: the whole file then
    let same = header_of(header::IF_RANGE).is_none_or(|v| v.trim() == etag);
    let range = if fresh || !same { Ok(None) } else { byte_range(header_of(header::RANGE), len) };
    let mut resp = match (fresh, range) {
        (true, _) => status(StatusCode::NOT_MODIFIED),
        (false, Err(())) => {
            let mut r = status(StatusCode::RANGE_NOT_SATISFIABLE);
            if let Ok(v) = HeaderValue::from_str(&format!("bytes */{len}")) {
                r.headers_mut().insert(header::CONTENT_RANGE, v);
            }
            r
        }
        (false, Ok(None)) => file_response(&path, Some(len), "application/pdf"),
        (false, Ok(Some((first, last)))) => {
            use std::io::Seek;
            let part = std::fs::File::open(&path).and_then(|mut f| f.seek(std::io::SeekFrom::Start(first)).map(|_| f));
            let Ok(file) = part else { return status(StatusCode::NOT_FOUND) };
            let count = last - first + 1;
            let body = axum::body::Body::from_stream(tokio_util::io::ReaderStream::with_capacity(tokio::io::AsyncReadExt::take(tokio::fs::File::from_std(file), count), 1 << 16));
            let mut r = Response::new(body);
            *r.status_mut() = StatusCode::PARTIAL_CONTENT;
            let h = r.headers_mut();
            h.insert(header::CONTENT_TYPE, HeaderValue::from_static("application/pdf"));
            h.insert(header::CONTENT_LENGTH, HeaderValue::from(count));
            if let Ok(v) = HeaderValue::from_str(&format!("bytes {first}-{last}/{len}")) {
                h.insert(header::CONTENT_RANGE, v);
            }
            r
        }
    };
    let h = resp.headers_mut();
    if let Ok(v) = HeaderValue::from_str(&etag) {
        h.insert(header::ETAG, v);
    }
    h.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, no-cache"));
    h.insert(header::CONTENT_DISPOSITION, HeaderValue::from_static("attachment"));
    h.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static("default-src 'none'; sandbox"));
    resp
}

#[derive(Deserialize)]
struct UpdateDoc {
    #[serde(rename = "documentId", default)]
    document_id: String,
    #[serde(rename = "parentId", default)]
    parent_id: String,
    #[serde(default)]
    name: String,
}

/// Current (name, parent) of a document or folder.
fn name_and_parent(app: &S, web: &Web, id: &str) -> anyhow::Result<(String, String)> {
    if web.sync15 {
        let tree = app.st.cached_tree(&web.uid)?;
        let d = tree.find_doc(id)?;
        Ok((d.meta.document_name.clone(), d.meta.parent.clone()))
    } else {
        let m = app.st.get_metadata(&web.uid, id)?;
        Ok((m.vissible_name, m.parent))
    }
}

#[derive(Deserialize)]
struct RenameRequest {
    #[serde(default)]
    name: String,
}

/// Rename, keeping the folder (upstream PR #500).
async fn rename_document(State(app): State<S>, web: Web, Path(docid): Path<String>, body: Bytes) -> Response {
    let req: RenameRequest = match parse_json(&body) {
        Ok(r) => r,
        Err(r) => return r,
    };
    let name = req.name.trim().to_string();
    if name.is_empty() {
        return bad_req("name is required");
    }
    match name_and_parent(&app, &web, &docid) {
        Ok((_, parent)) => apply_update(&app, &web, UpdateDoc { document_id: docid, parent_id: parent, name }),
        Err(_) => status(StatusCode::NOT_FOUND),
    }
}

#[derive(Deserialize)]
struct MoveRequest {
    #[serde(default)]
    parent: String,
}

/// Move into a folder (empty = top level), keeping the name (upstream PR #501).
async fn move_document(State(app): State<S>, web: Web, Path(docid): Path<String>, body: Bytes) -> Response {
    let req: MoveRequest = match parse_json(&body) {
        Ok(r) => r,
        Err(r) => return r,
    };
    let Ok((name, _)) = name_and_parent(&app, &web, &docid) else { return status(StatusCode::NOT_FOUND) };
    let req = MoveRequest { parent: parent_id(&req.parent).to_string() };
    // a folder can not go into itself or one of its own subfolders, and the target must be a folder
    if !req.parent.is_empty() && req.parent != "trash" {
        let mut at = req.parent.clone();
        for _ in 0..64 {
            if at == docid {
                return bad_req("a folder can not be moved into itself");
            }
            match name_and_parent(&app, &web, &at) {
                Ok((_, p)) if p.is_empty() || p == "trash" => break,
                Ok((_, p)) => at = p,
                Err(_) => return bad_req("the target folder does not exist"),
            }
        }
    }
    apply_update(&app, &web, UpdateDoc { document_id: docid, parent_id: req.parent, name })
}

async fn update_document(State(app): State<S>, web: Web, body: Bytes) -> Response {
    let upd: UpdateDoc = match parse_json(&body) {
        Ok(u) => u,
        Err(r) => return r,
    };
    if upd.document_id.is_empty() {
        return bad_req("documentId is required");
    }
    apply_update(&app, &web, upd)
}

fn apply_update(app: &S, web: &Web, mut upd: UpdateDoc) -> Response {
    upd.parent_id = parent_id(&upd.parent_id).to_string();
    let res: anyhow::Result<()> = if web.sync15 {
        app.st.update_blob_document(&web.uid, &upd.document_id, &upd.name, &upd.parent_id).map(|()| {
            app.hub.notify_sync(&web.uid, &web.browser_id);
            app.events.publish(&web.uid, "doc.changed", json!({"id": upd.document_id, "name": upd.name}));
        })
    } else {
        app.st.get_metadata(&web.uid, &upd.document_id).and_then(|mut m| {
            m.vissible_name = upd.name.clone();
            m.parent = upd.parent_id.clone();
            m.version += 1;
            app.st.update_metadata(&web.uid, &m)?;
            let ntf = DocumentNotification { id: m.id, typ: m.typ, version: m.version, parent: m.parent, name: m.vissible_name };
            app.hub.notify(&web.uid, WEB_DEVICE, &ntf, DOC_ADDED);
            Ok(())
        })
    };
    match res {
        Ok(()) => status(StatusCode::OK),
        Err(e) => bad_req(e),
    }
}

/// Empties the trash in one go: everything whose parent chain reaches the trash, and the orphans (entries whose
/// parent is in no entry), which the reMarkable shows in its trash but cannot delete.
async fn empty_trash(State(app): State<S>, web: Web) -> Response {
    let res = if web.sync15 {
        app.st.empty_blob_trash(&web.uid).map(|ids| {
            if !ids.is_empty() {
                app.hub.notify_sync(&web.uid, &web.browser_id);
                for id in &ids {
                    app.events.publish(&web.uid, "doc.deleted", json!({ "id": id }));
                }
            }
            ids.len()
        })
    } else {
        app.st.get_all_metadata(&web.uid).and_then(|docs| {
            let parent: HashMap<&str, &str> = docs.iter().map(|d| (d.id.as_str(), d.parent.as_str())).collect();
            let ids: Vec<String> = docs.iter().filter(|d| chain_end(|id| parent.get(id).copied(), &d.id).is_some()).map(|d| d.id.clone()).collect();
            for id in &ids {
                app.st.remove_document(&web.uid, id)?;
                tracing::info!(target: crate::logging::AUDIT, "library ({}): {id} deleted with the trash", web.uid);
                app.hub.notify(&web.uid, WEB_DEVICE, &DocumentNotification { id: id.clone(), ..Default::default() }, DOC_DELETED);
            }
            Ok(ids.len())
        })
    };
    match res {
        Ok(n) => Json(json!({ "removed": n })).into_response(),
        Err(e) => bad_req(e),
    }
}

async fn delete_document(State(app): State<S>, web: Web, Path(docid): Path<String>) -> Response {
    let res = if web.sync15 {
        app.st.delete_blob_document(&web.uid, &docid).map(|()| {
            app.hub.notify_sync(&web.uid, &web.browser_id);
            app.events.publish(&web.uid, "doc.deleted", json!({ "id": docid }));
        })
    } else {
        app.st.remove_document(&web.uid, &docid).map(|()| {
            app.hub.notify(&web.uid, WEB_DEVICE, &DocumentNotification { id: docid.clone(), ..Default::default() }, DOC_DELETED);
        })
    };
    match res {
        Ok(()) => status(StatusCode::OK),
        Err(e) => bad_req(e),
    }
}

#[derive(Deserialize)]
struct NewFolder {
    #[serde(rename = "parentId", default)]
    parent_id: String,
    #[serde(default)]
    name: String,
}

async fn create_folder(State(app): State<S>, web: Web, body: Bytes) -> Response {
    let mut req: NewFolder = match parse_json(&body) {
        Ok(u) => u,
        Err(r) => return r,
    };
    req.parent_id = parent_id(&req.parent_id).to_string();
    let res = if web.sync15 {
        app.st.create_blob_folder(&web.uid, &req.name, &req.parent_id).inspect(|f| {
            app.hub.notify_sync(&web.uid, &web.browser_id);
            app.events.publish(&web.uid, "folder.created", json!({"id": f.id, "name": f.name}));
        })
    } else {
        app.st.create_folder(&web.uid, &req.name, &req.parent_id).inspect(|doc| {
            let ntf = DocumentNotification { id: doc.id.clone(), typ: tree::COLLECTION_TYPE.into(), version: 1, parent: req.parent_id.clone(), name: doc.name.clone() };
            app.hub.notify(&web.uid, WEB_DEVICE, &ntf, DOC_ADDED);
        })
    };
    match res {
        Ok(doc) => Json(doc).into_response(),
        Err(e) => err500(e),
    }
}

/// POST multipart `parent`, `file`..., and `copy=yes` to import a reMarkable document as a copy under a new id
/// (the web ui replaces one that way: the copy is uploaded first, then the old one goes to the trash).
async fn create_document(State(app): State<S>, web: Web, mut form: Multipart) -> Response {
    // every file of the upload together within the size cap, and the data disk above its floor
    let refused = |e: crate::storage::NoRoom| err_json(super::no_room_status(&e), e);
    let mut upload = match app.st.upload() {
        Ok(u) => u,
        Err(e) => return refused(e),
    };
    let mut parent = String::new();
    let mut copy = false;
    // each file is removed when its guard goes, also when the request is dropped half way (an HTTP/2 stream reset)
    let mut files: Vec<(String, super::TempFile)> = Vec::new();
    loop {
        let field = match form.next_field().await {
            Ok(Some(f)) => f,
            Ok(None) => break,
            Err(_) => return bad_req("not multiform"),
        };
        match field.name().unwrap_or("") {
            "parent" => {
                let p = field.text().await.unwrap_or_default();
                if p != "root" {
                    parent = p;
                }
            }
            "copy" => copy = field.text().await.unwrap_or_default() == "yes",
            "file" => {
                let name = crate::util::base_name(field.file_name().unwrap_or(""));
                let tmp = match app.st.temp_path(&web.uid) {
                    Ok(p) => super::TempFile::new(p),
                    Err(e) => return err500(e),
                };
                if let Err(r) = super::receive_counted(&mut upload, field, &tmp, refused).await {
                    return r;
                }
                files.push((name, tmp));
            }
            _ => {}
        }
    }
    let mut docs: Vec<Document> = Vec::new();
    for (name, tmp) in files {
        tracing::info!("[ui] Uploading {name}");
        let st = app.st.clone();
        let (uid, n, par, sync15) = (web.uid.clone(), name, parent.clone(), web.sync15);
        // the guard goes with the work, so a request dropped meanwhile does not remove a file still being read
        let res = tokio::task::spawn_blocking(move || {
            let path: &std::path::Path = &tmp;
            if sync15 && copy && n.to_ascii_lowercase().ends_with(".rmdoc") {
                // read from its file as it is unpacked, not into memory
                std::fs::File::open(path).map_err(anyhow::Error::from).and_then(|f| st.import_rmdoc(&uid, &par, std::io::BufReader::new(f), Some(&uuid::Uuid::new_v4().to_string())))
            } else if sync15 {
                st.create_blob_document(&uid, &n, &par, path)
            } else {
                st.create_document(&uid, &n, &par, path)
            }
        })
        .await
        .unwrap_or_else(|e| Err(anyhow::anyhow!("{e}")));
        match res {
            Ok(doc) => {
                app.events.publish(&web.uid, "doc.uploaded", json!({"id": doc.id, "name": doc.name}));
                if !web.sync15 {
                    let ntf = DocumentNotification { id: doc.id.clone(), typ: tree::DOCUMENT_TYPE.into(), version: 1, parent: parent.clone(), name: doc.name.clone() };
                    app.hub.notify(&web.uid, WEB_DEVICE, &ntf, DOC_ADDED);
                }
                docs.push(doc);
            }
            Err(e) => {
                if !docs.is_empty() && web.sync15 {
                    app.hub.notify_sync(&web.uid, &uuid::Uuid::new_v4().to_string());
                }
                return match e.downcast_ref::<DocumentExists>() {
                    Some(exists) => (StatusCode::CONFLICT, Json(json!({"error": e.to_string(), "docId": exists.doc_id}))).into_response(),
                    None => err_json(StatusCode::INTERNAL_SERVER_ERROR, e),
                };
            }
        }
    }
    if web.sync15 {
        app.hub.notify_sync(&web.uid, &uuid::Uuid::new_v4().to_string());
    }
    Json(docs).into_response()
}

// ---- users (admin)

fn vm_user(u: &User, with_integrations: bool) -> Value {
    let mut v = json!({"userid": u.id, "email": u.email, "name": u.name, "isAdmin": u.is_admin, "CreatedAt": u.created_at.to_rfc3339_opts(chrono::SecondsFormat::AutoSi, true)});
    if with_integrations && !u.integrations.is_empty() {
        v["integrations"] = json!(u.integrations.iter().map(|i| i.name.clone()).collect::<Vec<_>>());
    }
    v
}

async fn get_users(State(app): State<S>, _a: Admin) -> Response {
    match app.st.get_users() {
        Ok(users) => Json(users.iter().map(|u| vm_user(u, false)).collect::<Vec<_>>()).into_response(),
        Err(_) => err_json(StatusCode::INTERNAL_SERVER_ERROR, "Unable to get users."),
    }
}

async fn get_user(State(app): State<S>, _a: Admin, Path(uid): Path<String>) -> Response {
    match app.st.get_user(&uid) {
        Ok(u) => Json(vm_user(&u, true)).into_response(),
        Err(e) => bad_req(e),
    }
}

#[derive(Deserialize)]
struct VmUser {
    #[serde(default)]
    userid: String,
    #[serde(default)]
    email: String,
    // the web ui writes newPassword; Go matched the name whatever its case
    #[serde(default, alias = "newPassword")]
    newpassword: String,
    #[serde(rename = "isAdmin", default)]
    is_admin: Option<bool>,
    /// a new name for the account `userid`
    #[serde(rename = "newUserId", default)]
    new_userid: String,
}

/// The web ui's MQTT sessions of an account whose sessions just ended: closed now, not only at their next connect.
fn close_web_mqtt(app: &S, uid: &str) {
    let closed = app.mqtt.close_web(uid);
    if closed > 0 {
        tracing::info!("{uid}: {closed} web ui MQTT sessions closed with the account's sessions");
    }
}

async fn update_user(State(app): State<S>, a: Admin, body: Bytes) -> Response {
    let Ok(req) = serde_json::from_slice::<VmUser>(&body) else { return status(StatusCode::BAD_REQUEST) };
    let new_id = req.new_userid.trim();
    let mut userid = req.userid.clone();
    if !new_id.is_empty() && new_id != req.userid {
        if let Err(e) = app.st.rename_user(&req.userid, new_id) {
            return bad_req(e);
        }
        if let Err(e) = app.db.rename_user(&crate::util::sanitize_uid(&req.userid), new_id) {
            tracing::error!("history of {} did not follow to {new_id}: {e}", req.userid);
        }
        tracing::info!("user {} is now named {new_id}", req.userid);
        userid = new_id.to_string();
    }
    let ended = app.st.modify_user_or(&userid, |user| {
        // an admin can not demote themselves, so there is always one left: the profile as loaded says whose it is,
        // whatever the spelling of the name asked for
        if req.is_admin == Some(false) && user.id == a.0.uid {
            return Err(bad_req("you can not remove your own admin role"));
        }
        let mut ended = false;
        if !req.newpassword.is_empty() {
            user.set_password(&req.newpassword).map_err(err500)?;
            // a password set by an administrator signs the account out everywhere
            ended = true;
        }
        if !req.email.is_empty() {
            user.email = req.email.clone();
        }
        if let Some(admin) = req.is_admin {
            // the administrator's sessions end with the role
            ended |= user.is_admin && !admin;
            user.is_admin = admin;
        }
        if ended {
            user.end_sessions();
        }
        user.updated_at = Utc::now().fixed_offset();
        Ok((ended, user.id.clone()))
    });
    match ended {
        Ok(Ok((ended, uid))) => {
            if ended {
                close_web_mqtt(&app, &uid);
            }
            status(StatusCode::ACCEPTED)
        }
        Ok(Err(refused)) => refused,
        Err(e) => err500(e),
    }
}

async fn delete_user(State(app): State<S>, a: Admin, Path(uid): Path<String>) -> Response {
    if crate::util::sanitize_uid(&uid) == a.0.uid {
        return bad_req("can't remove current user");
    }
    match app.st.remove_user(&uid) {
        Ok(()) => {
            let _ = app.db.remove_user(&crate::util::sanitize_uid(&uid));
            status(StatusCode::ACCEPTED)
        }
        Err(e) => err500(e),
    }
}

async fn create_user(State(app): State<S>, _a: Admin, body: Bytes) -> Response {
    let req: VmUser = match parse_json(&body) {
        Ok(r) => r,
        Err(r) => return r,
    };
    if req.userid.is_empty() || req.newpassword.is_empty() {
        return bad_req("userid and newpassword are required");
    }
    if crate::email::parse_address(&req.email).is_err() {
        return bad_req("email is not a valid address");
    }
    let mut user = match User::new(&req.userid, &req.newpassword) {
        Ok(u) if !u.id.is_empty() => u,
        _ => return bad_req("invalid userid"),
    };
    user.email = req.email;
    // never overwrite an existing account
    match app.st.register_user(&user) {
        Ok(()) => status(StatusCode::CREATED),
        Err(_) if app.st.get_user(&user.id).is_ok() => bad_req("user already exists"),
        Err(e) if app.st.is_former_name(&user.id) => bad_req(e),
        Err(e) => err500(e),
    }
}

// ---- integrations

fn load_user(app: &S, web: &Web) -> Result<User, Response> {
    app.st.get_user(&web.uid).map_err(|_| status(StatusCode::UNAUTHORIZED))
}

/// Changes the signed in account's profile under its lock (see [`crate::storage::Storage::modify_user`]); a change
/// that answers with its own response writes nothing.
fn edit_user<T>(app: &S, web: &Web, change: impl FnOnce(&mut User) -> Result<T, Response>) -> Result<T, Response> {
    load_user(app, web)?;
    app.st.modify_user_or(&web.uid, change).map_err(err500)?
}

async fn list_integrations(State(app): State<S>, web: Web) -> Response {
    match load_user(&app, &web) {
        Ok(u) => Json(u.integrations.iter().map(|i| i.to_ui_json()).collect::<Vec<_>>()).into_response(),
        Err(r) => r,
    }
}

/// A local directory integration reads the server's disk, so it can only be set up in the profile file.
fn warn_localfs(int: &IntegrationConfig) -> Response {
    let yaml = serde_yaml::to_string(&json!({"integrations": [int]})).unwrap_or_default();
    err_json(StatusCode::FORBIDDEN, format!("To avoid security issues with local directory integration, you have to manually edit your .userprofile file:\n\n{yaml}"))
}

async fn create_integration(State(app): State<S>, web: Web, body: Bytes) -> Response {
    let mut int = match parse_json::<Value>(&body).and_then(|v| IntegrationConfig::from_ui_json(v).map_err(bad_req)) {
        Ok(i) => i,
        Err(r) => return r,
    };
    int.id = uuid::Uuid::new_v4().to_string();
    if int.provider == integrations::LOCALFS {
        return warn_localfs(&int);
    }
    if integrations::cloud::Kind::of(&int.provider).is_some() {
        return bad_req("this kind is added by connecting your account: choose Connect");
    }
    if int.provider == integrations::OBSIDIAN_FILES || integrations::RETIRED.contains(&int.provider.as_str()) {
        return bad_req("the Obsidian page lists the vault under Import files; Send to vault puts pages into it");
    }
    if int.provider == integrations::SMB {
        if let Err(e) = crate::smb::validate(&int) {
            return bad_req(e);
        }
    }
    match edit_user(&app, &web, |user| {
        user.integrations.push(int.clone());
        Ok(())
    }) {
        Ok(()) => Json(int.to_ui_json()).into_response(),
        Err(r) => r,
    }
}

async fn get_integration(State(app): State<S>, web: Web, Path(intid): Path<String>) -> Response {
    let user = match load_user(&app, &web) {
        Ok(u) => u,
        Err(r) => return r,
    };
    match user.integrations.iter().find(|i| i.id == sanitize(&intid)) {
        Some(i) => Json(i.to_ui_json()).into_response(),
        None => status(StatusCode::NOT_FOUND),
    }
}

async fn update_integration(State(app): State<S>, web: Web, Path(intid): Path<String>, body: Bytes) -> Response {
    let mut int = match parse_json::<Value>(&body).and_then(|v| IntegrationConfig::from_ui_json(v).map_err(bad_req)) {
        Ok(i) => i,
        Err(r) => return r,
    };
    if int.provider == integrations::LOCALFS {
        return warn_localfs(&int);
    }
    let intid = sanitize(&intid);
    let saved = edit_user(&app, &web, |user| {
        let Some(slot) = user.integrations.iter_mut().find(|i| i.id == intid) else { return Err(status(StatusCode::NOT_FOUND)) };
        // an existing local directory integration can not be repointed from the ui either
        if slot.provider == integrations::LOCALFS {
            return Err(warn_localfs(&int));
        }
        int.id = slot.id.clone();
        // a connected account keeps its tokens: the web ui never sees them
        if integrations::cloud::Kind::of(&slot.provider).is_some() {
            int.provider = slot.provider.clone();
            int.refreshtoken = std::mem::take(&mut slot.refreshtoken);
            int.accesstoken = std::mem::take(&mut slot.accesstoken);
            integrations::cloud::forget(&web.uid, &int.id);
        }
        // the web ui never has a password or token: an empty one keeps the saved one
        if integrations::cloud::Kind::of(&slot.provider).is_none() {
            if let Err(e) = int.keep_secrets_of(slot) {
                return Err(bad_req(e));
            }
        }
        if int.provider == integrations::SMB {
            if let Err(e) = crate::smb::validate(&int) {
                return Err(bad_req(e));
            }
        }
        *slot = int.clone();
        Ok(int.to_ui_json())
    });
    match saved {
        Ok(json) => Json(json).into_response(),
        Err(r) => r,
    }
}

async fn delete_integration(State(app): State<S>, web: Web, Path(intid): Path<String>) -> Response {
    let intid = sanitize(&intid);
    let removed = edit_user(&app, &web, |user| {
        let before = user.integrations.len();
        user.integrations.retain(|i| i.id != intid);
        if user.integrations.len() == before {
            return Err(status(StatusCode::NOT_FOUND));
        }
        Ok(())
    });
    match removed {
        Ok(()) => {
            integrations::cloud::forget(&web.uid, &intid);
            status(StatusCode::ACCEPTED)
        }
        Err(r) => r,
    }
}

fn provider_for(app: &S, web: &Web, intid: &str) -> Result<integrations::StorageProvider, Response> {
    let user = app.st.get_user(&web.uid).map_err(err500)?;
    integrations::storage_provider(&user, &sanitize(intid), &app.obsidian).map_err(err500)
}

async fn explore_integration(State(app): State<S>, web: Web, Path((intid, path)): Path<(String, String)>) -> Response {
    let provider = match provider_for(&app, &web, &intid) {
        Ok(p) => p,
        Err(r) => return r,
    };
    let folder = match sanitize(&path) {
        f if f.is_empty() => "root".to_string(),
        f => f,
    };
    match provider.list(&folder, 2).await {
        Ok(f) => Json(f).into_response(),
        Err(e) => err500(e),
    }
}

async fn metadata_integration(State(app): State<S>, web: Web, Path((intid, path)): Path<(String, String)>) -> Response {
    match provider_for(&app, &web, &intid).and_then(|p| p.metadata(&sanitize(&path)).map_err(err500)) {
        Ok(m) => Json(m).into_response(),
        Err(r) => r,
    }
}

async fn download_integration(State(app): State<S>, web: Web, Path((intid, path)): Path<(String, String)>) -> Response {
    let provider = match provider_for(&app, &web, &intid) {
        Ok(p) => p,
        Err(r) => return r,
    };
    match provider.download(&sanitize(&path)).await {
        Ok(dl) => download_response(dl, "application/octet-stream"),
        Err(e) => err500(e),
    }
}

// ---- screenshare viewer

async fn screenshare_join_active(State(app): State<S>, web: Web) -> Response {
    match app.rooms.find_active_room(&web.uid) {
        Some(room_id) => Json(json!({"roomId": room_id, "clients": app.rooms.clients(&room_id), "iceServers": app.cfg.ice_servers})).into_response(),
        None => err_json(StatusCode::NOT_FOUND, "no active room"),
    }
}

async fn screenshare_get_room(State(app): State<S>, web: Web, Path(room): Path<String>) -> Response {
    match app.rooms.room_info(&room) {
        Some((created, clients)) if app.rooms.room_owner(&room).as_deref() == Some(web.uid.as_str()) => Json(json!({"roomId": room, "createdAt": rfc3339nano(created), "clients": clients})).into_response(),
        _ => err_json(StatusCode::NOT_FOUND, "room not found"),
    }
}

/// Asks the tablet for a webrtc offer and waits (long poll) until it and its ice candidates arrived.
async fn screenshare_get_offer(State(app): State<S>, web: Web) -> Response {
    let client_id = web.browser_id.clone();
    let Some(room_id) = app.rooms.find_active_room(&web.uid) else { return err_json(StatusCode::NOT_FOUND, "no active room") };
    let request = json!({"type": "request-offer", "clientId": client_id});
    app.rooms.add_broadcast(&room_id, &client_id, request.clone());
    app.hub.notify_screenshare(&web.uid, &client_id, &json!({"type": "request-offer", "clientId": client_id, "sourceDeviceID": client_id}));
    // tablets on 3.27+ listen on mqtt instead of the notification socket
    if app.mqtt.has_connected_client(&web.uid) {
        if let Some(owner) = app.rooms.clients(&room_id).into_iter().find(|c| c.is_owner) {
            let msg = json!({"type": "broadcast", "clientId": client_id, "payload": request});
            app.mqtt.publish_signaling(&web.uid, &owner.client_id, msg.to_string().as_bytes());
        }
    }
    match app.rooms.wait_for_offer(&room_id, 1, Duration::from_secs(30)).await {
        Some(msgs) => Json(json!({"roomId": room_id, "messages": msgs, "iceServers": app.cfg.ice_servers})).into_response(),
        None => err_json(StatusCode::GATEWAY_TIMEOUT, "timeout waiting for offer"),
    }
}

async fn screenshare_send_answer(State(app): State<S>, web: Web, Path(room): Path<String>, body: Bytes) -> Response {
    if app.rooms.room_owner(&room).as_deref() != Some(web.uid.as_str()) {
        return err_json(StatusCode::NOT_FOUND, "room not found");
    }
    let Ok(msg) = serde_json::from_slice::<DirectMessage>(&body) else { return bad_req("invalid body") };
    if !msg.payload.is_object() {
        return bad_req("invalid payload");
    }
    let client_id = web.browser_id.clone();
    app.rooms.add_direct(&room, &client_id, &msg.target_client_id, msg.payload.clone());
    let mut inner = msg.payload.clone();
    inner["sourceDeviceID"] = json!(client_id);
    app.hub.notify_screenshare(&web.uid, &client_id, &inner);
    if app.mqtt.has_connected_client(&web.uid) {
        let out = json!({"type": "direct", "clientId": client_id, "payload": msg.payload});
        app.mqtt.publish_signaling(&web.uid, &msg.target_client_id, out.to_string().as_bytes());
    }
    status(StatusCode::ACCEPTED)
}

async fn screenshare_delete_room(State(app): State<S>, web: Web, Path(_room): Path<String>) -> StatusCode {
    app.rooms.delete_all_for_user(&web.uid);
    StatusCode::NO_CONTENT
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A password change, by the account or by an administrator, closes the account's open web ui MQTT sessions at
    /// once; its devices' sessions stay.
    #[tokio::test]
    async fn a_password_change_closes_the_web_ui_s_mqtt_sessions() {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = crate::config::Config::for_tests();
        cfg.data_dir = dir.path().to_path_buf();
        let app = super::super::App::new(std::sync::Arc::new(cfg)).unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let router = super::super::router(app.clone()).into_make_service_with_connect_info::<std::net::SocketAddr>();
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        let http = reqwest::Client::new();
        let login = |pw: &'static str| http.post(format!("{base}/ui/api/login")).json(&json!({"email": "owner", "password": pw})).send();
        let token = login("a-test-password").await.unwrap().text().await.unwrap();
        let closed = |rx: &mut tokio::sync::mpsc::Receiver<_>| matches!(rx.try_recv(), Err(tokio::sync::mpsc::error::TryRecvError::Disconnected));
        // nothing changed: nothing closes
        let mut web = app.mqtt.fake_session("owner", "");
        let mut tablet = app.mqtt.fake_session("owner", "tablet1");
        let r = http.post(format!("{base}/ui/api/profile")).bearer_auth(&token).json(&json!({"userid": "owner", "currentPassword": "a-test-password"})).send().await.unwrap();
        assert!(r.status().is_success(), "{}", r.status());
        assert!(!closed(&mut web));
        // the account's own change
        let r = http.post(format!("{base}/ui/api/profile")).bearer_auth(&token).json(&json!({"userid": "owner", "currentPassword": "a-test-password", "newPassword": "another-test-password"})).send().await.unwrap();
        assert!(r.status().is_success(), "{}", r.status());
        assert!(closed(&mut web), "the web ui's MQTT session ends");
        assert!(!closed(&mut tablet), "the tablet's stays");
        // an administrator's change of it
        let token = login("another-test-password").await.unwrap().text().await.unwrap();
        let mut web = app.mqtt.fake_session("owner", "");
        let r = http.put(format!("{base}/ui/api/users")).bearer_auth(&token).json(&json!({"userid": "owner", "newpassword": "a-third-test-password"})).send().await.unwrap();
        assert_eq!(r.status(), StatusCode::ACCEPTED);
        assert!(closed(&mut web), "an administrator's change closes it too");
        assert!(!closed(&mut tablet));
        assert!(login("a-third-test-password").await.unwrap().status().is_success());
        // the last administrator can not demote themselves, also by their name in other letters (one folder where the
        // file system ignores case): the profile as loaded says whose it is
        let token = login("a-third-test-password").await.unwrap().text().await.unwrap();
        for name in ["owner", "OWNER", "Owner"] {
            let r = http.put(format!("{base}/ui/api/users")).bearer_auth(&token).json(&json!({"userid": name, "isAdmin": false})).send().await.unwrap();
            assert_ne!(r.status(), StatusCode::ACCEPTED, "{name}");
            assert!(app.st.get_user("owner").unwrap().is_admin, "{name}: still an administrator");
        }
    }

    /// A web upload is held to the size cap, counted over all its files, and to the disk floor; a refused one leaves
    /// no document and no partial file.
    #[tokio::test]
    async fn a_web_upload_stays_within_the_cap_and_the_floor() {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = crate::config::Config::for_tests();
        cfg.data_dir = dir.path().to_path_buf();
        let app = super::super::App::new(std::sync::Arc::new(cfg)).unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let router = super::super::router(app.clone()).into_make_service_with_connect_info::<std::net::SocketAddr>();
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        let http = reqwest::Client::new();
        let token = http.post(format!("{base}/ui/api/login")).json(&json!({"email": "owner", "password": "a-test-password"})).send().await.unwrap().text().await.unwrap();
        let upload = |sizes: &[usize]| {
            let mut form = reqwest::multipart::Form::new().text("parent", "root");
            for (i, n) in sizes.iter().enumerate() {
                let mut pdf = b"%PDF-1.4\n".to_vec();
                pdf.resize(*n, b' ');
                form = form.part("file", reqwest::multipart::Part::bytes(pdf).file_name(format!("Doc {i}.pdf")));
            }
            http.post(format!("{base}/ui/api/documents/upload")).bearer_auth(&token).multipart(form).send()
        };
        let names = || -> Vec<String> {
            let t = app.st.cached_tree("owner").unwrap();
            t.docs.iter().map(|d| d.meta.document_name.clone()).collect()
        };
        let leftovers = || std::fs::read_dir(app.st.blob_dir("owner").unwrap()).map(|d| d.filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().starts_with(".tmp-")).count()).unwrap_or(0);
        *app.st.fake_cap.lock().unwrap() = Some(2 << 20);
        // each file is under the cap, both together are not
        let r = upload(&[3 << 19, 3 << 19]).await.unwrap();
        assert_eq!(r.status(), StatusCode::PAYLOAD_TOO_LARGE);
        assert!(r.json::<Value>().await.unwrap()["error"].as_str().unwrap().contains("the most this server takes"));
        assert!(names().is_empty(), "nothing of a refused upload is kept");
        assert_eq!(leftovers(), 0);
        assert_eq!(upload(&[1 << 20]).await.unwrap().status(), StatusCode::OK);
        assert_eq!(names(), vec!["Doc 0".to_string()]);
        // the disk below its floor
        *app.st.fake_free.lock().unwrap() = Some(0);
        let r = upload(&[1 << 10]).await.unwrap();
        assert_eq!(r.status(), StatusCode::INSUFFICIENT_STORAGE);
        assert!(r.json::<Value>().await.unwrap()["error"].as_str().unwrap().contains("free"));
        assert_eq!(names().len(), 1);
        assert_eq!(leftovers(), 0);
    }

    /// A client that goes away in the middle of an upload leaves no file behind, neither the one it was sending nor
    /// one it had sent before it.
    #[tokio::test]
    async fn an_upload_cut_off_leaves_no_files() {
        use tokio::io::AsyncWriteExt;
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = crate::config::Config::for_tests();
        cfg.data_dir = dir.path().to_path_buf();
        let app = super::super::App::new(std::sync::Arc::new(cfg)).unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let router = super::super::router(app.clone()).into_make_service_with_connect_info::<std::net::SocketAddr>();
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        let http = reqwest::Client::new();
        let token = http.post(format!("http://{addr}/ui/api/login")).json(&json!({"email": "owner", "password": "a-test-password"})).send().await.unwrap().text().await.unwrap();
        let leftovers = || std::fs::read_dir(app.st.blob_dir("owner").unwrap()).map(|d| d.filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().starts_with(".tmp-")).count()).unwrap_or(0);
        let mut body = Vec::new();
        body.extend_from_slice(b"--b\r\nContent-Disposition: form-data; name=\"file\"; filename=\"One.pdf\"\r\n\r\n%PDF-1.4\n");
        body.extend(std::iter::repeat_n(b' ', 1 << 20));
        body.extend_from_slice(b"\r\n--b\r\nContent-Disposition: form-data; name=\"file\"; filename=\"Two.pdf\"\r\n\r\n%PDF-1.4\n");
        body.extend(std::iter::repeat_n(b' ', 1 << 20));
        let mut c = tokio::net::TcpStream::connect(addr).await.unwrap();
        let head = format!("POST /ui/api/documents/upload HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {token}\r\nContent-Type: multipart/form-data; boundary=b\r\nContent-Length: {}\r\n\r\n", body.len() + (8 << 20));
        c.write_all(head.as_bytes()).await.unwrap();
        c.write_all(&body).await.unwrap();
        c.flush().await.unwrap();
        // both files have begun on the server's disk
        for _ in 0..400 {
            if leftovers() == 2 {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        assert_eq!(leftovers(), 2, "the upload is under way");
        drop(c);
        for _ in 0..400 {
            if leftovers() == 0 {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        assert_eq!(leftovers(), 0, "the files of an upload cut off are removed");
    }

    /// An upload cancelled over HTTP/2 (its stream reset) leaves no file behind either.
    #[tokio::test]
    async fn an_upload_cancelled_over_http2_leaves_no_files() {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = crate::config::Config::for_tests();
        cfg.data_dir = dir.path().to_path_buf();
        let app = super::super::App::new(std::sync::Arc::new(cfg)).unwrap();
        let handle = axum_server::Handle::new();
        let h = handle.clone();
        let router = super::super::router(app.clone());
        tokio::spawn(async move { crate::listen::serve(router, "127.0.0.1:0".parse().unwrap(), None, h, crate::listen::Limits::default(), crate::listen::no_proxies()).await.unwrap() });
        let addr = handle.listening().await.unwrap();
        let token = reqwest::Client::new().post(format!("http://{addr}/ui/api/login")).json(&json!({"email": "owner", "password": "a-test-password"})).send().await.unwrap().text().await.unwrap();
        let leftovers = || std::fs::read_dir(app.st.blob_dir("owner").unwrap()).map(|d| d.filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().starts_with(".tmp-")).count()).unwrap_or(0);
        let tcp = tokio::net::TcpStream::connect(addr).await.unwrap();
        let (client, conn) = h2::client::handshake(tcp).await.unwrap();
        tokio::spawn(async move {
            let _ = conn.await;
        });
        let mut client = client.ready().await.unwrap();
        let req = http::Request::post(format!("http://{addr}/ui/api/documents/upload"))
            .header("authorization", format!("Bearer {token}"))
            .header("content-type", "multipart/form-data; boundary=b")
            .body(())
            .unwrap();
        let (_answer, mut body) = client.send_request(req, false).unwrap();
        let mut part = Vec::new();
        part.extend_from_slice(b"--b\r\nContent-Disposition: form-data; name=\"file\"; filename=\"One.pdf\"\r\n\r\n%PDF-1.4\n");
        part.extend(std::iter::repeat_n(b' ', 64 << 10));
        part.extend_from_slice(b"\r\n--b\r\nContent-Disposition: form-data; name=\"file\"; filename=\"Two.pdf\"\r\n\r\n%PDF-1.4\n");
        part.extend(std::iter::repeat_n(b' ', 32 << 10));
        body.send_data(part.into(), false).unwrap();
        for _ in 0..400 {
            if leftovers() == 2 {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        assert_eq!(leftovers(), 2, "the upload is under way");
        body.send_reset(h2::Reason::CANCEL);
        for _ in 0..400 {
            if leftovers() == 0 {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        assert_eq!(leftovers(), 0, "the files of an upload whose stream was reset are removed");
        handle.shutdown();
    }

    /// The first account is made only with the setup code from the log, once.
    #[tokio::test]
    async fn the_first_account_needs_the_setup_code() {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = crate::config::Config::for_tests();
        cfg.data_dir = dir.path().to_path_buf();
        cfg.first_account_needs_code = true;
        let app = crate::api::App::new(std::sync::Arc::new(cfg)).unwrap();
        let addr: SocketAddr = "192.0.2.9:4000".parse().unwrap();
        let try_login = |body: Value| login(State(app.clone()), ConnectInfo(addr), HeaderMap::new(), Bytes::from(serde_json::to_vec(&body).unwrap()));
        let needs = |app: &crate::api::S| app.create_first_user.load(Ordering::SeqCst);
        assert_eq!(try_login(json!({"email": "intruder", "password": "x"})).await.status(), StatusCode::FORBIDDEN);
        assert_eq!(try_login(json!({"email": "intruder", "password": "x", "setup_code": "AAAA-BBBB-CCCC"})).await.status(), StatusCode::FORBIDDEN);
        assert!(needs(&app) && app.st.get_user("intruder").is_err(), "a refused attempt makes no account");
        // the code as the log shows it, typed in lower case without dashes
        let typed = app.setup_code.replace('-', "").to_lowercase();
        assert_eq!(try_login(json!({"email": "owner", "password": "pw", "setup_code": typed})).await.status(), StatusCode::OK);
        assert!(!needs(&app) && app.st.get_user("owner").unwrap().is_admin);
        // once made, the code opens nothing more
        let again = try_login(json!({"email": "second", "password": "pw", "setup_code": app.setup_code.clone()})).await;
        assert_eq!(again.status(), StatusCode::UNAUTHORIZED);
        assert!(app.st.get_user("second").is_err());
    }

    /// A server whose account folders exist but do not parse does not offer the first account again.
    #[test]
    fn the_first_account_window_fails_closed() {
        let dir = tempfile::tempdir().unwrap();
        let users = dir.path().join("users");
        assert!(crate::api::no_accounts(&users), "no users folder yet");
        std::fs::create_dir_all(&users).unwrap();
        assert!(crate::api::no_accounts(&users), "an empty users folder");
        std::fs::create_dir_all(users.join("owner")).unwrap();
        std::fs::write(users.join("owner").join(".userprofile"), "not a profile").unwrap();
        assert!(!crate::api::no_accounts(&users), "an account folder counts even when its profile does not parse");
    }

    #[test]
    fn a_setup_code_is_compared_as_typed() {
        assert!(crate::api::setup_code_matches(" abcd efgh-jkLM ", "ABCD-EFGH-JKLM"));
        assert!(!crate::api::setup_code_matches("ABCD-EFGH-JKLN", "ABCD-EFGH-JKLM"));
        assert!(!crate::api::setup_code_matches("ABCD-EFGH", "ABCD-EFGH-JKLM"));
        assert!(!crate::api::setup_code_matches("", ""));
    }

    /// What a failed sign-in writes to the log: the address for fail2ban, never a name typed for no account.
    #[tokio::test]
    async fn a_failed_login_logs_no_typed_name() {
        let (_dir, st) = crate::storage::testutil::storage();
        st.register_user(&User::new("owner", "the-right-password").unwrap()).unwrap();
        let app = crate::api::App::new(st.cfg.clone()).unwrap();
        let said = std::sync::Arc::new(std::sync::Mutex::new(Vec::<u8>::new()));
        let sink = said.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_ansi(false)
            .with_writer(move || Sink(sink.clone()))
            .finish();
        let _log = tracing::subscriber::set_default(subscriber);
        let addr: SocketAddr = "192.0.2.7:4000".parse().unwrap();
        let try_login = |email: &str, password: &str| {
            let body = Bytes::from(serde_json::to_vec(&json!({"email": email, "password": password})).unwrap());
            login(State(app.clone()), ConnectInfo(addr), HeaderMap::new(), body)
        };
        assert_eq!(try_login("typed-password-in-name-field", "x").await.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(try_login("owner", "wrong").await.status(), StatusCode::UNAUTHORIZED);
        let log = String::from_utf8(said.lock().unwrap().clone()).unwrap();
        assert!(log.contains("no such account, login failed ip: 192.0.2.7"), "{log}");
        assert!(log.contains("wrong password for: owner, login failed ip: 192.0.2.7"), "{log}");
        assert!(!log.contains("typed-password-in-name-field"), "{log}");
    }

    struct Sink(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);
    impl std::io::Write for Sink {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    fn doc(id: &str, name: &str, typ: &str, parent: &str) -> InternalDoc {
        InternalDoc { thumb: false, id: id.into(), last_modified: zero_time(), typ: typ.into(), file_type: "pdf".into(), name: name.into(), parent: parent.into(), size: 1 }
    }

    /// A reMarkable document uploaded again is refused with its id; with `copy=yes` it is imported beside it under a
    /// new id, and the old one is untouched.
    #[tokio::test]
    async fn an_upload_as_a_copy_keeps_the_old_document() {
        use std::io::Write;
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = crate::config::Config::for_tests();
        cfg.data_dir = dir.path().to_path_buf();
        let app = super::super::App::new(std::sync::Arc::new(cfg)).unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let router = super::super::router(app.clone()).into_make_service_with_connect_info::<std::net::SocketAddr>();
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        let http = reqwest::Client::new();
        let token = http.post(format!("{base}/ui/api/login")).json(&json!({"email": "owner", "password": "a-test-password"})).send().await.unwrap().text().await.unwrap();
        let id = "5e5e5e5e-0000-4000-8000-0000000c0b1e";
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let opts = zip::write::SimpleFileOptions::default();
        zip.start_file(format!("{id}.metadata"), opts).unwrap();
        zip.write_all(br#"{"visibleName": "Notes", "type": "DocumentType", "parent": ""}"#).unwrap();
        zip.start_file(format!("{id}.content"), opts).unwrap();
        zip.write_all(br#"{"fileType": "notebook", "formatVersion": 2, "cPages": {"pages": []}}"#).unwrap();
        let rmdoc = zip.finish().unwrap().into_inner();
        let upload = |copy: bool| {
            let mut form = reqwest::multipart::Form::new().text("parent", "root");
            if copy {
                form = form.text("copy", "yes");
            }
            let form = form.part("file", reqwest::multipart::Part::bytes(rmdoc.clone()).file_name("Notes.rmdoc"));
            http.post(format!("{base}/ui/api/documents/upload")).bearer_auth(&token).multipart(form).send()
        };
        assert_eq!(upload(false).await.unwrap().status(), 200);
        let again = upload(false).await.unwrap();
        assert_eq!(again.status(), 409);
        assert_eq!(again.json::<Value>().await.unwrap()["docId"], id);
        let copied = upload(true).await.unwrap();
        assert_eq!(copied.status(), 200);
        let new_id = copied.json::<Value>().await.unwrap()[0]["ID"].as_str().unwrap().to_string();
        assert_ne!(new_id, id);
        let tree: Value = http.get(format!("{base}/ui/api/documents")).bearer_auth(&token).send().await.unwrap().json().await.unwrap();
        let mut ids: Vec<&str> = tree["Entries"].as_array().unwrap().iter().filter(|e| e["name"] == "Notes").map(|e| e["id"].as_str().unwrap()).collect();
        ids.sort();
        let mut want = vec![id, new_id.as_str()];
        want.sort();
        assert_eq!(ids, want, "the copy is beside the old document");
        // each keeps its own files: the copy, with the same pages, does not take the place of the old one's index
        let t = app.st.cached_tree("owner").unwrap();
        for d in [id, new_id.as_str()] {
            let doc = t.find_doc(d).unwrap();
            assert!(doc.files.iter().all(|f| f.entry_name.starts_with(d)), "{d}: {:?}", doc.files.iter().map(|f| &f.entry_name).collect::<Vec<_>>());
        }
        // and the old one goes to the trash alone
        let moved = http.patch(format!("{base}/ui/api/documents/{id}/parent")).bearer_auth(&token).json(&json!({"parent": "trash"})).send().await.unwrap();
        assert_eq!(moved.status(), 200);
        let tree: Value = http.get(format!("{base}/ui/api/documents")).bearer_auth(&token).send().await.unwrap().json().await.unwrap();
        let names = |k: &str| tree[k].as_array().map(|a| a.iter().map(|e| e["id"].as_str().unwrap().to_string()).collect::<Vec<_>>()).unwrap_or_default();
        assert_eq!((names("Entries"), names("Trash")), (vec![new_id.clone()], vec![id.to_string()]));
    }

    /// A row's picture is the tablet's own of the first page, for the owner only: 304 while it is the same picture,
    /// 404 for another user's document, one without a picture, or a picture that is no PNG or too large.
    #[tokio::test]
    async fn a_document_s_first_page_picture_is_its_owner_s_alone() {
        use std::io::Write;
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = crate::config::Config::for_tests();
        cfg.data_dir = dir.path().to_path_buf();
        let app = super::super::App::new(std::sync::Arc::new(cfg)).unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let router = super::super::router(app.clone()).into_make_service_with_connect_info::<std::net::SocketAddr>();
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        let http = reqwest::Client::new();
        let login = |who: &'static str, pass: &'static str| http.post(format!("{base}/ui/api/login")).json(&json!({"email": who, "password": pass})).send();
        let token = login("owner", "a-test-password").await.unwrap().text().await.unwrap();
        let made = http.post(format!("{base}/ui/api/users")).bearer_auth(&token).json(&json!({"userid": "friend", "email": "friend@example.com", "newPassword": "another-test-password"})).send().await.unwrap();
        assert!(made.status().is_success(), "{}", made.status());
        let friend = login("friend", "another-test-password").await.unwrap().text().await.unwrap();
        let png = |shade: u8| {
            let mut out = Vec::new();
            image::DynamicImage::ImageLuma8(image::GrayImage::from_pixel(4, 5, image::Luma([shade]))).write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).unwrap();
            out
        };
        // pages "b" then "a" in the file, "a" first by its place
        let upload = |id: &'static str, name: &'static str, first: Vec<u8>, second: Vec<u8>| {
            let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
            let opts = zip::write::SimpleFileOptions::default();
            zip.start_file(format!("{id}.metadata"), opts).unwrap();
            zip.write_all(format!(r#"{{"visibleName": "{name}", "type": "DocumentType", "parent": ""}}"#).as_bytes()).unwrap();
            zip.start_file(format!("{id}.content"), opts).unwrap();
            zip.write_all(br#"{"fileType": "notebook", "formatVersion": 2, "cPages": {"pages": [{"id": "b", "idx": {"value": "bb"}}, {"id": "a", "idx": {"value": "ba"}}]}}"#).unwrap();
            zip.start_file(format!("{id}.thumbnails/a.png"), opts).unwrap();
            zip.write_all(&first).unwrap();
            zip.start_file(format!("{id}.thumbnails/b.png"), opts).unwrap();
            zip.write_all(&second).unwrap();
            let form = reqwest::multipart::Form::new().text("parent", "root").part("file", reqwest::multipart::Part::bytes(zip.finish().unwrap().into_inner()).file_name(format!("{name}.rmdoc")));
            http.post(format!("{base}/ui/api/documents/upload")).bearer_auth(&token).multipart(form).send()
        };
        let id = "5e5e5e5e-0000-4000-8000-00000000f1a5";
        assert_eq!(upload(id, "Sketch", png(10), png(200)).await.unwrap().status(), 200);
        let pic = |id: &str, who: &str| http.get(format!("{base}/ui/api/documents/{id}/thumbnail")).bearer_auth(who.to_string()).send();
        let got = pic(id, &token).await.unwrap();
        assert_eq!(got.status(), 200);
        assert_eq!(got.headers()["content-type"], "image/png");
        assert_eq!(got.headers()["cache-control"], "private, no-cache");
        let etag = got.headers()["etag"].to_str().unwrap().to_string();
        assert_eq!(got.bytes().await.unwrap().to_vec(), png(10), "the first page's picture");
        let again = http.get(format!("{base}/ui/api/documents/{id}/thumbnail")).bearer_auth(&token).header("if-none-match", &etag).send().await.unwrap();
        assert_eq!(again.status(), 304, "the same picture is not sent again");
        assert_eq!(pic(id, &friend).await.unwrap().status(), 404, "another user's document has no picture for this user");
        assert_eq!(pic("not an id", &token).await.unwrap().status(), 404);
        let tree: Value = http.get(format!("{base}/ui/api/documents")).bearer_auth(&token).send().await.unwrap().json().await.unwrap();
        assert_eq!(tree["Entries"][0]["thumb"], true, "{tree}");
        // a first page whose picture is no PNG, or larger than the cap, has none
        let id2 = "5e5e5e5e-0000-4000-8000-00000000f1a6";
        assert_eq!(upload(id2, "Not a picture", b"<svg/>".to_vec(), png(1)).await.unwrap().status(), 200);
        assert_eq!(pic(id2, &token).await.unwrap().status(), 404);
        let id3 = "5e5e5e5e-0000-4000-8000-00000000f1a7";
        let mut huge = png(1);
        huge.resize(crate::storage::docs15::THUMBNAIL_MAX as usize + 1, 0);
        assert_eq!(upload(id3, "Too large", huge, png(1)).await.unwrap().status(), 200);
        assert_eq!(pic(id3, &token).await.unwrap().status(), 404);

        // a sync 1.5 tablet uploads no pictures: a notebook's first page is drawn here instead, as an SVG of its ink
        // and its typed text
        let ink = std::fs::read(format!("{}/tests/fixtures/rm6/writing_tools.rm", env!("CARGO_MANIFEST_DIR"))).unwrap();
        let pages = |id: &'static str, name: &'static str, kind: &'static str, first: Vec<u8>| {
            let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
            let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
            zip.start_file(format!("{id}.metadata"), opts).unwrap();
            zip.write_all(format!(r#"{{"visibleName": "{name}", "type": "DocumentType", "parent": ""}}"#).as_bytes()).unwrap();
            zip.start_file(format!("{id}.content"), opts).unwrap();
            zip.write_all(format!(r#"{{"fileType": "{kind}", "formatVersion": 2, "cPages": {{"pages": [{{"id": "b", "idx": {{"value": "bb"}}}}, {{"id": "a", "idx": {{"value": "ba"}}}}]}}}}"#).as_bytes()).unwrap();
            zip.start_file(format!("{id}/a.rm"), opts).unwrap();
            zip.write_all(&first).unwrap();
            zip.start_file(format!("{id}/b.rm"), opts).unwrap();
            zip.write_all(b"reMarkable .lines file, version=6          ").unwrap();
            let form = reqwest::multipart::Form::new().text("parent", "root").part("file", reqwest::multipart::Part::bytes(zip.finish().unwrap().into_inner()).file_name(format!("{name}.rmdoc")));
            http.post(format!("{base}/ui/api/documents/upload")).bearer_auth(&token).multipart(form).send()
        };
        let drawn = "5e5e5e5e-0000-4000-8000-00000000f1b1";
        assert_eq!(pages(drawn, "Written", "notebook", ink.clone()).await.unwrap().status(), 200);
        let got = pic(drawn, &token).await.unwrap();
        assert_eq!(got.status(), 200);
        assert_eq!(got.headers()["content-type"], "image/svg+xml");
        assert!(got.headers()["content-security-policy"].to_str().unwrap().contains("sandbox"), "{:?}", got.headers());
        let etag = got.headers()["etag"].to_str().unwrap().to_string();
        assert!(etag.starts_with(&format!("\"ink2-{}-", crate::pages::fonts().tag())), "{etag}");
        let svg = got.text().await.unwrap();
        assert!(svg.starts_with("<svg") && svg.contains("<path"), "the first page's ink: {}", &svg[..svg.len().min(200)]);
        let again = http.get(format!("{base}/ui/api/documents/{drawn}/thumbnail")).bearer_auth(&token).header("if-none-match", &etag).send().await.unwrap();
        assert_eq!(again.status(), 304, "a page the browser has is not drawn again");
        assert_eq!(pic(drawn, &friend).await.unwrap().status(), 404);
        // a page of typed text shows its letters, as outlines in the server's fonts, never as text
        let typed = "5e5e5e5e-0000-4000-8000-00000000f1b4";
        let page = rmapi::lines::page_with_markdown("# Font reference\n- Typed", uuid::Uuid::nil()).unwrap();
        assert_eq!(pages(typed, "Typed", "notebook", page).await.unwrap().status(), 200);
        let svg = pic(typed, &token).await.unwrap().text().await.unwrap();
        assert_eq!(svg.matches("<use ").count(), "FontreferenceTyped".len(), "every letter is drawn: {svg}");
        assert!(!svg.contains("Font reference") && !svg.contains("Typed") && !svg.contains("<text"), "{svg}");
        // a PDF's page can not be drawn here, and a page over the cap is not read
        let pdf = "5e5e5e5e-0000-4000-8000-00000000f1b2";
        assert_eq!(pages(pdf, "A PDF", "pdf", ink.clone()).await.unwrap().status(), 200);
        assert_eq!(pic(pdf, &token).await.unwrap().status(), 404);
        let tree: Value = http.get(format!("{base}/ui/api/documents")).bearer_auth(&token).send().await.unwrap().json().await.unwrap();
        let flag = |name: &str| tree["Entries"].as_array().unwrap().iter().find(|e| e["name"] == name).map(|e| e["thumb"].clone()).unwrap();
        assert_eq!(flag("Written"), true);
        assert_eq!(flag("A PDF"), Value::Null, "no picture is asked for");
        let big = "5e5e5e5e-0000-4000-8000-00000000f1b3";
        let mut large = ink.clone();
        large.resize(crate::storage::docs15::PAGE_MAX as usize + 1, 0);
        assert_eq!(pages(big, "Large page", "notebook", large).await.unwrap().status(), 200);
        assert_eq!(pic(big, &token).await.unwrap().status(), 404);
    }

    /// A PDF's own file, for the list to draw its first page: the owner's alone, in the byte ranges asked for, sent
    /// as a download that runs nothing; 404 for another user and a malformed id.
    #[tokio::test]
    async fn a_pdf_s_own_file_is_sent_in_ranges_to_its_owner_alone() {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = crate::config::Config::for_tests();
        cfg.data_dir = dir.path().to_path_buf();
        let app = super::super::App::new(std::sync::Arc::new(cfg)).unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let router = super::super::router(app.clone()).into_make_service_with_connect_info::<std::net::SocketAddr>();
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        let http = reqwest::Client::new();
        let login = |who: &'static str, pass: &'static str| http.post(format!("{base}/ui/api/login")).json(&json!({"email": who, "password": pass})).send();
        let token = login("owner", "a-test-password").await.unwrap().text().await.unwrap();
        let made = http.post(format!("{base}/ui/api/users")).bearer_auth(&token).json(&json!({"userid": "friend", "email": "friend@example.com", "newPassword": "another-test-password"})).send().await.unwrap();
        assert!(made.status().is_success(), "{}", made.status());
        let friend = login("friend", "another-test-password").await.unwrap().text().await.unwrap();
        let pdf = crate::pages::tests::tiny_pdf(2);
        let form = reqwest::multipart::Form::new().text("parent", "root").part("file", reqwest::multipart::Part::bytes(pdf.clone()).file_name("Paper.pdf"));
        let up = http.post(format!("{base}/ui/api/documents/upload")).bearer_auth(&token).multipart(form).send().await.unwrap();
        assert_eq!(up.status(), 200);
        let id = up.json::<Value>().await.unwrap()[0]["ID"].as_str().unwrap().to_string();
        let file = |who: &str, range: Option<&str>| {
            let mut r = http.get(format!("{base}/ui/api/documents/{id}/file")).bearer_auth(who.to_string());
            if let Some(v) = range {
                r = r.header("range", v);
            }
            r.send()
        };
        let whole = http.get(format!("{base}/ui/api/documents/{id}/file")).bearer_auth(&token).header("accept-encoding", "gzip, br").send().await.unwrap();
        assert_eq!(whole.status(), 200);
        let h = whole.headers().clone();
        // its length, with no compression, so pdf.js can ask for byte ranges
        assert!(h.get("content-encoding").is_none() && h["content-length"] == pdf.len().to_string().as_str(), "{h:?}");
        assert_eq!((h["content-type"].to_str().unwrap(), h["accept-ranges"].to_str().unwrap(), h["content-disposition"].to_str().unwrap()), ("application/pdf", "bytes", "attachment"));
        assert!(h["content-security-policy"].to_str().unwrap().contains("sandbox"));
        assert_eq!(whole.bytes().await.unwrap().to_vec(), pdf, "the file as uploaded");
        let len = pdf.len();
        for (asked, from, to) in [("bytes=0-9", 0, 9), ("bytes=5-", 5, len - 1), ("bytes=-7", len - 7, len - 1), ("bytes=10-999999999", 10, len - 1)] {
            let part = file(&token, Some(asked)).await.unwrap();
            assert_eq!(part.status(), 206, "{asked}");
            assert_eq!(part.headers()["content-range"], format!("bytes {from}-{to}/{len}").as_str(), "{asked}");
            assert_eq!(part.bytes().await.unwrap().to_vec(), pdf[from..=to].to_vec(), "{asked}");
        }
        let past = file(&token, Some(&format!("bytes={len}-"))).await.unwrap();
        assert_eq!(past.status(), 416);
        assert_eq!(past.headers()["content-range"], format!("bytes */{len}").as_str());
        assert_eq!(file(&token, Some("bytes=0-1,4-5")).await.unwrap().status(), 200, "several ranges: the whole file");
        let etag = h["etag"].to_str().unwrap().to_string();
        let again = http.get(format!("{base}/ui/api/documents/{id}/file")).bearer_auth(&token).header("if-none-match", &etag).send().await.unwrap();
        assert_eq!(again.status(), 304);
        let older = http.get(format!("{base}/ui/api/documents/{id}/file")).bearer_auth(&token).header("range", "bytes=0-9").header("if-range", "\"another\"").send().await.unwrap();
        assert_eq!(older.status(), 200, "a range of another version is the whole file");
        assert_eq!(file(&friend, None).await.unwrap().status(), 404, "another user's PDF");
        assert_eq!(http.get(format!("{base}/ui/api/documents/not%20an%20id/file")).bearer_auth(&token).send().await.unwrap().status(), 404);
    }

    /// The web ui's sign-in answer is the claims, never the token; other clients still get the token.
    #[tokio::test]
    async fn the_page_gets_no_token() {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = crate::config::Config::for_tests();
        cfg.data_dir = dir.path().to_path_buf();
        let app = super::super::App::new(std::sync::Arc::new(cfg)).unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let router = super::super::router(app).into_make_service_with_connect_info::<std::net::SocketAddr>();
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        let http = reqwest::Client::new();
        let form = json!({"email": "owner", "password": "a-test-password"});
        let tool = http.post(format!("{base}/ui/api/login")).json(&form).send().await.unwrap().text().await.unwrap();
        assert_eq!(tool.split('.').count(), 3, "a script still gets the token: {tool}");
        let page = http.post(format!("{base}/ui/api/login")).header("accept", "application/json").json(&form).send().await.unwrap();
        let cookie = page.headers()[header::SET_COOKIE].to_str().unwrap().split(';').next().unwrap().to_string();
        let body = page.text().await.unwrap();
        assert!(!body.contains("eyJ") && !cookie.ends_with('='), "{body}");
        let claims: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(claims["UserID"], "owner");
        assert_eq!(claims["Roles"][0], "Admin");
        // the cookie alone signs the page's requests in
        let docs = http.get(format!("{base}/ui/api/documents")).header(header::COOKIE, cookie).send().await.unwrap();
        assert_eq!(docs.status(), 200);
    }

    #[test]
    fn the_client_is_the_rightmost_untrusted_address() {
        let ip = |s: &str| s.parse::<std::net::IpAddr>().unwrap();
        let headers = |pairs: &[(&'static str, &str)]| {
            let mut h = HeaderMap::new();
            for (k, v) in pairs {
                h.append(*k, v.parse().unwrap());
            }
            h
        };
        let mut cfg = crate::config::Config::for_tests();
        cfg.trusted_proxies = vec![(ip("127.0.0.1"), 32), (ip("10.0.0.0"), 8)];
        let spoofed = headers(&[("x-forwarded-for", "192.0.2.66, 203.0.113.9")]);
        // RM_TRUST_PROXY off: the connection's address
        assert_eq!(forwarded_client(&cfg, ip("127.0.0.1"), &spoofed), ip("127.0.0.1"));
        cfg.trust_proxy = true;
        // a peer that is not a listed proxy: its header is ignored
        assert_eq!(forwarded_client(&cfg, ip("198.51.100.4"), &spoofed), ip("198.51.100.4"));
        // nginx appended the real client to what the client sent: the rightmost is taken, not the client's own
        assert_eq!(forwarded_client(&cfg, ip("127.0.0.1"), &spoofed), ip("203.0.113.9"));
        // two trusted proxies in a row are skipped
        assert_eq!(forwarded_client(&cfg, ip("127.0.0.1"), &headers(&[("x-forwarded-for", "192.0.2.66"), ("x-forwarded-for", "203.0.113.9, 10.0.0.5")])), ip("203.0.113.9"));
        // junk ends the chain at the last address before it
        assert_eq!(forwarded_client(&cfg, ip("127.0.0.1"), &headers(&[("x-forwarded-for", "192.0.2.66, not-an-ip, 10.0.0.5")])), ip("10.0.0.5"));
        // X-Real-IP only without X-Forwarded-For, and only from a proxy
        assert_eq!(forwarded_client(&cfg, ip("127.0.0.1"), &headers(&[("x-real-ip", "203.0.113.7")])), ip("203.0.113.7"));
        assert_eq!(forwarded_client(&cfg, ip("198.51.100.4"), &headers(&[("x-real-ip", "127.0.0.1")])), ip("198.51.100.4"));
        assert_eq!(forwarded_client(&cfg, ip("::ffff:127.0.0.1"), &headers(&[])), ip("127.0.0.1"));
    }

    /// The register gate is this machine only: a forwarded "127.0.0.1" from a client does not open it, and neither
    /// does a proxy on this machine passing on a client from elsewhere.
    #[tokio::test]
    async fn registration_ignores_forwarded_addresses() {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = crate::config::Config::for_tests();
        cfg.data_dir = dir.path().to_path_buf();
        cfg.registration_open = true;
        cfg.trust_proxy = true;
        cfg.trusted_proxies = vec![("127.0.0.1".parse().unwrap(), 32)];
        let app = super::super::App::new(std::sync::Arc::new(cfg)).unwrap();
        let headers = |v: &str| {
            let mut h = HeaderMap::new();
            h.insert("x-forwarded-for", v.parse().unwrap());
            h
        };
        let body = Bytes::from_static(br#"{"email": "someone", "password": "a-test-password"}"#);
        let far: SocketAddr = "198.51.100.4:5000".parse().unwrap();
        let r = register(State(app.clone()), ConnectInfo(far), headers("127.0.0.1"), body.clone()).await;
        assert_eq!(r.status(), StatusCode::FORBIDDEN, "a forwarded address from a client");
        let proxy: SocketAddr = "127.0.0.1:5000".parse().unwrap();
        let r = register(State(app.clone()), ConnectInfo(proxy), headers("203.0.113.9"), body.clone()).await;
        assert_eq!(r.status(), StatusCode::FORBIDDEN, "a client from elsewhere through the proxy on this machine");
        let r = register(State(app.clone()), ConnectInfo(proxy), HeaderMap::new(), body.clone()).await;
        assert_eq!(r.status(), StatusCode::OK, "this machine");
    }

    #[test]
    fn sign_ins_are_limited_by_address_and_by_account() {
        let l = LoginLimits::default();
        for _ in 0..TRIES_PER_ADDRESS {
            assert!(l.wait("192.0.2.1", "owner").is_none());
            l.failed("192.0.2.1", "owner");
        }
        assert!(l.wait("192.0.2.1", "owner").is_some(), "the address is out of tries");
        assert!(l.wait("192.0.2.1", "someone-else").is_some(), "for every account");
        assert!(l.wait("198.51.100.2", "owner").is_none(), "another address still signs in to the account");
        // from many addresses the account itself runs out, its name as typed or as saved
        for i in 0..TRIES_PER_ACCOUNT {
            l.failed(&format!("203.0.113.{}", i % 200), "Owner");
        }
        assert!(l.wait("198.51.100.3", "owner").is_some());
        let left = l.wait("198.51.100.3", "owner").unwrap();
        assert!(left <= LOGIN_WINDOW && left > LOGIN_WINDOW - std::time::Duration::from_secs(60));
        l.succeeded("198.51.100.3", "owner");
        assert!(l.wait("198.51.100.3", "owner").is_none(), "a good sign-in clears the account");
    }

    /// After 10 failures from one address the next try is refused before any password is checked, with Retry-After;
    /// a password stored with the Go server's parameters is stored again with the current ones at a good sign-in.
    #[tokio::test]
    async fn the_login_limits_and_rehashes() {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = crate::config::Config::for_tests();
        cfg.data_dir = dir.path().to_path_buf();
        let app = super::super::App::new(std::sync::Arc::new(cfg)).unwrap();
        app.create_first_user.store(false, Ordering::SeqCst);
        let mut user = User::new("owner", "a-test-password").unwrap();
        user.password = crate::user::go_hash("a-test-password");
        assert!(user.needs_rehash());
        app.st.register_user(&user).unwrap();
        let try_login = |pw: &str, ip: &str| {
            let app = app.clone();
            let body = Bytes::from(serde_json::to_vec(&json!({"email": "owner", "password": pw})).unwrap());
            let addr: SocketAddr = format!("{ip}:5000").parse().unwrap();
            async move { login(State(app), ConnectInfo(addr), HeaderMap::new(), body).await }
        };
        assert_eq!(try_login("a-test-password", "192.0.2.9").await.status(), StatusCode::OK);
        let stored = app.st.get_user("owner").unwrap();
        assert!(!stored.needs_rehash() && stored.password.contains("m=19456,t=2,p=1") && stored.check_password("a-test-password").unwrap());
        for _ in 0..TRIES_PER_ADDRESS {
            assert_eq!(try_login("wrong", "192.0.2.10").await.status(), StatusCode::UNAUTHORIZED);
        }
        let limited = try_login("a-test-password", "192.0.2.10").await;
        assert_eq!(limited.status(), StatusCode::TOO_MANY_REQUESTS);
        assert!(limited.headers().contains_key(header::RETRY_AFTER));
        assert_eq!(try_login("a-test-password", "192.0.2.11").await.status(), StatusCode::OK, "another address");
        // a name with no account counts too
        for _ in 0..TRIES_PER_ADDRESS {
            let body = Bytes::from_static(br#"{"email": "nobody", "password": "x"}"#);
            assert_eq!(login(State(app.clone()), ConnectInfo("192.0.2.12:5000".parse().unwrap()), HeaderMap::new(), body).await.status(), StatusCode::UNAUTHORIZED);
        }
        assert_eq!(try_login("a-test-password", "192.0.2.12").await.status(), StatusCode::TOO_MANY_REQUESTS);
    }

    /// Sessions and device tokens follow the account as it is now: a demoted administrator, a password change, a
    /// removed account and a removed device each end what was issued before, and a removed name is not given again.
    #[tokio::test]
    async fn sessions_follow_the_account() {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = crate::config::Config::for_tests();
        cfg.data_dir = dir.path().to_path_buf();
        let key = cfg.jwt_secret_key.clone();
        let app = super::super::App::new(std::sync::Arc::new(cfg)).unwrap();
        app.create_first_user.store(false, Ordering::SeqCst);
        for (name, admin) in [("owner", true), ("helper", true), ("reader", false)] {
            let mut u = User::new(name, "a-test-password").unwrap();
            u.is_admin = admin;
            app.st.register_user(&u).unwrap();
        }
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let router = super::super::router(app.clone()).into_make_service_with_connect_info::<std::net::SocketAddr>();
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        let http = reqwest::Client::new();
        let login = |name: &str, pw: &str| {
            let (http, base, body) = (http.clone(), base.clone(), json!({"email": name, "password": pw}));
            async move { http.post(format!("{base}/ui/api/login")).json(&body).send().await.unwrap().text().await.unwrap() }
        };
        let get = |path: &str, token: &str| {
            let (http, url, token) = (http.clone(), format!("{base}{path}"), token.to_string());
            async move { http.get(url).bearer_auth(token).send().await.unwrap().status().as_u16() }
        };
        let owner = login("owner", "a-test-password").await;
        let helper = login("helper", "a-test-password").await;
        assert_eq!(get("/ui/api/users", &helper).await, 200);

        // a demoted administrator's session ends at once; signed in again, it is a user's
        let r = http.put(format!("{base}/ui/api/users")).bearer_auth(&owner).json(&json!({"userid": "helper", "isAdmin": false})).send().await.unwrap();
        assert_eq!(r.status(), 202);
        assert_eq!(get("/ui/api/users", &helper).await, 401);
        let helper = login("helper", "a-test-password").await;
        assert_eq!((get("/ui/api/documents", &helper).await, get("/ui/api/users", &helper).await), (200, 403));

        // a password change ends the account's other sessions and keeps the browser that made it signed in
        let other = login("owner", "a-test-password").await;
        let r = http.post(format!("{base}/ui/api/profile")).bearer_auth(&owner)
            .json(&json!({"userid": "owner", "currentPassword": "a-test-password", "newPassword": "another-test-password"})).send().await.unwrap();
        assert_eq!(r.status(), 200);
        let cookie = r.headers().get(header::SET_COOKIE).unwrap().to_str().unwrap().to_string();
        let renewed = cookie.split(';').next().unwrap().split_once('=').unwrap().1.to_string();
        assert_eq!((get("/ui/api/documents", &other).await, get("/ui/api/documents", &owner).await), (401, 401));
        assert_eq!(get("/ui/api/users", &renewed).await, 200);
        assert_eq!(get("/ui/api/documents", &login("owner", "another-test-password").await).await, 200);

        // a removed account's session ends, and its name is not given to a new account
        let reader = login("reader", "a-test-password").await;
        assert_eq!(get("/ui/api/documents", &reader).await, 200);
        assert_eq!(http.delete(format!("{base}/ui/api/users/reader")).bearer_auth(&renewed).send().await.unwrap().status(), 202);
        assert_eq!(get("/ui/api/documents", &reader).await, 401);
        let again = http.post(format!("{base}/ui/api/users")).bearer_auth(&renewed).json(&json!({"userid": "reader", "newpassword": "a-test-password", "email": "reader@example.com"})).send().await.unwrap();
        assert_eq!(again.status(), 400);
        assert!(again.text().await.unwrap().contains("removed"));
        assert!(app.st.get_user("reader").is_err());

        // a device's user token is refused once the device is removed
        let now = Utc::now().timestamp() - 5;
        let claims = crate::auth::UserClaims {
            profile: crate::auth::Auth0Profile { user_id: "auth0|owner".into(), ..Default::default() },
            device_id: "dev-1".into(),
            device_desc: "remarkable".into(),
            scopes: "intgr sync:default".into(),
            version: crate::auth::TOKEN_VERSION,
            exp: now + 3600,
            iat: now,
            ..Default::default()
        };
        let device = crate::auth::sign(&claims, &key).unwrap();
        // an account with no library yet has no root (404): the token itself is taken
        assert_eq!(get("/sync/v3/root", &device).await, 404);
        let mut u = app.st.get_user("owner").unwrap();
        u.revoke_device("dev-1");
        app.st.update_user(&u).unwrap();
        assert_eq!(get("/sync/v3/root", &device).await, 401);
    }

    /// No integration answer carries a password or token, and saving one left empty keeps the stored one.
    #[tokio::test]
    async fn integration_secrets_stay_on_the_server() {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = crate::config::Config::for_tests();
        cfg.data_dir = dir.path().to_path_buf();
        let app = super::super::App::new(std::sync::Arc::new(cfg)).unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let router = super::super::router(app.clone()).into_make_service_with_connect_info::<std::net::SocketAddr>();
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        let http = reqwest::Client::new();
        let token = http.post(format!("{base}/ui/api/login")).json(&json!({"email": "owner", "password": "a-test-password"})).send().await.unwrap().text().await.unwrap();
        let url = format!("{base}/ui/api/integrations");
        let dav = json!({"provider": "webdav", "name": "Dav", "address": "https://dav.example.com", "username": "u", "password": "dav-secret-CHANGE_ME"});
        let slack = json!({"provider": "slack", "name": "Team", "accesstoken": "xoxb-secret-CHANGE_ME", "channel": "C1"});
        let mut answers = Vec::new();
        for body in [&dav, &slack] {
            let r = http.post(&url).bearer_auth(&token).json(body).send().await.unwrap();
            assert_eq!(r.status(), 200);
            answers.push(r.text().await.unwrap());
        }
        let ids: Vec<String> = answers.iter().map(|a| serde_json::from_str::<Value>(a).unwrap()["ID"].as_str().unwrap().to_string()).collect();
        // saved again from the page, which has neither: the stored ones stay
        let mut dav2 = dav.clone();
        dav2["password"] = "".into();
        dav2["name"] = "Dav renamed".into();
        let mut slack2 = slack.clone();
        slack2["accesstoken"] = "".into();
        for (id, body) in ids.iter().zip([&dav2, &slack2]) {
            let r = http.put(format!("{url}/{id}")).bearer_auth(&token).json(body).send().await.unwrap();
            assert_eq!(r.status(), 200);
            answers.push(r.text().await.unwrap());
        }
        answers.push(http.get(&url).bearer_auth(&token).send().await.unwrap().text().await.unwrap());
        answers.push(http.get(format!("{url}/{}", ids[0])).bearer_auth(&token).send().await.unwrap().text().await.unwrap());
        for a in &answers {
            assert!(!a.contains("secret-CHANGE_ME"), "{a}");
        }
        let listed: Value = serde_json::from_str(&answers[4]).unwrap();
        assert_eq!(listed[0]["PasswordSet"], true);
        assert_eq!(listed[1]["AccesstokenSet"], true);
        let user = app.st.get_user("owner").unwrap();
        assert_eq!(user.integrations[0].name, "Dav renamed");
        assert_eq!(user.integrations[0].password, "dav-secret-CHANGE_ME");
        assert_eq!(user.integrations[1].accesstoken, "xoxb-secret-CHANGE_ME");
        // a new one replaces it
        let mut dav3 = dav.clone();
        dav3["password"] = "another-CHANGE_ME".into();
        assert_eq!(http.put(format!("{url}/{}", ids[0])).bearer_auth(&token).json(&dav3).send().await.unwrap().status(), 200);
        assert_eq!(app.st.get_user("owner").unwrap().integrations[0].password, "another-CHANGE_ME");
        // another server with an empty password: refused, so the saved one never goes there
        let mut moved = dav.clone();
        moved["password"] = "".into();
        moved["address"] = "https://other.example.com".into();
        assert_eq!(http.put(format!("{url}/{}", ids[0])).bearer_auth(&token).json(&moved).send().await.unwrap().status(), 400);
        let kept = app.st.get_user("owner").unwrap();
        assert_eq!((kept.integrations[0].address.as_str(), kept.integrations[0].password.as_str()), ("https://dav.example.com", "another-CHANGE_ME"));
        // a NAS: the same host, share and user keep it; another host or share asks again
        let nas = json!({"provider": "smb", "name": "NAS", "address": "192.0.2.10", "share": "docs", "username": "u", "password": "nas-secret-CHANGE_ME"});
        let r = http.post(&url).bearer_auth(&token).json(&nas).send().await.unwrap();
        assert_eq!(r.status(), 200);
        let nas_id = r.json::<Value>().await.unwrap()["ID"].as_str().unwrap().to_string();
        let put = |body: Value| http.put(format!("{url}/{nas_id}")).bearer_auth(&token).json(&body).send();
        let mut same = nas.clone();
        same["password"] = "".into();
        same["name"] = "NAS at home".into();
        assert_eq!(put(same.clone()).await.unwrap().status(), 200);
        for (field, value) in [("address", "198.51.100.20"), ("share", "other"), ("username", "someone")] {
            let mut changed = same.clone();
            changed[field] = value.into();
            assert_eq!(put(changed).await.unwrap().status(), 400, "{field}");
        }
        let saved = app.st.get_user("owner").unwrap().integrations.into_iter().find(|i| i.id == nas_id).unwrap();
        assert_eq!((saved.address.as_str(), saved.share.as_str(), saved.password.as_str()), ("192.0.2.10", "docs", "nas-secret-CHANGE_ME"));
    }

    #[test]
    fn the_web_uis_top_level_is_no_parent() {
        assert_eq!(parent_id("root"), "");
        assert_eq!(parent_id(""), "");
        assert_eq!(parent_id("trash"), "trash");
        assert_eq!(parent_id("f1"), "f1");
    }

    #[test]
    fn tree_layout() {
        let c = tree::COLLECTION_TYPE;
        let d = tree::DOCUMENT_TYPE;
        let t = document_tree(vec![
            doc("1", "zeta", d, ""),
            doc("f1", "Folder", c, ""),
            doc("2", "inner", d, "f1"),
            doc("f2", "Sub", c, "f1"),
            doc("3", "deep", d, "f2"),
            doc("4", "gone", d, "trash"),
            doc("5", "orphan", d, "missing-folder"),
            doc("loop", "Loop", c, "loop"),
            doc("f3", "Top", c, "root"),
        ]);
        let names = |v: &Value| v.as_array().unwrap().iter().map(|e| e["name"].as_str().unwrap().to_string()).collect::<Vec<_>>();
        // an orphan's parent is in no entry: the reMarkable shows it in its trash, and so does the web ui
        // a folder the web ui made at the top level with the parent "root" is at the top level, not an orphan
        assert_eq!(names(&t["Entries"]), ["Folder", "Loop", "Top", "zeta"]);
        assert_eq!(names(&t["Trash"]), ["gone", "orphan"]);
        let folder = &t["Entries"][0];
        assert_eq!(folder["isFolder"], true);
        assert_eq!(names(&folder["children"]), ["Sub", "inner"]);
        assert_eq!(folder["children"][0]["children"][0]["name"], "deep");
        assert_eq!(t["Entries"][3]["type"], "pdf");
        assert_eq!(t["Entries"][3]["size"], 1);
    }

    #[test]
    fn tablet_timestamps() {
        assert_eq!(millis_to_time("1700000000123"), "2023-11-14T22:13:20.123Z");
        assert_eq!(millis_to_time(""), "0001-01-01T00:00:00Z");
        assert_eq!(millis_to_time("99999999999999999"), "0001-01-01T00:00:00Z");
    }
}
