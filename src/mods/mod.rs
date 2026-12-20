//! The package manager: the mods Vellum publishes for the reMarkable, listed, installed, upgraded and removed on a
//! linked tablet from the web ui. It is an integration, off until an admin adds it.
//!
//! The server reads Vellum's package index itself and checks its signature against Vellum's key pinned here
//! ([`index`]); it works out what an action does, with its dependencies, before the owner confirms ([`resolve`]);
//! and the tablet runs only the link's named Vellum actions (`vellum-add NAME`, `vellum-del NAME`,
//! `vellum-upgrade NAME`), one at a time per tablet ([`tablet`]). What a package writes on the tablet is its
//! recipe's: the owner chose any published package (option A of the design).
//!
//! Kept in `<data>/mods/`: `settings.json`, the last verified index of each architecture as it came, and what each
//! tablet's Vellum had at its last read (`tablets/<device>.json`).

pub mod index;
pub mod items;
pub mod readme;
pub mod resolve;
pub mod tablet;
pub mod version;
#[cfg(test)]
mod tests;

use crate::api::{Admin, S};
use crate::link::LinkError;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use index::Package;
use resolve::{Plan, World};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tablet::{Runner, State as TabletState};

/// How often the index is read again while the daily check is on.
const EVERY: Duration = Duration::from_secs(24 * 3600);

/// A package name as apk takes it.
pub fn valid_name(n: &str) -> bool {
    !n.is_empty() && n.len() <= 64 && n.as_bytes()[0].is_ascii_alphanumeric() && n.bytes().all(|b| b.is_ascii_alphanumeric() || b"._+-".contains(&b))
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// the integration is added
    pub added: bool,
    /// the daily check is on; on when the integration is added
    pub auto_check: bool,
    /// when the index was last read, and why it failed then, if it did
    pub checked_at: String,
    pub check_error: String,
}

struct Cached {
    packages: Arc<Vec<Package>>,
}

pub struct Manager {
    dir: PathBuf,
    base: String,
    /// the key the index is checked against: Vellum's, pinned in [`index`]
    key: (String, String),
    runner: Runner,
    settings: Mutex<Settings>,
    index: Mutex<HashMap<String, Cached>>,
    /// tablets an action runs on now
    busy: Mutex<HashSet<String>>,
    /// per tablet, the one action waiting for its start guard, and how the last such one ended
    queued: Mutex<HashMap<String, Queued>>,
    queue_results: Mutex<HashMap<String, Value>>,
    /// a package's README and changelog, and their pictures, for its preview
    pub previews: readme::Previews,
    /// asked again when a queued action comes due; unset (as before the server sets it) refuses every one
    gate: Mutex<Option<Gate>>,
    dispatcher: Mutex<Option<Dispatcher>>,
}

/// Whether the account `by` may still run a package action on `device` when a queued one comes due: `None`, or why
/// not. The server answers it: still an administrator, the tablet still paired to that account and linked.
pub type Gate = Arc<dyn Fn(&str, &str) -> Option<String> + Send + Sync>;

/// The tablet's dispatcher, as the link last read it.
pub type Dispatcher = Arc<dyn Fn(&str) -> u32 + Send + Sync>;

/// What the server asks before a queued action runs.
#[derive(Clone)]
pub struct Checks {
    pub gate: Gate,
    pub dispatcher: Dispatcher,
}

/// The first dispatcher whose start guard a queued action may wait for: the one whose guard also holds the tablet's
/// reboot off while an action stops the interface. `None` would queue nothing, and the page then only says when to try
/// again.
const QUEUE_DISPATCHER: Option<u32> = Some(crate::link::CRASH_GUARD_DISPATCHER);

/// An action the owner asked to run once the tablet's start guard lets it through ("Run it then"). It lives in this
/// server's memory: a restart drops it, and the page says so.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Queued {
    #[serde(skip)]
    id: u64,
    pub verb: String,
    pub names: Vec<String>,
    /// when it runs, RFC 3339
    pub at: String,
    #[serde(skip)]
    by: String,
    #[serde(skip)]
    tries: u32,
    /// it runs now: a Cancel then stops what would come after it, not the run itself
    pub running: bool,
}

/// The most names one action takes, and the most times a queued action waits again for the start guard.
pub const MOST_NAMES: usize = 16;
const QUEUE_TRIES: u32 = 3;
/// Whether a joined removal was refused before anything ran because the link or the tablet takes one name at a time.
fn one_at_a_time(e: &LinkError) -> bool {
    matches!(e, LinkError::Outdated) || matches!(e, LinkError::Refused(m) if m == "not a Vellum action of the link")
}

/// Added to the guard's wait, so the action comes after the window it waited for has passed on the tablet's clock too.
#[cfg(not(test))]
const QUEUE_SLACK: u64 = 20;
#[cfg(test)]
const QUEUE_SLACK: u64 = 0;

/// Holds a tablet for one action; let go when dropped.
struct Held<'a>(&'a Manager, String);
impl Drop for Held<'_> {
    fn drop(&mut self) {
        self.0.busy.lock().unwrap_or_else(|p| p.into_inner()).remove(&self.1);
    }
}

impl Manager {
    /// The package manager of the data folder; its settings that cannot be read stop the start (see [`crate::kept`]).
    pub fn new(data_dir: &std::path::Path, runner: Runner) -> Result<Arc<Manager>, crate::kept::Unreadable> {
        let settings = crate::kept::load(&data_dir.join("mods").join("settings.json"))?.unwrap_or_default();
        Ok(Self::with_settings(data_dir, runner, index::BASE, (index::KEY_NAME, index::KEY), settings))
    }

    /// With another index and key: the tests' own.
    #[cfg(test)]
    pub fn with_index(data_dir: &std::path::Path, runner: Runner, base: &str, key: (&str, &str)) -> Arc<Manager> {
        let settings = crate::kept::load(&data_dir.join("mods").join("settings.json")).unwrap().unwrap_or_default();
        Self::with_settings(data_dir, runner, base, key, settings)
    }

    fn with_settings(data_dir: &std::path::Path, runner: Runner, base: &str, key: (&str, &str), settings: Settings) -> Arc<Manager> {
        let dir = data_dir.join("mods");
        let previews = readme::Previews::new(dir.join("previews"));
        Arc::new(Manager { dir, base: base.to_string(), key: (key.0.to_string(), key.1.to_string()), runner, settings: Mutex::new(settings), index: Mutex::new(HashMap::new()), busy: Mutex::new(HashSet::new()), queued: Mutex::new(HashMap::new()), queue_results: Mutex::new(HashMap::new()), previews, gate: Mutex::new(None), dispatcher: Mutex::new(None) })
    }

    /// The link's Vellum actions, through the tablet link (dispatcher 22). Several removals as one action need
    /// dispatcher [`crate::link::VELLUM_MANY_DISPATCHER`]: below it the link answers [`LinkError::Outdated`] and
    /// nothing runs.
    pub fn link_runner(links: Arc<crate::link::Links>) -> Runner {
        Arc::new(move |device, action, arg| {
            let links = links.clone();
            Box::pin(async move { links.vellum(&device, action, &arg).await })
        })
    }

    pub fn settings(&self) -> Settings {
        self.settings.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }

    fn change(&self, f: impl FnOnce(&mut Settings)) -> Result<Settings, String> {
        let mut s = self.settings.lock().unwrap_or_else(|p| p.into_inner());
        f(&mut s);
        std::fs::create_dir_all(&self.dir).map_err(|e| e.to_string())?;
        crate::kept::save(&self.dir.join("settings.json"), &*s).map_err(|e| format!("cannot keep the settings: {e}"))?;
        Ok(s.clone())
    }

    fn hold(&self, device: &str) -> Option<Held<'_>> {
        self.busy.lock().unwrap_or_else(|p| p.into_inner()).insert(device.to_string()).then(|| Held(self, device.to_string()))
    }

    /// Whether the triple-tap offer was answered for a tablet; it is asked once.
    pub fn offer_answered(&self, device: &str) -> bool {
        self.offers().contains_key(device)
    }

    fn offers(&self) -> BTreeMap<String, bool> {
        crate::kept::load_or_default(&self.dir.join("offers.json"))
    }

    /// Keeps the owner's answer to the triple-tap offer for a tablet.
    pub fn answer_offer(&self, device: &str, yes: bool) -> Result<(), String> {
        let _guard = self.settings.lock().unwrap_or_else(|p| p.into_inner());
        let mut all = self.offers();
        all.insert(device.to_string(), yes);
        std::fs::create_dir_all(&self.dir).map_err(|e| e.to_string())?;
        crate::storage::write_atomic(&self.dir.join("offers.json"), &serde_json::to_vec_pretty(&all).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
    }

    /// What installing several names does on a tablet, Vellum's packages and Server packages mixed, from a fresh
    /// read of it.
    pub async fn select(&self, device: &str, names: &[String], pieces: &BTreeMap<&'static str, crate::link::pieces::Piece>) -> Result<items::Selection, String> {
        if names.is_empty() || names.len() > 32 {
            return Err("choose between 1 and 32 packages".into());
        }
        let s = self.read(device).await?;
        let arch = tablet::apk_arch(&s.arch);
        let p = if s.present { self.packages_or_fetch(arch).await? } else { Arc::new(Vec::new()) };
        let w = Self::world(&p, &s);
        let mut sel = items::select(&w, pieces, names, self.offer_answered(device));
        w.mark_restart(&mut sel.plan);
        if !s.present && !sel.vellum.is_empty() {
            sel.plan.problems.retain(|p| !p.starts_with("Vellum does not offer"));
            sel.plan.problems.push(format!("{} come from Vellum, which is not on the tablet: add the package manager to install it", sel.vellum.join(", ")));
        }
        if s.reenable == "needed" {
            sel.plan.notes.push("after the software update the packages need Re-enable on the tablet's page".into());
        }
        Ok(sel)
    }

    fn index_file(&self, arch: &str) -> PathBuf {
        self.dir.join(format!("APKINDEX-{arch}.tar.gz"))
    }

    /// The index of an architecture: in memory, or the copy kept here, verified again as it is read.
    pub fn packages(&self, arch: &str) -> Option<Arc<Vec<Package>>> {
        if let Some(c) = self.index.lock().unwrap_or_else(|p| p.into_inner()).get(arch) {
            return Some(c.packages.clone());
        }
        let data = std::fs::read(self.index_file(arch)).ok()?;
        match index::verify(&data, &self.key.0, &self.key.1) {
            Ok(p) => {
                let p = Arc::new(p);
                self.index.lock().unwrap_or_else(|p| p.into_inner()).insert(arch.to_string(), Cached { packages: p.clone() });
                Some(p)
            }
            Err(e) => {
                tracing::warn!("package manager: the kept index of {arch} is not used: {e}");
                None
            }
        }
    }

    /// The index read again from Vellum, for every architecture a tablet here has (aarch64 at least).
    pub async fn check(&self) -> Result<usize, String> {
        let mut arches: Vec<String> = self.tablets().into_values().map(|s| tablet::apk_arch(&s.arch).to_string()).collect();
        arches.push("aarch64".into());
        arches.sort();
        arches.dedup();
        let mut count = 0;
        let mut error = String::new();
        self.fetch_metadata().await;
        for arch in &arches {
            match self.fetch(arch).await {
                Ok(n) => count += n,
                Err(e) => error = e,
            }
        }
        self.change(|s| {
            s.checked_at = crate::util::now_rfc3339nano();
            s.check_error = error.clone();
        })?;
        if error.is_empty() {
            Ok(count)
        } else {
            Err(error)
        }
    }

    /// What Vellum's metadata says of each package, as last read; before the first read with this server, the
    /// categories an older one kept, else nothing.
    pub fn metadata(&self) -> BTreeMap<String, index::Meta> {
        if let Ok(Some(m)) = crate::kept::load(&self.dir.join("metadata.json")) {
            return m;
        }
        let old: BTreeMap<String, Vec<String>> = crate::kept::load_or_default(&self.dir.join("categories.json"));
        old.into_iter().map(|(name, categories)| (name, index::Meta { categories, ..Default::default() })).collect()
    }

    /// The downloads and frameworks, as last read from Vellum; empty before the first read.
    pub fn stats(&self) -> index::Stats {
        crate::kept::load_or_default(&self.dir.join("stats.json"))
    }

    fn keep(&self, file: &str, value: &impl Serialize) {
        let kept = serde_json::to_vec(value).map_err(|e| e.to_string()).and_then(|d| {
            std::fs::create_dir_all(&self.dir).map_err(|e| e.to_string())?;
            crate::storage::write_atomic(&self.dir.join(file), &d).map_err(|e| e.to_string())
        });
        if let Err(e) = kept {
            tracing::warn!("package manager: {file} was not kept: {e}");
        }
    }

    /// Reads the metadata and the stats again and keeps them; a failure keeps the ones read before.
    async fn fetch_metadata(&self) {
        match index::fetch_metadata(&self.base).await {
            Ok(m) => {
                self.keep("metadata.json", &m);
                let _ = std::fs::remove_file(self.dir.join("categories.json"));
            }
            Err(e) => tracing::info!("package manager: {e}; the list keeps the metadata it had"),
        }
        match index::fetch_stats(&self.base).await {
            Ok(s) => self.keep("stats.json", &s),
            Err(e) => tracing::info!("package manager: {e}; the Overview keeps the stats it had"),
        }
    }

    /// The packages an account starred, the same on every tablet.
    pub fn stars(&self, uid: &str) -> Vec<String> {
        self.all_stars().remove(uid).unwrap_or_default()
    }

    fn all_stars(&self) -> BTreeMap<String, Vec<String>> {
        crate::kept::load_or_default(&self.dir.join("stars.json"))
    }

    /// Stars or unstars a package for an account; at most 500 stars an account.
    pub fn star(&self, uid: &str, name: &str, on: bool) -> Result<Vec<String>, String> {
        let _guard = self.settings.lock().unwrap_or_else(|p| p.into_inner());
        let mut all = self.all_stars();
        let mine = all.entry(uid.to_string()).or_default();
        mine.retain(|n| n != name);
        if on {
            if mine.len() >= 500 {
                return Err("at most 500 stars".into());
            }
            mine.push(name.to_string());
            mine.sort();
        }
        let out = mine.clone();
        if out.is_empty() {
            all.remove(uid);
        }
        std::fs::create_dir_all(&self.dir).map_err(|e| e.to_string())?;
        crate::storage::write_atomic(&self.dir.join("stars.json"), &serde_json::to_vec_pretty(&all).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        Ok(out)
    }

    async fn fetch(&self, arch: &str) -> Result<usize, String> {
        let (bytes, packages) = index::fetch(&self.base, arch, (&self.key.0, &self.key.1)).await?;
        if let Some(kept) = self.packages(arch) {
            if let Some(why) = index::older_than(&packages, &kept) {
                tracing::warn!("package manager: {arch}: {why}; the kept one is used");
                return Err(why);
            }
        }
        std::fs::create_dir_all(&self.dir).map_err(|e| e.to_string())?;
        crate::storage::write_atomic(&self.index_file(arch), &bytes).map_err(|e| e.to_string())?;
        let n = packages.len();
        self.index.lock().unwrap_or_else(|p| p.into_inner()).insert(arch.to_string(), Cached { packages: Arc::new(packages) });
        Ok(n)
    }

    /// The index of an architecture, read from Vellum when this server has none yet.
    async fn packages_or_fetch(&self, arch: &str) -> Result<Arc<Vec<Package>>, String> {
        if let Some(p) = self.packages(arch) {
            return Ok(p);
        }
        self.fetch(arch).await?;
        self.packages(arch).ok_or_else(|| "Vellum's package index could not be read".into())
    }

    fn tablet_file(&self, device: &str) -> PathBuf {
        self.dir.join("tablets").join(format!("{device}.json"))
    }

    /// What each tablet's Vellum had at its last read.
    pub fn tablets(&self) -> BTreeMap<String, TabletState> {
        let mut out = BTreeMap::new();
        if let Ok(dir) = std::fs::read_dir(self.dir.join("tablets")) {
            for e in dir.flatten() {
                let name = e.file_name().to_string_lossy().to_string();
                if let Some(device) = name.strip_suffix(".json") {
                    if let Ok(Some(s)) = crate::kept::load(&e.path()) {
                        out.insert(device.to_string(), s);
                    }
                }
            }
        }
        out
    }

    pub fn tablet(&self, device: &str) -> Option<TabletState> {
        crate::kept::load(&self.tablet_file(device)).ok().flatten()
    }

    fn keep_tablet(&self, device: &str, s: &TabletState) {
        let kept = std::fs::create_dir_all(self.dir.join("tablets")).map_err(|e| e.to_string()).and_then(|_| {
            let data = serde_json::to_vec_pretty(s).map_err(|e| e.to_string())?;
            crate::storage::write_atomic(&self.tablet_file(device), &data).map_err(|e| e.to_string())
        });
        if let Err(e) = kept {
            tracing::warn!("package manager: device {device}: what its Vellum has was not kept: {e}");
        }
    }

    /// Reads what the tablet's Vellum has, and keeps it.
    pub async fn read(&self, device: &str) -> Result<TabletState, String> {
        let out = (self.runner)(device.to_string(), tablet::STATE, String::new()).await.map_err(|e| e.to_string())?;
        if out.code != Some(0) {
            return Err(format!("the tablet did not say what Vellum has: {}", out.stderr.trim().trim_start_matches("homecloud-link: ")));
        }
        let s = tablet::parse(&out.stdout).ok_or("the tablet did not say what Vellum has")?;
        self.keep_tablet(device, &s);
        Ok(s)
    }

    /// The world a plan is made in for a tablet, from its last read.
    fn world<'a>(packages: &'a [Package], s: &TabletState) -> World<'a> {
        World::new(packages, &s.os, &s.machine, &s.installed, &s.world)
    }

    /// The rows of the three views for a tablet.
    pub fn rows(packages: &[Package], s: &TabletState) -> Vec<Value> {
        let w = Self::world(packages, s);
        let mut names: Vec<&str> = packages.iter().map(|p| p.name.as_str()).collect();
        names.extend(w.installed.keys().map(String::as_str));
        names.sort_unstable();
        names.dedup();
        // Vellum's packages a Server package replaces are not in the list, installed or not
        names.retain(|n| !resolve::REPLACED.contains(n));
        names
            .into_iter()
            .map(|name| {
                let best = w.best(name, None);
                let shown = best.or_else(|| w.newest(name));
                let have = w.installed.get(name);
                let state = match (have, s.changed.contains(name), w.upgrade_of(name)) {
                    (None, _, _) => "none",
                    (Some(_), true, _) => "changed",
                    (Some(_), false, Some(_)) => "update",
                    (Some(_), false, None) => "installed",
                };
                let needs: Vec<&str> = shown.map_or(Vec::new(), |p| p.depends.iter().filter(|d| !d.not && d.name != resolve::OS && d.name != "/bin/sh" && !resolve::DEVICES.contains(&d.name.as_str())).map(|d| d.name.as_str()).collect());
                let not_with: Vec<&str> = shown.map_or(Vec::new(), |p| p.depends.iter().filter(|d| d.not && !resolve::DEVICES.contains(&d.name.as_str())).map(|d| d.name.as_str()).collect());
                json!({
                    "name": name,
                    "description": shown.map_or("Not in Vellum's index", |p| p.description.as_str()),
                    "version": shown.map_or("", |p| p.version.as_str()),
                    "installed": have.map_or("", String::as_str),
                    "state": state,
                    "license": shown.map_or("", |p| p.license.as_str()),
                    "url": shown.map_or("", |p| p.url.as_str()),
                    "size": shown.map_or(0, |p| p.size),
                    "needs": needs,
                    "notWith": not_with,
                    "fits": best.is_some(),
                    "why": if best.is_none() { shown.and_then(|p| w.unfit(p)).unwrap_or_default() } else { String::new() },
                    "chosen": w.world.contains(name),
                    "kept": resolve::KEPT.contains(&name),
                })
            })
            .collect()
    }

    /// Check OS: whether each package the tablet has would work on software `os`, from its last read. Per package:
    /// `works` (the version it has), `other` (another version does: `version`), `none` (no version does: `why`) or
    /// `unknown` (not in Vellum's index).
    /// The installed packages that have no version for software `os`, from the tablet's last read: each a row of
    /// [`Self::check_os`] whose state is "none".
    pub async fn os_breaks(&self, device: &str, os: &str) -> Result<Vec<Value>, String> {
        let s = self.tablet(device).ok_or("what Vellum has on the tablet is not read yet")?;
        if !s.present {
            return Ok(Vec::new());
        }
        let packages = self.packages_or_fetch(tablet::apk_arch(&s.arch)).await?;
        Ok(Self::check_os(&packages, &s, os).into_iter().filter(|r| r["state"] == "none").collect())
    }

    pub fn check_os(packages: &[Package], s: &TabletState, os: &str) -> Vec<Value> {
        let w = World::new(packages, os, &s.machine, &s.installed, &s.world);
        w.installed
            .iter()
            .map(|(name, have)| {
                let mine = packages.iter().find(|p| &p.name == name && &p.version == have);
                let (state, version, why) = match (mine, w.best(name, None), w.newest(name)) {
                    (Some(p), _, _) if w.unfit(p).is_none() => ("works", have.clone(), String::new()),
                    (_, Some(b), _) => ("other", b.version.clone(), String::new()),
                    (_, None, Some(n)) => ("none", String::new(), w.unfit(n).unwrap_or_default()),
                    (_, None, None) => ("unknown", String::new(), String::new()),
                };
                json!({"name": name, "installed": have, "state": state, "version": version, "why": why})
            })
            .collect()
    }

    /// Every version of a package in the index, newest first, with what each needs of the tablet (the software and
    /// the models, from the signed index) and whether it fits this one; None when the index does not have it.
    pub fn versions(packages: &[Package], s: &TabletState, name: &str) -> Option<Vec<Value>> {
        let w = Self::world(packages, s);
        let mut all: Vec<&Package> = packages.iter().filter(|p| p.name == name).collect();
        if all.is_empty() {
            return None;
        }
        all.sort_by(|a, b| version::compare(&b.version, &a.version));
        Some(
            all.into_iter()
                .map(|p| {
                    let os: Vec<String> = p.depends.iter().filter(|d| d.name == resolve::OS && !d.not).map(|d| d.words()).filter(|w| !w.is_empty()).collect();
                    let models = |not: bool| -> Vec<&str> {
                        let mut m: Vec<&str> = p.depends.iter().filter(|d| d.not == not && resolve::DEVICES.contains(&d.name.as_str())).map(|d| resolve::model_words(&d.name)).collect();
                        m.dedup();
                        m
                    };
                    let why = w.unfit(p);
                    json!({
                        "version": p.version, "os": os.join(" and "), "models": models(false), "notModels": models(true),
                        "size": p.size, "built": p.built, "fits": why.is_none(), "why": why.unwrap_or_default(),
                    })
                })
                .collect(),
        )
    }

    /// The number of upgrades a tablet can take, from its last read.
    pub fn upgrades(&self, s: &TabletState) -> usize {
        let Some(p) = self.packages(tablet::apk_arch(&s.arch)) else { return 0 };
        let w = Self::world(&p, s);
        w.installed.keys().filter(|n| w.upgrade_of(n).is_some()).count()
    }

    fn plan_for(packages: &[Package], s: &TabletState, verb: &str, names: &[String]) -> Result<Plan, String> {
        let w = Self::world(packages, s);
        let name = names.first().map(String::as_str).unwrap_or_default();
        match verb {
            "add" => Ok(w.install(name)),
            // several at once: each one's plan, in the order asked, a package that two of them remove once
            "remove" => {
                let mut plan = Plan::default();
                let add = |list: &mut Vec<String>, more: Vec<String>| {
                    for m in more {
                        if !list.contains(&m) {
                            list.push(m);
                        }
                    }
                };
                for n in names {
                    let one = w.remove(n);
                    for step in one.steps {
                        if !plan.steps.iter().any(|s| s.verb == step.verb && s.name == step.name) {
                            plan.steps.push(step);
                        }
                    }
                    // a problem of one stops them all
                    add(&mut plan.problems, one.problems);
                    add(&mut plan.notes, one.notes);
                    add(&mut plan.also, one.also);
                }
                // a package one of them takes away as a leftover dependency, and another removes as asked, is a removal
                let removed: Vec<String> = plan.steps.iter().map(|s| format!("Vellum also removes {}, ", s.name)).collect();
                plan.notes.retain(|n| !removed.iter().any(|r| n.starts_with(r.as_str())));
                plan.also.retain(|a| !plan.steps.iter().any(|s| s.name == *a));
                Ok(plan)
            }
            "upgrade" if name == "all" => Ok(w.upgrade(None)),
            "upgrade" => Ok(w.upgrade(Some(name))),
            _ => Err("not an action of the package manager".into()),
        }
    }

    /// The names one action takes: a package name, `all` for an upgrade, or for a removal up to [`MOST_NAMES`]
    /// separated by commas.
    pub fn names(verb: &str, names: &str) -> Result<Vec<String>, String> {
        let list: Vec<String> = names.split(',').map(str::to_string).collect();
        if verb == "upgrade" && names == "all" {
            return Ok(list);
        }
        if list.len() > 1 && verb != "remove" {
            return Err("only a removal takes several packages at once".into());
        }
        if list.len() > MOST_NAMES {
            return Err(format!("at most {MOST_NAMES} packages at once"));
        }
        if !list.iter().all(|n| valid_name(n)) {
            return Err("not a package name".into());
        }
        let mut seen = HashSet::new();
        Ok(list.into_iter().filter(|n| seen.insert(n.clone())).collect())
    }

    /// What an action would do on a tablet, from a fresh read of it.
    pub async fn plan(&self, device: &str, verb: &str, name: &str) -> Result<(Plan, TabletState), String> {
        let names = Self::names(verb, name)?;
        let s = self.read(device).await?;
        if !s.present {
            return Err("Vellum is not installed on the tablet".into());
        }
        // the index as Vellum serves it now, as the tablet's own update reads it next: the plan is made from the same
        let arch = tablet::apk_arch(&s.arch);
        let fresh = self.fetch(arch).await;
        let p = self.packages_or_fetch(arch).await?;
        let mut plan = Self::plan_for(&p, &s, verb, &names)?;
        Self::world(&p, &s).mark_restart(&mut plan);
        if let Err(e) = fresh {
            plan.notes.push(format!("Vellum's index could not be read again ({e}): planned from the copy read before"));
        }
        if !s.osver.is_empty() && s.osver != s.os && verb != "remove" {
            plan.notes.push(format!("Vellum was set up for software {}; the tablet runs {}: Vellum takes the new one first", s.osver, s.os));
        }
        if s.reenable == "needed" {
            plan.notes.push("after the software update the packages need Re-enable on the tablet's page".into());
        }
        Ok((plan, s))
    }

    /// Runs an action on a tablet: the plan is made again from a fresh read and runs only without problems; then the
    /// tablet is read again and the result said from what it has.
    pub async fn act(&self, device: &str, verb: &str, name: &str) -> Result<Value, String> {
        let _held = self.hold(device).ok_or("another package action runs on this tablet: wait for it")?;
        let asked = Self::names(verb, name)?;
        let (plan, before) = self.plan(device, verb, name).await?;
        if let Some(p) = plan.problems.first() {
            return Err(p.clone());
        }
        // several removals are one action of a dispatcher that takes them so (one snapshot, one take-back), else one
        // action each, dependants first
        let each: Vec<(&'static str, String)> = plan.steps.iter().filter(|s| s.verb == "remove").map(|s| (tablet::DEL, s.name.clone())).collect();
        let mut calls: Vec<(&'static str, String)> = match verb {
            "add" => vec![(tablet::ADD, name.to_string())],
            "upgrade" => vec![(tablet::UPGRADE, name.to_string())],
            _ if (2..=MOST_NAMES).contains(&each.len()) => vec![(tablet::DEL, each.iter().map(|(_, n)| n.as_str()).collect::<Vec<_>>().join(","))],
            _ => each.clone(),
        };
        let mut lines = Vec::new();
        let mut failure = None;
        let mut ui = String::new();
        let mut waits = None;
        let mut at = 0;
        while let Some((action, arg)) = calls.get(at).cloned() {
            at += 1;
            let out = match (self.runner)(device.to_string(), action, arg.clone()).await {
                Ok(out) => out,
                // a link or dispatcher that takes one name at a time: nothing ran, so one action each
                Err(e) if arg.contains(',') && one_at_a_time(&e) => {
                    calls = each.clone();
                    at = 0;
                    continue;
                }
                Err(e) => return Err(e.to_string()),
            };
            let arg = arg.replace(',', ", ");
            if let Some(w) = tablet::held_back(&out) {
                waits = Some(w);
                break;
            }
            let (code, state, back, said) = tablet::outcome(&out)?;
            lines.extend(said);
            if !state.is_empty() {
                ui = state;
            }
            if back == "earlier" {
                lines.push("an earlier Vellum action that did not finish was taken back first".into());
            }
            let held = if ui == "held" { " The tablet's interface was not started again, as that would be its 5th start in 10 minutes: start it from the tablet's page later." } else { "" };
            if code != 0 || back == "failed" {
                let verb = if action == tablet::DEL { "remove" } else if action == tablet::ADD { "install" } else { "upgrade" };
                let why = tablet::why(&lines, code);
                failure = Some(match back.as_str() {
                    "failed" => format!("Could not {verb} {arg}: {why}, and taking it back failed: the tablet's packages are not as they were.{held}"),
                    "taken" => format!("Could not {verb} {arg}: {why}. The tablet's packages were put back as they were.{held}"),
                    _ => format!("Could not {verb} {arg}: {why}.{held}"),
                });
                break;
            }
        }
        let after = self.read(device).await.unwrap_or(before.clone());
        let changed: Vec<Value> = changes(&before, &after);
        if let Some(w) = waits {
            // what is still to do: of a removal the names still there, else the action as asked
            let rest: Vec<String> = if verb == "remove" {
                asked.iter().filter(|n| after.installed.contains_key(*n)).cloned().collect()
            } else {
                asked.clone()
            };
            let done: Vec<&String> = asked.iter().filter(|n| !rest.contains(n)).collect();
            let first = if done.is_empty() {
                String::new()
            } else {
                format!("Removed {}. ", done.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", "))
            };
            let error = format!(
                "{first}The tablet's interface was started {} times in the last 10 minutes, and Vellum may start it again, so the tablet holds it back: try again {}.",
                w.count,
                w.when()
            );
            return Ok(json!({
                "ok": false, "error": error, "changed": changed, "ui": ui, "lines": [],
                "held": {"verb": verb, "names": rest, "seconds": w.seconds(), "exact": w.clear_in.is_some(), "queueable": self.queueable(device)},
            }));
        }
        if let Some(f) = failure {
            return Ok(json!({ "ok": false, "error": f, "lines": tablet::failure_lines(&lines), "changed": changed, "ui": ui }));
        }
        let missing: Vec<&str> = plan.steps.iter().filter(|s| match s.verb {
            "remove" => after.installed.contains_key(&s.name),
            "auto" => false,
            _ => after.installed.get(&s.name) != Some(&s.to),
        }).map(|s| s.name.as_str()).collect();
        let mods = plan.restart && after.installed.contains_key("xovi");
        Ok(json!({
            "ok": missing.is_empty(),
            "error": if missing.is_empty() { String::new() } else { format!("the tablet does not have what was planned for {}", missing.join(", ")) },
            "changed": changed,
            "restart": mods,
            // the interface after it: running, started again (a package's hook stopped it), or down
            "ui": ui,
            "lines": if missing.is_empty() { Vec::new() } else { tablet::failure_lines(&lines) },
        }))
    }

    /// The action waiting for a tablet's start guard, if one is.
    /// Sets what is asked before a queued action runs.
    pub fn set_checks(&self, checks: Checks) {
        *self.gate.lock().unwrap_or_else(|p| p.into_inner()) = Some(checks.gate.clone());
        *self.dispatcher.lock().unwrap_or_else(|p| p.into_inner()) = Some(checks.dispatcher);
    }

    /// Whether an action held back on this tablet may wait for its start guard: a dispatcher whose guard it can
    /// trust.
    pub fn queueable(&self, device: &str) -> bool {
        self.dispatcher.lock().unwrap_or_else(|p| p.into_inner()).as_ref().zip(QUEUE_DISPATCHER).is_some_and(|(d, first)| d(device) >= first)
    }

    /// Why `by` may no longer run a queued action on `device`, if so.
    fn refused(&self, by: &str, device: &str) -> Option<String> {
        let gate = self.gate.lock().unwrap_or_else(|p| p.into_inner()).clone();
        match gate {
            Some(g) => g(by, device),
            None => Some("this server cannot check who asked".into()),
        }
    }

    pub fn queued(&self, device: &str) -> Option<Queued> {
        self.queued.lock().unwrap_or_else(|p| p.into_inner()).get(device).cloned()
    }

    /// How the last queued action of a tablet ended, once: taken when read.
    pub fn take_queue_result(&self, device: &str) -> Option<Value> {
        self.queue_results.lock().unwrap_or_else(|p| p.into_inner()).remove(device)
    }

    /// Runs an action once `seconds` have passed (and a little more): the one queued action of the tablet, replacing
    /// one queued before. When the guard holds it back again, it waits again, at most [`QUEUE_TRIES`] times.
    pub fn queue(self: &Arc<Self>, device: &str, verb: &str, names: Vec<String>, seconds: u64, by: &str) -> Result<Queued, String> {
        if !self.queueable(device) {
            return Err("the tablet's link cannot wait for its start guard yet: try again when the page says".into());
        }
        self.queue_try(device, verb, names, seconds, by, 0, None).ok_or_else(|| "nothing to run".to_string())?
    }

    /// Queues an action: a new request replaces the tablet's waiting one; a try that is held back again (`after`, its
    /// own id) waits again only while the tablet's entry is still its own, so neither a Cancel nor a newer request
    /// is undone by it. `None` when it is not queued for that reason.
    #[allow(clippy::too_many_arguments)]
    fn queue_try(self: &Arc<Self>, device: &str, verb: &str, names: Vec<String>, seconds: u64, by: &str, tries: u32, after: Option<u64>) -> Option<Result<Queued, String>> {
        if names.is_empty() {
            return Some(Err("nothing to run".into()));
        }
        if let Err(e) = Self::names(verb, &names.join(",")) {
            return Some(Err(e));
        }
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let wait = seconds.clamp(1, tablet::GUARD_WINDOW) + QUEUE_SLACK;
        let q = Queued {
            id: NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            verb: verb.to_string(),
            names,
            at: (chrono::Utc::now() + chrono::Duration::seconds(wait as i64)).to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
            by: by.to_string(),
            tries,
            running: false,
        };
        {
            let mut queued = self.queued.lock().unwrap_or_else(|p| p.into_inner());
            if let Some(before) = after {
                if queued.get(device).map(|e| e.id) != Some(before) {
                    return None;
                }
            }
            queued.insert(device.to_string(), q.clone());
        }
        let (me, device, id) = (self.clone(), device.to_string(), q.id);
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(wait)).await;
            me.run_queued(&device, id).await;
        });
        Some(Ok(q))
    }

    /// Runs the queued action `id` of a tablet when it comes due, if it is still the one waiting.
    async fn run_queued(self: &Arc<Self>, device: &str, id: u64) {
        // one cancelled or replaced since is not run; the one that runs stays listed, as running
        let q = {
            let mut queued = self.queued.lock().unwrap_or_else(|p| p.into_inner());
            match queued.get_mut(device) {
                Some(q) if q.id == id => {
                    q.running = true;
                    q.clone()
                }
                _ => return,
            }
        };
        let what = format!("{} {} (queued)", q.verb, q.names.join(","));
        let drop_mine = || {
            let mut queued = self.queued.lock().unwrap_or_else(|p| p.into_inner());
            if queued.get(device).map(|e| e.id) == Some(id) {
                queued.remove(device);
                true
            } else {
                false
            }
        };
        // who asked, and the tablet, are checked again: either may have changed while it waited
        let refusal = self.refused(&q.by, device).or_else(|| (!self.queueable(device)).then(|| "the tablet's link no longer waits for its start guard".to_string()));
        let result = match refusal {
            Some(why) => json!({"ok": false, "error": format!("Not run: {why}.")}),
            None => match self.act(device, &q.verb, &q.names.join(",")).await {
                Ok(r) => r,
                Err(e) => json!({"ok": false, "error": e}),
            },
        };
        if let (Some(h), true) = (result.get("held"), q.tries + 1 < QUEUE_TRIES) {
            let rest: Vec<String> = h["names"].as_array().into_iter().flatten().filter_map(|n| n.as_str().map(str::to_string)).collect();
            let seconds = h["seconds"].as_u64().unwrap_or(tablet::GUARD_WINDOW);
            if !rest.is_empty() {
                if let Some(Ok(_)) = self.queue_try(device, &q.verb, rest, seconds, &q.by, q.tries + 1, Some(id)) {
                    tracing::info!(target: "audit", "package manager: {what} on device {device} by {}: held back again, waits", q.by);
                    return;
                }
            }
        }
        let cancelled = !drop_mine();
        let said = if result["ok"].as_bool() == Some(true) {
            "done"
        } else {
            result["error"].as_str().unwrap_or("failed")
        };
        tracing::info!(target: "audit", "package manager: {what} on device {device} by {}: {said}{}", q.by, if cancelled { " (cancelled or replaced while it ran)" } else { "" });
        let mut result = result;
        result["verb"] = json!(q.verb);
        result["names"] = json!(q.names);
        self.queue_results.lock().unwrap_or_else(|p| p.into_inner()).insert(device.to_string(), result);
    }

    /// Drops the action waiting for a tablet's start guard: `None` when there was none, else whether its try runs
    /// now (it finishes, and nothing comes after it).
    pub fn unqueue(&self, device: &str) -> Option<bool> {
        self.queued.lock().unwrap_or_else(|p| p.into_inner()).remove(device).map(|q| q.running)
    }

    /// Reads the index again once a day while the integration is added and the check is on.
    pub fn start(self: &Arc<Self>) {
        let me = self.clone();
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(600)).await;
                let s = me.settings();
                let due = chrono::DateTime::parse_from_rfc3339(&s.checked_at).map_or(true, |t| chrono::Utc::now().signed_duration_since(t).to_std().unwrap_or_default() >= EVERY);
                if s.added && s.auto_check && due {
                    match me.check().await {
                        Ok(n) => tracing::info!("package manager: Vellum's index read, {n} package versions"),
                        Err(e) => tracing::warn!("package manager: the daily check failed: {e}"),
                    }
                }
            }
        });
    }
}

/// What differs between two reads of a tablet: each package added, removed or with another version.
fn changes(before: &TabletState, after: &TabletState) -> Vec<Value> {
    let mut out = Vec::new();
    for (n, v) in &after.installed {
        match before.installed.get(n) {
            None => out.push(json!({"name": n, "to": v})),
            Some(b) if b != v => out.push(json!({"name": n, "from": b, "to": v})),
            _ => {}
        }
    }
    for (n, v) in &before.installed {
        if !after.installed.contains_key(n) {
            out.push(json!({"name": n, "from": v}));
        }
    }
    out
}

// ---- the web ui's routes, for admins only

pub fn routes() -> Router<S> {
    Router::new()
        .route("/ui/api/mods", get(overview).post(add).delete(remove_integration))
        .route("/ui/api/mods/settings", put(put_settings))
        .route("/ui/api/mods/check", post(check_now))
        .route("/ui/api/mods/tablets/{device}", get(tablet_view))
        .route("/ui/api/mods/tablets/{device}/selection", post(selection))
        .route("/ui/api/mods/tablets/{device}/offer", put(offer))
        .route("/ui/api/mods/tablets/{device}/queue", put(queue).delete(unqueue))
        .route("/ui/api/mods/stars/{name}", put(star))
        .route("/ui/api/mods/tablets/{device}/check-os/{os}", get(check_os))
        .route("/ui/api/mods/tablets/{device}/packages/{name}", get(package))
        .route("/ui/api/mods/tablets/{device}/packages/{name}/{kind}", get(package_text))
        .route("/ui/api/mods/tablets/{device}/packages/{name}/{kind}/pictures/{n}", get(package_picture))
        .route("/ui/api/mods/tablets/{device}/{verb}/{name}", get(plan).post(act))
}

fn refuse(code: StatusCode, msg: impl Into<String>) -> Response {
    (code, Json(json!({"error": msg.into()}))).into_response()
}

fn audit(admin: &Admin, what: &str, device: &str, result: &str) {
    tracing::info!(target: "audit", "package manager: {what} on device {device} by {}: {result}", admin.0.uid);
}

/// The admin's own linked tablets: device id, name, model.
fn own_tablets(app: &S, admin: &Admin) -> Vec<(String, String, String)> {
    let devices = app.db.devices(&admin.0.uid).unwrap_or_default();
    app.links
        .all()
        .into_iter()
        .filter(|(_, i)| i.linked)
        .filter_map(|(id, i)| {
            let d = devices.iter().find(|d| d["id"].as_str() == Some(id.as_str()))?;
            let model = i.board.trim_start_matches("reMarkable ").to_string();
            Some((id, d["description"].as_str().unwrap_or("").to_string(), model))
        })
        .collect()
}

fn own(app: &S, admin: &Admin, device: &str) -> Result<(), Response> {
    if !crate::link::valid_device(device) || !own_tablets(app, admin).iter().any(|(d, _, _)| d == device) {
        return Err(refuse(StatusCode::NOT_FOUND, "not one of your linked tablets"));
    }
    if !app.mods.settings().added {
        return Err(refuse(StatusCode::CONFLICT, "the package manager is not added: add it under Integrations"));
    }
    Ok(())
}

fn overview_json(app: &S, admin: &Admin) -> Value {
    let s = app.mods.settings();
    let kept = app.mods.tablets();
    let tablets: Vec<Value> = own_tablets(app, admin)
        .into_iter()
        .map(|(id, name, model)| {
            let st = kept.get(&id);
            json!({
                "device": id, "name": name, "model": model,
                "readAt": st.map_or("", |s| s.read_at.as_str()),
                "vellum": st.map(|s| s.present),
                "upgrades": st.map_or(0, |s| app.mods.upgrades(s)),
            })
        })
        .collect();
    json!({
        "added": s.added, "autoCheck": s.auto_check, "checkedAt": s.checked_at, "checkError": s.check_error,
        "packages": app.mods.packages("aarch64").map_or(0, |p| p.len()),
        "tablets": tablets,
    })
}

async fn overview(State(app): State<S>, admin: Admin) -> Response {
    Json(overview_json(&app, &admin)).into_response()
}

async fn add(State(app): State<S>, admin: Admin) -> Response {
    if let Err(e) = app.mods.change(|s| {
        s.added = true;
        s.auto_check = true;
    }) {
        return refuse(StatusCode::INTERNAL_SERVER_ERROR, e);
    }
    audit(&admin, "added", "-", "the package manager is on");
    // the index at once, so Discover has packages
    let mods = app.mods.clone();
    tokio::spawn(async move {
        if let Err(e) = mods.check().await {
            tracing::warn!("package manager: the first read of the index failed: {e}");
        }
    });
    Json(overview_json(&app, &admin)).into_response()
}

async fn remove_integration(State(app): State<S>, admin: Admin) -> Response {
    if let Err(e) = app.mods.change(|s| s.added = false) {
        return refuse(StatusCode::INTERNAL_SERVER_ERROR, e);
    }
    audit(&admin, "removed", "-", "the package manager is off; the tablets keep their packages");
    Json(overview_json(&app, &admin)).into_response()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PutSettings {
    auto_check: bool,
}

async fn put_settings(State(app): State<S>, admin: Admin, Json(req): Json<PutSettings>) -> Response {
    match app.mods.change(|s| s.auto_check = req.auto_check) {
        Ok(_) => Json(overview_json(&app, &admin)).into_response(),
        Err(e) => refuse(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

async fn check_now(State(app): State<S>, admin: Admin) -> Response {
    if !app.mods.settings().added {
        return refuse(StatusCode::CONFLICT, "the package manager is not added: add it under Integrations");
    }
    match app.mods.check().await {
        Ok(_) => Json(overview_json(&app, &admin)).into_response(),
        Err(e) => refuse(StatusCode::BAD_GATEWAY, e),
    }
}

#[derive(Deserialize)]
struct ViewQuery {
    #[serde(default)]
    read: bool,
}

async fn tablet_view(State(app): State<S>, admin: Admin, Path(device): Path<String>, Query(q): Query<ViewQuery>) -> Response {
    if let Err(r) = own(&app, &admin, &device) {
        return r;
    }
    let (state, error) = match (q.read, app.mods.tablet(&device)) {
        (false, Some(s)) => (Some(s), String::new()),
        (_, kept) => match app.mods.read(&device).await {
            Ok(s) => (Some(s), String::new()),
            Err(e) => (kept, e),
        },
    };
    let Some(s) = state else {
        return refuse(StatusCode::BAD_GATEWAY, error);
    };
    let packages = match app.mods.packages_or_fetch(tablet::apk_arch(&s.arch)).await {
        Ok(p) => p,
        Err(e) => return refuse(StatusCode::BAD_GATEWAY, e),
    };
    let device_name = resolve::device(&s.machine).map_or("this tablet", |(d, _)| resolve::model_words(d));
    let mut rows = Manager::rows(&packages, &s);
    let meta = app.mods.metadata();
    let stats = app.mods.stats();
    // a package's first release: the earliest build of any of its versions in the index
    let mut added: HashMap<&str, u64> = HashMap::new();
    for p in packages.iter().filter(|p| p.built > 0) {
        added.entry(p.name.as_str()).and_modify(|t| *t = (*t).min(p.built)).or_insert(p.built);
    }
    for r in &mut rows {
        let name = r["name"].as_str().unwrap_or_default().to_string();
        let m = meta.get(&name).cloned().unwrap_or_default();
        r["categories"] = json!(m.categories);
        r["author"] = json!(m.author);
        r["status"] = json!(m.status);
        r["released"] = json!(m.released);
        r["firstReleased"] = json!(m.first_released);
        r["downloads"] = json!(stats.downloads.get(&name).copied().unwrap_or(0));
        r["downloadsAll"] = json!(stats.all.get(&name).copied().unwrap_or(0));
        r["added"] = json!(added.get(name.as_str()).copied().unwrap_or(0));
        r["framework"] = json!(stats.frameworks.binary_search(&name).is_ok());
    }
    rows.extend(items::rows(&pieces_of(&app, &device)));
    Json(json!({
        "device": device, "model": device_name, "os": s.os, "osver": s.osver, "vellum": s.present, "reenable": s.reenable,
        "readAt": s.read_at, "error": error, "busy": app.mods.busy.lock().unwrap_or_else(|p| p.into_inner()).contains(&device),
        "rows": rows,
        "offerAnswered": app.mods.offer_answered(&device),
        "startsClearAt": s.starts_clear_at,
        "queued": app.mods.queued(&device),
        "queueResult": app.mods.take_queue_result(&device),
        "starred": app.mods.stars(&admin.0.uid),
    }))
    .into_response()
}

/// GET: Check OS, for software the owner typed, from the tablet's last read; the tablet is not asked.
async fn check_os(State(app): State<S>, admin: Admin, Path((device, os)): Path<(String, String)>) -> Response {
    if let Err(r) = own(&app, &admin, &device) {
        return r;
    }
    let parts: Vec<&str> = os.split('.').collect();
    if os.len() > 20 || !(2..=4).contains(&parts.len()) || parts.iter().any(|p| p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit())) {
        return refuse(StatusCode::BAD_REQUEST, "a software version is numbers and dots, such as 3.30.0.1");
    }
    let Some(s) = app.mods.tablet(&device) else {
        return refuse(StatusCode::CONFLICT, "what Vellum has on the tablet is not read yet: open Mods once");
    };
    let packages = match app.mods.packages_or_fetch(tablet::apk_arch(&s.arch)).await {
        Ok(p) => p,
        Err(e) => return refuse(StatusCode::BAD_GATEWAY, e),
    };
    Json(json!({"os": os, "now": s.os, "rows": Manager::check_os(&packages, &s, &os)})).into_response()
}

/// GET: one package's preview, from what the server has already read: every version in the signed index with what it
/// needs of the tablet, and what Vellum's metadata adds. The tablet is not asked, and nothing else is fetched.
async fn package(State(app): State<S>, admin: Admin, Path((device, name)): Path<(String, String)>) -> Response {
    if let Err(r) = own(&app, &admin, &device) {
        return r;
    }
    if !valid_name(&name) {
        return refuse(StatusCode::BAD_REQUEST, "not a package name");
    }
    let Some(s) = app.mods.tablet(&device) else {
        return refuse(StatusCode::CONFLICT, "what Vellum has on the tablet is not read yet: open Mods once");
    };
    let packages = match app.mods.packages_or_fetch(tablet::apk_arch(&s.arch)).await {
        Ok(p) => p,
        Err(e) => return refuse(StatusCode::BAD_GATEWAY, e),
    };
    let Some(versions) = Manager::versions(&packages, &s, &name) else {
        return refuse(StatusCode::NOT_FOUND, format!("Vellum's index has no {name}"));
    };
    let m = app.mods.metadata().remove(&name).unwrap_or_default();
    // a README or changelog the preview reads, or only its link when it is elsewhere
    let text = |url: &str| json!({"shown": readme::source(url).is_some(), "link": url});
    Json(json!({"name": name, "versions": versions, "maintainer": m.maintainer, "donate": m.donate, "readme": text(&m.readme), "changelog": text(&m.changelog)})).into_response()
}

/// The address of a package's README or changelog that the preview reads: only for an administrator's own tablet, a
/// package in the signed index of its architecture, and the address Vellum's metadata gives on [`readme::HOST`].
async fn preview_source(app: &S, admin: &Admin, device: &str, name: &str, kind: &str) -> Result<reqwest::Url, Response> {
    own(app, admin, device)?;
    if !valid_name(name) || !matches!(kind, "readme" | "changelog") {
        return Err(refuse(StatusCode::BAD_REQUEST, "not a package's README or changelog"));
    }
    let s = app.mods.tablet(device).ok_or_else(|| refuse(StatusCode::CONFLICT, "what Vellum has on the tablet is not read yet: open Mods once"))?;
    let packages = app.mods.packages_or_fetch(tablet::apk_arch(&s.arch)).await.map_err(|e| refuse(StatusCode::BAD_GATEWAY, e))?;
    if !packages.iter().any(|p| p.name == name) {
        return Err(refuse(StatusCode::NOT_FOUND, format!("Vellum's index has no {name}")));
    }
    let m = app.mods.metadata().remove(name).unwrap_or_default();
    readme::source(if kind == "readme" { &m.readme } else { &m.changelog }).ok_or_else(|| refuse(StatusCode::NOT_FOUND, format!("{name} has no {kind} this server reads")))
}

/// The page address of picture `n` of a package's README or changelog.
fn picture_path(device: &str, name: &str, kind: &str, n: usize) -> String {
    format!("/ui/api/mods/tablets/{}/packages/{name}/{kind}/pictures/{n}", urlencoding::encode(device))
}

/// GET: a package's README or changelog as HTML for its preview, read by this server (see [`readme`]).
async fn package_text(State(app): State<S>, admin: Admin, Path((device, name, kind)): Path<(String, String, String)>) -> Response {
    let url = match preview_source(&app, &admin, &device, &name, &kind).await {
        Ok(u) => u,
        Err(r) => return r,
    };
    match app.mods.previews.text(&url).await {
        Ok(md) => {
            // rendered off the async threads: a README may be up to its cap
            let link = url.to_string();
            let path = move |n| picture_path(&device, &name, &kind, n);
            match tokio::task::spawn_blocking(move || readme::render(&md, &url, &path).0).await {
                Ok(html) => Json(json!({"html": html, "link": link})).into_response(),
                Err(_) => refuse(StatusCode::INTERNAL_SERVER_ERROR, "the text could not be shown"),
            }
        }
        Err(e) => refuse(StatusCode::BAD_GATEWAY, e),
    }
}

/// GET: picture `n` of a package's README or changelog, read by this server and checked; the browser never asks
/// another host for it.
async fn package_picture(State(app): State<S>, admin: Admin, Path((device, name, kind, n)): Path<(String, String, String, usize)>) -> Response {
    let url = match preview_source(&app, &admin, &device, &name, &kind).await {
        Ok(u) => u,
        Err(r) => return r,
    };
    let md = match app.mods.previews.text(&url).await {
        Ok(md) => md,
        Err(e) => return refuse(StatusCode::BAD_GATEWAY, e),
    };
    let pictures = match tokio::task::spawn_blocking(move || readme::render(&md, &url, &|_| String::new()).1).await {
        Ok(p) => p,
        Err(_) => return refuse(StatusCode::INTERNAL_SERVER_ERROR, "the picture could not be found"),
    };
    let Some(picture) = pictures.get(n) else {
        return refuse(StatusCode::NOT_FOUND, "no such picture");
    };
    match app.mods.previews.picture(picture).await {
        Ok((body, kind)) => (
            [
                (axum::http::header::CONTENT_TYPE, kind),
                (axum::http::header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
                (axum::http::header::CACHE_CONTROL, "private, max-age=86400"),
                (axum::http::header::CONTENT_SECURITY_POLICY, "default-src 'none'"),
            ],
            body,
        )
            .into_response(),
        Err(e) => refuse(StatusCode::BAD_GATEWAY, e),
    }
}

/// The link's view of the pieces on a tablet; empty before its first read.
fn pieces_of(app: &S, device: &str) -> BTreeMap<&'static str, crate::link::pieces::Piece> {
    app.links.info(device).map(|i| crate::link::pieces::states(&i.installed, i.dispatcher)).unwrap_or_default()
}

#[derive(Deserialize)]
struct SelectionRequest {
    names: Vec<String>,
}

/// POST {names}: what installing them does, Vellum's packages and Server packages together.
async fn selection(State(app): State<S>, admin: Admin, Path(device): Path<String>, Json(req): Json<SelectionRequest>) -> Response {
    if let Err(r) = own(&app, &admin, &device) {
        return r;
    }
    match app.mods.select(&device, &req.names, &pieces_of(&app, &device)).await {
        Ok(sel) => Json(json!(sel)).into_response(),
        Err(e) => refuse(StatusCode::BAD_REQUEST, e),
    }
}

#[derive(Deserialize)]
struct StarRequest {
    starred: bool,
}

/// PUT {starred}: stars or unstars a package, or a Server package, for the account.
async fn star(State(app): State<S>, admin: Admin, Path(name): Path<String>, Json(req): Json<StarRequest>) -> Response {
    if !valid_name(&name) && items::item(&name).is_none() {
        return refuse(StatusCode::BAD_REQUEST, "not a package name");
    }
    match app.mods.star(&admin.0.uid, &name, req.starred) {
        Ok(starred) => Json(json!({"starred": starred})).into_response(),
        Err(e) => refuse(StatusCode::BAD_REQUEST, e),
    }
}

#[derive(Deserialize)]
struct OfferAnswer {
    tripletap: bool,
}

/// PUT {tripletap}: the answer to the triple-tap offer, kept so it is asked once.
async fn offer(State(app): State<S>, admin: Admin, Path(device): Path<String>, Json(a): Json<OfferAnswer>) -> Response {
    if let Err(r) = own(&app, &admin, &device) {
        return r;
    }
    match app.mods.answer_offer(&device, a.tripletap) {
        Ok(()) => Json(json!({"answered": true})).into_response(),
        Err(e) => refuse(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

async fn plan(State(app): State<S>, admin: Admin, Path((device, verb, name)): Path<(String, String, String)>) -> Response {
    if let Err(r) = own(&app, &admin, &device) {
        return r;
    }
    match app.mods.plan(&device, &verb, &name).await {
        Ok((plan, _)) => Json(json!(plan)).into_response(),
        Err(e) => refuse(StatusCode::BAD_REQUEST, e),
    }
}

#[derive(serde::Deserialize, Default)]
struct Confirmed {
    #[serde(default)]
    confirmed: String,
}

#[derive(Deserialize)]
struct QueueRequest {
    verb: String,
    names: Vec<String>,
    seconds: u64,
}

/// PUT {verb, names, seconds} ?confirmed=<verb>: "Run it then": the action the start guard held back runs once it
/// lets it through. It is confirmed as the action itself is.
async fn queue(State(app): State<S>, admin: Admin, Path(device): Path<String>, axum::extract::Query(q): axum::extract::Query<Confirmed>, Json(req): Json<QueueRequest>) -> Response {
    if let Err(r) = own(&app, &admin, &device) {
        return r;
    }
    if q.confirmed != req.verb {
        return refuse(StatusCode::BAD_REQUEST, format!("{} changes the tablet and runs only once confirmed on its page", req.verb));
    }
    match app.mods.queue(&device, &req.verb, req.names, req.seconds, &admin.0.uid) {
        Ok(queued) => {
            audit(&admin, &format!("{} {} queued for {}", queued.verb, queued.names.join(","), queued.at), &device, "waits");
            Json(json!(queued)).into_response()
        }
        Err(e) => refuse(StatusCode::BAD_REQUEST, e),
    }
}

/// DELETE: the queued action of a tablet is dropped.
async fn unqueue(State(app): State<S>, admin: Admin, Path(device): Path<String>) -> Response {
    if let Err(r) = own(&app, &admin, &device) {
        return r;
    }
    let had = app.mods.unqueue(&device);
    if let Some(running) = had {
        audit(&admin, "the queued action", &device, if running { "cancelled while it ran: nothing more after it" } else { "cancelled" });
    }
    Json(json!({"cancelled": had.is_some(), "running": had == Some(true)})).into_response()
}

/// POST ?confirmed=<verb>: a package action runs only as the press the owner confirmed on its page.
async fn act(State(app): State<S>, admin: Admin, Path((device, verb, name)): Path<(String, String, String)>, axum::extract::Query(q): axum::extract::Query<Confirmed>) -> Response {
    if let Err(r) = own(&app, &admin, &device) {
        return r;
    }
    if q.confirmed != verb {
        return refuse(StatusCode::BAD_REQUEST, format!("{verb} changes the tablet and runs only once confirmed on its page"));
    }
    let what = format!("{verb} {name}");
    match app.mods.act(&device, &verb, &name).await {
        Ok(result) => {
            audit(&admin, &what, &device, if result["ok"].as_bool() == Some(true) { "done" } else { result["error"].as_str().unwrap_or("failed") });
            Json(result).into_response()
        }
        Err(e) => {
            audit(&admin, &what, &device, &e);
            refuse(StatusCode::BAD_REQUEST, e)
        }
    }
}
