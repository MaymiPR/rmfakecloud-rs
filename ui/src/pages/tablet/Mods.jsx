import { useCallback, useEffect, useMemo, useState } from "react";
import { Redirect, useParams } from "react-router-dom";
import apiService from "../../services/api.service";
import { Dialog } from "../../ui/Dialog";
import { toast, reason } from "../../ui/toast";
import { ago, size } from "../../ui/time";
import { useTabletBusy } from "../../ui/tabletBusy";
import { Action } from "../../ui/action";
import { useReadiness } from "../../ui/readiness";
import { BackLink, Button, Chips, Check, Empty, ErrorBox, Facts, Group, LinkButton, PageHead, Loading, Notice, Plan, Row, Select, SelectionBar, Split, Star, Status, Switch, Tag, What } from "../../ui/kit";
import Brand from "../../ui/Brand";
import "./mods.css";
import UpdateEverything from "./UpdateEverything";
import ServerPackages from "./ServerPackages";
import { tabletView } from "./shared";

// A tablet's Mods tab (docs/design/spec.html, Mods): Vellum's mods for this tablet in one clean list, each with its
// star and a box to choose it on the left; a click opens its preview beside the list (a sheet on a narrow screen).
// Every change goes through the action pattern with the plan the server reads from the tablet: what it installs,
// updates or removes, and what the tablet will do. An action the tablet holds back offers to run later, and the
// waiting action shows at the top with Cancel.

// the views of the list, as underlined tabs as reManager has them; under them the categories, each with how many: All,
// Starred, Server packages (this server's own pieces that install from here: Convert and Triple-tap, each with its
// mark), then Vellum's categories
const VIEWS = [["discover", "Discover"], ["installed", "Installed"], ["upgrades", "Upgrades"]];
const inView = (view) => (r) => view === "discover" || (view === "installed" && onTablet(r)) || (view === "upgrades" && r.state === "update");
// a category's slug as a word: "ui" and "os" in capitals, the others with a capital first
const kindName = (slug) => (["ui", "os"].includes(slug) ? slug.toUpperCase() : slug.charAt(0).toUpperCase() + slug.slice(1).replace(/-/g, " "));
const ORDERS = { popular: "Popular", recent: "Recently updated", added: "New", name: "Name" };
const byTime = (key) => (a, b) => String(b[key] || "").localeCompare(String(a[key] || ""));
const ORDER = {
  popular: (a, b) => (b.downloads || 0) - (a.downloads || 0),
  recent: byTime("released"),
  added: (a, b) => byTime("firstReleased")(a, b) || (b.added || 0) - (a.added || 0),
  name: (a, b) => shown(a).localeCompare(shown(b)),
};
const VERBS = { add: "Install", remove: "Remove", upgrade: "Upgrade" };
const DONE = { add: "installed", remove: "removed", upgrade: "upgraded" };

// The parts mods stand on, by the community's names, each with one plain line (docs/design/notes.html, Decisions)
const PARTS = {
  xovi: ["xovi", "The mod loader"],
  appload: ["AppLoad", "The launcher for mod apps"],
  "qt-resource-rebuilder": ["qt-resource-rebuilder", "UI changes from qmd files"],
  vellum: ["Vellum", "The mod installer"],
};
function shown(r) { return (!isItem(r) && PARTS[r.name]?.[0]) || r.title || r.name; }
// a row's one line: a part's plain line, else what the mod says of itself
const line = (r) => (!isItem(r) && PARTS[r.name]?.[1]) || r.description;
const isItem = (r) => r.source === "homecloud";
// each of this server's packages with its project's own icon in the list, as on the tablet's Tools tab
const ITEM_BRANDS = { "homecloud-converter": "rmfakecloud", "homecloud-tripletap": "tripletap" };
const isOld = (r) => r.status === "unmaintained" || r.status === "deprecated";
const onTablet = (r) => !["none", "unknown", "unavailable"].includes(r.state);
// an extra of this server installs and updates in the same plan as Vellum's mods; it is removed from its own page
// a Server package goes on again to upgrade it, or to repair what a software update took
const installable = (r) => r.fits && (r.state === "none" || (isItem(r) && (r.state === "update" || r.repair)));
const removable = (r) => !isItem(r) && onTablet(r) && !r.kept;
const clock = (at) => new Date(at).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
const named = (names) => (names.length <= 3 ? names.join(", ") : `${names.length} mods`);
const web = (u) => /^https?:\/\//i.test(u || "");
const day = (t) => (t ? new Date(t).toLocaleDateString() : "");

// What the tablet will do, in the grey line: Vellum may stop the app while it works and start it again (a package's
// hook); an extra restarts it once at the end; a mod that loads into the app needs a restart the person starts.
export const tabletLine = (extras, loads, still) => (still ? "No restart"
  : extras
  ? "reMarkable UI may stop and start again while Vellum works, and restarts once at the end · about 1 minute"
  : loads ? "reMarkable UI may stop and start again while Vellum works: then restart it from Tools to load the change · about 1 minute"
    : "reMarkable UI may stop and start again while Vellum works · about 1 minute");

// What the server's queue runs for this press when the tablet can not take it now, or null when the queue can not run
// all the dialog describes: an install with extras or triple-tap, or of several mods at once, runs only on a press.
// Before the plan is read it names the press as chosen, so the tablet's readiness is known when the dialog opens.
// A plan from the tablet's last read queues only the mods it lists, never "all": the queue can not run more than that
// older list showed. An update takes one mod at a time, so several from the last read run only on a press.
export function waitOnOf(device, verb, names, plan, extras) {
  if (plan && plan.lastRead !== undefined) {
    const listed = plan.steps.map((s) => s.name);
    if (!listed.length || (verb === "upgrade" && listed.length !== 1)) return null;
    return { device, action: `mods:${verb}`, args: { names: listed, expect: listed } };
  }
  // `expect`: every mod the dialog's plan shows, the leftovers Vellum takes away included (its notes say them); the
  // server plans again before it runs and runs nothing beyond them
  const expect = plan ? [...plan.steps.map((s) => s.name), ...(plan.also || [])] : names;
  if (verb !== "add") return { device, action: `mods:${verb}`, args: { names, expect } };
  if (!plan) return names.length === 1 ? { device, action: "mods:add", args: { names, expect } } : null;
  if (extras.length || plan.offerTripletap || plan.vellum.length !== 1) return null;
  return { device, action: "mods:add", args: { names: plan.vellum, expect } };
}

// The sentence after an action, from what the tablet's app did.
function after(r) {
  if (r.ui === "down") return "reMarkable UI did not start again: restart it from Tools.";
  if (r.ui === "held") return "reMarkable UI was not started again, as it was started often lately: restart it from Tools later.";
  if (r.ui === "started" || r.ui === "restored") return "reMarkable UI was started again.";
  if (r.restart) return "reMarkable UI kept running: restart it from Tools to load the change.";
  return "reMarkable UI kept running.";
}

// A plan's steps for the kit's Plan: a word, then the mod, its versions and why.
const PLAN_WORDS = { add: "Install", upgrade: "Upgrade", remove: "Remove", auto: "Add" };
const planSteps = (steps, items = []) => [
  ...steps.map((s) => ({ k: PLAN_WORDS[s.verb], text: <>{s.name} {s.verb === "upgrade" ? `${s.from} to ${s.to}` : s.to || s.from}{s.why && <span className="muted"> · {s.why}</span>}</> })),
  ...items.map((i) => ({ k: "Install", text: <>{i.title} <span className="muted">· from this server</span></> })),
];

// The rest of an action the tablet held back, run when the tablet lets Vellum through: its own press.
function RunLater({ device, held, onDone }) {
  const [at, setAt] = useState("");
  const when = clock(Date.now() + (held.seconds + 20) * 1000);
  if (at) return <span className="muted">Runs at {at}</span>;
  const go = () => apiService.modsQueue(device, held.verb, held.names, held.seconds)
    .then((q) => { setAt(clock(q.at)); onDone(); })
    .catch((e) => toast.error(reason(e)));
  return <Button small variant="primary" onClick={go}>Run {named(held.names)} at {when}</Button>;
}

// An update or removal as the tablet's last read showed it, for a tablet that does not answer now: each named mod (or,
// for "all", each with an update) with the versions of that read. Installs are never planned from it: what they bring
// with them needs the tablet. Empty when the last read shows nothing to do.
export function lastPlan(verb, names, rows) {
  const all = names.length === 1 && names[0] === "all";
  const mods = rows.filter((r) => !isItem(r));
  if (verb === "upgrade") {
    return mods.filter((r) => r.state === "update" && (all || names.includes(r.name))).map((r) => ({ verb: "upgrade", name: r.name, from: r.installed, to: r.version }));
  }
  if (verb === "remove") {
    // complete only when no other installed mod of that read needs one of them: a removal takes those too, and an
    // older list can not show what it would take
    const needed = mods.some((r) => r.installed && !names.includes(r.name) && (r.needs || []).some((n) => names.includes(n)));
    if (needed) return [];
    return names.map((n) => mods.find((r) => r.name === n)).filter((r) => r && r.installed).map((r) => ({ verb: "remove", name: r.name, from: r.installed }));
  }
  return [];
}

// A change of mods through the action pattern: the press reads the plan from the tablet first, then asks with it.
// When the tablet is asleep or away, an update or removal asks with the last read instead, says so, and can wait on
// the server's queue; the server plans it again from the tablet before it runs.
// `verb` add (one or several names, with what they need and the extras), upgrade (one or "all") or remove.
function ModsAction({ device, verb, names, label, variant, small, clearAt, rows, readAt, onDone }) {
  const [plan, setPlan] = useState(null);
  const ready = useReadiness(device);
  const [problem, setProblem] = useState(null);
  const [tripletap, setTripletap] = useState(true);
  const all = names.length === 1 && names[0] === "all";
  const read = async (press) => {
    try {
      const p = verb === "add" ? await apiService.modsSelection(device, names) : await apiService.modsPlan(device, verb, names.join(","));
      if (p.problems.length) setProblem(p);
      else { setPlan(p); setTripletap(!!p.tripletapTicked); setTimeout(press, 0); }
    } catch (e) {
      const last = ready && ready.reachable === false && verb !== "add" ? lastPlan(verb, names, rows || []) : [];
      const fromLast = { steps: last, problems: [], notes: [], restart: false, lastRead: readAt || "" };
      // only when that list can wait on the queue: a dialog the tablet could not run now has nothing to offer
      if (!waitOnOf(device, verb, names, fromLast, [])) { toast.error(reason(e)); return; }
      setPlan(fromLast);
      setTimeout(press, 0);
    }
  };
  const extras = plan && verb === "add" ? [...plan.items, ...(plan.offerTripletap && tripletap ? [{ name: "homecloud-tripletap", title: "Triple-tap", install: "install-tripletap", restarts: true }] : [])] : [];
  // Vellum may stop and start the app while it works, so each change counts as a restart for when it can run; only
  // extras that leave the app running (Keep awake) and nothing of Vellum's do not
  const still = verb === "add" && !!plan && plan.vellum.length === 0 && extras.length > 0 && !extras.some((i) => i.restarts);
  const restart = !still;
  const waitOn = waitOnOf(device, verb, names, plan, extras);
  const held = clearAt && new Date(clearAt) > new Date();
  const count = plan ? plan.steps.length : 0;
  const title = all ? (count === 1 ? "Upgrade 1 mod?" : count ? `Upgrade ${count} mods?` : "Upgrade the mods?") : `${VERBS[verb]} ${named(names)}?`;
  const run = async (report) => {
    const out = { restart: false, ui: "" };
    const done = [];
    if (verb === "add") {
      if (plan.offerTripletap) await apiService.modsOffer(device, tripletap);
      let at = 0;
      for (const name of plan.vellum) {
        report(at++);
        try {
          const r = await apiService.modsRun(device, "add", name);
          if (r.ui) out.ui = r.ui;
          if (!r.ok) throw new Error(r.error);
          out.restart = out.restart || r.restart;
          done.push(name);
        } catch (e) {
          // brought in by a mod before it in this plan
          if (!/ is installed$/.test(reason(e))) throw e;
        }
      }
      for (const it of extras) {
        report(at++);
        await apiService.runTabletAction(device, it.install);
        done.push(it.title);
        if (it.restarts) out.ui = "started";
      }
    } else {
      report(0);
      const r = await apiService.modsRun(device, verb, names.join(","));
      // the tablet's start guard held the rest back: where the server can wait for it, a press runs the rest then
      if (r.held && r.held.names.length && r.held.queueable) {
        // what is chosen stays, so this line and its press stay
        onDone(true);
        return { done: r.error, sub: "Run it then waits on this server; reMarkable UI stops then while Vellum works.", next: <RunLater device={device} held={r.held} onDone={onDone} /> };
      }
      if (!r.ok) throw new Error(r.error);
      Object.assign(out, r);
    }
    onDone();
    const what = verb === "add" ? `Installed ${named(done)}` : all ? "Mods upgraded" : `${named(names)} ${DONE[verb]}`;
    return { done: `${what}. ${after(out)}`, sub: "" };
  };
  const steps = !plan ? ["Working"] : verb === "add"
    ? [...plan.vellum.map((n) => `Installing ${n}`), ...extras.map((i) => `Installing ${i.title}`)]
    : [all ? "Upgrading the mods" : `${verb === "remove" ? "Removing" : "Upgrading"} ${named(names)}`];
  const spec = {
    title,
    does: verb === "remove" ? "Their files leave the tablet." : verb === "add" && plan && plan.vellum.length === 0 ? "Each from this server." : verb === "add" ? "Each from Vellum, checked by the tablet against its keys." : "The newest version of each that fits this tablet.",
    tablet: tabletLine(extras.some((i) => i.restarts), !!plan?.restart, still),
    restart,
    ...(waitOn ? { waitOn } : {}),
    danger: verb === "remove",
    go: all ? "Upgrade all" : VERBS[verb],
    steps,
    extra: plan && (
      <>
        {held && <What icon="clock" warn>reMarkable UI was started several times in the last 10 minutes, so the tablet holds Vellum back until {clock(clearAt)}. What it holds back can run then.</What>}
        {plan.lastRead !== undefined && (
          <What icon="clock" warn>
            The tablet does not answer now, so this list is from its last read{plan.lastRead ? ` at ${new Date(plan.lastRead).toLocaleString()}` : ""}. The server reads the tablet again before it runs.
          </What>
        )}
        <Plan label="What it does, in order" steps={planSteps(plan.steps, verb === "add" ? extras : [])} />
        {extras.filter((i) => i.note).map((i) => <What key={i.name} icon="alert" warn>{i.note}</What>)}
        {plan.notes.map((n) => <p key={n} className="sheet-text muted">{n}</p>)}
        {verb === "add" && plan.offerTripletap && (
          <label className="mods-offer"><Check checked={tripletap} onChange={setTripletap} label="Also install Triple-tap" />
            <span>Recommended: also install Triple-tap <span className="muted">(a Server package)</span>. These mods are gone after a restart until three presses of the power button bring them back.</span></label>
        )}
      </>
    ),
    run,
  };
  return (
    <>
      <Action spec={spec} label={label}>
        {(press) => <Button variant={variant} small={small} onClick={() => read(press)}>{label}</Button>}
      </Action>
      {problem && (
        <Dialog title={title} onClose={() => setProblem(null)} footer={<Button onClick={() => setProblem(null)}>Close</Button>}>
          {problem.problems.map((p) => <What key={p} icon="alert" warn>{p}</What>)}
          {problem.steps.length > 0 && <Plan label="What it would do" steps={planSteps(problem.steps)} />}
        </Dialog>
      )}
    </>
  );
}

// A README or changelog as the server read and rendered it: its HTML is the server's own, from a fixed set of tags
// with every text escaped, and its pictures come through this server. One kept elsewhere is only a link.
function PackageText({ device, name, kind, text }) {
  const [html, setHtml] = useState(null);
  const [error, setError] = useState("");
  useEffect(() => {
    if (!text.shown) return;
    apiService.modsPackageText(device, name, kind).then((t) => setHtml(t.html)).catch((e) => setError(reason(e)));
  }, [device, name, kind, text.shown]);
  const link = text.link && <p className="muted">Read it at <a href={text.link} target="_blank" rel="noopener noreferrer">{new URL(text.link).host}</a>.</p>;
  if (!text.shown) return link;
  if (error) return <><What icon="alert" warn>{error}</What>{link}</>;
  if (html === null) return <p className="muted">Reading...</p>;
  return <div className="mods-readme" dangerouslySetInnerHTML={{ __html: html }} />;
}

// A picture address of this server's own: a path under its mods API, never "//host" or "/\\host", which are other sites.
const ownPicture = (u) => typeof u === "string" && u.startsWith("/ui/api/mods/") && !u.includes("\\");

// The pictures a README shows, as this server serves them, for the top of a mod's page; none when it has none.
function Pictures({ device, name, text }) {
  const [srcs, setSrcs] = useState([]);
  useEffect(() => {
    setSrcs([]);
    if (!text?.shown) return;
    apiService.modsPackageText(device, name, "readme").then((t) => {
      const doc = new DOMParser().parseFromString(t.html, "text/html");
      setSrcs([...doc.querySelectorAll("img")].map((i) => i.getAttribute("src")).filter(ownPicture).slice(0, 8));
    }).catch(() => setSrcs([]));
  }, [device, name, text?.shown]);
  if (!srcs.length) return null;
  return (
    <div className="mods-pics" role="list" aria-label="Pictures">
      {srcs.map((src) => <a key={src} role="listitem" href={src} target="_blank" rel="noopener noreferrer"><img src={src} alt="" loading="lazy" /></a>)}
    </div>
  );
}

// The models and software a version is for, in words: every model unless it names some.
const modelsOf = (v) => (v.models.length ? v.models.join(", ") : v.notModels.length ? `Every model but ${v.notModels.join(", ")}` : "Every model");
const softwareOf = (v) => v.os || "Any";

// A mod's page: what it does and its actions, its pictures, where it works, its facts and links, its versions, and its
// README and changes.
function Preview({ r, tablet, starred, onStar, onDeveloper, onDone }) {
  const [p, setP] = useState(null);
  const [error, setError] = useState("");
  const [tab, setTab] = useState("about");
  useEffect(() => {
    setP(null);
    setTab("about");
    apiService.modsPackage(tablet.device, r.name).then(setP).catch((e) => setError(reason(e)));
  }, [tablet.device, r.name]);
  const tabs = [["about", "About"], ["versions", "Versions"], ["readme", "Readme"], ["changelog", "Changes"]].filter(([id]) => id === "about" || (id === "versions" ? p?.versions?.length > 1 : p?.[id]?.link));
  const fit = p?.versions.find((v) => v.fits);
  const newest = p?.versions[0];
  const act = (verb, label, variant) => <ModsAction device={tablet.device} verb={verb} names={[r.name]} label={label} variant={variant} clearAt={tablet.startsClearAt} rows={tablet.rows} readAt={tablet.readAt} onDone={onDone} />;
  return (
    <div className="mods-pv">
      <div className="mods-pv-head">
        <div className="mods-body">
          <h2>{shown(r)}</h2>
          <div className="muted">
            {r.author && <>by <button type="button" className="mods-link" onClick={() => onDeveloper(r.author)}>{r.author}</button></>}
            {(r.categories || []).length > 0 && <> · {r.categories.map(kindName).join(", ")}</>}
          </div>
        </div>
        <Star on={starred} onChange={(on) => onStar(r.name, on)} label={`Star ${shown(r)}`} />
      </div>
      {!isItem(r) && PARTS[r.name] && <p className="muted">{PARTS[r.name][1]}</p>}
      <p>{r.description}</p>
      <div className="mods-pv-acts">
        {installable(r) && act("add", "Install", "primary")}
        {r.state === "update" && !isItem(r) && act("upgrade", `Upgrade to ${r.version}`, "primary")}
        {removable(r) && act("remove", "Remove", r.state === "update" ? "quiet" : undefined)}
      </div>
      {isOld(r) && <What icon="alert" warn>{r.status === "deprecated" ? "Deprecated" : "Unmaintained"}</What>}
      {p && <Pictures device={tablet.device} name={r.name} text={p.readme} />}
      {tabs.length > 1 && (
        <div className="mods-tabs" role="tablist">
          {tabs.map(([id, name]) => <button key={id} type="button" role="tab" aria-selected={tab === id} className={tab === id ? "on" : ""} onClick={() => setTab(id)}>{name}</button>)}
        </div>
      )}
      {p && tab !== "about" && <PackageText key={tab} device={tablet.device} name={r.name} kind={tab} text={p[tab]} />}
      {error && <What icon="alert" warn>{error}</What>}
      {tab === "versions" && p && (
        <ul className="mods-versions" aria-label="Versions">
          {p.versions.map((v) => (
            <li key={v.version}>
              <b>{v.version}</b>
              <span>{modelsOf(v)}</span>
              <span className="muted">Software {softwareOf(v)}</span>
              {v.fits ? <Status mood="ok">Compatible</Status> : <span className="muted">{v.why}</span>}
            </li>
          ))}
        </ul>
      )}
      {tab === "about" && (
        <Facts items={[
          ["On yours", r.fits ? <Status mood="ok">{`Works on ${tablet.os}${fit && fit.version !== r.installed && fit.version !== r.version ? `, as ${fit.version}` : ""}`}</Status> : <Status mood="bad">{`Not compatible: ${r.why}`}</Status>],
          newest && ["Models", modelsOf(newest)],
          newest && ["Software", softwareOf(newest)],
          ["Version", `${r.installed || r.version}${r.state === "update" ? ` · ${r.version} is out` : ""}`],
          (r.downloads || r.downloadsAll) && ["Used by", `${(r.downloads || 0).toLocaleString()} downloads in 30 days`],
          ["Needs", r.needs.length ? `${r.needs.join(", ")}, installed with it` : "Nothing else"],
          r.notWith.length > 0 && ["Clashes with", r.notWith.join(", ")],
          r.released && ["Updated", day(r.released)],
          r.size && ["Size", size(r.size)],
          r.license && ["Licence", r.license],
          r.author && ["Author", r.author],
          p?.maintainer && ["Kept in Vellum by", p.maintainer],
          (web(r.url) || p?.donate) && ["More", <span key="more" className="mods-more">
            {web(r.url) && <a href={r.url} target="_blank" rel="noopener noreferrer">Source and project page</a>}
            {p?.donate && <a href={p.donate} target="_blank" rel="noopener noreferrer">Support the developer</a>}
          </span>],
        ].filter(Boolean)} />
      )}
    </div>
  );
}

// One mod in the list: the kit's Row with its box and star first, its name (which opens the preview), one line and
// its tags.
function ModRow({ r, chosen, onChoose, starred, onStar, open, onOpen }) {
  const can = installable(r) || removable(r);
  return (
    <Row keep className={`mods-row${chosen ? " sel" : ""}${open ? " open" : ""}`}
      lead={<>
        {can ? <Check checked={chosen} onChange={() => onChoose(r.name)} label={`Choose ${shown(r)}`} /> : <span className="mods-nobox" />}
        {isItem(r) ? <span className="mods-logo"><Brand name={ITEM_BRANDS[r.name] || "rmfakecloud"} size={18} /></span> : <Star on={starred} onChange={(on) => onStar(r.name, on)} label={`Star ${shown(r)}`} />}
      </>}
      title={isItem(r) ? shown(r) : <button type="button" className="mods-name" aria-label={`Preview ${shown(r)}`} onClick={() => onOpen(r)}>{shown(r)}</button>}
      sub={line(r)}
      meta={<>
        {isItem(r) && <Tag>Server package</Tag>}
        {r.state === "unavailable" && <Tag>Not available here</Tag>}
        {r.repair && <Tag kind="warn">Needs repair</Tag>}
        {r.state === "update" ? <Tag kind="accent">Upgrade</Tag> : onTablet(r) ? <Tag>Installed</Tag> : null}
        {isOld(r) && <Tag kind="warn">{r.status === "deprecated" ? "Deprecated" : "Unmaintained"}</Tag>}
        {!r.fits && !onTablet(r) && <Tag kind="bad">Not compatible</Tag>}
      </>} />
  );
}

export default function Mods() {
  const { deviceId: device, page } = useParams();
  const [o, setO] = useState(null);
  const [loadError, setLoadError] = useState("");
  const [tablet, setTablet] = useState(null);
  const [tabletError, setTabletError] = useState("");
  const [view, setView] = useState("discover");
  const [order, setOrder] = useState("popular");
  const [search, setSearch] = useState("");
  const [fitOnly, setFitOnly] = useState(true);
  const [developer, setDeveloper] = useState("");
  const [kind, setKind] = useState("");
  // the category: "" (All), "starred", "homecloud" (this server's extras) or one of Vellum's
  const [hideOld, setHideOld] = useState(true);
  const [chosen, setChosen] = useState([]);
  const [starred, setStarred] = useState([]);
  const [open, setOpen] = useState(null);
  const [checking, setChecking] = useState(false);
  // what removing the Mods connection does to the tablet: nothing (the default), Vellum off, or Vellum and its mods off
  const [leave, setLeave] = useState("keep");
  const busy = useTabletBusy();

  const load = useCallback(() => {
    setLoadError("");
    apiService.mods().then(setO).catch((e) => setLoadError(reason(e)));
  }, []);
  useEffect(load, [load]);
  const readTablet = useCallback((fresh) => {
    setTabletError("");
    apiService.modsTablet(device, fresh)
      .then((t) => { setTablet(t); setStarred(t.starred || []); if (t.error) setTabletError(t.error); })
      .catch((e) => setTabletError(reason(e)));
  }, [device]);
  // the link's view of the tablet, for its Server packages
  const [link, setLink] = useState(null);
  const readLink = useCallback(() => {
    apiService.listTabletLinks().then((r) => setLink(r.links.find((l) => l.device === device) || null)).catch(() => {});
  }, [device]);
  useEffect(readLink, [readLink]);
  const known = o?.added && o.tablets.some((t) => t.device === device);
  useEffect(() => { if (known) readTablet(false); }, [known, readTablet]);
  useEffect(() => { setChosen([]); setOpen(null); }, [device]);
  // while an action waits on the server for the tablet, what it kept is read again now and then
  const queued = tablet?.queued;
  useEffect(() => {
    if (!queued) return undefined;
    const t = setInterval(() => readTablet(false), 15000);
    return () => clearInterval(t);
  }, [queued, readTablet]);
  const result = tablet?.queueResult;
  useEffect(() => {
    if (!result) return;
    const what = `${VERBS[result.verb] || "The action"} ${named(result.names || [])}`;
    if (result.ok) toast.success(`${what}: done`);
    else toast.error(`${what}: ${result.error}`);
  }, [result]);

  // the list: the view, then everything that narrows it but the category, so each category's count is what it shows
  const narrowed = useMemo(() => {
    if (!tablet) return { mods: [], items: [] };
    const q = search.trim().toLowerCase();
    const items = tablet.rows.filter(isItem).filter(inView(view)).filter((r) => !q || `${shown(r)} ${r.description}`.toLowerCase().includes(q));
    const mods = tablet.rows
      .filter((r) => !isItem(r))
      .filter(inView(view))
      .filter((r) => !developer || r.author === developer)
      // what is on the tablet always shows; of the rest, what fits it and is still kept up, unless asked otherwise
      .filter((r) => onTablet(r) || ((!fitOnly || r.fits) && (!hideOld || !isOld(r))))
      .filter((r) => !q || `${r.name} ${shown(r)} ${line(r)} ${r.description} ${r.author || ""} ${(r.categories || []).join(" ")}`.toLowerCase().includes(q));
    return { mods, items };
  }, [tablet, view, developer, fitOnly, hideOld, search]);
  // this server's packages for the tablet, as on its Tools tab
  const offeredHere = useMemo(() => (link ? tabletView(link, {}).offered : []), [link]);
  const rows = useMemo(() => {
    if (kind === "homecloud") return link ? offeredHere : narrowed.items;
    return narrowed.mods
      .filter((r) => !kind || (kind === "starred" ? starred.includes(r.name) : (r.categories || []).includes(kind)))
      .sort((a, b) => ORDER[order](a, b) || a.name.localeCompare(b.name));
  }, [narrowed, kind, order, starred, link, offeredHere]);

  // the old folders' addresses
  if (page && page !== "settings") return <Redirect to={`/tablet/${encodeURIComponent(device)}/mods`} />;
  if (loadError) return <div className="page"><ErrorBox what="the mods" why={loadError} onRetry={load} /></div>;
  if (!o) return <div className="page"><Loading rows={6} label="Reading the mods" /></div>;
  if (!o.added) {
    return (
      <div className="page"><Group><Empty icon="box" title="Mods are off on this server" action={<LinkButton to="/connections/add/mods" variant="primary">Turn on mods</LinkButton>} /></Group></div>
    );
  }
  const working = busy || tablet?.busy;
  const check = async () => {
    setChecking(true);
    try {
      setO(await apiService.modsCheck());
      readTablet(false);
      toast.success("The mod list is read");
    } catch (e) {
      toast.error(reason(e));
    }
    setChecking(false);
  };
  const back = `/tablet/${encodeURIComponent(device)}/mods`;
  const settings = (
    <div className="page mods-page">
      <BackLink to={back}>Mods</BackLink>
      <PageHead title="Settings for mods" />
      <Group>
        <Row title="Look for upgrades every day">
          <Switch checked={o.autoCheck} label="Look for upgrades every day" onChange={(v) => apiService.modsSettings({ autoCheck: v }).then(setO).catch((e) => toast.error(reason(e)))} />
        </Row>
        <Row title="Mod list" sub={o.checkedAt ? `Read ${ago(o.checkedAt)} from Vellum · ${o.packages} versions` : "Not read yet"}>
          <Button small disabled={checking} onClick={check}>{checking ? "Reading..." : "Read again"}</Button>
        </Row>
        {tablet && (
          <Row title="Read the tablet again">
            <Button small disabled={working} onClick={() => readTablet(true)}>Read</Button>
          </Row>
        )}
        <Row title="Remove the Mods connection">
          <Action spec={{
            title: "Remove the Mods connection?",
            does: {
              keep: "This server stops showing and installing mods, and the Mods tab goes. Vellum and the mods stay on the tablet and keep working.",
              vellum: "Vellum's folder goes from the tablet, and with it the program of every package Vellum installed there; those stop working. xovi and its extensions stay. Then this server stops showing mods.",
              all: "Vellum and every package it installed go from the tablet, with their settings and data, xovi and AppLoad among them. Then this server stops showing mods.",
            }[leave],
            tablet: leave === "keep" ? "Nothing changes on the tablet" : leave === "all" ? "The tablet's app restarts once." : "No restart.",
            restart: leave === "all", danger: true, go: leave === "keep" ? "Remove the connection" : "Remove Vellum and the connection",
            steps: leave === "keep" ? ["Removing the connection"] : ["Removing Vellum", "Removing the connection"],
            extra: (
              <fieldset className="mods-leave">
                <legend className="sr-only">What stays on the tablet</legend>
                {[["keep", "Keep Vellum and the mods on the tablet"], ["vellum", "Remove Vellum, keep the mods"], ["all", "Remove Vellum and its mods"]]
                  .filter(([k]) => k === "keep" || tablet)
                  .map(([k, text]) => (
                    <label key={k}><input type="radio" name="mods-leave" checked={leave === k} onChange={() => setLeave(k)} /> {text}</label>
                  ))}
              </fieldset>
            ),
            run: async (report) => {
              if (leave !== "keep") {
                report(0);
                await apiService.runConfirmedTabletAction(device, leave === "all" ? "vellum-uninstall-all" : "vellum-uninstall");
                report(1);
              }
              await apiService.modsRemove();
              load();
              return { done: leave === "keep" ? "Mods are off here" : "Vellum is off the tablet, and mods are off here" };
            },
          }}>
            {(press) => <Button small variant="quiet" onClick={() => { setLeave("keep"); press(); }}>Remove</Button>}
          </Action>
        </Row>
      </Group>
    </div>
  );
  if (page === "settings") return settings;
  const toSettings = <LinkButton to={`${back}/settings`} small icon="gear">Settings</LinkButton>;
  const done = () => { readTablet(false); load(); };
  if (!known) {
    return <div className="page"><Group><Empty icon="link" title="Not linked yet" action={toSettings} /></Group></div>;
  }

  const star = (name, on) => apiService.modsStar(name, on).then((r) => { setStarred(r.starred); toast.info(on ? "Starred" : "Unstarred"); }).catch((e) => toast.error(reason(e)));
  const choose = (name) => setChosen((c) => (c.includes(name) ? c.filter((n) => n !== name) : [...c, name]));
  const openRow = (r) => setOpen(r);
  const all = tablet ? tablet.rows.filter((r) => !isItem(r)) : [];
  const updates = all.filter((r) => r.state === "update");
  // what is chosen, Vellum's mods and this server's extras alike
  const picked = tablet ? tablet.rows.filter((r) => chosen.includes(r.name)) : [];
  const toInstall = picked.filter(installable).map((r) => r.name);
  const toRemove = picked.filter(removable).map((r) => r.name);
  // the categories (Vellum's) and the developers, each with how many mods, the most first
  const tally = (list, pick) => {
    const n = {};
    for (const r of list) for (const k of pick(r)) n[k] = (n[k] || 0) + 1;
    return Object.entries(n).sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0]));
  };
  const { mods: inList, items } = narrowed;
  const categories = [
    { value: "", label: "All", count: inList.length },
    { value: "starred", label: "Starred", count: inList.filter((r) => starred.includes(r.name)).length },
    { value: "homecloud", label: "Server packages", count: link ? offeredHere.length : items.length },
    ...tally(inList, (r) => r.categories || []).map(([c, n]) => ({ value: c, label: kindName(c), count: n })),
  ];
  const developers = tally(all, (r) => (r.author ? [r.author] : []));
  const installedCount = all.filter(onTablet).length;
  // the open mod as the tablet was read last
  const fresh = open && (all.find((r) => r.name === open.name) || open);
  const preview = fresh && tablet && <Preview r={fresh} tablet={tablet} starred={starred.includes(fresh.name)} onStar={star} onDeveloper={setDeveloper} onDone={done} />;
  const cancelQueued = () => apiService.modsUnqueue(device)
    .then((r) => { toast.info(r.running ? "Cancelled: the try that runs now finishes, and nothing runs after it" : "Cancelled"); readTablet(false); })
    .catch((e) => toast.error(reason(e)));

  return (
    <div className="page mods-page">
      {tabletError && <Notice kind="bad" action={<Button small onClick={() => readTablet(true)}>Try again</Button>}>{tabletError}</Notice>}
      {tablet && !tablet.vellum && <Notice kind="info" icon="box">Vellum is not on this tablet.</Notice>}
      {queued && (
        <Group className="mods-gap">
          <Row icon="clock" title={`${VERBS[queued.verb]} ${named(queued.names)}`}
            sub={queued.running ? "Runs now" : `Runs at ${clock(queued.at)}, when the tablet lets Vellum through`}>
            <Button small onClick={cancelQueued}>Cancel</Button>
          </Row>
        </Group>
      )}
      {!tablet && !tabletError && <Loading rows={6} label="Reading the tablet" />}
      {tablet && (
        <>
          <div className="mods-tools">
            <label className="mods-find"><input type="search" placeholder="Search mods" aria-label="Search mods" value={search} onChange={(e) => setSearch(e.target.value)} /></label>
            {toSettings}
          </div>
          <div className="mods-views" role="tablist" aria-label="Mods">
            {VIEWS.map(([id, name]) => (
              <button key={id} type="button" role="tab" aria-selected={view === id} className={view === id ? "on" : ""} onClick={() => setView(id)}>
                {name}{id === "installed" && <>{" "}<span className="n">{installedCount}</span></>}
              </button>
            ))}
          </div>
          <div className="mods-tools">
            <Chips label="Category" value={kind} onChange={setKind} options={categories} />
          </div>
          <div className="mods-tools mods-narrow" role="group" aria-label="Narrow the list">
            <Select label="Order" value={order} options={Object.entries(ORDERS).map(([value, label]) => ({ value, label }))} onChange={setOrder} />
            <Select label="Developer" value={developer} options={[{ value: "", label: "Any developer" }, ...developers.map(([d, n]) => ({ value: d, label: `${d} (${n})` }))]} onChange={setDeveloper} />
            <label className="mods-fit"><Switch checked={fitOnly} onChange={setFitOnly} label="Compatible only" />Compatible only</label>
            <label className="mods-fit"><Switch checked={hideOld} onChange={setHideOld} label="Hide unmaintained" />Hide unmaintained</label>
          </div>
          {updates.length > 0 && (
            <Group className="mods-gap">
              <Row icon="refresh" title={updates.length === 1 ? "1 upgrade" : `${updates.length} upgrades`} sub={named(updates.map(shown))}>
                <ModsAction device={device} verb="upgrade" names={["all"]} label="Upgrade all" variant="primary" small clearAt={tablet.startsClearAt} rows={tablet.rows} readAt={tablet.readAt} onDone={done} />
              </Row>
            </Group>
          )}
          {/* the same plan as the Overview's: Vellum's packages, this server's extras and the software, in one run */}
          <UpdateEverything device={{ id: device }} name={o?.tablets?.find((t) => t.device === device)?.name || tablet.model} />
          <Split pane={preview || null} paneLabel="Preview" onClose={() => setOpen(null)}>
            {rows.length === 0 ? (
              <Group><Empty icon="search" title={view === "upgrades" && !kind && !search ? "No upgrades" : "No mod matches"}
                action={<Button onClick={() => { setView("discover"); setSearch(""); setDeveloper(""); setKind(""); setFitOnly(true); setHideOld(true); }}>Clear the filters</Button>} /></Group>
            ) : (
              <Group className="mods-list">
                {kind === "homecloud" && link ? <ServerPackages device={device} link={link} name={o?.tablets?.find((t) => t.device === device)?.name || tablet.model} busy={busy} onLinks={() => { readLink(); readTablet(false); }} place="mods" />
                  : rows.map((r) => <ModRow key={r.name} r={r} chosen={chosen.includes(r.name)} onChoose={choose} starred={starred.includes(r.name)} onStar={star} open={open?.name === r.name} onOpen={openRow} />)}
              </Group>
            )}
            <SelectionBar count={chosen.length} onClear={() => setChosen([])}>
              {toRemove.length > 0 && <ModsAction device={device} verb="remove" names={toRemove} label={toInstall.length ? `Remove ${toRemove.length}` : "Remove"} small clearAt={tablet.startsClearAt} rows={tablet.rows} readAt={tablet.readAt} onDone={(keep) => { if (!keep) setChosen([]); done(); }} />}
              {toInstall.length > 0 && <ModsAction device={device} verb="add" names={toInstall} label={toRemove.length ? `Install ${toInstall.length}` : "Install"} variant="primary" small clearAt={tablet.startsClearAt} onDone={(keep) => { if (!keep) setChosen([]); done(); }} />}
            </SelectionBar>
          </Split>
        </>
      )}
    </div>
  );
}
