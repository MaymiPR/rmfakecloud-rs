//! Command line user management: `setuser`, `listusers`.

use crate::config::Config;
use crate::storage::Storage;
use crate::user::{gen_password, User};
use std::sync::Arc;

pub const USAGE: &str = "Commands:
	setuser		create users / reset passwords
			-u username  -p password  -a (admin)  -s[=false] (sync15, default for new users)
	listusers	list available users
	backups		list the tablet backups no account owns; backups assign DEVICE USER gives a device's to an account
	s3push		copy to the S3 bucket whatever changed (everything, encrypted, with RM_S3_PASSPHRASE)
	s3pull		restore the data directory from the S3 bucket and check it (existing files are kept)
	health		exit 0 when the server on this machine answers (the image's health check)
";

#[derive(Debug, Default, PartialEq)]
struct SetUserArgs {
    username: String,
    password: String,
    admin: bool,
    sync15: Option<bool>,
}

fn parse_bool(v: &str) -> Option<bool> {
    match v {
        "1" | "t" | "T" | "true" | "TRUE" | "True" => Some(true),
        "0" | "f" | "F" | "false" | "FALSE" | "False" => Some(false),
        _ => None,
    }
}

/// Flag syntax of the Go version: `-u name`, `-u=name`, `--u name`, booleans as `-a` or `-a=false`.
fn parse_setuser(args: &[String]) -> Result<SetUserArgs, String> {
    let mut out = SetUserArgs::default();
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].trim_start_matches('-');
        if arg.len() == args[i].len() {
            return Err(format!("unexpected argument {:?}", args[i]));
        }
        let (name, inline) = match arg.split_once('=') {
            Some((n, v)) => (n, Some(v.to_string())),
            None => (arg, None),
        };
        let value = |i: &mut usize| -> Result<String, String> {
            match &inline {
                Some(v) => Ok(v.clone()),
                None => {
                    *i += 1;
                    args.get(*i).cloned().ok_or_else(|| format!("flag needs an argument: -{name}"))
                }
            }
        };
        match name {
            "u" => out.username = value(&mut i)?,
            "p" => out.password = value(&mut i)?,
            "a" => out.admin = inline.as_deref().map(|v| parse_bool(v).ok_or("invalid boolean for -a")).transpose()?.unwrap_or(true),
            "s" => out.sync15 = Some(inline.as_deref().map(|v| parse_bool(v).ok_or("invalid boolean for -s")).transpose()?.unwrap_or(true)),
            other => return Err(format!("flag provided but not defined: -{other}")),
        }
        i += 1;
    }
    Ok(out)
}

fn set_user(st: &Storage, args: &[String]) -> i32 {
    let a = match parse_setuser(args) {
        Ok(a) if !a.username.is_empty() => a,
        Ok(_) => {
            println!("{USAGE}");
            return 0;
        }
        Err(e) => {
            eprintln!("{e}\n{USAGE}");
            return 2;
        }
    };
    let mut user = match st.get_user(&a.username) {
        Ok(mut u) => {
            if !a.password.is_empty() {
                if let Err(e) = u.set_password(&a.password) {
                    tracing::error!("{e}");
                    return 1;
                }
            }
            u
        }
        Err(_) => {
            let password = if a.password.is_empty() {
                let p = gen_password();
                tracing::info!("new password:{p}");
                p
            } else {
                a.password.clone()
            };
            match User::new(&a.username, &password) {
                Ok(u) if !u.id.is_empty() => u,
                Ok(_) => {
                    tracing::error!("invalid username");
                    return 1;
                }
                Err(e) => {
                    tracing::error!("{e}");
                    return 1;
                }
            }
        }
    };
    user.is_admin = a.admin;
    if let Some(s) = a.sync15 {
        user.sync15 = s;
    }
    user.updated_at = chrono::Utc::now().fixed_offset();
    match st.update_user(&user) {
        Ok(()) => {
            tracing::info!("Updated/created the user");
            0
        }
        Err(e) => {
            tracing::error!("{e}");
            1
        }
    }
}

/// `root history USER`, `root rollback USER GENERATION`, `root allow USER`: the roots an account had, and a way back
/// to one of them or on to the root a device sent that waits for the owner's OK.
fn root(st: &Storage, args: &[String], out: &mut dyn std::io::Write) -> i32 {
    let fail = |e: &dyn std::fmt::Display| {
        tracing::error!("{e}");
        1
    };
    let usage = || {
        tracing::error!("usage: root history USER | root rollback USER GENERATION | root allow USER");
        2
    };
    let (Some(cmd), Some(uid)) = (args.first(), args.get(1)) else { return usage() };
    let uid = uid.as_str();
    if st.get_user(uid).is_err() {
        return fail(&format!("no user {uid}"));
    }
    match cmd.as_str() {
        "history" => {
            let history = match st.root_history(uid) {
                Ok(h) => h,
                Err(e) => return fail(&e),
            };
            let (current, _) = st.read_root(uid).unwrap_or_default();
            for l in &history {
                let docs = st.root_documents(uid, &l.hash).map(|n| format!("{n} documents")).unwrap_or_else(|_| "not stored".into());
                let mark = if l.hash == current && history.iter().rev().find(|h| h.hash == current).is_some_and(|h| h.generation == l.generation) { "  current" } else { "" };
                let _ = writeln!(out, "{}\t{}\t{}\t{docs}{mark}", l.generation, l.time, l.hash);
            }
            if let Ok(Some((hash, before, after, time))) = st.held_root(uid) {
                let _ = writeln!(out, "held\t{time}\t{hash}\t{after} of {before} documents, waits for `root allow {uid}`");
            }
            0
        }
        "rollback" => {
            let Some(generation) = args.get(2).and_then(|g| g.parse::<i64>().ok()) else { return usage() };
            let Some(line) = st.root_history(uid).unwrap_or_default().into_iter().find(|l| l.generation == generation) else {
                return fail(&format!("{uid} has no root of generation {generation}"));
            };
            match st.root_documents(uid, &line.hash).and_then(|n| st.set_root(uid, &line.hash).map(|g| (n, g))) {
                Ok((n, g)) => {
                    let _ = writeln!(out, "{uid} is back at the root of generation {generation} ({n} documents), now generation {g}");
                    0
                }
                Err(e) => fail(&e),
            }
        }
        "allow" => match st.held_root(uid) {
            Ok(Some((hash, before, after, _))) => match st.set_root(uid, &hash) {
                Ok(g) => {
                    let _ = writeln!(out, "{uid}: the held root ({after} of {before} documents) is the root, generation {g}");
                    0
                }
                Err(e) => fail(&e),
            },
            Ok(None) => fail(&format!("{uid} has no held root")),
            Err(e) => fail(&e),
        },
        _ => usage(),
    }
}

/// `blobs report USER [KEEP]`: how many blobs none of the last KEEP roots (10 by default) reaches. A report only:
/// nothing is removed.
fn blobs(st: &Storage, args: &[String], out: &mut dyn std::io::Write) -> i32 {
    let (Some("report"), Some(uid)) = (args.first().map(String::as_str), args.get(1)) else {
        tracing::error!("usage: blobs report USER [KEEP]");
        return 2;
    };
    let keep = args.get(2).and_then(|k| k.parse().ok()).unwrap_or(10);
    if st.get_user(uid).is_err() {
        tracing::error!("no user {uid}");
        return 1;
    }
    match st.unreachable_blobs(uid, keep) {
        Ok(r) => {
            let mb = |b: u64| b as f64 / 1048576.0;
            let _ = writeln!(out, "{uid}: {} blobs, {:.1} MB; looked at {} roots", r.blobs, mb(r.bytes), r.roots);
            if r.unreadable > 0 {
                let _ = writeln!(out, "{} roots or document indexes can not be read: every blob counts as used", r.unreadable);
            } else {
                let _ = writeln!(out, "not reached from the last {keep} roots: {} blobs, {:.1} MB (nothing was removed)", r.unreachable, mb(r.unreachable_bytes));
            }
            0
        }
        Err(e) => {
            tracing::error!("{e}");
            1
        }
    }
}

/// `backups`: the tablet backups no account owns, which no page shows (kept before backups had owners, on a server
/// with more than one account). `backups assign DEVICE USER`: gives each of the device's to that account, saying which.
fn backups(st: &Storage, args: &[String], out: &mut dyn std::io::Write) -> i32 {
    let links = crate::link::Links::new(&st.cfg.data_dir);
    match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        [] | ["list"] => {
            let unowned = links.unowned_backups();
            if unowned.is_empty() {
                let _ = writeln!(out, "every tablet backup has an owner");
            }
            for (device, name, was) in unowned {
                let was = if was.is_empty() { String::new() } else { format!("\tonce recorded for {was}") };
                let _ = writeln!(out, "{device}\t{name}{was}");
            }
            0
        }
        ["assign", device, user] => {
            let uid = st.current_uid(user);
            if st.get_user(&uid).is_err() {
                tracing::error!("no user {user}");
                return 1;
            }
            let key = match crate::db::Db::open(&st.cfg.data_dir.join("rmfakecloud.db")).and_then(|db| db.account_key(&uid)) {
                Ok(k) => k,
                Err(e) => {
                    tracing::error!("{e:#}");
                    return 1;
                }
            };
            match links.assign_backups(device, &key) {
                Ok(given) if given.is_empty() => {
                    tracing::error!("device {device} has no backup without an owner");
                    1
                }
                Ok(given) => {
                    for name in given {
                        let _ = writeln!(out, "{device}\t{name}\tnow {uid}'s");
                    }
                    0
                }
                Err(e) => {
                    tracing::error!("{e}");
                    1
                }
            }
        }
        _ => {
            tracing::error!("usage: backups [list] | backups assign DEVICE USER");
            2
        }
    }
}

/// Runs a cli command; returns the process exit code.
pub fn handle(cfg: &Arc<Config>, args: &[String]) -> i32 {
    let st = match Storage::new(cfg.clone()) {
        Ok(s) => s,
        Err(e) => {
            tracing::error!("{e:#}");
            return 1;
        }
    };
    match args[0].as_str() {
        "setuser" => set_user(&st, &args[1..]),
        "listusers" => match st.get_users() {
            Ok(users) => {
                for u in users {
                    println!("{}{}", u.id, if u.is_admin { "\tadmin" } else { "" });
                }
                0
            }
            Err(e) => {
                tracing::error!("{e}");
                1
            }
        },
        cmd @ ("s3push" | "s3pull") => {
            let s3 = match crate::s3::S3Config::from_env().and_then(|c| c.ok_or_else(|| anyhow::anyhow!("RM_S3_ENDPOINT is not set"))).and_then(crate::s3::S3::new) {
                Ok(s) => s,
                Err(e) => {
                    tracing::error!("{e}");
                    return 1;
                }
            };
            let passphrase = match crate::s3_backup::passphrase_from_env() {
                Ok(p) => p,
                Err(e) => {
                    tracing::error!("{e}");
                    return 1;
                }
            };
            let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("tokio runtime");
            let result = rt.block_on(async {
                if cmd == "s3push" {
                    let backup = crate::s3_backup::Backup::new(std::sync::Arc::new(s3), cfg.data_dir.clone(), passphrase);
                    let r = backup.pass(true).await;
                    let scope = match backup.status().scope.as_str() {
                        "everything" => "the whole data folder, secrets encrypted".to_string(),
                        "documents" => "documents and profiles only (no RM_S3_PASSPHRASE)".to_string(),
                        "wrongPassphrase" => "documents only: the passphrase does not open this bucket's key".to_string(),
                        _ => format!("documents only: {}", backup.status().error.unwrap_or_else(|| "the bucket's key cannot be read".into())),
                    };
                    let line = format!("{scope}: sent {}, unchanged {}, failed {}", r.sent, r.unchanged, r.failed);
                    if r.failed > 0 || backup.status().scope != "everything" && backup.everything() {
                        Err(anyhow::anyhow!(line))
                    } else {
                        Ok(line)
                    }
                } else {
                    match crate::s3_backup::restore(&s3, &cfg.data_dir, passphrase.as_ref()).await {
                        Ok(r) if r.ok() => Ok(r.line()),
                        Ok(r) => Err(anyhow::anyhow!(r.line())),
                        Err(e) => Err(e),
                    }
                }
            });
            match result {
                Ok(msg) => {
                    println!("{msg}");
                    0
                }
                Err(e) => {
                    tracing::error!("{e}");
                    1
                }
            }
        }
        "root" => root(&st, &args[1..], &mut std::io::stdout()),
        "blobs" => blobs(&st, &args[1..], &mut std::io::stdout()),
        "backups" => backups(&st, &args[1..], &mut std::io::stdout()),
        other => {
            tracing::warn!("unknown command: {other}");
            2
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(s: &str) -> Vec<String> {
        s.split_whitespace().map(String::from).collect()
    }

    #[test]
    fn flag_forms() {
        assert_eq!(parse_setuser(&args("-u bob -p pw -a")).unwrap(), SetUserArgs { username: "bob".into(), password: "pw".into(), admin: true, sync15: None });
        assert_eq!(parse_setuser(&args("--u=bob -s=false")).unwrap(), SetUserArgs { username: "bob".into(), sync15: Some(false), ..Default::default() });
        assert_eq!(parse_setuser(&args("-u bob -s")).unwrap().sync15, Some(true));
        assert!(parse_setuser(&args("-u")).is_err());
        assert!(parse_setuser(&args("-x 1")).is_err());
        assert!(parse_setuser(&args("bob")).is_err());
    }

    #[test]
    fn creates_and_updates() {
        let (_d, st) = crate::storage::testutil::storage();
        assert_eq!(set_user(&st, &args("-u carol -p one")), 0);
        let u = st.get_user("carol").unwrap();
        assert!(u.sync15 && !u.is_admin && u.check_password("one").unwrap());
        assert_eq!(set_user(&st, &args("-u carol -a -s=false")), 0);
        let u = st.get_user("carol").unwrap();
        assert!(!u.sync15 && u.is_admin && u.check_password("one").unwrap(), "password kept when -p is absent");
    }

    #[test]
    fn roots_are_listed_and_brought_back() {
        let (_d, st) = crate::storage::testutil::storage();
        assert_eq!(set_user(&st, &args("-u dora -p one")), 0);
        st.create_empty_root("dora").unwrap();
        let tmp = st.temp_path("dora").unwrap();
        std::fs::write(&tmp, b"%PDF").unwrap();
        st.create_blob_document("dora", "a.pdf", "", &tmp).unwrap();
        let mut out = Vec::new();
        assert_eq!(root(&st, &args("history dora"), &mut out), 0);
        let text = String::from_utf8(out).unwrap();
        assert!(text.lines().count() == 2 && text.contains("0 documents") && text.contains("1 documents  current"), "{text}");
        let mut out = Vec::new();
        assert_eq!(root(&st, &args("rollback dora 1"), &mut out), 0);
        assert!(String::from_utf8(out).unwrap().contains("generation 1 (0 documents), now generation 3"));
        assert!(st.cached_tree("dora").unwrap().docs.is_empty());
        assert_eq!(root(&st, &args("allow dora"), &mut Vec::new()), 1, "nothing is held");
        assert_eq!(root(&st, &args("rollback dora 9"), &mut Vec::new()), 1);
        assert_eq!(root(&st, &args("history nobody"), &mut Vec::new()), 1);
        assert_eq!(root(&st, &args("history"), &mut Vec::new()), 2);
    }

    #[test]
    fn the_blob_report_removes_nothing() {
        let (_d, st) = crate::storage::testutil::storage();
        assert_eq!(set_user(&st, &args("-u erin -p one")), 0);
        st.create_empty_root("erin").unwrap();
        let tmp = st.temp_path("erin").unwrap();
        std::fs::write(&tmp, b"%PDF one").unwrap();
        let doc = st.create_blob_document("erin", "a.pdf", "", &tmp).unwrap();
        let r0 = st.unreachable_blobs("erin", 10).unwrap();
        st.store_blob("erin", &"9".repeat(64), b"stray").unwrap();
        let before = std::fs::read_dir(st.blob_dir("erin").unwrap()).unwrap().count();
        let r = st.unreachable_blobs("erin", 10).unwrap();
        assert_eq!((r.unreachable - r0.unreachable, r.unreachable_bytes - r0.unreachable_bytes, r.unreadable), (1, 5, 0), "{r:?}");
        // once the document is gone, its blobs are still reached from the roots kept
        st.delete_blob_document("erin", &doc.id).unwrap();
        assert_eq!(st.unreachable_blobs("erin", 10).unwrap().unreachable, r.unreachable);
        assert!(st.unreachable_blobs("erin", 0).unwrap().unreachable > r.unreachable);
        let mut out = Vec::new();
        assert_eq!(blobs(&st, &args("blobs report erin 10").split_off(1), &mut out), 0);
        assert!(String::from_utf8(out).unwrap().contains("(nothing was removed)"));
        assert_eq!(std::fs::read_dir(st.blob_dir("erin").unwrap()).unwrap().count(), before);
        // a root that can not be read: nothing counts as unreachable
        let (root, _) = st.read_root("erin").unwrap();
        std::fs::write(st.blob_path("erin", &root).unwrap(), b"not an index").unwrap();
        let broken = st.unreachable_blobs("erin", 10).unwrap();
        assert!(broken.unreadable > 0 && broken.unreachable == 0, "{broken:?}");
    }

    /// `backups` lists the tablet backups no account owns; `backups assign` gives a device's to an account by its key
    /// and says which.
    #[test]
    fn backups_no_account_owns_are_listed_and_assigned() {
        let (_d, st) = crate::storage::testutil::storage();
        assert_eq!(set_user(&st, &args("-u dora -p one -a")), 0);
        let device = "00000000-0000-4000-8000-000000000001";
        let dir = st.cfg.data_dir.join("tablets").join(device).join("backups");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("20261201T000000Z.tar"), b"x").unwrap();
        let run = |line: &str| {
            let mut out = Vec::new();
            let code = backups(&st, &args(line), &mut out);
            (code, String::from_utf8(out).unwrap())
        };
        assert_eq!(run(""), (0, format!("{device}\t20261201T000000Z.tar\n")));
        assert_eq!(run(&format!("assign {device} nobody")).0, 1, "no such account");
        assert_eq!(run("assign ../x dora").0, 1, "no such device");
        assert_eq!(run(&format!("assign {device} dora")), (0, format!("{device}\t20261201T000000Z.tar\tnow dora's\n")));
        let key = crate::db::Db::open(&st.cfg.data_dir.join("rmfakecloud.db")).unwrap().account_key("dora").unwrap();
        assert!(crate::link::Links::new(&st.cfg.data_dir).backup_owned(device, "20261201T000000Z.tar", &key));
        assert_eq!(run("list"), (0, "every tablet backup has an owner\n".to_string()));
        assert_eq!(run(&format!("assign {device} dora")).0, 1, "nothing left to assign");
        assert_eq!(run("assign").0, 2);
    }
}
