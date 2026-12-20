import { useCallback, useState } from "react";
import { useHistory } from "react-router-dom";
import apiService from "../../services/api.service";
import { confirm } from "../../ui/Dialog";
import { toast } from "../../ui/toast";
import TabletBackups from "../../ui/TabletBackups";
import { useTabletBusy } from "../../ui/tabletBusy";
import useWhileVisible from "../../ui/useWhileVisible";
import { BackLink, Group, PageHead } from "../../ui/kit";
import { SLUG_OF, tabletPath } from "../../routes";
import { nameOf, SECTIONS, status } from "./shared";
import { LinkDialog } from "./AddTablet";
import NeedsYou from "./NeedsYou";
import Cards from "./Cards";
import WhatHappened from "./WhatHappened";
import ServerHealth from "./ServerHealth";
import { Backups } from "./Backups";
import { Manage } from "./Manage";
import { Software } from "./Software";
import { Cloud, Interface, Tools } from "./Tools";

// A device's own page: what it is, and its folders, each opening a page of its own; for an admin, the tablet link.
export default function TabletPage({ device, admin, link, section, onLinks, onChanged, onUnpaired }) {
  const history = useHistory();
  const [linking, setLinking] = useState(false);
  const busy = useTabletBusy();
  const name = nameOf(device);
  const state = status(device);
  const base = tabletPath(device.id);
  const go = (s) => { history.push(tabletPath(device.id, SLUG_OF[s] || s)); window.scrollTo(0, 0); };
  // Link again for a linked tablet: its own key, no password; the password form when that does not work
  const relink = () => {
    if (!link?.linked) return setLinking(true);
    toast.info("Linking again with this server's key");
    return apiService.relinkTablet(device.id)
      .then((info) => { toast.success(`Linked, reMarkable OS ${info.version}`); onLinks(); })
      .catch((e) => {
        if (e.reach === "changed") toast.error(e.message);
        else { toast.error(e.message); setLinking(true); }
      });
  };

  // the tablet is read as its page opens and every 15 seconds while it is in view, so what it shows is today's (a
  // switch changed on the tablet, the mods stopped); the server reads the tablet itself at most every 20 seconds, less
  // often while it does not answer, and never while an action holds it
  const linked = admin && !!link;
  const id = device.id;
  useWhileVisible(useCallback(() => { apiService.readTablet(id).catch(() => {}).finally(onLinks); }, [id, onLinks]), 15000, linked);
  // another host key answered: only this deliberate step links the tablet from the start
  const forget = async () => {
    if (!await confirm({ title: `Forget ${name}?`, text: "Another device may be answering at its address. Forget it only if this tablet was reset or replaced; then link it again.", action: "Forget", danger: true })) return;
    apiService.unlinkTablet(device.id)
      .then(() => toast.success("Forgotten here. Link it again to use it"))
      .catch((e) => toast.error(e.message))
      .finally(onLinks);
  };
  // what the old header card offered, now where the prototype has it: linking (and Link again when the tablet's link
  // is older than this server's) is a Needs you item with its one button; Link again also stays in Manage; reading the
  // tablet now is the quiet button by its name in the head
  const own = !admin ? []
    : !link ? [{ id: "link", title: "Not linked to this server", why: "Linking lets this server set it up, back it up and read it.",
      button: <button type="button" className="btn small primary" disabled={busy} onClick={() => setLinking(true)}>Link</button> }]
      : link.reach === "changed" ? [{ id: "key-changed", title: "Another key answers at its address",
        why: "The tablet was reset or replaced, or another device has its address. Nothing was sent.",
        button: <button type="button" className="btn small" disabled={busy} onClick={forget}>Forget its key</button> }]
      : link.reach === "relink" ? [{ id: "relink", title: "Another device answers at its address",
        why: "The tablet was reset, or its address went to another device. Nothing was sent.",
        button: <button type="button" className="btn small" disabled={busy} onClick={relink}>Link again</button> }]
      : !link.current ? [{ id: "link-software", title: "Its link is older than this server's",
        why: `${link.pieces?.dispatcher?.installed ? `Version ${link.pieces.dispatcher.installed} on the tablet, ${link.pieces.dispatcher.pinned} here. ` : ""}Some actions wait for it. Link again updates it.`,
        button: <button type="button" className="btn small" disabled={busy} onClick={relink}>Link again</button> }]
        : [];
  const shown = admin && link ? Object.keys(SECTIONS) : ["manage"];
  const open = shown.includes(section) || (section === "backups" && admin && link) ? section : null;

  // the sections that are tabs of their own (Software, Tools, Backups), besides the Overview
  const TABS = ["os", "tools", "backups"];
  const openName = open ? (SECTIONS[open] || { name: "Backups" }).name : "";

  const props = { device, admin, link, busy, name, state, onLinks, onChanged, onUnpaired, onRelink: relink };
  const pages = admin && link ? {
    cloud: <Cloud {...props} />,
    interface: <Interface {...props} />,
    os: <Software {...props} />,
    tools: <Tools {...props} />,
    backups: <Backups {...props} />,
  } : {};
  pages.manage = <Manage {...props} />;

  return (
    <div className="page ob">
      {/* no trail: under the tablet's tabs the tab says where you are; a folder that opens as a page of its own has a way
          back to the tablet and its name, and a device with no tabs a way back to the list. The header names the tablet. */}
      {admin && link && (!open || TABS.includes(open)) ? <h1 className="sr-only">{open ? `${name}: ${openName}` : name}</h1>
        : open ? <><BackLink to={base}>{name}</BackLink><PageHead title={openName} /></>
          : <><BackLink to="/settings/devices">Devices and apps</BackLink><h1 className="sr-only">{name}</h1></>}

      {!open && (
        <>
          <NeedsYou device={device} link={link} admin={admin} sync={state} own={own} onRelink={relink}
            onGo={(s) => (s === "mods" ? history.push(tabletPath(device.id, "mods")) : s ? go(s) : window.scrollTo(0, 0))} />
          {/* six cards, each opening its tab or, for Upgrades, its dialog; This tablet opens Manage, which has no tab */}
          <Cards device={device} link={link} admin={admin} sync={state} name={name} />
          {/* an unlinked tablet's backups stay listed here */}
          {admin && !link && <div className="tablet-more"><Group><TabletBackups device={device.id} name={name} busy={busy} unlinked /></Group></div>}
          {admin && <ServerHealth />}
          <WhatHappened device={device} />
        </>
      )}
      {open && <div className="tablet-page tablet-section">{pages[open]}</div>}

      {linking && <LinkDialog device={device} onClose={() => setLinking(false)} onLinked={() => { setLinking(false); onLinks(); }} />}
    </div>
  );
}
