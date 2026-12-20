// Search (docs/design/spec.html, Shell): one box for the tablets, connections, documents and mods by name,
// from GET /ui/api/find, and for the pages of this site, from the list below. Ctrl K or / opens it; the arrows move,
// Enter opens, Escape closes. Only a path of this site is opened.
import { useEffect, useRef, useState } from "react";
import { useHistory } from "react-router-dom";
import { find, sitePath } from "../services/tablet.api";
import Icon from "./Icon";

// the pages: [title, where, href, admin only]. Each opens the page that holds it today; tests/e2e/ui/shell.py opens
// every one and checks it lands there, so a page that moves without its entry fails the test.
const PAGES = [
  ["Tablet", "Page", "/tablet"],
  ["Documents", "Page", "/documents"],
  ["Trash", "Documents", "/trash"],
  ["Archive", "Documents", "/archive"],
  ["Activity", "Documents", "/activity"],
  ["Connections", "Page", "/connections"],
  ["Screen share", "Tablet", "/screenshare"],
  ["Mods", "Tablet", "/mods", true],
  ["Log", "Tablet · Overview", "/tablet#log"],
  ["Backups", "Tablet", "/tablet?tab=backups", true],
  ["reMarkable OS", "Tablet", "/tablet?tab=os", true],
  ["Tools", "Tablet", "/tablet?tab=tools", true],
  ["Settings", "Page", "/settings"],
  ["Devices and apps", "Settings", "/settings/devices"],
  ["Add a tablet", "Settings · Devices and apps", "/settings/devices"],
  ["Your account", "Settings", "/settings/account"],
  ["Change password", "Settings · Your account", "/settings/account"],
  ["Look", "Settings", "/settings"],
  ["Users", "Settings", "/settings/users", true],
  ["Server", "Settings", "/settings/server", true],
  ["Server updates", "Settings · Server", "/settings/server#updates", true],
  ["Server log", "Settings · Server", "/settings/server#log", true],
  ["Drawing pages", "Settings", "/settings/drawing", true],
  ["Fonts and templates", "Settings · Drawing pages", "/settings/drawing", true],
];
// the shortcut as the keyboard names it: Command on a Mac, Ctrl elsewhere (both open the box)
const MAC = /Mac|iPhone|iPad/.test(navigator.platform || navigator.userAgent);
const ICON = { tablet: "tablet", connection: "plug", mod: "box", document: "doc", folder: "folder", page: "right" };
const KIND = { tablet: "Tablet", connection: "Connection", mod: "Mod", document: "Document" };

// the pages whose title has every word of the query
export function pagesFor(q, admin) {
  const words = q.toLowerCase().split(/\s+/).filter(Boolean);
  if (!words.length) return [];
  return PAGES.filter(([title, , , only]) => (admin || !only) && words.every((w) => title.toLowerCase().includes(w)))
    .map(([title, sub, href]) => ({ kind: "page", title, sub, href }));
}

export default function FindAnything({ admin }) {
  const history = useHistory();
  const box = useRef(null);
  const input = useRef(null);
  const asked = useRef(0);
  const [q, setQ] = useState("");
  const [found, setFound] = useState([]);
  const [on, setOn] = useState(0);
  const [failed, setFailed] = useState("");
  // the box is in the page only while it is open
  const [shown, setShown] = useState(false);

  const open = () => { setQ(""); setFound([]); setOn(0); setFailed(""); setShown(true); };
  const close = () => setShown(false);
  useEffect(() => {
    if (!shown || !box.current) return;
    if (!box.current.open) box.current.showModal();
    input.current.focus();
  }, [shown]);
  useEffect(() => {
    const key = (e) => {
      const typing = /INPUT|TEXTAREA|SELECT/.test(document.activeElement?.tagName || "") || document.activeElement?.isContentEditable;
      if ((e.key === "k" && (e.ctrlKey || e.metaKey)) || (e.key === "/" && !typing && !e.ctrlKey && !e.metaKey && !e.altKey)) {
        e.preventDefault();
        open();
      }
    };
    window.addEventListener("keydown", key);
    return () => window.removeEventListener("keydown", key);
  }, []);

  // the server is asked once typing stops for 200 ms; an answer to an older query is dropped
  useEffect(() => {
    const n = ++asked.current;
    if (!q.trim()) { setFound([]); setFailed(""); return undefined; }
    const t = setTimeout(() => {
      find(q.trim().slice(0, 100))
        .then((r) => { if (n === asked.current) { setFound(Array.isArray(r) ? r : []); setFailed(""); setOn(0); } })
        .catch((e) => { if (n === asked.current) { setFound([]); setFailed(e.message || "Could not search"); } });
    }, 200);
    return () => clearTimeout(t);
  }, [q]);

  const rows = [...found, ...pagesFor(q, admin)].filter((r) => r && typeof r.title === "string" && sitePath(r.href)).slice(0, 30);
  const go = (r) => { close(); history.push(r.href); };
  const keys = (e) => {
    if ((e.key === "ArrowDown" || e.key === "ArrowUp") && rows.length) {
      e.preventDefault();
      setOn((i) => (i + (e.key === "ArrowDown" ? 1 : rows.length - 1)) % rows.length);
    } else if (e.key === "Enter" && rows[on]) {
      e.preventDefault();
      go(rows[on]);
    }
  };
  const list = "find-results";
  return (
    <>
      <button type="button" className="find-open" onClick={open} aria-label="Search" aria-keyshortcuts={MAC ? "Meta+K" : "Control+K"}>
        <Icon name="search" /><span>Search</span><kbd>{MAC ? "⌘ K" : "Ctrl K"}</kbd>
      </button>
      {shown && <dialog ref={box} className="find-box" aria-label="Search" onClose={close} onCancel={close} onClick={(e) => { if (e.target === box.current) close(); }}>
        <input ref={input} value={q} onChange={(e) => { setQ(e.target.value); setOn(0); }} onKeyDown={keys} maxLength={100}
          placeholder="Find a tablet, mod, document, setting or page" aria-label="Search" role="combobox"
          aria-expanded={rows.length > 0} aria-controls={list} aria-activedescendant={rows[on] ? `${list}-${on}` : undefined} autoComplete="off" />
        <ul id={list} role="listbox" aria-label="Found">
          {rows.map((r, i) => (
            <li key={`${r.kind}-${r.href}-${i}`} id={`${list}-${i}`} role="option" aria-selected={i === on} className={i === on ? "on" : undefined}
              onMouseMove={() => setOn(i)} onClick={() => go(r)}>
              <span className="ri"><Icon name={ICON[r.kind] || "right"} /></span>
              <div className="main"><div className="t">{r.title}</div><div className="s">{[KIND[r.kind], r.sub].filter(Boolean).join(" · ")}</div></div>
            </li>
          ))}
        </ul>
        {q.trim() && !rows.length && <p className="find-none">{failed ? `Could not search: ${failed}` : `Nothing called "${q.trim()}"`}</p>}
      </dialog>}
    </>
  );
}
