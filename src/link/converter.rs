//! rm-convert, the converter that runs on the tablet itself (docs/usage/convert.md): its program, which the image
//! holds at `/tablet/rm-convert`, xovi's start hook that runs it as a transient unit, and the Convert entry's patch.
//! Everything it writes on the tablet is under /home/root.

use std::path::PathBuf;
use crate::sync::Mutex;

/// Where the image holds the program, built for the tablet's processor.
pub const PROGRAM: &str = "/tablet/rm-convert";
/// The start hook and the patch, as the server was built with them.
pub const HOOK: &str = include_str!("../../tablet/convert/rm-convert.sh");
pub const PATCH: &str = include_str!("../../tablet/convert/rm-convert-3.29.qmd");
/// Where they go on the tablet.
pub const TABLET_PROGRAM: &str = "/home/root/rm-convert/rm-convert";
pub const TABLET_HOOK: &str = "/home/root/xovi/scripts/post-start/rm-convert.sh";
pub const TABLET_PATCH: &str = "/home/root/xovi/exthome/qt-resource-rebuilder/rm-convert-3.29.qmd";

/// Another place for the program, for the tests.
static AT: Mutex<Option<PathBuf>> = Mutex::new(None);
/// The program's sha256, read once per file: (path, sum).
static SUM: Mutex<Option<(PathBuf, String)>> = Mutex::new(None);

fn path() -> PathBuf {
    AT.lock().clone().unwrap_or_else(|| PROGRAM.into())
}

#[cfg(test)]
pub fn set_program(at: Option<PathBuf>) {
    *AT.lock() = at;
    *SUM.lock() = None;
}

/// The program, when this server's image has it.
pub fn program() -> Option<Vec<u8>> {
    std::fs::read(path()).ok().filter(|b| !b.is_empty())
}

/// The program's sha256, when this server has it.
pub fn sum() -> Option<String> {
    let at = path();
    let mut kept = SUM.lock();
    if let Some((p, s)) = kept.as_ref() {
        if *p == at {
            return Some(s.clone());
        }
    }
    let s = super::proxy::sha256(&program()?);
    *kept = Some((at, s.clone()));
    Some(s)
}
