//! The server's locks: `std::sync`'s, except that a lock a panicking thread held is taken again as it is instead of
//! failing every later caller.
//!
//! A panic while a `std::sync` lock is held leaves it "poisoned", and `lock().unwrap()` then panics in every request
//! that needs the same lock until the server restarts: one bad request for one account would stop that account's
//! library for good. The data behind these locks is changed in steps that keep it whole (a map entry put or taken, a
//! value replaced), and what reaches the disk is written atomically, so going on with it is safer than refusing all
//! later work. The panic itself is logged where it happened ([`crate::supervise::log_panics`]).

use std::sync::PoisonError;

pub use std::sync::{MutexGuard, RwLockReadGuard, RwLockWriteGuard};

/// A `std::sync::Mutex` whose [`lock`](Mutex::lock) never fails.
#[derive(Default, Debug)]
pub struct Mutex<T: ?Sized>(std::sync::Mutex<T>);

impl<T> Mutex<T> {
    pub const fn new(value: T) -> Mutex<T> {
        Mutex(std::sync::Mutex::new(value))
    }

    #[allow(dead_code)]
    pub fn into_inner(self) -> T {
        self.0.into_inner().unwrap_or_else(PoisonError::into_inner)
    }
}

impl<T: ?Sized> Mutex<T> {
    pub fn lock(&self) -> MutexGuard<'_, T> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    #[allow(dead_code)]
    pub fn get_mut(&mut self) -> &mut T {
        self.0.get_mut().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A `std::sync::RwLock` whose [`read`](RwLock::read) and [`write`](RwLock::write) never fail.
#[derive(Default, Debug)]
pub struct RwLock<T: ?Sized>(std::sync::RwLock<T>);

impl<T> RwLock<T> {
    pub const fn new(value: T) -> RwLock<T> {
        RwLock(std::sync::RwLock::new(value))
    }
}

impl<T: ?Sized> RwLock<T> {
    pub fn read(&self) -> RwLockReadGuard<'_, T> {
        self.0.read().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn write(&self) -> RwLockWriteGuard<'_, T> {
        self.0.write().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    /// No code of the server takes `std::sync`'s locks, whose unwrap panics again after one panic.
    #[test]
    fn the_server_takes_these_locks_only() {
        fn walk(dir: &std::path::Path, out: &mut Vec<String>) {
            let std_lock = regex::Regex::new(r"std::sync::(Mutex|RwLock)\b|use std::sync::\{[^}]*\b(Mutex|RwLock)\b|PoisonError").unwrap();
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(&p, out);
                } else if p.extension().is_some_and(|x| x == "rs") && !p.ends_with("src/sync.rs") {
                    for (n, line) in std::fs::read_to_string(&p).unwrap().lines().enumerate() {
                        if std_lock.is_match(line) {
                            out.push(format!("{}:{}: {}", p.display(), n + 1, line.trim()));
                        }
                    }
                }
            }
        }
        let mut found = Vec::new();
        walk(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut found);
        assert!(found.is_empty(), "use crate::sync's Mutex and RwLock:\n{}", found.join("\n"));
    }

    #[test]
    fn a_lock_held_by_a_panicking_thread_is_taken_again_as_it_was() {
        let m = Arc::new(Mutex::new(vec![1]));
        let r = Arc::new(RwLock::new(1));
        let (m2, r2) = (m.clone(), r.clone());
        let _ = std::thread::spawn(move || {
            let mut g = m2.lock();
            g.push(2);
            let _w = r2.write();
            panic!("a request that panics while it holds both");
        })
        .join();
        assert_eq!(*m.lock(), vec![1, 2]);
        *r.write() += 1;
        assert_eq!(*r.read(), 2);
    }
}
