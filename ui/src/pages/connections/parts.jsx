// What the Connections pages share: the back link to Connections, a line to copy, a section head, and the row of what
// this server put on a linked tablet. Their styles are in connections.css.
import { Action } from "../../ui/action";
import { BackLink, Button, LinkButton, Row, Status } from "../../ui/kit";
import { tabletPath } from "../../routes";
import apiService from "../../services/api.service";
import { reason, toast } from "../../ui/toast";
import { writeClipboard } from "../../ui/clientFiles";
import "./connections.css";

export const Back = ({ to = "/connections", children = "Connections" }) => <BackLink to={to}>{children}</BackLink>;

export function Copy({ text, label = "Copy" }) {
  const copy = () => writeClipboard(text)
    .then(() => toast.success("Copied"))
    .catch(() => toast.error("The browser did not allow copying. Select the text and copy it instead."));
  return <Button small onClick={copy}>{label}</Button>;
}

// A section head inside a page.
export const Section = ({ children }) => <h2 className="cn-h2">{children}</h2>;

// A server package on one linked tablet (the rmPaprika app, the rmObsidian patches): its name, its version, its state
// in a word and the one button that state needs, as on the tablet's Tools: Install, Update, or Repair, which writes its
// settings again when its key no longer works and puts it on again otherwise. Each restarts the reMarkable UI, so
// it asks first, and waits for the tablet when it can not take it now. A tablet whose software it was not tested on
// keeps the choice on its Tools.
const PIECE = { none: ["", "Not installed"], current: ["ok", "Installed"], update: ["warn", "Update waits"], changed: ["warn", "Changed on the tablet"] };
const BROKEN = { refused: "Its key no longer works.", lately: "It still sends an older key.", address: "It calls another address." };

export function TabletPiece({ l, count, field, client, title, onDone }) {
  const piece = l.pieces?.[field];
  const config = l.configs?.[client]?.state;
  const broken = (piece?.state === "current" || piece?.state === "changed") && BROKEN[config];
  const [mood, word] = broken ? ["bad", "Stopped"] : PIECE[piece?.state] || ["", "Not read yet"];
  const name = l.product || "the tablet";
  const action = `install-${field}`;
  const known = !!PIECE[piece?.state];
  const can = l.current && (l.tested !== false || piece?.state === "current" || piece?.state === "changed");
  const go = broken ? "Repair" : { none: "Install", update: "Update" }[piece?.state] || "Repair";
  const replace = go === "Repair";
  const sub = broken || (piece?.installed && piece.state !== "none" ? `Version ${piece.installed}` : "");
  const restart = `${name} restarts the reMarkable UI once, about a minute. The open document closes; nothing is lost.`;
  const spec = broken ? {
    title: `Repair ${title} on ${name}?`, go, restart: true, steps: ["Writing its settings", "Restarting the reMarkable UI"],
    waitOn: { device: l.device, action: "repair-config", args: { client } },
    does: "Writes its config.qml again with a new key.", tablet: restart,
    failed: (e) => `Could not repair it: ${reason(e)}`,
    run: async (report) => { report(0); await apiService.repairTabletConfig(l.device, client); onDone(); return { done: "Repaired: it works again" }; },
  } : {
    title: `${go} ${title} on ${name}?`, go, restart: true, steps: [go === "Update" ? "Updating it" : go === "Repair" ? "Putting it on again" : "Installing it", "Restarting the reMarkable UI"],
    waitOn: { device: l.device, action, args: replace ? { replace: true } : {} },
    does: go === "Update" ? `Puts version ${piece.pinned} on the tablet, with this server's address and a key.`
      : go === "Repair" ? "Puts its files on the tablet again, with this server's address and a key." : "Puts it on the tablet, with this server's address and a key.",
    tablet: restart,
    failed: (e) => `Could not ${go.toLowerCase()} it: ${reason(e)}`,
    run: async (report) => { report(0); await apiService.runTabletAction(l.device, action, replace); onDone(); return { done: go === "Update" ? "Updated" : go === "Repair" ? "Repaired" : "Installed" }; },
  };
  return (
    <Row icon="tablet" title={count > 1 ? `${title} on ${name}` : title} sub={sub} meta={<Status mood={mood}>{word}</Status>}>
      {known && can ? (
        <Action label={go} variant={go === "Repair" && !broken ? undefined : "primary"} small spec={spec} />
      ) : (
        <LinkButton small variant="quiet" to={tabletPath(l.device, "tools")}>Open Tools</LinkButton>
      )}
    </Row>
  );
}

// The row of a server package while no tablet is linked: the way to link one.
export function NoTablet({ title }) {
  return (
    <Row icon="tablet" title={title} meta={<Status>No linked tablet</Status>}>
      <LinkButton small variant="quiet" to="/settings/devices">Devices</LinkButton>
    </Row>
  );
}
