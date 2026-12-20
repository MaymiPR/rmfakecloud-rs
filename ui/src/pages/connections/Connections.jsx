// Connections (docs/design/spec.html; the prototype's #connections, #conn-add, the setup pages and #storage): the
// list, Add a connection, each kind's setup, and a page for each connection that is a name and a form. Obsidian,
// Paprika and Mods have pages of their own.
import { useCallback, useEffect, useState } from "react";
import { Route, Switch, useHistory, useLocation, useParams } from "react-router-dom";
import apiService from "../../services/api.service";
import { Action } from "../../ui/action";
import { toast, reason } from "../../ui/toast";
import { useAuthState } from "../../common/useAuthContext";
import { Button, Check, Empty, ErrorBox, Field, Fold, Group, Kinds, LinkButton, Loading, Notice, PageHead, Row, SetupSteps, Status, Tag } from "../../ui/kit";
import { modsState, obsidianState, paprikaState } from "./integrationStates";
import { Back, Copy } from "./parts";

// The kinds, in the order Add a connection offers them: icon, name, one line, and for the ones set up once per account
// the page they open.
const KINDS = [
  { id: "obsidian", icon: "rmobsidian", name: "Obsidian", sub: "Notes and notebooks, both ways", own: "/connections/obsidian" },
  { id: "paprika", icon: "rmpaprika", name: "Paprika", sub: "Pantry and grocery lists", own: "/connections/paprika" },
  { id: "smb", icon: "nas", name: "SMB", sub: "Books and papers from a shared folder" },
  { id: "dropbox", icon: "cloud", name: "Dropbox", sub: "Files in the tablet's menu" },
  { id: "google", icon: "cloud", name: "Google Drive", sub: "Files in the tablet's menu" },
  { id: "onedrive", icon: "cloud", name: "OneDrive", sub: "Files in the tablet's menu" },
  { id: "webdav", icon: "disk", name: "WebDAV", sub: "Files from your own server" },
  { id: "ftp", icon: "disk", name: "FTP", sub: "Files from your own server" },
  { id: "localfs", icon: "folder", name: "A folder on this server", sub: "Files put next to the server" },
  { id: "ics", icon: "calendar", name: "Calendar", sub: "A calendar from its link" },
  { id: "slack", icon: "chat", name: "Slack", sub: "Send a page to a channel" },
  { id: "webhook", icon: "chat", name: "Messaging webhook", sub: "Send a page to an address" },
  { id: "mods", icon: "box", name: "Mods", sub: "Vellum's mod list for your tablets", own: "/mods", admin: true },
];
const kindOf = (id) => KINDS.find((k) => k.id === id) || { id, icon: "plug", name: id, sub: "" };

// connected by signing in at the provider, not with fields
const CLOUD = ["dropbox", "google", "onedrive"];
const CLOUD_ENV = {
  dropbox: ["RM_DROPBOX_APP_KEY", "RM_DROPBOX_APP_SECRET"],
  google: ["RM_GOOGLE_CLIENT_ID", "RM_GOOGLE_CLIENT_SECRET"],
  onedrive: ["RM_ONEDRIVE_CLIENT_ID", "RM_ONEDRIVE_CLIENT_SECRET"],
};
const callbackAddress = () => `${window.location.origin}/ui/api/integrations/oauth/callback`;

// What an administrator does once per provider: make an app there, then put its two keys in .env. Each step: the
// text, and a page to open.
const CLOUD_SETUP = {
  dropbox: {
    id: "App key",
    secret: "App secret",
    steps: [
      ["Make an app: Scoped access, Full Dropbox, any name.", "https://www.dropbox.com/developers/apps/create", "Open the Dropbox App Console"],
      ["On its Permissions tab, tick files.metadata.read, files.content.read and files.content.write, then Submit."],
      ["On its Settings tab, add the address below under Redirect URIs."],
      ["Copy the App key and App secret from the Settings tab into the boxes below."],
    ],
  },
  google: {
    id: "Client ID",
    secret: "Client secret",
    steps: [
      ["Make a project, then turn on the Google Drive API in it.", "https://console.cloud.google.com/apis/library/drive.googleapis.com", "Open the Drive API"],
      ["Open Google Auth Platform and choose Get started: any app name, your email, audience External.", "https://console.cloud.google.com/auth/overview", "Open Google Auth Platform"],
      ["Under Audience, choose Publish app: an app left in testing is signed out after 7 days."],
      ["Under Clients, make a client of type Web application, with the address below as an authorized redirect URI."],
      ["Copy its Client ID and Client secret into the boxes below."],
    ],
    note: "When you connect, Google says the app is not verified: it is your own app, so choose Advanced, then continue.",
  },
  onedrive: {
    id: "Application (client) ID",
    secret: "Client secret value",
    steps: [
      ["New registration: accounts in any organizational directory and personal Microsoft accounts; a redirect URI of type Web, the address below.", "https://entra.microsoft.com/#view/Microsoft_AAD_RegisteredApps/ApplicationsListBlade", "Open App registrations"],
      ["Under API permissions, add the delegated Microsoft Graph permissions Files.ReadWrite and offline_access."],
      ["Under Certificates & secrets, add a client secret."],
      ["Copy the Application (client) ID from Overview and the secret's Value into the boxes below."],
    ],
    note: "Microsoft's client secrets end after 24 months at most: renew it in time.",
  },
};

const isAdmin = (user) => !!user && !!user.Roles && user.Roles[0] === "Admin";

// How a state of integrationStates.js shows: its mood as a dot, its title as the word.
const MOOD = { ok: "ok", warn: "warn", paused: "", "": "busy" };
const StateWord = ({ state }) => <Status mood={MOOD[state.mood] ?? ""}>{state.title}</Status>;

// A NAS's last check: checked as the list loads, so its row says how it is doing without a press on Test.
function nasStatus(check, checking) {
  if (checking) return <Status mood="busy">Checking</Status>;
  if (!check) return <Status>Not checked yet</Status>;
  return check.ok ? <Status mood="ok">Works</Status> : <Status mood="bad">Can not connect</Status>;
}

// The form of a connection's fields, as typed; `set` takes an input's change.
function useForm(initial) {
  const [form, setForm] = useState(initial);
  const [edits, setEdits] = useState(0);
  const set = (e) => {
    setForm((f) => ({ ...f, [e.target.name]: e.target.type === "checkbox" ? e.target.checked : e.target.value }));
    setEdits((n) => n + 1);
  };
  const put = (name, value) => { setForm((f) => ({ ...f, [name]: value })); setEdits((n) => n + 1); };
  return { form, set, put, edits };
}

const blank = (i) => ({
  name: i?.Name || "",
  provider: i?.Provider || "",
  username: i?.Username || "",
  password: "",
  address: i?.Address || "",
  activetransfers: !!i?.ActiveTransfers,
  insecure: !!i?.Insecure,
  accesstoken: "",
  path: i?.Path || "",
  endpoint: i?.Endpoint || "",
  channel: i?.Channel || "",
  share: i?.Share || "",
});

// The fields of a kind that is a form: `parts` as [title, fields] for the steps a new one is set up in, and its name.
// `saved` is the connection as the server keeps it.
function kindFields({ kind, form, set, put, saved }) {
  const text = (field, label, extra = {}, help) => (
    <Field label={label} help={help} type="text" name={field} value={form[field]} onChange={set} autoComplete="off" spellCheck="false" {...extra} />
  );
  const keepsPassword = saved && saved.PasswordSet ? "Saved. Empty keeps it." : "";
  const insecure = (
    <label className="cn-check"><Check checked={form.insecure} onChange={(v) => put("insecure", v)} label="Accept an invalid TLS certificate" />Accept an invalid TLS certificate</label>
  );
  let parts;
  if (kind === "smb") {
    parts = [
      ["Where is it?", <>
        {text("address", "NAS", { placeholder: "192.0.2.10" }, "A name or an address.")}
        {text("share", "Share", { placeholder: "books" })}
        {text("path", "Folder in the share", { placeholder: "Empty: the whole share" })}
      </>],
      ["Sign in", <>
        {text("username", "User name")}
        {text("password", "Password", { type: "password", autoComplete: "new-password", placeholder: keepsPassword })}
        <p className="faint">Its PDF and EPUB files show on the tablet under Import files. Nothing is written to the NAS.</p>
      </>],
    ];
  } else if (kind === "webdav" || kind === "ftp") {
    parts = [
      ["Where is it?", <>
        {text("address", "Server address", { placeholder: kind === "ftp" ? "ftp.example.com:21" : "https://example.com/dav" })}
        {kind === "ftp" && <label className="cn-check"><Check checked={form.activetransfers} onChange={(v) => put("activetransfers", v)} label="Use active transfers" />Use active transfers</label>}
        {insecure}
      </>],
      ["Sign in", <>
        {text("username", "User name")}
        {text("password", "Password", { type: "password", autoComplete: "new-password", placeholder: keepsPassword })}
      </>],
    ];
  } else if (kind === "localfs") {
    parts = [["Which folder?", text("path", "Folder on the server", { placeholder: "/data/library" })]];
  } else if (kind === "ics") {
    parts = [["Where is it?", <>{text("address", "Calendar address", { placeholder: "https://example.com/calendar.ics" })}{insecure}</>]];
  } else if (kind === "slack") {
    parts = [["Where it posts", <>
      {text("accesstoken", "Bot token", { type: "password", placeholder: saved && saved.AccesstokenSet ? "Saved. Empty keeps it." : "xoxb-..." })}
      {text("channel", "Channel ID", { placeholder: "C0123456789" })}
    </>]];
  } else if (kind === "webhook") {
    parts = [["Where it posts", text("endpoint", "Webhook address", { placeholder: "https://automation.example.com/webhook/123" })]];
  } else {
    parts = [];
  }
  return { parts, nameField: text("name", "Name on the tablet", {}, "Shown in the tablet's menu.") };
}

// The same fields in one box, as a connection's own page edits them.
function KindFields(props) {
  const { parts, nameField } = kindFields(props);
  return <>{nameField}{parts.map(([, body], i) => <div key={i}>{body}</div>)}</>;
}

const toSave = (form, kind, id) => ({ ...form, provider: kind, ...(id ? { id } : {}) });
const named = (form) => {
  if (!form.name.trim()) throw new Error("Give it a name: it is shown in the tablet's menu.");
};

// The test of a NAS with what is typed (the saved password when its box is empty): it connects and lists the folder.
function NasTest({ form, id }) {
  return (
    <Action label="Test" confirm={false} spec={{
      title: "Test the NAS", go: "Test", steps: ["Reaching the NAS", "Opening the share"], toast: false,
      failed: (e) => `Can not connect: ${reason(e)}`,
      run: async (report) => {
        report(0);
        const r = await apiService.smbTest({ ...form, provider: "smb", id: id || "" });
        if (!r.ok) throw new Error(r.message);
        return { done: "Works", sub: r.message };
      },
    }} />
  );
}

// ---------- the list ----------

function List() {
  const [list, setList] = useState(null);
  const [failed, setFailed] = useState("");
  const [obsidian, setObsidian] = useState(null);
  const [paprika, setPaprika] = useState(null);
  const [mods, setMods] = useState(null);
  const [waiting, setWaiting] = useState({});
  const [checking, setChecking] = useState({});
  const { state: { user } } = useAuthState();
  const admin = isAdmin(user);
  const location = useLocation();
  const history = useHistory();

  const checkNas = useCallback((id) => {
    const put = (check) => setList((l) => l && l.map((x) => (x.ID === id ? { ...x, Check: check } : x)));
    setChecking((c) => ({ ...c, [id]: true }));
    apiService.smbCheck(id).then(put).catch((e) => put({ ok: false, message: reason(e) }))
      .finally(() => setChecking((c) => { const n = { ...c }; delete n[id]; return n; }));
  }, []);
  const load = useCallback(() => {
    setFailed("");
    apiService.listintegration().then((l) => {
      setList(l || []);
      (l || []).filter((i) => i.Provider === "smb").forEach((i) => checkNas(i.ID));
    }).catch((e) => setFailed(reason(e)));
  }, [checkNas]);
  useEffect(load, [load]);
  useEffect(() => { apiService.obsidian().then(setObsidian).catch(() => setObsidian(null)); }, []);
  useEffect(() => { apiService.paprika().then(setPaprika).catch(() => setPaprika(null)); }, []);
  useEffect(() => { if (admin) apiService.mods().then(setMods).catch(() => setMods(null)); }, [admin]);
  // the tablets' extras that wait for an update, by connection
  useEffect(() => {
    apiService.listTabletLinks()
      .then((r) => {
        const count = (field) => r.links.filter((l) => l.linked && !l.unpaired && ["update", "changed"].includes(l.pieces?.[field]?.state)).length;
        setWaiting({ obsidian: count("obsidian"), paprika: count("paprika") });
      })
      .catch(() => setWaiting({}));
  }, []);
  // back from a provider's sign-in
  useEffect(() => {
    const q = new URLSearchParams(location.search);
    if (q.get("connected")) toast.success(`Connected "${q.get("connected")}"`);
    if (q.get("oauth_error")) toast.error(`Could not connect: ${q.get("oauth_error")}`);
    if (q.get("connected") || q.get("oauth_error")) history.replace("/connections");
  }, [location.search, history]);

  const add = <LinkButton to="/connections/add" variant="primary" icon="plus">Add a connection</LinkButton>;
  const head = <PageHead title="Connections" lead="What your tablets can reach: notes, recipes and files.">{add}</PageHead>;
  if (failed) return <div className="page narrow">{head}<ErrorBox what="your connections" why={`${failed}. Your connections are safe.`} onRetry={load} /></div>;
  if (!list) return <div className="page narrow">{head}<Loading rows={3} label="Loading your connections" /></div>;
  const own = list.filter((i) => i.Provider !== "obsidianfiles");
  const none = own.length === 0 && !obsidian?.connected && !paprika?.connected && !mods?.added;
  const updates = (n) => (n > 0 ? <Tag kind="accent">{n === 1 ? "Update" : `${n} updates`}</Tag> : null);
  return (
    <div className="page narrow">
      {head}
      {none ? (
        <Group>
          <Empty icon="plug" title="No connections yet" action={<LinkButton to="/connections/add" variant="primary">Add a connection</LinkButton>}>
            Bring notes, recipes or files to your tablet. Each takes a minute or two.
          </Empty>
        </Group>
      ) : (
        <>
          <Group className="cn-list">
            {obsidian?.connected && (
              <Row icon="rmobsidian" title="Obsidian" sub={`Vault ${obsidian.vault?.database || ""}`} to="/connections/obsidian" data-kind="obsidian"
                meta={<>{updates(waiting.obsidian)}<StateWord state={obsidianState(obsidian)} /></>} />
            )}
            {paprika?.connected && (
              <Row icon="rmpaprika" title="Paprika" sub={paprika.email} to="/connections/paprika" data-kind="paprika"
                meta={<>{updates(waiting.paprika)}<StateWord state={paprikaState(paprika)} /></>} />
            )}
            {mods?.added && (
              <Row icon="box" title="Mods" sub="Vellum's mod list for your tablets" to="/mods" data-kind="mods"
                meta={<>{updates(mods.tablets.reduce((n, t) => n + t.upgrades, 0))}<StateWord state={modsState(mods)} /></>} />
            )}
            {own.map((i) => {
              const k = kindOf(i.Provider);
              const bad = i.Provider === "smb" && !checking[i.ID] && i.Check && !i.Check.ok;
              const status = i.Provider === "smb" ? nasStatus(i.Check, checking[i.ID])
                : CLOUD.includes(i.Provider) && !i.Connected ? <Status mood="warn">Sign in again</Status>
                  : <Status mood="ok">On</Status>;
              return (
                <Row key={i.ID} icon={k.icon} title={i.Name} to={`/connections/item/${i.ID}`} data-kind={i.Provider} meta={status}
                  sub={bad ? <span className="cn-reason">{k.name}: {i.Check.message}</span> : k.name} />
              );
            })}
          </Group>
        </>
      )}
    </div>
  );
}

// ---------- Add a connection ----------

function AddKinds() {
  const { state: { user } } = useAuthState();
  const admin = isAdmin(user);
  const [taken, setTaken] = useState({});
  useEffect(() => {
    Promise.all([
      apiService.obsidian().catch(() => null),
      apiService.paprika().catch(() => null),
      admin ? apiService.mods().catch(() => null) : null,
    ]).then(([o, p, m]) => setTaken({ obsidian: !!o?.connected, paprika: !!p?.connected, mods: !!m?.added }));
  }, [admin]);
  const kinds = KINDS.filter((k) => (!k.admin || admin) && !taken[k.id]);
  return (
    <div className="page narrow">
      <Back />
      <PageHead title="What do you want on the tablet?" lead="Pick one. Each takes a minute or two." />
      <Kinds label="Kinds of connection" items={kinds.map((k) => ({ to: `/connections/add/${k.id}`, icon: k.icon, name: k.name, sub: k.sub }))} />
    </div>
  );
}

// ---------- each kind's setup ----------

function CloudGuide({ kind }) {
  const { state: { user } } = useAuthState();
  const [keys, setKeys] = useState({ id: "", secret: "" });
  const name = kindOf(kind).name;
  if (!isAdmin(user)) {
    return <Notice kind="info">{name} is not set up on this server yet. Ask your server's administrator to set it up.</Notice>;
  }
  const g = CLOUD_SETUP[kind];
  const [idVar, secretVar] = CLOUD_ENV[kind];
  const lines = `${idVar}=${keys.id.trim() || "CHANGE_ME"}\n${secretVar}=${keys.secret.trim() || "CHANGE_ME"}`;
  return (
    <section className="cn-guide" aria-label={`Set up ${name}`}>
      <p className="muted">The server needs an app of its own at {name}, once. Then everyone connects their own account.</p>
      <SetupSteps steps={[
        { title: `Make an app at ${name}`, body: (
          <ol className="cn-sub muted">
            {g.steps.map(([text, href, link], i) => (
              <li key={i}>{text}{href && <> <a href={href} target="_blank" rel="noopener noreferrer">{link}</a></>}</li>
            ))}
          </ol>
        ) },
        { title: "The address it asks for", body: <div className="cn-copy"><code>{callbackAddress()}</code><Copy text={callbackAddress()} /></div> },
        { title: "Its keys, into the server's settings", body: <>
          <Field label={g.id} type="text" name="setup-id" value={keys.id} onChange={(e) => setKeys({ ...keys, id: e.target.value })} autoComplete="off" spellCheck="false" mono />
          <Field label={g.secret} help="The keys stay in this browser: they only fill in the lines below." type="password" name="setup-secret" value={keys.secret} onChange={(e) => setKeys({ ...keys, secret: e.target.value })} autoComplete="off" />
          <p className="muted">Add these lines to the server's <code>.env</code>, start it again (<code>docker compose up -d</code>) and open this page again:</p>
          <div className="cn-copy"><pre>{lines}</pre><Copy text={lines} label="Copy lines" /></div>
          {g.note && <p className="faint">{g.note}</p>}
        </> },
      ]} />
      <Notice kind="info">Connect appears here once the server has these lines.</Notice>
    </section>
  );
}

function Setup() {
  const { kind } = useParams();
  const k = kindOf(kind);
  const history = useHistory();
  const { state: { user } } = useAuthState();
  const [ready, setReady] = useState(null);
  const { form, set, put } = useForm({ ...blank(), setupuri: "", setuppass: "", setupaddress: "", paprikaemail: "", paprikapassword: "" });
  const cloud = CLOUD.includes(kind);
  useEffect(() => {
    if (cloud) apiService.oauthProviders().then((r) => setReady(r.providers || {})).catch(() => setReady({}));
  }, [cloud]);
  const page = (title, lead, body) => (
    <div className="page narrow">
      <Back to="/connections/add">Add a connection</Back>
      <PageHead title={title} lead={lead} />
      {body}
    </div>
  );
  const plain = { failed: (e) => reason(e) };
  const field = (name, label, extra = {}, help) => (
    <Field label={label} help={help} type="text" name={name} value={form[name]} onChange={set} autoComplete="off" spellCheck="false" {...extra} />
  );

  if (kind === "obsidian") {
    return page("Connect Obsidian", "Notes go to the tablet as documents. What you write by hand comes back into the notes.", (
      <SetupSteps steps={[
        { title: "In Obsidian, copy a setup link", body: (
          <p className="muted">Settings, Self-hosted LiveSync, Setup, then Copy current settings as a new setup URI. Choose a passphrase for it. <a href="https://github.com/vrtmrz/obsidian-livesync/blob/main/docs/setup_own_server.md" target="_blank" rel="noopener noreferrer">LiveSync's guide</a></p>
        ) },
        { title: "Paste it here", body: <>
          <Field label="Setup link" multiline mono name="setupuri" rows={3} value={form.setupuri} onChange={set} placeholder="obsidian://setuplivesync?settings=..." spellCheck="false" autoComplete="off" autoFocus />
          {field("setuppass", "Its passphrase", { type: "password" }, "The one you chose when you copied the link, not the vault's own passphrase.")}
          <Group>
            <Fold title="The database is reached another way from this server">
              {field("setupaddress", "Database address from this server", { placeholder: "http://couchdb:5984" }, "Empty: the address in the link. For a database beside this server, its address there.")}
            </Fold>
          </Group>
        </> },
        { title: "Connect", body: <>
          <p className="muted">You choose the folders next.</p>
          <Action label="Connect" variant="primary" confirm={false} spec={{
            title: "Connect Obsidian", go: "Connect", steps: ["Reaching the vault"], ...plain,
            run: async () => {
              if (!form.setupuri.trim()) throw new Error("Paste the setup link from LiveSync.");
              await apiService.obsidianConnect(form.setupuri.trim(), form.setuppass, form.setupaddress.trim());
              window.dispatchEvent(new CustomEvent("rmfakecloud:changed", { detail: { kind: "obsidian.connected" } }));
              history.push("/connections/obsidian");
              return { done: "Connected: choose what syncs" };
            },
          }} />
        </> },
      ]} />
    ));
  }
  if (kind === "paprika") {
    return page("Connect Paprika", "Your pantry and grocery lists, on the tablet. A tick there is a tick in Paprika a moment later.", (
      <SetupSteps steps={[
        { title: "Sign in to Paprika", body: <>
          <p className="muted">The account your Paprika app syncs with: in the app, Settings, Cloud Sync.</p>
          {field("paprikaemail", "Paprika email", { type: "email", placeholder: "you@example.com", autoFocus: true })}
          {field("paprikapassword", "Paprika password", { type: "password", autoComplete: "new-password" }, "Kept on this server for your account only. It is never shown again.")}
          <Action label="Connect" variant="primary" confirm={false} spec={{
            title: "Connect Paprika", go: "Connect", steps: ["Signing in at Paprika"], ...plain,
            run: async () => {
              if (!form.paprikaemail.trim() || !form.paprikapassword) throw new Error("Enter the email and the password of the Paprika account.");
              await apiService.paprikaConnect(form.paprikaemail.trim(), form.paprikapassword);
              history.push("/connections/paprika");
              return { done: "Paprika accepted the login" };
            },
          }} />
        </> },
        { title: "Put the app on your tablet", body: <p className="muted">The Paprika page does that next, for a linked tablet or with a download.</p> },
      ]} />
    ));
  }
  if (kind === "mods") {
    if (!isAdmin(user)) return page("Mods", "", <Notice kind="info">Only an administrator adds mods.</Notice>);
    return page("Add mods", "Install, update and remove Vellum's mods on a linked tablet.", (
      <Group>
        <Row title="Vellum's mod list" sub="This server reads the list. Nothing about your tablets is sent." keep>
          <Action label="Add mods" variant="primary" small confirm={false} spec={{
            title: "Add mods", go: "Add mods", steps: ["Reading the mod list"], ...plain,
            run: async () => { await apiService.modsAdd(); history.push("/mods"); return { done: "Mods are added" }; },
          }} />
        </Row>
      </Group>
    ));
  }
  if (cloud) {
    if (!ready) return page(`Connect ${k.name}`, "", <Loading rows={2} />);
    if (!ready[kind]) return page(`Set up ${k.name}`, `${k.name}'s files in the tablet's menu.`, <CloudGuide kind={kind} />);
    return page(`Connect ${k.name}`, `${k.name}'s files in the tablet's menu.`, (
      <SetupSteps steps={[
        { title: "Name it", body: field("name", "Name on the tablet", { placeholder: k.name }, "Shown in the tablet's menu.") },
        { title: `Sign in at ${k.name}`, body: <>
          <p className="muted">You sign in there and allow access; then {k.name} sends you back here.</p>
          <Action label="Connect" variant="primary" confirm={false} spec={{
            title: `Connect ${k.name}`, go: "Connect", steps: [`Opening ${k.name} to sign in`], toast: false, ...plain,
            run: async () => {
              named(form);
              const { url } = await apiService.startOAuth(kind, { name: form.name.trim(), origin: window.location.origin, integration: "" });
              window.location.assign(url);
              return { done: `Opening ${k.name}` };
            },
          }} />
        </> },
      ]} />
    ));
  }
  if (!KINDS.some((x) => x.id === kind)) {
    return page("Add a connection", "", <Group><Empty icon="plug" title="No such kind" action={<LinkButton to="/connections/add">See the kinds</LinkButton>}>This address names no kind of connection.</Empty></Group>);
  }
  const { parts, nameField } = kindFields({ kind, form, set, put });
  return page(`Connect ${k.name}`, `${k.sub}.`, (
    <SetupSteps steps={[...parts.map(([title, body]) => ({ title, body })), { title: kind === "smb" ? "Name it and test" : "Name it and save", body: <>
      {nameField}
        {kind === "smb" && <p className="muted">It saves only when the test works.</p>}
        <div className="cn-buttons">
          <Action label={kind === "smb" ? "Test and save" : "Save"} variant="primary" confirm={false} spec={{
            title: `Save ${k.name}`, go: "Save", steps: kind === "smb" ? ["Reaching the NAS", "Opening the share", "Saving"] : ["Saving"], ...plain,
            failed: (e) => (kind === "smb" ? `Can not connect: ${reason(e)}` : reason(e)),
            run: async (report) => {
              named(form);
              if (kind === "smb") {
                report(0);
                const t = await apiService.smbTest({ ...form, provider: "smb", id: "" });
                if (!t.ok) throw new Error(t.message);
                report(2);
              }
              await apiService.createintegration(toSave(form, kind));
              history.push("/connections");
              return { done: `Added "${form.name.trim()}"` };
            },
          }} />
        </div>
    </> }]} />
  ));
}

// ---------- a connection that is a name and a form ----------

function Item() {
  const { id } = useParams();
  const history = useHistory();
  const [item, setItem] = useState(undefined);
  const [failed, setFailed] = useState("");
  const [check, setCheck] = useState(null);
  const load = useCallback(() => {
    setFailed("");
    apiService.listintegration().then((l) => setItem((l || []).find((i) => i.ID === id) || null)).catch((e) => setFailed(reason(e)));
  }, [id]);
  useEffect(load, [load]);
  const retest = useCallback(() => {
    if (item && item.Provider === "smb") apiService.smbCheck(item.ID).then(setCheck).catch((e) => setCheck({ ok: false, message: reason(e) }));
  }, [item]);
  useEffect(retest, [retest]);
  if (failed) return <div className="page narrow"><Back /><ErrorBox what="this connection" why={`${failed}. It is safe.`} onRetry={load} /></div>;
  if (item === undefined) return <div className="page narrow"><Back /><Loading rows={3} /></div>;
  if (item === null) {
    return <div className="page narrow"><Back /><Group><Empty icon="plug" title="This connection is gone" action={<LinkButton to="/connections">See your connections</LinkButton>}>It was removed, or belongs to another account.</Empty></Group></div>;
  }
  return <ItemPage key={item.ID} item={item} check={check} onSaved={load} onRetest={retest} history={history} />;
}

function ItemPage({ item, check, onSaved, onRetest, history }) {
  const k = kindOf(item.Provider);
  const cloud = CLOUD.includes(item.Provider);
  const { form, set, put, edits } = useForm(blank(item));
  const plain = { failed: (e) => reason(e) };
  return (
    <div className="page narrow">
      <Back />
      <PageHead title={item.Name} lead={`${k.name}, in the tablet's menu.`} />
      {item.Provider === "smb" && check && !check.ok && (
        <Notice kind="bad" action={<Button small onClick={onRetest}>Test again</Button>}><b>Can not connect.</b> {check.message}</Notice>
      )}
      {cloud && (
        <Group>
          <Row icon={k.icon} title="Connection" sub={item.Connected ? `Signed in at ${k.name}.` : `${k.name} signed this server out.`}
            meta={item.Connected ? <Status mood="ok">Works</Status> : <Status mood="warn">Sign in again</Status>}>
            <Action label="Sign in again" small confirm={false} spec={{
              title: `Sign in at ${k.name} again`, go: "Sign in again", steps: [`Opening ${k.name} to sign in`], toast: false, ...plain,
              run: async () => {
                const { url } = await apiService.startOAuth(item.Provider, { name: item.Name, origin: window.location.origin, integration: item.ID });
                window.location.assign(url);
                return { done: `Opening ${k.name}` };
              },
            }} />
          </Row>
        </Group>
      )}
      <div className="cn-form">
        <KindFields kind={item.Provider} form={form} set={set} put={put} saved={item} />
        <div className="cn-buttons" key={edits}>
          <Action label="Save" variant="primary" confirm={false} spec={{
            title: `Save "${item.Name}"`, go: "Save", steps: ["Saving"], ...plain,
            run: async () => {
              named(form);
              await apiService.updateintegration(toSave(form, item.Provider, item.ID));
              onSaved();
              return { done: "Saved" };
            },
          }} />
          {item.Provider === "smb" && <NasTest form={form} id={item.ID} />}
        </div>
      </div>
      <Group className="cn-remove">
        <Row title="Remove" sub={`It leaves the tablet's menu. ${removeNote(item.Provider)}`} keep>
          <Action label="Remove" variant="danger" small spec={{
            title: `Remove "${item.Name}"?`, go: "Remove", danger: true, steps: ["Removing"], ...plain,
            does: `It leaves the tablet's menu. ${removeNote(item.Provider)}`,
            tablet: "Nothing restarts. The entry leaves the tablet's menu at its next sync.",
            run: async () => {
              await apiService.deleteintegration(item.ID);
              history.push("/connections");
              return { done: `Removed "${item.Name}"` };
            },
          }} />
        </Row>
      </Group>
    </div>
  );
}

function removeNote(kind) {
  if (kind === "smb") return "Files on the NAS are not touched.";
  if (kind === "slack" || kind === "webhook") return "What was sent stays sent.";
  if (kind === "ics") return "The calendar is not touched.";
  return "Files at the other end are not touched.";
}

export default function Connections() {
  return (
    <Switch>
      <Route path="/connections/add/:kind" component={Setup} />
      <Route path="/connections/add" component={AddKinds} />
      <Route path="/connections/item/:id" component={Item} />
      <Route component={List} />
    </Switch>
  );
}
