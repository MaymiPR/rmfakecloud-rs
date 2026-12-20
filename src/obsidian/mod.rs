//! The Obsidian integration: a reMarkable and an Obsidian vault kept in step, the way rmObsidian does it, inside the
//! server. The vault is read and written where Self-hosted LiveSync keeps it, in CouchDB, so no other server is
//! needed. It is set up in the web ui (Integrations, then Obsidian) with LiveSync's setup URI; its settings are the
//! rmObsidian plugin's settings file in the vault, which the web ui's Obsidian page and the plugin both change.
//!
//! What is kept per user, in `users/<name>/obsidian/`: `config.json` (the vault's address and keys, and the hash of
//! the token the reMarkable's menu switch uses) and `state.json` (what was synced).

pub mod account;
pub use rmconvert::{carry, difflib, mdline, rmtext};
mod anydoc;
pub mod engine;
pub mod inknote;
pub mod livesync;
pub mod mdpdf;
pub mod merge;
pub mod notebooks;
pub mod notes;
pub mod state;
pub mod svg;
pub mod vault;

use crate::api::{Web, S};
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use engine::Engine;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use crate::sync::Mutex;
use std::time::Duration;

/// A pass at least this often, whatever else happens.
const INTERVAL: Duration = Duration::from_secs(120);
/// A tablet syncs in several steps: a pass starts this long after the last one.
const AFTER_SYNC: Duration = Duration::from_secs(5);
/// How long a switch asked for from the reMarkable's menu waits for the reMarkable's sync before it is carried out
/// without it.
const HOLD_AT_MOST: Duration = Duration::from_secs(20);
/// The menu starts the reMarkable's sync just before it asks for a switch: a sync this long before the request counts.
const LOOK_BACK: Duration = Duration::from_secs(3);
/// A reMarkable that asked for the root hash and wrote nothing for this long has nothing to send.
const QUIET: Duration = Duration::from_secs(2);
/// How often a held switch is looked at, to carry it out as soon as it is due.
const HELD_TICK: Duration = Duration::from_millis(250);

/// A switch the reMarkable's menu asked for, held until the reMarkable has synced: the menu starts a sync and asks
/// for the switch while that sync may still be sending what was just written or typed in the document.
struct Held {
    id: String,
    to: String,
    /// when the request arrived
    at: std::time::Instant,
    rid: String,
}

/// Why a switch asked for at `at` is carried out now, or None while it waits. It is due once the reMarkable
/// finished a sync (`synced`) from [`LOOK_BACK`] before the request on, or asked for the root hash in that time and
/// then wrote nothing for [`QUIET`]; never while a write is under way or after a write the reMarkable has not
/// finished with a sync. Without either it is carried out after [`HOLD_AT_MOST`].
fn held_due(at: std::time::Instant, synced: Option<std::time::Instant>, t: crate::hub::Traffic, now: std::time::Instant) -> Option<&'static str> {
    if now.saturating_duration_since(at) >= HOLD_AT_MOST {
        return Some("no sync came");
    }
    if t.writing > 0 {
        return None;
    }
    let from = at.checked_sub(LOOK_BACK).unwrap_or(at);
    let synced = synced.filter(|s| *s >= from);
    let asked = t.asked.filter(|a| *a >= from && synced.is_none_or(|s| *a > s));
    let wrote_after = |x: std::time::Instant| t.wrote.is_some_and(|w| w > x);
    match (synced, asked) {
        (_, Some(a)) if !wrote_after(a) && now.saturating_duration_since(a) >= QUIET => Some("the reMarkable synced with nothing new"),
        (Some(s), None) if !wrote_after(s) => Some("the reMarkable synced"),
        _ => None,
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct Config {
    link: livesync::Settings,
    /// sha256 of the token of the reMarkable's menu switch
    #[serde(default)]
    token_sha256: String,
    /// an address called after a good pass, at most once a minute (an Uptime Kuma push monitor, for example)
    #[serde(default)]
    heartbeat: String,
}

pub struct Runner {
    uid: String,
    engine: tokio::sync::Mutex<Option<Engine>>,
    wake: tokio::sync::Notify,
    stop: AtomicBool,
    error: Mutex<Option<String>>,
    status: Mutex<Value>,
    beat: Mutex<Option<std::time::Instant>>,
    /// a pass is running
    passing: AtomicBool,
    /// when the last pass finished without an error
    last_ok: Mutex<Option<std::time::Instant>>,
    /// the database generation of the open vault, once it is open
    generation: Mutex<Option<i64>>,
    /// documents the reMarkable's menu asked to switch, until their switch is done
    switching: Mutex<HashSet<String>>,
    /// when the reMarkable's menu last asked this server, and for what (since the server started)
    menu: Mutex<Option<(i64, &'static str)>>,
    /// switches the menu asked for, waiting for the reMarkable's sync
    held: Mutex<Vec<Held>>,
    /// when a reMarkable of the account last synced
    synced: Mutex<Option<std::time::Instant>>,
    /// what became of the last switches the menu asked for, newest last, at most [`OUTCOMES_KEPT`]
    outcomes: Mutex<Vec<Outcome>>,
}

/// How many switch outcomes the menu can still ask for.
const OUTCOMES_KEPT: usize = 32;

/// What became of a switch the menu asked for: `held` until it is carried out, then `done` or `failed`, with what
/// to show.
#[derive(Clone, Serialize)]
struct Outcome {
    request: String,
    id: String,
    to: String,
    state: &'static str,
    message: String,
}

impl Runner {
    fn outcome(&self, request: &str, id: &str, to: &str, state: &'static str, message: String) {
        let mut all = self.outcomes.lock();
        all.retain(|o| o.request != request);
        all.push(Outcome { request: request.into(), id: id.into(), to: to.into(), state, message });
        let over = all.len().saturating_sub(OUTCOMES_KEPT);
        all.drain(..over);
    }
}

/// One document's place in `Runner::switching`, given up when its switch is over.
struct Switching<'a>(&'a Runner, String);

impl Runner {
    fn new(uid: &str) -> Runner {
        Runner { uid: uid.to_string(), engine: tokio::sync::Mutex::new(None), wake: tokio::sync::Notify::new(), stop: AtomicBool::new(false), error: Mutex::new(None), status: Mutex::new(Value::Null), beat: Mutex::new(None), passing: AtomicBool::new(false), last_ok: Mutex::new(None), generation: Mutex::new(None), switching: Mutex::new(HashSet::new()), menu: Mutex::new(None), held: Mutex::new(Vec::new()), synced: Mutex::new(None), outcomes: Mutex::new(Vec::new()) }
    }

    fn menu_asked(&self, what: &'static str) {
        *self.menu.lock() = Some((chrono::Utc::now().timestamp(), what));
    }

    /// Marks the document as being switched, until what is returned is dropped. None: it is being switched already.
    fn begin_switch(&self, id: &str) -> Option<Switching<'_>> {
        self.switching.lock().insert(id.to_string()).then(|| Switching(self, id.to_string()))
    }
}

impl Drop for Switching<'_> {
    fn drop(&mut self) {
        self.0.switching.lock().remove(&self.1);
    }
}

pub struct Manager {
    st: Arc<crate::storage::Storage>,
    db: Arc<crate::db::Db>,
    hub: Arc<crate::hub::Hub>,
    runners: Mutex<HashMap<String, Arc<Runner>>>,
}

/// A short name for one request, so its lines in the log can be told from another's.
fn request_id() -> String {
    uuid::Uuid::new_v4().simple().to_string()[..6].to_string()
}

use crate::util::sha256_hex as sha256;

impl Manager {
    pub fn new(st: Arc<crate::storage::Storage>, hub: Arc<crate::hub::Hub>, db: Arc<crate::db::Db>) -> Arc<Manager> {
        Arc::new(Manager { st, db, hub, runners: Mutex::new(HashMap::new()) })
    }

    fn dir(&self, uid: &str) -> anyhow::Result<PathBuf> {
        Ok(self.st.user_path(uid)?.join("obsidian"))
    }

    fn config(&self, uid: &str) -> Option<Config> {
        crate::kept::load(&self.dir(uid).ok()?.join("config.json")).ok().flatten()
    }

    fn save_config(&self, uid: &str, c: &Config) -> anyhow::Result<()> {
        let dir = self.dir(uid)?;
        std::fs::create_dir_all(&dir)?;
        // write_atomic makes it 0600
        crate::storage::write_atomic(&dir.join("config.json"), &serde_json::to_vec_pretty(c)?)?;
        Ok(())
    }

    fn runner(&self, uid: &str) -> Option<Arc<Runner>> {
        self.runners.lock().get(uid).cloned()
    }

    /// Whether the user linked a vault.
    pub fn connected(&self, uid: &str) -> bool {
        self.config(uid).is_some()
    }

    /// Runs `f` on the user's engine with its list of files brought up to date, for the reMarkable's "Import files".
    /// Waits up to two minutes for a pass in progress. Changes nothing in the vault.
    async fn on_vault<T>(&self, uid: &str, f: impl AsyncFnOnce(&mut Engine) -> anyhow::Result<T>) -> anyhow::Result<T> {
        let r = self.runner(uid).ok_or_else(|| anyhow::anyhow!("Obsidian is not set up for this account"))?;
        let mut g = tokio::time::timeout(Duration::from_secs(120), r.engine.lock()).await.map_err(|_| anyhow::anyhow!("the Obsidian sync is busy; try again in a moment"))?;
        let Some(e) = g.as_mut() else {
            anyhow::bail!("{}", r.error.lock().clone().unwrap_or_else(|| "the vault is not open yet".into()))
        };
        e.refresh_index().await.map_err(|x| anyhow::anyhow!("the Obsidian vault cannot be read: {x:#}"))?;
        f(e).await
    }

    /// What is in a vault folder, for the reMarkable: see [`Engine::tablet_listing`].
    pub async fn vault_listing(&self, uid: &str, dir: &str) -> anyhow::Result<Vec<(String, bool, i64, i64)>> {
        self.on_vault(uid, async |e| e.tablet_listing(dir)).await
    }

    /// A vault file, for the reMarkable: see [`Engine::tablet_read`].
    pub async fn vault_read(&self, uid: &str, path: &str) -> anyhow::Result<Vec<u8>> {
        self.on_vault(uid, async |e| e.tablet_read(path).await).await
    }

    /// Writes files the reMarkable sent into the user's vault inbox (`Inbox/reMarkable/`), waiting up to two minutes
    /// for a pass in progress, then wakes the runner. The paths written.
    pub async fn save_to_inbox(&self, uid: &str, files: &[(String, Vec<u8>)], asked: &str) -> anyhow::Result<Vec<String>> {
        let r = self.runner(uid).ok_or_else(|| anyhow::anyhow!("Obsidian is not set up for this account"))?;
        let mut g = tokio::time::timeout(Duration::from_secs(120), r.engine.lock()).await.map_err(|_| anyhow::anyhow!("the Obsidian sync is busy; try again in a moment"))?;
        let Some(e) = g.as_mut() else {
            anyhow::bail!("{}", r.error.lock().clone().unwrap_or_else(|| "the vault is not open yet".into()))
        };
        e.begin(format!("email {}", request_id()));
        e.audit(format!("asked for: {asked}"));
        let out = e.save_sent_to_inbox(files).await;
        if let Err(x) = &out {
            e.say(format!("Inbox: what the reMarkable sent could not be written: {x:#}"));
        }
        e.save_state();
        *r.status.lock() = e.status.clone();
        drop(g);
        r.wake.notify_one();
        out
    }

    /// Starts the integration of every user who set it up, and wakes them when their tablets sync.
    pub fn start(self: &Arc<Self>, events: &crate::events::Events) {
        for u in self.st.get_users().unwrap_or_default() {
            if self.config(&u.id).is_some() {
                self.launch(&u.id);
            }
        }
        let mut rx = events.subscribe();
        let me = self.clone();
        tokio::spawn(async move {
            loop {
                match rx.recv().await {
                    Ok(ev) if ev.kind == crate::events::SYNC || ev.kind.starts_with("doc.") => {
                        if let Some(r) = me.runner(&ev.uid) {
                            if ev.kind == crate::events::SYNC {
                                *r.synced.lock() = Some(std::time::Instant::now());
                            }
                            tokio::spawn(async move {
                                tokio::time::sleep(AFTER_SYNC).await;
                                r.wake.notify_one();
                            });
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => return,
                    _ => {}
                }
            }
        });
    }

    /// Each running account's last good pass, for the server's health: its account, how long ago (seconds, none
    /// before the first) and the error it shows now.
    pub fn last_passes(&self) -> Vec<Value> {
        let mut out: Vec<Value> = self
            .runners
            .lock()
            .values()
            .map(|r| json!({"account": r.uid, "secondsAgo": r.last_ok.lock().map(|t| t.elapsed().as_secs()), "error": r.error.lock().clone()}))
            .collect();
        out.sort_by(|a, b| a["account"].as_str().cmp(&b["account"].as_str()));
        out
    }

    fn launch(self: &Arc<Self>, uid: &str) {
        let r = Arc::new(Runner::new(uid));
        if let Some(old) = self.runners.lock().insert(uid.to_string(), r.clone()) {
            old.stop.store(true, Ordering::SeqCst);
            old.wake.notify_one();
        }
        let me = self.clone();
        tokio::spawn(async move {
            // a pass that panics ends the run; the runner starts again from what is on disk, after a pause
            while crate::supervise::pass("obsidian", me.clone().run(r.clone())).await.is_none() {
                *r.engine.lock().await = None;
                *r.error.lock() = Some("a pass stopped on an error of this server; it starts again".into());
                if r.stop.load(Ordering::SeqCst) {
                    break;
                }
            }
        });
    }

    fn stop(&self, uid: &str) {
        if let Some(r) = self.runners.lock().remove(uid) {
            r.stop.store(true, Ordering::SeqCst);
            r.wake.notify_one();
        }
    }

    async fn run(self: Arc<Self>, r: Arc<Runner>) {
        tracing::info!("obsidian ({}): started", r.uid);
        while !r.stop.load(Ordering::SeqCst) {
            let mut wait = INTERVAL;
            let poller;
            {
                let mut guard = r.engine.lock().await;
                if guard.is_none() {
                    let Some(cfg) = self.config(&r.uid) else { break };
                    let state = self.dir(&r.uid).map(|d| d.join("state.json")).unwrap_or_default();
                    match Engine::open(self.st.clone(), self.hub.clone(), Some(self.db.clone()), &r.uid, cfg.link, state).await {
                        Ok(e) => {
                            *r.generation.lock() = Some(e.vault.generation).filter(|g| *g > 0);
                            *guard = Some(e);
                        }
                        Err(e) => {
                            *r.error.lock() = Some(format!("the vault cannot be reached: {}", crate::kept::error_words(&e)));
                            drop(guard);
                            tokio::select! { _ = r.wake.notified() => {}, _ = tokio::time::sleep(Duration::from_secs(60)) => {} }
                            continue;
                        }
                    }
                }
                let e = guard.as_mut().unwrap();
                carry_out_held(&r, &self.hub, e).await;
                e.menu = r.menu.lock().map(|(at, what)| (at, what.to_string()));
                r.passing.store(true, Ordering::SeqCst);
                let res = e.run_once().await;
                r.passing.store(false, Ordering::SeqCst);
                match res {
                    Ok(()) => {
                        *r.error.lock() = None;
                        *r.last_ok.lock() = Some(std::time::Instant::now());
                        let url = self.config(&r.uid).map(|c| c.heartbeat).unwrap_or_default();
                        let due = r.beat.lock().is_none_or(|t| t.elapsed() >= Duration::from_secs(60));
                        if !url.is_empty() && due {
                            *r.beat.lock() = Some(std::time::Instant::now());
                            let reach = reach(&self.st, &r.uid);
                            tokio::spawn(async move {
                                // the address is the account's to set: it is held to what the account may reach.
                                // It is left out of the log: it can hold a key of the service it reports to
                                let sent = async {
                                    crate::integrations::net::check_url(&url, reach)?;
                                    crate::integrations::net::client(false, reach, Duration::from_secs(10))?.get(&url).send().await.map_err(|e| anyhow::anyhow!("{}", e.without_url()))?;
                                    anyhow::Ok(())
                                };
                                if let Err(e) = sent.await {
                                    tracing::warn!("obsidian: the heartbeat address did not answer: {e}");
                                }
                            });
                        }
                    }
                    Err(err) => {
                        // kept as it may be shown: a JSON error by its kind and place, never the value it met
                        *r.error.lock() = Some(crate::kept::error_words(&err));
                        e.failed(&err).await;
                    }
                }
                *r.status.lock() = e.status.clone();
                if let Some(s) = e.next_due() {
                    wait = wait.min(Duration::from_secs_f64(s.clamp(0.5, 120.0)));
                }
                poller = Some((e.vault.poller(), e.since()));
            }
            let vault_changed = async {
                match &poller {
                    Some((p, since)) if !since.is_empty() => {
                        loop {
                            match p.wait(since, 60).await {
                                Ok(true) => return,
                                Ok(false) => continue,
                                Err(_) => tokio::time::sleep(Duration::from_secs(30)).await,
                            }
                        }
                    }
                    _ => std::future::pending::<()>().await,
                }
            };
            tokio::select! {
                _ = r.wake.notified() => {}
                _ = tokio::time::sleep(wait) => {}
                _ = vault_changed => {
                    // a note being typed: the pass waits until it has been still a moment
                    tokio::time::sleep(Duration::from_secs_f64(engine::WRITEBACK_SETTLE + 0.5)).await;
                }
            }
        }
        tracing::info!("obsidian ({}): stopped", r.uid);
    }
}

/// Carries out the held switches that are due, each with the account's documents as the reMarkable last sent them.
async fn carry_out_held(r: &Runner, hub: &crate::hub::Hub, e: &mut Engine) {
    let now = std::time::Instant::now();
    let synced = *r.synced.lock();
    let traffic = hub.traffic(&r.uid);
    let due: Vec<(Held, &str)> = {
        let mut held = r.held.lock();
        let mut due = Vec::new();
        for h in std::mem::take(&mut *held) {
            match held_due(h.at, synced, traffic, now) {
                Some(why) => due.push((h, why)),
                None => held.push(h),
            }
        }
        due
    };
    for (h, after) in due {
        e.begin(h.rid.clone());
        e.audit(format!("switching document {} to {}, held until {after}", h.id, h.to));
        let res: anyhow::Result<Option<(String, String, bool)>> = async {
            e.refresh_index().await?;
            e.listing = e.acc.list()?;
            e.old_forms_back();
            e.revive_restored();
            e.switch_document(&h.id, &h.to).await
        }
        .await;
        let request = h.rid.trim_start_matches("menu ");
        match &res {
            Ok(Some((mode, _, true))) => {
                e.audit(format!("done: document {} is switched to {mode}", h.id));
                r.outcome(request, &h.id, &h.to, "done", format!("now a {}; it comes with the next sync", if mode == "pdf" { "PDF" } else { "notebook" }));
            }
            Ok(Some((mode, message, false))) => {
                e.audit(format!("done: nothing changes, {mode} already ({message})"));
                r.outcome(request, &h.id, &h.to, "done", message.clone());
            }
            Ok(None) => {
                e.say(format!("Edit: the switch asked for from the reMarkable did not go through: the document {} is no longer there", h.id));
                r.outcome(request, &h.id, &h.to, "failed", "the document is no longer on the server".into());
            }
            Err(x) => {
                e.say(format!("Edit: the switch asked for from the reMarkable did not go through: {x:#}"));
                r.outcome(request, &h.id, &h.to, "failed", format!("{x:#}"));
            }
        }
        r.switching.lock().remove(&h.id);
        e.save_state();
    }
}

// ---------------------------------------------------------------- the web ui

use crate::api::ui::err_json as err;

fn host_of(uri: &str) -> String {
    uri.split("://").nth(1).unwrap_or(uri).split('/').next().unwrap_or("").rsplit('@').next().unwrap_or("").to_string()
}

fn switch_url(app: &S) -> String {
    format!("{}/obsidian", app.cfg.storage_url.trim_end_matches('/'))
}

async fn overview(State(app): State<S>, web: Web) -> Response {
    let m = &app.obsidian;
    let Some(cfg) = m.config(&web.uid) else { return Json(json!({"connected": false})).into_response() };
    let r = m.runner(&web.uid);
    let mut out = json!({
        "connected": true,
        "vault": {"address": host_of(&cfg.link.couchdb_uri), "database": cfg.link.couchdb_dbname, "encrypted": cfg.link.encrypt, "hiddenPaths": cfg.link.use_path_obfuscation},
        "switch": {"url": switch_url(&app), "token": !cfg.token_sha256.is_empty(),
            "lastAsked": r.as_ref().and_then(|r| *r.menu.lock()).map(|(at, what)| json!({"at": at, "what": what}))},
        "heartbeat": cfg.heartbeat,
        "importFiles": app.st.get_user(&web.uid).map(|u| crate::integrations::vault_files(&u)).unwrap_or(false),
        "error": r.as_ref().and_then(|r| r.error.lock().clone()),
    });
    let Some(r) = r else { return Json(out).into_response() };
    // the engine is busy during a pass: then the last status stands
    match r.engine.try_lock() {
        Ok(g) => {
            if let Some(e) = g.as_ref() {
                let status = if e.status.is_null() { e.status_value() } else { e.status.clone() };
                out["status"] = status;
                out["settings"] = e.settings.to_json(&e.settings_raw);
                out["folders"] = json!({
                    "send": engine::folder_rows(&e.settings.send, &e.vault_folders().into_iter().collect::<Vec<_>>()),
                    "import": engine::folder_rows(&e.settings.import, &e.rm_folders),
                });
                out["sent"] = e.notes.iter().filter(|(_, k)| !k.dropped && !k.path.is_empty()).map(|(rel, k)| json!({"note": rel, "path": k.path, "notebook": k.notebook(), "kept": e.notes.kept_list(&k.key).into_iter().map(|(name, bytes, at)| json!({"name": name, "bytes": bytes, "at": at})).collect::<Vec<_>>()})).collect::<Vec<_>>().into();
                out["busy"] = false.into();
            } else {
                out["busy"] = true.into();
            }
        }
        Err(_) => {
            out["status"] = r.status.lock().clone();
            out["busy"] = true.into();
        }
    }
    Json(out).into_response()
}

#[derive(Deserialize)]
struct Connect {
    uri: String,
    passphrase: String,
    /// the database's address as this server reaches it, when it differs from the one in the URI
    #[serde(default)]
    address: String,
}

async fn connect(State(app): State<S>, web: Web, body: Bytes) -> Response {
    let c: Connect = match serde_json::from_slice(&body) {
        Ok(c) => c,
        Err(e) => return err(StatusCode::BAD_REQUEST, e),
    };
    let mut link = match livesync::Settings::from_setup_uri(&c.uri, &c.passphrase) {
        Ok(l) => l,
        Err(e) => return err(StatusCode::BAD_REQUEST, e),
    };
    let address = c.address.trim().trim_end_matches('/');
    if !address.is_empty() {
        if !(address.starts_with("http://") || address.starts_with("https://")) {
            return err(StatusCode::BAD_REQUEST, "the database address starts with http:// or https://");
        }
        link.couchdb_uri = address.to_string();
    }
    // the vault must open before anything is saved
    if let Err(e) = vault::Vault::open(link.clone(), reach(&app.st, &web.uid)).await {
        return err(StatusCode::BAD_GATEWAY, format!("{e:#}"));
    }
    let m = &app.obsidian;
    let mut old = m.config(&web.uid).unwrap_or_default();
    // the token kept while disconnected: the tablet's config.qml goes on working
    if old.token_sha256.is_empty() {
        old.token_sha256 = m.dir(&web.uid).map(|d| crate::link::take_token_sum(&d)).unwrap_or_default();
    }
    if let Err(e) = m.save_config(&web.uid, &Config { link, ..old }) {
        return err(StatusCode::INTERNAL_SERVER_ERROR, e);
    }
    m.launch(&web.uid);
    tracing::info!(target: crate::logging::AUDIT, "obsidian ({}) [web]: the vault was connected", web.uid);
    // a vault just linked is listed under Import files at once; the Obsidian page turns that off
    if let Err(e) = set_import_files(&app, &web.uid, true) {
        tracing::error!("cannot list the vault of {} under Import files: {e:#}", web.uid);
    }
    app.events.publish(&web.uid, "obsidian.connected", json!({}));
    Json(json!({"ok": true})).into_response()
}

async fn disconnect(State(app): State<S>, web: Web) -> Response {
    let m = &app.obsidian;
    m.stop(&web.uid);
    let sum = m.config(&web.uid).map(|c| c.token_sha256).unwrap_or_default();
    if let Ok(dir) = m.dir(&web.uid) {
        let _ = std::fs::remove_file(dir.join("config.json"));
        // the tablet's token stays known, so connecting again does not refuse the menu entry's config.qml
        crate::link::keep_token_sum(&dir, &sum);
    }
    tracing::info!(target: crate::logging::AUDIT, "obsidian ({}) [web]: the vault was disconnected", web.uid);
    // with no vault there is nothing to list: the reMarkable drops it at its next fetch of the list
    if let Err(e) = set_import_files(&app, &web.uid, false) {
        tracing::error!("cannot take the vault of {} off Import files: {e:#}", web.uid);
    }
    app.events.publish(&web.uid, "obsidian.disconnected", json!({}));
    Json(json!({"ok": true})).into_response()
}

/// Runs `f` on the user's engine (waiting for a pass in progress), then wakes the runner for a pass. `asked` is the
/// request in words, for the log: every change `f` makes is logged with the same request name.
async fn with_engine<T>(app: &S, uid: &str, asked: &str, f: impl AsyncFnOnce(&mut Engine) -> anyhow::Result<T>) -> Result<T, Response> {
    let Some(r) = app.obsidian.runner(uid) else { return Err(err(StatusCode::CONFLICT, "Obsidian is not set up")) };
    let mut g = r.engine.lock().await;
    let Some(e) = g.as_mut() else { return Err(err(StatusCode::SERVICE_UNAVAILABLE, r.error.lock().clone().unwrap_or_else(|| "the vault is not open yet".into()))) };
    e.begin(format!("web {}", request_id()));
    e.audit(format!("asked for: {asked}"));
    let out = f(e).await;
    if let Err(x) = &out {
        e.audit(format!("refused: {x:#}"));
    }
    e.save_state();
    *r.status.lock() = e.status.clone();
    drop(g);
    r.wake.notify_one();
    out.map_err(|x| err(StatusCode::BAD_REQUEST, format!("{x:#}")))
}

/// Changes settings: the body is part of the plugin's settings file, laid over the settings as they are.
async fn put_settings(State(app): State<S>, web: Web, body: Bytes) -> Response {
    let patch: Value = match serde_json::from_slice(&body) {
        Ok(v) => v,
        Err(e) => return err(StatusCode::BAD_REQUEST, e),
    };
    // the settings named, not their values
    let keys = |v: &Value| v.as_object().map(|o| o.keys().cloned().collect::<Vec<_>>().join(", ")).unwrap_or_default();
    let res = with_engine(&app, &web.uid, &format!("settings ({})", keys(&patch)), async |e| {
        e.refresh_index().await?;
        e.read_settings().await;
        let mut v = e.settings.to_json(&e.settings_raw);
        merge_json(&mut v, &patch);
        let s = state::Settings::from_json(&v);
        // settings only the plugin reads (how Obsidian shows list numbers) are kept as they come
        e.settings_raw = v;
        e.write_settings(s).await?;
        e.say("Settings: changed in the web ui");
        Ok(e.settings.to_json(&e.settings_raw))
    })
    .await;
    match res {
        Ok(v) => Json(v).into_response(),
        Err(r) => r,
    }
}

fn merge_json(base: &mut Value, patch: &Value) {
    match (base, patch) {
        (Value::Object(b), Value::Object(p)) => {
            for (k, v) in p {
                if v.is_object() && b.get(k).is_some_and(|x| x.is_object()) && k != "send" && k != "import" {
                    merge_json(b.get_mut(k).unwrap(), v);
                } else {
                    b.insert(k.clone(), v.clone());
                }
            }
        }
        (b, p) => *b = p.clone(),
    }
}

#[derive(Deserialize)]
struct FolderChoice {
    kind: String,
    path: String,
    /// true or false; null: follow the parent folder
    on: Option<bool>,
}

async fn put_folder(State(app): State<S>, web: Web, body: Bytes) -> Response {
    let c: FolderChoice = match serde_json::from_slice(&body) {
        Ok(c) => c,
        Err(e) => return err(StatusCode::BAD_REQUEST, e),
    };
    let asked = format!("{} \"{}\" {}", c.kind, if c.path.trim_matches('/').is_empty() { state::TOP_LEVEL } else { c.path.trim_matches('/') }, c.on.map(|v| if v { "on" } else { "off" }).unwrap_or("as its parent"));
    let res = with_engine(&app, &web.uid, &asked, async |e| {
        e.refresh_index().await?;
        e.read_settings().await;
        let mut s = e.settings.clone();
        let map = match c.kind.as_str() {
            "send" => &mut s.send,
            "import" => &mut s.import,
            _ => anyhow::bail!("kind is send or import"),
        };
        match c.on {
            Some(v) => map.insert(c.path.trim_matches('/').to_string(), v),
            None => map.remove(c.path.trim_matches('/')),
        };
        e.write_settings(s).await?;
        e.say(format!("Settings: {asked}, changed in the web ui"));
        Ok(())
    })
    .await;
    match res {
        Ok(()) => Json(json!({"ok": true})).into_response(),
        Err(r) => r,
    }
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Action {
    r#type: String,
    target: Option<String>,
    kind: Option<String>,
    to: Option<String>,
    id: Option<String>,
    choice: Option<String>,
}

async fn action(State(app): State<S>, web: Web, body: Bytes) -> Response {
    let a: Action = match serde_json::from_slice(&body) {
        Ok(a) => a,
        Err(e) => return err(StatusCode::BAD_REQUEST, e),
    };
    if a.r#type == "sync" {
        return match app.obsidian.runner(&web.uid) {
            Some(r) => {
                r.wake.notify_one();
                Json(json!({"ok": true})).into_response()
            }
            None => err(StatusCode::CONFLICT, "Obsidian is not set up"),
        };
    }
    let asked = format!(
        "{}{}{}{}",
        a.r#type,
        a.target.as_ref().map(|t| format!(" \"{t}\"")).unwrap_or_default(),
        a.to.as_ref().map(|t| format!(" to {t}")).unwrap_or_default(),
        a.id.as_ref().map(|t| format!(" ({t}{})", a.choice.as_ref().map(|c| format!(": {c}")).unwrap_or_default())).unwrap_or_default()
    );
    let res = with_engine(&app, &web.uid, &asked, async |e| {
        e.refresh_index().await?;
        e.listing = e.acc.list()?;
        let msg = match a.r#type.as_str() {
            "restore" => format!("restored to {}", e.restore(a.id.as_deref().unwrap_or("")).await?),
            "settle" => {
                e.settle(a.id.as_deref().unwrap_or(""), a.choice.as_deref().unwrap_or("")).await?;
                "settled".into()
            }
            "switch" => {
                let (mode, _, changed) = e.switch_note(a.target.as_deref().unwrap_or(""), a.to.as_deref().unwrap_or("toggle")).await?;
                let what = if mode == "notebook" { "a notebook" } else { "a PDF" };
                if changed {
                    format!("Now {what}. The reMarkable brings it at its next sync.")
                } else {
                    format!("Already {what}.")
                }
            }
            "keptToArchive" => format!("\"{}\" is in Archive", e.kept_to_archive(a.target.as_deref().unwrap_or(""), a.id.as_deref().unwrap_or(""))?),
            t @ ("allow" | "resume" | "emptyTrash" | "archive" | "keepHandwriting") => {
                e.request(t, a.target.as_deref(), a.kind.as_deref(), a.to.as_deref(), "the web ui").await;
                "done".into()
            }
            other => anyhow::bail!("unknown action {other}"),
        };
        e.acc.notify();
        e.write_status().await;
        Ok(msg)
    })
    .await;
    match res {
        Ok(m) => Json(json!({"ok": true, "message": m})).into_response(),
        Err(r) => r,
    }
}

/// What the account `uid` may reach with an address it typed (the vault's database, the heartbeat): the server's own
/// network only as an administrator. The tests' accounts run their vault on this machine.
pub(crate) fn reach(st: &crate::storage::Storage, uid: &str) -> crate::integrations::net::Reach {
    #[cfg(test)]
    {
        let _ = (st, uid);
        crate::integrations::net::Reach::ANY
    }
    #[cfg(not(test))]
    st.get_user(uid).map(|u| crate::integrations::net::Reach::of(&u)).unwrap_or(crate::integrations::net::Reach::PUBLIC)
}

#[derive(Deserialize)]
struct Heartbeat {
    url: String,
}

/// The address called after every good pass (empty: none).
async fn put_heartbeat(State(app): State<S>, web: Web, body: Bytes) -> Response {
    let h: Heartbeat = match serde_json::from_slice(&body) {
        Ok(h) => h,
        Err(e) => return err(StatusCode::BAD_REQUEST, e),
    };
    let url = h.url.trim().to_string();
    if !url.is_empty() && !(url.starts_with("http://") || url.starts_with("https://")) {
        return err(StatusCode::BAD_REQUEST, "the address starts with http:// or https://");
    }
    if !url.is_empty() {
        if let Err(e) = crate::integrations::net::check_url(&url, reach(&app.st, &web.uid)) {
            return err(StatusCode::BAD_REQUEST, e);
        }
    }
    let m = &app.obsidian;
    let Some(mut cfg) = m.config(&web.uid) else { return err(StatusCode::CONFLICT, "Obsidian is not set up") };
    // the address may carry a key: only whether there is one is logged
    tracing::info!(target: crate::logging::AUDIT, "obsidian ({}) [web]: the address called after a sync was {}", web.uid, if url.is_empty() { "taken away" } else { "set" });
    cfg.heartbeat = url;
    if let Err(e) = m.save_config(&web.uid, &cfg) {
        return err(StatusCode::INTERNAL_SERVER_ERROR, e);
    }
    Json(json!({"ok": true})).into_response()
}

/// Lists the vault under the reMarkable's Import files, or takes it away.
fn set_import_files(app: &S, uid: &str, on: bool) -> anyhow::Result<()> {
    let changed = app.st.modify_user_or(uid, |u| if crate::integrations::set_vault_files(u, on) { Ok(()) } else { Err(()) })?;
    if changed.is_ok() {
        tracing::info!(target: crate::logging::AUDIT, "obsidian ({uid}) [web]: the vault is {} Import files", if on { "listed under" } else { "taken off" });
    }
    Ok(())
}

#[derive(Deserialize)]
struct ImportFiles {
    on: bool,
}

/// PUT /ui/api/obsidian/import-files {"on": bool}: whether the reMarkable lists the vault under Import files.
async fn put_import_files(State(app): State<S>, web: Web, body: Bytes) -> Response {
    let f: ImportFiles = match serde_json::from_slice(&body) {
        Ok(f) => f,
        Err(e) => return err(StatusCode::BAD_REQUEST, e),
    };
    if f.on && !app.obsidian.connected(&web.uid) {
        return err(StatusCode::CONFLICT, "Obsidian is not set up");
    }
    match set_import_files(&app, &web.uid, f.on) {
        Ok(()) => Json(json!({"ok": true})).into_response(),
        Err(e) => err(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

/// A new token for the reMarkable's menu switch: shown once, only its hash is kept.
async fn new_token(State(app): State<S>, web: Web) -> Response {
    let Some((token, qml)) = make_token(&app, &web.uid) else { return err(StatusCode::CONFLICT, "Obsidian is not set up") };
    if let Err(e) = keep_token(&app, &web.uid, &token) {
        return err(StatusCode::INTERNAL_SERVER_ERROR, e);
    }
    Json(json!({"token": token, "url": switch_url(&app), "configQml": qml})).into_response()
}

/// A new token for the menu switch and the config.qml that holds it; it works once `keep_token` keeps its hash. None
/// when Obsidian is not set up.
pub fn make_token(app: &S, uid: &str) -> Option<(String, String)> {
    app.obsidian.config(uid)?;
    let token: String = {
        use rand::Rng;
        let mut rng = rand::thread_rng();
        (0..40).map(|_| rng.sample(rand::distributions::Alphanumeric) as char).collect()
    };
    let qml = config_qml(&switch_url(app), &token, &app.cfg.vault_email);
    Some((token, qml))
}

/// The sha256 of the token rmObsidian's menu entry must send, for the tablet link's check of its config.qml; None
/// when Obsidian is not set up or has no token.
/// What waits for the account's choice in its Obsidian sync, as the sync last left it: the notes changed in both
/// places, and how many removals wait for an OK. Nothing is read from the vault here.
pub fn waits_for_owner(app: &S, uid: &str) -> (Vec<String>, usize) {
    let Some(r) = app.obsidian.runner(uid) else { return (Vec::new(), 0) };
    // the engine is busy during a pass: then its last status says it
    if let Ok(g) = r.engine.try_lock() {
        if let Some(e) = g.as_ref() {
            return (e.state.conflicts.iter().map(|c| c.note.clone()).collect(), e.state.waiting.as_ref().map_or(0, |w| w.count));
        }
    }
    let status = r.status.lock().clone();
    let notes = status["conflicts"].as_array().map(|l| l.iter().filter_map(|c| c["note"].as_str().map(String::from)).collect()).unwrap_or_default();
    (notes, status["waiting"]["count"].as_u64().unwrap_or(0) as usize)
}

pub fn token_sum(app: &S, uid: &str) -> Option<String> {
    app.obsidian.config(uid).map(|c| c.token_sha256).filter(|s| !s.is_empty())
}

/// Makes `token` the menu switch's; the one before no longer works.
pub fn keep_token(app: &S, uid: &str, token: &str) -> anyhow::Result<()> {
    let m = &app.obsidian;
    let mut cfg = m.config(uid).ok_or_else(|| anyhow::anyhow!("Obsidian is not set up"))?;
    cfg.token_sha256 = sha256(token);
    m.save_config(uid, &cfg)?;
    tracing::info!(target: crate::logging::AUDIT, "obsidian ({uid}) [web]: a new token for the reMarkable's menu was made; the one before no longer works");
    Ok(())
}

/// The `config.qml` of rmObsidian's menu patch on the reMarkable: this server's address, the token, and the vault
/// address "Send to vault as PDF" and "Send to vault as PNG" send to (without it those entries are not shown). The
/// entry shows its switch for every document, so nothing says so.
fn config_qml(url: &str, token: &str, vault: &str) -> String {
    format!("import QtQuick 2.5\n\nQtObject {{\n    property string url: \"{url}\"\n    property string token: \"{token}\"\n    property string vaultAddress: \"{vault}\"\n}}\n")
}

/// The two versions of a conflict, for comparing them.
async fn conflict(State(app): State<S>, web: Web, axum::extract::Path(id): axum::extract::Path<String>) -> Response {
    let res = with_engine(&app, &web.uid, "the two versions of a conflict", async |e| {
        let c = e.state.conflicts.iter().find(|c| c.id == id).cloned().ok_or_else(|| anyhow::anyhow!("that conflict is settled already"))?;
        Ok(json!({"note": c.note, "remarkable": e.read_text(&c.note).await?, "obsidian": e.read_text(&c.copy).await?}))
    })
    .await;
    match res {
        Ok(v) => Json(v).into_response(),
        Err(r) => r,
    }
}

#[derive(Deserialize)]
struct KeptOf {
    note: String,
}

/// GET /ui/api/obsidian/kept/{name}?note=<vault path>: a form kept with a sent note's record, as the .rmdoc it is
/// kept in. `name` is one the overview lists for the note.
async fn kept(State(app): State<S>, web: Web, axum::extract::Path(name): axum::extract::Path<String>, axum::extract::Query(q): axum::extract::Query<KeptOf>) -> Response {
    let res = with_engine(&app, &web.uid, &format!("download what is kept with \"{}\" ({name})", q.note), async |e| {
        e.kept_file(&q.note, &name)
    })
    .await;
    match res {
        Ok((file, data)) => ([(axum::http::header::CONTENT_TYPE, "application/zip".to_string()), (axum::http::header::CONTENT_DISPOSITION, format!("attachment; filename=\"{file}\""))], data).into_response(),
        Err(r) => r,
    }
}

// ---------------------------------------------------------------- the reMarkable's menu switch

/// What became of a switch the menu asked for, by the `request` its answer carried: `held` while it waits for the
/// reMarkable's sync, then `done` or `failed` with the reason, so a switch that fails after the answer is shown on
/// the reMarkable too. A request this server does not know (too old, or from before a restart) is a 404.
async fn tablet_switch_outcome(State(app): State<S>, headers: HeaderMap, axum::extract::Path(request): axum::extract::Path<String>) -> Response {
    let (_uid, r) = match menu_user(&app, &headers) {
        Ok(x) => x,
        Err(resp) => return resp,
    };
    let found = r.outcomes.lock().iter().find(|o| o.request == request).cloned();
    match found {
        Some(o) => {
            let mut v = serde_json::to_value(&o).unwrap_or_default();
            v["ok"] = (o.state != "failed").into();
            // asked again while it is held: never an answer from a cache
            let mut resp = Json(v).into_response();
            resp.headers_mut().insert(axum::http::header::CACHE_CONTROL, axum::http::HeaderValue::from_static("no-store"));
            resp
        }
        None => err(StatusCode::NOT_FOUND, "this server does not know that request"),
    }
}

/// GET /obsidian/api/converts with "Authorization: Bearer <token>": the ids of the documents this server converts
/// itself (sent notes, and documents it keeps the other form of). The menu on a reMarkable that has its own converter
/// asks before a convert, and sends only those here. A server busy with a pass answers 503, and the menu goes by the
/// list it had last.
async fn tablet_converts(State(app): State<S>, headers: HeaderMap) -> Response {
    let (_uid, r) = match menu_user(&app, &headers) {
        Ok(x) => x,
        Err(resp) => return resp,
    };
    let Ok(g) = tokio::time::timeout(Duration::from_secs(2), r.engine.lock()).await else {
        return err(StatusCode::SERVICE_UNAVAILABLE, "the Obsidian sync is busy; try again in a moment");
    };
    let Some(e) = g.as_ref() else { return err(StatusCode::SERVICE_UNAVAILABLE, "the server is still starting; try again in a moment") };
    let mut resp = Json(json!({"ok": true, "ids": e.server_converted()})).into_response();
    resp.headers_mut().insert(axum::http::header::CACHE_CONTROL, axum::http::HeaderValue::from_static("no-store"));
    resp
}

#[derive(Deserialize)]
struct Switch {
    id: String,
    to: String,
}

/// The answer to a switch. `changed` is false when the request found the note as it asked for it.
fn switched(mode: &str, message: &str, changed: bool) -> Response {
    Json(json!({"ok": true, "mode": mode, "message": message, "changed": changed})).into_response()
}

/// The account a request from the reMarkable's menu is for, by its bearer token. Only the token's hash is kept, and
/// the token is never logged.
fn menu_user(app: &S, headers: &HeaderMap) -> Result<(String, Arc<Runner>), Response> {
    let token = headers.get("authorization").and_then(|h| h.to_str().ok()).and_then(|h| h.strip_prefix("Bearer ")).unwrap_or("").trim().to_string();
    if token.len() < 32 {
        return Err(err(StatusCode::UNAUTHORIZED, "the token is missing or too short"));
    }
    let hash = sha256(&token);
    let m = &app.obsidian;
    let users: Vec<String> = m.runners.lock().keys().cloned().collect();
    let Some(uid) = users.into_iter().find(|u| m.config(u).is_some_and(|c| !c.token_sha256.is_empty() && c.token_sha256 == hash)) else {
        // the tablet link shows a token refused again and again on the tablet's page
        crate::link::note_refused("rmobsidian");
        return Err(err(StatusCode::UNAUTHORIZED, "the server refused the token"));
    };
    let Some(r) = m.runner(&uid) else { return Err(err(StatusCode::SERVICE_UNAVAILABLE, "the server is still starting; try again in a moment")) };
    Ok((uid, r))
}

/// Who a request of the reMarkable's Home cloud page or menu is from: the cloud patches' token of a tablet still
/// paired with that account, or else rmObsidian's menu token. The account's Obsidian sync comes with it when the
/// account has one. A token that is sent and refused is a 401; neither token is ever logged or answered.
fn tablet_user(app: &S, headers: &HeaderMap) -> Result<(String, Option<Arc<Runner>>), Response> {
    let token = headers.get("authorization").and_then(|h| h.to_str().ok()).and_then(|h| h.strip_prefix("Bearer ")).unwrap_or("").trim();
    if let Some((device, uid)) = app.links.cloud_user(token) {
        let paired = app.db.devices(&uid).is_ok_and(|list| list.iter().any(|d| d["id"].as_str() == Some(device.as_str())));
        if !paired {
            return Err(err(StatusCode::UNAUTHORIZED, "the server refused the token"));
        }
        let runner = app.obsidian.config(&uid).and_then(|_| app.obsidian.runner(&uid));
        return Ok((uid, runner));
    }
    menu_user(app, headers).map(|(uid, r)| (uid, Some(r)))
}

/// A document id as the reMarkable sends it, without its braces; anything that is not an id's characters is left
/// out, so a made-up one cannot write into the log.
fn document_id(raw: &str) -> String {
    raw.chars().filter(|c| c.is_ascii_hexdigit() || *c == '-').take(36).collect()
}

/// POST /obsidian/api/switch {"id", "to"} with "Authorization: Bearer <token>": the API of rmObsidian's tablet patch.
/// "to" names what the document becomes, "notebook" or "pdf", so the same request sent twice changes nothing the
/// second time. "toggle" (the other one) is what patches before the named form send; it is answered as before.
async fn tablet_switch(State(app): State<S>, headers: HeaderMap, body: Bytes) -> Response {
    let (uid, r) = match menu_user(&app, &headers) {
        Ok(x) => x,
        Err(resp) => return resp,
    };
    let s: Switch = match serde_json::from_slice(&body) {
        Ok(s) => s,
        Err(e) => return err(StatusCode::BAD_REQUEST, e),
    };
    if !["notebook", "pdf", "toggle"].contains(&s.to.as_str()) {
        return err(StatusCode::BAD_REQUEST, "\"to\" must be \"notebook\", \"pdf\" or \"toggle\"");
    }
    let at = std::time::Instant::now();
    let id = document_id(&s.id);
    let request = request_id();
    let rid = format!("menu {request}");
    r.menu_asked(if s.to == "pdf" { "Convert to PDF" } else if s.to == "notebook" { "Convert to notebook" } else { "a switch" });
    // a second tap while the first is being carried out: a named target is answered at once. A "toggle" waits its
    // turn, and then finds the document replaced.
    let place = r.begin_switch(&id);
    if place.is_none() && s.to != "toggle" {
        tracing::info!(target: crate::logging::AUDIT, "obsidian ({uid}) [{rid}]: asked for: switch document {id} to {}; it is being switched already, nothing changes", s.to);
        return switched(&s.to, "this document is being switched already", false);
    }
    let mut g = r.engine.lock().await;
    let Some(e) = g.as_mut() else { return err(StatusCode::SERVICE_UNAVAILABLE, "the server is still starting; try again in a moment") };
    e.begin(rid.clone());
    e.audit(format!("asked for: switch document {id} to {}", s.to));
    // checked now, carried out once the reMarkable has sent what was written in the document just before the tap
    let res: anyhow::Result<Option<(String, bool, String)>> = async {
        e.refresh_index().await?;
        e.listing = e.acc.list()?;
        if !e.settings.paused {
            e.old_forms_back();
        }
        e.revive_restored();
        e.switch_ahead(&id, &s.to)
    }
    .await;
    match &res {
        Ok(Some((mode, true, _))) => e.audit(format!("answered: document {id} becomes a {mode} once the reMarkable has synced")),
        Ok(Some((mode, false, message))) => e.audit(format!("answered: nothing changes, {mode} already ({message})")),
        Ok(None) => e.audit(format!("refused: document {id} is not known to the server")),
        Err(x) => e.say(format!("Edit: the switch asked for from the reMarkable did not go through: {x:#}")),
    }
    e.save_state();
    e.write_status().await;
    *r.status.lock() = e.status.clone();
    drop(g);
    drop(place);
    if let Ok(Some((mode, true, _))) = &res {
        // the document stays marked as being switched until the held switch is carried out
        r.switching.lock().insert(id.clone());
        r.outcome(&request, &id, mode, "held", "switching once the reMarkable has synced".into());
        r.held.lock().push(Held { id: id.clone(), to: mode.clone(), at, rid });
        // the runner is woken as soon as the switch is due, not with the next pass
        let (r, hub) = (r.clone(), app.hub.clone());
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(HELD_TICK).await;
                let synced = *r.synced.lock();
                let traffic = hub.traffic(&r.uid);
                let now = std::time::Instant::now();
                let waiting = r.held.lock().iter().any(|h| h.at == at);
                if !waiting || held_due(at, synced, traffic, now).is_some() {
                    break;
                }
            }
            r.wake.notify_one();
        });
    }
    r.wake.notify_one();
    match res {
        Ok(Some((mode, true, _))) => {
            let mut resp = json!({"ok": true, "mode": mode, "message": "switching once the reMarkable has synced; close the document, the new one comes with the sync after", "changed": true});
            // GET /obsidian/api/switch/<request> tells what became of it
            resp["request"] = request.into();
            Json(resp).into_response()
        }
        Ok(Some((mode, false, message))) => switched(&mode, &message, false),
        Ok(None) => err(StatusCode::NOT_FOUND, "the server has not seen this document yet; let the reMarkable sync and try again"),
        // refused, with the reason: not "not found", which the menu shows as "Not a note sent from Obsidian"
        Err(x) => err(StatusCode::UNPROCESSABLE_ENTITY, format!("{x:#}")),
    }
}

#[derive(Deserialize)]
struct ArchiveReq {
    id: String,
}

/// GET /api/v1/status (also /obsidian/api/status): what the reMarkable's Home cloud page shows. Anyone learns that
/// the server answers, its version and the commit it was built from (as `/ui/api/version` tells), nothing more. With
/// a token (`Authorization: Bearer <token>`), the cloud patches' or rmObsidian's menu's, also, when the account has
/// an Obsidian vault, how its Obsidian sync stands: `paused`, and `livesync` with `state` ("syncing": a pass is running, "connected", "failed":
/// the last pass failed, "unreachable": the vault's database cannot be opened, or "starting"), `lastSyncAgo` (seconds since the last pass
/// that finished without an error, while the server runs) and `generation` (the database generation LiveSync marked
/// the database with, once it is open). For an account with Paprika connected also `paprika`, as
/// `paprika::Manager::home_cloud` tells. A token that is sent and refused is a 401, so the page can say so.
async fn tablet_status(State(app): State<S>, headers: HeaderMap) -> Response {
    let mut v = json!({"ok": true, "version": env!("CARGO_PKG_VERSION")});
    if let Some(rev) = crate::api::REVISION.filter(|r| !r.is_empty()) {
        v["revision"] = rev.into();
    }
    if headers.contains_key("authorization") {
        let (uid, r) = match tablet_user(&app, &headers) {
            Ok(x) => x,
            Err(resp) => return resp,
        };
        if let Some(p) = app.paprika.home_cloud(&uid) {
            v["paprika"] = p;
        }
        // the Obsidian sync, when the account has it
        let Some(r) = r else { return no_store(Json(v).into_response()) };
        // the engine when it is free, else what the last pass wrote: a pass in progress never holds the page up
        let (paused, open) = match r.engine.try_lock() {
            Ok(g) => (g.as_ref().map(|e| e.settings.paused), g.is_some()),
            // a pass, or the first opening of the vault: open once a pass has told how things stand
            Err(_) => {
                let status = r.status.lock();
                (status["paused"].as_bool(), !status.is_null())
            }
        };
        v["paused"] = paused.unwrap_or(false).into();
        v["livesync"] = livesync_state(open, r.passing.load(Ordering::SeqCst), r.error.lock().is_some(), *r.last_ok.lock(), *r.generation.lock());
    }
    no_store(Json(v).into_response())
}

/// How an account's Obsidian sync stands, for the Home cloud page: whether its vault is open, whether a pass is
/// running, whether the last pass failed, when the last good pass finished and the database's LiveSync generation.
fn livesync_state(open: bool, passing: bool, failed: bool, last_ok: Option<std::time::Instant>, generation: Option<i64>) -> Value {
    let state = match (open, passing, failed) {
        (false, _, true) => "unreachable",
        (false, _, false) => "starting",
        (true, true, _) => "syncing",
        (true, false, true) => "failed",
        (true, false, false) => "connected",
    };
    let mut l = json!({"state": state});
    if let Some(t) = last_ok {
        l["lastSyncAgo"] = t.elapsed().as_secs().into();
    }
    if let Some(g) = generation {
        l["generation"] = g.into();
    }
    l
}

fn no_store(mut r: Response) -> Response {
    r.headers_mut().insert(axum::http::header::CACHE_CONTROL, axum::http::HeaderValue::from_static("no-store"));
    r
}

#[derive(Deserialize)]
struct PauseReq {
    paused: bool,
    /// "paprika" for the Paprika sync; none, as panels from before it send, for the Obsidian sync
    #[serde(default)]
    sync: Option<String>,
}

/// POST /api/v1/pause (also /obsidian/api/pause) {"paused": true|false} with a token: the switch of the "Obsidian sync" panel on Home cloud,
/// the same setting as "Pause everything" on the web ui's Obsidian page. With "sync": "paprika" the switch of the
/// "Paprika sync" panel, "Pause everything" on the Paprika page; only the token of a reMarkable paired with the
/// account turns it. Answers {"ok", "paused"}.
async fn tablet_pause(State(app): State<S>, headers: HeaderMap, body: Bytes) -> Response {
    let (uid, r) = match tablet_user(&app, &headers) {
        Ok(x) => x,
        Err(resp) => return resp,
    };
    let p: PauseReq = match serde_json::from_slice(&body) {
        Ok(p) => p,
        Err(e) => return err(StatusCode::BAD_REQUEST, e),
    };
    match p.sync.as_deref() {
        None | Some("obsidian") => {}
        Some("paprika") => {
            return match app.paprika.set_paused(&uid, p.paused) {
                None => err(StatusCode::NOT_FOUND, "this account has no Paprika sync"),
                Some(Ok(paused)) => no_store(Json(json!({"ok": true, "paused": paused})).into_response()),
                Some(Err(x)) => err(StatusCode::INTERNAL_SERVER_ERROR, format!("{x:#}")),
            };
        }
        Some(_) => return err(StatusCode::BAD_REQUEST, "sync is obsidian or paprika"),
    }
    let Some(r) = r else { return err(StatusCode::NOT_FOUND, "this account has no Obsidian sync") };
    r.menu_asked("Pause from the Home cloud panel");
    let mut g = match tokio::time::timeout(Duration::from_secs(60), r.engine.lock()).await {
        Ok(g) => g,
        Err(_) => return err(StatusCode::SERVICE_UNAVAILABLE, "the Obsidian sync is busy; try again in a moment"),
    };
    let Some(e) = g.as_mut() else { return err(StatusCode::SERVICE_UNAVAILABLE, "the server is still starting; try again in a moment") };
    e.begin(format!("menu {}", request_id()));
    e.audit(format!("asked for: {} from the reMarkable", if p.paused { "pause" } else { "resume" }));
    let res = set_paused(e, p.paused).await;
    if let Err(x) = &res {
        e.audit(format!("refused: {x:#}"));
    }
    e.save_state();
    *r.status.lock() = e.status.clone();
    drop(g);
    r.wake.notify_one();
    match res {
        Ok(paused) => no_store(Json(json!({"ok": true, "paused": paused})).into_response()),
        Err(x) => err(StatusCode::BAD_GATEWAY, format!("{x:#}")),
    }
}

/// Turns "Pause everything" on or off in the vault's settings, keeping every other setting as it is.
async fn set_paused(e: &mut Engine, paused: bool) -> anyhow::Result<bool> {
    e.refresh_index().await?;
    e.read_settings().await;
    if e.settings.paused == paused {
        return Ok(paused);
    }
    let mut v = e.settings.to_json(&e.settings_raw);
    v["paused"] = paused.into();
    let s = state::Settings::from_json(&v);
    e.settings_raw = v;
    e.write_settings(s).await?;
    e.say(if paused { "Settings: paused from the reMarkable" } else { "Settings: no longer paused, from the reMarkable" });
    Ok(e.settings.paused)
}

/// POST /api/v1/archive (also /obsidian/api/archive) {"id"} with "Authorization: Bearer <token>": "Archive to
/// server" in the reMarkable's More menu. Any document goes to this server's archive; with an Obsidian sync, a note or
/// notebook it belongs to stays in the vault and stops syncing.
async fn tablet_archive(State(app): State<S>, headers: HeaderMap, body: Bytes) -> Response {
    let (uid, r) = match tablet_user(&app, &headers) {
        Ok(x) => x,
        Err(resp) => return resp,
    };
    let a: ArchiveReq = match serde_json::from_slice(&body) {
        Ok(a) => a,
        Err(e) => return err(StatusCode::BAD_REQUEST, e),
    };
    let id = document_id(&a.id);
    let Some(r) = r else { return archive_plain(&app, &uid, &id).await };
    r.menu_asked("Archive to server");
    let mut g = r.engine.lock().await;
    let Some(e) = g.as_mut() else { return err(StatusCode::SERVICE_UNAVAILABLE, "the server is still starting; try again in a moment") };
    e.begin(format!("menu {}", request_id()));
    e.audit(format!("asked for: archive document {id}"));
    let res = e.archive_doc(&id);
    match &res {
        Ok(msg) => e.say(format!("Archive: {msg}, asked for from the reMarkable")),
        Err(x) => e.say(format!("Archive: {id}: could not be archived: {x}")),
    }
    e.save_state();
    e.acc.notify();
    e.write_status().await;
    *r.status.lock() = e.status.clone();
    drop(g);
    r.wake.notify_one();
    match res {
        Ok(message) => {
            app.events.publish(&uid, "doc.archived", json!({"id": id}));
            Json(json!({"ok": true, "message": message})).into_response()
        }
        Err(x) => err(StatusCode::NOT_FOUND, format!("{x:#}")),
    }
}

/// Archive to server for an account without an Obsidian sync: the document goes to this server's archive, as the
/// web ui's Archive does.
async fn archive_plain(app: &S, uid: &str, id: &str) -> Response {
    if id.is_empty() {
        return err(StatusCode::BAD_REQUEST, "no document");
    }
    if !app.st.get_user(uid).is_ok_and(|u| u.sync15) {
        return err(StatusCode::NOT_FOUND, "this account is on the old sync protocol, which has no archive");
    }
    let (st, u, doc) = (app.st.clone(), uid.to_string(), id.to_string());
    match tokio::task::spawn_blocking(move || st.archive_document(&u, &doc)).await {
        Ok(Ok((name, typ, size))) => {
            if let Err(e) = app.db.archive_add(uid, id, &name, &typ, size) {
                return err(StatusCode::INTERNAL_SERVER_ERROR, e);
            }
            tracing::info!(target: crate::logging::AUDIT, "archive ({uid}) [reMarkable]: document {id} moved to this server's archive");
            app.hub.notify_sync(uid, "homecloud-archive");
            app.events.publish(uid, "doc.archived", json!({"id": id, "name": name}));
            Json(json!({"ok": true, "message": format!("\"{name}\" is in this server's archive")})).into_response()
        }
        Ok(Err(e)) => {
            let said = e.to_string();
            let why = if said.contains("folder") { "a folder can not be archived; archive the documents in it".to_string() } else if said.contains("not found") || said.contains("no such") { "the server has not seen this document yet; let the reMarkable sync and try again".to_string() } else { said };
            err(StatusCode::NOT_FOUND, why)
        }
        Err(e) => err(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

pub fn routes() -> Router<S> {
    Router::new()
        .route("/ui/api/obsidian", get(overview).delete(disconnect))
        .route("/ui/api/obsidian/connect", post(connect))
        .route("/ui/api/obsidian/settings", axum::routing::put(put_settings))
        .route("/ui/api/obsidian/folders", axum::routing::put(put_folder))
        .route("/ui/api/obsidian/action", post(action))
        .route("/ui/api/obsidian/token", post(new_token))
        .route("/ui/api/obsidian/heartbeat", axum::routing::put(put_heartbeat))
        .route("/ui/api/obsidian/import-files", axum::routing::put(put_import_files))
        .route("/ui/api/obsidian/conflicts/{id}", get(conflict))
        .route("/ui/api/obsidian/kept/{name}", get(kept))
        .route("/obsidian/api/switch", post(tablet_switch))
        .route("/obsidian/api/converts", get(tablet_converts))
        .route("/obsidian/api/switch/{request}", get(tablet_switch_outcome))
        .route("/obsidian/api/archive", post(tablet_archive))
        .route("/obsidian/api/pause", post(tablet_pause))
        .route("/obsidian/api/status", get(tablet_status))
        .route("/api/v1/status", get(tablet_status))
        .route("/api/v1/pause", post(tablet_pause))
        .route("/api/v1/archive", post(tablet_archive))
        .route("/obsidian/api/health", get(|| async { Json(json!({"ok": true})) }))
}

#[cfg(test)]
mod fakecouch;
#[cfg(test)]
mod flows_test;

#[cfg(test)]
mod tests {
    #[test]
    fn a_held_switch_is_carried_out_after_the_sync_or_after_a_while() {
        use crate::hub::Traffic;
        let s = std::time::Duration::from_millis;
        // the request comes 10 s after the server started, so there is room to look back
        let at = std::time::Instant::now() + s(10_000);
        let none = Traffic::default();
        let due = |synced, t, now| super::held_due(at, synced, t, now);
        assert_eq!(due(None, none, at + s(1000)), None, "no sync yet");
        assert_eq!(due(Some(at - s(5000)), none, at + s(1000)), None, "a sync from long before the tap");
        assert_eq!(due(Some(at - s(2000)), none, at), Some("the reMarkable synced"), "the sync the menu started just before the request");
        assert_eq!(due(Some(at + s(1000)), none, at + s(1000)), Some("the reMarkable synced"), "the reMarkable synced after the tap");
        assert_eq!(due(None, none, at + super::HOLD_AT_MOST), Some("no sync came"));
        // asked for the root hash and wrote nothing: due once it stayed quiet
        let asked = Traffic { asked: Some(at - s(500)), ..none };
        assert_eq!(due(None, asked, at + s(1000)), None, "still within the quiet time");
        assert_eq!(due(None, asked, at + s(1600)), Some("the reMarkable synced with nothing new"));
        // a write after the root hash waits for the sync that ends it, and none is due while one is under way
        let wrote = Traffic { asked: Some(at - s(500)), wrote: Some(at + s(200)), writing: 0 };
        assert_eq!(due(None, wrote, at + s(5000)), None, "written, not yet synced");
        assert_eq!(due(Some(at + s(300)), wrote, at + s(5000)), Some("the reMarkable synced"), "the sync after the write");
        let busy = Traffic { writing: 1, ..wrote };
        assert_eq!(due(Some(at + s(300)), busy, at + s(5000)), None, "never while the reMarkable writes");
        // a root request after an earlier sync: that sync no longer counts, the new one has to finish or stay quiet
        let again = Traffic { asked: Some(at + s(100)), ..none };
        assert_eq!(due(Some(at - s(1000)), again, at + s(1000)), None, "a new sync has begun");
        assert_eq!(due(Some(at - s(1000)), again, at + s(2200)), Some("the reMarkable synced with nothing new"));
    }

    use super::*;

    #[test]
    fn the_menus_config_carries_the_vault_address() {
        let q = config_qml("https://cloud.example.com/obsidian", "CHANGE_ME", "obsidian@vault.invalid");
        assert!(q.contains("property string url: \"https://cloud.example.com/obsidian\""));
        assert!(q.contains("property string token: \"CHANGE_ME\""));
        assert!(q.contains("property string vaultAddress: \"obsidian@vault.invalid\""));
        assert!(!q.contains("everyDocument"), "the entry no longer reads it: {q}");
    }

    #[test]
    fn the_home_cloud_page_reads_how_the_sync_stands() {
        assert_eq!(livesync_state(false, false, false, None, None), json!({"state": "starting"}));
        assert_eq!(livesync_state(false, false, true, None, None), json!({"state": "unreachable"}));
        let then = std::time::Instant::now() - Duration::from_secs(125);
        assert_eq!(livesync_state(true, false, true, Some(then), Some(13)), json!({"state": "failed", "lastSyncAgo": 125, "generation": 13}));
        assert_eq!(livesync_state(true, true, true, Some(then), None), json!({"state": "syncing", "lastSyncAgo": 125}));
        assert_eq!(livesync_state(true, false, false, Some(then), None), json!({"state": "connected", "lastSyncAgo": 125}));
    }

    #[test]
    fn a_document_id_is_only_an_id() {
        assert_eq!(document_id("{0f3a9c1e-1111-2222-3333-444455556666}"), "0f3a9c1e-1111-2222-3333-444455556666");
        assert_eq!(document_id("abc\" level=error msg=\"made up"), "abceeeade", "nothing that could start a log line of its own");
    }

    #[test]
    fn a_document_is_switched_once_at_a_time() {
        let r = Runner::new("alice");
        let first = r.begin_switch("doc-1");
        assert!(first.is_some());
        assert!(r.begin_switch("doc-1").is_none(), "a second tap while the first is carried out");
        assert!(r.begin_switch("doc-2").is_some(), "another document is not held up");
        drop(first);
        assert!(r.begin_switch("doc-1").is_some(), "free again once the switch is over");
    }
}
