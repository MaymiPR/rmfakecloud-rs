// The health check on a tablet's page (docs/design/spec.html, Tools): one press reads the tablet and says in plain
// words what is wrong, each with its one fix. The read changes nothing on the tablet, and a fix is never run from here:
// its button opens the folder whose own row asks and confirms it. A tablet busy with another action says so, and the
// check waits for the next press.
import { useState } from "react";
import { Button, Group, Result, Row } from "../../ui/kit";
import { health } from "../../services/tablet.api";
import { ago } from "../../ui/time";

// Where each fix is pressed: the tablet's page itself for Link again, else the folder with that fix's row.
const FIX_PLACE = {
  relink: "", "install-patches": "cloud", reapply: "cloud", "repair-config": "cloud", restart: "interface",
  "rebuild-hashtable": "interface", "install-tripletap": "interface", "install-obsidian": "interface",
  "install-paprika": "interface", "install-converter": "interface",
};

export default function Health({ device, busy, onGo }) {
  const [state, setState] = useState({});
  const check = () => {
    setState({ running: true });
    health(device.id).then((r) => setState({ result: r })).catch((e) => setState({ error: e.message }));
  };
  const r = state.result;
  const problems = r?.problems || [];
  const sub = state.running ? "Reading the tablet. Nothing on it changes."
    : r ? `Checked ${ago(r.checkedAt)}: ${problems.length === 0 ? "all is well" : problems.length === 1 ? "1 problem, with its fix" : `${problems.length} problems, each with its fix`}.`
      : "";
  const fix = (p) => {
    const f = p.fix;
    if (!f || !Object.hasOwn(FIX_PLACE, f.action)) return null;
    return <Button small onClick={() => onGo(FIX_PLACE[f.action])}>{f.label}</Button>;
  };
  return (
    <div className="tablet-health">
      <Group>
        <Row icon="pulse" title="Health check" sub={sub} keep>
          <Button small variant={r ? "quiet" : "primary"} disabled={busy || state.running} onClick={check}>{r ? "Check again" : "Check now"}</Button>
        </Row>
        {state.error && <Result failed title={`Could not check: ${state.error}`} />}
        {problems.map((p) => (
          <Row key={p.id} icon="alert" title={p.title} sub={p.cause} keep>{fix(p)}</Row>
        ))}
      </Group>
    </div>
  );
}
