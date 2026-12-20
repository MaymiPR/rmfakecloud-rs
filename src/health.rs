//! The server's own health for an administrator, `GET /ui/api/admin/health`: each background loop's last pass and
//! panics ([`crate::supervise`]), the files of the server's state that could not be read ([`crate::kept`]), the free
//! space of the data folder, and each account's last good Obsidian pass. Built from what the server holds: nothing is
//! asked of a tablet, a vault or the network.

use axum::extract::State;
use axum::routing::get;
use axum::{Json, Router};
use serde_json::{json, Value};

use crate::api::{Admin, S};

pub fn routes() -> Router<S> {
    Router::new().route("/ui/api/admin/health", get(health))
}

async fn health(State(app): State<S>, _admin: Admin) -> Json<Value> {
    Json(report(&app))
}

/// What the page shows: see the module.
fn report(app: &S) -> Value {
    let loops: Vec<Value> = crate::supervise::loops()
        .into_iter()
        .map(|(name, l)| {
            json!({
                "name": name, "lastPass": l.last_pass, "panics": l.panics,
                "lastPanic": l.last_panic.map(|(words, at)| json!({"words": words, "at": at})),
            })
        })
        .collect();
    let data = &app.cfg.data_dir;
    let kept: Vec<Value> = crate::kept::problems()
        .into_iter()
        .filter(|p| std::path::Path::new(&p.file).starts_with(data))
        .map(|p| {
            let short = |f: &str| std::path::Path::new(f).strip_prefix(data).map(|r| r.display().to_string()).unwrap_or_else(|_| f.to_string());
            json!({"file": short(&p.file), "aside": p.aside.as_deref().map(short), "error": p.error, "at": p.at})
        })
        .collect();
    json!({
        "loops": loops,
        "kept": kept,
        "disk": {"free": app.st.free_space()},
        "obsidian": app.obsidian.last_passes(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_report_names_loops_kept_files_and_the_free_space() {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = crate::config::Config::for_tests();
        cfg.data_dir = dir.path().to_path_buf();
        let app = crate::api::App::new(std::sync::Arc::new(cfg)).unwrap();
        *app.st.fake_free.lock() = Some(12345);
        std::fs::write(dir.path().join("queue.json"), "[{").unwrap();
        // what the queue reads at start: kept aside, and named from the data folder
        assert!(crate::queue::Queue::kept_in(dir.path(), chrono::Utc::now()).is_ok());
        let rt = tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap();
        rt.block_on(crate::supervise::pass("health test loop", async {}));
        let r = report(&app);
        assert_eq!(r["disk"]["free"], 12345);
        assert!(r["kept"].as_array().unwrap().iter().any(|k| k["file"] == "queue.json" && k["aside"].as_str().is_some_and(|a| a.starts_with("queue.json.broken-"))), "{r}");
        assert!(r["loops"].as_array().unwrap().iter().any(|l| l["name"] == "health test loop" && l["panics"] == 0 && l["lastPass"].is_string()), "{r}");
        assert_eq!(r["obsidian"], json!([]));
    }
}
