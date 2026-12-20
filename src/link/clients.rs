//! The integrations' tablet clients, which a linked tablet installs from the Obsidian and Paprika pages: rmObsidian's
//! menu entry and rmPaprika's app (with its sidebar entry when the release has one). Their files are fetched from the
//! owner's own repositories at the pins below when they are needed, checked against their sha256, and never kept in
//! this repository or the image. Each pin is the one ui/src/ui/clientFiles.js offers for the manual setup
//! (scripts/check_client_pins.sh checks that they agree).

use super::proxy::sha256;
use std::sync::Mutex;
use std::time::Duration;

/// rmObsidian's menu entry for the software 3.29: its file, the commit it is fetched at, and its sha256.
pub const RMOBSIDIAN_FILE: &str = "rmobsidian-3.29.qmd";
pub const RMOBSIDIAN_REF: &str = "25641b3d4245e612fd40eea2d378e8ae947efcc90e26c1aef598de460441bede";
pub const RMOBSIDIAN_SHA256: &str = "9b377eab6e900cc59e131988397dd0858e0bb3088394e82642f8df0bf6a31733";
/// rmPaprika's app for AppLoad: the release's zip and its sha256, and the files taken from it with theirs.
pub const RMPAPRIKA_ZIP_SHA256: &str = "30ecb6891f57f7bb93898087f663d4bebb8237639a01b1de2939173903101f3d";
pub const RMPAPRIKA_APP: &[(&str, &str)] = &[
    ("manifest.json", "72b25e7492d8e3a6003b2db9e1c74b14571a2bdde526fb1c331e144c1e61dcc1"),
    ("icon.png", "67f1518cf24b0706bd5f75012614bb5c4a75318dfeb183680f9f8acd1e20128b"),
    ("resources.rcc", "2ff5a5b0702808845a8c5a768f738f0b41bbe175fd58a5906204a9501fab75c7"),
];
/// Where they go on the tablet (the dispatcher's `client-file` puts each name in its one place).
pub const RMOBSIDIAN_DIR: &str = "/home/root/.config/rmobsidian";
pub const RMPAPRIKA_DIR: &str = "/home/root/.config/rmpaprika";
pub const APPLOAD_DIR: &str = "/home/root/xovi/exthome/appload/rmpaprika";
pub const SIDEBAR_QML: &str = "/home/root/.local/share/rmpaprika/rmpaprika.qml";

/// The icons of rmObsidian's archive entry before the Home cloud patch took it over: removed from the tablet when the
/// menu entry is installed.
pub const OLD_ICONS: &[&str] = &["archive-cloud.svg", "archive-server.svg"];

const LARGEST: usize = 4 << 20;

/// A file of rmPaprika's app: its name, its bytes and its pinned sha256.
pub type AppFile = (&'static str, Vec<u8>, &'static str);

/// Downloads fetched before, by address: each is fetched once.
static FETCHED: Mutex<Vec<(String, Vec<u8>)>> = Mutex::new(Vec::new());

/// The download at `url`, checked against `sum`.
async fn fetch(what: &str, url: String, sum: &str) -> Result<Vec<u8>, String> {
    if let Some((_, data)) = FETCHED.lock().unwrap().iter().find(|(u, _)| *u == url) {
        return Ok(data.clone());
    }
    let got = async {
        let http = reqwest::Client::builder().connect_timeout(Duration::from_secs(10)).timeout(Duration::from_secs(60)).build()?;
        let body = http.get(&url).send().await?.error_for_status()?.bytes().await?;
        Ok::<_, reqwest::Error>(body)
    }
    .await
    .map_err(|e| {
        tracing::warn!("{what}: {e}");
        format!("this server could not download {what} from github.com: try again later")
    })?;
    if got.len() > LARGEST || sha256(&got) != sum {
        tracing::warn!("{what}: the download does not match its pinned sha256");
        return Err(format!("the downloaded {what} does not match its pinned checksum, so it was not used"));
    }
    FETCHED.lock().unwrap().push((url, got.to_vec()));
    Ok(got.to_vec())
}

/// vellum-cli's installer, the release the dispatcher pins: its address and the sha256 vellum-cli's README gives.
pub const VELLUM_BOOTSTRAP_URL: &str = "https://github.com/vellum-dev/vellum-cli/releases/download/v0.3.3/bootstrap.sh";
pub const VELLUM_BOOTSTRAP_SUM: &str = "ae062f89dad4e3d5e6e44c1314293d966013a0d75a875e689503a5d005a61b53";

/// vellum-cli's installer, downloaded once and checked against its pinned sha256.
pub async fn vellum_bootstrap() -> Result<Vec<u8>, String> {
    #[cfg(test)]
    if let Some(boot) = VELLUM_BOOT_STAND_IN.lock().unwrap().clone() {
        return Ok(boot);
    }
    fetch("Vellum's installer", VELLUM_BOOTSTRAP_URL.to_string(), VELLUM_BOOTSTRAP_SUM).await
}

fn rmobsidian_url() -> String {
    format!("https://raw.githubusercontent.com/MaymiPR/rmObsidian/{RMOBSIDIAN_REF}/remarkable/{RMOBSIDIAN_FILE}")
}

fn rmpaprika_url() -> String {
    crate::tablet::rmpaprika_asset(crate::tablet::RMPAPRIKA_TAG, crate::tablet::RMPAPRIKA_VERSION, "remarkable")
}

/// rmObsidian's menu entry at its pin.
pub async fn rmobsidian() -> Result<Vec<u8>, String> {
    fetch("rmObsidian's menu entry", rmobsidian_url(), RMOBSIDIAN_SHA256).await
}

/// rmPaprika's app at its release: each file of the app with its sha256.
pub async fn rmpaprika_app() -> Result<Vec<AppFile>, String> {
    #[cfg(test)]
    if let Some(app) = APP_STAND_IN.lock().unwrap().clone() {
        return Ok(app);
    }
    let zip = fetch("rmPaprika's app", rmpaprika_url(), RMPAPRIKA_ZIP_SHA256).await?;
    app_files(&zip)
}

fn app_files(zip: &[u8]) -> Result<Vec<AppFile>, String> {
    use std::io::Read;
    let bad = |e: String| format!("rmPaprika's app could not be read: {e}");
    let mut zr = zip::ZipArchive::new(std::io::Cursor::new(zip)).map_err(|e| bad(e.to_string()))?;
    let mut files = Vec::new();
    for (name, sum) in RMPAPRIKA_APP {
        let mut f = zr.by_name(&format!("rmpaprika/{name}")).map_err(|e| bad(format!("{name}: {e}")))?;
        let mut data = Vec::new();
        f.read_to_end(&mut data).map_err(|e| bad(format!("{name}: {e}")))?;
        if sha256(&data) != *sum {
            return Err(bad(format!("{name} does not match its pinned checksum")));
        }
        files.push((*name, data, *sum));
    }
    Ok(files)
}

/// What is installed on the tablet, from the sums the dispatcher's `clients` says: rmObsidian's menu entry and
/// rmPaprika's app, each as the version this server pins, "another version", or empty when it is not there.
pub fn installed(said: &str) -> Option<(String, String)> {
    let mut sums = said.trim().strip_prefix("homecloud-link clients")?.split_whitespace();
    let (menu, app, sidebar) = (sums.next()?, sums.next()?, sums.next()?);
    let name = |sum: &str, ours: &str, version: &str| match sum {
        "none" => String::new(),
        s if s == ours => version.to_string(),
        _ => "another version".to_string(),
    };
    let obsidian = name(menu, RMOBSIDIAN_SHA256, &RMOBSIDIAN_REF[..8]);
    let paprika = match (app, sidebar) {
        ("none", "none") => String::new(),
        ("none", _) => crate::tablet::RMPAPRIKA_VERSION.to_string(),
        (a, _) => name(a, RMPAPRIKA_APP[0].1, crate::tablet::RMPAPRIKA_VERSION),
    };
    Some((obsidian, paprika))
}

/// The app's files, standing in for the release's: the tests, which reach no network and cannot make files with the
/// pinned sums.
#[cfg(test)]
static APP_STAND_IN: Mutex<Option<Vec<AppFile>>> = Mutex::new(None);

/// Vellum's installer, standing in for the release's: the tests, which reach no network.
#[cfg(test)]
pub static VELLUM_BOOT_STAND_IN: Mutex<Option<Vec<u8>>> = Mutex::new(None);

/// Downloads as if they had been fetched before: the tests.
#[cfg(test)]
pub fn preload(entry: &[u8]) {
    FETCHED.lock().unwrap().push((rmobsidian_url(), entry.to_vec()));
    *APP_STAND_IN.lock().unwrap() = Some(RMPAPRIKA_APP.iter().map(|(name, sum)| (*name, format!("made up {name}").into_bytes(), *sum)).collect());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_dispatcher_and_the_web_ui_place_and_pin_the_same_files() {
        let dispatcher = include_str!("../../tablet/link.sh");
        for name in ["rmobsidian/config.qml", "rmpaprika/config.qml", "rmpaprika/rmpaprika.qml"] {
            assert!(dispatcher.contains(name), "tablet/link.sh does not place {name}");
        }
        for (name, _) in RMPAPRIKA_APP {
            assert!(dispatcher.contains(&format!("rmpaprika/{name}")), "tablet/link.sh does not place {name}");
        }
        assert!(dispatcher.contains(&format!("rmobsidian/{RMOBSIDIAN_FILE}")));
        for name in OLD_ICONS {
            assert!(dispatcher.contains(&format!("rmobsidian/{name}) rm -f")) || dispatcher.contains(&format!("rmobsidian/{name} |")), "tablet/link.sh does not remove {name}");
        }
        let pins = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/ui/src/ui/clientFiles.js")).unwrap();
        assert!(pins.contains(RMOBSIDIAN_REF) && pins.contains(RMOBSIDIAN_SHA256) && pins.contains(RMOBSIDIAN_FILE));
    }

    #[test]
    fn what_is_installed_is_read_from_the_sums() {
        let ours = format!("homecloud-link clients {RMOBSIDIAN_SHA256} {} none", RMPAPRIKA_APP[0].1);
        assert_eq!(installed(&ours), Some(("25641b3d".into(), crate::tablet::RMPAPRIKA_VERSION.into())));
        assert_eq!(installed("homecloud-link clients none none none"), Some((String::new(), String::new())));
        let other = format!("homecloud-link clients {} none {}", "0".repeat(64), "1".repeat(64));
        assert_eq!(installed(&other), Some(("another version".into(), crate::tablet::RMPAPRIKA_VERSION.into())));
        assert_eq!(installed("something else"), None);
    }

    #[test]
    fn the_app_is_taken_from_its_zip_only_when_each_file_matches() {
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        zip.start_file("rmpaprika/manifest.json", zip::write::SimpleFileOptions::default()).unwrap();
        std::io::Write::write_all(&mut zip, b"{}").unwrap();
        let bytes = zip.finish().unwrap().into_inner();
        assert!(app_files(&bytes).unwrap_err().contains("manifest.json does not match"));
    }
}
