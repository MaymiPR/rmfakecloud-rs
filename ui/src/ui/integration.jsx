import { useEffect, useId, useRef, useState } from "react";
import Tip from "./Tip";
import Icon from "./Icon";
import { Dialog } from "./Dialog";
import { copy } from "./clientFiles";

// The parts every integration's own page is made of, in the order a page shows them: how it is doing (StatusCard),
// the settings most people change in one Group named Settings (Row, Toggle, Choice), then folder rows (NavRow) that
// each open a page of its own: a setup guide with its steps marked done once they are seen to be done (Guide, Step),
// and Advanced. A setting says itself in one line.

// How an integration is doing, as one dot before its name: filled when it runs, a ring when it is paused, a square
// when something needs a look, hollow and grey while it starts or is off. The words are in its title and its label,
// so the dot never says it by colour alone. `state` is { mood, title } (see integrationStates.js), or { mood: "off" }.
const DOT = { ok: "on", paused: "paused", warn: "error", off: "off", "": "off" };
// `still`: inside a button, the dot takes no focus of its own.
export function StatusDot({ state, className = "", still }) {
  const kind = DOT[state?.mood || ""] || "off";
  const label = `Status: ${state?.title || "off"}`;
  return <Tip text={label}><span className={`ig-dot ${kind} ${className}`} role="img" aria-label={label} tabIndex={still ? undefined : 0} /></Tip>;
}

// What the integration last did, in one line, and a few counts. How it is doing is the dot before the page's title;
// `mood` ("ok", "warn", "paused" or "" while starting) only marks the card. chips: [[count, text], ...].
export function StatusCard({ mood = "", line, error, chips = [], children }) {
  return (
    <div className={`ob-status ${mood}`} role="status">
      {line && <div className="ob-status-line muted">{line}</div>}
      {error && <div className="notice error">{error}</div>}
      {chips.length > 0 && (
        <ul className="ob-chips">
          {chips.map(([n, text]) => <li key={text}><b>{n}</b> {text}</li>)}
        </ul>
      )}
      {children && <div className="ig-status-links">{children}</div>}
    </div>
  );
}

// A titled card of rows.
export function Group({ heading, children }) {
  return (
    <section className="ob-group">
      {heading && <h2>{heading}</h2>}
      <div className="ob-group-rows">{children}</div>
    </section>
  );
}

// The one line under a name.
export function Hint({ desc }) {
  return desc ? <small>{desc}</small> : null;
}

function RowText({ name, htmlFor, desc }) {
  return (
    <span className="ob-row-text">
      {htmlFor ? <label htmlFor={htmlFor}><strong>{name}</strong></label> : <strong>{name}</strong>}
      <Hint desc={desc} />
    </span>
  );
}

// One setting or fact: its name, one line about it, and its control on the right.
// A state in a word with its colour, the same everywhere: good (green), warn (yellow: an update, or something to
// do), bad (red: missing or broken), unknown (grey ring: not read, or not reachable). The word says it; the colour
// only repeats it.
export function Mark({ tone = "unknown", children }) {
  return <span className={`mark ${tone}`}><i aria-hidden="true" />{children}</span>;
}

export function Row({ name, desc, children }) {
  return (
    <div className="ob-row">
      <RowText name={name} desc={desc} />
      {children && <span className="ob-row-control">{children}</span>}
    </div>
  );
}

// A row of states: its name and at most one line, then its action, then its state in a column of its own, so the
// states of every row line up. A row with nothing to do keeps the action's place empty. `lead` goes before the name.
export function StateRow({ name, desc, tone, word, children, lead }) {
  return (
    <div className="ob-row state-row">
      {lead && <span className="state-lead">{lead}</span>}
      <RowText name={name} desc={desc} />
      <span className="state-act">{children}</span>
      <span className="state-st">{word && <Mark tone={tone}>{word}</Mark>}</span>
    </div>
  );
}

// A row whose content takes the whole width under its name: a form, a block of commands.
export function BlockRow({ name, desc, children }) {
  return (
    <div className="ob-row ob-row-block">
      {name && <RowText name={name} desc={desc} />}
      {children}
    </div>
  );
}

export function Toggle({ label, help, checked, onChange, disabled }) {
  const id = useId();
  // shown at once; the page's next load confirms it
  const [on, setOn] = useState(!!checked);
  useEffect(() => setOn(!!checked), [checked]);
  return (
    <div className="ob-row">
      <RowText name={label} htmlFor={id} desc={help} />
      <input id={id} type="checkbox" className="ob-switch" role="switch" checked={on} disabled={disabled} onChange={(e) => { setOn(e.target.checked); onChange(e.target.checked); }} />
    </div>
  );
}

// Every choice shown at once, the picked one marked: one segmented pill, or with `stacked` a list of radio rows for
// longer texts, or with `chips` separate pills that wrap, for many choices. It is a radio group: the arrow keys move the choice. `options` is { value: text or element };
// `order` names the values in the order to show them, when that is not the object's.
export function Options({ label, labelledBy, value, options, order, stacked, onChange }) {
  const keys = order || Object.keys(options);
  const refs = useRef({});
  const known = keys.some((k) => String(k) === String(value));
  const move = (e, i) => {
    const d = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[e.key];
    if (!d) return;
    e.preventDefault();
    const k = keys[(i + d + keys.length) % keys.length];
    onChange(k);
    refs.current[k]?.focus();
  };
  return (
    <span role="radiogroup" aria-label={label} aria-labelledby={labelledBy} className={`ig-options${stacked ? " stacked" : ""}`}>
      {keys.map((k, i) => {
        const on = String(k) === String(value);
        return (
          <button key={k} type="button" role="radio" aria-checked={on} tabIndex={on || (!known && i === 0) ? 0 : -1} className={on ? "is-on" : ""}
            ref={(el) => { refs.current[k] = el; }} onClick={() => { if (!on) onChange(k); }} onKeyDown={(e) => move(e, i)}>
            {options[k]}
          </button>
        );
      })}
    </span>
  );
}

// A setting with a few values. Short texts sit beside the name as pills; long ones go below it as radio rows.
export function Choice({ label, help, value, options, order, onChange }) {
  const id = useId();
  const [v, setV] = useState(value);
  useEffect(() => setV(value), [value]);
  const keys = order || Object.keys(options);
  const stacked = keys.some((k) => String(options[k]).length > 16);
  return (
    <div className={stacked ? "ob-row ob-row-stacked" : "ob-row"}>
      <span className="ob-row-text">
        <strong id={id}>{label}</strong>
        <Hint desc={help} />
      </span>
      <Options labelledBy={id} value={v} options={options} order={keys} stacked={stacked} onChange={(k) => { setV(k); onChange(k); }} />
    </div>
  );
}

// A row that opens a page of its own, like the settings of a phone; with `word`, its state in a word with its colour.
export function NavRow({ icon, name, desc, tone, word, onOpen }) {
  return (
    <button type="button" className={`ob-row ob-nav${word !== undefined ? " nav-state" : ""}`} onClick={onOpen}>
      <Icon name={icon} />
      <span className="ob-row-text"><strong>{name}</strong>{desc && <small>{desc}</small>}</span>
      {word !== undefined && <span className="state-st">{word && <Mark tone={tone}>{word}</Mark>}</span>}
      <Icon name="right" />
    </button>
  );
}

// A short numbered guide, as a titled group: its heading says how it stands. Once every step is seen to be done it is
// one line with a mark, and its steps open in a dialog, to be done again. `id` lets a link scroll to it.
export function Guide({ id, heading, state, done, intro, children }) {
  const [steps, setSteps] = useState(false);
  const body = (
    <>
      {intro && <div className="ig-guide-intro">{intro}</div>}
      <ol className="ig-steps">{children}</ol>
    </>
  );
  return (
    <section id={id} className={`ob-group ig-guide${done ? " is-done" : ""}`}>
      <h2>{heading}{done && <Icon name="check" label="Done" />}</h2>
      {done ? (
        <div className="ob-group-rows">
          <div className="ob-row">
            <span className="ob-row-text"><small>{state}</small></span>
            <button type="button" className="btn" onClick={() => setSteps(true)}>Steps</button>
          </div>
        </div>
      ) : (
        <>
          {state && <p className="ig-group-state">{state}</p>}
          <div className="ob-group-rows">{body}</div>
        </>
      )}
      {done && steps && (
        <Dialog title={heading} onClose={() => setSteps(false)} footer={<button type="button" className="btn" onClick={() => setSteps(false)}>Close</button>}>
          <div className="ig-guide-dialog">{body}</div>
        </Dialog>
      )}
    </section>
  );
}

export function Step({ n, name, desc, done, children }) {
  return (
    <li className={`ig-step${done ? " is-done" : ""}`}>
      <span className="ig-step-mark">{done ? <Icon name="check" label="Done" /> : <span aria-hidden="true">{n}</span>}</span>
      <div className="ig-step-body">
        <strong>{name}</strong>
        <Hint desc={desc} />
        {children && <div className="ig-step-control">{children}</div>}
      </div>
    </li>
  );
}

// Lines for a terminal, with a button that copies them, under one line that says where to run them.
export function Commands({ text, label = "Commands", where = TERMINAL_WHERE }) {
  return (
    <>
    {where && <small className="ig-commands-where">{where}</small>}
    <div className="copy-line">
      <pre aria-label={label}>{text}</pre>
      <button type="button" className="btn" onClick={() => copy(text)}>Copy</button>
    </div>
    </>
  );
}

// The reMarkable's address, as the commands use it.
export function TabletField({ value, onChange }) {
  return (
    <label className="ig-inline-field">
      <span>The reMarkable's address</span>
      <input type="text" className="ob-tablet" value={value} onChange={(e) => onChange(e.target.value)} spellCheck="false" autoComplete="off" />
    </label>
  );
}

export const TABLET_HELP = "10.11.99.1 over USB. On Wi-Fi, the address and the SSH password are under Settings, Help, About, Copyrights and licenses. Its Tailscale address works too, once Tailscale SSH is switched on there.";
// Said once above the commands: where to run them.
export const TERMINAL_WHERE = "In a terminal (PowerShell on Windows), in the folder of the downloaded files, run:";

// A quiet mark that an update waits: beside a name, on a list row or an integration.
export function UpdateDot({ count = 1 }) {
  const label = count === 1 ? "Update available" : `${count} updates available`;
  return <span className="update-dot" role="img" aria-label={label} title={label} />;
}
