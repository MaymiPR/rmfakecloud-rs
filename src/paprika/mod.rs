//! The Paprika integration: the pantry and grocery lists of a Paprika 4 account on the reMarkable, the way the
//! rmPaprika Server does it, inside this server. The rmPaprika app on the reMarkable (an AppLoad app) draws what
//! `GET /paprika/api/state` sends and posts every change back; the server keeps Paprika's cloud in step.
//!
//! It is set up in the web ui (Integrations, then Paprika) with the account's e-mail address and password. What is
//! kept per user, in `users/<name>/paprika/`: `config.json` (the Paprika login and the hash of the app's token),
//! `state.json` (changes not sent yet, the pace Paprika asked for), `session` (Paprika's session token), and the
//! recipes read from Paprika: `recipes.json` and `photos/` (see `recipes`).
//!
//! Paprika's servers refuse clients that ask too often (HTTP 429), so Paprika is asked as little as possible: at the
//! set pace only while the app is open, at the idle pace otherwise, and not at all for a while after a 429.

pub mod client;
pub mod common_items;
pub mod model;
pub mod cook;
pub mod edit;
pub mod recipes;
pub mod scale;

use crate::api::{Web, S};
use crate::integrations::net;
use axum::body::Bytes;
use axum::extract::{Path, RawQuery, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use client::{Client, Error};
use model::{now, Core, Mark};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use crate::sync::Mutex;
use std::time::Duration;

/// After Paprika says "too many requests" it is left alone this long (seconds).
const BACKOFF: f64 = 300.0;
/// Without a 429 for this long, Paprika is asked a little more often again.
const EASE_AFTER: f64 = 1800.0;
/// Taps are sent to Paprika together after this many seconds.
const FLUSH_SECONDS: f64 = 2.0;
/// Sendings that may fail in a row before the changes are dropped: about four hours of tries.
const SEND_TRIES: u32 = 10;

/// The wait after the `n`th sending in a row failed, doubling from 30 s to about an hour; None: give up.
fn send_retry(n: u32) -> Option<f64> {
    (n < SEND_TRIES).then(|| 30.0 * f64::from(1u32 << n.saturating_sub(1).min(7)))
}
/// The app is open while it has asked for something in the last seconds; its long poll comes back every 25 s.
const WATCH_WINDOW: f64 = 90.0;
/// A second "check now" inside this window gets the current state.
const REFRESH_EVERY: f64 = 5.0;
const MAX_BODY: usize = 2_000_000;

fn default_interval() -> u64 {
    60
}
fn default_idle() -> u64 {
    900
}

#[derive(Clone, Serialize, Deserialize)]
struct Config {
    email: String,
    password: String,
    /// sha256 of the token the app on the reMarkable sends
    #[serde(default)]
    token_sha256: String,
    /// seconds between questions to Paprika while the app is open; 0: only when the app asks
    #[serde(default = "default_interval")]
    interval: u64,
    /// the same while the app is closed; 0: never
    #[serde(default = "default_idle")]
    idle: u64,
    /// an address called after a good check, at most once a minute (an Uptime Kuma push monitor, for example)
    #[serde(default)]
    heartbeat: String,
    /// "Pause everything", as on the Obsidian page: nothing is read from or sent to Paprika; changes made on the
    /// reMarkable wait. A server before this field reads the file and leaves it out.
    #[serde(default)]
    paused: bool,
}

/// How many lines of recent activity are kept, and how many the page shows (the same as the Obsidian page's).
const LOG_KEEP: usize = 30;
const LOG_SHOWN: usize = 15;

/// What a part of Paprika's data is called in the recent activity.
fn part_name(part: &str) -> &str {
    match part {
        "grocery_lists" => "the lists",
        "groceries" => "the groceries",
        "aisles" => "the aisles",
        "pantry" => "the pantry",
        "ingredients" => "the ingredients",
        other => other,
    }
}

fn changes(n: usize) -> String {
    format!("{n} {}", if n == 1 { "change" } else { "changes" })
}

/// `state`: "syncing" (Paprika is being asked or sent changes), "refused" (Paprika refused the login), "waiting"
/// (Paprika asked for fewer requests), "unreachable" (the last check failed otherwise), "connected", or "starting"
/// (no check yet); `lastSyncAgo`: seconds since the last good check.
fn home_cloud_state(busy: bool, refused: bool, waiting: bool, failed: bool, ago: Option<f64>) -> Value {
    let state = if busy {
        "syncing"
    } else if refused {
        "refused"
    } else if waiting {
        "waiting"
    } else if failed {
        "unreachable"
    } else if ago.is_some() {
        "connected"
    } else {
        "starting"
    };
    let mut v = json!({"state": state});
    if let Some(a) = ago {
        v["lastSyncAgo"] = (a.max(0.0) as u64).into();
    }
    v
}

/// A number of seconds: 0 means never, anything else is at least `least`.
fn pace(value: u64, least: u64) -> u64 {
    if value == 0 {
        0
    } else {
        value.max(least)
    }
}

use crate::util::sha256_hex as sha256;

pub struct Runner {
    uid: String,
    /// what the account's integrations may reach: the heartbeat's address and the photos' are held to it
    reach: net::Reach,
    client: Client,
    core: Mutex<Core>,
    cfg: Mutex<Config>,
    /// one thing at a time talks to Paprika
    net: tokio::sync::Mutex<()>,
    /// counts the changes of what the app shows; wakes the requests that wait for one
    changed: tokio::sync::watch::Sender<u64>,
    wake: tokio::sync::Notify,
    stop: AtomicBool,
    /// when the app last asked for anything
    seen: Mutex<f64>,
    /// what went wrong at the last check, for the settings page
    error: Mutex<Option<String>>,
    /// Paprika refused the login: it is not tried again until someone asks
    login_refused: AtomicBool,
    /// after a failure: no check, and no sending, before these times
    retry_at: Mutex<(f64, f64)>,
    /// sendings that failed in a row
    send_failures: std::sync::atomic::AtomicU32,
    beat: Mutex<Option<std::time::Instant>>,
    /// when the last check finished without an error (since the server started)
    synced: Mutex<Option<f64>>,
    /// the number of the last `state.json` written, so an older one never overwrites a newer one
    written: Mutex<u64>,
    /// the recipes, read only
    library: Mutex<recipes::Library>,
    /// the timers started on the reMarkable; kept here only
    timers: Mutex<cook::Timers>,
    /// the recent activity the page shows: "HH:MM:SS" and one sentence, never a list's contents or the account
    log: Mutex<std::collections::VecDeque<String>>,
}

pub struct Manager {
    st: Arc<crate::storage::Storage>,
    /// Paprika's address; another one only in tests
    api: Mutex<String>,
    runners: Mutex<HashMap<String, Arc<Runner>>>,
}

impl Runner {
    /// Whether "Pause everything" is on.
    fn paused(&self) -> bool {
        self.cfg.lock().paused
    }

    /// A line for the recent activity, and for the log. The same sentence again in a row only moves its time.
    fn say(&self, msg: &str) {
        tracing::info!("paprika ({}): {msg}", self.uid);
        let line = format!("{} {msg}", chrono::Local::now().format("%H:%M:%S"));
        let mut log = self.log.lock();
        if log.back().is_some_and(|last| last.get(9..) == Some(msg)) {
            log.pop_back();
        }
        log.push_back(line);
        while log.len() > LOG_KEEP {
            log.pop_front();
        }
    }

    fn publish(&self, core: &mut Core) {
        if core.rebuild() {
            self.changed.send_modify(|n| *n += 1);
        }
    }

    /// Writes `state.json` when it changed. The lists are locked only while it is put together, not while the disk
    /// works.
    fn persist(&self) {
        let unsaved = self.core.lock().unsaved();
        if let Some(u) = unsaved {
            let seq = u.seq;
            if !u.write(&self.written) {
                self.core.lock().unwritten(seq);
            }
        }
    }

    fn watching(&self) -> bool {
        now() - *self.seen.lock() < WATCH_WINDOW
    }

    /// The pace while the app is open: the set one, or slower when Paprika asked for fewer requests.
    fn interval(&self, core: &Core) -> u64 {
        pace(self.cfg.lock().interval, 15).max(core.state.interval)
    }

    /// Whether it is time to ask Paprika if anything changed: only as often as someone can benefit.
    fn due(&self, t: f64) -> bool {
        if self.paused() || self.login_refused.load(Ordering::SeqCst) || t < self.retry_at.lock().0 {
            return false;
        }
        let mut core = self.core.lock();
        if t < core.state.pause_until {
            return false;
        }
        // a read of the recipes goes on a few seconds after the last batch
        if self.library.lock().reading() && t - core.state.checked >= 5.0 {
            return true;
        }
        if !core.ready() || core.state.checked == 0.0 {
            return true;
        }
        let (set, idle) = {
            let c = self.cfg.lock();
            (pace(c.interval, 15), pace(c.idle, 60))
        };
        let watched = self.watching();
        let every = match (watched, set) {
            (true, 0) => 0,
            (true, _) => self.interval(&core),
            (false, _) => idle,
        };
        if core.watched != Some(watched) {
            core.watched = Some(watched);
            let how = if every > 0 { format!("every {every}s") } else if watched { "only when the app asks".into() } else { "only when the app opens again".into() };
            tracing::debug!("paprika ({}): the app is {}: asking Paprika {how}", self.uid, if watched { "open" } else { "closed" });
        }
        every > 0 && t - core.state.checked >= every as f64
    }

    /// After a 429 Paprika is asked less often. That is undone 15 s at a time, one step for every half hour without
    /// another 429.
    fn ease_off(&self, core: &mut Core, t: f64) {
        let set = pace(self.cfg.lock().interval, 15);
        if core.state.interval <= set {
            return;
        }
        if t - core.state.pause_until.max(core.state.eased) >= EASE_AFTER {
            core.state.interval = set.max(core.state.interval - 15);
            core.state.eased = t;
            tracing::info!("paprika ({}): no complaints from Paprika for a while; asking every {}s again", self.uid, core.state.interval);
        }
    }

    /// Paprika said HTTP 429: it is left alone for five minutes and asked 15 s less often after that (up to 2 min).
    fn too_many(&self) {
        let interval = {
            let mut core = self.core.lock();
            core.state.pause_until = now() + BACKOFF;
            core.state.interval = (self.interval(&core) + 15).min(120);
            core.state.interval
        };
        self.persist();
        tracing::warn!("paprika ({}): Paprika says too many requests; leaving it alone for 5 minutes, then asking every {interval}s", self.uid);
    }

    /// Asks Paprika what changed and downloads only the lists whose counter moved.
    async fn check(&self) -> Result<(), Error> {
        let _net = self.net.lock().await;
        {
            let mut core = self.core.lock();
            let t = now();
            core.state.checked = t;
            self.ease_off(&mut core, t);
        }
        let status = self.client.status().await?;
        let stale = self.core.lock().stale(&status);
        let mut fetched = Vec::new();
        for part in stale {
            fetched.push((part, self.client.part(part).await?));
        }
        if fetched.is_empty() {
            self.say("Read Paprika: nothing changed");
        } else {
            let names: Vec<&str> = fetched.iter().map(|(part, _)| part_name(part)).collect();
            self.say(&format!("Read Paprika: {} changed", names.join(", ")));
        }
        {
            let mut core = self.core.lock();
            for (part, records) in fetched {
                core.store(part, records, &status);
            }
            self.publish(&mut core);
        }
        // usually nothing: a check changes the state only when the pace eases off
        self.persist();
        self.read_recipes(&status).await
    }

    /// Reads what changed of the recipes: the index when a counter moved, then a batch of the recipes whose hash
    /// changed. A failure other than a 429 or a refused login leaves the lists alone and the recipes as they were.
    async fn read_recipes(&self, status: &Value) -> Result<(), Error> {
        let t = now();
        let (index_due, skip) = {
            let lib = self.library.lock();
            (lib.index_due(status, t), lib.recently_failed(t))
        };
        if skip {
            return Ok(());
        }
        match self.fetch_recipes(status, index_due).await {
            Err(Error::Other(m)) => {
                tracing::warn!("paprika ({}): the recipes were not read: {m}", self.uid);
                self.library.lock().failed = Some((now(), m));
                Ok(())
            }
            other => other,
        }
    }

    async fn fetch_recipes(&self, status: &Value, index_due: bool) -> Result<(), Error> {
        if index_due {
            let categories = self.client.categories().await?;
            let cookbooks = self.client.cookbooks().await?;
            let index = self.client.recipe_index().await?;
            let mut lib = self.library.lock();
            lib.set_index(status, categories, cookbooks, &index, now());
            lib.save();
            let todo = lib.todo(usize::MAX).len();
            if todo > 0 {
                tracing::info!("paprika ({}): {todo} of {} recipes to read", self.uid, index.len());
            }
        }
        let todo = self.library.lock().todo(recipes::BATCH);
        for uid in &todo {
            let recipe = self.client.recipe(uid).await?;
            let url = self.library.lock().photo_due(&recipe);
            let mut pngs = None;
            if let Some(url) = url {
                match self.client.photo(&url).await {
                    Ok(bytes) => match tokio::task::spawn_blocking(move || recipes::grey_pngs(&bytes)).await {
                        Ok(Ok(p)) => pngs = Some(p),
                        Ok(Err(e)) => tracing::warn!("paprika ({}): a recipe's photo could not be read: {e}", self.uid),
                        Err(e) => tracing::warn!("paprika ({}): a recipe's photo could not be made: {e}", self.uid),
                    },
                    Err(e) => tracing::warn!("paprika ({}): a recipe's photo: {e}", self.uid),
                }
            }
            self.library.lock().put(recipe, pngs);
            // Paprika is asked gently, one recipe at a time
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        if !todo.is_empty() {
            self.library.lock().save();
        }
        Ok(())
    }

    /// A check, with what its failure means for the next ones.
    async fn checked(&self) -> Result<(), Error> {
        let res = self.check().await;
        match &res {
            Ok(()) => {
                *self.error.lock() = None;
                *self.synced.lock() = Some(now());
                self.login_refused.store(false, Ordering::SeqCst);
            }
            Err(Error::RateLimited) => {
                self.too_many();
                self.say("Failed: Paprika asked for fewer requests. It is asked again in a few minutes");
                *self.error.lock() = Some("Paprika asked for fewer requests; it is checked again in a few minutes".into());
            }
            Err(Error::Login(m)) => {
                self.say("Failed: Paprika refused the login. Change it under Account");
                self.login_refused.store(true, Ordering::SeqCst);
                *self.error.lock() = Some(format!("{m}. Enter the Paprika login again under Integrations"));
                tracing::warn!("paprika ({}): {m}; not trying again until the login is entered again", self.uid);
            }
            Err(Error::Other(m)) => {
                self.say("Failed: Paprika could not be read. It is tried again in a minute");
                self.retry_at.lock().0 = now() + 60.0;
                *self.error.lock() = Some(m.clone());
                tracing::warn!("paprika ({}): {m}", self.uid);
            }
        }
        res
    }

    /// Sends the queued changes, one upload per kind, and tells Paprika's apps to fetch them. Each kind is read
    /// from Paprika again first, and only the fields changed here are written over its fresh copy (`Core::merge`).
    async fn flush(&self) -> Result<(), Error> {
        let _net = self.net.lock().await;
        // a new list goes first, so the items on it find it
        let queued_now: Vec<(&'static str, Vec<Value>)> = {
            let core = self.core.lock();
            ["grocery_lists", "groceries", "pantry"].into_iter().map(|part| (part, core.pending_of(part))).collect()
        };
        let mut sent_any = false;
        for (part, queued) in queued_now {
            if queued.is_empty() {
                continue;
            }
            let fresh = self.client.part(part).await?;
            let merged = self.core.lock().merge(part, &fresh);
            if merged.dropped > 0 {
                self.say(&format!("{} to {} not sent: Paprika's copy changed since", changes(merged.dropped), part_name(part)));
                let mut core = self.core.lock();
                self.publish(&mut core);
            }
            if !merged.send.is_empty() {
                match part {
                    "pantry" => self.client.save_pantry(&merged.send).await?,
                    "grocery_lists" => self.client.save_grocery_lists(&merged.send).await?,
                    _ => self.client.save_groceries(&merged.send).await?,
                }
                self.core.lock().sent(part, &merged.send);
                self.say(&format!("Sent {} to {}", changes(merged.send.len()), part_name(part)));
                sent_any = true;
            }
            self.persist();
        }
        if sent_any {
            if let Err(e) = self.client.notify().await {
                tracing::debug!("paprika ({}): Paprika's apps were not told to sync: {e}", self.uid);
            }
        }
        Ok(())
    }

    /// Once a second: queued changes go out when they have waited a moment, so a run of taps is one upload; then
    /// Paprika is asked for changes when that is due.
    async fn step(&self) {
        let t = now();
        let send = {
            let core = self.core.lock();
            !self.paused() && core.pending_since.is_some_and(|since| t - since >= FLUSH_SECONDS) && t >= core.state.pause_until && t >= self.retry_at.lock().1
        };
        if send {
            match self.flush().await {
                Ok(()) => self.send_failures.store(0, Ordering::SeqCst),
                Err(Error::RateLimited) => self.too_many(),
                Err(e) => {
                    // tried again later and later; after the last try the changes are dropped and the page says so
                    let n = self.send_failures.fetch_add(1, Ordering::SeqCst) + 1;
                    if let Some(wait) = send_retry(n) {
                        self.retry_at.lock().1 = now() + wait;
                        tracing::warn!("paprika ({}): sending to Paprika failed, trying again in {wait:.0} s: {e}", self.uid);
                        self.say(&format!("Failed: changes could not be sent to Paprika. Tried again in {wait:.0} s"));
                    } else {
                        self.send_failures.store(0, Ordering::SeqCst);
                        let dropped = {
                            let mut core = self.core.lock();
                            let d = core.give_up();
                            self.publish(&mut core);
                            d
                        };
                        self.persist();
                        tracing::warn!("paprika ({}): sending to Paprika failed {n} times; {dropped} change(s) dropped: {e}", self.uid);
                        self.say(&format!("Failed: {} from the reMarkable could not be sent to Paprika and were dropped", changes(dropped)));
                        *self.error.lock() = Some(format!("{dropped} change(s) from the reMarkable could not be sent to Paprika and were dropped: {e}"));
                    }
                }
            }
        }
        if self.due(now()) && self.checked().await.is_ok() {
            let url = self.cfg.lock().heartbeat.clone();
            let due = self.beat.lock().is_none_or(|b| b.elapsed() >= Duration::from_secs(60));
            if !url.is_empty() && due {
                *self.beat.lock() = Some(std::time::Instant::now());
                let reach = self.reach;
                tokio::spawn(async move {
                    let sent = match net::check_url(&url, reach).and_then(|()| net::client(false, reach, Duration::from_secs(10))) {
                        Ok(http) => http.get(&url).send().await.map(|_| ()).map_err(|e| e.without_url().to_string()),
                        Err(e) => Err(e.to_string()),
                    };
                    if let Err(e) = sent {
                        tracing::warn!("paprika: the heartbeat address did not answer: {e}");
                    }
                });
            }
        }
    }
}

impl Manager {
    pub fn new(st: Arc<crate::storage::Storage>) -> Arc<Manager> {
        let api = std::env::var("RM_PAPRIKA_API").ok().filter(|a| !a.is_empty()).unwrap_or_else(|| client::DEFAULT_API.to_string());
        Arc::new(Manager { st, api: Mutex::new(api), runners: Mutex::new(HashMap::new()) })
    }

    #[cfg(test)]
    pub fn set_api(&self, api: &str) {
        *self.api.lock() = api.to_string();
    }

    fn dir(&self, uid: &str) -> anyhow::Result<PathBuf> {
        Ok(self.st.user_path(uid)?.join("paprika"))
    }

    fn config(&self, uid: &str) -> Option<Config> {
        crate::kept::load(&self.dir(uid).ok()?.join("config.json")).ok().flatten()
    }

    /// Whether the user set up Paprika.
    pub fn connected(&self, uid: &str) -> bool {
        self.config(uid).is_some()
    }

    fn save_config(&self, uid: &str, c: &Config) -> anyhow::Result<()> {
        let dir = self.dir(uid)?;
        std::fs::create_dir_all(&dir)?;
        // write_atomic makes it 0600
        crate::storage::write_atomic(&dir.join("config.json"), &serde_json::to_vec_pretty(c)?)?;
        if let Some(r) = self.runner(uid) {
            *r.cfg.lock() = c.clone();
        }
        Ok(())
    }

    /// "Pause everything" on or off for an account, from the Paprika page or the reMarkable's Home cloud panel: kept in
    /// config.json, said in the recent activity when it turns, and the sync woken. None without Paprika set up.
    pub fn set_paused(&self, uid: &str, paused: bool) -> Option<anyhow::Result<bool>> {
        let mut cfg = self.config(uid)?;
        if cfg.paused == paused {
            return Some(Ok(paused));
        }
        cfg.paused = paused;
        if let Err(e) = self.save_config(uid, &cfg) {
            return Some(Err(e));
        }
        if let Some(r) = self.runner(uid) {
            r.say(if paused { "Paused" } else { "No longer paused" });
            r.wake.notify_one();
        }
        Some(Ok(paused))
    }

    /// What the integrations of the account may reach; an account that can not be read reaches only public addresses.
    fn reach(&self, uid: &str) -> net::Reach {
        self.st.get_user(uid).map(|u| net::Reach::of(&u)).unwrap_or(net::Reach::PUBLIC)
    }

    fn runner(&self, uid: &str) -> Option<Arc<Runner>> {
        self.runners.lock().get(uid).cloned()
    }

    /// How the account's Paprika sync stands, for the reMarkable's Home cloud page; None without Paprika connected.
    /// Kinds of state only, never Paprika's own words, so nothing in it names the account. `paused` is "Pause
    /// everything" on the Paprika page, beside `state` rather than one of its values, so a panel from before it
    /// still reads `state` as it did.
    pub fn home_cloud(&self, uid: &str) -> Option<Value> {
        let r = self.runner(uid)?;
        let t = now();
        let pause_until = r.core.lock().state.pause_until;
        let failed = r.error.lock().is_some();
        let synced = *r.synced.lock();
        let busy = r.net.try_lock().is_err();
        let mut v = home_cloud_state(busy, r.login_refused.load(Ordering::SeqCst), t < pause_until, failed, synced.map(|s| t - s));
        v["paused"] = r.paused().into();
        Some(v)
    }

    /// The account whose app token this is.
    fn by_token(&self, token: &str) -> Option<Arc<Runner>> {
        if token.len() < 32 {
            return None;
        }
        let hash = sha256(token);
        self.runners.lock().values().find(|r| r.cfg.lock().token_sha256 == hash).cloned()
    }

    /// Starts the integration of every user who set it up.
    pub fn start(self: &Arc<Self>) {
        for u in self.st.get_users().unwrap_or_default() {
            if let Some(cfg) = self.config(&u.id) {
                self.launch(&u.id, cfg);
            }
        }
    }

    fn launch(self: &Arc<Self>, uid: &str, cfg: Config) {
        let dir = self.dir(uid).unwrap_or_default();
        let core = match Core::load(dir.join("state.json")) {
            Ok(c) => c,
            Err(e) => {
                tracing::error!("paprika ({uid}): not started, so that the edits not yet sent are kept: {e}");
                return;
            }
        };
        let reach = self.reach(uid);
        let client = Client::new(&self.api.lock(), &cfg.email, &cfg.password, Some(dir.join("session")), reach);
        let r = Arc::new(Runner {
            uid: uid.to_string(),
            reach,
            client,
            core: Mutex::new(core),
            cfg: Mutex::new(cfg),
            net: tokio::sync::Mutex::new(()),
            changed: tokio::sync::watch::channel(0).0,
            wake: tokio::sync::Notify::new(),
            stop: AtomicBool::new(false),
            seen: Mutex::new(0.0),
            error: Mutex::new(None),
            login_refused: AtomicBool::new(false),
            retry_at: Mutex::new((0.0, 0.0)),
            send_failures: Default::default(),
            beat: Mutex::new(None),
            synced: Mutex::new(None),
            written: Mutex::new(0),
            library: Mutex::new(recipes::Library::load(&dir)),
            timers: Mutex::new(cook::Timers::load(&dir)),
            log: Mutex::new(std::collections::VecDeque::new()),
        });
        if let Some(old) = self.runners.lock().insert(uid.to_string(), r.clone()) {
            old.stop.store(true, Ordering::SeqCst);
            old.wake.notify_one();
        }
        tokio::spawn(async move {
            tracing::info!("paprika ({}): started", r.uid);
            while !r.stop.load(Ordering::SeqCst) {
                crate::supervise::pass("paprika", r.step()).await;
                tokio::select! { _ = r.wake.notified() => {}, _ = tokio::time::sleep(Duration::from_secs(1)) => {} }
            }
            tracing::info!("paprika ({}): stopped", r.uid);
        });
    }

    fn stop(&self, uid: &str) {
        if let Some(r) = self.runners.lock().remove(uid) {
            r.stop.store(true, Ordering::SeqCst);
            r.wake.notify_one();
        }
    }
}

// ---------------------------------------------------------------- the app on the reMarkable

/// An answer the app shows in its header: {"ok": false, "error"}.
struct ApiError(StatusCode, String);

fn refuse(code: StatusCode, msg: impl Into<String>) -> ApiError {
    ApiError(code, msg.into())
}

fn reply(code: StatusCode, body: Value) -> Response {
    (code, [(header::CACHE_CONTROL, "no-store")], Json(body)).into_response()
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        reply(self.0, json!({"ok": false, "error": self.1}))
    }
}

/// A text field of the request: present and not blank, unless it may be left out.
fn need<'a>(body: &'a Value, key: &str, optional: bool) -> Result<Option<&'a str>, ApiError> {
    match body.get(key) {
        None | Some(Value::Null) if optional => Ok(None),
        Some(Value::String(v)) if !v.trim().is_empty() => Ok(Some(v)),
        _ => Err(refuse(StatusCode::BAD_REQUEST, format!("\"{key}\" is missing or has the wrong type"))),
    }
}

fn text<'a>(body: &'a Value, key: &str) -> Result<&'a str, ApiError> {
    Ok(need(body, key, false)?.unwrap_or(""))
}

fn cut(s: &str, n: usize) -> String {
    s.trim().chars().take(n).collect()
}

fn section_of<'a>(core: &Core, body: &'a Value, key: &str) -> Result<&'a str, ApiError> {
    let section = text(body, key)?;
    if !core.has_section(section) {
        return Err(refuse(StatusCode::NOT_FOUND, "no such list"));
    }
    Ok(section)
}

fn list_of<'a>(core: &Core, body: &'a Value, key: &str) -> Result<&'a str, ApiError> {
    let list = text(body, key)?;
    if !core.has_list(list) {
        return Err(refuse(StatusCode::NOT_FOUND, "no such list"));
    }
    Ok(list)
}

impl Runner {
    fn done(&self, core: &mut Core, summary: &str) -> Value {
        self.publish(core);
        if !summary.is_empty() {
            tracing::info!("paprika ({}): from the app: {summary}", self.uid);
        }
        self.wake.notify_one();
        json!({"ok": true, "summary": summary, "state": core.snapshot()})
    }

    /// The lists, once Paprika has been read.
    fn lists(&self) -> Result<crate::sync::MutexGuard<'_, Core>, ApiError> {
        let core = self.core.lock();
        if !core.ready() {
            return Err(refuse(StatusCode::SERVICE_UNAVAILABLE, "the server has not read Paprika yet; try again in a moment"));
        }
        Ok(core)
    }

    /// Runs marks and added items through the rules and answers with the new state.
    fn act(&self, core: &mut Core, ticks: &[Mark], adds: &[(Option<String>, String)]) -> Value {
        let summary = core.apply(&ticks.iter().cloned().collect::<BTreeSet<_>>(), adds);
        self.done(core, &summary)
    }

    async fn post(&self, path: &str, body: &Value) -> Result<Value, ApiError> {
        let mark = |a: &str, b: &str| (a.to_string(), b.to_string());
        match path {
            "toggle" => {
                let mut core = self.lists()?;
                let (section, uid) = (section_of(&core, body, "section")?, text(body, "uid")?);
                let wanted = match body.get("value") {
                    None | Some(Value::Null) => None,
                    Some(Value::Bool(b)) => Some(*b),
                    _ => return Err(refuse(StatusCode::BAD_REQUEST, "\"value\" is missing or has the wrong type")),
                };
                // "value" says what the tick becomes, so a request that is sent twice does no harm
                if wanted.is_some_and(|w| core.ticked(section, uid).is_none_or(|now| now == w)) {
                    return Ok(json!({"ok": true, "summary": "", "state": core.snapshot()}));
                }
                Ok(self.act(&mut core, &[mark(section, uid)], &[]))
            }
            "edit" | "delete" => {
                let mut core = self.lists()?;
                let (section, uid) = (section_of(&core, body, "section")?, text(body, "uid")?);
                let name = need(body, "name", true)?.map(|n| cut(n, 120));
                let quantity = match body.get("quantity") {
                    None | Some(Value::Null) => None,
                    Some(Value::String(q)) => Some(cut(q, 60)),
                    _ => return Err(refuse(StatusCode::BAD_REQUEST, "\"quantity\" has the wrong type")),
                };
                let summary = core.change_item(section, uid, name.as_deref(), quantity.as_deref(), path == "delete").ok_or_else(|| refuse(StatusCode::NOT_FOUND, "no such item"))?;
                Ok(self.done(&mut core, summary))
            }
            "move" => {
                let mut core = self.lists()?;
                let from = section_of(&core, body, "from")?;
                let action = if from == "pantry" { model::ACTION_TO_GROCERIES } else { model::ACTION_TO_PANTRY };
                Ok(self.act(&mut core, &[mark(from, action)], &[]))
            }
            "remove" => {
                let mut core = self.lists()?;
                let from = section_of(&core, body, "from")?;
                Ok(self.act(&mut core, &[mark(from, model::ACTION_REMOVE)], &[]))
            }
            // a small edit to a recipe, saved to Paprika at once
            "recipe/edit" => self.edit_recipe(body).await,
            // a recipe's chosen lines onto a grocery list: a write to Paprika, like adding a typed item
            "recipe/groceries" => {
                let uid = text(body, "uid")?;
                let factor = body["scale"].as_str().and_then(scale::factor).unwrap_or(1.0);
                let units = body["units"].as_str().unwrap_or("");
                let chosen: BTreeSet<usize> = body["items"].as_array().ok_or_else(|| refuse(StatusCode::BAD_REQUEST, "\"items\" is missing"))?.iter().filter_map(|v| v.as_u64()).map(|v| v as usize).collect();
                let (name, lines) = self.library.lock().grocery_lines(uid, factor, units).ok_or_else(|| refuse(StatusCode::NOT_FOUND, "no such recipe"))?;
                let mut core = self.lists()?;
                // "newList": a list named after the recipe, made when there is none, instead of a chosen one
                let list = if body["newList"] == true { core.list_named(&cut(&name, 120)) } else { list_of(&core, body, "list")?.to_string() };
                let picked: Vec<(String, String)> = lines.into_iter().filter(|(i, ..)| chosen.contains(i)).map(|(_, line, ing)| (cut(&line, 120), ing)).collect();
                let summary = core.add_lines(&list, &picked, (&name, uid));
                let mut v = self.done(&mut core, &summary);
                v["list"] = list.into();
                Ok(v)
            }
            "add" => {
                let mut core = self.lists()?;
                // "list" is a grocery list's key or "pantry"; without it the item goes onto the default list
                let list = match need(body, "list", true)? {
                    Some("pantry") => Some("pantry".to_string()),
                    Some(_) => Some(list_of(&core, body, "list")?.to_string()),
                    None => None,
                };
                let name = cut(text(body, "name")?, 120);
                Ok(self.act(&mut core, &[], &[(list, name)]))
            }
            // what the app up to 1.0.0-rc.1 still asks for
            "write" | "review" => Err(refuse(StatusCode::GONE, "Adding with the pen was removed. Type the item, and install the current rmPaprika app")),
            "refresh" => self.refresh().await,
            _ => Err(refuse(StatusCode::NOT_FOUND, "no such address")),
        }
    }

    /// Reads the recipe from Paprika again, changes one field, and saves it back with a new hash. Answers with the
    /// recipe as the app shows it, at the scale and units it asked for.
    async fn edit_recipe(&self, body: &Value) -> Result<Value, ApiError> {
        let uid = text(body, "uid")?;
        let change = edit::parse(body).map_err(|e| refuse(StatusCode::BAD_REQUEST, e))?;
        if self.library.lock().detail(uid, 1.0, "").is_none() {
            return Err(refuse(StatusCode::NOT_FOUND, "no such recipe"));
        }
        if self.paused() {
            return Err(refuse(StatusCode::CONFLICT, "The sync with Paprika is paused on the server. Try the edit once it is on again"));
        }
        if now() < self.core.lock().state.pause_until {
            return Err(refuse(StatusCode::TOO_MANY_REQUESTS, "Paprika asked for a pause; try the edit again in a few minutes"));
        }
        let unreachable = |e: Error| match e {
            Error::RateLimited => refuse(StatusCode::TOO_MANY_REQUESTS, "Paprika says too many requests; try the edit again in a few minutes"),
            Error::Login(_) => refuse(StatusCode::BAD_GATEWAY, "Paprika refused the login. Enter it again in the web ui, under Integrations"),
            Error::Other(e) => refuse(StatusCode::BAD_GATEWAY, format!("could not reach Paprika: {e}")),
        };
        let mut recipe = self.client.recipe(uid).await.map_err(unreachable)?;
        if recipe["in_trash"] == true {
            return Err(refuse(StatusCode::CONFLICT, "This recipe is in Paprika's trash"));
        }
        let known = self.library.lock().category_uids();
        edit::apply(&mut recipe, &change, &known).map_err(|e| refuse(StatusCode::CONFLICT, e))?;
        edit::rehash(&mut recipe);
        let mut sent = recipe.clone();
        if let Some(o) = sent.as_object_mut() {
            o.remove("photo_url");
        }
        self.client.save_recipe(uid, &sent).await.map_err(unreachable)?;
        if let Err(e) = self.client.notify().await {
            tracing::warn!("paprika ({}): the edit is saved, but Paprika's apps were not told: {e}", self.uid);
        }
        self.say(&format!("Saved a recipe's {} from the app to Paprika", edit::what(&change)));
        let factor = body["scale"].as_str().and_then(scale::factor).unwrap_or(1.0);
        let units = body["units"].as_str().filter(|u| matches!(*u, "us" | "metric")).unwrap_or_default();
        let mut lib = self.library.lock();
        lib.edited(recipe);
        Ok(json!({"ok": true, "recipe": lib.detail(uid, factor, units)}))
    }

    /// Checks Paprika now, whatever the regular pace is: for "I just changed something on my phone" and for the
    /// moment the app opens.
    async fn refresh(&self) -> Result<Value, ApiError> {
        // paused: the app gets what the server has, and Paprika is not asked
        if self.paused() {
            return Ok(json!({"ok": true, "summary": "", "state": self.core.lock().snapshot()}));
        }
        let (paused, checked) = {
            let core = self.core.lock();
            (now() < core.state.pause_until, core.state.checked)
        };
        if paused {
            return Err(refuse(StatusCode::TOO_MANY_REQUESTS, "Paprika asked for a pause; it will be checked again when that ends"));
        }
        if now() - checked >= REFRESH_EVERY {
            match self.checked().await {
                Ok(()) => {}
                Err(Error::RateLimited) => return Err(refuse(StatusCode::TOO_MANY_REQUESTS, "Paprika says too many requests; leaving it alone for a few minutes")),
                Err(Error::Login(_)) => return Err(refuse(StatusCode::BAD_GATEWAY, "Paprika refused the login. Enter it again in the web ui, under Integrations")),
                Err(Error::Other(e)) => return Err(refuse(StatusCode::BAD_GATEWAY, format!("could not reach Paprika: {e}"))),
            }
        }
        Ok(json!({"ok": true, "summary": "", "state": self.core.lock().snapshot()}))
    }
}

/// The timers as the app shows them.
fn timers_answer(r: &Runner) -> Value {
    r.timers.lock().list(cook::now_ms())
}

fn runner_of(app: &S, headers: &HeaderMap) -> Result<Arc<Runner>, ApiError> {
    let token = headers.get(header::AUTHORIZATION).and_then(|h| h.to_str().ok()).and_then(|h| h.strip_prefix("Bearer ")).unwrap_or("").trim();
    app.paprika.by_token(token).ok_or_else(|| {
        // the tablet link shows a token refused again and again on the tablet's page
        crate::link::note_refused("rmpaprika");
        refuse(StatusCode::UNAUTHORIZED, "missing or wrong token")
    })
}

/// GET /paprika/api/state: the pantry and lists as the app draws them. With `?version=V&wait=25` the answer waits up
/// to 25 s until it differs from V (long polling: the app asks again as soon as it answers).
async fn tablet_get(State(app): State<S>, Path(path): Path<String>, RawQuery(query): RawQuery, headers: HeaderMap) -> Response {
    let r = match runner_of(&app, &headers) {
        Ok(r) => r,
        Err(e) => return e.into_response(),
    };
    *r.seen.lock() = now();
    let params: HashMap<String, String> = query
        .as_deref()
        .unwrap_or("")
        .split('&')
        .filter(|p| !p.is_empty())
        .map(|pair| {
            let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
            (k.to_string(), urlencoding::decode(&v.replace('+', " ")).map(|c| c.into_owned()).unwrap_or_default())
        })
        .collect();
    let param = |k: &str| params.get(k).map(String::as_str).unwrap_or("");
    match path.split_once('/') {
        None if path == "timers" => return reply(StatusCode::OK, timers_answer(&r)),
        None if path == "recipes" => return reply(StatusCode::OK, r.library.lock().list(param("view"), param("sort"), param("q"), param("cookbook"))),
        // the "add to groceries" sheet: each line with its aisle, and whether the pantry or the list has it already
        Some(("recipe", rest)) if rest.ends_with("/groceries") => {
            let uid = rest.trim_end_matches("/groceries");
            let factor = scale::factor(param("scale")).unwrap_or(1.0);
            let Some((_, lines)) = r.library.lock().grocery_lines(uid, factor, param("units")) else {
                return refuse(StatusCode::NOT_FOUND, "no such recipe").into_response();
            };
            let core = r.core.lock();
            if !core.ready() {
                return refuse(StatusCode::SERVICE_UNAVAILABLE, "the server has not read Paprika yet; try again in a moment").into_response();
            }
            let lists = core.grocery_lists();
            let list = Some(param("list")).filter(|l| core.has_list(l)).map(str::to_string).or_else(|| lists.first().map(|l| l["uid"].as_str().unwrap_or("").to_string())).unwrap_or_default();
            return reply(StatusCode::OK, json!({"ok": true, "list": list, "lists": lists, "items": core.grocery_plan(&list, &lines)}));
        }
        Some(("recipe", uid)) => {
            let factor = scale::factor(param("scale")).unwrap_or(1.0);
            let units = match param("units") {
                u @ ("us" | "metric") => u,
                _ => "",
            };
            return match r.library.lock().detail(uid, factor, units) {
                Some(d) => reply(StatusCode::OK, d),
                None => refuse(StatusCode::NOT_FOUND, "no such recipe").into_response(),
            }
        }
        Some(("photo", uid)) => {
            let size = if param("size") == "s" { "s" } else { "l" };
            return match r.library.lock().photo(uid, size) {
                Some(png) => {
                    use base64::Engine;
                    reply(StatusCode::OK, json!({"ok": true, "data": format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(png))}))
                }
                None => refuse(StatusCode::NOT_FOUND, "no photo").into_response(),
            };
        }
        _ if path != "state" => return refuse(StatusCode::NOT_FOUND, "no such address").into_response(),
        _ => {}
    }
    let version = Some(param("version").to_string()).filter(|v| !v.is_empty());
    let wait = param("wait").parse::<f64>().ok().filter(|w| w.is_finite()).unwrap_or(0.0).clamp(0.0, 55.0);
    if let (Some(version), true) = (version, wait > 0.0) {
        let mut rx = r.changed.subscribe();
        let differs = || r.core.lock().version.as_deref() != Some(&version);
        let _ = tokio::time::timeout(Duration::from_secs_f64(wait), async {
            while !differs() {
                if rx.changed().await.is_err() {
                    return;
                }
            }
        })
        .await;
        *r.seen.lock() = now();
    }
    r.wake.notify_one();
    let mut snapshot = r.core.lock().snapshot();
    {
        let lib = r.library.lock();
        // the app reads the library again when its version moved
        snapshot["recipes"] = json!({"version": lib.generation, "reading": lib.reading()});
        snapshot["timers"] = json!({"version": r.timers.lock().version});
    }
    reply(StatusCode::OK, snapshot)
}

/// POST /paprika/api/<change>: every change answers with {"ok", "summary", "state"}. The change shows in "state" at
/// once and is sent to Paprika a moment later, together with any other taps.
async fn tablet_post(State(app): State<S>, Path(path): Path<String>, headers: HeaderMap, body: Bytes) -> Response {
    let r = match runner_of(&app, &headers) {
        Ok(r) => r,
        Err(e) => return e.into_response(),
    };
    if body.len() > MAX_BODY {
        return refuse(StatusCode::PAYLOAD_TOO_LARGE, "request too large").into_response();
    }
    let body: Value = match serde_json::from_slice(if body.is_empty() { b"{}" } else { &body }) {
        Ok(v @ Value::Object(_)) => v,
        Ok(_) => return refuse(StatusCode::BAD_REQUEST, "the body must be a JSON object").into_response(),
        Err(_) => return refuse(StatusCode::BAD_REQUEST, "the body is not valid JSON for this address").into_response(),
    };
    *r.seen.lock() = now();
    // a timer: kept here and never sent to Paprika; the answer is every timer
    if let Some(what) = path.strip_prefix("timers/") {
        let changed = r.timers.lock().change(what, &body, cook::now_ms());
        return match changed {
            Ok(()) => reply(StatusCode::OK, timers_answer(&r)),
            Err(e) => refuse(if e == "no such timer" { StatusCode::NOT_FOUND } else { StatusCode::BAD_REQUEST }, &e).into_response(),
        };
    }
    // crossing off an ingredient or highlighting a step is kept here and never sent to Paprika
    if path == "recipe/mark" {
        let index = |k: &str| body.get(k).and_then(Value::as_u64).map(|i| i as usize);
        let mut lib = r.library.lock();
        let marks = lib.mark(body["uid"].as_str().unwrap_or(""), index("ingredient"), index("step"));
        return match marks {
            Some(m) => {
                lib.save();
                reply(StatusCode::OK, json!({"ok": true, "marks": m}))
            }
            None => refuse(StatusCode::NOT_FOUND, "no such recipe").into_response(),
        };
    }
    let res = r.post(&path, &body).await;
    // a change is on disk before the app hears that it was taken
    r.persist();
    match res {
        Ok(v) => reply(StatusCode::OK, v),
        Err(e) => e.into_response(),
    }
}

// ---------------------------------------------------------------- the web ui

use crate::api::ui::err_json as err;

/// The address the app on the reMarkable is given: its `url`.
fn app_url(app: &S) -> String {
    format!("{}/paprika", app.cfg.storage_url.trim_end_matches('/'))
}

async fn overview(State(app): State<S>, web: Web) -> Response {
    let Some(cfg) = app.paprika.config(&web.uid) else { return Json(json!({"connected": false})).into_response() };
    let mut out = json!({
        "connected": true, "email": cfg.email, "token": !cfg.token_sha256.is_empty(), "url": app_url(&app),
        "interval": pace(cfg.interval, 15), "idle": pace(cfg.idle, 60), "heartbeat": cfg.heartbeat, "paused": cfg.paused,
        // whether the tablet's setup script offers rmPaprika's sidebar entry (false until the package was fetched)
        "sidebarEntry": crate::tablet::rmpaprika_sidebar(false).await.is_some(),
    });
    if let Some(r) = app.paprika.runner(&web.uid) {
        let core = r.core.lock();
        let mut status = core.counts();
        status["loaded"] = core.ready().into();
        status["checked"] = core.state.checked.into();
        status["pausedUntil"] = core.state.pause_until.into();
        status["waiting"] = core.pending_count().into();
        status["appOpen"] = r.watching().into();
        // 0 until the app has asked since the server started
        status["appSeen"] = (*r.seen.lock()).into();
        status["error"] = r.error.lock().clone().into();
        let log = r.log.lock();
        status["log"] = log.iter().skip(log.len().saturating_sub(LOG_SHOWN)).cloned().collect::<Vec<_>>().into();
        out["status"] = status;
    }
    Json(out).into_response()
}

#[derive(Deserialize)]
struct Connect {
    email: String,
    password: String,
}

/// Signs in at Paprika with the login given; only a login Paprika accepts is saved.
async fn connect(State(app): State<S>, web: Web, body: Bytes) -> Response {
    let c: Connect = match serde_json::from_slice(&body) {
        Ok(c) => c,
        Err(e) => return err(StatusCode::BAD_REQUEST, e),
    };
    let email = c.email.trim();
    if email.is_empty() || c.password.is_empty() {
        return err(StatusCode::BAD_REQUEST, "Enter the e-mail address and the password of the Paprika account.");
    }
    let m = &app.paprika;
    let api = m.api.lock().clone();
    match Client::new(&api, email, &c.password, None, m.reach(&web.uid)).login().await {
        Ok(()) => {}
        Err(Error::Login(e)) => return err(StatusCode::BAD_REQUEST, format!("{e}. It is the login of Paprika's cloud sync, the one its apps use.")),
        Err(e) => return err(StatusCode::BAD_GATEWAY, e),
    }
    let old = m.config(&web.uid);
    let cfg = Config {
        email: email.to_string(),
        password: c.password,
        // the token of before when the login only changes; connected again after a disconnect there is none, so the
        // app's old config.qml stays refused until Install, Repair or a download makes a new one (a hash a server
        // before this kept while disconnected is dropped too)
        token_sha256: match old.as_ref() {
            Some(o) => o.token_sha256.clone(),
            None => {
                if let Ok(d) = m.dir(&web.uid) {
                    crate::link::take_token_sum(&d);
                }
                String::new()
            }
        },
        interval: old.as_ref().map_or(default_interval(), |o| o.interval),
        idle: old.as_ref().map_or(default_idle(), |o| o.idle),
        heartbeat: old.as_ref().map(|o| o.heartbeat.clone()).unwrap_or_default(),
        paused: old.as_ref().is_some_and(|o| o.paused),
    };
    // another account's lists must not be mixed with this one's
    if old.is_some_and(|o| o.email != cfg.email) {
        m.stop(&web.uid);
        if let Ok(dir) = m.dir(&web.uid) {
            let _ = std::fs::remove_file(dir.join("state.json"));
            let _ = std::fs::remove_file(dir.join("session"));
        }
    }
    if let Err(e) = m.save_config(&web.uid, &cfg) {
        return err(StatusCode::INTERNAL_SERVER_ERROR, e);
    }
    m.launch(&web.uid, cfg);
    tracing::info!("paprika ({}): connected", web.uid);
    app.events.publish(&web.uid, "paprika.connected", json!({}));
    Json(json!({"ok": true})).into_response()
}

async fn disconnect(State(app): State<S>, web: Web) -> Response {
    let m = &app.paprika;
    // changes made on the reMarkable that Paprika has not taken yet are sent first, never dropped without a word
    if let Some(r) = m.runner(&web.uid).filter(|r| r.core.lock().pending_count() > 0) {
        let sent = tokio::time::timeout(Duration::from_secs(30), r.flush()).await;
        let left = r.core.lock().pending_count();
        if left > 0 {
            let why = match sent {
                Ok(Err(e)) => e.to_string(),
                Err(_) => "Paprika did not answer in time".to_string(),
                Ok(Ok(())) => "they changed again meanwhile".to_string(),
            };
            tracing::warn!("paprika ({}): not disconnected, {left} change(s) not sent yet: {why}", web.uid);
            let (n, are) = if left == 1 { ("1 change", "is") } else { ("", "are") };
            let n = if n.is_empty() { format!("{left} changes") } else { n.to_string() };
            return err(StatusCode::CONFLICT, format!("{n} made on the reMarkable {are} not in Paprika yet and could not be sent ({why}). Try again when Paprika answers; if it refuses the login, enter the login again first"));
        }
    }
    m.stop(&web.uid);
    // the app's token is forgotten for good: connecting again makes no use of it, and the tablet's config.qml is
    // refused until Install, Repair or a download gives it a new one
    if let Ok(dir) = m.dir(&web.uid) {
        for f in ["config.json", "state.json", "session", "recipes.json", "timers.json", crate::link::KEPT_TOKEN] {
            let _ = std::fs::remove_file(dir.join(f));
        }
        let _ = std::fs::remove_dir_all(dir.join("photos"));
        let _ = std::fs::remove_dir(dir);
    }
    app.events.publish(&web.uid, "paprika.disconnected", json!({}));
    Json(json!({"ok": true})).into_response()
}

#[derive(Deserialize)]
struct Settings {
    interval: Option<u64>,
    idle: Option<u64>,
    heartbeat: Option<String>,
    paused: Option<bool>,
}

/// How often Paprika is asked, and the address called after a good check.
async fn put_settings(State(app): State<S>, web: Web, body: Bytes) -> Response {
    let s: Settings = match serde_json::from_slice(&body) {
        Ok(s) => s,
        Err(e) => return err(StatusCode::BAD_REQUEST, e),
    };
    let m = &app.paprika;
    let Some(mut cfg) = m.config(&web.uid) else { return err(StatusCode::CONFLICT, "Paprika is not set up") };
    if let Some(url) = s.heartbeat {
        let url = url.trim().to_string();
        if !url.is_empty() {
            if !(url.starts_with("http://") || url.starts_with("https://")) {
                return err(StatusCode::BAD_REQUEST, "the address starts with http:// or https://");
            }
            if let Err(e) = net::check_url(&url, m.reach(&web.uid)) {
                return err(StatusCode::BAD_REQUEST, e);
            }
        }
        cfg.heartbeat = url;
    }
    cfg.interval = pace(s.interval.unwrap_or(cfg.interval), 15);
    cfg.idle = pace(s.idle.unwrap_or(cfg.idle), 60);
    let turned = s.paused.filter(|p| *p != cfg.paused);
    if let Some(p) = turned {
        cfg.paused = p;
    }
    if let Err(e) = m.save_config(&web.uid, &cfg) {
        return err(StatusCode::INTERNAL_SERVER_ERROR, e);
    }
    if let Some(r) = m.runner(&web.uid) {
        if let Some(p) = turned {
            r.say(if p { "Paused" } else { "No longer paused" });
        }
        r.wake.notify_one();
    }
    Json(json!({"ok": true, "interval": cfg.interval, "idle": cfg.idle, "heartbeat": cfg.heartbeat, "paused": cfg.paused})).into_response()
}

/// A new token for the app on the reMarkable: shown once, only its hash is kept. The one before stops working.
async fn new_token(State(app): State<S>, web: Web) -> Response {
    let Some((token, qml)) = make_token(&app, &web.uid) else { return err(StatusCode::CONFLICT, "Paprika is not set up") };
    if let Err(e) = keep_token(&app, &web.uid, &token) {
        return err(StatusCode::INTERNAL_SERVER_ERROR, e);
    }
    Json(json!({"token": token, "url": app_url(&app), "configQml": qml})).into_response()
}

/// A new token for the app and the config.qml that holds it; it works once `keep_token` keeps its hash. None when
/// Paprika is not set up.
pub fn make_token(app: &S, uid: &str) -> Option<(String, String)> {
    app.paprika.config(uid)?;
    let token: String = {
        use rand::Rng;
        let mut rng = rand::thread_rng();
        (0..40).map(|_| rng.sample(rand::distributions::Alphanumeric) as char).collect()
    };
    let url = app_url(app);
    let qml = format!("import QtQuick 2.5\n\nQtObject {{\n    property string url: \"{url}\"\n    property string token: \"{token}\"\n    property bool tickedLast: false\n    property bool scrolling: false\n}}\n");
    Some((token, qml))
}

/// The sha256 of the token the app on the reMarkable must send, for the tablet link's check of its config.qml; None
/// when Paprika is not set up or has no token.
pub fn token_sum(app: &S, uid: &str) -> Option<String> {
    app.paprika.config(uid).map(|c| c.token_sha256).filter(|s| !s.is_empty())
}

/// Makes `token` the app's; the one before no longer works.
pub fn keep_token(app: &S, uid: &str, token: &str) -> anyhow::Result<()> {
    let m = &app.paprika;
    let mut cfg = m.config(uid).ok_or_else(|| anyhow::anyhow!("Paprika is not set up"))?;
    cfg.token_sha256 = sha256(token);
    m.save_config(uid, &cfg)?;
    Ok(())
}

/// "Check now" in the web ui: asks Paprika at once.
async fn check_now(State(app): State<S>, web: Web) -> Response {
    let Some(r) = app.paprika.runner(&web.uid) else { return err(StatusCode::CONFLICT, "Paprika is not set up") };
    if r.paused() {
        return err(StatusCode::CONFLICT, "The sync is paused. Turn Pause everything off to sync now");
    }
    match r.refresh().await {
        Ok(_) => Json(json!({"ok": true})).into_response(),
        Err(ApiError(code, msg)) => err(code, msg),
    }
}

pub fn routes() -> Router<S> {
    Router::new()
        .route("/ui/api/paprika", get(overview).delete(disconnect))
        .route("/ui/api/paprika/connect", post(connect))
        .route("/ui/api/paprika/settings", axum::routing::put(put_settings))
        .route("/ui/api/paprika/token", post(new_token))
        .route("/ui/api/paprika/check", post(check_now))
        .route("/paprika/api/health", get(|| async { reply(StatusCode::OK, json!({"ok": true})) }))
        .route("/paprika/api/{*path}", get(tablet_get).post(tablet_post))
}

#[cfg(test)]
mod tests;
