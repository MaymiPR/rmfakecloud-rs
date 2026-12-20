// A tablet's Tools tab (docs/design/spec.html, Where every old page went: the device page's Cloud connection,
// Interface, Extras and Tools): the health check, the link to this server, the extras, what is on the tablet, what to
// try when something is off. Every action goes through the action pattern (ui/action.jsx) and says what the tablet
// will do. Rows are in reManager's manner and by its names: a name, one state word, one button.
import { useRef, useState } from "react";
import apiService from "../../services/api.service";
import { useHistory } from "react-router-dom";
import { modsSetUp, tabletPath } from "../../routes";
import Health from "./Health";
import KeepAwake from "./KeepAwake";
import { Manage } from "./Manage";
import { Dialog } from "../../ui/Dialog";
import { toast, reason } from "../../ui/toast";
import TabletConfig from "../../ui/TabletConfig";
import TabletFiles from "../../ui/TabletFiles";
import { tabletWork } from "../../ui/tabletBusy";
import { Action } from "../../ui/action";
import { ANYWAY_TEXT, pieceMark, triedText } from "../../ui/PieceRow";
import { Button, Check, Folds, Group, Notice, Row, Status } from "../../ui/kit";
import { CONFIG, interfaceRows, misfit, rustTool, tabletView } from "./shared";
import "./tools.css";

// a row's tone as the kit's mood
const MOOD = { good: "ok", warn: "warn", bad: "bad", unknown: "none" };
const Mark = ({ tone, children }) => (children ? <Status mood={MOOD[tone] || "none"}>{children}</Status> : null);

// what a restart of the tablet's app costs, said the same way everywhere
const restarts = (name, then = "") => `${name} restarts its app once${then}. About a minute.`;
const CALM = "No restart. The tablet's app keeps running.";

// One step on the tablet through the link (counted as the tablet's work, so the other buttons wait for it).
const act = (device, action, replace, anyway, later) => apiService.runTabletAction(device, action, replace, anyway, later);

// What a tool on the tablet printed (the hash table's build, the mods' debug start, the mod installer's runs).
function OutputDialog({ title, result, onClose }) {
  return (
    <Dialog title={title} onClose={onClose} footer={<Button variant="primary" onClick={onClose} data-autofocus="">Close</Button>}>
      <p className="sheet-text">{result.code === 0 ? "It finished." : `It ended with code ${result.code}.`}</p>
      {result.output ? <pre className="tool-output" aria-label="Output">{result.output}</pre> : <p className="sheet-text">It printed nothing.</p>}
    </Dialog>
  );
}

// Before a software update: which of the tablet's mods work on a version, from the mod list. Nothing on the tablet is
// asked or changed.
const CHECKED = { works: ["good", "Works"], other: ["warn", "Other version"], none: ["bad", "Does not work"], unknown: ["unknown", "Not known"] };
function CheckSoftware({ device, now, onClose }) {
  const [version, setVersion] = useState("");
  const [result, setResult] = useState(null);
  const [working, setWorking] = useState(false);
  const check = () => {
    if (!version.trim()) return;
    setWorking(true);
    apiService.modsCheckOs(device, version.trim())
      .then(setResult)
      .catch((e) => toast.error(reason(e)))
      .finally(() => setWorking(false));
  };
  return (
    <Dialog title="Check OS" onClose={onClose} onSubmit={check}
      footer={<><Button onClick={onClose}>Close</Button><Button type="submit" variant="primary" disabled={!version.trim() || working}>Check</Button></>}>
      <label className="field">
        <span>reMarkable OS version</span>
        <input type="text" value={version} autoFocus placeholder="3.30.0.1" inputMode="decimal" onChange={(e) => setVersion(e.target.value)} />
        <small>Which of its mods work on it.{now ? ` It runs ${now} now.` : ""}</small>
      </label>
      {result && (result.rows.length === 0 ? <p className="sheet-text">No mods are installed.</p> : (
        <Group className="tools-checked">
          {result.rows.map((r) => {
            const [tone, word] = CHECKED[r.state] || CHECKED.unknown;
            const sub = r.state === "other" ? `Needs version ${r.version}.` : r.why ? `${r.why[0].toUpperCase()}${r.why.slice(1)}.` : `Version ${r.installed}.`;
            return <Row key={r.name} title={r.name} sub={sub} meta={<Mark tone={tone}>{word}</Mark>} />;
          })}
        </Group>
      ))}
    </Dialog>
  );
}

// The link actions the server's queue runs (docs/usage/tablet-queue.md), as their press sends them
const QUEUED = new Set(["restart", "install-tripletap", "install-obsidian", "install-paprika", "install-converter", "remove-converter", "remove-tripletap",
  "repair-config", "rebuild-hashtable", "sleep-screen-reset", "vellum-reenable", "vellum-uninstall", "vellum-uninstall-all", "vellum-install",
  "install-tailscale"]);

// One piece this server puts on the tablet (the patches, an extra): its state, and the one action that state needs.
// `run(replace, anyway)` installs it; `remove` takes it off; `repair` writes its config.qml again.
function Piece({ icon, title, piece, extra, name, busy, current, config, untested, tried, optional, run, remove, repair, removeDoes, does, calm, device, queueAs, removeAs, client }) {
  const cfg = piece?.state === "current" || piece?.state === "changed" ? CONFIG[config?.state] : null;
  const broken = cfg && cfg[0] === "bad";
  const [tone, word] = broken ? cfg : piece?.state === "current" && cfg ? cfg : optional && piece?.state === "none" ? ["unknown", "Not installed"] : pieceMark(piece);
  // one state word; a line under the name only when something needs the person
  const line = broken ? cfg[2] : piece?.state === "update" && piece.repair ? "A software update took its system files: Update puts them back." : "";
  const verb = { none: "Install", update: "Update", changed: "Reinstall" }[piece?.state] || (piece?.state === "current" ? current : "Install");
  const anyway = !!untested && piece?.state !== "current";
  const label = anyway ? `${verb} anyway` : verb;
  const replace = piece?.state === "changed" || piece?.state === "current";
  // what the server's queue runs for a press, when the tablet can not take it now: the press's own action and args,
  // never Install anyway, which the queue does not run
  const waitOn = (action, args) => (device && QUEUED.has(action) ? { device, action, args } : undefined);
  return (
    <Row icon={icon} title={title} sub={[line, triedText(tried), extra].filter(Boolean).join(" ")} meta={<Mark tone={tone}>{word}</Mark>}>
      {remove && piece && piece.state !== "none" && (
        <Action spec={{ title: `Remove ${title}?`, does: removeDoes || "Takes its files off the tablet.", tablet: calm ? CALM : restarts(name), restart: !calm, danger: true, go: "Remove", steps: [`Removing ${title}`], run: remove, done: `${title} removed`, waitOn: waitOn(removeAs, {}) }}>
          {(press) => <Button small disabled={busy} onClick={press}>Remove</Button>}
        </Action>
      )}
      {broken && repair && (
        <Action spec={{ title: `Repair ${title}?`, does: "Writes its settings again with a new token.", tablet: restarts(name), restart: true, go: "Repair", steps: [`Repairing ${title}`], run: repair, done: `${title} repaired`, waitOn: client ? waitOn("repair-config", { client }) : undefined }}>
          {(press) => <Button small disabled={busy} onClick={press}>Repair</Button>}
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
          {(press) => <Button small disabled={busy} onClick={press}>{label}</Button>}
        </Action>
      )}
    </Row>
  );
}

// The whole tab. `Cloud`, `Interface` and `Tools` below are the three older folders' addresses: each opens this tab.
function ToolsTab({ device, admin, link, busy, name, state, onLinks, onChanged, onUnpaired, onRelink }) {
  const id = device.id;
  const { sync, configs, pieces, offered, updatable } = tabletView(link, state);
  const current = !!link.current;
  const sys = link.system || {};
  const [output, setOutput] = useState(null);
  const [configuring, setConfiguring] = useState(false);
  const [browsing, setBrowsing] = useState(false);
  const [checking, setChecking] = useState(false);
  const [removeMods, setRemoveMods] = useState(false);
  // the packages Vellum installed, read when its Uninstall is pressed: removing Vellum deletes their programs
  const [vellumHas, setVellumHas] = useState(null);
  const picker = useRef(null);
  const [sleepFile, setSleepFile] = useState(null);
  const pressSleep = useRef(null);
  // the sleep screen as the tablet last said (Default or Custom), or as a press here just left it
  const [sleepNow, setSleepNow] = useState(null);
  const sleepWord = sleepNow || sys.sleepscreen;
  const then = (p) => p.finally(onLinks);
  // a tool whose output is worth reading opens it when done
  const tool = (action, title, confirmed) => () => then((confirmed ? apiService.runConfirmedTabletAction(id, action) : apiService.runTabletAction(id, action))
    .then((r) => { setOutput({ title, result: r }); return { done: `${title}: done`, sub: "Its output is open." }; }));

  // after a software update: what it undid set up again, on the owner's press only. The patches first, then the
  // mod installer's system files, then the cloud proxy, whose installer restarts the app and so loads them
  const changed = link.softwareChanged;
  const slotOnly = !!changed?.slotFrom && changed.from === changed.to;
  const vellum = sys.vellum === "yes";
  const reconnectSteps = changed ? [
    changed.left.includes("patches") && "Writing the patches",
    vellum && "Putting back the mods' system files",
    changed.left.includes("proxy") ? "Setting up the cloud proxy" : "Restarting its app",
  ].filter(Boolean) : ["Setting up the cloud proxy"];
  const reconnect = (report) => then((async () => {
    const left = changed?.left || ["proxy"];
    let at = 0;
    if (left.includes("patches")) { report(at++); await act(id, "install-patches", true); }
    if (changed && vellum) { report(at++); await act(id, "vellum-reenable"); }
    report(at);
    // after an update the proxy is replaced; otherwise only a proxy changed on the tablet is
    await (left.includes("proxy") ? act(id, "reapply", !!changed || link.pieces?.proxy?.state === "changed") : act(id, "restart"));
    return { done: "Reconnected", sub: "The link to this server, the patches and the mods are set up again." };
  })());
  const reconnectSpec = {
    title: slotOnly ? `Reconnect ${name}?` : changed ? `Reconnect after the update to ${changed.to}?` : `Reconnect ${name}?`,
    does: slotOnly ? "It started from the standby partition, which has none of the link to this server." : "Sets up the link to this server, the patches and the mods again.",
    tablet: restarts(name), restart: true, go: "Reconnect", steps: reconnectSteps, run: reconnect,
  };

  // the patches: written, then the app restarted to load them; on untested software one run installs, restarts,
  // checks, and puts back what did not work
  const installPatches = (replace, anyway) => then((anyway ? act(id, "install-patches", replace, true) : act(id, "install-patches", replace).then(() => act(id, "restart"))).then(() => ({})));
  const installPiece = (p) => (replace, anyway) => then(act(id, p.action, replace, anyway).then(() => ({})));
  const repair = (client) => () => then(apiService.repairTabletConfig(id, client).then(() => ({})));
  // Update all: every installed extra with an update, the app restarted once by the last (triple-tap, by its own
  // install, never restarts it, so it goes first)
  const updateAll = (report) => then((async () => {
    const order = [...updatable.filter((p) => p.field === "tripletap"), ...updatable.filter((p) => p.field !== "tripletap")];
    for (const [i, p] of order.entries()) {
      report(i, (i / order.length) * 100);
      await act(id, p.action, false, false, i < order.length - 1);
    }
    return { done: `Updated ${order.map((p) => p.name).join(", ")}` };
  })());

  // a health fix is never run from the check: it brings the section with its row into view, or opens Overview for
  // Link again
  const history = useHistory();
  // the open folder: the kit's own choice (the first that needs the person) until a health fix names one
  const [chosen, setChosen] = useState(undefined);
  const goFix = (place) => {
    if (!place) { history.push(tabletPath(id)); return; }
    const to = place === "cloud" ? "tools-link" : document.getElementById("tools-off") ? "tools-off" : "tools-extras";
    setChosen(to);
    setTimeout(() => document.getElementById(to)?.scrollIntoView({ behavior: "smooth", block: "start" }), 0);
  };

  const iface = interfaceRows(link);
  const ui = iface.find((r) => r.name === "reMarkable UI");
  const mods = iface.find((r) => r.name === "Mods");
  const table = iface.find((r) => r.name === "Hashtable");
  const vellumRow = iface.find((r) => r.name === "Vellum");
  const unreachable = link.reach === "unreachable";

  // each folder's line and whether it needs the person, from the rows inside it
  const patchesPiece = link.pieces?.patches;
  const linkNeeds = !!changed || patchesPiece?.state === "changed" || !!patchesPiece?.repair;
  const linkLine = changed ? "Reconnect: the link to this server is gone"
    : [`Syncing ${sync[1].toLowerCase()}`, patchesPiece && pieceMark(patchesPiece)[1] && `patches ${pieceMark(patchesPiece)[1].toLowerCase()}`].filter(Boolean).join(", ");
  const added = offered.filter((p) => pieces[p.field] && pieces[p.field].state && pieces[p.field].state !== "none").length;
  const extrasNeeds = updatable.length > 0 || offered.some((p) => pieces[p.field]?.repair);
  const extrasLine = !offered.length ? "None offered here" : [`${added} added`, updatable.length && `${updatable.length} to update`].filter(Boolean).join(", ");
  const offWhat = [ui?.word === "Stopped" && "its app is stopped", table && table.tone === "bad" && "the mods' index", vellumRow?.word === "Upgrade" && "the mod installer"].filter(Boolean);
  const showOff = current && (sys.mods || sys.xovi === "yes" || sys.qrr === "yes" || vellum);
  const needs = (yes) => (yes ? { mood: "warn", word: "Needs you" } : {});

  return (
    <div className="tools-tab">
      {!current && <Notice kind="warn">The link software on {name} is older than this server&apos;s. Update it on Overview; until then the actions here wait.</Notice>}
      {unreachable && <Notice kind="info" icon="moon"><b>{name} is away.</b> What needs the tablet works once it answers again.</Notice>}

      {current && <Health device={device} busy={busy} onGo={goFix} />}

      <Folds open={chosen} onOpen={setChosen} items={[
        { id: "tools-link", icon: "cloud", title: "Link to this server", sub: linkLine, ...needs(linkNeeds), children: (<>
        <Row icon="cloud" title="Syncing" meta={<Mark tone={sync[0]}>{sync[1]}</Mark>}>
          <Action confirm={false} spec={{ title: "Sync now", go: "Sync now", steps: ["Asking it to sync"], run: () => apiService.syncDevice(id).then(() => ({ done: `${name} syncs now` })) }}>
            {(press) => <Button small disabled={busy} onClick={press}>Sync now</Button>}
          </Action>
        </Row>
        <Row icon="refresh" title="Reconnect" className={changed ? "tools-needs" : undefined}
          sub={changed ? (slotOnly ? "It started from the standby partition, which has none of the link to this server." : `Its update to ${changed.to} removed the link to this server.`) : ""}
          meta={changed ? <Mark tone="warn">Needed</Mark> : null}>
          {current && (
            <Action spec={reconnectSpec}>{(press) => <Button small variant={changed ? "primary" : undefined} disabled={busy} onClick={press}>Reconnect</Button>}</Action>
          )}
        </Row>
        <Piece icon="layers" title="Home cloud patches" name={name} busy={busy} piece={link.pieces?.patches} current="Reinstall"
          untested={link.tested === false && link.anyway ? link.version : undefined} tried={link.tries?.patches}
          extra={link.tested === false ? misfit(link) : ""} config={configs.homecloud}
          repair={current ? repair("homecloud") : undefined}
          run={current && (link.tested !== false || link.anyway) ? installPatches : undefined} />
        {link.pieces?.proxy?.tool && (
          <Row icon="link" title="Cloud proxy" sub={[link.pieces.proxy.installed && `Version ${link.pieces.proxy.installed}.`, rustTool(link.pieces.proxy), link.pieces.proxy.repair ? "A software update took its system files: Reconnect puts them back." : ""].filter(Boolean).join(" ")} meta={<Mark tone={pieceMark(link.pieces.proxy)[0]}>{pieceMark(link.pieces.proxy)[1]}</Mark>} />
        )}
        </>) },
        { id: "tools-extras", icon: "box", title: "Server packages", sub: extrasLine, ...needs(extrasNeeds), children: (<>
        {offered.map((p) => {
          const piece = pieces[p.field];
          const untried = p.tried && link.tested === false;
          // the Rust triple-tap's own uninstall takes it off; the shell one has none
          const removeAs = p.remove && (!p.rust || piece?.tool) ? p.remove : undefined;
          const extra = [
            p.rust ? rustTool(piece) : "",
            untried && !link.anyway ? `Not tested on ${link.version}.` : "",
            p.field === "converter" && piece && piece.state !== "none" && sys.webui === "false" ? "Needs the USB web interface on, in its Storage settings." : "",
            p.field === "tailscale" && piece?.state === "changed" ? "Vellum's Tailscale runs now; Reinstall puts this server's own in its place, on the same sign-in." : "",
          ].filter(Boolean).join(" ");
          return (
            <Piece key={p.field} icon={{ tripletap: "tripletap", obsidian: "rmobsidian", paprika: "rmpaprika", converter: "rmfakecloud", tailscale: "link" }[p.field]} title={p.name} name={name} busy={busy}
              piece={piece} extra={extra} optional config={p.client ? configs[p.client] : undefined} does={p.does} removeDoes={p.removeDoes} calm={p.calm}
              untested={untried && link.anyway ? link.version : undefined} tried={link.tries?.[p.field]}
              repair={current && p.client ? repair(p.client) : undefined} device={id} client={p.client} queueAs={p.action} removeAs={removeAs}
              remove={current && removeAs ? () => then(act(id, removeAs).then(() => ({}))) : undefined}
              run={current && !(untried && !link.anyway) ? installPiece(p) : undefined} />
          );
        })}
        {!modsSetUp(link) && (
          <Row icon="box" title="Mods" meta={<Mark tone="unknown">Not set up</Mark>}>
            <a className="btn small" href="https://github.com/vellum-dev/vellum#installation-and-usage" target="_blank" rel="noopener noreferrer">How to set up</a>
          </Row>
        )}
        {current && updatable.length > 0 && link.tested !== false && (
          <Row title={`${updatable.length === 1 ? "1 update" : `${updatable.length} updates`} for server packages`} sub={updatable.map((p) => p.name).join(", ")} className="tools-updateall">
            <Action spec={{ title: "Update all server packages?", does: `Updates ${updatable.map((p) => `${p.name} ${pieces[p.field].installed ? `${pieces[p.field].installed} ` : ""}to ${pieces[p.field].pinned}`).join(", ")}.`, tablet: restarts(name, ", after the last"), restart: true, go: "Update all", steps: updatable.map((p) => `Updating ${p.name}`), run: updateAll }}>
              {(press) => <Button small disabled={busy} onClick={press}>Update all</Button>}
            </Action>
          </Row>
        )}
        </>) },
        { id: "tools-tablet", icon: "tablet", title: "On the tablet", children: (<>
        {current && <KeepAwake device={device} link={link} busy={busy} name={name} />}
        {current && (
          <Row icon="sleep" title="Sleep screen" meta={sleepWord ? <Mark tone={sleepWord === "custom" ? "good" : "unknown"}>{sleepWord === "custom" ? "Custom" : "Default"}</Mark> : null}>
            {sleepWord !== "default" && (
              <Action spec={{ title: "Reset the sleep screen?", does: "Your picture goes; the tablet's own comes back.", tablet: restarts(name), restart: true, go: "Reset", run: () => then(act(id, "sleep-screen-reset").then(() => { setSleepNow("default"); return { done: "Sleep screen reset" }; })), waitOn: { device: id, action: "sleep-screen-reset", args: {} } }}>
                {(press) => <Button small disabled={busy} onClick={press}>Reset</Button>}
              </Action>
            )}
            <Action spec={{ title: "Use this sleep screen?", does: sleepFile ? `${sleepFile.name} shows while it sleeps.` : "", tablet: restarts(name), restart: true, go: "Use it", run: () => then(tabletWork(apiService.setSleepScreen(id, sleepFile)).then(() => { setSleepNow("custom"); return { done: "Sleep screen set" }; })) }}>
              {(press) => { pressSleep.current = press; return <Button small disabled={busy} onClick={() => picker.current?.click()}>Choose</Button>; }}
            </Action>
            <input ref={picker} type="file" accept="image/png" hidden aria-label="Sleep screen picture"
              onChange={(e) => {
                const f = e.target.files?.[0];
                e.target.value = "";
                if (!f) return;
                if (f.type !== "image/png") { toast.error("Choose a PNG picture."); return; }
                setSleepFile(f);
                setTimeout(() => pressSleep.current?.(), 0);
              }} />
          </Row>
        )}
        <Row icon="gear" title="Configuration" sub={link.tested === false ? `Not tested on ${link.version}.` : ""}>
          <Button small disabled={busy || !current || link.tested === false} onClick={() => setConfiguring(true)}>Open</Button>
        </Row>
        <Row icon="folder" title="File Browser">
          <Button small disabled={busy || !current} onClick={() => setBrowsing(true)}>Open</Button>
        </Row>
        </>) },
        showOff && { id: "tools-off", icon: "wrench", title: "When something is off", sub: offWhat.length ? `Look at ${offWhat.join(", ")}` : "Nothing needs you", ...needs(offWhat.length > 0), children: (<>
            {ui && (
              <Row title="reMarkable UI" sub={ui.tone === "bad" ? ui.desc : ""} meta={<Mark tone={ui.tone}>{ui.word}</Mark>}>
                <Action spec={{ title: `Restart ${name}'s app?`, does: "Its app starts again, with the mods.", tablet: "The screen goes blank for about 20 seconds.", restart: true, go: "Restart", run: () => then(act(id, "restart").then(() => ({ done: "Its app restarted" }))), waitOn: { device: id, action: "restart", args: {} } }}>
                  {(press) => <Button small disabled={busy} onClick={press}>Restart</Button>}
                </Action>
              </Row>
            )}
            {mods && (
              <Row title="Mods" sub={sys.mods === "yes" ? "" : mods.desc} meta={<Mark tone={mods.tone}>{mods.word}</Mark>}>
                {sys.mods === "yes" && (
                  <Action spec={{ title: "Run without mods?", does: "Its app starts without them until its next restart.", tablet: "The screen goes blank for about 20 seconds.", restart: true, go: "Run without", run: () => then(act(id, "stock-start").then(() => ({ done: "It runs without the mods" }))) }}>
                    {(press) => <Button small disabled={busy} onClick={press}>Stop</Button>}
                  </Action>
                )}
              </Row>
            )}
            {table && (
              <Row title="Hashtable" sub={["warn", "bad"].includes(table.tone) ? table.desc : ""} meta={<Mark tone={table.tone}>{table.word}</Mark>}>
                <Action spec={{ title: "Rebuild the mods' index?", does: "The patches find the app's files through it.", tablet: `${name} asks for its passcode: type it there. Then it restarts its app.`, restart: true, go: "Rebuild", run: tool("rebuild-hashtable", "Index rebuilt"), waitOn: { device: id, action: "rebuild-hashtable", args: {} } }}>
                  {(press) => <Button small disabled={busy} onClick={press}>Rebuild</Button>}
                </Action>
              </Row>
            )}
            {vellum && (
              <Row title="System partition mods">
                <Action spec={{ title: "Set up the mods' system files again?", does: "Puts back what the mods keep outside your files, such as Tailscale.", tablet: "No restart. Under a minute.", go: "Set up again", run: tool("vellum-reenable", "Mods' system files"), waitOn: { device: id, action: "vellum-reenable", args: {} } }}>
                  {(press) => <Button small disabled={busy} onClick={press}>Re-enable</Button>}
                </Action>
              </Row>
            )}
            {vellum && (
              <Row title="Check OS">
                <Button small disabled={busy} onClick={() => setChecking(true)}>Check</Button>
              </Row>
            )}
            {sys.xovi === "yes" && (
              <Row title="xovi-extensions">
                <Action spec={{ title: "Collect what the mods print?", does: "Its app runs 30 seconds with the mods' messages on.", tablet: restarts(name, ", twice"), restart: true, go: "Collect", steps: ["Collecting for 30 seconds"], run: tool("xovi-debug", "What the mods printed") }}>
                  {(press) => <Button small disabled={busy} onClick={press}>Debug</Button>}
                </Action>
              </Row>
            )}
            {vellumRow && (
              <Row title="Vellum" sub={vellumRow.word === "Upgrade" ? vellumRow.desc : ""} meta={<Mark tone={vellumRow.tone}>{vellumRow.word}</Mark>}>
                <Action spec={{
                  title: "Remove the mod installer?",
                  does: removeMods
                    ? `Vellum and every package it installed go, with their settings and data: ${vellumHas?.length ? vellumHas.join(", ") : "xovi and AppLoad among them"}.`
                    : `Vellum's folder goes, and with it the program of every package it installed there${vellumHas?.length ? `: ${vellumHas.join(", ")}` : ""}. Those stop working; xovi and its extensions stay.`,
                  tablet: removeMods ? restarts(name) : "No restart.", restart: removeMods, danger: true, go: removeMods ? "Remove Vellum and its mods" : "Remove Vellum",
                  extra: <label className="tools-also"><Check checked={removeMods} onChange={setRemoveMods} label="Remove the mods too" /> Remove the mods too</label>,
                  run: tool(removeMods ? "vellum-uninstall-all" : "vellum-uninstall", removeMods ? "Vellum and its mods removed" : "Vellum removed", true),
                  // queued as the tick says when the dialog's button is pressed; the kit names it as confirmed
                  waitOn: { device: id, action: removeMods ? "vellum-uninstall-all" : "vellum-uninstall", args: {} },
                }}>
                  {(press) => <Button small disabled={busy} onClick={() => {
                    setRemoveMods(false);
                    setVellumHas(null);
                    // read only where mods are added on this server: elsewhere it has no list of the tablet's packages
                    apiService.mods().then((m) => m.added && apiService.modsTablet(id))
                      .then((t) => t && setVellumHas((t.rows || []).filter((m) => m.installed && m.source !== "homecloud").map((m) => m.title || m.name))).catch(() => {});
                    press();
                  }}>Uninstall</Button>}
                </Action>
              </Row>
            )}
            {sys.vellum === "no" && current && (
              <Row title="Vellum" sub="The mod installer is not on the tablet." meta={<Mark tone="unknown">Not installed</Mark>}>
                <Action spec={{
                  title: "Install Vellum?",
                  does: "Vellum, the mod installer, goes on the tablet with its own installer, the release this server pins: apk, Vellum and Vellum's key from GitHub, each checked against a sum it pins. It installs no mods and starts nothing.",
                  tablet: "No restart. The tablet's app keeps running.", go: "Install Vellum", steps: ["Installing Vellum"],
                  run: tool("vellum-install", "Vellum installed", true),
                  waitOn: { device: id, action: "vellum-install", args: {} },
                }}>
                  {(press) => <Button small variant="primary" disabled={busy} onClick={press}>Install</Button>}
                </Action>
              </Row>
            )}
        </>) },
        // the tablet itself: its name, its link, its pairing, as on its own Manage page
        { id: "tools-manage", icon: "user", title: "This tablet", children: (
          <Manage device={device} admin={admin} link={link} busy={busy} name={name} onLinks={onLinks} onChanged={onChanged} onUnpaired={onUnpaired} onRelink={onRelink} inFolder />
        ) },
      ].filter(Boolean)} />

      {browsing && <TabletFiles device={id} name={name} onClose={() => setBrowsing(false)} />}
      {configuring && <TabletConfig device={id} name={name} onClose={() => setConfiguring(false)} onDone={onLinks} />}
      {checking && <CheckSoftware device={id} now={sys.os} onClose={() => setChecking(false)} />}
      {output && <OutputDialog title={output.title} result={output.result} onClose={() => setOutput(null)} />}
    </div>
  );
}

export const Tools = ToolsTab;
export const Cloud = ToolsTab;
export const Interface = ToolsTab;
