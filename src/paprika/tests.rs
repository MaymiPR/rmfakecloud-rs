//! The integration against a Paprika that runs in the test: every address the app on the reMarkable calls, what
//! reaches Paprika, and how the server behaves when Paprika refuses.

use super::client::{Client, Error};
use super::model::Core;
use axum::extract::{Multipart, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::Json;
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::io::{Read, Write};
use std::net::SocketAddr;
use std::sync::Arc;
use crate::sync::Mutex;
use std::time::Duration;

const PASSWORD: &str = "the-right-one";

/// A stand-in for Paprika's cloud: it signs in, counts changes, serves the lists and takes uploads.
#[derive(Default)]
struct Fake {
    lists: std::collections::HashMap<&'static str, Vec<Value>>,
    counters: std::collections::HashMap<&'static str, u64>,
    uploads: Vec<(&'static str, Vec<Value>)>,
    calls: Vec<String>,
    logins: usize,
    notified: usize,
    /// answer everything but the sign-in with HTTP 429
    too_many: bool,
    /// answer the next requests with HTTP 500
    failing: usize,
    /// answer this list with HTTP 200 and this body
    odd: Option<(&'static str, Vec<u8>)>,
    /// whole recipes, by uid; categories and cookbooks are in `lists`
    recipes: std::collections::BTreeMap<String, Value>,
    /// the recipe addresses asked for, apart from `calls`, so the tests of the lists keep counting only theirs
    recipe_calls: Vec<String>,
    /// what the photo address serves
    photo: Vec<u8>,
    /// where the fake is, for the photo address
    host: String,
}

type Shared = Arc<Mutex<Fake>>;

fn fake() -> Shared {
    let mut f = Fake::default();
    f.lists.insert("groceryaisles", vec![json!({"uid": "A2", "name": "Dairy", "order_flag": 2}), json!({"uid": "A1", "name": "Produce", "order_flag": 1})]);
    f.lists.insert("grocerylists", vec![json!({"uid": "L2", "name": "Costco", "is_default": false, "order_flag": 1}), json!({"uid": "L1", "name": "Groceries", "is_default": true, "order_flag": 5})]);
    f.lists.insert(
        "groceries",
        vec![
            json!({"uid": "G1", "name": "2 apples", "ingredient": "apples", "list_uid": "L1", "aisle": "Produce", "aisle_uid": "A1", "purchased": false, "recipe": "Pie", "quantity": "2", "kept": "as it came"}),
            json!({"uid": "G2", "name": "Milk", "ingredient": "milk", "list_uid": "L1", "aisle": "Dairy", "aisle_uid": "A2", "purchased": true, "recipe": null, "quantity": "1 l"}),
            json!({"uid": "G3", "name": "paper towels", "ingredient": "paper towels", "list_uid": "L2", "aisle": "", "aisle_uid": null, "purchased": false, "recipe": null}),
        ],
    );
    f.lists.insert("pantry", vec![json!({"uid": "P1", "ingredient": "Butter", "quantity": "2 sticks", "aisle": "Dairy", "aisle_uid": "A2", "in_stock": true}), json!({"uid": "P2", "ingredient": "Rice", "quantity": "1 kg", "aisle": "", "aisle_uid": null, "in_stock": false})]);
    f.lists.insert("groceryingredients", vec![json!({"uid": "I1", "name": "banana", "aisle_uid": "A1"})]);
    Arc::new(Mutex::new(f))
}

fn gzip(v: &Value) -> Vec<u8> {
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    gz.write_all(v.to_string().as_bytes()).unwrap();
    gz.finish().unwrap()
}

/// What every address but the sign-in does first: count the call, fail when told to, check the session.
fn gate(f: &mut Fake, headers: &HeaderMap, what: &str) -> Option<Response> {
    f.calls.push(what.to_string());
    if f.failing > 0 {
        f.failing -= 1;
        return Some(StatusCode::INTERNAL_SERVER_ERROR.into_response());
    }
    if f.too_many {
        return Some(StatusCode::TOO_MANY_REQUESTS.into_response());
    }
    (headers.get("authorization").and_then(|h| h.to_str().ok()) != Some("Bearer session-1")).then(|| StatusCode::UNAUTHORIZED.into_response())
}

async fn fake_login(State(f): State<Shared>, headers: HeaderMap, body: String) -> Response {
    let mut f = f.lock();
    f.logins += 1;
    let basic = headers.get("authorization").and_then(|h| h.to_str().ok()).unwrap_or("").to_string();
    if body.contains(&format!("password={PASSWORD}")) && body.contains("email=cook%40example.com") && basic.starts_with("Basic ") {
        Json(json!({"result": {"token": "session-1"}})).into_response()
    } else {
        (StatusCode::FORBIDDEN, Json(json!({"error": {"code": 0, "message": "Invalid or missing credentials"}}))).into_response()
    }
}

async fn fake_list(f: Shared, headers: HeaderMap, name: &'static str) -> Response {
    let mut f = f.lock();
    if let Some(r) = gate(&mut f, &headers, name) {
        return r;
    }
    if let Some((_, body)) = f.odd.as_ref().filter(|(n, _)| *n == name) {
        return body.clone().into_response();
    }
    // Paprika compresses its answers
    gzip(&json!({"result": f.lists.get(name).cloned().unwrap_or_default()})).into_response()
}

async fn fake_status(State(f): State<Shared>, headers: HeaderMap) -> Response {
    let mut f = f.lock();
    if let Some(r) = gate(&mut f, &headers, "status") {
        return r;
    }
    Json(json!({"result": f.counters})).into_response()
}

async fn fake_upload(f: Shared, headers: HeaderMap, mut form: Multipart, name: &'static str) -> Response {
    let field = form.next_field().await.unwrap().unwrap();
    assert_eq!(field.name(), Some("data"));
    let mut plain = String::new();
    flate2::read::GzDecoder::new(&field.bytes().await.unwrap()[..]).read_to_string(&mut plain).unwrap();
    let records: Vec<Value> = serde_json::from_str(&plain).unwrap();
    let mut f = f.lock();
    if let Some(r) = gate(&mut f, &headers, name) {
        return r;
    }
    let list = f.lists.entry(name).or_default();
    for r in &records {
        list.retain(|x| x["uid"] != r["uid"]);
        if r["deleted"] != true {
            list.push(r.clone());
        }
    }
    *f.counters.entry(name).or_default() += 1;
    f.uploads.push((name, records));
    Json(json!({"result": true})).into_response()
}

async fn fake_notify(State(f): State<Shared>, headers: HeaderMap) -> Response {
    let mut f = f.lock();
    if let Some(r) = gate(&mut f, &headers, "notify") {
        return r;
    }
    f.notified += 1;
    Json(json!({"result": true})).into_response()
}

fn signed_in(headers: &HeaderMap) -> bool {
    headers.get("authorization").and_then(|h| h.to_str().ok()) == Some("Bearer session-1")
}

async fn fake_recipe_index(State(f): State<Shared>, headers: HeaderMap) -> Response {
    let mut f = f.lock();
    f.recipe_calls.push("index".into());
    if !signed_in(&headers) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let index: Vec<Value> = f.recipes.values().map(|r| json!({"uid": r["uid"], "hash": r["hash"]})).collect();
    gzip(&json!({"result": index})).into_response()
}

async fn fake_recipe(State(f): State<Shared>, headers: HeaderMap, axum::extract::Path(uid): axum::extract::Path<String>) -> Response {
    let mut f = f.lock();
    f.recipe_calls.push(uid.clone());
    if !signed_in(&headers) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let Some(mut r) = f.recipes.get(&uid).cloned() else { return StatusCode::NOT_FOUND.into_response() };
    if r["photo_hash"].is_string() {
        r["photo_url"] = json!(format!("{}/photos/{uid}.jpg?signature=x", f.host));
    }
    gzip(&json!({"result": r})).into_response()
}

/// A whole recipe saved, as Paprika's apps send it after an edit.
async fn fake_recipe_save(State(f): State<Shared>, headers: HeaderMap, axum::extract::Path(uid): axum::extract::Path<String>, mut form: Multipart) -> Response {
    let field = form.next_field().await.unwrap().unwrap();
    assert_eq!(field.name(), Some("data"));
    let mut plain = String::new();
    flate2::read::GzDecoder::new(&field.bytes().await.unwrap()[..]).read_to_string(&mut plain).unwrap();
    let recipe: Value = serde_json::from_str(&plain).unwrap();
    let mut f = f.lock();
    if !signed_in(&headers) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    assert_eq!(recipe["uid"], json!(uid));
    f.recipes.insert(uid, recipe.clone());
    *f.counters.entry("recipes").or_default() += 1;
    f.uploads.push(("recipe", vec![recipe]));
    Json(json!({"result": true})).into_response()
}

/// The signed photo address: no session needed.
async fn fake_photo(State(f): State<Shared>, headers: HeaderMap) -> Response {
    let mut f = f.lock();
    f.recipe_calls.push("photo".into());
    assert!(headers.get("authorization").is_none(), "a photo is fetched without Paprika's session");
    f.photo.clone().into_response()
}

fn jpeg() -> Vec<u8> {
    let img = image::RgbImage::from_fn(900, 600, |x, y| image::Rgb([(x % 256) as u8, (y % 256) as u8, 90]));
    let mut out = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgb8(img).write_to(&mut out, image::ImageFormat::Jpeg).unwrap();
    out.into_inner()
}

/// Paprika on a port of this machine. Returns the address.
async fn serve_fake(f: Shared) -> String {
    macro_rules! list {
        ($name:literal) => {{
            let (a, b) = (f.clone(), f.clone());
            get(move |h: HeaderMap| fake_list(a, h, $name)).post(move |h: HeaderMap, m: Multipart| fake_upload(b, h, m, $name))
        }};
    }
    let app = axum::Router::new()
        .route("/api/v1/account/login/", post(fake_login))
        .route("/api/v2/sync/status/", get(fake_status))
        .route("/api/v2/sync/notify/", post(fake_notify))
        .route("/api/v2/sync/grocerylists/", list!("grocerylists"))
        .route("/api/v2/sync/groceries/", list!("groceries"))
        .route("/api/v2/sync/groceryaisles/", list!("groceryaisles"))
        .route("/api/v2/sync/groceryingredients/", list!("groceryingredients"))
        .route("/api/v3/sync/pantry/", list!("pantry"))
        .route("/api/v2/sync/categories/", list!("categories"))
        .route("/api/v3/sync/cookbooks/", list!("cookbooks"))
        .route("/api/v2/sync/recipes/", get(fake_recipe_index))
        .route("/api/v2/sync/recipe/{uid}/", get(fake_recipe).post(fake_recipe_save))
        .route("/photos/{name}", get(fake_photo))
        .with_state(f.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let host = format!("http://{}", listener.local_addr().unwrap());
    f.lock().host = host.clone();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    host
}

/// A server with one account whose Paprika is the fake, and the app's side of it.
struct Bench {
    _dir: tempfile::TempDir,
    app: crate::api::S,
    fake: Shared,
    url: String,
    web: String,
    token: String,
    http: reqwest::Client,
}

impl Bench {
    async fn start() -> Bench {
        Bench::start_with(fake()).await
    }

    async fn start_with(fake: Shared) -> Bench {
        let host = serve_fake(fake.clone()).await;
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = crate::config::Config::for_tests();
        cfg.data_dir = dir.path().to_path_buf();
        cfg.storage_url = "https://cloud.example.com".into();
        let app = crate::api::App::new(Arc::new(cfg)).unwrap();
        app.paprika.set_api(&format!("{host}/api"));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let router = crate::api::router(app.clone()).into_make_service_with_connect_info::<SocketAddr>();
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        let http = reqwest::Client::new();
        let web = http.post(format!("{url}/ui/api/login")).json(&json!({"email": "cook", "password": "kitchen-pass"})).send().await.unwrap().text().await.unwrap();
        let mut b = Bench { _dir: dir, app, fake, url, web, token: String::new(), http };
        let (code, v) = b.ui("POST", "connect", json!({"email": " cook@example.com ", "password": PASSWORD})).await;
        assert_eq!((code, &v["ok"]), (200, &json!(true)), "{v}");
        let (_, v) = b.ui("POST", "token", json!({})).await;
        b.token = v["token"].as_str().unwrap().to_string();
        assert_eq!(v["url"], "https://cloud.example.com/paprika");
        assert!(v["configQml"].as_str().unwrap().contains(&format!("property string token: \"{}\"", b.token)));
        b.loaded().await;
        b
    }

    /// A call of the web ui.
    async fn ui(&self, method: &str, path: &str, body: Value) -> (u16, Value) {
        let path = if path.is_empty() { String::new() } else { format!("/{path}") };
        let r = self.http.request(method.parse().unwrap(), format!("{}/ui/api/paprika{path}", self.url)).bearer_auth(&self.web).json(&body).send().await.unwrap();
        (r.status().as_u16(), r.json().await.unwrap_or(Value::Null))
    }

    /// A call of the app on the reMarkable.
    async fn get(&self, path: &str) -> (u16, Value) {
        let r = self.http.get(format!("{}/paprika/api/{path}", self.url)).bearer_auth(&self.token).send().await.unwrap();
        assert_eq!(r.headers()["cache-control"], "no-store");
        (r.status().as_u16(), r.json().await.unwrap())
    }

    async fn post(&self, path: &str, body: Value) -> (u16, Value) {
        let r = self.http.post(format!("{}/paprika/api/{path}", self.url)).bearer_auth(&self.token).json(&body).send().await.unwrap();
        (r.status().as_u16(), r.json().await.unwrap())
    }

    /// A change that must be taken: its new state.
    async fn ok(&self, path: &str, body: Value) -> Value {
        let (code, v) = self.post(path, body).await;
        assert_eq!((code, &v["ok"]), (200, &json!(true)), "{path}: {v}");
        v
    }

    async fn loaded(&self) {
        for _ in 0..100 {
            if self.get("state").await.1["sections"].as_array().is_some_and(|s| !s.is_empty()) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("Paprika was never read");
    }

    /// The records Paprika got in its next upload of one kind.
    async fn uploaded(&self, kind: &str) -> Vec<Value> {
        for _ in 0..120 {
            let found = {
                let mut f = self.fake.lock();
                f.uploads.iter().position(|(k, _)| *k == kind).map(|at| f.uploads.remove(at).1)
            };
            if let Some(records) = found {
                return records;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("nothing was sent to Paprika's {kind}");
    }
}

/// The items of one tab as "group: text [detail] flags".
fn rows(state: &Value, key: &str) -> Vec<String> {
    let section = state["sections"].as_array().unwrap().iter().find(|s| s["key"] == key).unwrap_or_else(|| panic!("no section {key} in {state}"));
    let mut out = Vec::new();
    for g in section["groups"].as_array().unwrap() {
        for i in g["items"].as_array().unwrap() {
            let flag = if i["checked"] == true { " checked" } else if i["dim"] == true { " dim" } else { "" };
            out.push(format!("{}: {} [{}]{flag}", g["name"].as_str().unwrap(), i["text"].as_str().unwrap(), i["detail"].as_str().unwrap()));
        }
    }
    out
}

fn section<'a>(state: &'a Value, key: &str) -> &'a Value {
    state["sections"].as_array().unwrap().iter().find(|s| s["key"] == key).unwrap()
}

#[tokio::test]
async fn the_state_is_drawn_as_the_app_expects() {
    let b = Bench::start().await;
    let (code, state) = b.get("state").await;
    assert_eq!(code, 200);
    assert!(state["version"].as_str().is_some_and(|v| v.len() == 40));
    assert_eq!(state["sending"], false);
    assert_eq!(state["paprika_paused_until"], 0.0);
    let keys: Vec<&str> = state["sections"].as_array().unwrap().iter().map(|s| s["key"].as_str().unwrap()).collect();
    assert_eq!(keys, ["pantry", "L1", "L2"], "the pantry, then the default list, then the others");
    let pantry = section(&state, "pantry");
    assert_eq!((pantry["kind"].as_str(), pantry["title"].as_str(), pantry["write_in"].as_bool()), (Some("pantry"), Some("Pantry"), Some(true)));
    assert_eq!(pantry["actions"], json!([{"uid": "action:to-groceries", "text": "Move 1 out-of-stock item to Groceries"}]));
    assert_eq!(rows(&state, "pantry"), ["Dairy: Butter [2 sticks]", "Other: Rice [1 kg] dim"]);
    let list = section(&state, "L1");
    assert_eq!((list["kind"].as_str(), list["title"].as_str(), list["write_in"].as_bool()), (Some("list"), Some("Groceries"), Some(true)));
    assert_eq!(list["subtitle"], "1 item to buy. Tick when it's in the cart; tick again to undo.");
    assert_eq!(list["actions"], json!([{"uid": "action:to-pantry", "text": "Move 1 purchased item to the pantry"}]));
    assert_eq!(rows(&state, "L1"), ["Produce: 2 apples [Pie]", "Dairy: Milk [] checked"], "aisles in Paprika's order");
    assert_eq!(rows(&state, "L2"), ["Other: paper towels []"]);
    assert_eq!(section(&state, "L2")["actions"], json!([]));
    // every item has exactly the fields the app reads
    let item = &list["groups"][0]["items"][0];
    assert_eq!(item, &json!({"uid": "G1", "text": "2 apples", "detail": "Pie", "dim": false, "checked": false}));
}

#[tokio::test]
async fn health_needs_no_token_and_everything_else_does() {
    let b = Bench::start().await;
    let r = b.http.get(format!("{}/paprika/api/health", b.url)).send().await.unwrap();
    assert_eq!((r.status().as_u16(), r.json::<Value>().await.unwrap()), (200, json!({"ok": true})));
    for token in ["", "short", "0123456789012345678901234567890123456789"] {
        for (method, path) in [("GET", "state"), ("POST", "toggle"), ("POST", "refresh")] {
            let r = b.http.request(method.parse().unwrap(), format!("{}/paprika/api/{path}", b.url)).bearer_auth(token).send().await.unwrap();
            assert_eq!((r.status().as_u16(), r.json::<Value>().await.unwrap()), (401, json!({"ok": false, "error": "missing or wrong token"})));
        }
    }
    assert_eq!(b.get("nothing").await, (404, json!({"ok": false, "error": "no such address"})));
    assert_eq!(b.post("nothing", json!({})).await, (404, json!({"ok": false, "error": "no such address"})));
    // a new token ends the old one
    let (_, v) = b.ui("POST", "token", json!({})).await;
    assert_eq!(b.get("state").await.0, 401);
    assert_ne!(v["token"].as_str().unwrap(), b.token);
}

#[tokio::test]
async fn a_tick_shows_at_once_and_reaches_paprika() {
    let b = Bench::start().await;
    let v = b.ok("toggle", json!({"section": "L1", "uid": "G1", "value": true})).await;
    assert_eq!(v["summary"], "1 bought");
    assert_eq!(v["state"]["sending"], true);
    assert_eq!(rows(&v["state"], "L1"), ["Produce: 2 apples [Pie] checked", "Dairy: Milk [] checked"]);
    // the same request again (the app sends it twice after a lost answer) changes nothing
    let again = b.ok("toggle", json!({"section": "L1", "uid": "G1", "value": true})).await;
    assert_eq!(again["summary"], "");
    // an item that is gone is not an error either
    assert_eq!(b.ok("toggle", json!({"section": "L1", "uid": "gone", "value": true})).await["summary"], "");
    // the pantry in the same couple of seconds: one upload per kind
    let v = b.ok("toggle", json!({"section": "pantry", "uid": "P1", "value": true})).await;
    assert_eq!(v["summary"], "1 out of stock");
    assert_eq!(rows(&v["state"], "pantry"), ["Dairy: Butter [2 sticks] dim", "Other: Rice [1 kg] dim"]);
    let sent = b.uploaded("groceries").await;
    assert_eq!(sent.len(), 1);
    assert_eq!((&sent[0]["uid"], &sent[0]["purchased"], &sent[0]["kept"]), (&json!("G1"), &json!(true), &json!("as it came")), "the whole record goes back, with fields the server does not know");
    let sent = b.uploaded("pantry").await;
    assert_eq!((&sent[0]["uid"], &sent[0]["in_stock"]), (&json!("P1"), &json!(false)));
    for _ in 0..60 {
        if b.fake.lock().notified > 0 && b.get("state").await.1["sending"] == false {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(b.fake.lock().notified, 1, "Paprika's apps are told to sync once");
    assert_eq!(b.get("state").await.1["sending"], false);
    // without "value" a toggle flips
    assert_eq!(b.ok("toggle", json!({"section": "L1", "uid": "G1"})).await["summary"], "1 unbought");
    // what is wrong with a request is said
    assert_eq!(b.post("toggle", json!({"section": "L1"})).await, (400, json!({"ok": false, "error": "\"uid\" is missing or has the wrong type"})));
    assert_eq!(b.post("toggle", json!({"section": "L9", "uid": "G1"})).await, (404, json!({"ok": false, "error": "no such list"})));
    assert_eq!(b.post("toggle", json!({"section": "L1", "uid": "G1", "value": "yes"})).await.0, 400);
    let r = b.http.post(format!("{}/paprika/api/toggle", b.url)).bearer_auth(&b.token).body("[1]").send().await.unwrap();
    assert_eq!((r.status().as_u16(), r.json::<Value>().await.unwrap()["error"].clone()), (400, json!("the body must be a JSON object")));
    let r = b.http.post(format!("{}/paprika/api/toggle", b.url)).bearer_auth(&b.token).body("{").send().await.unwrap();
    assert_eq!(r.status().as_u16(), 400);
}

#[tokio::test]
async fn an_item_is_renamed_given_a_quantity_and_deleted() {
    let b = Bench::start().await;
    let v = b.ok("edit", json!({"section": "L2", "uid": "G3", "name": "  Paper napkins "})).await;
    assert_eq!(v["summary"], "1 changed");
    assert_eq!(rows(&v["state"], "L2"), ["Other: Paper napkins []"]);
    let v = b.ok("edit", json!({"section": "pantry", "uid": "P1", "name": "Salted butter", "quantity": "1 stick"})).await;
    assert_eq!(rows(&v["state"], "pantry"), ["Dairy: Salted butter [1 stick]", "Other: Rice [1 kg] dim"]);
    let sent = b.uploaded("groceries").await;
    assert_eq!((&sent[0]["name"], &sent[0]["ingredient"]), (&json!("Paper napkins"), &json!("paper napkins")), "a line that was its own ingredient stays so");
    let sent = b.uploaded("pantry").await;
    assert_eq!((&sent[0]["ingredient"], &sent[0]["quantity"]), (&json!("Salted butter"), &json!("1 stick")));
    // "2 apples" is the line and "apples" what it is: only the line changes
    b.ok("edit", json!({"section": "L1", "uid": "G1", "name": "3 apples"})).await;
    let sent = b.uploaded("groceries").await;
    assert_eq!((&sent[0]["name"], &sent[0]["ingredient"]), (&json!("3 apples"), &json!("apples")));
    let v = b.ok("delete", json!({"section": "L1", "uid": "G1"})).await;
    assert_eq!(v["summary"], "1 removed");
    assert_eq!(rows(&v["state"], "L1"), ["Dairy: Milk [] checked"]);
    assert_eq!(b.uploaded("groceries").await[0]["deleted"], true);
    // an item of another list, or one that is gone
    assert_eq!(b.post("edit", json!({"section": "L1", "uid": "G3", "name": "x"})).await, (404, json!({"ok": false, "error": "no such item"})));
    assert_eq!(b.post("delete", json!({"section": "L1", "uid": "G1"})).await.0, 404);
    assert_eq!(b.post("edit", json!({"section": "pantry", "uid": "P1", "quantity": 2})).await, (400, json!({"ok": false, "error": "\"quantity\" has the wrong type"})));
}

#[tokio::test]
async fn ticked_items_move_between_the_pantry_and_a_list_or_are_removed() {
    let b = Bench::start().await;
    // out of stock goes onto the default list and leaves the pantry
    let v = b.ok("move", json!({"from": "pantry"})).await;
    assert_eq!(v["summary"], "1 moved to groceries");
    assert_eq!(rows(&v["state"], "pantry"), ["Dairy: Butter [2 sticks]"]);
    assert_eq!(rows(&v["state"], "L1"), ["Produce: 2 apples [Pie]", "Dairy: Milk [] checked", "Other: Rice []"]);
    let sent = b.uploaded("groceries").await;
    assert_eq!((&sent[0]["name"], &sent[0]["ingredient"], &sent[0]["list_uid"], &sent[0]["quantity"], &sent[0]["purchased"]), (&json!("Rice"), &json!("rice"), &json!("L1"), &json!("1 kg"), &json!(false)));
    assert_eq!(sent[0]["uid"].as_str().unwrap().len(), 36);
    assert_eq!(b.uploaded("pantry").await[0], json!({"uid": "P2", "ingredient": "Rice", "quantity": "1 kg", "aisle": "", "aisle_uid": null, "in_stock": false, "deleted": true}));
    // purchased goes into the pantry, in stock, and leaves the list
    let v = b.ok("move", json!({"from": "L1"})).await;
    assert_eq!(v["summary"], "1 moved to the pantry");
    assert_eq!(rows(&v["state"], "L1"), ["Produce: 2 apples [Pie]", "Other: Rice []"]);
    assert_eq!(rows(&v["state"], "pantry"), ["Dairy: Butter [2 sticks]", "Dairy: milk [1 l]"]);
    let sent = b.uploaded("pantry").await;
    assert_eq!((&sent[0]["ingredient"], &sent[0]["aisle_uid"], &sent[0]["in_stock"], &sent[0]["quantity"]), (&json!("milk"), &json!("A2"), &json!(true), &json!("1 l")));
    assert_eq!((&b.uploaded("groceries").await[0]["uid"], true), (&json!("G2"), true));
    // something bought that the pantry has already: it is back in stock, not there twice
    b.ok("toggle", json!({"section": "pantry", "uid": "P1", "value": true})).await;
    b.ok("add", json!({"list": "L1", "name": "Butter"})).await;
    let state = b.get("state").await.1;
    let butter = section(&state, "L1")["groups"].as_array().unwrap().iter().flat_map(|g| g["items"].as_array().unwrap()).find(|i| i["text"] == "Butter").unwrap()["uid"].as_str().unwrap().to_string();
    b.ok("toggle", json!({"section": "L1", "uid": butter, "value": true})).await;
    let v = b.ok("move", json!({"from": "L1"})).await;
    assert_eq!(rows(&v["state"], "pantry"), ["Dairy: Butter [2 sticks]", "Dairy: milk [1 l]"]);
    // remove deletes the ticked ones without moving them
    b.ok("toggle", json!({"section": "L1", "uid": "G1", "value": true})).await;
    let v = b.ok("remove", json!({"from": "L1"})).await;
    assert_eq!(v["summary"], "1 removed");
    assert_eq!(rows(&v["state"], "L1"), ["Other: Rice []"]);
    b.ok("toggle", json!({"section": "pantry", "uid": "P1", "value": true})).await;
    let v = b.ok("remove", json!({"from": "pantry"})).await;
    assert_eq!(rows(&v["state"], "pantry"), ["Dairy: milk [1 l]"]);
    assert_eq!(b.post("move", json!({"from": "nowhere"})).await.0, 404);
    assert_eq!(b.post("remove", json!({})).await.0, 400);
}

#[tokio::test]
async fn a_typed_item_is_filed_under_its_aisle() {
    let b = Bench::start().await;
    // Paprika's own ingredient list knows bananas; the plural finds the singular
    let v = b.ok("add", json!({"list": "L2", "name": " Bananas "})).await;
    assert_eq!(v["summary"], "1 added");
    assert_eq!(rows(&v["state"], "L2"), ["Produce: Bananas []", "Other: paper towels []"]);
    // filed before on another list: the same aisle again; the built-in list knows cheese goes with dairy
    let v = b.ok("add", json!({"list": "L2", "name": "Milk"})).await;
    let v2 = b.ok("add", json!({"list": "L2", "name": "goat cheese"})).await;
    assert_eq!(rows(&v2["state"], "L2"), ["Produce: Bananas []", "Dairy: goat cheese []", "Dairy: Milk []", "Other: paper towels []"]);
    assert_eq!(v["summary"], "1 added");
    // on the list already: not twice
    assert_eq!(b.ok("add", json!({"list": "L2", "name": "bananas"})).await["summary"], "");
    // no list named: the default one
    let v = b.ok("add", json!({"list": null, "name": "Saffron"})).await;
    assert!(rows(&v["state"], "L1").contains(&"Other: Saffron []".to_string()));
    let sent = b.uploaded("groceries").await;
    let banana = sent.iter().find(|r| r["name"] == "Bananas").unwrap();
    assert_eq!((&banana["aisle"], &banana["aisle_uid"], &banana["ingredient"], &banana["list_uid"]), (&json!("Produce"), &json!("A1"), &json!("bananas"), &json!("L2")));
    let saffron = sent.iter().find(|r| r["name"] == "Saffron").unwrap();
    assert_eq!((&saffron["aisle"], &saffron["aisle_uid"]), (&json!(""), &Value::Null), "Paprika files what nobody knows");
    assert_eq!(b.post("add", json!({"list": "L2", "name": "  "})).await.0, 400);
    assert_eq!(b.post("add", json!({"list": "nowhere", "name": "Salt"})).await, (404, json!({"ok": false, "error": "no such list"})));
}

#[tokio::test]
async fn a_typed_item_goes_into_the_pantry() {
    let b = Bench::start().await;
    // a new item is in stock, under the aisle Paprika's ingredient list has for it
    let v = b.ok("add", json!({"list": "pantry", "name": " Bananas "})).await;
    assert_eq!(v["summary"], "1 added to the pantry");
    assert_eq!(rows(&v["state"], "pantry"), ["Produce: Bananas []", "Dairy: Butter [2 sticks]", "Other: Rice [1 kg] dim"]);
    // one that is there out of stock is back in stock, whatever the case; one in stock stays as it is
    let v = b.ok("add", json!({"list": "pantry", "name": "rice"})).await;
    assert_eq!(v["summary"], "1 added to the pantry");
    assert_eq!(rows(&v["state"], "pantry"), ["Produce: Bananas []", "Dairy: Butter [2 sticks]", "Other: Rice [1 kg]"]);
    assert_eq!(b.ok("add", json!({"list": "pantry", "name": "BUTTER"})).await["summary"], "");
    assert_eq!(b.ok("add", json!({"list": "pantry", "name": "bananas"})).await["summary"], "", "not twice");
    let sent = b.uploaded("pantry").await;
    assert_eq!(sent.len(), 2);
    let banana = sent.iter().find(|r| r["ingredient"] == "Bananas").unwrap();
    assert_eq!((&banana["aisle"], &banana["aisle_uid"], &banana["in_stock"], &banana["quantity"]), (&json!("Produce"), &json!("A1"), &json!(true), &json!("")));
    assert!(banana["uid"].as_str().is_some_and(|u| u.len() == 36) && banana["purchase_date"].as_str().is_some_and(|d| d.len() == 19));
    let rice = sent.iter().find(|r| r["uid"] == "P2").unwrap();
    assert_eq!((&rice["in_stock"], &rice["quantity"]), (&json!(true), &json!("1 kg")));
    assert!(b.fake.lock().uploads.iter().all(|(kind, _)| *kind != "groceries"), "nothing goes onto a list");
    assert_eq!(b.post("add", json!({"list": "pantry", "name": " "})).await.0, 400);
}

#[tokio::test]
async fn adding_with_the_pen_is_gone() {
    let b = Bench::start().await;
    for path in ["write", "review"] {
        let (code, v) = b.post(path, json!({"list": "L1", "strokes": [[[1, 2, 0.5]]], "id": "x", "accept": true})).await;
        assert_eq!((code, &v["ok"]), (410, &json!(false)), "{v}");
        assert!(v["error"].as_str().unwrap().starts_with("Adding with the pen was removed"));
    }
    // a state file of a version that kept lines to check and a page in the library still loads
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("state.json");
    std::fs::write(&file, r#"{"review": {"L1": [{"id": "ab", "text": "mlk"}]}, "page": {"doc": "D1", "drawn": "x"}, "interval": 75, "pending_groceries": [{"uid": "G1", "purchased": true}]}"#).unwrap();
    let core = Core::load(file).unwrap();
    assert_eq!((core.state.interval, core.pending_count()), (75, 1));
}

#[test]
fn a_state_file_that_does_not_parse_keeps_its_edits_aside() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("state.json");
    let torn = br#"{"interval": 75, "pending_groceries": [{"uid": "G1", "purch"#;
    std::fs::write(&file, torn).unwrap();
    let core = Core::load(file.clone()).unwrap();
    assert_eq!(core.pending_count(), 0);
    let aside: Vec<_> = std::fs::read_dir(dir.path()).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with("state.json.broken-")).collect();
    assert_eq!(aside.len(), 1);
    assert_eq!(std::fs::read(aside[0].path()).unwrap(), torn);
    // a state written by a newer server is refused and left as it is
    std::fs::write(&file, br#"{"format": 99, "interval": 75}"#).unwrap();
    assert!(Core::load(file.clone()).is_err());
    assert!(file.exists());
}

#[tokio::test]
async fn a_waiting_request_answers_when_the_phone_changes_something() {
    let b = Bench::start().await;
    let version = b.get("state").await.1["version"].as_str().unwrap().to_string();
    // nothing changes: the answer comes when the wait is over, with the same version
    let started = std::time::Instant::now();
    let (_, same) = b.get(&format!("state?version={version}&wait=0.4")).await;
    assert!(started.elapsed() >= Duration::from_millis(350));
    assert_eq!(same["version"], version.as_str());
    // a change on the phone, then "check now" on the reMarkable: the waiting request answers with it
    let waiting = {
        let (http, url, token, version) = (b.http.clone(), b.url.clone(), b.token.clone(), version.clone());
        tokio::spawn(async move { http.get(format!("{url}/paprika/api/state?version={version}&wait=25")).bearer_auth(token).send().await.unwrap().json::<Value>().await.unwrap() })
    };
    tokio::time::sleep(Duration::from_millis(200)).await;
    {
        let mut f = b.fake.lock();
        f.lists.get_mut("groceries").unwrap().push(json!({"uid": "G9", "name": "Eggs", "ingredient": "eggs", "list_uid": "L2", "aisle": "Dairy", "aisle_uid": "A2", "purchased": false}));
        *f.counters.entry("groceries").or_default() += 1;
        f.calls.clear();
    }
    // inside five seconds of the last check a refresh answers with what the server has
    let v = b.ok("refresh", json!({})).await;
    assert_eq!(v["state"]["version"], version.as_str());
    b.app.paprika.runner("cook").unwrap().core.lock().state.checked -= 10.0;
    let v = b.ok("refresh", json!({})).await;
    assert_eq!(rows(&v["state"], "L2"), ["Dairy: Eggs []", "Other: paper towels []"]);
    // the reMarkable's Home cloud page: connected, just synced, and nothing that names the account
    let home = b.app.paprika.home_cloud("cook").unwrap();
    assert!(home["state"] == "connected" && home["lastSyncAgo"].as_u64().is_some_and(|s| s < 60) && home["paused"] == false, "{home}");
    assert_eq!(home.as_object().unwrap().len(), 3, "{home}");
    assert!(b.app.paprika.home_cloud("nobody").is_none(), "nothing for an account without Paprika");
    let state = tokio::time::timeout(Duration::from_secs(5), waiting).await.expect("the waiting request answers").unwrap();
    assert_eq!(state["version"], v["state"]["version"]);
    assert_eq!(b.fake.lock().calls, ["status", "groceries"], "one small question, then only the list that changed");
}

#[tokio::test]
async fn paprika_is_left_alone_after_too_many_requests() {
    let b = Bench::start().await;
    let r = b.app.paprika.runner("cook").unwrap();
    r.core.lock().state.checked -= 10.0;
    b.fake.lock().too_many = true;
    assert_eq!(b.post("refresh", json!({})).await, (429, json!({"ok": false, "error": "Paprika says too many requests; leaving it alone for a few minutes"})));
    let (_, state) = b.get("state").await;
    let until = state["paprika_paused_until"].as_f64().unwrap();
    assert!(until > super::model::now() + 290.0, "the app is told until when");
    assert_eq!(r.core.lock().state.interval, 75, "and Paprika is asked less often afterwards");
    assert_eq!(b.app.paprika.home_cloud("cook").unwrap()["state"], "waiting");
    // during the pause nothing is asked or sent, and the app's taps are kept
    let calls = b.fake.lock().calls.len();
    assert_eq!(b.post("refresh", json!({})).await, (429, json!({"ok": false, "error": "Paprika asked for a pause; it will be checked again when that ends"})));
    b.ok("toggle", json!({"section": "L1", "uid": "G1", "value": true})).await;
    tokio::time::sleep(Duration::from_millis(2600)).await;
    assert_eq!(b.fake.lock().calls.len(), calls);
    assert_eq!(b.get("state").await.1["sending"], true);
    let (_, v) = b.ui("GET", "", json!({})).await;
    assert_eq!((&v["status"]["waiting"], v["status"]["pausedUntil"].as_f64()), (&json!(1), Some(until)));
    // when the pause ends the tap goes out
    b.fake.lock().too_many = false;
    r.core.lock().state.pause_until = 0.0;
    assert_eq!(b.uploaded("groceries").await[0]["purchased"], true);
}

#[tokio::test]
async fn pause_everything_stops_the_sync_and_survives_a_restart() {
    let b = Bench::start().await;
    let r = b.app.paprika.runner("cook").unwrap();
    // the first read is in the recent activity, as one sentence with its time and nothing of the account
    let (_, v) = b.ui("GET", "", json!({})).await;
    let log = v["status"]["log"].as_array().unwrap().iter().map(|l| l.as_str().unwrap().to_string()).collect::<Vec<_>>();
    assert!(log.iter().any(|l| l.ends_with(" Read Paprika: the lists, the groceries, the aisles, the pantry, the ingredients changed")), "{log:?}");
    assert!(log.iter().all(|l| l.as_bytes()[2] == b':' && !l.contains("cook") && !l.contains("Milk") && !l.contains(&b.token)), "{log:?}");
    assert_eq!(v["paused"], false);
    // paused: kept in config.json, said in the activity, and Sync now is refused with a sentence
    let (code, v) = b.ui("PUT", "settings", json!({"paused": true})).await;
    assert_eq!((code, &v["paused"]), (200, &json!(true)), "{v}");
    let saved: Value = serde_json::from_slice(&std::fs::read(b.app.st.user_path("cook").unwrap().join("paprika/config.json")).unwrap()).unwrap();
    assert_eq!(saved["paused"], true);
    let (code, v) = b.ui("POST", "check", json!({})).await;
    assert_eq!((code, v["error"].as_str()), (409, Some("The sync is paused. Turn Pause everything off to sync now")));
    // nothing is asked or sent; the app still answers with what the server has, and a tap waits
    r.core.lock().state.checked -= 10.0;
    let calls = b.fake.lock().calls.len();
    assert_eq!(b.post("refresh", json!({})).await.0, 200);
    b.ok("toggle", json!({"section": "L1", "uid": "G1", "value": true})).await;
    tokio::time::sleep(Duration::from_millis(2600)).await;
    assert_eq!(b.fake.lock().calls.len(), calls, "while paused Paprika is not asked and nothing is sent");
    assert_eq!(b.get("state").await.1["sending"], true);
    // a restart keeps the pause: the connection is read again from config.json
    b.app.paprika.start();
    let r = b.app.paprika.runner("cook").unwrap();
    assert!(r.paused(), "the pause survives a restart");
    let home = b.app.paprika.home_cloud("cook").unwrap();
    assert_eq!(home["paused"], true, "the reMarkable's Home cloud page is told too: {home}");
    assert_eq!(b.ui("GET", "", json!({})).await.1["paused"], true);
    // changing the login keeps it too
    assert_eq!(b.ui("POST", "connect", json!({"email": "cook@example.com", "password": PASSWORD})).await.0, 200);
    assert_eq!(b.ui("GET", "", json!({})).await.1["paused"], true);
    // off again: the waiting tap goes out, and the activity says both
    let (code, v) = b.ui("PUT", "settings", json!({"paused": false})).await;
    assert_eq!((code, &v["paused"]), (200, &json!(false)), "{v}");
    assert_eq!(b.uploaded("groceries").await[0]["purchased"], true);
    let (_, v) = b.ui("GET", "", json!({})).await;
    let log = v["status"]["log"].to_string();
    assert!(log.contains(" No longer paused") && log.contains("Sent 1 change to the groceries"), "{log}");
    assert!(v["status"]["log"].as_array().unwrap().len() <= 15);
}

/// A reMarkable paired with `uid`, linked to the server: its token for the Home cloud panel.
fn paired_tablet(b: &Bench, uid: &str, device: &str, fill: char) -> String {
    b.app.db.device_paired(uid, device, "a tablet").unwrap();
    let token = fill.to_string().repeat(40);
    let info = crate::link::LinkInfo { linked: true, cloud_token: crate::link::proxy::sha256(token.as_bytes()), cloud_uid: uid.into(), ..Default::default() };
    std::fs::create_dir_all(b._dir.path().join("tablets").join(device)).unwrap();
    b.app.links.save(device, &info).unwrap();
    token
}

#[tokio::test]
async fn the_home_cloud_panel_pauses_everything() {
    let b = Bench::start().await;
    let token = paired_tablet(&b, "cook", "RM03A0000000001", 'p');
    let pause = |token: String, body: Value| {
        let (http, url) = (b.http.clone(), b.url.clone());
        async move {
            let r = http.post(format!("{url}/api/v1/pause")).bearer_auth(token).json(&body).send().await.unwrap();
            (r.status().as_u16(), r.json::<Value>().await.unwrap_or(Value::Null))
        }
    };
    let status = |token: String| {
        let (http, url) = (b.http.clone(), b.url.clone());
        async move { http.get(format!("{url}/api/v1/status")).bearer_auth(token).send().await.unwrap().json::<Value>().await.unwrap() }
    };
    assert_eq!(status(token.clone()).await["paprika"]["paused"], false);
    // the panel's switch: the same "Pause everything" as the Paprika page, kept and said in the activity
    let (code, v) = pause(token.clone(), json!({"paused": true, "sync": "paprika"})).await;
    assert_eq!((code, &v), (200, &json!({"ok": true, "paused": true})));
    assert_eq!(status(token.clone()).await["paprika"]["paused"], true);
    assert_eq!(b.ui("GET", "", json!({})).await.1["paused"], true);
    assert_eq!(b.ui("POST", "check", json!({})).await.0, 409, "the sync is paused");
    // asked twice it stays paused, and says so once
    assert_eq!(pause(token.clone(), json!({"paused": true, "sync": "paprika"})).await.0, 200);
    let log = b.ui("GET", "", json!({})).await.1["status"]["log"].to_string();
    assert_eq!(log.matches(" Paused").count(), 1, "{log}");
    // without "sync" the switch is the Obsidian sync's, as before, which this account has not
    assert_eq!(pause(token.clone(), json!({"paused": false})).await.0, 404);
    assert_eq!(b.ui("GET", "", json!({})).await.1["paused"], true);
    assert_eq!(pause(token.clone(), json!({"paused": false, "sync": "recipes"})).await.0, 400);
    // the Paprika app's own token, a wrong one, and another account's reMarkable turn nothing
    assert_eq!(pause(b.token.clone(), json!({"paused": false, "sync": "paprika"})).await.0, 401);
    assert_eq!(pause("x".repeat(40), json!({"paused": false, "sync": "paprika"})).await.0, 401);
    b.app.st.register_user(&crate::user::User::new("other", "pw").unwrap()).unwrap();
    let other = paired_tablet(&b, "other", "RM03A0000000002", 'q');
    assert_eq!(pause(other, json!({"paused": false, "sync": "paprika"})).await.0, 404, "the other account has no Paprika");
    assert_eq!(b.ui("GET", "", json!({})).await.1["paused"], true);
    // resumed from the panel
    let (code, v) = pause(token.clone(), json!({"paused": false, "sync": "paprika"})).await;
    assert_eq!((code, &v), (200, &json!({"ok": true, "paused": false})));
    let v = b.ui("GET", "", json!({})).await.1;
    assert!(v["paused"] == false && v["status"]["log"].to_string().contains(" No longer paused"), "{v}");
}

#[tokio::test]
async fn the_web_ui_sets_it_up() {
    let b = Bench::start().await;
    let (_, v) = b.ui("GET", "", json!({})).await;
    assert_eq!((&v["connected"], &v["email"], &v["token"], &v["url"]), (&json!(true), &json!("cook@example.com"), &json!(true), &json!("https://cloud.example.com/paprika")));
    assert_eq!((&v["interval"], &v["idle"], &v["status"]["loaded"], &v["status"]["pantry"], &v["status"]["appOpen"]), (&json!(60), &json!(900), &json!(true), &json!(2), &json!(true)));
    assert_eq!(v["status"]["lists"], json!([{"name": "Groceries", "toBuy": 1}, {"name": "Costco", "toBuy": 1}]));
    assert!(v["status"]["appSeen"].as_f64().unwrap() > 0.0, "when the app last asked is told, for the setup guide's done mark");
    assert!(!v.to_string().contains(PASSWORD), "the password never comes back");
    // the login is kept for this account only, and the token only as a hash
    let saved = std::fs::read_to_string(b.app.st.user_path("cook").unwrap().join("paprika/config.json")).unwrap();
    assert!(saved.contains(PASSWORD) && !saved.contains(&b.token));
    // a login Paprika refuses is not saved
    let (code, v) = b.ui("POST", "connect", json!({"email": "cook@example.com", "password": "wrong"})).await;
    assert_eq!(code, 400);
    assert!(v["error"].as_str().unwrap().starts_with("Paprika refused the e-mail address or password"), "{v}");
    assert_eq!(b.get("state").await.0, 200, "and the working one stays");
    assert_eq!(b.ui("POST", "connect", json!({"email": "", "password": ""})).await.0, 400);
    // the pace: 0 is never, anything else has a floor
    let (_, v) = b.ui("PUT", "settings", json!({"interval": 5, "idle": 0, "heartbeat": " https://status.example.com/push "})).await;
    assert_eq!(v, json!({"ok": true, "interval": 15, "idle": 0, "heartbeat": "https://status.example.com/push", "paused": false}));
    assert_eq!(b.ui("PUT", "settings", json!({"page": true, "folder": "Kitchen"})).await.0, 200, "what an older page still sends is ignored");
    assert_eq!(b.ui("PUT", "settings", json!({"heartbeat": "ftp://x"})).await.0, 400);
    // an address in this server's own network is an administrator's to choose
    let uid = b.app.paprika.by_token(&b.token).unwrap().uid.clone();
    let mut u = b.app.st.get_user(&uid).unwrap();
    u.is_admin = false;
    b.app.st.update_user(&u).unwrap();
    let (code, v) = b.ui("PUT", "settings", json!({"heartbeat": "http://127.0.0.1:9/push"})).await;
    assert_eq!(code, 400, "{v}");
    assert!(v["error"].as_str().unwrap().contains("own network"), "{v}");
    u.is_admin = true;
    b.app.st.update_user(&u).unwrap();
    assert_eq!(b.ui("PUT", "settings", json!({"heartbeat": "http://127.0.0.1:9/push"})).await.0, 200);
    assert_eq!(b.ui("PUT", "settings", json!({"heartbeat": "https://status.example.com/push"})).await.0, 200);
    assert_eq!(b.ui("POST", "check", json!({})).await.0, 200);
    // disconnecting forgets the login and the token for good: nothing of the account stays, not even the token's hash
    assert_eq!(b.ui("DELETE", "", json!({})).await.0, 200);
    assert_eq!(b.ui("GET", "", json!({})).await.1, json!({"connected": false}));
    assert_eq!(b.get("state").await.0, 401);
    let dir = b.app.st.user_path("cook").unwrap().join("paprika");
    assert!(!dir.exists(), "the account's folder is gone");
    assert_eq!(b.ui("POST", "token", json!({})).await.0, 409);
    // connecting again starts without a token: the tablet's old config.qml stays refused
    assert_eq!(b.ui("POST", "connect", json!({"email": "cook@example.com", "password": PASSWORD})).await.0, 200);
    assert_eq!(b.ui("GET", "", json!({})).await.1["token"], json!(false));
    assert_eq!(b.get("state").await.0, 401);
    // a fresh token opens the app's api, and the old one still does not
    let (code, v) = b.ui("POST", "token", json!({})).await;
    assert_eq!(code, 200, "{v}");
    let fresh = v["token"].as_str().unwrap();
    assert_ne!(fresh, b.token);
    let r = b.http.get(format!("{}/paprika/api/state", b.url)).bearer_auth(fresh).send().await.unwrap();
    assert_eq!(r.status().as_u16(), 200);
    assert_eq!(b.get("state").await.0, 401);
    // a hash a server before this one kept while disconnected is dropped, never taken back
    assert_eq!(b.ui("DELETE", "", json!({})).await.0, 200);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(crate::link::KEPT_TOKEN), crate::util::sha256_hex(b.token.as_bytes())).unwrap();
    assert_eq!(b.ui("POST", "connect", json!({"email": "cook@example.com", "password": PASSWORD})).await.0, 200);
    assert!(!dir.join(crate::link::KEPT_TOKEN).exists());
    assert_eq!(b.get("state").await.0, 401);
}

#[tokio::test]
async fn the_client_signs_in_again_and_tries_a_failing_request_again() {
    let f = fake();
    let host = serve_fake(f.clone()).await;
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("session"), "an-old-session").unwrap();
    let mut c = Client::new(&format!("{host}/api/"), "cook@example.com", PASSWORD, Some(dir.path().join("session")), crate::integrations::net::Reach::ANY);
    c.retry = Duration::from_millis(1);
    // the kept session has expired: one sign-in, then the answer
    assert_eq!(c.part("aisles").await.unwrap().len(), 2);
    assert_eq!(f.lock().logins, 1);
    assert_eq!(std::fs::read_to_string(dir.path().join("session")).unwrap(), "session-1");
    // a server error is tried again
    f.lock().failing = 2;
    assert_eq!(c.part("pantry").await.unwrap().len(), 2);
    f.lock().failing = 9;
    assert!(matches!(c.status().await, Err(Error::Other(m)) if m.contains("HTTP 500")));
    f.lock().failing = 0;
    f.lock().too_many = true;
    assert!(matches!(c.status().await, Err(Error::RateLimited)));
    let wrong = Client::new(&format!("{host}/api"), "cook@example.com", "wrong", None, crate::integrations::net::Reach::ANY);
    match wrong.login().await {
        Err(Error::Login(m)) => assert!(!m.contains("wrong"), "the password is in no message"),
        other => panic!("{:?}", other.err()),
    }
    let nowhere = {
        let mut c = Client::new("http://127.0.0.1:9/api", "a", "b", None, crate::integrations::net::Reach::ANY);
        c.retry = Duration::from_millis(1);
        c
    };
    assert!(matches!(nowhere.status().await, Err(Error::Other(m)) if m.starts_with("no answer from Paprika")));
}

/// An answer that never ends, with no length given: the client stops at its cap instead of reading it all.
#[tokio::test]
async fn an_endless_answer_is_cut_off_at_the_cap() {
    let endless = || {
        let chunk = bytes::Bytes::from(vec![b' '; 64 << 10]);
        axum::body::Body::from_stream(futures::stream::repeat_with(move || Ok::<_, std::io::Error>(chunk.clone())))
    };
    let app = axum::Router::new().route("/api/v2/sync/groceries/", get(move || async move { endless() })).route("/photo", get(move || async move { endless() }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let host = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("session"), "session-1").unwrap();
    let c = Client::new(&format!("{host}/api"), "cook@example.com", PASSWORD, Some(dir.path().join("session")), crate::integrations::net::Reach::ANY);
    let list = tokio::time::timeout(Duration::from_secs(30), c.part("groceries")).await.expect("the client stops reading");
    assert!(matches!(list, Err(Error::Other(m)) if m.contains("larger than 32 MB")));
    let photo = tokio::time::timeout(Duration::from_secs(30), c.photo(&format!("{host}/photo"))).await.expect("the photo stops too");
    assert!(matches!(photo, Err(Error::Other(m)) if m.contains("larger than 20 MB")));
}

#[tokio::test]
async fn a_photo_in_the_server_s_own_network_is_fetched_only_for_an_administrator() {
    let c = Client::new("http://192.0.2.1/api", "cook@example.com", PASSWORD, None, crate::integrations::net::Reach::PUBLIC);
    for url in ["http://127.0.0.1:9/photo", "http://[::1]:9/photo", "http://localhost:9/photo"] {
        let refused = c.photo(url).await;
        assert!(matches!(&refused, Err(Error::Other(m)) if m.contains("own network")), "{url}: {:?}", refused.err().map(|e| e.to_string()));
    }
}

#[test]
fn changes_not_sent_yet_survive_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("state.json");
    let status = json!({});
    let mut core = Core::load(file.clone()).unwrap();
    core.store("grocery_lists", vec![json!({"uid": "L1", "name": "Groceries", "is_default": true})], &status);
    core.store("groceries", vec![json!({"uid": "G1", "name": "Tea", "ingredient": "tea", "list_uid": "L1", "purchased": false})], &status);
    core.store("aisles", vec![], &status);
    core.store("pantry", vec![], &status);
    core.rebuild();
    let tick: BTreeSet<_> = [("L1".to_string(), "G1".to_string())].into();
    assert_eq!(core.apply(&tick, &[]), "1 bought");
    core.save();
    drop(core);

    // the server starts again and reads Paprika, which has not heard of the tick
    let mut core = Core::load(file).unwrap();
    assert!(core.pending_since.is_some());
    core.store("grocery_lists", vec![json!({"uid": "L1", "name": "Groceries", "is_default": true})], &status);
    core.store("groceries", vec![json!({"uid": "G1", "name": "Tea", "ingredient": "tea", "list_uid": "L1", "purchased": false})], &status);
    core.store("aisles", vec![], &status);
    core.store("pantry", vec![], &status);
    assert!(core.rebuild());
    assert_eq!(core.ticked("L1", "G1"), Some(true), "the tick is laid over what Paprika sent");
    let (groceries, pantry) = core.take_pending();
    assert_eq!((groceries.len(), pantry.len()), (1, 0));
    // a tap while the upload is on its way stays queued
    core.apply(&tick, &[]);
    core.sent("groceries", &groceries);
    assert_eq!(core.take_pending().0[0]["purchased"], false);
    let again = core.take_pending().0;
    core.sent("groceries", &again);
    assert!(core.pending_since.is_none() && core.pending_count() == 0);
}

#[tokio::test]
async fn a_tick_keeps_what_paprika_changed_meanwhile() {
    let b = Bench::start().await;
    // on a phone, after the server read the lists: one item renamed, another deleted
    {
        let mut f = b.fake.lock();
        let groceries = f.lists.get_mut("groceries").unwrap();
        groceries[0]["name"] = json!("3 apples");
        groceries[0]["quantity"] = json!("3");
        groceries.retain(|g| g["uid"] != "G3");
    }
    b.ok("toggle", json!({"section": "L1", "uid": "G1", "value": true})).await;
    b.ok("toggle", json!({"section": "L2", "uid": "G3", "value": true})).await;
    let sent = b.uploaded("groceries").await;
    assert_eq!(sent.len(), 1, "the deleted item is not written back: {sent:?}");
    assert_eq!((&sent[0]["uid"], &sent[0]["name"], &sent[0]["quantity"], &sent[0]["purchased"]), (&json!("G1"), &json!("3 apples"), &json!("3"), &json!(true)), "Paprika's fields, the tick's one");
    for _ in 0..60 {
        if rows(&b.get("state").await.1, "L2").is_empty() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the deleted item still shows: {:?}", rows(&b.get("state").await.1, "L2"));
}

#[test]
fn a_kept_change_is_dropped_when_paprika_changed_since() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("state.json");
    let status = json!({});
    let tea = json!({"uid": "G1", "name": "Tea", "ingredient": "tea", "list_uid": "L1", "purchased": false});
    let ready = |core: &mut Core, groceries: Vec<Value>| {
        core.store("grocery_lists", vec![json!({"uid": "L1", "name": "Groceries", "is_default": true})], &status);
        core.store("groceries", groceries, &status);
        core.store("aisles", vec![], &status);
        core.store("pantry", vec![], &status);
        core.rebuild();
    };
    let tick: BTreeSet<_> = [("L1".to_string(), "G1".to_string())].into();
    let mut core = Core::load(file.clone()).unwrap();
    ready(&mut core, vec![tea.clone()]);
    core.apply(&tick, &[]);
    core.save();
    drop(core);

    // after a restart, Paprika's copy is as it was: the tick goes out
    let mut core = Core::load(file.clone()).unwrap();
    let merged = core.merge("groceries", std::slice::from_ref(&tea));
    assert_eq!((merged.send.len(), merged.dropped), (1, 0));
    assert_eq!(merged.send[0]["purchased"], true);

    // after a restart, Paprika's copy changed in another field: the kept tick is older and is dropped
    let mut core = Core::load(file.clone()).unwrap();
    let mut renamed = tea.clone();
    renamed["name"] = json!("Green tea");
    ready(&mut core, vec![renamed.clone()]);
    let merged = core.merge("groceries", std::slice::from_ref(&renamed));
    assert_eq!((merged.send.len(), merged.dropped), (0, 1));
    assert_eq!(core.pending_count(), 0);
    core.rebuild();
    assert_eq!(core.ticked("L1", "G1"), Some(false), "Paprika's copy shows");

    // in the same run, another field changed in Paprika is kept and the tick is laid on it
    let mut core = Core::load(dir.path().join("other.json")).unwrap();
    ready(&mut core, vec![tea.clone()]);
    core.apply(&tick, &[]);
    let merged = core.merge("groceries", std::slice::from_ref(&renamed));
    assert_eq!(merged.send, vec![json!({"uid": "G1", "name": "Green tea", "ingredient": "tea", "list_uid": "L1", "purchased": true})]);
    // the same field changed in Paprika too: Paprika's wins
    let mut core = Core::load(dir.path().join("third.json")).unwrap();
    ready(&mut core, vec![tea.clone()]);
    core.apply(&tick, &[]);
    let mut bought = tea.clone();
    bought["purchased"] = json!(true);
    bought["name"] = json!("Tea, the good one");
    let merged = core.merge("groceries", &[bought]);
    assert_eq!((merged.send.len(), merged.dropped), (0, 1));
}

#[test]
fn sending_stops_after_a_bound() {
    use super::send_retry;
    assert_eq!(send_retry(1), Some(30.0));
    assert_eq!(send_retry(2), Some(60.0));
    assert_eq!(send_retry(9), Some(3840.0));
    assert_eq!(send_retry(10), None, "the changes are dropped");
    let total: f64 = (1..10).filter_map(send_retry).sum();
    assert!(total < 5.0 * 3600.0, "{total}");
    let mut core = Core::default();
    assert_eq!(core.give_up(), 0);
}

#[test]
fn the_built_in_list_follows_the_accounts_own_aisle_names() {
    let aisles = vec![("a".to_string(), "Fresh Fruit & Veg".to_string()), ("b".to_string(), "Herbs and Spices".to_string())];
    let found = super::common_items::lookup(&aisles);
    assert_eq!(found.get("apple").map(String::as_str), Some("a"));
    assert_eq!(found.get("pepper").map(String::as_str), Some("a"), "the earlier group wins");
    assert_eq!(found.get("cumin").map(String::as_str), Some("b"));
    assert_eq!(found.get("milk"), None, "no aisle of that kind");
}

#[tokio::test]
async fn the_state_is_written_only_when_it_changed() {
    let b = Bench::start().await;
    let r = b.app.paprika.runner("cook").unwrap();
    let file = b.app.st.user_path("cook").unwrap().join("paprika/state.json");
    assert!(file.exists(), "the first check writes it once");
    std::fs::remove_file(&file).unwrap();
    // a check that finds nothing new leaves the disk alone
    r.core.lock().state.checked -= 10.0;
    b.ok("refresh", json!({})).await;
    assert!(b.fake.lock().calls.contains(&"status".to_string()));
    assert!(!file.exists(), "nothing changed, nothing written");
    // a tap is on disk before the app hears it was taken
    b.ok("toggle", json!({"section": "L1", "uid": "G1", "value": true})).await;
    let kept: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    assert_eq!(kept["pending_groceries"][0]["uid"], "G1");
    assert!(kept.get("checked").is_none(), "when Paprika was last asked is not kept");
    // once Paprika has it the queue on disk is empty again
    b.uploaded("groceries").await;
    for _ in 0..100 {
        let kept: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        if kept["pending_groceries"] == json!([]) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the sent tap stayed in state.json");
}

#[tokio::test]
async fn an_unreadable_answer_from_paprika_never_empties_a_list() {
    let b = Bench::start().await;
    let r = b.app.paprika.runner("cook").unwrap();
    let before = b.get("state").await.1;
    for body in [b"<html>Bad gateway</html>".to_vec(), gzip(&json!({"result": null})), gzip(&json!({"error": "busy"}))] {
        {
            let mut f = b.fake.lock();
            f.odd = Some(("groceries", body));
            *f.counters.entry("groceries").or_default() += 1;
        }
        r.core.lock().state.checked -= 10.0;
        r.retry_at.lock().0 = 0.0;
        let (code, v) = b.post("refresh", json!({})).await;
        assert_eq!(code, 502, "{v}");
        assert!(v["error"].as_str().unwrap().contains("/v2/sync/groceries/"), "{v}");
        assert_eq!(rows(&b.get("state").await.1, "L1"), rows(&before, "L1"), "the list kept is still shown");
    }
    // the next good answer is taken
    b.fake.lock().odd = None;
    r.core.lock().state.checked -= 10.0;
    r.retry_at.lock().0 = 0.0;
    b.ok("refresh", json!({})).await;
}

#[test]
fn the_home_cloud_page_reads_how_paprika_stands() {
    use super::home_cloud_state as h;
    assert_eq!(h(false, false, false, false, None), json!({"state": "starting"}));
    assert_eq!(h(true, true, true, true, Some(30.0)), json!({"state": "syncing", "lastSyncAgo": 30}));
    assert_eq!(h(false, true, true, true, None), json!({"state": "refused"}));
    assert_eq!(h(false, false, true, true, None), json!({"state": "waiting"}));
    assert_eq!(h(false, false, false, true, Some(90.5)), json!({"state": "unreachable", "lastSyncAgo": 90}));
    assert_eq!(h(false, false, false, false, Some(5.0)), json!({"state": "connected", "lastSyncAgo": 5}));
}

/// Two recipes and a category in the fake, as Paprika 4 gives them.
fn with_recipes(f: &Shared) {
    let mut f = f.lock();
    f.lists.insert("categories", vec![json!({"uid": "C1", "name": "Desserts", "order_flag": 0, "parent_uid": null})]);
    f.recipes.insert("R1".into(), json!({"uid": "R1", "hash": "h1", "name": "Test pie", "rating": 3, "categories": ["C1"], "cookbook_uid": null, "created": "2026-01-01 08:00:00",
        "ingredients": "1 1/4 cup flour\n2 eggs, beaten", "directions": "<p>Mix.</p>\n\n<p>Bake for 30 minutes.</p>", "description": "<p>A test.</p>",
        "source_url": "https://www.example.com/pie", "prep_time": "15 min", "cook_time": "1 hr 5 min", "total_time": "1 hr 20 min", "photo": "p1.jpg", "photo_hash": "PH1", "in_trash": false}));
    f.recipes.insert("R2".into(), json!({"uid": "R2", "hash": "h2", "name": "Bread", "rating": 0, "categories": [], "ingredients": "500 g flour", "directions": "Knead.", "photo": null, "photo_hash": null}));
    f.photo = jpeg();
    for k in ["recipes", "categories"] {
        *f.counters.entry(k).or_default() += 1;
    }
}

#[tokio::test]
async fn a_photo_too_large_to_decode_is_left_out_and_the_recipe_still_shows() {
    let fake = fake();
    with_recipes(&fake);
    fake.lock().photo = super::recipes::png_claiming(100_000);
    let b = Bench::start_with(fake).await;
    let mut list = Value::Null;
    for _ in 0..100 {
        list = b.get("recipes").await.1;
        if list["count"] == 2 && list["reading"] == false {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(list["recipes"][1], json!({"uid": "R1", "name": "Test pie", "rating": 3, "category": "Desserts", "photo": false}), "{list}");
    let (code, r) = b.get("recipe/R1").await;
    assert_eq!((code, &r["description"]), (200, &json!("A test.")));
    assert_eq!(b.get("photo/R1?size=s").await.0, 404);
}

#[tokio::test]
async fn the_recipes_are_read_once_and_shown_without_markup() {
    let fake = fake();
    with_recipes(&fake);
    let b = Bench::start_with(fake).await;
    let mut list = Value::Null;
    for _ in 0..100 {
        list = b.get("recipes").await.1;
        if list["count"] == 2 && list["reading"] == false {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(list["recipes"], json!([{"uid": "R2", "name": "Bread", "rating": 0, "category": "Uncategorized", "photo": false}, {"uid": "R1", "name": "Test pie", "rating": 3, "category": "Desserts", "photo": true}]), "{list}");
    assert_eq!(list["categories"], json!([{"uid": "C1", "name": "Desserts", "depth": 0}]));
    assert_eq!(b.get("recipes?view=category%3AC1").await.1["count"], 1);
    assert_eq!(b.get("recipes?q=EGGS").await.1["recipes"][0]["uid"], "R1");
    let (code, r) = b.get("recipe/R1").await;
    assert_eq!(code, 200);
    assert_eq!((&r["description"], &r["source"], &r["cookbook"], &r["total"]), (&json!("A test."), &json!("example.com"), &json!("My Cookbook"), &json!("1 hr 20 min")));
    assert_eq!(r["steps"].as_array().unwrap().iter().map(|x| x["text"].clone()).collect::<Vec<_>>(), [json!("Mix."), json!("Bake for 30 minutes.")]);
    assert_eq!(r["steps"][1]["pieces"][1], json!({"text": "30 minutes", "seconds": 1800, "upto": 0}), "a duration to start a timer from");
    assert_eq!(r["ingredients"][0], json!({"heading": false, "qty": "1 1/4", "text": "cup flour", "line": "1 1/4 cup flour"}));
    // scaled and converted by the server: the app does no arithmetic
    let (_, big) = b.get("recipe/R1?scale=2&units=metric").await;
    assert_eq!((&big["ingredients"][0], &big["scale"], &big["units"]), (&json!({"heading": false, "qty": "590", "text": "ml flour", "line": "1 1/4 cup flour"}), &json!(2.0), &json!("metric")));
    assert_eq!(big["ingredients"][1]["qty"], "4");
    assert_eq!(b.get("recipe/R1?scale=nonsense").await.1["scale"], 1.0, "an unreadable scale is the recipe as it is");
    // the photo: greyscale PNG, as a data address the app can show
    let (code, p) = b.get("photo/R1?size=s").await;
    assert_eq!(code, 200);
    use base64::Engine;
    let png = base64::engine::general_purpose::STANDARD.decode(p["data"].as_str().unwrap().strip_prefix("data:image/png;base64,").unwrap()).unwrap();
    let img = image::load_from_memory(&png).unwrap();
    assert_eq!((img.width(), img.color()), (160, image::ColorType::L8));
    assert_eq!(b.get("photo/R2").await.0, 404);
    assert_eq!(b.get("recipe/nope").await.0, 404);
    // marks stay on the server and nothing is sent to Paprika
    assert_eq!(b.ok("recipe/mark", json!({"uid": "R1", "ingredient": 1})).await["marks"], json!({"crossed": [1], "step": null}));
    assert_eq!(b.get("recipe/R1").await.1["marks"], json!({"crossed": [1], "step": null}));
    assert_eq!(b.post("recipe/mark", json!({"uid": "nope", "step": 0})).await.0, 404);
    assert!(b.fake.lock().uploads.is_empty(), "reading recipes writes nothing to Paprika");
    // the state tells the app the library's version
    assert!(b.get("state").await.1["recipes"]["version"].as_u64().is_some());
    // nothing changed: the next check asks for no recipe; a changed recipe is the only one fetched again
    let r = b.app.paprika.runner("cook").unwrap();
    b.fake.lock().recipe_calls.clear();
    r.core.lock().state.checked -= 10.0;
    b.ok("refresh", json!({})).await;
    assert!(b.fake.lock().recipe_calls.is_empty(), "{:?}", b.fake.lock().recipe_calls);
    {
        let mut f = b.fake.lock();
        let r2 = f.recipes.get_mut("R2").unwrap();
        r2["hash"] = json!("h2b");
        r2["name"] = json!("Bread, better");
        *f.counters.entry("recipes").or_default() += 1;
    }
    r.core.lock().state.checked -= 10.0;
    b.ok("refresh", json!({})).await;
    assert_eq!(b.fake.lock().recipe_calls, ["index", "R2"]);
    assert_eq!(b.get("recipe/R2").await.1["name"], "Bread, better");
    // kept on disk: the recipes and the photo
    let dir = b.app.st.user_path("cook").unwrap().join("paprika");
    assert!(dir.join("recipes.json").exists() && dir.join("photos/R1-l.png").exists());
}

#[tokio::test]
async fn timers_are_kept_on_the_server_and_never_reach_paprika() {
    let b = Bench::start().await;
    let v0 = b.get("state").await.1["timers"]["version"].as_u64().unwrap();
    let made = b.ok("timers/add", json!({"name": "Step 2", "recipe": "R1", "step": 1, "seconds": 90})).await;
    let id = made["timers"][0]["id"].as_u64().unwrap();
    assert_eq!((&made["timers"][0]["running"], &made["timers"][0]["left"]), (&json!(false), &json!(90_000)));
    let started = b.ok("timers/start", json!({"id": id})).await;
    assert_eq!(started["timers"][0]["running"], true);
    assert!(started["timers"][0]["left"].as_i64().unwrap() <= 90_000);
    let (_, listed) = b.get("timers").await;
    assert_eq!(listed["timers"].as_array().unwrap().len(), 1);
    assert!(b.get("state").await.1["timers"]["version"].as_u64().unwrap() > v0, "the state tells the app the timers changed");
    assert_eq!(b.post("timers/start", json!({"id": 999})).await.0, 404);
    assert_eq!(b.post("timers/add", json!({"seconds": 0})).await.0, 400);
    assert_eq!(b.post("timers/nonsense", json!({})).await.0, 400);
    b.ok("timers/remove", json!({"id": id})).await;
    assert_eq!(b.get("timers").await.1["timers"], json!([]));
    assert!(b.fake.lock().uploads.is_empty(), "nothing went to Paprika");
}

#[tokio::test]
async fn a_recipe_goes_onto_a_grocery_list_without_what_the_pantry_has() {
    let fake = fake();
    with_recipes(&fake);
    // butter is in stock in the fake pantry
    fake.lock().recipes.get_mut("R1").unwrap()["ingredients"] = json!("1 1/4 cup flour\n2 eggs, beaten\n2 tbsp butter, softened");
    let b = Bench::start_with(fake).await;
    b.loaded().await;
    for _ in 0..100 {
        if b.get("recipe/R1").await.0 == 200 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let (code, plan) = b.get("recipe/R1/groceries?list=L2").await;
    assert_eq!(code, 200, "{plan}");
    assert_eq!(plan["list"], "L2");
    assert!(plan["lists"].as_array().unwrap().len() >= 2);
    let items = plan["items"].as_array().unwrap();
    assert_eq!(items.iter().map(|i| i["line"].as_str().unwrap()).collect::<Vec<_>>(), ["1 1/4 cup flour", "2 eggs, beaten", "2 tbsp butter, softened"]);
    assert_eq!(items[0]["name"], "flour");
    assert_eq!(items[1]["name"], "eggs");
    assert_eq!((&items[2]["name"], &items[2]["pantry"], &items[2]["pick"], &items[2]["aisle"]), (&json!("butter"), &json!(true), &json!(false), &json!("Dairy")), "in the pantry: unticked");
    assert_eq!(items[0]["pick"], true);
    let v = b.ok("recipe/groceries", json!({"uid": "R1", "list": "L2", "items": [items[1]["i"].clone()], "scale": "2"})).await;
    assert!(v["summary"].as_str().unwrap().contains("1 added from a recipe"), "{v}");
    let sent = b.uploaded("groceries").await;
    let egg = sent.iter().find(|g| g["name"] == "4 eggs, beaten").expect("the scaled line goes onto the list");
    assert_eq!((&egg["list_uid"], &egg["ingredient"], &egg["recipe"], &egg["recipe_uid"]), (&json!("L2"), &json!("eggs"), &json!("Test pie"), &json!("R1")));
    assert_eq!(b.post("recipe/groceries", json!({"uid": "R1", "list": "nope", "items": [0]})).await.0, 404);
    assert_eq!(b.post("recipe/groceries", json!({"uid": "nope", "list": "L2", "items": [0]})).await.0, 404);
}

#[tokio::test]
async fn a_recipe_s_lines_go_onto_a_new_list_named_after_it_made_before_them() {
    let fake = fake();
    with_recipes(&fake);
    fake.lock().lists.insert("grocerylists", vec![json!({"uid": "L1", "name": "Groceries", "is_default": true, "order_flag": 5, "reminders_list": "Shopping"})]);
    let b = Bench::start_with(fake).await;
    b.loaded().await;
    for _ in 0..100 {
        if b.get("recipe/R1").await.0 == 200 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let v = b.ok("recipe/groceries", json!({"uid": "R1", "newList": true, "items": [0]})).await;
    let made = v["list"].as_str().unwrap().to_string();
    assert_ne!(made, "L1");
    let lists = b.uploaded("grocerylists").await;
    assert_eq!(lists.len(), 1);
    let list = &lists[0];
    assert_eq!((&list["uid"], &list["name"], &list["is_default"], &list["order_flag"], &list["reminders_list"]), (&json!(made), &json!("Test pie"), &json!(false), &json!(6), &json!("")), "{list}");
    let sent = b.uploaded("groceries").await;
    assert!(sent.iter().any(|g| g["list_uid"] == json!(made) && g["name"] == "1 1/4 cup flour"), "{sent:?}");
    assert!(v["state"]["sections"].as_array().unwrap().iter().any(|x| x["key"] == json!(made) && x["title"] == "Test pie"), "the new list shows at once");

    // the same recipe again: the list it has is used, no second one is made
    let again = b.ok("recipe/groceries", json!({"uid": "R1", "newList": true, "items": [1]})).await;
    assert_eq!(again["list"], json!(made));
    b.uploaded("groceries").await;
    assert!(b.fake.lock().uploads.iter().all(|(k, _)| *k != "grocerylists"), "no second list");
}

#[tokio::test]
async fn a_small_edit_is_saved_to_paprika_with_a_new_hash() {
    let fake = fake();
    with_recipes(&fake);
    let b = Bench::start_with(fake).await;
    b.loaded().await;
    for _ in 0..100 {
        if b.get("recipe/R2").await.0 == 200 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    // a change on the phone meanwhile is kept: the server reads the recipe again before it edits
    b.fake.lock().recipes.get_mut("R2").unwrap()["notes"] = json!("from the phone");
    let v = b.ok("recipe/edit", json!({"uid": "R2", "field": "step", "i": 0, "was": "Knead.", "value": "Knead well."})).await;
    assert_eq!(v["recipe"]["steps"][0]["text"], "Knead well.", "{v}");
    let saved = b.uploaded("recipe").await;
    assert_eq!((&saved[0]["directions"], &saved[0]["notes"], &saved[0]["name"]), (&json!("Knead well."), &json!("from the phone"), &json!("Bread")));
    assert!(saved[0]["hash"].as_str().is_some_and(|h| h != "h2"), "a new hash");
    assert!(saved[0].get("photo_url").is_none());
    assert!(b.fake.lock().notified > 0, "Paprika's apps are told");

    let v = b.ok("recipe/edit", json!({"uid": "R2", "field": "pinned", "value": true})).await;
    assert_eq!(v["recipe"]["pinned"], true);
    let (_, pinned) = b.get("recipes?view=pinned").await;
    assert_eq!(pinned["recipes"].as_array().map(|r| r.iter().map(|x| x["uid"].clone()).collect::<Vec<_>>()), Some(vec![json!("R2")]), "{pinned}");
    let v = b.ok("recipe/edit", json!({"uid": "R2", "field": "categories", "value": ["C1"]})).await;
    assert_eq!(v["recipe"]["categories"], json!(["Desserts"]));
    let was = b.get("recipe/R2").await.1["ingredients"][0]["line"].clone();
    assert_eq!(was, "500 g flour", "the app names the line as the answer gives it");
    let v = b.ok("recipe/edit", json!({"uid": "R2", "field": "ingredient", "i": 0, "was": was, "value": "600 g flour", "scale": "2"})).await;
    assert_eq!(v["recipe"]["ingredients"][0]["qty"], "1200", "answered at the scale the app shows");
    assert_eq!(b.fake.lock().recipes["R2"]["ingredients"], "600 g flour", "saved as written");

    assert_eq!(b.post("recipe/edit", json!({"uid": "R2", "field": "rating", "value": 9})).await.0, 400);
    assert_eq!(b.post("recipe/edit", json!({"uid": "R2", "field": "categories", "value": ["C9"]})).await.0, 409);
    assert_eq!(b.post("recipe/edit", json!({"uid": "R1", "field": "step", "i": 0, "was": "x", "value": "x"})).await.0, 409, "formatted directions are left to Paprika");
    assert_eq!(b.post("recipe/edit", json!({"uid": "nope", "field": "rating", "value": 1})).await.0, 404);

    // a line added on a phone since the app read the recipe: the line the app named is no longer at its index
    b.fake.lock().recipes.get_mut("R2").unwrap()["ingredients"] = json!("1 tsp salt\n600 g flour");
    let (code, v) = b.post("recipe/edit", json!({"uid": "R2", "field": "ingredient", "i": 0, "was": "600 g flour", "value": ""})).await;
    assert_eq!(code, 409, "{v}");
    assert_eq!(b.fake.lock().recipes["R2"]["ingredients"], "1 tsp salt\n600 g flour", "nothing was saved");
    assert_eq!(b.post("recipe/edit", json!({"uid": "R2", "field": "ingredient", "i": 0, "value": ""})).await.0, 400, "the line as shown is needed");
}

#[tokio::test]
async fn disconnecting_sends_what_was_not_sent_yet_or_refuses() {
    let b = Bench::start().await;
    let r = b.app.paprika.by_token(&b.token).unwrap();
    // Paprika fails: a tick stays queued, and disconnecting refuses rather than drop it
    b.fake.lock().failing = 1000;
    b.ok("toggle", json!({"section": "L1", "uid": "G1", "value": true})).await;
    assert_eq!(r.core.lock().pending_count(), 1);
    let (code, v) = b.ui("DELETE", "", json!({})).await;
    assert_eq!(code, 409, "{v}");
    assert!(v.to_string().contains("1 change made on the reMarkable is not in Paprika yet"), "{v}");
    assert!(b.app.paprika.by_token(&b.token).is_some(), "still connected");
    // Paprika answers again: the tick is sent, then the account is disconnected
    b.fake.lock().failing = 0;
    let (code, v) = b.ui("DELETE", "", json!({})).await;
    assert_eq!(code, 200, "{v}");
    assert!(b.fake.lock().uploads.iter().any(|(k, recs)| *k == "groceries" && recs.iter().any(|g| g["uid"] == "G1" && g["purchased"] == true)));
    assert!(b.app.paprika.by_token(&b.token).is_none());
}

/// The heartbeat goes on once a pace between reads while the sync is healthy, a pause included, and stops after a
/// failed read.
#[tokio::test]
async fn the_heartbeat_beats_between_reads_and_stops_when_a_read_fails() {
    let b = Bench::start().await;
    let r = b.app.paprika.runner("cook").unwrap();
    let (url, hits) = crate::integrations::heartbeat::tests::monitor(200).await;
    r.cfg.lock().heartbeat = url;
    // the runner steps once a second, so a beat is due at every step
    r.beat.set_every(Duration::from_millis(500));
    let reads = b.fake.lock().calls.len();
    tokio::time::sleep(Duration::from_millis(3600)).await;
    let beats = hits.load(std::sync::atomic::Ordering::SeqCst);
    assert!(beats >= 3, "beats between reads: {beats}");
    assert_eq!(b.fake.lock().calls.len(), reads, "with no read due, Paprika is not asked");
    // a deliberate pause is no outage
    r.cfg.lock().paused = true;
    tokio::time::sleep(Duration::from_millis(2200)).await;
    assert!(hits.load(std::sync::atomic::Ordering::SeqCst) > beats, "a pause keeps the beat");
    r.cfg.lock().paused = false;
    // a failed read stops it
    b.fake.lock().failing = 100;
    r.core.lock().state.checked -= 10_000.0;
    // the client tries a failing request again before it gives up
    for _ in 0..600 {
        if r.error.lock().is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(r.error.lock().is_some(), "the read failed");
    assert!(!r.healthy());
    tokio::time::sleep(Duration::from_millis(1200)).await;
    let stopped = hits.load(std::sync::atomic::Ordering::SeqCst);
    tokio::time::sleep(Duration::from_millis(2200)).await;
    assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), stopped, "no beat while the sync fails");
}
