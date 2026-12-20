import { useLayoutEffect, useRef, useState } from "react";
import Icon from "../../ui/Icon";
import Menu from "../../ui/Menu";
import { Button, Check } from "../../ui/kit";
import "./documents.css";

// The one bar above the files: Select all first, then what can be done, in a fixed order, each button live only when
// it applies to what is chosen. `actions`: [{ label, icon, onClick, disabled, danger, items }]; one with `items` opens
// those as a menu, and in More they are listed under its label. What does not fit the width goes, from the end, into
// one More at the end, which lists only what applies now. `children` (the order) sit at the right end and never fold:
// the bar is one row at any width. Without anything listed (`total` 0) there is no Select all. `bare`: the buttons
// alone, for the reader's line. The count and Clear are under the list, in `ListFoot`. `keep`: how many of the first
// actions never fold, however narrow.
export default function ActionBar({ actions, count = 0, total = 0, onAll, label = "Actions", bare = false, keep = 0, children }) {
  const acts = useRef(null);
  const sizer = useRef(null);
  const [fit, setFit] = useState(actions.length);
  const shape = actions.map((a) => a.label).join("|");
  useLayoutEffect(() => {
    const measure = () => {
      if (!acts.current || !sizer.current) return;
      const style = getComputedStyle(acts.current);
      const room = acts.current.clientWidth - parseFloat(style.paddingLeft) - parseFloat(style.paddingRight);
      const gap = parseFloat(style.columnGap) || 0;
      const widths = [...sizer.current.children].map((c) => c.getBoundingClientRect().width);
      const more = widths.pop();
      const upTo = (k) => widths.slice(0, k).reduce((s, w) => s + w + gap, 0);
      if (upTo(widths.length) - gap <= room) { setFit(widths.length); return; }
      let k = widths.length - 1;
      while (k > keep && upTo(k) + more > room) k--;
      setFit(k);
    };
    measure();
    const seen = new ResizeObserver(measure);
    seen.observe(acts.current);
    return () => seen.disconnect();
  }, [shape, keep]);

  const button = (a, i, sizing) => {
    const variant = a.danger ? "danger quiet" : "quiet";
    if (a.items && !sizing) {
      return (
        <Menu key={i} className={`btn ${variant} docs-bar-btn`} label={a.label}
          button={<><Icon name={a.icon} /><span className="docs-bar-lbl">{a.label}</span></>} items={a.items} floating />
      );
    }
    return (
      <Button key={i} variant={variant} icon={a.icon} className="docs-bar-btn"
        disabled={sizing ? undefined : a.disabled} tabIndex={sizing ? -1 : undefined} onClick={sizing ? undefined : a.onClick}>
        {/* a menu's label may give way to its icon on a phone (the menu keeps its name); measured the same way */}
        {sizing && a.items ? <span className="docs-bar-lbl">{a.label}</span> : a.label}
      </Button>
    );
  };
  const shown = actions.slice(0, fit);
  const rest = actions.slice(fit);
  const live = rest.filter((a) => !a.disabled)
    .flatMap((a) => (a.items ? a.items.map((it) => ({ ...it, label: `${a.label} ${it.label}` })) : [{ label: a.label, danger: a.danger, onClick: a.onClick }]));
  const all = total > 0 && onAll;
  return (
    <div className={`docs-bar${bare ? " bare" : ""}`} role="group" aria-label={label}>
      <div className="docs-bar-top">
        {all && <span className="docs-all"><Check checked={count === total} mixed={count > 0} onChange={onAll} label="Select all" /></span>}
        <div className="docs-bar-acts" ref={acts}>
          {shown.map((a, i) => button(a, i))}
          {rest.length > 0 && (live.length
            ? <Menu className="btn quiet icon docs-bar-btn docs-bar-more" label="More" button={<Icon name="more" />} items={live} floating />
            : <Button variant="quiet" icon="more" label="More" className="docs-bar-btn docs-bar-more" disabled />)}
          {/* every button at its own width, unseen, to know what fits */}
          <div className="docs-bar-sizer" ref={sizer} aria-hidden="true">
            {actions.map((a, i) => button(a, i, true))}
            <Button variant="quiet" icon="more" label="More" className="docs-bar-btn docs-bar-more" tabIndex={-1} />
          </div>
        </div>
        {children && total > 0 && !bare && <div className="docs-bar-end">{children}</div>}
      </div>
    </div>
  );
}

// The quiet line under the list: how many there are, or how many are chosen with Clear.
export function ListFoot({ count, total, onClear }) {
  if (!total) return null;
  return (
    <p className="docs-foot" aria-live="polite">
      {count ? <>{count} chosen<Button variant="quiet" small onClick={onClear}>Clear</Button></> : `${total} ${total === 1 ? "item" : "items"}`}
    </p>
  );
}
