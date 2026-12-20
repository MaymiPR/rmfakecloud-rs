//! The server's own update check: whether a newer release is published. Every image compares against releases only,
//! an `edge` image (built from main) included: main's commits are never offered as updates. It reads one public page
//! of the repository anonymously, where the latest release redirects to (not GitHub's API, which limits anonymous
//! callers). It sends no account, device or installation data, only a generic user agent, and never downloads or runs
//! anything: the owner updates the host. It runs about once a day while the switch under Users and server is on, and
//! when the owner asks; an answer is kept, and a failed check is silent apart from its time.

use axum::extract::State;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::api::{Admin, S};

const RELEASES: &str = "https://github.com/MaymiPR/rmfakecloud-rs/releases/latest";
/// The same for every installation: no version, no address.
const AGENT: &str = "rmfakecloud-rs";
const DAY: u64 = 24 * 60 * 60;
/// A check asked for within this long of the last one answers from what was kept.
const AGAIN: u64 = 10 * 60;
/// The first automatic check waits this long after the start.
const FIRST: Duration = Duration::from_secs(5 * 60);
/// What the owner runs on the host, in the folder of its compose file.
pub const COMMANDS: [&str; 2] = ["docker compose pull", "docker compose up -d"];

/// What is kept between starts, in the data folder.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Saved {
    /// The automatic check is on.
    auto: bool,
    /// When a check last answered, and when one was last tried (seconds since 1970).
    #[serde(default)]
    checked_at: u64,
    #[serde(default)]
    tried_at: u64,
    /// The latest release's tag at the last answer. A file written before carries main's head as well, which is
    /// no longer read.
    #[serde(default)]
    release: String,
}

impl Default for Saved {
    fn default() -> Saved {
        Saved { auto: true, checked_at: 0, tried_at: 0, release: String::new() }
    }
}

static DIR: OnceLock<PathBuf> = OnceLock::new();
static SAVED: Mutex<Option<Saved>> = Mutex::new(None);

fn file() -> Option<PathBuf> {
    DIR.get().map(|d| d.join("update-check.json"))
}

fn load() -> Saved {
    let mut held = SAVED.lock().unwrap();
    if held.is_none() {
        *held = Some(file().and_then(|f| std::fs::read(f).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default());
    }
    held.clone().unwrap_or_default()
}

fn store(s: &Saved) {
    *SAVED.lock().unwrap() = Some(s.clone());
    if let Some(f) = file() {
        if let Err(e) = serde_json::to_vec_pretty(s).map_err(std::io::Error::other).and_then(|b| std::fs::write(&f, b)) {
            tracing::warn!("update check: {} was not written: {e}", f.display());
        }
    }
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// The release tag the latest release redirects to; empty when the repository has none yet. A tag is a version with a
/// leading v (`v1.2.0`); the releases up to 1.1.0 have none.
fn tag_of(location: &str) -> Option<String> {
    let tag = location.split("/releases/tag/").nth(1)?.split(['?', '#', '/']).next()?;
    Some(tag.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+')).collect()).filter(|t: &String| !t.is_empty())
}

/// The numbers of a version or of a release's tag, and whether it is a pre-release ("1.2.3-rc.1"): a pre-release
/// comes before its release, and a leading v counts for nothing.
fn version_key(v: &str) -> (Vec<u64>, bool) {
    let v = v.trim().trim_start_matches('v');
    let (main, pre) = v.split_once('-').map_or((v, false), |(m, _)| (m, true));
    (main.split('.').map(|p| p.parse().unwrap_or(0)).collect(), !pre)
}

fn newer(published: &str, running: &str) -> bool {
    !published.is_empty() && version_key(published) > version_key(running)
}

/// The update to show, if any: a release newer than the running version, shown as the running version is (the number
/// without the tag's v).
fn available(s: &Saved, version: &str) -> Option<String> {
    newer(&s.release, version).then(|| s.release.trim_start_matches('v').to_string())
}

async fn ask() -> Result<String, String> {
    let http = reqwest::Client::builder()
        .user_agent(AGENT)
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|e| e.to_string())?;
    let r = http.get(RELEASES).send().await.map_err(|e| e.to_string())?;
    // a repository without a release redirects to its list of releases; an error is a failed check, not "nothing newer"
    r.error_for_status_ref().map_err(|e| e.to_string())?;
    Ok(r.headers().get(reqwest::header::LOCATION).and_then(|l| l.to_str().ok()).and_then(tag_of).unwrap_or_default())
}

/// Checks now, unless a check ran a moment ago; keeps the answer. A failure keeps only its time.
async fn check() -> Saved {
    let mut s = load();
    if now().saturating_sub(s.tried_at) < AGAIN {
        return s;
    }
    s.tried_at = now();
    store(&s);
    match ask().await {
        Ok(release) => {
            s.release = release;
            s.checked_at = now();
        }
        Err(e) => tracing::debug!("update check: {e}"),
    }
    store(&s);
    s
}

/// Keeps the answers in `data_dir` and checks about once a day while the switch is on.
pub fn start(data_dir: PathBuf) {
    let _ = DIR.set(data_dir);
    tokio::spawn(async {
        tokio::time::sleep(FIRST).await;
        loop {
            let s = load();
            if s.auto && now().saturating_sub(s.tried_at) >= DAY {
                check().await;
            }
            tokio::time::sleep(Duration::from_secs(60 * 60)).await;
        }
    });
}

/// The version a check found that is newer than this one, from the last check kept on disk: nothing is asked here.
pub fn available_now() -> Option<String> {
    available(&load(), env!("CARGO_PKG_VERSION"))
}

fn view(s: &Saved) -> serde_json::Value {
    json!({
        "auto": s.auto,
        "checkedAt": (s.checked_at > 0).then_some(s.checked_at),
        "running": env!("CARGO_PKG_VERSION"),
        "available": available(s, env!("CARGO_PKG_VERSION")),
        "commands": COMMANDS,
    })
}

async fn get_state(_: State<S>, _admin: Admin) -> Response {
    Json(view(&load())).into_response()
}

async fn check_now(_: State<S>, _admin: Admin) -> Response {
    Json(view(&check().await)).into_response()
}

#[derive(Deserialize)]
struct Switch {
    auto: bool,
}

async fn set_auto(_: State<S>, admin: Admin, Json(req): Json<Switch>) -> Response {
    let mut s = load();
    s.auto = req.auto;
    store(&s);
    tracing::info!(target: "audit", "{}: automatic update check {}", admin.0.uid, if req.auto { "on" } else { "off" });
    Json(view(&s)).into_response()
}

pub fn routes() -> Router<S> {
    Router::new().route("/ui/api/admin/updates", get(get_state).put(set_auto)).route("/ui/api/admin/updates/check", post(check_now))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_latest_release_is_read_from_where_it_redirects() {
        assert_eq!(tag_of("https://github.com/MaymiPR/rmfakecloud-rs/releases/tag/1.4.0").as_deref(), Some("1.4.0"));
        assert_eq!(tag_of("https://github.com/MaymiPR/rmfakecloud-rs/releases/tag/v1.4.0").as_deref(), Some("v1.4.0"));
        assert_eq!(tag_of("https://github.com/MaymiPR/rmfakecloud-rs/releases/tag/1.4.0-rc.1?x=1").as_deref(), Some("1.4.0-rc.1"));
        assert_eq!(tag_of("https://github.com/MaymiPR/rmfakecloud-rs/releases"), None, "no release yet");
        assert_eq!(tag_of("https://github.com/MaymiPR/rmfakecloud-rs/releases/tag/<b>").as_deref(), Some("b"), "only a tag's characters are kept");
    }

    #[test]
    fn an_update_is_a_newer_release() {
        let s = |release: &str| Saved { release: release.into(), ..Saved::default() };
        assert_eq!(available(&s("1.4.0"), "1.3.2"), Some("1.4.0".into()));
        assert_eq!(available(&s("1.3.2"), "1.3.2"), None);
        assert_eq!(available(&s("1.3.10"), "1.3.9"), Some("1.3.10".into()), "numbers, not text");
        assert_eq!(available(&s("1.4.0"), "1.4.0-rc.1"), Some("1.4.0".into()), "a release after its candidate");
        assert_eq!(available(&s("1.4.0-rc.1"), "1.4.0"), None);
        assert_eq!(available(&s(""), "1.3.2"), None, "nothing known");
        // a tag with a leading v and one without compare alike, and the update is named by its number
        assert_eq!(available(&s("v1.2.0"), "1.1.0"), Some("1.2.0".into()));
        assert_eq!(available(&s("v1.2.0"), "1.2.0"), None);
        assert_eq!(available(&s("v1.10.0"), "1.9.3"), Some("1.10.0".into()));
        assert_eq!(available(&s("v1.2.0-rc.1"), "1.2.0"), None);
        assert_eq!(available(&s("v1.2.0"), "1.2.0-rc.1"), Some("1.2.0".into()));
        assert_eq!(available(&s("1.1.0"), "1.2.0"), None, "an older tag without the v is still older");
        assert_eq!(available(&s("1.1.0"), "1.0.0"), Some("1.1.0".into()));
    }

    #[test]
    fn a_file_that_kept_mains_head_still_loads() {
        let old: Saved = serde_json::from_str(r#"{"auto": true, "checkedAt": 5, "release": "v1.2.0", "main": "abcdef0123456789abcdef0123456789abcdef01"}"#).unwrap();
        assert_eq!(old.release, "v1.2.0");
        assert_eq!(available(&old, "1.2.0"), None, "main's head is not an update for an edge image");
    }

    #[test]
    fn the_switch_is_on_until_turned_off() {
        assert!(Saved::default().auto);
        let old: Saved = serde_json::from_str(r#"{"auto": false}"#).unwrap();
        assert!(!old.auto && old.release.is_empty());
    }
}
