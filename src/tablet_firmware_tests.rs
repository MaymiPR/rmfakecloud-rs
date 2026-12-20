//! The firmware manifest, `tablet/firmware.txt`, against the patches in `tablet/` and the link's firmware constants:
//! a patch that is not listed, a sum that differs, a target that changed, or a supported firmware without an entry
//! fails here, so a new firmware or a changed patch is written down before it ships.

use crate::link::{SIDEBAR_FROM, SUPPORTED};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

#[derive(Debug, Default)]
struct Firmware {
    version: String,
    supported: Vec<String>,
    sidebar_from: Option<String>,
    /// file, sha256, targets
    patches: Vec<(String, String, BTreeSet<String>)>,
}

fn parse(text: &str) -> Result<Vec<Firmware>, String> {
    let mut all: Vec<Firmware> = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let words: Vec<&str> = line.split_whitespace().collect();
        let at = || format!("tablet/firmware.txt line {}", n + 1);
        if words[0] == "firmware" {
            let [_, version] = words[..] else { return Err(format!("{}: `firmware <version>`", at())) };
            all.push(Firmware { version: version.into(), ..Firmware::default() });
            continue;
        }
        let Some(fw) = all.last_mut() else { return Err(format!("{}: `{}` before any `firmware` line", at(), words[0])) };
        match words[..] {
            ["supported", prefix] => fw.supported.push(prefix.into()),
            ["sidebar-from", version] => fw.sidebar_from = Some(version.into()),
            ["patch", file, sum, ref targets @ ..] if !targets.is_empty() => {
                fw.patches.push((file.into(), sum.to_ascii_lowercase(), targets.iter().map(|t| t.to_string()).collect()))
            }
            ["elsewhere", _, _] => {}
            _ => return Err(format!("{}: not a manifest line: {line}", at())),
        }
    }
    Ok(all)
}

/// Every `.qmd` under `tablet/`, as `tablet/...` with forward slashes.
fn qmd_files(dir: &Path, root: &Path, out: &mut BTreeSet<String>) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            if path.file_name().is_some_and(|n| n == "target") {
                continue;
            }
            qmd_files(&path, root, out);
        } else if path.extension().is_some_and(|e| e == "qmd") {
            let rel = path.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
            out.insert(rel);
        }
    }
}

/// The interface files a patch changes: the paths of its `AFFECT` lines.
fn affects(qmd: &str) -> BTreeSet<String> {
    qmd.lines().filter_map(|l| l.trim_start().strip_prefix("AFFECT ")).map(|p| p.trim().to_string()).collect()
}

#[test]
fn the_firmware_manifest_matches_the_patches() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(root.join("tablet/firmware.txt")).expect("tablet/firmware.txt");
    let manifest = parse(&text).unwrap();
    assert!(!manifest.is_empty(), "tablet/firmware.txt names no firmware");

    let mut listed = BTreeSet::new();
    for fw in &manifest {
        for (file, sum, targets) in &fw.patches {
            assert!(listed.insert(file.clone()), "tablet/firmware.txt lists {file} twice");
            let bytes = std::fs::read(root.join(file)).unwrap_or_else(|e| panic!("tablet/firmware.txt lists {file}, which is not in the repository ({e}): remove its `patch` line"));
            let actual = crate::util::sha256_hex(&bytes);
            assert_eq!(&actual, sum, "{file} changed: its sha256 is {actual}; check it on a tablet on {} and write the new sum in tablet/firmware.txt", fw.version);
            let found = affects(&String::from_utf8_lossy(&bytes));
            assert_eq!(&found, targets, "{file} changes other interface files than tablet/firmware.txt says ({} firmware)", fw.version);
        }
    }

    let mut on_disk = BTreeSet::new();
    qmd_files(&root.join("tablet"), &root, &mut on_disk);
    let unlisted: Vec<_> = on_disk.difference(&listed).collect();
    assert!(unlisted.is_empty(), "patches not in tablet/firmware.txt: {unlisted:?}");

    let in_manifest: BTreeSet<&str> = manifest.iter().flat_map(|f| f.supported.iter().map(String::as_str)).collect();
    let in_code: BTreeSet<&str> = SUPPORTED.iter().copied().collect();
    assert_eq!(in_code, in_manifest, "SUPPORTED in src/link/mod.rs and the `supported` lines of tablet/firmware.txt differ: a firmware is supported only with its manifest entry");

    let sidebar: Vec<_> = manifest.iter().filter_map(|f| f.sidebar_from.as_deref().map(|s| (f, s))).collect();
    assert_eq!(sidebar.len(), 1, "tablet/firmware.txt has one `sidebar-from` line");
    let (fw, from) = sidebar[0];
    assert_eq!(from, SIDEBAR_FROM, "SIDEBAR_FROM in src/link/mod.rs and tablet/firmware.txt differ");
    assert!(fw.supported.iter().any(|p| from.starts_with(p.as_str())), "sidebar-from {from} is not a version of firmware {}", fw.version);
}

#[test]
fn a_broken_manifest_is_refused() {
    assert!(parse("supported 3.29.\n").is_err(), "a line before any firmware");
    assert!(parse("firmware 3.29\npatch tablet/x.qmd abc\n").is_err(), "a patch without its targets");
    assert!(parse("firmware 3.29\nwhatever\n").is_err());
    let ok = parse("# c\nfirmware 3.29\nsupported 3.29.\npatch tablet/x.qmd ABC /a.qml /b.qml\nelsewhere y.qmd o/r\n").unwrap();
    assert_eq!(ok[0].patches[0].1, "abc");
    assert_eq!(ok[0].patches[0].2.len(), 2);
    assert_eq!(affects("AFFECT /a.qml\n  TRAVERSE x\nEND AFFECT\nAFFECT /b.qml\nAFFECT /a.qml\n").len(), 2);
}
