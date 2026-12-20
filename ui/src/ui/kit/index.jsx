// The component set of docs/design/spec.html (Components): one of each, with its states. Pages build from these
// instead of their own markup, so every page looks and behaves alike. The rules for when to use each are in the spec.
import { Fragment, useEffect, useId, useRef, useState } from "react";
import { Link } from "react-router-dom";
import Icon from "../Icon";
import Brand, { isBrand } from "../Brand";
import Select from "../Select";
import "./kit.css";

export { Select };

const cx = (...c) => c.filter(Boolean).join(" ");

// A button. `variant`: primary (the one main action in view), quiet, danger (outlined on a page; `solid` only as the
// last button of the dialog that confirms it). `small` inside rows. A button with only an icon needs `label`.
export function Button({ variant, solid, small, icon, label, children, className, type = "button", ...rest }) {
  return (
    <button type={type} className={cx("btn", variant, solid && variant === "danger" && "primary", small && "small", !children && "icon", className)}
      aria-label={!children ? label : undefined} title={!children ? label : undefined} {...rest}>
      {icon && <Icon name={icon} />}{children}
    </button>
  );
}

// A link that looks like a button, for an action that only goes to another page.
export function LinkButton({ to, variant, small, icon, children }) {
  return <Link to={to} className={cx("btn", variant, small && "small")}>{icon && <Icon name={icon} />}{children}</Link>;
}

export const Group = ({ children, className }) => <div className={cx("k-group", className)}>{children}</div>;
export const Label = ({ children }) => <div className="k-label">{children}</div>;

// The head of a page: its title, one line on what it is for, and at most one main action.
// The way back to the page above, over a page's head: "< Settings".
export const BackLink = ({ to, children }) => <Link className="k-back" to={to}><Icon name="left" />{children}</Link>;

export function PageHead({ title, lead, children }) {
  return (
    <div className="k-pagehead">
      <div><h1>{title}</h1>{lead && <p className="k-lead muted">{lead}</p>}</div>
      {children}
    </div>
  );
}

// A row: icon, title, one second line, then a value (`meta`) or actions (children) on the right. With `to` it is a
// folder row: the whole row opens a page and ends in a chevron. With `onClick` and no `to` the whole row is a button.
// `lead`: controls before the icon and title (the check box and star of a list to choose from), only on a row that is
// neither a link nor a button, since a control can not sit inside one.
// A row's icon: a kit icon in its tile, or one of the owner's projects' own icons (Brand) in its place. `thumb` draws
// a document's tile instead: "paper" a page (36 by 44, the paper colour), "folder" a square one; its icon is optional.
// A picture in the tile (a document's first page): asked for only near the view, shown once it is loaded, and on
// failure the tile stays as it is. The tile keeps its size, so nothing moves. `src` is an address, or a loader (a
// function with a `key`) that gives one, or null, once the row comes near the view: a picture drawn in the browser.
function Picture({ src }) {
  if (typeof src === "function") return <Drawn load={src} />;
  const [state, setState] = useState("wait");
  if (state === "failed") return null;
  return <img className={cx("k-pic", state === "shown" && "on")} src={src} alt="" loading="lazy" decoding="async" draggable={false}
    onLoad={() => setState("shown")} onError={() => setState("failed")} />;
}

function Drawn({ load }) {
  const spot = useRef(null);
  const [src, setSrc] = useState(null);
  useEffect(() => {
    let live = true;
    const io = new IntersectionObserver((seen) => {
      if (!seen.some((e) => e.isIntersecting)) return;
      io.disconnect();
      load().then((url) => { if (live && url) setSrc(url); });
    }, { rootMargin: "200px" });
    io.observe(spot.current);
    return () => { live = false; io.disconnect(); };
  }, [load]);
  return src ? <Picture src={src} /> : <span ref={spot} className="k-pic-spot" aria-hidden="true" />;
}

const RowIcon = ({ name, thumb, picture }) => (thumb
  ? <span className={cx("ri thumb", thumb)}>{name && <Icon name={name} />}{picture && <Picture key={picture.key || picture} src={picture} />}</span>
  : isBrand(name)
    ? <span className="ri brand"><Brand name={name} /></span>
    : <span className="ri"><Icon name={name} /></span>);

export function Row({ lead, icon, thumb, picture, title, sub, who, meta, children, to, onClick, keep, className, ...rest }) {
  const inner = (
    <>
      {lead && <span className="lead">{lead}</span>}
      {(icon || thumb) && <RowIcon name={icon} thumb={thumb} picture={picture} />}
      <div className="main">
        {who && <div className="who">{who}</div>}
        <div className="t">{title}</div>
        {sub && <div className="s">{sub}</div>}
      </div>
      {children && <div className="x">{children}</div>}
      {meta && <div className="m">{meta}</div>}
      {(to || onClick) && <span className="k-chev"><Icon name="chev" /></span>}
    </>
  );
  const cls = cx("k-row", keep && "keep", className);
  if (to) return <Link to={to} className={cls} {...rest}>{inner}</Link>;
  if (onClick) return <button type="button" className={cls} onClick={onClick} {...rest}>{inner}</button>;
  return <div className={cls} {...rest}>{inner}</div>;
}

// A row that opens in place, for what most people never need. Never fold what needs the person.
export function Fold({ icon, title, sub, meta, open, children }) {
  return (
    <details className="k-fold" open={open}>
      <summary className="k-row">
        {icon && <RowIcon name={icon} />}
        <div className="main"><div className="t">{title}</div>{sub && <div className="s">{sub}</div>}</div>
        {meta && <div className="m">{meta}</div>}
        <span className="k-chev"><Icon name="chev" /></span>
      </summary>
      <div className={cx("k-inside", !icon && "flush")}>{children}</div>
    </details>
  );
}

// Groups that open and close each on its own, as a tablet's Tools has them, so a second look costs no press: each
// closed group is one row that says its state in a few words; the group that needs the person opens by itself, and so
// does the one the address names (#its-id). Each item: { id, icon, title, sub, mood, word, children }, its children
// the group's rows. A closed group's rows stay mounted, so a dialog or a run in progress inside it is kept. `open`, when
// the page holds it, is the list of open ids (or one id, for a page that keeps one open at a time).
export function Folds({ items, open: shown, onOpen }) {
  const needs = items.find((i) => i.mood === "warn" || i.mood === "bad");
  const named = typeof window !== "undefined" ? items.find((i) => `#${i.id}` === window.location.hash) : null;
  const [own, setOwn] = useState(() => [...new Set([named?.id, needs?.id].filter(Boolean))]);
  const one = shown !== undefined && !Array.isArray(shown);
  const open = shown === undefined ? own : one ? (shown ? [shown] : []) : shown;
  const pick = (id) => {
    if (one) return onOpen?.(open.includes(id) ? null : id);
    const next = open.includes(id) ? open.filter((o) => o !== id) : [...open, id];
    setOwn(next);
    onOpen?.(next);
  };
  return <div className="k-folds">{items.map((i) => <FoldGroup key={i.id} item={i} open={open.includes(i.id)} onPick={() => pick(i.id)} />)}</div>;
}

// One group of Folds. While it is closed, a run inside it still shows on its head: Working while a row's progress
// runs, then that run's result (Done or Failed) until the group is opened and the result is seen.
function FoldGroup({ item: i, open, onPick }) {
  const rows = useRef(null);
  const [run, setRun] = useState(null);
  useEffect(() => {
    const el = rows.current;
    if (!el) return undefined;
    const read = () => setRun((was) => (el.querySelector(".k-progress") ? "busy"
      : el.querySelector(".k-result.failed") && was ? "failed" : el.querySelector(".k-result") && was ? "done" : was === "busy" ? null : was));
    read();
    const watch = new MutationObserver(read);
    watch.observe(el, { childList: true, subtree: true, attributes: true, attributeFilter: ["class"] });
    return () => watch.disconnect();
  }, []);
  useEffect(() => { if (open) setRun((r) => (r === "busy" ? r : null)); }, [open]);
  const shownRun = !open && run;
  const word = shownRun === "busy" ? "Working" : shownRun === "failed" ? "Failed" : shownRun === "done" ? "Done" : i.word;
  const mood = shownRun === "busy" ? "busy" : shownRun === "failed" ? "bad" : shownRun === "done" ? "ok" : i.mood;
  return (
    <section id={i.id} className={cx("k-group k-foldg", open && "open")}>
      <button type="button" className="k-row k-foldg-head" aria-expanded={open} aria-controls={`${i.id}-rows`} onClick={onPick}>
        {i.icon && <RowIcon name={i.icon} />}
        <div className="main"><div className="t">{i.title}</div>{i.sub && <div className="s">{i.sub}</div>}</div>
        <div className="m" aria-live="polite">{word ? <Status mood={mood}>{word}</Status> : null}</div>
        <span className="k-chev"><Icon name="chev" /></span>
      </button>
      <div className="k-foldg-rows" id={`${i.id}-rows`} hidden={!open} ref={rows}>{i.children}</div>
    </section>
  );
}

// A tile: only on a tablet's Overview, one thing that can be well or not. `mood` colours its dot; `state` (need, bad,
// away) its frame. The child is its one action, or its progress or result.
export function Tile({ name, icon, mood, state, value, sub, children }) {
  return (
    <section className={cx("k-tile", state)} aria-label={name}>
      <div className="k">{icon && <Icon name={icon} />}{name}{mood !== undefined && <StatusDot mood={mood} />}</div>
      <div className="v">{value}</div>
      {sub && <div className="s">{sub}</div>}
      <div className="act">{children}</div>
    </section>
  );
}
export const Tiles = ({ children }) => <div className="k-tiles">{children}</div>;

// A text field: the label above, help below in faint, and an error below in red in place of the help. The rest of the
// props go to the input (`type`, `value`, `onChange`, `placeholder`, `autoComplete`); `multiline` makes it a textarea.
export function Field({ label, help, error, multiline, mono, id, className, ...input }) {
  const auto = useId();
  const fid = id || auto;
  const note = error || help;
  const Box = multiline ? "textarea" : "input";
  return (
    <div className={cx("k-field", error && "error", className)}>
      <label htmlFor={fid}>{label}</label>
      <Box id={fid} className={cx("k-input", mono && "mono")} aria-invalid={error ? true : undefined} aria-describedby={note ? `${fid}-note` : undefined} {...input} />
      {note && <small id={`${fid}-note`} role={error ? "alert" : undefined}>{note}</small>}
    </div>
  );
}

// The kinds of a thing to add, as tiles to pick one from: an icon, a name and one line, each a link to its own setup
// page. `items` is [{ to, icon, name, sub }].
export const Kinds = ({ items, label }) => (
  <ul className="k-kinds" aria-label={label}>
    {items.map((k) => (
      <li key={k.to}><Link className="k-kind" to={k.to}><RowIcon name={k.icon} /><b>{k.name}</b><span className="s">{k.sub}</span></Link></li>
    ))}
  </ul>
);

// The numbered steps of a setup page, each a heading and what to do. `steps` is [{ title, body }].
export const SetupSteps = ({ steps }) => (
  <ol className="k-setup-steps">{steps.map((s, i) => <li key={i}><h3>{s.title}</h3>{s.body}</li>)}</ol>
);

// What happened, newest first, under a label for each day: the time, a dot in the event's colour on a rail, what
// happened and why. `days` is [{ day, items: [{ key, when, mood, title, sub }] }]; `children` go below the list.
export function Timeline({ days, label = "Log", children }) {
  return (
    <div className="k-group k-timeline">
      <ul className="k-tl" aria-label={label}>
        {days.map((d) => (
          <Fragment key={d.day}>
            <li className="day">{d.day}</li>
            {d.items.map((e) => (
              <li key={e.key} className="ev">
                <span className="when">{e.when}</span>
                <span className="rail"><StatusDot mood={e.mood} /></span>
                <div className="what"><div>{e.title}</div>{e.sub && <div className="s">{e.sub}</div>}{e.details && <Details text={e.details} />}</div>
              </li>
            ))}
          </Fragment>
        ))}
      </ul>
      {children}
    </div>
  );
}

// A list with the chosen item's preview beside it. `pane` is the preview, or nothing while none is chosen. Below
// 1100 px the pane opens as a sheet over the list, with Close (`onClose`).
export function Split({ children, pane, paneLabel = "Preview", onClose }) {
  return (
    <div className={cx("k-split", pane && "has-pane")}>
      <div className="k-split-main">{children}</div>
      {pane && (
        <aside className="k-pane" aria-label={paneLabel}>
          {onClose && <Button variant="quiet" small icon="x" label="Close" className="k-pane-close" onClick={onClose} />}
          {pane}
        </aside>
      )}
    </div>
  );
}

// What is chosen in a list, and what can be done to all of it: "N chosen", Clear, then the actions. Shown only while
// something is chosen; it stays at the bottom of the view.
export function SelectionBar({ count, onClear, children }) {
  if (!count) return null;
  return (
    <div className="k-selbar" role="region" aria-label="Chosen">
      <b>{count} chosen</b>
      <span className="k-spacer" />
      <Button variant="quiet" small onClick={onClear}>Clear</Button>
      {children}
    </div>
  );
}

// The steps an action will run, in order, before it is confirmed: each a short kind (`k`: Download, Install, Restart)
// and what it does.
export const Plan = ({ steps, label = "Steps" }) => (
  <ul className="k-plan" aria-label={label}>
    {steps.map((s, i) => <li key={i}>{s.k && <span className="k">{s.k}</span>}<span className="main">{s.text}</span></li>)}
  </ul>
);

// A few facts about one thing, as name and value pairs: `items` is [[name, value], ...].
export const Facts = ({ items }) => (
  <dl className="k-facts">{items.map(([name, value]) => <Fragment key={name}><dt>{name}</dt><dd>{value}</dd></Fragment>)}</dl>
);

// Chips: filters that can be on together (`multi`, value is an array) or one of a few views.
export function Chips({ options, value, onChange, multi, label }) {
  const on = (v) => (multi ? (value || []).includes(v) : value === v);
  const press = (v) => onChange(multi ? (on(v) ? value.filter((x) => x !== v) : [...(value || []), v]) : v);
  return (
    <div className="k-chips" role="group" aria-label={label}>
      {options.map((o) => (
        <button key={o.value} type="button" className={cx("k-chip", on(o.value) && "on")} aria-pressed={on(o.value)} onClick={() => press(o.value)}>
          {o.label}{o.count !== undefined && <span className="n"> {o.count}</span>}
        </button>
      ))}
    </div>
  );
}

// A switch takes effect at once. If a change needs a confirm or a restart, it is a button instead.
export function Switch({ checked, onChange, label, disabled }) {
  return (
    <label className="k-switch">
      <input type="checkbox" role="switch" checked={!!checked} disabled={disabled} aria-label={label} onChange={(e) => onChange(e.target.checked)} />
      <span />
    </label>
  );
}

// `mixed`: some but not all are chosen, drawn as a dash and told to a screen reader as "mixed"
export function Check({ checked, mixed = false, onChange, label }) {
  return (
    <input type="checkbox" className="k-check" checked={!!checked} aria-label={label} onChange={(e) => onChange(e.target.checked)}
      ref={(el) => { if (el) el.indeterminate = !checked && mixed; }} />
  );
}

export function Star({ on, onChange, label }) {
  return (
    <button type="button" className={cx("k-star", on && "on")} aria-pressed={!!on} aria-label={label} onClick={() => onChange(!on)}>
      {on ? "★" : "☆"}
    </button>
  );
}

// A dot and a word, for a thing's state. Colour never comes without the word. `mood`: ok, busy, warn, bad or none.
export const StatusDot = ({ mood }) => <span className={cx("k-dot", mood)} aria-hidden="true" />;
export const Status = ({ mood, children }) => <span className="k-status"><StatusDot mood={mood} />{children}</span>;

// A word in a box, for a kind or a count. `kind`: accent, warn, bad or new.
export const Tag = ({ kind, children }) => <span className={cx("k-tag", kind)}>{children}</span>;

// Progress where the action started: the step in words, a bar (indeterminate without `pct`), and the steps below
// when there are several.
export function Progress({ step, pct, steps, at = 0, detail, time }) {
  const known = typeof pct === "number";
  return (
    <div className="k-progress" role="status" aria-live="polite">
      <div className="top"><span>{step}</span>{known && <span className="pct">{Math.round(pct)}%</span>}</div>
      <div className={cx("k-bar", !known && "indet")}><i style={known ? { width: `${pct}%` } : undefined} /></div>
      {(detail || time) && <div className="detail"><span>{detail}</span><span>{time}</span></div>}
      {steps && steps.length > 1 && (
        <ul className="k-steps">{steps.map((s, k) => <li key={s} className={k < at ? "done" : k === at ? "now" : ""}>{s}</li>)}</ul>
      )}
    </div>
  );
}

// The line that stays after an action: what happened, and the next step if there is one (children).
export function Result({ failed, title, sub, details, children }) {
  return (
    <div className={cx("k-result", failed && "failed")} role={failed ? "alert" : "status"}>
      <span className="tick"><Icon name={failed ? "x" : "check"} /></span>
      <div className="main"><b>{title}</b>{sub && <div className="muted">{sub}</div>}{details && <Details text={details} />}</div>
      {children}
    </div>
  );
}

// What the tablet or the system said, as it said it, folded under "Details" below a plain sentence: never the sentence
// itself (the owner's decision on the UI review, M5).
export function Details({ text }) {
  return (
    <details className="k-details">
      <summary>Details</summary>
      <pre>{text}</pre>
    </details>
  );
}

// A state of the whole page, at most one, at the top, with its one action. `kind`: warn, bad or info.
export function Notice({ kind, icon, children, action }) {
  return (
    <div className={cx("k-notice", kind)} role={kind === "bad" ? "alert" : undefined}>
      <Icon name={icon || (kind === "info" ? "info" : "alert")} />
      <div className="main">{children}</div>
      {action}
    </div>
  );
}

// "What the tablet will do": the grey line of a dialog. `warn` when it says why it can not run now.
export function What({ icon = "tablet", warn, children }) {
  return <div className={cx("k-what", warn && "warn")}><Icon name={icon} /><span>{children}</span></div>;
}

// The whole content of a page that has none: what is missing, why it would be there, the one action that fills it.
export function Empty({ icon, title, children, action }) {
  return (
    <div className="k-empty">
      <div className={cx("big", isBrand(icon) && "brand")}>{isBrand(icon) ? <Brand name={icon} size={44} /> : <Icon name={icon || "folder"} />}</div>
      <h3>{title}</h3>
      {children && <p>{children}</p>}
      {action}
    </div>
  );
}

// Grey bars in the shape of the rows that are coming.
export function Loading({ rows = 3, label = "Loading" }) {
  return (
    <div className="k-group" role="status" aria-label={label}>
      {Array.from({ length: rows }, (_, i) => (
        <div className="k-row" key={i}><div className="main"><span className="k-sk w60" /><span className="k-sk w40" style={{ marginTop: 8 }} /></div></div>
      ))}
    </div>
  );
}

// What could not be read, that the data is safe, and Try again.
export function ErrorBox({ what, why, onRetry }) {
  return (
    <div className="k-group">
      <Empty icon="alert" title={`Could not read ${what}`} action={onRetry && <Button onClick={onRetry}>Try again</Button>}>
        {why || "Your data is safe."}
      </Empty>
    </div>
  );
}

// A tablet that is asleep or out of reach: when it was last seen, and that changes wait for it.
export function Away({ name, seen }) {
  return (
    <Notice kind="info" icon="moon">
      <b>{name} is away.</b> {seen ? `Last seen ${seen}. ` : ""}Changes made here reach it when it is back.
    </Notice>
  );
}
