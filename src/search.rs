//! Searching the text in notebooks: typed text always, handwriting when it is turned on.
//!
//! After a tablet syncs, the pages that changed are read again: their typed text is taken from the page, and, when
//! MyScript keys are set, their ink is sent to MyScript's handwriting recognition (the same service "Convert to text"
//! on the tablet uses) and the text it reads is kept. Each page is recognised once per change. MyScript counts every
//! page against the account's allowance (2,000 a month free), so search uses at most `RM_HANDWRITING_SEARCH_PAGES`
//! pages a month (default 1,000, leaving the rest to the tablet's own conversions; 0 turns it off), and at most 100
//! an hour, so a large library is read over days instead of using the month up at once. The count is kept in the
//! database. The text lives there too, next to the documents it came from.
//!
//! The tablet's own search (its "Handwriting" filter) is served from the same text: MyScript also gives the place
//! of every word, so each word is matched to the strokes it was written with, as the tablet needs to find a page and
//! mark the word on it. The protocol is described in ddvk/rmfakecloud issue 518.

use crate::config::Config;
use crate::db::Db;
use rmapi::export::Archive;
use crate::storage::Storage;
use anyhow::{anyhow, Result};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Recognition is asked for pages written in this language unless `RM_HWR_LANG_OVERRIDE` names another.
const DEFAULT_LANG: &str = "en_US";
/// The page's units in an inch, as the rmapi library places ink on paper.
fn units_per_inch() -> f64 {
    (rmapi::ink::UNITS_PER_POINT * 72.0).round()
}
/// How long after the last change of an account its documents are read again.
const SETTLE: Duration = Duration::from_secs(20);

/// Pages sent to MyScript for search per month at most: `RM_HANDWRITING_SEARCH_PAGES`, default 1,000.
fn monthly_pages() -> usize {
    std::env::var("RM_HANDWRITING_SEARCH_PAGES").ok().and_then(|v| v.trim().parse().ok()).unwrap_or(1000)
}

/// Pages per hour at most, so a library is read over time.
const HOURLY_PAGES: usize = 100;

fn this_month() -> String {
    chrono::Utc::now().format("%Y-%m").to_string()
}

/// Handwriting is read when the server has MyScript keys and the monthly limit is not 0.
pub fn handwriting_enabled(cfg: &Config) -> bool {
    !cfg.hwr_application_key.is_empty() && !cfg.hwr_hmac.is_empty() && monthly_pages() > 0
}

/// The strokes sent for recognition: writing, of two points or more.
fn writing(page: &rmapi::lines::Page) -> Vec<&rmapi::lines::Line> {
    page.lines.iter().filter(|l| rmapi::export::is_writing(l.brush) && l.points.len() >= 2).collect()
}

/// The MyScript request for a page's ink: one group of strokes, in the tablet's units. The answer holds the text and
/// the box of every word.
pub fn recognition_request(page: &rmapi::lines::Page, lang: &str) -> Option<Value> {
    let mut strokes = Vec::new();
    let mut t = 0u64;
    for line in writing(page) {
        let xs: Vec<f64> = line.points.iter().map(|p| (p.x as f64 * 10.0).round() / 10.0).collect();
        let ys: Vec<f64> = line.points.iter().map(|p| (p.y as f64 * 10.0).round() / 10.0).collect();
        let ts: Vec<u64> = (0..line.points.len()).map(|i| t + i as u64 * 8).collect();
        t += line.points.len() as u64 * 8 + 120;
        strokes.push(json!({"x": xs, "y": ys, "t": ts, "pointerType": "PEN"}));
    }
    if strokes.is_empty() {
        return None;
    }
    let (w, h) = page.size.unwrap_or((1404.0, 1872.0));
    Some(json!({
        "configuration": {"lang": lang, "export": {"jiix": {"bounding-box": true, "strokes": false, "text": {"chars": false, "words": true}}}},
        "xDPI": units_per_inch(), "yDPI": units_per_inch(),
        "contentType": "Text",
        "width": w, "height": h.max(page_bottom(page)),
        "strokeGroups": [{"strokes": strokes}],
    }))
}

fn page_bottom(page: &rmapi::lines::Page) -> f32 {
    page.lines.iter().flat_map(|l| l.points.iter().map(|p| p.y)).fold(0.0, f32::max)
}

/// The text MyScript read, from its JIIX answer.
pub fn recognised_text(jiix: &[u8]) -> Result<String> {
    let v: Value = serde_json::from_slice(jiix)?;
    Ok(v["label"].as_str().unwrap_or("").trim().to_string())
}

/// A box in JIIX: x, y, width, height.
fn jiix_box(v: &Value) -> Option<(f32, f32, f32, f32)> {
    Some((v["x"].as_f64()? as f32, v["y"].as_f64()? as f32, v["width"].as_f64()? as f32, v["height"].as_f64()? as f32))
}

/// Stroke ids as the tablet's search writes them: runs of consecutive counters of one author, `author:counter;count`.
fn stroke_ranges(ids: &[(u8, u64)]) -> Vec<String> {
    let mut ids = ids.to_vec();
    ids.sort();
    ids.dedup();
    let mut out: Vec<(u8, u64, u64)> = Vec::new();
    for (a, c) in ids {
        match out.last_mut() {
            Some((la, lc, n)) if *la == a && *lc + *n == c => *n += 1,
            _ => out.push((a, c, 1)),
        }
    }
    out.into_iter().map(|(a, c, n)| format!("{a}:{c};{n}")).collect()
}

/// The handwriting of a page as the tablet's search takes it, from MyScript's answer: the words, and for each the
/// strokes it was written with. MyScript gives a box per word in millimetres of its own; the box of all the text
/// maps them onto the strokes sent. A stroke belongs to the word whose box holds most of its points. Words are cut
/// where the tablet cuts them (spaces and hyphens), each part keeping the strokes of its word. None when the page's
/// strokes have no ids (pages of software 2.x) or no word is matched.
pub fn tablet_words(jiix: &[u8], page: &rmapi::lines::Page) -> Result<Option<Value>> {
    let v: Value = serde_json::from_slice(jiix)?;
    let lines = writing(page);
    if lines.is_empty() || lines.iter().any(|l| l.id.is_none()) {
        return Ok(None);
    }
    let pts = || lines.iter().flat_map(|l| l.points.iter());
    let (x0, x1) = pts().fold((f32::MAX, f32::MIN), |(a, b), p| (a.min(p.x), b.max(p.x)));
    let (y0, y1) = pts().fold((f32::MAX, f32::MIN), |(a, b), p| (a.min(p.y), b.max(p.y)));
    // from MyScript's millimetres to page units: by the box of all the text, else by the resolution sent
    let per_mm = (units_per_inch() / 25.4) as f32;
    let (bx, by, sx, sy, ox, oy) = match jiix_box(&v["bounding-box"]) {
        Some((bx, by, bw, bh)) if bw > 0.5 && bh > 0.5 && x1 > x0 && y1 > y0 => (bx, by, (x1 - x0) / bw, (y1 - y0) / bh, x0, y0),
        _ => (0.0, 0.0, per_mm, per_mm, 0.0, 0.0),
    };
    let words: Vec<(String, (f32, f32, f32, f32))> = v["words"]
        .as_array()
        .map(|w| w.as_slice())
        .unwrap_or(&[])
        .iter()
        .filter_map(|w| {
            let label = w["label"].as_str()?.trim();
            let (x, y, wd, ht) = jiix_box(&w["bounding-box"])?;
            (!label.is_empty()).then(|| (label.to_string(), (ox + (x - bx) * sx, oy + (y - by) * sy, wd * sx, ht * sy)))
        })
        .collect();
    let mut owned: Vec<Vec<(u8, u64)>> = vec![Vec::new(); words.len()];
    const PAD: f32 = 6.0;
    for l in &lines {
        let inside = |(x, y, w, h): (f32, f32, f32, f32)| l.points.iter().filter(|p| p.x >= x - PAD && p.x <= x + w + PAD && p.y >= y - PAD && p.y <= y + h + PAD).count();
        if let Some((best, n)) = words.iter().map(|(_, b)| inside(*b)).enumerate().max_by_key(|(_, n)| *n) {
            if n > 0 {
                owned[best].push(l.id.unwrap());
            }
        }
    }
    let (mut content, mut strokes) = (Vec::new(), Vec::new());
    for ((label, _), ids) in words.iter().zip(&owned) {
        if ids.is_empty() {
            continue;
        }
        let ranges = stroke_ranges(ids);
        for part in label.split(|c: char| c == '-' || c.is_whitespace()).filter(|p| !p.is_empty()) {
            content.push(part.to_string());
            strokes.push(ranges.clone());
        }
    }
    if content.is_empty() {
        return Ok(None);
    }
    Ok(Some(json!({"content": content.join(" "), "mainStrokes": {"resolution": "word", "strokes": strokes}})))
}

/// The authors of a page as the tablet's search takes them: number -> uuid.
fn author_map(page: &rmapi::lines::Page) -> String {
    let m: serde_json::Map<String, Value> = page.authors.iter().map(|(n, u)| (n.to_string(), Value::String(u.clone()))).collect();
    Value::Object(m).to_string()
}

/// The typed text of a page as the tablet's search takes it: a list of entries, each with the text in `content`
/// (the tablet reads the first; it finds the words in it itself). Read off the messages of the notes app of
/// software 3.29.1: "digital entry missing 'content'", "retrieved several digital documents - only handle first one".
pub fn tablet_digital(typed: &str) -> Option<Value> {
    (!typed.trim().is_empty()).then(|| json!([{"content": typed}]))
}

/// What the tablet's search gets for a page: its handwriting with the strokes of each word, and its typed text.
pub fn tablet_page(words: Option<&str>, digital: Option<&str>, authors: &str) -> Value {
    let mut out = json!({"type": "DocumentType", "authorMap": serde_json::from_str::<Value>(authors).unwrap_or_else(|_| json!({}))});
    if let Some(w) = words.filter(|w| !w.is_empty()).and_then(|w| serde_json::from_str::<Value>(w).ok()) {
        out["handwritten"] = w;
    }
    if let Some(d) = digital.and_then(|d| serde_json::from_str::<Value>(d).ok()).filter(|d| d.is_array()) {
        out["digital"] = d;
    }
    out
}

/// Typed text of a page, in reading order.
fn typed_text(page: &rmapi::lines::Page) -> String {
    let mut out = String::new();
    let mut last_y = f32::MIN;
    for run in &page.text {
        if !out.is_empty() {
            out.push(if (run.y - last_y).abs() > 1.0 { '\n' } else { ' ' });
        }
        out.push_str(run.text.trim());
        last_y = run.y;
    }
    out
}

/// Pages of one document: (page id, blob hash of its .rm file, the file).
fn pages_of(st: &Storage, uid: &str, doc: &crate::storage::tree::HashDoc) -> Result<Vec<(String, String, Vec<u8>)>> {
    let blobs = st.blobs(uid);
    let mut a = Archive::default();
    let mut hashes = HashMap::new();
    for f in &doc.files {
        let n = &f.entry_name;
        if n.ends_with(".content") {
            a.add_file(n, blobs.read(&f.hash)?);
        } else if let Some(stem) = n.strip_suffix(".rm") {
            let id = stem.rsplit('/').next().unwrap_or(stem).to_string();
            hashes.insert(id, f.hash.clone());
            a.add_file(n, blobs.read(&f.hash)?);
        }
    }
    let mut order: Vec<String> = a.pages.iter().map(|(id, _)| id.clone()).collect();
    if order.is_empty() {
        order = hashes.keys().cloned().collect();
        order.sort();
    }
    Ok(order.into_iter().filter_map(|id| Some((id.clone(), hashes.get(&id)?.clone(), a.rm.remove(&id)?))).collect())
}

/// The start of the mark of a document whose pages are being read.
const TRIED: &str = "tried ";
/// The largest page that is read for search.
const MAX_PAGE_BYTES: usize = 64 * 1024 * 1024;
/// How long one page may take to read.
const PAGE_TIME: Duration = Duration::from_secs(30);

/// Reads a page on a blocking thread, within [`MAX_PAGE_BYTES`] and [`PAGE_TIME`].
async fn parse_bounded(data: Vec<u8>) -> Option<rmapi::lines::Page> {
    if data.len() > MAX_PAGE_BYTES {
        return None;
    }
    let read = tokio::task::spawn_blocking(move || crate::pages::parse_page(&data).ok());
    tokio::time::timeout(PAGE_TIME, read).await.ok()?.ok()?
}

/// Reads the account's documents again where they changed. Returns how many pages were sent for recognition.
pub async fn index_user(st: &Storage, db: &Db, cfg: &Config, uid: &str, budget: &mut usize) -> Result<usize> {
    // reading the library and the pages, and the database: off the async workers
    let tree = crate::sync::off_worker(|| st.cached_tree(uid))?;
    let handwriting = handwriting_enabled(cfg);
    let lang = if cfg.hwr_lang_override.is_empty() { DEFAULT_LANG.to_string() } else { cfg.hwr_lang_override.clone() };
    let mut live = HashSet::new();
    let mut sent = 0;
    for doc in &tree.docs {
        if doc.meta.collection_type != "DocumentType" || doc.meta.parent == "trash" {
            continue;
        }
        let id = doc.entry.entry_name.clone();
        live.insert(id.clone());
        // the document's hash changes with any of its files; with handwriting on, it is only done when every page is
        // (hw2: read again once for the words of the tablet's search; 4: for its typed text)
        let done_mark = format!("{}{}", doc.entry.hash, if handwriting { "+hw4" } else { "" });
        let before = db.doc_indexed(uid, &id)?;
        if before.as_deref() == Some(done_mark.as_str()) {
            continue;
        }
        // marked before its pages are read: a page that stopped the server is not read again at the next start,
        // only once the document changes
        let tried_mark = format!("{TRIED}{done_mark}");
        if before.as_deref() == Some(tried_mark.as_str()) {
            continue;
        }
        db.set_doc_indexed(uid, &id, &tried_mark)?;
        let pages = crate::sync::off_worker(|| pages_of(st, uid, doc))?;
        let known = db.page_hashes(uid, &id)?;
        let mut complete = true;
        let mut keep = HashSet::new();
        for (n, (page_id, hash, data)) in pages.into_iter().enumerate() {
            keep.insert(page_id.clone());
            let Some(page) = parse_bounded(data).await else {
                tracing::warn!("search: page {} of {:?} can not be read", n + 1, doc.meta.document_name);
                continue;
            };
            let (page_id, hash) = (&page_id, &hash);
            let typed = typed_text(&page);
            let has_ink = page.lines.iter().any(|l| rmapi::export::is_writing(l.brush));
            let (old_hash, old_hw, old_words) = known.get(page_id).cloned().unwrap_or_default();
            let same = old_hash == *hash;
            let mut written = if same { old_hw } else { None };
            // "" once read: nothing for the tablet (no word matched, or a page of software 2.x)
            let mut words = if same { old_words } else { None };
            let has_ids = page.lines.iter().any(|l| l.id.is_some());
            if handwriting && has_ink && (written.is_none() || (has_ids && words.is_none())) {
                if *budget == 0 {
                    complete = false;
                } else if let Some(req) = recognition_request(&page, &lang) {
                    *budget -= 1;
                    sent += 1;
                    let read = crate::hwr::send_request(cfg, &serde_json::to_vec(&req)?).await.and_then(|r| Ok((recognised_text(&r)?, tablet_words(&r, &page)?)));
                    match read {
                        Ok((text, for_tablet)) => {
                            written = Some(text);
                            words = Some(for_tablet.map(|w| w.to_string()).unwrap_or_default());
                        }
                        Err(e) => {
                            tracing::warn!("handwriting search: page {} of {:?}: {e}", n + 1, doc.meta.document_name);
                            complete = false;
                        }
                    }
                }
            }
            let digital = tablet_digital(&typed).map(|d| d.to_string());
            db.put_page_text(uid, &id, page_id, n as i64 + 1, hash, &typed, written.as_deref(), words.as_deref(), digital.as_deref(), &author_map(&page))?;
        }
        db.drop_pages_except(uid, &id, &keep)?;
        if complete {
            db.set_doc_indexed(uid, &id, &done_mark)?;
        } else {
            // not finished, but nothing stopped the server: read again on the next pass
            db.set_doc_indexed(uid, &id, before.as_deref().unwrap_or(""))?;
        }
    }
    db.drop_docs_except(uid, &live)?;
    Ok(sent)
}

/// Keeps the text of every account up to date: after each sync, and once at start.
pub fn start(st: Arc<Storage>, db: Arc<Db>, cfg: Arc<Config>, events: &crate::events::Events, hub: Arc<crate::hub::Hub>) {
    let mut rx = events.subscribe();
    if handwriting_enabled(&cfg) {
        tracing::info!("handwriting search is on: up to {} pages a month ({} an hour) are sent to MyScript", monthly_pages(), HOURLY_PAGES);
    }
    tokio::spawn(async move {
        let mut due: HashMap<String, Instant> = HashMap::new();
        // every account once at start
        for u in st.get_users().unwrap_or_default() {
            due.insert(u.id, Instant::now());
        }
        let mut hourly = HOURLY_PAGES;
        let mut hour = Instant::now();
        let mut tick = tokio::time::interval(Duration::from_secs(2));
        loop {
            tokio::select! {
                ev = rx.recv() => match ev {
                    // a tablet sends a sync in several steps; a change in the web ui is whole at once
                    Ok(ev) if ev.kind == crate::events::SYNC => {
                        due.insert(ev.uid.clone(), Instant::now() + SETTLE);
                    }
                    Ok(ev) if matches!(ev.kind.as_str(), "doc.uploaded" | "doc.restored" | "doc.archive_trashed" | "doc.received" | "doc.deleted" | "doc.changed") => {
                        // sooner than a sync that is still settling
                        let at = due.entry(ev.uid.clone()).or_insert_with(Instant::now);
                        *at = (*at).min(Instant::now());
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => return,
                    _ => {}
                },
                _ = tick.tick() => {
                    if hour.elapsed() >= Duration::from_secs(3600) {
                        hourly = HOURLY_PAGES;
                        hour = Instant::now();
                        // what the budget left over is due again
                        for u in st.get_users().unwrap_or_default() {
                            due.entry(u.id).or_insert_with(Instant::now);
                        }
                    }
                    let ready: Vec<String> = due.iter().filter(|(_, at)| **at <= Instant::now()).map(|(u, _)| u.clone()).collect();
                    for uid in ready {
                        due.remove(&uid);
                        let month = this_month();
                        let left = monthly_pages().saturating_sub(db.recognition_used(&month).unwrap_or(0).max(0) as usize);
                        let mut budget = hourly.min(left);
                        let before = budget;
                        let generation = db.search_generation(&uid).unwrap_or(0);
                        match crate::supervise::pass("search", index_user(&st, &db, &cfg, &uid, &mut budget)).await {
                            Some(Err(e)) => tracing::warn!("search index of {uid}: {e}"),
                            Some(Ok(_)) => {}
                            // read again at the next start, or at the account's next sync
                            None => {}
                        }
                        let now = db.search_generation(&uid).unwrap_or(0);
                        if handwriting_enabled(&cfg) && now > generation {
                            tracing::info!("search index of {uid}: {} pages changed, telling the reMarkable (generation {now})", now - generation);
                            hub.notify_search_index(&uid);
                        }
                        let sent = before - budget;
                        hourly -= sent;
                        if sent > 0 {
                            let _ = db.add_recognition_use(&month, sent as i64);
                            if left == sent {
                                tracing::info!("handwriting search: this month's {} pages are used; the rest is read next month", monthly_pages());
                            }
                        }
                    }
                }
            }
        }
    });
}

/// A document whose pages hold `query`, with the pages and a piece of text around each match.
pub fn search(db: &Db, uid: &str, query: &str) -> Result<Vec<Value>> {
    let q = query.trim().to_lowercase();
    if q.chars().count() < 2 {
        return Err(anyhow!("search for at least two letters"));
    }
    let mut docs: Vec<(String, Vec<Value>)> = Vec::new();
    for (doc, page, typed, written) in db.find_text(uid, &q)? {
        let hit = |text: &str, from: &str| -> Option<Value> {
            let lower = text.to_lowercase();
            let at = lower.find(&q)?;
            Some(json!({"page": page, "from": from, "snippet": snippet(text, &lower, at, q.len())}))
        };
        let Some(found) = hit(&typed, "typed").or_else(|| hit(written.as_deref().unwrap_or(""), "handwriting")) else { continue };
        match docs.iter_mut().find(|(d, _)| *d == doc) {
            Some((_, pages)) => pages.push(found),
            None => docs.push((doc, vec![found])),
        }
    }
    Ok(docs.into_iter().map(|(id, pages)| json!({"id": id, "pages": pages})).collect())
}

/// About 40 letters either side of a match, cut at letters (not inside one).
fn snippet(text: &str, lower: &str, at: usize, len: usize) -> String {
    // byte offsets of the lower-cased text map to the original where lower-casing keeps lengths; otherwise the start
    let (start, end) = if lower.len() == text.len() { (at, at + len) } else { (0, 0) };
    let from = text[..start].char_indices().rev().nth(39).map(|(i, _)| i).unwrap_or(0);
    let to = text[end..].char_indices().nth(40).map(|(i, _)| end + i).unwrap_or(text.len());
    let mut s = text[from..to].replace('\n', " ");
    if from > 0 {
        s.insert(0, '…');
    }
    if to < text.len() {
        s.push('…');
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use rmapi::lines::{Line, Page, Point};

    /// A document whose pages were being read when the server stopped is not read again at the next start, only
    /// once it changes; a page too large is not read.
    #[tokio::test]
    async fn a_document_that_stopped_the_server_is_not_read_again() {
        use rmapi::sync::Doc;
        let (dir, st) = crate::storage::testutil::storage();
        let db = Db::open(&dir.path().join("search.db")).unwrap();
        let cfg = Config::for_tests();
        let meta = br#"{"visibleName":"B","type":"DocumentType","parent":"","lastModified":"1700000000000","createdTime":"1","new":false}"#.to_vec();
        let content = br#"{"formatVersion":2,"cPages":{"pages":[{"id":"p1"}]}}"#.to_vec();
        let page = |tail: &str| format!("reMarkable .lines file, version=6          {tail}").into_bytes();
        st.commit("u", None, |t, r| {
            t.insert(Doc::from_files(r, "b", vec![("b.metadata".into(), meta.clone()), ("b.content".into(), content.clone()), ("b/p1.rm".into(), page("one"))])?)
        })
        .unwrap();
        let mut budget = 0;
        index_user(&st, &db, &cfg, "u", &mut budget).await.unwrap();
        let done = db.doc_indexed("u", "b").unwrap().unwrap();
        assert!(!done.starts_with(TRIED), "read to the end: {done}");

        // as the server leaves it when a page stops it
        db.set_doc_indexed("u", "b", &format!("{TRIED}{done}")).unwrap();
        index_user(&st, &db, &cfg, "u", &mut budget).await.unwrap();
        assert_eq!(db.doc_indexed("u", "b").unwrap().unwrap(), format!("{TRIED}{done}"), "not read again");

        // a change is read
        st.commit("u", None, |t, r| t.patch(r, "b", &[("b/p1.rm".into(), page("two"))], &[])).unwrap();
        index_user(&st, &db, &cfg, "u", &mut budget).await.unwrap();
        let again = db.doc_indexed("u", "b").unwrap().unwrap();
        assert!(again != done && !again.starts_with(TRIED), "{again}");

        assert!(parse_bounded(vec![0; MAX_PAGE_BYTES + 1]).await.is_none());
    }

    fn stroke(brush: i32, pts: &[(f32, f32)]) -> Line {
        Line { brush, color: 0, rgb: None, alpha: None, id: None, scale: 1.0, points: pts.iter().map(|&(x, y)| Point { x, y, ..Default::default() }).collect() }
    }

    #[test]
    fn a_request_holds_the_writing_only() {
        let page = Page { size: Some((954.0, 1696.0)), lines: vec![stroke(15, &[(10.0, 20.0), (11.0, 22.5)]), stroke(18, &[(0.0, 0.0), (5.0, 5.0)]), stroke(6, &[(1.0, 1.0), (2.0, 2.0)])], ..Default::default() };
        let r = recognition_request(&page, "es_ES").unwrap();
        assert_eq!(r["contentType"], "Text");
        assert_eq!(r["configuration"]["lang"], "es_ES");
        let strokes = r["strokeGroups"][0]["strokes"].as_array().unwrap();
        assert_eq!(strokes.len(), 1, "highlighter and eraser are left out");
        assert_eq!(strokes[0]["x"], json!([10.0, 11.0]));
        assert_eq!(strokes[0]["y"], json!([20.0, 22.5]));
        assert_eq!(r["width"], 954.0);
        assert!(recognition_request(&Page::default(), "en_US").is_none());
        assert_eq!(recognised_text(br#"{"type":"Text","label":" Buy milk\nCall Ana "}"#).unwrap(), "Buy milk\nCall Ana");
    }

    #[test]
    fn found_text_is_grouped_by_document() {
        let db = Db::memory();
        db.put_page_text("u", "d1", "p1", 1, "h1", "Meeting notes", Some("buy milk and bread"), None, None, "{}").unwrap();
        db.put_page_text("u", "d1", "p2", 2, "h2", "", Some("milk again"), None, None, "{}").unwrap();
        db.put_page_text("u", "d2", "p1", 1, "h3", "Milk prices", None, None, None, "{}").unwrap();
        db.put_page_text("other", "d9", "p1", 1, "h4", "milk", None, None, None, "{}").unwrap();
        let found = search(&db, "u", "MILK").unwrap();
        assert_eq!(found.len(), 2, "{found:?}");
        let d1 = found.iter().find(|d| d["id"] == "d1").unwrap();
        assert_eq!(d1["pages"].as_array().unwrap().len(), 2);
        assert_eq!(d1["pages"][0]["from"], "handwriting");
        assert_eq!(d1["pages"][0]["snippet"], "buy milk and bread");
        let d2 = found.iter().find(|d| d["id"] == "d2").unwrap();
        assert_eq!(d2["pages"][0]["from"], "typed");
        assert!(search(&db, "u", "x").is_err());
        assert!(search(&db, "u", "100%").unwrap().is_empty(), "wildcards are taken literally");
        // a page that changed is replaced, a page that went is forgotten, a document that went too
        db.drop_pages_except("u", "d1", &HashSet::from(["p1".to_string()])).unwrap();
        assert_eq!(db.page_hashes("u", "d1").unwrap().len(), 1);
        db.drop_docs_except("u", &HashSet::from(["d1".to_string()])).unwrap();
        assert!(search(&db, "u", "prices").unwrap().is_empty());
    }

    #[test]
    fn recognition_is_counted_per_month() {
        let db = Db::memory();
        assert_eq!(db.recognition_used("2026-12").unwrap(), 0);
        db.add_recognition_use("2026-12", 3).unwrap();
        db.add_recognition_use("2026-12", 4).unwrap();
        db.add_recognition_use("2027-01", 1).unwrap();
        assert_eq!((db.recognition_used("2026-12").unwrap(), db.recognition_used("2027-01").unwrap()), (7, 1));
    }

    #[test]
    fn stroke_ids_are_written_as_runs() {
        assert_eq!(stroke_ranges(&[(1, 12), (1, 10), (1, 11), (2, 5), (1, 20), (1, 11)]), ["1:10;3", "1:20;1", "2:5;1"]);
    }

    /// MyScript's word boxes are matched to the strokes they were written with, and words are cut like the tablet
    /// cuts them.
    #[test]
    fn words_get_the_strokes_they_were_written_with() {
        let line = |id: u64, pts: &[(f32, f32)]| Line { id: Some((1, id)), ..stroke(15, pts) };
        let page = Page {
            lines: vec![
                line(10, &[(100.0, 100.0), (140.0, 140.0)]),
                line(11, &[(150.0, 100.0), (190.0, 140.0)]),
                line(15, &[(300.0, 100.0), (400.0, 140.0)]),
                // a dot far from every word
                line(30, &[(100.0, 600.0), (101.0, 601.0)]),
            ],
            authors: vec![(1, "f33d7d92-15ac-579f-bdf2-004a26398e22".into())],
            ..Default::default()
        };
        // the text's box spans the strokes; the boxes in millimetres of MyScript's own (any scale)
        let jiix = br#"{"type":"Text","label":"hi well-known","bounding-box":{"x":10,"y":10,"width":30.1,"height":50.1},
            "words":[{"label":"hi","bounding-box":{"x":10,"y":10,"width":9,"height":4}},{"label":" "},
                     {"label":"well-known","bounding-box":{"x":30,"y":10,"width":10,"height":4}}]}"#;
        let w = tablet_words(jiix, &page).unwrap().unwrap();
        assert_eq!(w["content"], "hi well known");
        assert_eq!(w["mainStrokes"]["resolution"], "word");
        assert_eq!(w["mainStrokes"]["strokes"], json!([["1:10;2"], ["1:15;1"], ["1:15;1"]]));
        assert_eq!(author_map(&page), r#"{"1":"f33d7d92-15ac-579f-bdf2-004a26398e22"}"#);
        // strokes without ids (software 2.x) give nothing for the tablet
        let old = Page { lines: vec![stroke(15, &[(1.0, 1.0), (2.0, 2.0)])], ..Default::default() };
        assert!(tablet_words(jiix, &old).unwrap().is_none());
        // typed text is a list of entries with the text in "content", next to the handwriting
        let digital = tablet_digital("typed words").unwrap().to_string();
        assert_eq!(digital, r#"[{"content":"typed words"}]"#);
        assert!(tablet_digital(" \n").is_none());
        let p = tablet_page(Some(&w.to_string()), Some(&digital), &author_map(&page));
        assert_eq!((p["type"].as_str(), p["handwritten"]["content"].as_str(), p["digital"][0]["content"].as_str()), (Some("DocumentType"), Some("hi well known"), Some("typed words")));
        let p = tablet_page(Some(""), Some(&digital), "{}");
        assert!(p.get("handwritten").is_none() && p["digital"][0]["content"] == "typed words");
        // what an older server kept (one object) is not sent
        assert!(tablet_page(None, Some(r#"{"content":"x"}"#), "{}").get("digital").is_none());
    }

    /// A page gets a new generation when what the tablet sees of it changes, never a smaller one.
    #[test]
    fn pages_get_generations_when_they_change() {
        let db = Db::memory();
        let d = Some(r#"{"content":"one"}"#);
        db.put_page_text("u", "d", "p1", 1, "h", "one", None, None, d, "{}").unwrap();
        db.put_page_text("u", "d", "p2", 2, "h", "two", None, None, d, "{}").unwrap();
        assert_eq!(db.search_generation("u").unwrap(), 2);
        db.put_page_text("u", "d", "p1", 1, "h", "one", None, None, d, "{}").unwrap();
        assert_eq!(db.search_generation("u").unwrap(), 2, "the same text keeps its generation");
        assert_eq!(db.search_changes("u", 1, 10).unwrap(), [("d".to_string(), "p2".to_string(), 2)]);
        db.drop_pages_except("u", "d", &HashSet::new()).unwrap();
        db.put_page_text("u", "d", "p3", 1, "h", "", None, Some(""), None, "{}").unwrap();
        assert_eq!(db.search_generation("u").unwrap(), 3, "counting goes on after pages are gone");
        assert!(db.search_changes("u", 0, 10).unwrap().is_empty(), "a page with nothing to search is not sent");
        assert_eq!(db.search_generation("other").unwrap(), 0);
    }

    #[test]
    fn snippets_are_cut_around_the_match() {
        let text = format!("{}needle{}", "a".repeat(100), "b".repeat(100));
        let s = snippet(&text, &text.to_lowercase(), 100, 6);
        assert!(s.starts_with('…') && s.ends_with('…') && s.contains("needle") && s.chars().count() < 100, "{s}");
    }

    /// A page of ink through the whole path: the request MyScript gets, its answer, the text found.
    #[tokio::test]
    async fn handwriting_goes_to_myscript_and_back() {
        use axum::routing::post;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let host = format!("http://{}", listener.local_addr().unwrap());
        let app = axum::Router::new().route("/api/v4.0/iink/batch", post(|h: axum::http::HeaderMap, body: String| async move {
            assert!(h.contains_key("hmac") && h["applicationKey"] == "app");
            let v: Value = serde_json::from_str(&body).unwrap();
            assert_eq!(v["contentType"], "Text");
            r#"{"type":"Text","label":"shopping list"}"#
        }));
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let mut cfg = crate::config::Config::for_tests();
        cfg.hwr_application_key = "app".into();
        cfg.hwr_hmac = "hmac".into();
        cfg.hwr_host = host;
        let page = Page { lines: vec![stroke(15, &[(10.0, 20.0), (30.0, 40.0)])], ..Default::default() };
        let req = recognition_request(&page, "en_US").unwrap();
        let answer = crate::hwr::send_request(&cfg, &serde_json::to_vec(&req).unwrap()).await.unwrap();
        assert_eq!(recognised_text(&answer).unwrap(), "shopping list");
    }
}
