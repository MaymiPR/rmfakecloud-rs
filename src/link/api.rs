//! The web ui's routes of the tablet link, for admins only. Each action leaves one audit line in the log: who, which
//! device, which action and how it ended; never an address, a key or a password.

use super::{fingerprint, link_plan, private, unpaired, Action, Input, Keep, LinkError, LinkInfo, Secret, CURRENT_DISPATCHER};
use crate::api::{Admin, S};
use axum::body::Bytes;
use axum::extract::{ConnectInfo, Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::LazyLock;
use crate::sync::Mutex;
use std::time::{Duration, Instant};

pub fn routes() -> Router<S> {
    Router::new()
        .route("/ui/api/tablets", get(list).post(create))
        .route("/ui/api/tablets/{device}", delete(unlink))
        .route("/ui/api/tablets/{device}/forget", post(forget))
        .route("/ui/api/tablets/{device}/probe", post(probe))
        .route("/ui/api/tablets/{device}/link", post(link))
        .route("/ui/api/tablets/{device}/relink", post(relink))
        .route("/ui/api/tablets/{device}/tailscale", get(tailscale_state).post(tailscale))
        .route("/ui/api/tablets/{device}/check", post(check))
        .route("/ui/api/tablets/{device}/other-keys/drop", post(other_keys_drop))
        .route("/ui/api/tablets/{device}/actions/{action}", get(plan).post(act))
        .route("/ui/api/tablets/{device}/sleep-screen", put(sleep_screen).layer(axum::extract::DefaultBodyLimit::max(super::SLEEP_SCREEN_LARGEST + 4096)))
        .route("/ui/api/tablets/{device}/config", get(conf_read).put(conf_set))
        .route("/ui/api/tablets/{device}/config/restore", post(conf_restore))
        .route("/ui/api/tablets/{device}/files", get(files_list).put(files_put).delete(files_delete))
        .route("/ui/api/tablets/{device}/files/download", get(files_get))
        .route("/ui/api/tablets/{device}/files/folder", post(files_mkdir))
        .route("/ui/api/tablets/{device}/files/rename", post(files_rename))
        .route("/ui/api/tablets/{device}/tailnet/{what}", post(tailnet))
        .route("/ui/api/tablets/{device}/keep-awake", get(keep_awake).put(keep_awake_set))
        .route("/ui/api/tablets/{device}/os", get(os_state))
        .route("/ui/api/tablets/{device}/os/check/{slot}", post(os_check))
        .route("/ui/api/tablets/{device}/os/done", post(os_done))
        .route("/ui/api/tablets/{device}/os/switch/{slot}", post(os_switch))
        .route("/ui/api/tablets/{device}/os/images", get(os_images))
        .route("/ui/api/tablets/{device}/os/install", post(os_get_install))
        .route("/ui/api/tablets/{device}/os/reboot/{slot}", post(os_reboot))
        .route("/ui/api/tablets/{device}/os/install/cancel", post(os_install_cancel))
        .route("/ui/api/tablets/{device}/os/image", put(os_install))
        .route("/ui/api/tablets/{device}/backups", get(backups).post(backup_make))
        .route("/ui/api/tablets/{device}/backups/upload", post(backup_upload))
        .route("/ui/api/tablets/{device}/backups/cancel", post(backup_cancel))
        .route("/ui/api/tablets/{device}/backups/{name}", get(backup_download).delete(backup_delete))
        .route("/ui/api/tablets/{device}/backups/{name}/restore", post(backup_restore))
        .route("/ui/api/tablets/{device}/replaced", get(replaced_list))
        .route("/ui/api/tablets/{device}/replaced/finish", post(swap_finish))
        .route("/ui/api/tablets/{device}/replaced/{name}/restore", post(replaced_restore))
        .merge(super::timeline::routes())
        .merge(super::health::routes())
        .merge(super::readiness::routes())
}

fn audit(admin: &Admin, action: &str, device: &str, result: &str) {
    audit_by(&admin.0.uid, action, device, result);
}

fn audit_by(uid: &str, action: &str, device: &str, result: &str) {
    tracing::info!(target: "audit", "tablet link: {action} of device {device} by {uid}: {result}");
}

/// How the last read of each tablet went, kept in memory: the page's own reads (`?quiet=true`) reach a tablet at
/// most every `QUIET_EVERY`, less often while it does not answer, and the page shows the link's state from it.
struct Read {
    at: Instant,
    failures: u32,
    /// "ok", or the failure's `reach` and its message
    failure: Option<(&'static str, String)>,
}
static READS: LazyLock<Mutex<HashMap<String, Read>>> = LazyLock::new(Default::default);
const QUIET_EVERY: Duration = Duration::from_secs(20);
const QUIET_MOST: Duration = Duration::from_secs(300);

/// How long the page's reads leave a tablet alone after `failures` reads in a row it did not answer: 20 s, doubling
/// to 5 minutes.
fn quiet_gap(failures: u32) -> Duration {
    (QUIET_EVERY * 2u32.pow(failures.min(4))).min(QUIET_MOST)
}

/// What a failure means for the link: the tablet is not reachable now, the link needs Link again, or another action
/// holds the tablet.
fn reach(e: &LinkError) -> &'static str {
    match e {
        LinkError::Unreachable | LinkError::Dropped => "unreachable",
        LinkError::Busy | LinkError::HeldBy(_) => "busy",
        LinkError::NotLinked | LinkError::KeyRefused | LinkError::NotForced | LinkError::Outdated => "relink",
        // another key answers: only a deliberate Forget this tablet links it from the start
        LinkError::HostKeyChanged => "changed",
        _ => "error",
    }
}

/// The link's state from the last read: "ok", "unreachable", "relink", "error", or null before any read.
fn last_reach(device: &str) -> Value {
    let reads = READS.lock();
    reads.get(device).map_or(Value::Null, |r| json!(r.failure.as_ref().map_or("ok", |f| f.0)))
}

/// Keeps how a read went; says whether it differs from the last one.
fn remember(device: &str, outcome: Result<(), &LinkError>) -> bool {
    let mut reads = READS.lock();
    let before = reads.get(device).map(|r| r.failure.as_ref().map(|f| f.0));
    let (failures, failure) = match outcome {
        Ok(()) => (0, None),
        Err(e) => (reads.get(device).map_or(0, |r| r.failures) + 1, Some((reach(e), e.to_string()))),
    };
    let now = failure.as_ref().map(|f| f.0);
    reads.insert(device.to_string(), Read { at: Instant::now(), failures, failure });
    before != Some(now)
}

/// How many files in `dir` pass `keep`: what the server holds, however it got there.
fn held(dir: &std::path::Path, keep: impl Fn(&str) -> bool) -> usize {
    std::fs::read_dir(dir).map(|r| r.flatten().filter(|e| e.file_name().to_str().is_some_and(&keep)).count()).unwrap_or(0)
}

/// Each client's config.qml on the tablet, checked against what this server accepts now: "ok" (the token works and
/// the address is this server's), "refused" (the token is not the one this server keeps, or there is none),
/// "address" (another address than this server's) or "lately" (the file is right, but the client's requests were
/// refused again and again in the last 10 minutes: the interface still holds an older token).
fn configs_json(app: &S, i: &LinkInfo) -> Value {
    let uid = if i.owner.is_empty() { i.cloud_uid.as_str() } else { i.owner.as_str() };
    config_states(i, &app.cfg.storage_url, crate::obsidian::token_sum(app, uid), crate::paprika::token_sum(app, uid))
}

/// `configs_json` from what it needs: this server's address and the token sums the two integrations keep.
fn config_states(i: &LinkInfo, storage_url: &str, obsidian: Option<String>, paprika: Option<String>) -> Value {
    let base = storage_url.trim_end_matches('/');
    let mut out = serde_json::Map::new();
    for (client, held) in &i.configs {
        let (want, url) = match client.as_str() {
            "homecloud" => (Some(i.cloud_token.clone()).filter(|s| !s.is_empty()), base.to_string()),
            "rmobsidian" => (obsidian.clone(), format!("{base}/obsidian")),
            "rmpaprika" => (paprika.clone(), format!("{base}/paprika")),
            _ => continue,
        };
        let state = if held.sum.is_empty() || want.as_deref() != Some(held.sum.as_str()) {
            "refused"
        } else if held.url.trim_end_matches('/') != url {
            "address"
        } else if super::refused_lately(client) >= 3 {
            "lately"
        } else {
            "ok"
        };
        out.insert(client.clone(), json!({"state": state}));
    }
    Value::Object(out)
}

/// A link as the pages show it, with its clients' config.qml checked.
pub(super) fn info_of(app: &S, device: &str, i: &LinkInfo) -> Value {
    let mut v = info_json(device, i);
    v["configs"] = configs_json(app, i);
    // the link's own port on the tailnet is on: the server reaches the tablet there when its address does not answer
    v["tailnet"] = json!(!i.tailnet.is_empty());
    // what holds the tablet now, in a few words ("a backup"); null when nothing does
    v["heldBy"] = json!(app.links.holder(device));
    v
}

/// What needs the admin on each of their own paired tablets, from what the server holds about it: nothing is asked of
/// a tablet here. Each comes with the one action that fixes it, named as `/tablets/{device}/actions/{action}` names
/// it (`relink` has its own route).
pub(crate) fn tablet_needs(app: &S, uid: &str) -> Vec<Value> {
    let Ok(devices) = app.db.devices(uid) else { return Vec::new() };
    let account = app.db.account_key(uid).unwrap_or_default();
    let mut out = Vec::new();
    for d in devices {
        let (Some(device), name) = (d["id"].as_str(), d["description"].as_str().unwrap_or("")) else { continue };
        let Some(i) = app.links.info(device).filter(|i| i.linked) else { continue };
        let who = if name.is_empty() { crate::product::name("remarkable", device, &i.board) } else { name.to_string() };
        let mut need = |kind: &str, title: String, why: String, fix: Value| {
            out.push(json!({"id": format!("{kind}:{device}"), "who": who, "kind": kind, "title": title, "why": why, "fix": fix, "tabletId": device}));
        };
        if last_reach(device).as_str() == Some("relink") {
            need("relink", "Another device answers at its address".into(), "The tablet was reset, or its address went to another device. Nothing was sent.".into(),
                json!({"action": "relink", "label": "Link again"}));
            // what else the server holds about it may be another device's: the link first
            continue;
        }
        let left = super::redo_left(&i);
        if !left.is_empty() {
            let to = if i.version.is_empty() { "new software".to_string() } else { i.version.clone() };
            need("software", "Stopped syncing after its software update".into(), format!("Its update to {to} removed the link to this server. Reconnect sets it up again."),
                json!({"action": "reapply", "label": "Reconnect", "args": {"left": left}}));
        }
        if let Value::Object(configs) = configs_json(app, &i) {
            for (client, what) in [("rmobsidian", "The Obsidian menu"), ("rmpaprika", "Paprika")] {
                let why = match configs.get(client).and_then(|c| c["state"].as_str()) {
                    Some("refused") => "The server made a new key; the tablet still has the old one.",
                    Some("address") => "The tablet has another address for this server.",
                    _ => continue,
                };
                let fix = if i.dispatcher >= CURRENT_DISPATCHER {
                    json!({"action": "repair-config", "label": "Repair", "args": {"client": client}})
                } else {
                    json!({"href": format!("/tablet/{}", urlencoding::encode(device)), "label": "Open"})
                };
                out.push(json!({"id": format!("repair:{device}:{client}"), "who": who, "kind": "repair", "title": format!("{what} stopped working on the tablet"), "why": why, "fix": fix, "tabletId": device}));
            }
        }
        if let Some(error) = app.links.backup_failed(device, &account) {
            let why = if error.is_empty() { "Your backups before it are kept.".to_string() } else { format!("{error} Your backups before it are kept.") };
            out.push(json!({"id": format!("backup:{device}"), "who": who, "kind": "backup", "title": "The last backup did not finish", "why": why, "fix": {"action": "backup", "label": "Back up now"}, "tabletId": device}));
        }
    }
    out
}

/// The software changed since the cloud patches and proxy were set up: from, to, and what waits; null when nothing does.
pub(super) fn software_changed_json(i: &LinkInfo) -> Value {
    let left = super::redo_left(i);
    if left.is_empty() {
        Value::Null
    } else {
        // a change of slot alone has the same software: "from" is "to", and "slotFrom" says the slot it left
        json!({"from": if i.software_from.is_empty() { &i.version } else { &i.software_from }, "to": i.version, "left": left,
            "slot": i.slot.parse::<u32>().ok(), "slotFrom": i.slot_from.parse::<u32>().ok()})
    }
}

fn info_json(device: &str, i: &LinkInfo) -> Value {
    let pieces = super::pieces::states(&i.installed, i.dispatcher);
    json!({
        // the templates and fonts the server holds, fetched from a tablet or added in the web ui
        "templatesHeld": held(&crate::pages::templates_dir(), |f| f.ends_with(".template")),
        "fontsHeld": held(crate::pages::fonts_dir(), crate::pages::font_file_name),
        // how the last read went: "ok", "unreachable", "relink", "error", or null before any read
        "reach": last_reach(device),
        // templates and fonts fetched at least once
        "templatesFetched": !i.templates_software.is_empty(),
        "fontsFetched": !i.fonts_software.is_empty(),
        "device": device, "address": i.address, "linked": i.linked, "linkedAt": i.linked_at, "version": i.version,
        // the software changed since the cloud patches and proxy were set up: what waits for the owner's press
        "softwareChanged": software_changed_json(i),
        // a key only once it is the tablet's: linked, or proven; a candidate's is shown at Connect only, where the
        // password may go
        "fingerprint": if i.linked || i.proven { fingerprint(&i.host_key) } else { String::new() },
        // the link keys on the tablet this server does not know, as the last check found them
        "otherKeys": i.other_keys.len(),
        // the root password is offered over USB only, from a server cabled to the tablet
        "usb": super::over_usb(&i.address) && super::usb_network(),
        "product": crate::product::name("remarkable", device, &i.board),
        // made before pairing: it waits for Pair
        "unpaired": unpaired(device),
        // its dispatcher has every action; an older one does Check link and Fetch templates only
        "current": i.dispatcher >= CURRENT_DISPATCHER,
        // xovi-tripletap's version on the tablet, or empty
        "tripletap": i.tripletap,
        // rmObsidian's menu entry and rmPaprika's app on the tablet: a version, "another version", or empty
        "obsidian": i.obsidian,
        "paprika": i.paprika,
        // what the tablet's system is doing, read at the last check
        "system": i.system,
        // the software the patches are for, and whether the tablet runs it: after a software update they may not fit
        "patchesFor": super::patches_for(),
        "fits": i.version.is_empty() || super::tested(&i.version),
        "tested": i.version.is_empty() || super::tested(&i.version),
        // Install anyway is offered only once its put-back is proven on a tablet
        "anyway": false,
        // installs tried on software they were not tested on: by piece, the software and whether they worked
        "tries": i.tries,
        // templates and fonts fetched from another software than the tablet's now
        "templatesStale": !i.templates_software.is_empty() && !i.version.is_empty() && i.templates_software != i.version,
        "fontsStale": !i.fonts_software.is_empty() && !i.version.is_empty() && i.fonts_software != i.version,
        // each piece the link installs: not installed, installed, an update available or changed on the tablet
        "pieces": pieces,
        "updates": super::pieces::waiting(&pieces),
        // Pair wrote a code that still works: the page waits for the tablet
        "pairing": i.pairing_left().filter(|_| unpaired(device)).map(|left| json!({
            "left": left, "token": i.pair_token, "code": if i.pair_typed { i.pair_code.as_str() } else { "" },
        })),
        // a code Pair wrote ran out before the tablet paired
        "pairExpired": unpaired(device) && !i.pair_code.is_empty() && i.pairing_left().is_none(),
    })
}

fn failed(e: &LinkError) -> Response {
    let code = match e {
        LinkError::NotLinked => StatusCode::NOT_FOUND,
        LinkError::Unreachable | LinkError::Dropped => StatusCode::BAD_GATEWAY,
        LinkError::Busy | LinkError::HeldBy(_) | LinkError::Answers => StatusCode::CONFLICT,
        _ => StatusCode::BAD_REQUEST,
    };
    // one plain sentence; what the tablet or the system said goes apart, for the page's Details fold
    let (said, details) = super::plain::of(e);
    let mut body = json!({"error": said, "reach": reach(e)});
    if !details.is_empty() {
        body["details"] = json!(details);
    }
    (code, Json(body)).into_response()
}

/// The key the administrator's account keeps its tablets' backups by (`Db::account_key`).
fn account_key(app: &S, admin: &Admin) -> Result<String, Response> {
    app.db.account_key(&admin.0.uid).map_err(|e| failed(&LinkError::Failed(format!("cannot read the account: {e}"))))
}

/// Whether the device is one of account `uid`'s own paired devices, or a link it made for a tablet not paired yet.
fn owns(app: &S, uid: &str, device: &str) -> bool {
    super::valid_device(device)
        && if unpaired(device) {
            app.links.info(device).is_some_and(|i| i.owner == uid)
        } else {
            app.db.devices(uid).is_ok_and(|list| list.iter().any(|d| d["id"].as_str() == Some(device)))
        }
}

/// What a link over Tailscale asks once its login is let in, which may be minutes after the press: the account is
/// still an administrator and the tablet still its own, else nothing is written.
fn still_yours(app: &S, uid: &str, device: &str) -> Result<(), String> {
    if !app.st.get_user(uid).is_ok_and(|u| u.is_admin) {
        return Err("the account is no longer an administrator, so nothing was written".into());
    }
    if !owns(app, uid, device) {
        return Err("the tablet is no longer one of this account's, so nothing was written".into());
    }
    Ok(())
}

/// The device is one of the admin's own paired devices, or a link the admin made for a tablet not paired yet.
pub(super) fn own_device(app: &S, admin: &Admin, device: &str) -> Result<(), Response> {
    let known = owns(app, &admin.0.uid, device);
    if known {
        Ok(())
    } else {
        Err((StatusCode::NOT_FOUND, Json(json!({"error": "not one of your paired devices"}))).into_response())
    }
}

async fn list(State(app): State<S>, admin: Admin) -> Response {
    let links: Vec<Value> = app.links.all().iter().filter(|(d, i)| !unpaired(d) || i.owner == admin.0.uid).map(|(d, i)| info_of(&app, d, i)).collect();
    Json(json!({"links": links})).into_response()
}

/// A link for a tablet that is not paired yet: Devices, Add a tablet. Its id stands for the tablet until it pairs.
async fn create(State(app): State<S>, admin: Admin) -> Response {
    // a link begun and never finished is dropped when another begins an hour later; a younger one may still be in use
    for (id, i) in app.links.all() {
        if unpaired(&id) && i.owner == admin.0.uid && !i.linked && app.links.age(&id).is_some_and(|a| a > std::time::Duration::from_secs(3600)) {
            app.links.forget(&id);
        }
    }
    match app.links.create(&admin.0.uid) {
        Ok(id) => {
            audit(&admin, "add", &id, "begun");
            Json(json!({"device": id})).into_response()
        }
        Err(e) => failed(&e),
    }
}

#[derive(Deserialize)]
pub(super) struct Probe {
    #[serde(default)]
    pub(super) address: String,
}

/// First contact: the key that answered (trusted only once the tablet proves itself), what linking writes, and the
/// command to paste, which carries the one-time secret the tablet proves itself with.
async fn probe(State(app): State<S>, admin: Admin, Path(device): Path<String>, Json(req): Json<Probe>) -> Response {
    if let Err(r) = own_device(&app, &admin, &device) {
        return r;
    }
    if let Err(e) = super::tries_left(&admin.0.uid, &req.address) {
        return failed(&e);
    }
    match app.links.probe_by(&device, &req.address, &admin.0.uid).await {
        Ok(info) => {
            audit(&admin, "first contact", &device, "host key kept until the tablet proves itself");
            let mut body = info_of(&app, &device, &info);
            body["plan"] = json!(link_plan());
            body["password"] = json!(info.password);
            // the key's fingerprint only where the password may go, for the owner to confirm: elsewhere the form would
            // name the host key of whatever answers at a private address
            body["fingerprint"] = json!(if info.password { fingerprint(&info.host_key) } else { String::new() });
            // how far the home check went: "same", "listed", or "unknown" where this server cannot tell the home network
            body["home"] = json!(info.home);
            Json(body).into_response()
        }
        Err(e) => {
            audit(&admin, "first contact", &device, &e.to_string());
            failed(&e)
        }
    }
}

/// Link again for a linked tablet: the link's own key, no password. An older dispatcher that cannot take a new one
/// gets the command to paste once.
async fn relink(State(app): State<S>, admin: Admin, Path(device): Path<String>) -> Response {
    if let Err(r) = own_device(&app, &admin, &device) {
        return r;
    }
    match app.links.relink(&device).await {
        Ok(info) => {
            audit(&admin, "link again", &device, &format!("with the link's key, software {}", info.version));
            Json(info_of(&app, &device, &info)).into_response()
        }
        Err(e) => {
            audit(&admin, "link again", &device, &e.to_string());
            failed(&e)
        }
    }
}

/// A link over Tailscale that waits for the owner's approval in Tailscale, by account and device: Tailscale's approval
/// link, and the link's own task, which goes on by itself once approved.
type Waiting = (String, tokio::task::JoinHandle<Result<LinkInfo, LinkError>>);
static APPROVALS: LazyLock<Mutex<HashMap<(String, String), Waiting>>> = LazyLock::new(Default::default);

/// Link over Tailscale: Tailscale SSH lets this server in with no password, when the tailnet's rules allow it. When
/// the rules ask the owner to approve the login first, the answer comes at once, 202 with Tailscale's approval link,
/// and the link waits for the approval; `GET` on the same address says how it goes. The approval link is never logged.
pub(super) async fn tailscale(State(app): State<S>, admin: Admin, Path(device): Path<String>, Json(req): Json<Probe>) -> Response {
    if let Err(r) = own_device(&app, &admin, &device) {
        return r;
    }
    let key = (admin.0.uid.clone(), device.clone());
    {
        let mut waiting = APPROVALS.lock();
        match waiting.get(&key) {
            // one that waits already: its approval, not a second login
            Some((url, task)) if !task.is_finished() => return (StatusCode::ACCEPTED, Json(json!({"waiting": true, "approve": url}))).into_response(),
            Some(_) => {
                waiting.remove(&key);
            }
            None => {}
        }
    }
    if let Err(e) = super::tries_left(&admin.0.uid, &req.address) {
        return failed(&e);
    }
    let (said, mut approval) = tokio::sync::mpsc::unbounded_channel::<String>();
    let (to, uid, address, id) = (app.clone(), admin.0.uid.clone(), req.address.clone(), device.clone());
    // the task writes its own audit line when it ends, whether or not the page is still there to ask
    let mut task = tokio::spawn(async move {
        let still = || still_yours(&to, &uid, &id);
        let ended = to.links.link_tailscale_by(&id, &address, &uid, &move |url| drop(said.send(url)), &still).await;
        audit_by(&uid, "link over Tailscale", &id, &match &ended {
            Ok(info) => format!("linked, software {}", info.version),
            Err(LinkError::TailscaleApproval(_)) => "the approval in Tailscale did not come in time".into(),
            Err(LinkError::Refused(why)) => why.clone(),
            Err(_) => "not linked".into(),
        });
        ended
    });
    tokio::select! {
        ended = &mut task => tailscale_ended(&app, &device, ended),
        Some(url) = approval.recv() => {
            audit(&admin, "link over Tailscale", &device, "waits for the owner's approval in Tailscale");
            APPROVALS.lock().insert(key, (url.clone(), task));
            (StatusCode::ACCEPTED, Json(json!({"waiting": true, "approve": url}))).into_response()
        }
    }
}

/// How a link over Tailscale that waited for the approval goes: still waiting, with its approval link; linked; or why
/// not. Not found when none waits.
pub(super) async fn tailscale_state(State(app): State<S>, admin: Admin, Path(device): Path<String>) -> Response {
    if let Err(r) = own_device(&app, &admin, &device) {
        return r;
    }
    let key = (admin.0.uid.clone(), device.clone());
    let task = {
        let mut waiting = APPROVALS.lock();
        match waiting.get(&key) {
            None => return (StatusCode::NOT_FOUND, Json(json!({"error": "nothing waits for an approval in Tailscale for this tablet"}))).into_response(),
            Some((url, task)) if !task.is_finished() => return Json(json!({"waiting": true, "approve": url})).into_response(),
            Some(_) => waiting.remove(&key).map(|(_, t)| t),
        }
    };
    match task {
        Some(task) => tailscale_ended(&app, &device, task.await),
        None => failed(&LinkError::Failed("the link over Tailscale ended".into())),
    }
}

/// The answer of a link over Tailscale that ended; its task wrote the audit line.
fn tailscale_ended(app: &S, device: &str, ended: Result<Result<LinkInfo, LinkError>, tokio::task::JoinError>) -> Response {
    match ended {
        Ok(Ok(info)) => Json(info_of(app, device, &info)).into_response(),
        Ok(Err(e @ LinkError::TailscaleApproval(_))) => {
            (StatusCode::BAD_REQUEST, Json(json!({"error": "The approval in Tailscale did not come in time, so nothing was written: try again", "reach": reach(&e)}))).into_response()
        }
        Ok(Err(e)) => failed(&e),
        Err(_) => failed(&LinkError::Failed("the link over Tailscale stopped".into())),
    }
}

#[derive(Deserialize, Default)]
struct LinkForm {
    #[serde(default)]
    password: Secret,
    /// The fingerprint of the key the page read at the address: the password goes only to that key.
    #[serde(default)]
    confirmed: String,
}


/// Whether the password reaches the server privately: over HTTPS, or from a private network (the LAN, or a VPN
/// such as Tailscale).
fn private_origin(app: &S, addr: &SocketAddr, headers: &HeaderMap) -> bool {
    if app.cfg.tls_cert.is_some() || forwarded_https(&app.cfg, addr, headers) {
        return true;
    }
    crate::api::ui::client_ip(app, addr, headers).parse::<IpAddr>().is_ok_and(private)
}

/// Whether a proxy in front says the page came over HTTPS: only a proxy this server trusts (`RM_TRUSTED_PROXIES`)
/// is believed, as anyone else can send the header.
fn forwarded_https(cfg: &crate::config::Config, addr: &SocketAddr, headers: &HeaderMap) -> bool {
    cfg.is_trusted_proxy(addr.ip())
        && headers.get("x-forwarded-proto").and_then(|v| v.to_str().ok()).is_some_and(|p| p.split(',').next().map(str::trim) == Some("https"))
}

/// Links with the root password, used once. The body is read here, not by the usual JSON reader, so no parse error
/// can echo the password into the log.
async fn link(State(app): State<S>, admin: Admin, ConnectInfo(addr): ConnectInfo<SocketAddr>, headers: HeaderMap, Path(device): Path<String>, body: Bytes) -> Response {
    if let Err(r) = own_device(&app, &admin, &device) {
        return r;
    }
    if !private_origin(&app, &addr, &headers) {
        audit(&admin, "link", &device, "refused: the page is neither HTTPS nor on a private network");
        return failed(&LinkError::Refused("the password would cross an open network: open the web ui over HTTPS or from the LAN".into()));
    }
    let Ok(form) = serde_json::from_slice::<LinkForm>(&body) else {
        return (StatusCode::BAD_REQUEST, Json(json!({"error": "the request is not a password form"}))).into_response();
    };
    drop(body);
    let target = app.links.info(&device).map(|i| i.address).unwrap_or_default();
    if let Err(e) = super::tries_left(&admin.0.uid, &target) {
        return failed(&e);
    }
    match app.links.link(&device, form.password, &form.confirmed).await {
        Ok(info) => {
            audit(&admin, "link", &device, &format!("linked, software {}", info.version));
            Json(info_of(&app, &device, &info)).into_response()
        }
        Err(e) => {
            audit(&admin, "link", &device, &e.to_string());
            failed(&e)
        }
    }
}

#[derive(Deserialize, Default)]
struct CheckQuery {
    /// the page's own read, made as it opens and while it is open
    #[serde(default)]
    quiet: bool,
}

/// Checks the link with the key: after the pasted command, to see that it still works, or (`quiet`) as the tablet's
/// page reads it by itself. A quiet read answers from the last read while that is recent, leaves a tablet that does
/// not answer alone for longer each time (up to 5 minutes), never waits for an action that holds the tablet, and
/// leaves an audit line only when the link's state changes.
async fn check(State(app): State<S>, admin: Admin, Path(device): Path<String>, Query(q): Query<CheckQuery>) -> Response {
    if let Err(r) = own_device(&app, &admin, &device) {
        return r;
    }
    // a tablet that has not proved itself yet is reached only when the owner chooses Check link after the command: the
    // page's own reads never connect to it, and each Check counts against the account's tries
    if let Some(info) = app.links.info(&device).filter(|i| !i.linked && !i.proven) {
        if q.quiet {
            return Json(info_of(&app, &device, &info)).into_response();
        }
        if let Err(e) = super::tries_left(&admin.0.uid, &info.address) {
            return failed(&e);
        }
    }
    if q.quiet {
        let recent = {
            let reads = READS.lock();
            reads.get(&device).filter(|r| r.at.elapsed() < quiet_gap(r.failures)).map(|r| r.failure.clone())
        };
        match recent {
            Some(None) => {
                if let Some(info) = app.links.info(&device) {
                    return Json(info_of(&app, &device, &info)).into_response();
                }
            }
            Some(Some((reach, error))) => {
                let code = if reach == "unreachable" { StatusCode::BAD_GATEWAY } else { StatusCode::BAD_REQUEST };
                return (code, Json(json!({"error": error, "reach": reach}))).into_response();
            }
            None => {}
        }
    }
    match app.links.check(&device).await {
        Ok(info) => {
            if remember(&device, Ok(())) || !q.quiet {
                audit(&admin, "check", &device, &format!("linked, software {}", info.version));
            }
            Json(info_of(&app, &device, &info)).into_response()
        }
        // another action holds the tablet: the read waits for the next time; a quiet read answers what is known, with
        // what holds it, rather than a refusal the page would ask again
        Err(e @ (LinkError::Busy | LinkError::HeldBy(_))) => match app.links.info(&device).filter(|_| q.quiet) {
            Some(info) => Json(info_of(&app, &device, &info)).into_response(),
            None => failed(&e),
        },
        Err(e) => {
            if remember(&device, Err(&e)) || !q.quiet {
                audit(&admin, "check", &device, &e.to_string());
            }
            failed(&e)
        }
    }
}

/// What an action reads and writes, shown before it runs.
async fn plan(State(app): State<S>, ConnectInfo(addr): ConnectInfo<std::net::SocketAddr>, admin: Admin, headers: HeaderMap, Path((device, action)): Path<(String, String)>) -> Response {
    if let Err(r) = own_device(&app, &admin, &device) {
        return r;
    }
    match Action::from_name(&action) {
        Some(a) => Json(json!(a.plan_for(&crate::tablet::upstream(&app, &headers, addr.ip())))).into_response(),
        None => (StatusCode::NOT_FOUND, Json(json!({"error": "not an action of the link"}))).into_response(),
    }
}

#[derive(Deserialize, Default)]
struct ActQuery {
    /// Reinstall: a file changed on the tablet by hand is replaced.
    #[serde(default)]
    replace: bool,
    /// An action that changes the tablet's own system runs only when the request names it again here: the owner
    /// confirmed that action, on the page, for this press.
    #[serde(default)]
    confirmed: String,
    /// Repair: the client whose config.qml is written again.
    #[serde(default)]
    client: String,
    /// Install anyway: on software the install was not tested on, it runs as a trial only when the request names the
    /// action here, as the owner confirmed it on the page.
    #[serde(default)]
    anyway: String,
    /// Put back: "other", a backup made before the tablet was reset or replaced, as the owner confirmed it again.
    #[serde(default)]
    tablet: String,
    /// Update all: an optional piece's files are written and the interface is not restarted, as a later action of the
    /// same run restarts it once.
    #[serde(default)]
    later: bool,
}

/// The actions that change the tablet's own system, each run only on the owner's own confirmed press.
fn needs_confirming(a: Action) -> bool {
    matches!(a, Action::UpdatesOff | Action::UpdatesOn | Action::VellumUninstall | Action::VellumUninstallAll | Action::VellumInstall)
}

/// PUT a PNG: the tablet's sleep screen.
async fn sleep_screen(State(app): State<S>, admin: Admin, Path(device): Path<String>, body: axum::body::Bytes) -> Response {
    if let Err(r) = own_device(&app, &admin, &device) {
        return r;
    }
    let input = Input { picture: body.to_vec(), ..Input::default() };
    match app.links.run(&device, Action::SleepScreen, &input).await {
        Ok(result) => {
            audit(&admin, "sleep-screen", &device, "done: the sleep screen set");
            Json(result).into_response()
        }
        Err(e) => {
            audit(&admin, "sleep-screen", &device, &e.to_string());
            failed(&e)
        }
    }
}

#[derive(Deserialize)]
struct FilePath {
    path: String,
    /// "token": a file that holds a cloud token, downloaded after the confirmation that names the risk
    #[serde(default)]
    confirmed: Option<String>,
    /// "yes": an upload replaces a file of that name, after the owner said so
    #[serde(default)]
    replace: Option<String>,
}

#[derive(Deserialize)]
struct FileRename {
    from: String,
    to: String,
}

/// A file of the server's own for one transfer, in the tablet's folder, readable by the server alone.
fn transfer_file(app: &S, device: &str) -> std::path::PathBuf {
    let mut bytes = [0u8; 8];
    rand::RngCore::fill_bytes(&mut rand::rngs::OsRng, &mut bytes);
    app.links.folder(device).join(format!(".transfer-{}", bytes.iter().map(|b| format!("{b:02x}")).collect::<String>()))
}

/// Streams an upload's body into `file` within `cap` bytes and the server's floor of free disk space: over the cap is
/// 413 with `too_large` as its reason, at once when its stated length is, and below the floor 507. These caps are the
/// limits of the tablet's upload routes: a handler that takes the raw body is not held by a route's body limit.
async fn receive_capped(app: &S, body: axum::body::Body, file: &mut tokio::fs::File, cap: u64, too_large: &str) -> Result<(), Response> {
    use axum::body::HttpBody;
    use futures::StreamExt;
    use tokio::io::AsyncWriteExt;
    let refused = |e: crate::storage::NoRoom| {
        let (code, error) = match e {
            crate::storage::NoRoom::DiskFull(_) => (StatusCode::INSUFFICIENT_STORAGE, e.to_string()),
            crate::storage::NoRoom::TooLarge(_) => (StatusCode::PAYLOAD_TOO_LARGE, too_large.to_string()),
        };
        (code, Json(json!({"error": error}))).into_response()
    };
    let cut = |e: std::io::Error| failed(&LinkError::Failed(format!("the upload did not arrive whole: {e}")));
    if body.size_hint().lower() > cap {
        return Err(refused(crate::storage::NoRoom::TooLarge(cap)));
    }
    let mut upload = app.st.upload_up_to(cap).map_err(refused)?;
    let mut stream = body.into_data_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| cut(std::io::Error::other(e)))?;
        upload.take(chunk.len() as u64).map_err(refused)?;
        file.write_all(&chunk).await.map_err(cut)?;
    }
    file.flush().await.map_err(cut)
}

/// GET ?path=: a folder's entries, folders first.
async fn files_list(State(app): State<S>, admin: Admin, Path(device): Path<String>, Query(q): Query<FilePath>) -> Response {
    if let Err(r) = own_device(&app, &admin, &device) {
        return r;
    }
    match app.links.files_list(&device, &q.path).await {
        Ok(items) => Json(json!({"path": q.path, "items": items})).into_response(),
        Err(e) => failed(&e),
    }
}

/// GET ?path=: one of the tablet's files, downloaded.
async fn files_get(State(app): State<S>, admin: Admin, Path(device): Path<String>, Query(q): Query<FilePath>) -> Response {
    if let Err(r) = own_device(&app, &admin, &device) {
        return r;
    }
    let sink = transfer_file(&app, &device);
    // removed however the request ends, a closed page or a reset stream included
    let _gone = TransferFile(sink.clone());
    let got = app.links.files_get(&device, &q.path, q.confirmed.as_deref() == Some("token"), &sink).await;
    let file = std::fs::File::open(&sink);
    // the server keeps nothing of it: the open file is read to its end, the name is gone at once
    let _ = std::fs::remove_file(&sink);
    let (size, file) = match (got, file) {
        (Ok(size), Ok(file)) => (size, file),
        (Err(e), _) => return failed(&e),
        (_, Err(e)) => return failed(&LinkError::Failed(e.to_string())),
    };
    let name: String = q.path.rsplit('/').next().unwrap_or("file").chars().filter(|c| c.is_ascii_graphic() && *c != '"' && *c != '\\' || *c == ' ').collect();
    let mut resp = Response::new(axum::body::Body::from_stream(tokio_util::io::ReaderStream::with_capacity(tokio::fs::File::from_std(file), 1 << 16)));
    let headers = resp.headers_mut();
    headers.insert(axum::http::header::CONTENT_TYPE, axum::http::HeaderValue::from_static("application/octet-stream"));
    headers.insert(axum::http::header::CONTENT_LENGTH, axum::http::HeaderValue::from(size));
    if let Ok(v) = axum::http::HeaderValue::from_str(&format!("attachment; filename=\"{name}\"")) {
        headers.insert(axum::http::header::CONTENT_DISPOSITION, v);
    }
    resp
}

/// PUT ?path= with the file as the body: written on the tablet, under /home/root only.
async fn files_put(State(app): State<S>, admin: Admin, Path(device): Path<String>, Query(q): Query<FilePath>, body: axum::body::Body) -> Response {
    use tokio::io::AsyncWriteExt;
    if let Err(r) = own_device(&app, &admin, &device) {
        return r;
    }
    if !super::files::plain_path(&q.path) {
        return failed(&LinkError::Refused("not a path the link takes".into()));
    }
    let upload = transfer_file(&app, &device);
    let _gone = TransferFile(upload.clone());
    let kept = async {
        let mut file = tokio::fs::File::create(&upload).await.map_err(|e| failed(&LinkError::Failed(e.to_string())))?;
        super::restrict(&upload, 0o600);
        file.write_all(format!("{}\n", q.path).as_bytes()).await.map_err(|e| failed(&LinkError::Failed(e.to_string())))?;
        // the tablet checks its own free space; the server keeps its floor while the file passes through
        let most = format!("a file sent to the tablet is at most {} MB", super::files::LARGEST_FILE >> 20);
        receive_capped(&app, body, &mut file, super::files::LARGEST_FILE, &most).await
    }
    .await;
    if let Err(r) = kept {
        return r;
    }
    match app.links.files_put(&device, &q.path, &upload, q.replace.as_deref() == Some("yes")).await {
        Ok(size) => Json(json!({"size": size})).into_response(),
        Err(e) => failed(&e),
    }
}

/// Why a backup over its cap is refused.
fn backup_too_large() -> String {
    format!("a backup is at most {} GB, more than a reMarkable holds", super::backup::BACKUP_UPLOAD_MAX >> 30)
}

/// A transfer file, removed however its handler ends, a closed page included.
struct TransferFile(std::path::PathBuf);
impl TransferFile {
    /// Left in place: another owns it now.
    fn keep(mut self) {
        self.0 = std::path::PathBuf::new();
    }
}
impl Drop for TransferFile {
    fn drop(&mut self) {
        if !self.0.as_os_str().is_empty() {
            let _ = std::fs::remove_file(&self.0);
        }
    }
}

/// DELETE ?path=: a file, a link or an empty folder deleted, under /home/root only.
async fn files_delete(State(app): State<S>, admin: Admin, Path(device): Path<String>, Query(q): Query<FilePath>) -> Response {
    if let Err(r) = own_device(&app, &admin, &device) {
        return r;
    }
    match app.links.files_change(&device, "files-delete", &[&q.path]).await {
        Ok(()) => Json(json!({})).into_response(),
        Err(e) => failed(&e),
    }
}

/// POST {path}: a folder made, under /home/root only.
async fn files_mkdir(State(app): State<S>, admin: Admin, Path(device): Path<String>, Json(q): Json<FilePath>) -> Response {
    if let Err(r) = own_device(&app, &admin, &device) {
        return r;
    }
    match app.links.files_change(&device, "files-mkdir", &[&q.path]).await {
        Ok(()) => Json(json!({})).into_response(),
        Err(e) => failed(&e),
    }
}

/// POST {from, to}: a file or folder renamed or moved, under /home/root only.
async fn files_rename(State(app): State<S>, admin: Admin, Path(device): Path<String>, Json(q): Json<FileRename>) -> Response {
    if let Err(r) = own_device(&app, &admin, &device) {
        return r;
    }
    match app.links.files_change(&device, "files-rename", &[&q.from, &q.to]).await {
        Ok(()) => Json(json!({})).into_response(),
        Err(e) => failed(&e),
    }
}

/// GET: rmKeepAwake's state, as the tablet's own status line says it: installed, its version, whether it needs its
/// repair, its switch, whether it holds the tablet awake now, why, and until when. Not installed is an answer.
async fn keep_awake(State(app): State<S>, admin: Admin, Path(device): Path<String>) -> Response {
    if let Err(r) = own_device(&app, &admin, &device) {
        return r;
    }
    match app.links.keep_awake(&device, None).await {
        Ok(s) => Json(s).into_response(),
        Err(e) => failed(&e),
    }
}

#[derive(Deserialize)]
struct KeepAwake {
    on: bool,
}

/// PUT `{"on": bool}`: rmKeepAwake's switch on or off on the tablet, and its state after the service took the change,
/// as the GET says it. Refused while the mod is not installed.
async fn keep_awake_set(State(app): State<S>, admin: Admin, Path(device): Path<String>, Json(req): Json<KeepAwake>) -> Response {
    if let Err(r) = own_device(&app, &admin, &device) {
        return r;
    }
    match app.links.keep_awake(&device, Some(req.on)).await {
        Ok(s) if !s.installed => failed(&LinkError::Refused("Keep awake is not installed: install it from Mods first".into())),
        Ok(s) => Json(s).into_response(),
        Err(e) => failed(&e),
    }
}

/// POST on, off or state: the link's own SSH port on the tablet's tailnet.
async fn tailnet(State(app): State<S>, admin: Admin, Path((device, what)): Path<(String, String)>) -> Response {
    if let Err(r) = own_device(&app, &admin, &device) {
        return r;
    }
    match app.links.tailnet(&device, &what).await {
        Ok(v) => Json(v).into_response(),
        Err(e) => failed(&e),
    }
}

#[derive(Deserialize)]
struct OsImage {
    name: String,
    #[serde(default)]
    confirmed: String,
    /// "yes": an image older than the running software, confirmed on its own
    #[serde(default)]
    downgrade: String,
}

/// GET: the tablet's slots and an install's state. Read only.
async fn os_state(State(app): State<S>, admin: Admin, Path(device): Path<String>) -> Response {
    if let Err(r) = own_device(&app, &admin, &device) {
        return r;
    }
    match app.links.os_state(&device).await {
        Ok(v) => Json(v).into_response(),
        Err(e) => failed(&e),
    }
}

/// POST: the other slot checked read only.
async fn os_check(State(app): State<S>, admin: Admin, Path((device, slot)): Path<(String, u32)>) -> Response {
    if let Err(r) = own_device(&app, &admin, &device) {
        return r;
    }
    match app.links.os_check(&device, slot).await {
        Ok(v) => Json(v).into_response(),
        Err(e) => failed(&e),
    }
}

/// POST: an install that ended, read once.
async fn os_done(State(app): State<S>, admin: Admin, Path(device): Path<String>) -> Response {
    if let Err(r) = own_device(&app, &admin, &device) {
        return r;
    }
    match app.links.os_done(&device).await {
        Ok(v) => Json(v).into_response(),
        Err(e) => failed(&e),
    }
}

/// POST ?confirmed=os-switch: the slot the next restart boots, switched; only as the owner's confirmed press.
async fn os_switch(State(app): State<S>, admin: Admin, Path((device, slot)): Path<(String, u32)>, Query(q): Query<ActQuery>) -> Response {
    if let Err(r) = own_device(&app, &admin, &device) {
        return r;
    }
    if q.confirmed != "os-switch" {
        return failed(&LinkError::Refused("switching the boot slot runs only once confirmed on the tablet's page".into()));
    }
    match app.links.os_switch(&device, slot).await {
        Ok(v) => Json(v).into_response(),
        Err(e) => failed(&e),
    }
}

/// POST ?confirmed=os-reboot: the tablet restarted to boot that slot, the one that waits; only as the owner's
/// confirmed press.
async fn os_reboot(State(app): State<S>, admin: Admin, Path((device, slot)): Path<(String, u32)>, Query(q): Query<ActQuery>) -> Response {
    if let Err(r) = own_device(&app, &admin, &device) {
        return r;
    }
    if q.confirmed != "os-reboot" {
        return failed(&LinkError::Refused("restarting the tablet runs only once confirmed on the tablet's page".into()));
    }
    match app.links.os_reboot(&device, slot).await {
        Ok(v) => {
            audit(&admin, "os reboot", &device, "");
            Json(v).into_response()
        }
        Err(e) => failed(&e),
    }
}

/// PUT ?name=&confirmed=os-install with the image as the body: sent to the tablet and installed into the other slot
/// by its own updater, on its own; only as the owner's confirmed press.
async fn os_install(State(app): State<S>, admin: Admin, Path(device): Path<String>, Query(q): Query<OsImage>, body: axum::body::Body) -> Response {
    if let Err(r) = own_device(&app, &admin, &device) {
        return r;
    }
    if q.confirmed != "os-install" {
        return failed(&LinkError::Refused("installing an OS image runs only once confirmed on the tablet's page".into()));
    }
    if app.links.downloading(&device) {
        return failed(&LinkError::HeldBy("a software install".into()));
    }
    let (board, running) = app.links.info(&device).map(|i| (i.board, i.version)).unwrap_or_default();
    let Some(version) = super::os::image_version(&q.name, &board) else {
        return failed(&LinkError::Refused(format!("{} is not a reMarkable image for this tablet, of 3.22 or later", q.name)));
    };
    let downgrade = q.downgrade == "yes";
    if !downgrade && super::os::older(&version, &running) {
        return failed(&super::os::downgrade_refused(&version, &running));
    }
    let upload = transfer_file(&app, &device);
    let part = TransferFile(upload.clone());
    let kept = async {
        let mut file = tokio::fs::File::create(&upload).await.map_err(|e| failed(&LinkError::Failed(e.to_string())))?;
        super::restrict(&upload, 0o600);
        let most = format!("an OS image is at most {} MB", super::os::LARGEST_IMAGE >> 20);
        receive_capped(&app, body, &mut file, super::os::LARGEST_IMAGE, &most).await
    }
    .await;
    if let Err(r) = kept {
        return r;
    }
    // the install job owns the image from here
    part.keep();
    app.links.reads_done(&device).await;
    match app.links.os_install_start(&device, &q.name, upload, downgrade) {
        Ok(version) => (StatusCode::ACCEPTED, Json(json!({"version": version}))).into_response(),
        Err(e) => failed(&e),
    }
}

/// GET: the images reMarkable offers for the tablet's model, read from its list now.
async fn os_images(State(app): State<S>, admin: Admin, Path(device): Path<String>) -> Response {
    if let Err(r) = own_device(&app, &admin, &device) {
        return r;
    }
    match app.links.os_images(&device).await {
        Ok(v) => Json(v).into_response(),
        Err(e) => failed(&e),
    }
}

#[derive(Deserialize, Default)]
struct OsDownload {
    version: String,
    #[serde(default)]
    confirm: String,
    #[serde(default)]
    confirmed: String,
}

/// POST {version, confirm, confirmed: "os-install"}: reManager's one press. The image downloaded from reMarkable,
/// checked, sent and written into the slot that is not running; nothing switches or restarts. Only as the owner's
/// confirmed press, and an older one with its second confirmation.
async fn os_get_install(State(app): State<S>, admin: Admin, Path(device): Path<String>, Json(req): Json<OsDownload>) -> Response {
    if let Err(r) = own_device(&app, &admin, &device) {
        return r;
    }
    if req.confirmed != "os-install" {
        return failed(&LinkError::Refused("installing an OS image runs only once confirmed on the tablet's page".into()));
    }
    match app.links.os_get_install(&device, &req.version, &req.confirm).await {
        Ok(version) => {
            audit(&admin, "os install", &device, &format!("{version} from {}", super::download::IMAGE_HOST));
            (StatusCode::ACCEPTED, Json(json!({"version": version}))).into_response()
        }
        Err(e) => failed(&e),
    }
}

/// POST: the install of an image from reMarkable stopped while it downloads or sends; not once the tablet has it.
async fn os_install_cancel(State(app): State<S>, admin: Admin, Path(device): Path<String>) -> Response {
    if let Err(r) = own_device(&app, &admin, &device) {
        return r;
    }
    match app.links.os_install_cancel(&device) {
        Ok(()) => {
            audit(&admin, "os install cancel", &device, "");
            Json(json!({"cancelled": true})).into_response()
        }
        Err(e) => failed(&e),
    }
}

/// GET: the backups kept for the tablet, newest first, and the backup or restore running on it.
async fn backups(State(app): State<S>, admin: Admin, Path(device): Path<String>) -> Response {
    if let Err(r) = own_device(&app, &admin, &device) {
        return r;
    }
    let key = match account_key(&app, &admin) {
        Ok(k) => k,
        Err(r) => return r,
    };
    Json(app.links.backup_list(&device, &key)).into_response()
}

/// POST: a backup made now, on its own; the page follows it in the list.
async fn backup_make(State(app): State<S>, admin: Admin, Path(device): Path<String>) -> Response {
    if let Err(r) = own_device(&app, &admin, &device) {
        return r;
    }
    let key = match account_key(&app, &admin) {
        Ok(k) => k,
        Err(r) => return r,
    };
    match app.links.backup_start(&device, None, &key) {
        Ok(()) => (StatusCode::ACCEPTED, Json(app.links.backup_list(&device, &key))).into_response(),
        Err(e) => failed(&e),
    }
}

/// POST: the running backup, or a put back still being sent, cancelled.
async fn backup_cancel(State(app): State<S>, admin: Admin, Path(device): Path<String>) -> Response {
    if let Err(r) = own_device(&app, &admin, &device) {
        return r;
    }
    let key = match account_key(&app, &admin) {
        Ok(k) => k,
        Err(r) => return r,
    };
    match app.links.backup_cancel(&device, &key) {
        Ok(()) => Json(app.links.backup_list(&device, &key)).into_response(),
        Err(e) => failed(&e),
    }
}

#[derive(Deserialize)]
struct UploadName {
    #[serde(default)]
    file: String,
}

/// POST ?file= with a backup downloaded before as the body: kept once it passes the checks of a backup the server
/// makes, up to the server's largest upload. A body cut off leaves nothing.
async fn backup_upload(State(app): State<S>, admin: Admin, Path(device): Path<String>, Query(q): Query<UploadName>, body: axum::body::Body) -> Response {
    if let Err(r) = own_device(&app, &admin, &device) {
        return r;
    }
    let key = match account_key(&app, &admin) {
        Ok(k) => k,
        Err(r) => return r,
    };
    if app.links.info(&device).filter(|i| i.linked).is_none() {
        return failed(&LinkError::NotLinked);
    }
    let upload = transfer_file(&app, &device);
    // removed if the upload is cut off (the page closed): the handler is dropped mid-way
    let part = TransferFile(upload.clone());
    let kept = async {
        let mut file = tokio::fs::File::create(&upload).await.map_err(|e| failed(&LinkError::Failed(e.to_string())))?;
        super::restrict(&upload, 0o600);
        receive_capped(&app, body, &mut file, super::backup::BACKUP_UPLOAD_MAX, &backup_too_large()).await
    }
    .await;
    if let Err(r) = kept {
        return r;
    }
    let done = app.links.backup_import(&device, &q.file, &part.0, &key).await;
    audit(&admin, "backup-upload", &device, if done.is_ok() { "ok" } else { "refused" });
    match done {
        Ok(_) => Json(app.links.backup_list(&device, &key)).into_response(),
        Err(e) => failed(&e),
    }
}

/// GET: the folders of documents put backs replaced, kept on the tablet.
async fn replaced_list(State(app): State<S>, admin: Admin, Path(device): Path<String>) -> Response {
    if let Err(r) = own_device(&app, &admin, &device) {
        return r;
    }
    match app.links.replaced_list(&device).await {
        Ok(v) => Json(v).into_response(),
        Err(e) => failed(&e),
    }
}

/// POST: a put back that was cut off, finished. It completes what the owner already confirmed.
async fn swap_finish(State(app): State<S>, admin: Admin, Path(device): Path<String>) -> Response {
    if let Err(r) = own_device(&app, &admin, &device) {
        return r;
    }
    match app.links.swap_finish(&device).await {
        Ok(()) => Json(serde_json::json!({"finished": true})).into_response(),
        Err(e) => failed(&e),
    }
}

/// POST ?confirmed=restore: the documents a put back replaced, taken back, only as the owner's confirmed press.
async fn replaced_restore(State(app): State<S>, admin: Admin, Path((device, name)): Path<(String, String)>, Query(q): Query<ActQuery>) -> Response {
    if let Err(r) = own_device(&app, &admin, &device) {
        return r;
    }
    if q.confirmed != "restore" {
        return failed(&LinkError::Refused("undoing a restore writes over the tablet's documents and runs only once confirmed on its page".into()));
    }
    match app.links.replaced_restore(&device, &name).await {
        Ok(v) => Json(v).into_response(),
        Err(e) => failed(&e),
    }
}

/// POST ?confirmed=restore: a backup put back on the tablet, on its own, only as the owner's confirmed press.
async fn backup_restore(State(app): State<S>, admin: Admin, Path((device, name)): Path<(String, String)>, Query(q): Query<ActQuery>) -> Response {
    if let Err(r) = own_device(&app, &admin, &device) {
        return r;
    }
    let key = match account_key(&app, &admin) {
        Ok(k) => k,
        Err(r) => return r,
    };
    if q.confirmed != "restore" {
        return failed(&LinkError::Refused("a restore writes over the tablet's documents and runs only once confirmed on its page".into()));
    }
    match app.links.backup_start_confirmed(&device, Some(name), &key, q.tablet == "other") {
        Ok(()) => (StatusCode::ACCEPTED, Json(app.links.backup_list(&device, &key))).into_response(),
        Err(e) => failed(&e),
    }
}

/// GET: a backup downloaded, as a tar.
#[derive(Deserialize)]
struct Confirmed {
    confirmed: Option<String>,
}

/// GET: a backup, once its download is confirmed (`?confirmed=token`): it holds the tablet's cloud token.
async fn backup_download(State(app): State<S>, admin: Admin, Path((device, name)): Path<(String, String)>, Query(q): Query<Confirmed>) -> Response {
    if let Err(r) = own_device(&app, &admin, &device) {
        return r;
    }
    let key = match account_key(&app, &admin) {
        Ok(k) => k,
        Err(r) => return r,
    };
    if q.confirmed.as_deref() != Some("token") {
        return failed(&LinkError::Refused("it holds the tablet's cloud token: confirm to download it".into()));
    }
    let Some(path) = app.links.backup_path(&device, &name, &key) else {
        return (StatusCode::NOT_FOUND, Json(json!({"error": "no such backup"}))).into_response();
    };
    let size = std::fs::metadata(&path).map(|m| m.len()).ok();
    let mut resp = crate::api::file_response(&path, size, "application/x-tar");
    if let Ok(v) = axum::http::HeaderValue::from_str(&format!("attachment; filename=\"tablet-{name}\"")) {
        resp.headers_mut().insert(axum::http::header::CONTENT_DISPOSITION, v);
    }
    resp
}

/// DELETE: a backup deleted.
async fn backup_delete(State(app): State<S>, admin: Admin, Path((device, name)): Path<(String, String)>) -> Response {
    if let Err(r) = own_device(&app, &admin, &device) {
        return r;
    }
    let key = match account_key(&app, &admin) {
        Ok(k) => k,
        Err(r) => return r,
    };
    match app.links.backup_delete(&device, &name, &key) {
        Ok(()) => Json(app.links.backup_list(&device, &key)).into_response(),
        Err(e) => failed(&e),
    }
}

#[derive(Deserialize)]
struct ConfSet {
    section: String,
    key: String,
    value: String,
}

#[derive(Deserialize)]
struct ConfRestore {
    copy: String,
}

/// GET: the tablet's settings without their secrets, and the copies kept before each change.
async fn conf_read(State(app): State<S>, admin: Admin, Path(device): Path<String>) -> Response {
    if let Err(r) = own_device(&app, &admin, &device) {
        return r;
    }
    match app.links.conf_read(&device).await {
        Ok(v) => Json(v).into_response(),
        Err(e) => failed(&e),
    }
}

/// PUT {section, key, value}: one setting changed; the interface restarts to read it.
async fn conf_set(State(app): State<S>, admin: Admin, Path(device): Path<String>, Json(c): Json<ConfSet>) -> Response {
    if let Err(r) = own_device(&app, &admin, &device) {
        return r;
    }
    match app.links.conf_set(&device, &c.section, &c.key, &c.value).await {
        Ok(v) => Json(v).into_response(),
        Err(e) => failed(&e),
    }
}

/// POST {copy}: the settings put back from a copy; the interface restarts to read them.
async fn conf_restore(State(app): State<S>, admin: Admin, Path(device): Path<String>, Json(c): Json<ConfRestore>) -> Response {
    if let Err(r) = own_device(&app, &admin, &device) {
        return r;
    }
    match app.links.conf_restore(&device, &c.copy).await {
        Ok(v) => Json(v).into_response(),
        Err(e) => failed(&e),
    }
}

/// What a press of an action asks, as the page or a queued run sends it.
#[derive(Debug, Clone, Default)]
pub struct Ask {
    /// The account the press is made for: its pairing code, its integrations' tokens, the cloud patches' account.
    pub uid: String,
    /// The address the tablet reaches this server at, for the cloud proxy.
    pub upstream: String,
    /// Reinstall: a file changed on the tablet by hand is replaced.
    pub replace: bool,
    /// The action's name again, as the owner confirmed it, for an action that changes the tablet's own system.
    pub confirmed: String,
    /// Repair: the client whose config.qml is written again.
    pub client: String,
    /// Install anyway, as the owner confirmed it for this action.
    pub anyway: bool,
    /// Update all: an optional piece's files are written and the interface is not restarted.
    pub later: bool,
}

/// Whether an action of the link stops or restarts the interface, so the start guard's room counts for it; an
/// unknown name counts. The package manager's tests hold each Item's `restarts` to it.
#[cfg(test)]
pub fn restarts_interface(action: &str) -> bool {
    !matches!(
        Action::from_name(action),
        Some(Action::FetchTemplates | Action::FetchFonts | Action::InstallConverter | Action::RemoveConverter | Action::InstallKeepawake | Action::RepairKeepawake | Action::RemoveKeepawake | Action::InstallTailscale | Action::RemoveTailscale | Action::RemoveTripletap)
    )
}

/// POST: one action of the link on one of the caller's tablets, on the owner's press.
async fn act(State(app): State<S>, ConnectInfo(addr): ConnectInfo<std::net::SocketAddr>, admin: Admin, headers: HeaderMap, Path((device, action)): Path<(String, String)>, Query(q): Query<ActQuery>) -> Response {
    if let Err(r) = own_device(&app, &admin, &device) {
        return r;
    }
    let ask = Ask {
        uid: admin.0.uid.clone(),
        upstream: crate::tablet::upstream(&app, &headers, addr.ip()),
        replace: q.replace,
        confirmed: q.confirmed.clone(),
        client: q.client.clone(),
        anyway: !q.anyway.is_empty() && q.anyway == action,
        later: q.later,
    };
    // in a task of its own: a page that goes away (reloaded, closed, a phone asleep) does not cut the action off
    // halfway, and it ends on the timeline either way
    let (to, id, name) = (app.clone(), device.clone(), action.clone());
    let ran = tokio::spawn(async move { run_action(&to, &id, &name, &ask).await }).await.unwrap_or_else(|e| Err(LinkError::Failed(format!("the action stopped: {e}"))));
    match ran {
        Ok(result) => Json(result).into_response(),
        Err(LinkError::Refused(e)) if e == NOT_AN_ACTION => (StatusCode::NOT_FOUND, Json(json!({"error": NOT_AN_ACTION}))).into_response(),
        Err(e) => failed(&e),
    }
}

const NOT_AN_ACTION: &str = "not an action of the link";

/// Runs one action of the link on a tablet for `ask.uid`, as a press on the page does: checked, run, audited, and on
/// a dropped link the tablet checked again once it is back. The caller has checked the device is that account's.
pub async fn run_action(app: &S, device: &str, action: &str, ask: &Ask) -> Result<Value, LinkError> {
    let Some(a) = Action::from_name(action) else {
        return Err(LinkError::Refused(NOT_AN_ACTION.into()));
    };
    if needs_confirming(a) && ask.confirmed != a.name() {
        return Err(LinkError::Refused("this changes the tablet's own system and runs only once confirmed on its page".into()));
    }
    let mut input = Input {
        templates: crate::pages::templates_dir(),
        fonts: crate::pages::fonts_dir().to_path_buf(),
        upstream: ask.upstream.clone(),
        // the cloud patches' config.qml: the address the tablet's menu entries reach this server at, as rmObsidian's
        cloud_url: app.cfg.storage_url.clone(),
        uid: ask.uid.clone(),
        replace: ask.replace,
        client: ask.client.clone(),
        anyway: ask.anyway,
        later: ask.later,
        ..Input::default()
    };
    if a == Action::Pair {
        // the code the tablet pairs with, for the account's own
        input.code = match app.st.get_user(&ask.uid) {
            Ok(user) => app.codes.new_code(&user.id),
            Err(e) => return Err(LinkError::Failed(e.to_string())),
        };
    }
    // an integration's client gets a config.qml with a new token, which works once the client is installed
    let repairs = |c: &str| a == Action::RepairConfig && ask.client == c;
    if matches!(a, Action::InstallObsidian | Action::InstallPaprika) || repairs("rmobsidian") || repairs("rmpaprika") {
        let obsidian = a == Action::InstallObsidian || repairs("rmobsidian");
        let uid = ask.uid.clone();
        let made = if obsidian { crate::obsidian::make_token(app, &uid) } else { crate::paprika::make_token(app, &uid) };
        let Some((token, config)) = made else {
            return Err(LinkError::Refused(format!("{} is not set up", if obsidian { "Obsidian" } else { "Paprika" })));
        };
        input.config = config;
        let app = app.clone();
        input.keep = Some(Keep(std::sync::Arc::new(move || {
            let kept = if obsidian { crate::obsidian::keep_token(&app, &uid, &token) } else { crate::paprika::keep_token(&app, &uid, &token) };
            kept.map_err(|e| e.to_string())
        })));
    }
    let by = |result: &str| tracing::info!(target: "audit", "tablet link: {} of device {device} by {}: {result}", a.name(), ask.uid);
    match app.links.run(device, a, &input).await {
        Ok(result) => {
            let said = match a {
                Action::FetchTemplates => {
                    let saved = result["saved"].as_array().map_or(0, Vec::len);
                    let refused = result["refused"].as_array().map_or(0, Vec::len);
                    format!("done: {saved} kept, {refused} refused")
                }
                Action::FetchFonts => format!("done: {} fonts kept, {} others left", result["saved"].as_array().map_or(0, Vec::len), result["other"]),
                Action::InstallPatches => format!("done: wrote {}", result["written"].as_array().map_or(0, Vec::len)),
                Action::Restart => "done: the interface restarted".to_string(),
                Action::Pair => format!("done: {} patches, a pairing code and the cloud proxy", result["written"].as_array().map_or(0, Vec::len)),
                Action::Reapply => "done: the cloud proxy".to_string(),
                Action::InstallConverter => format!("done: rmConverter {}", result["converter"].as_str().unwrap_or("")),
                Action::RemoveConverter => "done: rmConverter removed".to_string(),
                Action::InstallTripletap => format!("done: triple-tap {}", result["tripletap"].as_str().unwrap_or("")),
                Action::RemoveTripletap => "done: triple-tap removed".to_string(),
                Action::InstallObsidian => format!("done: rmObsidian's menu entry {}", result["obsidian"].as_str().unwrap_or("")),
                Action::InstallPaprika => format!("done: rmPaprika {}", result["paprika"].as_str().unwrap_or("")),
                Action::RepairConfig => format!("done: {}'s config.qml written again with a new token, the interface restarted", result["client"].as_str().unwrap_or("")),
                Action::UpdatesOff | Action::UpdatesOn => format!("done: automatic updates {}, the update service {}", result["autoupdate"].as_str().unwrap_or(""), result["engine"].as_str().unwrap_or("")),
                Action::StockStart => "done: the interface runs without the mods".to_string(),
                Action::SleepScreen => "done: the sleep screen set".to_string(),
                Action::SleepScreenReset => "done: the sleep screen is the tablet's own again".to_string(),
                Action::Unpair => "done: the tablet shows itself as not paired".to_string(),
                Action::InstallKeepawake => format!("done: rmKeepAwake {}", result["keepAwake"]["version"].as_str().unwrap_or("")),
                Action::RepairKeepawake => "done: rmKeepAwake repaired".to_string(),
                Action::RemoveKeepawake => "done: rmKeepAwake removed".to_string(),
                Action::InstallTailscale => format!("done: Tailscale {}", result["tailscale"]["version"].as_str().unwrap_or("")),
                Action::RemoveTailscale => "done: Tailscale removed".to_string(),
                Action::RebuildHashtable | Action::XoviDebug | Action::VellumReenable | Action::VellumUninstall | Action::VellumUninstallAll | Action::VellumInstall => format!("done: exit code {}", result["code"]),
            };
            // what Vellum has changed: the package manager reads it again
            if matches!(a, Action::VellumReenable | Action::VellumUninstall | Action::VellumUninstallAll | Action::VellumInstall) {
                let (mods, device) = (app.mods.clone(), device.to_string());
                tokio::spawn(async move {
                    let _ = mods.read(&device).await;
                });
            }

            by(&said);
            Ok(result)
        }
        Err(e) => {
            by(&e.to_string());
            if e == LinkError::Dropped {
                recheck(app.clone(), device.to_string());
            }
            Err(e)
        }
    }
}

/// After a tablet restarted in the middle of an action: Check link once it is back, so its page shows where it
/// stands. It is asked every 20 seconds for 5 minutes.
fn recheck(app: S, device: String) {
    tokio::spawn(async move {
        for _ in 0..15 {
            tokio::time::sleep(std::time::Duration::from_secs(20)).await;
            match app.links.check(&device).await {
                Ok(info) => {
                    tracing::info!(target: "audit", "tablet link: device {device} is back after a restart, software {}", info.version);
                    return;
                }
                Err(LinkError::NotLinked) => return,
                Err(_) => {}
            }
        }
        tracing::info!(target: "audit", "tablet link: device {device} did not come back within 5 minutes of a restart");
    });
}

/// Takes the link keys this server does not know off the tablet, those the tablet names at the press.
async fn other_keys_drop(State(app): State<S>, admin: Admin, Path(device): Path<String>) -> Response {
    if let Err(r) = own_device(&app, &admin, &device) {
        return r;
    }
    match app.links.drop_other_keys(&device).await {
        Ok(n) => {
            audit(&admin, "other-keys-drop", &device, &format!("{n} link keys this server does not know taken off the tablet"));
            Json(json!({"removed": n})).into_response()
        }
        Err(e) => {
            audit(&admin, "other-keys-drop", &device, &e.to_string());
            failed(&e)
        }
    }
}

async fn unlink(State(app): State<S>, admin: Admin, Path(device): Path<String>) -> Response {
    if let Err(r) = own_device(&app, &admin, &device) {
        return r;
    }
    match app.links.unlink(&device).await {
        Ok(removed) => {
            audit(&admin, "unlink", &device, if removed { "key taken off the tablet" } else { "forgotten here; the key stays on the tablet" });
            Json(json!({"removedFromTablet": removed})).into_response()
        }
        Err(e) => {
            audit(&admin, "unlink", &device, &e.to_string());
            failed(&e)
        }
    }
}

#[derive(Deserialize, Default)]
struct Forget {
    /// also unpair it here, its separate tick in the dialog
    #[serde(default)]
    unpair: bool,
}

/// Forget this tablet, for the owner's linked tablet that does not answer: the link goes here and, when asked, its
/// pairing, and nothing is sent to the tablet. Refused while the tablet answers, which is checked now
/// ([`super::Links::forget_away`]): Unlink and Unpair reach it then. What waits in the queue for it goes too, as it can
/// no longer run.
async fn forget(State(app): State<S>, admin: Admin, Path(device): Path<String>, body: Option<Json<Forget>>) -> Response {
    let req = body.map(|Json(b)| b).unwrap_or_default();
    // the link is one account's: the owner's, through link_of; another administrator is not found, as for every route
    if !super::valid_device(&device) || app.links.link_of(&device, &admin.0.uid).is_none() {
        return (StatusCode::NOT_FOUND, Json(json!({"error": "not one of your linked tablets"}))).into_response();
    }
    let uid = admin.0.uid.clone();
    let unpair = req.unpair && !unpaired(&device);
    let forgotten = app.links.forget_away(&device, || if unpair { crate::api::unpair_here(&app, &uid, &device).map(|r| r.is_some()) } else { Ok(false) }).await;
    match forgotten {
        Ok(unpaired_here) => {
            remember_gone(&device);
            let now = chrono::Utc::now();
            let mut dropped = 0;
            for e in app.queue.list(&device, now) {
                if e.state == crate::queue::State::Waiting && app.queue.cancel(&uid, &device, e.id).is_some() {
                    dropped += 1;
                }
            }
            if app.mods.unqueue(&device).is_some() {
                dropped += 1;
            }
            audit(&admin, "forget", &device, &format!("forgotten here{}, nothing sent to the tablet; {dropped} queued actions dropped", if unpaired_here { " and unpaired" } else { "" }));
            Json(json!({"forgotten": true, "unpaired": unpaired_here, "queuedDropped": dropped})).into_response()
        }
        Err(e) => {
            if e == LinkError::Answers {
                // the page shows it as answering, so it offers Unlink and Unpair again
                remember(&device, Ok(()));
            }
            audit(&admin, "forget", &device, &e.to_string());
            failed(&e)
        }
    }
}

/// A forgotten tablet's last read goes with its link.
fn remember_gone(device: &str) {
    READS.lock().remove(device);
}

#[cfg(test)]
mod tests {
    #[test]
    fn what_restarts_the_interface_is_said_and_an_unknown_action_counts() {
        assert!(super::restarts_interface("restart") && super::restarts_interface("install-patches") && super::restarts_interface("no-such-action"));
        assert!(!super::restarts_interface("fetch-templates") && !super::restarts_interface("install-converter"));
    }

    use super::*;

    /// What a link over Tailscale asks once its login is let in: the account is still an administrator and the tablet
    /// still its own, paired or a link it made for a tablet not paired yet.
    #[test]
    fn a_link_over_tailscale_looks_again_whose_the_tablet_is() {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = crate::config::Config::for_tests();
        cfg.data_dir = dir.path().to_path_buf();
        let app = crate::api::App::new(std::sync::Arc::new(cfg)).unwrap();
        for uid in ["alice", "bob"] {
            let mut user = crate::user::User::new(uid, "CHANGE_ME").unwrap();
            user.is_admin = true;
            app.st.update_user(&user).unwrap();
        }
        app.db.device_paired("alice", "tablet1", "reMarkable").unwrap();
        let new = app.links.create("alice").unwrap();
        assert!(still_yours(&app, "alice", "tablet1").is_ok() && still_yours(&app, "alice", &new).is_ok());
        assert!(still_yours(&app, "bob", "tablet1").unwrap_err().contains("no longer one of this account's"));
        assert!(still_yours(&app, "bob", &new).is_err(), "a link another account made is not bob's");
        // unpaired in another tab meanwhile
        app.db.remove_device("alice", "tablet1").unwrap();
        assert!(still_yours(&app, "alice", "tablet1").unwrap_err().contains("no longer one of this account's"));
        // no longer an administrator
        let mut alice = app.st.get_user("alice").unwrap();
        alice.is_admin = false;
        app.st.update_user(&alice).unwrap();
        assert!(still_yours(&app, "alice", &new).unwrap_err().contains("no longer an administrator"));
    }

    /// A press whose page goes away before the action ends (a reload, a closed tab): the action still ends, and
    /// says how on the tablet's timeline.
    #[tokio::test]
    async fn an_action_ends_on_the_timeline_after_its_page_went_away() {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = crate::config::Config::for_tests();
        cfg.data_dir = dir.path().to_path_buf();
        let app = crate::api::App::new(std::sync::Arc::new(cfg)).unwrap();
        let mut user = crate::user::User::new("alice", "CHANGE_ME").unwrap();
        user.is_admin = true;
        app.st.update_user(&user).unwrap();
        let device = app.links.create("alice").unwrap();
        let mut info = app.links.info(&device).unwrap();
        info.linked = true;
        app.links.save(&device, &info).unwrap();
        // a read of the tablet holds it, so the press waits before it reaches the tablet
        let held = app.links.hold_as(&device, &format!("{} the tablet", super::super::READ)).unwrap();
        let admin = Admin(crate::api::Web { uid: "alice".into(), browser_id: "b".into(), admin: true, sync15: true });
        let addr: SocketAddr = "127.0.0.1:9".parse().unwrap();
        let press = act(State(app.clone()), ConnectInfo(addr), admin, HeaderMap::new(), Path((device.clone(), "install-tailscale".into())), Query(ActQuery::default()));
        // the page goes away while the press waits; the read ends, and the action runs to its end all the same
        assert!(tokio::time::timeout(Duration::from_millis(200), press).await.is_err());
        tokio::time::sleep(Duration::from_millis(800)).await;
        drop(held);
        tokio::time::sleep(Duration::from_secs(3)).await;
        let t = app.links.timeline(&device);
        assert!(t.iter().any(|e| e.title == "Installing Tailscale started"), "{t:?}");
        assert!(t.iter().any(|e| e.title == "Installing Tailscale did not work"), "{t:?}");
    }

    /// A press refused because another action holds the tablet did nothing: no entry on the timeline.
    #[tokio::test]
    async fn a_press_refused_as_busy_writes_no_timeline_entry() {
        let dir = tempfile::tempdir().unwrap();
        let links = super::super::Links::new(dir.path());
        let device = links.create("alice").unwrap();
        let mut info = links.info(&device).unwrap();
        info.linked = true;
        links.save(&device, &info).unwrap();
        let _held = links.hold_as(&device, "another action (installing Tailscale)").unwrap();
        for _ in 0..3 {
            assert!(matches!(links.run(&device, super::super::Action::RemoveTailscale, &super::super::Input::default()).await, Err(LinkError::HeldBy(_))));
        }
        assert!(links.timeline(&device).is_empty(), "{:?}", links.timeline(&device));
    }

    /// A link over Tailscale that waits for the approval: its state says so with the approval link, a second press
    /// gives the same and starts no second login, another account finds none, and once it ends by itself the answer
    /// is the link, once.
    #[tokio::test]
    async fn a_link_over_tailscale_that_waits_says_so_and_ends_by_itself() {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = crate::config::Config::for_tests();
        cfg.data_dir = dir.path().to_path_buf();
        let app = crate::api::App::new(std::sync::Arc::new(cfg)).unwrap();
        for uid in ["alice", "bob"] {
            let mut user = crate::user::User::new(uid, "CHANGE_ME").unwrap();
            user.is_admin = true;
            app.st.update_user(&user).unwrap();
        }
        let device = app.links.create("alice").unwrap();
        let info = app.links.info(&device).unwrap();
        let (approve, approved) = tokio::sync::oneshot::channel::<()>();
        let task = tokio::spawn(async move {
            let _ = approved.await;
            Ok(LinkInfo { linked: true, ..info })
        });
        APPROVALS.lock().insert(("alice".into(), device.clone()), ("https://login.tailscale.com/a/CHANGE_ME".into(), task));
        let admin = |uid: &str| Admin(crate::api::Web { uid: uid.into(), browser_id: "b".into(), admin: true, sync15: true });
        let said = |r: Response| async move { (r.status(), serde_json::from_slice::<Value>(&axum::body::to_bytes(r.into_body(), 1 << 20).await.unwrap()).unwrap()) };
        let look = |by: &str| tailscale_state(State(app.clone()), admin(by), Path(device.clone()));
        let waiting = json!({"waiting": true, "approve": "https://login.tailscale.com/a/CHANGE_ME"});
        assert_eq!(said(look("alice").await).await, (StatusCode::OK, waiting.clone()));
        // a second press: the same approval; the address is one no login could reach
        let pressed = tailscale(State(app.clone()), admin("alice"), Path(device.clone()), Json(Probe { address: "192.0.2.1".into() })).await;
        assert_eq!(said(pressed).await, (StatusCode::ACCEPTED, waiting.clone()));
        assert_eq!(look("bob").await.status(), StatusCode::NOT_FOUND, "another account finds nothing");
        // approved: it ends by itself, and the answer is the link
        approve.send(()).unwrap();
        let until = std::time::Instant::now() + Duration::from_secs(5);
        let ended = loop {
            let (code, body) = said(look("alice").await).await;
            if body["waiting"] != true {
                break (code, body);
            }
            assert!(std::time::Instant::now() < until);
            tokio::time::sleep(Duration::from_millis(20)).await;
        };
        assert!(ended.0 == StatusCode::OK && ended.1["linked"] == true, "{:?}", ended);
        assert_eq!(look("alice").await.status(), StatusCode::NOT_FOUND, "said once");
    }

    /// Forget this tablet takes only the owner's linked tablet: another administrator is not found and nothing goes.
    /// With Unpair ticked its pairing goes too, without telling the tablet; without it the pairing stays. What waited in
    /// the queue for it goes, and its backups stay.
    #[tokio::test]
    async fn forget_takes_the_owner_s_tablet_that_does_not_answer_off_this_server() {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = crate::config::Config::for_tests();
        cfg.data_dir = dir.path().to_path_buf();
        let app = crate::api::App::new(std::sync::Arc::new(cfg)).unwrap();
        for uid in ["alice", "bob"] {
            let mut user = crate::user::User::new(uid, "CHANGE_ME").unwrap();
            user.is_admin = true;
            app.st.update_user(&user).unwrap();
        }
        // nothing answers at the tablets' address
        let gone = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap().local_addr().unwrap().to_string();
        for id in ["tablet1", "tablet2"] {
            app.db.device_paired("alice", id, "reMarkable").unwrap();
            std::fs::create_dir_all(dir.path().join("tablets").join(id).join("backups")).unwrap();
            std::fs::write(dir.path().join("tablets").join(id).join("backups/a-backup"), b"kept").unwrap();
            app.links.save(id, &LinkInfo { linked: true, address: gone.clone(), account: "alice".into(), cloud_uid: "alice".into(), ..Default::default() }).unwrap();
        }
        let now = chrono::Utc::now();
        app.queue.add("alice", "tablet1", "restart", json!({}), "back", "", now).unwrap();
        let admin = |uid: &str| Admin(crate::api::Web { uid: uid.into(), browser_id: "b".into(), admin: true, sync15: true });
        let said = |r: Response| async move { serde_json::from_slice::<Value>(&axum::body::to_bytes(r.into_body(), 1 << 16).await.unwrap()).unwrap() };
        let ask = |by: &str, id: &str, unpair: bool| forget(State(app.clone()), admin(by), Path(id.into()), Some(Json(Forget { unpair })));
        let answer = ask("bob", "tablet1", true).await;
        assert_eq!(answer.status(), StatusCode::NOT_FOUND);
        assert!(app.links.info("tablet1").is_some() && app.db.has_device("alice", "tablet1").unwrap(), "another administrator forgets nothing");
        // with Unpair ticked
        let answer = ask("alice", "tablet1", true).await;
        assert_eq!(answer.status(), StatusCode::OK);
        let body = said(answer).await;
        assert_eq!(body, json!({"forgotten": true, "unpaired": true, "queuedDropped": 1}));
        assert!(app.links.info("tablet1").is_none(), "the link is gone");
        assert!(!app.db.has_device("alice", "tablet1").unwrap() && app.st.get_user("alice").unwrap().revoked_devices.contains_key("tablet1"), "unpaired: its tokens no longer work");
        assert!(app.queue.list("tablet1", now).iter().all(|e| e.state != crate::queue::State::Waiting), "nothing waits for it");
        assert!(dir.path().join("tablets/tablet1/backups").is_dir(), "its backups stay");
        assert_eq!(ask("alice", "tablet1", true).await.status(), StatusCode::NOT_FOUND, "once forgotten it is not found");
        // without Unpair, the pairing stays
        let body = said(ask("alice", "tablet2", false).await).await;
        assert_eq!(body, json!({"forgotten": true, "unpaired": false, "queuedDropped": 0}));
        assert!(app.links.info("tablet2").is_none() && app.db.has_device("alice", "tablet2").unwrap(), "only the link went");
        assert!(!app.st.get_user("alice").unwrap().revoked_devices.contains_key("tablet2"));
    }

    /// Each upload route to a tablet holds its own cap, and refuses at once a body whose stated length is over it: a
    /// route's body limit would not hold a handler that streams the raw body.
    #[tokio::test]
    async fn each_upload_route_to_a_tablet_holds_its_cap() {
        use std::pin::Pin;
        use std::task::{Context, Poll};
        use tower::ServiceExt;
        /// A body that states a length and holds one byte.
        struct Stated(u64, bool);
        impl http_body::Body for Stated {
            type Data = axum::body::Bytes;
            type Error = std::convert::Infallible;
            fn poll_frame(mut self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Option<Result<http_body::Frame<Self::Data>, Self::Error>>> {
                if self.1 {
                    return Poll::Ready(None);
                }
                self.1 = true;
                Poll::Ready(Some(Ok(http_body::Frame::data(axum::body::Bytes::from_static(b"x")))))
            }
            fn size_hint(&self) -> http_body::SizeHint {
                http_body::SizeHint::with_exact(self.0)
            }
        }
        let (_dir, st) = crate::storage::testutil::storage();
        let app = crate::api::App::new(st.cfg.clone()).unwrap();
        app.st.update_user(&crate::user::User { is_admin: true, ..crate::user::User::new("admin", "CHANGE_ME").unwrap() }).unwrap();
        let device = "00000000-0000-4000-8000-000000000001";
        app.db.device_paired("admin", device, "reMarkable").unwrap();
        std::fs::create_dir_all(app.links.folder(device)).unwrap();
        app.links.save(device, &LinkInfo { linked: true, board: "reMarkable Chiappa".into(), version: "3.20.0.1".into(), ..LinkInfo::default() }).unwrap();
        let claims = crate::auth::WebUserClaims {
            user_id: "admin".into(),
            roles: vec![crate::auth::ADMIN_ROLE.into()],
            aud: crate::auth::Audience::Many(vec![crate::auth::WEB_USAGE.into()]),
            exp: chrono::Utc::now().timestamp() + 3600,
            ..Default::default()
        };
        let token = crate::auth::sign(&claims, &app.cfg.jwt_secret_key).unwrap();
        let send = |method: &str, uri: &str, length: u64| {
            let request = axum::http::Request::builder().method(method).uri(uri).header("authorization", format!("Bearer {token}")).body(axum::body::Body::new(Stated(length, false))).unwrap();
            routes().with_state(app.clone()).oneshot(request)
        };
        let routes_and_caps = [
            ("PUT", format!("/ui/api/tablets/{device}/files?path=/home/root/x.pdf"), super::super::files::LARGEST_FILE, "a file sent to the tablet is at most 512 MB"),
            ("PUT", format!("/ui/api/tablets/{device}/os/image?name=remarkable-production-image-3.30.0.1-chiappa-public.swu&confirmed=os-install"), super::super::os::LARGEST_IMAGE, "an OS image is at most 2048 MB"),
            ("POST", format!("/ui/api/tablets/{device}/backups/upload?file=tablet-x.tar"), super::super::backup::BACKUP_UPLOAD_MAX, "a backup is at most 64 GB, more than a reMarkable holds"),
        ];
        for (method, uri, cap, said) in &routes_and_caps {
            let r = send(method, uri, cap + 1).await.unwrap();
            assert_eq!(r.status(), StatusCode::PAYLOAD_TOO_LARGE, "{uri}");
            let body = axum::body::to_bytes(r.into_body(), usize::MAX).await.unwrap();
            assert_eq!(serde_json::from_slice::<Value>(&body).unwrap()["error"], *said, "{uri}");
        }
        // at its cap a file and a backup are taken in, and refused afterwards for what they are
        for (method, uri, cap, _) in [&routes_and_caps[0], &routes_and_caps[2]] {
            assert_ne!(send(method, uri, *cap).await.unwrap().status(), StatusCode::PAYLOAD_TOO_LARGE, "{uri}");
        }
    }

    /// A request dropped while its body comes in (a closed page, an HTTP/2 stream reset: the server drops the handler)
    /// leaves no transfer file behind, on each upload route to a tablet.
    #[tokio::test]
    async fn an_upload_dropped_midway_leaves_no_transfer_file() {
        use std::pin::Pin;
        use std::task::{Context, Poll};
        use tower::ServiceExt;
        /// A body that sends one chunk and then waits for ever.
        struct Stalls(bool);
        impl http_body::Body for Stalls {
            type Data = axum::body::Bytes;
            type Error = std::convert::Infallible;
            fn poll_frame(mut self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Option<Result<http_body::Frame<Self::Data>, Self::Error>>> {
                if self.0 {
                    return Poll::Pending;
                }
                self.0 = true;
                Poll::Ready(Some(Ok(http_body::Frame::data(axum::body::Bytes::from(vec![7u8; 1 << 16])))))
            }
        }
        let (_dir, st) = crate::storage::testutil::storage();
        let app = crate::api::App::new(st.cfg.clone()).unwrap();
        app.st.update_user(&crate::user::User { is_admin: true, ..crate::user::User::new("admin", "CHANGE_ME").unwrap() }).unwrap();
        let device = "00000000-0000-4000-8000-000000000001";
        app.db.device_paired("admin", device, "reMarkable").unwrap();
        std::fs::create_dir_all(app.links.folder(device)).unwrap();
        app.links.save(device, &LinkInfo { linked: true, board: "reMarkable Chiappa".into(), version: "3.20.0.1".into(), ..LinkInfo::default() }).unwrap();
        let claims = crate::auth::WebUserClaims {
            user_id: "admin".into(),
            roles: vec![crate::auth::ADMIN_ROLE.into()],
            aud: crate::auth::Audience::Many(vec![crate::auth::WEB_USAGE.into()]),
            exp: chrono::Utc::now().timestamp() + 3600,
            ..Default::default()
        };
        let token = crate::auth::sign(&claims, &app.cfg.jwt_secret_key).unwrap();
        let transfers = || {
            std::fs::read_dir(app.links.folder(device)).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with(".transfer-")).count()
        };
        for (method, uri) in [
            ("PUT", format!("/ui/api/tablets/{device}/files?path=/home/root/x.pdf")),
            ("PUT", format!("/ui/api/tablets/{device}/os/image?name=remarkable-production-image-3.30.0.1-chiappa-public.swu&confirmed=os-install")),
            ("POST", format!("/ui/api/tablets/{device}/backups/upload?file=tablet-x.tar")),
        ] {
            let request = axum::http::Request::builder().method(method).uri(&uri).header("authorization", format!("Bearer {token}")).body(axum::body::Body::new(Stalls(false))).unwrap();
            let mut call = Box::pin(routes().with_state(app.clone()).oneshot(request));
            // the request is driven until its transfer file shows, however busy the machine: the body never ends, so
            // the call must still be receiving all the while
            let started = std::time::Instant::now();
            while transfers() == 0 {
                assert!(tokio::time::timeout(Duration::from_millis(50), &mut call).await.is_err(), "{uri}: still receiving");
                assert!(started.elapsed() < Duration::from_secs(30), "{uri}: the transfer file is there while it comes");
            }
            assert_eq!(transfers(), 1, "{uri}: one transfer file while it comes");
            drop(call);
            assert_eq!(transfers(), 0, "{uri}: dropped, nothing is left");
        }
    }

    /// The administrator's uploads to a tablet (a backup, a file, an OS image) stop at their cap and at the floor of
    /// free disk space, with a reason the page shows.
    #[tokio::test]
    async fn an_upload_to_a_tablet_stops_at_its_cap_and_the_floor() {
        let (_dir, st) = crate::storage::testutil::storage();
        let app = crate::api::App::new(st.cfg.clone()).unwrap();
        let path = app.st.temp_path("t").unwrap();
        let mut file = tokio::fs::File::create(&path).await.unwrap();
        let error = |r: Response| async move {
            let status = r.status();
            let body = axum::body::to_bytes(r.into_body(), usize::MAX).await.unwrap();
            (status, serde_json::from_slice::<Value>(&body).unwrap()["error"].as_str().unwrap().to_string())
        };
        let body = |n: usize| axum::body::Body::from(vec![7u8; n]);
        // under the cap: kept whole
        receive_capped(&app, body(3 << 20), &mut file, 4 << 20, &backup_too_large()).await.unwrap();
        assert_eq!(std::fs::metadata(&path).unwrap().len(), 3 << 20);
        // over it: 413, with the cap said
        let r = receive_capped(&app, body(5 << 20), &mut file, 4 << 20, &backup_too_large()).await.unwrap_err();
        assert_eq!(error(r).await, (StatusCode::PAYLOAD_TOO_LARGE, "a backup is at most 64 GB, more than a reMarkable holds".to_string()));
        // the disk below its floor: 507 for any of them, a file put with no cap of its own included
        *app.st.fake_free.lock() = Some(10 << 20);
        for cap in [super::super::backup::BACKUP_UPLOAD_MAX, u64::MAX, crate::storage::max_upload()] {
            let r = receive_capped(&app, body(1), &mut file, cap, "").await.unwrap_err();
            assert_eq!(error(r).await, (StatusCode::INSUFFICIENT_STORAGE, "the server's disk has less than 1024 MB free".to_string()));
        }
    }

    #[test]
    fn a_clients_config_is_checked_against_the_token_this_server_keeps() {
        let sum = |c: char| c.to_string().repeat(64);
        let mut i = LinkInfo { cloud_token: sum('a'), ..LinkInfo::default() };
        let at = |url: &str, s: String| super::super::ClientConfig { url: url.into(), sum: s };
        i.configs.insert("homecloud".into(), at("https://cloud.example.com", sum('a')));
        i.configs.insert("rmobsidian".into(), at("https://cloud.example.com/obsidian", sum('b')));
        i.configs.insert("rmpaprika".into(), at("https://cloud.example.com/paprika", sum('c')));
        let states = |i: &LinkInfo, p: Option<String>| {
            let v = config_states(i, "https://cloud.example.com/", Some(sum('b')), p);
            ["homecloud", "rmobsidian", "rmpaprika"].map(|c| v[c]["state"].as_str().unwrap_or("").to_string())
        };
        assert_eq!(states(&i, Some(sum('c'))), ["ok", "ok", "ok"]);
        // the token was made anew here (a new token, a reconnect) and the tablet still has the one before
        assert_eq!(states(&i, Some(sum('d')))[2], "refused");
        assert_eq!(states(&i, None)[2], "refused", "Paprika no longer set up here");
        // a file with another address
        i.configs.get_mut("rmobsidian").unwrap().url = "https://old.example.com/obsidian".into();
        assert_eq!(states(&i, Some(sum('c')))[1], "address");
        // the right file, yet the client's requests are refused again and again: the interface holds an old token
        for _ in 0..3 {
            super::super::note_refused("rmpaprika");
        }
        assert_eq!(states(&i, Some(sum('c')))[2], "lately");
        super::super::forget_refused("rmpaprika");
        // a file without a token
        i.configs.get_mut("homecloud").unwrap().sum.clear();
        assert_eq!(states(&i, Some(sum('c')))[0], "refused");
    }

    #[test]
    fn the_page_is_told_when_the_tablets_software_moved_on() {
        let mut i = LinkInfo { linked: true, version: "3.29.1.0".into(), templates_software: "3.29.1.0".into(), dispatcher: CURRENT_DISPATCHER, ..LinkInfo::default() };
        let v = info_json("RM03B0000000000", &i);
        assert_eq!((v["fits"].as_bool(), v["templatesStale"].as_bool(), v["fontsStale"].as_bool(), v["patchesFor"].as_str()), (Some(true), Some(false), Some(false), Some("3.29")));
        i.version = "3.29.2.0".into();
        let v = info_json("RM03B0000000000", &i);
        assert_eq!((v["fits"].as_bool(), v["templatesStale"].as_bool(), v["fontsStale"].as_bool()), (Some(true), Some(true), Some(false)), "fonts never fetched are not stale");
        i.version = "3.30.0.1".into();
        assert_eq!(info_json("RM03B0000000000", &i)["fits"].as_bool(), Some(false), "the patches are not for this software");
        assert_eq!((v["templatesFetched"].as_bool(), v["fontsFetched"].as_bool()), (Some(true), Some(false)));
    }

    #[test]
    fn only_a_trusted_proxy_says_the_page_came_over_https() {
        let mut cfg = crate::config::Config::for_tests();
        let mut headers = HeaderMap::new();
        headers.insert("x-forwarded-proto", "https".parse().unwrap());
        let proxy: SocketAddr = "192.0.2.10:40000".parse().unwrap();
        let other: SocketAddr = "198.51.100.7:40000".parse().unwrap();
        assert!(!forwarded_https(&cfg, &proxy, &headers), "no proxy trusted");
        cfg.trust_proxy = true;
        assert!(!forwarded_https(&cfg, &proxy, &headers), "trust on, but this proxy is not listed");
        cfg.trusted_proxies = vec![("192.0.2.0".parse().unwrap(), 24)];
        assert!(forwarded_https(&cfg, &proxy, &headers));
        assert!(!forwarded_https(&cfg, &other, &headers), "a client that sends the header itself");
        headers.insert("x-forwarded-proto", "http".parse().unwrap());
        assert!(!forwarded_https(&cfg, &proxy, &headers));
    }

    #[test]
    fn only_the_system_switches_ask_to_be_confirmed_again() {
        assert!(needs_confirming(Action::UpdatesOff) && needs_confirming(Action::UpdatesOn));
        assert!(!needs_confirming(Action::Restart) && !needs_confirming(Action::FetchTemplates));
    }

    #[test]
    fn the_pages_reads_leave_a_quiet_tablet_alone_for_longer() {
        let gaps: Vec<u64> = (0..7).map(|n| quiet_gap(n).as_secs()).collect();
        assert_eq!(gaps, [20, 40, 80, 160, 300, 300, 300]);
        assert_eq!((reach(&LinkError::Unreachable), reach(&LinkError::KeyRefused), reach(&LinkError::HostKeyChanged), reach(&LinkError::Busy)), ("unreachable", "relink", "changed", "busy"));
        let d = "RM03B0000000001";
        assert_eq!(last_reach(d), Value::Null, "before any read the state is not known");
        assert!(remember(d, Ok(())), "the first read is a change");
        assert!(!remember(d, Ok(())), "the same state again is not");
        assert!(remember(d, Err(&LinkError::Unreachable)) && !remember(d, Err(&LinkError::Unreachable)));
        assert_eq!((last_reach(d), READS.lock()[d].failures), (json!("unreachable"), 2));
        assert!(remember(d, Ok(())));
        assert_eq!((last_reach(d), READS.lock()[d].failures), (json!("ok"), 0), "an answer starts the count again");
    }
}
