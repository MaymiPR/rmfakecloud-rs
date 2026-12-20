import constants from "../common/constants";
import { tabletWork } from "../ui/tabletBusy";
import { toast } from "../ui/toast";

class ApiServices {
  header() {
    return {
      "Content-Type": "application/json",
    };
  }
  checkLogin() {
    if (localStorage.getItem("currentUser")) {
      return fetch(`${constants.ROOT_URL}/`, {
        method: "HEAD",
      }).then(handleError);
    }
  }
  setup() {
    return fetch(`${constants.ROOT_URL}/setup`).then((r) => (r.ok ? r.json() : { needs_account: false })).catch(() => ({ needs_account: false }));
  }

  login(loginData) {
    // the answer is who signed in; the session itself is the HttpOnly cookie, which the page never reads
    return fetch(`${constants.ROOT_URL}/login`, {
      method: "POST",
      headers: { ...this.header(), Accept: "application/json" },
      body: JSON.stringify(loginData),
    })
      .then((r) => {
        if (!r.ok) {
          throw new Error(r.statusText);
        }
        return r.json();
      })
      .then((user) => {
        localStorage.setItem("currentUser", JSON.stringify(user));
        return user;
      });
  }
  logout() {
    removeUser();
    fetch(`${constants.ROOT_URL}/logout`);
  }

  // `copy`: a reMarkable document is imported under a new id, beside the one it was exported from
  upload(parent, files, copy = false) {
    const formData = new FormData();
    formData.append("parent", parent);
    if (copy) formData.append("copy", "yes");
    files.forEach((f) => {
      // file extensions which are not lowecase break the upload

      // set the file extension to be lower case
      let sub = f.name.split(".")
      const ext = sub[sub.length - 1].toLowerCase()
      sub.pop()
      sub.push(ext)

      // copy file data to new (lowecase) file
      const newFile = new File([f], sub.join("."), {type: f.type});
      formData.append("file", newFile);
    });

    return fetch(`${constants.ROOT_URL}/documents/upload`, {
      method: "POST",
      body: formData,
    }).then(async (r) => {
      if (r.status === 409) {
        const body = await r.json();
        const err = new Error(body.error);
        err.status = 409;
        err.docId = body.docId;
        throw err;
      }
      if (!r.ok) {
        const body = await r.json();
        throw new Error(body.error || r.statusText);
      }
      return r.json();
    });
  }

  listPasscodeResets() {
    return fetch(`${constants.ROOT_URL}/passcode/resets`, {
      method: "GET",
      headers: this.header(),
    }).then((r) => {
      handleError(r);
      return r.json();
    });
  }
  approvePasscodeReset(uuid) {
    return fetch(`${constants.ROOT_URL}/passcode/resets/${uuid}/approve`, {
      method: "POST",
      headers: this.header(),
    }).then((r) => handleError(r));
  }
  dismissPasscodeReset(uuid) {
    return fetch(`${constants.ROOT_URL}/passcode/resets/${uuid}`, {
      method: "DELETE",
      headers: this.header(),
    }).then((r) => handleError(r));
  }

  resetPassword(resetPasswordForm) {
    return fetch(`${constants.ROOT_URL}/profile`, {
      method: "POST",
      headers: this.header(),
      body: JSON.stringify({
        ...resetPasswordForm,
      }),
    });
  }

  listDocument() {
    return fetch(`${constants.ROOT_URL}/documents`, {
      method: "GET",
      headers: this.header(),
    }).then((r) => {
      handleError(r);
      return r.json();
    });
  }
  // the sha256 of the setup script this server serves to this page, checked on the reMarkable before it runs
  setupSum() {
    return fetch(`${constants.ROOT_URL}/tablet/setup.sha256`, { headers: this.header() }).then((r) => {
      handleError(r);
      return r.json();
    });
  }

  getCode() {
    return fetch(`${constants.ROOT_URL}/newcode`, {
      method: "GET",
      headers: this.header(),
    }).then((r) => {
      handleError(r);
      return r.json();
    });
  }

  emptyTrash() {
    return fetch(`${constants.ROOT_URL}/trash/empty`, { method: "POST", headers: this.header() })
      .then(async (r) => { await handleError(r); return r.json(); });
  }
  // the tablet's picture of a document's first page; a new address when the document changed
  pictureOf(doc) {
    return `${constants.ROOT_URL}/documents/${encodeURIComponent(doc.id)}/thumbnail?v=${encodeURIComponent(doc.lastModified || "")}`;
  }
  // a PDF document's own file, in the byte ranges pdf.js asks for, to draw its first page
  pdfFileOf(doc) {
    return `${constants.ROOT_URL}/documents/${encodeURIComponent(doc.id)}/file`;
  }
  deleteDocument(id) {
    return fetch(`${constants.ROOT_URL}/documents/${id}`, {
      method: "DELETE",
      headers: this.header(),
    }).then((r) => handleError(r));
  }
  renameDocument(id, name) {
    return fetch(`${constants.ROOT_URL}/documents/${id}`, {
      method: "PATCH",
      headers: this.header(),
      body: JSON.stringify({ name }),
    }).then((r) => handleError(r));
  }
  moveDocument(id, parent) {
    return fetch(`${constants.ROOT_URL}/documents/${id}/parent`, {
      method: "PATCH",
      headers: this.header(),
      body: JSON.stringify({ parent }),
    }).then((r) => handleError(r));
  }
  // GET helper for the list endpoints below
  getJson(path) {
    return fetch(`${constants.ROOT_URL}/${path}`, { headers: this.header() }).then(async (r) => {
      await handleError(r);
      return r.json();
    });
  }
  send(method, path, body) {
    return fetch(`${constants.ROOT_URL}/${path}`, {
      method,
      headers: this.header(),
      body: body === undefined ? undefined : JSON.stringify(body),
    }).then((r) => handleError(r));
  }
  listArchive() { return this.getJson("archive"); }
  // The tablet link answers a failure with its words and, when it helps, the command to paste instead.
  // Everything but a read is work on the tablet: the link's buttons wait while it runs.
  // `quiet`: a read the page makes by itself, which leaves the buttons as they are
  tabletLink(method, path, body, quiet) {
    const asked = fetch(`${constants.ROOT_URL}/tablets${path}`, {
      method,
      headers: this.header(),
      body: body === undefined ? undefined : JSON.stringify(body),
    }).then(async (r) => {
      const data = await r.json().catch(() => ({}));
      if (r.status === 401) await handleError(r);
      if (!r.ok) throw Object.assign(new Error(data.error || r.statusText), { approve: data.approve, reach: data.reach });
      if (data.crashedOnExit) toast.info("The tablet's interface crashed on its way out and was started again.");
      return data;
    });
    return method === "GET" || quiet ? asked : tabletWork(asked);
  }
  listTabletLinks() { return this.tabletLink("GET", ""); }
  addTablet() { return this.tabletLink("POST", ""); }
  probeTablet(device, address) { return this.tabletLink("POST", `/${encodeURIComponent(device)}/probe`, { address }); }
  linkTabletOverTailscale(device, address) { return this.tabletLink("POST", `/${encodeURIComponent(device)}/tailscale`, { address }); }
  relinkTablet(device) { return this.tabletLink("POST", `/${encodeURIComponent(device)}/relink`); }
  linkTablet(device, password, confirmed) { return this.tabletLink("POST", `/${encodeURIComponent(device)}/link`, { password, confirmed }); }
  checkTablet(device) { return this.tabletLink("POST", `/${encodeURIComponent(device)}/check`); }
  // the same check, made by the tablet's page as it opens: no toast, buttons untouched; a tablet busy with an action
  // answers that it is busy, and the page keeps what it had
  // quiet: the server reads the tablet at most every 20 seconds and notes only a change in the audit log
  readTablet(device) { return this.tabletLink("POST", `/${encodeURIComponent(device)}/check?quiet=true`, undefined, true); }
  tabletActionPlan(device, action) { return this.tabletLink("GET", `/${encodeURIComponent(device)}/actions/${action}`); }
  // `replace`: Reinstall, which replaces a file changed on the tablet
  // `anyway`: Install anyway, on software the install was not tested on, named again as the owner's confirmation
  // `later`: Update all writes a piece without restarting the interface; the run's last action restarts it once
  runTabletAction(device, action, replace, anyway, later) {
    const q = [replace && "replace=true", anyway && `anyway=${action}`, later && "later=true"].filter(Boolean).join("&");
    return this.tabletLink("POST", `/${encodeURIComponent(device)}/actions/${action}${q ? `?${q}` : ""}`);
  }
  // a client's config.qml written again with a new token, the interface restarted, the file checked
  // the tablet's settings without their secrets; one changed, or all put back from a copy (each restarts the interface)
  tabletConfig(device) { return this.tabletLink("GET", `/${encodeURIComponent(device)}/config`); }
  setTabletConfig(device, section, key, value) { return this.tabletLink("PUT", `/${encodeURIComponent(device)}/config`, { section, key, value }); }
  restoreTabletConfig(device, copy) { return this.tabletLink("POST", `/${encodeURIComponent(device)}/config/restore`, { copy }); }
  // the tablet's sleep screen: a PNG, sent as it is
  setSleepScreen(device, file) {
    return fetch(`${constants.ROOT_URL}/tablets/${encodeURIComponent(device)}/sleep-screen`, { method: "PUT", body: file })
      .then(async (r) => {
        const data = await r.json().catch(() => ({}));
        if (r.status === 401) await handleError(r);
        if (!r.ok) throw new Error(data.error || r.statusText);
        return data;
      });
  }
  // the link's own SSH port on the tablet's tailnet: on, off or state
  switchTabletTailnet(device, what) { return this.tabletLink("POST", `/${encodeURIComponent(device)}/tailnet/${what}`); }
  // the tablet's two system slots: read, the other checked, the next boot switched, an image installed (confirmed)
  tabletSlots(device) { return this.tabletLink("GET", `/${encodeURIComponent(device)}/os`, undefined, true); }
  tabletSlotsDone(device) { return this.tabletLink("POST", `/${encodeURIComponent(device)}/os/done`, undefined, true); }
  checkTabletSlot(device, slot) { return this.tabletLink("POST", `/${encodeURIComponent(device)}/os/check/${slot}`); }
  switchTabletSlot(device, slot) { return this.tabletLink("POST", `/${encodeURIComponent(device)}/os/switch/${slot}?confirmed=os-switch`); }
  // reMarkable's images for the tablet's model; one downloaded, checked, sent and written in one press (confirmed),
  // cancelled before the tablet has it, and the restart that boots it (confirmed)
  tabletImages(device) { return this.tabletLink("GET", `/${encodeURIComponent(device)}/os/images`); }
  installTabletVersion(device, version, confirm) { return this.tabletLink("POST", `/${encodeURIComponent(device)}/os/install`, { version, confirm, confirmed: "os-install" }); }
  cancelTabletInstall(device) { return this.tabletLink("POST", `/${encodeURIComponent(device)}/os/install/cancel`); }
  rebootTablet(device, slot) { return this.tabletLink("POST", `/${encodeURIComponent(device)}/os/reboot/${slot}?confirmed=os-reboot`); }
  installTabletImage(device, file, downgrade) {
    return fetch(`${constants.ROOT_URL}/tablets/${encodeURIComponent(device)}/os/image?name=${encodeURIComponent(file.name)}&confirmed=os-install${downgrade ? "&downgrade=yes" : ""}`, { method: "PUT", body: file })
      .then(async (r) => {
        const data = await r.json().catch(() => ({}));
        if (r.status === 401) await handleError(r);
        if (!r.ok) throw new Error(data.error || r.statusText);
        return data;
      });
  }
  // the tablet's files: listed anywhere, changed under /home/root only
  tabletFiles(device, path) { return this.tabletLink("GET", `/${encodeURIComponent(device)}/files?path=${encodeURIComponent(path)}`); }
  changeTabletFiles(device, what, body) {
    if (what === "delete") return this.tabletLink("DELETE", `/${encodeURIComponent(device)}/files?path=${encodeURIComponent(body.path)}`);
    return this.tabletLink("POST", `/${encodeURIComponent(device)}/files/${what}`, body);
  }
  uploadTabletFile(device, path, file, replace = false) {
    return fetch(`${constants.ROOT_URL}/tablets/${encodeURIComponent(device)}/files?path=${encodeURIComponent(path)}${replace ? "&replace=yes" : ""}`, { method: "PUT", body: file })
      .then(async (r) => {
        const data = await r.json().catch(() => ({}));
        if (r.status === 401) await handleError(r);
        if (!r.ok) throw new Error(data.error || r.statusText);
        return data;
      });
  }
  // backups of the tablet's documents and settings kept here; making one or putting one back runs on its own
  tabletBackups(device) { return this.tabletLink("GET", `/${encodeURIComponent(device)}/backups`, undefined, true); }
  backupTablet(device) { return this.tabletLink("POST", `/${encodeURIComponent(device)}/backups`); }
  tabletReplaced(device) { return this.tabletLink("GET", `/${encodeURIComponent(device)}/replaced`); }
  finishPutBack(device) { return this.tabletLink("POST", `/${encodeURIComponent(device)}/replaced/finish`); }
  takeBackReplaced(device, name) { return this.tabletLink("POST", `/${encodeURIComponent(device)}/replaced/${name}/restore?confirmed=restore`); }
  restoreTabletBackup(device, name, otherTablet) { return this.tabletLink("POST", `/${encodeURIComponent(device)}/backups/${name}/restore?confirmed=restore${otherTablet ? "&tablet=other" : ""}`); }
  cancelTabletBackup(device) { return this.tabletLink("POST", `/${encodeURIComponent(device)}/backups/cancel`, undefined, true); }
  // a backup downloaded before, sent back to be checked and listed; its file name keeps its time
  uploadTabletBackup(device, file) {
    return fetch(`${constants.ROOT_URL}/tablets/${encodeURIComponent(device)}/backups/upload?file=${encodeURIComponent(file.name)}`, { method: "POST", body: file })
      .then(async (r) => {
        const data = await r.json().catch(() => ({}));
        if (r.status === 401) await handleError(r);
        if (!r.ok) throw new Error(data.error || r.statusText);
        return data;
      });
  }
  deleteTabletBackup(device, name) { return this.tabletLink("DELETE", `/${encodeURIComponent(device)}/backups/${name}`); }
  repairTabletConfig(device, client) { return this.tabletLink("POST", `/${encodeURIComponent(device)}/actions/repair-config?client=${encodeURIComponent(client)}`); }
  // an action that changes the tablet's own system, named again as the owner's confirmation of this press
  runConfirmedTabletAction(device, action) { return this.tabletLink("POST", `/${encodeURIComponent(device)}/actions/${action}?confirmed=${action}`); }
  unlinkTablet(device) { return this.tabletLink("DELETE", `/${encodeURIComponent(device)}`); }
  dropOtherKeys(device) { return this.tabletLink("POST", `/${encodeURIComponent(device)}/other-keys/drop`); }
  // a library a device sent that the server holds back until the owner takes it or keeps the one there is
  heldLibrary() { return this.getJson("root/held"); }
  takeHeldLibrary() { return this.send("POST", "root/held/allow"); }
  keepHeldLibrary() { return this.send("POST", "root/held/keep"); }
  archiveDocument(id) { return this.send("POST", `documents/${id}/archive`); }
  restoreDocument(id) { return this.send("POST", `archive/${id}/restore`); }
  deleteArchived(id) { return this.send("DELETE", `archive/${id}`); }
  shareTargets() { return this.getJson("sharetargets"); }
  shareDocument(id, userid) { return this.send("POST", `documents/${id}/share`, { userid }); }
  listShares() { return this.getJson("shares"); }
  listEvents() { return this.getJson("events"); }
  listEmails() { return this.getJson("emails"); }
  listDevices() { return this.getJson("devices"); }
  version() { return this.getJson("version"); }
  // the server's own update check (an admin's)
  updates() { return this.getJson("admin/updates"); }
  checkUpdates() { return this.sendJson("POST", "admin/updates/check"); }
  autoUpdates(auto) { return this.sendJson("PUT", "admin/updates", { auto }); }
  sendJson(method, path, body) {
    return fetch(`${constants.ROOT_URL}/${path}`, {
      method,
      headers: this.header(),
      body: body === undefined ? undefined : JSON.stringify(body),
    }).then(async (r) => {
      await handleError(r);
      return r.json();
    });
  }
  renameDevice(id, name) { return this.send("PATCH", `devices/${encodeURIComponent(id)}`, { name }); }
  // Unpair: says whether a linked tablet was told ("told", or "not-told" with the reason) or shows it at its next sync
  removeDevice(id) {
    return fetch(`${constants.ROOT_URL}/devices/${encodeURIComponent(id)}`, { method: "DELETE", headers: this.header() })
      .then((r) => (r.ok ? r.json().catch(() => ({})) : handleError(r)));
  }
  // Sync now: the server tells that device to sync; an asleep one is refused with words that say so
  syncDevice(id) { return this.send("POST", `devices/${encodeURIComponent(id)}/sync`); }
  serverLog() { return this.getJson("admin/logs"); }
  listTemplates() { return this.getJson("templates"); }
  oauthProviders() { return this.getJson("integrations/oauth"); }
  // connects to a NAS with the dialog's settings and lists the chosen folder: { ok, message, at }
  smbTest(form) {
    return fetch(`${constants.ROOT_URL}/smb/test`, { method: "POST", headers: this.header(), body: JSON.stringify(form) })
      .then(async (r) => { await handleError(r); return r.json(); });
  }
  // checks a saved NAS with its saved settings: { ok, message, at }
  smbCheck(id) {
    return fetch(`${constants.ROOT_URL}/smb/check`, { method: "POST", headers: this.header(), body: JSON.stringify({ id }) })
      .then(async (r) => { await handleError(r); return r.json(); });
  }
  obsidian() { return this.getJson("obsidian"); }
  obsidianConnect(uri, passphrase, address) { return this.send("POST", "obsidian/connect", { uri, passphrase, address }); }
  obsidianDisconnect() { return this.send("DELETE", "obsidian"); }
  obsidianSettings(patch) { return this.send("PUT", "obsidian/settings", patch); }
  obsidianFolder(kind, path, on) { return this.send("PUT", "obsidian/folders", { kind, path, on }); }
  obsidianHeartbeat(url) { return this.send("PUT", "obsidian/heartbeat", { url }); }
  obsidianImportFiles(on) { return this.send("PUT", "obsidian/import-files", { on }); }
  obsidianConflict(id) { return this.getJson(`obsidian/conflicts/${encodeURIComponent(id)}`); }
  obsidianAction(action) {
    return fetch(`${constants.ROOT_URL}/obsidian/action`, { method: "POST", headers: this.header(), body: JSON.stringify(action) })
      .then(async (r) => { await handleError(r); return r.json(); });
  }
  obsidianToken() {
    return fetch(`${constants.ROOT_URL}/obsidian/token`, { method: "POST", headers: this.header() })
      .then(async (r) => { await handleError(r); return r.json(); });
  }
  // the package manager for the tablets' mods; its actions are work on the tablet, as the link's are
  mods() { return this.getJson("mods"); }
  modsSend(method, path, body) {
    return fetch(`${constants.ROOT_URL}/mods${path}`, { method, headers: this.header(), body: body === undefined ? undefined : JSON.stringify(body) }).then(async (r) => {
      await handleError(r);
      return r.json();
    });
  }
  modsAdd() { return this.modsSend("POST", ""); }
  modsRemove() { return this.modsSend("DELETE", ""); }
  modsSettings(patch) { return this.modsSend("PUT", "/settings", patch); }
  modsCheck() { return this.modsSend("POST", "/check"); }
  // Check OS: which of a tablet's mods work on another software, from its last read
  modsCheckOs(device, os) { return this.getJson(`mods/tablets/${encodeURIComponent(device)}/check-os/${encodeURIComponent(os)}`); }
  modsTablet(device, read) { return this.getJson(`mods/tablets/${encodeURIComponent(device)}${read ? "?read=true" : ""}`); }
  modsPackageText(device, name, kind) { return this.getJson(`mods/tablets/${encodeURIComponent(device)}/packages/${encodeURIComponent(name)}/${kind}`); }
  modsPackage(device, name) { return this.getJson(`mods/tablets/${encodeURIComponent(device)}/packages/${encodeURIComponent(name)}`); }
  modsPlan(device, verb, name) { return this.getJson(`mods/tablets/${encodeURIComponent(device)}/${verb}/${encodeURIComponent(name)}`); }
  // what installing several names does (Vellum's packages and Home cloud items), and the triple-tap answer
  modsSelection(device, names) { return this.modsSend("POST", `/tablets/${encodeURIComponent(device)}/selection`, { names }); }
  modsStar(name, starred) { return this.modsSend("PUT", `/stars/${encodeURIComponent(name)}`, { starred }); }
  modsOffer(device, tripletap) { return this.modsSend("PUT", `/tablets/${encodeURIComponent(device)}/offer`, { tripletap }); }
  modsQueue(device, verb, names, seconds) { return this.modsSend("PUT", `/tablets/${encodeURIComponent(device)}/queue?confirmed=${encodeURIComponent(verb)}`, { verb, names, seconds }); }
  modsUnqueue(device) { return this.modsSend("DELETE", `/tablets/${encodeURIComponent(device)}/queue`); }
  modsRun(device, verb, name) { return tabletWork(this.modsSend("POST", `/tablets/${encodeURIComponent(device)}/${verb}/${encodeURIComponent(name)}?confirmed=${encodeURIComponent(verb)}`)); }
  paprika() { return this.getJson("paprika"); }
  paprikaConnect(email, password) { return this.send("POST", "paprika/connect", { email, password }); }
  paprikaDisconnect() { return this.send("DELETE", "paprika"); }
  paprikaSettings(patch) { return this.send("PUT", "paprika/settings", patch); }
  paprikaCheck() { return this.send("POST", "paprika/check"); }
  paprikaToken() {
    return fetch(`${constants.ROOT_URL}/paprika/token`, { method: "POST", headers: this.header() })
      .then(async (r) => { await handleError(r); return r.json(); });
  }
  searchText(q) { return this.getJson(`search?q=${encodeURIComponent(q)}`); }
  startOAuth(provider, body) {
    return fetch(`${constants.ROOT_URL}/integrations/oauth/${provider}/start`, { method: "POST", headers: this.header(), body: JSON.stringify(body) })
      .then(async (r) => { await handleError(r); return r.json(); });
  }
  deleteTemplate(name) { return this.send("DELETE", `templates/${encodeURIComponent(name)}`); }
  uploadTemplates(files) {
    const formData = new FormData();
    files.forEach((f) => formData.append("file", f));
    return fetch(`${constants.ROOT_URL}/templates`, { method: "POST", body: formData }).then(async (r) => {
      const body = await r.json().catch(() => ({}));
      if (!r.ok) throw new Error(body.error || r.statusText);
      return body;
    });
  }
  listFonts() { return this.getJson("fonts"); }
  deleteFont(file) { return this.send("DELETE", `fonts/${encodeURIComponent(file)}`); }
  uploadFonts(files) {
    const formData = new FormData();
    files.forEach((f) => formData.append("file", f));
    return fetch(`${constants.ROOT_URL}/fonts`, { method: "POST", body: formData }).then(async (r) => {
      const body = await r.json().catch(() => ({}));
      if (!r.ok) throw new Error(body.error || r.statusText);
      return body;
    });
  }
  download(id, exportType) {
    let url = `${constants.ROOT_URL}/documents/${id}`;
    if (exportType) url += `?type=${exportType}`;
    return fetch(url, {
      method: "GET",
    }).then((r) => {
      handleError(r);
      return r.blob();
    });
  }

  createFolder(data) {
    return fetch(`${constants.ROOT_URL}/folders`, {
      method: "POST",
      headers: this.header(),
      body: JSON.stringify(data),
    }).then((r) => {
      handleError(r);
      return r.json();
    });
  }
  updateuser(usr) {
    return fetch(`${constants.ROOT_URL}/users`, {
      method: "PUT",
      headers: this.header(),
      body: JSON.stringify(usr),
    }).then((r) => handleError(r));
  }
  createuser(usr) {
    return fetch(`${constants.ROOT_URL}/users`, {
      method: "POST",
      headers: this.header(),
      body: JSON.stringify(usr),
    }).then((r) => handleError(r));
  }
  deleteuser(userid) {
    return fetch(`${constants.ROOT_URL}/users/${userid}`, {
      method: "DELETE",
      headers: this.header(),
    }).then((r) => handleError(r));
  }

  listintegration() {
    return fetch(`${constants.ROOT_URL}/integrations`, {
      method: "GET",
      headers: this.header(),
    }).then((r) => {
      handleError(r);
      return r.json();
    });
  }
  updateintegration(integration) {
    return fetch(`${constants.ROOT_URL}/integrations/${integration.id}`, {
      method: "PUT",
      headers: this.header(),
      body: JSON.stringify(integration),
    }).then((r) => handleError(r));
  }
  createintegration(integration) {
    return fetch(`${constants.ROOT_URL}/integrations`, {
      method: "POST",
      headers: this.header(),
      body: JSON.stringify(integration),
    }).then((r) => handleError(r));
  }
  deleteintegration(integrationid) {
    return fetch(`${constants.ROOT_URL}/integrations/${integrationid}`, {
      method: "DELETE",
      headers: this.header(),
    }).then((r) => handleError(r));
  }
}

function removeUser(){
  localStorage.removeItem("currentUser");
  // left by versions that kept the token in the page
  localStorage.removeItem("authToken");
}
function handleError(r) {
  if (!r.ok) {
    if (r.status === 401) {
      // the session ended: back to the sign-in page. A request that was still under way when the user
      // signed out must not reload that page again and wipe what is being typed.
      if (localStorage.getItem("currentUser")) {
        removeUser();
        window.location.reload();
      }
      return
    }
    if (r.headers.get("Content-Type").startsWith("application/json")) {
      return r.json().then(d => {throw new Error(d.error)});
    }
    if (r.status === 400) {
      return r.text().then(text => {throw new Error(text)})
    }
    return Promise.reject(r.status)
  }
}

const apiServices = new ApiServices()
export default apiServices
