import { useCallback, useEffect, useState } from "react";
import apiService from "../services/api.service";
import { toast, reason } from "../ui/toast";
import { useLiveReload } from "../ui/live";
import { ago, fullDate } from "../ui/time";
import "./documents/documents.css";
import { Chips, Empty, Fold, Group, Loading, Row, Status } from "../ui/kit";

const When = ({ t }) => <span className="docs-when" title={fullDate(t)}>{ago(t)}</span>;

// each kind's icon on its row
const ICON = { doc: "note", folder: "folder", email: "upload", device: "tablet" };
const iconOf = (kind) => (kind === "doc.uploaded" ? "upload" : kind.startsWith("doc.archive") ? "archive" : kind === "doc.deleted" ? "trash"
  : kind.startsWith("doc.shared") || kind === "doc.received" ? "users" : ICON[kind.split(".")[0]] || "activity");

// One line of plain language per event kind.
const describe = (e) => {
  const d = e.data || {};
  switch (e.kind) {
    case "doc.uploaded": return `Uploaded "${d.name}"`;
    case "doc.changed": return `Renamed or moved "${d.name}"`;
    case "doc.deleted": return "Deleted a document";
    case "doc.archived": return `Archived "${d.name}"`;
    case "doc.restored": return `Restored "${d.name}"`;
    case "doc.archive_deleted": return "Deleted an archived document";
    case "doc.archive_trashed": return `Moved "${d.name}" from Archive to Trash`;
    case "doc.shared": return `Shared "${d.name}" with ${d.to}`;
    case "doc.received": return `${d.from} shared "${d.name}" with you`;
    case "folder.created": return `Created folder "${d.name}"`;
    case "email.sent": return `Sent email "${d.subject}"`;
    case "email.failed": return `Email "${d.subject}" could not be sent`;
    case "device.paired": return `Paired ${d.description || d.device}`;
    case "device.unpaired": return "Unpaired a device";
    default: return e.kind;
  }
};

const LISTS = [{ value: "history", label: "History" }, { value: "emails", label: "Sent emails" }, { value: "shares", label: "Shares" }];
const EMPTY = { history: "Nothing has happened yet", emails: "No emails sent yet", shares: "Nothing shared yet" };

// What happened to the documents, as the design draws it (docs/design/screens-more.js, activity): three lists picked
// by chips, each a group of rows, newest first. The documents bar stays at the top while a long list scrolls.
export default function Activity() {
  const [tab, setTab] = useState("history");
  const [events, setEvents] = useState(null);
  const [emails, setEmails] = useState(null);
  const [shares, setShares] = useState(null);
  const load = useCallback(() => {
    const fail = (e) => toast.error(`Could not load the activity: ${reason(e)}`);
    apiService.listEvents().then(setEvents).catch(fail);
    apiService.listEmails().then(setEmails).catch(fail);
    apiService.listShares().then(setShares).catch(fail);
  }, []);
  useEffect(load, [load]);
  useLiveReload(load);

  const list = { history: events, emails, shares }[tab];
  const rows = !list ? null
    : tab === "history" ? list.map((e) => <Row key={e.id} icon={iconOf(e.kind)} title={describe(e)} meta={<When t={e.at} />} />)
      : tab === "emails" ? list.map((m) => {
        const sub = <><When t={m.at} />{[`To ${m.to.join(", ")}`, m.attachments.join(", ")].filter(Boolean).map((t) => ` · ${t}`).join("")}</>;
        // a failure is the state word; what the mail server said is folded under it
        return m.ok
          ? <Row key={m.id} icon="upload" title={m.subject} sub={sub} meta={<Status mood="ok">Sent</Status>} />
          : <Fold key={m.id} icon="upload" title={m.subject} sub={sub} meta={<Status mood="bad">Not sent</Status>}><pre className="activity-why">{m.error}</pre></Fold>;
      })
        : list.map((x, i) => <Row key={i} icon="users" title={x.name} sub={`From ${x.from} to ${x.to}`} meta={<When t={x.at} />} />);

  return (
    <div className="page docs-b">
      <h1 className="sr-only">Activity</h1>
      <Chips label="Activity" options={LISTS} value={tab} onChange={setTab} />
      {!rows && <Loading rows={3} label="Loading the activity" />}
      {rows && rows.length === 0 && <Group><Empty icon="activity" title={EMPTY[tab]} /></Group>}
      {rows && rows.length > 0 && <Group>{rows}</Group>}
    </div>
  );
}
