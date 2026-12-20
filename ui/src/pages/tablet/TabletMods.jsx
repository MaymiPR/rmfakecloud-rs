// A tablet's Mods tab: the tablet's head and tabs over the mod list for it. The tab is there only once mods are set up
// on the tablet; an address of it on a tablet without them goes to the tablet's Overview.
import { useEffect, useState } from "react";
import { Redirect, useParams } from "react-router-dom";
import apiService from "../../services/api.service";
import TabletFrame from "../../ui/TabletSwitcher";
import { useAuthState } from "../../common/useAuthContext";
import { modsSetUp, tabletPath, tabsFor } from "../../routes";
import Mods from "./Mods";

export default function TabletMods() {
  const { deviceId } = useParams();
  const { state: { user } } = useAuthState();
  // the readiness of a tablet is for an admin, who alone can change it
  const admin = !!user && !!user.Roles && user.Roles[0] === "Admin";
  const [link, setLink] = useState(undefined);
  useEffect(() => {
    if (!admin) return;
    apiService.listTabletLinks()
      .then((r) => setLink(r.links.find((l) => l.device === deviceId && l.linked && !l.unpaired) || null))
      .catch(() => setLink(null));
  }, [admin, deviceId]);
  if (link && !modsSetUp(link)) return <Redirect to={tabletPath(deviceId)} />;
  return <><TabletFrame device={deviceId} section="mods" tabs={link ? tabsFor(link) : undefined} hint={admin} /><Mods /></>;
}
