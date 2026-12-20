/* The tablet: Overview, Mods, Backups, Software, Tools. Each page answers every prototype state:
   normal, busy, needs you, away, empty (paired but not linked), loading, error (another device answers). */

/* ---------- every slow or risky action, in one table: what it does, what the tablet does, the steps ---------- */
const ACTS = {
  reconnect: { q: "Reconnect Paper Pro Move?", does: "Sets up its link to this server again after a software update.", tablet: "Restarts its app once · about 1 minute", restart: 1, go: "Reconnect", steps: ["Reaching the tablet", "Setting up the link", "Restarting its app"], done: "Connected again", doneSub: "Syncing now. Mods and extras were set up again too." },
  repair: { q: "Repair the Paprika app?", does: "Gives the app on the tablet the server's new key, so it works again.", tablet: "No restart · a few seconds", go: "Repair", steps: ["Writing the new key", "Checking"], done: "Paprika works again" },
  backup: { confirm: false, q: "Back up now", tablet: "No restart · you can keep writing", long: 1, go: "Back up", steps: ["Reading settings", "Copying documents", "Packing and checking"], detail: "412 of 1,280 documents · 356 MB of 1.1 GB", time: "about 2 min left", speed: 1300, done: "Backed up just now", doneSub: "1,280 documents and settings · 1.1 GB · checked" },
  putback: { q: "Put back the backup of 12 Dec?", does: "Documents and settings go back to how they were then.", tablet: "Restarts its app once · about 3 minutes · what it replaces is kept on the tablet for 30 days", restart: 1, go: "Put back", steps: ["Checking the backup", "Keeping what it replaces", "Writing to the tablet", "Restarting its app"], done: "Put back the backup of 12 Dec", doneSub: "38 documents were replaced. They stay on the tablet until 11 Jan.", after: btn("Take back", "sm", "act(this,'takeback')") },
  takeback: { q: "Take back the 38 documents?", does: "They return as they were before the put back.", tablet: "Restarts its app once · about 1 minute", restart: 1, go: "Take back", steps: ["Writing to the tablet", "Restarting its app"], done: "38 documents taken back" },
  loadfile: { confirm: false, tablet: "", steps: ["Uploading", "Checking the file"], done: "Backup loaded: from 3 Nov", doneSub: "1,102 documents · it is now in the list", after: btn("Put back", "sm", "act(this,'putback',{q:'Put back the backup of 3 Nov?'})") },
  installos: { q: "Install 3.31.0.12?", does: "It is installed next to what runs now, which stays until you reboot.", tablet: "Keeps working while it installs · about 4 minutes · no restart", long: 1, go: "Install", steps: ["Downloading from reMarkable", "Checking", "Writing to standby"], detail: "182 of 294 MB", time: "about 1 min left", speed: 1300, done: "3.31.0.12 is ready", doneSub: "Reboot when it suits you. If it does not start, the tablet goes back by itself.", after: btn("Reboot into it", "primary sm", "act(this,'reboot')") },
  reboot: { q: "Reboot into 3.31.0.12?", does: "Starts the new version. 12 of your 16 mods work on it; the other 4 wait for their makers.", tablet: "Off for about 1 minute · if it does not start, it goes back to 3.30.0.1 by itself", restart: 1, go: "Reboot", steps: ["Rebooting", "Waiting for the tablet", "Reconnecting to this server"], done: "Running 3.31.0.12", doneSub: "3.30.0.1 is now your way back.", after: btn("Switch back", "sm", "act(this,'switchback')") },
  switchback: { q: "Switch back to 3.29.1.0?", does: "Starts the version in standby. Documents written since may not open there.", tablet: "Off for about 1 minute", restart: 1, go: "Switch back", steps: ["Rebooting", "Waiting for the tablet"], done: "Running 3.29.1.0 again" },
  restart: { q: "Restart its app?", does: "Closes and opens the tablet's reading app. Documents stay.", tablet: "Screen goes blank once · about 20 seconds", restart: 1, go: "Restart", steps: ["Closing the app", "Starting it again"], done: "Restarted" },
  nomods: { q: "Run without mods?", does: "The app runs plain until the next restart. Use it when a mod misbehaves.", tablet: "Restarts its app once · about 20 seconds", restart: 1, go: "Run without mods", steps: ["Restarting without mods"], done: "Running without mods", doneSub: "Until the next restart. Restart its app to load them again." },
  rebuild: { q: "Rebuild the mods' index?", does: "Fixes mods that stopped loading after an update.", tablet: "Asks for its passcode on the tablet, then restarts its app · about 2 minutes", restart: 1, go: "Rebuild", steps: ["Type the passcode on the tablet", "Rebuilding", "Restarting its app"], done: "Rebuilt: mods load again" },
  sysmods: { q: "Put back the mods' system files?", does: "After a software update: restores what the mods keep outside your files.", tablet: "Restarts its app once · about 1 minute", restart: 1, go: "Put back", steps: ["Writing", "Restarting its app"], done: "System files put back" },
  debug: { confirm: false, tablet: "Restarts its app, then runs 30 seconds with debug output, then restarts normally", restart: 1, steps: ["Restarting with debug output", "Collecting for 30 seconds", "Restarting normally"], done: "Collected what the mods printed", after: btn("Show", "sm", "dialog(debugOut(),true)") },
  checkos: { confirm: false, offline: 1, steps: ["Reading the mod list"], done: "On 3.31.0.12: 12 of 16 mods work", after: btn("See which", "sm", "dialog(modsOn())") },
  vellum: { q: "Remove the mod installer?", does: "Vellum leaves the tablet. Choose whether your mods stay.", tablet: "Restarts its app once · about 1 minute", restart: 1, go: "Remove", danger: 1, extra: `<label class="radio"><input type="radio" name="v" checked><span><b>Keep my mods</b><br><span class="muted">Only the installer goes. Mods keep working.</span></span></label><label class="radio"><input type="radio" name="v"><span><b>Remove the mods too</b><br><span class="muted">Every mod it installed, xovi and AppLoad among them.</span></span></label>`, steps: ["Removing", "Restarting its app"], done: "Mod installer removed · mods kept" },
  patches: { q: "Reinstall the patches?", does: "Only when the rmfakecloud-rs panel or Archive to server misbehaves.", tablet: "Restarts its app once · about 20 seconds", restart: 1, go: "Reinstall", steps: ["Installing", "Restarting its app"], done: "Patches reinstalled" },
  unlink: { q: "Unlink Paper Pro Move?", does: "This server stops setting it up. Syncing goes on and its backups stay.", tablet: "No restart", go: "Unlink", steps: ["Taking this server's key off the tablet"], done: "Unlinked", doneSub: "Syncing goes on. Link it again to set it up from here.", after: btn("Link again", "sm", "act(this,'link')") },
  link: { q: "Link Paper Pro Move?", does: "Puts this server's key on the tablet, so it can set it up from here.", tablet: "Needs its password once · no restart", go: "Link", steps: ["Reaching the tablet", "Putting the key on it"], done: "Linked" },
  forget: { q: "Forget Paper Pro Move here?", does: "For a tablet you no longer have. Its key stays on it; its backups stay here.", tablet: "Nothing is sent to the tablet", offline: 1, go: "Forget", danger: 1, steps: ["Forgetting"], done: "Forgotten here" },
  unpair: { q: "Unpair Paper Pro Move?", does: "It stops syncing with this server. Its documents and backups stay here.", tablet: "No restart · it signs out of this cloud", go: "Unpair", danger: 1, steps: ["Unpairing"], done: "Unpaired", doneSub: "Its documents and backups stay here." },
  sleepset: { q: "Use this picture as the sleep screen?", does: "sleep-cat.png, 1620 by 2160.", tablet: "Restarts its app once · about 20 seconds", restart: 1, go: "Use it", steps: ["Sending the picture", "Restarting its app"], done: "Sleep screen set" },
  sleepreset: { q: "Use the tablet's own sleep screen?", does: "Your picture is taken off.", tablet: "Restarts its app once · about 20 seconds", restart: 1, go: "Use its own", steps: ["Restarting its app"], done: "The tablet's own sleep screen again" },
  piece: { q: "Install triple-tap?", does: "Press power three times to bring the mods back.", tablet: "Restarts its app once · about 20 seconds", restart: 1, go: "Install", steps: ["Installing", "Restarting its app"], done: "Installed" },
  pieces: { q: "Update the extras?", does: "Paprika app 1.3.0 and Send to vault 2.1.0.", tablet: "Restarts its app once · about 30 seconds", restart: 1, go: "Update both", steps: ["Updating Paprika app", "Updating Send to vault", "Restarting its app"], done: "Extras up to date" },
  install: { q: "Install Calendar pages?", does: "Daily, weekly and monthly pages linked to each other.", tablet: "Restarts its app once · about 1 minute", restart: 1, go: "Install", steps: ["Downloading", "Installing", "Restarting its app"], done: "Calendar pages installed" },
  remove: { q: "Remove the chosen mods?", does: "Their files leave the tablet.", tablet: "Restarts its app once · about 1 minute", restart: 1, go: "Remove", danger: 1, steps: ["Removing", "Restarting its app"], done: "Removed" },
  updatemods: { q: "Update 2 mods?", does: "Bookmarks 0.9.0 to 0.9.3, Pen presets 0.6.0 to 0.7.0.", tablet: "Restarts its app once at the end · about 1 minute", restart: 1, go: "Update all", steps: ["Updating Bookmarks", "Updating Pen presets", "Restarting its app"], done: "Mods up to date" },
  everything: { confirm: false, tablet: "x", restart: 1, steps: ["Backing up first", "Updating 2 mods", "Updating 2 extras", "Installing 3.31.0.12", "Rebooting into it", "Reconnecting"], time: "about 9 min", speed: 1100, done: "Everything is up to date", doneSub: "Running 3.31.0.12 · 3.30.0.1 is your way back · 4 mods wait for their makers" },
  added: { confirm: false, steps: ["Reaching the tablet", "Setting up its link", "Pairing", "Restarting its app"], time: "about 2 min", speed: 1100, done: "Paper Pro Move is added", doneSub: "It syncs now. Next: a first backup.", after: link("Open your tablet", "#overview", "primary sm") },
  health: { confirm: false, offline: 1, steps: ["Reaching the tablet", "Checking its link", "Checking sync", "Checking mods and extras", "Checking space"], speed: 600, done: "x" },
  settingput: { q: "Put back these settings?", does: "The tablet's settings from 12 Dec: 3 differ from now.", tablet: "Restarts its app once · about 20 seconds", restart: 1, go: "Put back", steps: ["Writing", "Restarting its app"], done: "Settings put back" },
  settingchange: { q: "Change Sleep after to 30 min?", does: "The tablet reads it at its next start.", tablet: "Restarts its app once · about 20 seconds", restart: 1, go: "Change", steps: ["Writing", "Restarting its app"], done: "Sleep after is 30 min" },
};

/* ---------- needs you: everything, from every tablet, connection and the server ---------- */
function needsList() {
  const L = [];
  if (S.st === "need") {
    L.push(["Paper Pro Move", "Stopped syncing after its software update", "Its update removed the link to this server. Reconnect sets it up again.", btn("Reconnect", "primary sm", "act(this,'reconnect')"), "alert"]);
    L.push(["Paper Pro Move", "Paprika stopped working on the tablet", "The server made a new key; the app still has the old one.", btn("Repair", "sm", "act(this,'repair')"), "recipe"]);
    L.push(["Paper Pro Move", "Asks to reset its passcode", "Asked on the tablet 4 min ago.", btn("Dismiss", "quiet sm", "this.closest('.row').remove();toast('Dismissed')") + btn("Approve", "sm", "this.closest('.row').remove();toast('Reset approved: set a new passcode on the tablet')"), "key"]);
    L.push(["Obsidian", "One note changed in both places", "Weekly plan: choose which to keep.", link("Choose", "#obsidian", "sm"), "vault"]);
    L.push(["Obsidian", "42 removals wait for your OK", "Many notes went at once. Nothing is removed until you look.", link("Look", "#obsidian", "sm"), "vault"]);
  }
  if (S.st === "error") L.push(["Paper Pro Move", "Another device answers at its address", "The tablet was reset, or its address went to another device. Nothing was sent.", btn("Link again", "sm", "act(this,'link',{q:'Link again at 192.168.1.20?',does:'Use this only if you reset the tablet.'})"), "shield"]);
  if (admin() && S.st !== "away") L.push(["Server", "Version 1.2.1 is out", "Update it on the host when it suits you.", link("How", "#server", "quiet sm"), "gear"]);
  return L;
}
function needsBlock() {
  const L = needsList();
  if (!L.filter((x) => x[0] !== "Server").length) {
    return `${group(`<div class="row keep"><span class="ri" style="background:var(--c-ok-soft);color:var(--c-ok)">${ic("check")}</span><div class="main"><div class="t">Nothing needs you</div><div class="s">Synced, backed up and up to date.</div></div>${L.length ? link("1 server update", "#server", "quiet sm") : ""}</div>`)}`;
  }
  return `<h2 style="margin-top:0">Needs you</h2><div class="group">${L.map(([who, t, why, a, i]) => `<div class="row" data-host><span class="ri">${ic(i)}</span><div class="main"><div class="who">${who}</div><div class="t">${t}</div><div class="s">${why}</div></div><div class="x">${a}</div></div>`).join("")}</div>`;
}

/* ---------- the tablet header: name (switches tablet), the safe-to-do hint, five tabs ---------- */
const TABS = [["overview", "Overview"], ["mods", "Mods"], ["backups", "Backups"], ["software", "Software"], ["tools", "Tools"]];
function hint() {
  const s = S.st;
  if (s === "loading") return `<span class="sk w40"></span>`;
  if (s === "away") return `${st("", "Asleep or away")}<span>· last seen ${S.t === "rm2" ? "3 days ago" : "Monday 18:40"} · changes wait until it is back</span>`;
  if (s === "error") return `${st("bad", "Another device answers at its address")}`;
  if (s === "empty") return `${st("ok", "Syncs")}<span>· not linked, so it can not be set up from here</span>`;
  if (s === "need") return `${st("bad", "Not syncing")}<span>· battery 14% · restart wait until 14:32</span>`;
  if (s === "busy") return `${st("busy", "Backing up")}<span>· changes that restart it wait about 2 min</span>`;
  return `${st("ok", "Synced 2 min ago")}<span>· ${ic("battery")} 82% · <b>a good time for changes</b></span>`;
}
function thead(tab) {
  const t = T();
  return `<div class="thead"><div class="pic">${ic("tablet", "lg")}</div><div class="main">
      <button class="namebtn" onclick="dialog(switcher())" aria-haspopup="dialog">${t.name}${ic("chev")}</button>
      <div class="hint">${hint()}</div></div>
      <div class="hstack">${S.st === "away" || S.st === "empty" ? "" : link(ic("screen") + "<span>Screen share</span>", "#screenshare", "quiet sm")}</div></div>
    <nav class="ttabs" aria-label="${t.name}">${TABS.map(([k, n]) => `<a href="#${k}" class="${k === tab ? "on" : ""}"${k === tab ? ' aria-current="page"' : ""}>${n}</a>`).join("")}</nav>`;
}
function switcher() {
  return `<h3>Your tablets</h3><div class="group" style="margin-top:12px">
    <a class="row keep" href="javascript:setTablet('ppm')"><span class="ri">${ic("tablet")}</span><div class="main"><div class="t">Paper Pro Move</div><div class="s">Synced 2 min ago</div></div><div class="m">${st("ok", "")}${S.t === "ppm" ? tag("Shown") : ""}</div></a>
    <a class="row keep" href="javascript:setTablet('rm2')"><span class="ri">${ic("tablet")}</span><div class="main"><div class="t">reMarkable 2</div><div class="s">Asleep or away · 3 days</div></div><div class="m">${st("", "")}${S.t === "rm2" ? tag("Shown") : ""}</div></a>
    <a class="row keep" href="#add" onclick="closeDialog()"><span class="ri">${ic("plus")}</span><div class="main"><div class="t">Add a tablet</div></div></a></div>
    <div class="actions">${link("All devices and apps", "#devices", "quiet")}${btn("Close", "", "closeDialog()")}</div>`;
}
const notLinked = () => group(empty("link", "Not linked yet", `${T().name} syncs, but this server can not set it up. Link it once with its password to back it up, add mods and install software from here.`, btn("Link the tablet", "primary", "act(this,'link')")));
const tabletPage = (tab, body) => thead(tab) + (S.st === "loading" ? `<div class="tiles">${Array.from({ length: 4 }, () => `<div class="tile"><span class="sk w40"></span><span class="sk big"></span><span class="sk w80"></span></div>`).join("")}</div>${skeleton(3)}`
  : S.st === "error" && tab !== "overview" ? group(empty("shield", "Another device answers at its address", "The tablet was reset, or its address now belongs to another device. Nothing was sent to it.", btn("Link again", "primary", "act(this,'link',{q:'Link again at 192.168.1.20?',does:'Use this only if you reset the tablet.'})") + " " + link("Change the address", "#tools", "quiet")))
  : S.st === "empty" && tab !== "overview" ? notLinked() : body());

/* ---------- Overview: needs you, four tiles, what happened ---------- */
const TILE = {
  sync: { k: ["Sync", "cloud"],
    normal: ["Synced", "2 min ago · 1,280 documents", btn("Sync now", "sm", "run(this,{steps:['Asking the tablet to sync'],done:'Synced'})"), "ok"],
    busy: ["Syncing", "14 documents changed on the tablet", `<div class="bar indet"><i></i></div>`, "busy"],
    need: ["Not syncing", "Its software update removed the link.", btn("Reconnect", "primary sm", "act(this,'reconnect')"), "bad"],
    away: ["Last synced Monday", "It syncs by itself when it is back.", "", ""],
    empty: ["Synced", "2 min ago · syncs without a link", "", "ok"],
    error: ["Not reached", "Another device answers at its address.", "", "bad"] },
  backup: { k: ["Backup", "archive"],
    normal: ["Yesterday, 21:10", "1,279 documents · 1.1 GB", btn("Back up now", "sm", "act(this,'backup')"), "ok"],
    busy: ["Backing up · 32%", "412 of 1,280 · about 2 min left", `<div class="bar"><i style="width:32%"></i></div>`, "busy"],
    need: ["14 days ago", "A lot changed since. Back up before updating.", btn("Back up now", "primary sm", "act(this,'backup')"), "warn"],
    away: ["Yesterday, 21:10", "Kept here. Back up again when it is back.", link("See backups", "#backups", "sm"), ""],
    empty: ["None yet", "Link the tablet to back it up.", btn("Link", "sm", "act(this,'link')"), ""],
    error: ["Yesterday, 21:10", "Kept here, safe.", link("See backups", "#backups", "sm"), ""] },
  sw: { k: ["Software", "disk"],
    normal: ["3.30.0.1", "3.31.0.12 is out · 12 of 16 mods work on it", link("See it", "#software", "sm"), "ok"],
    busy: ["Installing · 62%", "3.31 into standby. It keeps working.", `<div class="bar"><i style="width:62%"></i></div>`, "busy"],
    need: ["3.31.0.12 is ready", "Reboot to start it. You can switch back.", btn("Reboot", "primary sm", "act(this,'reboot')"), "warn"],
    away: ["3.30.0.1", "Installs wait until it is back.", "", ""],
    empty: ["3.30.0.1", "Link the tablet to install versions.", "", ""],
    error: ["3.30.0.1", "Last known.", "", ""] },
  mods: { k: ["Mods", "box"],
    normal: ["16 installed", "All up to date", link("Find mods", "#mods", "sm"), "ok"],
    busy: ["Installing 2 of 3", "Calendar pages, then one restart", `<div class="bar"><i style="width:66%"></i></div>`, "busy"],
    need: ["2 updates", "Bookmarks, Pen presets", btn("Update all", "primary sm", "act(this,'updatemods')"), "warn"],
    away: ["16 installed", "Changes wait until it is back.", link("Browse", "#mods", "sm"), ""],
    empty: ["Not set up", "Link the tablet to add mods.", "", ""],
    error: ["16 installed", "Last known.", "", ""] },
};
function tiles(state) {
  state = state || S.st;
  return `<div class="tiles">${Object.values(TILE).map((tl) => {
    const [v, s, a, dot] = tl[state] || tl.normal;
    const cls = state === "need" && dot === "warn" ? "need" : dot === "bad" ? "bad" : state === "away" ? "away" : "";
    return `<section class="tile ${cls}" aria-label="${tl.k[0]}"><div class="k">${ic(tl.k[1])}${tl.k[0]}<span class="dot ${dot}"></span></div><div class="v">${v}</div><div class="s">${s}</div><div class="act" data-host>${a}</div></section>`;
  }).join("")}</div>`;
}
const TL = [
  ["Today", [["09:14", "ok", "Synced 14 documents", "Meeting notes changed on the tablet."], ["08:02", "", "Woke up", "You opened its cover."]]],
  ["Yesterday", [["21:10", "ok", "Backed up", "1,279 documents · every night at 21:00."], ["18:31", "warn", "Restarted its app", "Because Bookmarks was updated."], ["18:30", "ok", "Bookmarks updated to 0.9.0", "You pressed Update in Mods."], ["12:05", "bad", "Paprika stopped", "The server made a new key; the app on the tablet has the old one."]]],
  ["14 Dec", [["19:40", "ok", "Software changed to 3.30.0.1", "You installed it and rebooted. 3.29.1.0 is your way back."]]],
];
const timeline = () => `<div class="group"><ul class="tl">${TL.map(([d, items]) => `<li style="display:block;padding:0"><span class="day">${d}</span></li>` + items.map(([w, c, t, s]) => `<li><span class="when">${w}</span><span class="rail"><span class="dot ${c}"></span></span><div class="what2"><div>${t}</div><div class="s">${s}</div></div></li>`).join("")).join("")}</ul>
  <div class="row keep"><div class="main s">Kept 30 days.</div>${btn("Show older", "quiet sm")}</div></div>`;
function everything() {
  return `<h3>Update everything on Paper Pro Move?</h3><p>One plan, in this order. Uncheck what should wait.</p>
    <ul class="plan">
      <li><input type="checkbox" class="check" checked aria-label="Back up first"><span class="k">First</span><div class="main">Back up · about 2 min</div></li>
      <li><input type="checkbox" class="check" checked aria-label="Mods"><span class="k">Mods</span><div class="main">Bookmarks 0.9.3, Pen presets 0.7.0</div></li>
      <li><input type="checkbox" class="check" checked aria-label="Extras"><span class="k">Extras</span><div class="main">Paprika app 1.3.0, Send to vault 2.1.0</div></li>
      <li><input type="checkbox" class="check" checked aria-label="Software"><span class="k">Software</span><div class="main">3.31.0.12, then reboot</div></li>
    </ul>
    <div class="what warn">${ic("alert")}<span>4 mods stop working on 3.31 until their makers update them: Bookmarks, Pen presets, Gestures plus, Lasso tools. <a href="javascript:dialog(modsOn())">See which</a></span></div>
    <div class="what">${ic("power")}<span>Restarts its app once and reboots once · about 9 minutes · 3.30.0.1 stays as your way back</span></div>
    <div class="actions">${btn("Cancel", "quiet", "closeDialog()")}${btn("Update everything", "primary", "closeDialog();run(document.getElementById('ev'),ACTS.everything)", "data-go")}</div>`;
}
route("overview", "tablet", "Overview", () => tabletPage("overview", () => {
  if (S.st === "empty") return `${notLinked()}<h2>What happened</h2>${group(row("Synced 14 documents", "Today, 09:14", "", { icon: "cloud" }))}`;
  const upd = S.st === "normal" || S.st === "need";
  return `${needsBlock()}
    <h2>${T().name}</h2>${tiles()}
    ${upd ? `<div class="group" style="margin-top:12px" id="ev" data-host><div class="row"><span class="ri">${ic("update")}</span><div class="main"><div class="t">Updates for mods, extras and software</div><div class="s">2 mods, 2 extras, 3.31.0.12 · one plan, backup first</div></div><div class="x">${btn("Update everything", "", "dialog(everything())")}</div></div></div>` : ""}
    <h2>What happened</h2>${timeline()}`;
}));

/* ---------- Mods ---------- */
const PK = [
  { n: "Quick sheets", a: "inkwell", c: "Interface", s: "A new notebook from the toolbar in one press.", v: "1.4.2", st: "in", i: "2.1k", u: "2 weeks ago", star: 1 },
  { n: "Bookmarks", a: "inkwell", c: "Interface", s: "Bookmark pages and jump between them.", v: "0.9.0", nv: "0.9.3", st: "up", i: "1.6k", u: "4 days ago", star: 1 },
  { n: "Gestures plus", a: "paperlab", c: "Pen and touch", s: "Two and three finger taps for undo, redo and the toolbar.", v: "2.0.1", st: "in", i: "3.4k", u: "1 month ago" },
  { n: "Calendar pages", a: "folio", c: "Templates", s: "Daily, weekly and monthly pages linked to each other.", v: "3.2.0", st: "", i: "4.2k", u: "1 week ago", star: 1, needs: "AppLoad" },
  { n: "Wi-Fi switch", a: "paperlab", c: "System", s: "A Wi-Fi toggle in the top bar.", v: "1.1.0", st: "", i: "980", u: "3 months ago", conflict: "Quick settings" },
  { n: "Battery in percent", a: "smallthings", c: "Interface", s: "The battery as a number in the status bar.", v: "1.0.4", st: "in", i: "5.0k", u: "5 months ago" },
  { n: "Pen presets", a: "inkwell", c: "Pen and touch", s: "Save pen, width and colour as presets.", v: "0.6.0", nv: "0.7.0", st: "up", i: "1.1k", u: "yesterday" },
  { n: "Lasso tools", a: "paperlab", c: "Pen and touch", s: "Resize and recolour what the lasso holds.", v: "0.4.2", st: "", i: "1.9k", u: "6 days ago" },
  { n: "Old toolbar", a: "retro", c: "Interface", s: "The toolbar of the 2.x software.", v: "0.2.0", st: "", i: "210", u: "1 year ago", old: 1, nofit: 1 },
  { n: "AppLoad", a: "core", c: "System", s: "Runs apps from the sidebar. Some mods need it.", v: "0.3.1", st: "in", i: "7.4k", u: "1 month ago" },
];
let PF = { v: "all", q: "", c: "", dev: "", fit: true };
function pkFilter() {
  return PK.filter((p) => (PF.v === "all" || (PF.v === "in" && p.st) || (PF.v === "up" && p.st === "up") || (PF.v === "star" && p.star))
    && (!PF.q || (p.n + p.s).toLowerCase().includes(PF.q)) && (!PF.c || p.c === PF.c) && (!PF.dev || p.a === PF.dev) && (!PF.fit || !p.nofit));
}
function pkSet(k, v) { PF[k] = v; document.getElementById("pklist").innerHTML = pkRows(); document.querySelectorAll("[data-pv]").forEach((c) => c.classList.toggle("on", c.dataset.pv === PF.v)); const d = document.getElementById("devchip"); d.classList.toggle("hidden", !PF.dev); d.firstChild.textContent = "By " + PF.dev + " "; }
function pkRows() {
  const L = pkFilter();
  if (!L.length) return empty("search", "No mod matches", PF.v === "star" ? "Star a mod with its star to find it here." : "Try another word, or All kinds.", btn("Clear the filters", "", "PF={v:'all',q:'',c:'',dev:'',fit:true};render()"));
  return L.map((p) => `<div class="pkg" tabindex="0" role="button" aria-label="${p.n}, open its page" onclick="pkOpen(${PK.indexOf(p)},this)" onkeydown="if(event.key==='Enter')pkOpen(${PK.indexOf(p)},this)">
    <input type="checkbox" class="check" onclick="event.stopPropagation();pkPick()" aria-label="Choose ${p.n}">
    <button class="star${p.star ? " on" : ""}" onclick="event.stopPropagation();this.classList.toggle('on');this.textContent=this.classList.contains('on')?'★':'☆';toast(this.classList.contains('on')?'Starred':'Unstarred')" aria-pressed="${!!p.star}" aria-label="Star ${p.n}">${p.star ? "★" : "☆"}</button>
    <div class="main"><div class="n">${p.n}</div><div class="l">${p.s}</div></div>
    <div class="r">${p.st === "in" ? tag("Installed") : p.st === "up" ? tag("Update", "accent") : ""}${p.old ? tag("Not kept up", "warn") : ""}</div></div>`).join("");
}
function pkPick() {
  const n = document.querySelectorAll("#pklist .check:checked").length;
  document.querySelectorAll("#pklist .pkg").forEach((r) => r.classList.toggle("sel", r.querySelector(".check").checked));
  document.getElementById("selbar").classList.toggle("hidden", !n);
  document.getElementById("selcount").textContent = n === 1 ? "1 chosen" : n + " chosen";
}
function pkOpen(i, el) {
  const pane = document.getElementById("pane");
  if (pane && getComputedStyle(pane).display !== "none") {
    pane.innerHTML = pkPreview(PK[i]);
    document.querySelectorAll("#pklist .pkg").forEach((r) => r.classList.toggle("open", r === el));
  } else dialog(`<div style="display:flex;justify-content:flex-end;margin:-8px -8px 0 0">${btn(ic("x"), "quiet sm icon-only", "closeDialog()", 'aria-label="Close"')}</div>${pkPreview(PK[i], true)}`, true);
}
function pkPlan(i, verb) {
  const p = PK[i];
  const lines = verb === "remove" ? `<li><span class="k">Removes</span><div class="main">${p.n} ${p.v}</div></li>`
    : `${p.needs ? `<li><span class="k">Installs</span><div class="main">${p.needs} 0.3.1 <span class="muted">· needed by ${p.n}</span></div></li>` : ""}<li><span class="k">${verb === "update" ? "Updates" : "Installs"}</span><div class="main">${p.n} ${p.nv || p.v}</div></li>`;
  const block = p.conflict ? `<div class="what warn" style="background:var(--c-bad-soft)">${ic("alert")}<span><b>Can not install yet:</b> it does the same as ${p.conflict}, which is installed. Remove ${p.conflict} first.</span></div>` : "";
  const b = blocker({ tablet: 1, restart: 1 });
  dialog(`<h3>${verb === "remove" ? "Remove" : verb === "update" ? "Update" : "Install"} ${p.n}?</h3><p>The plan, read from the tablet:</p><ul class="plan">${lines}</ul>${block}
    <div class="what">${ic("power")}<span>Restarts its app once · about 1 minute</span></div>
    ${b ? `<div class="what warn">${ic("clock")}<span>${b.why}</span></div>` : ""}
    <label class="radio" style="padding-bottom:0"><input type="checkbox" class="check" checked><span>Also bring mods back with three presses of power <span class="muted">(triple-tap)</span></span></label>
    <div class="actions">${btn("Cancel", "quiet", "closeDialog()")}${p.conflict ? btn("Install", "primary", "", "disabled") : b ? btn(b.go, "primary", `closeDialog();later(document.getElementById('pvact'),{go:'Install'})`, "data-go") : btn(verb === "remove" ? "Remove" : verb === "update" ? "Update" : "Install", verb === "remove" ? "danger solid" : "primary", `closeDialog();run(document.getElementById('pvact'),{steps:['Downloading','Installing','Restarting its app'],done:'${jq(p.n)} ${verb === "remove" ? "removed" : verb === "update" ? "updated" : "installed"}'})`, "data-go")}</div>`);
}
function pkPreview(p, sheet) {
  const i = PK.indexOf(p);
  const acts = p.st === "" ? btn("Install", "primary", `pkPlan(${i},'install')`) : p.st === "up" ? btn(`Update to ${p.nv}`, "primary", `pkPlan(${i},'update')`) + btn("Remove", "quiet", `pkPlan(${i},'remove')`) : btn("Remove", "", `pkPlan(${i},'remove')`);
  return `<div class="pv"><div class="hstack" style="align-items:flex-start;flex-wrap:nowrap"><div style="flex:1"><h2>${p.n}</h2><div class="muted" style="font-size:13px">by <a href="javascript:closeDialog();pkSet('dev','${p.a}')">${p.a}</a> · ${p.c}</div></div>
      <button class="star${p.star ? " on" : ""}" style="font-size:20px" aria-label="Star ${p.n}">${p.star ? "★" : "☆"}</button></div>
    <p style="margin:12px 0">${p.s}</p>
    <div class="hstack" id="pvact" data-host>${acts}</div>
    ${p.old ? `<div class="what warn">${ic("alert")}<span>Not kept up: no update in a year, and it does not fit 3.30.</span></div>` : ""}
    <div class="tabs" role="tablist">${["About", "Pictures", "Changes"].map((t, k) => `<button role="tab" class="${k ? "" : "on"}" onclick="pvTab(this,${k})">${t}</button>`).join("")}</div>
    <div data-pvt="0" class="readme"><p>${p.n} adds a button to the toolbar. Press it once for the newest, hold it for the list.</p><h4>Use</h4><p>Open a notebook and press the new button at the top. Hold it to choose from the last ten.</p><h4>Settings</h4><p>In <code>~/.config/${p.n.toLowerCase().replace(/ /g, "-")}</code>. Most people leave them.</p></div>
    <div data-pvt="1" class="hidden"><div class="pics"><div class="shot"><div style="width:100%"><i></i><i></i><i style="width:60%"></i></div></div><div class="shot"><div style="width:100%"><i style="width:70%"></i><i></i><i></i></div></div></div></div>
    <div data-pvt="2" class="hidden readme"><h4>${p.nv || p.v} · ${p.u}</h4><p>Works on 3.30. Opens faster.</p><h4>0.8.0</h4><p>Hold to see the last ten.</p></div>
    <dl class="facts"><dt>On yours</dt><dd>${p.nofit ? st("bad", "Does not fit 3.30") : st("ok", "Works on 3.30")}</dd><dt>Version</dt><dd>${p.v}${p.nv ? ` · ${p.nv} is out` : ""}</dd><dt>Used by</dt><dd>${p.i} people</dd><dt>Needs</dt><dd>${p.needs ? p.needs + ", installed with it" : "Nothing else"}</dd>${p.conflict ? `<dt>Clashes with</dt><dd>${p.conflict}</dd>` : ""}<dt>More</dt><dd><a href="#">Project page</a></dd></dl></div>`;
}
function pvTab(b, k) { const root = b.closest(".pv"); root.querySelectorAll(".tabs button").forEach((x, j) => x.classList.toggle("on", j === k)); root.querySelectorAll("[data-pvt]").forEach((x) => x.classList.toggle("hidden", +x.dataset.pvt !== k)); }
function modsBody() {
  if (S.st === "error" && false) return "";
  const busy = S.st === "busy" ? `<div class="group" style="margin-bottom:12px" data-host><div class="progress"><div class="top"><span>Installing Calendar pages</span><span class="pct">2 of 3</span></div><div class="bar"><i style="width:66%"></i></div><div class="detail"><span>Then Lasso tools, then one restart</span><span>about 1 min</span></div></div></div>` : "";
  const away = S.st === "away" ? notice("info", "moon", `<b>${T().name} is away.</b> Browse and choose now; installs run when it is back.`) : "";
  const queued = S.st === "need" ? `<div class="group" style="margin-bottom:12px">${row("Remove Old toolbar", "Queued for 14:32. The tablet restarted 5 times in 10 minutes and waits to stay safe.", btn("Run now anyway", "quiet sm", "", "disabled") + btn("Cancel", "sm", "this.closest('.row').remove();toast('Cancelled')"), { icon: "clock" })}</div>` : "";
  const upd = PK.filter((p) => p.st === "up").length;
  return `${away}${busy}${queued}
    <div class="hstack" style="margin-bottom:10px">${`<label class="search">${ic("search")}<input placeholder="Search mods" aria-label="Search mods" oninput="pkSet('q',this.value.toLowerCase())"></label>`}
      ${sel([["", "All kinds"], ["Interface", "Interface"], ["Pen and touch", "Pen and touch"], ["System", "System"], ["Templates", "Templates"]], "Kind", "", "pkSet('c',this.value)")}
      ${sel(["Popular", "New", "Recently updated", "Name"], "Order")}</div>
    <div class="hstack" style="margin-bottom:14px;justify-content:space-between"><div class="chips" role="group" aria-label="Show">
      ${[["all", "All", PK.length], ["in", "Installed", 5], ["up", "Updates", upd], ["star", "Starred", 3]].map(([k, t, n]) => `<button class="chip${PF.v === k ? " on" : ""}" data-pv="${k}" onclick="pkSet('v','${k}')" aria-pressed="${PF.v === k}">${t}<span class="n">${n}</span></button>`).join("")}
      <button class="chip on hidden" id="devchip" onclick="pkSet('dev','')">By ${ic("x")}</button></div>
      <label class="hstack faint" style="gap:8px">${`<label class="switch"><input type="checkbox" checked aria-label="Only what fits 3.30" onchange="pkSet('fit',this.checked)"><span></span></label>`}Only what fits 3.30</label></div>
    ${upd && S.st !== "away" ? `<div class="group" style="margin-bottom:12px" data-host><div class="row"><span class="ri">${ic("refresh")}</span><div class="main"><div class="t">${upd} updates</div><div class="s">Bookmarks, Pen presets · one restart at the end</div></div><div class="x">${btn("Update all", "primary sm", "act(this,'updatemods')")}</div></div></div>` : ""}
    <div class="group" style="margin-bottom:12px">${row("Fonts", "38 fonts for typed text · 3 installed", "", { icon: "font", href: "#fonts" })}${row("Page templates", "54 kinds of paper · 12 installed", "", { icon: "grid", href: "#templates" })}</div>
    <div class="split"><div><div class="group" id="pklist">${pkRows()}</div>
      <div class="selbar hidden" id="selbar"><b id="selcount">1 chosen</b><span class="spacer"></span>${btn("Clear", "quiet sm", "document.querySelectorAll('#pklist .check:checked').forEach(c=>c.checked=false);pkPick()")}<span data-host class="hstack">${btn("Remove", "sm", "act(this,'remove')")}${btn("Install", "primary sm", "act(this,'install',{q:'Install the chosen mods?',does:'Calendar pages and Lasso tools, one after the other.',done:'2 mods installed'})")}</span></div></div>
      <aside class="pane" id="pane" aria-label="Mod details">${empty("box", "Choose a mod", "What it does, pictures, what changed, and whether it works on yours.")}</aside></div>
    <h2>Settings for mods</h2>
    ${group(row("Look for updates every day", "", sw(true, "Look for updates every day")), row("Bring mods back with three presses of power", "If the tablet ever starts without them. This is triple-tap.", sw(true, "Triple-tap")), `<div class="row" data-host><div class="main"><div class="t">Mod list</div><div class="s">Read 2 hours ago from Vellum</div></div><div class="x">${btn("Read again", "sm", "run(this,{steps:['Reading the mod list'],done:'Mod list read'})")}</div></div>`, `<div class="row" data-host><div class="main"><div class="t">Turn off mods on this server</div><div class="s">The tablets keep what they have.</div></div><div class="x">${btn("Turn off", "quiet sm", "act(this,'unlink',{q:'Turn off mods here?',does:'This server stops showing and installing mods. Tablets keep theirs.',tablet:'Nothing changes on the tablets',offline:1,go:'Turn off',steps:['Turning off'],done:'Mods are off here',doneSub:'',after:''})")}</div></div>`)}`;
}
route("mods", "tablet", "Mods", () => tabletPage("mods", modsBody));
route("fonts", "tablet", "Fonts", () => thead("mods") + backlink("Mods", "#mods") + pagehead("Fonts", "For typed text on the tablet. Tap one to install or remove.", search("Search fonts")) +
  `<div class="fonts">${[["Book Serif", "Georgia,serif", 1], ["Plain Sans", "inherit", 1], ["Notebook Hand", "'Segoe Print','Comic Sans MS',cursive", 0], ["Mono Draft", "Consolas,monospace", 1], ["Grotesk Light", "Arial,sans-serif", 0], ["Old Style", "'Palatino Linotype',serif", 0]].map(([n, f, on]) => `<div class="fontcard" tabindex="0" role="button" onclick="act(this,'install',{q:'${on ? "Remove" : "Install"} ${n}?',does:'${on ? "Typed text in it falls back to the free font." : "It shows in the tablet&rsquo;s text menu."}',go:'${on ? "Remove" : "Install"}',danger:${on},done:'${n} ${on ? "removed" : "installed"}'})"><span class="sample" style="font-family:${f}">The quick fox</span><div class="hstack"><b style="flex:1">${n}</b>${on ? tag("Installed") : ""}</div><div data-host></div></div>`).join("")}</div>`);
route("templates", "tablet", "Page templates", () => thead("mods") + backlink("Mods", "#mods") + pagehead("Page templates", "Paper for new notebooks. Ticked ones are on the tablet.", `<span data-host>${btn("Save to the tablet", "primary", "act(this,'install',{q:'Save 3 changes to the tablet?',does:'Adds Week planner, removes Music staff and Cornell.',done:'Templates saved'})")}</span>`) +
  `<div class="tpls">${["Lined narrow|repeating-linear-gradient(#0000 0 14px,#cfcfc8 14px 15px)", "Lined wide|repeating-linear-gradient(#0000 0 22px,#cfcfc8 22px 23px)", "Dotted|radial-gradient(#b8b8b0 1px,#0000 1.5px) 0 0/12px 12px", "Grid|linear-gradient(#d8d8d0 1px,#0000 1px) 0 0/12px 12px,linear-gradient(90deg,#d8d8d0 1px,#0000 1px) 0 0/12px 12px", "Week planner|linear-gradient(#cfcfc8 1px,#0000 1px) 0 0/100% 25%", "Cornell|linear-gradient(90deg,#0000 30%,#cfcfc8 30% 31%,#0000 31%)", "Music staff|repeating-linear-gradient(#0000 0 6px,#bbb 6px 7px,#0000 7px 30px)", "Blank|none"].map((x, k) => { const [n, bg] = x.split("|"); return `<label class="tplcard"><div class="paper" style="background:${bg},var(--c-paper)"></div><span class="hstack" style="gap:8px;padding:6px 2px 2px"><input type="checkbox" class="check"${k < 4 || k === 5 || k === 6 ? " checked" : ""}><span style="font-size:13px">${n}</span></span></label>`; }).join("")}</div>`);
function modsOn() {
  return `<h3>Your mods on 3.31.0.12</h3><p>12 of 16 work. These 4 stop until their makers update them.</p>
    <div class="group">${["Bookmarks", "Pen presets", "Gestures plus", "Lasso tools"].map((n) => row(n, "Not yet for 3.31", st("warn", "Waits"), { keep: 1 })).join("")}</div>
    <div class="actions">${btn("Close", "", "closeDialog()")}</div>`;
}

/* ---------- Backups ---------- */
const BK = [["Yesterday, 21:10", "1,279 documents · 1.1 GB", "every night"], ["12 Dec, 08:02", "1,244 documents · 1.0 GB", "before 3.30.0.1"], ["1 Dec, 19:45", "1,190 documents · 0.9 GB", "before the reset"]];
function backupsBody() {
  const top = S.st === "busy" ? `<div class="progress"><div class="top"><span>Backing up</span><span class="pct">32%</span></div><div class="bar"><i style="width:32%"></i></div><div class="detail"><span>412 of 1,280 documents · 356 MB of 1.1 GB</span><span>about 2 min left</span></div><ul class="steps"><li class="done">Reading settings</li><li class="now">Copying documents</li><li>Packing and checking</li></ul></div><div class="row keep"><div class="main s">You can keep writing. You can leave this page.</div>${btn("Cancel", "quiet sm")}</div>`
    : S.st === "need" ? `<div class="result failed"><span class="tick">${ic("x")}</span><div class="main"><b>The last backup stopped</b><div class="s muted">The tablet went to sleep at 41%. Nothing was changed.</div></div>${btn("Try again", "primary sm", "act(this,'backup')")}</div>`
    : S.st === "away" ? `<div class="row keep"><span class="ri">${ic("moon")}</span><div class="main"><div class="t">Back up when it is back</div><div class="s">It is asleep or away. Your backups below stay here.</div></div>${btn("Back up when it is back", "sm", "act(this,'backup')")}</div>`
    : `<div class="row keep"><span class="ri">${ic("archive")}</span><div class="main"><div class="t">${S.st === "empty" ? "No backup yet" : "Last backup yesterday, 21:10"}</div><div class="s">Documents and settings, kept on this server. Every night at 21:00.</div></div><div class="x">${btn("Back up now", "primary", "act(this,'backup')")}</div></div>`;
  const list = S.st === "empty" ? group(empty("archive", "No backups yet", "The first one copies everything. It takes a few minutes; you can keep writing.")) : group(...BK.map(([t, s, why], k) => `<div class="row" data-host><div class="main"><div class="t">${t}</div><div class="s">${s} · ${why}</div></div><div class="x">${btn("Put back", "sm", `act(this,'putback',{q:'Put back the backup of ${t}?'})`)}${btn(ic("download"), "quiet sm icon-only", "toast('Downloading backup-12-dec.tar')", `aria-label="Download ${t}"`)}${btn(ic("trash"), "quiet sm icon-only", `ask('Delete the backup of ${t}?','It leaves this server. This can not be undone.','Delete',true)`, `aria-label="Delete ${t}"`)}</div></div>`));
  return `<div class="read"><div class="group" data-host>${top}</div>
    <h2>Kept on this server</h2>${list}
    <h2>Replaced by a put back</h2>${group(`<div class="row" data-host><div class="main"><div class="t">38 documents from 12 Dec</div><div class="s">On the tablet until 11 Jan, in case you want them back.</div></div><div class="x">${btn("Take back", "sm", "act(this,'takeback')")}</div></div>`)}
    <h2>Every night</h2>${group(row("Back up every night", "At 21:00, when it is awake and on Wi-Fi. Keeps the last 10.", sw(true, "Back up every night")), row("Keep", "", sel(["Last 10", "Last 30", "All"], "", "sm")))}
    <div class="group" style="margin-top:12px" data-host><div class="row"><span class="ri">${ic("upload")}</span><div class="main"><div class="t">Load a backup file</div><div class="s">One you downloaded before, or from another server. It is checked first.</div></div><div class="x">${btn("Choose a file", "sm", "run(this,ACTS.loadfile)")}</div></div></div></div>`;
}
route("backups", "tablet", "Backups", () => tabletPage("backups", backupsBody));

/* ---------- Software ---------- */
function softwareBody() {
  const changed = S.st === "need" ? notice("warn", "alert", "<b>The software changed to 3.30.0.1 and syncing stopped.</b> Updates remove the link to this server. Reconnect puts it back, with your mods and extras.", `<span data-host>${btn("Reconnect", "primary sm", "act(this,'reconnect')")}</span>`) : "";
  const busy = S.st === "busy";
  return `<div class="read">${changed}${S.st === "away" ? notice("info", "moon", `<b>It is away.</b> You can choose a version now; it installs when the tablet is back.`) : ""}
    <div class="slots" style="margin-top:${changed || S.st === "away" ? "16px" : "0"}">
      <section class="slot now"><div class="k">Running now</div><div class="v">${T().sw}</div><div class="muted">Since 14 Dec</div><div style="margin-top:8px">${st("ok", "14 of 16 mods work")}</div></section>
      <section class="slot"><div class="k">Your way back</div><div class="v">${busy ? "Being written" : "3.29.1.0"}</div><div class="muted">${busy ? "3.31.0.12 goes here." : "Kept in standby. Switch to it any time."}</div><div data-host>${busy ? "" : btn("Switch back", "sm", "act(this,'switchback')")}</div></section></div>
    <h2>Newer version</h2>
    <div class="group" data-host>${busy ? `<div class="progress"><div class="top"><span>Writing 3.31.0.12 to standby</span><span class="pct">62%</span></div><div class="bar"><i style="width:62%"></i></div><div class="detail"><span>182 of 294 MB</span><span>about 1 min left</span></div><ul class="steps"><li class="done">Downloaded from reMarkable</li><li class="done">Checked</li><li class="now">Writing to standby</li><li>Ready to reboot</li></ul></div>`
      : `<div class="row"><span class="ri">${ic("download")}</span><div class="main"><div class="t">3.31.0.12</div><div class="s">Out since 10 Dec · 12 of 16 mods work on it · <a href="javascript:dialog(modsOn())">see which</a></div></div><div class="x">${btn("Install", "primary", "act(this,'installos')")}</div></div>`}</div>
    <p class="faint" style="margin:8px 4px 0">It installs into standby while you keep working. Nothing restarts until you choose Reboot. If the new version does not start, the tablet goes back by itself.</p>
    <h2>Updates from reMarkable</h2>${group(row("Install updates by itself", "Off: you choose here when to install. Each update removes the link, and Reconnect puts it back.", sw(false, "Install updates by itself")), row("Waiting on the tablet", "Nothing")) }
    <h2>Other versions</h2>${group(fold("Choose a version", "To go further back, or install from a file", "", `<div class="hstack">${sel(["3.29.1.0 · your way back", "3.28.0.9", "3.27.2.0", "3.26.0.68"], "Version")}<span data-host>${btn("Install", "", "act(this,'installos',{q:'Install 3.28.0.9?',does:'An older version. Documents written since may not open in it.',done:'3.28.0.9 is ready'})")}</span></div>
      <div class="hstack" style="margin-top:12px">${btn(ic("upload") + "From a file", "quiet sm")}<span class="faint">A .swu image you downloaded</span></div>
      <p class="faint" style="margin-top:12px">Going back to the earlier software works on a reMarkable 2 or Paper Pro. The Move can go back only right after an install.</p>`))}</div>`;
}
route("software", "tablet", "Software", () => tabletPage("software", softwareBody));

/* ---------- Tools ---------- */
function healthResult() {
  const R = [["ok", "Reaches the tablet", "At 192.168.1.20 and over Tailscale"], ["ok", "Link to this server", "Its key is on the tablet"], [S.st === "need" ? "bad" : "ok", "Sync", S.st === "need" ? "Stopped: the software update removed the link" : "Synced 2 min ago"], ["ok", "Mods load", "16 of 16"], ["bad", "Paprika app", "Has an old key"], ["ok", "Space on the tablet", "61% used · 12 GB free"], ["warn", "Battery", S.st === "need" ? "14%: plug it in before an install" : "82%"]];
  const fix = { "Sync": btn("Reconnect", "primary sm", "act(this,'reconnect')"), "Paprika app": btn("Repair", "sm", "act(this,'repair')"), "Battery": "" };
  return `<div class="group">${R.map(([c, t, s]) => `<div class="row" data-host><span class="ri" style="color:var(--c-${c === "ok" ? "ok" : c === "bad" ? "bad" : "warn"})">${ic(c === "ok" ? "check" : "alert")}</span><div class="main"><div class="t">${t}</div><div class="s">${s}</div></div>${c !== "ok" && fix[t] ? `<div class="x">${fix[t]}</div>` : ""}</div>`).join("")}</div>`;
}
function runHealth(el) {
  const host = el.closest("[data-host]");
  run(el, Object.assign({}, ACTS.health, { done: "Checked just now" }));
  setTimeout(() => { host.innerHTML = `<div class="row keep"><span class="ri">${ic("pulse")}</span><div class="main"><div class="t">Health check</div><div class="s">Just now · ${S.st === "need" ? "2 problems" : "1 problem"}, each with its fix</div></div>${btn("Check again", "quiet sm", "runHealth(this)")}</div>${healthResult()}`; }, 3400);
}
function debugOut() { return `<h3>What the mods printed</h3><p>30 seconds, from 18:42. Send it with a bug report.</p><div class="code log">[xovi] loading 16 extensions\n[xovi] qt-resource-rebuilder: 4 files\n<span class="w">[bookmarks] warning: hash table older than the app</span>\n[xovi] ready in 1.8 s</div><div class="actions">${btn("Copy all", "", "toast('Copied')")}${btn("Close", "primary", "closeDialog()", "data-go")}</div>`; }
function settingsDialog() {
  return `<h3>The tablet's settings</h3><p>Read from the tablet just now. Passwords stay hidden.</p>${search("Find a setting")}
    <div class="group" style="margin-top:12px">${[["Sleep after", "20 min", 1], ["Language", "English (US)", 1], ["Wi-Fi password", "Hidden", 0], ["Handedness", "Right", 1], ["Pen pressure", "Normal", 1]].map(([k, v, c]) => `<div class="row keep" data-host><div class="main"><div class="t">${k}</div><div class="s mono">${v}</div></div>${c ? btn("Change", "quiet sm", k === "Sleep after" ? "act(this,'settingchange')" : "toast('Change: opens the one select for it')") : tag("Hidden")}</div>`).join("")}</div>
    <div class="actions">${btn("Earlier settings", "quiet", "dialog(earlierSettings())")}${btn("Close", "primary", "closeDialog()")}</div>`;
}
function earlierSettings() {
  return `<h3>Earlier settings</h3><p>Kept with each backup. Put back one set.</p><div class="group">${[["12 Dec, 08:02", "3 differ from now"], ["1 Dec, 19:45", "7 differ from now"]].map(([t, s]) => `<div class="row keep" data-host><div class="main"><div class="t">${t}</div><div class="s">${s}</div></div>${btn("Put back", "sm", `act(this,'settingput',{q:'Put back the settings of ${t}?'})`)}</div>`).join("")}</div>
    <div class="actions">${btn("Back", "", "dialog(settingsDialog())")}</div>`;
}
function filesDialog() {
  return `<h3>Files on the tablet</h3><p>Look and download freely. Change only what you know: the tablet relies on some of these.</p>
    <div class="crumbs"><a href="javascript:void 0">home</a>/<b>root</b><span class="spacer"></span>${btn(ic("plus") + "New folder", "quiet sm")}${btn(ic("upload") + "Upload", "sm")}</div>
    <div class="group">${[["folder", ".config", "", ""], ["folder", "xovi", "", ""], ["note", "notes.txt", "2 KB", 1], ["note", "sleep-cat.png", "184 KB", 1]].map(([i, n, s, f]) => `<div class="row keep"><span class="ri">${ic(i)}</span><div class="main"><div class="t">${n}</div>${s ? `<div class="s">${s}</div>` : ""}</div>${f ? btn(ic("download"), "quiet sm icon-only", "toast('Downloading')", `aria-label="Download ${n}"`) + btn(ic("more"), "quiet sm icon-only", "", `aria-label="More for ${n}: rename, replace, delete"`) : CHEV}</div>`).join("")}</div>
    <p class="faint" style="margin-top:8px">Some files are kept back and can not be changed here.</p><div class="actions">${btn("Close", "primary", "closeDialog()")}</div>`;
}
function toolsBody() {
  const away = S.st === "away";
  return `<div class="read">
    <div class="group" data-host><div class="row keep"><span class="ri">${ic("pulse")}</span><div class="main"><div class="t">Health check</div><div class="s">Finds what is wrong and offers the one fix. Last run 2 days ago: all fine.</div></div>${btn("Check now", "primary sm", "runHealth(this)")}</div></div>

    ${label("Link to this server")}${group(
      row("Syncing", S.st === "need" ? "Stopped after the software update" : "Last sync 2 min ago", btn("Sync now", "sm", "run(this,{steps:['Asking the tablet to sync'],done:'Synced'})"), { icon: "cloud", host: 1 }),
      row("Reconnect", "After a software update, or when syncing stopped. Sets up the link, mods and extras again.", btn("Reconnect", S.st === "need" ? "primary sm" : "sm", "act(this,'reconnect')"), { icon: "refresh", host: 1 }),
      row("rmfakecloud-rs patches", "The rmfakecloud-rs panel and Archive to server.", st("ok", "On") + btn("Reinstall", "quiet sm", "act(this,'patches')"), { icon: "layers", host: 1 }),
      row("Reach it over Tailscale", "Also at paper-pro-move.tailnet.example.com, away from home too.", sw(true, "Reach it over Tailscale"), { icon: "link" }))}

    ${label("Extras from this server")}<div class="group">
      ${row("Triple-tap", "Press power three times to bring the mods back after a restart.", st("ok", "1.0.2") + btn("Remove", "quiet sm", "act(this,'piece',{q:'Remove triple-tap?',does:'Three presses of power do nothing special again.',go:'Remove',danger:1,done:'Triple-tap removed'})"), { icon: "power", host: 1 })}
      ${row("Send to vault", "Obsidian entries in a document's menu. Needs the Obsidian connection.", tag("2.1.0 is out", "accent") + btn("Update", "sm", "act(this,'piece',{q:'Update Send to vault to 2.1.0?',does:'Adds Send as PNG.',done:'Send to vault updated'})"), { icon: "vault", host: 1 })}
      ${row("Paprika app", "Pantry and grocery lists. Needs the Paprika connection.", st("bad", "Old key") + btn("Repair", "sm", "act(this,'repair')"), { icon: "recipe", host: 1 })}
      ${row("Converter", "PDF to notebook and back, from a document's menu.", btn("Install", "sm", "act(this,'piece',{q:'Install the converter?',does:'Adds Convert to a document&rsquo;s More menu.',done:'Converter installed'})"), { icon: "refresh", host: 1 })}
      <div class="row keep" data-host><div class="main s">2 updates for extras</div>${btn("Update all", "sm", "act(this,'pieces')")}</div></div>

    ${label("On the tablet")}<div class="group">
      ${row("Keep awake", "It never sleeps. Uses more battery, and skips the sleep screen and passcode.", sw(false, "Keep awake"), { icon: "sun" })}
      ${row("Sleep screen", "Your own picture while it sleeps.", tag("Your picture") + btn("Change", "quiet sm", "act(this,'sleepset')") + btn("Use its own", "quiet sm", "act(this,'sleepreset')"), { icon: "sleep", host: 1 })}
      ${row("The tablet's settings", "Read and change, or put back earlier ones.", btn("Open", "sm", "dialog(settingsDialog())"), { icon: "gear" })}
      ${row("Files", "Look inside and download.", btn("Open", "sm", "dialog(filesDialog(),true)"), { icon: "folder" })}
      ${row("Screen share", "See its screen in this browser.", link("Open", "#screenshare", "sm"), { icon: "screen" })}</div>

    ${label("When something is off")}<div class="group">
      ${row("Restart its app", "The first thing to try. About 20 seconds.", btn("Restart", "sm", "act(this,'restart')"), { host: 1 })}
      ${row("Run without mods", "When a mod misbehaves. Until the next restart.", btn("Run without", "sm", "act(this,'nomods')"), { host: 1 })}
      ${row("Mods stopped loading", "Rebuild their index. Asks for the passcode.", btn("Rebuild", "sm", "act(this,'rebuild')"), { host: 1 })}
      ${row("After a software update", "Put back the mods' system files.", btn("Put back", "sm", "act(this,'sysmods')"), { host: 1 })}
      ${row("Before a software update", "Which mods work on a version.", sel(["3.31.0.12", "3.32 beta"], "", "sm") + btn("Check", "sm", "run(this,ACTS.checkos)"), { host: 1 })}
      ${row("For a bug report", "30 seconds of what the mods print.", btn("Collect", "sm", "run(this,ACTS.debug)"), { host: 1 })}
      ${row("Mod installer", "Vellum 0.4.1: where the mods come from.", btn("Remove", "quiet sm", "act(this,'vellum')"), { host: 1 })}</div>

    ${label("This tablet")}<div class="group">
      ${row("Name", "Shown everywhere here.", `<span>${T().name}</span>` + btn("Rename", "quiet sm", "dialog(renameDialog())"))}
      ${fold("Details", "Model, id, address, key", "", `<dl class="kv"><dt>Model</dt><dd>${T().model}</dd><dt>Software</dt><dd>${T().sw}</dd><dt>Device id</dt><dd class="mono">RM-CHANGE-ME</dd><dt>Address</dt><dd class="mono">192.168.1.20</dd><dt>Tailscale</dt><dd class="mono">paper-pro-move.tailnet.example.com</dd><dt>Tablet's key</dt><dd class="mono">SHA256:CHANGE_ME</dd><dt>Paired</dt><dd>1 Dec</dd></dl>
        <p class="faint" style="margin-top:12px">To check the key on the tablet: Settings, Help, About, Copyrights and licenses.</p>`)}
      ${row("Unlink", "Stop setting it up from here. Syncing goes on.", btn("Unlink", "sm", "act(this,'unlink')"), { host: 1 })}
      ${row("Forget", "For a tablet you no longer have.", btn("Forget", "quiet sm", "act(this,'forget')"), { host: 1 })}
      ${row("Unpair", "Stop syncing. Its documents stay here.", btn("Unpair", "danger sm", "act(this,'unpair')"), { host: 1 })}</div>
    ${away ? `<p class="faint" style="margin-top:12px">It is away: anything that needs the tablet asks to run when it is back.</p>` : ""}</div>`;
}
function renameDialog() { return `<h3>Rename the tablet</h3>${field("Name", T().name, "Empty shows its model.")}<div class="actions">${btn("Cancel", "quiet", "closeDialog()")}${btn("Save", "primary", "closeDialog();toast('Renamed')", "data-go")}</div>`; }
route("tools", "tablet", "Tools", () => tabletPage("tools", toolsBody));
route("screenshare", "tablet", "Screen share", () => thead("tools") + backlink("Tools", "#tools") + `<div class="read">${pagehead("Screen share", "Start screen share on the tablet; it shows here.")}
  ${notice("info", "info", "Waiting for the tablet. On it: the menu, then Screen share.", btn("Firefox over USB", "quiet sm"))}
  <div class="reader" style="margin-top:16px;display:grid;place-items:center;color:#6a6a66;padding:24px">The tablet's screen</div>
  <div class="hstack" style="justify-content:center;margin-top:12px">${btn("Rotate left", "quiet sm")}${btn("Rotate right", "quiet sm")}${sel(["Black ink", "Blue ink", "Your colour"], "", "sm")}${btn("Full screen", "sm")}${btn("End", "danger sm")}</div></div>`);

/* ---------- first run and adding a tablet ---------- */
function way(w) { document.querySelectorAll("[data-wb]").forEach((b) => { b.classList.toggle("on", b.dataset.wb === w); b.setAttribute("aria-pressed", b.dataset.wb === w); }); document.querySelectorAll("[data-way]").forEach((x) => x.classList.toggle("hidden", x.dataset.way !== w)); }
function addFlow(first, err) {
  return `<ol class="numbered">
    <li><h3>How does this server reach it?</h3><div class="ways">
      <button class="way on" data-wb="home" aria-pressed="true" onclick="way('home')"><b>${ic("home")} Same Wi-Fi</b><span>On your home network. Needs its password once.</span></button>
      <button class="way" data-wb="ts" aria-pressed="false" onclick="way('ts')"><b>${ic("link")} Tailscale</b><span>Both on your tailnet. Works away from home. No password.</span></button></div></li>
    <li><h3>Where is it?</h3>
      <div data-way="home">${field("Its address", "192.168.1.20", "On the tablet: Settings, Help, About, Copyrights and licenses. The password is there too.", err === "addr" ? { error: "This address is not on your home network. Use Tailscale, or a USB cable." } : {})}
        ${field("Its password", "CHANGE_ME", "Used once to set it up. Never kept.", err === "pass" ? { type: "password", error: "The tablet refused this password. Check it on the same page." } : { type: "password" })}
        ${fold("Check its key", "Optional, for the careful", "", field("Tablet's key", "", "Same page on the tablet: the line that starts with SHA256.", { mono: 1, ph: "SHA256:..." }))}</div>
      <div data-way="ts" class="hidden">${field("Its Tailscale name", "paper-pro-move", "As the Tailscale app lists it.")}</div></li>
    <li><h3>Add it</h3><p class="muted">It restarts its app once. About 2 minutes. Nothing on it is deleted.</p>
      <div class="group" data-host style="margin-top:8px"><div class="row keep"><div class="main s">Then it syncs here.</div>${btn("Add the tablet", "primary", "run(this,ACTS.added)")}</div></div></li></ol>
    ${first ? `<h2>What you get</h2><div class="kinds">${[["files", "Your documents here", "Read, upload, move and share from any browser."], ["archive", "Backups", "Every night, and put back in one step."], ["disk", "Software you choose", "Install a version, with a way back."], ["box", "Mods", "Find, preview and install them here."], ["plug", "Connections", "Obsidian, Paprika, a NAS and more."], ["pulse", "A health check", "What is wrong, and the one fix."]].map(([i, t, s]) => `<div class="kind"><span class="ri" style="width:32px;height:32px;border-radius:var(--r-sm);background:var(--c-raised);display:grid;place-items:center;color:var(--c-muted)">${ic(i)}</span><b>${t}</b><span class="s">${s}</span></div>`).join("")}</div>` : ""}
    <p style="margin-top:20px"><a href="javascript:dialog(otherWays(),true)">Other ways: a USB cable, or a pairing code for apps</a></p>`;
}
function otherWays() {
  return `<h3>Other ways to add a device</h3><div class="group" style="margin-top:12px">
    ${fold("With a USB cable", "When this server can not reach the tablet", "", `<p>Cable the tablet to your computer. In a terminal there (PowerShell, or Terminal on a Mac), run:</p><div class="code">ssh root@10.11.99.1 'sh -s' &lt; add-tablet.sh</div><div class="hstack" style="margin-top:8px">${btn("Download add-tablet.sh", "sm")}${btn("Copy", "quiet sm", "toast('Copied')")}</div>
      <p class="faint" style="margin-top:10px">After a software update undid it: the same, with repair-tablet.sh.</p>`)}
    ${fold("With a pairing code", "For the desktop or phone app, or a tablet already set up", "", `<p>On the device: Settings, Account, Pair, then type:</p><div class="mono" style="font-size:28px;letter-spacing:.2em;font-weight:600">K7Q4XM</div><div class="hstack">${btn("Copy", "sm", "toast('Copied')")}${btn("New code", "quiet sm")}<span class="faint">Works once, for 5 minutes</span></div>`)}</div>
    <div class="actions">${btn("Close", "", "closeDialog()")}</div>`;
}
route("welcome", "tablet", "Welcome", () => `<div class="read" style="margin:3vh auto 0">${admin() ? "" : ""}<h1 style="font-size:30px">Add your tablet</h1><p class="lead">Three steps, about two minutes. Then it syncs here, and you can back it up and add mods.</p>${addFlow(true, S.st === "error" ? "pass" : S.st === "need" ? "addr" : "")}</div>`);
route("add", "settings", "Add a tablet", () => `<div class="read">${backlink("Devices and apps", "#devices")}${pagehead("Add a tablet", "About two minutes.")}${addFlow(false, S.st === "error" ? "pass" : S.st === "need" ? "addr" : "")}</div>`);
