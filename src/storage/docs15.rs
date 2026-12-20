//! Server side edits of a sync 1.5 account (uploads, folders, rename/move, delete) done from the web ui.

use super::remote::StoreRemote;
use super::tree::{self, MetadataFile};
use super::{create_content, ext_of, Document, Storage, EPUB_EXT, PDF_EXT, RMDOC_EXT};
use rmapi::sync::index::FILE_TYPE;
use rmapi::sync::{Doc, Entry, Remote};
use anyhow::{anyhow, bail, Result};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::Path;

/// Most entries an imported `.rmdoc` may hold: a notebook of thousands of pages has two or three per page.
pub const RMDOC_MAX_ENTRIES: usize = 20_000;
/// Most bytes an imported `.rmdoc` may unpack to, the library's cap (8 MB in tests).
pub const RMDOC_MAX_UNPACKED: u64 = if cfg!(test) { 8 << 20 } else { rmapi::upload::MAX_UNZIPPED };
/// Most bytes of the files of an imported `.rmdoc` that are read into memory: its `.metadata`, its `.content` and
/// the files of a folder beside it (`<id>.thumbnails/`), which the library takes only that way.
const RMDOC_MAX_IN_MEMORY: u64 = 64 << 20;

/// Most bytes of a page picture the web ui is sent: the tablet's own are a few tens of kilobytes.
pub const THUMBNAIL_MAX: u64 = 512 << 10;
/// Most bytes of a notebook page drawn for its row: a page of a few thousand strokes is well under it.
pub const PAGE_MAX: u64 = 4 << 20;
/// Most bytes of a drawn page sent to the web ui; a larger one keeps the plain tile.
pub const DRAWN_MAX: u64 = 2 << 20;

/// Where a document's first-page picture comes from, by the hash of the file it is made from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FirstPage {
    /// The tablet's own picture of the page (a PNG).
    Stored(String),
    /// The page itself (`.rm`), drawn here.
    Drawn(String),
}

impl FirstPage {
    /// The validator of the picture: the file's hash, and for a drawn page also the drawing's version and the fonts
    /// its typed text is set in, so a change to how pages are drawn, or a font added in Settings, gives every row a
    /// new picture.
    pub fn etag(&self) -> String {
        match self {
            FirstPage::Stored(h) => format!("\"{h}\""),
            FirstPage::Drawn(h) => format!("\"ink2-{}-{h}\"", crate::pages::fonts().tag()),
        }
    }
}

/// Most bytes of a `.content` read to find a document's first page.
const CONTENT_MAX: u64 = 4 << 20;

/// A document id as the tablet makes them (a UUID) or this server's tests do: 1 to 64 letters, digits and dashes.
pub fn is_document_id(id: &str) -> bool {
    (1..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// `name` is a file of document `id`: `<id>.<ext>`, or `<id>/<path>` or `<id>.<ext>/<path>` with plain components.
fn is_file_of(id: &str, name: &str) -> bool {
    let Some(rest) = name.strip_prefix(id) else { return false };
    let (head, path) = match rest.split_once('/') {
        Some((h, p)) => (h, Some(p)),
        None => (rest, None),
    };
    let plain = |c: &str| !c.is_empty() && c != "." && c != ".." && !c.contains(['\\', ':']);
    let head_ok = match head.strip_prefix('.') {
        Some(ext) => plain(ext),
        None => head.is_empty() && path.is_some(),
    };
    head_ok
        && path.is_none_or(|p| p.split('/').all(plain))
        && !name.chars().any(|c| c.is_control())
}

fn hash_file(path: &Path) -> Result<(String, i64)> {
    let mut f = std::fs::File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    let mut size = 0i64;
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
        size += n as i64;
    }
    Ok((hex::encode(h.finalize()), size))
}

fn new_metadata(name: &str, typ: &str, parent: &str) -> MetadataFile {
    let now = tree::now_millis();
    MetadataFile {
        document_name: name.into(),
        collection_type: typ.into(),
        parent: parent.into(),
        version: 1,
        created_time: now.clone(),
        last_modified: now,
        synced: true,
        metadata_modified: true,
        ..Default::default()
    }
}

/// A remote that keeps every blob but a document index: a document is built with it, and its index is then stored
/// by [`store_own_index`] under a name of its own.
struct NoIndex<'a>(&'a dyn Remote);

impl Remote for NoIndex<'_> {
    fn get_root(&self) -> rmapi::Result<rmapi::sync::RootInfo> {
        self.0.get_root()
    }
    fn put_root(&self, hash: &str, generation: i64, broadcast: bool) -> rmapi::Result<i64> {
        self.0.put_root(hash, generation, broadcast)
    }
    fn get_blob(&self, hash: &str, filename: &str) -> rmapi::Result<Vec<u8>> {
        self.0.get_blob(hash, filename)
    }
    fn put_blob(&self, hash: &str, filename: &str, data: &[u8]) -> rmapi::Result<()> {
        if filename.ends_with(".docSchema") { Ok(()) } else { self.0.put_blob(hash, filename, data) }
    }
}

/// Most times a document's `lastModified` moves on to find a free index name.
const OWN_INDEX_TRIES: u32 = 1000;

/// Stores the index of `doc` under a name no other document's index has. A schema 3 index is named by its files'
/// hashes only, so a document whose files are byte for byte another's (a copy, the same file imported twice in one
/// millisecond) would take the other one's index, and the first would then list the copy's files. Such a document's
/// `.metadata` gets a `lastModified` one millisecond later until the name is free, or holds this index's rows.
pub(crate) fn store_own_index(doc: &mut Doc, r: &dyn Remote) -> rmapi::Result<()> {
    for _ in 0..OWN_INDEX_TRIES {
        let mut files = doc.files.clone();
        let (bytes, hash) = rmapi::sync::Index::serialize(rmapi::sync::Schema::V3, &mut files)?;
        let taken = r.get_blob(&hash, &format!("{}.docSchema", doc.id())).is_ok_and(|old| old != bytes && !super::blob::same_rows(&old, &bytes));
        if !taken {
            return doc.store_index(r);
        }
        let next = doc.metadata.last_modified_ms().unwrap_or_else(|| chrono::Utc::now().timestamp_millis()) + 1;
        let mut m = doc.metadata.0.clone();
        m.set("lastModified", next.to_string());
        doc.put_file(r, &format!("{}{}", doc.id(), tree::METADATA_EXT), &m.to_bytes())?;
    }
    Err(rmapi::Error::Invalid(format!("document {}: no free index name", doc.id())))
}

impl Storage {
    /// Gives a new account an empty but valid root index, in the configured schema. A root created concurrently is
    /// kept.
    pub fn create_empty_root(&self, uid: &str) -> Result<()> {
        // an account that had a root never gets an empty one: `read_root` brings back the newest root of its
        // history whose index is stored, and when none is, the owner decides (`root history`, `root rollback`)
        if self.read_root(uid)?.0.is_empty() && self.has_root_history(uid)? {
            bail!("the root of {uid} is missing and no root of its history is stored; see `root history {uid}`");
        }
        let mut exists = false;
        let res = self.commit(uid, None, |t, _| {
            exists = !t.hash.is_empty();
            if exists {
                return Err(rmapi::Error::Invalid("the account has a root".into()));
            }
            Ok(())
        });
        if exists {
            Ok(())
        } else {
            res
        }
    }

    /// Adds a document whose blobs are stored. A document with the same id is refused with `DocumentExists`.
    fn insert_doc(&self, uid: &str, doc: Doc) -> Result<()> {
        let mut exists = None;
        let res = self.commit(uid, None, |t, _| {
            if let Some(d) = t.doc(doc.id()) {
                exists = Some(d.metadata.visible_name().to_string());
            }
            t.insert(doc.clone())
        });
        match exists {
            Some(name) => Err(tree::DocumentExists { doc_id: doc.id().to_string(), name }.into()),
            None => res,
        }
    }

    /// Creates a document from an uploaded pdf, epub or rmdoc (at `payload`, which is consumed).
    pub fn create_blob_document(&self, uid: &str, filename: &str, parent: &str, payload: &Path) -> Result<Document> {
        let ext = ext_of(filename).to_string();
        if ext == RMDOC_EXT {
            // read from the file, not taken into memory whole
            let done = std::fs::File::open(payload).map_err(anyhow::Error::from).and_then(|f| self.import_rmdoc(uid, parent, std::io::BufReader::new(f), None));
            let _ = std::fs::remove_file(payload);
            return done;
        }
        if ext != PDF_EXT && ext != EPUB_EXT {
            bail!("unsupported extension: {ext}");
        }
        let doc_id = uuid::Uuid::new_v4().to_string();
        let doc_name = filename.strip_suffix(&ext).unwrap_or(filename);
        let r = StoreRemote::new(self, uid, None);
        let metadata = serde_json::to_vec(&new_metadata(doc_name, tree::DOCUMENT_TYPE, parent))?;
        let content = create_content(&ext).into_bytes();
        let mut doc = Doc::from_files(
            &NoIndex(&r),
            &doc_id,
            vec![(format!("{doc_id}{}", tree::METADATA_EXT), metadata), (format!("{doc_id}{}", tree::CONTENT_EXT), content)],
        )?;
        // the payload is moved into the store, not read into memory
        let (payload_hash, size) = hash_file(payload)?;
        self.store_blob_file(uid, &payload_hash, payload)?;
        doc.add_stored(Entry { hash: payload_hash, kind: FILE_TYPE.into(), id: format!("{doc_id}{ext}"), subfiles: 0, size: size as u64 })?;
        store_own_index(&mut doc, &r)?;
        self.insert_doc(uid, doc)?;
        Ok(Document { id: doc_id, typ: tree::DOCUMENT_TYPE.into(), parent: parent.into(), name: doc_name.into(), version: 1 })
    }

    /// Imports an `.rmdoc` archive (a zip of the document's files, as exported by the tablet or this server).
    /// With `new_id` the document is imported as a copy under that id (its files are renamed to match).
    /// It goes into `parent`; with none, into the folder its own metadata names when that is a folder of the user's
    /// library, else to the top level (a folder of the tablet or account it came from would make it an orphan, which
    /// is shown in the trash and removed with it).
    pub fn create_from_rmdoc(&self, uid: &str, parent: &str, data: &[u8], new_id: Option<&str>) -> Result<Document> {
        self.import_rmdoc(uid, parent, std::io::Cursor::new(data), new_id)
    }

    /// [`Self::create_from_rmdoc`] from any reader. The archive is checked before anything is stored: one document
    /// id of letters, digits and dashes, every entry a file of that document, at most [`RMDOC_MAX_ENTRIES`] entries
    /// and [`RMDOC_MAX_UNPACKED`] bytes unpacked. Its files go to the blob store one at a time; only the
    /// `.metadata`, the `.content` and the files of a folder beside them are held in memory.
    pub(crate) fn import_rmdoc<R: Read + std::io::Seek>(&self, uid: &str, parent: &str, reader: R, new_id: Option<&str>) -> Result<Document> {
        let mut zr = zip::ZipArchive::new(reader)?;
        if zr.len() > RMDOC_MAX_ENTRIES {
            bail!("rmdoc: more than {RMDOC_MAX_ENTRIES} entries");
        }
        // the names and the sizes the archive states, before anything is unpacked
        let mut names: Vec<(usize, String)> = Vec::new();
        let mut stated = 0u64;
        for i in 0..zr.len() {
            let f = zr.by_index_raw(i)?;
            if f.is_dir() {
                continue;
            }
            let name = f.name()?.to_string();
            if name.chars().any(|c| c.is_control()) {
                bail!("rmdoc: invalid entry name {name:?}");
            }
            stated = stated.saturating_add(f.size());
            if stated > RMDOC_MAX_UNPACKED {
                bail!("rmdoc: archive too large");
            }
            names.push((i, name));
        }
        let tops: Vec<&str> = names.iter().map(|(_, n)| n.as_str()).filter(|n| !n.contains('/') && n.ends_with(tree::METADATA_EXT)).collect();
        let [meta_name] = tops[..] else { bail!("rmdoc: the archive must hold one .metadata file, it holds {}", tops.len()) };
        let old_id = meta_name.trim_end_matches(tree::METADATA_EXT).to_string();
        let doc_id = new_id.map(str::to_string).unwrap_or_else(|| old_id.clone());
        for id in [&old_id, &doc_id] {
            if !is_document_id(id) {
                bail!("rmdoc: invalid document id {id:?}");
            }
        }
        let renamed = |n: &str| match n.strip_prefix(old_id.as_str()) {
            Some(rest) => format!("{doc_id}{rest}"),
            None => n.to_string(),
        };
        let meta_name = format!("{doc_id}{}", tree::METADATA_EXT);
        let content_name = format!("{doc_id}{}", tree::CONTENT_EXT);
        for (_, n) in &names {
            let n = renamed(n);
            if !is_file_of(&doc_id, &n) || (n.contains('/') && (n.ends_with(tree::METADATA_EXT) || n.ends_with(tree::CONTENT_EXT))) {
                bail!("rmdoc: {n:?} is not a file of document {doc_id}");
            }
        }

        // unpack: the two parsed files into memory, every other file into the blob store
        let mut parsed: Vec<(String, Vec<u8>)> = Vec::new();
        let mut stored: Vec<Entry> = Vec::new();
        let (mut total, mut in_memory) = (0u64, 0u64);
        for (i, name) in &names {
            let name = renamed(name);
            let mut f = zr.by_index(*i)?;
            let left = RMDOC_MAX_UNPACKED - total;
            if name == meta_name || name == content_name || !name[doc_id.len()..].starts_with('/') {
                let room = left.min(RMDOC_MAX_IN_MEMORY - in_memory);
                let mut buf = Vec::new();
                (&mut f).take(room + 1).read_to_end(&mut buf)?;
                if buf.len() as u64 > room {
                    bail!("rmdoc: archive too large");
                }
                total += buf.len() as u64;
                in_memory += buf.len() as u64;
                parsed.push((name, buf));
            } else {
                let tmp = self.temp_path(uid)?;
                let unpacked = (|| -> Result<(String, u64)> {
                    let mut out = std::fs::File::create(&tmp)?;
                    let mut h = Sha256::new();
                    let mut buf = vec![0u8; 1 << 16];
                    let mut size = 0u64;
                    let mut src = (&mut f).take(left + 1);
                    loop {
                        let n = src.read(&mut buf)?;
                        if n == 0 {
                            break;
                        }
                        size += n as u64;
                        if size > left {
                            bail!("rmdoc: archive too large");
                        }
                        h.update(&buf[..n]);
                        out.write_all(&buf[..n])?;
                    }
                    out.flush()?;
                    Ok((hex::encode(h.finalize()), size))
                })();
                let (hash, size) = match unpacked {
                    Ok(x) => x,
                    Err(e) => {
                        let _ = std::fs::remove_file(&tmp);
                        return Err(e);
                    }
                };
                total += size;
                self.store_blob_file(uid, &hash, &tmp)?;
                stored.push(Entry { hash, kind: FILE_TYPE.into(), id: name, subfiles: 0, size });
            }
        }

        let meta_bytes = parsed.iter().find(|(n, _)| *n == meta_name).map(|(_, b)| b.clone()).ok_or_else(|| anyhow!("rmdoc: no .metadata file found in archive"))?;
        let mut metadata: MetadataFile = serde_json::from_slice(&meta_bytes)?;
        let parent = if !parent.is_empty() {
            parent.to_string()
        } else {
            let own = metadata.parent.as_str();
            let known = !own.is_empty()
                && own != TRASH
                && self.cached_tree(uid).is_ok_and(|t| t.find_doc(own).is_ok_and(|d| d.meta.collection_type == tree::COLLECTION_TYPE));
            if known { own.to_string() } else { String::new() }
        };
        let moved = parent != metadata.parent;
        if moved || new_id.is_some() {
            let mut v: serde_json::Value = serde_json::from_slice(&meta_bytes)?;
            if moved {
                // the stored metadata carries the new parent, so the tablet files it where the user dropped it
                metadata.parent = parent.clone();
                v["parent"] = serde_json::Value::String(parent);
            }
            if new_id.is_some() {
                // a copy is a document of its own from now: its metadata differs from the original's, and so does
                // the hash of its index, which is made of the hashes of its files only (with the same files the
                // copy's index would be stored under the original's hash and replace it)
                let now = chrono::Utc::now().timestamp_millis().to_string();
                v["createdTime"] = serde_json::Value::String(now.clone());
                v["lastModified"] = serde_json::Value::String(now);
            }
            let out = serde_json::to_vec(&v)?;
            parsed.iter_mut().find(|(n, _)| *n == meta_name).expect("the metadata is one of the files").1 = out;
        }
        let r = StoreRemote::new(self, uid, None);
        let mut doc = Doc::from_files(&NoIndex(&r), &doc_id, parsed)?;
        for e in stored {
            doc.add_stored(e)?;
        }
        store_own_index(&mut doc, &r)?;
        self.insert_doc(uid, doc)?;
        Ok(Document { id: doc_id, typ: metadata.collection_type, parent: metadata.parent, name: metadata.document_name, version: 1 })
    }

    pub fn create_blob_folder(&self, uid: &str, name: &str, parent: &str) -> Result<Document> {
        let doc_id = uuid::Uuid::new_v4().to_string();
        let metadata = serde_json::to_vec(&new_metadata(name, tree::COLLECTION_TYPE, parent))?;
        let r = StoreRemote::new(self, uid, None);
        let mut doc = Doc::from_files(&NoIndex(&r), &doc_id, vec![(format!("{doc_id}{}", tree::METADATA_EXT), metadata)])?;
        store_own_index(&mut doc, &r)?;
        self.insert_doc(uid, doc)?;
        Ok(Document { id: doc_id, typ: tree::COLLECTION_TYPE.into(), parent: parent.into(), name: name.into(), version: 0 })
    }

    /// Rename and/or move. Unknown fields of the tablet's metadata are preserved, and so is `lastModified`.
    pub fn update_blob_document(&self, uid: &str, doc_id: &str, name: &str, parent: &str) -> Result<()> {
        self.commit(uid, None, |t, r| {
            let doc = t.doc_mut(doc_id).ok_or_else(|| rmapi::Error::NotFound(doc_id.to_string()))?;
            let mut m = doc.metadata.0.clone();
            m.set("visibleName", name);
            m.set("parent", parent);
            m.set("version", doc.metadata.version() + 1);
            doc.put_file(r, &format!("{doc_id}{}", tree::METADATA_EXT), &serde_json::to_vec(&m.0)?)?;
            store_own_index(doc, r)
        })
    }

    /// Deletes a document, or a folder with everything under it at any depth, in one commit: a folder's documents
    /// never stay behind pointing at a parent that is gone. Each entry removed is logged.
    pub fn delete_blob_document(&self, uid: &str, doc_id: &str) -> Result<()> {
        self.commit(uid, None, |t, _| {
            if t.doc(doc_id).is_none() {
                return Err(rmapi::Error::NotFound(doc_id.to_string()));
            }
            let mut ids = vec![doc_id.to_string()];
            ids.extend(subtree(t, doc_id));
            Ok(remove_logged(t, uid, &ids, "deleted"))
        })
        .map(|_: usize| ())
    }

    /// Deletes a folder only while nothing is in it (on the server's side, not as a caller last listed it): a
    /// document put there since stays, and so does the folder. Returns whether it was deleted.
    pub fn delete_empty_folder(&self, uid: &str, folder_id: &str) -> Result<bool> {
        self.commit(uid, None, |t, _| {
            if t.doc(folder_id).is_none() {
                return Err(rmapi::Error::NotFound(folder_id.to_string()));
            }
            if !subtree(t, folder_id).is_empty() {
                return Ok(false);
            }
            Ok(remove_logged(t, uid, &[folder_id.to_string()], "deleted, empty") == 1)
        })
    }

    /// Empties the trash in one commit: every entry whose parent chain reaches the trash, and every orphan, an entry
    /// whose parent chain ends at an id that is in no entry (the reMarkable shows those in its trash, and cannot
    /// delete them). Returns the ids removed; each is logged.
    pub fn empty_blob_trash(&self, uid: &str) -> Result<Vec<String>> {
        self.commit(uid, None, |t, _| {
            let ids: Vec<String> = in_trash(t).into_iter().map(|(id, _)| id).collect();
            remove_logged(t, uid, &ids, "deleted with the trash");
            Ok(ids)
        })
    }

    /// Moves a document out of the synced account into the archive (an `.rmdoc` file on the server).
    /// The tablets drop it at their next sync. Returns (name, type, size in bytes).
    pub fn archive_document(&self, uid: &str, doc_id: &str) -> Result<(String, String, i64)> {
        let tree = self.cached_tree(uid)?;
        let doc = tree.find_doc(doc_id)?;
        if doc.meta.collection_type == tree::COLLECTION_TYPE {
            bail!("folders can not be archived, archive the documents in it");
        }
        let info = (doc.meta.document_name.clone(), doc.payload_type.clone(), doc.display_size());
        let data = self.export_rmdoc(uid, doc_id)?;
        let dir = self.archive_dir(uid)?;
        std::fs::create_dir_all(&dir)?;
        let path = dir.join(format!("{}{RMDOC_EXT}", crate::util::sanitize(doc_id)));
        super::write_atomic(&path, &data)?;
        self.mirrored(&path);
        self.delete_blob_document(uid, doc_id)?;
        Ok(info)
    }

    fn archived_path(&self, uid: &str, doc_id: &str) -> Result<std::path::PathBuf> {
        let id = crate::util::sanitize(doc_id);
        if id.is_empty() {
            bail!("empty document id");
        }
        Ok(self.archive_dir(uid)?.join(format!("{id}{RMDOC_EXT}")))
    }

    /// Puts an archived document back into the account, where it was (or at the top when its folder is gone).
    pub fn restore_document(&self, uid: &str, doc_id: &str) -> Result<Document> {
        self.unarchive(uid, doc_id, "")
    }

    /// Moves an archived document into the account's trash, in one commit: it never shows in a folder on the way.
    pub fn trash_archived(&self, uid: &str, doc_id: &str) -> Result<Document> {
        self.unarchive(uid, doc_id, TRASH)
    }

    /// The archive's copy into the account, under `parent` ("" for where it was), then the copy is removed.
    fn unarchive(&self, uid: &str, doc_id: &str, parent: &str) -> Result<Document> {
        let path = self.archived_path(uid, doc_id)?;
        let file = std::fs::File::open(&path).map_err(|_| anyhow!("not in the archive"))?;
        let doc = self.import_rmdoc(uid, parent, std::io::BufReader::new(file), None)?;
        std::fs::remove_file(&path)?;
        Ok(doc)
    }

    pub fn delete_archived(&self, uid: &str, doc_id: &str) -> Result<()> {
        std::fs::remove_file(self.archived_path(uid, doc_id)?).map_err(|_| anyhow!("not in the archive"))
    }

    /// Gives another user their own copy of a document (new id, top level). Returns the copy.
    pub fn share_document(&self, owner: &str, doc_id: &str, target: &str) -> Result<Document> {
        let tree = self.cached_tree(owner)?;
        if tree.find_doc(doc_id)?.meta.collection_type == tree::COLLECTION_TYPE {
            bail!("folders can not be shared, share the documents in it");
        }
        let data = self.export_rmdoc(owner, doc_id)?;
        // the copy must not land in a folder that only exists in the owner's account
        let mut zr = zip::ZipArchive::new(std::io::Cursor::new(&data))?;
        let mut out = std::io::Cursor::new(Vec::new());
        {
            let mut zw = zip::ZipWriter::new(&mut out);
            let opts = zip::write::SimpleFileOptions::default().large_file(true);
            for i in 0..zr.len() {
                let mut f = zr.by_index(i)?;
                let name = f.name()?.to_string();
                let mut buf = Vec::new();
                f.read_to_end(&mut buf)?;
                if name.ends_with(tree::METADATA_EXT) {
                    let mut v: serde_json::Value = serde_json::from_slice(&buf)?;
                    v["parent"] = "".into();
                    v["pinned"] = false.into();
                    buf = serde_json::to_vec(&v)?;
                }
                zw.start_file(name, opts)?;
                zw.write_all(&buf)?;
            }
            zw.finish()?;
        }
        self.create_from_rmdoc(target, "", out.get_ref(), Some(&uuid::Uuid::new_v4().to_string()))
    }

    /// Zips all files of a document, the `.rmdoc` format.
    pub fn export_rmdoc(&self, uid: &str, doc_id: &str) -> Result<Vec<u8>> {
        let tree = self.cached_tree(uid)?;
        let doc = tree.find_doc(doc_id)?;
        let blobs = self.blobs(uid);
        let mut buf = std::io::Cursor::new(Vec::new());
        {
            let mut zw = zip::ZipWriter::new(&mut buf);
            let opts = zip::write::SimpleFileOptions::default().large_file(true);
            for f in &doc.files {
                zw.start_file(f.entry_name.as_str(), opts)?;
                zw.write_all(&blobs.read(&f.hash)?)?;
            }
            zw.finish()?;
        }
        Ok(buf.into_inner())
    }

    /// Where the picture of a document's first page comes from, found without reading the picture: the tablet's
    /// own stored picture of that page, else for a notebook the page itself, drawn here. A sync 1.5 tablet keeps its
    /// pictures to itself (only a `.rmdoc` from the browser brings some), so most rows are drawn. None for a PDF or
    /// an ebook without a stored picture (this server can not draw their pages) and for a first page with nothing
    /// written on it yet. Only the user's own documents are looked in.
    pub fn first_page_picture(&self, uid: &str, doc_id: &str) -> Result<Option<FirstPage>> {
        let tree = self.cached_tree(uid)?;
        let doc = tree.find_doc(doc_id)?;
        let thumbs: std::collections::HashMap<&str, &super::tree::HashEntry> = doc.thumbnails().collect();
        let notebook = doc.payload_type == "notebook";
        if thumbs.is_empty() && !notebook {
            return Ok(None);
        }
        let Some(content) = doc.files.iter().find(|f| f.is_content()) else { return Ok(None) };
        let Some(content) = self.blobs(uid).read_at_most(&content.hash, CONTENT_MAX)? else { return Ok(None) };
        let Ok(content) = rmapi::document::Content::parse(&content) else { return Ok(None) };
        let Some(first) = content.pages().into_iter().next() else { return Ok(None) };
        if let Some(entry) = thumbs.get(first.id.as_str()) {
            return Ok(Some(FirstPage::Stored(entry.hash.clone())));
        }
        let page = format!("{doc_id}/{}.rm", first.id);
        Ok(doc.files.iter().find(|f| notebook && f.entry_name == page).map(|f| FirstPage::Drawn(f.hash.clone())))
    }

    /// The picture [`Self::first_page_picture`] found, with its type: the stored PNG of at most [`THUMBNAIL_MAX`]
    /// bytes, or the page of at most [`PAGE_MAX`] bytes drawn as an SVG of at most [`DRAWN_MAX`] bytes, as the
    /// tablet's screen shows it: its typed text in the server's fonts (Settings, Drawing pages), the marks of typed
    /// text and its ink; the template is not drawn. None when it is larger, not a PNG, or not a page this server reads.
    pub fn read_first_page_picture(&self, uid: &str, which: &FirstPage) -> Result<Option<(Vec<u8>, &'static str)>> {
        let blobs = self.blobs(uid);
        match which {
            FirstPage::Stored(hash) => {
                let Some(png) = blobs.read_at_most(hash, THUMBNAIL_MAX)? else { return Ok(None) };
                Ok(png.starts_with(b"\x89PNG\r\n\x1a\n").then_some((png, "image/png")))
            }
            FirstPage::Drawn(hash) => {
                let Some(page) = blobs.read_at_most(hash, PAGE_MAX)? else { return Ok(None) };
                let fonts = crate::pages::fonts();
                let Ok(svg) = rmapi::ink::page_svg(&page, rmapi::ink::Frame::of_page(&page), &fonts) else { return Ok(None) };
                Ok((svg.len() as u64 <= DRAWN_MAX).then_some((svg.into_bytes(), "image/svg+xml")))
            }
        }
    }

    /// A PDF document's own file as the tablet uploaded it (`<id>.pdf`), for the web ui to draw its first page: the
    /// hash, the path and the size of the stored file. None for any other document, or a PDF whose file this server
    /// does not have. Only the user's own documents are looked in.
    pub fn document_pdf(&self, uid: &str, doc_id: &str) -> Result<Option<(String, std::path::PathBuf, u64)>> {
        let tree = self.cached_tree(uid)?;
        let doc = tree.find_doc(doc_id)?;
        let name = format!("{doc_id}{PDF_EXT}");
        let Some(f) = doc.files.iter().find(|f| doc.payload_type == "pdf" && f.entry_name == name) else { return Ok(None) };
        let path = self.blob_path(uid, &f.hash)?;
        match std::fs::metadata(&path) {
            Ok(m) if m.is_file() => Ok(Some((f.hash.clone(), path, m.len()))),
            _ => Ok(None),
        }
    }

    /// Renders a document to pdf (pdf payload with the annotations drawn on top).
    pub fn export_blob_pdf(&self, uid: &str, doc_id: &str) -> Result<Vec<u8>> {
        let tree = self.cached_tree(uid)?;
        let doc = tree.find_doc(doc_id)?;
        if doc.lacks_content() {
            bail!("this server has only the name of this document: the reMarkable sent it without its content or pages");
        }
        if doc.lacks_its_file() {
            bail!("this server has only the name and settings of this {}: the reMarkable sent it without its file", if doc.payload_type == "epub" { "ebook" } else { "PDF" });
        }
        let archive = crate::pages::archive_of(doc, &self.blobs(uid))?;
        crate::pages::render_pdf(&archive)
    }
}

/// The parent of an entry in the trash.
pub const TRASH: &str = "trash";
/// A parent this server's web ui wrote for the top level (as `""`) before that was fixed: still the top level.
pub const OLD_TOP: &str = "root";

/// Ids of every entry under `id`, at any depth.
fn subtree(t: &rmapi::sync::Tree, id: &str) -> Vec<String> {
    let mut children: std::collections::HashMap<&str, Vec<&str>> = std::collections::HashMap::new();
    for d in &t.docs {
        children.entry(d.metadata.parent()).or_default().push(d.id());
    }
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::from([id]);
    let mut todo = vec![id];
    while let Some(p) = todo.pop() {
        for c in children.get(p).into_iter().flatten() {
            if seen.insert(c) {
                out.push(c.to_string());
                todo.push(c);
            }
        }
    }
    out
}

/// Why an entry is in the trash, by its parent chain.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Trashed {
    /// The chain reaches the trash.
    Trash,
    /// The chain ends at an id no entry has: the reMarkable shows it in its trash.
    Orphan,
}

/// Where a parent chain ends: at the top, in the trash, at a missing id, or in a loop.
pub fn chain_end<'a>(parent_of: impl Fn(&str) -> Option<&'a str>, id: &str) -> Option<Trashed> {
    let mut at = id.to_string();
    for _ in 0..4096 {
        let Some(p) = parent_of(&at) else { return Some(Trashed::Orphan) };
        match p {
            "" | OLD_TOP => return None,
            TRASH => return Some(Trashed::Trash),
            p => at = p.to_string(),
        }
    }
    // a loop of parents: not the trash, and not taken as an orphan either; it is left as it is
    None
}

/// The entries that are in the trash, with why.
fn in_trash(t: &rmapi::sync::Tree) -> Vec<(String, Trashed)> {
    t.docs.iter().filter_map(|d| chain_end(|id| t.doc(id).map(|d| d.metadata.parent()), d.id()).map(|w| (d.id().to_string(), w))).collect()
}

/// Removes `ids` from the tree, one log line each. Returns how many were there.
fn remove_logged(t: &mut rmapi::sync::Tree, uid: &str, ids: &[String], what: &str) -> usize {
    let mut n = 0;
    for id in ids {
        if let Some(d) = t.remove(id) {
            n += 1;
            let kind = if d.metadata.is_folder() { "folder" } else { "document" };
            tracing::info!(target: crate::logging::AUDIT, "library ({uid}): {kind} {id} {what} (\"{}\", parent {:?})", d.metadata.visible_name(), d.metadata.parent());
        }
    }
    n
}

#[cfg(test)]
mod tests {
    use super::super::testutil::storage;
    use super::*;
    use rmapi::sync::index::{hash_of_hashes, sha256_hex};
    use rmapi::sync::{Index, Schema};

    fn upload(s: &Storage, name: &str, data: &[u8]) -> Document {
        let tmp = s.temp_path("u").unwrap();
        std::fs::write(&tmp, data).unwrap();
        s.create_blob_document("u", name, "", &tmp).unwrap()
    }

    /// A PDF the server has only the name and settings of (a reMarkable sends one it holds offloaded) is listed as
    /// empty, not as a PDF, and asking for its PDF says why instead of failing to draw it.
    #[test]
    fn a_pdf_without_its_file_is_shown_empty_and_says_why() {
        use std::io::{Read, Write};
        let (_d, s) = storage();
        s.create_empty_root("u").unwrap();
        let doc = upload(&s, "Whole.pdf", &crate::pages::tests::tiny_pdf(1));
        let rmdoc = s.export_rmdoc("u", &doc.id).unwrap();
        let mut zr = zip::ZipArchive::new(std::io::Cursor::new(rmdoc)).unwrap();
        let mut out = std::io::Cursor::new(Vec::new());
        let mut z = zip::ZipWriter::new(&mut out);
        for i in 0..zr.len() {
            let mut f = zr.by_index(i).unwrap();
            let name = f.name().unwrap().to_string();
            if name.ends_with(".metadata") || name.ends_with(".content") {
                let mut buf = Vec::new();
                f.read_to_end(&mut buf).unwrap();
                z.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
                z.write_all(&buf).unwrap();
            }
        }
        z.finish().unwrap();
        let husk = s.create_from_rmdoc("u", "", &out.into_inner(), Some("99999999-0000-4000-8000-000000000009")).unwrap();
        let tree = s.cached_tree("u").unwrap();
        let shown = |id: &str| tree.docs.iter().find(|d| d.entry.entry_name == id).unwrap().shown_type();
        assert_eq!((shown(&doc.id).as_str(), shown(&husk.id).as_str()), ("pdf", "empty"));
        assert!(s.export_blob_pdf("u", &doc.id).is_ok());
        let err = s.export_blob_pdf("u", &husk.id).unwrap_err().to_string();
        assert!(err.contains("only the name and settings of this PDF"), "{err}");
        // a document of its .metadata alone is shown empty too, and says why
        let mut out = std::io::Cursor::new(Vec::new());
        let mut z = zip::ZipWriter::new(&mut out);
        let mut zr = zip::ZipArchive::new(std::io::Cursor::new(s.export_rmdoc("u", &doc.id).unwrap())).unwrap();
        for i in 0..zr.len() {
            let mut f = zr.by_index(i).unwrap();
            let name = f.name().unwrap().to_string();
            if name.ends_with(".metadata") {
                let mut buf = Vec::new();
                f.read_to_end(&mut buf).unwrap();
                z.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
                z.write_all(&buf).unwrap();
            }
        }
        z.finish().unwrap();
        let name_only = s.create_from_rmdoc("u", "", &out.into_inner(), Some("99999999-0000-4000-8000-00000000000a")).unwrap();
        let tree = s.cached_tree("u").unwrap();
        let d = tree.docs.iter().find(|d| d.entry.entry_name == name_only.id).unwrap();
        assert!(d.lacks_content() && d.shown_type() == "empty", "{:?}", d.files.iter().map(|f| &f.entry_name).collect::<Vec<_>>());
        let err = s.export_blob_pdf("u", &name_only.id).unwrap_err().to_string();
        assert!(err.contains("only the name of this document"), "{err}");
    }

    /// Walks the stored blobs the way a tablet does and checks every hash.
    fn verify_account(s: &Storage) -> Vec<(String, MetadataFile)> {
        let b = s.blobs("u");
        let (root, _) = b.root_index().unwrap();
        let mut docs = Index::parse(&b.read(&root).unwrap()).unwrap().entries;
        assert_eq!(hash_of_hashes(&mut docs).unwrap(), root, "root hash");
        let mut out = Vec::new();
        for d in docs {
            let mut files = Index::parse(&b.read(&d.hash).unwrap()).unwrap().entries;
            assert_eq!(hash_of_hashes(&mut files).unwrap(), d.hash, "doc hash");
            assert_eq!(files.len() as u32, d.subfiles);
            assert_eq!(files.iter().map(|f| f.size).sum::<u64>(), d.size, "size of {} is the sum of its files", d.id);
            let mut meta = None;
            for f in files {
                let data = b.read(&f.hash).unwrap();
                assert_eq!(sha256_hex(&data), f.hash, "file hash of {}", f.id);
                assert_eq!(data.len() as u64, f.size, "file size of {}", f.id);
                if f.id.ends_with(tree::METADATA_EXT) {
                    meta = Some(serde_json::from_slice(&data).unwrap());
                }
            }
            out.push((d.id, meta.unwrap()));
        }
        out
    }

    /// The ids in the account, as a tablet reads them.
    fn ids(s: &Storage) -> std::collections::BTreeSet<String> {
        verify_account(s).into_iter().map(|(id, _)| id).collect()
    }

    #[test]
    fn a_folder_goes_with_everything_in_it_in_one_commit() {
        let (_d, s) = storage();
        let top = s.create_blob_folder("u", "Old", "").unwrap();
        let inner = s.create_blob_folder("u", "Inner", &top.id).unwrap();
        let deep = s.create_blob_folder("u", "Deep", &inner.id).unwrap();
        let a = upload(&s, "A.pdf", b"%PDF-1.4 a");
        let b = upload(&s, "B.pdf", b"%PDF-1.4 b");
        s.update_blob_document("u", &a.id, "A", &inner.id).unwrap();
        s.update_blob_document("u", &b.id, "B", &deep.id).unwrap();
        let keep = upload(&s, "Keep.pdf", b"%PDF-1.4 keep");
        let g = s.root_generation("u").unwrap();
        s.delete_blob_document("u", &top.id).unwrap();
        assert_eq!(s.root_generation("u").unwrap(), g + 1, "one root for the folder and all it held");
        assert_eq!(ids(&s), [keep.id].into(), "nothing is left pointing at a folder that is gone");
    }

    #[test]
    fn emptying_the_trash_takes_nested_folders_and_orphans_in_one_commit() {
        let (_d, s) = storage();
        // a folder in the trash with a folder and documents in it, two levels deep
        let trashed = s.create_blob_folder("u", "Trashed", "trash").unwrap();
        let inner = s.create_blob_folder("u", "Inner", &trashed.id).unwrap();
        let a = upload(&s, "A.pdf", b"%PDF-1.4 a");
        let b = upload(&s, "B.pdf", b"%PDF-1.4 b");
        s.update_blob_document("u", &a.id, "A", &trashed.id).unwrap();
        s.update_blob_document("u", &b.id, "B", &inner.id).unwrap();
        let loose = upload(&s, "Loose.pdf", b"%PDF-1.4 loose");
        s.update_blob_document("u", &loose.id, "Loose", "trash").unwrap();
        // orphans, as an earlier empty trash left them: a document and a folder with a document, whose parent is gone
        let orphan = upload(&s, "Orphan.pdf", b"%PDF-1.4 o");
        s.update_blob_document("u", &orphan.id, "Orphan", "11111111-2222-3333-4444-555555555555").unwrap();
        let lost = s.create_blob_folder("u", "Lost", "66666666-7777-8888-9999-000000000000").unwrap();
        let in_lost = upload(&s, "In lost.pdf", b"%PDF-1.4 l");
        s.update_blob_document("u", &in_lost.id, "In lost", &lost.id).unwrap();
        // what stays: the top level, a folder and what is in it, and a folder an older web ui made with the parent "root"
        let old_top = s.create_blob_folder("u", "Old top", "root").unwrap();
        let in_old_top = upload(&s, "In old top.pdf", b"%PDF-1.4 r");
        s.update_blob_document("u", &in_old_top.id, "In old top", &old_top.id).unwrap();
        let folder = s.create_blob_folder("u", "Folder", "").unwrap();
        let kept = upload(&s, "Kept.pdf", b"%PDF-1.4 k");
        s.update_blob_document("u", &kept.id, "Kept", &folder.id).unwrap();
        let top = upload(&s, "Top.pdf", b"%PDF-1.4 t");

        let g = s.root_generation("u").unwrap();
        let mut removed = s.empty_blob_trash("u").unwrap();
        removed.sort();
        let mut want = vec![trashed.id, inner.id, a.id, b.id, loose.id, orphan.id, lost.id, in_lost.id];
        want.sort();
        assert_eq!(removed, want);
        assert_eq!(s.root_generation("u").unwrap(), g + 1, "one root for the whole trash");
        assert_eq!(ids(&s), [old_top.id, in_old_top.id, folder.id, kept.id, top.id].into());
        // emptying an empty trash changes nothing
        assert!(s.empty_blob_trash("u").unwrap().is_empty());
    }

    #[test]
    fn a_folder_is_deleted_as_empty_only_while_it_is_empty() {
        let (_d, s) = storage();
        let folder = s.create_blob_folder("u", "Obsidian", "").unwrap();
        let doc = upload(&s, "New.pdf", b"%PDF-1.4 n");
        s.update_blob_document("u", &doc.id, "New", &folder.id).unwrap();
        assert!(!s.delete_empty_folder("u", &folder.id).unwrap(), "a document put in it keeps it");
        assert_eq!(ids(&s).len(), 2);
        s.delete_blob_document("u", &doc.id).unwrap();
        assert!(s.delete_empty_folder("u", &folder.id).unwrap());
        assert!(ids(&s).is_empty());
    }

    #[test]
    fn an_imported_rmdoc_whose_folder_is_not_here_goes_to_the_top_level() {
        let (_d, s) = storage();
        let folder = s.create_blob_folder("u", "Folder", "").unwrap();
        let doc = upload(&s, "Paper.pdf", b"%PDF-1.4 p");
        s.update_blob_document("u", &doc.id, "Paper", &folder.id).unwrap();
        let rmdoc = s.export_rmdoc("u", &doc.id).unwrap();
        // another account has no such folder: the top level, not an orphan in the trash
        let there = s.create_from_rmdoc("v", "", &rmdoc, None).unwrap();
        assert_eq!(there.parent, "");
        assert_eq!(s.cached_tree("v").unwrap().find_doc(&there.id).unwrap().meta.parent, "");
        // the same account still has it: a copy goes into it
        let copy = s.create_from_rmdoc("u", "", &rmdoc, Some("0f0e0d0c-0b0a-0908-0706-050403020100")).unwrap();
        assert_eq!(copy.parent, folder.id);
    }

    /// Every document's index in the root lists its own files only, and is named by them.
    fn assert_own_indexes(s: &Storage) -> usize {
        let (root, _) = s.read_root("u").unwrap();
        let ix = Index::parse(&s.read_blob("u", &root).unwrap()).unwrap();
        for e in &ix.entries {
            let mut d = Index::parse(&s.read_blob("u", &e.hash).unwrap()).unwrap();
            assert!(d.entries.iter().all(|f| f.id.starts_with(e.id.as_str())), "{} lists another document's files: {:?}", e.id, d.entries);
            assert_eq!(hash_of_hashes(&mut d.entries).unwrap(), e.hash);
        }
        ix.entries.iter().map(|e| e.hash.as_str()).collect::<std::collections::HashSet<_>>().len()
    }

    /// Two documents whose files are byte for byte the same (an archive imported twice as a copy, or a copy renamed
    /// to its original's name) each keep an index of their own; the first is never made to list the copy's files.
    #[test]
    fn documents_with_the_same_files_keep_their_own_index() {
        let (_d, s) = storage();
        let doc = upload(&s, "Paper.pdf", b"%PDF-1.4 the same");
        let rmdoc = s.export_rmdoc("u", &doc.id).unwrap();
        let a = s.create_from_rmdoc("u", "", &rmdoc, Some("0a0a0a0a-0000-4000-8000-00000000000a")).unwrap();
        let b = s.create_from_rmdoc("u", "", &rmdoc, Some("0b0b0b0b-0000-4000-8000-00000000000b")).unwrap();
        assert_eq!(assert_own_indexes(&s), 3, "three documents, three indexes");
        // a copy renamed and moved to be its original's twin keeps its own as well
        s.update_blob_document("u", &a.id, "Paper", "").unwrap();
        s.update_blob_document("u", &b.id, "Paper", "").unwrap();
        assert_eq!(assert_own_indexes(&s), 3);
        let tree = s.cached_tree("u").unwrap();
        for id in [&doc.id, &a.id, &b.id] {
            assert_eq!(tree.find_doc(id).unwrap().meta.document_name, "Paper", "{id}");
        }
    }

    /// A blob is never replaced by other bytes under its name: another document's index is refused, counted and
    /// logged; an index whose sizes change, the same bytes, and a damaged blob give way.
    #[test]
    fn a_stored_blob_keeps_its_name() {
        use super::super::blob::{taken_count, BlobError};
        let (_d, s) = storage();
        let f = sha256_hex(b"page");
        let first = format!("3\n{f}:0:a.content:0:4\n");
        let name = hash_of_hashes(&mut Index::parse(first.as_bytes()).unwrap().entries).unwrap();
        s.store_blob("u", &name, first.as_bytes()).unwrap();
        let before = taken_count();
        let other = format!("3\n{f}:0:b.content:0:4\n");
        let e = s.store_blob("u", &name, other.as_bytes()).unwrap_err();
        assert_eq!(e.downcast_ref::<BlobError>(), Some(&BlobError::Taken), "{e}");
        let tmp = s.temp_path("u").unwrap();
        std::fs::write(&tmp, &other).unwrap();
        assert!(s.store_blob_file("u", &name, &tmp).is_err(), "from a file as well");
        assert!(taken_count() >= before + 2, "each refusal is counted");
        assert_eq!(s.read_blob("u", &name).unwrap(), first.as_bytes());
        // the same rows with a corrected size, and the same bytes again
        let sized = format!("3\n{f}:0:a.content:0:9\n");
        s.store_blob("u", &name, sized.as_bytes()).unwrap();
        s.store_blob("u", &name, sized.as_bytes()).unwrap();
        assert_eq!(s.read_blob("u", &name).unwrap(), sized.as_bytes());
        // a file blob: other bytes are refused; a damaged one gives way to what its name says
        s.store_blob("u", &f, b"page").unwrap();
        assert!(s.store_blob("u", &f, b"else").is_err());
        let fix = sha256_hex(b"fix");
        s.store_blob("u", &fix, b"broken").unwrap();
        s.store_blob("u", &fix, b"fix").unwrap();
        assert_eq!(s.read_blob("u", &fix).unwrap(), b"fix");
    }

    #[test]
    fn a_parent_chain_ends_at_the_top_the_trash_or_nowhere() {
        let parents = std::collections::HashMap::from([("a", "f"), ("f", ""), ("t", "trash"), ("u", "t"), ("o", "gone"), ("x", "y"), ("y", "x"), ("r", "root"), ("in_r", "r")]);
        let end = |id| chain_end(|p| parents.get(p).copied(), id);
        assert_eq!((end("a"), end("t"), end("u"), end("o")), (None, Some(Trashed::Trash), Some(Trashed::Trash), Some(Trashed::Orphan)));
        assert_eq!((end("r"), end("in_r")), (None, None), "a parent \"root\" is the top level, not an orphan");
        assert_eq!(end("x"), None, "a loop of parents is left as it is");
    }

    #[test]
    fn upload_rename_delete() {
        let (_d, s) = storage();
        let doc = upload(&s, "Paper.pdf", b"%PDF-1.4 hello");
        let folder = s.create_blob_folder("u", "Stuff", "").unwrap();
        assert_eq!(s.root_generation("u").unwrap(), 2);
        let docs = verify_account(&s);
        assert_eq!(docs.len(), 2);

        s.update_blob_document("u", &doc.id, "Renamed", &folder.id).unwrap();
        let docs = verify_account(&s);
        let (_, m) = docs.iter().find(|(id, _)| *id == doc.id).unwrap();
        assert_eq!((m.document_name.as_str(), m.parent.as_str(), m.version), ("Renamed", folder.id.as_str(), 2));
        // the cache agrees with a tree rebuilt from scratch
        let cached = s.cached_tree("u").unwrap();
        std::fs::remove_file(s.user_path("u").unwrap().join(".tree")).unwrap();
        let fresh = s.cached_tree("u").unwrap();
        assert_eq!(cached.hash, fresh.hash);
        assert_eq!(fresh.find_doc(&doc.id).unwrap().meta.document_name, "Renamed");
        assert_eq!(fresh.find_doc(&doc.id).unwrap().payload_type, "pdf");

        s.delete_blob_document("u", &doc.id).unwrap();
        assert_eq!(verify_account(&s).len(), 1);
        assert!(s.delete_blob_document("u", &doc.id).is_err());
    }

    #[test]
    fn rename_keeps_unknown_metadata_fields() {
        let (_d, s) = storage();
        let doc = upload(&s, "a.pdf", b"x");
        // simulate a tablet that wrote extra fields
        let json = br#"{"visibleName":"a","type":"DocumentType","parent":"","version":1,"tags":["x"],"source":"com.remarkable.x"}"#;
        s.commit("u", None, |t, r| t.patch(r, &doc.id, &[(format!("{}.metadata", doc.id), json.to_vec())], &[])).unwrap();
        let b = s.blobs("u");
        s.update_blob_document("u", &doc.id, "b", "").unwrap();
        let t = s.cached_tree("u").unwrap();
        let d = t.find_doc(&doc.id).unwrap();
        let meta: serde_json::Value = serde_json::from_slice(&b.read(&d.files.iter().find(|f| f.is_metadata()).unwrap().hash).unwrap()).unwrap();
        assert_eq!(meta["visibleName"], "b");
        assert_eq!(meta["tags"][0], "x");
        assert_eq!(meta["source"], "com.remarkable.x");
        verify_account(&s);
    }

    #[test]
    fn archive_restore_and_share() {
        let (_d, s) = storage();
        let folder = s.create_blob_folder("u", "Stuff", "").unwrap();
        let doc = upload(&s, "Paper.pdf", b"%PDF data");
        s.update_blob_document("u", &doc.id, "Paper", &folder.id).unwrap();
        assert!(s.archive_document("u", &folder.id).is_err(), "folders are refused");

        let (name, typ, size) = s.archive_document("u", &doc.id).unwrap();
        assert_eq!((name.as_str(), typ.as_str()), ("Paper", "pdf"));
        assert!(size > 0);
        assert!(s.cached_tree("u").unwrap().find_doc(&doc.id).is_err(), "gone from the synced account");
        assert!(s.archive_document("u", &doc.id).is_err());
        verify_account(&s);

        let back = s.restore_document("u", &doc.id).unwrap();
        assert_eq!((back.id.as_str(), back.parent.as_str()), (doc.id.as_str(), folder.id.as_str()));
        assert!(s.restore_document("u", &doc.id).is_err(), "the archive copy is used up");
        assert!(s.delete_archived("u", "../../x").is_err());
        verify_account(&s);

        // from the archive straight into the trash, with its content, and the archive's copy is used up
        s.archive_document("u", &doc.id).unwrap();
        let trashed = s.trash_archived("u", &doc.id).unwrap();
        assert_eq!((trashed.id.as_str(), trashed.parent.as_str()), (doc.id.as_str(), TRASH));
        let d = s.cached_tree("u").unwrap().find_doc(&doc.id).unwrap().clone();
        assert_eq!((d.meta.parent.as_str(), d.meta.document_name.as_str()), (TRASH, "Paper"));
        let pdf = d.files.iter().find(|f| f.entry_name.ends_with(".pdf")).unwrap();
        assert_eq!(s.blobs("u").read(&pdf.hash).unwrap(), b"%PDF data");
        assert!(s.trash_archived("u", &doc.id).is_err(), "the archive copy is used up");
        assert!(s.trash_archived("u", "../../x").is_err());
        verify_account(&s);
        s.update_blob_document("u", &doc.id, "Paper", &folder.id).unwrap();

        // sharing makes an independent copy at the top level of the other account
        let copy = s.share_document("u", &doc.id, "friend").unwrap();
        assert_ne!(copy.id, doc.id);
        let theirs = s.cached_tree("friend").unwrap();
        let d = theirs.find_doc(&copy.id).unwrap();
        assert_eq!((d.meta.document_name.as_str(), d.meta.parent.as_str()), ("Paper", ""));
        assert!(d.files.iter().all(|f| f.entry_name.starts_with(&copy.id)));
        let pdf = d.files.iter().find(|f| f.entry_name.ends_with(".pdf")).unwrap();
        assert_eq!(s.blobs("friend").read(&pdf.hash).unwrap(), b"%PDF data");
        // twice is fine, each share is its own copy
        s.share_document("u", &doc.id, "friend").unwrap();
        assert_eq!(s.cached_tree("friend").unwrap().docs.len(), 2);
        assert!(s.share_document("u", &folder.id, "friend").is_err());
    }

    #[test]
    fn empty_root_for_new_accounts() {
        let (_d, s) = storage();
        s.create_empty_root("u").unwrap();
        let (hash, gen) = s.blobs("u").root_index().unwrap();
        assert_eq!((hash.as_str(), gen), ("e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855", 1));
        assert_eq!(s.blobs("u").read(&hash).unwrap(), b"3\n");
        // an existing root is never replaced
        let doc = upload(&s, "a.pdf", b"a");
        s.create_empty_root("u").unwrap();
        assert!(s.cached_tree("u").unwrap().find_doc(&doc.id).is_ok());
        assert_eq!(s.root_generation("u").unwrap(), 2);
    }

    #[test]
    fn rmdoc_roundtrip_and_duplicate() {
        let (_d, s) = storage();
        let doc = upload(&s, "Book.epub", b"epub bytes");
        let archive = s.export_rmdoc("u", &doc.id).unwrap();
        s.delete_blob_document("u", &doc.id).unwrap();
        let tmp = s.temp_path("u").unwrap();
        std::fs::write(&tmp, &archive).unwrap();
        let again = s.create_blob_document("u", "x.rmdoc", "", &tmp).unwrap();
        assert_eq!((again.id.as_str(), again.name.as_str()), (doc.id.as_str(), "Book"));
        verify_account(&s);
        let tmp = s.temp_path("u").unwrap();
        std::fs::write(&tmp, &archive).unwrap();
        let err = s.create_blob_document("u", "x.rmdoc", "", &tmp).unwrap_err();
        assert_eq!(err.downcast_ref::<tree::DocumentExists>().unwrap().doc_id, doc.id);
    }

    /// Writes a document the way a tablet does: its files, its index and a root row whose size is the sum of the
    /// files' sizes, while the `.content` names a payload size that differs from it.
    fn device_upload(s: &Storage, id: &str, name: &str) {
        let b = s.blobs("u");
        let meta = serde_json::to_vec(&new_metadata(name, tree::DOCUMENT_TYPE, "")).unwrap();
        let content = br#"{"fileType":"pdf","sizeInBytes":"999999"}"#.to_vec();
        let pdf = b"%PDF-1.7 from the tablet".to_vec();
        let mut files = Vec::new();
        for (ext, data) in [(".metadata", &meta), (".content", &content), (".pdf", &pdf)] {
            let e = Entry::for_file(&format!("{id}{ext}"), data);
            s.store_blob("u", &e.hash, data).unwrap();
            files.push(e);
        }
        let size = files.iter().map(|f| f.size).sum();
        let (index, hash) = Index::serialize(Schema::V3, &mut files).unwrap();
        s.store_blob("u", &hash, &index).unwrap();
        let (root, gen) = b.root_index().unwrap();
        let mut rows = if root.is_empty() { vec![] } else { Index::parse(&b.read(&root).unwrap()).unwrap().entries };
        rows.retain(|r| r.id != id);
        rows.push(Entry { hash, kind: "80000000".into(), id: id.into(), subfiles: 3, size });
        let (index, hash) = Index::serialize(Schema::V3, &mut rows).unwrap();
        s.store_blob("u", &hash, &index).unwrap();
        s.store_root("u", hash.as_bytes(), gen).unwrap();
    }

    #[test]
    fn sizes_stay_the_sum_of_the_files() {
        let (_d, s) = storage();
        device_upload(&s, "dev-doc", "From the tablet");
        let t = s.cached_tree("u").unwrap();
        let d = t.find_doc("dev-doc").unwrap();
        assert_eq!(d.entry.size, d.files.iter().map(|f| f.size).sum::<i64>(), "mirror keeps the row's size, not sizeInBytes");
        assert_eq!(d.payload_type, "pdf");
        verify_account(&s);

        // every server-side edit writes a root whose sizes are still the sums
        let folder = s.create_blob_folder("u", "Folder", "").unwrap();
        s.update_blob_document("u", "dev-doc", "Renamed on the server", &folder.id).unwrap();
        verify_account(&s);
        s.update_blob_document("u", &folder.id, "A folder with a much longer name than before", "").unwrap();
        verify_account(&s);
        upload(&s, "b.pdf", b"%PDF b");
        verify_account(&s);

        // a cache written by an older version with a wrong size is set right by the next device root
        let mut t = s.cached_tree("u").unwrap();
        t.docs.iter_mut().find(|d| d.entry.entry_name == folder.id).unwrap().entry.size = 999_999;
        t.save(&s.user_path("u").unwrap().join(".tree")).unwrap();
        device_upload(&s, "dev-doc-2", "Another");
        s.update_blob_document("u", "dev-doc-2", "Renamed", "").unwrap();
        verify_account(&s);
    }

    #[test]
    fn the_tree_is_read_from_disk_only_when_the_file_changed() {
        let (_d, s) = storage();
        let doc = upload(&s, "a.pdf", b"%PDF a");
        let path = s.user_path("u").unwrap().join(".tree");
        let first = s.cached_tree("u").unwrap();
        // the same size and time: the copy in memory is used, and the file is left as it is
        let meta = std::fs::metadata(&path).unwrap();
        std::fs::write(&path, vec![b'x'; meta.len() as usize]).unwrap();
        std::fs::File::options().write(true).open(&path).unwrap().set_modified(meta.modified().unwrap()).unwrap();
        assert_eq!(s.cached_tree("u").unwrap().find_doc(&doc.id).unwrap().meta.document_name, "a");
        assert!(std::fs::read(&path).unwrap().iter().all(|&b| b == b'x'));
        // a file changed by someone else is read again (here: damaged, so it is rebuilt from the blobs)
        std::fs::write(&path, b"x").unwrap();
        assert_eq!(s.cached_tree("u").unwrap().hash, first.hash);
        assert!(std::fs::read(&path).unwrap().starts_with(b"{"));
        // a change of the library is seen at once
        s.update_blob_document("u", &doc.id, "b", "").unwrap();
        assert_eq!(s.cached_tree("u").unwrap().find_doc(&doc.id).unwrap().meta.document_name, "b");
    }

    #[test]
    fn a_root_that_is_missing_for_a_while_hides_nothing_when_it_is_back() {
        let (_d, s) = storage();
        let doc = upload(&s, "a.pdf", b"%PDF a");
        assert!(s.cached_tree("u").unwrap().find_doc(&doc.id).is_ok());
        // the root goes away (a restore, a fix by hand): the library reads as empty
        let root = s.blob_path("u", super::super::blob::ROOT_BLOB).unwrap();
        let away = root.with_extension("away");
        std::fs::rename(&root, &away).unwrap();
        // it is brought back from the history at once: the library still reads whole
        assert_eq!(s.cached_tree("u").unwrap().find_doc(&doc.id).unwrap().meta.document_name, "a");
        assert_eq!(std::fs::read(&root).unwrap(), std::fs::read(&away).unwrap());
    }

    /// An account that had a root never gets an empty one; a device's root that takes away every document is held
    /// until the owner allows it, and an older root can be brought back.
    #[test]
    fn a_root_that_empties_the_library_waits_for_the_owner() {
        let (_d, s) = storage();
        for i in 0..5 {
            upload(&s, &format!("{i}.pdf"), format!("%PDF {i}").as_bytes());
        }
        let (full, g) = s.read_root("u").unwrap();
        let (bytes, empty) = rmapi::sync::Index::serialize(rmapi::sync::Schema::V3, &mut []).unwrap();
        s.store_blob("u", &empty, &bytes).unwrap();
        let e = s.check_device_root("u", &empty).unwrap_err();
        assert!(matches!(e.downcast_ref::<super::super::blob::BlobError>(), Some(super::super::blob::BlobError::Held { before: 5, after: 0 })), "{e}");
        assert_eq!(s.held_root("u").unwrap().unwrap().0, empty);
        assert!(s.check_device_root("u", &full).is_ok(), "a root that keeps them is not held");
        assert!(s.check_device_root("u", &"e".repeat(64)).is_err(), "nor is one that is not stored let through");
        // the owner allows it, then goes back
        assert_eq!(s.set_root("u", &empty).unwrap(), g + 1);
        assert!(s.held_root("u").unwrap().is_none() && s.cached_tree("u").unwrap().docs.is_empty());
        assert_eq!(s.set_root("u", &full).unwrap(), g + 2);
        assert_eq!(s.cached_tree("u").unwrap().docs.len(), 5);
        // with the root and every root of its history gone, no empty root is made over it
        let dir = s.blob_dir("u").unwrap();
        std::fs::remove_file(dir.join(super::super::blob::ROOT_BLOB)).unwrap();
        for l in s.root_history("u").unwrap() {
            let _ = std::fs::remove_file(s.blob_path("u", &l.hash).unwrap());
        }
        assert!(s.create_empty_root("u").is_err());
        assert!(s.read_root("u").unwrap().0.is_empty());
    }

    /// Emptying the trash is ordinary use: a root without the trashed documents is not held, even when they were the
    /// whole library; one that also takes the documents outside the trash is.
    /// Moves every root of the history out of the hold's window: older than its hours, and as many newer roots of
    /// the same library after them as it looks back.
    fn age_history(s: &Storage) {
        let p = s.blob_dir("u").unwrap().join(".root.history");
        let text = std::fs::read_to_string(&p).unwrap();
        let old: String = text.lines().map(|l| format!("2000-01-01T00:00:00Z{}\n", &l[20..])).collect();
        assert_eq!(old.len(), text.len());
        std::fs::write(&p, old).unwrap();
        let (root, _) = s.read_root("u").unwrap();
        for _ in 0..crate::storage::blob::HOLD_WINDOW_ROOTS {
            s.set_root("u", &root).unwrap();
        }
    }

    /// A root of the rows of the current root that `keep` keeps, stored as a device would upload it.
    fn root_keeping(s: &Storage, keep: &dyn Fn(&str) -> bool) -> String {
        let (full, _) = s.read_root("u").unwrap();
        let mut kept: Vec<_> = Index::parse(&s.read_blob("u", &full).unwrap()).unwrap().entries.into_iter().filter(|e| keep(&e.id)).collect();
        let (bytes, hash) = Index::serialize(Schema::V3, &mut kept).unwrap();
        s.store_blob("u", &hash, &bytes).unwrap();
        hash
    }

    #[test]
    fn emptying_a_trash_of_older_documents_is_not_held() {
        let (_d, s) = storage();
        let docs: Vec<Document> = (0..6).map(|i| upload(&s, &format!("{i}.pdf"), format!("%PDF {i}").as_bytes())).collect();
        for d in &docs[..5] {
            s.update_blob_document("u", &d.id, &d.name, TRASH).unwrap();
        }
        age_history(&s);
        let live = docs[5].id.clone();
        assert!(s.check_device_root("u", &root_keeping(&s, &|id| id == live)).is_ok(), "the trash emptied, one document left");
        // the last one in the trash too, a day ago: the whole library emptied from the trash
        s.update_blob_document("u", &live, &docs[5].name, TRASH).unwrap();
        age_history(&s);
        assert!(s.check_device_root("u", &root_keeping(&s, &|_| false)).is_ok(), "a whole library emptied from the trash");
        assert!(s.held_root("u").unwrap().is_none());
    }

    #[test]
    fn a_library_emptied_in_steps_or_through_the_trash_is_held() {
        let (_d, s) = storage();
        let docs: Vec<Document> = (0..60).map(|i| upload(&s, &format!("{i}.pdf"), format!("%PDF {i}").as_bytes())).collect();
        let ids: Vec<String> = docs.iter().map(|d| d.id.clone()).collect();
        // 60 to 7 is taken (a tenth or more stays); 7 to 1 alone would be too, but 1 of the 60 of an hour ago is not
        let seven = root_keeping(&s, &|id| ids[..7].iter().any(|i| i == id));
        assert!(s.check_device_root("u", &seven).is_ok());
        s.set_root("u", &seven).unwrap();
        let one = root_keeping(&s, &|id| id == ids[0]);
        assert!(s.check_device_root("u", &one).is_err(), "emptied in steps");
        assert_eq!(s.held_root("u").unwrap().map(|h| (h.1, h.2)), Some((60, 1)));
        s.discard_held_root("u").unwrap();
        // back to the whole library; everything to the trash is taken, the trash emptied after it is held
        let whole = s.root_history("u").unwrap()[59].hash.clone();
        s.set_root("u", &whole).unwrap();
        assert_eq!(s.root_documents("u", &s.read_root("u").unwrap().0).unwrap(), 60);
        for d in &docs {
            s.update_blob_document("u", &d.id, &d.name, TRASH).unwrap();
        }
        let all = root_keeping(&s, &|_| true);
        assert!(s.check_device_root("u", &all).is_ok(), "moving everything to the trash");
        assert!(s.check_device_root("u", &root_keeping(&s, &|_| false)).is_err(), "emptying a trash of documents live within the window");
        // a root that keeps every document is taken
        s.discard_held_root("u").unwrap();
        assert!(s.check_device_root("u", &all).is_ok());
    }

    #[test]
    fn readers_after_a_commit_refresh_the_cache_together() {
        let (_d, s) = storage();
        for i in 0..20 {
            let folder = s.create_blob_folder("u", &format!("F{i}"), "").unwrap();
            let names: Vec<String> = std::thread::scope(|sc| {
                let readers: Vec<_> = (0..8).map(|_| sc.spawn(|| s.cached_tree("u").unwrap())).collect();
                readers.into_iter().map(|r| r.join().unwrap().find_doc(&folder.id).unwrap().meta.document_name.clone()).collect()
            });
            assert!(names.iter().all(|n| *n == format!("F{i}")));
        }
        let leftovers = std::fs::read_dir(s.user_path("u").unwrap()).unwrap().filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().ends_with(".tmp")).count();
        assert_eq!(leftovers, 0);
    }

    fn zip_of(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut out = std::io::Cursor::new(Vec::new());
        let mut z = zip::ZipWriter::new(&mut out);
        for (name, data) in entries {
            z.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
            z.write_all(data).unwrap();
        }
        z.finish().unwrap();
        out.into_inner()
    }

    const ID: &str = "11111111-2222-4333-8444-555555555555";

    fn meta_json() -> Vec<u8> {
        br#"{"visibleName":"N","type":"DocumentType","parent":"","lastModified":"1700000000000"}"#.to_vec()
    }

    /// An archive that inflates past the cap, or holds too many entries, is refused before anything is stored.
    #[test]
    fn an_archive_too_large_or_too_many_is_refused() {
        let (_d, s) = storage();
        s.create_empty_root("u").unwrap();
        let before = s.cached_tree("u").unwrap().docs.len();
        let meta = meta_json();
        let big = vec![0u8; (RMDOC_MAX_UNPACKED + 1) as usize];
        let bomb = zip_of(&[(&format!("{ID}.metadata"), &meta), (&format!("{ID}/p.rm"), &big)]);
        assert!(bomb.len() < 1 << 20, "a small zip");
        let e = s.create_from_rmdoc("u", "", &bomb, None).unwrap_err().to_string();
        assert!(e.contains("too large"), "{e}");
        let names: Vec<String> = (0..=RMDOC_MAX_ENTRIES).map(|k| format!("{ID}/{k}.rm")).collect();
        let mut many: Vec<(&str, &[u8])> = names.iter().map(|n| (n.as_str(), &b""[..])).collect();
        let meta_name = format!("{ID}.metadata");
        many.push((&meta_name, &meta));
        let e = s.create_from_rmdoc("u", "", &zip_of(&many), None).unwrap_err().to_string();
        assert!(e.contains("entries"), "{e}");
        assert_eq!(s.cached_tree("u").unwrap().docs.len(), before, "nothing was added");
        let tmp = std::fs::read_dir(s.blob_dir("u").unwrap()).unwrap().filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().starts_with(".tmp-")).count();
        assert_eq!(tmp, 0, "no unpacked file is left behind");
    }

    /// Only the files of one document with a plain id are imported, and the index stays readable.
    #[test]
    fn an_archive_is_one_document_with_a_plain_id() {
        let (_d, s) = storage();
        s.create_empty_root("u").unwrap();
        let meta = meta_json();
        let page = b"reMarkable .lines file, version=6          ".to_vec();
        let refused = [
            vec![(format!("{ID}\n.metadata"), meta.clone())],
            vec![("not a uuid.metadata".to_string(), meta.clone())],
            vec![(format!("a/{ID}.metadata"), meta.clone())],
            vec![(format!("{ID}.metadata"), meta.clone()), ("other/p.rm".to_string(), page.clone())],
            vec![(format!("{ID}.metadata"), meta.clone()), (format!("{ID}/p\n.rm"), page.clone())],
            vec![(format!("{ID}.metadata"), meta.clone()), (format!("{ID}/x.metadata"), meta.clone())],
            vec![(format!("{ID}.metadata"), meta.clone()), (format!("{ID}2.metadata"), meta.clone())],
            vec![(format!("{ID}.metadata"), meta.clone()), (format!("{ID}/../p.rm"), page.clone())],
        ];
        for entries in &refused {
            let z = zip_of(&entries.iter().map(|(n, d)| (n.as_str(), d.as_slice())).collect::<Vec<_>>());
            assert!(s.create_from_rmdoc("u", "", &z, None).is_err(), "{:?}", entries.iter().map(|e| &e.0).collect::<Vec<_>>());
        }
        assert!(s.cached_tree("u").unwrap().docs.is_empty());
        let good = zip_of(&[
            (&format!("{ID}.metadata"), &meta),
            (&format!("{ID}.content"), br#"{"fileType":"notebook","formatVersion":2,"cPages":{"pages":[{"id":"p"}]}}"#),
            (&format!("{ID}/p.rm"), &page),
            (&format!("{ID}.thumbnails/p.png"), b"png"),
        ]);
        let d = s.create_from_rmdoc("u", "", &good, None).unwrap();
        assert_eq!(d.id, ID);
        let copy = s.create_from_rmdoc("u", "", &good, Some("99999999-0000-4000-8000-00000000000b")).unwrap();
        assert_eq!(copy.id, "99999999-0000-4000-8000-00000000000b");
        assert!(s.create_from_rmdoc("u", "", &good, Some("../x")).is_err());
        let docs = verify_account(&s);
        assert_eq!(docs.len(), 2);
        let t = s.cached_tree("u").unwrap();
        let files: Vec<&str> = t.docs.iter().find(|d| d.entry.entry_name == ID).unwrap().files.iter().map(|f| f.entry_name.as_str()).collect();
        assert_eq!(files.len(), 4, "{files:?}");
    }
}
