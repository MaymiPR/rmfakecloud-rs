// Obsidian: one page. On top how the sync is doing, the rmObsidian patches on each linked tablet and Pause
// everything; then what needs you, then the folders that sync, shown open; everything else is four groups that open
// one at a time, as a tablet's Tools has them: reMarkable, Obsidian Vault, File management and Advanced. The menu
// entries reach a tablet through the rmObsidian patches row only. Every change but Import files is written to the plugin's settings file in the vault, so the plugin and this
// page agree. The old addresses of its sub-pages open it too, the Advanced one with Advanced open.
import { useCallback, useEffect, useMemo, useState } from "react";
import { useHistory, useParams } from "react-router-dom";
import apiService from "../../services/api.service";
import Icon from "../../ui/Icon";
import { Action } from "../../ui/action";
import { Dialog } from "../../ui/Dialog";
import { toast, reason } from "../../ui/toast";
import { ago } from "../../ui/time";
import { useLiveReload } from "../../ui/live";
import useWhileVisible from "../../ui/useWhileVisible";
import { copy } from "../../ui/clientFiles";
import { Button, Empty, Field, Folds, Group, LinkButton, Loading, Notice, PageHead, Row, Select, Status, Switch } from "../../ui/kit";
import { obsidianState } from "./integrationStates";
import { Back, NoTablet, Section, TabletPiece } from "./parts";

const CONFLICT_MODES = {
  ask: "Always ask me",
  join: "Join, ask about the rest",
  remarkable: "Join, the reMarkable wins",
  obsidian: "Join, the vault wins",
};
const COPY_DELETED = { keep: "Keep the original, stop syncing", restore: "Restore the copy", delete: "Delete the original too" };
// what happens to a note that is removed: the two ways, as the plugin names them
const REMOVALS = { trash: "To Trash", permanent: "Delete for good" };
const TEXT_SIZES = { small: "Small", medium: "Medium", large: "Large" };
const ROOT_NAME = "Root";
const nameOf = (note) => note.split("/").pop().replace(/\.md$/, "");
const when = (seconds) => ago(new Date(seconds * 1000).toISOString());
// the rule for a note changed in both places, and how things are removed, in a word each
const CONFLICT_WORDS = { ask: "Ask", join: "Join", remarkable: "reMarkable wins", obsidian: "Vault wins" };
const options = (all) => Object.entries(all).map(([value, label]) => ({ value, label }));

// One note changed in both places: the two versions side by side, the lines that differ marked, and the three ways
// to settle it.
function Compare({ conflict, onClose, onSettle }) {
  const [data, setData] = useState(null);
  useEffect(() => {
    apiService.obsidianConflict(conflict.id).then(setData).catch((e) => { toast.error(reason(e)); onClose(); });
  }, [conflict.id, onClose]);
  const side = (text, other) => {
    const others = new Set(other.split("\n"));
    return text.split("\n").map((l, i) => <div key={i} className={others.has(l) ? "" : "diff"}>{l || " "}</div>);
  };
  const settle = (choice, label, done) => (
    <Action label={label} variant={choice === "both" ? "primary" : undefined} confirm={false} spec={{
      title: label, go: label, steps: ["Settling"], failed: (e) => reason(e),
      run: async () => { await onSettle(choice); onClose(); return { done }; },
    }} />
  );
  return (
    <Dialog title={`${nameOf(conflict.note)} changed in both places`} onClose={onClose}
      footer={<>{settle("remarkable", "Keep the reMarkable's", "Kept the reMarkable's")}{settle("obsidian", "Keep the vault's", "Kept the vault's")}{settle("both", "Keep both", "Kept both")}</>}>
      <p className="sheet-text">The note holds the reMarkable's version for now. Keep both puts every line of either version in it, once, in order.</p>
      {!data ? <Loading rows={2} label="Loading both versions" /> : (
        <div className="ob-compare">
          <div><h3>On the reMarkable</h3><pre>{side(data.remarkable, data.obsidian)}</pre></div>
          <div><h3>In the vault</h3><pre>{side(data.obsidian, data.remarkable)}</pre></div>
        </div>
      )}
    </Dialog>
  );
}

// A list in a dialog: each item a row, with its own action when it has one.
function ListDialog({ title, text, items, extra, onClose }) {
  return (
    <Dialog title={title} onClose={onClose} footer={<>{extra}<Button variant="primary" onClick={onClose}>Close</Button></>}>
      {text && <p className="sheet-text">{text}</p>}
      {items.length === 0 ? <p className="muted">Nothing here.</p> : (
        <Group className="cn-dialog-list">
          {items.map((it) => <Row key={it.key} keep title={it.title} sub={it.detail}>{it.action}</Row>)}
        </Group>
      )}
    </Dialog>
  );
}

const parentOf = (p) => (p === "" ? null : p.includes("/") ? p.slice(0, p.lastIndexOf("/")) : null);

// The plugin's rule: a folder's own choice, else the nearest parent's, else off. The top level is a choice of its
// own and no folder's parent.
function isOn(explicit, path) {
  for (let p = path; ; p = parentOf(p)) {
    if (p !== null && explicit[p] !== undefined) return explicit[p];
    if (p === null || p === "" || !p.includes("/")) return p !== null && explicit[p] !== undefined ? explicit[p] : false;
  }
}

// "Projects, Reading and 2 more": the top of each branch that is on.
function summary(explicit, folders) {
  const tops = ["", ...folders].filter((p) => {
    if (!isOn(explicit, p)) return false;
    const up = parentOf(p);
    return up === null || up === "" || !isOn(explicit, up);
  });
  if (tops.length === 0) return "Nothing chosen yet";
  const names = tops.map((p) => (p === "" ? ROOT_NAME : p));
  return names.length > 3 ? `${names.slice(0, 3).join(", ")} and ${names.length - 3} more` : names.join(", ");
}

function buildTree(folders) {
  const byPath = new Map();
  const top = [];
  for (const path of [...folders].sort((a, b) => a.localeCompare(b, undefined, { sensitivity: "base" }))) {
    const node = { path, name: path.split("/").pop(), children: [] };
    byPath.set(path, node);
    const above = byPath.get(parentOf(path));
    if (above) above.children.push(node);
    else top.push(node);
  }
  return top;
}

// The folder tree for one direction. Nothing is saved until Save, since switching a folder off removes its copies.
function FolderDialog({ heading, explain, rootHint, emptyHint, folders, current, onSave, onClose }) {
  const [draft, setDraft] = useState({ ...current });
  const [filter, setFilter] = useState("");
  const [expanded, setExpanded] = useState(() => {
    const open = new Set();
    for (const p of Object.keys(current)) for (let at = parentOf(p); at; at = parentOf(at)) open.add(at);
    return open;
  });
  const tree = useMemo(() => buildTree(folders), [folders]);
  const f = filter.trim().toLowerCase();
  const matches = (n) => !f || n.path.toLowerCase().includes(f) || n.children.some(matches);
  const toggle = (path) => setExpanded((e) => { const n = new Set(e); if (n.has(path)) n.delete(path); else n.add(path); return n; });
  const row = (n, depth, hint) => {
    const own = draft[n.path] !== undefined;
    const on = isOn(draft, n.path);
    const open = !!f || expanded.has(n.path);
    const following = !own && n.path !== "" && parentOf(n.path) !== null;
    return (
      <div key={n.path || "/"} className={`ob-tree-row${on ? " is-on" : ""}${following ? " is-following" : ""}`} style={{ "--depth": depth }}>
        {n.children.length > 0
          ? <button type="button" className="btn quiet icon ob-arrow" aria-label={`${open ? "Close" : "Open"} ${n.name}`} onClick={() => toggle(n.path)}><Icon name={open ? "down" : "right"} /></button>
          : <span className="ob-arrow" aria-hidden="true" />}
        <label>
          <input type="checkbox" checked={on} onChange={(e) => setDraft({ ...draft, [n.path]: e.target.checked })} />
          <Icon name="folder" />
          <span className="ob-tree-name">{n.name}{hint && <small>{hint}</small>}</span>
        </label>
        {own && n.path !== "" && parentOf(n.path) !== null && (
          <button type="button" className="btn quiet small" onClick={() => { const d = { ...draft }; delete d[n.path]; setDraft(d); }}>Follow {parentOf(n.path).split("/").pop()}</button>
        )}
      </div>
    );
  };
  const draw = (n, depth) => [row(n, depth, null), ...((f || expanded.has(n.path)) ? n.children.filter(matches).flatMap((c) => draw(c, depth + 1)) : [])];
  const shown = tree.filter(matches);
  const onCount = folders.filter((p) => isOn(draft, p)).length;
  return (
    <Dialog title={heading} onClose={onClose} onSubmit={() => onSave(draft)} footer={<>
      <span className="ob-count">{onCount} of {folders.length} folders on{isOn(draft, "") ? `, plus ${ROOT_NAME}` : ""}</span>
      <Button onClick={onClose}>Cancel</Button>
      <Button type="submit" variant="primary">Save</Button>
    </>}>
      <p className="sheet-text">{explain}</p>
      <input type="search" className="ob-search" placeholder="Filter folders" value={filter} onChange={(e) => setFilter(e.target.value)} aria-label="Filter folders" />
      <div className="ob-tree" role="group" aria-label={heading}>
        {row({ path: "", name: ROOT_NAME, children: [] }, 0, rootHint)}
        {shown.flatMap((n) => draw(n, 0))}
        {folders.length === 0 && <p className="muted">{emptyHint}</p>}
        {folders.length > 0 && shown.length === 0 && f && <p className="muted">No folder matches.</p>}
      </div>
    </Dialog>
  );
}


// Switching removals to Delete for good: the one change of a rule that asks, with the tick the plugin asks for. What
// it does to handwriting comes first when handwriting is not kept.
function DeleteForGood({ keepInk, onClose, onAgree }) {
  const [ticked, setTicked] = useState(false);
  return (
    <Dialog title="Delete for good?" onClose={onClose} onSubmit={() => (ticked ? onAgree() : undefined)}
      footer={<><Button onClick={onClose} data-autofocus="">Cancel</Button><Button type="submit" variant="danger" solid disabled={!ticked}>Delete for good</Button></>}>
      <p className="sheet-text">{keepInk ? "" : "A removed note's notebook, with your handwriting, is deleted too. "}Anything removed is deleted at once, on the reMarkable and in the vault, with no trash and no way back. Large removals still wait for your OK.</p>
      <label className="k-require">
        <input type="checkbox" className="k-check" checked={ticked} onChange={(e) => setTicked(e.target.checked)} />
        <span>I understand that removed notes and documents cannot be restored.</span>
      </label>
    </Dialog>
  );
}

function HeartbeatDialog({ value, onClose, onSave }) {
  const [url, setUrl] = useState(value || "");
  return (
    <Dialog title="Heartbeat" onClose={onClose} onSubmit={() => onSave(url.trim())}
      footer={<><Button onClick={onClose}>Cancel</Button><Button type="submit" variant="primary">Save</Button></>}>
      <Field label="Address called after every good sync" type="url" name="heartbeat" value={url} onChange={(e) => setUrl(e.target.value)} placeholder="https://status.example.com/api/push/CHANGE_ME" spellCheck="false" autoComplete="off" autoFocus />
    </Dialog>
  );
}

const FOLDERS = {
  send: { heading: "Send to the reMarkable", explain: "Notes in the chosen vault folders arrive on the reMarkable as documents, in its folder named Obsidian. A subfolder follows its parent until you choose for it.", rootHint: "Notes that are in no folder", emptyHint: "No vault folder holds a note yet. A folder shows here once it holds a note: LiveSync syncs notes, not empty folders." },
  import: { heading: "Bring into the vault", explain: "Notebooks in the chosen reMarkable folders become notes in the vault's folder named reMarkable. Switching a folder off moves its notes to the vault's trash.", rootHint: "Notebooks that are in no folder", emptyHint: "The reMarkable has no folders yet." },
};

export default function Obsidian() {
  const history = useHistory();
  const { page } = useParams();
  const [shown, setShown] = useState(page === "vault" ? "ob-advanced" : null);
  const [o, setO] = useState(null);
  const [failed, setFailed] = useState("");
  const [links, setLinks] = useState(null);
  const [dialog, setDialog] = useState(null);
  const load = useCallback(() => {
    apiService.obsidian()
      // during a sync the server sends only the status: the settings shown stay as they were
      .then((next) => {
        setFailed("");
        setO((prev) => (next.connected && !next.settings && prev?.settings
          ? { ...next, settings: prev.settings, folders: prev.folders, status: next.status || prev.status }
          : next));
      })
      .catch((e) => setFailed(reason(e)));
  }, []);
  useWhileVisible(load, 4000);
  // documents and folders made on the reMarkable show up as soon as the server has seen them
  useLiveReload(load);
  const loadLinks = useCallback(() => {
    apiService.listTabletLinks().then((r) => setLinks(r.links.filter((l) => l.linked && !l.unpaired))).catch(() => setLinks([]));
  }, []);
  useWhileVisible(loadLinks, 30000);
  const close = useCallback(() => setDialog(null), []);

  const head = <><Back /><PageHead title="Obsidian" /></>;
  if (failed && !o) return <div className="page narrow">{head}<Notice kind="bad"><b>Could not load Obsidian.</b> {failed}</Notice></div>;
  if (!o) return <div className="page narrow">{head}<Loading rows={3} label="Loading Obsidian" /></div>;
  if (!o.connected) {
    return (
      <div className="page narrow">
        <Back />
        <Group>
          <Empty icon="rmobsidian" title="No vault connected" action={<LinkButton to="/connections/add/obsidian" variant="primary">Connect Obsidian</LinkButton>} />
        </Group>
      </div>
    );
  }
  const s = o.settings;
  const st = o.status && o.status.version ? o.status : null;
  const state = obsidianState(o);
  const act = (a) => apiService.obsidianAction(a).then((r) => { load(); return r; });
  const change = (patch) => apiService.obsidianSettings(patch).then(load).catch((e) => { toast.error(reason(e)); load(); });
  const explicitOf = (kind) => Object.fromEntries((o.folders?.[kind] || []).filter((r) => r.own).map((r) => [r.path, r.on]));
  const foldersOf = (kind) => (o.folders?.[kind] || []).map((r) => r.path).filter((p) => p !== "");
  const saveFolders = async (kind, draft) => {
    const before = explicitOf(kind);
    const changed = [...new Set([...Object.keys(before), ...Object.keys(draft)])].filter((p) => before[p] !== draft[p]);
    setDialog(null);
    try {
      for (const p of changed) await apiService.obsidianFolder(kind, p, draft[p] === undefined ? null : draft[p]);
      if (changed.length) toast.success("Saved: it syncs within a few seconds");
    } catch (e) {
      toast.error(reason(e));
    }
    load();
  };

  const counts = st?.counts || {};
  const line = st?.time ? (o.busy ? "Syncing now" : `Synced ${ago(st.time)}`) : "The first sync starts within a few seconds";
  const sub = st ? [`${counts.notes || 0} ${counts.notes === 1 ? "note" : "notes"}`, `${counts.notebooks || 0} ${counts.notebooks === 1 ? "notebook" : "notebooks"}`, ...(counts.asNotebook > 0 ? [`${counts.asNotebook} open as a notebook`] : [])].join(" · ") : "";
  const word = o.busy ? ["busy", "Syncing"] : state.mood === "ok" ? ["ok", "Connected"] : state.mood === "paused" ? ["", "Paused"] : state.mood === "warn" ? (o.error || (st && !st.ok) ? ["bad", "Failed"] : ["warn", "Needs you"]) : ["busy", "Starting"];
  const conflicts = st?.conflicts || [];
  const waiting = st?.waiting;
  const vaultTrash = st ? st.trash.filter((t) => t.where === "vault") : [];
  const notSynced = st?.notSynced || [];
  const permanent = s && s.deletions.removal === "permanent" && s.deletions.agreed;
  // off unless asked for: a removed note's notebook then follows Removals like the note
  const keepInk = !!st?.keepHandwriting;
  const linked = links || [];
  const log = [...(st?.log || [])].reverse();

  const lists = {
    log: { title: "Recent activity", items: log.map((l, i) => ({ key: `${i} ${l}`, title: l })), extra: log.length > 0 && <Button onClick={() => copy(log.join("\n"))}>Copy all</Button> },
    waiting: waiting && {
      title: `${waiting.count} removals wait for your OK`, text: "If you did not delete or move these, leave it: the list clears when they are back.",
      items: [...waiting.items, ...(waiting.count > waiting.items.length ? [`and ${waiting.count - waiting.items.length} more`] : [])].map((t) => ({ key: t, title: t })),
    },
    trash: st && {
      title: "Trash", text: `Removed from the vault and kept ${st.trashDays} days. Documents removed from the reMarkable are in the reMarkable's own trash.`,
      items: st.trash.map((t) => t.where === "vault"
        ? { key: t.id, title: t.from, detail: `In the vault, removed ${when(t.at)}`, action: <Action label="Restore" small confirm={false} spec={{ title: "Restore", go: "Restore", steps: ["Restoring"], failed: (e) => reason(e), run: async () => { await act({ type: "restore", id: t.id }); return { done: "Restored" }; } }} /> }
        : { key: t.id || t.path, title: t.from, detail: "On the reMarkable, in its trash. Move it out there to restore it." }),
    },
    notSynced: st && {
      title: "No longer synced",
      items: notSynced.map((n) => ({
        key: n.target, title: n.name,
        detail: n.archived ? "Its document is in Archive. The note is kept." : n.kind === "note" ? "Its document was deleted on the reMarkable. The note is kept." : "Its notes were deleted in the vault. The notebook is kept.",
        action: <Action label="Sync again" small confirm={false} spec={{ title: "Sync again", go: "Sync again", steps: ["Sending a new copy"], failed: (e) => reason(e), run: async () => { await act({ type: "resume", kind: n.kind, target: n.target }); return { done: "It syncs again" }; } }} />,
      })),
    },
  };

  const notebooksOn = s ? [s.notebooks.writeBack, s.notebooks.pageImages, !!s.display?.remarkableNumbers].filter(Boolean).length : 0;
  const trashCount = st?.trash?.length || 0;
  const sw = (label, checked, onChange) => <Row title={label} keep><Switch label={label} checked={checked} onChange={onChange} /></Row>;
  const select = (label, value, all, onChange) => <Row title={label}><Select name={label} label={label} value={value} options={options(all)} onChange={onChange} /></Row>;

  return (
    <div className="page narrow">
      {head}
      {(o.error || (st && !st.ok)) && <Notice kind="bad"><b>The last sync failed.</b> {o.error || "It is tried again in a few seconds."}</Notice>}
      <Group className="ob-now">
        <Row icon="rmobsidian" title="Sync" sub={[line, sub].filter(Boolean).join(" · ")} meta={<Status mood={word[0]}>{word[1]}</Status>}>
          <Action label="Sync now" small confirm={false} spec={{
            title: "Sync now", go: "Sync now", steps: ["Syncing"], toast: false, failed: (e) => reason(e),
            run: async () => { await act({ type: "sync" }); return { done: "Syncing now" }; },
          }} />
        </Row>
        {/* the rmObsidian patches: one row per linked tablet, its own block so it moves as one */}
        {links && linked.length === 0 && <NoTablet title="rmObsidian patches" />}
        {linked.map((l) => <TabletPiece key={l.device} l={l} count={linked.length} field="obsidian" client="rmobsidian" title="rmObsidian patches" onDone={() => { load(); loadLinks(); }} />)}
        {s && sw("Pause everything", s.paused, (v) => change({ paused: v }))}
      </Group>

      {(conflicts.length > 0 || waiting) && <>
        <Section>Needs you</Section>
        <Group className="ob-needs">
          {conflicts.map((c) => (
            <Row key={c.id} icon="alert" title={nameOf(c.note)} sub={`Changed in both places, ${when(c.at)}`}>
              <Button small variant="primary" onClick={() => setDialog({ compare: c })}>Compare</Button>
            </Row>
          ))}
          {waiting && (
            <Row icon="trash" title={`${waiting.count} removals`} sub="Wait for your OK">
              <Button small onClick={() => setDialog({ list: "waiting" })}>Look</Button>
              <Action label="Allow" variant="danger" small spec={{
                title: `Allow ${waiting.count} removals?`, go: "Allow these removals", danger: true, steps: ["Allowing"], failed: (e) => reason(e),
                does: "Many notes left at once, which can mean a fault, such as the reMarkable being signed out. They are removed at the next sync, into the trash unless removing deletes for good.",
                tablet: "Nothing restarts. The documents leave the tablet at its next sync.",
                run: async () => { await act({ type: "allow", target: waiting.id }); return { done: "Allowed: they go at the next sync" }; },
              }} />
            </Row>
          )}
        </Group>
      </>}

      {s && <>
        <Section>Folders</Section>
        <Group className="ob-folders">
          {["send", "import"].map((kind) => (
            <Row key={kind} icon={kind === "send" ? "tablet" : "vault"} title={FOLDERS[kind].heading} sub={summary(explicitOf(kind), foldersOf(kind))}>
              <Button small onClick={() => setDialog({ folders: kind })}>Choose folders</Button>
            </Row>
          ))}
          <Row icon="folder" title="Vault under Import files" keep>
            <Switch label="Vault under Import files" checked={!!o.importFiles}
              onChange={(v) => apiService.obsidianImportFiles(v).then(() => { toast.success(v ? "The vault shows under Import files once the reMarkable wakes" : "The vault leaves Import files once the reMarkable wakes"); load(); }).catch((e) => toast.error(reason(e)))} />
          </Row>
        </Group>

        <Section>Settings</Section>
        <Folds open={shown} onOpen={setShown} items={[
          { id: "ob-notes", icon: "tablet", title: "reMarkable", word: TEXT_SIZES[s.pdf.textSize] || s.pdf.textSize, children: (<>
            {select("Text size", s.pdf.textSize, TEXT_SIZES, (v) => change({ pdf: { textSize: v } }))}
            {sw("Bring handwriting back", s.ink.bringBack, (v) => change({ ink: { bringBack: v } }))}
          </>) },
          { id: "ob-notebooks", icon: "vault", title: "Obsidian Vault", word: `${notebooksOn} on`, children: (<>
            {sw("Vault edits change the reMarkable", s.notebooks.writeBack, (v) => change({ notebooks: { writeBack: v } }))}
            {sw("Page images for typed pages", s.notebooks.pageImages, (v) => change({ notebooks: { pageImages: v } }))}
            {sw("reMarkable list numbers", !!s.display?.remarkableNumbers, (v) => change({ display: { remarkableNumbers: v } }))}
          </>) },
          { id: "ob-rules", icon: "archive", title: "File management", word: `${CONFLICT_WORDS[s.conflicts.mode] || s.conflicts.mode} · ${permanent ? "Delete" : "Trash"}`, children: (<>
            {select("Changed in both places", s.conflicts.mode, CONFLICT_MODES, (v) => change({ conflicts: { mode: v } }))}
            {select("Synced copy deleted", s.deletions.copyDeleted, COPY_DELETED, (v) => change({ deletions: { copyDeleted: v } }))}
            {/* a choice, not a button: only Delete for good asks, since only it can not be undone */}
            {select("When a note is removed", permanent ? "permanent" : "trash", REMOVALS, (v) => {
              if (v === "permanent") { if (!permanent) setDialog({ forGood: true }); }
              else if (permanent) change({ deletions: { removal: "trash", agreed: false } });
            })}
            <Row title="Keep handwriting">
              <Switch label="Keep handwriting" checked={keepInk}
                onChange={(v) => act({ type: "keepHandwriting", target: v ? "on" : "off" }).then(() => toast.success(v ? "A removed note's notebook moves to Archive" : "A removed note's notebook follows Removals")).catch((e) => toast.error(reason(e)))} />
            </Row>
            <Row title="No longer synced" meta={<Status>{String(notSynced.length)}</Status>}>
              {notSynced.length > 0 && <Button small onClick={() => setDialog({ list: "notSynced" })}>Show</Button>}
            </Row>
            <Row title="Trash" meta={<Status>{String(trashCount)}</Status>}>
              {trashCount > 0 && <Button small onClick={() => setDialog({ list: "trash" })}>Show</Button>}
              {vaultTrash.length > 0 && (
                <Action label="Empty" variant="danger" small spec={{
                  title: "Empty the trash?", go: "Empty", danger: true, steps: ["Emptying"], failed: (e) => reason(e),
                  does: `The ${vaultTrash.length === 1 ? "item" : `${vaultTrash.length} items`} in the vault's trash are deleted forever.`,
                  requires: "I understand that they cannot be restored.",
                  tablet: "Nothing restarts. Nothing on the tablet changes.",
                  run: async () => { await act({ type: "emptyTrash" }); return { done: "The trash is emptied" }; },
                }} />
              )}
            </Row>
          </>) },
          { id: "ob-advanced", icon: "gear", title: "Advanced", word: o.vault.encrypted ? "Encrypted" : null, children: (<>
            <Row title="Database" sub={`${o.vault.database} at ${o.vault.address}${o.vault.hiddenPaths ? ", file names hidden" : ""}`} meta={o.vault.encrypted ? <Status mood="ok">Encrypted</Status> : null} />
            <Row title="Heartbeat" sub={o.heartbeat || undefined} meta={o.heartbeat ? null : <Status>None</Status>}>
              <Button small variant="quiet" onClick={() => setDialog({ heartbeat: true })}>{o.heartbeat ? "Change" : "Set"}</Button>
            </Row>
            <Row title="Recent activity">
              <Button small variant="quiet" onClick={() => setDialog({ list: "log" })}>Show</Button>
            </Row>
            <Row title="Vault">
              <Action label="Disconnect" variant="danger" small spec={{
                title: "Disconnect the vault?", go: "Disconnect", danger: true, steps: ["Disconnecting"], failed: (e) => reason(e),
                does: "Nothing more syncs. Notes and notebooks stay where they are, in the vault and on the reMarkable.",
                tablet: "Nothing restarts. The vault leaves Import files once the tablet wakes.",
                run: async () => {
                  await apiService.obsidianDisconnect();
                  window.dispatchEvent(new CustomEvent("rmfakecloud:changed", { detail: { kind: "obsidian.disconnected" } }));
                  history.push("/connections");
                  return { done: "Disconnected" };
                },
              }} />
            </Row>
          </>) },
        ]} />
      </>}

      {dialog?.folders && (
        <FolderDialog {...FOLDERS[dialog.folders]} folders={foldersOf(dialog.folders)} current={explicitOf(dialog.folders)} onClose={close} onSave={(d) => saveFolders(dialog.folders, d)} />
      )}
      {dialog?.compare && <Compare conflict={dialog.compare} onClose={close} onSettle={(choice) => act({ type: "settle", id: dialog.compare.id, choice })} />}
      {dialog?.list && lists[dialog.list] && <ListDialog {...lists[dialog.list]} onClose={close} />}
      {dialog?.forGood && (
        <DeleteForGood keepInk={keepInk} onClose={close}
          onAgree={() => { setDialog(null); apiService.obsidianSettings({ deletions: { removal: "permanent", agreed: true } }).then(() => { toast.success("Removals delete for good"); load(); }).catch((e) => { toast.error(reason(e)); load(); }); }} />
      )}
      {dialog?.heartbeat && (
        <HeartbeatDialog value={o.heartbeat} onClose={close}
          onSave={(url) => { setDialog(null); apiService.obsidianHeartbeat(url).then(() => { toast.success(url ? "Saved: it is called after the next good sync" : "No address is called"); load(); }).catch((e) => toast.error(reason(e))); }} />
      )}
    </div>
  );
}
