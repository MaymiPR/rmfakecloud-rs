//! The server's own health for an administrator, `GET /ui/api/admin/health`: each background loop's last pass and
//! panics ([`crate::supervise`]), the files of the server's state that could not be read ([`crate::kept`]), the free
//! space of the data folder, and each account's last good Obsidian pass. Built from what the server holds: nothing is
//! asked of a tablet, a vault or the network.
//!
//! Errors come as they are recorded: a file that does not parse by its kind and place, a panic by where it happened,
//! never the value met (see [`crate::kept::error_words`]). A tablet's id in a file's path is cut to its first 8
//! characters, so that a screenshot of the page does not carry it.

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
                "lastPanic": l.last_panic.map(|(place, at)| json!({"place": place, "at": at})),
            })
        })
        .collect();
    let data = &app.cfg.data_dir;
    let kept: Vec<Value> = crate::kept::problems()
        .into_iter()
        .filter(|p| std::path::Path::new(&p.file).starts_with(data))
        .map(|p| {
            let short = |f: &str| hide_tablets(&std::path::Path::new(f).strip_prefix(data).map(|r| r.to_string_lossy().replace('\\', "/")).unwrap_or_else(|_| f.to_string()));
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

/// `path` (from the data folder, with `/`) with the name after each `tablets` folder cut to its first 8 characters:
/// `tablets/<id>/link.json` and `mods/tablets/<id>.json` name a tablet by its id.
fn hide_tablets(path: &str) -> String {
    let parts: Vec<&str> = path.split('/').collect();
    let mut out = Vec::with_capacity(parts.len());
    for (i, part) in parts.iter().enumerate() {
        if i > 0 && parts[i - 1] == "tablets" {
            let (id, rest) = part.split_once('.').map(|(a, b)| (a, format!(".{b}"))).unwrap_or((part, String::new()));
            if id.chars().count() > 8 {
                out.push(format!("{}...{rest}", id.chars().take(8).collect::<String>()));
                continue;
            }
        }
        out.push(part.to_string());
    }
    out.join("/")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn a_tablet_id_in_a_path_is_cut() {
        assert_eq!(hide_tablets("tablets/0123456789abcdef/link.json"), "tablets/01234567.../link.json");
        assert_eq!(hide_tablets("mods/tablets/0123456789abcdef.json.broken-20261220T100000Z"), "mods/tablets/01234567....json.broken-20261220T100000Z");
        assert_eq!(hide_tablets("tablets/short/link.json"), "tablets/short/link.json");
        assert_eq!(hide_tablets("queue.json"), "queue.json");
    }

    #[derive(Clone, Default)]
    struct Buf(std::sync::Arc<crate::sync::Mutex<Vec<u8>>>);
    impl Write for Buf {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0.lock().extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    /// A link file whose field holds a secret-looking value of the wrong type, and a loop that panics on one: the
    /// value is in neither the log, Needs you nor the health answer, and the tablet's id is cut.
    #[test]
    fn a_found_value_reaches_no_surface() {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = crate::config::Config::for_tests();
        cfg.data_dir = dir.path().to_path_buf();
        let app = crate::api::App::new(std::sync::Arc::new(cfg)).unwrap();
        let secret = "proof-CHANGE_ME-1f2e3d";
        let tablet = "0123456789abcdef0123";
        let link = dir.path().join("tablets").join(tablet).join("link.json");
        std::fs::create_dir_all(link.parent().unwrap()).unwrap();
        std::fs::write(&link, format!(r#"{{"proof": ["{secret}"]}}"#)).unwrap();
        #[derive(serde::Deserialize)]
        #[allow(dead_code)]
        struct Link {
            proof: String,
        }
        let buf = Buf::default();
        let out = buf.clone();
        let sub = tracing_subscriber::fmt().with_writer(move || out.clone()).with_ansi(false).finish();
        tracing::subscriber::with_default(sub, || {
            assert!(crate::kept::load::<Link>(&link).unwrap().is_none());
            let rt = tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap();
            crate::supervise::log_panics();
            rt.block_on(crate::supervise::pass("health secret loop", async { std::hint::black_box(Err::<(), _>(secret)).unwrap() }));
        });
        let log = String::from_utf8(buf.0.lock().clone()).unwrap();
        // the log line is built from the same kind-and-place words as the list (kept::tests); a log captured beside
        // other tests running in parallel may miss lines, so only what it must not hold is checked here
        let r = report(&app).to_string();
        let needs = serde_json::to_string(&crate::needs::kept_problems(dir.path(), crate::kept::problems())).unwrap()
            + &serde_json::to_string(&crate::needs::loop_panics(crate::supervise::loops())).unwrap();
        assert!(r.contains("tablets/01234567.../link.json"), "{r}");
        assert!(r.contains("health.rs:"), "{r}");
        for (surface, text) in [("log", &log), ("health", &r), ("needs", &needs)] {
            assert!(!text.contains(secret), "{surface}: {text}");
        }
        assert!(!r.contains(tablet), "{r}");
    }

    /// The route answers an administrator only: a signed-in account that is not one gets 403, none at all 401.
    #[tokio::test]
    async fn only_an_administrator_reads_the_health() {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = crate::config::Config::for_tests();
        cfg.data_dir = dir.path().to_path_buf();
        let app = crate::api::App::new(std::sync::Arc::new(cfg)).unwrap();
        let mut admin = crate::user::User::new("root", "CHANGE_ME").unwrap();
        admin.is_admin = true;
        app.st.update_user(&admin).unwrap();
        app.st.update_user(&crate::user::User::new("alice", "CHANGE_ME").unwrap()).unwrap();
        let token = |uid: &str| {
            let iat = app.st.get_user(uid).unwrap().session_iat();
            let c = crate::auth::WebUserClaims { user_id: uid.into(), aud: crate::auth::Audience::Many(vec![crate::auth::WEB_USAGE.into()]), exp: chrono::Utc::now().timestamp() + 3600, iat, ..Default::default() };
            crate::auth::sign(&c, &app.cfg.jwt_secret_key).unwrap()
        };
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/ui/api/admin/health", listener.local_addr().unwrap());
        let router = crate::api::router(app.clone()).into_make_service_with_connect_info::<std::net::SocketAddr>();
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        let http = reqwest::Client::new();
        assert_eq!(http.get(&url).send().await.unwrap().status(), 401);
        assert_eq!(http.get(&url).bearer_auth(token("alice")).send().await.unwrap().status(), 403);
        assert_eq!(http.get(&url).bearer_auth(token("root")).send().await.unwrap().status(), 200);
    }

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
