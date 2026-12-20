import { useEffect, useState } from "react";
import { Details } from "./kit";

// Short messages in the corner. `toast.success("Renamed")`, `toast.error("...")`. A message goes after 3.5 seconds; a
// failure stays until it is closed, so it is not missed (docs/design/spec.html, Toast).
let listeners = [];
let items = [];
let next = 1;

function push(text, kind, details) {
  const item = { id: next++, text: String(text), kind, details: details || "" };
  items = [...items, item].slice(-4);
  listeners.forEach((l) => l(items));
  if (kind !== "error") setTimeout(() => close(item.id), 3500);
}

function close(id) {
  items = items.filter((i) => i.id !== id);
  listeners.forEach((l) => l(items));
}

export const toast = {
  success: (t) => push(t, "info"),
  info: (t) => push(t, "info"),
  // a failure says what failed and what to do; what the tablet or the system said, raw, folds under Details. It comes
  // as the second argument, or from the error whose sentence the text carries (`toast.error(reason(e))`)
  error: (t, details) => push(t, "error", details ?? detailsOf(String(t))),
};

// The raw text the server gave beside its sentence, by that sentence: the last few errors read with `reason`.
let said = [];
const detailsOf = (text) => (said.find(([m]) => m && text.includes(m)) || [])[1];

// The text of whatever was thrown: an Error, a string, or a bare http status. An error with `details` (the server's
// raw text beside its plain sentence) is remembered, so a toast or a result line that shows the sentence can fold
// the details under it.
export const reason = (e) => {
  const text = (e && e.message) || (typeof e === "number" ? `the server answered ${e}` : String(e));
  if (e && e.details) said = [[text, String(e.details)], ...said.filter(([m]) => m !== text)].slice(0, 8);
  return text;
};

// The raw text kept with an error, for a Details fold, or "".
export const detailsFor = (e) => (e && e.details ? String(e.details) : "");

export function Toasts() {
  const [list, setList] = useState(items);
  useEffect(() => {
    listeners.push(setList);
    // a message raised while the page was first drawn came before this listened
    setList(items);
    return () => { listeners = listeners.filter((l) => l !== setList); };
  }, []);
  return (
    <div className="toasts" role="status" aria-live="polite">
      {list.map((t) => (
        <div key={t.id} className={`toast ${t.kind}`} role={t.kind === "error" ? "alert" : undefined}>
          <span>{t.text}{t.details && <Details text={t.details} />}</span>
          {t.kind === "error" && <button type="button" className="toast-close" onClick={() => close(t.id)}>Close</button>}
        </div>
      ))}
    </div>
  );
}
