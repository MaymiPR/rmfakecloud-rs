import { useEffect, useState } from "react";
import apiService from "../services/api.service";
import { Dialog, confirm } from "./Dialog";
import { Group, NavRow } from "./integration";
import { tabletWork } from "./tabletBusy";
import { toast, reason } from "./toast";

// a copy's name, xochitl.conf.20261217T165439Z.92184, as the time it was kept
const copyTime = (name) => {
  const m = /^xochitl\.conf\.(\d{4})(\d{2})(\d{2})T(\d{2})(\d{2})(\d{2})Z/.exec(name);
  return m ? new Date(Date.UTC(+m[1], m[2] - 1, +m[3], +m[4], +m[5], +m[6])).toLocaleString() : name;
};

// a setting that is on or off, shown as a switch
const isSwitch = (v) => v === "true" || v === "false";

// The tablet's settings (xochitl.conf), listed by section with their values and a search: one changed at a time, or
// all put back from a copy kept before a change: Earlier settings is a folder row that opens to the copies, newest first. Secrets (tokens, passwords, e-mail addresses) are never shown or
// changed. Each change restarts the interface, so each is asked first.
export default function TabletConfig({ device, name, onClose, onDone }) {
  const [conf, setConf] = useState(null);
  const [error, setError] = useState(null);
  const [find, setFind] = useState("");
  const [editing, setEditing] = useState(null);
  const [value, setValue] = useState("");
  // the copies' list is open in place of the settings
  const [earlier, setEarlier] = useState(false);
  const [working, setWorking] = useState(false);

  const load = () => apiService.tabletConfig(device)
    .then(setConf)
    .catch((e) => setError(reason(e)));
  useEffect(() => { load(); }, [device]); // eslint-disable-line react-hooks/exhaustive-deps

  const run = (promise, done) => {
    setWorking(true);
    tabletWork(promise)
      .then((r) => { toast.success(r.mods === false ? `${done}; the mods did not load` : done); setEditing(null); onDone(); return load(); })
      .catch((e) => toast.error(`Could not change the settings: ${reason(e)}`))
      .finally(() => setWorking(false));
  };
  const set = async (section, key, to) => {
    if (!await confirm({ title: `Set ${key}?`, text: `Restarts ${name}'s interface to read it. A copy of the settings is kept first.`, action: "Set and restart" })) return;
    run(apiService.setTabletConfig(device, section, key, to), `${key} set`);
  };
  const putBack = async (copy) => {
    if (!await confirm({ title: "Put back these settings?", text: `Replaces all of ${name}'s settings with the copy from ${copyTime(copy)} and restarts its interface. The settings as they are now are kept as a copy first.`, action: "Put back and restart", danger: true })) return;
    run(apiService.restoreTabletConfig(device, copy), "Settings put back");
  };
  const edit = (id, v) => { setEditing(id); setValue(v ?? ""); };

  const f = find.trim().toLowerCase();
  const sections = (conf?.sections || [])
    .map((s) => ({ ...s, settings: s.settings.filter((t) => !f || t.key.toLowerCase().includes(f) || (t.value || "").toLowerCase().includes(f) || s.name.toLowerCase().includes(f)) }))
    .filter((s) => s.settings.length > 0);

  const copies = conf?.copies || [];
  return (
    <Dialog title={earlier ? "Earlier settings" : "Settings"} onClose={onClose}
      footer={<>{earlier && <button type="button" className="btn" onClick={() => setEarlier(false)}>Back</button>}<button type="button" className="btn" onClick={onClose}>Close</button></>}>
      {error && <p className="sheet-text">{error}</p>}
      {!conf && !error && <p className="sheet-text">Reading the tablet's settings…</p>}
      {conf && earlier && (
        <ul className="backup-list" aria-label="Earlier settings">
          {copies.map((c) => (
            <li key={c}>
              <span><strong>{copyTime(c)}</strong></span>
              <button type="button" className="btn small" disabled={working} onClick={() => putBack(c)}>Put back</button>
            </li>
          ))}
        </ul>
      )}
      {conf && !earlier && (
        <>
          <input type="search" className="conf-find" aria-label="Find a setting" placeholder="Find a setting" value={find} onChange={(e) => setFind(e.target.value)} />
          <div className="conf-list">
            {sections.length === 0 && <p className="muted">No setting matches.</p>}
            {sections.map((s) => (
              <section key={s.name} aria-label={s.name}>
                <h3>{s.name}</h3>
                <ul className="backup-list">
                  {s.settings.map((t) => {
                    const id = `${s.name}/${t.key}`;
                    if (t.hidden) {
                      return <li key={id}><span><strong>{t.key}</strong><small>Hidden</small></span></li>;
                    }
                    if (isSwitch(t.value)) {
                      return (
                        <li key={id}>
                          <span><strong>{t.key}</strong></span>
                          <input type="checkbox" className="ob-switch" role="switch" aria-label={t.key} checked={t.value === "true"} disabled={working}
                            onChange={(e) => set(s.name, t.key, e.target.checked ? "true" : "false")} />
                        </li>
                      );
                    }
                    if (editing === id) {
                      return (
                        <li key={id}>
                          <div className="conf-edit" role="group" aria-label={t.key}>
                            <strong>{t.key}</strong>
                            <input type="text" aria-label="Value" value={value} autoFocus maxLength={300} spellCheck="false" autoComplete="off" disabled={working} onChange={(e) => setValue(e.target.value)}
                              onKeyDown={(e) => { if (e.key === "Enter") { e.preventDefault(); if (value !== t.value) set(s.name, t.key, value); } }} />
                            <button type="button" className="btn small quiet" onClick={() => setEditing(null)}>Cancel</button>
                            <button type="button" className="btn small primary" disabled={working || value === t.value} onClick={() => set(s.name, t.key, value)}>Set</button>
                          </div>
                        </li>
                      );
                    }
                    return (
                      <li key={id}>
                        <span><strong>{t.key}</strong><small>{t.value === "" ? "Empty" : t.value}</small></span>
                        <button type="button" className="btn small quiet" disabled={working} onClick={() => edit(id, t.value)}>Change</button>
                      </li>
                    );
                  })}
                </ul>
              </section>
            ))}
          </div>
          {copies.length > 0 && (
            <div className="conf-copies">
              <Group>
                <NavRow icon="ccw" name="Earlier settings" desc={`${copies.length} kept, the newest from ${copyTime(copies[0])}.`} onOpen={() => setEarlier(true)} />
              </Group>
            </div>
          )}
        </>
      )}
    </Dialog>
  );
}
