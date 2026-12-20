//! rmConverter (github.com/MaymiPR/rmConverter), the converter that runs on the tablet itself (docs/usage/convert.md):
//! its program `rm-convert`, xovi's start hook that runs it as a transient unit, and the Convert entry's patch.
//! Everything it writes on the tablet is under /home/root.
//!
//! The image builds rmConverter at the commit `tablet/rmconverter.pin` names, and its build fails unless every file has
//! the sha256 the pin gives (rmConverter's builds are reproducible). The files sit in the image at `/tablet/rmconverter`;
//! this server checks each against the same pin again before it sends it, and the dispatcher checks the sum it is given
//! before it keeps a file. Nothing is downloaded.

use super::proxy::sha256;
#[cfg(test)]
use crate::sync::Mutex;
use std::path::PathBuf;

/// The pin: `# commit <hash>`, then one `<sha256>  <file>` line for each file, as rmConverter's SHA256SUMS lists them.
pub const PIN: &str = include_str!("../../tablet/rmconverter.pin");
/// Where the image holds the files.
pub const DIR: &str = "/tablet/rmconverter";
/// Where they go on the tablet.
pub const TABLET_PROGRAM: &str = "/home/root/rm-convert/rm-convert";
pub const TABLET_HOOK: &str = "/home/root/xovi/scripts/post-start/rm-convert.sh";
pub const TABLET_PATCH: &str = "/home/root/xovi/exthome/qt-resource-rebuilder/rm-convert-3.29.qmd";
/// The largest file this server sends: the dispatcher takes a program of at most 32 MB.
const LARGEST: u64 = 32 << 20;

/// Another pin and another folder in their place, for the tests.
#[cfg(test)]
static TESTED: Mutex<Option<(&'static str, PathBuf)>> = Mutex::new(None);

#[cfg(test)]
pub fn set_for_test(t: Option<(&'static str, PathBuf)>) {
    *TESTED.lock() = t;
}

fn pin() -> &'static str {
    #[cfg(test)]
    if let Some((p, _)) = &*TESTED.lock() {
        return p;
    }
    PIN
}

fn dir() -> PathBuf {
    #[cfg(test)]
    if let Some((_, d)) = &*TESTED.lock() {
        return d.clone();
    }
    PathBuf::from(DIR)
}

/// The commit of rmConverter the files are built from.
pub fn commit() -> &'static str {
    pin().lines().find_map(|l| l.strip_prefix("# commit ")).map(str::trim).unwrap_or("")
}

/// The commit, short, as the tablet's page shows it.
pub fn version() -> &'static str {
    let c = commit();
    &c[..8.min(c.len())]
}

/// A file's pinned sha256.
pub fn sum(name: &str) -> Option<&'static str> {
    pin().lines().filter(|l| !l.starts_with('#')).find_map(|l| {
        let (s, n) = l.split_once("  ")?;
        (n.trim() == name).then_some(s.trim())
    })
}

/// The program's pinned sums, either board's: a tablet that runs one of them runs this server's build.
pub fn program_sums() -> Vec<&'static str> {
    ["rm-convert-aarch64", "rm-convert-armv7"].into_iter().filter_map(sum).collect()
}

/// Whether this server's image holds the build: a server run outside its image has nothing to install.
pub fn available() -> bool {
    ["rm-convert-aarch64", "rm-convert-armv7"].iter().any(|n| dir().join(n).is_file())
}

/// The files for a board, as they are named in the image: the program, the hook, the patch. None for a board there is
/// no build for.
pub fn files(board: &str) -> Option<[&'static str; 3]> {
    let program = match board.trim() {
        "reMarkable Ferrari" | "reMarkable Chiappa" | "reMarkable Tatsu" => "rm-convert-aarch64",
        "reMarkable 1.0" | "reMarkable Prototype 1" | "reMarkable 2.0" => "rm-convert-armv7",
        _ => return None,
    };
    Some([program, "rm-convert.sh", "rm-convert-3.29.qmd"])
}

/// A file from the image, checked against its pin.
pub fn file(name: &str) -> Result<Vec<u8>, String> {
    let want = sum(name).ok_or_else(|| format!("rmConverter's pin names no {name}"))?;
    let at = dir().join(name);
    let size = std::fs::metadata(&at).map(|m| m.len()).map_err(|_| "this server's image has no rmConverter build".to_string())?;
    if size > LARGEST {
        return Err(format!("rmConverter's {name} in this server's image is larger than any build of it, so it was not used"));
    }
    let data = std::fs::read(&at).map_err(|e| format!("rmConverter's {name} could not be read: {e}"))?;
    if sha256(&data) != want {
        tracing::warn!("rmconverter {}: {name} in the image does not match its pinned sha256", version());
        return Err(format!("rmConverter's {name} in this server's image does not match its pinned checksum, so it was not used"));
    }
    Ok(data)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The pin as the image build and the CI job read it: a commit and the four files, each once.
    #[test]
    fn the_pin_names_a_commit_and_the_four_files() {
        assert_eq!(PIN.lines().find_map(|l| l.strip_prefix("# commit ")).map(str::len), Some(40), "{PIN}");
        let lines: Vec<_> = PIN.lines().filter(|l| !l.starts_with('#')).map(|l| l.split_once("  ").unwrap()).collect();
        assert!(lines.iter().all(|(s, _)| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())), "{PIN}");
        let files: Vec<_> = lines.iter().map(|(_, n)| *n).collect();
        assert_eq!(files, ["rm-convert-aarch64", "rm-convert-armv7", "rm-convert.sh", "rm-convert-3.29.qmd"]);
    }

    /// The library this server compiles with is the same commit of rmConverter as the files it installs.
    #[test]
    fn the_library_is_the_pinned_commit() {
        let cargo = include_str!("../../Cargo.toml");
        let line = cargo.lines().find(|l| l.starts_with("rmconvert = ")).unwrap();
        let commit = PIN.lines().find_map(|l| l.strip_prefix("# commit ")).unwrap().trim();
        assert!(line.contains(&format!("rev = \"{commit}\"")), "{line}");
    }
}
