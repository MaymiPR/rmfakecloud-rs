//! One record per note the server keeps in step between a client that holds the note's text (an Obsidian vault) and
//! the reMarkable, which holds it as a PDF or as a notebook. The record is the middle: the text both sides last
//! agreed on, which form is on the reMarkable and under which document, how far the two sides are in step, and the
//! form that was put away at the last switch. Nothing here reads or writes a vault: a client keeps its own link to
//! the record (where the note lives there, and what it last saw of it) in the record's client fields.
//!
//! The records of a user are one file, `notes/records.json` in the user's folder.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The file's layout. A file with a higher number is left alone: it was written by a later server.
pub const VERSION: u64 = 1;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Record {
    /// the record's own name, given once: what belongs to the note is filed under it, whatever the note is called
    pub key: String,
    /// what the client last sent of the note (a hash of everything the PDF is drawn from)
    pub hash: String,
    /// where the note is on the reMarkable (folder and name)
    pub path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub dropped: bool,
    /// its copy was put in this server's archive (dropped too)
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub archived: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub tagged: bool,
    /// the reMarkable's text at the last look (None right after the server wrote the page)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub md: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seen: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tries: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fresh: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub format_after: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pushed: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub bases: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clock_from: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clock_to: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clock_was: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clock_now: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hold: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub force: bool,
    /// the notebook this PDF was drawn from, now in this server's archive: switching to a notebook again brings it
    /// back while the note is unchanged
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shelf: Option<Box<Shelf>>,
    /// the document this one took the place of at the last switch: a request that still names it (a second tap
    /// before the reMarkable synced) was answered by that switch already
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replaced: Option<String>,
    /// every document this server took off the reMarkable for the note's switches, the latest last: a reMarkable
    /// that had not synced may send one back, and it goes off the reMarkable again
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub taken: Vec<String>,
    /// pages added to the note's notebook for what is written on its PDF: page id -> the PDF page's number
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub from_pdf: BTreeMap<String, usize>,
}

impl Default for Record {
    fn default() -> Record {
        Record {
            key: uuid::Uuid::new_v4().to_string(),
            hash: Default::default(),
            path: Default::default(),
            id: Default::default(),
            mode: Default::default(),
            dropped: Default::default(),
            archived: Default::default(),
            author: Default::default(),
            by: Default::default(),
            tagged: Default::default(),
            text: Default::default(),
            md: Default::default(),
            seen: Default::default(),
            tries: Default::default(),
            fresh: Default::default(),
            format_after: Default::default(),
            pushed: Default::default(),
            bases: Default::default(),
            clock_from: Default::default(),
            clock_to: Default::default(),
            clock_was: Default::default(),
            clock_now: Default::default(),
            hold: Default::default(),
            force: Default::default(),
            shelf: Default::default(),
            replaced: Default::default(),
            taken: Default::default(),
            from_pdf: Default::default(),
        }
    }
}

/// How many of the ids a note's switches took off the reMarkable its record remembers.
pub const TAKEN_KEPT: usize = 16;

/// A notebook put away by Back to PDF, with what is needed to take it up again.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Shelf {
    /// its id in the archive
    pub notebook: String,
    /// the note's hash when it was put away
    pub hash: String,
    /// its record as a notebook
    pub record: Record,
    /// the note's text the notebook was last in step with
    pub base: String,
    /// the dated ink note and its files, drawn from it for the vault
    pub ink: Vec<String>,
}


impl Record {
    /// A note has one key, in both of its forms: the record of the notebook put away by Back to PDF carries the
    /// note's key, not one of its own. (A record read from a state from before the keys got a new key for each.)
    pub fn one_key(&mut self) {
        if let Some(shelf) = self.shelf.as_mut() {
            shelf.record.key = self.key.clone();
        }
    }

    /// Forgets everything about editing as a notebook.
    pub fn clear_edit(&mut self) {
        let keep = Record { key: self.key.clone(), hash: self.hash.clone(), path: self.path.clone(), id: self.id.clone(), dropped: self.dropped, archived: self.archived, replaced: self.replaced.clone(), taken: self.taken.clone(), ..Default::default() };
        *self = keep;
    }
    /// The switch took `id` off the reMarkable.
    pub fn took(&mut self, id: &str) {
        self.taken.retain(|t| t != id);
        self.taken.push(id.to_string());
        let over = self.taken.len().saturating_sub(TAKEN_KEPT);
        self.taken.drain(..over);
    }

    pub fn notebook(&self) -> bool {
        self.mode.as_deref() == Some("notebook")
    }
}

// ---------------------------------------------------------------- notebooks made on the reMarkable

/// What is in step of one page of a notebook that has notes in the vault.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct PageState {
    pub name: String,
    pub text: String,
    pub written: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hold: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub format_after: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub before: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clock_from: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clock_to: Option<u64>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub force: bool,
}

/// One notebook made on the reMarkable that has notes in the vault: where they are, and what of each page both
/// sides last agreed on.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Notebook {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stamp: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dir: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub layout: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub view: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub images: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    pub files: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub count: Option<usize>,
    pub pages: BTreeMap<String, PageState>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub on: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub dropped: bool,
    /// put in the server's archive: off the reMarkable for now, its notes kept; it syncs again once restored
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub archived: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clock_was: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clock_now: Option<u64>,
}

/// The name a file of a document has among its page files, whatever the document's id: "<page>.rm" for a page's
/// strokes and typed text, "highlights/<page>.json" for its text highlights. None for any other file.
pub fn page_file(name: &str) -> Option<String> {
    let (dir, file) = name.rsplit_once('/')?;
    if file.ends_with(".rm") {
        Some(file.to_string())
    } else if file.ends_with(".json") && dir.ends_with(".highlights") {
        Some(format!("highlights/{file}"))
    } else {
        None
    }
}

/// A document's page files, by `page_file`'s names.
pub type PageFiles = BTreeMap<String, Vec<u8>>;

/// The page files of a document kept as an .rmdoc.
pub fn page_files(rmdoc: &[u8]) -> anyhow::Result<PageFiles> {
    let mut zr = zip::ZipArchive::new(std::io::Cursor::new(rmdoc))?;
    let mut out = BTreeMap::new();
    for i in 0..zr.len() {
        let mut f = zr.by_index(i)?;
        let Some(page) = page_file(f.name()?.as_ref()) else { continue };
        let mut data = Vec::new();
        std::io::Read::read_to_end(&mut f, &mut data)?;
        out.insert(page, data);
    }
    Ok(out)
}

/// The records of one user's notes held by one client, by the note's place in that client (a vault path), with the
/// text each was last in step with. Records of other clients in the same file are kept as they are.
pub struct Notes {
    path: PathBuf,
    client: String,
    records: BTreeMap<String, Record>,
    /// the note text each record's notebook was last in step with: the middle of every merge
    pub text: BTreeMap<String, String>,
    /// document id -> the record of a notebook made on the reMarkable
    pub notebooks: BTreeMap<String, Notebook>,
    others: Vec<Value>,
    /// the file is a later server's: nothing is written
    newer: bool,
    /// why the file could not be read, when it is there and is not a records file: nothing is written over it
    unreadable: Option<String>,
    /// the file as it was last read or written: a save that would write the same bytes writes nothing
    on_disk: crate::sync::Mutex<Option<Vec<u8>>>,
    /// how often the file was written
    pub writes: std::sync::atomic::AtomicUsize,
    /// and how many bytes that was
    pub bytes: std::sync::atomic::AtomicU64,
}

impl std::ops::Deref for Notes {
    type Target = BTreeMap<String, Record>;
    fn deref(&self) -> &Self::Target {
        &self.records
    }
}

impl std::ops::DerefMut for Notes {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.records
    }
}

impl Notes {
    /// Where a user's records are, given the user's folder.
    pub fn file(user_dir: &Path) -> PathBuf {
        user_dir.join("notes").join("records.json")
    }

    /// The records of `client` in the file at `path`. A missing or unreadable file gives none.
    pub fn open(path: PathBuf, client: &str) -> Notes {
        let mut n = Notes { path, client: client.to_string(), records: BTreeMap::new(), text: BTreeMap::new(), notebooks: BTreeMap::new(), others: Vec::new(), newer: false, unreadable: None, on_disk: Default::default(), writes: Default::default(), bytes: Default::default() };
        let Ok(data) = std::fs::read(&n.path) else { return n };
        let v = match serde_json::from_slice::<Value>(&data) {
            Ok(v) if v.get("records").is_some_and(|r| r.is_array()) => v,
            Ok(_) => {
                n.unreadable = Some("it has no list of records".into());
                return n;
            }
            Err(e) => {
                n.unreadable = Some(e.to_string());
                return n;
            }
        };
        n.on_disk = crate::sync::Mutex::new(Some(data));
        n.newer = v.get("version").and_then(|x| x.as_u64()).unwrap_or(VERSION) > VERSION;
        for r in v.get("records").and_then(|r| r.as_array()).cloned().unwrap_or_default() {
            // a notebook made on the reMarkable: named by its document, with no "note", so that a server from
            // before these records keeps it among the records it does not know
            if let Some(id) = r.get("notebook").and_then(|p| p.as_str()).filter(|_| r.get("client").and_then(|c| c.as_str()) == Some(client) && r.get("note").is_none()) {
                if let Ok(nb) = serde_json::from_value::<Notebook>(r.clone()) {
                    n.notebooks.insert(id.to_string(), nb);
                    continue;
                }
            }
            let place = r.get("note").and_then(|p| p.as_str()).map(String::from);
            match (r.get("client").and_then(|c| c.as_str()) == Some(client), place, serde_json::from_value::<Record>(r.clone())) {
                (true, Some(place), Ok(mut rec)) => {
                    rec.one_key();
                    if let Some(t) = r.get("agreed").and_then(|t| t.as_str()) {
                        n.text.insert(place.clone(), t.to_string());
                    }
                    n.records.insert(place, rec);
                }
                _ => n.others.push(r),
            }
        }
        n
    }

    pub fn exists(&self) -> bool {
        self.path.exists()
    }

    /// The file's content: every record with its client, its note's place there and the text agreed on.
    pub fn to_json(&self) -> Value {
        let mut all = self.others.clone();
        for (place, rec) in &self.records {
            let mut r = serde_json::to_value(rec).unwrap_or_else(|_| json!({}));
            r["client"] = self.client.clone().into();
            r["note"] = place.clone().into();
            if let Some(t) = self.text.get(place) {
                r["agreed"] = t.clone().into();
            }
            all.push(r);
        }
        for (id, nb) in &self.notebooks {
            let mut r = serde_json::to_value(nb).unwrap_or_else(|_| json!({}));
            r["client"] = self.client.clone().into();
            r["notebook"] = id.clone().into();
            all.push(r);
        }
        json!({"version": VERSION, "records": all})
    }

    /// Why the records file cannot be used, when it is there and could not be read. With records taken for empty,
    /// every note would be sent again and the file written over: whoever opens the records stops instead.
    pub fn unreadable(&self) -> Option<String> {
        self.unreadable.as_ref().map(|why| format!("{} cannot be read ({why}). It is left as it is. Put a good copy in its place, or move it away to start without records", self.path.display()))
    }

    /// Writes the records, when they differ from what the file holds.
    pub fn save(&self) -> anyhow::Result<()> {
        if self.newer {
            anyhow::bail!("{} was written by a later server and is left as it is", self.path.display());
        }
        if let Some(why) = self.unreadable() {
            anyhow::bail!(why);
        }
        let data = serde_json::to_vec_pretty(&self.to_json())?;
        let mut on_disk = self.on_disk.lock();
        if on_disk.as_deref() == Some(data.as_slice()) {
            return Ok(());
        }
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        crate::storage::write_atomic(&self.path, &data)?;
        self.writes.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.bytes.fetch_add(data.len() as u64, std::sync::atomic::Ordering::Relaxed);
        *on_disk = Some(data);
        Ok(())
    }

    /// The folder of what is kept for one record, beside the records file. A key that is not a plain name is refused.
    fn kept_dir(&self, key: &str) -> anyhow::Result<PathBuf> {
        if key.is_empty() || key.len() > 64 || !key.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
            anyhow::bail!("this record has no usable key");
        }
        Ok(self.path.parent().unwrap_or(Path::new(".")).join(key))
    }

    /// Keeps the form of a note that left the reMarkable at a switch ("notebook" or "pdf"): the whole document, as
    /// an .rmdoc, with everything written on it. One of that form kept before stays beside it, under the time it
    /// was put there, so nothing written on is ever written over.
    pub fn keep(&self, key: &str, form: &str, data: &[u8]) -> anyhow::Result<()> {
        let dir = self.kept_dir(key)?;
        std::fs::create_dir_all(&dir)?;
        self.set_aside(key, form)?;
        crate::storage::write_atomic(&dir.join(format!("{form}.rmdoc")), data)
    }

    /// The kept form of a note becomes an earlier one: it stays with the record under the time it was kept, and is
    /// no longer the one a switch brings back.
    pub fn set_aside(&self, key: &str, form: &str) -> anyhow::Result<()> {
        let dir = self.kept_dir(key)?;
        let path = dir.join(format!("{form}.rmdoc"));
        if path.exists() {
            let at = std::fs::metadata(&path).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0);
            let mut aside = dir.join(format!("{form}-{at}.rmdoc"));
            let mut n = 1;
            while aside.exists() {
                n += 1;
                aside = dir.join(format!("{form}-{at}-{n}.rmdoc"));
            }
            std::fs::rename(&path, aside)?;
        }
        Ok(())
    }

    /// Drops every earlier kept document of a form ("pdf-1765600000") that holds nothing of its own: each of its
    /// page files is, byte for byte and under the same page, in the document that followed it. What followed is the
    /// next one kept, in the order they were kept, then the one a switch brings back, then `live`: the page files
    /// of the document of that form now on the reMarkable, when there is one. One that cannot be read is never
    /// dropped and stands for nothing: the one before it stays too. Returns the names dropped.
    pub fn drop_covered(&self, key: &str, form: &str, live: Option<&PageFiles>) -> Vec<String> {
        let Ok(dir) = self.kept_dir(key) else { return Vec::new() };
        // the earlier ones, oldest first: by the time in the name, then by the number after it
        let mut earlier: Vec<(u64, u64, String)> = self
            .kept_list(key)
            .into_iter()
            .filter_map(|(name, _, _)| {
                let mut parts = name.strip_prefix(&format!("{form}-"))?.splitn(2, '-');
                let at = parts.next()?.parse().ok()?;
                let n = match parts.next() {
                    Some(n) => n.parse().ok()?,
                    None => 1,
                };
                Some((at, n, name))
            })
            .collect();
        earlier.sort();
        let read = |name: &str| std::fs::read(dir.join(format!("{name}.rmdoc"))).map_err(anyhow::Error::from).and_then(|raw| page_files(&raw));
        let mut chain: Vec<(Option<String>, anyhow::Result<PageFiles>)> = earlier.iter().map(|(_, _, name)| (Some(name.clone()), read(name))).collect();
        if dir.join(format!("{form}.rmdoc")).exists() {
            chain.push((None, read(form)));
        }
        if let Some(live) = live {
            chain.push((None, Ok(live.clone())));
        }
        let mut dropped = Vec::new();
        for pair in chain.windows(2) {
            let ((Some(name), Ok(own)), (_, Ok(next))) = (&pair[0], &pair[1]) else { continue };
            if own.iter().all(|(page, raw)| next.get(page) == Some(raw)) && std::fs::remove_file(dir.join(format!("{name}.rmdoc"))).is_ok() {
                dropped.push(name.clone());
            }
        }
        dropped
    }

    /// The kept form of a note, if one is kept.
    pub fn kept(&self, key: &str, form: &str) -> Option<Vec<u8>> {
        std::fs::read(self.kept_dir(key).ok()?.join(format!("{form}.rmdoc"))).ok()
    }

    /// Keeps `data` as an earlier version of a form ("pdf-1765600000"), leaving the current one as it is.
    pub fn keep_earlier(&self, key: &str, form: &str, data: &[u8]) -> anyhow::Result<String> {
        let dir = self.kept_dir(key)?;
        std::fs::create_dir_all(&dir)?;
        let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let mut name = format!("{form}-{at}");
        let mut n = 1;
        while dir.join(format!("{name}.rmdoc")).exists() {
            n += 1;
            name = format!("{form}-{at}-{n}");
        }
        crate::storage::write_atomic(&dir.join(format!("{name}.rmdoc")), data)?;
        Ok(name)
    }

    /// Forgets a kept form: it is back on the reMarkable.
    pub fn drop_kept(&self, key: &str, form: &str) {
        if let Ok(dir) = self.kept_dir(key) {
            let _ = std::fs::remove_file(dir.join(format!("{form}.rmdoc")));
            let _ = std::fs::remove_dir(dir);
        }
    }

    /// Everything kept for a record: (name, bytes on disk, seconds since 1970 when it was kept), the current one of
    /// each form first ("notebook", "pdf"), then earlier ones ("notebook-1765600000").
    pub fn kept_list(&self, key: &str) -> Vec<(String, u64, u64)> {
        let Ok(dir) = self.kept_dir(key) else { return Vec::new() };
        let mut out: Vec<(String, u64, u64)> = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().to_str()?.strip_suffix(".rmdoc")?.to_string();
                let m = e.metadata().ok()?;
                let at = m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
                Some((name, m.len(), at))
            })
            .collect();
        out.sort_by(|a, b| a.0.contains('-').cmp(&b.0.contains('-')).then(a.0.cmp(&b.0)));
        out
    }

    /// What is kept for records that are gone: (the folder, its .rmdoc files). Whoever removes a record decides
    /// what becomes of these; nothing is deleted here.
    pub fn orphans(&self) -> Vec<(PathBuf, Vec<PathBuf>)> {
        let known: std::collections::BTreeSet<String> = self.records.values().map(|r| r.key.clone()).chain(self.others.iter().filter_map(|r| r.get("key")?.as_str().map(String::from))).collect();
        let Some(root) = self.path.parent() else { return Vec::new() };
        std::fs::read_dir(root)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.path().is_dir() && !e.file_name().to_str().is_some_and(|n| known.contains(n)))
            .map(|e| {
                let files = std::fs::read_dir(e.path()).into_iter().flatten().flatten().map(|f| f.path()).filter(|p| p.extension().is_some_and(|x| x == "rmdoc")).collect();
                (e.path(), files)
            })
            .collect()
    }

    /// Replaces this client's records with what an older state held: `sent` (note -> record, in the layout the
    /// Obsidian integration and rmObsidian kept) and `edit_base` (note -> text). Returns how many came over.
    pub fn take_old(&mut self, sent: Option<&Value>, edit_base: Option<&Value>) -> anyhow::Result<usize> {
        let records: BTreeMap<String, Record> = match sent {
            Some(s) => serde_json::from_value(s.clone())?,
            None => BTreeMap::new(),
        };
        let text: BTreeMap<String, String> = match edit_base {
            Some(t) => serde_json::from_value(t.clone())?,
            None => BTreeMap::new(),
        };
        self.records = records;
        self.records.values_mut().for_each(Record::one_key);
        self.text = text.into_iter().filter(|(k, _)| self.records.contains_key(k)).collect();
        Ok(self.records.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A state file as the Obsidian integration wrote it before the records, with every kind of note it held.
    pub fn old_state() -> Value {
        serde_json::from_str(include_str!("../../tests/fixtures/obsidian/state-before-records.json")).unwrap()
    }

    /// A document as an .rmdoc with these page files (name after the document's id, bytes).
    fn rmdoc(id: &str, pages: &[(&str, &[u8])]) -> Vec<u8> {
        use std::io::Write;
        let mut out = std::io::Cursor::new(Vec::new());
        let mut zw = zip::ZipWriter::new(&mut out);
        let opts = zip::write::SimpleFileOptions::default();
        for (name, data) in [(format!("{id}.content"), b"{}".as_slice()), (format!("{id}.pdf"), id.as_bytes())] {
            zw.start_file(name, opts).unwrap();
            zw.write_all(data).unwrap();
        }
        for (name, data) in pages {
            let name = if name.ends_with(".json") { format!("{id}.highlights/{name}") } else { format!("{id}/{name}") };
            zw.start_file(name, opts).unwrap();
            zw.write_all(data).unwrap();
        }
        zw.finish().unwrap();
        out.into_inner()
    }

    #[test]
    fn an_earlier_pdf_stays_only_while_it_holds_something_of_its_own() {
        let dir = tempfile::tempdir().unwrap();
        let n = Notes::open(Notes::file(dir.path()), "obsidian");
        let key = "note-1";
        let folder = Notes::file(dir.path()).parent().unwrap().join(key);
        std::fs::create_dir_all(&folder).unwrap();
        let put = |name: &str, data: &[u8]| std::fs::write(folder.join(format!("{name}.rmdoc")), data).unwrap();
        let names = || n.kept_list(key).into_iter().map(|k| k.0).collect::<Vec<_>>();
        let live = |pages: &[(&str, &[u8])]| pages.iter().map(|(k, v)| (k.to_string(), v.to_vec())).collect::<BTreeMap<String, Vec<u8>>>();

        // the same page files as the PDF on the reMarkable, in a document of another id: dropped
        put("pdf-100", &rmdoc("a", &[("p1.rm", b"one"), ("p2.rm", b"two"), ("p1.json", b"marked")]));
        let on_it = live(&[("p1.rm", b"one"), ("p2.rm", b"two"), ("highlights/p1.json", b"marked"), ("p3.rm", b"more")]);
        assert_eq!(n.drop_covered(key, "pdf", Some(&on_it)), ["pdf-100"]);
        assert!(names().is_empty());

        // one page file differs, one is missing, one is on another page, one highlights file differs: each stays
        for (pages, why) in [
            (vec![("p1.rm", b"one".as_slice()), ("p2.rm", b"TWO")], "differs"),
            (vec![("p1.rm", b"one".as_slice()), ("p9.rm", b"nine")], "missing"),
            (vec![("p2.rm", b"one".as_slice())], "on another page"),
            (vec![("p1.rm", b"one".as_slice()), ("p1.json", b"other")], "highlights differ"),
        ] {
            put("pdf-100", &rmdoc("a", &pages));
            assert!(n.drop_covered(key, "pdf", Some(&on_it)).is_empty() && names() == ["pdf-100"], "{why}");
        }
        // with nothing known to follow it, it stays: no PDF on the reMarkable, none kept after it
        put("pdf-100", &rmdoc("a", &[("p1.rm", b"one")]));
        assert!(n.drop_covered(key, "pdf", None).is_empty() && names() == ["pdf-100"]);

        // a chain: each is compared with the one kept after it, the last earlier one with the one a switch brings
        // back, and that one is never dropped
        put("pdf-100", &rmdoc("a", &[("p1.rm", b"one")]));
        put("pdf-200", &rmdoc("b", &[("p1.rm", b"one"), ("p2.rm", b"two")]));
        put("pdf-200-2", &rmdoc("c", &[("p1.rm", b"changed"), ("p2.rm", b"two")]));
        put("pdf-300", &rmdoc("d", &[("p1.rm", b"changed"), ("p2.rm", b"two")]));
        put("pdf", &rmdoc("e", &[("p1.rm", b"changed"), ("p2.rm", b"two")]));
        put("notebook-50", &rmdoc("f", &[("p1.rm", b"one")]));
        assert_eq!(n.drop_covered(key, "pdf", None), ["pdf-100", "pdf-200-2", "pdf-300"]);
        assert_eq!(names(), ["pdf", "notebook-50", "pdf-200"]);
        // the PDF on the reMarkable follows the one a switch brings back, which stays whatever it holds
        assert!(n.drop_covered(key, "pdf", Some(&live(&[("p1.rm", b"changed"), ("p2.rm", b"two")]))).is_empty());
        assert_eq!(names(), ["pdf", "notebook-50", "pdf-200"]);

        // one that cannot be read is not dropped, and the one before it is not dropped for being like the one
        // after it
        for name in ["pdf", "pdf-200"] {
            std::fs::remove_file(folder.join(format!("{name}.rmdoc"))).unwrap();
        }
        put("pdf-100", &rmdoc("a", &[("p1.rm", b"one")]));
        put("pdf-200", b"not a zip");
        put("pdf-300", &rmdoc("d", &[("p1.rm", b"one")]));
        let same = live(&[("p1.rm", b"one")]);
        assert_eq!(n.drop_covered(key, "pdf", Some(&same)), ["pdf-300"]);
        assert_eq!(names(), ["notebook-50", "pdf-100", "pdf-200"]);
        // a record with no usable key, or nothing kept: nothing happens
        assert!(n.drop_covered("../x", "pdf", Some(&same)).is_empty() && n.drop_covered("note-2", "pdf", Some(&same)).is_empty());
    }

    /// Finding 2 of the data-loss review: a state from before the keys gave the record of a notebook put away a
    /// key of its own, and Edit as notebook then changed the note's key.
    #[test]
    fn a_note_has_one_key_in_both_forms() {
        let dir = tempfile::tempdir().unwrap();
        let old = old_state();
        let mut n = Notes::open(Notes::file(dir.path()), "obsidian");
        n.take_old(old.get("sent"), old.get("edit_base")).unwrap();
        let shelved: Vec<&Record> = n.values().filter(|r| r.shelf.is_some()).collect();
        assert!(!shelved.is_empty() && shelved.iter().all(|r| r.shelf.as_ref().unwrap().record.key == r.key), "the fixture has a note with a notebook put away");
        n.save().unwrap();
        // a records file written before this was mended is mended when it is read
        let mut v: Value = serde_json::from_slice(&std::fs::read(Notes::file(dir.path())).unwrap()).unwrap();
        let mut bent = 0;
        for r in v["records"].as_array_mut().unwrap() {
            if let Some(key) = r.pointer_mut("/shelf/record/key") {
                *key = "99999999-8888-4777-8666-555555555555".into();
                bent += 1;
            }
        }
        assert!(bent > 0);
        std::fs::write(Notes::file(dir.path()), serde_json::to_vec(&v).unwrap()).unwrap();
        let n = Notes::open(Notes::file(dir.path()), "obsidian");
        assert!(n.values().filter(|r| r.shelf.is_some()).all(|r| r.shelf.as_ref().unwrap().record.key == r.key && r.key != "99999999-8888-4777-8666-555555555555"));
    }

    #[test]
    fn an_old_state_becomes_records() {
        let dir = tempfile::tempdir().unwrap();
        let old = old_state();
        let mut n = Notes::open(Notes::file(dir.path()), "obsidian");
        assert!(!n.exists() && n.is_empty());
        assert_eq!(n.take_old(old.get("sent"), old.get("edit_base")).unwrap(), 5);
        n.save().unwrap();

        let n = Notes::open(Notes::file(dir.path()), "obsidian");
        assert_eq!(n.keys().map(String::as_str).collect::<Vec<_>>(), ["Journal/Dropped.md", "Notes/Archived.md", "Notes/Draw/Draw.md", "Notes/Plain.md", "Notes/Trip.md"]);
        // a note sent as a PDF
        let plain = &n["Notes/Plain.md"];
        assert!(!plain.notebook() && plain.path == "Obsidian/Notes/Plain" && plain.id.as_deref() == Some("11111111-0000-4000-8000-000000000001") && plain.hash == "3f1c");
        // a note being edited as a notebook, with everything the edit loop knows and the text it was in step with
        let trip = &n["Notes/Trip.md"];
        assert!(trip.notebook() && trip.by.as_deref() == Some("menu") && trip.seen.as_deref() == Some("7|1765600000") && trip.bases.len() == 2 && trip.clock_to == Some(41));
        assert_eq!(trip.replaced.as_deref(), Some("11111111-0000-4000-8000-000000000002"));
        assert_eq!(n.text["Notes/Trip.md"], "# Trip\nPack **bags**\n");
        // a PDF whose notebook was put away, with what brings it back
        let draw = &n["Notes/Draw/Draw.md"];
        let shelf = draw.shelf.as_ref().expect("the notebook put away");
        assert!(shelf.notebook == "11111111-0000-4000-8000-000000000005" && shelf.record.notebook() && shelf.base == "Draw here" && shelf.ink.len() == 2);
        // what no longer syncs stays known as such
        assert!(n["Journal/Dropped.md"].dropped && !n["Journal/Dropped.md"].archived && n["Notes/Archived.md"].archived);
        // text kept for a note that has no record is not carried
        assert!(!n.text.contains_key("Notes/Gone.md"));
        // every record has a name of its own, and keeps it
        let keys: std::collections::BTreeSet<&str> = n.values().map(|r| r.key.as_str()).collect();
        assert!(keys.len() == 5 && keys.iter().all(|k| k.len() == 36));
        n.save().unwrap();
        let again = Notes::open(Notes::file(dir.path()), "obsidian");
        assert!(again.iter().all(|(place, r)| n[place] == *r) && again.text == n.text);
    }

    #[test]
    fn a_form_put_away_is_kept_and_never_written_over() {
        let dir = tempfile::tempdir().unwrap();
        let mut n = Notes::open(Notes::file(dir.path()), "obsidian");
        n.insert("a.md".into(), Record { key: "k-1".into(), ..Default::default() });
        n.save().unwrap();
        assert!(n.kept("k-1", "notebook").is_none() && n.kept_list("k-1").is_empty());
        n.keep("k-1", "notebook", b"first").unwrap();
        n.keep("k-1", "pdf", b"pdf").unwrap();
        n.keep("k-1", "notebook", b"second").unwrap();
        assert_eq!(n.kept("k-1", "notebook").as_deref(), Some(b"second".as_slice()));
        let list = n.kept_list("k-1");
        assert!(list.len() == 3 && list[0].0 == "notebook" && list[1].0 == "pdf" && list[2].0.starts_with("notebook-") && list[2].1 == 5, "{list:?}");
        n.drop_kept("k-1", "notebook");
        assert!(n.kept("k-1", "notebook").is_none() && n.kept_list("k-1").len() == 2, "what was kept before stays");
        // a key that could leave the folder is refused
        assert!(n.keep("../x", "pdf", b"no").is_err() && n.kept("..", "pdf").is_none());
        // kept for a record that is gone: listed, not deleted
        assert!(n.orphans().is_empty());
        n.remove("a.md");
        let orphans = n.orphans();
        assert!(orphans.len() == 1 && orphans[0].1.len() == 2 && orphans[0].1.iter().all(|p| p.exists()), "{orphans:?}");
    }

    #[test]
    fn notebooks_have_records_too() {
        let dir = tempfile::tempdir().unwrap();
        let old = old_state();
        let mut n = Notes::open(Notes::file(dir.path()), "obsidian");
        n.take_old(old.get("sent"), old.get("edit_base")).unwrap();
        n.notebooks = serde_json::from_value(old["notebooks"].clone()).unwrap();
        let (id, nb) = n.notebooks.iter().next().map(|(k, v)| (k.clone(), v.clone())).unwrap();
        assert!(nb.dir.is_some() && !nb.pages.is_empty(), "the fixture's notebook has pages: {nb:?}");
        n.save().unwrap();
        let file: Value = serde_json::from_slice(&std::fs::read(Notes::file(dir.path())).unwrap()).unwrap();
        let rec = file["records"].as_array().unwrap().iter().find(|r| r["notebook"] == id.as_str()).unwrap();
        assert!(rec["client"] == "obsidian" && rec.get("note").is_none() && rec["dir"] == nb.dir.clone().unwrap().as_str(), "{rec}");
        let again = Notes::open(Notes::file(dir.path()), "obsidian");
        assert!(again.notebooks == n.notebooks && again.len() == 5 && again.notebooks[&id] == nb);
        // another client does not see them, and keeps them
        let mut other = Notes::open(Notes::file(dir.path()), "paprika");
        assert!(other.notebooks.is_empty() && other.is_empty());
        other.insert("Recipes/Soup".into(), Record::default());
        other.save().unwrap();
        assert_eq!(Notes::open(Notes::file(dir.path()), "obsidian").notebooks, n.notebooks);
    }

    #[test]
    fn records_are_written_only_when_they_change() {
        let dir = tempfile::tempdir().unwrap();
        let writes = |n: &Notes| n.writes.load(std::sync::atomic::Ordering::Relaxed);
        let mut n = Notes::open(Notes::file(dir.path()), "obsidian");
        n.insert("a.md".into(), Record { key: "k-1".into(), hash: "1".into(), ..Default::default() });
        n.save().unwrap();
        n.save().unwrap();
        assert_eq!(writes(&n), 1);
        n.get_mut("a.md").unwrap().hash = "2".into();
        n.save().unwrap();
        assert_eq!(writes(&n), 2);
        // opened again, the file as it is counts as written
        let mut again = Notes::open(Notes::file(dir.path()), "obsidian");
        again.save().unwrap();
        assert!(writes(&again) == 0 && again["a.md"].hash == "2");
        again.text.insert("a.md".into(), "agreed".into());
        again.save().unwrap();
        assert_eq!(writes(&again), 1);
    }

    #[test]
    fn a_file_that_cannot_be_read_is_not_taken_for_empty() {
        let dir = tempfile::tempdir().unwrap();
        let path = Notes::file(dir.path());
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        for broken in ["{\"version\": 1, \"records\": [{\"client\"", "", "[]", "{\"version\": 1}"] {
            std::fs::write(&path, broken).unwrap();
            let mut n = Notes::open(path.clone(), "obsidian");
            assert!(n.unreadable().is_some_and(|why| why.contains("records.json") && why.contains("left as it is")), "{broken}");
            n.insert("a.md".into(), Record::default());
            assert!(n.save().is_err());
            assert_eq!(std::fs::read_to_string(&path).unwrap(), broken, "the file is not written over");
        }
        std::fs::remove_file(&path).unwrap();
        assert!(Notes::open(path, "obsidian").unreadable().is_none(), "no file is a new start");
    }

    #[test]
    fn other_clients_and_later_files_are_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let path = Notes::file(dir.path());
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, json!({"version": 1, "records": [{"client": "other", "note": "a", "key": "k1", "extra": true}, {"client": "obsidian", "note": "b.md", "key": "k2", "path": "Obsidian/b", "agreed": "B"}]}).to_string()).unwrap();
        let mut n = Notes::open(path.clone(), "obsidian");
        assert!(n.len() == 1 && n["b.md"].key == "k2" && n.text["b.md"] == "B");
        n.insert("c.md".into(), Record { path: "Obsidian/c".into(), ..Default::default() });
        n.save().unwrap();
        let v: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        let recs = v["records"].as_array().unwrap();
        assert!(recs.len() == 3 && recs.iter().any(|r| r["client"] == "other" && r["extra"] == true), "{v}");

        std::fs::write(&path, json!({"version": VERSION + 1, "records": []}).to_string()).unwrap();
        let n = Notes::open(path.clone(), "obsidian");
        assert!(n.save().is_err(), "a later server's file is not written over");
    }
}
