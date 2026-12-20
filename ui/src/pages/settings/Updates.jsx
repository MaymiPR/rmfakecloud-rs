import { useEffect, useState } from "react";
import apiService from "../../services/api.service";
import { toast, reason } from "../../ui/toast";
import { ago } from "../../ui/time";
import { BlockRow, Commands, Group, Row, Toggle, UpdateDot } from "../../ui/integration";

// The server's own update check: the version that runs, when it was last checked, a newer one with the commands that
// install it on the host, and the switch for the daily check. The server never updates itself.
export function Updates() {
  const [u, setU] = useState(null);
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
      <Row name={u.available ? <>Update available: {u.available}<UpdateDot /></> : `Version ${u.running}`} desc={u.available ? `Running ${u.running}. ${checked}` : checked}>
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
