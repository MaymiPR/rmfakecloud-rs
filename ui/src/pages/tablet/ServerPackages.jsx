// The Server packages: the pieces this server puts on a tablet itself (rmTripletap, rmConverter, rmKeepAwake, the
// rmObsidian patches, the rmPaprika app, Tailscale), one row each with its state, from one list (OPTIONAL in
// shared.jsx), so a package is added or moved by changing its entry. The rows show on the tablet's Tools tab and, once
// the tablet has its Mods tab, under Mods' Server packages filter too; their buttons are in one of the two: in Mods
// when the tablet has its Mods tab, on Tools when it has not. The other shows the rows and their states only.
import { useEffect, useState } from "react";
import apiService from "../../services/api.service";
import { modsSetUp, tabletPath } from "../../routes";
import { Action } from "../../ui/action";
import { ANYWAY_TEXT, pieceMark, triedText } from "../../ui/PieceRow";
import { Button, LinkButton, Row, Status } from "../../ui/kit";
import { CONFIG, tabletView } from "./shared";
import { useReadiness } from "../../ui/readiness";
import "./serverpackages.css";

// an action of a package that runs on the tablet now, as its row says it: "Installing · 4 min"
const RUNS = { install: "Installing", remove: "Removing", repair: "Repairing" };
const runsWord = (running) => {
  const min = Math.max(0, Math.floor((Date.now() - Date.parse(running.since)) / 60000));
  const mb = (n) => (n / 1e6).toFixed(1);
  const sent = running.total ? ` · ${mb(running.sent || 0)} of ${mb(running.total)} MB sent` : "";
  return `${RUNS[running.action.split("-")[0]] || "Running"} · ${min < 1 ? "under a minute" : `${min} min`}${sent}`;
};

// a row's tone as the kit's mood
const MOOD = { good: "ok", warn: "warn", bad: "bad", unknown: "none" };
export const Mark = ({ tone, children }) => (children ? <Status mood={MOOD[tone] || "none"}>{children}</Status> : null);

// what a restart of reMarkable UI costs, said the same way everywhere
export const restarts = (name, then = "") => `${name}'s reMarkable UI restarts once${then}. About a minute.`;
export const CALM = "No restart. reMarkable UI keeps running.";

// The link actions the server's queue runs (docs/usage/tablet-queue.md), as their press sends them
const QUEUED = new Set(["restart", "install-tripletap", "install-obsidian", "install-paprika", "install-converter", "remove-converter", "remove-tripletap",
  "repair-config", "rebuild-hashtable", "sleep-screen-reset", "vellum-reenable", "vellum-uninstall", "vellum-uninstall-all", "vellum-install",
  "install-tailscale"]);

// One piece this server puts on the tablet (the patches, an extra): its state, and the one action that state needs.
// `run(replace, anyway)` installs it; `remove` takes it off; `repair` writes its config.qml again.
export function Piece({ over, icon, title, piece, extra, name, busy, current, config, untested, tried, optional, run, remove, repair, removeDoes, does, calm, device, queueAs, removeAs, client, running }) {
  const cfg = piece?.state === "current" || piece?.state === "changed" ? CONFIG[config?.state] : null;
  const broken = cfg && cfg[0] === "bad";
  const [tone, word] = broken ? cfg : piece?.state === "current" && cfg ? cfg : optional && piece?.state === "none" ? ["unknown", "Not installed"] : over && piece?.state === "changed" ? ["warn", piece.installed || "Another"] : pieceMark(piece);
  // one state word; a line under the name only when something needs the person
  const line = broken ? cfg[2] : piece?.state === "update" && piece.repair ? "A software update took its system files: Update puts them back." : "";
  const verb = { none: "Install", update: "Update", changed: over ? "Install" : "Reinstall" }[piece?.state] || (piece?.state === "current" ? (optional && piece.repair ? "Repair" : current) : "Install");
  const anyway = !!untested && piece?.state !== "current";
  const label = anyway ? `${verb} anyway` : verb;
  const replace = piece?.state === "changed" || piece?.state === "current";
  // what the server's queue runs for a press, when the tablet can not take it now: the press's own action and args,
  // never Install anyway, which the queue does not run
  const waitOn = (action, args) => (device && QUEUED.has(action) ? { device, action, args } : undefined);
  // while one of its own actions runs, from any page, the row says so and its buttons are off: nothing is queued behind
  // the same package
  const off = busy || !!running;
  const why = running ? `${runsWord(running).split(" ·")[0]} ${title} now` : undefined;
  return (
    <Row className="pkg-row" icon={icon} title={title} sub={[line, triedText(tried), extra].filter(Boolean).join(" ")}
      meta={running ? <Mark tone="warn">{runsWord(running)}</Mark> : <Mark tone={tone}>{word}</Mark>}>
      {remove && piece && piece.state !== "none" && (
        <Action spec={{ title: `Remove ${title}?`, does: removeDoes || "Takes its files off the tablet.", tablet: calm ? CALM : restarts(name), restart: !calm, danger: true, go: "Remove", steps: [`Removing ${title}`], run: remove, done: `${title} removed`, waitOn: waitOn(removeAs, {}) }}>
          {(press) => <Button small variant="danger" disabled={off} title={why} onClick={press}>Remove</Button>}
        </Action>
      )}
      {broken && repair && (
        <Action spec={{ title: `Repair ${title}?`, does: "Writes its settings again with a new token.", tablet: restarts(name), restart: true, go: "Repair", steps: [`Repairing ${title}`], run: repair, done: `${title} repaired`, waitOn: client ? waitOn("repair-config", { client }) : undefined }}>
          {(press) => <Button small disabled={off} title={why} onClick={press}>Repair</Button>}
        </Action>
      )}
      {!broken && run && label && (
        <Action spec={{
          title: `${label} ${title}?`,
          does: anyway ? ANYWAY_TEXT(untested) : does || (piece?.state === "changed" ? "Replaces what was changed on the tablet." : "Writes its files on the tablet."),
          tablet: calm ? CALM : restarts(name), restart: !calm, go: label, steps: [`${verb === "Update" ? "Updating" : "Installing"} ${title}`],
          run: () => run(replace, anyway), done: `${title} ${verb === "Update" ? "updated" : "installed"}`,
          waitOn: anyway ? undefined : waitOn(queueAs, replace ? { replace: true } : {}),
        }}>
          {(press) => <Button small disabled={off} title={why} onClick={press}>{label}</Button>}
        </Action>
      )}
    </Row>
  );
}


// One step on the tablet through the link (counted as the tablet's work, so the other buttons wait for it).
const act = (device, action, replace, anyway, later) => apiService.runTabletAction(device, action, replace, anyway, later);

// each package's icon: its project's own
const ICONS = { keepawake: "rmkeepawake", tripletap: "tripletap", obsidian: "rmobsidian", paprika: "rmpaprika", converter: "rmfakecloud", tailscale: "tailscale" };

// Where the buttons are: Mods once the Mods connection is added on this server and the tablet has xovi or Vellum (its
// Mods tab shows), else Tools.
export const buttonsIn = (link, added) => (added && modsSetUp(link) ? "mods" : "tools");

// The rows, with their buttons where `place` ("tools" or "mods") is where they are.
export default function ServerPackages({ device, link, name, busy, onLinks, place }) {
  const ready = useReadiness(device);
  const [added, setAdded] = useState(place === "mods");
  useEffect(() => {
    if (place === "mods") return undefined;
    let live = true;
    apiService.mods().then((m) => { if (live) setAdded(!!m.added); }).catch(() => {});
    return () => { live = false; };
  }, [place]);
  // Mods shows only where its tab is, so its rows always have their buttons
  const here = place === "mods" || buttonsIn(link, added) === "tools";
  const { configs, pieces, offered, updatable } = tabletView(link, {});
  const current = !!link.current && here;
  const sys = link.system || {};
  const then = (p) => p.finally(onLinks);
  // a package that needs repair runs its own repair action where it has one, else its install again
  const installPiece = (p) => (replace, anyway) => then(act(device, pieces[p.field]?.repair && p.repairAs ? p.repairAs : p.action, replace, anyway).then(() => ({})));
  const repair = (client) => () => then(apiService.repairTabletConfig(device, client).then(() => ({})));
  // Update all: every installed package with an update, the app restarted once by the last (rmTripletap, by its own
  // install, never restarts it, so it goes first)
  const updateAll = (report) => then((async () => {
    const order = [...updatable.filter((p) => p.field === "tripletap"), ...updatable.filter((p) => p.field !== "tripletap")];
    for (const [i, p] of order.entries()) {
      report(i, (i / order.length) * 100);
      await act(device, p.action, false, false, i < order.length - 1);
    }
    return { done: `Updated ${order.map((p) => p.name).join(", ")}` };
  })());
  return (
    <>
      {offered.map((p) => {
        const piece = pieces[p.field];
        const untried = p.tried && link.tested === false;
        // the Rust rmTripletap's own uninstall takes it off; the shell one has none
        const removeAs = p.remove && (!p.rust || piece?.tool) ? p.remove : undefined;
        const extra = [
          untried && !link.anyway ? `Not tested on ${link.version}.` : "",
          p.field === "converter" && piece && piece.state !== "none" && sys.webui === "false" ? "Needs the USB web interface on, in its Storage settings." : "",
        ].filter(Boolean).join(" ");
        return (
          <Piece key={p.field} icon={ICONS[p.field]} title={p.name} name={name} busy={busy}
            running={ready?.busy?.action && [p.action, p.remove, p.repairAs].includes(ready.busy.action) ? ready.busy : undefined}
            piece={piece} extra={extra} optional config={p.client ? configs[p.client] : undefined} does={p.does} removeDoes={p.removeDoes} calm={p.calm}
            untested={untried && link.anyway ? link.version : undefined} tried={link.tries?.[p.field]}
            repair={current && p.client ? repair(p.client) : undefined} device={device} client={p.client} queueAs={p.action} removeAs={removeAs}
            over={p.field === "tailscale"}
            remove={current && removeAs && !(p.field === "tailscale" && piece?.state === "changed") ? () => then(act(device, removeAs).then(() => ({}))) : undefined}
            run={current && piece?.state !== "unavailable" && !(untried && !link.anyway) ? installPiece(p) : undefined} />
        );
      })}
      {place === "tools" && !modsSetUp(link) && (
        <Row icon="box" title="Mods" meta={<Mark tone="unknown">Not set up</Mark>}>
          <LinkButton small to="/connections/add/mods">Set up</LinkButton>
        </Row>
      )}
      {!here && place === "tools" && (
        <Row icon="box" title="Install, update and remove">
          <LinkButton small to={tabletPath(device, "mods")}>Open Mods</LinkButton>
        </Row>
      )}
      {current && updatable.length > 0 && link.tested !== false && (
        <Row title={`${updatable.length === 1 ? "1 update" : `${updatable.length} updates`} for server packages`} sub={updatable.map((p) => p.name).join(", ")} className="tools-updateall">
          <Action spec={{ title: "Update all server packages?", does: `Updates ${updatable.map((p) => `${p.name} ${pieces[p.field].installed ? `${pieces[p.field].installed} ` : ""}to ${pieces[p.field].pinned}`).join(", ")}.`, tablet: restarts(name, ", after the last"), restart: true, go: "Update all", steps: updatable.map((p) => `Updating ${p.name}`), run: updateAll }}>
            {(press) => <Button small disabled={busy} onClick={press}>Update all</Button>}
          </Action>
        </Row>
      )}
    </>
  );
}
