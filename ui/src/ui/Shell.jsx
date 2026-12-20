import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { Link, NavLink, useHistory, useLocation } from "react-router-dom";
import apiService from "../services/api.service";
import { needs as readNeeds } from "../services/tablet.api";
import { useAuthState } from "../common/useAuthContext";
import { logout } from "../common/actions";
import Icon from "./Icon";
import Logo from "./Logo";
import Menu from "./Menu";
import Tip from "./Tip";
import FindAnything from "./FindAnything";
import { ago } from "./time";
import { confirm } from "./Dialog";
import { toast, reason } from "./toast";
import { THEMES, useTheme } from "./theme";
import useWhileVisible from "./useWhileVisible";

// the look as it is now: a sun or a moon, or the plain word while it follows the device
const themeIcon = { light: "sun", dark: "moon" };
const themeLabel = { auto: "Theme: same as this device", light: "Theme: light", dark: "Theme: dark" };

// Passcode resets asked for on a tablet wait here until someone approves them.
function PasscodeResets() {
  const [resets, setResets] = useState([]);
  const load = useCallback(() => {
    apiService.listPasscodeResets().then((l) => setResets(l || [])).catch(() => {});
  }, []);
  useWhileVisible(load, 5000);
  const answer = (call, id) => call.call(apiService, id).then(load).catch((e) => toast.error(reason(e)));
  return resets.map((r) => (
    <div className="banner" key={r.RequestID}>
      <div>
        <strong>{r.DeviceName || "A tablet"} asks to reset its passcode.</strong>{" "}
        <span className="muted">Asked {ago(r.Created)}</span>
      </div>
      <button className="btn small" onClick={() => answer(apiService.dismissPasscodeReset, r.RequestID)}>Dismiss</button>
      <button className="btn small primary" onClick={() => answer(apiService.approvePasscodeReset, r.RequestID)}>Approve reset</button>
    </div>
  ));
}

// Whether the server answers, as a dot before the version: green while it does, red when it stopped answering. Asked
// again every 30 seconds while the page is in view.
function ServerDot({ up, at, about }) {
  if (up === null) return null;
  const said = up ? `The server is up, checked ${at.toLocaleTimeString()}` : `The server does not answer, checked ${at.toLocaleTimeString()}`;
  // in a narrow window the version folds into the dot: its tip says it, on a hover or a tap
  const label = about ? `${said}. ${about}` : said;
  return <Tip text={label}><span className={`server-dot${up ? " up" : " down"}`} role="status" aria-label={label} tabIndex={0} /></Tip>;
}

// Which server runs, at a glance: whether it answers, then the version; below them, for an image between releases,
// its channel and when it was built, on one line that does not wrap.
function ServerVersion({ admin }) {
  const [v, setV] = useState(null);
  // for an admin, a newer release or image: one quiet line that opens Settings, Server at its updates
  const [update, setUpdate] = useState(null);
  useEffect(() => {
    if (!admin) return undefined;
    const ask = () => apiService.updates().then((r) => setUpdate(r.available || null)).catch(() => {});
    ask();
    const id = setInterval(ask, 60 * 60 * 1000);
    window.addEventListener("rm-updates", ask);
    return () => { clearInterval(id); window.removeEventListener("rm-updates", ask); };
  }, [admin]);
  const [up, setUp] = useState({ up: null, at: null });
  useWhileVisible(useCallback(() => apiService.version()
    .then((r) => { setV(r); setUp({ up: true, at: new Date() }); })
    .catch(() => setUp({ up: false, at: new Date() })), []), 30000);
  if (!v) return <div className="server-line"><div className="server-top"><ServerDot {...up} /></div></div>;
  const built = v.built && !Number.isNaN(Date.parse(v.built)) ? new Date(v.built) : null;
  const release = `https://github.com/MaymiPR/rmfakecloud-rs/releases/tag/${v.version}`;
  const when = built ? `${built.toLocaleDateString(undefined, { month: "short", day: "numeric" })} ${built.toLocaleTimeString(undefined, { hour: "numeric", minute: "2-digit" })}` : v.revision || "";
  const about = `${v.name} ${v.version}${v.channel ? `, the ${v.channel} image` : ""}${v.revision ? `, build ${v.revision}` : ""}${built ? `, made ${built.toLocaleString()}` : ""}`;
  return (
    <div className="server-line">
      <div className="server-top">
        <ServerDot {...up} about={about} />
        <Tip text={`${about}: opens the release notes of ${v.version}`}>
          <a className="server-version" href={release} target="_blank" rel="noopener noreferrer">{v.version}</a>
        </Tip>
      </div>
      {v.channel && <div className="server-channel">{when ? `${v.channel}, ${when}` : v.channel}</div>}
      {update && <Link className="server-update" to="/settings/server#updates" aria-label={`Update available: ${update}`} title={`Update available: ${update}`}><span className="update-dot" aria-hidden="true" /><span className="update-text">Update available: {update}</span></Link>}
    </div>
  );
}

// The documents' own tabs, under the top bar on each of their pages.
const DOCS = [["/documents", "My files"], ["/archive", "Archive"], ["/trash", "Trash"], ["/activity", "Activity"]];
function DocTabs({ path }) {
  if (!DOCS.some(([to]) => path === to || path.startsWith(`${to}/`))) return null;
  return (
    <nav className="doc-tabs" aria-label="Documents">
      {DOCS.map(([to, label]) => <NavLink key={to} to={to} activeClassName="on">{label}</NavLink>)}
    </nav>
  );
}

// The four places, in the top bar and, on a phone, in the bar at the bottom (docs/design/spec.html, Decisions).
const PLACES = [
  ["/tablet", "tablet", "Tablet", (p) => p.startsWith("/tablet") || p.startsWith("/screenshare")],
  ["/documents", "files", "Documents", (p) => DOCS.some(([to]) => p === to || p.startsWith(`${to}/`))],
  ["/connections", "plug", "Connections", (p) => p.startsWith("/connections")],
  ["/settings", "gear", "Settings", (p) => p.startsWith("/settings") || p.startsWith("/design")],
];

// How many things wait for the signed-in person (Needs you), read again on every live change; 0 while the server
// has no answer for it.
function useNeedsCount() {
  const [n, setN] = useState(0);
  useEffect(() => {
    let live = true;
    const read = () => readNeeds().then((l) => live && setN((l || []).length)).catch(() => live && setN(0));
    read();
    window.addEventListener("rmfakecloud:changed", read);
    return () => { live = false; window.removeEventListener("rmfakecloud:changed", read); };
  }, []);
  return n;
}

// The top bar never scrolls sideways: when what it holds does not fit the window (a half-screen window, a long name,
// an update to tell), it folds one part at a time until it does, and the four places keep their words in it.
// 1: no name by the account button, and the update as its dot; 2: Find anything as its icon; 3: the server's line as
// its dot, the version on the dot's tip; 4: the logo without the name, the places closer. Only when even that does
// not fit (5) do the places go to the bar at the bottom; on a phone they are there anyway.
const FOLDS = ["who", "find", "server", "brand", "bottom"];
function useBarFit() {
  const ref = useRef(null);
  useLayoutEffect(() => {
    const shell = ref.current;
    const top = shell && shell.querySelector(".top");
    if (!top) return undefined;
    const fit = () => {
      for (let level = 0; level <= FOLDS.length; level += 1) {
        shell.dataset.fit = String(level);
        shell.dataset.fold = FOLDS.slice(0, level).join(" ");
        if (top.scrollWidth <= top.clientWidth) return;
      }
    };
    fit();
    const size = new ResizeObserver(fit);
    size.observe(top);
    const content = new MutationObserver(fit);
    content.observe(top, { childList: true, subtree: true, characterData: true });
    return () => { size.disconnect(); content.disconnect(); };
  }, []);
  return ref;
}

export default function Shell({ children }) {
  const shellRef = useBarFit();
  const { state: { user }, dispatch } = useAuthState();
  const [theme, setTheme] = useTheme();
  const cycleTheme = () => setTheme(THEMES[(THEMES.indexOf(theme) + 1) % THEMES.length]);
  const location = useLocation();
  const history = useHistory();
  const path = location.pathname;
  const waiting = useNeedsCount();
  const admin = user && user.Roles && user.Roles[0] === "Admin";
  const signOut = async () => {
    if (await confirm({ title: "Sign out of rmfakecloud?", action: "Sign out" })) logout(dispatch);
  };
  const place = (bottom) => PLACES.map(([to, icon, label, on]) => (
    <NavLink key={to} to={to} isActive={() => on(path)} activeClassName="on" aria-current={on(path) ? "page" : undefined}>
      {bottom && <Icon name={icon} />}{label}
      {to === "/tablet" && waiting > 0 && <span className="needs-count" aria-label={`${waiting} ${waiting === 1 ? "thing needs" : "things need"} you`}>{waiting}</span>}
    </NavLink>
  ));
  return (
    <div className="shell" ref={shellRef}>
      <header className="top">
        <Link className="brand" to="/tablet"><Logo /><span className="brand-name">rmfakecloud</span></Link>
        <nav className="places" aria-label="Main">{place(false)}</nav>
        <span className="top-space" />
        <FindAnything admin={admin} />
        <ServerVersion admin={admin} />
        <div className="who">
          <Tip text={themeLabel[theme]}><button className="btn quiet icon" onClick={cycleTheme} aria-label={themeLabel[theme]}>{themeIcon[theme] ? <Icon name={themeIcon[theme]} /> : <span className="theme-word">Auto</span>}</button></Tip>
          <Menu className="btn quiet" label="Account menu" button={<><Icon name="user" /><span className="who-name">{user.UserID}</span></>}
            items={[
              { label: "Your account", onClick: () => history.push("/settings/account") },
              "-",
              { label: "Sign out", onClick: signOut },
            ]} />
        </div>
      </header>
      <main className="main" id="main">
        <PasscodeResets />
        <DocTabs path={path} />
        {children}
      </main>
      <nav className="bottom-places" aria-label="Main">{place(true)}</nav>
    </div>
  );
}
