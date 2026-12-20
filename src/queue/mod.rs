//! The tablet queue: an action that cannot run now (the tablet is away, its interface was started too often lately,
//! its battery is low) waits here and runs when the tablet can take it. Routes: `POST/GET /ui/api/tablets/{id}/queue`
//! and `DELETE /ui/api/tablets/{id}/queue/{qid}`, for an administrator's own linked tablet.
//!
//! An entry runs through the same code a press on the page does ([`Backend::run`]). When it comes due it is checked
//! again: the account that asked must still be an administrator and the tablet still paired to it and linked; a
//! Cancel before that wins, and a newer request for the same action replaces the waiting one. Unlink, Unpair, a put
//! back, a software install, a slot switch and a reboot are never queued: they run only on a press.
//!
//! Entries are kept in `<data>/queue.json`, written aside and renamed on every change. After a restart of the server
//! a waiting entry waits on; one that was running is marked failed ("the server restarted while it ran"), never run
//! a second time.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub mod api;
pub mod plan;
#[cfg(test)]
mod tests;

/// How often waiting entries are looked at.
pub const TICK: Duration = Duration::from_secs(60);
/// The most entries one tablet holds waiting.
pub const MOST_WAITING: usize = 20;
/// How long an entry waits at most, and how long a finished one stays listed.
pub const LONGEST_WAIT: chrono::Duration = chrono::Duration::days(7);
pub const KEPT_AFTER: chrono::Duration = chrono::Duration::hours(24);
/// The battery a "when charged" entry waits for, unless the tablet charges.
pub const CHARGED_PCT: u8 = 50;
/// The most times an entry that found the tablet not ready when it ran waits again.
pub const MOST_TRIES: u32 = 20;

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// What the queue needs to know of a tablet now, from the link.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Ready {
    pub reachable: bool,
    /// what it is busy with, if it is
    pub busy: Option<String>,
    /// percent and whether it charges, when known
    pub battery: Option<(u8, bool)>,
    /// before then, the interface may not be started again
    pub restarts_ok_at: Option<DateTime<Utc>>,
}

/// An action the queue takes: its words for the page, whether it starts the tablet's interface again, and whether it
/// runs only when the owner confirmed it by name.
#[derive(Debug, Clone, PartialEq)]
pub struct Known {
    pub label: String,
    pub restarts: bool,
    pub confirm: bool,
}

/// How a run ended: done, not run as the tablet was not ready after all (it waits again), or failed.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    Done(String),
    NotNow(String),
    Failed(String),
}

/// The rest of the server, as the queue uses it.
pub trait Backend: Send + Sync {
    /// The action's words and needs, or None when it is not one the queue takes (with these `args`).
    fn known(&self, action: &str, args: &Value) -> Option<Known>;
    /// None when `by` may still run an action on `device`; else why not.
    fn gate(&self, by: &str, device: &str) -> Option<String>;
    fn ready<'a>(&'a self, device: &'a str) -> BoxFuture<'a, Ready>;
    fn run<'a>(&'a self, entry: &'a Entry) -> BoxFuture<'a, Outcome>;
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Waiting,
    Running,
    Done,
    Failed,
}

/// When an entry may run: once the tablet is back, at a time (and back), or once it is charged (and back).
#[derive(Debug, Clone, PartialEq, Default)]
pub enum When {
    #[default]
    Back,
    At(DateTime<Utc>),
    Charged,
}

impl When {
    pub fn parse(s: &str, now: DateTime<Utc>) -> Result<When, String> {
        match s {
            "back" => Ok(When::Back),
            "charged" => Ok(When::Charged),
            _ => {
                let at = s.strip_prefix("at:").ok_or("when is back, charged or at:<time>")?;
                let at = DateTime::parse_from_rfc3339(at).map_err(|_| "at:<time> is an RFC 3339 time")?.with_timezone(&Utc);
                if at > now + LONGEST_WAIT {
                    return Err("an action waits at most 7 days".into());
                }
                Ok(When::At(at))
            }
        }
    }

    /// A kept entry's `when`, read back without the bound a new one has.
    fn parse_kept(s: &str) -> When {
        match s.strip_prefix("at:").and_then(|t| DateTime::parse_from_rfc3339(t).ok()) {
            Some(t) => When::At(t.with_timezone(&Utc)),
            None if s == "charged" => When::Charged,
            None => When::Back,
        }
    }

    fn words(&self) -> String {
        match self {
            When::Back => "back".into(),
            When::Charged => "charged".into(),
            When::At(t) => format!("at:{}", t.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub id: u64,
    pub action: String,
    pub args: Value,
    pub label: String,
    pub when: String,
    /// when it runs, when the time is known
    pub run_at: Option<String>,
    pub state: State,
    /// while it waits: what it waits for; once it ended: how
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    pub queued_at: String,
    #[serde(skip)]
    pub by: String,
    #[serde(skip)]
    pub device: String,
    /// the address the tablet reaches this server at, as the page that queued it was opened
    #[serde(skip)]
    pub upstream: String,
    #[serde(skip)]
    pub at: When,
    #[serde(skip)]
    restarts: bool,
    #[serde(skip)]
    queued: DateTime<Utc>,
    #[serde(skip)]
    ended: Option<DateTime<Utc>>,
    #[serde(skip)]
    tries: u32,
    /// cancelled while it ran: it is not queued again after
    #[serde(skip)]
    cancelled: bool,
}


/// Why an entry cannot run now, or None when it may.
pub fn waits_for(at: &When, restarts: bool, r: &Ready, now: DateTime<Utc>) -> Option<String> {
    if let When::At(t) = at {
        if *t > now {
            return Some(format!("runs at {}", t.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)));
        }
    }
    if !r.reachable {
        return Some("waits for the tablet to be back".into());
    }
    if let Some(what) = &r.busy {
        return Some(format!("waits while the tablet is busy: {what}"));
    }
    if restarts {
        if let Some(ok) = r.restarts_ok_at.filter(|ok| *ok > now) {
            return Some(format!("waits until the tablet's interface may start again, at {}", ok.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)));
        }
    }
    if *at == When::Charged {
        match r.battery {
            Some((pct, charging)) if charging || pct >= CHARGED_PCT => {}
            Some(_) => return Some(format!("waits for the battery to charge to {CHARGED_PCT} %")),
            None => return Some("waits for the tablet's battery to be known".into()),
        }
    }
    None
}

/// An entry as kept on disk: what the page sees, and what the queue keeps to itself.
#[derive(Serialize, Deserialize)]
struct Kept {
    #[serde(flatten)]
    entry: Entry,
    by: String,
    device: String,
    upstream: String,
    restarts: bool,
    queued: DateTime<Utc>,
    ended: Option<DateTime<Utc>>,
    tries: u32,
}

pub struct Queue {
    entries: Mutex<HashMap<String, Vec<Entry>>>,
    next: AtomicU64,
    backend: Mutex<Option<Arc<dyn Backend>>>,
    /// where the entries are kept; none in the tests
    file: Option<std::path::PathBuf>,
}

impl Default for Queue {
    fn default() -> Queue {
        Queue { entries: Mutex::new(HashMap::new()), next: AtomicU64::new(1), backend: Mutex::new(None), file: None }
    }
}

fn time(t: DateTime<Utc>) -> String {
    t.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

impl Queue {
    #[cfg(test)]
    pub fn new() -> Arc<Queue> {
        Arc::new(Queue::default())
    }

    /// The queue kept in `dir/queue.json`, read back as it was: what ran when the server stopped did not finish here.
    /// A file that cannot be read stops the start rather than an empty queue being written over it; one whose words
    /// do not parse is kept aside ([`crate::kept`]).
    pub fn kept_in(dir: &std::path::Path, now: DateTime<Utc>) -> Result<Arc<Queue>, crate::kept::Unreadable> {
        let file = dir.join("queue.json");
        let kept: Vec<Kept> = crate::kept::load(&file)?.unwrap_or_default();
        let mut entries: HashMap<String, Vec<Entry>> = HashMap::new();
        let mut next = 1;
        for k in kept {
            let mut e = k.entry;
            (e.by, e.device, e.upstream, e.restarts, e.queued, e.ended, e.tries) = (k.by, k.device, k.upstream, k.restarts, k.queued, k.ended, k.tries);
            e.at = When::parse_kept(&e.when);
            if e.state == State::Running {
                e.state = State::Failed;
                e.note = "Not finished here: the server restarted while it ran. Look at the tablet before you try again.".into();
                e.ended = Some(now);
            }
            next = next.max(e.id + 1);
            entries.entry(e.device.clone()).or_default().push(e);
        }
        Ok(Arc::new(Queue { entries: Mutex::new(entries), next: AtomicU64::new(next), backend: Mutex::new(None), file: Some(file) }))
    }

    /// Writes the entries aside and renames them over the kept ones.
    fn save(&self, all: &HashMap<String, Vec<Entry>>) {
        let Some(file) = &self.file else { return };
        let kept: Vec<Kept> = all
            .values()
            .flatten()
            .map(|e| Kept { entry: e.clone(), by: e.by.clone(), device: e.device.clone(), upstream: e.upstream.clone(), restarts: e.restarts, queued: e.queued, ended: e.ended, tries: e.tries })
            .collect();
        let Ok(data) = serde_json::to_vec(&kept) else { return };
        let aside = file.with_extension("json.part");
        if std::fs::write(&aside, data).and_then(|_| std::fs::rename(&aside, file)).is_err() {
            tracing::warn!("tablet queue: the entries could not be kept on disk");
        }
    }

    fn backend(&self) -> Option<Arc<dyn Backend>> {
        self.backend.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }

    fn entries(&self) -> std::sync::MutexGuard<'_, HashMap<String, Vec<Entry>>> {
        self.entries.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Sets what the queue runs through, and starts looking at it every [`TICK`] (in a runtime).
    pub fn start(self: &Arc<Self>, backend: Arc<dyn Backend>) {
        *self.backend.lock().unwrap_or_else(|p| p.into_inner()) = Some(backend);
        if tokio::runtime::Handle::try_current().is_ok() {
            let q = Arc::downgrade(self);
            tokio::spawn(async move {
                loop {
                    tokio::time::sleep(TICK).await;
                    let Some(q) = q.upgrade() else { break };
                    q.tick(Utc::now()).await;
                }
            });
        }
    }

    /// Queues `action` on `device` for `by`. A waiting entry of the same action and args is replaced: the newest wins.
    #[allow(clippy::too_many_arguments)]
    pub fn add(&self, by: &str, device: &str, action: &str, args: Value, when: &str, upstream: &str, now: DateTime<Utc>) -> Result<Entry, String> {
        let b = self.backend().ok_or("the queue is not ready")?;
        let known = allowed(b.as_ref(), action, &args)?;
        if let Some(why) = b.gate(by, device) {
            return Err(why);
        }
        let at = When::parse(when, now)?;
        let run_at = match &at {
            When::At(t) => Some(time(*t)),
            _ => None,
        };
        let entry = Entry {
            id: self.next.fetch_add(1, Ordering::Relaxed),
            action: action.to_string(),
            args,
            label: known.label,
            when: at.words(),
            run_at,
            state: State::Waiting,
            note: String::new(),
            queued_at: time(now),
            by: by.to_string(),
            device: device.to_string(),
            upstream: upstream.to_string(),
            at,
            restarts: known.restarts,
            queued: now,
            ended: None,
            tries: 0,
            cancelled: false,
        };
        let mut all = self.entries();
        let list = all.entry(device.to_string()).or_default();
        list.retain(|e| !(e.state == State::Waiting && e.action == entry.action && e.args == entry.args));
        if list.iter().filter(|e| e.state == State::Waiting).count() >= MOST_WAITING {
            return Err(format!("at most {MOST_WAITING} actions wait for one tablet"));
        }
        list.push(entry.clone());
        self.save(&all);
        tracing::info!(target: "audit", "tablet queue: {} of device {device} by {by}: queued ({})", entry.action, entry.when);
        Ok(entry)
    }

    /// The tablet's entries: waiting, running, and those that ended in the last [`KEPT_AFTER`].
    pub fn list(&self, device: &str, now: DateTime<Utc>) -> Vec<Entry> {
        let mut all = self.entries();
        let Some(list) = all.get_mut(device) else { return Vec::new() };
        let before = list.len();
        list.retain(|e| e.ended.is_none_or(|t| now - t < KEPT_AFTER));
        let out = list.clone();
        if out.len() != before {
            self.save(&all);
        }
        out
    }

    /// Cancels an entry: one waiting is taken off; one running finishes, as it cannot be stopped midway. None when
    /// the tablet has no such entry; else whether it was running.
    pub fn cancel(&self, by: &str, device: &str, id: u64) -> Option<bool> {
        let mut all = self.entries();
        let list = all.get_mut(device)?;
        let at = list.iter().position(|e| e.id == id && matches!(e.state, State::Waiting | State::Running))?;
        let running = list[at].state == State::Running;
        if running {
            list[at].cancelled = true;
            tracing::info!(target: "audit", "tablet queue: {} of device {device} by {by}: cancelled while it runs", list[at].action);
        } else {
            let e = list.remove(at);
            tracing::info!(target: "audit", "tablet queue: {} of device {device} by {by}: cancelled", e.action);
        }
        self.save(&all);
        Some(running)
    }

    /// Ends an entry that is still its own (a Cancel may have taken it off meanwhile).
    fn end(&self, device: &str, id: u64, state: State, note: String, now: DateTime<Utc>) {
        let mut all = self.entries();
        if let Some(e) = all.get_mut(device).and_then(|l| l.iter_mut().find(|e| e.id == id)) {
            e.state = state;
            e.note = note;
            e.ended = Some(now);
        }
        self.save(&all);
    }

    /// Looks at every tablet with entries waiting, and runs on each the first that is due. One entry runs at a time
    /// per tablet.
    pub async fn tick(&self, now: DateTime<Utc>) {
        let Some(b) = self.backend() else { return };
        // who asked each waiting entry, checked every time: an entry of an account or tablet that no longer may ends
        let askers: Vec<(String, String)> = {
            let all = self.entries();
            let mut v: Vec<(String, String)> = all.iter().flat_map(|(d, l)| l.iter().filter(|e| e.state == State::Waiting).map(|e| (d.clone(), e.by.clone()))).collect();
            v.sort();
            v.dedup();
            v
        };
        let refused: Vec<(String, String, String)> = askers.into_iter().filter_map(|(d, by)| b.gate(&by, &d).map(|why| (d, by, why))).collect();
        let devices: Vec<String> = {
            let mut all = self.entries();
            for (d, by, why) in &refused {
                for e in all.get_mut(d).into_iter().flatten().filter(|e| e.state == State::Waiting && &e.by == by) {
                    tracing::info!(target: "audit", "tablet queue: {} of device {d} by {by}: not run: {why}", e.action);
                    e.state = State::Failed;
                    e.note = format!("Not run: {why}.");
                    e.ended = Some(now);
                }
            }
            for list in all.values_mut() {
                for e in list.iter_mut().filter(|e| e.state == State::Waiting && now - e.queued > LONGEST_WAIT) {
                    e.state = State::Failed;
                    e.note = "Not run: it waited 7 days.".into();
                    e.ended = Some(now);
                }
            }
            self.save(&all);
            all.iter().filter(|(_, l)| l.iter().any(|e| e.state == State::Waiting) && !l.iter().any(|e| e.state == State::Running)).map(|(d, _)| d.clone()).collect()
        };
        for device in devices {
            self.run_next(b.as_ref(), &device, now).await;
        }
    }

    async fn run_next(&self, b: &dyn Backend, device: &str, now: DateTime<Utc>) {
        let ready = b.ready(device).await;
        // the first entry that is due, marked running; every other notes what it waits for
        let entry = {
            let mut all = self.entries();
            let Some(list) = all.get_mut(device) else { return };
            if list.iter().any(|e| e.state == State::Running) {
                return;
            }
            let mut chosen = None;
            for e in list.iter_mut().filter(|e| e.state == State::Waiting) {
                match waits_for(&e.at, e.restarts, &ready, now) {
                    Some(why) => e.note = why,
                    None if chosen.is_none() => {
                        e.state = State::Running;
                        e.note = String::new();
                        chosen = Some(e.clone());
                    }
                    None => e.note = "waits for the one before it".into(),
                }
            }
            // kept as running before it runs: a restart of the server then never runs it twice
            self.save(&all);
            chosen
        };
        let Some(entry) = entry else { return };
        // checked again as it comes due: who asked, and the tablet
        if let Some(why) = b.gate(&entry.by, device) {
            tracing::info!(target: "audit", "tablet queue: {} of device {device} by {}: not run: {why}", entry.action, entry.by);
            self.end(device, entry.id, State::Failed, format!("Not run: {why}."), now);
            return;
        }
        // and the action itself, as a new request would be: an entry kept from an older build or changed by hand
        // never runs more than one could ask for now
        if let Err(why) = allowed(b, &entry.action, &entry.args) {
            tracing::info!(target: "audit", "tablet queue: {} of device {device} by {}: not run: {why}", entry.action, entry.by);
            self.end(device, entry.id, State::Failed, format!("Not run: {why}."), now);
            return;
        }
        let outcome = b.run(&entry).await;
        let said = match &outcome {
            Outcome::Done(s) => format!("done: {s}"),
            Outcome::NotNow(s) => format!("not ready, waits again: {s}"),
            Outcome::Failed(s) => format!("failed: {s}"),
        };
        tracing::info!(target: "audit", "tablet queue: {} of device {device} by {}: {said}", entry.action, entry.by);
        match outcome {
            Outcome::Done(s) => self.end(device, entry.id, State::Done, s, now),
            Outcome::Failed(s) => self.end(device, entry.id, State::Failed, s, now),
            Outcome::NotNow(s) => {
                let mut all = self.entries();
                let Some(list) = all.get_mut(device) else { return };
                // a Cancel, or a newer request for the same action, while it ran: it does not wait again
                let newer = list.iter().any(|e| e.id != entry.id && e.state == State::Waiting && e.action == entry.action && e.args == entry.args);
                if list.iter().any(|e| e.id == entry.id && e.cancelled) || newer {
                    list.retain(|e| e.id != entry.id);
                } else if let Some(e) = list.iter_mut().find(|e| e.id == entry.id) {
                    e.tries += 1;
                    if e.tries >= MOST_TRIES {
                        e.state = State::Failed;
                        e.note = format!("Not run: the tablet was not ready {MOST_TRIES} times: {s}");
                        e.ended = Some(now);
                    } else {
                        e.state = State::Waiting;
                        e.note = s;
                    }
                }
                self.save(&all);
            }
        }
    }

    /// The JSON of a tablet's entries, for the page.
    pub fn json(&self, device: &str, now: DateTime<Utc>) -> Value {
        json!(self.list(device, now))
    }
}

/// Whether the queue takes `action` with `args`: on its list, and confirmed by name where its press asks for that.
fn allowed(b: &dyn Backend, action: &str, args: &Value) -> Result<Known, String> {
    let known = b.known(action, args).ok_or("not an action the queue takes")?;
    if known.confirm && args["confirmed"].as_str() != Some(action) {
        return Err("it is queued only once confirmed on its page".into());
    }
    Ok(known)
}
