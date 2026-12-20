//! rmitchellscott's xovi-tripletap (GPL-3.0), which a linked tablet installs on request: pressing the power button
//! three times starts xovi again, so the mods come back after an update or a crash. Its files are fetched from the
//! pinned commit when they are needed, never kept in this repository or the image, and each is checked against the
//! sha256 pinned here. The dispatcher (`tablet/link.sh`, `tripletap-file`) checks the same sums again before it keeps
//! a file.

use super::proxy::sha256;
use crate::sync::Mutex;
use std::time::Duration;

/// The release of github.com/rmitchellscott/xovi-tripletap this server delivers, and its commit.
pub const VERSION: &str = "v1.1.1";
pub const COMMIT: &str = "46c6a959a6761bbda7410c905640a0ff48c2d9d9";
/// Where its files go on the tablet.
pub const DIR: &str = "/home/root/xovi-tripletap";
/// Its service, which its enable.sh copies into the system and enables.
pub const SERVICE: &str = "/etc/systemd/system/xovi-tripletap.service";
pub const SERVICE_LINK: &str = "/etc/systemd/system/multi-user.target.wants/xovi-tripletap.service";
/// Each file the tablet gets: its name in the repository, its name on the tablet, and its sha256. evtest is built
/// for each architecture; a tablet gets the one of its board.
pub const FILES: &[(&str, &str, &str)] = &[
    ("main.sh", "main.sh", "7d48bef7eaa29c47fdd2052b5c8feb6512b967d7026b532e0d2a111fc7331d0a"),
    ("config.default", "config.default", "82a3e184943d73b210d1b5cb8cb95a3c7049ec0bb4db4e6394f77cedde292cc5"),
    ("enable.sh", "enable.sh", "8cce83b9199f47c9b8cf2d4bb3ff90866e971f3f07d1313a9971d6bf3843a87d"),
    ("uninstall.sh", "uninstall.sh", "c8c1d8505306a2a7d9a4efdcc2402c1e4354d6dd45818a7f394ba60ca004c8c5"),
    ("xovi-tripletap.service", "xovi-tripletap.service", "a2f8350dc66ec0b72d16ea3546dea4a2e9e7b0c86c25f5abc2d66e10f8e5260c"),
    ("evtest.arm64", "evtest", "bb2d491c93e3c7069f546c4f4545cee2beb87b85ef8b7883670716846c59591a"),
    ("evtest.arm32", "evtest", "be47f54ae1ba33875d1c7007cb18e8cd4a450ec48c2dd607f3abd154e2ddacee"),
];
const LARGEST: usize = 1 << 20;

/// The files for a board: the Paper Pro family is arm64, reMarkable 1 and 2 are arm32.
pub fn for_board(board: &str) -> Option<Vec<(&'static str, &'static str, &'static str)>> {
    let evtest = match board.trim() {
        "reMarkable Ferrari" | "reMarkable Chiappa" | "reMarkable Tatsu" => "evtest.arm64",
        "reMarkable 1.0" | "reMarkable Prototype 1" | "reMarkable 2.0" => "evtest.arm32",
        _ => return None,
    };
    Some(FILES.iter().filter(|(from, _, _)| !from.starts_with("evtest.") || *from == evtest).copied().collect())
}

/// Files fetched before, by name: each is fetched once.
static FETCHED: Mutex<Vec<(&'static str, Vec<u8>)>> = Mutex::new(Vec::new());

/// The file `from` of the pinned commit, checked against `sum`.
pub async fn fetch(from: &'static str, sum: &str) -> Result<Vec<u8>, String> {
    if let Some((_, data)) = FETCHED.lock().iter().find(|(f, _)| *f == from) {
        return Ok(data.clone());
    }
    let url = format!("https://raw.githubusercontent.com/rmitchellscott/xovi-tripletap/{COMMIT}/{from}");
    let got = async {
        let http = reqwest::Client::builder().connect_timeout(Duration::from_secs(10)).timeout(Duration::from_secs(60)).build()?;
        let body = http.get(&url).send().await?.error_for_status()?.bytes().await?;
        Ok::<_, reqwest::Error>(body)
    }
    .await
    .map_err(|e| {
        tracing::warn!("xovi-tripletap {VERSION} {from}: {e}");
        "this server could not download triple-tap from github.com: try again later".to_string()
    })?;
    if got.len() > LARGEST || sha256(&got) != sum {
        tracing::warn!("xovi-tripletap {VERSION} {from}: the download does not match its pinned sha256");
        return Err("the downloaded triple-tap does not match its pinned checksum, so it was not used".into());
    }
    FETCHED.lock().push((from, got.to_vec()));
    Ok(got.to_vec())
}

/// A file as if it had been fetched before: the tests, which reach no network.
#[cfg(test)]
pub fn preload(from: &'static str, data: &[u8]) {
    FETCHED.lock().push((from, data.to_vec()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_board_gets_its_evtest_and_the_dispatcher_pins_the_same_sums() {
        let pro = for_board("reMarkable Chiappa").unwrap();
        assert!(pro.iter().any(|f| f.0 == "evtest.arm64") && !pro.iter().any(|f| f.0 == "evtest.arm32") && pro.len() == 6);
        assert!(for_board("reMarkable 2.0").unwrap().iter().any(|f| f.0 == "evtest.arm32"));
        assert!(for_board("something else").is_none());
        let dispatcher = include_str!("../../tablet/link.sh");
        for (_, _, sum) in FILES {
            assert!(dispatcher.contains(sum), "tablet/link.sh does not pin {sum}");
        }
        assert!(dispatcher.contains(VERSION));
    }
}
