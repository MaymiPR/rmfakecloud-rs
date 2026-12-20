import { useCallback, useEffect, useState } from "react";
import apiService from "../../services/api.service";
import Icon from "../../ui/Icon";
import { toast, reason } from "../../ui/toast";
import { fullDate } from "../../ui/time";
import { writeClipboard } from "../../ui/clientFiles";

// The newest lines of the server log (kept in memory by the server, gone after a restart).
export function ServerLog() {
  const [lines, setLines] = useState(null);
  const [problemsOnly, setProblemsOnly] = useState(false);
  const load = useCallback(() => {
    apiService.serverLog().then(setLines).catch((e) => toast.error(`Could not load the log: ${reason(e)}`));
  }, []);
  useEffect(load, [load]);
  const shown = (lines || []).filter((l) => !problemsOnly || /level=(warning|error)/.test(l));
  // every line shown, to paste into a message or an issue
  const copy = () => writeClipboard(shown.join("\n"))
    .then(() => toast.success(`Copied ${shown.length} ${shown.length === 1 ? "line" : "lines"}`))
    .catch(() => toast.error("The browser did not allow copying. Select the log and copy it instead."));
  return (
    <>
      <div className="actions" style={{ margin: "0.75rem 0" }}>
        <label className="check" style={{ margin: 0, marginRight: "auto" }}>
          <input type="checkbox" checked={problemsOnly} onChange={(e) => setProblemsOnly(e.target.checked)} />Warnings and errors only
        </label>
        <button className="btn" onClick={copy} disabled={!shown.length}>Copy all</button>
        <button className="btn" onClick={load}><Icon name="refresh" />Refresh</button>
      </div>
      {lines && <pre className="log">{shown.length ? shown.join("\n") : problemsOnly ? "No warnings or errors since the server started." : "The log is empty."}</pre>}
      <p className="muted" style={{ marginTop: "0.5rem" }}>The newest 500 lines since the server started, as of {fullDate(Date.now())}.</p>
    </>
  );
}
