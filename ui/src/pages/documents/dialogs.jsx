import { useEffect, useState } from "react";
import Select from "../../ui/Select";
import apiService from "../../services/api.service";
import { Dialog } from "../../ui/Dialog";
import Icon from "../../ui/Icon";
import { Button, Field, Notice } from "../../ui/kit";
import { reason } from "../../ui/toast";

const Cancel = ({ onClose }) => <Button variant="quiet" onClick={onClose}>Cancel</Button>;
const Go = ({ disabled, children }) => <Button type="submit" variant="primary" disabled={disabled}>{children}</Button>;

// `allowEmpty` lets an empty name through, for names that have a fallback.
export function NameDialog({ title, label, action, initial = "", hint, allowEmpty, onClose, onSave }) {
  const [name, setName] = useState(initial);
  const ok = allowEmpty || name.trim() !== "";
  return (
    <Dialog title={title} onClose={onClose} onSubmit={() => ok && onSave(name.trim())}
      footer={<><Cancel onClose={onClose} /><Go disabled={!ok}>{action}</Go></>}>
      <Field label={label} help={hint} type="text" value={name} autoFocus onFocus={(e) => e.target.select()} onChange={(e) => setName(e.target.value)} />
    </Dialog>
  );
}

// every folder with its depth, leaving out the items being moved and what is inside them
const folders = (entries, excluded, depth = 0) =>
  (entries || []).filter((e) => e.isFolder && !excluded.includes(e.id)).flatMap((e) => [
    { id: e.id, name: e.name, depth },
    ...folders(e.children, excluded, depth + 1),
  ]);

export function MoveDialog({ items, tree, onClose, onMove }) {
  const [target, setTarget] = useState("");
  const options = folders(tree, items.map((i) => i.id));
  const what = items.length === 1 ? `"${items[0].name}"` : `${items.length} items`;
  return (
    <Dialog title={`Move ${what} to`} onClose={onClose} onSubmit={() => onMove(target)}
      footer={<><Cancel onClose={onClose} /><Go>Move here</Go></>}>
      {/* the places as the kit's rows, each a label around its radio, folders indented by how deep they are */}
      <div className="k-group doc-places" role="radiogroup" aria-label="Folder">
        <label className="k-row keep">
          <span className="lead"><input type="radio" name="target" checked={target === ""} onChange={() => setTarget("")} /></span>
          <span className="ri"><Icon name="files" /></span>
          <div className="main"><div className="t">My files</div></div>
        </label>
        {options.map((f) => (
          <label key={f.id} className="k-row keep" style={f.depth ? { paddingLeft: `calc(var(--s-4) + ${f.depth} * var(--s-5))` } : undefined}>
            <span className="lead"><input type="radio" name="target" checked={target === f.id} onChange={() => setTarget(f.id)} /></span>
            <span className="ri"><Icon name="folder" /></span>
            <div className="main"><div className="t">{f.name}</div></div>
          </label>
        ))}
      </div>
    </Dialog>
  );
}

export function ShareDialog({ items, onClose, onShare }) {
  const [users, setUsers] = useState(null);
  const [error, setError] = useState("");
  const [to, setTo] = useState("");
  useEffect(() => {
    apiService.shareTargets().then((u) => { setUsers(u); setTo(u[0] || ""); }).catch((e) => setError(reason(e)));
  }, []);
  const what = items.length === 1 ? `"${items[0].name}"` : `${items.length} documents`;
  return (
    <Dialog title={`Share a copy of ${what}`} onClose={onClose} onSubmit={() => to && onShare(to)}
      footer={<><Cancel onClose={onClose} /><Go disabled={!to}>Share a copy</Go></>}>
      {error && <Notice kind="bad">{error}</Notice>}
      {users && users.length === 0 && (
        <p className="sheet-text">No other accounts.</p>
      )}
      {users && users.length > 0 && (
        <>
          <div className="k-field">
            <label>With</label>
            <Select name="with" label="With" value={to} onChange={setTo} options={users.map((u) => ({ value: u, label: u }))} />
          </div>
        </>
      )}
    </Dialog>
  );
}

// Asks which kind of file to save. One press picks the format and starts the download.
export function DownloadDialog({ items, onClose, onPick }) {
  const docs = items.filter((i) => !i.isFolder);
  const what = docs.length === 1 ? `"${docs[0].name}"` : `${docs.length} documents`;
  return (
    <Dialog title={`Download ${what} as`} onClose={onClose} footer={<Cancel onClose={onClose} />}>
      {/* the two formats as the kit's rows: one press picks it */}
      <div className="k-group doc-formats">
        <button type="button" className="k-row" autoFocus onClick={() => onPick("pdf")}>
          <span className="ri"><Icon name="doc" /></span>
          <div className="main"><div className="t"><strong>PDF</strong></div><div className="s">With your notes</div></div>
        </button>
        <button type="button" className="k-row" onClick={() => onPick("rmdoc")}>
          <span className="ri"><Icon name="notebook" /></span>
          <div className="main"><div className="t"><strong>reMarkable file</strong></div><div className="s">.rmdoc, notes stay editable</div></div>
        </button>
      </div>
    </Dialog>
  );
}
