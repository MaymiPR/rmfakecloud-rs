//! A small client for Paprika's Cloud Sync API. The API is not published; the addresses and record shapes are the
//! ones the community wrote down (aarons22/paprika-tools, smartflutist661/paprika) and rmPaprika's server used.
//! Groceries, grocery lists and aisles are under `/v2/sync/`; Paprika 4 keeps the pantry under `/v3/sync/`. A write
//! is a gzip-compressed JSON array in the multipart field `data`.

use crate::integrations::net;
use base64::Engine;
use serde_json::Value;
use std::io::{Read, Write};
use std::path::PathBuf;
use crate::sync::Mutex;
use std::time::Duration;

pub const DEFAULT_API: &str = "https://www.paprikaapp.com/api";
const AGENT: &str = "Paprika 3/3.8.2 (com.hindsightlabs.paprika.ios.v3; build:71; iOS 18.1.1) Alamofire/5.2.2";

#[derive(Debug)]
pub enum Error {
    /// HTTP 429: Paprika wants fewer requests for a while.
    RateLimited,
    /// Paprika refused the e-mail address and password.
    Login(String),
    Other(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::RateLimited => write!(f, "Paprika says too many requests"),
            Error::Login(m) | Error::Other(m) => write!(f, "{m}"),
        }
    }
}

pub struct Client {
    api: String,
    email: String,
    password: String,
    token: Mutex<Option<String>>,
    /// where the session token is kept between starts; None: not kept
    token_file: Option<PathBuf>,
    http: reqwest::Client,
    /// the photos' addresses come from the recipes: only what the account's integrations may reach
    photos: Result<reqwest::Client, String>,
    reach: net::Reach,
    /// the wait before a failed request is tried again, times the attempt's number
    pub retry: Duration,
}

/// The most of an answer that is read, as it comes and once unpacked. A library of a few thousand recipes is a
/// small part of this.
const MAX_ANSWER: usize = 32 << 20;
const MAX_PLAIN: u64 = 64 << 20;
/// The most of a recipe's photo that is read.
const MAX_PHOTO: usize = 20 << 20;
/// The longest a photo may take.
const PHOTO_TIME: Duration = Duration::from_secs(60);

/// A failed request's words and those of its causes (the network check's refusal is one), without the address.
fn reasons(e: reqwest::Error) -> String {
    let e = e.without_url();
    let mut out = e.to_string();
    let mut cause = std::error::Error::source(&e);
    while let Some(c) = cause {
        out = format!("{out}: {c}");
        cause = c.source();
    }
    out
}

/// Why a body was not read whole.
enum Cut {
    /// it passed the cap; reading stopped there
    TooLarge,
    /// the connection ended or timed out before the end
    Short(reqwest::Error),
}

/// Reads a body as it comes and stops as soon as it passes `cap` bytes, so an endless answer costs no more memory
/// than the cap. The request's timeout bounds the time it takes.
async fn read_capped(mut resp: reqwest::Response, cap: usize) -> Result<Vec<u8>, Cut> {
    if resp.content_length().is_some_and(|n| n > cap as u64) {
        return Err(Cut::TooLarge);
    }
    let mut out = Vec::new();
    while let Some(chunk) = resp.chunk().await.map_err(Cut::Short)? {
        if out.len() + chunk.len() > cap {
            return Err(Cut::TooLarge);
        }
        out.extend_from_slice(&chunk);
    }
    Ok(out)
}

/// The JSON of an answer, gzip-compressed or not. None when it cannot be read or unpacks to more than the cap.
fn decode(raw: &[u8]) -> Option<Value> {
    if raw.starts_with(&[0x1f, 0x8b]) {
        let mut plain = Vec::new();
        if flate2::read::GzDecoder::new(raw).take(MAX_PLAIN + 1).read_to_end(&mut plain).is_ok() {
            return (plain.len() as u64 <= MAX_PLAIN).then(|| serde_json::from_slice(&plain).ok()).flatten();
        }
    }
    serde_json::from_slice(raw).ok()
}

impl Client {
    /// `api` is the operator's (RM_PAPRIKA_API or Paprika's own); `reach` is what the account's integrations may
    /// reach, for the photos' addresses.
    pub fn new(api: &str, email: &str, password: &str, token_file: Option<PathBuf>, reach: net::Reach) -> Client {
        let token = token_file.as_ref().and_then(|f| std::fs::read_to_string(f).ok()).map(|t| t.trim().to_string()).filter(|t| !t.is_empty());
        Client { api: api.trim_end_matches('/').to_string(), email: email.to_string(), password: password.to_string(), token: Mutex::new(token), token_file, http: reqwest::Client::new(), photos: net::client(false, reach, PHOTO_TIME).map_err(|e| e.to_string()), reach, retry: Duration::from_secs(5) }
    }

    /// One request: the status and the decoded body. A server error, no answer or an answer cut short is tried again
    /// three times; a 200 whose body is not JSON is an error, never an empty list.
    async fn send(&self, method: reqwest::Method, path: &str, body: Option<(Vec<u8>, String)>, auth: Option<String>) -> Result<(u16, Value), Error> {
        for attempt in 1..=4u32 {
            let mut req = self.http.request(method.clone(), format!("{}{path}", self.api)).header("User-Agent", AGENT).timeout(Duration::from_secs(60));
            if let Some(a) = &auth {
                req = req.header("Authorization", a);
            }
            req = match &body {
                Some((data, kind)) => req.header("Content-Type", kind).body(data.clone()),
                None if method == reqwest::Method::POST => req.body(Vec::new()),
                None => req,
            };
            let failure = match req.send().await {
                Ok(resp) => {
                    let status = resp.status().as_u16();
                    if status < 500 || attempt == 4 {
                        match read_capped(resp, MAX_ANSWER).await {
                            Ok(raw) if status == 200 => match decode(&raw) {
                                Some(value) => return Ok((status, value)),
                                None => return Err(Error::Other(format!("Paprika's answer for {path} could not be read"))),
                            },
                            Ok(raw) => return Ok((status, serde_json::json!({"error": String::from_utf8_lossy(&raw).chars().take(300).collect::<String>()}))),
                            // asking again would only read as much again
                            Err(Cut::TooLarge) => return Err(Error::Other(format!("Paprika's answer for {path} is larger than {} MB", MAX_ANSWER >> 20))),
                            Err(Cut::Short(e)) if attempt == 4 => return Err(Error::Other(format!("Paprika's answer for {path} was cut short: {}", e.without_url()))),
                            Err(Cut::Short(e)) => e.without_url().to_string(),
                        }
                    } else {
                        format!("HTTP {status}")
                    }
                }
                Err(e) => e.without_url().to_string(),
            };
            if attempt == 4 {
                return Err(Error::Other(format!("no answer from Paprika for {path}: {failure}")));
            }
            tokio::time::sleep(self.retry * attempt).await;
        }
        unreachable!()
    }

    /// Signs in and keeps the session token. The password goes to Paprika only and is never part of a message.
    pub async fn login(&self) -> Result<(), Error> {
        let form = format!("email={}&password={}", urlencoding::encode(&self.email), urlencoding::encode(&self.password));
        let basic = base64::engine::general_purpose::STANDARD.encode(format!("{}:{}", self.email, self.password));
        let (status, body) = self.send(reqwest::Method::POST, "/v1/account/login/", Some((form.into_bytes(), "application/x-www-form-urlencoded".into())), Some(format!("Basic {basic}"))).await?;
        if status == 429 {
            return Err(Error::RateLimited);
        }
        let Some(token) = body.pointer("/result/token").and_then(Value::as_str).filter(|t| !t.is_empty()) else {
            return Err(if status >= 500 { Error::Other(format!("Paprika's sign-in answered HTTP {status}")) } else { Error::Login(format!("Paprika refused the e-mail address or password (HTTP {status})")) });
        };
        *self.token.lock() = Some(token.to_string());
        if let Some(f) = &self.token_file {
            // write_atomic makes it 0600
            let _ = crate::storage::write_atomic(f, token.as_bytes());
        }
        Ok(())
    }

    /// A request with the kept token, signing in again once when it has expired.
    async fn call(&self, method: reqwest::Method, path: &str, body: Option<(Vec<u8>, String)>) -> Result<Value, Error> {
        if self.token.lock().is_none() {
            self.login().await?;
        }
        let bearer = || self.token.lock().as_ref().map(|t| format!("Bearer {t}"));
        let (mut status, mut value) = self.send(method.clone(), path, body.clone(), bearer()).await?;
        if status == 401 {
            self.login().await?;
            (status, value) = self.send(method.clone(), path, body, bearer()).await?;
        }
        match status {
            200 => Ok(value.get_mut("result").map(Value::take).unwrap_or(Value::Null)),
            429 => Err(Error::RateLimited),
            _ => Err(Error::Other(format!("Paprika answered {method} {path} with HTTP {status} {}", value["error"].as_str().unwrap_or("").chars().take(120).collect::<String>()).trim().to_string())),
        }
    }

    async fn list(&self, path: &str) -> Result<Vec<Value>, Error> {
        match self.call(reqwest::Method::GET, path, None).await? {
            Value::Array(a) => Ok(a),
            // kept lists are never replaced by nothing because an answer had another shape
            _ => Err(Error::Other(format!("Paprika's answer for {path} is not a list"))),
        }
    }

    async fn upload<T: serde::Serialize + ?Sized>(&self, path: &str, records: &T) -> Result<(), Error> {
        let boundary = uuid::Uuid::new_v4().simple().to_string();
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        gz.write_all(&serde_json::to_vec(records).unwrap_or_default()).map_err(|e| Error::Other(e.to_string()))?;
        let payload = gz.finish().map_err(|e| Error::Other(e.to_string()))?;
        let mut body = format!("--{boundary}\r\nContent-Disposition: form-data; name=\"data\"; filename=\"data\"\r\nContent-Type: application/octet-stream\r\n\r\n").into_bytes();
        body.extend_from_slice(&payload);
        body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
        self.call(reqwest::Method::POST, path, Some((body, format!("multipart/form-data; boundary={boundary}")))).await.map(|_| ())
    }

    /// The change counters: one small request that says which lists changed.
    pub async fn status(&self) -> Result<Value, Error> {
        match self.call(reqwest::Method::GET, "/v2/sync/status/", None).await? {
            v @ Value::Object(_) => Ok(v),
            _ => Err(Error::Other("Paprika's answer for /v2/sync/status/ has no change counters".into())),
        }
    }

    /// One of the lists, by the name the model gives it.
    pub async fn part(&self, part: &str) -> Result<Vec<Value>, Error> {
        self.list(match part {
            "grocery_lists" => "/v2/sync/grocerylists/",
            "groceries" => "/v2/sync/groceries/",
            "aisles" => "/v2/sync/groceryaisles/",
            "pantry" => "/v3/sync/pantry/",
            // Paprika's own ingredient-to-aisle list, the one its apps file new items with
            _ => "/v2/sync/groceryingredients/",
        })
        .await
    }

    pub async fn save_grocery_lists(&self, records: &[Value]) -> Result<(), Error> {
        self.upload("/v2/sync/grocerylists/", records).await
    }

    pub async fn save_groceries(&self, records: &[Value]) -> Result<(), Error> {
        self.upload("/v2/sync/groceries/", records).await
    }

    /// Whole pantry records; `"deleted": true` removes one.
    pub async fn save_pantry(&self, records: &[Value]) -> Result<(), Error> {
        self.upload("/v3/sync/pantry/", records).await
    }

    /// Saves one whole recipe, the way Paprika's apps do after an edit: the gzip-compressed recipe in `data`. Its
    /// `hash` must be new, or the apps keep their copy.
    pub async fn save_recipe(&self, uid: &str, recipe: &Value) -> Result<(), Error> {
        self.upload(&format!("/v2/sync/recipe/{}/", urlencoding::encode(uid)), recipe).await
    }

    /// Every recipe's uid and hash; a recipe itself is one request of its own.
    pub async fn recipe_index(&self) -> Result<Vec<Value>, Error> {
        self.list("/v2/sync/recipes/").await
    }

    /// One whole recipe. Its `photo_url` is a signed address that works for a few hours.
    pub async fn recipe(&self, uid: &str) -> Result<Value, Error> {
        let path = format!("/v2/sync/recipe/{}/", urlencoding::encode(uid));
        match self.call(reqwest::Method::GET, &path, None).await? {
            v @ Value::Object(_) => Ok(v),
            _ => Err(Error::Other(format!("Paprika's answer for {path} is not a recipe"))),
        }
    }

    pub async fn categories(&self) -> Result<Vec<Value>, Error> {
        self.list("/v2/sync/categories/").await
    }

    /// Paprika 4's cookbooks; none for an account without them.
    pub async fn cookbooks(&self) -> Result<Vec<Value>, Error> {
        match self.list("/v3/sync/cookbooks/").await {
            Err(Error::Other(_)) => Ok(Vec::new()),
            other => other,
        }
    }

    /// A recipe's photo from its signed address: a plain download, without Paprika's session.
    pub async fn photo(&self, url: &str) -> Result<Vec<u8>, Error> {
        if !(url.starts_with("https://") || url.starts_with("http://")) {
            return Err(Error::Other("a photo address that is not http".into()));
        }
        net::check_url(url, self.reach).map_err(|e| Error::Other(format!("the photo was not fetched: {e}")))?;
        let http = self.photos.as_ref().map_err(|e| Error::Other(format!("the photo was not fetched: {e}")))?;
        let resp = http.get(url).send().await.map_err(|e| Error::Other(format!("the photo did not come: {}", reasons(e))))?;
        if resp.status().as_u16() != 200 {
            return Err(Error::Other(format!("the photo answered HTTP {}", resp.status().as_u16())));
        }
        match read_capped(resp, MAX_PHOTO).await {
            Ok(bytes) => Ok(bytes),
            Err(Cut::TooLarge) => Err(Error::Other(format!("the photo is larger than {} MB", MAX_PHOTO >> 20))),
            Err(Cut::Short(e)) => Err(Error::Other(format!("the photo was cut short: {}", e.without_url()))),
        }
    }

    /// Asks Paprika's apps to fetch changes now instead of at their next sync.
    pub async fn notify(&self) -> Result<(), Error> {
        self.call(reqwest::Method::POST, "/v2/sync/notify/", None).await.map(|_| ())
    }
}
