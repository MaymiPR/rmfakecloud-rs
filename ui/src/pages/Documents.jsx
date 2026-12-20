import { Suspense, lazy, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Link, useHistory, useLocation, useParams } from "react-router-dom";
import apiService from "../services/api.service";
import Tip from "../ui/Tip";
import Icon from "../ui/Icon";
import Menu from "../ui/Menu";
import { Action } from "../ui/action";
import { toast, reason } from "../ui/toast";
import { useLiveReload } from "../ui/live";
import { ago, fullDate, size } from "../ui/time";
// the reader brings pdf.js, the largest part of the web ui: it loads when a document is first opened
const Reader = lazy(() => import("./documents/Reader"));
import HeldLibrary from "./documents/HeldLibrary";
import { DownloadDialog, MoveDialog, NameDialog, ShareDialog } from "./documents/dialogs";
import { guardTouch, pressRow } from "./documents/drag";
import { Button, Empty, ErrorBox, Group, Label, LinkButton, Loading, Progress, Row, Select, SelectionBar } from "../ui/kit";
import "./documents/documents.css";

const ACCEPT = ".pdf,.epub,.zip,.rmdoc";
const iconOf = (e) => (e.isFolder ? "folder" : e.type === "notebook" ? "notebook" : e.type === "epub" ? "book" : "doc");
const kindOf = (e) => (e.isFolder ? "Folder" : e.type === "notebook" ? "Notebook" : (e.type || "document").toUpperCase());

// id -> { entry, parent } for the whole tree
function indexTree(entries, parent, into) {
  for (const e of entries || []) {
    into.set(e.id, { entry: e, parent });
    if (e.isFolder) indexTree(e.children, e, into);
  }
  return into;
}

const everything = (entries) => (entries || []).flatMap((e) => [e, ...everything(e.children)]);
// a folder's size is what is in it, at any depth
const sizeOf = (e) => (e.isFolder ? (e.children || []).reduce((n, c) => n + sizeOf(c), 0) : e.size || 0);
// the files in a folder, at any depth
const filesIn = (e) => (e.children || []).reduce((n, c) => n + (c.isFolder ? filesIn(c) : 1), 0);
// a folder's count of files, "Empty" without any; a document has none of its own
const filesText = (e) => {
  if (!e.isFolder) return "";
  const n = filesIn(e);
  return n === 0 ? "Empty" : `${n} ${n === 1 ? "file" : "files"}`;
};

// the orders the list can take, as the old column headers did: names from A, the newest change first, the largest
// first, the folder with the most files first; Reverse the order turns any of them round
const ORDERS = [{ value: "name", label: "Name" }, { value: "modified", label: "Changed" }, { value: "size", label: "Size" }, { value: "files", label: "Files" }];
const sorters = {
  name: (a, b) => a.name.localeCompare(b.name, undefined, { numeric: true }),
  files: (a, b) => (a.isFolder ? filesIn(a) : 0) - (b.isFolder ? filesIn(b) : 0),
  size: (a, b) => sizeOf(a) - sizeOf(b),
  modified: (a, b) => new Date(a.lastModified || 0) - new Date(b.lastModified || 0),
};

function saveBlob(blob, filename) {
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = url;
  a.download = filename;
  document.body.appendChild(a);
  a.click();
  a.remove();
  setTimeout(() => URL.revokeObjectURL(url), 10000);
}

const formats = {
  pdf: { type: undefined, ext: "pdf" },
  rmdoc: { type: "rmdoc", ext: "rmdoc" },
};

// Downloads documents one after the other in the chosen format. Folders are left out.
async function downloadAll(items, format) {
  const { type, ext } = formats[format];
  const docs = items.filter((i) => !i.isFolder);
  if (docs.length < items.length) toast.info("Folders are not downloaded, only documents.");
  for (const d of docs) {
    try {
      saveBlob(await apiService.download(d.id, type), `${d.name}.${ext}`);
      // browsers drop downloads that start in the same instant
      if (docs.length > 1) await new Promise((r) => setTimeout(r, 400));
    } catch (e) {
      toast.error(`Could not download "${d.name}": ${reason(e)}`);
    }
  }
}

// Uploads what is new and returns the files already in the cloud, with the id of the one there, to be asked about
// once at the end
async function uploadAll(files, folderId) {
  const allowed = files.filter((f) => /\.(pdf|epub|zip|rmdoc)$/i.test(f.name));
  if (allowed.length < files.length) toast.error("Only PDF, EPUB and reMarkable files can be uploaded.");
  let done = 0;
  const there = [];
  for (const f of allowed) {
    try {
      await apiService.upload(folderId, [f]);
      done++;
    } catch (e) {
      if (e.status === 409 && e.docId) there.push({ file: f, docId: e.docId });
      else toast.error(`Could not upload "${f.name}": ${reason(e)}`);
    }
  }
  return { done, there };
}

// Runs `action` on each item in turn, with the bar counting them. Throws when none went; else says which did not.
async function runEach(items, action, report, failedText) {
  const missed = [];
  for (let i = 0; i < items.length; i++) {
    report(0, (i / items.length) * 100);
    try {
      await action(items[i]);
    } catch (e) {
      missed.push(`"${items[i].name}": ${reason(e)}`);
    }
  }
  if (missed.length === items.length) throw new Error(missed[0]);
  return { ok: items.length - missed.length, sub: missed.length ? `${failedText} ${missed.join("; ")}` : undefined };
}

// Opens a pending action's dialog as soon as it is shown: the page's menus and bars start actions, not a button of
// the action's own
function Opens({ press }) {
  useEffect(() => { press(); }, []); // eslint-disable-line react-hooks/exhaustive-deps
  return null;
}

const named = (items, kind = "documents") => (items.length === 1 ? `"${items[0].name}"` : `${items.length} ${kind}`);

export default function Documents() {
  const { itemId } = useParams();
  const history = useHistory();
  const inTrash = useLocation().pathname.startsWith("/trash");
  const [tree, setTree] = useState(null);
  const [version, setVersion] = useState(0);
  const [failed, setFailed] = useState("");
  const [picked, setPicked] = useState([]);
  const [query, setQuery] = useState("");
  const [sort, setSort] = useState({ by: "name", down: false });
  const [dialog, setDialog] = useState(null);
  const [busy, setBusy] = useState("");
  // the action asked about now: its dialog, then its progress and result in one place under the path
  const [pending, setPending] = useState(null);
  const ask = (spec, confirm = true) => setPending({ spec, confirm, key: Date.now() });
  const [dragging, setDragging] = useState(false);
  const fileInput = useRef(null);
  const dragDepth = useRef(0);
  const [dropOn, setDropOn] = useState(null);
  // rows being moved by dragging: how many, and the folder under the pointer
  const [moving, setMoving] = useState(null);
  const table = useRef(null);
  useEffect(() => (table.current ? guardTouch(table.current) : undefined), [tree]);

  const load = useCallback(() => {
    apiService.listDocument()
      .then((t) => { setTree(t); setFailed(""); setVersion((v) => v + 1); })
      .catch((e) => setFailed(reason(e)));
  }, []);
  useEffect(load, [load]);
  // the tablet synced, or something changed in another tab: show it without a manual refresh
  useLiveReload(load);
  useEffect(() => { setPicked([]); setQuery(""); }, [itemId, inTrash]);
  // pages whose text holds what is searched for (typed text; handwriting when the server reads it)
  const [hits, setHits] = useState(null);
  useEffect(() => {
    const q = query.trim();
    if (inTrash || q.length < 2) { setHits(null); return undefined; }
    const t = setTimeout(() => apiService.searchText(q).then(setHits).catch(() => setHits(null)), 300);
    return () => clearTimeout(t);
  }, [query, inTrash, version]);
  const startPage = Number(new URLSearchParams(useLocation().search).get("page")) || 1;

  const index = useMemo(() => indexTree(tree?.Entries, null, new Map()), [tree]);
  const here = itemId ? index.get(itemId) : null;
  const folder = here && here.entry.isFolder ? here.entry : null;
  const folderId = folder ? folder.id : "root";

  // files dragged anywhere onto the page are uploaded into the folder that is open
  useEffect(() => {
    if (inTrash || (here && !here.entry.isFolder)) return;
    const hasFiles = (e) => Array.from(e.dataTransfer?.types || []).includes("Files");
    const enter = (e) => { if (hasFiles(e)) { dragDepth.current++; setDragging(true); e.preventDefault(); } };
    const over = (e) => { if (hasFiles(e)) e.preventDefault(); };
    const leave = () => { dragDepth.current = Math.max(0, dragDepth.current - 1); if (!dragDepth.current) setDragging(false); };
    const drop = (e) => {
      if (!hasFiles(e)) return;
      e.preventDefault();
      dragDepth.current = 0;
      setDragging(false);
      upload(Array.from(e.dataTransfer.files));
    };
    window.addEventListener("dragenter", enter);
    window.addEventListener("dragover", over);
    window.addEventListener("dragleave", leave);
    window.addEventListener("drop", drop);
    return () => {
      window.removeEventListener("dragenter", enter);
      window.removeEventListener("dragover", over);
      window.removeEventListener("dragleave", leave);
      window.removeEventListener("drop", drop);
    };
  });

  const upload = async (files, into = folderId, intoName) => {
    if (!files.length) return;
    setBusy(`Uploading ${files.length === 1 ? `"${files[0].name}"` : `${files.length} files`}${intoName ? ` to "${intoName}"` : ""}`);
    const { done, there } = await uploadAll(files, into);
    setBusy("");
    if (done) toast.success(`Uploaded ${done === 1 ? "1 document" : `${done} documents`}${intoName ? ` to "${intoName}"` : ""}`);
    load();
    if (there.length) {
      const what = there.length === 1 ? `"${there[0].file.name}"` : `${there.length} documents`;
      ask({
        title: `Replace ${what}?`,
        does: `${there.length === 1 ? "It is" : "They are"} already in the cloud. The new file is uploaded first; then the one in the cloud, with what was written on it since, goes to the trash, where it can be put back.`,
        tablet: "It gets the new file at its next sync. Nothing is lost: the old one waits in the trash.",
        danger: true, go: "Replace", steps: ["Uploading the new file", "Moving the old one to the trash"],
        run: async (report) => {
          const r = await runEach(there.map((t) => ({ ...t, name: t.file.name })), async (t) => {
            report(0);
            // the old one stays untouched until the new one is in
            await apiService.upload(into, [t.file], true).catch((e) => { throw new Error(`not uploaded, the one in the cloud is unchanged: ${reason(e)}`); });
            report(1);
            await apiService.moveDocument(t.docId, "trash").catch((e) => { throw new Error(`uploaded, but the old one did not go to the trash: ${reason(e)}`); });
          }, () => {}, "Not replaced:");
          load();
          return { done: `Replaced ${r.ok === 1 && there.length === 1 ? what : `${r.ok} documents`}`, sub: r.sub };
        },
        failed: (e) => `Not replaced ${e.message}`,
      });
    }
  };

  // runs `action` on each item and says what happened once
  const each = async (items, action, done, failedText) => {
    let ok = 0;
    for (const it of items) {
      try {
        await action(it);
        ok++;
      } catch (e) {
        toast.error(`${failedText} "${it.name}": ${reason(e)}`);
      }
    }
    if (ok) toast.success(typeof done === "function" ? done(ok) : ok === 1 && items.length === 1 ? `${done} "${items[0].name}"` : `${done} ${ok} items`);
    setPicked([]);
    setDialog(null);
    load();
    return ok;
  };

  // an action's run on each item: the list is read again and the choice cleared, then `after` (leave the reader)
  const settle = async (items, action, report, doneText, failedText, after) => {
    const r = await runEach(items, action, report, failedText);
    setPicked([]);
    load();
    if (after) after();
    return { done: r.ok === 1 && items.length === 1 ? `${doneText} "${items[0].name}"` : `${doneText} ${r.ok} items`, sub: r.sub };
  };
  const pendingAction = pending && (
    <div className="docs-act">
      <Action key={pending.key} spec={pending.spec} confirm={pending.confirm}>{(press) => <Opens press={press} />}</Action>
    </div>
  );

  const act = {
    rename: (it) => setDialog({ kind: "rename", items: [it] }),
    download: (items) => setDialog({ kind: "download", items }),
    emptyTrash: () => {
      const n = (tree.Trash || []).length;
      ask({
        title: "Empty the trash?", does: `${n === 1 ? "1 item is" : `${n} items are`} deleted forever, folders with what is in them. This can not be undone.`,
        tablet: "They go from its trash at its next sync.", danger: true, go: "Empty trash", steps: ["Emptying the trash"],
        // one request: the server removes everything in the trash in one change
        run: () => apiService.emptyTrash().then((r) => { setPicked([]); load(); return { done: r.removed === 1 ? "Emptied the trash: 1 item deleted" : `Emptied the trash: ${r.removed} items deleted` }; }),
      });
    },
    move: (items) => setDialog({ kind: "move", items }),
    share: (items) => setDialog({ kind: "share", items }),
    archive: (items, after) => ask({
      title: `Archive ${named(items)}?`, does: "It stays on this server. Restore it from Archive at any time.",
      tablet: "It leaves the tablet at its next sync.", go: "Archive", steps: ["Archiving"],
      run: (report) => settle(items, (it) => apiService.archiveDocument(it.id), report, "Archived", "Not archived:", after),
    }),
    trash: (items, after) => ask({
      title: `Move ${named(items, "items")} to the trash?`, tablet: "It goes to the tablet's trash at its next sync.", go: "Move to trash", steps: ["Moving to the trash"],
      run: (report) => settle(items, (it) => apiService.moveDocument(it.id, "trash"), report, "Moved to trash:", "Not moved:", after),
    }, false),
    putBack: (items) => ask({
      title: `Put back ${named(items, "items")}?`, does: "It goes back to My files.", tablet: "It is back on the tablet at its next sync.", go: "Put back", steps: ["Putting back"],
      run: (report) => settle(items, (it) => apiService.moveDocument(it.id, ""), report, "Put back", "Not put back:"),
    }),
    erase: (items) => ask({
      title: `Delete ${named(items, "items")} forever?`, does: "This can not be undone.", tablet: "It goes from its trash at its next sync.",
      danger: true, go: "Delete forever", steps: ["Deleting"],
      run: (report) => settle(items, (it) => apiService.deleteDocument(it.id), report, "Deleted", "Not deleted:"),
    }),
  };

  if (failed && !tree) return <div className="page docs"><ErrorBox what="your documents" why={`${failed}. Your documents are safe.`} onRetry={load} /></div>;
  if (!tree) return <div className="page docs"><Loading rows={5} label="Loading your documents" /></div>;

  if (itemId && !here) {
    return (
      <div className="page docs">
        <Group>
          <Empty icon="doc" title="This document is not here any more" action={<LinkButton to="/documents" variant="primary">Go to My files</LinkButton>}>
            It may have been deleted, archived or moved to the trash.
          </Empty>
        </Group>
      </div>
    );
  }

  const parentPath = (entry) => {
    const p = index.get(entry.id)?.parent;
    return p ? `/documents/${p.id}` : "/documents";
  };

  const dialogs = dialog && (
    <>
      {dialog.kind === "rename" && (
        <NameDialog title="Rename" label="Name" action="Rename" initial={dialog.items[0].name} onClose={() => setDialog(null)}
          onSave={(name) => each(dialog.items, (it) => apiService.renameDocument(it.id, name), () => `Renamed to "${name}"`, "Could not rename")} />
      )}
      {dialog.kind === "folder" && (
        <NameDialog title="New folder" label="Folder name" action="Create folder" onClose={() => setDialog(null)}
          onSave={(name) => apiService.createFolder({ name, parentId: folderId })
            .then(() => toast.success(`Created folder "${name}"`))
            .catch((e) => toast.error(`Could not create the folder: ${reason(e)}`))
            .finally(() => { setDialog(null); load(); })} />
      )}
      {dialog.kind === "move" && (
        <MoveDialog items={dialog.items} tree={tree.Entries} onClose={() => setDialog(null)}
          onMove={(target) => each(dialog.items, (it) => apiService.moveDocument(it.id, target), "Moved", "Could not move")
            .then(() => { if (here && !here.entry.isFolder) history.replace(`/documents/${here.entry.id}`); })} />
      )}
      {dialog.kind === "download" && (
        <DownloadDialog items={dialog.items} onClose={() => setDialog(null)}
          onPick={(format) => { setDialog(null); downloadAll(dialog.items, format); }} />
      )}
      {dialog.kind === "share" && (
        <ShareDialog items={dialog.items} onClose={() => setDialog(null)}
          onShare={(to) => each(dialog.items, (it) => apiService.shareDocument(it.id, to), `Shared with ${to}:`, "Could not share")} />
      )}
    </>
  );

  // ---------------------------------------------------------------- one document
  if (here && !here.entry.isFolder) {
    const doc = here.entry;
    const leave = (run) => () => run([doc], () => history.push(parentPath(doc)));
    return (
      <>
        <Suspense fallback={<div className="reader"><div className="desk"><span className="spinner" aria-label="Loading" /></div></div>}>
        <Reader doc={doc} version={version} startPage={startPage} backTo={parentPath(doc)} actions={[
          { label: "Rename", onClick: () => act.rename(doc) },
          { label: "Move", onClick: () => act.move([doc]) },
          { label: "Share a copy", onClick: () => act.share([doc]) },
          { label: "Archive", onClick: leave(act.archive) },
          "-",
          { label: "Move to trash", danger: true, onClick: leave(act.trash) },
        ]} />
        </Suspense>
        {pendingAction}
        {dialogs}
      </>
    );
  }

  // ---------------------------------------------------------------- a folder, the trash, or search results
  const searching = query.trim() !== "";
  const source = inTrash ? tree.Trash : searching ? everything(tree.Entries) : folder ? folder.children : tree.Entries;
  const needle = query.trim().toLowerCase();
  const rows = (source || [])
    .filter((e) => !searching || e.name.toLowerCase().includes(needle))
    .sort((a, b) => (b.isFolder ? 1 : 0) - (a.isFolder ? 1 : 0) || sorters[sort.by](a, b) * (sort.down ? -1 : 1));
  const pickedItems = rows.filter((r) => picked.includes(r.id));
  const onlyDocs = pickedItems.every((r) => !r.isFolder);
  const onlyFolders = pickedItems.every((r) => r.isFolder);
  const toggle = (id) => setPicked((p) => (p.includes(id) ? p.filter((x) => x !== id) : [...p, id]));
  const allPicked = rows.length > 0 && pickedItems.length === rows.length;
  const textDocs = searching ? (hits?.documents || []).filter((d) => index.get(d.id)) : [];
  // the match in a snippet, in bold
  const mark = (text) => {
    const at = text.toLowerCase().indexOf(needle);
    if (at < 0) return text;
    return <>{text.slice(0, at)}<b>{text.slice(at, at + needle.length)}</b>{text.slice(at + needle.length)}</>;
  };

  const parentOf = (id) => index.get(id)?.parent?.id || "";
  // whether the folder `id` is `ancestor` or somewhere inside it
  const isInside = (id, ancestor) => {
    for (let at = index.get(id); at; at = at.parent ? index.get(at.parent.id) : null) if (at.entry.id === ancestor) return true;
    return false;
  };
  // rows are moved by pressing and holding them (or pressing and moving, with a mouse) and letting go on a folder row
  // or a breadcrumb; ticked rows travel together
  const pressProps = (r) => (inTrash ? {} : {
    "data-row": r.id,
    onPointerDown: (e) => {
      const items = picked.includes(r.id) ? pickedItems : [r];
      pressRow(e, e.currentTarget, {
        items,
        canDrop: (id) => !items.some((i) => i.id === id || isInside(id, i.id)) && !items.every((i) => parentOf(i.id) === id),
        onLift: () => setMoving({ count: items.length, name: r.name }),
        onOver: (id) => setDropOn(id),
        onOpen: (id) => history.push(`/documents/${id}`),
        onDrop: (id) => each(items, (it) => apiService.moveDocument(it.id, id), "Moved", "Could not move"),
        onEnd: () => { setMoving(null); setDropOn(null); },
      });
    },
  });
  // `id` is a folder id, or "" for My files: a place rows can be moved to, and files dragged in from the computer
  // can be uploaded to
  const dropInto = (id, name) => {
    const files = (e) => e.dataTransfer.types.includes("Files");
    return {
      "data-drop": id,
      onDragOver: (e) => {
        if (!files(e)) return;
        e.preventDefault();
        e.dataTransfer.dropEffect = "copy";
        if (dropOn !== id) setDropOn(id);
      },
      onDragLeave: () => setDropOn((d) => (d === id ? null : d)),
      onDrop: (e) => {
        if (!files(e)) return;
        // handled here: the page-wide drop (into the open folder) must not run as well
        e.preventDefault();
        e.stopPropagation();
        dragDepth.current = 0;
        setDragging(false);
        setDropOn(null);
        upload(Array.from(e.dataTransfer.files), id || "root", name);
      },
    };
  };
  const dropClass = (id) => (dropOn === id ? "drop-target" : "");

  const crumbs = [];
  for (let at = here; at; at = at.parent ? index.get(at.parent.id) : null) crumbs.unshift(at.entry);

  // what a row says under its name: its kind, how many files (a folder) or its size, and when it changed
  const lineOf = (r) => (
    <>
      {[kindOf(r), filesText(r), r.isFolder && !filesIn(r) ? "" : size(sizeOf(r))].filter(Boolean).join(" · ")}
      {r.lastModified && <> · <Tip text={fullDate(r.lastModified)}><span>{ago(r.lastModified)}</span></Tip></>}
    </>
  );

  const rowMenu = (r) => inTrash
    ? [
      { label: "Put back", onClick: () => act.putBack([r]) },
      "-",
      { label: "Delete forever", danger: true, onClick: () => act.erase([r]) },
    ]
    : [
      !r.isFolder && { label: "Download", onClick: () => act.download([r]) },
      { label: "Rename", onClick: () => act.rename(r) },
      { label: "Move", onClick: () => act.move([r]) },
      !r.isFolder && { label: "Share a copy", onClick: () => act.share([r]) },
      !r.isFolder && { label: "Archive", onClick: () => act.archive([r]) },
      "-",
      { label: "Move to trash", danger: true, onClick: () => act.trash([r]) },
    ];

  const uploadButton = <Button variant="primary" icon="upload" onClick={() => fileInput.current.click()} disabled={!!busy}>Upload</Button>;
  return (
    <div className="page docs">
      <div className="docs-head">
        {inTrash ? (
          <>
            <p className="docs-lead muted">Deleted here or on the tablet. Put one back, or delete it forever.</p>
            <Button variant="danger" icon="trash" disabled={!(tree.Trash || []).length} onClick={act.emptyTrash}>Empty trash</Button>
          </>
        ) : (
          <>
            <label className="search docs-search">
              <Icon name="search" />
              <input type="search" placeholder="Search names and text" aria-label="Search all documents" value={query} onChange={(e) => setQuery(e.target.value)} />
            </label>
            <Button variant="quiet" icon="plus" onClick={() => setDialog({ kind: "folder" })}>New folder</Button>
            {uploadButton}
          </>
        )}
        <input ref={fileInput} type="file" multiple hidden accept={ACCEPT}
          onChange={(e) => { upload(Array.from(e.target.files)); e.target.value = ""; }} />
      </div>
      {/* at the top the tab above already says My files: the path shows only inside a folder */}
      {!inTrash && crumbs.length === 0 && <h1 className="sr-only">My files</h1>}
      {!inTrash && crumbs.length > 0 && (
        <div className="crumbs" role="heading" aria-level="1">
          <Link to="/documents" className={dropClass("")} {...dropInto("", "My files")}>My files</Link>
          {crumbs.map((c, i) => (
            <span key={c.id}><i>/</i> {i === crumbs.length - 1 ? c.name : <Link to={`/documents/${c.id}`} className={dropClass(c.id)} {...dropInto(c.id, c.name)}>{c.name}</Link>}</span>
          ))}
        </div>
      )}
      {inTrash && <h1 className="sr-only">Trash</h1>}

      {pendingAction}
      <HeldLibrary onChanged={load} />
      {busy && <div className="docs-busy"><Progress step={busy} detail="They reach the tablet at its next sync." /></div>}

      {rows.length === 0 && textDocs.length > 0 ? null : rows.length === 0 ? (
        <Group>
          {inTrash ? <Empty icon="trash" title="The trash is empty">Deleted documents wait here.</Empty>
            : searching ? <Empty icon="search" title={`Nothing is called "${query.trim()}"`}>Search looks at the names of all your documents and folders, and at the text in them.</Empty>
              : <Empty icon="files" title={folder ? "This folder is empty" : "No documents yet"} action={uploadButton}>Drop PDF or EPUB files here, or upload them. They reach your tablet at its next sync.</Empty>}
        </Group>
      ) : (
        <>
          <div className="docs-tools">
            <label className="docs-all">
              <input type="checkbox" aria-label="Select all" checked={allPicked} onChange={() => setPicked(allPicked ? [] : rows.map((r) => r.id))} />
              <span>{pickedItems.length ? `${pickedItems.length} of ${rows.length}` : `${rows.length} ${rows.length === 1 ? "item" : "items"}`}</span>
            </label>
            <Select label="Sort by" value={sort.by} options={ORDERS} onChange={(by) => setSort({ by, down: by !== "name" })} />
            {/* the other way round, as a second press on a column header did; a new Sort by starts its own way again */}
            <Button variant="quiet" icon={sort.down ? "down" : "up"} label="Reverse the order"
              aria-pressed={sort.down !== (sort.by !== "name")} onClick={() => setSort({ ...sort, down: !sort.down })} />
          </div>
          <div className="k-group docs-list" ref={table}>
            {rows.map((r) => (
              <Row key={r.id} keep icon={iconOf(r)} thumb={r.isFolder ? "folder" : "paper"}
                picture={r.thumb ? apiService.pictureOf(r) : undefined}
                className={`doc-row${r.isFolder ? " is-folder" : ""}${picked.includes(r.id) ? " picked" : ""}${dropOn === r.id ? " drop-target" : ""}${inTrash ? "" : " movable"}`}
                lead={<input type="checkbox" aria-label={`Select ${r.name}`} checked={picked.includes(r.id)} onChange={() => toggle(r.id)} />}
                title={inTrash
                  ? <span className="name-cell"><span>{r.name}</span></span>
                  : <Link className="name-cell" draggable={false} to={`/documents/${r.id}`}><span>{r.name}</span></Link>}
                sub={lineOf(r)}
                {...pressProps(r)} {...(r.isFolder && !inTrash ? dropInto(r.id, r.name) : {})}>
                <Menu label={`Actions for ${r.name}`} button={<Icon name="more" />} items={rowMenu(r)} />
              </Row>
            ))}
          </div>
        </>
      )}

      {textDocs.length > 0 && (
        <section className="text-hits" aria-label="Found in the text">
          <Label>Found in the text of {textDocs.length} {textDocs.length === 1 ? "document" : "documents"}</Label>
          <ul>
            {textDocs.map((d) => (
              <li key={d.id}>
                <Link className="name-cell" to={`/documents/${d.id}?page=${d.pages[0].page}`}><Icon name={iconOf(index.get(d.id).entry)} /><span>{index.get(d.id).entry.name}</span></Link>
                {d.pages.slice(0, 5).map((p) => (
                  <Link key={`${p.page}-${p.from}`} className="hit" to={`/documents/${d.id}?page=${p.page}`}>
                    <span className="hit-page">Page {p.page}{p.from === "handwriting" ? ", handwriting" : ""}</span>
                    <span className="hit-text">{mark(p.snippet)}</span>
                  </Link>
                ))}
              </li>
            ))}
          </ul>
        </section>
      )}
      {searching && hits && !hits.handwriting && (
        <p className="muted">Typed text is searched. Handwriting is searched too when the server has MyScript keys for handwriting conversion.</p>
      )}

      <SelectionBar count={pickedItems.length} onClear={() => setPicked([])}>
        {inTrash ? (
          <>
            <Button small onClick={() => act.putBack(pickedItems)}>Put back</Button>
            <Button small variant="danger" onClick={() => act.erase(pickedItems)}>Delete forever</Button>
          </>
        ) : (
          <>
            {!onlyFolders && <Button small icon="download" onClick={() => act.download(pickedItems)}>Download</Button>}
            <Button small onClick={() => act.move(pickedItems)}>Move</Button>
            {onlyDocs && <Button small className="hide-small" onClick={() => act.share(pickedItems)}>Share a copy</Button>}
            {onlyDocs && <Button small onClick={() => act.archive(pickedItems)}>Archive</Button>}
            <Button small variant="danger" onClick={() => act.trash(pickedItems)}>Move to trash</Button>
          </>
        )}
      </SelectionBar>
      <p className="docs-foot faint">{inTrash ? "" : "Drop files anywhere on this page to upload them here."}</p>

      {moving && (
        <div className="drop-hint" role="status">
          {dropOn !== null
            ? <>Move {moving.count > 1 ? `${moving.count} items` : <b>{moving.name}</b>} to <b>{dropOn === "" ? "My files" : index.get(dropOn)?.entry.name}</b></>
            : <>Drop on a folder to move {moving.count > 1 ? `${moving.count} items` : "it"}. Hold over a folder to open it</>}
        </div>
      )}

      {dragging && (
        <div className="drop-hint" role="status">
          {dropOn !== null && index.get(dropOn)?.entry.isFolder
            ? <>Drop to upload to <b>{index.get(dropOn).entry.name}</b></>
            : dropOn === "" ? <>Drop to upload to <b>My files</b></>
              : <>Drop on a folder to upload there, or anywhere else for <b>{folder ? folder.name : "My files"}</b></>}
        </div>
      )}
      {dialogs}
    </div>
  );
}
