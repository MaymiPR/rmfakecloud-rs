// The grey line under a linked tablet's name (docs/design/spec.html, Safe to do now?): whether now is a good time for
// changes, and if not, why and until when. Its full sentence is the server's reason, read aloud and shown on hover.
// Read every 30 seconds while the page is in view; the server keeps its read of the tablet for 20.
import { StatusDot } from "./kit";
import { useReadiness } from "./readiness";
import { ago } from "./time";

const time = (iso) => new Date(iso).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });

// the short line: [mood, what, ...details]
export function hintOf(r) {
  const battery = r.battery ? `battery ${r.battery.percent}%${r.battery.charging ? ", charging" : ""}` : "";
  const more = (...xs) => xs.filter(Boolean);
  if (r.busy) return ["busy", `${r.busy.what.charAt(0).toUpperCase()}${r.busy.what.slice(1)} runs`, ...more("changes wait until it ends")];
  if (!r.reachable) {
    if (/link again/i.test(r.reason)) return ["bad", "Needs Link again"];
    if (/asleep/i.test(r.reason)) return ["", "Asleep or away", ...more(r.lastSeen && `last seen ${ago(r.lastSeen)}`, "changes wait until it is back")];
    return ["warn", "Does not answer", "check it is on the same network"];
  }
  if (!r.goodTime) {
    const n = r.restarts?.count;
    return ["warn", n ? `Restarted ${n} times in ${r.restarts.windowMin} minutes` : "Not a good time",
      ...more(r.restarts?.nextOkAt && `restarts wait until ${time(r.restarts.nextOkAt)}`, battery)];
  }
  return ["ok", "Ready", ...more(battery)];
}

export default function TabletHint({ device }) {
  const r = useReadiness(device);
  if (!r || typeof r.reason !== "string") return null;
  const [mood, what, ...rest] = hintOf(r);
  return (
    <div className="tablet-hint" data-mood={mood || "away"} title={r.reason} aria-label={r.reason}>
      <StatusDot mood={mood} /><span>{what}</span>
      {rest.map((x) => <span key={x}>· {x}</span>)}
    </div>
  );
}
