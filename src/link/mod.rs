//! The tablet link: an opt-in SSH link from this server to a reMarkable, so the web ui can run fixed actions on it.
//!
//! The server holds one ed25519 key of its own for each linked tablet, in `<data>/tablets/<device>/`. Linking puts
//! the key's public half in the tablet's `authorized_keys` with a forced command, `tablet/link.sh` (the dispatcher),
//! so the key runs nothing but the dispatcher's named actions. The tablet's host key is pinned at first contact and
//! a changed key is refused. The root password the owner types to link is used once and is never written or logged.
//!
//! Every action writes only where [`check_write`] allows: under the allowed roots, never under the denied paths
//! (the bootloader, the partitions, the A/B slots, the update mechanism, the firmware).

pub mod api;
pub mod proxy;
pub mod clients;
pub mod backup;
pub mod config;
pub mod files;
pub mod os;
pub mod download;
pub mod tailnet;
pub mod home;
pub mod converter;
pub mod tripletap;
pub mod keepawake;
pub mod tailscale;
pub mod pieces;
pub mod rstools;
pub mod timeline;
pub mod plain;
pub mod health;
pub mod readiness;
pub mod qrc;
mod tar;
#[cfg(test)]
mod tests;

use russh::client;
use russh::keys::{HashAlg, PrivateKey, PublicKey, PublicKeyOrCertificate};
use russh::ChannelMsg;
use serde::{Deserialize, Serialize};
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use crate::sync::Mutex;
use std::time::Duration;
use zeroize::Zeroizing;

/// The dispatcher, as it is put on the tablet.
pub const DISPATCHER: &str = include_str!("../../tablet/link.sh");
pub const DISPATCHER_PATH: &str = "/home/root/.homecloud/link.sh";
pub const KEYS_PATH: &str = "/home/root/.ssh/authorized_keys";
/// The dispatcher's version (`dispatcher=` in `tablet/link.sh`), which linking writes; the tests hold the two equal.
#[cfg(test)]
pub const DISPATCHER_VERSION: u32 = 80;
/// The dispatcher every action works with: 7 writes a file only when its sha256 is the one the server sent (before
/// it, BusyBox's head without -c left every written file empty), 8 reads the interface for its fonts, 10 lists the
/// templates again and resets the interface's start limit before each start it causes, 11 installs triple-tap, 12
/// the integrations' clients, 13 keeps a crash of the interface on its way out from rebooting the tablet, 14 clears
/// the masks of a run that was killed before it could, 15 writes the cloud patches' own config.qml, and 16 says what
/// of each piece is installed and removes the icons rmObsidian's menu entry no longer uses, and 17 says what the
/// tablet's system is doing (read only) for the tablet's page, and 18 adds the hash table's head and whether the
/// update service starts at boot, 19 switches automatic updates on and off, and 20 does it while the interface is
/// stopped, so the interface reads the new setting as it starts again, and 21 says what each client's config.qml
/// holds (its address and its token's sha256), so the server can tell whether it still accepts it, and 22 runs
/// Vellum for the package manager (its state read from its files, and add, del and upgrade under the guard), and 23
/// installs and removes rm-convert, the converter on the tablet, and 24 tries an install on software it was not
/// tested on, putting back what it replaced when the interface does not run with it, and 25 has the Config tool
/// (the tablet's settings read without their secrets, one changed at a time, and put back from a copy), and 26 has
/// Backup and restore (the documents and settings sent as a tar, and put back over what is there), and 27 has the
/// Files tool (anything listed and downloaded; what is under /home/root written, renamed and deleted), and 28 has
/// the OS tools (the slots read, the other one checked, an image installed into it, and the next boot switched), and
/// 29 starts the link's own SSH port on the tailnet, and 30 keeps the tablet's keys, passwords and the link's own
/// files from a download and asks before one of a file that holds a cloud token, and 31 puts a backup back only once
/// it arrived whole, document by document, keeping the ones it replaces, and 32 boots another slot next only when
/// it holds 3.22 or later and its boot partition a bootloader, and 33 lets one action that writes run at a time on
/// the tablet and starts the interface again when a run that stopped it is cut off, and 34 keeps Wi-Fi passphrases out
/// of the settings and more of the system's secrets out of Files, and 35 says the board's revision, which an image's
/// hardware-compatibility is checked against before it is sent, and 36 takes an upload's size and asks before it
/// replaces a file, and puts the settings back when the interface does not run with a change, and 37 swaps a put back
/// in document by document with a journal and keeps what each one replaced, to take back from Backups, and 38 says
/// each slot's boot partition sum and switches only to a slot that is still as it was seen working, and 39 takes an
/// image's size and no more and removes one a cut-off run leaves, and 40 keeps the Wi-Fi networks out of a backup and
/// xochitl.conf out of Files downloads, and 41 judges settings by the interface alone, takes over a stale lock in one
/// step and keeps a process's open files back, and 42 finishes a put back that was cut off before any other action,
/// and 43 gives back the paste command's one-time secret, which proves the tablet before its key is trusted, and 44
/// unlinks only when the other keys were written whole, and 45 takes a newer dispatcher over the link's own key, so
/// Link again needs no password, and 46 refuses a word of the command that is not plain or an extra word before
/// anything runs, and 49 says the Rust proxy and triple-tap by their own files and status lines, and never runs the
/// Go proxy's installer or the shell triple-tap over them, and 51 reads the room left in df's POSIX form from the
/// right (BusyBox wraps a long device name, which made every put back refuse with 0 MB free) and takes a size of at
/// most 12 digits, so its arithmetic cannot overflow, and 58 moves rmPaprika's AppLoad copy aside into the backup
/// folder where its sidebar entry opens it, and 59 starts the interface without the mods, builds the hash table again,
/// runs xovi's debug start, sets the sleep screen, runs Vellum's reenable and uninstall, and says whether Tailscale
/// SSH is on, and 60 names the sleep screen's copy of the settings as the other copies are, keeps the five newest,
/// and puts the old picture back when the settings are not written, and 61 runs Vellum in its own unit, keeps what it
/// had and takes an action back that installed another version than planned or left the interface unsettled, and
/// says Vellum's sources and keys, and 62 checks its key's tag first and every action's words in their exact form
/// before the lock, so a word it does not take starts no recovery, and 63 runs a whole Vellum action in its own unit
/// (see [`VELLUM_UNIT_DISPATCHER`]), and 64 installs an OS image only when the tablet's updater names the key it
/// checks the image's signature with (`-k` in `09-swupdate-args`), and 65 keeps rmfakecloud-proxy-rs where it is and
/// points it at this server (see [`RS_PROXY_DISPATCHER`]), and 66 removes several packages
/// in one Vellum action (`vellum-del` with up to 16 names joined by commas), and says when the start guard clears: a
/// refusal by it, and `vellum-state`, say `homecloud-link starts count=N clear-in=SECONDS`, the seconds until a
/// Vellum action is let through again (0 when it is now), and 67 takes the interface's device and user tokens away
/// when the tablet is unpaired here, so it shows itself as not paired (see [`UNPAIR_DISPATCHER`]), and 68 checks each
/// name of a `vellum-del` list as it checks one name, and 69 holds off the reboot on a crash also where
/// emergency.target's own file is in /etc (masking rm-emergency.service, which it requires) and refuses to stop the
/// interface when the masks cannot hold, and 70 takes back the Rust proxy's settings when its install fails midway,
/// by its own install with the address it passed on to before, and 71 kept the tablet awake with the pen's input
/// events (the server no longer asks for it), and 72 restarts the tablet on the owner's press once a new slot waits for
/// it (`os-reboot`), through the crash guard, and 73 judges the interface alone after a Vellum action when it ran
/// without the mods before and was not started again: what Vellum added loads at its next start, and 74 reads the
/// tablet's own battery for an install or a restart into another slot (not the pen's), lets either run from 20% while
/// it charges, says the battery in `os-state`, and starts the link's SSH over Tailscale once Tailscale is up rather
/// than failing every 15 seconds until it is, and 75 says its `facts` in one line, read only and with no lock (see
/// [`readiness::FACTS_DISPATCHER`]), and 76 names the other link keys on the tablet and takes those named off it
/// (see [`LINK_KEYS_DISPATCHER`]), and 77 installs, repairs and removes rmKeepAwake and says its status line, and no
/// longer has 71's `keep-awake` (see [`KEEPAWAKE_DISPATCHER`]), 78 keeps the Vellum unit's files in a folder of its
/// own, installs Vellum with its pinned installer (see [`VELLUM_INSTALL_DISPATCHER`]) and says the sleep screen in
/// `system`, 79 installs and removes Tailscale as a piece of its own (see [`TAILSCALE_DISPATCHER`]), and 80 installs,
/// repairs and removes the Rust proxy and triple-tap by their own commands from pinned builds in place of the Go proxy
/// and the shell triple-tap (see [`RS_DISPATCHER`]).
pub const CURRENT_DISPATCHER: u32 = 80;

/// From dispatcher 79 the link installs Tailscale's pinned static programs in a folder of its own and runs them as a
/// unit of its own on Tailscale's state (`tailscale-file`, `tailscale-setup`), and says its version in `pieces`.
pub const TAILSCALE_DISPATCHER: u32 = 79;

/// From dispatcher 78 the link installs Vellum on a tablet without it (`vellum-install`): the release of vellum-cli's
/// installer it pins, received from the server, run in the Vellum unit. The unit's log, exit code and snapshot live in
/// /home/root/.homecloud/vellum, so Vellum's own uninstall, which deletes Vellum's folder, takes none of them.
pub const VELLUM_INSTALL_DISPATCHER: u32 = 78;

/// From dispatcher 80 the link keeps a pinned build of a Rust tool the server sends (`rs-file`), and runs the
/// tools' own install and repair (`rs-proxy`), and install, repair and uninstall (`rs-tripletap`): the Go proxy and
/// the shell triple-tap are no longer installed, and a tablet that has them is moved to the Rust tools in place. The
/// first switch from the Go proxy keeps its folder aside and puts it back when the Rust proxy does not run.
pub const RS_DISPATCHER: u32 = 80;
/// Where the link keeps a pinned build of a Rust tool until its own install copies it into its place.
pub const RS_STAGED: &str = "/home/root/.homecloud/rs";

/// From dispatcher 77 the link runs rmKeepAwake's own install, repair and uninstall (`keepawake-file`,
/// `keepawake-setup`) and its `on`, `off` and `status` (`keepawake`), beside anything, and says its version in `pieces`.
pub const KEEPAWAKE_DISPATCHER: u32 = 77;

/// From dispatcher 76 the link names the other link keys in the tablet's authorized_keys by their tags' ids
/// (`link-keys`), and takes the lines of those named off it (`link-keys-drop`), never its own and never a line that
/// is not a link key's.
pub const LINK_KEYS_DISPATCHER: u32 = 76;

/// From dispatcher 67 Unpair tells a linked tablet (`unpair`): it takes its tokens out of xochitl.conf.
pub const UNPAIR_DISPATCHER: u32 = 67;

/// From dispatcher 58 the link moves rmPaprika's AppLoad copy aside (`client-remove rmpaprika/appload`).
pub const SIDEBAR_ONLY_DISPATCHER: u32 = 58;
/// The first software on which rmPaprika's own sidebar entry opens it, so the AppLoad copy is left out.
pub const SIDEBAR_FROM: &str = "3.29.1";
/// From dispatcher 59 the tablet page's own actions (see [`CURRENT_DISPATCHER`]).
pub const TOOLS_DISPATCHER: u32 = 59;
/// How long building the hash table may take: the owner types the passcode on the tablet while it runs.
const HASHTAB_LIMIT: Duration = Duration::from_secs(960);
/// The picture the tablet shows asleep, and the most it may be.
pub const SLEEP_SCREEN: &str = "/home/root/.homecloud/sleep-screen.png";
pub const SLEEP_SCREEN_LARGEST: usize = 8 * 1024 * 1024;

/// From dispatcher 61 Vellum's actions take a planned version, are taken back when they fail it, and run in their
/// own unit, whose output `vellum-log` reads; `vellum-state` says the sources, the keys' sums, `stale=` and the snapshot.
pub const VELLUM_TRIAL_DISPATCHER: u32 = 61;
/// From dispatcher 63 a Vellum action runs whole in its own unit, which holds the guard and the tablet's lock to its
/// end: a dropped link stops neither the check nor the take back; each run of Vellum has a time and a memory limit;
/// an earlier action that did not finish is taken back first; a failed take back is said (`back=failed`); and the
/// interface keeps one of its 4 starts in 10 minutes for a crash restart. The server runs Vellum's writing actions only from it.
pub const VELLUM_UNIT_DISPATCHER: u32 = 63;
/// From dispatcher 66 `vellum-del` takes up to 16 names joined by commas as one action.
pub const VELLUM_MANY_DISPATCHER: u32 = 66;
/// From dispatcher 69 a crash of the interface on its way out reboots no tablet: the guard also holds off emergency.target.
pub const CRASH_GUARD_DISPATCHER: u32 = 69;
/// The most names one `vellum-del` takes.
pub const VELLUM_MANY_NAMES: usize = 16;

/// From dispatcher 45 the dispatcher replaces itself with a newer one sent over the link's key (`dispatcher-put`).
pub const DISPATCHER_PUT: u32 = 45;
/// The dispatcher that runs Vellum.
pub const VELLUM_DISPATCHER: u32 = 22;
/// How long a Vellum action that writes may take: a package of some MB over the tablet's Wi-Fi.
const VELLUM_WRITE: Duration = Duration::from_secs(600);
/// How long reading Vellum's state may take.
const VELLUM_READ: Duration = Duration::from_secs(60);
/// How long to wait between reads of Tailscale's state after a link that ended during its install.
#[cfg(not(test))]
const TAILSCALE_REREAD: Duration = Duration::from_secs(5);
#[cfg(test)]
const TAILSCALE_REREAD: Duration = Duration::from_millis(50);
/// How long the tablet takes to check Tailscale's programs once all are sent: their sum, their unpacking and each
/// saying its version (10 s at most each).
const TAILSCALE_CHECKS: Duration = Duration::from_secs(if cfg!(test) { 5 } else { 120 });
/// The whole send of Tailscale's programs, at most: a send that moves stops only at [`STALL`] without a byte moving.
const TAILSCALE_SEND: Duration = Duration::from_secs(30 * 60);
/// The mark in a tablet's folder of the action that runs on it now, written once the action holds the tablet and
/// removed when it ends; a server that stops meanwhile leaves it, and its next start says the action did not finish.
struct Running(Option<PathBuf>);

impl Running {
    fn mark(links: &Links, device: &str, action: Action) -> Self {
        Running(links.running_mark(device).filter(|p| std::fs::write(p, action.name()).is_ok()))
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        if let Some(p) = &self.0 {
            let _ = std::fs::remove_file(p);
        }
    }
}

/// The file in a tablet's folder that names the action running on it.
const RUNNING: &str = "running";
/// The dispatcher that reads the clients' config.qml files.
pub const CONFIGS_DISPATCHER: u32 = 21;
/// The clients whose config.qml the link writes, by the folder under /home/root/.config each one reads.
pub const CLIENTS: [&str; 3] = ["homecloud", "rmobsidian", "rmpaprika"];
/// When a client's token was refused lately, by client: the tablet's page says so when it happens again and again.
static REFUSED: crate::sync::Mutex<std::collections::BTreeMap<&'static str, Vec<std::time::Instant>>> = crate::sync::Mutex::new(std::collections::BTreeMap::new());
const REFUSED_WINDOW: std::time::Duration = std::time::Duration::from_secs(600);

/// A request of `client` (one of `CLIENTS`) came with a token this server refused.
pub fn note_refused(client: &str) {
    let Some(c) = CLIENTS.iter().find(|c| **c == client) else { return };
    let mut all = REFUSED.lock();
    let times = all.entry(c).or_default();
    times.retain(|t| t.elapsed() < REFUSED_WINDOW);
    if times.len() < 1000 {
        times.push(std::time::Instant::now());
    }
}

/// How often `client`'s token was refused in the last 10 minutes.
pub fn refused_lately(client: &str) -> usize {
    REFUSED.lock().get(client).map_or(0, |t| t.iter().filter(|t| t.elapsed() < REFUSED_WINDOW).count())
}

/// Forgets the refusals of `client`: its config.qml was just written again.
pub fn forget_refused(client: &str) {
    REFUSED.lock().remove(client);
}

/// The file a disconnected integration keeps its tablet token's sha256 in, so that connecting again does not refuse
/// the config.qml the tablet already has. It holds the hash only, never the token.
pub const KEPT_TOKEN: &str = "tablet-token.sha256";

/// Keeps `sum` (a token's sha256) in `dir` while the integration is disconnected.
pub fn keep_token_sum(dir: &std::path::Path, sum: &str) {
    if sum.len() == 64 && sum.bytes().all(|b| b.is_ascii_hexdigit()) {
        if let Err(e) = crate::storage::write_atomic(&dir.join(KEPT_TOKEN), sum.as_bytes()) {
            tracing::warn!("the tablet token's hash was not kept: {e}");
        }
    }
}

/// The token sum `keep_token_sum` kept, taken out: the integration is connected again and keeps it itself.
pub fn take_token_sum(dir: &std::path::Path) -> String {
    let p = dir.join(KEPT_TOKEN);
    let sum = std::fs::read_to_string(&p).unwrap_or_default().trim().to_ascii_lowercase();
    let _ = std::fs::remove_file(&p);
    if sum.len() == 64 && sum.bytes().all(|b| b.is_ascii_hexdigit()) { sum } else { String::new() }
}

/// A client's config.qml as the tablet has it: the address it reaches this server at and its token's sha256.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct ClientConfig {
    pub url: String,
    pub sum: String,
}

/// What dispatcher 21's `configs` says: `homecloud=<url>,<sha256>` for each client that has a config.qml.
pub fn configs_of(stdout: &str) -> Option<std::collections::BTreeMap<String, ClientConfig>> {
    let said = stdout.trim().strip_prefix("homecloud-link configs")?;
    let mut out = std::collections::BTreeMap::new();
    for kv in said.split_whitespace() {
        let (name, v) = kv.split_once('=')?;
        if !CLIENTS.contains(&name) || v == "none" {
            continue;
        }
        let (url, sum) = v.rsplit_once(',')?;
        let sum = sum.to_ascii_lowercase();
        if sum != "none" && (sum.len() != 64 || !sum.bytes().all(|b| b.is_ascii_hexdigit())) {
            return None;
        }
        out.insert(name.to_string(), ClientConfig { url: if url == "none" { String::new() } else { url.to_string() }, sum: if sum == "none" { String::new() } else { sum } });
    }
    Some(out)
}

async fn read_configs(conn: &mut Conn) -> Option<std::collections::BTreeMap<String, ClientConfig>> {
    conn.run("configs", b"").await.ok().and_then(|o| configs_of(&o.stdout))
}

/// A read found the tablet on `version`: when it ran another one before, what an update undoes waits to be set up again,
/// from the first software it changed from; back on that one, nothing waits.
fn software_changed(info: &mut LinkInfo, version: &str) {
    if version.is_empty() || info.version.is_empty() || info.version == version {
        return;
    }
    if info.software_from.is_empty() {
        info.software_from = info.version.clone();
    }
    info.redone.clear();
    if info.software_from == version {
        info.software_from.clear();
    }
}

/// A slot read running: one other than the slot last read is a restart into the other slot, whose system has none of
/// the cloud connection, even with the same software. Going back to the slot it changed from needs nothing again.
fn slot_changed(info: &mut LinkInfo, slot: &str) {
    if slot.is_empty() || info.slot == slot {
        return;
    }
    if !info.slot.is_empty() {
        if info.slot_from.is_empty() {
            info.slot_from = info.slot.clone();
            info.redone.clear();
        } else if info.slot_from == slot {
            info.slot_from.clear();
        }
    }
    info.slot = slot.to_string();
}

/// What still waits to be set up again after the software or the slot changed: the cloud patches and the cloud
/// proxy the tablet has, not redone since; a proxy a Rust tool runs is repaired by that tool, not here.
pub fn redo_left(info: &LinkInfo) -> Vec<&'static str> {
    if info.software_from.is_empty() && info.slot_from.is_empty() {
        return Vec::new();
    }
    let states = pieces::states(&info.installed, info.dispatcher);
    ["patches", "proxy"]
        .into_iter()
        .filter(|p| states.get(p).is_some_and(|s| s.state != "none" && s.tool.is_empty()) && !info.redone.contains(*p))
        .collect()
}

/// The dispatcher that tries an install on software it was not tested on.
pub const TRIAL_DISPATCHER: u32 = 24;
/// An install tried on software it was not tested on.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Try {
    pub version: String,
    pub worked: bool,
}

/// How a trial ended: the interface ran with the new files, or they were put back (and whether it ran again then).
#[derive(Debug, Clone, Copy, PartialEq)]
enum Trial {
    Worked(bool),
    PutBack { runs: bool },
}

async fn trial_begin(conn: &mut Conn) -> Result<(), LinkError> {
    let out = conn.run("trial begin", b"").await?;
    if out.code != Some(0) || out.stdout.trim() != "homecloud-link trial begun" {
        return Err(LinkError::Failed(format!("the tablet could not keep its files for putting back, so nothing was written: {}", out.stderr.trim().trim_start_matches("homecloud-link: "))));
    }
    Ok(())
}

/// The end of a trial: `restart` starts the interface first, `verify` checks one an action just started.
async fn trial_end(conn: &mut Conn, step: &str) -> Result<Trial, LinkError> {
    let out = conn.run(&format!("trial {step}"), b"").await?;
    if out.code == Some(3) {
        return Err(LinkError::Failing);
    }
    let said = out.stdout.trim().strip_prefix("homecloud-link trial ").filter(|_| out.code == Some(0)).ok_or_else(|| LinkError::Failed(format!("the tablet did not say how the trial ended: {}", out.stderr.trim())))?;
    let mut words = said.split_whitespace();
    match (words.next(), words.next()) {
        (Some("worked"), mods) => Ok(Trial::Worked(mods == Some("yes"))),
        (Some("putback"), _) => Ok(Trial::PutBack { runs: true }),
        (Some("putback-failing"), _) => Ok(Trial::PutBack { runs: false }),
        _ => Err(LinkError::Failed(format!("the tablet said {said:?} of the trial"))),
    }
}

/// What the page says when a trial put the files back.
fn did_not_work(version: &str, runs: bool) -> LinkError {
    LinkError::Failed(if runs {
        format!("Did not work on {version}: put back")
    } else {
        format!("Did not work on {version}: put back, but the interface still does not run: restart the tablet")
    })
}

/// The dispatcher that says what the tablet's system is doing.
pub const SYSTEM_DISPATCHER: u32 = 17;
/// The oldest dispatcher a link still works with: Check link and Fetch templates need no more. An action that needs
/// a newer one says so (`Action::needs`).
const OLDEST_DISPATCHER: u32 = 2;
/// Where xovi's qt-resource-rebuilder reads the interface's patches.
pub const XOVI_PATCHES: &str = "/home/root/xovi/exthome/qt-resource-rebuilder";
/// The most a tablet's answer to an action may hold.
const LARGEST_ANSWER: usize = 32 << 20;
/// The tablet software versions the link's actions were checked on (`IMG_VERSION` of `/etc/os-release`).
pub const SUPPORTED: &[&str] = &["3.29."];
/// The SSH server the link is made for. Another one (Tailscale SSH answers on a tablet's Tailscale address) does not
/// read `authorized_keys`, so the forced command would not hold.
const SSH_SERVER: &str = "SSH-2.0-dropbear";

const CONNECT: Duration = Duration::from_secs(5);
/// The longest an action may take: the proxy's installer makes certificates and restarts the interface.
const ACTION: Duration = Duration::from_secs(180);
/// What a hold for a read of the tablet starts with: a press waits for one to end.
pub(crate) const READ: &str = "a read of";
/// The longest a read of the tablet holds it, connecting included: a read that does not end by then is let go and
/// logged, so a tablet that hangs on one (as right after a restart) does not hold every press back for minutes.
pub(crate) const READ_LIMIT: Duration = Duration::from_secs(if cfg!(test) { 3 } else { 30 });
/// Check link reads more (the pieces, the configs, the slot): its own limit.
const CHECK_LIMIT: Duration = Duration::from_secs(if cfg!(test) { 6 } else { 60 });
/// How long a press waits for a read of the tablet to end.
const PRESS_WAITS: Duration = Duration::from_secs(if cfg!(test) { 2 } else { 30 });
/// The longest a transfer may go without a byte moving: the tablet stopped reading or sending.
pub(crate) const STALL: Duration = if cfg!(test) { Duration::from_secs(5) } else { Duration::from_secs(120) };

/// Where an action may write on the tablet: under these folders, or these exact files. Outside /home/root only the
/// cloud proxy's installer writes, run by Pair and Re-apply, and only these: the hosts file, the proxy's service, its
/// certificate authority and the trust store made with it (and, by rmfakecloud-proxy-rs, the link that enables the
/// service); triple-tap and rmKeepAwake write their services and the links that enable them.
pub const ALLOW_ROOTS: &[&str] = &["/home/root/", "/etc/ssl/certs/"];
pub const ALLOW_FILES: &[&str] = &[
    "/etc/hosts",
    "/etc/systemd/system/rmfakecloud-proxy.service",
    "/etc/systemd/system/multi-user.target.wants/rmfakecloud-proxy.service",
    "/usr/local/share/ca-certificates/ca.crt",
    tripletap::SERVICE,
    tripletap::SERVICE_LINK,
    keepawake::UNIT,
    keepawake::WANTS,
    tailscale::UNIT,
    tailscale::WANTS,
    tailscale::VELLUM_WANTS,
];
/// Where the pairing patch reads a pairing code once.
pub const PAIR_CODE: &str = "/home/root/.config/homecloud/pair-code";
/// Where nothing is ever written, whatever the allowed places say: the bootloader, the partitions, the A/B slots,
/// the update mechanism and the firmware.
pub const DENY: &[&str] = &[
    "/boot",
    "/dev",
    "/proc",
    "/sys",
    "/lib/firmware",
    "/etc/fw_env.config",
    "/etc/swupdate",
    "/etc/swupdate.cfg",
    "/usr/bin/swupdate",
    "/usr/sbin/swupdate",
    "/usr/share/swupdate",
    "/usr/bin/fw_setenv",
    "/usr/sbin/fw_setenv",
    "/usr/bin/update_engine",
    "/usr/sbin/update_engine",
    "/usr/share/remarkable/update",
    "/var/lib/swupdate",
    "/var/lib/update_engine",
];

/// Whether an action may write `path` on the tablet: a plain absolute path, under an allowed root or one of the
/// allowed files, and under none of the denied paths.
pub fn check_write(path: &str) -> Result<(), String> {
    let plain = path.starts_with('/')
        && !path.chars().any(|c| c.is_control())
        && !path[1..].split('/').any(|part| part.is_empty() || part == "." || part == "..");
    if !plain {
        return Err(format!("{path:?} is not a plain absolute path"));
    }
    let under = |base: &str| path == base.trim_end_matches('/') || path.starts_with(&format!("{}/", base.trim_end_matches('/')));
    if let Some(d) = DENY.iter().find(|d| under(d)) {
        return Err(format!("{path} is under {d}, which the link never writes"));
    }
    let allowed = ALLOW_ROOTS.iter().any(|r| path.starts_with(r) && path.len() > r.len()) || ALLOW_FILES.contains(&path);
    if !allowed {
        return Err(format!("{path} is outside the places the link may write"));
    }
    Ok(())
}

/// What an action does on the tablet, shown to the owner before it runs.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Step {
    /// A file written (or changed) on the tablet.
    Write { path: String, what: String },
    /// A file removed from the tablet, under the same places as a write.
    Remove { path: String, what: String },
    /// Files read from the tablet; nothing there changes.
    Read { path: String, what: String },
    /// What is kept on this server.
    Keep { what: String },
    /// The tablet's interface restarts: refused while it fails by itself.
    Restart { what: String },
    /// A program of the tablet's own that runs, and what it does.
    Run { command: String, what: String },
}

#[derive(Debug, Clone, Serialize)]
pub struct Plan {
    pub action: &'static str,
    pub steps: Vec<Step>,
}

impl Plan {
    /// Every write of the plan is allowed; one that is not fails the whole plan before anything runs.
    pub fn check(&self) -> Result<(), String> {
        self.steps.iter().try_for_each(|s| match s {
            Step::Write { path, .. } | Step::Remove { path, .. } => check_write(path),
            Step::Read { .. } | Step::Keep { .. } | Step::Restart { .. } | Step::Run { .. } => Ok(()),
        })
    }
}

/// What linking writes on the tablet.
pub fn link_plan() -> Plan {
    Plan {
        action: "link",
        steps: vec![
            Step::Write { path: DISPATCHER_PATH.into(), what: "the link's dispatcher, which runs only the link's actions".into() },
            Step::Write { path: KEYS_PATH.into(), what: "one line added: this server's key, limited to the dispatcher".into() },
        ],
    }
}

/// The actions a linked tablet runs: a fixed list, each named to the dispatcher.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Action {
    /// The tablet's page templates, into this server's templates folder.
    FetchTemplates,
    /// The fonts compiled into the tablet's interface, into this server's fonts folder; the program is read, kept in
    /// memory only while its fonts are taken out, and never written here.
    FetchFonts,
    /// This server's interface patches (the Home cloud page and pairing), written into xovi's patches.
    InstallPatches,
    /// Restarts the tablet's interface, which loads the patches; refused while it fails by itself.
    Restart,
    /// Sets a tablet up for this server: the patches, a pairing code and the cloud proxy, whose installer restarts
    /// the interface. The tablet that pairs with the code is this link's.
    Pair,
    /// The cloud proxy again, after a software update replaced the hosts file and the trust store.
    Reapply,
    /// xovi-tripletap: pressing the power button three times starts xovi again, so the mods come back.
    InstallTripletap,
    /// rmTripletap taken off the tablet by its own uninstall: its service and its folder; the interface stays.
    RemoveTripletap,
    /// rmObsidian's menu entry with its config.qml (a new token) and icons: Send to vault and Convert in the More menu.
    InstallObsidian,
    /// rmPaprika's app for AppLoad, and its sidebar entry when the release has one, with its config.qml (a new token).
    InstallPaprika,
    /// Automatic updates off: `AutoUpdate=false` under `[General]` of xochitl.conf, a copy of the file kept first,
    /// and the update service stopped until the next start. Only on the owner's own press.
    UpdatesOff,
    /// Automatic updates on again: `AutoUpdate=true`, and the update service started.
    UpdatesOn,
    /// rm-convert, the converter on the tablet: its program, xovi's start hook that runs it, and the Convert entry,
    /// then the interface restarted through xovi's start, which starts it.
    InstallConverter,
    /// rm-convert taken off the tablet: the three files, its unit stopped, the interface restarted.
    RemoveConverter,
    /// One client's config.qml written again with this server's address and a new token, the interface restarted
    /// so the client reads it, and the file checked: the one click that repairs a refused token.
    RepairConfig,
    /// The interface started without the mods (xovi's stock start), until the next restart.
    StockStart,
    /// qt-resource-rebuilder's hash table built again for the software that runs; the tablet asks for its passcode.
    RebuildHashtable,
    /// xovi's debug start for 30 seconds, its output shown, then the interface with the mods again.
    XoviDebug,
    /// The sleep screen: a PNG named by SleepScreenPath in xochitl.conf (the picture comes in `Input::picture`).
    SleepScreen,
    /// The sleep screen back to the tablet's own.
    SleepScreenReset,
    /// Vellum's mods on the system partition set up again after an OS update (`vellum reenable`).
    VellumReenable,
    /// Vellum taken off the tablet, its packages kept. Only on the owner's own confirmed press.
    VellumUninstall,
    /// Vellum taken off the tablet with every package it installed. Only on the owner's own confirmed press.
    VellumUninstallAll,
    /// Vellum put on a tablet without it, with vellum-cli's pinned installer. Only on the owner's own confirmed press.
    VellumInstall,
    /// The tablet unpaired on this server: the devicetoken and usertoken lines taken out of xochitl.conf, so it shows
    /// itself as not paired. Only with Unpair, never on its own, so it has no name `from_name` knows.
    Unpair,
    /// rmKeepAwake, the optional mod that keeps the tablet awake: the pinned release's program sent, and its own
    /// install run. Also its update. Never restarts the interface.
    InstallKeepawake,
    /// rmKeepAwake's own repair, after an OS update took its service.
    RepairKeepawake,
    /// rmKeepAwake's own uninstall: its service, its folder and its patch.
    RemoveKeepawake,
    /// Tailscale, the pinned release's static programs, put on the tablet and started as a unit of the link's own on
    /// Tailscale's state, in place of what ran before. Also its update and its repair. Never restarts the interface.
    InstallTailscale,
    /// Tailscale's programs and the hook that starts them taken off; its state, and so its sign-in, stays.
    RemoveTailscale,
}

/// The tablet's own settings, whose AutoUpdate line the updates switch changes.
pub const XOCHITL_CONF: &str = "/home/root/.config/remarkable/xochitl.conf";
/// Where the updates switch keeps the five newest copies of xochitl.conf, as they were before it changed them.
pub const CONF_BACKUPS: &str = "/home/root/.homecloud/backup";

/// What an action needs from the server: where templates go, a pairing code, the address the proxy passes on to.
#[derive(Debug, Default, Clone)]
pub struct Input {
    pub templates: PathBuf,
    pub fonts: PathBuf,
    pub code: String,
    pub upstream: String,
    /// The config.qml an integration's client gets, with a new token, and what makes the token work: called once the
    /// tablet kept the file, so the client on the tablet and the token kept here never disagree.
    pub config: String,
    pub keep: Option<Keep>,
    /// The address the tablet reaches this server at, for the cloud patches' config.qml, and the account it is for.
    pub cloud_url: String,
    pub uid: String,
    /// A file changed on the tablet by hand is replaced: the owner chose Reinstall.
    pub replace: bool,
    /// The client whose config.qml Repair writes: one of `CLIENTS`.
    pub client: String,
    /// Install anyway: an install that depends on the software runs on software it was not tested on, as a trial.
    pub anyway: bool,
    /// The sleep screen's PNG.
    pub picture: Vec<u8>,
    /// Update all: the Send to vault entry, rmPaprika and the converter are written without the restart that loads
    /// them, which a later action of the same run makes once. Not for a trial, which needs its own restart.
    pub later: bool,
}

/// The cloud patches' own settings on the tablet: this server's address and the tablet's token for the Home cloud page
/// and Archive to server, which can do nothing else.
pub const CLOUD_CONFIG: &str = "/home/root/.config/homecloud/config.qml";

fn cloud_config_step() -> Step {
    Step::Write { path: CLOUD_CONFIG.into(), what: "this server's address and a new token for the rmfakecloud-rs panel and Archive to server; the token before stops working".into() }
}

/// A new token for the cloud patches, and the config.qml that carries it.
fn cloud_config(url: &str) -> (Zeroizing<String>, Zeroizing<String>) {
    let token: Zeroizing<String> = {
        use rand::Rng;
        let mut rng = rand::rngs::OsRng;
        Zeroizing::new((0..40).map(|_| rng.sample(rand::distributions::Alphanumeric) as char).collect())
    };
    let qml = Zeroizing::new(format!("import QtQuick 2.5\n\nQtObject {{\n    property string url: \"{}\"\n    property string token: \"{}\"\n}}\n", url.trim_end_matches('/'), token.as_str()));
    (token, qml)
}

/// Makes the new token of a config.qml the one that works.
#[derive(Clone)]
pub struct Keep(pub std::sync::Arc<dyn Fn() -> Result<(), String> + Send + Sync>);

impl std::fmt::Debug for Keep {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Keep")
    }
}

/// The client's config.qml onto the tablet, then its token kept here.
async fn client_config(conn: &mut Conn, name: &str, input: &Input) -> Result<(), LinkError> {
    client_file(conn, name, input.config.as_bytes()).await?;
    match &input.keep {
        Some(keep) => (keep.0)().map_err(|e| LinkError::Failed(format!("the tablet has the new config.qml, but its token was not kept here ({e}): install again"))),
        None => Ok(()),
    }
}

/// rmPaprika's AppLoad copy moved aside into the tablet's backup folder, where the sidebar entry opens the app.
async fn appload_aside(conn: &mut Conn) -> Result<(), LinkError> {
    let out = conn.run("client-remove rmpaprika/appload", b"").await?;
    if out.code != Some(0) {
        return Err(LinkError::Failed(format!("the tablet did not move the AppLoad copy aside: {}", out.stderr.trim().trim_start_matches("homecloud-link: "))));
    }
    Ok(())
}

fn proxy_steps(upstream: &str) -> Vec<Step> {
    let p = &rstools::PROXY;
    vec![
        Step::Write { path: format!("{RS_STAGED}/{}", p.name), what: format!("{} {} from github.com/MaymiPR, checked against its pinned sha256, unless the tablet has it or a newer one", p.repository, p.version) },
        Step::Write { path: format!("{RS_STAGED}/go-proxy"), what: "on a tablet with the Go proxy, its whole folder kept aside until the Rust proxy runs; when it fails or does not run, the folder goes back and the Go installer in it runs again with this server's address".into() },
        Step::Run { command: format!("{} install {upstream}", p.name), what: "the tool's own install: it copies itself into its place (over the Go proxy, on a tablet that has it) and writes the files below; the link's copy is then removed. After a software update, Re-apply runs its repair instead".into() },
        Step::Write { path: "/home/root/rmfakecloud/proxy.yml".into(), what: "the address the proxy passes everything on to".into() },
        Step::Write { path: "/etc/hosts".into(), what: "reMarkable's cloud names, pointed at the proxy".into() },
        Step::Write { path: "/etc/systemd/system/rmfakecloud-proxy.service".into(), what: "the proxy's service".into() },
        Step::Write { path: "/etc/systemd/system/multi-user.target.wants/rmfakecloud-proxy.service".into(), what: "the service enabled".into() },
        Step::Write { path: "/usr/local/share/ca-certificates/ca.crt".into(), what: "the proxy's certificate authority".into() },
        Step::Write { path: "/etc/ssl/certs/ca-certificates.crt".into(), what: "the trust store, made again with it".into() },
        Step::Restart { what: "the tool restarts the interface once, only when the names it resolves or the authorities it trusts changed; refused while the interface fails by itself".into() },
    ]
}

impl Action {
    pub fn from_name(name: &str) -> Option<Action> {
        match name {
            "fetch-templates" => Some(Action::FetchTemplates),
            "fetch-fonts" => Some(Action::FetchFonts),
            "install-patches" => Some(Action::InstallPatches),
            "restart" => Some(Action::Restart),
            "pair" => Some(Action::Pair),
            "reapply" => Some(Action::Reapply),
            "install-tripletap" => Some(Action::InstallTripletap),
            "remove-tripletap" => Some(Action::RemoveTripletap),
            "install-obsidian" => Some(Action::InstallObsidian),
            "install-paprika" => Some(Action::InstallPaprika),
            "updates-off" => Some(Action::UpdatesOff),
            "updates-on" => Some(Action::UpdatesOn),
            "repair-config" => Some(Action::RepairConfig),
            "install-converter" => Some(Action::InstallConverter),
            "remove-converter" => Some(Action::RemoveConverter),
            "stock-start" => Some(Action::StockStart),
            "rebuild-hashtable" => Some(Action::RebuildHashtable),
            "xovi-debug" => Some(Action::XoviDebug),
            "sleep-screen" => Some(Action::SleepScreen),
            "sleep-screen-reset" => Some(Action::SleepScreenReset),
            "vellum-reenable" => Some(Action::VellumReenable),
            "vellum-uninstall" => Some(Action::VellumUninstall),
            "vellum-uninstall-all" => Some(Action::VellumUninstallAll),
            "vellum-install" => Some(Action::VellumInstall),
            "install-keepawake" => Some(Action::InstallKeepawake),
            "repair-keepawake" => Some(Action::RepairKeepawake),
            "remove-keepawake" => Some(Action::RemoveKeepawake),
            "install-tailscale" => Some(Action::InstallTailscale),
            "remove-tailscale" => Some(Action::RemoveTailscale),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Action::FetchTemplates => "fetch-templates",
            Action::FetchFonts => "fetch-fonts",
            Action::InstallPatches => "install-patches",
            Action::Restart => "restart",
            Action::Pair => "pair",
            Action::Reapply => "reapply",
            Action::InstallTripletap => "install-tripletap",
            Action::RemoveTripletap => "remove-tripletap",
            Action::InstallObsidian => "install-obsidian",
            Action::InstallPaprika => "install-paprika",
            Action::UpdatesOff => "updates-off",
            Action::UpdatesOn => "updates-on",
            Action::RepairConfig => "repair-config",
            Action::InstallConverter => "install-converter",
            Action::RemoveConverter => "remove-converter",
            Action::StockStart => "stock-start",
            Action::RebuildHashtable => "rebuild-hashtable",
            Action::XoviDebug => "xovi-debug",
            Action::SleepScreen => "sleep-screen",
            Action::SleepScreenReset => "sleep-screen-reset",
            Action::VellumReenable => "vellum-reenable",
            Action::VellumUninstall => "vellum-uninstall",
            Action::VellumUninstallAll => "vellum-uninstall-all",
            Action::VellumInstall => "vellum-install",
            Action::Unpair => "unpair",
            Action::InstallKeepawake => "install-keepawake",
            Action::RepairKeepawake => "repair-keepawake",
            Action::RemoveKeepawake => "remove-keepawake",
            Action::InstallTailscale => "install-tailscale",
            Action::RemoveTailscale => "remove-tailscale",
        }
    }

    /// The piece the action installs, by its name in `pieces::states`: one changed on the tablet is not replaced unasked.
    /// The piece whose files depend on the tablet's software (interface patches, for qt-resource-rebuilder's hash
    /// table): on software it was not tested on, it installs only as a trial, with Install anyway.
    pub fn tried_piece(self) -> Option<&'static str> {
        match self {
            Action::InstallPatches | Action::Pair => Some("patches"),
            Action::InstallObsidian => Some("obsidian"),
            Action::InstallPaprika => Some("paprika"),
            _ => None,
        }
    }

    pub fn piece(self) -> Option<&'static str> {
        match self {
            Action::InstallPatches => Some("patches"),
            Action::Reapply => Some("proxy"),
            Action::InstallObsidian => Some("obsidian"),
            Action::InstallPaprika => Some("paprika"),
            Action::InstallConverter => Some("converter"),
            _ => None,
        }
    }

    /// The piece whose Go or shell original this action installs on a dispatcher before 80: refused there where a
    /// Rust tool does that piece's work (the Rust proxy is kept and pointed at this server from dispatcher 65).
    pub fn over_rust(self) -> Option<&'static str> {
        match self {
            Action::Pair | Action::Reapply => Some("proxy"),
            Action::InstallTripletap => Some("tripletap"),
            _ => None,
        }
    }

    /// The oldest dispatcher that has this action.
    pub fn needs(self) -> u32 {
        match self {
            Action::FetchTemplates => 2,
            // dispatcher 7 writes a file only when it arrived whole; 13 keeps a crash of the interface on its way out
            // from rebooting the tablet, and 14 clears what a killed run left of that, so every action that starts the
            // interface needs it
            Action::FetchFonts => 8,
            Action::Restart | Action::Reapply | Action::InstallTripletap | Action::InstallPaprika => 14,
            // 16 says which Home cloud patch the tablet has, which rmObsidian's menu entry needs, and removes its old icons
            Action::InstallObsidian => 16,
            // 15 writes the cloud patches' own config.qml, which both write with the patches
            Action::InstallPatches | Action::Pair => 15,
            Action::UpdatesOff | Action::UpdatesOn => 20,
            Action::RepairConfig => CONFIGS_DISPATCHER,
            Action::InstallConverter | Action::RemoveConverter => 23,
            Action::StockStart
            | Action::RebuildHashtable
            | Action::XoviDebug
            | Action::SleepScreen
            | Action::SleepScreenReset => TOOLS_DISPATCHER,
            Action::VellumReenable | Action::VellumUninstall | Action::VellumUninstallAll => VELLUM_UNIT_DISPATCHER,
            Action::VellumInstall => VELLUM_INSTALL_DISPATCHER,
            Action::Unpair => UNPAIR_DISPATCHER,
            Action::InstallKeepawake | Action::RepairKeepawake | Action::RemoveKeepawake => KEEPAWAKE_DISPATCHER,
            Action::RemoveTripletap => RS_DISPATCHER,
            Action::InstallTailscale | Action::RemoveTailscale => TAILSCALE_DISPATCHER,
        }
    }

    /// What the action does, with the address the proxy is given.
    pub fn plan_for(self, upstream: &str) -> Plan {
        let patches = || crate::tablet::PATCHES.iter().map(|(name, _)| Step::Write { path: format!("{XOVI_PATCHES}/{name}"), what: "this server's patch".into() }).chain([cloud_config_step()]);
        match self {
            Action::Pair => Plan {
                action: self.name(),
                steps: patches()
                    .chain([
                        Step::Write { path: PAIR_CODE.into(), what: "a pairing code, which the pairing patch reads once".into() },
                    ])
                    .chain(proxy_steps(upstream))
                    .collect(),
            },
            Action::Reapply => Plan { action: self.name(), steps: proxy_steps(upstream) },
            other => other.plan(),
        }
    }

    pub fn plan(self) -> Plan {
        match self {
            Action::Pair | Action::Reapply => self.plan_for("<the server's address>"),
            Action::FetchTemplates => Plan {
                action: self.name(),
                steps: vec![
                    Step::Read { path: "/usr/share/remarkable/templates/*.template".into(), what: "the tablet's page templates".into() },
                    Step::Keep { what: "each one that is a valid template, in this server's templates folder; a file of the same name is replaced".into() },
                ],
            },
            Action::FetchFonts => Plan {
                action: self.name(),
                steps: vec![
                    Step::Read { path: "/usr/bin/xochitl".into(), what: "the tablet's interface, whose resources hold its fonts; it is read into memory and never kept".into() },
                    Step::Keep { what: "each font of reMarkable Sans and reMarkable Serif that typed text uses, in this server's fonts folder; a file of the same name is replaced".into() },
                ],
            },
            Action::InstallPatches => Plan {
                action: self.name(),
                steps: crate::tablet::PATCHES
                    .iter()
                    .map(|(name, _)| Step::Write { path: format!("{XOVI_PATCHES}/{name}"), what: "this server's patch, loaded at the next restart of the interface".into() })
                    .chain([cloud_config_step()])
                    .collect(),
            },
            Action::Restart => Plan {
                action: self.name(),
                steps: vec![Step::Restart { what: "the tablet's interface restarts; the screen goes blank for a moment".into() }],
            },
            Action::InstallConverter => Plan {
                action: self.name(),
                steps: vec![
                    Step::Write { path: converter::TABLET_PROGRAM.into(), what: format!("rm-convert, the converter, built into this server's image from rmConverter {} and checked against its pinned sha256", converter::version()) },
                    Step::Write { path: converter::TABLET_HOOK.into(), what: "xovi's start hook from the same commit, which runs it as a unit that is gone at the next boot".into() },
                    Step::Write { path: converter::TABLET_PATCH.into(), what: "the Convert entry of a document's More menu, from the same commit".into() },
                    Step::Restart { what: "the interface restarts through xovi's start, which starts the converter; refused while it fails by itself".into() },
                ],
            },
            Action::RemoveConverter => Plan {
                action: self.name(),
                steps: vec![
                    Step::Remove { path: converter::TABLET_PATCH.into(), what: "the Convert entry".into() },
                    Step::Remove { path: converter::TABLET_HOOK.into(), what: "xovi's start hook".into() },
                    Step::Remove { path: converter::TABLET_PROGRAM.into(), what: "the program; the documents it kept stay".into() },
                    Step::Run { command: "systemctl stop rm-convert".into(), what: "the converter stops".into() },
                    Step::Restart { what: "the interface restarts without the Convert entry".into() },
                ],
            },
            Action::RepairConfig => Plan {
                action: self.name(),
                steps: vec![
                    Step::Write { path: "/home/root/.config/<client>/config.qml".into(), what: "the client's config.qml again: this server's address and a new token; the token before stops working".into() },
                    Step::Restart { what: "the interface restarts, so the client reads the new token; refused while it fails by itself".into() },
                    Step::Read { path: "/home/root/.config/<client>/config.qml".into(), what: "the address and the token's sha256, to check this server accepts it".into() },
                ],
            },
            Action::InstallTripletap => {
                let t = &rstools::TRIPLETAP;
                Plan {
                    action: self.name(),
                    steps: vec![
                        Step::Write { path: format!("{RS_STAGED}/{}", t.name), what: format!("{} {} from github.com/MaymiPR, checked against its pinned sha256, unless the tablet has it or a newer one", t.repository, t.version) },
                        Step::Run { command: format!("{} install", t.name), what: "the tool's own install, which replaces the shell triple-tap's service on a tablet that has it; after a software update, its repair instead. The link's copy is then removed".into() },
                        Step::Write { path: format!("{}/xovi-tripletap", tripletap::DIR), what: "the tool, copied into its place by itself".into() },
                        Step::Write { path: format!("{}/config", tripletap::DIR), what: "its settings, only when there are none".into() },
                        Step::Write { path: format!("{}/version.txt", tripletap::DIR), what: "its version".into() },
                        Step::Write { path: tripletap::SERVICE.into(), what: "triple-tap's service".into() },
                        Step::Write { path: tripletap::SERVICE_LINK.into(), what: "the service enabled and started; the interface is not restarted".into() },
                    ],
                }
            }
            Action::RemoveTripletap => Plan {
                action: self.name(),
                steps: vec![
                    Step::Run { command: format!("{} uninstall", rstools::TRIPLETAP.name), what: "the tool's own uninstall: its service stopped and removed; the interface is not restarted".into() },
                    Step::Remove { path: tripletap::SERVICE.into(), what: "triple-tap's service".into() },
                    Step::Remove { path: tripletap::SERVICE_LINK.into(), what: "the link that enabled it".into() },
                    Step::Remove { path: tripletap::DIR.into(), what: "its folder, its settings with it".into() },
                ],
            },
            Action::InstallObsidian => Plan {
                action: self.name(),
                steps: vec![
                    Step::Write { path: format!("{XOVI_PATCHES}/{}", clients::RMOBSIDIAN_FILE), what: format!("rmObsidian's menu entry from github.com/MaymiPR, at commit {}", &clients::RMOBSIDIAN_REF[..8]) },
                    Step::Write { path: format!("{}/config.qml", clients::RMOBSIDIAN_DIR), what: "this server's address and a new token; the token before stops working".into() },
                    Step::Remove { path: format!("{}/archive-cloud.svg", clients::RMOBSIDIAN_DIR), what: "an icon the menu entry no longer uses".into() },
                    Step::Remove { path: format!("{}/archive-server.svg", clients::RMOBSIDIAN_DIR), what: "an icon the menu entry no longer uses".into() },
                    Step::Restart { what: "xovi's start, so the menu entry loads; refused while the interface fails by itself".into() },
                ],
            },
            Action::UpdatesOff | Action::UpdatesOn => {
                let (value, service) = if self == Action::UpdatesOff { ("false", "stop") } else { ("true", "start") };
                Plan {
                    action: self.name(),
                    steps: vec![
                        Step::Write { path: format!("{CONF_BACKUPS}/xochitl.conf.<time>"), what: "a copy of the tablet's settings as they are; the five newest are kept".into() },
                        Step::Restart { what: "the interface stops while the line changes, as it keeps its settings in memory, and starts again through xovi's start; refused while it fails by itself".into() },
                        Step::Write { path: XOCHITL_CONF.into(), what: format!("one line, AutoUpdate={value} under [General]; written beside it and renamed over it, and read back") },
                        Step::Run {
                            command: format!("systemctl {service} update-engine.service"),
                            what: if self == Action::UpdatesOff {
                                "the update service stops until the tablet starts again; the line lasts".into()
                            } else {
                                "the update service starts".into()
                            },
                        },
                    ],
                }
            }
            Action::StockStart => Plan {
                action: self.name(),
                steps: vec![Step::Restart { what: "the interface starts without the mods, through xovi's stock start, until it restarts; refused while it fails by itself".into() }],
            },
            Action::RebuildHashtable => Plan {
                action: self.name(),
                steps: vec![
                    Step::Run { command: "/home/root/xovi/rebuild_hashtable".into(), what: "qt-resource-rebuilder's hash table built for the software that runs; the tablet asks for its passcode, and it can take minutes".into() },
                    Step::Restart { what: "the interface starts again through xovi's start; refused while it fails by itself".into() },
                ],
            },
            Action::XoviDebug => Plan {
                action: self.name(),
                steps: vec![
                    Step::Run { command: "/home/root/xovi/debug".into(), what: "xovi's debug start for 30 seconds; its output is shown here".into() },
                    Step::Restart { what: "the interface starts again through xovi's start; refused while it fails by itself".into() },
                ],
            },
            Action::SleepScreen | Action::SleepScreenReset => Plan {
                action: self.name(),
                steps: vec![
                    Step::Write { path: format!("{CONF_BACKUPS}/xochitl.conf.<time>"), what: "a copy of the tablet's settings as they are".into() },
                    if self == Action::SleepScreen {
                        Step::Write { path: SLEEP_SCREEN.into(), what: "the picture, a PNG of at most 8 MiB".into() }
                    } else {
                        Step::Remove { path: SLEEP_SCREEN.into(), what: "the picture set here before".into() }
                    },
                    Step::Restart { what: "the interface stops while the line changes, as it keeps its settings in memory, and starts again through xovi's start; refused while it fails by itself".into() },
                    Step::Write { path: XOCHITL_CONF.into(), what: if self == Action::SleepScreen { "one line, SleepScreenPath under [General]".into() } else { "the SleepScreenPath line taken away".into() } },
                ],
            },
            Action::Unpair => Plan {
                action: self.name(),
                steps: vec![
                    Step::Write { path: format!("{CONF_BACKUPS}/xochitl.conf.<time>"), what: "a copy of the tablet's settings as they are".into() },
                    Step::Restart { what: "the interface stops while the lines go, as it keeps its settings in memory, and starts again through xovi's start; only when it holds a token, and refused while it fails by itself".into() },
                    Step::Write { path: XOCHITL_CONF.into(), what: "the devicetoken and usertoken lines taken away, their values never read".into() },
                ],
            },
            Action::InstallKeepawake => Plan {
                action: self.name(),
                steps: vec![
                    Step::Write { path: "/home/root/.homecloud/rmkeepawake.new".into(), what: format!("rmKeepAwake {} from github.com/MaymiPR, its pinned release's program, until its own install has run", if keepawake::VERSION.is_empty() { "(not released yet)" } else { keepawake::VERSION }) },
                    Step::Run { command: "rmkeepawake install".into(), what: "its own install; nothing restarts the interface".into() },
                    Step::Write { path: keepawake::BIN.into(), what: "its program, with its version and its switch beside it".into() },
                    Step::Write { path: keepawake::PATCH.into(), what: "the switch in the tablet's own settings, loaded at the interface's next start".into() },
                    Step::Write { path: keepawake::UNIT.into(), what: "its service, in the root partition's own /etc as well, so it lasts".into() },
                    Step::Write { path: keepawake::WANTS.into(), what: "the service enabled".into() },
                ],
            },
            Action::RepairKeepawake => Plan {
                action: self.name(),
                steps: vec![
                    Step::Run { command: "rmkeepawake repair".into(), what: "its own repair after an OS update; nothing restarts the interface".into() },
                    Step::Write { path: keepawake::UNIT.into(), what: "its service again".into() },
                    Step::Write { path: keepawake::WANTS.into(), what: "the service enabled again".into() },
                ],
            },
            Action::InstallTailscale => Plan {
                action: self.name(),
                steps: vec![
                    Step::Write { path: format!("{}/new", tailscale::FOLDER), what: format!("Tailscale {}, its official static programs for the tablet's board from pkgs.tailscale.com, checked against the sha256 this server pins, kept only once each says its version on the tablet", tailscale::VERSION) },
                    Step::Write { path: format!("{}/flags", tailscale::FOLDER), what: "the port and tun mode the running daemon has, kept from the first install".into() },
                    Step::Write { path: tailscale::HOOK.into(), what: "the hook in xovi's start that starts its daemon where an OS update took its boot unit away".into() },
                    Step::Run { command: "systemctl stop tailscaled.service".into(), what: "the daemon that runs now stops, once, in a unit of its own; a link over Tailscale drops for a moment".into() },
                    Step::Write { path: format!("{}/bin", tailscale::FOLDER), what: "the programs moved in".into() },
                    Step::Run { command: "systemd-run --unit=homecloud-tailscaled".into(), what: format!("its daemon started on Tailscale's state in {}, so the tablet keeps its sign-in; nothing restarts the interface", tailscale::STATE) },
                    Step::Write { path: tailscale::UNIT.into(), what: "once the daemon holds, its boot unit, so it starts at each boot by itself; the system partition is writable only while it is written".into() },
                    Step::Write { path: tailscale::WANTS.into(), what: "the boot unit enabled".into() },
                    Step::Remove { path: tailscale::VELLUM_WANTS.into(), what: "Vellum's tailscaled.service no longer started at boot, where it was".into() },
                ],
            },
            Action::RemoveTailscale => Plan {
                action: self.name(),
                steps: vec![
                    Step::Remove { path: tailscale::HOOK.into(), what: "the hook that starts its daemon".into() },
                    Step::Run { command: "systemctl stop homecloud-tailscaled".into(), what: "its daemon stops: the tablet leaves the tailnet, and a link over Tailscale ends".into() },
                    Step::Remove { path: tailscale::WANTS.into(), what: "the boot unit's link".into() },
                    Step::Remove { path: tailscale::UNIT.into(), what: "its boot unit".into() },
                    Step::Remove { path: format!("{}/bin", tailscale::FOLDER), what: format!("its programs; Tailscale's state in {} stays, with the sign-in", tailscale::STATE) },
                ],
            },
            Action::RemoveKeepawake => Plan {
                action: self.name(),
                steps: vec![
                    Step::Run { command: "rmkeepawake uninstall".into(), what: "its own uninstall: the service stops; nothing restarts the interface".into() },
                    Step::Remove { path: keepawake::WANTS.into(), what: "the service's link".into() },
                    Step::Remove { path: keepawake::UNIT.into(), what: "its service".into() },
                    Step::Remove { path: keepawake::PATCH.into(), what: "the switch in the tablet's settings".into() },
                    Step::Remove { path: keepawake::BIN.into(), what: "its folder, its switch with it".into() },
                ],
            },
            Action::VellumReenable => Plan {
                action: self.name(),
                steps: vec![Step::Run { command: "vellum reenable".into(), what: "Vellum sets up its mods on the system partition again after an OS update".into() }],
            },
            Action::VellumInstall => Plan {
                action: self.name(),
                steps: vec![
                    Step::Write { path: "/home/root/.homecloud/vellum/vellum-bootstrap.sh".into(), what: format!("vellum-cli's installer from github.com/vellum-dev, the release whose sha256 is {}", clients::VELLUM_BOOTSTRAP_SUM) },
                    Step::Run { command: "bash vellum-bootstrap.sh".into(), what: "Vellum's installer: it downloads apk, Vellum and Vellum's key, each checked against a sha256 it pins, into /home/root/.vellum, installs mount-utils, adds Vellum to /home/root/.bashrc and starts nothing".into() },
                ],
            },
            Action::VellumUninstall | Action::VellumUninstallAll => Plan {
                action: self.name(),
                steps: vec![Step::Run {
                    command: if self == Action::VellumUninstallAll { "vellum self uninstall --all -y".into() } else { "vellum self uninstall -y".into() },
                    what: if self == Action::VellumUninstallAll {
                        "Vellum and every package it installed are removed with their settings and data, xovi and the mods with them".into()
                    } else {
                        "Vellum's folder is removed, and with it the program of every package that keeps one there (Tailscale among them); what packages put outside it, xovi and its extensions, stays, and their settings stay".into()
                    },
                }],
            },
            Action::InstallPaprika => Plan {
                action: self.name(),
                steps: clients::RMPAPRIKA_APP
                    .iter()
                    .map(|(name, _)| Step::Write { path: format!("{}/{name}", clients::APPLOAD_DIR), what: format!("rmPaprika {} from github.com/MaymiPR, for AppLoad, when the tablet has it and runs software before {SIDEBAR_FROM}", crate::tablet::RMPAPRIKA_VERSION) })
                    .chain([
                        Step::Write { path: format!("{XOVI_PATCHES}/rmpaprika-sidebar-3.29.qmd"), what: "rmPaprika's sidebar entry, when its release has one".into() },
                        Step::Remove { path: clients::APPLOAD_DIR.into(), what: format!("the AppLoad copy, from {SIDEBAR_FROM} on where the sidebar entry opens the app: moved aside into /home/root/.homecloud/backup") },
                        Step::Write { path: clients::SIDEBAR_QML.into(), what: "the app the sidebar entry opens, when its release has one".into() },
                        Step::Write { path: format!("{}/config.qml", clients::RMPAPRIKA_DIR), what: "this server's address and a new token; the token before stops working".into() },
                        Step::Restart { what: "xovi's start, so the app and the entry load; refused while the interface fails by itself".into() },
                    ])
                    .collect(),
            },
        }
    }
}

/// Why the link could not do something, in words for the owner. Never holds a password.
#[derive(Debug, Clone, PartialEq)]
pub enum LinkError {
    BadAddress(String),
    NotPrivate,
    Tailscale,
    Unreachable,
    NotDropbear(String),
    /// nothing at the address answered as a tablet's SSH server: one message for a closed port, another device or
    /// no answer, so the form says nothing about what else is on the network
    NoTablet,
    /// Tailscale SSH holds the login until someone approves it at this address (its "check" mode)
    TailscaleApproval(String),
    HostKeyChanged,
    PasswordRefused,
    KeyRefused,
    NotForced,
    Unsupported(String),
    /// Not tested on this software, and Install anyway is off: refused outright.
    Untested(String),
    NotLinked,
    Locked,
    Outdated,
    /// the interface fails by itself right now: the link starts nothing
    Failing,
    /// another action runs on this tablet now
    Busy,
    /// this server holds the tablet for something else now: what, in a few words ("a backup")
    HeldBy(String),
    /// the SSH session ended in the middle of an action: the tablet restarted (or left the network)
    Dropped,
    /// Forget is for a tablet that does not answer, and this one answered with its own host key
    Answers,
    Refused(String),
    Failed(String),
    /// the address is not one the root password may go to: why
    NotHome(String),
    /// a tablet not linked yet answered a new Connect with another host key than the first Connect, a few minutes
    /// ago: the two fingerprints, when the address passed the network rule (else empty)
    CandidateChanged { first: String, now: String },
}

impl std::fmt::Display for LinkError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::BadAddress(_) => write!(f, "That is not an address: type it as 192.168.1.10."),
            Self::NotPrivate => write!(f, "That address is not on a private network: use the tablet's Wi-Fi or USB address."),
            Self::Tailscale => write!(f, "That is a Tailscale address: choose Tailscale."),
            Self::Unreachable => write!(f, "The tablet is not reachable: wake it, then try again."),
            Self::NotDropbear(_) => write!(f, "That is not the tablet's own SSH server: use its Wi-Fi or USB address."),
            Self::HostKeyChanged => write!(f, "the tablet answered with another host key than the one pinned at its first link, so nothing was sent: if it was reset or replaced, choose Forget this tablet, then link it again"),
            Self::NoTablet => write!(f, "No reMarkable answered there: check the address and wake the tablet, or link over Tailscale or USB."),
            Self::TailscaleApproval(url) => write!(f, "Tailscale wants you to approve this once: open {url}, approve, then choose Link over Tailscale again"),
            Self::PasswordRefused => write!(f, "Wrong password. Try again."),
            Self::KeyRefused => write!(f, "the tablet did not accept this server's key: link it again"),
            Self::NotForced => write!(f, "the tablet runs any command with this server's key, not only the link's actions: unlink"),
            Self::Unsupported(v) => write!(f, "this was not tested on software {v}: Install anyway tries it, and puts the tablet's files back if the interface does not run with it"),
            Self::Untested(v) => write!(f, "this was not tested on software {v}: it waits for a server made for that software"),
            Self::NotLinked => write!(f, "this tablet is not linked"),
            Self::Locked => write!(f, "the tablet is locked and refuses SSH: unlock it first, then try again"),
            Self::Outdated => write!(f, "the link on the tablet is older than this server: link it again"),
            Self::Failing => write!(f, "The reMarkable UI keeps failing on its own. Restart the tablet, then try again"),
            Self::Busy => write!(f, "another action runs on this tablet now: wait for it to finish"),
            Self::HeldBy(what) => write!(f, "{what} runs on this tablet now: wait for it to finish, then try again"),
            Self::Dropped => write!(f, "the tablet restarted during this step: it is checked again once it is back"),
            Self::Answers => write!(f, "the tablet answers now, so it is not forgotten: Unlink and Unpair take this server's key and its pairing off the tablet itself"),
            Self::Refused(why) => write!(f, "{}", sentence(why)),
            Self::Failed(why) => write!(f, "{why}"),
            Self::NotHome(why) => write!(f, "{}", sentence(&format!("{why}: link over Tailscale or USB"))),
            Self::CandidateChanged { first, now } if !first.is_empty() && !now.is_empty() => write!(f, "Another device answered than a few minutes ago ({first}, now {now}), so nothing was kept: if the tablet was reset, try again in 10 minutes."),
            Self::CandidateChanged { .. } => write!(f, "Another device answered than a few minutes ago, so nothing was kept: if the tablet was reset, try again in 10 minutes."),
        }
    }
}

/// A reason as the page shows it: one sentence, capitalised, with its full stop.
fn sentence(why: &str) -> String {
    let why = why.trim();
    let mut c = why.chars();
    let mut s = c.next().map(|f| f.to_uppercase().chain(c).collect::<String>()).unwrap_or_default();
    if !s.ends_with(['.', '?', '!']) {
        s.push('.');
    }
    s
}

/// A password, kept out of logs and wiped after use.
#[derive(Default)]
pub struct Secret(Zeroizing<String>);

impl<'de> Deserialize<'de> for Secret {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Secret, D::Error> {
        String::deserialize(d).map(|s| Secret(Zeroizing::new(s)))
    }
}

impl Secret {
    #[cfg(test)]
    pub fn new(s: &str) -> Secret {
        Secret(Zeroizing::new(s.to_string()))
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("<hidden>")
    }
}

// ---------------------------------------------------------------- addresses

/// An address on a private network: the LAN, a link-local or USB address, a VPN such as Tailscale (100.64.0.0/10),
/// or this machine.
pub fn private(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let o = v4.octets();
            v4.is_private() || v4.is_loopback() || v4.is_link_local() || (o[0] == 100 && (64..128).contains(&o[1]))
        }
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return private(IpAddr::V4(v4));
            }
            let s = v6.segments()[0];
            v6.is_loopback() || (s & 0xfe00) == 0xfc00 || (s & 0xffc0) == 0xfe80
        }
    }
}

/// The tablet's address as typed: a name or an address, with an optional port (22 when none).
pub fn parse_address(typed: &str) -> Result<(String, u16), LinkError> {
    let t = typed.trim();
    let bad = || LinkError::BadAddress(t.to_string());
    if t.is_empty() || t.len() > 253 || t.chars().any(|c| c.is_whitespace() || c.is_control() || c == '/' || c == '@') {
        return Err(bad());
    }
    if let Ok(ip) = t.parse::<IpAddr>() {
        return Ok((ip.to_string(), 22));
    }
    if let Ok(sa) = t.parse::<SocketAddr>() {
        return Ok((sa.ip().to_string(), sa.port()));
    }
    let (host, port) = match t.rsplit_once(':') {
        Some((h, p)) => (h, p.parse::<u16>().map_err(|_| bad())?),
        None => (t, 22),
    };
    if host.is_empty() || !host.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.') {
        return Err(bad());
    }
    Ok((host.to_string(), port))
}

/// A Tailscale address (100.64.0.0/10): Tailscale SSH answers there, not the tablet's own SSH server.
pub fn tailscale(ip: IpAddr) -> bool {
    let v4 = match ip {
        IpAddr::V4(v4) => Some(v4),
        IpAddr::V6(v6) => v6.to_ipv4_mapped(),
    };
    v4.is_some_and(|v| v.octets()[0] == 100 && (64..128).contains(&v.octets()[1]))
}

/// The address to connect to: every address the name stands for is on home Wi-Fi or USB (private, and not a
/// Tailscale address). The page the password is typed in may still be opened over Tailscale.
async fn resolve(address: &str) -> Result<SocketAddr, LinkError> {
    let (host, port) = parse_address(address)?;
    let found: Vec<SocketAddr> = tokio::time::timeout(CONNECT, tokio::net::lookup_host((host.as_str(), port)))
        .await
        .map_err(|_| LinkError::Unreachable)?
        .map_err(|_| LinkError::Unreachable)?
        .collect();
    if found.is_empty() {
        return Err(LinkError::Unreachable);
    }
    // over Tailscale, Tailscale SSH answers port 22, not the tablet's own SSH server: only the link's own port there
    if found.iter().any(|a| tailscale(a.ip())) && port != tailnet::TAILNET_PORT {
        return Err(LinkError::Tailscale);
    }
    if !found.iter().all(|a| private(a.ip())) {
        return Err(LinkError::NotPrivate);
    }
    Ok(found[0])
}

/// How long a Connect that finds no tablet takes, whatever the reason: longer than a lookup and a connection take to
/// fail, so a closed port, silence, a failed lookup and another device answer alike.
const PROBE_WAIT: Duration = Duration::from_secs(if cfg!(test) { 2 } else { 10 });
/// How long Forget tries a tablet's addresses before it counts as not answering.
const FORGET_TRIES: Duration = Duration::from_secs(if cfg!(test) { 2 } else { 10 });
/// How long a tablet not linked yet keeps the host key its first Connect saw against another answering.
const CANDIDATE_KEPT: Duration = Duration::from_secs(600);

#[cfg(test)]
thread_local! {
    /// The tests' stand-ins all listen on the loopback address, which the rules take as USB: this makes it off the
    /// home network instead.
    pub(crate) static OFF_HOME: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether the root password may go to `ip`, judged before any connection: this server would reach it from its own
/// USB network, or it is on the home network (`home::home_check`).
fn password_may_go(ip: IpAddr) -> bool {
    #[cfg(test)]
    if OFF_HOME.with(|o| o.get()) {
        return false;
    }
    tailnet::route_from(ip).is_some_and(usb_local) || home::home_check(ip).is_ok()
}

/// A first contact's network part: the name looked up, the address counted against the tries and judged by the
/// network rule, then, only where the password may go or a linked tablet's pinned key is checked, a connection for
/// the host key. Off the home network nothing is connected to and no key is read: the command's secret proves the
/// tablet later. Returns the host key read (if any), whether the password may go there, and how far the home check
/// went. Every failure but a locked tablet on the home network and too many tries is [`LinkError::NoTablet`].
async fn first_contact(address: &str, pinned: Option<&PublicKey>) -> Result<(Option<String>, bool, String), LinkError> {
    let addr = resolve(address).await.map_err(|_| LinkError::NoTablet)?;
    address_tries_left(addr.ip())?;
    let may = password_may_go(addr.ip());
    if !may && pinned.is_none() {
        return Ok((None, false, String::new()));
    }
    let conn = Conn::open(addr, pinned).await.map_err(|e| match e {
        LinkError::Locked | LinkError::HostKeyChanged if may => e,
        _ => LinkError::NoTablet,
    })?;
    let host_key = conn.host_key.to_openssh().map_err(|_| LinkError::NoTablet);
    let password = may && conn.password_here();
    let usb = conn.local.is_some_and(|l| usb_local(l.ip()));
    conn.close().await;
    let home = if password && !usb { home::home_check(addr.ip()).map(|c| c.name().to_string()).unwrap_or_default() } else { String::new() };
    Ok((Some(host_key?), password, home))
}

// ---------------------------------------------------------------- the SSH connection

/// Accepts the tablet's host key when it is the pinned one (or, at first contact, any key), and remembers it.
struct Pin {
    expected: Option<PublicKey>,
    seen: Arc<Mutex<Option<PublicKey>>>,
    /// what the server said before a login (Tailscale SSH puts its approval link there)
    banner: Arc<Mutex<String>>,
}

impl client::Handler for Pin {
    type Error = russh::Error;

    async fn check_server_key(&mut self, key: &PublicKeyOrCertificate) -> Result<bool, Self::Error> {
        let key = key.public_key();
        let ok = self.expected.as_ref().is_none_or(|e| e.key_data() == key.key_data());
        *self.seen.lock() = Some(key);
        Ok(ok)
    }

    async fn auth_banner(&mut self, banner: &str, _session: &mut client::Session) -> Result<(), Self::Error> {
        let mut kept = self.banner.lock();
        if kept.len() < 4096 {
            kept.push_str(&banner.chars().take(4096).collect::<String>());
        }
        Ok(())
    }
}

pub struct Conn {
    handle: client::Handle<Pin>,
    pub host_key: PublicKey,
    /// the tablet said it is locked before its greeting
    locked: bool,
    /// a start of the interface said it crashed on its way out (and was started again)
    crashed: bool,
    /// this server's own end of the connection, and the tablet's
    local: Option<SocketAddr>,
    peer: SocketAddr,
    banner: Arc<Mutex<String>>,
}

/// What a command printed and how it ended.
#[derive(Debug)]
pub struct Output {
    pub code: Option<u32>,
    pub data: Vec<u8>,
    pub stdout: String,
    pub stderr: String,
}

/// What a server sends before its key exchange. RFC 4253 (section 4.2) lets it send other lines before its
/// identification line; a reMarkable sends its lock state first (`unlocked`).
#[derive(Debug, PartialEq)]
enum Greeting {
    /// The identification line (`SSH-2.0-...`), and whether a line before it said the tablet is locked.
    Id(String, bool),
    /// The server closed the connection after these lines, without an identification.
    Closed(Vec<String>),
    /// No identification within the limits, or in time.
    Missing,
}

/// The most lines and bytes read before the identification line, as russh allows.
const GREETING_LINES: usize = 20;
const GREETING_BYTES: usize = 4096;

fn clean(line: &[u8]) -> String {
    String::from_utf8_lossy(line).trim().chars().filter(|c| !c.is_control()).take(64).collect()
}

/// Reads the server's lines up to its identification line. Returns what was said, and the bytes from the
/// identification line on, which the SSH session reads next.
async fn greeting<R: tokio::io::AsyncRead + Unpin>(r: &mut R) -> (Greeting, Vec<u8>) {
    use tokio::io::AsyncReadExt;
    let mut buf: Vec<u8> = Vec::new();
    let mut lines = Vec::new();
    let mut chunk = [0u8; 512];
    loop {
        // every complete line so far
        while let Some(end) = buf.iter().position(|b| *b == b'\n') {
            if buf.starts_with(b"SSH-") {
                let locked = lines.iter().any(|l: &String| l.eq_ignore_ascii_case("locked"));
                return (Greeting::Id(clean(&buf[..end]), locked), buf);
            }
            lines.push(clean(&buf[..end]));
            buf.drain(..=end);
            if lines.len() > GREETING_LINES {
                return (Greeting::Missing, buf);
            }
        }
        if buf.len() > GREETING_BYTES {
            return (Greeting::Missing, buf);
        }
        match r.read(&mut chunk).await {
            Ok(0) | Err(_) => return (Greeting::Closed(lines), buf),
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
        }
    }
}

/// The socket, with the bytes already read from it put back in front.
struct Replayed {
    head: Vec<u8>,
    at: usize,
    socket: tokio::net::TcpStream,
}

impl tokio::io::AsyncRead for Replayed {
    fn poll_read(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>, out: &mut tokio::io::ReadBuf<'_>) -> std::task::Poll<std::io::Result<()>> {
        if self.at < self.head.len() {
            let n = out.remaining().min(self.head.len() - self.at);
            let at = self.at;
            out.put_slice(&self.head[at..at + n]);
            self.at += n;
            return std::task::Poll::Ready(Ok(()));
        }
        std::pin::Pin::new(&mut self.socket).poll_read(cx, out)
    }
}

impl tokio::io::AsyncWrite for Replayed {
    fn poll_write(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>, data: &[u8]) -> std::task::Poll<std::io::Result<usize>> {
        std::pin::Pin::new(&mut self.socket).poll_write(cx, data)
    }
    fn poll_flush(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.socket).poll_flush(cx)
    }
    fn poll_shutdown(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.socket).poll_shutdown(cx)
    }
}

impl Conn {
    /// Connects and checks the host key against `pinned`; with none, any key is taken and returned to be pinned.
    pub async fn open(addr: SocketAddr, pinned: Option<&PublicKey>) -> Result<Conn, LinkError> {
        Self::open_as(addr, pinned, SSH_SERVER).await
    }

    /// [`Conn::open`] to an SSH server whose identification starts with `server` (Tailscale SSH says "Tailscale").
    async fn open_as(addr: SocketAddr, pinned: Option<&PublicKey>, server: &str) -> Result<Conn, LinkError> {
        let mut socket = tokio::time::timeout(CONNECT, tokio::net::TcpStream::connect(addr))
            .await
            .map_err(|_| LinkError::Unreachable)?
            .map_err(|_| LinkError::Unreachable)?;
        let local = socket.local_addr().ok();
        let (said, head) = tokio::time::timeout(CONNECT, greeting(&mut socket)).await.unwrap_or((Greeting::Missing, Vec::new()));
        let locked = match said {
            Greeting::Id(id, locked) if id.starts_with(server) => locked,
            Greeting::Id(id, _) => return Err(LinkError::NotDropbear(id)),
            Greeting::Closed(lines) if lines.iter().any(|l| l.eq_ignore_ascii_case("locked")) => return Err(LinkError::Locked),
            Greeting::Closed(lines) => return Err(LinkError::NotDropbear(lines.first().cloned().unwrap_or_else(|| "nothing".into()))),
            Greeting::Missing => return Err(LinkError::NotDropbear("no SSH greeting".into())),
        };
        let socket = Replayed { head, at: 0, socket };
        // a tablet that reboots mid-action closes no connection: keepalives notice it within half a minute
        let config = Arc::new(client::Config { inactivity_timeout: Some(ACTION), keepalive_interval: Some(Duration::from_secs(10)), keepalive_max: 3, ..Default::default() });
        let seen = Arc::new(Mutex::new(None));
        let banner = Arc::new(Mutex::new(String::new()));
        let pin = Pin { expected: pinned.cloned(), seen: seen.clone(), banner: banner.clone() };
        let connected = tokio::time::timeout(CONNECT * 2, client::connect_stream(config, socket, pin)).await;
        let host_key = seen.lock().clone();
        let changed = matches!((pinned, &host_key), (Some(p), Some(k)) if p.key_data() != k.key_data());
        if changed {
            return Err(LinkError::HostKeyChanged);
        }
        let handle = connected.map_err(|_| LinkError::Unreachable)?.map_err(|e| LinkError::Failed(format!("SSH: {e}")))?;
        let host_key = host_key.ok_or_else(|| LinkError::Failed("SSH: the tablet sent no host key".into()))?;
        Ok(Conn { handle, host_key, locked, crashed: false, local, peer: addr, banner })
    }

    pub async fn password(&mut self, password: &Secret) -> Result<(), LinkError> {
        // only over this server's own USB network, or the home network it shares with the tablet: an address
        // alone can lead anywhere (on a server with no cable to the tablet, 10.11.99.1 goes to the default gateway)
        if !self.local.is_some_and(|l| usb_local(l.ip()) || home_network(l, self.peer)) {
            return Err(LinkError::Refused(PASSWORD_NOT_HERE.into()));
        }
        let res = self.handle.authenticate_password("root", password.0.as_str()).await;
        match res {
            Ok(r) if r.success() => Ok(()),
            Ok(_) if self.locked => Err(LinkError::Locked),
            Ok(_) => Err(LinkError::PasswordRefused),
            Err(e) => Err(LinkError::Failed(format!("SSH: {e}"))),
        }
    }

    /// Whether the root password may be sent on this connection: over USB, or on the home network.
    pub fn password_here(&self) -> bool {
        self.local.is_some_and(|l| usb_local(l.ip()) || home_network(l, self.peer))
    }

    /// Logs in as root with no credentials: Tailscale SSH lets a node in when the tailnet's SSH rules allow it. When
    /// its rules ask for an approval first ("check"), it says so with a link and holds the login: the link is handed
    /// to `seen` as soon as it comes, never followed, and the login waits for the owner's approval up to
    /// [`TAILSCALE_APPROVAL`], then goes on by itself.
    pub async fn none(&mut self, seen: &(dyn Fn(String) + Send + Sync)) -> Result<(), LinkError> {
        let banner = self.banner.clone();
        let handle = &mut self.handle;
        approved(async move { handle.authenticate_none("root").await.is_ok_and(|r| r.success()) }, &banner, seen).await
    }

    pub async fn key(&mut self, key: &PrivateKey) -> Result<(), LinkError> {
        let with_alg = russh::keys::PrivateKeyWithHashAlg::new(Arc::new(key.clone()), None);
        let said = tokio::time::timeout(CONNECT * 2, self.handle.authenticate_publickey("root", with_alg)).await.map_err(|_| LinkError::Unreachable)?;
        match said {
            Ok(r) if r.success() => Ok(()),
            Ok(_) if self.locked => Err(LinkError::Locked),
            Ok(_) => Err(LinkError::KeyRefused),
            Err(e) => Err(LinkError::Failed(format!("SSH: {e}"))),
        }
    }

    /// Runs one of the link's fixed commands, with `input` on its standard input.
    pub async fn run(&mut self, command: &str, input: &[u8]) -> Result<Output, LinkError> {
        self.run_for(command, input, ACTION).await
    }

    /// `run`, with its own time limit.
    pub async fn run_for(&mut self, command: &str, input: &[u8], limit: Duration) -> Result<Output, LinkError> {
        let failed = |e: russh::Error| LinkError::Failed(format!("SSH: {e}"));
        let work = async {
            let mut ch = self.handle.channel_open_session().await.map_err(failed)?;
            ch.exec(true, command).await.map_err(failed)?;
            if !input.is_empty() {
                ch.data(input).await.map_err(failed)?;
            }
            ch.eof().await.map_err(failed)?;
            let (mut out, mut err, mut code) = (Vec::new(), Vec::new(), None);
            while let Some(msg) = ch.wait().await {
                if out.len() + err.len() > LARGEST_ANSWER {
                    return Err(LinkError::Failed("the tablet's answer is too large".into()));
                }
                match msg {
                    ChannelMsg::Data { data } => out.extend_from_slice(&data),
                    ChannelMsg::ExtendedData { data, ext: 1 } => err.extend_from_slice(&data),
                    ChannelMsg::ExitStatus { exit_status } => code = Some(exit_status),
                    _ => {}
                }
            }
            // the channel ended without the dispatcher's exit status: the session dropped (a reboot)
            if code.is_none() {
                return Err(LinkError::Dropped);
            }
            let stdout = String::from_utf8_lossy(&out).into_owned();
            Ok(Output { code, data: out, stdout, stderr: String::from_utf8_lossy(&err).into_owned() })
        };
        let out = busy(tokio::time::timeout(limit, work).await.map_err(|_| LinkError::Failed("the tablet did not answer in time".into()))??)?;
        if out.code == Some(0) && out.stdout.starts_with("homecloud-link ") && out.stdout.trim_end().ends_with(" crashed") {
            self.crashed = true;
        }
        Ok(out)
    }

    /// Runs one of the link's commands, with `input` on its standard input, and writes its standard output into
    /// `sink` as it comes, for an answer too large to hold (a backup, a file); `progress` counts the bytes written,
    /// and more than `most` ends it. The standard error and the exit status come back as an `Output` with no data.
    pub async fn run_into(&mut self, command: &str, input: &[u8], sink: &mut tokio::fs::File, progress: &std::sync::atomic::AtomicU64, most: u64, limit: Duration) -> Result<Output, LinkError> {
        use tokio::io::AsyncWriteExt;
        let failed = |e: russh::Error| LinkError::Failed(format!("SSH: {e}"));
        let work = async {
            let mut ch = self.handle.channel_open_session().await.map_err(failed)?;
            ch.exec(true, command).await.map_err(failed)?;
            if !input.is_empty() {
                ch.data(input).await.map_err(failed)?;
            }
            ch.eof().await.map_err(failed)?;
            let (mut err, mut code) = (Vec::new(), None);
            let mut tick = tokio::time::interval(Duration::from_secs(1));
            let mut moved = tokio::time::Instant::now();
            loop {
                let msg = tokio::select! {
                    msg = ch.wait() => msg,
                    _ = tick.tick() => {
                        if moved.elapsed() >= STALL {
                            return Err(LinkError::Failed(format!("the tablet stopped sending for {} seconds", STALL.as_secs())));
                        }
                        continue;
                    }
                };
                let Some(msg) = msg else { break };
                moved = tokio::time::Instant::now();
                match msg {
                    ChannelMsg::Data { data } => {
                        if progress.load(std::sync::atomic::Ordering::Relaxed) + data.len() as u64 > most {
                            return Err(LinkError::Failed("what the tablet sends is too large".into()));
                        }
                        sink.write_all(&data).await.map_err(|e| LinkError::Failed(format!("cannot keep what the tablet sends: {e}")))?;
                        progress.fetch_add(data.len() as u64, std::sync::atomic::Ordering::Relaxed);
                    }
                    ChannelMsg::ExtendedData { data, ext: 1 } if err.len() < 1 << 16 => err.extend_from_slice(&data),
                    ChannelMsg::ExitStatus { exit_status } => code = Some(exit_status),
                    _ => {}
                }
            }
            if code.is_none() {
                return Err(LinkError::Dropped);
            }
            sink.flush().await.map_err(|e| LinkError::Failed(format!("cannot keep what the tablet sends: {e}")))?;
            Ok(Output { code, data: Vec::new(), stdout: String::new(), stderr: String::from_utf8_lossy(&err).into_owned() })
        };
        busy(tokio::time::timeout(limit, work).await.map_err(|_| LinkError::Failed("the tablet did not answer in time".into()))??)
    }

    /// Runs one of the link's commands with a file on its standard input, sent as it is read.
    pub async fn run_from(&mut self, command: &str, source: tokio::fs::File, limit: Duration) -> Result<Output, LinkError> {
        self.run_sending(command, source, &std::sync::atomic::AtomicU64::new(0), || {}, limit, limit).await
    }

    /// Runs one of the link's commands with a file on its standard input, sent as it is read, while its answer is
    /// read: a command that ends before it has read everything (a refusal) ends this with what it said, instead of
    /// leaving the send waiting for room the tablet never gives. `progress` counts the bytes sent and `sent` is
    /// called once all are; the send fails when no byte moves for `STALL`, the answer after it when none comes in
    /// `after`, and the whole in `limit`.
    pub async fn run_sending(&mut self, command: &str, mut source: impl tokio::io::AsyncRead + Unpin, progress: &std::sync::atomic::AtomicU64, sent: impl FnOnce(), after: Duration, limit: Duration) -> Result<Output, LinkError> {
        use std::sync::atomic::Ordering::Relaxed;
        use tokio::io::AsyncReadExt;
        use tokio::time::Instant;
        let failed = |e: russh::Error| LinkError::Failed(format!("SSH: {e}"));
        let work = async {
            let ch = self.handle.channel_open_session().await.map_err(failed)?;
            ch.exec(true, command).await.map_err(failed)?;
            let (mut read, write) = ch.split();
            let mut sent = Some(sent);
            let send = async {
                let mut buf = vec![0u8; 1 << 16];
                loop {
                    let n = source.read(&mut buf).await.map_err(|e| LinkError::Failed(format!("cannot read what is sent: {e}")))?;
                    if n == 0 {
                        break;
                    }
                    write.data_bytes(bytes::Bytes::copy_from_slice(&buf[..n])).await.map_err(failed)?;
                    progress.fetch_add(n as u64, Relaxed);
                }
                if let Some(f) = sent.take() {
                    f();
                }
                write.eof().await.map_err(failed)
            };
            tokio::pin!(send);
            let (mut out, mut err, mut code) = (Vec::new(), Vec::new(), None);
            let mut sending = true;
            // a send that failed: the answer is still read for a moment, since the tablet's reason says more
            let mut send_error = None;
            let (mut seen, mut moved) = (progress.load(Relaxed), Instant::now());
            let mut answer_by = None;
            let mut tick = tokio::time::interval(Duration::from_secs(1));
            loop {
                tokio::select! {
                    done = &mut send, if sending => {
                        sending = false;
                        answer_by = Some(Instant::now() + if done.is_ok() { after } else { Duration::from_secs(2) });
                        send_error = done.err();
                    }
                    msg = read.wait() => match msg {
                        Some(ChannelMsg::Data { data }) if out.len() < 1 << 16 => out.extend_from_slice(&data),
                        Some(ChannelMsg::ExtendedData { data, ext: 1 }) if err.len() < 1 << 16 => err.extend_from_slice(&data),
                        Some(ChannelMsg::ExitStatus { exit_status }) => code = Some(exit_status),
                        Some(_) => {}
                        None => break,
                    },
                    _ = tick.tick() => {
                        if sending {
                            let now = progress.load(Relaxed);
                            if now != seen {
                                (seen, moved) = (now, Instant::now());
                            } else if moved.elapsed() >= STALL {
                                return Err(LinkError::Failed(format!("the tablet stopped taking what is sent for {} seconds", STALL.as_secs())));
                            }
                        } else if answer_by.is_some_and(|t| Instant::now() >= t) {
                            return Err(send_error.take().unwrap_or_else(|| LinkError::Failed("the tablet did not answer in time".into())));
                        }
                    }
                }
            }
            if code.is_none() {
                return Err(send_error.unwrap_or(LinkError::Dropped));
            }
            let stdout = String::from_utf8_lossy(&out).into_owned();
            Ok(Output { code, data: out, stdout, stderr: String::from_utf8_lossy(&err).into_owned() })
        };
        busy(tokio::time::timeout(limit, work).await.map_err(|_| LinkError::Failed("the tablet did not answer in time".into()))??)
    }

    pub async fn close(self) {
        let _ = tokio::time::timeout(CONNECT, self.handle.disconnect(russh::Disconnect::ByApplication, "", "en")).await;
    }
}

/// The software the patches are made for, as the page names it ("3.29").
pub fn patches_for() -> String {
    SUPPORTED.iter().map(|p| p.trim_end_matches('.')).collect::<Vec<_>>().join(", ")
}

/// Whether the interface patches were tested on this software. Everything else the link does runs on any; an install
/// that depends on it runs on other software only when the owner chose Install anyway.
pub fn tested(version: &str) -> bool {
    SUPPORTED.iter().any(|p| version.starts_with(p))
}

// ---------------------------------------------------------------- what is kept on the server

/// A tablet's link, as kept in `link.json`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LinkInfo {
    pub address: String,
    /// The pinned host key, as an OpenSSH public key line.
    pub host_key: String,
    /// Linked once the key is on the tablet and the dispatcher answered; before that, pending.
    pub linked: bool,
    /// The one-time secret the paste command leaves on the tablet, which the tablet's first answer must prove before
    /// its host key is trusted; empty once linked.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub proof: String,
    /// The host key was proven: by linking over USB with the root password, or by the paste command's secret.
    #[serde(default)]
    pub proven: bool,
    #[serde(default)]
    pub linked_at: String,
    #[serde(default)]
    pub version: String,
    /// The link's own SSH port on the tablet's tailnet address (`100.x.y.z:2222`), once it is switched on; tried when
    /// the address above does not answer.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub tailnet: String,
    /// At a probe: whether the root password may be sent to the tablet that answered (over USB, or on the home
    /// network); never kept.
    #[serde(skip)]
    pub password: bool,
    /// At a probe on the home network: how far the address check went ("same", "listed" or "unknown", from
    /// `home::Checked::name`); empty over USB or off the home network. Never kept.
    #[serde(skip)]
    pub home: String,
    /// How each system slot ("2", "3") was last seen: "booted", "installing", "done" or "failed"; the next boot is
    /// switched only to one that booted or whose last install was done.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub slots: std::collections::BTreeMap<String, String>,
    /// The tablet's board, as the dispatcher reads it ("reMarkable Chiappa"); empty before it said.
    #[serde(default)]
    pub board: String,
    /// The dispatcher's version on the tablet, as it said at the last check.
    #[serde(default)]
    pub dispatcher: u32,
    /// A link made before the tablet was paired: who made it. Its folder is `new-<id>` until the tablet pairs.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub owner: String,
    /// The account whose pairing code paired the tablet through this link, or that linked it again since; empty for a
    /// link paired before it was kept. See [`account_of`].
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub account: String,
    /// The pairing code Pair wrote on the tablet: the tablet that pairs with it is this link's.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub pair_code: String,
    /// The id the key on the tablet is tagged with (`rmfakecloud-link-<id>`), when it is not the folder's: a link made
    /// before pairing keeps its first id on the tablet.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub tag_id: String,
    /// The tags' ids of the links this one replaced on the same tablet: their keys' lines are taken off the tablet at
    /// the next check this link makes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub replaced: Vec<String>,
    /// The link keys on the tablet this server does not know, by their tags' ids, as the last check found them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub other_keys: Vec<String>,
    /// When Pair wrote the pairing code, whether the code is typed on the tablet (no xovi) and whether the tablet still
    /// held a device token: the page waits for the tablet with them while the code works.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub pair_at: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pair_typed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pair_token: Option<bool>,
    /// xovi-tripletap's version on the tablet, when its service is enabled; empty when it is not, or not known.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub tripletap: String,
    /// rmObsidian's menu entry and rmPaprika's app on the tablet: the version this server pins, "another version", or
    /// empty when it is not there or not known.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub obsidian: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub paprika: String,
    /// The tablet's software when its templates and its fonts were last fetched: when it runs another one since, they
    /// may have changed.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub templates_software: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub fonts_software: String,
    /// What the tablet's system was doing at the last check, as dispatcher 17 says it (`system_of`): its software,
    /// boot slots, a pending update, automatic updates, whether the mods run, and xovi's, qt-resource-rebuilder's,
    /// AppLoad's and Vellum's presence and versions. Nothing of it is changed by the link.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub system: std::collections::BTreeMap<String, String>,
    /// Each client's config.qml on the tablet at the last read (dispatcher 21): its address and its token's sha256;
    /// a client without one is left out. The tablet's token is never kept here.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub configs: std::collections::BTreeMap<String, ClientConfig>,
    /// Installs tried on software they were not tested on, by piece ("patches", "obsidian", "paprika"): the software
    /// and whether the interface ran with them.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub tries: std::collections::BTreeMap<String, Try>,
    /// What of each piece the link installs the tablet has, as its dispatcher said at the last check or action: the
    /// sha256 of the piece's main file, triple-tap's version, or "none" (`pieces::states` reads it).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub installed: std::collections::BTreeMap<String, String>,
    /// The sha256 of the cloud patches' token on the tablet, and the account it is for; empty when it has none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub cloud_token: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub cloud_uid: String,
    /// The software the tablet ran before a read found another one, while what an update undoes (the cloud patches and
    /// the cloud proxy, those it has) is not all set up again since; empty otherwise. The page offers the owner one press
    /// for it, never run by itself.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub software_from: String,
    /// Of those, what was set up again since the software changed: "patches", "proxy".
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub redone: std::collections::BTreeSet<String>,
    /// The slot the tablet was last read running from ("2" or "3"); empty before one was read.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub slot: String,
    /// The slot it ran from before a read found it in the other one, while what the other slot lacks (the cloud
    /// patches and the cloud proxy) is not all set up again since; empty otherwise. Kept as `software_from` is.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub slot_from: String,
}

impl LinkInfo {
    /// Seconds the pairing code Pair wrote still works; None when there is none, or it ran out.
    pub fn pairing_left(&self) -> Option<u64> {
        if self.pair_code.is_empty() {
            return None;
        }
        let at = chrono::DateTime::parse_from_rfc3339(&self.pair_at).ok()?;
        let gone = (chrono::Utc::now() - at.with_timezone(&chrono::Utc)).num_seconds().max(0) as u64;
        crate::state::CODE_VALIDITY.as_secs().checked_sub(gone).filter(|&left| left > 0)
    }
}

/// Whether two strings of the same kind are equal, in a time that depends only on their length.
fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0
}

/// Whether a link's id is one made before pairing.
pub fn unpaired(id: &str) -> bool {
    id.starts_with("new-")
}

/// The links, in `<data>/tablets/<device>/`: `id_ed25519` (0600), `id_ed25519.pub` and `link.json`, in a folder only
/// the server reads (0700).
pub struct Links {
    dir: PathBuf,
    /// Install anyway: off until its put-back is proven on a real tablet (the trial is built and tested on the
    /// harness). While it is off, what depends on the software is refused on software it was not tested on.
    pub anyway: bool,
    /// a backup or a restore running on a tablet, by device, for its page
    pub(crate) jobs: Mutex<std::collections::HashMap<String, backup::Job>>,
    /// the tablets an action runs on now, with what it is in a few words: one action at a time on each, a second one
    /// is refused, saying which one holds it
    busy: crate::sync::Mutex<std::collections::HashMap<String, String>>,
    /// what an action sends the tablet now, by device: the bytes sent so far and of how many, for its row
    sending: crate::sync::Mutex<std::collections::HashMap<String, (std::sync::Arc<std::sync::atomic::AtomicU64>, u64)>>,
    /// the OS image downloads running, by device: their file and how to stop them; one at a time on each
    pub(crate) downloads: Mutex<std::collections::HashMap<String, (PathBuf, tokio::task::AbortHandle)>>,
    /// The free space tests pretend the data disk has, one reading after another; the last stays.
    #[cfg(test)]
    pub fake_free: crate::sync::Mutex<Vec<u64>>,
}

/// A tablet held for one action; let go when it is dropped, whatever way the action ends.
pub(crate) struct Held<'a> {
    links: &'a Links,
    device: String,
}

impl Drop for Held<'_> {
    fn drop(&mut self) {
        self.links.give_back(&self.device);
    }
}

/// A read of the tablet within `limit`, or an error the page shows, with a line in the log saying which read it was.
pub(crate) async fn read_within<T>(device: &str, what: &str, limit: Duration, read: impl std::future::Future<Output = Result<T, LinkError>>) -> Result<T, LinkError> {
    match tokio::time::timeout(limit, read).await {
        Ok(r) => r,
        Err(_) => {
            tracing::warn!(target: "audit", "tablet link: {what} of device {device} did not end within {} s: let go", limit.as_secs());
            Err(LinkError::Failed(format!("the tablet did not answer within {} seconds", limit.as_secs())))
        }
    }
}

/// The account a link belongs to: the one that paired its tablet through it or linked it last, else, for a link kept
/// from before, the account its patches were installed for, else the one that made it while the tablet was not paired
/// yet; none when none of these is known. This is the one answer to whose tablet a link is.
pub fn account_of(info: &LinkInfo) -> Option<&str> {
    [&info.account, &info.cloud_uid, &info.owner].into_iter().map(String::as_str).find(|a| !a.is_empty())
}

/// The account of a link made again over an old one: the account that makes it, or the old link's when none is said.
fn relinked_account(old: &LinkInfo, uid: &str) -> String {
    if uid.is_empty() { old.account.clone() } else { uid.to_string() }
}

/// A device id as a folder name: letters, digits and dashes only.
pub fn valid_device(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

fn tag(device: &str) -> String {
    format!("rmfakecloud-link-{device}")
}

#[cfg(unix)]
fn restrict(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode));
}
#[cfg(not(unix))]
fn restrict(_: &Path, _: u32) {}

impl Links {
    pub fn new(data_dir: &Path) -> Links {
        Links {
            dir: data_dir.join("tablets"),
            anyway: false,
            jobs: Mutex::default(),
            busy: crate::sync::Mutex::new(std::collections::HashMap::new()),
            sending: crate::sync::Mutex::new(std::collections::HashMap::new()),
            downloads: Mutex::default(),
            #[cfg(test)]
            fake_free: crate::sync::Mutex::new(Vec::new()),
        }
    }

    /// Holds the tablet for one action, or refuses at once when another runs on it.
    pub(crate) fn hold(&self, device: &str) -> Result<Held<'_>, LinkError> {
        self.hold_as(device, "another action")
    }

    /// Holds the tablet for `what` ("a backup", "a read of the tablet"), or refuses at once, saying what holds it.
    pub(crate) fn hold_as(&self, device: &str, what: &str) -> Result<Held<'_>, LinkError> {
        self.take(device, what)?;
        Ok(Held { links: self, device: device.to_string() })
    }

    /// The tablet taken for `what`, to be given back with [`Links::give_back`]; refused, saying what holds it.
    pub(crate) fn take(&self, device: &str, what: &str) -> Result<(), LinkError> {
        let mut busy = self.busy.lock();
        if let Some(holder) = busy.get(device) {
            return Err(LinkError::HeldBy(holder.clone()));
        }
        busy.insert(device.to_string(), what.to_string());
        Ok(())
    }

    pub(crate) fn give_back(&self, device: &str) {
        self.busy.lock().remove(device);
    }

    /// What an action sends the tablet now: the bytes sent and of how many; none when it sends nothing.
    pub fn sent(&self, device: &str) -> Option<(u64, u64)> {
        self.sending.lock().get(device).map(|(n, of)| (n.load(std::sync::atomic::Ordering::Relaxed), *of))
    }

    /// What holds the tablet now, in a few words; none when nothing does.
    pub fn holder(&self, device: &str) -> Option<String> {
        self.busy.lock().get(device).cloned()
    }

    /// Waits up to [`PRESS_WAITS`] for a read of the tablet to end, for a press that takes the tablet by itself.
    pub(crate) async fn reads_done(&self, device: &str) {
        let until = tokio::time::Instant::now() + PRESS_WAITS;
        while self.holder(device).is_some_and(|h| h.starts_with(READ)) && tokio::time::Instant::now() < until {
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    }

    /// A press waits a little for a read of the tablet to end ([`READ`] holds), rather than being refused because of
    /// one: up to [`PRESS_WAITS`]. Another action is said at once.
    pub(crate) async fn hold_after_reads(&self, device: &str, what: &str) -> Result<Held<'_>, LinkError> {
        let until = tokio::time::Instant::now() + PRESS_WAITS;
        loop {
            match self.hold_as(device, what) {
                Err(LinkError::HeldBy(h)) if h.starts_with(READ) && tokio::time::Instant::now() < until => {
                    tokio::time::sleep(Duration::from_millis(250)).await;
                }
                other => return other,
            }
        }
    }

    fn folder(&self, device: &str) -> PathBuf {
        self.dir.join(device)
    }

    /// The link record of `device`; none when there is none, or when it cannot be read ([`crate::kept`] logs that,
    /// and keeps a record whose words do not parse aside, where health lists it).
    pub fn info(&self, device: &str) -> Option<LinkInfo> {
        crate::kept::load(&self.folder(device).join("link.json")).ok().flatten()
    }

    pub(crate) fn save(&self, device: &str, info: &LinkInfo) -> Result<(), LinkError> {
        crate::kept::save(&self.folder(device).join("link.json"), info).map_err(|e| LinkError::Failed(format!("cannot keep the link: {e}")))
    }

    /// A link for a tablet that is not paired yet, made by `owner`: its id, `new-` and 12 hex digits.
    pub fn create(&self, owner: &str) -> Result<String, LinkError> {
        let mut bytes = [0u8; 6];
        rand::RngCore::fill_bytes(&mut rand::rngs::OsRng, &mut bytes);
        let id = format!("new-{}", bytes.iter().map(|b| format!("{b:02x}")).collect::<String>());
        std::fs::create_dir_all(self.folder(&id)).map_err(|e| LinkError::Failed(e.to_string()))?;
        restrict(&self.dir, 0o700);
        restrict(&self.folder(&id), 0o700);
        let info = LinkInfo { owner: owner.to_string(), tag_id: id.clone(), ..LinkInfo::default() };
        self.save(&id, &info)?;
        Ok(id)
    }

    /// How long ago the link was last changed here.
    pub fn age(&self, device: &str) -> Option<std::time::Duration> {
        std::fs::metadata(self.folder(device).join("link.json")).ok()?.modified().ok()?.elapsed().ok()
    }

    /// The link's own files of a tablet removed: its key, its record, its transfers. The tablet's backups stay, as
    /// the files someone needs most once a tablet is wiped, replaced or linked again; only Delete removes one.
    pub(crate) fn clear_link(&self, device: &str) -> std::io::Result<()> {
        let folder = self.folder(device);
        let entries = match std::fs::read_dir(&folder) {
            Ok(d) => d,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e),
        };
        for e in entries {
            let e = e?;
            if e.file_name() == "backups" {
                continue;
            }
            if e.file_type()?.is_dir() {
                std::fs::remove_dir_all(e.path())?;
            } else {
                std::fs::remove_file(e.path())?;
            }
        }
        // a folder with no backups goes too
        let _ = std::fs::remove_dir(folder.join("backups"));
        let _ = std::fs::remove_dir(&folder);
        Ok(())
    }

    /// Forgets a link here, without reaching the tablet, with its timeline.
    pub fn forget(&self, device: &str) {
        let _ = std::fs::remove_dir_all(self.folder(device));
        let _ = std::fs::remove_file(self.timeline_file(device));
    }

    /// The link of tablet `device` when it is account `uid`'s, or none. A device id is the tablet's own word at
    /// pairing and the links are kept by it for every account, so a link with that id is not by itself this account's:
    /// only the account it belongs to ([`account_of`]) is.
    pub fn link_of(&self, device: &str, uid: &str) -> Option<LinkInfo> {
        self.info(device).filter(|i| !uid.is_empty() && account_of(i) == Some(uid))
    }

    /// The id the key on the tablet is tagged with.
    pub fn tag_id(&self, device: &str) -> String {
        self.info(device).map(|i| i.tag_id).filter(|t| !t.is_empty()).unwrap_or_else(|| device.to_string())
    }

    /// A tablet paired with `code`: the link Pair wrote that code with becomes the link of `device`. False when no link
    /// waits for this code, or `device` already has one.
    pub fn paired(&self, code: &str, device: &str, account: &str) -> bool {
        if code.is_empty() || !valid_device(device) || unpaired(device) {
            return false;
        }
        let Some((id, mut info)) = self.all().into_iter().find(|(id, i)| unpaired(id) && i.pair_code == code) else { return false };
        // a tablet linked before, added again: the new link replaces the old one, whose key's line on the tablet the
        // new link takes off at its next check (its private half is gone here, so it works for no one meanwhile); the
        // tablet's backups stay
        if self.folder(device).exists() {
            if let Some(old) = self.info(device) {
                let old_tag = self.tag_id(device);
                for t in old.replaced.into_iter().chain([old_tag]) {
                    if t != info.tag_id && !info.replaced.contains(&t) {
                        info.replaced.push(t);
                    }
                }
            }
            if self.clear_link(device).is_err() {
                return false;
            }
            tracing::info!(target: "audit", "the tablet link of {device} is replaced by {id}");
        }
        info.pair_code.clear();
        info.pair_at.clear();
        info.pair_token = None;
        info.pair_typed = false;
        info.account = account.to_string();
        info.owner.clear();
        if !self.folder(device).exists() {
            if std::fs::rename(self.folder(&id), self.folder(device)).is_err() {
                return false;
            }
        } else {
            // the folder kept for the tablet's backups takes the new link's files
            let moved = std::fs::read_dir(self.folder(&id)).and_then(|d| d.into_iter().try_for_each(|e| e.and_then(|e| std::fs::rename(e.path(), self.folder(device).join(e.file_name())))));
            if moved.is_err() {
                return false;
            }
            let _ = std::fs::remove_dir(self.folder(&id));
        }
        if self.save(device, &info).is_err() {
            return false;
        }
        tracing::info!(target: "audit", "the tablet link {id} is the link of the paired device now");
        true
    }

    /// Every link kept, by device.
    pub fn all(&self) -> Vec<(String, LinkInfo)> {
        let mut out: Vec<_> = std::fs::read_dir(&self.dir)
            .map(|r| r.flatten().filter_map(|e| e.file_name().into_string().ok()).collect::<Vec<_>>())
            .unwrap_or_default()
            .into_iter()
            .filter(|d| valid_device(d))
            .filter_map(|d| self.info(&d).map(|i| (d, i)))
            .collect();
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out
    }

    /// This server's key for the tablet, made the first time.
    fn key(&self, device: &str) -> Result<PrivateKey, LinkError> {
        let folder = self.folder(device);
        let path = folder.join("id_ed25519");
        if let Ok(pem) = std::fs::read_to_string(&path) {
            return PrivateKey::from_openssh(pem).map_err(|e| LinkError::Failed(format!("this server's key for the tablet is unreadable: {e}")));
        }
        std::fs::create_dir_all(&folder).map_err(|e| LinkError::Failed(e.to_string()))?;
        restrict(&self.dir, 0o700);
        restrict(&folder, 0o700);
        let mut seed = Zeroizing::new([0u8; 32]);
        rand::RngCore::fill_bytes(&mut rand::rngs::OsRng, seed.as_mut());
        let pair = russh::keys::ssh_key::private::Ed25519Keypair::from_seed(&seed);
        let mut key = PrivateKey::from(pair);
        key.set_comment(tag(device));
        let pem = key.to_openssh(russh::keys::ssh_key::LineEnding::LF).map_err(|e| LinkError::Failed(e.to_string()))?;
        crate::storage::write_atomic(&path, pem.as_bytes()).map_err(|e| LinkError::Failed(e.to_string()))?;
        restrict(&path, 0o600);
        let public = key.public_key().to_openssh().map_err(|e| LinkError::Failed(e.to_string()))?;
        crate::storage::write_atomic(&folder.join("id_ed25519.pub"), format!("{public}\n").as_bytes()).map_err(|e| LinkError::Failed(e.to_string()))?;
        Ok(key)
    }

    /// The line linking puts in the tablet's `authorized_keys`: the key, limited to the dispatcher.
    pub fn key_line(&self, device: &str) -> Result<String, LinkError> {
        let key = self.key(device)?;
        let public = key.public_key().to_openssh().map_err(|e| LinkError::Failed(e.to_string()))?;
        Ok(key_line(&self.tag_id(device), &public))
    }

    /// First contact: connects without a pin, keeps the tablet's host key to be pinned and makes this server's key.
    /// Nothing is written on the tablet.
    #[cfg(test)]
    pub async fn probe(&self, device: &str, address: &str) -> Result<LinkInfo, LinkError> {
        self.probe_by(device, address, "").await
    }

    /// [`Links::probe`] made by an account: the link it makes is that account's.
    pub async fn probe_by(&self, device: &str, address: &str, uid: &str) -> Result<LinkInfo, LinkError> {
        let _held = self.hold(device)?;
        // the tablet's SSH port only, so the form cannot time other ports
        let (host, port) = parse_address(address)?;
        if port != 22 && !(cfg!(test) && host.starts_with("127.")) {
            return Err(LinkError::Refused("the tablet's SSH port is 22: type its address without another port".into()));
        }
        // a typed address is judged before anything is sent; a name only once it is looked up, below
        if let Ok(ip) = host.parse::<IpAddr>() {
            if tailscale(ip) {
                return Err(LinkError::Tailscale);
            }
            if !private(ip) {
                return Err(LinkError::NotPrivate);
            }
            // the tests' stand-in tablets listen on the loopback address
            if (ip.is_loopback() || ip.is_unspecified()) && !cfg!(test) {
                return Err(LinkError::Refused("that is this server's own address: type the tablet's address".into()));
            }
        }
        // a failed lookup, a closed port, silence, another device's SSH and a tablet that answers are all answered after
        // one fixed wait: the form says nothing by its time about what is on the network
        let old = self.info(device).unwrap_or_default();
        let pin = if old.linked && !old.host_key.is_empty() { Some(Self::pinned(&old)?) } else { None };
        let began = tokio::time::Instant::now();
        let reached = tokio::time::timeout(PROBE_WAIT, first_contact(address, pin.as_ref())).await.unwrap_or(Err(LinkError::NoTablet));
        tokio::time::sleep_until(began + PROBE_WAIT).await;
        let (host_key, password, home) = reached?;
        self.key(device)?;
        // a linked tablet stays linked: its pinned key answering changes only its address, and another one is not
        // taken (Forget this tablet first, on purpose)
        if pin.is_some() {
            let mut info = old;
            info.address = address.trim().to_string();
            self.save(device, &info)?;
            info.password = password;
            info.home = home;
            return Ok(info);
        }
        // off the home network no key was read: the command's secret proves the tablet at its first answer. A key a
        // Connect on the home network kept a few minutes ago stays, with its secret: the proof is then checked
        // against it
        let window = !old.host_key.is_empty() && self.age(device).is_some_and(|a| a < CANDIDATE_KEPT);
        if host_key.is_none() && window {
            let mut info = old;
            info.address = address.trim().to_string();
            self.save(device, &info)?;
            return Ok(info);
        }
        let host_key = host_key.unwrap_or_default();
        // a tablet not linked yet keeps the key its first Connect saw for a while: another key answering then is said,
        // with both fingerprints, and replaces nothing
        let same = old.host_key.split_whitespace().take(2).eq(host_key.split_whitespace().take(2));
        if window && !host_key.is_empty() && !same {
            tracing::info!(target: "audit", "tablet link: device {device}: a new Connect answered with another host key than the first");
            return Err(LinkError::CandidateChanged { first: fingerprint(&old.host_key), now: fingerprint(&host_key) });
        }
        // a link made before pairing keeps who made it and its tag; the key that answered is only a candidate until
        // the tablet proves it with the paste command's secret, or the root password is given over USB or at home
        let mut secret = [0u8; 32];
        rand::RngCore::fill_bytes(&mut rand::rngs::OsRng, &mut secret);
        let proof = secret.iter().map(|b| format!("{b:02x}")).collect();
        let mut info = LinkInfo { address: address.trim().to_string(), host_key, account: relinked_account(&old, uid), owner: old.owner, tag_id: old.tag_id, proof, ..LinkInfo::default() };
        self.save(device, &info)?;
        info.password = password;
        info.home = home;
        Ok(info)
    }

    /// Links over Tailscale with no password: Tailscale SSH lets this server in as root when the tailnet's SSH rules
    /// allow it (none auth), the dispatcher and the key are written as linking writes them, and the link's own SSH
    /// port on the tailnet (2222) is started; its host key is pinned there, over the tailnet, which only that node
    /// answers, and every later connection uses the key alone.
    #[cfg(test)]
    pub async fn link_tailscale(&self, device: &str, address: &str) -> Result<LinkInfo, LinkError> {
        self.link_tailscale_by(device, address, "", &|_| {}, &|| Ok(())).await
    }

    /// [`Links::link_tailscale`] made by an account: the link it makes is that account's.
    /// `seen` gets Tailscale's approval link as soon as Tailscale asks for one; the link then waits for the approval.
    /// `still` is asked once the login is let in, before anything is read or written: the approval may come minutes
    /// after the press, so the tablet may no longer be the account's, or the account no longer an administrator.
    pub async fn link_tailscale_by(&self, device: &str, address: &str, uid: &str, seen: &(dyn Fn(String) + Send + Sync), still: &(dyn Fn() -> Result<(), String> + Send + Sync)) -> Result<LinkInfo, LinkError> {
        let (host, port) = parse_address(address)?;
        // the tests' stand-ins answer on ports of their own
        if port != 22 && !cfg!(test) {
            return Err(LinkError::Refused("type the tablet's Tailscale name or address, without a port".into()));
        }
        // the name is the owner's own input: one that does not resolve here is said as such, apart from nothing answering
        let found: Vec<SocketAddr> = match tokio::time::timeout(CONNECT, tokio::net::lookup_host((host.as_str(), port))).await {
            Ok(Ok(found)) => found.collect(),
            _ => Vec::new(),
        };
        if found.is_empty() {
            return Err(LinkError::Refused(not_resolved(&host)));
        }
        // a name stands for the node's 100.x address and, often, its Tailscale IPv6 one: the 100.x address is used
        let found: Vec<SocketAddr> = found.into_iter().filter(|a| !tailscale_v6(a.ip())).collect();
        if found.is_empty() || !found.iter().all(|a| tailscale(a.ip()) || cfg!(test) && a.ip().is_loopback()) {
            return Err(LinkError::Refused(NOT_TAILSCALE.into()));
        }
        // 100.64.0.0/10 is also a carrier's shared address space: a node there is taken from a server on a tailnet
        // itself, by a full MagicDNS name typed, or when the tailnet's own resolver names the address the name or the
        // typed address came to; a short name any DNS turns into such an address is not enough
        let ip = found[0].ip();
        if !(cfg!(test) && ip.is_loopback()) && !address_taken(&host, ip, tailnet::RESOLVER).await {
            tracing::info!(target: "audit", "tablet link: device {device}: {ip} is not named by the tailnet's resolver");
            return Err(LinkError::Refused(TYPE_THE_NAME.into()));
        }
        address_tries_left(found[0].ip())?;
        let _held = self.hold(device)?;
        // a linked tablet's record is never replaced here: Link again, or Unlink first
        if self.info(device).is_some_and(|i| i.linked) {
            return Err(LinkError::Refused("this tablet is linked already: choose Link again".into()));
        }
        let line = self.key_line(device)?;
        let tag_id = self.tag_id(device);
        let mut conn = Conn::open_as(found[0], None, TAILSCALE_SSH).await.map_err(|e| match e {
            LinkError::Unreachable | LinkError::NotDropbear(_) => LinkError::NoTablet,
            e => e,
        })?;
        let ran = async {
            conn.none(seen).await?;
            still().map_err(LinkError::Refused)?;
            // read-only, before anything is written as root: the node is a reMarkable
            let looked = conn.run(NODE_CHECK, b"").await?;
            if !remarkable_node(&looked.stdout) {
                tracing::info!(target: "audit", "tablet link: device {device}: the Tailscale node is not a reMarkable; nothing written");
                return Err(LinkError::Refused("that Tailscale node is not a reMarkable, so nothing was written".into()));
            }
            for (command, input) in install_commands(&tag_id, &line) {
                let out = conn.run(&command, input.as_bytes()).await?;
                if out.code != Some(0) {
                    return Err(LinkError::Failed(format!("the tablet could not write the link's files: {}", out.stderr.trim())));
                }
            }
            // the link's own port on the tailnet, by the dispatcher just written
            conn.run(&format!("SSH_ORIGINAL_COMMAND='tailnet-ssh on' {DISPATCHER_PATH} {}", tag(&tag_id)), b"").await
        }
        .await;
        conn.close().await;
        let out = ran?;
        // the link's port on the very address Tailscale SSH answered at, not one the answer names
        let own = tailnet::state_of(&out.stdout).map(|(_, _, a)| a).filter(|a| a.rsplit_once(':').is_some_and(|(ip, _)| ip.parse::<IpAddr>().is_ok_and(|ip| ip == found[0].ip())));
        let started = async {
            let own = own.ok_or(LinkError::Unreachable)?;
            let c = Conn::open(resolve(&own).await?, None).await?;
            let key = c.host_key.to_openssh().map_err(|e| LinkError::Failed(e.to_string()));
            c.close().await;
            Ok::<_, LinkError>((own, key?))
        }
        .await;
        let Ok((own, host_key)) = started else {
            return Err(LinkError::Refused("the tablet's SSH did not start on Tailscale: it needs xovi and developer mode".into()));
        };
        let old = self.info(device).unwrap_or_default();
        let info = LinkInfo { address: own.clone(), tailnet: own, host_key, account: relinked_account(&old, uid), owner: old.owner, tag_id: old.tag_id, proven: true, ..LinkInfo::default() };
        self.save(device, &info)?;
        tracing::info!(target: "audit", "tablet link: device {device}: linked over Tailscale SSH, no password");
        self.check_held(device).await
    }

    /// A connection to a linked tablet, its host key checked against the pinned one: at its address, or, when that
    /// does not answer, at its tailnet address, where the link has its own SSH port.
    pub(crate) async fn reach(info: &LinkInfo) -> Result<Conn, LinkError> {
        let pin = Self::pinned(info)?;
        let lan = async { Conn::open(resolve(&info.address).await?, Some(&pin)).await }.await;
        match lan {
            Err(LinkError::Unreachable) if !info.tailnet.is_empty() => Conn::open(resolve(&info.tailnet).await?, Some(&pin)).await,
            other => other,
        }
    }

    fn pinned(info: &LinkInfo) -> Result<PublicKey, LinkError> {
        PublicKey::from_openssh(&info.host_key).map_err(|e| LinkError::Failed(format!("the pinned host key is unreadable: {e}")))
    }

    /// Links with the root password: puts the dispatcher and the key on the tablet, then checks the link with the
    /// key alone. The password is used for this one connection, only over this server's USB network or the home
    /// network it shares with the tablet (see [`home_network`]), and only to the host key the probe saw, from an SSH
    /// server that says it is Dropbear, as the tablet's is.
    pub async fn link(&self, device: &str, password: Secret, confirmed: &str) -> Result<LinkInfo, LinkError> {
        let line = self.key_line(device)?;
        let _held = self.hold(device)?;
        let mut info = self.info(device).ok_or(LinkError::NotLinked)?;
        // the password goes only with the key the page read at this address, before anything is sent
        if !key_confirmed(&info, confirmed) {
            return Err(LinkError::Refused("the tablet's key was not read first: choose Link again".into()));
        }
        {
            let plan = link_plan();
            plan.check().map_err(LinkError::Refused)?;
            // what answers is not passed on before the password: its identification and errors are one answer
            let mut conn = Self::reach(&info).await.map_err(|e| match e {
                LinkError::NotDropbear(_) | LinkError::Failed(_) => LinkError::NoTablet,
                e => e,
            })?;
            // the address's tries, however it was typed
            if let Err(e) = address_tries_left(conn.peer.ip()) {
                conn.close().await;
                return Err(e);
            }
            // the network rule before anything is asked: off the home network nothing tells what answered
            if !conn.password_here() {
                conn.close().await;
                return Err(LinkError::Refused(PASSWORD_NOT_HERE.into()));
            }
            // nothing secret first: root's login methods, asked with "none"
            if let Err(e) = conn.looks_like_a_remarkable().await {
                conn.close().await;
                return Err(e);
            }
            let authed = conn.password(&password).await;
            drop(password);
            authed?;
            // the password proved the tablet: the command's secret is not needed any more
            info.proven = true;
            info.proof.clear();
            self.save(device, &info)?;
            // any software: the link's own files depend on none
            for (command, input) in install_commands(&self.tag_id(device), &line) {
                let out = conn.run(&command, input.as_bytes()).await?;
                if out.code != Some(0) {
                    conn.close().await;
                    return Err(LinkError::Failed(format!("the tablet could not write the link's files: {}", out.stderr.trim())));
                }
            }
            conn.close().await;
        }
        self.check_held(device).await
    }

    /// Link again, with the link's own key and the pinned host key: a tablet that still takes the key gets this
    /// server's dispatcher over it (from dispatcher 45), with no password. An older dispatcher that cannot take one is
    /// Outdated: the command links it once. A key refused or a host key that changed is said as it is.
    pub async fn relink(&self, device: &str) -> Result<LinkInfo, LinkError> {
        let info = self.info(device).filter(|i| i.linked && !i.host_key.is_empty()).ok_or(LinkError::NotLinked)?;
        let key = self.key(device)?;
        let _held = self.hold(device)?;
        {
            let mut conn = Self::reach(&info).await?;
            conn.key(&key).await?;
            let dispatcher = match status(&mut conn).await {
                Ok((_, d, _)) => d,
                Err(e) => {
                    conn.close().await;
                    return Err(e);
                }
            };
            if dispatcher < CURRENT_DISPATCHER {
                if dispatcher < DISPATCHER_PUT {
                    conn.close().await;
                    return Err(LinkError::Outdated);
                }
                let sum = proxy::sha256(DISPATCHER.as_bytes());
                let out = conn.run(&format!("dispatcher-put {sum}"), DISPATCHER.as_bytes()).await;
                conn.close().await;
                let out = out?;
                if out.code != Some(0) {
                    return Err(LinkError::Failed(format!("the tablet did not take the new dispatcher: {}", out.stderr.trim())));
                }
                tracing::info!(target: "audit", "tablet link: device {device}: dispatcher {dispatcher} replaced over the link's key");
            } else {
                conn.close().await;
            }
        }
        self.check_held(device).await
    }

    /// A tablet not proven yet, at the first Check after the command: counted against the tries of its address,
    /// answered after the same fixed wait as Connect, and every failure is one answer, so a Check says no more about
    /// the network than a Connect does.
    async fn first_answer(&self, device: &str, info: &mut LinkInfo, key: &PrivateKey) -> Result<Conn, LinkError> {
        let began = tokio::time::Instant::now();
        let tried = tokio::time::timeout(PROBE_WAIT, self.prove(device, info, key)).await.unwrap_or(Err(LinkError::NoTablet));
        tokio::time::sleep_until(began + PROBE_WAIT).await;
        tried.map_err(|e| match e {
            LinkError::Refused(w) if w.starts_with("too many tries") => LinkError::Refused(w),
            _ => LinkError::Refused(NOT_PROVEN.into()),
        })
    }

    /// The tablet that answers gives back the sha256 of the secret the paste command left: then, and only then, the
    /// key it answered with is trusted. Without a secret to prove nothing is connected to; a wrong answer pins nothing
    /// and forgets the secret.
    async fn prove(&self, device: &str, info: &mut LinkInfo, key: &PrivateKey) -> Result<Conn, LinkError> {
        if info.proof.is_empty() {
            return Err(LinkError::NoTablet);
        }
        let addr = resolve(&info.address).await?;
        address_tries_left(addr.ip())?;
        // a Connect on the home network kept the key that answered; off it, none, and the proof decides
        let pin = if info.host_key.is_empty() { None } else { Some(Self::pinned(info)?) };
        let mut conn = Conn::open(addr, pin.as_ref()).await?;
        if let Err(e) = conn.key(key).await {
            conn.close().await;
            return Err(e);
        }
        let said = conn.run("proof", b"").await;
        let want = format!("homecloud-link proof {}", proxy::sha256(format!("{}\n", info.proof).as_bytes()));
        if !said.as_ref().is_ok_and(|o| o.code == Some(0) && o.stdout.trim() == want) {
            conn.close().await;
            info.host_key.clear();
            info.proof.clear();
            self.save(device, info)?;
            tracing::info!(target: "audit", "tablet link: device {device}: the first answer did not prove the tablet; nothing pinned");
            return Err(LinkError::Refused(NOT_PROVEN.into()));
        }
        info.proven = true;
        info.proof.clear();
        if info.host_key.is_empty() {
            info.host_key = conn.host_key.to_openssh().map_err(|e| LinkError::Failed(e.to_string()))?;
        }
        Ok(conn)
    }

    /// Checks the link with the key alone: the dispatcher answers, and the key runs nothing else.
    pub async fn check(&self, device: &str) -> Result<LinkInfo, LinkError> {
        let _held = self.hold_as(device, "a read of the tablet")?;
        read_within(device, "check", CHECK_LIMIT, self.check_held(device)).await
    }

    async fn check_held(&self, device: &str) -> Result<LinkInfo, LinkError> {
        let mut info = self.info(device).ok_or(LinkError::NotLinked)?;
        let key = self.key(device)?;
        // a key not proven yet is proven first, before anything else is asked or sent
        let mut conn = if !info.linked && !info.proven {
            self.first_answer(device, &mut info, &key).await?
        } else {
            let mut conn = Self::reach(&info).await?;
            conn.key(&key).await?;
            conn
        };
        let (version, dispatcher, board) = match status(&mut conn).await {
            Ok(v) => v,
            Err(e) => {
                conn.close().await;
                return Err(e);
            }
        };
        // triple-tap's version, from a dispatcher that can say
        let tripletap = if dispatcher >= Action::InstallTripletap.needs() { tripletap_version(&mut conn).await } else { None };
        // masks a killed run left behind are cleared by any call of dispatcher 14; noted when it happened
        if dispatcher >= 14 && conn.run("guard", b"").await.is_ok_and(|o| o.stdout.trim() == "homecloud-link guard cleared") {
            tracing::info!(target: "audit", "tablet link: device {device}: masks a killed run left behind were cleared");
        }
        // the integrations' clients, from a dispatcher that can say
        let said = if dispatcher >= 14 { conn.run("clients", b"").await.ok().map(|o| o.stdout) } else { None };
        let clients = said.as_deref().and_then(clients::installed);
        // what of each piece is installed: dispatcher 16 says it at once, an older one in parts
        let installed = if dispatcher >= PIECES_DISPATCHER {
            pieces(&mut conn).await.ok()
        } else {
            let installer = conn.run("installed", b"").await.ok().map(|o| o.stdout);
            Some(pieces::from_older(tripletap.as_deref(), said.as_deref(), installer.as_deref()))
        };
        // what the system is doing, read only, from a dispatcher that can say
        let system = if dispatcher >= SYSTEM_DISPATCHER { conn.run("system", b"").await.ok().and_then(|o| system_of(&o.stdout)) } else { None };
        // what each client's config.qml holds, to check its token against this server's
        let configs = if dispatcher >= CONFIGS_DISPATCHER { read_configs(&mut conn).await } else { None };
        // the slot it runs from, read only, from a dispatcher that can say: a restart into the other slot is seen
        let slot = if dispatcher >= os::OS_DISPATCHER { conn.run("os-state", b"").await.ok().and_then(|o| os::running_slot(&o.stdout)) } else { None };
        let other = conn.run("echo not-an-action", b"").await?;
        if other.code == Some(0) || other.stdout.contains("not-an-action") {
            conn.close().await;
            return Err(LinkError::NotForced);
        }
        // the other link keys on the tablet: the replaced links' go, the ones this server does not know are said
        if dispatcher >= LINK_KEYS_DISPATCHER {
            self.tend_keys(device, &mut conn, &mut info).await;
        }
        conn.close().await;
        if !info.linked {
            info.linked = true;
            info.linked_at = crate::util::now_rfc3339nano();
            self.note(device, timeline::Event::new("link", "Linked to this server", "You linked it; the server reaches it over SSH with its own key.", "ok"));
        }
        self.note_software(device, &info.version, &version);
        software_changed(&mut info, &version);
        if let Some(slot) = slot {
            slot_changed(&mut info, &slot.to_string());
        }
        info.version = version;
        info.dispatcher = dispatcher;
        if let Some(t) = tripletap {
            info.tripletap = t;
        }
        if let Some((obsidian, paprika)) = clients {
            info.obsidian = obsidian;
            info.paprika = paprika;
        }
        if let Some(i) = installed {
            info.installed = i;
        }
        if let Some(s) = system {
            info.system = s;
        }
        if let Some(c) = configs {
            info.configs = c;
        }
        if !board.is_empty() {
            info.board = board;
        }
        self.save(device, &info)?;
        Ok(info)
    }

    /// The other link keys on the tablet, over an open connection of this link's: the lines of the links this one
    /// replaced are taken off, and the rest that no link here has are kept in `other_keys` for the page to say.
    /// Nothing fails the check: a read or a removal that does not work is tried again at the next one.
    async fn tend_keys(&self, device: &str, conn: &mut Conn, info: &mut LinkInfo) {
        let Some(mut on) = link_keys(conn).await else { return };
        // the dispatcher takes at most 16 at a time, and the tablet names at most 16: what is left goes at a later check
        let mine: Vec<String> = info.replaced.iter().filter(|t| on.contains(t)).cloned().collect();
        let mut gone: Vec<String> = Vec::new();
        for part in mine.chunks(16) {
            let ids = part.join(",");
            match conn.run(&format!("link-keys-drop {ids}"), b"").await {
                Ok(o) if o.code == Some(0) && o.stdout.trim().starts_with("homecloud-link link-keys-drop ") => {
                    tracing::info!(target: "audit", "tablet link: device {device}: the keys of the links it replaced were taken off the tablet: {ids}");
                    gone.extend(part.iter().cloned());
                }
                _ => {
                    tracing::info!(target: "audit", "tablet link: device {device}: the keys of the links it replaced could not be taken off yet");
                    break;
                }
            }
        }
        on.retain(|t| !gone.contains(t));
        // a replaced tag the tablet did not name stays only while the tablet may hold more than it names
        let full = on.len() + gone.len() >= 16;
        info.replaced.retain(|t| !gone.contains(t) && (full || on.contains(t)));
        let known: Vec<String> = self.all().into_iter().map(|(id, i)| if i.tag_id.is_empty() { id } else { i.tag_id }).collect();
        on.retain(|t| !known.contains(t) && !info.replaced.contains(t));
        if on != info.other_keys && !on.is_empty() {
            tracing::info!(target: "audit", "tablet link: device {device}: the tablet holds link keys this server does not know: {}", on.join(","));
        }
        info.other_keys = on;
    }

    /// Takes the link keys this server does not know off the tablet: those the tablet names now, not a list the page
    /// sent. Its own key and every line that is not a link key's stay. The number taken off.
    pub async fn drop_other_keys(&self, device: &str) -> Result<usize, LinkError> {
        let _held = self.hold(device)?;
        let mut info = self.info(device).ok_or(LinkError::NotLinked)?;
        if !info.linked {
            return Err(LinkError::NotLinked);
        }
        if info.dispatcher < LINK_KEYS_DISPATCHER {
            return Err(LinkError::Outdated);
        }
        let key = self.key(device)?;
        let mut conn = Self::reach(&info).await?;
        conn.key(&key).await?;
        let Some(on) = link_keys(&mut conn).await else {
            conn.close().await;
            return Err(LinkError::Failed("the tablet did not name its link keys".into()));
        };
        let known: Vec<String> = self.all().into_iter().map(|(id, i)| if i.tag_id.is_empty() { id } else { i.tag_id }).collect();
        let unknown: Vec<String> = on.into_iter().filter(|t| !known.contains(t)).collect();
        let mut gone = 0;
        for part in unknown.chunks(16) {
            let o = conn.run(&format!("link-keys-drop {}", part.join(",")), b"").await;
            let said = o.as_ref().ok().filter(|o| o.code == Some(0)).and_then(|o| o.stdout.trim().strip_prefix("homecloud-link link-keys-drop ").and_then(|n| n.parse::<usize>().ok()));
            let Some(n) = said else {
                conn.close().await;
                return Err(LinkError::Failed(o.map(|o| said_err(&o)).unwrap_or_else(|e| e.to_string())));
            };
            gone += n;
        }
        if !unknown.is_empty() {
            tracing::info!(target: "audit", "tablet link: device {device}: link keys this server does not know were taken off the tablet: {}", unknown.join(","));
        }
        conn.close().await;
        info.other_keys.clear();
        self.save(device, &info)?;
        Ok(gone)
    }

    /// One Vellum action on a linked tablet, under the tablet's hold (Busy while another action runs). `action` is
    /// one of "vellum-state", "vellum-add", "vellum-del", "vellum-upgrade"; `arg` is a package name
    /// (`^[A-Za-z0-9][A-Za-z0-9._+-]*$`, at most 64 bytes), "all" for vellum-upgrade only, or "" for vellum-state.
    /// Anything else is Refused before a connection is made. The dispatcher's output comes back as it is; its last
    /// line says Vellum's exit code (`code=`) and whether the interface runs (`ui=`).
    pub async fn vellum(&self, device: &str, action: &str, arg: &str) -> Result<Output, LinkError> {
        self.vellum_planned(device, action, arg, "").await
    }

    /// [`Links::vellum`] with the version the server planned for vellum-add or vellum-upgrade of one package (from
    /// dispatcher 61): another version installed is taken back on the tablet (`code=7`). vellum-log reads the last
    /// run's output and whether it still goes.
    pub async fn vellum_planned(&self, device: &str, action: &str, arg: &str, version: &str) -> Result<Output, LinkError> {
        let word = |w: &str| !w.is_empty() && w.len() <= 64 && w.as_bytes()[0].is_ascii_alphanumeric() && w.bytes().all(|b| b.is_ascii_alphanumeric() || b"._+-".contains(&b));
        // vellum-del takes one name, or several joined by commas (none empty, none all)
        let names: Vec<&str> = arg.split(',').collect();
        let many = names.len() > 1;
        let named = if action == "vellum-del" { names.len() <= VELLUM_MANY_NAMES && arg.len() <= 256 && names.iter().all(|n| word(n) && *n != "all") } else { word(arg) };
        let planned = version.is_empty() || (word(version) && matches!(action, "vellum-add" | "vellum-upgrade") && arg != "all");
        let writes = match action {
            "vellum-state" | "vellum-log" if arg.is_empty() && version.is_empty() => false,
            "vellum-add" | "vellum-del" if named && arg != "all" && planned => true,
            "vellum-upgrade" if named && planned => true,
            _ => return Err(LinkError::Refused("not a Vellum action of the link".into())),
        };
        let _held = (if writes { self.hold_after_reads(device, "a change of the mods").await } else { self.hold_as(device, "a read of the mods") })?;
        let info = self.info(device).filter(|i| i.linked).ok_or(LinkError::NotLinked)?;
        let key = self.key(device)?;
        let mut conn = Self::reach(&info).await?;
        conn.key(&key).await?;
        let result = async {
            let (software, dispatcher, _) = status(&mut conn).await?;
            if dispatcher < VELLUM_DISPATCHER {
                return Err(LinkError::Outdated);
            }
            if !tested(&software) {
                return Err(LinkError::Untested(software));
            }
            if (!version.is_empty() || action == "vellum-log") && dispatcher < VELLUM_TRIAL_DISPATCHER {
                return Err(LinkError::Outdated);
            }
            if !writes {
                return conn.run_for(action, b"", VELLUM_READ).await;
            }
            if dispatcher < VELLUM_UNIT_DISPATCHER || (many && dispatcher < VELLUM_MANY_DISPATCHER) {
                return Err(LinkError::Outdated);
            }
            // a recipe's hooks may stop and start the interface: not while it fails by itself
            steady(&mut conn).await?;
            let command = if version.is_empty() { format!("{action} {arg}") } else { format!("{action} {arg} {version}") };
            let out = match conn.run_for(&command, b"", VELLUM_WRITE).await {
                Ok(out) => out,
                Err(e) => {
                    // the tablet's unit goes on without the link: what it says now, read over a new connection
                    let later = async {
                        let mut again = Self::reach(&info).await?;
                        again.key(&key).await?;
                        again.run_for("vellum-log", b"", VELLUM_READ).await
                    }
                    .await;
                    let line = later.ok().and_then(|o| o.stdout.lines().rev().find_map(|l| l.strip_prefix("homecloud-link vellum-log ").map(str::to_string))).unwrap_or_default();
                    tracing::info!(target: "audit", "tablet link: {action} {arg} of device {device}: the link ended first ({e}); the tablet says {}", if line.is_empty() { "nothing" } else { &line });
                    let runs = if line.contains("running=yes") { " It still runs there." } else { "" };
                    return Err(LinkError::Failed(format!("the link ended before the tablet's Vellum action did ({e}); the tablet finishes it and keeps its log.{runs}")));
                }
            };
            let last = out.stdout.lines().rev().find(|l| l.starts_with("homecloud-link vellum ")).unwrap_or("");
            let words: Vec<&str> = last.split_whitespace().collect();
            let said = if out.code != Some(0) || !words.contains(&"code=0") || words.contains(&"back=failed") {
                if words.contains(&"back=failed") {
                    "failed, and taking it back failed"
                } else if words.contains(&"back=taken") {
                    "failed, taken back"
                } else {
                    "failed"
                }
            } else {
                "ok"
            };
            tracing::info!(target: "audit", "tablet link: {action} {arg} of device {device}: {said}");
            if out.code == Some(3) {
                return Err(LinkError::Failing);
            }
            Ok(out)
        }
        .await;
        // what the system and the pieces are now, for the tablet's page
        if writes && result.is_ok() {
            let system = conn.run("system", b"").await.ok().and_then(|o| system_of(&o.stdout));
            let installed = pieces(&mut conn).await.ok();
            if let Some(mut now) = self.info(device) {
                if let Some(s) = system {
                    now.system = s;
                }
                if let Some(i) = installed {
                    now.installed = i;
                }
                if let Err(e) = self.save(device, &now) {
                    tracing::warn!("tablet link: device {device}: the state after {action} was not kept: {e}");
                }
            }
        }
        conn.close().await;
        if let Some(e) = timeline::of_mods(action, arg, &result) {
            self.note(device, e);
        }
        result
    }

    /// Runs one of the link's actions on a linked tablet: its plan is checked, the tablet's software is one the link
    /// was checked on, and the dispatcher is this server's.
    /// Fetched templates go into `templates`.
    /// Tailscale's install or removal on the tablet, and what its state line says after it. The daemon's one stop and
    /// start runs in a unit of its own on the tablet, so a link over Tailscale that drops meanwhile is read again over
    /// new connections until the tablet answers, for four minutes: the unit waits up to two for the new daemon to hold,
    /// and puts back what ran before when it does not.
    async fn tailscale_setup(conn: &mut Conn, info: &LinkInfo, key: &PrivateKey, verb: &str) -> Result<serde_json::Value, LinkError> {
        let out = match conn.run_for(&format!("tailscale-setup {verb}"), b"", VELLUM_WRITE).await {
            Ok(out) => out,
            Err(e) => {
                tracing::info!(target: "audit", "tablet link: tailscale-setup {verb}: the link ended first ({e}); read again");
                let mut again = None;
                for _ in 0..48 {
                    tokio::time::sleep(TAILSCALE_REREAD).await;
                    let read = async {
                        let mut c = Self::reach(info).await?;
                        c.key(key).await?;
                        c.run_for("tailscale-setup state", b"", READ_LIMIT).await
                    }
                    .await;
                    if let Ok(read) = read.as_ref().map(|o| o.stdout.lines().rev().find_map(tailscale::Status::parse)) {
                        if let Some(s) = read.filter(|s| !s.last.is_empty()) {
                            again = Some(s);
                            break;
                        }
                    }
                }
                let Some(now) = again else {
                    return Err(LinkError::Failed(format!("the link ended during Tailscale's {verb}, and the tablet did not answer again within four minutes")));
                };
                return tailscale_done(verb, now);
            }
        };
        match out.code {
            Some(3) => return Err(LinkError::Refused("Tailscale is not installed".into())),
            Some(6) => return Err(LinkError::Refused("the tablet has no xovi, whose start runs Tailscale's daemon".into())),
            _ => {}
        }
        match out.stdout.lines().rev().find_map(tailscale::Status::parse) {
            Some(now) if out.code == Some(0) || !now.left.is_empty() || matches!(now.last.as_str(), "down" | "restored" | "unbooted") => tailscale_done(verb, now),
            _ => Err(LinkError::Failed(format!("Tailscale's {verb} did not finish, and Tailscale runs as it did: {}", said_err(&out)))),
        }
    }

    /// Vellum's own Tailscale packages, where Vellum lists them installed, removed by Vellum's own action over a new
    /// connection (the link may have dropped with the daemon's restart): the names removed, none where Vellum has none.
    /// Their state is Tailscale's, and stays.
    async fn replace_vellum_tailscale(info: &LinkInfo, key: &PrivateKey) -> Result<Vec<&'static str>, LinkError> {
        let mut c = Self::reach(info).await?;
        c.key(key).await?;
        let state = c.run_for("vellum-state", b"", VELLUM_READ).await?;
        let head = state.stdout.lines().next().unwrap_or("");
        if state.code != Some(0) || !head.starts_with("homecloud-link vellum-state present=") {
            return Err(LinkError::Failed(format!("Tailscale {} runs, but what Vellum has could not be read, so Vellum's own Tailscale may still be installed: install again to finish", tailscale::VERSION)));
        }
        // the subpackage first: it needs the other
        let names: Vec<&'static str> = ["tailscale-tun", "tailscale"].into_iter().filter(|n| state.stdout.lines().any(|l| l.starts_with(&format!("installed {n} ")))).collect();
        if names.is_empty() {
            return Ok(names);
        }
        let out = c.run_for(&format!("vellum-del {}", names.join(",")), b"", VELLUM_WRITE).await?;
        let code = out.stdout.lines().rev().find(|l| l.starts_with("homecloud-link vellum ")).and_then(|l| l.split_whitespace().find_map(|w| w.strip_prefix("code="))).and_then(|c| c.parse::<i64>().ok());
        c.close().await;
        if out.code != Some(0) || code != Some(0) {
            return Err(LinkError::Failed(format!("Tailscale {} runs, but Vellum did not remove its own Tailscale: {}", tailscale::VERSION, said_err(&out))));
        }
        tracing::info!(target: "audit", "tablet link: install-tailscale: Vellum's {} removed", names.join(", "));
        Ok(names)
    }

    /// One action of the link, and its event on the tablet's timeline whatever ended it: refused before it began, the
    /// tablet out of reach or held by another action, or what the action itself said. Only a busy tablet, where
    /// nothing happened, leaves none.
    pub async fn run(&self, device: &str, action: Action, input: &Input) -> Result<serde_json::Value, LinkError> {
        let result = self.run_once(device, action, input).await;
        match &result {
            Err(LinkError::NotLinked) => {}
            // a press refused because another action holds the tablet did nothing: the log says so, the timeline not
            Err(LinkError::HeldBy(h)) => tracing::info!(target: "audit", "tablet link: {} of device {device}: refused, {h} holds the tablet", action.name()),
            _ => {
                if let Some(e) = timeline::of_action(action.name(), &result) {
                    self.note(device, e);
                }
            }
        }
        result
    }

    /// The action that runs on a tablet now, by its word, and since when: from its mark, which it writes once it holds
    /// the tablet.
    pub fn running_action(&self, device: &str) -> Option<(String, chrono::DateTime<chrono::Utc>)> {
        let path = self.running_mark(device)?;
        let name = std::fs::read_to_string(&path).ok()?.trim().to_string();
        let since = std::fs::metadata(&path).and_then(|m| m.modified()).ok()?;
        (!name.is_empty()).then(|| (name, since.into()))
    }

    /// The file that names the action running on a tablet.
    fn running_mark(&self, device: &str) -> Option<PathBuf> {
        (valid_device(device) && self.info(device).is_some()).then(|| self.folder(device).join(RUNNING))
    }

    /// What was running when this server last stopped, on each tablet's timeline as not finished; called once as the
    /// server starts.
    pub fn note_interrupted(&self) {
        let Ok(dirs) = std::fs::read_dir(&self.dir) else { return };
        for d in dirs.flatten() {
            let running = d.path().join(RUNNING);
            let Ok(name) = std::fs::read_to_string(&running) else { continue };
            let _ = std::fs::remove_file(&running);
            let device = d.file_name().to_string_lossy().into_owned();
            let cut = Err(LinkError::Failed("this server stopped while it ran: look at the tablet before you try again".into()));
            if let Some(e) = timeline::of_action(name.trim(), &cut) {
                tracing::info!(target: "audit", "tablet link: {} of device {device}: interrupted by a stop of this server", name.trim());
                self.note(&device, e);
            }
        }
    }

    async fn run_once(&self, device: &str, action: Action, input: &Input) -> Result<serde_json::Value, LinkError> {
        // the hold names the action as the page does ("installing Tailscale"), not by its word
        let doing = plain::action(action.name()).map(|(_, _, doing, _)| doing);
        let named = doing.map(|d| format!("{}{}", d[..1].to_lowercase(), &d[1..])).unwrap_or_else(|| action.name().to_string());
        let _held = self.hold_after_reads(device, &format!("another action ({named})")).await?;
        // only the action that holds the tablet marks it, and it lets the mark go before the hold (declared after it)
        let _running = Running::mark(self, device, action);
        // its start, on the timeline and in the log, for anyone who opens the page while it runs
        if let (Some(doing), Some((kind, ..))) = (doing, plain::action(action.name())) {
            tracing::info!(target: "audit", "tablet link: {} of device {device}: started", action.name());
            self.note(device, timeline::Event::new(kind, format!("{doing} started"), "It runs on the tablet; its end is said here too.", "ok"));
        }
        let mut info = self.info(device).filter(|i| i.linked).ok_or(LinkError::NotLinked)?;
        action.plan_for(&input.upstream).check().map_err(LinkError::Refused)?;
        if matches!(action, Action::Pair | Action::Reapply) && (input.upstream.is_empty() || crate::tablet::redirected(&input.upstream)) {
            return Err(LinkError::Refused("this server has no address the proxy can pass on to: open the web ui at its address on your network".into()));
        }
        // the cloud patches go with their config.qml: refused before anything is written without what it says
        if matches!(action, Action::InstallPatches | Action::Pair) && (input.cloud_url.is_empty() || input.uid.is_empty()) {
            return Err(LinkError::Refused("this server has no address for the tablet's rmfakecloud-rs panel".into()));
        }
        let key = self.key(device)?;
        let mut conn = Self::reach(&info).await?;
        conn.key(&key).await?;
        let mut seen = 0;
        let result = async {
            let (version, dispatcher, _) = status(&mut conn).await?;
            seen = dispatcher;
            // dispatcher 3 to 9 kept the templates' glob from expanding: they list no templates
            if dispatcher < action.needs() || (action == Action::FetchTemplates && (3..10).contains(&dispatcher)) {
                return Err(LinkError::Outdated);
            }
            // only what depends on the software waits for Install anyway on one it was not tested on, and then runs as
            // a trial: what it replaces is kept, and put back when the interface does not run with it
            // the converter's Convert entry is a patch of the interface too, and has no trial
            if action == Action::InstallConverter && !tested(&version) {
                return Err(LinkError::Untested(version));
            }
            let trying = action.tried_piece().filter(|_| !tested(&version));
            if trying.is_some() {
                if !(self.anyway && input.anyway) {
                    let v = if version.is_empty() { "unknown".into() } else { version };
                    return Err(if self.anyway { LinkError::Unsupported(v) } else { LinkError::Untested(v) });
                }
                if dispatcher < TRIAL_DISPATCHER {
                    return Err(LinkError::Outdated);
                }
            }
            // records how a trial went, for the row
            let tried = |info: &mut LinkInfo, worked: bool| {
                if let Some(piece) = trying {
                    info.tries.insert(piece.to_string(), Try { version: version.clone(), worked });
                }
            };
            // a file changed on the tablet by hand is replaced only when the owner chose Reinstall
            if let (Some(piece), true) = (action.piece(), dispatcher >= PIECES_DISPATCHER && !input.replace) {
                let had = pieces(&mut conn).await?;
                if pieces::states(&had, dispatcher).get(piece).is_some_and(|p| p.state == "changed") {
                    return Err(LinkError::Refused("it was changed on the tablet: Reinstall replaces it".into()));
                }
            }
            // the Go proxy's installer and the shell triple-tap never go over the Rust tool that took their place: the
            // Rust proxy is kept and only pointed at this server, by its own install
            let mut rust_proxy = false;
            // From dispatcher 80 the link installs the Rust tools itself, over the originals where they are
            let rs = dispatcher >= RS_DISPATCHER;
            if let (Some(piece), true) = (action.over_rust(), (PIECES_DISPATCHER..RS_DISPATCHER).contains(&dispatcher)) {
                let had = pieces(&mut conn).await?;
                match pieces::rust_tool(&had, piece) {
                    Some(pieces::RUST_PROXY) if dispatcher < RS_PROXY_DISPATCHER => return Err(LinkError::Outdated),
                    Some(pieces::RUST_PROXY) => rust_proxy = true,
                    Some(tool) => return Err(LinkError::Refused(format!("the tablet runs {tool}, which this server does not replace with the original"))),
                    None => {}
                }
            }
            match action {
                Action::FetchTemplates => {
                    let out = conn.run("templates", b"").await?;
                    if out.code != Some(0) {
                        return Err(LinkError::Failed(format!("the tablet could not read its templates: {}", out.stderr.trim())));
                    }
                    let kept = keep_templates(&input.templates, &out.data);
                    // the software they came from: another one may have other templates
                    info.templates_software = version.clone();
                    self.save(device, &info)?;
                    Ok(kept)
                }
                Action::FetchFonts => {
                    let out = conn.run("program", b"").await?;
                    if out.code != Some(0) || out.data.is_empty() {
                        return Err(LinkError::Failed("the tablet could not read its interface".into()));
                    }
                    let program = out.data;
                    let dir = input.fonts.clone();
                    // the parse reads 25 MB: off the async workers; the program is dropped when it returns
                    let kept = tokio::task::spawn_blocking(move || keep_fonts(&dir, &program))
                        .await
                        .map_err(|e| LinkError::Failed(e.to_string()))?
                        .map_err(LinkError::Failed)?;
                    info.fonts_software = version.clone();
                    self.save(device, &info)?;
                    Ok(kept)
                }
                Action::InstallPatches if trying.is_some() => {
                    steady(&mut conn).await?;
                    trial_begin(&mut conn).await?;
                    let mut written = patch(&mut conn).await?;
                    written.push(self.cloud_token(&mut conn, device, &mut info, input).await?);
                    let end = trial_end(&mut conn, "restart").await?;
                    tried(&mut info, matches!(end, Trial::Worked(_)));
                    self.save(device, &info)?;
                    match end {
                        Trial::Worked(mods) => Ok(serde_json::json!({ "written": written, "restarted": true, "mods": mods, "tried": "worked" })),
                        Trial::PutBack { runs } => Err(did_not_work(&version, runs)),
                    }
                }
                Action::InstallPatches => {
                    let mut written = patch(&mut conn).await?;
                    written.push(self.cloud_token(&mut conn, device, &mut info, input).await?);
                    Ok(serde_json::json!({ "written": written }))
                }
                Action::Pair if info.pairing_left().is_some() => {
                    // Pair again while its code works: the proxy and the patches are in place and the pairing patch
                    // reads the file each second, so only a new code is written, and nothing restarts
                    write_code(&mut conn, &input.code).await?;
                    info.pair_code = input.code.clone();
                    info.pair_at = crate::util::now_rfc3339nano();
                    self.save(device, &info)?;
                    Ok(serde_json::json!({
                        "written": [], "code": input.code, "typed": info.pair_typed, "installer": false,
                        "upstream": input.upstream, "mods": !info.pair_typed, "token": info.pair_token, "again": true,
                    }))
                }
                Action::Pair => {
                    // refused while the interface fails by itself: checked first, so nothing is written for nothing
                    steady(&mut conn).await?;
                    // the installer first: without it the tablet cannot reach this server, so nothing else is written
                    // the Rust tool from dispatcher 80 on, sent unless the tablet has it or a newer one
                    let delivered = if rs {
                        let had = pieces(&mut conn).await?;
                        deliver_rs(&mut conn, &rstools::PROXY, &info.board, &had).await?.is_some()
                    } else if rust_proxy {
                        false
                    } else {
                        deliver_installer(&mut conn, &info.board).await?
                    };
                    if trying.is_some() {
                        trial_begin(&mut conn).await?;
                    }
                    // without xovi the patches are left out, and the code is typed on the tablet
                    let mut written = match patch(&mut conn).await {
                        Ok(w) => w,
                        Err(LinkError::Failed(e)) if e.contains("is not installed") => Vec::new(),
                        Err(e) => return Err(e),
                    };
                    let typed = written.is_empty();
                    // the patches' own settings, with them
                    if !typed {
                        written.push(self.cloud_token(&mut conn, device, &mut info, input).await?);
                    }
                    write_code(&mut conn, &input.code).await?;
                    // a tablet that still holds a device token thinks it is paired: it is disconnected on the tablet first
                    let token = has_token(&mut conn).await;
                    // the patches load at a start: the interface starts again even when the proxy needed none
                    let mods = if rs || rust_proxy { rs_proxy(&mut conn, &format!("install {}", input.upstream), true).await? } else { proxy(&mut conn, &input.upstream).await? };
                    // tried: the proxy's install started the interface; it must run with the patches
                    if trying.is_some() {
                        let end = trial_end(&mut conn, "verify").await?;
                        tried(&mut info, matches!(end, Trial::Worked(_)));
                        if let Trial::PutBack { runs } = end {
                            self.save(device, &info)?;
                            return Err(LinkError::Failed(format!("{}. The cloud proxy is set up: pair with a code instead (Devices, Other ways to connect)", did_not_work(&version, runs))));
                        }
                    }
                    // done: the page waits for the tablet while the code works
                    info.pair_code = input.code.clone();
                    info.pair_at = crate::util::now_rfc3339nano();
                    info.pair_typed = typed;
                    info.pair_token = token;
                    self.save(device, &info)?;
                    Ok(serde_json::json!({
                        "written": written, "code": input.code, "typed": typed, "installer": delivered,
                        "upstream": input.upstream, "mods": mods, "token": token,
                    }))
                }
                Action::InstallTripletap if rs => {
                    // rmTripletap never stops the interface, so it needs no steady one
                    let t = &rstools::TRIPLETAP;
                    let had = pieces(&mut conn).await?;
                    let delivered = deliver_rs(&mut conn, t, &info.board, &had).await?;
                    // the one in place, when it only wants its repair, else the install
                    let verb = if delivered.is_none() && wants_repair(&had, "tripletaprs") { "repair" } else { "install" };
                    rs_tool(&mut conn, "rs-tripletap", verb, t).await?;
                    let now = pieces(&mut conn).await?;
                    let version = rs_version(&now, "tripletaprs").unwrap_or_else(|| t.version.to_string());
                    info.installed = now;
                    info.tripletap = version.clone();
                    self.save(device, &info)?;
                    Ok(serde_json::json!({ "tripletap": version, "mods": true }))
                }
                Action::RemoveTripletap => {
                    rs_tool(&mut conn, "rs-tripletap", "uninstall", &rstools::TRIPLETAP).await?;
                    info.tripletap.clear();
                    self.save(device, &info)?;
                    Ok(serde_json::json!({ "removed": true }))
                }
                Action::InstallTripletap => {
                    steady(&mut conn).await?;
                    let files = tripletap::for_board(&info.board).ok_or_else(|| LinkError::Failed(format!("triple-tap has no build for this tablet ({}): check the link, then try again", info.board)))?;
                    for (from, name, sum) in files {
                        let body = tripletap::fetch(from, sum).await.map_err(LinkError::Failed)?;
                        let out = conn.run(&format!("tripletap-file {name} {sum}"), &body).await?;
                        if out.code != Some(0) || !out.stdout.starts_with("homecloud-link written") {
                            return Err(LinkError::Failed(format!("the tablet did not keep triple-tap's {name}: {}", out.stderr.trim().trim_start_matches("homecloud-link: "))));
                        }
                    }
                    let out = conn.run(&format!("tripletap {}", tripletap::VERSION), b"").await?;
                    let mods = match out.code {
                        Some(0) => match out.stdout.trim().strip_prefix("homecloud-link tripletap installed") {
                            Some(said) => mods_loaded(said).map_err(|_| LinkError::Failed("triple-tap is installed, but the tablet's mods did not load: restart the interface from this page".into()))?,
                            None => return Err(LinkError::Failed("the tablet did not say triple-tap was installed".into())),
                        },
                        Some(3) => return Err(LinkError::Failing),
                        _ => return Err(LinkError::Failed(format!("triple-tap was not installed: {}", out.stderr.trim().trim_start_matches("homecloud-link: ")))),
                    };
                    info.tripletap = tripletap::VERSION.to_string();
                    self.save(device, &info)?;
                    Ok(serde_json::json!({ "tripletap": tripletap::VERSION, "mods": mods }))
                }
                Action::InstallObsidian => {
                    steady(&mut conn).await?;
                    // the menu entry runs on the Home cloud patch's pieces: this server's own must be there first
                    if pieces(&mut conn).await?.get("homecloud").map(String::as_str) != Some(homecloud_sum().as_str()) {
                        return Err(LinkError::Refused("Send to vault needs this server's rmfakecloud-rs patch: Install patches on the tablet's page first".into()));
                    }
                    let entry = clients::rmobsidian().await.map_err(LinkError::Failed)?;
                    if trying.is_some() {
                        trial_begin(&mut conn).await?;
                    }
                    client_file(&mut conn, &format!("rmobsidian/{}", clients::RMOBSIDIAN_FILE), &entry).await?;
                    client_config(&mut conn, "rmobsidian/config.qml", input).await?;
                    for name in clients::OLD_ICONS {
                        let out = conn.run(&format!("client-remove rmobsidian/{name}"), b"").await?;
                        if out.code != Some(0) {
                            return Err(LinkError::Failed(format!("the tablet did not remove {name}: {}", out.stderr.trim().trim_start_matches("homecloud-link: "))));
                        }
                    }
                    let mods = match trying {
                        Some(_) => match trial_end(&mut conn, "restart").await? {
                            Trial::Worked(mods) => {
                                tried(&mut info, true);
                                mods
                            }
                            Trial::PutBack { runs } => {
                                tried(&mut info, false);
                                self.save(device, &info)?;
                                return Err(did_not_work(&version, runs));
                            }
                        },
                        None if input.later => true,
                        None => restart(&mut conn, "the menu entry is installed").await?,
                    };
                    info.obsidian = clients::RMOBSIDIAN_REF[..8].to_string();
                    self.save(device, &info)?;
                    Ok(serde_json::json!({ "obsidian": info.obsidian, "mods": mods, "restarted": !(input.later && trying.is_none()) }))
                }
                Action::InstallPaprika => {
                    steady(&mut conn).await?;
                    let app = clients::rmpaprika_app().await.map_err(LinkError::Failed)?;
                    let sidebar = crate::tablet::rmpaprika_sidebar(true).await;
                    if trying.is_some() {
                        trial_begin(&mut conn).await?;
                    }
                    // the sidebar entry alone opens the app from 3.29.1 on: there the AppLoad copy is not written, and
                    // one there already is moved aside, so the tablet never shows two
                    let known = !version.is_empty() && version.split('.').all(|p| p.parse::<u32>().is_ok());
                    let sidebar_only = sidebar.is_some() && known && !os::older(&version, SIDEBAR_FROM);
                    // the app for AppLoad, when the tablet has it; else the sidebar entry alone opens it
                    let mut appload = !sidebar_only;
                    for (name, body, _) in app.iter().filter(|_| !sidebar_only) {
                        match client_file(&mut conn, &format!("rmpaprika/{name}"), body).await {
                            Err(LinkError::Failed(e)) if e.contains("AppLoad is not installed") && sidebar.is_some() => {
                                appload = false;
                                break;
                            }
                            other => other?,
                        }
                    }
                    if let Some(parts) = &sidebar {
                        for (name, text) in parts.iter() {
                            client_file(&mut conn, &format!("rmpaprika/{name}"), text.as_bytes()).await?;
                        }
                    }
                    client_config(&mut conn, "rmpaprika/config.qml", input).await?;
                    // without a trial the copy goes before the restart, so AppLoad never lists it again; a trial keeps
                    // it until the interface is known to run with the sidebar entry
                    let set_aside = sidebar_only && seen >= SIDEBAR_ONLY_DISPATCHER;
                    if set_aside && trying.is_none() {
                        appload_aside(&mut conn).await?;
                    }
                    let mods = match trying {
                        Some(_) => match trial_end(&mut conn, "restart").await? {
                            Trial::Worked(mods) => {
                                tried(&mut info, true);
                                mods
                            }
                            Trial::PutBack { runs } => {
                                tried(&mut info, false);
                                self.save(device, &info)?;
                                return Err(did_not_work(&version, runs));
                            }
                        },
                        None if input.later => true,
                        None => restart(&mut conn, "rmPaprika is installed").await?,
                    };
                    if set_aside && trying.is_some() {
                        appload_aside(&mut conn).await?;
                    }
                    info.paprika = crate::tablet::RMPAPRIKA_VERSION.to_string();
                    self.save(device, &info)?;
                    Ok(serde_json::json!({ "paprika": info.paprika, "appload": appload, "sidebar": sidebar.is_some(), "mods": mods, "restarted": !(input.later && trying.is_none()) }))
                }
                Action::Reapply if rs => {
                    steady(&mut conn).await?;
                    let had = pieces(&mut conn).await?;
                    let delivered = deliver_rs(&mut conn, &rstools::PROXY, &info.board, &had).await?;
                    // after a software update the one in place puts its system files back; else it is installed
                    // again, at this server's address
                    let command = if delivered.is_none() && wants_repair(&had, "proxyrs") { "repair".to_string() } else { format!("install {}", input.upstream) };
                    // Reconnect writes the patches before it, which load at a start: the interface starts again even
                    // when the proxy needed none
                    let mods = rs_proxy(&mut conn, &command, true).await?;
                    Ok(serde_json::json!({ "proxy": true, "mods": mods }))
                }
                Action::Reapply => {
                    steady(&mut conn).await?;
                    let mods = if rust_proxy { rs_proxy(&mut conn, &format!("install {}", input.upstream), false).await? } else { proxy(&mut conn, &input.upstream).await? };
                    Ok(serde_json::json!({ "proxy": true, "mods": mods }))
                }
                Action::UpdatesOff | Action::UpdatesOn => {
                    steady(&mut conn).await?;
                    let word = if action == Action::UpdatesOff { "off" } else { "on" };
                    let out = conn.run(&format!("updates {word}"), b"").await?;
                    if out.code == Some(3) {
                        return Err(LinkError::Failing);
                    }
                    let said = match out.code {
                        Some(0) => out.stdout.trim().strip_prefix("homecloud-link updates").map(str::to_string),
                        _ => None,
                    }
                    .ok_or_else(|| LinkError::Failed(format!("the tablet did not switch automatic updates {word}: {}", out.stderr.trim())))?;
                    let read: std::collections::BTreeMap<&str, &str> = said.split_whitespace().filter_map(|kv| kv.split_once('=')).collect();
                    if read.get("autoupdate") != Some(&word) {
                        return Err(LinkError::Failed(format!("the tablet reads automatic updates as {} after switching them {word}", read.get("autoupdate").unwrap_or(&"unknown"))));
                    }
                    // the page shows what the tablet reads now
                    if let Ok(o) = conn.run("system", b"").await {
                        if let (Some(sys), Some(mut now)) = (system_of(&o.stdout), self.info(device)) {
                            now.system = sys;
                            if let Err(e) = self.save(device, &now) {
                                tracing::warn!("tablet link: device {device}: the system state was not kept: {e}");
                            }
                        }
                    }
                    let mods = read.get("mods").copied().unwrap_or("");
                    Ok(serde_json::json!({ "autoupdate": word, "engine": read.get("engine").unwrap_or(&"unknown"), "backup": read.get("backup").unwrap_or(&""), "restarted": true, "mods": mods == "yes" || mods == "none" }))
                }
                Action::InstallConverter => {
                    let names = converter::files(&info.board).ok_or_else(|| LinkError::Failed(format!("rmConverter has no build for this tablet ({}): check the link, then try again", info.board)))?;
                    // every file read and checked against its pin before the first is written, so a missing or
                    // changed one changes nothing on the tablet
                    let got = names.iter().map(|n| converter::file(n)).collect::<Result<Vec<_>, _>>().map_err(LinkError::Refused)?;
                    steady(&mut conn).await?;
                    for (name, data) in ["rm-convert/rm-convert", "rm-convert/rm-convert.sh", "rm-convert/rm-convert-3.29.qmd"].into_iter().zip(&got) {
                        client_file(&mut conn, name, data).await?;
                    }
                    let mods = if input.later { true } else { restart(&mut conn, "rmConverter is installed").await? };
                    Ok(serde_json::json!({ "converter": converter::version(), "mods": mods, "restarted": !input.later }))
                }
                Action::RemoveConverter => {
                    steady(&mut conn).await?;
                    let out = conn.run("converter-remove", b"").await?;
                    if out.code != Some(0) || !out.stdout.starts_with("homecloud-link removed") {
                        return Err(LinkError::Failed(format!("the tablet did not remove rm-convert: {}", out.stderr.trim().trim_start_matches("homecloud-link: "))));
                    }
                    let mods = restart(&mut conn, "rmConverter is removed").await?;
                    Ok(serde_json::json!({ "removed": true, "mods": mods }))
                }
                Action::RepairConfig => {
                    let client = input.client.as_str();
                    if !CLIENTS.contains(&client) {
                        return Err(LinkError::Refused("not a client of the link".into()));
                    }
                    // refused while the interface fails by itself: checked first, so nothing is written for nothing
                    steady(&mut conn).await?;
                    if client == "homecloud" {
                        self.cloud_token(&mut conn, device, &mut info, input).await?;
                    } else {
                        client_config(&mut conn, &format!("{client}/config.qml"), input).await?;
                    }
                    // the client holds its token in memory: it reads the new one as the interface starts again
                    let mods = restart(&mut conn, "the new config.qml is written").await?;
                    let now = read_configs(&mut conn).await.ok_or_else(|| LinkError::Failed("the tablet did not say what its config.qml holds now".into()))?;
                    let held = now.get(client).cloned().unwrap_or_default();
                    forget_refused(client);
                    if let Some(mut latest) = self.info(device) {
                        latest.configs = now;
                        self.save(device, &latest)?;
                    }
                    Ok(serde_json::json!({ "client": client, "restarted": true, "mods": mods, "sum": held.sum, "url": held.url }))
                }
                Action::StockStart => {
                    steady(&mut conn).await?;
                    let out = conn.run("stock", b"").await?;
                    match (out.code, out.stdout.trim().strip_prefix("homecloud-link stock ")) {
                        (Some(0), Some(ui)) => Ok(serde_json::json!({ "running": ui.starts_with("running") })),
                        (Some(3), _) => Err(LinkError::Failing),
                        _ => Err(LinkError::Failed(format!("the tablet did not start its interface without the mods: {}", said_err(&out)))),
                    }
                }
                Action::RebuildHashtable | Action::XoviDebug => {
                    steady(&mut conn).await?;
                    let (command, limit) = if action == Action::RebuildHashtable { ("hashtab-rebuild", HASHTAB_LIMIT) } else { ("xovi-debug", ACTION) };
                    let out = conn.run_for(command, b"", limit).await?;
                    match out.code {
                        Some(0) => {
                            let (output, last) = split_last(&out.stdout);
                            let said = last.strip_prefix(&format!("homecloud-link {command} ")).ok_or_else(|| LinkError::Failed(format!("the tablet did not say how {command} went")))?;
                            let code = said.split_whitespace().find_map(|w| w.strip_prefix("code=")).and_then(|c| c.parse::<i64>().ok()).unwrap_or(-1);
                            let mods = said.split_whitespace().nth(1).unwrap_or("");
                            Ok(serde_json::json!({ "code": code, "output": output, "mods": mods == "yes" }))
                        }
                        Some(3) => Err(LinkError::Failing),
                        Some(6) => Err(LinkError::Refused(said_err(&out))),
                        _ => Err(LinkError::Failed(format!("the tablet did not run {command}: {}", said_err(&out)))),
                    }
                }
                Action::InstallKeepawake => {
                    if !keepawake::for_board(&info.board) {
                        return Err(LinkError::Refused("Keep awake is built for the Paper Pro family only".into()));
                    }
                    let program = keepawake::fetch().await.map_err(LinkError::Refused)?;
                    let sum = proxy::sha256(&program);
                    let out = conn.run(&format!("keepawake-file {sum}"), &program).await?;
                    if out.code != Some(0) || !out.stdout.starts_with("homecloud-link written") {
                        return Err(LinkError::Failed(format!("the tablet did not keep Keep awake's program: {}", said_err(&out))));
                    }
                    keepawake_setup(&mut conn, "install").await
                }
                Action::RepairKeepawake => keepawake_setup(&mut conn, "repair").await,
                Action::RemoveKeepawake => keepawake_setup(&mut conn, "uninstall").await,
                Action::InstallTailscale => {
                    // the pinned version already there: its hook and its boot unit written again, as after an OS
                    // update took the unit away, and its daemon started only where it does not run; no download and
                    // no restart. Where that does not leave it running, the whole install follows
                    let there = conn.run_for("tailscale-setup state", b"", READ_LIMIT).await?;
                    let mut done = None;
                    if there.stdout.lines().rev().find_map(tailscale::Status::parse).is_some_and(|now| now.version == tailscale::VERSION) {
                        match Self::tailscale_setup(&mut conn, &info, &key, "repair").await {
                            Ok(said) => done = Some(said),
                            Err(e) => {
                                // a daemon that runs is not restarted for a file the install would fail to write too
                                let mut c = Self::reach(&info).await?;
                                c.key(&key).await?;
                                let now = c.run_for("tailscale-setup state", b"", READ_LIMIT).await?;
                                if now.stdout.lines().rev().find_map(tailscale::Status::parse).is_some_and(|n| n.running) {
                                    return Err(e);
                                }
                            }
                        }
                    }
                    if done.is_none() {
                        let mut conn = Self::reach(&info).await?;
                        conn.key(&key).await?;
                        tracing::info!(target: "audit", "tablet link: install-tailscale of device {device}: downloading Tailscale {}", tailscale::VERSION);
                        let (archive, sum) = tailscale::fetch(&info.board).await.map_err(LinkError::Refused)?;
                        // sent while the tablet's answer is read: a refusal before it reads (its lock, its free space)
                        // ends the send with what it said, and no byte moving for STALL ends it too; the step and the
                        // bytes sent are in the log, on the row and in a failure, so a cut send is told from a cut setup
                        let total = archive.len() as u64;
                        let sent = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
                        self.sending.lock().insert(device.to_string(), (sent.clone(), total));
                        tracing::info!(target: "audit", "tablet link: install-tailscale of device {device}: sending {} MB", total / 1_000_000);
                        let out = conn.run_sending(&format!("tailscale-file {sum}"), archive.as_slice(), &sent, || {}, TAILSCALE_CHECKS, TAILSCALE_SEND).await;
                        self.sending.lock().remove(device);
                        let moved = sent.load(std::sync::atomic::Ordering::Relaxed);
                        let mb = |n: u64| format!("{:.1}", n as f64 / 1_000_000.0);
                        tracing::info!(target: "audit", "tablet link: install-tailscale of device {device}: sent {} of {} MB, {}", mb(moved), mb(total), match &out {
                            Ok(o) => format!("the tablet said {:?}", o.code),
                            Err(e) => e.to_string(),
                        });
                        let out = out.map_err(|e| match e {
                            LinkError::Failed(m) => LinkError::Failed(format!("{m}, while Tailscale's programs were sent ({} of {} MB); nothing on the tablet changed", mb(moved), mb(total))),
                            other => other,
                        })?;
                        drop(archive);
                        if out.code != Some(0) || !out.stdout.starts_with("homecloud-link written") {
                            return Err(LinkError::Failed(format!("the tablet did not keep Tailscale's programs, and Tailscale runs as it did: {}", said_err(&out))));
                        }
                        done = Some(Self::tailscale_setup(&mut conn, &info, &key, "install").await?);
                    }
                    let mut done = done.unwrap_or_default();
                    // once the link's own runs, Vellum's own Tailscale packages go, as Vellum's action takes them, with
                    // what Vellum had kept for a take back; their unit is stopped already, so nothing restarts again
                    done["replaced"] = serde_json::json!(Self::replace_vellum_tailscale(&info, &key).await?);
                    Ok(done)
                }
                Action::RemoveTailscale => Self::tailscale_setup(&mut conn, &info, &key, "uninstall").await,
                Action::Unpair => {
                    let out = conn.run("unpair", b"").await?;
                    match (out.code, out.stdout.trim().lines().last().and_then(|l| l.strip_prefix("homecloud-link unpaired"))) {
                        (Some(0), Some(said)) => Ok(serde_json::json!({ "restarted": said.trim() != "already" })),
                        (Some(3), _) => Err(LinkError::Failing),
                        _ => Err(LinkError::Failed(format!("the tablet did not take its tokens away: {}", said_err(&out)))),
                    }
                }
                Action::SleepScreen | Action::SleepScreenReset => {
                    let word = if action == Action::SleepScreen {
                        if input.picture.len() > SLEEP_SCREEN_LARGEST || !input.picture.starts_with(b"\x89PNG\r\n\x1a\n") {
                            return Err(LinkError::Refused("the sleep screen is a PNG of at most 8 MiB".into()));
                        }
                        proxy::sha256(&input.picture)
                    } else {
                        "reset".to_string()
                    };
                    steady(&mut conn).await?;
                    let out = conn.run(&format!("sleep-screen {word}"), &input.picture).await?;
                    match (out.code, out.stdout.trim().lines().last().and_then(|l| l.strip_prefix("homecloud-link sleep-screen "))) {
                        (Some(0), Some(said)) => Ok(serde_json::json!({ "set": action == Action::SleepScreen, "mods": said.split_whitespace().nth(1) == Some("yes") })),
                        (Some(3), _) => Err(LinkError::Failing),
                        _ => Err(LinkError::Failed(format!("the tablet did not change its sleep screen: {}", said_err(&out)))),
                    }
                }
                Action::VellumReenable | Action::VellumUninstall | Action::VellumUninstallAll | Action::VellumInstall => {
                    steady(&mut conn).await?;
                    let install = format!("vellum-install {}", clients::VELLUM_BOOTSTRAP_SUM);
                    let command = match action {
                        Action::VellumReenable => "vellum-reenable",
                        Action::VellumUninstall => "vellum-uninstall keep",
                        Action::VellumInstall => install.as_str(),
                        _ => "vellum-uninstall all",
                    };
                    // Vellum's uninstall deletes its folder, and with it the programs of every package it installed:
                    // never while one of them is what the tablet is reached by
                    if matches!(action, Action::VellumUninstall | Action::VellumUninstallAll) {
                        let state = conn.run("vellum-state", b"").await?;
                        let Some(found) = vellum_route_package(state.code, &state.stdout) else {
                            return Err(LinkError::Refused(
                                "Could not check what Vellum installed on this tablet, so Vellum stays: try again".into(),
                            ));
                        };
                        if let Some(name) = found {
                            return Err(LinkError::Refused(format!(
                                "Vellum installed {name} on this tablet: removing Vellum deletes its program, so {name} stops, and a link or session that goes over it with it. Keep Vellum, or remove {name} on the tablet yourself first"
                            )));
                        }
                    }
                    let input = if action == Action::VellumInstall { clients::vellum_bootstrap().await.map_err(LinkError::Failed)? } else { Vec::new() };
                    let out = conn.run_for(command, &input, VELLUM_WRITE).await?;
                    // Vellum came or went, or was there already: the tablet's record says so at once, not at the next check
                    if matches!(out.code, Some(0) | Some(6)) {
                        if let (Some(sys), Some(mut now)) = (conn.run("system", b"").await.ok().and_then(|o| system_of(&o.stdout)), self.info(device)) {
                            now.system = sys;
                            if let Err(e) = self.save(device, &now) {
                                tracing::warn!("tablet link: device {device}: the system read after {command} was not kept: {e}");
                            }
                        }
                    }
                    match out.code {
                        Some(0) => {
                            let (output, last) = split_last(&out.stdout);
                            let code = last.split_whitespace().find_map(|w| w.strip_prefix("code=")).and_then(|c| c.parse::<i64>().ok()).unwrap_or(-1);
                            let status = output.lines().rev().find_map(|l| l.strip_prefix("homecloud-link reenable ")).unwrap_or("").to_string();
                            let ui = last.split_whitespace().find_map(|w| w.strip_prefix("ui=")).unwrap_or("");
                            let back = last.split_whitespace().find_map(|w| w.strip_prefix("back=")).unwrap_or("");
                            // an interface left stopped, or an earlier action that could not be taken back, is not a success
                            if back == "failed" {
                                return Err(LinkError::Failed(format!("an earlier Vellum action could not be taken back, so {command} did not run (code {code})")));
                            }
                            if ui == "held" || ui == "down" {
                                return Err(LinkError::Failed(format!("{command} ended with code {code}, and the tablet's interface is not running: start it from this page in a few minutes")));
                            }
                            Ok(serde_json::json!({ "code": code, "output": output, "reenable": status, "earlier": back == "earlier" }))
                        }
                        Some(3) => Err(LinkError::Failing),
                        Some(5) => Err(LinkError::Busy),
                        Some(6) if action == Action::VellumInstall => Err(LinkError::Refused("Vellum is on the tablet already".into())),
                        Some(6) => Err(LinkError::Refused("Vellum is not installed".into())),
                        // Vellum's own uninstall takes its folder away, and with it the unit's log where dispatchers
                        // keep it: the tablet's system then says how the uninstall ended
                        Some(4) if action != Action::VellumReenable && out.stderr.contains(UNIT_LOG_LOST) => {
                            let system = conn.run("system", b"").await.ok().and_then(|o| system_of(&o.stdout));
                            uninstall_seen(command, system.as_ref())
                        }
                        _ => Err(LinkError::Failed(format!("the tablet did not run {command}: {}", said_err(&out)))),
                    }
                }
                Action::Restart => {
                    // checked here first, and again by the dispatcher just before it restarts
                    steady(&mut conn).await?;
                    let out = conn.run("restart", b"").await?;
                    match out.code {
                        Some(0) => match out.stdout.trim().strip_prefix("homecloud-link restarted") {
                            Some(said) => Ok(serde_json::json!({ "restarted": true, "mods": mods_loaded(said)? })),
                            None => Err(LinkError::Failed("the tablet did not say it restarted its interface".into())),
                        },
                        Some(3) => Err(LinkError::Failing),
                        _ => Err(LinkError::Failed(format!("the tablet did not restart its interface: {}", out.stderr.trim()))),
                    }
                }
            }
        }
        .await;
        // what each client's config.qml holds now, for its row
        if result.is_ok() && seen >= CONFIGS_DISPATCHER && action != Action::RepairConfig {
            if let (Some(c), Some(mut now)) = (read_configs(&mut conn).await, self.info(device)) {
                now.configs = c;
                if let Err(e) = self.save(device, &now) {
                    tracing::warn!("tablet link: device {device}: the clients' config.qml state was not kept: {e}");
                }
            }
        }
        // what is installed now, for the pages' rows
        if result.is_ok() && seen >= PIECES_DISPATCHER {
            if let (Ok(had), Some(mut now)) = (pieces(&mut conn).await, self.info(device)) {
                now.installed = had;
                if let Err(e) = self.save(device, &now) {
                    tracing::warn!("tablet link: device {device}: what is installed was not kept: {e}");
                }
            }
        }
        // set up again after the software changed: once all of it is, the page stops offering it
        let redid: &[&str] = match action {
            Action::Pair => &["patches", "proxy"],
            Action::InstallPatches => &["patches"],
            Action::Reapply => &["proxy"],
            _ => &[],
        };
        if result.is_ok() && !redid.is_empty() {
            if let Some(mut now) = self.info(device).filter(|i| !i.software_from.is_empty() || !i.slot_from.is_empty()) {
                now.redone.extend(redid.iter().map(|p| p.to_string()));
                if redo_left(&now).is_empty() {
                    now.software_from.clear();
                    now.slot_from.clear();
                    now.redone.clear();
                }
                if let Err(e) = self.save(device, &now) {
                    tracing::warn!("tablet link: device {device}: what was set up again was not kept: {e}");
                }
            }
        }
        // the interface crashed on its way out and was started again: said, not an error
        let crashed = conn.crashed;
        conn.close().await;
        result.map(|mut v| {
            if crashed {
                v["crashedOnExit"] = true.into();
            }
            v
        })
    }

    /// The cloud patches' config.qml onto the tablet with a new token, which works from then on; the one before stops
    /// working. Only its sha256 is kept here, with the account it is for. Answers the path it was written to.
    async fn cloud_token(&self, conn: &mut Conn, device: &str, info: &mut LinkInfo, input: &Input) -> Result<String, LinkError> {
        let (token, qml) = cloud_config(&input.cloud_url);
        client_file(conn, "homecloud/config.qml", qml.as_bytes()).await?;
        info.cloud_token = proxy::sha256(token.as_bytes());
        info.cloud_uid = input.uid.clone();
        self.save(device, info)?;
        tracing::info!(target: "audit", "tablet link: device {device}: a new token for the rmfakecloud-rs panel; the one before no longer works");
        Ok(CLOUD_CONFIG.into())
    }

    /// The tablet and the account a token of the cloud patches is for. Every link's token is compared, each in
    /// constant time, so how long it takes says nothing of how much of a token was right.
    pub fn cloud_user(&self, token: &str) -> Option<(String, String)> {
        if token.len() < 32 {
            return None;
        }
        let hash = proxy::sha256(token.as_bytes());
        let mut found = None;
        for (device, info) in self.all() {
            if !info.cloud_token.is_empty() && same(info.cloud_token.as_bytes(), hash.as_bytes()) && found.is_none() && !unpaired(&device) && !info.cloud_uid.is_empty() {
                found = Some((device, info.cloud_uid));
            }
        }
        found
    }

    /// Forgets the cloud patches' token of a tablet: it is unpaired.
    pub fn drop_cloud_token(&self, device: &str) {
        if let Some(mut info) = self.info(device).filter(|i| !i.cloud_token.is_empty()) {
            info.cloud_token.clear();
            info.cloud_uid.clear();
            if self.save(device, &info).is_ok() {
                tracing::info!(target: "audit", "tablet link: device {device} is unpaired: its rmfakecloud-rs panel token no longer works");
            }
        }
    }

    /// Takes the key off the tablet, then forgets the link. When the tablet cannot be reached the link is forgotten
    /// all the same, and the answer says the key stays on the tablet.
    pub async fn unlink(&self, device: &str) -> Result<bool, LinkError> {
        let _held = self.hold_after_reads(device, "Unlink").await?;
        let info = self.info(device).ok_or(LinkError::NotLinked)?;
        let mut removed = false;
        if info.linked {
            if let (Ok(key), Ok(addr), Ok(pin)) = (self.key(device), resolve(&info.address).await, Self::pinned(&info)) {
                if let Ok(mut conn) = Conn::open(addr, Some(&pin)).await {
                    if conn.key(&key).await.is_ok() {
                        removed = conn.run("unlink", b"").await.is_ok_and(|o| o.stdout.contains("homecloud-link unlinked"));
                    }
                    conn.close().await;
                }
            }
        } else {
            removed = true;
        }
        self.note(device, timeline::Event::new("unlink", "Unlinked", if removed { "You unlinked it; its key was taken off the tablet." } else { "You unlinked it; the tablet was not reached, so its key may still be on it." }, if removed { "ok" } else { "warn" }));
        self.clear_link(device).map_err(|e| LinkError::Failed(format!("cannot forget the link: {e}")))?;
        Ok(removed)
    }
}

impl Links {
    /// Whether a linked tablet answers now, with its pinned host key, at its address or its Tailscale address, tried
    /// for at most [`FORGET_TRIES`]. The connection ends after the key exchange: nothing is signed in to and nothing
    /// is sent. Another host key at its address is another device, not the tablet.
    async fn answers(info: &LinkInfo) -> bool {
        match tokio::time::timeout(FORGET_TRIES, Self::reach(info)).await {
            Ok(Ok(conn)) => {
                conn.close().await;
                true
            }
            _ => false,
        }
    }

    /// Forgets here a tablet that does not answer, without sending it anything. It holds the tablet, so no action
    /// starts meanwhile, and is refused while the tablet answers ([`LinkError::Answers`]): Unlink and Unpair reach it
    /// then. `first` runs once the tablet is known not to answer and before the link goes, for the account's part
    /// (Unpair, when asked). The link's key and its info go; the backups and the timeline stay,
    /// with the forget in it. The tablet keeps its own side: this server's key, the patches and its device token.
    pub async fn forget_away<T>(&self, device: &str, first: impl FnOnce() -> Result<T, String>) -> Result<T, LinkError> {
        let _held = self.hold_after_reads(device, "Forget").await?;
        let info = self.info(device).ok_or(LinkError::NotLinked)?;
        if info.linked && Self::answers(&info).await {
            return Err(LinkError::Answers);
        }
        let out = first().map_err(LinkError::Failed)?;
        self.note(device, timeline::Event::new("forget", "Forgotten here", "You forgot it here while it did not answer: this server's key and its patches stay on the tablet until it is reset or linked again.", "warn"));
        self.clear_link(device).map_err(|e| LinkError::Failed(format!("cannot forget the link: {e}")))?;
        Ok(out)
    }
}

/// The dispatcher's answer to `status`: the tablet's software version and its board, once the dispatcher is this
/// server's. A dispatcher of version 2 from before the board was added says no board.
async fn status(conn: &mut Conn) -> Result<(String, u32, String), LinkError> {
    let out = conn.run("status", b"").await?;
    let Some(rest) = out.stdout.trim().strip_prefix("homecloud-link ok") else {
        return Err(if out.stdout.is_empty() { LinkError::Failed("the tablet's dispatcher did not answer".into()) } else { LinkError::NotForced });
    };
    let mut words = rest.split_whitespace();
    let version = words.next().unwrap_or("").to_string();
    let dispatcher: u32 = words.next().and_then(|d| d.parse().ok()).unwrap_or(1);
    if dispatcher < OLDEST_DISPATCHER {
        return Err(LinkError::Outdated);
    }
    let board = words.collect::<Vec<_>>().join(" ").chars().filter(|c| !c.is_control()).take(64).collect();
    Ok((version, dispatcher, board))
}

/// This server's patches, through the dispatcher.
async fn patch(conn: &mut Conn) -> Result<Vec<String>, LinkError> {
    let mut written = Vec::new();
    for (name, body) in crate::tablet::PATCHES {
        // the dispatcher keeps it only when its sha256 is this one, and leaves the old file otherwise
        let out = conn.run(&format!("patch {name} {}", proxy::sha256(body.as_bytes())), body.as_bytes()).await?;
        if out.code != Some(0) || !out.stdout.starts_with("homecloud-link written") {
            return Err(LinkError::Failed(format!("the tablet did not write {name}: {}", out.stderr.trim().trim_start_matches("homecloud-link: "))));
        }
        written.push(format!("{XOVI_PATCHES}/{name}"));
    }
    Ok(written)
}

/// What of each piece the link puts on the tablet is installed there, by name: the sha256 of its main file, triple-tap's
/// version, or "none".
pub(crate) async fn pieces(conn: &mut Conn) -> Result<std::collections::BTreeMap<String, String>, LinkError> {
    let out = conn.run("pieces", b"").await?;
    let said = out.stdout.trim().strip_prefix("homecloud-link pieces").filter(|_| out.code == Some(0)).ok_or_else(|| LinkError::Failed("the tablet did not say what it has installed".into()))?;
    Ok(said.split_whitespace().filter_map(|kv| kv.split_once('=')).map(|(k, v)| (k.to_string(), v.to_string())).collect())
}

/// What the dispatcher's `system` says, by name; values the tablet could not read are left out.
/// The hash table's head is read here into `hashtabos`, the software it was built for.
/// The words of `system` the server keeps, each at most 64 characters (the hash table's head is read and dropped):
/// what a tablet says beyond them is not kept in its link.
const SYSTEM_KEYS: &[&str] = &[
    "os", "active", "next", "pending", "autoupdate", "engine", "engineboot", "mods", "xovi", "xoviversion", "qrr", "qrrversion", "appload", "apploadversion", "hashtab", "vellum", "vellumversion", "vellumos", "hashtabhead", "converter", "webui", "sleepscreen",
];

/// The other link keys the tablet names (`link-keys`), by their tags' ids; None when it did not say.
async fn link_keys(conn: &mut Conn) -> Option<Vec<String>> {
    let o = conn.run("link-keys", b"").await.ok().filter(|o| o.code == Some(0))?;
    let rest = o.stdout.trim().strip_prefix("homecloud-link link-keys")?;
    Some(rest.split_whitespace().filter(|t| valid_device(t)).map(str::to_string).take(16).collect())
}

pub(crate) fn system_of(said: &str) -> Option<std::collections::BTreeMap<String, String>> {
    let said = said.trim().strip_prefix("homecloud-link system")?;
    let mut sys: std::collections::BTreeMap<String, String> = said
        .split_whitespace()
        .filter_map(|kv| kv.split_once('='))
        .filter(|(k, v)| SYSTEM_KEYS.contains(k) && !v.is_empty() && *v != "none" && (*k == "hashtabhead" || v.len() <= 64))
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    if let Some(os) = sys.remove("hashtabhead").and_then(|h| hashtab_software(&h)) {
        sys.insert("hashtabos".into(), os);
    }
    Some(sys)
}

/// The key under which qt-resource-rebuilder's hash table keeps the software it was built for.
const HASHTAB_VERSION_KEY: [u8; 8] = [0xf4, 0x59, 0x06, 0xd1, 0x81, 0x7f, 0x42, 0x77];

/// The software a hash table was built for, from its head as hex. The table is a run of entries, each an 8-byte key,
/// a 4-byte big-endian length and that many bytes: first a notice, then the software under its own key.
pub(crate) fn hashtab_software(hex: &str) -> Option<String> {
    let bytes: Vec<u8> = (0..hex.len() / 2).map(|i| u8::from_str_radix(hex.get(2 * i..2 * i + 2)?, 16).ok()).collect::<Option<_>>()?;
    let mut at = 0;
    for _ in 0..4 {
        let key = bytes.get(at..at + 8)?;
        let len = u32::from_be_bytes(bytes.get(at + 8..at + 12)?.try_into().ok()?) as usize;
        let value = bytes.get(at + 12..at + 12 + len)?;
        if key == HASHTAB_VERSION_KEY {
            let v = std::str::from_utf8(value).ok()?;
            return (!v.is_empty() && v.len() <= 32 && v.bytes().all(|b| b.is_ascii_digit() || b == b'.')).then(|| v.to_string());
        }
        at += 12 + len;
    }
    None
}

/// The dispatcher that says what of each piece is installed.
pub const PIECES_DISPATCHER: u32 = 16;

fn patch_sum(name: &str) -> String {
    crate::tablet::PATCHES.iter().find(|(n, _)| *n == name).map(|(_, body)| proxy::sha256(body.as_bytes())).unwrap_or_default()
}

/// The sha256 of this server's Home cloud patch.
pub(crate) fn homecloud_sum() -> String {
    patch_sum("homecloud-3.29.qmd")
}

/// A run the tablet refused because another action holds its lock (dispatcher 33, exit 5): busy, like the server's
/// own hold, whichever server sent the other one.
fn busy(out: Output) -> Result<Output, LinkError> {
    if out.code == Some(5) && out.stderr.contains("another action runs on the tablet") {
        return Err(LinkError::Busy);
    }
    Ok(out)
}

/// A file's size and sha256, read on a blocking thread.
pub(crate) async fn file_sum(path: &Path) -> std::io::Result<(u64, String)> {
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let path = path.to_path_buf();
    tokio::task::spawn_blocking(move || {
        let mut file = std::fs::File::open(&path)?;
        let mut hash = Sha256::new();
        let mut buf = vec![0u8; 1 << 16];
        let mut size = 0u64;
        loop {
            let n = file.read(&mut buf)?;
            if n == 0 {
                break;
            }
            hash.update(&buf[..n]);
            size += n as u64;
        }
        Ok((size, hash.finalize().iter().map(|b| format!("{b:02x}")).collect()))
    })
    .await
    .map_err(std::io::Error::other)?
}

/// The sha256 of this server's pairing patch.
pub(crate) fn pairing_sum() -> String {
    patch_sum("pairing-3.29.qmd")
}

/// The pinned proxy installer onto the tablet, unless it has it already: true when it was written.
async fn deliver_installer(conn: &mut Conn, board: &str) -> Result<bool, LinkError> {
    let (asset, sum) = proxy::for_board(board).ok_or_else(|| LinkError::Failed(format!("no cloud proxy installer is pinned for this tablet ({board}): check the link, then try again")))?;
    let out = conn.run("installed", b"").await?;
    if out.stdout.trim() == format!("homecloud-link installed {sum}") {
        return Ok(false);
    }
    let body = proxy::fetch(asset, sum).await.map_err(LinkError::Failed)?;
    let out = conn.run(&format!("installer {sum}"), &body).await?;
    if out.code != Some(0) || !out.stdout.starts_with("homecloud-link written") {
        return Err(LinkError::Failed(format!("the tablet did not keep the cloud proxy's installer: {}", out.stderr.trim().trim_start_matches("homecloud-link: "))));
    }
    Ok(true)
}

/// The cloud proxy, by the tablet's own installer; the dispatcher counts the interface's starts again first, and
/// starts it through xovi's start afterwards. Whether the mods loaded: true, or false on a tablet without xovi.
async fn proxy(conn: &mut Conn, upstream: &str) -> Result<bool, LinkError> {
    let out = conn.run(&format!("proxy {upstream}"), b"").await?;
    match out.code {
        Some(0) => match out.stdout.trim().strip_prefix("homecloud-link proxy installed") {
            Some(said) => mods_loaded(said).map_err(|_| LinkError::Failed("the cloud proxy is set up, but the tablet's mods did not load: restart the interface from this page".into())),
            None => Err(LinkError::Failed("the tablet did not say the cloud proxy was set up".into())),
        },
        Some(3) => Err(LinkError::Failing),
        _ => Err(LinkError::Failed(format!("the cloud proxy was not installed: {}", out.stderr.trim().trim_start_matches("homecloud-link: ")))),
    }
}

/// The cloud proxy by rmfakecloud-proxy-rs's own `install ADDRESS` (by the build just sent, or the one in place, kept
/// and pointed at this server) or `repair`. It restarts the interface only when the names it resolves or the
/// authorities it trusts changed; `restart_anyway` starts it again otherwise (Pair, whose patches load at a start).
/// Whether the mods loaded. A build this server does not pin is refused untouched.
async fn rs_proxy(conn: &mut Conn, command: &str, restart_anyway: bool) -> Result<bool, LinkError> {
    let out = conn.run(&format!("rs-proxy {command}"), b"").await?;
    let said = match out.code {
        Some(0) => out.stdout.trim().strip_prefix("homecloud-link rs-proxy ").map(str::to_string),
        Some(3) => return Err(LinkError::Failing),
        Some(5) => return Err(LinkError::Refused(UNKNOWN_RUST_PROXY.into())),
        _ => None,
    }
    .ok_or_else(|| {
        let err = said_err(&out);
        LinkError::Failed(if err.contains("settings before were put back") {
            "The cloud proxy could not point at this server, so its settings before were put back: try again.".into()
        } else if err.contains("the Go proxy was put back") {
            format!("{} did not run, so the Go proxy was put back and syncs as before: try again later.", rstools::PROXY.repository)
        } else if err.contains("the Go proxy could not be put back") {
            format!("{} did not run, and the Go proxy could not be put back: the tablet does not sync until Reconnect works. {err}", rstools::PROXY.repository)
        } else {
            format!("{} did not point at this server: {err}", rstools::PROXY.repository)
        })
    })?;
    let Some((_, restarted)) = rstools::result_line(rstools::PROXY.name, said.split(" mods=").next().unwrap_or("")) else {
        return Err(LinkError::Failed(format!("{} did not say how it went", rstools::PROXY.repository)));
    };
    if restarted == "no" && restart_anyway {
        return restart(conn, "the cloud proxy is set up").await;
    }
    let mods = said.split_once(" mods=").map_or("", |(_, m)| m);
    mods_loaded(mods).map_err(|_| LinkError::Failed("the cloud proxy is set up, but the tablet's mods did not load: restart the interface from this page".into()))
}

/// A Rust tool's pinned build onto the tablet, unless the tablet has that version or a newer one in place: the
/// version written, or None when it was not needed. Never a build that would take a newer one back.
async fn deliver_rs(conn: &mut Conn, tool: &rstools::Tool, board: &str, had: &std::collections::BTreeMap<String, String>) -> Result<Option<&'static str>, LinkError> {
    let key = if tool.name == rstools::PROXY.name { "proxyrs" } else { "tripletaprs" };
    if rs_version(had, key).is_some_and(|v| !rstools::older(&v, tool.version)) {
        return Ok(None);
    }
    let (arch, sum) = tool.for_board(board).ok_or_else(|| LinkError::Failed(format!("{} has no build for this tablet ({board}): check the link, then try again", tool.repository)))?;
    let body = tool.fetch(arch, sum).await.map_err(LinkError::Failed)?;
    let out = conn.run(&format!("rs-file {} {sum}", tool.name), &body).await?;
    if out.code != Some(0) || !out.stdout.starts_with("homecloud-link written") {
        return Err(LinkError::Failed(format!("the tablet did not keep {}: {}", tool.repository, said_err(&out))));
    }
    Ok(Some(tool.version))
}

/// A Rust tool's version as `pieces` says it (`proxyrs`, `tripletaprs`), without its repair mark; None without one.
fn rs_version(had: &std::collections::BTreeMap<String, String>, key: &str) -> Option<String> {
    let v = had.get(key).map(|v| v.trim_end_matches("+repair")).filter(|v| !matches!(*v, "" | "none" | "unknown"))?;
    Some(v.to_string())
}

/// Whether the Rust tool in place says it wants its repair (an OS update took its system files).
fn wants_repair(had: &std::collections::BTreeMap<String, String>, key: &str) -> bool {
    had.get(key).is_some_and(|v| v.ends_with("+repair"))
}

/// One command of rmTripletap through the dispatcher (`rs-tripletap`), and its documented last line read: the
/// dispatcher's whole answer after its first words. A build this server does not pin is refused untouched.
async fn rs_tool(conn: &mut Conn, action: &str, command: &str, tool: &rstools::Tool) -> Result<String, LinkError> {
    let out = conn.run(&format!("{action} {command}"), b"").await?;
    let said = match out.code {
        Some(0) => out.stdout.trim().strip_prefix(&format!("homecloud-link {action} ")).map(str::to_string),
        Some(3) => return Err(LinkError::Failing),
        Some(5) => return Err(LinkError::Refused(format!("the tablet has an {} this server does not know: run `{}/{} uninstall` on the tablet, then try again", tool.name, tripletap::DIR, tool.name))),
        _ => None,
    }
    .ok_or_else(|| LinkError::Failed(format!("{} did not {command}: {}", tool.repository, said_err(&out))))?;
    if rstools::result_line(tool.name, &said).is_none() {
        return Err(LinkError::Failed(format!("{} did not say how it went", tool.repository)));
    }
    Ok(said)
}

/// The one sentence for a Rust proxy on the tablet that is not a build this server knows.
pub const UNKNOWN_RUST_PROXY: &str = "the tablet has an rmfakecloud-proxy this server does not know: run `/home/root/rmfakecloud/rmfakecloud-proxy uninstall` on the tablet, then Pair again";

/// The dispatcher that keeps the Rust proxy and points it at this server (`rs-proxy install`).
pub const RS_PROXY_DISPATCHER: u32 = 65;

/// Whether the tablet's interface still holds a device token; None from a dispatcher older than 5. The token itself
/// never leaves the tablet.
async fn has_token(conn: &mut Conn) -> Option<bool> {
    let out = conn.run("token", b"").await.ok()?;
    match out.stdout.trim() {
        "homecloud-link token yes" => Some(true),
        "homecloud-link token no" => Some(false),
        _ => None,
    }
}

/// One file of an integration's client, by its name to the dispatcher, which puts it in its one place.
async fn client_file(conn: &mut Conn, name: &str, body: &[u8]) -> Result<(), LinkError> {
    let out = conn.run(&format!("client-file {name} {}", proxy::sha256(body)), body).await?;
    if out.code != Some(0) || !out.stdout.starts_with("homecloud-link written") {
        return Err(LinkError::Failed(format!("the tablet did not keep {name}: {}", out.stderr.trim().trim_start_matches("homecloud-link: "))));
    }
    Ok(())
}

/// The interface restarted through xovi's start after an install; whether the mods loaded.
async fn restart(conn: &mut Conn, done: &str) -> Result<bool, LinkError> {
    let out = conn.run("restart", b"").await?;
    match out.code {
        Some(0) => match out.stdout.trim().strip_prefix("homecloud-link restarted") {
            Some(said) => mods_loaded(said).map_err(|_| LinkError::Failed(format!("{done}, but the tablet's mods did not load: restart the interface from the device's page"))),
            None => Err(LinkError::Failed("the tablet did not say it restarted its interface".into())),
        },
        Some(3) => Err(LinkError::Failing),
        _ => Err(LinkError::Failed(format!("the tablet did not restart its interface: {}", out.stderr.trim()))),
    }
}

/// rmKeepAwake's own install, repair or uninstall, and its status line after it: what the tablet says, never what
/// was asked. Not installed (3) is refused, as there is nothing to repair or remove.
async fn keepawake_setup(conn: &mut Conn, verb: &str) -> Result<serde_json::Value, LinkError> {
    let out = conn.run(&format!("keepawake-setup {verb}"), b"").await?;
    match out.code {
        Some(0) if out.stdout.trim_end().ends_with(&format!("homecloud-link keepawake {verb} done")) => {}
        Some(3) => return Err(LinkError::Refused("Keep awake is not installed".into())),
        _ => return Err(LinkError::Failed(format!("Keep awake's {verb} did not finish: {}", said_err(&out)))),
    }
    let now = keepawake_status(conn, "status").await?;
    Ok(serde_json::json!({ "keepAwake": now }))
}

/// What Tailscale's install or removal ended in, as its state line says.
fn tailscale_done(verb: &str, now: tailscale::Status) -> Result<serde_json::Value, LinkError> {
    if !now.left.is_empty() {
        let what: Vec<&str> = now
            .left
            .split(',')
            .filter_map(|w| match w {
                "etc" => Some("/etc is without its overlay"),
                "root" => Some("the system partition is still writable"),
                _ => None,
            })
            .collect();
        let tailscale = match now.last.as_str() {
            "running" => format!("Tailscale {} runs", now.version),
            "uninstalled" => "Tailscale is removed".to_string(),
            _ => "Tailscale did not change as asked".to_string(),
        };
        return Err(LinkError::Failed(format!(
            "{tailscale}, but the tablet was not put back as it was: {}. Restart the tablet once to put it back",
            if what.is_empty() { "the tablet did not say what".to_string() } else { what.join(", and ") }
        )));
    }
    match (verb, now.last.as_str()) {
        ("install" | "repair", "running") | ("uninstall", "uninstalled") => Ok(serde_json::json!({ "tailscale": now })),
        ("install" | "repair", "unbooted") => Err(LinkError::Failed(format!("Tailscale {} runs on the tablet, but its boot unit could not be written in /etc/systemd/system: it starts with xovi's start until an install writes it", now.version))),
        ("install", "restored") => Err(LinkError::Failed(format!("Tailscale {} did not keep running on the tablet, so what ran before runs again, as it was", tailscale::VERSION))),
        ("install", "down") => Err(LinkError::Failed(format!("Tailscale {} did not keep running on the tablet, and what ran before did not start again: the tablet is off the tailnet until it does", tailscale::VERSION))),
        _ => Err(LinkError::Failed(format!("Tailscale's {verb} did not finish: the tablet says {}", if now.last.is_empty() { "nothing" } else { &now.last }))),
    }
}

/// rmKeepAwake's `on`, `off` or `status` on the tablet, read from its one status line; a tablet without it says so
/// in the same line, with exit code 3, which is an answer and not a failure.
async fn keepawake_status(conn: &mut Conn, verb: &str) -> Result<keepawake::Status, LinkError> {
    let out = conn.run_for(&format!("keepawake {verb}"), b"", READ_LIMIT).await?;
    let line = out.stdout.lines().rev().find(|l| l.starts_with("rmkeepawake status "));
    match (out.code, line.and_then(keepawake::Status::parse)) {
        (Some(0 | 3), Some(s)) => Ok(s),
        _ => Err(LinkError::Failed(format!("Keep awake did not say its state: {}", said_err(&out)))),
    }
}

/// The packages through which the tablet can be reached: removing Vellum would cut a link that goes over them.
const VELLUM_ROUTE_PACKAGES: &[&str] = &["tailscale"];

/// Of what `vellum-state` lists as installed, the first package the tablet may be reached through. `None` when the
/// read did not answer whole (an exit other than 0, or no head line saying whether Vellum is there): then nothing is
/// known of what Vellum installed.
pub(crate) fn vellum_route_package(code: Option<u32>, said: &str) -> Option<Option<&'static str>> {
    let head = said.lines().next().unwrap_or("");
    let answered = head == "homecloud-link vellum-state present=no" || head.starts_with("homecloud-link vellum-state present=yes ");
    if code != Some(0) || !answered {
        return None;
    }
    let installed: Vec<&str> = said.lines().filter_map(|l| l.strip_prefix("installed ")?.split_whitespace().next()).collect();
    Some(VELLUM_ROUTE_PACKAGES.iter().copied().find(|p| installed.contains(p)))
}

/// What a dispatcher says when the Vellum unit's log has no last line, as one whose log Vellum's uninstall took away.
const UNIT_LOG_LOST: &str = "the Vellum unit ended without saying how";

/// An uninstall whose unit's log went with Vellum's folder, judged by the tablet's system read after it: done when
/// Vellum's program is gone and the interface runs.
pub(crate) fn uninstall_seen(command: &str, system: Option<&std::collections::BTreeMap<String, String>>) -> Result<serde_json::Value, LinkError> {
    let Some(sys) = system else {
        return Err(LinkError::Failed(format!("{command} ended without its log, and the tablet's state could not be read: look on the tablet's page again in a minute")));
    };
    if sys.get("vellum").map(String::as_str) != Some("no") {
        return Err(LinkError::Failed(format!("{command} ended without its log, and Vellum is still on the tablet")));
    }
    // mods is the interface's state: yes or no while it runs (with or without the mods), left out when it does not
    if !matches!(sys.get("mods").map(String::as_str), Some("yes" | "no")) {
        return Err(LinkError::Failed(format!("{command} removed Vellum, and the tablet's interface is not running: start it from this page in a few minutes")));
    }
    Ok(serde_json::json!({ "code": 0, "output": "", "reenable": "", "earlier": false }))
}

/// What the dispatcher said on its standard error, without its own prefix.
fn said_err(out: &Output) -> String {
    out.stderr.trim().trim_start_matches("homecloud-link: ").to_string()
}

/// A tool's output and the dispatcher's own last line after it.
fn split_last(stdout: &str) -> (String, &str) {
    let trimmed = stdout.trim_end();
    match trimmed.rsplit_once('\n') {
        Some((output, last)) => (output.to_string(), last),
        None => (String::new(), trimmed),
    }
}

/// What the dispatcher said of xovi after a start: "yes", "none" (no xovi on the tablet) or "no".
fn mods_loaded(said: &str) -> Result<bool, LinkError> {
    // a word after it says the interface crashed on its way out (Conn notes it)
    match said.split_whitespace().next().unwrap_or("") {
        "yes" => Ok(true),
        "none" => Ok(false),
        _ => Err(LinkError::Failed("the tablet's mods did not load: restart the interface again from this page".into())),
    }
}

/// xovi-tripletap's version when its service is enabled, or empty; None when the tablet did not say.
async fn tripletap_version(conn: &mut Conn) -> Option<String> {
    let out = conn.run("tripletap-version", b"").await.ok()?;
    let v = out.stdout.trim().strip_prefix("homecloud-link tripletap ")?;
    Some(if v == "none" { String::new() } else { v.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-')).take(32).collect() })
}

/// The pairing code, which the pairing patch reads within a second.
async fn write_code(conn: &mut Conn, code: &str) -> Result<(), LinkError> {
    let out = conn.run(&format!("code {code}"), b"").await?;
    if out.code != Some(0) {
        return Err(LinkError::Failed(format!("the tablet did not write the pairing code: {}", out.stderr.trim().trim_start_matches("homecloud-link: "))));
    }
    Ok(())
}

/// Refuses an action that starts the interface while the interface fails by itself; checked first, so nothing is
/// written for nothing, and by the dispatcher again just before it starts the interface.
async fn steady(conn: &mut Conn) -> Result<(), LinkError> {
    let out = conn.run("steady", b"").await?;
    match out.code {
        Some(0) => Ok(()),
        Some(3) => Err(LinkError::Failing),
        _ => Err(LinkError::Failed("the tablet did not say whether its interface runs".into())),
    }
}

/// The `.template` files of the tablet's tar stream, each checked, into `dir`: which were kept, which were refused.
pub fn keep_templates(dir: &Path, tar: &[u8]) -> serde_json::Value {
    let (mut saved, mut refused) = (Vec::new(), Vec::new());
    let files = tar::files(tar);
    if std::fs::create_dir_all(dir).is_err() {
        return serde_json::json!({"saved": saved, "refused": [{"file": dir.display().to_string(), "reason": "the templates folder cannot be made"}]});
    }
    for (file, data) in files {
        let Some(name) = file.strip_suffix(".template").filter(|n| !n.contains('/') && rmapi::templates::valid_name(n)) else {
            refused.push(serde_json::json!({"file": file, "reason": "not a .template file"}));
            continue;
        };
        if let Err(e) = rmapi::templates::validate(&data) {
            refused.push(serde_json::json!({"file": file, "reason": e.to_string()}));
            continue;
        }
        match crate::storage::write_atomic(&dir.join(&file), &data) {
            Ok(()) => saved.push(name.to_string()),
            Err(e) => refused.push(serde_json::json!({"file": file, "reason": e.to_string()})),
        }
    }
    serde_json::json!({"saved": saved, "refused": refused})
}

/// The fonts in a program's Qt resources, each checked as an upload in the Fonts tab is and kept in `dir` when it is
/// one typed text uses. Only names and counts are returned; the program is never written or logged.
pub fn keep_fonts(dir: &Path, program: &[u8]) -> Result<serde_json::Value, String> {
    // each font name once, before anything is unpacked
    let mut seen = std::collections::HashSet::new();
    let fonts = qrc::files(program, |path| {
        let file = path.rsplit('/').next().unwrap_or("");
        crate::pages::font_file_name(file) && seen.insert(file.to_string())
    })?;
    let (mut saved, mut other) = (Vec::new(), 0usize);
    for (path, data) in fonts {
        let file = path.rsplit('/').next().unwrap_or("").to_string();
        match crate::pages::add_font_in(dir, &file, &data) {
            Ok(faces) => saved.push(serde_json::json!({"file": file, "faces": faces.into_iter().map(crate::pages::face_name).collect::<Vec<_>>()})),
            Err(_) => other += 1,
        }
    }
    if !saved.is_empty() {
        crate::pages::reload_fonts();
    }
    Ok(serde_json::json!({"saved": saved, "other": other}))
}

/// The line in `authorized_keys`: the key may only run the dispatcher, with no forwarding and no terminal. Dropbear
/// reads these options; `restrict` is left out because an option Dropbear does not know voids the whole line.
pub fn key_line(device: &str, public_openssh: &str) -> String {
    let tag = tag(device);
    let key: Vec<&str> = public_openssh.split_whitespace().take(2).collect();
    format!("no-port-forwarding,no-agent-forwarding,no-X11-forwarding,no-pty,command=\"{DISPATCHER_PATH} {tag}\" {} {tag}", key.join(" "))
}

/// The fixed commands linking runs over the password connection, with their input: the dispatcher, then the key
/// line in place of an older line of the same tag.
fn install_commands(device: &str, line: &str) -> Vec<(String, String)> {
    let tag = tag(device);
    vec![
        (
            format!("umask 077; mkdir -p /home/root/.homecloud && cat > {DISPATCHER_PATH}.new && chmod 700 {DISPATCHER_PATH}.new && mv {DISPATCHER_PATH}.new {DISPATCHER_PATH}"),
            DISPATCHER.to_string(),
        ),
        (
            format!("umask 077; mkdir -p /home/root/.ssh && touch {KEYS_PATH} && {{ grep -v ' {tag}$' {KEYS_PATH}; [ $? -le 1 ] && cat; }} > {KEYS_PATH}.homecloud && chmod 600 {KEYS_PATH}.homecloud && mv {KEYS_PATH}.homecloud {KEYS_PATH}"),
            format!("{line}\n"),
        ),
    ]
}

/// The tablet's address over USB, where the root password may be used.
pub const USB_ADDRESS: &str = "10.11.99.1";

/// Whether this server's own address is in the tablet's USB network (10.11.99.0/29), as it is when the tablet is
/// cabled to it.
pub fn usb_local(ip: std::net::IpAddr) -> bool {
    // the tests' stand-in tablets listen on the loopback address
    match ip {
        std::net::IpAddr::V4(v4) => {
            let o = v4.octets();
            (o[0], o[1], o[2]) == (10, 11, 99) && o[3] < 8 || cfg!(test) && v4.is_loopback()
        }
        std::net::IpAddr::V6(_) => false,
    }
}

/// Whether this server has the tablet's USB network: the address it would reach 10.11.99.1 from is in it. Nothing is
/// sent; a UDP socket only picks its route.
pub fn usb_network() -> bool {
    let Ok(socket) = std::net::UdpSocket::bind("0.0.0.0:0") else { return false };
    socket.connect((USB_ADDRESS, 22)).is_ok() && socket.local_addr().is_ok_and(|l| usb_local(l.ip()) && !l.ip().is_loopback())
}

/// The one answer of a Check before the tablet proved itself, whatever went wrong.
pub const NOT_PROVEN: &str = "the tablet did not prove itself, so nothing was linked: link it again";

/// Why the root password is not sent, and what to do instead.
pub const PASSWORD_NOT_HERE: &str = "this address is not on your home network: link over Tailscale or USB";
/// How Tailscale SSH says who it is.
const TAILSCALE_SSH: &str = "SSH-2.0-Tailscale";
/// What a Tailscale node is asked before the link writes anything there: its model, and that xochitl and root's home
/// are there. Read only.
pub(crate) const NODE_CHECK: &str = "tr -d '\\000' < /proc/device-tree/model 2>/dev/null; echo; test -x /usr/bin/xochitl && test -d /home/root && echo homecloud-xochitl";

/// Why a Tailscale name was not linked when it does not resolve on this server.
pub fn not_resolved(host: &str) -> String {
    format!("{host} does not resolve here: type the full name from the Tailscale admin console")
}

/// Whether a node's answer to [`NODE_CHECK`] is a reMarkable's: a reMarkable model, xochitl and root's home.
pub fn remarkable_node(said: &str) -> bool {
    let mut lines = said.lines().map(str::trim);
    lines.next().is_some_and(|model| model.starts_with("reMarkable")) && lines.any(|l| l == "homecloud-xochitl")
}

/// Whether `ip`, found for `typed`, is a tailnet node: a Tailscale address, and this server sends to it from a tailnet
/// address of its own on a machine with a Tailscale interface, or the name is a MagicDNS one (`.ts.net`).
pub fn tailnet_node(typed: &str, ip: IpAddr, from: Option<IpAddr>, tailnet_interface: bool) -> bool {
    let magic = magic_name(typed) && typed.parse::<IpAddr>().is_err();
    tailscale(ip) && (magic || tailnet_interface && from.is_some_and(tailscale))
}

/// Whether the 100.x address a typed name or address came to is a tailnet node's: this server is on the tailnet
/// itself, the name typed is a full MagicDNS name, or the tailnet's own resolver (`resolver`, Tailscale's
/// 100.100.100.100) names the address with one, which a carrier's network does not.
pub async fn address_taken(typed: &str, ip: IpAddr, resolver: SocketAddr) -> bool {
    tailnet_node(typed, ip, tailnet::route_from(ip), tailnet::has_tailnet_address())
        || tailscale(ip) && tailnet::reverse_name(ip, resolver).await.as_deref().is_some_and(magic_name)
}

/// A full MagicDNS name: it ends in `.ts.net`, which only a tailnet answers.
pub fn magic_name(name: &str) -> bool {
    let n = name.trim_end_matches('.').to_ascii_lowercase();
    n.ends_with(".ts.net") && n.len() > ".ts.net".len()
}

/// Whether an address is in Tailscale's own IPv6 network (fd7a:115c:a1e0::/48).
pub fn tailscale_v6(ip: IpAddr) -> bool {
    matches!(ip, IpAddr::V6(v6) if v6.segments()[..3] == [0xfd7a, 0x115c, 0xa1e0])
}

/// A typed 100.x address the tailnet's resolver does not name.
pub const TYPE_THE_NAME: &str = "Type the tablet's Tailscale name instead.";
/// An address, or a name, outside Tailscale's.
pub const NOT_TAILSCALE: &str = "That is not a Tailscale address: type the tablet's Tailscale name.";
/// Why Tailscale SSH did not let this server in.
pub const TAILSCALE_NOT_ALLOWED: &str = "Tailscale SSH did not let this server in: allow its node as root in the tailnet's SSH rules";
/// How long a login over Tailscale SSH may wait, as one waiting for an approval does.
const TAILSCALE_WAIT: Duration = Duration::from_secs(if cfg!(test) { 2 } else { 15 });
/// How long a login Tailscale holds for the owner's approval waits for it, once Tailscale has given its link.
const TAILSCALE_APPROVAL: Duration = Duration::from_secs(if cfg!(test) { 4 } else { 600 });

/// Tailscale's approval link in what its SSH server said before the login: only an https link to Tailscale's own
/// login host.
/// Waits for a login with no credentials, `asked` (whether it was let in), that Tailscale may hold for the owner's
/// approval: `banner` is what Tailscale has said so far. Its approval link goes to `seen` once, as soon as it comes;
/// then the login waits up to [`TAILSCALE_APPROVAL`], else up to [`TAILSCALE_WAIT`].
async fn approved(asked: impl std::future::Future<Output = bool>, banner: &Mutex<String>, seen: &(dyn Fn(String) + Send + Sync)) -> Result<(), LinkError> {
    tokio::pin!(asked);
    let began = tokio::time::Instant::now();
    let mut approval: Option<String> = None;
    loop {
        let limit = if approval.is_some() { TAILSCALE_APPROVAL } else { TAILSCALE_WAIT };
        if began.elapsed() >= limit {
            break;
        }
        tokio::select! {
            let_in = &mut asked => {
                if let_in {
                    return Ok(());
                }
                break;
            }
            () = tokio::time::sleep(Duration::from_millis(200)) => {
                if approval.is_none() {
                    approval = tailscale_approval(&banner.lock());
                    if let Some(url) = &approval {
                        seen(url.clone());
                    }
                }
            }
        }
    }
    let approval = approval.or_else(|| tailscale_approval(&banner.lock()));
    Err(approval.map_or(LinkError::Refused(TAILSCALE_NOT_ALLOWED.into()), LinkError::TailscaleApproval))
}

pub fn tailscale_approval(banner: &str) -> Option<String> {
    banner
        .split_whitespace()
        .find(|w| w.starts_with("https://login.tailscale.com/"))
        .map(|w| w.trim_end_matches(['.', ',', ')']).chars().filter(|c| c.is_ascii_graphic()).take(300).collect())
}

/// Whether the root password may go to `peer` on the home network from `local`, this server's own end of the
/// connection: `home::home_address` on the address the connection reached, with what this server sees of its own
/// networks (`RM_HOME_NETWORKS`, else its route table; in a container without the setting, which cannot see the home
/// network, the address as private only, and the page says so).
pub fn home_network(local: SocketAddr, peer: SocketAddr) -> bool {
    // the tests' stand-in tablets listen on the loopback address
    if cfg!(test) && local.ip().is_loopback() && peer.ip().is_loopback() {
        return true;
    }
    home::home_check(peer.ip()).is_ok()
}

/// The tries of the last minute: when, by which account ("" for one counted by address alone), at which tablet.
static TRIES: Mutex<Vec<(std::time::Instant, String, String)>> = Mutex::new(Vec::new());
const TRIES_PER_MINUTE: usize = 5;

/// Counts a try, or refuses it when the account or the target had their tries this minute.
fn tried(account: &str, target: String) -> Result<(), LinkError> {
    let now = std::time::Instant::now();
    let mut tries = TRIES.lock();
    tries.retain(|(at, _, _)| now.duration_since(*at) < Duration::from_secs(60));
    let by_account = !account.is_empty() && tries.iter().filter(|(_, a, _)| a == account).count() >= TRIES_PER_MINUTE;
    if by_account || tries.iter().filter(|(_, _, t)| *t == target).count() >= TRIES_PER_MINUTE {
        return Err(LinkError::Refused("too many tries in a minute: wait a minute, then try again".into()));
    }
    tries.push((now, account.to_string(), target));
    Ok(())
}

/// A few tries a minute: per account and per tablet as typed, so the link's forms cannot scan a network or guess a
/// password. Each try counts, whatever came of it.
pub fn tries_left(account: &str, target: &str) -> Result<(), LinkError> {
    let target = parse_address(target).map(|(h, _)| h.to_ascii_lowercase()).unwrap_or_else(|_| target.trim().to_ascii_lowercase());
    tried(account, target)
}

/// The same per address a name was looked up to, so other spellings of one tablet (its name, its address, the
/// address in another form) share their tries.
pub fn address_tries_left(ip: IpAddr) -> Result<(), LinkError> {
    // the tests' stand-in tablets all listen on the loopback address
    if cfg!(test) && ip.is_loopback() {
        return Ok(());
    }
    tried("", format!("address {}", ip.to_canonical()))
}

/// Whether an address is the tablet's over USB (with or without the SSH port).
pub fn over_usb(address: &str) -> bool {
    let a = address.trim();
    // the tests' stand-in tablets listen on the loopback address
    a == USB_ADDRESS || a == format!("{USB_ADDRESS}:22") || (cfg!(test) && a.starts_with("127.0.0.1:"))
}

/// Whether the page sent the host key the password would go to: the fingerprint it read is this record's candidate
/// key's.
pub fn key_confirmed(info: &LinkInfo, read: &str) -> bool {
    !info.host_key.is_empty() && !read.is_empty() && fingerprint(&info.host_key) == read
}

/// The host key as people compare it: `SHA256:...`.
pub fn fingerprint(host_key: &str) -> String {
    PublicKey::from_openssh(host_key).map(|k| k.fingerprint(HashAlg::Sha256).to_string()).unwrap_or_default()
}
