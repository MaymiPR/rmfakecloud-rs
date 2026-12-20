// What happened on a tablet (docs/design/spec.html, Tablet: Overview): its actions, syncs, backups, mods and software
// changes, newest first under a label per day, each with why. Read from GET /ui/api/tablets/{id}/events, 50 at a
// time; Show older reads the page before the oldest shown. The server keeps 90 days.
import { useCallback, useEffect, useRef, useState } from "react";
import { Button, Empty, Label, Row, Timeline } from "../../ui/kit";
import { events as readEvents } from "../../services/tablet.api";

const PAGE = 50;

// "Today", "Yesterday", or the date: "14 Dec", with the year when it is not this one
function dayOf(d, now = new Date()) {
  const start = (x) => new Date(x.getFullYear(), x.getMonth(), x.getDate()).getTime();
  const days = Math.round((start(now) - start(d)) / 86400000);
  if (days === 0) return "Today";
  if (days === 1) return "Yesterday";
  return d.toLocaleDateString(undefined, { day: "numeric", month: "short", year: d.getFullYear() === now.getFullYear() ? undefined : "numeric" });
}

// the events grouped by day, in the order they came (newest first)
export function byDay(list, now = new Date()) {
  const days = [];
  for (const [i, e] of list.entries()) {
    const d = new Date(e.at);
    if (Number.isNaN(d.getTime())) continue;
    const day = dayOf(d, now);
    if (!days.length || days[days.length - 1].day !== day) days.push({ day, items: [] });
    days[days.length - 1].items.push({
      key: `${e.at}-${i}`, when: d.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" }),
      mood: ["ok", "warn", "bad"].includes(e.mood) ? e.mood : undefined, title: e.title, sub: e.cause, details: e.details || "",
    });
  }
  return days;
}

export default function WhatHappened({ device }) {
  const id = device.id;
  const [list, setList] = useState(null);
  const [more, setMore] = useState(false);
  const [failed, setFailed] = useState("");
  const [reading, setReading] = useState(false);

  // pages read with Show older: kept when the newest page is read again
  const older = useRef(false);
  useEffect(() => { older.current = false; setList(null); }, [id]);
  const load = useCallback(() => {
    readEvents(id)
      .then((r) => {
        const first = r || [];
        const oldest = first.length ? first[first.length - 1].at : "";
        setList((l) => (older.current && l && oldest ? [...first, ...l.filter((e) => e.at < oldest)] : first));
        if (!older.current) setMore(first.length >= PAGE);
        setFailed("");
      })
      .catch((e) => { setList((l) => l || []); setFailed(e.message); });
  }, [id]);
  useEffect(() => {
    load();
    window.addEventListener("rmfakecloud:changed", load);
    return () => window.removeEventListener("rmfakecloud:changed", load);
  }, [load]);

  const showOlder = () => {
    const last = list[list.length - 1];
    older.current = true;
    setReading(true);
    readEvents(id, last.at)
      .then((r) => { setList((l) => [...l, ...(r || [])]); setMore((r || []).length >= PAGE); })
      .catch((e) => setFailed(e.message))
      .finally(() => setReading(false));
  };

  // Search's Log opens the Overview at #log: there once the list is drawn
  const shown = !!list;
  useEffect(() => {
    if (shown && window.location.hash === "#log") document.getElementById("log")?.scrollIntoView();
  }, [shown]);

  if (!list) return null;
  return (
    <div className="what-happened" id="log">
      <Label>Log</Label>
      {list.length === 0 ? (
        <div className="k-group">
          <Empty icon="history" title={failed ? "Could not read the log" : "Nothing yet"}>
            {failed || "Its actions, syncs, backups, mods and software changes show here as they happen."}
          </Empty>
        </div>
      ) : (
        <Timeline days={byDay(list)} label="Log">
          <Row title="" sub={failed ? `Could not read more: ${failed}` : "Kept 90 days."} keep>
            {more && <Button small variant="quiet" disabled={reading} onClick={showOlder}>Show older</Button>}
          </Row>
        </Timeline>
      )}
    </div>
  );
}
