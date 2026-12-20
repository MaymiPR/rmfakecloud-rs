// How each integration with a page of its own is doing, said once: the dot before its name on its page and in
// Connections, with `title` as the dot's word: the one vocabulary of the web ui, the plug-in and the tablet
// (Connected, Syncing, Paused, Needs you, Failed, Starting). mood is "ok", "warn", "paused" or "" while it starts.

// `o` is the answer of /ui/api/obsidian.
export function obsidianState(o) {
  const st = o.status && o.status.version ? o.status : null;
  if (o.error || (st && !st.ok)) return { mood: "warn", title: "Failed" };
  if (st?.paused) return { mood: "paused", title: "Paused" };
  if (st?.waiting || st?.conflicts?.length) return { mood: "warn", title: "Needs you" };
  if (st) return { mood: "ok", title: "Connected" };
  return { mood: "", title: "Starting" };
}

// `o` is the answer of /ui/api/mods.
export function modsState(o) {
  if (o.checkError) return { mood: "warn", title: "Failed" };
  if (o.checkedAt) return { mood: "ok", title: "Connected" };
  return { mood: "", title: "Starting" };
}

// `o` is the answer of /ui/api/paprika.
export function paprikaState(o) {
  const st = o.status || {};
  const paused = st.pausedUntil * 1000 > Date.now();
  if (st.error && !paused) return { mood: "warn", title: "Failed" };
  if (paused) return { mood: "paused", title: "Paused" };
  if (st.loaded) return { mood: "ok", title: "Connected" };
  return { mood: "", title: "Starting" };
}
