import { useCallback, useEffect, useState } from "react";
import apiService from "../../services/api.service";
import { toast, reason } from "../../ui/toast";
import { useLiveReload } from "../../ui/live";
import { Button, Notice } from "../../ui/kit";

// A device sent a library that would take away nearly every document. The server holds it back until the owner says
// which one counts: nothing changes before that, and the devices keep the library as it was.
// `ask`: the page's action pattern, which asks with the tick that taking can not be undone.
export default function HeldLibrary({ onChanged, ask }) {
  const [held, setHeld] = useState(null);
  const load = useCallback(() => {
    apiService.heldLibrary().then((r) => setHeld(r.held)).catch(() => {});
  }, []);
  useEffect(load, [load]);
  useLiveReload(load);
  if (!held) return null;
  const docs = (n) => `${n} ${n === 1 ? "document" : "documents"}`;
  const done = (said) => () => { toast.success(said); load(); onChanged(); };
  const take = () => ask({
    title: "Take the smaller library?", does: `From ${docs(held.before)} to ${held.after}, here and on every device.`,
    danger: true, go: "Take it", steps: ["Taking the library"], requires: "This can not be undone",
    run: async () => { await apiService.takeHeldLibrary(); load(); onChanged(); return { done: "Took the library the device sent" }; },
  });
  const keep = () => apiService.keepHeldLibrary().then(done("Kept the library")).catch((e) => toast.error(reason(e)));
  return (
    <div className="held-library" role="alert">
      <Notice kind="warn" action={<span className="held-acts"><Button small onClick={take}>Take</Button><Button small variant="primary" onClick={keep}>Keep</Button></span>}>
        A device sent a library with {held.after} of {docs(held.before)}. Take it, or keep the library?
      </Notice>
    </div>
  );
}
