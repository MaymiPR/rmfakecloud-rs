//! Tests against real servers: Nextcloud (WebDAV), vsftpd (FTP and FTP over TLS), Mailpit (email over TLS and
//! STARTTLS), NATS and RustFS (S3). They use the server's own code for each, as the web ui and the tablet do.
//!
//! They are ignored by `cargo test`. CI's `services` job (`.github/workflows/ci.yml`) starts the servers and runs
//! them with `cargo test real_ -- --ignored`; `RM_REAL_SERVICES=1` makes a test whose server is not configured fail
//! instead of skip. Every address comes from an `RM_IT_*` variable, see `need()`.

use crate::integrations::{decode_name, encode_name, Download, StorageProvider, WebDav, ROOT_FOLDER};
use crate::user::IntegrationConfig;
use std::time::Duration;

/// The value of `var`, or None (the test is skipped) when it is not set and services are not required.
fn need(var: &str) -> Option<String> {
    match std::env::var(var).ok().filter(|v| !v.is_empty()) {
        Some(v) => Some(v),
        None if std::env::var("RM_REAL_SERVICES").is_ok_and(|v| v == "1") => panic!("{var} is not set"),
        None => {
            eprintln!("skipped: {var} is not set");
            None
        }
    }
}

/// A name no earlier run left behind.
fn unique(prefix: &str) -> String {
    format!("{prefix}-{}", uuid::Uuid::new_v4().simple().to_string().get(..8).unwrap_or("x"))
}

/// A small but real pdf.
fn pdf() -> Vec<u8> {
    crate::pages::tests::tiny_pdf(2)
}

async fn bytes_of(d: Download) -> Vec<u8> {
    match d {
        Download::Bytes(b) => b,
        Download::File(p, _) => std::fs::read(p).unwrap(),
        Download::Response(r, _) => r.bytes().await.unwrap().to_vec(),
    }
}

/// Upload into a folder and the root, list two levels deep, download both back: the same for every storage
/// provider. Names have a space and a letter outside ascii, as the tablet's names do.
async fn round_trip(p: &StorageProvider, folder: &str) {
    let data = pdf();
    let in_folder = p.upload(&encode_name(&format!("/{folder}")), "Año nuevo notes", "pdf", data.clone()).await.expect("upload into a folder");
    assert_eq!(decode_name(&in_folder).unwrap(), format!("/{folder}/Año nuevo notes.pdf"));
    let top_name = unique("top");
    let at_top = p.upload(ROOT_FOLDER, &top_name, "pdf", data.clone()).await.expect("upload into the root");

    let root = p.list(ROOT_FOLDER, 2).await.expect("list the root");
    assert!(root.files.iter().any(|f| f.name == top_name && f.file_type == "pdf" && f.size == data.len() as i64), "the root lists the file: {:?}", root.files.iter().map(|f| &f.name).collect::<Vec<_>>());
    let sub = root.sub_folders.iter().find(|f| f.name == folder).unwrap_or_else(|| panic!("the root lists the folder {folder}"));
    let file = sub.files.iter().find(|f| f.name == "Año nuevo notes").expect("two levels deep lists the file in the folder");
    assert_eq!((file.file_type.as_str(), file.size), ("pdf", data.len() as i64));

    let only = p.list(&sub.id, 1).await.expect("list the folder by its id");
    assert_eq!(only.name, folder);
    assert_eq!(only.files.len(), 1);

    assert_eq!(bytes_of(p.download(&in_folder).await.expect("download from the folder")).await, data);
    assert_eq!(bytes_of(p.download(&at_top).await.expect("download from the root")).await, data);
    let meta = p.metadata(&in_folder).unwrap();
    assert_eq!((meta.name.as_str(), meta.source_file_type.as_str()), ("Año nuevo notes.pdf", "application/pdf"));
}

#[tokio::test]
#[ignore]
async fn real_webdav_nextcloud() {
    let (Some(url), Some(user), Some(pass)) = (need("RM_IT_WEBDAV_URL"), need("RM_IT_WEBDAV_USER"), need("RM_IT_WEBDAV_PASS")) else { return };
    let cfg = IntegrationConfig { provider: "webdav".into(), address: url.clone(), username: user.clone(), password: pass.clone(), ..Default::default() };
    let folder = unique("rmfakecloud test");
    let http = reqwest::Client::new();
    let folder_url = format!("{}/{}", url.trim_end_matches('/'), urlencoding::encode(&folder));
    let made = http.request(reqwest::Method::from_bytes(b"MKCOL").unwrap(), &folder_url).basic_auth(&user, Some(&pass)).send().await.unwrap();
    assert!(made.status().is_success(), "MKCOL: {}", made.status());
    round_trip(&StorageProvider::WebDav(WebDav::new(&cfg, crate::integrations::net::Reach::ANY).unwrap()), &folder).await;
    // a wrong password is an error, not an empty folder
    let wrong = IntegrationConfig { password: "wrong".into(), ..cfg };
    assert!(StorageProvider::WebDav(WebDav::new(&wrong, crate::integrations::net::Reach::ANY).unwrap()).list(ROOT_FOLDER, 1).await.is_err());
    http.delete(&folder_url).basic_auth(&user, Some(&pass)).send().await.unwrap();
}

fn ftp_mkdir(addr: &str, user: &str, pass: &str, dir: &str) {
    let mut ftp = suppaftp::FtpStream::connect(addr).expect("ftp connect");
    ftp.login(user, pass).expect("ftp login");
    ftp.mkdir(dir).expect("ftp mkdir");
    let _ = ftp.quit();
}

#[tokio::test]
#[ignore]
async fn real_ftp_plain() {
    let (Some(addr), Some(user), Some(pass)) = (need("RM_IT_FTP_ADDR"), need("RM_IT_FTP_USER"), need("RM_IT_FTP_PASS")) else { return };
    let folder = unique("rmfakecloud test");
    let (a, u, p) = (addr.clone(), user.clone(), pass.clone());
    let f = folder.clone();
    tokio::task::spawn_blocking(move || ftp_mkdir(&a, &u, &p, &f)).await.unwrap();
    let cfg = IntegrationConfig { provider: "ftp".into(), address: format!("ftp://{addr}"), username: user, password: pass, ..Default::default() };
    round_trip(&StorageProvider::Ftp(cfg, crate::integrations::net::Reach::ANY), &folder).await;
}

#[tokio::test]
#[ignore]
async fn real_ftp_over_tls() {
    let (Some(addr), Some(user), Some(pass)) = (need("RM_IT_FTPES_ADDR"), need("RM_IT_FTP_USER"), need("RM_IT_FTP_PASS")) else { return };
    let cfg = IntegrationConfig { provider: "ftp".into(), address: format!("ftpes://{addr}"), username: user, password: pass, insecure: true, ..Default::default() };
    // folders are made through the integration's own session: the server takes encrypted logins only
    let p = StorageProvider::Ftp(cfg.clone(), crate::integrations::net::Reach::ANY);
    let top = unique("tls");
    let id = p.upload(ROOT_FOLDER, &top, "pdf", pdf()).await.expect("upload over TLS");
    assert_eq!(bytes_of(p.download(&id).await.unwrap()).await, pdf());
    assert!(p.list(ROOT_FOLDER, 1).await.unwrap().files.iter().any(|f| f.name == top));
    // the server's certificate is self-signed: without "accept an invalid certificate" it is refused
    let strict = StorageProvider::Ftp(IntegrationConfig { insecure: false, ..cfg }, crate::integrations::net::Reach::ANY);
    assert!(strict.list(ROOT_FOLDER, 1).await.is_err());
}

/// Sends a message with an attachment through `server` and finds it in Mailpit's api.
async fn send_and_find(server: &str, api: &str, start_tls: bool) {
    use crate::email::{parse_address, parse_address_list, Attachment, Email};
    let subject = unique("Notebook from the reMarkable");
    let mail = Email {
        from: parse_address("reMarkable <tablet@example.com>").unwrap(),
        to: parse_address_list("someone@example.com").unwrap(),
        reply_to: Some(parse_address("me@example.com").unwrap()),
        subject: subject.clone(),
        body: "<p>Here are my notes ä</p>".into(),
        attachments: vec![Attachment { filename: "Notes ä.pdf".into(), content_type: "application/pdf".into(), data: pdf() }],
    };
    let cfg = crate::config::SmtpConfig {
        server: server.into(),
        username: "rmfakecloud".into(),
        password: "CHANGE_ME".into(),
        from_override: None,
        helo: String::new(),
        insecure_tls: true,
        no_tls: false,
        start_tls,
    };
    mail.send(&cfg).await.unwrap_or_else(|e| panic!("send through {server}: {e:#}"));
    let http = reqwest::Client::new();
    let mut found = None;
    for _ in 0..20 {
        let list: serde_json::Value = http.get(format!("{api}/api/v1/messages")).send().await.unwrap().json().await.unwrap();
        found = list["messages"].as_array().into_iter().flatten().find(|m| m["Subject"] == subject.as_str()).cloned();
        if found.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    let msg = found.unwrap_or_else(|| panic!("Mailpit at {api} has no message {subject:?}"));
    let full: serde_json::Value = http.get(format!("{api}/api/v1/message/{}", msg["ID"].as_str().unwrap())).send().await.unwrap().json().await.unwrap();
    assert_eq!(full["To"][0]["Address"], "someone@example.com");
    assert_eq!(full["ReplyTo"][0]["Address"], "me@example.com");
    assert!(full["HTML"].as_str().unwrap_or("").contains("Here are my notes ä"), "{full}");
    let attachment = &full["Attachments"][0];
    assert_eq!((attachment["FileName"].as_str(), attachment["Size"].as_u64()), (Some("Notes ä.pdf"), Some(pdf().len() as u64)), "{full}");
}

#[tokio::test]
#[ignore]
async fn real_smtp_tls() {
    let (Some(server), Some(api)) = (need("RM_IT_SMTP_TLS"), need("RM_IT_SMTP_TLS_API")) else { return };
    send_and_find(&server, &api, false).await;
}

#[tokio::test]
#[ignore]
async fn real_smtp_starttls() {
    let (Some(server), Some(api)) = (need("RM_IT_SMTP_STARTTLS"), need("RM_IT_SMTP_STARTTLS_API")) else { return };
    send_and_find(&server, &api, true).await;
}

#[tokio::test]
#[ignore]
async fn real_nats() {
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
    let Some(url) = need("RM_IT_NATS_URL") else { return };
    let rest = url.trim_start_matches("nats://");
    let (token, host) = rest.rsplit_once('@').unwrap_or(("", rest));
    // a subscriber of our own on the real server
    let sock = tokio::net::TcpStream::connect(host).await.unwrap();
    let (read, mut write) = sock.into_split();
    let mut lines = BufReader::new(read);
    let mut info = String::new();
    lines.read_line(&mut info).await.unwrap();
    assert!(info.starts_with("INFO"), "{info}");
    let connect = serde_json::json!({"verbose": false, "pedantic": false, "auth_token": token, "protocol": 0});
    write.write_all(format!("CONNECT {connect}\r\nSUB rmfakecloud.> 1\r\nPING\r\n").as_bytes()).await.unwrap();
    let mut line = String::new();
    loop {
        line.clear();
        lines.read_line(&mut line).await.unwrap();
        assert!(!line.starts_with("-ERR"), "{line}");
        if line.starts_with("PONG") {
            break;
        }
    }
    let events = crate::events::Events::new(std::sync::Arc::new(crate::db::Db::memory()), Some(url.clone()));
    let name = unique("Paper");
    // the forwarder connects in the background; publish until the message arrives
    let got = tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            events.publish("me@example.com", "doc.uploaded", serde_json::json!({"name": name}));
            line.clear();
            match tokio::time::timeout(Duration::from_millis(500), lines.read_line(&mut line)).await {
                Ok(Ok(_)) if line.starts_with("MSG ") => {
                    let len: usize = line.trim_end().rsplit(' ').next().unwrap().parse().unwrap();
                    let mut body = vec![0u8; len + 2];
                    lines.read_exact(&mut body).await.unwrap();
                    return (line.clone(), String::from_utf8_lossy(&body[..len]).into_owned());
                }
                Ok(Ok(_)) if line.starts_with("PING") => write.write_all(b"PONG\r\n").await.unwrap(),
                _ => {}
            }
        }
    })
    .await
    .expect("no message from the server within 20 s");
    assert!(got.0.starts_with("MSG rmfakecloud.me_example_com.doc.uploaded 1 "), "{}", got.0);
    let body: serde_json::Value = serde_json::from_str(&got.1).unwrap();
    assert_eq!((body["kind"].as_str(), body["user"].as_str(), body["data"]["name"].as_str()), (Some("doc.uploaded"), Some("me@example.com"), Some(name.as_str())));
}

#[tokio::test]
#[ignore]
async fn real_s3_rustfs() {
    use crate::s3::{S3Config, S3};
    use crate::s3_backup::{restore, Backup};
    let (Some(endpoint), Some(key), Some(secret)) = (need("RM_IT_S3_ENDPOINT"), need("RM_IT_S3_ACCESS_KEY"), need("RM_IT_S3_SECRET_KEY")) else { return };
    let bucket = unique("rmfakecloud").to_lowercase();
    let cfg = S3Config { endpoint, bucket, region: "us-east-1".into(), access_key: key, secret_key: secret, prefix: "backup".into() };
    let mut s3 = S3::new(cfg).unwrap();
    // the smallest part S3 takes, so a 12 MiB file goes up in three
    s3.part_size = 5 << 20;
    let s3 = std::sync::Arc::new(s3);
    s3.create_bucket().await.expect("create the bucket");

    let dir = tempfile::tempdir().unwrap();
    let u = dir.path().join("users/me@example.com");
    std::fs::create_dir_all(u.join("sync")).unwrap();
    std::fs::create_dir_all(dir.path().join("tablets/t1/backups")).unwrap();
    let blob = "cd".repeat(32);
    std::fs::write(u.join(".userprofile"), "profile").unwrap();
    std::fs::write(u.join("sync").join(&blob), pdf()).unwrap();
    std::fs::write(u.join("sync/root"), &blob).unwrap();
    let big: Vec<u8> = (0..12u32 << 20).map(|i| (i % 251) as u8).collect();
    std::fs::write(dir.path().join("tablets/t1/backups/20260101T000000Z.tar"), &big).unwrap();
    let pass = age::secrecy::SecretString::from("CHANGE_ME passphrase".to_string());
    let mut backup = Backup::new(s3.clone(), dir.path().to_path_buf(), Some(pass.clone()));
    backup.work_factor = Some(10);
    let first = backup.pass(true).await;
    assert_eq!((first.sent, first.failed), (4, 0), "{first:?}");
    assert_eq!(backup.pass(false).await.sent, 0, "a second pass sends only what changed");
    let mut keys = s3.list().await.unwrap();
    keys.sort();
    assert!(keys.contains(&"backup/tablets/t1/backups/20260101T000000Z.tar.age".to_string()), "{keys:?}");

    let fresh = tempfile::tempdir().unwrap();
    let report = restore(&s3, fresh.path(), Some(&pass)).await.unwrap();
    assert!(report.ok() && report.restored == 4, "{}", report.line());
    assert_eq!(std::fs::read(fresh.path().join("users/me@example.com/sync").join(&blob)).unwrap(), pdf());
    assert_eq!(std::fs::read(fresh.path().join("tablets/t1/backups/20260101T000000Z.tar")).unwrap(), big);
    assert!(!s3.get_to_file("backup/nope", &fresh.path().join("nope")).await.unwrap());
}
