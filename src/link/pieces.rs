//! What of each piece the tablet link installs is on a tablet, against this server's pins. A piece is not installed,
//! installed at the pinned version, installed at an older pin this server knows (an update is available), or changed on
//! the tablet: its file matches no pin this server ever had, so it was changed by hand and is not replaced unasked.
//! The dispatcher reads the tablet's side at Check link and after each action (`pieces`); the states are worked out
//! when they are shown, so a server with newer pins shows the update without a new check.

use super::{clients, keepawake, proxy, rstools, tailscale, tripletap, CURRENT_DISPATCHER};
use serde::Serialize;
use std::collections::BTreeMap;

/// Each rmfakecloud-rs patch (the tablet's Settings panel) this server shipped before the one it has now, by its sha256.
const HOMECLOUD_OLDER: &[&str] = &[
    "ad574728ed12d62ec89cea7ac74b31c6a3dcac187c236103b256ef386b55159a",
    "087ee682e23feb3e5a1f1e6a8ac184598653f47c172a821a45c9c65a76892831",
    "1249d00988f76ad6aa335f203161ad077fff77d7327e174b85f6a42cbb49636d",
    "60186598114ae3003e4a16e5be5c72aba88f39e4fdb2fc78b57aa3b726394289",
    "d1ba04de566a751dc1a68cf2d2ed8df07b3f7f4061eba2e223c221c7f0d6236e",
    "66f8b58bdc0f2155dfe3ad5adb30ec6e75e9b377b3c6605d7e0fa0c8336cc699",
    "28470f07730ab35a22ccaae928f4ba525a37708cedc1a2d86d25b7e248e0843e",
];
/// rmObsidian's menu entries this server pinned before, by sha256, with their commit.
const RMOBSIDIAN_OLDER: &[(&str, &str)] = &[
    ("e1c9774bea71aa751358326edf520e18b5465a3f244544755395adf0d02dda27", "7e2981fb"),
    ("27d837af319c77a5186a6a6706cc43a468f76a293020b27448ef632f61e5ae0a", "999b9f4c"),
    ("5891d6ad33dd45807727c448e7a2705e0ddb2d15d9cde7c0f840071b9bdbf346", "837bac4a"),
    ("2fbf8735d255134120649600cf1fb9c136f066084ed767644dd6c24e16c3cf9c", "402c81e9"),
];

/// The Rust tools by their repositories' names.
pub const RUST_PROXY: &str = "rmfakecloud-proxy-rs";
pub const RUST_TRIPLETAP: &str = "rmTripletap";

/// The Rust tool on the tablet that does a piece's work (`proxy` or `tripletap`), by what the tablet said: the server
/// never runs the Go proxy's installer or the shell triple-tap over it.
pub fn rust_tool(installed: &BTreeMap<String, String>, piece: &str) -> Option<&'static str> {
    states(installed, CURRENT_DISPATCHER).get(piece).map(|p| p.tool).filter(|t| !t.is_empty())
}

/// One piece on one tablet.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Piece {
    /// "none", "current", "update" or "changed"; "unavailable" for a piece this server has nothing to install of.
    pub state: &'static str,
    /// The version on the tablet, when it is one this server knows.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub installed: String,
    /// The version this server installs.
    pub pinned: String,
    /// The Rust tool that does this piece's work on the tablet (rmfakecloud-proxy-rs, rmTripletap), when it is
    /// there: the server never replaces it with the Go proxy or the shell triple-tap.
    #[serde(skip_serializing_if = "str::is_empty")]
    pub tool: &'static str,
    /// The Rust tool says an OS update took its system files: its own repair puts them back.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub repair: bool,
}

impl Piece {
    fn new(state: &'static str, installed: &str, pinned: &str) -> Piece {
        Piece { state, installed: installed.to_string(), pinned: pinned.to_string(), tool: "", repair: false }
    }
    /// A Rust tool on the tablet, as its status line says it (`1.0.0`, or `1.0.0+repair`): installed at its own
    /// version, which is the one shown; the server pins none of its own for it.
    fn rust(tool: &'static str, said: &str) -> Piece {
        let (version, repair) = said.strip_suffix("+repair").map_or((said, false), |v| (v, true));
        Piece { tool, repair, ..Piece::new("current", version, version) }
    }
    /// An update is waiting, or the file was changed on the tablet.
    pub fn waiting(&self) -> bool {
        matches!(self.state, "update" | "changed")
    }
}

/// A file's state by its sha256: `current` holds the pinned sums, `older` the ones pinned before with their versions.
fn by_sum(sum: Option<&str>, current: &[&str], pinned: &str, older: &[(&str, &str)]) -> Piece {
    match sum {
        None | Some("none") => Piece::new("none", "", pinned),
        Some(s) if current.contains(&s) => Piece::new("current", pinned, pinned),
        Some(s) => match older.iter().find(|(o, _)| *o == s) {
            Some((_, version)) => Piece::new("update", version, pinned),
            None => Piece::new("changed", "", pinned),
        },
    }
}

/// The patches' version: the first eight digits of the Home cloud patch's sha256.
fn short(sum: &str) -> &str {
    &sum[..8.min(sum.len())]
}

/// The state of each piece the tablet said, by name, from what it has installed (`installed`, as the dispatcher's
/// `pieces` says it) and its dispatcher's version. A piece the tablet did not say is left out.
pub fn states(installed: &BTreeMap<String, String>, dispatcher: u32) -> BTreeMap<&'static str, Piece> {
    let get = |k: &str| installed.get(k).map(String::as_str);
    let mut out = BTreeMap::new();
    // a link not made yet has no dispatcher to update
    if dispatcher == 0 {
        return out;
    }
    out.insert(
        "dispatcher",
        if dispatcher >= CURRENT_DISPATCHER {
            Piece::new("current", &dispatcher.to_string(), &CURRENT_DISPATCHER.to_string())
        } else {
            Piece::new("update", &dispatcher.to_string(), &CURRENT_DISPATCHER.to_string())
        },
    );
    if let (Some(homecloud), Some(pairing)) = (get("homecloud"), get("pairing")) {
        let ours = super::homecloud_sum();
        let older: Vec<(&str, &str)> = HOMECLOUD_OLDER.iter().map(|s| (*s, short(s))).collect();
        let cloud = by_sum(Some(homecloud), &[&ours], short(&ours), &older);
        let pairing_sum = super::pairing_sum();
        let pair = by_sum(Some(pairing), &[&pairing_sum], short(&ours), &[]);
        // the two go together: either changed by hand is the patches changed, either missing an update
        let both = match (cloud.state, pair.state) {
            (_, "changed") | ("changed", _) => Piece::new("changed", "", short(&ours)),
            ("none", "none") => Piece::new("none", "", short(&ours)),
            ("current", "current") => cloud,
            _ => Piece::new("update", if cloud.state == "update" { &cloud.installed } else { "" }, short(&ours)),
        };
        out.insert("patches", both);
    }
    // a Rust tool, as the dispatcher sees it by its own files (dispatcher 49), comes before what the Go proxy or the
    // shell triple-tap left beside it: its version is its own, never an update to theirs
    let rust = |key: &str| get(key).filter(|v| !matches!(*v, "" | "none"));
    if let Some(v) = rust("proxyrs") {
        out.insert("proxy", Piece::rust(RUST_PROXY, v));
    } else if let Some(sum) = get("installer") {
        let current: Vec<&str> = proxy::INSTALLERS.iter().map(|(_, s, _)| *s).collect();
        out.insert("proxy", by_sum(Some(sum), &current, proxy::VERSION, &[]));
    }
    if let Some(v) = rust("tripletaprs") {
        out.insert("tripletap", Piece::rust(RUST_TRIPLETAP, v));
    } else if let Some(v) = get("tripletap") {
        out.insert(
            "tripletap",
            match v {
                "none" | "" => Piece::new("none", "", tripletap::VERSION),
                v if v == tripletap::VERSION => Piece::new("current", v, tripletap::VERSION),
                // a dispatcher before 49 says only the version.txt: the shell triple-tap's versions start with a v
                // (its tags), rmTripletap writes its bare version
                v if !v.starts_with('v') && get("tripletaprs").is_none() => Piece::rust(RUST_TRIPLETAP, v),
                // a version is all the tablet says of it: any other one is the update to this server's
                v => Piece::new("update", v, tripletap::VERSION),
            },
        );
    }
    // from dispatcher 80 the link installs the Rust tools itself: the Go proxy and the shell triple-tap are the update
    // to them, an older Rust tool too, and one that wants its repair; a newer one is installed, never taken back
    if dispatcher >= super::RS_DISPATCHER {
        for (name, tool) in [("proxy", &rstools::PROXY), ("tripletap", &rstools::TRIPLETAP)] {
            if let Some(p) = out.get_mut(name) {
                *p = match (p.tool.is_empty(), p.state) {
                    (false, _) if p.repair || rstools::older(&p.installed, tool.version) => Piece { pinned: tool.version.into(), state: "update", ..p.clone() },
                    (false, _) => p.clone(),
                    (true, "none") => Piece::new("none", "", tool.version),
                    (true, "changed") => Piece::new("changed", "", tool.version),
                    (true, _) => Piece::new("update", &p.installed, tool.version),
                };
            }
        }
    }
    if let Some(sum) = get("rmobsidian") {
        out.insert("obsidian", by_sum(Some(sum), &[clients::RMOBSIDIAN_SHA256], short(clients::RMOBSIDIAN_REF), RMOBSIDIAN_OLDER));
    }
    // rmConverter: the program's sum against the pinned build's, either board's; any other is an update, since only
    // this server installs it
    // rmKeepAwake, by its own status line's version: unavailable where it has no build (rM1, rM2) or this server has no
    // pinned release yet and it is not there; an update only to a newer pin; its repair as the line says it
    if let Some(said) = get("keepawake") {
        let pin = keepawake::VERSION;
        let piece = match said {
            "nobuild" => Piece::new("unavailable", "", pin),
            "none" | "" if !keepawake::pinned() => Piece::new("unavailable", "", pin),
            "none" | "" => Piece::new("none", "", pin),
            v => {
                let (version, repair) = v.strip_suffix("+repair").map_or((v, false), |v| (v, true));
                let state = if keepawake::pinned() && keepawake::older(version, pin) { "update" } else { "current" };
                Piece { repair, ..Piece::new(state, version, if keepawake::pinned() { pin } else { version }) }
            }
        };
        out.insert("keepawake", piece);
    }
    // Tailscale: the link's own by its version, an update only to a newer pin, its repair where the hook that starts it
    // at boot is gone; one that Vellum installed runs from Vellum's folder, and the link's own replaces it
    if let Some(said) = get("tailscale") {
        let pin = tailscale::VERSION;
        let piece = match said {
            "nobuild" => Piece::new("unavailable", "", pin),
            "none" | "" => Piece::new("none", "", pin),
            "vellum" => Piece::new("changed", "Vellum's", pin),
            v => {
                let (version, repair) = v.strip_suffix("+repair").map_or((v, false), |v| (v, true));
                let state = if keepawake::older(version, pin) { "update" } else { "current" };
                Piece { repair, ..Piece::new(state, version, pin) }
            }
        };
        out.insert("tailscale", piece);
    }
    if let Some(sum) = get("converter") {
        let pin = super::converter::version();
        let ours = super::converter::program_sums();
        match sum {
            // a server run outside its image has nothing to offer a tablet without it
            "none" if !super::converter::available() => {}
            "none" => {
                out.insert("converter", Piece::new("none", "", pin));
            }
            s if ours.contains(&s) => {
                out.insert("converter", Piece::new("current", pin, pin));
            }
            // another build, such as the one an older server's image held: an update to this server's
            s => {
                out.insert("converter", Piece::new("update", short(s), pin));
            }
        }
    }
    if let Some(sum) = get("rmpaprika") {
        let version = crate::tablet::RMPAPRIKA_VERSION;
        out.insert(
            "paprika",
            match (sum, get("sidebar")) {
                // the sidebar entry alone opens the app on a tablet without AppLoad; its file is the release's own
                ("none", Some(s)) if s != "none" => Piece::new("current", version, version),
                (sum, _) => by_sum(Some(sum), &[clients::RMPAPRIKA_APP[0].1], version, &[]),
            },
        );
    }
    out
}

/// What a dispatcher older than 16 says, read into the names of `pieces`: triple-tap's version, the integrations'
/// main files and the proxy's installer.
pub fn from_older(tripletap: Option<&str>, clients: Option<&str>, installer: Option<&str>) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    if let Some(t) = tripletap {
        out.insert("tripletap".into(), t.to_string());
    }
    if let Some(mut sums) = clients.and_then(|c| c.trim().strip_prefix("homecloud-link clients")).map(str::split_whitespace) {
        for name in ["rmobsidian", "rmpaprika", "sidebar"] {
            if let Some(s) = sums.next() {
                out.insert(name.into(), s.to_string());
            }
        }
    }
    if let Some(s) = installer.and_then(|i| i.trim().strip_prefix("homecloud-link installed ")) {
        out.insert("installer".into(), s.to_string());
    }
    out
}

/// How many pieces wait for an update, or were changed on the tablet.
pub fn waiting(states: &BTreeMap<&'static str, Piece>) -> usize {
    states.values().filter(|p| p.waiting()).count()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    #[test]
    fn each_piece_is_not_installed_installed_an_update_or_changed() {
        let ours = crate::link::homecloud_sum();
        let pairing = crate::link::pairing_sum();
        let none = states(&said(&[("homecloud", "none"), ("pairing", "none"), ("installer", "none"), ("tripletap", "none"), ("rmobsidian", "none"), ("rmpaprika", "none"), ("sidebar", "none")]), CURRENT_DISPATCHER);
        for name in ["patches", "proxy", "tripletap", "obsidian", "paprika"] {
            assert_eq!(none[name].state, "none", "{name}");
        }
        assert_eq!(none["dispatcher"].state, "current");
        assert_eq!(waiting(&none), 0);

        let current = states(
            &said(&[("homecloud", &ours), ("pairing", &pairing), ("installer", proxy::INSTALLERS[0].1), ("tripletap", tripletap::VERSION), ("rmobsidian", clients::RMOBSIDIAN_SHA256), ("rmpaprika", clients::RMPAPRIKA_APP[0].1)]),
            CURRENT_DISPATCHER,
        );
        assert!(current.iter().filter(|(n, _)| !["proxy", "tripletap"].contains(n)).all(|(_, p)| p.state == "current" && p.installed == p.pinned), "{current:?}");
        // the Go proxy and the shell triple-tap are the update to the Rust tools
        assert_eq!(current["proxy"], Piece::new("update", proxy::VERSION, rstools::PROXY.version));
        assert_eq!(current["tripletap"], Piece::new("update", tripletap::VERSION, rstools::TRIPLETAP.version));
        assert_eq!(current["obsidian"].pinned, &clients::RMOBSIDIAN_REF[..8]);

        let older = states(&said(&[("homecloud", HOMECLOUD_OLDER[0]), ("pairing", &pairing), ("tripletap", "v1.0.0"), ("rmobsidian", RMOBSIDIAN_OLDER[0].0)]), CURRENT_DISPATCHER - 1);
        assert_eq!(older["patches"], Piece::new("update", &HOMECLOUD_OLDER[0][..8], &ours[..8]));
        assert_eq!(older["tripletap"], Piece::new("update", "v1.0.0", tripletap::VERSION));
        assert_eq!(older["obsidian"], Piece::new("update", "7e2981fb", &clients::RMOBSIDIAN_REF[..8]));
        assert_eq!(older["dispatcher"], Piece::new("update", &(CURRENT_DISPATCHER - 1).to_string(), &CURRENT_DISPATCHER.to_string()));
        assert_eq!(waiting(&older), 4);
        assert!(!older.contains_key("proxy") && !older.contains_key("paprika"), "what the tablet did not say is left out");

        let changed = states(&said(&[("homecloud", &ours), ("pairing", &"1".repeat(64)), ("installer", &"2".repeat(64)), ("rmobsidian", &"3".repeat(64)), ("rmpaprika", &"4".repeat(64))]), CURRENT_DISPATCHER);
        for name in ["patches", "proxy", "obsidian", "paprika"] {
            assert_eq!(changed[name].state, "changed", "{name}");
            assert!(changed[name].installed.is_empty());
        }
        // one patch missing beside the other is an update, not a change
        assert_eq!(states(&said(&[("homecloud", &ours), ("pairing", "none")]), CURRENT_DISPATCHER)["patches"].state, "update");
        // the sidebar entry alone is rmPaprika installed
        assert_eq!(states(&said(&[("rmpaprika", "none"), ("sidebar", &"5".repeat(64))]), CURRENT_DISPATCHER)["paprika"].state, "current");
    }

    #[test]
    fn a_rust_tool_is_installed_at_its_own_version_never_an_update_to_the_go_or_shell_one() {
        // a link that does not install them yet (dispatcher 77)
        const CURRENT_DISPATCHER: u32 = super::super::RS_DISPATCHER - 1;
        // the Rust tools beside what the Go installer and the shell triple-tap left: theirs is what is shown
        let st = states(&said(&[("installer", proxy::INSTALLERS[0].1), ("tripletap", "1.0.0"), ("proxyrs", "1.0.0"), ("tripletaprs", "1.0.0+repair")]), CURRENT_DISPATCHER);
        assert_eq!(st["proxy"], Piece { tool: RUST_PROXY, ..Piece::new("current", "1.0.0", "1.0.0") });
        assert_eq!(st["tripletap"], Piece { tool: RUST_TRIPLETAP, repair: true, ..Piece::new("current", "1.0.0", "1.0.0") });
        assert!(!st["proxy"].waiting() && !st["tripletap"].waiting(), "nothing to update");
        assert_eq!(rust_tool(&said(&[("proxyrs", "1.0.0")]), "proxy"), Some(RUST_PROXY));
        // the originals alone are read as before
        let st = states(&said(&[("installer", proxy::INSTALLERS[0].1), ("tripletap", tripletap::VERSION), ("proxyrs", "none"), ("tripletaprs", "none")]), CURRENT_DISPATCHER);
        assert_eq!((st["proxy"].state, st["proxy"].tool, st["tripletap"].state, st["tripletap"].tool), ("current", "", "current", ""));
        assert_eq!(rust_tool(&said(&[("installer", proxy::INSTALLERS[0].1), ("proxyrs", "none")]), "proxy"), None);
        // neither
        let st = states(&said(&[("installer", "none"), ("tripletap", "none"), ("proxyrs", "none"), ("tripletaprs", "none")]), CURRENT_DISPATCHER);
        assert_eq!((st["proxy"].state, st["tripletap"].state), ("none", "none"));
        // a dispatcher before 49 says only triple-tap's version.txt: a bare version is the Rust tool's
        let st = states(&said(&[("installer", proxy::INSTALLERS[0].1), ("tripletap", "1.0.0")]), 46);
        assert_eq!((st["tripletap"].state, st["tripletap"].tool, st["tripletap"].installed.as_str()), ("current", RUST_TRIPLETAP, "1.0.0"));
        let json = serde_json::to_value(&st["tripletap"]).unwrap();
        assert_eq!(json, serde_json::json!({ "state": "current", "installed": "1.0.0", "pinned": "1.0.0", "tool": RUST_TRIPLETAP }));
        assert!(serde_json::to_value(&st["proxy"]).unwrap().get("tool").is_none());
    }

    #[test]
    fn a_link_that_installs_the_rust_tools_offers_them_and_never_takes_one_back() {
        let v = rstools::PROXY.version;
        let st = states(&said(&[("installer", "none"), ("tripletap", "none"), ("proxyrs", "none"), ("tripletaprs", "none")]), CURRENT_DISPATCHER);
        assert_eq!((st["proxy"].clone(), st["tripletap"].pinned.as_str()), (Piece::new("none", "", v), rstools::TRIPLETAP.version));
        // the pinned one is installed, one that wants its repair is the update (Update runs its repair)
        let st = states(&said(&[("installer", "none"), ("proxyrs", v), ("tripletaprs", &format!("{v}+repair"))]), CURRENT_DISPATCHER);
        assert_eq!(st["proxy"], Piece { tool: RUST_PROXY, ..Piece::new("current", v, v) });
        assert_eq!(st["tripletap"], Piece { tool: RUST_TRIPLETAP, repair: true, ..Piece::new("update", v, v) });
        // an older one is the update, a newer one stays
        let st = states(&said(&[("proxyrs", "0.9.0"), ("tripletaprs", "9.1.0")]), CURRENT_DISPATCHER);
        assert_eq!(st["proxy"], Piece { tool: RUST_PROXY, ..Piece::new("update", "0.9.0", v) });
        assert_eq!(st["tripletap"], Piece { tool: RUST_TRIPLETAP, ..Piece::new("current", "9.1.0", "9.1.0") });
        // the originals are the update; one changed by hand stays changed (Reinstall asks first)
        let st = states(&said(&[("installer", &"2".repeat(64)), ("tripletap", "v1.0.0")]), CURRENT_DISPATCHER);
        assert_eq!((st["proxy"].state, st["tripletap"].clone()), ("changed", Piece::new("update", "v1.0.0", v)));
    }

    #[test]
    fn an_older_dispatcher_says_what_it_can() {
        let got = from_older(Some("v1.1.1"), Some("homecloud-link clients aa none bb\n"), Some("homecloud-link installed cc\n"));
        assert_eq!(got, said(&[("tripletap", "v1.1.1"), ("rmobsidian", "aa"), ("rmpaprika", "none"), ("sidebar", "bb"), ("installer", "cc")]));
        assert!(from_older(None, Some("something else"), None).is_empty());
    }

    #[test]
    fn the_known_older_pins_are_not_the_current_ones() {
        assert!(!HOMECLOUD_OLDER.contains(&crate::link::homecloud_sum().as_str()));
        assert!(!RMOBSIDIAN_OLDER.iter().any(|(s, _)| *s == clients::RMOBSIDIAN_SHA256));
    }
}
