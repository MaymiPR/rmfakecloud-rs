//! The api the tablet and the desktop/mobile apps talk to: pairing, sync 1.0 and 1.5, storage,
//! notifications, integrations, screenshare, email and handwriting recognition.

use super::{bad_req, big, bytes_response, err500, file_response, parse_json, status, Device, S};
use crate::auth::{self, Audience, Auth0Profile, DeviceClaims, StorageClaims, UserClaims};
use crate::config::DEFAULT_HOST;
use crate::hub::{DocumentNotification, DOC_ADDED, DOC_DELETED};
use crate::integrations::{self, Download};
use crate::state::PasscodeReset;
use crate::storage::blob::{is_url_blob_id, is_url_uid, verify_url_params, BlobError, READ_SCOPE, ROOT_BLOB, WRITE_SCOPE};
use crate::storage::{RawMetadata, EPUB_EXT, PDF_EXT};
use crate::util::{b64, crc32c_b64, crc_to_b64, rfc3339nano, sanitize};
use axum::body::{Body, Bytes};
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{DefaultBodyLimit, Multipart, Path, Query, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use base64::Engine;
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::time::Duration;

const SCHEMA_VERSION: i64 = 3;
const GCP_HASH_HEADER: &str = "x-goog-hash";
const GENERATION_HEADER: &str = "x-goog-generation";
const GENERATION_MATCH_HEADER: &str = "x-goog-if-generation-match";
const ZERO_TIME: &str = "0001-01-01T00:00:00Z";

/// The bodies below are held in memory, so each has a cap of its own rather than the uploads' one.
/// An email from the tablet, with its attachments: mail servers take far less.
const MAIL_BODY: usize = 128 << 20;
/// A file the tablet exports to a storage integration.
const INTEGRATION_BODY: usize = 512 << 20;
/// A page the tablet shares to a messaging integration (one image).
const MESSAGE_BODY: usize = 32 << 20;

pub fn routes() -> Router<S> {
    Router::new()
        .route("/discovery/v1/endpoints", get(discovery_endpoints))
        .route("/discovery/v1/webapp", get(discovery_webapp))
        .route("/token/json/2/device/new", post(new_device))
        .route("/token/json/2/user/new", post(new_user_token))
        .route("/token/json/2/device/delete", post(delete_device))
        .route("/token/json/3/device/delete", post(delete_device))
        .route("/service/json/1/{service}", get(locate_service))
        .route("/settings/v1/beta", get(|| async { Json(json!({"enrolled": false, "available": true})) }).post(|| async { StatusCode::OK }))
        // device management (upstream PR #526): 204 makes the tablet's mdm-agent mark it enterprise-managed, and 403
        // makes it retry every 10 s; 404 keeps it unmanaged
        .route("/mdm/devices/v0/instruction", get(|| async { StatusCode::NOT_FOUND }))
        .route("/mdm/v1/instruction", get(|| async { StatusCode::NOT_FOUND }))
        .route("/mdm/v1/instruction/status", post(|| async { StatusCode::NOT_FOUND }))
        // the tablet's own handwriting search (ddvk/rmfakecloud issue 518)
        .route("/search/v1/settings", get(search_settings))
        .route("/search/v1/delta", get(search_delta))
        .route("/search/v1/error", post(search_error).layer(axum::extract::DefaultBodyLimit::max(SEARCH_ERROR_BODY)))
        .route("/search/v1/{entry}/{page}", get(search_page))
        // telemetry is accepted and dropped; at debug level its events are logged, to see what the tablet does
        .route("/analytics/v2/events", post(analytics))
        .route("/v1/reports", post(|| async { StatusCode::OK }))
        .route("/v2/reports", post(|| async { StatusCode::OK }))
        .route("/report/v1", post(|| async { StatusCode::OK }))
        .route("/v2/events", post(|| async { StatusCode::OK }))
        .route("/mqtt", get(mqtt_ws))
        // signed storage urls (no bearer token, the url carries the authorization)
        .route("/storage/{token}", get(storage_download).put(storage_upload))
        .route("/blobstorage", get(blob_download).put(blob_upload))
        // everything below needs a user token
        .route("/screenshare/v1/rooms", post(screenshare_create_room))
        .route("/screenshare/v1/rooms/join-active", post(screenshare_join_active))
        .route("/screenshare/v1/rooms/{room}", get(screenshare_get_room).delete(screenshare_delete_room))
        .route("/screenshare/v1/rooms/{room}/keepalive", post(screenshare_keepalive))
        .route("/screenshare/v1/rooms/{room}/messages/broadcast", post(screenshare_broadcast))
        .route("/screenshare/v1/rooms/{room}/messages/direct", post(screenshare_direct))
        .route("/notifications/ws/json/1", get(notifications_ws))
        .route("/passcode/v1/resets/{uuid}", post(passcode_reset).get(get_passcode_reset))
        .route("/document-storage/json/2/upload/request", put(upload_request))
        .route("/document-storage/json/2/upload/update-status", put(update_status))
        .route("/document-storage/json/2/delete", put(delete_document))
        .route("/document-storage/json/2/docs", get(list_documents))
        .route("/api/v2/document", post(send_email).layer(DefaultBodyLimit::max(MAIL_BODY)))
        .route("/share/v1/email", post(send_email).layer(DefaultBodyLimit::max(MAIL_BODY)))
        .route("/api/v1/page", post(handle_hwr))
        .route("/convert/v1/handwriting", post(handle_hwr))
        .route("/doc/v1/files", big(post(upload_doc).options(upload_preflight)))
        .route("/doc/v2/files", post(upload_doc_v2).options(upload_preflight))
        .route("/integrations/v1/", get(integrations_list))
        .route("/integrations/v1/{integration}/folders/{folder}", get(integration_folder))
        .route("/integrations/v1/{integration}/files/{file}/metadata", get(integration_metadata))
        .route("/integrations/v1/{integration}/files/{file}", get(integration_file).post(integration_upload).layer(DefaultBodyLimit::max(INTEGRATION_BODY)))
        .route("/integrations/v2/instances", get(integrations_list))
        .route("/integrations/v2/storage/{integration}/folders/{folder}", get(integration_folder))
        .route("/integrations/v2/storage/{integration}/files/{file}/metadata", get(integration_metadata))
        .route("/integrations/v2/storage/{integration}/files/{file}", get(integration_file).post(integration_upload).layer(DefaultBodyLimit::max(INTEGRATION_BODY)))
        .route("/integrations/v2/messaging/{integration}/message", post(integration_message).layer(DefaultBodyLimit::max(MESSAGE_BODY)))
        .route("/integrations/v2/calendars/{integration}/events", get(integration_calendar))
        .route("/api/v1/signed-urls/downloads", post(blob_url_download))
        .route("/api/v1/signed-urls/uploads", post(blob_url_upload))
        .route("/api/v1/sync-complete", post(sync_complete))
        .route("/sync/v2/signed-urls/downloads", post(blob_url_download))
        .route("/sync/v2/signed-urls/uploads", post(blob_url_upload))
        .route("/sync/v2/sync-complete", post(sync_complete_v2))
        .route("/sync/v3/root", get(sync_get_root_v3).put(sync_update_root_v3))
        .route("/sync/v3/files/{file}", get(blob_read).put(blob_write))
        .route("/sync/v3/check-files", post(check_files))
        .route("/sync/v3/missing", get(|_: Device| async { Json(json!({"hashes": null})) }))
        .route("/sync/v4/root", get(sync_get_root_v4))
        .route("/sync/reports/v1", post(|_: Device| async { StatusCode::OK }))
}

// ---- discovery and tokens

async fn discovery_endpoints(State(app): State<S>) -> Json<Value> {
    let host = &app.cfg.cloud_host;
    Json(json!({"notifications": host, "webapp": host, "mqttbroker": host}))
}

async fn discovery_webapp(State(app): State<S>) -> Json<Value> {
    Json(json!({"Host": app.cfg.cloud_host, "Status": "OK"}))
}

async fn locate_service(Path(service): Path<String>) -> Json<Value> {
    // only the pre 3.x clients ask; they are pointed at the patched default host
    let host = if service == "blob-storage" { format!("https://{DEFAULT_HOST}") } else { DEFAULT_HOST.to_string() };
    Json(json!({"Host": host, "Status": "OK"}))
}

#[derive(Deserialize)]
struct DeviceTokenRequest {
    #[serde(default)]
    code: String,
    #[serde(rename = "deviceDesc", default)]
    device_desc: String,
    #[serde(rename = "deviceID", default)]
    device_id: String,
}

/// Pairing: a one-time code from the web ui is exchanged for a device token.
async fn new_device(State(app): State<S>, body: Bytes) -> Response {
    let req: DeviceTokenRequest = match parse_json(&body) {
        Ok(r) => r,
        Err(r) => return r,
    };
    // a device token with no device could never be unpaired
    if req.device_id.is_empty() || req.device_id.len() > 128 {
        tracing::warn!("pairing: no device id, or one too long");
        return status(StatusCode::BAD_REQUEST);
    }
    let Some(uid) = app.codes.consume_code(&req.code.to_lowercase()) else {
        tracing::warn!("pairing: code not found");
        return status(StatusCode::BAD_REQUEST);
    };
    tracing::info!("pairing device {} ({}) for {uid}", req.device_id, req.device_desc);
    // a tablet set up by the link's Pair: its link is this device's now, unless the id is another account's device,
    // whose link stays as it is
    if let Some(other) = device_of_another(&app, &uid, &req.device_id) {
        tracing::warn!("pairing: the device id {} is a device of the account {other}: its tablet link is left as it is", req.device_id);
    } else {
        app.links.paired(&req.code.to_lowercase(), &req.device_id, &uid);
    }
    let iat = app.st.get_user(&uid).map(|u| u.device_token_iat(&req.device_id)).unwrap_or_else(|_| Utc::now().timestamp());
    if let Err(e) = app.db.device_paired(&uid, &req.device_id, &req.device_desc) {
        tracing::error!("cannot record device: {e}");
    }
    app.events.publish(&uid, "device.paired", json!({"device": req.device_id, "description": req.device_desc}));
    let claims = DeviceClaims { user_id: uid, device_desc: req.device_desc, device_id: req.device_id, aud: Audience::One(auth::API_USAGE.into()), iat, ..Default::default() };
    match auth::sign(&claims, &app.cfg.jwt_secret_key) {
        Ok(t) => t.into_response(),
        Err(e) => err500(e),
    }
}

/// The account other than `uid` that the device `device` belongs to: the account its tablet link's cloud token is for,
/// or one that has paired it.
/// A sync of `uid`'s root noted in the timeline of the tablet's link, off the request's thread, and only when the link
/// is that account's: another account's device of the same id notes nothing.
fn note_root_sync(app: &S, uid: &str, device: &str, before: String, hash: String) -> Option<tokio::task::JoinHandle<()>> {
    app.links.link_of(device, uid)?;
    let (app, device, uid) = (app.clone(), device.to_string(), uid.to_string());
    Some(tokio::task::spawn_blocking(move || app.links.note_sync(&device, || crate::link::timeline::changed(&app.st, &uid, &before, &hash))))
}

fn device_of_another(app: &S, uid: &str, device: &str) -> Option<String> {
    if let Some(owner) = app.links.info(device).and_then(|i| crate::link::account_of(&i).map(str::to_string)).filter(|o| o != uid) {
        return Some(owner);
    }
    app.st.get_users().ok()?.into_iter().map(|u| u.id).filter(|o| o != uid).find(|o| app.db.devices(o).is_ok_and(|ds| ds.iter().any(|d| d["id"] == device)))
}

fn device_claims(app: &S, headers: &HeaderMap) -> Option<DeviceClaims> {
    let token = auth::bearer(headers).ok()?;
    let mut claims: DeviceClaims = auth::parse(&token, &app.cfg.jwt_secret_key).ok()?;
    // a device paired before its account was renamed carries the old name; user tokens made from
    // here on carry the new one
    let (prefix, name) = match claims.user_id.strip_prefix("auth0|") {
        Some(n) => ("auth0|", n),
        None => ("", claims.user_id.as_str()),
    };
    claims.user_id = format!("{prefix}{}", app.st.current_uid(name));
    (!claims.user_id.trim_start_matches("auth0|").is_empty()).then_some(claims)
}

/// Unpairing revokes the device token, so a copy of it can not be used to get new user tokens (upstream #502).
async fn delete_device(State(app): State<S>, headers: HeaderMap) -> StatusCode {
    let Some(c) = device_claims(&app, &headers) else { return StatusCode::UNAUTHORIZED };
    let uid = c.user_id.trim_start_matches("auth0|");
    let revoked = app.st.modify_user(uid, |user| {
        if user.is_device_token_revoked(&c.device_id, c.iat) {
            return Ok(false);
        }
        user.revoke_device(&c.device_id);
        Ok(true)
    });
    match revoked {
        Ok(true) => {}
        Ok(false) => return StatusCode::UNAUTHORIZED,
        Err(e) => {
            tracing::error!("device delete: cannot save user {uid}: {e}");
            return StatusCode::INTERNAL_SERVER_ERROR;
        }
    }
    // the tablet's Home cloud token goes only with a device of this account
    if app.db.remove_device(uid, &c.device_id).unwrap_or(false) || app.links.info(&c.device_id).is_some_and(|i| i.cloud_uid == uid) {
        app.links.drop_cloud_token(&c.device_id);
    }
    app.events.publish(uid, "device.unpaired", json!({ "device": c.device_id }));
    tracing::info!("Logging out: {}, revoked device token for device: {}", c.user_id, c.device_id);
    StatusCode::NO_CONTENT
}

/// The device token is exchanged for a 3 hour user token carrying the profile and the scopes.
async fn new_user_token(State(app): State<S>, headers: HeaderMap) -> Response {
    let Some(device) = device_claims(&app, &headers).filter(|d| !d.device_id.is_empty()) else { return status(StatusCode::UNAUTHORIZED) };
    let uid = device.user_id.trim_start_matches("auth0|");
    let user = match app.st.get_user(uid) {
        Ok(u) => u,
        Err(e) => {
            tracing::warn!("user token for unknown user {uid}: {e}");
            return status(StatusCode::UNAUTHORIZED);
        }
    };
    if user.is_device_token_revoked(&device.device_id, device.iat) {
        tracing::warn!("device token revoked for device {}", device.device_id);
        return status(StatusCode::UNAUTHORIZED);
    }
    let _ = app.db.device_seen(uid, &device.device_id, &device.device_desc);
    let mut scopes: Vec<String> = vec!["intgr".into(), "screenshare".into(), "docedit".into()];
    if !app.cfg.hwr_application_key.is_empty() && !app.cfg.hwr_hmac.is_empty() {
        scopes.extend(["hwcmail:-1".to_string(), "hwc".to_string()]);
    }
    // the tablet's own handwriting search: without this scope it never asks for the index
    if crate::search::handwriting_enabled(&app.cfg) {
        scopes.push("hws".into());
    }
    // "Send by email": mailed through SMTP, or written into the user's Obsidian vault when sent to the vault address
    if app.cfg.smtp.is_some() || app.obsidian.connected(uid) {
        scopes.push("mail:-1".into());
    }
    scopes.push(if user.sync15 { auth::SYNC_NEW } else { auth::SYNC_DEFAULT }.into());
    scopes.extend(user.additional_scopes.iter().cloned());

    let mut jti = b"rM-".to_vec();
    jti.extend(rand::random::<[u8; 3]>());
    jti.extend(b"/E");
    let now = Utc::now();
    // after the latest unpair, so a token of a tablet paired again in the same second is not taken for an old one
    let iat = user.device_token_iat(&device.device_id);
    let claims = UserClaims {
        profile: Auth0Profile {
            user_id: device.user_id.clone(),
            connection: "Username-Password-Authentication".into(),
            name: user.email.clone(),
            nickname: user.nickname.clone(),
            given_name: user.name.clone(),
            email: format!("{} (via {})", user.email, app.cfg.storage_url),
            email_verified: true,
            created_at: user.created_at.to_utc(),
            updated_at: user.updated_at.to_utc(),
            ..Default::default()
        },
        device_desc: device.device_desc,
        device_id: device.device_id,
        scopes: scopes.join(" "),
        version: auth::TOKEN_VERSION,
        level: "connect".into(),
        tectonic: "eu".into(),
        exp: (now + chrono::Duration::hours(3)).timestamp(),
        jti: b64(&jti),
        iat,
        iss: "rM WebApp".into(),
        nbf: now.timestamp(),
        sub: device.user_id,
    };
    match auth::sign(&claims, &app.cfg.jwt_secret_key) {
        Ok(t) => t.into_response(),
        Err(e) => bad_req(e),
    }
}

// ---- websockets

async fn mqtt_ws(State(app): State<S>, ws: WebSocketUpgrade) -> Response {
    ws.protocols(["mqtt"]).on_upgrade(move |socket| async move {
        if let Err(e) = app.mqtt.clone().serve(crate::mqtt::Transport::Ws(Box::new(socket))).await {
            tracing::debug!("MQTT WebSocket connection ended: {e}");
        }
    })
}

async fn notifications_ws(State(app): State<S>, d: Device, ws: WebSocketUpgrade) -> Response {
    ws.on_upgrade(move |socket| notifications(app, d, socket))
}

async fn notifications(app: S, d: Device, mut socket: WebSocket) {
    tracing::info!("connecting websocket from: {} device {}", d.uid, d.device_id);
    let (id, mut rx) = app.hub.connect(&d.uid, &d.device_id);
    // a tablet that was away missed the news of its search index: it asks what changed (and gets nothing if nothing)
    if crate::search::handwriting_enabled(&app.cfg) {
        app.hub.notify_search_index(&d.uid);
    }
    loop {
        tokio::select! {
            msg = rx.recv() => {
                let Some(text) = msg else { break };
                match tokio::time::timeout(Duration::from_secs(10), socket.send(Message::Text(text.as_str().into()))).await {
                    Ok(Ok(())) => {}
                    _ => break,
                }
            }
            incoming = socket.recv() => match incoming {
                Some(Ok(Message::Close(_))) | Some(Err(_)) | None => break,
                Some(Ok(_)) => {}
            },
        }
    }
    app.hub.disconnect(&d.uid, id);
}

// ---- passcode reset

async fn passcode_reset(State(app): State<S>, d: Device, Path(request_id): Path<String>) -> StatusCode {
    let now = Utc::now();
    let req = PasscodeReset {
        device_id: d.device_id.clone(),
        device_name: if d.device_desc.is_empty() { "reMarkable".into() } else { d.device_desc },
        request_id: request_id.clone(),
        created: now,
        expires: now + chrono::Duration::hours(crate::state::RESET_TTL_HOURS),
        approved: false,
    };
    match app.passcodes.create(&d.uid, req) {
        Ok(()) => {
            tracing::info!("[passcode] created reset request {request_id} for device {}", d.device_id);
            StatusCode::CREATED
        }
        Err(e) => {
            tracing::warn!("[passcode] {e}");
            StatusCode::BAD_REQUEST
        }
    }
}

async fn get_passcode_reset(State(app): State<S>, d: Device, Path(request_id): Path<String>) -> Response {
    match app.passcodes.get(&d.uid, &request_id) {
        Some(item) => Json(item).into_response(),
        None => status(StatusCode::NOT_FOUND),
    }
}

// ---- sync 1.0

#[derive(Deserialize)]
struct UploadRequest {
    #[serde(rename = "ID", default)]
    id: String,
    #[serde(rename = "Version", default, deserialize_with = "crate::util::lenient_i64")]
    version: i64,
}

async fn upload_request(State(app): State<S>, d: Device, body: Bytes) -> Response {
    let Ok(reqs) = serde_json::from_slice::<Vec<UploadRequest>>(&body) else { return status(StatusCode::BAD_REQUEST) };
    let mut out = Vec::new();
    for r in reqs {
        if r.id.is_empty() {
            return bad_req("no id");
        }
        let (url, exp) = match app.st.storage_url(&d.uid, &r.id) {
            Ok(x) => x,
            Err(e) => return err500(e),
        };
        out.push(json!({"ID": r.id, "Mesasge": "", "Success": true, "BlobURLPut": url, "BlobURLPutExpires": rfc3339nano(exp), "Version": r.version}));
    }
    Json(out).into_response()
}

fn doc_notification(doc: &RawMetadata) -> DocumentNotification {
    DocumentNotification { id: doc.id.clone(), typ: doc.typ.clone(), version: doc.version, parent: doc.parent.clone(), name: doc.vissible_name.clone() }
}

async fn update_status(State(app): State<S>, d: Device, body: Bytes) -> Response {
    let docs: Vec<RawMetadata> = match parse_json(&body) {
        Ok(d) => d,
        Err(r) => return r,
    };
    let mut out = Vec::new();
    for doc in docs {
        let (ok, message) = match app.st.update_metadata(&d.uid, &doc) {
            Ok(()) => {
                app.hub.notify(&d.uid, &d.device_id, &doc_notification(&doc), DOC_ADDED);
                (true, "")
            }
            Err(e) => {
                tracing::error!("{e}");
                (false, "Internal Error")
            }
        };
        out.push(json!({"ID": doc.id, "Message": message, "Success": ok, "Version": doc.version}));
    }
    Json(out).into_response()
}

#[derive(Deserialize)]
struct IdRequest {
    #[serde(rename = "ID", default)]
    id: String,
}

async fn delete_document(State(app): State<S>, d: Device, body: Bytes) -> Response {
    let reqs: Vec<IdRequest> = match parse_json(&body) {
        Ok(d) => d,
        Err(r) => return r,
    };
    let mut out = Vec::new();
    for r in reqs {
        let mut ok = false;
        if let Ok(doc) = app.st.get_metadata(&d.uid, &r.id) {
            match app.st.remove_document(&d.uid, &r.id) {
                Ok(()) => {
                    ok = true;
                    app.hub.notify(&d.uid, &d.device_id, &doc_notification(&doc), DOC_DELETED);
                }
                Err(e) => tracing::error!("{e}"),
            }
        }
        out.push(json!({"ID": r.id, "Message": "", "Success": ok, "Version": 0}));
    }
    Json(out).into_response()
}

async fn list_documents(State(app): State<S>, d: Device, Query(q): Query<HashMap<String, String>>) -> Response {
    let with_blob = matches!(q.get("withBlob").map(|s| s.as_str()), Some("1" | "t" | "T" | "true" | "TRUE" | "True"));
    let doc_id = sanitize(q.get("doc").map(|s| s.as_str()).unwrap_or(""));
    let mut result = if doc_id.is_empty() {
        match app.st.get_all_metadata(&d.uid) {
            Ok(r) => r,
            Err(e) => {
                tracing::error!("{e}");
                return bad_req("cant get metadata");
            }
        }
    } else {
        match app.st.get_metadata(&d.uid, &doc_id) {
            Ok(m) => vec![m],
            Err(e) => {
                tracing::error!("{e}");
                return bad_req("cant get metadata");
            }
        }
    };
    for r in &mut result {
        if with_blob {
            match app.st.storage_url(&d.uid, &r.id) {
                Ok((url, exp)) => {
                    r.blob_url_get = url;
                    r.blob_url_get_expires = rfc3339nano(exp);
                }
                Err(_) => {
                    r.success = false;
                    continue;
                }
            }
        } else {
            r.blob_url_get_expires = ZERO_TIME.into();
        }
        r.success = true;
    }
    Json(result).into_response()
}

fn storage_claims(app: &S, token: &str) -> Option<StorageClaims> {
    let mut c: StorageClaims = auth::parse(token, &app.cfg.jwt_secret_key).ok()?;
    c.user_id = app.st.current_uid(&c.user_id);
    c.aud.contains(auth::STORAGE_USAGE).then_some(c)
}

async fn storage_upload(State(app): State<S>, Path(token): Path<String>, body: Body) -> Response {
    let Some(c) = storage_claims(&app, &token) else { return status(StatusCode::BAD_REQUEST) };
    let tmp = match app.st.temp_path(&c.user_id) {
        Ok(p) => super::TempFile::new(p),
        Err(e) => return err500(e),
    };
    if let Err(r) = receive(&app, body.into_data_stream(), &tmp).await {
        return r;
    }
    match app.st.store_document_file(&c.user_id, &c.document_id, &tmp) {
        Ok(()) => Json(json!({})).into_response(),
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            err500(e)
        }
    }
}

async fn storage_download(State(app): State<S>, Path(token): Path<String>) -> Response {
    let Some(c) = storage_claims(&app, &token) else { return status(StatusCode::BAD_REQUEST) };
    match app.st.document_path(&c.user_id, &c.document_id) {
        Ok(p) if p.is_file() => file_response(&p, None, "application/octet-stream"),
        Ok(_) => err500("document not found"),
        Err(e) => err500(e),
    }
}

/// Streams an upload into `path` within the size cap and the disk floor (507 below the floor, 413 over the cap);
/// returns its size and crc32c. The partial file is removed when it is refused.
async fn receive<St, E>(app: &S, stream: St, path: &std::path::Path) -> Result<(u64, u32), Response>
where
    St: futures::Stream<Item = Result<Bytes, E>>,
    E: std::fmt::Display,
{
    let refused = |e: crate::storage::NoRoom| (super::no_room_status(&e), e.to_string()).into_response();
    let mut upload = app.st.upload().map_err(refused)?;
    super::receive_counted(&mut upload, stream, path, refused).await
}

// ---- sync 1.5

#[derive(Deserialize)]
struct BlobStorageRequest {
    #[serde(default)]
    relative_path: String,
}

fn blob_url_response(app: &S, d: &Device, body: &[u8], write: bool) -> Response {
    let req: BlobStorageRequest = match parse_json(body) {
        Ok(r) => r,
        Err(r) => return r,
    };
    if req.relative_path.is_empty() {
        return bad_req("no rel");
    }
    if !is_url_blob_id(&req.relative_path) {
        return bad_req("invalid relative path");
    }
    let (url, exp) = match app.st.blob_url(&d.uid, &req.relative_path, write) {
        Ok(x) => x,
        Err(e) => return err500(e),
    };
    let mut resp = json!({"expires": rfc3339nano(exp), "method": if write { "PUT" } else { "GET" }, "relative_path": req.relative_path, "url": url});
    if write {
        resp["maxuploadsize_bytes"] = json!(crate::storage::max_upload().min(super::MAX_REQUEST_SIZE as u64));
    }
    Json(resp).into_response()
}

async fn blob_url_download(State(app): State<S>, d: Device, body: Bytes) -> Response {
    blob_url_response(&app, &d, &body, false)
}

async fn blob_url_upload(State(app): State<S>, d: Device, body: Bytes) -> Response {
    blob_url_response(&app, &d, &body, true)
}

async fn sync_complete(State(app): State<S>, d: Device) -> Json<Value> {
    app.events.publish(&d.uid, crate::events::SYNC, json!({ "device": d.device_id }));
    Json(json!({"id": app.hub.notify_sync(&d.uid, &d.device_id), "generation": 0}))
}

async fn sync_complete_v2(State(app): State<S>, d: Device, body: Bytes) -> Response {
    if let Err(r) = parse_json::<Value>(&body) {
        return r;
    }
    app.events.publish(&d.uid, crate::events::SYNC, json!({ "device": d.device_id }));
    Json(json!({"id": app.hub.notify_sync(&d.uid, &d.device_id), "generation": 0})).into_response()
}

#[derive(Deserialize)]
struct SyncRootRequest {
    #[serde(default, deserialize_with = "crate::util::lenient_i64")]
    generation: i64,
    #[serde(default)]
    hash: String,
    #[serde(default)]
    broadcast: bool,
}

fn is_blob_err(e: &anyhow::Error, f: impl Fn(&BlobError) -> bool) -> bool {
    e.downcast_ref::<BlobError>().map(f).unwrap_or(false)
}

/// A device's new root must name a stored root index; one that takes away every document, or nearly all, is held
/// for the owner and answered as a generation mismatch (412), which the tablet already meets and answers by syncing
/// again from the server's root.
fn check_device_root(app: &S, uid: &str, hash: &str) -> Result<(), Response> {
    app.st.check_device_root(uid, hash).map_err(|e| {
        if is_blob_err(&e, |b| matches!(b, BlobError::Held { .. })) {
            app.events.publish(uid, "root.held", json!({}));
            status(StatusCode::PRECONDITION_FAILED)
        } else {
            tracing::warn!("a device of {uid} sent a root that is refused: {e}");
            bad_req(e)
        }
    })
}

async fn sync_update_root_v3(State(app): State<S>, d: Device, body: Bytes) -> Response {
    let Ok(req) = serde_json::from_slice::<SyncRootRequest>(&body) else { return status(StatusCode::BAD_REQUEST) };
    // the root files, their history and its file lock: off the async workers
    let done = crate::sync::off_worker(|| {
        let before = app.st.read_root(&d.uid).map(|r| r.0).unwrap_or_default();
        let _w = app.hub.writing(&d.uid);
        check_device_root(&app, &d.uid, &req.hash)?;
        Ok((before, app.st.store_root(&d.uid, req.hash.as_bytes(), req.generation)))
    });
    let (before, stored) = match done {
        Ok(x) => x,
        Err(r) => return r,
    };
    match stored {
        Ok(generation) => {
            app.events.publish(&d.uid, crate::events::SYNC, json!({ "device": d.device_id }));
            note_root_sync(&app, &d.uid, &d.device_id, before, req.hash.clone());
            if req.broadcast {
                app.hub.notify_sync(&d.uid, &d.device_id);
            }
            let mut resp = json!({ "generation": generation });
            if !req.hash.is_empty() {
                resp["hash"] = json!(req.hash);
            }
            crc_json(&resp)
        }
        // a stale generation is a conflict the tablet resolves by syncing again, not a server error
        Err(e) if is_blob_err(&e, |b| matches!(b, BlobError::WrongGeneration(_))) => status(StatusCode::PRECONDITION_FAILED),
        Err(e) => err500(e),
    }
}

/// (root hash, generation), None when the account has no root yet.
fn load_root(app: &S, uid: &str) -> anyhow::Result<Option<(String, i64)>> {
    let (hash, gen) = app.st.blobs(uid).root_index()?;
    Ok((!hash.is_empty() || app.st.blob_exists(uid, ROOT_BLOB)).then_some((hash, gen)))
}

async fn sync_get_root_v3(State(app): State<S>, d: Device) -> Response {
    app.hub.root_asked(&d.uid, &d.device_id);
    match crate::sync::off_worker(|| load_root(&app, &d.uid)) {
        Ok(Some((hash, generation))) => {
            let mut resp = json!({ "generation": generation });
            if !hash.is_empty() {
                resp["hash"] = json!(hash);
            }
            crc_json(&resp)
        }
        Ok(None) => (StatusCode::NOT_FOUND, Json(json!({"message": "root not found"}))).into_response(),
        Err(e) => err500(e),
    }
}

/// sync v4 answers a new account with an empty root instead of 404, and adds a checksum header.
async fn sync_get_root_v4(State(app): State<S>, d: Device) -> Response {
    app.hub.root_asked(&d.uid, &d.device_id);
    let body = match crate::sync::off_worker(|| load_root(&app, &d.uid)) {
        Ok(Some((hash, generation))) if !hash.is_empty() => json!({"generation": generation, "hash": hash, "schemaVersion": SCHEMA_VERSION}),
        Ok(Some((_, generation))) => json!({"generation": generation, "schemaVersion": SCHEMA_VERSION}),
        Ok(None) => {
            // a new account gets a real (empty) root, so the tablet starts from a hash and a generation > 0
            match crate::sync::off_worker(|| app.st.create_empty_root(&d.uid).and_then(|()| load_root(&app, &d.uid))) {
                Ok(Some((hash, generation))) => json!({"generation": generation, "hash": hash, "schemaVersion": SCHEMA_VERSION}),
                Ok(None) => json!({"generation": 0, "schemaVersion": SCHEMA_VERSION}),
                Err(e) => return err500(e),
            }
        }
        Err(e) => return err500(e),
    };
    crc_json(&body)
}

/// A JSON reply with the `x-goog-hash: crc32c=` header of its body, which the tablet verifies when it is there and
/// logs as "No payload checksum found" when it is not.
fn crc_json(body: &Value) -> Response {
    let bytes = body.to_string().into_bytes();
    ([(header::CONTENT_TYPE, "application/json".to_string()), (header::HeaderName::from_static(GCP_HASH_HEADER), format!("crc32c={}", crc32c_b64(&bytes)))], bytes).into_response()
}

#[derive(Deserialize)]
struct CheckFiles {
    #[serde(default, deserialize_with = "crate::util::null_default")]
    files: Vec<String>,
}

/// The listed blobs this server does not have (the tablet asks before it uploads a tree).
fn missing_blobs(st: &crate::storage::Storage, uid: &str, files: &[String]) -> Vec<String> {
    files.iter().filter(|f| { let id = sanitize(f); id.is_empty() || !st.blob_exists(uid, &id) }).cloned().collect()
}

async fn check_files(State(app): State<S>, d: Device, body: Bytes) -> Response {
    let req = match parse_json::<CheckFiles>(&body) {
        Ok(r) => r,
        Err(r) => return r,
    };
    for f in &req.files {
        fetch_from_mirror(&app, &d.uid, &sanitize(f)).await;
    }
    let missing = crate::sync::off_worker(|| missing_blobs(&app.st, &d.uid, &req.files));
    // none missing is null, as the Go server answers
    crc_json(&json!({ "missingFiles": if missing.is_empty() { Value::Null } else { json!(missing) } }))
}

fn blob_response(app: &S, uid: &str, blob_id: &str, with_generation: bool) -> Response {
    crate::sync::off_worker(|| blob_response_here(app, uid, blob_id, with_generation))
}

fn blob_response_here(app: &S, uid: &str, blob_id: &str, with_generation: bool) -> Response {
    match app.st.load_blob(uid, blob_id) {
        Ok(b) => {
            let mut resp = file_response(&b.path, Some(b.size), "application/octet-stream");
            if let Ok(v) = HeaderValue::from_str(&b.hash) {
                resp.headers_mut().insert(GCP_HASH_HEADER, v);
            }
            if with_generation && blob_id == ROOT_BLOB {
                resp.headers_mut().insert(GENERATION_HEADER, HeaderValue::from(b.generation));
            }
            resp
        }
        Err(e) if is_blob_err(&e, |b| *b == BlobError::NotFound) => status(StatusCode::NOT_FOUND),
        Err(e) => err500(e),
    }
}

/// Stores an uploaded blob. The root goes through the generation check, everything else is content addressed.
async fn store_upload(app: &S, uid: &str, blob_id: &str, headers: &HeaderMap, body: Body, generation: i64) -> Result<i64, Response> {
    let _w = app.hub.writing(uid);
    if blob_id == ROOT_BLOB {
        let bytes = axum::body::to_bytes(body, 4096).await.map_err(|_| status(StatusCode::BAD_REQUEST))?;
        let text = String::from_utf8_lossy(&bytes);
        let root = text.trim();
        return crate::sync::off_worker(|| {
            check_device_root(app, uid, root)?;
            app.st.store_root(uid, root.as_bytes(), generation).map_err(|e| {
                if is_blob_err(&e, |b| matches!(b, BlobError::WrongGeneration(_))) {
                    status(StatusCode::PRECONDITION_FAILED)
                } else {
                    err500(e)
                }
            })
        });
    }
    let tmp = super::TempFile::new(app.st.temp_path(uid).map_err(err500)?);
    let (_, crc) = receive(app, body.into_data_stream(), &tmp).await?;
    // hashing the whole blob, the name checks, fsync and rename: off the async workers
    crate::sync::off_worker(|| store_received(app, uid, blob_id, headers, &tmp, crc))
}

/// The checks and the storing of a received blob, `tmp`, whose crc32c is `crc`.
fn store_received(app: &S, uid: &str, blob_id: &str, headers: &HeaderMap, tmp: &super::TempFile, crc: u32) -> Result<i64, Response> {
    let tmp: &std::path::Path = tmp;
    // the tablet says the crc of what it sends; a blob that arrived different is refused, as the cloud's storage does
    if let Some(expected) = sent_crc(headers) {
        if expected != crc {
            let _ = std::fs::remove_file(tmp);
            let (e, a) = (crc_to_b64(expected), crc_to_b64(crc));
            tracing::warn!("blob {blob_id}: the upload does not match its {GCP_HASH_HEADER} (sent crc32c={e}, received crc32c={a}); refused");
            return Err((StatusCode::BAD_REQUEST, format!("Provided CRC32C \"{e}\" doesn't match calculated CRC32C \"{a}\".")).into_response());
        }
    }
    // a blob is what its name says; one already stored that is keeps its place
    match crate::storage::blob::content_matches(blob_id, tmp) {
        Ok(Some(false)) => {
            let _ = std::fs::remove_file(tmp);
            tracing::warn!("blob {blob_id}: the upload's content does not match its name; refused");
            return Err((StatusCode::BAD_REQUEST, "the content does not match the blob's name").into_response());
        }
        Ok(None) => tracing::debug!("blob {blob_id}: the name is not a content hash, stored as it is"),
        Ok(Some(true)) => {}
        Err(e) => {
            let _ = std::fs::remove_file(tmp);
            return Err(err500(e));
        }
    }
    // another document's index under the same name (a schema 3 index is named by its files' hashes only) is refused,
    // not answered as stored: the tablet's document would read the other one's files
    if let Err(e) = app.st.check_name_free(uid, blob_id, crate::storage::blob::NewBlob::File(tmp)) {
        let _ = std::fs::remove_file(tmp);
        return Err(if is_blob_err(&e, |b| matches!(b, BlobError::Taken)) {
            (StatusCode::CONFLICT, "another blob is stored under this name").into_response()
        } else {
            err500(e)
        });
    }
    if app.st.blob_verifies(uid, blob_id) {
        let _ = std::fs::remove_file(tmp);
        return Ok(1);
    }
    app.st.store_blob_file_crc(uid, blob_id, tmp, Some(crc)).map_err(|e| {
        let _ = std::fs::remove_file(tmp);
        err500(e)
    })?;
    Ok(1)
}

/// The crc32c in an `x-goog-hash` header (`crc32c=<base64>`, maybe beside `md5=...`).
fn sent_crc(headers: &HeaderMap) -> Option<u32> {
    let v = headers.get(GCP_HASH_HEADER)?.to_str().ok()?;
    let b64 = v.split(',').map(str::trim).find_map(|p| p.strip_prefix("crc32c="))?;
    let bytes = base64::Engine::decode(&base64::engine::general_purpose::STANDARD, b64).ok()?;
    Some(u32::from_be_bytes(bytes.try_into().ok()?))
}

/// A blob that is missing locally is looked for in the S3 mirror before answering "not found".
async fn fetch_from_mirror(app: &S, uid: &str, blob_id: &str) {
    let Some(s3) = &app.s3 else { return };
    if blob_id.is_empty() || blob_id == ROOT_BLOB || app.st.blob_exists(uid, blob_id) {
        return;
    }
    let Ok(path) = app.st.blob_file(uid, blob_id) else { return };
    let relative = format!("{}/{}/{}/{blob_id}", crate::storage::USER_DIR, crate::util::sanitize_uid(uid), crate::storage::SYNC_FOLDER);
    match s3.get_to_file(&s3.key(&relative), &path).await {
        Ok(true) => tracing::info!("fetched blob {blob_id} from the s3 mirror"),
        Ok(false) => {}
        Err(e) => tracing::warn!("s3 mirror: {e}"),
    }
}

async fn blob_read(State(app): State<S>, d: Device, Path(file): Path<String>) -> Response {
    let blob_id = sanitize(&file);
    fetch_from_mirror(&app, &d.uid, &blob_id).await;
    blob_response(&app, &d.uid, &blob_id, false)
}

async fn blob_write(State(app): State<S>, d: Device, Path(file): Path<String>, headers: HeaderMap, body: Body) -> Response {
    let blob_id = sanitize(&file);
    if blob_id.is_empty() {
        return status(StatusCode::BAD_REQUEST);
    }
    match store_upload(&app, &d.uid, &blob_id, &headers, body, 0).await {
        Ok(_) => status(StatusCode::OK),
        Err(r) => r,
    }
}

#[derive(Deserialize)]
struct BlobParams {
    #[serde(default)]
    uid: String,
    #[serde(default)]
    blobid: String,
    #[serde(default)]
    exp: String,
    #[serde(default)]
    signature: String,
    #[serde(default)]
    scope: String,
}

impl BlobParams {
    /// Checks the signature and scope of a signed blob url. Returns the sanitized blob id.
    fn verify(&self, app: &S, scope: &str) -> Result<String, Response> {
        // every field is taken only as it was signed: one that cleaning would change is refused, not cleaned
        if !is_url_uid(&self.uid) || !is_url_blob_id(&self.blobid) {
            return Err(status(StatusCode::FORBIDDEN));
        }
        let (exp, signature, got_scope) = (&self.exp, &self.signature, &self.scope);
        if [exp, signature, got_scope].iter().any(|f| sanitize(f) != **f) {
            return Err(status(StatusCode::FORBIDDEN));
        }
        if verify_url_params(&[&self.uid, &self.blobid, exp, got_scope], exp, signature, &app.cfg.jwt_secret_key).is_err() || got_scope != scope {
            return Err(status(StatusCode::FORBIDDEN));
        }
        Ok(self.blobid.clone())
    }
}

async fn blob_download(State(app): State<S>, Query(p): Query<BlobParams>) -> Response {
    match p.verify(&app, READ_SCOPE) {
        Ok(blob_id) => {
            fetch_from_mirror(&app, &p.uid, &blob_id).await;
            blob_response(&app, &p.uid, &blob_id, true)
        }
        Err(r) => r,
    }
}

async fn blob_upload(State(app): State<S>, Query(p): Query<BlobParams>, headers: HeaderMap, body: Body) -> Response {
    let blob_id = match p.verify(&app, WRITE_SCOPE) {
        Ok(b) => b,
        Err(r) => return r,
    };
    let generation = headers.get(GENERATION_MATCH_HEADER).and_then(|v| v.to_str().ok()).and_then(|v| v.parse::<i64>().ok()).unwrap_or(0);
    match store_upload(&app, &p.uid, &blob_id, &headers, body, generation).await {
        Ok(newgen) => ([(GENERATION_HEADER, newgen.to_string())], Json(json!({}))).into_response(),
        Err(r) => r,
    }
}

// ---- uploads from the browser extension / "read on remarkable"

fn ext_from_content_type(ct: &str) -> Option<&'static str> {
    match ct.split(';').next().unwrap_or("").trim() {
        "application/epub+zip" => Some(EPUB_EXT),
        "application/pdf" => Some(PDF_EXT),
        _ => None,
    }
}

fn save_upload(app: &S, d: &Device, file_name: &str, tmp: &std::path::Path) -> anyhow::Result<()> {
    if d.sync15 {
        app.st.create_blob_document(&d.uid, file_name, "", tmp)?;
        app.hub.notify_sync(&d.uid, &d.device_id);
    } else {
        let res = app.st.create_document(&d.uid, file_name, "", tmp);
        let _ = std::fs::remove_file(tmp);
        let doc = res?;
        let ntf = DocumentNotification { id: doc.id, typ: doc.typ, version: 1, parent: String::new(), name: doc.name };
        app.hub.notify(&d.uid, &d.device_id, &ntf, DOC_ADDED);
    }
    Ok(())
}

fn finish_upload(app: &S, d: &Device, file_name: &str, tmp: &std::path::Path) -> Response {
    match save_upload(app, d, file_name, tmp) {
        Ok(()) => with_cors(status(StatusCode::OK)),
        Err(e) => {
            let _ = std::fs::remove_file(tmp);
            tracing::error!("[handler] {e}");
            bad_req("can't upload")
        }
    }
}

/// CORS preflight of the "read on remarkable" browser extension. A preflight never carries the token,
/// so it must be answered without authentication (upstream #384). The upload itself still needs the
/// bearer token, which a foreign page does not have, so any origin may ask.
async fn upload_preflight(headers: HeaderMap) -> Response {
    let allow = headers.get("access-control-request-headers").and_then(|v| v.to_str().ok()).unwrap_or("authorization, content-type, rm-meta, rm-source").to_string();
    (
        StatusCode::OK,
        [("access-control-allow-origin", "*".to_string()), ("access-control-allow-methods", "POST, OPTIONS".to_string()), ("access-control-allow-headers", allow), ("access-control-max-age", "600".to_string())],
    )
        .into_response()
}

fn with_cors(mut resp: Response) -> Response {
    resp.headers_mut().insert("access-control-allow-origin", HeaderValue::from_static("*"));
    resp
}

#[derive(Deserialize)]
struct MetaPayload {
    #[serde(default)]
    file_name: String,
}

async fn upload_doc(State(app): State<S>, d: Device, mut form: Multipart) -> Response {
    let mut meta: Option<MetaPayload> = None;
    let mut file: Option<(super::TempFile, &'static str)> = None;
    loop {
        let field = match form.next_field().await {
            Ok(Some(f)) => f,
            Ok(None) => break,
            Err(_) => return bad_req("not multiform"),
        };
        match field.name().unwrap_or("") {
            "meta" => meta = field.text().await.ok().and_then(|t| serde_json::from_str(&t).ok()),
            "file" if file.is_none() => {
                let Some(ext) = ext_from_content_type(field.content_type().unwrap_or("")) else { return bad_req("unsupported content type") };
                let Ok(tmp) = app.st.temp_path(&d.uid).map(super::TempFile::new) else { return status(StatusCode::INTERNAL_SERVER_ERROR) };
                if let Err(r) = receive(&app, field, &tmp).await {
                    return r;
                }
                file = Some((tmp, ext));
            }
            _ => {}
        }
    }
    let (Some(meta), Some((tmp, ext))) = (meta, &file) else { return status(StatusCode::BAD_REQUEST) };
    finish_upload(&app, &d, &format!("{}{ext}", meta.file_name), tmp)
}

async fn upload_doc_v2(State(app): State<S>, d: Device, headers: HeaderMap, body: Body) -> Response {
    let meta = headers
        .get("Rm-Meta")
        .and_then(|v| base64::engine::general_purpose::STANDARD.decode(v.as_bytes()).ok())
        .and_then(|j| serde_json::from_slice::<MetaPayload>(&j).ok());
    let Some(meta) = meta else { return status(StatusCode::BAD_REQUEST) };
    let Some(ct) = headers.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()) else { return status(StatusCode::BAD_REQUEST) };
    let Some(ext) = ext_from_content_type(ct) else { return bad_req("unsupported content type") };
    let Ok(tmp) = app.st.temp_path(&d.uid).map(super::TempFile::new) else { return status(StatusCode::INTERNAL_SERVER_ERROR) };
    if let Err(r) = receive(&app, body.into_data_stream(), &tmp).await {
        return r;
    }
    finish_upload(&app, &d, &format!("{}{ext}", meta.file_name), &tmp)
}

// ---- the tablet's own search
//
// The tablet keeps a search index of its own and fetches it from the cloud: the settings say whether search is on,
// the delta lists the pages that changed since the generation the tablet has, and each page is fetched with its
// words and the strokes of each word.

/// Pages per delta: the tablet asks for the next at once while `latest` is false.
const SEARCH_DELTA_PAGES: i64 = 200;

async fn search_settings(State(app): State<S>, _d: Device) -> Json<Value> {
    Json(json!({"searchEnabled": crate::search::handwriting_enabled(&app.cfg)}))
}

/// The generation the tablet has, from `If-None-Match` (a number, maybe quoted or weak).
fn known_generation(headers: &HeaderMap) -> i64 {
    headers.get(header::IF_NONE_MATCH).and_then(|v| v.to_str().ok()).map(|v| v.trim().trim_start_matches("W/").trim_matches('"')).and_then(|v| v.parse().ok()).unwrap_or(0)
}

async fn search_delta(State(app): State<S>, d: Device, headers: HeaderMap) -> Response {
    let after = known_generation(&headers);
    let changed = match app.db.search_changes(&d.uid, after, SEARCH_DELTA_PAGES) {
        Ok(c) => c,
        Err(e) => return err500(e),
    };
    let current = app.db.search_generation(&d.uid).unwrap_or(after);
    tracing::debug!("search index: the tablet has generation {after}, {} pages are newer", changed.len());
    if changed.is_empty() {
        let mut r = StatusCode::NOT_MODIFIED.into_response();
        if let Ok(v) = HeaderValue::from_str(&format!("\"{}\"", current.max(after))) {
            r.headers_mut().insert(header::ETAG, v);
        }
        return r;
    }
    let latest = (changed.len() as i64) < SEARCH_DELTA_PAGES;
    let generation = if latest { current.max(changed.last().map(|c| c.2).unwrap_or(0)) } else { changed.last().map(|c| c.2).unwrap_or(0) };
    let list: Vec<Value> = changed.iter().map(|(doc, page, gen)| json!({"entryId": doc, "pageId": page, "generation": gen})).collect();
    let mut r = Json(json!({"version": 2, "generation": generation, "latest": latest, "changed": list})).into_response();
    if let Ok(v) = HeaderValue::from_str(&format!("\"{generation}\"")) {
        r.headers_mut().insert(header::ETAG, v);
    }
    r
}

async fn search_page(State(app): State<S>, d: Device, Path((entry, page)): Path<(String, String)>) -> Response {
    match app.db.search_page(&d.uid, &entry, &page) {
        Ok(Some((words, digital, authors))) => Json(crate::search::tablet_page(words.as_deref(), digital.as_deref(), &authors)).into_response(),
        Ok(None) => status(StatusCode::NOT_FOUND),
        Err(e) => err500(e),
    }
}

/// The largest report of a page the tablet could not take; a real one is a short JSON object.
const SEARCH_ERROR_BODY: usize = 64 << 10;

/// The tablet reports a page it could not take: logged, to fix the server.
async fn search_error(d: Device, body: Bytes) -> StatusCode {
    tracing::warn!("a reMarkable of {} could not take a page of the search index: {}", d.uid, analytics_summary(&body));
    StatusCode::OK
}

// ---- telemetry

async fn analytics(body: Bytes) -> Response {
    if tracing::enabled!(tracing::Level::DEBUG) {
        tracing::debug!("analytics from the reMarkable: {}", analytics_summary(&body));
    }
    (StatusCode::CREATED, Json(json!({"message": "Success"}))).into_response()
}

/// The events of an analytics upload on one line, cut at 4000 characters, with no control or direction character
/// (a `?` stands in for each), so what a client sends can not change how the log reads.
fn analytics_summary(body: &[u8]) -> String {
    let text = match serde_json::from_slice::<Value>(body) {
        Ok(v) => v.to_string().chars().map(|c| if c.is_control() || matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{2028}' | '\u{2029}') { '?' } else { c }).collect::<String>(),
        Err(_) => format!("{} bytes that are not json", body.len()),
    };
    match text.char_indices().nth(4000) {
        Some((i, _)) => format!("{}...", &text[..i]),
        None => text,
    }
}

// ---- email and handwriting

const NO_EMAIL: &str = "email is not set up on this server";

/// The name an attachment sent to the vault gets: its own file name, else the email's subject, else a dated name;
/// with the extension its content type or its first bytes say when the name has none. rmObsidian's "Send to vault"
/// sends an empty file name and no subject.
fn inbox_name(filename: &str, subject: &str, content_type: &str, data: &[u8]) -> String {
    let own = filename.trim();
    let base = if !own.is_empty() && own != "attachment" {
        own.to_string()
    } else if !subject.trim().is_empty() {
        subject.trim().to_string()
    } else {
        format!("reMarkable {}", chrono::Local::now().format("%Y-%m-%d %H%M%S"))
    };
    let known = ["pdf", "png", "svg", "html", "jpg", "jpeg", "zip", "epub", "txt"];
    if base.rsplit_once('.').is_some_and(|(s, e)| !s.is_empty() && known.contains(&e.to_ascii_lowercase().as_str())) {
        return base;
    }
    let mime = content_type.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    let ext = match mime.as_str() {
        "application/pdf" => "pdf",
        "image/png" => "png",
        "image/svg+xml" => "svg",
        "text/html" => "html",
        "image/jpeg" => "jpg",
        _ if data.starts_with(b"%PDF") => "pdf",
        _ if data.starts_with(b"\x89PNG") => "png",
        _ if data.starts_with(b"<svg") || data.starts_with(b"<?xml") => "svg",
        _ => "",
    };
    if ext.is_empty() {
        base
    } else {
        format!("{base}.{ext}")
    }
}

/// The recipients without the vault address, and whether it was one of them.
fn split_vault(to: Vec<crate::email::Address>, vault: &str) -> (bool, Vec<crate::email::Address>) {
    let before = to.len();
    let rest: Vec<_> = to.into_iter().filter(|a| !a.address.eq_ignore_ascii_case(vault)).collect();
    (rest.len() < before, rest)
}

async fn send_email(State(app): State<S>, d: Device, mut form: Multipart) -> Response {
    let mut fields: HashMap<String, String> = HashMap::new();
    let mut attachments = Vec::new();
    // the names of the form's fields as they came, for the log: never what is in them
    let mut seen: Vec<String> = Vec::new();
    loop {
        let field = match form.next_field().await {
            Ok(Some(f)) => f,
            Ok(None) => break,
            Err(e) => return status(e.status()),
        };
        let name = field.name().unwrap_or("").to_string();
        if name == "attachment" {
            let filename = field.file_name().unwrap_or("attachment").to_string();
            let content_type = field.content_type().unwrap_or("").to_string();
            seen.push(format!("attachment ({})", if content_type.is_empty() { "no type" } else { content_type.as_str() }));
            match field.bytes().await {
                Ok(data) => attachments.push(crate::email::Attachment { filename, content_type, data: data.to_vec() }),
                Err(e) if e.status() == StatusCode::PAYLOAD_TOO_LARGE => return status(e.status()),
                Err(_) => return bad_req("cant open attachment"),
            }
        } else {
            seen.push(if name.is_empty() { "(no name)".into() } else { name.clone() });
            if let Ok(text) = field.text().await {
                fields.insert(name, text);
            }
        }
    }
    tracing::info!("the reMarkable sent an email with the fields: {}", seen.join(", "));
    let get = |k: &str| fields.get(k).cloned().unwrap_or_default();
    let Ok(to) = crate::email::parse_address_list(&get("to")) else { return status(StatusCode::BAD_REQUEST) };
    let (to_vault, to) = split_vault(to, &app.cfg.vault_email);
    if to_vault {
        let vault = app.cfg.vault_email.clone();
        let files: Vec<(String, Vec<u8>)> = attachments.iter().map(|a| (inbox_name(&a.filename, &get("subject"), &a.content_type, &a.data), a.data.clone())).collect();
        let names: Vec<String> = files.iter().map(|(n, _)| n.clone()).collect();
        let res = if files.is_empty() {
            Err(anyhow::anyhow!("the email has no attachment"))
        } else {
            app.obsidian.save_to_inbox(&d.uid, &files, &format!("an email to the vault with {} attachment(s)", files.len())).await
        };
        let error = res.as_ref().err().map(|e| format!("{e:#}"));
        if let Err(e) = app.db.add_email(&d.uid, std::slice::from_ref(&vault), &get("subject"), &names, error.as_deref()) {
            tracing::error!("cannot record email: {e}");
        }
        match res {
            Ok(paths) => app.events.publish(&d.uid, "email.sent", json!({"to": [vault], "subject": get("subject"), "vault": paths})),
            Err(e) => {
                tracing::warn!("the reMarkable sent an email to the vault address, but it could not be written into the vault: {e:#}");
                app.events.publish(&d.uid, "email.failed", json!({"to": [vault], "subject": get("subject")}));
                return bad_req("cant write into the vault");
            }
        }
        if to.is_empty() {
            return status(StatusCode::OK);
        }
    }
    let Some(smtp) = app.cfg.smtp.clone() else {
        // a server error makes the tablet retry for ever ("Sending..."); a refusal ends it
        tracing::warn!("the reMarkable sent an email, but email is not set up on this server (RM_SMTP_SERVER): refused");
        let recipients: Vec<String> = to.into_iter().map(|a| a.address).collect();
        let files: Vec<String> = attachments.iter().map(|a| a.filename.clone()).collect();
        if let Err(e) = app.db.add_email(&d.uid, &recipients, &get("subject"), &files, Some(NO_EMAIL)) {
            tracing::error!("cannot record email: {e}");
        }
        app.events.publish(&d.uid, "email.failed", json!({"to": recipients, "subject": get("subject")}));
        return bad_req(NO_EMAIL);
    };
    // the account's address wins, the tablet's "from" is only the fallback
    let user_email = app.st.get_user(&d.uid).ok().and_then(|u| crate::email::parse_address(&u.email).ok());
    let user_email = match user_email.or_else(|| crate::email::parse_address(&get("from")).ok()) {
        Some(a) => a,
        None => return status(StatusCode::BAD_REQUEST),
    };
    let override_from = smtp.from_override.as_deref().and_then(|f| crate::email::parse_address(f).ok());
    let (from, reply_to) = match override_from {
        Some(f) => (f, Some(user_email)),
        None => (user_email, None),
    };
    let mail = crate::email::Email { from, to, reply_to, subject: get("subject"), body: crate::email::strip_ads(&get("html")).to_string(), attachments };
    let recipients: Vec<String> = mail.to.iter().map(|a| a.address.clone()).collect();
    let files: Vec<String> = mail.attachments.iter().map(|a| a.filename.clone()).collect();
    let result = mail.send(&smtp).await;
    let error = result.as_ref().err().map(|e| e.to_string());
    if let Err(e) = app.db.add_email(&d.uid, &recipients, &mail.subject, &files, error.as_deref()) {
        tracing::error!("cannot record email: {e}");
    }
    app.events.publish(&d.uid, if error.is_none() { "email.sent" } else { "email.failed" }, json!({"to": recipients, "subject": mail.subject}));
    match result {
        Ok(()) => status(StatusCode::OK),
        Err(e) => {
            tracing::error!("[handler] {e}");
            bad_req("cant send email")
        }
    }
}

async fn handle_hwr(State(app): State<S>, _d: Device, body: Bytes) -> Response {
    if body.is_empty() {
        return bad_req("missing bbody");
    }
    match crate::hwr::send_request(&app.cfg, &body).await {
        Ok(resp) => bytes_response(resp, crate::hwr::JIIX),
        Err(e) => {
            tracing::error!("{e}");
            bad_req("cannot send")
        }
    }
}

// ---- integrations

fn user_for(app: &S, d: &Device) -> Result<crate::user::User, Response> {
    app.st.get_user(&d.uid).map_err(err500)
}

fn supports_calendar(user_agent: &str) -> bool {
    // calendars arrived with software 3.27; older tablets choke on the unknown provider type
    static RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let re = RE.get_or_init(|| regex::Regex::new(r"xochitl/(\d+)\.(\d+)").unwrap());
    match re.captures(user_agent) {
        None => true,
        Some(c) => {
            let major: u32 = c[1].parse().unwrap_or(0);
            let minor: u32 = c[2].parse().unwrap_or(0);
            major > 3 || (major == 3 && minor >= 27)
        }
    }
}

async fn integrations_list(State(app): State<S>, d: Device, headers: HeaderMap) -> Response {
    let Ok(user) = app.st.get_user(&d.uid) else { return status(StatusCode::UNAUTHORIZED) };
    let ua = headers.get(header::USER_AGENT).and_then(|v| v.to_str().ok()).unwrap_or("");
    let mut list = integrations::list(&user);
    if !supports_calendar(ua) {
        list.retain(|i| i.provider_type != "Calendar");
    }
    // what the reMarkable is shown, to tell why an integration it should list does not appear
    let kinds: Vec<String> = list.iter().map(|i| format!("{} {}", i.provider_type, i.provider)).collect();
    tracing::info!("the reMarkable ({ua}) asked for its integrations: {}", if kinds.is_empty() { "none".to_string() } else { kinds.join(", ") });
    Json(json!({ "integrations": if list.is_empty() { Value::Null } else { json!(list) } })).into_response()
}

/// The storage integration the reMarkable asks for. One the account no longer has (removed on the server, while the
/// reMarkable still holds the list it fetched before) answers 404 and is logged as a warning with what was asked.
fn storage_for(app: &S, user: &crate::user::User, integration: &str, what: &str) -> Result<integrations::StorageProvider, Response> {
    let id = sanitize(integration);
    if integrations::find(user, &id).is_err() {
        let have: Vec<&str> = user.integrations.iter().filter(|i| integrations::provider_type(&i.provider) == "Storage").map(|i| i.id.as_str()).collect();
        tracing::warn!(
            "the reMarkable asked for {what} of the storage integration {id}, which this account does not have (its storage integrations: {}); it holds an integration list from before one was removed, answered 404",
            if have.is_empty() { "none".to_string() } else { have.join(", ") }
        );
        return Err(status(StatusCode::NOT_FOUND));
    }
    integrations::storage_provider(user, &id, &app.obsidian).map_err(err500)
}

async fn integration_folder(State(app): State<S>, d: Device, Path((integration, folder)): Path<(String, String)>, Query(q): Query<HashMap<String, String>>) -> Response {
    let depth = q.get("folderDepth").map(|s| s.parse::<i64>().unwrap_or(0)).unwrap_or(1);
    let user = match user_for(&app, &d) {
        Ok(u) => u,
        Err(r) => return r,
    };
    let provider = match storage_for(&app, &user, &integration, "a folder") {
        Ok(p) => p,
        Err(r) => return r,
    };
    match provider.list(&sanitize(&folder), depth).await {
        Ok(f) => Json(f).into_response(),
        Err(e) => err500(e),
    }
}

async fn integration_metadata(State(app): State<S>, d: Device, Path((integration, file)): Path<(String, String)>) -> Response {
    let user = match user_for(&app, &d) {
        Ok(u) => u,
        Err(r) => return r,
    };
    let provider = match storage_for(&app, &user, &integration, "a file's metadata") {
        Ok(p) => p,
        Err(r) => return r,
    };
    match provider.metadata(&sanitize(&file)) {
        Ok(m) => Json(m).into_response(),
        Err(e) => err500(e),
    }
}

pub fn download_response(dl: Download, content_type: &str) -> Response {
    match dl {
        Download::File(path, size) => file_response(&path, Some(size), content_type),
        Download::Bytes(b) => bytes_response(b, content_type),
        Download::Response(resp, len) => {
            let mut out = Response::new(Body::from_stream(resp.bytes_stream()));
            if let Ok(v) = HeaderValue::from_str(content_type) {
                out.headers_mut().insert(header::CONTENT_TYPE, v);
            }
            if let Some(l) = len {
                out.headers_mut().insert(header::CONTENT_LENGTH, HeaderValue::from(l));
            }
            out
        }
    }
}

async fn integration_file(State(app): State<S>, d: Device, Path((integration, file)): Path<(String, String)>) -> Response {
    let user = match user_for(&app, &d) {
        Ok(u) => u,
        Err(r) => return r,
    };
    let provider = match storage_for(&app, &user, &integration, "a file") {
        Ok(p) => p,
        Err(r) => return r,
    };
    match provider.download(&sanitize(&file)).await {
        Ok(dl) => download_response(dl, "application/octet-stream"),
        Err(e) => err500(format!("cannot download file: {e}")),
    }
}

async fn integration_upload(State(app): State<S>, d: Device, Path((integration, folder)): Path<(String, String)>, Query(q): Query<HashMap<String, String>>, body: Bytes) -> Response {
    let name = sanitize(q.get("name").map(|s| s.as_str()).unwrap_or(""));
    let file_type = sanitize(q.get("fileType").map(|s| s.as_str()).unwrap_or(""));
    let user = match user_for(&app, &d) {
        Ok(u) => u,
        Err(r) => return r,
    };
    let provider = match storage_for(&app, &user, &integration, "an upload") {
        Ok(p) => p,
        Err(r) => return r,
    };
    match provider.upload(&sanitize(&folder), &name, &file_type, body.to_vec()).await {
        Ok(id) => Json(json!({ "id": id })).into_response(),
        Err(e) => err500(e),
    }
}

async fn integration_message(State(app): State<S>, d: Device, Path(integration): Path<String>, mut form: Multipart) -> Response {
    let user = match user_for(&app, &d) {
        Ok(u) => u,
        Err(r) => return r,
    };
    let cfg = match integrations::find(&user, &sanitize(&integration)) {
        Ok(c) if integrations::provider_type(&c.provider) == "Messaging" => c.clone(),
        Ok(_) => return err500("can't get integration"),
        Err(_) => {
            tracing::warn!("the reMarkable shared a page to the integration {}, which this account does not have; it holds an integration list from before one was removed, answered 404", sanitize(&integration));
            return status(StatusCode::NOT_FOUND);
        }
    };
    let (mut attachment, mut data) = (None, None);
    let mut seen: Vec<String> = Vec::new();
    loop {
        let field = match form.next_field().await {
            Ok(Some(f)) => f,
            Ok(None) => break,
            Err(e) if e.status() == StatusCode::PAYLOAD_TOO_LARGE => return status(e.status()),
            Err(_) => return bad_req("not multiform"),
        };
        let name = field.name().unwrap_or("").to_string();
        seen.push(match field.content_type() {
            Some(t) => format!("{name} ({t})"),
            None => name.clone(),
        });
        match name.as_str() {
            "attachment" if attachment.is_none() => match field.bytes().await {
                Ok(b) => attachment = Some(b),
                Err(e) if e.status() == StatusCode::PAYLOAD_TOO_LARGE => return status(e.status()),
                Err(_) => {}
            },
            "data" if data.is_none() => data = field.text().await.ok(),
            _ => {}
        }
    }
    // names only, never what is in them: the form and the keys of its data, as the reMarkable sends them
    let keys: Vec<String> = data.as_deref().and_then(|d| serde_json::from_str::<Value>(d).ok()).and_then(|v| v.as_object().map(|o| o.keys().cloned().collect())).unwrap_or_default();
    tracing::info!("the reMarkable shared a page to the {} integration with the fields: {}; data keys: {}", cfg.provider, seen.join(", "), if keys.is_empty() { "none".to_string() } else { keys.join(", ") });
    let Some(attachment) = attachment else { return bad_req("no attachment") };
    // the screenshot is forwarded as png, whatever (decodable) image the tablet sent
    let png = match crate::pages::decode_image(&attachment) {
        Ok(img) => {
            let mut out = std::io::Cursor::new(Vec::new());
            if img.write_to(&mut out, image::ImageFormat::Png).is_err() {
                return bad_req("unable to decode attachment");
            }
            out.into_inner()
        }
        Err(_) => return bad_req("unable to decode attachment"),
    };
    let Some(data) = data else { return bad_req("missing data") };
    // normalize to the shape the Go server forwarded: {"destinations": [...]}
    let destinations = serde_json::from_str::<Value>(&data).ok().and_then(|v| v.get("destinations").cloned()).unwrap_or(Value::Null);
    match integrations::send_message(&cfg, integrations::net::Reach::of(&user), json!({ "destinations": destinations }).to_string(), png).await {
        Ok(id) => Json(json!({ "id": id })).into_response(),
        Err(e) => {
            tracing::error!("{e}");
            bad_req("unable to send the message")
        }
    }
}

async fn integration_calendar(State(app): State<S>, d: Device, Path(integration): Path<String>) -> Response {
    let user = match user_for(&app, &d) {
        Ok(u) => u,
        Err(r) => return r,
    };
    let cfg = match integrations::find(&user, &sanitize(&integration)) {
        Ok(c) if c.provider == integrations::ICS => c.clone(),
        _ => return err500("can't get calendar integration"),
    };
    let now = Utc::now();
    match integrations::ics::list_events(&cfg.address, cfg.insecure, integrations::net::Reach::of(&user), now, now + chrono::Duration::hours(72)).await {
        Ok(r) => Json(r).into_response(),
        Err(e) => err500(e),
    }
}

// ---- screenshare (http signaling used by the tablet)

fn room_time(t: DateTime<Utc>) -> String {
    rfc3339nano(t)
}

/// A room is only visible to the account that owns it.
fn own_room(app: &S, uid: &str, room: &str) -> bool {
    app.rooms.room_owner(room).as_deref() == Some(uid)
}

fn room_not_found() -> Response {
    (StatusCode::NOT_FOUND, Json(json!({"error": "room not found"}))).into_response()
}

async fn screenshare_create_room(State(app): State<S>, d: Device) -> Response {
    let (room_id, created) = app.rooms.create_room(&d.uid, &d.device_id);
    app.hub.notify_screenshare_room_created(&d.uid, &d.device_id, &room_id);
    (StatusCode::CREATED, Json(json!({"roomId": room_id, "createdAt": room_time(created), "iceServers": app.cfg.ice_servers}))).into_response()
}

async fn screenshare_delete_room(State(app): State<S>, d: Device, Path(room): Path<String>) -> StatusCode {
    if own_room(&app, &d.uid, &room) {
        app.rooms.delete_room(&room);
    }
    StatusCode::NO_CONTENT
}

async fn screenshare_join_active(State(app): State<S>, d: Device) -> Response {
    match app.rooms.find_active_room(&d.uid) {
        Some(room_id) => Json(json!({"roomId": room_id, "clients": app.rooms.clients(&room_id), "iceServers": app.cfg.ice_servers})).into_response(),
        None => (StatusCode::NOT_FOUND, Json(json!({"error": "no active room"}))).into_response(),
    }
}

async fn screenshare_keepalive(State(app): State<S>, d: Device, Path(room): Path<String>) -> StatusCode {
    // after a server restart the tablet keeps its room alive, so the room is brought back
    let is_uuid = room.len() == 36 && uuid::Uuid::parse_str(&room).is_ok();
    if is_uuid && !d.device_id.is_empty() && app.rooms.restore_room(&room, &d.uid, &d.device_id) {
        app.hub.notify_screenshare_room_created(&d.uid, &d.device_id, &room);
    }
    if own_room(&app, &d.uid, &room) {
        app.rooms.keepalive(&room);
    }
    StatusCode::OK
}

async fn screenshare_get_room(State(app): State<S>, d: Device, Path(room): Path<String>) -> Response {
    match app.rooms.room_info(&room) {
        Some((created, clients)) if own_room(&app, &d.uid, &room) => Json(json!({"roomId": room, "createdAt": room_time(created), "clients": clients})).into_response(),
        _ => room_not_found(),
    }
}

async fn screenshare_broadcast(State(app): State<S>, d: Device, Path(room): Path<String>, body: Bytes) -> Response {
    if !own_room(&app, &d.uid, &room) {
        return room_not_found();
    }
    let parsed: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    app.rooms.add_broadcast(&room, &d.device_id, parsed.clone());
    // relay to the user's other devices over the notification socket
    let mut inner = match parsed.get("payload") {
        Some(p) if p.is_object() => p.clone(),
        _ if parsed.is_object() => parsed,
        _ => json!({}),
    };
    inner["sourceDeviceID"] = json!(d.device_id);
    app.hub.notify_screenshare(&d.uid, &d.device_id, &inner);
    status(StatusCode::OK)
}

#[derive(Deserialize)]
pub struct DirectMessage {
    #[serde(default)]
    pub payload: Value,
    #[serde(rename = "targetClientId", default)]
    pub target_client_id: String,
}

async fn screenshare_direct(State(app): State<S>, d: Device, Path(room): Path<String>, body: Bytes) -> Response {
    if !own_room(&app, &d.uid, &room) {
        return room_not_found();
    }
    let Ok(msg) = serde_json::from_slice::<DirectMessage>(&body) else { return bad_req("invalid body") };
    app.rooms.add_direct(&room, &d.device_id, &msg.target_client_id, msg.payload.clone());
    let mut inner = if msg.payload.is_object() { msg.payload } else { json!({}) };
    inner["sourceDeviceID"] = json!(d.device_id);
    app.hub.notify_screenshare_to(&d.uid, &d.device_id, &msg.target_client_id, &inner);
    status(StatusCode::OK)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::blob::sign_url_params;

    #[test]
    fn check_files_lists_the_missing_blobs() {
        let (_d, st) = crate::storage::testutil::storage();
        let have = "ab".repeat(32);
        st.store_blob("u", &have, b"data").unwrap();
        let req: CheckFiles = serde_json::from_str(&format!(r#"{{"filename":"x","files":["{have}","{}","../x"],"reason":"t"}}"#, "cd".repeat(32))).unwrap();
        assert_eq!(missing_blobs(&st, "u", &req.files), ["cd".repeat(32), "../x".to_string()]);
        let none: CheckFiles = serde_json::from_str(r#"{"files":null}"#).unwrap();
        assert!(missing_blobs(&st, "u", &none.files).is_empty());
    }

    /// A sync is noted on a tablet's timeline only for the account its link belongs to: another account syncing under
    /// the same device id, which a tablet says of itself at pairing, notes nothing there.
    #[tokio::test]
    async fn only_the_link_s_own_account_notes_a_sync_on_its_timeline() {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = crate::config::Config::for_tests();
        cfg.data_dir = dir.path().to_path_buf();
        let app = crate::api::App::new(std::sync::Arc::new(cfg)).unwrap();
        std::fs::create_dir_all(dir.path().join("tablets/tablet1")).unwrap();
        app.links.save("tablet1", &crate::link::LinkInfo { linked: true, account: "alice".into(), ..Default::default() }).unwrap();
        assert!(note_root_sync(&app, "bob", "tablet1", String::new(), String::new()).is_none(), "another account's sync is not noted");
        assert!(app.links.timeline("tablet1").is_empty());
        note_root_sync(&app, "alice", "tablet1", String::new(), String::new()).expect("the link's own account").await.unwrap();
        assert_eq!(app.links.timeline("tablet1").iter().map(|e| e.kind.as_str()).collect::<Vec<_>>(), ["sync"]);
        assert!(app.links.link_of("tablet1", "bob").is_none() && app.links.link_of("tablet1", "").is_none());
    }

    /// The bodies a route holds in memory stop at that route's cap, not at the uploads' one.
    #[tokio::test]
    async fn bodies_held_in_memory_have_their_own_cap() {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = crate::config::Config::for_tests();
        cfg.data_dir = dir.path().to_path_buf();
        let app = super::super::App::new(std::sync::Arc::new(cfg)).unwrap();
        let claims = crate::auth::UserClaims {
            profile: crate::auth::Auth0Profile { user_id: "auth0|u".into(), ..Default::default() },
            device_id: "d".into(),
            version: crate::auth::TOKEN_VERSION,
            scopes: "sync:tortoise".into(),
            ..Default::default()
        };
        let token = crate::auth::sign(&claims, &app.cfg.jwt_secret_key).unwrap();
        // an account with a messaging integration, so the page is read rather than refused for a missing one
        let mut user = crate::user::User::new("u", "CHANGE_ME").unwrap();
        user.integrations.push(crate::user::IntegrationConfig { id: "i".into(), provider: crate::integrations::WEBHOOK.into(), endpoint: "http://192.0.2.1/hook".into(), ..Default::default() });
        app.st.update_user(&user).unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let router = super::super::router(app).into_make_service_with_connect_info::<std::net::SocketAddr>();
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        let http = reqwest::Client::new();
        // one attachment field, `len` bytes in all
        let post = |path: &str, len: usize| {
            let (head, tail) = (b"--x\r\nContent-Disposition: form-data; name=\"attachment\"; filename=\"a.pdf\"\r\n\r\n".to_vec(), b"\r\n--x--\r\n".to_vec());
            let mut body = head.clone();
            body.resize(len - tail.len(), b'x');
            body.extend_from_slice(&tail);
            http.post(format!("{base}{path}")).bearer_auth(&token).header("content-type", "multipart/form-data; boundary=x").body(body).send()
        };
        // a body over the cap is refused by its stated length, often before it is all sent
        let refused = |r: reqwest::Result<reqwest::Response>| r.map_or(true, |r| r.status() == 413);
        let over = MESSAGE_BODY + 1;
        assert!(refused(post("/integrations/v2/messaging/i/message", over).await));
        assert!(!refused(post("/integrations/v2/storage/i/files/f", over).await));
        assert!(refused(post("/share/v1/email", MAIL_BODY + 1).await));
        assert!(!refused(post("/share/v1/email", over).await));
    }

    /// The device management poll is answered 404, which keeps the tablet unmanaged (upstream PR #526).
    #[tokio::test]
    async fn device_management_is_answered_not_found() {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = crate::config::Config::for_tests();
        cfg.data_dir = dir.path().to_path_buf();
        let app = super::super::App::new(std::sync::Arc::new(cfg)).unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let router = super::super::router(app).into_make_service_with_connect_info::<std::net::SocketAddr>();
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        let http = reqwest::Client::new();
        for r in [http.get(format!("{base}/mdm/devices/v0/instruction")), http.get(format!("{base}/mdm/v1/instruction")), http.post(format!("{base}/mdm/v1/instruction/status")).body("{}")] {
            let r = r.send().await.unwrap();
            assert_eq!((r.status().as_u16(), r.bytes().await.unwrap().len()), (404, 0));
        }
    }

    /// A pairing that names a device of another account pairs, but leaves that device's tablet link as it is.
    #[tokio::test]
    async fn a_pairing_leaves_another_account_s_link_alone() {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = crate::config::Config::for_tests();
        cfg.data_dir = dir.path().to_path_buf();
        let app = super::super::App::new(std::sync::Arc::new(cfg)).unwrap();
        for id in ["alice", "bob"] {
            app.st.update_user(&crate::user::User::new(id, "CHANGE_ME").unwrap()).unwrap();
        }
        app.db.device_paired("alice", "tablet1", "reMarkable").unwrap();
        std::fs::create_dir_all(dir.path().join("tablets/tablet1")).unwrap();
        app.links.save("tablet1", &crate::link::LinkInfo { host_key: "alice's".into(), ..Default::default() }).unwrap();
        assert_eq!(device_of_another(&app, "bob", "tablet1").as_deref(), Some("alice"));
        assert_eq!(device_of_another(&app, "alice", "tablet1"), None);
        assert_eq!(device_of_another(&app, "bob", "tablet2"), None);
        // bob's pairing names alice's tablet, with the code of a link made for a new tablet
        let new = app.links.create("bob").unwrap();
        let code = app.codes.new_code("bob");
        let mut info = app.links.info(&new).unwrap();
        info.pair_code = code.to_lowercase();
        app.links.save(&new, &info).unwrap();
        let body = Bytes::from(format!(r#"{{"code":"{code}","deviceDesc":"reMarkable","deviceID":"tablet1"}}"#));
        assert_eq!(new_device(State(app.clone()), body).await.status(), StatusCode::OK);
        assert_eq!(app.links.info("tablet1").unwrap().host_key, "alice's", "alice's link is still hers");
        assert!(app.links.info(&new).is_some(), "the new link waits for its own tablet");
    }

    /// A shared page whose image says it is huge is refused without decoding it; a real page decodes.
    #[test]
    fn a_page_image_is_decoded_within_limits() {
        fn crc32(data: &[u8]) -> u32 {
            let mut c = !0u32;
            for &b in data {
                c ^= b as u32;
                for _ in 0..8 {
                    c = if c & 1 != 0 { 0xedb8_8320 ^ (c >> 1) } else { c >> 1 };
                }
            }
            !c
        }
        let mut png = Vec::new();
        image::DynamicImage::new_luma8(1404, 1872).write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
        assert!(crate::pages::decode_image(&png).is_ok());
        // the same file with its header saying a larger size, its checksum made right again: refused by the limits,
        // also where the decoder's own default (512 MB) would have allocated for it
        for side in [9_000u32, 100_000] {
            let mut huge = png.clone();
            huge[16..20].copy_from_slice(&side.to_be_bytes());
            huge[20..24].copy_from_slice(&side.to_be_bytes());
            let crc = crc32(&huge[12..29]);
            huge[29..33].copy_from_slice(&crc.to_be_bytes());
            assert!(matches!(crate::pages::decode_image(&huge), Err(image::ImageError::Limits(_))), "{side}");
        }
        assert!(crate::pages::decode_image(b"not an image").is_err());
    }

    /// The web ui's pages under /integrations/ are pages, not the reMarkable's API: only what is under
    /// /integrations/v1/ and v2/ and not served is a 404.
    #[tokio::test]
    async fn only_the_remarkable_s_integration_paths_need_a_device() {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = crate::config::Config::for_tests();
        cfg.data_dir = dir.path().to_path_buf();
        let app = super::super::App::new(std::sync::Arc::new(cfg)).unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let router = super::super::router(app).into_make_service_with_connect_info::<std::net::SocketAddr>();
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        let http = reqwest::Client::new();
        for page in ["/integrations/obsidian", "/integrations/obsidian/vault", "/integrations/paprika", "/integrations"] {
            assert_eq!(http.get(format!("{base}{page}")).send().await.unwrap().status(), 200, "{page}");
        }
        for api in ["/integrations/v1/x/unknown", "/integrations/v2/unknown/thing"] {
            assert_eq!(http.get(format!("{base}{api}")).bearer_auth("x").send().await.unwrap().status(), 404, "{api}");
        }
    }

    #[tokio::test]
    async fn an_upload_is_checked_against_its_crc() {
        let (dir, st) = crate::storage::testutil::storage();
        let app = super::super::App::new(st.cfg.clone()).unwrap();
        let id = rmapi::sync::index::sha256_hex(b"data");
        let with = |crc: &str| {
            let mut h = HeaderMap::new();
            h.insert(GCP_HASH_HEADER, HeaderValue::from_str(crc).unwrap());
            h
        };
        // a damaged upload is refused and not kept
        let wrong = with(&format!("crc32c={},md5=x", crc32c_b64(b"other")));
        let resp = store_upload(&app, "u", &id, &wrong, Body::from("data"), 0).await.unwrap_err();
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
        assert!(!app.st.blob_exists("u", &id));
        // the right crc, or none, is stored, and the crc is kept for the downloads
        let right = with(&format!("md5=x, crc32c={}", crc32c_b64(b"data")));
        store_upload(&app, "u", &id, &right, Body::from("data"), 0).await.unwrap();
        assert_eq!(app.st.read_blob("u", &id).unwrap(), b"data");
        assert!(std::fs::read_to_string(app.st.user_path("u").unwrap().join(".crc32c")).unwrap().contains(&id));
        store_upload(&app, "u", &rmapi::sync::index::sha256_hex(b"more"), &HeaderMap::new(), Body::from("more"), 0).await.unwrap();
        drop(dir);
    }

    /// A report of a page the tablet could not take needs the tablet's token, has a cap, and is logged without
    /// control or direction characters.
    #[tokio::test]
    async fn a_search_error_report_is_the_tablet_s_and_small() {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = crate::config::Config::for_tests();
        cfg.data_dir = dir.path().to_path_buf();
        let app = super::super::App::new(std::sync::Arc::new(cfg)).unwrap();
        app.st.update_user(&crate::user::User::new("u", "CHANGE_ME").unwrap()).unwrap();
        let claims = crate::auth::UserClaims {
            profile: crate::auth::Auth0Profile { user_id: "auth0|u".into(), ..Default::default() },
            device_id: "d".into(),
            version: crate::auth::TOKEN_VERSION,
            scopes: "sync:tortoise".into(),
            ..Default::default()
        };
        let token = crate::auth::sign(&claims, &app.cfg.jwt_secret_key).unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/search/v1/error", listener.local_addr().unwrap());
        let router = super::super::router(app).into_make_service_with_connect_info::<std::net::SocketAddr>();
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        let http = reqwest::Client::new();
        let report = br#"{"error":"test"}"#.to_vec();
        assert_eq!(http.post(&url).body(report.clone()).send().await.unwrap().status(), 401);
        assert_eq!(http.post(&url).bearer_auth(&token).body(report).send().await.unwrap().status(), 200);
        let big = format!(r#"{{"error":"{}"}}"#, "x".repeat(SEARCH_ERROR_BODY));
        assert!(http.post(&url).bearer_auth(&token).body(big).send().await.map_or(true, |r| r.status() == 413));
        // escapes in the JSON: a terminal sequence, a direction override, a next-line character
        let line = analytics_summary(br#"{"error":"a\u001b[2Jb\u202ec\u0085d"}"#);
        assert!(!line.chars().any(|c| c.is_control() || c == '\u{202e}'), "{line:?}");
        assert!(line.contains(r"a\u001b[2Jb?c?d"), "{line:?}");
    }

    /// A blob is what its name says: its SHA-256, or a schema 3 index's hash of hashes. Other content is refused,
    /// and a blob that is what its name says is never replaced.
    #[tokio::test]
    async fn a_blob_is_what_its_name_says() {
        use rmapi::sync::index::{hash_of_hashes, sha256_hex};
        let (dir, st) = crate::storage::testutil::storage();
        let app = super::super::App::new(st.cfg.clone()).unwrap();
        let none = HeaderMap::new();
        let id = sha256_hex(b"page");
        let resp = store_upload(&app, "u", &id, &none, Body::from("other"), 0).await.unwrap_err();
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
        assert!(!app.st.blob_exists("u", &id));
        store_upload(&app, "u", &id, &none, Body::from("page"), 0).await.unwrap();
        // a schema 3 index is named by its rows' hashes; another document's index with the same hashes is refused,
        // and the same rows with a corrected size keep the first
        let index = format!("3\n{id}:0:doc.content:0:4\n");
        let mut rows = rmapi::sync::Index::parse(index.as_bytes()).unwrap().entries;
        let named = hash_of_hashes(&mut rows).unwrap();
        store_upload(&app, "u", &named, &none, Body::from(index.clone()), 0).await.unwrap();
        let other_doc = format!("3\n{id}:0:copy.content:0:4\n");
        let resp = store_upload(&app, "u", &named, &none, Body::from(other_doc), 0).await.unwrap_err();
        assert_eq!(resp.status(), StatusCode::CONFLICT);
        store_upload(&app, "u", &named, &none, Body::from(format!("3\n{id}:0:doc.content:0:5\n")), 0).await.unwrap();
        assert_eq!(app.st.read_blob("u", &named).unwrap(), index.as_bytes());
        // a blob stored before this check, damaged, gives way to the right content
        app.st.store_blob("u", &sha256_hex(b"fix"), b"broken").unwrap();
        store_upload(&app, "u", &sha256_hex(b"fix"), &none, Body::from("fix"), 0).await.unwrap();
        assert_eq!(app.st.read_blob("u", &sha256_hex(b"fix")).unwrap(), b"fix");
        // a name that is not a hash has nothing to compare
        store_upload(&app, "u", "doc", &none, Body::from("anything"), 0).await.unwrap();
        drop(dir);
    }

    /// Blobs shaped as a tablet uploads them (pages, metadata, a PDF, schema 3 document and root indexes named by
    /// their rows' hashes, a schema 4 index named by its bytes, an empty library) are taken; a changed one is not.
    #[tokio::test]
    async fn blobs_shaped_as_a_tablet_sends_them_are_taken() {
        use crate::storage::blob::content_matches;
        let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/blobs");
        let (dir, st) = crate::storage::testutil::storage();
        let app = super::super::App::new(st.cfg.clone()).unwrap();
        let (mut by_rows, mut by_bytes) = (0, 0);
        for f in std::fs::read_dir(&fixtures).unwrap() {
            let path = f.unwrap().path();
            let name = path.file_name().unwrap().to_str().unwrap().to_string();
            let data = std::fs::read(&path).unwrap();
            assert_eq!(content_matches(&name, &path).unwrap(), Some(true), "{name}");
            if rmapi::sync::index::sha256_hex(&data) == name { by_bytes += 1 } else { by_rows += 1 }
            // through the upload, with the crc the tablet sends beside it
            let mut h = HeaderMap::new();
            h.insert(GCP_HASH_HEADER, HeaderValue::from_str(&format!("crc32c={}", crc32c_b64(&data))).unwrap());
            store_upload(&app, "u", &name, &h, Body::from(data.clone()), 0).await.unwrap();
            assert_eq!(app.st.read_blob("u", &name).unwrap(), data);
            // the same name over other bytes is refused, and the stored blob stays
            let other = match rmapi::sync::Index::parse(&data) {
                // an index: the first character of its last row's hash changes
                Ok(ix) if !ix.entries.is_empty() => {
                    let mut o = data.clone();
                    let i = o[..o.len() - 1].iter().rposition(|b| *b == b'\n').unwrap() + 1;
                    o[i] = if o[i] == b'0' { b'1' } else { b'0' };
                    o
                }
                // an empty index gains a row
                Ok(_) => [data.as_slice(), format!("{name}:0:x:0:1\n").as_bytes()].concat(),
                Err(_) => [data.as_slice(), b"\n"].concat(),
            };
            let tmp = dir.path().join("changed");
            std::fs::write(&tmp, &other).unwrap();
            assert_eq!(content_matches(&name, &tmp).unwrap(), Some(false), "{name} changed");
            assert_eq!(store_upload(&app, "u", &name, &HeaderMap::new(), Body::from(other), 0).await.unwrap_err().status(), StatusCode::BAD_REQUEST);
            assert_eq!(app.st.read_blob("u", &name).unwrap(), data);
        }
        assert!(by_rows >= 4 && by_bytes >= 10, "{by_rows} named by rows, {by_bytes} by bytes");
    }

    #[test]
    fn the_crc_is_read_from_the_hash_header() {
        let h = |v: &str| {
            let mut m = HeaderMap::new();
            m.insert(GCP_HASH_HEADER, HeaderValue::from_str(v).unwrap());
            m
        };
        assert_eq!(sent_crc(&h(&format!("crc32c={}", crc32c_b64(b"x")))), Some(crc32c::crc32c(b"x")));
        assert_eq!(sent_crc(&h("md5=abc")), None);
        assert_eq!(sent_crc(&h("crc32c=!!")), None);
        assert_eq!(sent_crc(&HeaderMap::new()), None);
    }

    #[tokio::test]
    async fn json_replies_carry_their_crc() {
        let body = json!({"missingFiles": null});
        let resp = crc_json(&body);
        let hash = resp.headers()[GCP_HASH_HEADER].to_str().unwrap().to_string();
        let bytes = axum::body::to_bytes(resp.into_body(), 1024).await.unwrap();
        assert_eq!(&bytes[..], br#"{"missingFiles":null}"#);
        assert_eq!(hash, format!("crc32c={}", crc32c_b64(&bytes)));
    }

    #[test]
    fn analytics_are_summed_up_on_one_line() {
        let body = b"{\n  \"events\": [ {\"name\": \"search\"} ]\n}";
        assert_eq!(analytics_summary(body), r#"{"events":[{"name":"search"}]}"#);
        assert_eq!(analytics_summary(&[0x1f, 0x8b, 0]), "3 bytes that are not json");
        let long = format!("{{\"a\":\"{}\"}}", "x".repeat(5000));
        assert!(analytics_summary(long.as_bytes()).ends_with("...") && analytics_summary(long.as_bytes()).chars().count() == 4003);
    }

    #[test]
    fn an_attachment_without_a_name_still_gets_one() {
        assert_eq!(inbox_name("Week.pdf", "", "application/pdf", b"%PDF"), "Week.pdf");
        // "Send to vault": no file name, no subject
        let dated = inbox_name("", "", "application/pdf", b"%PDF-1.7");
        assert!(dated.starts_with("reMarkable 20") && dated.ends_with(".pdf"), "{dated}");
        assert_eq!(inbox_name("attachment", "Trip plan", "", b"%PDF-1.7"), "Trip plan.pdf");
        assert_eq!(inbox_name("Page 3", "", "image/png; charset=binary", b""), "Page 3.png");
        assert_eq!(inbox_name("", "Sketch", "", b"<svg xmlns"), "Sketch.svg");
        assert_eq!(inbox_name("notes.v2", "", "", b"??"), "notes.v2");
    }

    #[test]
    fn the_vault_address_is_taken_out_of_the_recipients() {
        let to = crate::email::parse_address_list("a@example.com, Vault <OBSIDIAN@vault.invalid>").unwrap();
        let (vault, rest) = split_vault(to, crate::config::VAULT_EMAIL);
        assert!(vault);
        assert_eq!(rest.iter().map(|a| a.address.as_str()).collect::<Vec<_>>(), ["a@example.com"]);
        let (vault, rest) = split_vault(crate::email::parse_address_list("a@example.com").unwrap(), crate::config::VAULT_EMAIL);
        assert!(!vault && rest.len() == 1);
    }

    #[test]
    fn calendar_support_by_version() {
        assert!(supports_calendar("some-app/1.0"));
        assert!(supports_calendar("xochitl/3.27.1"));
        assert!(supports_calendar("xochitl/4.0"));
        assert!(!supports_calendar("xochitl/3.26.0.68"));
    }

    #[test]
    fn content_types() {
        assert_eq!(ext_from_content_type("application/pdf"), Some(".pdf"));
        assert_eq!(ext_from_content_type("application/epub+zip; charset=binary"), Some(".epub"));
        assert_eq!(ext_from_content_type("text/html"), None);
    }

    /// A signed blob url opens only the blob of the account it was signed for, with its fields exactly as signed.
    #[tokio::test]
    async fn a_signed_blob_url_reaches_only_what_it_was_signed_for() {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = crate::config::Config::for_tests();
        cfg.data_dir = dir.path().to_path_buf();
        let app = super::super::App::new(std::sync::Arc::new(cfg)).unwrap();
        for uid in ["a", "b", "ab", "abc", "name@example.com"] {
            app.st.register_user(&crate::user::User::new(uid, "CHANGE_ME").unwrap()).unwrap();
            app.st.store_blob(uid, "doc", format!("doc of {uid}").as_bytes()).unwrap();
            app.st.store_blob(uid, "cdoc", format!("cdoc of {uid}").as_bytes()).unwrap();
        }
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let router = super::super::router(app.clone()).into_make_service_with_connect_info::<std::net::SocketAddr>();
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        let http = reqwest::Client::new();
        let key = app.cfg.jwt_secret_key.clone();
        let exp = (chrono::Utc::now().timestamp() + 60).to_string();
        let get = |uid: &str, blobid: &str, sig: &str| {
            let url = format!("{base}/blobstorage?blobid={}&exp={exp}&scope=read&signature={sig}&uid={}", urlencoding::encode(blobid), urlencoding::encode(uid));
            let http = http.clone();
            async move {
                let r = http.get(url).send().await.unwrap();
                (r.status().as_u16(), r.text().await.unwrap_or_default())
            }
        };
        let put = |uid: &str, blobid: &str, sig: &str| {
            let url = format!("{base}/blobstorage?blobid={}&exp={exp}&scope=write&signature={sig}&uid={}", urlencoding::encode(blobid), urlencoding::encode(uid));
            let http = http.clone();
            async move { http.put(url).body("x").send().await.unwrap().status().as_u16() }
        };

        // the url the server hands out works, for an e-mail address as the account too
        for uid in ["a", "name@example.com"] {
            let (url, _) = app.st.blob_url(uid, "doc", false).unwrap();
            let r = http.get(format!("{base}{url}")).send().await.unwrap();
            assert_eq!(r.status(), 200, "{uid}");
            assert_eq!(r.text().await.unwrap(), format!("doc of {uid}"));
        }

        // a signature for one account, with its fields split another way, opens nothing
        let sig = sign_url_params(&["a", "/bdoc", &exp, READ_SCOPE], &key).unwrap();
        assert_eq!(get("a/b", "doc", &sig).await.0, 403);
        let sig = sign_url_params(&["ab", "cdoc", &exp, READ_SCOPE], &key).unwrap();
        assert_eq!(get("abc", "doc", &sig).await.0, 403);
        assert_eq!(get("ab", "cdoc", &sig).await, (200, "cdoc of ab".to_string()), "the url as signed works");
        let sig = sign_url_params(&["ab", "cdoc", &exp, WRITE_SCOPE], &key).unwrap();
        assert_eq!(put("abc", "doc", &sig).await, 403);
        // an id that cleaning would change is refused, not cleaned, even when it is the one signed
        for (uid, blobid) in [("x/a", "doc"), ("a", "do.c"), ("a", "../doc"), ("a", "")] {
            let sig = sign_url_params(&[uid, if blobid.is_empty() { "-" } else { blobid }, &exp, READ_SCOPE], &key).unwrap();
            assert_eq!(get(uid, blobid, &sig).await.0, 403, "{uid} {blobid}");
        }
        assert_eq!(app.st.read_blob("abc", "doc").unwrap(), b"doc of abc", "nothing was written");

        // the server signs only a plain blob id
        let d = super::super::Device { uid: "a".into(), device_id: "d".into(), device_desc: "t".into(), sync15: true };
        for bad in ["/broot", "..", "a/b", "ro.ot", ""] {
            let body = serde_json::to_vec(&json!({"relative_path": bad})).unwrap();
            assert_eq!(blob_url_response(&app, &d, &body, false).status(), StatusCode::BAD_REQUEST, "{bad}");
        }
        let body = serde_json::to_vec(&json!({"relative_path": "root"})).unwrap();
        assert_eq!(blob_url_response(&app, &d, &body, true).status(), StatusCode::OK);
        assert!(app.st.blob_url("a/b", "root", false).is_err() && app.st.blob_url("a", "/root", false).is_err());
    }

    /// An upload stops at the size cap and when the disk is down to its floor, and leaves no partial file.
    #[tokio::test]
    async fn an_upload_stops_at_the_cap_and_the_floor() {
        let (_dir, st) = crate::storage::testutil::storage();
        let app = super::super::App::new(st.cfg.clone()).unwrap();
        let chunks = |n: usize| futures::stream::iter((0..n).map(|_| Ok::<_, std::io::Error>(Bytes::from(vec![7u8; 1 << 20]))));
        let tmp = app.st.temp_path("u").unwrap();
        // plenty of room
        assert_eq!(receive(&app, chunks(3), &tmp).await.unwrap().0, 3 << 20);
        // over the cap: 413, and the file is gone
        *app.st.fake_cap.lock() = Some(2 << 20);
        let r = receive(&app, chunks(3), &tmp).await.unwrap_err();
        assert_eq!(r.status(), StatusCode::PAYLOAD_TOO_LARGE);
        assert!(!tmp.exists());
        *app.st.fake_cap.lock() = None;
        // below the floor before it starts, and when the disk fills while it arrives: 507
        *app.st.fake_free.lock() = Some(10 << 20);
        assert_eq!(receive(&app, chunks(1), &tmp).await.unwrap_err().status(), StatusCode::INSUFFICIENT_STORAGE);
        let mut upload = {
            *app.st.fake_free.lock() = Some(u64::MAX);
            app.st.upload().unwrap()
        };
        assert!(upload.take(1 << 20).is_ok());
        *app.st.fake_free.lock() = Some(0);
        let full = upload.take(64 << 20).unwrap_err();
        assert_eq!(full, crate::storage::NoRoom::DiskFull(crate::storage::disk_floor()));
        assert_eq!(full.to_string(), "the server's disk has less than 1024 MB free");
        // a blob upload through the server is refused the same way, and nothing is stored
        let id = "cd".repeat(32);
        let r = store_upload(&app, "u", &id, &HeaderMap::new(), Body::from("data"), 0).await.unwrap_err();
        assert_eq!(r.status(), StatusCode::INSUFFICIENT_STORAGE);
        assert!(!app.st.blob_exists("u", &id));
    }
}
