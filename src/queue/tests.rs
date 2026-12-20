use super::*;
use chrono::TimeZone;
use serde_json::json;
use std::sync::Mutex as StdMutex;

/// A server of its own: a ready state to set, a gate to set, and what each run answers.
#[derive(Default)]
struct Fake {
    ready: StdMutex<Ready>,
    refuse: StdMutex<Option<String>>,
    answers: StdMutex<Vec<Outcome>>,
    ran: StdMutex<Vec<(String, String, Value)>>,
    /// a Cancel or another request made while a run is under way
    during: StdMutex<Option<Box<dyn FnOnce() + Send>>>,
}

impl Backend for Fake {
    fn known(&self, action: &str, _args: &Value) -> Option<Known> {
        match action {
            "restart" => Some(Known { label: "Restart the interface".into(), restarts: true, confirm: false }),
            "fetch-fonts" => Some(Known { label: "Copy the fonts".into(), restarts: false, confirm: false }),
            "updates-off" => Some(Known { label: "Turn automatic updates off".into(), restarts: false, confirm: true }),
            _ => None,
        }
    }
    fn gate(&self, _by: &str, _device: &str) -> Option<String> {
        self.refuse.lock().unwrap().clone()
    }
    fn ready<'a>(&'a self, _device: &'a str) -> BoxFuture<'a, Ready> {
        let r = self.ready.lock().unwrap().clone();
        Box::pin(async move { r })
    }
    fn run<'a>(&'a self, e: &'a Entry) -> BoxFuture<'a, Outcome> {
        self.ran.lock().unwrap().push((e.device.clone(), e.action.clone(), e.args.clone()));
        if let Some(f) = self.during.lock().unwrap().take() {
            f();
        }
        let mut a = self.answers.lock().unwrap();
        let o = if a.is_empty() { Outcome::Done("done".into()) } else { a.remove(0) };
        Box::pin(async move { o })
    }
}

const D: &str = "RM00000000000001";

fn now() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 18, 12, 0, 0).unwrap()
}

fn back() -> Ready {
    Ready { reachable: true, ..Ready::default() }
}

fn setup() -> (Arc<Queue>, Arc<Fake>) {
    let q = Queue::new();
    let f = Arc::new(Fake::default());
    *q.backend.lock().unwrap() = Some(f.clone());
    (q, f)
}

fn states(q: &Queue) -> Vec<(String, State)> {
    q.list(D, now()).into_iter().map(|e| (e.action, e.state)).collect()
}

#[tokio::test]
async fn an_action_waits_until_the_tablet_is_back_and_then_runs_once() {
    let (q, f) = setup();
    let e = q.add("owner", D, "fetch-fonts", json!({}), "back", "https://example.com", now()).unwrap();
    assert_eq!((e.state, e.label.as_str(), e.run_at.clone()), (State::Waiting, "Copy the fonts", None));
    q.tick(now()).await;
    assert!(f.ran.lock().unwrap().is_empty(), "away: nothing runs");
    assert_eq!(q.list(D, now())[0].note, "waits for the tablet to be back");
    *f.ready.lock().unwrap() = back();
    q.tick(now()).await;
    q.tick(now()).await;
    assert_eq!(f.ran.lock().unwrap().len(), 1);
    assert_eq!(states(&q), [("fetch-fonts".to_string(), State::Done)]);
    assert_eq!(q.list(D, now() + KEPT_AFTER + chrono::Duration::minutes(1)).len(), 0, "an ended entry stays listed a day");
}

#[tokio::test]
async fn it_waits_for_the_time_the_battery_and_the_start_guard() {
    let (q, f) = setup();
    *f.ready.lock().unwrap() = Ready { reachable: true, battery: Some((30, false)), restarts_ok_at: Some(now() + chrono::Duration::minutes(5)), busy: None };
    let at = now() + chrono::Duration::hours(1);
    let e = q.add("owner", D, "fetch-fonts", json!({}), &format!("at:{}", at.to_rfc3339()), "", now()).unwrap();
    assert_eq!(e.run_at.as_deref(), Some("2026-12-18T13:00:00Z"));
    q.add("owner", D, "restart", json!({}), "back", "", now()).unwrap();
    q.add("owner", D, "fetch-fonts", json!({"x": 1}), "charged", "", now()).unwrap();
    q.tick(now()).await;
    assert!(f.ran.lock().unwrap().is_empty());
    let notes: Vec<String> = q.list(D, now()).into_iter().map(|e| e.note).collect();
    assert!(notes[0].starts_with("runs at") && notes[1].starts_with("waits until the tablet's interface may start again") && notes[2].starts_with("waits for the battery"), "{notes:?}");
    // the start guard clears and the battery charges: one runs per tick, in order
    *f.ready.lock().unwrap() = Ready { reachable: true, battery: Some((30, true)), ..Ready::default() };
    q.tick(now()).await;
    q.tick(now()).await;
    let ran: Vec<String> = f.ran.lock().unwrap().iter().map(|r| r.1.clone()).collect();
    assert_eq!(ran, ["restart", "fetch-fonts"]);
    q.tick(at).await;
    assert_eq!(f.ran.lock().unwrap().len(), 3, "the timed one runs at its time");
    assert!(When::parse("at:2027-12-18T12:00:00Z", now()).is_err() && When::parse("soon", now()).is_err());
}

#[tokio::test]
async fn it_is_checked_again_when_it_comes_due() {
    let (q, f) = setup();
    q.add("owner", D, "restart", json!({}), "back", "", now()).unwrap();
    *f.refuse.lock().unwrap() = Some("the account that asked is no longer an administrator".into());
    *f.ready.lock().unwrap() = back();
    q.tick(now()).await;
    assert!(f.ran.lock().unwrap().is_empty());
    let e = &q.list(D, now())[0];
    assert_eq!((e.state, e.note.as_str()), (State::Failed, "Not run: the account that asked is no longer an administrator."));
    // and refused outright when it is asked
    assert!(q.add("owner", D, "restart", json!({}), "back", "", now()).is_err());
}

#[tokio::test]
async fn only_known_actions_and_confirmed_ones_are_queued() {
    let (q, _) = setup();
    assert!(q.add("owner", D, "pair", json!({}), "back", "", now()).is_err());
    assert!(q.add("owner", D, "updates-off", json!({}), "back", "", now()).is_err(), "not confirmed by name");
    assert!(q.add("owner", D, "updates-off", json!({"confirmed": "updates-off"}), "back", "", now()).is_ok());
    for i in 1..MOST_WAITING {
        q.add("owner", D, "fetch-fonts", json!({"n": i}), "back", "", now()).unwrap();
    }
    assert!(q.add("owner", D, "fetch-fonts", json!({"n": 99}), "back", "", now()).is_err(), "at most {MOST_WAITING} wait");
}

#[tokio::test]
async fn the_newest_request_wins_and_a_cancel_wins() {
    let (q, f) = setup();
    let old = q.add("owner", D, "restart", json!({}), "back", "", now()).unwrap();
    let new = q.add("owner", D, "restart", json!({}), "at:2026-12-18T12:30:00Z", "", now()).unwrap();
    let list = q.list(D, now());
    assert_eq!((list.len(), list[0].id), (1, new.id), "the newer replaces the waiting one");
    assert_eq!(q.cancel("owner", D, old.id), None);
    assert_eq!(q.cancel("owner", D, new.id), Some(false));
    *f.ready.lock().unwrap() = back();
    q.tick(now() + chrono::Duration::hours(1)).await;
    assert!(f.ran.lock().unwrap().is_empty() && q.list(D, now()).is_empty(), "a cancelled entry never runs");
}

#[tokio::test]
async fn a_cancel_during_a_run_stops_it_waiting_again() {
    let (q, f) = setup();
    *f.ready.lock().unwrap() = back();
    let e = q.add("owner", D, "restart", json!({}), "back", "", now()).unwrap();
    f.answers.lock().unwrap().push(Outcome::NotNow("the tablet went away".into()));
    let (q2, id) = (q.clone(), e.id);
    *f.during.lock().unwrap() = Some(Box::new(move || assert_eq!(q2.cancel("owner", D, id), Some(true))));
    q.tick(now()).await;
    assert!(q.list(D, now()).is_empty(), "cancelled while it ran: it does not wait again");
    // without the cancel it waits again, and gives up after MOST_TRIES
    q.add("owner", D, "restart", json!({}), "back", "", now()).unwrap();
    for _ in 0..MOST_TRIES {
        f.answers.lock().unwrap().push(Outcome::NotNow("the tablet went away".into()));
        q.tick(now()).await;
    }
    let e = &q.list(D, now())[0];
    assert_eq!(e.state, State::Failed);
    assert!(e.note.contains("not ready 20 times"), "{}", e.note);
}

#[tokio::test]
async fn a_newer_request_made_during_a_run_replaces_its_retry() {
    let (q, f) = setup();
    *f.ready.lock().unwrap() = back();
    q.add("owner", D, "restart", json!({}), "back", "", now()).unwrap();
    f.answers.lock().unwrap().push(Outcome::NotNow("busy".into()));
    let q2 = q.clone();
    *f.during.lock().unwrap() = Some(Box::new(move || {
        q2.add("owner", D, "restart", json!({}), "at:2026-12-18T15:00:00Z", "", now()).unwrap();
    }));
    q.tick(now()).await;
    let list = q.list(D, now());
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].when, "at:2026-12-18T15:00:00Z", "the newer request stays, the retry goes");
}

#[tokio::test]
async fn a_failure_is_kept_with_its_words_and_an_entry_waits_at_most_a_week() {
    let (q, f) = setup();
    *f.ready.lock().unwrap() = back();
    q.add("owner", D, "restart", json!({}), "back", "", now()).unwrap();
    f.answers.lock().unwrap().push(Outcome::Failed("the interface did not start".into()));
    q.tick(now()).await;
    assert_eq!(q.list(D, now())[0].note, "the interface did not start");
    *f.ready.lock().unwrap() = Ready::default();
    q.add("owner", D, "fetch-fonts", json!({}), "back", "", now()).unwrap();
    q.tick(now() + LONGEST_WAIT + chrono::Duration::minutes(1)).await;
    let e = q.list(D, now()).into_iter().find(|e| e.action == "fetch-fonts").unwrap();
    assert_eq!((e.state, e.note.as_str()), (State::Failed, "Not run: it waited 7 days."));
}

#[tokio::test]
async fn entries_outlive_a_restart_and_one_that_ran_is_never_run_twice() {
    let dir = tempfile::tempdir().unwrap();
    let q = Queue::kept_in(dir.path(), now()).unwrap();
    let f = Arc::new(Fake::default());
    *q.backend.lock().unwrap() = Some(f.clone());
    let waiting = q.add("owner", D, "fetch-fonts", json!({}), "back", "https://example.com", now()).unwrap();
    let running = q.add("owner", D, "restart", json!({}), "back", "", now()).unwrap();
    // as if the server stopped in the middle of the restart's run
    q.entries().get_mut(D).unwrap().iter_mut().find(|e| e.id == running.id).unwrap().state = State::Running;
    q.save(&q.entries());
    let again = Queue::kept_in(dir.path(), now()).unwrap();
    let list = again.list(D, now());
    let of = |id: u64| list.iter().find(|e| e.id == id).unwrap().clone();
    assert_eq!((of(waiting.id).state, of(waiting.id).by.as_str(), of(waiting.id).upstream.as_str()), (State::Waiting, "owner", "https://example.com"));
    assert_eq!(of(running.id).state, State::Failed);
    assert!(of(running.id).note.contains("the server restarted while it ran"));
    *again.backend.lock().unwrap() = Some(f.clone());
    let next = again.add("owner", D, "fetch-fonts", json!({"n": 2}), "back", "", now()).unwrap();
    assert!(next.id > running.id, "ids go on from the kept ones");
}

#[test]
fn a_torn_queue_file_is_kept_aside_and_never_written_over() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("queue.json");
    std::fs::write(&file, b"[{\"id\": 1, \"act").unwrap();
    let q = Queue::kept_in(dir.path(), now()).unwrap();
    assert!(q.list(D, now()).is_empty());
    let aside: Vec<_> = std::fs::read_dir(dir.path()).unwrap().flatten().map(|e| e.file_name().into_string().unwrap()).filter(|n| n.starts_with("queue.json.broken-")).collect();
    assert_eq!(aside.len(), 1);
    assert_eq!(std::fs::read(dir.path().join(&aside[0])).unwrap(), b"[{\"id\": 1, \"act");
    // the next change writes a new queue.json, and the copy aside stays
    q.save(&q.entries());
    assert!(dir.path().join(&aside[0]).exists());
}

#[cfg(unix)]
#[test]
fn a_queue_file_that_cannot_be_read_stops_the_start() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("queue.json")).unwrap();
    assert!(Queue::kept_in(dir.path(), now()).is_err());
}

#[tokio::test]
async fn a_waiting_entry_ends_once_its_tablet_or_account_no_longer_may() {
    let (q, f) = setup();
    q.add("owner", D, "fetch-fonts", json!({}), "back", "", now()).unwrap();
    *f.refuse.lock().unwrap() = Some("the tablet is no longer paired and linked to that account".into());
    q.tick(now()).await;
    let e = &q.list(D, now())[0];
    assert_eq!(e.state, State::Failed, "ended though the tablet is away");
    assert!(f.ran.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_kept_entry_runs_only_as_a_new_request_could() {
    let (q, f) = setup();
    q.add("owner", D, "fetch-fonts", json!({}), "back", "", now()).unwrap();
    q.add("owner", D, "updates-off", json!({"confirmed": "updates-off"}), "back", "", now()).unwrap();
    // queue.json from an older build, or changed by hand: an action off the list, a confirmation taken away
    {
        let mut all = q.entries();
        let list = all.get_mut(D).unwrap();
        list[0].action = "pair".into();
        list[1].args = json!({});
    }
    *f.ready.lock().unwrap() = back();
    q.tick(now()).await;
    q.tick(now()).await;
    assert_eq!(states(&q), vec![("pair".into(), State::Failed), ("updates-off".into(), State::Failed)]);
    assert!(f.ran.lock().unwrap().is_empty(), "nothing ran: {:?}", f.ran.lock().unwrap());
}

mod update_plan {
    use super::super::plan::{plan_for, run, Extra, Runs, Steps};
    use serde_json::json;
    use std::sync::Mutex;

    fn extra(action: &'static str, to: &str) -> Extra {
        Extra { action, title: action, from: "1".into(), to: to.into() }
    }

    #[test]
    fn a_plan_backs_up_first_updates_the_mods_then_the_extras_and_lists_the_software_apart() {
        let p = plan_for(
            vec![json!({"verb": "upgrade", "name": "appload", "from": "0.5", "to": "0.6"})],
            vec![extra("install-tripletap", "2"), extra("install-patches", "2")],
            Some(("3.29.1.0".into(), "3.30.0.1".into(), 512_000_000)),
            vec![json!({"name": "appload", "state": "none"})],
            vec![],
        );
        let kinds: Vec<(&str, &str, bool)> = p.steps.iter().map(|s| (s.kind, s.action, s.own_press)).collect();
        assert_eq!(kinds, [("backup", "", false), ("mods", "", false), ("extra", "install-patches", false), ("extra", "install-tripletap", false), ("software", "", true)]);
        assert_eq!(p.breaks.len(), 1, "the software step names what it breaks");
        // the id stands for exactly these steps and versions
        let other = plan_for(vec![json!({"verb": "upgrade", "name": "appload", "from": "0.5", "to": "0.7"})], vec![extra("install-tripletap", "2"), extra("install-patches", "2")], Some(("3.29.1.0".into(), "3.30.0.1".into(), 512_000_000)), vec![], vec![]);
        assert_ne!(p.id, other.id);
        let nothing = plan_for(vec![], vec![], None, vec![], vec![]);
        assert!(nothing.steps.is_empty(), "nothing to update: not even a backup");
        let only_software = plan_for(vec![], vec![], Some(("3.29.1.0".into(), "3.30.0.1".into(), 1)), vec![], vec![]);
        assert_eq!(only_software.steps.len(), 1, "a software version alone needs no backup in the plan: its own press asks");
    }

    #[derive(Default)]
    struct Fake {
        ran: Mutex<Vec<String>>,
        fails: Option<&'static str>,
        /// the gate refuses once this many steps ran
        refuse_after: Option<usize>,
    }

    impl Fake {
        fn note(&self, what: String) -> Result<String, String> {
            let fails = self.fails.is_some_and(|f| what.starts_with(f));
            self.ran.lock().unwrap().push(what);
            if fails {
                Err("it failed".into())
            } else {
                Ok("done".into())
            }
        }
    }

    impl Steps for Fake {
        async fn backup(&self) -> Result<String, String> {
            self.note("backup".into())
        }
        fn may(&self) -> Option<String> {
            self.refuse_after.filter(|n| self.ran.lock().unwrap().len() >= *n).map(|_| "the account is no longer an administrator".into())
        }
        async fn mods(&self, packages: &[serde_json::Value]) -> Result<String, String> {
            self.note(format!("mods {}", packages.iter().map(|p| format!("{}={}", p["name"].as_str().unwrap_or(""), p["to"].as_str().unwrap_or(""))).collect::<Vec<_>>().join(",")))
        }
        async fn extra(&self, action: &'static str, later: bool) -> Result<String, String> {
            self.note(format!("{action} later={later}"))
        }
    }

    fn full() -> super::super::plan::Plan {
        plan_for(
            vec![json!({"verb": "upgrade", "name": "appload", "from": "0.5", "to": "0.6"})],
            vec![extra("install-patches", "2"), extra("install-tripletap", "2")],
            Some(("3.29.1.0".into(), "3.30.0.1".into(), 1)),
            vec![],
            vec![],
        )
    }

    #[tokio::test]
    async fn a_run_goes_step_by_step_and_never_installs_the_software() {
        let (runs, p, f) = (Runs::default(), full(), Fake::default());
        runs.start("dev1", "owner", &p).unwrap();
        run(&runs, "dev1", &p, &f).await;
        assert_eq!(*f.ran.lock().unwrap(), ["backup", "mods appload=0.6", "install-patches later=true", "install-tripletap later=false"]);
        let r = runs.of("dev1", "owner").unwrap();
        assert_eq!(r["ended"], true);
        assert_eq!(r["steps"][4][1], "pressed", "the software is its own press");
        assert!(runs.of("dev1", "someone else").is_none(), "the run is seen by who started it only");
    }

    #[tokio::test]
    async fn a_failed_backup_stops_the_run() {
        let (runs, p) = (Runs::default(), full());
        let f = Fake { fails: Some("backup"), ..Default::default() };
        runs.start("dev1", "owner", &p).unwrap();
        assert!(runs.start("dev1", "owner", &p).is_err(), "one run at a time on a tablet");
        run(&runs, "dev1", &p, &f).await;
        assert_eq!(*f.ran.lock().unwrap(), ["backup"]);
        let r = runs.of("dev1", "owner").unwrap();
        assert_eq!((r["steps"][0][1].as_str(), r["steps"][1][1].as_str(), r["steps"][3][1].as_str()), (Some("failed"), Some("skipped"), Some("skipped")));
    }

    #[tokio::test]
    async fn the_run_asks_who_may_before_each_step_and_ends_when_refused() {
        let (runs, p) = (Runs::default(), full());
        let f = Fake { refuse_after: Some(1), ..Fake::default() };
        runs.start("dev1", "owner", &p).unwrap();
        run(&runs, "dev1", &p, &f).await;
        assert_eq!(*f.ran.lock().unwrap(), ["backup"], "nothing after the backup ran");
        let r = runs.of("dev1", "owner").unwrap();
        assert_eq!((r["steps"][1][1].as_str(), r["steps"][2][1].as_str()), (Some("failed"), Some("skipped")));
        assert!(r["steps"][1][2].as_str().unwrap().contains("no longer an administrator"));
    }
}
