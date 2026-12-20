//! The HTTP listener: TLS, what one connection may hold the server to, and the slots connections take.
//!
//! A connection takes a slot before anything else (TLS) is done with it. Loopback keeps a few slots of its own, so the
//! image's health check and a browser on this machine are never shut out; every other address has a cap of its own,
//! except a trusted proxy, whose clients are counted by their forwarded address in `api`. An IPv6 address counts by
//! its /64, the block one household or one server is given. The requests one address has open at once, on all its
//! connections together, have the same cap, so HTTP/2 streams do not get around it. A connection with no request open
//! for [`Limits::idle`] is closed, also when it answers HTTP/2 pings; a request body that sends nothing for
//! [`Limits::body_stall`] is ended, and so is a connection whose client takes nothing of its answer for
//! [`Limits::write_stall`]. Data that keeps moving, however slowly, has no limit.

use std::collections::HashMap;
use std::future::Future;
use std::net::{IpAddr, SocketAddr};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use crate::sync::Mutex;
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

type BoxError = Box<dyn std::error::Error + Send + Sync>;

/// What one connection may hold the server to.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Limits {
    /// How long a client has to send a request's headers over HTTP/1; a slower one is closed.
    pub header_read: Duration,
    /// How often HTTP/2 asks a quiet connection for a ping, and how long it waits for the answer before it closes it.
    pub ping_every: Duration,
    pub ping_answer: Duration,
    /// Requests at once on one HTTP/2 connection; more wait at the client.
    pub streams: u32,
    /// The most header bytes of one HTTP/2 request.
    pub header_list: u32,
    /// Connections open at once on the listener; one past it is closed at once.
    pub max_connections: usize,
    /// Connections, and requests on all of them, open at once from one address other than loopback and a trusted
    /// proxy.
    pub per_address: usize,
    /// Slots only loopback takes, out of `max_connections`.
    pub loopback_reserve: usize,
    /// How long a connection may stay open with no request in it (a websocket is a request that stays open).
    pub idle: Duration,
    /// How long a request body may send nothing before it is ended.
    pub body_stall: Duration,
    /// How long a client may take nothing of an answer before its connection is closed.
    pub write_stall: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            header_read: Duration::from_secs(30),
            ping_every: Duration::from_secs(60),
            ping_answer: Duration::from_secs(20),
            streams: 32,
            header_list: 64 << 10,
            max_connections: crate::config::DEFAULT_MAX_CONNECTIONS,
            per_address: crate::config::DEFAULT_MAX_CONNECTIONS_PER_ADDRESS,
            loopback_reserve: 8,
            idle: Duration::from_secs(300),
            body_stall: Duration::from_secs(60),
            write_stall: Duration::from_secs(60),
        }
    }
}

/// Whether an address is a trusted proxy, whose connections count toward the listener's cap only.
pub(crate) type IsProxy = Arc<dyn Fn(IpAddr) -> bool + Send + Sync>;

/// What one address counts as: an IPv4 address itself, an IPv6 address its /64.
pub(crate) fn address_key(ip: IpAddr) -> IpAddr {
    match ip.to_canonical() {
        IpAddr::V6(a) => IpAddr::V6(std::net::Ipv6Addr::from(u128::from(a) & !((1u128 << 64) - 1))),
        v4 => v4,
    }
}

/// Takes one of `cap` in `map` for `key`, or says none is left.
fn take(map: &Mutex<HashMap<IpAddr, usize>>, key: IpAddr, cap: usize) -> bool {
    let mut map = map.lock();
    let n = map.entry(key).or_insert(0);
    if *n >= cap {
        return false;
    }
    *n += 1;
    true
}

/// Gives back one taken with [`take`].
fn give(map: &Mutex<HashMap<IpAddr, usize>>, key: IpAddr) {
    let mut map = map.lock();
    if let Some(n) = map.get_mut(&key) {
        *n -= 1;
        if *n == 0 {
            map.remove(&key);
        }
    }
}

/// No address is a trusted proxy.
#[cfg(test)]
pub(crate) fn no_proxies() -> IsProxy {
    Arc::new(|_| false)
}

/// The listener's slots: the shared ones, the ones loopback keeps, and the connections and requests each other
/// address has open.
pub(crate) struct Slots {
    /// what the log calls the listener
    what: &'static str,
    shared: Arc<tokio::sync::Semaphore>,
    reserved: Arc<tokio::sync::Semaphore>,
    per: Mutex<HashMap<IpAddr, usize>>,
    requests: Mutex<HashMap<IpAddr, usize>>,
    per_address: usize,
    is_proxy: IsProxy,
    /// when the last refusal was logged, in seconds since `started` plus a minute, so a flood logs once a minute
    logged: AtomicU64,
    started: Instant,
}

/// One connection's slot, given back when the connection ends.
pub(crate) struct Slot {
    _permit: tokio::sync::OwnedSemaphorePermit,
    counted: Option<(Arc<Slots>, IpAddr)>,
}

impl Drop for Slot {
    fn drop(&mut self) {
        if let Some((slots, key)) = self.counted.take() {
            give(&slots.per, key);
        }
    }
}

impl Slots {
    pub(crate) fn new(what: &'static str, limits: &Limits, is_proxy: IsProxy) -> Arc<Slots> {
        let reserve = limits.loopback_reserve.min(limits.max_connections / 2);
        Arc::new(Slots {
            what,
            requests: Mutex::new(HashMap::new()),
            shared: Arc::new(tokio::sync::Semaphore::new(limits.max_connections - reserve)),
            reserved: Arc::new(tokio::sync::Semaphore::new(reserve)),
            per: Mutex::new(HashMap::new()),
            per_address: limits.per_address,
            is_proxy,
            logged: AtomicU64::new(0),
            started: Instant::now(),
        })
    }

    /// A slot for a connection from `ip`, or which cap refuses it.
    pub(crate) fn admit(self: &Arc<Self>, ip: IpAddr) -> Result<Slot, &'static str> {
        let ip = ip.to_canonical();
        let local = ip.is_loopback();
        let counted = if local || (self.is_proxy)(ip) {
            None
        } else {
            let key = address_key(ip);
            if !take(&self.per, key, self.per_address) {
                return Err("RM_MAX_CONNECTIONS_PER_ADDRESS are open from its address");
            }
            Some((self.clone(), key))
        };
        let permit = self.shared.clone().try_acquire_owned().ok().or_else(|| if local { self.reserved.clone().try_acquire_owned().ok() } else { None });
        match permit {
            Some(p) => Ok(Slot { _permit: p, counted }),
            None => {
                if let Some((_, key)) = counted {
                    give(&self.per, key);
                }
                Err("all its connections are open")
            }
        }
    }

    pub(crate) fn log_refusal(&self, peer: IpAddr, why: &str) {
        let now = self.started.elapsed().as_secs() + 60;
        let last = self.logged.load(Ordering::Relaxed);
        if now >= last + 60 && self.logged.compare_exchange(last, now, Ordering::Relaxed, Ordering::Relaxed).is_ok() {
            tracing::warn!("{}: a connection from {peer} was closed: {why}", self.what);
        }
    }
}

/// What a connection's requests tell its reader: how many are open, since when none is, and whether it became a
/// websocket (which has its own pings and is never idle here).
struct Conn {
    /// the address the connection counts for, when it is not loopback or a trusted proxy
    counted: Option<(Arc<Slots>, IpAddr)>,
    active: AtomicUsize,
    upgraded: AtomicBool,
    idle_since: Mutex<Instant>,
}

impl Conn {
    /// When the connection is idle long enough to be closed; none while a request is open.
    fn idle_deadline(&self, idle: Duration) -> Option<Instant> {
        if self.upgraded.load(Ordering::Relaxed) || self.active.load(Ordering::Relaxed) > 0 {
            return None;
        }
        Some(*self.idle_since.lock() + idle)
    }
}

/// One open request: counted on its connection and for its address while it runs and while its answer is sent.
struct Active(Arc<Conn>, bool);

impl Active {
    /// The request, or none when its address has all the requests it may have open.
    fn start(conn: Arc<Conn>) -> Option<Self> {
        let counted = match &conn.counted {
            Some((slots, key)) if !take(&slots.requests, *key, slots.per_address) => return None,
            Some(_) => true,
            None => false,
        };
        conn.active.fetch_add(1, Ordering::Relaxed);
        Some(Active(conn, counted))
    }
}

impl Drop for Active {
    fn drop(&mut self) {
        if let (true, Some((slots, key))) = (self.1, &self.0.counted) {
            give(&slots.requests, *key);
        }
        if self.0.active.fetch_sub(1, Ordering::Relaxed) == 1 {
            *self.0.idle_since.lock() = Instant::now();
        }
    }
}

/// A connection with its slot, closed by its reader once it has been idle for `idle`, and by its writer once the
/// client has taken nothing for `write_stall`.
pub(crate) struct Held<T> {
    inner: T,
    _slot: Slot,
    conn: Arc<Conn>,
    idle: Duration,
    timer: Pin<Box<tokio::time::Sleep>>,
    write_stall: Duration,
    write_timer: Option<Pin<Box<tokio::time::Sleep>>>,
}

impl<T> Held<T> {
    /// What a write that found the client's window full answers: wait, until the client has taken nothing for
    /// `write_stall`.
    fn stalled<R>(&mut self, cx: &mut Context<'_>, polled: Poll<std::io::Result<R>>) -> Poll<std::io::Result<R>> {
        if polled.is_ready() {
            self.write_timer = None;
            return polled;
        }
        let limit = self.write_stall;
        let timer = self.write_timer.get_or_insert_with(|| Box::pin(tokio::time::sleep(limit)));
        match timer.as_mut().poll(cx) {
            Poll::Ready(()) => Poll::Ready(Err(std::io::Error::new(std::io::ErrorKind::TimedOut, "the client took nothing of the answer"))),
            Poll::Pending => Poll::Pending,
        }
    }
}

impl<T: tokio::io::AsyncRead + Unpin> tokio::io::AsyncRead for Held<T> {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut tokio::io::ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        let this = &mut *self;
        if let Poll::Ready(r) = Pin::new(&mut this.inner).poll_read(cx, buf) {
            return Poll::Ready(r);
        }
        loop {
            if this.timer.as_mut().poll(cx).is_pending() {
                return Poll::Pending;
            }
            let now = tokio::time::Instant::now();
            match this.conn.idle_deadline(this.idle) {
                Some(at) if at <= Instant::now() => return Poll::Ready(Err(std::io::Error::new(std::io::ErrorKind::TimedOut, "the connection was idle"))),
                Some(at) => this.timer.as_mut().reset(now + at.saturating_duration_since(Instant::now())),
                None => this.timer.as_mut().reset(now + this.idle),
            }
        }
    }
}

impl<T: tokio::io::AsyncWrite + Unpin> tokio::io::AsyncWrite for Held<T> {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &[u8]) -> Poll<std::io::Result<usize>> {
        let polled = Pin::new(&mut self.inner).poll_write(cx, buf);
        self.stalled(cx, polled)
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        let polled = Pin::new(&mut self.inner).poll_flush(cx);
        self.stalled(cx, polled)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
    fn poll_write_vectored(mut self: Pin<&mut Self>, cx: &mut Context<'_>, bufs: &[std::io::IoSlice<'_>]) -> Poll<std::io::Result<usize>> {
        let polled = Pin::new(&mut self.inner).poll_write_vectored(cx, bufs);
        self.stalled(cx, polled)
    }
    fn is_write_vectored(&self) -> bool {
        self.inner.is_write_vectored()
    }
}

/// A request body that is ended when it sends nothing for `limit` while it is read; the wait counts from each read
/// that found nothing, so a slow but steady upload is never cut off.
pub(crate) struct Stalling<B> {
    inner: B,
    limit: Duration,
    timer: Option<Pin<Box<tokio::time::Sleep>>>,
}

impl<B> http_body::Body for Stalling<B>
where
    B: http_body::Body + Unpin,
    B::Error: Into<BoxError>,
{
    type Data = B::Data;
    type Error = BoxError;

    fn poll_frame(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Result<http_body::Frame<Self::Data>, Self::Error>>> {
        let this = &mut *self;
        match Pin::new(&mut this.inner).poll_frame(cx) {
            Poll::Ready(frame) => {
                this.timer = None;
                Poll::Ready(frame.map(|f| f.map_err(Into::into)))
            }
            Poll::Pending => {
                let limit = this.limit;
                let timer = this.timer.get_or_insert_with(|| Box::pin(tokio::time::sleep(limit)));
                match timer.as_mut().poll(cx) {
                    Poll::Ready(()) => Poll::Ready(Some(Err("the request body sent nothing for too long".into()))),
                    Poll::Pending => Poll::Pending,
                }
            }
        }
    }

    fn is_end_stream(&self) -> bool {
        self.inner.is_end_stream()
    }

    fn size_hint(&self) -> http_body::SizeHint {
        self.inner.size_hint()
    }
}

/// An answer's body, which keeps its request counted until it is sent.
pub(crate) struct Counted<B> {
    inner: B,
    _active: Option<Active>,
}

impl<B: http_body::Body + Unpin> http_body::Body for Counted<B> {
    type Data = B::Data;
    type Error = B::Error;

    fn poll_frame(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Result<http_body::Frame<Self::Data>, Self::Error>>> {
        Pin::new(&mut self.inner).poll_frame(cx)
    }

    fn is_end_stream(&self) -> bool {
        self.inner.is_end_stream()
    }

    fn size_hint(&self) -> http_body::SizeHint {
        self.inner.size_hint()
    }
}

/// A connection's service: counts its requests for the idle limit and ends a stalled body.
#[derive(Clone)]
pub(crate) struct Tracked<S> {
    inner: S,
    conn: Arc<Conn>,
    stall: Duration,
}

impl<S, B, RB> tower_service::Service<http::Request<B>> for Tracked<S>
where
    S: tower_service::Service<http::Request<Stalling<B>>, Response = http::Response<RB>>,
    S::Future: Send + 'static,
    S::Error: Send + 'static,
    RB: From<&'static str> + Send + 'static,
{
    type Response = http::Response<Counted<RB>>;
    type Error = S::Error;
    type Future = Pin<Box<dyn Future<Output = Result<Self::Response, S::Error>> + Send>>;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), S::Error>> {
        self.inner.poll_ready(cx)
    }

    fn call(&mut self, req: http::Request<B>) -> Self::Future {
        let Some(active) = Active::start(self.conn.clone()) else {
            let mut res = http::Response::new(Counted { inner: RB::from("too many requests at once from this address\n"), _active: None });
            *res.status_mut() = http::StatusCode::TOO_MANY_REQUESTS;
            res.headers_mut().insert(http::header::RETRY_AFTER, http::HeaderValue::from_static("5"));
            return Box::pin(std::future::ready(Ok(res)));
        };
        let stall = self.stall;
        let answer = self.inner.call(req.map(|inner| Stalling { inner, limit: stall, timer: None }));
        Box::pin(async move {
            let res = answer.await?;
            if res.status() == http::StatusCode::SWITCHING_PROTOCOLS {
                active.0.upgraded.store(true, Ordering::Relaxed);
            }
            Ok(res.map(|inner| Counted { inner, _active: Some(active) }))
        })
    }
}

/// Takes a connection when a slot is free, and gives it the idle limit and its service the request limits.
#[derive(Clone)]
pub(crate) struct Capped {
    slots: Arc<Slots>,
    limits: Limits,
}

impl<S> axum_server::accept::Accept<tokio::net::TcpStream, S> for Capped {
    type Stream = Held<tokio::net::TcpStream>;
    type Service = Tracked<S>;
    type Future = std::future::Ready<std::io::Result<(Self::Stream, Self::Service)>>;

    fn accept(&self, stream: tokio::net::TcpStream, service: S) -> Self::Future {
        let peer = match stream.peer_addr() {
            Ok(a) => a.ip(),
            Err(e) => return std::future::ready(Err(e)),
        };
        let slot = match self.slots.admit(peer) {
            Ok(s) => s,
            Err(why) => {
                self.slots.log_refusal(peer, why);
                return std::future::ready(Err(std::io::Error::other(why)));
            }
        };
        let conn = Arc::new(Conn { counted: slot.counted.clone(), active: AtomicUsize::new(0), upgraded: AtomicBool::new(false), idle_since: Mutex::new(Instant::now()) });
        let held = Held {
            inner: stream,
            _slot: slot,
            conn: conn.clone(),
            idle: self.limits.idle,
            timer: Box::pin(tokio::time::sleep(self.limits.idle)),
            write_stall: self.limits.write_stall,
            write_timer: None,
        };
        std::future::ready(Ok((held, Tracked { inner: service, conn, stall: self.limits.body_stall })))
    }
}

/// Serves the router on `addr`, with TLS when given, until `handle` shuts it down. hyper applies its timeouts only with
/// a timer, which neither `axum::serve` nor axum-server gives it. HTTP/2 (over TLS, or a client that starts it on
/// plain HTTP) has no header read timeout: it pings a quiet connection and caps its streams and header bytes instead.
pub(crate) async fn serve(router: axum::Router, addr: SocketAddr, tls: Option<Arc<rustls::ServerConfig>>, handle: axum_server::Handle, limits: Limits, is_proxy: IsProxy) -> std::io::Result<()> {
    use hyper_util::rt::TokioTimer;
    let service = router.into_make_service_with_connect_info::<SocketAddr>();
    let capped = Capped { slots: Slots::new("HTTP", &limits, is_proxy), limits };
    let set = |b: &mut hyper_util::server::conn::auto::Builder<hyper_util::rt::TokioExecutor>| {
        b.http1().timer(TokioTimer::new()).header_read_timeout(limits.header_read);
        b.http2()
            .timer(TokioTimer::new())
            .keep_alive_interval(limits.ping_every)
            .keep_alive_timeout(limits.ping_answer)
            .max_concurrent_streams(limits.streams)
            .max_header_list_size(limits.header_list);
    };
    match tls {
        Some(tls) => {
            let acceptor = axum_server::tls_rustls::RustlsAcceptor::new(axum_server::tls_rustls::RustlsConfig::from_config(tls)).acceptor(capped);
            let mut server = axum_server::bind(addr).acceptor(acceptor).handle(handle);
            set(server.http_builder());
            server.serve(service).await
        }
        None => {
            let mut server = axum_server::bind(addr).acceptor(capped).handle(handle);
            set(server.http_builder());
            server.serve(service).await
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn limits(max: usize, per: usize, reserve: usize) -> Limits {
        Limits { max_connections: max, per_address: per, loopback_reserve: reserve, ..Limits::default() }
    }

    /// One address has a cap of its own; loopback and a trusted proxy do not.
    #[test]
    fn one_address_has_a_cap_of_its_own() {
        let proxy: IpAddr = "192.0.2.9".parse().unwrap();
        let slots = Slots::new("HTTP", &limits(100, 2, 4), Arc::new(move |ip| ip == proxy));
        let (a, b): (IpAddr, IpAddr) = ("198.51.100.1".parse().unwrap(), "198.51.100.2".parse().unwrap());
        let held: Vec<Slot> = (0..2).map(|_| slots.admit(a).unwrap()).collect();
        assert!(slots.admit(a).is_err(), "a third from one address is refused");
        assert!(slots.admit(b).is_ok(), "another address still gets in");
        let proxied: Vec<Slot> = (0..10).map(|_| slots.admit(proxy).unwrap()).collect();
        let local: Vec<Slot> = (0..10).map(|_| slots.admit("127.0.0.1".parse().unwrap()).unwrap()).collect();
        drop(held);
        assert!(slots.admit(a).is_ok(), "a slot given back is taken again");
        assert_eq!(slots.admit("::ffff:198.51.100.1".parse().unwrap()).map(|_| ()), Ok(()), "a mapped address counts as itself");
        drop((proxied, local));
        // IPv6 counts by the /64
        let same: Vec<Slot> = ["2001:db8:1:2::1", "2001:db8:1:2:ffff::9"].iter().map(|a| slots.admit(a.parse().unwrap()).unwrap()).collect();
        assert!(slots.admit("2001:db8:1:2:abcd::1".parse().unwrap()).is_err(), "a third in one /64 is refused");
        assert!(slots.admit("2001:db8:1:3::1".parse().unwrap()).is_ok(), "the next /64 is another address");
        drop(same);
    }

    /// The requests one address has open on all its connections together have the same cap as its connections, so
    /// HTTP/2 streams do not get around it; loopback has none.
    #[tokio::test]
    async fn one_address_has_a_cap_on_its_requests_on_all_its_connections() {
        use tower_service::Service;
        let slots = Slots::new("HTTP", &limits(100, 2, 4), no_proxies());
        let router = axum::Router::new().route("/", axum::routing::get(|| async { "hello" })).route(
            "/wait",
            axum::routing::get(|| async {
                tokio::time::sleep(Duration::from_secs(60)).await;
                "late"
            }),
        );
        let tracked = |slot: &Slot| Tracked {
            inner: router.clone(),
            conn: Arc::new(Conn { counted: slot.counted.clone(), active: AtomicUsize::new(0), upgraded: AtomicBool::new(false), idle_since: Mutex::new(Instant::now()) }),
            stall: Duration::from_secs(60),
        };
        let get = |uri: &str| http::Request::get(uri).body(axum::body::Body::empty()).unwrap();
        let ip: IpAddr = "198.51.100.1".parse().unwrap();
        let (a, b) = (slots.admit(ip).unwrap(), slots.admit(ip).unwrap());
        let (mut one, mut two) = (tracked(&a), tracked(&b));
        // two requests that stay open, one on each connection
        let waiting = (one.call(get("/wait")), two.call(get("/wait")));
        let refused = one.call(get("/")).await.unwrap();
        assert_eq!(refused.status(), http::StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(refused.headers()[http::header::RETRY_AFTER], "5");
        drop(refused);
        // a request that ends gives its place back
        drop(waiting.0);
        assert_eq!(two.call(get("/")).await.unwrap().status(), http::StatusCode::OK);
        drop(waiting.1);
        assert!(slots.requests.lock().is_empty());
        // loopback is not counted
        let local = slots.admit("127.0.0.1".parse().unwrap()).unwrap();
        let mut here = tracked(&local);
        let open: Vec<_> = (0..5).map(|_| here.call(get("/wait"))).collect();
        assert_eq!(here.call(get("/")).await.unwrap().status(), http::StatusCode::OK);
        drop(open);
    }

    /// When every shared slot is taken, loopback still gets in.
    #[test]
    fn loopback_keeps_slots_of_its_own() {
        let slots = Slots::new("HTTP", &limits(6, 100, 2), no_proxies());
        let others: Vec<Slot> = (0..4).map(|i| slots.admit(format!("198.51.100.{i}").parse().unwrap()).unwrap()).collect();
        assert!(slots.admit("198.51.100.9".parse().unwrap()).is_err(), "the shared slots are taken");
        let local: Vec<Slot> = (0..2).map(|_| slots.admit("::1".parse().unwrap()).unwrap()).collect();
        assert!(slots.admit("127.0.0.1".parse().unwrap()).is_err(), "the reserve is used up too");
        drop(others);
        assert!(slots.admit("198.51.100.9".parse().unwrap()).is_ok());
        drop(local);
        // a refused connection gives back the count it took
        let tight = Slots::new("HTTP", &limits(2, 100, 1), no_proxies());
        let _one = tight.admit("198.51.100.1".parse().unwrap()).unwrap();
        assert!(tight.admit("198.51.100.2".parse().unwrap()).is_err());
        assert!(tight.per.lock().get(&"198.51.100.2".parse::<IpAddr>().unwrap()).is_none());
    }
}
