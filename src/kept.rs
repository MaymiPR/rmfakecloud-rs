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
use crate::sync::Mutex;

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
    PROBLEMS.lock().clone()
}

/// Lists a file that was not read; answers whether it is new, so that a refused file read again and again (on every
/// request) is logged once and not each time.
fn note(file: &Path, aside: Option<&Path>, error: String) -> bool {
    let file = file.display().to_string();
    let mut list = PROBLEMS.lock();
    let again = aside.is_none() && list.iter().any(|p| p.aside.is_none() && p.file == file && p.error == error);
    list.retain(|p| p.aside.is_some() || p.file != file);
    list.push(Problem { file, aside: aside.map(|a| a.display().to_string()), error, at: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true) });
    if list.len() > 100 {
        list.remove(0);
    }
    !again
}

/// What is wrong with a file that does not parse, by its kind and place only. serde's own message quotes the value it
/// met ("invalid type: string \"...\""), and in a config or link file that value can be a password, a token or the
/// link's proof: it never reaches the log, the Needs you list or the health report.
fn kind_of(e: &serde_json::Error) -> String {
    use serde_json::error::Category;
    let kind = match e.classify() {
        Category::Io => "a read error",
        Category::Syntax => "not JSON",
        Category::Data => "a value of the wrong type or a missing field",
        Category::Eof => "cut short",
    };
    if e.line() == 0 {
        kind.to_string()
    } else {
        format!("{kind} at line {}, column {}", e.line(), e.column())
    }
}

/// The most characters of an error's words that are kept for the log and the pages.
pub const MOST_WORDS: usize = 200;

/// `words` cut to `most` characters.
pub fn cut(words: &str, most: usize) -> String {
    match words.char_indices().nth(most) {
        Some((at, _)) => format!("{}...", &words[..at]),
        None => words.to_string(),
    }
}

/// An error's words as they may be kept and shown: a JSON error as its kind and place only (see [`kind_of`]), a
/// request's error without its address, the whole cut to [`MOST_WORDS`].
pub fn error_words(err: &anyhow::Error) -> String {
    let parts: Vec<String> = err
        .chain()
        .map(|e| {
            if let Some(j) = e.downcast_ref::<serde_json::Error>() {
                kind_of(j)
            } else if let Some(r) = e.downcast_ref::<reqwest::Error>() {
                let words = r.to_string();
                r.url().map(|u| words.replace(u.as_str(), "the address")).unwrap_or(words)
            } else {
                e.to_string()
            }
        })
        .collect();
    cut(&parts.join(": "), MOST_WORDS)
}

/// The state kept in `path`: `None` when there is none (or it was moved aside, see the module).
pub fn load<T: DeserializeOwned>(path: &Path) -> Result<Option<T>, Unreadable> {
    let data = match std::fs::read(path) {
        Ok(d) => d,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => {
            if note(path, None, e.to_string()) {
                tracing::error!("{} cannot be read, so it is not used: {e}", path.display());
            }
            return Err(Unreadable::Io(path.to_path_buf(), e));
        }
    };
    let error = match serde_json::from_slice::<serde_json::Value>(&data) {
        Ok(v) => {
            let format = v.get("format").and_then(|f| f.as_u64()).unwrap_or(1);
            if format > FORMAT {
                let refused = Unreadable::Newer(path.to_path_buf(), format);
                if note(path, None, refused.to_string()) {
                    tracing::error!("{} was written by a newer server (format {format}); it is left as it is and not used", path.display());
                }
                return Err(refused);
            }
            // read from the words again, not from `v`, so that a wrong value's error has its line and column
            match serde_json::from_slice::<T>(&data) {
                Ok(t) => return Ok(Some(t)),
                Err(e) => kind_of(&e),
            }
        }
        Err(e) => kind_of(&e),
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
        if note(path, None, format!("{error}; it cannot be moved aside: {e}")) {
            tracing::error!("{} cannot be read ({error}) and cannot be moved aside: {e}", path.display());
        }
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

    /// serde's message for a wrong type quotes the value; only the kind and place are kept, never the value.
    #[test]
    fn a_value_of_the_wrong_type_is_never_quoted() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("link.json");
        let secret = "proof-CHANGE_ME-5f3a9c";
        std::fs::write(&p, format!("{{\n  \"a\": \"{secret}\"\n}}")).unwrap();
        assert!(load::<S>(&p).unwrap().is_none());
        let listed = problems().into_iter().find(|k| k.file == p.display().to_string()).expect("listed");
        assert_eq!(listed.error, "a value of the wrong type or a missing field at line 2, column 31");
        assert!(!format!("{listed:?}").contains(secret));
        // a value that breaks the JSON itself is not quoted either
        std::fs::write(&p, format!("{{\"a\": {secret}}}")).unwrap();
        assert!(load::<S>(&p).unwrap().is_none());
        let all = format!("{:?}", problems());
        assert!(!all.contains(secret) && !all.contains("proof"), "{all}");
    }

    /// An error made from a JSON error that quotes a value keeps only its kind and place, whatever wraps it.
    #[test]
    fn an_error_chain_never_quotes_a_value() {
        let secret = "token-CHANGE_ME-77";
        let j = serde_json::from_str::<S>(&format!(r#"{{"a": "{secret}"}}"#)).unwrap_err();
        let e = anyhow::Error::new(j).context("the vault's settings cannot be read");
        let words = error_words(&e);
        assert!(!words.contains(secret), "{words}");
        assert!(words.starts_with("the vault's settings cannot be read: a value of the wrong type"), "{words}");
        assert_eq!(error_words(&anyhow::anyhow!("{}", "x".repeat(500))).chars().count(), MOST_WORDS + 3);
    }

    /// A refused file is listed once however often it is read, so its error is logged once.
    #[test]
    fn a_file_refused_again_is_noted_once() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("s.json");
        std::fs::write(&p, r#"{"format": 9}"#).unwrap();
        let refused = || Unreadable::Newer(p.clone(), 9).to_string();
        assert!(note(&p, None, refused()));
        assert!(!note(&p, None, refused()));
        assert!(note(&p, None, "another error".into()));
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
