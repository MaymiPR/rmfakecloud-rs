// What the tablet's tabs share: the link's rows read as words, the device's state and name, and the folders of the
// tablet's page.
import { pieceMark } from "../../ui/PieceRow";
import { ago } from "../../ui/time";

// The Server packages a connection puts on a tablet, by the names the Connections pages give them: each with its state
// and its own Install, Update, Repair or Remove, on the tablet's page. Convert and Triple-tap install from Mods
// only, and Vellum's packages are Mods' too. `client`: the piece's config.qml, which Repair writes again; `remove`: the action that takes it off;
// `does` and `removeDoes`: what its dialogs say it does, and `calm`: it never restarts the tablet's app.
export const OPTIONAL = [
  { field: "tripletap", name: "rmTripletap", action: "install-tripletap", desc: "Brings the mods back after a restart: press the power button three times.", rust: "xovi-tripletap repair" },
  { field: "converter", name: "rmConverter", action: "install-converter", remove: "remove-converter", desc: "Turns a PDF into a notebook, and back, from a document's More menu.", tried: true },
  { field: "obsidian", name: "rmObsidian patches", action: "install-obsidian", client: "rmobsidian", desc: "The Obsidian entry in a document's menu. Needs the Obsidian connection.", tried: true },
  { field: "paprika", name: "rmPaprika app", action: "install-paprika", client: "rmpaprika", desc: "Recipes, pantry and groceries from Paprika. Needs the Paprika connection.", tried: true },
  { field: "keepawake", name: "rmKeepAwake", action: "install-keepawake", remove: "remove-keepawake", repairAs: "repair-keepawake", calm: true, desc: "Keeps the tablet from locking and sleeping, for a while or until it is turned off.",
    does: "rmKeepAwake goes on the tablet, the release this server pins. Its switch is on this tab, under On the tablet.",
    removeDoes: "rmKeepAwake leaves the tablet; the tablet locks and sleeps as it did before." },
  { field: "tailscale", name: "Tailscale", action: "install-tailscale", remove: "remove-tailscale", calm: true, desc: "Reaches the tablet over your tailnet, with the sign-in it has.",
    does: "Tailscale's own programs, the release this server pins, go in a folder of this server's on the tablet and run on the sign-in the tablet has. The Tailscale that runs now stops once, and a link over Tailscale drops for a moment. Once it holds, it starts at each boot by itself; if it does not hold, the Tailscale that ran before runs again.",
    removeDoes: "Its programs go and the tablet leaves your tailnet; its sign-in stays on the tablet for a later install." },
];

// A client's config.qml, checked by the server against the token it accepts.
export const CONFIG = {
  ok: ["good", "Connected", ""],
  refused: ["bad", "Token refused", "The tablet's token no longer works."],
  address: ["bad", "Old address", "The tablet calls another address."],
  lately: ["bad", "Token refused", "The tablet still sends an older token."],
};

// What reMarkable UI runs, as the last read found it: the mods and what they need, each a word with its
// colour. A row shows only what the tablet has.
export function interfaceRows(link) {
  const sys = link.system || {};
  const v = (name) => (sys[`${name}version`] || "").replace(/-r\d+$/, "");
  const ver = (name) => (v(name) ? `Version ${v(name)}.` : "");
  const table = () => {
    if (sys.hashtab !== "yes") return ["bad", "Missing", "Rebuild it."];
    if (!sys.hashtabos) return ["unknown", "Present", ""];
    if (sys.os && sys.hashtabos !== sys.os) return ["warn", "Rebuild", `Built for ${sys.hashtabos}; the tablet runs ${sys.os}.`];
    return ["good", "Matches", `Built for ${sys.hashtabos}.`];
  };
  const vellumBehind = sys.vellumos && sys.os && sys.vellumos !== sys.os;
  const rows = [];
  if (sys.mods) {
    rows.push(sys.mods === "none"
      ? { name: "reMarkable UI", desc: "Restart it to bring it back.", tone: "bad", word: "Stopped", brief: "reMarkable UI stopped" }
      : { name: "reMarkable UI", desc: "", tone: "good", word: "Running" });
  }
  if (sys.xovi === "yes") {
    rows.push({
      name: "Mods",
      desc: sys.mods === "yes" ? `xovi ${v("xovi")}`.trim() : "Restart to load them.",
      ...(sys.mods === "yes" ? { tone: "good", word: "Running" } : sys.mods === "no" ? { tone: "bad", word: "Not running", brief: "Mods not running" } : { tone: "unknown", word: "reMarkable UI stopped" }),
    });
  }
  if (sys.qrr === "yes") {
    const [tone, word, why] = table();
    rows.push({ name: "Hashtable", desc: [why, v("qrr") && `qt-resource-rebuilder ${v("qrr")}.`].filter(Boolean).join(" "), tone, word });
  }
  if (sys.appload === "yes") rows.push({ name: "AppLoad", desc: ver("appload"), tone: "good", word: "Installed" });
  if (sys.vellum === "yes") {
    rows.push(vellumBehind
      ? { name: "Vellum", desc: `Set up on ${sys.vellumos}. Upgrade Vellum from Mods.`, tone: "warn", word: "Upgrade" }
      : { name: "Vellum", desc: ver("vellum"), tone: "good", word: "Installed" });
  }
  return rows;
}

// The tablet's system, read only but for the switch: the software, an update waiting, the next start's partition.
// Shown once it is read.
export function osRows(link) {
  const sys = link.system || {};
  const rows = [{
    name: "reMarkable OS",
    desc: [link.version, link.tested === false && misfit(link)].filter(Boolean).join(". "),
    tone: link.tested === false ? "warn" : "good",
    word: link.tested === false ? "Not tested" : "Tested",
  }];
  if (!sys.os) return rows;
  const part = (p) => (p || "").replace(/^\/dev\//, "");
  if (sys.pending) {
    rows.push(sys.pending === "1"
      ? { name: "Update", desc: "Installs at the next restart.", tone: "warn", word: "Waiting", brief: "Update waiting" }
      : { name: "Update", desc: "", tone: "good", word: "None waiting" });
  }
  if (sys.active) {
    // the system partitions 2 and 3 are A and B; any other name is said as the tablet gives it
    const letter = (p) => ({ 2: "Partition A", 3: "Partition B" })[(part(p).match(/p(\d+)$/) || [])[1]] || part(p);
    rows.push({ name: "Next start", desc: "", tone: "unknown", word: letter(sys.next || sys.active) });
  }
  return rows;
}

// Automatic updates as the tablet has them: its own switch stops or starts the update service at once, and writes its
// settings file later, so a service that does not run says off before the file does.
export function updatesOf(link) {
  const sys = link.system || {};
  if (!sys.os) return null;
  const off = sys.autoupdate === "off" || (!!sys.engine && sys.engine !== "active");
  return { off, stillRuns: sys.autoupdate === "off" && sys.engine === "active" };
}

// A piece the owner's Rust tool does on the tablet: shown at its own version, never replaced with the original from
// here; after an OS update its own repair command puts its system files back.
// A Rust tool's line: which tool it is (where the row does not name it), and the repair a software update asks for.
export const rustTool = (piece, repair, named = true) => !piece?.tool ? "" : [named && `By ${piece.tool}.`, piece.repair && `A software update took its system files: run ${repair} on the tablet.`].filter(Boolean).join(" ");

export const asSummary = (rows) => rows.map((r) => [r.tone, r.word, r.name, r.brief]);

// After a software update the patches may not fit: the link's actions wait for a server made for that software.
export const misfit = (link) => `The reMarkable UI patches are tested on ${link.patchesFor}.`;

// A device is shown green while it is connected (its notification socket is open, as the tablet keeps it while
// awake), or when it used the sync api in the last 15 minutes (an app without the socket).
const FRESH = 15 * 60 * 1000;
export const status = (d) => {
  const recent = !!d.lastSeen && Date.now() - new Date(d.lastSeen).getTime() < FRESH;
  const said = d.connected ? "Connected now" : d.lastSeen ? `Active ${ago(d.lastSeen)}` : "Not active yet";
  return { mood: d.connected || recent ? "ok" : "off", title: said };
};
// the owner's name for it, or else its product ("reMarkable Paper Pro Move") or an app's own description
export const nameOf = (d) => (d.named ? d.description : d.product || d.description || d.id);

// The folders of a tablet's page, each a page of its own, as the integrations' settings are.
export const SECTIONS = {
  cloud: { name: "Cloud", icon: "sync", desc: "Sync, patches, repairs" },
  interface: { name: "reMarkable UI", icon: "screen", desc: "reMarkable UI and its mods" },
  os: { name: "reMarkable OS", icon: "tablet", desc: "Partition A and B, updates" },
  tools: { name: "Tools", icon: "gear", desc: "Settings, files" },
  manage: { name: "Manage", icon: "tablet", desc: "Rename, remove" },
};

// The rows of each folder and their states, read from the link as the last read found it.
export function tabletView(link, state) {
  const sync = state.mood === "ok" ? ["good", "Active"] : ["unknown", "Idle"];
  // each client's config.qml, in the group it belongs to; the Home cloud page's is the patches' own
  const configs = link?.configs || {};
  const patchesBroken = configs.homecloud && configs.homecloud.state !== "ok";
  const cloud = link ? [[...sync, "Sync"], patchesBroken ? ["bad", "token refused", "Patches"] : [...pieceMark(link.pieces?.patches), "Patches"], [...pieceMark(link.pieces?.proxy), "Cloud proxy"]] : [];
  const iface = link ? interfaceRows(link) : [];
  const ifaceFine = iface.some((r) => r.name === "Mods" && r.word === "Running") ? "Running" : "All set";
  const os = link ? osRows(link) : [];
  const updates = link ? updatesOf(link) : null;
  // the optional pieces: the ones this server has for the tablet (all, before the link's first read); an installed
  // one counts in Interface's state, a refused token as red
  const pieces = link?.pieces || {};
  const offered = OPTIONAL.filter((p) => !Object.keys(pieces).length || pieces[p.field]);
  const optionalMarks = offered.filter((p) => pieces[p.field] && pieces[p.field].state !== "none").map((p) => {
    const cfg = p.client && CONFIG[configs[p.client]?.state];
    return cfg && cfg[0] === "bad" ? [cfg[0], cfg[1], p.name] : [...pieceMark(pieces[p.field]), p.name];
  });
  // Update all: the installed pieces with an update, never one that is not installed
  const updatable = offered.filter((p) => pieces[p.field]?.state === "update" && !pieces[p.field].tool);
  const ifaceRows = [...asSummary(iface), ...optionalMarks];
  return { sync, configs, patchesBroken, cloud, iface, ifaceFine, os, updates, pieces, offered, optionalMarks, updatable, ifaceRows };
}
