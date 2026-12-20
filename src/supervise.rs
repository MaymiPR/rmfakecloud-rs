//! The server's background loops (the queue tick, the search indexer, the Obsidian and Paprika runners, the Mods and
//! update checks, the S3 mirror), watched: each pass runs through [`pass`], so a panic in one pass is logged, counted
//! and followed by a pause that grows with each panic in a row, and the loop goes on instead of ending silently.
//! [`loops`] says when each loop last finished a pass and how it ended, for the server's health.

use crate::sync::Mutex;
use futures::FutureExt;
use serde::Serialize;
use std::collections::BTreeMap;
use std::future::Future;
use std::panic::AssertUnwindSafe;
use std::time::Duration;

/// What is known of one loop.
#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct Loop {
    /// When its last pass ended, RFC 3339.
    pub last_pass: Option<String>,
    /// The panics since the server started.
    pub panics: u64,
    /// The panics in a row, up to the last pass that ended well.
    #[serde(skip)]
    pub in_a_row: u32,
    /// Where the last panic happened (file and line of the server's code) and when, RFC 3339. Its words are not kept:
    /// a panic on an error can quote the value it met.
    pub last_panic: Option<(String, String)>,
}

#[cfg(not(test))]
static LOOPS: Mutex<BTreeMap<String, Loop>> = Mutex::new(BTreeMap::new());

/// What is known of each loop, changed by `f`. The tests keep one record per thread, so that a test's panics are not
/// seen by another test running beside it.
fn with_loops<T>(f: impl FnOnce(&mut BTreeMap<String, Loop>) -> T) -> T {
    #[cfg(not(test))]
    return f(&mut LOOPS.lock());
    #[cfg(test)]
    {
        thread_local!(static LOOPS: Mutex<BTreeMap<String, Loop>> = const { Mutex::new(BTreeMap::new()) });
        LOOPS.with(|l| f(&mut l.lock()))
    }
}

/// Every loop that ran a pass, by name.
pub fn loops() -> BTreeMap<String, Loop> {
    with_loops(|l| l.clone())
}

fn stamp() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

/// The longest pause after panics in a row.
pub const MOST_PAUSE: Duration = Duration::from_secs(300);

/// The pause after `n` panics in a row: 1 s, 2 s, 4 s, ... up to [`MOST_PAUSE`].
pub fn pause(n: u32) -> Duration {
    Duration::from_secs(1u64 << n.saturating_sub(1).min(16)).min(MOST_PAUSE)
}

/// The most of a panic's words that reach the log.
pub const MOST_WORDS: usize = 160;

/// The words a panic carried, cut to [`MOST_WORDS`] characters: an `unwrap` on an error quotes the value it met.
pub fn panic_words(p: &(dyn std::any::Any + Send)) -> String {
    let words = p.downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| p.downcast_ref::<String>().cloned()).unwrap_or_else(|| "a panic with no words".into());
    match words.char_indices().nth(MOST_WORDS) {
        Some((cut, _)) => format!("{}...", &words[..cut]),
        None => words,
    }
}

std::thread_local! {
    /// Where the last panic on this thread happened, set by the hook of [`log_panics`] before the unwinding starts.
    static PLACE: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// Where the panic just caught on this thread happened; "an unknown place" when the hook is not set.
fn place() -> String {
    PLACE.with(|p| p.borrow_mut().take()).unwrap_or_else(|| "an unknown place".into())
}

/// Runs one pass of the loop `name`. A panic is logged and counted, and the loop is paused ([`pause`]) before `None`
/// is answered, so that a loop that panics on every pass does not spin.
pub async fn pass<T>(name: &str, work: impl Future<Output = T>) -> Option<T> {
    match AssertUnwindSafe(work).catch_unwind().await {
        Ok(t) => {
            with_loops(|all| {
                let l = all.entry(name.to_string()).or_default();
                l.last_pass = Some(stamp());
                l.in_a_row = 0;
            });
            Some(t)
        }
        Err(p) => {
            drop(p);
            let at = place();
            let n = with_loops(|all| {
                let l = all.entry(name.to_string()).or_default();
                l.panics += 1;
                l.in_a_row += 1;
                l.last_panic = Some((at.clone(), stamp()));
                l.in_a_row
            });
            let wait = pause(n);
            tracing::error!("{name}: a pass panicked at {at}; the loop goes on in {}s", wait.as_secs());
            tokio::time::sleep(wait).await;
            None
        }
    }
}

/// Logs every panic with where it happened, once, in the server's own log (the default hook writes to stderr only),
/// and keeps the place for [`pass`]. Setting it again does nothing.
pub fn log_panics() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(set_hook);
}

fn set_hook() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let at = info.location().map(|l| format!("{}:{}", l.file(), l.line())).unwrap_or_else(|| "an unknown place".into());
        PLACE.with(|p| *p.borrow_mut() = Some(at.clone()));
        tracing::error!("panic at {at}: {}", panic_words(info.payload()));
        if std::env::var_os("RUST_BACKTRACE").is_some() {
            default(info);
        }
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_panic_words_are_cut() {
        let long: Box<dyn std::any::Any + Send> = Box::new("é".repeat(500));
        assert_eq!(panic_words(&*long).chars().count(), MOST_WORDS + 3);
        let short: Box<dyn std::any::Any + Send> = Box::new("short");
        assert_eq!(panic_words(&*short), "short");
    }

    #[test]
    fn the_pause_grows_and_stops_at_five_minutes() {
        assert_eq!([1, 2, 3, 4].map(pause), [1, 2, 4, 8].map(Duration::from_secs));
        assert_eq!(pause(40), MOST_PAUSE);
    }

    #[tokio::test]
    async fn a_panicking_pass_is_counted_and_the_next_pass_runs() {
        log_panics();
        assert_eq!(pass("test loop a", async { 7 }).await, Some(7));
        let line = line!() + 1;
        let none: Option<()> = pass("test loop a", async { panic!("bad input token-CHANGE_ME") }).await;
        assert_eq!(none, None);
        let l = loops()["test loop a"].clone();
        let place = format!("{}:{line}", file!());
        assert_eq!((l.panics, l.in_a_row, l.last_panic.as_ref().map(|p| p.0.as_str())), (1, 1, Some(place.as_str())));
        assert!(!format!("{l:?}").contains("CHANGE_ME"));
        assert_eq!(pass("test loop a", async { 8 }).await, Some(8));
        assert_eq!(loops()["test loop a"].in_a_row, 0);
    }
}
