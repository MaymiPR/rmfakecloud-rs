//! The JSON files the server keeps its own state in (`queue.json`, a tablet's `link.json`, the integrations'
//! `config.json` and `state.json`, the Mods settings): read and written in one way, so that a file that cannot be read
//! never turns into empty state silently.
//!
//! - A missing file is no state yet: [`load`] answers `None`.
//! - A file that is there but cannot be read (a disk error, no permission) is left where it is, and [`load`] answers
//!   [`Unreadable::Io`]: the caller refuses to go on rather than start empty and write over it.
//! - A file whose words do not parse (a torn write on a full disk, a field this server cannot read) is moved aside to
//!   `<name>.broken-<UTC time>` beside it and logged at error; [`load`] then answers `None`, as for a missing file,
//!   and the copy aside keeps every byte.
//! - An object written by a newer server (its `format` above [`FORMAT`]) is left where it is and refused with
//!   [`Unreadable::Newer`]: an older server must not drop what it cannot read by writing the file back.
//!
//! Each file moved aside or refused is listed in [`problems`], which the server's health shows.
//!
//! [`save`] writes atomically and adds `"format": FORMAT` to an object. A file with no `format` is format 1, the
//! layout before the field: every server reads it, and every older server ignores the field.

use serde::{de::DeserializeOwned, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// The format of the files written now. A change that an older server would misread raises it.
pub const FORMAT: u64 = 1;

/// Why a kept file was not read.
#[derive(Debug)]
pub enum Unreadable {
    /// The file is there and could not be read; it is left untouched.
    Io(PathBuf, std::io::Error),
    /// A newer server wrote it; it is left untouched.
    Newer(PathBuf, u64),
}

impl std::fmt::Display for Unreadable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Unreadable::Io(p, e) => write!(f, "{} cannot be read: {e}", p.display()),
            Unreadable::Newer(p, n) => write!(f, "{} was written by a newer server (format {n}, this one reads {FORMAT}); start that server again or restore the file from a backup", p.display()),
        }
    }
}

impl std::error::Error for Unreadable {}

/// A kept file that was not read as it is: moved aside, or refused and left where it is.
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Problem {
    /// The file the server reads.
    pub file: String,
    /// Where the unreadable copy is now; none when the file was left where it is.
    pub aside: Option<String>,
    /// Why it was not read.
    pub error: String,
    /// When, RFC 3339.
    pub at: String,
}

static PROBLEMS: Mutex<Vec<Problem>> = Mutex::new(Vec::new());

/// The files moved aside or refused since the server started, oldest first; a file refused again is listed once.
pub fn problems() -> Vec<Problem> {
    PROBLEMS.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
}

fn note(file: &Path, aside: Option<&Path>, error: String) {
    let file = file.display().to_string();
    let mut list = PROBLEMS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    list.retain(|p| p.aside.is_some() || p.file != file);
    list.push(Problem { file, aside: aside.map(|a| a.display().to_string()), error, at: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true) });
    if list.len() > 100 {
        list.remove(0);
    }
}

/// The state kept in `path`: `None` when there is none (or it was moved aside, see the module).
pub fn load<T: DeserializeOwned>(path: &Path) -> Result<Option<T>, Unreadable> {
    let data = match std::fs::read(path) {
        Ok(d) => d,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => {
            tracing::error!("{} cannot be read, so it is not used: {e}", path.display());
            note(path, None, e.to_string());
            return Err(Unreadable::Io(path.to_path_buf(), e));
        }
    };
    let error = match serde_json::from_slice::<serde_json::Value>(&data) {
        Ok(v) => {
            let format = v.get("format").and_then(|f| f.as_u64()).unwrap_or(1);
            if format > FORMAT {
                tracing::error!("{} was written by a newer server (format {format}); it is left as it is and not used", path.display());
                let refused = Unreadable::Newer(path.to_path_buf(), format);
                note(path, None, refused.to_string());
                return Err(refused);
            }
            match serde_json::from_value::<T>(v) {
                Ok(t) => return Ok(Some(t)),
                Err(e) => e.to_string(),
            }
        }
        Err(e) => e.to_string(),
    };
    put_aside(path, &error)?;
    Ok(None)
}

/// [`load`], with the default for no state; a file that is there and cannot be read gives the default too, and the
/// error log line. For state that can be rebuilt (a check's last answer), never for what only this file holds.
pub fn load_or_default<T: DeserializeOwned + Default>(path: &Path) -> T {
    load(path).ok().flatten().unwrap_or_default()
}

/// Moves `path` aside as `<name>.broken-<time>`, and lists it.
fn put_aside(path: &Path, error: &str) -> Result<(), Unreadable> {
    let now = chrono::Utc::now();
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let mut aside = path.with_file_name(format!("{name}.broken-{}", now.format("%Y%m%dT%H%M%SZ")));
    let mut n = 1;
    while aside.exists() {
        n += 1;
        aside = path.with_file_name(format!("{name}.broken-{}-{n}", now.format("%Y%m%dT%H%M%SZ")));
    }
    if let Err(e) = std::fs::rename(path, &aside) {
        tracing::error!("{} cannot be read ({error}) and cannot be moved aside: {e}", path.display());
        note(path, None, format!("{error}; it cannot be moved aside: {e}"));
        return Err(Unreadable::Io(path.to_path_buf(), e));
    }
    tracing::error!("{} cannot be read ({error}): kept as {}, and this server starts it again empty", path.display(), aside.display());
    note(path, Some(&aside), error.to_string());
    Ok(())
}

/// Writes `value` to `path` atomically, with `"format": FORMAT` when it is an object.
pub fn save<T: Serialize>(path: &Path, value: &T) -> anyhow::Result<()> {
    let mut v = serde_json::to_value(value)?;
    if let Some(o) = v.as_object_mut() {
        o.insert("format".into(), FORMAT.into());
    }
    crate::storage::write_atomic(path, &serde_json::to_vec_pretty(&v)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;

    #[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
    struct S {
        a: u32,
        #[serde(default)]
        b: String,
    }

    #[test]
    fn missing_is_none_and_saved_is_read_back() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("s.json");
        assert!(load::<S>(&p).unwrap().is_none());
        save(&p, &S { a: 3, b: "x".into() }).unwrap();
        let text = std::fs::read_to_string(&p).unwrap();
        assert!(text.contains("\"format\": 1"), "{text}");
        assert_eq!(load::<S>(&p).unwrap(), Some(S { a: 3, b: "x".into() }));
    }

    #[test]
    fn a_file_with_no_format_is_format_one() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("s.json");
        std::fs::write(&p, r#"{"a": 7}"#).unwrap();
        assert_eq!(load::<S>(&p).unwrap(), Some(S { a: 7, b: String::new() }));
        // an array has no format field and is read as it is
        std::fs::write(&p, "[1, 2]").unwrap();
        assert_eq!(load::<Vec<u32>>(&p).unwrap(), Some(vec![1, 2]));
    }

    #[test]
    fn words_that_do_not_parse_are_moved_aside_whole_and_listed() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("torn.json");
        std::fs::write(&p, r#"{"a": 1, "b": "#).unwrap();
        assert!(load::<S>(&p).unwrap().is_none());
        assert!(!p.exists());
        let aside: Vec<_> = std::fs::read_dir(d.path()).unwrap().flatten().map(|e| e.file_name().into_string().unwrap()).collect();
        assert_eq!(aside.len(), 1, "{aside:?}");
        assert!(aside[0].starts_with("torn.json.broken-"), "{aside:?}");
        assert_eq!(std::fs::read(d.path().join(&aside[0])).unwrap(), br#"{"a": 1, "b": "#);
        assert!(problems().iter().any(|k| k.file == p.display().to_string() && k.aside.as_deref() == Some(&*d.path().join(&aside[0]).display().to_string())));
        // a field of the wrong type is the same: moved aside, never dropped
        std::fs::write(&p, r#"{"a": "three"}"#).unwrap();
        assert!(load::<S>(&p).unwrap().is_none());
        assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 2);
    }

    #[test]
    fn a_newer_format_is_refused_and_left_alone() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("s.json");
        std::fs::write(&p, r#"{"format": 2, "a": 1}"#).unwrap();
        assert!(matches!(load::<S>(&p), Err(Unreadable::Newer(_, 2))));
        assert!(p.exists());
        assert_eq!(load_or_default::<S>(&p), S::default());
        assert!(p.exists());
        assert_eq!(problems().iter().filter(|k| k.file == p.display().to_string()).count(), 1, "listed once");
    }

    #[cfg(unix)]
    #[test]
    fn a_file_that_cannot_be_read_is_refused_and_left_alone() {
        let d = tempfile::tempdir().unwrap();
        // a folder where the file should be: reading it fails with an error other than "not found"
        let p = d.path().join("s.json");
        std::fs::create_dir(&p).unwrap();
        assert!(matches!(load::<S>(&p), Err(Unreadable::Io(..))));
        assert!(p.is_dir());
    }
}
