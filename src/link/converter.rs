//! rmConverter (github.com/MaymiPR/rmConverter), the converter that runs on the tablet itself (docs/usage/convert.md):
//! its program `rm-convert`, xovi's start hook that runs it as a transient unit, and the Convert entry's patch.
//! Everything it writes on the tablet is under /home/root.
//!
//! The three files are fetched from the pinned release when they are needed, never kept in this repository or the
//! image, and each is checked against the sha256 pinned here before it reaches a tablet; the dispatcher checks the
//! sum it is given again before it keeps a file. The pin is filled in on the day rmConverter publishes the release:
//! until then nothing is fetched or sent, and a tablet that already has the converter keeps it as it is.

use super::proxy::sha256;
use std::sync::Mutex;
use std::time::Duration;

/// A release of rmConverter: its version, without its `v`, and the sha256 of its program for the Paper Pro family
/// (aarch64) and for reMarkable 1 and 2 (armv7), of its start hook and of its patch, as its SHA256SUMS lists them.
#[derive(Clone, Copy)]
pub struct Release {
    pub version: &'static str,
    pub aarch64: &'static str,
    pub armv7: &'static str,
    pub hook: &'static str,
    pub patch: &'static str,
}

/// The release this server installs. Empty until rmConverter publishes it. Kept on one line: scripts/check_client_pins.sh
/// reads it.
pub const RELEASE: Release = Release { version: "", aarch64: "", armv7: "", hook: "", patch: "" };

/// Another release in its place, for the tests.
#[cfg(test)]
static TESTED: Mutex<Option<Release>> = Mutex::new(None);

#[cfg(test)]
pub fn set_release(r: Option<Release>) {
    *TESTED.lock().unwrap_or_else(|p| p.into_inner()) = r;
}

/// The release in use: RELEASE, or the tests' own.
pub fn release() -> Release {
    #[cfg(test)]
    if let Some(r) = *TESTED.lock().unwrap_or_else(|p| p.into_inner()) {
        return r;
    }
    RELEASE
}

/// Where they go on the tablet.
pub const TABLET_PROGRAM: &str = "/home/root/rm-convert/rm-convert";
pub const TABLET_HOOK: &str = "/home/root/xovi/scripts/post-start/rm-convert.sh";
pub const TABLET_PATCH: &str = "/home/root/xovi/exthome/qt-resource-rebuilder/rm-convert-3.29.qmd";
/// The largest file this server sends: the dispatcher takes a program of at most 32 MB.
const LARGEST: usize = 32 << 20;

/// Whether this server has a release to install: the pin is filled in.
pub fn pinned() -> bool {
    let r = release();
    !r.version.is_empty() && [r.aarch64, r.armv7, r.hook, r.patch].iter().all(|s| s.len() == 64)
}

/// The pinned program's sums, either board's: a tablet that runs one of them runs this server's release.
pub fn sums() -> Vec<&'static str> {
    if pinned() {
        vec![release().aarch64, release().armv7]
    } else {
        Vec::new()
    }
}

/// The release's files for a board, as (asset, sha256): the program, the hook, the patch. None for a board it has no
/// build for.
pub fn files(board: &str) -> Option<[(String, &'static str); 3]> {
    let r = release();
    let program = match board.trim() {
        "reMarkable Ferrari" | "reMarkable Chiappa" | "reMarkable Tatsu" => ("aarch64", r.aarch64),
        "reMarkable 1.0" | "reMarkable Prototype 1" | "reMarkable 2.0" => ("armv7", r.armv7),
        _ => return None,
    };
    Some([
        (format!("rm-convert-{}-{}", r.version, program.0), program.1),
        ("rm-convert.sh".to_string(), r.hook),
        ("rm-convert-3.29.qmd".to_string(), r.patch),
    ])
}

/// Files fetched before, by sum: each is fetched once.
static FETCHED: Mutex<Vec<(&'static str, Vec<u8>)>> = Mutex::new(Vec::new());

/// The pinned release's file `asset`, checked against `sum`.
pub async fn fetch(asset: &str, sum: &'static str) -> Result<Vec<u8>, String> {
    if let Some((_, data)) = FETCHED.lock().unwrap().iter().find(|(s, _)| *s == sum) {
        return Ok(data.clone());
    }
    if !pinned() {
        return Err("rmConverter is not released yet".into());
    }
    let version = release().version;
    let url = format!("https://github.com/MaymiPR/rmConverter/releases/download/v{version}/{asset}");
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
        tracing::warn!("rmconverter {version} {asset}: {e}");
        "this server could not download rmConverter from github.com: try again later".to_string()
    })?;
    let Some(got) = got else {
        tracing::warn!("rmconverter {version} {asset}: the download is larger than {LARGEST} bytes");
        return Err("the downloaded rmConverter is larger than any release of it, so it was not used".into());
    };
    if sha256(&got) != sum {
        tracing::warn!("rmconverter {version} {asset}: the download does not match its pinned sha256");
        return Err("the downloaded rmConverter does not match its pinned checksum, so it was not used".into());
    }
    FETCHED.lock().unwrap().push((sum, got.clone()));
    Ok(got)
}

/// A file as if it had been fetched before: the tests, which reach no network.
#[cfg(test)]
pub fn preload(sum: &'static str, data: &[u8]) {
    FETCHED.lock().unwrap().push((sum, data.to_vec()));
}
