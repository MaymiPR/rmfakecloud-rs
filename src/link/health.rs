//! Health check: one pass over a tablet, the same read as Check link (which also clears masks a killed run left
//! behind, once after a link replaced another takes the replaced links' key lines off under the tablet's lock, which
//! finishes a cut off trial or put back first, and keeps the link record), and what it found wrong in plain words, each with the one existing action that fixes it. It never runs that action:
//! the owner does, from the page.

use super::LinkError;
use crate::api::{Admin, S};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use serde_json::{json, Value};

pub fn routes() -> Router<S> {
    Router::new().route("/ui/api/tablets/{device}/health", post(health))
}

/// A problem: its id, what is wrong, why, and the one action that fixes it (by the action's id, with the words it
/// takes), or none.
fn problem(id: &str, title: impl Into<String>, cause: impl Into<String>, fix: Option<Value>) -> Value {
    json!({"id": id, "title": title.into(), "cause": cause.into(), "fix": fix})
}

fn act(action: &str, label: &str) -> Option<Value> {
    Some(json!({"action": action, "label": label}))
}

/// The extras the link installs: the piece's name in the read, its name for the owner, and the action that installs it.
const EXTRAS: &[(&str, &str, &str)] = &[
    ("tripletap", "Triple-tap", "install-tripletap"),
    ("obsidian", "rmObsidian", "install-obsidian"),
    ("paprika", "rmPaprika", "install-paprika"),
    ("converter", "rmConverter", "install-converter"),
];

/// What the read of a tablet (as the tablet's page has it) says is wrong. An empty list: all is well.
pub fn findings(link: &Value) -> Vec<Value> {
    let mut out = Vec::new();
    let pieces = &link["pieces"];
    let state = |name: &str| pieces[name]["state"].as_str().unwrap_or("none").to_string();
    // the link's own software first: the rest installs from it
    if link["current"] == false {
        out.push(problem("link-software", "The link software is older", "The tablet's copy of the link is older than this server's, so some actions wait for it.", act("relink", "Update the link")));
    }
    // the cloud connection: the patches, the proxy, and each client's settings
    match state("patches").as_str() {
        "changed" => out.push(problem("patches-changed", "The patches were changed on the tablet", "Their files are not the ones this server installed.", act("install-patches", "Reinstall patches"))),
        "update" => out.push(problem("patches-update", "The patches have an update", "This server has a newer version of the rmfakecloud-rs panel and pairing.", act("install-patches", "Reinstall patches"))),
        _ => {}
    }
    if link["tested"] == false && state("patches") != "none" {
        out.push(problem("software-untested", format!("The patches were not tested on {}", link["version"].as_str().unwrap_or("this software")), "The tablet runs software the patches were not checked on; they may not load.", None));
    }
    let proxy = &pieces["proxy"];
    // Reconnect runs rmfakecloud-proxy-rs's own repair or install, which also takes the Go proxy's place
    if proxy["repair"] == true {
        out.push(problem("proxy-repair", "The cloud proxy lost its system files", "A software update took them; Reconnect runs rmfakecloud-proxy-rs's own repair, which puts them back.", act("reapply", "Reconnect")));
    } else {
        let rust = proxy["tool"].as_str().is_some_and(|t| !t.is_empty());
        match state("proxy").as_str() {
            "changed" => out.push(problem("proxy-changed", "The cloud proxy was changed on the tablet", "Its installer is not the one this server delivers.", act("reapply", "Reconnect"))),
            "update" if rust => out.push(problem("proxy-update", "The cloud proxy has an update", "This server installs a newer rmfakecloud-proxy-rs.", act("reapply", "Reconnect"))),
            "update" => out.push(problem("proxy-update", "The cloud proxy has an update", "This server installs rmfakecloud-proxy-rs in place of the Go proxy.", act("reapply", "Reconnect"))),
            _ => {}
        }
    }
    if let Some(changed) = link["softwareChanged"].as_object() {
        let left: Vec<&str> = changed.get("left").and_then(Value::as_array).map(|l| l.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
        let to = changed.get("to").and_then(Value::as_str).unwrap_or("");
        // the proxy's installer restarts the interface and so loads the patches: it goes last
        let fix = if left.contains(&"patches") { act("install-patches", "Reinstall patches") } else { act("reapply", "Reconnect") };
        out.push(problem("software-changed", format!("Software changed to {to}"), "An update undoes the cloud connection: set it up again.", fix));
    }
    if let Some(configs) = link["configs"].as_object() {
        for (client, c) in configs {
            let name = match client.as_str() {
                "homecloud" => "The rmfakecloud-rs panel",
                "rmobsidian" => "rmObsidian",
                "rmpaprika" => "rmPaprika",
                _ => continue,
            };
            let cause = match c["state"].as_str() {
                Some("refused") => "Its token no longer works here.",
                Some("address") => "It calls another address than this server's.",
                Some("lately") => "It still sends an older token, which this server refuses.",
                _ => continue,
            };
            out.push(problem(&format!("config-{client}"), format!("{name} cannot reach this server"), cause, Some(json!({"action": "repair-config", "label": "Repair", "args": {"client": client}}))));
        }
    }
    // each extra the tablet has
    for (piece, name, action) in EXTRAS {
        // a Rust tool's update runs its own repair after a software update, or installs the pinned build
        if pieces[*piece]["repair"] == true {
            out.push(problem(&format!("{piece}-repair"), format!("{name} lost its system files"), "A software update took them; Update runs its own repair, which puts them back.", act(action, "Update")));
            continue;
        }
        match state(piece).as_str() {
            "changed" => out.push(problem(&format!("{piece}-changed"), format!("{name} was changed on the tablet"), "Its files are not the ones this server installed.", act(action, "Reinstall"))),
            "update" => out.push(problem(&format!("{piece}-update"), format!("{name} has an update"), "This server has a newer version.", act(action, "Update"))),
            _ => {}
        }
    }
    // the interface and the mods, as the read found them
    let sys = &link["system"];
    let word = |k: &str| sys[k].as_str().unwrap_or("");
    match word("mods") {
        "none" => out.push(problem("interface-stopped", "The interface is stopped", "The reMarkable UI does not run.", act("restart", "Restart"))),
        "no" if word("xovi") == "yes" => out.push(problem("mods-not-running", "The mods are not running", "The interface runs without xovi, so the mods and the patches are not loaded.", act("restart", "Restart"))),
        _ => {}
    }
    if word("qrr") == "yes" {
        if word("hashtab") != "yes" {
            out.push(problem("hashtable-missing", "The hash table is missing", "The patches find the interface's files through it.", act("rebuild-hashtable", "Rebuild")));
        } else if !word("hashtabos").is_empty() && !word("os").is_empty() && word("hashtabos") != word("os") {
            out.push(problem("hashtable-old", "The hash table is for other software", format!("It was built for {}; the tablet runs {}.", word("hashtabos"), word("os")), act("rebuild-hashtable", "Rebuild")));
        }
    }
    out
}

/// A read that did not reach the tablet, as one problem.
fn unreached(e: &LinkError) -> Value {
    match e {
        LinkError::NotLinked | LinkError::KeyRefused | LinkError::NotForced | LinkError::Outdated | LinkError::HostKeyChanged => problem("link", "The link needs Link again", e.to_string(), act("relink", "Link again")),
        _ => problem("unreachable", "The tablet does not answer", format!("{e}. Wake it, or check it is on the same network, then check again."), None),
    }
}

/// POST: one read-only pass over one of the caller's tablets and what it found wrong. It never runs a fix.
async fn health(State(app): State<S>, admin: Admin, Path(device): Path<String>) -> Response {
    if let Err(r) = super::api::own_device(&app, &admin, &device) {
        return r;
    }
    let checked = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    match app.links.check(&device).await {
        Ok(info) => Json(json!({"checkedAt": checked, "problems": findings(&super::api::info_of(&app, &device, &info))})).into_response(),
        Err(LinkError::Busy) => (StatusCode::CONFLICT, Json(json!({"error": LinkError::Busy.to_string()}))).into_response(),
        Err(e) => Json(json!({"checkedAt": checked, "problems": [unreached(&e)]})).into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(link: Value) -> Vec<String> {
        findings(&link).iter().map(|p| p["id"].as_str().unwrap().to_string()).collect()
    }

    #[test]
    fn a_sound_tablet_has_no_problems() {
        let link = json!({"current": true, "tested": true, "version": "3.22.0.64",
            "pieces": {"patches": {"state": "current"}, "proxy": {"state": "current"}, "tripletap": {"state": "none"}},
            "configs": {"homecloud": {"state": "ok"}}, "softwareChanged": null,
            "system": {"mods": "yes", "xovi": "yes", "qrr": "yes", "hashtab": "yes", "hashtabos": "3.22.0.64", "os": "3.22.0.64"}});
        assert!(findings(&link).is_empty(), "{:?}", findings(&link));
    }

    #[test]
    fn each_problem_names_the_one_action_that_fixes_it() {
        let link = json!({"current": false, "tested": false, "version": "3.24.0.1",
            "pieces": {"patches": {"state": "changed"}, "proxy": {"state": "update"}, "tripletap": {"state": "update"}, "obsidian": {"state": "changed"}, "paprika": {"state": "none"}},
            "configs": {"homecloud": {"state": "refused"}, "rmobsidian": {"state": "ok"}, "rmpaprika": {"state": "address"}},
            "softwareChanged": {"from": "3.22.0.64", "to": "3.24.0.1", "left": ["patches", "proxy"]},
            "system": {"mods": "no", "xovi": "yes", "qrr": "yes", "hashtab": "yes", "hashtabos": "3.22.0.64", "os": "3.24.0.1"}});
        let found = findings(&link);
        let fixes: Vec<(String, String)> = found.iter().map(|p| (p["id"].as_str().unwrap().into(), p["fix"]["action"].as_str().unwrap_or("-").into())).collect();
        let want: Vec<(String, String)> = [
            ("link-software", "relink"), ("patches-changed", "install-patches"), ("software-untested", "-"), ("proxy-update", "reapply"),
            ("software-changed", "install-patches"), ("config-homecloud", "repair-config"), ("config-rmpaprika", "repair-config"),
            ("tripletap-update", "install-tripletap"), ("obsidian-changed", "install-obsidian"), ("mods-not-running", "restart"), ("hashtable-old", "rebuild-hashtable"),
        ].iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
        assert_eq!(fixes, want);
        assert_eq!(found[5]["fix"]["args"]["client"], "homecloud");
        assert!(found.iter().all(|p| !p["title"].as_str().unwrap().is_empty() && !p["cause"].as_str().unwrap().is_empty()));
    }

    #[test]
    fn a_rust_tool_is_repaired_by_its_own_button_and_a_stopped_interface_is_restarted() {
        let link = json!({"current": true, "pieces": {"proxy": {"state": "update", "tool": "rmfakecloud-proxy-rs", "repair": true}, "tripletap": {"state": "update", "tool": "rmTripletap", "repair": true}},
            "system": {"mods": "none", "qrr": "yes", "hashtab": "no"}});
        assert_eq!(ids(link.clone()), ["proxy-repair", "tripletap-repair", "interface-stopped", "hashtable-missing"]);
        let found = findings(&link);
        assert_eq!((found[0]["fix"]["action"].as_str(), found[1]["fix"]["action"].as_str()), (Some("reapply"), Some("install-tripletap")));
        // the Go proxy's update is the Rust one
        let link = json!({"current": true, "pieces": {"proxy": {"state": "update", "installed": "v0.0.11", "pinned": "1.0.0"}}});
        assert!(findings(&link)[0]["cause"].as_str().unwrap().contains("in place of the Go proxy"));
    }

    #[test]
    fn a_tablet_not_reached_is_one_problem() {
        assert_eq!(unreached(&LinkError::Unreachable)["id"], "unreachable");
        assert_eq!(unreached(&LinkError::KeyRefused)["fix"]["action"], "relink");
    }
}
