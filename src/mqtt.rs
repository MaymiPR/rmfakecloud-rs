//! A small MQTT broker (3.1.1 and 5) for screenshare signaling. The tablet and the desktop apps connect
//! over TCP/TLS on MQTT_PORT, the web ui over the `/mqtt` websocket.
//!
//! Scope: authenticated clients, per-user topic ACL, QoS 0/1 delivery (QoS 2 is acknowledged and delivered
//! once), wildcard subscriptions. No retained messages, sessions or wills; signaling does not use them.

use crate::state::RoomManager;
use anyhow::{anyhow, bail, Context, Result};
use bytes::BytesMut;
use mqttbytes::{v4, v5, QoS};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use crate::sync::Mutex;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::mpsc;

const MAX_PACKET: usize = 1 << 20;
const OUT_QUEUE: usize = 256;
/// Connections at once, signed in or not: what a Pi carries without trouble (a tablet and a browser per account).
pub(crate) const MAX_CONNECTIONS: usize = 256;
/// Signed-in connections of one account at once.
const MAX_PER_ACCOUNT: usize = 16;

/// A token's account and device (empty for the web ui's), or None when it does not let its client in.
type Validator = dyn Fn(&str) -> Option<(String, String)> + Send + Sync;

struct Client {
    client_id: String,
    user_id: String,
    /// the device the token was made for: a tablet or app, empty for the web ui
    device_id: String,
    subs: Vec<String>,
    tx: mpsc::Sender<(String, Vec<u8>, QoS)>,
}

pub struct Broker {
    clients: Mutex<HashMap<u64, Client>>,
    next: AtomicU64,
    validate: Box<Validator>,
    rooms: Arc<RoomManager>,
    ice_servers: Vec<Value>,
    slots: Arc<tokio::sync::Semaphore>,
}

/// Where the bytes of a connection come from.
pub enum Transport {
    Stream(Box<dyn Duplex>),
    Ws(Box<axum::extract::ws::WebSocket>),
}

pub trait Duplex: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Duplex for T {}

impl Transport {
    /// Appends more bytes to `buf`; Ok(false) on a clean end.
    async fn read(&mut self, buf: &mut BytesMut) -> Result<bool> {
        match self {
            Transport::Stream(s) => Ok(s.read_buf(buf).await? > 0),
            Transport::Ws(ws) => loop {
                match ws.recv().await {
                    Some(Ok(axum::extract::ws::Message::Binary(b))) => {
                        buf.extend_from_slice(&b);
                        return Ok(true);
                    }
                    Some(Ok(axum::extract::ws::Message::Close(_))) | None => return Ok(false),
                    Some(Ok(axum::extract::ws::Message::Text(_))) => bail!("message type not binary"),
                    Some(Ok(_)) => continue,
                    Some(Err(e)) => return Err(e.into()),
                }
            },
        }
    }

    /// Ends the connection politely (TLS close_notify / websocket close frame).
    async fn close(&mut self) {
        match self {
            Transport::Stream(s) => {
                let _ = s.shutdown().await;
            }
            Transport::Ws(ws) => {
                let _ = ws.send(axum::extract::ws::Message::Close(None)).await;
            }
        }
    }

    async fn write(&mut self, data: BytesMut) -> Result<()> {
        match self {
            Transport::Stream(s) => {
                s.write_all(&data).await?;
                s.flush().await?;
            }
            Transport::Ws(ws) => ws.send(axum::extract::ws::Message::Binary(data.freeze())).await?,
        }
        Ok(())
    }
}

/// Packets the broker reacts to, independent of the protocol version.
enum In {
    Publish { topic: String, payload: Vec<u8>, qos: QoS, pkid: u16 },
    Subscribe { pkid: u16, filters: Vec<(String, QoS)> },
    Unsubscribe { pkid: u16, filters: Vec<String> },
    PubRel(u16),
    Ping,
    Disconnect,
    Other,
}

struct Connect {
    v5: bool,
    client_id: String,
    username: String,
    password: String,
    keep_alive: u16,
}

/// The protocol level byte of a CONNECT packet, once enough of it arrived.
fn connect_level(buf: &[u8]) -> Option<Result<u8>> {
    if buf.is_empty() {
        return None;
    }
    if buf[0] >> 4 != 1 {
        return Some(Err(anyhow!("first packet is not CONNECT")));
    }
    // skip the remaining-length varint
    let mut i = 1;
    loop {
        let b = *buf.get(i)?;
        i += 1;
        if b & 0x80 == 0 {
            break;
        }
        if i > 5 {
            return Some(Err(anyhow!("malformed remaining length")));
        }
    }
    let name_len = u16::from_be_bytes([*buf.get(i)?, *buf.get(i + 1)?]) as usize;
    Some(Ok(*buf.get(i + 2 + name_len)?))
}

fn read_packet(buf: &mut BytesMut, is_v5: bool) -> Result<Option<In>> {
    macro_rules! decode {
        ($m:ident, $unsub:ident) => {
            match $m::read(buf, MAX_PACKET) {
                Ok($m::Packet::Publish(p)) => In::Publish { topic: p.topic, payload: p.payload.to_vec(), qos: p.qos, pkid: p.pkid },
                Ok($m::Packet::Subscribe(s)) => In::Subscribe { pkid: s.pkid, filters: s.filters.into_iter().map(|f| (f.path, f.qos)).collect() },
                Ok($m::Packet::Unsubscribe(u)) => In::Unsubscribe { pkid: u.pkid, filters: u.$unsub },
                Ok($m::Packet::PubRel(p)) => In::PubRel(p.pkid),
                Ok($m::Packet::PingReq) => In::Ping,
                Ok(_) => In::Other,
                Err(mqttbytes::Error::InsufficientBytes(_)) => return Ok(None),
                Err(e) => bail!("mqtt: {e:?}"),
            }
        };
    }
    // v5 DISCONNECT may carry a reason, both versions end the session
    if !buf.is_empty() && buf[0] >> 4 == 14 {
        buf.clear();
        return Ok(Some(In::Disconnect));
    }
    Ok(Some(if is_v5 { decode!(v5, filters) } else { decode!(v4, topics) }))
}

fn encode<F: FnOnce(&mut BytesMut) -> std::result::Result<usize, mqttbytes::Error>>(f: F) -> Result<BytesMut> {
    let mut b = BytesMut::new();
    f(&mut b).map_err(|e| anyhow!("mqtt encode: {e:?}"))?;
    Ok(b)
}

fn connack(is_v5: bool, ok: bool) -> Result<BytesMut> {
    if is_v5 {
        // encoded by hand: the codec leaves out the mandatory (empty) property list
        let reason = if ok { 0x00 } else { 0x86 };
        Ok(BytesMut::from(&[0x20u8, 0x03, 0x00, reason, 0x00][..]))
    } else {
        let code = if ok { v4::ConnectReturnCode::Success } else { v4::ConnectReturnCode::BadUserNamePassword };
        encode(|b| v4::ConnAck::new(code, false).write(b))
    }
}

/// MQTT 5 UNSUBACK: packet id, empty properties and one "success" reason per filter.
fn unsuback_v5(pkid: u16, filters: usize) -> BytesMut {
    let n = filters.min(100);
    let mut b = BytesMut::from(&[0xB0u8, (3 + n) as u8][..]);
    b.extend_from_slice(&pkid.to_be_bytes());
    b.extend_from_slice(&[0x00]);
    b.extend(std::iter::repeat_n(0x00u8, n));
    b
}

fn publish(is_v5: bool, topic: &str, payload: &[u8], qos: QoS, pkid: u16) -> Result<BytesMut> {
    if is_v5 {
        let mut p = v5::Publish::new(topic, qos, payload.to_vec());
        p.pkid = pkid;
        encode(|b| p.write(b))
    } else {
        let mut p = v4::Publish::new(topic, qos, payload.to_vec());
        p.pkid = pkid;
        encode(|b| p.write(b))
    }
}

/// A user may only touch their own topics.
pub fn acl_allows(user_id: &str, topic: &str, write: bool) -> bool {
    if user_id.is_empty() {
        return false;
    }
    topic.starts_with(&format!("user/{user_id}/"))
        || topic.starts_with(&format!("remarkable/screenshare/signaling/user/{user_id}/"))
        || (!write && topic == "remarkable/screenshare/signaling")
}

impl Broker {
    pub fn new(validate: Box<Validator>, rooms: Arc<RoomManager>, ice_servers: Vec<Value>) -> Arc<Broker> {
        Arc::new(Broker { clients: Mutex::new(HashMap::new()), next: AtomicU64::new(1), validate, rooms, ice_servers, slots: Arc::new(tokio::sync::Semaphore::new(MAX_CONNECTIONS)) })
    }

    /// Delivers a message to every subscription that matches and that the subscriber may read.
    pub fn publish(&self, topic: &str, payload: &[u8], qos: QoS) {
        for c in self.clients.lock().values() {
            if c.subs.iter().any(|f| mqttbytes::matches(topic, f)) && acl_allows(&c.user_id, topic, false) && c.tx.try_send((topic.to_string(), payload.to_vec(), qos)).is_err() {
                tracing::warn!("MQTT: dropping message for slow client {}", c.client_id);
            }
        }
    }

    pub fn publish_signaling(&self, user_id: &str, client_id: &str, payload: &[u8]) {
        self.publish(&format!("user/{user_id}/client/{client_id}/signaling/screenshare"), payload, QoS::AtLeastOnce);
    }

    pub fn has_connected_client(&self, user_id: &str) -> bool {
        let prefix = format!("{user_id}-");
        self.clients.lock().values().any(|c| c.user_id == user_id || c.client_id.starts_with(&prefix))
    }
}

/// How the start log names the MQTT listener.
fn listener_kind(tls: bool, address: std::net::IpAddr) -> &'static str {
    match (tls, address.is_loopback()) {
        (true, _) => "TLS",
        (false, true) => "plain, this machine only",
        (false, false) => "plain",
    }
}

/// The start warning for plain MQTT on this machine only: a reMarkable before software 3.27 that was sent to the
/// published port gets no screen share, and nothing else would say so.
pub fn loopback_warning(tls: bool, address: std::net::IpAddr) -> Option<String> {
    (!tls && address.is_loopback()).then(|| {
        format!(
            "MQTT has no TLS (TLS_CERT, TLS_KEY), so it listens on {address} only: screen sharing on a reMarkable before \
             software 3.27 works only through a proxy on this machine that ends TLS. Set TLS_CERT and TLS_KEY to reach it \
             from the network, or MQTT_LISTEN_ADDRESS for a proxy in another container; software 3.27 and later does not \
             use MQTT"
        )
    })
}

impl Broker {
    /// Listens for raw MQTT on `address`:`port`, with TLS when a config is given, and says where. A connection takes
    /// its slot (`limits`: all of them, per address, loopback's own) as it comes, before its TLS handshake, which has
    /// `limits.header_read` to end.
    pub async fn listen(self: Arc<Self>, address: std::net::IpAddr, port: &str, tls: Option<Arc<rustls::ServerConfig>>, limits: &crate::listen::Limits, is_proxy: crate::listen::IsProxy) -> Result<std::net::SocketAddr> {
        let port: u16 = port.parse().with_context(|| format!("invalid MQTT_PORT {port:?}"))?;
        let listener = tokio::net::TcpListener::bind((address, port)).await?;
        let bound = listener.local_addr()?;
        tracing::info!("MQTT TCP listener ({}) on {bound}", listener_kind(tls.is_some(), address));
        let acceptor = tls.map(tokio_rustls::TlsAcceptor::from);
        let slots = crate::listen::Slots::new("MQTT", limits, is_proxy);
        let handshake = limits.header_read;
        tokio::spawn(async move {
            loop {
                let Ok((sock, peer)) = listener.accept().await else { continue };
                let slot = match slots.admit(peer.ip()) {
                    Ok(s) => s,
                    Err(why) => {
                        slots.log_refusal(peer.ip(), why);
                        continue;
                    }
                };
                let (broker, acceptor) = (self.clone(), acceptor.clone());
                tokio::spawn(async move {
                    let _slot = slot;
                    let transport = match acceptor {
                        Some(a) => match tokio::time::timeout(handshake, a.accept(sock)).await {
                            Ok(Ok(s)) => Transport::Stream(Box::new(s)),
                            _ => return,
                        },
                        None => Transport::Stream(Box::new(sock)),
                    };
                    if let Err(e) = broker.serve(transport).await {
                        tracing::debug!("MQTT: connection from {peer} ended: {e}");
                    }
                });
            }
        });
        Ok(bound)
    }

    async fn read_connect(&self, t: &mut Transport, buf: &mut BytesMut) -> Result<Connect> {
        loop {
            if let Some(level) = connect_level(buf) {
                let is_v5 = level? == 5;
                let packet = if is_v5 {
                    match v5::read(buf, MAX_PACKET) {
                        Ok(v5::Packet::Connect(c)) => Some((c.client_id, c.login.map(|l| (l.username, l.password)), c.keep_alive)),
                        Err(mqttbytes::Error::InsufficientBytes(_)) => None,
                        other => bail!("expected CONNECT, got {other:?}"),
                    }
                } else {
                    match v4::read(buf, MAX_PACKET) {
                        Ok(v4::Packet::Connect(c)) => Some((c.client_id, c.login.map(|l| (l.username, l.password)), c.keep_alive)),
                        Err(mqttbytes::Error::InsufficientBytes(_)) => None,
                        other => bail!("expected CONNECT, got {other:?}"),
                    }
                };
                if let Some((client_id, login, keep_alive)) = packet {
                    let (username, password) = login.unwrap_or_default();
                    return Ok(Connect { v5: is_v5, client_id, username, password, keep_alive });
                }
            }
            if buf.len() > MAX_PACKET || !t.read(buf).await? {
                bail!("closed before CONNECT");
            }
        }
    }

    /// Closes the connections of one device of an account, as when it is unpaired: its queue goes, so its session
    /// ends at once. How many it closed.
    pub fn close_device(&self, user_id: &str, device_id: &str) -> usize {
        if device_id.is_empty() {
            return 0;
        }
        let mut clients = self.clients.lock();
        let before = clients.len();
        clients.retain(|_, c| !(c.user_id == user_id && c.device_id == device_id));
        before - clients.len()
    }

    /// Closes the web ui's MQTT sessions of an account (those without a device), as when its sessions end with a
    /// password change. How many it closed.
    pub fn close_web(&self, user_id: &str) -> usize {
        let mut clients = self.clients.lock();
        let before = clients.len();
        clients.retain(|_, c| !(c.user_id == user_id && c.device_id.is_empty()));
        before - clients.len()
    }

    /// A session as one held by a connection, for tests elsewhere: its queue ends when the session is closed.
    #[cfg(test)]
    pub fn fake_session(&self, user_id: &str, device_id: &str) -> mpsc::Receiver<(String, Vec<u8>, QoS)> {
        let (tx, rx) = mpsc::channel(1);
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        self.clients.lock().insert(id, Client { client_id: format!("fake-{id}"), user_id: user_id.into(), device_id: device_id.into(), subs: Vec::new(), tx });
        rx
    }

    /// Runs one client connection to its end.
    pub async fn serve(self: Arc<Self>, mut t: Transport) -> Result<()> {
        let Ok(_slot) = self.slots.clone().try_acquire_owned() else {
            tracing::warn!("MQTT: {MAX_CONNECTIONS} connections at once, one more is closed");
            t.close().await;
            return Ok(());
        };
        let mut buf = BytesMut::with_capacity(4096);
        let c = tokio::time::timeout(Duration::from_secs(15), self.read_connect(&mut t, &mut buf)).await.map_err(|_| anyhow!("CONNECT timeout"))??;
        // the token travels as the password (tablet) or as the username (web ui)
        let token = if c.password.is_empty() { &c.username } else { &c.password };
        let Some((user_id, device_id)) = (self.validate)(token).filter(|(u, _)| !u.is_empty()) else {
            tracing::warn!("MQTT: authentication failed client_id={}", c.client_id);
            t.write(connack(c.v5, false)?).await?;
            t.close().await;
            return Ok(());
        };
        if self.clients.lock().values().filter(|k| k.user_id == user_id).count() >= MAX_PER_ACCOUNT {
            tracing::warn!("MQTT: {MAX_PER_ACCOUNT} connections of user_id={user_id} at once, one more is refused");
            t.write(connack(c.v5, false)?).await?;
            t.close().await;
            return Ok(());
        }
        let client_id = if c.client_id.is_empty() { format!("auto-{}", uuid::Uuid::new_v4()) } else { c.client_id.clone() };
        t.write(connack(c.v5, true)?).await?;
        tracing::info!("MQTT: client connected client_id={client_id} user_id={user_id}");

        let (tx, mut rx) = mpsc::channel(OUT_QUEUE);
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        self.clients.lock().insert(id, Client { client_id: client_id.clone(), user_id: user_id.clone(), device_id, subs: vec![], tx });
        let res = self.session(&mut t, &mut buf, &mut rx, id, &c, &client_id, &user_id).await;
        t.close().await;
        self.clients.lock().remove(&id);
        self.rooms.remove_participant(&user_id, &client_id);
        tracing::info!("MQTT: client disconnected client_id={client_id} user_id={user_id}");
        res
    }

    #[allow(clippy::too_many_arguments)]
    async fn session(&self, t: &mut Transport, buf: &mut BytesMut, rx: &mut mpsc::Receiver<(String, Vec<u8>, QoS)>, id: u64, c: &Connect, client_id: &str, user_id: &str) -> Result<()> {
        let idle = if c.keep_alive == 0 { Duration::from_secs(3600) } else { Duration::from_secs(c.keep_alive as u64 * 3 / 2 + 5) };
        let mut next_pkid: u16 = 0;
        loop {
            // handle everything already buffered
            while let Some(p) = read_packet(buf, c.v5)? {
                match p {
                    In::Ping => {
                        if let Some(room) = self.rooms.find_active_room(user_id) {
                            self.rooms.keepalive(&room);
                        }
                        t.write(if c.v5 { encode(|b| v5::PingResp.write(b))? } else { encode(|b| v4::PingResp.write(b))? }).await?;
                    }
                    In::Subscribe { pkid, filters } => {
                        let mut v4codes = Vec::new();
                        let mut v5codes = Vec::new();
                        for (f, qos) in filters {
                            let granted = qos.min_at_least_once();
                            if mqttbytes::valid_filter(&f) && filter_allowed(user_id, &f) {
                                if let Some(cl) = self.clients.lock().get_mut(&id) {
                                    cl.subs.push(f);
                                }
                                v4codes.push(v4::SubscribeReasonCode::Success(granted));
                                v5codes.push(match granted {
                                    QoS::AtMostOnce => v5::SubscribeReasonCode::QoS0,
                                    _ => v5::SubscribeReasonCode::QoS1,
                                });
                            } else {
                                tracing::warn!("MQTT ACL: DENY client_id={client_id} user_id={user_id} action=READ topic={f}");
                                v4codes.push(v4::SubscribeReasonCode::Failure);
                                v5codes.push(v5::SubscribeReasonCode::NotAuthorized);
                            }
                        }
                        t.write(if c.v5 { encode(|b| v5::SubAck::new(pkid, v5codes).write(b))? } else { encode(|b| v4::SubAck::new(pkid, v4codes).write(b))? }).await?;
                    }
                    In::Unsubscribe { pkid, filters } => {
                        if let Some(cl) = self.clients.lock().get_mut(&id) {
                            cl.subs.retain(|s| !filters.contains(s));
                        }
                        t.write(if c.v5 { unsuback_v5(pkid, filters.len()) } else { encode(|b| v4::UnsubAck::new(pkid).write(b))? }).await?;
                    }
                    In::Publish { topic, payload, qos, pkid } => {
                        match qos {
                            QoS::AtLeastOnce => t.write(if c.v5 { encode(|b| v5::PubAck::new(pkid).write(b))? } else { encode(|b| v4::PubAck::new(pkid).write(b))? }).await?,
                            QoS::ExactlyOnce => t.write(if c.v5 { encode(|b| v5::PubRec::new(pkid).write(b))? } else { encode(|b| v4::PubRec::new(pkid).write(b))? }).await?,
                            QoS::AtMostOnce => {}
                        }
                        if mqttbytes::valid_topic(&topic) && acl_allows(user_id, &topic, true) {
                            self.on_publish(client_id, user_id, &topic, &payload, qos);
                            self.publish(&topic, &payload, qos);
                        } else {
                            tracing::warn!("MQTT ACL: DENY client_id={client_id} user_id={user_id} action=WRITE topic={topic}");
                        }
                    }
                    In::PubRel(pkid) => t.write(if c.v5 { encode(|b| v5::PubComp::new(pkid).write(b))? } else { encode(|b| v4::PubComp::new(pkid).write(b))? }).await?,
                    In::Disconnect => return Ok(()),
                    In::Other => {}
                }
            }
            if buf.len() > MAX_PACKET {
                bail!("packet too large");
            }
            tokio::select! {
                more = tokio::time::timeout(idle, t.read(buf)) => match more {
                    Ok(Ok(true)) => {}
                    Ok(Ok(false)) => return Ok(()),
                    Ok(Err(e)) => return Err(e),
                    Err(_) => bail!("keep alive timeout"),
                },
                out = rx.recv() => {
                    let Some((topic, payload, qos)) = out else { return Ok(()) };
                    let qos = qos.min_at_least_once();
                    let pkid = if qos == QoS::AtMostOnce { 0 } else { next_pkid = next_pkid.checked_add(1).unwrap_or(1); next_pkid };
                    t.write(publish(c.v5, &topic, &payload, qos, pkid)?).await?;
                }
            }
        }
    }

    fn send_json(&self, topic: &str, v: &Value, qos: QoS) {
        self.publish(topic, v.to_string().as_bytes(), qos);
    }

    /// Screenshare signaling: rooms are created/joined over well-known topics.
    fn on_publish(&self, client_id: &str, user_id: &str, topic: &str, payload: &[u8], qos: QoS) {
        if let Some(room) = self.rooms.find_active_room(user_id) {
            self.rooms.keepalive(&room);
        }
        let Ok(msg) = serde_json::from_slice::<Value>(payload) else { return };
        let s = |k: &str| msg.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
        let typ = s("type");
        let msg_payload = msg.get("payload").cloned().unwrap_or(Value::Null);

        if topic.starts_with("remarkable/screenshare/signaling/user/") {
            let parts: Vec<&str> = topic.split('/').collect();
            if parts.len() < 7 {
                return;
            }
            // the ACL already tied parts[4] to this user
            let sender = parts[6];
            let active = || self.rooms.find_active_room(user_id);
            match typ.as_str() {
                "create-room" => {
                    let room_id = match active() {
                        Some(existing) => {
                            self.rooms.add_participant(&existing, sender, user_id);
                            existing
                        }
                        None => self.rooms.create_room(user_id, sender).0,
                    };
                    self.send_json(&format!("user/{user_id}/signaling"), &json!({"type": "room-created", "room": s("room"), "roomId": room_id}), qos);
                }
                "join-auth-room" | "join-active-room" => {
                    let room_id = Some(s("roomId")).filter(|r| !r.is_empty()).or_else(active).filter(|r| self.rooms.room_owner(r).as_deref() == Some(user_id));
                    match room_id {
                        None => self.send_json(&format!("user/{user_id}/client/{sender}/signaling/"), &json!({"type": "room-not-found"}), qos),
                        Some(room_id) => {
                            self.rooms.add_participant(&room_id, sender, user_id);
                            let resp = json!({"type": "room-joined", "roomId": room_id, "iceServers": {"ice_servers": self.ice_servers}});
                            self.send_json(&format!("user/{user_id}/client/{sender}/signaling/room/{room_id}"), &resp, qos);
                        }
                    }
                }
                "broadcast" => {
                    let Some(room_id) = Some(s("roomId")).filter(|r| !r.is_empty()).or_else(active).filter(|r| self.rooms.room_owner(r).as_deref() == Some(user_id)) else { return };
                    let out = json!({"type": "broadcast", "clientId": sender, "payload": msg_payload});
                    for peer in self.rooms.clients(&room_id).into_iter().filter(|p| p.client_id != sender) {
                        self.send_json(&format!("user/{}/client/{}/signaling/{room_id}", peer.user_id, peer.client_id), &out, qos);
                    }
                    self.rooms.add_broadcast(&room_id, sender, msg_payload);
                }
                "direct" => {
                    let target = s("clientId");
                    if target.is_empty() {
                        return;
                    }
                    let room_id = Some(s("roomId")).filter(|r| !r.is_empty()).or_else(active).filter(|r| self.rooms.room_owner(r).as_deref() == Some(user_id)).unwrap_or_default();
                    let out = json!({"type": "direct", "clientId": sender, "payload": msg_payload});
                    self.send_json(&format!("user/{user_id}/client/{target}/signaling/{room_id}"), &out, qos);
                    if !room_id.is_empty() {
                        self.rooms.add_direct(&room_id, sender, &target, msg_payload);
                    }
                }
                other => tracing::warn!("MQTT: unknown signaling message type={other} from client_id={sender}"),
            }
        } else if topic.starts_with("user/") && topic.contains("/signaling") && (typ == "direct" || typ == "broadcast") {
            // signaling a client published straight to a peer topic is mirrored into the room for the web ui
            let Some(room_id) = self.rooms.find_active_room(user_id) else { return };
            let sender = Some(s("clientId")).filter(|c| !c.is_empty()).unwrap_or_else(|| client_id.to_string());
            if typ == "direct" {
                let target = topic.split('/').nth(3).unwrap_or("").to_string();
                self.rooms.add_direct(&room_id, &sender, &target, msg_payload);
            } else {
                self.rooms.add_broadcast(&room_id, &sender, msg_payload);
            }
        }
    }
}

/// A subscription filter is allowed when everything it can match is readable by the user.
fn filter_allowed(user_id: &str, filter: &str) -> bool {
    // the fixed prefix up to the first wildcard decides; wildcards may only appear below the user's own prefix
    let fixed: String = filter.split('/').take_while(|l| *l != "+" && *l != "#").collect::<Vec<_>>().join("/");
    let probe = if fixed.len() == filter.len() { fixed } else { format!("{fixed}/") };
    acl_allows(user_id, &probe, false)
}

trait QosExt {
    fn min_at_least_once(self) -> QoS;
}
impl QosExt for QoS {
    /// The broker delivers at most QoS 1.
    fn min_at_least_once(self) -> QoS {
        match self {
            QoS::AtMostOnce => QoS::AtMostOnce,
            _ => QoS::AtLeastOnce,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The packet reader meets bytes from anyone before a login: damaged, cut short or random packets of either
    /// version are an error or a wait for more, never a panic.
    #[test]
    fn damaged_packets_are_refused_without_a_panic() {
        use rand::{Rng, SeedableRng};
        let mut valid = Vec::new();
        for f in [
            |b: &mut BytesMut| v4::Connect::new("client").write(b),
            |b: &mut BytesMut| { let mut p = v4::Publish::new("a/b", QoS::AtLeastOnce, vec![1, 2, 3]); p.pkid = 1; p.write(b) },
            |b: &mut BytesMut| { let mut p = v4::Subscribe::new("a/#", QoS::AtMostOnce); p.pkid = 3; p.write(b) },
            |b: &mut BytesMut| v5::Connect::new("client").write(b),
            |b: &mut BytesMut| { let mut p = v5::Publish::new("a/b", QoS::ExactlyOnce, vec![4; 40]); p.pkid = 2; p.write(b) },
            |b: &mut BytesMut| { let mut p = v5::Subscribe::new("a/+", QoS::AtLeastOnce); p.pkid = 4; p.write(b) },
        ] {
            let mut b = BytesMut::new();
            f(&mut b).unwrap();
            valid.push(b.to_vec());
        }
        let mut rng = rand::rngs::StdRng::seed_from_u64(7);
        for i in 0..200_000 {
            let mut bytes = if i % 4 == 0 {
                (0..rng.gen_range(0..64)).map(|_| rng.gen()).collect::<Vec<u8>>()
            } else {
                let mut b = valid[i % valid.len()].clone();
                for _ in 0..rng.gen_range(1..6) {
                    let at = rng.gen_range(0..b.len());
                    match rng.gen_range(0..3) {
                        0 => b[at] = rng.gen(),
                        1 => b.truncate(at.max(1)),
                        _ => b.insert(at, rng.gen()),
                    }
                }
                b
            };
            // the fixed header says CONNECT, as the first packet does
            if i % 8 == 1 {
                bytes[0] = 0x10;
            }
            let read = std::panic::catch_unwind(|| {
                let _ = v4::read(&mut BytesMut::from(&bytes[..]), MAX_PACKET);
                let _ = v5::read(&mut BytesMut::from(&bytes[..]), MAX_PACKET);
            });
            assert!(read.is_ok(), "a panic on {bytes:02x?}");
        }
    }

    fn broker() -> Arc<Broker> {
        // "token-alice" lets alice in from the web ui, "token-alice@tablet1" from her device tablet1
        Broker::new(
            Box::new(|t: &str| t.strip_prefix("token-").map(|u| u.split_once('@').map_or((u.to_string(), String::new()), |(u, d)| (u.to_string(), d.to_string())))),
            RoomManager::new(),
            vec![json!({"url": "stun:x"})],
        )
    }

    async fn connect(b: &Arc<Broker>, client_id: &str, token: &str, v5proto: bool) -> tokio::io::DuplexStream {
        let (mut client, server) = tokio::io::duplex(1 << 16);
        let b = b.clone();
        tokio::spawn(async move { b.serve(Transport::Stream(Box::new(server))).await });
        let mut out = BytesMut::new();
        if v5proto {
            let mut c = v5::Connect::new(client_id);
            c.login = Some(v5::Login::new("", token));
            c.write(&mut out).unwrap();
        } else {
            let mut c = v4::Connect::new(client_id);
            c.login = Some(v4::Login::new(token, ""));
            c.write(&mut out).unwrap();
        }
        client.write_all(&out).await.unwrap();
        client
    }

    async fn next_v4(c: &mut tokio::io::DuplexStream, buf: &mut BytesMut) -> v4::Packet {
        loop {
            match v4::read(buf, MAX_PACKET) {
                Ok(p) => return p,
                Err(mqttbytes::Error::InsufficientBytes(_)) => {
                    let n = tokio::time::timeout(Duration::from_secs(5), c.read_buf(buf)).await.expect("timeout").unwrap();
                    assert!(n > 0, "connection closed");
                }
                Err(e) => panic!("{e:?}"),
            }
        }
    }

    async fn send(c: &mut tokio::io::DuplexStream, f: impl FnOnce(&mut BytesMut)) {
        let mut out = BytesMut::new();
        f(&mut out);
        c.write_all(&out).await.unwrap();
    }

    /// Unpaired: the device's open connections close at once; the account's other devices and its web ui stay.
    #[tokio::test]
    async fn closing_a_device_ends_its_sessions_only() {
        let b = broker();
        let mut gone = connect(&b, "tablet", "token-alice@tablet1", false).await;
        let mut other = connect(&b, "app", "token-alice@phone", false).await;
        let mut web = connect(&b, "web", "token-alice", false).await;
        let mut bob = connect(&b, "bob", "token-bob@tablet1", false).await;
        for c in [&mut gone, &mut other, &mut web, &mut bob] {
            let mut buf = BytesMut::new();
            assert!(matches!(next_v4(c, &mut buf).await, v4::Packet::ConnAck(a) if a.code == v4::ConnectReturnCode::Success));
        }
        assert_eq!(b.close_device("alice", ""), 0, "no device: nothing closes");
        assert_eq!(b.close_device("alice", "tablet1"), 1);
        let mut buf = [0u8; 16];
        let n = tokio::time::timeout(Duration::from_secs(5), gone.read(&mut buf)).await.expect("closed at once").unwrap();
        assert_eq!(n, 0, "the unpaired device's connection ends");
        for c in [&mut other, &mut web, &mut bob] {
            send(c, |o| { v4::PingReq.write(o).unwrap(); }).await;
            let mut buf = BytesMut::new();
            assert!(matches!(next_v4(c, &mut buf).await, v4::Packet::PingResp), "the others stay");
        }
    }

    /// The account's sessions ended (a password change): its web ui connections close at once; its devices and another
    /// account's web ui stay.
    #[tokio::test]
    async fn closing_an_account_s_web_ui_ends_those_sessions_only() {
        let b = broker();
        let mut web = connect(&b, "web", "token-alice", false).await;
        let mut tablet = connect(&b, "tablet", "token-alice@tablet1", false).await;
        let mut bob = connect(&b, "bob", "token-bob", false).await;
        for c in [&mut web, &mut tablet, &mut bob] {
            let mut buf = BytesMut::new();
            assert!(matches!(next_v4(c, &mut buf).await, v4::Packet::ConnAck(a) if a.code == v4::ConnectReturnCode::Success));
        }
        assert_eq!(b.close_web("alice"), 1);
        let mut buf = [0u8; 16];
        let n = tokio::time::timeout(Duration::from_secs(5), web.read(&mut buf)).await.expect("closed at once").unwrap();
        assert_eq!(n, 0, "the web ui's connection ends");
        for c in [&mut tablet, &mut bob] {
            send(c, |o| { v4::PingReq.write(o).unwrap(); }).await;
            let mut buf = BytesMut::new();
            assert!(matches!(next_v4(c, &mut buf).await, v4::Packet::PingResp), "the others stay");
        }
    }

    /// A connection of another account that uses the same client id leaves a room's participant alone when it ends.
    #[tokio::test]
    async fn a_client_id_of_another_account_removes_no_participant() {
        let b = broker();
        let (room, _) = b.rooms.create_room("alice", "tab");
        let mut bob = connect(&b, "tab", "token-bob", false).await;
        let mut buf = BytesMut::new();
        assert!(matches!(next_v4(&mut bob, &mut buf).await, v4::Packet::ConnAck(a) if a.code == v4::ConnectReturnCode::Success));
        drop(bob);
        for _ in 0..50 {
            if !b.has_connected_client("bob") {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(!b.has_connected_client("bob"));
        assert!(b.rooms.room_exists(&room), "alice's room keeps her tablet");
    }

    #[tokio::test]
    async fn an_account_has_a_connection_cap() {
        let b = broker();
        let mut open = Vec::new();
        for i in 0..MAX_PER_ACCOUNT {
            let mut c = connect(&b, &format!("carol-{i}"), "token-carol", false).await;
            let mut buf = BytesMut::new();
            assert!(matches!(next_v4(&mut c, &mut buf).await, v4::Packet::ConnAck(a) if a.code == v4::ConnectReturnCode::Success));
            open.push(c);
        }
        let mut one_more = connect(&b, "carol-x", "token-carol", false).await;
        let mut buf = BytesMut::new();
        assert!(matches!(next_v4(&mut one_more, &mut buf).await, v4::Packet::ConnAck(a) if a.code == v4::ConnectReturnCode::BadUserNamePassword));
        let mut dave = connect(&b, "dave-web", "token-dave", false).await;
        let mut buf = BytesMut::new();
        assert!(matches!(next_v4(&mut dave, &mut buf).await, v4::Packet::ConnAck(a) if a.code == v4::ConnectReturnCode::Success), "another account still connects");
    }

    #[tokio::test]
    async fn auth_subscribe_publish_and_acl() {
        let b = broker();
        let mut bad = connect(&b, "x", "wrong", false).await;
        let mut buf = BytesMut::new();
        assert!(matches!(next_v4(&mut bad, &mut buf).await, v4::Packet::ConnAck(a) if a.code == v4::ConnectReturnCode::BadUserNamePassword));

        let mut alice = connect(&b, "alice-web", "token-alice", false).await;
        let mut abuf = BytesMut::new();
        assert!(matches!(next_v4(&mut alice, &mut abuf).await, v4::Packet::ConnAck(a) if a.code == v4::ConnectReturnCode::Success));
        send(&mut alice, |o| {
            v4::Subscribe::new_many(vec![v4::SubscribeFilter::new("user/alice/#".into(), QoS::AtLeastOnce), v4::SubscribeFilter::new("user/bob/#".into(), QoS::AtMostOnce), v4::SubscribeFilter::new("#".into(), QoS::AtMostOnce)]).write(o).unwrap();
        })
        .await;
        let v4::Packet::SubAck(ack) = next_v4(&mut alice, &mut abuf).await else { panic!() };
        assert_eq!(ack.return_codes, vec![v4::SubscribeReasonCode::Success(QoS::AtLeastOnce), v4::SubscribeReasonCode::Failure, v4::SubscribeReasonCode::Failure]);
        assert!(b.has_connected_client("alice") && !b.has_connected_client("bob"));

        // bob (protocol 5) can not publish into alice's topics, alice's tablet can
        let mut bob = connect(&b, "bob-tablet", "token-bob", true).await;
        let mut bbuf = BytesMut::new();
        loop {
            match v5::read(&mut bbuf, MAX_PACKET) {
                Ok(v5::Packet::ConnAck(a)) => {
                    assert_eq!(a.code, v5::ConnectReturnCode::Success);
                    assert_eq!(connack(true, true).unwrap()[..], [0x20, 0x03, 0x00, 0x00, 0x00]);
                    assert_eq!(unsuback_v5(7, 2)[..], [0xB0, 0x05, 0x00, 0x07, 0x00, 0x00, 0x00]);
                    break;
                }
                Err(mqttbytes::Error::InsufficientBytes(_)) => assert!(bob.read_buf(&mut bbuf).await.unwrap() > 0, "closed"),
                other => panic!("unexpected {other:?}"),
            }
        }
        send(&mut bob, |o| {
            v5::Publish::new("user/alice/signaling", QoS::AtMostOnce, "evil").write(o).unwrap();
        })
        .await;
        let mut tablet = connect(&b, "alice-tablet", "token-alice", false).await;
        let mut tbuf = BytesMut::new();
        next_v4(&mut tablet, &mut tbuf).await;
        send(&mut tablet, |o| {
            let mut p = v4::Publish::new("user/alice/client/alice-web/signaling/x", QoS::AtLeastOnce, "hello");
            p.pkid = 7;
            p.write(o).unwrap();
        })
        .await;
        assert!(matches!(next_v4(&mut tablet, &mut tbuf).await, v4::Packet::PubAck(a) if a.pkid == 7));
        let v4::Packet::Publish(got) = next_v4(&mut alice, &mut abuf).await else { panic!() };
        assert_eq!((got.topic.as_str(), &got.payload[..], got.qos), ("user/alice/client/alice-web/signaling/x", b"hello".as_slice(), QoS::AtLeastOnce));

        b.publish_signaling("alice", "alice-web", b"{}");
        let v4::Packet::Publish(got) = next_v4(&mut alice, &mut abuf).await else { panic!() };
        assert_eq!(got.topic, "user/alice/client/alice-web/signaling/screenshare");

        send(&mut alice, |o| {
            v4::PingReq.write(o).unwrap();
        })
        .await;
        assert!(matches!(next_v4(&mut alice, &mut abuf).await, v4::Packet::PingResp));
    }

    #[tokio::test]
    async fn screenshare_room_flow() {
        let b = broker();
        let mut web = connect(&b, "web", "token-u", false).await;
        let mut wbuf = BytesMut::new();
        next_v4(&mut web, &mut wbuf).await;
        send(&mut web, |o| {
            v4::Subscribe::new("user/u/#", QoS::AtMostOnce).write(o).unwrap();
        })
        .await;
        next_v4(&mut web, &mut wbuf).await;

        let mut tablet = connect(&b, "tablet", "token-u", false).await;
        let mut tbuf = BytesMut::new();
        next_v4(&mut tablet, &mut tbuf).await;
        send(&mut tablet, |o| {
            v4::Publish::new("remarkable/screenshare/signaling/user/u/client/tablet", QoS::AtMostOnce, r#"{"type":"create-room","room":"r"}"#).write(o).unwrap();
        })
        .await;
        let v4::Packet::Publish(created) = next_v4(&mut web, &mut wbuf).await else { panic!() };
        let created: Value = serde_json::from_slice(&created.payload).unwrap();
        assert_eq!(created["type"], "room-created");
        let room = created["roomId"].as_str().unwrap().to_string();
        assert_eq!(b.rooms.find_active_room("u").as_deref(), Some(room.as_str()));

        send(&mut web, |o| {
            v4::Publish::new("remarkable/screenshare/signaling/user/u/client/web", QoS::AtMostOnce, r#"{"type":"join-active-room"}"#).write(o).unwrap();
        })
        .await;
        let v4::Packet::Publish(joined) = next_v4(&mut web, &mut wbuf).await else { panic!() };
        assert_eq!(joined.topic, format!("user/u/client/web/signaling/room/{room}"));
        let joined: Value = serde_json::from_slice(&joined.payload).unwrap();
        assert_eq!(joined["iceServers"]["ice_servers"][0]["url"], "stun:x");
        assert_eq!(b.rooms.clients(&room).len(), 2);

        drop(tablet);
        drop(web);
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(!b.rooms.room_exists(&room), "room goes away with its last participant");
    }

    /// The start log says where plain MQTT listens, and warns once when that is this machine only.
    #[test]
    fn the_start_names_where_plain_mqtt_listens() {
        let (lo, any): (std::net::IpAddr, std::net::IpAddr) = ("127.0.0.1".parse().unwrap(), "0.0.0.0".parse().unwrap());
        assert_eq!(listener_kind(false, lo), "plain, this machine only");
        assert_eq!(listener_kind(false, any), "plain");
        assert_eq!(listener_kind(true, lo), "TLS");
        assert!(loopback_warning(false, lo).unwrap().contains("TLS_CERT"));
        assert!(loopback_warning(false, "::1".parse().unwrap()).is_some());
        assert!(loopback_warning(false, any).is_none() && loopback_warning(true, lo).is_none());
    }

    #[test]
    fn acl_and_filters() {
        assert!(acl_allows("u", "user/u/x", true));
        assert!(!acl_allows("u", "user/u2/x", false));
        assert!(!acl_allows("u", "user/uu/x", false));
        assert!(acl_allows("u", "remarkable/screenshare/signaling", false));
        assert!(!acl_allows("u", "remarkable/screenshare/signaling", true));
        assert!(!acl_allows("", "user//x", true));
        assert!(filter_allowed("u", "user/u/#"));
        assert!(filter_allowed("u", "user/u/client/+/signaling"));
        assert!(!filter_allowed("u", "user/+/signaling"));
        assert!(!filter_allowed("u", "#"));
        assert!(filter_allowed("u", "remarkable/screenshare/signaling"));
    }
}
