//! The queue's routes, and the server as the queue runs through it ([`AppBackend`]).

use super::{plan, Backend, BoxFuture, Entry, Known, Outcome, Ready};
use crate::api::{Admin, App, S};
use axum::extract::{ConnectInfo, Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use chrono::Utc;
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::{Arc, Weak};

pub fn routes() -> Router<S> {
    Router::new()
        .route("/ui/api/tablets/{device}/queue", get(list).post(add))
        .route("/ui/api/tablets/{device}/queue/{id}", delete(cancel))
        .route("/ui/api/tablets/{device}/update-plan", get(update_plan))
        .route("/ui/api/tablets/{device}/update-plan/{plan}/run", post(update_run))
}

/// The tablet link's actions the queue takes, with their words, whether they start the interface again, and whether
/// they run only once confirmed by name. Pair, the sleep screen, xovi's debug, Unpair and removing Tailscale (which
/// cuts the way in over the tailnet, as Unlink does) are pressed on the page only.
const LINK_ACTIONS: &[(&str, &str, bool, bool)] = &[
    ("restart", "Restart the interface", true, false),
    ("reapply", "Reconnect", true, false),
    ("install-patches", "Install the cloud patches", true, false),
    ("install-tripletap", "Install triple-tap", true, false),
    ("remove-tripletap", "Remove triple-tap", false, false),
    ("install-obsidian", "Install the Obsidian menu entry", true, false),
    ("install-paprika", "Install rmPaprika", true, false),
    ("repair-config", "Repair a client's settings", true, false),
    ("install-converter", "Install Convert", true, false),
    ("remove-converter", "Remove Convert", true, false),
    ("rebuild-hashtable", "Rebuild the hash table", true, false),
    ("fetch-templates", "Copy the page templates", false, false),
    ("fetch-fonts", "Copy the fonts", false, false),
    ("sleep-screen-reset", "Put the sleep screen back", false, false),
    ("updates-off", "Turn automatic updates off", false, true),
    ("updates-on", "Turn automatic updates on", false, true),
    ("vellum-reenable", "Re-enable the system partition mods", true, false),
    ("vellum-uninstall", "Uninstall Vellum", true, true),
    ("vellum-uninstall-all", "Uninstall Vellum and its mods", true, true),
    ("vellum-install", "Install Vellum", false, true),
    ("install-tailscale", "Install Tailscale", false, false),
];

/// Whether `by` may still run an action on `device`: an administrator, and the tablet paired to them and linked.
/// The package manager's own queue asks the same.
pub fn gate(app: &App, by: &str, device: &str) -> Option<String> {
    if !app.st.get_user(by).is_ok_and(|u| u.is_admin) {
        return Some("the account that asked is no longer an administrator".into());
    }
    let paired = app.db.devices(by).unwrap_or_default().iter().any(|d| d["id"].as_str() == Some(device));
    if !paired || crate::link::unpaired(device) || !app.links.link_of(device, by).is_some_and(|i| i.linked) {
        return Some("the tablet is no longer paired and linked to that account".into());
    }
    None
}

/// The server as the queue runs through it. It holds the app weakly: the app holds the queue.
pub struct AppBackend(pub Weak<App>);

impl AppBackend {
    fn app(&self) -> Option<Arc<App>> {
        self.0.upgrade()
    }
}

/// A package action's verb, names and the packages its dialog showed, from `mods:<verb>`, `args.names` and
/// `args.expect`: every package of the plan the owner confirmed, which the run keeps to.
fn mods_action(action: &str, args: &Value) -> Option<(&'static str, String, Vec<String>)> {
    let verb = match action.strip_prefix("mods:")? {
        "add" => "add",
        "remove" => "remove",
        "upgrade" => "upgrade",
        _ => return None,
    };
    let names: Vec<&str> = args["names"].as_array()?.iter().map(|n| n.as_str()).collect::<Option<_>>()?;
    let joined = names.join(",");
    crate::mods::Manager::names(verb, &joined).ok()?;
    let expect: Vec<String> = args["expect"].as_array()?.iter().map(|n| n.as_str().map(str::to_string)).collect::<Option<_>>()?;
    if expect.is_empty() || expect.len() > EXPECT_MOST || !expect.iter().all(|n| crate::mods::valid_name(n)) {
        return None;
    }
    Some((verb, joined, expect))
}

/// The most packages a queued package action's dialog may have shown.
const EXPECT_MOST: usize = 64;

/// The packages a fresh plan would change that the confirmed dialog did not show: its steps, and what Vellum takes away
/// by itself as leftover dependencies.
fn beyond(expect: &[String], plan: &crate::mods::resolve::Plan) -> Vec<String> {
    plan.steps.iter().map(|s| &s.name).chain(plan.also.iter()).filter(|n| !expect.contains(n)).cloned().collect()
}

impl Backend for AppBackend {
    fn known(&self, action: &str, args: &Value) -> Option<Known> {
        if let Some((verb, names, _)) = mods_action(action, args) {
            let words = match verb {
                "add" => "Install",
                "remove" => "Remove",
                _ => "Update",
            };
            let names = if names == "all" { "all mods".to_string() } else { names.replace(',', ", ") };
            // as the press and the package manager's own queue: only with the verb confirmed
            return Some(Known { label: format!("{words} {names}"), restarts: true, confirm: true });
        }
        let (_, label, restarts, confirm) = LINK_ACTIONS.iter().find(|a| a.0 == action)?;
        if action == "repair-config" && !matches!(args["client"].as_str(), Some("rmobsidian" | "rmpaprika")) {
            return None;
        }
        Some(Known { label: label.to_string(), restarts: *restarts, confirm: *confirm })
    }

    fn gate(&self, by: &str, device: &str) -> Option<String> {
        match self.app() {
            Some(app) => gate(&app, by, device),
            None => Some("the server is stopping".into()),
        }
    }

    fn ready<'a>(&'a self, device: &'a str) -> BoxFuture<'a, Ready> {
        Box::pin(async move {
            let Some(app) = self.app() else { return Ready::default() };
            // the link's quiet read of the tablet, kept 20 seconds
            let r = app.links.ready_kept(device).await;
            let busy = app.links.running(device).or_else(|| (r.reach == "busy").then(|| "another action on the tablet".to_string()));
            Ready { reachable: r.reach == "ok", busy, battery: r.battery, restarts_ok_at: r.next_ok_at() }
        })
    }

    fn run<'a>(&'a self, e: &'a Entry) -> BoxFuture<'a, Outcome> {
        Box::pin(async move {
            let Some(app) = self.app() else { return Outcome::NotNow("the server is stopping".into()) };
            if let Some((verb, names, expect)) = mods_action(&e.action, &e.args) {
                // the tablet may have changed since the dialog: plan again, and run only what that dialog showed
                match app.mods.plan(&e.device, verb, &names).await {
                    Ok((p, _)) if !p.problems.is_empty() => return Outcome::Failed(p.problems.join("; ")),
                    Ok((p, _)) => {
                        let more = beyond(&expect, &p);
                        if !more.is_empty() {
                            return Outcome::Failed(format!("the tablet changed since this was asked: ask again (it would also change {})", more.join(", ")));
                        }
                    }
                    Err(err) if err.starts_with("another package action runs") => return Outcome::NotNow(err),
                    Err(err) => return Outcome::Failed(err),
                }
                return match app.mods.act(&e.device, verb, &names).await {
                    Ok(r) if r.get("held").is_some() => Outcome::NotNow(r["error"].as_str().unwrap_or("the tablet held it back").to_string()),
                    Ok(r) if r["ok"] == true => Outcome::Done(format!("{} done.", e.label)),
                    Ok(r) => Outcome::Failed(r["error"].as_str().unwrap_or("Vellum failed").to_string()),
                    Err(err) if err.starts_with("another package action runs") => Outcome::NotNow(err),
                    Err(err) => Outcome::Failed(err),
                };
            }
            run_link(&app, e).await
        })
    }
}

/// A link action, through the same function as a press on the page: the link checks the tablet and the account again.
async fn run_link(app: &S, e: &Entry) -> Outcome {
    let ask = ask(e.by.clone(), e.upstream.clone(), &e.args);
    match crate::link::api::run_action(app, &e.device, &e.action, &ask).await {
        Ok(_) => Outcome::Done(format!("{} done.", e.label)),
        Err(err) if not_now(&err) => Outcome::NotNow(err.to_string()),
        Err(err) => Outcome::Failed(err.to_string()),
    }
}

/// A press of a link action as the queue makes it: confirmed where its entry was, never Install anyway, now.
fn ask(uid: String, upstream: String, args: &Value) -> crate::link::api::Ask {
    crate::link::api::Ask {
        uid,
        upstream,
        replace: args["replace"] == true,
        confirmed: args["confirmed"].as_str().unwrap_or_default().to_string(),
        client: args["client"].as_str().unwrap_or_default().to_string(),
        anyway: false,
        later: false,
    }
}

/// The link's answers that mean "not now": the tablet away or held by something else.
fn not_now(e: &crate::link::LinkError) -> bool {
    use crate::link::LinkError::*;
    matches!(e, Unreachable | Busy | HeldBy(_) | Locked)
}

/// The administrator's own linked tablet, or the answer that refuses it.
fn own(app: &App, admin: &Admin, device: &str) -> Result<(), Response> {
    let devices = app.db.devices(&admin.0.uid).unwrap_or_default();
    let mine = devices.iter().any(|d| d["id"].as_str() == Some(device));
    if !crate::link::valid_device(device) || !mine || !app.links.link_of(device, &admin.0.uid).is_some_and(|i| i.linked) {
        return Err((StatusCode::NOT_FOUND, Json(json!({"error": "not one of your linked tablets"}))).into_response());
    }
    Ok(())
}

#[derive(Deserialize)]
struct AddRequest {
    action: String,
    #[serde(default)]
    args: Value,
    when: String,
}

/// POST: queues an action; answers `{id, runAt}`.
async fn add(State(app): State<S>, ConnectInfo(addr): ConnectInfo<std::net::SocketAddr>, admin: Admin, headers: HeaderMap, Path(device): Path<String>, Json(req): Json<AddRequest>) -> Response {
    if let Err(r) = own(&app, &admin, &device) {
        return r;
    }
    let args = if req.args.is_null() { json!({}) } else { req.args };
    if !args.is_object() || args.to_string().len() > 4096 {
        return (StatusCode::BAD_REQUEST, Json(json!({"error": "args is a small object"}))).into_response();
    }
    let upstream = crate::tablet::upstream(&app, &headers, addr.ip());
    match app.queue.add(&admin.0.uid, &device, &req.action, args, &req.when, &upstream, Utc::now()) {
        Ok(e) => {
            // looked at now, not only at the next tick
            let q = app.queue.clone();
            tokio::spawn(async move { q.tick(Utc::now()).await });
            Json(json!({"id": e.id, "runAt": e.run_at})).into_response()
        }
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({"error": e}))).into_response(),
    }
}

/// GET: the tablet's entries.
async fn list(State(app): State<S>, admin: Admin, Path(device): Path<String>) -> Response {
    if let Err(r) = own(&app, &admin, &device) {
        return r;
    }
    Json(app.queue.json(&device, Utc::now())).into_response()
}

/// DELETE: cancels an entry; answers whether it was running (it then finishes, and nothing comes after it).
async fn cancel(State(app): State<S>, admin: Admin, Path((device, id)): Path<(String, u64)>) -> Response {
    if let Err(r) = own(&app, &admin, &device) {
        return r;
    }
    match app.queue.cancel(&admin.0.uid, &device, id) {
        Some(running) => Json(json!({"cancelled": true, "running": running})).into_response(),
        None => (StatusCode::NOT_FOUND, Json(json!({"error": "no such waiting action"}))).into_response(),
    }
}

/// Vellum's upgrades of a tablet, each a package with its versions, when Vellum is there; a plan with problems is
/// left out and its problems go in `notes`.
async fn upgrades(app: &App, device: &str, notes: &mut Vec<String>) -> Vec<Value> {
    if !app.mods.tablet(device).is_some_and(|s| s.present) {
        return Vec::new();
    }
    match app.mods.plan(device, "upgrade", "all").await {
        Ok((p, _)) if p.problems.is_empty() => p.steps.iter().filter(|s| s.verb != "auto").map(|s| json!({"verb": s.verb, "name": s.name, "from": s.from, "to": s.to})).collect(),
        Ok((p, _)) => {
            if !p.steps.is_empty() {
                notes.extend(p.problems.iter().map(|e| format!("Vellum's packages are not updated: {e}")));
            }
            Vec::new()
        }
        Err(e) => {
            notes.push(format!("Vellum's packages could not be planned: {e}"));
            Vec::new()
        }
    }
}

/// The update plan of a tablet, from what the server knows of it and a fresh read of Vellum's packages.
async fn make_plan(app: &App, device: &str) -> plan::Plan {
    let mut notes = Vec::new();
    let mods = upgrades(app, device, &mut notes).await;
    // this server's extras with an update
    let pieces = app.links.info(device).map(|i| crate::link::pieces::states(&i.installed, i.dispatcher)).unwrap_or_default();
    let extras = crate::mods::items::ITEMS
        .iter()
        .filter(|it| crate::mods::items::state(&pieces, it) == "update")
        .map(|it| {
            let p = pieces.get(it.piece);
            plan::Extra { action: it.install, title: it.title, from: p.map(|p| p.installed.clone()).unwrap_or_default(), to: p.map(|p| p.pinned.clone()).unwrap_or_default() }
        })
        .collect();
    // the newest software the tablet can install, with what it would break
    let running = app.links.info(device).map(|i| i.version).unwrap_or_default();
    let mut software = None;
    let mut breaks = Vec::new();
    match app.links.os_images(device).await {
        Ok(list) => {
            let newest = list["images"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|i| i["older"] != true && i["version"].as_str().is_some_and(|v| v != running))
                .filter_map(|i| Some((i["version"].as_str()?.to_string(), i["size"].as_u64().unwrap_or(0))))
                .max_by(|a, b| crate::mods::version::compare(&a.0, &b.0));
            if let Some((v, size)) = newest {
                if running.is_empty() || crate::mods::version::compare(&v, &running).is_gt() {
                    breaks = app.mods.os_breaks(device, &v).await.unwrap_or_default();
                    software = Some((running.clone(), v, size));
                }
            }
        }
        Err(e) => notes.push(format!("The software versions could not be read: {e}")),
    }
    plan::plan_for(mods, extras, software, breaks, notes)
}

/// GET: what the tablet can update, and the run of it the caller started, if any.
async fn update_plan(State(app): State<S>, admin: Admin, Path(device): Path<String>) -> Response {
    if let Err(r) = own(&app, &admin, &device) {
        return r;
    }
    let p = make_plan(&app, &device).await;
    Json(json!({"plan": p, "run": app.update_runs.of(&device, &admin.0.uid)})).into_response()
}

/// POST: runs the plan named, when it is still exactly what the tablet can update; the software step is left to
/// its own press.
async fn update_run(State(app): State<S>, ConnectInfo(addr): ConnectInfo<std::net::SocketAddr>, admin: Admin, headers: HeaderMap, Path((device, id)): Path<(String, String)>) -> Response {
    if let Err(r) = own(&app, &admin, &device) {
        return r;
    }
    let p = make_plan(&app, &device).await;
    if p.id != id {
        return (StatusCode::CONFLICT, Json(json!({"error": "what the tablet can update changed: look at the plan again", "plan": p}))).into_response();
    }
    if !p.steps.iter().any(|s| !s.own_press) {
        return (StatusCode::BAD_REQUEST, Json(json!({"error": "nothing in the plan runs here"}))).into_response();
    }
    if let Err(e) = app.update_runs.start(&device, &admin.0.uid, &p) {
        return (StatusCode::CONFLICT, Json(json!({"error": e}))).into_response();
    }
    tracing::info!(target: "audit", "tablet update plan of device {device} by {}: started ({} steps)", admin.0.uid, p.steps.len());
    let steps = AppSteps { app: app.clone(), device: device.clone(), by: admin.0.uid.clone(), upstream: crate::tablet::upstream(&app, &headers, addr.ip()) };
    let runs = app.update_runs.clone();
    tokio::spawn(async move { plan::run(&runs, &steps.device.clone(), &p, &steps).await });
    (StatusCode::ACCEPTED, Json(json!({"run": app.update_runs.of(&device, &admin.0.uid)}))).into_response()
}

/// The server as a plan's steps run through it: the same actions and checks as a press.
struct AppSteps {
    app: S,
    device: String,
    by: String,
    upstream: String,
}

impl plan::Steps for AppSteps {
    fn may(&self) -> Option<String> {
        gate(&self.app, &self.by, &self.device)
    }

    async fn backup(&self) -> Result<String, String> {
        let key = self.app.db.account_key(&self.by).map_err(|e| format!("cannot read the account: {e}"))?;
        self.app.links.backup_start(&self.device, None, &key).map_err(|e| e.to_string())?;
        // waited for: a failed backup stops the run
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(2)).await;
            let job = self.app.links.jobs.lock().unwrap().get(&self.device).map(|j| (j.kind, j.ended.clone(), j.error.clone()));
            match job {
                Some(("backup", ended, _)) if ended.is_empty() => continue,
                Some(("backup", ended, error)) if ended == "failed" => return Err(format!("the backup failed: {error}")),
                Some(("backup", _, _)) => return Ok("Backed up.".into()),
                _ => return Err("the backup was replaced by another job".into()),
            }
        }
    }

    async fn mods(&self, packages: &[Value]) -> Result<String, String> {
        // the backup before it takes minutes and Vellum's list may be read again meanwhile: the one confirmation
        // covers exactly the packages and versions it showed
        if upgrades(&self.app, &self.device, &mut Vec::new()).await != packages {
            return Err("what can be updated changed: look at the plan again".into());
        }
        let r = self.app.mods.act(&self.device, "upgrade", "all").await?;
        if r["ok"] == true {
            Ok("Updated.".into())
        } else {
            Err(r["error"].as_str().unwrap_or("Vellum did not update them").to_string())
        }
    }

    async fn extra(&self, action: &'static str, later: bool) -> Result<String, String> {
        let a = crate::link::api::Ask { later, ..ask(self.by.clone(), self.upstream.clone(), &json!({})) };
        crate::link::api::run_action(&self.app, &self.device, action, &a).await.map(|_| "Updated.".to_string()).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod link_tests {
    use super::*;
    use crate::link::LinkError;

    #[test]
    fn a_waiting_link_action_presses_as_its_entry_said_and_never_anyway() {
        let a = ask("admin".into(), "up".into(), &json!({"replace": true, "confirmed": "restart", "client": "rmpaprika", "anyway": true}));
        assert_eq!((a.uid.as_str(), a.upstream.as_str(), a.replace, a.confirmed.as_str(), a.client.as_str()), ("admin", "up", true, "restart", "rmpaprika"));
        assert!(!a.anyway && !a.later);
    }

    #[test]
    fn a_package_action_waits_only_once_its_verb_is_confirmed() {
        let b = AppBackend(std::sync::Weak::new());
        for action in ["mods:add", "mods:remove", "mods:upgrade"] {
            assert!(b.known(action, &json!({"names": ["appload"], "expect": ["appload"]})).is_some_and(|k| k.confirm), "{action}");
        }
    }

    #[test]
    fn a_package_action_is_queued_only_with_what_its_dialog_showed() {
        let b = AppBackend(std::sync::Weak::new());
        for args in [json!({"names": ["xovi"]}), json!({"names": ["xovi"], "expect": []}), json!({"names": ["xovi"], "expect": ["../etc"]}), json!({"names": ["xovi"], "expect": "xovi"})] {
            assert!(b.known("mods:remove", &args).is_none(), "{args}");
        }
    }

    #[test]
    fn a_fresh_plan_that_changes_more_than_was_shown_does_not_run() {
        use crate::mods::resolve::{Plan, Step};
        let step = |verb, name: &str| Step { verb, name: name.into(), from: String::new(), to: String::new(), why: String::new() };
        let plan = |steps: Vec<Step>, also: &[&str]| Plan { steps, also: also.iter().map(|a| a.to_string()).collect(), ..Plan::default() };
        let shown = vec!["xovi".to_string()];
        assert!(beyond(&shown, &plan(vec![step("remove", "xovi")], &[])).is_empty(), "the same plan runs");
        assert_eq!(beyond(&shown, &plan(vec![step("remove", "xovi"), step("remove", "appload")], &[])), ["appload"], "a mod that came to need it since is not removed unseen");
        assert_eq!(beyond(&["tailscale".to_string()], &plan(vec![step("upgrade", "tailscale"), step("auto", "xovi-extensions")], &[])), ["xovi-extensions"], "nor a new dependency added unseen");
        let leftover = plan(vec![step("remove", "appload")], &["qt-resource-rebuilder"]);
        assert_eq!(beyond(&["appload".to_string()], &leftover), ["qt-resource-rebuilder"], "nor a leftover dependency Vellum takes away unseen");
        assert!(beyond(&["appload".to_string(), "qt-resource-rebuilder".to_string()], &leftover).is_empty(), "a leftover the dialog showed runs");
    }

    #[test]
    fn the_press_only_actions_are_not_queue_actions() {
        // Unlink, Unpair, Pair, Put back and taking documents back, a software install, a slot switch, a reboot and
        // removing Tailscale
        for name in ["unlink", "unpair", "pair", "putback", "restore", "os-install", "os-slot", "os-reboot", "reboot", "remove-tailscale"] {
            assert!(!LINK_ACTIONS.iter().any(|(a, ..)| *a == name), "{name} must run only on a press");
        }
    }

    #[test]
    fn only_an_away_or_held_tablet_waits_again() {
        for e in [LinkError::Unreachable, LinkError::Busy, LinkError::HeldBy("a backup".into()), LinkError::Locked] {
            assert!(not_now(&e), "{e}");
        }
        for e in [LinkError::NotLinked, LinkError::Failing, LinkError::Untested("3.99".into()), LinkError::KeyRefused] {
            assert!(!not_now(&e), "{e}");
        }
    }
}
