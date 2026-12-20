//! The crc32c of each blob, kept so that a download reads the blob once instead of twice.
//!
//! A blob's crc stays right while its size and modification time do: a blob written behind the server's back (by
//! another program, or restored from a backup) gets a new crc on its next download. Each user's crcs are kept in
//! `.crc32c` beside the `.tree` cache, one line `<blob id> <size> <modified, ns> <crc32c>` per blob, the last line of
//! an id winning. The file is only a cache: when it is missing or damaged, the crcs are computed again.

use super::Storage;
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

const CRC_FILE: &str = ".crc32c";

/// What a crc is valid for: the blob's size and modification time.
type Stamp = (u64, u128);
/// One user's crcs by blob id.
pub(super) type Crcs = HashMap<String, (Stamp, u32)>;

fn stamp(meta: &std::fs::Metadata) -> Option<Stamp> {
    let modified = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_nanos();
    Some((meta.len(), modified))
}

fn parse(text: &str) -> (Crcs, usize) {
    let mut crcs = Crcs::new();
    let mut lines = 0;
    for line in text.lines() {
        lines += 1;
        let f: Vec<&str> = line.split(' ').collect();
        if let [id, size, modified, crc] = f[..] {
            if let (Ok(size), Ok(modified), Ok(crc)) = (size.parse(), modified.parse(), crc.parse()) {
                crcs.insert(id.to_string(), ((size, modified), crc));
            }
        }
    }
    (crcs, lines)
}

fn line(id: &str, (size, modified): Stamp, crc: u32) -> String {
    format!("{id} {size} {modified} {crc}\n")
}

impl Storage {
    fn crc_file(&self, uid: &str) -> anyhow::Result<PathBuf> {
        Ok(self.user_path(uid)?.join(CRC_FILE))
    }

    /// Runs `f` on the user's crcs, read from `.crc32c` the first time (and written again without the lines that
    /// were replaced, when there are many).
    fn with_crcs<T>(&self, uid: &str, f: impl FnOnce(&mut Crcs, &Path) -> T) -> anyhow::Result<T> {
        let file = self.crc_file(uid)?;
        let mut all = self.crcs.lock();
        if !all.contains_key(uid) {
            let (crcs, lines) = parse(&std::fs::read_to_string(&file).unwrap_or_default());
            if lines > 2 * crcs.len() + 64 {
                let text: String = crcs.iter().map(|(id, (s, c))| line(id, *s, *c)).collect();
                if let Err(e) = super::write_atomic(&file, text.as_bytes()) {
                    tracing::warn!("could not tidy {}: {e}", file.display());
                }
            }
            all.insert(uid.to_string(), crcs);
        }
        Ok(f(all.get_mut(uid).expect("just inserted"), &file))
    }

    /// Remembers the crc of the blob at `path`, which was just written with these bytes.
    pub(crate) fn remember_crc(&self, uid: &str, id: &str, path: &Path, crc: u32) {
        let Some(s) = std::fs::metadata(path).ok().as_ref().and_then(stamp) else { return };
        let res = self.with_crcs(uid, |crcs, file| {
            if crcs.get(id) == Some(&(s, crc)) {
                return Ok(());
            }
            crcs.insert(id.to_string(), (s, crc));
            std::fs::OpenOptions::new().create(true).append(true).open(file)?.write_all(line(id, s, crc).as_bytes())
        });
        if let Err(e) = res.and_then(|r| r.map_err(Into::into)) {
            tracing::warn!("could not keep the crc of blob {id}: {e}");
        }
    }

    /// Whether blob `id` on disk holds exactly `data`, as far as is known without reading it: its crc is kept for the
    /// file as it is now, and it is the crc of `data`. A blob with no crc kept (one from before crcs were kept, or one
    /// changed behind the server's back) counts as not known.
    pub(crate) fn holds_blob(&self, uid: &str, id: &str, data: &[u8]) -> bool {
        let Ok(path) = self.blob_file(uid, id) else { return false };
        let Some(s) = std::fs::metadata(&path).ok().filter(|m| m.is_file()).as_ref().and_then(stamp) else { return false };
        if s.0 != data.len() as u64 {
            return false;
        }
        let kept = self.with_crcs(uid, |crcs, _| crcs.get(id).filter(|(k, _)| *k == s).map(|(_, c)| *c));
        matches!(kept, Ok(Some(crc)) if crc == crc32c::crc32c(data))
    }

    /// The crc32c of the blob at `path`: the one kept for it while the file is unchanged, else computed from the
    /// file (and kept).
    pub(crate) fn blob_crc(&self, uid: &str, id: &str, path: &Path, meta: &std::fs::Metadata) -> anyhow::Result<u32> {
        let s = stamp(meta);
        if let Some(s) = s {
            if let Ok(Some(crc)) = self.with_crcs(uid, |crcs, _| crcs.get(id).filter(|(k, _)| *k == s).map(|(_, c)| *c)) {
                return Ok(crc);
            }
        }
        let crc = super::blob::file_crc32c(path)?;
        if s.is_some() {
            self.remember_crc(uid, id, path, crc);
        }
        Ok(crc)
    }
}

#[cfg(test)]
mod tests {
    use super::super::testutil::storage;
    use super::*;

    #[test]
    fn a_kept_crc_is_used_while_the_blob_is_unchanged() {
        let (_d, s) = storage();
        let id = "ab".repeat(32);
        s.store_blob("u", &id, b"hello").unwrap();
        let first = s.load_blob("u", &id).unwrap();
        assert_eq!(first.hash, format!("crc32c={}", crate::util::crc32c_b64(b"hello")));
        let kept = std::fs::read_to_string(s.crc_file("u").unwrap()).unwrap();
        assert!(kept.starts_with(&format!("{id} 5 ")), "{kept}");
        // a fresh server reads it back from the file
        s.crcs.lock().clear();
        assert_eq!(s.load_blob("u", &id).unwrap().hash, first.hash);
        // a blob changed behind the server's back gets its crc computed again
        let path = s.blob_file("u", &id).unwrap();
        std::fs::write(&path, b"other bytes").unwrap();
        assert_eq!(s.load_blob("u", &id).unwrap().hash, format!("crc32c={}", crate::util::crc32c_b64(b"other bytes")));
    }

    #[test]
    fn a_damaged_crc_file_is_only_a_cache() {
        let (_d, s) = storage();
        let id = "cd".repeat(32);
        s.store_blob("u", &id, b"data").unwrap();
        std::fs::write(s.crc_file("u").unwrap(), "garbage\nab 1 2\n").unwrap();
        s.crcs.lock().clear();
        assert_eq!(s.load_blob("u", &id).unwrap().hash, format!("crc32c={}", crate::util::crc32c_b64(b"data")));
    }

    #[test]
    fn replaced_lines_are_tidied_away() {
        let (_d, s) = storage();
        let id = "ef".repeat(32);
        let text: String = (0..100).map(|i| line(&id, (4, i), 7)).collect();
        std::fs::create_dir_all(s.user_path("u").unwrap()).unwrap();
        std::fs::write(s.crc_file("u").unwrap(), text).unwrap();
        s.with_crcs("u", |c, _| assert_eq!(c.len(), 1)).unwrap();
        assert_eq!(std::fs::read_to_string(s.crc_file("u").unwrap()).unwrap(), line(&id, (4, 99), 7));
    }
}
