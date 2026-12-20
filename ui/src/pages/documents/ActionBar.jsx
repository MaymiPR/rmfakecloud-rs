import { useLayoutEffect, useRef, useState } from "react";
import Icon from "../../ui/Icon";
import Menu from "../../ui/Menu";
import { Button } from "../../ui/kit";
import "./documents.css";

// The one bar above the files: what can be done, in a fixed order, each button live only when it applies to what is
// chosen. `actions`: [{ label, icon, onClick, disabled, danger }]. What does not fit the width goes, from the end, into
// one More at the end, which lists only what applies now. Its second line is the list's head: Select all, the count of
// what is chosen (or of all there is) with Clear, and `children` at the right (the order). Without anything listed
// (`total` 0) there is no second line.
export default function ActionBar({ actions, count, total, onAll, onClear, label = "Actions", children }) {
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
      while (k > 0 && upTo(k) + more > room) k--;
      setFit(k);
    };
    measure();
    const seen = new ResizeObserver(measure);
    seen.observe(acts.current);
    return () => seen.disconnect();
  }, [shape]);

  const button = (a, i, sizing) => (
    <Button key={i} variant={a.danger ? "danger quiet" : "quiet"} icon={a.icon} className="docs-bar-btn"
      disabled={sizing ? undefined : a.disabled} tabIndex={sizing ? -1 : undefined} onClick={sizing ? undefined : a.onClick}>{a.label}</Button>
  );
  const shown = actions.slice(0, fit);
  const rest = actions.slice(fit);
  const live = rest.filter((a) => !a.disabled);
  return (
    <div className="docs-bar" role="group" aria-label={label}>
      <div className="docs-bar-acts" ref={acts}>
        {shown.map((a, i) => button(a, i))}
        {rest.length > 0 && (live.length
          ? <Menu className="btn quiet docs-bar-btn" label="More" button={<><Icon name="more" /><span>More</span></>}
            items={live.map((a) => ({ label: a.label, danger: a.danger, onClick: a.onClick }))} floating />
          : <Button variant="quiet" icon="more" className="docs-bar-btn" disabled aria-label="More">More</Button>)}
        {/* every button at its own width, unseen, to know what fits */}
        <div className="docs-bar-sizer" ref={sizer} aria-hidden="true">
          {actions.map((a, i) => button(a, i, true))}
          <Button variant="quiet" icon="more" className="docs-bar-btn" tabIndex={-1}>More</Button>
        </div>
      </div>
      {total > 0 && (
        <div className="docs-bar-tools">
          <label className="docs-all">
            <input type="checkbox" aria-label="Select all" checked={count === total} onChange={onAll} />
            <span>{count ? `${count} chosen` : `${total} ${total === 1 ? "item" : "items"}`}</span>
          </label>
          {count > 0 && <Button variant="quiet" small onClick={onClear}>Clear</Button>}
          <span className="docs-bar-space" />
          {children}
        </div>
      )}
    </div>
  );
}
