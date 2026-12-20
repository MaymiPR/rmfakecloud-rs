//! The link's agent (github.com/MaymiPR/rmLink): one static program on the tablet that does the actions the
//! dispatcher hands it, from dispatcher 83. The dispatcher keeps what repairs the link (status, the agent's own
//! install, Restore, the trial and the clean-up of a cut-off run), so a tablet without the agent, or with a changed
//! one, still links again. Until the release the dispatcher answers `facts` itself while the agent is not whole.
//!
//! The server pins rmLink by commit and sha256 (`tablet/rmlink.pin`). The image builds that commit with rmLink's own
//! pinned Rust and linker (`scripts/build_rmlink.sh`) and keeps the builds only when their sums are the pinned ones;
//! the server checks each again before it sends it, and never downloads one, so Link again works without outbound
//! access. The dispatcher (`agent-put`) checks the same sum again, runs the program once to have it name that sum
//! itself, and only then puts it in place. Its interface is rmLink's `docs/INTERFACE.md`.

use super::proxy::sha256;
use std::sync::Mutex;

/// The pin: `commit <sha1>`, then `<architecture> <sha256>` for aarch64 (the Paper Pro family) and armv7
/// (reMarkable 1 and 2).
const PIN: &str = include_str!("../../tablet/rmlink.pin");
/// The dispatcher that hands actions to the agent and takes it (`agent-state`, `agent-put`).
pub const AGENT_DISPATCHER: u32 = 83;
/// Where the image keeps the builds: `rmlink-<architecture>`.
const FOLDER: &str = "/tablet";
/// The largest program this server sends; the dispatcher takes no more.
const LARGEST: u64 = 16 << 20;

fn pinned(key: &str) -> Option<&'static str> {
    PIN.lines().find_map(|l| l.strip_prefix(key)?.strip_prefix(' ')).map(str::trim)
}

/// The rmLink commit this server pins.
pub fn commit() -> &'static str {
    pinned("commit").unwrap_or("")
}

/// A board's architecture, from its name (`/proc/device-tree/model`).
pub fn arch(board: &str) -> Option<&'static str> {
    match board.trim() {
        "reMarkable Ferrari" | "reMarkable Chiappa" | "reMarkable Tatsu" => Some("aarch64"),
        "reMarkable 1.0" | "reMarkable Prototype 1" | "reMarkable 2.0" => Some("armv7"),
        _ => None,
    }
}

/// The build for a board: its architecture and pinned sha256.
pub fn for_board(board: &str) -> Option<(&'static str, &'static str)> {
    let a = arch(board)?;
    Some((a, pinned(a)?))
}

/// Whether the tablet's agent, as `pieces` says it (`agent=`: its sha256, `broken` or `none`), is this server's.
pub fn current(said: &str) -> bool {
    ["aarch64", "armv7"].iter().any(|a| pinned(a) == Some(said))
}

/// Builds read before, by sum: each is read once.
static READ: Mutex<Vec<(&'static str, Vec<u8>)>> = Mutex::new(Vec::new());

/// The build for `arch` from the image, checked against `sum`.
pub fn load(arch: &str, sum: &'static str) -> Result<Vec<u8>, String> {
    if let Some((_, data)) = READ.lock().unwrap().iter().find(|(s, _)| *s == sum) {
        return Ok(data.clone());
    }
    let path = format!("{FOLDER}/rmlink-{arch}");
    let size = std::fs::metadata(&path).map_err(|e| format!("this server has no {path}: {e}"))?.len();
    if size > LARGEST {
        return Err(format!("{path} is larger than any build"));
    }
    let data = std::fs::read(&path).map_err(|e| format!("{path}: {e}"))?;
    if sha256(&data) != sum {
        return Err(format!("{path} does not match its pinned checksum, so it was not used"));
    }
    READ.lock().unwrap().push((sum, data.clone()));
    Ok(data)
}

/// A build as if it had been read before: the tests, which have no image.
#[cfg(test)]
pub fn preload(sum: &'static str, data: &[u8]) {
    READ.lock().unwrap().push((sum, data.to_vec()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pin_names_a_commit_and_a_build_for_each_board() {
        let hex = |s: &str, n: usize| s.len() == n && s.bytes().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase());
        assert!(hex(commit(), 40), "{PIN}");
        assert_eq!(for_board("reMarkable Chiappa").map(|b| b.0), Some("aarch64"));
        assert_eq!(for_board("reMarkable 2.0").map(|b| b.0), Some("armv7"));
        assert_eq!(for_board("something else"), None);
        for a in ["aarch64", "armv7"] {
            let sum = pinned(a).unwrap();
            assert!(hex(sum, 64) && current(sum), "{a}: {sum}");
        }
        assert!(!current("none") && !current("broken") && !current(&"0".repeat(64)));
        assert!(load("aarch64", pinned("aarch64").unwrap()).is_err() || std::path::Path::new("/tablet/rmlink-aarch64").exists());
    }
}
