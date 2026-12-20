import { useCallback, useEffect, useRef, useState } from "react";
import apiService from "../../services/api.service";
import { Action } from "../../ui/action";
import { Button, Fold, Group, Label, Loading, Notice, Progress, Row, Select, Status } from "../../ui/kit";
import { tabletWork } from "../../ui/tabletBusy";
import useWhileVisible from "../../ui/useWhileVisible";
import { toast, reason } from "../../ui/toast";
import "./cards.css";
import "./software.css";

// The reMarkable OS tab: the tablet's two partitions as cards, Partition A and Partition B, one Running and one
// Standby (reManager's names); a newer version to install, reMarkable's own updates, and other versions in a fold. An
// install, a switch to the other partition and a reboot run only on a press, each with its own dialog: the switch is
// a press on the partition's card itself.

// the version in a reMarkable image's name
const imageVersion = (file) => /^remarkable-production-image-(\d+\.\d+\.\d+\.\d+)-[a-z]+-public\.swu$/.exec(file)?.[1];
// whether version a is older than b, part by part
const older = (a, b) => {
  const pa = (a || "").split(".").map(Number), pb = (b || "").split(".").map(Number);
  if (!a || !b || pa.some(isNaN) || pb.some(isNaN)) return false;
  for (let i = 0; i < Math.max(pa.length, pb.length); i++) if ((pa[i] || 0) !== (pb[i] || 0)) return (pa[i] || 0) < (pb[i] || 0);
  return false;
};
const OLDER = "Documents written since may not open in it.";

// One of the tablet's two partitions as a card: its name, Running or Standby, its version and whether it fits. The
// one it can switch to is pressed as a whole: `children` is that press, a button over the card, or its progress and
// result while it runs.
function Partition({ label, word, now, version, fit, children }) {
  return (
    <section className={now ? "sw-slot now" : "sw-slot"} aria-label={label}>
      <div className="sw-head"><span className="t">{label}</span><Status mood={now ? "ok" : word === "Standby" ? "none" : "warn"}>{word}</Status></div>
      <div className="sw-cols">
        <div><div className="k">Version</div><div className="v">{version}</div></div>
        <div className="sw-fit"><div className="k">Compatibility</div>{fit || <Status mood="none">Not known</Status>}</div>
      </div>
      {children && <div className="sw-act">{children}</div>}
    </section>
  );
}
// a card's press: one button laid over all of it
const pressCard = (label) => (press) => <button type="button" className="card-press" aria-label={label} onClick={press} />;
const AFTER = "After the reboot, Reconnect puts the link to this server back.";
const mb = (bytes) => `${Math.round(bytes / 1048576)} MB`;
// how far an install is, in percent: the download is the first half, the send the second
const percent = (job) => {
  if (!job) return undefined;
  const part = job.total ? Math.min(1, (job.done || 0) / job.total) : 0;
  if (job.steps === 3) return 100 * (job.step === 1 ? part / 2 : job.step === 2 ? 0.5 + part / 2 : 1);
  return 100 * part;
};
// a hint under a group, and a line of controls inside the fold, in the tokens' sizes
const HINT = { color: "var(--c-faint)", fontSize: "var(--fs-sm)", margin: "var(--s-2) var(--s-1) 0" };
const WHY = { color: "var(--c-muted)", fontSize: "var(--fs-sm)", marginRight: "var(--s-2)" };
const LINE = { display: "flex", flexWrap: "wrap", gap: "var(--s-2)", alignItems: "center", marginBottom: "var(--s-3)" };
// why an action that is not press-only can not run now: said beside its button, which waits, since there is nothing
// to keep for later
const waitWhy = (busy) => (busy ? "Another change runs on it now: this waits until it ends." : "");
const INSTALL_STEPS = ["Downloading from reMarkable", "Sending to the tablet", "Writing to standby"];

export function Software({ device, link, busy, name, onLinks }) {
  const [slots, setSlots] = useState(null);
  const [offer, setOffer] = useState(null);
  const [fits, setFits] = useState({});
  const [chosen, setChosen] = useState("");
  const [file, setFile] = useState(null);
  const chooser = useRef(null);
  const id = device.id;
  const system = link.current && link.system;
  const job = slots?.job;
  const installing = !!slots && (slots.install === "running" || (job && !job.ended));

  const read = useCallback(() => apiService.tabletSlots(id).then((s) => {
    setSlots(s);
    // an install that ended is read once: how it went, and the image is removed from the tablet
    if (s.install === "done" || s.install === "failed") {
      apiService.tabletSlotsDone(id).then((d) => {
        if (d.worked) toast.success(`${s.versions?.[s.other] || "The new version"} is ready. Reboot to start it.`);
        else toast.error(`The install did not finish: ${d.log.slice(-1)[0] || "the updater failed"}. What runs now is untouched.`);
        read();
      }).catch(() => {});
    }
    // a read refused while another action holds the tablet keeps what the page showed
  }).catch((e) => setSlots((before) => (before && !before.error ? before : { error: reason(e) }))), [id]);
  useWhileVisible(read, installing ? 3000 : 30000, !!system);

  // a reboot waits: the next start is not what runs now, or an installed update waits for it
  const waiting = !!slots?.running && (slots.pending || slots.next !== slots.running);
  const shown = !!slots?.running && !waiting;
  useEffect(() => {
    if (!shown || offer) return;
    apiService.tabletImages(id).then(setOffer).catch((e) => setOffer({ error: reason(e), images: [] }));
  }, [id, shown, offer]);

  // whether the installed mods work on each version, from the tablet's last read of its mods
  const wanted = [...new Set([...(offer?.images || []).map((i) => i.version), slots?.os, slots?.versions?.[2], slots?.versions?.[3]].filter(Boolean))].join(" ");
  useEffect(() => {
    for (const version of wanted.split(" ").filter(Boolean)) {
      if (version in fits) continue;
      setFits((f) => ({ ...f, [version]: null }));
      apiService.modsCheckOs(id, version)
        .then((r) => {
          const rows = r.rows || [];
          const misfits = rows.filter((row) => row.state === "none").map((row) => row.name);
          setFits((f) => ({ ...f, [version]: { total: rows.length, misfits } }));
        })
        .catch(() => {});
    }
  }, [id, wanted, fits]);
  // "12 of 16 mods work on it", or nothing where it is not known
  const fitLine = (version) => {
    const f = fits[version];
    if (!f || !f.total) return "";
    return f.misfits.length ? `${f.total - f.misfits.length} of ${f.total} mods work on it` : "Your mods work on it";
  };

  // the Compatibility of a partition's version: not tested with this server, how many mods fit, or that it fits
  const fitOf = (version, now) => {
    if (now && link.tested === false) return <Status mood="warn">Not tested</Status>;
    const f = fits[version];
    if (f && f.total && f.misfits.length) return <Status mood="warn">{`${f.total - f.misfits.length} of ${f.total} mods`}</Status>;
    if ((f && f.total) || now) return <Status mood="ok">Compatible</Status>;
    return null;
  };

  // the software changed since the link was set up: Reconnect puts back what the change took
  const changed = link.softwareChanged;
  const away = link.reach === "unreachable";

  if (!system) {
    return (
      <div className="sw-slots">
        <Partition now label="Running partition" word="Running" version={link.version || "Not read yet"} fit={link.tested === false ? <Status mood="warn">Not tested</Status> : null} />
      </div>
    );
  }

  const top = (
    <>
      {changed && <Changed device={id} link={link} busy={busy} onLinks={onLinks} />}
      {!changed && away && <Notice kind="info" icon="moon"><b>{name} is away.</b> reMarkable OS is installed and switched only while it is here.</Notice>}
    </>
  );
  if (!slots) return <>{top}<Loading rows={2} label="Reading the tablet" /></>;
  if (slots.error || !slots.running) {
    return (
      <div className="sw-tab">
        {top}
        <div className="sw-slots">
          <Partition now label="Running partition" word="Running" version={link.version} />
          <Partition label="Standby partition" word="Standby" version="Not read" />
        </div>
        <Updates device={id} link={link} busy={busy} onLinks={onLinks} />
      </div>
    );
  }

  const other = slots.other;
  const versionOf = (slot) => (slot === slots.running ? slots.os : slots.versions?.[slot] || "");
  const back = versionOf(other);
  // what the next reboot starts, in words
  const nextName = back || (slots.pending ? "the new version" : "the standby partition");
  // reManager's names: the lower slot is Partition A
  const letter = (slot) => (slot === Math.min(slots.running, other ?? slots.running) ? "A" : "B");
  const switched = slots.next === other && !slots.pending;
  // what holds the tablet now, as the server says ("a backup"); a read of the tablet is not counted, Install waits
  // for it by itself
  const holder = slots.heldBy && !slots.heldBy.startsWith("a read of") ? slots.heldBy : "";
  // the tablet's own battery, as Install and Reboot check it: 50% on battery, or 20% while it charges
  const bat = slots.battery;
  const low = bat && bat.percent < (bat.charging ? 20 : 50);
  // why the tablet can not take one of these now; they run only on a press, so the dialog says it and waits for you
  const blocked = away ? { why: `${name} is away.` }
    : holder ? { why: `${holder[0].toUpperCase()}${holder.slice(1)} runs on it now. Try again when it ends.` }
      : busy || installing ? { why: "Another change runs on it now. Try again when it ends." }
        : low ? { why: bat.charging ? `Its battery is at ${bat.percent}% while charging. Try again at 20%.` : `Its battery is at ${bat.percent}%. Plug in the charger, or try again at 50%.` }
          : null;
  const powerLine = bat ? `Battery ${bat.percent}%${bat.charging ? ", charging" : ""}.` : "";

  // set the other system to start next, after checking it, or back to what runs now; nothing restarts
  const switchTo = (slot) => async (report) => {
    if (slot !== slots.running) {
      report(0);
      const check = await tabletWork(apiService.checkTabletSlot(id, slot));
      if (slots.switch === "unsupported") throw new Error("this model does not switch back from here");
      if (!check.sound || !check.version) throw new Error(`the standby partition holds ${check.version || "no version"} and did not pass its check`);
      if (!(slots.bootable || []).includes(slot)) throw new Error(`${check.version} was not seen running here, and no install of it here ended well`);
    }
    report(slot === slots.running ? 0 : 1);
    await tabletWork(apiService.switchTabletSlot(id, slot));
    read();
    return slot === slots.running ? { done: `${slots.os} stays`, sub: "Nothing restarts." } : { done: `${versionOf(slot) || `Partition ${letter(slot)}`} starts at the next reboot`, sub: "Nothing restarts until you reboot." };
  };
  const reboot = async (report) => {
    report(0);
    await tabletWork(apiService.rebootTablet(id, other));
    setSlots(null);
    setOffer(null);
    return { done: `${name} reboots`, sub: "It is off for about a minute. Reconnect once it is back." };
  };
  const install = (image) => async () => {
    await apiService.installTabletVersion(id, image.version, image.older ? image.confirm : "");
    read();
    return { done: `Installing ${image.version}` };
  };
  const installFile = (f, downgrade) => async (report) => {
    report(0);
    await tabletWork(apiService.installTabletImage(id, f, downgrade));
    setFile(null);
    read();
    return { done: `Installing ${imageVersion(f.name)}` };
  };
  const cancel = () => apiService.cancelTabletInstall(id).then(read).catch((e) => toast.error(reason(e)));

  // the install as one dialog: what it does, and what the tablet will do
  const installSpec = (version, size, from, run, isOlder) => {
    const fit = fits[version];
    const misfit = fit && fit.misfits.length > 0;
    return {
      kind: "softwareInstall",
      title: `Install ${version}?`,
      does: [
        `It is installed next to ${slots.os}, which runs until you reboot.`,
        from,
        misfit ? `${fit.misfits.length} of your mods do not work on it yet: ${fit.misfits.join(", ")}.` : "",
        isOlder ? `${version} is older than ${slots.os}. ${OLDER}` : "",
        `It replaces ${back || "what the standby partition holds"}.`,
      ].filter(Boolean).join(" "),
      tablet: "Keeps working while it installs · about 10 minutes · no restart · keep it charging and awake",
      go: misfit ? "Install anyway" : isOlder ? "Install the older version" : "Install",
      danger: true,
      blocked,
      steps: ["Starting the install"],
      run,
    };
  };

  const newest = offer?.images?.[0];
  const newer = newest && !newest.older && newest.version !== slots.os && older(slots.os, newest.version) ? newest : null;
  const pick = offer?.images?.find((i) => i.version === chosen) || offer?.images?.find((i) => i.version !== slots.os);
  const fileVersion = file && imageVersion(file.name);
  const fileOlder = !!fileVersion && older(fileVersion, slots.os);

  const job_ = installing && (job && !job.ended
    ? { at: job.steps === 3 ? job.step - 1 : 1, pct: percent(job), detail: job.total ? `${mb(job.total)}` : "" }
    : { at: 2, pct: undefined, detail: "Leave it charging and awake." });

  return (
    <div className="sw-tab">
      {top}
      <div className="sw-slots">
        {[slots.running, other].filter((slot) => slot !== undefined && slot !== null).sort((a, b) => a - b).map((slot) => {
          const now = slot === slots.running;
          const version = now ? slots.os : back || "Not read";
          // the card that is not the next start is the one pressed: Standby to switch to it, or, once switched, the
          // running one to stay on it
          const switchable = !now && !slots.pending && !switched && slots.switch !== "unsupported" && !installing;
          const stay = now && switched;
          return (
            <Partition key={slot} label={`Partition ${letter(slot)}`} now={now} version={version}
              word={now ? "Running" : slots.pending || switched ? "Starts next" : "Standby"} fit={fitOf(version, now)}>
              {switchable && (
                <Action label={`Switch to Partition ${letter(slot)}`} spec={{
                  kind: "slotSwitch",
                  title: `Switch to Partition ${letter(slot)}${back ? `, ${back}` : ""}?`,
                  does: `It starts at the next reboot, instead of ${slots.os}. Nothing restarts now: Reboot is a press of its own, and until then you can stay on ${slots.os}.${back && older(back, slots.os) ? ` ${back} is older. ${OLDER}` : ""}`,
                  tablet: "No restart now · it is checked first",
                  go: "Switch",
                  blocked: away || holder || busy ? blocked : null,
                  steps: ["Checking the standby partition", "Setting it to start next"],
                  run: switchTo(other),
                }}>{pressCard(`Partition ${letter(slot)}, ${version}: switch to it`)}</Action>
              )}
              {stay && (
                <Action label={`Stay on ${slots.os}`} spec={{
                  kind: "slotSwitch",
                  title: `Stay on ${slots.os}?`,
                  does: `${back || `Partition ${letter(other)}`} no longer starts at the next reboot.`,
                  tablet: "No restart",
                  go: "Stay",
                  blocked: away || holder || busy ? blocked : null,
                  steps: ["Setting it back"],
                  run: switchTo(slots.running),
                }}>{pressCard(`Partition ${letter(slot)}, ${version}: stay on it`)}</Action>
              )}
            </Partition>
          );
        })}
      </div>
      {waiting && !installing && (
        <Group>
          <Row icon="power" title={`Reboot into ${nextName}`} sub={slots.pending ? "The install is done." : "You switched back."}>
            <Action label="Reboot" small variant="primary" spec={{
              kind: "reboot",
              title: `Reboot ${name} into ${nextName}?`,
              does: `${back || "It"} starts${back && fitLine(back) ? `. ${fitLine(back)}` : ""}. Writing not saved yet in an open document may be lost. ${AFTER}`,
              tablet: slots.pending
                ? `Off for about 1 minute · if it does not start, it goes back to ${slots.os} by itself`
                : `Off for about 1 minute · a switch by hand: if it does not start, it may not come back to ${slots.os} by itself`,
              go: "Reboot",
              danger: true,
              blocked,
              steps: ["Checking it once more", "Rebooting"],
              run: reboot,
            }} />
          </Row>
        </Group>
      )}
      {holder && <p style={HINT}>{`${holder[0].toUpperCase()}${holder.slice(1)} runs on ${name} now. Install, switching and reboot wait until it ends.`}</p>}

      {!waiting && (
        <>
          <Label>Newer version</Label>
          <Group>
            {installing ? (
              <div className="k-row">
                <div className="main">
                  <Progress step={INSTALL_STEPS[job_.at] || INSTALL_STEPS[2]} pct={job_.pct} steps={INSTALL_STEPS} at={job_.at} detail={job_.detail} />
                </div>
                {job && !job.ended && job.cancellable && <div className="x"><Button small onClick={cancel}>Cancel</Button></div>}
              </div>
            ) : !offer ? (
              <Row icon="download" title="Looking for a newer version" sub="Reading reMarkable's list" />
            ) : offer.error ? (
              <Row icon="download" title="reMarkable's list could not be read" sub={offer.error} />
            ) : newer ? (
              <Row icon="download" title={newer.version} sub={[mb(newer.size), fitLine(newer.version), powerLine].filter(Boolean).join(" · ")}>
                <Action label="Install" small variant="primary" spec={installSpec(newer.version, newer.size, `It comes from ${offer.host} and is checked twice, by this server and by the tablet.`, install(newer), false)} />
              </Row>
            ) : (
              <Row icon="check" title="Up to date" sub={`${slots.os} is the newest version reMarkable offers for it.`} />
            )}
          </Group>
          {job && job.ended && job.ended !== "started" && !installing && (
            <p style={HINT}>{job.ended === "failed" ? `The last install did not finish: ${job.error}` : job.ended === "cancelled" ? "The last install was cancelled before the tablet had it." : ""}</p>
          )}
          <p style={HINT}>It installs into standby while you keep working. Nothing restarts until you choose Reboot. If the new version does not start, the tablet goes back by itself.</p>
        </>
      )}

      <Updates device={id} link={link} busy={busy} onLinks={onLinks} />

      {shown && !installing && offer && !offer.error && (
        <>
          <Label>Other versions</Label>
          <Group>
            <Fold title="Choose a version" sub="To go further back, or install from a file">
              {offer.images.length > 0 && pick && (
                <div style={LINE}>
                  <Select label="Version" value={pick.version} onChange={setChosen}
                    options={offer.images.map((i) => ({ value: i.version, label: `${i.version}${i.version === back ? " · standby" : ""}${i.version === slots.os ? " · running" : ""}` }))} />
                  <Action label="Install" small spec={installSpec(pick.version, pick.size, `It comes from ${offer.host}, ${mb(pick.size)}.`, install(pick), pick.older)} />
                </div>
              )}
              <div style={LINE}>
                <Button small variant="quiet" icon="upload" onClick={() => chooser.current.click()}>From a file</Button>
                <span style={HINT}>{file ? file.name : "A .swu image you downloaded from reMarkable"}</span>
                <input ref={chooser} type="file" accept=".swu" hidden aria-label="reMarkable OS image" onChange={(e) => {
                  const f = e.target.files[0];
                  e.target.value = "";
                  if (f && !imageVersion(f.name)) { toast.error(`${f.name} is not a reMarkable image: its name is remarkable-production-image, the version, the model and public.swu`); return; }
                  setFile(f || null);
                }} />
                {fileVersion && (
                  <Action label={`Install ${fileVersion}`} small spec={installSpec(fileVersion, file.size, `It is sent from your computer, and the tablet checks it whole.`, installFile(file, fileOlder), fileOlder)} />
                )}
              </div>
              <p style={HINT}>Going back to an earlier version works on a reMarkable 2 or Paper Pro. The Paper Pro Move goes back only right after an install.</p>
            </Fold>
          </Group>
        </>
      )}
    </div>
  );
}

// Updates from reMarkable: the tablet installs them by itself, or waits for you; and whether one waits now. The
// setting restarts the tablet's app, so it is a button with its dialog, not a switch.
function Updates({ device, link, busy, onLinks }) {
  const sys = link.system || {};
  if (!sys.os) return null;
  const off = sys.autoupdate === "off" || (!!sys.engine && sys.engine !== "active");
  const stillRuns = sys.autoupdate === "off" && sys.engine === "active";
  const why = waitWhy(busy);
  const turn = (to) => async (report) => {
    report(0);
    const r = await apiService.runConfirmedTabletAction(device, to ? "updates-off" : "updates-on");
    onLinks();
    apiService.readTablet(device).catch(() => {});
    if (r.mods === false) return { done: `Updates are ${r.autoupdate === "off" ? "off" : "on"}`, sub: "The mods did not load: restart its app." };
    return { done: r.autoupdate === "off" ? "It waits for you to install updates" : "It installs updates by itself" };
  };
  return (
    <>
      <Label>Updates from reMarkable</Label>
      <Group>
        <Row icon="update" title="Install updates by itself"
          sub={stillRuns ? "Off in its settings, but its update service still runs." : off ? "Off: you choose here when to install. Each update removes the link, and Reconnect puts it back." : "On: it installs updates by itself. Each update removes the link, and Reconnect puts it back."}
          meta={<Status mood={off ? "none" : "ok"}>{off ? "Off" : "On"}</Status>}>
          <Action label={off ? "Turn on" : "Turn off"} small spec={{
            title: off ? "Let it install updates by itself?" : "Stop it installing updates by itself?",
            does: "Its own setting changes, so its Settings show it. A copy of its settings is kept first.",
            tablet: "Restarts its app once · about 20 seconds",
            restart: true,
            go: off ? "Turn on" : "Turn off",
            steps: ["Changing the setting", "Restarting its app"],
            run: turn(!off),
          }}>
            {/* the press waits beside its reason; its own run keeps its progress in place */}
            {(press) => <>{why && <span style={WHY}>{why}</span>}<Button small disabled={!!why} onClick={press}>{off ? "Turn on" : "Turn off"}</Button></>}
          </Action>
        </Row>
        {sys.pending && (
          <Row icon="clock" title="Waiting on the tablet" meta={<Status mood={sys.pending === "1" ? "warn" : "ok"}>{sys.pending === "1" ? "An update" : "Nothing"}</Status>}
            sub={sys.pending === "1" ? "It installs at the next restart." : ""} />
        )}
      </Group>
    </>
  );
}

// After the software changed, or the tablet started from its way back on the same software: syncing stopped, and
// Reconnect puts back what the change took, with the mods and extras.
function Changed({ device, link, busy, onLinks }) {
  const changed = link.softwareChanged;
  const slotOnly = !!changed.slotFrom && changed.from === changed.to;
  const vellum = link.system?.vellum === "yes";
  const left = changed.left || [];
  const steps = [
    left.includes("patches") && "Setting up the link",
    vellum && "Turning the mods' system parts on again",
    left.includes("proxy") ? "Reconnecting and restarting its app" : "Restarting its app",
  ].filter(Boolean);
  const why = waitWhy(busy);
  const run = async (report) => {
    let at = 0;
    if (left.includes("patches")) { report(at++); await tabletWork(apiService.runTabletAction(device, "install-patches", true)); }
    if (vellum) { report(at++); await tabletWork(apiService.runTabletAction(device, "vellum-reenable")); }
    report(at);
    await tabletWork(left.includes("proxy") ? apiService.runTabletAction(device, "reapply", true) : apiService.runTabletAction(device, "restart"));
    onLinks();
    return { done: "Connected again", sub: "Syncing now. Mods and extras were set up again too." };
  };
  return (
    <Notice kind="warn" icon="alert" action={
      <Action label="Reconnect" small variant="primary" spec={{
        title: "Reconnect it?",
        does: slotOnly ? "It started from its way back, which has no link to this server. Reconnect sets it up again." : `Sets up its link to this server again after the update to ${changed.to}.`,
        tablet: "Restarts its app once · about 1 minute",
        restart: true,
        go: "Reconnect",
        steps,
        run,
      }}>
        {(press) => <>{why && <span style={WHY}>{why}</span>}<Button small variant="primary" disabled={!!why} onClick={press}>Reconnect</Button></>}
      </Action>
    }>
      {slotOnly
        ? <><b>It started from its way back, {changed.to}, and syncing stopped.</b> Reconnect puts the link back, with your mods and extras.</>
        : <><b>The software changed to {changed.to} and syncing stopped.</b> Updates remove the link to this server. Reconnect puts it back, with your mods and extras.</>}
    </Notice>
  );
}
