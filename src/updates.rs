//! The server's own update check: whether a newer release, or for the `latest` image a newer commit on main, is
//! published. It reads two public pages of the repository anonymously: where the latest release redirects to, and the
//! branch heads git's own protocol lists (not GitHub's API, which limits anonymous callers). It sends no account,
//! device or installation data, only a generic user agent, and never downloads or runs anything: the owner updates the
//! host. It runs about once a day while the switch under Users and server is on, and when the owner asks; an answer is
//! kept, and a failed check is silent apart from its time.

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
const REFS: &str = "https://github.com/MaymiPR/rmfakecloud-rs.git/info/refs?service=git-upload-pack";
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
    /// The latest release's tag, and main's head, at the last answer.
    #[serde(default)]
    release: String,
    #[serde(default)]
    main: String,
}

impl Default for Saved {
    fn default() -> Saved {
        Saved { auto: true, checked_at: 0, tried_at: 0, release: String::new(), main: String::new() }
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
        *held = Some(file().map(|f| crate::kept::load_or_default(&f)).unwrap_or_default());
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

/// main's head in git's list of references (its pkt-lines), whatever the length of its object ids.
fn main_of(refs: &str) -> Option<String> {
    refs.split('\n').find_map(|line| {
        let line = line.split('\0').next()?;
        let (id, name) = line.trim_end().rsplit_once(' ')?;
        if name != "refs/heads/main" {
            return None;
        }
        // a pkt-line starts with its length in four hex digits, after a flush ("0000") when it is the first
        let id = match id.len() {
            n if n > 64 => &id[n - 64..],
            n if n > 40 && n < 64 => &id[n - 40..],
            _ => id,
        };
        id.chars().all(|c| c.is_ascii_hexdigit()).then(|| id.to_ascii_lowercase())
    })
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

/// The update to show, if any: a newer release, or for an image of the `latest` channel a newer commit on main.
fn available(s: &Saved, version: &str, channel: &str, revision: &str) -> Option<String> {
    if newer(&s.release, version) {
        // shown as the running version is: the number without the tag's v
        return Some(s.release.trim_start_matches('v').to_string());
    }
    if channel == "latest" && !revision.is_empty() && s.main.len() >= revision.len() && !s.main.starts_with(&revision.to_ascii_lowercase()) {
        return Some(format!("latest, {}", &s.main[..7]));
    }
    None
}

async fn ask() -> Result<(String, String), String> {
    let http = reqwest::Client::builder()
        .user_agent(AGENT)
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|e| e.to_string())?;
    let r = http.get(RELEASES).send().await.map_err(|e| e.to_string())?;
    let release = r.headers().get(reqwest::header::LOCATION).and_then(|l| l.to_str().ok()).and_then(tag_of).unwrap_or_default();
    let r = http.get(REFS).send().await.map_err(|e| e.to_string())?.error_for_status().map_err(|e| e.to_string())?;
    let body = r.text().await.map_err(|e| e.to_string())?;
    let main = main_of(&body).ok_or("main is not in the list of references")?;
    Ok((release, main))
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
        Ok((release, main)) => {
            s.release = release;
            s.main = main;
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
    available(&load(), env!("CARGO_PKG_VERSION"), crate::api::CHANNEL.unwrap_or(""), crate::api::REVISION.unwrap_or(""))
}

fn view(s: &Saved) -> serde_json::Value {
    let revision = crate::api::REVISION.unwrap_or("");
    let channel = crate::api::CHANNEL.unwrap_or("");
    json!({
        "auto": s.auto,
        "checkedAt": (s.checked_at > 0).then_some(s.checked_at),
        "running": env!("CARGO_PKG_VERSION"),
        "available": available(s, env!("CARGO_PKG_VERSION"), channel, revision),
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
    fn mains_head_is_read_from_gits_list_of_references() {
        let id = "0123456789abcdef0123456789abcdef01234567";
        let other = "f".repeat(40);
        let refs = format!("001e# service=git-upload-pack\n0000015b{other} HEAD\0multi_ack thin-pack symref=HEAD:refs/heads/main\n003f{id} refs/heads/main\n003f{other} refs/heads/master\n0000");
        assert_eq!(main_of(&refs).as_deref(), Some(id));
        assert_eq!(main_of("0000"), None);
        assert_eq!(main_of("003fnot-an-id-at-all-but-of-forty-characters refs/heads/main\n"), None);
        assert_eq!(main_of(&format!("0000003f{id} refs/heads/main\n")).as_deref(), Some(id), "the first after a flush");
    }

    #[test]
    fn an_update_is_a_newer_release_or_for_latest_a_newer_commit() {
        let s = |release: &str, main: &str| Saved { release: release.into(), main: main.into(), ..Saved::default() };
        assert_eq!(available(&s("1.4.0", ""), "1.3.2", "", ""), Some("1.4.0".into()));
        assert_eq!(available(&s("1.3.2", ""), "1.3.2", "", ""), None);
        assert_eq!(available(&s("1.3.10", ""), "1.3.9", "", ""), Some("1.3.10".into()), "numbers, not text");
        assert_eq!(available(&s("1.4.0", ""), "1.4.0-rc.1", "", ""), Some("1.4.0".into()), "a release after its candidate");
        assert_eq!(available(&s("1.4.0-rc.1", ""), "1.4.0", "", ""), None);
        assert_eq!(available(&s("", ""), "1.3.2", "", ""), None, "nothing known");
        // a tag with a leading v and one without compare alike, and the update is named by its number
        assert_eq!(available(&s("v1.2.0", ""), "1.1.0", "", ""), Some("1.2.0".into()));
        assert_eq!(available(&s("v1.2.0", ""), "1.2.0", "", ""), None);
        assert_eq!(available(&s("v1.10.0", ""), "1.9.3", "", ""), Some("1.10.0".into()));
        assert_eq!(available(&s("v1.2.0-rc.1", ""), "1.2.0", "", ""), None);
        assert_eq!(available(&s("v1.2.0", ""), "1.2.0-rc.1", "", ""), Some("1.2.0".into()));
        assert_eq!(available(&s("1.1.0", ""), "1.2.0", "", ""), None, "an older tag without the v is still older");
        assert_eq!(available(&s("1.1.0", ""), "1.0.0", "", ""), Some("1.1.0".into()));
        let head = "abcdef0123456789abcdef0123456789abcdef01";
        assert_eq!(available(&s("1.3.2", head), "1.3.2", "latest", "abcdef0"), None, "the latest image of main's head");
        assert_eq!(available(&s("1.3.2", head), "1.3.2", "latest", "1234567"), Some("latest, abcdef0".into()));
        assert_eq!(available(&s("1.3.2", head), "1.3.2", "", "1234567"), None, "a release image follows releases only");
        assert_eq!(available(&s("1.3.2", head), "1.3.2", "latest", ""), None, "a build that does not say its commit");
    }

    #[test]
    fn the_switch_is_on_until_turned_off() {
        assert!(Saved::default().auto);
        let old: Saved = serde_json::from_str(r#"{"auto": false}"#).unwrap();
        assert!(!old.auto && old.release.is_empty());
    }
}
