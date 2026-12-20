// The action pattern of docs/design/spec.html: every action that changes a tablet, a connection or data goes the same
// way.
//  1. Ask: a dialog with the question, one line on what it does, and a grey line on what the tablet will do.
//  2. Safe to do now? When the tablet can not do it now, the grey line says why and when, and the button queues it
//     ("Run when it is back") instead of refusing.
//  3. Progress in place, where the button was.
//  4. A result line that stays, with the next step; a failure says what failed and offers Try again.
//
// <Action label="Back up now" spec={{
//   title: "Back up Paper Pro Move now?", does: "Copies its documents and settings to this server.",
//   tablet: "No restart · about 2 minutes", restart: false, go: "Back up",
//   kind: "backup",  // unlink, unpair, putBack, softwareInstall, slotSwitch and reboot run only on a press
//   danger: false,   // a dangerous action's dialog opens with Cancel focused
//   requires: "The documents on the tablet are replaced", // a tick the dialog's main button waits for; unticked
//                    // each time the dialog opens
//   waitOn: { device: "abc", action: "restart", args: {} },
//                    // what the server's queue runs for it: while the tablet can not take it now (asleep, busy,
//                    // restarted too often), the dialog says why and its button queues it, with Cancel after; a
//                    // press-only action only says why. The dialog is the confirmation the queue asks for.
//   blocked: { why: "It is away. This runs by itself when it is back.", go: "Run when it is back", queue: () => api... },
//                    // a page's own: without queue the dialog only says why, with Close; a queue needs its go words
//   steps: ["Reading the tablet", "Copying documents"],
//   run: async (report) => { report(0); ...; report(1, 40); ...; return { done: "Backed up", sub: "1,280 documents" }; },
// }} />
import { useState } from "react";
import { Dialog } from "./Dialog";
import { Button, Progress, Result, What } from "./kit";
import { toast, reason, detailsFor } from "./toast";
import { blockerOf, pressOnly, specProblem } from "./actionRules";
import { useReadiness } from "./readiness";
import { cancelQueued, queueAction } from "../services/tablet.api";

// `blocked` for a spec that waits on a tablet, from its readiness: queued on the server with the action's own args,
// confirmed by name since its dialog asked
function waitingOf(spec, ready) {
  const w = spec.waitOn;
  const stop = blockerOf(ready, !!spec.restart, pressOnly(spec));
  if (!stop || !stop.go) return stop;
  return {
    ...stop,
    queue: () => queueAction(w.device, w.action, { ...(w.args || {}), confirmed: w.action }, stop.when).then((r) => ({ id: r && r.id, when: stop.whenWords })),
    cancel: (id) => cancelQueued(w.device, id),
  };
}

export function Action({ spec, label, variant, small, icon, confirm = true, children }) {
  const [phase, setPhase] = useState("idle"); // idle, asking, running, done, failed, queued
  const [step, setStep] = useState({ at: 0, pct: undefined });
  const [out, setOut] = useState(null);
  // the required tick, given again every time the dialog opens
  const [ticked, setTicked] = useState(false);
  const waits = !!spec.requires && !ticked;
  const steps = spec.steps || [spec.going || "Working"];
  const problem = specProblem(spec, confirm);
  const ready = useReadiness(spec.waitOn && spec.waitOn.device ? spec.waitOn.device : "");
  const blocked = spec.blocked || (spec.waitOn && !problem ? waitingOf(spec, ready) : null);
  // a spec that breaks a safety rule stops the page in development; built, it still always asks
  if (problem && import.meta.env.DEV) throw new Error(`Action: ${problem}`);
  const asks = confirm !== false || !!problem;
  // an action that runs only on a press is never queued: when the tablet can not do it now, the dialog says why
  // one with no queue to go to waits for a press too: the dialog says why, with Close only
  const b = blocked && !pressOnly(spec) && typeof blocked.queue === "function" ? blocked : null;
  const held = blocked && !b ? blocked : null;

  const start = async () => {
    setPhase("running");
    setStep({ at: 0, pct: undefined });
    const report = (at, pct) => setStep({ at: typeof at === "number" ? at : Math.max(0, steps.indexOf(at)), pct });
    try {
      const r = (await spec.run(report)) || {};
      setOut({ title: r.done || spec.done || "Done", sub: r.sub, next: r.next });
      setPhase("done");
      if (spec.toast !== false) toast.success(r.done || spec.done || "Done");
    } catch (e) {
      // a failure the server put in plain words already says what failed and what to do; its raw text folds under
      // Details, never into the sentence
      const plain = !spec.failed && detailsFor(e);
      const title = spec.failed ? spec.failed(e) : plain ? reason(e) : `Could not ${(spec.go || label).toLowerCase()}: ${reason(e)}`;
      setOut({ title, details: detailsFor(e) });
      setPhase("failed");
      toast.error(title, detailsFor(e));
    }
  };
  const queue = async () => {
    setPhase("running");
    try {
      // what queues and cancels it is kept with the result: the tablet's readiness may change meanwhile
      const q = (await b.queue()) || {};
      const words = q.when || b.whenWords || b.when || "when it can";
      setOut({ title: `Queued: runs ${words}`, id: q.id, cancel: b.cancel });
      setPhase("queued");
      toast.info(`Queued: runs ${words}`);
    } catch (e) {
      setOut({ title: `Could not queue it: ${reason(e)}` });
      setPhase("failed");
    }
  };
  const cancel = async () => {
    try {
      if (out && out.cancel) await out.cancel(out.id);
      setPhase("idle");
      toast.info("Cancelled");
    } catch (e) {
      toast.error(reason(e));
    }
  };
  const press = () => {
    setTicked(false);
    if (!asks && !blocked && !spec.requires) start();
    else setPhase("asking");
  };

  if (phase === "running") return <Progress step={steps[step.at] || steps[0]} pct={step.pct} steps={steps} at={step.at} detail={spec.detail} />;
  if (phase === "done") return <Result title={out.title} sub={out.sub}>{out.next}</Result>;
  if (phase === "failed") return <Result failed title={out.title} details={out.details}><Button small onClick={press}>Try again</Button></Result>;
  if (phase === "queued") return <Result title={out.title} sub="Kept on this server. Cancel it any time."><Button small variant="quiet" onClick={cancel}>Cancel</Button></Result>;

  return (
    <>
      {children ? children(press) : <Button variant={variant} small={small} icon={icon} onClick={press}>{label}</Button>}
      {phase === "asking" && (
        <Dialog title={spec.title} onClose={() => setPhase("idle")} onSubmit={() => (held ? setPhase("idle") : waits ? undefined : b ? queue() : start())}
          footer={<>
            {/* on a dangerous action Cancel has the focus, so Enter on a dialog just opened runs nothing */}
            <Button onClick={() => setPhase("idle")} data-autofocus={spec.danger || held ? "" : undefined}>{held ? "Close" : "Cancel"}</Button>
            {held ? null : b
              ? <Button type="submit" variant={spec.danger ? "danger" : "primary"} solid={spec.danger} disabled={waits} data-autofocus={spec.danger || spec.requires ? undefined : ""}>{b.go}</Button>
              : <Button type="submit" variant={spec.danger ? "danger" : "primary"} solid={spec.danger} disabled={waits} data-autofocus={spec.danger || spec.requires ? undefined : ""}>{spec.go || label}</Button>}
          </>}>
          {spec.does && <p className="sheet-text">{spec.does}</p>}
          {spec.tablet && <What icon={spec.restart ? "power" : "tablet"}>{spec.tablet}</What>}
          {b && <What icon="clock" warn>{b.why}</What>}
          {held && <What icon="clock" warn>{held.why}{pressOnly(spec) ? " This one runs only on a press, so it waits for you." : ""}</What>}
          {spec.extra}
          {spec.requires && !held && (
            <label className="k-require">
              <input type="checkbox" className="k-check" checked={ticked} onChange={(e) => setTicked(e.target.checked)}
                data-autofocus={spec.danger ? undefined : ""} />
              <span>{spec.requires}</span>
            </label>
          )}
        </Dialog>
      )}
    </>
  );
}
