//! The link's agent (github.com/MaymiPR/rmLink): one static program on the tablet that does the actions the
//! dispatcher hands it, from dispatcher 82. The dispatcher keeps what repairs the link (status, the agent's own
//! install, Restore, the trial and the clean-up of a cut-off run), so a tablet without the agent, or with a changed
//! one, still links again. Until the release the dispatcher answers `facts` itself while the agent is not whole.
//!
//! Its program is fetched from the pinned release when a tablet needs it, never kept in this repository or the image,
//! and checked against the sha256 pinned here; the dispatcher (`agent-put`) checks the same sum again, runs the
//! program once to have it name that sum itself, and only then puts it in place. Its interface is rmLink's
//! `docs/INTERFACE.md`.

use super::proxy::sha256;
use std::sync::Mutex;
use std::time::Duration;

/// The release of rmLink this server installs, without its `v`.
pub const VERSION: &str = "0.1.0";
/// (architecture, sha256) of each build of that release: aarch64 for the Paper Pro family, armv7 for reMarkable 1
/// and 2.
pub const BUILDS: &[(&str, &str)] = &[
    ("aarch64", "fe7d9a2d54a083d76ac547c79152857b950a5fff69378a247731b47d5959fa36"),
    ("armv7", "5e244d0f3a53b4ea27c46e6b0cab35731919dbc0ba31e4681d44f538b5db1c25"),
];
/// The dispatcher that hands actions to the agent and takes it (`agent-state`, `agent-put`).
pub const AGENT_DISPATCHER: u32 = 82;
/// The largest program this server sends; the dispatcher takes no more.
const LARGEST: usize = 16 << 20;

/// A board's architecture, from its name (`/proc/device-tree/model`).
pub fn arch(board: &str) -> Option<&'static str> {
    match board.trim() {
        "reMarkable Ferrari" | "reMarkable Chiappa" | "reMarkable Tatsu" => Some("aarch64"),
        "reMarkable 1.0" | "reMarkable Prototype 1" | "reMarkable 2.0" => Some("armv7"),
        _ => None,
    }
}

/// The build for a board: its architecture and sha256.
pub fn for_board(board: &str) -> Option<(&'static str, &'static str)> {
    let a = arch(board)?;
    BUILDS.iter().find(|(b, _)| *b == a).copied()
}

/// Whether the tablet's agent, as `pieces` says it (`agent=`: its sha256, `broken` or `none`), is this server's.
pub fn current(said: &str) -> bool {
    BUILDS.iter().any(|(_, s)| *s == said)
}

/// Builds fetched before, by sum: each is fetched once.
static FETCHED: Mutex<Vec<(&'static str, Vec<u8>)>> = Mutex::new(Vec::new());

/// The build for `arch`, downloaded from the pinned release through the outbound guard and checked against `sum`.
pub async fn fetch(arch: &str, sum: &'static str) -> Result<Vec<u8>, String> {
    if let Some((_, data)) = FETCHED.lock().unwrap().iter().find(|(s, _)| *s == sum) {
        return Ok(data.clone());
    }
    let url = format!("https://github.com/MaymiPR/rmLink/releases/download/v{VERSION}/rmlink-{VERSION}-{arch}");
    // read at most LARGEST bytes: a larger answer is refused as it comes, never held whole
    let got = async {
        let http = crate::integrations::net::client(false, crate::integrations::net::Reach::PUBLIC, Duration::from_secs(120)).map_err(|e| e.to_string())?;
        let mut answer = http.get(&url).send().await.and_then(|r| r.error_for_status()).map_err(|e| e.to_string())?;
        if answer.content_length().is_some_and(|n| n > LARGEST as u64) {
            return Err("larger than any build".to_string());
        }
        let mut body = Vec::new();
        while let Some(chunk) = answer.chunk().await.map_err(|e| e.to_string())? {
            if body.len() + chunk.len() > LARGEST {
                return Err("larger than any build".to_string());
            }
            body.extend_from_slice(&chunk);
        }
        Ok(body)
    }
    .await
    .map_err(|e| {
        tracing::warn!("rmLink {VERSION} {arch}: {e}");
        format!("this server could not download the link's agent (rmLink {VERSION}) from github.com: try again later")
    })?;
    if sha256(&got) != sum {
        tracing::warn!("rmLink {VERSION} {arch}: the download does not match its pinned sha256");
        return Err("the downloaded link's agent does not match its pinned checksum, so it was not used".into());
    }
    FETCHED.lock().unwrap().push((sum, got.clone()));
    Ok(got)
}

/// A build as if it had been fetched before: the tests, which reach no network.
#[cfg(test)]
pub fn preload(sum: &'static str, data: &[u8]) {
    FETCHED.lock().unwrap().push((sum, data.to_vec()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_build_for_each_board_and_only_pinned_sums_are_current() {
        assert_eq!(for_board("reMarkable Chiappa").map(|b| b.0), Some("aarch64"));
        assert_eq!(for_board("reMarkable 2.0").map(|b| b.0), Some("armv7"));
        assert_eq!(for_board("something else"), None);
        for (_, sum) in BUILDS {
            assert!(sum.len() == 64 && sum.bytes().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()), "{sum}");
            assert!(current(sum));
        }
        assert!(!current("none") && !current("broken") && !current(&"0".repeat(64)));
    }
}
