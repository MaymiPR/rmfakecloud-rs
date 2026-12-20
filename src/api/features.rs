//! Web ui endpoints beyond the original server: live events and activity history, archive, sharing
//! between users, paired devices, sent emails and the admin log view.

use super::{bad_req, err500, parse_json, status, Admin, Web, S};
use crate::events::Event;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::sse::{Event as SseEvent, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::json;
use std::convert::Infallible;
use std::sync::Arc;
use tokio::sync::broadcast::error::RecvError;

pub fn routes() -> Router<S> {
    Router::new()
        .route("/ui/api/events", get(events))
        .route("/ui/api/events/stream", get(event_stream))
        .route("/ui/api/emails", get(emails))
        .route("/ui/api/devices", get(devices))
        .route("/ui/api/devices/{id}", delete(remove_device).patch(rename_device))
        .route("/ui/api/devices/{id}/sync", post(sync_device))
        .route("/ui/api/archive", get(archive_list))
        .route("/ui/api/archive/{id}/restore", post(archive_restore))
        .route("/ui/api/archive/{id}/trash", post(archive_trash))
        .route("/ui/api/archive/{id}", delete(archive_delete))
        .route("/ui/api/documents/{id}/archive", post(archive_document))
        .route("/ui/api/documents/{id}/share", post(share_document))
        .route("/ui/api/shares", get(shares))
        .route("/ui/api/root/held", get(root_held))
        .route("/ui/api/root/held/allow", post(root_held_allow))
        .route("/ui/api/root/held/keep", post(root_held_keep))
        .route("/ui/api/sharetargets", get(share_targets))
        .route("/ui/api/admin/logs", get(logs))
        .route("/ui/api/search", get(search_text))
        .route("/ui/api/templates", get(templates_list).post(templates_upload).layer(axum::extract::DefaultBodyLimit::max(TEMPLATES_BODY)))
        .route("/ui/api/templates/{name}", delete(templates_delete))
        .route("/ui/api/fonts", get(fonts_list).post(fonts_upload).layer(axum::extract::DefaultBodyLimit::max(FONTS_BODY)))
        .route("/ui/api/fonts/{file}", delete(fonts_delete))
}

fn db_list(r: anyhow::Result<Vec<serde_json::Value>>) -> Response {
    match r {
        Ok(v) => Json(v).into_response(),
        Err(e) => err500(e),
    }
}

/// Archive and sharing work on the hash tree, which only sync 1.5 accounts have.
fn needs_sync15(web: &Web) -> Result<(), Response> {
    if web.sync15 {
        Ok(())
    } else {
        Err(bad_req("not available for accounts on the old sync protocol"))
    }
}

async fn events(State(app): State<S>, web: Web) -> Response {
    db_list(app.db.events(&web.uid, 100))
}

/// Server-sent events: one message per thing that happens to the signed-in account.
async fn event_stream(State(app): State<S>, web: Web) -> Sse<impl futures::Stream<Item = Result<SseEvent, Infallible>>> {
    use futures::StreamExt;
    let stream = for_account(app.events.subscribe(), web.uid).map(|data| Ok(SseEvent::default().data(data)));
    Sse::new(stream).keep_alive(KeepAlive::new().interval(std::time::Duration::from_secs(20)))
}

/// The messages of the stream for account `uid`: each of its events as JSON. When the page read too slowly and
/// events were dropped for it, one `{"kind": "reload", "missed": n}` tells it to read everything again rather than
/// show a state that skipped them.
fn for_account(rx: tokio::sync::broadcast::Receiver<Arc<Event>>, uid: String) -> impl futures::Stream<Item = String> {
    futures::stream::unfold(rx, move |mut rx| {
        let uid = uid.clone();
        async move {
            loop {
                match rx.recv().await {
                    Ok(ev) if ev.uid == uid => return Some((serde_json::to_string(&*ev).unwrap_or_default(), rx)),
                    Err(RecvError::Lagged(missed)) => return Some((json!({"kind": "reload", "missed": missed}).to_string(), rx)),
                    Ok(_) => continue,
                    Err(RecvError::Closed) => return None,
                }
            }
        }
    })
}

async fn emails(State(app): State<S>, web: Web) -> Response {
    db_list(app.db.emails(&web.uid, 100))
}

/// The user's devices, each with whether it is connected now (its notification socket is open) and its product
/// name (a tablet's model, from the board the link read or its serial).
async fn devices(State(app): State<S>, web: Web) -> Response {
    let connected = app.hub.connected(&web.uid);
    db_list(app.db.devices(&web.uid).map(|list| {
        list.into_iter()
            .map(|mut d| {
                let id = d["id"].as_str().unwrap_or("").to_string();
                d["connected"] = json!(connected.contains(&id));
                let board = app.links.info(&id).map(|i| i.board).unwrap_or_default();
                let product = crate::product::name(d["model"].as_str().unwrap_or(""), &id, &board);
                d["product"] = json!(product);
                d
            })
            .collect()
    }))
}

#[derive(Deserialize)]
struct DeviceName {
    #[serde(default)]
    name: String,
}

/// Names a device for the owner's lists. The device itself is not told.
async fn rename_device(State(app): State<S>, web: Web, Path(id): Path<String>, body: Bytes) -> Response {
    let req: DeviceName = match parse_json(&body) {
        Ok(r) => r,
        Err(r) => return r,
    };
    let name: String = req.name.trim().chars().take(60).collect();
    match app.db.rename_device(&web.uid, &id, &name) {
        Ok(true) => {
            app.events.publish(&web.uid, crate::events::SYNC, json!({ "device": id }));
            status(StatusCode::OK)
        }
        Ok(false) => status(StatusCode::NOT_FOUND),
        Err(e) => err500(e),
    }
}

/// Sync now: the device is told to sync, as after a change made elsewhere. Only a device of the caller's, and only
/// while its notification socket is open (an awake tablet keeps it); an asleep one syncs as it wakes.
async fn sync_device(State(app): State<S>, web: Web, Path(id): Path<String>) -> Response {
    match app.db.devices(&web.uid) {
        Ok(list) if list.iter().any(|d| d["id"] == id.as_str()) => {}
        Ok(_) => return status(StatusCode::NOT_FOUND),
        Err(e) => return err500(e),
    }
    if app.hub.sync_now(&web.uid, &id) {
        Json(json!({"sent": true})).into_response()
    } else {
        (StatusCode::CONFLICT, Json(json!({"error": "The tablet is not connected now. It syncs as it wakes."}))).into_response()
    }
}

/// The longest device id an Unpair takes; a tablet's is a 36 character uuid.
const MAX_DEVICE_ID: usize = 128;

/// Unpairs a device from the web: its device token and every user token made from it stop working, so the tablet's
/// next request is refused and can not bring the device back; only pairing again does. A tablet this admin linked is
/// told through the link, so it shows itself as not paired; any other shows it at its next sync. Its link and its
/// backups stay.
///
/// Only a device of the account is unpaired: one it has a record of, one it unpaired before, or the tablet linked to
/// it. Any other id is not found, whether or not another account has it, and nothing is written, so the profile's
/// list of unpaired devices grows only with the account's own. That list keeps each device's latest unpair for good:
/// a device token never expires, so dropping an old entry would make that device's old token work again.
async fn remove_device(State(app): State<S>, web: Web, Path(id): Path<String>) -> Response {
    if id.is_empty() || id.len() > MAX_DEVICE_ID {
        return status(StatusCode::BAD_REQUEST);
    }
    let linked = app.links.info(&id).filter(|i| i.linked);
    let removed = match unpair_here(&app, &web.uid, &id) {
        Ok(Some(removed)) => removed,
        Ok(None) => return status(StatusCode::NOT_FOUND),
        Err(e) => return err500(e),
    };
    // only the admin's own linked tablet is told, the link's one way to it
    if !(web.admin && removed && linked.is_some()) {
        return Json(json!({ "tablet": "next-sync" })).into_response();
    }
    match app.links.run(&id, crate::link::Action::Unpair, &crate::link::Input::default()).await {
        Ok(_) => {
            tracing::info!(target: "audit", "tablet link: unpair of device {id} by {}: done: the tablet shows itself as not paired", web.uid);
            Json(json!({ "tablet": "told" })).into_response()
        }
        Err(e) => {
            tracing::info!(target: "audit", "tablet link: unpair of device {id} by {}: {e}", web.uid);
            Json(json!({ "tablet": "not-told", "reason": e.to_string() })).into_response()
        }
    }
}

/// Unpairs device `id` of account `uid` on this server, without telling the device: its tokens are revoked, what it
/// has open is closed, its record and the tablet's Home cloud token go. `None` when it is not a device of the account
/// (see [`remove_device`]), else whether its record was there. Forget this tablet runs it for a tablet that does not
/// answer.
pub(crate) fn unpair_here(app: &S, uid: &str, id: &str) -> Result<Option<bool>, String> {
    let recorded = app.db.has_device(uid, id).map_err(|e| e.to_string())?;
    let linked_here = app.links.info(id).is_some_and(|i| i.cloud_uid == uid);
    let revoked = app
        .st
        .modify_user(uid, |user| {
            if !(recorded || linked_here || user.revoked_devices.contains_key(id)) {
                return Ok(false);
            }
            user.revoke_device(id);
            Ok(true)
        })
        .map_err(|e| e.to_string())?;
    if !revoked {
        return Ok(None);
    }
    // what the device has open now ends with it: its notifications websocket and its MQTT sessions
    let closed = app.hub.close_device(uid, id) + app.mqtt.close_device(uid, id);
    if closed > 0 {
        tracing::info!("device {id}: {closed} open connections closed at its unpair");
    }
    let removed = app.db.remove_device(uid, id).map_err(|e| e.to_string())?;
    // the tablet's Home cloud token goes only with a device of this account
    let linked = app.links.info(id).filter(|i| i.linked);
    if removed || linked.as_ref().is_some_and(|i| i.cloud_uid == uid) {
        app.links.drop_cloud_token(id);
    }
    app.events.publish(uid, "device.unpaired", json!({ "device": id }));
    tracing::info!(target: "audit", "device {id} of {uid} unpaired from the web: its tokens no longer work");
    Ok(Some(removed))
}

async fn archive_list(State(app): State<S>, web: Web) -> Response {
    db_list(app.db.archive_list(&web.uid))
}

async fn archive_document(State(app): State<S>, web: Web, Path(id): Path<String>) -> Response {
    if let Err(r) = needs_sync15(&web) {
        return r;
    }
    let (st, uid, doc) = (app.st.clone(), web.uid.clone(), id.clone());
    match tokio::task::spawn_blocking(move || st.archive_document(&uid, &doc)).await {
        Ok(Ok((name, typ, size))) => {
            if let Err(e) = app.db.archive_add(&web.uid, &id, &name, &typ, size) {
                return err500(e);
            }
            app.hub.notify_sync(&web.uid, &web.browser_id);
            app.events.publish(&web.uid, "doc.archived", json!({"id": id, "name": name}));
            status(StatusCode::OK)
        }
        Ok(Err(e)) => bad_req(e),
        Err(e) => err500(e),
    }
}

async fn archive_restore(State(app): State<S>, web: Web, Path(id): Path<String>) -> Response {
    if let Err(r) = needs_sync15(&web) {
        return r;
    }
    let (st, uid, doc) = (app.st.clone(), web.uid.clone(), id.clone());
    match tokio::task::spawn_blocking(move || st.restore_document(&uid, &doc)).await {
        Ok(Ok(doc)) => {
            let _ = app.db.archive_remove(&web.uid, &id);
            app.hub.notify_sync(&web.uid, &web.browser_id);
            app.events.publish(&web.uid, "doc.restored", json!({"id": doc.id, "name": doc.name}));
            Json(doc).into_response()
        }
        Ok(Err(e)) => bad_req(e),
        Err(e) => err500(e),
    }
}

/// Moves an archived document into the trash in one commit; the tablets see it in their trash at their next sync.
async fn archive_trash(State(app): State<S>, web: Web, Path(id): Path<String>) -> Response {
    if let Err(r) = needs_sync15(&web) {
        return r;
    }
    let (st, uid, doc) = (app.st.clone(), web.uid.clone(), id.clone());
    match tokio::task::spawn_blocking(move || st.trash_archived(&uid, &doc)).await {
        Ok(Ok(doc)) => {
            let _ = app.db.archive_remove(&web.uid, &id);
            app.hub.notify_sync(&web.uid, &web.browser_id);
            app.events.publish(&web.uid, "doc.archive_trashed", json!({"id": doc.id, "name": doc.name}));
            Json(doc).into_response()
        }
        Ok(Err(e)) => bad_req(e),
        Err(e) => err500(e),
    }
}

async fn archive_delete(State(app): State<S>, web: Web, Path(id): Path<String>) -> Response {
    match app.st.delete_archived(&web.uid, &id) {
        Ok(()) => {
            let _ = app.db.archive_remove(&web.uid, &id);
            app.events.publish(&web.uid, "doc.archive_deleted", json!({ "id": id }));
            status(StatusCode::OK)
        }
        Err(e) => bad_req(e),
    }
}

/// Who may hand a copy to another account and see the other accounts' names: an administrator, and every account
/// when `RM_SHARING` is `all`.
fn may_share(web: &Web) -> bool {
    web.admin || std::env::var("RM_SHARING").is_ok_and(|v| v.trim().eq_ignore_ascii_case("all"))
}

#[derive(Deserialize)]
struct ShareRequest {
    #[serde(default)]
    userid: String,
}

/// Sharing hands the other user their own copy; later changes on either side stay on that side.
async fn share_document(State(app): State<S>, web: Web, Path(id): Path<String>, body: Bytes) -> Response {
    if let Err(r) = needs_sync15(&web) {
        return r;
    }
    if !may_share(&web) {
        return (StatusCode::FORBIDDEN, "sharing is for administrators on this server").into_response();
    }
    let req: ShareRequest = match parse_json(&body) {
        Ok(r) => r,
        Err(r) => return r,
    };
    let target = match app.st.get_user(&req.userid) {
        Ok(u) if u.id != web.uid && u.sync15 => u,
        Ok(u) if u.id == web.uid => return bad_req("that is your own account"),
        Ok(_) => return bad_req("that account uses the old sync protocol and can not receive documents"),
        Err(_) => return bad_req("no such user"),
    };
    let (st, owner, doc, to) = (app.st.clone(), web.uid.clone(), id.clone(), target.id.clone());
    match tokio::task::spawn_blocking(move || st.share_document(&owner, &doc, &to)).await {
        Ok(Ok(copy)) => {
            if let Err(e) = app.db.add_share(&web.uid, &id, &copy.name, &target.id, &copy.id) {
                tracing::error!("cannot record share: {e}");
            }
            // the receiver's devices pick the copy up at once
            app.hub.notify_sync(&target.id, "share");
            app.events.publish(&target.id, "doc.received", json!({"id": copy.id, "name": copy.name, "from": web.uid}));
            app.events.publish(&web.uid, "doc.shared", json!({"id": id, "name": copy.name, "to": target.id}));
            status(StatusCode::OK)
        }
        Ok(Err(e)) => bad_req(e),
        Err(e) => err500(e),
    }
}

/// A root one of the account's devices sent that would take away nearly every document, waiting for the owner:
/// `{"held": null}`, or `{"held": {"before": N, "after": M, "since": "<RFC 3339>"}}` (documents outside the trash).
async fn root_held(State(app): State<S>, web: Web) -> Response {
    match app.st.held_root(&web.uid) {
        Ok(Some((_, before, after, since))) => Json(json!({"held": {"before": before, "after": after, "since": since}})).into_response(),
        Ok(None) => Json(json!({"held": null})).into_response(),
        Err(e) => err500(e),
    }
}

/// The owner takes the held root: it becomes the current root and every device syncs it.
async fn root_held_allow(State(app): State<S>, web: Web) -> Response {
    let Ok(Some((hash, before, after, _))) = app.st.held_root(&web.uid) else { return bad_req("no root waits") };
    let _w = app.hub.writing(&web.uid);
    match app.st.set_root(&web.uid, &hash) {
        Ok(generation) => {
            tracing::info!("{} took the held root: {after} of {before} documents", web.uid);
            app.hub.notify_sync(&web.uid, "root");
            Json(json!({"generation": generation})).into_response()
        }
        Err(e) => err500(e),
    }
}

/// The owner keeps the library as it is: the held root is forgotten.
async fn root_held_keep(State(app): State<S>, web: Web) -> Response {
    match app.st.discard_held_root(&web.uid) {
        Ok(()) => {
            tracing::info!("{} kept the library; the held root is forgotten", web.uid);
            status(StatusCode::OK)
        }
        Err(e) => err500(e),
    }
}

async fn shares(State(app): State<S>, web: Web) -> Response {
    db_list(app.db.shares(&web.uid, 100))
}

/// The accounts a document can be shared with (ids only); none for an account that may not share.
async fn share_targets(State(app): State<S>, web: Web) -> Response {
    if !may_share(&web) {
        return Json(Vec::<String>::new()).into_response();
    }
    match app.st.get_users() {
        Ok(users) => Json(users.into_iter().filter(|u| u.id != web.uid && u.sync15).map(|u| u.id).collect::<Vec<_>>()).into_response(),
        Err(e) => err500(e),
    }
}

async fn logs(_a: Admin) -> Response {
    Json(crate::logging::recent()).into_response()
}

// ---------------------------------------------------------------- page templates

/// A whole template folder of a tablet fits easily.
const TEMPLATES_BODY: usize = 64 << 20;
/// One template file: the tablet's largest are well under this.
const TEMPLATE_MAX: usize = 4 << 20;

/// The templates the server draws pages over, and where they are kept.
async fn templates_list(_w: Web) -> Response {
    let list: Vec<_> = crate::pages::templates().list().into_iter().map(|(name, size)| json!({"name": name, "size": size})).collect();
    Json(json!({"folder": crate::pages::templates_dir().display().to_string(), "templates": list})).into_response()
}

/// Adds `.template` files (the field `file`, any number). Each is checked; one that is not a template is refused
/// and the others are still saved. A file with the same name is replaced.
async fn templates_upload(_a: Admin, mut form: axum::extract::Multipart) -> Response {
    let dir = crate::pages::templates_dir();
    if let Err(e) = std::fs::create_dir_all(&dir) {
        return err500(e);
    }
    let (mut saved, mut refused) = (Vec::new(), Vec::new());
    loop {
        let field = match form.next_field().await {
            Ok(Some(f)) => f,
            Ok(None) => break,
            Err(e) => return bad_req(format!("cannot read the upload: {e}")),
        };
        if field.name() != Some("file") {
            continue;
        }
        let file = crate::util::base_name(field.file_name().unwrap_or(""));
        let data = match field.bytes().await {
            Ok(d) => d,
            Err(e) => return bad_req(format!("cannot read {file}: {e}")),
        };
        let Some(name) = file.strip_suffix(".template").filter(|n| rmapi::templates::valid_name(n)) else {
            refused.push(json!({"file": file, "reason": "not a .template file"}));
            continue;
        };
        if data.len() > TEMPLATE_MAX {
            refused.push(json!({"file": file, "reason": "larger than 4 MB"}));
            continue;
        }
        if let Err(e) = rmapi::templates::validate(&data) {
            refused.push(json!({"file": file, "reason": e.to_string()}));
            continue;
        }
        if let Err(e) = crate::storage::write_atomic(&dir.join(&file), &data) {
            return err500(e);
        }
        saved.push(name.to_string());
    }
    tracing::info!("page templates added: {}", saved.len());
    Json(json!({"saved": saved, "refused": refused})).into_response()
}

async fn templates_delete(_a: Admin, Path(name): Path<String>) -> Response {
    if !rmapi::templates::valid_name(&name) {
        return bad_req("not a template name");
    }
    match std::fs::remove_file(crate::pages::templates_dir().join(format!("{name}.template"))) {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => status(StatusCode::NOT_FOUND),
        Err(e) => err500(e),
    }
}

// ---------------------------------------------------------------- the owner's fonts

/// The faces typed text uses fit in a few files of a few MB each; one file is read up to 20 MB.
const FONTS_BODY: usize = 128 << 20;

/// The font files in the fonts folder, with the face each one sets.
async fn fonts_list(_w: Web) -> Response {
    let dir = crate::pages::fonts_dir();
    let files: Vec<_> = crate::pages::font_files_in(dir)
        .into_iter()
        .map(|(file, face)| json!({"file": file, "face": face.map(crate::pages::face_name)}))
        .collect();
    Json(json!({"folder": dir.display().to_string(), "files": files})).into_response()
}

/// Adds font files (the field `file`, any number). Each is checked; one that is not a face typed text uses is
/// refused and the others are still saved. A file with the same name is replaced. Typed text is set in them from the
/// next PDF on.
async fn fonts_upload(_a: Admin, mut form: axum::extract::Multipart) -> Response {
    let dir = crate::pages::fonts_dir();
    let (mut saved, mut refused) = (Vec::new(), Vec::new());
    loop {
        let field = match form.next_field().await {
            Ok(Some(f)) => f,
            Ok(None) => break,
            Err(e) => return bad_req(format!("cannot read the upload: {e}")),
        };
        if field.name() != Some("file") {
            continue;
        }
        let file = crate::util::base_name(field.file_name().unwrap_or("")).to_string();
        let data = match field.bytes().await {
            Ok(d) => d,
            Err(e) => return bad_req(format!("cannot read {file}: {e}")),
        };
        match crate::pages::add_font_in(dir, &file, &data) {
            Ok(faces) => saved.push(json!({"file": file, "faces": faces.into_iter().map(crate::pages::face_name).collect::<Vec<_>>()})),
            Err(reason) => refused.push(json!({"file": file, "reason": reason})),
        }
    }
    crate::pages::reload_fonts();
    tracing::info!("fonts added: {}, refused: {}", saved.len(), refused.len());
    Json(json!({"saved": saved, "refused": refused})).into_response()
}

async fn fonts_delete(_a: Admin, Path(file): Path<String>) -> Response {
    if !crate::pages::font_file_name(&file) {
        return bad_req("not a font file name");
    }
    match std::fs::remove_file(crate::pages::fonts_dir().join(&file)) {
        Ok(()) => {
            crate::pages::reload_fonts();
            tracing::info!("font removed: {file}");
            StatusCode::NO_CONTENT.into_response()
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => status(StatusCode::NOT_FOUND),
        Err(e) => err500(e),
    }
}

#[derive(Deserialize)]
struct SearchQuery {
    q: String,
}

/// Documents whose typed text, or handwriting when that is read, holds the words searched for.
async fn search_text(State(app): State<S>, web: Web, axum::extract::Query(q): axum::extract::Query<SearchQuery>) -> Response {
    match crate::search::search(&app.db, &web.uid, &q.q) {
        Ok(found) => Json(json!({"handwriting": crate::search::handwriting_enabled(&app.cfg), "documents": found})).into_response(),
        Err(e) => bad_req(e),
    }
}

#[cfg(test)]
mod sharing_tests {
    use super::*;

    /// An account that is not an administrator neither sends a copy to another account nor learns its name, unless
    /// the administrator lets every account share.
    #[tokio::test]
    async fn sharing_is_for_administrators() {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = crate::config::Config::for_tests();
        cfg.data_dir = dir.path().to_path_buf();
        let app = super::super::App::new(std::sync::Arc::new(cfg)).unwrap();
        for id in ["alice", "bob"] {
            let mut u = crate::user::User::new(id, "CHANGE_ME").unwrap();
            u.sync15 = true;
            app.st.update_user(&u).unwrap();
        }
        let web = |uid: &str, admin| Web { uid: uid.into(), browser_id: "b".into(), admin, sync15: true };
        let targets = |r: Response| async { serde_json::from_slice::<Vec<String>>(&axum::body::to_bytes(r.into_body(), 1 << 20).await.unwrap()).unwrap() };
        assert!(targets(share_targets(State(app.clone()), web("alice", false)).await).await.is_empty());
        let r = share_document(State(app.clone()), web("alice", false), Path("doc".into()), Bytes::from(r#"{"userid":"bob"}"#)).await;
        assert_eq!(r.status(), StatusCode::FORBIDDEN);
        assert_eq!(targets(share_targets(State(app.clone()), web("alice", true)).await).await, ["bob"]);
        // an administrator gets past the switch to the document itself
        let r = share_document(State(app.clone()), web("alice", true), Path("doc".into()), Bytes::from(r#"{"userid":"bob"}"#)).await;
        assert_eq!(r.status(), StatusCode::BAD_REQUEST);
    }
}

#[cfg(test)]
mod root_tests {
    use super::*;

    /// The web page learns that a root waits, and the owner takes it or keeps the library.
    #[tokio::test]
    async fn the_owner_answers_a_held_root_from_the_web_page() {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = crate::config::Config::for_tests();
        cfg.data_dir = dir.path().to_path_buf();
        let app = super::super::App::new(std::sync::Arc::new(cfg)).unwrap();
        for i in 0..5 {
            let tmp = app.st.temp_path("u").unwrap();
            std::fs::write(&tmp, format!("%PDF {i}")).unwrap();
            app.st.create_blob_document("u", &format!("{i}.pdf"), "", &tmp).unwrap();
        }
        let (full, _) = app.st.read_root("u").unwrap();
        let (bytes, empty) = rmapi::sync::Index::serialize(rmapi::sync::Schema::V3, &mut []).unwrap();
        app.st.store_blob("u", &empty, &bytes).unwrap();
        let web = || Web { uid: "u".into(), browser_id: "b".into(), admin: false, sync15: true };
        let body = |r: Response| async { serde_json::from_slice::<serde_json::Value>(&axum::body::to_bytes(r.into_body(), 1 << 20).await.unwrap()).unwrap() };
        assert_eq!(body(root_held(State(app.clone()), web()).await).await, json!({"held": null}));
        assert!(app.st.check_device_root("u", &empty).is_err());
        let held = body(root_held(State(app.clone()), web()).await).await;
        assert_eq!((held["held"]["before"].as_u64(), held["held"]["after"].as_u64()), (Some(5), Some(0)));
        // keeping the library forgets it; taking it makes it the root
        assert_eq!(root_held_keep(State(app.clone()), web()).await.status(), StatusCode::OK);
        assert_eq!(app.st.read_root("u").unwrap().0, full);
        assert_eq!(body(root_held(State(app.clone()), web()).await).await, json!({"held": null}));
        assert_eq!(root_held_allow(State(app.clone()), web()).await.status(), StatusCode::BAD_REQUEST);
        assert!(app.st.check_device_root("u", &empty).is_err());
        assert_eq!(root_held_allow(State(app.clone()), web()).await.status(), StatusCode::OK);
        assert_eq!(app.st.read_root("u").unwrap().0, empty);
    }
}

#[cfg(test)]
mod device_tests {
    use super::*;

    /// Removing a device keeps the tablet link's Home cloud token unless the device is the caller's.
    #[tokio::test]
    async fn a_device_of_another_account_keeps_its_token() {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = crate::config::Config::for_tests();
        cfg.data_dir = dir.path().to_path_buf();
        let app = super::super::App::new(std::sync::Arc::new(cfg)).unwrap();
        for id in ["alice", "bob"] {
            app.st.update_user(&crate::user::User::new(id, "CHANGE_ME").unwrap()).unwrap();
        }
        app.db.device_paired("alice", "tablet1", "reMarkable").unwrap();
        let link = crate::link::LinkInfo { cloud_token: "CHANGE_ME".into(), cloud_uid: "alice".into(), ..Default::default() };
        std::fs::create_dir_all(dir.path().join("tablets/tablet1")).unwrap();
        app.links.save("tablet1", &link).unwrap();
        let web = |uid: &str| Web { uid: uid.into(), browser_id: "b".into(), admin: false, sync15: true };
        // another account's device is not found there, the same as an id nobody has, and nothing is written
        let bob_before = std::fs::read(dir.path().join("users/bob/.userprofile")).unwrap();
        for id in ["tablet1", "nobody-has-this"] {
            assert_eq!(remove_device(State(app.clone()), web("bob"), Path(id.into())).await.status(), StatusCode::NOT_FOUND, "{id}");
        }
        assert_eq!(std::fs::read(dir.path().join("users/bob/.userprofile")).unwrap(), bob_before, "bob's profile is unchanged");
        assert!(app.st.get_user("bob").unwrap().revoked_devices.is_empty());
        assert_eq!(app.links.info("tablet1").unwrap().cloud_token, "CHANGE_ME", "another account's removal leaves the token");
        // an id too long is refused before anything is looked up
        assert_eq!(remove_device(State(app.clone()), web("alice"), Path("x".repeat(129))).await.status(), StatusCode::BAD_REQUEST);
        assert_eq!(remove_device(State(app.clone()), web("alice"), Path("tablet1".into())).await.status(), StatusCode::OK);
        assert!(app.links.info("tablet1").unwrap().cloud_token.is_empty(), "the owner's removal drops it");
        // unpaired once, it can be unpaired again (its record is gone, its entry stays), and the entry is the latest
        let first = app.st.get_user("alice").unwrap().revoked_devices["tablet1"];
        assert_eq!(remove_device(State(app.clone()), web("alice"), Path("tablet1".into())).await.status(), StatusCode::OK);
        let alice = app.st.get_user("alice").unwrap();
        assert_eq!(alice.revoked_devices.len(), 1, "one entry per device");
        assert!(alice.revoked_devices["tablet1"] >= first);
    }

    /// Unpairs and password changes at the same time: every one of them is kept in the profile.
    #[test]
    fn profile_changes_at_once_all_stay() {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = crate::config::Config::for_tests();
        cfg.data_dir = dir.path().to_path_buf();
        let st = std::sync::Arc::new(crate::storage::Storage::new(std::sync::Arc::new(cfg)).unwrap());
        st.update_user(&crate::user::User::new("alice", "CHANGE_ME").unwrap()).unwrap();
        let threads: Vec<_> = (0..16)
            .map(|i| {
                let st = st.clone();
                std::thread::spawn(move || {
                    st.modify_user("alice", |u| {
                        // a slow change, so the others run into it
                        std::thread::sleep(std::time::Duration::from_millis(5));
                        if i == 0 {
                            u.end_sessions();
                        }
                        u.revoke_device(&format!("tablet{i}"));
                        Ok(())
                    })
                    .unwrap()
                })
            })
            .collect();
        threads.into_iter().for_each(|t| t.join().unwrap());
        let alice = st.get_user("alice").unwrap();
        assert_eq!(alice.revoked_devices.len(), 16, "no unpair is lost: {:?}", alice.revoked_devices.keys());
        assert!(alice.sessions_valid_after.is_some(), "nor the end of the sessions");
        // a change that fails writes nothing
        assert!(st.modify_user("alice", |u| { u.revoke_device("never"); anyhow::bail!("no") as anyhow::Result<()> }).is_err());
        assert!(!st.get_user("alice").unwrap().revoked_devices.contains_key("never"));
    }

    /// Unpaired from the web, a tablet's user token is refused at once, and its sync brings no device back: only
    /// pairing makes a device. A linked tablet that can not be reached is unpaired all the same, its link kept.
    #[tokio::test]
    async fn an_unpaired_tablet_s_old_token_brings_nothing_back() {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = crate::config::Config::for_tests();
        cfg.data_dir = dir.path().to_path_buf();
        let app = super::super::App::new(std::sync::Arc::new(cfg)).unwrap();
        app.st.update_user(&crate::user::User::new("alice", "CHANGE_ME").unwrap()).unwrap();
        app.db.device_paired("alice", "tablet1", "reMarkable").unwrap();
        let token = |iat: i64| {
            let claims = crate::auth::UserClaims {
                profile: crate::auth::Auth0Profile { user_id: "auth0|alice".into(), ..Default::default() },
                device_id: "tablet1".into(),
                device_desc: "reMarkable".into(),
                version: crate::auth::TOKEN_VERSION,
                scopes: "sync:tortoise".into(),
                iat,
                ..Default::default()
            };
            crate::auth::sign(&claims, &app.cfg.jwt_secret_key).unwrap()
        };
        let old = token(chrono::Utc::now().timestamp() - 60);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let router = super::super::router(app.clone()).into_make_service_with_connect_info::<std::net::SocketAddr>();
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        let http = reqwest::Client::new();
        let sync = |t: String| http.get(format!("{base}/sync/v3/root")).bearer_auth(t).send();
        assert_ne!(sync(old.clone()).await.unwrap().status(), StatusCode::UNAUTHORIZED, "paired: it syncs");
        let mqtt = |t: &str| super::super::validate_mqtt_token(t, &app.cfg.jwt_secret_key, &app.st);
        assert_eq!(mqtt(&old), Some(("alice".into(), "tablet1".into())), "paired: MQTT lets it in");
        // its notifications websocket, open while it is unpaired
        let (_, mut socket) = app.hub.connect("alice", "tablet1");
        let (_, mut other) = app.hub.connect("alice", "phone");
        // the admin's own linked tablet, which does not answer: unpaired here, the page told the tablet was not
        std::fs::create_dir_all(dir.path().join("tablets/tablet1/backups")).unwrap();
        app.links.save("tablet1", &crate::link::LinkInfo { linked: true, address: "192.0.2.1:1".into(), ..Default::default() }).unwrap();
        let admin = Web { uid: "alice".into(), browser_id: "b".into(), admin: true, sync15: true };
        let answer = remove_device(State(app.clone()), admin, Path("tablet1".into())).await;
        assert_eq!(answer.status(), StatusCode::OK);
        let said: serde_json::Value = serde_json::from_slice(&axum::body::to_bytes(answer.into_body(), 1 << 16).await.unwrap()).unwrap();
        assert_eq!(said["tablet"], "not-told", "{said}");
        assert!(app.links.info("tablet1").is_some_and(|i| i.linked) && dir.path().join("tablets/tablet1/backups").is_dir(), "the link and the backups stay");
        // the old token is refused, again and again, by the http api and by MQTT, and the device does not come back
        for _ in 0..2 {
            assert_eq!(sync(old.clone()).await.unwrap().status(), StatusCode::UNAUTHORIZED);
            assert_eq!(mqtt(&old), None);
        }
        // what it had open closed with the unpair; the account's other devices stay
        assert!(tokio::time::timeout(std::time::Duration::from_secs(1), socket.recv()).await.expect("closed at once").is_none(), "its websocket ends");
        assert!(tokio::time::timeout(std::time::Duration::from_millis(200), other.recv()).await.is_err(), "another device's stays open");
        assert!(app.db.devices("alice").unwrap().is_empty(), "no device appears");
        // a token made after the unpair works, and still adds no device: only pairing does
        let user = app.st.get_user("alice").unwrap();
        assert_ne!(sync(token(user.device_token_iat("tablet1"))).await.unwrap().status(), StatusCode::UNAUTHORIZED);
        assert!(mqtt(&token(user.device_token_iat("tablet1"))).is_some(), "and MQTT takes it too");
        assert!(app.db.devices("alice").unwrap().is_empty(), "a sync makes no device");
        // not linked, or not the admin's: the page says the tablet shows it at its next sync
        app.db.device_paired("alice", "tablet2", "reMarkable").unwrap();
        let web = Web { uid: "alice".into(), browser_id: "b".into(), admin: false, sync15: true };
        let answer = remove_device(State(app.clone()), web, Path("tablet2".into())).await;
        let said: serde_json::Value = serde_json::from_slice(&axum::body::to_bytes(answer.into_body(), 1 << 16).await.unwrap()).unwrap();
        assert_eq!(said["tablet"], "next-sync");
        // a user token with no device could never be unpaired: neither MQTT nor the http api takes it
        let deviceless = {
            let mut c: crate::auth::UserClaims = crate::auth::parse(&token(app.st.get_user("alice").unwrap().device_token_iat("tablet1")), &app.cfg.jwt_secret_key).unwrap();
            c.device_id.clear();
            crate::auth::sign(&c, &app.cfg.jwt_secret_key).unwrap()
        };
        assert_eq!(mqtt(&deviceless), None);
        assert_eq!(sync(deviceless).await.unwrap().status(), StatusCode::UNAUTHORIZED);
        // the web ui's session token, as the browser's MQTT client sends it: it parses as a device token's claims too,
        // with no profile, and must still get in as the web ui; one from before a password change does not
        let alice = app.st.get_user("alice").unwrap();
        let web_token = |iat: i64| {
            let c = crate::auth::WebUserClaims {
                user_id: "alice".into(),
                aud: crate::auth::Audience::Many(vec![crate::auth::WEB_USAGE.into()]),
                exp: chrono::Utc::now().timestamp() + 3600,
                iat,
                ..Default::default()
            };
            crate::auth::sign(&c, &app.cfg.jwt_secret_key).unwrap()
        };
        let session = web_token(alice.session_iat());
        assert_eq!(mqtt(&session), Some(("alice".into(), String::new())), "the web ui's session gets in");
        let mut cut = alice.clone();
        cut.sessions_valid_after = Some((chrono::Utc::now() + chrono::Duration::seconds(5)).fixed_offset());
        app.st.update_user(&cut).unwrap();
        assert_eq!(mqtt(&session), None, "a session from before a password change does not");
        app.st.update_user(&alice).unwrap();
        // an account that is gone lets no token of it into MQTT, as into the http api
        let fresh = token(app.st.get_user("alice").unwrap().device_token_iat("tablet1"));
        assert!(mqtt(&fresh).is_some());
        app.st.remove_user("alice").unwrap();
        assert_eq!(mqtt(&fresh), None);
        assert_eq!(mqtt(&session), None, "nor its web ui session");
        assert_eq!(sync(fresh).await.unwrap().status(), StatusCode::UNAUTHORIZED);
    }

    /// Sync now reaches the caller's own connected device, and that device alone.
    #[tokio::test]
    async fn sync_now_tells_that_device_alone() {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = crate::config::Config::for_tests();
        cfg.data_dir = dir.path().to_path_buf();
        let app = super::super::App::new(std::sync::Arc::new(cfg)).unwrap();
        app.db.device_paired("alice", "tablet1", "reMarkable").unwrap();
        app.db.device_paired("alice", "tablet2", "reMarkable").unwrap();
        let web = |uid: &str| Web { uid: uid.into(), browser_id: "b".into(), admin: false, sync15: true };
        let sync = |uid: &'static str, id: &'static str| sync_device(State(app.clone()), web(uid), Path(id.into()));
        assert_eq!(sync("alice", "tablet1").await.status(), StatusCode::CONFLICT, "asleep: nothing to tell");
        let (_, mut one) = app.hub.connect("alice", "tablet1");
        let (_, mut two) = app.hub.connect("alice", "tablet2");
        assert_eq!(sync("bob", "tablet1").await.status(), StatusCode::NOT_FOUND, "another account's device");
        assert_eq!(sync("alice", "tablet1").await.status(), StatusCode::OK);
        assert!(one.try_recv().unwrap().contains("SyncComplete"), "the device is told to sync");
        assert!(two.try_recv().is_err(), "the other device is not");
    }
}

#[cfg(test)]
mod stream_tests {
    use super::*;
    use futures::StreamExt;

    /// A page's events, and a reload once the page fell behind and events were dropped for it.
    #[tokio::test]
    async fn a_page_that_fell_behind_is_told_to_reload() {
        let (tx, rx) = tokio::sync::broadcast::channel(2);
        let ev = |uid: &str, id: i64| Arc::new(Event { id, at: String::new(), uid: uid.into(), kind: "doc.changed".into(), data: json!({}) });
        let mut s = Box::pin(for_account(rx, "alice".into()));
        tx.send(ev("bob", 1)).unwrap();
        tx.send(ev("alice", 2)).unwrap();
        let first: serde_json::Value = serde_json::from_str(&s.next().await.unwrap()).unwrap();
        assert_eq!((first["id"].as_i64(), first["kind"].as_str()), (Some(2), Some("doc.changed")), "another account's event is not sent");
        for id in 3..8 {
            tx.send(ev("alice", id)).unwrap();
        }
        let reload: serde_json::Value = serde_json::from_str(&s.next().await.unwrap()).unwrap();
        assert_eq!(reload, json!({"kind": "reload", "missed": 3}));
        let next: serde_json::Value = serde_json::from_str(&s.next().await.unwrap()).unwrap();
        assert_eq!(next["id"], 6, "then the events kept");
    }
}
