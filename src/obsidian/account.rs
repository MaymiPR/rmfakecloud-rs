//! The reMarkable side: the user's documents as this server stores them, read and changed in place. This is what
//! rmObsidian did through rmapi and its rmpatch helper; here no client is needed, and the tablets are told to sync
//! after every change.

pub use rmconvert::doc::{next_idx, next_idx_n, notebook_content, page_order, pdf_pages};
use crate::storage::tree::{self, COLLECTION_TYPE};
use crate::storage::Storage;
use anyhow::{anyhow, bail, Result};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

pub const TRASH: &str = "trash";

#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub id: String,
    pub name: String,
    pub parent: String,
    pub folder: bool,
    /// "notebook", "pdf" or "epub"
    pub file_type: String,
    /// changes whenever anything in the document changes
    pub stamp: String,
}

/// Every document and folder outside the trash, by path ("Folder/Sub/Name"; "" is the top level).
#[derive(Default, Clone)]
pub struct Listing {
    pub docs: HashMap<String, Node>,
    pub dirs: HashMap<String, String>,
    pub by_id: HashMap<String, Node>,
}

impl Listing {
    pub fn has_id(&self, id: &str) -> bool {
        self.by_id.get(id).is_some_and(|n| n.parent != TRASH)
    }

    /// The path of a document by its id. Two documents of one name have the same path, so it is found by its id
    /// up its parents; a document or folder added since the listing was read is found in the map of paths.
    pub fn path_of(&self, id: &str) -> Option<String> {
        self.path_up(id).or_else(|| self.docs.iter().find(|(_, n)| n.id == id).map(|(p, _)| p.clone()))
    }

    /// The path of a document or folder by its id: names up the parents. None in the trash or under a parent that
    /// is missing or not a folder.
    fn path_up(&self, id: &str) -> Option<String> {
        let mut parts = Vec::new();
        let mut cur = self.by_id.get(id)?;
        let mut seen = HashSet::new();
        loop {
            parts.push(cur.name.clone());
            // "root": what an older web ui of this server wrote for the top level
            if cur.parent.is_empty() || cur.parent == crate::storage::docs15::OLD_TOP {
                break;
            }
            if cur.parent == TRASH || !seen.insert(cur.parent.clone()) {
                return None;
            }
            cur = self.by_id.get(&cur.parent)?;
            if !cur.folder {
                return None;
            }
        }
        parts.reverse();
        Some(parts.join("/"))
    }
}

pub struct Account {
    pub st: Arc<Storage>,
    pub uid: String,
    pub hub: Arc<crate::hub::Hub>,
    /// lists archived documents on the web app's Archive page; without it (tests) they are archived unlisted
    db: Option<Arc<crate::db::Db>>,
    changed: bool,
    /// what the changes are made for, in the log: a pass, or a request and where it came from
    pub origin: String,
    /// a document [`Account::bring_in`] found on the account already and put in place, with its name and folder
    /// before: [`Account::unmake`] puts it back there instead of deleting it
    reused: HashMap<String, (String, String)>,
}

/// The id of the document an .rmdoc holds (its `.metadata` file's name), and whether it is a PDF.
pub fn rmdoc_id(data: &[u8]) -> Result<(String, bool)> {
    let zr = zip::ZipArchive::new(std::io::Cursor::new(data))?;
    let names: Vec<String> = zr.file_names().filter_map(|n| n.ok().map(|n| n.to_string())).collect();
    let id = names.iter().find_map(|n| n.strip_suffix(".metadata").filter(|i| !i.contains('/'))).ok_or_else(|| anyhow!("the kept document has no .metadata file"))?;
    let pdf = names.iter().any(|n| *n == format!("{id}.pdf"));
    Ok((id.to_string(), pdf))
}

/// True for a document's file that holds something the user put on a page.
fn written_on(name: &str) -> bool {
    name.ends_with(".rm") || (name.ends_with(".json") && name.contains(".highlights/"))
}

/// A PDF document kept as an .rmdoc, read for what is written on it.
pub struct KeptPdf {
    /// (page id, the PDF page it shows from 0, its page file, its place among the document's pages from 0) for
    /// every page that has a file
    pub pages: Vec<(String, usize, Vec<u8>, usize)>,
    /// each PDF page's size in points
    pub sizes: Vec<(f64, f64)>,
}

impl KeptPdf {
    pub fn read(kept: &[u8]) -> Result<KeptPdf> {
        let mut zr = zip::ZipArchive::new(std::io::Cursor::new(kept))?;
        let (mut content, mut pdf, mut rm) = (None, None, HashMap::new());
        for i in 0..zr.len() {
            let mut f = zr.by_index(i)?;
            let name = f.name()?.to_string();
            let top = !name.contains('/');
            if !(name.ends_with(".rm") || top && (name.ends_with(".content") || name.ends_with(".pdf"))) {
                continue;
            }
            let mut data = Vec::new();
            std::io::Read::read_to_end(&mut std::io::Read::take(&mut f, 256 << 20), &mut data)?;
            if name.ends_with(".content") {
                content = Some(serde_json::from_slice::<serde_json::Value>(&data)?);
            } else if name.ends_with(".pdf") {
                pdf = Some(data);
            } else if let Some(pid) = name.rsplit('/').next().and_then(|n| n.strip_suffix(".rm")) {
                rm.insert(pid.to_string(), data);
            }
        }
        let content = content.ok_or_else(|| anyhow!("the kept document has no description file"))?;
        let sizes = rmapi::export::pdf_page_sizes(&pdf.ok_or_else(|| anyhow!("the kept document has no PDF"))?)?;
        let pages = pdf_pages(&content).into_iter().enumerate().filter_map(|(at, (pid, behind))| Some((pid.clone(), behind.filter(|b| *b < sizes.len())?, rm.remove(&pid)?, at))).collect();
        Ok(KeptPdf { pages, sizes })
    }

    /// The kept document again with page files replaced (Some) or taken out (None), by page id.
    pub fn with(kept: &[u8], changed: &HashMap<String, Option<Vec<u8>>>) -> Result<Vec<u8>> {
        use std::io::Write;
        let mut zr = zip::ZipArchive::new(std::io::Cursor::new(kept))?;
        let mut out = std::io::Cursor::new(Vec::new());
        let mut zw = zip::ZipWriter::new(&mut out);
        let opts = zip::write::SimpleFileOptions::default();
        for i in 0..zr.len() {
            let mut f = zr.by_index(i)?;
            let name = f.name()?.to_string();
            if name.ends_with('/') {
                continue;
            }
            let pid = name.rsplit('/').next().and_then(|n| n.strip_suffix(".rm")).filter(|_| name.contains('/'));
            let mut data = Vec::new();
            match pid.and_then(|p| changed.get(p)) {
                Some(None) => continue,
                Some(Some(new)) => data.clone_from(new),
                None => {
                    std::io::Read::read_to_end(&mut std::io::Read::take(&mut f, 256 << 20), &mut data)?;
                }
            }
            zw.start_file(name, opts)?;
            zw.write_all(&data)?;
        }
        zw.finish()?;
        Ok(out.into_inner())
    }
}

impl Account {
    pub fn new(st: Arc<Storage>, uid: &str, hub: Arc<crate::hub::Hub>, db: Option<Arc<crate::db::Db>>) -> Account {
        Account { st, uid: uid.to_string(), hub, db, changed: false, origin: "start".into(), reused: HashMap::new() }
    }

    /// One line in the log per change to a document, with its id and what it is made for. Names of documents and
    /// folders are in it, never what they hold.
    fn audit(&self, what: std::fmt::Arguments) {
        tracing::info!(target: crate::logging::AUDIT, "obsidian ({}) [{}]: {what}", self.uid, self.origin);
    }

    /// Tells the tablets to sync when something was changed since the last call.
    pub fn notify(&mut self) {
        if std::mem::take(&mut self.changed) {
            self.hub.notify_sync(&self.uid, "rmfakecloud-obsidian");
        }
    }

    pub fn list(&self) -> Result<Listing> {
        let t = self.st.cached_tree(&self.uid)?;
        let mut l = Listing::default();
        for d in &t.docs {
            let folder = d.meta.collection_type == COLLECTION_TYPE;
            let file_type = if folder {
                String::new()
            } else if d.payload_type.is_empty() {
                let has = |ext: &str| d.files.iter().any(|f| f.entry_name.ends_with(ext));
                if has(".pdf") {
                    "pdf".into()
                } else if has(".epub") {
                    "epub".into()
                } else {
                    "notebook".into()
                }
            } else {
                d.payload_type.clone()
            };
            let id = d.entry.entry_name.clone();
            l.by_id.insert(id.clone(), Node { id, name: d.meta.document_name.clone(), parent: d.meta.parent.clone(), folder, file_type, stamp: d.entry.hash.clone() });
        }
        // paths: names up the parents; anything inside the trash is left out
        let path = |id: &str| l.path_up(id);
        let mut docs = HashMap::new();
        let mut dirs = HashMap::new();
        for n in l.by_id.values() {
            let Some(p) = path(&n.id) else { continue };
            if n.folder {
                dirs.insert(p, n.id.clone());
            } else {
                docs.insert(p, n.clone());
            }
        }
        l.docs = docs;
        l.dirs = dirs;
        Ok(l)
    }

    /// All files of a document: name inside the document -> content.
    pub fn files(&self, id: &str) -> Result<HashMap<String, Vec<u8>>> {
        let t = self.st.cached_tree(&self.uid)?;
        let d = t.find_doc(id)?;
        let blobs = self.st.blobs(&self.uid);
        let mut out = HashMap::new();
        for f in &d.files {
            out.insert(f.entry_name.clone(), blobs.read(&f.hash)?);
        }
        Ok(out)
    }

    pub fn content(&self, id: &str) -> Result<serde_json::Value> {
        let files = self.files(id)?;
        let c = files.get(&format!("{id}.content")).ok_or_else(|| anyhow!("the document has no description file"))?;
        Ok(serde_json::from_slice(c)?)
    }

    /// Replaces or adds files inside one document (keeping its id), the way rmObsidian's rmpatch did.
    pub fn put_files(&mut self, id: &str, files: &[(String, Vec<u8>)]) -> Result<()> {
        self.change_files(id, files, &[])
    }

    /// The same, with the files named in `remove` taken out of the document (one it no longer has is skipped).
    pub fn change_files(&mut self, id: &str, files: &[(String, Vec<u8>)], remove: &[String]) -> Result<()> {
        for (name, _) in files {
            if !name.starts_with(id) {
                bail!("{name} is not a file of document {id}");
            }
        }
        self.st.commit(&self.uid, None, |t, r| {
            let have = |n: &String| t.doc(id).is_some_and(|d| d.files.iter().any(|f| f.id == *n));
            let remove: Vec<String> = remove.iter().filter(|n| have(n)).cloned().collect();
            t.patch(r, id, files, &remove)
        })?;
        self.changed = true;
        let names: Vec<&str> = files.iter().map(|(n, _)| n.strip_prefix(id).unwrap_or(n).trim_start_matches(['/', '.'])).collect();
        self.audit(format_args!("document {id}: files written ({})", names.join(", ")));
        Ok(())
    }

    /// The folder at `path`, made (with its parents) when missing. Returns its id ("" for the top level).
    pub fn ensure_dir(&mut self, listing: &mut Listing, path: &str) -> Result<String> {
        let mut parent = String::new();
        let mut so_far = String::new();
        for part in path.split('/').filter(|p| !p.is_empty()) {
            so_far = if so_far.is_empty() { part.to_string() } else { format!("{so_far}/{part}") };
            parent = match listing.dirs.get(&so_far) {
                Some(id) => id.clone(),
                None => {
                    let d = self.st.create_blob_folder(&self.uid, part, &parent)?;
                    self.changed = true;
                    self.audit(format_args!("folder {}: made at \"{so_far}\"", d.id));
                    listing.dirs.insert(so_far.clone(), d.id.clone());
                    listing.by_id.insert(d.id.clone(), Node { id: d.id.clone(), name: part.into(), parent: parent.clone(), folder: true, file_type: String::new(), stamp: String::new() });
                    d.id
                }
            };
        }
        Ok(parent)
    }

    /// A new PDF document in the folder `dir` (made when missing). Returns its id.
    pub fn put_pdf(&mut self, listing: &mut Listing, dir: &str, name: &str, pdf: &[u8]) -> Result<String> {
        let parent = self.ensure_dir(listing, dir)?;
        // beside the account's files, so moving it into place stays on one disk
        let tmp = self.st.user_path(&self.uid)?.join(format!(".obsidian-{}.pdf", uuid::Uuid::new_v4()));
        std::fs::write(&tmp, pdf)?;
        let res = self.st.create_blob_document(&self.uid, &format!("{name}.pdf"), &parent, &tmp);
        let _ = std::fs::remove_file(&tmp);
        let d = res?;
        self.changed = true;
        let path = if dir.is_empty() { name.to_string() } else { format!("{dir}/{name}") };
        self.audit(format_args!("document {}: made, a PDF at \"{path}\" ({} bytes)", d.id, pdf.len()));
        let node = Node { id: d.id.clone(), name: name.into(), parent, folder: false, file_type: "pdf".into(), stamp: String::new() };
        listing.by_id.insert(d.id.clone(), node.clone());
        listing.docs.insert(path, node);
        Ok(d.id)
    }

    /// A PDF document's pages replaced by a new PDF, keeping the document (what `rmapi put --content-only` did).
    pub fn replace_pdf(&mut self, id: &str, pdf: &[u8]) -> Result<()> {
        let files = self.files(id)?;
        let mut content: serde_json::Value = files.get(&format!("{id}.content")).and_then(|c| serde_json::from_slice(c).ok()).unwrap_or(serde_json::json!({}));
        let pages = lopdf::Document::load_mem(pdf).map(|d| d.get_pages().len()).unwrap_or(0);
        content["pageCount"] = pages.into();
        content["sizeInBytes"] = pdf.len().to_string().into();
        // the page list follows the new PDF: one page each, as the tablet makes it for a new PDF
        content.as_object_mut().map(|c| c.remove("cPages"));
        content.as_object_mut().map(|c| c.remove("pages"));
        let content = serde_json::to_vec_pretty(&content)?;
        self.put_files(id, &[(format!("{id}.pdf"), pdf.to_vec()), (format!("{id}.content"), content)])
    }

    /// A new one-page notebook holding a page (an .rm file). Returns its id.
    pub fn put_notebook(&mut self, listing: &mut Listing, dir: &str, name: &str, page: &[u8], author: &str, tagged: bool) -> Result<String> {
        let parent = self.ensure_dir(listing, dir)?;
        let (doc_id, page_id) = (uuid::Uuid::new_v4().to_string(), uuid::Uuid::new_v4().to_string());
        let now = tree::now_millis();
        let tags = if tagged { serde_json::json!([{"name": super::engine::EDIT_TAG, "timestamp": now.parse::<i64>().unwrap_or(0)}]) } else { serde_json::json!([]) };
        let content = notebook_content(std::slice::from_ref(&page_id), author, &tags, page.len(), &now);
        let metadata = serde_json::json!({"createdTime": now, "lastModified": now, "lastOpened": "0", "lastOpenedPage": 0, "new": false,
            "parent": parent, "pinned": false, "source": "", "type": "DocumentType", "visibleName": name});
        let mut zip = std::io::Cursor::new(Vec::new());
        {
            use std::io::Write;
            let mut zw = zip::ZipWriter::new(&mut zip);
            let opts = zip::write::SimpleFileOptions::default();
            zw.start_file(format!("{doc_id}.content"), opts)?;
            zw.write_all(&serde_json::to_vec_pretty(&content)?)?;
            zw.start_file(format!("{doc_id}.metadata"), opts)?;
            zw.write_all(&serde_json::to_vec_pretty(&metadata)?)?;
            zw.start_file(format!("{doc_id}/{page_id}.rm"), opts)?;
            zw.write_all(page)?;
            zw.finish()?;
        }
        let d = self.st.create_from_rmdoc(&self.uid, &parent, zip.get_ref(), None)?;
        self.changed = true;
        let path = if dir.is_empty() { name.to_string() } else { format!("{dir}/{name}") };
        self.audit(format_args!("document {}: made, a notebook at \"{path}\"", d.id));
        let node = Node { id: d.id.clone(), name: name.into(), parent, folder: false, file_type: "notebook".into(), stamp: String::new() };
        listing.by_id.insert(d.id.clone(), node.clone());
        listing.docs.insert(path, node);
        Ok(d.id)
    }

    /// Moves a document into this server's archive, as the web app's Archive does: off the reMarkable, restorable
    /// from the Archive page. Returns its name.
    pub fn archive(&mut self, listing: &mut Listing, id: &str) -> Result<String> {
        let (name, typ, size) = self.st.archive_document(&self.uid, id)?;
        if let Some(db) = &self.db {
            db.archive_add(&self.uid, id, &name, &typ, size)?;
        }
        self.changed = true;
        self.audit(format_args!("document {id}: moved to this server's archive (\"{name}\")"));
        listing.docs.retain(|_, n| n.id != id);
        listing.by_id.remove(id);
        Ok(name)
    }

    /// Takes a document out of this server's archive and puts it at `path` (a folder and a name). Returns its id.
    pub fn restore(&mut self, listing: &mut Listing, id: &str, path: &str) -> Result<String> {
        let doc = self.st.restore_document(&self.uid, id)?;
        if let Some(db) = &self.db {
            let _ = db.archive_remove(&self.uid, id);
        }
        self.changed = true;
        let (dir, name) = path.rsplit_once('/').unwrap_or(("", path));
        let parent = self.ensure_dir(listing, dir)?;
        self.st.update_blob_document(&self.uid, &doc.id, name, &parent)?;
        self.audit(format_args!("document {}: back from this server's archive, at \"{path}\"", doc.id));
        let node = Node { id: doc.id.clone(), name: name.into(), parent, folder: false, file_type: "notebook".into(), stamp: String::new() };
        listing.by_id.insert(doc.id.clone(), node.clone());
        listing.docs.insert(path.to_string(), node);
        Ok(doc.id)
    }

    /// Takes a document off the reMarkable whole: returns it as an .rmdoc, with everything written on it. The caller
    /// keeps it (with its note's record) before anything else is done.
    pub fn take_out(&mut self, listing: &mut Listing, id: &str, kept: impl FnOnce(&[u8]) -> Result<()>) -> Result<()> {
        let data = self.st.export_rmdoc(&self.uid, id)?;
        kept(&data)?;
        self.st.delete_blob_document(&self.uid, id)?;
        self.changed = true;
        self.audit(format_args!("document {id}: taken off the reMarkable and kept with its note ({} bytes)", data.len()));
        listing.docs.retain(|_, n| n.id != id);
        listing.by_id.remove(id);
        Ok(())
    }

    /// Puts a document kept as an .rmdoc back at `path` (a folder and a name), under the id it had. Returns its id.
    ///
    /// A document of the kept one's id may be on the account already: a copy an earlier switch left beside the
    /// other form. It is the same document, with whatever was written on it since, so that one is put at `path` and
    /// the kept copy is not brought in. One of that id but another kind is left alone, and the kept copy comes in
    /// under a new id.
    pub fn bring_in(&mut self, listing: &mut Listing, data: &[u8], path: &str) -> Result<String> {
        self.reused.clear();
        let (dir, name) = path.rsplit_once('/').unwrap_or(("", path));
        let (kept_id, kept_pdf) = rmdoc_id(data)?;
        let there = listing.by_id.get(&kept_id).filter(|n| !n.folder && (n.file_type == "pdf") == kept_pdf).cloned();
        if let Some(node) = there {
            let parent = self.ensure_dir(listing, dir)?;
            self.st.update_blob_document(&self.uid, &node.id, name, &parent)?;
            self.changed = true;
            self.audit(format_args!("document {}: already on the account (left by an earlier switch), used in place of its kept copy, at \"{path}\"", node.id));
            self.reused.insert(node.id.clone(), (node.name.clone(), node.parent.clone()));
            listing.docs.retain(|_, n| n.id != node.id);
            let placed = Node { name: name.into(), parent, ..node };
            listing.by_id.insert(placed.id.clone(), placed.clone());
            listing.docs.insert(path.to_string(), placed);
            return Ok(kept_id);
        }
        let fresh = listing.by_id.contains_key(&kept_id).then(|| uuid::Uuid::new_v4().to_string());
        let doc = self.st.create_from_rmdoc(&self.uid, "", data, fresh.as_deref())?;
        self.changed = true;
        let parent = self.ensure_dir(listing, dir)?;
        self.st.update_blob_document(&self.uid, &doc.id, name, &parent)?;
        self.audit(format_args!("document {}: back on the reMarkable from its note's record, at \"{path}\"", doc.id));
        let node = Node { id: doc.id.clone(), name: name.into(), parent, folder: false, file_type: "notebook".into(), stamp: String::new() };
        listing.by_id.insert(doc.id.clone(), node.clone());
        listing.docs.insert(path.to_string(), node);
        Ok(doc.id)
    }

    /// Puts the handwriting of a PDF kept as an .rmdoc onto the PDF document `id`, each page's on the page of the
    /// same number. Returns the pages (from 1) it is on now, and the kept document's pages written on that the new
    /// PDF has no page for: a page past its end, or one added on the reMarkable between the PDF's own.
    pub fn carry_ink(&mut self, id: &str, kept: &[u8]) -> Result<(Vec<usize>, Vec<usize>)> {
        let mut zr = zip::ZipArchive::new(std::io::Cursor::new(kept))?;
        let mut old: HashMap<String, Vec<u8>> = HashMap::new();
        for i in 0..zr.len() {
            let mut f = zr.by_index(i)?;
            let name = f.name()?.to_string();
            if name.ends_with(".content") || name.ends_with(".rm") {
                let mut data = Vec::new();
                std::io::Read::read_to_end(&mut std::io::Read::take(&mut f, 256 << 20), &mut data)?;
                old.insert(name, data);
            }
        }
        let old_content: serde_json::Value = old.iter().find(|(k, _)| k.ends_with(".content") && !k.contains('/')).and_then(|(_, c)| serde_json::from_slice(c).ok()).ok_or_else(|| anyhow!("the kept document has no description file"))?;
        // every page file goes over as it is, whatever it holds: strokes, typed text, or what this server cannot read
        let ink_of = |pid: &str| old.iter().find(|(k, _)| k.ends_with(&format!("/{pid}.rm"))).map(|(_, raw)| raw);
        let files = self.files(id)?;
        let mut content: serde_json::Value = files.get(&format!("{id}.content")).and_then(|c| serde_json::from_slice(c).ok()).unwrap_or(serde_json::json!({}));
        let count = files.get(&format!("{id}.pdf")).and_then(|pdf| lopdf::Document::load_mem(pdf).ok()).map(|d| d.get_pages().len()).unwrap_or(0);
        // the kept document's page entries, as the reMarkable wrote them (a document it never opened has none)
        let entries: HashMap<String, serde_json::Value> = old_content.pointer("/cPages/pages").and_then(|p| p.as_array()).map(|a| a.iter().filter_map(|p| Some((p.get("id")?.as_str()?.to_string(), p.clone()))).collect()).unwrap_or_default();
        let (mut on, mut left) = (Vec::new(), Vec::new());
        let mut put: Vec<(String, Vec<u8>)> = Vec::new();
        let mut at: HashMap<usize, serde_json::Value> = HashMap::new();
        let listed = pdf_pages(&old_content);
        // a page file the kept document's description does not list has no page to go to
        let unlisted = old.keys().filter(|k| k.ends_with(".rm")).filter(|k| !listed.iter().any(|(pid, _)| k.ends_with(&format!("/{pid}.rm")))).count();
        if unlisted > 0 {
            bail!("{unlisted} of its page files belong to no page it lists");
        }
        for (n, (pid, behind)) in listed.into_iter().enumerate() {
            let Some(raw) = ink_of(&pid) else { continue };
            match behind.filter(|b| *b < count && !at.contains_key(b)) {
                Some(b) => {
                    put.push((format!("{id}/{pid}.rm"), raw.clone()));
                    at.insert(b, entries.get(&pid).cloned().unwrap_or_else(|| serde_json::json!({"id": pid})));
                    on.push(b + 1);
                }
                None => left.push(n + 1),
            }
        }
        if on.is_empty() {
            return Ok((on, left));
        }
        let pages: Vec<serde_json::Value> = (0..count)
            .map(|i| {
                let mut page = at.remove(&i).unwrap_or_else(|| serde_json::json!({"id": uuid::Uuid::new_v4().to_string()}));
                page["idx"] = serde_json::json!({"timestamp": "1:2", "value": next_idx_n(i)});
                page["redir"] = serde_json::json!({"timestamp": "1:2", "value": i});
                page
            })
            .collect();
        // the writers the handwriting names are the kept document's
        let uuids = old_content.pointer("/cPages/uuids").cloned().unwrap_or_else(|| serde_json::json!([{"first": uuid::Uuid::new_v4().to_string(), "second": 1}]));
        content["cPages"] = serde_json::json!({"lastOpened": {"timestamp": "0:0", "value": ""}, "original": {"timestamp": "1:1", "value": count}, "pages": pages, "uuids": uuids});
        content["formatVersion"] = 2.into();
        content["pageCount"] = count.into();
        content["originalPageCount"] = count.into();
        content.as_object_mut().map(|c| c.remove("pages"));
        put.push((format!("{id}.content"), serde_json::to_vec_pretty(&content)?));
        self.put_files(id, &put)?;
        self.audit(format_args!("document {id}: handwriting of {} page(s) put on it from the PDF kept with its note", on.len()));
        Ok((on, left))
    }

    /// The page id of each of the `count` pages of the PDF document `id`, in the PDF's order. A PDF the reMarkable
    /// never opened lists no pages: they are listed first, as the reMarkable lists them, with `author` as the
    /// writer the description names.
    pub fn pdf_page_ids(&mut self, id: &str, count: usize, author: &str) -> Result<Vec<String>> {
        let mut content = self.content(id)?;
        let mut ids: Vec<Option<String>> = vec![None; count];
        for (pid, behind) in pdf_pages(&content) {
            if let Some(slot) = behind.and_then(|b| ids.get_mut(b)).filter(|s| s.is_none()) {
                *slot = Some(pid);
            }
        }
        if ids.iter().all(Option::is_some) {
            return Ok(ids.into_iter().flatten().collect());
        }
        if content.pointer("/cPages/pages").and_then(|p| p.as_array()).is_some_and(|a| !a.is_empty()) {
            bail!("the PDF's description lists some of its pages only");
        }
        let ids: Vec<String> = (0..count).map(|_| uuid::Uuid::new_v4().to_string()).collect();
        let pages: Vec<serde_json::Value> = ids
            .iter()
            .enumerate()
            .map(|(i, pid)| serde_json::json!({"id": pid, "idx": {"timestamp": "1:2", "value": next_idx_n(i)}, "redir": {"timestamp": "1:2", "value": i}}))
            .collect();
        content["cPages"] = serde_json::json!({"lastOpened": {"timestamp": "0:0", "value": ""}, "original": {"timestamp": "1:1", "value": count}, "pages": pages, "uuids": [{"first": author, "second": 1}]});
        content["formatVersion"] = 2.into();
        content["pageCount"] = count.into();
        content["originalPageCount"] = count.into();
        content.as_object_mut().map(|c| c.remove("pages"));
        self.put_files(id, &[(format!("{id}.content"), serde_json::to_vec_pretty(&content)?)])?;
        Ok(ids)
    }

    /// Removes a document this server just made, when what it was made for did not go through.
    pub fn unmake(&mut self, listing: &mut Listing, id: &str) -> Result<()> {
        if let Some((name, parent)) = self.reused.remove(id) {
            // a document that was on the account before goes back where it was
            self.st.update_blob_document(&self.uid, id, &name, &parent)?;
            self.changed = true;
            self.audit(format_args!("document {id}: put back where it was, what it was used for did not go through"));
            *listing = self.list()?;
            return Ok(());
        }
        self.st.delete_blob_document(&self.uid, id)?;
        self.changed = true;
        self.audit(format_args!("document {id}: removed again, what it was made for did not go through"));
        listing.docs.retain(|_, n| n.id != id);
        listing.by_id.remove(id);
        Ok(())
    }

    /// Adds pages after a notebook's last one: (page id, page file).
    pub fn add_pages(&mut self, id: &str, pages: &[(String, Vec<u8>)]) -> Result<()> {
        let mut content = self.content(id)?;
        let list = content.pointer_mut("/cPages/pages").and_then(|p| p.as_array_mut()).ok_or_else(|| anyhow!("the notebook lists no pages"))?;
        let mut last = list.iter().filter_map(|p| p.pointer("/idx/value")?.as_str()).max().unwrap_or("").to_string();
        let mut files = Vec::new();
        for (pid, raw) in pages {
            last = next_idx(&last);
            list.push(serde_json::json!({"id": pid, "idx": {"timestamp": "1:2", "value": last}, "modifed": tree::now_millis(), "template": {"timestamp": "1:2", "value": "Blank"}}));
            files.push((format!("{id}/{pid}.rm"), raw.clone()));
        }
        let count = list.iter().filter(|p| p.get("deleted").is_none()).count();
        content["pageCount"] = count.into();
        files.push((format!("{id}.content"), serde_json::to_vec_pretty(&content)?));
        self.put_files(id, &files)
    }

    /// Takes pages out of a notebook, with their files.
    pub fn drop_pages(&mut self, id: &str, pages: &[String]) -> Result<()> {
        let mut content = self.content(id)?;
        if let Some(list) = content.pointer_mut("/cPages/pages").and_then(|p| p.as_array_mut()) {
            list.retain(|p| !p.get("id").and_then(|i| i.as_str()).is_some_and(|i| pages.iter().any(|x| x == i)));
            let count = list.iter().filter(|p| p.get("deleted").is_none()).count();
            content["pageCount"] = count.into();
        }
        let gone: Vec<String> = pages.iter().flat_map(|p| [format!("{id}/{p}.rm"), format!("{id}/{p}-metadata.json")]).collect();
        self.change_files(id, &[(format!("{id}.content"), serde_json::to_vec_pretty(&content)?)], &gone)
    }

    /// A document kept as an .rmdoc goes into this server's archive, where the Archive page restores it. Returns its
    /// name.
    pub fn archive_kept(&mut self, listing: &mut Listing, data: &[u8]) -> Result<String> {
        let doc = self.st.create_from_rmdoc(&self.uid, "", data, None)?;
        self.changed = true;
        self.archive(listing, &doc.id)
    }

    /// A document kept as an .rmdoc goes into the reMarkable's own trash. Returns its name.
    pub fn trash_kept(&mut self, data: &[u8]) -> Result<String> {
        let doc = self.st.create_from_rmdoc(&self.uid, "", data, None)?;
        self.st.update_blob_document(&self.uid, &doc.id, &doc.name, TRASH)?;
        self.changed = true;
        self.audit(format_args!("document {}: kept with a note that is gone, moved to the reMarkable's trash (\"{}\")", doc.id, doc.name));
        Ok(doc.name)
    }

    /// Moves or renames a document. `to` is its new path.
    pub fn move_doc(&mut self, listing: &mut Listing, from: &str, to: &str) -> Result<()> {
        let node = listing.docs.get(from).cloned().ok_or_else(|| anyhow!("{from} is not on the reMarkable"))?;
        let (dir, name) = to.rsplit_once('/').unwrap_or(("", to));
        let parent = self.ensure_dir(listing, dir)?;
        self.st.update_blob_document(&self.uid, &node.id, name, &parent)?;
        self.changed = true;
        self.audit(format_args!("document {}: moved from \"{from}\" to \"{to}\"", node.id));
        listing.docs.remove(from);
        let moved = Node { name: name.into(), parent, ..node };
        listing.by_id.insert(moved.id.clone(), moved.clone());
        listing.docs.insert(to.to_string(), moved);
        Ok(())
    }

    /// Into the reMarkable's own trash (what deleting a document on the tablet does).
    pub fn trash(&mut self, listing: &mut Listing, path: &str) -> Result<()> {
        let node = listing.docs.get(path).cloned().ok_or_else(|| anyhow!("{path} is not on the reMarkable"))?;
        self.st.update_blob_document(&self.uid, &node.id, &node.name, TRASH)?;
        self.changed = true;
        self.audit(format_args!("document {}: moved to the reMarkable's trash (\"{path}\")", node.id));
        listing.docs.remove(path);
        Ok(())
    }

    pub fn delete(&mut self, listing: &mut Listing, path: &str) -> Result<()> {
        let node = listing.docs.get(path).cloned().ok_or_else(|| anyhow!("{path} is not on the reMarkable"))?;
        self.st.delete_blob_document(&self.uid, &node.id)?;
        self.changed = true;
        self.audit(format_args!("document {}: deleted (\"{path}\")", node.id));
        listing.docs.remove(path);
        listing.by_id.remove(&node.id);
        Ok(())
    }

    pub fn remove_dir(&mut self, listing: &mut Listing, path: &str) -> Result<()> {
        let Some(id) = listing.dirs.get(path).cloned() else { return Ok(()) };
        // only while it is empty on the server: a document put there on the reMarkable since the listing stays
        if self.st.delete_empty_folder(&self.uid, &id)? {
            self.changed = true;
            self.audit(format_args!("folder {id}: deleted (\"{path}\", empty)"));
        } else {
            self.audit(format_args!("folder {id}: kept (\"{path}\"), something was put in it"));
        }
        listing.dirs.remove(path);
        Ok(())
    }

    /// True when the document has pages written on: any .rm file, or a file of text highlights
    /// (`<id>.highlights/<page>.json`, which documents from firmware before 3 carry and keep). An error when that cannot be found out: a
    /// document is only deleted or replaced when it is known to hold nothing written.
    pub fn annotated(&self, id: &str) -> Result<bool> {
        let tree = self.st.cached_tree(&self.uid).map_err(|e| anyhow!("the reMarkable's documents cannot be read ({e})"))?;
        let doc = tree.find_doc(id).map_err(|e| anyhow!("document {id} cannot be read ({e})"))?;
        Ok(doc.files.iter().any(|f| written_on(&f.entry_name)))
    }

    /// The document as a PDF with its handwriting drawn on.
    pub fn pdf_with_ink(&self, id: &str) -> Result<Vec<u8>> {
        self.st.export_blob_pdf(&self.uid, id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_with_the_parent_root_is_at_the_top_level() {
        let (_d, s) = crate::storage::testutil::storage();
        let st = Arc::new(s);
        let work = st.create_blob_folder("u", "Work", "root").unwrap();
        st.create_blob_folder("u", "Inner", &work.id).unwrap();
        let listing = Account::new(st, "u", crate::hub::Hub::new(), None).list().unwrap();
        assert_eq!(listing.dirs.get("Work"), Some(&work.id));
        assert!(listing.dirs.contains_key("Work/Inner"));
    }

    #[test]
    fn a_page_file_or_a_highlights_file_is_written_on() {
        assert!(written_on("doc/page.rm") && written_on("doc.highlights/page.json"));
        assert!(!written_on("doc.content") && !written_on("doc.pdf") && !written_on("doc/page-metadata.json") && !written_on("doc.pagedata"));
    }

    #[test]
    fn order_keys() {
        assert_eq!(next_idx(""), "ba");
        assert_eq!(next_idx("ba"), "bb");
        assert_eq!(next_idx("bz"), "bzb");
        assert_eq!(next_idx_n(2), "bc");
        let content = serde_json::json!({"cPages": {"pages": [
            {"id": "b", "idx": {"value": "bb"}, "template": {"value": "Lines"}},
            {"id": "a", "idx": {"value": "ba"}, "redir": {"value": 0}},
            {"id": "x", "idx": {"value": "bc"}, "deleted": {"value": 1}},
        ]}});
        assert_eq!(page_order(&content), [("a".to_string(), String::new()), ("b".to_string(), "Lines".to_string())]);
        assert_eq!(pdf_pages(&content), [("a".to_string(), Some(0)), ("b".to_string(), None)]);
    }
}
