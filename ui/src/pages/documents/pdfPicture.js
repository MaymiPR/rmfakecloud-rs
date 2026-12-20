// Page 1 of a PDF, drawn in this browser for its row's tile: the server sends the PDF's own file in the byte ranges
// pdf.js asks for, so a large PDF is not fetched whole for a small picture. pdf.js loads only when a PDF row that has
// no kept picture comes into view; at most two are drawn at once, and one that takes longer than ten seconds, is too
// large or fails keeps the plain tile. A drawn picture is kept in this browser (IndexedDB, by document and version)
// until the document changes or someone signs out or in; a failure is kept for a day, so a PDF that can not be drawn
// in time is not fetched again on every visit.
import apiService from "../../services/api.service";

const MAX_BYTES = 100 * 1024 * 1024;
// pixels across: the tile is 36 wide, drawn sharp on a screen of three pixels to the point
const WIDTH = 108;
const TIME = 10000;
const DB = "rmfakecloud-previews";
const STORE = "pdf";
const RETRY = 24 * 60 * 60 * 1000;

let lib;
const pdfjs = () => (lib ||= Promise.all([import("pdfjs-dist"), import("pdfjs-dist/build/pdf.worker.min.mjs?url")])
  .then(([m, worker]) => { m.GlobalWorkerOptions.workerSrc = worker.default; return m; }));

let running = 0;
const waiting = [];
const turn = () => new Promise((go) => { if (running < 2) { running += 1; go(); } else waiting.push(go); });
const done = () => { const next = waiting.shift(); if (next) next(); else running -= 1; };

let opened;
const db = () => (opened ||= new Promise((ok, no) => {
  if (!window.indexedDB) { no(new Error("no IndexedDB")); return; }
  const r = window.indexedDB.open(DB, 1);
  r.onupgradeneeded = () => r.result.createObjectStore(STORE);
  r.onsuccess = () => ok(r.result);
  r.onerror = () => no(r.error);
}));

// what this browser kept for the document's version: { blob } (null after a failure less than a day old), or null
async function kept(id, version) {
  try {
    const d = await db();
    return await new Promise((ok) => {
      const q = d.transaction(STORE).objectStore(STORE).get(id);
      q.onsuccess = () => {
        const k = q.result;
        ok(k && k.version === version && (k.blob || Date.now() - k.at < RETRY) ? { blob: k.blob } : null);
      };
      q.onerror = () => ok(null);
    });
  } catch { return null; }
}

async function keep(id, version, blob) {
  try { (await db()).transaction(STORE, "readwrite").objectStore(STORE).put({ version, blob, at: Date.now() }, id); } catch { /* drawn again next time */ }
}

async function draw(doc) {
  const m = await pdfjs();
  const task = m.getDocument({
    url: apiService.pdfFileOf(doc), rangeChunkSize: 65536, disableAutoFetch: true, disableStream: true,
    isEvalSupported: false, enableXfa: false,
  });
  const timer = setTimeout(() => task.destroy(), TIME);
  try {
    const page = await (await task.promise).getPage(1);
    const viewport = page.getViewport({ scale: WIDTH / page.getViewport({ scale: 1 }).width });
    const canvas = document.createElement("canvas");
    canvas.width = Math.ceil(viewport.width);
    canvas.height = Math.ceil(viewport.height);
    const ctx = canvas.getContext("2d");
    ctx.fillStyle = "#fff";
    ctx.fillRect(0, 0, canvas.width, canvas.height);
    await page.render({ canvas, canvasContext: ctx, viewport }).promise;
    return await new Promise((ok) => canvas.toBlob(ok, "image/png"));
  } finally {
    clearTimeout(timer);
    task.destroy();
  }
}

const loaders = new Map();

// For a row's picture: a loader the row calls once it is near the view, giving a picture's address or null; the same
// loader for the same document and version, so the row does not start again. Undefined for a row that is no PDF.
export function pdfPicture(doc) {
  if (doc.isFolder || doc.type !== "pdf" || !(doc.size > 0) || doc.size > MAX_BYTES) return undefined;
  const version = doc.lastModified || "";
  const key = `${doc.id}@${version}`;
  if (!loaders.has(key)) {
    let result;
    const load = () => (result ||= (async () => {
      const had = await kept(doc.id, version);
      let blob = had && had.blob;
      if (!had) {
        await turn();
        try { blob = await draw(doc).catch(() => null); } finally { done(); }
        keep(doc.id, version, blob || null);
      }
      return blob ? URL.createObjectURL(blob) : null;
    })().catch(() => null));
    load.key = key;
    loaders.set(key, load);
  }
  return loaders.get(key);
}

// At sign-out and sign-in: the pictures of one account do not stay for the next.
export function forgetPdfPictures() {
  loaders.clear();
  const close = opened;
  opened = undefined;
  Promise.resolve(close && close.then((d) => d.close(), () => {})).finally(() => {
    try { window.indexedDB?.deleteDatabase(DB); } catch { /* nothing kept */ }
  });
}
