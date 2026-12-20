//! Safe to do now: whether this is a good time for changes on a tablet. It is read from what the server knows (an
//! action or job that holds the tablet, the device's last contact, its notification socket) and from one quiet read
//! of the tablet over the link, which writes nothing and takes no lock: its software line and, from dispatcher
//! [`FACTS_DISPATCHER`], its `facts` line (the battery, the clock, the room under /home/root and the interface's starts
//! in this boot's last 10 minutes). A read is kept a short while, so a page that asks often does not reach the tablet
//! each time.

use super::{status, LinkError, Links};
use crate::api::{Admin, S};
use axum::extract::{Path, State};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::LazyLock;
use crate::sync::Mutex;
use std::time::{Duration, Instant};

pub fn routes() -> Router<S> {
    Router::new().route("/ui/api/tablets/{device}/readiness", get(readiness))
}

/// The interface's unit allows 4 starts in 10 minutes; a change that restarts it waits while 2 or more are in them.
pub const WINDOW_MIN: u64 = 10;
const ROOM: u32 = 2;
/// How long one read of the tablet is used again.
const KEPT: Duration = Duration::from_secs(20);
/// The dispatcher that says its `facts`.
pub const FACTS_DISPATCHER: u32 = 75;

/// What the tablet's `facts` line says.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Facts {
    /// The tablet's own battery in percent, and whether it charges; none when it does not say.
    pub battery: Option<(u8, bool)>,
    /// The tablet's clock, in seconds since 1970.
    pub clock: Option<i64>,
    /// The room under /home/root, in KB.
    pub home_free_kb: Option<u64>,
    /// The interface's starts in this boot's last 10 minutes, and the seconds until fewer than 2 are.
    pub starts: Option<(u32, u64)>,
}

/// What one quiet read of the tablet found.
#[derive(Debug, Clone, PartialEq)]
pub struct Read {
    /// "ok", or why it was not reached: "unreachable", "busy", "relink" or "error"
    pub reach: &'static str,
    /// The interface's starts in this boot's last 10 minutes and the seconds until fewer than 2 are, when the tablet
    /// says.
    pub starts: Option<(u32, u64)>,
    /// The tablet's own battery in percent, and whether it charges, when the tablet says.
    pub battery: Option<(u8, bool)>,
    /// The tablet's `facts` as read, for the health check: none from a dispatcher before [`FACTS_DISPATCHER`].
    pub facts: Option<Facts>,
    /// When the read was made.
    pub at: chrono::DateTime<chrono::Utc>,
}

impl Read {
    /// When a change that restarts the interface is let through again, by the starts read; none when it is now, or
    /// the starts are not known.
    pub fn next_ok_at(&self) -> Option<chrono::DateTime<chrono::Utc>> {
        let (count, clear) = self.starts?;
        (count >= ROOM && clear > 0).then(|| self.at + chrono::Duration::seconds(clear as i64))
    }
}

static READS: LazyLock<Mutex<HashMap<String, (Instant, Read)>>> = LazyLock::new(Default::default);

/// The dispatcher's `homecloud-link facts battery=PCT/CHARGING clock=S home-free=KB starts=N clear-in=S` line, when it
/// has one; a word it does not say, or says as `none`, is none.
pub fn facts_line(said: &str) -> Option<Facts> {
    let line = said.lines().rev().find_map(|l| l.strip_prefix("homecloud-link facts "))?;
    let kv: HashMap<&str, &str> = line.split_whitespace().filter_map(|w| w.split_once('=')).collect();
    let battery = kv.get("battery").and_then(|b| b.split_once('/')).and_then(|(p, c)| Some((p.parse::<u8>().ok().filter(|p| *p <= 100)?, c == "1")));
    let starts = kv.get("starts").and_then(|n| n.parse().ok()).zip(kv.get("clear-in").and_then(|c| c.parse().ok()));
    Some(Facts { battery, clock: kv.get("clock").and_then(|c| c.parse().ok()), home_free_kb: kv.get("home-free").and_then(|f| f.parse().ok()), starts })
}

impl Links {
    /// What runs on the tablet now, in a few words: a job (a backup, a put back, a software install) or what holds it,
    /// as the hold says; a read of the tablet is not counted, it ends within seconds.
    pub fn running(&self, device: &str) -> Option<String> {
        let job = self.jobs.lock().get(device).filter(|j| j.ended.is_empty()).map(|j| match j.kind {
            "backup" => "a backup",
            "restore" => "a restore",
            "os-install" => "a software install",
            _ => "a job",
        });
        job.map(str::to_string).or_else(|| self.holder(device).filter(|h| !h.starts_with(super::READ)))
    }

    /// One quiet read: the link's status and, from dispatcher [`FACTS_DISPATCHER`], its facts. It runs beside whatever
    /// holds the tablet, takes no lock there and writes nothing, and lets go within [`super::READ_LIMIT`].
    pub async fn ready_read(&self, device: &str) -> Read {
        let at = chrono::Utc::now();
        let reach = |e: &LinkError| match e {
            LinkError::Unreachable | LinkError::Dropped => "unreachable",
            LinkError::Busy | LinkError::HeldBy(_) => "busy",
            LinkError::NotLinked | LinkError::KeyRefused | LinkError::NotForced | LinkError::Outdated | LinkError::HostKeyChanged => "relink",
            _ => "error",
        };
        let read = super::read_within(device, "facts", super::READ_LIMIT, async {
            let info = self.info(device).filter(|i| i.linked).ok_or(LinkError::NotLinked)?;
            let key = self.key(device)?;
            let mut conn = Self::reach(&info).await?;
            conn.key(&key).await?;
            let (_, dispatcher, _) = status(&mut conn).await?;
            let facts = if dispatcher >= FACTS_DISPATCHER { conn.run_for("facts", b"", super::READ_LIMIT).await.ok().and_then(|o| facts_line(&o.stdout)) } else { None };
            conn.close().await;
            Ok::<_, LinkError>(facts)
        });
        match read.await {
            Ok(facts) => Read { reach: "ok", starts: facts.as_ref().and_then(|f| f.starts), battery: facts.as_ref().and_then(|f| f.battery), facts, at },
            Err(e) => Read { reach: reach(&e), starts: None, battery: None, facts: None, at },
        }
    }

    /// The read kept from the last 20 seconds, or a new one.
    pub async fn ready_kept(&self, device: &str) -> Read {
        if let Some((when, r)) = READS.lock().get(device) {
            if when.elapsed() < KEPT {
                return r.clone();
            }
        }
        let r = self.ready_read(device).await;
        READS.lock().insert(device.to_string(), (Instant::now(), r.clone()));
        r
    }
}

/// The answer, from the read and what the server knows: `running` is what holds the tablet, `awake` whether its
/// notification socket is open, `last_seen` its last contact with the cloud.
pub fn answer(read: &Read, running: Option<&str>, awake: bool, last_seen: Option<&str>) -> Value {
    let reachable = read.reach == "ok";
    let restarts = match read.starts {
        Some((count, _)) => {
            let next = read.next_ok_at().map(|t| t.to_rfc3339_opts(chrono::SecondsFormat::Secs, true));
            json!({"count": count, "windowMin": WINDOW_MIN, "nextOkAt": next})
        }
        None => json!({"count": null, "windowMin": WINDOW_MIN, "nextOkAt": null}),
    };
    let (good, reason) = if let Some(what) = running {
        (false, format!("Not now: {what} runs on the tablet. Changes wait until it ends."))
    } else if !reachable && read.reach == "relink" {
        (false, "Not now: the link to the tablet needs Link again.".to_string())
    } else if !reachable && !awake {
        (false, "Not now: the tablet is asleep or off the network. Wake it, then try again.".to_string())
    } else if !reachable {
        (false, "Not now: the tablet does not answer. Check it is on the same network, then try again.".to_string())
    } else if let Some((count, clear)) = read.starts.filter(|(c, s)| *c >= ROOM && *s > 0) {
        let minutes = clear.div_ceil(60);
        (false, format!("Not now for anything that restarts the interface: it was started {count} times in the last 10 minutes. It is free again in {minutes} minute{}.", if minutes == 1 { "" } else { "s" }))
    } else {
        (true, "Now is a good time: the tablet answers and nothing else runs on it.".to_string())
    };
    json!({
        "reachable": reachable,
        "lastSeen": last_seen.filter(|s| !s.is_empty()),
        // the tablet's own battery, from its facts; null from an older dispatcher
        "battery": read.battery.map(|(percent, charging)| json!({"percent": percent, "charging": charging})),
        "restarts": restarts,
        "busy": running.map(|what| json!({"what": what})),
        "goodTime": good,
        "reason": reason,
    })
}

/// GET: whether now is a good time for changes on one of the caller's tablets. Reads the tablet at most every 20
/// seconds and writes nothing.
async fn readiness(State(app): State<S>, admin: Admin, Path(device): Path<String>) -> Response {
    if let Err(r) = super::api::own_device(&app, &admin, &device) {
        return r;
    }
    let devices = app.db.devices(&admin.0.uid).unwrap_or_default();
    let last_seen = devices.iter().find(|d| d["id"].as_str() == Some(device.as_str())).and_then(|d| d["lastSeen"].as_str().map(str::to_string));
    let awake = app.hub.connected(&admin.0.uid).contains(&device);
    // what runs now is said by the server; the read runs beside it, and says the battery and the starts all the same
    let running = app.links.running(&device);
    let read = app.links.ready_kept(&device).await;
    let mut said = answer(&read, running.as_deref(), awake, last_seen.as_deref());
    // the action that holds it, by its word and since when, so its row says so on any page that opens meanwhile
    if let (Some(busy), Some((action, since))) = (said["busy"].as_object_mut(), app.links.running_action(&device)) {
        busy.insert("action".into(), json!(action));
        busy.insert("since".into(), json!(since.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)));
        if let Some((sent, total)) = app.links.sent(&device) {
            busy.insert("sent".into(), json!(sent));
            busy.insert("total".into(), json!(total));
        }
    }
    Json(said).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(reach: &'static str, starts: Option<(u32, u64)>) -> Read {
        Read { reach, starts, battery: None, facts: None, at: chrono::DateTime::parse_from_rfc3339("2026-12-18T12:00:00Z").unwrap().with_timezone(&chrono::Utc) }
    }

    #[test]
    fn the_facts_line_says_each_word_or_none() {
        let f = facts_line("x\nhomecloud-link facts battery=76/1 clock=1800000000 home-free=2048 starts=3 clear-in=125\n").unwrap();
        assert_eq!(f, Facts { battery: Some((76, true)), clock: Some(1_800_000_000), home_free_kb: Some(2048), starts: Some((3, 125)) });
        let f = facts_line("homecloud-link facts battery=none clock=1 home-free= starts=0 clear-in=0").unwrap();
        assert_eq!((f.battery, f.home_free_kb, f.starts), (None, None, Some((0, 0))));
        assert_eq!(facts_line("homecloud-link facts battery=180/0").unwrap().battery, None, "not a percent");
        assert_eq!(facts_line("homecloud-link status ok"), None);
        let r = Read { battery: Some((40, false)), ..read("ok", Some((2, 60))) };
        assert_eq!(r.next_ok_at().unwrap().to_rfc3339(), "2026-12-18T12:01:00+00:00");
        assert_eq!(read("ok", Some((1, 0))).next_ok_at(), None);
        assert_eq!(answer(&r, None, true, None)["battery"], json!({"percent": 40, "charging": false}));
    }

    #[test]
    fn a_good_time_only_when_the_tablet_answers_nothing_runs_and_the_starts_leave_room() {
        let good = answer(&read("ok", Some((1, 0))), None, true, Some("2026-12-18T11:59:00Z"));
        assert_eq!((good["goodTime"].as_bool(), good["reachable"].as_bool(), good["busy"].is_null(), good["battery"].is_null()), (Some(true), Some(true), true, true));
        assert_eq!(good["restarts"], json!({"count": 1, "windowMin": 10, "nextOkAt": null}));
        assert_eq!(good["lastSeen"], "2026-12-18T11:59:00Z");

        let starts = answer(&read("ok", Some((2, 130))), None, true, None);
        assert_eq!((starts["goodTime"].as_bool(), starts["restarts"]["nextOkAt"].as_str()), (Some(false), Some("2026-12-18T12:02:10Z")));
        assert!(starts["reason"].as_str().unwrap().contains("started 2 times") && starts["reason"].as_str().unwrap().contains("3 minutes"), "{}", starts["reason"]);

        let busy = answer(&read("busy", None), Some("a backup"), true, None);
        assert_eq!((busy["goodTime"].as_bool(), busy["busy"]["what"].as_str()), (Some(false), Some("a backup")));

        let asleep = answer(&read("unreachable", None), None, false, None);
        assert!(asleep["reason"].as_str().unwrap().contains("asleep") && asleep["goodTime"] == false && asleep["lastSeen"].is_null());
        let away = answer(&read("unreachable", None), None, true, None);
        assert!(away["reason"].as_str().unwrap().contains("does not answer"));
        let relink = answer(&read("relink", None), None, true, None);
        assert!(relink["reason"].as_str().unwrap().contains("Link again"));

        // a tablet that does not say its starts: unknown, not held against it
        let unknown = answer(&read("ok", None), None, true, None);
        assert_eq!((unknown["goodTime"].as_bool(), unknown["restarts"]["count"].is_null()), (Some(true), true));
    }
}
