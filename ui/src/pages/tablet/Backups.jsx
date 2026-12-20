// The Backups tab (docs/design/spec.html and the prototype's Backups): the tablet's documents and settings kept on this
// server. Back up now shows its progress where it was pressed and leaves a result that stays; each backup in the list
// can be restored, downloaded or deleted; a file downloaded before can be loaded back. Every action goes through the
// action pattern. A backup or a restore runs on the server on its own: the page follows it, also after a reload. The one
// word for putting a backup on the tablet is Restore; the code's own names (putBack, takeBack, the "restore" job and
// the /replaced routes) stay, as stored timelines and the api carry them.
import { useCallback, useEffect, useRef, useState } from "react";
import apiService from "../../services/api.service";
import constants from "../../common/constants";
import { Action } from "../../ui/action";
import { Button, Empty, ErrorBox, Group, Label, Loading, Notice, Progress, Result, Row } from "../../ui/kit";
import useWhileVisible from "../../ui/useWhileVisible";
import { ago, size } from "../../ui/time";

// the steps the server names, in its order (src/link/backup.rs)
const STEPS = {
  backup: ["Reaching the tablet", "Receiving the documents", "Checking the backup"],
  restore: ["Checking the backup", "Reaching the tablet", "Sending the backup", "Swapping the documents in"],
};
const wait = (ms) => new Promise((r) => setTimeout(r, ms));

// a backup's name, 20261217T165439Z.tar, as the time it was made
const madeAt = (name) => {
  const m = /^(\d{4})(\d{2})(\d{2})T(\d{2})(\d{2})(\d{2})Z/.exec(name || "");
  return m ? new Date(Date.UTC(+m[1], m[2] - 1, +m[3], +m[4], +m[5], +m[6])) : null;
};
const when = (name) => {
  const t = madeAt(name);
  return t ? t.toLocaleString(undefined, { day: "numeric", month: "short", hour: "2-digit", minute: "2-digit" }) : name;
};
const files = (n) => (n === 1 ? "1 file" : `${n} files`);

// How far a job is, in percent, when that is known: its steps done and the part of the step that moves bytes. A
// backup's total is what the tablet said it holds, so the share stops short of the step's end until it is over.
const percent = (j) => {
  if (!j || !j.steps || !j.step) return undefined;
  const moving = j.total > 0 && j.done > 0 ? Math.min(j.done / j.total, 0.99) : 0;
  const share = (j.step - 1 + moving) / j.steps;
  return share > 0 ? Math.min(100, share * 100) : undefined;
};
// what has moved, in words, while the step that moves bytes runs
const moved = (j) => {
  const bytes = j && j.done > 0 && j.done < j.total ? `${size(j.done)} of ${j.kind === "backup" ? "about " : ""}${size(j.total)}` : "";
  return [bytes, j?.files ? files(j.files) : ""].filter(Boolean).join(" · ");
};
// what the server said, folded under Details: the line itself says what failed in plain words
const details = (why) => <details><summary>Details</summary>{why}</details>;
// how a job that ended went, as a result line
const ended = (j, backups) => {
  if (j.error) return { failed: true, title: j.kind === "backup" ? "Backup did not finish" : "Restore did not finish", sub: details(j.error) };
  if (j.kind === "backup") {
    const kept = backups.find((b) => b.name === j.ended);
    return { title: `Backed up ${when(j.ended)}`, sub: [j.files ? files(j.files) : "", kept ? size(kept.size) : "", "checked"].filter(Boolean).join(" · ") };
  }
  const note = j.ended && j.ended !== "restored" ? j.ended.replace("restored, ", "") : "";
  return { title: "Restored", sub: [j.files ? files(j.files) : "", note || "reMarkable UI restarted"].filter(Boolean).join(" · ") };
};

// a running job as the server tells it
function JobProgress({ job, name }) {
  const steps = STEPS[job.kind] || [job.stepName || "Working"];
  const at = Math.max(0, (job.step || 1) - 1);
  return <Progress step={`${job.kind === "backup" ? "Backing up" : `Restoring ${name}`}: ${job.stepName || "starting"}`} pct={percent(job)} steps={steps} at={at} detail={moved(job) || undefined} />;
}

export function Backups({ device, link, name }) {
  const id = device.id;
  const linked = !!link?.current;
  const canPutBack = linked && link.tested !== false;
  const [list, setList] = useState(null);
  const [failed, setFailed] = useState(false);
  const read = useCallback(() => apiService.tabletBackups(id).then((l) => { setList(l); setFailed(false); return l; }).catch(() => setFailed(true)), [id]);
  const job = list?.job;
  const running = !!job && !job.ended;
  useWhileVisible(read, running ? 1000 : 30000);

  // what restores replaced, kept on the tablet for 30 days, and a restore that was cut off
  const [replaced, setReplaced] = useState([]);
  const [pending, setPending] = useState(false);
  const askReplaced = useCallback(() => apiService.tabletReplaced(id).then((r) => { setReplaced(r.replaced || []); setPending(!!r.pending); }), [id]);
  const readReplaced = useCallback(() => askReplaced().catch(() => {}), [askReplaced]);
  const kept = (list?.backups?.length || 0) > 0;
  // the tablet answers one read at a time, and opening its page starts several: a read refused as busy (or failed)
  // is asked again a few times, so the list shows without a reload
  useEffect(() => {
    if (!kept || !linked) return undefined;
    let tries = 0;
    let timer;
    let gone = false;
    const ask = () => askReplaced().catch(() => { if (!gone && ++tries < 6) timer = setTimeout(ask, 2000); });
    ask();
    return () => { gone = true; clearTimeout(timer); };
  }, [kept, linked, running, askReplaced]);

  // a job this page started is followed by its own action; one that ended while nobody watched says how it went
  // until it is dismissed, also across a reload
  const [mine, setMine] = useState(false);
  const dismissKey = `backups-dismissed-${id}`;
  const [dismissed, setDismissed] = useState(() => { try { return localStorage.getItem(dismissKey) || ""; } catch { return ""; } });
  const dismiss = (started) => {
    setDismissed(started);
    try { localStorage.setItem(dismissKey, started); } catch { /* for this visit only */ }
  };
  // the actions start again from their button when their result is dismissed
  const [round, setRound] = useState(0);
  const again = () => { if (job?.ended) dismiss(job.started); setRound((r) => r + 1); };

  // Runs a job on the server and follows it to its end, reporting its steps to the action that started it.
  const follow = async (start, report) => {
    setMine(true);
    try {
      let l = await start();
      setList(l);
      const started = l.job?.started;
      for (;;) {
        const j = l.job;
        if (j && j.started === started && j.ended) {
          dismiss(started);
          if (j.error) throw new Error(j.error);
          return ended(j, l.backups || []);
        }
        if (j) report(Math.max(0, (j.step || 1) - 1), percent(j));
        await wait(1000);
        l = await apiService.tabletBackups(id);
        setList(l);
      }
    } finally {
      setMine(false);
      readReplaced();
    }
  };
  const cancel = () => apiService.cancelTabletBackup(id).then(setList).catch(() => read());

  const picker = useRef(null);
  const chosen = useRef(null);

  if (failed && !list) return <ErrorBox what="the backups" onRetry={read} />;
  if (!list) return <Loading rows={3} label="Loading backups" />;
  const backups = list.backups || [];
  const newest = backups[0];
  const stale = !running && job?.ended && job.started !== dismissed && !mine ? ended(job, backups) : null;

  // Back up now: reads the tablet, changes nothing on it
  const backUp = {
    title: `Back up ${name} now?`,
    tablet: "No restart · you can keep writing",
    go: "Back up",
    steps: STEPS.backup,
    detail: running ? moved(job) || undefined : undefined,
    failed: (e) => `The backup did not finish: ${e.message}`,
    run: async (report) => {
      const r = await follow(() => apiService.backupTablet(id), report);
      return { done: r.title, sub: r.sub, next: <Button small variant="quiet" onClick={again}>Dismiss</Button> };
    },
  };
  const load = {
    title: "Load a backup file?",
    tablet: "Nothing is sent to the tablet",
    go: "Load",
    steps: ["Sending the file", "Checking it"],
    run: async (report) => {
      const file = chosen.current;
      report(0);
      const before = new Set(backups.map((b) => b.name));
      const l = await apiService.uploadTabletBackup(id, file);
      setList(l);
      const added = (l.backups || []).find((b) => !before.has(b.name));
      return {
        done: added ? `Backup loaded: from ${when(added.name)}` : "Backup loaded",
        sub: [added ? size(added.size) : "", "checked", "it is now in the list"].filter(Boolean).join(" · "),
        next: <Button small variant="quiet" onClick={() => setRound((r) => r + 1)}>Dismiss</Button>,
      };
    },
  };

  const top = running && !mine
    ? <JobProgress job={job} name={name} />
    : running && job.kind !== "backup"
    ? <Row keep icon="archive" title={`Restoring ${name}`} />
    : stale
    ? <Result failed={stale.failed} title={stale.title} sub={stale.sub}><Button small variant="quiet" onClick={again}>Dismiss</Button></Result>
    : linked
    ? (
      <Action key={`backup-${round}`} spec={backUp} label="Back up now" confirm={false}>
        {(press) => (
          <Row keep icon="archive" title={newest ? `Last backup ${ago(madeAt(newest.name))}` : "No backup yet"}>
            <Button variant="primary" onClick={press}>Back up now</Button>
          </Row>
        )}
      </Action>
    )
    : <Row keep icon="archive" title={newest ? `Last backup ${ago(madeAt(newest.name))}` : "No backup yet"} sub="Not linked" />;

  return (
    <div>
      {pending && linked && (
        <div style={{ marginBottom: "var(--s-3)" }}><Notice kind="warn" action={(
          <Action spec={{
            title: "Finish restore?",
            tablet: "Restarts reMarkable UI",
            restart: true,
            go: "Finish restore",
            steps: ["Swapping the documents in"],
            run: async () => { await apiService.finishPutBack(id); await readReplaced(); return { done: "Restore finished" }; },
          }} label="Finish restore" small />
        )}>
          Restore did not finish
        </Notice></div>
      )}
      {linked && !canPutBack && <div style={{ marginBottom: "var(--s-3)" }}><Notice kind="info">Restore waits for a link tested on this reMarkable OS</Notice></div>}

      <Group>
        {top}
        {running && job.cancellable && <Row keep><Button small variant="quiet" onClick={cancel}>Cancel</Button></Row>}
      </Group>

      <Label>Tablet backup</Label>
      {backups.length === 0
        ? <Group><Empty icon="archive" title="No backups yet" /></Group>
        : (
          <Group>
            {backups.map((b) => <BackupRow key={`${b.name}-${round}`} id={id} name={name} b={b} canPutBack={canPutBack && !running}
              follow={follow} onList={setList} onDone={again} />)}
          </Group>
        )}

      {linked && replaced.length > 0 && (
        <>
          <Label>Before restore</Label>
          <Group>
            {replaced.map((r) => <ReplacedRow key={r.name} id={id} name={name} r={r} onDone={readReplaced} />)}
          </Group>
        </>
      )}

      {linked && (
        <Group>
          <Action key={`load-${round}`} spec={load} label="Choose a file" confirm={false}>
            {(press) => (
              <Row icon="upload" title="Load a backup file">
                <Button small onClick={() => picker.current?.click()}>Choose a file</Button>
                <input ref={picker} type="file" accept=".tar,application/x-tar" hidden aria-label="Backup file"
                  onChange={(e) => { const f = e.target.files[0]; e.target.value = ""; if (f) { chosen.current = f; press(); } }} />
              </Row>
            )}
          </Action>
        </Group>
      )}
    </div>
  );
}

// One kept backup: Restore, Download and Delete, each through the action pattern.
function BackupRow({ id, name, b, canPutBack, follow, onList, onDone }) {
  const day = when(b.name);
  const putBack = {
    kind: "putBack",
    title: `Restore the backup of ${day}?`,
    does: "Documents changed since go back to that day. Undo restore brings the newer copies back for 30 days.",
    tablet: "Restarts reMarkable UI",
    restart: true,
    danger: true,
    go: "Restore",
    steps: STEPS.restore,
    // a backup from before a reset goes on only with this ticked; Restore waits for it
    extra: b.otherTablet && <p className="sheet-text">Made before {name} was reset or replaced.</p>,
    requires: b.otherTablet ? "Restore a backup from before the reset" : undefined,
    failed: (e) => `Restore did not finish: ${e.message}`,
    run: async (report) => {
      const r = await follow(() => apiService.restoreTabletBackup(id, b.name, b.otherTablet), report);
      return { done: `Restored the backup of ${day}`, sub: r.sub, next: <Button small variant="quiet" onClick={onDone}>Dismiss</Button> };
    },
  };
  const download = {
    title: `Download the backup of ${day}?`,
    does: "It holds the tablet's cloud token and its developer password: anyone with the file can sync as this tablet until you pair it again, and sign in to it over SSH until you change that password. Keep it somewhere safe.",
    tablet: "Nothing is sent to the tablet",
    go: "Download",
    toast: false,
    run: async () => {
      const a = document.createElement("a");
      a.href = `${constants.ROOT_URL}/tablets/${encodeURIComponent(id)}/backups/${b.name}?confirmed=token`;
      a.download = `tablet-${b.name}`;
      a.click();
      return { done: "Download started", sub: `tablet-${b.name}`, next: <Button small variant="quiet" onClick={onDone}>Dismiss</Button> };
    },
  };
  const remove = {
    title: `Delete the backup of ${day}?`,
    tablet: "Nothing is sent to the tablet",
    danger: true,
    // it can not be undone, so Delete waits for the tick
    requires: "Delete this backup for good",
    go: "Delete",
    run: async () => { onList(await apiService.deleteTabletBackup(id, b.name)); return { done: "Backup deleted" }; },
  };
  const sub = [size(b.size), b.otherTablet ? "made before this tablet was reset or replaced" : ""].filter(Boolean).join(" · ");
  return (
    <Action spec={putBack} label="Restore">
      {(pressPutBack) => (
        <Action spec={download} label="Download">
          {(pressDownload) => (
            <Action spec={remove} label="Delete">
              {(pressDelete) => (
                <Row title={day} sub={sub}>
                  {canPutBack && <Button small onClick={pressPutBack}>Restore</Button>}
                  <Button small variant="quiet" icon="download" label={`Download ${day}`} onClick={pressDownload} />
                  <Button small variant="danger" icon="trash" label={`Delete ${day}`} onClick={pressDelete} />
                </Row>
              )}
            </Action>
          )}
        </Action>
      )}
    </Action>
  );
}

// Documents a restore replaced, kept on the tablet: brought back on a press (Undo restore).
function ReplacedRow({ id, name, r, onDone }) {
  const docs = r.documents === 1 ? "1 document" : `${r.documents} documents`;
  const from = madeAt(r.name);
  const until = from ? new Date(from.getTime() + 30 * 86400000).toLocaleDateString(undefined, { day: "numeric", month: "short" }) : "";
  return (
    <Action spec={{
      title: `Undo the restore of ${when(r.name)}?`,
      does: `Brings back ${docs}. The ones there now are kept here, so this can be undone too.`,
      tablet: "Restarts reMarkable UI",
      restart: true,
      danger: true,
      go: "Undo restore",
      steps: ["Undoing the restore"],
      run: async () => {
        const done = await apiService.takeBackReplaced(id, r.name);
        onDone();
        if (!done.complete) throw new Error("some documents could not be brought back and stay as they were");
        return { done: "Restore undone" };
      },
    }} label="Undo restore">
      {(press) => (
        <Row title={docs} sub={[when(r.name), size(r.size), until ? `kept until ${until}` : ""].filter(Boolean).join(" · ")}>
          <Button small onClick={press}>Undo restore</Button>
        </Row>
      )}
    </Action>
  );
}
