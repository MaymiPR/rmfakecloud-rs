//! The Config tool: the tablet's settings file (`xochitl.conf`) read with its secrets left out, one setting changed
//! at a time, and the whole file put back from one of the copies kept before each change (dispatcher 25).

use super::{status, FLOOR_DISPATCHER, steady, system_of, tested, Conn, LinkError, Links, Output};
use serde_json::{json, Value};
use std::time::Duration;

/// Writing stops and starts the interface.
const WRITE: Duration = Duration::from_secs(180);

/// A section's or a setting's name: a plain word, as the dispatcher shows them.
fn word(s: &str) -> bool {
    !s.is_empty() && s.len() <= 64 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// A setting that holds a secret: never shown, never set.
pub fn secret(key: &str) -> bool {
    let k = key.to_ascii_lowercase();
    ["token", "password", "passphrase", "secret", "email", "key"].iter().any(|w| k.contains(w))
}

/// A value the link sets: one line of at most 300 plain characters.
fn plain(v: &str) -> bool {
    v.len() <= 300 && v.bytes().all(|b| (b' '..=b'~').contains(&b))
}

/// A copy's name, as the dispatcher makes them: `xochitl.conf.<time>Z.<pid>`.
fn copy_name(n: &str) -> bool {
    n.strip_prefix("xochitl.conf.").is_some_and(|rest| !rest.is_empty() && rest.len() <= 40 && rest.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.') && rest.contains('Z'))
}

/// What `conf-read` says, as the page shows it: sections in the file's order, each with its settings; hidden ones
/// have no value. The copies, newest first.
pub fn conf_of(stdout: &str) -> Option<Value> {
    let mut lines = stdout.lines();
    if lines.next()?.trim() != "homecloud-link conf" {
        return None;
    }
    let mut sections: Vec<(String, Vec<Value>)> = Vec::new();
    let mut copies = Vec::new();
    let mut add = |sec: &str, item: Value| match sections.iter_mut().find(|(s, _)| s == sec) {
        Some((_, items)) => items.push(item),
        None => sections.push((sec.to_string(), vec![item])),
    };
    for line in lines {
        if let Some(rest) = line.strip_prefix("set ") {
            let Some((sec, kv)) = rest.split_once(' ') else { continue };
            let Some((key, value)) = kv.split_once('=') else { continue };
            if word(sec) && word(key) && !secret(key) {
                add(sec, json!({"key": key, "value": value}));
            }
        } else if let Some(rest) = line.strip_prefix("hidden ") {
            if let Some((sec, key)) = rest.split_once(' ').filter(|(s, k)| word(s) && word(k)) {
                add(sec, json!({"key": key, "hidden": true}));
            }
        } else if let Some(name) = line.strip_prefix("copy ").filter(|n| copy_name(n)) {
            copies.push(name.to_string());
        }
    }
    copies.sort();
    copies.reverse();
    Some(json!({
        "sections": sections.into_iter().map(|(name, settings)| json!({"name": name, "settings": settings})).collect::<Vec<_>>(),
        "copies": copies,
    }))
}

impl Links {
    /// A connection to a linked tablet whose dispatcher has the Config tool, under the tablet's hold.
    async fn config_conn(&self, device: &str) -> Result<(super::Held<'_>, Conn), LinkError> {
        let held = self.hold_after_reads(device, "a change of the tablet's settings").await?;
        let info = self.info(device).filter(|i| i.linked).ok_or(LinkError::NotLinked)?;
        let key = self.key(device)?;
        let mut conn = Self::reach(&info).await?;
        conn.key(&key).await?;
        let (version, dispatcher, _) = status(&mut conn).await?;
        if dispatcher < FLOOR_DISPATCHER {
            conn.close().await;
            return Err(LinkError::Outdated);
        }
        if !tested(&version) {
            conn.close().await;
            return Err(LinkError::Untested(version));
        }
        Ok((held, conn))
    }

    /// The tablet's settings, with its secrets left out, and the copies kept before each change.
    pub async fn conf_read(&self, device: &str) -> Result<Value, LinkError> {
        let (_held, mut conn) = self.config_conn(device).await?;
        let out = conn.run("conf-read", b"").await;
        conn.close().await;
        let out = out?;
        if out.code != Some(0) {
            return Err(LinkError::Failed(format!("the tablet did not read its settings: {}", out.stderr.trim().trim_start_matches("homecloud-link: "))));
        }
        conf_of(&out.stdout).ok_or_else(|| LinkError::Failed("the tablet did not say what its settings are".into()))
    }

    /// One setting changed: `section` and `key` are plain words and not a secret, `value` one plain line. A copy is
    /// kept first; the interface restarts to read it.
    pub async fn conf_set(&self, device: &str, section: &str, key: &str, value: &str) -> Result<Value, LinkError> {
        if !word(section) || !word(key) || secret(key) || !plain(value) {
            return Err(LinkError::Refused("not a setting the link changes".into()));
        }
        let mut line = value.to_string();
        line.push('\n');
        self.conf_write(device, &format!("conf-set {section} {key}"), line.as_bytes(), &format!("{section} {key}")).await
    }

    /// The whole settings file put back from one of its copies; the file as it is now is kept as a copy first.
    pub async fn conf_restore(&self, device: &str, copy: &str) -> Result<Value, LinkError> {
        if !copy_name(copy) {
            return Err(LinkError::Refused("not a copy of the tablet's settings".into()));
        }
        self.conf_write(device, &format!("conf-restore {copy}"), b"", &format!("the copy {copy}")).await
    }

    async fn conf_write(&self, device: &str, command: &str, input: &[u8], what: &str) -> Result<Value, LinkError> {
        let (_held, mut conn) = self.config_conn(device).await?;
        let result = async {
            steady(&mut conn).await?;
            let out: Output = conn.run_for(command, input, WRITE).await?;
            if out.code == Some(3) {
                return Err(LinkError::Failing);
            }
            let verb = command.split(' ').next().unwrap_or("");
            let said = out.stdout.trim().strip_prefix(&format!("homecloud-link {verb}")).filter(|_| out.code == Some(0)).map(str::to_string);
            let ok = said.is_some();
            tracing::info!(target: "audit", "tablet link: {verb} {what} of device {device}: {}", if ok { "ok" } else { "failed" });
            let said = said.ok_or_else(|| LinkError::Failed(format!("the tablet did not change its settings: {}", out.stderr.trim().trim_start_matches("homecloud-link: "))))?;
            let read: std::collections::BTreeMap<&str, &str> = said.split_whitespace().filter_map(|kv| kv.split_once('=')).collect();
            let mods = read.get("mods").copied().unwrap_or("");
            Ok(json!({ "backup": read.get("backup").copied().unwrap_or(""), "restarted": true, "mods": mods == "yes" || mods == "none" }))
        }
        .await;
        // what the system reads now (automatic updates, the USB web interface), for the tablet's page
        if result.is_ok() {
            if let (Some(sys), Some(mut now)) = (conn.run("system", b"").await.ok().and_then(|o| system_of(&o.stdout)), self.info(device)) {
                now.system = sys;
                if let Err(e) = self.save(device, &now) {
                    tracing::warn!("tablet link: device {device}: the system read after a settings change was not kept: {e}");
                }
            }
        }
        conn.close().await;
        result
    }
}
