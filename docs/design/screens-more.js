/* Documents, Connections and Settings, with their dialogs and states. */

/* ---------- Documents ---------- */
const DOCTABS = [["docs", "My files"], ["archive", "Archive"], ["trash", "Trash"], ["activity", "Activity"]];
const doctabs = (on) => `<nav class="ttabs" aria-label="Documents">${DOCTABS.map(([k, n]) => `<a href="#${k}" class="${k === on ? "on" : ""}"${k === on ? ' aria-current="page"' : ""}>${n}</a>`).join("")}</nav>`;
const DOCS = [["folder", "Projects", "4 items", "", 1], ["folder", "Reading", "12 items", "", 1], ["note", "Meeting notes", "Notebook · 6 pages", "Today, 09:12"], ["note", "Weekly plan", "Notebook · 2 pages", "Yesterday"], ["pdf", "Annual report.pdf", "PDF · 3.4 MB", "14 Dec"], ["pdf", "The novel.epub", "EPUB · 1.1 MB", "2 Dec"]];
function docRows() {
  return DOCS.map(([i, n, s, t, f]) => `<div class="row keep" ${f ? "" : 'tabindex="0" role="button"'} onclick="${f ? "toast('Opens the folder')" : "location.hash='reader'"}" onkeydown="if(event.key==='Enter')this.click()" style="cursor:pointer">
    <input type="checkbox" class="check" onclick="event.stopPropagation();docPick()" aria-label="Choose ${n}"><span class="ri ${f ? "folder" : ""}">${ic(i)}</span>
    <div class="main"><div class="t">${n}</div><div class="s">${s}${t ? " · " + t : ""}</div></div>
    ${btn(ic("more"), "quiet sm icon-only", `event.stopPropagation();dialog(docMenu('${jq(n)}'))`, `aria-label="More for ${n}"`)}</div>`).join("");
}
function docPick() {
  const n = document.querySelectorAll("#doclist .check:checked").length;
  document.getElementById("docbar").classList.toggle("hidden", !n);
  document.getElementById("doccount").textContent = n === 1 ? "1 chosen" : n + " chosen";
}
function docMenu(n) {
  const item = (icon, t, on) => `<a class="row keep" href="javascript:void 0" onclick="${on}" style="min-height:48px"><span class="ri">${ic(icon)}</span><div class="main"><div class="t">${t}</div></div></a>`;
  return `<h3>${n}</h3><div class="group" style="margin-top:12px">
    ${item("note", "Open", "closeDialog();location.hash='reader'")}${item("font", "Rename", "dialog(renameDoc('" + jq(n) + "'))")}${item("folder", "Move", "dialog(moveDialog())")}
    ${item("link", "Share a copy", "dialog(shareDialog('" + jq(n) + "'))")}${item("download", "Download", "dialog(downloadDialog('" + jq(n) + "'))")}
    ${item("archive", "Archive: off the tablet, kept here", "closeDialog();toast('Archived: restore it from Archive')")}${item("trash", "Move to trash", "closeDialog();toast('Moved to trash')")}</div>
    <div class="actions">${btn("Close", "", "closeDialog()")}</div>`;
}
const renameDoc = (n) => `<h3>Rename</h3>${field("Name", n)}<div class="actions">${btn("Cancel", "quiet", "closeDialog()")}${btn("Rename", "primary", "closeDialog();toast('Renamed')", "data-go")}</div>`;
const newFolder = () => `<h3>New folder</h3>${field("Name", "", "", { ph: "Folder name" })}<div class="actions">${btn("Cancel", "quiet", "closeDialog()")}${btn("Create", "primary", "closeDialog();toast('Folder created')", "data-go")}</div>`;
const moveDialog = () => `<h3>Move to</h3><div class="group" style="margin-top:12px">${[["My files", 0], ["Projects", 1], ["Reading", 1], ["Work", 1], ["Work / Clients", 2]].map(([n, d], k) => `<label class="row keep" style="min-height:44px;padding-left:${16 + d * 20}px;cursor:pointer"><input type="radio" name="mv"${k === 3 ? " checked" : ""}><span class="ri folder">${ic("folder")}</span><div class="main">${n}</div></label>`).join("")}</div>
  <div class="actions">${btn(ic("plus") + "New folder", "quiet", "dialog(newFolder())")}<span class="spacer"></span>${btn("Cancel", "quiet", "closeDialog()")}${btn("Move here", "primary", "closeDialog();toast('Moved to Work')", "data-go")}</div>`;
const shareDialog = (n) => `<h3>Share a copy of ${n}</h3><p>The other person gets a copy. Your document stays as it is.</p>
  ${sel(["sam", "Anyone with the link"], "With")}
  <label class="radio"><input type="radio" name="fmt" checked><span><b>PDF with your notes</b><br><span class="muted">Opens anywhere.</span></span></label>
  <label class="radio"><input type="radio" name="fmt"><span><b>reMarkable file (.rmdoc)</b><br><span class="muted">Notes stay editable, to put on a tablet.</span></span></label>
  <div class="actions">${btn("Cancel", "quiet", "closeDialog()")}${btn("Share", "primary", "closeDialog();toast('Shared with sam')", "data-go")}</div>`;
const downloadDialog = (n) => `<h3>Download ${n}</h3>
  <label class="radio"><input type="radio" name="dl" checked><span><b>PDF with your notes</b><br><span class="muted">Opens anywhere.</span></span></label>
  <label class="radio"><input type="radio" name="dl"><span><b>reMarkable file (.rmdoc)</b><br><span class="muted">To put back on a tablet.</span></span></label>
  <div class="actions">${btn("Cancel", "quiet", "closeDialog()")}${btn("Download", "primary", "closeDialog();toast('Downloading')", "data-go")}</div>`;
function docSearch(v) {
  const res = document.getElementById("docres"), list = document.getElementById("doclist");
  if (!v) { res.classList.add("hidden"); list.classList.remove("hidden"); return; }
  list.classList.add("hidden"); res.classList.remove("hidden");
  res.innerHTML = `${label("Names")}${group(row("Meeting notes", "My files / Work", "", { icon: "note", href: "#reader" }))}${label("Found in the text")}${group(row("Annual report.pdf", `...the <mark>${esc(v)}</mark> for next year is set in March...`, "", { icon: "pdf", href: "#reader" }), row("Weekly plan", `Page 2: <mark>${esc(v)}</mark> with the team`, "", { icon: "note", href: "#reader" }))}`;
}
route("docs", "docs", "My files", () => {
  const head = `${doctabs("docs")}<div class="hstack" style="margin-bottom:12px"><label class="search">${ic("search")}<input placeholder="Search names and text" aria-label="Search names and text" oninput="docSearch(this.value)"></label>${btn(ic("plus") + "<span>New folder</span>", "quiet", "dialog(newFolder())")}${btn(ic("upload") + "Upload", "primary", "run(document.getElementById('upl').firstElementChild,{steps:['Uploading 2 files'],detail:'Report.pdf, Scan.pdf',done:'2 files uploaded',doneSub:'They reach the tablet at its next sync.'})")}</div>
    <div class="crumbs"><a href="#docs">My files</a>/<b>Work</b></div>`;
  if (S.st === "loading") return head + skeleton(5);
  if (S.st === "error") return head + errorBox("your documents");
  if (S.st === "empty") return head + group(empty("files", "This folder is empty", "Drop PDF or EPUB files here, or upload them.", btn(ic("upload") + "Upload", "primary")));
  return `${head}
    ${S.st === "need" ? notice("warn", "alert", "<b>Paper Pro Move sent a smaller library.</b> It has 12 documents fewer than this server. Take it, or keep this one?", `<span class="hstack">${btn("Keep this one", "quiet sm", "ask('Keep this library?','The tablet gets this server&rsquo;s documents back at its next sync.','Keep')")}${btn("Take the tablet's", "sm", "ask('Take the smaller library?','12 documents leave this server. They go to Trash first.','Take it')")}</span>`) + "<div style=\"height:12px\"></div>" : ""}
    ${S.st === "busy" ? `<div class="drop">${ic("upload", "lg")}<div><b>Drop to upload to Work</b></div><div class="faint">PDF, EPUB and reMarkable files</div></div>` : ""}
    ${S.st === "away" ? notice("info", "moon", "Paper Pro Move is away. Changes made here reach it when it is back.") + "<div style=\"height:12px\"></div>" : ""}
    <div id="upl"><div></div></div>
    <div class="group docgrid" id="doclist">${docRows()}</div><div id="docres" class="hidden"></div>
    <div class="selbar hidden" id="docbar"><b id="doccount">1 chosen</b><span class="spacer"></span>${btn("Clear", "quiet sm", "document.querySelectorAll('#doclist .check').forEach(c=>c.checked=false);docPick()")}${btn("Move", "sm", "dialog(moveDialog())")}${btn("Download", "sm", "dialog(downloadDialog('2 documents'))")}${btn("Archive", "sm", "toast('Archived')")}${btn("Trash", "sm", "toast('Moved to trash')")}</div>
    <p class="faint" style="margin-top:10px">Drop files anywhere on this page to upload them here.</p>`;
});
route("reader", "docs", "Meeting notes", () => `${backlink("Work", "#docs")}<div class="hstack" style="margin-bottom:14px"><h1 style="flex:1;font-size:20px">Meeting notes</h1>
  ${btn(ic("chev") , "quiet sm icon-only", "", 'aria-label="Previous page" style="transform:rotate(180deg)"')}<span class="muted" style="font-size:13px">2 of 6</span>${btn(ic("chev"), "quiet sm icon-only", "", 'aria-label="Next page"')}
  ${btn(ic("download") + "Download", "sm", "dialog(downloadDialog('Meeting notes'))")}${btn(ic("more"), "quiet sm icon-only", "dialog(docMenu('Meeting notes'))", 'aria-label="More"')}</div>
  <div class="reader"><i></i><i></i><i style="width:70%"></i><i></i><i style="width:40%"></i></div><p class="faint" style="text-align:center;margin-top:10px">Arrow keys turn pages.</p>`);
route("archive", "docs", "Archive", () => `${doctabs("archive")}<p class="lead">Kept on this server, off your tablet. Restore puts one back on it.</p>${S.st === "empty" ? group(empty("archive", "Nothing is archived", "Archive a document from its menu to free space on the tablet.")) : S.st === "loading" ? skeleton(3) :
  `<div class="group"><table class="table"><thead><tr><th>Name</th><th>Archived</th><th>Size</th><th class="r"><span class="sr">Actions</span></th></tr></thead><tbody>${[["Old journal 2024", "3 Nov", "28 MB"], ["Tax forms.pdf", "2 Oct", "4.1 MB"], ["Handwriting from Obsidian: Ideas", "1 Oct", "2.2 MB"]].map(([n, d, z]) => `<tr><td class="first" data-l="Name">${n}</td><td data-l="Archived">${d}</td><td data-l="Size">${z}</td><td class="r" data-l="">${btn("Restore", "sm", "toast('Restored to My files')")} ${btn("Delete", "quiet sm", "ask('Delete forever?','It leaves this server. This can not be undone.','Delete forever',true)")}</td></tr>`).join("")}</tbody></table></div>`}`);
route("trash", "docs", "Trash", () => `${doctabs("trash")}<div class="pagehead"><div><p class="lead">Deleted here or on the tablet. Put one back, or delete it forever.</p></div>${S.st === "empty" ? "" : btn("Empty trash", "danger", "ask('Empty the trash?','3 documents are deleted forever. This can not be undone.','Empty trash',true)")}</div>
  ${S.st === "empty" ? group(empty("trash", "The trash is empty", "Deleted documents wait here.")) : group(...[["Draft ideas", "Notebook · deleted yesterday on the tablet"], ["Scan 0412.pdf", "PDF · deleted 10 Dec here"], ["Old plan", "Notebook · deleted 2 Dec"]].map(([n, s]) => row(n, s, btn("Put back", "sm", "toast('Put back in My files')") + btn("Delete", "quiet sm", "ask('Delete forever?','This can not be undone.','Delete forever',true)"), { icon: "note" })))}`);
let ACTV = "changes";
route("activity", "docs", "Activity", () => {
  const chips = `<div class="chips" style="margin-bottom:14px">${[["changes", "Changes"], ["mail", "Sent by email"], ["shared", "Shared"]].map(([k, t]) => `<button class="chip${ACTV === k ? " on" : ""}" aria-pressed="${ACTV === k}" onclick="ACTV='${k}';render()">${t}</button>`).join("")}</div>`;
  let body;
  if (S.st === "empty") body = group(empty("activity", ACTV === "mail" ? "No emails sent yet" : ACTV === "shared" ? "Nothing shared yet" : "Nothing has happened yet", ACTV === "mail" ? "Documents you send by email from the tablet show here." : ACTV === "shared" ? "Share a copy from a document's menu." : "Uploads, changes and syncs show here."));
  else if (ACTV === "mail") body = `<div class="group"><table class="table"><thead><tr><th>Subject</th><th>To</th><th>Attached</th><th>When</th><th>Result</th></tr></thead><tbody>${[["Meeting notes", "sam@example.com", "Meeting notes.pdf", "Today", st("ok", "Sent")], ["Sketch", "vault@example.com", "Sketch.png", "Yesterday", st("bad", "Refused by the mail server")]].map((r) => `<tr>${r.map((c, k) => `<td class="${k ? "" : "first"}" data-l="${["Subject", "To", "Attached", "When", "Result"][k]}">${c}</td>`).join("")}</tr>`).join("")}</tbody></table></div>`;
  else if (ACTV === "shared") body = `<div class="group"><table class="table"><thead><tr><th>Document</th><th>With</th><th>From</th><th>When</th></tr></thead><tbody><tr><td class="first" data-l="Document">Weekly plan</td><td data-l="With">sam</td><td data-l="From">You</td><td data-l="When">12 Dec</td></tr></tbody></table></div>`;
  else body = group(row("Meeting notes", "Changed on Paper Pro Move", "09:12", { icon: "note" }), row("Annual report.pdf", "Uploaded here", "Yesterday", { icon: "upload" }), row("Old journal 2024", "Archived here", "3 Nov", { icon: "archive" }), row("Draft ideas", "Deleted on the tablet", "1 Nov", { icon: "trash" }), row("Desktop app", "Unpaired", "1 Nov", { icon: "screen" }));
  return doctabs("activity") + chips + body;
});

/* ---------- Connections ---------- */
const KINDS = [["vault", "Obsidian", "Notes and notebooks, both ways", "setup-obsidian"], ["recipe", "Paprika", "Pantry and grocery lists", "setup-paprika"], ["nas", "NAS (SMB)", "Books and papers from a shared folder", "setup-nas"],
  ["cloud", "Dropbox", "Files in the tablet's menu", "setup-storage"], ["cloud", "Google Drive", "Files in the tablet's menu", "setup-storage"], ["cloud", "OneDrive", "Files in the tablet's menu", "setup-storage"],
  ["disk", "WebDAV or FTP", "Files from your own server", "setup-storage"], ["folder", "A folder on this server", "Files you put next to it", "setup-storage"], ["calendar", "Calendar", "Planner pages from a calendar link", "setup-storage"], ["chat", "Messages", "Send a page to a chat", "setup-storage"]];
route("connections", "conn", "Connections", () => {
  const head = pagehead("Connections", "What your tablets can reach: notes, recipes and files.", link(ic("plus") + "Add a connection", "#conn-add", "primary"));
  if (S.st === "loading") return head + skeleton(4);
  if (S.st === "error") return head + errorBox("your connections");
  if (S.st === "empty") return head + group(empty("plug", "No connections yet", "Bring notes, recipes or files to your tablet. Each takes a minute or two.", link("Add a connection", "#conn-add", "primary")));
  return `<div class="read">${head}${group(
    row("Obsidian", S.st === "need" ? "1 note to choose · 42 removals wait" : "Synced 1 min ago", S.st === "need" ? tag("Needs you", "warn") : st("ok", "Syncing"), { icon: "vault", href: "#obsidian" }),
    row("Paprika", S.st === "need" ? "The app on Paper Pro Move has an old key" : "Read 2 min ago", S.st === "need" ? st("bad", "App stopped") : st("ok", "Works"), { icon: "recipe", href: "#paprika" }),
    row("Home NAS", "books on 192.0.2.10", S.st === "error" ? st("bad", "Can not connect") : st("ok", "Works"), { icon: "nas", href: "#nas" }),
    row("Dropbox", "In the tablet's menu", st("ok", "Works"), { icon: "cloud", href: "#storage" }),
    row("Calendar", "Not checked yet", st("warn", "Check it"), { icon: "calendar", href: "#storage" }),
    row("Mods", "The mod list for your tablets, from Vellum", st("ok", "On"), { icon: "box", href: "#mods" }))}
    <p class="faint" style="margin-top:10px">Each shows in the tablet's menu with its name. Removing one leaves the files at the other end alone.</p></div>`;
});
route("conn-add", "conn", "Add a connection", () => `<div class="read">${backlink("Connections", "#connections")}${pagehead("What do you want on the tablet?", "Pick one. Each takes a minute or two.")}
  <div class="kinds">${KINDS.map(([i, n, s, h]) => `<a class="kind" href="#${h}"><span class="ri" style="width:32px;height:32px;border-radius:var(--r-sm);background:var(--c-raised);display:grid;place-items:center;color:var(--c-muted)">${ic(i)}</span><b>${n}</b><span class="s">${s}</span></a>`).join("")}</div></div>`);
const stepsPage = (title, lead, items) => `<div class="read">${backlink("Add a connection", "#conn-add")}${pagehead(title, lead)}<ol class="numbered">${items.map(([h, body]) => `<li><h3>${h}</h3>${body}</li>`).join("")}</ol></div>`;
route("setup-obsidian", "conn", "Connect Obsidian", () => stepsPage("Connect Obsidian", "Notes go to the tablet as documents. What you write by hand comes back into the notes.", [
  ["In Obsidian, copy a setup link", `<p class="muted">Settings, Self-hosted LiveSync, Setup, then Copy current settings as a new setup URI. Choose a passphrase. <a href="#">LiveSync's guide</a></p>`],
  ["Paste it here", `${field("Setup link", "", "", S.st === "error" ? { ph: "obsidian://setuplivesync?settings=...", error: "This is not a setup link. Copy it again from Obsidian." } : { ph: "obsidian://setuplivesync?settings=..." })}${field("Its passphrase", "", "", { type: "password" })}${fold("The database is reached another way from this server", "", "", field("Database address from this server", "", "", { ph: "http://couchdb:5984" }))}`],
  ["Name it and connect", `${field("Name on the tablet", "Notes")}<div class="group" data-host><div class="row keep"><div class="main s">You choose the folders next.</div>${btn("Connect", "primary", "run(this,{steps:['Reaching the vault','Reading its folders'],done:'Connected',doneSub:'The first sync starts in a few seconds.',after:'<a class=&quot;btn sm&quot; href=&quot;#obsidian&quot;>Choose folders</a>'})")}</div></div>`]]));
route("setup-paprika", "conn", "Connect Paprika", () => stepsPage("Connect Paprika", "Your pantry and grocery lists, on the tablet.", [
  ["Sign in to Paprika", `${field("Paprika email", "", "", { ph: "you@example.com" })}${field("Paprika password", "", "", S.st === "error" ? { type: "password", error: "Paprika did not accept this email and password." } : { type: "password" })}<div data-host>${btn("Sign in", "", "run(this,{steps:['Signing in at Paprika'],done:'Paprika accepted the login'})")}</div>`],
  ["Put the app on your tablet", `<div class="group" data-host><div class="row keep"><div class="main"><div class="t">Paper Pro Move</div><div class="s">Restarts its app once · about 1 minute</div></div>${btn("Install the app", "primary", "act(this,'piece',{q:'Install the Paprika app?',does:'With this server&rsquo;s address and its key.',done:'Paprika app installed'})")}</div></div>
    <p class="faint" style="margin-top:8px">No linked tablet? <a href="#paprika">Download the app and its settings file</a> instead.</p>`],
  ["Open it from the tablet's sidebar", `<p class="muted">The lists are read every few minutes while it is open.</p>`]]));
route("setup-nas", "conn", "Connect a NAS", () => stepsPage("Connect a NAS", "A shared folder shows in the tablet's menu, to open books and papers from.", [
  ["Where is it?", `<div class="two">${field("NAS", "192.0.2.10", "A name or an address.")}${field("Share", "books")}</div>${field("Folder in the share", "", "", { ph: "Empty: the whole share" })}`],
  ["Sign in", `<div class="two">${field("User name", "reader")}${field("Password", "", "", { type: "password" })}</div>`],
  ["Name it and test", `${field("Name on the tablet", "Home NAS")}<div class="group" data-host><div class="row keep"><div class="main s">It saves only when the test works.</div>${btn("Test and save", "primary", S.st === "error" ? "run(this,{steps:['Reaching 192.0.2.10'],failed:'Can not connect: the NAS did not answer on port 445'})" : "run(this,{steps:['Reaching 192.0.2.10','Opening the share'],done:'Works',doneSub:'Home NAS shows in the tablet&rsquo;s menu.'})")}</div></div>`]]));
route("setup-storage", "conn", "Connect Dropbox", () => stepsPage("Connect Dropbox", "Drive, OneDrive, WebDAV, FTP, a folder, a calendar and messages each have a short form like this.", [
  ["Make an app at Dropbox", `<p class="muted">In the Dropbox App Console: Scoped access, Full Dropbox, any name. <a href="#">Open the App Console</a></p>`],
  ["Give it this address", `<p class="muted">On its Settings tab, under Redirect URIs:</p><div class="hstack"><div class="code" style="flex:1">https://cloud.example.com/integrations/callback</div>${btn("Copy", "sm", "toast('Copied')")}</div>`],
  ["Paste its key and secret", `<div class="two">${field("App key", "", "", { ph: "From the Settings tab" })}${field("App secret", "", "", { type: "password" })}</div><div data-host>${btn("Connect", "primary", "run(this,{steps:['Opening Dropbox to sign in','Checking'],done:'Connected',doneSub:'Dropbox shows in the tablet&rsquo;s menu.'})")}</div>`]]));
route("storage", "conn", "Dropbox", () => `<div class="read">${backlink("Connections", "#connections")}${pagehead("Dropbox", "Files from Dropbox in the tablet's menu.")}${group(row("Connection", "Checked 1 hour ago", st("ok", "Works") + btn("Test", "quiet sm", "run(this,{steps:['Checking'],done:'Works'})"), { icon: "cloud", host: 1 }), row("Name on the tablet", "", "<span>Dropbox</span>" + btn("Rename", "quiet sm")), row("Sign in again", "If Dropbox signed this server out.", btn("Sign in again", "sm")), row("Remove", "It leaves the tablet's menu. Your files in Dropbox stay.", btn("Remove", "danger sm", "ask('Remove Dropbox?','It leaves the tablet&rsquo;s menu. Files in Dropbox are not touched.','Remove',true)")))}</div>`);
route("nas", "conn", "Home NAS", () => `<div class="read">${backlink("Connections", "#connections")}${pagehead("Home NAS", "books on 192.0.2.10, in the tablet's menu.")}
  ${S.st === "error" ? notice("bad", "alert", "<b>Can not connect.</b> The NAS did not answer on port 445. Is it on, and at the same address?", btn("Test again", "sm")) + "<div style='height:12px'></div>" : ""}
  <div class="group" style="padding:20px"><div class="two">${field("NAS", "192.0.2.10")}${field("Share", "books")}</div>${field("Folder in the share", "", "", { ph: "Empty: the whole share" })}<div class="two">${field("User name", "reader")}${field("Password", "", "Saved. Empty keeps it.", { type: "password" })}</div>${field("Name on the tablet", "Home NAS")}
  <div class="hstack" data-host>${btn("Save", "primary", "toast('Saved')")}${btn("Test", "", S.st === "error" ? "run(this,{steps:['Reaching 192.0.2.10'],failed:'Can not connect'})" : "run(this,{steps:['Reaching 192.0.2.10','Opening the share'],done:'Works'})")}</div></div>
  <div class="group" style="margin-top:12px">${row("Remove", "It leaves the tablet's menu. Files on the NAS are not touched.", btn("Remove", "danger sm", "ask('Remove Home NAS?','It leaves the tablet&rsquo;s menu. Files on the NAS are not touched.','Remove',true)"))}</div></div>`);

/* Obsidian: status, what syncs, when things disagree, what was kept, advanced */
function compareDialog() {
  return `<h3>Weekly plan changed in both places</h3><p>Changed on the reMarkable at 09:10 and in the vault at 09:12.</p>
  <div class="compare"><div class="side"><b>On the reMarkable</b>Monday: call the printer<br>Tuesday: <ins>review with sam</ins><br>Friday: ship</div><div class="side"><b>In the vault</b>Monday: call the printer<br>Tuesday: <del>review</del> <ins>moved to Wednesday</ins><br>Friday: ship</div></div>
  <div class="actions">${btn("Keep the reMarkable's", "", "closeDialog();toast('Kept the reMarkable&rsquo;s')")}${btn("Keep the vault's", "", "closeDialog();toast('Kept the vault&rsquo;s')")}${btn("Keep both", "primary", "closeDialog();toast('Kept both: the vault has a copy')", "data-go")}</div>`;
}
function removalsDialog() {
  return `<h3>42 removals wait for your OK</h3><p>Many notes left the vault at once. If you did not delete or move them, leave it: the list clears when they are back.</p>
  <div class="group" style="margin-top:12px;max-height:220px;overflow:auto">${["Projects/Garden", "Projects/Kitchen", "Reading/Notes on books", "Reading/Quotes", "and 38 more"].map((n) => row(n, "", "", { icon: "note", keep: 1 })).join("")}</div>
  <div class="actions">${btn("Leave them", "quiet", "closeDialog()")}${btn("Allow these removals", "danger solid", "closeDialog();toast('Allowed: they go at the next sync')", "data-go")}</div>`;
}
function foldersDialog() {
  return `<h3>Send to the reMarkable</h3><p>Choose the vault folders that go to the tablet.</p>${search("Filter folders")}
  <div class="group" style="margin-top:10px">${[["Projects", 1], ["Reading", 1], ["Journal", 1], ["Templates", 0], ["Archive", 1], ["Notes that are in no folder", 0]].map(([n, c]) => `<label class="row keep" style="min-height:44px;cursor:pointer"><input type="checkbox" class="check"${c ? " checked" : ""}><div class="main">${n}</div></label>`).join("")}</div>
  <div class="actions">${btn("Cancel", "quiet", "closeDialog()")}${btn("Save", "primary", "closeDialog();toast('Saved: it syncs in a few seconds')", "data-go")}</div>`;
}
route("obsidian", "conn", "Obsidian", () => {
  if (S.st === "empty") return `<div class="read">${backlink("Connections", "#connections")}${group(empty("vault", "No vault connected", "Connect your Obsidian vault to keep notes and notebooks in step.", link("Connect Obsidian", "#setup-obsidian", "primary")))}</div>`;
  const need = S.st === "need" || S.st === "normal";
  return `<div class="read">${backlink("Connections", "#connections")}${pagehead("Obsidian", "Notes and notebooks, in step with your vault Notes.")}
  ${group(row(S.st === "busy" ? "Syncing now" : S.st === "error" ? "Can not reach the vault" : "Synced 1 min ago", S.st === "error" ? "The database at couchdb did not answer." : "137 notes · 22 notebooks", S.st === "busy" ? st("busy", "Syncing") : S.st === "error" ? btn("Try again", "sm") : btn("Sync now", "sm", "run(this,{steps:['Syncing'],done:'Synced'})"), { icon: "vault", host: 1 }), row("Pause everything", "Nothing syncs until you turn this off.", sw(false, "Pause everything")))}
  ${need ? `<h2>Needs you</h2>${group(row("Weekly plan changed in both places", "Choose which to keep. Nothing is lost meanwhile.", btn("Compare", "primary sm", "dialog(compareDialog(),true)"), { icon: "alert" }), row("42 removals wait for your OK", "Many notes left the vault at once.", btn("Look", "sm", "dialog(removalsDialog())"), { icon: "trash" }))}` : ""}
  <h2>What syncs</h2>${group(
    row("Send to the reMarkable", "Projects, Reading and 2 more", btn("Choose folders", "sm", "dialog(foldersDialog())"), { icon: "tablet" }),
    fold("Notes on the reMarkable", "How notes look on the tablet", "", group(row("Text size", "", sel(["Normal", "Large", "Larger"], "", "sm")), row("Bring handwriting back", "Pages you write or highlight on show at the end of the same note.", sw(true, "Bring handwriting back")), row("Show the vault under Import files", "Its PDFs and ebooks, on the tablet.", sw(true, "Import files")))),
    fold("Notebooks in the vault", "How notebooks look in Obsidian", "", group(row("Let edits in the vault change the reMarkable", "Changes typed text only, never handwriting.", sw(false, "Write back")), row("Page images for typed pages", "Pages with handwriting always have one.", sw(true, "Page images")), row("List numbers as on the reMarkable", "Needs the Obsidian plug-in.", sw(true, "List numbers")))),
    fold("Menu entries on the tablet", "Send to vault, Convert", st("ok", "Installed"), `<p class="muted">Adds Send to vault and Convert to a document's More menu. Installed as an extra on Paper Pro Move.</p><div class="hstack">${link("Open extras", "#tools", "sm")}${btn("Download the files", "quiet sm")}${btn("Make a new config.qml", "quiet sm", "ask('Make a new config.qml?','The one on the tablet stops working until you copy the new one over.','Make a new file')")}</div>`))}
  <h2>When things disagree</h2>${group(
    row("When a note changes in both places", "For changes made before the two could sync.", sel(["Always ask me", "Join, ask about the rest", "Join, the reMarkable wins", "Join, the vault wins"], "", "sm")),
    row("When a synced copy is deleted", "", sel(["Keep the original, stop syncing", "Bring the copy back", "Delete the original too"], "", "sm")),
    row("How things are removed", "Large removals always wait for your OK.", sel(["Move to the trash", "Delete for good"], "", "sm")))}
  <h2>Kept for you</h2>${group(
    row("Handwriting is never lost", "When a note goes, its notebook with your writing moves to Archive. 3 are there now.", link("Open Archive", "#archive", "sm"), { icon: "archive" }),
    fold("No longer synced", "2 items kept on one side after the copy went on the other", "", group(row("Ideas", "Its document is in Archive. The note is kept.", btn("Sync again", "sm")), row("Reading list", "Its notes were deleted in the vault. The notebook is kept.", btn("Sync again", "sm")))),
    fold("Trash", "3 notes", "", group(row("Draft", "", btn("Restore", "sm") + btn("Delete", "quiet sm", "ask('Delete for good?','It is deleted at once, on the reMarkable and in the vault.','Delete for good',true)")), `<div class="row keep"><div class="main"></div>${btn("Empty the trash", "danger sm", "ask('Empty the trash?','Everything in the vault&rsquo;s trash is deleted for good.','Empty the trash',true)")}</div>`)))}
  <h2>Advanced</h2>${group(
    row("Database", "couchdb, database notes", btn("Change", "quiet sm")),
    row("Call an address after every good sync", "For a monitor that warns when syncs stop.", btn("Set", "quiet sm", "dialog(webhookDialog())")),
    row("Recent activity", "What synced, for a bug report.", btn("Show", "quiet sm", "dialog(activityLog(),true)")),
    row("Disconnect the vault", "Nothing more syncs. Notes and notebooks stay where they are.", btn("Disconnect", "danger sm", "ask('Disconnect the vault?','Nothing more syncs. Notes and notebooks stay where they are.','Disconnect',true)")))}</div>`;
});
const webhookDialog = () => `<h3>Call an address after every good sync</h3><p>At most once a minute. Empty: none is called.</p>${field("Address", "", "", { ph: "https://status.example.com/api/push/CHANGE_ME" })}<div class="actions">${btn("Cancel", "quiet", "closeDialog()")}${btn("Save", "primary", "closeDialog();toast('Saved')", "data-go")}</div>`;
const activityLog = () => `<h3>Recent activity</h3><div class="code log">09:12 synced 3 notes to the reMarkable\n09:10 brought handwriting back: Weekly plan\n<span class="w">09:10 conflict: Weekly plan changed in both places</span>\n08:55 synced 1 notebook to the vault</div><div class="actions">${btn("Copy all", "", "toast('Copied')")}${btn("Close", "primary", "closeDialog()", "data-go")}</div>`;
route("paprika", "conn", "Paprika", () => {
  if (S.st === "empty") return `<div class="read">${backlink("Connections", "#connections")}${group(empty("recipe", "No Paprika account connected", "Bring your pantry and grocery lists to the tablet.", link("Connect Paprika", "#setup-paprika", "primary")))}</div>`;
  return `<div class="read">${backlink("Connections", "#connections")}${pagehead("Paprika", "Your pantry and grocery lists on the reMarkable.")}
  ${group(row("you@example.com", "Read 2 min ago", btn("Check now", "sm", "run(this,{steps:['Asking Paprika'],done:'Read just now'})"), { icon: "recipe", host: 1 }),
    row("The app on Paper Pro Move", S.st === "need" ? "It has an old key since the server made a new one." : "Open now", S.st === "need" ? btn("Repair", "primary sm", "act(this,'repair')") : st("ok", "Works"), { icon: "tablet", host: 1 }))}
  <h2>The app on the tablet</h2>${group(
    row("Installed as an extra", "Updates and repairs from the tablet's Tools.", link("Open Tools", "#tools", "sm")),
    fold("Without a linked tablet", "Download the app and its settings file", "", `<ol style="margin:0;padding-left:18px;line-height:2"><li>${btn("Download the app", "sm")} from its release page</li><li>${btn("Download config.qml", "sm")} with this server's address and a key</li><li>Copy both to the tablet, then open the app from the sidebar</li></ol>`),
    row("Make a new key", "The old one stops working at once.", btn("New key", "quiet sm", "ask('Make a new key?','The app on the tablet stops working until it gets the new one. Repair does that for a linked tablet.','Make a new key')")))}
  <h2>How often</h2>${group(row("While the app is open", "Too often slows the server down.", sel(["Every minute", "Every 5 minutes", "Every 15 minutes"], "", "sm")), row("While the app is closed", "Keeps the lists ready.", sel(["Every hour", "Every 6 hours", "Never"], "", "sm")), row("Call an address after every good check", "", btn("Set", "quiet sm", "dialog(webhookDialog())")))}
  <h2>Account</h2>${group(row("Change the login", "Another account replaces these lists on the tablet.", btn("Change", "quiet sm")), row("Disconnect Paprika", "The server forgets the login and the app's key. Nothing changes in Paprika.", btn("Disconnect", "danger sm", "ask('Disconnect Paprika?','The server forgets the login and the app&rsquo;s key. Nothing changes in Paprika.','Disconnect',true)")))}</div>`;
});

/* ---------- Settings ---------- */
route("settings", "settings", "Settings", () => `<div class="read">${pagehead("Settings", admin() ? "People, your account and this server." : "Your account and your devices.")}
  ${admin() ? label("Server") : ""}${admin() ? group(row("Users", "admin, sam", "", { icon: "users", href: "#users" }), row("Server", "1.2.0 · 1.2.1 is out", tag("Update", "accent"), { icon: "gear", href: "#server" }), row("Storage", "14.2 GB used of 200 GB", "", { icon: "disk", href: "#server" }), row("Drawing pages", "Fonts and templates, so PDFs look as on the tablet", "", { icon: "font", href: "#drawing" })) : ""}
  ${label("You")}${group(row("Your account", "Password, light or dark, sign out", "", { icon: "user", href: "#account" }), row("Devices and apps", "Tablets and apps paired with your account", "", { icon: "tablet", href: "#devices" }))}</div>`);
route("users", "settings", "Users", () => `<div class="read">${backlink("Settings", "#settings")}${pagehead("Users", "Each person has their own documents and tablets.", btn(ic("plus") + "Add a user", "primary", "dialog(addUser())"))}
  ${S.st === "loading" ? skeleton(2) : `<div class="group"><table class="table"><thead><tr><th>User</th><th>Role</th><th>Tablets</th><th>Added</th><th class="r"><span class="sr">Actions</span></th></tr></thead><tbody>
    <tr><td class="first" data-l="User">admin <span class="faint">(you)</span></td><td data-l="Role">Admin</td><td data-l="Tablets">2</td><td data-l="Added">1 Dec</td><td class="r" data-l="">${btn("Edit", "quiet sm", "dialog(editUser('admin',1))")}</td></tr>
    <tr><td class="first" data-l="User">sam</td><td data-l="Role">User</td><td data-l="Tablets">1</td><td data-l="Added">5 Dec</td><td class="r" data-l="">${btn("Edit", "quiet sm", "dialog(editUser('sam',0))")}</td></tr></tbody></table></div>`}
  <p class="faint" style="margin-top:10px">Passcode resets asked from a tablet show under Needs you on the Tablet page.</p></div>`, { admin: 1 });
function addUser() {
  return `<h3>Add a user</h3><p>They sign in with these and pair their own tablet.</p>${field("User name", "", "", S.st === "error" ? { ph: "sam", error: "Enter a user name." } : { ph: "sam" })}${field("Email", "", "Optional. The sender when they email from the tablet.", { ph: "sam@example.com" })}${field("Password", "", "", { type: "password" })}
  <div class="row keep" style="padding:0"><div class="main"><div class="t">Admin</div><div class="s">Can add users and manage the server.</div></div>${sw(false, "Admin")}</div>
  <div class="actions">${btn("Cancel", "quiet", "closeDialog()")}${btn("Add user", "primary", "closeDialog();toast('sam can sign in now')", "data-go")}</div>`;
}
function editUser(n, me) {
  return `<h3>${n}</h3>${field("User name", n, me ? "Renaming signs you out; sign in with the new name." : "")}${field("Email", n === "sam" ? "sam@example.com" : "", "", { ph: "you@example.com" })}${field("New password", "", "Empty keeps the current one.", { type: "password" })}
  <div class="row keep" style="padding:0"><div class="main"><div class="t">Admin</div><div class="s">Can add users and manage the server.</div></div>${sw(!!me, "Admin")}</div>
  <div class="actions">${me ? "" : btn("Delete user", "danger", "dialog(deleteUser())")}<span class="spacer"></span>${btn("Cancel", "quiet", "closeDialog()")}${btn(me ? "Save and sign out" : "Save", "primary", "closeDialog();toast('Saved')", "data-go")}</div>`;
}
function deleteUser() {
  return `<h3>Delete sam?</h3><p>The account and all its documents on this server are deleted. This can not be undone.</p><div class="what">${ic("tablet")}<span>Their tablets stop syncing</span></div><div class="actions">${btn("Cancel", "quiet", "closeDialog()")}${btn("Delete", "danger solid", "closeDialog();toast('sam deleted')", "data-go")}</div>`;
}
route("account", "settings", "Your account", () => `<div class="read">${backlink("Settings", "#settings")}${pagehead("Your account", `Signed in as ${admin() ? "admin" : "sam"}.`)}
  <div class="group" style="padding:20px"><h3 style="margin-bottom:12px">Change password</h3>${field("Current password", "", "", { type: "password" })}${field("New password", "", "", { type: "password" })}${field("New password again", "", "", S.st === "error" ? { type: "password", error: "The two new passwords are not the same." } : { type: "password" })}${btn("Change password", "primary", "toast('Password changed')")}</div>
  <div class="group" style="margin-top:12px">${row("Look", "", sel(["Same as this device", "Light", "Dark"], "", "sm", "theme(['auto','light','dark'][this.selectedIndex])"))}${row("Sign out", "On this browser.", btn("Sign out", "sm", "ask('Sign out of rmfakecloud?','You can sign in again any time.','Sign out')"))}</div></div>`);
route("server", "settings", "Server", () => `<div class="read">${backlink("Settings", "#settings")}${pagehead("Server", "Its version, its storage and its log.")}
  ${label("Version")}${group(row("1.2.0", "The main image, built 17 Dec 21:40 · up for 3 days", st("ok", "Answers")),
    S.st === "loading" ? `<div class="row keep"><div class="main"><span class="sk w60"></span></div></div>` : fold("1.2.1 is out", "What changed, and how to update", tag("Update", "accent"), `<p class="muted">Faster backups, and Reconnect also sets up the extras. <a href="#">Release notes</a></p><p>On the host, in the folder of the compose file:</p><div class="code">docker compose pull\ndocker compose up -d</div><div class="hstack" style="margin-top:8px">${btn("Copy", "sm", "toast('Copied')")}</div>`),
    row("Look for new versions", "About once a day. Sends nothing about this server.", sw(true, "Look for new versions") + btn("Look now", "quiet sm", "run(this,{steps:['Looking'],done:'1.2.1 is the newest'})"), { host: 1 }))}
  ${label("Storage")}<div class="group" style="padding:16px 20px"><div class="hstack" style="margin-bottom:8px"><b style="flex:1">14.2 GB used</b><span class="muted">of 200 GB on the server's disk</span></div>
    <div class="meter" role="img" aria-label="Documents 9.1 GB, backups 4.8 GB, other 0.3 GB"><i style="width:4.6%;background:var(--c-accent)"></i><i style="width:2.4%;background:var(--c-ok)"></i><i style="width:0.4%;background:var(--c-warn)"></i></div>
    <div class="legend"><span><i style="background:var(--c-accent)"></i>Documents 9.1 GB</span><span><i style="background:var(--c-ok)"></i>Backups 4.8 GB</span><span><i style="background:var(--c-warn)"></i>Other 0.3 GB</span></div>
    <p class="faint" style="margin:10px 0 0">Backups keep the last 10 per tablet. Change it on a tablet's Backups tab.</p></div>
  ${label("Log")}<div class="group" style="padding:16px"><div class="hstack" style="margin-bottom:10px">${sel(["Warnings and errors", "Everything"], "", "sm")}<span class="spacer"></span>${btn("Refresh", "quiet sm")}${btn("Copy all", "quiet sm", "toast('Copied')")}</div>
    ${S.st === "empty" ? `<p class="muted">No warnings or errors since the server started.</p>` : `<div class="code log">12:05 <span class="w">WARN</span> paprika: the app on Paper Pro Move sent an old key\n09:14 INFO  Paper Pro Move synced 14 documents\n<span class="e">08:40 ERROR obsidian: couchdb did not answer, trying again in 30 s</span></div>`}</div></div>`, { admin: 1 });
route("drawing", "settings", "Drawing pages", () => `<div class="read">${backlink("Settings", "#settings")}${pagehead("Drawing pages", "So PDFs and previews here look as on the tablet. Copies only: nothing on the tablet changes.")}
  ${S.st === "need" ? notice("warn", "alert", "<b>The tablet's software changed.</b> Its templates may have too. Fetch them again.", btn("Fetch again", "sm")) + "<div style='height:12px'></div>" : ""}
  ${group(row("Page templates", "54, fetched from Paper Pro Move on 14 Dec", btn("Fetch again", "sm", "run(this,{steps:['Copying from the tablet'],done:'54 templates fetched'})") + btn("Add your own", "quiet sm"), { icon: "grid", host: 1 }),
    row("Fonts", "The free fonts, and 3 of your own", btn("Fetch from the tablet", "sm") + btn("Add your own", "quiet sm"), { icon: "font", host: 1 }),
    row("From which tablet", "", sel(["Paper Pro Move", "reMarkable 2"], "", "sm")))}
  <h2>Your own</h2>${group(row("MyGrid.template", "12 KB · used by 3 pages", btn("Remove", "quiet sm", "ask('Remove MyGrid?','Pages that use it are drawn on blank paper until you add it again.','Remove')"), { icon: "grid" }), row("Garamond.otf", "Typed text in 5 documents", btn("Remove", "quiet sm", "ask('Remove Garamond?','Typed text in it is set in the free font.','Remove')"), { icon: "font" }))}
  <p class="faint" style="margin-top:10px">Drop .template, .ttf or .otf files on this page to add them.</p></div>`, { admin: 1 });
route("devices", "settings", "Devices and apps", () => `<div class="read">${backlink("Settings", "#settings")}${pagehead("Devices and apps", "Everything paired with your account.", link(ic("plus") + "Add a tablet", "#add", "primary"))}
  ${label("Tablets")}${group(row("Paper Pro Move", "3.30.0.1 · linked · synced 2 min ago", st("ok", "Connected"), { icon: "tablet", href: "javascript:setTablet('ppm')" }), row("reMarkable 2", "3.29.1.0 · linked · seen 3 days ago", st("", "Away"), { icon: "tablet", href: "javascript:setTablet('rm2')" }))}
  ${label("Apps")}${group(`<div class="row" data-host><span class="ri">${ic("screen")}</span><div class="main"><div class="t">Desktop app</div><div class="s">Paired with a code on 3 Dec · syncs</div></div><div class="x">${btn("Unpair", "quiet sm", "act(this,'unpair',{q:'Unpair the desktop app?',does:'It stops syncing with this server.',tablet:'No restart',offline:1,done:'Desktop app unpaired',doneSub:''})")}</div></div>`)}
  <p style="margin-top:14px"><a href="javascript:dialog(otherWays(),true)">Pair an app with a code</a></p></div>`);
route("notallowed", "settings", "Not for you", () => `<div class="read">${group(empty("shield", "Only admins see this page", "Ask an admin, or go to your own settings.", link("Your settings", "#settings", "primary")))}</div>`);
route("notfound", "tablet", "Not found", () => `<div class="read">${group(empty("search", "There is nothing at this address", "The link may be old, or the document was deleted.", link("Go to My files", "#docs", "primary")))}</div>`);
