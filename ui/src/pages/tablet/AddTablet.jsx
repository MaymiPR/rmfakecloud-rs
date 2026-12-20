import { useCallback, useEffect, useRef, useState } from "react";
import { Link, useHistory } from "react-router-dom";
import apiService from "../../services/api.service";
import Icon from "../../ui/Icon";
import { confirm, Dialog } from "../../ui/Dialog";
import { toast, reason } from "../../ui/toast";
import { useLiveReload } from "../../ui/live";
import { useTabletBusy } from "../../ui/tabletBusy";
import { copy, useTablet } from "../../ui/clientFiles";
import { Group, Row, TabletField, TABLET_HELP, TERMINAL_WHERE } from "../../ui/integration";
import { ANYWAY_TEXT, triedText } from "../../ui/PieceRow";
import { misfit, nameOf } from "./shared";
import { Action } from "../../ui/action";
import { BackLink, Button, Chips, Fold, Group as KitGroup, LinkButton, PageHead, Progress, Result, Row as KitRow } from "../../ui/kit";
import { tabletPath } from "../../routes";
import "./add-tablet.css";

// The other ways to connect, tucked away behind one row of the Devices page: pairing with a code, and setting a
// tablet up from a computer with the setup script. One of the two is open at a time, none at first; opening one makes
// a new code, and a device that pairs with it brings the next one.
export const OTHER_WAYS = "other-ways";

export function OtherWays() {
  const [open, setOpen] = useState(null);
  const [code, setCode] = useState("");
  const newCode = useCallback(() => {
    setCode("");
    apiService.getCode().then(setCode).catch((e) => toast.error(`Could not get a pairing code: ${reason(e)}`));
  }, []);
  const toggle = (which) => {
    const next = open === which ? null : which;
    setOpen(next);
    if (next) newCode();
  };
  // a code works once: when a device has used it, the next one shows; so too when events were dropped (reload), as
  // one of them may have been a pairing
  useLiveReload(useCallback((event) => {
    if (open && event && (event.kind === "device.paired" || event.kind === "reload")) newCode();
  }, [open, newCode]));

  return (
    <div className="page ob">
      <BackLink to="/settings/devices">Devices and apps</BackLink>
      <PageHead title="Pair with a code" />
      <Group>
        <Way name="Pair with a code" open={open === "code"} onToggle={() => toggle("code")}>
          <div className="way-head">
            <small>On the tablet: Settings, Account, Pair, then type the code. It works once.</small>
            <span className="way-buttons">
              <button type="button" className="btn small" onClick={newCode}>New code</button>
              <button type="button" className="btn small" disabled={!code} onClick={() => copy(code)}>Copy</button>
            </span>
          </div>
          <div className="code"><output aria-label="Pairing code" aria-live="polite">{code}</output></div>
        </Way>
        <Way name="Set up from a computer" open={open === "computer"} onToggle={() => toggle("computer")}>
          <SetupCommands code={code} />
        </Way>
      </Group>
    </div>
  );
}

// A row that opens below itself, like a folder.
function Way({ name, open, onToggle, children }) {
  return (
    <div className={`way${open ? " open" : ""}`}>
      <button type="button" className="ob-row ob-nav way-row" aria-expanded={open} onClick={onToggle}>
        <span className="ob-row-text"><strong>{name}</strong></span>
        <Icon name={open ? "down" : "right"} />
      </button>
      {open && <div className="way-body">{children}</div>}
    </div>
  );
}

// The reMarkable set up from a terminal: the setup script of this server, copied to the reMarkable's /home, which a
// software update keeps, so repairing after an update needs nothing downloaded again.
function SetupCommands({ code }) {
  const [tablet, setTablet, at] = useTablet();
  const script = "/home/root/rmfakecloud-rs-setup.sh";
  // a tablet set up before the file was renamed keeps it under its old name
  const before = "/home/root/homecloud-setup.sh";
  // the script runs as root on the reMarkable only when it is the one this server serves: its sha256 is checked there
  const [sum, setSum] = useState("");
  useEffect(() => {
    apiService.setupSum().then((s) => setSum(s.sha256 || "")).catch(() => setSum(""));
  }, []);
  const setup = [
    `scp rmfakecloud-rs-setup.sh ${at}:${script}`,
    `ssh -t ${at} "echo '${sum || "SHA256"}  ${script}' | sha256sum -c && sh ${script} ${code || "CODE"}"`,
  ].join("\n");
  const repair = `ssh -t ${at} "if [ -f ${script} ]; then sh ${script} --repair; else sh ${before} --repair; fi"`;
  return (
    <>
      <TabletField value={tablet} onChange={setTablet} />
      <small className="way-note">{TABLET_HELP}</small>
      <div className="way-head">
        <small>{TERMINAL_WHERE}</small>
        <span className="way-buttons">
          <a className="btn small" href="/tablet/rmfakecloud-rs-setup.sh" download="rmfakecloud-rs-setup.sh"><Icon name="download" />rmfakecloud-rs-setup.sh</a>
          <button type="button" className="btn small" disabled={!code || !sum} onClick={() => copy(setup)}>Copy</button>
        </span>
      </div>
      <pre className="way-command" aria-label="Lines to paste to add a tablet">{setup}</pre>
      <small className="way-note">The reMarkable checks the script&apos;s sha256 before it runs it: {sum || "being read"}.</small>
      <div className="way-head">
        <small>After an update undid the cloud proxy:</small>
        <span className="way-buttons"><button type="button" className="btn small" onClick={() => copy(repair)}>Copy</button></span>
      </div>
      <pre className="way-command" aria-label="Line to paste after an update">{repair}</pre>
    </>
  );
}

// The tablet link: this server's own SSH key on the tablet, limited to the link's actions. Over the home network or
// USB: the address and the root password, used once. The server reads the tablet's key first and pins it, so every
// later connection must show the same key; the page shows it in one line. Over Tailscale: no password.
const WAYS = [["home", "Local"], ["tailscale", "Tailscale"], ["usb", "USB"]];
const NOT_HERE = "This address is not on your home network: link over Tailscale or USB.";

// Tailscale's approval link is a link here only when it is Tailscale's own login page; anything else shows as text.
const TAILSCALE_LOGIN = /^https:\/\/login\.tailscale\.com\/[A-Za-z0-9/._~?=&%-]+$/;

// Link over Tailscale. When the tailnet's rules ask the owner to approve this server's login first, that is a step,
// not a failure: `onApprove` gets Tailscale's approval link, and this waits, asking the server every 2 seconds, until
// the link goes on by itself once approved, or ends.
async function linkOverTailscale(id, address, onApprove) {
  try {
    let r = await apiService.linkTabletOverTailscale(id, address);
    while (r && r.waiting) {
      onApprove(r.approve);
      await new Promise((go) => setTimeout(go, 2000));
      r = await apiService.tabletLink("GET", `/${encodeURIComponent(id)}/tailscale`, undefined, true);
    }
    return r;
  } finally {
    onApprove(null);
  }
}

// The box under the Tailscale name while Tailscale waits for the owner's approval: its link, opened in a new tab, and
// Copy. Nothing is to be done here: the page goes on by itself once it is approved.
export function ApproveInTailscale({ url }) {
  const linkable = TAILSCALE_LOGIN.test(url || "");
  return (
    <div className="tailscale-approve" role="status">
      <strong>Approve it in Tailscale, once</strong>
      <div className="tailscale-approve-link">
        {linkable ? <a href={url} target="_blank" rel="noopener noreferrer">{url}</a> : <code>{url}</code>}
        <Button small onClick={() => copy(url)}>Copy</Button>
      </div>
    </div>
  );
}
export function LinkDialog({ device, title, steps, onClose, onLinked }) {
  const [way, setWay] = useState(null);
  const [address, setAddress] = useState("");
  // the key that answered at the address, kept while the address stays: a second try does not read it again
  const [probed, setProbed] = useState(null);
  const [password, setPassword] = useState("");
  const [error, setError] = useState(null);
  const [approve, setApprove] = useState(null);
  const [busy, setBusy] = useState(false);
  const run = async (work) => {
    setBusy(true);
    setError(null);
    try {
      await work();
    } catch (e) {
      setError(e.message);
    }
    setBusy(false);
  };
  const pick = (w) => {
    setWay(w);
    setAddress(w === "usb" ? "10.11.99.1" : "");
    setProbed(null);
    setError(null);
  };
  const done = (info) => {
    // in Add a tablet the next step says it
    if (!steps) toast.success(info.fingerprint ? `Linked, software ${info.version}. Tablet key ${info.fingerprint}, pinned` : `Linked, software ${info.version}`);
    onLinked(info);
  };
  // the key first, then the password once; a wrong password keeps the form
  const link = () => run(async () => {
    const at = address.trim();
    let key = probed?.address === at ? probed : null;
    if (!key) {
      const answer = await apiService.probeTablet(device.id, at);
      if (!answer.password) throw new Error(NOT_HERE);
      key = { address: at, fingerprint: answer.fingerprint };
      setProbed(key);
    }
    const pw = password;
    setPassword("");
    done(await apiService.linkTablet(device.id, pw, key.fingerprint));
  });
  const tailscale = () => run(async () => done(await linkOverTailscale(device.id, address, setApprove)));
  const submit = !way ? null : way === "tailscale" ? tailscale : link;
  const primary = way && ["Link", !address.trim() || (way !== "tailscale" && !password)];
  const footer = <>
    <button type="button" className="btn" onClick={onClose}>Cancel</button>
    {primary && <button type="submit" className="btn primary" disabled={busy || primary[1]}>{primary[0]}</button>}
  </>;
  return (
    <Dialog title={title || `Link ${nameOf(device)}`} onClose={onClose} onSubmit={submit || undefined} footer={footer}>
      {steps && <Steps at={0} />}
      <div className="step-body" data-step="link">
      {!way && (
        <div className="choices link-ways">
          {WAYS.map(([w, name]) => (
            <button type="button" key={w} onClick={() => pick(w)}>
              <strong>{name}</strong>
            </button>
          ))}
        </div>
      )}
      {way && <button type="button" className="btn quiet small" onClick={() => { setError(null); setApprove(null); setWay(null); }}><Icon name="left" />Back</button>}
      {way === "tailscale" && (
        <label className="field">
          <span>Tailscale name or address</span>
          <input type="text" value={address} autoFocus placeholder="remarkable" onChange={(e) => setAddress(e.target.value)} />
          <small>As the Tailscale admin console lists the tablet.</small>
        </label>
      )}
      {way === "tailscale" && approve && <ApproveInTailscale url={approve} />}
      {way && way !== "tailscale" && (
        <>
          <label className="field">
            <span>Tablet address</span>
            <input type="text" value={address} autoFocus={way !== "usb"} placeholder={way === "usb" ? "10.11.99.1" : "192.168.1.10"} onChange={(e) => setAddress(e.target.value)} />
          </label>
          <label className="field">
            <span>Root password</span>
            <input type="password" value={password} autoFocus={way === "usb"} autoComplete="off" onChange={(e) => setPassword(e.target.value)} />
            <small>On the tablet: Settings, Help, About, Copyrights and licenses.</small>
          </label>
          {probed?.address === address.trim() && probed.fingerprint && (
            <div className="field link-key">
              <span>Tablet key <code aria-label="The tablet's key">{probed.fingerprint}</code></span>
              <details className="link-compare">
                <summary>Check it (optional)</summary>
                <ol>
                  <li>Cable the tablet to your own computer with USB.</li>
                  <li>In a terminal there (PowerShell, or Terminal on a Mac), run <code>ssh-keyscan 10.11.99.1 &gt; tablet-keys.txt</code></li>
                  <li>Then run <code>ssh-keygen -lf tablet-keys.txt</code></li>
                  <li>One line must show this same <code>SHA256:</code>. If none does, something else answered: do not link.</li>
                </ol>
              </details>
            </div>
          )}
        </>
      )}
      {error && <div className="notice error" role="alert">{error}</div>}
      </div>
    </Dialog>
  );
}

// Restarts change system files: asked first, always.
export const SYSTEM = "Changes /etc/hosts, the proxy's service and certificates, and restarts reMarkable UI.";
// Add a tablet, and Pair, as steps: link, pair, then pair on the tablet; the dialog waits for the tablet.
const STEPS = ["Link", "Pair", "On the tablet"];
function Steps({ at }) {
  return (
    <ol className="stepper">
      {STEPS.map((s, i) => (
        <li key={s} className={i < at ? "done" : i === at ? "now" : undefined} aria-current={i === at ? "step" : undefined}>
          <span className="stepper-dot">{i < at ? <Icon name="check" /> : i + 1}</span>
          <span className="stepper-name">{s}</span>
        </li>
      ))}
    </ol>
  );
}

// The one step left on the tablet. A tablet that still holds a device token thinks it is paired: it is
// disconnected first.
function nextStep(pairing) {
  return `Settings, Account, ${pairing.token ? "disconnect, then " : ""}pair${pairing.code ? ` with the code ${pairing.code}` : ""}.`;
}

// Pair through the link (the patches, a pairing code and the cloud proxy), then wait for the tablet to pair while its
// code works. Opened again while it waits, it shows the wait.
// The tablet's key, pinned at Link: it stays to read after the link, where the page goes on to Pair.
function PinnedKey({ fingerprint }) {
  if (!fingerprint) return null;
  return <p className="pinned-key">Tablet key <code aria-label="The tablet's key">{fingerprint}</code>, pinned</p>;
}

export function PairDialog({ link, onClose, onLinks }) {
  const id = link.device;
  const [phase, setPhase] = useState(link.pairing ? "waiting" : "ready");
  const [pairing, setPairing] = useState(link.pairing || null);
  const [error, setError] = useState(link.pairExpired ? "The code ran out. Pair again for a new one." : null);
  const pair = async () => {
    if (link.tested === false && link.anyway && !await confirm({ title: "Pair anyway?", text: ANYWAY_TEXT(link.version), action: "Pair anyway" })) return;
    setPhase("pairing");
    setError(null);
    try {
      const r = await apiService.runTabletAction(id, "pair", false, link.tested === false && link.anyway);
      setPairing({ token: r.token, code: r.typed ? r.code : "" });
      setPhase("waiting");
    } catch (e) {
      setError(e.message);
      setPhase("ready");
    }
    onLinks();
  };
  // while it waits: the tablet pairs (its link becomes the device's), or the code runs out
  useEffect(() => {
    if (phase !== "waiting") return undefined;
    const look = setInterval(() => {
      apiService.listTabletLinks().then((r) => {
        const l = r.links.find((x) => x.device === id);
        if (!l) { setPhase("paired"); onLinks(); } else if (!l.pairing) { setError("The code ran out. Pair again for a new one."); setPhase("ready"); }
      }).catch(() => {});
    }, 3000);
    return () => clearInterval(look);
  }, [phase, id, onLinks]);
  const at = { ready: 1, pairing: 1, waiting: 2, paired: 3 }[phase];
  const busy = useTabletBusy();
  const footer = phase === "paired"
    ? <button type="submit" className="btn primary">Done</button>
    : <>
      <button type="button" className="btn" onClick={onClose}>{phase === "waiting" ? "Close" : "Later"}</button>
      {phase !== "waiting" && <button type="submit" className="btn primary" disabled={phase === "pairing" || busy}>{phase === "pairing" ? "Pairing…" : "Pair"}</button>}
    </>;
  return (
    <Dialog title="Add a tablet" onClose={onClose} onSubmit={phase === "paired" ? onClose : pair} footer={footer}>
      <Steps at={at} />
      <PinnedKey fingerprint={link.fingerprint} />
      <div className="step-body" data-step={at === 1 ? "pair" : "tablet"} aria-live="polite">
        {phase === "ready" && <p>{SYSTEM}</p>}
        {phase === "pairing" && <p><span className="spinner" /> Pairing, this takes a minute.</p>}
        {phase === "waiting" && <p><span className="spinner" /> On the tablet: {nextStep(pairing)}</p>}
        {phase === "paired" && <p className="step-ok"><Icon name="check" /> The tablet is paired.</p>}
        {error && <div className="notice error" role="alert">{error}</div>}
      </div>
    </Dialog>
  );
}

// Devices, Add a tablet: a tablet is linked first, then paired through the link, so it needs no setup by hand.
export function AddTabletDialog({ onClose, onLinked }) {
  const [id, setId] = useState(null);
  // one link for the whole dialog: the page around it renders again (every minute, on live events), and each render
  // hands a new onClose
  const close = useRef(onClose);
  close.current = onClose;
  useEffect(() => {
    apiService.addTablet().then((r) => setId(r.device)).catch((e) => { toast.error(e.message); close.current(); });
  }, []);
  if (!id) return null;
  return <LinkDialog device={{ id }} title="Add a tablet" steps onClose={onClose} onLinked={(info) => { if (info && info.linked) onLinked(id); }} />;
}

// A tablet linked and not paired yet: it waits for Pair.
export function UnpairedPage({ link, onLinks, onPair }) {
  const history = useHistory();
  const busy = useTabletBusy();
  // while Pair waits for the tablet, look every few seconds: it pairs, or its code runs out
  const pairing = link.pairing;
  useEffect(() => {
    if (!pairing) return undefined;
    const id = setInterval(onLinks, 5000);
    return () => clearInterval(id);
  }, [pairing, onLinks]);
  const forget = async () => {
    if (!await confirm({ title: "Remove tablet?", text: "Takes this server's key off the tablet.", action: "Remove tablet", danger: true })) return;
    apiService.unlinkTablet(link.device)
      .then(() => { toast.success("Removed"); history.push("/settings/devices"); })
      .catch((e) => toast.error(e.message))
      .finally(onLinks);
  };
  return (
    <div className="page ob">
      <div className="page-head">
        <div>
          <div className="crumbs" role="heading" aria-level="1">
            <Link to="/settings/devices">Devices</Link>
            <span><i>/</i> {link.product}</span>
          </div>
        </div>
      </div>
      <Group>
        {pairing ? (
          <Row name="Waiting for the tablet" desc={nextStep(pairing)}>
            <button className="btn" onClick={onPair}>Steps</button>
          </Row>
        ) : (
          <Row name="Not paired yet" desc={[link.tested === false && misfit(link), triedText(link.tries?.patches), link.pairExpired ? "The code ran out. Pair again for a new one." : "Pair sets it up for this server."].filter(Boolean).join(" ")}>
            <button className="btn primary" disabled={busy || (link.tested === false && !link.anyway)} onClick={onPair}>{link.tested === false && link.anyway ? "Pair anyway" : "Pair"}</button>
          </Row>
        )}
        <Row name="Model" desc={link.product} />
        <Row name="Linked" desc={`reMarkable OS ${link.version}`} />
        {link.fingerprint && <Row name="Tablet's key" desc={<><code aria-label="The tablet's key">{link.fingerprint}</code>, pinned</>} />}
        <Row name="Remove tablet">
          <button className="btn danger" disabled={busy} onClick={forget}>Remove tablet</button>
        </Row>
      </Group>
    </div>
  );
}

// Add a tablet, as a page (docs/design/spec.html: Settings, Devices and apps, Add a tablet). Three steps: how this
// server reaches it, where it is, and Add it, which links it (its password used once, never kept), sets it up through
// the link and waits for the one step left on the tablet. `first`: the first run's welcome, with what you get.
export const ADD = "add";
const REACH = { home: "Local", tailscale: "Tailscale", usb: "USB" };
const GET = [
  ["files", "Your documents here", "Read, upload, move and share from any browser."],
  ["archive", "Backup & Restore", "Every night, and restored in one step."],
  ["disk", "reMarkable OS", "Install a version, with a way back."],
  ["box", "Mods", "Find, preview and install them here."],
  ["plug", "Connections", "Obsidian, Paprika, SMB and more."],
  ["pulse", "A health check", "What is wrong, and the one fix."],
];
const keyOf = (k) => (k || "").trim().replace(/^SHA256:/i, "");

export function AddTabletPage({ first, onDone }) {
  const [way, setWay] = useState("home");
  const [address, setAddress] = useState("");
  const [password, setPassword] = useState("");
  const [expect, setExpect] = useState("");
  // the device the server keeps for this tablet: made once, kept for a second try
  const made = useRef(null);
  const [added, setAdded] = useState(null);
  const [paired, setPaired] = useState(false);
  // Tailscale's approval link while the link waits for it
  const [approve, setApprove] = useState(null);
  const busy = useTabletBusy();
  const pick = (w) => { setWay(w); setAddress(w === "usb" ? "10.11.99.1" : ""); };
  const ready = !!address.trim() && (way === "tailscale" || !!password);

  const run = async (report) => {
    report(0);
    if (!made.current) made.current = (await apiService.addTablet()).device;
    const id = made.current;
    const at = address.trim();
    let info;
    if (way === "tailscale") {
      report(1);
      info = await linkOverTailscale(id, at, setApprove);
    } else {
      const answer = await apiService.probeTablet(id, at);
      if (!answer.password) throw new Error(NOT_HERE);
      if (keyOf(expect) && keyOf(expect) !== keyOf(answer.fingerprint)) throw new Error(`Another key answered at ${at} (${answer.fingerprint}). Nothing was sent to it`);
      report(1);
      const pw = password;
      setPassword("");
      info = await apiService.linkTablet(id, pw, answer.fingerprint);
    }
    if (onDone) onDone();
    // software the patches were not tested on: the tablet's own page offers Pair anyway
    if (info.tested === false) {
      setAdded({ id, info });
      return { done: `Linked ${info.product || "the tablet"}`, sub: `${misfit(info)} Open it to pair anyway, or wait for a server made for its software.` };
    }
    report(2);
    const r = await apiService.runTabletAction(id, "pair");
    setAdded({ id, info, pairing: { token: r.token, code: r.typed ? r.code : "" } });
    return { done: `${info.product || "The tablet"} is set up`, sub: "One step left on the tablet." };
  };

  // while it waits: the tablet pairs (its link becomes the device's), or the code runs out
  const waiting = added?.pairing && !paired;
  const id = added?.id;
  useEffect(() => {
    if (!waiting) return undefined;
    const look = setInterval(() => {
      apiService.listTabletLinks().then((r) => {
        const l = r.links.find((x) => x.device === id);
        if (!l) { setPaired(true); if (onDone) onDone(); } else if (!l.pairing) setAdded((a) => ({ ...a, pairing: null, expired: true }));
      }).catch(() => {});
    }, 3000);
    return () => clearInterval(look);
  }, [waiting, id, onDone]);

  const name = added?.info?.product || "The tablet";
  return (
    <div className={`page add-tablet${first ? " first" : ""}`}>
      {!first && <LinkButton to="/settings/devices" variant="quiet" small icon="left">Devices and apps</LinkButton>}
      <PageHead title={first ? "Add your tablet" : "Add a tablet"} lead={first ? "Three steps. Then it syncs here, and you can back it up and add mods." : undefined} />
      <ol className="add-steps">
        <li>
          <h2>How does this server reach it?</h2>
          <Chips label="How this server reaches it" value={way} onChange={pick} options={Object.entries(REACH).map(([value, label]) => ({ value, label }))} />
        </li>
        <li>
          <h2>Where is it?</h2>
          {way === "tailscale" ? (
            <>
              <label className="field">
                <span>Its Tailscale name</span>
                <input type="text" value={address} placeholder="paper-pro-move" spellCheck="false" autoComplete="off" onChange={(e) => setAddress(e.target.value)} />
                <small>As the Tailscale app lists it.</small>
              </label>
              {approve && <ApproveInTailscale url={approve} />}
            </>
          ) : (
            <>
              <label className="field">
                <span>Its address</span>
                <input type="text" value={address} placeholder={way === "usb" ? "10.11.99.1" : "192.168.1.20"} spellCheck="false" autoComplete="off" onChange={(e) => setAddress(e.target.value)} />
                <small>On the tablet: Settings, Help, About, Copyrights and licenses. The password is there too.</small>
              </label>
              <label className="field">
                <span>Its password</span>
                <input type="password" value={password} autoComplete="off" onChange={(e) => setPassword(e.target.value)} />
              </label>
              <KitGroup>
                <Fold title="Check its key">
                  <label className="field">
                    <span>Tablet&apos;s key</span>
                    <input type="text" className="mono" value={expect} placeholder="SHA256:..." spellCheck="false" autoComplete="off" onChange={(e) => setExpect(e.target.value)} />
                    <small>
                      With the tablet cabled to your computer, in a terminal there: <code>ssh-keyscan 10.11.99.1 &gt; tablet-keys.txt</code>, then <code>ssh-keygen -lf tablet-keys.txt</code>.
                      Paste the line&apos;s SHA256 here: a tablet that answers with another key is not linked.
                    </small>
                  </label>
                </Fold>
              </KitGroup>
            </>
          )}
        </li>
        <li>
          <h2>Add it</h2>
          <KitGroup>
            {/* the row is the action's: its progress and its result take the row's whole width */}
            <Action spec={{
              title: "Add the tablet?",
              does: way === "tailscale" ? `Links ${address.trim()} over Tailscale and sets its cloud to this server.` : `Links the tablet at ${address.trim()} with its password, once, and sets its cloud to this server.`,
              tablet: "reMarkable UI restarts once. Nothing on it is deleted.", restart: true, go: "Add the tablet",
              steps: ["Reaching it", way === "tailscale" && approve ? "Waiting for your approval in Tailscale" : "Linking", "Setting it up"], run,
            }}>
              {(press) => (
                <KitRow title="Then it syncs here." keep>
                  <Button variant="primary" disabled={!ready || busy} onClick={press}>Add the tablet</Button>
                </KitRow>
              )}
            </Action>
          </KitGroup>
          {waiting && <div className="add-wait"><Progress step={`On ${name}: ${nextStep(added.pairing)}`} /></div>}
          {added?.expired && <Result failed title="The code ran out">Open its page to pair again.</Result>}
          {added && (paired || !added.pairing) && (
            <Result title={paired ? `${name} is paired` : `${name} is linked`} sub={paired ? "It syncs here now." : undefined}>
              <LinkButton to={tabletPath(added.id)} small variant={paired ? "primary" : undefined}>Open its page</LinkButton>
            </Result>
          )}
          {added && <PinnedKey fingerprint={added.info?.fingerprint} />}
        </li>
      </ol>
      {first && (
        <>
          <h2>What you get</h2>
          <div className="add-kinds">
            {GET.map(([icon, title, sub]) => <KitRow key={title} icon={icon} title={title} sub={sub} />)}
          </div>
        </>
      )}
      <p className="add-other"><Link to={`/settings/devices/${OTHER_WAYS}`}>Pair with a code</Link></p>
    </div>
  );
}
