// Glance (docs/design/glance.html): one phone screen for the tablet picked last, to save to the home screen. How it
// is in one line, what needs you with the way to its fix, four facts, Back up now and the last three things that
// happened. It reads what the server already holds; every change goes through its own page or its dialog.
import { useCallback, useEffect, useState } from "react";
import { Link } from "react-router-dom";
import apiService from "../../services/api.service";
import { events as readEvents, needs as readNeeds, sitePath } from "../../services/tablet.api";
import { useAuthState } from "../../common/useAuthContext";
import { Action } from "../../ui/action";
import { Chips, Facts, Group, Label, Row, Timeline } from "../../ui/kit";
import { useReadiness } from "../../ui/readiness";
import { lastTablet, rememberTablet, SLUG_OF, tabletPath } from "../../routes";
import { byDay } from "./WhatHappened";
import { nameOf, status } from "./shared";
import { ago } from "../../ui/time";

// where a fix is pressed: on the page that asks for it, with its dialog
const FIX_PLACE = { reapply: "cloud", relink: "", "repair-config": "cloud", backup: "backups" };

export default function Glance() {
  const { state: { user } } = useAuthState();
  const admin = !!user && !!user.Roles && user.Roles[0] === "Admin";
  const [devices, setDevices] = useState(null);
  const [links, setLinks] = useState({});
  const [id, setId] = useState("");
  const [needs, setNeeds] = useState([]);
  const [happened, setHappened] = useState([]);

  useEffect(() => {
    apiService.listDevices().then((l) => {
      const list = l || [];
      setDevices(list);
      const ids = list.map((d) => d.id);
      setId(ids.includes(lastTablet()) ? lastTablet() : ids[0] || "");
    }).catch(() => setDevices([]));
    if (admin) apiService.listTabletLinks().then((r) => setLinks(Object.fromEntries((r?.links || []).filter((l) => l.linked && !l.unpaired).map((l) => [l.device, l])))).catch(() => {});
  }, [admin]);

  const link = links[id];
  const load = useCallback(() => {
    if (!id) return;
    readNeeds().then((all) => setNeeds((all || []).filter((n) => n.tabletId === id))).catch(() => setNeeds([]));
    if (admin && link) readEvents(id, undefined, 3).then((r) => setHappened(r || [])).catch(() => setHappened([]));
  }, [id, admin, link]);
  useEffect(() => {
    load();
    window.addEventListener("rmfakecloud:changed", load);
    return () => window.removeEventListener("rmfakecloud:changed", load);
  }, [load]);
  const ready = useReadiness(admin && link ? id : "");

  if (!devices) return <main className="gl" id="main" />;
  const device = devices.find((d) => d.id === id);
  if (!device) {
    return (
      <main className="gl" id="main">
        <h1>Nothing is paired yet</h1>
        <p className="muted">Pair a tablet first, then this page shows it.</p>
        <Link className="btn primary" to="/settings/devices">Devices</Link>
      </main>
    );
  }
  const name = nameOf(device);
  const sync = status(device);
  const away = ready && !ready.reachable;
  const mood = needs.length ? "need" : away ? "" : "ok";
  const head = needs.length ? `${needs.length} ${needs.length === 1 ? "thing needs" : "things need"} you`
    : away ? "Asleep or away" : "All is well";
  const sub = needs.length ? "Each has its fix below." : away ? "It syncs and backs up by itself when it is back." : ready?.reason || sync.title;
  const choose = (v) => { rememberTablet(v); setId(v); setHappened([]); };
  const fix = (n) => {
    const f = n.fix || {};
    if (f.href && sitePath(f.href)) return <Link className="btn small" to={f.href}>{f.label}</Link>;
    if (f.action && Object.hasOwn(FIX_PLACE, f.action)) return <Link className="btn small" to={tabletPath(id, SLUG_OF[FIX_PLACE[f.action]] || FIX_PLACE[f.action])}>{f.label}</Link>;
    return null;
  };

  return (
    <main className="gl" id="main">
      <div className="gl-top">
        <h1>{name}</h1>
        <Link className="btn quiet small" to={tabletPath(id)}>Open the site</Link>
      </div>
      {devices.length > 1 && <Chips label="Tablet" value={id} onChange={choose} options={devices.map((d) => ({ value: d.id, label: nameOf(d) }))} />}
      <div className={`gl-state ${mood}`} role="status">
        <div className="big">{head}</div>
        <div className="muted">{sub}</div>
      </div>
      {needs.length > 0 && (
        <Group>{needs.map((n) => <Row key={n.id} icon="alert" title={n.title} sub={n.why} keep>{fix(n)}</Row>)}</Group>
      )}
      <Facts items={[
        ["Sync", sync.title],
        ["reMarkable OS", link?.version || "Not read yet"],
        ["Battery", ready?.battery ? `${ready.battery.percent}%${ready.battery.charging ? ", charging" : ""}` : "Not known"],
        ["Seen", ready?.lastSeen ? ago(ready.lastSeen) : sync.title],
      ]} />
      {admin && link && (
        <div className="gl-acts">
          <Action label="Back up now" spec={{
            title: `Back up ${name} now?`, does: "Copies its documents and settings to this server.", tablet: "No restart", go: "Back up",
            kind: "backup", run: async () => { await apiService.backupTablet(id); return { done: "Backup started", sub: "It runs on the server; Backups shows how far it is." }; },
          }} />
        </div>
      )}
      {happened.length > 0 && <><Label>Log</Label><Timeline days={byDay(happened)} label="Log" /></>}
      <p className="faint gl-foot">Add this page to your phone's home screen. It shows the tablet you picked last.</p>
    </main>
  );
}
