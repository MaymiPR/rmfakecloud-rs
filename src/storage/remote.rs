//! One user's blob store as the `sync::Remote` of the shared rmapi library, so that the server changes a library
//! the way rmapi does: through `Tree::commit`, which uploads the blobs first, writes every document's size as the sum
//! of its files, keeps the root's schema and tries again when a tablet moved the root in between.
//!
//! Everything stays in this process: the blobs are the files of the user's sync folder and the root is the same
//! compare-and-set the tablets' `/sync/v3/root` uses.

use super::blob::{BlobError, ROOT_BLOB};
use super::Storage;
use anyhow::Result;
use rmapi::sync::{Remote, RootInfo, Tree};
use std::sync::Arc;
use crate::sync::Mutex;

/// How many documents a mirror reads at once.
const MIRROR_THREADS: usize = 4;

/// The blob store of user `uid`. `broadcast` is called after a root write that asked for one; it tells the user's
/// tablets that the library changed.
pub struct StoreRemote<'a> {
    st: &'a Storage,
    uid: &'a str,
    broadcast: Option<&'a (dyn Fn() + Sync)>,
}

impl<'a> StoreRemote<'a> {
    pub fn new(st: &'a Storage, uid: &'a str, broadcast: Option<&'a (dyn Fn() + Sync)>) -> StoreRemote<'a> {
        StoreRemote { st, uid, broadcast }
    }
}

/// A failure of the store as the library's error: a missing blob is status 404, anything else an I/O error.
fn store_error(e: anyhow::Error, method: &str, what: &str) -> rmapi::Error {
    if e.downcast_ref::<BlobError>() == Some(&BlobError::NotFound) {
        return rmapi::Error::Status { method: method.into(), url: what.into(), status: 404, detail: String::new() };
    }
    rmapi::Error::Io(std::io::Error::other(format!("{what}: {e:#}")))
}

impl Remote for StoreRemote<'_> {
    fn get_root(&self) -> rmapi::Result<RootInfo> {
        let (hash, generation) = self.st.read_root(self.uid).map_err(|e| store_error(e, "GET", ROOT_BLOB))?;
        // an account without a root gets the configured schema, as `create_empty_root` writes it
        let schema_version = if hash.is_empty() { self.st.cfg.hash_schema_version.parse().ok() } else { None };
        Ok(RootInfo { hash, generation, schema_version })
    }

    fn put_root(&self, hash: &str, generation: i64, broadcast: bool) -> rmapi::Result<i64> {
        if !self.st.blob_exists(self.uid, hash) {
            return Err(rmapi::Error::Status {
                method: "PUT".into(),
                url: ROOT_BLOB.into(),
                status: 400,
                detail: format!(": the root index {hash} is not stored"),
            });
        }
        let generation = self.st.store_root(self.uid, hash.as_bytes(), generation).map_err(|e| match e.downcast_ref::<BlobError>() {
            Some(BlobError::WrongGeneration(_)) => rmapi::Error::WrongGeneration,
            _ => store_error(e, "PUT", ROOT_BLOB),
        })?;
        if broadcast {
            if let Some(tell) = self.broadcast {
                tell();
            }
        }
        Ok(generation)
    }

    fn get_blob(&self, hash: &str, filename: &str) -> rmapi::Result<Vec<u8>> {
        self.st.read_blob(self.uid, hash).map_err(|e| store_error(e, "GET", &format!("{hash} ({filename})")))
    }

    fn put_blob(&self, hash: &str, filename: &str, data: &[u8]) -> rmapi::Result<()> {
        // A file blob is named by the SHA-256 of its bytes, so one already there with these bytes need not be written
        // again. It is skipped only when its kept crc says so; a blob with the right size and other bytes (a write cut
        // off by a crash before uploads were synced) is written again. An index is always written: a schema 3 index is
        // named by the hash of its rows' hashes, which leaves out the sizes, so a root that heals a wrong size has the
        // name of the one it replaces.
        if !filename.ends_with(".docSchema") && self.st.holds_blob(self.uid, hash, data) {
            return Ok(());
        }
        self.st.store_blob(self.uid, hash, data).map_err(|e| store_error(e, "PUT", &format!("{hash} ({filename})")))
    }
}

/// An empty library as the server keeps one: lenient, so that one document whose files cannot be read is kept as it
/// is (and logged) instead of blocking every change of its user.
fn server_tree() -> Tree {
    Tree { lenient: true, ..Default::default() }
}

impl Storage {
    /// The library of user `uid` as rmapi mirrors it, kept in memory between commits so that a commit reads only
    /// the documents that changed since the last one. One lock per user: commits of one user run one at a time.
    fn library(&self, uid: &str) -> Arc<Mutex<Tree>> {
        self.libraries.lock().entry(uid.to_string()).or_insert_with(|| Arc::new(Mutex::new(server_tree()))).clone()
    }

    /// Changes the library of user `uid` with rmapi's `Tree::commit`: `change` runs on the current library and runs
    /// again on a fresh copy when a tablet moved the root in between. `broadcast` is called once the new root is
    /// stored; with `None` the tablets are not told. Returns what `change` produced on the run that was committed.
    /// The reading and writing runs off the async workers ([`crate::sync::off_worker`]).
    pub fn commit<T>(
        &self,
        uid: &str,
        broadcast: Option<&(dyn Fn() + Sync)>,
        change: impl FnMut(&mut Tree, &dyn Remote) -> rmapi::Result<T>,
    ) -> Result<T> {
        crate::sync::off_worker(|| self.commit_here(uid, broadcast, change))
    }

    fn commit_here<T>(
        &self,
        uid: &str,
        broadcast: Option<&(dyn Fn() + Sync)>,
        mut change: impl FnMut(&mut Tree, &dyn Remote) -> rmapi::Result<T>,
    ) -> Result<T> {
        let library = self.library(uid);
        let mut tree = library.lock();
        let remote = StoreRemote::new(self, uid, broadcast);
        let mut out = None;
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            tree.mirror(&remote, MIRROR_THREADS).and_then(|_| {
                for (id, why) in tree.broken() {
                    tracing::warn!("document {id} cannot be read and is kept as it is: {why}");
                }
                tree.commit(&remote, broadcast.is_some(), MIRROR_THREADS, |t, r| {
                    out = Some(change(t, r)?);
                    Ok(())
                })
            })
        }));
        let result = match result {
            Ok(r) => r,
            Err(panic) => {
                // a panic half way may leave a half changed copy: as after an error, the next commit reads it again
                *tree = server_tree();
                std::panic::resume_unwind(panic)
            }
        };
        match result {
            Ok(()) => Ok(out.expect("a commit runs its change")),
            Err(e) => {
                // the copy may hold a change that was not committed; the next commit reads the library again
                *tree = server_tree();
                Err(e.into())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::testutil::storage;
    use super::*;
    use rmapi::sync::{Doc, Entry, Index, Schema};
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn meta(name: &str, kind: &str, parent: &str) -> Vec<u8> {
        format!(r#"{{"visibleName":"{name}","type":"{kind}","parent":"{parent}","lastModified":"1700000000000","createdTime":"1","new":false,"tabletOnly":7}}"#).into_bytes()
    }

    /// A folder `a` and a document `b` in it, committed through the store.
    fn library(s: &Storage) {
        s.commit("u", None, |t, r| {
            t.insert(Doc::from_files(r, "a", vec![("a.metadata".into(), meta("A", "CollectionType", ""))])?)?;
            t.insert(Doc::from_files(
                r,
                "b",
                vec![("b.metadata".into(), meta("B", "DocumentType", "a")), ("b.content".into(), br#"{"formatVersion":2,"zoomMode":"bestFit"}"#.to_vec())],
            )?)
        })
        .unwrap();
    }

    fn root_rows(s: &Storage) -> (Schema, Vec<Entry>) {
        let (hash, _) = s.read_root("u").unwrap();
        let i = Index::parse(&s.read_blob("u", &hash).unwrap()).unwrap();
        (i.schema, i.entries)
    }

    fn fresh(s: &Storage) -> Tree {
        let mut t = Tree::default();
        t.mirror(&StoreRemote::new(s, "u", None), 1).unwrap();
        t
    }

    #[test]
    fn an_empty_account_gets_the_configured_schema() {
        let (_d, s) = storage();
        let r = StoreRemote::new(&s, "u", None);
        let root = r.get_root().unwrap();
        assert_eq!((root.hash.as_str(), root.generation, root.schema_version), ("", 0, Some(3)));
        library(&s);
        assert_eq!(root_rows(&s).0, Schema::V3);
        assert_eq!(r.get_root().unwrap().schema_version, None, "a stored root says its schema itself");
    }

    #[test]
    fn a_move_keeps_sizes_unknown_fields_and_the_schema() {
        let (_d, s) = storage();
        library(&s);
        // a tablet that writes schema 4 roots: the server keeps writing schema 4
        let mut t = fresh(&s);
        let r = StoreRemote::new(&s, "u", None);
        t.schema = Schema::V4;
        t.commit(&r, false, 1, |_, _| Ok(())).unwrap();
        assert_eq!(root_rows(&s).0, Schema::V4);

        let told = AtomicUsize::new(0);
        let tell = || {
            told.fetch_add(1, Ordering::SeqCst);
        };
        s.commit("u", Some(&tell), |t, r| {
            let d = t.doc_mut("b").unwrap();
            d.edit_metadata(r, |m| {
                m.0.set("parent", "");
                m.0.set("visibleName", "B moved");
            })?;
            d.store_index(r)
        })
        .unwrap();
        assert_eq!(told.load(Ordering::SeqCst), 1, "the tablets are told once");
        let (schema, rows) = root_rows(&s);
        assert_eq!(schema, Schema::V4, "the root keeps its schema");
        let t = fresh(&s);
        let b = t.doc("b").unwrap();
        assert_eq!(b.metadata.visible_name(), "B moved");
        assert_eq!(b.metadata.0.int("tabletOnly"), Some(7), "unknown fields survive");
        assert_eq!(b.content.as_ref().unwrap().0.str("zoomMode"), Some("bestFit"), "the content is not rewritten");
        for row in rows {
            let d = t.doc(&row.id).unwrap();
            assert_eq!(row.size, d.files_size(), "the size of {} is the sum of its files", row.id);
            assert_eq!(row.subfiles as usize, d.files.len());
        }
        // the server's own view of the account (the web ui, the device api) sees the commit
        let view = s.cached_tree("u").unwrap();
        let b = view.find_doc("b").unwrap();
        assert_eq!((b.meta.document_name.as_str(), b.meta.parent.as_str()), ("B moved", ""));
        assert_eq!(b.entry.size, b.files.iter().map(|f| f.size).sum::<i64>());
    }

    /// A change that panics half way leaves nothing of itself: the library is read again, and the next commit of the
    /// same account works.
    #[test]
    fn a_commit_that_panics_leaves_the_library_as_stored() {
        let (_d, s) = storage();
        library(&s);
        let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            s.commit("u", None, |t, r| -> rmapi::Result<()> {
                let d = t.doc_mut("b").unwrap();
                d.edit_metadata(r, |m| m.0.set("visibleName", "half done"))?;
                panic!("a change that panics half way");
            })
        }));
        assert!(panicked.is_err());
        s.commit("u", None, |t, _| {
            assert_ne!(t.doc("b").unwrap().metadata.visible_name(), "half done", "the half done copy is gone");
            Ok(())
        })
        .unwrap();
        assert_ne!(fresh(&s).doc("b").unwrap().metadata.visible_name(), "half done");
    }

    #[test]
    fn a_document_with_a_missing_blob_does_not_block_a_rename() {
        let (_d, s) = storage();
        library(&s);
        s.commit("u", None, |t, r| t.insert(Doc::from_files(r, "c", vec![("c.metadata".into(), meta("C", "DocumentType", ""))])?)).unwrap();
        // the blob of b's .metadata is gone, and the server's library is read again from the store
        let t = fresh(&s);
        let lost = t.doc("b").unwrap().file(".metadata").unwrap().hash.clone();
        std::fs::remove_file(s.blob_dir("u").unwrap().join(&lost)).unwrap();
        s.libraries.lock().clear();
        // a web ui rename of c
        s.update_blob_document("u", "c", "C renamed", "").unwrap();
        let mut t = Tree { lenient: true, ..Default::default() };
        t.mirror(&StoreRemote::new(&s, "u", None), 1).unwrap();
        assert_eq!(t.doc("c").unwrap().metadata.visible_name(), "C renamed");
        let b = t.doc("b").expect("the broken document is kept");
        assert!(b.broken.is_some(), "and marked broken");
        let (_, rows) = root_rows(&s);
        assert!(rows.iter().any(|row| row.id == "b"), "its row stays in the root");
    }

    #[test]
    fn a_file_blob_that_is_there_is_not_written_again() {
        let (_d, s) = storage();
        let r = StoreRemote::new(&s, "u", None);
        let id = "ab".repeat(32);
        r.put_blob(&id, "x.metadata", b"same bytes").unwrap();
        let path = s.blob_file("u", &id).unwrap();
        let old = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
        std::fs::File::options().write(true).open(&path).unwrap().set_modified(old).unwrap();
        let modified = || std::fs::metadata(&path).unwrap().modified().unwrap();
        // changed behind the server's back (here only its time): its crc is not known, so it is written again
        r.put_blob(&id, "x.metadata", b"same bytes").unwrap();
        assert_ne!(modified(), old);
        // the blob as the server wrote it, with its crc kept: left as it is
        let written = modified();
        std::thread::sleep(std::time::Duration::from_millis(20));
        r.put_blob(&id, "x.metadata", b"same bytes").unwrap();
        assert_eq!(modified(), written, "the same blob is left as it is");
        // a short one (a write cut off) is written again
        std::fs::write(&path, b"same").unwrap();
        r.put_blob(&id, "x.metadata", b"same bytes").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"same bytes");
        // the right size with other bytes, whose crc a download worked out from those bytes: written again
        std::fs::write(&path, b"sane bytes").unwrap();
        let meta = std::fs::metadata(&path).unwrap();
        s.blob_crc("u", &id, &path, &meta).unwrap();
        r.put_blob(&id, "x.metadata", b"same bytes").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"same bytes");
        // an index is always written: its name leaves out the sizes
        let index = "cd".repeat(32);
        r.put_blob(&index, "x.docSchema", b"3\n").unwrap();
        let ipath = s.blob_file("u", &index).unwrap();
        std::fs::File::options().write(true).open(&ipath).unwrap().set_modified(old).unwrap();
        r.put_blob(&index, "x.docSchema", b"3\n").unwrap();
        assert_ne!(std::fs::metadata(&ipath).unwrap().modified().unwrap(), old);
    }

    #[test]
    fn a_stale_size_is_healed() {
        let (_d, s) = storage();
        library(&s);
        // a root written by another program with a wrong size for `a`
        let (_, mut rows) = root_rows(&s);
        rows.iter_mut().find(|e| e.id == "a").unwrap().size = 1;
        let (bytes, hash) = Index::serialize(Schema::V3, &mut rows).unwrap();
        s.store_blob("u", &hash, &bytes).unwrap();
        let g = s.root_generation("u").unwrap();
        s.store_root("u", hash.as_bytes(), g).unwrap();
        s.commit("u", None, |_, _| Ok(())).unwrap();
        let t = fresh(&s);
        assert!(root_rows(&s).1.iter().all(|row| row.size == t.doc(&row.id).unwrap().files_size()));
    }

    #[test]
    fn a_tablet_sync_in_between_is_merged_and_retried() {
        let (_d, s) = storage();
        library(&s);
        let mut runs = 0;
        s.commit("u", None, |t, _| {
            runs += 1;
            if runs == 1 {
                // a tablet adds a document and moves the root while the server's change runs
                let mut other = fresh(&s);
                other.commit(&StoreRemote::new(&s, "u", None), true, 1, |o, r| {
                    o.insert(Doc::from_files(r, "c", vec![("c.metadata".into(), meta("C", "DocumentType", ""))])?)
                })?;
            }
            t.remove("a");
            Ok(())
        })
        .unwrap();
        assert_eq!(runs, 2, "the change ran again on the tablet's root");
        let ids: Vec<String> = fresh(&s).docs.iter().map(|d| d.id().to_string()).collect();
        assert_eq!(ids, ["b", "c"]);
    }

    #[test]
    fn a_failed_change_leaves_nothing_behind() {
        let (_d, s) = storage();
        library(&s);
        let g = s.root_generation("u").unwrap();
        let e = s
            .commit("u", None, |t, r| -> rmapi::Result<()> {
                t.insert(Doc::from_files(r, "c", vec![("c.metadata".into(), meta("C", "DocumentType", ""))])?)?;
                Err(rmapi::Error::Invalid("refused".into()))
            })
            .unwrap_err();
        assert!(e.to_string().contains("refused"), "{e}");
        assert_eq!(s.root_generation("u").unwrap(), g, "the root did not move");
        // the next commit does not carry the document the failed one inserted
        s.commit("u", None, |_, _| Ok(())).unwrap();
        assert!(fresh(&s).doc("c").is_none());
    }

    #[test]
    fn patch_keeps_the_id_and_the_store_answers_like_a_cloud() {
        let (_d, s) = storage();
        library(&s);
        let page = b"reMarkable .lines file, version=6          ".to_vec();
        s.commit("u", None, |t, r| t.patch(r, "b", &[("b/p1.rm".into(), page.clone())], &[])).unwrap();
        let t = fresh(&s);
        let b = t.doc("b").unwrap();
        assert_eq!(b.files.len(), 3);
        assert_eq!(root_rows(&s).1.iter().find(|e| e.id == "b").unwrap().size, b.files_size());

        let r = StoreRemote::new(&s, "u", None);
        let missing = "0".repeat(64);
        assert!(matches!(r.get_blob(&missing, "x.rm"), Err(rmapi::Error::Status { status: 404, .. })));
        assert!(matches!(r.put_root(&missing, 0, false), Err(rmapi::Error::Status { status: 400, .. })));
        let (hash, g) = s.read_root("u").unwrap();
        assert!(matches!(r.put_root(&hash, g - 1, false), Err(rmapi::Error::WrongGeneration)));
        assert_eq!(r.put_root(&hash, g, false).unwrap(), g + 1);
    }
}
