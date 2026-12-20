// A tablet's Overview tab (docs/design/spec.html, Tablet): what needs you on this tablet, each with its fix. The cards
// that say how it is follow, in Cards.jsx. It reads only what the server already holds.
import { useCallback, useEffect, useState } from "react";
import { Link } from "react-router-dom";
import { needs as readNeeds, sitePath } from "../../services/tablet.api";
import { Group, Label, Row } from "../../ui/kit";

// Where a fix that changes the tablet is pressed: on the page that asks for it, never from here without its dialog.
const FIX_PLACE = { reapply: "cloud", relink: "", "repair-config": "cloud", backup: "backups" };

// What needs this tablet when the server has no Needs you route yet: the same items, from what the page has.
function fromLink(device, link) {
  const out = [];
  if (link?.softwareChanged) {
    out.push({ id: `software:${device}`, kind: "software", title: "Stopped syncing after its software update",
      why: `Its update to ${link.softwareChanged.to || link.version} removed the link to this server. Reconnect sets it up again.`,
      fix: { action: "reapply", label: "Reconnect" } });
  }
  return out;
}

// `own`: items the page adds, each { id, title, why, button }; `onRelink` presses Link again for the server's item.
export default function NeedsYou({ device, link, onGo, own = [], onRelink }) {
  const id = device.id;
  const [items, setItems] = useState(null);

  const load = useCallback(() => {
    readNeeds()
      .then((all) => setItems((all || []).filter((n) => n.tabletId === id)))
      .catch(() => setItems(fromLink(id, link)));
  }, [id, link]);
  useEffect(() => {
    load();
    const changed = () => load();
    window.addEventListener("rmfakecloud:changed", changed);
    return () => window.removeEventListener("rmfakecloud:changed", changed);
  }, [load]);

  const fix = (n) => {
    const f = n.fix || {};
    if (f.action === "relink" && onRelink) return <button type="button" className="btn small" onClick={onRelink}>{f.label}</button>;
    if (f.href && sitePath(f.href)) return <Link className="btn small" to={f.href}>{f.label}</Link>;
    if (f.action && Object.hasOwn(FIX_PLACE, f.action)) return <button type="button" className="btn small" onClick={() => onGo(FIX_PLACE[f.action])}>{f.label}</button>;
    return null;
  };

  return (
    <div className="tablet-overview">
      {(own.length > 0 || (items && items.length > 0)) && (
        <>
          <Label>Needs you</Label>
          <Group>
            {own.map((n) => <Row key={n.id} icon="alert" title={n.title} sub={n.why} keep data-need={n.id}>{n.button}</Row>)}
            {(items || []).filter((n) => !own.some((o) => o.id === n.kind)).map((n) => (
              <Row key={n.id} icon="alert" title={n.title} sub={n.why} keep>{fix(n)}</Row>
            ))}
          </Group>
        </>
      )}
    </div>
  );
}
