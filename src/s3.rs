//! Optional S3-compatible mirror of the sync data (MinIO, AWS S3, …).
//!
//! The local data directory stays the working store, so syncing never waits on, or fails because of,
//! the object store. This is the client; what goes to the bucket, and the restore, are in `s3_backup`.
//! A blob a device asks for that is missing locally is fetched from the bucket.
//!
//! Keys are the paths below DATADIR (`users/<uid>/sync/<hash>`), with `RM_S3_PREFIX` in front.

use anyhow::{anyhow, bail, Result};
use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};
use std::path::Path;
use std::time::Duration;

/// The largest object fetched from the bucket: the largest upload the server takes.
const MAX_OBJECT: u64 = crate::api::MAX_REQUEST_SIZE as u64;

const UNSIGNED: &str = "UNSIGNED-PAYLOAD";

#[derive(Clone, Debug)]
pub struct S3Config {
    pub endpoint: String,
    pub bucket: String,
    pub region: String,
    pub access_key: String,
    pub secret_key: String,
    pub prefix: String,
}

impl S3Config {
    /// None when `RM_S3_ENDPOINT` is not set.
    pub fn from_env() -> Result<Option<S3Config>> {
        let get = |k: &str| std::env::var(k).unwrap_or_default();
        let endpoint = get("RM_S3_ENDPOINT");
        if endpoint.is_empty() {
            return Ok(None);
        }
        let cfg = S3Config {
            endpoint: endpoint.trim_end_matches('/').to_string(),
            bucket: get("RM_S3_BUCKET"),
            region: Some(get("RM_S3_REGION")).filter(|r| !r.is_empty()).unwrap_or_else(|| "us-east-1".into()),
            access_key: get("RM_S3_ACCESS_KEY"),
            secret_key: get("RM_S3_SECRET_KEY"),
            prefix: get("RM_S3_PREFIX").trim_matches('/').to_string(),
        };
        if cfg.bucket.is_empty() || cfg.access_key.is_empty() || cfg.secret_key.is_empty() {
            bail!("RM_S3_ENDPOINT is set, RM_S3_BUCKET, RM_S3_ACCESS_KEY and RM_S3_SECRET_KEY are needed too");
        }
        if !cfg.endpoint.starts_with("http://") && !cfg.endpoint.starts_with("https://") {
            bail!("RM_S3_ENDPOINT must start with http:// or https://");
        }
        Ok(Some(cfg))
    }
}

fn hmac(key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut m = Hmac::<Sha256>::new_from_slice(key).expect("hmac accepts any key length");
    m.update(data);
    m.finalize().into_bytes().to_vec()
}

/// Percent-encoding as SigV4 wants it: everything but unreserved characters; `/` is kept in paths.
fn uri_encode(s: &str, keep_slash: bool) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            b'/' if keep_slash => out.push('/'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// AWS Signature Version 4. `headers` are (lower case name, value) and must include `host`.
#[allow(clippy::too_many_arguments)]
pub fn sign_v4(method: &str, path: &str, query: &[(&str, &str)], headers: &[(&str, &str)], payload_hash: &str, amz_date: &str, region: &str, access_key: &str, secret_key: &str) -> String {
    let mut hs: Vec<(&str, &str)> = headers.to_vec();
    hs.sort();
    let mut q: Vec<(String, String)> = query.iter().map(|(k, v)| (uri_encode(k, false), uri_encode(v, false))).collect();
    q.sort();
    let canonical_query = q.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("&");
    let canonical_headers: String = hs.iter().map(|(k, v)| format!("{k}:{}\n", v.trim())).collect();
    let signed_headers = hs.iter().map(|(k, _)| *k).collect::<Vec<_>>().join(";");
    let canonical = format!("{method}\n{}\n{canonical_query}\n{canonical_headers}\n{signed_headers}\n{payload_hash}", uri_encode(path, true));
    let date = &amz_date[..8];
    let scope = format!("{date}/{region}/s3/aws4_request");
    let to_sign = format!("AWS4-HMAC-SHA256\n{amz_date}\n{scope}\n{}", hex::encode(Sha256::digest(canonical.as_bytes())));
    let key = hmac(&hmac(&hmac(&hmac(format!("AWS4{secret_key}").as_bytes(), date.as_bytes()), region.as_bytes()), b"s3"), b"aws4_request");
    let signature = hex::encode(hmac(&key, to_sign.as_bytes()));
    format!("AWS4-HMAC-SHA256 Credential={access_key}/{scope},SignedHeaders={signed_headers},Signature={signature}")
}

pub struct S3 {
    cfg: S3Config,
    client: reqwest::Client,
    host: String,
    /// The size of each part of a multipart upload (S3 wants at least 5 MiB but for the last).
    pub part_size: usize,
}

/// Parts of 16 MiB: at most 10,000 parts make 160 GB, past the largest tablet backup.
pub const PART_SIZE: usize = 16 << 20;

impl S3 {
    pub fn new(cfg: S3Config) -> Result<S3> {
        let host = cfg.endpoint.split("://").nth(1).unwrap_or("").split('/').next().unwrap_or("").to_string();
        Ok(S3 { cfg, host, client: reqwest::Client::builder().connect_timeout(Duration::from_secs(15)).build()?, part_size: PART_SIZE })
    }

    pub fn key(&self, relative: &str) -> String {
        if self.cfg.prefix.is_empty() {
            relative.to_string()
        } else {
            format!("{}/{relative}", self.cfg.prefix)
        }
    }

    /// A signed request for `key` (path-style addressing, which every S3 implementation accepts).
    fn request(&self, method: reqwest::Method, key: &str, query: &[(&str, &str)]) -> reqwest::RequestBuilder {
        let path = if key.is_empty() { format!("/{}", self.cfg.bucket) } else { format!("/{}/{key}", self.cfg.bucket) };
        let amz_date = chrono::Utc::now().format("%Y%m%dT%H%M%SZ").to_string();
        let headers = [("host", self.host.as_str()), ("x-amz-content-sha256", UNSIGNED), ("x-amz-date", amz_date.as_str())];
        let auth = sign_v4(method.as_str(), &path, query, &headers, UNSIGNED, &amz_date, &self.cfg.region, &self.cfg.access_key, &self.cfg.secret_key);
        let mut url = format!("{}{}", self.cfg.endpoint, uri_encode(&path, true));
        if !query.is_empty() {
            let q: Vec<String> = query.iter().map(|(k, v)| format!("{}={}", uri_encode(k, false), uri_encode(v, false))).collect();
            url = format!("{url}?{}", q.join("&"));
        }
        self.client.request(method, url).header("x-amz-content-sha256", UNSIGNED).header("x-amz-date", amz_date).header("authorization", auth)
    }

    pub async fn put_file(&self, key: &str, path: &Path) -> Result<()> {
        // sent from the file as it is read, with its length, rather than read whole first
        let file = tokio::fs::File::open(path).await?;
        let len = file.metadata().await?.len();
        let body = reqwest::Body::wrap_stream(tokio_util::io::ReaderStream::new(file));
        let resp = self.request(reqwest::Method::PUT, key, &[]).header("content-length", len).body(body).timeout(Duration::from_secs(600)).send().await?;
        if !resp.status().is_success() {
            bail!("s3 PUT {key}: {}", resp.status());
        }
        Ok(())
    }

    /// Downloads `key` to `path` (atomically). Ok(false) when the bucket does not have it.
    pub async fn get_to_file(&self, key: &str, path: &Path) -> Result<bool> {
        let resp = self.request(reqwest::Method::GET, key, &[]).timeout(Duration::from_secs(600)).send().await?;
        if resp.status().as_u16() == 404 {
            return Ok(false);
        }
        if !resp.status().is_success() {
            bail!("s3 GET {key}: {}", resp.status());
        }
        // written to a file beside it as it arrives, then put in place
        use futures::StreamExt;
        use tokio::io::AsyncWriteExt;
        let dir = path.parent().ok_or_else(|| anyhow!("no parent"))?;
        tokio::fs::create_dir_all(dir).await?;
        let tmp = dir.join(format!(".tmp-{}", uuid::Uuid::new_v4()));
        let written = async {
            let mut f = tokio::fs::File::create(&tmp).await?;
            let mut body = resp.bytes_stream();
            let mut n: u64 = 0;
            while let Some(chunk) = body.next().await {
                let chunk = chunk?;
                n += chunk.len() as u64;
                if n > MAX_OBJECT {
                    bail!("s3 GET {key}: larger than {} MB", MAX_OBJECT >> 20);
                }
                f.write_all(&chunk).await?;
            }
            f.sync_all().await?;
            drop(f);
            tokio::fs::rename(&tmp, path).await?;
            Ok(())
        }
        .await;
        if written.is_err() {
            let _ = tokio::fs::remove_file(&tmp).await;
        }
        written.map(|()| true)
    }

    /// The configured prefix with its slash ("" when there is none): what `list` keys start with.
    pub fn key_prefix(&self) -> String {
        if self.cfg.prefix.is_empty() {
            String::new()
        } else {
            format!("{}/", self.cfg.prefix)
        }
    }

    /// Uploads `body` whole (small objects and the last of a stream that fits one part).
    pub async fn put_bytes(&self, key: &str, body: Vec<u8>) -> Result<()> {
        let resp = self.request(reqwest::Method::PUT, key, &[]).header("content-length", body.len()).body(body).timeout(Duration::from_secs(600)).send().await?;
        if !resp.status().is_success() {
            bail!("s3 PUT {key}: {}", resp.status());
        }
        Ok(())
    }

    /// Uploads `body` as `key` only when the bucket has no `key` yet (`If-None-Match: *`): Ok(false) when it has one.
    /// A store that does not know the condition writes it anyway; the caller only asks after a definite "not found".
    pub async fn put_bytes_if_absent(&self, key: &str, body: Vec<u8>) -> Result<bool> {
        let resp = self.request(reqwest::Method::PUT, key, &[]).header("if-none-match", "*").header("content-length", body.len()).body(body).timeout(Duration::from_secs(120)).send().await?;
        match resp.status().as_u16() {
            412 | 409 => Ok(false),
            _ if resp.status().is_success() => Ok(true),
            code => bail!("s3 PUT {key}: {code}"),
        }
    }

    /// The object `key`, at most `cap` bytes; None when the bucket does not have it.
    pub async fn get_bytes(&self, key: &str, cap: usize) -> Result<Option<Vec<u8>>> {
        let resp = self.request(reqwest::Method::GET, key, &[]).timeout(Duration::from_secs(120)).send().await?;
        if resp.status().as_u16() == 404 {
            return Ok(None);
        }
        if !resp.status().is_success() {
            bail!("s3 GET {key}: {}", resp.status());
        }
        use futures::StreamExt;
        let mut body = resp.bytes_stream();
        let mut out = Vec::new();
        while let Some(chunk) = body.next().await {
            let chunk = chunk?;
            if out.len() + chunk.len() > cap {
                bail!("s3 GET {key}: larger than {cap} bytes");
            }
            out.extend_from_slice(&chunk);
        }
        Ok(Some(out))
    }

    /// The answer to a GET of `key`, to be read as a stream; None when the bucket does not have it.
    pub async fn get_response(&self, key: &str) -> Result<Option<reqwest::Response>> {
        let resp = self.request(reqwest::Method::GET, key, &[]).send().await?;
        if resp.status().as_u16() == 404 {
            return Ok(None);
        }
        if !resp.status().is_success() {
            bail!("s3 GET {key}: {}", resp.status());
        }
        Ok(Some(resp))
    }

    /// Removes `key`; one the bucket does not have is no error.
    pub async fn delete(&self, key: &str) -> Result<()> {
        let resp = self.request(reqwest::Method::DELETE, key, &[]).timeout(Duration::from_secs(120)).send().await?;
        if !resp.status().is_success() && resp.status().as_u16() != 404 {
            bail!("s3 DELETE {key}: {}", resp.status());
        }
        Ok(())
    }

    /// Starts a multipart upload of `key`: its upload id.
    pub async fn multipart_start(&self, key: &str) -> Result<String> {
        let resp = self.request(reqwest::Method::POST, key, &[("uploads", "")]).timeout(Duration::from_secs(120)).send().await?;
        if !resp.status().is_success() {
            bail!("s3 start upload {key}: {}", resp.status());
        }
        let xml = crate::integrations::net::text_capped(resp, crate::integrations::net::SMALL_REPLY).await?;
        xml_value(&xml, "UploadId").ok_or_else(|| anyhow!("s3 start upload {key}: no upload id"))
    }

    /// Sends part `n` (from 1) of an upload: its ETag.
    pub async fn multipart_part(&self, key: &str, upload: &str, n: usize, body: Vec<u8>) -> Result<String> {
        let number = n.to_string();
        let resp = self
            .request(reqwest::Method::PUT, key, &[("partNumber", number.as_str()), ("uploadId", upload)])
            .header("content-length", body.len())
            .body(body)
            .timeout(Duration::from_secs(600))
            .send()
            .await?;
        if !resp.status().is_success() {
            bail!("s3 PUT {key} part {n}: {}", resp.status());
        }
        resp.headers().get("etag").and_then(|v| v.to_str().ok()).map(str::to_string).ok_or_else(|| anyhow!("s3 PUT {key} part {n}: no ETag"))
    }

    /// Joins the sent parts (their ETags, in order) into the object.
    pub async fn multipart_finish(&self, key: &str, upload: &str, etags: &[String]) -> Result<()> {
        let parts: String = etags.iter().enumerate().map(|(i, e)| format!("<Part><PartNumber>{}</PartNumber><ETag>{}</ETag></Part>", i + 1, xml_escape(e))).collect();
        let body = format!("<CompleteMultipartUpload>{parts}</CompleteMultipartUpload>");
        let resp = self.request(reqwest::Method::POST, key, &[("uploadId", upload)]).header("content-length", body.len()).body(body).timeout(Duration::from_secs(600)).send().await?;
        let status = resp.status();
        // S3 can answer 200 with an error in the body
        let text = crate::integrations::net::text_capped(resp, crate::integrations::net::SMALL_REPLY).await.unwrap_or_default();
        if !status.is_success() || text.contains("<Error>") {
            bail!("s3 finish upload {key}: {status}");
        }
        Ok(())
    }

    /// Gives up an upload, so the bucket keeps none of its parts.
    pub async fn multipart_abort(&self, key: &str, upload: &str) {
        if let Err(e) = self.request(reqwest::Method::DELETE, key, &[("uploadId", upload)]).timeout(Duration::from_secs(120)).send().await {
            tracing::warn!("s3: cannot give up the upload of {key}: {e}");
        }
    }

    /// Makes the bucket (tests against a real server start from none).
    #[cfg(test)]
    pub async fn create_bucket(&self) -> Result<()> {
        let resp = self.request(reqwest::Method::PUT, "", &[]).send().await?;
        if !resp.status().is_success() {
            bail!("s3 create bucket: {} {}", resp.status(), resp.text().await.unwrap_or_default());
        }
        Ok(())
    }

    /// All keys below the configured prefix.
    pub async fn list(&self) -> Result<Vec<String>> {
        let mut keys = Vec::new();
        let mut token: Option<String> = None;
        loop {
            let mut query = vec![("list-type", "2"), ("prefix", self.cfg.prefix.as_str())];
            if let Some(t) = &token {
                query.push(("continuation-token", t.as_str()));
            }
            let resp = self.request(reqwest::Method::GET, "", &query).timeout(Duration::from_secs(120)).send().await?;
            if !resp.status().is_success() {
                bail!("s3 list: {}", resp.status());
            }
            let (page, next) = parse_list(&crate::integrations::net::text_capped(resp, crate::integrations::net::SMALL_REPLY).await?)?;
            keys.extend(page);
            match next {
                Some(t) => token = Some(t),
                None => return Ok(keys),
            }
        }
    }
}

/// The text of the first `tag` element of an XML answer.
fn xml_value(xml: &str, tag: &str) -> Option<String> {
    use quick_xml::events::Event;
    let mut reader = quick_xml::Reader::from_str(xml);
    let (mut inside, mut text) = (false, String::new());
    loop {
        let event = reader.read_event().ok()?;
        if inside {
            if let Some(t) = crate::integrations::xml_text(&event) {
                text.push_str(&t);
                continue;
            }
        }
        match event {
            Event::Start(e) if e.local_name().as_ref() == tag => inside = true,
            Event::End(_) if inside => return Some(text),
            Event::Eof => return None,
            _ => {}
        }
    }
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// (keys, continuation token) of a ListObjectsV2 response.
pub fn parse_list(xml: &str) -> Result<(Vec<String>, Option<String>)> {
    use quick_xml::events::Event;
    let mut reader = quick_xml::Reader::from_str(xml);
    let (mut keys, mut token, mut tag, mut text) = (Vec::new(), None, String::new(), String::new());
    loop {
        let event = reader.read_event()?;
        if let Some(t) = crate::integrations::xml_text(&event) {
            text.push_str(&t);
            continue;
        }
        match event {
            Event::Start(e) => {
                tag = e.local_name().as_ref().to_string();
                text.clear();
            }
            Event::End(_) => {
                match tag.as_str() {
                    "Key" => keys.push(std::mem::take(&mut text)),
                    "NextContinuationToken" => token = Some(std::mem::take(&mut text)),
                    _ => {}
                }
                tag.clear();
                text.clear();
            }
            Event::Eof => break,
            _ => {}
        }
    }
    Ok((keys, token))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// The "GET Object" example from the AWS Signature Version 4 documentation.
    #[test]
    fn signature_matches_the_aws_example() {
        let empty = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
        let auth = sign_v4(
            "GET",
            "/test.txt",
            &[],
            &[("host", "examplebucket.s3.amazonaws.com"), ("range", "bytes=0-9"), ("x-amz-content-sha256", empty), ("x-amz-date", "20130524T000000Z")],
            empty,
            "20130524T000000Z",
            "us-east-1",
            "AKIAIOSFODNN7EXAMPLE",
            "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY",
        );
        assert_eq!(
            auth,
            "AWS4-HMAC-SHA256 Credential=AKIAIOSFODNN7EXAMPLE/20130524/us-east-1/s3/aws4_request,SignedHeaders=host;range;x-amz-content-sha256;x-amz-date,Signature=f0e8bdb87c964420e857bd35b5d6ed310bd44f0170aba48dd91039c6036bdb41"
        );
    }

    #[test]
    fn encoding_and_listing() {
        assert_eq!(uri_encode("/bucket/users/me@example.com/sync/ab cd", true), "/bucket/users/me%40example.com/sync/ab%20cd");
        assert_eq!(uri_encode("a/b", false), "a%2Fb");
        let xml = "<ListBucketResult><IsTruncated>true</IsTruncated><Contents><Key>p/users/u/sync/aa</Key></Contents><Contents><Key>p/users/u/.userprofile</Key></Contents><NextContinuationToken>tok==</NextContinuationToken></ListBucketResult>";
        let (keys, next) = parse_list(xml).unwrap();
        assert_eq!(keys, ["p/users/u/sync/aa", "p/users/u/.userprofile"]);
        assert_eq!(next.as_deref(), Some("tok=="));
        assert_eq!(parse_list("<ListBucketResult></ListBucketResult>").unwrap(), (vec![], None));
    }

    /// A minimal in-memory S3 (path style, with multipart uploads) to run the backup against.
    pub(crate) async fn fake_s3() -> (String, Store) {
        use axum::extract::{Path as P, Query, State};
        use axum::http::{HeaderMap, StatusCode};
        use axum::response::IntoResponse;
        type Q = Query<std::collections::HashMap<String, String>>;
        let store: Store = Default::default();
        let signed = |h: &HeaderMap| h.get("authorization").and_then(|v| v.to_str().ok()).map(|v| v.starts_with("AWS4-HMAC-SHA256 Credential=ak/")).unwrap_or(false);
        let app = axum::Router::new()
            .route(
                "/bucket",
                axum::routing::get(|State(s): State<Store>, q: Q| async move {
                    let prefix = q.get("prefix").cloned().unwrap_or_default();
                    let keys: String = s.objects.lock().unwrap().keys().filter(|k| k.starts_with(&prefix)).map(|k| format!("<Contents><Key>{k}</Key></Contents>")).collect();
                    format!("<ListBucketResult>{keys}</ListBucketResult>")
                }),
            )
            .route(
                "/bucket/{*key}",
                axum::routing::put(move |State(s): State<Store>, P(key): P<String>, q: Q, h: HeaderMap, body: axum::body::Bytes| async move {
                    if !signed(&h) {
                        return StatusCode::FORBIDDEN.into_response();
                    }
                    if let (Some(n), Some(id)) = (q.get("partNumber"), q.get("uploadId")) {
                        s.parts.lock().unwrap().entry(id.clone()).or_default().insert(n.parse().unwrap(), body.to_vec());
                        return ([("etag", format!("\"{id}-{n}\""))], "").into_response();
                    }
                    let mut objects = s.objects.lock().unwrap();
                    if h.get("if-none-match").is_some() && objects.contains_key(&key) {
                        return StatusCode::PRECONDITION_FAILED.into_response();
                    }
                    objects.insert(key, body.to_vec());
                    StatusCode::OK.into_response()
                })
                .get(|State(s): State<Store>, P(key): P<String>| async move {
                    if s.failing.lock().unwrap().contains(&key) {
                        return Err(StatusCode::SERVICE_UNAVAILABLE);
                    }
                    s.objects.lock().unwrap().get(&key).cloned().ok_or(StatusCode::NOT_FOUND)
                })
                .delete(|State(s): State<Store>, P(key): P<String>, q: Q| async move {
                    match q.get("uploadId") {
                        Some(id) => {
                            s.parts.lock().unwrap().remove(id);
                        }
                        None => {
                            s.objects.lock().unwrap().remove(&key);
                            s.deleted.lock().unwrap().push(key);
                        }
                    }
                    StatusCode::NO_CONTENT
                })
                .post(|State(s): State<Store>, P(key): P<String>, q: Q| async move {
                    if q.contains_key("uploads") {
                        let id = format!("up{}", s.parts.lock().unwrap().len() + s.multiparts.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
                        return format!("<InitiateMultipartUploadResult><UploadId>{id}</UploadId></InitiateMultipartUploadResult>").into_response();
                    }
                    let id = q.get("uploadId").cloned().unwrap_or_default();
                    let parts = s.parts.lock().unwrap().remove(&id).unwrap_or_default();
                    s.objects.lock().unwrap().insert(key, parts.into_values().flatten().collect());
                    "<CompleteMultipartUploadResult/>".into_response()
                }),
            )
            .with_state(store.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await });
        (url, store)
    }

    /// An upload's parts by number.
    pub(crate) type Parts = std::collections::BTreeMap<usize, Vec<u8>>;

    #[derive(Clone, Default)]
    pub(crate) struct Store {
        pub objects: std::sync::Arc<std::sync::Mutex<std::collections::BTreeMap<String, Vec<u8>>>>,
        pub parts: std::sync::Arc<std::sync::Mutex<std::collections::HashMap<String, Parts>>>,
        pub deleted: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
        pub multiparts: std::sync::Arc<std::sync::atomic::AtomicUsize>,
        /// Keys whose GET fails (503), as a store that does not answer.
        pub failing: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    }

    pub(crate) fn fake_config(endpoint: String) -> S3Config {
        S3Config { endpoint, bucket: "bucket".into(), region: "us-east-1".into(), access_key: "ak".into(), secret_key: "sk".into(), prefix: "backup".into() }
    }

    #[tokio::test]
    async fn objects_whole_and_in_parts() {
        let (endpoint, store) = fake_s3().await;
        let s3 = S3::new(fake_config(endpoint)).unwrap();
        s3.put_bytes("backup/a", b"one".to_vec()).await.unwrap();
        assert_eq!(s3.get_bytes("backup/a", 10).await.unwrap().unwrap(), b"one");
        assert!(s3.get_bytes("backup/a", 2).await.is_err(), "over the cap");
        assert!(s3.get_bytes("backup/none", 10).await.unwrap().is_none());
        let up = s3.multipart_start("backup/big").await.unwrap();
        let tags = vec![s3.multipart_part("backup/big", &up, 1, b"ab".to_vec()).await.unwrap(), s3.multipart_part("backup/big", &up, 2, b"c".to_vec()).await.unwrap()];
        s3.multipart_finish("backup/big", &up, &tags).await.unwrap();
        assert_eq!(store.objects.lock().unwrap()["backup/big"], b"abc");
        assert!(!s3.put_bytes_if_absent("backup/a", b"two".to_vec()).await.unwrap(), "kept");
        assert_eq!(s3.get_bytes("backup/a", 10).await.unwrap().unwrap(), b"one");
        s3.delete("backup/a").await.unwrap();
        s3.delete("backup/a").await.unwrap();
        assert!(s3.put_bytes_if_absent("backup/a", b"two".to_vec()).await.unwrap());
        s3.delete("backup/a").await.unwrap();
        assert_eq!(s3.list().await.unwrap(), ["backup/big"]);
        assert_eq!(xml_value("<R><UploadId>x&amp;y</UploadId></R>", "UploadId").as_deref(), Some("x&y"));
    }
}
