//! rmKeepAwake (github.com/MaymiPR/rmKeepAwake), an optional mod a linked tablet installs on request: a service on
//! the tablet that keeps it from going to sleep while its switch is on or an app holds it. The tablet's own status
//! line is the one answer to whether it is installed, on or holding; this server keeps no flag of its own.
//!
//! Its program is fetched from the pinned release when it is needed, never kept in this repository or the image, and
//! checked against the sha256 pinned here. The pin is filled in on the day rmKeepAwake publishes the release: until
//! then the piece is unavailable and nothing is fetched or sent. The dispatcher (`tablet/link.sh`, `keepawake-file`)
//! checks the sum it is given again before it keeps the file. Its interface is rmKeepAwake's `docs/INTERFACE.md`.

use super::proxy::sha256;
use serde::Serialize;
use std::sync::Mutex;
use std::time::Duration;

/// The release of rmKeepAwake this server installs, without its `v`, and the sha256 of its aarch64 program. Both
/// empty until the release is published.
pub const VERSION: &str = "";
pub const SHA256: &str = "";
/// The mod's program on the tablet, with its version and its switch beside it.
pub const BIN: &str = "/home/root/rmkeepawake/rmkeepawake";
/// Its service and the link that enables it, which its own install writes into the root partition's /etc.
pub const UNIT: &str = "/etc/systemd/system/rmkeepawake.service";
pub const WANTS: &str = "/etc/systemd/system/multi-user.target.wants/rmkeepawake.service";
/// The interface patch its install writes: the switch in the tablet's own settings, loaded at the next start.
pub const PATCH: &str = "/home/root/xovi/exthome/qt-resource-rebuilder/rmkeepawake-3.29.qmd";
/// The largest program this server sends.
const LARGEST: usize = 16 << 20;

/// Whether this server has a release to install: the pin is filled in.
pub fn pinned() -> bool {
    !VERSION.is_empty() && SHA256.len() == 64
}

/// Whether `pinned` is a newer version than `installed`, both as `1.2.3`; a version that is not three numbers is
/// never older.
pub fn older(installed: &str, pinned: &str) -> bool {
    let nums = |v: &str| -> Option<Vec<u64>> { v.split('-').next()?.split('.').map(|n| n.parse().ok()).collect::<Option<Vec<_>>>().filter(|n| n.len() == 3) };
    matches!((nums(installed), nums(pinned)), (Some(i), Some(p)) if i < p)
}

/// Whether a tablet's board runs the program: rmKeepAwake is built for aarch64 only, the Paper Pro family.
pub fn for_board(board: &str) -> bool {
    matches!(board.trim(), "reMarkable Ferrari" | "reMarkable Chiappa" | "reMarkable Tatsu")
}

/// The program fetched before: it is fetched once.
static FETCHED: Mutex<Option<Vec<u8>>> = Mutex::new(None);

/// The pinned release's aarch64 program, checked against its pinned sha256.
pub async fn fetch() -> Result<Vec<u8>, String> {
    if let Some(data) = FETCHED.lock().unwrap().clone() {
        return Ok(data);
    }
    if !pinned() {
        return Err("Keep awake is not released yet".into());
    }
    let url = format!("https://github.com/MaymiPR/rmKeepAwake/releases/download/v{VERSION}/rmkeepawake-{VERSION}-aarch64");
    // read at most LARGEST bytes: a larger answer is refused as it comes, never held whole
    let got = async {
        let http = reqwest::Client::builder().connect_timeout(Duration::from_secs(10)).timeout(Duration::from_secs(120)).build()?;
        let mut answer = http.get(&url).send().await?.error_for_status()?;
        if answer.content_length().is_some_and(|n| n > LARGEST as u64) {
            return Ok(None);
        }
        let mut body = Vec::new();
        while let Some(chunk) = answer.chunk().await? {
            if body.len() + chunk.len() > LARGEST {
                return Ok(None);
            }
            body.extend_from_slice(&chunk);
        }
        Ok::<_, reqwest::Error>(Some(body))
    }
    .await
    .map_err(|e| {
        tracing::warn!("rmkeepawake {VERSION}: {e}");
        "this server could not download Keep awake from github.com: try again later".to_string()
    })?;
    let Some(got) = got else {
        tracing::warn!("rmkeepawake {VERSION}: the download is larger than {LARGEST} bytes");
        return Err("the downloaded Keep awake is larger than any release of it, so it was not used".into());
    };
    if sha256(&got) != SHA256 {
        tracing::warn!("rmkeepawake {VERSION}: the download does not match its pinned sha256");
        return Err("the downloaded Keep awake does not match its pinned checksum, so it was not used".into());
    }
    *FETCHED.lock().unwrap() = Some(got.clone());
    Ok(got)
}

/// The program as if it had been fetched before: the tests, which reach no network.
#[cfg(test)]
pub fn preload(data: &[u8]) {
    *FETCHED.lock().unwrap() = Some(data.to_vec());
}

/// What the tablet's `rmkeepawake status` line says, as the web page shows it: never what was asked.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Status {
    pub installed: bool,
    /// The program's version, without a `v`; empty when it is not installed.
    pub version: String,
    /// An OS update took its service: its own repair puts it back.
    pub repair: bool,
    /// "on" or "off": the switch.
    pub switch: &'static str,
    /// The service holds the tablet awake now.
    pub holding: bool,
    /// Why it holds: `switch`, then the holders' names; empty without one.
    pub reasons: Vec<String>,
    /// When the last timed hold ends, in Unix seconds; 0 without one.
    pub until: u64,
}

impl Status {
    /// The status line read: its keys that are known, the others left; None when it is not a status line.
    pub fn parse(line: &str) -> Option<Status> {
        let rest = line.trim().strip_prefix("rmkeepawake status")?;
        let field = |k: &str| rest.split_whitespace().find_map(|w| w.strip_prefix(k).and_then(|v| v.strip_prefix('=')));
        let yes = |k: &str| field(k) == Some("yes");
        let installed = yes("installed");
        let word = |w: &str| w.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+' | '_')) && w.len() <= 64;
        Some(Status {
            installed,
            version: if installed { field("version").filter(|v| word(v)).unwrap_or("").to_string() } else { String::new() },
            repair: field("repair") == Some("needed"),
            switch: if field("switch") == Some("on") { "on" } else { "off" },
            holding: yes("holding"),
            reasons: field("reasons").filter(|r| *r != "none").map(|r| r.split(',').filter(|n| !n.is_empty() && word(n)).take(17).map(String::from).collect()).unwrap_or_default(),
            until: field("until").and_then(|u| u.parse().ok()).unwrap_or(0),
        })
    }

    /// Not installed, as a tablet without the program says it.
    #[cfg(test)]
    pub fn none() -> Status {
        Status { installed: false, version: String::new(), repair: false, switch: "off", holding: false, reasons: Vec::new(), until: 0 }
    }
}

impl super::Links {
    /// rmKeepAwake's state on the tablet, or its switch turned on or off first (`Some`): its own status line, read
    /// beside whatever holds the tablet, since on and off write only its switch file. A tablet without the mod answers
    /// not installed; one whose dispatcher is older than [`super::FLOOR_DISPATCHER`] is outdated.
    pub async fn keep_awake(&self, device: &str, on: Option<bool>) -> Result<Status, super::LinkError> {
        use super::LinkError;
        let verb = match on {
            None => "status",
            Some(true) => "on",
            Some(false) => "off",
        };
        // on and off wait up to 3 seconds for the service to take the change
        let limit = super::READ_LIMIT + Duration::from_secs(5);
        let got = super::read_within(device, "keep awake", limit, async {
            let info = self.info(device).filter(|i| i.linked).ok_or(LinkError::NotLinked)?;
            let key = self.key(device)?;
            let mut conn = Self::reach(&info).await?;
            conn.key(&key).await?;
            let (_, dispatcher, _) = super::status(&mut conn).await?;
            if dispatcher < super::FLOOR_DISPATCHER {
                conn.close().await;
                return Err(LinkError::Outdated);
            }
            let said = super::keepawake_status(&mut conn, verb).await;
            conn.close().await;
            said
        })
        .await;
        if on.is_some() {
            let said = match &got {
                Ok(s) => format!("switch {} holding {}", s.switch, s.holding),
                Err(e) => e.to_string(),
            };
            tracing::info!(target: "audit", "tablet link: keep awake {verb} on device {device}: {said}");
        }
        got
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_status_line_is_read_by_its_keys_and_says_only_what_the_tablet_said() {
        let s = Status::parse("rmkeepawake status version=0.1.0 installed=yes unit=yes enabled=yes active=yes repair=no switch=on holding=yes reasons=switch,paprika until=1766150000 poked=1766149970 pen=event2").unwrap();
        assert_eq!(s, Status { installed: true, version: "0.1.0".into(), repair: false, switch: "on", holding: true, reasons: vec!["switch".into(), "paprika".into()], until: 1766150000 });
        // a field added later is left; one missing is its default
        let s = Status::parse("rmkeepawake status installed=yes version=0.2.0 repair=needed switch=off holding=no reasons=none until=0 later=x").unwrap();
        assert_eq!((s.repair, s.switch, s.holding, s.reasons.len()), (true, "off", false, 0));
        // not installed: the line still comes, and says nothing of a version
        let s = Status::parse("rmkeepawake status version=0.1.0 installed=no unit=no switch=off holding=no reasons=none until=0 poked=0").unwrap();
        assert_eq!(s, Status::none());
        // anything odd in a value is not passed on
        let s = Status::parse("rmkeepawake status installed=yes version=<b> switch=maybe reasons=ok,<i>").unwrap();
        assert_eq!((s.version.as_str(), s.switch, s.reasons), ("", "off", vec!["ok".to_string()]));
        assert!(Status::parse("homecloud-link something").is_none());
    }

    #[test]
    fn nothing_is_fetched_before_the_release_is_pinned_and_only_its_board_runs_it() {
        assert_eq!(pinned(), !VERSION.is_empty());
        assert!(for_board("reMarkable Chiappa") && for_board("reMarkable Ferrari") && !for_board("reMarkable 2.0"));
        assert!(older("0.1.0", "0.2.0") && older("0.9.9", "1.0.0") && !older("0.2.0", "0.1.0") && !older("0.1.0", "0.1.0") && !older("x", "0.1.0"));
    }
}
