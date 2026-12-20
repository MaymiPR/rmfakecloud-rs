//! The OS tools (dispatcher 28), for a Paper Pro on 3.22 or later: the two system slots read, the other one checked
//! read only, an OS image installed into it by the stock updater, and the slot the next restart boots switched.
//! Writing runs only on the owner's own confirmed press, and nothing here restarts the tablet. The server remembers,
//! per tablet, which slot it saw running and how the last install into each slot ended: the next boot is switched
//! only to a slot that ran before or whose last install ended well (dispatcher 32 also checks its version and its
//! boot partition).

use super::backup::Job;
use super::{status, Conn, LinkError, Links, Output};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

/// The dispatcher that has the OS tools.
pub const OS_DISPATCHER: u32 = 28;
/// The dispatcher that switches the next boot only to a slot of 3.22 or later whose boot partition holds a
/// bootloader: an older one is not asked to switch.
pub const OS_SWITCH_DISPATCHER: u32 = 38;
/// The dispatcher that restarts the tablet on the owner's press, once a new slot waits for it (`os-reboot`).
pub const OS_REBOOT_DISPATCHER: u32 = 72;
/// The largest image taken.
pub const LARGEST_IMAGE: u64 = 2 << 30;
const TRANSFER: Duration = Duration::from_secs(60 * 60);
/// A check reads the whole other slot.
const CHECK: Duration = Duration::from_secs(10 * 60);

/// The version in an image's name, `remarkable-production-image-<version>-<model>-public.swu`, when the model is the
/// tablet's (its board's last word: chiappa, ferrari) and the version is 3.22 or later.
pub fn image_version(name: &str, board: &str) -> Option<String> {
    let rest = name.strip_prefix("remarkable-production-image-")?.strip_suffix("-public.swu")?;
    let (version, model) = rest.rsplit_once('-')?;
    let tablet = board.rsplit(' ').next()?.to_ascii_lowercase();
    let parts: Vec<u32> = version.split('.').map(|p| p.parse().ok()).collect::<Option<_>>()?;
    let recent = parts.len() == 4 && (parts[0] > 3 || (parts[0] == 3 && parts[1] >= 22));
    (model == tablet && !tablet.is_empty() && recent).then(|| version.to_string())
}

/// Whether version `a` ("3.24.0.147") is older than `b`, part by part; a version that is not one is never older.
pub fn older(a: &str, b: &str) -> bool {
    let parts = |v: &str| v.split('.').map(|p| p.parse::<u32>().ok()).collect::<Option<Vec<_>>>();
    matches!((parts(a), parts(b)), (Some(a), Some(b)) if !b.is_empty() && a < b)
}

/// Whether installing `version` needs the downgrade confirmed: it is older than what the tablet runs, or what the
/// tablet runs cannot be read, so it may be.
pub fn needs_downgrade(version: &str, running: Option<&str>) -> bool {
    let readable = |v: &str| v.split('.').count() > 1 && v.split('.').all(|p| p.parse::<u32>().is_ok());
    match running {
        Some(r) if readable(r) => older(version, r),
        _ => true,
    }
}

/// Why an image older than the running software is not installed without its own confirmation: an older interface
/// may not open what a newer one wrote, and once installed it boots at the next restart.
pub fn downgrade_refused(version: &str, running: &str) -> LinkError {
    LinkError::Refused(format!("{version} is older than {running}, which the tablet runs; installing it needs the downgrade confirmed"))
}

/// From dispatcher 35 the tablet says its board's revision, and an image is sent only once its sw-description fits it.
pub const OS_IMAGE_DISPATCHER: u32 = 35;

/// The sw-description an image starts with: the first member of its cpio archive (newc, as swupdate writes it), at
/// most 256 KiB of text, followed by its signature, `sw-description.sig`. None when the file does not start with
/// both: an unsigned image is not sent.
pub fn sw_description(path: &Path) -> Option<String> {
    use std::io::Read;
    let mut f = std::fs::File::open(path).ok()?;
    let mut head = [0u8; 110];
    f.read_exact(&mut head).ok()?;
    if &head[..6] != b"070701" && &head[..6] != b"070702" {
        return None;
    }
    let field = |i: usize| std::str::from_utf8(&head[6 + i * 8..14 + i * 8]).ok().and_then(|h| u32::from_str_radix(h, 16).ok()).map(|n| n as usize);
    let (size, name_size) = (field(6)?, field(11)?);
    if name_size == 0 || name_size > 256 || size > 256 * 1024 {
        return None;
    }
    let mut name = vec![0u8; name_size + (4 - (110 + name_size) % 4) % 4];
    f.read_exact(&mut name).ok()?;
    if &name[..name_size] != b"sw-description\0" {
        return None;
    }
    let mut text = vec![0u8; size + (4 - size % 4) % 4];
    f.read_exact(&mut text).ok()?;
    text.truncate(size);
    // the second member: its name only
    f.read_exact(&mut head).ok()?;
    if &head[..6] != b"070701" && &head[..6] != b"070702" {
        return None;
    }
    let field = |i: usize| std::str::from_utf8(&head[6 + i * 8..14 + i * 8]).ok().and_then(|h| u32::from_str_radix(h, 16).ok()).map(|n| n as usize);
    let name_size = field(11)?;
    let mut name = vec![0u8; name_size];
    f.read_exact(&mut name).ok()?;
    if name != b"sw-description.sig\0" {
        return None;
    }
    String::from_utf8(text).ok()
}

/// The body of the section a board has in a description (`chiappa = { ... };`), braces balanced, quotes skipped.
fn board_section<'a>(description: &'a str, board: &str) -> Option<&'a str> {
    if board.is_empty() || !board.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-') {
        return None;
    }
    let re = regex::Regex::new(&format!(r"(?m)(?:^|[\s{{;]){}\s*[=:]\s*\{{", regex::escape(board))).ok()?;
    let start = re.find(description)?.end();
    let (mut depth, mut quoted) = (1usize, false);
    for (i, c) in description[start..].char_indices() {
        match (quoted, c) {
            (true, '"') | (false, '"') => quoted = !quoted,
            (false, '{') => depth += 1,
            (false, '}') => {
                depth -= 1;
                if depth == 0 {
                    return Some(&description[start..start + i]);
                }
            }
            _ => {}
        }
    }
    None
}

/// The version an image's sw-description gives (its first `version`).
pub fn description_version(description: &str) -> Option<String> {
    let re = regex::Regex::new(r#"(?m)^\s*version\s*[=:]\s*"([^"]{1,64})""#).ok()?;
    re.captures(description).map(|c| c[1].to_string())
}

/// Whether an image's sw-description fits the tablet: the board's own section (`hw` is "board/revision", from
/// /etc/hwrevision) holds a `hardware-compatibility` list with the board's revision, as itself or by a `#RE:` pattern,
/// as swupdate checks it. A list elsewhere in the description, for another board, does not count.
pub fn description_fits(description: &str, hw: &str) -> bool {
    let Some((board, revision)) = hw.split_once('/') else { return false };
    let Some(section) = board_section(description, board) else { return false };
    revisions(section).iter().any(|r| match r.strip_prefix("#RE:") {
        Some(pattern) => regex::Regex::new(pattern).is_ok_and(|p| p.is_match(revision)),
        None => r == revision,
    })
}

/// The quoted entries of every `hardware-compatibility` list in `text`.
fn revisions(text: &str) -> Vec<String> {
    let Ok(lists) = regex::Regex::new(r"hardware-compatibility\s*[=:]\s*\[") else { return Vec::new() };
    // each list's quoted entries, up to its closing bracket outside quotes (a pattern may hold brackets)
    let mut revisions = Vec::new();
    for start in lists.find_iter(text) {
        let (mut quoted, mut entry) = (false, String::new());
        for c in text[start.end()..].chars() {
            match (quoted, c) {
                (false, ']') => break,
                (false, '"') => quoted = true,
                (true, '"') => {
                    quoted = false;
                    revisions.push(std::mem::take(&mut entry));
                }
                (true, c) => entry.push(c),
                _ => {}
            }
        }
    }
    revisions
}

/// How a slot is remembered: "booted" or "done" with the version it held and the sha256 of its boot partition's
/// first MiB when the tablet said both ("done 3.30.0.1 <sum>"), else the word alone, which no switch trusts.
fn record(how: &str, f: &std::collections::BTreeMap<String, String>) -> String {
    let version = f.get("version").or_else(|| f.get("os")).filter(|v| *v != "none" && !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit() || b == b'.'));
    let sum = f.get("boot").filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()));
    match (version, sum) {
        (Some(v), Some(s)) => format!("{how} {v} {s}"),
        _ => how.to_string(),
    }
}

/// The version and boot partition sum a slot's record holds, when it is one a switch may trust: "version/sum".
fn trusted(record: &str) -> Option<String> {
    let mut w = record.split(' ');
    let how = w.next()?;
    let (version, sum) = (w.next()?, w.next()?);
    matches!(how, "booted" | "done").then(|| format!("{version}/{sum}"))
}

/// Whether the link knows how to check this model's bootloader: the reMarkable Paper Pro Move (chiappa) only, whose
/// boot partitions were read; other models are not switched.
fn switch_supported(board: &str) -> bool {
    board.rsplit(' ').next().is_some_and(|m| m.eq_ignore_ascii_case("chiappa"))
}

fn fields(said: &str) -> std::collections::BTreeMap<String, String> {
    said.split_whitespace().filter_map(|kv| kv.split_once('=')).map(|(k, v)| (k.to_string(), v.to_string())).collect()
}

fn slot_of(dev: &str) -> Option<u32> {
    dev.strip_prefix("/dev/mmcblk0p")?.parse().ok().filter(|n| *n == 2 || *n == 3)
}

/// The slot an os-state answer says runs.
pub(super) fn running_slot(said: &str) -> Option<u32> {
    fields(said.trim().strip_prefix("homecloud-link os-state ")?).get("active").and_then(|d| slot_of(d))
}

impl Links {
    /// How a slot was last seen: "booted" (it ran), "done" or "failed" (how the last install into it ended).
    /// The slot a tablet runs from, as read or as a restart the server ran goes to: the page offers Reconnect after a
    /// change of slot.
    pub(super) fn note_slot(&self, device: &str, slot: u32) {
        if let Some(mut info) = self.info(device) {
            let before = (info.slot.clone(), info.slot_from.clone());
            super::slot_changed(&mut info, &slot.to_string());
            if (info.slot.clone(), info.slot_from.clone()) != before {
                let _ = self.save(device, &info);
            }
        }
    }

    fn remember_slot(&self, device: &str, slot: u32, how: &str) {
        if let Some(mut info) = self.info(device) {
            if info.slots.get(&slot.to_string()).map(String::as_str) != Some(how) {
                info.slots.insert(slot.to_string(), how.to_string());
                let _ = self.save(device, &info);
            }
        }
    }

    /// A connection to a linked tablet whose dispatcher has the OS tools.
    async fn os_conn_at(&self, device: &str, least: u32) -> Result<Conn, LinkError> {
        let info = self.info(device).filter(|i| i.linked).ok_or(LinkError::NotLinked)?;
        let key = self.key(device)?;
        let mut conn = Self::reach(&info).await?;
        conn.key(&key).await?;
        let (_, dispatcher, _) = status(&mut conn).await?;
        if dispatcher < least {
            conn.close().await;
            return Err(LinkError::Outdated);
        }
        Ok(conn)
    }

    fn os_failed(out: &Output, what: &str) -> LinkError {
        let said = out.stderr.trim().trim_start_matches("homecloud-link: ");
        match out.code {
            Some(2) => LinkError::Refused(said.to_string()),
            Some(6) => LinkError::Refused("this tablet has no slots the link knows".into()),
            _ => LinkError::Failed(format!("{what}: {said}")),
        }
    }

    async fn os_run(&self, device: &str, command: &str, limit: Duration, what: &str) -> Result<Output, LinkError> {
        let least = if command.starts_with("os-switch ") { OS_SWITCH_DISPATCHER } else { OS_DISPATCHER };
        let _held = match command.split(' ').next() {
            Some("os-switch") => self.hold_after_reads(device, "a switch of the next boot").await?,
            Some("os-check") => self.hold_as(device, "a check of the other slot")?,
            _ => self.hold_as(device, "a read of the slots")?,
        };
        let mut conn = self.os_conn_at(device, least).await?;
        let out = conn.run_for(command, b"", limit).await;
        conn.close().await;
        let out = out?;
        if out.code != Some(0) {
            return Err(Self::os_failed(&out, what));
        }
        Ok(out)
    }

    /// The slots: the software running, the slot that runs and the one the next restart boots, whether an installed
    /// update waits, and an install's state. Read only.
    pub async fn os_state(&self, device: &str) -> Result<Value, LinkError> {
        // a read beside whatever holds the tablet (os-state reads only, and the tablet runs it beside anything): the
        // page is never refused its slots, and names what holds the tablet. Only a read that holds it keeps what it saw.
        let held = self.hold_as(device, "a read of the slots").ok();
        let holder = if held.is_some() { None } else { self.holder(device) };
        let out = super::read_within(device, "os-state", super::READ_LIMIT, async {
            let mut conn = self.os_conn_at(device, OS_DISPATCHER).await?;
            let out = conn.run_for("os-state", b"", super::READ_LIMIT).await;
            conn.close().await;
            out
        })
        .await?;
        if out.code != Some(0) {
            return Err(Self::os_failed(&out, "the tablet did not say its slots"));
        }
        let f = fields(out.stdout.trim().strip_prefix("homecloud-link os-state ").unwrap_or(""));
        let slot = |k: &str| f.get(k).and_then(|d| slot_of(d));
        // the running slot ran: remembered with its version and boot partition, so the next boot may be switched back
        // to it later while both are still the same
        if let (Some(running), Some(_)) = (slot("active"), &held) {
            self.remember_slot(device, running, &record("booted", &f));
            self.note_slot(device, running);
        }
        drop(held);
        let info = self.info(device);
        let known = info.as_ref().map(|i| i.slots.clone()).unwrap_or_default();
        Ok(json!({
            // the slots the next boot may be switched to: one that ran, or whose last install ended well, as recorded
            "bootable": known.iter().filter(|(_, how)| trusted(how).is_some()).filter_map(|(s, _)| s.parse::<u32>().ok()).collect::<Vec<_>>(),
            "switch": if info.is_some_and(|i| switch_supported(&i.board)) { "supported" } else { "unsupported" },
            "os": f.get("os"),
            "running": slot("active"),
            "next": slot("next"),
            "other": f.get("other").and_then(|o| o.parse::<u32>().ok()),
            "pending": f.get("pending").map(String::as_str) == Some("1"),
            "install": f.get("install"),
            // what each slot was last seen holding: the running one as it runs, the other as its check or install left it
            "versions": known.iter().filter_map(|(s, how)| Some((s.clone(), how.split(' ').nth(1)?.to_string()))).collect::<std::collections::BTreeMap<_, _>>(),
            // what holds the tablet while this was read, in a few words: the page shows it instead of a refusal
            "heldBy": holder,
            // the tablet's own battery, as an install and a restart into the other slot check it (dispatcher 74)
            "battery": f.get("battery").and_then(|b| b.split_once('/')).and_then(|(p, c)| Some(json!({"percent": p.parse::<u8>().ok()?, "charging": c == "1"}))),
            "job": self.jobs.lock().get(device).filter(|j| j.kind == "os-install").cloned().map(|mut j| {
                j.done = j.bytes.load(Ordering::Relaxed);
                j
            }),
        }))
    }

    /// The other slot checked read only: its filesystem, and the version it holds.
    pub async fn os_check(&self, device: &str, slot: u32) -> Result<Value, LinkError> {
        if slot != 2 && slot != 3 {
            return Err(LinkError::Refused("a slot is 2 or 3".into()));
        }
        let out = self.os_run(device, &format!("os-check {slot}"), CHECK, "the tablet did not check the slot").await?;
        let f = fields(&out.stdout);
        Ok(json!({"slot": slot, "sound": f.get("fsck").map(String::as_str) == Some("ok"), "fsck": f.get("fsck"), "version": f.get("version").filter(|v| *v != "none")}))
    }

    /// An install that ended, read once: how it went and the updater's last lines; the tablet removes the image.
    pub async fn os_done(&self, device: &str) -> Result<Value, LinkError> {
        let out = self.os_run(device, "os-done", Duration::from_secs(60), "the tablet did not say how the install went").await?;
        let last = out.stdout.lines().last().unwrap_or("");
        let f = fields(last);
        let log: Vec<&str> = out.stdout.lines().filter_map(|l| l.strip_prefix("log ")).collect();
        if let (Some(slot), Some(result)) = (f.get("slot").and_then(|s| s.parse::<u32>().ok()), f.get("result")) {
            self.remember_slot(device, slot, &if result == "done" { record("done", &f) } else { "failed".to_string() });
        }
        tracing::info!(target: "audit", "tablet link: os-done of device {device}: {}", f.get("result").map(String::as_str).unwrap_or("unknown"));
        Ok(json!({"worked": f.get("result").map(String::as_str) == Some("done"), "pending": f.get("pending").map(String::as_str) == Some("1"), "log": log}))
    }

    /// Whether an OS install runs for the tablet: downloading, sending, or not yet read as ended.
    fn installing(&self, device: &str) -> bool {
        self.jobs.lock().get(device).is_some_and(|j| j.kind == "os-install" && j.ended.is_empty())
    }

    /// The tablet restarted to boot `slot`, the one an install or a switch made next, through the crash guard: only
    /// into a slot a switch would boot (seen working here, or its last install ended well, and still as it was then,
    /// which the tablet checks with the slot's filesystem). Refused while the server sends an image and when nothing
    /// waits for a restart; while the tablet writes, the tablet refuses. Only on the owner's confirmed press.
    pub async fn os_reboot(&self, device: &str, slot: u32) -> Result<Value, LinkError> {
        if slot != 2 && slot != 3 {
            return Err(LinkError::Refused("a slot is 2 or 3".into()));
        }
        if self.installing(device) {
            return Err(LinkError::Refused("an OS install runs: the tablet restarts once it has ended".into()));
        }
        let info = self.info(device).ok_or(LinkError::NotLinked)?;
        if !switch_supported(&info.board) {
            return Err(LinkError::Refused("restarting into another slot is not supported on this model".into()));
        }
        let Some(seen) = info.slots.get(&slot.to_string()).and_then(|how| trusted(how)) else {
            return Err(LinkError::Refused(format!("slot {slot} was not seen running here, and no install into it ended well, so the tablet is not restarted into it")));
        };
        let _held = self.hold_after_reads(device, "a restart into the other slot").await?;
        // looked at again once held: an install may have started while the press waited for a read
        if self.installing(device) {
            return Err(LinkError::Refused("an OS install runs: the tablet restarts once it has ended".into()));
        }
        let mut conn = self.os_conn_at(device, OS_REBOOT_DISPATCHER).await?;
        let out = conn.run_for(&format!("os-reboot {slot} {seen}"), b"", CHECK).await;
        conn.close().await;
        // the restart may close the link before the answer arrives
        let result = match out {
            Ok(o) if o.code == Some(0) => Ok(json!({"restarting": true})),
            Ok(o) => Err(Self::os_failed(&o, "the tablet did not restart")),
            Err(LinkError::Dropped) => Ok(json!({"restarting": true})),
            Err(e) => Err(e),
        };
        // the restart goes into `slot`: the page offers Reconnect at once, before the tablet is read again
        if result.is_ok() {
            self.note_slot(device, slot);
        }
        tracing::info!(target: "audit", "tablet link: os-reboot of device {device}: {}", if result.is_ok() { "restarting" } else { "failed" });
        self.note(device, match &result {
            Ok(_) => super::timeline::Event::new("reboot", format!("Restarted into slot {}", if slot == 2 { "A" } else { "B" }), "You pressed Reboot; the tablet checked the slot first.", "ok"),
            Err(e) => super::timeline::Event::new("error", "Restarting into the other slot did not work", e.to_string(), "bad"),
        });
        result
    }

    /// The slot the next restart boots switched to `slot`; nothing restarts. Only on the owner's confirmed press.
    pub async fn os_switch(&self, device: &str, slot: u32) -> Result<Value, LinkError> {
        if slot != 2 && slot != 3 {
            return Err(LinkError::Refused("a slot is 2 or 3".into()));
        }
        if self.installing(device) {
            return Err(LinkError::Refused("an OS install runs: the boot slot is not switched meanwhile".into()));
        }
        let info = self.info(device).ok_or(LinkError::NotLinked)?;
        if !switch_supported(&info.board) {
            return Err(LinkError::Refused("switching the boot slot is not supported on this model".into()));
        }
        // the slot as it was seen working: the tablet compares its version and boot partition with this
        let Some(seen) = info.slots.get(&slot.to_string()).and_then(|how| trusted(how)) else {
            return Err(LinkError::Refused(format!("slot {slot} was not seen running here, and no install into it ended well, so the next boot is not switched to it")));
        };
        let result = self.os_run(device, &format!("os-switch {slot} {seen}"), CHECK, "the tablet did not switch").await;
        tracing::info!(target: "audit", "tablet link: os-switch {slot} of device {device}: {}", if result.is_ok() { "ok" } else { "failed" });
        let f = fields(&result?.stdout);
        Ok(json!({"next": f.get("next").and_then(|d| slot_of(d))}))
    }

    /// An uploaded image checked by its name against the tablet, then sent and installed on its own, holding the
    /// tablet until the updater has started; `upload` is removed at the end. Only on the owner's confirmed press.
    pub fn os_install_start(self: &Arc<Self>, device: &str, name: &str, upload: PathBuf, downgrade: bool) -> Result<String, LinkError> {
        let (held, version) = self.os_install_hold(device, name, upload.clone(), downgrade)?;
        let job = Job::new("os-install");
        let bytes = job.bytes.clone();
        self.jobs.lock().insert(device.to_string(), job);
        let (links, device, version_sent) = (self.clone(), device.to_string(), version.clone());
        tokio::spawn(async move {
            let ended = links.os_send(&device, &upload, &bytes, (!downgrade).then_some(version_sent)).await;
            drop(held);
            links.os_install_ended(&device, &bytes, ended);
        });
        Ok(version)
    }

    /// How a send ended, noted in its job and the audit log: only that job's own entry.
    pub(super) fn os_install_ended(&self, device: &str, bytes: &Arc<AtomicU64>, ended: Result<String, LinkError>) {
        tracing::info!(target: "audit", "tablet link: os-install of device {device}: {}", if ended.is_ok() { "started" } else { "failed" });
        if let Some(j) = self.jobs.lock().get_mut(device).filter(|j| Arc::ptr_eq(&j.bytes, bytes)) {
            j.cancellable = false;
            match ended {
                Ok(said) => j.ended = said,
                Err(e) => {
                    j.ended = "failed".into();
                    j.error = e.to_string();
                }
            }
        }
    }

    /// The checks an image gets before it is sent, by its name and what it says inside, and the tablet held for it:
    /// the hold releases the tablet and removes `upload` when it is dropped. On a refusal `upload` is removed.
    pub(super) fn os_install_hold(self: &Arc<Self>, device: &str, name: &str, upload: PathBuf, downgrade: bool) -> Result<(Held, String), LinkError> {
        let refuse = |e: LinkError| {
            let _ = std::fs::remove_file(&upload);
            Err(e)
        };
        let Some(info) = self.info(device).filter(|i| i.linked) else { return refuse(LinkError::NotLinked) };
        let Some(version) = image_version(name, &info.board) else {
            return refuse(LinkError::Refused(format!("{name} is not a reMarkable image for this tablet, of 3.22 or later")));
        };
        // what the image says of itself, not only its name: its sw-description gives the same version
        let Some(description) = sw_description(&upload) else {
            return refuse(LinkError::Refused(format!("{name} does not start with a sw-description, so it is not a reMarkable image")));
        };
        if description_version(&description).as_deref() != Some(version.as_str()) {
            return refuse(LinkError::Refused(format!("{name} says inside it is not {version}, so it is not sent")));
        }
        if !downgrade && needs_downgrade(&version, Some(&info.version)) {
            return refuse(downgrade_refused(&version, &info.version));
        }
        if let Err(e) = self.take(device, "a software install") {
            return refuse(e);
        }
        Ok((Held(self.clone(), device.to_string(), upload), version))
    }

    /// `not_older`: the image's version, when it may not be older than what the tablet runs as it is sent. Once the
    /// tablet has all of it, the send is no longer cancellable: the tablet checks it whole and starts its updater.
    pub(super) async fn os_send(&self, device: &str, upload: &Path, bytes: &AtomicU64, not_older: Option<String>) -> Result<String, LinkError> {
        let (size, sum) = super::file_sum(upload).await.map_err(|e| LinkError::Failed(format!("the image could not be read: {e}")))?;
        if let Some(j) = self.jobs.lock().get_mut(device) {
            j.total = size;
        }
        let mut conn = self.os_conn_at(device, OS_IMAGE_DISPATCHER).await?;
        // the image fits this board's revision before a byte of it is sent
        let fits = async {
            let said = conn.run("os-state", &[]).await?;
            let f = fields(said.stdout.trim().strip_prefix("homecloud-link os-state ").unwrap_or(""));
            let hw = f.get("hw").cloned().unwrap_or_default();
            let description = sw_description(upload).unwrap_or_default();
            // and is not older than the software the tablet runs now, unless the downgrade was confirmed
            if let Some(version) = &not_older {
                if needs_downgrade(version, f.get("os").map(String::as_str)) {
                    return Err(downgrade_refused(version, f.get("os").map_or("a version it does not say", String::as_str)));
                }
            }
            if description_fits(&description, &hw) {
                Ok(())
            } else {
                Err(LinkError::Refused("the image is not made for this tablet's hardware, so it was not sent".into()))
            }
        }
        .await;
        if let Err(e) = fits {
            conn.close().await;
            return Err(e);
        }
        let out = async {
            let file = tokio::fs::File::open(upload).await.map_err(|e| LinkError::Failed(e.to_string()))?;
            bytes.store(0, Ordering::Relaxed);
            let sent = || {
                if let Some(j) = self.jobs.lock().get_mut(device) {
                    j.cancellable = false;
                }
            };
            conn.run_sending(&format!("os-install {size} {sum}"), file, bytes, sent, TRANSFER, TRANSFER).await
        }
        .await;
        conn.close().await;
        let out = out?;
        bytes.store(size, Ordering::Relaxed);
        if out.code != Some(0) {
            return Err(Self::os_failed(&out, "the tablet did not start the install"));
        }
        // the slot being written is no longer the one that ran, until its install ends and it runs
        if let Some(slot) = fields(out.stdout.trim()).get("slot").and_then(|s| s.parse::<u32>().ok()) {
            self.remember_slot(device, slot, "installing");
        }
        Ok("started".into())
    }
}

/// The tablet held for an image being sent: dropped, it releases the tablet and removes the image here.
pub(super) struct Held(Arc<Links>, String, PathBuf);

impl Drop for Held {
    fn drop(&mut self) {
        self.0.give_back(&self.1);
        let _ = std::fs::remove_file(&self.2);
    }
}
