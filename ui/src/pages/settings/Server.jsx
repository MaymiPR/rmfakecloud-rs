// Settings > Server (docs/design/spec.html, Settings): the version that runs and how to update it, then the server's
// log. Users and the drawing pages have pages of their own; the older #users and #fonts addresses go there.
import { useEffect } from "react";
import { Redirect, useLocation } from "react-router-dom";
import { BackLink, Label, PageHead } from "../../ui/kit";
import { Backup } from "./Backup";
import { ServerLog } from "./ServerLog";
import { Updates } from "./Updates";

const MOVED = { "#users": "/settings/users", "#fonts": "/settings/drawing" };

export default function Server() {
  const { hash } = useLocation();
  useEffect(() => {
    if (hash === "#log" || hash === "#updates") document.getElementById(hash.slice(1))?.scrollIntoView();
  }, [hash]);
  if (Object.hasOwn(MOVED, hash)) return <Redirect to={MOVED[hash]} />;
  return (
    <div className="page narrow">
      <BackLink to="/settings">Settings</BackLink>
      <PageHead title="Server" lead="Its version, its updates and its log." />
      <div className="ob" id="updates"><Label>Updates</Label><Updates /></div>
      <Backup />
      <div id="log"><Label>Log</Label><ServerLog /></div>
    </div>
  );
}
