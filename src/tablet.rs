//! What a reMarkable is set up with from the web ui's "Add a tablet": `tablet/setup.sh`, served with the patches of
//! `tablet/` appended after its end, so one download holds everything and the reMarkable fetches nothing itself.
//! When the rmPaprika release this server is made for has a sidebar package, the server fetches it once and appends its
//! two text files too: rmPaprika's sidebar entry, which opens the app without AppLoad.

use crate::api::S;
use axum::extract::{ConnectInfo, State};
use axum::http::{header, HeaderMap};
use axum::response::IntoResponse;
use axum::routing::get;
use axum::Router;
use std::sync::Arc;
use crate::sync::Mutex;
use std::time::{Duration, Instant};

const SCRIPT: &str = include_str!("../tablet/setup.sh");
/// The patches the script writes, by the name it writes them under.
pub(crate) const PATCHES: &[(&str, &str)] = &[("homecloud-3.29.qmd", include_str!("../tablet/homecloud-3.29.qmd")), ("pairing-3.29.qmd", include_str!("../tablet/pairing-3.29.qmd"))];

/// The rmPaprika release whose sidebar entry the script offers: `RMPAPRIKA.version` of ui/src/ui/clientFiles.js
/// (scripts/check_client_pins.sh checks that they agree).
pub const RMPAPRIKA_VERSION: &str = "1.0.0-rc.1";
/// That release's tag: `RMPAPRIKA.tag` of ui/src/ui/clientFiles.js. rmPaprika's tags have a leading `v` after
/// 1.0.0-rc.1, whose tag is the bare version; the files of a release are named by the version either way.
pub const RMPAPRIKA_TAG: &str = "1.0.0-rc.1";

/// Where a release of rmPaprika holds one of its packages (`remarkable` or `sidebar`).
pub(crate) fn rmpaprika_asset(tag: &str, version: &str, package: &str) -> String {
    format!("https://github.com/MaymiPR/rmPaprika/releases/download/{tag}/rmpaprika-{version}-{package}.zip")
}
/// Whether that release has a sidebar package (`rmpaprika-<version>-sidebar.zip`): 1.0.0-rc.1 has none, so the entry
/// is not fetched, and the app needs AppLoad on the tablet. scripts/check_client_pins.sh checks it against the release.
pub const RMPAPRIKA_SIDEBAR: bool = false;
/// The files of rmPaprika's sidebar package: their path in the package and the name the script writes them under.
const SIDEBAR_FILES: [(&str, &str); 2] = [("rmpaprika-sidebar-3.29.qmd", "rmpaprika-sidebar-3.29.qmd"), ("rmpaprika/rmpaprika.qml", "rmpaprika.qml")];
/// How long after a failed fetch of the package the server tries again.
const SIDEBAR_RETRY: Duration = Duration::from_secs(600);

type Parts = Vec<(&'static str, String)>;

struct Sidebar {
    tried: Option<Instant>,
    parts: Option<Arc<Parts>>,
    busy: bool,
}

static SIDEBAR: Mutex<Sidebar> = Mutex::new(Sidebar { tried: None, parts: None, busy: false });

/// rmPaprika's sidebar package, once fetched. With `wait`, a fetch that is due is waited for; without, it is started
/// and the answer is for now none.
pub async fn rmpaprika_sidebar(wait: bool) -> Option<Arc<Parts>> {
    {
        let mut s = SIDEBAR.lock();
        if s.parts.is_none() && !RMPAPRIKA_SIDEBAR {
            return None;
        }
        if s.parts.is_some() || s.busy || s.tried.is_some_and(|t| t.elapsed() < SIDEBAR_RETRY) {
            return s.parts.clone();
        }
        s.busy = true;
    }
    let job = async {
        let got = fetch_sidebar(RMPAPRIKA_VERSION).await;
        if let Err(e) = &got {
            tracing::warn!(version = RMPAPRIKA_VERSION, "rmPaprika's sidebar package: {e:#}");
        }
        let mut s = SIDEBAR.lock();
        s.tried = Some(Instant::now());
        s.busy = false;
        s.parts = got.ok().map(Arc::new);
        s.parts.clone()
    };
    if wait {
        job.await
    } else {
        tokio::spawn(job);
        None
    }
}

/// The sidebar package as if it had been fetched: the tests, which reach no network.
#[cfg(test)]
pub fn preload_sidebar(parts: Parts) {
    let mut s = SIDEBAR.lock();
    s.parts = Some(Arc::new(parts));
    s.tried = Some(Instant::now());
}

async fn fetch_sidebar(version: &str) -> anyhow::Result<Parts> {
    let url = rmpaprika_asset(RMPAPRIKA_TAG, version, "sidebar");
    let http = reqwest::Client::builder().connect_timeout(Duration::from_secs(10)).timeout(Duration::from_secs(20)).build()?;
    let body = http.get(&url).send().await?.error_for_status()?.bytes().await?;
    anyhow::ensure!(body.len() <= 4 << 20, "{url} is larger than a sidebar package");
    sidebar_parts(&body)
}

/// The two text files of a sidebar package. A package with anything else (pictures beside the QML, as a release before
/// the QML held its own has) is not carried: the script carries text only.
fn sidebar_parts(zip: &[u8]) -> anyhow::Result<Parts> {
    use std::io::Read;
    let mut zr = zip::ZipArchive::new(std::io::Cursor::new(zip))?;
    let mut parts = Parts::new();
    for i in 0..zr.len() {
        let mut f = zr.by_index(i)?;
        if f.is_dir() {
            continue;
        }
        let path = f.name()?.to_string();
        let Some((_, name)) = SIDEBAR_FILES.iter().find(|(p, _)| *p == path) else { anyhow::bail!("the package holds {path}, which the script cannot carry") };
        let mut text = String::new();
        f.read_to_string(&mut text)?;
        anyhow::ensure!(!text.lines().any(|l| l.starts_with("#==> ")), "a line of {path} looks like the script's marker");
        parts.push((name, text));
    }
    anyhow::ensure!(parts.len() == SIDEBAR_FILES.len(), "the package lacks a file");
    parts.sort_by_key(|(n, _)| SIDEBAR_FILES.iter().position(|(_, m)| m == n));
    Ok(parts)
}

pub fn routes() -> Router<S> {
    // the file is downloaded as rmfakecloud-rs-setup.sh; /tablet/setup.sh, its address before, still answers the same
    Router::new()
        .route("/tablet/rmfakecloud-rs-setup.sh", get(setup_script))
        .route("/tablet/setup.sh", get(setup_script))
        .route("/ui/api/tablet/setup.sha256", get(setup_sum))
}

/// GET /ui/api/tablet/setup.sha256, signed in: the sha256 of the script /tablet/rmfakecloud-rs-setup.sh serves to this same page, which
/// the commands the page copies check on the reMarkable before the script runs there as root, so a script changed on
/// its way from the server does not run.
async fn setup_sum(State(app): State<S>, ConnectInfo(addr): ConnectInfo<std::net::SocketAddr>, _web: crate::api::Web, headers: HeaderMap) -> impl IntoResponse {
    use sha2::{Digest, Sha256};
    let sidebar = rmpaprika_sidebar(true).await;
    let script = setup(&upstream(&app, &headers, addr.ip()), sidebar.as_deref());
    ([(header::CACHE_CONTROL, "no-store")], axum::Json(serde_json::json!({"sha256": hex::encode(Sha256::digest(script.as_bytes()))})))
}

/// GET /tablet/rmfakecloud-rs-setup.sh (and /tablet/setup.sh): public, as it holds nothing of an account; the pairing code is given to it on the reMarkable.
/// The address it offers for the cloud proxy is the one the web ui was opened at, which the computer that downloads it
/// reaches the server by.
async fn setup_script(State(app): State<S>, ConnectInfo(addr): ConnectInfo<std::net::SocketAddr>, headers: HeaderMap) -> impl IntoResponse {
    let sidebar = rmpaprika_sidebar(true).await;
    ([(header::CONTENT_TYPE, "text/x-shellscript; charset=utf-8"), (header::CACHE_CONTROL, "no-store")], setup(&upstream(&app, &headers, addr.ip()), sidebar.as_deref()))
}

/// The address the cloud proxy on a tablet passes everything on to: the one the web ui was opened at, else
/// STORAGE_URL, when it is not one the proxy answers for itself; else none. `X-Forwarded-Proto` counts only from a
/// trusted proxy (`peer`), as everywhere else.
pub fn upstream(app: &S, headers: &HeaderMap, peer: std::net::IpAddr) -> String {
    upstream_of(&app.cfg, headers, peer)
}

fn upstream_of(cfg: &crate::config::Config, headers: &HeaderMap, peer: std::net::IpAddr) -> String {
    let tls = cfg.tls_cert.is_some();
    let from_proxy = cfg.is_trusted_proxy(peer);
    let viewed = headers.get(header::HOST).and_then(|h| h.to_str().ok()).map(|host| {
        let proto = headers
            .get("x-forwarded-proto")
            .filter(|_| from_proxy)
            .and_then(|p| p.to_str().ok())
            .and_then(|p| p.split(',').next())
            .map(str::trim)
            .filter(|p| *p == "http" || *p == "https");
        format!("{}://{host}", proto.unwrap_or(if tls { "https" } else { "http" }))
    });
    upstream_default(viewed.as_deref(), &cfg.storage_url)
}

/// Whether the proxy on the reMarkable answers for this address itself: a name of reMarkable's cloud, which the
/// proxy's installer points at the reMarkable in /etc/hosts (or one its certificate covers), or the reMarkable itself.
/// The proxy passing everything on to such an address would pass it to itself.
pub fn redirected(url: &str) -> bool {
    let rest = url.trim().split_once("://").map_or(url.trim(), |(_, r)| r);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let authority = authority.rsplit_once('@').map_or(authority, |(_, a)| a);
    let host = if let Some(v6) = authority.strip_prefix('[') { v6.split(']').next().unwrap_or("") } else { authority.split(':').next().unwrap_or("") };
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    let under = |d: &str| host == d || host.ends_with(&format!(".{d}"));
    host.is_empty() || ["appspot.com", "remarkable.com", "remarkable.engineering", "rmfakecloud.localhost", "localhost"].iter().any(|d| under(d)) || host.starts_with("127.") || host == "::1" || host == "0.0.0.0"
}

/// The address the script offers for the proxy: where the web ui was opened, else the server's STORAGE_URL, when it
/// is not one the proxy answers for itself; else none, and the script asks for one.
fn upstream_default(viewed: Option<&str>, storage_url: &str) -> String {
    viewed.into_iter().chain([storage_url]).find(|u| !redirected(u)).map(|u| u.trim_end_matches('/').to_string()).unwrap_or_default()
}

fn setup(server: &str, sidebar: Option<&Parts>) -> String {
    // the address goes between single quotes in the script
    let mut out = SCRIPT.replacen("@SERVER@", &server.trim_end_matches('/').replace('\'', ""), 1);
    let sidebar = sidebar.into_iter().flatten().map(|(n, b)| (*n, b.as_str()));
    for (name, body) in PATCHES.iter().copied().chain(sidebar) {
        out.push_str(&format!("#==> {name}\n{body}"));
        if !body.ends_with('\n') {
            out.push('\n');
        }
    }
    out
}

#[cfg(test)]
#[path = "tablet_firmware_tests.rs"]
mod firmware_tests;

#[cfg(test)]
mod tests {
    use super::*;

    /// A release's packages are under its tag and named by its version: the tag is the bare version for 1.0.0-rc.1
    /// and has a leading v after it.
    #[test]
    fn a_package_is_under_the_tag_and_named_by_the_version() {
        assert_eq!(rmpaprika_asset("1.0.0-rc.1", "1.0.0-rc.1", "remarkable"), "https://github.com/MaymiPR/rmPaprika/releases/download/1.0.0-rc.1/rmpaprika-1.0.0-rc.1-remarkable.zip");
        assert_eq!(rmpaprika_asset("v1.0.0", "1.0.0", "sidebar"), "https://github.com/MaymiPR/rmPaprika/releases/download/v1.0.0/rmpaprika-1.0.0-sidebar.zip");
        // the pinned tag is its version, with or without the v
        assert_eq!(RMPAPRIKA_TAG.trim_start_matches('v'), RMPAPRIKA_VERSION);
    }

    /// The braces of a patch, outside its strings and comments: each opened one is closed, and none closes before it
    /// opens. One brace too many ends a directive early, and qmldiff then drops the whole file when it loads.
    pub(crate) fn braces_balance(qmd: &str) -> Result<(), String> {
        let (mut depth, mut line, mut chars) = (0i64, 1, qmd.chars().peekable());
        while let Some(c) = chars.next() {
            match c {
                '\n' => line += 1,
                '"' | '\'' | '`' => {
                    while let Some(d) = chars.next() {
                        match d {
                            '\\' => { chars.next(); }
                            '\n' => { line += 1; if c != '`' { break; } }
                            d if d == c => break,
                            _ => {}
                        }
                    }
                }
                '/' if chars.peek() == Some(&'/') => while chars.next_if(|d| *d != '\n').is_some() {},
                '/' if chars.peek() == Some(&'*') => {
                    let mut last = ' ';
                    for d in chars.by_ref() {
                        if d == '\n' { line += 1; }
                        if last == '*' && d == '/' { break; }
                        last = d;
                    }
                }
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth < 0 {
                        return Err(format!("line {line} closes a brace that is not open"));
                    }
                }
                _ => {}
            }
        }
        if depth == 0 { Ok(()) } else { Err(format!("{depth} brace(s) left open")) }
    }

    #[test]
    fn every_patch_closes_each_brace_it_opens() {
        for (name, body) in PATCHES {
            braces_balance(body).unwrap_or_else(|e| panic!("{name}: {e}"));
        }
        assert!(braces_balance("AFFECT a {\n INSERT { x: \"}\" } // }\n}\n").is_ok());
        assert_eq!(braces_balance("AFFECT a {\n INSERT { x }\n}\n}\n").unwrap_err(), "line 4 closes a brace that is not open");
        assert!(braces_balance("AFFECT a {\n").is_err());
    }

    #[test]
    fn the_setup_script_carries_every_patch_whole_after_its_end() {
        let s = setup("https://cloud.example.com/", None);
        assert!(s.starts_with("#!/bin/sh\n") && s.contains("SERVER='https://cloud.example.com'\n"), "the address is filled in");
        let (script, files) = s.split_once("\nexit 0\n").expect("the script ends before the files");
        assert!(!script.lines().any(|l| l.starts_with("#==> ")), "no line of the script itself is a marker");
        // as the script's awk reads them back: each file from its marker line to the next
        let mut found = Vec::new();
        for block in files.split("#==> ").skip(1) {
            let (name, body) = block.split_once('\n').unwrap();
            found.push(name.to_string());
            let original = PATCHES.iter().find(|(n, _)| *n == name).unwrap().1;
            assert_eq!(body.trim_end(), original.trim_end(), "{name} arrives whole");
        }
        assert_eq!(found, ["homecloud-3.29.qmd", "pairing-3.29.qmd"]);
        assert!(PATCHES.iter().all(|(_, b)| !b.lines().any(|l| l.starts_with("#==> "))), "no patch line looks like a marker");
        // a quote in the address cannot end the script's string
        assert!(setup("https://x.example.com/'; reboot; '", None).contains("SERVER='https://x.example.com/; reboot; '"));
    }

    #[test]
    fn the_proxy_is_never_offered_an_address_it_answers_for_itself() {
        for own in ["https://local.appspot.com", "https://LOCAL.appspot.com:443/", "https://internal.cloud.remarkable.com", "http://eu.tectonic.remarkable.com/x", "https://backtrace-proxy.cloud.remarkable.engineering", "https://x.rmfakecloud.localhost", "http://localhost:3000", "http://127.0.0.1:3000", "http://[::1]:3000", "https://user@my.remarkable.com", ""] {
            assert!(redirected(own), "{own}");
        }
        for fine in ["http://192.0.2.10:3000", "https://cloud.example.com", "http://pi:3000", "https://remarkable.example.com", "http://[2001:db8::1]:3000", "https://appspot.com.example.com"] {
            assert!(!redirected(fine), "{fine}");
        }
        // where the web ui was opened, unless the proxy answers for it; then STORAGE_URL, unless it does too
        assert_eq!(upstream_default(Some("http://192.0.2.10:3000"), "https://local.appspot.com"), "http://192.0.2.10:3000");
        assert_eq!(upstream_default(Some("https://local.appspot.com"), "https://cloud.example.com/"), "https://cloud.example.com");
        assert_eq!(upstream_default(Some("https://local.appspot.com"), "https://local.appspot.com"), "");
        assert_eq!(upstream_default(None, "https://local.appspot.com"), "");
        // the scheme a proxy forwards counts only from a trusted proxy
        let mut cfg = crate::config::Config::for_tests();
        cfg.trust_proxy = true;
        cfg.trusted_proxies = vec![("127.0.0.1".parse().unwrap(), 32)];
        let mut headers = HeaderMap::new();
        headers.insert(header::HOST, "cloud.example.com".parse().unwrap());
        headers.insert("x-forwarded-proto", "https".parse().unwrap());
        assert_eq!(upstream_of(&cfg, &headers, "127.0.0.1".parse().unwrap()), "https://cloud.example.com");
        assert_eq!(upstream_of(&cfg, &headers, "192.0.2.10".parse().unwrap()), "http://cloud.example.com", "not from another peer");
    }

    /// The served script run by `sh` in a folder made to look like a reMarkable, with answers from a file. Skipped
    /// where there is no `sh`.
    #[test]
    fn the_setup_script_writes_only_what_was_said_yes_to() {
        use std::process::Command;
        if Command::new("sh").arg("-c").arg("exit 0").status().map(|s| !s.success()).unwrap_or(true) {
            eprintln!("no sh here: skipped");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let at = |p: &str| root.join(p);
        for d in ["usr/bin", "etc", "home/root/xovi/exthome/qt-resource-rebuilder", "home/root/rmfakecloud"] {
            std::fs::create_dir_all(at(d)).unwrap();
        }
        std::fs::write(at("usr/bin/xochitl"), "").unwrap();
        std::fs::write(at("etc/os-release"), "ID=codex\nIMG_VERSION=\"3.29.1.0\"\n").unwrap();
        // the proxy's installer, which here only notes how it was called
        std::fs::write(at("home/root/rmfakecloud/install.sh"), "#!/bin/sh\necho \"$*\" > \"$(dirname \"$0\")/called\"\n").unwrap();
        let script = at("rmfakecloud-rs-setup.sh");
        std::fs::write(&script, setup("https://cloud.example.com", None)).unwrap();
        let unix = |p: &std::path::Path| p.to_string_lossy().replace('\\', "/");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for f in ["usr/bin/xochitl", "home/root/rmfakecloud/install.sh"] {
                std::fs::set_permissions(at(f), std::fs::Permissions::from_mode(0o755)).unwrap();
            }
        }
        let run = |answers: &str, args: &[&str]| {
            std::fs::write(at("answers"), answers).unwrap();
            let out = Command::new("sh").arg(unix(&script)).args(args).env("HOMECLOUD_ROOT", unix(root)).env("HOMECLOUD_TTY", unix(&at("answers"))).output().unwrap();
            let text = String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr);
            assert!(out.status.success(), "{text}");
            text
        };
        let xovi = "home/root/xovi/exthome/qt-resource-rebuilder";
        let pair = "home/root/.config/homecloud/pair-code";

        // no to the first patch, yes to the second, the proxy at the address typed, yes to the code
        let said = run("n\ny\nhttp://192.0.2.10:3000\ny\ny\n", &["abcdefgh"]);
        assert!(!at(&format!("{xovi}/homecloud-3.29.qmd")).exists(), "{said}");
        assert_eq!(std::fs::read_to_string(at(&format!("{xovi}/pairing-3.29.qmd"))).unwrap().trim_end(), PATCHES[1].1.trim_end());
        assert_eq!(std::fs::read_to_string(at("home/root/rmfakecloud/called")).unwrap().trim(), "install http://192.0.2.10:3000");
        assert_eq!(std::fs::read_to_string(at(pair)).unwrap(), "abcdefgh\n");
        assert!(said.contains("Write ") && said.contains("Skipped."), "every write is asked for: {said}");

        // repair: the proxy only, at the given address, and nothing said yes to is no write
        std::fs::remove_file(at(pair)).unwrap();
        std::fs::remove_file(at("home/root/rmfakecloud/called")).unwrap();
        let said = run("y\n", &["--repair", "--upstream", "http://192.0.2.11:3000", "abcdefgh"]);
        assert_eq!(std::fs::read_to_string(at("home/root/rmfakecloud/called")).unwrap().trim(), "install http://192.0.2.11:3000");
        assert!(!at(pair).exists() && !at(&format!("{xovi}/homecloud-3.29.qmd")).exists(), "{said}");
        std::fs::remove_file(at("home/root/rmfakecloud/called")).unwrap();
        run("", &["--repair", "--upstream", "http://192.0.2.12:3000"]);
        assert!(!at("home/root/rmfakecloud/called").exists(), "no answer is a no");
        // not a code of eight letters: never written
        let said = run("n\nn\nn\ny\n", &["--upstream", "http://192.0.2.10:3000", "ab;rm -rf"]);
        assert!(!at(pair).exists() && said.contains("is not a pairing code"), "{said}");

        let called = || std::fs::read_to_string(at("home/root/rmfakecloud/called")).ok().map(|c| c.trim().to_string());
        let forget = || {
            let _ = std::fs::remove_file(at("home/root/rmfakecloud/called"));
            let _ = std::fs::remove_file(at("home/root/rmfakecloud/restored"));
        };
        // the offered address, taken with an empty answer
        let said = run("\ny\n", &["--repair"]);
        assert_eq!(called().as_deref(), Some("install https://cloud.example.com"), "{said}");
        assert!(said.contains("[https://cloud.example.com]"), "{said}");
        forget();
        // a name the proxy answers for itself is refused, typed or given, and the question asked again
        let said = run("https://local.appspot.com\nhttp://192.0.2.10:3000\ny\n", &["--repair", "--upstream", "https://internal.cloud.remarkable.com"]);
        assert_eq!(called().as_deref(), Some("install http://192.0.2.10:3000"), "{said}");
        assert_eq!(said.matches("one of the names the proxy answers for itself").count(), 2, "{said}");
        forget();
        // no address offered when the server knows none but reMarkable's names: nothing typed, nothing run
        std::fs::write(&script, setup("", None)).unwrap();
        let said = run("\ny\n", &["--repair"]);
        assert!(called().is_none() && said.contains("No address") && !said.contains("[]"), "{said}");
        let said = run("https://LOCAL.appspot.com.\n\n", &["--repair"]);
        assert!(called().is_none() && said.contains("No address"), "{said}");
        // Vellum's mount-restore, where it is, runs after the installer under the same y, and not without it
        std::fs::create_dir_all(at("home/root/.vellum/bin")).unwrap();
        std::fs::write(at("home/root/.vellum/bin/mount-restore"), "#!/bin/sh\ntest -e \"$(dirname \"$0\")/../../rmfakecloud/called\" && echo yes > \"$(dirname \"$0\")/../../rmfakecloud/restored\"\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(at("home/root/.vellum/bin/mount-restore"), std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let said = run("n\n", &["--repair", "--upstream", "http://192.0.2.10:3000"]);
        assert!(called().is_none() && !at("home/root/rmfakecloud/restored").exists(), "{said}");
        let said = run("y\n", &["--repair", "--upstream", "http://192.0.2.10:3000"]);
        assert_eq!(called().as_deref(), Some("install http://192.0.2.10:3000"), "{said}");
        assert!(at("home/root/rmfakecloud/restored").exists(), "mount-restore ran after the installer: {said}");
        forget();

        // --plan says every write and does none, without a terminal
        let _ = std::fs::remove_file(at(&format!("{xovi}/pairing-3.29.qmd")));
        let said = run("y\ny\ny\ny\n", &["--plan", "--upstream", "http://192.0.2.10:3000", "abcdefgh"]);
        assert!(said.matches("Would: ").count() == 4 && said.contains("Nothing was written."), "{said}");
        assert!(!at(&format!("{xovi}/homecloud-3.29.qmd")).exists() && !at(&format!("{xovi}/pairing-3.29.qmd")).exists() && !at(pair).exists() && called().is_none(), "{said}");
        // --yes writes under /home/root without asking, and leaves the proxy's installer, which writes system files
        let said = run("", &["--yes", "--upstream", "http://192.0.2.10:3000", "abcdefgh"]);
        assert_eq!(std::fs::read_to_string(at(&format!("{xovi}/homecloud-3.29.qmd"))).unwrap().trim_end(), PATCHES[0].1.trim_end(), "{said}");
        assert_eq!(std::fs::read_to_string(at(pair)).unwrap(), "abcdefgh\n");
        assert!(called().is_none() && said.contains("Not done with --yes (outside /home/root)"), "{said}");
        assert!(!said.contains("Do it?"), "--yes asks nothing: {said}");
        // rmfakecloud-proxy-rs in the Go proxy's place (its program and its proxy.yml): the Go installer never runs
        std::fs::write(at("home/root/rmfakecloud/rmfakecloud-proxy"), "#!/bin/sh\necho \"$*\" > \"$(dirname \"$0\")/called\"\n").unwrap();
        std::fs::write(at("home/root/rmfakecloud/proxy.yml"), "upstream: https://cloud.example.com\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(at("home/root/rmfakecloud/rmfakecloud-proxy"), std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let said = run("y\ny\n", &["--repair", "--upstream", "http://192.0.2.10:3000"]);
        assert!(called().is_none() && said.contains("rmfakecloud-proxy-rs is installed"), "{said}");
    }

    fn package(files: &[(&str, &str)]) -> Vec<u8> {
        use std::io::Write;
        let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        w.add_directory("rmpaprika/", opts).unwrap();
        for (path, text) in files {
            w.start_file(*path, opts).unwrap();
            w.write_all(text.as_bytes()).unwrap();
        }
        w.finish().unwrap().into_inner()
    }

    #[test]
    fn a_sidebar_package_is_carried_only_when_it_is_text_alone() {
        let qmd = "AFFECT [[1]]\n";
        let qml = "import QtQuick 2.5\nItem { property var inlineIcons: ({ \"logo\": \"data:image/png;base64,iVBOR\" }) }\n";
        let parts = sidebar_parts(&package(&[("rmpaprika/rmpaprika.qml", qml), ("rmpaprika-sidebar-3.29.qmd", qmd)])).unwrap();
        assert_eq!(parts, vec![("rmpaprika-sidebar-3.29.qmd", qmd.to_string()), ("rmpaprika.qml", qml.to_string())]);
        // a release whose app still has its pictures beside it, a missing file, a line like the marker: not carried
        assert!(sidebar_parts(&package(&[("rmpaprika/rmpaprika.qml", qml), ("rmpaprika/icons/logo.png", "png"), ("rmpaprika-sidebar-3.29.qmd", qmd)])).is_err());
        assert!(sidebar_parts(&package(&[("rmpaprika-sidebar-3.29.qmd", qmd)])).is_err());
        assert!(sidebar_parts(&package(&[("rmpaprika/rmpaprika.qml", "#==> x\n"), ("rmpaprika-sidebar-3.29.qmd", qmd)])).is_err());
        assert!(sidebar_parts(b"not a zip").is_err());
        // appended after the patches, each whole
        let s = setup("https://cloud.example.com", Some(&parts));
        let names: Vec<&str> = s.lines().filter_map(|l| l.strip_prefix("#==> ")).collect();
        assert_eq!(names, ["homecloud-3.29.qmd", "pairing-3.29.qmd", "rmpaprika-sidebar-3.29.qmd", "rmpaprika.qml"]);
        assert!(s.ends_with(&format!("#==> rmpaprika.qml\n{qml}")));
    }

    /// The sidebar entry, run by `sh` as in the test above: written on "y", both files, and not offered without them.
    #[test]
    fn the_setup_script_writes_the_sidebar_entry_when_it_has_it() {
        use std::process::Command;
        if Command::new("sh").arg("-c").arg("exit 0").status().map(|s| !s.success()).unwrap_or(true) {
            eprintln!("no sh here: skipped");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let at = |p: &str| root.join(p);
        let xovi = "home/root/xovi/exthome/qt-resource-rebuilder";
        for d in ["usr/bin", "etc", xovi] {
            std::fs::create_dir_all(at(d)).unwrap();
        }
        std::fs::write(at("usr/bin/xochitl"), "").unwrap();
        std::fs::write(at("etc/os-release"), "IMG_VERSION=\"3.29.1.0\"\n").unwrap();
        let unix = |p: &std::path::Path| p.to_string_lossy().replace('\\', "/");
        let qmd = "AFFECT [[1]]\n";
        let qml = format!("import QtQuick 2.5\nItem {{ property var inlineIcons: ({{ \"logo\": \"data:image/png;base64,{}\" }}) }}\n", "A".repeat(40000));
        let parts: Parts = vec![("rmpaprika-sidebar-3.29.qmd", qmd.to_string()), ("rmpaprika.qml", qml.clone())];
        let run = |sidebar: Option<&Parts>, answers: &str| {
            let script = at("rmfakecloud-rs-setup.sh");
            std::fs::write(&script, setup("http://192.0.2.10:3000", sidebar)).unwrap();
            std::fs::write(at("answers"), answers).unwrap();
            // no proxy installed: step 2 asks nothing
            let out = Command::new("sh").arg(unix(&script)).env("HOMECLOUD_ROOT", unix(root)).env("HOMECLOUD_TTY", unix(&at("answers"))).output().unwrap();
            let text = String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr);
            assert!(out.status.success(), "{text}");
            text
        };
        let app = at("home/root/.local/share/rmpaprika/rmpaprika.qml");
        let entry = at(&format!("{xovi}/rmpaprika-sidebar-3.29.qmd"));
        let said = run(None, "n\nn\n");
        assert!(!said.contains("sidebar entry") && !app.exists(), "{said}");
        let said = run(Some(&parts), "n\nn\nn\n");
        assert!(said.contains("rmPaprika's sidebar entry") && !app.exists() && !entry.exists(), "{said}");
        // --yes sets up the cloud only: never the sidebar entry
        let script = at("rmfakecloud-rs-setup.sh");
        let out = Command::new("sh").arg(unix(&script)).arg("--yes").env("HOMECLOUD_ROOT", unix(root)).output().unwrap();
        let said = String::from_utf8_lossy(&out.stdout).to_string();
        assert!(out.status.success() && !said.contains("sidebar entry") && !app.exists(), "{said}");
        let said = run(Some(&parts), "n\nn\ny\n");
        assert_eq!(std::fs::read_to_string(&app).unwrap(), qml, "{said}");
        assert_eq!(std::fs::read_to_string(&entry).unwrap(), qmd, "{said}");
    }

    #[test]
    fn the_tablet_names_the_product_and_its_syncs_as_the_web_ui_does() {
        // every line the reMarkable shows (qsTr) says rmfakecloud-rs and Obsidian, never an old name or a machine word
        let (_, panel) = PATCHES[0];
        let shown: Vec<&str> = panel.split("qsTr(\"").skip(1).map(|s| s.split('"').next().unwrap()).collect();
        assert!(shown.contains(&"rmfakecloud-rs") && shown.contains(&"rmfakecloud-rs: connected") && shown.contains(&"Obsidian: connected"), "{shown:?}");
        // the state words are the pages': a pause is Paused for both, a sync that does not reach is Failed
        for word in ["Obsidian: paused", "Paprika: paused", "Obsidian: failed", "Paprika: failed", "Paprika: starting"] {
            assert!(shown.contains(&word), "{word}: {shown:?}");
        }
        for old in ["Home cloud", "LiveSync", "rmfakecloud:", "refused the token", "rMObsidian", "cannot reach the vault", "cannot reach Paprika", "fewer requests"] {
            assert!(!shown.iter().any(|s| s.contains(old)), "{old}: {shown:?}");
        }
        assert!(!panel.contains("rMObsidian"), "the plug-in's name is spelled rmObsidian, in comments too");
    }

    #[test]
    fn the_setup_script_never_touches_the_system_s_own_parts() {
        let words: Vec<&str> = SCRIPT.split(|c: char| c.is_whitespace() || c == '(' || c == ';').collect();
        for bad in ["dd", "fw_setenv", "fw_printenv", "swupdate", "mkfs", "mount", "umount", "reboot"] {
            assert!(!words.contains(&bad), "{bad}");
        }
        for bad in ["/dev/mmc", "/dev/disk", "/dev/sd", "/boot", "/usr/share/remarkable/update", "update-engine", "rootfs"] {
            assert!(!SCRIPT.contains(bad), "{bad}");
        }
    }
}
