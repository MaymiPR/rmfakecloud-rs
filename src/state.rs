//! In-memory state: pairing codes, passcode reset requests and screenshare rooms.

use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Arc;
use crate::sync::Mutex;
use std::time::{Duration, Instant};
use tokio::sync::Notify;

// ---- pairing codes

pub const CODE_VALIDITY: Duration = Duration::from_secs(5 * 60);

#[derive(Default)]
pub struct CodeConnector {
    inner: Mutex<Codes>,
}
#[derive(Default)]
struct Codes {
    by_code: HashMap<String, (String, Instant)>,
    by_uid: HashMap<String, String>,
}

impl CodeConnector {
    /// A fresh one-time code for the user; an earlier unused code is revoked.
    pub fn new_code(&self, uid: &str) -> String {
        const LETTERS: &[u8] = b"abcdefghijklmnopqrstuvwxyz";
        let code: String = (0..8).map(|_| LETTERS[rand::random::<usize>() % LETTERS.len()] as char).collect();
        let mut c = self.inner.lock();
        let now = Instant::now();
        c.by_code.retain(|_, (_, t)| now.duration_since(*t) < CODE_VALIDITY);
        if let Some(old) = c.by_uid.insert(uid.to_string(), code.clone()) {
            c.by_code.remove(&old);
        }
        c.by_code.insert(code.clone(), (uid.to_string(), now));
        code
    }

    pub fn consume_code(&self, code: &str) -> Option<String> {
        let mut c = self.inner.lock();
        let (uid, created) = c.by_code.remove(code)?;
        c.by_uid.remove(&uid);
        (created.elapsed() < CODE_VALIDITY).then_some(uid)
    }
}

// ---- passcode resets

pub const RESET_TTL_HOURS: i64 = 24;

#[derive(Clone, Debug, Serialize)]
pub struct PasscodeReset {
    #[serde(rename = "DeviceID")]
    pub device_id: String,
    #[serde(rename = "DeviceName")]
    pub device_name: String,
    #[serde(rename = "RequestID")]
    pub request_id: String,
    #[serde(rename = "Created")]
    pub created: DateTime<Utc>,
    #[serde(rename = "Expires")]
    pub expires: DateTime<Utc>,
    #[serde(rename = "Approved")]
    pub approved: bool,
}

#[derive(Default)]
pub struct PasscodeStore {
    items: Mutex<HashMap<String, (String, PasscodeReset)>>,
}

impl PasscodeStore {
    pub fn create(&self, uid: &str, req: PasscodeReset) -> Result<(), &'static str> {
        if req.request_id.is_empty() {
            return Err("missing RequestID");
        }
        let mut items = self.items.lock();
        // a request id belongs to whoever created it first; another account can not take it over
        if let Some((owner, existing)) = items.get(&req.request_id) {
            if owner != uid && Utc::now() <= existing.expires {
                return Err("request id in use");
            }
        }
        items.insert(req.request_id.clone(), (uid.to_string(), req));
        Ok(())
    }

    pub fn get(&self, uid: &str, request_id: &str) -> Option<PasscodeReset> {
        let mut items = self.items.lock();
        let (owner, item) = items.get(request_id)?;
        if Utc::now() > item.expires {
            items.remove(request_id);
            return None;
        }
        (owner == uid).then(|| item.clone())
    }

    pub fn list_for_user(&self, uid: &str) -> Vec<PasscodeReset> {
        let mut items = self.items.lock();
        let now = Utc::now();
        items.retain(|_, (_, i)| now <= i.expires);
        let mut out: Vec<PasscodeReset> = items.values().filter(|(o, i)| o == uid && !i.approved).map(|(_, i)| i.clone()).collect();
        out.sort_by_key(|i| i.created);
        out
    }

    pub fn approve(&self, uid: &str, request_id: &str) -> Option<PasscodeReset> {
        let mut items = self.items.lock();
        let (owner, item) = items.get_mut(request_id)?;
        if Utc::now() > item.expires {
            items.remove(request_id);
            return None;
        }
        if owner != uid {
            return None;
        }
        item.approved = true;
        Some(item.clone())
    }

    pub fn delete(&self, uid: &str, request_id: &str) -> bool {
        let mut items = self.items.lock();
        match items.get(request_id) {
            Some((owner, _)) if owner == uid => items.remove(request_id).is_some(),
            _ => false,
        }
    }
}

// ---- screenshare rooms

const ROOM_TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Clone, Debug, Serialize)]
pub struct RoomClient {
    #[serde(rename = "clientId")]
    pub client_id: String,
    #[serde(rename = "userId")]
    pub user_id: String,
    #[serde(rename = "isOwner")]
    pub is_owner: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct RoomMessage {
    #[serde(rename = "type")]
    pub typ: String,
    #[serde(rename = "clientId", skip_serializing_if = "String::is_empty")]
    pub sender_client_id: String,
    #[serde(rename = "targetClientId", skip_serializing_if = "String::is_empty")]
    pub target_client_id: String,
    pub payload: Value,
}

pub struct Room {
    pub room_id: String,
    pub created_at: DateTime<Utc>,
    last_activity: Instant,
    participants: Vec<RoomClient>,
    owner_user_id: String,
    messages: Vec<RoomMessage>,
    notify: Arc<Notify>,
}

#[derive(Default)]
pub struct RoomManager {
    rooms: Mutex<HashMap<String, Room>>,
}

fn has_offer(msgs: &[RoomMessage]) -> bool {
    msgs.iter().any(|m| {
        let mut typ = m.payload.get("type").and_then(|t| t.as_str()).unwrap_or("");
        // the tablet wraps webrtc messages: {"type":"webtrc","payload":{"type":"offer",...}}
        if typ == "webtrc" {
            if let Some(inner) = m.payload.pointer("/payload/type").and_then(|t| t.as_str()) {
                typ = inner;
            }
        }
        typ == "offer"
    })
}

impl RoomManager {
    pub fn new() -> Arc<RoomManager> {
        let rm = Arc::new(RoomManager::default());
        let weak = Arc::downgrade(&rm);
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(async move {
                let mut tick = tokio::time::interval(Duration::from_secs(15));
                loop {
                    tick.tick().await;
                    let Some(rm) = weak.upgrade() else { break };
                    rm.expire();
                }
            });
        }
        rm
    }

    fn expire(&self) {
        self.rooms.lock().retain(|id, r| {
            let keep = r.last_activity.elapsed() <= ROOM_TIMEOUT;
            if !keep {
                tracing::info!("Screenshare: expired room={id} (no keepalive)");
            }
            keep
        });
    }

    fn new_room(room_id: String, user_id: &str, device_id: &str) -> Room {
        Room {
            room_id,
            created_at: Utc::now(),
            last_activity: Instant::now(),
            participants: vec![RoomClient { client_id: device_id.into(), user_id: user_id.into(), is_owner: true }],
            owner_user_id: user_id.into(),
            messages: vec![],
            notify: Arc::new(Notify::new()),
        }
    }

    /// (room id, created at)
    pub fn create_room(&self, user_id: &str, device_id: &str) -> (String, DateTime<Utc>) {
        let room = Self::new_room(uuid::Uuid::new_v4().to_string(), user_id, device_id);
        let out = (room.room_id.clone(), room.created_at);
        tracing::info!("Screenshare: created room={} user={user_id} device={device_id}", room.room_id);
        self.rooms.lock().insert(room.room_id.clone(), room);
        out
    }

    /// Re-creates a room the server forgot (restart) when its owner keeps it alive. True when restored.
    pub fn restore_room(&self, room_id: &str, user_id: &str, device_id: &str) -> bool {
        let mut rooms = self.rooms.lock();
        if rooms.contains_key(room_id) {
            return false;
        }
        rooms.insert(room_id.to_string(), Self::new_room(room_id.to_string(), user_id, device_id));
        true
    }

    pub fn keepalive(&self, room_id: &str) {
        if let Some(r) = self.rooms.lock().get_mut(room_id) {
            r.last_activity = Instant::now();
        }
    }

    pub fn room_info(&self, room_id: &str) -> Option<(DateTime<Utc>, Vec<RoomClient>)> {
        self.rooms.lock().get(room_id).map(|r| (r.created_at, r.participants.clone()))
    }

    /// The owner of a room, used to keep one account from touching another account's room.
    pub fn room_owner(&self, room_id: &str) -> Option<String> {
        self.rooms.lock().get(room_id).map(|r| r.owner_user_id.clone())
    }

    pub fn clients(&self, room_id: &str) -> Vec<RoomClient> {
        self.room_info(room_id).map(|r| r.1).unwrap_or_default()
    }

    #[cfg(test)]
    pub fn room_exists(&self, room_id: &str) -> bool {
        self.rooms.lock().contains_key(room_id)
    }

    /// A broadcast starts a new exchange, older messages are dropped.
    pub fn add_broadcast(&self, room_id: &str, sender: &str, payload: Value) {
        if let Some(r) = self.rooms.lock().get_mut(room_id) {
            r.messages = vec![RoomMessage { typ: "broadcast".into(), sender_client_id: sender.into(), target_client_id: String::new(), payload }];
        }
    }

    pub fn add_direct(&self, room_id: &str, sender: &str, target: &str, payload: Value) {
        if let Some(r) = self.rooms.lock().get_mut(room_id) {
            r.messages.push(RoomMessage { typ: "direct".into(), sender_client_id: sender.into(), target_client_id: target.into(), payload });
            r.notify.notify_waiters();
        }
    }

    pub fn messages(&self, room_id: &str, after: usize) -> Vec<RoomMessage> {
        match self.rooms.lock().get(room_id) {
            Some(r) if after < r.messages.len() => r.messages[after..].to_vec(),
            _ => vec![],
        }
    }

    /// Waits until the room holds an sdp offer, then a little longer for the ice candidates that follow it.
    pub async fn wait_for_offer(&self, room_id: &str, after: usize, timeout: Duration) -> Option<Vec<RoomMessage>> {
        let notify = self.rooms.lock().get(room_id)?.notify.clone();
        let deadline = tokio::time::Instant::now() + timeout;
        while !has_offer(&self.messages(room_id, after)) {
            if tokio::time::Instant::now() >= deadline {
                return None;
            }
            let _ = tokio::time::timeout(Duration::from_millis(250), notify.notified()).await;
        }
        let settle = tokio::time::Instant::now() + Duration::from_secs(3);
        while tokio::time::Instant::now() < settle {
            if tokio::time::timeout(Duration::from_millis(300), notify.notified()).await.is_err() {
                break;
            }
        }
        Some(self.messages(room_id, after))
    }

    pub fn add_participant(&self, room_id: &str, client_id: &str, user_id: &str) {
        if let Some(r) = self.rooms.lock().get_mut(room_id) {
            r.participants.retain(|p| p.client_id != client_id || p.user_id != user_id);
            r.participants.push(RoomClient { client_id: client_id.into(), user_id: user_id.into(), is_owner: false });
        }
    }

    /// Removes the participant `client_id` of the account `user_id` (a client id alone is chosen by the client: another
    /// account's participant of the same id stays).
    pub fn remove_participant(&self, user_id: &str, client_id: &str) {
        let mut rooms = self.rooms.lock();
        let is_it = |p: &RoomClient| p.client_id == client_id && p.user_id == user_id;
        let hit = rooms.iter().find(|(_, r)| r.participants.iter().any(is_it)).map(|(id, _)| id.clone());
        if let Some(id) = hit {
            let r = rooms.get_mut(&id).unwrap();
            r.participants.retain(|p| !is_it(p));
            if r.participants.is_empty() {
                rooms.remove(&id);
            }
        }
    }

    pub fn delete_all_for_user(&self, user_id: &str) {
        self.rooms.lock().retain(|_, r| r.owner_user_id != user_id);
    }

    pub fn delete_room(&self, room_id: &str) {
        self.rooms.lock().remove(room_id);
    }

    /// The user's newest room, if any.
    pub fn find_active_room(&self, user_id: &str) -> Option<String> {
        self.rooms.lock().values().filter(|r| r.owner_user_id == user_id).max_by_key(|r| r.created_at).map(|r| r.room_id.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn codes_are_single_use_and_replaced() {
        let c = CodeConnector::default();
        let first = c.new_code("u");
        let second = c.new_code("u");
        assert_eq!(first.len(), 8);
        assert!(c.consume_code(&first).is_none(), "a new code revokes the old one");
        assert_eq!(c.consume_code(&second).as_deref(), Some("u"));
        assert!(c.consume_code(&second).is_none());
    }

    #[test]
    fn passcode_resets_are_per_user() {
        let s = PasscodeStore::default();
        let now = Utc::now();
        let mk = |id: &str, exp| PasscodeReset { device_id: "d".into(), device_name: "n".into(), request_id: id.into(), created: now, expires: exp, approved: false };
        s.create("alice", mk("r1", now + chrono::Duration::hours(1))).unwrap();
        assert!(s.create("alice", mk("", now)).is_err());
        assert!(s.create("mallory", mk("r1", now + chrono::Duration::hours(1))).is_err());
        assert!(s.get("mallory", "r1").is_none());
        assert!(s.approve("mallory", "r1").is_none());
        assert!(!s.delete("mallory", "r1"));
        assert_eq!(s.list_for_user("alice").len(), 1);
        assert!(s.approve("alice", "r1").unwrap().approved);
        assert!(s.list_for_user("alice").is_empty(), "approved requests leave the list");
        assert!(s.get("alice", "r1").unwrap().approved);
        s.create("alice", mk("old", now - chrono::Duration::hours(1))).unwrap();
        assert!(s.get("alice", "old").is_none());
    }

    #[tokio::test]
    async fn rooms_and_offer_wait() {
        let rm = RoomManager::new();
        let (id, _) = rm.create_room("u", "tablet");
        assert_eq!(rm.find_active_room("u").as_deref(), Some(id.as_str()));
        assert!(rm.find_active_room("other").is_none());
        assert_eq!(rm.room_owner(&id).as_deref(), Some("u"));
        rm.add_broadcast(&id, "web", json!({"type": "request-offer"}));
        assert!(rm.wait_for_offer(&id, 1, Duration::from_millis(300)).await.is_none());
        let rm2 = rm.clone();
        let id2 = id.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(100)).await;
            rm2.add_direct(&id2, "tablet", "web", json!({"type": "webtrc", "payload": {"type": "offer", "sdp": "x"}}));
        });
        let msgs = rm.wait_for_offer(&id, 1, Duration::from_secs(5)).await.unwrap();
        assert_eq!(msgs.len(), 1);
        assert_eq!(serde_json::to_value(&msgs[0]).unwrap()["targetClientId"], "web");
        rm.add_participant(&id, "web", "u");
        assert_eq!(rm.clients(&id).len(), 2);
        rm.remove_participant("other", "web");
        assert_eq!(rm.clients(&id).len(), 2, "another account's client of the same id leaves nobody");
        rm.remove_participant("u", "web");
        rm.remove_participant("u", "tablet");
        assert!(!rm.room_exists(&id), "an empty room is removed");
        assert!(rm.restore_room(&id, "u", "tablet"));
        assert!(!rm.restore_room(&id, "u", "tablet"));
        rm.delete_all_for_user("u");
        assert!(rm.wait_for_offer(&id, 0, Duration::from_millis(10)).await.is_none());
    }
}
