// Paprika (docs/design/spec.html; the prototype's #paprika), built as the Obsidian page is: on top how the sync with
// Paprika is doing, Sync now, the rmPaprika app on each linked tablet and Pause everything; then Settings in folds:
// How often, Account and Advanced, with Recent activity and Disconnect last. Putting the app on a tablet that is not
// linked is in the documentation; the page keeps only the settings file's download. One page; the old addresses of its
// sub-pages open it too.
import { useCallback, useState } from "react";
import { useHistory } from "react-router-dom";
import apiService from "../../services/api.service";
import { Action } from "../../ui/action";
import { Dialog } from "../../ui/Dialog";
import { toast, reason } from "../../ui/toast";
import { ago } from "../../ui/time";
import { useLiveReload } from "../../ui/live";
import useWhileVisible from "../../ui/useWhileVisible";
import { RMPAPRIKA, copy, download } from "../../ui/clientFiles";
import { Button, Empty, ErrorBox, Field, Folds, Group, LinkButton, Loading, Notice, PageHead, Row, Select, Status, Switch } from "../../ui/kit";
import { paprikaState } from "./integrationStates";
import { Back, Copy, NoTablet, Section, TabletPiece } from "./parts";

// the steps for a tablet that is not linked, in the documentation
export const BY_HAND = "https://github.com/MaymiPR/rmfakecloud-rs/blob/main/docs/usage/paprika.md#without-a-linked-tablet";
const OPEN_PACES = { 15: "Every 15 seconds", 30: "Every 30 seconds", 60: "Every minute", 120: "Every 2 minutes", 300: "Every 5 minutes", 0: "Only on refresh" };
const IDLE_PACES = { 300: "Every 5 minutes", 900: "Every 15 minutes", 3600: "Every hour", 0: "Never" };

const when = (seconds) => ago(new Date(seconds * 1000).toISOString());
const clock = (seconds) => new Date(seconds * 1000).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
const paceWord = (value, options) => options[value] || `Every ${value} seconds`;

// A pace as the one select; a pace set by hand that is none of the choices is offered as it is.
function Pace({ label, value, options, onChange }) {
  const all = String(value) in options ? options : { ...options, [value]: paceWord(value, options) };
  const order = Object.keys(all).sort((a, b) => (Number(a) || 1e9) - (Number(b) || 1e9));
  return <Select name={label} label={label} value={String(value)} options={order.map((v) => ({ value: v, label: all[v] }))} onChange={(v) => onChange(Number(v))} />;
}

// What was read, in one line: when, the pantry, each list, what waits to go to Paprika, whether the app is open.
function readLine(st) {
  if (!st.loaded) return st.checked ? `Asked ${when(st.checked)}` : "Paprika is read within a few seconds";
  const parts = [st.checked ? `Read ${when(st.checked)}` : "Read", `${st.pantry} in the pantry`, ...(st.lists || []).map((l) => `${l.toBuy} to buy on ${l.name}`)];
  if (st.waiting > 0) parts.push(`${st.waiting} ${st.waiting === 1 ? "change" : "changes"} on the way to Paprika`);
  if (st.appOpen) parts.push("the app is open");
  return parts.join(" · ");
}

// The state in one word, the same words as the Obsidian page: Connected, Paused, Failed, or Starting.
function stateWord(state, paused) {
  if (paused) return ["", "Paused"];
  if (state.mood === "ok") return ["ok", "Connected"];
  if (state.mood === "paused") return ["", "Paused"];
  if (state.mood === "warn") return ["warn", "Failed"];
  return ["busy", "Starting"];
}

// The key the app signs in with, made here while there is none: config.qml downloads with it, and it shows once.
function KeyAction({ onMade }) {
  return (
    <Action label="Download config.qml" small confirm={false} spec={{
      title: "Download config.qml", go: "Download config.qml", steps: ["Making a key"],
      failed: (e) => reason(e),
      run: async () => {
        const r = await apiService.paprikaToken();
        download("config.qml", r.configQml);
        onMade();
        return {
          done: "config.qml is downloaded", sub: "The key in it, shown this once:",
          next: <div className="cn-copy cn-key"><pre aria-label="Key">{r.token}</pre><Copy text={r.token} /></div>,
        };
      },
    }} />
  );
}

// The recent activity, as on the Obsidian page: newest first, each line its time and one sentence.
function ActivityDialog({ log, onClose }) {
  const lines = [...log].reverse();
  return (
    <Dialog title="Recent activity" onClose={onClose}
      footer={<>{lines.length > 0 && <Button onClick={() => copy(lines.join("\n"))}>Copy all</Button>}<Button variant="primary" onClick={onClose}>Close</Button></>}>
      {lines.length === 0 ? <p className="muted">Nothing here.</p> : (
        <Group className="cn-dialog-list">
          {lines.map((l, i) => <Row key={`${i} ${l}`} keep title={l} />)}
        </Group>
      )}
    </Dialog>
  );
}

function HeartbeatDialog({ value, onClose, onSave }) {
  const [url, setUrl] = useState(value || "");
  return (
    <Dialog title="Heartbeat address" onClose={onClose} onSubmit={() => onSave(url.trim())}
      footer={<><Button onClick={onClose}>Cancel</Button><Button type="submit" variant="primary">Save</Button></>}>
      <p className="sheet-text">Called after every good sync, at most once a minute. Empty: none is called.</p>
      <Field label="Address" type="url" name="heartbeat" value={url} onChange={(e) => setUrl(e.target.value)} placeholder="https://status.example.com/api/push/CHANGE_ME" spellCheck="false" autoComplete="off" autoFocus />
    </Dialog>
  );
}

function LoginDialog({ email, onClose, onSaved }) {
  const [form, setForm] = useState({ email: email || "", password: "" });
  const set = (e) => setForm({ ...form, [e.target.name]: e.target.value });
  return (
    <Dialog title="Change the login" onClose={onClose}
      footer={<>
        <Button onClick={onClose}>Cancel</Button>
        <Action label="Sign in" variant="primary" confirm={false} spec={{
          title: "Sign in", go: "Sign in", steps: ["Signing in at Paprika"], failed: (e) => reason(e),
          run: async () => {
            if (!form.email.trim() || !form.password) throw new Error("Enter the email and the password of the Paprika account.");
            await apiService.paprikaConnect(form.email.trim(), form.password);
            onSaved();
            return { done: "Signed in" };
          },
        }} />
      </>}>
      <Field label="Paprika email" type="email" name="email" value={form.email} onChange={set} autoComplete="off" spellCheck="false" />
      <Field label="Paprika password" type="password" name="password" value={form.password} onChange={set} autoComplete="new-password" autoFocus />
    </Dialog>
  );
}

export default function Paprika() {
  const [o, setO] = useState(null);
  const [failed, setFailed] = useState("");
  const [links, setLinks] = useState(null);
  const [dialog, setDialog] = useState(null);
  const [shown, setShown] = useState(null);
  // a key made here keeps its result (the key, shown once) after the page reads that a key exists
  const [made, setMade] = useState(false);
  const history = useHistory();
  const load = useCallback(() => {
    apiService.paprika().then((r) => { setO(r); setFailed(""); }).catch((e) => setFailed(reason(e)));
  }, []);
  useLiveReload(load);
  // the status moves by itself: when Paprika was asked, whether the app is open
  useWhileVisible(load, 10000);
  const loadLinks = useCallback(() => {
    apiService.listTabletLinks().then((r) => setLinks(r.links.filter((l) => l.linked && !l.unpaired))).catch(() => setLinks([]));
  }, []);
  useWhileVisible(loadLinks, 30000);

  const head = <><Back /><PageHead title="Paprika" /></>;
  if (failed && !o) return <div className="page narrow">{head}<ErrorBox what="Paprika" why={`${failed}. The login and the lists are safe.`} onRetry={load} /></div>;
  if (!o) return <div className="page narrow">{head}<Loading rows={3} label="Loading Paprika" /></div>;
  if (!o.connected) {
    return (
      <div className="page narrow">
        <Back />
        <Group>
          <Empty icon="rmpaprika" title="No Paprika account connected" action={<LinkButton to="/connections/add/paprika" variant="primary">Connect Paprika</LinkButton>} />
        </Group>
      </div>
    );
  }
  const st = o.status || {};
  const state = paprikaState(o);
  const paused = state.mood === "paused";
  const word = stateWord(state, o.paused);
  const change = (patch, done) => apiService.paprikaSettings(patch).then(() => { toast.success(done); load(); }).catch((e) => { toast.error(reason(e)); load(); });
  const linked = links || [];
  return (
    <div className="page narrow">
      {head}
      {/* what failed and what to do in one sentence; the server's own words folded under Details */}
      {st.error && !paused && (
        <Notice kind="bad">
          <b>The last sync failed.</b> Sync now tries again; if Paprika refuses the login, change it under Account.
          <details className="pk-details"><summary>Details</summary><pre>{st.error}</pre></details>
        </Notice>
      )}
      {paused && <Notice kind="info">Paprika asked for a pause until {clock(st.pausedUntil)}. The lists are read again then.</Notice>}
      <Group className="pk-status">
        <Row icon="rmpaprika" title="Sync" sub={readLine(st)} meta={<Status mood={word[0]}>{word[1]}</Status>}>
          <Action label="Sync now" small confirm={false} spec={{
            title: "Sync now", go: "Sync now", steps: ["Asking Paprika"], toast: false, failed: (e) => reason(e),
            run: async () => { await apiService.paprikaCheck(); load(); return { done: "Read just now" }; },
          }} />
        </Row>
        {links && linked.length === 0 && <NoTablet title="rmPaprika app" />}
        {linked.map((l) => <TabletPiece key={l.device} l={l} count={linked.length} field="paprika" client="rmpaprika" title="rmPaprika app" onDone={() => { load(); loadLinks(); }} />)}
        <Row title="Pause everything" keep>
          <Switch label="Pause everything" checked={!!o.paused} onChange={(v) => change({ paused: v }, v ? "Paused" : "No longer paused")} />
        </Row>
      </Group>

      <Section>Settings</Section>
      <Folds open={shown} onOpen={setShown} items={[
        { id: "pk-often", icon: "clock", title: "How often", children: (<>
          <Row title="While the app is open">
            <Pace label="While the app is open" value={o.interval} options={OPEN_PACES} onChange={(v) => change({ interval: v }, "Saved")} />
          </Row>
          <Row title="While the app is closed">
            <Pace label="While the app is closed" value={o.idle} options={IDLE_PACES} onChange={(v) => change({ idle: v }, "Saved")} />
          </Row>
        </>) },
        { id: "pk-account", icon: "user", title: "Account", children: (<>
          <Row title="Paprika login" sub={o.email}>
            <Button small variant="quiet" onClick={() => setDialog("login")}>Change</Button>
          </Row>
          <Row title="Without a linked tablet" sub={[`rmPaprika ${RMPAPRIKA.version}`, ...(o.token && !made ? ["Key made"] : [])].join(" · ")}>
            <a className="btn small quiet" href={BY_HAND} target="_blank" rel="noopener noreferrer">Steps</a>
            {(!o.token || made) && <KeyAction onMade={() => { setMade(true); load(); }} />}
          </Row>
        </>) },
        { id: "pk-advanced", icon: "gear", title: "Advanced", word: o.heartbeat ? "Heartbeat" : null, children: (<>
          <Row title="Heartbeat address" sub={o.heartbeat || undefined} meta={o.heartbeat ? null : <Status>None</Status>}>
            <Button small variant="quiet" onClick={() => setDialog("heartbeat")}>{o.heartbeat ? "Change" : "Set"}</Button>
          </Row>
          <Row title="Recent activity">
            <Button small variant="quiet" onClick={() => setDialog("activity")}>Show</Button>
          </Row>
          <Row title="Paprika">
            <Action label="Disconnect" variant="danger" small spec={{
              title: "Disconnect Paprika?", go: "Disconnect", danger: true, steps: ["Disconnecting"], failed: (e) => reason(e),
              does: `rmfakecloud-rs forgets the login and the app's key. Nothing changes in Paprika.${st.waiting > 0 ? ` ${st.waiting} ${st.waiting === 1 ? "change" : "changes"} not yet in Paprika ${st.waiting === 1 ? "is" : "are"} lost.` : ""}`,
              tablet: "Nothing restarts. The app on the tablet stops until Paprika is connected again and Install or Repair gives it a new key.",
              requires: st.waiting > 0 ? "I understand these changes are lost." : undefined,
              run: async () => { await apiService.paprikaDisconnect(); history.push("/connections"); return { done: "Disconnected" }; },
            }} />
          </Row>
        </>) },
      ]} />

      {dialog === "heartbeat" && (
        <HeartbeatDialog value={o.heartbeat} onClose={() => setDialog(null)}
          onSave={(url) => { setDialog(null); change({ heartbeat: url }, url ? "Saved: it is called after the next good sync" : "No address is called"); }} />
      )}
      {dialog === "activity" && <ActivityDialog log={st.log || []} onClose={() => setDialog(null)} />}
      {dialog === "login" && <LoginDialog email={o.email} onClose={() => setDialog(null)} onSaved={() => { setDialog(null); load(); }} />}
    </div>
  );
}
