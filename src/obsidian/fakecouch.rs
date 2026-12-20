//! A stand-in for CouchDB, for the tests: the handful of requests the vault code makes (a database's information,
//! documents by id, `_all_docs`, `_changes`, `_bulk_docs`), answered from memory. It keeps one revision of each
//! document and refuses a write that does not name it, which is what the vault code relies on. The flows run against
//! it wherever no real CouchDB is named in RM_TEST_COUCHDB.

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use crate::sync::Mutex;

#[derive(Default)]
struct Db {
    /// id -> the document as stored (with `_rev`; a removed one stays, with `_deleted`)
    docs: BTreeMap<String, Value>,
    /// id -> the sequence of its last change
    changed: HashMap<String, u64>,
    seq: u64,
}

type Dbs = Arc<Mutex<HashMap<String, Db>>>;

fn refused(status: StatusCode, error: &str) -> Response {
    (status, Json(json!({"error": error, "reason": error}))).into_response()
}

impl Db {
    /// Stores `doc` under `id` when it names the current revision (or the document is new or removed).
    fn put(&mut self, id: &str, mut doc: Value) -> Result<String, ()> {
        let current = self.docs.get(id).filter(|d| d["_deleted"] != true).and_then(|d| d["_rev"].as_str()).map(String::from);
        if current.is_some() && doc["_rev"].as_str() != current.as_deref() {
            return Err(());
        }
        let n = self.docs.get(id).and_then(|d| d["_rev"].as_str()).and_then(|r| r.split('-').next()?.parse::<u64>().ok()).unwrap_or(0) + 1;
        let rev = format!("{n}-{}", uuid::Uuid::new_v4().simple());
        doc["_id"] = id.into();
        doc["_rev"] = rev.clone().into();
        self.seq += 1;
        self.changed.insert(id.to_string(), self.seq);
        self.docs.insert(id.to_string(), doc);
        Ok(rev)
    }
}

async fn make_db(State(dbs): State<Dbs>, Path(db): Path<String>) -> Response {
    dbs.lock().entry(db).or_default();
    (StatusCode::CREATED, Json(json!({"ok": true}))).into_response()
}

async fn db_info(State(dbs): State<Dbs>, Path(db): Path<String>) -> Response {
    match dbs.lock().get(&db) {
        Some(d) => Json(json!({"db_name": db, "update_seq": d.seq.to_string()})).into_response(),
        None => refused(StatusCode::NOT_FOUND, "not_found"),
    }
}

async fn get_doc(State(dbs): State<Dbs>, Path((db, id)): Path<(String, String)>) -> Response {
    match dbs.lock().get(&db).and_then(|d| d.docs.get(&id)).filter(|d| d["_deleted"] != true) {
        Some(doc) => Json(doc.clone()).into_response(),
        None => refused(StatusCode::NOT_FOUND, "not_found"),
    }
}

async fn put_doc(State(dbs): State<Dbs>, Path((db, id)): Path<(String, String)>, Json(doc): Json<Value>) -> Response {
    let mut g = dbs.lock();
    let Some(d) = g.get_mut(&db) else { return refused(StatusCode::NOT_FOUND, "not_found") };
    match d.put(&id, doc) {
        Ok(rev) => (StatusCode::CREATED, Json(json!({"ok": true, "id": id, "rev": rev}))).into_response(),
        Err(()) => refused(StatusCode::CONFLICT, "conflict"),
    }
}

async fn get_local(s: State<Dbs>, Path((db, id)): Path<(String, String)>) -> Response {
    get_doc(s, Path((db, format!("_local/{id}")))).await
}

async fn put_local(s: State<Dbs>, Path((db, id)): Path<(String, String)>, doc: Json<Value>) -> Response {
    put_doc(s, Path((db, format!("_local/{id}"))), doc).await
}

/// A key as CouchDB takes it in a query: JSON.
fn key(q: &HashMap<String, String>, name: &str) -> Option<String> {
    q.get(name).and_then(|v| serde_json::from_str::<String>(v).ok())
}

async fn all_docs(State(dbs): State<Dbs>, Path(db): Path<String>, Query(q): Query<HashMap<String, String>>) -> Response {
    let g = dbs.lock();
    let Some(d) = g.get(&db) else { return refused(StatusCode::NOT_FOUND, "not_found") };
    let (from, to) = (key(&q, "startkey"), key(&q, "endkey"));
    let rows: Vec<Value> = d
        .docs
        .iter()
        .filter(|(id, doc)| !id.starts_with("_local/") && doc["_deleted"] != true)
        .filter(|(id, _)| from.as_ref().is_none_or(|f| id.as_str() >= f.as_str()) && to.as_ref().is_none_or(|t| id.as_str() <= t.as_str()))
        .map(|(id, doc)| json!({"id": id, "key": id, "value": {"rev": doc["_rev"]}, "doc": doc}))
        .collect();
    Json(json!({"total_rows": rows.len(), "offset": 0, "rows": rows})).into_response()
}

async fn all_docs_by_key(State(dbs): State<Dbs>, Path(db): Path<String>, Json(body): Json<Value>) -> Response {
    let g = dbs.lock();
    let Some(d) = g.get(&db) else { return refused(StatusCode::NOT_FOUND, "not_found") };
    let rows: Vec<Value> = body["keys"]
        .as_array()
        .map(|a| a.as_slice())
        .unwrap_or(&[])
        .iter()
        .filter_map(|k| k.as_str())
        .map(|id| match d.docs.get(id).filter(|doc| doc["_deleted"] != true) {
            Some(doc) => json!({"id": id, "key": id, "value": {"rev": doc["_rev"]}, "doc": doc}),
            None => json!({"key": id, "error": "not_found"}),
        })
        .collect();
    Json(json!({"total_rows": d.docs.len(), "offset": 0, "rows": rows})).into_response()
}

async fn changes(State(dbs): State<Dbs>, Path(db): Path<String>, Query(q): Query<HashMap<String, String>>) -> Response {
    let since: u64 = q.get("since").and_then(|s| s.split('-').next()?.parse().ok()).unwrap_or(0);
    let limit: usize = q.get("limit").and_then(|l| l.parse().ok()).unwrap_or(usize::MAX);
    let long = q.get("feed").map(String::as_str) == Some("longpoll");
    let wait = std::time::Duration::from_millis(q.get("timeout").and_then(|t| t.parse().ok()).unwrap_or(0));
    let until = std::time::Instant::now() + wait;
    loop {
        {
            let g = dbs.lock();
            let Some(d) = g.get(&db) else { return refused(StatusCode::NOT_FOUND, "not_found") };
            let mut found: Vec<(&String, &u64)> = d.changed.iter().filter(|(id, seq)| **seq > since && !id.starts_with("_local/")).collect();
            found.sort_by_key(|(_, seq)| **seq);
            if !found.is_empty() || !long || std::time::Instant::now() >= until {
                let results: Vec<Value> = found
                    .into_iter()
                    .take(limit)
                    .map(|(id, seq)| {
                        let doc = &d.docs[id];
                        let mut row = json!({"seq": seq.to_string(), "id": id, "changes": [{"rev": doc["_rev"]}]});
                        if q.get("include_docs").map(String::as_str) == Some("true") {
                            row["doc"] = doc.clone();
                        }
                        if doc["_deleted"] == true {
                            row["deleted"] = true.into();
                        }
                        row
                    })
                    .collect();
                let last = results.last().and_then(|r| r["seq"].as_str()).map(String::from).unwrap_or_else(|| d.seq.to_string());
                return Json(json!({"results": results, "last_seq": last})).into_response();
            }
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
}

async fn bulk_docs(State(dbs): State<Dbs>, Path(db): Path<String>, Json(body): Json<Value>) -> Response {
    let mut g = dbs.lock();
    let Some(d) = g.get_mut(&db) else { return refused(StatusCode::NOT_FOUND, "not_found") };
    let out: Vec<Value> = body["docs"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .map(|doc| {
            let id = doc["_id"].as_str().unwrap_or_default().to_string();
            match d.put(&id, doc) {
                Ok(rev) => json!({"ok": true, "id": id, "rev": rev}),
                Err(()) => json!({"id": id, "error": "conflict", "reason": "Document update conflict."}),
            }
        })
        .collect();
    (StatusCode::CREATED, Json(json!(out))).into_response()
}

/// Starts the stand-in on a free port of this computer. Returns its address.
pub async fn start() -> String {
    let dbs: Dbs = Default::default();
    let app = Router::new()
        .route("/{db}", get(db_info).put(make_db))
        .route("/{db}/_all_docs", get(all_docs).post(all_docs_by_key))
        .route("/{db}/_changes", get(changes))
        .route("/{db}/_bulk_docs", post(bulk_docs))
        .route("/{db}/_local/{id}", get(get_local).put(put_local))
        .route("/{db}/{id}", get(get_doc).put(put_doc))
        .with_state(dbs);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    format!("http://{addr}")
}
