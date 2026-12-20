//! Optional S3-compatible mirror of the sync data (MinIO, AWS S3, …).
//!
//! The local data directory stays the working store, so syncing never waits on, or fails because of,
//! the object store. Every blob, root pointer and profile that is written locally is queued and copied
//! to the bucket; a blob a device asks for that is missing locally is fetched from the bucket.
//! `rmfakecloud s3push` uploads whatever is not in the bucket yet, `rmfakecloud s3pull` restores a data
//! directory from it.
//!
//! Keys are the paths below DATADIR (`users/<uid>/sync/<hash>`), with `RM_S3_PREFIX` in front.

use anyhow::{anyhow, bail, Result};
use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::sync::mpsc;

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
}

impl S3 {
    pub fn new(cfg: S3Config) -> Result<S3> {
        let host = cfg.endpoint.split("://").nth(1).unwrap_or("").split('/').next().unwrap_or("").to_string();
        Ok(S3 { cfg, host, client: reqwest::Client::builder().connect_timeout(Duration::from_secs(15)).build()? })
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

/// Files of the data directory that belong in the mirror, relative to it.
pub fn mirrored_files(data_dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let Ok(users) = std::fs::read_dir(data_dir.join(crate::storage::USER_DIR)) else { return out };
    for user in users.flatten() {
        let uid = user.file_name().to_string_lossy().into_owned();
        let base = format!("{}/{uid}", crate::storage::USER_DIR);
        if user.path().join(crate::storage::PROFILE_NAME).is_file() {
            out.push(format!("{base}/{}", crate::storage::PROFILE_NAME));
        }
        for sub in [crate::storage::SYNC_FOLDER, "archive"] {
            for f in std::fs::read_dir(user.path().join(sub)).into_iter().flatten().flatten() {
                let name = f.file_name().to_string_lossy().into_owned();
                if f.path().is_file() && !name.starts_with(".tmp-") {
                    out.push(format!("{base}/{sub}/{name}"));
                }
            }
        }
    }
    out.sort();
    out
}

/// Background copy of freshly written files to the bucket.
pub fn start_mirror(s3: std::sync::Arc<S3>, data_dir: PathBuf) -> mpsc::UnboundedSender<String> {
    let (tx, mut rx) = mpsc::unbounded_channel::<String>();
    tokio::spawn(async move {
        while let Some(relative) = rx.recv().await {
            let path = data_dir.join(&relative);
            let mut delay = Duration::from_secs(1);
            for attempt in 1..=4 {
                match crate::supervise::pass("s3 mirror", s3.put_file(&s3.key(&relative), &path)).await.unwrap_or_else(|| Err(anyhow::anyhow!("the copy panicked"))) {
                    Ok(()) => break,
                    Err(e) if attempt == 4 => tracing::error!("s3 mirror: giving up on {relative}: {e} (run `s3push` to catch up)"),
                    Err(e) => {
                        tracing::warn!("s3 mirror: {relative}: {e}, retrying");
                        tokio::time::sleep(delay).await;
                        delay *= 4;
                    }
                }
            }
        }
    });
    tx
}

/// `s3push`: uploads every mirrored file the bucket does not have (root pointers and profiles always).
pub async fn push_all(s3: &S3, data_dir: &Path) -> Result<(usize, usize)> {
    let remote: std::collections::HashSet<String> = s3.list().await?.into_iter().collect();
    let (mut uploaded, mut skipped) = (0, 0);
    for relative in mirrored_files(data_dir) {
        let key = s3.key(&relative);
        // content addressed blobs never change; everything else is small and may have
        let name = relative.rsplit('/').next().unwrap_or("");
        let immutable = relative.contains("/sync/") && name.len() == 64;
        if immutable && remote.contains(&key) {
            skipped += 1;
            continue;
        }
        s3.put_file(&key, &data_dir.join(&relative)).await?;
        uploaded += 1;
    }
    Ok((uploaded, skipped))
}

/// `s3pull`: downloads everything from the bucket that is missing locally. Existing files are kept.
pub async fn pull_all(s3: &S3, data_dir: &Path) -> Result<(usize, usize)> {
    let (mut downloaded, mut skipped) = (0, 0);
    let strip = if s3.cfg.prefix.is_empty() { String::new() } else { format!("{}/", s3.cfg.prefix) };
    for key in s3.list().await? {
        let relative = key.strip_prefix(&strip).ok_or_else(|| anyhow!("unexpected key {key}"))?;
        // keys come from the bucket: never let one point outside the data directory
        if !relative.starts_with("users/") || relative.split('/').any(|c| c.is_empty() || c == "." || c == "..") || relative.contains('\\') {
            tracing::warn!("s3pull: skipping unexpected key {key}");
            continue;
        }
        let path = data_dir.join(relative);
        if path.exists() {
            skipped += 1;
        } else if s3.get_to_file(&key, &path).await? {
            downloaded += 1;
        }
    }
    Ok((downloaded, skipped))
}

#[cfg(test)]
mod tests {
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

    /// A minimal in-memory S3 (path style) to run the mirror against.
    async fn fake_s3() -> (String, std::sync::Arc<crate::sync::Mutex<std::collections::BTreeMap<String, Vec<u8>>>>) {
        use axum::extract::{Path as P, State};
        use axum::http::{HeaderMap, StatusCode};
        type Store = std::sync::Arc<crate::sync::Mutex<std::collections::BTreeMap<String, Vec<u8>>>>;
        let store: Store = Default::default();
        let signed = |h: &HeaderMap| h.get("authorization").and_then(|v| v.to_str().ok()).map(|v| v.starts_with("AWS4-HMAC-SHA256 Credential=ak/")).unwrap_or(false);
        let app = axum::Router::new()
            .route(
                "/bucket",
                axum::routing::get(|State(s): State<Store>| async move {
                    let keys: String = s.lock().keys().map(|k| format!("<Contents><Key>{k}</Key></Contents>")).collect();
                    format!("<ListBucketResult>{keys}</ListBucketResult>")
                }),
            )
            .route(
                "/bucket/{*key}",
                axum::routing::put(move |State(s): State<Store>, P(key): P<String>, h: HeaderMap, body: axum::body::Bytes| async move {
                    if !signed(&h) {
                        return StatusCode::FORBIDDEN;
                    }
                    s.lock().insert(key, body.to_vec());
                    StatusCode::OK
                })
                .get(|State(s): State<Store>, P(key): P<String>| async move { s.lock().get(&key).cloned().ok_or(StatusCode::NOT_FOUND) }),
            )
            .with_state(store.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await });
        (url, store)
    }

    #[tokio::test]
    async fn push_then_restore_an_empty_data_directory() {
        let (endpoint, store) = fake_s3().await;
        let cfg = S3Config { endpoint, bucket: "bucket".into(), region: "us-east-1".into(), access_key: "ak".into(), secret_key: "sk".into(), prefix: "backup".into() };
        let s3 = S3::new(cfg).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let u = dir.path().join("users/me@example.com");
        std::fs::create_dir_all(u.join("sync")).unwrap();
        let blob = "ab".repeat(32);
        std::fs::write(u.join(".userprofile"), "profile").unwrap();
        std::fs::write(u.join("sync").join(&blob), "blob data").unwrap();
        std::fs::write(u.join("sync/root"), &blob).unwrap();

        assert_eq!(push_all(&s3, dir.path()).await.unwrap(), (3, 0));
        // a second run re-sends only what can change (root, profile)
        assert_eq!(push_all(&s3, dir.path()).await.unwrap(), (2, 1));
        assert_eq!(store.lock().get(&format!("backup/users/me@example.com/sync/{blob}")).unwrap(), b"blob data");

        // an object with a hostile key must not be written outside the data directory
        store.lock().insert("backup/users/../../evil".into(), b"x".to_vec());
        let fresh = tempfile::tempdir().unwrap();
        assert_eq!(pull_all(&s3, fresh.path()).await.unwrap(), (3, 0));
        assert_eq!(std::fs::read_to_string(fresh.path().join("users/me@example.com/sync").join(&blob)).unwrap(), "blob data");
        assert!(!fresh.path().parent().unwrap().join("evil").exists());
        assert_eq!(pull_all(&s3, fresh.path()).await.unwrap(), (0, 3));
        assert!(!s3.get_to_file("backup/nope", &fresh.path().join("nope")).await.unwrap());
    }

    #[test]
    fn mirrored_file_list() {
        let dir = tempfile::tempdir().unwrap();
        let u = dir.path().join("users/bob");
        std::fs::create_dir_all(u.join("sync")).unwrap();
        std::fs::write(u.join(".userprofile"), "x").unwrap();
        std::fs::write(u.join("sync/root"), "x").unwrap();
        std::fs::write(u.join("sync/.tmp-123"), "x").unwrap();
        std::fs::write(u.join(".tree"), "cache").unwrap();
        assert_eq!(mirrored_files(dir.path()), ["users/bob/.userprofile", "users/bob/sync/root"]);
    }
}
