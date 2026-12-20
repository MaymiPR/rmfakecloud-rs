import { useEffect, useState } from "react";
import apiService from "../../services/api.service";
import { ago } from "../../ui/time";
import { Label } from "../../ui/kit";
import { Group, Row } from "../../ui/integration";

// The S3 backup's state, in one sentence: what the bucket holds, and the files the last pass could not copy.
const SCOPE = {
  everything: "The whole data folder, encrypted.",
  documents: "Documents and accounts only; the accounts' storage passwords are in clear. Tablet links, backups and the integrations need RM_S3_PASSPHRASE.",
  needsPassphrase: "Documents only: the bucket is encrypted and RM_S3_PASSPHRASE is not set.",
  wrongPassphrase: "Documents only: the passphrase does not open the bucket's key.",
  keyUnreachable: "Documents only until the bucket's key can be read.",
};

export function Backup() {
  const [b, setB] = useState(null);
  useEffect(() => { apiService.backup().then(setB).catch(() => setB(null)); }, []);
  if (!b || !SCOPE[b.scope]) return null;
  const last = b.lastPass ? ` Last copied ${ago(b.lastPass)}.` : "";
  return (
    <div className="ob" id="backup">
      <Label>Backup</Label>
      <Group>
      <Row name="S3 bucket" desc={SCOPE[b.scope] + last} />
      {b.failed > 0 && (
        <Row name={`${b.failed} ${b.failed === 1 ? "file" : "files"} could not be copied`}
          desc={b.error && <details><summary>Details</summary><code>{b.error}</code></details>} />
      )}
      </Group>
    </div>
  );
}
