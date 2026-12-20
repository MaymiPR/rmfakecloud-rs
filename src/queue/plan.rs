//! Update everything: one plan of what a tablet can update (a backup first, then Vellum's packages, then this
//! server's extras), and its run, step by step through the existing actions, stopping at the first failure.
//!
//! A newer software version is listed as a step of its own, with the packages it would break, but never runs in a
//! plan: installing it is its own confirmed press on the tablet's page. The plan's id stands for its exact steps and
//! versions; a run of an id that no longer matches what the tablet has is refused, so one confirmation covers exactly
//! what was shown.

use serde::Serialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use crate::sync::Mutex;

/// One step of a plan.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Step {
    /// "backup", "mods", "extra" or "software"
    pub kind: &'static str,
    /// the link action of an extra; empty for the others
    #[serde(skip_serializing_if = "str::is_empty")]
    pub action: &'static str,
    pub title: String,
    /// the packages of a "mods" step, each with its versions
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub packages: Vec<Value>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub from: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub to: String,
    /// it runs only on a press of its own, never in the plan's run
    pub own_press: bool,
}

/// What a tablet can update, in the order it runs.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub id: String,
    pub steps: Vec<Step>,
    /// the installed packages that have no version for the newer software, when there is one
    pub breaks: Vec<Value>,
    /// what stops a part of it, or the owner should know
    pub notes: Vec<String>,
}

/// An extra this server can update on the tablet: its action, title and versions.
pub struct Extra {
    pub action: &'static str,
    pub title: &'static str,
    pub from: String,
    pub to: String,
}

/// The plan from what the tablet has: Vellum's upgrades (`mods`, each a package with its versions), the extras with
/// an update, and a newer software version with its size.
pub fn plan_for(mods: Vec<Value>, mut extras: Vec<Extra>, software: Option<(String, String, u64)>, breaks: Vec<Value>, notes: Vec<String>) -> Plan {
    let mut steps = Vec::new();
    // triple-tap last: it brings the mods back after a restart, so it is installed once they are there
    extras.sort_by_key(|e| e.action == "install-tripletap");
    if !mods.is_empty() || !extras.is_empty() {
        steps.push(Step { kind: "backup", action: "", title: "Back up the tablet".into(), packages: Vec::new(), from: String::new(), to: String::new(), own_press: false });
    }
    if !mods.is_empty() {
        let title = if mods.len() == 1 { "Update 1 package".to_string() } else { format!("Update {} packages", mods.len()) };
        steps.push(Step { kind: "mods", action: "", title, packages: mods, from: String::new(), to: String::new(), own_press: false });
    }
    for e in extras {
        steps.push(Step { kind: "extra", action: e.action, title: format!("Update {}", e.title), packages: Vec::new(), from: e.from, to: e.to, own_press: false });
    }
    let breaks = if let Some((from, to, size)) = software {
        steps.push(Step { kind: "software", action: "", title: format!("Install software {to} ({} MB)", size.div_ceil(1_000_000)), packages: Vec::new(), from, to, own_press: true });
        breaks
    } else {
        Vec::new()
    };
    let id = id_of(&steps);
    Plan { id, steps, breaks, notes }
}

/// The id of exactly these steps and versions.
fn id_of(steps: &[Step]) -> String {
    let mut h = Sha256::new();
    h.update(serde_json::to_vec(steps).unwrap_or_default());
    h.finalize().iter().take(12).map(|b| format!("{b:02x}")).collect()
}

/// How a run's step went.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum StepState {
    Waiting,
    Running,
    Done,
    Failed,
    /// not run: an earlier step failed
    Skipped,
    /// its own press: not part of the run
    Pressed,
}

/// A plan's run on one tablet, seen only by the administrator who started it.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Run {
    #[serde(skip)]
    pub by: String,
    pub plan_id: String,
    pub steps: Vec<(String, StepState, String)>,
    pub ended: bool,
}

/// The runs, one per tablet.
#[derive(Default)]
pub struct Runs(Mutex<HashMap<String, Run>>);

impl Runs {
    fn all(&self) -> crate::sync::MutexGuard<'_, HashMap<String, Run>> {
        self.0.lock()
    }

    /// Starts a run of `plan` for `by`; refused while another runs on the tablet.
    pub fn start(&self, device: &str, by: &str, plan: &Plan) -> Result<(), String> {
        let mut all = self.all();
        if all.get(device).is_some_and(|r| !r.ended) {
            return Err("an update of this tablet runs already".into());
        }
        let steps = plan.steps.iter().map(|s| (s.title.clone(), if s.own_press { StepState::Pressed } else { StepState::Waiting }, String::new())).collect();
        all.insert(device.to_string(), Run { by: by.to_string(), plan_id: plan.id.clone(), steps, ended: false });
        Ok(())
    }

    /// Sets a step's state and words.
    pub fn set(&self, device: &str, n: usize, state: StepState, said: String) {
        if let Some(s) = self.all().get_mut(device).and_then(|r| r.steps.get_mut(n)) {
            (s.1, s.2) = (state, said);
        }
    }

    /// Ends the run: every step still waiting is skipped.
    pub fn end(&self, device: &str) {
        if let Some(r) = self.all().get_mut(device) {
            for s in r.steps.iter_mut().filter(|s| s.1 == StepState::Waiting) {
                s.1 = StepState::Skipped;
            }
            r.ended = true;
        }
    }

    /// The tablet's run, to the administrator who started it only.
    pub fn of(&self, device: &str, by: &str) -> Option<Value> {
        self.all().get(device).filter(|r| r.by == by).map(|r| json!(r))
    }
}

/// What runs each kind of step.
pub trait Steps {
    /// why the one who started the run may no longer change this tablet, asked again before each step
    fn may(&self) -> Option<String>;
    /// a backup of the tablet, waited for; the words of how it ended
    fn backup(&self) -> impl std::future::Future<Output = Result<String, String>> + Send;
    /// the plan's packages upgraded, in one Vellum action, only while what can be upgraded is still exactly `packages`
    fn mods(&self, packages: &[Value]) -> impl std::future::Future<Output = Result<String, String>> + Send;
    /// an extra's action; `later` when another extra follows, so the interface starts once, at the last
    fn extra(&self, action: &'static str, later: bool) -> impl std::future::Future<Output = Result<String, String>> + Send;
}

/// Runs a plan's steps in order and stops at the first that fails; a software step is left to its own press.
pub async fn run(runs: &Runs, device: &str, plan: &Plan, steps: &impl Steps) {
    let last_extra = plan.steps.iter().rposition(|s| s.kind == "extra");
    for (n, s) in plan.steps.iter().enumerate() {
        if s.own_press {
            continue;
        }
        // the run takes minutes: who started it is asked again before each step, as the queue does
        if let Some(why) = steps.may() {
            tracing::info!(target: "audit", "tablet update plan of device {device}: {} not run: {why}", s.title);
            runs.set(device, n, StepState::Failed, format!("Not run: {why}."));
            break;
        }
        runs.set(device, n, StepState::Running, String::new());
        let done = match s.kind {
            "backup" => steps.backup().await,
            "mods" => steps.mods(&s.packages).await,
            "extra" => steps.extra(s.action, Some(n) != last_extra).await,
            _ => Err("an unknown step".into()),
        };
        match done {
            Ok(said) => runs.set(device, n, StepState::Done, said),
            Err(e) => {
                tracing::info!(target: "audit", "tablet update plan of device {device}: {} failed: {e}", s.title);
                runs.set(device, n, StepState::Failed, e);
                break;
            }
        }
    }
    runs.end(device);
}
