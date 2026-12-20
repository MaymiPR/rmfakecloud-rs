import { useEffect, useRef, useState } from "react";

// A modal sheet on the native <dialog>: focus stays inside, Escape closes it. A click outside closes it only when it
// has no field, so nothing typed is lost to a missed click.
export function Dialog({ title, onClose, onSubmit, children, footer, wide }) {
  const ref = useRef(null);
  useEffect(() => {
    const d = ref.current;
    if (d && !d.open) d.showModal();
    // the control marked data-autofocus starts with the focus (on a dangerous question, Cancel)
    const first = d && d.querySelector("[data-autofocus]");
    if (first) first.focus();
  }, []);
  const submit = (e) => {
    e.preventDefault();
    if (onSubmit) onSubmit(e);
  };
  return (
    <dialog ref={ref} className={wide ? "sheet wide" : "sheet"} onClose={onClose} onCancel={onClose}
      onClick={(e) => { if (e.target === ref.current && !ref.current.querySelector("input:not([type=checkbox]):not([type=radio]), textarea, select")) onClose(); }}>
      <form onSubmit={submit}>
        <h2>{title}</h2>
        {children}
        <div className="sheet-foot">{footer}</div>
      </form>
    </dialog>
  );
}

// `await confirm({ title, text, action, danger })` resolves to true when the action button is pressed.
let ask = null;
export function confirm(options) {
  return new Promise((resolve) => (ask ? ask({ ...options, resolve }) : resolve(window.confirm(options.title))));
}

export function ConfirmHost() {
  const [q, setQ] = useState(null);
  useEffect(() => {
    ask = setQ;
    return () => { ask = null; };
  }, []);
  if (!q) return null;
  const done = (answer) => { q.resolve(answer); setQ(null); };
  return (
    <Dialog title={q.title} onClose={() => done(false)} onSubmit={() => done(true)}
      footer={<>
        {/* on a dangerous question Cancel has the focus, so Enter on a dialog just opened answers no */}
        <button type="button" className="btn" onClick={() => done(false)} data-autofocus={q.danger ? "" : undefined}>Cancel</button>
        <button type="submit" className={`btn primary ${q.danger ? "danger" : ""}`} data-autofocus={q.danger ? undefined : ""}>{q.action || "OK"}</button>
      </>}>
      {q.text && <p className="sheet-text">{q.text}</p>}
    </Dialog>
  );
}
