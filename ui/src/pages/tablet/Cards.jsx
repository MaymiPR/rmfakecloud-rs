// A tablet's Overview cards (owner, 2026-12-20, item 8): Sync, Backup, reMarkable OS, Mods, Upgrades and This tablet,
// two rows of three, or three and two without Mods (cards.css). Each card is one press as a whole: a link to its tab,
// or Upgrades' dialog. It reads only what the server already holds. Mods shows only once mods are set up: added on
// this server, and set up on the tablet by the Mods tab's own rule (modsSetUp).
import { useEffect, useState } from "react";
import { Link } from "react-router-dom";
import apiService from "../../services/api.service";
import { Tile, Tiles } from "../../ui/kit";
import { ago } from "../../ui/time";
import { modsSetUp, SLUG_OF, tabletPath } from "../../routes";
import { UpgradesCard } from "./UpdateEverything";
import "./cards.css";

// a backup's name is its time: 20261217T180000Z.tar
const backupTime = (name) => {
  const m = /^(\d{4})(\d{2})(\d{2})T(\d{2})(\d{2})(\d{2})Z/.exec(name || "");
  return m ? new Date(Date.UTC(+m[1], m[2] - 1, +m[3], +m[4], +m[5], +m[6])).toISOString() : "";
};

// a time at the start of a card, as the start of a sentence: "Yesterday", "2 min ago"
const Ago = (t) => { const a = ago(t); return a ? a[0].toUpperCase() + a.slice(1) : ""; };

// A card that opens a page: the kit's tile, with one link over all of it
export function CardLink({ to, name, value, ...tile }) {
  return (
    <Tile name={name} value={value} {...tile}>
      <Link className="card-press" to={to} aria-label={`${name}: ${value}`} />
    </Tile>
  );
}

export default function Cards({ device, link, admin, sync, name }) {
  const id = device.id;
  const [backups, setBackups] = useState(null);
  const [mods, setMods] = useState(null);
  const linked = admin && !!link;
  useEffect(() => {
    if (!linked) return;
    apiService.tabletBackups(id).then(setBackups).catch(() => setBackups({ backups: [], job: null, failed: true }));
    apiService.mods().then((o) => setMods(o?.added ? (o.tablets || []).find((t) => t.device === id) || { none: true } : { off: true })).catch(() => setMods({ off: true }));
  }, [id, linked]);
  const to = (s) => tabletPath(id, SLUG_OF[s] || s);

  const manage = <CardLink name="This tablet" icon="tablet" value={name} sub={device.product && device.product !== name ? device.product : ""} to={to("manage")} />;
  if (!linked) return <div className="ov-cards"><Tiles>{manage}</Tiles></div>;

  const newest = backups?.backups?.[0];
  const job = backups?.job;
  const backup = !backups ? { value: "Reading" }
    : job && !job.ended ? { mood: "busy", value: job.kind === "restore" ? "Restoring" : "Backing up" }
      : job && job.ended === "failed" && job.kind === "backup" ? { mood: "bad", value: "Did not finish" }
        : newest ? { mood: "ok", value: Ago(backupTime(newest.name)), sub: `${backups.backups.length} ${backups.backups.length === 1 ? "tablet backup" : "tablet backups"}` }
          : { mood: "warn", value: "None yet" };
  const modsCard = !mods || mods.off || !modsSetUp(link) ? null
    : mods.none ? { value: "Not read yet" }
      : mods.upgrades ? { mood: "warn", value: `${mods.upgrades} ${mods.upgrades === 1 ? "upgrade" : "upgrades"}` }
        : { mood: "ok", value: "Up to date", sub: mods.readAt ? `Checked ${ago(mods.readAt)}` : "" };

  return (
    <div className="ov-cards">
      <Tiles>
        <CardLink name="Sync" icon="sync" mood={link.softwareChanged ? "bad" : sync.mood === "ok" ? "ok" : undefined}
          value={link.softwareChanged ? "Stopped" : sync.title} to={to("cloud")} />
        <CardLink name="Backup" icon="disk" {...backup} to={to("backups")} />
        <CardLink name="reMarkable OS" icon="tablet" mood={link.tested === false ? "warn" : "ok"} value={link.version || "Not read yet"}
          sub={link.tested === false ? "Not supported yet" : "Supported"} to={to("os")} />
        {modsCard && <CardLink name="Mods" icon="box" {...modsCard} to={to("mods")} />}
        <UpgradesCard device={device} name={name} />
        {manage}
      </Tiles>
    </div>
  );
}
