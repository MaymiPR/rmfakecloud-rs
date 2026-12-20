//! rmfakecloud: a self-hosted cloud for the reMarkable tablet (Rust rewrite of ddvk/rmfakecloud).

mod api;
mod auth;
mod cli;
mod config;
mod db;
mod email;
mod find;
mod health;
mod events;
mod hub;
mod hwr;
mod integrations;
mod kept;
mod link;
mod product;
mod logging;
mod listen;
mod mqtt;
mod needs;
mod notes;
mod obsidian;
mod pages;
mod mods;
mod paprika;
mod queue;
#[cfg(test)]
mod real_services;
mod s3;
mod s3_backup;
mod smb;
mod search;
mod state;
mod storage;
mod supervise;
mod sync;
mod tablet;
mod updates;
mod user;
#[cfg(test)]
mod props;
mod util;

use anyhow::{Context, Result};
use std::net::SocketAddr;
use std::sync::Arc;
use listen::{serve, Limits};

const VERSION: &str = env!("CARGO_PKG_VERSION");

fn usage() {
    println!("Version: {VERSION}");
    println!("{}", cli::USAGE);
    println!("{}", config::env_vars_help());
}

#[allow(deprecated)]
fn load_tls(cert: &std::path::Path, key: &std::path::Path) -> Result<Arc<rustls::ServerConfig>> {
    use rustls::pki_types::pem::PemObject;
    use rustls::pki_types::{CertificateDer, PrivateKeyDer};
    let certs: Vec<CertificateDer<'static>> = CertificateDer::pem_file_iter(cert).context("unable to load certificate")?.collect::<Result<_, _>>().context("unable to load certificate")?;
    let key = PrivateKeyDer::from_pem_file(key).context("unable to load certificate key")?;
    let mut cfg = rustls::ServerConfig::builder().with_no_client_auth().with_single_cert(certs, key).context("unable to load certificate")?;
    cfg.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
    Ok(Arc::new(cfg))
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let term = async {
        if let Ok(mut s) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            s.recv().await;
        }
    };
    #[cfg(not(unix))]
    let term = std::future::pending::<()>();
    tokio::select! { _ = ctrl_c => {}, _ = term => {} }
    tracing::info!("Stopping the service...");
}

/// The file in the data folder that the running server holds locked.
pub(crate) const LOCK_FILE: &str = "rmfakecloud.lock";

/// One server per data folder: its queue, its runners, its tablet links and pairing codes live in its memory, so a
/// second server on the same folder would run each tablet action and each Obsidian pass twice. The lock is the
/// operating system's (`flock` on Linux), so it goes with the process, also when it is killed. A file system that
/// cannot lock is logged and does not stop the start.
fn hold_data_folder(dir: &std::path::Path) -> Result<Option<std::fs::File>> {
    std::fs::create_dir_all(dir).with_context(|| format!("cannot create the data folder {}", dir.display()))?;
    let path = dir.join(LOCK_FILE);
    let file = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).open(&path).with_context(|| format!("cannot open {}", path.display()))?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(std::fs::TryLockError::WouldBlock) => anyhow::bail!(
            "another rmfakecloud-rs server is already running on the data folder {}: stop it before starting this one (two servers on one folder would run each tablet action twice)",
            dir.display()
        ),
        Err(std::fs::TryLockError::Error(e)) => {
            tracing::warn!("the data folder {} cannot be locked ({e}): make sure no other server runs on it", dir.display());
            Ok(None)
        }
    }
}

async fn run(cfg: Arc<config::Config>) -> Result<()> {
    cfg.verify();
    tracing::info!("Version: {VERSION}");
    let _held = hold_data_folder(&cfg.data_dir)?;
    if cfg.cloud_host != config::DEFAULT_HOST {
        tracing::info!("STORAGE_URL (Cloud URL): {}", cfg.storage_url);
        tracing::info!("(Cloud HOST): {}", cfg.cloud_host);
    }
    tracing::info!("Data: {}", cfg.data_dir.display());
    pages::init_templates(&cfg.data_dir);
    let count = pages::templates().list().len();
    tracing::info!("Page templates: {} ({count} files)", pages::templates_dir().display());
    pages::init_fonts(&cfg.data_dir);
    tracing::info!("Fonts: {} ({} faces)", pages::fonts_dir().display(), pages::fonts().found().len());

    let tls = match (&cfg.tls_cert, &cfg.tls_key) {
        (Some(c), Some(k)) => Some(load_tls(c, k)?),
        _ => None,
    };
    let app = api::App::new(cfg.clone())?;
    api::sweep_temp_files(&app.st);
    search::start(app.st.clone(), app.db.clone(), cfg.clone(), &app.events, app.hub.clone());
    app.obsidian.start(&app.events);
    app.paprika.start();
    app.mods.start();
    updates::start(cfg.data_dir.clone());

    // mqtt speaks no http, so its TLS config must not offer ALPN
    let mqtt_tls = tls.as_ref().map(|t| {
        let mut m = (**t).clone();
        m.alpn_protocols.clear();
        Arc::new(m)
    });
    let mqtt_address = cfg.mqtt_address(mqtt_tls.is_some());
    if let Some(w) = mqtt::loopback_warning(mqtt_tls.is_some(), mqtt_address) {
        tracing::warn!("{w}");
    }
    let proxies = cfg.clone();
    let is_proxy: listen::IsProxy = Arc::new(move |ip| proxies.is_trusted_proxy(ip));
    let mqtt_limits = Limits { max_connections: mqtt::MAX_CONNECTIONS, per_address: cfg.max_connections_per_address, header_read: std::time::Duration::from_secs(15), ..Limits::default() };
    if let Err(e) = app.mqtt.clone().listen(mqtt_address, &cfg.mqtt_port, mqtt_tls, &mqtt_limits, is_proxy.clone()).await {
        tracing::error!("Failed to start MQTT broker: {e}");
    }

    let port: u16 = cfg.port.parse().with_context(|| format!("invalid PORT {:?}", cfg.port))?;
    let addr = SocketAddr::new(cfg.listen_address, port);
    tracing::info!("HTTP listening on {addr}");
    tracing::info!("{}", if tls.is_some() { "Starting HTTPS server" } else { "Starting HTTP server (plain)" });
    let handle = axum_server::Handle::new();
    let h = handle.clone();
    tokio::spawn(async move {
        shutdown_signal().await;
        h.graceful_shutdown(Some(std::time::Duration::from_secs(5)));
    });
    let limits = Limits { max_connections: cfg.max_connections, per_address: cfg.max_connections_per_address, ..Limits::default() };
    serve(api::router(app), addr, tls, handle, limits, is_proxy).await.with_context(|| format!("cannot serve on {addr}"))?;
    tracing::info!("Stopped");
    Ok(())
}

/// `health`: asks the running server on this machine whether it answers (the image's health check: it has no shell
/// or curl). Exit 0 when it does.
fn health() -> i32 {
    use std::io::{Read, Write};
    let port: u16 = std::env::var("PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(3000);
    let listen = std::env::var("LISTEN_ADDRESS").ok().and_then(|a| a.parse::<std::net::IpAddr>().ok()).filter(|a| !a.is_unspecified());
    let addr = std::net::SocketAddr::new(listen.unwrap_or(std::net::Ipv4Addr::LOCALHOST.into()), port);
    let timeout = std::time::Duration::from_secs(5);
    let Ok(mut conn) = std::net::TcpStream::connect_timeout(&addr, timeout) else {
        eprintln!("unhealthy: nothing answers at {addr}");
        return 1;
    };
    // with TLS_CERT the server speaks HTTPS: that it accepts the connection is the answer
    if std::env::var("TLS_CERT").is_ok_and(|c| !c.is_empty()) {
        return 0;
    }
    let _ = conn.set_read_timeout(Some(timeout));
    let mut answer = String::new();
    let asked = conn.write_all(b"GET /health HTTP/1.0\r\nHost: localhost\r\n\r\n").and_then(|()| conn.read_to_string(&mut answer));
    if asked.is_ok() && answer.starts_with("HTTP/1.") && answer.split_whitespace().nth(1) == Some("200") {
        return 0;
    }
    eprintln!("unhealthy: {addr} answered {:?}", answer.lines().next().unwrap_or(""));
    1
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("health") {
        std::process::exit(health());
    }
    if args.iter().skip(1).any(|a| matches!(a.as_str(), "-h" | "--help" | "-help")) {
        usage();
        return;
    }
    logging::init();
    supervise::log_panics();
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let cfg = match config::Config::from_env() {
        Ok(c) => Arc::new(c),
        Err(e) => {
            tracing::error!("{e:#}");
            std::process::exit(1);
        }
    };
    if args.len() > 1 {
        std::process::exit(cli::handle(&cfg, &args[1..]));
    }
    let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().expect("tokio runtime");
    if let Err(e) = rt.block_on(run(cfg)) {
        tracing::error!("{e:#}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    /// A second server on a data folder is refused with a plain message while the first runs, and starts once it is
    /// gone.
    #[test]
    fn one_server_per_data_folder() {
        let dir = tempfile::tempdir().unwrap();
        let first = super::hold_data_folder(dir.path()).unwrap();
        assert!(first.is_some());
        let second = super::hold_data_folder(dir.path()).unwrap_err().to_string();
        assert!(second.starts_with("another rmfakecloud-rs server is already running on the data folder"), "{second}");
        drop(first);
        assert!(super::hold_data_folder(dir.path()).unwrap().is_some());
    }

    use super::*;
    use std::time::{Duration, Instant};
    use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

    fn provider() -> Arc<rustls::crypto::CryptoProvider> {
        #[allow(deprecated)]
        Arc::new(rustls::crypto::ring::default_provider())
    }

    /// One DER element: its tag, its length and its content.
    fn der(tag: u8, content: &[u8]) -> Vec<u8> {
        let mut out = vec![tag];
        let n = content.len();
        if n < 0x80 {
            out.push(n as u8);
        } else {
            let len: Vec<u8> = n.to_be_bytes().into_iter().skip_while(|b| *b == 0).collect();
            out.push(0x80 | len.len() as u8);
            out.extend(len);
        }
        out.extend_from_slice(content);
        out
    }

    /// A throwaway self-signed Ed25519 certificate for localhost, made here: no key is kept in the repository.
    fn self_signed() -> Arc<rustls::ServerConfig> {
        use ring::signature::{Ed25519KeyPair, KeyPair};
        let pkcs8 = Ed25519KeyPair::generate_pkcs8(&ring::rand::SystemRandom::new()).unwrap();
        let key = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).unwrap();
        let ed25519 = der(0x30, &der(0x06, &[0x2b, 0x65, 0x70]));
        let name = der(0x30, &der(0x31, &der(0x30, &[der(0x06, &[0x55, 0x04, 0x03]), der(0x0c, b"localhost")].concat())));
        let validity = der(0x30, &[der(0x17, b"200101000000Z"), der(0x18, b"99991231235959Z")].concat());
        let spki = der(0x30, &[ed25519.clone(), der(0x03, &[&[0u8][..], key.public_key().as_ref()].concat())].concat());
        let tbs = der(0x30, &[der(0xa0, &der(0x02, &[2])), der(0x02, &[1]), ed25519.clone(), name.clone(), validity, name, spki].concat());
        let sig = key.sign(&tbs);
        let cert = der(0x30, &[tbs, ed25519, der(0x03, &[&[0u8][..], sig.as_ref()].concat())].concat());
        let key = rustls::pki_types::PrivateKeyDer::Pkcs8(pkcs8.as_ref().to_vec().into());
        let cfg = rustls::ServerConfig::builder_with_provider(provider()).with_safe_default_protocol_versions().unwrap().with_no_client_auth().with_single_cert(vec![cert.into()], key).unwrap();
        Arc::new(cfg)
    }

    /// The test's client takes the throwaway certificate as it is.
    #[derive(Debug)]
    struct AnyCert;
    impl rustls::client::danger::ServerCertVerifier for AnyCert {
        fn verify_server_cert(&self, _: &rustls::pki_types::CertificateDer, _: &[rustls::pki_types::CertificateDer], _: &rustls::pki_types::ServerName, _: &[u8], _: rustls::pki_types::UnixTime) -> std::result::Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
            Ok(rustls::client::danger::ServerCertVerified::assertion())
        }
        fn verify_tls12_signature(&self, _: &[u8], _: &rustls::pki_types::CertificateDer, _: &rustls::DigitallySignedStruct) -> std::result::Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
            Ok(rustls::client::danger::HandshakeSignatureValid::assertion())
        }
        fn verify_tls13_signature(&self, _: &[u8], _: &rustls::pki_types::CertificateDer, _: &rustls::DigitallySignedStruct) -> std::result::Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
            Ok(rustls::client::danger::HandshakeSignatureValid::assertion())
        }
        fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
            provider().signature_verification_algorithms.supported_schemes()
        }
    }

    /// Short limits, so that the tests see them act.
    fn quick() -> Limits {
        Limits { header_read: Duration::from_secs(1), ping_every: Duration::from_secs(1), ping_answer: Duration::from_secs(1), streams: 7, header_list: 9000, max_connections: 16, ..Limits::default() }
    }

    /// Starts `serve` on a free port with the quick limits.
    async fn start(tls: Option<Arc<rustls::ServerConfig>>) -> (SocketAddr, axum_server::Handle) {
        start_with(tls, quick()).await
    }

    async fn start_with(tls: Option<Arc<rustls::ServerConfig>>, limits: Limits) -> (SocketAddr, axum_server::Handle) {
        let router = axum::Router::new()
            .route("/", axum::routing::get(|| async { "hello" }))
            .route("/echo", axum::routing::post(|body: axum::body::Bytes| async move { format!("{} bytes", body.len()) }))
            // 1 GiB, made as it is sent
            .route(
                "/big",
                axum::routing::get(|| async { axum::body::Body::from_stream(futures::stream::iter((0..16384).map(|_| Ok::<_, std::io::Error>(axum::body::Bytes::from(vec![0u8; 65536]))))) }),
            )
            .route(
                "/ws",
                axum::routing::get(|ws: axum::extract::WebSocketUpgrade| async move {
                    ws.on_upgrade(|mut s| async move {
                        while let Some(Ok(_)) = s.recv().await {}
                    })
                }),
            );
        let handle = axum_server::Handle::new();
        let h = handle.clone();
        tokio::spawn(async move { serve(router, "127.0.0.1:0".parse().unwrap(), tls, h, limits, listen::no_proxies()).await.unwrap() });
        let addr = handle.listening().await.expect("the server listens");
        (addr, handle)
    }

    /// A whole request is answered; one whose headers stop halfway is closed after the timeout.
    async fn answers_and_closes<S: AsyncRead + AsyncWrite + Unpin>(mut whole: S, mut half: S) {
        whole.write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n").await.unwrap();
        let mut answer = Vec::new();
        let _ = tokio::time::timeout(Duration::from_secs(10), whole.read_to_end(&mut answer)).await.expect("an answer");
        let answer = String::from_utf8_lossy(&answer);
        assert!(answer.starts_with("HTTP/1.1 200") && answer.ends_with("hello"), "{answer}");

        half.write_all(b"GET / HTTP/1.1\r\nHost: local").await.unwrap();
        half.flush().await.unwrap();
        let started = Instant::now();
        let mut rest = Vec::new();
        let closed = tokio::time::timeout(Duration::from_secs(10), half.read_to_end(&mut rest)).await;
        assert!(closed.is_ok(), "the half-sent request is still open after 10 s");
        let took = started.elapsed();
        assert!(took >= Duration::from_millis(900) && took < Duration::from_secs(5), "closed after {took:?}");
        assert!(!String::from_utf8_lossy(&rest).contains("200 OK"));
    }

    #[tokio::test]
    async fn a_half_sent_request_is_closed_on_plain_http() {
        let (addr, handle) = start(None).await;
        let connect = || tokio::net::TcpStream::connect(addr);
        answers_and_closes(connect().await.unwrap(), connect().await.unwrap()).await;
        handle.shutdown();
    }

    /// A TLS client of the throwaway certificate that offers `alpn`.
    fn tls_client(alpn: &[u8]) -> tokio_rustls::TlsConnector {
        let mut client = rustls::ClientConfig::builder_with_provider(provider()).with_safe_default_protocol_versions().unwrap().dangerous().with_custom_certificate_verifier(Arc::new(AnyCert)).with_no_client_auth();
        client.alpn_protocols = vec![alpn.to_vec()];
        tokio_rustls::TlsConnector::from(Arc::new(client))
    }

    async fn tls_connect(connector: &tokio_rustls::TlsConnector, addr: SocketAddr) -> tokio_rustls::client::TlsStream<tokio::net::TcpStream> {
        let tcp = tokio::net::TcpStream::connect(addr).await.unwrap();
        connector.connect(rustls::pki_types::ServerName::try_from("localhost").unwrap(), tcp).await.unwrap()
    }

    #[tokio::test]
    async fn a_half_sent_request_is_closed_on_https() {
        let (addr, handle) = start(Some(self_signed())).await;
        let connector = tls_client(b"http/1.1");
        answers_and_closes(tls_connect(&connector, addr).await, tls_connect(&connector, addr).await).await;
        handle.shutdown();
    }

    /// The client preface of HTTP/2 and an empty SETTINGS frame.
    const H2_START: &[u8] = b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n\x00\x00\x00\x04\x00\x00\x00\x00\x00";

    /// Reads one HTTP/2 frame: its type, its flags and its payload; none at the end of the connection.
    async fn frame<S: AsyncRead + Unpin>(s: &mut S) -> Option<(u8, u8, Vec<u8>)> {
        let mut head = [0u8; 9];
        s.read_exact(&mut head).await.ok()?;
        let len = u32::from_be_bytes([0, head[0], head[1], head[2]]) as usize;
        let mut payload = vec![0u8; len];
        s.read_exact(&mut payload).await.ok()?;
        Some((head[3], head[4], payload))
    }

    /// HTTP/2 states its caps, pings a quiet connection and closes it when the ping is not answered.
    async fn caps_and_closes<S: AsyncRead + AsyncWrite + Unpin>(mut c: S) {
        c.write_all(H2_START).await.unwrap();
        let (kind, _, settings) = frame(&mut c).await.expect("the server's settings");
        assert_eq!(kind, 4);
        let settings: std::collections::HashMap<u16, u32> = settings.chunks(6).map(|e| (u16::from_be_bytes([e[0], e[1]]), u32::from_be_bytes([e[2], e[3], e[4], e[5]]))).collect();
        assert_eq!(settings.get(&3), Some(&7), "max concurrent streams: {settings:?}");
        assert_eq!(settings.get(&6), Some(&9000), "max header list size: {settings:?}");
        // the settings are acknowledged, and nothing else is sent: the server's ping goes unanswered
        c.write_all(b"\x00\x00\x00\x04\x01\x00\x00\x00\x00").await.unwrap();
        let started = Instant::now();
        let mut pinged = false;
        let ended = tokio::time::timeout(Duration::from_secs(10), async {
            while let Some((kind, flags, _)) = frame(&mut c).await {
                pinged |= kind == 6 && flags & 1 == 0;
            }
        })
        .await;
        assert!(ended.is_ok(), "the silent connection is still open after 10 s");
        assert!(pinged, "the server asked for a ping");
        assert!(started.elapsed() >= Duration::from_millis(900), "closed after {:?}", started.elapsed());
    }

    #[tokio::test]
    async fn http2_states_its_caps_and_closes_a_silent_connection_over_tls() {
        let mut tls = (*self_signed()).clone();
        tls.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
        let (addr, handle) = start(Some(Arc::new(tls))).await;
        let c = tls_connect(&tls_client(b"h2"), addr).await;
        assert_eq!(c.get_ref().1.alpn_protocol(), Some(&b"h2"[..]));
        caps_and_closes(c).await;
        handle.shutdown();
    }

    /// A client that starts HTTP/2 on plain HTTP gets the same caps.
    #[tokio::test]
    async fn http2_on_plain_http_has_the_same_caps() {
        let (addr, handle) = start(None).await;
        caps_and_closes(tokio::net::TcpStream::connect(addr).await.unwrap()).await;
        handle.shutdown();
    }

    /// How long until the other side closes the connection.
    async fn closed_after<S: AsyncRead + Unpin>(c: &mut S) -> Duration {
        let started = Instant::now();
        let mut rest = Vec::new();
        let ended = tokio::time::timeout(Duration::from_secs(10), c.read_to_end(&mut rest)).await;
        assert!(ended.is_ok(), "the connection is still open after 10 s");
        started.elapsed()
    }

    /// An HTTP/1 connection kept open with no request in it is closed after the idle limit.
    #[tokio::test]
    async fn an_idle_connection_is_closed() {
        let (addr, handle) = start_with(None, Limits { header_read: Duration::from_secs(30), idle: Duration::from_secs(1), ..quick() }).await;
        let mut c = tokio::net::TcpStream::connect(addr).await.unwrap();
        c.write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\n\r\n").await.unwrap();
        let mut answer = vec![0u8; 512];
        let n = c.read(&mut answer).await.unwrap();
        assert!(String::from_utf8_lossy(&answer[..n]).ends_with("hello"));
        let took = closed_after(&mut c).await;
        assert!(took >= Duration::from_millis(800) && took < Duration::from_secs(4), "closed after {took:?}");
        handle.shutdown();
    }

    /// An HTTP/2 connection that answers every ping but opens no stream is closed after the idle limit.
    #[tokio::test]
    async fn an_idle_http2_connection_is_closed_though_it_answers_pings() {
        let limits = Limits { ping_every: Duration::from_millis(200), ping_answer: Duration::from_secs(5), idle: Duration::from_millis(1500), ..quick() };
        let (addr, handle) = start_with(None, limits).await;
        let tcp = tokio::net::TcpStream::connect(addr).await.unwrap();
        let (client, conn) = h2::client::handshake(tcp).await.unwrap();
        let started = Instant::now();
        // the client's connection task answers the server's pings until the server closes it
        let ended = tokio::time::timeout(Duration::from_secs(10), conn).await;
        assert!(ended.is_ok(), "the idle HTTP/2 connection is still open after 10 s");
        let took = started.elapsed();
        assert!(took >= Duration::from_millis(1300), "closed after {took:?}");
        drop(client);
        handle.shutdown();
    }

    /// A websocket is a request that stays open: it outlives the idle limit.
    #[tokio::test]
    async fn a_websocket_outlives_the_idle_limit() {
        let (addr, handle) = start_with(None, Limits { idle: Duration::from_secs(1), ..quick() }).await;
        let mut c = tokio::net::TcpStream::connect(addr).await.unwrap();
        c.write_all(b"GET /ws HTTP/1.1\r\nHost: localhost\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n").await.unwrap();
        let mut answer = vec![0u8; 512];
        let n = c.read(&mut answer).await.unwrap();
        assert!(String::from_utf8_lossy(&answer[..n]).starts_with("HTTP/1.1 101"), "{}", String::from_utf8_lossy(&answer[..n]));
        tokio::time::sleep(Duration::from_millis(2500)).await;
        // a masked ping with no payload; the server answers with a pong
        c.write_all(&[0x89, 0x80, 1, 2, 3, 4]).await.unwrap();
        let mut pong = [0u8; 2];
        tokio::time::timeout(Duration::from_secs(5), c.read_exact(&mut pong)).await.expect("a pong").unwrap();
        assert_eq!(pong, [0x8a, 0x00]);
        handle.shutdown();
    }

    /// A body that stops arriving is ended after the stall limit; one that keeps arriving slowly is read whole.
    #[tokio::test]
    async fn a_stalled_body_is_ended_and_a_slow_one_is_not() {
        let (addr, handle) = start_with(None, Limits { body_stall: Duration::from_secs(1), header_read: Duration::from_secs(30), ..quick() }).await;
        let mut c = tokio::net::TcpStream::connect(addr).await.unwrap();
        c.write_all(b"POST /echo HTTP/1.1\r\nHost: localhost\r\nContent-Length: 100\r\n\r\n0123456789").await.unwrap();
        let started = Instant::now();
        let mut answer = Vec::new();
        let _ = tokio::time::timeout(Duration::from_secs(10), c.read_to_end(&mut answer)).await.expect("the stalled request ends");
        let took = started.elapsed();
        assert!(took >= Duration::from_millis(800) && took < Duration::from_secs(5), "ended after {took:?}");
        assert!(!String::from_utf8_lossy(&answer).contains("100 bytes"));

        let mut c = tokio::net::TcpStream::connect(addr).await.unwrap();
        c.write_all(b"POST /echo HTTP/1.1\r\nHost: localhost\r\nContent-Length: 8\r\nConnection: close\r\n\r\n").await.unwrap();
        for b in b"12345678" {
            tokio::time::sleep(Duration::from_millis(400)).await;
            c.write_all(&[*b]).await.unwrap();
        }
        let mut answer = Vec::new();
        let _ = tokio::time::timeout(Duration::from_secs(10), c.read_to_end(&mut answer)).await.expect("an answer");
        assert!(String::from_utf8_lossy(&answer).ends_with("8 bytes"), "{}", String::from_utf8_lossy(&answer));
        handle.shutdown();
    }

    /// A client that takes nothing of its answer has its connection closed after the write limit.
    #[tokio::test]
    async fn a_client_that_reads_nothing_is_closed() {
        let (addr, handle) = start_with(None, Limits { header_read: Duration::from_secs(30), write_stall: Duration::from_secs(1), ..quick() }).await;
        let mut c = tokio::net::TcpStream::connect(addr).await.unwrap();
        c.write_all(b"GET /big HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n").await.unwrap();
        tokio::time::sleep(Duration::from_secs(3)).await;
        // what was sent before the limit is still in the buffers; then the connection ends short of the whole answer
        let mut got = 0u64;
        let mut buf = vec![0u8; 1 << 16];
        let ended = tokio::time::timeout(Duration::from_secs(30), async {
            loop {
                match c.read(&mut buf).await {
                    Ok(0) | Err(_) => break,
                    Ok(n) => got += n as u64,
                }
            }
        })
        .await;
        assert!(ended.is_ok(), "the connection is still open");
        assert!(got < 1 << 30, "the whole answer came through: {got} bytes");
        handle.shutdown();
    }

    /// The MQTT listener takes a connection's slot before its TLS handshake, which has a time limit.
    #[tokio::test]
    async fn mqtt_takes_the_slot_before_the_handshake() {
        let broker = mqtt::Broker::new(Box::new(|_: &str| None), state::RoomManager::new(), vec![]);
        let limits = Limits { max_connections: 2, loopback_reserve: 0, header_read: Duration::from_secs(1), ..Limits::default() };
        let addr = broker.listen("127.0.0.1".parse().unwrap(), "0", Some(self_signed()), &limits, listen::no_proxies()).await.unwrap();
        let connect = || tokio::net::TcpStream::connect(addr);
        let (mut first, _second) = (connect().await.unwrap(), connect().await.unwrap());
        tokio::time::sleep(Duration::from_millis(100)).await;
        let mut third = connect().await.unwrap();
        assert!(closed_after(&mut third).await < Duration::from_millis(800), "past the cap, closed at once");
        let took = closed_after(&mut first).await;
        assert!(took < Duration::from_secs(3), "a handshake that never starts ends: {took:?}");
        tokio::time::sleep(Duration::from_millis(300)).await;
        let mut next = connect().await.unwrap();
        let mut b = [0u8; 1];
        assert!(tokio::time::timeout(Duration::from_millis(300), next.read(&mut b)).await.is_err(), "the slots are free again");
    }

    /// Past the cap a new connection is closed at once; a slot freed is taken again.
    #[tokio::test]
    async fn connections_past_the_cap_are_closed() {
        let (addr, handle) = start_with(None, Limits { header_read: Duration::from_secs(30), max_connections: 2, ..quick() }).await;
        let connect = || tokio::net::TcpStream::connect(addr);
        let first = connect().await.unwrap();
        let _second = connect().await.unwrap();
        let mut third = connect().await.unwrap();
        let mut rest = Vec::new();
        let closed = tokio::time::timeout(Duration::from_secs(5), third.read_to_end(&mut rest)).await;
        assert!(matches!(closed, Ok(Ok(0)) | Ok(Err(_))), "the third connection is closed at once: {closed:?}");
        drop(first);
        tokio::time::sleep(Duration::from_millis(300)).await;
        let mut again = connect().await.unwrap();
        again.write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n").await.unwrap();
        let mut answer = Vec::new();
        let _ = tokio::time::timeout(Duration::from_secs(10), again.read_to_end(&mut answer)).await.expect("an answer");
        assert!(String::from_utf8_lossy(&answer).starts_with("HTTP/1.1 200"), "{}", String::from_utf8_lossy(&answer));
        handle.shutdown();
    }
}
