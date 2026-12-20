//! What the integration remembers (per user, in the data folder), the settings it follows (the rmObsidian plugin's
//! settings file in the vault, which this server's web ui writes too), and the status it reports back (the
//! plugin's status file).
//!
//! The state has rmObsidian's shape, so a state file of the rmObsidian Server can be brought over as it is.

pub use crate::notes::{Notebook, Notes, PageState, Record, Shelf};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

pub const IMPORT_DIR: &str = "reMarkable";
pub const SETTINGS_FILE: &str = "reMarkable/rmObsidian settings.json";
pub const STATUS_FILE: &str = "reMarkable/rmObsidian status.json";
/// When the settings file was there under two spellings as two files (a vault whose names keep their case) and they
/// differed, the one that lost (the older) is kept here once.
pub const SETTINGS_KEPT: &str = "reMarkable/rmObsidian settings.json.bak";
/// The plugin's requests, one file each, `<id>.json`: the plugin writes them, the server alone deletes them once
/// done. The settings file's `requests` list, the older way, is still read.
pub const REQUESTS_DIR: &str = "reMarkable/rmObsidian requests";
/// How long a done request's id stays in the status file's `done`; a request file older than this is not run.
pub const DONE_DAYS: f64 = 30.0;
/// The most done ids kept, the newest: the account's own devices could otherwise grow the list without end.
pub const MOST_DONE: usize = 2000;
pub const TOP_LEVEL: &str = "(top level)";
pub const TRASH_DAYS: f64 = 30.0;

pub fn now() -> f64 {
    chrono::Utc::now().timestamp_millis() as f64 / 1000.0
}

pub fn sha1_hex(data: &[u8]) -> String {
    use sha1::{Digest, Sha1};
    hex::encode(Sha1::digest(data))
}

// ------------------------------------------------------------------ settings

#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    pub id: String,
    pub typ: String,
    pub target: Option<String>,
    pub kind: Option<String>,
    pub to: Option<String>,
    /// When the plugin asked, in seconds; only a request file has it.
    pub at: Option<f64>,
}

/// The requests that are a switch: of several waiting, the newest by `at` stands and the others are done unrun.
pub const SWITCHES: [&str; 2] = ["importFiles", "keepHandwriting"];

/// The request in the file `name` (in [`REQUESTS_DIR`]) holding `text`; why not, in words that never quote the file.
/// Taken only when the name is `<id>.json`, the id is 1 to 32 of `a-z0-9`, and the `id` inside is the same.
pub fn request_file(name: &str, text: &str) -> Result<Request, String> {
    let id = name.strip_suffix(".json").filter(|id| (1..=32).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit()));
    let Some(id) = id else { return Err("its name is not <id>.json with an id of a-z and 0-9".into()) };
    let Ok(v) = serde_json::from_str::<Value>(text) else { return Err("it is not JSON".into()) };
    if v.get("id").and_then(|x| x.as_str()) != Some(id) {
        return Err("the id inside is not its name".into());
    }
    let Some(typ) = v.get("type").and_then(|x| x.as_str()) else { return Err("it has no type".into()) };
    let txt = |k: &str| v.get(k).and_then(|x| x.as_str()).map(String::from);
    // the plugin's clock: milliseconds since 1970, or an RFC 3339 time
    let at = match v.get("at") {
        Some(Value::Number(n)) => n.as_f64().map(|t| if t > 1e11 { t / 1000.0 } else { t }),
        Some(Value::String(s)) => chrono::DateTime::parse_from_rfc3339(s).ok().map(|t| t.timestamp_millis() as f64 / 1000.0),
        _ => None,
    };
    Ok(Request { id: id.to_string(), typ: typ.to_string(), target: txt("target"), kind: txt("kind"), to: txt("to"), at })
}

/// The plugin's settings, with rmObsidian's defaults for whatever a file leaves out.
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub paused: bool,
    /// vault folder -> on/off, only folders chosen by hand ("" is the top level)
    pub send: BTreeMap<String, bool>,
    /// reMarkable folder -> on/off, likewise
    pub import: BTreeMap<String, bool>,
    pub text_size: String,
    pub write_back: bool,
    pub page_images: bool,
    pub bring_back: bool,
    /// ask, join, remarkable or obsidian
    pub conflicts: String,
    /// keep, restore or delete
    pub copy_deleted: String,
    /// trash or permanent
    pub removal: String,
    pub agreed: bool,
    pub requests: Vec<Request>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            paused: false,
            send: BTreeMap::new(),
            import: BTreeMap::new(),
            text_size: "medium".into(),
            write_back: true,
            page_images: true,
            bring_back: true,
            conflicts: "ask".into(),
            copy_deleted: "keep".into(),
            removal: "trash".into(),
            agreed: false,
            requests: Vec::new(),
        }
    }
}

impl Settings {
    /// Reads a settings file: unknown keys are ignored and missing ones take their default, so an older or newer
    /// plugin does no harm.
    pub fn from_json(data: &Value) -> Settings {
        let mut s = Settings { paused: data.get("paused") == Some(&Value::Bool(true)), ..Default::default() };
        for (kind, slot) in [("send", &mut s.send), ("import", &mut s.import)] {
            if let Some(m) = data.get(kind).and_then(|v| v.as_object()) {
                *slot = m.iter().filter_map(|(k, v)| v.as_bool().map(|b| (k.trim_matches('/').to_string(), b))).collect();
            }
        }
        if let Some(t) = data.pointer("/pdf/textSize").and_then(|v| v.as_str()).filter(|t| ["small", "medium", "large"].contains(t)) {
            s.text_size = t.into();
        }
        if let Some(m) = data.pointer("/conflicts/mode").and_then(|v| v.as_str()).filter(|t| ["ask", "join", "remarkable", "obsidian"].contains(t)) {
            s.conflicts = m.into();
        }
        for (ptr, slot) in [("/notebooks/writeBack", &mut s.write_back), ("/notebooks/pageImages", &mut s.page_images), ("/ink/bringBack", &mut s.bring_back)] {
            if let Some(b) = data.pointer(ptr).and_then(|v| v.as_bool()) {
                *slot = b;
            }
        }
        if let Some(d) = data.get("deletions") {
            if let Some(c) = d.get("copyDeleted").and_then(|v| v.as_str()).filter(|t| ["keep", "restore", "delete"].contains(t)) {
                s.copy_deleted = c.into();
            }
            if let Some(r) = d.get("removal").and_then(|v| v.as_str()).filter(|t| ["trash", "permanent"].contains(t)) {
                s.removal = r.into();
            }
            s.agreed = d.get("agreed") == Some(&Value::Bool(true));
        }
        if let Some(rs) = data.get("requests").and_then(|v| v.as_array()) {
            let txt = |r: &Value, k: &str| r.get(k).and_then(|v| v.as_str()).map(String::from);
            s.requests = rs
                .iter()
                .filter_map(|r| Some(Request { id: txt(r, "id")?, typ: txt(r, "type")?, target: txt(r, "target"), kind: txt(r, "kind"), to: txt(r, "to"), at: None }))
                .take(50)
                .collect();
        }
        s
    }

    /// The settings written into `base` (the file as it is), keeping whatever else it holds. The `requests` list is
    /// the plugin's: it stays as `base` has it.
    pub fn to_json(&self, base: &Value) -> Value {
        let mut v = if base.is_object() { base.clone() } else { json!({}) };
        if v.get("version").is_none() {
            v["version"] = 1.into();
        }
        v["paused"] = self.paused.into();
        v["send"] = json!(self.send);
        v["import"] = json!(self.import);
        let mut set = |group: &str, key: &str, val: Value| {
            if !v.get(group).is_some_and(|g| g.is_object()) {
                v[group] = json!({});
            }
            v[group][key] = val;
        };
        set("pdf", "textSize", self.text_size.clone().into());
        set("notebooks", "writeBack", self.write_back.into());
        set("notebooks", "pageImages", self.page_images.into());
        set("ink", "bringBack", self.bring_back.into());
        set("conflicts", "mode", self.conflicts.clone().into());
        set("deletions", "copyDeleted", self.copy_deleted.clone().into());
        set("deletions", "removal", self.removal.clone().into());
        set("deletions", "agreed", self.agreed.into());
        v
    }

    pub fn permanent(&self) -> bool {
        self.removal == "permanent" && self.agreed
    }
}

/// The folders that sync: a folder's own choice, else its nearest parent's, else no. The top level ("") is a choice
/// of its own and no folder's parent.
pub fn chosen(explicit: &BTreeMap<String, bool>, paths: impl IntoIterator<Item = String>) -> std::collections::BTreeSet<String> {
    let on = |path: &str| {
        let mut p = path;
        loop {
            if let Some(v) = explicit.get(p) {
                return *v;
            }
            match p.rsplit_once('/') {
                Some((parent, _)) => p = parent,
                None => return false,
            }
        }
    };
    let mut all: std::collections::BTreeSet<String> = paths.into_iter().collect();
    all.insert(String::new());
    all.into_iter().filter(|p| on(p)).collect()
}

// ------------------------------------------------------------------ state

/// What is written on one form of a note's document, as the note's handwriting section shows it.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct FormInk {
    /// the document it was drawn from
    pub id: String,
    /// the pages written on
    pub pages: Vec<usize>,
    /// the files drawn for it in the vault: a notebook's page images in page order, or the PDF
    pub files: Vec<String>,
    /// what the section calls it, for handwriting of a document that is no longer on the reMarkable ("Earlier PDF")
    #[serde(skip_serializing_if = "String::is_empty")]
    pub label: String,
    /// for a note's PDF: page -> the words that were on the page when it was first seen written on (as
    /// `inknote::words` keeps them)
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub under: BTreeMap<usize, String>,
    /// the pages whose text is mostly other words now: the handwriting sits over text it was not written on
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub moved: Vec<usize>,
}

/// A note's handwriting section: what it shows of each form ("notebook", "pdf"), and of documents that are no
/// longer on the reMarkable (any other name, each with a label).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct NoteInk {
    pub forms: BTreeMap<String, FormInk>,
    /// form -> the document and its stamp at the last look, so an unchanged document is not read again
    pub looked: BTreeMap<String, String>,
    /// the note's time in the vault when its section was last checked: a note changed since is checked again
    pub mtime: i64,
    pub v: u32,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct TrashItem {
    pub id: String,
    pub r#where: String,
    pub path: String,
    pub from: String,
    pub at: i64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Conflict {
    pub id: String,
    pub note: String,
    pub copy: String,
    pub at: i64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Waiting {
    pub id: String,
    pub count: usize,
    pub items: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct State {
    /// notebooks of a state from before their records: moved to the note records when the state is read
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub notebooks: BTreeMap<String, Notebook>,
    /// record key -> the note's handwriting section
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub shown: BTreeMap<String, NoteInk>,
    pub trash: Vec<TrashItem>,
    pub conflicts: Vec<Conflict>,
    pub done: Vec<String>,
    /// when each id in `done` was done, in seconds: an id goes after [`DONE_DAYS`]. Ids done before this was kept
    /// are given the time the state is first read with it.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub done_at: BTreeMap<String, f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub waiting: Option<Waiting>,
    /// removals allowed from the web ui or the plugin (rmObsidian kept these in memory)
    pub approved: Vec<String>,
    /// folders made for a note and its ink ("Trip/" for "Trip.md"): they stay the note's, also without an ink note
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub note_folders: BTreeSet<String>,
    /// the earlier PDFs kept before only the unique ones were kept have been gone through once
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub earlier_sorted: bool,
    /// the settings file found under another spelling ("rMObsidian settings.json", from before the project was
    /// renamed) was given the new one once. A device that writes the old spelling back afterwards is not fought:
    /// the file is found whatever its case
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub settings_respelled: bool,
    /// the same for the status file: after one rename it is written under the spelling that is there
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub status_respelled: bool,
    /// documents that are not sent notes, switched between a PDF and a notebook from the reMarkable's menu: their
    /// own name -> their record
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub switched: BTreeMap<String, Switched>,
    /// the settings file as it was last read or written: what a start goes by until the file is read again, so a
    /// start never takes "nothing chosen" for the choice
    #[serde(skip_serializing_if = "Option::is_none")]
    pub settings: Option<Value>,
    /// a removed note's document that is a notebook or is written on moves to Archive instead of following the
    /// rule for removals. Off unless asked for, and kept here, not in the settings file: a settings file written
    /// without it (by an older plugin, on another device) changes nothing
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub keep_handwriting: bool,
}

impl State {
    /// Notes `id` as done at `t`.
    pub fn mark_done(&mut self, id: &str, t: f64) {
        if !self.done.iter().any(|d| d == id) {
            self.done.push(id.to_string());
        }
        self.done_at.insert(id.to_string(), t);
    }

    /// Gives each done id with no time the time `t` (the ids of a state from before the times were kept), then
    /// drops the ids done more than [`DONE_DAYS`] before `t`. Doing it again changes nothing more.
    pub fn age_done(&mut self, t: f64) {
        for id in &self.done {
            self.done_at.entry(id.clone()).or_insert(t);
        }
        let old: BTreeSet<String> = self.done_at.iter().filter(|(_, at)| t - **at > DONE_DAYS * 86400.0).map(|(id, _)| id.clone()).collect();
        self.done.retain(|id| !old.contains(id));
        if self.done.len() > MOST_DONE {
            let mut by_time: Vec<(f64, String)> = self.done.iter().map(|id| (self.done_at.get(id).copied().unwrap_or(t), id.clone())).collect();
            by_time.sort_by(|a, b| b.0.total_cmp(&a.0));
            let newest: BTreeSet<String> = by_time.into_iter().take(MOST_DONE).map(|(_, id)| id).collect();
            self.done.retain(|id| newest.contains(id));
        }
        let kept: BTreeSet<&String> = self.done.iter().collect();
        self.done_at.retain(|id, _| kept.contains(id));
    }
}

/// A document that is not a sent note, switched between its PDF and its notebook. The form not on the reMarkable
/// is kept whole in `switched/<key>/` of the account's folder, from where the next switch brings it back.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Switched {
    /// the document on the reMarkable now
    pub id: String,
    /// what it is: "notebook" or "pdf"
    pub mode: String,
    /// the document the last switch took off the reMarkable: a reMarkable that has not synced since still shows it
    pub replaced: String,
    /// every document the switches took off the reMarkable, the latest last (see `Record::taken`)
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub taken: Vec<String>,
    /// the notebook's page id -> the PDF page (from 0) it stands for
    pub pages: BTreeMap<String, usize>,
    /// the writer the server's strokes are by
    pub author: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_read_and_written() {
        let s = Settings::from_json(&json!({"paused": true, "send": {"Notes/": true, "x": "no"}, "pdf": {"textSize": "huge"},
            "conflicts": {"mode": "join"}, "deletions": {"removal": "permanent", "agreed": true}, "requests": [{"id": "1", "type": "allow", "target": "w"}, {"type": "bad"}],
            "display": {"remarkableNumbers": true}}));
        assert!(s.paused && s.send.get("Notes") == Some(&true) && s.send.len() == 1);
        assert_eq!((s.text_size.as_str(), s.conflicts.as_str()), ("medium", "join"));
        assert!(s.permanent() && s.requests.len() == 1);
        // what the server does not use is kept when it writes the file
        let base = json!({"display": {"remarkableNumbers": true}});
        let out = s.to_json(&base);
        assert_eq!(out["display"]["remarkableNumbers"], true);
        // the requests list is the plugin's: the server never writes it
        assert!(out.get("requests").is_none());
        assert_eq!(Settings::from_json(&out), Settings { requests: Vec::new(), ..s.clone() });
        let kept = s.to_json(&json!({"requests": [{"id": "1", "type": "allow", "target": "w"}]}));
        assert_eq!(Settings::from_json(&kept), s);
    }

    /// A request file is taken only by its own name, with the id inside the same; its `at` is read in milliseconds
    /// or as a time.
    #[test]
    fn a_request_file_is_taken_by_its_name_only() {
        let r = request_file("k3x9a0.json", r#"{"id": "k3x9a0", "type": "importFiles", "target": "on", "at": 1766000000000}"#).unwrap();
        assert_eq!((r.id.as_str(), r.typ.as_str(), r.target.as_deref(), r.at), ("k3x9a0", "importFiles", Some("on"), Some(1_766_000_000.0)));
        let r = request_file("a1.json", r#"{"id": "a1", "type": "sync", "at": "2026-12-20T10:00:00Z"}"#).unwrap();
        assert_eq!(r.at, Some(1_797_760_800.0));
        assert_eq!(request_file("b2.json", r#"{"id": "b2", "type": "sync"}"#).unwrap().at, None);
        for (name, text) in [
            ("A1.json", r#"{"id": "A1", "type": "sync"}"#),
            ("a-1.json", r#"{"id": "a-1", "type": "sync"}"#),
            (&*format!("{}.json", "a".repeat(33)), r#"{"type": "sync"}"#),
            ("a1.txt", r#"{"id": "a1", "type": "sync"}"#),
            ("a1.json", r#"{"id": "a2", "type": "sync"}"#),
            ("a1.json", r#"{"id": "a1"}"#),
            ("a1.json", "{"),
        ] {
            assert!(request_file(name, text).is_err(), "{name} {text}");
        }
        // why a file was not taken never quotes it
        let why = request_file("a1.json", r#"{"id": "token-CHANGE_ME", "type": "sync"}"#).unwrap_err();
        assert!(!why.contains("CHANGE_ME"), "{why}");
    }

    /// Done ids from before their times were kept get the first reading's time; an id goes 30 days after it was done,
    /// and aging again changes nothing more.
    #[test]
    fn done_ids_go_after_thirty_days() {
        let mut st: State = serde_json::from_value(json!({"done": ["old1", "old2"]})).unwrap();
        let t0 = 1_800_000_000.0;
        st.age_done(t0);
        assert_eq!(st.done, ["old1", "old2"]);
        assert_eq!(st.done_at.get("old1"), Some(&t0));
        let again = st.clone();
        st.age_done(t0);
        assert_eq!(st, again);
        st.mark_done("new", t0 + 20.0 * 86400.0);
        st.mark_done("new", t0 + 20.0 * 86400.0);
        st.age_done(t0 + 31.0 * 86400.0);
        assert_eq!(st.done, ["new"]);
        assert_eq!(st.done_at.keys().collect::<Vec<_>>(), ["new"]);
        let back: State = serde_json::from_value(serde_json::to_value(&st).unwrap()).unwrap();
        assert_eq!(back, st);
        // within the window, the list keeps the newest ids only
        for i in 0..MOST_DONE + 5 {
            st.mark_done(&format!("r{i}"), t0 + 31.0 * 86400.0 + i as f64);
        }
        st.age_done(t0 + 32.0 * 86400.0);
        assert_eq!(st.done.len(), MOST_DONE);
        assert!(!st.done.iter().any(|d| d == "r0" || d == "new") && st.done.iter().any(|d| *d == format!("r{}", MOST_DONE + 4)));
        assert_eq!(st.done_at.len(), MOST_DONE);
    }

    #[test]
    fn folders_follow_their_parents() {
        let explicit: BTreeMap<String, bool> = [("A".to_string(), true), ("A/B/C".to_string(), false)].into();
        let got = chosen(&explicit, ["A", "A/B", "A/B/C", "A/B/C/D", "Z"].map(String::from));
        assert_eq!(got.into_iter().collect::<Vec<_>>(), ["A", "A/B"]);
    }

    #[test]
    fn a_state_that_cannot_be_read_stops_the_start() {
        let dir = tempfile::tempdir().unwrap();
        let state_path = dir.path().join("obsidian").join("state.json");
        std::fs::create_dir_all(state_path.parent().unwrap()).unwrap();
        for broken in ["{\"notebooks\": {\"a\": {\"stamp\"", "", "[1]", "{\"notebooks\": 7}"] {
            std::fs::write(&state_path, broken).unwrap();
            let mut notes = Notes::open(Notes::file(dir.path()), "obsidian");
            let err = super::super::engine::load_state(&state_path, &mut notes, "alice").unwrap_err().to_string();
            assert!(err.contains("state.json") && err.contains("left as it is"), "{broken}: {err}");
            assert!(std::fs::read_to_string(&state_path).unwrap() == broken && !notes.exists());
        }
        // and so do records that cannot be read, beside a good state
        std::fs::write(&state_path, "{}").unwrap();
        let records = Notes::file(dir.path());
        std::fs::create_dir_all(records.parent().unwrap()).unwrap();
        std::fs::write(&records, "{\"version\": 1, \"rec").unwrap();
        let mut notes = Notes::open(records.clone(), "obsidian");
        assert!(super::super::engine::load_state(&state_path, &mut notes, "alice").unwrap_err().to_string().contains("records.json"));
        // no files at all is a new start
        std::fs::remove_file(&state_path).unwrap();
        std::fs::remove_file(&records).unwrap();
        let mut notes = Notes::open(records, "obsidian");
        assert_eq!(super::super::engine::load_state(&state_path, &mut notes, "alice").unwrap(), State::default());
    }

    #[test]
    fn a_state_from_before_the_records_is_moved_once() {
        let dir = tempfile::tempdir().unwrap();
        let fixture = include_str!("../../tests/fixtures/obsidian/state-before-records.json");
        let state_path = dir.path().join("obsidian").join("state.json");
        std::fs::create_dir_all(state_path.parent().unwrap()).unwrap();
        std::fs::write(&state_path, fixture).unwrap();
        let mut notes = Notes::open(Notes::file(dir.path()), "obsidian");
        let state = super::super::engine::load_state(&state_path, &mut notes, "alice").unwrap();
        // the sent notes are records now, saved; what the vault side alone knows stays in the state
        assert!(notes.len() == 5 && notes.exists() && notes.text.len() == 1);
        assert!(state.notebooks.is_empty() && notes.notebooks.len() == 1 && notes.notebooks.values().all(|n| n.dir.is_some() && !n.pages.is_empty()) && state.note_folders.len() == 2 && state.trash.len() == 1 && state.done.len() == 1);
        assert!(state.conflicts.len() == 1 && state.conflicts[0].copy == "Notes/Trip (copy).md" && state.approved == ["w1a2b3c4d5"]);
        let now: Value = serde_json::from_slice(&std::fs::read(&state_path).unwrap()).unwrap();
        assert!(now.get("sent").is_none() && now.get("edit_base").is_none() && now.get("notebooks").is_none() && now.get("ink").is_none(), "{now}");
        assert!(!state_path.with_file_name("state-before-notebook-records.json").exists(), "one copy of the state as it was is enough");
        // the file as it was is kept
        let kept = state_path.with_file_name("state-before-records.json");
        assert_eq!(std::fs::read_to_string(&kept).unwrap(), fixture);

        // the next start reads both as they are, and a state file put back by hand does not replace the records
        let mut again = Notes::open(Notes::file(dir.path()), "obsidian");
        let key = again["Notes/Trip.md"].key.clone();
        assert_eq!(super::super::engine::load_state(&state_path, &mut again, "alice").unwrap(), state);
        std::fs::write(&state_path, fixture).unwrap();
        std::fs::remove_file(&kept).unwrap();
        let mut third = Notes::open(Notes::file(dir.path()), "obsidian");
        super::super::engine::load_state(&state_path, &mut third, "alice").unwrap();
        assert!(third["Notes/Trip.md"].key == key && !kept.exists());
        assert_eq!(third.notebooks, again.notebooks);
    }

    #[test]
    fn notebooks_of_a_state_with_records_are_moved_once() {
        // a state as the server wrote it between the note records and the notebooks' records
        let dir = tempfile::tempdir().unwrap();
        let mut old: Value = serde_json::from_str(include_str!("../../tests/fixtures/obsidian/state-before-records.json")).unwrap();
        let mut notes = Notes::open(Notes::file(dir.path()), "obsidian");
        notes.take_old(old.get("sent"), old.get("edit_base")).unwrap();
        notes.save().unwrap();
        old.as_object_mut().unwrap().remove("sent");
        old.as_object_mut().unwrap().remove("edit_base");
        let before = serde_json::to_string_pretty(&old).unwrap();
        let state_path = dir.path().join("obsidian").join("state.json");
        std::fs::create_dir_all(state_path.parent().unwrap()).unwrap();
        std::fs::write(&state_path, &before).unwrap();
        let mut notes = Notes::open(Notes::file(dir.path()), "obsidian");
        let state = super::super::engine::load_state(&state_path, &mut notes, "alice").unwrap();
        let id = old["notebooks"].as_object().unwrap().keys().next().unwrap().clone();
        assert!(state.notebooks.is_empty() && notes.len() == 5 && notes.notebooks.len() == 1, "{:?}", notes.notebooks.keys());
        assert_eq!(serde_json::to_value(&notes.notebooks[&id]).unwrap(), serde_json::to_value(serde_json::from_value::<Notebook>(old["notebooks"][&id].clone()).unwrap()).unwrap());
        assert_eq!(std::fs::read_to_string(state_path.with_file_name("state-before-notebook-records.json")).unwrap(), before);
        assert!(!state_path.with_file_name("state-before-records.json").exists());
        let now: Value = serde_json::from_slice(&std::fs::read(&state_path).unwrap()).unwrap();
        assert!(now.get("notebooks").is_none() && now["trash"].as_array().unwrap().len() == 1, "{now}");
        // the next start changes nothing
        let written = std::fs::read(&state_path).unwrap();
        let mut again = Notes::open(Notes::file(dir.path()), "obsidian");
        assert_eq!(super::super::engine::load_state(&state_path, &mut again, "alice").unwrap(), state);
        assert!(again.notebooks == notes.notebooks && std::fs::read(&state_path).unwrap() == written);
        // a notebook the records know is not replaced by one of a state put back by hand
        let mut changed = again.notebooks[&id].clone();
        changed.name = Some("Renamed since".into());
        again.notebooks.insert(id.clone(), changed.clone());
        again.save().unwrap();
        std::fs::write(&state_path, &before).unwrap();
        let mut third = Notes::open(Notes::file(dir.path()), "obsidian");
        super::super::engine::load_state(&state_path, &mut third, "alice").unwrap();
        assert_eq!(third.notebooks[&id], changed);
    }
}
