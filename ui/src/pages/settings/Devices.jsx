import { useCallback, useEffect, useRef, useState } from "react";
import { Link, useHistory, useParams } from "react-router-dom";
import apiService from "../../services/api.service";
import Icon from "../../ui/Icon";
import { useAuthState } from "../../common/useAuthContext";
import { toast, reason } from "../../ui/toast";
import { useLiveReload } from "../../ui/live";
import { BackLink, Empty, Group, Label, PageHead, Row, Status } from "../../ui/kit";
import useWhileVisible from "../../ui/useWhileVisible";
import TabletFrame from "../../ui/TabletSwitcher";
import { SECTION_OF, tabletPath, tabsFor } from "../../routes";
import { nameOf, status } from "../tablet/shared";
import { ADD, AddTabletDialog, AddTabletPage, OTHER_WAYS, OtherWays, PairDialog, UnpairedPage } from "../tablet/AddTablet";
import TabletPage from "../tablet/Overview";

// A tablet pairs as "remarkable"; an app keeps its own kind, such as desktop-windows or mobile-android.
export const isTablet = (d) => String(d.model || "remarkable").toLowerCase() === "remarkable";
const APP_KIND = [[/^desktop/i, "Desktop app"], [/^mobile/i, "Phone app"], [/^browser/i, "Browser extension"]];
export const appName = (d) => (d.named ? d.description : (APP_KIND.find(([re]) => re.test(d.model || "")) || [null, d.description || d.model || "An app"])[1]);

// The one status mark of a row on the list, at its right: the only state the list shows.
const Mark = ({ device }) => {
  const st = status(device);
  return <Status mood={st.mood === "ok" ? "ok" : undefined}>{st.mood === "ok" ? "Connected" : "Away"}</Status>;
};

// One tablet on the list: its name and its status mark, and the way to its page, where everything else is.
const TabletRow = ({ device, to }) => <Row to={to} className="device-row" title={nameOf(device)} meta={<Mark device={device} />} />;

// One app: what it is and its status mark, and the way to its page, where it is renamed or unpaired.
const AppRow = ({ device, to }) => <Row to={to} className="device-row" title={appName(device)} meta={<Mark device={device} />} />;

export default function Devices() {
  const { deviceId, section: slug } = useParams();
  // the software folder is "software" in the address
  const section = SECTION_OF[slug] || slug;
  const history = useHistory();
  const [devices, setDevices] = useState(null);
  const [links, setLinks] = useState({});
  // whether the Mods connection is added on this server: the Mods tab needs it
  const [modsAdded, setModsAdded] = useState(true);
  const [waiting, setWaiting] = useState([]);
  const [adding, setAdding] = useState(false);
  // the tablet whose Pair steps are open
  const [pairingId, setPairingId] = useState(null);
  const { state: { user } } = useAuthState();
  const admin = !!user && !!user.Roles && user.Roles[0] === "Admin";
  // a tablet Pair waited for: when its link becomes the paired device's, its page goes to Devices
  const waited = useRef(new Set());
  const loadLinks = useCallback(() => {
    if (!admin) return;
    apiService.listTabletLinks()
      .then((r) => {
        setLinks(Object.fromEntries(r.links.filter((l) => l.linked && !l.unpaired).map((l) => [l.device, l])));
        const now = r.links.filter((l) => l.linked && l.unpaired);
        setWaiting(now);
        const gone = [...waited.current].filter((d) => !now.some((l) => l.device === d));
        if (gone.includes(deviceId)) history.push("/settings/devices");
        waited.current = new Set(now.filter((l) => l.pairing).map((l) => l.device));
      })
      .catch(() => { setLinks({}); setWaiting([]); });
  }, [admin, deviceId, history]);
  useEffect(loadLinks, [loadLinks]);
  useEffect(() => { if (admin) apiService.mods().then((m) => setModsAdded(!!m.added)).catch(() => {}); }, [admin]);

  const load = useCallback((event) => {
    apiService.listDevices().then(setDevices).catch((e) => toast.error(`Could not load the devices: ${reason(e)}`));
    // a tablet paired through the link has its link now
    if (event && event.kind === "device.paired") loadLinks();
  }, [loadLinks]);
  useEffect(() => { load(); }, [load]);
  useLiveReload(load);
  // an unpaired device leaves the list at once
  const dropDevice = (id) => { setDevices((d) => d && d.filter((x) => x.id !== id)); load(); };
  // a tablet that sleeps or wakes changes nothing else: look again every half minute while the page is in view, the
  // links too (their state and updates, as the server last read them; this asks no tablet)
  useWhileVisible(useCallback(() => {
    apiService.listDevices().then(setDevices).catch(() => {});
    loadLinks();
  }, [loadLinks]), 30000);

  const pairingLink = pairingId && (waiting.find((l) => l.device === pairingId) || { device: pairingId });
  const steps = <>
    {adding && <AddTabletDialog onClose={() => { setAdding(false); loadLinks(); }} onLinked={(id) => { setAdding(false); loadLinks(); setPairingId(id); }} />}
    {pairingLink && <PairDialog key={pairingId} link={pairingLink} onClose={() => { setPairingId(null); loadLinks(); }} onLinks={loadLinks} />}
  </>;

  // the steps stay in one place whatever the page shows, so they keep their state while the page changes under them
  // (the tablet pairs, and its page goes to Devices)
  return <>{steps}{view()}</>;

  function view() {
    if (deviceId === OTHER_WAYS) return <OtherWays />;
    if (deviceId === ADD && admin) return <AddTabletPage onDone={loadLinks} />;
    if (deviceId) {
      const unpaired = waiting.find((l) => l.device === deviceId);
      if (unpaired) return <UnpairedPage link={unpaired} onLinks={loadLinks} onPair={() => setPairingId(unpaired.device)} />;
      if (!devices) return <div className="page" />;
      const device = devices.find((d) => d.id === deviceId);
      if (!device) {
        return (
          <div className="page">
            <div className="empty"><strong>This device is not paired</strong><Link to="/settings/devices">All devices</Link></div>
          </div>
        );
      }
      return (
        <>
          <TabletFrame device={device.id} label={nameOf(device)} section={section} tabs={admin && links[device.id] ? tabsFor(links[device.id], modsAdded) : [""]} hint={admin && !!links[device.id]}
            line={!(admin && links[device.id]) ? status(device) : undefined}
            onRead={admin && links[device.id] && !["relink", "changed"].includes(links[device.id].reach) ? () => apiService.checkTablet(device.id).catch(() => {}).finally(loadLinks) : undefined} />
          <TabletPage device={device} admin={admin} link={links[device.id]} section={section} onLinks={loadLinks} onChanged={load} onUnpaired={dropDevice} />
        </>
      );
    }

    const tablets = (devices || []).filter(isTablet);
    const apps = (devices || []).filter((d) => !isTablet(d));
    return (
      <div className="page read devices-page">
        <BackLink to="/settings">Settings</BackLink>
        <PageHead title="Devices and apps">
          {admin && <button type="button" className="btn primary" onClick={() => history.push(`/settings/devices/${ADD}`)}><Icon name="plus" />Add a tablet</button>}
        </PageHead>

        {devices && tablets.length === 0 && waiting.length === 0 && apps.length === 0 && (
          <Group><Empty icon="tablet" title="Nothing is paired yet">{admin ? "Add a tablet to start." : "Pair a tablet with a code, under Pair an app or a tablet with a code."}</Empty></Group>
        )}
        {devices && (tablets.length > 0 || waiting.length > 0) && (
          <>
            <Label>Tablets</Label>
            <Group>
              {tablets.map((d) => <TabletRow key={d.id} device={d} to={tabletPath(d.id)} />)}
              {waiting.map((l) => (
                <Row key={l.device} to={tabletPath(l.device)} className="device-row" title={l.product} meta={<Status>{l.pairing ? "Pairing" : "Not paired"}</Status>} />
              ))}
            </Group>
          </>
        )}
        {apps.length > 0 && (
          <>
            <Label>Apps</Label>
            <Group>{apps.map((d) => <AppRow key={d.id} device={d} to={tabletPath(d.id)} />)}</Group>
          </>
        )}
        <p className="devices-other"><Link to={`/settings/devices/${OTHER_WAYS}`}>Pair an app or a tablet with a code</Link></p>
      </div>
    );
  }
}
