import { useCallback, useState } from "react";
import apiService from "../../services/api.service";
import useWhileVisible from "../../ui/useWhileVisible";
import { useLiveReload } from "../../ui/live";
import { Details, Group, Label, Row, Status } from "../../ui/kit";

// Below this much free space in the data folder, the server says so.
const LOW = 1024 ** 3;
const gb = (bytes) => `${(bytes / 1024 ** 3).toFixed(1)} GB`;

// What needs the administrator in the server's own health (GET /ui/api/admin/health), each one plain sentence with
// what the server recorded folded under Details; nothing when all is well.
export function problems(h) {
  const out = [];
  for (const l of h.loops || []) {
    if (l.panics > 0) {
      out.push({ key: `loop:${l.name}`, title: `The ${l.name} work stopped on an error`, sub: l.panics === 1 ? "Once; it went on by itself" : `${l.panics} times; it went on by itself`,
        details: l.lastPanic ? `${l.lastPanic.place} at ${l.lastPanic.at}` : "" });
    }
  }
  for (const k of h.kept || []) {
    out.push({ key: `kept:${k.file}`, title: "A file of the server could not be read", sub: k.aside ? `${k.file}, kept aside as ${k.aside}` : k.file, details: k.error || "" });
  }
  if (h.disk && typeof h.disk.free === "number" && h.disk.free < LOW) {
    out.push({ key: "disk", title: "Little free space left", sub: `${gb(h.disk.free)} free in the data folder`, details: "" });
  }
  for (const o of h.obsidian || []) {
    if (o.error) out.push({ key: `obsidian:${o.account}`, title: "Obsidian did not sync", sub: o.account, details: o.error });
  }
  return out;
}

// The server's block on a tablet's Overview, for an administrator: one line while all is well, a row per thing that
// needs attention otherwise.
export default function ServerHealth() {
  const [health, setHealth] = useState(null);
  const load = useCallback(() => apiService.serverHealth().then(setHealth).catch(() => setHealth(null)), []);
  useWhileVisible(load, 60000);
  useLiveReload(load);
  if (!health) return null;
  const list = problems(health);
  return (
    <div className="server-health">
      <Label>Server</Label>
      <Group>
        {list.length === 0 ? (
          <Row icon="gear" title="No problems" sub={health.disk ? `${gb(health.disk.free)} free` : ""} meta={<Status mood="ok">Online</Status>} />
        ) : list.map((p) => (
          <Row key={p.key} icon="alert" title={p.title} meta={<Status mood="warn">Needs you</Status>}
            sub={<>{p.sub}{p.details && <Details text={p.details} />}</>} />
        ))}
      </Group>
    </div>
  );
}
