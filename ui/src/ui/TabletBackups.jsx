import { useCallback, useEffect, useRef, useState } from "react";
import apiService from "../services/api.service";
import constants from "../common/constants";
import { Dialog, confirm } from "./Dialog";
import { Action } from "./action";
import { BlockRow } from "./integration";
import useWhileVisible from "./useWhileVisible";
import { toast, reason } from "./toast";

const mb = (bytes) => (bytes >= 1 << 30 ? `${(bytes / (1 << 30)).toFixed(1)} GB` : `${Math.max(1, Math.round(bytes / (1 << 20)))} MB`);
// a backup's name, 20261217T165439Z.tar, as the time it was made
const when = (name) => {
  const m = /^(\d{4})(\d{2})(\d{2})T(\d{2})(\d{2})(\d{2})Z/.exec(name);
  return m ? new Date(Date.UTC(+m[1], m[2] - 1, +m[3], +m[4], +m[5], +m[6])).toLocaleString() : name;
};

// How far a job is, from 0 to 1: its steps done, and the part of the step that moves bytes that has moved. A backup's
// total is what the tablet said it holds, so its share stops short of the step's end until the step is over.
const share = (j) => {
  if (!j.steps || !j.step) return 0;
  const moving = j.total > 0 && j.done > 0 ? Math.min(j.done / j.total, 0.99) : 0;
  return Math.min(1, (j.step - 1 + moving) / j.steps);
};

// The Backups row of a tablet's Tools: its documents and settings kept on this server, made on a press, and restored
// from the list. The one word is Restore; the code's names (putBack, takeBack, the "restore" job) stay. A backup or a restore runs on its own; the row follows it.
// `unlinked`: the tablet has no link now. Its backups stay on this server, to download or delete; the row shows only
// when there are some.
export default function TabletBackups({ device, name, canRestore, busy, unlinked = false }) {
  const [list, setList] = useState(null);
  const [open, setOpen] = useState(false);
  const running = list?.job && !list.job.ended;
  const [seen, setSeen] = useState("");
  const read = useCallback(() => apiService.tabletBackups(device).then((l) => {
    setList(l);
    // a job that ended since the last read says how
    const j = l.job;
    if (j?.ended && j.started !== seen) {
      setSeen(j.started);
      if (seen !== "" || running) {
        if (j.error) toast.error(`${j.kind === "backup" ? "Backup" : "Restore"} did not finish: ${j.error}`);
        else toast.success(j.kind === "backup" ? "Backup kept" : j.ended === "restored" ? "Restored" : `Restored; ${j.ended.replace("restored, ", "")}`);
      }
    } else if (j && !j.ended && seen === "") {
      setSeen("running");
    }
  }).catch(() => {}), [device, seen, running]);
  // read often while a job runs: a backup of a few documents is over in seconds
  useWhileVisible(read, running ? 1000 : 30000);
  // how the last job ended stays on the row until it is dismissed or the next one starts, also across a reload
  const dismissKey = `backups-dismissed-${device}`;
  const [dismissed, setDismissed] = useState(() => { try { return localStorage.getItem(dismissKey) || ""; } catch { return ""; } });
  const dismiss = (started) => {
    setDismissed(started);
    try { localStorage.setItem(dismissKey, started); } catch { /* the line goes for this visit only */ }
  };

  const start = (promise) => promise.then(setList).catch((e) => toast.error(reason(e)));
  // what restores replaced, kept on the tablet for 30 days; read when the list opens
  const [replaced, setReplaced] = useState(null);
  // a restore that was cut off (a battery gone flat, a dropped link), which the tablet finishes at its next action
  const [pending, setPending] = useState(false);
  const readReplaced = () => apiService.tabletReplaced(device).then((r) => { setReplaced(r.replaced || []); setPending(!!r.pending); }).catch(() => setReplaced(null));
  // read once the row has a backup (a restore needs one), and again when one ends
  const kept = (list?.backups?.length || 0) > 0;
  useEffect(() => { if (kept && !unlinked) readReplaced(); }, [device, running, kept, unlinked]); // eslint-disable-line react-hooks/exhaustive-deps
  const [finishing, setFinishing] = useState(false);
  const finishPutBack = () => {
    setFinishing(true);
    apiService.finishPutBack(device)
      .then(() => toast.success("Restore finished"))
      .catch((e) => toast.error(reason(e)))
      .finally(() => { setFinishing(false); readReplaced(); });
  };
  const [taking, setTaking] = useState(false);
  const takeBack = async (r) => {
    const docs = r.documents === 1 ? "1 document" : `${r.documents} documents`;
    if (!await confirm({ title: `Undo the restore of ${when(r.name)}?`, text: `Brings back ${docs} on ${name} and restarts reMarkable UI. The ones there now are kept here, so this can be undone too.`, action: "Undo restore", danger: true })) return;
    setTaking(true);
    apiService.takeBackReplaced(device, r.name)
      .then((done) => toast[done.complete ? "success" : "error"](done.complete ? "Restore undone" : "Some documents could not be brought back and stay as they were"))
      .catch((e) => toast.error(reason(e)))
      .finally(() => { setTaking(false); readReplaced(); });
  };
  const backUp = () => { setSeen("running"); setLoaded(null); if (list?.job?.ended) dismiss(list.job.started); start(apiService.backupTablet(device)); };
  const putBack = async (b) => {
    if (!await confirm({ title: `Restore the backup of ${when(b.name)}?`, text: `Documents changed since go back to that day and ${name} restarts reMarkable UI. Undo restore brings the newer copies back for 30 days.`, action: "Restore", danger: true })) return;
    // a backup of the tablet before a reset or a replacement: said once more, by name
    if (b.otherTablet && !await confirm({ title: "Restore a backup from before a reset?", text: `Made before ${name} was reset or replaced.`, action: "Restore", danger: true })) return;
    setSeen("running");
    setLoaded(null);
    if (list?.job?.ended) dismiss(list.job.started);
    start(apiService.restoreTabletBackup(device, b.name, b.otherTablet));
  };
  const cancel = () => apiService.cancelTabletBackup(device).then(setList).catch((e) => toast.error(reason(e)));
  // a backup downloaded before, loaded back: the server checks it as it checks its own before listing it
  const picker = useRef(null);
  const [loading, setLoading] = useState(false);
  // the backup a load added, said on the row until the next job, so the owner sees it arrived and passed the check
  const [loaded, setLoaded] = useState(null);
  const load = (file) => {
    if (!file) return;
    setLoading(true);
    setLoaded(null);
    if (list?.job?.ended) dismiss(list.job.started);
    const before = new Set((list?.backups || []).map((b) => b.name));
    apiService.uploadTabletBackup(device, file)
      .then((l) => {
        setList(l);
        setLoaded((l.backups || []).find((b) => !before.has(b.name)) || null);
        toast.success("Backup loaded");
      })
      .catch((e) => toast.error(reason(e)))
      .finally(() => { setLoading(false); if (picker.current) picker.current.value = ""; });
  };
  // Delete can not be undone, so it waits for the tick
  const remove = (b) => ({
    title: `Delete the backup of ${when(b.name)}?`,
    tablet: "Nothing is sent to the tablet",
    danger: true,
    requires: "Delete this backup for good",
    go: "Delete",
    run: async () => { setList(await apiService.deleteTabletBackup(device, b.name)); return { done: "Backup deleted" }; },
  });

  const backups = list?.backups || [];
  if (unlinked && !backups.length) return null;
  const job = list?.job;
  // the bytes of the step that moves them, while it does
  const moved = running && job.done > 0 && job.done < job.total ? `, ${mb(job.done)} of ${job.kind === "backup" ? "about " : ""}${mb(job.total)}` : "";
  const kept1 = backups.length ? `${backups.length} kept, the newest from ${when(backups[0].name)}.` : "";
  const desc = unlinked ? `${kept1} Link the tablet to restore one.`
    : pending ? "Restore did not finish."
    : kept1 || "Tablet backup";
  // a job that runs (back up, restore, load) has its own full-width lines under the name: what it does, then its bar
  const files = (n) => (n === 1 ? "1 file" : `${n} files`);
  const status = running
    ? `${job.kind === "backup" ? "Backing up" : "Restoring"}: ${job.stepName ? `${job.stepName}${moved}${job.files ? `, ${files(job.files)}` : ""} (step ${job.step} of ${job.steps})` : "starting"}`
    : loading ? "Loading the backup and checking it…"
    : null;
  // the bar: how far, when that is known; until then it moves without a figure, so the row never looks still
  const fraction = running ? share(job) : 0;
  const buttons = (
    <>
      {pending && !running && <button className="btn" disabled={busy || finishing} onClick={finishPutBack}>Finish restore</button>}
      {running && job.cancellable && <button className="btn" onClick={cancel}>Cancel</button>}
      {!unlinked && <button className="btn" disabled={busy || running || loading} onClick={backUp}>Back up now</button>}
      {!unlinked && <button className="btn" disabled={running || loading} onClick={() => picker.current?.click()}>Load a backup</button>}
      {!unlinked && <input ref={picker} type="file" accept=".tar,application/x-tar" hidden aria-label="Backup file" onChange={(e) => load(e.target.files[0])} />}
      {backups.length > 0 && <button className="btn" onClick={() => { setOpen(true); if (!unlinked) readReplaced(); }}>Open</button>}
    </>
  );
  // how the last job ended, until dismissed or the next one starts
  const ended = !status && job?.ended && job.started !== dismissed && !loaded ? job : null;
  const endedKept = ended && ended.kind === "backup" && !ended.error ? backups.find((b) => b.name === ended.ended) : null;
  const done = status ? null
    : loaded ? `Loaded the backup from ${when(loaded.name)}, ${mb(loaded.size)}, checked.`
    : !ended ? null
    : ended.error ? `${ended.kind === "backup" ? "Backup" : "Restore"} did not finish: ${ended.error}`
    : ended.kind === "backup" ? `Backed up ${when(ended.ended)}${ended.files ? `, ${files(ended.files)}` : ""}${endedKept ? `, ${mb(endedKept.size)}` : ""}, checked.`
    : `Restored ${new Date(ended.started).toLocaleString()}${ended.files ? `, ${files(ended.files)}` : ""}${ended.ended === "restored" ? "" : `; ${ended.ended.replace("restored, ", "")}`}.`;
  const closeDone = () => { if (loaded) setLoaded(null); else if (ended) dismiss(ended.started); };
  return (
    <>
      {/* one shape, idle or running: the name, its summary on a full-width line, a job's status and bar, the buttons */}
      <BlockRow name="Backups" desc={desc}>
        <div className="backup-job">
          {(status || done) && <p className="backup-status" role="status">{status || done}</p>}
          {(running || loading) && (fraction > 0
            ? <progress className="job-bar" max="1" value={fraction} aria-label={job?.kind === "restore" ? "Restore progress" : "Backup progress"} />
            : <progress className="job-bar" aria-label={loading ? "Load progress" : job?.kind === "restore" ? "Restore progress" : "Backup progress"} />)}
          <div className="backup-acts">
            {buttons}
            {done && <button className="btn quiet" onClick={closeDone}>Dismiss</button>}
          </div>
        </div>
      </BlockRow>
      {open && (
        <Dialog title="Backups" onClose={() => setOpen(false)}
          footer={<button type="button" className="btn" onClick={() => setOpen(false)}>Close</button>}>
          <p className="sheet-text">They hold the tablet's cloud token and developer password: keep a download somewhere safe.</p>
          <ul className="backup-list">
            {backups.map((b) => (
              <li key={b.name}>
                <span><strong>{when(b.name)}</strong><small>{mb(b.size)}{b.otherTablet && ", made before this tablet was reset or replaced"}</small></span>
                <a className="btn quiet" href={`${constants.ROOT_URL}/tablets/${encodeURIComponent(device)}/backups/${b.name}`} download
                  onClick={async (e) => {
                    e.preventDefault();
                    if (!await confirm({ title: "Download this backup?", text: "It holds the tablet's cloud token and its developer password: anyone with the file can sync as this tablet until you pair it again, and sign in to it over SSH until you change that password.", action: "Download" })) return;
                    const a = document.createElement("a");
                    a.href = `${constants.ROOT_URL}/tablets/${encodeURIComponent(device)}/backups/${b.name}?confirmed=token`;
                    a.download = `tablet-${b.name}`;
                    a.click();
                  }}>Download</a>
                {!unlinked && <button type="button" className="btn" disabled={busy || running || !canRestore} onClick={() => putBack(b)}>Restore</button>}
                <Action spec={remove(b)} label="Delete">
                  {(press) => <button type="button" className="btn danger" disabled={running} onClick={press}>Delete</button>}
                </Action>
              </li>
            ))}
          </ul>
          {!unlinked && replaced?.length > 0 && (
            <>
              <p className="sheet-text">Before restore · kept 30 days</p>
              <ul className="backup-list">
                {replaced.map((r) => (
                  <li key={r.name}>
                    <span><strong>{when(r.name)}</strong><small>{r.documents === 1 ? "1 document" : `${r.documents} documents`}, {mb(r.size)}</small></span>
                    <button type="button" className="btn" disabled={busy || running || taking || !canRestore} onClick={() => takeBack(r)}>Undo restore</button>
                  </li>
                ))}
              </ul>
            </>
          )}
        </Dialog>
      )}
    </>
  );
}
