import { useEffect, useState } from "react";
import apiService from "../../services/api.service";
import { ago } from "../../ui/time";
import { Details, Label, Status } from "../../ui/kit";
import { Group, Row } from "../../ui/integration";

// The S3 backup's state, in one line with its status: what the bucket holds, and the files the last pass could not
// copy.
const SCOPE = {
  everything: { mood: "ok", status: "Encrypted", line: "Backup: everything, encrypted." },
  documents: { mood: "warn", status: "Documents only", line: "Backup: documents and accounts only. Storage passwords are copied unencrypted. Set RM_S3_PASSPHRASE to include the rest." },
  needsPassphrase: { mood: "warn", status: "Documents only", line: "Backup: documents only. Set RM_S3_PASSPHRASE to include the rest." },
  wrongPassphrase: { mood: "bad", status: "Wrong passphrase", line: "Backup: documents only. The passphrase does not match the bucket." },
  keyUnreachable: { mood: undefined, status: "Waiting", line: "Backup: documents only until the bucket answers." },
};

export function Backup() {
  const [b, setB] = useState(null);
  useEffect(() => { apiService.backup().then(setB).catch(() => setB(null)); }, []);
  const s = b && SCOPE[b.scope];
  if (!s) return null;
  const last = b.scope === "everything" && b.lastPass ? ` Last copied ${ago(b.lastPass)}.` : "";
  return (
    <div className="ob" id="backup">
      <Label>Backup</Label>
      <Group>
        <Row name="S3 bucket" desc={s.line + last}><Status mood={s.mood}>{s.status}</Status></Row>
        {b.failed > 0 && (
          <Row name={b.failed === 1 ? "1 file was not copied." : `${b.failed} files were not copied.`}
            desc={b.error && <Details text={b.error} />} />
        )}
      </Group>
    </div>
  );
}
