import { useEffect, useState } from "react";
import apiService from "../../services/api.service";
import { toast, reason } from "../../ui/toast";
import { ago } from "../../ui/time";
import { BlockRow, Commands, Group, Row, Toggle, UpdateDot } from "../../ui/integration";

// The server's own update check: the version that runs, when it was last checked, a newer one with the commands that
// install it on the host, and the switch for the daily check. The server never updates itself. The version opens its
// release, or on an edge image its build opens its commit, and Source opens the project.
const SOURCE = "https://github.com/MaymiPR/rmfakecloud-rs";
const out = { target: "_blank", rel: "noopener noreferrer" };
// releases up to 1.1.0 are tagged with the bare number, later ones with a v
const tagOf = (version) => (/^(0\.|1\.0\.|1\.1\.0$)/.test(version) ? version : `v${version}`);
function Running({ version, v }) {
  const edge = v && v.channel === "edge" && /^[0-9a-f]{7,40}$/.test(v.revision || "");
  if (edge) return <>Version {version}, build <a href={`${SOURCE}/commit/${v.revision}`} {...out}>{v.revision.slice(0, 7)}</a></>;
  if (/^\d+\.\d+\.\d+$/.test(version)) return <>Version <a href={`${SOURCE}/releases/tag/${tagOf(version)}`} {...out}>{version}</a></>;
  return <>Version {version}</>;
}

export function Updates() {
  const [u, setU] = useState(null);
  const [v, setV] = useState(null);
  useEffect(() => { apiService.version().then(setV).catch(() => setV(null)); }, []);
  const [busy, setBusy] = useState(false);
  useEffect(() => { apiService.updates().then(setU).catch(() => setU(null)); }, []);
  if (!u) return null;
  const done = (r) => { setU(r); window.dispatchEvent(new Event("rm-updates")); };
  const checkNow = () => {
    setBusy(true);
    apiService.checkUpdates()
      .then((r) => { done(r); if (!r.available) toast.success("This is the latest version"); })
      .catch((e) => toast.error(reason(e)))
      .finally(() => setBusy(false));
  };
  const checked = u.checkedAt ? `Checked ${ago(new Date(u.checkedAt * 1000).toISOString())}.` : "Not checked yet.";
  return (
    <Group>
      <Row name={u.available ? <>Update available: {u.available}<UpdateDot /></> : <Running version={u.running} v={v} />} desc={u.available ? `Running ${u.running}. ${checked}` : checked}>
        <a className="btn" href={SOURCE} {...out}>Source</a>
        <button type="button" className="btn" disabled={busy} onClick={checkNow}>Check for updates</button>
      </Row>
      {u.available && (
        <BlockRow name="Install it" desc="On the host, in the folder of the compose file.">
          <Commands text={u.commands.join("\n")} label="Update steps" where="" />
        </BlockRow>
      )}
      <Toggle label="Check automatically" help="About once a day. Sends nothing about this server." checked={u.auto}
        onChange={(auto) => apiService.autoUpdates(auto).then(done).catch((e) => toast.error(reason(e)))} />
    </Group>
  );
}
