//! ddvk's rmfakecloud-proxy installer (MIT), which Pair puts on a tablet: fetched from its GitHub release when it is
//! needed, never kept in this repository or the image, and checked against the sha256 pinned here. The dispatcher
//! (`tablet/link.sh`, `installer`) checks the same sums again before it keeps the file.

use crate::sync::Mutex;
use std::time::Duration;

/// The release of github.com/ddvk/rmfakecloud-proxy this server delivers.
pub const VERSION: &str = "v0.0.11";
/// Each installer of that release: its asset, its sha256, and the boards it is for (`/proc/device-tree/model`).
pub const INSTALLERS: &[(&str, &str, &[&str])] = &[
    (
        "installer-rmpro.sh",
        "837fef38dacebf196b0ff012b59c10440f3ff23a2270d7c70b4f01aa6a608535",
        &["reMarkable Ferrari", "reMarkable Chiappa", "reMarkable Tatsu"],
    ),
    (
        "installer-rm12.sh",
        "aefa10e7c9924f8157bac899bb92173f916f842b6b5e830303adce2204afb227",
        &["reMarkable 1.0", "reMarkable Prototype 1", "reMarkable 2.0"],
    ),
];
const LARGEST: usize = 8 << 20;

/// The installer for a board: its asset and sha256.
pub fn for_board(board: &str) -> Option<(&'static str, &'static str)> {
    INSTALLERS.iter().find(|(_, _, boards)| boards.contains(&board.trim())).map(|(asset, sum, _)| (*asset, *sum))
}

pub use crate::util::sha256_hex as sha256;

/// Installers fetched before, by asset: each is fetched once.
static FETCHED: Mutex<Vec<(&'static str, Vec<u8>)>> = Mutex::new(Vec::new());

/// The installer of `asset`, fetched from the pinned release and checked against `sum`.
pub async fn fetch(asset: &'static str, sum: &str) -> Result<Vec<u8>, String> {
    if let Some((_, data)) = FETCHED.lock().iter().find(|(a, _)| *a == asset) {
        return Ok(data.clone());
    }
    let url = format!("https://github.com/ddvk/rmfakecloud-proxy/releases/download/{VERSION}/{asset}");
    let got = async {
        let http = reqwest::Client::builder().connect_timeout(Duration::from_secs(10)).timeout(Duration::from_secs(60)).build()?;
        let body = http.get(&url).send().await?.error_for_status()?.bytes().await?;
        Ok::<_, reqwest::Error>(body)
    }
    .await
    .map_err(|e| {
        tracing::warn!("rmfakecloud-proxy {VERSION} {asset}: {e}");
        "this server could not download the cloud proxy from github.com: install it on the tablet by hand (Add a tablet from a computer), then try again".to_string()
    })?;
    if got.len() > LARGEST || sha256(&got) != sum {
        tracing::warn!("rmfakecloud-proxy {VERSION} {asset}: the download does not match its pinned sha256");
        return Err("the downloaded cloud proxy does not match its pinned checksum, so it was not used".into());
    }
    FETCHED.lock().push((asset, got.to_vec()));
    Ok(got.to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_board_has_its_installer_and_the_dispatcher_pins_the_same_sums() {
        assert_eq!(for_board("reMarkable Chiappa").unwrap().0, "installer-rmpro.sh");
        assert_eq!(for_board("reMarkable 2.0\n").unwrap().0, "installer-rm12.sh");
        assert!(for_board("").is_none() && for_board("something else").is_none());
        let dispatcher = include_str!("../../tablet/link.sh");
        for (_, sum, _) in INSTALLERS {
            assert!(dispatcher.contains(sum), "tablet/link.sh does not pin {sum}");
        }
        assert_eq!(sha256(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }
}
