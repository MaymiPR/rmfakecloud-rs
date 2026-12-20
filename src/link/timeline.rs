//! A tablet's timeline: what happened to it, each with its plain cause, recorded by the server as it does or sees it
//! (an action of the link, a backup or a put back, a restart into another slot, a software change found by a read, a
//! link or an unlink, a sync). Kept per tablet as `tablets/.timeline/<device>.jsonl`, one event a line, for 90 days
//! and at most [`MOST`] events; the newest are kept. Syncs close together are one event.

use super::{valid_device, LinkError, Links};
use crate::api::{Admin, S};
use axum::extract::{Path, Query, State};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::Mutex;

pub fn routes() -> Router<S> {
    Router::new().route("/ui/api/tablets/{device}/events", get(events))
}

/// The most events kept for a tablet, and how long.
pub const MOST: usize = 1000;
pub const DAYS: i64 = 90;
/// Syncs this close to the last one are counted into it.
const SYNC_TOGETHER: i64 = 30 * 60;

/// One event, as the page shows it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Event {
    pub at: String,
    /// sync, backup, putBack, restart, reboot, install, update, remove, software, link, unlink, forget, error
    pub kind: String,
    pub title: String,
    /// Why, in plain words.
    pub cause: String,
    /// ok, warn or bad
    pub mood: String,
    /// What it is about: `{ type, id }`.
    #[serde(default, skip_serializing_if = "Option::is_none", rename = "ref")]
    pub about: Option<About>,
    /// The documents a sync counted, kept to add the next ones to.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub count: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct About {
    #[serde(rename = "type")]
    pub kind: String,
    pub id: String,
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

/// One writer at a time for every tablet's timeline: an event is small and rare, a sync's the most often.
static WRITING: Mutex<()> = Mutex::new(());

impl Event {
    pub fn new(kind: &str, title: impl Into<String>, cause: impl Into<String>, mood: &str) -> Event {
        Event { at: Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true), kind: kind.into(), title: title.into(), cause: cause.into(), mood: mood.into(), about: None, count: 0 }
    }

    fn about(mut self, kind: &str, id: &str) -> Event {
        self.about = Some(About { kind: kind.into(), id: id.into() });
        self
    }
}

/// An action of the link as an event: its kind, what it did, and why or what came of it.
pub fn of_action(action: &str, result: &Result<serde_json::Value, LinkError>) -> Option<Event> {
    let (kind, done, doing, cause) = match action {
        "install-patches" => ("install", "Patches installed", "Installing the patches", "You installed the cloud patches. They load when the interface restarts."),
        "restart" => ("restart", "Interface restarted", "Restarting the interface", "You restarted it from this page."),
        "pair" => ("link", "Paired with this server", "Pairing", "You paired the tablet; the interface restarted with the cloud proxy and the patches."),
        "reapply" => ("install", "Cloud connection set up again", "Re-applying the cloud connection", "You re-applied the cloud proxy; it restarted the interface when its settings changed."),
        "install-tripletap" => ("install", "Triple-tap installed", "Installing triple-tap", "You installed it; it works at once, the interface kept running."),
        "remove-tripletap" => ("remove", "Triple-tap removed", "Removing triple-tap", "You removed it; the interface kept running."),
        "install-obsidian" => ("install", "rmObsidian installed", "Installing rmObsidian", "You installed it, with a new token for it."),
        "install-paprika" => ("install", "rmPaprika installed", "Installing rmPaprika", "You installed it, with a new token for it."),
        "updates-off" => ("update", "Automatic updates off", "Turning automatic updates off", "You turned them off; the tablet updates only when you say."),
        "updates-on" => ("update", "Automatic updates on", "Turning automatic updates on", "You turned them on again."),
        "repair-config" => ("install", "A client's settings written again", "Writing a client's settings", "You repaired it, with a new token; the interface restarted to load it."),
        "install-converter" => ("install", "rm-convert installed", "Installing rm-convert", "You installed it; the interface restarted to start it."),
        "remove-converter" => ("remove", "rm-convert removed", "Removing rm-convert", "You removed it; the interface restarted without it."),
        "stock-start" => ("restart", "Interface started without the mods", "Starting without the mods", "You stopped the mods until the next restart."),
        "rebuild-hashtable" => ("install", "Hash table rebuilt", "Rebuilding the hash table", "You rebuilt it, so the patches find the interface's files."),
        "sleep-screen" => ("update", "Sleep screen set", "Setting the sleep screen", "You chose a picture; the interface restarted to show it."),
        "sleep-screen-reset" => ("update", "Sleep screen reset", "Resetting the sleep screen", "You put reMarkable's picture back."),
        "vellum-reenable" => ("install", "Mods turned on again", "Turning the mods on again", "You turned them on again after a software update."),
        "vellum-uninstall" => ("remove", "Vellum removed", "Removing Vellum", "You removed it; the programs of the packages it installed went with it."),
        "vellum-install" => ("install", "Vellum installed", "Installing Vellum", "You set up mods; Vellum installed with its own installer."),
        "install-tailscale" => ("install", "Tailscale installed", "Installing Tailscale", "You installed this server's Tailscale, on the sign-in the tablet had."),
        "remove-tailscale" => ("remove", "Tailscale removed", "Removing Tailscale", "You removed it; the tablet left the tailnet, and its sign-in stays."),
        "vellum-uninstall-all" => ("remove", "Vellum and its mods removed", "Removing Vellum and its mods", "You removed them."),
        "unpair" => ("unlink", "Unpaired", "Unpairing", "You unpaired the tablet; it shows itself as not paired."),
        _ => return None,
    };
    Some(match result {
        Ok(v) if v["crashedOnExit"] == true => Event::new(kind, done, format!("{cause} The interface crashed on its way out and was started again."), "warn"),
        Ok(_) => Event::new(kind, done, cause, "ok"),
        // another action held the tablet: nothing happened
        Err(LinkError::Busy) => return None,
        Err(e) => Event::new("error", format!("{doing} did not work"), e.to_string(), "bad"),
    })
}

/// A Vellum action on one or more mods as an event.
pub fn of_mods(action: &str, names: &str, result: &Result<super::Output, LinkError>) -> Option<Event> {
    let (kind, done, doing) = match action {
        "vellum-add" => ("install", "installed", "Installing"),
        "vellum-del" => ("remove", "removed", "Removing"),
        "vellum-upgrade" => ("update", "updated", "Updating"),
        _ => return None,
    };
    let named = if names == "all" { "Every mod".to_string() } else { names.replace(',', ", ") };
    Some(match result {
        // held back by the tablet's start guard: nothing happened yet
        Ok(o) if crate::mods::tablet::held_back(o).is_some() => return None,
        Ok(o) => match crate::mods::tablet::outcome(o) {
            Ok((0, ..)) => Event::new(kind, format!("{named} {done}"), "You chose it in Mods; the interface restarted to load it.", "ok").about("mod", names),
            Ok((code, ..)) => Event::new("error", format!("{doing} {named} did not work"), format!("Vellum ended with code {code}; what it changed was taken back where it could be."), "bad").about("mod", names),
            Err(why) => Event::new("error", format!("{doing} {named} did not work"), why, "bad").about("mod", names),
        },
        Err(LinkError::Busy) => return None,
        Err(e) => Event::new("error", format!("{doing} {named} did not work"), e.to_string(), "bad").about("mod", names),
    })
}

/// The documents a new root has that the root before did not have as they are: new or changed.
pub fn changed(st: &crate::storage::Storage, uid: &str, before: &str, after: &str) -> u64 {
    let Ok(after) = st.root_rows(uid, after) else { return 0 };
    let before: std::collections::HashSet<(String, String)> = st.root_rows(uid, before).map(|r| r.into_iter().collect()).unwrap_or_default();
    after.into_iter().filter(|r| !before.contains(r)).count() as u64
}

/// The most characters an event's title and cause keep: what an action or the tablet said is cut there.
const LONGEST: usize = 300;

/// An event with its title and cause cut to [`LONGEST`] characters.
fn capped(event: &Event) -> Event {
    let cut = |t: &str| if t.chars().count() > LONGEST { format!("{}…", t.chars().take(LONGEST).collect::<String>()) } else { t.to_string() };
    Event { title: cut(&event.title), cause: cut(&event.cause), ..event.clone() }
}

impl Links {
    pub(crate) fn timeline_file(&self, device: &str) -> PathBuf {
        self.dir.join(".timeline").join(format!("{device}.jsonl"))
    }

    /// The tablet's newest [`MOST`] events, oldest first, the ones older than 90 days left out.
    pub fn timeline(&self, device: &str) -> Vec<Event> {
        let since = Utc::now() - chrono::Duration::days(DAYS);
        let mut events: Vec<Event> = std::fs::read_to_string(self.timeline_file(device))
            .unwrap_or_default()
            .lines()
            .filter_map(|l| serde_json::from_str::<Event>(l).ok())
            .filter(|e| DateTime::parse_from_rfc3339(&e.at).is_ok_and(|t| t >= since))
            .collect();
        events.drain(..events.len().saturating_sub(MOST));
        events
    }

    /// Writes the events again, the newest [`MOST`] of them: when the file has grown past a fifth more.
    fn timeline_write(&self, device: &str, events: &[Event]) {
        let start = events.len().saturating_sub(MOST);
        let text: String = events[start..].iter().filter_map(|e| serde_json::to_string(e).ok()).map(|l| l + "\n").collect();
        let file = self.timeline_file(device);
        let written = file.parent().map_or(Ok(()), std::fs::create_dir_all).map_err(anyhow::Error::from).and_then(|()| crate::storage::write_atomic(&file, text.as_bytes()));
        if let Err(e) = written {
            tracing::warn!("tablet link: device {device}: its timeline was not kept: {e}");
        }
    }

    /// Adds an event at the end, in place of the last line when `replace` (a sync counted into the one before).
    fn timeline_add(&self, device: &str, event: &Event, replace: bool) {
        use std::io::Write;
        let file = self.timeline_file(device);
        let added = (|| -> std::io::Result<usize> {
            std::fs::create_dir_all(file.parent().unwrap_or(&self.dir))?;
            let text = std::fs::read(&file).unwrap_or_default();
            let mut keep = text.len();
            if replace {
                // the last line starts after the newline before the file's last one
                keep = text[..text.len().saturating_sub(1)].iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1);
            }
            let mut f = std::fs::OpenOptions::new().create(true).write(true).truncate(false).open(&file)?;
            f.set_len(keep as u64)?;
            let mut line = serde_json::to_vec(&capped(event)).map_err(std::io::Error::other)?;
            line.push(b'\n');
            std::io::Seek::seek(&mut f, std::io::SeekFrom::End(0))?;
            f.write_all(&line)?;
            Ok(text[..keep].iter().filter(|b| **b == b'\n').count() + 1)
        })();
        match added {
            Ok(lines) if lines > MOST + MOST / 5 => self.timeline_write(device, &self.timeline(device)),
            Ok(_) => {}
            Err(e) => tracing::warn!("tablet link: device {device}: an event of its timeline was not kept: {e}"),
        }
    }

    /// Records an event of a tablet this server links. Never fails what it records.
    pub fn note(&self, device: &str, event: Event) {
        if !valid_device(device) || self.info(device).is_none() {
            return;
        }
        let _w = WRITING.lock().unwrap_or_else(|p| p.into_inner());
        self.timeline_add(device, &event, false);
    }

    /// A sync of the documents `changed` counts, read only for a tablet this server links: counted into the last event
    /// when that was a sync in the last 30 minutes.
    pub fn note_sync(&self, device: &str, changed: impl FnOnce() -> u64) {
        if !valid_device(device) || self.info(device).is_none() {
            return;
        }
        let changed = changed();
        let _w = WRITING.lock().unwrap_or_else(|p| p.into_inner());
        let now = Utc::now();
        let last = self.timeline(device).pop();
        let recent = last.filter(|e| e.kind == "sync" && DateTime::parse_from_rfc3339(&e.at).is_ok_and(|t| (now - t.with_timezone(&Utc)).num_seconds() < SYNC_TOGETHER));
        let count = recent.as_ref().map_or(0, |e| e.count) + changed;
        let title = match count {
            0 => "Synced".to_string(),
            1 => "Synced 1 document".to_string(),
            n => format!("Synced {n} documents"),
        };
        let mut event = Event::new("sync", title, "The tablet sent its changes, and the server keeps them.", "ok");
        event.count = count;
        self.timeline_add(device, &event, recent.is_some());
    }

    /// A read found the tablet on `now` after `before`.
    pub fn note_software(&self, device: &str, before: &str, now: &str) {
        if !before.is_empty() && !now.is_empty() && before != now {
            self.note(device, Event::new("software", format!("Software changed to {now}"), format!("It ran {before} before: a software update, or a switch to the other slot."), "warn").about("software", now));
        }
    }

    /// A backup or a put back ended.
    pub fn note_job(&self, device: &str, kind: &str, ended: &Result<String, LinkError>) {
        let (k, done, doing) = if kind == "restore" { ("putBack", "Put back", "Putting back") } else { ("backup", "Backed up", "Backing up") };
        let event = match ended {
            Ok(said) => Event::new(k, done, if said.is_empty() || said == "done" { "You started it from Backups.".to_string() } else { format!("You started it from Backups: {said}.") }, "ok"),
            Err(e) => Event::new("error", format!("{doing} did not work"), e.to_string(), "bad"),
        };
        self.note(device, event);
    }
}

#[derive(Deserialize)]
struct Page {
    before: Option<String>,
    limit: Option<usize>,
}

/// GET: one of the caller's tablets' events, newest first; `before` an RFC 3339 time, `limit` at most 200 (50).
async fn events(State(app): State<S>, admin: Admin, Path(device): Path<String>, Query(page): Query<Page>) -> Response {
    if let Err(r) = super::api::own_device(&app, &admin, &device) {
        return r;
    }
    let before = page.before.as_deref().and_then(|b| DateTime::parse_from_rfc3339(b).ok());
    let limit = page.limit.unwrap_or(50).clamp(1, 200);
    let list: Vec<Event> = app
        .links
        .timeline(&device)
        .into_iter()
        .rev()
        .filter(|e| before.is_none_or(|b| DateTime::parse_from_rfc3339(&e.at).is_ok_and(|t| t < b)))
        .take(limit)
        .collect();
    Json(list).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::link::LinkInfo;

    const DEVICE: &str = "00000000-0000-4000-8000-000000000001";

    fn linked() -> (tempfile::TempDir, Links) {
        let data = tempfile::tempdir().unwrap();
        let links = Links::new(data.path());
        std::fs::create_dir_all(links.folder(DEVICE)).unwrap();
        links.save(DEVICE, &LinkInfo { linked: true, ..LinkInfo::default() }).unwrap();
        (data, links)
    }

    #[test]
    fn an_action_is_said_with_its_cause_and_a_failure_with_why() {
        let ok = of_action("reapply", &Ok(serde_json::json!({}))).unwrap();
        assert_eq!((ok.kind.as_str(), ok.title.as_str(), ok.mood.as_str()), ("install", "Cloud connection set up again", "ok"));
        assert!(ok.cause.contains("restarted the interface"));
        let crashed = of_action("restart", &Ok(serde_json::json!({"crashedOnExit": true}))).unwrap();
        assert_eq!(crashed.mood, "warn");
        let failed = of_action("install-patches", &Err(LinkError::Failed("no room".into()))).unwrap();
        assert_eq!((failed.kind.as_str(), failed.title.as_str(), failed.mood.as_str()), ("error", "Installing the patches did not work", "bad"));
        assert!(failed.cause.contains("no room"));
        // another action held the tablet, or an action that reads only: nothing to say
        assert!(of_action("restart", &Err(LinkError::Busy)).is_none() && of_action("fetch-templates", &Ok(serde_json::json!({}))).is_none());
    }

    #[test]
    fn a_mod_is_said_by_name_and_a_held_back_one_not_at_all() {
        let out = |code: u32, stdout: &str, stderr: &str| super::super::Output { code: Some(code), data: Vec::new(), stdout: stdout.into(), stderr: stderr.into() };
        let done = of_mods("vellum-add", "bookmarks", &Ok(out(0, "homecloud-link vellum vellum-add bookmarks code=0 ui=running back=none\n", ""))).unwrap();
        assert_eq!((done.title.as_str(), done.about.as_ref().map(|a| a.id.as_str())), ("bookmarks installed", Some("bookmarks")));
        let many = of_mods("vellum-del", "a,b", &Ok(out(0, "homecloud-link vellum vellum-del a,b code=0 ui=running back=none\n", ""))).unwrap();
        assert_eq!((many.kind.as_str(), many.title.as_str()), ("remove", "a, b removed"));
        let failed = of_mods("vellum-upgrade", "x", &Ok(out(0, "homecloud-link vellum vellum-upgrade x code=7 ui=running back=taken\n", ""))).unwrap();
        assert_eq!((failed.kind.as_str(), failed.mood.as_str()), ("error", "bad"));
        let held = out(4, "homecloud-link starts count=2 clear-in=100\n", "homecloud-link: the interface was started 2 times in the last 10 minutes; try again later");
        assert!(of_mods("vellum-add", "x", &Ok(held)).is_none());
        assert!(of_mods("vellum-state", "", &Ok(out(0, "", ""))).is_none());
    }

    #[test]
    fn the_timeline_keeps_the_newest_of_a_linked_tablet_and_counts_syncs_together() {
        let (_data, links) = linked();
        // a tablet this server does not link has no timeline
        links.note("00000000-0000-4000-8000-000000000002", Event::new("restart", "x", "y", "ok"));
        assert!(links.timeline("00000000-0000-4000-8000-000000000002").is_empty());
        links.note_sync(DEVICE, || 2);
        links.note_sync(DEVICE, || 3);
        let t = links.timeline(DEVICE);
        assert_eq!((t.len(), t[0].title.as_str(), t[0].count), (1, "Synced 5 documents", 5));
        // a sync after another event is its own
        links.note_software(DEVICE, "3.22.0.64", "3.23.0.1");
        links.note_software(DEVICE, "3.23.0.1", "3.23.0.1");
        links.note_sync(DEVICE, || 1);
        let t = links.timeline(DEVICE);
        assert_eq!(t.iter().map(|e| e.title.as_str()).collect::<Vec<_>>(), ["Synced 5 documents", "Software changed to 3.23.0.1", "Synced 1 document"]);
        // older than 90 days: gone
        let mut old = Event::new("backup", "Backed up", "x", "ok");
        old.at = (Utc::now() - chrono::Duration::days(DAYS + 1)).to_rfc3339();
        links.note(DEVICE, old);
        assert_eq!(links.timeline(DEVICE).len(), 3);
        // at most MOST, the newest kept
        for i in 0..MOST + 5 {
            links.note(DEVICE, Event::new("restart", format!("r{i}"), "x", "ok"));
        }
        let t = links.timeline(DEVICE);
        assert_eq!((t.len(), t.last().unwrap().title.clone()), (MOST, format!("r{}", MOST + 4)));
    }

    #[test]
    fn a_long_title_or_cause_is_cut_and_forget_takes_the_timeline_away() {
        let (_data, links) = linked();
        links.note(DEVICE, Event::new("error", "t".repeat(LONGEST + 50), "c".repeat(5000), "bad"));
        let e = links.timeline(DEVICE).pop().unwrap();
        assert_eq!((e.title.chars().count(), e.cause.chars().count()), (LONGEST + 1, LONGEST + 1));
        assert!(e.cause.ends_with('…'));
        // Forget takes the link and its timeline; Unlink keeps the timeline, as the tablet's record
        assert!(links.timeline_file(DEVICE).is_file());
        links.forget(DEVICE);
        assert!(!links.timeline_file(DEVICE).exists() && links.timeline(DEVICE).is_empty());
    }
}
