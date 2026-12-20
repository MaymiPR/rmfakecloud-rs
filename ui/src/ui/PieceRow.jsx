import { confirm } from "./Dialog";
import { StateRow, UpdateDot } from "./integration";

export { UpdateDot };

// One piece the tablet link installs, in one of four states, each a word with its colour and the one button that
// state needs: Not installed (red, Install), Installed (green, no button), Update (yellow, Update), Changed on the
// tablet (yellow, Reinstall, which asks first). The server works the state out from what the tablet has against its
// pins; a piece it does not know yet shows `desc` and its `button`.
const MARK = { none: ["bad", "Not installed"], current: ["good", "Installed"], update: ["warn", "Update"], changed: ["warn", "Changed"] };
const BUTTON = { none: "Install", update: "Update", changed: "Reinstall" };

// A client's config.qml on the tablet, checked by the server: its token works, or it does not and Repair writes it
// again. "lately": the file is right, but the interface still sends an older token.
const CONFIG = {
  ok: ["good", "Connected", ""],
  refused: ["bad", "Token refused", "The tablet's token no longer works."],
  address: ["bad", "Old address", "The tablet calls another address."],
  lately: ["bad", "Token refused", "The tablet still sends an older token."],
};

// A piece's state as [tone, word]; grey and empty while it is not known.
export const pieceMark = (piece) => MARK[piece?.state] || ["unknown", ""];

// What happens on software a piece was not tested on, said once before it is tried.
export const ANYWAY_TEXT = (version) => `Not tested on ${version}. The entry may not appear, or the interface may not start; then the files before are put back and it starts again.`;

// How an install tried on untested software went, for its row.
export const triedText = (t) => (!t ? "" : t.worked ? `Worked on this tablet on ${t.version}.` : `Did not work on ${t.version}: put back.`);

// The line under the name: the why while it is not there, the version once it is, what moves on an update.
const detail = (p, desc) => ({
  none: desc,
  current: p?.installed ? `Version ${p.installed}.` : desc,
  update: p?.repair ? "A software update took its system files: Update puts them back." : p?.installed ? `${p.installed} to ${p.pinned}.` : p?.pinned ? `To ${p.pinned}.` : desc,
  changed: "Changed on the tablet.",
}[p?.state]);

// `onRemove` adds a quiet Remove. `config` is the client's config.qml state ({state}); with `onRepair`, a refused one shows Repair.
// `onRun(replace, anyway)` installs; `replace` is true for Reinstall. `extra` follows any state. `button` names the
// button while the state is not known; `current` is a quiet button kept once it is installed (none by default).
// Without `onRun` (the link is older than this server's) the row shows its state only. `untested` is the tablet's
// software when the piece was not tested on it: its button says "anyway" and asks first; `tried` is how it went.
// `optional`: a piece the tablet does without, so Not installed is grey, not a fault.
export default function PieceRow({ name, piece, desc, extra, busy, onRun, button, current, config, onRepair, onRemove, untested, tried, optional }) {
  const cfg = piece?.state === "current" || piece?.state === "changed" ? CONFIG[config?.state] : null;
  const broken = cfg && cfg[0] === "bad";
  const mark = cfg && (broken || piece?.state === "current") ? cfg : optional && piece?.state === "none" ? ["unknown", "Not installed"] : MARK[piece?.state];
  const text = broken ? cfg[2] : piece ? detail(piece, desc) : desc;
  const plain = !piece ? button : piece.state === "current" ? current : BUTTON[piece.state];
  const quiet = piece?.state === "current";
  const label = plain && untested && !quiet ? `${plain.split(" ")[0]} anyway` : plain;
  const run = async () => {
    if (untested && !quiet) {
      if (!await confirm({ title: `${label} ${name}?`, text: ANYWAY_TEXT(untested), action: label })) return;
      onRun(piece?.state === "changed", true);
      return;
    }
    if (piece?.state === "changed" && !await confirm({ title: `Reinstall ${name}?`, text: "Replaces what was changed on the tablet.", action: "Reinstall" })) return;
    onRun(piece?.state === "changed");
  };
  return (
    <StateRow name={name} desc={[text, triedText(tried), extra].filter(Boolean).join(" ")} tone={mark?.[0]} word={mark?.[1]}>
      {onRemove && <button type="button" className="btn small quiet" disabled={!!busy} onClick={onRemove}>Remove</button>}
      {broken && onRepair && <button type="button" className="btn" disabled={!!busy} onClick={onRepair}>Repair</button>}
      {!broken && onRun && label && <button type="button" className={`btn${quiet ? " small quiet" : ""}`} disabled={!!busy} onClick={run}>{label}</button>}
    </StateRow>
  );
}
