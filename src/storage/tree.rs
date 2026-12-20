//! Sync 1.5 hash tree: the root index lists documents, every document index lists its files.
//! Index line: `hash:type:name:subfiles:size`. Schema "3" has only entry lines, schema "4" adds a summary line.

use super::blob::UserBlobs;
use crate::util::{lenient_bool, lenient_i64, lenient_string, null_default};
use anyhow::{anyhow, bail, Result};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::Path;

pub const SCHEMA_V3: &str = "3";
pub const SCHEMA_V4: &str = "4";

pub const DOCUMENT_TYPE: &str = "DocumentType";
pub const COLLECTION_TYPE: &str = "CollectionType";

pub const METADATA_EXT: &str = ".metadata";
pub const CONTENT_EXT: &str = ".content";

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct HashEntry {
    #[serde(rename = "Hash", default)]
    pub hash: String,
    #[serde(rename = "Type", default)]
    pub typ: String,
    #[serde(rename = "EntryName", default)]
    pub entry_name: String,
    #[serde(rename = "Subfiles", default)]
    pub subfiles: i64,
    #[serde(rename = "Size", default)]
    pub size: i64,
}

impl HashEntry {
    pub fn is_metadata(&self) -> bool {
        self.entry_name.ends_with(METADATA_EXT)
    }
    pub fn is_content(&self) -> bool {
        self.entry_name.ends_with(CONTENT_EXT)
    }
}

/// The `.metadata` file of a document.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct MetadataFile {
    #[serde(rename = "visibleName", default, deserialize_with = "lenient_string")]
    pub document_name: String,
    #[serde(rename = "type", default, deserialize_with = "lenient_string")]
    pub collection_type: String,
    #[serde(default, deserialize_with = "lenient_string")]
    pub parent: String,
    #[serde(rename = "createdTime", default, deserialize_with = "lenient_string")]
    pub created_time: String,
    #[serde(rename = "lastModified", default, deserialize_with = "lenient_string")]
    pub last_modified: String,
    #[serde(rename = "lastOpened", default, deserialize_with = "lenient_string")]
    pub last_opened: String,
    #[serde(rename = "lastOpenedPage", default, deserialize_with = "lenient_i64")]
    pub last_opened_page: i64,
    #[serde(default, deserialize_with = "lenient_i64")]
    pub version: i64,
    #[serde(default, deserialize_with = "lenient_bool")]
    pub pinned: bool,
    #[serde(default, deserialize_with = "lenient_bool")]
    pub synced: bool,
    #[serde(default, deserialize_with = "lenient_bool")]
    pub modified: bool,
    #[serde(default, deserialize_with = "lenient_bool")]
    pub deleted: bool,
    #[serde(rename = "metadatamodified", default, deserialize_with = "lenient_bool")]
    pub metadata_modified: bool,
}

/// Fields of a document's metadata this server has seen documented. The tablet keeps the whole file as it sent it;
/// a field not in this list is logged once (with its value), so a behaviour of a new software version, such as how
/// a document archived on the tablet is marked, shows in the log of a device test before the server acts on it.
const KNOWN_METADATA: [&str; 17] = [
    "visibleName", "type", "parent", "createdTime", "lastModified", "lastOpened", "lastOpenedPage", "version", "pinned",
    "synced", "modified", "deleted", "metadatamodified", "new", "source", "tags", "deletedTime",
];

/// What changed between two versions of a document's metadata, as "field: old -> new" (for the debug log: how the
/// tablet marks what it does to a document, such as archiving it, shows there).
fn metadata_changes(old: &MetadataFile, new: &MetadataFile) -> Vec<String> {
    let (Ok(serde_json::Value::Object(a)), Ok(serde_json::Value::Object(b))) = (serde_json::to_value(old), serde_json::to_value(new)) else { return vec![] };
    b.iter().filter(|(k, v)| a.get(*k) != Some(*v)).map(|(k, v)| format!("{k}: {} -> {v}", a.get(k).unwrap_or(&serde_json::Value::Null))).collect()
}

fn note_new_fields(content: &[u8]) {
    use std::sync::{Mutex, OnceLock};
    static SEEN: OnceLock<Mutex<std::collections::HashSet<String>>> = OnceLock::new();
    let Ok(serde_json::Value::Object(map)) = serde_json::from_slice::<serde_json::Value>(content) else { return };
    let seen = SEEN.get_or_init(Default::default);
    for (k, v) in map {
        if KNOWN_METADATA.contains(&k.as_str()) {
            continue;
        }
        if seen.lock().map(|mut s| s.insert(k.clone())).unwrap_or(false) {
            let shown: String = v.to_string().chars().take(80).collect();
            tracing::info!("document metadata has a field this server does not know: {k} = {shown}");
        }
    }
}

/// Milliseconds since the epoch as a string, the tablet's timestamp format.
pub fn now_millis() -> String {
    chrono::Utc::now().timestamp_millis().to_string()
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct HashDoc {
    #[serde(rename = "Files", default, deserialize_with = "null_default")]
    pub files: Vec<HashEntry>,
    #[serde(flatten)]
    pub entry: HashEntry,
    #[serde(flatten)]
    pub meta: MetadataFile,
    #[serde(rename = "PayloadType", default)]
    pub payload_type: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct HashTree {
    #[serde(rename = "Hash", default)]
    pub hash: String,
    #[serde(rename = "Generation", default)]
    pub generation: i64,
    #[serde(rename = "Docs", default, deserialize_with = "null_default")]
    pub docs: Vec<HashDoc>,
    #[serde(rename = "SchemaVersion", default)]
    pub schema_version: String,
}

#[derive(Debug)]
pub struct DocumentExists {
    pub doc_id: String,
    pub name: String,
}
impl std::fmt::Display for DocumentExists {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "document {:?} already exists (id: {})", self.name, self.doc_id)
    }
}
impl std::error::Error for DocumentExists {}

fn fields(line: &str) -> Vec<&str> {
    line.split(':').filter(|f| !f.is_empty()).collect()
}

fn parse_entry(line: &str) -> Result<HashEntry> {
    let f = fields(line);
    if f.len() != 5 {
        bail!("parseEntry: wrong number of fields {}", f.len());
    }
    Ok(HashEntry {
        hash: f[0].into(),
        typ: f[1].into(),
        entry_name: f[2].into(),
        subfiles: f[3].parse().map_err(|e| anyhow!("cannot read subfiles {line} {e}"))?,
        size: f[4].parse().map_err(|e| anyhow!("cannot read size {line} {e}"))?,
    })
}

pub fn parse_index(data: &[u8]) -> Result<Vec<HashEntry>> {
    let text = String::from_utf8_lossy(data);
    let mut lines = text.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l));
    let schema = lines.next().unwrap_or("");
    let mut expected = None;
    match schema {
        SCHEMA_V4 => {
            let summary = lines.next().ok_or_else(|| anyhow!("expecting v4 summary line after schema version"))?;
            let f = fields(summary);
            if f.len() != 4 {
                bail!("invalid v4 summary line, expected 4 fields, got {}", f.len());
            }
            expected = Some(f[2].parse::<usize>().map_err(|e| anyhow!("cannot parse entry count: {e}"))?);
            f[3].parse::<i64>().map_err(|e| anyhow!("cannot parse total size: {e}"))?;
        }
        SCHEMA_V3 => {}
        other => bail!("parseIndex unknown schema: {other}"),
    }
    let mut entries = Vec::new();
    for line in lines {
        if line.is_empty() {
            continue;
        }
        entries.push(parse_entry(line).map_err(|e| anyhow!("cant parse line '{line}', {e}"))?);
    }
    if let Some(n) = expected {
        if n != entries.len() {
            bail!("v4 index entry count mismatch: expected {n}, got {}", entries.len());
        }
    }
    Ok(entries)
}

impl HashDoc {
    /// Whether this is a PDF or an ebook whose file the server does not have: its .content names the kind, and its
    /// index has no .pdf or .epub. A reMarkable sends such a document when it holds it only as its name (offloaded to
    /// the cloud) and had not synced when this server took it off.
    pub fn lacks_its_file(&self) -> bool {
        self.lacks_content() || matches!(self.payload_type.as_str(), "pdf" | "epub") && !self.files.iter().any(|f| f.entry_name.ends_with(&format!(".{}", self.payload_type)))
    }

    /// The tablet's pictures of this document's pages (`<id>.thumbnails/<page id>.png`), by page id.
    pub fn thumbnails(&self) -> impl Iterator<Item = (&str, &HashEntry)> {
        let dir = format!("{}.thumbnails/", self.entry.entry_name);
        self.files.iter().filter_map(move |f| {
            let page = f.entry_name.strip_prefix(dir.as_str())?.strip_suffix(".png")?;
            (!page.is_empty() && !page.contains('/')).then_some((page, f))
        })
    }

    /// Whether the web ui may ask for a picture of the first page: the tablet stored pictures of its pages, or it is a
    /// notebook with a written page (drawn when asked). Read from the index alone; the answer may still be none.
    pub fn may_have_first_page_picture(&self) -> bool {
        self.thumbnails().next().is_some() || self.payload_type == "notebook" && self.files.iter().any(|f| f.entry_name.ends_with(".rm"))
    }

    /// Whether this is a document (not a folder) whose index has no .content: its name alone, with nothing to show.
    pub fn lacks_content(&self) -> bool {
        self.meta.collection_type == DOCUMENT_TYPE && !self.files.iter().any(|f| f.is_content())
    }

    /// The kind shown to users: "empty" for a PDF or an ebook whose file the server does not have.
    pub fn shown_type(&self) -> String {
        if self.lacks_its_file() {
            "empty".into()
        } else {
            self.payload_type.clone()
        }
    }

    /// Size shown to users: the index size, or the sum of the files when the tablet wrote 0 (upstream issue #349).
    pub fn display_size(&self) -> i64 {
        if self.entry.size > 0 {
            self.entry.size
        } else {
            self.files.iter().map(|f| f.size).sum()
        }
    }

    fn read_metadata(&mut self, e: &HashEntry, r: &UserBlobs) -> Result<()> {
        if e.is_metadata() {
            let content = r.read(&e.hash)?;
            note_new_fields(&content);
            let new: MetadataFile = serde_json::from_slice(&content).unwrap_or_else(|err| {
                tracing::warn!("cannot read metadata {} {err}", e.hash);
                MetadataFile::default()
            });
            if !self.meta.document_name.is_empty() {
                let changes = metadata_changes(&self.meta, &new);
                if !changes.is_empty() {
                    tracing::debug!("metadata of {:?} changed: {}", new.document_name, changes.join(", "));
                }
            }
            self.meta = new;
        } else if e.is_content() {
            let content = r.read(&e.hash)?;
            let v: serde_json::Value = serde_json::from_slice(&content).unwrap_or_else(|err| {
                tracing::warn!("cannot read content {} {err}", e.hash);
                serde_json::Value::Null
            });
            // the document's size stays the one of its root index row: `sizeInBytes` is the payload's size, which
            // the tablet does not use there
            self.payload_type = v.get("fileType").and_then(|x| x.as_str()).unwrap_or("").to_string();
        }
        Ok(())
    }

    /// Brings this document in line with the root index entry `e`.
    pub fn mirror(&mut self, e: &HashEntry, r: &UserBlobs) -> Result<()> {
        self.entry = e.clone();
        let entries = parse_index(&r.read(&e.hash)?)?;
        let new: HashMap<&str, &HashEntry> = entries.iter().map(|e| (e.entry_name.as_str(), e)).collect();
        let mut head: Vec<HashEntry> = Vec::new();
        let mut current: HashSet<String> = HashSet::new();
        for mut cur in std::mem::take(&mut self.files) {
            if let Some(ne) = new.get(cur.entry_name.as_str()) {
                if ne.hash != cur.hash {
                    self.read_metadata(ne, r)?;
                    cur.hash = ne.hash.clone();
                }
                cur.size = ne.size;
                current.insert(cur.entry_name.clone());
                head.push(cur);
            }
        }
        for ne in &entries {
            if !current.contains(&ne.entry_name) {
                self.read_metadata(ne, r)?;
                head.push(ne.clone());
            }
        }
        head.sort_by(|a, b| a.entry_name.cmp(&b.entry_name));
        self.files = head;
        if self.lacks_content() {
            // a document of its name only: logged with what its index holds, to find what writes one
            let names: Vec<&str> = self.files.iter().map(|f| f.entry_name.as_str()).collect();
            tracing::warn!("document {} ({:?}): its index has no .content, only {}; it is shown as empty", e.entry_name, self.meta.document_name, names.join(", "));
        }
        Ok(())
    }
}

impl HashTree {
    pub fn load(cache_file: &Path) -> HashTree {
        match std::fs::read(cache_file) {
            Ok(b) => serde_json::from_slice(&b).unwrap_or_else(|_| {
                tracing::warn!("cached tree corrupt, returning empty tree");
                HashTree::default()
            }),
            Err(_) => HashTree::default(),
        }
    }

    pub fn save(&self, cache_file: &Path) -> Result<()> {
        // a name of its own, so that two writers never rename each other's file
        let name = cache_file.file_name().and_then(|n| n.to_str()).unwrap_or(".tree");
        let tmp = cache_file.with_file_name(format!("{name}.{}.tmp", uuid::Uuid::new_v4()));
        std::fs::write(&tmp, serde_json::to_vec_pretty(self)?)?;
        std::fs::rename(&tmp, cache_file)?;
        Ok(())
    }

    pub fn find_doc(&self, id: &str) -> Result<&HashDoc> {
        self.docs.iter().find(|d| d.entry.entry_name == id).ok_or_else(|| anyhow!("treedoc '{id}' not found"))
    }

    /// Updates the cached tree from what the devices uploaded. Returns true when something changed.
    pub fn mirror(&mut self, r: &UserBlobs) -> Result<bool> {
        let (root_hash, gen) = r.root_index()?;
        if root_hash.is_empty() {
            tracing::debug!("empty root hash, empty cloud?");
            // an empty tree belongs to no root: a root that comes back is read in full
            self.docs.clear();
            self.hash.clear();
            self.generation = gen;
            return Ok(false);
        }
        if root_hash == self.hash {
            if gen != self.generation {
                self.generation = gen;
                return Ok(true);
            }
            return Ok(false);
        }
        let entries = parse_index(&r.read(&root_hash)?)?;
        let new: HashMap<&str, &HashEntry> = entries.iter().map(|e| (e.entry_name.as_str(), e)).collect();
        let mut head: Vec<HashDoc> = Vec::new();
        let mut current: HashSet<String> = HashSet::new();
        for mut doc in std::mem::take(&mut self.docs) {
            if let Some(e) = new.get(doc.entry.entry_name.as_str()) {
                if e.hash != doc.entry.hash {
                    if let Err(err) = doc.mirror(e, r) {
                        tracing::warn!("cannot mirror doc {}: {err}", doc.entry.entry_name);
                    }
                } else {
                    // a cache written by an older version may hold a wrong size; the device's row is right
                    doc.entry.size = e.size;
                }
                current.insert(doc.entry.entry_name.clone());
                if !doc.meta.deleted {
                    head.push(doc);
                }
            }
        }
        for e in &entries {
            if !current.contains(&e.entry_name) {
                let mut doc = HashDoc::default();
                if let Err(err) = doc.mirror(e, r) {
                    tracing::warn!("cannot mirror new doc {}: {err}", e.entry_name);
                }
                if !doc.meta.deleted {
                    head.push(doc);
                }
            }
        }
        head.sort_by(|a, b| a.entry.entry_name.cmp(&b.entry.entry_name));
        self.docs = head;
        self.generation = gen;
        self.hash = root_hash;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn index_v3_and_v4() {
        let h = "a".repeat(64);
        let v3 = format!("3\n{h}:80000000:doc1:2:10\n");
        let e = parse_index(v3.as_bytes()).unwrap();
        assert_eq!(e.len(), 1);
        assert_eq!((e[0].entry_name.as_str(), e[0].subfiles, e[0].size), ("doc1", 2, 10));
        let v4 = format!("4\n0:.:1:10\n{h}:80000000:doc1:2:10\n");
        assert_eq!(parse_index(v4.as_bytes()).unwrap(), e);
        assert!(parse_index(format!("4\n0:.:2:10\n{h}:0:x:0:1\n").as_bytes()).is_err());
        assert!(parse_index(b"5\n").is_err());
    }

    #[test]
    fn lenient_metadata() {
        let m: MetadataFile = serde_json::from_str(r#"{"visibleName":"x","type":"DocumentType","version":"3","lastOpenedPage":1.0,"deleted":false,"extra":{"a":1}}"#).unwrap();
        let mut moved = m.clone();
        moved.parent = "cloud".into();
        moved.synced = true;
        assert_eq!(metadata_changes(&m, &moved), ["parent: \"\" -> \"cloud\"", "synced: false -> true"]);
        assert!(metadata_changes(&m, &m).is_empty());
        assert_eq!((m.document_name.as_str(), m.version, m.last_opened_page), ("x", 3, 1));
    }

    #[test]
    fn cache_file_is_go_compatible() {
        let go = r#"{"Hash":"h","Generation":3,"Docs":[{"Files":[{"Hash":"f","Type":"0","EntryName":"d.metadata","Subfiles":0,"Size":5}],"Hash":"dh","Type":"80000000","EntryName":"d","Subfiles":1,"Size":5,"visibleName":"Name","type":"DocumentType","parent":"","createdTime":"1","lastModified":"2","lastOpened":"","lastOpenedPage":0,"version":1,"pinned":false,"synced":true,"modified":false,"deleted":false,"metadatamodified":false,"PayloadType":"pdf"}],"SchemaVersion":"3"}"#;
        let t: HashTree = serde_json::from_str(go).unwrap();
        assert_eq!(t.docs[0].entry.typ, "80000000");
        assert_eq!(t.docs[0].meta.collection_type, "DocumentType");
        assert_eq!(t.docs[0].files[0].entry_name, "d.metadata");
        let back: serde_json::Value = serde_json::to_value(&t).unwrap();
        assert_eq!(back, serde_json::from_str::<serde_json::Value>(go).unwrap());
        let empty: HashTree = serde_json::from_str(r#"{"Hash":"","Generation":0,"Docs":null,"SchemaVersion":""}"#).unwrap();
        assert!(empty.docs.is_empty());
    }
}
