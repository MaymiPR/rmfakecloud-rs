//! The owner's Rust tools, which the tablet link installs in place of ddvk's Go proxy and rmitchellscott's shell
//! triple-tap: rmfakecloud-proxy-rs and rmTripletap, each one static program that is its own installer
//! (`install`, `repair`, `status`, `uninstall`), with lines for scripts that each repository's `docs/INTERFACE.md`
//! keeps stable from 1.0.0 on. Each program is downloaded from its GitHub release when it is needed, never kept in
//! this repository or the image, through the server's outbound guard, and checked against the sha256 pinned here
//! before it reaches a tablet; the dispatcher (`tablet/link.sh`, `rs-file`) checks the same sums again before it runs
//! one.

use super::proxy::sha256;
use crate::integrations::net;
use std::sync::Mutex;
use std::time::Duration;

/// One tool: its program's name (also the first word of its lines), its repository, its release, and its sha256 for
/// each architecture.
pub struct Tool {
    pub name: &'static str,
    pub repository: &'static str,
    pub version: &'static str,
    /// (architecture, sha256): aarch64 for the Paper Pro family, armv7 for reMarkable 1 and 2.
    pub builds: &'static [(&'static str, &'static str)],
    largest: usize,
}

pub const PROXY: Tool = Tool {
    name: "rmfakecloud-proxy",
    repository: "rmfakecloud-proxy-rs",
    version: "1.0.0",
    builds: &[
        ("aarch64", "c42b200473986b5c7fe433130522032a6b8cc8d6181d4f9e64e24347e0801845"),
        ("armv7", "322befa0212a3c5ac508df4e4c1df49a6ceab051c79749fda52219c907e26618"),
    ],
    largest: 16 << 20,
};

pub const TRIPLETAP: Tool = Tool {
    name: "xovi-tripletap",
    repository: "rmTripletap",
    version: "1.0.0",
    builds: &[
        ("aarch64", "d9843bb51e6c5bbe8ba56d4804b2d3d0f9d610c56d646caf1fc009b15ca9153d"),
        ("armv7", "5a0107cc913fa33ed65e3007837e896004df5cf1174bc16b9f20d1990a0cebf0"),
    ],
    largest: 16 << 20,
};

/// A board's architecture (`/proc/device-tree/model`).
pub fn arch(board: &str) -> Option<&'static str> {
    match board.trim() {
        "reMarkable Ferrari" | "reMarkable Chiappa" | "reMarkable Tatsu" => Some("aarch64"),
        "reMarkable 1.0" | "reMarkable Prototype 1" | "reMarkable 2.0" => Some("armv7"),
        _ => None,
    }
}

impl Tool {
    /// The build for a board: its architecture and sha256.
    pub fn for_board(&self, board: &str) -> Option<(&'static str, &'static str)> {
        let a = arch(board)?;
        self.builds.iter().find(|(b, _)| *b == a).copied()
    }

    pub fn url(&self, arch: &str) -> String {
        format!("https://github.com/MaymiPR/{}/releases/download/v{v}/{}-{v}-{arch}", self.repository, self.name, v = self.version)
    }

    /// The build for `arch`, downloaded from its release through the outbound guard and checked against `sum`.
    pub async fn fetch(&self, arch: &str, sum: &'static str) -> Result<Vec<u8>, String> {
        if let Some((_, data)) = FETCHED.lock().unwrap().iter().find(|(s, _)| *s == sum) {
            return Ok(data.clone());
        }
        let url = self.url(arch);
        // read at most `largest` bytes: a larger answer is refused as it comes, never held whole
        let got = async {
            let http = net::client(false, net::Reach::PUBLIC, Duration::from_secs(120)).map_err(|e| e.to_string())?;
            let mut answer = http.get(&url).send().await.and_then(|r| r.error_for_status()).map_err(|e| e.to_string())?;
            if answer.content_length().is_some_and(|n| n > self.largest as u64) {
                return Err("larger than any build".to_string());
            }
            let mut body = Vec::new();
            while let Some(chunk) = answer.chunk().await.map_err(|e| e.to_string())? {
                if body.len() + chunk.len() > self.largest {
                    return Err("larger than any build".to_string());
                }
                body.extend_from_slice(&chunk);
            }
            Ok(body)
        }
        .await
        .map_err(|e| {
            tracing::warn!("{} {} {arch}: {e}", self.repository, self.version);
            format!("this server could not download {} {} from github.com: try again later", self.repository, self.version)
        })?;
        if got.len() > self.largest || sha256(&got) != sum {
            tracing::warn!("{} {} {arch}: the download does not match its pinned sha256", self.repository, self.version);
            return Err(format!("the downloaded {} does not match its pinned checksum, so it was not used", self.repository));
        }
        FETCHED.lock().unwrap().push((sum, got.clone()));
        Ok(got)
    }
}

/// Builds fetched before, by sum: each is fetched once.
static FETCHED: Mutex<Vec<(&'static str, Vec<u8>)>> = Mutex::new(Vec::new());

/// A build as if it had been fetched before: the tests, which reach no network.
#[cfg(test)]
pub fn preload(sum: &'static str, data: &[u8]) {
    FETCHED.lock().unwrap().push((sum, data.to_vec()));
}

/// Whether the dotted version `have` is older than `than`, by each number in turn (`1.0.0` < `1.0.1` < `1.1`,
/// `3.29.0.85` < `3.29.1`); a part that is no number counts as 0.
pub fn older(have: &str, than: &str) -> bool {
    let nums = |v: &str| v.split(['.', '-', '+']).map(|p| p.parse::<u64>().unwrap_or(0)).collect::<Vec<_>>();
    let (a, b) = (nums(have), nums(than));
    for i in 0..a.len().max(b.len()) {
        let (x, y) = (a.get(i).copied().unwrap_or(0), b.get(i).copied().unwrap_or(0));
        if x != y {
            return x < y;
        }
    }
    false
}

/// The last line of a tool's `install`, `repair`, `setcloud` or `uninstall` (`docs/INTERFACE.md`): its verb and its
/// restart field; None for any other line, a dry run, or another tool's.
pub fn result_line<'a>(tool: &str, said: &'a str) -> Option<(&'a str, &'a str)> {
    let line = said.lines().map(str::trim).rfind(|l| !l.is_empty())?;
    let mut words = line.split(' ');
    if words.next()? != tool {
        return None;
    }
    let verb = words.next().filter(|v| matches!(*v, "installed" | "repaired" | "cloud-changed" | "uninstalled"))?;
    let mut restart = None;
    for w in words {
        match w.split_once('=') {
            Some(("restart", r)) if matches!(r, "no" | "needed" | "done") => restart = Some(r),
            Some(("dry-run", _)) => return None,
            _ => {}
        }
    }
    Some((verb, restart?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_board_gets_its_build_and_the_dispatcher_pins_the_same_sums() {
        assert_eq!(PROXY.for_board("reMarkable Chiappa\n"), Some(("aarch64", PROXY.builds[0].1)));
        assert_eq!(TRIPLETAP.for_board("reMarkable 2.0"), Some(("armv7", TRIPLETAP.builds[1].1)));
        assert_eq!(PROXY.for_board("something else"), None);
        assert_eq!(PROXY.url("aarch64"), "https://github.com/MaymiPR/rmfakecloud-proxy-rs/releases/download/v1.0.0/rmfakecloud-proxy-1.0.0-aarch64");
        assert_eq!(TRIPLETAP.url("armv7"), "https://github.com/MaymiPR/rmTripletap/releases/download/v1.0.0/xovi-tripletap-1.0.0-armv7");
        // the dispatcher runs only the builds pinned here, and pins no other
        let dispatcher = include_str!("../../tablet/link.sh");
        let body = dispatcher.split("pinned_rs() {").nth(1).unwrap().split("\n}").next().unwrap();
        for t in [PROXY, TRIPLETAP] {
            for (_, sum) in t.builds {
                assert!(body.contains(&format!("\"{} {sum}\"", t.name)), "pinned_rs does not pin {} {sum}", t.name);
                assert_eq!(dispatcher.matches(&format!("\"{} {sum}\"", t.name)).count(), 2, "pinned_rs and rs-file's word check");
            }
            assert_eq!(body.matches(&format!("\"{} ", t.name)).count(), t.builds.len(), "{body}");
        }
    }

    #[test]
    fn versions_compare_by_their_numbers() {
        assert!(older("0.9.9", "1.0.0") && older("1.0.0", "1.0.1") && older("3.29.0.85", "3.29.1") && older("", "1.0.0"));
        assert!(!older("1.0.0", "1.0.0") && !older("1.1.0", "1.0.0") && !older("3.29.1.0", "3.29.1") && !older("3.30.0.1", "3.29.1"));
    }

    #[test]
    fn only_the_documented_last_line_is_read() {
        assert_eq!(result_line("rmfakecloud-proxy", "restarting the interface\nrmfakecloud-proxy installed restart=done\n"), Some(("installed", "done")));
        assert_eq!(result_line("rmfakecloud-proxy", "rmfakecloud-proxy repaired restart=no later=field"), Some(("repaired", "no")));
        assert_eq!(result_line("rmfakecloud-proxy", "rmfakecloud-proxy installed restart=no mods=yes"), Some(("installed", "no")));
        assert_eq!(result_line("xovi-tripletap", "xovi-tripletap uninstalled restart=no"), Some(("uninstalled", "no")));
        assert_eq!(result_line("rmfakecloud-proxy", "rmfakecloud-proxy installed restart=no dry-run=yes"), None);
        assert_eq!(result_line("rmfakecloud-proxy", "xovi-tripletap installed restart=no"), None);
        assert_eq!(result_line("rmfakecloud-proxy", "rmfakecloud-proxy installed restart=maybe"), None);
        assert_eq!(result_line("rmfakecloud-proxy", "rmfakecloud-proxy installed restart=no\nsomething after"), None);
        assert_eq!(result_line("rmfakecloud-proxy", ""), None);
    }
}
