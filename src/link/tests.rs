//! The link against an SSH server in this process that plays the tablet: Dropbear's greeting, a root password, the
//! key the link installs, and the dispatcher's actions for that key (or, to test the check, any command).

use super::*;
use russh::server::{self, Auth, Msg, Session};
use russh::{Channel, ChannelId};
use std::collections::HashMap;

const PASSWORD: &str = "correct-horse-battery";

#[derive(Default)]
struct State {
    /// Tailscale SSH: lets root in with no credentials
    none: bool,
    /// what the SSH server says before a login (Tailscale's approval link)
    banner: Option<String>,
    /// what `tailnet-ssh on` says when run from a root shell
    tailnet_on: String,
    /// the input of a write is lost on the way, as BusyBox's head without -c lost it
    lose_input: bool,
    /// what the dispatcher says of xovi after a start: "" for yes, or "no", or "none"
    mods: &'static str,
    /// the keys the tablet takes, as the install command wrote them
    keys: Vec<PublicKey>,
    /// every command run with the password, and its input
    ran: Vec<(String, String)>,
    /// the patches the dispatcher wrote, by name
    patches: Vec<(String, String)>,
    /// the files the link removed
    removed: Vec<String>,
    /// pieces changed on the tablet by hand: their name in `pieces` and the sum the tablet says
    hand: Vec<(String, String)>,
    /// the interface fails by itself right now
    failing: bool,
    /// the tablet's software, when not 3.29.1.0, and how a trial ends ("worked", "putback"), with the trial commands run
    version: Option<String>,
    trial_ends: &'static str,
    trials: Vec<String>,
    /// automatic updates switched off, and the switch's runs
    updates_off: bool,
    updates_runs: u32,
    /// the tablet reboots in the middle of a restart: its session ends without an exit status
    reboots: bool,
    /// the interface crashes on its way out at the next restart (and is started again)
    crashes: bool,
    /// triple-tap's files the dispatcher kept, and its version once installed
    tripletap_files: Vec<String>,
    tripletap: String,
    /// the integrations' client files the dispatcher kept, by name with their content, and whether AppLoad is missing
    clients: Vec<(String, Vec<u8>)>,
    vellum: Vec<String>,
    /// the session of the next Vellum write ends without an exit status, as a dropped link does; then vellum-log runs
    drops_vellum: bool,

    /// what vellum-reenable says of the interface after it, and of a take back (running and none when empty)
    reenable_ui: &'static str,
    reenable_back: &'static str,
    /// the uninstall's unit log went with Vellum's folder, as on dispatchers before 78
    uninstall_log_lost: bool,
    /// vellum-state fails, as when the tablet can not read it
    vellum_state_fails: bool,
    /// more lines of vellum-state, such as a package installed
    vellum_state_extra: &'static str,
    vellum_logs: u32,
    no_appload: bool,
    restarted: u32,
    /// the pairing code written, and the address the proxy was installed for
    code: String,
    proxy: String,
    /// rmfakecloud-proxy-rs on the tablet, as `pieces` says its version (empty: not there), whether it is a build the
    /// dispatcher pins, and whether its install restarts the interface
    proxyrs: &'static str,
    proxyrs_unknown: bool,
    proxyrs_restarts: bool,
    /// its install fails midway, and the dispatcher puts its settings before back
    proxyrs_fails: bool,
    /// rmTripletap on the tablet, as `pieces` says its version (empty: not there); the pinned builds the link
    /// kept (`rs-file`), by name; and every rs-proxy and rs-tripletap command that ran
    tripletaprs: &'static str,
    rs_files: Vec<String>,
    rs_ran: Vec<String>,
    /// the other link keys in authorized_keys, by their tags' ids
    link_keys: Vec<String>,
    /// the sha256 of the proxy's installer on the tablet, and whether one was written
    installer: String,
    installer_written: bool,
    /// the secret a pasted command left on the tablet, which `proof` gives back once as its sha256
    proof: Option<String>,
    /// password logins tried
    passwords: u32,
    /// root has no password login, as on a device that only takes keys
    keys_only: bool,
    /// a Tailscale node that is not a reMarkable: another model, no xochitl
    not_a_tablet: bool,
    /// the dispatcher refuses a put back at once, before it reads its input, with this message
    refuse_restore: Option<&'static str>,
    /// the backup's one document holds this many bytes, more than an SSH window
    backup_pad: usize,
    /// the tablet takes a put back's input this many bytes at a time and then stops reading
    restore_stops_after: Option<usize>,
    /// the dispatcher refuses Tailscale's programs at once, before it reads them, with this message
    refuse_tailscale: Option<&'static str>,
    /// the tablet takes this many bytes of Tailscale's programs and then stops reading
    tailscale_stops_after: Option<usize>,
    /// logins with the link's key
    logins: u32,
    /// rmKeepAwake on the tablet: its version (empty: not installed), its switch, whether it needs its repair, and
    /// whether a program for its install was sent
    keepawake: String,
    keepawake_on: bool,
    keepawake_repair: bool,
    keepawake_sent: bool,
    /// Tailscale on the tablet: the link's own version, "vellum" for Vellum's, empty for none; whether its programs
    /// were sent; whether its daemon fails to start; and whether the link drops during its setup
    tailscale: String,
    tailscale_sent: bool,
    tailscale_down: bool,
    /// Tailscale's boot unit cannot be written; and how many re-applies of it ran.
    tailscale_unbooted: bool,
    tailscale_repairs: usize,
    drops_tailscale: bool,
}

#[derive(Clone)]
struct Tablet {
    state: Arc<Mutex<State>>,
    /// the key runs any command, as if authorized_keys had no forced command
    unforced: bool,
    /// the dispatcher's version it answers with
    dispatcher: u32,
    by_key: bool,
    pending: HashMap<ChannelId, (String, Vec<u8>)>,
}

impl Tablet {
    fn answer(&mut self, command: &str, input: &[u8]) -> (u32, Vec<u8>, String) {
        let (code, out, err) = self.answer_text(command, input);
        if self.by_key && !self.unforced && command == "program" {
            // a made-up program: a free font standing in for the owner's copy, and a font typed text does not use
            let stand_in = std::fs::read(format!("{}/tests/fixtures/fonts/IBMPlexSans-Medium.ttf", env!("CARGO_MANIFEST_DIR"))).unwrap();
            return (0, super::qrc::tests::program(&[("reMarkableSans-Regular.ttf", &stand_in, 4), ("Icons.ttf", b"not a font", 0), ("main.qml", b"x", 0)]), String::new());
        }
        if self.by_key && !self.unforced && command == "files-get" {
            self.state.lock().ran.push((command.to_string(), String::from_utf8_lossy(input).into_owned()));
            return if input.starts_with(b"/home/root/big\n") {
                (0, vec![7u8; 600 << 20], String::new())
            } else if input == b"/home/root/.config/remarkable/xochitl.conf\n\n" {
                (7, Vec::new(), "homecloud-link: it holds a cloud token: confirm to download it".into())
            } else {
                (0, b"\x00binary\xff".to_vec(), String::new())
            };
        }
        if self.by_key && !self.unforced && command == "backup" {
            let pad = self.state.lock().backup_pad;
            let mut t = super::tar::tests::entry("./.local/share/remarkable/xochitl/aaaa-1111.metadata", b'0', b"{}");
            if pad > 0 {
                t.extend(super::tar::tests::entry("./.local/share/remarkable/xochitl/aaaa-1111.pdf", b'0', &vec![7u8; pad]));
            }
            t.extend(super::tar::tests::entry("./.config/remarkable/xochitl.conf", b'0', b"[General]\nUserToken=CHANGE_ME\n"));
            t.extend(vec![0u8; 1024]);
            return (0, t, String::new());
        }
        if self.by_key && !self.unforced && command == "templates" {
            let mut t = super::tar::tests::entry("Lines.template", b'0', TEMPLATE.as_bytes());
            t.extend(super::tar::tests::entry("Broken.template", b'0', b"not a template"));
            t.extend(super::tar::tests::entry("notes.txt", b'0', b"x"));
            t.extend(vec![0u8; 1024]);
            return (0, t, String::new());
        }
        (code, out.into_bytes(), err)
    }

    fn answer_text(&mut self, command: &str, input: &[u8]) -> (u32, String, String) {
        if self.by_key && !self.unforced {
            return match command {
                "proof" => match self.state.lock().proof.take() {
                    Some(p) => (0, format!("homecloud-link proof {}\n", super::proxy::sha256(format!("{p}\n").as_bytes())), String::new()),
                    None => (0, "homecloud-link proof none\n".into(), String::new()),
                },
                "status" => {
                    let version = self.state.lock().version.clone().unwrap_or_else(|| "3.29.1.0".into());
                    (0, format!("homecloud-link ok {version} {} reMarkable Chiappa\n", self.dispatcher), String::new())
                }
                c if c.starts_with("trial ") => {
                    let mut st = self.state.lock();
                    st.trials.push(c.to_string());
                    match c {
                        "trial begin" => (0, "homecloud-link trial begun\n".into(), String::new()),
                        _ => {
                            st.restarted += u32::from(c == "trial restart");
                            (0, format!("homecloud-link trial {} yes\n", if st.trial_ends.is_empty() { "worked" } else { st.trial_ends }), String::new())
                        }
                    }
                }
                c if c.starts_with("tailnet-ssh ") => {
                    let on = c == "tailnet-ssh on" || (c == "tailnet-ssh state" && self.state.lock().ran.iter().rev().find(|(r, _)| r.starts_with("tailnet-ssh o")).is_some_and(|(r, _)| r == "tailnet-ssh on"));
                    if c != "tailnet-ssh state" {
                        self.state.lock().ran.push((c.to_string(), String::new()));
                    }
                    if on {
                        (0, "homecloud-link tailnet-ssh hook=yes unit=active address=100.100.1.2:2222\n".into(), String::new())
                    } else {
                        (0, "homecloud-link tailnet-ssh hook=no unit=inactive address=100.100.1.2:2222\n".into(), String::new())
                    }
                }
                "os-state" => (0, "homecloud-link os-state os=3.29.1.0 active=/dev/mmcblk0p3 next=/dev/mmcblk0p3 pending=0 other=2 install=none hw=chiappa/1.0 boot=1111111111111111111111111111111111111111111111111111111111111111 battery=76/1\n".into(), String::new()),
                "os-check 2" => (0, "homecloud-link os-check slot=2 fsck=ok version=3.28.0.2 boot=2222222222222222222222222222222222222222222222222222222222222222\n".into(), String::new()),
                "os-done" => (0, "log Software updated\nhomecloud-link os-done result=done slot=2 pending=1 version=3.30.0.1 boot=2222222222222222222222222222222222222222222222222222222222222222\n".into(), String::new()),
                c if c.starts_with("os-") => {
                    let mut st = self.state.lock();
                    st.ran.push((c.to_string(), String::from_utf8_lossy(input).into_owned()));
                    match c {
                        c if c.starts_with("os-switch 2") => (0, "homecloud-link os-switch code=0 next=/dev/mmcblk0p2\n".into(), String::new()),
                        c if c == "os-check 3" || c.starts_with("os-switch 3") => (4, String::new(), "homecloud-link: that slot already starts next".into()),
                        c if c.starts_with("os-install ") => (0, "homecloud-link os-install started slot=2\n".into(), String::new()),
                        _ => (2, String::new(), "homecloud-link: unknown".into()),
                    }
                }
                "files-list" => (0, "homecloud-link files\nf 3 1797404345 b.txt\nd 4096 1797404345 Zeta\nd 4096 1797404345 alpha\nl 9 1797404345 out\nf 1 1 bad/name\nnot a line\n".into(), String::new()),
                c if c.starts_with("files-") => {
                    let mut st = self.state.lock();
                    st.ran.push((c.to_string(), String::from_utf8_lossy(input).into_owned()));
                    if input.starts_with(b"/etc/") {
                        return (2, String::new(), "homecloud-link: only files under /home/root are written".into());
                    }
                    let action = c.split(' ').next().unwrap_or(c);
                    let said = if action == "files-put" { format!(" {}", input.len() - input.iter().position(|b| *b == b'\n').unwrap() - 1) } else { String::new() };
                    (0, format!("homecloud-link {action}{said}\n"), String::new())
                }
                "backup-size" => (0, "homecloud-link backup-size used=4 free=100000\n".into(), String::new()),
                "replaced-list" => (0, "homecloud-link replaced\nswap pending\nr 20261217T180000Z.42 3 2048\nr ../x 1 1\nr 20261216T180000Z.7 x 1\n".into(), String::new()),
                "swap-finish" => (0, "homecloud-link swap-finish done\n".into(), String::new()),
                c if c.starts_with("replaced-restore ") => {
                    self.state.lock().ran.push((c.to_string(), String::new()));
                    (0, "homecloud-link replaced-restore code=0 replaced=20261217T190000Z.43 mods=yes\n".into(), String::new())
                }
                "conf-read" => (
                    0,
                    "homecloud-link conf\nset General AutoUpdate=true\nhidden General UserToken\nset General WebInterfaceEnabled=false\nset Wifi on=true\ncopy xochitl.conf.20261217T165439Z.92184\ncopy xochitl.conf.20261217T170202Z.1762\ncopy ../x\n".into(),
                    String::new(),
                ),
                c if c.starts_with("conf-set ") || c.starts_with("conf-restore ") || c.starts_with("restore ") => {
                    let mut st = self.state.lock();
                    st.ran.push((c.to_string(), String::from_utf8_lossy(input).into_owned()));
                    if st.failing {
                        return (3, String::new(), "homecloud-link: the interface fails by itself".into());
                    }
                    st.restarted += 1;
                    let verb = c.split(' ').next().unwrap();
                    let said = if verb == "restore" { "code=0 mods=yes".to_string() } else { "backup=xochitl.conf.20261217T180000Z.7 mods=yes".to_string() };
                    (0, format!("homecloud-link {verb} {said}\n"), String::new())
                }
                "unlink" => {
                    self.state.lock().keys.clear();
                    (0, "homecloud-link unlinked\n".into(), String::new())
                }
                "stock" | "hashtab-rebuild" | "xovi-debug" | "vellum-reenable" | "vellum-uninstall keep" | "vellum-uninstall all" => {
                    self.state.lock().ran.push((command.to_string(), String::new()));
                    match command {
                        "stock" => (0, "homecloud-link stock running\n".into(), String::new()),
                        "hashtab-rebuild" => (0, "[qtrb] hashtab saved\nhomecloud-link hashtab-rebuild code=0 yes\n".into(), String::new()),
                        "xovi-debug" => (0, "xovi: loaded\nhomecloud-link xovi-debug code=124 yes\n".into(), String::new()),
                        "vellum-reenable" => {
                            let st = self.state.lock();
                            let (ui, back) = (if st.reenable_ui.is_empty() { "running" } else { st.reenable_ui }, if st.reenable_back.is_empty() { "none" } else { st.reenable_back });
                            (0, format!("reenabled\nhomecloud-link reenable ok\nhomecloud-link vellum vellum-reenable  code=0 ui={ui} back={back}\n"), String::new())
                        }
                        _ if self.state.lock().uninstall_log_lost => (4, String::new(), "cat: can't open '/home/root/.vellum/state/homecloud-vellum.log': No such file or directory\nhomecloud-link: the Vellum unit ended without saying how\n".into()),
                        _ => (0, format!("removed\nhomecloud-link vellum vellum-uninstall {} code=0 ui=running\n", &command[17..]), String::new()),
                    }
                }
                "unpair" => {
                    self.state.lock().ran.push((command.to_string(), String::new()));
                    (0, "homecloud-link unpaired yes\n".into(), String::new())
                }
                c if c.starts_with("sleep-screen ") => {
                    let word = &c[13..];
                    self.state.lock().ran.push((c.to_string(), super::proxy::sha256(input)));
                    if word != "reset" && word != super::proxy::sha256(input) {
                        return (4, String::new(), "homecloud-link: the file did not arrive whole\n".into());
                    }
                    (0, format!("homecloud-link sleep-screen {} yes\n", if word == "reset" { "reset" } else { super::SLEEP_SCREEN }), String::new())
                }
                "steady" => match self.state.lock().failing {
                    true => (3, String::new(), "homecloud-link: the interface is failing by itself\n".into()),
                    false => (0, "homecloud-link steady\n".into(), String::new()),
                },
                "restart" => {
                    let mut st = self.state.lock();
                    if st.failing {
                        return (3, String::new(), "homecloud-link: the interface is failing by itself\n".into());
                    }
                    st.restarted += 1;
                    let crashed = if std::mem::take(&mut st.crashes) { " crashed" } else { "" };
                    (0, format!("homecloud-link restarted {}{crashed}\n", if st.mods.is_empty() { "yes" } else { st.mods }), String::new())
                }
                "token" => (0, "homecloud-link token yes\n".into(), String::new()),
                c if c.starts_with("tripletap-file ") => {
                    let name = c.split(' ').nth(1).unwrap_or("").to_string();
                    self.state.lock().tripletap_files.push(name.clone());
                    (0, format!("homecloud-link written /home/root/xovi-tripletap/{name}\n"), String::new())
                }
                c if c.starts_with("client-file ") => {
                    let mut st = self.state.lock();
                    let name = c.split(' ').nth(1).unwrap_or("").to_string();
                    let input = if st.lose_input { &b""[..] } else { input };
                    if c.split(' ').nth(2) != Some(super::proxy::sha256(input).as_str()) {
                        return (4, String::new(), format!("homecloud-link: {name} did not arrive whole; the old file stays\n"));
                    }
                    if st.no_appload && ["manifest.json", "icon.png", "resources.rcc"].iter().any(|f| name == format!("rmpaprika/{f}")) {
                        return (1, String::new(), "homecloud-link: AppLoad is not installed\n".into());
                    }
                    st.clients.retain(|(n, _)| *n != name);
                    st.clients.push((name.clone(), input.to_vec()));
                    (0, format!("homecloud-link written /home/root/{name}\n"), String::new())
                }
                "clients" => {
                    let st = self.state.lock();
                    let sum = |name: &str| st.clients.iter().find(|(n, _)| n == name).map_or("none".to_string(), |(_, b)| super::proxy::sha256(b));
                    (0, format!("homecloud-link clients {} {} {}\n", sum("rmobsidian/rmobsidian-3.29.qmd"), sum("rmpaprika/manifest.json"), sum("rmpaprika/rmpaprika-sidebar-3.29.qmd")), String::new())
                }
                c if c.starts_with("keepawake ") => {
                    let mut st = self.state.lock();
                    if st.keepawake.is_empty() {
                        return (3, "rmkeepawake status installed=no switch=off holding=no reasons=none until=0 poked=0\n".into(), String::new());
                    }
                    match c {
                        "keepawake on" => st.keepawake_on = true,
                        "keepawake off" => st.keepawake_on = false,
                        _ => {}
                    }
                    let (sw, held, why) = if st.keepawake_on { ("on", "yes", "switch") } else { ("off", "no", "none") };
                    let repair = if st.keepawake_repair { "needed" } else { "no" };
                    (0, format!("rmkeepawake status version={} installed=yes unit=yes enabled=yes active=yes repair={repair} switch={sw} holding={held} reasons={why} until=0 poked=0 pen=event2\n", st.keepawake), String::new())
                }
                c if c.starts_with("keepawake-file ") => {
                    let mut st = self.state.lock();
                    if c.trim_start_matches("keepawake-file ") != super::proxy::sha256(input) {
                        return (4, String::new(), "homecloud-link: the program did not arrive whole; the old file stays\n".into());
                    }
                    st.keepawake_sent = true;
                    (0, "homecloud-link written /home/root/.homecloud/rmkeepawake.new\n".into(), String::new())
                }
                c if c.starts_with("keepawake-setup ") => {
                    let mut st = self.state.lock();
                    let verb = c.trim_start_matches("keepawake-setup ");
                    match verb {
                        "install" if !std::mem::take(&mut st.keepawake_sent) => return (1, String::new(), "homecloud-link: Keep awake's program was not sent\n".into()),
                        "install" => st.keepawake = "0.1.0".into(),
                        _ if st.keepawake.is_empty() => return (3, String::new(), "homecloud-link: Keep awake is not installed\n".into()),
                        "repair" => st.keepawake_repair = false,
                        _ => {
                            st.keepawake.clear();
                            st.keepawake_on = false;
                        }
                    }
                    let done = match verb { "install" => "installed", "repair" => "repaired", _ => "uninstalled" };
                    (0, format!("rmkeepawake {done} restart=no\nhomecloud-link keepawake {verb} done\n"), String::new())
                }
                c if c.starts_with("tailscale-file ") => {
                    let mut st = self.state.lock();
                    if c.trim_start_matches("tailscale-file ") != super::tailscale::SHA256_ARM64 {
                        return (2, String::new(), "homecloud-link: not a word of the link\n".into());
                    }
                    st.tailscale_sent = true;
                    (0, format!("homecloud-link written /home/root/.homecloud/tailscale/new version={}\n", super::tailscale::VERSION), String::new())
                }
                c if c.starts_with("tailscale-setup ") => {
                    let mut st = self.state.lock();
                    let ours = !st.tailscale.is_empty() && st.tailscale != "vellum";
                    let last = match c.trim_start_matches("tailscale-setup ") {
                        "state" => String::new(),
                        "install" if !std::mem::take(&mut st.tailscale_sent) => return (1, String::new(), "homecloud-link: Tailscale's programs were not sent, or do not run\n".into()),
                        "install" => {
                            st.tailscale = super::tailscale::VERSION.into();
                            if st.tailscale_down { "down".into() } else if st.tailscale_unbooted { "unbooted".into() } else { "running".into() }
                        }
                        _ if !ours => return (3, String::new(), "homecloud-link: Tailscale is not installed\n".into()),
                        "repair" => {
                            st.tailscale_repairs += 1;
                            if st.tailscale_down { "down".into() } else if st.tailscale_unbooted { "unbooted".into() } else { "running".into() }
                        }
                        _ => {
                            st.tailscale.clear();
                            "uninstalled".into()
                        }
                    };
                    let ours = !st.tailscale.is_empty() && st.tailscale != "vellum";
                    let active = if ours && !st.tailscale_down { "active" } else { "inactive" };
                    let last = if last.is_empty() && ours { "running".to_string() } else { last };
                    let boot = if ours && !st.tailscale_unbooted { "yes" } else { "no" };
                    let said = format!("homecloud-link tailscale-setup state version={} active={active} boot={boot} last={last}\n", if ours { st.tailscale.as_str() } else { "none" });
                    (if matches!(last.as_str(), "down" | "unbooted") { 1 } else { 0 }, said, String::new())
                }
                "tripletap-version" => {
                    let st = self.state.lock();
                    (0, format!("homecloud-link tripletap {}\n", if st.tripletap.is_empty() { "none" } else { &st.tripletap }), String::new())
                }
                c if c.starts_with("tripletap ") => {
                    let mut st = self.state.lock();
                    if st.failing {
                        return (3, String::new(), "homecloud-link: the interface is failing by itself\n".into());
                    }
                    st.tripletap = c.trim_start_matches("tripletap ").to_string();
                    st.restarted += 1;
                    (0, "homecloud-link tripletap installed yes\n".into(), String::new())
                }
                "installed" => {
                    let st = self.state.lock();
                    (0, format!("homecloud-link installed {}\n", if st.installer.is_empty() { "none" } else { &st.installer }), String::new())
                }
                c if c.starts_with("installer ") => {
                    let mut st = self.state.lock();
                    let got = if st.lose_input { super::proxy::sha256(b"") } else { super::proxy::sha256(input) };
                    if got != c.trim_start_matches("installer ") {
                        return (4, String::new(), "homecloud-link: the installer did not arrive whole; the old file stays\n".into());
                    }
                    st.installer = got;
                    st.installer_written = true;
                    (0, "homecloud-link written /home/root/rmfakecloud/install.sh\n".into(), String::new())
                }
                c if c.starts_with("code ") => {
                    self.state.lock().code = c.trim_start_matches("code ").to_string();
                    (0, "homecloud-link written /home/root/.config/homecloud/pair-code\n".into(), String::new())
                }
                c if c.starts_with("rs-file ") => {
                    let name = c.split(' ').nth(1).unwrap_or("").to_string();
                    let mut st = self.state.lock();
                    if st.lose_input || input.is_empty() {
                        return (4, String::new(), format!("homecloud-link: /home/root/.homecloud/rs/{name} did not arrive whole; the old file stays\n"));
                    }
                    st.rs_files.push(name.clone());
                    (0, format!("homecloud-link written /home/root/.homecloud/rs/{name}\n"), String::new())
                }
                c if c.starts_with("rs-proxy ") => {
                    let mut st = self.state.lock();
                    let verb = c.split(' ').nth(1).unwrap_or("");
                    // the build the link kept installs itself; else the one in place runs
                    let kept = verb == "install" && st.rs_files.iter().any(|f| f == "rmfakecloud-proxy");
                    if !kept && st.proxyrs.is_empty() {
                        return (1, String::new(), "homecloud-link: rmfakecloud-proxy-rs is not on the tablet\n".into());
                    }
                    if !kept && st.proxyrs_unknown {
                        return (5, String::new(), "homecloud-link: the tablet's rmfakecloud-proxy is not a build this server knows\n".into());
                    }
                    if st.failing {
                        return (3, String::new(), "homecloud-link: the interface is failing by itself\n".into());
                    }
                    if st.proxyrs_fails {
                        return (4, String::new(), "writing /etc/hosts failed\nhomecloud-link: the cloud proxy's settings before were put back\n".into());
                    }
                    st.rs_ran.push(c.to_string());
                    let mods = if st.mods.is_empty() { "yes" } else { st.mods };
                    let said = match verb {
                        "install" => {
                            st.proxy = c.trim_start_matches("rs-proxy install ").to_string();
                            // over the Go proxy its names and authorities change: it restarts the interface
                            let restart = if kept || st.proxyrs_restarts { st.restarted += 1; "done" } else { "no" };
                            st.rs_files.retain(|f| f != "rmfakecloud-proxy");
                            if kept {
                                st.proxyrs = "1.0.0";
                                st.installer = String::new();
                            }
                            format!("installed upstream={} restart={restart}", st.proxy)
                        }
                        "repair" => {
                            st.proxyrs = st.proxyrs.trim_end_matches("+repair");
                            st.restarted += 1;
                            "repaired restart=done".to_string()
                        }
                        _ => {
                            st.proxyrs = "";
                            "uninstalled restart=no".to_string()
                        }
                    };
                    (0, format!("homecloud-link rs-proxy rmfakecloud-proxy {said} mods={mods}\n"), String::new())
                }
                c if c.starts_with("rs-tripletap ") => {
                    let mut st = self.state.lock();
                    let verb = c.split(' ').nth(1).unwrap_or("");
                    let kept = verb == "install" && st.rs_files.iter().any(|f| f == "xovi-tripletap");
                    if !kept && st.tripletaprs.is_empty() {
                        return (1, String::new(), "homecloud-link: rmTripletap is not on the tablet\n".into());
                    }
                    st.rs_ran.push(c.to_string());
                    let word = match verb {
                        "install" => {
                            st.rs_files.retain(|f| f != "xovi-tripletap");
                            if kept {
                                st.tripletaprs = "1.0.0";
                            }
                            "installed"
                        }
                        "repair" => {
                            st.tripletaprs = st.tripletaprs.trim_end_matches("+repair");
                            "repaired"
                        }
                        _ => {
                            st.tripletaprs = "";
                            "uninstalled"
                        }
                    };
                    (0, format!("homecloud-link rs-tripletap xovi-tripletap {word} restart=no\n"), String::new())
                }
                c if c.starts_with("proxy ") => {
                    let mut st = self.state.lock();
                    if !st.proxyrs.is_empty() {
                        return (5, String::new(), "homecloud-link: rmfakecloud-proxy-rs is on the tablet: the Go proxy does not replace it\n".into());
                    }
                    if st.failing {
                        return (3, String::new(), "homecloud-link: the interface is failing by itself\n".into());
                    }
                    st.proxy = c.trim_start_matches("proxy ").to_string();
                    // the installer's own start, then xovi's
                    st.restarted += 2;
                    (0, format!("homecloud-link proxy installed {}\n", if st.mods.is_empty() { "yes" } else { st.mods }), String::new())
                }
                c if c.starts_with("updates ") => {
                    let mut st = self.state.lock();
                    st.updates_runs += 1;
                    st.updates_off = c == "updates off";
                    let (word, engine) = if st.updates_off { ("off", "inactive") } else { ("on", "active") };
                    (0, format!("homecloud-link updates autoupdate={word} engine={engine} backup=/home/root/.homecloud/backup/xochitl.conf.20260101T000000Z.1\n"), String::new())
                }
                "system" if self.state.lock().updates_off => (0, "homecloud-link system os=3.29.1.0 autoupdate=off engine=inactive\n".into(), String::new()),
                "converter-remove" => {
                    self.state.lock().removed.push("rm-convert".into());
                    (0, "homecloud-link removed rm-convert\n".into(), String::new())
                }
                "facts" => (0, "homecloud-link facts battery=76/1 clock=1800000000 home-free=2048000 starts=2 clear-in=90\n".into(), String::new()),
                "vellum-state" if self.state.lock().vellum_state_fails => (1, String::new(), "homecloud-link: busy\n".into()),
                "vellum-state" => (0, format!("homecloud-link vellum-state present=yes os=3.29.1.0 osver=3.29.1.0 arch=aarch64 machine=x reenable=ok\ninstalled demo 1.0.0-r1\n{}", self.state.lock().vellum_state_extra), String::new()),
                "vellum-log" => (0, "vellum says add demo\nhomecloud-link vellum-log running=no code=0\n".into(), String::new()),
                c if c.starts_with("vellum-") => {
                    self.state.lock().vellum.push(c.to_string());
                    (0, format!("vellum says {c}\nhomecloud-link vellum {c} code=0 ui=running\n"), String::new())
                }
                "configs" => {
                    let st = self.state.lock();
                    let mut said = "homecloud-link configs".to_string();
                    for c in super::CLIENTS {
                        let qml = st.clients.iter().rev().find(|(n, _)| *n == format!("{c}/config.qml")).map(|(_, b)| String::from_utf8_lossy(b).to_string());
                        let field = |q: &str, k: &str| q.lines().find_map(|l| l.trim().strip_prefix(&format!("property string {k}: \"")).map(|r| r.trim_end_matches('"').to_string()));
                        said += &match qml {
                            Some(q) => format!(" {c}={},{}", field(&q, "url").unwrap_or("none".into()), field(&q, "token").map_or("none".into(), |t| super::proxy::sha256(t.as_bytes()))),
                            None => format!(" {c}=none"),
                        };
                    }
                    (0, said + "\n", String::new())
                }
                "system" => (0, "homecloud-link system os=3.29.1.0 active=/dev/mmcblk0p3 next=/dev/mmcblk0p3 pending=0 autoupdate=on engine=active mods=yes xovi=yes xoviversion=0.3.3-r3 qrr=yes qrrversion=19.0.1-r1 appload=no apploadversion= hashtab=yes vellum=no vellumversion= vellumos=\n".into(), String::new()),
                "pieces" => {
                    let st = self.state.lock();
                    let homecloud = st.patches.iter().rev().find(|(n, _)| n == "homecloud-3.29.qmd").map_or("none".to_string(), |(_, b)| super::proxy::sha256(b.as_bytes()));
                    let entry = st.clients.iter().rev().find(|(n, _)| n == "rmobsidian/rmobsidian-3.29.qmd").map_or("none".to_string(), |(_, b)| super::proxy::sha256(b));
                    let mut said = format!("homecloud-link pieces homecloud={homecloud} pairing=none rmobsidian={entry} rmpaprika=none sidebar=none installer=none tripletap=none");
                    let or_none = |v: &str| if v.is_empty() { "none".to_string() } else { v.to_string() };
                    said += &format!(" proxyrs={} tripletaprs={}", or_none(st.proxyrs), or_none(st.tripletaprs));
                    let ka = if st.keepawake.is_empty() { "none".to_string() } else if st.keepawake_repair { format!("{}+repair", st.keepawake) } else { st.keepawake.clone() };
                    said += &format!(" keepawake={ka} tailscale={}", if st.tailscale.is_empty() { "none" } else { &st.tailscale });
                    for (k, v) in &st.hand {
                        said = said.split(' ').map(|w| if w.starts_with(&format!("{k}=")) { format!("{k}={v}") } else { w.to_string() }).collect::<Vec<_>>().join(" ");
                    }
                    (0, said + "\n", String::new())
                }
                c if c.starts_with("client-remove ") => {
                    let name = c.split(' ').nth(1).unwrap_or("").to_string();
                    if !["rmobsidian/archive-cloud.svg", "rmobsidian/archive-server.svg", "rmpaprika/appload"].contains(&name.as_str()) {
                        return (2, String::new(), "homecloud-link: not a file the link removes\n".into());
                    }
                    self.state.lock().removed.push(name.clone());
                    (0, format!("homecloud-link removed {name}\n"), String::new())
                }
                c if c.starts_with("patch ") => {
                    let mut words = c.split(' ').skip(1);
                    let (name, want) = (words.next().unwrap_or(""), words.next().unwrap_or(""));
                    if !["homecloud-3.29.qmd", "pairing-3.29.qmd"].contains(&name) {
                        return (2, String::new(), "homecloud-link: not a patch of the link\n".into());
                    }
                    let input = if self.state.lock().lose_input { &b""[..] } else { input };
                    // the dispatcher keeps a file only when it arrived whole
                    if input.is_empty() || super::proxy::sha256(input) != want {
                        return (4, String::new(), format!("homecloud-link: {XOVI_PATCHES}/{name} did not arrive whole; the old file stays\n"));
                    }
                    self.state.lock().patches.push((name.to_string(), String::from_utf8_lossy(input).into_owned()));
                    (0, format!("homecloud-link written {XOVI_PATCHES}/{name}\n"), String::new())
                }
                "link-keys" => (0, format!("homecloud-link link-keys {}\n", self.state.lock().link_keys.join(" ")), String::new()),
                c if c.starts_with("link-keys-drop ") => {
                    let mut st = self.state.lock();
                    let named: Vec<&str> = c[15..].split(',').collect();
                    let before = st.link_keys.len();
                    st.link_keys.retain(|t| !named.contains(&t.as_str()));
                    (0, format!("homecloud-link link-keys-drop {}\n", before - st.link_keys.len()), String::new())
                }
                _ => (2, String::new(), "homecloud-link: not an action of the link\n".into()),
            };
        }
        if self.by_key {
            return match command {
                "status" => (0, format!("homecloud-link ok 3.29.1.0 {}\n", self.dispatcher), String::new()),
                c => (0, format!("{}\n", c.trim_start_matches("echo ")), String::new()),
            };
        }
        let input = String::from_utf8_lossy(input).into_owned();
        let mut st = self.state.lock();
        st.ran.push((command.to_string(), input.clone()));
        if command == "cat /etc/os-release" {
            return (0, "ID=remarkable\nIMG_VERSION=\"3.29.1.0\"\n".into(), String::new());
        }
        if command == super::NODE_CHECK {
            return (0, if st.not_a_tablet { "Raspberry Pi 4 Model B Rev 1.4\n".into() } else { "reMarkable Ferrari\nhomecloud-xochitl\n".into() }, String::new());
        }
        if command.contains("tailnet-ssh on") {
            return (0, st.tailnet_on.clone(), String::new());
        }
        if command.contains(KEYS_PATH) {
            for line in input.lines() {
                let key: Vec<&str> = line.split_whitespace().skip_while(|w| *w != "ssh-ed25519").take(2).collect();
                if let Ok(k) = PublicKey::from_openssh(&key.join(" ")) {
                    st.keys.push(k);
                }
            }
        }
        (0, String::new(), String::new())
    }
}

impl server::Handler for Tablet {
    type Error = russh::Error;

    async fn auth_none(&mut self, user: &str) -> Result<Auth, Self::Error> {
        let st = self.state.lock();
        if user == "root" && st.none {
            return Ok(Auth::Accept);
        }
        Ok(Auth::Reject { proceed_with_methods: st.keys_only.then(|| russh::MethodSet::from(&[russh::MethodKind::PublicKey][..])), partial_success: false })
    }

    async fn authentication_banner(&mut self) -> Result<Option<String>, Self::Error> {
        Ok(self.state.lock().banner.clone())
    }

    async fn auth_password(&mut self, user: &str, password: &str) -> Result<Auth, Self::Error> {
        self.state.lock().passwords += 1;
        Ok(if user == "root" && password == PASSWORD { Auth::Accept } else { Auth::reject() })
    }

    async fn auth_publickey(&mut self, user: &str, key: server::VerifiedPublicKey<'_>) -> Result<Auth, Self::Error> {
        let known = user == "root" && self.state.lock().keys.iter().any(|k| k.key_data() == key.public_key.key_data());
        self.by_key = known;
        if known {
            self.state.lock().logins += 1;
        }
        Ok(if known { Auth::Accept } else { Auth::reject() })
    }

    async fn channel_open_session(&mut self, _channel: Channel<Msg>, reply: server::ChannelOpenHandle, _session: &mut Session) -> Result<(), Self::Error> {
        reply.accept().await;
        Ok(())
    }

    async fn exec_request(&mut self, channel: ChannelId, data: &[u8], session: &mut Session) -> Result<(), Self::Error> {
        let command = String::from_utf8_lossy(data).into_owned();
        session.channel_success(channel)?;
        // a dispatcher that refuses before it reads its input: it says why, exits and closes, the input unread
        let refuse = {
            let st = self.state.lock();
            st.refuse_restore.filter(|_| self.by_key && command.starts_with("restore ")).or(st.refuse_tailscale.filter(|_| command.starts_with("tailscale-file ")))
        };
        if let Some(why) = refuse {
            self.state.lock().ran.push((command, String::new()));
            session.extended_data(channel, 1, format!("homecloud-link: {why}\n").into_bytes())?;
            session.exit_status_request(channel, 4)?;
            session.eof(channel)?;
            session.close(channel)?;
            return Ok(());
        }
        self.pending.insert(channel, (command, Vec::new()));
        Ok(())
    }

    async fn data(&mut self, channel: ChannelId, data: &[u8], _session: &mut Session) -> Result<(), Self::Error> {
        let (stops, ts_stops) = { let st = self.state.lock(); (st.restore_stops_after, st.tailscale_stops_after) };
        if let Some((command, input)) = self.pending.get_mut(&channel) {
            input.extend_from_slice(data);
            // a tablet that stops reading: the session's loop waits, so no window comes back
            if stops.is_some_and(|n| command.starts_with("restore ") && input.len() >= n)
                || ts_stops.is_some_and(|n| command.starts_with("tailscale-file ") && input.len() >= n)
            {
                std::future::pending::<()>().await;
            }
        }
        Ok(())
    }

    async fn channel_eof(&mut self, channel: ChannelId, session: &mut Session) -> Result<(), Self::Error> {
        let Some((command, input)) = self.pending.remove(&channel) else { return Ok(()) };
        if command == "restart" && std::mem::take(&mut self.state.lock().reboots) {
            session.close(channel)?;
            return Ok(());
        }
        if command == "tailscale-setup install" && std::mem::take(&mut self.state.lock().drops_tailscale) {
            // the unit goes on without the link: the daemon is started, and the state line says so afterwards
            let mut st = self.state.lock();
            st.tailscale_sent = false;
            st.tailscale = super::tailscale::VERSION.into();
            drop(st);
            session.close(channel)?;
            return Ok(());
        }
        if command.starts_with("vellum-add ") && std::mem::take(&mut self.state.lock().drops_vellum) {
            session.close(channel)?;
            return Ok(());
        }
        if command == "vellum-log" {
            self.state.lock().vellum_logs += 1;
        }
        let (code, out, err) = self.answer(&command, &input);
        if !out.is_empty() {
            session.data(channel, out)?;
        }
        if !err.is_empty() {
            session.extended_data(channel, 1, err.into_bytes())?;
        }
        session.exit_status_request(channel, code)?;
        session.eof(channel)?;
        session.close(channel)?;
        Ok(())
    }
}

/// A tablet on a port of this machine, with its host key and greeting.
async fn tablet(host: PrivateKey, greeting: &'static str, unforced: bool) -> (String, Arc<Mutex<State>>) {
    tablet_with(host, greeting, unforced, DISPATCHER_VERSION).await
}

async fn tablet_with(host: PrivateKey, greeting: &'static str, unforced: bool, dispatcher: u32) -> (String, Arc<Mutex<State>>) {
    tablet_on(host, greeting, unforced, dispatcher, Arc::new(Mutex::new(State::default()))).await
}

/// A tablet on a port of this machine that shares what it keeps with another: Tailscale SSH and the tablet's own
/// SSH server on the same tablet.
async fn tablet_on(host: PrivateKey, greeting: &'static str, unforced: bool, dispatcher: u32, state: Arc<Mutex<State>>) -> (String, Arc<Mutex<State>>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let config = Arc::new(server::Config {
        server_id: russh::SshId::Standard(greeting.into()),
        keys: vec![host],
        auth_rejection_time: Duration::from_millis(1),
        auth_rejection_time_initial: Some(Duration::from_millis(1)),
        ..Default::default()
    });
    let shared = state.clone();
    tokio::spawn(async move {
        while let Ok((socket, _)) = listener.accept().await {
            let handler = Tablet { state: shared.clone(), unforced, dispatcher, by_key: false, pending: HashMap::new() };
            let _ = server::run_stream(config.clone(), socket, handler).await;
        }
    });
    (address, state)
}

/// Links as the owner does: with the fingerprint of the key Connect showed, ticked as theirs.
async fn confirm_link(links: &Links, device: &str, password: Secret) -> Result<LinkInfo, LinkError> {
    let shown = links.info(device).map(|i| fingerprint(&i.host_key)).unwrap_or_default();
    links.link(device, password, &shown).await
}

fn host_key(seed: u8) -> PrivateKey {
    PrivateKey::from(russh::keys::ssh_key::private::Ed25519Keypair::from_seed(&[seed; 32]))
}

const TEMPLATE: &str = r#"{"orientation": "portrait", "constants": [{"pitch": 70}], "items": [{"type": "group", "boundingBox": {"x": 0, "y": 140, "width": "templateWidth", "height": "pitch"}, "repeat": {"rows": "down"}, "children": [{"type": "path", "data": ["M", 0, 0, "L", "parentWidth", 0]}]}]}"#;

const DEVICE: &str = "00000000-0000-4000-8000-000000000001";
/// The account the tests' backups are made and loaded by.
const ACCOUNT: &str = "admin";

#[tokio::test]
async fn a_tablet_is_linked_checked_and_unlinked() {
    let data = tempfile::tempdir().unwrap();
    let links = Links::new(data.path());
    let (address, state) = tablet(host_key(1), "SSH-2.0-dropbear_2025.89", false).await;

    let pending = links.probe(DEVICE, &address).await.unwrap();
    assert!(!pending.linked);
    assert_eq!(fingerprint(&pending.host_key), host_key(1).public_key().fingerprint(HashAlg::Sha256).to_string());
    assert!(state.lock().ran.is_empty(), "first contact writes nothing");

    let linked = confirm_link(&links, DEVICE, Secret::new(PASSWORD)).await.unwrap();
    assert!(linked.linked && linked.version == "3.29.1.0", "{linked:?}");
    let ran = state.lock().ran.clone();
    assert_eq!(ran.len(), 2, "the dispatcher and the key line, on any software");
    assert_eq!(ran[0].1, DISPATCHER);
    assert!(ran[1].1.starts_with("no-port-forwarding,no-agent-forwarding,no-X11-forwarding,no-pty,command=\"/home/root/.homecloud/link.sh rmfakecloud-link-"));

    let folder = data.path().join("tablets").join(DEVICE);
    assert!(folder.join("id_ed25519").exists() && folder.join("link.json").exists());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(folder.join("id_ed25519")).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(std::fs::metadata(&folder).unwrap().permissions().mode() & 0o777, 0o700);
    }
    let checked = links.check(DEVICE).await.unwrap();
    assert!(checked.linked && checked.board == "reMarkable Chiappa", "the board is kept: {checked:?}");
    assert_eq!((checked.system.get("mods").map(String::as_str), checked.system.get("qrrversion").map(String::as_str), checked.system.get("appload").map(String::as_str)), (Some("yes"), Some("19.0.1-r1"), Some("no")), "Check link reads what the system is doing: {:?}", checked.system);
    assert!(!checked.system.contains_key("vellumversion"), "what the tablet could not read is left out");
    assert_eq!(crate::product::name("remarkable", DEVICE, &links.info(DEVICE).unwrap().board), "reMarkable Paper Pro Move");
    assert_eq!(links.all().len(), 1);

    assert_eq!(links.unlink(DEVICE).await, Ok(true));
    assert!(state.lock().keys.is_empty(), "the key is taken off the tablet");
    assert!(!folder.exists() && links.all().is_empty());
}

#[tokio::test]
async fn a_changed_host_key_is_refused() {
    let data = tempfile::tempdir().unwrap();
    let links = Links::new(data.path());
    let (address, _) = tablet(host_key(1), "SSH-2.0-dropbear_2025.89", false).await;
    links.probe(DEVICE, &address).await.unwrap();
    // the same address answers with another host key
    let mut info = links.info(DEVICE).unwrap();
    let (other, state) = tablet(host_key(2), "SSH-2.0-dropbear_2025.89", false).await;
    info.address = other;
    links.save(DEVICE, &info).unwrap();
    assert_eq!(confirm_link(&links, DEVICE, Secret::new(PASSWORD)).await.unwrap_err(), LinkError::HostKeyChanged);
    // a Check before the tablet proved itself gives its one answer, whatever went wrong
    assert_eq!(links.check(DEVICE).await.unwrap_err(), LinkError::Refused(super::NOT_PROVEN.into()));
    assert!(state.lock().ran.is_empty(), "nothing is sent to a tablet whose key changed");
}

#[tokio::test]
async fn another_ssh_server_is_refused() {
    let data = tempfile::tempdir().unwrap();
    let links = Links::new(data.path());
    let (address, _) = tablet(host_key(1), "SSH-2.0-Tailscale", false).await;
    // one answer for another SSH server, a closed port or nothing: the form does not map the network
    let e = links.probe(DEVICE, &address).await.unwrap_err();
    assert_eq!(e, LinkError::NoTablet);
    assert!(e.to_string().contains("Tailscale or USB"));
    let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().to_string();
    assert_eq!(links.probe(DEVICE, &closed).await.unwrap_err(), LinkError::NoTablet);
    assert!(links.info(DEVICE).is_none());
}

#[tokio::test]
async fn a_key_that_runs_any_command_is_not_a_link() {
    let data = tempfile::tempdir().unwrap();
    let links = Links::new(data.path());
    let (address, _) = tablet(host_key(1), "SSH-2.0-dropbear_2025.89", true).await;
    links.probe(DEVICE, &address).await.unwrap();
    assert_eq!(confirm_link(&links, DEVICE, Secret::new(PASSWORD)).await.unwrap_err(), LinkError::NotForced);
    assert!(!links.info(DEVICE).unwrap().linked);
}

/// A refused password is said plainly, and the password is in no error and no log line.
#[tokio::test]
async fn the_password_is_never_logged() {
    let logged = Arc::new(Mutex::new(Vec::<u8>::new()));
    let sink = logged.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_writer(move || Writer(sink.clone()))
        .finish();
    let _guard = tracing::subscriber::set_default(subscriber);

    let data = tempfile::tempdir().unwrap();
    let links = Links::new(data.path());
    let (address, _) = tablet(host_key(1), "SSH-2.0-dropbear_2025.89", false).await;
    links.probe(DEVICE, &address).await.unwrap();
    let typed = "a-wrong-password-7c1e";
    let e = confirm_link(&links, DEVICE, Secret::new(typed)).await.unwrap_err();
    assert_eq!(e, LinkError::PasswordRefused);
    tracing::info!("after the refusal: {e} {:?}", Secret::new(typed));
    let logged = String::from_utf8(logged.lock().clone()).unwrap();
    assert!(logged.contains("after the refusal"), "the log is captured");
    assert!(!logged.contains(typed) && !e.to_string().contains(typed), "{logged}");
    assert!(!format!("{e:?}").contains(typed));
    // the other keys arrive whole or the old file stays: grep's failure is not passed over
    assert!(install_commands(DEVICE, "x").iter().all(|(c, _)| !c.contains("|| true")));
}

#[tokio::test]
async fn link_again_with_a_valid_key_over_a_non_usb_address_succeeds_without_a_password() {
    let data = tempfile::tempdir().unwrap();
    let links = Links::new(data.path());
    let (address, state) = tablet(host_key(1), "SSH-2.0-dropbear_2025.89", false).await;
    links.probe(DEVICE, &address).await.unwrap();
    confirm_link(&links, DEVICE, Secret::new(PASSWORD)).await.unwrap();
    let before = state.lock().passwords;
    // Link again over Wi-Fi: the link's own key and the pinned host key, no password
    let again = links.relink(DEVICE).await.unwrap();
    assert!(again.linked);
    assert_eq!(state.lock().passwords, before, "no password was tried");
    // a dispatcher older than 45 cannot take a new one over the key: Outdated, and the command links it once,
    // without a one-time code, as the host key is pinned already
    let (old, old_state) = tablet_with(host_key(2), "SSH-2.0-dropbear_2025.89", false, 44).await;
    links.probe("other", &old).await.unwrap();
    let mut info = links.info("other").unwrap();
    info.linked = true;
    info.proof.clear();
    links.save("other", &info).unwrap();
    let key = links.key("other").unwrap().public_key().clone();
    old_state.lock().keys.push(key);
    assert_eq!(links.relink("other").await.unwrap_err(), LinkError::Outdated);
    assert_eq!(old_state.lock().passwords, 0);
    // a tablet never linked has nothing to link again with
    assert_eq!(links.relink("never").await.unwrap_err(), LinkError::NotLinked);
    // the root password only from this server's own USB network
    for (ip, usb) in [("10.11.99.2", true), ("10.11.99.7", true), ("10.11.99.8", false), ("192.168.1.2", false), ("10.11.98.1", false)] {
        assert_eq!(super::usb_local(ip.parse().unwrap()), usb, "{ip}");
    }
}

#[tokio::test]
async fn a_tablet_proves_itself_before_its_key_is_trusted() {
    let data = tempfile::tempdir().unwrap();
    let links = Links::new(data.path());
    let (address, state) = tablet(host_key(1), "SSH-2.0-dropbear_2025.89", false).await;
    // the root password goes only to a private address: a public one is refused before anything is sent
    links.probe(DEVICE, &address).await.unwrap();
    let mut info = links.info(DEVICE).unwrap();
    info.address = "192.0.2.10".into();
    links.save(DEVICE, &info).unwrap();
    assert_eq!(confirm_link(&links, DEVICE, Secret::new(PASSWORD)).await.unwrap_err(), LinkError::NotPrivate);
    assert!(state.lock().ran.is_empty(), "nothing reached the tablet");
    assert!(super::over_usb("10.11.99.1") && super::over_usb(" 10.11.99.1:22 ") && !super::over_usb("192.168.1.2") && !super::over_usb("10.11.99.10"));
    // the paste command's way: an answer without the command's secret (another machine at the address) links
    // nothing and forgets the key that answered
    links.probe(DEVICE, &address).await.unwrap();
    let key = links.key(DEVICE).unwrap().public_key().clone();
    state.lock().keys.push(key);
    state.lock().proof = Some("0".repeat(64));
    assert!(matches!(links.check(DEVICE).await, Err(LinkError::Refused(e)) if e.contains("did not prove itself")));
    let after = links.info(DEVICE).unwrap();
    assert!(!after.linked && after.host_key.is_empty() && after.proof.is_empty(), "nothing pinned");
    assert!(links.check(DEVICE).await.is_err(), "and nothing to reach without connecting again");
    // no secret at all is no proof either
    links.probe(DEVICE, &address).await.unwrap();
    state.lock().proof = None;
    assert!(matches!(links.check(DEVICE).await, Err(LinkError::Refused(_))));
    // the tablet the command ran on gives back its secret: then, and only then, the key is trusted
    links.probe(DEVICE, &address).await.unwrap();
    let proof = links.info(DEVICE).unwrap().proof;
    state.lock().proof = Some(proof);
    let linked = links.check(DEVICE).await.unwrap();
    assert!(linked.linked && linked.proven && linked.proof.is_empty() && !linked.host_key.is_empty());
    // once linked, no proof is asked again
    assert!(links.check(DEVICE).await.unwrap().linked);
}

struct Writer(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Writer {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn a_write_outside_the_allowed_places_fails_the_plan() {
    assert!(link_plan().check().is_ok());
    for path in ["/home/root/.homecloud/link.sh", "/home/root/.ssh/authorized_keys"] {
        assert!(check_write(path).is_ok(), "{path}");
    }
    for path in [
        "/etc/shadow",
        "/etc/ssl/openssl.cnf",
        "/usr/bin/xochitl",
        "/home/root",
        "/home/root/../../boot/x",
        "/home/root//x",
        "/home/root/./x",
        "home/root/x",
        "/home/root/x\n/boot/y",
        "/boot/uboot.env",
        "/dev/mmcblk0p1",
        "/usr/sbin/fw_setenv",
        "/etc/swupdate.cfg",
        "/usr/share/remarkable/update/x",
    ] {
        assert!(check_write(path).is_err(), "{path}");
    }
    let plan = Plan { action: "test", steps: vec![link_plan().steps[0].clone(), Step::Write { path: "/etc/passwd".into(), what: "x".into() }] };
    assert!(plan.check().unwrap_err().contains("/etc/passwd"));
}

#[test]
fn only_private_addresses_are_linked() {
    for ip in ["10.11.99.1", "172.16.0.1", "192.168.1.2", "100.64.0.1", "100.127.255.254", "169.254.1.1", "127.0.0.1", "fd00::1", "fe80::1", "::1"] {
        assert!(private(ip.parse().unwrap()), "{ip}");
    }
    for ip in ["192.0.2.10", "198.51.100.1", "8.8.8.8", "100.128.0.1", "2001:db8::1"] {
        assert!(!private(ip.parse().unwrap()), "{ip}");
    }
    for ip in ["100.64.0.1", "100.101.102.103", "::ffff:100.64.0.1"] {
        assert!(tailscale(ip.parse().unwrap()), "{ip}");
    }
    for ip in ["10.11.99.1", "192.168.1.2", "100.128.0.1"] {
        assert!(!tailscale(ip.parse().unwrap()), "{ip}");
    }
    assert_eq!(parse_address(" 10.11.99.1 "), Ok(("10.11.99.1".into(), 22)));
    assert_eq!(parse_address("192.168.1.2:2222"), Ok(("192.168.1.2".into(), 2222)));
    assert_eq!(parse_address("[fd00::1]:22"), Ok(("fd00::1".into(), 22)));
    assert_eq!(parse_address("tablet.example.com"), Ok(("tablet.example.com".into(), 22)));
    for bad in ["", "root@10.11.99.1", "10.11.99.1/24", "a b", "host:port", "http://10.11.99.1"] {
        assert!(parse_address(bad).is_err(), "{bad}");
    }
}

#[test]
fn the_software_version_is_read_and_checked() {
    assert!(tested("3.29.1.0") && !tested("3.30.0.1") && !tested(""));
    let sys = system_of("homecloud-link system os=3.29.1.0 active=/dev/mmcblk0p3 next=none pending=0 xoviversion= mods=yes\n").unwrap();
    assert_eq!(sys.into_iter().collect::<Vec<_>>(), [("active".into(), "/dev/mmcblk0p3".into()), ("mods".into(), "yes".into()), ("os".into(), "3.29.1.0".into()), ("pending".into(), "0".into())], "what the tablet could not read is left out");
    assert_eq!(system_of("something else"), None);
    // from dispatcher 78 whether the sleep screen is the tablet's own
    assert_eq!(system_of("homecloud-link system os=3.29.1.0 sleepscreen=custom").unwrap().get("sleepscreen").map(String::as_str), Some("custom"));
    assert!(super::DISPATCHER.contains("\"sleepscreen=$(if grep -q '^SleepScreenPath=.' \"$conf\""), "read from the line the sleep screen action writes");
    let long = "x".repeat(65);
    let sys = system_of(&format!("homecloud-link system os=3.29.1.0 made=up engine={long} webui=true")).unwrap();
    assert_eq!(sys.into_iter().collect::<Vec<_>>(), [("os".into(), "3.29.1.0".into()), ("webui".into(), "true".into())], "only the words the server reads, short");
    // a table's head as the tablet's own reads (3.29.1.0): its notice, then the software under its key
    let head = "000000000000000000000026486173687461622066696c6520666f7220514d4c444946462e20446f206e6f7420656469742ef45906d1817f427700000008332e32392e312e304b4054518d0bd3730000001d5f6461746554696d65436f6e7461696e65725469746c654865696768744e771e087317a1930000000f656e747279";
    assert_eq!(hashtab_software(head).as_deref(), Some("3.29.1.0"));
    let sys = system_of(&format!("homecloud-link system os=3.29.1.0 hashtab=yes hashtabhead={head}")).unwrap();
    assert_eq!((sys.get("hashtabos").map(String::as_str), sys.contains_key("hashtabhead")), (Some("3.29.1.0"), false), "the head is read, not kept");
    assert_eq!(hashtab_software(&head.replace("f45906d1817f4277", "0011223344556677")), None, "another key is not the software");
    assert_eq!(hashtab_software(&head[..100]), None, "a cut head says nothing");
    assert_eq!(hashtab_software("zz"), None);
    assert_eq!(patches_for(), "3.29");
}

#[tokio::test]
async fn the_tablet_s_templates_are_fetched() {
    let data = tempfile::tempdir().unwrap();
    let templates = data.path().join("templates");
    let links = Links::new(data.path());
    let (address, state) = tablet(host_key(1), "SSH-2.0-dropbear_2025.89", false).await;
    assert_eq!(links.run(DEVICE, Action::FetchTemplates, &Input { templates: templates.clone(), ..Input::default() }).await.unwrap_err(), LinkError::NotLinked);
    links.probe(DEVICE, &address).await.unwrap();
    confirm_link(&links, DEVICE, Secret::new(PASSWORD)).await.unwrap();
    let written = state.lock().ran.len();
    let result = links.run(DEVICE, Action::FetchTemplates, &Input { templates: templates.clone(), ..Input::default() }).await.unwrap();
    assert_eq!(result["saved"], serde_json::json!(["Lines"]));
    let refused: Vec<&str> = result["refused"].as_array().unwrap().iter().map(|r| r["file"].as_str().unwrap()).collect();
    assert_eq!(refused, ["Broken.template", "notes.txt"]);
    assert_eq!(std::fs::read_to_string(templates.join("Lines.template")).unwrap(), TEMPLATE);
    assert!(!templates.join("Broken.template").exists());
    assert_eq!(state.lock().ran.len(), written, "fetching writes nothing on the tablet");
    assert_eq!(links.info(DEVICE).unwrap().templates_software, "3.29.1.0", "the software they came from is kept");
    assert!(Action::FetchTemplates.plan().check().is_ok());
    assert_eq!(Action::from_name("fetch-templates"), Some(Action::FetchTemplates));
    assert_eq!(Action::from_name("rm -rf /"), None);
}

#[tokio::test]
async fn an_older_dispatcher_asks_for_the_link_again() {
    let data = tempfile::tempdir().unwrap();
    let links = Links::new(data.path());
    let (address, _) = tablet_with(host_key(1), "SSH-2.0-dropbear_2025.89", false, 1).await;
    links.probe(DEVICE, &address).await.unwrap();
    assert_eq!(confirm_link(&links, DEVICE, Secret::new(PASSWORD)).await.unwrap_err(), LinkError::Outdated);
}

#[test]
fn the_dispatcher_s_version_is_the_server_s() {
    assert!(DISPATCHER.contains(&format!("\ndispatcher={DISPATCHER_VERSION}\n")));
}

/// The dispatcher as shipped: its number and the sha256 of `tablet/link.sh` as git stores it (LF). Any change to the
/// script raises the number and sets both here, so two branches cannot ship different scripts under one number.
const DISPATCHER_PIN: (u32, &str) = (80, "15eb2f491ee47e8051f45de42acfc41555a69c540f08b37850f2548e33e180d0");

#[test]
fn the_dispatcher_s_number_is_pinned_to_its_bytes() {
    let said = DISPATCHER.lines().find_map(|l| l.strip_prefix("dispatcher=")).and_then(|n| n.parse::<u32>().ok());
    assert_eq!(
        (said, DISPATCHER_VERSION, CURRENT_DISPATCHER),
        (Some(DISPATCHER_VERSION), DISPATCHER_VERSION, DISPATCHER_VERSION),
        "dispatcher= in tablet/link.sh, DISPATCHER_VERSION and CURRENT_DISPATCHER must be one number"
    );
    // the bytes git stores: a checkout that turned them into CRLF hashes the same
    let sum = super::proxy::sha256(DISPATCHER.replace("\r\n", "\n").as_bytes());
    let (pinned, pinned_sum) = DISPATCHER_PIN;
    assert!(
        DISPATCHER_VERSION != pinned || sum == pinned_sum,
        "tablet/link.sh changed while its number stayed {pinned}: raise dispatcher= to {}, then pin ({}, \"<its sha256>\") in DISPATCHER_PIN",
        pinned + 1,
        pinned + 1
    );
    assert_eq!((DISPATCHER_VERSION, sum.as_str()), DISPATCHER_PIN, "the dispatcher's number rose: pin it in DISPATCHER_PIN with the new script's sha256");
}

#[tokio::test]
async fn a_tailscale_address_is_refused_before_anything_is_sent() {
    let data = tempfile::tempdir().unwrap();
    let links = Links::new(data.path());
    let e = links.probe(DEVICE, "100.64.0.1").await.unwrap_err();
    assert_eq!(e, LinkError::Tailscale);
    assert!(e.to_string().contains("choose Tailscale"));
    assert!(links.info(DEVICE).is_none());
}

/// A tablet that says something before its SSH greeting: a listener that writes `first`, then passes the
/// connection on to `target`, or closes it when there is none.
async fn saying(first: &'static str, target: Option<String>) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap().to_string();
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let target = target.clone();
            tokio::spawn(async move {
                use tokio::io::AsyncWriteExt;
                let _ = socket.write_all(first.as_bytes()).await;
                if let Some(t) = target {
                    if let Ok(mut server) = tokio::net::TcpStream::connect(t).await {
                        let _ = tokio::io::copy_bidirectional(&mut socket, &mut server).await;
                    }
                }
            });
        }
    });
    address
}

/// The reMarkable says its lock state before its greeting, as RFC 4253 section 4.2 allows.
#[tokio::test]
async fn a_tablet_that_says_unlocked_first_is_linked() {
    let data = tempfile::tempdir().unwrap();
    let links = Links::new(data.path());
    let (inner, _) = tablet(host_key(1), "SSH-2.0-dropbear_2025.89", false).await;
    let address = saying("unlocked\r\n", Some(inner)).await;
    links.probe(DEVICE, &address).await.unwrap();
    assert!(confirm_link(&links, DEVICE, Secret::new(PASSWORD)).await.unwrap().linked);
}

#[tokio::test]
async fn a_locked_tablet_says_to_unlock_it() {
    let data = tempfile::tempdir().unwrap();
    let links = Links::new(data.path());
    let address = saying("locked\r\n", None).await;
    let e = links.probe(DEVICE, &address).await.unwrap_err();
    assert_eq!(e, LinkError::Locked);
    assert!(e.to_string().contains("unlock it first"));
}

#[tokio::test]
async fn the_greeting_skips_the_lines_before_the_identification() {
    let mut r: &[u8] = b"unlocked\r\nSSH-2.0-dropbear_2025.89\r\nrest";
    let (said, head) = greeting(&mut r).await;
    assert_eq!(said, Greeting::Id("SSH-2.0-dropbear_2025.89".into(), false));
    assert_eq!(head, b"SSH-2.0-dropbear_2025.89\r\nrest");
    let mut r: &[u8] = b"locked\nSSH-2.0-dropbear_2025.89\n";
    assert_eq!(greeting(&mut r).await.0, Greeting::Id("SSH-2.0-dropbear_2025.89".into(), true));
    let mut r: &[u8] = b"locked\r\n";
    assert_eq!(greeting(&mut r).await.0, Greeting::Closed(vec!["locked".into()]));
    let many = "x\n".repeat(30);
    let mut r: &[u8] = many.as_bytes();
    assert_eq!(greeting(&mut r).await.0, Greeting::Missing);
    let long = vec![b'x'; 10_000];
    let mut r: &[u8] = &long;
    assert_eq!(greeting(&mut r).await.0, Greeting::Missing);
}

#[tokio::test]
async fn the_patches_are_installed_and_the_interface_restarts_only_within_the_limit() {
    let data = tempfile::tempdir().unwrap();
    let links = Links::new(data.path());
    let (address, state) = tablet(host_key(1), "SSH-2.0-dropbear_2025.89", false).await;
    links.probe(DEVICE, &address).await.unwrap();
    confirm_link(&links, DEVICE, Secret::new(PASSWORD)).await.unwrap();
    let ran = state.lock().ran.len();

    let plan = Action::InstallPatches.plan();
    assert!(plan.check().is_ok());
    let paths: Vec<String> = plan.steps.iter().map(|s| match s { Step::Write { path, .. } => path.clone(), _ => panic!("{s:?}") }).collect();
    assert_eq!(paths, [format!("{XOVI_PATCHES}/homecloud-3.29.qmd"), format!("{XOVI_PATCHES}/pairing-3.29.qmd"), super::CLOUD_CONFIG.to_string()]);

    // the cloud patches' config.qml needs this server's address and an account
    assert!(matches!(links.run(DEVICE, Action::InstallPatches, &Input::default()).await.unwrap_err(), LinkError::Refused(_)));
    let cloud = Input { cloud_url: "https://cloud.example.com/".into(), uid: "admin".into(), ..Input::default() };
    let result = links.run(DEVICE, Action::InstallPatches, &cloud).await.unwrap();
    assert_eq!(result["written"].as_array().unwrap().len(), 3);
    // the patches' own config.qml: the address and a token, which only its sha256 here knows, for the account
    let token = {
        let st = state.lock();
        let (_, qml) = st.clients.iter().find(|(n, _)| n == "homecloud/config.qml").expect("the config.qml is written");
        let qml = String::from_utf8(qml.clone()).unwrap();
        assert!(qml.contains("property string url: \"https://cloud.example.com\""), "{qml}");
        qml.split("token: \"").nth(1).unwrap().split('"').next().unwrap().to_string()
    };
    assert!(token.len() >= 32 && !result.to_string().contains(&token) && !std::fs::read_to_string(data.path().join(DEVICE).join("link.json")).unwrap_or_default().contains(&token));
    assert_eq!(links.cloud_user(&token), Some((DEVICE.to_string(), "admin".to_string())));
    // after the software changed, the patches installed again no longer wait; a failed run changes nothing
    let mut info = links.info(DEVICE).unwrap();
    (info.software_from, info.version) = ("3.20.0.1".into(), "3.29.1.0".into());
    links.save(DEVICE, &info).unwrap();
    assert!(links.run(DEVICE, Action::InstallPatches, &Input::default()).await.is_err());
    assert!(links.info(DEVICE).unwrap().redone.is_empty());
    // installed again: a new token, and the one before no longer works
    links.run(DEVICE, Action::InstallPatches, &cloud).await.unwrap();
    let after = links.info(DEVICE).unwrap();
    assert!(!redo_left(&after).contains(&"patches") && (after.software_from.is_empty() || after.redone.contains("patches")), "{after:?}");
    assert!(links.cloud_user(&token).is_none());
    {
        let st = state.lock();
        assert_eq!(st.patches.len(), 4);
        for ((name, body), (want, text)) in st.patches.iter().zip(crate::tablet::PATCHES) {
            assert_eq!((name.as_str(), body.as_str()), (*want, *text));
        }
        assert_eq!(st.ran.len(), ran, "the patches go through the dispatcher, not a shell");
        assert_eq!(st.restarted, 0, "installing the patches restarts nothing");
    }

    // on software the patches were not tested on: refused without Install anyway; with it, a trial that keeps what it
    // replaces, restarts and is put back when the interface does not run; the row remembers how it went
    state.lock().version = Some("3.30.0.1".into());
    // while Install anyway is off, refused outright, even when the request asks for it
    let anyway = Input { anyway: true, ..cloud.clone() };
    let err = links.run(DEVICE, Action::InstallPatches, &anyway).await.unwrap_err();
    assert!(matches!(err, LinkError::Untested(ref v) if v == "3.30.0.1") && !err.to_string().contains("anyway"), "{err}");
    assert!(state.lock().trials.is_empty(), "nothing is written");
    let mut links = links;
    links.anyway = true;
    let err = links.run(DEVICE, Action::InstallPatches, &cloud).await.unwrap_err();
    assert!(matches!(err, LinkError::Unsupported(ref v) if v == "3.30.0.1") && err.to_string().contains("Install anyway"), "{err}");
    assert!(state.lock().trials.is_empty(), "nothing is written");
    let done = links.run(DEVICE, Action::InstallPatches, &anyway).await.unwrap();
    assert_eq!((done["tried"].as_str(), done["restarted"].as_bool()), (Some("worked"), Some(true)));
    assert_eq!(std::mem::take(&mut state.lock().trials), ["trial begin", "trial restart"]);
    assert_eq!(links.info(DEVICE).unwrap().tries.get("patches"), Some(&Try { version: "3.30.0.1".into(), worked: true }));
    state.lock().trial_ends = "putback";
    let err = links.run(DEVICE, Action::InstallPatches, &anyway).await.unwrap_err();
    assert_eq!(err.to_string(), "Did not work on 3.30.0.1: put back");
    assert_eq!(links.info(DEVICE).unwrap().tries.get("patches"), Some(&Try { version: "3.30.0.1".into(), worked: false }));
    state.lock().trial_ends = "putback-failing";
    assert!(links.run(DEVICE, Action::InstallPatches, &anyway).await.unwrap_err().to_string().contains("restart the tablet"));
    // what does not depend on the software runs on any, with no trial
    links.run(DEVICE, Action::Restart, &Input::default()).await.unwrap();
    {
        let mut st = state.lock();
        st.trials.clear();
        st.trial_ends = "";
        st.version = None;
        st.restarted = 0;
    }
    // on tested software Install anyway changes nothing: no trial
    links.run(DEVICE, Action::InstallPatches, &anyway).await.unwrap();
    assert!(state.lock().trials.is_empty());

    // restarts, as often as asked, and the mods loaded again
    for n in 1..=5 {
        let done = links.run(DEVICE, Action::Restart, &Input::default()).await.unwrap();
        assert_eq!((done["restarted"].as_bool(), done["mods"].as_bool()), (Some(true), Some(true)));
        assert_eq!(state.lock().restarted, n);
    }
    // an interface that fails by itself: refused, and nothing restarts
    state.lock().failing = true;
    let err = links.run(DEVICE, Action::Restart, &Input::default()).await.unwrap_err();
    assert_eq!(err, LinkError::Failing);
    assert!(err.to_string().contains("Restart the tablet"));
    assert_eq!(state.lock().restarted, 5);
    // a restart after which xovi is not loaded says so instead of success
    {
        let mut st = state.lock();
        st.failing = false;
        st.mods = "no";
    }
    let err = links.run(DEVICE, Action::Restart, &Input::default()).await.unwrap_err();
    assert!(err.to_string().contains("mods did not load"), "{err}");
    // a tablet without xovi restarts plainly
    state.lock().mods = "none";
    assert_eq!(links.run(DEVICE, Action::Restart, &Input::default()).await.unwrap()["mods"], false);
    assert_eq!(Action::from_name("install-patches"), Some(Action::InstallPatches));
    assert_eq!(Action::from_name("restart"), Some(Action::Restart));
}

#[tokio::test]
async fn a_tablet_linked_before_pairing_is_paired_and_its_link_joins_the_device() {
    let data = tempfile::tempdir().unwrap();
    let links = Links::new(data.path());
    let (address, state) = tablet(host_key(1), "SSH-2.0-dropbear_2025.89", false).await;
    let id = links.create("admin").unwrap();
    assert!(unpaired(&id) && valid_device(&id) && links.info(&id).unwrap().owner == "admin");
    links.probe(&id, &address).await.unwrap();
    assert_eq!(links.info(&id).unwrap().owner, "admin", "first contact keeps who began the link");
    let linked = confirm_link(&links, &id, Secret::new(PASSWORD)).await.unwrap();
    assert!(linked.linked && linked.dispatcher == DISPATCHER_VERSION);

    let plan = Action::Pair.plan_for("http://192.0.2.10:3000");
    assert!(plan.check().is_ok(), "{plan:?}");
    let input = Input { code: "abcdefgh".into(), upstream: "http://192.0.2.10:3000".into(), cloud_url: "https://cloud.example.com".into(), uid: "admin".into(), ..Input::default() };
    // an address the proxy answers for itself is refused before anything is written
    let bad = Input { upstream: "https://local.appspot.com".into(), ..Input::default() };
    assert!(matches!(links.run(&id, Action::Pair, &bad).await, Err(LinkError::Refused(_))));
    assert!(state.lock().code.is_empty());
    // the Rust proxy's pinned build, as if downloaded (the tests reach no network)
    let (_, sum) = super::rstools::PROXY.for_board("reMarkable Chiappa").unwrap();
    super::rstools::preload(sum, b"made up proxy");
    // a file that does not arrive whole stops Pair before the proxy and any restart
    state.lock().lose_input = true;
    let err = links.run(&id, Action::Pair, &input).await.unwrap_err();
    assert!(err.to_string().contains("did not arrive whole"), "{err}");
    {
        let mut st = state.lock();
        assert!(st.patches.is_empty() && st.proxy.is_empty() && st.restarted == 0 && st.code.is_empty());
        st.lose_input = false;
    }
    // while the interface fails by itself Pair writes nothing
    state.lock().failing = true;
    assert_eq!(links.run(&id, Action::Pair, &input).await.unwrap_err(), LinkError::Failing);
    assert!(state.lock().code.is_empty() && state.lock().patches.is_empty());
    state.lock().failing = false;
    // the tablet has the Rust proxy at the pinned version already: it is not written again, only installed for this
    // server by itself; its names did not change, so the interface restarts once, for the patches
    state.lock().proxyrs = super::rstools::PROXY.version;
    let result = links.run(&id, Action::Pair, &input).await.unwrap();
    assert_eq!(result["written"].as_array().unwrap().len(), 3, "the patches and their config.qml");
    assert_eq!(result["installer"], false);
    assert_eq!(result["token"], true, "Pair says the tablet still holds a device token");
    {
        let st = state.lock();
        assert!(!st.installer_written && st.rs_files.is_empty());
        assert_eq!(st.code, "abcdefgh");
        assert_eq!(st.rs_ran, ["rs-proxy install http://192.0.2.10:3000"]);
        assert_eq!((st.proxy.as_str(), st.restarted), ("http://192.0.2.10:3000", 1));
    }
    // the page waits for the tablet while the code works
    let waiting = links.info(&id).unwrap();
    assert!(waiting.pairing_left().is_some_and(|left| left > 290) && waiting.pair_token == Some(true) && !waiting.pair_typed);
    // Pair again while the code works: a new code only, nothing written or restarted
    {
        let mut st = state.lock();
        st.failing = true;
        st.patches.clear();
    }
    let again = Input { code: "ijklmnop".into(), ..input.clone() };
    let result = links.run(&id, Action::Pair, &again).await.unwrap();
    assert_eq!((result["again"].as_bool(), result["token"].as_bool()), (Some(true), Some(true)));
    {
        let mut st = state.lock();
        assert_eq!((st.code.as_str(), st.restarted, st.patches.len()), ("ijklmnop", 1, 0));
        st.failing = false;
    }
    assert!(!links.paired("abcdefgh", "RM03A0000000000", ACCOUNT), "the code before is not this link's any more");
    // once the code ran out, Pair does it all again
    let mut old = links.info(&id).unwrap();
    old.pair_at = "2020-01-01T00:00:00Z".into();
    links.save(&id, &old).unwrap();
    assert!(links.info(&id).unwrap().pairing_left().is_none());
    let input = Input { code: "abcdefgh".into(), ..input };
    // and on a tablet with the Go proxy, the Rust one is sent and installs itself over it, which restarts the
    // interface once: no second restart for the patches
    state.lock().proxyrs = "";
    let result = links.run(&id, Action::Pair, &input).await.unwrap();
    assert_eq!(result["installer"], true);
    {
        let st = state.lock();
        assert!(!st.installer_written && st.rs_files.is_empty(), "the kept build is gone once it installed itself");
        assert_eq!((st.proxyrs, st.restarted, st.rs_ran.len()), ("1.0.0", 2, 2));
    }

    // the tablet pairs with that code: the link is the device's now, and its key keeps its first tag
    assert!(!links.paired("zzzzzzzz", "RM03A0000000000", ACCOUNT), "another code is not this link's");
    assert!(links.paired("abcdefgh", "RM03A0000000000", ACCOUNT));
    assert!(links.info(&id).is_none());
    let joined = links.info("RM03A0000000000").unwrap();
    assert!(joined.linked && joined.owner.is_empty() && joined.pair_code.is_empty());
    // the account that paired it is kept: the link is that account's, and no other's
    assert_eq!(joined.account, ACCOUNT);
    assert!(links.link_of("RM03A0000000000", ACCOUNT).is_some() && links.link_of("RM03A0000000000", "someone-else").is_none());
    assert!(links.key_line("RM03A0000000000").unwrap().ends_with(&format!("rmfakecloud-link-{id}")));
    assert!(links.check("RM03A0000000000").await.unwrap().linked, "the same key still works");
    assert!(!links.paired("abcdefgh", "RM03B0000000000", ACCOUNT), "a code joins once");
}

#[tokio::test]
async fn a_tablet_added_again_takes_the_place_of_its_link_before() {
    let data = tempfile::tempdir().unwrap();
    let links = Links::new(data.path());
    // the tablet's link before, made on its device page
    let (address, state) = tablet(host_key(1), "SSH-2.0-dropbear_2025.89", false).await;
    links.probe(DEVICE, &address).await.unwrap();
    confirm_link(&links, DEVICE, Secret::new(PASSWORD)).await.unwrap();
    let before = links.key_line(DEVICE).unwrap();
    // added again and paired with a code: the new link is the device's
    let id = links.create("admin").unwrap();
    links.probe(&id, &address).await.unwrap();
    confirm_link(&links, &id, Secret::new(PASSWORD)).await.unwrap();
    let mut info = links.info(&id).unwrap();
    info.pair_code = "abcdefgh".into();
    links.save(&id, &info).unwrap();
    assert!(links.paired("abcdefgh", DEVICE, ACCOUNT));
    assert!(links.info(&id).is_none() && links.key_line(DEVICE).unwrap() != before);
    // the old link's key is still on the tablet, beside one this server never made
    assert_eq!(links.info(DEVICE).unwrap().replaced, vec![DEVICE.to_string()]);
    state.lock().link_keys = vec![DEVICE.into(), "new-ffffffffffff".into()];
    let checked = links.check(DEVICE).await.unwrap();
    assert!(checked.linked, "the new key works");
    // the check takes the replaced link's line off, and says the unknown one without touching it
    assert_eq!(state.lock().link_keys, vec!["new-ffffffffffff".to_string()]);
    assert!(checked.replaced.is_empty());
    assert_eq!(checked.other_keys, vec!["new-ffffffffffff".to_string()]);
    // a link this server has, waiting for its tablet, is not unknown
    let waiting = links.create("admin").unwrap();
    state.lock().link_keys.push(waiting.clone());
    assert_eq!(links.check(DEVICE).await.unwrap().other_keys, vec!["new-ffffffffffff".to_string()]);
    // Remove takes off what the tablet names now that no link here has, and nothing else
    assert_eq!(links.drop_other_keys(DEVICE).await.unwrap(), 1);
    assert_eq!(state.lock().link_keys, vec![waiting.clone()]);
    assert!(links.info(DEVICE).unwrap().other_keys.is_empty());
    assert_eq!(links.drop_other_keys(DEVICE).await.unwrap(), 0, "nothing left to remove");
}

#[tokio::test]
async fn one_action_runs_on_a_tablet_at_a_time_and_a_reboot_mid_action_is_said() {
    let data = tempfile::tempdir().unwrap();
    let links = Links::new(data.path());
    let (address, state) = tablet_with(host_key(3), "SSH-2.0-dropbear_2025.89", false, DISPATCHER_VERSION).await;
    links.probe(DEVICE, &address).await.unwrap();
    confirm_link(&links, DEVICE, Secret::new(PASSWORD)).await.unwrap();
    // while an action holds the tablet, a second one is refused at once, saying what holds it, and nothing runs on
    // the tablet
    let held = links.hold_as(DEVICE, "a backup").unwrap();
    let ran = state.lock().ran.len();
    // refused at once: each answers on its first poll, before anything waits on the tablet or a clock
    use futures::FutureExt;
    let at_once = |r: Option<Result<(), LinkError>>| r.expect("answered on its first poll, without waiting");
    for result in [
        at_once(links.run(DEVICE, Action::Restart, &Input::default()).map(|r| r.map(|_| ())).now_or_never()),
        at_once(links.check(DEVICE).map(|r| r.map(|_| ())).now_or_never()),
        at_once(links.unlink(DEVICE).map(|r| r.map(|_| ())).now_or_never()),
    ] {
        let e = result.unwrap_err();
        assert_eq!(e, LinkError::HeldBy("a backup".into()));
        assert_eq!(e.to_string(), "a backup runs on this tablet now: wait for it to finish, then try again");
    }
    assert!(state.lock().restarted == 0 && state.lock().ran.len() == ran);
    assert_eq!(links.holder(DEVICE).as_deref(), Some("a backup"));
    drop(held);
    // a read holding the tablet makes a press wait for it, not fail; another read is refused at once
    let read = links.hold_as(DEVICE, "a read of the tablet").unwrap();
    assert_eq!(links.check(DEVICE).await.unwrap_err(), LinkError::HeldBy("a read of the tablet".into()));
    let started = std::time::Instant::now();
    let let_go = async move {
        tokio::time::sleep(Duration::from_millis(400)).await;
        drop(read);
    };
    let input = Input::default();
    let (pressed, ()) = tokio::join!(links.run(DEVICE, Action::Restart, &input), let_go);
    pressed.unwrap();
    assert!(started.elapsed() >= Duration::from_millis(400) && state.lock().restarted == 1, "the press ran once the read ended");
    let held = links.hold(DEVICE).unwrap();
    // another tablet is not held
    assert_eq!(links.check("RM03B0000000000").await.unwrap_err(), LinkError::NotLinked);
    drop(held);
    assert!(links.run(DEVICE, Action::Restart, &Input::default()).await.is_ok(), "let go when the action ends");
    // the interface crashed on its way out and was started again: said, not an error
    state.lock().crashes = true;
    let done = links.run(DEVICE, Action::Restart, &Input::default()).await.unwrap();
    assert_eq!((done["mods"].as_bool(), done["crashedOnExit"].as_bool()), (Some(true), Some(true)));
    assert!(links.run(DEVICE, Action::Restart, &Input::default()).await.unwrap().get("crashedOnExit").is_none());
    // the session ends without an answer: the tablet restarted during the step, and the tablet is let go
    state.lock().reboots = true;
    assert_eq!(links.run(DEVICE, Action::Restart, &Input::default()).await.unwrap_err(), LinkError::Dropped);
    assert!(links.check(DEVICE).await.is_ok());
}

#[tokio::test]
async fn a_link_with_the_older_dispatcher_keeps_working_and_asks_again_for_the_new_actions() {
    let data = tempfile::tempdir().unwrap();
    let links = Links::new(data.path());
    let (address, state) = tablet_with(host_key(1), "SSH-2.0-dropbear_2025.89", false, 2).await;
    links.probe(DEVICE, &address).await.unwrap();
    let linked = confirm_link(&links, DEVICE, Secret::new(PASSWORD)).await.unwrap();
    assert!(linked.linked && linked.dispatcher == 2);
    let templates = data.path().join("templates");
    assert!(links.run(DEVICE, Action::FetchTemplates, &Input { templates, ..Input::default() }).await.is_ok());
    assert_eq!(links.run(DEVICE, Action::InstallPatches, &Input { cloud_url: "https://cloud.example.com".into(), uid: "admin".into(), ..Input::default() }).await.unwrap_err(), LinkError::Outdated);
    assert!(state.lock().patches.is_empty());
    // dispatcher 3 to 9 listed no templates: linking again is asked for
    let (address, _) = tablet_with(host_key(2), "SSH-2.0-dropbear_2025.89", false, 9).await;
    links.probe("RM03B0000000000", &address).await.unwrap();
    confirm_link(&links, "RM03B0000000000", Secret::new(PASSWORD)).await.unwrap();
    let templates = data.path().join("templates");
    assert_eq!(links.run("RM03B0000000000", Action::FetchTemplates, &Input { templates, ..Input::default() }).await.unwrap_err(), LinkError::Outdated);
}

#[tokio::test]
async fn triple_tap_is_installed_from_its_pinned_files_and_shows_its_version() {
    let data = tempfile::tempdir().unwrap();
    let links = Links::new(data.path());
    let (address, state) = tablet_with(host_key(3), "SSH-2.0-dropbear_2025.89", false, DISPATCHER_VERSION).await;
    links.probe(DEVICE, &address).await.unwrap();
    assert_eq!(confirm_link(&links, DEVICE, Secret::new(PASSWORD)).await.unwrap().tripletap, "", "not installed yet");
    // rmTripletap's pinned build, as if downloaded (the tests reach no network)
    let (_, sum) = super::rstools::TRIPLETAP.for_board("reMarkable Chiappa").unwrap();
    super::rstools::preload(sum, b"made up triple-tap");
    // it never stops the interface, so a failing one does not hold it back, and nothing restarts
    state.lock().failing = true;
    let done = links.run(DEVICE, Action::InstallTripletap, &Input::default()).await.unwrap();
    assert_eq!((done["tripletap"].as_str(), done["mods"].as_bool()), (Some("1.0.0"), Some(true)));
    {
        let mut st = state.lock();
        assert_eq!(st.rs_ran, ["rs-tripletap install"]);
        assert!(st.rs_files.is_empty() && st.tripletap_files.is_empty() && st.restarted == 0, "the build installed itself; no file of the shell triple-tap, no restart");
        st.failing = false;
        // after a software update it wants its repair: Update runs it, and nothing is sent
        st.tripletaprs = "1.0.0+repair";
    }
    assert_eq!(links.info(DEVICE).unwrap().tripletap, "1.0.0");
    links.run(DEVICE, Action::InstallTripletap, &Input::default()).await.unwrap();
    {
        let mut st = state.lock();
        assert_eq!((st.rs_ran.last().unwrap().as_str(), st.rs_files.len(), st.tripletaprs), ("rs-tripletap repair", 0, "1.0.0"));
        // a newer one is never taken back: it installs itself again
        st.tripletaprs = "9.0.0";
    }
    let done = links.run(DEVICE, Action::InstallTripletap, &Input::default()).await.unwrap();
    assert_eq!(done["tripletap"].as_str(), Some("9.0.0"));
    assert_eq!(state.lock().rs_ran.last().unwrap(), "rs-tripletap install");
    // Remove takes it off by its own uninstall, and restarts nothing
    let plan = Action::RemoveTripletap.plan();
    assert!(plan.check().is_ok() && Action::from_name("remove-tripletap") == Some(Action::RemoveTripletap) && !plan.steps.iter().any(|s| matches!(s, Step::Restart { .. })), "{plan:?}");
    links.run(DEVICE, Action::RemoveTripletap, &Input::default()).await.unwrap();
    {
        let st = state.lock();
        assert_eq!((st.rs_ran.last().unwrap().as_str(), st.tripletaprs, st.restarted), ("rs-tripletap uninstall", "", 0));
    }
    assert_eq!(links.info(DEVICE).unwrap().tripletap, "");
    // Check link reads it from the tablet
    state.lock().tripletap.clear();
    assert_eq!(links.check(DEVICE).await.unwrap().tripletap, "");
    // automatic updates: switched off and read back, and the page's system state follows
    let off = links.run(DEVICE, Action::UpdatesOff, &Input::default()).await.unwrap();
    assert_eq!((off["autoupdate"].as_str(), off["engine"].as_str()), (Some("off"), Some("inactive")));
    assert!(off["backup"].as_str().unwrap().starts_with(&format!("{CONF_BACKUPS}/xochitl.conf.")), "{off}");
    assert_eq!(links.info(DEVICE).unwrap().system.get("autoupdate").map(String::as_str), Some("off"));
    let on = links.run(DEVICE, Action::UpdatesOn, &Input::default()).await.unwrap();
    assert_eq!(on["autoupdate"].as_str(), Some("on"));
    assert_eq!(state.lock().updates_runs, 2);
    for a in [Action::UpdatesOff, Action::UpdatesOn] {
        let plan = a.plan();
        assert!(plan.check().is_ok() && Action::from_name(a.name()) == Some(a) && a.needs() == 20, "{plan:?}");
        assert!(plan.steps.iter().any(|s| matches!(s, Step::Restart { .. })), "the plan says the interface restarts: {plan:?}");
        let writes: Vec<_> = plan.steps.iter().filter_map(|s| match s { Step::Write { path, .. } => Some(path.as_str()), _ => None }).collect();
        assert!(writes.len() == 2 && writes[1] == XOCHITL_CONF && writes[0].starts_with(CONF_BACKUPS), "only the settings file and its copy: {writes:?}");
    }
}

#[tokio::test]
async fn the_integrations_clients_are_installed_with_a_new_token_kept_once_the_tablet_has_it() {
    let data = tempfile::tempdir().unwrap();
    let links = Links::new(data.path());
    let (address, state) = tablet_with(host_key(3), "SSH-2.0-dropbear_2025.89", false, DISPATCHER_VERSION).await;
    links.probe(DEVICE, &address).await.unwrap();
    let linked = confirm_link(&links, DEVICE, Secret::new(PASSWORD)).await.unwrap();
    assert_eq!((linked.obsidian.as_str(), linked.paprika.as_str()), ("", ""), "nothing installed yet");
    super::clients::preload(b"made up entry");
    crate::tablet::preload_sidebar(vec![("rmpaprika-sidebar-3.29.qmd", "made up entry".into()), ("rmpaprika.qml", "made up app".into())]);
    let kept = Arc::new(Mutex::new(0));
    let k = kept.clone();
    let input = Input { config: "made up config".into(), keep: Some(Keep(Arc::new(move || { *k.lock() += 1; Ok(()) }))), ..Input::default() };
    // refused while the interface fails by itself, before anything is written or a token kept
    state.lock().failing = true;
    assert_eq!(links.run(DEVICE, Action::InstallObsidian, &input).await.unwrap_err(), LinkError::Failing);
    assert!(state.lock().clients.is_empty() && *kept.lock() == 0);
    state.lock().failing = false;
    // without this server's Home cloud patch on the tablet, refused before anything is written
    assert!(matches!(links.run(DEVICE, Action::InstallObsidian, &input).await.unwrap_err(), LinkError::Refused(e) if e.contains("Install patches")));
    assert!(state.lock().clients.is_empty() && *kept.lock() == 0);
    let cloud = Input { cloud_url: "https://cloud.example.com".into(), uid: "admin".into(), ..Input::default() };
    links.run(DEVICE, Action::InstallPatches, &cloud).await.unwrap();
    state.lock().clients.clear();
    // rmObsidian's menu entry and config.qml, the icons it no longer uses removed, then a restart through xovi's start
    let done = links.run(DEVICE, Action::InstallObsidian, &input).await.unwrap();
    assert_eq!((done["obsidian"].as_str(), done["mods"].as_bool()), (Some("25641b3d"), Some(true)));
    {
        let st = state.lock();
        let names: Vec<_> = st.clients.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, ["rmobsidian/rmobsidian-3.29.qmd", "rmobsidian/config.qml"]);
        assert_eq!(st.clients[1].1, b"made up config");
        assert_eq!(st.removed, ["rmobsidian/archive-cloud.svg", "rmobsidian/archive-server.svg"]);
        assert_eq!(st.restarted, 1);
    }
    assert_eq!(*kept.lock(), 1, "the token is kept once the tablet has the config.qml");
    // what is installed is read again after the action, for the pages' rows
    let entry_sum = super::proxy::sha256(b"made up entry");
    assert_eq!(links.info(DEVICE).unwrap().installed.get("rmobsidian"), Some(&entry_sum));
    // a menu entry changed on the tablet by hand is not replaced unasked; Reinstall replaces it
    state.lock().hand = vec![("rmobsidian".into(), "3".repeat(64))];
    state.lock().clients.clear();
    assert!(matches!(links.run(DEVICE, Action::InstallObsidian, &input).await.unwrap_err(), LinkError::Refused(e) if e.contains("Reinstall")));
    assert!(state.lock().clients.is_empty(), "nothing was written");
    let reinstall = Input { replace: true, ..input.clone() };
    links.run(DEVICE, Action::InstallObsidian, &reinstall).await.unwrap();
    state.lock().hand.clear();
    // rmPaprika before 3.29.1: the app for AppLoad, the sidebar entry and config.qml
    state.lock().version = Some("3.29.0.85".into());
    let done = links.run(DEVICE, Action::InstallPaprika, &input).await.unwrap();
    assert_eq!((done["appload"].as_bool(), done["sidebar"].as_bool(), done["paprika"].as_str()), (Some(true), Some(true), Some(crate::tablet::RMPAPRIKA_VERSION)));
    assert_eq!(state.lock().clients.len(), 2 + 6);
    assert!(!state.lock().removed.iter().any(|r| r == "rmpaprika/appload"), "the AppLoad copy stays before 3.29.1");
    // from 3.29.1 on the sidebar entry alone: no AppLoad file is written, and the copy there is moved aside before
    // the restart, on an install and on a repair alike
    state.lock().version = Some("3.29.1.0".into());
    for _ in 0..2 {
        let before = state.lock().clients.len();
        let restarted = state.lock().restarted;
        let done = links.run(DEVICE, Action::InstallPaprika, &input).await.unwrap();
        assert_eq!((done["appload"].as_bool(), done["sidebar"].as_bool()), (Some(false), Some(true)));
        let st = state.lock();
        let written: Vec<_> = st.clients[before..].iter().map(|(n, _)| n.as_str()).collect();
        assert!(written.iter().all(|n| !["rmpaprika/manifest.json", "rmpaprika/icon.png", "rmpaprika/resources.rcc"].contains(n)), "{written:?}");
        assert_eq!(st.removed.last().map(String::as_str), Some("rmpaprika/appload"));
        assert_eq!(st.restarted, restarted + 1);
    }
    assert_eq!(state.lock().removed.iter().filter(|r| *r == "rmpaprika/appload").count(), 2);
    // without AppLoad the sidebar entry alone opens the app
    state.lock().version = Some("3.29.0.85".into());
    state.lock().no_appload = true;
    let done = links.run(DEVICE, Action::InstallPaprika, &input).await.unwrap();
    assert_eq!((done["appload"].as_bool(), done["sidebar"].as_bool()), (Some(false), Some(true)));
    assert_eq!(*kept.lock(), 6, "once more for the Reinstall");
    // Update all: each piece written without its restart, which the run's last action makes once
    for a in [Action::InstallObsidian, Action::InstallPaprika] {
        let restarted = state.lock().restarted;
        let done = links.run(DEVICE, a, &Input { later: true, replace: true, ..input.clone() }).await.unwrap();
        assert_eq!(done["restarted"], false, "{a:?}");
        assert_eq!(state.lock().restarted, restarted, "{a:?}: the interface is not restarted");
    }
    let restarted = state.lock().restarted;
    assert_eq!(links.run(DEVICE, Action::InstallPaprika, &input).await.unwrap()["restarted"], true);
    assert_eq!(state.lock().restarted, restarted + 1, "without later, the one restart");
    // Check link reads what is on the tablet: a menu entry of another commit, and the app
    let check = links.check(DEVICE).await.unwrap();
    assert_eq!((check.obsidian.as_str(), check.paprika.as_str()), ("another version", "another version"));
    // a file that did not arrive whole keeps no token
    state.lock().lose_input = true;
    let before = *kept.lock();
    assert!(links.run(DEVICE, Action::InstallObsidian, &input).await.is_err());
    assert_eq!(*kept.lock(), before);
    for a in [Action::InstallObsidian, Action::InstallPaprika] {
        let plan = a.plan();
        assert!(plan.check().is_ok() && plan.steps.iter().all(|s| !matches!(s, Step::Write { path, .. } if !path.starts_with("/home/root/"))), "{plan:?}");
        assert_eq!(Action::from_name(a.name()), Some(a));
    }
}

#[test]
fn the_proxy_writes_only_its_own_system_files() {
    let plan = Action::Reapply.plan_for("http://192.0.2.10:3000");
    assert!(plan.check().is_ok(), "{plan:?}");
    assert_eq!(plan.steps.iter().filter(|s| matches!(s, Step::Write { path, .. } if !path.starts_with("/home/root/"))).count(), 5, "hosts, the service and the link that enables it, the authority and the trust store");
    assert!(Action::Pair.plan_for("http://192.0.2.10:3000").check().is_ok());
    let tripletap = Action::InstallTripletap.plan();
    assert!(tripletap.check().is_ok(), "{tripletap:?}");
    let system: Vec<_> = tripletap.steps.iter().filter_map(|s| match s { Step::Write { path, .. } if !path.starts_with("/home/root/") => Some(path.as_str()), _ => None }).collect();
    assert_eq!(system, [super::tripletap::SERVICE, super::tripletap::SERVICE_LINK]);
    // Tailscale's boot unit and its link, and taking Vellum's link away: the only files of it outside /home/root
    let tailscale = Action::InstallTailscale.plan();
    assert!(tailscale.check().is_ok() && Action::RemoveTailscale.plan().check().is_ok(), "{tailscale:?}");
    let system: Vec<_> = tailscale.steps.iter().filter_map(|s| match s { Step::Write { path, .. } | Step::Remove { path, .. } if !path.starts_with("/home/root/") => Some(path.as_str()), _ => None }).collect();
    assert_eq!(system, [super::tailscale::UNIT, super::tailscale::WANTS, super::tailscale::VELLUM_WANTS]);
    for bad in ["/etc/passwd", "/etc/shadow", "/usr/bin/xochitl", "/etc/ssl/../shadow", "/etc/hostsx"] {
        assert!(check_write(bad).is_err(), "{bad}");
    }
}

/// The dispatcher itself, run by `sh` in a folder made to look like a reMarkable: its paths moved under the folder,
/// and `systemctl` and `pidof` stand-ins that note what they were asked. Skipped where there is no `sh`.
#[test]
fn the_dispatcher_resets_the_start_limit_and_leaves_a_failing_interface_alone() {
    use std::process::Command;
    if Command::new("sh").arg("-c").arg("exit 0").status().map(|s| !s.success()).unwrap_or(true) {
        eprintln!("no sh here: skipped");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let unix = |p: &std::path::Path| p.to_string_lossy().replace('\\', "/");
    // a path as sh sees it: "C:/x" is "/c/x" on Windows, where a colon would split PATH
    let root = match unix(dir.path()).split_once(":/") {
        Some((drive, rest)) if drive.len() == 1 => format!("/{}/{rest}", drive.to_lowercase()),
        _ => unix(dir.path()),
    };
    let at = |p: &str| dir.path().join(p);
    for d in ["bin", "run", "home/root/xovi/exthome/qt-resource-rebuilder", "home/root/rmfakecloud", "home/root/.vellum/bin", "proc/123", "usr/share/remarkable/templates"] {
        std::fs::create_dir_all(at(d)).unwrap();
    }
    let script = |name: &str, body: &str| {
        std::fs::write(at(name), format!("#!/bin/sh\n{body}\n")).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(at(name), std::fs::Permissions::from_mode(0o755)).unwrap();
        }
    };
    let log = format!("{root}/log");
    // the units OnFailure= starts are masked in memory while the link stops and starts the interface; each stand-in
    // that stops or starts it notes whether they are
    let masked = format!("{root}/masked");
    let guarded = format!("guarded() {{ [ -f \"{masked}\" ] && echo ' guarded'; }}");
    // the interface's unit: "failed", "restarted" (systemd restarted it after a crash) or running steadily; what
    // changes it is noted
    let unit = format!("{root}/unit");
    script(
        "bin/systemctl",
        &format!(
            "{guarded}\ncase \"$1\" in is-failed) [ \"$(cat \"{unit}\")\" = failed ] ;; show) [ \"$(cat \"{unit}\")\" = restarted ] && echo 2 || echo 0 ;; \
             stop) echo \"systemctl $*$(guarded)\" >> \"{log}\"; [ -f \"{root}/crash\" ] && echo failed > \"{unit}\"; \
             [ \"$2\" = xochitl.service ] && [ -f \"{root}/onstop\" ] && sh \"{root}/onstop\" ;; \
             mask) [ -f \"{root}/nomask\" ] && exit 1; echo \"systemctl $*\" >> \"{log}\"; : > \"{masked}\" ;; unmask) echo \"systemctl $*\" >> \"{log}\"; rm -f \"{masked}\" ;; \
             reset-failed) echo \"systemctl $*\" >> \"{log}\"; : > \"{unit}\" ;; \
             is-active) echo \"systemctl $*\" >> \"{log}\"; case \"$3\" in homecloud-vellum*) [ -f \"{root}/vrunning\" ]; exit ;; esac; [ \"$2\" = --quiet ] && {{ [ ! -f \"{root}/down\" ]; exit; }}; [ -f \"{root}/state\" ] && cat \"{root}/state\"; exit 0 ;; *) echo \"systemctl $*\" >> \"{log}\" ;; esac"
        ),
    );
    script("bin/pidof", "echo 123");
    // systemd-run runs the command here and now, its output appended where StandardOutput= says
    script(
        "bin/systemd-run",
        &format!(
            "echo \"systemd-run $1\" >> \"{log}\"\nout=/dev/null\nwhile [ $# -gt 0 ]; do case \"$1\" in -p) case \"$2\" in StandardOutput=append:*) out=${{2#StandardOutput=append:}} ;; esac; shift 2 ;; --setenv=*) export \"${{1#--setenv=}}\"; shift ;; -*) shift ;; *) break ;; esac; done\n\"$@\" >> \"$out\" 2>&1 </dev/null"
        ),
    );
    // the tablet's bash runs triple-tap's scripts; here sh does (Windows' own bash.exe starts WSL)
    script("bin/bash", "exec sh \"$@\"");
    // BusyBox's head on the tablet has no -c
    script("bin/head", "case \"$1\" in -c*) echo \"head: invalid option -- 'c'\" >&2; exit 1 ;; esac\nexec /usr/bin/head \"$@\"");
    // a df that puts a long device name on a line of its own, as BusyBox does without -P: the room is read anyway
    script("bin/df", "echo 'Filesystem           1K-blocks      Used Available Use% Mounted on'\necho /dev/mapper/home-of-the-tablet\necho '                      30000000   1000000   9999999   4% /home'");
    script("home/root/rmfakecloud/install.sh", &format!("{guarded}\necho \"installer $*$(guarded)\" >> \"{log}\""));
    script("home/root/.vellum/bin/mount-restore", &format!("echo mount-restore >> \"{log}\""));
    // the stand-ins come first on the dispatcher's PATH
    let dispatcher = DISPATCHER
        .replacen("\n", &format!("\nPATH=\"{root}/bin:$PATH\"\n"), 1)
        .replace("/home/root/", &format!("{root}/home/root/"))
        .replace("/run/homecloud-link", &format!("{root}/run/homecloud-link"))
        .replace("/run/homecloud-vellum", &format!("{root}/run/homecloud-vellum"))
        .replace("\"/proc/", &format!("\"{root}/proc/"))
        .replace("/usr/share/remarkable/templates", &format!("{root}/usr/share/remarkable/templates"))
        .replace("etc_units=/etc/systemd/system", &format!("etc_units={root}/etc/systemd/system"))
        // the input devices are folders and files here: the pen's device a plain file, not a character device
        .replace("/sys/class/input/event*", &format!("\"{root}/sys/class/input/\"event*"))
        .replace("pen=/dev/input/", &format!("pen=\"{root}/dev/input/\""))
        .replace("[ -c \"$pen\" ]", "[ -f \"$pen\" ]")
        // a trial watches the interface for a second here, not 15
        .replace("settle_for=15", "settle_for=1");
    std::fs::write(at("link.sh"), dispatcher).unwrap();
    let run_with = |action: &str, unit: &str, input: &[u8]| {
        use std::io::Write;
        std::fs::write(at("unit"), unit).unwrap();
        let _ = std::fs::remove_file(at("log"));
        // each run here starts with no starts of the interface noted: the limit has a test of its own
        let _ = std::fs::remove_file(at("run/homecloud-link.starts"));
        let mut child = Command::new("sh")
            .arg(unix(&at("link.sh")))
            .arg("rmfakecloud-link-test")
            .env("SSH_ORIGINAL_COMMAND", action)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        // the input in pieces, as SSH hands it over
        let mut stdin = child.stdin.take().unwrap();
        for piece in input.chunks(1000) {
            let _ = stdin.write_all(piece);
            let _ = stdin.flush();
        }
        drop(stdin);
        let out = child.wait_with_output().unwrap();
        let log = std::fs::read_to_string(at("log")).unwrap_or_default();
        (out.status.code(), String::from_utf8_lossy(&out.stdout).trim().to_string(), log)
    };
    let run = |action: &str, unit: &str| run_with(action, unit, b"");
    let xovi_start = |on: bool| {
        if on {
            script("home/root/xovi/start", &format!("{guarded}\necho \"xovi-start$(guarded)\" >> \"{log}\""));
        } else {
            let _ = std::fs::remove_file(at("home/root/xovi/start"));
        }
    };
    std::fs::write(at("proc/123/maps"), "0000-1000 r-xp 0 00:00 1 /home/root/xovi/xovi.so\n").unwrap();

    // with xovi the interface restarts through xovi's start, its start limit reset first, and the mods are seen
    // loaded; as often as asked
    xovi_start(true);
    let reset = "systemctl reset-failed xochitl.service\n";
    // the units that reboot the tablet on a crash are masked before the stop, and unmasked once the interface runs
    // with the mods
    let reload = "systemctl mask --runtime remarkable-fail.service emergency.target rm-emergency.service\n";
    let unmask = "systemctl unmask --runtime remarkable-fail.service emergency.target rm-emergency.service\n";
    let stop = "systemctl stop xochitl.service guarded\n";
    for _ in 0..5 {
        let (code, said, log) = run("restart", "");
        assert_eq!((code, said.as_str(), log), (Some(0), "homecloud-link restarted yes", format!("{reload}{stop}{reset}xovi-start guarded\n{unmask}")));
        assert!(!at("masked").exists());
    }
    assert!(!at("run/homecloud-link.guard").exists(), "the run's own note of its masks goes with them");
    // emergency.target's own file in /etc, as on the Paper Pro, outranks a runtime mask: it is held off by masking
    // rm-emergency.service, which it requires; when it requires anything else, or that service's file is in /etc too,
    // the masks do not hold, and nothing is stopped
    std::fs::create_dir_all(at("etc/systemd/system")).unwrap();
    std::fs::write(at("etc/systemd/system/emergency.target"), "[Unit]\nDescription=Emergency Mode\n\nRequires=rm-emergency.service\nAfter=rm-emergency.service\nAllowIsolate=yes\n").unwrap();
    let (code, said, log) = run("restart", "");
    assert_eq!((code, said.as_str(), log), (Some(0), "homecloud-link restarted yes", format!("{reload}{stop}{reset}xovi-start guarded\n{unmask}")));
    for (target, other) in [("Requires=rm-emergency.service other.service\n", None), ("Requires=rm-emergency.service\n", Some("rm-emergency.service")), ("Wants=rm-emergency.service\n", None)] {
        std::fs::write(at("etc/systemd/system/emergency.target"), format!("[Unit]\n{target}")).unwrap();
        if let Some(o) = other {
            std::fs::write(at(&format!("etc/systemd/system/{o}")), "[Service]\n").unwrap();
        }
        let _ = std::fs::remove_file(at("log"));
        let out = Command::new("sh").arg(unix(&at("link.sh"))).arg("rmfakecloud-link-test").env("SSH_ORIGINAL_COMMAND", "restart").stdin(std::process::Stdio::null()).output().unwrap();
        let log = std::fs::read_to_string(at("log")).unwrap_or_default();
        assert_eq!(out.status.code(), Some(1), "{target}: {log}");
        assert!(String::from_utf8_lossy(&out.stderr).contains("could not be held off") && !log.contains("systemctl stop") && !log.contains("mask --runtime") && !at("masked").exists(), "{target}: {log}");
        let _ = std::fs::remove_file(at("etc/systemd/system/rm-emergency.service"));
        let _ = std::fs::remove_file(at("log"));
    }
    // a unit of the list masked for good in /etc (a link to /dev/null) cannot start either; where sh makes no real
    // links (Git for Windows copies), the case is left to Linux
    let _ = std::fs::remove_file(at("etc/systemd/system/emergency.target"));
    let link = unix(&at("etc/systemd/system/emergency.target"));
    let made = Command::new("sh").arg("-c").arg(format!("ln -s /dev/null '{link}' && [ \"$(readlink '{link}')\" = /dev/null ]")).status().unwrap().success();
    if made {
        let (code, said, _) = run("restart", "");
        assert_eq!((code, said.as_str()), (Some(0), "homecloud-link restarted yes"));
    }
    std::fs::remove_dir_all(at("etc")).unwrap();
    // a run killed where no trap runs leaves its masks: the next call of any kind clears them before its action, and
    // the guard action says so once
    std::fs::write(at("run/homecloud-link.guard"), "999999").unwrap();
    std::fs::write(at("masked"), "").unwrap();
    let (code, _, log) = run("steady", "");
    assert_eq!((code, log.as_str()), (Some(0), unmask));
    assert!(!at("masked").exists() && !at("run/homecloud-link.guard").exists());
    assert_eq!(run("guard", "").1, "homecloud-link guard cleared");
    assert_eq!(run("guard", "").1, "homecloud-link guard none");
    // the masks of a run still going stay: the same pid, in this boot, started at the same time
    std::fs::create_dir_all(at("proc/sys/kernel/random")).unwrap();
    std::fs::write(at("proc/sys/kernel/random/boot_id"), "boot-1\n").unwrap();
    // a shell that notes its own pid and start time, as the dispatcher's me() does, and goes on: not a process left
    // behind by a shell's `&` (BusyBox's sh gave $! of one whose /proc entry was gone by the time it was read)
    let noted = at("going");
    let mut going = Command::new("sh")
        .arg("-c")
        .arg(format!("echo \"$$ $(sed 's/.*) //' /proc/$$/stat | cut -d' ' -f20)\" > \"{}\"; sleep 60; true", noted.display()))
        .spawn()
        .unwrap();
    while std::fs::read_to_string(&noted).map_or(true, |s| s.trim().split(' ').count() < 2) {
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let said = std::fs::read_to_string(&noted).unwrap();
    let (pid, started) = said.trim().split_once(' ').map(|(p, s)| (p.to_string(), s.to_string())).unwrap();
    assert!(!started.is_empty());
    let run_note = format!("{pid} boot-1 {started}\n");
    std::fs::write(at("run/homecloud-link.guard"), &run_note).unwrap();
    std::fs::write(at("masked"), "").unwrap();
    let (code, said, log) = run("guard", "");
    assert_eq!((code, said.as_str(), log.as_str()), (Some(0), "homecloud-link guard held", ""));
    assert!(at("masked").exists());
    // the same pid in another boot, or started at another time (used again), is not that run
    for other in [format!("{pid} boot-0 {started}\n"), format!("{pid} boot-1 1\n"), format!("{pid}\n")] {
        std::fs::write(at("run/homecloud-link.guard"), &other).unwrap();
        std::fs::write(at("masked"), "").unwrap();
        assert_eq!(run("guard", "").1, "homecloud-link guard cleared", "{other}");
    }
    // one action that writes at a time: a second one exits 5 and changes nothing; what only reads still runs; a
    // lock whose run is gone is taken over and let go
    std::fs::write(at("run/homecloud-link.lock"), &run_note).unwrap();
    let (code, _, log) = run("restart", "");
    assert_eq!((code, log.as_str()), (Some(5), ""));
    assert_eq!(run("steady", "").0, Some(0));
    assert_eq!(std::fs::read_to_string(at("run/homecloud-link.lock")).unwrap(), run_note, "the other run's lock stays");
    std::fs::write(at("run/homecloud-link.lock"), format!("{pid} boot-1 1\n")).unwrap();
    assert_eq!(run("restart", "").0, Some(0));
    assert!(!at("run/homecloud-link.lock").exists(), "let go at the end");
    let strays: Vec<_> = std::fs::read_dir(at("run")).unwrap().filter_map(Result::ok).map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with("homecloud-link.lock.")).collect();
    assert!(strays.is_empty(), "the fresh lock was renamed onto the stale one: {strays:?}");
    let _ = going.kill();
    let _ = going.wait();
    // a run ended by a signal while the interface is stopped (a dropped link is PIPE) starts it again, lifts the
    // masks and lets the lock go
    for signal in ["TERM", "PIPE", "HUP"] {
        std::fs::write(at("onstop"), format!("kill -{signal} $(cut -d' ' -f1 \"{root}/run/homecloud-link.lock\")\n")).unwrap();
        let (code, _, log) = run("restart", "");
        std::fs::remove_file(at("onstop")).unwrap();
        assert_eq!(code, Some(1), "{signal}: {log}");
        assert!(log.contains(stop) && log.ends_with(&format!("{reset}xovi-start guarded\n{unmask}")), "{signal}: started again before the masks go: {log}");
        assert!(!at("masked").exists() && !at("run/homecloud-link.lock").exists() && !at("run/homecloud-link.guard").exists());
    }
    // when the units cannot be masked, nothing is stopped
    std::fs::write(at("nomask"), "").unwrap();
    let (code, _, log) = run("restart", "");
    assert_eq!((code, log.as_str()), (Some(1), ""));
    std::fs::remove_file(at("nomask")).unwrap();
    // a crash on the way out leaves the unit failed and reboots nothing: reset-failed, then started as usual, and said
    std::fs::write(at("crash"), "").unwrap();
    let (code, said, log) = run("restart", "");
    assert_eq!((code, said.as_str(), log), (Some(0), "homecloud-link restarted yes crashed", format!("{reload}{stop}{reset}xovi-start guarded\n{unmask}")));
    std::fs::remove_file(at("crash")).unwrap();
    assert!(!at("masked").exists());
    // an interface that fails by itself is left alone, its counter too
    for unit in ["failed", "restarted"] {
        let (code, _, log) = run("restart", unit);
        assert_eq!((code, log.as_str()), (Some(3), ""), "{unit}");
        let (code, _, log) = run("proxy http://192.0.2.10:3000", unit);
        assert_eq!((code, log.as_str()), (Some(3), ""), "{unit}");
        assert_eq!(run("steady", unit).0, Some(3));
    }
    assert_eq!(run("steady", ""), (Some(0), "homecloud-link steady".to_string(), String::new()));
    // the proxy: the limit reset before the installer, which restarts the interface, and again before xovi's start,
    // which comes after the installer and mount-restore
    let (code, said, log) = run("proxy http://192.0.2.10:3000", "");
    assert_eq!((code, said.as_str()), (Some(0), "homecloud-link proxy installed yes"));
    assert_eq!(log, format!("{reload}{reset}installer install http://192.0.2.10:3000 guarded\nmount-restore\n{stop}{reset}xovi-start guarded\n{unmask}"));
    // an installer that fails: the drop-in goes all the same
    script("home/root/rmfakecloud/install.sh", "exit 1");
    let (code, _, log) = run("proxy http://192.0.2.10:3000", "");
    assert_eq!((code, log.ends_with(&format!("xovi-start guarded\n{unmask}"))), (Some(1), true), "{log}");
    assert!(!at("masked").exists());
    script("home/root/rmfakecloud/install.sh", &format!("{guarded}\necho \"installer $*$(guarded)\" >> \"{root}/log\""));
    // the templates, as a tar stream of the folder's .template files
    std::fs::write(at("usr/share/remarkable/templates/Blank.template"), "{}").unwrap();
    std::fs::write(at("usr/share/remarkable/templates/Lined.template"), "{}").unwrap();
    std::fs::write(at("usr/share/remarkable/templates/notes.txt"), "").unwrap();
    let (code, said, _) = run("templates", "");
    assert_eq!(code, Some(0));
    assert!(said.contains("Blank.template") && said.contains("Lined.template") && !said.contains("notes.txt"), "{said}");
    // a patch is kept only when it arrived whole: the right bytes, in pieces, with the sum the server sent
    let patch = format!("{root}/home/root/xovi/exthome/qt-resource-rebuilder/pairing-3.29.qmd");
    let at_patch = at("home/root/xovi/exthome/qt-resource-rebuilder/pairing-3.29.qmd");
    let body: Vec<u8> = (0..150_000u32).map(|i| b"made up patch\n"[(i % 14) as usize]).collect();
    let sum = super::proxy::sha256(&body);
    let (code, said, _) = run_with(&format!("patch pairing-3.29.qmd {sum}"), "", &body);
    assert_eq!((code, said), (Some(0), format!("homecloud-link written {patch}")));
    assert_eq!(std::fs::read(&at_patch).unwrap(), body);
    // nothing arrived, or other bytes: refused, and the file before stays
    let (code, _, _) = run_with(&format!("patch pairing-3.29.qmd {sum}"), "", b"");
    assert_eq!(code, Some(4));
    let (code, _, _) = run_with(&format!("patch pairing-3.29.qmd {sum}"), "", &body[..1000]);
    assert_eq!(code, Some(4));
    assert_eq!(std::fs::read(&at_patch).unwrap(), body);
    assert!(!at("home/root/xovi/exthome/qt-resource-rebuilder/pairing-3.29.qmd.homecloud").exists());
    // a trial: what a patch replaces is kept, and put back when the interface does not run with it. Here xovi's start
    // brings the interface down while a patch says BROKEN
    script(
        "home/root/xovi/start",
        &format!("{guarded}\necho \"xovi-start$(guarded)\" >> \"{root}/log\"\nif grep -qs BROKEN \"{patch}\"; then : > \"{root}/down\"; else rm -f \"{root}/down\"; fi"),
    );
    let at_home = at("home/root/xovi/exthome/qt-resource-rebuilder/homecloud-3.29.qmd");
    let _ = std::fs::remove_file(&at_home);
    assert_eq!(run("trial restart", "").0, Some(4), "no trial is open");
    assert_eq!(run("trial begin", "").1, "homecloud-link trial begun");
    let broken = b"BROKEN patch\n".to_vec();
    assert_eq!(run_with(&format!("patch pairing-3.29.qmd {}", super::proxy::sha256(&broken)), "", &broken).0, Some(0));
    let new = b"a new patch\n".to_vec();
    assert_eq!(run_with(&format!("patch homecloud-3.29.qmd {}", super::proxy::sha256(&new)), "", &new).0, Some(0));
    let (code, said, log) = run("trial restart", "");
    assert_eq!((code, said.as_str()), (Some(0), "homecloud-link trial putback yes"), "{log}");
    assert_eq!(std::fs::read(&at_patch).unwrap(), body, "the patch before is back");
    assert!(!at_home.exists() && !at("down").exists(), "the file that was not there before is gone, and the interface runs");
    assert!(log.matches("xovi-start guarded").count() == 2 && log.ends_with(unmask), "started twice, both under the guard, and the masks lifted: {log}");
    assert!(!at("masked").exists() && !at("home/root/.homecloud/trial").exists(), "nothing of the trial stays");
    // a patch the interface runs with stays
    run("trial begin", "");
    assert_eq!(run_with(&format!("patch homecloud-3.29.qmd {}", super::proxy::sha256(&new)), "", &new).0, Some(0));
    let (code, said, _) = run("trial restart", "");
    assert_eq!((code, said.as_str(), std::fs::read(&at_home).unwrap()), (Some(0), "homecloud-link trial worked yes", new.clone()));
    assert!(!at("masked").exists() && !at("home/root/.homecloud/trial").exists());
    // put back, and still down: said, and the masks lifted all the same
    run("trial begin", "");
    std::fs::write(at("home/root/xovi/exthome/qt-resource-rebuilder/pairing-3.29.qmd"), "BROKEN before too\n").unwrap();
    assert_eq!(run_with(&format!("patch homecloud-3.29.qmd {}", super::proxy::sha256(&broken)), "", &broken).0, Some(0));
    let (code, said, _) = run("trial restart", "");
    assert_eq!((code, said.as_str()), (Some(0), "homecloud-link trial putback-failing yes"));
    assert_eq!(std::fs::read(&at_home).unwrap(), new, "the homecloud patch before is back");
    assert!(!at("masked").exists());
    std::fs::write(&at_patch, &body).unwrap();
    let _ = std::fs::remove_file(at("down"));
    assert_eq!(run("trial maybe", "").0, Some(2));
    // a patch that powers the tablet off cuts the trial short: the first call after the restart puts it back
    std::fs::create_dir_all(at("proc/sys/kernel/random")).unwrap();
    std::fs::write(at("proc/sys/kernel/random/boot_id"), "boot-1\n").unwrap();
    run("trial begin", "");
    assert_eq!(run_with(&format!("patch homecloud-3.29.qmd {}", super::proxy::sha256(&broken)), "", &broken).0, Some(0));
    assert_eq!(std::fs::read(&at_home).unwrap(), broken);
    assert!(run("status", "").1.starts_with("homecloud-link ok"), "the same boot: the trial stays open");
    assert!(at("home/root/.homecloud/trial/open").exists());
    std::fs::write(at("proc/sys/kernel/random/boot_id"), "boot-2\n").unwrap();
    assert!(run("status", "").1.starts_with("homecloud-link ok"));
    assert_eq!(std::fs::read(&at_home).unwrap(), broken, "a read, which takes no lock, puts nothing back");
    // a word the action does not take is refused before the lock: it puts nothing back
    for bad in ["trial maybe", "updates maybe", "os-check 4", "restore 1234567890123 x", "conf-restore xochitl.conf.x", "vellum-add a;b", "code ABCDEFGH"] {
        assert_eq!(run(bad, "").0, Some(2), "{bad}");
    }
    assert_eq!(std::fs::read(&at_home).unwrap(), broken, "a refused word takes no lock and starts no recovery");
    assert_eq!(run("code abcdefgh", "").0, Some(0));
    assert_eq!(std::fs::read(&at_home).unwrap(), new, "put back by the first action after the restart that holds the lock");
    assert!(!at("home/root/.homecloud/trial").exists());
    // a trial left open in the same boot is put back when the next one begins
    run("trial begin", "");
    assert_eq!(run_with(&format!("patch homecloud-3.29.qmd {}", super::proxy::sha256(&broken)), "", &broken).0, Some(0));
    run("trial begin", "");
    assert_eq!(std::fs::read(&at_home).unwrap(), new);
    std::fs::remove_dir_all(at("home/root/.homecloud/trial")).unwrap();
    // without a trial open, a patch is written as always and nothing is kept
    assert_eq!(run_with(&format!("patch homecloud-3.29.qmd {}", super::proxy::sha256(&new)), "", &new).0, Some(0));
    assert!(!at("home/root/.homecloud/trial").exists());
    std::fs::remove_file(&at_home).unwrap();
    xovi_start(true);
    // the installer: only a pinned sum is taken, and then only its bytes
    let pinned = super::proxy::INSTALLERS[0].1;
    let (code, _, _) = run_with(&format!("installer {}", super::proxy::sha256(b"x")), "", b"x");
    assert_eq!(code, Some(2));
    let (code, _, _) = run_with(&format!("installer {pinned}"), "", b"not the installer");
    assert_eq!(code, Some(4));
    // the pairing code is read back after it is written
    let (code, said, _) = run("code abcdefgh", "");
    assert_eq!((code, said.contains("pair-code")), (Some(0), true));
    assert_eq!(std::fs::read_to_string(at("home/root/.config/homecloud/pair-code")).unwrap(), "abcdefgh\n");
    // whether the interface holds a device token, never the token
    std::fs::create_dir_all(at("home/root/.config/remarkable")).unwrap();
    std::fs::write(at("home/root/.config/remarkable/xochitl.conf"), "[General]\nUserToken=CHANGE_ME\ndevicetoken=CHANGE_ME\n").unwrap();
    let (code, said, _) = run("token", "");
    assert_eq!((code, said.as_str()), (Some(0), "homecloud-link token yes"));
    std::fs::write(at("home/root/.config/remarkable/xochitl.conf"), "[General]\ndevicetoken=\n").unwrap();
    assert_eq!(run("token", "").1, "homecloud-link token no");
    // triple-tap: only its pinned files and sums are taken
    let pinned_main = super::tripletap::FILES[0].2;
    let (code, _, _) = run_with(&format!("tripletap-file main.sh {}", super::proxy::sha256(b"x")), "", b"x");
    assert_eq!(code, Some(2));
    let (code, _, _) = run_with(&format!("tripletap-file other.sh {pinned_main}"), "", b"x");
    assert_eq!(code, Some(2));
    let (code, _, _) = run_with(&format!("tripletap-file main.sh {pinned_main}"), "", b"not main.sh");
    assert_eq!(code, Some(4));
    assert!(!at("home/root/xovi-tripletap/main.sh").exists());
    assert_eq!(run("tripletap-version", ""), (Some(0), "homecloud-link tripletap none".to_string(), String::new()));
    // its files on the tablet (stand-ins), then its enable script, mount-restore and xovi's start, the limit reset
    let (code, _, _) = run("tripletap v1.1.1", "");
    assert_eq!(code, Some(1), "its files are not there yet");
    for f in ["main.sh", "config.default", "xovi-tripletap.service", "evtest"] {
        std::fs::write(at(&format!("home/root/xovi-tripletap/{f}")), "made up").unwrap();
    }
    script("home/root/xovi-tripletap/enable.sh", &format!("echo enable.sh >> \"{root}/log\""));
    assert_eq!(run("tripletap v1.1.0", "").0, Some(2), "only the pinned version");
    let (code, _, log) = run("tripletap v1.1.1", "failed");
    assert_eq!((code, log.as_str()), (Some(3), ""));
    let (code, said, log) = run("tripletap v1.1.1", "");
    assert_eq!((code, said.as_str()), (Some(0), "homecloud-link tripletap installed yes"));
    assert_eq!(log, format!("{reload}enable.sh\nmount-restore\n{stop}{reset}xovi-start guarded\n{unmask}"));
    assert_eq!(std::fs::read_to_string(at("home/root/xovi-tripletap/config")).unwrap(), "made up");
    assert_eq!(std::fs::read_to_string(at("home/root/xovi-tripletap/version.txt")).unwrap(), "v1.1.1\n");
    // the integrations' clients: each name into its one place under /home/root, only when it arrived whole
    let entry = b"made up menu entry";
    let (code, said, _) = run_with(&format!("client-file rmobsidian/rmobsidian-3.29.qmd {}", super::proxy::sha256(entry)), "", entry);
    assert_eq!((code, said), (Some(0), format!("homecloud-link written {root}/home/root/xovi/exthome/qt-resource-rebuilder/rmobsidian-3.29.qmd")));
    let config = b"made up config";
    let (code, _, _) = run_with(&format!("client-file rmpaprika/config.qml {}", super::proxy::sha256(config)), "", config);
    assert_eq!(code, Some(0));
    assert_eq!(std::fs::read(at("home/root/.config/rmpaprika/config.qml")).unwrap(), config);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(at("home/root/.config/rmpaprika/config.qml")).unwrap().permissions().mode() & 0o777, 0o600);
    }
    let (code, _, _) = run_with(&format!("client-file rmpaprika/config.qml {}", super::proxy::sha256(config)), "", b"other");
    assert_eq!(code, Some(4));
    // the cloud patches' own config.qml, which only this server's key may write and unlink takes away
    let (code, _, _) = run_with(&format!("client-file homecloud/config.qml {}", super::proxy::sha256(config)), "", config);
    assert_eq!(code, Some(0));
    assert_eq!(std::fs::read(at("home/root/.config/homecloud/config.qml")).unwrap(), config);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(at("home/root/.config/homecloud/config.qml")).unwrap().permissions().mode() & 0o777, 0o600);
    }
    for name in ["rmobsidian/../../.ssh/authorized_keys", "rmpaprika/other.qml", "../link.sh", "homecloud/pair-code", "homecloud/other.qml", "rmobsidian/archive-cloud.svg"] {
        assert_eq!(run_with(&format!("client-file {name} {}", super::proxy::sha256(b"x")), "", b"x").0, Some(2), "{name}");
    }
    // the app for AppLoad only where AppLoad is
    let icon = b"made up icon";
    assert_eq!(run_with(&format!("client-file rmpaprika/icon.png {}", super::proxy::sha256(icon)), "", icon).0, Some(1));
    std::fs::create_dir_all(at("home/root/xovi/exthome/appload")).unwrap();
    assert_eq!(run_with(&format!("client-file rmpaprika/icon.png {}", super::proxy::sha256(icon)), "", icon).0, Some(0));
    assert!(at("home/root/xovi/exthome/appload/rmpaprika/icon.png").exists());
    // what is installed: the sum of each client's main file, or none
    assert_eq!(run("clients", "").1, format!("homecloud-link clients {} none none", super::proxy::sha256(entry)));
    // what of each piece is there, by name
    let said = run("pieces", "").1;
    let pieces: Vec<(&str, &str)> = said.strip_prefix("homecloud-link pieces ").unwrap().split(' ').map(|kv| kv.split_once('=').unwrap()).collect();
    let keys: Vec<&str> = pieces.iter().map(|(k, _)| *k).collect();
    assert_eq!(keys, ["homecloud", "pairing", "rmobsidian", "rmpaprika", "sidebar", "installer", "tripletap", "converter", "proxyrs", "tripletaprs", "keepawake", "tailscale"], "{said}");
    let rmobsidian = super::proxy::sha256(entry);
    assert!(pieces.contains(&("homecloud", "none")) && pieces.contains(&("rmobsidian", rmobsidian.as_str())) && pieces.contains(&("rmpaprika", "none")), "{said}");
    // the icons rmObsidian's entry no longer uses go, and nothing else can be removed
    std::fs::create_dir_all(at("home/root/.config/rmobsidian")).unwrap();
    std::fs::write(at("home/root/.config/rmobsidian/archive-cloud.svg"), "old").unwrap();
    assert_eq!(run("client-remove rmobsidian/archive-cloud.svg", "").1, "homecloud-link removed rmobsidian/archive-cloud.svg");
    assert!(!at("home/root/.config/rmobsidian/archive-cloud.svg").exists());
    assert_eq!(run("client-remove rmobsidian/archive-server.svg", "").0, Some(0), "one that is not there is no error");
    // rmPaprika's AppLoad copy is moved aside into the backup folder, the one before it replaced; none is no error
    std::fs::create_dir_all(at("home/root/xovi/exthome/appload/rmpaprika")).unwrap();
    std::fs::write(at("home/root/xovi/exthome/appload/rmpaprika/manifest.json"), "new").unwrap();
    std::fs::create_dir_all(at("home/root/.homecloud/backup/appload-rmpaprika")).unwrap();
    std::fs::write(at("home/root/.homecloud/backup/appload-rmpaprika/manifest.json"), "older").unwrap();
    assert_eq!(run("client-remove rmpaprika/appload", "").1, "homecloud-link removed rmpaprika/appload");
    assert!(!at("home/root/xovi/exthome/appload/rmpaprika").exists());
    assert_eq!(std::fs::read_to_string(at("home/root/.homecloud/backup/appload-rmpaprika/manifest.json")).unwrap(), "new");
    assert_eq!(run("client-remove rmpaprika/appload", "").0, Some(0), "none there is no error");
    assert!(at("home/root/.homecloud/backup/appload-rmpaprika/manifest.json").exists(), "and keeps the copy set aside");
    std::fs::remove_dir_all(at("home/root/.homecloud/backup")).unwrap();
    for name in ["rmobsidian/config.qml", "rmobsidian/../../.ssh/authorized_keys", "../link.sh", "rmpaprika/appload/../../..", "rmpaprika/", "rmpaprika"] {
        assert_eq!(run(&format!("client-remove {name}"), "").0, Some(2), "{name}");
    }
    assert!(at("home/root/.config/rmpaprika/config.qml").exists());
    // the clients' config.qml: the address and the token's sha256, never the token; a client without one is none
    let before: Vec<(std::path::PathBuf, Option<Vec<u8>>)> = ["homecloud", "rmobsidian", "rmpaprika"]
        .iter()
        .map(|c| {
            let f = at(&format!("home/root/.config/{c}/config.qml"));
            let b = std::fs::read(&f).ok();
            (f, b)
        })
        .collect();
    std::fs::create_dir_all(at("home/root/.config/rmobsidian")).unwrap();
    std::fs::write(at("home/root/.config/rmobsidian/config.qml"), "import QtQuick 2.5\n\nQtObject {\n    property string url: \"https://cloud.example.com/obsidian\"\n    property string token: \"CHANGE_ME_TOKEN\"\n    property string vaultAddress: \"\"\n}\n").unwrap();
    std::fs::create_dir_all(at("home/root/.config/homecloud")).unwrap();
    std::fs::write(at("home/root/.config/homecloud/config.qml"), "QtObject {\n    property string url: \"https://cloud.example.com\"\n}\n").unwrap();
    let (code, said, log) = run("configs", "");
    assert_eq!(code, Some(0), "{said}");
    let read = super::configs_of(&said).unwrap();
    assert_eq!(read["rmobsidian"], super::ClientConfig { url: "https://cloud.example.com/obsidian".into(), sum: super::proxy::sha256(b"CHANGE_ME_TOKEN") });
    assert_eq!(read["homecloud"].sum, "", "a config.qml without a token");
    let gone = at("home/root/.config/rmpaprika/config.qml");
    let _ = std::fs::remove_file(&gone);
    assert!(!super::configs_of(&run("configs", "").1).unwrap().contains_key("rmpaprika"), "no file, no entry");
    assert!(!said.contains("CHANGE_ME_TOKEN") && log.is_empty(), "the token is never said, and nothing runs: {said}");
    for (f, b) in before {
        match b {
            Some(b) => std::fs::write(&f, b).unwrap(),
            None => {
                let _ = std::fs::remove_file(&f);
            }
        }
    }
    // Vellum's state, read from its files without running it: the packages, the world file, each file with its sha1
    let v = |p: &str| at(&format!("home/root/.vellum/{p}"));
    for d in ["lib/apk/db", "etc/apk", "state", "hooks/post-os-upgrade", "licenses/demo"] {
        std::fs::create_dir_all(v(d)).unwrap();
    }
    std::fs::write(v("licenses/demo/LICENSE"), "made up\n").unwrap();
    std::fs::write(v("lib/apk/db/installed"), format!("C:Q1x=\nP:demo\nV:1.0.0-r1\nF:{0}/home/root/.vellum/licenses/demo\nR:LICENSE\nZ:Q1made=\nR:GONE\nZ:Q1gone=\n\nP:other\nV:2.0-r0\n", root.trim_start_matches('/'))).unwrap();
    std::fs::write(v("etc/apk/world"), "demo\nremarkable-os=3.29.1.0-r0\n").unwrap();
    std::fs::write(v("state/osver"), "3.29.1.0").unwrap();
    std::fs::create_dir_all(v("etc/apk/keys")).unwrap();
    std::fs::write(v("etc/apk/repositories"), "# made up\n/home/root/.vellum/local-repo\n\n  https://packages.vellum.delivery  extra\n").unwrap();
    std::fs::write(v("etc/apk/keys/local.rsa"), "-----BEGIN MADE UP KEY-----\nPRIVATEmadeup\n-----END MADE UP KEY-----\n").unwrap();
    std::fs::write(v("etc/apk/keys/packages.rsa.pub"), "-----BEGIN PUBLIC KEY-----\r\nMIIB madeup\nkeybody\n-----END PUBLIC KEY-----\n").unwrap();
    // Vellum's stand-in: an add puts the name in the world file, and breaks the interface when asked; a fix mends it,
    // and fails when asked; anything else ends with the code asked for
    script(
        "home/root/.vellum/bin/vellum",
        &format!(
            "{guarded}\necho \"vellum $*$(guarded)\" >> \"{root}/log\"\necho \"vellum says $*\"\necho \"vellum warns\" >&2\n\
             case \"$1\" in add) echo \"$2\" >> \"{root}/home/root/.vellum/etc/apk/world\"; [ -f \"{root}/breaks\" ] && : > \"{root}/down\" ;; fix) rm -f \"{root}/down\"; [ -f \"{root}/fixfails\" ] && exit 1; exit 0 ;; esac\n\
             exit $(cat \"{root}/vcode\" 2>/dev/null || echo 0)"
        ),
    );
    let (code, said, log) = run("vellum-state", "");
    let lines: Vec<&str> = said.lines().collect();
    assert_eq!(code, Some(0), "{said}");
    assert!(lines[0].starts_with("homecloud-link vellum-state present=yes ") && lines[0].contains(" osver=3.29.1.0 ") && lines[0].ends_with(" reenable=unneeded stale=no"), "{}", lines[0]);
    // where it fetches from, its keys by their bodies' sums, and the last action's snapshot; then what it has
    assert_eq!(lines[1..3], ["repo /home/root/.vellum/local-repo", "repo https://packages.vellum.delivery"]);
    assert_eq!(lines[3], format!("key local.rsa {}", super::proxy::sha256(b"PRIVATEmadeup")));
    assert_eq!(lines[4], format!("key packages.rsa.pub {}", super::proxy::sha256(b"MIIBmadeupkeybody")));
    assert_eq!(lines[5], "snapshot none");
    assert!(lines[6].starts_with("homecloud-link starts count="), "{}", lines[6]);
    assert!(!said.contains("PRIVATEmadeup"), "a private key's bytes never leave the tablet");
    let lines = &lines[6..];
    assert_eq!(lines[1..5], ["installed demo 1.0.0-r1", "installed other 2.0-r0", "world demo", "world remarkable-os=3.29.1.0-r0"]);
    let sha1 = |b: &[u8]| {
        use sha1::Digest;
        sha1::Sha1::digest(b).iter().map(|x| format!("{x:02x}")).collect::<String>()
    };
    assert!(lines[5].starts_with(&format!("file demo Q1made= {} /", sha1(b"made up\n"))) && lines[5].ends_with("/licenses/demo/LICENSE"), "{}", lines[5]);
    assert!(lines[6].starts_with("file demo Q1gone= missing /"), "{}", lines[6]);
    assert!(!log.contains("vellum ") && !at("run/homecloud-link.lock").exists(), "Vellum is never run to read its state: {log}");
    std::fs::write(v("hooks/post-os-upgrade/tun"), "").unwrap();
    assert!(run("vellum-state", "").1.lines().next().unwrap().ends_with(" reenable=needed stale=no"), "a hook to run again after an OS update, not yet run");
    // add: the index updated, then the package, under the guard, Vellum's output passed through with its code
    std::fs::write(at("state"), "active").unwrap();
    let (code, said, log) = run("vellum-add demo", "");
    assert_eq!(code, Some(0), "{said}");
    assert!(said.contains("vellum says update") && said.contains("vellum says add demo") && said.contains("vellum warns"), "{said}");
    assert!(said.ends_with("homecloud-link vellum vellum-add demo code=0 ui=running back=none"), "{said}");
    // the whole action in its unit, each Vellum run in one of its own, under the guard the unit holds
    assert!(log.contains("homecloud-vellum-run.service\nsystemd-run --unit=homecloud-vellum\nsystemctl mask"), "{log}");
    assert!(log.contains("systemd-run --unit=homecloud-vellum-run\nvellum update guarded\nsystemd-run --unit=homecloud-vellum-run\nvellum add demo guarded") && log.contains("systemctl unmask"), "Vellum runs in its own unit: {log}");
    let reset_at = log.find("reset-failed xochitl.service").unwrap_or(0);
    assert!(log.matches("reset-failed").count() == 1 && reset_at > log.find("vellum add demo").unwrap() && reset_at < log.find("systemctl unmask").unwrap(), "the start counter is reset once, after the action and under the guard: {log}");
    // what it said and how it ended are kept for a server whose reading ended first
    let (code, said, _) = run("vellum-log", "");
    assert_eq!(code, Some(0));
    assert!(said.contains("vellum says add demo") && said.ends_with("homecloud-link vellum-log running=no code=0"), "{said}");
    assert_eq!(run("vellum-state", "").1.lines().find(|l| l.starts_with("snapshot ")), Some("snapshot ended"));
    assert!(!at("run/homecloud-link.lock").exists() && !at("masked").exists(), "the lock and the masks are gone after");
    // Vellum's own failure is said in code=, the interface a hook left stopped is started again, and the action is
    // taken back, the interface then started without the mods
    std::fs::write(at("vcode"), "1").unwrap();
    std::fs::write(at("state"), "inactive").unwrap();
    let (code, said, log) = run("vellum-del demo", "");
    assert_eq!(code, Some(0));
    assert!(said.ends_with("code=1 ui=restored back=taken") && log.contains("vellum del demo guarded") && log.contains("xovi-start guarded"), "{said}\n{log}");
    assert!(log.contains("vellum fix guarded") && log.contains("systemctl stop xochitl.service guarded\nsystemctl start xochitl.service\n"), "{log}");
    std::fs::write(at("vcode"), "0").unwrap();
    std::fs::write(at("state"), "active").unwrap();
    let (_, said, log) = run("vellum-upgrade all", "");
    assert!(said.ends_with("code=0 ui=running back=none") && log.contains("vellum upgrade -y guarded") && !log.contains("upgrade -y all"), "{said}\n{log}");
    assert!(run("vellum-upgrade demo", "").2.contains("vellum upgrade -y demo guarded"));
    // the system partition's mods set up again after an OS update, its status said after; Vellum taken off
    let vellum_stand_in = std::fs::read(at("home/root/.vellum/bin/vellum")).unwrap();
    script("home/root/.vellum/bin/vellum", &format!("{guarded}\necho \"vellum $*$(guarded)\" >> \"{root}/log\"\nif [ \"$1 $2\" = \"reenable status\" ]; then echo ok; else echo \"vellum says $*\"; fi"));
    let (code, said, log) = run("vellum-reenable", "");
    assert_eq!(code, Some(0), "{said}");
    assert!(said.contains("vellum says reenable\nok\nhomecloud-link reenable ok\n") && said.ends_with("homecloud-link vellum vellum-reenable  code=0 ui=running back=none"), "{said}");
    // each Vellum run in its own unit, the status after the reenable
    let (first, second) = (log.find("vellum reenable guarded\n"), log.find("vellum reenable status guarded"));
    assert!(first.is_some_and(|f| second.is_some_and(|s| f < s)) && log.matches("systemd-run --unit=homecloud-vellum-run").count() == 2, "{log}");
    assert!(run("vellum-uninstall all", "").2.contains("vellum self uninstall --all -y guarded"));
    assert!(run("vellum-uninstall keep", "").2.contains("vellum self uninstall -y guarded"));
    for bad in ["vellum-uninstall some", "vellum-uninstall", "vellum-uninstall all extra", "vellum-reenable now", "vellum-uninstall ALL"] {
        let (code, _, log) = run(bad, "");
        assert_eq!((code, log.contains("vellum ")), (Some(2), false), "{bad}");
    }
    std::fs::write(at("home/root/.vellum/bin/vellum"), vellum_stand_in).unwrap();
    // names checked again; all is for upgrade only; another run holding the lock; a failing interface; no Vellum
    for bad in ["vellum-add -x", "vellum-add a/b", "vellum-del all", "vellum-add", "vellum-add demo -1", "vellum-add demo 1/2", "vellum-del demo 1.0", "vellum-upgrade all 1.0", "vellum-add $(reboot)"] {
        let (code, _, log) = run(bad, "");
        assert_eq!((code, log.contains("vellum ")), (Some(2), false), "{bad}");
    }
    // a live run holds the lock: a shell's own pid, as sh sees it, with the boot and its start time
    let lock = format!("{root}/run/homecloud-link.lock");
    let mut holder = Command::new("sh").arg("-c").arg(format!("echo \"$$ $(cat \"{root}/proc/sys/kernel/random/boot_id\") $(sed 's/.*) //' /proc/$$/stat | cut -d' ' -f20)\" > \"{lock}\"; sleep 30; true")).spawn().unwrap();
    while std::fs::read_to_string(at("run/homecloud-link.lock")).map_or(true, |s| s.trim().is_empty()) {
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let (code, _, log) = run("vellum-add demo", "");
    let _ = holder.kill();
    let _ = holder.wait();
    assert_eq!((code, log.contains("vellum ")), (Some(5), false), "a live run's lock holds");
    assert!(at("run/homecloud-link.lock").exists(), "and stays its");
    std::fs::write(at("run/homecloud-link.lock"), "999999").unwrap();
    assert_eq!(run("vellum-add demo", "").0, Some(0), "a lock whose run is gone is taken over");
    // a run a dropped link left going in its unit is still Vellum's
    std::fs::write(at("vrunning"), "").unwrap();
    let (code, _, log) = run("vellum-add demo", "");
    assert_eq!((code, log.contains("vellum ")), (Some(5), false));
    assert!(run("vellum-log", "").1.ends_with("running=yes code=0"));
    std::fs::remove_file(at("vrunning")).unwrap();
    // the version the server planned: the one installed passes; another takes the action back (code 7)
    let world = std::fs::read_to_string(v("etc/apk/world")).unwrap();
    let (code, said, _) = run("vellum-add demo 1.0.0-r1", "");
    assert_eq!(code, Some(0));
    assert!(said.ends_with("code=0 ui=running back=none"), "{said}");
    std::fs::write(v("etc/apk/world"), &world).unwrap();
    let (code, said, log) = run("vellum-add demo 2.0-r0", "");
    assert_eq!(code, Some(0));
    assert!(said.ends_with("homecloud-link vellum vellum-add demo code=7 ui=restored back=taken"), "{said}");
    assert!(log.contains("vellum fix guarded") && log.contains("systemctl start xochitl.service\n"), "taken back, the interface started without mods: {log}");
    assert_eq!(std::fs::read_to_string(v("etc/apk/world")).unwrap(), world, "the world as it was");
    assert_eq!(run("vellum-state", "").1.lines().find(|l| l.starts_with("snapshot ")), Some("snapshot restored"));
    // an interface that does not settle after an add is taken back and left running
    std::fs::write(at("breaks"), "").unwrap();
    let (code, said, log) = run("vellum-add demo", "");
    std::fs::remove_file(at("breaks")).unwrap();
    assert_eq!(code, Some(0));
    assert!(said.ends_with("code=7 ui=restored back=taken") && log.contains("vellum fix guarded"), "{said}\n{log}");
    assert!(!at("down").exists(), "the interface runs");
    assert_eq!(std::fs::read_to_string(v("etc/apk/world")).unwrap(), world);
    assert_eq!(run("vellum-add demo", "failed").0, Some(3), "not while the interface fails by itself");
    std::fs::remove_file(at("state")).unwrap();
    std::fs::remove_file(v("bin/vellum")).unwrap();
    assert_eq!(run("vellum-add demo", "").0, Some(6));
    assert_eq!(run("vellum-state", "").1, "homecloud-link vellum-state present=no");
    assert_eq!(run("vellum-reenable", "").0, Some(6), "not without Vellum");
    // the interface without the mods: xovi's stock start under the guard, its start limit reset first
    std::fs::write(at("state"), "active").unwrap();
    script("home/root/xovi/stock", &format!("{guarded}\necho \"xovi-stock$(guarded)\" >> \"{root}/log\""));
    let (code, said, log) = run("stock", "");
    assert_eq!((code, said.as_str()), (Some(0), "homecloud-link stock running"));
    assert!(log.contains(&format!("systemctl stop xochitl.service guarded\n{reset}xovi-stock guarded")) && log.ends_with(unmask), "{log}");
    std::fs::remove_file(at("home/root/xovi/stock")).unwrap();
    assert!(run("stock", "").2.contains("systemctl start xochitl.service"), "without xovi's stock, the plain start");
    assert_eq!(run("stock", "failed").0, Some(3), "not while the interface fails by itself");
    // the hash table built again, and xovi's debug start: their output with no input, then the interface with the mods
    assert_eq!(run("hashtab-rebuild", "").0, Some(6), "not without qt-resource-rebuilder's script");
    script("home/root/xovi/rebuild_hashtable", &format!("{guarded}\necho \"rebuild$(guarded)\" >> \"{root}/log\"\nread -r x && echo \"read $x\"\necho \"hash table written\""));
    let (code, said, log) = run_with("hashtab-rebuild", "", b"typed\n");
    assert_eq!(code, Some(0), "{said}");
    assert!(said.contains("hash table written") && !said.contains("read ") && said.ends_with("homecloud-link hashtab-rebuild code=0 yes"), "no input: {said}");
    assert!(log.contains("rebuild guarded") && log.contains("xovi-start guarded") && log.ends_with(unmask), "{log}");
    assert!(!at("home/root/.homecloud/hashtab-rebuild.log").exists());
    script("home/root/xovi/debug", &format!("{guarded}\necho \"debug$(guarded)\" >> \"{root}/log\"\necho \"xovi: loaded\"\nexit 1"));
    let (code, said, log) = run("xovi-debug", "");
    assert!(code == Some(0) && said.contains("xovi: loaded") && said.ends_with("code=1 yes") && log.contains("debug guarded"), "{said}");
    // the sleep screen: a PNG with its sum, named under [General] while the interface is stopped; reset takes it away
    // BusyBox's hexdump, as the tablet has it, from od here
    script("bin/hexdump", "od -An -v -tx1 | tr -d ' \\n'");
    let conf = at("home/root/.config/remarkable/xochitl.conf");
    std::fs::create_dir_all(conf.parent().unwrap()).unwrap();
    std::fs::write(&conf, "[General]\nAirplaneMode=false\n[Wifi]\nx=1\n").unwrap();
    let png = [&b"\x89PNG\r\n\x1a\n"[..], b"made up picture"].concat();
    let (code, said, log) = run_with(&format!("sleep-screen {}", super::proxy::sha256(&png)), "", &png);
    assert_eq!(code, Some(0), "{said}");
    assert!(said.starts_with("homecloud-link sleep-screen ") && said.ends_with("/home/root/.homecloud/sleep-screen.png yes"), "{said}");
    let set_conf = std::fs::read_to_string(&conf).unwrap();
    assert!(set_conf.starts_with("[General]\nAirplaneMode=false\nSleepScreenPath=") && set_conf.ends_with("/home/root/.homecloud/sleep-screen.png\n[Wifi]\nx=1\n"), "{set_conf}");
    assert_eq!(std::fs::read(at("home/root/.homecloud/sleep-screen.png")).unwrap(), png);
    assert!(log.contains("systemctl stop xochitl.service guarded") && log.contains("xovi-start guarded") && log.ends_with(unmask), "{log}");
    let again = [&png[..], b" again"].concat();
    assert_eq!(run_with(&format!("sleep-screen {}", super::proxy::sha256(&again)), "", &again).0, Some(0));
    assert_eq!(std::fs::read_to_string(&conf).unwrap().matches("SleepScreenPath=").count(), 1, "the line is replaced, not added twice");
    // settings that are not written leave the picture as it was, and nothing of the attempt behind: here the new
    // picture is already in place when xochitl.conf cannot be replaced
    script("bin/mv", "for a; do last=$a; done\ncase $last in */xochitl.conf) exit 1 ;; esac\nfor m in /bin/mv /usr/bin/mv; do [ -x \"$m\" ] && exec \"$m\" \"$@\"; done\nexit 1");
    let third = [&png[..], b" third"].concat();
    let (code, said, _) = run_with(&format!("sleep-screen {}", super::proxy::sha256(&third)), "", &third);
    assert_eq!(code, Some(4), "{said}");
    assert_eq!(std::fs::read(at("home/root/.homecloud/sleep-screen.png")).unwrap(), again, "the old picture is back after a failed write");
    assert_eq!(std::fs::read_to_string(&conf).unwrap().matches("SleepScreenPath=").count(), 1);
    for left in ["home/root/.homecloud/sleep-screen.png.homecloud", "home/root/.homecloud/sleep-screen.png.before", "home/root/.config/remarkable/xochitl.conf.homecloud"] {
        assert!(!at(left).exists(), "{left}");
    }
    std::fs::remove_file(at("bin/mv")).unwrap();
    let text = b"not a picture".to_vec();
    assert_eq!(run_with(&format!("sleep-screen {}", super::proxy::sha256(&text)), "", &text).0, Some(4));
    assert_eq!(std::fs::read(at("home/root/.homecloud/sleep-screen.png")).unwrap(), again, "nothing changes for a file that is not a PNG");
    assert_eq!(run_with(&format!("sleep-screen {}", "0".repeat(64)), "", &png).0, Some(4), "a picture that did not arrive whole");
    assert_eq!(run("sleep-screen reset", "").0, Some(0));
    assert_eq!(std::fs::read_to_string(&conf).unwrap(), "[General]\nAirplaneMode=false\n[Wifi]\nx=1\n");
    assert!(!at("home/root/.homecloud/sleep-screen.png").exists());
    // a new picture whose settings are not written is taken away again: there was none before
    script("bin/sync", "exit 1");
    assert_eq!(run_with(&format!("sleep-screen {}", super::proxy::sha256(&png)), "", &png).0, Some(4));
    assert!(!at("home/root/.homecloud/sleep-screen.png").exists(), "the new picture is removed after a failed write");
    assert_eq!(std::fs::read_to_string(&conf).unwrap(), "[General]\nAirplaneMode=false\n[Wifi]\nx=1\n");
    std::fs::remove_file(at("bin/sync")).unwrap();
    // each copy of the settings is named as the other copies are, and only the five newest stay
    for _ in 0..4 {
        assert_eq!(run("sleep-screen reset", "").0, Some(0));
    }
    let copies: Vec<String> = std::fs::read_dir(at("home/root/.homecloud/backup")).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    assert_eq!(copies.len(), 5, "{copies:?}");
    assert!(copies.iter().all(|c| {
        let p: Vec<&str> = c.strip_prefix("xochitl.conf.").unwrap_or("").split('.').collect();
        p.len() == 2 && p[0].len() == 16 && p[0].ends_with('Z') && p[1].len() == 6 && p[1].bytes().all(|b| b.is_ascii_digit())
    }), "{copies:?}");
    for bad in ["sleep-screen picture", "sleep-screen RESET", &format!("sleep-screen {}", "A".repeat(64)), &format!("sleep-screen {}", "0".repeat(63))] {
        assert_eq!(run(bad, "").0, Some(2), "{bad}");
    }
    std::fs::write(&conf, "[Wifi]\nx=1\n").unwrap();
    assert_eq!(run_with(&format!("sleep-screen {}", super::proxy::sha256(&png)), "", &png).0, Some(4), "not without [General]");
    // unpaired here: the tablet's tokens taken out of xochitl.conf while the interface is stopped, a copy kept first
    let paired = "[General]\nAirplaneMode=false\ndevicetoken=CHANGE_ME\nusertoken=CHANGE_ME\n[Wifi]\nx=1\n";
    std::fs::write(&conf, paired).unwrap();
    let (code, said, log) = run("unpair", "");
    assert_eq!((code, said.as_str()), (Some(0), "homecloud-link unpaired yes"), "{log}");
    assert_eq!(std::fs::read_to_string(&conf).unwrap(), "[General]\nAirplaneMode=false\n[Wifi]\nx=1\n");
    assert!(log.contains("systemctl stop xochitl.service guarded") && log.ends_with(unmask), "{log}");
    let copies = std::fs::read_dir(at("home/root/.homecloud/backup")).unwrap().map(|e| std::fs::read_to_string(e.unwrap().path()).unwrap()).collect::<Vec<_>>();
    assert!(copies.iter().any(|c| c == paired), "the copy kept first");
    // a tablet that holds no token is left as it is, its interface not restarted
    let (code, said, log) = run("unpair", "");
    assert_eq!((code, said.as_str()), (Some(0), "homecloud-link unpaired already"));
    assert!(!log.contains("systemctl"), "{log}");
    // settings that can not be written stay as they were, with nothing of the attempt behind
    std::fs::write(&conf, paired).unwrap();
    script("bin/sync", "exit 1");
    assert_eq!(run("unpair", "").0, Some(4));
    assert_eq!(std::fs::read_to_string(&conf).unwrap(), paired);
    assert!(!at("home/root/.config/remarkable/xochitl.conf.homecloud").exists());
    std::fs::remove_file(at("bin/sync")).unwrap();
    assert_eq!(run("unpair", "failed").0, Some(3), "not while the interface fails by itself");
    assert_eq!(std::fs::read_to_string(&conf).unwrap(), paired);
    assert_eq!(run("unpair now", "").0, Some(2), "no word");
    // rmKeepAwake: its own program answers on, off and status in one line, and is its own installer; without it the
    // dispatcher says not installed in the same line, with 3
    script("bin/uname", "echo aarch64");
    let (code, said, _) = run("keepawake status", "");
    assert_eq!((code, said.as_str()), (Some(3), "rmkeepawake status installed=no switch=off holding=no reasons=none until=0 poked=0"));
    for bad in ["keepawake sleep", "keepawake", "keepawake-setup reinstall", "keepawake-file abc"] {
        assert_eq!(run(bad, "").0, Some(2), "{bad}");
    }
    let ka = format!("{root}/home/root/rmkeepawake");
    let program = format!(
        "#!/bin/sh\nd=\"{ka}\"\nline() {{ echo \"rmkeepawake status version=0.1.0 installed=yes repair=no switch=$(cat \"$d/switch\" 2>/dev/null || echo off) holding=no reasons=none until=0 poked=0\"; }}\n\
         case \"$1\" in install) mkdir -p \"$d\"; cp \"$0\" \"$d/rmkeepawake\"; echo 'writing its service'; echo 'rmkeepawake installed restart=no' ;; \
         repair) echo 'rmkeepawake repaired restart=no' ;; uninstall) rm -rf \"$d\"; echo 'rmkeepawake uninstalled restart=no' ;; \
         on|off) echo \"$1\" > \"$d/switch\"; line ;; status) line ;; *) exit 2 ;; esac\n"
    );
    let sum = super::proxy::sha256(program.as_bytes());
    assert_eq!(run("keepawake-setup install", "").0, Some(1), "no program sent");
    assert_eq!(run("keepawake-setup repair", "").0, Some(3), "nothing to repair");
    // the program is kept only whole, with the sum the server pinned, and only on aarch64
    assert_eq!(run_with(&format!("keepawake-file {}", super::proxy::sha256(b"x")), "", program.as_bytes()).0, Some(4));
    script("bin/uname", "echo armv7l");
    assert_eq!(run_with(&format!("keepawake-file {sum}"), "", program.as_bytes()).0, Some(5));
    script("bin/uname", "echo aarch64");
    let (code, said, _) = run_with(&format!("keepawake-file {sum}"), "", program.as_bytes());
    assert_eq!((code, said.as_str()), (Some(0), format!("homecloud-link written {root}/home/root/.homecloud/rmkeepawake.new").as_str()));
    let (code, said, log) = run("keepawake-setup install", "");
    assert_eq!(code, Some(0), "{said} {log}");
    assert!(said.contains("writing its service") && said.ends_with("homecloud-link keepawake install done"), "its own output, then the dispatcher's line: {said}");
    assert!(at("home/root/rmkeepawake/rmkeepawake").exists() && !at("home/root/.homecloud/rmkeepawake.new").exists(), "the sent program goes once installed");
    assert!(!log.contains("xochitl"), "the interface is left alone: {log}");
    // on and off beside anything: no lock, and the line the program says after
    let (code, said, log) = run("keepawake on", "");
    assert_eq!((code, said.as_str()), (Some(0), "rmkeepawake status version=0.1.0 installed=yes repair=no switch=on holding=no reasons=none until=0 poked=0"), "{log}");
    assert!(!at("run/homecloud-link.lock").exists());
    assert!(run("keepawake status", "").1.contains(" switch=on "));
    assert!(run("pieces", "").1.contains(" keepawake=0.1.0"), "its version in pieces");
    assert_eq!(run("keepawake-setup repair", "").1.lines().last(), Some("homecloud-link keepawake repair done"));
    assert_eq!(run("keepawake-setup uninstall", "").1.lines().last(), Some("homecloud-link keepawake uninstall done"));
    assert!(!at("home/root/rmkeepawake").exists());
    assert!(run("pieces", "").1.contains(" keepawake=none"));
    // a program that says no last line failed, whatever its code
    std::fs::create_dir_all(at("home/root/rmkeepawake")).unwrap();
    script("home/root/rmkeepawake/rmkeepawake", "echo 'could not write its service'");
    assert_eq!(run("keepawake-setup repair", "").0, Some(1));
    std::fs::remove_dir_all(at("home/root/rmkeepawake")).unwrap();
    script("bin/uname", "echo armv7l");
    assert!(run("pieces", "").1.contains(" keepawake=nobuild"), "no build for rM1 and rM2");
    std::fs::remove_file(at("bin/uname")).unwrap();
    let _ = std::fs::remove_dir_all(at("home/root/.homecloud/backup"));
    std::fs::remove_file(&conf).unwrap();
    // automatic updates: one line of xochitl.conf, a copy kept first, the service stopped or started, and read back
    let conf = at("home/root/.config/remarkable/xochitl.conf");
    std::fs::create_dir_all(conf.parent().unwrap()).unwrap();
    let original = "[General]\nAirplaneMode=false\nAutoUpdate=true\nDeveloperPassword=CHANGE_ME\n\n[Wifi]\nAutoUpdate=true\nx=1\n";
    std::fs::write(&conf, original).unwrap();
    let (code, said, log) = run("updates off", "");
    assert_eq!(code, Some(0), "{said}");
    assert!(said.starts_with("homecloud-link updates autoupdate=off engine=") && said.contains(" backup="), "{said}");
    assert_eq!(std::fs::read_to_string(&conf).unwrap(), original.replacen("AutoUpdate=true", "AutoUpdate=false", 1), "only the line under [General] changes");
    assert_eq!(
        log,
        format!("{reload}{stop}{reset}systemctl stop update-engine.service guarded\nsystemctl is-active update-engine.service\nxovi-start guarded\n{unmask}"),
        "the line changes while the interface is stopped, under the guard; the service stopped, not disabled: /etc is not written"
    );
    assert!(said.ends_with(" mods=yes"), "{said}");
    let kept: Vec<_> = std::fs::read_dir(at("home/root/.homecloud/backup")).unwrap().map(|e| e.unwrap().path()).collect();
    assert_eq!((kept.len(), std::fs::read_to_string(&kept[0]).unwrap()), (1, original.to_string()), "the file as it was is kept");
    assert!(!at("home/root/.config/remarkable/xochitl.conf.homecloud").exists());
    let (code, _, log) = run("updates on", "");
    assert_eq!((code, std::fs::read_to_string(&conf).unwrap()), (Some(0), original.to_string()));
    assert!(log.contains("systemctl start update-engine.service\n") && log.contains("xovi-start guarded"), "{log}");
    // the interface writes its own settings on its way out: the line is set in what it wrote
    std::fs::write(at("onstop"), format!("printf '[General]\\nAirplaneMode=true\\nAutoUpdate=true\\n' > \"{root}/home/root/.config/remarkable/xochitl.conf\"\n")).unwrap();
    assert_eq!(run("updates off", "").0, Some(0));
    assert_eq!(std::fs::read_to_string(&conf).unwrap(), "[General]\nAirplaneMode=true\nAutoUpdate=false\n");
    std::fs::remove_file(at("onstop")).unwrap();
    std::fs::write(&conf, original).unwrap();
    // an interface that fails by itself: nothing changes, nothing is stopped
    let (code, _, log) = run("updates off", "failed");
    assert_eq!((code, std::fs::read_to_string(&conf).unwrap(), log), (Some(3), original.to_string(), String::new()));
    // no line yet: it is added under [General]
    std::fs::write(&conf, "[General]\nAirplaneMode=false\n[Wifi]\nx=1\n").unwrap();
    assert_eq!(run("updates off", "").0, Some(0));
    assert_eq!(std::fs::read_to_string(&conf).unwrap(), "[General]\nAirplaneMode=false\nAutoUpdate=false\n[Wifi]\nx=1\n");
    // no [General], no file, or another word: nothing changes and nothing is stopped
    std::fs::write(&conf, "[Wifi]\nx=1\n").unwrap();
    let (code, _, log) = run("updates off", "");
    assert_eq!((code, std::fs::read_to_string(&conf).unwrap(), log), (Some(4), "[Wifi]\nx=1\n".to_string(), String::new()));
    for bad in ["updates", "updates maybe", "updates off;reboot"] {
        assert_eq!(run(bad, "").0, Some(2), "{bad}");
    }
    std::fs::remove_file(&conf).unwrap();
    assert_eq!(run("updates off", "").0, Some(4));
    // the five newest copies are kept
    std::fs::write(&conf, original).unwrap();
    for _ in 0..4 {
        run("updates off", "");
        run("updates on", "");
    }
    let mut copies: Vec<String> = std::fs::read_dir(at("home/root/.homecloud/backup")).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().to_string()).collect();
    assert_eq!(copies.len(), 5);
    // the names sort in the order the copies were made, also within one second: the last one is the newest
    copies.sort();
    assert!(copies.iter().all(|c| c.rsplit('.').next().is_some_and(|n| n.len() == 6)), "{copies:?}");
    assert!(std::fs::read_to_string(at(&format!("home/root/.homecloud/backup/{}", copies[4]))).unwrap().contains("AutoUpdate=false"), "the newest copy is the one made before the last change, Updates on");
    // the Config tool: the settings read with their secrets left out, and the copies
    let settings = "[General]\nAutoUpdate=true\nDeveloperPassword=CHANGE_ME\nUserToken=CHANGE_ME\ndevicetoken=CHANGE_ME\nShareEmailAddresses=a@example.com\nWebInterfaceEnabled=false\nLastOpen=x y\nBlob=@ByteArray(CHANGE_ME)\n[Weird Section]\nA=1\n[Wifi]\nwifiEnabledBeforeAirplaneMode=true\nnetwork=@Variant(CHANGE_ME)\n[wifinetworks]\nhome=CHANGE_ME\n";
    std::fs::write(&conf, settings).unwrap();
    let (code, said, log) = run("conf-read", "");
    assert_eq!(code, Some(0), "{said}");
    assert!(!said.contains("CHANGE_ME") && !said.contains("example.com"), "no secret is said: {said}");
    let read = super::config::conf_of(&said).unwrap();
    let general = &read["sections"][0];
    assert_eq!(general["name"], "General");
    let keys: Vec<(&str, bool)> = general["settings"].as_array().unwrap().iter().map(|s| (s["key"].as_str().unwrap(), s["hidden"].as_bool().unwrap_or(false))).collect();
    assert_eq!(keys, [("AutoUpdate", false), ("DeveloperPassword", true), ("UserToken", true), ("devicetoken", true), ("ShareEmailAddresses", true), ("WebInterfaceEnabled", false), ("LastOpen", false), ("Blob", true)]);
    assert_eq!(read["sections"].as_array().unwrap().len(), 3, "a section that is not a plain word is left out");
    // every key of [wifinetworks] and every typed value (a Wi-Fi passphrase can hide in either) is hidden too
    let hidden = |section: &str, key: &str| read["sections"].as_array().unwrap().iter().filter(|s| s["name"] == section).flat_map(|s| s["settings"].as_array().unwrap()).any(|s| s["key"] == key && s["hidden"] == true);
    assert!(hidden("Wifi", "network") && hidden("wifinetworks", "home"), "{said}");
    assert_eq!(read["copies"].as_array().unwrap().len(), 5);
    assert!(log.is_empty(), "reading starts and stops nothing: {log}");
    // one setting set: a copy first, under the guard, in what the interface wrote, nothing else changed
    let (code, said, log) = run_with("conf-set General WebInterfaceEnabled", "", b"true\n");
    assert_eq!(code, Some(0), "{said}");
    assert!(said.starts_with("homecloud-link conf-set backup=xochitl.conf.") && said.ends_with(" mods=yes"), "{said}");
    assert_eq!(std::fs::read_to_string(&conf).unwrap(), settings.replace("WebInterfaceEnabled=false", "WebInterfaceEnabled=true"));
    assert!(log.contains("systemctl stop xochitl.service guarded") && log.contains("xovi-start guarded") && !at("masked").exists(), "{log}");
    assert_eq!(std::fs::read_dir(at("home/root/.homecloud/backup")).unwrap().count(), 5, "still the five newest");
    let (_, said, _) = run_with("conf-set General LastOpen", "", b"a value with = and spaces\n");
    assert!(said.starts_with("homecloud-link conf-set "), "{said}");
    assert!(std::fs::read_to_string(&conf).unwrap().contains("\nLastOpen=a value with = and spaces\n"));
    // refused before anything stops: a secret, a setting not there, a value that is not one plain line, names
    for (cmd, input, code) in [
        ("conf-set General DeveloperPassword", &b"x\n"[..], 2),
        ("conf-set General devicetoken", b"x\n", 2),
        ("conf-set General Missing", b"x\n", 4),
        ("conf-set General", b"x\n", 2),
        ("conf-set General Last/Open", b"x\n", 2),
        ("conf-set General LastOpen", "\u{1b}[2J\n".as_bytes(), 2),
        ("conf-set General LastOpen", b"@Variant(x)\n", 2),
        ("conf-set General Blob", b"x\n", 2),
        ("conf-set Wifi network", b"x\n", 2),
        ("conf-set wifinetworks home", b"x\n", 2),
        ("conf-restore ../etc/passwd", b"", 2),
        ("conf-restore xochitl.conf.20990101T000000Z.1", b"", 4),
    ] {
        let (c, _, log) = run_with(cmd, "", input);
        assert_eq!((c, log.contains("stop")), (Some(code), false), "{cmd}");
    }
    let long = format!("{}\n", "x".repeat(301));
    assert_eq!(run_with("conf-set General LastOpen", "", long.as_bytes()).0, Some(2));
    assert_eq!(run_with("conf-set General LastOpen", "failed", b"y\n").0, Some(3), "not while the interface fails by itself");
    // put back from a copy: the file as it is now is kept first
    let copy = std::fs::read_dir(at("home/root/.homecloud/backup")).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().to_string()).filter(|n| std::fs::read_to_string(at(&format!("home/root/.homecloud/backup/{n}"))).unwrap().contains("WebInterfaceEnabled=false")).max().unwrap();
    let (code, said, log) = run(&format!("conf-restore {copy}"), "");
    assert_eq!(code, Some(0), "{said}");
    assert!(said.starts_with("homecloud-link conf-restore backup=") && log.contains("guarded"), "{said}");
    assert_eq!(std::fs::read_to_string(&conf).unwrap(), settings);
    // a copy comes back with the credentials of now: an older copy does not undo a pairing or a Wi-Fi network
    let now = settings.replace("devicetoken=CHANGE_ME", "devicetoken=CHANGE_ME_NOW").replace("UserToken=CHANGE_ME\n", "").replace("[wifinetworks]\nhome=CHANGE_ME\n", "[wifinetworks]\nother=CHANGE_ME_NOW\n");
    let now = now.replace("[Wifi]\n", "[Wifi]\nPassphrase=CHANGE_ME_NOW\n").replace("WebInterfaceEnabled=false", "WebInterfaceEnabled=true");
    std::fs::write(&conf, &now).unwrap();
    let (code, said, _) = run(&format!("conf-restore {copy}"), "");
    assert_eq!(code, Some(0), "{said}");
    let restored = std::fs::read_to_string(&conf).unwrap();
    assert!(restored.contains("WebInterfaceEnabled=false") && restored.contains("devicetoken=CHANGE_ME_NOW\n") && !restored.contains("UserToken="), "{restored}");
    assert!(restored.contains("[Wifi]\nPassphrase=CHANGE_ME_NOW\n") && restored.contains("[wifinetworks]\nother=CHANGE_ME_NOW\n") && !restored.contains("home=CHANGE_ME\n"), "{restored}");
    assert!(restored.contains("[General]\n") && restored.contains("LastOpen=x y\n"), "{restored}");
    // the mods are left out of it: a change the interface runs with stays, loaded or not
    std::fs::write(&conf, settings).unwrap();
    let maps = std::fs::read_to_string(at("proc/123/maps")).unwrap();
    std::fs::write(at("proc/123/maps"), "").unwrap();
    let (code, said, _) = run_with("conf-set General WebInterfaceEnabled", "", b"true\n");
    std::fs::write(at("proc/123/maps"), maps).unwrap();
    assert!(code == Some(0) && said.ends_with(" mods=no"), "{said}");
    assert!(std::fs::read_to_string(&conf).unwrap().contains("WebInterfaceEnabled=true"));
    // a change the interface does not run with is put back: the file as it was, and the interface started again
    std::fs::write(&conf, settings).unwrap();
    // the interface stops running once started with it: the stand-in marks it down when it is stopped
    std::fs::write(at("onstop"), format!(": > \"{root}/down\"\n")).unwrap();
    let (code, _, log) = run_with("conf-set General WebInterfaceEnabled", "", b"true\n");
    let _ = std::fs::remove_file(at("onstop"));
    let _ = std::fs::remove_file(at("down"));
    assert_eq!(code, Some(4), "{log}");
    assert_eq!(std::fs::read_to_string(&conf).unwrap(), settings, "put back");
    assert_eq!(log.matches("systemctl stop xochitl.service guarded").count(), 2, "{log}");
    assert!(log.ends_with("xovi-start guarded\nsystemctl unmask --runtime remarkable-fail.service emergency.target rm-emergency.service\n") && !at("masked").exists(), "{log}");
    assert!(!at("home/root/.config/remarkable/xochitl.conf.homecloud-before").exists());
    // Backup and restore: the documents and settings as a tar, and put back over what is there
    let docs = at("home/root/.local/share/remarkable/xochitl");
    std::fs::create_dir_all(docs.join("aaaa-1111")).unwrap();
    std::fs::write(docs.join("aaaa-1111.metadata"), "{\"visibleName\": \"Notes\"}").unwrap();
    std::fs::write(docs.join("aaaa-1111/page.rm"), "lines").unwrap();
    let (code, said, log) = run("backup-size", "");
    assert!(code == Some(0) && said.starts_with("homecloud-link backup-size used=") && said.ends_with(" free=9999999") && log.is_empty(), "{said}");
    let sent = Command::new("sh").arg(unix(&at("link.sh"))).arg("rmfakecloud-link-test").env("SSH_ORIGINAL_COMMAND", "backup").output().unwrap();
    assert_eq!(sent.status.code(), Some(0), "{}", String::from_utf8_lossy(&sent.stderr));
    let files = super::tar::files(&sent.stdout);
    let names: Vec<String> = files.iter().map(|(n, _)| n.clone()).collect();
    for want in [".local/share/remarkable/xochitl/aaaa-1111.metadata", ".local/share/remarkable/xochitl/aaaa-1111/page.rm", ".homecloud/send/xochitl.conf"] {
        assert!(names.iter().any(|n| n.trim_start_matches("./") == want), "{want} in {names:?}");
    }
    // the settings go without their Wi-Fi networks, and the copy sent is gone from the tablet after
    let sent_conf = String::from_utf8(files.iter().find(|(n, _)| n.ends_with("xochitl.conf")).unwrap().1.clone()).unwrap();
    assert!(sent_conf.contains("[General]") && sent_conf.contains("[Wifi]") && !sent_conf.contains("[wifinetworks]") && !sent_conf.contains("home=CHANGE_ME"), "{sent_conf}");
    assert!(std::fs::read_to_string(&conf).unwrap().contains("[wifinetworks]"), "the tablet's own settings keep them");
    assert!(!at("home/root/.homecloud/send/xochitl.conf").exists());
    std::fs::write(at("backup.tar"), &sent.stdout).unwrap();
    let size = super::backup::restore_stream(&at("backup.tar"), &at("restore.tar"), "20261217T000000Z").unwrap();
    // a document deleted and one changed since are put back; one made since stays
    std::fs::remove_file(docs.join("aaaa-1111/page.rm")).unwrap();
    std::fs::write(docs.join("aaaa-1111.metadata"), "changed").unwrap();
    std::fs::write(docs.join("bbbb-2222.metadata"), "new").unwrap();
    // an entry the document has now and the backup lacks goes aside with the rest of the document
    std::fs::create_dir_all(docs.join("aaaa-1111.highlights")).unwrap();
    let conf_now = std::fs::read_to_string(&conf).unwrap();
    let stream = std::fs::read(at("restore.tar")).unwrap();
    assert_eq!(stream.len() as u64, size);
    let sum = super::proxy::sha256(&stream);
    // a stream cut short, or with another sum, changes nothing and stops nothing
    for (args, input) in [(format!("restore {size} {sum}"), &stream[..stream.len() / 2]), (format!("restore {size} {}", "0".repeat(64)), &stream[..])] {
        let (code, _, log) = run_with(&args, "", input);
        assert_eq!(code, Some(4), "{args}");
        assert!(!log.contains("systemctl stop") && !at("home/root/.homecloud/restore").exists(), "{log}");
        assert_eq!(std::fs::read_to_string(docs.join("aaaa-1111.metadata")).unwrap(), "changed", "nothing was unpacked");
    }
    let (code, said, log) = run_with(&format!("restore {size} {sum}"), "", &stream);
    assert!(code == Some(0) && said.starts_with("homecloud-link restore code=0 replaced=") && said.ends_with(" mods=yes"), "{said}");
    assert!(!docs.join("aaaa-1111.highlights").exists() && !at("home/root/.homecloud/swap.journal").exists());
    assert!(log.contains("systemctl stop xochitl.service guarded") && log.contains("xovi-start guarded") && !at("masked").exists(), "{log}");
    assert_eq!(std::fs::read_to_string(docs.join("aaaa-1111/page.rm")).unwrap(), "lines");
    assert!(std::fs::read_to_string(docs.join("aaaa-1111.metadata")).unwrap().contains("Notes"));
    assert!(docs.join("bbbb-2222.metadata").exists(), "a document made since stays");
    // what the backup's documents replaced is kept aside, whole, and nothing is left of the work
    let replaced: Vec<_> = std::fs::read_dir(at("home/root/.homecloud/replaced")).unwrap().flatten().collect();
    assert_eq!(replaced.len(), 1);
    assert_eq!(std::fs::read_to_string(replaced[0].path().join("aaaa-1111.metadata")).unwrap(), "changed");
    assert!(replaced[0].path().join("aaaa-1111").is_dir() && replaced[0].path().join("aaaa-1111.highlights").is_dir() && !replaced[0].path().join("bbbb-2222.metadata").exists());
    let first = replaced[0].file_name().to_string_lossy().to_string();
    assert!(super::backup::replaced_name(&first), "{first}");
    assert!(!at("home/root/.homecloud/restore").exists());
    assert_eq!(std::fs::read_to_string(&conf).unwrap(), conf_now, "the settings are not put back over the tablet's");
    assert!(at("home/root/.homecloud/backup/xochitl.conf.20261217T000000Z.0").exists(), "they come back as a copy for Settings");
    for bad in ["restore".to_string(), "restore 12x".into(), "restore -1".into(), format!("restore {size}"), format!("restore {size} {}", "G".repeat(64)), format!("restore {size} abc")] {
        assert_eq!(run_with(&bad, "", &stream).0, Some(2), "{bad}");
    }
    assert_eq!(run_with(&format!("restore 999999999999 {sum}"), "", &stream).0, Some(4), "not without room for it twice");
    // a size of more than 12 digits is refused before any arithmetic: 2^62 doubled wraps negative and would pass
    for size in ["9999999999999", "4611686018427387904"] {
        assert_eq!(run_with(&format!("restore {size} {sum}"), "", &stream).0, Some(2), "{size}");
    }
    assert_eq!(run_with(&format!("restore {size} {sum}"), "failed", &stream).0, Some(3), "not while the interface fails by itself");
    // a second put back keeps the first one's folder: each has its own, and the list names both
    std::fs::write(docs.join("aaaa-1111.metadata"), "changed again").unwrap();
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let (code, said, _) = run_with(&format!("restore {size} {sum}"), "", &stream);
    assert_eq!(code, Some(0), "{said}");
    let (code, listed, log) = run("replaced-list", "");
    assert!(code == Some(0) && log.is_empty(), "{listed}");
    let folders = super::backup::replaced_of(&listed);
    assert_eq!(folders.len(), 2, "{listed}");
    assert_eq!(folders[1]["name"], first.as_str(), "newest first");
    assert_eq!(folders[1]["documents"], 1);
    // the first one taken back: the documents of then come back, and the ones they replace are kept in turn
    let (code, said, log) = run(&format!("replaced-restore {first}"), "");
    assert!(code == Some(0) && said.starts_with("homecloud-link replaced-restore code=0 replaced=") && log.contains("guarded"), "{said}");
    assert_eq!(std::fs::read_to_string(docs.join("aaaa-1111.metadata")).unwrap(), "changed");
    assert!(docs.join("aaaa-1111.highlights").is_dir() && !docs.join("aaaa-1111/page.rm").exists() && !at(&format!("home/root/.homecloud/replaced/{first}")).exists());
    assert_eq!(super::backup::replaced_of(&run("replaced-list", "").1).len(), 2, "the one taken back is gone, the one it made is there");
    for bad in ["replaced-restore", "replaced-restore ../x", "replaced-restore 20261217T000000Z", "replaced-restore 20261217T000000Z.1 x", "replaced-restore 20261217T000000Z.1"] {
        let (code, _, log) = run(bad, "");
        assert!(matches!(code, Some(2) | Some(4)) && !log.contains("stop"), "{bad}: {log}");
    }
    // a swap a flat battery cut off is finished by the next put back before anything is deleted: here the first
    // entry of a document was moved aside, the second not yet, and the backup's entry is still to come in
    let cut = at("home/root/.homecloud/replaced/20261217T000001Z.7");
    let cut_swap = || {
        let staged = at("home/root/.homecloud/restore/staged/.local/share/remarkable/xochitl");
        std::fs::create_dir_all(&staged).unwrap();
        std::fs::write(staged.join("cccc-3333.metadata"), "from the backup").unwrap();
        std::fs::write(docs.join("cccc-3333.metadata"), "old").unwrap();
        let _ = std::fs::remove_dir_all(&cut);
        std::fs::create_dir_all(&cut).unwrap();
        std::fs::write(cut.join("cccc-3333.content"), "old content").unwrap();
        std::fs::write(
            at("home/root/.homecloud/swap.journal"),
            format!("src {root}/home/root/.homecloud/restore/staged/.local/share/remarkable/xochitl\ndest {root}/home/root/.homecloud/replaced/20261217T000001Z.7\naside cccc-3333\n"),
        )
        .unwrap();
    };
    let swap_finished = |log: &str| {
        assert_eq!(std::fs::read_to_string(docs.join("cccc-3333.metadata")).unwrap(), "from the backup");
        assert_eq!(std::fs::read_to_string(cut.join("cccc-3333.metadata")).unwrap(), "old");
        assert!(cut.join("cccc-3333.content").exists() && !at("home/root/.homecloud/swap.journal").exists() && !at("home/root/.homecloud/restore").exists());
        assert!(log.contains("xovi-start guarded") && !at("masked").exists(), "the interface runs again: {log}");
    };
    cut_swap();
    let (code, _, log) = run_with(&format!("restore {size} {}", "0".repeat(64)), "", &stream);
    assert_eq!(code, Some(4), "the new put back itself does not arrive whole: {log}");
    swap_finished(&log);
    // the list says one is pending, and any action that writes finishes it first, before it runs
    cut_swap();
    let (code, listed, log) = run("replaced-list", "");
    assert!(code == Some(0) && listed.lines().any(|l| l == "swap pending") && !log.contains("stop"), "{listed}");
    let (code, said, log) = run("swap-finish", "");
    assert_eq!((code, said.as_str()), (Some(0), "homecloud-link swap-finish done"), "{log}");
    swap_finished(&log);
    assert!(!run("replaced-list", "").1.contains("swap pending"));
    cut_swap();
    let (code, _, _) = run("trial maybe", "");
    assert_eq!(code, Some(2));
    assert!(at("home/root/.homecloud/swap.journal").exists(), "a word refused before the lock finishes nothing");
    let (_, _, log) = run("code abcdefgh", "");
    swap_finished(&log);
    // a run cut off while it had the interface stopped finishes the swap it left before the interface starts
    std::fs::write(
        at("onstop"),
        format!(
            "[ -f \"{root}/cut-once\" ] || {{ : > \"{root}/cut-once\"; mkdir -p \"{root}/home/root/.homecloud/restore/staged/.local/share/remarkable/xochitl\" \"{root}/home/root/.homecloud/replaced/20261217T000001Z.7\"; \
             echo 'from the backup' > \"{root}/home/root/.homecloud/restore/staged/.local/share/remarkable/xochitl/cccc-3333.metadata\"; \
             printf 'src {root}/home/root/.homecloud/restore/staged/.local/share/remarkable/xochitl\\ndest {root}/home/root/.homecloud/replaced/20261217T000001Z.7\\n' > \"{root}/home/root/.homecloud/swap.journal\"; \
             kill -TERM $(cut -d' ' -f1 \"{root}/run/homecloud-link.lock\"); }}\n"
        ),
    )
    .unwrap();
    std::fs::write(docs.join("cccc-3333.metadata"), "old").unwrap();
    let (_, _, log) = run("restart", "");
    let _ = std::fs::remove_file(at("onstop"));
    let _ = std::fs::remove_file(at("cut-once"));
    assert_eq!(std::fs::read_to_string(docs.join("cccc-3333.metadata")).unwrap().trim(), "from the backup", "{log}");
    assert!(!at("home/root/.homecloud/swap.journal").exists() && log.contains("xovi-start") && !at("masked").exists(), "{log}");
    std::fs::create_dir_all(docs.join("aaaa-1111")).unwrap();
    std::fs::write(docs.join("aaaa-1111/page.rm"), "lines").unwrap();
    // Files: anything listed or read; only what is under /home/root written, and never the link's own
    let home = format!("{root}/home/root");
    let (code, said, _) = run_with("files-list", "", format!("{home}/.local/share/remarkable/xochitl\n").as_bytes());
    assert_eq!(code, Some(0), "{said}");
    let listed: Vec<&str> = said.lines().skip(1).collect();
    assert!(listed.iter().any(|l| l.starts_with("d ") && l.ends_with(" aaaa-1111")) && listed.iter().any(|l| l.starts_with("f ") && l.ends_with(" bbbb-2222.metadata")), "{said}");
    let (code, said, _) = run_with("files-get", "", format!("{home}/.local/share/remarkable/xochitl/aaaa-1111/page.rm\n").as_bytes());
    assert_eq!((code, said.as_str()), (Some(0), "lines"));
    // keys, the link's own files and passwords never go to the browser, a link to them neither; a file that holds a
    // cloud token only when confirmed, and the listing says which is which
    std::fs::create_dir_all(at("home/root/.ssh")).unwrap();
    std::fs::write(at("home/root/.ssh/authorized_keys"), "CHANGE_ME").unwrap();
    std::fs::create_dir_all(at("home/root/rmfakecloud")).unwrap();
    std::fs::write(at("home/root/rmfakecloud/proxy.key"), "CHANGE_ME").unwrap();
    std::fs::create_dir_all(at("home/root/.homecloud")).unwrap();
    std::fs::write(at("home/root/.homecloud/link.sh"), "CHANGE_ME").unwrap();
    std::fs::write(at("home/root/rmfakecloud/proxy.pem"), "CHANGE_ME").unwrap();
    for kept in [".ssh/authorized_keys", "rmfakecloud/proxy.key", ".homecloud/link.sh", "rmfakecloud/proxy.pem"] {
        let (code, said, _) = run_with("files-get", "", format!("{home}/{kept}\n").as_bytes());
        assert_eq!((code, said.as_str()), (Some(2), ""), "{kept}");
    }
    // the kernel's memory, a process's page map, open files and mapped files, and the firmware's tables neither
    for kept in ["/proc/kcore", "/proc/1/pagemap", "/sys/firmware/efi/efivars/x", "/etc/ssl/private/server.pem", "/proc/self/fd/0", "/proc/1/fd/3", "/proc/1/fdinfo/3", "/proc/1/task/1/fd/3", "/proc/1/map_files/400000-401000"] {
        let (code, said, _) = run_with("files-get", "", format!("{kept}\n").as_bytes());
        assert_eq!((code, said.as_str()), (Some(2), ""), "{kept}");
    }
    std::fs::create_dir_all(at("home/root/.config/remarkable")).unwrap();
    std::fs::write(at("home/root/.config/remarkable/xochitl.conf"), "[General]\n").unwrap();
    let conf = format!("{home}/.config/remarkable/xochitl.conf");
    // the interface's settings hold the Wi-Fi passwords: never downloaded, confirmed or not
    assert_eq!(run_with("files-get", "", format!("{conf}\nconfirmed\n").as_bytes()).0, Some(2));
    // a client's config.qml holds its cloud token: only once confirmed
    std::fs::create_dir_all(at("home/root/.config/obsidian")).unwrap();
    std::fs::write(at("home/root/.config/obsidian/config.qml"), "token").unwrap();
    let qml = format!("{home}/.config/obsidian/config.qml");
    assert_eq!(run_with("files-get", "", format!("{qml}\n").as_bytes()).0, Some(7));
    assert_eq!(run_with("files-get", "", format!("{qml}\nyes\n").as_bytes()).0, Some(7));
    assert_eq!(run_with("files-get", "", format!("{qml}\nconfirmed\n").as_bytes()), (Some(0), "token".to_string(), String::new()));
    let listed = run_with("files-list", "", format!("{home}/rmfakecloud\n").as_bytes()).1;
    assert!(listed.lines().any(|l| l.starts_with("k ") && l.ends_with(" proxy.key")), "{listed}");
    assert!(run_with("files-list", "", format!("{home}/.config/remarkable\n").as_bytes()).1.lines().any(|l| l.starts_with("k ") && l.ends_with(" xochitl.conf")));
    assert!(run_with("files-list", "", format!("{home}/.config/obsidian\n").as_bytes()).1.lines().any(|l| l.starts_with("t ") && l.ends_with(" config.qml")));
    let mut put = format!("{home}/notes with space.txt\n").into_bytes();
    put.extend_from_slice(b"two\nlines");
    // a part an upload cut off left behind goes with the next upload there
    std::fs::write(at("home/root/.homecloud-upload.999999"), "part").unwrap();
    let (code, said, _) = run_with("files-put 9", "", &put);
    assert_eq!((code, said.as_str(), std::fs::read_to_string(at("home/root/notes with space.txt")).unwrap()), (Some(0), "homecloud-link files-put 9", "two\nlines".to_string()));
    assert!(!at("home/root/.homecloud-upload.999999").exists());
    // a name that is taken: replaced only when asked to
    let mut again = format!("{home}/notes with space.txt\n").into_bytes();
    again.extend_from_slice(b"new");
    assert_eq!(run_with("files-put 3", "", &again).0, Some(7));
    assert_eq!(std::fs::read_to_string(at("home/root/notes with space.txt")).unwrap(), "two\nlines");
    assert_eq!(run_with("files-put 3 replace", "", &again).0, Some(0));
    assert_eq!(std::fs::read_to_string(at("home/root/notes with space.txt")).unwrap(), "new");
    // the size is said and must arrive, with room for it; else nothing is written and no part stays
    let mut short = format!("{home}/short.txt\n").into_bytes();
    short.extend_from_slice(b"abc");
    for (cmd, code) in [("files-put", 2), ("files-put x", 2), ("files-put 3 maybe", 2), ("files-put 5", 4), ("files-put 2", 4), ("files-put 999999999999", 4), ("files-put 999999999999999", 2)] {
        assert_eq!(run_with(cmd, "", &short).0, Some(code), "{cmd}");
        assert!(!at("home/root/short.txt").exists(), "{cmd}");
    }
    let parts = std::fs::read_dir(at("home/root")).unwrap().filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().starts_with(".homecloud-upload.")).count();
    assert_eq!(parts, 0, "no part stays");
    // the interface's settings folder and file are changed through Settings only
    for (action, input) in [
        ("files-rename", format!("{home}/.config/remarkable\n{home}/.config/gone\n")),
        ("files-delete", format!("{home}/.config/remarkable\n")),
        ("files-delete", format!("{home}/.config/remarkable/xochitl.conf\n")),
        ("files-rename", format!("{home}/.config/remarkable/xochitl.conf\n{home}/x.conf\n")),
        ("files-put 1 replace", format!("{home}/.config/remarkable/xochitl.conf\nx")),
    ] {
        assert_eq!(run_with(action, "", input.as_bytes()).0, Some(2), "{action} {input}");
    }
    assert!(at("home/root/.config/remarkable/xochitl.conf").exists());
    assert_eq!(run_with("files-mkdir", "", format!("{home}/made\n").as_bytes()).0, Some(0));
    assert!(at("home/root/made").is_dir());
    assert_eq!(run_with("files-rename", "", format!("{home}/notes with space.txt\n{home}/made/notes.txt\n").as_bytes()).0, Some(0));
    assert!(at("home/root/made/notes.txt").exists());
    assert_eq!(run_with("files-delete", "", format!("{home}/made\n").as_bytes()).0, Some(4), "a folder with something in it stays");
    assert_eq!(run_with("files-delete", "", format!("{home}/made/notes.txt\n").as_bytes()).0, Some(0));
    assert_eq!(run_with("files-delete", "", format!("{home}/made\n").as_bytes()).0, Some(0));
    assert!(!at("home/root/made").exists());
    std::fs::create_dir_all(at("home/root/.ssh")).unwrap();
    std::fs::write(at("home/root/.ssh/authorized_keys"), "key").unwrap();
    for (action, input) in [
        ("files-put 1", "/etc/passwd\nx".to_string()),
        ("files-put 1", format!("{home}/../escape\nx")),
        ("files-put 1 replace", format!("{home}/.ssh/authorized_keys\nx")),
        ("files-delete", format!("{home}/.ssh/authorized_keys\n")),
        ("files-delete", format!("{home}/.ssh\n")),
        ("files-delete", format!("{home}/.homecloud/backup\n")),
        ("files-rename", format!("{home}/.ssh\n{home}/gone\n")),
        ("files-delete", format!("{home}/.local/share/remarkable/xochitl\n")),
        ("files-mkdir", "relative\n".to_string()),
        ("files-list", format!("{home}/x\u{1b}[2J\n")),
    ] {
        assert_eq!(run_with(action, "", input.as_bytes()).0, Some(2), "{action} {input}");
    }
    assert_eq!(std::fs::read_to_string(at("home/root/.ssh/authorized_keys")).unwrap(), "key");
    // a link under /home/root that leads out of it is not written through
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(dir.path().join("run"), at("home/root/out")).unwrap();
        assert_eq!(run_with("files-put 1", "", format!("{home}/out/x\ny").as_bytes()).0, Some(2));
        assert!(!at("run/x").exists());
    }
    // without xovi: a plain restart, the limit reset first
    xovi_start(false);
    let (code, said, log) = run("restart", "");
    assert_eq!((code, said.as_str(), log), (Some(0), "homecloud-link restarted none", format!("{reload}{stop}{reset}systemctl start xochitl.service\n{unmask}")));
    assert!(!at("masked").exists());
    let (code, said, _) = run("proxy http://192.0.2.10:3000", "");
    assert_eq!((code, said.as_str()), (Some(0), "homecloud-link proxy installed none"));
    // a newer dispatcher over the key: whole and with its sha256, or nothing changes
    std::fs::create_dir_all(at("home/root/.homecloud")).unwrap();
    std::fs::write(at("home/root/.homecloud/link.sh"), "#!/bin/sh\nold\n").unwrap();
    let newer = "#!/bin/sh\n# newer\n";
    let sum = super::proxy::sha256(newer.as_bytes());
    assert_eq!(run_with(&format!("dispatcher-put {}", "0".repeat(64)), "", newer.as_bytes()).0, Some(4));
    assert_eq!(run_with("dispatcher-put x", "", newer.as_bytes()).0, Some(2));
    let other = "echo not a dispatcher\n";
    assert_eq!(run_with(&format!("dispatcher-put {}", super::proxy::sha256(other.as_bytes())), "", other.as_bytes()).0, Some(4));
    assert_eq!(std::fs::read_to_string(at("home/root/.homecloud/link.sh")).unwrap(), "#!/bin/sh\nold\n");
    let (code, said, _) = run_with(&format!("dispatcher-put {sum}"), "", newer.as_bytes());
    assert_eq!((code, said.as_str()), (Some(0), "homecloud-link dispatcher-put done"));
    assert_eq!(std::fs::read_to_string(at("home/root/.homecloud/link.sh")).unwrap(), newer);
    assert!(!at("home/root/.homecloud/link.sh.homecloud").exists());
    // unlinked: the cloud patches' token goes with the key, the integrations' files stay
    assert!(at("home/root/.config/homecloud/config.qml").exists());
    // a /home that runs full while the other keys are written leaves authorized_keys as it was
    let keys = "ssh-ed25519 CHANGE_ME owner\nssh-ed25519 CHANGE_ME other\ncommand=\"x\" ssh-ed25519 CHANGE_ME rmfakecloud-link-test\n";
    std::fs::write(at("home/root/.ssh/authorized_keys"), keys).unwrap();
    script("bin/grep", &format!("if [ -f \"{root}/fullhome\" ] && [ \"$1\" = -v ]; then /usr/bin/grep \"$@\" | /usr/bin/head -n 1; exit 2; fi\nexec /usr/bin/grep \"$@\""));
    std::fs::write(at("fullhome"), "").unwrap();
    let (code, _, _) = run("unlink", "");
    assert_eq!(code, Some(4));
    assert_eq!(std::fs::read_to_string(at("home/root/.ssh/authorized_keys")).unwrap(), keys);
    assert!(!at("home/root/.ssh/authorized_keys.homecloud").exists() && at("home/root/.config/homecloud/config.qml").exists());
    std::fs::remove_file(at("fullhome")).unwrap();
    std::fs::remove_file(at("bin/grep")).unwrap();
    assert_eq!(run("unlink", "").1, "homecloud-link unlinked");
    assert_eq!(std::fs::read_to_string(at("home/root/.ssh/authorized_keys")).unwrap(), "ssh-ed25519 CHANGE_ME owner\nssh-ed25519 CHANGE_ME other\n");
    assert!(!at("home/root/.config/homecloud/config.qml").exists() && at("home/root/.config/rmpaprika/config.qml").exists());
}

#[tokio::test]
async fn the_fonts_in_the_tablets_interface_are_kept_and_the_program_is_not() {
    let data = tempfile::tempdir().unwrap();
    let fonts = data.path().join("fonts");
    let links = Links::new(data.path());
    let (address, _) = tablet(host_key(1), "SSH-2.0-dropbear_2025.89", false).await;
    links.probe(DEVICE, &address).await.unwrap();
    confirm_link(&links, DEVICE, Secret::new(PASSWORD)).await.unwrap();
    let plan = Action::FetchFonts.plan();
    assert!(plan.check().is_ok() && !plan.steps.iter().any(|s| matches!(s, Step::Write { .. })), "nothing on the tablet changes");
    assert_eq!(Action::from_name("fetch-fonts"), Some(Action::FetchFonts));
    let result = links.run(DEVICE, Action::FetchFonts, &Input { fonts: fonts.clone(), ..Input::default() }).await.unwrap();
    assert_eq!(result["saved"][0]["file"], "reMarkableSans-Regular.ttf");
    assert_eq!(result["other"], 1, "{result}");
    let kept: Vec<String> = std::fs::read_dir(&fonts).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    assert_eq!(kept, ["reMarkableSans-Regular.ttf"]);
    assert_eq!(links.info(DEVICE).unwrap().fonts_software, "3.29.1.0", "the software they came from is kept");
    // nothing of the program is written anywhere in the data folder
    let all: Vec<_> = walkdir(data.path());
    assert!(all.iter().all(|p| !p.ends_with("xochitl") && std::fs::metadata(p).map_or(0, |m| m.len()) < 1 << 20), "{all:?}");
    // an older dispatcher is asked to link again
    let (address, _) = tablet_with(host_key(2), "SSH-2.0-dropbear_2025.89", false, 7).await;
    links.probe("RM03B0000000000", &address).await.unwrap();
    confirm_link(&links, "RM03B0000000000", Secret::new(PASSWORD)).await.unwrap();
    assert_eq!(links.run("RM03B0000000000", Action::FetchFonts, &Input { fonts, ..Input::default() }).await.unwrap_err(), LinkError::Outdated);
}

fn walkdir(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() {
            out.extend(walkdir(&p));
        } else {
            out.push(p);
        }
    }
    out
}

#[test]
fn the_system_action_only_reads() {
    let block = DISPATCHER.split("\n    system)\n").nth(1).unwrap().split("\n        ;;\n").next().unwrap();
    // its commands, not its comments
    let block: String = block.lines().filter(|l| !l.trim_start().starts_with('#')).collect::<Vec<_>>().join("\n");
    for word in ["rm ", "mv ", "cp ", " of=", "tee", " >", ">>", "systemctl stop", "systemctl start", "systemctl restart", "mask", "--switch", "09-swupdate-args", "swupdate", "mount", "kill", "reboot", "echo 1"] {
        assert!(!block.contains(word), "the system action has {word:?}");
    }
    for read in ["rootdev --active", "rootdev --next-boot", "swu_status", "AutoUpdate", "is-active update-engine", "/proc/$p/maps", "apk/db/installed", "state/osver", "is-enabled update-engine", "hexdump"] {
        assert!(block.contains(read), "the system action reads {read:?}");
    }
}

#[test]
fn the_configs_say_an_address_and_a_sum_never_a_token() {
    let sum = "a".repeat(64);
    let read = super::configs_of(&format!("homecloud-link configs homecloud=https://cloud.example.com,{sum} rmobsidian=none rmpaprika=https://cloud.example.com/paprika,none\n")).unwrap();
    assert_eq!(read.len(), 2);
    assert_eq!(read["homecloud"], super::ClientConfig { url: "https://cloud.example.com".into(), sum: sum.clone() });
    assert_eq!(read["rmpaprika"].sum, "", "a config.qml without a token");
    assert!(super::configs_of("homecloud-link configs homecloud=https://x,CHANGE_ME").is_none(), "only a sha256 is taken");
    assert!(super::configs_of("something else").is_none());
    // the dispatcher's read writes nothing and prints the token's sum only
    let block = DISPATCHER.split("\n    configs)\n").nth(1).unwrap().split("\n        ;;\n").next().unwrap();
    let block: String = block.lines().filter(|l| !l.trim_start().starts_with('#')).collect::<Vec<_>>().join("\n");
    for word in ["rm ", "mv ", "cp ", " of=", "tee", " >", ">>", "systemctl"] {
        assert!(!block.contains(word), "the configs action has {word:?}");
    }
    // the token goes into sha256sum only, and never into what is said
    assert!(block.lines().filter(|l| l.contains("$tok")).all(|l| l.contains("sha256sum") || l.contains("[ -n \"$tok\" ]") || l.contains("tok=$(")), "{block}");
    assert!(block.lines().filter(|l| l.contains("said=")).all(|l| !l.contains("tok")));
}

#[tokio::test]
async fn repair_writes_a_clients_config_again_restarts_and_checks_it() {
    let data = tempfile::tempdir().unwrap();
    let links = Links::new(data.path());
    let (address, state) = tablet_with(host_key(3), "SSH-2.0-dropbear_2025.89", false, DISPATCHER_VERSION).await;
    links.probe(DEVICE, &address).await.unwrap();
    confirm_link(&links, DEVICE, Secret::new(PASSWORD)).await.unwrap();
    // the Home cloud page's config: a new token, written, the interface restarted, the file read back
    let cloud = Input { cloud_url: "https://cloud.example.com".into(), uid: "admin".into(), client: "homecloud".into(), ..Input::default() };
    let done = links.run(DEVICE, Action::RepairConfig, &cloud).await.unwrap();
    let info = links.info(DEVICE).unwrap();
    assert_eq!((done["restarted"].as_bool(), done["url"].as_str()), (Some(true), Some("https://cloud.example.com")));
    assert_eq!(info.configs["homecloud"].sum, info.cloud_token, "the tablet's file holds the token this server keeps");
    assert_eq!(state.lock().restarted, 1);
    // a client's: its config.qml with the token, kept here once the tablet has it, then a restart
    let kept = Arc::new(Mutex::new(0));
    let k = kept.clone();
    let paprika = Input { client: "rmpaprika".into(), config: "    property string url: \"https://cloud.example.com/paprika\"\n    property string token: \"T\"\n".into(), keep: Some(Keep(Arc::new(move || { *k.lock() += 1; Ok(()) }))), ..Input::default() };
    let done = links.run(DEVICE, Action::RepairConfig, &paprika).await.unwrap();
    assert_eq!((done["sum"].as_str(), *kept.lock(), state.lock().restarted), (Some(super::proxy::sha256(b"T").as_str()), 1, 2));
    assert_eq!(links.info(DEVICE).unwrap().configs["rmpaprika"].url, "https://cloud.example.com/paprika");
    // refused while the interface fails by itself, before anything is written; another name is refused
    state.lock().failing = true;
    assert_eq!(links.run(DEVICE, Action::RepairConfig, &paprika).await.unwrap_err(), LinkError::Failing);
    state.lock().failing = false;
    assert_eq!(*kept.lock(), 1);
    let other = Input { client: "../ssh".into(), ..Input::default() };
    assert!(matches!(links.run(DEVICE, Action::RepairConfig, &other).await.unwrap_err(), LinkError::Refused(_)));
    // Check link reads the files again
    state.lock().clients.clear();
    assert!(links.check(DEVICE).await.unwrap().configs.is_empty(), "no config.qml left on the tablet");
    let plan = Action::RepairConfig.plan();
    assert!(plan.check().is_ok() && Action::from_name("repair-config") == Some(Action::RepairConfig) && plan.steps.iter().any(|s| matches!(s, Step::Restart { .. })));
    // refusals counted for the page, forgotten after a repair
    for _ in 0..3 {
        super::note_refused("rmpaprika");
    }
    super::note_refused("not-a-client");
    assert_eq!((super::refused_lately("rmpaprika"), super::refused_lately("not-a-client")), (3, 0));
    super::forget_refused("rmpaprika");
    assert_eq!(super::refused_lately("rmpaprika"), 0);
}

#[tokio::test]
async fn vellum_actions_run_through_the_link_with_their_names_checked_first() {
    let data = tempfile::tempdir().unwrap();
    let links = Links::new(data.path());
    // a wrong action or name is refused before anything else, even for a tablet that is not linked
    for (action, arg) in [("vellum-state", "demo"), ("vellum-add", ""), ("vellum-add", "-x"), ("vellum-add", "a b"), ("vellum-del", "all"), ("vellum-add", "all"), ("vellum-run", "demo"), ("vellum-add", &"a".repeat(65)), ("vellum-add", "a;reboot")] {
        assert!(matches!(links.vellum(DEVICE, action, arg).await, Err(LinkError::Refused(_))), "{action} {arg:?}");
    }
    assert_eq!(links.vellum(DEVICE, "vellum-state", "").await.unwrap_err(), LinkError::NotLinked);
    let (address, state) = tablet_with(host_key(3), "SSH-2.0-dropbear_2025.89", false, DISPATCHER_VERSION).await;
    links.probe(DEVICE, &address).await.unwrap();
    confirm_link(&links, DEVICE, Secret::new(PASSWORD)).await.unwrap();
    let read = links.vellum(DEVICE, "vellum-state", "").await.unwrap();
    assert!(read.code == Some(0) && read.stdout.contains("installed demo 1.0.0-r1"));
    let added = links.vellum(DEVICE, "vellum-add", "demo").await.unwrap();
    assert!(added.stdout.trim_end().ends_with("code=0 ui=running"), "{}", added.stdout);
    links.vellum(DEVICE, "vellum-upgrade", "all").await.unwrap();
    // the version the server planned goes as the third word; the last run's output is read back
    links.vellum_planned(DEVICE, "vellum-upgrade", "demo", "1.1.0-r0").await.unwrap();
    assert!(links.vellum_planned(DEVICE, "vellum-log", "", "").await.unwrap().stdout.contains("running=no code=0"));
    for (action, arg, version) in [("vellum-del", "demo", "1.0"), ("vellum-upgrade", "all", "1.0"), ("vellum-add", "demo", "-1"), ("vellum-add", "demo", "1 0"), ("vellum-log", "", "1.0"), ("vellum-log", "demo", "")] {
        assert!(matches!(links.vellum_planned(DEVICE, action, arg, version).await, Err(LinkError::Refused(_))), "{action} {arg} {version}");
    }
    assert_eq!(state.lock().vellum, ["vellum-add demo", "vellum-upgrade all", "vellum-upgrade demo 1.1.0-r0"]);
    assert!(!links.info(DEVICE).unwrap().system.is_empty(), "the system is read again after a write");
    // not while the interface fails by itself; not with an older dispatcher
    state.lock().failing = true;
    assert_eq!(links.vellum(DEVICE, "vellum-del", "demo").await.unwrap_err(), LinkError::Failing);
    state.lock().failing = false;
    assert_eq!(state.lock().vellum.len(), 3);
    let (older, _) = tablet_with(host_key(4), "SSH-2.0-dropbear_2025.89", false, VELLUM_DISPATCHER - 1).await;
    let other = Links::new(data.path());
    other.probe("RM02B0000000002", &older).await.unwrap();
    confirm_link(&other, "RM02B0000000002", Secret::new(PASSWORD)).await.unwrap();
    assert_eq!(other.vellum("RM02B0000000002", "vellum-state", "").await.unwrap_err(), LinkError::Outdated);
    // a planned version and the log need dispatcher 61
    let (before, before_state) = tablet_with(host_key(5), "SSH-2.0-dropbear_2025.89", false, VELLUM_TRIAL_DISPATCHER - 1).await;
    other.probe("RM02B0000000003", &before).await.unwrap();
    confirm_link(&other, "RM02B0000000003", Secret::new(PASSWORD)).await.unwrap();
    assert_eq!(other.vellum_planned("RM02B0000000003", "vellum-add", "demo", "1.0.0-r1").await.unwrap_err(), LinkError::Outdated);
    assert_eq!(other.vellum_planned("RM02B0000000003", "vellum-log", "", "").await.unwrap_err(), LinkError::Outdated);
    assert!(before_state.lock().vellum.is_empty(), "nothing ran");
    // a link that ends before the tablet's action does: the server reads the unit's log over a new connection
    state.lock().drops_vellum = true;
    let logs = state.lock().vellum_logs;
    let e = links.vellum(DEVICE, "vellum-add", "demo").await.unwrap_err().to_string();
    assert!(e.contains("the link ended before the tablet's Vellum action did") && e.contains("the tablet finishes it"), "{e}");
    assert_eq!(state.lock().vellum_logs, logs + 1, "vellum-log read after");
    // a writing action needs the dispatcher whose unit carries it whole; reading does not
    let (unitless, unitless_state) = tablet_with(host_key(6), "SSH-2.0-dropbear_2025.89", false, VELLUM_UNIT_DISPATCHER - 1).await;
    other.probe("RM02B0000000004", &unitless).await.unwrap();
    confirm_link(&other, "RM02B0000000004", Secret::new(PASSWORD)).await.unwrap();
    assert_eq!(other.vellum("RM02B0000000004", "vellum-add", "demo").await.unwrap_err(), LinkError::Outdated);
    assert!(other.vellum("RM02B0000000004", "vellum-state", "").await.is_ok());
    assert!(unitless_state.lock().vellum.is_empty(), "nothing ran");
    // several names in one vellum-del: their form is checked first, and they need dispatcher 65
    let seventeen = (0..17).map(|i| format!("p{i}")).collect::<Vec<_>>().join(",");
    for arg in [",demo", "demo,", "demo,,other", "demo,all", "demo,-x", "demo other", seventeen.as_str()] {
        assert!(matches!(links.vellum_planned(DEVICE, "vellum-del", arg, "").await, Err(LinkError::Refused(_))), "{arg}");
    }
    assert!(matches!(links.vellum_planned(DEVICE, "vellum-add", "demo,other", "").await, Err(LinkError::Refused(_))));
    let ran = state.lock().vellum.len();
    let _ = links.vellum(DEVICE, "vellum-del", "demo,other").await;
    assert_eq!(state.lock().vellum.get(ran).map(String::as_str), Some("vellum-del demo,other"), "one action for both");
    let (single, single_state) = tablet_with(host_key(7), "SSH-2.0-dropbear_2025.89", false, super::VELLUM_MANY_DISPATCHER - 1).await;
    other.probe("RM02B0000000005", &single).await.unwrap();
    confirm_link(&other, "RM02B0000000005", Secret::new(PASSWORD)).await.unwrap();
    assert_eq!(other.vellum("RM02B0000000005", "vellum-del", "demo,other").await.unwrap_err(), LinkError::Outdated);
    assert!(single_state.lock().vellum.is_empty(), "nothing ran");
}

#[tokio::test]
async fn the_converter_is_installed_from_the_pinned_build_in_the_image_and_removed() {
    let data = tempfile::tempdir().unwrap();
    let links = Links::new(data.path());
    let (address, state) = tablet_with(host_key(3), "SSH-2.0-dropbear_2025.89", false, DISPATCHER_VERSION).await;
    links.probe(DEVICE, &address).await.unwrap();
    confirm_link(&links, DEVICE, Secret::new(PASSWORD)).await.unwrap();
    // the image's folder, and a pin of the files the test writes there
    let built = data.path().join("rmconverter");
    std::fs::create_dir(&built).unwrap();
    let files: [(&str, &[u8]); 4] = [("rm-convert-aarch64", b"made up aarch64 program"), ("rm-convert-armv7", b"made up armv7 program"), ("rm-convert.sh", b"made up hook"), ("rm-convert-3.29.qmd", b"made up patch")];
    let mut pin = "# commit 0123456789abcdef0123456789abcdef01234567\n".to_string();
    for (name, d) in files {
        pin += &format!("{}  {name}\n", super::proxy::sha256(d));
    }
    super::converter::set_for_test(Some((Box::leak(pin.into_boxed_str()), built.clone())));
    let states = |s: &str| super::pieces::states(&[("converter".to_string(), s.to_string())].into_iter().collect(), DISPATCHER_VERSION).get("converter").map(|p| (p.state, p.installed.clone()));
    let old = super::proxy::sha256(b"the program an older server's image held");
    // an image without the build refuses before anything is written, and offers no row to a tablet without it
    assert!(matches!(links.run(DEVICE, Action::InstallConverter, &Input::default()).await.unwrap_err(), LinkError::Refused(e) if e.contains("no rmConverter build")));
    assert_eq!(states("none"), None);
    // a file that is not the one pinned is refused, and nothing is written
    for (name, d) in files {
        std::fs::write(built.join(name), d).unwrap();
    }
    std::fs::write(built.join("rm-convert.sh"), b"a hook someone changed").unwrap();
    assert!(matches!(links.run(DEVICE, Action::InstallConverter, &Input::default()).await.unwrap_err(), LinkError::Refused(e) if e.contains("rm-convert.sh") && e.contains("checksum")));
    assert!(state.lock().clients.is_empty());
    std::fs::write(built.join("rm-convert.sh"), b"made up hook").unwrap();
    // the program of the tablet's board, the hook and the patch
    assert_eq!(super::converter::files("reMarkable 2.0").unwrap()[0], "rm-convert-armv7");
    assert!(super::converter::files("a board no one makes").is_none());
    let done = links.run(DEVICE, Action::InstallConverter, &Input::default()).await.unwrap();
    assert_eq!((done["converter"].as_str(), done["mods"].as_bool()), (Some("01234567"), Some(true)));
    {
        let st = state.lock();
        let sent: Vec<_> = st.clients.iter().map(|(n, d)| (n.as_str(), d.as_slice())).collect();
        assert_eq!(sent, [("rm-convert/rm-convert", &b"made up aarch64 program"[..]), ("rm-convert/rm-convert.sh", b"made up hook"), ("rm-convert/rm-convert-3.29.qmd", b"made up patch")]);
        assert_eq!(st.restarted, 1);
    }
    assert!(Action::InstallConverter.plan().check().is_ok() && Action::RemoveConverter.plan().check().is_ok(), "everything it writes or removes is under /home/root");
    // the row: either board's pinned program is current; any other, such as an older image's, is an update
    let (a, b) = (super::proxy::sha256(files[0].1), super::proxy::sha256(files[1].1));
    assert_eq!((states("none").map(|s| s.0), states(&a).map(|s| s.0), states(&b).map(|s| s.0)), (Some("none"), Some("current"), Some("current")));
    assert_eq!(states(&old), Some(("update", old[..8].to_string())));
    // removed: the files and the unit by the dispatcher, then a restart
    let done = links.run(DEVICE, Action::RemoveConverter, &Input::default()).await.unwrap();
    assert_eq!(done["removed"].as_bool(), Some(true));
    {
        let st = state.lock();
        assert_eq!((st.removed.last().map(String::as_str), st.restarted), (Some("rm-convert"), 2));
    }
    super::converter::set_for_test(None);
}

/// A tar entry as the tests make them: a header named `name`, of `kind`, with `data`, padded.
fn tar_entry(name: &str, kind: u8, data: &[u8]) -> Vec<u8> {
    let mut h = [0u8; 512];
    h[100..108].copy_from_slice(b"0000644\0");
    h[124..136].copy_from_slice(format!("{:011o}\0", data.len()).as_bytes());
    h[156] = kind;
    let mut out = super::backup::renamed_for_tests(&h, name).to_vec();
    out.extend_from_slice(data);
    out.resize(out.len() + (512 - data.len() % 512) % 512, 0);
    out
}

#[test]
fn a_restore_sends_only_the_documents_and_the_settings_as_a_copy() {
    let dir = tempfile::tempdir().unwrap();
    let (backup, out) = (dir.path().join("b.tar"), dir.path().join("r.tar"));
    let mut tar = Vec::new();
    tar.extend(tar_entry("./.local/share/remarkable/xochitl/", b'5', b""));
    tar.extend(tar_entry("./.local/share/remarkable/xochitl/aaaa-1111.metadata", b'0', b"{}"));
    // a long path, as a document's page has, goes into the prefix field and back
    let long = format!("./.local/share/remarkable/xochitl/{}/{}.rm", "a".repeat(36), "b".repeat(80));
    tar.extend(tar_entry(&long, b'0', b"lines"));
    tar.extend(tar_entry("./.config/remarkable/xochitl.conf", b'0', b"[General]\nUserToken=CHANGE_ME\n"));
    // left out: anything outside the documents folder, and a path that climbs out of it
    tar.extend(tar_entry("./.ssh/authorized_keys", b'0', b"key"));
    tar.extend(tar_entry("./.local/share/remarkable/xochitl/../../../.ssh/x", b'0', b"key"));
    tar.extend([0u8; 1024]);
    std::fs::write(&backup, &tar).unwrap();
    let size = super::backup::restore_stream(&backup, &out, "20261217T000000Z").unwrap();
    let sent = std::fs::read(&out).unwrap();
    assert_eq!(sent.len() as u64, size);
    let files: Vec<(String, Vec<u8>)> = super::tar::files(&sent);
    let names: Vec<&str> = files.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, [".local/share/remarkable/xochitl/aaaa-1111.metadata", long.trim_start_matches("./"), ".homecloud/backup/xochitl.conf.20261217T000000Z.0"]);
    assert_eq!(files[1].1, b"lines");
    // a link refuses the whole backup; so does a long name with no entry after it or past 4096 bytes, or a
    // damaged or cut backup, or one without documents
    let mut t = tar_entry("./.local/share/remarkable/xochitl/l", b'2', b"");
    t.extend([0u8; 1024]);
    std::fs::write(&backup, &t).unwrap();
    assert!(super::backup::restore_stream(&backup, &out, "20261217T000000Z").is_err());
    let mut t = tar_entry("././@LongLink", b'L', b"./.local/share/remarkable/xochitl/x\0");
    t.extend([0u8; 1024]);
    std::fs::write(&backup, &t).unwrap();
    assert!(super::backup::restore_stream(&backup, &out, "x").unwrap_err().contains("long name"));
    let mut t = tar_entry("././@LongLink", b'L', &vec![b'a'; 5000]);
    t.extend([0u8; 1024]);
    std::fs::write(&backup, &t).unwrap();
    assert!(super::backup::restore_stream(&backup, &out, "x").unwrap_err().contains("long name"));
    let mut damaged = tar.clone();
    damaged[0] ^= 1;
    std::fs::write(&backup, &damaged).unwrap();
    assert!(super::backup::restore_stream(&backup, &out, "x").unwrap_err().contains("damaged"));
    std::fs::write(&backup, &tar[..700]).unwrap();
    assert!(super::backup::restore_stream(&backup, &out, "x").unwrap_err().contains("cut short"));
    let mut none = tar_entry("./.ssh/authorized_keys", b'0', b"key");
    none.extend([0u8; 1024]);
    std::fs::write(&backup, &none).unwrap();
    assert!(super::backup::restore_stream(&backup, &out, "x").unwrap_err().contains("no documents"));
    assert!(super::backup::backup_name("20261217T000000Z.tar") && !super::backup::backup_name("../20261217T000000Z.tar") && !super::backup::backup_name("20261217X000000Z.tar"));
}

/// A backup as the tablet's tar writes it: a path over 100 characters, which no ustar split fits, comes as a GNU
/// long-name entry (`L`) before its header; a link's long target (`K`) is passed over with its link refused.
#[test]
fn a_backup_with_long_names_is_taken_and_sent_back_with_them() {
    let dir = tempfile::tempdir().unwrap();
    let (backup, out) = (dir.path().join("b.tar"), dir.path().join("r.tar"));
    // one part of 160 characters: no prefix and name split fits it
    let long = format!("./.local/share/remarkable/xochitl/aaaa-1111/{}.rm", "c".repeat(160));
    let mut tar = Vec::new();
    tar.extend(tar_entry("./.local/share/remarkable/xochitl/", b'5', b""));
    tar.extend(tar_entry("././@LongLink", b'L', format!("{long}\0").as_bytes()));
    tar.extend(tar_entry(&long[long.len() - 99..], b'0', b"lines"));
    // a long name that climbs out is left out like a short one
    let out_of = format!("./.local/share/remarkable/xochitl/../../../.ssh/{}", "k".repeat(120));
    tar.extend(tar_entry("././@LongLink", b'L', format!("{out_of}\0").as_bytes()));
    tar.extend(tar_entry("x", b'0', b"key"));
    tar.extend(tar_entry("./.local/share/remarkable/xochitl/aaaa-1111.metadata", b'0', b"{}"));
    tar.extend([0u8; 1024]);
    std::fs::write(&backup, &tar).unwrap();
    let size = super::backup::restore_stream(&backup, &out, "20261217T000000Z").unwrap();
    let sent = std::fs::read(&out).unwrap();
    assert_eq!(sent.len() as u64, size);
    let files = super::tar::files(&sent);
    let names: Vec<&str> = files.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, [long.trim_start_matches("./"), ".local/share/remarkable/xochitl/aaaa-1111.metadata"]);
    assert_eq!(files[0].1, b"lines");
    // a link with a long target is still refused
    let mut t = tar_entry("././@LongLink", b'K', format!("/{}\0", "t".repeat(120)).as_bytes());
    t.extend(tar_entry("./.local/share/remarkable/xochitl/l", b'2', b""));
    t.extend([0u8; 1024]);
    std::fs::write(&backup, &t).unwrap();
    assert!(super::backup::restore_stream(&backup, &out, "x").unwrap_err().contains("(2)"));
}

#[tokio::test]
async fn settings_and_backups_go_through_the_link() {
    let data = tempfile::tempdir().unwrap();
    let links = Arc::new(Links::new(data.path()));
    let (address, state) = tablet_with(host_key(3), "SSH-2.0-dropbear_2025.89", false, DISPATCHER_VERSION).await;
    links.probe(DEVICE, &address).await.unwrap();
    confirm_link(&links, DEVICE, Secret::new(PASSWORD)).await.unwrap();
    // Settings: read without the secret's value, copies newest first and only by their own names
    let conf = links.conf_read(DEVICE).await.unwrap();
    assert_eq!(conf["sections"][0]["settings"][1], serde_json::json!({"key": "UserToken", "hidden": true}));
    assert_eq!(conf["sections"][1]["name"], "Wifi");
    assert_eq!(conf["copies"], serde_json::json!(["xochitl.conf.20261217T170202Z.1762", "xochitl.conf.20261217T165439Z.92184"]));
    let ran = state.lock().ran.len();
    let done = links.conf_set(DEVICE, "General", "WebInterfaceEnabled", "true").await.unwrap();
    assert_eq!((done["backup"].as_str(), done["mods"].as_bool()), (Some("xochitl.conf.20261217T180000Z.7"), Some(true)));
    assert_eq!(state.lock().ran[ran..].last().unwrap(), &("conf-set General WebInterfaceEnabled".to_string(), "true\n".to_string()));
    // refused here before the tablet is asked: a secret, names that are not plain words, a value of more than a line
    for (section, key, value) in [("General", "UserToken", "x"), ("General", "devicetoken", "x"), ("Gen eral", "A", "x"), ("General", "A;B", "x"), ("General", "A", "x\ny"), ("General", "A", &"x".repeat(301))] {
        assert!(matches!(links.conf_set(DEVICE, section, key, value).await, Err(LinkError::Refused(_))), "{key}");
    }
    assert!(matches!(links.conf_restore(DEVICE, "../xochitl.conf").await, Err(LinkError::Refused(_))));
    links.conf_restore(DEVICE, "xochitl.conf.20261217T165439Z.92184").await.unwrap();
    assert_eq!(state.lock().ran.last().unwrap().0, "conf-restore xochitl.conf.20261217T165439Z.92184");
    state.lock().failing = true;
    assert!(matches!(links.conf_set(DEVICE, "General", "A", "x").await, Err(LinkError::Failing)));
    state.lock().failing = false;
    // a backup runs on its own, holding the tablet, and is kept only whole, readable by the server alone
    let wait = |links: Arc<Links>| async move {
        for _ in 0..100 {
            let list = links.backup_list(DEVICE, ACCOUNT);
            if list["job"]["ended"].as_str().is_some_and(|e| !e.is_empty()) {
                return list;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("the job did not end");
    };
    links.backup_start(DEVICE, None, ACCOUNT).unwrap();
    assert!(matches!(links.backup_start(DEVICE, None, ACCOUNT), Err(LinkError::HeldBy(h)) if h == "a backup"), "one at a time");
    let list = wait(links.clone()).await;
    assert_eq!((list["job"]["kind"].as_str(), list["job"]["error"].as_str(), list["job"]["total"].as_u64()), (Some("backup"), Some(""), Some(4096)));
    let name = list["backups"][0]["name"].as_str().unwrap().to_string();
    assert!(super::backup::backup_name(&name) && list["job"]["ended"] == name.as_str(), "{list}");
    assert!(list["job"]["files"].as_u64().is_some_and(|f| f > 0), "a kept backup says how many files its check read: {list}");
    let kept = links.backup_path(DEVICE, &name, ACCOUNT).unwrap();
    assert_eq!(std::fs::read_dir(kept.parent().unwrap()).unwrap().count(), 2, "nothing but the backup and its record is left");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&kept).unwrap().permissions().mode() & 0o777, 0o600);
    }
    // put back: the documents, and the settings as a copy, nothing else
    links.backup_start(DEVICE, Some(name.clone()), ACCOUNT).unwrap();
    let list = wait(links.clone()).await;
    assert_eq!((list["job"]["kind"].as_str(), list["job"]["ended"].as_str()), (Some("restore"), Some("restored")), "{list}");
    let (command, input) = state.lock().ran.last().unwrap().clone();
    let sent: Vec<String> = super::tar::files(input.as_bytes()).into_iter().map(|(n, _)| n).collect();
    assert_eq!(command, format!("restore {} {}", input.len(), super::proxy::sha256(input.as_bytes())), "the size and the sha256 of what is sent");
    assert_eq!(sent, [".local/share/remarkable/xochitl/aaaa-1111.metadata".to_string(), format!(".homecloud/backup/xochitl.conf.{}.0", name.trim_end_matches(".tar"))]);
    assert_eq!(list["job"]["files"].as_u64(), Some(sent.len() as u64), "a put back says how many files it sends: {list}");
    assert_eq!(std::fs::read_dir(kept.parent().unwrap()).unwrap().count(), 2, "the stream sent is not kept");
    // a restore on software it was not tested on is refused, and says so in the job
    state.lock().version = Some("3.30.0.1".into());
    links.check(DEVICE).await.unwrap();
    links.backup_start(DEVICE, Some(name.clone()), ACCOUNT).unwrap();
    let list = wait(links.clone()).await;
    assert!(list["job"]["error"].as_str().unwrap().contains("not tested"), "{list}");
    assert!(matches!(links.backup_start(DEVICE, Some("../link.json".into()), ACCOUNT), Err(LinkError::Refused(_))));
    // what put backs replaced: listed with what the tablet says of each, and taken back by name, only a name of its
    // own form reaching the tablet
    state.lock().version = Some("3.29.1.0".into());
    links.check(DEVICE).await.unwrap();
    let replaced = links.replaced_list(DEVICE).await.unwrap();
    assert_eq!(replaced["replaced"], serde_json::json!([{"name": "20261217T180000Z.42", "documents": 3, "size": 2097152}]));
    assert_eq!(replaced["pending"], true);
    links.swap_finish(DEVICE).await.unwrap();
    let taken = links.replaced_restore(DEVICE, "20261217T180000Z.42").await.unwrap();
    assert_eq!((taken["complete"].as_bool(), taken["replaced"].as_str()), (Some(true), Some("20261217T190000Z.43")));
    assert_eq!(state.lock().ran.last().unwrap().0, "replaced-restore 20261217T180000Z.42");
    for bad in ["../x", "20261217T180000Z", "20261217T180000Z.4 2", "2026121xT180000Z.4"] {
        assert!(matches!(links.replaced_restore(DEVICE, bad).await, Err(LinkError::Refused(_))), "{bad}");
    }
    links.backup_delete(DEVICE, &name, ACCOUNT).unwrap();
    assert!(links.backup_list(DEVICE, ACCOUNT)["backups"].as_array().unwrap().is_empty());
    assert_eq!(std::fs::read_dir(kept.parent().unwrap()).unwrap().count(), 0, "the record goes with the backup");
}

#[tokio::test]
async fn files_go_through_the_link_with_the_path_on_the_input() {
    let data = tempfile::tempdir().unwrap();
    let links = Links::new(data.path());
    let (address, state) = tablet_with(host_key(3), "SSH-2.0-dropbear_2025.89", false, DISPATCHER_VERSION).await;
    links.probe(DEVICE, &address).await.unwrap();
    confirm_link(&links, DEVICE, Secret::new(PASSWORD)).await.unwrap();
    let items = links.files_list(DEVICE, "/home/root").await.unwrap();
    let names: Vec<(&str, &str)> = items.iter().map(|i| (i["name"].as_str().unwrap(), i["kind"].as_str().unwrap())).collect();
    assert_eq!(names, [("alpha", "folder"), ("Zeta", "folder"), ("b.txt", "file"), ("out", "link")], "folders first, by name; a name with a slash is left out");
    // a file comes as it is, bytes and all; one too large ends the transfer
    let sink = data.path().join("got");
    assert_eq!(links.files_get(DEVICE, "/home/root/b.txt", false, &sink).await.unwrap(), 8);
    assert_eq!(std::fs::read(&sink).unwrap(), b"\x00binary\xff");
    assert_eq!(state.lock().ran.last().unwrap(), &("files-get".to_string(), "/home/root/b.txt\n\n".to_string()));
    // a file that holds a cloud token: refused until confirmed, and the confirmation goes on the input
    let conf = "/home/root/.config/remarkable/xochitl.conf";
    assert!(matches!(links.files_get(DEVICE, conf, false, &sink).await, Err(LinkError::Refused(e)) if e.contains("cloud token")));
    assert_eq!(links.files_get(DEVICE, conf, true, &sink).await.unwrap(), 8);
    assert_eq!(state.lock().ran.last().unwrap().1, format!("{conf}\nconfirmed\n"));
    assert!(matches!(links.files_get(DEVICE, "/home/root/big", false, &sink).await, Err(LinkError::Failed(e)) if e.contains("too large")));
    let upload = data.path().join("up");
    std::fs::write(&upload, b"/home/root/new file.txt\nhello").unwrap();
    // an upload says its size, and replaces a file of that name only when asked to
    assert_eq!(links.files_put(DEVICE, "/home/root/new file.txt", &upload, false).await.unwrap(), 5);
    assert_eq!(state.lock().ran.last().unwrap().0, "files-put 5");
    assert_eq!(links.files_put(DEVICE, "/home/root/new file.txt", &upload, true).await.unwrap(), 5);
    assert_eq!(state.lock().ran.last().unwrap().0, "files-put 5 replace");
    links.files_change(DEVICE, "files-rename", &["/home/root/a", "/home/root/b"]).await.unwrap();
    assert_eq!(state.lock().ran.last().unwrap(), &("files-rename".to_string(), "/home/root/a\n/home/root/b\n".to_string()));
    // the tablet's refusal is a refusal here; what is not a plain path never reaches it
    assert!(matches!(links.files_change(DEVICE, "files-delete", &["/etc/passwd"]).await, Err(LinkError::Refused(e)) if e.contains("/home/root")));
    let before = state.lock().ran.len();
    for bad in ["relative", "/home/root/../etc", "/home//root", "/home/root/x\ny", "/home/root/./x"] {
        assert!(matches!(links.files_list(DEVICE, bad).await, Err(LinkError::Refused(_))), "{bad:?}");
        assert!(matches!(links.files_change(DEVICE, "files-delete", &[bad]).await, Err(LinkError::Refused(_))), "{bad:?}");
    }
    assert!(matches!(links.files_change(DEVICE, "files-rename", &["/home/root/a"]).await, Err(LinkError::Refused(_))));
    assert!(matches!(links.files_change(DEVICE, "restart", &["/home/root/a"]).await, Err(LinkError::Refused(_))));
    assert_eq!(state.lock().ran.len(), before);
    assert!(super::files::plain_path("/") && super::files::plain_path("/home/root/a b.txt") && !super::files::plain_path("/home/root/"));
}

#[test]
fn the_os_tools_check_before_they_write_and_never_restart() {
    use std::process::Command;
    if Command::new("sh").arg("-c").arg("exit 0").status().map(|s| !s.success()).unwrap_or(true) {
        eprintln!("no sh here: skipped");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let unix = |p: &std::path::Path| p.to_string_lossy().replace('\\', "/");
    let root = match unix(dir.path()).split_once(":/") {
        Some((drive, rest)) if drive.len() == 1 => format!("/{}/{rest}", drive.to_lowercase()),
        _ => unix(dir.path()),
    };
    let at = |p: &str| dir.path().join(p);
    for d in ["bin", "usr/sbin", "etc", "run", "home/root", "sys/devices/platform/lpgpr", "sys/class/power_supply/battery", "sys/class/power_supply/elants-marker-battery", "sys/class/power_supply/charger", "proc/sys/kernel/random"] {
        std::fs::create_dir_all(at(d)).unwrap();
    }
    // the supplies as a Paper Pro Move has them: the pen's marker first, of type Wireless at 0%, then the charger
    // and the tablet's own battery
    for (p, v) in [("elants-marker-battery/type", "Wireless"), ("elants-marker-battery/capacity", "0"), ("charger/type", "USB"), ("charger/online", "0"), ("battery/type", "Battery"), ("battery/status", "Discharging")] {
        std::fs::write(at(&format!("sys/class/power_supply/{p}")), v).unwrap();
    }
    let set = |p: &str, v: &str| std::fs::write(at(p), v).unwrap();
    let get = |p: &str| std::fs::read_to_string(at(p)).unwrap_or_default();
    let script = |name: &str, body: &str| {
        std::fs::write(at(name), format!("#!/bin/sh\n{body}\n")).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(at(name), std::fs::Permissions::from_mode(0o755)).unwrap();
        }
    };
    let log = format!("{root}/log");
    // the slots: what runs, what boots next, and the other slot's version and health, as files
    script("usr/sbin/rootdev", &format!("case \"$1\" in --active) cat \"{root}/active\" ;; --next-boot) cat \"{root}/next\" ;; esac"));
    script("usr/sbin/swupdate-from-image-file", "exit 0");
    // a df that puts a long device name on a line of its own, as BusyBox does without -P: the room is read anyway
    script("bin/df", "echo 'Filesystem           1K-blocks      Used Available Use% Mounted on'\necho /dev/mapper/home-of-the-tablet\necho '                      30000000   1000000   9999999   4% /home'");
    script("bin/e2fsck", &format!("echo \"e2fsck $*\" >> \"{log}\"; exit $(cat \"{root}/fsck\")"));
    script("bin/mount", &format!("echo \"mount $*\" >> \"{log}\"; [ -f \"{root}/standby\" ] || exit 32; mkdir -p \"$4/etc\"; echo \"IMG_VERSION=\\\"$(cat \"{root}/standby\")\\\"\" > \"$4/etc/os-release\""));
    script("bin/umount", &format!("echo \"umount $*\" >> \"{log}\"; rm -rf \"$1/etc\""));
    script("bin/fuser", &format!("[ -f \"{root}/held\" ]"));
    script("bin/mmc", &format!("echo \"mmc $*\" >> \"{log}\"; [ -f \"{root}/mmcfail\" ] && exit 1; case \"$3\" in 1) echo /dev/mmcblk0p2 ;; 2) echo /dev/mmcblk0p3 ;; esac > \"{root}/next\""));
    script("bin/systemd-run", &format!("echo \"systemd-run $*\" >> \"{log}\"; echo active > \"{root}/unitstate\"; echo running > \"{root}/unitsub\""));
    script("bin/journalctl", "echo 'Software updated'");
    script(
        "bin/systemctl",
        &format!(
            "case \"$1 $3\" in 'is-active '*) [ -f \"{root}/sshup\" ] && echo active && exit 0; echo inactive; exit 3 ;; 'show ActiveState') cat \"{root}/unitstate\" 2>/dev/null || echo inactive ;; 'show SubState') cat \"{root}/unitsub\" 2>/dev/null ;; 'show InvocationID') echo abc ;; \
             *) echo \"systemctl $*\" >> \"{log}\"; [ \"$1\" = stop ] && rm -f \"{root}/unitstate\" \"{root}/unitsub\"; true ;; esac"
        ),
    );
    script("bin/reboot", &format!("echo reboot >> \"{log}\""));
    let dispatcher = DISPATCHER
        .replacen("\n", &format!("\nPATH=\"{root}/bin:$PATH\"\n"), 1)
        .replace("/home/root/", &format!("{root}/home/root/"))
        .replace("/usr/sbin/rootdev", &format!("{root}/usr/sbin/rootdev"))
        .replace("/usr/sbin/swupdate-from-image-file", &format!("{root}/usr/sbin/swupdate-from-image-file"))
        .replace("/usr/lib/swupdate/", &format!("{root}/usr/lib/swupdate/"))
        .replace("/sys/", &format!("{root}/sys/"))
        .replace(" /etc/os-release", &format!(" {root}/etc/os-release"))
        .replace("/etc/hwrevision", &format!("{root}/etc/hwrevision"))
        .replace("/run/homecloud", &format!("{root}/run/homecloud"))
        .replace("/dev/mmcblk0boot", &format!("{root}/dev/mmcblk0boot"))
        .replace("\"/proc/", &format!("\"{root}/proc/"));
    // the two boot partitions, each with an i.MX 9 container header at its start, as read on a Move
    std::fs::create_dir_all(at("dev")).unwrap();
    let mut boot0 = vec![0u8; 65536];
    boot0[..4].copy_from_slice(&[0x00, 0x20, 0x02, 0x87]);
    boot0[100] = 1;
    std::fs::write(at("dev/mmcblk0boot0"), &boot0).unwrap();
    let mut boot1 = vec![0u8; 65536];
    boot1[..4].copy_from_slice(&[0x00, 0x20, 0x02, 0x87]);
    std::fs::write(at("dev/mmcblk0boot1"), &boot1).unwrap();
    let (sum0, sum1) = (super::proxy::sha256(&boot0), super::proxy::sha256(&boot1));
    // slot 2 as it was seen working: its version and its boot partition's sum
    let sw2 = format!("os-switch 2 3.28.0.2/{sum0}");
    // BusyBox's hexdump, as the tablet has it, from od here
    script("bin/hexdump", "od -An -v -tx1 | tr -d ' \\n'");
    std::fs::write(at("link.sh"), dispatcher).unwrap();
    let run_with = |action: &str, input: &[u8]| {
        use std::io::Write;
        let _ = std::fs::remove_file(at("log"));
        let mut child = Command::new("sh")
            .arg(unix(&at("link.sh")))
            .arg("rmfakecloud-link-test")
            .env("SSH_ORIGINAL_COMMAND", action)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let mut stdin = child.stdin.take().unwrap();
        let _ = stdin.write_all(input);
        drop(stdin);
        let out = child.wait_with_output().unwrap();
        // what the last run said on its standard error, for the refusals that name a reason
        std::fs::write(at("stderr"), &out.stderr).unwrap();
        (out.status.code(), String::from_utf8_lossy(&out.stdout).trim().to_string(), std::fs::read_to_string(at("log")).unwrap_or_default())
    };
    let run = |action: &str| run_with(action, b"");
    set("etc/os-release", "IMG_VERSION=\"3.29.1.0\"\n");
    set("active", "/dev/mmcblk0p3");
    set("next", "/dev/mmcblk0p3");
    set("sys/devices/platform/lpgpr/swu_status", "0");
    set("sys/class/power_supply/battery/capacity", "80");
    set("fsck", "0");
    set("standby", "3.28.0.2");
    assert_eq!(run("os-state").1, format!("homecloud-link os-state os=3.29.1.0 active=/dev/mmcblk0p3 next=/dev/mmcblk0p3 pending=0 other=2 install=none hw=none boot={sum1} battery=80/0"));
    // the board and its revision, as one word
    set("etc/hwrevision", "chiappa 1.0\n");
    assert!(run("os-state").1.ends_with(&format!(" install=none hw=chiappa/1.0 boot={sum1} battery=80/0")));
    // the other slot is checked read only, and the mount is gone after
    let (code, said, log) = run("os-check 2");
    assert_eq!((code, said), (Some(0), format!("homecloud-link os-check slot=2 fsck=ok version=3.28.0.2 boot={sum0}")));
    assert!(log.contains("e2fsck -fn /dev/mmcblk0p2") && log.contains("mount -o ro,noload /dev/mmcblk0p2") && log.contains("umount") && !at("run/homecloud-slot").exists(), "{log}");
    assert_eq!(run("os-check 3").0, Some(2), "not the running slot");
    // an image: only the one the server announced, whole, and then the stock updater as a unit of its own
    let image = b"made up image".to_vec();
    let sum = super::proxy::sha256(&image);
    for bad in ["os-install", "os-install 12 abc", &format!("os-install x {sum}"), &format!("os-install 9999999999999 {sum}")] {
        assert_eq!(run_with(bad, &image).0, Some(2), "{bad}");
    }
    let (code, _, log) = run_with(&format!("os-install {} {}", image.len() + 1, sum), &image);
    assert!(code == Some(4) && !log.contains("systemd-run") && !at("home/root/.homecloud/os/image.swu").exists(), "a short image is not installed: {log}");
    // nor more than it says: what comes after is not taken, and nothing is left behind
    let mut longer = image.clone();
    longer.extend_from_slice(b" and more");
    let (code, _, log) = run_with(&format!("os-install {} {sum}", image.len()), &longer);
    assert!(code == Some(4) && !log.contains("systemd-run") && !at("home/root/.homecloud/os/image.swu").exists(), "a longer image is not installed: {log}");
    // the tablet's own battery, not the pen's: below 50% on battery is refused, saying so; from 20% while it charges
    set("sys/class/power_supply/battery/capacity", "39");
    let (code, _, _) = run_with(&format!("os-install {} {sum}", image.len()), &image);
    let said = get("stderr");
    assert!(code == Some(4) && said.contains("Battery at 39%. Plug in the charger, or wait until 50%."), "not on a low battery: {said}");
    set("sys/class/power_supply/charger/online", "1");
    set("sys/class/power_supply/battery/capacity", "19");
    let (code, _, _) = run_with(&format!("os-install {} {sum}", image.len()), &image);
    let said = get("stderr");
    assert!(code == Some(4) && said.contains("Battery at 19% while charging. Wait until 20%."), "not below 20% while charging: {said}");
    set("sys/class/power_supply/battery/capacity", "80");
    set("sys/class/power_supply/charger/online", "0");
    // a level not read is refused: the battery's capacity gone, with the pen's supply still there
    std::fs::remove_file(at("sys/class/power_supply/battery/capacity")).unwrap();
    let (code, _, _) = run_with(&format!("os-install {} {sum}", image.len()), &image);
    assert!(code == Some(4) && get("stderr").contains("the battery level could not be read"), "not with the level unread: {}", get("stderr"));
    // a device's battery (scope=Device, as a stylus or keyboard may say) is skipped, even full and listed first
    std::fs::create_dir_all(at("sys/class/power_supply/a-keyboard")).unwrap();
    for (p, v) in [("type", "Battery"), ("scope", "Device"), ("capacity", "100"), ("status", "Full")] {
        set(&format!("sys/class/power_supply/a-keyboard/{p}"), v);
    }
    set("sys/class/power_supply/battery/capacity", "39");
    let (code, _, _) = run_with(&format!("os-install {} {sum}", image.len()), &image);
    assert!(code == Some(4) && get("stderr").contains("Battery at 39%. Plug in the charger"), "a device's battery is not the tablet's: {}", get("stderr"));
    std::fs::remove_dir_all(at("sys/class/power_supply/a-keyboard")).unwrap();
    set("sys/class/power_supply/battery/capacity", "80");
    set("held", "");
    assert_eq!(run_with(&format!("os-install {} {sum}", image.len()), &image).0, Some(4), "not while the other slot is held open");
    std::fs::remove_file(at("held")).unwrap();
    // nor while it is mounted, nor without fuser to tell whether something holds it
    set("proc/mounts", "/dev/mmcblk0p2 /mnt ext4 ro 0 0\n");
    assert_eq!(run_with(&format!("os-install {} {sum}", image.len()), &image).0, Some(4), "not while the other slot is mounted");
    assert_eq!(run(&sw2).0, Some(4));
    set("proc/mounts", "/dev/mmcblk0p3 / ext4 ro 0 0\n");
    let host_fuser = Command::new("sh").args(["-c", "command -v fuser"]).output().is_ok_and(|o| o.status.success());
    if !host_fuser {
        std::fs::rename(at("bin/fuser"), at("bin/fuser.off")).unwrap();
        assert_eq!(run_with(&format!("os-install {} {sum}", image.len()), &image).0, Some(4), "not without fuser");
        std::fs::rename(at("bin/fuser.off"), at("bin/fuser")).unwrap();
    }
    // the updater's arguments must name the key that checks an image's signature
    let args = at("usr/lib/swupdate/conf.d/09-swupdate-args");
    std::fs::create_dir_all(args.parent().unwrap()).unwrap();
    let key = at("usr/share/swupdate/key.pem");
    std::fs::create_dir_all(key.parent().unwrap()).unwrap();
    std::fs::write(&key, "-----BEGIN PUBLIC KEY-----\n").unwrap();
    let k = format!("{root}/usr/share/swupdate/key.pem");
    for without in [
        String::new(),
        "SWUPDATE_ARGS=\"-v -H chiappa:1.0\"\n".into(),
        "# -k /etc/key.pem\nSWUPDATE_ARGS=\"-v -kx\"\n".into(),
        format!("SWUPDATE_ARGS=\"-v\" # -k {k}\n"),
        "SWUPDATE_ARGS=\"-v -k $KEY\"\n".into(),
        format!("SWUPDATE_ARGS=\" -k {k}.gone\"\n"),
    ] {
        std::fs::write(&args, &without).unwrap();
        let (code, _, log) = run_with(&format!("os-install {} {sum}", image.len()), &image);
        assert_eq!(code, Some(4), "no -k: {without}");
        assert!(!log.contains("systemd-run") && !at("home/root/.homecloud/os/image.swu").exists(), "{log}");
    }
    std::fs::write(&args, format!("SWUPDATE_ARGS=\" -k {k}\"\nSWUPDATE_ARGS+=\" -H chiappa:1.0 ${{selection}}\"\n")).unwrap();
    let (code, said, log) = run_with(&format!("os-install {} {sum}", image.len()), &image);
    assert_eq!((code, said.as_str()), (Some(0), "homecloud-link os-install started slot=2"));
    assert!(log.contains("--no-block --remain-after-exit --unit=homecloud-swupdate --service-type=oneshot") && log.contains("home/root/.homecloud/os/image.swu"), "{log}");
    assert_eq!(std::fs::read(at("home/root/.homecloud/os/image.swu")).unwrap(), image);
    assert!(run("os-state").1.contains(" install=running "));
    assert_eq!(run_with(&format!("os-install {} {sum}", image.len()), &image).0, Some(4), "one at a time");
    assert_eq!(run(&sw2).0, Some(4), "no switch while it writes");
    let reboot2 = format!("os-reboot 2 3.28.0.2/{sum0}");
    let (code, _, log) = run(&reboot2);
    assert!(code == Some(4) && !log.contains("reboot"), "no restart while it writes: {log}");
    assert_eq!(run("os-done").0, Some(4), "not before it ends");
    set("unitsub", "exited");
    set("sys/devices/platform/lpgpr/swu_status", "1");
    let (code, said, _) = run("os-done");
    assert_eq!((code, said.lines().last()), (Some(0), Some(format!("homecloud-link os-done result=done slot=2 pending=1 version=3.28.0.2 boot={sum0}").as_str())));
    assert!(said.starts_with("log Software updated") && !at("home/root/.homecloud/os/image.swu").exists());
    assert!(run("os-state").1.contains(" install=none "));
    assert_eq!(run(&sw2).0, Some(4), "not while an installed update waits for the restart");
    // the restart that boots it, on its own press: only into the slot that waits, as the server saw it working, sound,
    // with a bootloader and enough battery; never after a failed install
    for words in ["os-reboot", "os-reboot now", "os-reboot 2"] {
        assert_eq!(run(words).0, Some(2), "{words}");
    }
    let refused = |words: &str, why: &str| {
        let (code, _, log) = run(words);
        assert!(code == Some(4) && !log.contains("systemctl reboot") && !log.contains("mask"), "{why}: {log}");
    };
    refused(&format!("os-reboot 3 3.29.1.0/{sum1}"), "not into the running slot");
    refused(&format!("os-reboot 2 3.28.0.1/{sum0}"), "not into a slot holding another version than was seen");
    refused(&format!("os-reboot 2 3.28.0.2/{sum1}"), "nor with another boot partition");
    set("fsck", "4");
    refused(&reboot2, "nor into a slot whose filesystem has errors");
    set("fsck", "0");
    std::fs::write(at("dev/mmcblk0boot0"), vec![0u8; 65536]).unwrap();
    refused(&format!("os-reboot 2 3.28.0.2/{}", super::proxy::sha256(&vec![0u8; 65536])), "nor with no bootloader there");
    std::fs::write(at("dev/mmcblk0boot0"), &boot0).unwrap();
    set("sys/class/power_supply/battery/capacity", "30");
    refused(&reboot2, "nor on a low battery");
    // nor when the tablet's own level is not read: only the pen's supply says one
    std::fs::remove_file(at("sys/class/power_supply/battery/capacity")).unwrap();
    refused(&reboot2, "nor when the battery level is not read");
    assert!(get("stderr").contains("the battery level could not be read"), "{}", get("stderr"));
    set("sys/class/power_supply/battery/capacity", "80");
    set("unitstate", "failed");
    refused(&reboot2, "nor after a failed install");
    std::fs::remove_file(at("unitstate")).unwrap();
    // through the crash guard, whose masks stay for the shutdown
    let (code, said, log) = run(&reboot2);
    assert_eq!((code, said.as_str()), (Some(0), "homecloud-link os-reboot yes"));
    assert!(log.contains("systemctl mask --runtime remarkable-fail.service") && log.contains("systemctl reboot") && !log.contains("unmask"), "{log}");
    // as the restart empties /run
    std::fs::remove_file(at("run/homecloud-link.guard")).unwrap();
    set("sys/devices/platform/lpgpr/swu_status", "0");
    let (code, _, log) = run(&reboot2);
    assert!(code == Some(4) && !log.contains("reboot") && !log.contains("mask"), "nothing waits for a restart: {log}");
    // the switch: only to a sound slot that holds a version, read back, and nothing restarts
    set("fsck", "4");
    let (code, _, log) = run(&sw2);
    assert!(code == Some(4) && !log.contains("mmc bootpart"), "a slot whose filesystem has errors is not switched to: {log}");
    set("fsck", "0");
    std::fs::remove_file(at("standby")).unwrap();
    assert!(!run(&sw2).2.contains("mmc bootpart"), "nor one that does not mount");
    // nor one older than 3.22, nor one whose boot partition holds no bootloader image
    set("standby", "3.20.0.1");
    let (code, _, log) = run(&sw2);
    assert!(code == Some(4) && !log.contains("mmc bootpart"), "{log}");
    set("standby", "3.28.0.2");
    std::fs::write(at("dev/mmcblk0boot0"), vec![0u8; 65536]).unwrap();
    let (code, _, log) = run(&sw2);
    assert!(code == Some(4) && !log.contains("mmc bootpart"), "{log}");
    std::fs::write(at("dev/mmcblk0boot0"), &boot0).unwrap();
    // nor one that is no longer as it was seen working: another version, another boot partition, or no record
    for want in [format!("os-switch 2 3.28.0.1/{sum0}"), format!("os-switch 2 3.28.0.2/{sum1}"), "os-switch 2".to_string()] {
        let (code, _, log) = run(&want);
        assert!(code == Some(4) && !log.contains("mmc bootpart"), "{want}: {log}");
    }
    let mut changed = boot0.clone();
    changed[200] = 9;
    std::fs::write(at("dev/mmcblk0boot0"), &changed).unwrap();
    let (code, _, log) = run(&sw2);
    assert!(code == Some(4) && !log.contains("mmc bootpart"), "a boot partition written since: {log}");
    // a header only at 32 KiB is not the Move's
    let mut late = vec![0u8; 65536];
    late[32768..32772].copy_from_slice(&[0x00, 0x20, 0x02, 0x87]);
    std::fs::write(at("dev/mmcblk0boot0"), &late).unwrap();
    let (code, _, log) = run(&format!("os-switch 2 3.28.0.2/{}", super::proxy::sha256(&late)));
    assert!(code == Some(4) && !log.contains("mmc bootpart"), "{log}");
    std::fs::write(at("dev/mmcblk0boot0"), &boot0).unwrap();
    // another model: not switched at all, back to the running slot neither, until its format is read
    set("etc/hwrevision", "ferrari 1.0\n");
    for cmd in [sw2.as_str(), "os-switch 3"] {
        let (code, _, log) = run(cmd);
        assert!(code == Some(4) && !log.contains("mmc bootpart"), "{cmd}: {log}");
    }
    set("etc/hwrevision", "chiappa 1.0\n");
    assert_eq!(run("os-switch 3").0, Some(4), "the slot that starts next already");
    assert_eq!(run("os-switch 4").0, Some(2));
    let (code, said, log) = run(&sw2);
    assert_eq!((code, said.as_str()), (Some(0), "homecloud-link os-switch code=0 next=/dev/mmcblk0p2"));
    assert!(log.contains(&format!("mmc bootpart enable 1 0 {root}/dev/mmcblk0boot0")) && !log.contains("reboot") && !log.contains("systemctl"), "{log}");
    assert_eq!(get("sys/devices/platform/lpgpr/roota_errcnt").trim(), "0");
    // back to the running slot: no check of it, the other boot partition
    let (code, said, log) = run("os-switch 3");
    assert_eq!((code, said.as_str()), (Some(0), "homecloud-link os-switch code=0 next=/dev/mmcblk0p3"));
    assert!(log.contains(&format!("mmc bootpart enable 2 0 {root}/dev/mmcblk0boot1")) && !log.contains("e2fsck"), "{log}");
    // a switch that does not read back says so
    set("mmcfail", "");
    assert_eq!(run(&sw2).0, Some(4));
    std::fs::remove_file(at("mmcfail")).unwrap();
    // on software below 3.22 neither writes
    set("etc/os-release", "IMG_VERSION=\"3.20.0.1\"\n");
    assert_eq!(run(&sw2).0, Some(4));
    assert_eq!(run_with(&format!("os-install {} {sum}", image.len()), &image).0, Some(4));
    // the link's own port on the tailnet: only where Tailscale runs, a hook in xovi's start that starts dropbear on
    // the tailnet address with keys only, and gone again with off
    std::fs::create_dir_all(at("home/root/xovi/scripts/post-start")).unwrap();
    script("bin/ip", &format!("[ -f \"{root}/ts\" ] && echo '5: tailscale0    inet 100.100.1.2/32 scope global tailscale0'"));
    // never the machine's own Tailscale
    script("bin/tailscale", "exit 1");
    assert_eq!(run("tailnet-ssh on").0, Some(4), "not without Tailscale");
    set("ts", "");
    set("sys/devices/platform/lpgpr/secboot", "unlocked");
    let (code, said, log) = run("tailnet-ssh on");
    assert_eq!(code, Some(0), "{said}");
    assert!(said.starts_with("homecloud-link tailnet-ssh hook=yes unit=") && said.ends_with(" address=100.100.1.2:2222 tssh=unknown"), "{said}");
    let hook = get("home/root/xovi/scripts/post-start/homecloud-ssh.sh");
    assert!(hook.contains("dropbear -F -E -s -G root -p \"$ip:2222\"") && hook.contains("--unit=homecloud-ssh"), "keys only, on the tailnet address: {hook}");
    assert!(log.contains("systemd-run --unit=homecloud-ssh"), "started now: {log}");
    set("sys/devices/platform/lpgpr/secboot", "locked");
    set("sys/devices/platform/lpgpr/facmode", "off");
    assert!(!run("tailnet-ssh on").2.contains("systemd-run"), "not outside developer mode");
    let (code, said, _) = run("tailnet-ssh off");
    assert_eq!((code, said.contains("hook=no")), (Some(0), true));
    assert!(!at("home/root/xovi/scripts/post-start/homecloud-ssh.sh").exists());
    assert_eq!(run("tailnet-ssh maybe").0, Some(2));
    // whether Tailscale SSH answers port 22 itself, from Tailscale's own settings
    script("bin/tailscale", &format!("[ \"$1 $2\" = \"debug prefs\" ] && cat \"{root}/prefs\""));
    set("prefs", "{\n  \"RunSSH\": true,\n  \"WantRunning\": true\n}\n");
    assert!(run("tailnet-ssh state").1.ends_with(" tssh=yes"));
    set("prefs", "{\n  \"RunSSH\": false\n}\n");
    assert!(run("tailnet-ssh state").1.ends_with(" tssh=no"));
    script("bin/tailscale", "exit 1");
    // a tablet without the slot tools
    std::fs::remove_file(at("usr/sbin/rootdev")).unwrap();
    assert_eq!(run("os-state").0, Some(6));
}

/// A swupdate image as reMarkable ships it: a cpio archive (newc) whose first member is the sw-description and the
/// second its signature.
fn swu(description: &str) -> Vec<u8> {
    swu_with(description, Some("sw-description.sig"))
}

fn swu_with(description: &str, second: Option<&str>) -> Vec<u8> {
    fn member(out: &mut Vec<u8>, name: &str, data: &[u8]) {
        let fields = [1, 0o100644, 0, 0, 1, 0, data.len(), 0, 0, 0, 0, name.len() + 1, 0];
        out.extend_from_slice(b"070701");
        for f in fields {
            out.extend_from_slice(format!("{f:08X}").as_bytes());
        }
        out.extend_from_slice(name.as_bytes());
        out.push(0);
        while !out.len().is_multiple_of(4) {
            out.push(0);
        }
        out.extend_from_slice(data);
        while !out.len().is_multiple_of(4) {
            out.push(0);
        }
    }
    let mut out = Vec::new();
    member(&mut out, "sw-description", description.as_bytes());
    if let Some(second) = second {
        member(&mut out, second, b"made up signature");
    }
    member(&mut out, "rootfs.ext4.gz", b"made up root filesystem");
    member(&mut out, "TRAILER!!!", b"");
    out
}

#[test]
fn an_image_is_judged_by_its_sw_description() {
    use super::os::{description_fits, description_version, sw_description};
    let dir = tempfile::tempdir().unwrap();
    let at = dir.path().join("image.swu");
    let text = "software = {\n  version = \"3.30.0.1\";\n  ferrari = {\n    hardware-compatibility: [ \"1.0\", \"3.0\" ];\n  };\n  chiappa = {\n    hardware-compatibility: [ \"1.0\", \"#RE:^2\\.[0-9]$\" ];\n    images: ( { filename = \"rootfs.ext4.gz\"; device = \"/dev/mmcblk0p2\"; } );\n  };\n};\n";
    std::fs::write(&at, swu(text)).unwrap();
    let description = sw_description(&at).unwrap();
    assert_eq!(description_version(&description).as_deref(), Some("3.30.0.1"));
    // the board's own section only: a revision another board's list holds does not fit
    for (hw, fits) in [("chiappa/1.0", true), ("chiappa/2.3", true), ("chiappa/3.0", false), ("chiappa/1.01", false), ("ferrari/3.0", true), ("ferrari/2.3", false), ("tatiana/1.0", false), ("none", false), ("", false)] {
        assert_eq!(description_fits(&description, hw), fits, "{hw}");
    }
    // a list outside any board's section, or a board with no list, does not fit either
    assert!(!description_fits("software = { version = \"3.30.0.1\"; hardware-compatibility: [ \"1.0\" ]; chiappa = { }; };", "chiappa/1.0"));
    assert!(!description_fits("software = { version = \"3.30.0.1\"; chiappas = { hardware-compatibility: [ \"1.0\" ]; }; };", "chiappa/1.0"));
    // an image without its signature as the second member is not one
    std::fs::write(&at, swu_with(text, None)).unwrap();
    assert!(sw_description(&at).is_none());
    std::fs::write(&at, swu_with(text, Some("rootfs.sig"))).unwrap();
    assert!(sw_description(&at).is_none());
    // not an image: another first member, a header that is not cpio, one too large
    std::fs::write(&at, b"made up image").unwrap();
    assert!(sw_description(&at).is_none());
    let mut other = swu("x");
    other[110..124].copy_from_slice(b"sw-descriptioX");
    std::fs::write(&at, &other).unwrap();
    assert!(sw_description(&at).is_none());
    let mut large = swu("x");
    large[54..62].copy_from_slice(b"00100000");
    std::fs::write(&at, &large).unwrap();
    assert!(sw_description(&at).is_none());
}

#[test]
fn a_tablet_that_runs_another_action_is_busy() {
    let out = |code, stderr: &str| Output { code: Some(code), data: Vec::new(), stdout: String::new(), stderr: stderr.into() };
    assert!(matches!(super::busy(out(5, "homecloud-link: another action runs on the tablet")), Err(LinkError::Busy)));
    assert!(super::busy(out(5, "homecloud-link: another Vellum action runs")).is_ok_and(|o| o.code == Some(5)));
    assert!(super::busy(out(0, "")).is_ok());
}

#[tokio::test]
async fn the_os_tools_go_through_the_link_and_name_the_image_they_take() {
    let data = tempfile::tempdir().unwrap();
    let links = Arc::new(Links::new(data.path()));
    let (address, state) = tablet_with(host_key(3), "SSH-2.0-dropbear_2025.89", false, DISPATCHER_VERSION).await;
    links.probe(DEVICE, &address).await.unwrap();
    confirm_link(&links, DEVICE, Secret::new(PASSWORD)).await.unwrap();
    let st = links.os_state(DEVICE).await.unwrap();
    assert_eq!((st["running"].as_u64(), st["next"].as_u64(), st["other"].as_u64(), st["pending"].as_bool()), (Some(3), Some(3), Some(2), Some(false)));
    assert_eq!((st["battery"]["percent"].as_u64(), st["battery"]["charging"].as_bool(), st["heldBy"].as_str()), (Some(76), Some(true), None));
    // a read while another action holds the tablet still answers, and says what holds it
    {
        let _held = links.hold_as(DEVICE, "a backup").unwrap();
        assert_eq!(links.os_state(DEVICE).await.unwrap()["heldBy"].as_str(), Some("a backup"));
    }
    let check = links.os_check(DEVICE, 2).await.unwrap();
    assert_eq!((check["sound"].as_bool(), check["version"].as_str()), (Some(true), Some("3.28.0.2")));
    assert!(matches!(links.os_check(DEVICE, 4).await, Err(LinkError::Refused(_))));
    // the running slot ran; the other one was never seen running here, so the next boot is not switched to it
    assert_eq!(st["bootable"], serde_json::json!([3]));
    assert!(matches!(links.os_switch(DEVICE, 3).await, Err(LinkError::Failed(e)) if e.contains("already starts next")));
    assert!(matches!(links.os_switch(DEVICE, 2).await, Err(LinkError::Refused(e)) if e.contains("not seen running")));
    assert!(!state.lock().ran.iter().any(|(c, _)| c == "os-switch 2"), "the tablet is not asked");
    // an image: only one named for this tablet's model, of 3.22 or later; sent with its size and sha256
    let board = links.info(DEVICE).unwrap().board;
    assert_eq!(super::os::image_version("remarkable-production-image-3.30.0.1-chiappa-public.swu", &board).as_deref(), Some("3.30.0.1"));
    for bad in ["remarkable-production-image-3.30.0.1-ferrari-public.swu", "remarkable-production-image-3.20.0.1-chiappa-public.swu", "image.swu", "remarkable-production-image-3.30-chiappa-public.swu", "remarkable-production-image-../x-chiappa-public.swu"] {
        assert!(super::os::image_version(bad, &board).is_none(), "{bad}");
    }
    let upload = data.path().join("image");
    let name = "remarkable-production-image-3.30.0.1-chiappa-public.swu";
    std::fs::write(&upload, b"made up image").unwrap();
    assert!(matches!(links.os_install_start(DEVICE, "image.swu", upload.clone(), false), Err(LinkError::Refused(_))));
    assert!(!upload.exists(), "a refused upload is not kept");
    // an image is read before it is sent: it starts with a sw-description that gives the version its name says
    std::fs::write(&upload, b"made up image").unwrap();
    assert!(matches!(links.os_install_start(DEVICE, name, upload.clone(), false), Err(LinkError::Refused(e)) if e.contains("sw-description")));
    std::fs::write(&upload, swu("software = { version = \"3.29.1.0\"; hardware-compatibility: [ \"1.0\" ]; };")).unwrap();
    assert!(matches!(links.os_install_start(DEVICE, name, upload.clone(), false), Err(LinkError::Refused(e)) if e.contains("not 3.30.0.1")));
    assert!(!upload.exists());
    let image = swu("software =\n{\n    version = \"3.30.0.1\";\n    chiappa = {\n        hardware-compatibility: [ \"1.0\", \"#RE:^2\\.[0-9]$\" ];\n    };\n};\n");
    std::fs::write(&upload, &image).unwrap();
    // an image older than the running 3.29.1.0 only with the downgrade confirmed on its own
    let old_name = "remarkable-production-image-3.29.0.9-chiappa-public.swu";
    std::fs::write(&upload, swu("software =\n{\n    version = \"3.29.0.9\";\n    chiappa = {\n        hardware-compatibility: [ \"1.0\" ];\n    };\n};\n")).unwrap();
    assert!(matches!(links.os_install_start(DEVICE, old_name, upload.clone(), false), Err(LinkError::Refused(e)) if e.contains("older than 3.29.1.0")));
    assert!(!upload.exists());
    for (a, b, is) in [("3.29.0.9", "3.29.1.0", true), ("3.29.1.0", "3.29.1.0", false), ("3.30.0.1", "3.29.1.0", false), ("3.9.0.0", "3.10.0.0", true), ("x", "3.29.1.0", false), ("3.29.0.9", "", false)] {
        assert_eq!(super::os::older(a, b), is, "{a} {b}");
    }
    // a running version that cannot be read needs the confirmation too
    for (running, needs) in [(Some("3.29.1.0"), false), (Some("3.31.0.1"), true), (Some(""), true), (Some("unknown"), true), (None, true)] {
        assert_eq!(super::os::needs_downgrade("3.30.0.1", running), needs, "{running:?}");
    }
    std::fs::write(&upload, &image).unwrap();
    assert_eq!(links.os_install_start(DEVICE, name, upload.clone(), false).unwrap(), "3.30.0.1");
    for _ in 0..100 {
        if links.os_state(DEVICE).await.ok().and_then(|s| s["job"]["ended"].as_str().map(str::to_string)).is_some_and(|e| !e.is_empty()) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let st = links.os_state(DEVICE).await.unwrap();
    assert_eq!((st["job"]["ended"].as_str(), st["job"]["total"].as_u64()), (Some("started"), Some(image.len() as u64)), "{st}");
    let (command, input) = state.lock().ran.iter().rfind(|(c, _)| c.starts_with("os-install")).unwrap().clone();
    assert_eq!((command, input.into_bytes()), (format!("os-install {} {}", image.len(), super::proxy::sha256(&image)), image.clone()));
    assert!(!upload.exists(), "the server keeps no image once it is sent");
    assert!(links.backup_list(DEVICE, ACCOUNT)["job"].is_null(), "an install is not a backup");
    assert_eq!(links.info(DEVICE).unwrap().slots.get("2").map(String::as_str), Some("installing"));
    let done = links.os_done(DEVICE).await.unwrap();
    assert_eq!((done["worked"].as_bool(), done["pending"].as_bool(), done["log"][0].as_str()), (Some(true), Some(true), Some("Software updated")));
    // an install that ended well makes its slot one the next boot may be switched to
    assert_eq!(links.os_state(DEVICE).await.unwrap()["bootable"], serde_json::json!([2, 3]));
    assert_eq!(links.os_switch(DEVICE, 2).await.unwrap()["next"].as_u64(), Some(2));
    // the switch names the slot as it was seen working, for the tablet to compare
    assert_eq!(state.lock().ran.last().unwrap().0, format!("os-switch 2 3.30.0.1/{}", "2".repeat(64)));
    assert_eq!(links.info(DEVICE).unwrap().slots.get("3").map(String::as_str), Some(format!("booted 3.29.1.0 {}", "1".repeat(64)).as_str()));
    assert_eq!(st["switch"], "supported");
    // a record from before the sums, or of another model, is not trusted
    let mut info = links.info(DEVICE).unwrap();
    info.slots.insert("2".into(), "done".into());
    links.save(DEVICE, &info).unwrap();
    assert!(matches!(links.os_switch(DEVICE, 2).await, Err(LinkError::Refused(_))));
    info.board = "reMarkable Ferrari".into();
    info.slots.insert("2".into(), format!("done 3.30.0.1 {}", "2".repeat(64)));
    links.save(DEVICE, &info).unwrap();
    assert!(matches!(links.os_switch(DEVICE, 2).await, Err(LinkError::Refused(e)) if e.contains("not supported")));
    assert_eq!(links.os_state(DEVICE).await.unwrap()["switch"], "unsupported");
}

#[tokio::test]
async fn the_link_falls_back_to_its_tailnet_port_when_the_address_does_not_answer() {
    let data = tempfile::tempdir().unwrap();
    let links = Links::new(data.path());
    let (address, _state) = tablet_with(host_key(3), "SSH-2.0-dropbear_2025.89", false, DISPATCHER_VERSION).await;
    links.probe(DEVICE, &address).await.unwrap();
    confirm_link(&links, DEVICE, Secret::new(PASSWORD)).await.unwrap();
    // switched on, the tablet's tailnet address is tried for real before it is kept: here it does not answer
    assert!(links.tailnet(DEVICE, "on").await.is_err());
    assert_eq!(links.info(DEVICE).unwrap().tailnet, "", "an address not reached is not kept");
    // read while its hook is there: the address it serves is kept; off forgets it
    let st = links.tailnet(DEVICE, "state").await.unwrap();
    assert_eq!((st["on"].as_bool(), st["address"].as_str()), (Some(true), Some("100.100.1.2:2222")));
    assert_eq!(links.info(DEVICE).unwrap().tailnet, "100.100.1.2:2222");
    links.tailnet(DEVICE, "off").await.unwrap();
    assert_eq!(links.info(DEVICE).unwrap().tailnet, "");
    assert!(matches!(links.tailnet(DEVICE, "maybe").await, Err(LinkError::Refused(_))));
    // the address no longer answers: the tailnet one does, with the same pinned host key
    let mut info = links.info(DEVICE).unwrap();
    let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let gone = closed.local_addr().unwrap().to_string();
    drop(closed);
    info.address = gone.clone();
    links.save(DEVICE, &info).unwrap();
    assert!(links.check(DEVICE).await.is_err(), "no tailnet address kept: unreachable");
    info.tailnet = address.clone();
    links.save(DEVICE, &info).unwrap();
    assert!(links.check(DEVICE).await.unwrap().linked, "reached at the tailnet address");
    // a Tailscale address is taken only on the link's own port
    assert!(matches!(super::resolve("100.100.1.2").await, Err(LinkError::Tailscale)));
    assert!(matches!(super::resolve("100.100.1.2:22").await, Err(LinkError::Tailscale)));
    assert!(super::resolve("100.100.1.2:2222").await.is_ok());
}

/// What each action of the dispatcher takes: no word, one, or one or two, and for one that takes words, a valid first
/// word (so a hostile second word is tried behind it).
const ACTION_WORDS: &[(&str, u8, u8, &str)] = &[
    ("status", 0, 0, ""), ("proof", 0, 0, ""), ("templates", 0, 0, ""), ("program", 0, 0, ""),
    ("dispatcher-put", 1, 1, "837fef38dacebf196b0ff012b59c10440f3ff23a2270d7c70b4f01aa6a608535"),
    ("patch", 1, 2, "homecloud-3.29.qmd"), ("code", 1, 1, "abcdefgh"),
    ("installer", 1, 1, "837fef38dacebf196b0ff012b59c10440f3ff23a2270d7c70b4f01aa6a608535"), ("token", 0, 0, ""),
    ("installed", 0, 0, ""), ("proxy", 1, 1, "http://192.0.2.10:3000"), ("rs-proxy", 1, 2, "install"), ("rs-file", 2, 2, "rmfakecloud-proxy"), ("rs-tripletap", 1, 1, "repair"), ("tripletap-file", 2, 2, "main.sh"),
    ("tripletap", 1, 1, "v1.1.1"), ("tripletap-version", 0, 0, ""), ("client-file", 1, 2, "rmpaprika/config.qml"),
    ("client-remove", 1, 1, "rmobsidian/archive-cloud.svg"), ("converter-remove", 0, 0, ""), ("updates", 1, 1, "on"),
    ("tailnet-ssh", 1, 1, "state"), ("os-state", 0, 0, ""), ("os-check", 1, 1, "2"), ("os-install", 1, 2, "1024"),
    ("os-done", 0, 0, ""), ("os-reboot", 2, 2, "2"), ("os-switch", 1, 2, "2"), ("files-list", 0, 0, ""), ("files-get", 0, 0, ""),
    ("files-put", 1, 2, "1"), ("files-mkdir", 0, 0, ""), ("files-rename", 0, 0, ""), ("files-delete", 0, 0, ""),
    ("backup-size", 0, 0, ""), ("backup", 0, 0, ""), ("restore", 2, 2, "1024"), ("replaced-list", 0, 0, ""),
    ("swap-finish", 0, 0, ""), ("replaced-restore", 1, 1, "20261201T000000Z.1"), ("conf-read", 0, 0, ""),
    ("conf-set", 2, 2, "General"), ("conf-restore", 1, 1, "xochitl.conf.20261201T000000Z.1"), ("system", 0, 0, ""),
    ("pieces", 0, 0, ""), ("configs", 0, 0, ""), ("vellum-state", 0, 0, ""), ("vellum-add", 1, 2, "demo"),
    ("vellum-del", 1, 1, "demo"), ("vellum-upgrade", 1, 2, "demo"), ("vellum-log", 0, 0, ""), ("clients", 0, 0, ""), ("guard", 0, 0, ""),
    ("steady", 0, 0, ""), ("trial", 1, 1, "begin"), ("restart", 0, 0, ""), ("unlink", 0, 0, ""),
    ("stock", 0, 0, ""), ("hashtab-rebuild", 0, 0, ""), ("xovi-debug", 0, 0, ""), ("vellum-reenable", 0, 0, ""),
    ("vellum-uninstall", 1, 1, "keep"), ("vellum-install", 1, 1, "ae062f89dad4e3d5e6e44c1314293d966013a0d75a875e689503a5d005a61b53"), ("sleep-screen", 1, 1, "reset"), ("unpair", 0, 0, ""), ("facts", 0, 0, ""),
    ("keepawake", 1, 1, "status"), ("keepawake-file", 1, 1, "837fef38dacebf196b0ff012b59c10440f3ff23a2270d7c70b4f01aa6a608535"), ("keepawake-setup", 1, 1, "repair"),
    ("tailscale-file", 1, 1, "e900b0e6e25023a1e504b2c237ce2a32ea0535e006f8c1a1097a490886493b6c"), ("tailscale-setup", 1, 1, "state"),
    ("link-keys", 0, 0, ""), ("link-keys-drop", 1, 1, "old"),
];

/// Words no action takes: each must be refused before anything runs or changes.
fn hostile_words() -> Vec<String> {
    let mut words: Vec<String> = [
        "$(touch${IFS}canary)", "`touch${IFS}canary`", "a[$(touch${IFS}canary)]", "x;touch${IFS}canary", "x&&touch${IFS}canary",
        "x|touch${IFS}canary", ">canary", "-x", "--help", "-rf", "../../etc/passwd", "..", "/etc/passwd", "*", "?", "[a-z]*", "~root",
        "$HOME", "${tag}", "a%0ab",
    ]
    .iter()
    .map(|w| w.to_string())
    .collect();
    words.push("a".repeat(5000));
    words
}

/// The labels of the dispatcher's top-level `case $action in` that does the actions: the last one.
fn dispatcher_actions() -> Vec<String> {
    let body = DISPATCHER.rsplit("\ncase $action in\n").next().expect("the action case");
    let body = &body[..body.find("\nesac\n").expect("its end")];
    body.lines()
        .filter(|l| l.starts_with("    ") && !l.starts_with("     ") && l.trim_end().ends_with(')'))
        .flat_map(|l| l.trim().trim_end_matches(')').split('|').map(|a| a.trim().to_string()).collect::<Vec<_>>())
        .filter(|a| a != "*")
        .collect()
}

/// The dispatcher's own table of how many words each action takes (the `case $action in` that sets `least` and
/// `most`): each action with its least and most.
fn dispatcher_word_counts() -> Vec<(String, u8, u8)> {
    let body = DISPATCHER.split("\ncase $action in\n").find(|b| b.contains("least=")).expect("the word counts");
    let body = &body[..body.find("\nesac\n").expect("its end")].replace("\\\n", " ");
    let mut out = Vec::new();
    for line in body.lines() {
        let Some((labels, set)) = line.split_once(')') else { continue };
        let num = |k: &str| set.split_whitespace().find_map(|w| w.strip_prefix(k)).and_then(|v| v.trim_end_matches(';').parse::<u8>().ok());
        let (Some(least), Some(most)) = (num("least="), num("most=")) else { continue };
        out.extend(labels.split('|').map(|a| (a.trim().to_string(), least, most)));
    }
    out
}

#[test]
fn every_action_of_the_dispatcher_has_a_row_in_the_table() {
    let mut actions = dispatcher_actions();
    actions.sort();
    let mut rows: Vec<String> = ACTION_WORDS.iter().map(|r| r.0.to_string()).collect();
    rows.sort();
    let missing: Vec<&String> = actions.iter().filter(|a| !rows.contains(a)).collect();
    let extra: Vec<&String> = rows.iter().filter(|r| !actions.contains(r)).collect();
    assert!(missing.is_empty(), "actions of the dispatcher without a row in ACTION_WORDS: {missing:?}");
    assert!(extra.is_empty(), "rows of ACTION_WORDS that are no action of the dispatcher: {extra:?}");
    // the dispatcher refuses any other count of words before the lock: its own table says the same as this one
    let mut counts = dispatcher_word_counts();
    counts.sort();
    let mut table: Vec<(String, u8, u8)> = ACTION_WORDS.iter().map(|r| (r.0.to_string(), r.1, r.2)).collect();
    table.sort();
    assert_eq!(counts, table, "the dispatcher's word counts and ACTION_WORDS differ");
}

/// A fake root for the dispatcher, its tools that change things standing in and noting each run.
struct FakeTablet {
    dir: tempfile::TempDir,
    root: String,
}

impl FakeTablet {
    const TOOLS: &'static [&'static str] = &[
        "systemctl", "mount", "umount", "mmc", "e2fsck", "fsck", "dd", "fuser", "tar", "reboot", "tailscale", "ip", "vel", "rootdev", "pidof",
        "curl", "wget", "kill", "pkill", "killall", "dropbear", "swupdate", "busybox", "bash", "evtest",
    ];

    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let unix = dir.path().to_string_lossy().replace('\\', "/");
        let root = match unix.split_once(":/") {
            Some((drive, rest)) if drive.len() == 1 => format!("/{}/{rest}", drive.to_lowercase()),
            _ => unix,
        };
        let at = |p: &str| dir.path().join(p);
        for d in ["bin", "run", "home/root/xovi/exthome/qt-resource-rebuilder", "home/root/rmfakecloud", "home/root/.config/rmobsidian", "home/root/.homecloud/backup", "usr/share/remarkable/templates", "work"] {
            std::fs::create_dir_all(at(d)).unwrap();
        }
        std::fs::write(at("home/root/.config/rmobsidian/archive-cloud.svg"), "icon").unwrap();
        std::fs::write(at("home/root/.ssh.keys"), "ssh-ed25519 CHANGE_ME owner\n").unwrap();
        for tool in Self::TOOLS {
            std::fs::write(at(&format!("bin/{tool}")), format!("#!/bin/sh\necho \"{tool} $*\" >> \"{root}/tools.log\"\n")).unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(at(&format!("bin/{tool}")), std::fs::Permissions::from_mode(0o755)).unwrap();
            }
        }
        let dispatcher = DISPATCHER
            .replacen("\n", &format!("\nPATH=\"{root}/bin:$PATH\"\n"), 1)
            .replace("/home/root/", &format!("{root}/home/root/"))
            .replace("/run/homecloud-", &format!("{root}/run/homecloud-"))
            .replace("\"/proc/", &format!("\"{root}/proc/"))
            .replace("/usr/share/remarkable/templates", &format!("{root}/usr/share/remarkable/templates"));
        std::fs::write(at("link.sh"), dispatcher).unwrap();
        FakeTablet { dir, root }
    }

    /// Every file under the root but the stand-ins, the script, the lock and the tools' log: its path, size and sha256.
    fn listing(&self) -> Vec<(String, u64, String)> {
        fn walk(base: &std::path::Path, dir: &std::path::Path, out: &mut Vec<(String, u64, String)>) {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                let p = e.path();
                let name = p.strip_prefix(base).unwrap().to_string_lossy().replace('\\', "/");
                if ["bin", "link.sh", "tools.log", "run/homecloud-link.lock"].contains(&name.as_str()) {
                    continue;
                }
                if p.is_dir() {
                    out.push((format!("{name}/"), 0, String::new()));
                    walk(base, &p, out);
                } else {
                    let data = std::fs::read(&p).unwrap_or_default();
                    out.push((name, data.len() as u64, super::proxy::sha256(&data)));
                }
            }
        }
        let mut out = Vec::new();
        walk(self.dir.path(), self.dir.path(), &mut out);
        out.sort();
        out
    }

    /// Runs the dispatcher with `command` as the SSH command and `tag` as its argument: its exit status, its output
    /// and what the stand-in tools noted.
    fn run(&self, tag: &str, command: &str) -> (Option<i32>, String, String) {
        let _ = std::fs::remove_file(self.dir.path().join("tools.log"));
        let out = std::process::Command::new("sh")
            .arg(format!("{}/link.sh", self.root))
            .arg(tag)
            .env("SSH_ORIGINAL_COMMAND", command)
            .current_dir(self.dir.path().join("work"))
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap();
        let tools = std::fs::read_to_string(self.dir.path().join("tools.log")).unwrap_or_default();
        (out.status.code(), String::from_utf8_lossy(&out.stdout).trim().to_string(), tools)
    }

    /// The dispatcher run as `run` runs it: its exit code and what it said on stderr, where a refusal says why.
    fn run_err(&self, tag: &str, command: &str) -> (Option<i32>, String) {
        let out = std::process::Command::new("sh")
            .arg(format!("{}/link.sh", self.root))
            .arg(tag)
            .env("SSH_ORIGINAL_COMMAND", command)
            .current_dir(self.dir.path().join("work"))
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap();
        (out.status.code(), String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

#[test]
fn a_wrong_word_starts_no_recovery_of_an_open_trial_or_a_cut_off_swap() {
    if std::process::Command::new("sh").arg("-c").arg("exit 0").status().map(|s| !s.success()).unwrap_or(true) {
        eprintln!("no sh here: skipped");
        return;
    }
    // a tablet with a trial opened in another boot, which the next action under the lock puts back, and a put back
    // cut off, which it finishes first: a word an action does not take must reach neither
    let pending = || {
        let tablet = FakeTablet::new();
        let at = |p: &str| tablet.dir.path().join(p);
        std::fs::create_dir_all(at("home/root/.homecloud/trial")).unwrap();
        std::fs::create_dir_all(at("home/root/.homecloud/swap-src")).unwrap();
        std::fs::create_dir_all(at("home/root/.local/share/remarkable/xochitl")).unwrap();
        std::fs::write(at("home/root/.homecloud/trial/open"), "an-earlier-boot\n").unwrap();
        std::fs::write(at("home/root/.homecloud/trial/list"), format!("- {}/home/root/new-in-the-trial\n", tablet.root)).unwrap();
        std::fs::write(at("home/root/new-in-the-trial"), "x").unwrap();
        std::fs::write(at("home/root/.homecloud/swap.journal"), format!("src {0}/home/root/.homecloud/swap-src\ndest {0}/home/root/.local/share/remarkable/xochitl\n", tablet.root)).unwrap();
        tablet
    };
    // the recovery does run for a word that is right, so the check below would see it
    let tablet = pending();
    let before = tablet.listing();
    let (_, _, tools) = tablet.run("rmfakecloud-link-test", "updates on");
    assert!(tablet.listing() != before && tools.contains("systemctl"), "the fake's trial and swap are recovered by a right word: {tools}");
    let mut failures = Vec::new();
    let tablet = pending();
    let before = tablet.listing();
    for &(action, _, most, valid) in ACTION_WORDS {
        if most == 0 {
            continue;
        }
        // plain characters, but not a word the action takes, first and (where two are taken) second
        let mut commands = vec![format!("{action} zz/zz")];
        if most == 2 {
            commands.push(format!("{action} {valid} zz/zz"));
        }
        for command in commands {
            let (code, said, tools) = tablet.run("rmfakecloud-link-test", &command);
            if code != Some(2) || !tools.is_empty() || tablet.listing() != before {
                failures.push(format!("{command:?}: exit {code:?}, output {said:?}, tools {tools:?}"));
            }
        }
    }
    // words of the right form whose meaning the action refuses: a host the proxy answers for itself, a setting that
    // holds a secret, all for anything but an upgrade, a triple-tap file with another file's sum
    for command in [
        "proxy https://remarkable.com",
        "proxy http://localhost:3000",
        "proxy https://x.appspot.com",
        "conf-set General DeviceToken",
        "conf-set wifinetworks Name",
        "conf-set General",
        "vellum-add all",
        "vellum-del all",
        "vellum-upgrade all 1.0-r0",
        "tripletap-file main.sh 82a3e184943d73b210d1b5cb8cb95a3c7049ec0bb4db4e6394f77cedde292cc5",
        "rs-file rmfakecloud-proxy 861c8f25b609c7b2403a979d328b394c628c87916c8032e9f32b769c3bcf8308",
        "rs-file xovi-tripletap 0000000000000000000000000000000000000000000000000000000000000000",
        "rs-proxy install https://remarkable.com",
        "rs-proxy repair https://cloud.example.com",
        "rs-proxy uninstall",
    ] {
        let (code, said, tools) = tablet.run("rmfakecloud-link-test", command);
        if code != Some(2) || !tools.is_empty() || tablet.listing() != before {
            failures.push(format!("{command:?}: exit {code:?}, output {said:?}, tools {tools:?}"));
        }
    }
    assert!(failures.is_empty(), "a wrong word reached the lock's recovery:\n{}", failures.join("\n"));
    // a guard a killed run left (its owner gone) is cleared only for the link's own key: another tag runs nothing
    std::fs::write(tablet.dir.path().join("run/homecloud-link.guard"), "999999 gone 1\n").unwrap();
    let before = tablet.listing();
    let (code, _, tools) = tablet.run("not-the-link", "updates on");
    assert_eq!((code, tools.as_str(), tablet.listing() == before), (Some(2), "", true), "another tag clears no guard");
}

#[test]
fn the_dispatcher_refuses_every_hostile_word_before_anything_runs() {
    if std::process::Command::new("sh").arg("-c").arg("exit 0").status().map(|s| !s.success()).unwrap_or(true) {
        eprintln!("no sh here: skipped");
        return;
    }
    let words = hostile_words();
    // each thread its own fake tablet
    let failures: Vec<String> = std::thread::scope(|s| {
        let threads: Vec<_> = ACTION_WORDS
            .chunks(ACTION_WORDS.len().div_ceil(8))
            .map(|rows| {
                let words = &words;
                s.spawn(move || {
                    let mut tablet = FakeTablet::new();
                    let before = tablet.listing();
                    let mut failures = Vec::new();
                    let mut expect_refused = |command: String, tag: &str| {
                        let (code, said, tools) = tablet.run(tag, &command);
                        let canary = tablet.dir.path().join("work/canary").exists();
                        let now = tablet.listing();
                        let changed = now != before;
                        let diff: Vec<&String> = now.iter().filter(|e| !before.contains(e)).chain(before.iter().filter(|e| !now.contains(e))).map(|e| &e.0).collect();
                        if code == Some(0) || code.is_none() || !tools.is_empty() || canary || changed {
                            failures.push(format!("{command:?} (tag {tag}): exit {code:?}, output {said:?}, tools {tools:?}, canary {canary}, changed {diff:?}"));
                            // the next command on a fresh tablet
                            tablet = FakeTablet::new();
                        }
                    };
                    for &(action, least, most, valid) in rows {
                        if most > 0 {
                            for word in words {
                                // in the first place, and in the second behind a valid first word (an extra word where
                                // one is taken)
                                expect_refused(format!("{action} {word}"), "rmfakecloud-link-test");
                                expect_refused(format!("{action} {valid} {word}"), "rmfakecloud-link-test");
                            }
                            // a second line in the command
                            expect_refused(format!("{action} {valid}\ntouch canary"), "rmfakecloud-link-test");
                            if least == 2 {
                                // an empty second word after a valid first one
                                expect_refused(format!("{action} {valid}"), "rmfakecloud-link-test");
                            }
                        } else {
                            // a word where none is taken
                            for word in ["x", "$(touch${IFS}canary)", "-rf"] {
                                expect_refused(format!("{action} {word}"), "rmfakecloud-link-test");
                            }
                        }
                        // four words, and a key tag that is not the link's
                        expect_refused(format!("{action} a b c"), "rmfakecloud-link-test");
                        let command = if valid.is_empty() { action.to_string() } else { format!("{action} {valid}") };
                        expect_refused(command, "not-the-link");
                    }
                    failures
                })
            })
            .collect();
        threads.into_iter().flat_map(|t| t.join().unwrap()).collect()
    });
    assert!(failures.is_empty(), "{} hostile commands were not refused cleanly:\n{}", failures.len(), failures.join("\n"));
}

#[test]
fn the_root_password_goes_only_to_the_home_network_this_server_is_on() {
    // the rules themselves, with a route table given, are tested in home.rs; whatever this machine's networks are,
    // a public address, Tailscale and this server's own address never take the password
    let at = |l: &str, p: &str| super::home_network(l.parse().unwrap(), p.parse().unwrap());
    assert!(!at("192.168.1.20:5000", "192.0.2.10:22"));
    assert!(!at("192.168.1.20:5000", "100.100.1.2:22"));
    assert!(!at("172.17.0.2:5000", "100.100.1.2:22"));
    assert!(!at("[fd00:1:2:3::5]:5000", "[2001:db8::9]:22"));
    assert!(!at("192.168.1.20:5000", "127.0.0.1:22"));
}

/// The device is looked at before the password: one that offers root no password login is not a reMarkable, and gets
/// nothing.
#[tokio::test]
async fn the_password_goes_only_to_a_device_that_offers_root_a_password_login() {
    let data = tempfile::tempdir().unwrap();
    let links = Links::new(data.path());
    let (address, state) = tablet(host_key(1), "SSH-2.0-dropbear_2025.89", false).await;
    state.lock().keys_only = true;
    links.probe(DEVICE, &address).await.unwrap();
    let e = confirm_link(&links, DEVICE, Secret::new(PASSWORD)).await.unwrap_err();
    assert_eq!(e, LinkError::NoTablet, "one answer, as for no tablet at all: what answered is not told apart");
    assert!(e.to_string().contains("Tailscale or USB"), "the refusal says what to do next: {e}");
    assert!(state.lock().passwords == 0 && state.lock().ran.is_empty());
    state.lock().keys_only = false;
    let linked = confirm_link(&links, DEVICE, Secret::new(PASSWORD)).await.unwrap();
    assert!(linked.linked && linked.proven && linked.proof.is_empty(), "the password proved it: no secret kept");
    // only the tablet's SSH port is tried
    assert!(links.probe("other", "192.168.1.20:2222").await.is_err_and(|e| e.to_string().contains("port is 22")));
    // a linked tablet's record is never replaced over Tailscale
    let before = links.info(DEVICE).unwrap();
    assert!(links.link_tailscale(DEVICE, &address).await.is_err_and(|e| e.to_string().contains("linked already")));
    assert_eq!(links.info(DEVICE).unwrap(), before);
}

#[test]
fn a_few_tries_a_minute_per_account_and_per_tablet() {
    for _ in 0..5 {
        super::tries_left("account-a", "192.168.1.10").unwrap();
    }
    assert!(matches!(super::tries_left("account-a", "192.168.1.2"), Err(LinkError::Refused(e)) if e.contains("too many")));
    // the same tablet from another account, with or without its port
    for _ in 0..5 {
        super::tries_left("account-b", "192.168.1.100").unwrap();
    }
    assert!(super::tries_left("account-c", "192.168.1.100:22").is_err());
    super::tries_left("account-c", "192.168.1.1").unwrap();
}

#[tokio::test]
async fn a_probe_never_unlinks_a_linked_tablet() {
    let data = tempfile::tempdir().unwrap();
    let links = Links::new(data.path());
    let (address, _) = tablet(host_key(1), "SSH-2.0-dropbear_2025.89", false).await;
    links.probe(DEVICE, &address).await.unwrap();
    confirm_link(&links, DEVICE, Secret::new(PASSWORD)).await.unwrap();
    // at the same host key, a probe changes only the address the link uses
    let again = links.probe(DEVICE, &address).await.unwrap();
    assert!(again.linked && again.password);
    assert!(links.info(DEVICE).unwrap().linked);
    // another host key at the address takes nothing: the link stays as it was until Unlink
    let (other, state) = tablet(host_key(2), "SSH-2.0-dropbear_2025.89", false).await;
    assert_eq!(links.probe(DEVICE, &other).await.unwrap_err(), LinkError::HostKeyChanged);
    let kept = links.info(DEVICE).unwrap();
    assert!(kept.linked && kept.address == address);
    assert!(state.lock().ran.is_empty() && state.lock().passwords == 0);
    // Unlink forgets it here even when the tablet that answers is another
    let mut moved = kept.clone();
    moved.address = other;
    links.save(DEVICE, &moved).unwrap();
    assert!(!links.unlink(DEVICE).await.unwrap());
    assert!(links.info(DEVICE).is_none());
}

#[tokio::test]
async fn a_tablet_links_over_tailscale_with_no_password() {
    let data = tempfile::tempdir().unwrap();
    let links = Links::new(data.path());
    let state = Arc::new(Mutex::new(State::default()));
    // the tablet's own SSH server, as the link's port on the tailnet starts it, and Tailscale SSH beside it
    let (own, _) = tablet_on(host_key(1), "SSH-2.0-dropbear_2025.89", false, DISPATCHER_VERSION, state.clone()).await;
    let (tailscale, _) = tablet_on(host_key(9), "SSH-2.0-Tailscale", false, DISPATCHER_VERSION, state.clone()).await;
    let name = tailscale.split(':').next().unwrap().to_string();
    let port_of = |a: &str| a.rsplit(':').next().unwrap().to_string();
    // the stand-in answers on another port than 22: the tests reach it through its own port
    let typed = format!("{name}:{}", port_of(&tailscale));
    // the tailnet's rules let this server in: no password, the key and the dispatcher are written
    state.lock().none = true;
    state.lock().tailnet_on = format!("homecloud-link tailnet-ssh hook=yes unit=active address={own}\n");
    let linked = links.link_tailscale(DEVICE, &typed).await.unwrap();
    assert!(linked.linked && linked.proven);
    {
        let st = state.lock();
        assert_eq!(st.passwords, 0, "no password is ever sent");
        assert!(st.ran.iter().any(|(c, i)| c.contains(DISPATCHER_PATH) && i == DISPATCHER));
    }
    let info = links.info(DEVICE).unwrap();
    assert_eq!((info.address.as_str(), info.tailnet.as_str()), (own.as_str(), own.as_str()));
    assert_eq!(info.host_key.split_whitespace().nth(1), host_key(1).public_key().to_openssh().unwrap().split_whitespace().nth(1), "the tablet's own host key is pinned, not Tailscale's");
    // later connections use the key alone
    assert!(links.check(DEVICE).await.unwrap().linked);
    // the rules ask for an approval: its link is said, not followed, and nothing is written
    let data = tempfile::tempdir().unwrap();
    let links = Links::new(data.path());
    let before = state.lock().ran.len();
    state.lock().none = false;
    state.lock().banner = Some("# Tailscale SSH requires an additional check.\n# To authenticate, visit: https://login.tailscale.com/a/CHANGE_ME\n".into());
    let e = links.link_tailscale(DEVICE, &typed).await.unwrap_err();
    assert_eq!(e, LinkError::TailscaleApproval("https://login.tailscale.com/a/CHANGE_ME".into()));
    assert!(e.to_string().starts_with("Tailscale wants you to approve this once"));
    // not allowed at all: what to do next
    state.lock().banner = None;
    assert!(matches!(links.link_tailscale(DEVICE, &typed).await, Err(LinkError::Refused(e)) if e.contains("SSH rules")));
    assert_eq!(state.lock().ran.len(), before);
    // a home address is not a Tailscale one, and the tablet's own SSH server is not Tailscale SSH
    assert!(matches!(links.link_tailscale(DEVICE, "192.168.1.10").await, Err(LinkError::Refused(e)) if e.contains("not a Tailscale address")));
    assert_eq!(links.link_tailscale(DEVICE, &format!("{name}:{}", port_of(&own))).await.unwrap_err(), LinkError::NoTablet);
    assert!(super::tailscale_approval("visit https://example.com/a/1").is_none());
    // a name that does not resolve here is said as such, apart from nothing answering
    let e = links.link_tailscale(DEVICE, "nothing.invalid").await.unwrap_err();
    assert_eq!(e, LinkError::Refused(super::not_resolved("nothing.invalid")));
    assert!(e.to_string().contains("does not resolve here") && e.to_string() != LinkError::NoTablet.to_string());
}

#[test]
fn the_dispatcher_tells_the_rust_tools_from_the_originals_and_never_runs_an_original_over_them() {
    if std::process::Command::new("sh").arg("-c").arg("exit 0").status().map(|s| !s.success()).unwrap_or(true) {
        eprintln!("no sh here: skipped");
        return;
    }
    let tablet = FakeTablet::new();
    let at = |p: &str| tablet.dir.path().join(p);
    let script = |p: &str, body: &str| {
        std::fs::create_dir_all(at(p).parent().unwrap()).unwrap();
        std::fs::write(at(p), format!("#!/bin/sh\n{body}\n")).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(at(p), std::fs::Permissions::from_mode(0o755)).unwrap();
        }
    };
    let ran = at("work/ran");
    let ran_unix = format!("{}/work/ran", tablet.root);
    let pieces = |tablet: &FakeTablet| -> std::collections::BTreeMap<String, String> {
        let (code, said, _) = tablet.run("rmfakecloud-link-test", "pieces");
        assert_eq!(code, Some(0), "{said}");
        said.strip_prefix("homecloud-link pieces ").unwrap().split(' ').map(|kv| kv.split_once('=').unwrap()).map(|(k, v)| (k.to_string(), v.to_string())).collect()
    };

    // neither
    let had = pieces(&tablet);
    assert_eq!((had["proxyrs"].as_str(), had["tripletaprs"].as_str(), had["installer"].as_str(), had["tripletap"].as_str()), ("none", "none", "none", "none"));
    let st = super::pieces::states(&had, super::CURRENT_DISPATCHER);
    assert_eq!((st["proxy"].state, st["tripletap"].state), ("none", "none"));

    // the originals: the Go installer and its program, which is never run to ask its version (it has no proxy.yml)
    script("home/root/rmfakecloud/install.sh", &format!("echo install.sh \"$@\" >> {ran_unix}"));
    script("home/root/rmfakecloud/rmfakecloud-proxy", &format!("echo go-proxy \"$@\" >> {ran_unix}"));
    std::fs::create_dir_all(at("home/root/xovi-tripletap")).unwrap();
    std::fs::write(at("home/root/xovi-tripletap/main.sh"), "#!/bin/sh\n").unwrap();
    let had = pieces(&tablet);
    assert_eq!((had["proxyrs"].as_str(), had["tripletaprs"].as_str()), ("none", "none"));
    assert_ne!(had["installer"], "none");
    assert!(!ran.exists(), "the Go proxy's program was run");
    assert_eq!(super::pieces::states(&had, super::CURRENT_DISPATCHER)["proxy"].tool, "");

    // the Rust tools over them: proxy.yml and its program, triple-tap's own program; each says its status line
    script(
        "home/root/rmfakecloud/rmfakecloud-proxy",
        "[ \"$1\" = status ] || exit 1\necho starting\necho 'rmfakecloud-proxy status version=1.0.0 installed=yes config=yes system=yes certs=ok active=yes repair=no later=x'",
    );
    std::fs::write(at("home/root/rmfakecloud/proxy.yml"), "upstream: https://cloud.example.com\n").unwrap();
    script(
        "home/root/xovi-tripletap/xovi-tripletap",
        "[ \"$1\" = status ] || exit 1\necho 'xovi-tripletap status version=1.0.0 installed=yes unit=no enabled=no active=no repair=needed'\nexit 3",
    );
    std::fs::write(at("home/root/xovi-tripletap/version.txt"), "1.0.0\n").unwrap();
    let had = pieces(&tablet);
    assert_eq!((had["proxyrs"].as_str(), had["tripletaprs"].as_str()), ("1.0.0", "1.0.0+repair"));
    let st = super::pieces::states(&had, super::CURRENT_DISPATCHER);
    assert_eq!((st["proxy"].state, st["proxy"].tool, st["proxy"].installed.as_str()), ("current", super::pieces::RUST_PROXY, "1.0.0"));
    assert_eq!((st["tripletap"].state, st["tripletap"].tool, st["tripletap"].repair), ("update", super::pieces::RUST_TRIPLETAP, true), "its repair is the update");
    // and the originals' actions refuse to go over them, before anything is written or run
    let before = tablet.listing();
    for command in ["proxy https://cloud.example.com", "tripletap v1.1.1", &format!("installer {}", super::proxy::INSTALLERS[0].1), &format!("tripletap-file main.sh {}", super::tripletap::FILES[0].2)] {
        let (code, said, tools) = tablet.run("rmfakecloud-link-test", command);
        assert_eq!(code, Some(5), "{command}: {said}");
        assert!(!tools.contains("systemctl stop") && !tools.contains("mount"), "{command}: {tools}");
    }
    assert!(!ran.exists(), "the Go installer was run");
    // the Rust proxy is pointed at the server only when it is a build the dispatcher pins: this stand-in is not one,
    // so it is refused, untouched and unrun, before the interface is stopped
    let (code, said, tools) = tablet.run("rmfakecloud-link-test", "rs-proxy install https://cloud.example.com");
    assert_eq!(code, Some(5), "{said}");
    assert!(!tools.contains("systemctl stop") && !tools.contains("mount"), "{tools}");
    let after = tablet.listing();
    assert_eq!(after.iter().filter(|e| !e.0.starts_with("run/")).collect::<Vec<_>>(), before.iter().filter(|e| !e.0.starts_with("run/")).collect::<Vec<_>>());
}

#[test]
fn the_rust_tools_own_commands_run_only_pinned_builds_and_pass_on_their_last_line() {
    if std::process::Command::new("sh").arg("-c").arg("exit 0").status().map(|s| !s.success()).unwrap_or(true) {
        eprintln!("no sh here: skipped");
        return;
    }
    let tablet = FakeTablet::new();
    let root = tablet.root.clone();
    let at = |p: &str| tablet.dir.path().join(p);
    let script = |p: &str, body: &str| {
        std::fs::create_dir_all(at(p).parent().unwrap()).unwrap();
        std::fs::write(at(p), format!("#!/bin/sh\n{body}\n")).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(at(p), std::fs::Permissions::from_mode(0o755)).unwrap();
        }
    };
    let ran = at("work/ran");
    // an interface that runs steadily: systemctl says no unit failed
    script("bin/systemctl", &format!("echo \"systemctl $*\" >> \"{root}/tools.log\"\ncase \"$1\" in is-failed) exit 1 ;; show) echo 0 ;; esac\nexit 0"));
    // a stand-in counts as a pinned build only when it says PINNED: sha256sum, first on the path, gives its tool's
    // pinned sum for it, and the real sum for anything else
    script(
        "bin/sha256sum",
        &format!(
            "if grep -q PINNED \"$1\" 2>/dev/null; then case $1 in *rmfakecloud-proxy*) echo \"{} $1\"; exit 0 ;; *xovi-tripletap*) echo \"{} $1\"; exit 0 ;; esac; fi\nexec /usr/bin/env -i PATH=/usr/bin:/bin sha256sum \"$@\"",
            super::rstools::PROXY.builds[0].1,
            super::rstools::TRIPLETAP.builds[0].1
        ),
    );
    let said_by = |name: &str, mark: &str| {
        format!("# {mark}\necho \"{mark} {name} $*\" >> {root}/work/ran\ncase $1 in\n  status) echo '{name} status version=1.0.0 repair=no' ;;\n  install) echo working; echo '{name} installed restart=done' ;;\n  repair) echo '{name} repaired restart=no' ;;\n  uninstall) echo '{name} uninstalled restart=no' ;;\nesac")
    };
    std::fs::write(at("home/root/rmfakecloud/proxy.yml"), "upstream: \"https://cloud.example.com\"\n").unwrap();

    // a Rust tool in place that is not a pinned build is refused untouched, before the interface is stopped
    script("home/root/rmfakecloud/rmfakecloud-proxy", &said_by("rmfakecloud-proxy", "unknown"));
    script("home/root/xovi-tripletap/xovi-tripletap", &said_by("xovi-tripletap", "unknown"));
    script("home/root/xovi/start", "exit 0");
    for command in ["rs-proxy install https://cloud.example.com", "rs-proxy repair", "rs-tripletap repair", "rs-tripletap install"] {
        let (code, said, tools) = tablet.run("rmfakecloud-link-test", command);
        assert_eq!(code, Some(5), "{command}: {said}");
        assert!(!tools.contains("systemctl stop") && !tools.contains("mask"), "{command}: {tools}");
    }
    assert!(!ran.exists(), "an unknown build ran");

    // the pinned builds: each command is the tool's own, its last line passed on as it said it
    script("home/root/rmfakecloud/rmfakecloud-proxy", &said_by("rmfakecloud-proxy", "PINNED"));
    script("home/root/xovi-tripletap/xovi-tripletap", &said_by("xovi-tripletap", "PINNED"));
    let (code, said, tools) = tablet.run("rmfakecloud-link-test", "rs-proxy install http://192.0.2.10:3000");
    assert_eq!(code, Some(0), "{said}");
    assert!(said.starts_with("homecloud-link rs-proxy rmfakecloud-proxy installed restart=done mods="), "{said}");
    assert!(tools.contains("systemctl mask --runtime") && tools.contains("systemctl reset-failed xochitl.service"), "under the guard, the start limit reset: {tools}");
    let log = std::fs::read_to_string(&ran).unwrap();
    assert!(log.contains("PINNED rmfakecloud-proxy install http://192.0.2.10:3000 --allow-http"), "an http address is the server's own choice: {log}");
    for (command, line) in [
        ("rs-proxy repair", "homecloud-link rs-proxy rmfakecloud-proxy repaired restart=no mods="),
        ("rs-tripletap install", "homecloud-link rs-tripletap xovi-tripletap installed restart=done"),
        ("rs-tripletap repair", "homecloud-link rs-tripletap xovi-tripletap repaired restart=no"),
    ] {
        let (code, said, _) = tablet.run("rmfakecloud-link-test", command);
        assert!(code == Some(0) && said.starts_with(line), "{command}: {code:?} {said}");
    }
    // a build the link kept installs itself, and only a pinned one: one that is not pinned is never run, the one in
    // place runs instead
    script("home/root/.homecloud/rs/rmfakecloud-proxy", &said_by("rmfakecloud-proxy", "kept-not-pinned"));
    assert_eq!(tablet.run("rmfakecloud-link-test", "rs-proxy install https://cloud.example.com").0, Some(0));
    let log = std::fs::read_to_string(&ran).unwrap();
    assert!(!log.contains("kept-not-pinned") && log.ends_with("PINNED rmfakecloud-proxy install https://cloud.example.com\n"), "{log}");
    script("home/root/.homecloud/rs/xovi-tripletap", &format!("# PINNED kept\necho \"kept xovi-tripletap $*\" >> {root}/work/ran\necho 'xovi-tripletap installed restart=no'"));
    assert_eq!(tablet.run("rmfakecloud-link-test", "rs-tripletap install").0, Some(0));
    assert!(std::fs::read_to_string(&ran).unwrap().ends_with("kept xovi-tripletap install\n"));
    assert!(!at("home/root/.homecloud/rs/xovi-tripletap").exists(), "the kept build is gone once it installed itself");
    // a tool that does not end with its documented line is not taken for done
    script("home/root/xovi-tripletap/xovi-tripletap", "# PINNED\necho something else");
    assert_eq!(tablet.run("rmfakecloud-link-test", "rs-tripletap repair").0, Some(4));
    // triple-tap installs only beside xovi
    std::fs::remove_file(at("home/root/xovi/start")).unwrap();
    assert_eq!(tablet.run("rmfakecloud-link-test", "rs-tripletap install").0, Some(1));
    // a build is kept only at a pinned sum, and whole
    assert_eq!(tablet.run("rmfakecloud-link-test", &format!("rs-file rmfakecloud-proxy {}", super::rstools::PROXY.builds[0].1)).0, Some(4), "no input is not the build");
    assert!(!at("home/root/.homecloud/rs/rmfakecloud-proxy.homecloud").exists() || std::fs::metadata(at("home/root/.homecloud/rs/rmfakecloud-proxy.homecloud")).unwrap().len() == 0);
    // the proxy's uninstall is no word of the link's; without the tool in place, repair is refused
    assert_eq!(tablet.run("rmfakecloud-link-test", "rs-proxy uninstall").0, Some(2));
    assert!(!std::fs::read_to_string(&ran).unwrap().contains("uninstall"));
    std::fs::remove_file(at("home/root/rmfakecloud/proxy.yml")).unwrap();
    assert_eq!(tablet.run("rmfakecloud-link-test", "rs-proxy repair").0, Some(1));
}

/// A job of the Backups row, followed until it ends, as the page follows it.
async fn job_end(links: &Arc<Links>, within: Duration) -> serde_json::Value {
    let until = tokio::time::Instant::now() + within;
    while tokio::time::Instant::now() < until {
        let list = links.backup_list(DEVICE, ACCOUNT);
        if list["job"]["ended"].as_str().is_some_and(|e| !e.is_empty()) {
            return list;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the job did not end: {}", links.backup_list(DEVICE, ACCOUNT));
}

#[tokio::test]
async fn a_put_back_the_tablet_refuses_ends_at_once_with_its_reason() {
    let data = tempfile::tempdir().unwrap();
    let links = Arc::new(Links::new(data.path()));
    let (address, state) = tablet_with(host_key(3), "SSH-2.0-dropbear_2025.89", false, DISPATCHER_VERSION).await;
    links.probe(DEVICE, &address).await.unwrap();
    confirm_link(&links, DEVICE, Secret::new(PASSWORD)).await.unwrap();
    // a backup larger than an SSH window, so the put back cannot be sent in one go
    state.lock().backup_pad = 4 << 20;
    links.backup_start(DEVICE, None, ACCOUNT).unwrap();
    let name = job_end(&links, Duration::from_secs(20)).await["job"]["ended"].as_str().unwrap().to_string();
    assert!(super::backup::backup_name(&name), "{name}");
    // the dispatcher refuses before it reads a byte (as it does without room for it): the put back ends with its
    // reason, the tablet is free again, and nothing of the stream is left on the server
    state.lock().refuse_restore = Some("the tablet has 0 MB free and the backup needs 72 MB, so nothing was changed");
    links.backup_start(DEVICE, Some(name.clone()), ACCOUNT).unwrap();
    let list = job_end(&links, Duration::from_secs(10)).await;
    assert_eq!(list["job"]["ended"], "failed", "{list}");
    assert!(list["job"]["error"].as_str().unwrap().contains("0 MB free"), "{list}");
    links.check(DEVICE).await.expect("the tablet is not held any more");
    let mut left: Vec<_> = std::fs::read_dir(data.path().join("tablets").join(DEVICE).join("backups")).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    left.sort();
    assert_eq!(left, [name.clone(), format!("{name}.owner")], "the backup and its record");
}

/// A linked tablet whose backup is larger than an SSH window, with one backup kept of it.
async fn tablet_with_a_backup(data: &Path) -> (Arc<Links>, Arc<Mutex<State>>, String) {
    let links = Arc::new(Links::new(data));
    let (address, state) = tablet_with(host_key(3), "SSH-2.0-dropbear_2025.89", false, DISPATCHER_VERSION).await;
    links.probe(DEVICE, &address).await.unwrap();
    confirm_link(&links, DEVICE, Secret::new(PASSWORD)).await.unwrap();
    state.lock().backup_pad = 4 << 20;
    links.backup_start(DEVICE, None, ACCOUNT).unwrap();
    let list = job_end(&links, Duration::from_secs(20)).await;
    assert_eq!((list["job"]["step"].as_u64(), list["job"]["steps"].as_u64(), list["job"]["stepName"].as_str()), (Some(3), Some(3), Some("Checking the backup")), "{list}");
    let name = list["job"]["ended"].as_str().unwrap().to_string();
    (links, state, name)
}

#[tokio::test]
async fn a_put_back_shows_its_steps_and_the_bytes_sent() {
    let data = tempfile::tempdir().unwrap();
    let (links, _state, name) = tablet_with_a_backup(data.path()).await;
    links.backup_start(DEVICE, Some(name), ACCOUNT).unwrap();
    let first = links.backup_list(DEVICE, ACCOUNT);
    assert_eq!((first["job"]["steps"].as_u64(), first["job"]["cancellable"].as_bool()), (Some(4), Some(true)), "{first}");
    let list = job_end(&links, Duration::from_secs(20)).await;
    let job = &list["job"];
    assert_eq!((job["ended"].as_str(), job["step"].as_u64(), job["stepName"].as_str(), job["cancellable"].as_bool()), (Some("restored"), Some(4), Some("Swapping the documents in"), Some(false)), "{list}");
    assert!(job["total"].as_u64().unwrap() > 4 << 20 && job["done"] == job["total"], "every byte sent is counted: {list}");
}

#[tokio::test]
async fn a_put_back_the_tablet_stops_taking_fails_and_lets_the_tablet_go() {
    let data = tempfile::tempdir().unwrap();
    let (links, state, name) = tablet_with_a_backup(data.path()).await;
    state.lock().restore_stops_after = Some(1 << 20);
    links.backup_start(DEVICE, Some(name), ACCOUNT).unwrap();
    // ends after the stall limit, not after the transfer's hour
    let list = job_end(&links, STALL + Duration::from_secs(30)).await;
    assert!(list["job"]["error"].as_str().unwrap().contains("stopped taking"), "{list}");
    assert!(links.hold(DEVICE).is_ok(), "the tablet is free again");
}

#[tokio::test]
async fn a_put_back_is_cancelled_while_it_is_sent() {
    let data = tempfile::tempdir().unwrap();
    let (links, state, name) = tablet_with_a_backup(data.path()).await;
    state.lock().restore_stops_after = Some(1 << 20);
    links.backup_start(DEVICE, Some(name.clone()), ACCOUNT).unwrap();
    for _ in 0..100 {
        if links.backup_list(DEVICE, ACCOUNT)["job"]["step"] == 3 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    // another account with a client under the same id sees nothing of it, and does not cancel it
    assert!(links.backup_list(DEVICE, "other")["job"].is_null() && links.backup_list(DEVICE, "")["job"].is_null());
    assert!(matches!(links.backup_cancel(DEVICE, "other"), Err(LinkError::Refused(ref e)) if e == "no backup or restore runs"));
    assert_eq!(links.backup_list(DEVICE, ACCOUNT)["job"]["ended"], "", "still running");
    links.backup_cancel(DEVICE, ACCOUNT).unwrap();
    assert!(links.backup_list(DEVICE, "other")["job"].is_null(), "nor its error");
    let list = links.backup_list(DEVICE, ACCOUNT);
    assert_eq!((list["job"]["ended"].as_str(), list["job"]["error"].as_str()), (Some("failed"), Some("cancelled")), "{list}");
    assert!(matches!(links.backup_cancel(DEVICE, ACCOUNT), Err(LinkError::Refused(_))), "nothing runs now");
    // the task is gone at once: the tablet is free and the stream it sent is removed
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(links.hold(DEVICE).is_ok(), "the tablet is free again");
    let mut left: Vec<_> = std::fs::read_dir(data.path().join("tablets").join(DEVICE).join("backups")).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    left.sort();
    assert_eq!(left, [name.clone(), format!("{name}.owner")], "the backup and its record");
}

#[tokio::test]
async fn what_a_stopped_server_left_is_cleared_by_the_next_job() {
    let data = tempfile::tempdir().unwrap();
    let (links, _state, name) = tablet_with_a_backup(data.path()).await;
    let dir = data.path().join("tablets").join(DEVICE).join("backups");
    for left in [format!("{name}.restore"), "20261217T000000Z.tar.part".into(), "20261217T000000Z.tar.check".into()] {
        std::fs::write(dir.join(left), b"x").unwrap();
    }
    links.backup_start(DEVICE, Some(name.clone()), ACCOUNT).unwrap();
    job_end(&links, Duration::from_secs(20)).await;
    let mut left: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    left.sort();
    assert_eq!(left, [name.clone(), format!("{name}.owner")], "the backup and its record");
}

#[tokio::test]
async fn an_uploaded_backup_is_checked_like_one_the_server_made() {
    let data = tempfile::tempdir().unwrap();
    let (links, _state, name) = tablet_with_a_backup(data.path()).await;
    let dir = data.path().join("tablets").join(DEVICE).join("backups");
    let upload = |bytes: &[u8]| {
        let path = data.path().join("tablets").join(DEVICE).join(".transfer-test");
        std::fs::write(&path, bytes).unwrap();
        path
    };
    let kept = std::fs::read(dir.join(&name)).unwrap();
    // the same backup again: its time is taken
    let again = links.backup_import(DEVICE, &format!("tablet-{name}"), &upload(&kept), ACCOUNT).await;
    assert!(matches!(again, Err(LinkError::Refused(ref e)) if e.contains("already here")), "{again:?}");
    std::fs::remove_file(dir.join(&name)).unwrap();
    // downloaded and uploaded back: named by the time in its file name, listed, and put back
    let back = links.backup_import(DEVICE, &format!("C:\\Downloads\\tablet-{name}"), &upload(&kept), ACCOUNT).await.unwrap();
    assert_eq!(back, name);
    assert_eq!(links.backup_list(DEVICE, ACCOUNT)["backups"][0]["name"], name.as_str());
    links.backup_start(DEVICE, Some(name.clone()), ACCOUNT).unwrap();
    assert_eq!(job_end(&links, Duration::from_secs(20)).await["job"]["ended"], "restored");
    // a file of another name is named now
    std::fs::remove_file(dir.join(&name)).unwrap();
    let other = links.backup_import(DEVICE, "my backup.tar", &upload(&kept), ACCOUNT).await.unwrap();
    assert!(super::backup::backup_name(&other), "{other}");
    // refused as the server refuses its own: not a tar, a link inside, no documents, cut short; nothing is kept
    let link = super::tar::tests::entry("./.local/share/remarkable/xochitl/x.metadata", b'2', b"");
    let mut no_docs = super::tar::tests::entry("./etc/passwd", b'0', b"x");
    no_docs.extend(vec![0u8; 1024]);
    for bad in [b"not a tar at all".to_vec(), [link, vec![0u8; 1024]].concat(), no_docs, kept[..kept.len() / 2].to_vec()] {
        let said = links.backup_import(DEVICE, "tablet-20261201T000000Z.tar", &upload(&bad), ACCOUNT).await;
        assert!(matches!(said, Err(LinkError::Refused(ref e)) if e.starts_with("this is not a backup")), "{said:?}");
    }
    let names: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).filter(|n| super::backup::backup_name(n)).collect();
    assert_eq!(names, [other]);
    assert!(!data.path().join("tablets").join(DEVICE).join(".transfer-test").exists(), "the upload is not left behind");
}

#[test]
fn an_uploaded_backup_is_named_by_the_time_in_its_file_name() {
    use super::backup::uploaded_name;
    assert_eq!(uploaded_name("tablet-20261217T180000Z.tar").as_deref(), Some("20261217T180000Z.tar"));
    assert_eq!(uploaded_name("20261217T180000Z.tar").as_deref(), Some("20261217T180000Z.tar"));
    assert_eq!(uploaded_name("/x/y/tablet-20261217T180000Z.tar").as_deref(), Some("20261217T180000Z.tar"));
    for none in ["", "x.tar", "tablet-2026121xT180000Z.tar", "tablet-20261217T180000Z.tar.gz", "tablet-20261217T180000Z (1).tar"] {
        assert_eq!(uploaded_name(none), None, "{none}");
    }
}


#[test]
fn a_vellum_package_the_tablet_is_reached_through_is_named() {
    let ok = Some(0);
    assert_eq!(super::vellum_route_package(ok, "homecloud-link vellum-state present=yes os=3.29.1.0\ninstalled xovi 1\ninstalled tailscale 1.104.5-r1\n"), Some(Some("tailscale")));
    assert_eq!(super::vellum_route_package(ok, "homecloud-link vellum-state present=yes os=3.29.1.0\ninstalled xovi 1\ninstalled tailscale-tun 1\nworld tailscale\n"), Some(None), "only an installed package, by its whole name");
    assert_eq!(super::vellum_route_package(ok, "homecloud-link vellum-state present=no"), Some(None));
    // a read that did not answer whole knows nothing of what Vellum installed
    assert_eq!(super::vellum_route_package(Some(1), "homecloud-link vellum-state present=yes os=3.29.1.0\n"), None, "an exit other than 0");
    assert_eq!(super::vellum_route_package(None, "homecloud-link vellum-state present=no"), None, "no exit status");
    assert_eq!(super::vellum_route_package(ok, ""), None, "nothing said");
    assert_eq!(super::vellum_route_package(ok, "installed xovi 1\n"), None, "no head line");
}

#[test]
fn an_uninstall_without_its_log_is_judged_by_the_system_read_after_it() {
    let sys = |pairs: &[(&str, &str)]| pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect::<std::collections::BTreeMap<_, _>>();
    let command = "vellum-uninstall keep";
    assert_eq!(super::uninstall_seen(command, Some(&sys(&[("vellum", "no"), ("mods", "yes")]))).unwrap()["code"], 0);
    assert_eq!(super::uninstall_seen(command, Some(&sys(&[("vellum", "no"), ("mods", "no")]))).unwrap()["code"], 0, "keep or all, with or without the mods");
    let still = super::uninstall_seen(command, Some(&sys(&[("vellum", "yes"), ("mods", "yes")]))).unwrap_err().to_string();
    assert!(still.contains("Vellum is still on the tablet"), "{still}");
    let down = super::uninstall_seen(command, Some(&sys(&[("vellum", "no")]))).unwrap_err().to_string();
    assert!(down.contains("interface is not running"), "{down}");
    let unread = super::uninstall_seen(command, None).unwrap_err().to_string();
    assert!(unread.contains("could not be read"), "{unread}");
    assert!(super::uninstall_seen(command, Some(&sys(&[("mods", "yes")]))).is_err(), "no word of Vellum is not Vellum gone");
}

#[tokio::test]
async fn the_tablet_page_s_own_actions_run_from_dispatcher_59() {
    let data = tempfile::tempdir().unwrap();
    let links = Links::new(data.path());
    let (address, state) = tablet_with(host_key(5), "SSH-2.0-dropbear_2025.89", false, DISPATCHER_VERSION).await;
    links.probe(DEVICE, &address).await.unwrap();
    confirm_link(&links, DEVICE, Secret::new(PASSWORD)).await.unwrap();
    let none = Input::default();
    assert_eq!(links.run(DEVICE, Action::StockStart, &none).await.unwrap()["running"], true);
    let built = links.run(DEVICE, Action::RebuildHashtable, &none).await.unwrap();
    assert_eq!((built["code"].as_i64(), built["output"].as_str(), built["mods"].as_bool()), (Some(0), Some("[qtrb] hashtab saved"), Some(true)));
    let debug = links.run(DEVICE, Action::XoviDebug, &none).await.unwrap();
    assert_eq!((debug["code"].as_i64(), debug["output"].as_str()), (Some(124), Some("xovi: loaded")), "the debug start's output, ended by its time limit");
    // what the server kept of Vellum is read again after a Vellum action, not left until the next check
    let mut kept = links.info(DEVICE).unwrap();
    kept.system.insert("vellum".into(), "stale".into());
    links.save(DEVICE, &kept).unwrap();
    let again = links.run(DEVICE, Action::VellumReenable, &none).await.unwrap();
    assert_eq!((again["code"].as_i64(), again["reenable"].as_str()), (Some(0), Some("ok")));
    assert_eq!(links.info(DEVICE).unwrap().system.get("vellum").map(String::as_str), Some("no"), "the tablet's Vellum as it reads now");
    links.run(DEVICE, Action::VellumUninstall, &none).await.unwrap();
    links.run(DEVICE, Action::VellumUninstallAll, &none).await.unwrap();
    // the sleep screen: only a PNG of at most 8 MiB, sent with its sum; reset takes it away
    let png = [&b"\x89PNG\r\n\x1a\n"[..], b"made up picture"].concat();
    let picture = |p: &[u8]| Input { picture: p.to_vec(), ..Input::default() };
    assert!(matches!(links.run(DEVICE, Action::SleepScreen, &picture(b"GIF89a")).await.unwrap_err(), LinkError::Refused(_)));
    let large = [&png[..], &vec![0u8; super::SLEEP_SCREEN_LARGEST]].concat();
    assert!(matches!(links.run(DEVICE, Action::SleepScreen, &picture(&large)).await.unwrap_err(), LinkError::Refused(_)));
    assert_eq!(links.run(DEVICE, Action::SleepScreen, &picture(&png)).await.unwrap()["set"], true);
    assert_eq!(links.run(DEVICE, Action::SleepScreenReset, &none).await.unwrap()["set"], false);
    assert_eq!(links.run(DEVICE, Action::Unpair, &none).await.unwrap()["restarted"], true);
    assert!(Action::Unpair.plan().check().is_ok() && Action::from_name("unpair").is_none(), "only with Unpair, never on its own");
    assert_eq!(Action::Unpair.needs(), super::UNPAIR_DISPATCHER);
    let ran: Vec<String> = state.lock().ran.iter().map(|(c, _)| c.clone()).filter(|c| !matches!(c.as_str(), "steady" | "status" | "configs")).collect();
    let sum = super::proxy::sha256(&png);
    assert!(ran.ends_with(&["stock", "hashtab-rebuild", "xovi-debug", "vellum-reenable", "vellum-uninstall keep", "vellum-uninstall all", &format!("sleep-screen {sum}"), "sleep-screen reset", "unpair"].map(String::from)), "{ran:?}");
    for a in [Action::StockStart, Action::RebuildHashtable, Action::XoviDebug, Action::SleepScreen, Action::SleepScreenReset, Action::VellumReenable, Action::VellumUninstall, Action::VellumUninstallAll] {
        assert_eq!(Action::from_name(a.name()), Some(a));
        assert!(a.plan().check().is_ok(), "{a:?}: everything it writes is allowed");
        let vellum = matches!(a, Action::VellumReenable | Action::VellumUninstall | Action::VellumUninstallAll);
        assert_eq!(a.needs(), if vellum { super::VELLUM_UNIT_DISPATCHER } else { super::TOOLS_DISPATCHER }, "{a:?}: Vellum's from the dispatcher whose unit carries them");
    }
    // an interface left stopped, or an earlier action not taken back, is not a success
    state.lock().reenable_ui = "held";
    let e = links.run(DEVICE, Action::VellumReenable, &none).await.unwrap_err().to_string();
    assert!(e.contains("the tablet's interface is not running"), "{e}");
    state.lock().reenable_ui = "";
    state.lock().reenable_back = "failed";
    let e = links.run(DEVICE, Action::VellumReenable, &none).await.unwrap_err().to_string();
    assert!(e.contains("could not be taken back"), "{e}");
    state.lock().reenable_back = "";
    // never while the tablet may be reached through a package Vellum installed: its program goes with Vellum's folder
    state.lock().vellum_state_extra = "installed tailscale 1.104.5-r1\n";
    let e = links.run(DEVICE, Action::VellumUninstall, &none).await.unwrap_err().to_string();
    assert!(e.contains("Vellum installed tailscale") && e.contains("Keep Vellum"), "{e}");
    let ran = state.lock().ran.iter().filter(|(c, _)| c.starts_with("vellum-uninstall")).count();
    assert!(links.run(DEVICE, Action::VellumUninstallAll, &none).await.is_err());
    assert_eq!(state.lock().ran.iter().filter(|(c, _)| c.starts_with("vellum-uninstall")).count(), ran, "refused before it runs");
    state.lock().vellum_state_extra = "";
    // nor when the tablet's state can not be read: what Vellum installed is then unknown
    state.lock().vellum_state_fails = true;
    for action in [Action::VellumUninstall, Action::VellumUninstallAll] {
        let e = links.run(DEVICE, action, &none).await.unwrap_err().to_string();
        assert!(e.contains("Could not check what Vellum installed"), "{e}");
    }
    assert_eq!(state.lock().ran.iter().filter(|(c, _)| c.starts_with("vellum-uninstall")).count(), ran, "refused before it runs");
    state.lock().vellum_state_fails = false;
    // Vellum's uninstall takes its own folder away, with the unit's log in it: the tablet's system then says it is gone
    state.lock().uninstall_log_lost = true;
    let gone = links.run(DEVICE, Action::VellumUninstall, &none).await.unwrap();
    assert_eq!(gone["code"].as_i64(), Some(0), "an uninstall whose log went with Vellum is done once Vellum is gone: {gone}");
    state.lock().uninstall_log_lost = false;
    state.lock().reenable_back = "earlier";
    assert_eq!(links.run(DEVICE, Action::VellumReenable, &none).await.unwrap()["earlier"], true);
    // an older dispatcher has none of them
    let (older, _) = tablet_with(host_key(6), "SSH-2.0-dropbear_2025.89", false, super::TOOLS_DISPATCHER - 1).await;
    let other = Links::new(data.path());
    other.probe("RM02B0000000002", &older).await.unwrap();
    confirm_link(&other, "RM02B0000000002", Secret::new(PASSWORD)).await.unwrap();
    assert_eq!(other.run("RM02B0000000002", Action::StockStart, &none).await.unwrap_err(), LinkError::Outdated);
}

#[tokio::test]
async fn a_tablets_backups_stay_through_unlink_and_a_new_link() {
    let data = tempfile::tempdir().unwrap();
    let links = Arc::new(Links::new(data.path()));
    let (address, _state) = tablet_with(host_key(3), "SSH-2.0-dropbear_2025.89", false, DISPATCHER_VERSION).await;
    links.probe(DEVICE, &address).await.unwrap();
    confirm_link(&links, DEVICE, Secret::new(PASSWORD)).await.unwrap();
    links.backup_start(DEVICE, None, ACCOUNT).unwrap();
    let name = job_end(&links, Duration::from_secs(20)).await["job"]["ended"].as_str().unwrap().to_string();
    let kept = std::fs::read(links.backup_path(DEVICE, &name, ACCOUNT).unwrap()).unwrap();
    // unlinked: the link is gone, its backup is listed and can be downloaded
    assert_eq!(links.unlink(DEVICE).await, Ok(true));
    assert!(links.info(DEVICE).is_none() && links.all().is_empty());
    assert_eq!(links.backup_list(DEVICE, ACCOUNT)["backups"][0]["name"], name.as_str());
    assert_eq!(std::fs::read(links.backup_path(DEVICE, &name, ACCOUNT).unwrap()).unwrap(), kept);
    let folder = data.path().join("tablets").join(DEVICE);
    let left: Vec<_> = std::fs::read_dir(&folder).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    assert_eq!(left, ["backups"], "nothing of the link is left");
    // linked again: the backup is there, puts back, and a downloaded one loads at once
    links.probe(DEVICE, &address).await.unwrap();
    confirm_link(&links, DEVICE, Secret::new(PASSWORD)).await.unwrap();
    assert_eq!(links.backup_list(DEVICE, ACCOUNT)["backups"][0]["name"], name.as_str());
    links.backup_start(DEVICE, Some(name.clone()), ACCOUNT).unwrap();
    assert_eq!(job_end(&links, Duration::from_secs(20)).await["job"]["ended"], "restored");
    links.backup_delete(DEVICE, &name, ACCOUNT).unwrap();
    let upload = folder.join(".transfer-test");
    std::fs::write(&upload, &kept).unwrap();
    assert_eq!(links.backup_import(DEVICE, &format!("tablet-{name}"), &upload, ACCOUNT).await.unwrap(), name);
    // added again with a pairing code: the new link takes the place of the old one, and the backup stays
    let id = links.create("admin").unwrap();
    links.probe(&id, &address).await.unwrap();
    confirm_link(&links, &id, Secret::new(PASSWORD)).await.unwrap();
    let mut info = links.info(&id).unwrap();
    info.pair_code = "abcdefgh".into();
    links.save(&id, &info).unwrap();
    assert!(links.paired("abcdefgh", DEVICE, ACCOUNT));
    assert!(links.info(&id).is_none() && links.check(DEVICE).await.unwrap().linked, "the new link works");
    assert_eq!(links.backup_list(DEVICE, ACCOUNT)["backups"][0]["name"], name.as_str());
    // only Delete removes it; then nothing is left of a tablet that is not linked
    assert_eq!(links.unlink(DEVICE).await, Ok(true));
    links.backup_delete(DEVICE, &name, ACCOUNT).unwrap();
    assert!(links.backup_list(DEVICE, ACCOUNT)["backups"].as_array().unwrap().is_empty());
}

/// A backup is the account's that made or loaded it: another account never lists, downloads, puts back or deletes it,
/// whatever tablet is linked. The owner keeps it through a reset (a new host key): it is listed with a note, and put
/// back once that is confirmed too.
#[tokio::test]
async fn a_backup_is_its_accounts_and_survives_a_reset() {
    let data = tempfile::tempdir().unwrap();
    let (links, _state, name) = tablet_with_a_backup(data.path()).await;
    let pinned = links.info(DEVICE).unwrap().host_key;
    assert_eq!(links.backup_owner(DEVICE, &name), Some(super::backup::BackupOwner { account_key: ACCOUNT.into(), account: String::new(), host_key: pinned.clone() }));
    let listed = |account: &str| links.backup_list(DEVICE, account)["backups"].as_array().unwrap().clone();
    let refused_to = |account: &str| {
        assert!(listed(account).is_empty(), "{account} lists it");
        assert!(links.backup_path(DEVICE, &name, account).is_none(), "{account} downloads it");
        assert!(matches!(links.backup_start_confirmed(DEVICE, Some(name.clone()), account, true), Err(LinkError::Refused(_))), "{account} puts it back");
        assert!(matches!(links.backup_delete(DEVICE, &name, account), Err(LinkError::Refused(_))), "{account} deletes it");
    };
    // another account with a client paired under the same id
    refused_to("other");
    refused_to("");
    assert_eq!(listed(ACCOUNT)[0]["otherTablet"], false);
    // the tablet reset: a new host key, linked again
    assert_eq!(links.unlink(DEVICE).await, Ok(true));
    let (address, _reset) = tablet_with(host_key(9), "SSH-2.0-dropbear_2025.89", false, DISPATCHER_VERSION).await;
    links.probe(DEVICE, &address).await.unwrap();
    confirm_link(&links, DEVICE, Secret::new(PASSWORD)).await.unwrap();
    assert_ne!(links.info(DEVICE).unwrap().host_key, pinned);
    // the owner still has it, with the note, and downloads it; put back asks once more, then runs
    assert_eq!((listed(ACCOUNT)[0]["name"].as_str(), listed(ACCOUNT)[0]["otherTablet"].as_bool()), (Some(name.as_str()), Some(true)));
    assert!(links.backup_path(DEVICE, &name, ACCOUNT).is_some());
    let asked = links.backup_start(DEVICE, Some(name.clone()), ACCOUNT);
    assert!(matches!(asked, Err(LinkError::Refused(ref e)) if e.contains("reset or replaced")), "{asked:?}");
    links.backup_start_confirmed(DEVICE, Some(name.clone()), ACCOUNT, true).unwrap();
    assert_eq!(job_end(&links, Duration::from_secs(20)).await["job"]["ended"], "restored");
    // another account sees nothing of it on the new tablet either
    refused_to("other");
    // a downloaded backup loaded on the new tablet's page is the loader's, from that tablet: no note
    let kept = std::fs::read(data.path().join("tablets").join(DEVICE).join("backups").join(&name)).unwrap();
    let upload = data.path().join("tablets").join(DEVICE).join(".transfer-test");
    std::fs::write(&upload, &kept).unwrap();
    let loaded = links.backup_import(DEVICE, "tablet-20260101T000000Z.tar", &upload, ACCOUNT).await.unwrap();
    assert_eq!(links.backup_owner(DEVICE, &loaded).unwrap().host_key, links.info(DEVICE).unwrap().host_key);
    assert!(!links.backup_from_other_tablet(DEVICE, &loaded));
    // unlinked: no key to compare, no note, the account still decides
    assert_eq!(links.unlink(DEVICE).await, Ok(true));
    assert!(listed(ACCOUNT).iter().all(|b| b["otherTablet"] == false) && listed(ACCOUNT).len() == 2);
    refused_to("other");
    // a delete takes the record with it
    let record = data.path().join("tablets").join(DEVICE).join("backups").join(format!("{name}.owner"));
    links.backup_delete(DEVICE, &name, ACCOUNT).unwrap();
    assert!(!record.exists());
}

/// Backups no account owns (kept before records, or recorded by an account's name before keys) get an owner only
/// where it is certain: a name record gets that account's key when `key_of` finds it older than the record, and
/// otherwise waits, even on a server of one account; a backup with no record goes to the server's one account when
/// it has only one, and otherwise waits, unreachable, for the administrator to assign it.
#[tokio::test]
async fn backups_with_no_owner_get_one_only_where_it_is_certain() {
    let data = tempfile::tempdir().unwrap();
    let (links, _state, name) = tablet_with_a_backup(data.path()).await;
    let record = data.path().join("tablets").join(DEVICE).join("backups").join(format!("{name}.owner"));
    let pinned = links.info(DEVICE).unwrap().host_key;
    let reachable = |key: &str| links.backup_path(DEVICE, &name, key).is_some();
    // kept before records, on a server of several accounts: no one's, listed for the administrator
    std::fs::remove_file(&record).unwrap();
    links.settle_backups(None, |_, _| Some("never".into()));
    assert!(!record.exists() && !reachable(ACCOUNT));
    assert_eq!(links.unowned_backups(), [(DEVICE.to_string(), name.clone(), String::new())]);
    assert!(links.backup_list(DEVICE, ACCOUNT)["backups"].as_array().unwrap().is_empty());
    // on a server with one account: that account's
    links.settle_backups(Some("sole"), |_, _| None);
    assert!(reachable("sole") && links.unowned_backups().is_empty());
    // a record by name: the key of the account of that name, asked with the time the record was written
    let by_name = |was: &str| std::fs::write(&record, serde_json::json!({"account": was, "hostKey": pinned}).to_string()).unwrap();
    by_name("alice");
    let written = std::fs::metadata(&record).unwrap().modified().unwrap();
    assert!(!reachable("sole"), "a name record is no one's until it has a key");
    links.settle_backups(Some("sole"), |n, at| (n == "alice" && at == written).then(|| "alice-key".to_string()));
    assert!(reachable("alice-key"));
    assert_eq!(links.backup_owner(DEVICE, &name).unwrap(), super::backup::BackupOwner { account_key: "alice-key".into(), account: String::new(), host_key: pinned.clone() });
    // its account gone, or made again after the record: it waits, on a server of one account too
    by_name("gone");
    links.settle_backups(Some("sole"), |_, _| None);
    assert!(!reachable("sole"));
    assert_eq!(links.unowned_backups(), [(DEVICE.to_string(), name.clone(), "gone".to_string())]);
    // the administrator assigns the device's backups, and is told which
    assert_eq!(links.assign_backups(DEVICE, "bob-key").unwrap(), std::slice::from_ref(&name));
    assert!(reachable("bob-key") && !reachable(ACCOUNT) && links.unowned_backups().is_empty());
    assert_eq!(links.assign_backups(DEVICE, "carol-key").unwrap(), Vec::<String>::new(), "an owned backup is not handed on");
    assert!(links.assign_backups("../x", "bob-key").is_err() && links.assign_backups(DEVICE, "").is_err());
}

/// A failed lookup, a closed port, silence and another device's SSH get one answer, after one fixed wait.
#[tokio::test]
async fn a_connect_that_finds_no_tablet_says_the_same_after_the_same_wait() {
    let data = tempfile::tempdir().unwrap();
    let links = Links::new(data.path());
    let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().to_string();
    // a listener that takes the connection and says nothing
    let quiet = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let silent = quiet.local_addr().unwrap().to_string();
    tokio::spawn(async move {
        let mut held = Vec::new();
        while let Ok((socket, _)) = quiet.accept().await {
            held.push(socket);
        }
    });
    let (other_ssh, _) = tablet(host_key(1), "SSH-2.0-OpenSSH_9.6", false).await;
    let not_ssh = saying("HTTP/1.1 400 Bad Request\r\n\r\n", None).await;
    let mut answers = Vec::new();
    for address in [closed.as_str(), silent.as_str(), "nothing.invalid", other_ssh.as_str(), not_ssh.as_str()] {
        let began = std::time::Instant::now();
        let e = links.probe(DEVICE, address).await.unwrap_err();
        // never sooner than the fixed wait, whatever answered; how much later is the runner's load, not the server's
        let took = began.elapsed();
        assert!(took >= super::PROBE_WAIT, "{address}: {took:?}");
        answers.push(e.to_string());
    }
    assert!(answers.iter().all(|a| *a == LinkError::NoTablet.to_string()), "{answers:?}");
    assert!(links.info(DEVICE).is_none(), "nothing kept");
    // a typed address outside the private networks is judged at once, before anything is sent
    use futures::FutureExt;
    let judged = links.probe(DEVICE, "192.0.2.10").now_or_never().expect("judged on its first poll, before anything is sent");
    assert_eq!(judged.unwrap_err(), LinkError::NotPrivate);
}

/// A tablet not linked yet keeps the host key its first Connect saw: another key answering a few minutes later is said,
/// with both fingerprints, and replaces nothing; after the window a new Connect starts afresh.
#[tokio::test]
async fn a_new_connect_to_another_key_is_said_not_taken() {
    let data = tempfile::tempdir().unwrap();
    let links = Links::new(data.path());
    let (first, _) = tablet(host_key(1), "SSH-2.0-dropbear_2025.89", false).await;
    let (other, _) = tablet(host_key(2), "SSH-2.0-dropbear_2025.89", false).await;
    let kept = links.probe(DEVICE, &first).await.unwrap();
    let e = links.probe(DEVICE, &other).await.unwrap_err();
    let (a, b) = (fingerprint(&kept.host_key), host_key(2).public_key().fingerprint(HashAlg::Sha256).to_string());
    assert_eq!(e, LinkError::CandidateChanged { first: a.clone(), now: b.clone() });
    assert!(e.to_string().contains(&a) && e.to_string().contains(&b), "{e}");
    assert_eq!(links.info(DEVICE).unwrap().host_key, kept.host_key, "the first key stays");
    // the same key again is the same tablet
    assert_eq!(links.probe(DEVICE, &first).await.unwrap().host_key, kept.host_key);
    // the window over: a new Connect takes the key that answers
    let record = data.path().join("tablets").join(DEVICE).join("link.json");
    std::fs::File::options().write(true).open(&record).unwrap().set_modified(std::time::SystemTime::now() - super::CANDIDATE_KEPT - Duration::from_secs(1)).unwrap();
    let now = links.probe(DEVICE, &other).await.unwrap();
    assert_eq!(fingerprint(&now.host_key), b);
    // off the home network the fingerprints are not shown
    let hidden = LinkError::CandidateChanged { first: String::new(), now: String::new() }.to_string();
    assert!(!hidden.contains("SHA256") && hidden.contains("nothing was kept"));
}

#[test]
fn the_tries_count_by_the_address_a_name_was_looked_up_to() {
    for _ in 0..5 {
        super::address_tries_left("192.168.1.20".parse().unwrap()).unwrap();
    }
    // the same address in its IPv6 form, as a name could resolve to it
    assert!(super::address_tries_left("::ffff:192.168.1.20".parse().unwrap()).is_err_and(|e| e.to_string().contains("Too many")));
    assert!(super::address_tries_left("192.168.1.20".parse().unwrap()).is_err());
}

/// Before the link writes anything on a Tailscale node as root, the node shows it is a reMarkable.
#[tokio::test]
async fn nothing_is_written_on_a_tailscale_node_that_is_not_a_remarkable() {
    let data = tempfile::tempdir().unwrap();
    let links = Links::new(data.path());
    let (tailscale, state) = tablet(host_key(9), "SSH-2.0-Tailscale", false).await;
    {
        let mut st = state.lock();
        st.none = true;
        st.not_a_tablet = true;
    }
    let e = links.link_tailscale(DEVICE, &tailscale).await.unwrap_err();
    assert!(matches!(&e, LinkError::Refused(w) if w.contains("not a reMarkable")), "{e}");
    let st = state.lock();
    assert_eq!(st.ran.iter().map(|(c, _)| c.as_str()).collect::<Vec<_>>(), [super::NODE_CHECK], "only the read-only look ran");
    assert!(st.keys.is_empty() && st.passwords == 0);
    assert!(links.info(DEVICE).is_none_or(|i| !i.linked && i.host_key.is_empty()));
}

#[test]
fn a_tailscale_node_is_a_remarkable_only_by_its_model_xochitl_and_root_home() {
    assert!(super::remarkable_node("reMarkable Ferrari\nhomecloud-xochitl\n"));
    assert!(super::remarkable_node("reMarkable 2.0\nhomecloud-xochitl\n"));
    assert!(!super::remarkable_node("reMarkable Ferrari\n\n"), "no xochitl or no /home/root");
    assert!(!super::remarkable_node("Raspberry Pi 4 Model B Rev 1.4\nhomecloud-xochitl\n"));
    assert!(!super::remarkable_node("\nhomecloud-xochitl\n"), "no model");
}

#[test]
fn a_carrier_address_is_not_taken_for_a_tailnet_node() {
    let ip = |s: &str| s.parse::<IpAddr>().unwrap();
    let node = ip("100.101.102.103");
    // a server on the tailnet itself: its own tailnet address, on a machine with a Tailscale interface
    assert!(super::tailnet_node("100.101.102.103", node, Some(ip("100.64.0.1")), true));
    // a 100.x address on the server without a Tailscale interface is a carrier's
    assert!(!super::tailnet_node("100.101.102.103", node, Some(ip("100.64.0.1")), false));
    // a server off the tailnet (in a container, say): only a MagicDNS name, which only the tailnet answers
    assert!(!super::tailnet_node("100.101.102.103", node, Some(ip("172.17.0.2")), true));
    assert!(!super::tailnet_node("remarkable", node, Some(ip("172.17.0.2")), true));
    assert!(super::tailnet_node("remarkable.example.ts.net", node, Some(ip("172.17.0.2")), false));
    assert!(super::tailnet_node("REMARKABLE.example.ts.net.", node, None, false));
    assert!(super::magic_name("remarkable.example.ts.net.") && !super::magic_name(".ts.net") && !super::magic_name("remarkable"));
    assert!(super::tailscale_v6(ip("fd7a:115c:a1e0::1234")) && !super::tailscale_v6(ip("fd7a:115c:a1e1::1")) && !super::tailscale_v6(node));
    // never an address outside 100.64.0.0/10
    assert!(!super::tailnet_node("remarkable.example.ts.net", ip("192.0.2.10"), None, true));
    let table = "fd7a115ca1e0000000000000000000a1 05 80 00 80   tailscale0\n00000000000000000000000000000001 01 80 10 80       lo\n";
    assert!(super::tailnet::tailnet_in_if_inet6(table));
    assert!(!super::tailnet::tailnet_in_if_inet6("fd12345600000000000000000000000a 02 40 00 80 eth0\n"));
}

/// The password goes only to the key the owner confirmed: none ticked, or another key's fingerprint, sends nothing.
#[tokio::test]
async fn the_password_goes_only_to_the_key_the_owner_confirmed() {
    let data = tempfile::tempdir().unwrap();
    let links = Links::new(data.path());
    let (address, state) = tablet(host_key(1), "SSH-2.0-dropbear_2025.89", false).await;
    links.probe(DEVICE, &address).await.unwrap();
    let other = host_key(2).public_key().fingerprint(HashAlg::Sha256).to_string();
    for ticked in ["", other.as_str(), "SHA256:CHANGE_ME"] {
        let e = links.link(DEVICE, Secret::new(PASSWORD), ticked).await.unwrap_err();
        assert!(matches!(&e, LinkError::Refused(w) if w.contains("key was not read first")), "{ticked}: {e}");
    }
    assert!(state.lock().passwords == 0 && state.lock().ran.is_empty(), "nothing reached the tablet");
    let shown = fingerprint(&links.info(DEVICE).unwrap().host_key);
    assert!(links.link(DEVICE, Secret::new(PASSWORD), &shown).await.unwrap().linked);
    assert!(!super::key_confirmed(&LinkInfo::default(), &shown), "no key seen yet");
}

#[test]
fn a_backup_brings_at_most_a_quarter_more_than_the_tablet_said_and_what_it_holds() {
    use super::backup::{backup_cap, LARGEST_BACKUP};
    let gib = 1u64 << 30;
    assert_eq!(backup_cap(4 * gib, 20 * gib), Some(5 * gib + (64 << 20)));
    assert_eq!(backup_cap(1024, 8 * gib), Some(1024 + 256 + (64 << 20)));
    // a size said wrong is held to the tablet's storage: what it uses and has free together
    assert_eq!(backup_cap(7 * gib, gib), Some(8 * gib + (64 << 20)), "no more than the tablet holds");
    assert_eq!(backup_cap(0, 8 * gib), Some(8 * gib + (64 << 20)), "no size said: its storage");
    assert_eq!(backup_cap(0, 0), None, "neither said: no backup");
    assert_eq!(backup_cap(u64::MAX / 2, u64::MAX / 2), Some(LARGEST_BACKUP), "never past the ceiling");
    assert_eq!(LARGEST_BACKUP, 64 * gib);
}

/// A backup keeps the server's floor of free disk space: refused before it starts when the disk has no room for what
/// the tablet said with the floor left free, and stopped once the disk is down to the floor while it comes. Nothing
/// of it is left, and the check that it reads back whole writes no second copy.
#[tokio::test]
async fn a_backup_keeps_the_servers_floor_of_free_disk_space() {
    let data = tempfile::tempdir().unwrap();
    let (links, _state, name) = tablet_with_a_backup(data.path()).await;
    let dir = data.path().join("tablets").join(DEVICE).join("backups");
    let floor = crate::storage::disk_floor();
    let only_the_first = |dir: &Path| {
        let mut left: Vec<_> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        left.sort();
        left
    };
    let kept = only_the_first(&dir);
    assert_eq!(kept, [name.clone(), format!("{name}.owner")], "no .check copy beside it");
    // no room before: the tablet said 4 KiB
    *links.fake_free.lock() = vec![floor + 1024];
    links.backup_start(DEVICE, None, ACCOUNT).unwrap();
    let list = job_end(&links, Duration::from_secs(20)).await;
    assert!(list["job"]["error"].as_str().unwrap().contains("no room for a backup"), "{list}");
    // room before, then the disk fills while it comes
    *links.fake_free.lock() = vec![floor + (1 << 30), floor - 1];
    links.backup_start(DEVICE, None, ACCOUNT).unwrap();
    let list = job_end(&links, Duration::from_secs(20)).await;
    assert_eq!(list["job"]["error"], "the server's disk has less than 1024 MB free", "{list}");
    assert_eq!(only_the_first(&dir), kept, "nothing of either is left");
    links.check(DEVICE).await.expect("the tablet is let go");
    // a put back keeps the floor too: its stream is not written without room for it
    *links.fake_free.lock() = vec![floor];
    links.backup_start(DEVICE, Some(name.clone()), ACCOUNT).unwrap();
    let list = job_end(&links, Duration::from_secs(20)).await;
    assert!(list["job"]["error"].as_str().unwrap().contains("no room to send"), "{list}");
    // with room, a backup is kept again
    links.fake_free.lock().clear();
    links.backup_start(DEVICE, None, ACCOUNT).unwrap();
    assert!(super::backup::backup_name(job_end(&links, Duration::from_secs(20)).await["job"]["ended"].as_str().unwrap()));
}

/// A Connect where a tablet answers takes the same fixed wait as one that finds none.
#[tokio::test]
async fn a_connect_that_finds_a_tablet_answers_after_the_same_wait() {
    let data = tempfile::tempdir().unwrap();
    let links = Links::new(data.path());
    let (address, _) = tablet(host_key(1), "SSH-2.0-dropbear_2025.89", false).await;
    let began = std::time::Instant::now();
    links.probe(DEVICE, &address).await.unwrap();
    // never sooner than the fixed wait, as for an address where none answers; a loaded runner may only make it later
    let took = began.elapsed();
    assert!(took >= super::PROBE_WAIT, "{took:?}");
}

/// Off the home network a Connect reaches nothing: no host key is read, kept or shown, a tablet and nothing at all
/// answer alike, and the command's secret pins the key the tablet answers with at its first check.
#[tokio::test]
async fn off_the_home_network_a_connect_reads_nothing_and_the_command_links() {
    super::OFF_HOME.with(|o| o.set(true));
    let data = tempfile::tempdir().unwrap();
    let links = Links::new(data.path());
    let (address, state) = tablet(host_key(1), "SSH-2.0-dropbear_2025.89", false).await;
    let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().to_string();
    let there = links.probe(DEVICE, &address).await.unwrap();
    let nothing = links.probe("other", &closed).await.unwrap();
    for info in [&there, &nothing] {
        assert!(info.host_key.is_empty() && !info.password && info.proof.len() == 64, "{info:?}");
    }
    assert!(state.lock().ran.is_empty() && state.lock().passwords == 0);
    // nothing to confirm, so no password goes
    assert!(matches!(confirm_link(&links, DEVICE, Secret::new(PASSWORD)).await, Err(LinkError::Refused(w)) if w.contains("key was not read first")));
    // the command ran on the tablet: its first answer proves it, and only then its key is pinned
    let key = links.key(DEVICE).unwrap().public_key().clone();
    state.lock().keys.push(key);
    state.lock().proof = Some(links.info(DEVICE).unwrap().proof);
    let linked = links.check(DEVICE).await.unwrap();
    assert!(linked.linked && linked.proven);
    assert_eq!(fingerprint(&links.info(DEVICE).unwrap().host_key), host_key(1).public_key().fingerprint(HashAlg::Sha256).to_string());
    // a linked tablet off the home network: its pinned key moves the address; another key is no tablet, not a changed one
    let (stranger, _) = tablet(host_key(2), "SSH-2.0-dropbear_2025.89", false).await;
    assert_eq!(links.probe(DEVICE, &stranger).await.unwrap_err(), LinkError::NoTablet);
    assert!(links.probe(DEVICE, &address).await.unwrap().linked);
    super::OFF_HOME.with(|o| o.set(false));
}

/// A Check before the tablet proved itself, off the home network: counted, after the same wait as Connect, one answer
/// whatever went wrong; a wrong proof pins nothing and forgets the secret, and then nothing is connected to at all.
#[tokio::test]
async fn off_the_home_network_a_wrong_proof_links_nothing_and_a_check_says_one_thing() {
    super::OFF_HOME.with(|o| o.set(true));
    let data = tempfile::tempdir().unwrap();
    let links = Links::new(data.path());
    // nothing answers yet: the command has not run
    let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().to_string();
    links.probe(DEVICE, &closed).await.unwrap();
    let began = std::time::Instant::now();
    let nothing = links.check(DEVICE).await.unwrap_err();
    assert!(began.elapsed() >= super::PROBE_WAIT, "{:?}", began.elapsed());
    assert_eq!(nothing, LinkError::Refused(super::NOT_PROVEN.into()));
    assert!(!links.info(DEVICE).unwrap().proof.is_empty(), "nothing answered: the command may still run");
    // another SSH server: the same answer, and its identification is not passed on
    let (other, _) = tablet(host_key(3), "SSH-2.0-OpenSSH_9.6 a-host-name", false).await;
    let mut info = links.info(DEVICE).unwrap();
    info.address = other;
    links.save(DEVICE, &info).unwrap();
    let e = links.check(DEVICE).await.unwrap_err();
    assert_eq!(e, nothing);
    assert!(!e.to_string().contains("a-host-name") && !e.to_string().contains("OpenSSH"));
    // a tablet that takes the key but gives back another secret: the same answer, nothing pinned, the secret gone
    let (address, state) = tablet(host_key(1), "SSH-2.0-dropbear_2025.89", false).await;
    let mut info = links.info(DEVICE).unwrap();
    info.address = address.clone();
    links.save(DEVICE, &info).unwrap();
    let key = links.key(DEVICE).unwrap().public_key().clone();
    state.lock().keys.push(key);
    state.lock().proof = Some("0".repeat(64));
    assert_eq!(links.check(DEVICE).await.unwrap_err(), nothing);
    let after = links.info(DEVICE).unwrap();
    assert!(!after.linked && !after.proven && after.host_key.is_empty() && after.proof.is_empty(), "{after:?}");
    // with no secret left, a Check connects to nothing
    let watched = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut info = links.info(DEVICE).unwrap();
    info.address = watched.local_addr().unwrap().to_string();
    links.save(DEVICE, &info).unwrap();
    assert_eq!(links.check(DEVICE).await.unwrap_err(), nothing);
    assert!(tokio::time::timeout(Duration::from_millis(100), watched.accept()).await.is_err(), "no connection was made");
    super::OFF_HOME.with(|o| o.set(false));
}

/// A key a Connect on the home network kept stays through an off-home Connect a few minutes later, with its secret:
/// the proof is then checked against that key.
#[tokio::test]
async fn an_off_home_connect_keeps_the_key_a_home_connect_kept() {
    let data = tempfile::tempdir().unwrap();
    let links = Links::new(data.path());
    let (address, state) = tablet(host_key(1), "SSH-2.0-dropbear_2025.89", false).await;
    let home = links.probe(DEVICE, &address).await.unwrap();
    assert!(!home.host_key.is_empty());
    super::OFF_HOME.with(|o| o.set(true));
    let off = links.probe(DEVICE, &address).await.unwrap();
    super::OFF_HOME.with(|o| o.set(false));
    let kept = links.info(DEVICE).unwrap();
    assert_eq!((kept.host_key.as_str(), kept.proof.as_str()), (home.host_key.as_str(), home.proof.as_str()));
    assert!(!off.password && off.host_key == home.host_key);
    // the command's secret, from the tablet with that key, links it
    let key = links.key(DEVICE).unwrap().public_key().clone();
    state.lock().keys.push(key);
    state.lock().proof = Some(kept.proof);
    assert!(links.check(DEVICE).await.unwrap().linked);
}

/// At start, the link's work files a stopped server left are removed, in every tablet's folder: transfers, a
/// backup's part and check, a put back's stream. Backups, their records and the link itself stay.
#[test]
fn the_links_work_files_are_swept_at_start() {
    let data = tempfile::tempdir().unwrap();
    let links = Links::new(data.path());
    let tablets = data.path().join("tablets");
    let mut work = Vec::new();
    let mut kept = Vec::new();
    for device in [DEVICE, "new-0123456789abcdef"] {
        let backups = tablets.join(device).join("backups");
        std::fs::create_dir_all(&backups).unwrap();
        for n in [".transfer-00aa", ".transfer-11bb"] {
            work.push(tablets.join(device).join(n));
        }
        for n in ["20261201T000000Z.tar.part", "20261201T000000Z.tar.check", "20261130T000000Z.tar.restore"] {
            work.push(backups.join(n));
        }
        kept.extend([tablets.join(device).join("link.json"), backups.join("20261130T000000Z.tar"), backups.join("20261130T000000Z.tar.owner")]);
    }
    for f in work.iter().chain(&kept) {
        std::fs::write(f, b"x").unwrap();
    }
    assert_eq!(links.sweep_transfers(), work.len());
    assert!(work.iter().all(|f| !f.exists()), "every work file is gone");
    assert!(kept.iter().all(|f| f.exists()), "backups, records and links stay");
    assert_eq!(links.sweep_transfers(), 0);
}

/// A tablet with Vellum for the Vellum unit's tests: the interface's unit, the masks and a start counter in files,
/// systemd-run running the whole action's unit apart from the dispatcher (so killing the dispatcher leaves it going),
/// and Vellum's runs in their own unit, which a hang ends at its limit.
struct VellumTablet {
    dir: tempfile::TempDir,
    root: String,
}

impl VellumTablet {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let unix = dir.path().to_string_lossy().replace('\\', "/");
        let root = match unix.split_once(":/") {
            Some((drive, rest)) if drive.len() == 1 => format!("/{}/{rest}", drive.to_lowercase()),
            _ => unix,
        };
        let t = VellumTablet { dir, root };
        for d in ["bin", "run", "proc/123", "proc/sys/kernel/random", "home/root/xovi", "home/root/.vellum/bin", "home/root/.vellum/lib/apk/db", "home/root/.vellum/etc/apk", "home/root/.vellum/state"] {
            std::fs::create_dir_all(t.at(d)).unwrap();
        }
        let r = &t.root;
        std::fs::write(t.at("proc/sys/kernel/random/boot_id"), "boot-1\n").unwrap();
        std::fs::write(t.at("proc/123/maps"), "0000-1000 r-xp 0 00:00 1 /home/root/xovi/xovi.so\n").unwrap();
        std::fs::write(t.at("home/root/.vellum/lib/apk/db/installed"), "P:demo\nV:1.0-r0\n\nP:other\nV:2.0-r0\n").unwrap();
        std::fs::write(t.at("home/root/.vellum/etc/apk/world"), "demo\n").unwrap();
        let guarded = format!("guarded() {{ [ -f \"{r}/masked\" ] && echo ' guarded'; }}");
        t.script(
            "bin/systemctl",
            &format!(
                "{guarded}\necho \"systemctl $*$(guarded)\" >> \"{r}/log\"\ncase \"$1\" in\n\
                 is-failed) exit 1 ;;\n\
                 show) case \"$3\" in NRestarts) cat \"{r}/restarts\" 2>/dev/null || echo 0 ;; ActiveEnterTimestampMonotonic) cat \"{r}/entered\" 2>/dev/null || echo 1 ;; *) echo 0 ;; esac ;;\n\
                 mask) : > \"{r}/masked\" ;;\n unmask) rm -f \"{r}/masked\" ;;\n\
                 is-active) case \"$2 $3\" in *homecloud-vellum*) [ -f \"{r}/vrunning\" ]; exit ;;\n\
                   *homecloud-tailscaled*) if [ -f \"{r}/tsrunning\" ]; then [ \"$2\" = --quiet ] || echo active; exit 0; fi; [ \"$2\" = --quiet ] || echo inactive; exit 3 ;; esac\n\
                   if [ \"$2\" = --quiet ]; then [ ! -f \"{r}/down\" ]; exit; fi\n\
                   if [ -f \"{r}/down\" ]; then echo inactive; exit 3; fi; echo active ;;\n\
                 stop) [ \"$2\" = homecloud-tailscaled ] && rm -f \"{r}/tsrunning\"; [ \"$2\" = xochitl.service ] && : > \"{r}/down\" ;;\n\
                 start) [ \"$2\" = xochitl.service ] && rm -f \"{r}/down\"\n\
                   if [ \"$2\" = homecloud-tailscaled ] && [ -f \"{r}/etc/systemd/system/homecloud-tailscaled.service\" ]; then . \"{r}/home/root/.homecloud/tailscale/flags\"; \"{r}/home/root/.homecloud/tailscale/bin/tailscaled\" --state=\"{r}/home/root/.local/var/lib/tailscale/tailscaled.state\" --socket=/run/tailscale/tailscaled.sock --port=\"$PORT\" $FLAGS; fi ;;\n\
                 esac\nexit 0"
            ),
        );
        // xovi's start loads the mods; a package that breaks them leaves the interface down
        t.script("home/root/xovi/start", &format!("{guarded}\necho \"xovi-start$(guarded)\" >> \"{r}/log\"\n[ -f \"{r}/breaks\" ] || rm -f \"{r}/down\""));
        t.script("bin/pidof", "echo 123");
        // no tailscale of the machine the tests run on: one that is not up
        t.script("bin/tailscale", "exit 1");
        std::fs::create_dir_all(t.at("etc/systemd/system")).unwrap();
        // mount and umount note what they were asked, and fail where asked to
        t.script("bin/mount", &format!("echo \"mount $*\" >> \"{r}/log\"\n[ ! -f \"{r}/mountfails\" ] || exit 1\ncase \"$*\" in *remount,ro*) [ ! -f \"{r}/rofails\" ] ;; -t\\ overlay*) [ ! -f \"{r}/overlayfails\" ] ;; esac"));
        t.script("bin/umount", &format!("echo \"umount $*\" >> \"{r}/log\""));
        // the journal's starts of the interface: one line each, as many as the file journal holds
        t.script("bin/journalctl", &format!("echo \"journalctl $*\" >> \"{r}/log\"\ncat \"{r}/journal\" 2>/dev/null"));
        // systemd-run: the action's unit runs apart and is waited for; a Vellum run whose add hangs is ended at its limit
        t.script(
            "bin/systemd-run",
            &format!(
                "echo \"systemd-run $*\" >> \"{r}/log\"\nunit=\nout=/dev/null\n\
                 while [ $# -gt 0 ]; do case \"$1\" in --unit=*) unit=${{1#--unit=}}; shift ;; -p) case \"$2\" in StandardOutput=append:*) out=${{2#StandardOutput=append:}} ;; esac; shift 2 ;; --setenv=*) export \"${{1#--setenv=}}\"; shift ;; -*) shift ;; *) break ;; esac; done\n\
                 if [ \"$unit\" = homecloud-vellum-run ]; then\n\
                   [ -f \"{r}/hangs\" ] && [ \"$5\" = add ] && {{ echo \"ended at the limit\" >> \"{r}/log\"; exit 1; }}\n\
                   \"$@\" >> \"$out\" 2>&1 </dev/null; exit\nfi\n\
                 : > \"{r}/vrunning\"\n(\"$@\" >> \"$out\" 2>&1 </dev/null; rm -f \"{r}/vrunning\") &\nwait $!"
            ),
        );
        // Vellum: an add puts the names in the world file and may break the mods or crash the interface; a fix mends
        // them, or fails when asked; an add waits while blocked; anything else ends with the code asked for
        t.script(
            "home/root/.vellum/bin/vellum",
            &format!(
                "{guarded}\necho \"vellum $*$(guarded)\" >> \"{r}/log\"\necho \"vellum says $*\"\n\
                 case \"$1\" in\n\
                 add) while [ -f \"{r}/block\" ]; do sleep 0.1; done; shift; for p; do echo \"${{p%%=*}}\" >> \"{r}/home/root/.vellum/etc/apk/world\"; done\n\
                   [ -f \"{r}/breaks-on-add\" ] && {{ : > \"{r}/breaks\"; : > \"{r}/down\"; }}\n\
                   [ -f \"{r}/crash-on-add\" ] && echo 1 > \"{r}/restarts\"\n\
                   [ -f \"{r}/hook-starts\" ] && printf 'Started\\nStarted\\n' >> \"{r}/journal\" ;;\n\
                 fix) [ -f \"{r}/fixfails\" ] && exit 1; rm -f \"{r}/breaks\"; exit 0 ;;\n\
                 del) shift; for p; do grep -vx \"$p\" \"{r}/home/root/.vellum/etc/apk/world\" > \"{r}/w\"; mv \"{r}/w\" \"{r}/home/root/.vellum/etc/apk/world\"; done\n\
                   [ -f \"{r}/breaks-on-add\" ] && {{ : > \"{r}/breaks\"; : > \"{r}/down\"; }} ;;\n\
                 esac\nexit $(cat \"{r}/vcode\" 2>/dev/null || echo 0)"
            ),
        );
        let dispatcher = DISPATCHER
            .replacen("\n", &format!("\nPATH=\"{r}/bin:$PATH\"\n"), 1)
            .replace("/home/root/", &format!("{r}/home/root/"))
            .replace("/run/homecloud-", &format!("{r}/run/homecloud-"))
            .replace("\"/proc/", &format!("\"{r}/proc/"))
            .replace("settle_for=15", "settle_for=1")
            .replace("etc_units=/etc/systemd/system", &format!("etc_units={r}/etc/systemd/system"))
            .replace("tswork=/var/volatile", &format!("tswork={r}/var/volatile"))
            .replace("ts_wait=60", "ts_wait=2")
            .replace("ts_settle=5", "ts_settle=1");
        std::fs::write(t.at("link.sh"), dispatcher).unwrap();
        t
    }

    fn at(&self, p: &str) -> std::path::PathBuf {
        self.dir.path().join(p)
    }

    fn script(&self, name: &str, body: &str) {
        std::fs::write(self.at(name), format!("#!/bin/sh\n{body}\n")).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(self.at(name), std::fs::Permissions::from_mode(0o755)).unwrap();
        }
    }

    fn read(&self, p: &str) -> String {
        std::fs::read_to_string(self.at(p)).unwrap_or_default()
    }

    fn command(&self, action: &str) -> std::process::Command {
        let _ = std::fs::remove_file(self.at("log"));
        let mut c = std::process::Command::new("sh");
        c.arg(format!("{}/link.sh", self.root)).arg("rmfakecloud-link-test").env("SSH_ORIGINAL_COMMAND", action).stdin(std::process::Stdio::null());
        c
    }

    /// The dispatcher's exit status, its output and what the stand-ins noted.
    fn run(&self, action: &str) -> (Option<i32>, String, String) {
        let out = self.command(action).output().unwrap();
        (out.status.code(), String::from_utf8_lossy(&out.stdout).trim().to_string(), self.read("log"))
    }

    /// The last line the dispatcher said for a Vellum action.
    fn said(out: &str) -> &str {
        out.lines().rev().find(|l| l.starts_with("homecloud-link vellum ")).unwrap_or("")
    }

    fn wait_for(&self, what: &str, done: impl Fn() -> bool) {
        let start = std::time::Instant::now();
        while !done() {
            assert!(start.elapsed() < std::time::Duration::from_secs(60), "waited too long for {what}: {}", self.read("log"));
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    }

    /// Starts noted at now.
    fn noted(&self, n: usize) {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
        std::fs::write(self.at("run/homecloud-link.starts"), format!("{now}\n").repeat(n)).unwrap();
    }
}

fn no_sh() -> bool {
    if std::process::Command::new("sh").arg("-c").arg("exit 0").status().map(|s| !s.success()).unwrap_or(true) {
        eprintln!("no sh here: skipped");
        return true;
    }
    false
}

#[test]
fn a_vellum_action_finishes_in_its_unit_when_the_link_drops() {
    if no_sh() {
        return;
    }
    let t = VellumTablet::new();
    // an add that breaks the mods, held in Vellum's run until the link has dropped
    std::fs::write(t.at("breaks-on-add"), "").unwrap();
    std::fs::write(t.at("block"), "").unwrap();
    let mut dispatcher = t.command("vellum-add demo").stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().unwrap();
    t.wait_for("Vellum's add", || t.read("log").contains("vellum add demo"));
    let _ = dispatcher.kill();
    let _ = dispatcher.wait();
    // the unit goes on: it holds the guard and the lock, so no other action runs and the masks stay
    assert!(t.at("masked").exists() && t.at("run/homecloud-link.lock").exists(), "the unit holds the guard and the lock");
    let mut other = t.command("restart");
    let out = other.output().unwrap();
    assert_eq!(out.status.code(), Some(5), "another write action waits for the unit: {}", String::from_utf8_lossy(&out.stderr));
    assert!(t.at("masked").exists(), "and the masks stay the unit's");
    // let Vellum go on: the unit checks, takes back and starts the interface without the dispatcher
    std::fs::remove_file(t.at("block")).unwrap();
    t.wait_for("the unit's end", || !t.at("vrunning").exists());
    let log = t.read("home/root/.homecloud/vellum/homecloud-vellum.log");
    assert!(log.ends_with("homecloud-link vellum vellum-add demo code=7 ui=restored back=taken\n"), "{log}");
    assert_eq!(t.read("home/root/.vellum/etc/apk/world"), "demo\n", "the world as it was");
    assert_eq!(t.read("home/root/.homecloud/vellum/homecloud-before.state").trim(), "restored");
    assert!(!t.at("masked").exists() && !t.at("run/homecloud-link.lock").exists() && !t.at("down").exists(), "the unit let go of all, the interface runs");
    assert_eq!(t.run("vellum-log").1.lines().last(), Some("homecloud-link vellum-log running=no code=7"));
}

#[test]
fn an_add_to_an_interface_running_without_the_mods_is_kept() {
    if no_sh() {
        return;
    }
    let t = VellumTablet::new();
    // a stock interface: xovi's extensions were removed, and the add brings them back with a mod
    std::fs::write(t.at("proc/123/maps"), "0000-1000 r-xp 0 00:00 1 /usr/bin/xochitl\n").unwrap();
    let (code, said, _) = t.run("vellum-add demo");
    assert_eq!(code, Some(0));
    assert!(said.ends_with("homecloud-link vellum vellum-add demo code=0 ui=running back=none"), "kept: the mods load at the next start: {said}");
    assert!(!t.read("log").contains("systemctl stop xochitl.service"), "the interface was not stopped");
    // one whose hook stops the interface, which then does not start with the mods, is still taken back
    std::fs::write(t.at("breaks-on-add"), "").unwrap();
    let (_, said, _) = t.run("vellum-add other");
    assert!(said.ends_with("code=7 ui=restored back=taken"), "{said}");
}

#[test]
fn vellum_installs_with_its_pinned_installer_only_where_it_is_not() {
    if no_sh() {
        return;
    }
    let t = VellumTablet::new();
    let r = t.root.clone();
    // a stand-in for vellum-cli's installer, pinned in place of the real one's sum
    let boot = format!("echo \"bootstrap ran $HOME\" >> \"{r}/log\"\nmkdir -p \"{r}/home/root/.vellum/bin\"\necho installed\n");
    let sum = super::proxy::sha256(boot.as_bytes());
    let pinned = super::clients::VELLUM_BOOTSTRAP_SUM;
    let dispatcher = std::fs::read_to_string(t.at("link.sh")).unwrap();
    assert!(dispatcher.contains(&format!("vboot_sum={pinned}")), "the dispatcher pins the installer the server fetches");
    std::fs::write(t.at("link.sh"), dispatcher.replace(pinned, &sum)).unwrap();
    let install = |input: &str, word: &str| {
        let mut c = t.command(&format!("vellum-install {word}"));
        c.stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped());
        let mut child = c.spawn().unwrap();
        use std::io::Write;
        child.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
        let out = child.wait_with_output().unwrap();
        (out.status.code(), String::from_utf8_lossy(&out.stdout).trim().to_string(), t.read("log"))
    };
    // never over a Vellum that is there, and only the pinned release
    let (code, _, log) = install(&boot, &sum);
    assert_eq!(code, Some(6), "Vellum is there: {log}");
    std::fs::remove_dir_all(t.at("home/root/.vellum")).unwrap();
    let (code, _, log) = install(&boot, &"0".repeat(64));
    assert_eq!((code, log.contains("bootstrap")), (Some(2), false), "another release is refused before anything runs");
    let (code, _, log) = install("echo changed\n", &sum);
    assert_eq!((code, log.contains("systemd-run")), (Some(4), false), "an installer that did not arrive as pinned does not run");
    // the pinned installer runs once in the Vellum unit, with root's home, and is not left on the tablet; what an
    // earlier action kept for a take back, of the Vellum that is gone, goes
    std::fs::create_dir_all(t.at("home/root/.homecloud/vellum")).unwrap();
    for (f, what) in [("state", "failed\n"), ("world", "demo\n"), ("installed", "demo 1.0-r0\n")] {
        std::fs::write(t.at(&format!("home/root/.homecloud/vellum/homecloud-before.{f}")), what).unwrap();
    }
    let (code, said, log) = install(&boot, &sum);
    assert_eq!(code, Some(0), "{said}\n{log}");
    assert!(log.contains("bootstrap ran /home/root") || log.contains("bootstrap ran"), "{log}");
    assert!(log.contains("systemd-run --unit=homecloud-vellum-run"), "in a unit of its own, with its limits: {log}");
    assert_eq!(VellumTablet::said(&said), format!("homecloud-link vellum vellum-install {sum} code=0 ui=running back=none"));
    assert!(said.contains("installed"), "the installer's output is passed on: {said}");
    assert!(!t.at("home/root/.homecloud/vellum/vellum-bootstrap.sh").exists(), "the installer is not kept");
    assert!(t.at("home/root/.vellum/bin").exists());
    assert!(["state", "world", "installed"].iter().all(|f| !t.at(&format!("home/root/.homecloud/vellum/homecloud-before.{f}")).exists()), "the kept take back is gone");
}

#[test]
fn a_vellum_action_cut_off_is_taken_back_by_the_next_one_first() {
    if no_sh() {
        return;
    }
    let t = VellumTablet::new();
    // a power cut in an earlier action: its kept copy says what it had, and the world has something since
    std::fs::write(t.at("home/root/.vellum/state/homecloud-before.world"), "demo\n").unwrap();
    std::fs::write(t.at("home/root/.vellum/state/homecloud-before.installed"), "demo 1.0-r0\nother 2.0-r0\n").unwrap();
    std::fs::write(t.at("home/root/.vellum/state/homecloud-before.state"), "kept\n").unwrap();
    std::fs::write(t.at("home/root/.vellum/etc/apk/world"), "demo\nhalf-added\n").unwrap();
    let (code, said, log) = t.run("vellum-add other");
    assert_eq!(code, Some(0), "{said}");
    assert!(said.contains("an earlier Vellum action did not finish; it is taken back first"), "{said}");
    let (fix, update) = (log.find("vellum fix").unwrap(), log.find("vellum update").unwrap());
    assert!(fix < update, "taken back before the new action runs: {log}");
    assert_eq!(VellumTablet::said(&said), "homecloud-link vellum vellum-add other code=0 ui=running back=earlier");
    assert_eq!(t.read("home/root/.vellum/etc/apk/world"), "demo\nother\n", "the earlier action's change gone, the new one there");
    assert_eq!(t.read("home/root/.homecloud/vellum/homecloud-before.state").trim(), "ended");
    assert_eq!(t.read("home/root/.homecloud/vellum/homecloud-before.world"), "demo\n", "the kept copy is the new action's");
    assert!(!t.at("home/root/.vellum/state/homecloud-before.state").exists(), "a dispatcher before 78's kept copy moves out of Vellum's folder");
}

#[test]
fn a_failed_take_back_is_said_and_stops_the_next_action() {
    if no_sh() {
        return;
    }
    let t = VellumTablet::new();
    // another version installed than planned: taken back, and the fix fails
    std::fs::write(t.at("fixfails"), "").unwrap();
    let (code, said, _) = t.run("vellum-add demo 9.9-r0");
    assert_eq!(code, Some(0));
    assert_eq!(VellumTablet::said(&said), "homecloud-link vellum vellum-add demo code=7 ui=restored back=failed", "never back as if all were well");
    assert_eq!(t.read("home/root/.homecloud/vellum/homecloud-before.state").trim(), "failed");
    // the next action tries the take back first, and runs nothing while it fails
    let (_, said, log) = t.run("vellum-add other");
    assert_eq!(VellumTablet::said(&said), "homecloud-link vellum vellum-add other code=4 ui=running back=failed", "an interface that runs is left as it is");
    assert!(!log.contains("vellum update") && !log.contains("vellum add other"), "{log}");
    // once it can, the earlier action is taken back and the new one runs
    std::fs::remove_file(t.at("fixfails")).unwrap();
    let (_, said, log) = t.run("vellum-add other");
    assert_eq!(VellumTablet::said(&said), "homecloud-link vellum vellum-add other code=0 ui=running back=earlier");
    assert!(log.contains("vellum add other"), "{log}");
    // a del is taken back too, and the server reads what happened
    std::fs::write(t.at("vcode"), "1").unwrap();
    let (_, said, log) = t.run("vellum-del other");
    assert_eq!(VellumTablet::said(&said), "homecloud-link vellum vellum-del other code=1 ui=restored back=taken");
    assert!(log.contains("vellum fix"), "{log}");
    // an uninstall that fails keeps what was kept
    std::fs::write(t.at("vcode"), "1").unwrap();
    let (_, gone, _) = t.run("vellum-uninstall keep");
    assert!(VellumTablet::said(&gone).contains("code=1"), "{gone}");
    assert!(t.at("home/root/.homecloud/vellum/homecloud-before.world").exists(), "the kept copy stays");
    std::fs::write(t.at("vcode"), "0").unwrap();
    let out = Output { code: Some(0), data: Vec::new(), stdout: said, stderr: String::new() };
    assert_eq!(crate::mods::tablet::outcome(&out).unwrap().2, "taken");
}

#[test]
fn a_hung_vellum_run_ends_at_its_limit_and_is_taken_back() {
    if no_sh() {
        return;
    }
    let t = VellumTablet::new();
    std::fs::write(t.at("hangs"), "").unwrap();
    let (code, said, log) = t.run("vellum-add demo");
    assert_eq!(code, Some(0), "{said}");
    assert!(said.contains("vellum add was ended at its time or memory limit"), "{said}");
    assert_eq!(VellumTablet::said(&said), "homecloud-link vellum vellum-add demo code=1 ui=restored back=taken");
    // the whole action's unit and each Vellum run have their limits
    assert!(log.contains("systemd-run --unit=homecloud-vellum --collect --wait --quiet -p StandardInput=null") && log.contains("-p RuntimeMaxSec=7200"), "{log}");
    assert!(log.contains("--unit=homecloud-vellum-run") && log.contains("-p RuntimeMaxSec=600 -p MemoryMax=256M"), "{log}");
    assert!(log.contains("systemctl stop homecloud-vellum-run.service"), "Vellum's run is stopped before the unit lets go: {log}");
    // and nothing is left that holds a later action back
    std::fs::remove_file(t.at("hangs")).unwrap();
    let (code, said, _) = t.run("vellum-add demo");
    assert_eq!((code, VellumTablet::said(&said)), (Some(0), "homecloud-link vellum vellum-add demo code=0 ui=running back=none"));
}

#[test]
fn several_packages_go_in_one_vellum_del_and_a_refusal_says_when_it_clears() {
    if no_sh() {
        return;
    }
    let t = VellumTablet::new();
    std::fs::write(t.at("home/root/.vellum/etc/apk/world"), "demo\nother\nthird\n").unwrap();
    // several names, one action: one del of them all, and the names joined in the last line
    let (code, said, log) = t.run("vellum-del demo,other");
    assert_eq!(code, Some(0), "{said}");
    assert_eq!(VellumTablet::said(&said), "homecloud-link vellum vellum-del demo,other code=0 ui=running back=none", "{said}");
    let runs: Vec<&str> = log.lines().filter(|l| l.starts_with("vellum del ")).collect();
    assert_eq!(runs, ["vellum del demo other guarded"], "{log}");
    assert_eq!(t.read("home/root/.vellum/etc/apk/world"), "third\n");
    // the interface does not settle after it: all of them are taken back together
    std::fs::write(t.at("home/root/.vellum/etc/apk/world"), "demo\nother\nthird\n").unwrap();
    std::fs::write(t.at("breaks-on-add"), "").unwrap();
    let (_, said, _) = t.run("vellum-del demo,other");
    assert_eq!(VellumTablet::said(&said), "homecloud-link vellum vellum-del demo,other code=7 ui=restored back=taken", "{said}");
    assert_eq!(t.read("home/root/.vellum/etc/apk/world"), "demo\nother\nthird\n");
    std::fs::remove_file(t.at("breaks-on-add")).unwrap();
    // the names' form, before the lock: none empty, at most 16, none all, commas for vellum-del only
    let seventeen = (0..17).map(|i| format!("p{i}")).collect::<Vec<_>>().join(",");
    let long = "x".repeat(65);
    for wrong in ["vellum-del ,demo", "vellum-del demo,", "vellum-del demo,,other", "vellum-del demo,all", "vellum-del demo,-r", "vellum-del demo,--force", "vellum-del demo,.x", "vellum-del demo,+x", "vellum-del demo,_x", &format!("vellum-del {seventeen}"), &format!("vellum-del demo,{long}"), "vellum-del demo 1.0", "vellum-add demo,other", "vellum-upgrade a,b"] {
        let out = t.command(wrong).output().unwrap();
        assert_eq!(out.status.code(), Some(2), "{wrong}: {}", String::from_utf8_lossy(&out.stderr));
    }
    let sixteen = (0..16).map(|i| format!("p{i}")).collect::<Vec<_>>().join(",");
    assert_eq!(t.run(&format!("vellum-del {sixteen}")).0, Some(0));
    // refused by the start guard: the starts line says how many and when a Vellum action is let through again, the
    // later of the notes and the journal
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    std::fs::write(t.at("run/homecloud-link.starts"), format!("{}\n{}\n", now - 500, now - 100)).unwrap();
    std::fs::write(t.at("journal"), format!("{}.25 host systemd[1]: Started\n{}.5 host systemd[1]: Started\n", now - 400, now - 300)).unwrap();
    let out = t.command("vellum-del demo,other").output().unwrap();
    assert_eq!(out.status.code(), Some(4));
    let line = String::from_utf8_lossy(&out.stdout).lines().find(|l| l.starts_with("homecloud-link starts ")).unwrap_or("").to_string();
    let clear: u64 = line.strip_prefix("homecloud-link starts count=2 clear-in=").unwrap_or_else(|| panic!("{line}")).parse().unwrap();
    // a loaded machine may take some seconds between this test's clock and the dispatcher's
    assert!((170..=200).contains(&clear), "the journal's second newest leaves the window in 200 s: {line}");
    // the same line in vellum-state, which only reads; 0 when fewer than 2 starts are in the window
    let state = t.command("vellum-state").output().unwrap();
    assert!(String::from_utf8_lossy(&state.stdout).lines().any(|l| l.starts_with("homecloud-link starts count=2 clear-in=")), "{}", String::from_utf8_lossy(&state.stdout));
    std::fs::remove_file(t.at("journal")).unwrap();
    t.noted(1);
    let state = t.command("vellum-state").output().unwrap();
    assert!(String::from_utf8_lossy(&state.stdout).lines().any(|l| l == "homecloud-link starts count=1 clear-in=0"), "{}", String::from_utf8_lossy(&state.stdout));
}

#[test]
fn a_vellum_action_keeps_one_start_of_the_interface_for_a_crash_restart() {
    if no_sh() {
        return;
    }
    let t = VellumTablet::new();
    // three starts in the journal, none noted: refused, and nothing runs
    std::fs::write(t.at("journal"), "Started\nStarted\nStarted\n").unwrap();
    let out = t.command("vellum-add demo").output().unwrap();
    assert_eq!(out.status.code(), Some(4), "{}", String::from_utf8_lossy(&out.stderr));
    assert!(t.read("log").contains("MESSAGE_ID=39f53479d3a045ac8e11786248231fbf UNIT=xochitl.service --since=-600s") && !t.read("log").contains("systemd-run"));
    std::fs::remove_file(t.at("journal")).unwrap();
    // two starts noted: an action that may need two more is refused, and runs nothing
    t.noted(2);
    let out = t.command("vellum-add demo").output().unwrap();
    assert_eq!(out.status.code(), Some(4));
    assert!(String::from_utf8_lossy(&out.stderr).contains("started 2 times in the last 10 minutes"));
    assert!(!t.read("log").contains("systemd-run"));
    // one noted; the add crashes the interface once (systemd restarts it: a second) and breaks the mods: the start
    // after Vellum is the third, and the start after the take back would be the fourth, kept for a crash restart
    t.noted(1);
    std::fs::write(t.at("crash-on-add"), "").unwrap();
    std::fs::write(t.at("breaks-on-add"), "").unwrap();
    let (code, said, log) = t.run("vellum-add demo");
    assert_eq!(code, Some(0), "{said}");
    assert_eq!(VellumTablet::said(&said), "homecloud-link vellum vellum-add demo code=7 ui=held back=taken", "{said}");
    assert!(said.contains("it is not started again now"), "{said}");
    assert_eq!(t.read("run/homecloud-link.starts").lines().count(), 3);
    assert!(!log.contains("reset-failed"), "the start counter is not reset while the interface is held: {log}");
    assert!(!t.at("masked").exists(), "the guard is lifted at the end");
    // the journal is read again before each start: two starts a hook made during the add, which the unit did not
    // see, hold the next start back
    t.noted(0);
    std::fs::write(t.at("journal"), "Started\n").unwrap();
    std::fs::write(t.at("hook-starts"), "").unwrap();
    std::fs::remove_file(t.at("crash-on-add")).unwrap();
    std::fs::write(t.at("restarts"), "0").unwrap();
    std::fs::write(t.at("down"), "").unwrap();
    let (_, said, log) = t.run("vellum-add demo");
    assert_eq!(VellumTablet::said(&said), "homecloud-link vellum vellum-add demo code=7 ui=held back=taken", "{said}");
    assert!(said.contains("started 3 times in the last 10 minutes") && log.matches("MESSAGE_ID=").count() >= 3, "{said}\n{log}");
}

/// A tablet that has rmfakecloud-proxy-rs and is not linked yet: linked from scratch, Pair keeps the Rust proxy and
/// only points it at this server (the patches, the code, its own install, a restart within the start limit); the Go
/// installer is never written or run. A build the dispatcher does not pin is refused with one sentence, untouched.
#[tokio::test]
async fn pair_keeps_a_pinned_rust_proxy_and_points_it_at_this_server() {
    let data = tempfile::tempdir().unwrap();
    let links = Links::new(data.path());
    let (address, state) = tablet(host_key(1), "SSH-2.0-dropbear_2025.89", false).await;
    state.lock().proxyrs = "1.0.0";
    let id = links.create("admin").unwrap();
    links.probe(&id, &address).await.unwrap();
    assert!(confirm_link(&links, &id, Secret::new(PASSWORD)).await.unwrap().linked);
    let input = Input { code: "abcdefgh".into(), upstream: "http://192.0.2.10:3000".into(), cloud_url: "https://cloud.example.com".into(), uid: "admin".into(), ..Input::default() };

    // a build this server does not know: one sentence, and nothing of the proxy is touched
    state.lock().proxyrs_unknown = true;
    let err = links.run(&id, Action::Pair, &input).await.unwrap_err();
    assert_eq!(err, LinkError::Refused(super::UNKNOWN_RUST_PROXY.into()));
    assert!(state.lock().proxy.is_empty() && !state.lock().installer_written);
    state.lock().proxyrs_unknown = false;
    // an install that fails midway, taken back on the tablet: one sentence, and nothing taken as pointed
    state.lock().proxyrs_fails = true;
    let err = links.run(&id, Action::Pair, &input).await.unwrap_err();
    assert_eq!(err.to_string(), "The cloud proxy could not point at this server, so its settings before were put back: try again.");
    state.lock().proxyrs_fails = false;

    // the pinned build: kept, pointed at this server; its install changed nothing it restarts for, so Pair restarts
    // once for the patches
    let result = links.run(&id, Action::Pair, &input).await.unwrap();
    assert_eq!((result["installer"].as_bool(), result["mods"].as_bool()), (Some(false), Some(true)), "{result}");
    {
        let st = state.lock();
        assert!(!st.installer_written, "the Go installer is never written over the Rust proxy");
        assert_eq!((st.proxy.as_str(), st.restarted, st.code.as_str()), ("http://192.0.2.10:3000", 1, "abcdefgh"));
    }
    // Reapply points it again; an install that restarted the interface itself is not restarted twice
    state.lock().proxyrs_restarts = true;
    let result = links.run(&id, Action::Reapply, &input).await.unwrap();
    assert_eq!(result["proxy"], true);
    assert_eq!(state.lock().restarted, 2);
}


/// The Rust proxy's install fails midway: the dispatcher takes its settings back by the tool's own install with the
/// address it passed on to before, says so, and keeps the interface running; an install that works is said as it is.
#[test]
fn a_rust_proxy_install_that_fails_midway_is_taken_back() {
    let tablet = FakeTablet::new();
    let root = tablet.root.clone();
    let at = |p: &str| tablet.dir.path().join(p);
    let exec = |p: &str, body: &str| {
        std::fs::write(at(p), body).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(at(p), std::fs::Permissions::from_mode(0o755)).unwrap();
        }
    };
    // an interface that runs and has not restarted by itself
    exec("bin/systemctl", &format!("#!/bin/sh\necho \"systemctl $*\" >> \"{root}/tools.log\"\ncase \"$1\" in is-failed) exit 1 ;; show) echo 0 ;; esac\nexit 0\n"));
    // the stand-in counts as the pinned build: sha256sum, first on the path, says the pinned sum for it
    exec("bin/sha256sum", &format!("#!/bin/sh\ncase $1 in *rmfakecloud-proxy) echo \"{} $1\" ;; *) exec /usr/bin/env -i PATH=/usr/bin:/bin sha256sum \"$@\" ;; esac\n", super::rstools::PROXY.builds[0].1));
    // the proxy: its settings change first, then an install to the new address fails; to any other it works
    let yml = format!("{root}/home/root/rmfakecloud/proxy.yml");
    exec(
        "home/root/rmfakecloud/rmfakecloud-proxy",
        &format!(
            "#!/bin/sh\necho \"$*\" >> \"{root}/calls\"\n[ \"$1\" = install ] || exit 1\nprintf 'upstream: \"%s\"\\n' \"$2\" > \"{yml}\"\n[ \"$2\" = https://new.example.com ] && {{ echo 'writing /etc/hosts failed'; exit 1; }}\necho \"rmfakecloud-proxy installed upstream=$2 restart=no\"\n"
        ),
    );
    std::fs::write(at("home/root/rmfakecloud/proxy.yml"), "addr: \":443\"\nupstream: \"https://cloud.example.com\"\n").unwrap();
    let (code, said, _) = tablet.run("rmfakecloud-link-test", "rs-proxy install https://new.example.com");
    let calls = std::fs::read_to_string(at("calls")).unwrap_or_default();
    assert_eq!(code, Some(4), "{said} {calls}");
    assert_eq!(calls, "install https://new.example.com\ninstall https://cloud.example.com\n", "taken back by its own install");
    assert!(std::fs::read_to_string(at("home/root/rmfakecloud/proxy.yml")).unwrap().contains("https://cloud.example.com"));
    // an install that works is not taken back
    std::fs::remove_file(at("calls")).unwrap();
    let (code, said, _) = tablet.run("rmfakecloud-link-test", "rs-proxy install https://other.example.com");
    assert_eq!(code, Some(0), "{said}");
    assert!(said.starts_with("homecloud-link rs-proxy rmfakecloud-proxy installed upstream=https://other.example.com restart=no"), "{said}");
    assert_eq!(std::fs::read_to_string(at("calls")).unwrap(), "install https://other.example.com\n");
}

/// The first switch from the Go proxy: its folder is kept aside; a Rust proxy that fails midway, or is installed but
/// does not run or answer, is replaced by the Go proxy again (its folder back, its own installer run with the address), and
/// the page is told; when even that fails, the folder stays kept and the page says so. A switch that runs is kept.
#[test]
fn a_first_switch_from_the_go_proxy_puts_the_go_proxy_back_when_the_rust_one_does_not_run() {
    if std::process::Command::new("sh").arg("-c").arg("exit 0").status().map(|s| !s.success()).unwrap_or(true) {
        eprintln!("no sh here: skipped");
        return;
    }
    let tablet = FakeTablet::new();
    let root = tablet.root.clone();
    let at = |p: &str| tablet.dir.path().join(p);
    let exec = |p: &str, body: &str| {
        std::fs::create_dir_all(at(p).parent().unwrap()).unwrap();
        std::fs::write(at(p), body).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(at(p), std::fs::Permissions::from_mode(0o755)).unwrap();
        }
    };
    exec("bin/systemctl", &format!("#!/bin/sh\necho \"systemctl $*\" >> \"{root}/tools.log\"\ncase \"$1\" in is-failed) exit 1 ;; show) echo 0 ;; esac\nexit 0\n"));
    exec("bin/sleep", "#!/bin/sh\nexit 0\n");
    // the TLS probe: the proxy answers with a trusted certificate unless the file `silent` is there
    exec("bin/openssl", &format!("#!/bin/sh\ncat >/dev/null\n[ -f \"{root}/silent\" ] || echo 'Verify return code: 0 (ok)'\n"));
    exec(
        "bin/sha256sum",
        &format!("#!/bin/sh\nif grep -q PINNED \"$1\" 2>/dev/null; then echo \"{} $1\"; exit 0; fi\nexec /usr/bin/env -i PATH=/usr/bin:/bin sha256sum \"$@\"\n", super::rstools::PROXY.builds[0].1),
    );
    let dir = format!("{root}/home/root/rmfakecloud");
    // the Go proxy as its installer left it, the installer kept beside it
    let go = || {
        let _ = std::fs::remove_dir_all(at("home/root/rmfakecloud"));
        exec("home/root/rmfakecloud/install.sh", &format!("#!/bin/sh\necho \"go $*\" >> \"{root}/calls\"\n[ ! -f \"{root}/gofails\" ]\n"));
        std::fs::write(at("home/root/rmfakecloud/rmfakecloud-proxy"), "the Go proxy").unwrap();
        std::fs::write(at("home/root/rmfakecloud/ca.key"), "the Go proxy's key").unwrap();
        // the Rust build the server sent: its install copies itself over the Go program, writes proxy.yml and takes
        // the Go key away before anything can fail; its status line is what the file `status` says
        exec(
            "home/root/.homecloud/rs/rmfakecloud-proxy",
            &format!(
                "#!/bin/sh\n# PINNED\ncase $1 in\n  install) echo \"rust $*\" >> \"{root}/calls\"; cp \"$0\" \"{dir}/rmfakecloud-proxy\"; chmod 755 \"{dir}/rmfakecloud-proxy\"; printf 'upstream: \"%s\"\\n' \"$2\" > \"{dir}/proxy.yml\"; rm -f \"{dir}/ca.key\"\n    [ -f \"{root}/rustfails\" ] && {{ echo 'writing /etc/hosts failed'; exit 1; }}\n    echo 'rmfakecloud-proxy installed restart=done' ;;\n  status) cat \"{root}/status\" ;;\nesac\n"
            ),
        );
        let _ = std::fs::remove_file(at("calls"));
    };
    let running = "rmfakecloud-proxy status version=1.0.0 installed=yes config=yes system=yes certs=ok active=yes repair=no\n";
    let stopped = "rmfakecloud-proxy status version=1.0.0 installed=yes config=yes system=yes certs=ok active=no repair=no\n";
    let is_go = || std::fs::read_to_string(at("home/root/rmfakecloud/rmfakecloud-proxy")).unwrap() == "the Go proxy" && at("home/root/rmfakecloud/ca.key").exists() && !at("home/root/rmfakecloud/proxy.yml").exists();

    // the Rust install fails midway: the Go proxy is back, by its own installer with the address
    go();
    std::fs::write(at("status"), running).unwrap();
    std::fs::write(at("rustfails"), "").unwrap();
    let (code, said) = tablet.run_err("rmfakecloud-link-test", "rs-proxy install https://cloud.example.com");
    let calls = std::fs::read_to_string(at("calls")).unwrap();
    assert_eq!(code, Some(4), "{said}");
    assert!(said.contains("the Go proxy was put back"), "{said}");
    assert_eq!(calls, "rust install https://cloud.example.com\ngo install https://cloud.example.com\n");
    assert!(is_go(), "the Go proxy's folder as it was");
    assert!(!at("home/root/.homecloud/rs/go-proxy").exists(), "nothing kept once it is back");
    std::fs::remove_file(at("rustfails")).unwrap();

    // installed, but its service does not run: put back the same way
    go();
    std::fs::write(at("status"), stopped).unwrap();
    let (code, said) = tablet.run_err("rmfakecloud-link-test", "rs-proxy install https://cloud.example.com");
    assert_eq!(code, Some(4), "{said}");
    assert!(said.contains("does not answer") && said.contains("the Go proxy was put back"), "{said}");
    assert!(is_go());
    // its service runs, but nothing answers on 127.0.0.1:443: put back the same way
    go();
    std::fs::write(at("status"), running).unwrap();
    std::fs::write(at("silent"), "").unwrap();
    let (code, said) = tablet.run_err("rmfakecloud-link-test", "rs-proxy install https://cloud.example.com");
    assert!(code == Some(4) && said.contains("the Go proxy was put back"), "{code:?} {said}");
    assert!(is_go());
    std::fs::remove_file(at("silent")).unwrap();

    // the Go installer fails too: the page is told, and the Go proxy's folder stays kept for a hand to put back
    go();
    std::fs::write(at("status"), stopped).unwrap();
    std::fs::write(at("gofails"), "").unwrap();
    let (code, said) = tablet.run_err("rmfakecloud-link-test", "rs-proxy install https://cloud.example.com");
    assert_eq!(code, Some(4), "{said}");
    assert!(said.contains("the Go proxy could not be put back"), "{said}");
    assert_eq!(std::fs::read_to_string(at("home/root/.homecloud/rs/go-proxy/rmfakecloud-proxy")).unwrap(), "the Go proxy");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(at("home/root/.homecloud/rs/go-proxy")).unwrap().permissions().mode() & 0o777, 0o700, "the kept copy, its key with it, is root's alone");
    }
    std::fs::remove_file(at("gofails")).unwrap();

    // a switch whose service runs is kept: nothing of the Go proxy is kept aside any more
    go();
    std::fs::write(at("status"), running).unwrap();
    let (code, said, _) = tablet.run("rmfakecloud-link-test", "rs-proxy install https://cloud.example.com");
    assert_eq!(code, Some(0), "{said}");
    assert!(said.starts_with("homecloud-link rs-proxy rmfakecloud-proxy installed restart=done"), "{said}");
    assert_eq!(std::fs::read_to_string(at("calls")).unwrap(), "rust install https://cloud.example.com\n");
    assert!(at("home/root/rmfakecloud/proxy.yml").exists() && !at("home/root/.homecloud/rs/go-proxy").exists());

    // a copy an earlier run left (a put back that failed, a run cut off) goes with the next good install over the
    // Rust proxy in place, the Go proxy's key with it
    std::fs::create_dir_all(at("home/root/.homecloud/rs/go-proxy")).unwrap();
    std::fs::write(at("home/root/.homecloud/rs/go-proxy/ca.key"), "the Go proxy's key").unwrap();
    let (code, said, _) = tablet.run("rmfakecloud-link-test", "rs-proxy install https://cloud.example.com");
    assert_eq!(code, Some(0), "{said}");
    assert!(!at("home/root/.homecloud/rs/go-proxy").exists(), "the leftover copy is gone");
}

/// A stand-in for the tailnet's resolver: it answers one PTR query with `name`, with "no such name" for None, or not at
/// all when `silent`; it says the name it was asked.
async fn resolver(name: Option<&'static str>, silent: bool) -> (std::net::SocketAddr, tokio::task::JoinHandle<String>) {
    let socket = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let at = socket.local_addr().unwrap();
    let task = tokio::spawn(async move {
        let mut buf = [0u8; 512];
        let (n, from) = socket.recv_from(&mut buf).await.unwrap();
        let q = &buf[..n];
        let mut at = 12;
        let mut asked = Vec::new();
        while q[at] != 0 {
            let l = q[at] as usize;
            asked.push(String::from_utf8_lossy(&q[at + 1..at + 1 + l]).into_owned());
            at += 1 + l;
        }
        let question = &q[12..at + 5];
        if !silent {
            let mut r = vec![q[0], q[1], 0x81, if name.is_some() { 0x80 } else { 0x83 }, 0, 1, 0, u8::from(name.is_some()), 0, 0, 0, 0];
            r.extend_from_slice(question);
            if let Some(name) = name {
                let mut data = Vec::new();
                for label in name.split('.') {
                    data.push(label.len() as u8);
                    data.extend_from_slice(label.as_bytes());
                }
                data.push(0);
                r.extend_from_slice(&[0xc0, 12, 0, 12, 0, 1, 0, 0, 0, 60, 0, data.len() as u8]);
                r.extend_from_slice(&data);
            }
            socket.send_to(&r, from).await.unwrap();
        }
        asked.join(".")
    });
    (at, task)
}

/// A typed 100.x address is a tailnet node's when the tailnet's resolver names it with a MagicDNS name; another name, no
/// name, or no answer is not enough, and the page then asks for the name.
#[tokio::test]
async fn a_tailscale_address_is_taken_when_the_tailnet_resolver_names_it() {
    let node: IpAddr = "100.101.102.103".parse().unwrap();
    let (at, asked) = resolver(Some("remarkable.example.ts.net"), false).await;
    assert_eq!(super::tailnet::reverse_name(node, at).await.as_deref(), Some("remarkable.example.ts.net"));
    assert_eq!(asked.await.unwrap(), "103.102.101.100.in-addr.arpa");
    let (at, _) = resolver(Some("remarkable.example.ts.net"), false).await;
    assert!(super::address_taken("100.101.102.103", node, at).await);
    for (name, silent) in [(Some("host.example.com"), false), (None, false), (None, true)] {
        let (at, _) = resolver(name, silent).await;
        assert!(!super::address_taken("100.101.102.103", node, at).await, "{name:?} {silent}");
    }
    // a short name any DNS turned into a 100.x address: taken only when the tailnet's resolver names the address
    let (at, _) = resolver(Some("remarkable.example.ts.net"), false).await;
    assert!(super::address_taken("remarkable", node, at).await);
    let (at, _) = resolver(None, false).await;
    assert!(!super::address_taken("remarkable", node, at).await, "a carrier's DNS");
    // a full MagicDNS name typed needs no resolver
    let (at, _) = resolver(None, true).await;
    assert!(super::address_taken("remarkable.example.ts.net", node, at).await);
    // never an address outside 100.64.0.0/10, whatever the resolver says
    let (at, _) = resolver(Some("remarkable.example.ts.net"), false).await;
    assert!(!super::address_taken("192.0.2.10", "192.0.2.10".parse().unwrap(), at).await);
    assert_eq!(super::TYPE_THE_NAME, "Type the tablet's Tailscale name instead.");
    // an answer to another query, or a name with a bad label, is no answer
    assert_eq!(super::tailnet::ptr_answer(&[0, 1, 0x81, 0x80, 0, 0, 0, 0, 0, 0, 0, 0], 2), None);
}

/// Every refusal of the link flow is one sentence, and none names the command it no longer offers.
#[test]
fn link_refusals_are_one_sentence_without_the_command() {
    let all = [
        LinkError::BadAddress("x y".into()), LinkError::NotPrivate, LinkError::Tailscale, LinkError::Unreachable,
        LinkError::NotDropbear("OpenSSH".into()), LinkError::NoTablet, LinkError::PasswordRefused, LinkError::NotHome("this address is not on your home network".into()),
        LinkError::CandidateChanged { first: String::new(), now: String::new() }, LinkError::Refused(super::NOT_PROVEN.into()),
        LinkError::Refused(super::PASSWORD_NOT_HERE.into()), LinkError::Refused(super::not_resolved("remarkable")), LinkError::Refused(super::TAILSCALE_NOT_ALLOWED.into()),
        LinkError::Refused(super::TYPE_THE_NAME.into()), LinkError::Refused(super::NOT_TAILSCALE.into()),
    ];
    for e in all {
        let said = e.to_string();
        assert!(!said.to_lowercase().contains("command") && !said.starts_with("refused"), "{said}");
        // one sentence, or the two short ones of a wrong password
        assert!(said.starts_with(char::is_uppercase) && said.ends_with('.') && (said.matches(". ").count() == 0 || said == "Wrong password. Try again."), "one sentence: {said}");
    }
}

#[test]
fn a_restart_into_the_other_slot_waits_for_the_owner_even_on_the_same_software() {
    let installed: std::collections::BTreeMap<String, String> =
        [("homecloud", homecloud_sum()), ("pairing", pairing_sum()), ("installer", proxy::INSTALLERS[0].1.to_string())].into_iter().map(|(k, v)| (k.to_string(), v)).collect();
    let mut i = LinkInfo { linked: true, version: "3.22.0.64".into(), dispatcher: CURRENT_DISPATCHER, installed, ..LinkInfo::default() };
    // the first slot read and the same slot again change nothing
    super::slot_changed(&mut i, "3");
    super::slot_changed(&mut i, "3");
    assert!(redo_left(&i).is_empty() && i.slot == "3");
    // the other slot, the same software: both wait, from the slot it left
    super::slot_changed(&mut i, "2");
    assert_eq!((i.slot_from.as_str(), i.slot.as_str(), redo_left(&i)), ("3", "2", vec!["patches", "proxy"]));
    let said = super::api::software_changed_json(&i);
    assert_eq!((said["from"].as_str(), said["to"].as_str(), said["slot"].as_u64(), said["slotFrom"].as_u64()), (Some("3.22.0.64"), Some("3.22.0.64"), Some(2), Some(3)));
    // back into the slot it came from: nothing waits
    super::slot_changed(&mut i, "3");
    assert!(redo_left(&i).is_empty() && i.slot_from.is_empty());
}

#[tokio::test]
async fn check_reads_the_slot_and_a_restart_the_server_ran_offers_reconnect_at_once() {
    let data = tempfile::tempdir().unwrap();
    let links = Links::new(data.path());
    let (address, _) = tablet_with(host_key(3), "SSH-2.0-dropbear_2025.89", false, DISPATCHER_VERSION).await;
    links.probe(DEVICE, &address).await.unwrap();
    confirm_link(&links, DEVICE, Secret::new(PASSWORD)).await.unwrap();
    assert_eq!(links.check(DEVICE).await.unwrap().slot, "3", "the fake tablet runs from slot 3");
    links.note_slot(DEVICE, 2);
    let info = links.info(DEVICE).unwrap();
    assert_eq!((info.slot.as_str(), info.slot_from.as_str()), ("2", "3"));
}

#[test]
fn a_changed_software_waits_for_the_owner_until_the_patches_and_proxy_are_set_up_again() {
    let installed = |proxy: (&str, &str)| -> std::collections::BTreeMap<String, String> {
        [("homecloud", homecloud_sum()), ("pairing", pairing_sum()), (proxy.0, proxy.1.to_string())].into_iter().map(|(k, v)| (k.to_string(), v)).collect()
    };
    let mut i = LinkInfo { linked: true, version: "3.22.0.64".into(), dispatcher: CURRENT_DISPATCHER, installed: installed(("installer", proxy::INSTALLERS[0].1)), ..LinkInfo::default() };
    // the first read and a read on the same software change nothing
    software_changed(&mut i, "3.22.0.64");
    assert!(redo_left(&i).is_empty());
    // another software: both wait, from the first one it changed from
    software_changed(&mut i, "3.23.0.1");
    i.version = "3.23.0.1".into();
    assert_eq!((i.software_from.as_str(), redo_left(&i)), ("3.22.0.64", vec!["patches", "proxy"]));
    i.redone.insert("patches".into());
    assert_eq!(redo_left(&i), vec!["proxy"]);
    // a second change starts over, still from the first software
    software_changed(&mut i, "3.24.0.1");
    i.version = "3.24.0.1".into();
    assert_eq!((i.software_from.as_str(), redo_left(&i)), ("3.22.0.64", vec!["patches", "proxy"]));
    // back on the software it came from: nothing waits
    software_changed(&mut i, "3.22.0.64");
    assert!(redo_left(&i).is_empty() && i.software_from.is_empty());
    // a proxy a Rust tool runs is repaired by that tool: only the patches wait
    i.version = "3.22.0.64".into();
    i.installed = installed(("proxyrs", "1.0.0"));
    software_changed(&mut i, "3.23.0.1");
    assert_eq!(redo_left(&i), vec!["patches"]);
    // nothing installed: nothing to set up again
    i.installed.clear();
    assert!(redo_left(&i).is_empty());
}

#[tokio::test]
async fn the_timeline_says_the_link_and_each_action_with_its_cause() {
    let data = tempfile::tempdir().unwrap();
    let links = Links::new(data.path());
    let (address, _state) = tablet(host_key(1), "SSH-2.0-dropbear_2025.89", false).await;
    links.probe(DEVICE, &address).await.unwrap();
    confirm_link(&links, DEVICE, Secret::new(PASSWORD)).await.unwrap();
    let cloud = Input { cloud_url: "https://cloud.example.com/".into(), uid: "admin".into(), ..Input::default() };
    links.run(DEVICE, Action::InstallPatches, &cloud).await.unwrap();
    // refused before the tablet is reached, or out of reach: said too, with why; held by another action: the press did
    // nothing, and only the log says so
    assert!(links.run(DEVICE, Action::InstallPatches, &Input::default()).await.is_err());
    let held = links.hold_as(DEVICE, "another action (restart)").unwrap();
    assert!(matches!(links.run(DEVICE, Action::InstallTailscale, &Input::default()).await, Err(LinkError::HeldBy(_))));
    drop(held);
    let mut gone = links.info(DEVICE).unwrap();
    gone.address = "127.0.0.1:1".into();
    links.save(DEVICE, &gone).unwrap();
    assert!(links.run(DEVICE, Action::InstallTailscale, &Input::default()).await.is_err());
    let t = links.timeline(DEVICE);
    let said: Vec<(&str, &str, &str)> = t.iter().map(|e| (e.kind.as_str(), e.title.as_str(), e.mood.as_str())).collect();
    assert_eq!(
        said,
        [
            ("link", "Linked to this server", "ok"),
            ("install", "Installing the patches started", "ok"),
            ("install", "Patches installed", "ok"),
            ("install", "Installing the patches started", "ok"),
            ("error", "Installing the patches did not work", "bad"),
            ("install", "Installing Tailscale started", "ok"),
            ("error", "Installing Tailscale did not work", "bad"),
        ],
        "{t:?}"
    );
    assert!(t[4].cause.contains("This server has no address for the tablet") && t[6].cause.contains("not reachable"), "{t:?}");
    // the action that holds the tablet is said by its word and since when, for its row on any page
    {
        let mark = Running::mark(&links, DEVICE, Action::InstallTailscale);
        let (name, since) = links.running_action(DEVICE).unwrap();
        assert_eq!(name, "install-tailscale");
        assert!((chrono::Utc::now() - since).num_seconds() < 60);
        drop(mark);
        assert!(links.running_action(DEVICE).is_none());
    }
    // the hold names the action as the page does
    {
        let _run = links.hold_as(DEVICE, "another action (installing Tailscale)").unwrap();
        let refused = links.run(DEVICE, Action::Restart, &Input::default()).await;
        assert!(matches!(&refused, Err(LinkError::HeldBy(h)) if h == "another action (installing Tailscale)"), "{refused:?}");
    }
    // an action running when this server stopped: nothing ended it, so the next start says it did not finish
    assert!(!links.folder(DEVICE).join("running").exists(), "an action that ended leaves no mark");
    // the action that holds the tablet keeps its mark when a second press is refused as busy
    {
        let held = links.hold_as(DEVICE, "another action (install-tailscale)").unwrap();
        let mark = Running::mark(&links, DEVICE, Action::InstallTailscale);
        assert!(matches!(links.run(DEVICE, Action::Restart, &Input::default()).await, Err(LinkError::HeldBy(_))));
        assert_eq!(std::fs::read_to_string(links.folder(DEVICE).join("running")).unwrap(), "install-tailscale");
        drop(held);
        std::mem::forget(mark);
    }
    Links::new(data.path()).note_interrupted();
    let last = links.timeline(DEVICE).pop().unwrap();
    assert_eq!((last.title.as_str(), last.mood.as_str()), ("Installing Tailscale did not work", "bad"));
    assert!(last.cause == "This server restarted while it ran. Look at the tablet, then try again." && last.details.contains("this server stopped while it ran")
        && !links.folder(DEVICE).join("running").exists(), "{last:?}");
    // the tablet's key and tokens never go into it
    let text = std::fs::read_to_string(links.timeline_file(DEVICE)).unwrap();
    assert!(!text.contains("token:") && !text.contains("PRIVATE KEY"));
}

#[tokio::test]
async fn readiness_reads_the_tablet_quietly_and_says_what_holds_it() {
    let data = tempfile::tempdir().unwrap();
    let links = Links::new(data.path());
    let (address, state) = tablet(host_key(1), "SSH-2.0-dropbear_2025.89", false).await;
    links.probe(DEVICE, &address).await.unwrap();
    confirm_link(&links, DEVICE, Secret::new(PASSWORD)).await.unwrap();
    // held by another action: the holder is named, and the read runs beside it all the same
    let ran = state.lock().ran.len();
    let held = links.hold_as(DEVICE, "a backup").unwrap();
    assert_eq!(links.running(DEVICE).as_deref(), Some("a backup"));
    let r = links.ready_kept(DEVICE).await;
    drop(held);
    // a read of the tablet is not what runs on it
    let read = links.hold_as(DEVICE, "a read of the tablet").unwrap();
    assert_eq!(links.running(DEVICE), None);
    drop(read);
    // the read: the tablet answers its status and facts only, which write nothing
    assert_eq!((r.reach, r.battery, r.starts), ("ok", Some((76, true)), Some((2, 90))));
    assert_eq!(r.facts.as_ref().and_then(|f| f.home_free_kb), Some(2_048_000));
    assert!(r.next_ok_at().is_some(), "two starts in this boot's window: the next good time is said");
    assert_eq!(state.lock().ran.len(), ran, "nothing written on the tablet");
    // kept a while: a second ask does not reach the tablet
    let n = state.lock().ran.len();
    assert_eq!(links.ready_kept(DEVICE).await, r);
    assert_eq!(state.lock().ran.len(), n);
    // a job that runs is named
    links.jobs.lock().insert(DEVICE.to_string(), super::backup::Job::new("backup"));
    assert_eq!(links.running(DEVICE).as_deref(), Some("a backup"));
}

#[tokio::test]
async fn a_read_that_hangs_is_let_go_within_its_limit() {
    // let go at its limit: it ends before a far later guard, and not before the limit
    let started = std::time::Instant::now();
    let said = tokio::select! {
        said = super::read_within(DEVICE, "os-state", Duration::from_millis(200), std::future::pending::<Result<(), LinkError>>()) => said,
        () = tokio::time::sleep(Duration::from_secs(60)) => panic!("a read that hangs was not let go"),
    };
    assert!(started.elapsed() >= Duration::from_millis(200), "not before its limit");
    assert!(matches!(said, Err(LinkError::Failed(e)) if e.starts_with("the tablet did not answer within")));
    assert_eq!(super::read_within(DEVICE, "os-state", Duration::from_millis(200), async { Ok(7) }).await, Ok(7));
}

/// `facts`: one line, beside anything and with no lock: the tablet's own battery, its clock, the room under /home/root
/// and the interface's starts counted over this boot's journal only.
#[test]
fn facts_reads_one_line_and_counts_this_boot_s_starts() {
    if std::process::Command::new("sh").arg("-c").arg("exit 0").status().map(|s| !s.success()).unwrap_or(true) {
        eprintln!("no sh here: skipped");
        return;
    }
    let t = VellumTablet::new();
    t.script("bin/df", "echo 'Filesystem 1K-blocks Used Available Use% Mounted on'\necho '/dev/root 30000000 1000000 2048000 4% /home'");
    let (code, said, log) = t.run("facts");
    assert_eq!(code, Some(0), "{log}");
    let line = said.lines().last().unwrap();
    assert!(line.starts_with("homecloud-link facts battery=") && line.contains(" home-free=2048000 starts=0 clear-in=0"), "{line}");
    let f = super::readiness::facts_line(&said).unwrap();
    assert!(f.clock.is_some_and(|c| c > 1_700_000_000), "{line}");
    assert!(log.contains("journalctl") && log.lines().filter(|l| l.starts_with("journalctl")).all(|l| l.contains(" -b ")), "this boot only: {log}");
    assert!(!log.contains("systemctl stop") && !t.at("run/homecloud-link.lock").exists(), "no lock, nothing stopped: {log}");
    // two starts in the window: the count and when the next one is let through
    std::fs::write(t.at("journal"), "Started\nStarted\n").unwrap();
    let f = super::readiness::facts_line(&t.run("facts").1).unwrap();
    assert_eq!(f.starts.map(|s| s.0), Some(2));
    assert!(f.starts.is_some_and(|s| s.1 >= 1));
    // only the one word
    assert_eq!(t.run("facts more").0, Some(2));
}

/// The tablet holds three link keys and one key of the owner's: the dispatcher names the two other link keys, takes the
/// lines of those named off, refuses its own and any other word, and leaves every line that is not a link key's as it
/// was. Run with the shell the tests run under, BusyBox's on the BusyBox job.
#[test]
fn the_dispatcher_takes_only_named_other_link_keys_off() {
    if std::process::Command::new("sh").arg("-c").arg("exit 0").status().map(|s| !s.success()).unwrap_or(true) {
        eprintln!("no sh here: skipped");
        return;
    }
    let tablet = FakeTablet::new();
    let ssh = tablet.dir.path().join("home/root/.ssh");
    std::fs::create_dir_all(&ssh).unwrap();
    let line = |tag: &str| format!("no-port-forwarding,no-agent-forwarding,no-X11-forwarding,no-pty,command=\"/home/root/.homecloud/link.sh rmfakecloud-link-{tag}\" ssh-ed25519 CHANGE_ME rmfakecloud-link-{tag}\n");
    let foreign = "ssh-ed25519 CHANGE_ME owner@example.com\n";
    let before = format!("{}{foreign}{}{}", line("RM03A0000000000"), line("test"), line("new-0123456789ab"));
    let keys = ssh.join("authorized_keys");
    std::fs::write(&keys, &before).unwrap();
    // the other link keys, by their ids: never this key's own, never the owner's key
    let (code, said, _) = tablet.run("rmfakecloud-link-test", "link-keys");
    assert_eq!((code, said.as_str()), (Some(0), "homecloud-link link-keys RM03A0000000000 new-0123456789ab"));
    // its own id, a word of another form, and too many ids are refused, and nothing changes
    let many = (0..17).map(|i| format!("k{i}")).collect::<Vec<_>>().join(",");
    for bad in ["link-keys-drop test", "link-keys-drop RM03A0000000000,test", "link-keys-drop a;b", "link-keys-drop ,a", "link-keys-drop a b", "link-keys-drop owner@example.com", &format!("link-keys-drop {many}")] {
        let (code, said, _) = tablet.run("rmfakecloud-link-test", bad);
        assert_eq!(code, Some(2), "{bad}: {said}");
        assert_eq!(std::fs::read_to_string(&keys).unwrap(), before, "{bad}");
    }
    // one named: that line goes, every other stays in its place
    let (code, said, _) = tablet.run("rmfakecloud-link-test", "link-keys-drop new-0123456789ab,absent");
    assert_eq!((code, said.as_str()), (Some(0), "homecloud-link link-keys-drop 1"));
    assert_eq!(std::fs::read_to_string(&keys).unwrap(), format!("{}{foreign}{}", line("RM03A0000000000"), line("test")));
    // the last one: the owner's key and this key's stay
    let (code, said, _) = tablet.run("rmfakecloud-link-test", "link-keys-drop RM03A0000000000");
    assert_eq!((code, said.as_str()), (Some(0), "homecloud-link link-keys-drop 1"));
    assert_eq!(std::fs::read_to_string(&keys).unwrap(), format!("{foreign}{}", line("test")));
    let (code, said, _) = tablet.run("rmfakecloud-link-test", "link-keys");
    assert_eq!((code, said.as_str()), (Some(0), "homecloud-link link-keys"));
}

/// More link keys of replaced links than the tablet names at once: they go 16 at a time, the rest at the next check.
#[tokio::test]
async fn replaced_link_keys_go_sixteen_at_a_time() {
    let data = tempfile::tempdir().unwrap();
    let links = Links::new(data.path());
    let (address, state) = tablet(host_key(1), "SSH-2.0-dropbear_2025.89", false).await;
    links.probe(DEVICE, &address).await.unwrap();
    confirm_link(&links, DEVICE, Secret::new(PASSWORD)).await.unwrap();
    let old: Vec<String> = (0..18).map(|i| format!("new-{i:012x}")).collect();
    let mut info = links.info(DEVICE).unwrap();
    info.replaced = old.clone();
    links.save(DEVICE, &info).unwrap();
    state.lock().link_keys = old.clone();
    let first = links.check(DEVICE).await.unwrap();
    assert_eq!(state.lock().link_keys, old[16..].to_vec(), "the first 16 named go");
    assert_eq!(first.replaced, old[16..].to_vec(), "the rest stay to go later");
    assert!(first.other_keys.is_empty(), "keys still to go are not unknown");
    let second = links.check(DEVICE).await.unwrap();
    assert!(state.lock().link_keys.is_empty() && second.replaced.is_empty() && second.other_keys.is_empty());
}

#[tokio::test]
async fn a_connect_makes_the_link_its_account_s_and_a_linked_tablet_keeps_its_own() {
    let data = tempfile::tempdir().unwrap();
    let links = Links::new(data.path());
    let (address, _state) = tablet(host_key(1), "SSH-2.0-dropbear_2025.89", false).await;
    // a Connect not confirmed yet is the account's that made it, and made again with no account said it stays so
    links.probe_by(DEVICE, &address, "alice").await.unwrap();
    links.probe(DEVICE, &address).await.unwrap();
    assert_eq!(links.info(DEVICE).unwrap().account, "alice");
    // a second account's Connect before it is confirmed: the link is that account's
    links.probe_by(DEVICE, &address, "bob").await.unwrap();
    assert_eq!(links.info(DEVICE).unwrap().account, "bob");
    links.probe_by(DEVICE, &address, "alice").await.unwrap();
    confirm_link(&links, DEVICE, Secret::new(PASSWORD)).await.unwrap();
    assert!(links.link_of(DEVICE, "alice").is_some() && links.link_of(DEVICE, "bob").is_none());
    // once linked, another Connect changes the address only: the link stays the account's, whoever connects
    links.probe_by(DEVICE, &address, "bob").await.unwrap();
    assert!(links.link_of(DEVICE, "alice").is_some() && links.link_of(DEVICE, "bob").is_none());
}

#[test]
fn whose_link_is_said_by_its_account_then_its_patches_then_who_made_it() {
    let mut i = LinkInfo { owner: "maker".into(), cloud_uid: "patched".into(), ..LinkInfo::default() };
    assert_eq!(super::account_of(&i), Some("patched"), "the patches' account before who pressed Add");
    i.account = "paired".into();
    assert_eq!(super::account_of(&i), Some("paired"));
    i.account.clear();
    i.cloud_uid.clear();
    assert_eq!(super::account_of(&i), Some("maker"));
    assert_eq!(super::account_of(&LinkInfo::default()), None);
}

/// Forget is for a tablet that does not answer. While it answers with its own host key, or an action holds it, Forget
/// is refused before anything and nothing runs on it. Once it does not answer, the account's part runs first, then the
/// link goes here with nothing sent; the backups and the timeline stay, with the forget in it.
#[tokio::test]
async fn forget_is_refused_while_the_tablet_answers_and_sends_it_nothing() {
    let data = tempfile::tempdir().unwrap();
    let links = Links::new(data.path());
    let (address, state) = tablet(host_key(3), "SSH-2.0-dropbear_2025.89", false).await;
    links.probe(DEVICE, &address).await.unwrap();
    confirm_link(&links, DEVICE, Secret::new(PASSWORD)).await.unwrap();
    std::fs::create_dir_all(links.folder(DEVICE).join("backups")).unwrap();
    std::fs::write(links.folder(DEVICE).join("backups/a-backup"), b"kept").unwrap();
    let ran = state.lock().ran.len();
    let mut asked = false;
    assert_eq!(links.forget_away(DEVICE, || { asked = true; Ok(()) }).await.unwrap_err(), LinkError::Answers);
    assert!(!asked && links.info(DEVICE).is_some_and(|i| i.linked), "refused before the account's part: the link stays");
    assert_eq!(state.lock().ran.len(), ran, "nothing ran on the tablet");
    // the tablet goes away: nothing answers at its address any more
    let gone = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap().local_addr().unwrap().to_string();
    let mut info = links.info(DEVICE).unwrap();
    info.address = gone;
    links.save(DEVICE, &info).unwrap();
    // an action that holds it comes first
    let held = links.hold_as(DEVICE, "a backup").unwrap();
    assert_eq!(links.forget_away(DEVICE, || Ok(())).await.unwrap_err(), LinkError::HeldBy("a backup".into()));
    drop(held);
    // the account's part failing forgets nothing
    assert_eq!(links.forget_away(DEVICE, || Err::<(), _>("the disk is full".into())).await.unwrap_err(), LinkError::Failed("the disk is full".into()));
    assert!(links.info(DEVICE).is_some_and(|i| i.linked), "the link stays when the account's part fails");
    assert_eq!(links.forget_away(DEVICE, || Ok(7)).await.unwrap(), 7);
    assert!(links.info(DEVICE).is_none() && !links.folder(DEVICE).join("id_ed25519").exists(), "the link and its key are gone here");
    assert!(links.folder(DEVICE).join("backups").is_dir(), "its backups stay");
    let last = links.timeline(DEVICE).pop().unwrap();
    assert!(last.kind == "forget" && last.mood == "warn" && last.cause.contains("stay on the tablet"), "{last:?}");
    assert_eq!(state.lock().ran.len(), ran, "nothing was sent to the tablet");
    // a link already gone is not linked
    assert_eq!(links.forget_away(DEVICE, || Ok(())).await.unwrap_err(), LinkError::NotLinked);
}

/// rmKeepAwake: installed from the pinned release on the owner's press, its switch and state read from the tablet's
/// own status line, repaired and removed by its own program; nothing restarts the interface, and an older dispatcher
/// is told to update.
#[tokio::test]
async fn keep_awake_is_the_tablet_s_own_mod_installed_switched_and_removed_as_it_says() {
    let data = tempfile::tempdir().unwrap();
    let links = Links::new(data.path());
    let (address, state) = tablet(host_key(1), "SSH-2.0-dropbear_2025.89", false).await;
    links.probe(DEVICE, &address).await.unwrap();
    confirm_link(&links, DEVICE, Secret::new(PASSWORD)).await.unwrap();
    // not installed: an answer, not a failure
    let none = links.keep_awake(DEVICE, None).await.unwrap();
    assert_eq!(none, super::keepawake::Status::none());
    // before the release is pinned, nothing is fetched and nothing reaches the tablet
    if !super::keepawake::pinned() {
        let err = links.run(DEVICE, Action::InstallKeepawake, &Input::default()).await.unwrap_err();
        assert_eq!(err, LinkError::Refused("Keep awake is not released yet".into()));
        let st = state.lock();
        assert!(!st.keepawake_sent && st.keepawake.is_empty(), "an empty pin sends nothing to the tablet");
    }
    super::keepawake::preload(b"made up program");
    let restarted = state.lock().restarted;
    let done = links.run(DEVICE, Action::InstallKeepawake, &Input::default()).await.unwrap();
    assert_eq!((done["keepAwake"]["installed"].as_bool(), done["keepAwake"]["version"].as_str(), done["keepAwake"]["switch"].as_str()), (Some(true), Some("0.1.0"), Some("off")), "{done}");
    assert_eq!(state.lock().restarted, restarted, "the interface is not restarted");
    // the switch: what the tablet says after it, never what was asked
    let on = links.keep_awake(DEVICE, Some(true)).await.unwrap();
    assert_eq!((on.switch, on.holding, on.reasons.clone()), ("on", true, vec!["switch".to_string()]));
    assert!(state.lock().keepawake_on);
    assert_eq!(links.keep_awake(DEVICE, None).await.unwrap(), on);
    // its piece, by the version its status line says, with its repair
    state.lock().keepawake_repair = true;
    let installed = links.check(DEVICE).await.unwrap().installed;
    let piece = super::pieces::states(&installed, CURRENT_DISPATCHER)["keepawake"].clone();
    assert_eq!((piece.state, piece.installed.as_str(), piece.repair), ("current", "0.1.0", true));
    assert!(links.keep_awake(DEVICE, None).await.unwrap().repair);
    let repaired = links.run(DEVICE, Action::RepairKeepawake, &Input::default()).await.unwrap();
    assert_eq!(repaired["keepAwake"]["repair"].as_bool(), Some(false));
    // removed by its own uninstall; then there is nothing to repair or remove
    let removed = links.run(DEVICE, Action::RemoveKeepawake, &Input::default()).await.unwrap();
    assert_eq!(removed["keepAwake"]["installed"].as_bool(), Some(false));
    assert_eq!(links.run(DEVICE, Action::RepairKeepawake, &Input::default()).await.unwrap_err(), LinkError::Refused("Keep awake is not installed".into()));
    assert_eq!(state.lock().restarted, restarted, "nothing restarted the interface");
    // the plans write only its own places, and none restarts the interface; the queue counts none as a restart
    for a in [Action::InstallKeepawake, Action::RepairKeepawake, Action::RemoveKeepawake] {
        let plan = a.plan();
        assert!(plan.check().is_ok() && Action::from_name(a.name()) == Some(a) && a.needs() == KEEPAWAKE_DISPATCHER, "{plan:?}");
        assert!(!plan.steps.iter().any(|s| matches!(s, Step::Restart { .. })), "{plan:?}");
        assert!(!super::api::restarts_interface(a.name()));
    }
    // a dispatcher from before 77 is told to update, and nothing runs
    let older = tempfile::tempdir().unwrap();
    let links = Links::new(older.path());
    let (address, _) = tablet_with(host_key(2), "SSH-2.0-dropbear_2025.89", false, KEEPAWAKE_DISPATCHER - 1).await;
    links.probe(DEVICE, &address).await.unwrap();
    confirm_link(&links, DEVICE, Secret::new(PASSWORD)).await.unwrap();
    assert_eq!(links.keep_awake(DEVICE, None).await.unwrap_err(), LinkError::Outdated);
}

#[test]
fn keep_awake_s_piece_is_unavailable_without_a_build_and_offers_an_update_only_to_a_newer_pin() {
    let said = |v: &str| [("keepawake".to_string(), v.to_string())].into_iter().collect::<std::collections::BTreeMap<_, _>>();
    let state = |v: &str| super::pieces::states(&said(v), CURRENT_DISPATCHER)["keepawake"].clone();
    assert_eq!(state("nobuild").state, "unavailable");
    assert_eq!(state("none").state, if super::keepawake::pinned() { "none" } else { "unavailable" });
    let installed = state("0.1.0");
    assert!(matches!(installed.state, "current" | "update") && installed.installed == "0.1.0" && !installed.repair);
    assert!(state("9.9.9").state == "current", "a newer one than the pin is never an update");
    assert!(state("0.1.0+repair").repair);
}


/// Tailscale's "check": it holds the login and says its approval link meanwhile. The link is handed on once, as soon as
/// it comes, and the login then waits for the approval, up to its limit; with no link, the shorter wait. (A stand-in
/// SSH server cannot say a banner while it holds a login, so the wait is tested apart from SSH.)
#[tokio::test]
async fn a_login_tailscale_holds_waits_for_the_approval() {
    let banner = Arc::new(Mutex::new(String::new()));
    let seen = Arc::new(Mutex::new(Vec::new()));
    let kept = seen.clone();
    let on_seen = move |url: String| kept.lock().push(url);
    let (approve, approved) = tokio::sync::oneshot::channel::<bool>();
    let said = banner.clone();
    let tailscale = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(300)).await;
        *said.lock() = "# To authenticate, visit: https://login.tailscale.com/a/CHANGE_ME\n".into();
        // past the shorter wait, the approval comes
        tokio::time::sleep(super::TAILSCALE_WAIT + Duration::from_millis(500)).await;
        let _ = approve.send(true);
    });
    super::approved(async { approved.await.unwrap_or(false) }, &banner, &on_seen).await.unwrap();
    tailscale.await.unwrap();
    assert_eq!(*seen.lock(), vec!["https://login.tailscale.com/a/CHANGE_ME".to_string()], "handed on once");
    // an approval that never comes ends the login at its limit, with the link said
    let began = std::time::Instant::now();
    let e = super::approved(std::future::pending::<bool>(), &banner, &|_| {}).await.unwrap_err();
    assert!(e == LinkError::TailscaleApproval("https://login.tailscale.com/a/CHANGE_ME".into()) && began.elapsed() >= super::TAILSCALE_APPROVAL, "{e:?}");
    // no link: the shorter wait, then what to do in the tailnet's rules
    let e = super::approved(std::future::pending::<bool>(), &Mutex::new(String::new()), &|_| {}).await.unwrap_err();
    assert!(matches!(e, LinkError::Refused(ref w) if w.contains("SSH rules")), "{e:?}");
    // refused outright with the link said: the link, not followed
    let e = super::approved(async { false }, &banner, &|_| {}).await.unwrap_err();
    assert_eq!(e, LinkError::TailscaleApproval("https://login.tailscale.com/a/CHANGE_ME".into()));
}

/// A link over Tailscale asks, once its login is let in and before anything is read or written, whether the tablet is
/// still the account's: when not, nothing is written.
#[tokio::test]
async fn a_link_over_tailscale_writes_nothing_once_the_tablet_is_no_longer_the_account_s() {
    let data = tempfile::tempdir().unwrap();
    let links = Links::new(data.path());
    let state = Arc::new(Mutex::new(State::default()));
    let (tailscale, _) = tablet_on(host_key(9), "SSH-2.0-Tailscale", false, DISPATCHER_VERSION, state.clone()).await;
    state.lock().none = true;
    let asked = Arc::new(Mutex::new(0));
    let counted = asked.clone();
    let still = move || {
        *counted.lock() += 1;
        Err("the tablet is no longer one of this account's, so nothing was written".to_string())
    };
    let e = links.link_tailscale_by(DEVICE, &tailscale, "alice", &|_| {}, &still).await.unwrap_err();
    assert_eq!(e, LinkError::Refused("the tablet is no longer one of this account's, so nothing was written".into()));
    assert_eq!(*asked.lock(), 1, "asked once, after the login");
    assert!(state.lock().ran.is_empty(), "nothing was read or written on the tablet");
    assert!(links.info(DEVICE).is_none_or(|i| !i.linked), "and nothing is linked here");
}

/// Tailscale as a Server package: the pinned archive sent, its programs put in place and started on Tailscale's state
/// by the tablet's own unit, read again when the link drops meanwhile, and taken off with its state kept; nothing
/// restarts the interface.
#[tokio::test]
async fn tailscale_is_a_piece_of_the_link_s_own_installed_and_removed_as_the_tablet_says() {
    let data = tempfile::tempdir().unwrap();
    let links = Links::new(data.path());
    let (address, state) = tablet(host_key(1), "SSH-2.0-dropbear_2025.89", false).await;
    links.probe(DEVICE, &address).await.unwrap();
    confirm_link(&links, DEVICE, Secret::new(PASSWORD)).await.unwrap();
    let none = Input::default();
    // Vellum's Tailscale, whose program the link does not run, is one the link's own replaces
    state.lock().tailscale = "vellum".into();
    let installed = links.check(DEVICE).await.unwrap().installed;
    let piece = super::pieces::states(&installed, CURRENT_DISPATCHER)["tailscale"].clone();
    assert_eq!((piece.state, piece.installed.as_str(), piece.pinned.as_str()), ("changed", "Vellum's", super::tailscale::VERSION));
    super::tailscale::preload(b"made up archive");
    let restarted = state.lock().restarted;
    // Vellum's own Tailscale packages, the tun one too, go once the link's own runs, through Vellum's own removal
    state.lock().vellum_state_extra = "installed tailscale 1.104.5-r1\ninstalled tailscale-tun 1.104.5-r1\n";
    let done = links.run(DEVICE, Action::InstallTailscale, &none).await.unwrap();
    assert_eq!((done["tailscale"]["version"].as_str(), done["tailscale"]["running"].as_bool()), (Some(super::tailscale::VERSION), Some(true)), "{done}");
    assert_eq!(done["replaced"], serde_json::json!(["tailscale-tun", "tailscale"]), "{done}");
    assert_eq!(state.lock().vellum, ["vellum-del tailscale-tun,tailscale"], "after the install, in one Vellum action");
    state.lock().vellum_state_extra = "";
    let installed = links.check(DEVICE).await.unwrap().installed;
    let piece = super::pieces::states(&installed, CURRENT_DISPATCHER)["tailscale"].clone();
    assert_eq!((piece.state, piece.installed.as_str(), piece.repair), ("current", super::tailscale::VERSION, false));
    // a daemon that did not start is said, with what is installed
    state.lock().tailscale_down = true;
    let e = links.run(DEVICE, Action::InstallTailscale, &none).await.unwrap_err().to_string();
    assert!(e.contains("did not keep running on the tablet, and what ran before did not start again"), "{e}");
    state.lock().tailscale_down = false;
    // the pinned version already there, as after an OS update took its boot unit: written again, with no download
    // and no restart of the daemon
    state.lock().tailscale_sent = false;
    let repairs = state.lock().tailscale_repairs;
    let done = links.run(DEVICE, Action::InstallTailscale, &none).await.unwrap();
    assert_eq!(done["tailscale"]["boot"].as_bool(), Some(true), "{done}");
    assert_eq!(state.lock().tailscale_repairs, repairs + 1);
    assert!(!state.lock().tailscale_sent, "nothing downloaded or sent");
    // a boot unit that cannot be written is said, and a daemon that runs is not restarted for it
    state.lock().tailscale_unbooted = true;
    let e = links.run(DEVICE, Action::InstallTailscale, &none).await.unwrap_err().to_string();
    assert!(e.contains("its boot unit could not be written") && e.contains("starts with xovi's start"), "{e}");
    assert!(!state.lock().tailscale_sent, "no reinstall where the daemon runs");
    state.lock().tailscale_unbooted = false;
    // a link over Tailscale drops while the daemon restarts, on an update: the tablet's state is read again over a new
    // connection
    state.lock().tailscale = "1.100.0".into();
    state.lock().drops_tailscale = true;
    let done = links.run(DEVICE, Action::InstallTailscale, &none).await.unwrap();
    assert_eq!((done["tailscale"]["last"].as_str(), done["tailscale"]["running"].as_bool()), (Some("running"), Some(true)), "{done}");
    assert_eq!(done["replaced"], serde_json::json!([]), "nothing of Vellum's is left to remove");
    // what Vellum has, unread, is said rather than taken for nothing
    state.lock().vellum_state_fails = true;
    let e = links.run(DEVICE, Action::InstallTailscale, &none).await.unwrap_err().to_string();
    assert!(e.contains("what Vellum has could not be read"), "{e}");
    state.lock().vellum_state_fails = false;
    // removed, and then there is nothing to remove
    let removed = links.run(DEVICE, Action::RemoveTailscale, &none).await.unwrap();
    assert_eq!(removed["tailscale"]["last"].as_str(), Some("uninstalled"), "{removed}");
    assert_eq!(links.run(DEVICE, Action::RemoveTailscale, &none).await.unwrap_err(), LinkError::Refused("Tailscale is not installed".into()));
    assert_eq!(state.lock().restarted, restarted, "nothing restarted the interface");
    // the plans write only the link's own places, and none restarts the interface
    for a in [Action::InstallTailscale, Action::RemoveTailscale] {
        let plan = a.plan();
        assert!(plan.check().is_ok() && Action::from_name(a.name()) == Some(a) && a.needs() == TAILSCALE_DISPATCHER, "{plan:?}");
        assert!(!plan.steps.iter().any(|s| matches!(s, Step::Restart { .. })), "{plan:?}");
        assert!(!super::api::restarts_interface(a.name()));
    }
    // a dispatcher from before 79 is told to update, and nothing is sent
    let older = tempfile::tempdir().unwrap();
    let links = Links::new(older.path());
    let (address, state) = tablet_with(host_key(2), "SSH-2.0-dropbear_2025.89", false, TAILSCALE_DISPATCHER - 1).await;
    links.probe(DEVICE, &address).await.unwrap();
    confirm_link(&links, DEVICE, Secret::new(PASSWORD)).await.unwrap();
    assert_eq!(links.run(DEVICE, Action::InstallTailscale, &none).await.unwrap_err(), LinkError::Outdated);
    assert!(!state.lock().tailscale_sent);
}

/// The dispatcher keeps Tailscale's programs only from the pinned archive and only once each runs, stops the daemon
/// that runs only then, starts its own on the same state with the running daemon's port and tun mode, and takes
/// only its own files away.
#[test]
fn tailscale_goes_on_only_once_its_programs_run_and_keeps_its_state() {
    if no_sh() {
        return;
    }
    let t = VellumTablet::new();
    let r = t.root.clone();
    t.script("bin/uname", "echo aarch64");
    std::fs::create_dir_all(t.at("home/root/xovi/scripts/post-start")).unwrap();
    std::fs::create_dir_all(t.at("home/root/.local/var/lib/tailscale")).unwrap();
    std::fs::write(t.at("home/root/.local/var/lib/tailscale/tailscaled.state"), "signed in\n").unwrap();
    // the daemon that runs now, from Vellum's unit, with its port and tun mode
    std::fs::write(t.at("proc/123/cmdline"), "/home/root/.vellum/bin/tailscaled\0--port=41642\0--tun\0userspace-networking\0").unwrap();
    // an archive as Tailscale's are laid out, with programs that say their version, or one whose daemon does not run
    let archive = |name: &str, runs: bool| {
        let dir = t.at(&format!("make-{name}/tailscale_1.104.5_arm64"));
        std::fs::create_dir_all(&dir).unwrap();
        let prog = |p: &str| format!("#!/bin/sh\necho \"{p} $*\" >> \"{r}/log\"\n[ \"$1\" = --version ] && {{ echo 1.104.5; exit 0; }}\n: > \"{r}/tsrunning\"\nexit 0\n");
        std::fs::write(dir.join("tailscaled"), if runs { prog("tailscaled") } else { "#!/bin/sh\nexit 126\n".into() }).unwrap();
        std::fs::write(dir.join("tailscale"), prog("tailscale")).unwrap();
        let out = std::process::Command::new("sh").arg("-c").arg(format!("cd \"{r}/make-{name}\" && tar -czf ../{name}.tgz tailscale_1.104.5_arm64")).output().unwrap();
        assert!(out.status.success(), "{out:?}");
        std::fs::read(t.at(&format!("{name}.tgz"))).unwrap()
    };
    let good = archive("good", true);
    let broken = archive("broken", false);
    let send = |data: &[u8], sum: &str| {
        let mut c = t.command(&format!("tailscale-file {sum}"));
        c.stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
        let mut child = c.spawn().unwrap();
        use std::io::Write;
        child.stdin.take().unwrap().write_all(data).unwrap();
        let out = child.wait_with_output().unwrap();
        (out.status.code(), String::from_utf8_lossy(&out.stdout).trim().to_string(), String::from_utf8_lossy(&out.stderr).trim().to_string())
    };
    // only the pinned archive of the tablet's board
    let pinned = super::tailscale::SHA256_ARM64;
    let dispatcher = std::fs::read_to_string(t.at("link.sh")).unwrap();
    assert_eq!(send(&good, &super::proxy::sha256(&good)).0, Some(2), "an archive the dispatcher does not pin is refused");
    assert_eq!(send(&good, super::tailscale::SHA256_ARM).0, Some(2), "another board's archive is refused");
    // the stand-ins pinned in place of the real archives' sums
    std::fs::write(t.at("link.sh"), dispatcher.replace(pinned, &super::proxy::sha256(&good))).unwrap();
    assert_eq!(send(&broken, &super::proxy::sha256(&good)).0, Some(4), "an archive that did not arrive as pinned is not kept");
    std::fs::write(t.at("link.sh"), dispatcher.replace(pinned, &super::proxy::sha256(&broken))).unwrap();
    let (code, _, err) = send(&broken, &super::proxy::sha256(&broken));
    assert_eq!(code, Some(4), "{err}");
    assert!(err.contains("tailscaled does not run on this tablet; nothing changed"), "{err}");
    assert!(!t.at("home/root/.homecloud/tailscale/new").exists() && !t.read("log").contains("systemctl"), "nothing stopped: {}", t.read("log"));
    // an install without programs that run stops nothing
    let (code, _, log) = t.run("tailscale-setup install");
    assert_eq!(code, Some(1), "{log}");
    assert!(!log.contains("systemctl stop"), "{log}");
    // the programs that run: kept, then put in place, the running daemon stopped once and its own started
    std::fs::write(t.at("link.sh"), dispatcher.replace(pinned, &super::proxy::sha256(&good))).unwrap();
    let (code, said, err) = send(&good, &super::proxy::sha256(&good));
    assert_eq!(code, Some(0), "{err}");
    assert!(said.ends_with("/home/root/.homecloud/tailscale/new version=1.104.5"), "{said}");
    let (code, said, log) = t.run("tailscale-setup install");
    assert_eq!(code, Some(0), "{said}\n{log}");
    assert_eq!(said.lines().last().unwrap(), "homecloud-link tailscale-setup state version=1.104.5 active=active boot=yes last=running left=");
    assert!(log.contains("systemd-run --unit=homecloud-tailscale-setup") && log.contains("systemctl stop tailscaled.service"), "{log}");
    assert!(log.contains("systemd-run --unit=homecloud-tailscaled") && log.contains(&format!("tailscaled --state={r}/home/root/.local/var/lib/tailscale/tailscaled.state --socket=/run/tailscale/tailscaled.sock --port=41642 --tun userspace-networking")), "{log}");
    assert_eq!(t.read("home/root/.homecloud/tailscale/flags"), "PORT=41642\nFLAGS=\"--tun userspace-networking\"\n");
    assert!(t.at("home/root/.homecloud/tailscale/bin/tailscaled").exists() && t.at("home/root/xovi/scripts/post-start/homecloud-tailscale.sh").exists());
    let (_, pieces, _) = t.run("pieces");
    assert!(pieces.contains(" tailscale=1.104.5"), "{pieces}");
    // an OS update takes its boot unit away with the system partition: the piece asks for its repair, which writes
    // it again and restarts nothing
    std::fs::remove_file(t.at("etc/systemd/system/homecloud-tailscaled.service")).unwrap();
    assert!(t.run("pieces").1.contains(" tailscale=1.104.5+repair"));
    std::fs::write(t.at("log"), "").unwrap();
    let (code, said, log) = t.run("tailscale-setup repair");
    assert_eq!(code, Some(0), "{said}\n{log}");
    assert!(said.ends_with("boot=yes last=running left=") && t.at("etc/systemd/system/homecloud-tailscaled.service").exists(), "{said}");
    assert!(!log.lines().any(|l| l.starts_with("systemctl stop")), "a repair stops nothing: {log}");
    assert!(t.run("pieces").1.contains(" tailscale=1.104.5 ") || t.run("pieces").1.ends_with(" tailscale=1.104.5"));
    // removed: its programs, its hook and its flags go; Tailscale's state, with the sign-in, stays
    let (code, said, log) = t.run("tailscale-setup uninstall");
    assert_eq!(code, Some(0), "{said}\n{log}");
    assert!(said.ends_with("last=uninstalled left="), "{said}");
    assert!(!t.at("home/root/.homecloud/tailscale/bin").exists() && !t.at("home/root/xovi/scripts/post-start/homecloud-tailscale.sh").exists());
    assert!(!t.at("etc/systemd/system/homecloud-tailscaled.service").exists() && !t.at("etc/systemd/system/multi-user.target.wants/homecloud-tailscaled.service").exists());
    assert_eq!(t.read("home/root/.local/var/lib/tailscale/tailscaled.state"), "signed in\n");
    assert_eq!(t.run("tailscale-setup uninstall").0, Some(3), "nothing left to remove");
}

/// A stand-in Tailscale archive for the sandbox: programs that say their version, with a daemon that runs as the
/// given shell lines (after it marks itself active) and a tag that says which archive put it there.
fn tailscale_stand_in(t: &VellumTablet, name: &str, daemon: &str) -> Vec<u8> {
    let r = &t.root;
    let dir = t.at(&format!("make-{name}/tailscale_1.104.5_arm64"));
    std::fs::create_dir_all(&dir).unwrap();
    let version = "[ \"$1\" = --version ] && { echo 1.104.5; exit 0; }";
    std::fs::write(dir.join("tailscaled"), format!("#!/bin/sh\n# {name}\necho \"tailscaled-{name} $*\" >> \"{r}/log\"\n{version}\n: > \"{r}/tsrunning\"\n{daemon}\nexit 0\n")).unwrap();
    // its tailscale says the daemon is up while the file up is there
    std::fs::write(dir.join("tailscale"), format!("#!/bin/sh\n{version}\n[ \"$1\" = status ] && [ -f \"{r}/up\" ] && echo '{{\"BackendState\": \"Running\"}}'\nexit 0\n")).unwrap();
    let out = std::process::Command::new("sh").arg("-c").arg(format!("cd \"{r}/make-{name}\" && tar -czf ../{name}.tgz tailscale_1.104.5_arm64")).output().unwrap();
    assert!(out.status.success(), "{out:?}");
    std::fs::read(t.at(&format!("{name}.tgz"))).unwrap()
}

/// Sends a stand-in archive with its own sum pinned in the sandbox's dispatcher, then installs it.
fn tailscale_try(t: &VellumTablet, dispatcher: &str, data: &[u8]) -> (Option<i32>, String, String) {
    let sum = super::proxy::sha256(data);
    std::fs::write(t.at("link.sh"), dispatcher.replace(super::tailscale::SHA256_ARM64, &sum)).unwrap();
    let mut c = t.command(&format!("tailscale-file {sum}"));
    c.stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
    let mut child = c.spawn().unwrap();
    use std::io::Write;
    child.stdin.take().unwrap().write_all(data).unwrap();
    let out = child.wait_with_output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", String::from_utf8_lossy(&out.stderr));
    t.run("tailscale-setup install")
}

#[test]
fn a_tailscale_daemon_that_does_not_hold_puts_back_what_ran_before() {
    if no_sh() {
        return;
    }
    let t = VellumTablet::new();
    t.script("bin/uname", "echo aarch64");
    std::fs::create_dir_all(t.at("home/root/xovi/scripts/post-start")).unwrap();
    std::fs::create_dir_all(t.at("home/root/.local/var/lib/tailscale")).unwrap();
    std::fs::write(t.at("home/root/.local/var/lib/tailscale/tailscaled.state"), "signed in\n").unwrap();
    let dispatcher = std::fs::read_to_string(t.at("link.sh")).unwrap();
    let hook = "home/root/xovi/scripts/post-start/homecloud-tailscale.sh";
    // over Vellum's: a daemon that never comes up; the link's own is taken away and Vellum's unit started again
    let (code, said, log) = tailscale_try(&t, &dispatcher, &tailscale_stand_in(&t, "never", &format!("rm -f \"{}/tsrunning\"", t.root)));
    assert_eq!(code, Some(1), "{said}\n{log}");
    assert!(said.ends_with("last=restored left="), "{said}");
    let ran: Vec<&str> = log.lines().collect();
    let back = ran.iter().rposition(|l| *l == "systemctl start tailscaled.service").expect(&log);
    assert!(back > ran.iter().rposition(|l| *l == "systemctl stop tailscaled.service").unwrap(), "Vellum's unit started after it was stopped: {log}");
    assert!(!t.at(hook).exists() && !t.at("home/root/.homecloud/tailscale/bin").exists() && !t.at("home/root/.homecloud/tailscale/flags").exists(), "{log}");
    assert_eq!(t.read("home/root/.local/var/lib/tailscale/tailscaled.state"), "signed in\n");
    // over Vellum's where Vellum's program is gone and its daemon runs from a deleted file: a copy of the running
    // program, from /proc, is started in its place, with the port and tun mode it ran with
    std::fs::write(t.at("proc/123/cmdline"), "/home/root/.vellum/bin/tailscaled\0--port=41642\0").unwrap();
    std::fs::write(t.at("proc/123/exe"), format!("#!/bin/sh\n[ \"$1\" = --version ] && {{ echo 1.104.5; exit 0; }}\necho \"tailscaled-was $*\" >> \"{}/log\"\n: > \"{}/tsrunning\"\n", t.root, t.root)).unwrap();
    std::fs::write(t.at("log"), "").unwrap();
    let (code, said, log) = tailscale_try(&t, &dispatcher, &tailscale_stand_in(&t, "gone", &format!("rm -f \"{}/tsrunning\"", t.root)));
    assert_eq!(code, Some(1), "{said}\n{log}");
    assert!(said.ends_with("active=active boot=no last=restored left="), "{said}");
    assert!(log.contains(&format!("tailscaled-was --state={}/home/root/.local/var/lib/tailscale/tailscaled.state --socket=/run/tailscale/tailscaled.sock --port=41642", t.root)), "{log}");
    assert!(!log.lines().any(|l| l == "systemctl start tailscaled.service") && !t.at(hook).exists() && t.at("home/root/.homecloud/tailscale/was/tailscaled").exists(), "{log}");
    std::fs::remove_file(t.at("proc/123/exe")).unwrap();
    // where Tailscale was up, a new daemon that runs but does not come up again is not kept
    std::fs::write(t.at("up"), "").unwrap();
    let (code, said, log) = tailscale_try(&t, &dispatcher, &tailscale_stand_in(&t, "offline", &format!("rm -f \"{}/up\"", t.root)));
    assert_eq!(code, Some(1), "{said}\n{log}");
    assert!(said.ends_with("last=restored left=") && log.contains("--setenv=BEFORE=up"), "{said}\n{log}");
    // over Vellum's: a daemon that starts and dies after a moment is not called running
    let (code, said, _) = tailscale_try(&t, &dispatcher, &tailscale_stand_in(&t, "dies", &format!("(sleep 0.3; rm -f \"{}/tsrunning\") &", t.root)));
    assert_eq!(code, Some(1), "{said}");
    assert!(said.ends_with("last=restored left=") && !t.at(hook).exists(), "{said}");
    // one that systemd restarted under Restart=on-failure is not called running either
    let (code, said, _) = tailscale_try(&t, &dispatcher, &tailscale_stand_in(&t, "restarted", &format!("echo 1 > \"{}/restarts\"", t.root)));
    assert_eq!(code, Some(1), "{said}");
    assert!(said.ends_with("last=restored left="), "{said}");
    std::fs::remove_file(t.at("restarts")).unwrap();
    // one that holds, and comes up again where it was up, is kept, with its boot unit in place of Vellum's: the system
    // partition, read-only, is made writable for it and read-only again
    std::fs::create_dir_all(t.at("etc/systemd/system/multi-user.target.wants")).unwrap();
    std::fs::write(t.at("etc/systemd/system/multi-user.target.wants/tailscaled.service"), "Vellum's\n").unwrap();
    std::fs::write(t.at("proc/mounts"), "/dev/root / ext4 ro,relatime 0 0\n").unwrap();
    std::fs::write(t.at("log"), "").unwrap();
    std::fs::write(t.at("up"), "").unwrap();
    let (code, said, log) = tailscale_try(&t, &dispatcher, &tailscale_stand_in(&t, "holds", &format!(": > \"{}/up\"", t.root)));
    assert_eq!(code, Some(0), "{said}\n{log}");
    assert!(said.ends_with("last=running left=") && t.read("home/root/.homecloud/tailscale/bin/tailscaled").contains("# holds"), "{said}");
    assert!(!t.at("home/root/.homecloud/tailscale/bin.old").exists() && !t.at("home/root/.homecloud/tailscale/was").exists());
    let unit = t.read("etc/systemd/system/homecloud-tailscaled.service");
    assert!(unit.contains(&format!("ExecStart={}/home/root/.homecloud/tailscale/bin/tailscaled --state={}/home/root/.local/var/lib/tailscale/tailscaled.state --socket=/run/tailscale/tailscaled.sock --port=${{PORT}} $FLAGS\n", t.root, t.root)), "{unit}");
    assert!(unit.contains("Requires=home.mount\n") && unit.contains("WantedBy=multi-user.target\n"), "{unit}");
    assert!(t.at("etc/systemd/system/multi-user.target.wants/homecloud-tailscaled.service").exists() && !t.at("etc/systemd/system/multi-user.target.wants/tailscaled.service").exists());
    let rw = log.find("mount -o remount,rw /").expect(&log);
    assert!(log[rw..].contains("mount -o remount,ro /"), "the system partition read-only again: {log}");
    std::fs::remove_file(t.at("up")).unwrap();
    // an update of the link's own whose daemon never comes up: the programs that ran are moved back and started
    std::fs::write(t.at("log"), "").unwrap();
    let (code, said, log) = tailscale_try(&t, &dispatcher, &tailscale_stand_in(&t, "update", &format!("rm -f \"{}/tsrunning\"", t.root)));
    assert_eq!(code, Some(1), "{said}\n{log}");
    assert!(said.ends_with("version=1.104.5 active=active boot=yes last=restored left="), "{said}");
    assert!(t.read("home/root/.homecloud/tailscale/bin/tailscaled").contains("# holds") && t.at(hook).exists(), "the earlier programs run again: {log}");
    let tail = &log[log.find("tailscaled-update").expect(&log)..];
    assert!(tail.contains("tailscaled-holds --state=") && !tail.lines().any(|l| l == "systemctl start tailscaled.service"), "{log}");
    assert!(!t.at("home/root/.homecloud/tailscale/bin.old").exists());
    // on a Paper Pro, /etc's overlay is taken off for the write and mounted again with the options it had
    std::fs::create_dir_all(t.at("var/volatile/.etc-work")).unwrap();
    std::fs::write(t.at("proc/mounts"), "/dev/root / ext4 ro,relatime 0 0\noverlay /etc overlay rw,relatime,lowerdir=/etc,upperdir=/var/volatile/etc,workdir=/var/volatile/.etc-work,xino=off 0 0\n").unwrap();
    std::fs::remove_file(t.at("etc/systemd/system/homecloud-tailscaled.service")).unwrap();
    std::fs::write(t.at("log"), "").unwrap();
    let (code, said, log) = t.run("tailscale-setup repair");
    assert_eq!(code, Some(0), "{said}\n{log}");
    assert!(said.ends_with("boot=yes last=running left="), "{said}");
    let off = log.find("umount -R /etc").expect(&log);
    assert!(log[off..].contains("mount -t overlay overlay -o rw,relatime,lowerdir=/etc,upperdir=/var/volatile/etc,workdir=/var/volatile/.etc-work,xino=off /etc") && log[off..].contains("mount -o remount,ro /"), "{log}");
    // an overlay or a read-only remount that does not take is said, by name, and the daemon runs on
    for (fails, word) in [("overlayfails", "left=etc"), ("rofails", "left=root")] {
        std::fs::remove_file(t.at("etc/systemd/system/homecloud-tailscaled.service")).unwrap();
        std::fs::write(t.at(fails), "").unwrap();
        let (code, said, log) = t.run("tailscale-setup repair");
        assert_eq!(code, Some(1), "{said}\n{log}");
        assert!(said.ends_with(&format!("active=active boot=yes last=running {word}")), "{said}");
        std::fs::remove_file(t.at(fails)).unwrap();
    }
    std::fs::remove_dir_all(t.at("var/volatile")).unwrap();
    std::fs::write(t.at("proc/mounts"), "/dev/root / ext4 ro,relatime 0 0\n").unwrap();
    // a boot unit that cannot be written leaves the daemon that holds running, started by the hook, and says so
    std::fs::remove_file(t.at("etc/systemd/system/homecloud-tailscaled.service")).unwrap();
    std::fs::write(t.at("mountfails"), "").unwrap();
    let (code, said, log) = tailscale_try(&t, &dispatcher, &tailscale_stand_in(&t, "unbooted", ""));
    assert_eq!(code, Some(1), "{said}\n{log}");
    assert!(said.ends_with("active=active boot=no last=unbooted left="), "{said}");
    assert!(t.read("home/root/.homecloud/tailscale/bin/tailscaled").contains("# unbooted") && t.at(hook).exists());
}

#[test]
fn tailscale_that_did_not_hold_is_said_as_it_was() {
    let now = |last: &str| super::tailscale::Status { version: "1.104.5".into(), running: true, boot: true, last: last.into(), left: String::new() };
    match super::tailscale_done("install", now("restored")) {
        Err(LinkError::Failed(m)) => assert!(m.contains("what ran before runs again, as it was"), "{m}"),
        other => panic!("{other:?}"),
    }
    match super::tailscale_done("install", now("down")) {
        Err(LinkError::Failed(m)) => assert!(m.contains("off the tailnet"), "{m}"),
        other => panic!("{other:?}"),
    }
    assert!(super::tailscale_done("install", now("running")).is_ok());
    let left = super::tailscale::Status { left: "etc,root".into(), ..now("running") };
    match super::tailscale_done("repair", left) {
        Err(LinkError::Failed(m)) => assert!(m.contains("Tailscale 1.104.5 runs, but the tablet was not put back as it was: /etc is without its overlay, and the system partition is still writable. Restart the tablet once"), "{m}"),
        other => panic!("{other:?}"),
    }
}

/// Tailscale's programs are sent while the tablet's answer is read: a refusal before it reads them is said at once,
/// not after the send's limit, and a tablet that stops reading ends the send at the stall limit, with the step and
/// the bytes sent in the failure; the row reads the bytes sent while it runs.
#[tokio::test]
async fn tailscale_s_programs_refused_or_stalled_say_so_with_the_bytes_sent() {
    let data = tempfile::tempdir().unwrap();
    let links = Links::new(data.path());
    let (address, state) = tablet(host_key(1), "SSH-2.0-dropbear_2025.89", false).await;
    links.probe(DEVICE, &address).await.unwrap();
    confirm_link(&links, DEVICE, Secret::new(PASSWORD)).await.unwrap();
    // larger than an SSH window, so a send nobody reads waits for room
    super::tailscale::preload(&vec![7u8; 8 << 20]);
    state.lock().refuse_tailscale = Some("less than 200 MB free in /home/root");
    let started = std::time::Instant::now();
    let e = links.run(DEVICE, Action::InstallTailscale, &Input::default()).await.unwrap_err().to_string();
    assert!(started.elapsed() < Duration::from_secs(20) && e.contains("less than 200 MB free"), "{e} after {:?}", started.elapsed());
    state.lock().refuse_tailscale = None;
    state.lock().tailscale_stops_after = Some(1 << 20);
    let none = Input::default();
    let run = links.run(DEVICE, Action::InstallTailscale, &none);
    tokio::pin!(run);
    // while it sends, the bytes sent and of how many are known
    let mut seen = None;
    let e = loop {
        tokio::select! {
            r = &mut run => break r.unwrap_err().to_string(),
            _ = tokio::time::sleep(Duration::from_millis(200)) => seen = links.sent(DEVICE).or(seen),
        }
    };
    assert!(seen.is_some_and(|(n, of)| n > 0 && of == 8 << 20), "{seen:?}");
    assert!(e.contains("stopped taking") && e.contains("while Tailscale's programs were sent") && e.contains("of 8.4 MB"), "{e}");
    assert!(links.sent(DEVICE).is_none(), "nothing is said to be sent once it ends");
}
