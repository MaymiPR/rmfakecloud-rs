// Update everything on a tablet (docs/usage/tablet-queue.md, Update everything): one row on the Overview with what the
// tablet can update, and one press that runs it. The plan is GET /ui/api/tablets/{id}/update-plan: { plan: { id,
// steps: [{ kind, action?, title, packages?, from?, to?, ownPress }], breaks, notes }, run }. The press runs exactly
// that plan by its id (POST .../update-plan/{id}/run), so the dialog lists every step read-only: there is nothing to
// pick. A newer reMarkable OS is listed, but runs only on its own press on the reMarkable OS tab.
import { useCallback, useEffect, useState } from "react";
import { Link } from "react-router-dom";
import apiService from "../../services/api.service";
import { Action } from "../../ui/action";
import { Group, Label, Notice, Plan, Row, Tile } from "../../ui/kit";
import { tabletPath } from "../../routes";

const plansOf = (device) => `/${encodeURIComponent(device)}/update-plan`;
export const readPlan = (device) => apiService.tabletLink("GET", plansOf(device), undefined, true);
const runPlan = (device, id) => apiService.tabletLink("POST", `${plansOf(device)}/${encodeURIComponent(id)}/run`, undefined, true);

const runs = (p) => p.steps.filter((s) => !s.ownPress);
const POLL_MS = 2000;
// how long without a run of this plan before the page says the server lost it
const LOST_MS = 30000;

// What the tablet will do, in the grey line. Vellum may stop the app while it works and start it again (a package's
// hook), and a package that loads into the app needs a restart to load its change; an extra restarts the app once, at
// the end of the run.
export function tabletLine(packages, extras) {
  if (packages && extras) return "Its app may stop and start again while Vellum works, and restarts once at the end · a few minutes";
  if (packages) return "Its app may stop and start again while Vellum works: if a change does not show, restart it from Tools · a few minutes";
  return "Restarts its app once at the end · a few minutes";
}
const versions = (from, to) => (from && to ? `${from} → ${to}` : to || "");

// the plan as the kit's Plan, grouped in the order it runs: the backup, each package, each extra, then the software
export function planSteps(plan) {
  const out = [];
  for (const s of plan.steps) {
    if (s.kind === "backup") out.push({ k: "Back up", text: "The tablet's documents and settings, first" });
    else if (s.kind === "mods") for (const p of s.packages || []) out.push({ k: "Update", text: `${p.name} ${versions(p.from, p.to)}`.trim() });
    else if (s.kind === "extra") out.push({ k: "Update", text: `${s.title.replace(/^Update /, "")} ${versions(s.from, s.to)}`.trim() });
    else if (s.kind === "software") out.push({ k: "Not here", text: `${s.title}: its own press on the reMarkable OS tab` });
  }
  return out;
}

// what the row says the plan holds: "2 packages, 1 extra"
export function summary(plan) {
  const n = (kind) => plan.steps.filter((s) => s.kind === kind).reduce((a, s) => a + (kind === "mods" ? (s.packages || []).length : 1), 0);
  const parts = [];
  const mods = n("mods");
  const extras = n("extra");
  if (mods) parts.push(mods === 1 ? "1 package" : `${mods} packages`);
  if (extras) parts.push(extras === 1 ? "1 extra" : `${extras} extras`);
  const sw = plan.steps.find((s) => s.kind === "software");
  if (sw) parts.push(`reMarkable OS ${sw.to} on its own press`);
  return parts.join(", ");
}

// the run's words for the result, or the failure it ended with
function ended(run) {
  const failed = run.steps.find(([, state]) => state === "failed");
  if (failed) throw new Error(`${failed[0]}: ${failed[2] || "it failed"}`);
  const done = run.steps.filter(([, state]) => state === "done").length;
  return { done: "Updated", sub: done === 1 ? "1 step done" : `${done} steps done` };
}

// the tablet's plan, read as the page opens; `load` reads it again
function usePlan(id) {
  const [plan, setPlan] = useState(null);
  const [failed, setFailed] = useState("");
  const load = useCallback(() => {
    readPlan(id).then((r) => { setPlan(r.plan); setFailed(""); }).catch((e) => setFailed(e.message));
  }, [id]);
  useEffect(load, [load]);
  return { plan, setPlan, failed, load };
}

// Update everything's one press, with its dialog, for the plan read
function planSpec(id, name, plan, setPlan, load) {
  const steps = runs(plan);
  const extras = plan.steps.some((s) => s.kind === "extra");
  const packages = plan.steps.some((s) => s.kind === "mods");
  const software = plan.steps.find((s) => s.kind === "software");
  const spec = {
    title: `Update everything on ${name}?`,
    does: "Backs it up first, then runs each step below in this order. It stops at the first step that fails.",
    tablet: tabletLine(packages, extras),
    restart: packages || extras,
    go: "Update everything",
    steps: steps.map((s) => s.title),
    extra: (
      <>
        <Plan label="What it updates" steps={planSteps(plan)} />
        {software && <p className="sheet-text">reMarkable OS {software.to} is not part of this: install it from <Link to={tabletPath(id, "software")}>reMarkable OS</Link>.</p>}
        {plan.notes.map((n) => <Notice key={n} kind="warn">{n}</Notice>)}
      </>
    ),
    failed: (e) => `Could not update everything: ${e.message}`,
    run: async (report) => {
      try {
        await runPlan(id, plan.id);
      } catch (e) {
        load(); // the plan changed or another run is on: show what the tablet has now
        throw e;
      }
      // the run goes on on the server; its steps are read until it ends. The server keeps a run in memory only, so
      // when no run of this plan is there for a while, the server lost it.
      let missing = 0;
      for (;;) {
        await new Promise((r) => setTimeout(r, POLL_MS));
        const r = await readPlan(id).catch(() => null);
        const run = r && r.run;
        if (!run || run.planId !== plan.id) {
          if (++missing * POLL_MS >= LOST_MS) {
            load();
            throw new Error("the server lost the run, as it restarted: look at the tablet before you update again");
          }
          continue;
        }
        missing = 0;
        const at = run.steps.findIndex(([, state]) => state === "running");
        if (at >= 0) report(steps.findIndex((s) => s.title === run.steps[at][0]));
        if (run.ended) {
          setPlan(r.plan);
          window.dispatchEvent(new CustomEvent("rmfakecloud:changed", { detail: { kind: "tablet.updated" } }));
          return ended(run);
        }
      }
    },
  };
  return { steps, software, spec };
}

// The Overview's Upgrades card: what the plan holds, and the whole card opens Update everything's dialog. With
// nothing to run it only says so.
export function UpgradesCard({ device, name }) {
  const id = device.id;
  const { plan, setPlan, failed, load } = usePlan(id);
  if (failed) return <Tile name="Upgrades" icon="download" mood="bad" value="Not read" sub={failed} />;
  if (!plan) return <Tile name="Upgrades" icon="download" value="Reading" />;
  const { steps, software, spec } = planSpec(id, name, plan, setPlan, load);
  if (!steps.length) return <Tile name="Upgrades" icon="check" mood="ok" value="Up to date" sub={software ? `reMarkable OS ${software.to}` : ""} />;
  const what = summary(plan);
  return (
    <Tile name="Upgrades" icon="download" mood="warn" value={`${steps.length} to run`} sub={what}>
      <Action spec={spec} label="Update everything">
        {(press) => <button type="button" className="card-press" aria-label={`Upgrades: ${what}. Update everything`} onClick={press} />}
      </Action>
    </Tile>
  );
}

export default function UpdateEverything({ device, name }) {
  const id = device.id;
  const { plan, setPlan, failed, load } = usePlan(id);

  if (!plan && !failed) return null;
  const title = "Updates for mods, extras and software";
  if (failed) {
    return (
      <div className="update-everything">
        <Label>Updates</Label>
        <Group><Row icon="alert" title={title} sub={`Could not read what can be updated: ${failed}`} /></Group>
      </div>
    );
  }
  const { steps, software, spec } = planSpec(id, name, plan, setPlan, load);

  return (
    <div className="update-everything">
      <Label>Updates</Label>
      <Group>
        {steps.length === 0 ? (
          <Row icon="check" title={title} sub={software ? summary(plan) : "Everything is up to date"} />
        ) : (
          <Row icon="download" title={title} sub={summary(plan)}>
            <Action label="Update everything" small spec={spec} />
          </Row>
        )}
      </Group>
    </div>
  );
}
