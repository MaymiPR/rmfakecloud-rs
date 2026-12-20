// Every component of the kit with its states, on one page for admins: what a page is built from (docs/design/spec.html,
// Components). Nothing here reaches the server.
import { useState } from "react";
import {
  Away, Button, Check, Chips, Empty, ErrorBox, Facts, Field, Fold, Folds, Group, Kinds, Label, Loading, Notice, PageHead, Plan, Progress, Result,
  Row, Select, SelectionBar, SetupSteps, Split, Star, Status, Switch, Tag, Tile, Tiles, Timeline,
} from "../ui/kit";
import { Action } from "../ui/action";
import { toast } from "../ui/toast";

const wait = (ms) => new Promise((r) => setTimeout(r, ms));

export default function Design() {
  const [on, setOn] = useState(true);
  const [checked, setChecked] = useState(false);
  // the demo that waits on a tablet asks the server about one, so it is in the page only once asked for
  const [waiting, setWaiting] = useState(false);
  const [star, setStar] = useState(true);
  const [chips, setChips] = useState(["all"]);
  const [keep, setKeep] = useState("10");
  const [away, setAway] = useState(false);
  const [picked, setPicked] = useState(null);
  const [chosen, setChosen] = useState([]);
  const [address, setAddress] = useState("couchdb");
  const backup = {
    title: "Back up Paper Pro Move now?",
    does: "Copies its documents and settings to this server.",
    tablet: "No restart · about 2 minutes",
    go: "Back up",
    steps: ["Reading the tablet", "Copying documents", "Checking"],
    blocked: away ? { why: "Paper Pro Move is away. This runs by itself when it is back.", go: "Run when it is back", when: "when it is back", queue: async () => ({ when: "when it is back" }) } : undefined,
    run: async (report) => {
      report(0); await wait(600);
      report(1, 40); await wait(600);
      report(2, 90); await wait(400);
      return { done: "Backed up", sub: "1,280 documents · 1.1 GB" };
    },
  };
  return (
    <div className="page">
      <PageHead title="Components" lead="Each part pages are built from, with its states. The rules for when to use each are in docs/design/spec.html." />

      <Label>Buttons</Label>
      <div className="k-chips" style={{ gap: 8 }}>
        <Button variant="primary">Back up now</Button>
        <Button>Download</Button>
        <Button variant="quiet">Rename</Button>
        <Button variant="danger">Delete</Button>
        <Button variant="danger" solid>Delete forever</Button>
        <Button small>Sync now</Button>
        <Button disabled>Off</Button>
        <Button variant="quiet" icon="more" label="More" />
      </div>

      <Label>Rows, folder rows and folds</Label>
      <Group>
        <Row title="Every night" sub="At 21:00 · keeps the last 10"><Switch checked={on} onChange={setOn} label="Every night" /></Row>
        <Row icon="tablet" title="Paper Pro Move" sub="Synced 2 min ago" meta={<Status mood="ok">Connected</Status>} to="/design" />
        <Row icon="archive" title="Old journal 2024" sub="Archived 3 Nov · 28 MB"><Button small>Restore</Button></Row>
        <Row title="Keep" sub="Older backups go first."><Select value={keep} label="Keep" onChange={setKeep} options={[{ value: "5", label: "The last 5" }, { value: "10", label: "The last 10" }, { value: "30", label: "The last 30" }]} /></Row>
        <Fold title="Other versions" sub="3 you can install"><p className="muted">Inside the fold.</p></Fold>
      </Group>

      <Label>Documents</Label>
      <div data-thumbs>
        <Group>
          <Row thumb="folder" icon="folder" title="Recipes" sub="Folder · 12 documents" />
          <Row thumb="paper" icon="note" title="Meeting notes" sub="Notebook · 4 pages · Yesterday" />
        </Group>
      </div>

      <Label>Groups that open each on its own</Label>
      <div data-folds>
        <Folds items={[
          { id: "design-link", icon: "cloud", title: "Link to this server", sub: "Syncing, proxy running", children: (
            <Row icon="cloud" title="Syncing" sub="Active 7 hours ago" meta={<Status mood="ok">Active</Status>}><Button small>Sync now</Button></Row>
          ) },
          { id: "design-extras", icon: "box", title: "Extras from this server", sub: "3 added, 1 to update", mood: "warn", word: "Needs you", children: (
            <>
              <Row icon="power" title="Triple-tap" sub="Opens what you pick with three taps." meta={<Status mood="warn">Update</Status>}><Button small>Update</Button></Row>
              <Row icon="rmobsidian" title="Send to vault" sub="Puts a page in your Obsidian vault." meta={<Status mood="ok">Installed</Status>}><Button small variant="quiet">Remove</Button></Row>
              <Row icon="rmpaprika" title="rmPaprika app" sub="Your pantry and lists on the tablet."><Button small>Install</Button></Row>
            </>
          ) },
          { id: "design-off", icon: "wrench", title: "When something is off", sub: "Nothing needs you", children: (
            <Row title="Restart its app" sub="The first thing to try.">
              <Action label="Restart" small spec={{
                title: "Restart the demo app?", does: "A demo: nothing restarts. It takes two seconds.", go: "Restart", steps: ["Restarting"],
                run: () => new Promise((done) => setTimeout(() => done({ done: "Restarted the demo" }), 2000)),
              }} />
            </Row>
          ) },
        ]} />
      </div>

      <Label>Tiles</Label>
      <Tiles>
        <Tile name="Sync" icon="cloud" mood="ok" value="Synced" sub="2 min ago · 1,280 documents"><Button small>Sync now</Button></Tile>
        <Tile name="Backup" icon="archive" mood="busy" value="Backing up" sub="Copying documents"><Progress step="Copying" /></Tile>
        <Tile name="Software" icon="disk" mood="warn" state="need" value="Changed" sub="Reconnect to sync again."><Button small variant="primary">Reconnect</Button></Tile>
        <Tile name="Mods" icon="box" value="16 installed" state="away" sub="Changes wait until it is back." />
      </Tiles>

      <Label>Choosing</Label>
      <Group>
        <Row title="Chips"><Chips multi label="Kinds" value={chips} onChange={setChips} options={[{ value: "all", label: "All" }, { value: "templates", label: "Templates", count: 12 }, { value: "tools", label: "Tools" }]} /></Row>
        <Row title="Check and star"><Check checked={checked} onChange={setChecked} label="Choose Bookmarks" /><Star on={star} onChange={setStar} label="Star Bookmarks" /></Row>
        <Row title="Status and tags" meta={<><Status mood="ok">Connected</Status><Status mood="busy">Syncing</Status><Status mood="warn">Check it</Status><Status mood="bad">Not syncing</Status><Status>Away</Status><Tag kind="new">New</Tag><Tag kind="accent">Update</Tag><Tag kind="warn">Needs you</Tag></>} />
      </Group>

      <Label>A list with its preview</Label>
      <div data-split>
        <Split pane={picked && <><h3>{picked}</h3><Facts items={[["Version", "1.4.2"], ["By", "Example Keeper"], ["Fits", "3.20 to 3.30"]]} /><Plan label="Install steps" steps={[{ k: "Download", text: "Bookmarks 1.4.2" }, { k: "Install", text: "Its files on the tablet" }, { k: "Restart", text: "The interface, once" }]} /></>}
          onClose={() => setPicked(null)}>
          <Group>
            {["Bookmarks", "Calendar pages"].map((n) => (
              <Row key={n} title={n} sub="A demo mod" keep
                lead={<Check checked={chosen.includes(n)} onChange={(on) => setChosen(on ? [...chosen, n] : chosen.filter((x) => x !== n))} label={`Choose ${n}`} />}>
                <Button small variant="quiet" onClick={() => setPicked(n)}>Preview</Button>
              </Row>
            ))}
          </Group>
          <SelectionBar count={chosen.length} onClear={() => setChosen([])}><Button small variant="primary">Install</Button></SelectionBar>
        </Split>
      </div>

      <Label>Timeline</Label>
      <div data-timeline>
        <Timeline days={[
          { day: "Today", items: [
            { key: "a", when: "09:14", mood: "ok", title: "Synced 14 documents", sub: "Meeting notes changed on the tablet." },
            { key: "b", when: "08:02", title: "Woke up", sub: "You opened its cover." },
          ] },
          { day: "Yesterday", items: [
            { key: "c", when: "18:31", mood: "warn", title: "Restarted its app", sub: "Because Bookmarks was updated." },
            { key: "d", when: "12:05", mood: "bad", title: "Paprika stopped", sub: "The server made a new key; the app on the tablet has the old one." },
          ] },
        ]}>
          <Row title="" sub="Kept 90 days." keep><Button small variant="quiet">Show older</Button></Row>
        </Timeline>
      </div>

      <Label>Fields</Label>
      <div data-fields style={{ maxWidth: 420 }}>
        <Field label="Address" help="A name or an address." value={address} onChange={(e) => setAddress(e.target.value)} />
        <Field label="Password" type="password" autoComplete="off" error={address ? "" : "Fill in the address first."} help="Used once, never kept." />
        <Field label="Setup link" multiline mono placeholder="obsidian://setuplivesync?settings=CHANGE_ME" />
      </div>

      <Label>Kinds to add</Label>
      <Kinds label="Kinds of connection" items={[
        { to: "/design", icon: "rmobsidian", name: "Obsidian", sub: "Notes to the tablet and back." },
        { to: "/design", icon: "rmpaprika", name: "Paprika", sub: "Recipes and timers." },
        { to: "/design", icon: "nas", name: "A NAS share", sub: "Files from your network." },
      ]} />

      <Label>Setup steps</Label>
      <SetupSteps steps={[
        { title: "Open Obsidian", body: <p className="muted">On your computer, open the vault.</p> },
        { title: "Copy its setup link", body: <p className="muted">From Self-hosted LiveSync.</p> },
        { title: "Paste it here", body: <p className="muted">The tablet gets the notes at its next sync.</p> },
      ]} />

      <Label>The action pattern</Label>
      <Group>
        <Row title="Back up now" sub="Ask, progress in place, a result that stays." keep>
          <Switch checked={away} onChange={setAway} label="Pretend the tablet is away" />
        </Row>
        <div data-action><Action key={away ? "away" : "here"} label="Back up now" spec={backup} small /></div>
        <div data-danger><Action label="Unpair the demo" variant="danger" small spec={{
          kind: "unpair", danger: true, title: "Unpair the demo tablet?", does: "A demo: nothing is unpaired.",
          tablet: "Nothing on a tablet changes", go: "Unpair", run: async () => ({ done: "Unpaired the demo" }),
        }} /></div>
        <div data-wait-on>{waiting
          ? <Action label="Restart the demo" small spec={{
            title: "Restart the demo tablet's interface?", does: "A demo: the server's queue is asked for a tablet named demo.",
            tablet: "Restarts its interface", restart: true, go: "Restart",
            waitOn: { device: "demo", action: "restart", args: {} },
            run: async () => ({ done: "Restarted the demo" }),
          }} />
          : <Button small variant="quiet" onClick={() => setWaiting(true)}>Show the action that waits on a tablet</Button>}</div>
        <div data-waits><Action label="Sync the demo" small spec={{
          title: "Sync the demo tablet?", does: "A demo: nothing syncs.", go: "Sync",
          blocked: { why: "The demo tablet is away. Press again when it is back." },
          run: async () => ({ done: "Synced the demo" }),
        }} /></div>
        <div data-requires><Action label="Put back the demo" small spec={{
          kind: "putBack", title: "Put back the demo backup?", does: "A demo: nothing is put back.",
          tablet: "Nothing on a tablet changes", go: "Put back", requires: "I know the documents on the tablet are replaced",
          run: async () => ({ done: "Put back the demo" }),
        }} /></div>
      </Group>

      <Label>Progress and results</Label>
      <Group>
        <Progress step="Copying 1,280 documents" pct={42} steps={["Reading the tablet", "Copying documents", "Checking"]} at={1} detail="512 of 1,280" time="About 1 min left" />
        <Result title="Backed up" sub="1,280 documents · 1.1 GB" />
        <Result failed title="The tablet stopped sending. Wake it, then try again." details="the tablet stopped sending for 60 seconds"><Button small>Try again</Button></Result>
      </Group>

      <Label>Notices and toasts</Label>
      <Notice kind="warn" action={<Button small>Reconnect</Button>}><b>The tablet&apos;s software changed.</b> Reconnect to sync again.</Notice>
      <Away name="reMarkable 2" seen="3 days ago" />
      <div className="k-chips" style={{ gap: 8, marginTop: 12 }}>
        <Button onClick={() => toast.success("Backed up")}>Show a toast</Button>
        <Button onClick={() => toast.error("The connection to the tablet broke. Wake the tablet, then try again.", "SSH: connection reset by peer")}>Show a failure</Button>
      </div>

      <Label>Empty, loading and error</Label>
      <Group><Empty icon="archive" title="Nothing is archived">Archive a document from its menu to free space on the tablet.</Empty></Group>
      <div style={{ height: 12 }} />
      <Loading rows={2} />
      <div style={{ height: 12 }} />
      <ErrorBox what="your documents" onRetry={() => toast.info("Read again")} />
    </div>
  );
}
