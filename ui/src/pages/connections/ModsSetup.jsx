// Adding the Mods connection: mods turned on on this server, then Vellum installed on a linked tablet that has none,
// each on its own confirmed press. The tablet's Mods tab shows once the tablet has xovi or Vellum.
import { useCallback, useEffect, useState } from "react";
import apiService from "../../services/api.service";
import { Action } from "../../ui/action";
import { Button, Group, LinkButton, Loading, Row, SetupSteps, Status } from "../../ui/kit";
import { nameOf } from "../tablet/shared";
import { tabletPath } from "../../routes";

export default function ModsSetup() {
  const [mods, setMods] = useState(null);
  const [tablets, setTablets] = useState(null);
  const load = useCallback(() => {
    apiService.mods().then(setMods).catch(() => setMods({ added: false }));
    Promise.all([apiService.listTabletLinks(), apiService.listDevices()])
      .then(([r, devices]) => setTablets(r.links.filter((l) => l.linked && !l.unpaired).map((l) => ({ ...l, name: nameOf(devices.find((d) => d.id === l.device) || { id: l.device }) }))))
      .catch(() => setTablets([]));
  }, []);
  useEffect(load, [load]);
  if (!mods || !tablets) return <Loading rows={2} />;
  const plain = { tablet: "Nothing changes on the tablet" };
  return (
    <SetupSteps steps={[
      { title: "Turn on mods", body: mods.added ? <Status mood="ok">Mods are on</Status> : (
        <>
          <p className="muted">This server reads Vellum's mod list. Nothing about your tablets is sent.</p>
          <Action label="Turn on mods" variant="primary" confirm={false} spec={{
            title: "Turn on mods", go: "Turn on", steps: ["Reading the mod list"], ...plain,
            run: async () => { await apiService.modsAdd(); load(); return { done: "Mods are on" }; },
          }} />
        </>
      ) },
      { title: "Install Vellum on a tablet", body: !tablets.length ? <p className="muted">Link a tablet first, on its Overview.</p> : (
        <Group>
          {tablets.map((t) => (t.system?.vellum === "yes" || t.system?.xovi === "yes" ? (
            <Row key={t.device} icon="tablet" title={t.name} meta={<Status mood="ok">{t.system?.vellum === "yes" ? "Vellum is on it" : "Mods are set up"}</Status>}>
              <LinkButton small to={tabletPath(t.device, "mods")}>Open Mods</LinkButton>
            </Row>
          ) : (
            <Row key={t.device} icon="tablet" title={t.name} sub="No Vellum yet">
              <Action spec={{
                title: `Install Vellum on ${t.name}?`,
                does: "Vellum, the mod installer, goes on the tablet with its own installer, the release this server pins. It downloads apk, Vellum and Vellum's key from GitHub, each checked against a sum it pins, into /home/root/.vellum, and installs mount-utils.",
                tablet: "No restart.", go: "Install Vellum", steps: ["Installing Vellum"],
                run: async () => { await apiService.runConfirmedTabletAction(t.device, "vellum-install"); load(); return { done: `Vellum is on ${t.name}` }; },
              }}>
                {(press) => <Button small variant="primary" disabled={!mods.added} onClick={press}>Install Vellum</Button>}
              </Action>
            </Row>
          )))}
        </Group>
      ) },
    ]} />
  );
}
