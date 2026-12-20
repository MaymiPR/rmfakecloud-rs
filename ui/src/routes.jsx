// Where each page lives (docs/design/spec.html, Where every old page went), and the redirects that keep the older
// addresses working.
import { useEffect, useState } from "react";
import { Redirect, useLocation, useParams } from "react-router-dom";
import apiService from "./services/api.service";
import { useAuthState } from "./common/useAuthContext";

// A tablet's five tabs; the empty one is Overview.
export const TABLET_TABS = [["", "Overview"], ["mods", "Mods"], ["backups", "Backups"], ["software", "reMarkable OS"], ["tools", "Tools"]];
// Mods is optional: its tab shows once the tablet has the mods' loader or installer (xovi or Vellum), and while the
// link has not said yet; removing them takes the tab away.
export const modsSetUp = (link) => !link?.system || link.system.xovi === "yes" || link.system.vellum === "yes";
// the Mods tab: once the Mods connection is added on this server (`added`, unknown counts as added) and the tablet has
// xovi or Vellum
export const tabsFor = (link, added = true) => TABLET_TABS.map(([t]) => t).filter((t) => t !== "mods" || (added && modsSetUp(link)));
// the folders of a tablet's page, and the tab each belongs to
export const TAB_OF = { cloud: "tools", interface: "tools", tools: "tools", manage: "tools", os: "software", software: "software", backups: "backups", mods: "mods" };
// a folder's name in the address: the software folder is "software", the rest keep theirs
export const SLUG_OF = { os: "software" };
export const SECTION_OF = { software: "os" };

export const tabletPath = (id, tab) => `/tablet/${encodeURIComponent(id)}${tab ? `/${tab}` : ""}`;

const LAST = "rm-tablet";
export const rememberTablet = (id) => { try { localStorage.setItem(LAST, id); } catch { /* private mode */ } };
export const lastTablet = () => { try { return localStorage.getItem(LAST) || ""; } catch { return ""; } };

// An older address with a new prefix: the rest of the path, the query and the #part stay.
export function Moved({ from, to }) {
  const l = useLocation();
  // `to` is a fixed path of this site, so what follows it stays on this site
  return <Redirect to={{ pathname: to + l.pathname.slice(from.length), search: l.search, hash: l.hash }} />;
}

// /devices/:id/:folder went to /tablet/:id/:folder, with the software folder under its new name.
export function DeviceMoved() {
  const { deviceId, section } = useParams();
  const l = useLocation();
  // only a folder's own name goes on: the address bar picks the tablet and the folder, nothing else
  const folder = section && Object.hasOwn(TAB_OF, section) ? SLUG_OF[section] || section : "";
  return <Redirect to={{ pathname: tabletPath(deviceId, folder), search: l.search, hash: l.hash }} />;
}

// The tablet shown last on this browser, else the first one paired; with none, the place to add one. `then` is the
// rest of the address after the tablet ("mods/discover").
// With no tablet yet, an admin's first page is Welcome, the steps to add one; anyone else goes to Devices.
export function ToTablet({ then = "" }) {
  const l = useLocation();
  const { state: { user } } = useAuthState();
  const admin = !!user && !!user.Roles && user.Roles[0] === "Admin";
  const [to, setTo] = useState(null);
  // ?tab= opens one of the tablet's tabs (Search's Backups, reMarkable OS, Tools); only those, else the Overview
  const asked = new URLSearchParams(l.search);
  const tab = then || (["backups", "os", "tools"].includes(asked.get("tab")) ? asked.get("tab") : "");
  asked.delete("tab");
  const rest = asked.toString();
  useEffect(() => {
    apiService.listDevices()
      .then((list) => {
        const ids = (list || []).map((d) => d.id);
        const id = ids.includes(lastTablet()) ? lastTablet() : ids[0];
        setTo(id ? tabletPath(id, tab) : admin ? "/welcome" : "/settings/devices");
      })
      .catch(() => setTo("/settings/devices"));
  }, [tab, admin]);
  if (!to) return <div className="page" />;
  return <Redirect to={{ pathname: to, search: rest ? `?${rest}` : "", hash: l.hash }} />;
}

// /integrations/mods/:page went under the tablet's Mods tab.
export function ModsMoved() {
  const { page } = useParams();
  return <ToTablet then={page ? `mods/${encodeURIComponent(page)}` : "mods"} />;
}
