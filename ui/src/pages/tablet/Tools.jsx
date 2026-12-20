// A tablet's Tools tab (docs/design/spec.html, Where every old page went: the device page's Cloud connection,
// Interface, Extras and Tools): the health check, the link to this server, the extras, what is on the tablet, what to
// try when something is off. Every action goes through the action pattern (ui/action.jsx) and says what the tablet
// will do. Rows are in reManager's manner and by its names: a name, one state word, one button.
import { useRef, useState } from "react";
import apiService from "../../services/api.service";
import { useHistory } from "react-router-dom";
import { tabletPath } from "../../routes";
import Health from "./Health";
import KeepAwake from "./KeepAwake";
import { Dialog } from "../../ui/Dialog";
import { toast, reason } from "../../ui/toast";
import TabletConfig from "../../ui/TabletConfig";
import TabletFiles from "../../ui/TabletFiles";
import { tabletWork } from "../../ui/tabletBusy";
import { Action } from "../../ui/action";
import { pieceMark } from "../../ui/PieceRow";
import ServerPackages, { Mark, Piece, restarts } from "./ServerPackages";
import { Button, Check, Folds, Group, Notice, Row } from "../../ui/kit";
import { Manage } from "./Manage";
import { interfaceRows, misfit, rustTool, tabletView } from "./shared";
import { useReadiness } from "../../ui/readiness";
import "./tools.css";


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
// The words are the Overview card's for the OS check.
const CHECKED = { works: ["good", "Supported"], other: ["warn", "Other version"], none: ["bad", "Not supported yet"], unknown: ["unknown", "Not known"] };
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

// The whole tab. `Cloud`, `Interface` and `Tools` below are the three older folders' addresses: each opens this tab.
function ToolsTab({ device, admin, link, busy, name, state, onLinks, onChanged, onUnpaired, onRelink }) {
  const id = device.id;
  const ready = useReadiness(id);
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
    changed.left.includes("proxy") ? "Setting up the cloud proxy" : "Restarting reMarkable UI",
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
  const repair = (client) => () => then(apiService.repairTabletConfig(id, client).then(() => ({})));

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
  // while an action holds the tablet, the fold says so rather than "Nothing needs you" beside its refusals
  const holds = ready?.busy?.what ? `${ready.busy.what.charAt(0).toUpperCase()}${ready.busy.what.slice(1)} runs now` : "";
  const offWhat = [ui?.word === "Stopped" && "reMarkable UI", table && table.tone === "bad" && "Hashtable", vellumRow?.word === "Upgrade" && "Vellum"].filter(Boolean);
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
          {current && !link.pieces?.proxy?.tool && (
            <Action spec={reconnectSpec}>{(press) => <Button small variant={changed ? "primary" : undefined} disabled={busy} onClick={press}>Reconnect</Button>}</Action>
          )}
        </Row>
        <Piece icon="layers" title="rmfakecloud-rs patches" name={name} busy={busy} piece={link.pieces?.patches} current="Reinstall"
          untested={link.tested === false && link.anyway ? link.version : undefined} tried={link.tries?.patches}
          extra={link.tested === false ? misfit(link) : ""} config={configs.homecloud}
          repair={current ? repair("homecloud") : undefined}
          run={current && (link.tested !== false || link.anyway) ? installPatches : undefined} />
        {link.pieces?.proxy?.tool && (
          <Row icon="link" title="Cloud proxy" sub={[link.pieces.proxy.installed && `Version ${link.pieces.proxy.installed}.`, rustTool(link.pieces.proxy, "rmfakecloud-proxy repair")].filter(Boolean).join(" ")} meta={<Mark tone={pieceMark(link.pieces.proxy)[0]}>{pieceMark(link.pieces.proxy)[1]}</Mark>} />
        )}
        </>) },
        { id: "tools-extras", icon: "box", title: "Server packages", sub: extrasLine, ...needs(extrasNeeds), children: (<>
        <ServerPackages device={id} link={link} name={name} busy={busy} onLinks={onLinks} place="tools" />
        </>) },
        { id: "tools-tablet", icon: "tablet", title: "On the tablet", children: (<>
        {current && <KeepAwake device={device} link={link} busy={busy} name={name} />}
        {current && (
          <Row icon="sleep" title="Sleep screen" meta={sleepWord ? <Mark tone={sleepWord === "custom" ? "good" : "unknown"}>{sleepWord === "custom" ? "Custom" : "Default"}</Mark> : null}>
            {sleepWord !== "default" && (
              <Action spec={{ title: "Reset sleep screen?", does: "Your picture goes; the tablet's own comes back.", tablet: restarts(name), restart: true, go: "Reset", run: () => then(act(id, "sleep-screen-reset").then(() => { setSleepNow("default"); return { done: "Sleep screen reset" }; })), waitOn: { device: id, action: "sleep-screen-reset", args: {} } }}>
                {(press) => <Button small disabled={busy} onClick={press}>Reset</Button>}
              </Action>
            )}
            <Action spec={{ title: "Choose sleep screen?", does: sleepFile ? `${sleepFile.name} shows while it sleeps.` : "", tablet: restarts(name), restart: true, go: "Choose", run: () => then(tabletWork(apiService.setSleepScreen(id, sleepFile)).then(() => { setSleepNow("custom"); return { done: "Sleep screen set" }; })) }}>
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
        showOff && { id: "tools-off", icon: "wrench", title: "When something is off", sub: offWhat.length ? `Look at ${offWhat.join(", ")}` : holds || "Nothing needs you", ...needs(offWhat.length > 0), children: (<>
            {ui && (
              <Row title="reMarkable UI" sub={ui.tone === "bad" ? ui.desc : ""} meta={<Mark tone={ui.tone}>{ui.word}</Mark>}>
                <Action spec={{ title: "Restart reMarkable UI?", does: "It starts again, with the mods.", tablet: "The screen goes blank for about 20 seconds.", restart: true, go: "Restart", run: () => then(act(id, "restart").then(() => ({ done: "reMarkable UI restarted" }))), waitOn: { device: id, action: "restart", args: {} } }}>
                  {(press) => <Button small disabled={busy} onClick={press}>Restart</Button>}
                </Action>
              </Row>
            )}
            {mods && (
              <Row title="Mods" sub={sys.mods === "yes" ? "" : mods.desc} meta={<Mark tone={mods.tone}>{mods.word}</Mark>}>
                {sys.mods === "yes" && (
                  <Action spec={{ title: "Stop mods?", does: "reMarkable UI starts without them until its next restart.", tablet: "The screen goes blank for about 20 seconds.", restart: true, go: "Stop", run: () => then(act(id, "stock-start").then(() => ({ done: "Mods stopped" }))) }}>
                    {(press) => <Button small disabled={busy} onClick={press}>Stop</Button>}
                  </Action>
                )}
              </Row>
            )}
            {table && (
              <Row title="Hashtable" sub={["warn", "bad"].includes(table.tone) ? table.desc : ""} meta={<Mark tone={table.tone}>{table.word}</Mark>}>
                <Action spec={{ title: "Rebuild Hashtable?", does: "The patches find reMarkable UI's files through it.", tablet: `${name} asks for its passcode: type it there. Then reMarkable UI restarts.`, restart: true, go: "Rebuild", run: tool("rebuild-hashtable", "Hashtable rebuilt"), waitOn: { device: id, action: "rebuild-hashtable", args: {} } }}>
                  {(press) => <Button small disabled={busy} onClick={press}>Rebuild</Button>}
                </Action>
              </Row>
            )}
            {vellum && (
              <Row title="System partition mods">
                <Action spec={{ title: "Re-enable system partition mods?", does: "Restores what the mods keep outside your files, such as Tailscale.", tablet: "No restart. Under a minute.", go: "Re-enable", run: tool("vellum-reenable", "System partition mods"), waitOn: { device: id, action: "vellum-reenable", args: {} } }}>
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
                <Action spec={{ title: "Debug xovi-extensions?", does: "reMarkable UI runs 30 seconds with the mods' messages on.", tablet: restarts(name, ", twice"), restart: true, go: "Debug", steps: ["Collecting for 30 seconds"], run: tool("xovi-debug", "xovi-extensions debug") }}>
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
        { id: "tools-manage", icon: "tablet", title: "This tablet", children: (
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
