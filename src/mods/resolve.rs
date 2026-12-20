//! What installing, removing or upgrading a package does on a tablet, worked out here from the index and what the
//! tablet has, so the owner sees it before he confirms. Vellum (apk) resolves again on the tablet; the plan says what
//! it is going to do and refuses what it would refuse: a package with no version for this tablet's software, a
//! dependency nothing provides, packages that exclude each other.

use super::index::Package;
use super::version::{compare, Dep};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

/// The names Vellum gives the tablet's own system, as virtual packages it makes on the tablet: the software version
/// (which also stands for `/bin/sh`) and the model. Packages limit themselves with them.
pub const OS: &str = "remarkable-os";
pub const DEVICES: &[&str] = &["rm1", "rm2", "rmpp", "rmppm", "rmppmove", "rmppure"];
/// Packages the package manager never removes: Vellum itself and what it runs on.
pub const KEPT: &[&str] = &["vellum", "mount-utils", OS];
/// Vellum's packages that a Server package of this server's own replaces: never offered, and taken off by that
/// package's install (Tailscale's, in the link's own folder, on the same state).
pub const REPLACED: &[&str] = &["tailscale", "tailscale-tun"];

/// Vellum's name for a model, from `/sys/devices/soc0/machine`, and the other names it answers to.
pub fn device(machine: &str) -> Option<(&'static str, &'static [&'static str])> {
    let m = machine.replace('_', " ");
    [("Ferrari", "rmpp", &[][..]), ("Chiappa", "rmppmove", &["rmppm"][..]), ("Tatsu", "rmppure", &[][..]), ("reMarkable 1.0", "rm1", &[][..]), ("reMarkable 2.0", "rm2", &[][..])]
        .into_iter()
        .find(|(p, _, _)| m.contains(p))
        .map(|(_, d, also)| (d, also))
}

/// A model's name for the owner.
pub fn model_words(device: &str) -> &'static str {
    match device {
        "rm1" => "reMarkable 1",
        "rm2" => "reMarkable 2",
        "rmpp" => "Paper Pro",
        "rmppm" | "rmppmove" => "Paper Pro Move",
        "rmppure" => "Paper Pure",
        _ => "this tablet",
    }
}

fn system_name(name: &str) -> bool {
    name == OS || name == "/bin/sh" || DEVICES.contains(&name)
}

/// The world a plan is made in: the index, the tablet's software and model, and what the tablet has installed.
pub struct World<'a> {
    pub index: &'a [Package],
    /// what the system provides, by name: its version, empty for a name without one
    pub system: BTreeMap<String, String>,
    /// installed package names and their versions, the virtual ones of the system left out
    pub installed: BTreeMap<String, String>,
    /// the names the owner installed himself (apk's world); the others came as dependencies
    pub world: BTreeSet<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Step {
    /// "add", "upgrade", "remove", or "auto" (Vellum adds it by itself, as the tablet's part of another)
    pub verb: &'static str,
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub from: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub to: String,
    /// why it is in the plan, in a few words; empty for the package asked for
    #[serde(skip_serializing_if = "String::is_empty")]
    pub why: String,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Plan {
    pub steps: Vec<Step>,
    /// what stops the plan; it runs only without any
    pub problems: Vec<String>,
    /// what the owner should know, but does not stop it
    pub notes: Vec<String>,
    /// the packages Vellum takes away by itself as leftover dependencies, each also said in `notes`: a change of them
    /// as much as a step's
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub also: Vec<String>,
    /// a package it adds or upgrades loads into the tablet's interface (it needs xovi), so the interface has to start
    /// again to load it; a command-line tool such as jq does not
    pub restart: bool,
}

impl<'a> World<'a> {
    pub fn new(index: &'a [Package], os: &str, machine: &str, installed: &BTreeMap<String, String>, world: &[String]) -> World<'a> {
        let mut system = BTreeMap::new();
        if !os.is_empty() {
            system.insert(OS.to_string(), format!("{os}-r0"));
        }
        system.insert("/bin/sh".to_string(), String::new());
        if let Some((d, also)) = device(machine) {
            system.insert(d.to_string(), "1.0.0-r0".to_string());
            for a in also {
                system.insert(a.to_string(), String::new());
            }
        }
        let installed = installed.iter().filter(|(n, _)| !system_name(n)).map(|(n, v)| (n.clone(), v.clone())).collect();
        let world = world.iter().map(|w| w.split(['<', '>', '=', '~', '@']).next().unwrap_or("").to_string()).filter(|w| !w.is_empty()).collect();
        World { index, system, installed, world }
    }

    /// Whether the system meets a dependency on one of its own names.
    fn system_meets(&self, d: &Dep) -> bool {
        let has = self.system.get(&d.name).is_some_and(|v| v.is_empty() && d.limit.is_none() || !v.is_empty() && d.allows(v));
        has != d.not
    }

    /// Why a package version cannot go on this tablet, in words, or None when it can.
    pub fn unfit(&self, p: &Package) -> Option<String> {
        let mut os = Vec::new();
        let mut models = Vec::new();
        let mut not_models = Vec::new();
        for d in p.depends.iter().filter(|d| system_name(&d.name)) {
            if d.name == OS {
                os.push(d.words());
            } else if DEVICES.contains(&d.name.as_str()) {
                if d.not { not_models.push(d) } else { models.push(d) }
            }
        }
        let fits = p.depends.iter().filter(|d| system_name(&d.name)).all(|d| self.system_meets(d));
        if fits {
            return None;
        }
        let os_fits = p.depends.iter().filter(|d| d.name == OS).all(|d| self.system_meets(d));
        let now = self.system.get(OS).map(|v| v.trim_end_matches("-r0").to_string()).unwrap_or_default();
        if !os_fits {
            return Some(format!("needs software {}; the tablet has {}", os.join(" and "), if now.is_empty() { "an unknown one".into() } else { now }));
        }
        let mine = self.system.keys().find(|k| DEVICES.contains(&k.as_str())).map_or("this tablet", |d| model_words(d));
        if let Some(d) = models.iter().find(|d| !self.system_meets(d)) {
            return Some(format!("only for the {}", model_words(&d.name)));
        }
        if not_models.iter().any(|d| !self.system_meets(d)) {
            return Some(format!("not for the {mine}"));
        }
        Some("not for this tablet".into())
    }

    /// Whether a package loads into the tablet's interface: it is xovi, or needs xovi through what it depends on.
    pub fn loads_in_ui(&self, name: &str) -> bool {
        let mut seen = BTreeSet::new();
        let mut todo = vec![name.to_string()];
        while let Some(n) = todo.pop() {
            if n == "xovi" {
                return true;
            }
            if !seen.insert(n.clone()) {
                continue;
            }
            let Some(p) = self.best(&n, None).or_else(|| self.record(&n)).or_else(|| self.newest(&n)) else { continue };
            todo.extend(p.depends.iter().filter(|d| !d.not && !system_name(&d.name)).map(|d| d.name.clone()));
        }
        false
    }

    /// Sets the plan's `restart`: whether a package it adds or upgrades loads into the interface.
    pub fn mark_restart(&self, plan: &mut Plan) {
        plan.restart = plan.steps.iter().any(|s| s.verb != "remove" && self.loads_in_ui(&s.name));
    }

    /// Every version of a name, newest first.
    fn versions(&self, name: &str) -> Vec<&'a Package> {
        let mut v: Vec<&Package> = self.index.iter().filter(|p| p.name == name).collect();
        v.sort_by(|a, b| compare(&b.version, &a.version));
        v
    }

    /// The newest version of a name that fits this tablet and meets `want`.
    pub fn best(&self, name: &str, want: Option<&Dep>) -> Option<&'a Package> {
        self.versions(name).into_iter().find(|p| self.unfit(p).is_none() && want.is_none_or(|d| d.allows(&p.version)))
    }

    /// The newest version of a name, whether it fits or not.
    pub fn newest(&self, name: &str) -> Option<&'a Package> {
        self.versions(name).into_iter().next()
    }

    /// The index's record of an installed package: its installed version, or else its newest.
    pub fn record(&self, name: &str) -> Option<&'a Package> {
        let v = self.installed.get(name)?;
        self.index.iter().find(|p| p.name == name && &p.version == v).or_else(|| self.newest(name))
    }

    /// Whether `p` meets dependency `d`: by its own name, or by a name it provides.
    fn meets(p: &Package, d: &Dep) -> bool {
        (p.name == d.name && d.allows(&p.version)) || p.provides.iter().any(|pr| pr.name == d.name && pr.limit.as_ref().is_none_or(|(_, v)| d.allows(v)) && (pr.limit.is_some() || d.limit.is_none()))
    }

    /// The installed package that meets a dependency, if one does.
    fn installed_meeting(&self, d: &Dep) -> Option<String> {
        if self.installed.get(&d.name).is_some_and(|v| d.allows(v)) {
            return Some(d.name.clone());
        }
        self.installed.keys().find(|n| self.record(n).is_some_and(|r| r.name != d.name && Self::meets(r, d))).cloned()
    }

    /// Adds `p` and what it needs to `chosen`, dependencies before what needs them.
    fn add(&self, p: &'a Package, why: String, chosen: &mut Vec<(&'a Package, String)>, plan: &mut Plan) {
        if chosen.iter().any(|(c, _)| c.name == p.name) {
            return;
        }
        // held while its dependencies are added, so a loop ends
        chosen.push((p, why));
        let at = chosen.len() - 1;
        for d in p.depends.iter().filter(|d| !d.not && !system_name(&d.name)) {
            if chosen.iter().any(|(c, _)| Self::meets(c, d)) || self.installed_meeting(d).is_some() {
                continue;
            }
            let because = format!("{} needs it", p.name);
            if let Some(dep) = self.best(&d.name, Some(d)) {
                self.add(dep, because, chosen, plan);
                continue;
            }
            // a name others provide, as "launcher"
            let mut providers: Vec<&Package> = Vec::new();
            for q in self.index.iter().filter(|q| q.provides.iter().any(|pr| pr.name == d.name)) {
                if let Some(b) = self.best(&q.name, None).filter(|b| Self::meets(b, d)) {
                    if !providers.iter().any(|x| x.name == b.name) {
                        providers.push(b);
                    }
                }
            }
            providers.sort_by(|a, b| a.name.cmp(&b.name));
            match providers.split_first() {
                Some((first, others)) => {
                    if !others.is_empty() {
                        plan.notes.push(format!("{} needs a {}: {} is chosen; {} would do too", p.name, d.name, first.name, others.iter().map(|o| o.name.as_str()).collect::<Vec<_>>().join(", ")));
                    }
                    self.add(first, because, chosen, plan);
                }
                None => {
                    let words = match self.newest(&d.name) {
                        Some(n) => match self.unfit(n) {
                            Some(why) => format!("{} needs {}, which {why}", p.name, d.name),
                            None => format!("{} needs {} {}, which Vellum does not offer", p.name, d.name, d.words()),
                        },
                        None => format!("{} needs {}, which Vellum does not offer", p.name, d.name),
                    };
                    plan.problems.push(words);
                }
            }
        }
        // after its dependencies
        let me = chosen.remove(at);
        chosen.push(me);
    }

    /// Packages that may not be together: one of `chosen` excludes an installed or chosen one, or the other way round.
    fn conflicts(&self, chosen: &[(&'a Package, String)], plan: &mut Plan) {
        let mut all: Vec<&Package> = chosen.iter().map(|(p, _)| *p).collect();
        let fresh: BTreeSet<&str> = all.iter().map(|p| p.name.as_str()).collect();
        all.extend(self.installed.keys().filter(|n| !fresh.contains(n.as_str())).filter_map(|n| self.record(n)));
        for p in &all {
            for d in p.depends.iter().filter(|d| d.not && !system_name(&d.name)) {
                for q in all.iter().filter(|q| q.name != p.name && Self::meets(q, d)) {
                    if fresh.contains(p.name.as_str()) || fresh.contains(q.name.as_str()) {
                        let line = format!("{} cannot be installed together with {}", p.name, q.name);
                        if !plan.problems.contains(&line) {
                            plan.problems.push(line);
                        }
                    }
                }
            }
        }
    }

    /// Packages Vellum adds by themselves once the plan is done (`i:`, as the model's part of a package).
    fn automatic(&self, chosen: &[(&'a Package, String)], plan: &mut Plan) {
        let has = |d: &Dep| self.system_meets(d) || chosen.iter().any(|(c, _)| Self::meets(c, d)) || self.installed_meeting(d).is_some();
        let names: BTreeSet<&str> = self.index.iter().filter(|p| !p.install_if.is_empty()).map(|p| p.name.as_str()).collect();
        for name in names {
            if self.installed.contains_key(name) || chosen.iter().any(|(c, _)| c.name == name) {
                continue;
            }
            if let Some(p) = self.best(name, None) {
                // a condition on something the plan adds: the plan is what makes it come
                let touched = p.install_if.iter().any(|d| chosen.iter().any(|(c, _)| Self::meets(c, d)));
                if touched && p.install_if.iter().all(has) {
                    plan.steps.push(Step { verb: "auto", name: p.name.clone(), from: String::new(), to: p.version.clone(), why: "Vellum adds it for this model".into() });
                }
            }
        }
    }

    fn steps_of(&self, chosen: &[(&'a Package, String)], plan: &mut Plan) {
        for (p, why) in chosen {
            let (verb, from) = match self.installed.get(&p.name) {
                Some(v) => ("upgrade", v.clone()),
                None => ("add", String::new()),
            };
            plan.steps.push(Step { verb, name: p.name.clone(), from, to: p.version.clone(), why: why.clone() });
        }
    }

    pub fn install(&self, name: &str) -> Plan {
        let mut plan = Plan::default();
        if REPLACED.contains(&name) {
            plan.problems.push(format!("{name} is not offered: this server installs its own Tailscale, from the tablet's Tools tab"));
            return plan;
        }
        if self.installed.contains_key(name) {
            plan.problems.push(format!("{name} is installed"));
            return plan;
        }
        let Some(p) = self.best(name, None) else {
            plan.problems.push(match self.newest(name) {
                Some(n) => format!("{name} {}", self.unfit(n).unwrap_or_else(|| "has no version for this tablet".into())),
                None => format!("Vellum does not offer {name}"),
            });
            return plan;
        };
        let mut chosen = Vec::new();
        self.add(p, String::new(), &mut chosen, &mut plan);
        self.conflicts(&chosen, &mut plan);
        self.steps_of(&chosen, &mut plan);
        self.automatic(&chosen, &mut plan);
        plan
    }

    /// The newest version of an installed package this tablet can take, when it is newer than the installed one.
    pub fn upgrade_of(&self, name: &str) -> Option<&'a Package> {
        let have = self.installed.get(name)?;
        self.best(name, None).filter(|b| compare(&b.version, have).is_gt())
    }

    /// One package's upgrade, or all of them with `None`.
    pub fn upgrade(&self, name: Option<&str>) -> Plan {
        let mut plan = Plan::default();
        let names: Vec<String> = match name {
            Some(n) if !self.installed.contains_key(n) => {
                plan.problems.push(format!("{n} is not installed"));
                return plan;
            }
            Some(n) if REPLACED.contains(&n) => {
                plan.problems.push(format!("{n} is not offered: this server installs its own Tailscale, from the tablet's Tools tab"));
                return plan;
            }
            Some(n) => vec![n.to_string()],
            // Vellum's packages a Server package replaces are never updated with the rest: their daemon would restart
            None => self.installed.keys().filter(|n| !REPLACED.contains(&n.as_str())).cloned().collect(),
        };
        let mut chosen = Vec::new();
        for n in &names {
            if let Some(b) = self.upgrade_of(n) {
                self.add(b, String::new(), &mut chosen, &mut plan);
            }
        }
        if chosen.is_empty() {
            plan.problems.push(match name {
                Some(n) => format!("{n} is the newest version this tablet can take"),
                None => "every package is the newest version this tablet can take".into(),
            });
            return plan;
        }
        self.conflicts(&chosen, &mut plan);
        self.steps_of(&chosen, &mut plan);
        self.automatic(&chosen, &mut plan);
        plan
    }

    /// The installed packages that need `name`, directly, and that nothing else left in place could serve.
    fn needing(&self, name: &str, going: &BTreeSet<String>) -> Vec<String> {
        let Some(gone) = self.record(name).cloned().or_else(|| self.installed.get(name).map(|v| Package { name: name.into(), version: v.clone(), ..empty() })) else {
            return Vec::new();
        };
        self.installed
            .keys()
            .filter(|n| !going.contains(*n) && n.as_str() != name)
            .filter(|n| {
                self.record(n).is_some_and(|r| {
                    r.depends.iter().filter(|d| !d.not && !system_name(&d.name)).any(|d| {
                        Self::meets(&gone, d)
                            && !self.installed.keys().any(|o| o != name && !going.contains(o) && o != *n && self.record(o).is_some_and(|or| Self::meets(or, d)))
                    })
                })
            })
            .cloned()
            .collect()
    }

    pub fn remove(&self, name: &str) -> Plan {
        let mut plan = Plan::default();
        if !self.installed.contains_key(name) {
            plan.problems.push(format!("{name} is not installed"));
            return plan;
        }
        if KEPT.contains(&name) {
            plan.problems.push(format!("{name} is part of Vellum and stays"));
            return plan;
        }
        // what needs it, and what needs those, until nothing more does
        let mut going: BTreeSet<String> = BTreeSet::from([name.to_string()]);
        let mut order: Vec<(String, String)> = vec![(name.to_string(), String::new())];
        let mut i = 0;
        while i < order.len() {
            let (n, _) = order[i].clone();
            for m in self.needing(&n, &going) {
                if going.insert(m.clone()) {
                    order.push((m, format!("it needs {n}")));
                }
            }
            i += 1;
        }
        if let Some(k) = order.iter().find(|(n, _)| KEPT.contains(&n.as_str())) {
            plan.problems.push(format!("{} needs it, and {} is part of Vellum", k.0, k.0));
        }
        // those that need it go first
        for (n, why) in order.iter().rev() {
            plan.steps.push(Step { verb: "remove", name: n.clone(), from: self.installed.get(n).cloned().unwrap_or_default(), to: String::new(), why: why.clone() });
        }
        // what came only as their dependency, which Vellum takes away with them
        let left: BTreeSet<&String> = self.world.iter().filter(|w| !going.contains(*w) && self.installed.contains_key(*w)).collect();
        let mut kept: BTreeSet<String> = BTreeSet::new();
        let mut todo: Vec<String> = left.iter().map(|s| s.to_string()).collect();
        todo.extend(KEPT.iter().filter(|k| self.installed.contains_key(**k)).map(|k| k.to_string()));
        while let Some(n) = todo.pop() {
            if !kept.insert(n.clone()) {
                continue;
            }
            if let Some(r) = self.record(&n) {
                for d in r.depends.iter().filter(|d| !d.not && !system_name(&d.name)) {
                    if let Some(m) = self.installed_meeting(d) {
                        todo.push(m);
                    }
                }
            }
        }
        for n in self.installed.keys().filter(|n| !going.contains(*n) && !kept.contains(*n) && !self.world.contains(*n)) {
            plan.notes.push(format!("Vellum also removes {n}, which nothing else needs"));
            plan.also.push(n.clone());
        }
        plan
    }
}

fn empty() -> Package {
    Package {
        name: String::new(),
        version: String::new(),
        arch: String::new(),
        description: String::new(),
        url: String::new(),
        license: String::new(),
        origin: String::new(),
        size: 0,
        depends: Vec::new(),
        provides: Vec::new(),
        install_if: Vec::new(),
        built: 0,
    }
}
