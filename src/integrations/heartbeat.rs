//! The heartbeat of an integration's sync: an address the account set (an uptime monitor's push address) is called
//! once a minute for as long as the sync is healthy, whatever the pace of its reads, so the monitor sees it as up
//! between them. While the sync fails the calls stop, and the monitor sees it as down.
//!
//! The address is the account's to set: it is held to what the account may reach, and it is never logged, since it
//! can hold a key of the service it reports to.

use super::net::{self, Reach};
use crate::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// How often the address is called while the sync is healthy.
pub const EVERY: Duration = Duration::from_secs(60);

/// Calls the address once. An answer outside 2xx counts as no answer. The error never holds the address.
pub async fn call(url: &str, reach: Reach) -> Result<(), String> {
    net::check_url(url, reach).map_err(|_| "the address may not be reached".to_string())?;
    let http = net::client(false, reach, Duration::from_secs(10)).map_err(|e| e.to_string())?;
    let r = http.get(url).send().await.map_err(|e| e.without_url().to_string())?;
    if r.status().is_success() {
        Ok(())
    } else {
        Err(format!("it answered {}", r.status()))
    }
}

/// When the address was last called, for one integration of one account.
pub struct Beat {
    last: Mutex<Option<Instant>>,
    every_ms: AtomicU64,
}

impl Default for Beat {
    fn default() -> Beat {
        Beat { last: Mutex::new(None), every_ms: AtomicU64::new(EVERY.as_millis() as u64) }
    }
}

impl Beat {
    /// Another pace, for tests.
    #[cfg(test)]
    pub fn set_every(&self, every: Duration) {
        self.every_ms.store(every.as_millis() as u64, Ordering::SeqCst);
    }

    /// The pace.
    pub fn every(&self) -> Duration {
        Duration::from_millis(self.every_ms.load(Ordering::SeqCst))
    }

    /// Whether a call would be due for a healthy sync, before its address is looked up.
    pub fn ready(&self, healthy: bool) -> bool {
        healthy && !self.last.lock().is_some_and(|t| t.elapsed() < self.every())
    }

    /// Whether a call is due: the sync is healthy, an address is set, and the last call is a pace ago. A due call
    /// is counted as made.
    pub fn due(&self, healthy: bool, url: &str) -> bool {
        if !healthy || url.is_empty() {
            return false;
        }
        let every = self.every();
        let mut last = self.last.lock();
        if last.is_some_and(|t| t.elapsed() < every) {
            return false;
        }
        *last = Some(Instant::now());
        true
    }

    /// Calls the address in the background when a call is due. `name` is the integration's, for the log.
    pub fn tick(&self, name: &'static str, healthy: bool, url: String, reach: Reach) {
        if self.due(healthy, &url) {
            tokio::spawn(async move {
                if let Err(e) = call(&url, reach).await {
                    tracing::warn!("{name}: the heartbeat address did not answer: {e}");
                }
            });
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::Arc;

    /// A monitor that counts its calls and answers with `status`.
    pub(crate) async fn monitor(status: u16) -> (String, Arc<std::sync::atomic::AtomicUsize>) {
        let hits = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let h = hits.clone();
        let app = axum::Router::new().route(
            "/api/push/{key}",
            axum::routing::get(move || {
                let h = h.clone();
                async move {
                    h.fetch_add(1, Ordering::SeqCst);
                    axum::http::StatusCode::from_u16(status).unwrap()
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/api/push/CHANGE_ME", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await });
        (url, hits)
    }

    #[test]
    fn a_beat_is_due_once_a_pace_while_healthy() {
        let b = Beat::default();
        b.set_every(Duration::from_millis(100));
        assert!(!b.due(true, ""), "no address, no call");
        assert!(!b.due(false, "https://example.com/api/push/CHANGE_ME"), "an unhealthy sync is not reported up");
        assert!(b.due(true, "https://example.com/api/push/CHANGE_ME"));
        assert!(!b.due(true, "https://example.com/api/push/CHANGE_ME"), "once a pace");
        std::thread::sleep(Duration::from_millis(120));
        assert!(b.due(true, "https://example.com/api/push/CHANGE_ME"));
    }

    #[tokio::test]
    async fn an_answer_outside_2xx_is_no_answer_and_never_names_the_address() {
        let (ok, hits) = monitor(200).await;
        assert_eq!(call(&ok, Reach::ANY).await, Ok(()));
        let (down, _) = monitor(404).await;
        let e = call(&down, Reach::ANY).await.unwrap_err();
        assert!(e.contains("404") && !e.contains("CHANGE_ME") && !e.contains("127.0.0.1"), "{e}");
        let (broken, _) = monitor(503).await;
        let e = call(&broken, Reach::ANY).await.unwrap_err();
        assert!(e.contains("503") && !e.contains("CHANGE_ME"), "{e}");
        let e = call(&ok, Reach::PUBLIC).await.unwrap_err();
        assert!(!e.contains("CHANGE_ME") && !e.contains("127.0.0.1"), "a refused address is not named: {e}");
        assert_eq!(hits.load(Ordering::SeqCst), 1);
    }
}
