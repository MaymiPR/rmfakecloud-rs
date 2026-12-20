import { useCallback, useEffect, useState } from "react";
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
import useWhileVisible from "./useWhileVisible";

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

// Whether the server answers and which version runs, asked again every 30 seconds while the page is in view; for an
// admin, a newer release or image, asked every hour and when Settings, Server looks for one.
function useServer(admin) {
  const [v, setV] = useState(null);
  const [up, setUp] = useState({ up: null, at: null });
  const [update, setUpdate] = useState(null);
  useEffect(() => {
    if (!admin) return undefined;
    const ask = () => apiService.updates().then((r) => setUpdate(r.available || null)).catch(() => {});
    ask();
    const id = setInterval(ask, 60 * 60 * 1000);
    window.addEventListener("rm-updates", ask);
    return () => { clearInterval(id); window.removeEventListener("rm-updates", ask); };
  }, [admin]);
  useWhileVisible(useCallback(() => apiService.version()
    .then((r) => { setV(r); setUp({ up: true, at: new Date() }); })
    .catch(() => setUp({ up: false, at: new Date() })), []), 30000);
  return { v, ...up, update };
}

// a version as the releases name it: v1.2.3
const named = (version) => (/^\d/.test(version) ? `v${version}` : version);

// The server's line at the foot of the rail: the dot, then whether it answers and its version, "Server Online v1.2.3".
// The dot says the real state: green while the server answers, blue when a newer version is out (for an admin), red with
// "Server not answering" when it stopped, grey until the first answer; red and grey win over blue. The tip says the
// version, its image and its build, and the newer version; with one, the line opens Settings, Server at its updates,
// else the version opens its release notes. In the narrow rail the words go under the dot, on a phone only the dot
// stays, in the top bar.
function ServerLine({ v, up, at, update, dotOnly }) {
  const state = up === null ? "Checking the server" : up ? "Server Online" : "Server not answering";
  const newer = up === true && update ? update : null;
  const built = v && v.built && !Number.isNaN(Date.parse(v.built)) ? new Date(v.built) : null;
  const about = v ? `${v.name} ${v.version}${v.channel ? `, the ${v.channel} image` : ""}${v.revision ? `, build ${v.revision}` : ""}${built ? `, made ${built.toLocaleString()}` : ""}` : "";
  const said = up === null ? state : `${up ? "The server is up" : "The server does not answer"}, checked ${at.toLocaleTimeString()}`;
  const label = [said, about, newer && `Update available: ${newer}, in Settings, Server`].filter(Boolean).join(". ");
  const mood = up === null ? "" : !up ? " down" : newer ? " update" : " up";
  const dot = <span className={`server-dot${mood}`} role="status" aria-label={label} tabIndex={dotOnly && !newer ? 0 : undefined} />;
  const toUpdates = (children, className) => (
    <Link className={`${className} server-update`} to="/settings/server#updates" aria-label={label} title={`Update available: ${newer}`}>{children}</Link>
  );
  // on a phone, where a tip does not show, the bar says the server's state only when it is not fine, in a word; an
  // update shows as a tag on Settings, Server instead
  if (dotOnly) return up === false ? <div className="server-line server-off">{dot}<span className="server-state">Offline</span></div> : null;
  const words = (
    <>
      {dot}
      <span className="server-state">{state}</span>
      {v && (newer
        ? <span className="server-version">{named(v.version)}</span>
        : <a className="server-version" href={`https://github.com/MaymiPR/rmfakecloud-rs/releases/tag/${v.version}`} target="_blank" rel="noopener noreferrer">{named(v.version)}</a>)}
    </>
  );
  return (
    <div className="server-line">
      <Tip text={label}>{newer ? toUpdates(words, "server-top") : <span className="server-top">{words}</span>}</Tip>
    </div>
  );
}

// The documents' own tabs, at the top of each of their pages.
const DOCS = [["/documents", "My files"], ["/archive", "Archive"], ["/trash", "Trash"], ["/activity", "Activity"]];
function DocTabs({ path }) {
  if (!DOCS.some(([to]) => path === to || path.startsWith(`${to}/`))) return null;
  return (
    <nav className="doc-tabs" aria-label="Documents">
      {DOCS.map(([to, label]) => <NavLink key={to} to={to} activeClassName="on">{label}</NavLink>)}
    </nav>
  );
}

// The four places, in the rail and, on a phone, in the bar at the bottom (docs/design/spec.html, Decisions).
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

// The page: the rail on the left with the name, the four places and, at its foot, the server's line; over the page a
// bar with Search in its middle and the account menu at its right. In a narrow window the rail keeps the four places
// as an icon over its word; on a phone they go to the bar at the bottom (docs/design/spec.html, Decisions).
export default function Shell({ children }) {
  const { state: { user }, dispatch } = useAuthState();
  const location = useLocation();
  const history = useHistory();
  const path = location.pathname;
  const waiting = useNeedsCount();
  const admin = user && user.Roles && user.Roles[0] === "Admin";
  const server = useServer(admin);
  const signOut = async () => {
    if (await confirm({ title: "Sign out of rmfakecloud-rs?", action: "Sign out" })) logout(dispatch);
  };
  const place = () => PLACES.map(([to, icon, label, on]) => (
    <NavLink key={to} to={to} isActive={() => on(path)} activeClassName="on" aria-current={on(path) ? "page" : undefined}>
      <Icon name={icon} /><span className="place-word">{label}</span>
      {to === "/tablet" && waiting > 0 && <span className="needs-count" aria-label={`${waiting} ${waiting === 1 ? "thing needs" : "things need"} you`}>{waiting}</span>}
    </NavLink>
  ));
  return (
    <div className="shell">
      <aside className="rail">
        <Link className="brand" to="/tablet"><Logo /><span className="brand-name">rmfakecloud-rs</span></Link>
        <nav className="places" aria-label="Main">{place()}</nav>
        <div className="rail-foot"><ServerLine {...server} /></div>
      </aside>
      <div className="frame">
        <header className="top">
          {/* on a phone, where the rail is not shown: the logo, and the server's state when it is not answering */}
          <div className="top-start">
            <Link className="brand" to="/tablet" aria-label="rmfakecloud-rs"><Logo /></Link>
            <ServerLine {...server} dotOnly />
          </div>
          <FindAnything admin={admin} />
          <div className="who">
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
      </div>
      <nav className="bottom-places" aria-label="Main">{place()}</nav>
    </div>
  );
}
