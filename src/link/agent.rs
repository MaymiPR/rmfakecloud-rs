//! The link's agent (github.com/MaymiPR/rmLink): one static program on the tablet that does the actions the
//! dispatcher hands it, from dispatcher 83. The dispatcher keeps what repairs the link (status, the agent's own
//! install, Restore, the trial and the clean-up of a cut-off run), so a tablet without the agent, or with a changed
//! one, still links again. Until the release the dispatcher answers `facts` itself while the agent is not whole.
//!
//! The server pins rmLink by commit and sha256 (`tablet/rmlink.pin`, the form every tablet tool's pin has). The
//! image builds that commit with rmLink's own pinned Rust and linker (`scripts/check_tablet_tools.sh`) and keeps the
//! builds, owned by root, only when their sums are the pinned ones. The server reads the build again and checks its
//! sum at every send, and never downloads one, so Link again works without outbound access. The dispatcher
//! (`agent-put`) checks the same sum again, runs the program once to have it name that sum itself, and only then puts
//! it in place. Its interface is rmLink's `docs/INTERFACE.md`.

use super::proxy::sha256;
use std::sync::atomic::{AtomicBool, Ordering};

/// The pin: `# commit <sha1>`, `# repository <url>`, then `<sha256>  rmlink-<version>-<architecture>` for aarch64
/// (the Paper Pro family) and armv7 (reMarkable 1 and 2), as rmLink's `dist/SHA256SUMS` lists them.
const PIN: &str = include_str!("../../tablet/rmlink.pin");
/// The dispatcher that hands actions to the agent and takes it (`agent-state`, `agent-put`).
pub const AGENT_DISPATCHER: u32 = 83;
/// Where the image keeps the builds.
const FOLDER: &str = "/tablet/rmlink";
/// The largest program this server sends; the dispatcher takes no more.
const LARGEST: u64 = 16 << 20;

/// The rmLink commit this server pins.
pub fn commit() -> &'static str {
    PIN.lines().find_map(|l| l.strip_prefix("# commit ")).map_or("", str::trim)
}

/// The pinned builds: (architecture, sha256, file name).
fn builds() -> impl Iterator<Item = (&'static str, &'static str, &'static str)> {
    PIN.lines().filter(|l| !l.starts_with('#')).filter_map(|l| {
        let (sum, file) = l.split_once("  ")?;
        let arch = file.rsplit('-').next()?;
        Some((arch, sum, file))
    })
}

/// A board's architecture, from its name (`/proc/device-tree/model`).
pub fn arch(board: &str) -> Option<&'static str> {
    match board.trim() {
        "reMarkable Ferrari" | "reMarkable Chiappa" | "reMarkable Tatsu" => Some("aarch64"),
        "reMarkable 1.0" | "reMarkable Prototype 1" | "reMarkable 2.0" => Some("armv7"),
        _ => None,
    }
}

/// The build for a board: its file name and pinned sha256.
pub fn for_board(board: &str) -> Option<(&'static str, &'static str)> {
    let a = arch(board)?;
    builds().find(|(arch, ..)| *arch == a).map(|(_, sum, file)| (file, sum))
}

/// Whether the tablet's agent, as `pieces` says it (`agent=`: its sha256, `broken` or `none`), is this server's.
pub fn current(said: &str) -> bool {
    builds().any(|(_, sum, _)| sum == said)
}

/// Said once: a server run without the image's builds (from source, or a test) links without the agent.
static SAID_MISSING: AtomicBool = AtomicBool::new(false);

/// The build `file` from the image, read now and checked against `sum`: `None` when this server has no builds at all
/// (noted once in the log; the tablet's page then says its link is older), an error when the file is there but not
/// the pinned one, which is never sent.
pub fn load(file: &str, sum: &str) -> Result<Option<Vec<u8>>, String> {
    #[cfg(test)]
    if let Some(data) = PRELOADED.lock().iter().find(|(s, _)| s == sum).map(|(_, d)| d.clone()) {
        return Ok(Some(data));
    }
    if !std::path::Path::new(FOLDER).is_dir() {
        if !SAID_MISSING.swap(true, Ordering::Relaxed) {
            tracing::warn!("tablet link: this server has no {FOLDER} (it was not run from its image), so tablets are linked without the link's agent");
        }
        return Ok(None);
    }
    let path = format!("{FOLDER}/{file}");
    let size = std::fs::metadata(&path).map_err(|e| format!("{path}: {e}"))?.len();
    if size > LARGEST {
        return Err(format!("{path} is larger than any build"));
    }
    let data = std::fs::read(&path).map_err(|e| format!("{path}: {e}"))?;
    if sha256(&data) != sum {
        return Err(format!("{path} does not match its pinned checksum, so it was not sent"));
    }
    Ok(Some(data))
}

#[cfg(test)]
static PRELOADED: crate::sync::Mutex<Vec<(String, Vec<u8>)>> = crate::sync::Mutex::new(Vec::new());

/// A build as the image would hold it: the tests, which have no image.
#[cfg(test)]
pub fn preload(sum: &str, data: &[u8]) {
    PRELOADED.lock().push((sum.to_string(), data.to_vec()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pin_names_a_commit_a_repository_and_a_build_for_each_board() {
        let hex = |s: &str, n: usize| s.len() == n && s.bytes().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase());
        assert!(hex(commit(), 40), "{PIN}");
        assert!(PIN.lines().any(|l| l == "# repository https://github.com/MaymiPR/rmLink"));
        let (file, sum) = for_board("reMarkable Chiappa").unwrap();
        assert!(file.starts_with("rmlink-") && file.ends_with("-aarch64") && hex(sum, 64) && current(sum));
        let (file, sum) = for_board("reMarkable 2.0").unwrap();
        assert!(file.ends_with("-armv7") && hex(sum, 64) && current(sum));
        assert_eq!(for_board("something else"), None);
        assert!(!current("none") && !current("broken") && !current(&"0".repeat(64)));
        // a test run has no image: no build, and nothing fails
        if !std::path::Path::new(FOLDER).exists() {
            assert_eq!(load("rmlink-x-aarch64", &"1".repeat(64)), Ok(None));
        }
    }
}
