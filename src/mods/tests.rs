//! The package manager against a fake index (`testdata/APKINDEX`, signed with a key made for these tests only, whose
//! private half was thrown away) and a fake tablet that answers the link's Vellum actions as the dispatcher does.

use super::index::{self, Package};
use super::resolve::World;
use super::tablet;
use super::*;
use crate::link::{LinkError, Output};
use std::collections::BTreeMap;

const TEXT: &str = include_str!("testdata/APKINDEX");
const SIGNED: &[u8] = include_bytes!("testdata/APKINDEX.tar.gz");
const TEST_KEY: &str = include_str!("testdata/test.rsa.pub");
const MOVE: &str = "reMarkable Chiappa";

fn packages() -> Vec<Package> {
    index::parse(TEXT)
}

fn installed(list: &[(&str, &str)]) -> BTreeMap<String, String> {
    list.iter().map(|(n, v)| (n.to_string(), v.to_string())).collect()
}

fn base() -> Vec<(&'static str, &'static str)> {
    vec![("vellum", "0.3.3-r0"), ("mount-utils", "1.2.0-r1"), ("remarkable-os", "3.29.1.0-r0"), ("rmppmove", "1.0.0-r0")]
}

fn world_of<'a>(p: &'a [Package], os: &str, have: &[(&str, &str)], world: &[&str]) -> World<'a> {
    World::new(p, os, MOVE, &installed(have), &world.iter().map(|s| s.to_string()).collect::<Vec<_>>())
}

fn steps(plan: &resolve::Plan) -> Vec<String> {
    plan.steps.iter().map(|s| format!("{} {} {}", s.verb, s.name, if s.to.is_empty() { &s.from } else { &s.to })).collect()
}

#[test]
fn the_signed_index_verifies_and_reads() {
    let p = index::verify(SIGNED, "test.rsa.pub", TEST_KEY).unwrap();
    assert_eq!(p.len(), packages().len());
    assert_eq!(p, packages());
    let appload = p.iter().find(|x| x.name == "appload" && x.version == "0.6.0-r2").unwrap();
    assert_eq!(appload.provides[0].name, "launcher");
    assert_eq!(appload.license, "GPL-3.0");
}

#[test]
fn an_index_that_does_not_verify_is_not_read() {
    // one byte of the signed part changed
    let mut bad = SIGNED.to_vec();
    let n = bad.len();
    bad[n - 20] ^= 1;
    assert!(index::verify(&bad, "test.rsa.pub", TEST_KEY).is_err());
    // signed by another key than the one asked for
    assert!(index::verify(SIGNED, index::KEY_NAME, index::KEY).unwrap_err().contains("not signed with"));
    // the right name, another key
    assert!(index::verify(SIGNED, "test.rsa.pub", index::KEY).unwrap_err().contains("does not verify"));
    assert!(index::verify(b"not a gzip file", "test.rsa.pub", TEST_KEY).is_err());
}

#[test]
fn vellums_key_is_the_one_pinned() {
    use sha2::Digest;
    assert_eq!(hex::encode(sha2::Sha256::digest(index::KEY.as_bytes())), index::KEY_SHA256);
}

#[test]
fn package_names_are_checked() {
    assert!(valid_name("qt-resource-rebuilder") && valid_name("zig-doc") && valid_name("a.b+c_d"));
    assert!(!valid_name("") && !valid_name("-rf") && !valid_name("a b") && !valid_name("a;b") && !valid_name("../x") && !valid_name(&"a".repeat(65)));
}

#[test]
fn an_install_brings_its_dependencies_in_order() {
    let p = packages();
    let w = world_of(&p, "3.29.1.0", &base(), &["vellum", "mount-utils"]);
    let plan = w.install("appload");
    assert!(plan.problems.is_empty(), "{:?}", plan.problems);
    assert_eq!(steps(&plan), ["add xovi 0.3.3-r3", "add xovi-extensions 19.0.1-r1", "add qt-resource-rebuilder 19.0.1-r1", "add appload 0.6.0-r2"]);
    assert_eq!(plan.steps[0].why, "xovi-extensions needs it");
    assert_eq!(plan.steps[3].why, "");
}

#[test]
fn the_newest_version_for_the_tablets_software_is_chosen() {
    let p = packages();
    let w = world_of(&p, "3.27.3.0", &base(), &[]);
    assert_eq!(w.install("appload").steps.last().unwrap().to, "0.5.3-r3");
    // too new for one, too old for the other
    let w = world_of(&p, "3.30.0.0", &base(), &[]);
    let plan = w.install("appload");
    assert_eq!(plan.problems, ["appload needs software 3.28 or later and before 3.30; the tablet has 3.30.0.0"]);
}

#[test]
fn a_package_not_for_this_tablet_says_why() {
    let p = packages();
    let w = world_of(&p, "3.29.1.0", &base(), &[]);
    assert_eq!(w.install("framebuffer-spy").problems, ["framebuffer-spy needs software before 3.29; the tablet has 3.29.1.0"]);
    assert_eq!(w.install("big-screen-mod").problems, ["big-screen-mod not for the Paper Pro Move"]);
    assert_eq!(w.install("nothing-of-the-kind").problems, ["Vellum does not offer nothing-of-the-kind"]);
}

#[test]
fn a_dependency_already_there_is_not_added_again() {
    let p = packages();
    let mut have = base();
    have.extend([("xovi", "0.3.3-r3"), ("xovi-extensions", "19.0.1-r1")]);
    let plan = world_of(&p, "3.29.1.0", &have, &[]).install("qt-resource-rebuilder");
    assert_eq!(steps(&plan), ["add qt-resource-rebuilder 19.0.1-r1"]);
    // too old: upgraded with it
    let mut have = base();
    have.push(("xovi", "0.3.1-r0"));
    let plan = world_of(&p, "3.29.1.0", &have, &[]).install("xovi-extensions");
    assert_eq!(steps(&plan), ["upgrade xovi 0.3.3-r3", "add xovi-extensions 19.0.1-r1"]);
}

#[test]
fn a_provided_name_is_met_by_a_package_that_provides_it() {
    let p = packages();
    let plan = world_of(&p, "3.29.1.0", &base(), &[]).install("launcherctl");
    assert!(plan.problems.is_empty(), "{:?}", plan.problems);
    assert!(steps(&plan).contains(&"add appload 0.6.0-r2".to_string()));
    assert_eq!(plan.steps.iter().find(|s| s.name == "appload").unwrap().why, "launcherctl needs it");
}

#[test]
fn packages_that_exclude_each_other_are_refused() {
    let p = packages();
    let mut have = base();
    have.extend([("xovi", "0.3.3-r3"), ("tripletap", "1.1.1-r1")]);
    let plan = world_of(&p, "3.29.1.0", &have, &[]).install("launcherctl");
    assert_eq!(plan.problems, ["launcherctl cannot be installed together with tripletap"]);
    // and the other way round
    let mut have = base();
    have.extend([("xovi", "0.3.3-r3"), ("xovi-extensions", "19.0.1-r1"), ("qt-resource-rebuilder", "19.0.1-r1"), ("appload", "0.6.0-r2"), ("launcherctl", "1.0.0-r0")]);
    let plan = world_of(&p, "3.29.1.0", &have, &[]).install("tripletap");
    assert_eq!(plan.problems, ["launcherctl cannot be installed together with tripletap"]);
}

#[test]
fn the_models_part_comes_by_itself() {
    let p = packages();
    let plan = world_of(&p, "3.29.1.0", &base(), &[]).install("vnsee-qtfb");
    assert_eq!(steps(&plan).last().unwrap(), "auto vnsee-qtfb-rmppm 1.1.0-r1");
    // not on another model
    let plan = World::new(&p, "3.29.1.0", "reMarkable Ferrari", &installed(&base()), &[]).install("vnsee-qtfb");
    assert!(!steps(&plan).iter().any(|s| s.starts_with("auto")));
}

fn appload_stack() -> Vec<(&'static str, &'static str)> {
    let mut have = base();
    have.extend([("xovi", "0.3.3-r3"), ("xovi-extensions", "19.0.1-r1"), ("qt-resource-rebuilder", "19.0.1-r1"), ("appload", "0.6.0-r2"), ("tripletap", "1.1.1-r1")]);
    have
}

#[test]
fn check_os_says_what_works_on_other_software() {
    let p = packages();
    let s = tablet::parse(&state_text(&appload_stack(), &["appload"], &[])).unwrap();
    let state = |os: &str, n: &str| {
        let rows = Manager::check_os(&p, &s, os);
        let r = rows.iter().find(|r| r["name"] == n).unwrap().clone();
        (r["state"].as_str().unwrap().to_string(), r["version"].as_str().unwrap().to_string())
    };
    assert_eq!(state("3.29.1.0", "appload"), ("works".into(), "0.6.0-r2".into()));
    assert_eq!(state("3.27.0.1", "appload"), ("other".into(), "0.5.3-r3".into()), "an older version fits older software");
    let rows = Manager::check_os(&p, &s, "3.31.0.1");
    let appload = rows.iter().find(|r| r["name"] == "appload").unwrap();
    assert_eq!(appload["state"], "none");
    assert!(appload["why"].as_str().unwrap().contains("needs software"), "{appload}");
    assert!(!rows.iter().any(|r| r["name"] == "remarkable-os" || r["name"] == "rmppmove"), "the system's own names are no rows");
}

#[test]
fn a_preview_lists_every_version_with_what_it_needs_of_the_tablet() {
    let p = packages();
    let s = tablet::parse(&state_text(&appload_stack(), &["appload"], &[])).unwrap();
    let v = Manager::versions(&p, &s, "appload").unwrap();
    let row = |i: usize, k: &str| v[i][k].clone();
    assert_eq!((row(0, "version"), row(1, "version")), (json!("0.6.0-r2"), json!("0.5.3-r3")), "newest first");
    assert_eq!(row(0, "os"), json!("3.28 or later and before 3.30"));
    assert_eq!((row(0, "fits"), row(0, "why")), (json!(true), json!("")));
    assert_eq!(row(1, "fits"), json!(false));
    assert!(row(1, "why").as_str().unwrap().starts_with("needs software 3.26 or later and before 3.28"), "{}", v[1]);
    assert_eq!((row(0, "size"), row(0, "built")), (json!(4400000), json!(1794954414)));
    // a model it is not for, in words
    let b = Manager::versions(&p, &s, "big-screen-mod").unwrap();
    assert_eq!((b[0]["models"].clone(), b[0]["notModels"].clone()), (json!([]), json!(["Paper Pro Move"])));
    assert_eq!(b[0]["fits"], json!(false));
    assert!(Manager::versions(&p, &s, "not-in-the-index").is_none());
}

#[test]
fn a_plan_says_whether_the_interface_has_to_start_again() {
    let p = packages();
    let w = world_of(&p, "3.29.1.0", &base(), &[]);
    let mut plan = w.install("appload");
    w.mark_restart(&mut plan);
    assert!(plan.restart, "appload loads into the interface through xovi");
    let bare: Vec<_> = base().into_iter().filter(|(n, _)| *n != "mount-utils").collect();
    let w0 = world_of(&p, "3.29.1.0", &bare, &[]);
    let mut plan = w0.install("mount-utils");
    w0.mark_restart(&mut plan);
    assert!(!plan.steps.is_empty() && !plan.restart, "a command-line tool needs no restart: {:?}", plan.steps);
    let w = world_of(&p, "3.29.1.0", &appload_stack(), &["appload"]);
    let mut plan = w.remove("appload");
    w.mark_restart(&mut plan);
    assert!(!plan.restart, "a removal starts nothing");
}

#[test]
fn a_removal_takes_what_needs_it_first() {
    let p = packages();
    let w = world_of(&p, "3.29.1.0", &appload_stack(), &["vellum", "mount-utils", "appload", "tripletap"]);
    let plan = w.remove("xovi");
    assert!(plan.problems.is_empty());
    let order: Vec<&str> = plan.steps.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(order.last(), Some(&"xovi"));
    let at = |n: &str| order.iter().position(|o| *o == n).unwrap();
    assert!(at("appload") < at("qt-resource-rebuilder") && at("qt-resource-rebuilder") < at("xovi-extensions") && at("xovi-extensions") < at("xovi"));
    assert!(at("tripletap") < at("xovi"));
    assert_eq!(plan.steps[at("xovi-extensions")].why, "it needs xovi");
    // a leaf goes alone, and what came only for it is said
    let plan = w.remove("appload");
    assert_eq!(steps(&plan), ["remove appload 0.6.0-r2"]);
    assert_eq!(plan.notes, ["Vellum also removes qt-resource-rebuilder, which nothing else needs", "Vellum also removes xovi-extensions, which nothing else needs"]);
    assert_eq!(plan.also, ["qt-resource-rebuilder", "xovi-extensions"], "and named as data, for what was shown to be checked");
}

/// Vellum's Tailscale is never offered: this server's own Server package replaces it. Installed, it is not in the
/// list, not updated with the rest, and not installed or updated by name.
#[test]
fn vellum_s_tailscale_is_not_offered() {
    let p = packages();
    let mut have = base();
    have.extend([("tailscale", "1.100.0-r0"), ("tailscale-tun", "1.100.0-r0"), ("xovi", "0.3.1-r0")]);
    let w = world_of(&p, "3.29.1.0", &have, &[]);
    assert_eq!(steps(&w.upgrade(None)), ["upgrade xovi 0.3.3-r3"], "Update all leaves it");
    assert!(w.upgrade(Some("tailscale")).problems[0].contains("this server installs its own Tailscale"));
    let w = world_of(&p, "3.29.1.0", &base(), &[]);
    assert!(w.install("tailscale").problems[0].contains("this server installs its own Tailscale"));
    assert!(w.install("tailscale-tun").steps.is_empty());
    let s = tablet::parse(&state_text(&have, &[], &[])).unwrap();
    let rows = Manager::rows(&p, &s);
    assert!(rows.iter().all(|r| r["name"] != "tailscale" && r["name"] != "tailscale-tun") && rows.iter().any(|r| r["name"] == "xovi"), "not in the list");
}

#[test]
fn vellum_itself_stays() {
    let p = packages();
    let w = world_of(&p, "3.29.1.0", &appload_stack(), &[]);
    assert_eq!(w.remove("vellum").problems, ["vellum is part of Vellum and stays"]);
    assert_eq!(w.remove("tailscale").problems, ["tailscale is not installed"]);
}

#[test]
fn upgrades_are_found_and_planned() {
    let p = packages();
    let mut have = base();
    have.extend([("xovi", "0.3.1-r0")]);
    let w = world_of(&p, "3.29.1.0", &have, &[]);
    assert_eq!(w.upgrade_of("xovi").map(|x| x.version.as_str()), Some("0.3.3-r3"));
    assert!(w.upgrade_of("mount-utils").is_none());
    assert_eq!(steps(&w.upgrade(None)), ["upgrade xovi 0.3.3-r3"]);
    assert_eq!(w.upgrade(Some("mount-utils")).problems, ["mount-utils is the newest version this tablet can take"]);
}

fn state_text(have: &[(&str, &str)], world: &[&str], files: &[&str]) -> String {
    let mut s = "homecloud-link vellum-state present=yes os=3.29.1.0 osver=3.29.1.0 arch=aarch64 machine=reMarkable_Chiappa reenable=unneeded\n".to_string();
    for (n, v) in have {
        s += &format!("installed {n} {v}\n");
    }
    for w in world {
        s += &format!("world {w}\n");
    }
    for f in files {
        s += &format!("{f}\n");
    }
    s
}

#[test]
fn the_tablets_state_is_read() {
    // sha1 of "abc": a9993e364706816aba3e25717850c26c9cd0d89d, as apk writes it: Q1qZk+NkcGgWq6PiVxeFDCbJzQ2J0=
    let text = state_text(&appload_stack(), &["appload", "tripletap>=1.0"], &[
        "file xovi Q1qZk+NkcGgWq6PiVxeFDCbJzQ2J0= a9993e364706816aba3e25717850c26c9cd0d89d home/root/xovi/xovi.so",
        "file appload Q1qZk+NkcGgWq6PiVxeFDCbJzQ2J0= 0000000000000000000000000000000000000000 home/root/xovi/extensions.d/appload.so",
        "file tripletap Q1qZk+NkcGgWq6PiVxeFDCbJzQ2J0= missing home/root/xovi-tripletap/main.sh",
        "file xovi-extensions Q1qZk+NkcGgWq6PiVxeFDCbJzQ2J0= a9993e364706816aba3e25717850c26c9cd0d89d",
        "file bad;name Q1x= missing",
    ]);
    let s = tablet::parse(&text).unwrap();
    assert!(s.present);
    assert_eq!(s.machine, "reMarkable Chiappa");
    assert_eq!(s.installed["appload"], "0.6.0-r2");
    assert_eq!(s.world, ["appload", "tripletap>=1.0"]);
    assert_eq!(s.changed.iter().collect::<Vec<_>>(), ["appload", "tripletap"]);
    assert!(tablet::parse("homecloud-link something else").is_none());
    let none = tablet::parse("homecloud-link vellum-state present=no os=3.29.1.0\n").unwrap();
    assert!(!none.present && none.installed.is_empty());
}

#[test]
fn rows_carry_the_four_states() {
    let p = packages();
    let have: Vec<_> = appload_stack().into_iter().map(|(n, v)| if n == "xovi" { (n, "0.3.1-r0") } else { (n, v) }).collect();
    let mut s = tablet::parse(&state_text(&have, &["appload"], &[])).unwrap();
    s.changed.insert("tripletap".into());
    let rows = Manager::rows(&p, &s);
    let row = |n: &str| rows.iter().find(|r| r["name"] == n).unwrap().clone();
    assert_eq!(row("appload")["state"], "installed");
    assert_eq!(row("xovi")["state"], "update");
    assert_eq!(row("xovi")["version"], "0.3.3-r3");
    assert_eq!(row("xovi")["installed"], "0.3.1-r0");
    assert_eq!(row("tripletap")["state"], "changed");
    assert_eq!(row("launcherctl")["state"], "none");
    assert_eq!(row("launcherctl")["notWith"], json!(["tripletap"]));
    assert_eq!(row("appload")["needs"], json!(["qt-resource-rebuilder"]));
    assert_eq!(row("framebuffer-spy")["fits"], false);
    assert_eq!(row("framebuffer-spy")["why"], "needs software before 3.29; the tablet has 3.29.1.0");
    assert_eq!(row("vellum")["kept"], true);
    // the system's own names are no rows
    assert!(!rows.iter().any(|r| r["name"] == "remarkable-os" || r["name"] == "rmppmove"));
}

#[test]
fn a_writing_actions_answer_is_read() {
    let out = |code, stdout: &str| Output { code: Some(code), data: Vec::new(), stdout: stdout.into(), stderr: "homecloud-link: why".into() };
    assert_eq!(tablet::outcome(&out(0, "(1/1) Installing x (1.0)\nOK\nhomecloud-link vellum vellum-add x code=0 ui=started\n")).unwrap(), (0, "started".to_string(), String::new(), vec!["(1/1) Installing x (1.0)".to_string(), "OK".to_string()]));
    assert_eq!(tablet::outcome(&out(0, "ERROR: unable to select packages\nhomecloud-link vellum vellum-add x code=1\n")).unwrap().0, 1);
    assert!(tablet::outcome(&out(5, "")).unwrap_err().contains("another Vellum action"));
    assert!(tablet::outcome(&out(6, "")).unwrap_err().contains("not installed"));
    assert_eq!(tablet::outcome(&out(2, "")).unwrap_err(), "the tablet did not run Vellum: why");
    // no last line: not run
    assert!(tablet::outcome(&out(0, "something")).is_err());
}

/// A tablet with Vellum, answering the link's Vellum actions; installs as the fake index's resolver says apk would.
struct Fake {
    have: Mutex<Vec<(String, String)>>,
    world: Mutex<Vec<String>>,
    calls: Mutex<Vec<String>>,
    /// the writing actions the start guard lets through before it holds one back, and what it says then on stdout
    guard: Mutex<Option<(usize, String)>>,
    /// how long each writing action takes, in milliseconds
    slow: Mutex<u64>,
}

impl Fake {
    fn new(have: &[(&str, &str)], world: &[&str]) -> Arc<Fake> {
        Arc::new(Fake {
            have: Mutex::new(have.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()),
            world: Mutex::new(world.iter().map(|s| s.to_string()).collect()),
            calls: Mutex::new(Vec::new()),
            guard: Mutex::new(None),
            slow: Mutex::new(0),
        })
    }

    /// The start guard lets `n` writing actions through, then holds them back saying `said` on stdout.
    fn guard_after(&self, n: usize, said: &str) {
        *self.guard.lock().unwrap() = Some((n, said.to_string()));
    }

    fn answer(&self, action: &str, arg: &str) -> Output {
        self.calls.lock().unwrap().push(format!("{action} {arg}"));
        let have: Vec<(String, String)> = self.have.lock().unwrap().clone();
        let pairs: Vec<(&str, &str)> = have.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
        let world: Vec<String> = self.world.lock().unwrap().clone();
        let ok = |lines: &str, code: i32| Output { code: Some(0), data: Vec::new(), stdout: format!("{lines}homecloud-link vellum {action} {arg} code={code} ui=running\n"), stderr: String::new() };
        let p = packages();
        let w = World::new(&p, "3.29.1.0", MOVE, &installed(&pairs), &world);
        if action != tablet::STATE {
            if let Some((left, said)) = self.guard.lock().unwrap().as_mut() {
                if *left == 0 {
                    return Output {
                        code: Some(4),
                        data: Vec::new(),
                        stdout: said.clone(),
                        stderr: "homecloud-link: the interface was started 2 times in the last 10 minutes; try again later\n".into(),
                    };
                }
                *left -= 1;
            }
        }
        match action {
            tablet::STATE => {
                let wr: Vec<&str> = world.iter().map(String::as_str).collect();
                Output { code: Some(0), data: Vec::new(), stdout: state_text(&pairs, &wr, &[]), stderr: String::new() }
            }
            tablet::ADD | tablet::UPGRADE => {
                let plan = if action == tablet::ADD { w.install(arg) } else { w.upgrade(if arg == "all" { None } else { Some(arg) }) };
                if !plan.problems.is_empty() {
                    return ok("ERROR: unable to select packages\n", 1);
                }
                let mut h = self.have.lock().unwrap();
                for s in &plan.steps {
                    h.retain(|(n, _)| n != &s.name);
                    h.push((s.name.clone(), s.to.clone()));
                }
                if action == tablet::ADD {
                    self.world.lock().unwrap().push(arg.to_string());
                }
                ok(&format!("(1/{0}) Installing {arg}\nOK: {0} packages\n", plan.steps.len()), 0)
            }
            tablet::DEL if arg.contains(',') => {
                // one action for several: each one's removal takes only what is named
                let names: Vec<&str> = arg.split(',').collect();
                if let Some(n) = names.iter().find(|n| w.remove(n).steps.iter().any(|s| !names.contains(&s.name.as_str()))) {
                    return ok(&format!("ERROR: {n} is still needed\n"), 1);
                }
                self.have.lock().unwrap().retain(|(n, _)| !names.contains(&n.as_str()));
                self.world.lock().unwrap().retain(|n| !names.contains(&n.as_str()));
                ok(&format!("(1/{}) Purging {}\n", names.len(), names[0]), 0)
            }
            tablet::DEL => {
                if !w.remove(arg).steps.last().is_some_and(|s| s.name == arg) || w.remove(arg).steps.len() > 1 {
                    return ok(&format!("ERROR: {arg} is still needed\n"), 1);
                }
                self.have.lock().unwrap().retain(|(n, _)| n != arg);
                self.world.lock().unwrap().retain(|n| n != arg);
                ok(&format!("(1/1) Purging {arg}\n"), 0)
            }
            _ => Output { code: Some(2), data: Vec::new(), stdout: String::new(), stderr: "homecloud-link: not an action of the link".into() },
        }
    }
}

fn manager(fake: Arc<Fake>) -> (Arc<Manager>, tempdir::Dir) {
    manager_of(fake, true)
}

/// With `joined` false, the link of an older dispatcher: several names in one removal are refused before anything runs.
fn manager_of(fake: Arc<Fake>, joined: bool) -> (Arc<Manager>, tempdir::Dir) {
    let dir = tempdir::Dir::new();
    std::fs::create_dir_all(dir.0.join("mods")).unwrap();
    std::fs::write(dir.0.join("mods/APKINDEX-aarch64.tar.gz"), SIGNED).unwrap();
    let runner: Runner = Arc::new(move |_device, action, arg| {
        let fake = fake.clone();
        Box::pin(async move {
            if !joined && arg.contains(',') {
                return Err(LinkError::Outdated);
            }
            let slow = *fake.slow.lock().unwrap();
            if action != tablet::STATE && slow > 0 {
                tokio::time::sleep(std::time::Duration::from_millis(slow)).await;
            }
            Ok::<_, LinkError>(fake.answer(action, &arg))
        })
    });
    // an address that answers nothing: the index kept here is the one used
    let m = Manager::with_index(&dir.0, runner, "http://127.0.0.1:9", ("test.rsa.pub", TEST_KEY));
    // the server's checks: "owner" may run actions on any tablet, whose dispatcher waits for its guard
    m.set_checks(checks(|by, _| (by != "owner").then(|| "the account that asked is no longer an administrator".to_string()), crate::link::CRASH_GUARD_DISPATCHER));
    (m, dir)
}

fn checks(gate: impl Fn(&str, &str) -> Option<String> + Send + Sync + 'static, dispatcher: u32) -> Checks {
    Checks { gate: Arc::new(gate), dispatcher: Arc::new(move |_| dispatcher) }
}

mod tempdir {
    pub struct Dir(pub std::path::PathBuf);
    impl Dir {
        pub fn new() -> Dir {
            let p = std::env::temp_dir().join(format!("rmfakecloud-mods-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&p).unwrap();
            Dir(p)
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

#[tokio::test]
async fn an_install_runs_one_named_action_and_says_what_changed() {
    let fake = Fake::new(&base(), &["vellum", "mount-utils"]);
    let (m, _dir) = manager(fake.clone());
    let (plan, _) = m.plan("dev1", "add", "appload").await.unwrap();
    assert_eq!(plan.steps.len(), 4);
    let r = m.act("dev1", "add", "appload").await.unwrap();
    assert_eq!(r["ok"], true, "{r}");
    assert_eq!(r["restart"], true);
    assert_eq!(r["ui"], "running");
    assert_eq!(r["changed"].as_array().unwrap().len(), 4);
    let calls = fake.calls.lock().unwrap().clone();
    assert_eq!(calls.iter().filter(|c| !c.starts_with(tablet::STATE)).collect::<Vec<_>>(), ["vellum-add appload"]);
    // what the tablet has is kept, and counts its upgrades
    let kept = m.tablet("dev1").unwrap();
    assert_eq!(kept.installed["appload"], "0.6.0-r2");
    assert_eq!(m.upgrades(&kept), 0);
}

#[tokio::test]
async fn a_removal_runs_one_action_per_package_in_order() {
    let fake = Fake::new(&appload_stack(), &["vellum", "mount-utils", "appload", "tripletap"]);
    let (m, _dir) = manager(fake.clone());
    let r = m.act("dev1", "remove", "xovi-extensions").await.unwrap();
    assert_eq!(r["ok"], true, "{r}");
    let calls: Vec<String> = fake.calls.lock().unwrap().iter().filter(|c| c.starts_with(tablet::DEL)).cloned().collect();
    assert_eq!(calls, ["vellum-del appload,qt-resource-rebuilder,xovi-extensions"], "one action, dependants first");
    assert!(m.tablet("dev1").unwrap().installed.contains_key("xovi"));
}

#[tokio::test]
async fn several_removals_are_one_plan_and_run_in_order() {
    let fake = Fake::new(&appload_stack(), &["vellum", "mount-utils", "appload", "tripletap"]);
    let (m, _dir) = manager(fake.clone());
    let (plan, _) = m.plan("dev1", "remove", "appload,tripletap,appload").await.unwrap();
    assert_eq!(steps(&plan), ["remove appload 0.6.0-r2", "remove tripletap 1.1.1-r1"]);
    let r = m.act("dev1", "remove", "appload,tripletap").await.unwrap();
    assert_eq!(r["ok"], true, "{r}");
    let calls: Vec<String> = fake.calls.lock().unwrap().iter().filter(|c| c.starts_with(tablet::DEL)).cloned().collect();
    assert_eq!(calls, ["vellum-del appload,tripletap"]);
    // an older dispatcher: one action each, in the plan's order
    let fake = Fake::new(&appload_stack(), &["vellum", "mount-utils", "appload", "tripletap"]);
    let (m, _dir2) = manager_of(fake.clone(), false);
    assert_eq!(m.act("dev1", "remove", "appload,tripletap").await.unwrap()["ok"], true);
    let calls: Vec<String> = fake.calls.lock().unwrap().iter().filter(|c| c.starts_with(tablet::DEL)).cloned().collect();
    assert_eq!(calls, ["vellum-del appload", "vellum-del tripletap"]);
    // a problem of one stops them all
    let (plan, _) = m.plan("dev1", "remove", "xovi,vellum").await.unwrap();
    assert_eq!(plan.problems, ["vellum is part of Vellum and stays"]);
}

#[test]
fn several_names_are_for_a_removal_only() {
    assert_eq!(Manager::names("remove", "a,b,a").unwrap(), ["a", "b"]);
    assert_eq!(Manager::names("upgrade", "all").unwrap(), ["all"]);
    assert!(Manager::names("add", "a,b").is_err() && Manager::names("remove", "a,,b").is_err() && Manager::names("remove", "a;b").is_err());
    let many: Vec<String> = (0..=MOST_NAMES).map(|i| format!("p{i}")).collect();
    assert!(Manager::names("remove", &many.join(",")).unwrap_err().contains("at most"));
}

#[test]
fn the_start_guard_says_when_it_clears() {
    let out = |code, stdout: &str, stderr: &str| Output {
        code: Some(code),
        data: Vec::new(),
        stdout: stdout.into(),
        stderr: stderr.into(),
    };
    let said = "homecloud-link: the interface was started 3 times in the last 10 minutes; try again later\n";
    let w = tablet::held_back(&out(4, "homecloud-link starts count=3 clear-in=401\n", said)).unwrap();
    assert_eq!((w.count, w.clear_in, w.seconds(), w.when().as_str()), (3, Some(401), 401, "in 7 minutes"));
    // an older dispatcher says no time: at most the window
    let w = tablet::held_back(&out(4, "", said)).unwrap();
    assert_eq!((w.clear_in, w.seconds(), w.when().as_str()), (None, 600, "in up to 10 minutes"));
    assert_eq!(tablet::held_back(&out(4, "homecloud-link starts count=2 clear-in=30\n", said)).unwrap().when(), "in a minute");
    // a time past the window is not believed
    assert_eq!(tablet::held_back(&out(4, "homecloud-link starts count=2 clear-in=9000\n", said)).unwrap().clear_in, None);
    // another refusal is not the guard
    assert!(tablet::held_back(&out(4, "", "homecloud-link: the Vellum unit ended without saying how")).is_none());
    assert!(tablet::held_back(&out(0, "", said)).is_none());
    // vellum-state says it too, before anything is pressed
    let s = tablet::parse("homecloud-link vellum-state present=yes os=3.29.1.0\nhomecloud-link starts count=2 clear-in=120\n").unwrap();
    assert!(!s.starts_clear_at.is_empty());
    assert!(tablet::parse("homecloud-link vellum-state present=yes os=3.29.1.0\nhomecloud-link starts count=1 clear-in=0\n")
        .unwrap()
        .starts_clear_at
        .is_empty());
}

#[tokio::test]
async fn a_held_back_removal_says_when_and_what_is_left() {
    let fake = Fake::new(&appload_stack(), &["vellum", "mount-utils", "appload", "tripletap"]);
    fake.guard_after(1, "homecloud-link starts count=2 clear-in=401\n");
    let (m, _dir) = manager_of(fake.clone(), false);
    let r = m.act("dev1", "remove", "appload,tripletap").await.unwrap();
    assert_eq!(r["ok"], false);
    assert_eq!(r["held"], json!({"verb": "remove", "names": ["tripletap"], "seconds": 401, "exact": true, "queueable": true}));
    let error = r["error"].as_str().unwrap();
    assert!(error.starts_with("Removed appload. ") && error.ends_with("try again in 7 minutes."), "{error}");
    assert!(!m.tablet("dev1").unwrap().installed.contains_key("appload"));
}

#[tokio::test]
async fn a_held_back_update_all_waits_as_one_action() {
    let mut have = base();
    have.push(("xovi", "0.3.1-r0"));
    let fake = Fake::new(&have, &["xovi"]);
    fake.guard_after(0, "homecloud-link starts count=3 clear-in=90\n");
    let (m, _dir) = manager(fake.clone());
    let (plan, _) = m.plan("dev1", "upgrade", "all").await.unwrap();
    assert_eq!(steps(&plan), ["upgrade xovi 0.3.3-r3"]);
    let r = m.act("dev1", "upgrade", "all").await.unwrap();
    assert_eq!(r["held"], json!({"verb": "upgrade", "names": ["all"], "seconds": 90, "exact": true, "queueable": true}), "{r}");
    assert!(r["error"].as_str().unwrap().ends_with("try again in 2 minutes."), "{r}");
    let q = m.queue("dev1", "upgrade", vec!["all".into()], 90, "owner").unwrap();
    assert_eq!(q.names, ["all"]);
    assert!(m.unqueue("dev1").is_some());
}

#[tokio::test]
async fn a_queued_action_runs_once_the_guard_lets_it_and_can_be_cancelled() {
    let fake = Fake::new(&appload_stack(), &["vellum", "mount-utils", "appload", "tripletap"]);
    let (m, _dir) = manager(fake.clone());
    let q = m.queue("dev1", "remove", vec!["appload".into()], 1, "owner").unwrap();
    assert_eq!((q.verb.as_str(), q.names.as_slice()), ("remove", &["appload".to_string()][..]));
    assert!(m.queued("dev1").is_some());
    // cancelled: it never runs
    m.queue("dev2", "remove", vec!["tripletap".into()], 1, "owner").unwrap();
    assert!(m.unqueue("dev2") == Some(false) && m.unqueue("dev2").is_none());
    let mut result = None;
    for _ in 0..100 {
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        result = m.take_queue_result("dev1");
        if result.is_some() {
            break;
        }
    }
    let r = result.expect("the queued action ran");
    assert_eq!((r["ok"].as_bool(), r["names"].clone()), (Some(true), json!(["appload"])), "{r}");
    assert!(m.queued("dev1").is_none() && m.take_queue_result("dev1").is_none(), "the result is said once");
    let dels: Vec<String> = fake.calls.lock().unwrap().iter().filter(|c| c.starts_with(tablet::DEL)).cloned().collect();
    assert_eq!(dels, ["vellum-del appload"]);
    // held back again: it waits again, with what is left
    fake.guard_after(0, "homecloud-link starts count=2 clear-in=1\n");
    let first = m.queue("dev1", "remove", vec!["tripletap".into()], 1, "owner").unwrap();
    let mut again = None;
    for _ in 0..200 {
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        again = m.queued("dev1").filter(|q| q.at != first.at || q.tries > 0);
        if again.is_some() {
            break;
        }
    }
    let again = again.unwrap_or_else(|| panic!("it waits again: {:?}", m.take_queue_result("dev1")));
    assert_eq!(again.names, ["tripletap"]);
    assert!(m.unqueue("dev1").is_some());
    assert!(m.queue("dev1", "add", vec!["a".into(), "b".into()], 1, "owner").is_err());
}

/// Waits up to 5 s for `f` to hold.
async fn until(f: impl Fn() -> bool) -> bool {
    for _ in 0..100 {
        if f() {
            return true;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    false
}

fn dels(fake: &Fake) -> Vec<String> {
    fake.calls.lock().unwrap().iter().filter(|c| c.starts_with(tablet::DEL)).cloned().collect()
}

#[tokio::test]
async fn a_queued_action_is_checked_again_when_it_comes_due() {
    let fake = Fake::new(&appload_stack(), &["vellum", "mount-utils", "appload", "tripletap"]);
    let (m, _dir) = manager(fake.clone());
    // queued by an administrator who is no longer one when it comes due: not run, and the page says why
    m.queue("dev1", "remove", vec!["appload".into()], 1, "former").unwrap();
    assert!(until(|| m.queued("dev1").is_none()).await);
    let r = m.take_queue_result("dev1").expect("a line for the page");
    assert_eq!(r["error"], "Not run: the account that asked is no longer an administrator.", "{r}");
    // a tablet unpaired or unlinked meanwhile: the same
    m.set_checks(checks(|_, device| (device == "dev1").then(|| "the tablet is no longer paired and linked to that account".to_string()), crate::link::CRASH_GUARD_DISPATCHER));
    m.queue("dev1", "remove", vec!["appload".into()], 1, "owner").unwrap();
    assert!(until(|| m.queued("dev1").is_none()).await);
    assert_eq!(m.take_queue_result("dev1").unwrap()["error"], "Not run: the tablet is no longer paired and linked to that account.");
    assert!(dels(&fake).is_empty(), "nothing ran on the tablet");
}

#[tokio::test]
async fn a_cancel_while_a_try_runs_stops_what_comes_after_it() {
    let fake = Fake::new(&appload_stack(), &["vellum", "mount-utils", "appload", "tripletap"]);
    fake.guard_after(0, "homecloud-link starts count=2 clear-in=1\n");
    *fake.slow.lock().unwrap() = 800;
    let (m, _dir) = manager(fake.clone());
    m.queue("dev1", "remove", vec!["appload".into()], 1, "owner").unwrap();
    assert!(until(|| m.queued("dev1").is_some_and(|q| q.running)).await, "the try runs, and stays listed as running");
    assert_eq!(m.unqueue("dev1"), Some(true), "Cancel says the try runs now");
    // the try is held back again, and would wait again: the Cancel wins
    assert!(until(|| m.take_queue_result("dev1").is_some()).await);
    tokio::time::sleep(std::time::Duration::from_millis(2500)).await;
    assert!(m.queued("dev1").is_none(), "nothing waits after a Cancel");
    assert_eq!(dels(&fake).len(), 1, "one try, none after it");
}

#[tokio::test]
async fn a_newer_request_is_never_overwritten_by_an_older_retry() {
    let fake = Fake::new(&appload_stack(), &["vellum", "mount-utils", "appload", "tripletap"]);
    fake.guard_after(0, "homecloud-link starts count=2 clear-in=1\n");
    *fake.slow.lock().unwrap() = 800;
    let (m, _dir) = manager(fake.clone());
    m.queue("dev1", "remove", vec!["appload".into()], 1, "owner").unwrap();
    assert!(until(|| m.queued("dev1").is_some_and(|q| q.running)).await);
    // asked again while the old try runs: the newest request is the one that waits
    let newer = m.queue("dev1", "remove", vec!["tripletap".into()], 300, "owner").unwrap();
    assert!(until(|| m.take_queue_result("dev1").is_some()).await, "the old try ends");
    let waiting = m.queued("dev1").unwrap();
    assert_eq!((waiting.names.clone(), waiting.at.clone()), (vec!["tripletap".to_string()], newer.at), "the old try's retry is dropped");
    assert!(m.unqueue("dev1").is_some());
}

#[tokio::test]
async fn nothing_waits_for_a_guard_the_server_cannot_trust() {
    let fake = Fake::new(&appload_stack(), &["vellum", "mount-utils", "appload", "tripletap"]);
    fake.guard_after(0, "homecloud-link starts count=2 clear-in=200\n");
    let (m, _dir) = manager(fake.clone());
    m.set_checks(checks(|_, _| None, 40));
    // the answer says when to try again, and that Run it then is not offered
    let r = m.act("dev1", "remove", "appload").await.unwrap();
    assert_eq!(r["held"]["queueable"], false, "{r}");
    assert!(r["error"].as_str().unwrap().ends_with("try again in 4 minutes."), "{r}");
    assert!(m.queue("dev1", "remove", vec!["appload".into()], 200, "owner").unwrap_err().contains("cannot wait"));
    assert!(m.queued("dev1").is_none());
}

#[tokio::test]
async fn a_refused_plan_runs_nothing() {
    let fake = Fake::new(&base(), &[]);
    let (m, _dir) = manager(fake.clone());
    assert_eq!(m.act("dev1", "add", "framebuffer-spy").await.unwrap_err(), "framebuffer-spy needs software before 3.29; the tablet has 3.29.1.0");
    assert!(m.act("dev1", "add", "bad;name").await.is_err());
    assert!(m.act("dev1", "fly", "xovi").await.is_err());
    assert!(fake.calls.lock().unwrap().iter().all(|c| c.starts_with(tablet::STATE)));
}

#[tokio::test]
async fn an_upgrade_runs_and_a_failure_says_why() {
    let mut have = base();
    have.push(("xovi", "0.3.1-r0"));
    let fake = Fake::new(&have, &["xovi"]);
    let (m, _dir) = manager(fake.clone());
    assert_eq!(m.upgrades(&m.read("dev1").await.unwrap()), 1);
    let r = m.act("dev1", "upgrade", "all").await.unwrap();
    assert_eq!(r["ok"], true, "{r}");
    assert_eq!(r["changed"], json!([{"name": "xovi", "from": "0.3.1-r0", "to": "0.3.3-r3"}]));
    // a Vellum that fails: its error lines come back
    let failing: Runner = Arc::new(move |_d, action, arg| {
        let fake = fake.clone();
        Box::pin(async move {
            if action == tablet::STATE {
                return Ok(fake.answer(action, &arg));
            }
            Ok(Output { code: Some(0), data: Vec::new(), stdout: format!("fetch failed\nERROR: network error\nhomecloud-link vellum {action} {arg} code=1 ui=running\n"), stderr: String::new() })
        })
    });
    let dir = tempdir::Dir::new();
    std::fs::create_dir_all(dir.0.join("mods")).unwrap();
    std::fs::write(dir.0.join("mods/APKINDEX-aarch64.tar.gz"), SIGNED).unwrap();
    let m = Manager::with_index(&dir.0, failing, "http://127.0.0.1:9", ("test.rsa.pub", TEST_KEY));
    let r = m.act("dev1", "add", "tripletap").await.unwrap();
    assert_eq!(r["ok"], false);
    assert_eq!(r["error"], "Could not install tripletap: Vellum ended with exit code 1.");
    assert_eq!(r["lines"], json!(["ERROR: network error"]));
}

#[tokio::test]
async fn a_take_back_that_failed_is_said() {
    let have = base();
    let fake = Fake::new(&have, &[]);
    // the tablet took the add back and that failed, and the interface was not started a 5th time
    let runner: Runner = Arc::new(move |_d, action, arg| {
        let fake = fake.clone();
        Box::pin(async move {
            if action == tablet::STATE {
                return Ok(fake.answer(action, &arg));
            }
            Ok(Output { code: Some(0), data: Vec::new(), stdout: format!("homecloud-link: the interface did not settle after {action} {arg}; it is taken back\nhomecloud-link vellum {action} {arg} code=7 ui=held back=failed\n"), stderr: String::new() })
        })
    });
    let dir = tempdir::Dir::new();
    std::fs::create_dir_all(dir.0.join("mods")).unwrap();
    std::fs::write(dir.0.join("mods/APKINDEX-aarch64.tar.gz"), SIGNED).unwrap();
    let m = Manager::with_index(&dir.0, runner, "http://127.0.0.1:9", ("test.rsa.pub", TEST_KEY));
    let r = m.act("dev1", "add", "xovi").await.unwrap();
    assert_eq!(r["ok"], false);
    let e = r["error"].as_str().unwrap();
    assert!(e.contains("taking it back failed: the tablet's packages are not as they were") && e.contains("5th start in 10 minutes"), "{e}");
    assert!(e.starts_with("Could not install xovi: the tablet's interface did not keep running with it,"), "the reason the tablet gave: {e}");
    assert_eq!(r["ui"], "held");
}

#[tokio::test]
async fn one_action_at_a_time_per_tablet() {
    let (m, _dir) = manager(Fake::new(&base(), &[]));
    let held = m.hold("dev1").unwrap();
    assert!(m.act("dev1", "add", "xovi").await.unwrap_err().contains("another package action"));
    assert!(m.hold("dev2").is_some());
    drop(held);
    assert_eq!(m.act("dev1", "add", "xovi").await.unwrap()["ok"], true);
}

#[test]
fn settings_are_kept() {
    let (m, dir) = manager(Fake::new(&base(), &[]));
    assert!(!m.settings().added);
    m.change(|s| {
        s.added = true;
        s.auto_check = true;
    })
    .unwrap();
    let again = Manager::with_index(&dir.0, m.runner.clone(), "http://127.0.0.1:9", ("test.rsa.pub", TEST_KEY));
    assert!(again.settings().added && again.settings().auto_check);
    // the kept index is verified again as it is read; one that does not verify is not used
    std::fs::write(dir.0.join("mods/APKINDEX-aarch64.tar.gz"), b"changed").unwrap();
    let again = Manager::with_index(&dir.0, m.runner.clone(), "http://127.0.0.1:9", ("test.rsa.pub", TEST_KEY));
    assert!(again.packages("aarch64").is_none());
}

#[test]
fn an_older_index_is_not_taken() {
    let kept = index::parse(TEXT);
    assert!(kept.iter().all(|p| p.built > 0), "the build times are read");
    assert_eq!(index::older_than(&kept, &kept), None);
    // built earlier than what was read before: a replay
    let earlier: Vec<_> = kept.iter().cloned().map(|mut p| { p.built -= 1_000_000; p }).collect();
    assert!(index::older_than(&earlier, &kept).is_some());
    // the same build times, but a package's newest version gone back
    let mut downgraded = kept.clone();
    let name = downgraded[0].name.clone();
    for p in downgraded.iter_mut().filter(|p| p.name == name) {
        p.version = "0.0.1-r0".into();
    }
    assert!(index::older_than(&downgraded, &kept).unwrap().contains(&name));
    // a newer index with a package more, or one fewer, is taken
    let mut newer = kept.clone();
    newer.retain(|p| p.name != name);
    assert_eq!(index::older_than(&newer, &kept), None);
}

/// An endless answer is cut at the cap and refused; one within it is read whole.
#[tokio::test]
async fn the_index_download_stops_at_its_cap() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((mut sock, _)) = listener.accept().await {
            tokio::spawn(async move {
                let mut req = [0u8; 1024];
                let n = sock.read(&mut req).await.unwrap_or(0);
                let endless = String::from_utf8_lossy(&req[..n]).contains("endless");
                if endless {
                    // no length: chunks for as long as the reader takes them
                    let _ = sock.write_all(b"HTTP/1.1 200 OK\r\nconnection: close\r\n\r\n").await;
                    let block = vec![0u8; 64 * 1024];
                    while sock.write_all(&block).await.is_ok() {}
                } else {
                    let _ = sock.write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 5\r\nconnection: close\r\n\r\nhello").await;
                }
            });
        }
    });
    let err = index::read_capped(&format!("http://{addr}/endless"), 1 << 20).await.unwrap_err();
    assert!(err.to_string().contains("larger than"), "{err}");
    assert_eq!(index::read_capped(&format!("http://{addr}/small"), 1 << 20).await.unwrap(), b"hello");
}

/// The link's view of the pieces: none of them on the tablet, or the ones named installed.
fn pieces(current: &[&str]) -> BTreeMap<&'static str, crate::link::pieces::Piece> {
    let none: BTreeMap<String, String> = ["homecloud", "pairing", "installer", "tripletap", "rmobsidian", "rmpaprika", "sidebar", "converter"].iter().map(|k| (k.to_string(), "none".to_string())).collect();
    let mut states = crate::link::pieces::states(&none, crate::link::CURRENT_DISPATCHER);
    // the converter as on an image that has it to offer
    let mut converter = states["tripletap"].clone();
    converter.state = "none";
    states.entry("converter").or_insert(converter);
    for name in current {
        if let Some(p) = states.get_mut(*name) {
            p.state = "current";
        }
    }
    states
}

#[test]
fn an_item_brings_the_vellum_packages_it_needs() {
    let p = packages();
    let w = world_of(&p, "3.29.1.0", &base(), &[]);
    let sel = items::select(&w, &pieces(&[]), &["homecloud-converter".to_string()], false);
    assert!(sel.plan.problems.is_empty(), "{:?}", sel.plan.problems);
    assert_eq!(sel.vellum, ["xovi", "qt-resource-rebuilder"]);
    assert_eq!(sel.items.iter().map(|i| i.name).collect::<Vec<_>>(), ["homecloud-converter"]);
    let names: Vec<&str> = sel.plan.steps.iter().map(|s| s.name.as_str()).collect();
    for n in ["xovi", "qt-resource-rebuilder"] {
        assert_eq!(names.iter().filter(|x| **x == n).count(), 1, "{n} once in {names:?}");
    }
    assert!(sel.plan.steps.iter().any(|s| s.name == "qt-resource-rebuilder" && s.why == "Convert needs it"), "{:?}", sel.plan.steps);
    // a mod that loads into the interface recommends triple-tap, ticked the first time; answered, it is still
    // recommended, left for the owner to tick; on a tablet with triple-tap it is not
    assert!(sel.offer_tripletap && sel.tripletap_ticked);
    let again = items::select(&w, &pieces(&[]), &["homecloud-converter".to_string()], true);
    assert!(again.offer_tripletap && !again.tripletap_ticked);
    assert!(!items::select(&w, &pieces(&["tripletap"]), &["homecloud-converter".to_string()], false).offer_tripletap);
    // a Vellum package that loads into the interface recommends it too
    let sel = items::select(&w, &pieces(&[]), &["appload".to_string()], true);
    assert!(sel.offer_tripletap, "{sel:?}");
}

#[test]
fn several_names_make_one_plan() {
    let p = packages();
    let have = [base(), vec![("xovi", "0.3.3-r3")]].concat();
    let w = world_of(&p, "3.29.1.0", &have, &["xovi"]);
    let names = ["homecloud-tripletap", "homecloud-converter", "qt-resource-rebuilder", "homecloud-converter"].map(String::from);
    let sel = items::select(&w, &pieces(&[]), &names, false);
    assert!(sel.plan.problems.is_empty(), "{:?}", sel.plan.problems);
    // what is installed is not planned again; a name asked twice is one
    assert_eq!(sel.vellum, ["qt-resource-rebuilder"]);
    // triple-tap goes after the mods it brings back, and with it chosen there is no offer
    assert_eq!(sel.items.iter().map(|i| i.name).collect::<Vec<_>>(), ["homecloud-converter", "homecloud-tripletap"]);
    assert!(!sel.offer_tripletap);
    // an installed item is said, and a name that is no package is refused
    let sel = items::select(&w, &pieces(&["converter"]), &["homecloud-converter".to_string(), "../x".to_string(), "homecloud-x".to_string()], false);
    assert!(sel.plan.problems.iter().any(|p| p == "homecloud-x is not one of this server's pieces"), "{:?}", sel.plan.problems);
    assert!(sel.plan.problems.iter().any(|p| p == "Convert is installed"), "{:?}", sel.plan.problems);
    assert!(sel.plan.problems.iter().any(|p| p.contains("not a package name")), "{:?}", sel.plan.problems);
}

#[test]
fn only_convert_and_triple_tap_install_from_mods() {
    let p = packages();
    let w = world_of(&p, "3.29.1.0", &base(), &[]);
    // the Server packages Mods lists: Convert and Triple-tap, never what a connection or the Tools tab installs
    let listed: Vec<&str> = items::listed().map(|i| i.name).collect();
    assert_eq!(listed, ["homecloud-tripletap", "homecloud-converter"]);
    let rows: Vec<String> = items::rows(&pieces(&[])).iter().map(|r| r["name"].as_str().unwrap().to_string()).collect();
    assert_eq!(rows, listed);
    for name in ["homecloud-obsidian", "homecloud-paprika", "homecloud-keepawake", "homecloud-pages"] {
        let sel = items::select(&w, &pieces(&[]), &[name.to_string()], false);
        assert!(sel.items.is_empty() && sel.plan.problems.iter().any(|p| p.contains("not from Mods")), "{name}: {:?}", sel.plan.problems);
    }
    // the others stay known for the update plan
    assert!(["homecloud-obsidian", "homecloud-paprika", "homecloud-keepawake", "homecloud-pages"].iter().all(|n| items::item(n).is_some()));
}

#[test]
fn an_installed_server_package_goes_on_again_only_to_repair_it() {
    let p = packages();
    let w = world_of(&p, "3.29.1.0", &base(), &[]);
    let tap = ["homecloud-tripletap".to_string()];
    let mut have = pieces(&["tripletap"]);
    let sel = items::select(&w, &have, &tap, false);
    assert!(sel.items.is_empty() && sel.plan.problems.iter().any(|p| p.ends_with("is installed")), "{:?}", sel.plan.problems);
    // a software update took what it put outside the tablet's home: installed again, it repairs it
    have.get_mut("tripletap").unwrap().repair = true;
    let sel = items::select(&w, &have, &tap, false);
    assert!(sel.plan.problems.is_empty(), "{:?}", sel.plan.problems);
    assert_eq!(sel.items.iter().map(|i| i.name).collect::<Vec<_>>(), ["homecloud-tripletap"]);
}

#[test]
fn an_items_restart_is_the_links() {
    for it in items::ITEMS {
        assert_eq!(it.restarts, crate::link::api::restarts_interface(it.install), "{}", it.name);
    }
}

#[test]
fn the_items_list_says_their_state() {
    let rows = items::rows(&pieces(&["tripletap"]));
    let state = |n: &str| rows.iter().find(|r| r["name"] == n).unwrap()["state"].as_str().unwrap().to_string();
    assert_eq!((state("homecloud-tripletap").as_str(), state("homecloud-converter").as_str()), ("installed", "none"));
    assert!(rows.iter().all(|r| r["source"] == items::SOURCE));
    // before the link's first read nothing is known
    assert!(items::rows(&BTreeMap::new()).iter().all(|r| r["state"] == "unknown"));
}

#[test]
fn the_filters_are_read_from_the_metadata() {
    let data = br#"{"generated": "x", "packages": {
        "battery-percentage": {
            "1.10.0-r0": {"categories": ["ui", "utilities"], "upstream_author": "someone", "status": "maintained", "released": "2026-11-17T22:59:31Z", "first_released": "2026-01-27T18:18:23Z",
                "maintainer": "Example Keeper <keeper@example.com>", "donateurl": "https://example.com/give",
                "readmeurl": "https://raw.githubusercontent.com/example/battery/0123abcd/README.md", "changelogurl": null},
            "1.9.0-r0": {"categories": ["ui"], "upstream_author": "old name", "status": "unmaintained", "released": "2026-01-27T18:18:23Z"}},
        "odd": {"1.0.0-r0": {"categories": ["Has Spaces", "<b>", "fixes"], "upstream_author": "<script>", "status": "great", "released": "yesterday at noon", "donateurl": "javascript:alert(1)"}},
        "plain": {"1.0.0-r0": {"donateurl": "http://example.com/give"}},
        "../bad": {"1.0.0-r0": {"categories": ["ui"]}},
        "none": {"1.0.0-r0": {}}}}"#;
    let m = index::metadata(data).unwrap();
    let b = &m["battery-percentage"];
    // categories of every version; the rest of the newest version, by Vellum's version order (1.10 after 1.9)
    assert_eq!(b.categories, ["ui", "utilities"]);
    assert_eq!(
        (b.author.as_str(), b.status.as_str(), b.released.as_str(), b.first_released.as_str()),
        ("someone", "maintained", "2026-11-17T22:59:31Z", "2026-01-27T18:18:23Z")
    );
    // what the page cannot show as it is, is left out
    assert_eq!(
        m["odd"],
        index::Meta {
            categories: vec!["fixes".into()],
            ..Default::default()
        }
    );
    assert_eq!((b.maintainer.as_str(), b.donate.as_str()), ("Example Keeper", "https://example.com/give"), "the e-mail address is left out");
    assert_eq!(m["plain"].donate, "", "only https links");
    assert_eq!((b.readme.as_str(), b.changelog.as_str()), ("https://raw.githubusercontent.com/example/battery/0123abcd/README.md", ""));
    assert_eq!(m["none"], index::Meta::default());
    assert!(!m.contains_key("../bad"));
    assert!(index::metadata(b"[]").is_err() && index::metadata(b"not json").is_err());
}

#[test]
fn stats_are_read_from_vellum() {
    let data = br#"{"packages": [
        {"name": "battery-percentage", "total_downloads": {"30d": 120, "all": 900}},
        {"name": "xovi-extensions", "total_downloads": {"30d": 2884}, "is_framework": true},
        {"name": "vellum", "total_downloads": {"30d": 40}, "is_bootstrap": true},
        {"name": "../bad", "total_downloads": {"30d": 1}}]}"#;
    let s = index::stats(data).unwrap();
    assert_eq!((s.downloads["battery-percentage"], s.downloads["xovi-extensions"]), (120, 2884));
    assert_eq!((s.all["battery-percentage"], s.all.get("xovi-extensions")), (900, None));
    assert!(!s.downloads.contains_key("../bad"));
    assert_eq!(s.frameworks, ["vellum", "xovi-extensions"]);
    assert!(index::stats(b"{}").is_err());
}

#[test]
fn stars_belong_to_their_account() {
    let (m, _dir) = manager(Fake::new(&[], &[]));
    assert_eq!(m.star("a", "appload", true).unwrap(), ["appload"]);
    m.star("a", "homecloud-converter", true).unwrap();
    m.star("b", "tailscale", true).unwrap();
    assert_eq!(m.stars("a"), ["appload", "homecloud-converter"]);
    assert_eq!(m.stars("b"), ["tailscale"]);
    // a star twice is one, and an unstar takes it away
    m.star("a", "appload", true).unwrap();
    assert_eq!(m.star("a", "appload", false).unwrap(), ["homecloud-converter"]);
    assert!(m.stars("c").is_empty());
}
