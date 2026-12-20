//! The owner's Rust tools, which the tablet link keeps where they are installed in place of ddvk's Go proxy:
//! rmfakecloud-proxy-rs, one static program that is its own installer (`install`, `repair`, `status`, `uninstall`),
//! with lines for scripts that its repository's `docs/INTERFACE.md` keeps stable from 1.0.0 on. Only a build whose
//! sha256 is pinned here is run; the dispatcher (`tablet/link.sh`, `pinned_rs`) checks the same sums before it runs
//! one.

/// One tool: its program's name (also the first word of its lines), its repository, and its sha256 for each
/// architecture.
pub struct Tool {
    pub name: &'static str,
    pub repository: &'static str,
    /// (architecture, sha256): aarch64 for the Paper Pro family, armv7 for reMarkable 1 and 2. The dispatcher holds
    /// the same sums, which a test compares with these.
    #[cfg_attr(not(test), allow(dead_code))]
    pub builds: &'static [(&'static str, &'static str)],
}

/// rmfakecloud-proxy-rs 1.0.0.
pub const PROXY: Tool = Tool {
    name: "rmfakecloud-proxy",
    repository: "rmfakecloud-proxy-rs",
    builds: &[
        ("aarch64", "c42b200473986b5c7fe433130522032a6b8cc8d6181d4f9e64e24347e0801845"),
        ("armv7", "322befa0212a3c5ac508df4e4c1df49a6ceab051c79749fda52219c907e26618"),
    ],
};

/// xovi-tripletap-rs (rmTripletap) 1.0.0, the builds #300 pins: the link runs only these, for its `uninstall`. The
/// dispatcher checks them; here they are held for the test that keeps both lists the same.
#[cfg_attr(not(test), allow(dead_code))]
pub const TRIPLETAP: Tool = Tool {
    name: "xovi-tripletap",
    repository: "rmTripletap",
    builds: &[
        ("aarch64", "861c8f25b609c7b2403a979d328b394c628c87916c8032e9f32b769c3bcf8308"),
        ("armv7", "913642e742f3945ef9659ddb4bd8f3b5029442fcf4f766301e09d272d70089a5"),
    ],
};

/// The last line of a tool's `install`, `repair`, `setcloud` or `uninstall` (`docs/INTERFACE.md`): its verb and its
/// restart field; None for any other line, a dry run, or another tool's.
pub fn result_line<'a>(tool: &str, said: &'a str) -> Option<(&'a str, &'a str)> {
    let line = said.lines().map(str::trim).rfind(|l| !l.is_empty())?;
    let mut words = line.split(' ');
    if words.next()? != tool {
        return None;
    }
    let verb = words.next().filter(|v| matches!(*v, "installed" | "repaired" | "cloud-changed" | "uninstalled"))?;
    let mut restart = None;
    for w in words {
        match w.split_once('=') {
            Some(("restart", r)) if matches!(r, "no" | "needed" | "done") => restart = Some(r),
            Some(("dry-run", _)) => return None,
            _ => {}
        }
    }
    Some((verb, restart?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_result_line_is_read_as_documented() {
        assert_eq!(result_line("rmfakecloud-proxy", "starting\nrmfakecloud-proxy installed upstream=https://cloud.example.com restart=done\n"), Some(("installed", "done")));
        assert_eq!(result_line("rmfakecloud-proxy", "rmfakecloud-proxy installed restart=no mods=yes"), Some(("installed", "no")));
        assert_eq!(result_line("rmfakecloud-proxy", "rmfakecloud-proxy installed dry-run=yes restart=no"), None);
        assert_eq!(result_line("rmfakecloud-proxy", "xovi-tripletap installed restart=no"), None);
        assert_eq!(result_line("rmfakecloud-proxy", "rmfakecloud-proxy installed"), None);
    }

    /// The dispatcher runs only the builds pinned here, and pins no other.
    #[test]
    fn the_dispatcher_pins_the_same_builds() {
        let script = include_str!("../../tablet/link.sh");
        let body = script.split("pinned_rs() {").nth(1).unwrap().split("\n}").next().unwrap();
        for tool in [&PROXY, &TRIPLETAP] {
            for (_, sum) in tool.builds {
                assert!(body.contains(&format!("\"{} {sum}\"", tool.name)), "{sum}");
            }
            assert_eq!(body.matches(&format!("\"{} ", tool.name)).count(), tool.builds.len(), "{body}");
        }
    }
}
