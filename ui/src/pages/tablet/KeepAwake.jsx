// The Keep awake row of the Tools tab: the tablet's own mod, rmKeepAwake. Installed, a switch shows what the tablet
// says, with what holds it awake; not installed, the row says what it does and offers Install, through the link; after
// a software update that broke its service, the row offers Repair. The switch is the tablet's answer, read after the
// command, never what was asked. While this server has no release of it to install, the row says so and offers nothing.
import { useEffect, useState } from "react";
import { Action } from "../../ui/action";
import { Button, Row, Status, Switch } from "../../ui/kit";
import { toast, reason } from "../../ui/toast";
import { installKeepAwake, keepAwake, removeKeepAwake, repairKeepAwake, setKeepAwake } from "../../services/keepawake.api";

const BATTERY = "The tablet stays unlocked and uses battery while this is on.";
const WHAT = "Keeps the tablet from sleeping, for reading or while a timer runs.";
const HOLDERS = { paprika: "a Paprika timer" };

const NOT_RELEASED = /not released yet/i;

const clock = (unix) => new Date(unix * 1000).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });

// What holds it awake, in words: "On" for the switch, else the holders and when the last timed hold ends
export function holdWords(s) {
  if (!s.holding) return s.switch === "on" ? "On, but not holding it now: its service is not running." : "Off.";
  const reasons = s.reasons || [];
  if (reasons.includes("switch")) return "On.";
  const who = reasons.map((r) => HOLDERS[r] || r).join(" and ") || "something on the tablet";
  return `Held by ${who}${s.until > 0 ? ` until ${clock(s.until)}` : ""}.`;
}

export default function KeepAwake({ device, link, busy, name }) {
  const id = device.id;
  const [s, setS] = useState(null);
  const [failed, setFailed] = useState("");
  const [asking, setAsking] = useState(false);
  const read = () => keepAwake(id).then((r) => { setS(r); setFailed(""); }).catch((e) => setFailed(reason(e)));
  useEffect(() => { read(); }, [id]); // eslint-disable-line react-hooks/exhaustive-deps

  const flip = async (on) => {
    setAsking(true);
    try {
      const now = await setKeepAwake(id, on);
      setS(now);
      if ((now.switch === "on") !== on) toast.error(`${name} still says Keep awake is ${now.switch}.`);
    } catch (e) {
      toast.error(`Keep awake stays ${on ? "off" : "on"}: ${reason(e)}`);
    } finally {
      setAsking(false);
    }
  };

  // the tablet's own line comes first: installed, the switch works whatever this server's pin says. Only a tablet
  // that says it has none, with the link's piece unavailable (no release here, or no build for it), hears so
  // an empty pin: this server has no release yet; a pin: this tablet's board can not run it (reMarkable 1 and 2)
  const piece = link?.pieces?.keepawake;
  const unavailable = piece?.state === "unavailable";
  if ((s && !s.installed && unavailable) || NOT_RELEASED.test(failed)) {
    const why = !unavailable || !piece.pinned ? "Keep awake is not released yet." : "Keep awake is for the Paper Pro family.";
    return <Row icon="sun" title="Keep awake" sub={`${WHAT} ${why}`} />;
  }
  if (failed) {
    return (
      <Row icon="sun" title="Keep awake" sub={`Could not read it: ${failed}`}>
        <Button small disabled={busy} onClick={read}>Try again</Button>
      </Row>
    );
  }
  if (!s) return <Row icon="sun" title="Keep awake" sub="Reading the tablet." />;
  if (!s.installed) {
    return (
      <Row icon="sun" title="Keep awake" sub={`${WHAT} Install Keep awake to use this.`} meta={<Status mood="none">Not installed</Status>}>
        <Action spec={{
          title: `Install Keep awake on ${name}?`, does: `Puts the Keep awake mod on the tablet, with its switch off. ${BATTERY} It also adds a Keep awake switch to the tablet's own Settings, Battery, which shows after its app next starts.`,
          tablet: "No restart. A few seconds.", go: "Install", steps: ["Installing Keep awake"],
          run: () => installKeepAwake(id).then(read).then(() => ({ done: "Keep awake installed", sub: "Turn its switch on when you want it." })),
          failed: (e) => (NOT_RELEASED.test(reason(e)) ? "Keep awake is not released yet." : `Could not install Keep awake: ${reason(e)}`),
        }}>
          {(press) => <Button small disabled={busy} onClick={press}>Install</Button>}
        </Action>
      </Row>
    );
  }
  if (s.repair) {
    return (
      <Row icon="sun" title="Keep awake" sub="A software update took its service away. Repair sets it up again." meta={<Status mood="warn">Needs a repair</Status>}>
        <Action spec={{
          title: "Repair Keep awake?", does: "Sets its service up again on the tablet. The switch keeps its setting.",
          tablet: "No restart. A few seconds.", go: "Repair", steps: ["Repairing Keep awake"],
          run: () => repairKeepAwake(id).then(read).then(() => ({ done: "Keep awake repaired" })),
        }}>
          {(press) => <Button small disabled={busy} onClick={press}>Repair</Button>}
        </Action>
      </Row>
    );
  }
  return (
    <Row icon="sun" title="Keep awake" sub={`${holdWords(s)} ${BATTERY}`} meta={<Status mood={s.holding ? "ok" : "none"}>{s.holding ? "Awake" : "Off"}</Status>}>
      <Action spec={{
        title: `Remove Keep awake from ${name}?`, does: "Takes the mod off the tablet, its switch with it. The tablet sleeps as it did before.",
        tablet: "No restart. Its switch in Settings, Battery goes after its app next starts.", danger: true, go: "Remove", steps: ["Removing Keep awake"],
        run: () => removeKeepAwake(id).then(read).then(() => ({ done: "Keep awake removed" })),
      }}>
        {(press) => <Button small disabled={busy || asking} onClick={press}>Remove</Button>}
      </Action>
      {/* the switch last, so it sits where the other rows' buttons end */}
      <Switch label="Keep awake" checked={s.switch === "on"} disabled={busy || asking} onChange={flip} />
    </Row>
  );
}
