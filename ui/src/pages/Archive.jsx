import { useCallback, useEffect, useState } from "react";
import apiService from "../services/api.service";
import { confirm } from "../ui/Dialog";
import { toast, reason } from "../ui/toast";
import { useLiveReload } from "../ui/live";
import { ago, fullDate, size } from "../ui/time";
import { Empty, Group, Loading, Row } from "../ui/kit";
import ActionBar from "./documents/ActionBar";

// Archived documents live on the server only: they are off the tablet until restored. Each is a document's row, as in
// My files (docs/design/screens-more.js, archive): its tick, its tile, its name, when it was archived and its size.
// Restore and Delete forever act on what is ticked, from the same bar as My files'. The rows carry My files' class,
// so the end-to-end helpers find either.
export default function Archive() {
  const [items, setItems] = useState(null);
  const [picked, setPicked] = useState([]);
  const load = useCallback(() => {
    apiService.listArchive().then((r) => {
      setItems(r);
      // what is no longer archived is no longer chosen
      setPicked((p) => p.filter((id) => (r || []).some((i) => i.id === id)));
    }).catch((e) => toast.error(`Could not load the archive: ${reason(e)}`));
  }, []);
  useEffect(load, [load]);
  useLiveReload(load);

  const chosen = (items || []).filter((i) => picked.includes(i.id));
  const named = chosen.length === 1 ? `"${chosen[0].name}"` : `${chosen.length} documents`;
  // each in turn; one line says what went, one line per document that did not
  const each = async (run, done, failed) => {
    let ok = 0;
    for (const item of chosen) {
      try {
        await run(item);
        ok++;
      } catch (e) {
        toast.error(`${failed} "${item.name}": ${reason(e)}`);
      }
    }
    if (ok) toast.success(ok === 1 && chosen.length === 1 ? `${done} "${chosen[0].name}"` : `${done} ${ok} documents`);
    setPicked([]);
    load();
  };
  const restore = () => each((i) => apiService.restoreDocument(i.id), "Restored", "Could not restore");
  const remove = async () => {
    // what goes is named, the first five and how many more, as when each was asked about on its own row
    const names = chosen.slice(0, 5).map((i) => `"${i.name}"`).join(", ");
    const more = chosen.length > 5 ? ` and ${chosen.length - 5} more` : "";
    const text = chosen.length > 1 ? `${names}${more}. This can not be undone.` : "This can not be undone.";
    if (!await confirm({ title: `Delete ${named} forever?`, text, action: "Delete forever", danger: true })) return;
    each((i) => apiService.deleteArchived(i.id), "Deleted", "Could not delete");
  };
  const toggle = (id) => setPicked((p) => (p.includes(id) ? p.filter((x) => x !== id) : [...p, id]));

  return (
    <div className="page docs-b">
      <h1 className="sr-only">Archive</h1>
      <ActionBar count={chosen.length} total={(items || []).length} onClear={() => setPicked([])}
        onAll={() => setPicked(chosen.length === items.length ? [] : items.map((i) => i.id))} actions={[
        { label: "Restore", icon: "ccw", disabled: !chosen.length, onClick: restore },
        { label: "Delete forever", icon: "x", danger: true, disabled: !chosen.length, onClick: remove },
      ]} />
      {!items && <Loading rows={3} label="Loading the archive" />}
      {items && items.length === 0 && (
        <Group><Empty icon="archive" title="Nothing is archived" /></Group>
      )}
      {items && items.length > 0 && (
        <Group className="docs-list">
          {items.map((i) => (
            <Row key={i.id} className={`doc-row${picked.includes(i.id) ? " picked" : ""}`} keep thumb="paper"
              lead={<input type="checkbox" aria-label={`Select ${i.name}`} checked={picked.includes(i.id)} onChange={() => toggle(i.id)} />} icon={i.type === "notebook" ? "notebook" : "doc"} title={i.name}
              sub={<><span title={fullDate(i.archivedAt)}>Archived {ago(i.archivedAt)}</span>{i.size ? ` · ${size(i.size)}` : ""}</>} />
          ))}
        </Group>
      )}
    </div>
  );
}
