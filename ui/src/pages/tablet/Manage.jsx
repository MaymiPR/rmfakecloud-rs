import { Fragment, useEffect, useState } from "react";
import { useHistory } from "react-router-dom";
import apiService from "../../services/api.service";
import { toast, reason } from "../../ui/toast";
import { NameDialog } from "../documents/dialogs";
import { tabletWork } from "../../ui/tabletBusy";
import { Action } from "../../ui/action";
import { Dialog } from "../../ui/Dialog";
import { Button, Facts, Fold, Group, Label, Row, Status, What } from "../../ui/kit";
import { OPTIONAL } from "./shared";

// Forget's Unpair it too: whether the tick starts ticked each time its dialog opens (the owner's choice: ticked).
// Unticked, a forgotten tablet keeps a device token that works, so whoever has it can still read and change the
// account's documents; the dialog says so next to the tick.
const FORGET_UNPAIRS_FIRST = true;

// Opens an action's own dialog once, as if its button were pressed: Remove tablet's choice hands over to it
function PressOnce({ press, onPressed }) {
  useEffect(() => { press(); onPressed(); }, []); // eslint-disable-line react-hooks/exhaustive-deps
  return null;
}

// The Manage page, as docs/design/spec.html draws "This tablet": the name, its details folded (model, reMarkable OS,
// id, address, the tablet's key), Over Tailscale, the other link keys, Link again and Remove tablet. Every change goes
// through the action pattern. Remove tablet asks what to remove (owner, 2026-12-20): Unlink, and under Advanced Unpair
// and Forget (for a tablet that does not answer); each then runs only on a press, with its own dialog and guards.
// inFolder: its rows alone, for a group of the Tools tab that already has the title and the frame
export function Manage({ device, admin, link, busy, name, onLinks, onChanged, onUnpaired, onRelink, inFolder }) {
  const history = useHistory();
  const [renaming, setRenaming] = useState(false);
  const [renameFailed, setRenameFailed] = useState("");
  // Unlink takes the link away, and with it the row: the result line stays until the page is left
  const [unlinked, setUnlinked] = useState(null);
  // Forget does the same, and its own tick, Unpair it too, starts as FORGET_UNPAIRS_FIRST each time its dialog opens
  const [forgotten, setForgotten] = useState(null);
  const [alsoUnpair, setAlsoUnpair] = useState(FORGET_UNPAIRS_FIRST);
  // Remove tablet's question open, and the removal chosen in it, whose own dialog opens next
  const [choosing, setChoosing] = useState(false);
  const [chosen, setChosen] = useState(null);
  const choose = (what) => { if (what === "forget") setAlsoUnpair(FORGET_UNPAIRS_FIRST); setChoosing(false); setChosen(what); };
  const handOver = (what) => (press) => (chosen === what ? <PressOnce press={press} onPressed={() => setChosen(null)} /> : null);
  const rename = (n) => apiService.renameDevice(device.id, n)
    .then(() => { setRenameFailed(""); toast.success(n ? `Renamed to "${n}"` : `Name removed, it shows as "${device.product}" again`); })
    .catch((e) => setRenameFailed(`Could not rename: ${reason(e)}`))
    .finally(() => { setRenaming(false); onChanged(); });

  const linked = admin && !!link;
  // Unpair of a tablet linked here tells the tablet through the link; any other shows it at its next sync
  const tells = admin && !!link?.linked;
  const others = (link && link.otherKeys) || 0;
  const busyNow = { why: "Another action runs on the tablet now." };

  const tailnet = !!link?.tailnet;
  const switchTailnet = {
    title: "Turn on Over Tailscale?",
    does: "Starts a second SSH server on the tablet's Tailscale address, port 2222, that takes this server's key and no passwords. Tailscale must run on the tablet. Your own SSH to the tablet stays as it is.",
    tablet: "No restart · a second SSH server on port 2222",
    go: "Turn on",
    steps: [tailnet ? "Stopping it" : "Starting it on the tablet"],
    run: async () => {
      const r = await tabletWork(apiService.switchTabletTailnet(device.id, tailnet ? "off" : "on"));
      onLinks();
      if (tailnet) return { done: "Not reached over Tailscale any more" };
      return { done: `Reached at ${r.address}`, sub: r.tssh === "no" ? "For your own SSH at its Tailscale address, turn Tailscale SSH on, on the tablet." : undefined };
    },
  };

  // a tablet with no Tailscale at all: the row installs this server's own first, as Server packages does, and waits
  // for the tablet when it can not take it now; updating, repairing and removing it stay on Server packages
  const noTailscale = !tailnet && link?.system?.tailscale === "none" && (link?.pieces?.tailscale?.state || "none") === "none";
  const installTailscale = {
    title: "Install Tailscale?",
    does: OPTIONAL.find((p) => p.field === "tailscale").does,
    tablet: "No restart. reMarkable UI keeps running.",
    go: "Install",
    steps: ["Installing Tailscale"],
    waitOn: { device: device.id, action: "install-tailscale", args: {} },
    run: async () => {
      await tabletWork(apiService.runTabletAction(device.id, "install-tailscale"));
      onLinks();
      return { done: "Tailscale installed" };
    },
  };

  const dropOthers = {
    title: "Remove other link keys?",
    does: `Takes ${others === 1 ? "the link key" : `the ${others} link keys`} this server does not know off the tablet. This server's own key and every other key stay.`,
    tablet: "No restart · a server still linked to this tablet with one loses its link and must link it again",
    danger: true,
    go: "Remove",
    blocked: busy ? busyNow : undefined,
    steps: ["Taking the keys off the tablet"],
    run: async () => {
      const r = await apiService.dropOtherKeys(device.id);
      onLinks();
      return { done: r.removed === 1 ? "1 link key removed" : `${r.removed} link keys removed` };
    },
  };

  const unlink = {
    kind: "unlink",
    title: `Unlink ${name}?`,
    does: "This server stops setting it up. Syncing goes on, and its backups stay here.",
    tablet: "No restart · this server's key comes off the tablet",
    danger: true,
    go: "Unlink",
    blocked: busy ? busyNow : undefined,
    steps: ["Taking this server's key off the tablet"],
    run: async () => {
      const r = await apiService.unlinkTablet(device.id);
      const out = r.removedFromTablet
        ? { done: "Unlinked", sub: "Syncing goes on. Link it again to set it up from here." }
        : { done: "Unlinked here", sub: "The tablet was not reached, so its key stays on it." };
      setUnlinked(out);
      onLinks();
      return out;
    },
  };

  // a linked tablet that did not answer its last read; the server checks again before it forgets anything
  const away = linked && link.reach === "unreachable";
  const forget = {
    kind: "forget",
    title: `Forget ${name}?`,
    does: "For a tablet that does not answer: lost, sold or wiped. This server drops its link. Its backups and its timeline stay here.",
    tablet: "Nothing is sent to the tablet · it keeps this server's key and the cloud patches until it is reset or linked again",
    danger: true,
    go: "Forget",
    blocked: busy ? busyNow : undefined,
    steps: ["Making sure it does not answer, then forgetting it"],
    failed: (e) => `Could not forget it: ${reason(e)}`,
    extra: (
      <>
        <label className="k-require">
          <input type="checkbox" className="k-check" checked={alsoUnpair} onChange={(e) => setAlsoUnpair(e.target.checked)} />
          <span>Unpair it too: its sync with this cloud stops, and it shows as disconnected if it comes back</span>
        </label>
        <What icon="alert" warn={!alsoUnpair}>Without this, whoever has the tablet can still read and change your documents here.</What>
        <p className="sheet-text muted">If it comes back: link it again from Add a tablet, then remove its old key under Other link keys. A factory reset takes this server's key and the patches off it.</p>
      </>
    ),
    run: async () => {
      // the tick counts for this press only: Try again asks for it again
      const r = await apiService.tabletLink("POST", `/${encodeURIComponent(device.id)}/forget`, { unpair: alsoUnpair })
        .finally(() => setAlsoUnpair(FORGET_UNPAIRS_FIRST));
      if (r.unpaired) {
        onUnpaired(device.id);
        history.push("/settings/devices");
        return { done: `Forgot and unpaired ${name}` };
      }
      const out = { done: "Forgotten here", sub: "It is still paired: whoever has it can still read and change your documents here until you unpair it. Its key and the patches stay on it until it is reset or linked again." };
      setForgotten(out);
      onLinks();
      return out;
    },
  };

  const unpair = {
    kind: "unpair",
    title: `Unpair ${name}?`,
    does: tells ? "It stops syncing until it is paired again. The tablet is told now; its link and backups stay."
      : "It stops syncing until it is paired again. On the tablet it will show as disconnected at its next sync.",
    tablet: tells ? "reMarkable UI restarts once · it signs out of this cloud" : "Nothing is sent to the tablet",
    danger: true,
    go: "Unpair",
    blocked: tells && busy ? busyNow : undefined,
    steps: ["Unpairing"],
    failed: (e) => `Could not unpair: ${reason(e)}`,
    run: async () => {
      const r = await apiService.removeDevice(device.id);
      const sub = r?.tablet === "not-told" ? `The tablet was not reached (${r.reason}), so it shows as disconnected at its next sync.` : undefined;
      if (sub) toast.info(sub);
      onUnpaired(device.id);
      history.push("/settings/devices");
      return { done: `Unpaired ${name}`, sub };
    },
  };

  const details = [
    ["Model", device.product || "reMarkable"],
    linked && link.version && ["reMarkable OS", link.version],
    ["Device id", <code key="id">{device.id}</code>],
    linked && link.address && ["Address", <code key="a">{link.address}</code>],
    linked && link.fingerprint && ["Tablet's key", <code key="k" aria-label="The tablet's key">{link.fingerprint}</code>],
  ].filter(Boolean);

  const Outer = inFolder ? Fragment : "div";
  const Frame = inFolder ? Fragment : Group;
  return (
    <Outer {...(inFolder ? {} : { className: "manage" })}>
      {!inFolder && <Label>This tablet</Label>}
      <Frame>
        <Row title="Name" sub={renameFailed} meta={device.named ? device.description : device.product}>
          <Button small variant="quiet" onClick={() => setRenaming(true)}>Rename</Button>
        </Row>
        <Fold title="Details" sub={linked && link.fingerprint ? "Model, id, address, key" : "Model and id"}>
          <Facts items={details} />
          {linked && link.fingerprint && (
            <p className="muted">To check the key on the tablet: Settings, Help, About, Copyrights and licenses.</p>
          )}
        </Fold>
        {linked && link.current && (
          // a new switch state, read back from the server, gives the row its other button again
          noTailscale ? (
            <Action key="tailscale-install" spec={installTailscale} label="Install">
              {(press) => (
                <Row icon="link" title="Over Tailscale" meta={<Status>Not installed</Status>}>
                  <Button small disabled={busy} onClick={press}>Install</Button>
                </Row>
              )}
            </Action>
          ) : (
            <Action key={tailnet ? "tailnet-on" : "tailnet-off"} spec={switchTailnet} label={tailnet ? "Turn off" : "Turn on"} confirm={!tailnet}>
              {(press) => (
                <Row icon="link" title="Over Tailscale" meta={<Status mood={tailnet ? "ok" : "none"}>{tailnet ? "On" : "Off"}</Status>}>
                  <Button small disabled={busy} onClick={press}>{tailnet ? "Turn off" : "Turn on"}</Button>
                </Row>
              )}
            </Action>
          )
        )}
        {linked && others > 0 && (
          <Action spec={dropOthers} label="Remove">
            {(press) => (
              <Row icon="alert" title="Other link keys" meta={<Status mood="warn">{others === 1 ? "1 unknown" : `${others} unknown`}</Status>}>
                <Button small variant="danger" onClick={press}>Remove</Button>
              </Row>
            )}
          </Action>
        )}
        {linked && onRelink && (
          <Row title="Link again">
            <Button small disabled={busy} onClick={onRelink}>Link again</Button>
          </Row>
        )}
        <Row title="Remove tablet">
          <Button small variant="danger" onClick={() => setChoosing(true)}>Remove tablet</Button>
        </Row>
        {/* each removal keeps its own dialog, guards and result line; Remove tablet's choice opens it */}
        {(linked || unlinked) && <Action spec={unlink} label="Unlink">{handOver("unlink")}</Action>}
        {(away || forgotten) && <Action spec={forget} label="Forget">{handOver("forget")}</Action>}
        <Action spec={unpair} label="Unpair">{handOver("unpair")}</Action>
      </Frame>
      {choosing && (
        <Dialog title="Remove tablet" onClose={() => setChoosing(false)}
          footer={<Button onClick={() => setChoosing(false)} data-autofocus="">Cancel</Button>}>
          <div className="manage-remove">
            {linked && (
              <Row title="Unlink" sub="Syncing goes on.">
                <Button small variant="danger" onClick={() => choose("unlink")}>Unlink</Button>
              </Row>
            )}
            <Fold title="Advanced" open={!linked}>
              <Row title="Unpair" sub="Syncing stops.">
                <Button small variant="danger" onClick={() => choose("unpair")}>Unpair</Button>
              </Row>
              {away && (
                <Row title="Forget" sub="It does not answer.">
                  <Button small variant="danger" onClick={() => choose("forget")}>Forget</Button>
                </Row>
              )}
            </Fold>
          </div>
        </Dialog>
      )}
      {renaming && (
        <NameDialog title="Rename" label="Name" action="Save" allowEmpty initial={device.named ? device.description : ""}
          hint={`Empty shows its model, "${device.product}".`} onClose={() => setRenaming(false)} onSave={rename} />
      )}
    </Outer>
  );
}
