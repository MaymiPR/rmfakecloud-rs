//! Notification hub: pushes sync / document / screenshare events to the websockets of a user's devices.

use crate::util::{b64, now_rfc3339nano};
use serde::Serialize;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use crate::sync::Mutex;
use tokio::sync::mpsc;

/// Messages queued per device before notifications are dropped (a stuck socket must not block the others).
const CLIENT_BUFFER: usize = 64;
/// How long a sync push waits for the devices it reached to ask for the root hash before that is logged as missing.
const PUSH_WAIT: std::time::Duration = std::time::Duration::from_secs(600);
/// Sync pushes followed per user; the oldest is given up beyond this.
const PUSHES_KEPT: usize = 32;

#[allow(clippy::ptr_arg)]
fn empty(s: &String) -> bool {
    s.is_empty()
}
fn not(b: &bool) -> bool {
    !*b
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Attributes {
    #[serde(rename = "auth0UserID")]
    pub auth0_user_id: String,
    #[serde(skip_serializing_if = "not")]
    pub bookmarked: bool,
    #[serde(rename = "deviceID", skip_serializing_if = "empty")]
    pub device_id: String,
    #[serde(rename = "deviceName", skip_serializing_if = "empty")]
    pub device_name: String,
    pub event: String,
    #[serde(skip_serializing_if = "empty")]
    pub id: String,
    #[serde(skip_serializing_if = "empty")]
    pub parent: String,
    #[serde(rename = "sourceDeviceDesc")]
    pub source_device_desc: String,
    #[serde(rename = "sourceDeviceID")]
    pub source_device_id: String,
    #[serde(rename = "type", skip_serializing_if = "empty")]
    pub typ: String,
    #[serde(skip_serializing_if = "empty")]
    pub version: String,
    #[serde(rename = "vissibleName", skip_serializing_if = "empty")]
    pub vissible_name: String,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct NotificationMessage {
    pub attributes: Attributes,
    #[serde(skip_serializing_if = "empty")]
    pub data: String,
    #[serde(rename = "messageId", skip_serializing_if = "empty")]
    pub message_id: String,
    #[serde(rename = "message_id", skip_serializing_if = "empty")]
    pub message_id2: String,
    #[serde(rename = "messageid", skip_serializing_if = "empty")]
    pub message_id3: String,
    #[serde(rename = "publishTime", skip_serializing_if = "empty")]
    pub publish_time: String,
    #[serde(rename = "publish_time", skip_serializing_if = "empty")]
    pub publish_time2: String,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct WsMessage {
    pub message: NotificationMessage,
    #[serde(skip_serializing_if = "empty")]
    pub subscription: String,
}

pub const DOC_ADDED: &str = "DocAdded";
pub const DOC_DELETED: &str = "DocDeleted";
pub const SYNC_COMPLETE: &str = "SyncComplete";
pub const SEARCH_INDEX_UPDATED: &str = "SearchIndexUpdated";
pub const PASSCODE_RESET_APPROVED: &str = "PasscodeResetApproved";
pub const SCREENSHARE_MESSAGE: &str = "ScreenshareMessage";
pub const SCREENSHARE_ROOM_CREATED: &str = "ScreenshareRoomCreated";

#[derive(Clone, Debug, Default)]
pub struct DocumentNotification {
    pub id: String,
    pub typ: String,
    pub version: i64,
    pub parent: String,
    pub name: String,
}

struct Client {
    id: u64,
    device_id: String,
    tx: mpsc::Sender<Arc<String>>,
}

/// A sync push on its way: the devices it reached that have not asked for the root hash since.
struct Push {
    id: String,
    origin: String,
    at: std::time::Instant,
    waiting: Vec<String>,
}

#[derive(Default)]
pub struct Hub {
    clients: Mutex<HashMap<String, Vec<Client>>>,
    next_id: AtomicU64,
    pushes: Mutex<HashMap<String, Vec<Push>>>,
    traffic: Mutex<HashMap<String, Traffic>>,
}

/// What a user's devices last did on the sync API: when one asked for the root hash, when a write (a file or the
/// root) last ended, and how many writes are under way.
#[derive(Clone, Copy, Debug, Default)]
pub struct Traffic {
    pub asked: Option<std::time::Instant>,
    pub wrote: Option<std::time::Instant>,
    pub writing: usize,
}

/// A write under way on the sync API; it ends when this is dropped.
pub struct Writing<'a> {
    hub: &'a Hub,
    uid: String,
}

impl Drop for Writing<'_> {
    fn drop(&mut self) {
        let mut all = self.hub.traffic.lock();
        let t = all.entry(std::mem::take(&mut self.uid)).or_default();
        t.writing = t.writing.saturating_sub(1);
        t.wrote = Some(std::time::Instant::now());
    }
}

/// A device id short enough for a log line.
fn short(id: &str) -> &str {
    id.get(..8).unwrap_or(id)
}

/// Logs and forgets the pushes that waited longer than [`PUSH_WAIT`].
fn expire(list: &mut Vec<Push>) {
    list.retain(|p| {
        let old = p.at.elapsed() >= PUSH_WAIT;
        if old {
            let who: Vec<&str> = p.waiting.iter().map(|d| short(d)).collect();
            tracing::info!("sync push {} ({}): no root request within {} minutes from device {}", p.id, p.origin, PUSH_WAIT.as_secs() / 60, who.join(", "));
        }
        !old
    });
}

fn nano_id() -> String {
    chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default().to_string()
}

impl Hub {
    pub fn new() -> Arc<Hub> {
        Arc::new(Hub::default())
    }

    /// A device of the user starts writing a file or the root; the write ends when the result is dropped.
    pub fn writing(&self, uid: &str) -> Writing<'_> {
        let mut all = self.traffic.lock();
        let t = all.entry(uid.to_string()).or_default();
        // the first write after a root request: how long a device takes to start sending what it has, which is the
        // least a held switch has to wait after a root request with nothing written
        if let Some(asked) = t.asked.filter(|a| t.wrote.is_none_or(|w| w < *a)) {
            tracing::info!("sync: a device of {uid} started writing {} ms after it asked for the root hash", asked.elapsed().as_millis());
        }
        t.writing += 1;
        t.wrote = Some(std::time::Instant::now());
        Writing { hub: self, uid: uid.to_string() }
    }

    pub fn traffic(&self, uid: &str) -> Traffic {
        self.traffic.lock().get(uid).copied().unwrap_or_default()
    }

    /// The devices of the user with a notification socket open now: online, and told of every change.
    pub fn connected(&self, uid: &str) -> std::collections::HashSet<String> {
        self.clients.lock().get(uid).map(|list| list.iter().map(|c| c.device_id.clone()).collect()).unwrap_or_default()
    }

    pub fn client_count(&self) -> usize {
        self.clients.lock().values().map(|v| v.len()).sum()
    }

    /// Registers a websocket; returns its id and the queue of serialized messages to write.
    pub fn connect(&self, uid: &str, device_id: &str) -> (u64, mpsc::Receiver<Arc<String>>) {
        let (tx, rx) = mpsc::channel(CLIENT_BUFFER);
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        self.clients.lock().entry(uid.to_string()).or_default().push(Client { id, device_id: device_id.to_string(), tx });
        (id, rx)
    }

    /// Closes the websockets of one device of an account, as when it is unpaired: their queues go, so each ends at
    /// once. How many it closed.
    pub fn close_device(&self, uid: &str, device_id: &str) -> usize {
        let mut all = self.clients.lock();
        let Some(list) = all.get_mut(uid) else { return 0 };
        let before = list.len();
        list.retain(|c| c.device_id != device_id);
        let closed = before - list.len();
        if list.is_empty() {
            all.remove(uid);
        }
        closed
    }

    pub fn disconnect(&self, uid: &str, id: u64) {
        let mut all = self.clients.lock();
        if let Some(list) = all.get_mut(uid) {
            list.retain(|c| c.id != id);
            if list.is_empty() {
                all.remove(uid);
            }
        }
    }

    /// Sends to all devices of the user except the sender; `to` narrows it to a single device. The devices it
    /// reached.
    fn send(&self, uid: &str, from: &str, to: &str, msg: &WsMessage) -> Vec<String> {
        let Ok(text) = serde_json::to_string(msg) else { return Vec::new() };
        let text = Arc::new(text);
        let all = self.clients.lock();
        let mut reached = Vec::new();
        for c in all.get(uid).map(|v| v.as_slice()).unwrap_or(&[]) {
            if c.device_id == from || (!to.is_empty() && c.device_id != to) {
                continue;
            }
            if c.tx.try_send(text.clone()).is_err() {
                tracing::warn!("dropping notification for device {}", c.device_id);
            } else if !reached.contains(&c.device_id) {
                reached.push(c.device_id.clone());
            }
        }
        reached
    }

    /// What a sync push was sent for, from the id of the client whose change it announces.
    fn origin(&self, uid: &str, from: &str) -> String {
        match from {
            "" => "the server".into(),
            "rmfakecloud-obsidian" => "Obsidian".into(),
            "share" => "a document shared by another user".into(),
            _ if self.clients.lock().get(uid).is_some_and(|l| l.iter().any(|c| c.device_id == from)) => format!("a sync of device {}", short(from)),
            _ => "the web ui".into(),
        }
    }

    /// A device of the user asked for the root hash: logged against each sync push it has not answered yet, with
    /// how long after the push it came.
    pub fn root_asked(&self, uid: &str, device_id: &str) {
        self.traffic.lock().entry(uid.to_string()).or_default().asked = Some(std::time::Instant::now());
        let mut all = self.pushes.lock();
        let Some(list) = all.get_mut(uid) else { return };
        expire(list);
        for p in list.iter_mut() {
            if let Some(i) = p.waiting.iter().position(|d| d == device_id) {
                p.waiting.remove(i);
                tracing::info!("sync push {} ({}): device {} asked for the root hash {:.1} s later", p.id, p.origin, short(device_id), p.at.elapsed().as_secs_f64());
            }
        }
        list.retain(|p| !p.waiting.is_empty());
        if list.is_empty() {
            all.remove(uid);
        }
    }

    /// The sync pushes of the user still waiting for a device to ask for the root hash.
    #[cfg(test)]
    fn waiting_pushes(&self, uid: &str) -> usize {
        self.pushes.lock().get(uid).map_or(0, |l| l.len())
    }

    pub fn notify_sync(&self, uid: &str, device_id: &str) -> String {
        self.push_sync(uid, device_id, "")
    }

    /// Sync now, from the web ui: a sync push to that one device alone, which then syncs as after any change. Whether
    /// it reached the device's open notification socket.
    pub fn sync_now(&self, uid: &str, device_id: &str) -> bool {
        if !self.connected(uid).contains(device_id) {
            return false;
        }
        self.push_sync(uid, "", device_id);
        true
    }

    fn push_sync(&self, uid: &str, device_id: &str, to: &str) -> String {
        let msgid = nano_id();
        let msg = WsMessage {
            message: NotificationMessage {
                message_id3: msgid.clone(),
                attributes: Attributes { auth0_user_id: uid.into(), event: SYNC_COMPLETE.into(), source_device_id: device_id.into(), ..Default::default() },
                ..Default::default()
            },
            ..Default::default()
        };
        let reached = self.send(uid, device_id, to, &msg);
        let origin = self.origin(uid, device_id);
        let who: Vec<&str> = reached.iter().map(|d| short(d)).collect();
        tracing::info!("sync push {msgid} ({origin}): sent to {}", if who.is_empty() { "no connected device".to_string() } else { format!("device {}", who.join(", ")) });
        if !reached.is_empty() {
            let mut all = self.pushes.lock();
            let list = all.entry(uid.to_string()).or_default();
            expire(list);
            if list.len() >= PUSHES_KEPT {
                list.remove(0);
            }
            list.push(Push { id: msgid.clone(), origin, at: std::time::Instant::now(), waiting: reached });
        }
        msgid
    }

    /// Tells the user's tablets that their search index has new pages to fetch.
    pub fn notify_search_index(&self, uid: &str) {
        let msg = WsMessage {
            message: NotificationMessage {
                message_id3: nano_id(),
                attributes: Attributes { auth0_user_id: uid.into(), event: SEARCH_INDEX_UPDATED.into(), ..Default::default() },
                ..Default::default()
            },
            ..Default::default()
        };
        self.send(uid, "", "", &msg);
    }

    pub fn notify(&self, uid: &str, device_id: &str, doc: &DocumentNotification, event: &str) {
        let ts = now_rfc3339nano();
        let id = uuid::Uuid::new_v4().to_string();
        let msg = WsMessage {
            message: NotificationMessage {
                message_id: id.clone(),
                message_id2: id.clone(),
                message_id3: id,
                attributes: Attributes {
                    auth0_user_id: uid.into(),
                    event: event.into(),
                    source_device_desc: "some-client".into(),
                    source_device_id: device_id.into(),
                    id: doc.id.clone(),
                    typ: doc.typ.clone(),
                    version: doc.version.to_string(),
                    vissible_name: doc.name.clone(),
                    parent: doc.parent.clone(),
                    ..Default::default()
                },
                publish_time: ts.clone(),
                publish_time2: ts,
                ..Default::default()
            },
            subscription: "dummy-subscription".into(),
        };
        self.send(uid, device_id, "", &msg);
    }

    pub fn notify_passcode_reset(&self, uid: &str, device_id: &str, device_name: &str, request_id: &str) {
        let msg = WsMessage {
            message: NotificationMessage {
                message_id3: nano_id(),
                data: b64(PASSCODE_RESET_APPROVED.as_bytes()),
                attributes: Attributes {
                    auth0_user_id: uid.into(),
                    device_id: device_id.into(),
                    device_name: device_name.into(),
                    event: PASSCODE_RESET_APPROVED.into(),
                    id: request_id.into(),
                    version: "1".into(),
                    ..Default::default()
                },
                ..Default::default()
            },
            ..Default::default()
        };
        self.send(uid, "", "", &msg);
    }

    fn screenshare(&self, event: &str, uid: &str, from: &str, to: &str, payload: &Value) {
        let id = uuid::Uuid::new_v4().to_string();
        let ts = now_rfc3339nano();
        let msg = WsMessage {
            message: NotificationMessage {
                message_id: id.clone(),
                message_id2: id.clone(),
                message_id3: id,
                attributes: Attributes { auth0_user_id: uid.into(), event: event.into(), source_device_id: from.into(), ..Default::default() },
                publish_time: ts.clone(),
                publish_time2: ts,
                data: b64(payload.to_string().as_bytes()),
            },
            ..Default::default()
        };
        self.send(uid, from, to, &msg);
    }

    pub fn notify_screenshare(&self, uid: &str, from: &str, payload: &Value) {
        self.screenshare(SCREENSHARE_MESSAGE, uid, from, "", payload);
    }

    pub fn notify_screenshare_to(&self, uid: &str, from: &str, to: &str, payload: &Value) {
        self.screenshare(SCREENSHARE_MESSAGE, uid, from, to, payload);
    }

    pub fn notify_screenshare_room_created(&self, uid: &str, from: &str, room_id: &str) {
        self.screenshare(SCREENSHARE_ROOM_CREATED, uid, from, "", &serde_json::json!({ "roomId": room_id }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn search_news_reaches_every_tablet_of_the_user() {
        let hub = Hub::new();
        let (_, mut a) = hub.connect("u", "dev-a");
        let (_, mut other) = hub.connect("other", "dev-c");
        hub.notify_search_index("u");
        let got: Value = serde_json::from_str(&a.recv().await.unwrap()).unwrap();
        assert_eq!(got["message"]["attributes"]["event"], "SearchIndexUpdated");
        assert!(other.try_recv().is_err());
    }

    #[tokio::test]
    async fn routes_to_other_devices_only() {
        let hub = Hub::new();
        let (a_id, mut a) = hub.connect("u", "dev-a");
        let (_b_id, mut b) = hub.connect("u", "dev-b");
        let (_o_id, mut other) = hub.connect("other", "dev-c");
        assert_eq!(hub.client_count(), 3);

        hub.notify_sync("u", "dev-a");
        let got: Value = serde_json::from_str(&b.recv().await.unwrap()).unwrap();
        assert_eq!(got["message"]["attributes"]["event"], "SyncComplete");
        assert_eq!(got["message"]["attributes"]["sourceDeviceID"], "dev-a");
        assert!(got["message"].get("messageId").is_none() && got.get("subscription").is_none());
        assert!(a.try_recv().is_err() && other.try_recv().is_err());

        hub.notify_screenshare_to("u", "web", "dev-a", &serde_json::json!({"type": "answer"}));
        assert!(a.try_recv().is_ok() && b.try_recv().is_err());

        hub.disconnect("u", a_id);
        assert_eq!(hub.client_count(), 2);
    }

    #[tokio::test]
    async fn a_sync_push_waits_for_each_device_it_reached_to_ask_for_the_root() {
        let hub = Hub::new();
        let (_, _a) = hub.connect("u", "dev-a");
        let (_, _b) = hub.connect("u", "dev-b");
        hub.notify_sync("u", "web-browser");
        hub.notify_sync("u", "dev-a");
        assert_eq!(hub.origin("u", "dev-a"), "a sync of device dev-a");
        assert_eq!(hub.origin("u", "rmfakecloud-obsidian"), "Obsidian");
        assert_eq!(hub.origin("u", "0f0e0d0c-browser"), "the web ui");
        assert_eq!(hub.waiting_pushes("u"), 2);
        // dev-b answers both; dev-a was the source of the second, so only the first waits on it
        hub.root_asked("u", "dev-b");
        assert_eq!(hub.waiting_pushes("u"), 1);
        hub.root_asked("u", "dev-a");
        assert_eq!(hub.waiting_pushes("u"), 0);
        // a push that reached no device is not followed; another user's request changes nothing
        hub.notify_sync("nobody", "web");
        hub.root_asked("other", "dev-a");
        assert_eq!(hub.waiting_pushes("nobody"), 0);
        // at most PUSHES_KEPT are followed
        for _ in 0..PUSHES_KEPT + 5 {
            hub.notify_sync("u", "web");
        }
        assert_eq!(hub.waiting_pushes("u"), PUSHES_KEPT);
    }

    #[test]
    fn a_device_with_an_open_socket_is_connected() {
        let hub = Hub::new();
        assert!(hub.connected("u").is_empty());
        let (id, _rx) = hub.connect("u", "tablet");
        let (_, _rx2) = hub.connect("other", "phone");
        assert_eq!(hub.connected("u").into_iter().collect::<Vec<_>>(), ["tablet"]);
        hub.disconnect("u", id);
        assert!(hub.connected("u").is_empty());
    }

    #[test]
    fn traffic_follows_root_requests_and_writes() {
        let hub = Hub::new();
        assert!(hub.traffic("u").asked.is_none() && hub.traffic("u").wrote.is_none());
        hub.root_asked("u", "dev-a");
        assert!(hub.traffic("u").asked.is_some() && hub.traffic("other").asked.is_none());
        {
            let _w = hub.writing("u");
            assert_eq!(hub.traffic("u").writing, 1);
        }
        let t = hub.traffic("u");
        assert!(t.writing == 0 && t.wrote.is_some_and(|w| w >= t.asked.unwrap()));
    }

    #[tokio::test]
    async fn slow_client_does_not_block() {
        let hub = Hub::new();
        let (_id, _rx) = hub.connect("u", "slow");
        for _ in 0..(CLIENT_BUFFER + 10) {
            hub.notify_sync("u", "x");
        }
    }

    #[test]
    fn doc_message_shape_matches_go() {
        let hub = Hub::new();
        let (_i, mut rx) = hub.connect("u", "d");
        hub.notify("u", "web", &DocumentNotification { id: "1".into(), typ: "DocumentType".into(), version: 2, parent: "p".into(), name: "n".into() }, DOC_ADDED);
        let got: Value = serde_json::from_str(&rx.try_recv().unwrap()).unwrap();
        let keys: Vec<&String> = got["message"]["attributes"].as_object().unwrap().keys().collect();
        assert_eq!(keys, ["auth0UserID", "event", "id", "parent", "sourceDeviceDesc", "sourceDeviceID", "type", "version", "vissibleName"]);
        assert_eq!(got["subscription"], "dummy-subscription");
        assert_eq!(got["message"]["messageId"], got["message"]["message_id"]);
    }
}
