//! Tailscale as a Server package: Tailscale's official static programs, from the release this server pins, put on a
//! linked tablet by the link and run there as a unit of the link's own on the state folder Vellum's Tailscale used,
//! so the tablet keeps its sign-in. Nothing of Vellum's is used: the programs live in /home/root/.homecloud/tailscale,
//! and a hook in xovi's start starts the daemon at each boot.
//!
//! The archive is fetched from pkgs.tailscale.com when it is needed, never kept in this repository, the image or
//! memory, and checked against the sha256 Tailscale publishes beside it, pinned here. The dispatcher
//! (`tablet/link.sh`, `tailscale-file`) pins the same sums, takes only the one of the tablet's own board, and keeps
//! the programs only once each says its version on the tablet.

use super::proxy::sha256;
use serde::Serialize;
use std::time::Duration;

/// The stable release of Tailscale this server installs.
pub const VERSION: &str = "1.104.5";
/// The sha256 of its aarch64 archive (the Paper Pro family) and its armv7 archive (reMarkable 1 and 2), as
/// pkgs.tailscale.com publishes them.
pub const SHA256_ARM64: &str = "e900b0e6e25023a1e504b2c237ce2a32ea0535e006f8c1a1097a490886493b6c";
pub const SHA256_ARM: &str = "39e2bdf0042f38bf49beec357375c11c711f9c60f8e7242f385b5616c63dcd6e";
/// Where its programs live on the tablet.
pub const FOLDER: &str = "/home/root/.homecloud/tailscale";
/// Its boot unit's file, which starts its daemon at each boot by itself: the one file of it outside /home/root.
pub const UNIT: &str = "/etc/systemd/system/homecloud-tailscaled.service";
/// The link that has systemd start it at each boot.
pub const WANTS: &str = "/etc/systemd/system/multi-user.target.wants/homecloud-tailscaled.service";
/// The link that had systemd start Vellum's Tailscale at each boot, taken away once the link's own holds.
pub const VELLUM_WANTS: &str = "/etc/systemd/system/multi-user.target.wants/tailscaled.service";
/// The hook that starts its daemon with xovi's start where an OS update took the boot unit away.
pub const HOOK: &str = "/home/root/xovi/scripts/post-start/homecloud-tailscale.sh";
/// Its state, Vellum's Tailscale's own: kept, with the sign-in, through an install and a removal.
pub const STATE: &str = "/home/root/.local/var/lib/tailscale";
/// The largest archive this server sends.
const LARGEST: usize = 64 << 20;

/// The archive for a board: the aarch64 one for the Paper Pro family, the armv7 one for the others.
pub fn archive(board: &str) -> (String, &'static str) {
    let arch = if super::keepawake::for_board(board) { "arm64" } else { "arm" };
    (format!("https://pkgs.tailscale.com/stable/tailscale_{VERSION}_{arch}.tgz"), if arch == "arm64" { SHA256_ARM64 } else { SHA256_ARM })
}

// each test's own: a test runs on a thread of its own (tokio's current-thread runtime), so one test's archive is never
// another's
#[cfg(test)]
thread_local! {
    static PRELOADED: std::cell::RefCell<Option<Vec<u8>>> = const { std::cell::RefCell::new(None) };
}

/// The pinned archive for a board, checked against its pinned sha256, with that sum. Never kept here after it is
/// sent: it is fetched again for the next install.
pub async fn fetch(board: &str) -> Result<(Vec<u8>, &'static str), String> {
    let (url, sum) = archive(board);
    #[cfg(test)]
    if let Some(data) = PRELOADED.with(|p| p.borrow().clone()) {
        let s = if sha256(&data) == SHA256_ARM { SHA256_ARM } else { SHA256_ARM64 };
        return Ok((data, s));
    }
    // read at most LARGEST bytes: a larger answer is refused as it comes, never held whole
    let got = async {
        let http = reqwest::Client::builder().connect_timeout(Duration::from_secs(10)).timeout(Duration::from_secs(300)).build()?;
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
        tracing::warn!("tailscale {VERSION}: {e}");
        "this server could not download Tailscale from pkgs.tailscale.com: try again later".to_string()
    })?;
    let Some(got) = got else {
        tracing::warn!("tailscale {VERSION}: the download is larger than {LARGEST} bytes");
        return Err("the downloaded Tailscale is larger than any release of it, so it was not used".into());
    };
    if sha256(&got) != sum {
        tracing::warn!("tailscale {VERSION}: the download does not match its pinned sha256");
        return Err("the downloaded Tailscale does not match its pinned checksum, so it was not used".into());
    }
    Ok((got, sum))
}

/// The archive as if it had been fetched: the tests, which reach no network. Its sum stands in for the pinned one
/// of the board it is sent to.
#[cfg(test)]
pub fn preload(data: &[u8]) {
    PRELOADED.with(|p| *p.borrow_mut() = Some(data.to_vec()));
}

/// What the tablet's `tailscale-setup state` line says: never what was asked.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Status {
    /// The version of the link's own Tailscale; empty when it is not installed.
    pub version: String,
    /// Its daemon runs.
    pub running: bool,
    /// Its boot unit's file is in /etc/systemd/system, so it starts at each boot by itself.
    pub boot: bool,
    /// How the last install, repair or removal ended: running, unbooted (it runs, but its boot unit could not be
    /// written), restored (the new daemon did not hold and what ran before runs again), down, uninstalled, cut (it ran
    /// past its time limit and was stopped, its mounts put back), or empty.
    pub last: String,
    /// What writing or removing its boot unit did not put back as it was: `etc` (/etc without its overlay) and
    /// `root` (the system partition still writable), joined by commas, from a setup that ended or one that was cut
    /// off and not put back; empty when both are as they were.
    pub left: String,
    /// The system partition as it is mounted now: `ro`, `rw`, or empty from a tablet that does not say.
    pub root: String,
    /// /etc as it is mounted now: `overlay`, `plain`, or empty from a tablet that does not say.
    pub etc: String,
}

impl Status {
    /// The fields of a `homecloud-link tailscale-setup state version=… active=… last=…` line.
    pub fn parse(line: &str) -> Option<Status> {
        let rest = line.strip_prefix("homecloud-link tailscale-setup state ")?;
        let word = |k: &str| rest.split_whitespace().find_map(|w| w.strip_prefix(&format!("{k}="))).unwrap_or("").to_string();
        let version = word("version");
        Some(Status { version: if version == "none" { String::new() } else { version }, running: word("active") == "active", boot: word("boot") == "yes", last: word("last"), left: word("left"), root: word("root"), etc: word("etc") })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_board_picks_its_pinned_archive() {
        assert_eq!(archive("reMarkable Ferrari"), ("https://pkgs.tailscale.com/stable/tailscale_1.104.5_arm64.tgz".into(), SHA256_ARM64));
        assert_eq!(archive("reMarkable 2.0"), ("https://pkgs.tailscale.com/stable/tailscale_1.104.5_arm.tgz".into(), SHA256_ARM));
        let script = include_str!("../../tablet/link.sh");
        assert!(script.contains(&format!("ts_sum_arm64={SHA256_ARM64}")) && script.contains(&format!("ts_sum_arm={SHA256_ARM}")), "the dispatcher pins the same archives");
        assert!(script.contains(&format!("ts={FOLDER}\n")) && script.contains(&format!("tshook={HOOK}\n")) && script.contains(&format!("tsstate={STATE}\n")));
    }

    #[test]
    fn its_state_line_is_read_as_it_says() {
        let s = Status::parse("homecloud-link tailscale-setup state version=1.104.5 active=active boot=yes last=running").unwrap();
        assert_eq!(s, Status { version: "1.104.5".into(), running: true, boot: true, last: "running".into(), ..Status::default() });
        let mounts = Status::parse("homecloud-link tailscale-setup state root=rw etc=plain version=1.104.5 active=active boot=yes last=cut left=etc,root").unwrap();
        assert_eq!((mounts.root.as_str(), mounts.etc.as_str(), mounts.last.as_str(), mounts.left.as_str()), ("rw", "plain", "cut", "etc,root"));
        let left = Status::parse("homecloud-link tailscale-setup state version=1.104.5 active=active boot=yes last=running left=etc,root").unwrap();
        assert_eq!(left.left, "etc,root");
        let none = Status::parse("homecloud-link tailscale-setup state version=none active=inactive boot=no last=").unwrap();
        assert_eq!(none, Status::default());
        assert!(Status::parse("homecloud-link something else").is_none());
    }
}
