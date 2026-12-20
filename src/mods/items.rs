//! The pieces this server puts on a tablet itself (its patches, triple-tap, the Obsidian and Paprika clients, the
//! converter, Keep awake). Mods lists two of them next to Vellum's packages, as Server packages: Convert and
//! Triple-tap, which install only from there. None installs by itself: each is chosen, with the Vellum packages it
//! needs (xovi, qt-resource-rebuilder, AppLoad), in one plan. The others install from their connection's page or the
//! tablet's Tools tab, and are here for the update plan.
//!
//! An item is installed by the link's own action for it, which pins and checks its files; its state is the link's
//! (`link::pieces`). The package manager only plans and orders: Vellum's packages first, then the items.

use super::resolve::{Plan, Step, World};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;

/// The filter the items are listed under.
pub const SOURCE: &str = "homecloud";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    /// the item's name in the list and in a plan
    pub name: &'static str,
    pub title: &'static str,
    /// one line of why
    pub why: &'static str,
    /// the piece's name in the link's states
    pub piece: &'static str,
    /// the link action that installs or updates it, and the one that removes it, when there is one
    pub install: &'static str,
    pub remove: Option<&'static str>,
    /// the Vellum packages it needs on the tablet
    pub needs: &'static [&'static str],
    /// it is loaded by xovi with the interface: the first one installed offers triple-tap
    pub is_mod: bool,
    /// its link action stops and starts the tablet's app (the link's `restarts_interface`)
    pub restarts: bool,
    /// what the owner should know before it goes on, said in the dialog
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<&'static str>,
    /// it installs from Mods, as a Server package there; the others install from their connection or from the
    /// tablet's Tools tab, and are here for the update plan only
    #[serde(skip)]
    pub in_mods: bool,
}

/// Item names start with this, so none is taken for one of Vellum's packages (Vellum has its own tripletap).
pub const PREFIX: &str = "homecloud-";
pub const TRIPLETAP: &str = "homecloud-tripletap";

pub const ITEMS: &[Item] = &[
    Item {
        name: "homecloud-pages",
        title: "rmfakecloud-rs patches",
        why: "The rmfakecloud-rs panel in the tablet's settings, and pairing without typing the code.",
        piece: "patches",
        install: "install-patches",
        remove: None,
        needs: &["xovi", "qt-resource-rebuilder"],
        is_mod: true,
        restarts: true,
        note: None,
        in_mods: false,
    },
    Item {
        name: TRIPLETAP,
        title: "Triple-tap",
        why: "Brings the mods back after a restart: press the power button three times.",
        piece: "tripletap",
        install: "install-tripletap",
        remove: None,
        needs: &["xovi"],
        is_mod: false,
        restarts: true,
        note: None,
        in_mods: true,
    },
    Item {
        name: "homecloud-obsidian",
        title: "Send to vault",
        why: "The Obsidian entry in a document's menu. Needs the Obsidian integration.",
        piece: "obsidian",
        install: "install-obsidian",
        remove: None,
        needs: &["xovi", "qt-resource-rebuilder"],
        is_mod: true,
        restarts: true,
        note: None,
        in_mods: false,
    },
    Item {
        name: "homecloud-paprika",
        title: "rmPaprika app",
        why: "Recipes, pantry and groceries from Paprika on the tablet. Needs the Paprika integration.",
        piece: "paprika",
        install: "install-paprika",
        remove: None,
        needs: &["xovi", "qt-resource-rebuilder", "appload"],
        is_mod: true,
        restarts: true,
        note: None,
        in_mods: false,
    },
    Item {
        name: "homecloud-converter",
        title: "Convert",
        why: "Turns a PDF into a notebook, and back, from a document's More menu.",
        piece: "converter",
        install: "install-converter",
        remove: Some("remove-converter"),
        needs: &["xovi", "qt-resource-rebuilder"],
        is_mod: true,
        restarts: false,
        note: None,
        in_mods: true,
    },
    Item {
        name: "homecloud-keepawake",
        title: "Keep awake",
        why: "Keeps the tablet from locking and sleeping, for a while or until it is turned off.",
        piece: "keepawake",
        install: "install-keepawake",
        remove: Some("remove-keepawake"),
        needs: &[],
        is_mod: false,
        restarts: false,
        note: Some("The tablet stays unlocked and uses battery while this is on."),
        in_mods: false,
    },
];

pub fn item(name: &str) -> Option<&'static Item> {
    ITEMS.iter().find(|i| i.name == name)
}

/// An item's state from the link's piece states: none, installed, update or changed; "unknown" before the link's
/// first read, and "unavailable" when the link read the tablet but this server has nothing to install (an image
/// without the converter, an older dispatcher).
pub fn state(pieces: &BTreeMap<&'static str, crate::link::pieces::Piece>, it: &Item) -> &'static str {
    match pieces.get(it.piece).map(|p| p.state) {
        Some("current") => "installed",
        Some("none") => "none",
        Some(s @ ("update" | "changed")) => s,
        _ if pieces.is_empty() => "unknown",
        _ => "unavailable",
    }
}

/// The items Mods lists and installs, as Server packages: Convert and Triple-tap.
pub fn listed() -> impl Iterator<Item = &'static Item> {
    ITEMS.iter().filter(|i| i.in_mods)
}

/// The rows of the items for the list, in the shape of the packages' rows.
pub fn rows(pieces: &BTreeMap<&'static str, crate::link::pieces::Piece>) -> Vec<Value> {
    listed()
        .map(|it| {
            let p = pieces.get(it.piece);
            json!({
                "name": it.name,
                "source": SOURCE,
                "title": it.title,
                "description": it.why,
                "version": p.map_or("", |p| p.pinned.as_str()),
                "installed": p.map_or("", |p| p.installed.as_str()),
                "state": state(pieces, it),
                "needs": it.needs,
                "notWith": [],
                "fits": true,
                "why": "",
                "chosen": false,
                "kept": false,
                "removable": it.remove.is_some(),
                // a software update took its system files: its Repair, on the Tools tab, puts them back
                "repair": p.is_some_and(|p| p.repair),
                "license": "",
                "url": "",
                "size": 0,
            })
        })
        .collect()
}

/// A plan for several names at once, Vellum's packages and items mixed: Vellum's steps for the packages asked for
/// and for what the items need, and the items in order.
#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Selection {
    #[serde(flatten)]
    pub plan: Plan,
    /// the Vellum packages to add, in the order they run: the ones asked for, then what items need
    pub vellum: Vec<String>,
    /// the items to install, in the order they run, with the link action of each
    pub items: Vec<Item>,
    /// triple-tap is recommended: what goes on loads into the interface, and the tablet has no triple-tap
    pub offer_tripletap: bool,
    /// the recommendation starts ticked: its first time on this tablet
    pub tripletap_ticked: bool,
}

/// Works out what installing `names` does on a tablet. `pieces` is the link's view of it; `asked` says whether the
/// triple-tap offer was answered for this tablet.
pub fn select(w: &World, pieces: &BTreeMap<&'static str, crate::link::pieces::Piece>, names: &[String], asked: bool) -> Selection {
    let mut sel = Selection::default();
    let mut seen = Vec::new();
    let mut wanted: Vec<String> = Vec::new();
    for name in names {
        if seen.contains(name) {
            continue;
        }
        seen.push(name.clone());
        match item(name).filter(|it| it.in_mods) {
            Some(it) => {
                // installed, it goes on again only to repair what a software update took
                let repair = pieces.get(it.piece).is_some_and(|p| p.repair);
                match state(pieces, it) {
                    "installed" if !repair => {
                        sel.plan.problems.push(format!("{} is installed", it.title));
                        continue;
                    }
                    "unavailable" => {
                        sel.plan.problems.push(format!("{} is not offered by this server for this tablet", it.title));
                        continue;
                    }
                    _ => {}
                }
                for n in it.needs {
                    if !w.installed.contains_key(*n) && !wanted.iter().any(|x| x == n) {
                        wanted.push(n.to_string());
                    }
                }
                sel.items.push(*it);
            }
            None if item(name).is_some() => sel.plan.problems.push(format!("{name} installs from its connection's page or the tablet's Tools tab, not from Mods")),
            None if name.starts_with(PREFIX) => sel.plan.problems.push(format!("{name} is not one of this server's pieces")),
            None if super::valid_name(name) => {
                if !wanted.contains(name) {
                    wanted.push(name.clone());
                }
            }
            None => sel.plan.problems.push(format!("{name} is not a package name")),
        }
    }
    // triple-tap goes last but one: after the mods it brings back, before nothing else
    sel.items.sort_by_key(|i| i.name == TRIPLETAP);
    for name in &wanted {
        let p = w.install(name);
        for s in p.steps {
            if !sel.plan.steps.iter().any(|x| x.name == s.name) {
                let why = if names.contains(name) {
                    s.why
                } else if s.why.is_empty() {
                    needed_by(&sel.items, name)
                } else {
                    s.why
                };
                sel.plan.steps.push(Step { why, ..s });
            }
        }
        sel.plan.problems.extend(p.problems);
        for n in p.notes {
            if !sel.plan.notes.contains(&n) {
                sel.plan.notes.push(n);
            }
        }
        sel.vellum.push(name.clone());
    }
    // Triple-tap is recommended with every install that loads into the interface, so needs its start, while the
    // tablet has none: until then the mods are gone after a restart. It is ticked the first time, and left for the
    // owner to tick once the offer was answered
    let loads = sel.plan.steps.iter().any(|s| s.verb != "remove" && w.loads_in_ui(&s.name)) || sel.items.iter().any(|i| i.is_mod);
    let tripletap_there = item(TRIPLETAP).is_some_and(|t| state(pieces, t) != "none");
    sel.offer_tripletap = loads && !tripletap_there && !sel.items.iter().any(|i| i.name == TRIPLETAP);
    sel.tripletap_ticked = sel.offer_tripletap && !asked;
    sel
}

fn needed_by(items: &[Item], package: &str) -> String {
    let by: Vec<&str> = items.iter().filter(|i| i.needs.contains(&package)).map(|i| i.title).collect();
    if by.is_empty() {
        String::new()
    } else {
        format!("{} needs it", by.join(" and "))
    }
}
