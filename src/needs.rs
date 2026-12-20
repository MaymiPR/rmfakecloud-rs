//! Needs you: everything that waits for the signed-in person, across their tablets, their connections and, for an
//! administrator, the server, each with the one action that fixes it.
//!
//! It is built from what the server already holds: no tablet, vault or release page is asked on this route, so the
//! page can read it as often as it likes. An item's `fix` is either an `action` the page runs (named as its own route
//! names it, with the `args` that route needs) or an `href` to the page where the choice is made.

use axum::extract::State;
use axum::routing::get;
use axum::{Json, Router};
use serde_json::{json, Value};

use crate::api::{Web, S};

/// The most items one answer holds: a long list is not read, and its count still shows.
const MOST: usize = 100;

pub fn routes() -> Router<S> {
    Router::new().route("/ui/api/needs", get(needs))
}

async fn needs(State(app): State<S>, web: Web) -> Json<Vec<Value>> {
    Json(list(&app, &web.uid, web.admin))
}

/// The items for `uid`, the most pressing kinds first: what stops a tablet, then what waits for a choice, then the
/// server.
fn list(app: &S, uid: &str, admin: bool) -> Vec<Value> {
    let mut out = Vec::new();
    // a passcode reset asked on one of the account's tablets: it runs out on its own
    for r in app.passcodes.list_for_user(uid) {
        let who = if r.device_name.is_empty() { "A tablet".to_string() } else { r.device_name.clone() };
        out.push(json!({
            "id": format!("passcode:{}", r.request_id), "who": who, "kind": "passcode",
            "title": "Asks to reset its passcode", "why": "Asked on the tablet. Approve it, then set a new passcode there.",
            "fix": {"action": "passcode-approve", "label": "Approve", "args": {"request": r.request_id}},
            "tabletId": r.device_id,
        }));
    }
    // the tablet link is the administrator's: its states and actions are theirs alone
    if admin {
        out.extend(crate::link::api::tablet_needs(app, uid));
    }
    let (conflicts, waiting) = crate::obsidian::waits_for_owner(app, uid);
    if let Some(first) = conflicts.first() {
        let title = if conflicts.len() == 1 { "One note changed in both places".to_string() } else { format!("{} notes changed in both places", conflicts.len()) };
        out.push(json!({
            "id": "obsidian:conflicts", "who": "Obsidian", "kind": "conflict", "title": title,
            "why": format!("{}: choose which to keep.", note_name(first)),
            "fix": {"href": "/connections/obsidian", "label": "Choose"},
        }));
    }
    if waiting > 0 {
        out.push(json!({
            "id": "obsidian:removals", "who": "Obsidian", "kind": "removals",
            "title": if waiting == 1 { "One removal waits for your OK".to_string() } else { format!("{waiting} removals wait for your OK") },
            "why": "Many notes went at once. Nothing is removed until you look.",
            "fix": {"href": "/connections/obsidian", "label": "Look"},
        }));
    }
    if admin {
        out.extend(kept_problems(&app.cfg.data_dir, crate::kept::problems()));
        out.extend(loop_panics(crate::supervise::loops()));
        if let Some(version) = crate::updates::available_now() {
            out.push(json!({
                "id": "server:update", "who": "Server", "kind": "server", "title": format!("Version {version} is out"),
                "why": "Update it on the host when it suits you.", "fix": {"href": "/settings/server#updates", "label": "How"},
            }));
        }
    }
    out.truncate(MOST);
    out
}

/// The server's own files that were not read as they are (see [`crate::kept`]), newest first, named from the data
/// folder.
pub(crate) fn kept_problems(data: &std::path::Path, problems: Vec<crate::kept::Problem>) -> Vec<Value> {
    let short = |p: &str| std::path::Path::new(p).strip_prefix(data).map(|r| r.display().to_string()).unwrap_or_else(|_| p.to_string());
    problems
        .into_iter()
        .filter(|p| std::path::Path::new(&p.file).starts_with(data))
        .rev()
        .map(|p| {
            let file = short(&p.file);
            let why = match &p.aside {
                Some(aside) => format!("Kept as {} and started again empty ({}).", short(aside), p.error),
                None => format!("Left as it is and not used: {}.", p.error),
            };
            json!({
                "id": format!("server:kept:{file}"), "who": "Server", "kind": "server", "title": format!("{file} could not be read"),
                "why": why, "at": p.at, "fix": {"href": "/settings/server", "label": "Look"},
            })
        })
        .collect()
}

/// The background loops that stopped on a panic since the server started: each goes on by itself, and is listed so
/// that the error reaches someone.
pub(crate) fn loop_panics(loops: std::collections::BTreeMap<String, crate::supervise::Loop>) -> Vec<Value> {
    loops
        .into_iter()
        .filter_map(|(name, l)| {
            let (place, at) = l.last_panic?;
            let times = if l.panics == 1 { "once".to_string() } else { format!("{} times", l.panics) };
            Some(json!({
                "id": format!("server:loop:{name}"), "who": "Server", "kind": "server", "title": format!("The {name} work stopped on an error {times}"),
                "why": format!("It goes on by itself. Last at {at}, in {place}. The server log has the details."), "at": at,
                "fix": {"href": "/settings/server", "label": "Look"},
            }))
        })
        .collect()
}

/// A note's name as the page shows it: its file name without the folders and the `.md`.
fn note_name(path: &str) -> &str {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.strip_suffix(".md").unwrap_or(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app() -> (tempfile::TempDir, S) {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = crate::config::Config::for_tests();
        cfg.data_dir = dir.path().to_path_buf();
        let app = crate::api::App::new(std::sync::Arc::new(cfg)).unwrap();
        for id in ["alice", "bob"] {
            app.st.update_user(&crate::user::User::new(id, "CHANGE_ME").unwrap()).unwrap();
        }
        (dir, app)
    }

    /// A kept file moved aside or refused shows as the server's, named from the data folder, newest first.
    #[test]
    fn a_kept_file_that_was_not_read_needs_the_administrator() {
        let data = std::path::Path::new("/data");
        let problems = vec![
            crate::kept::Problem { file: "/data/queue.json".into(), aside: Some("/data/queue.json.broken-20261220T100000Z".into()), error: "cut short at line 3, column 1".into(), at: "2026-12-20T10:00:00Z".into() },
            crate::kept::Problem { file: "/data/mods/settings.json".into(), aside: None, error: "Permission denied".into(), at: "2026-12-20T10:01:00Z".into() },
        ];
        let items = kept_problems(data, problems);
        assert_eq!(items.len(), 2);
        assert_eq!((items[0]["title"].as_str(), items[0]["kind"].as_str()), (Some("mods/settings.json could not be read"), Some("server")));
        assert_eq!(items[0]["why"], "Left as it is and not used: Permission denied.");
        assert_eq!(items[1]["why"], "Kept as queue.json.broken-20261220T100000Z and started again empty (cut short at line 3, column 1).");
    }

    /// A loop that panicked is listed with how often and where, never its words; one that never did is not.
    #[test]
    fn a_background_loop_that_panicked_needs_the_administrator() {
        let mut loops = std::collections::BTreeMap::new();
        loops.insert("queue".to_string(), crate::supervise::Loop { last_pass: Some("2026-12-20T10:00:00Z".into()), ..Default::default() });
        loops.insert("search".to_string(), crate::supervise::Loop { panics: 2, last_panic: Some(("src/search.rs:120".into(), "2026-12-20T10:05:00Z".into())), ..Default::default() });
        let items = loop_panics(loops);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0]["title"], "The search work stopped on an error 2 times");
        assert_eq!(items[0]["why"], "It goes on by itself. Last at 2026-12-20T10:05:00Z, in src/search.rs:120. The server log has the details.");
    }

    /// With nothing waiting the list is empty; a passcode reset asked on a tablet is its owner's alone, with the
    /// action that approves it.
    #[test]
    fn a_passcode_reset_needs_its_owner_only() {
        let (_dir, app) = app();
        assert_eq!(list(&app, "alice", false), Vec::<Value>::new());
        let now = chrono::Utc::now();
        let reset = crate::state::PasscodeReset { device_id: "tablet1".into(), device_name: "Paper Pro Move".into(), request_id: "req-1".into(), created: now, expires: now + chrono::Duration::minutes(10), approved: false };
        app.passcodes.create("alice", reset).unwrap();
        let mine = list(&app, "alice", false);
        assert_eq!(mine.len(), 1, "{mine:?}");
        assert_eq!(mine[0]["kind"], "passcode");
        assert_eq!(mine[0]["who"], "Paper Pro Move");
        assert_eq!(mine[0]["tabletId"], "tablet1");
        assert_eq!(mine[0]["fix"], json!({"action": "passcode-approve", "label": "Approve", "args": {"request": "req-1"}}));
        assert_eq!(list(&app, "bob", false), Vec::<Value>::new(), "another account sees nothing of it");
        assert_eq!(list(&app, "bob", true), Vec::<Value>::new(), "nor does an administrator of another account");
    }

    /// A linked tablet's states: software changed, an extra with an old key, a failed backup, and a tablet whose
    /// address another device answers. Each is its owner's, an administrator's, with its fix; none asks the tablet.
    #[test]
    fn a_linked_tablet_s_needs_come_from_what_the_server_holds() {
        let (dir, app) = app();
        app.db.device_paired("alice", "tablet1", "reMarkable").unwrap();
        std::fs::create_dir_all(dir.path().join("tablets/tablet1")).unwrap();
        let mut link = crate::link::LinkInfo { linked: true, address: "192.0.2.10".into(), version: "3.29.1.0".into(), software_from: "3.28.0.0".into(), dispatcher: crate::link::CURRENT_DISPATCHER, ..Default::default() };
        // the patches and the proxy were installed before the update: both wait to be set up again
        link.installed = [("homecloud", crate::link::homecloud_sum()), ("pairing", crate::link::pairing_sum()), ("installer", crate::link::proxy::INSTALLERS[0].1.to_string())].into_iter().map(|(k, v)| (k.to_string(), v)).collect();
        link.configs.insert("rmpaprika".into(), crate::link::ClientConfig { sum: "old".into(), url: "https://example.com/paprika".into() });
        app.links.save("tablet1", &link).unwrap();
        let kinds = |l: &[Value]| l.iter().map(|n| n["kind"].as_str().unwrap().to_string()).collect::<Vec<_>>();
        assert!(list(&app, "alice", false).is_empty(), "a person who is not an administrator has no link actions");
        let mine = list(&app, "alice", true);
        assert_eq!(kinds(&mine), ["software", "repair"], "{mine:?}");
        assert_eq!(mine[0]["fix"]["action"], "reapply");
        assert_eq!(mine[0]["who"], "reMarkable");
        assert!(mine[0]["why"].as_str().unwrap().contains("3.29.1.0"));
        assert_eq!(mine[1]["fix"], json!({"action": "repair-config", "label": "Repair", "args": {"client": "rmpaprika"}}));
        assert!(list(&app, "bob", true).is_empty(), "another administrator sees nothing of alice's tablet");
        // a backup that failed: alice's, not another account's job on the same tablet
        app.links.fake_failed_backup("tablet1", &app.db.account_key("bob").unwrap(), "The tablet went to sleep.");
        assert_eq!(kinds(&list(&app, "alice", true)), ["software", "repair"], "bob's backup is not alice's");
        app.links.fake_failed_backup("tablet1", &app.db.account_key("alice").unwrap(), "The tablet went to sleep.");
        let mine = list(&app, "alice", true);
        assert_eq!(kinds(&mine), ["software", "repair", "backup"]);
        assert_eq!(mine[2]["fix"], json!({"action": "backup", "label": "Back up now"}));
        assert_eq!(mine[2]["why"], "The tablet went to sleep. Your backups before it are kept.");
        // an older dispatcher has no repair: the fix is the tablet's page
        link.dispatcher = 1;
        app.links.save("tablet1", &link).unwrap();
        assert_eq!(list(&app, "alice", true)[1]["fix"]["href"], "/tablet/tablet1");
        // a tablet not linked has none of these
        link.linked = false;
        app.links.save("tablet1", &link).unwrap();
        assert!(list(&app, "alice", true).is_empty());
    }

    #[test]
    fn a_note_is_named_without_its_folders() {
        assert_eq!(note_name("Work/Plans/Weekly plan.md"), "Weekly plan");
        assert_eq!(note_name("Inbox.md"), "Inbox");
    }
}
