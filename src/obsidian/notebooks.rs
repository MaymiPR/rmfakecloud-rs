//! Notebooks into the vault, and page-note edits back onto the reMarkable (rmObsidian's flow 1 and write-back).
//!
//! A notebook becomes a folder: `reMarkable/<its folders>/<Name>/<Name>.md` (the notebook note: your own text above
//! "## Pages", the server's list of pages below), `<Name> Pages/Page 01.md` (one note per page: the page's image, then
//! its typed text) and `<Name> Images/Page 01-<hash>.svg`. Text typed into a page note goes back to the reMarkable
//! page; a new "Page 05.md" becomes a new page.

use super::account::{next_idx, page_order};
use super::engine::*;
use super::mdline::{defer_formatting, same_words};
use super::rmtext::{self, RmFile};
use super::state::*;
use anyhow::{anyhow, Result};
use regex::Regex;
use std::collections::{BTreeSet, HashMap};
use std::sync::LazyLock;

pub const PAGES_HEADING: &str = "## Pages";
const PAGE_BLOCK: &str = "page";
const LAYOUT: u32 = 4;
const VIEW: u32 = 4;

static IMAGE_LINE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^!\[\[.*/Page \d+-[0-9a-f]{8}\.svg\]\](\s*\^\w+)?\s*$").unwrap());
static BLANK_LINE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\*\(blank page\)\*(\s*\^\w+)?\s*$").unwrap());
static PAGE_NOTE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^Page (\d+)$").unwrap());
static FROZEN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)^---\n(.*?)\n---").unwrap());
static FROZEN_LINE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?m)^remarkable:\s*frozen\s*$").unwrap());

/// The text of a page note: without the page image and the blank-page marker.
pub fn note_text(body: &str) -> String {
    body.split('\n').filter(|l| !IMAGE_LINE.is_match(l) && !BLANK_LINE.is_match(l.trim())).collect::<Vec<_>>().join("\n").trim_matches('\n').to_string()
}

/// A page note: its image line (or the blank-page marker) and its text.
pub fn page_note_body(head: &str, text: &str) -> String {
    let blank = if text.trim().is_empty() { format!("*(blank page)* ^{PAGE_BLOCK}") } else { String::new() };
    let first = if head.is_empty() { blank } else { head.to_string() };
    [first, text.to_string()].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join("\n\n") + "\n"
}

/// Why a page could not be written: its text changed on the reMarkable (`current`: its text now, None when gone).
pub struct PageChanged {
    pub message: String,
    pub current: Option<String>,
}

pub enum PushError {
    Changed(PageChanged),
    Other(anyhow::Error),
}

impl From<anyhow::Error> for PushError {
    fn from(e: anyhow::Error) -> Self {
        PushError::Other(e)
    }
}

impl Engine {
    /// The notebook's own folder, clear of reMarkable folders and other notebooks of the same name.
    fn notebook_dir_for(&self, id: &str, name: &str, folder: &str, folders: &[String]) -> String {
        let base = folder.split('/').filter(|p| !p.is_empty()).map(safe_name).fold(IMPORT_DIR.to_string(), |a, p| join(&a, &p));
        let rm: BTreeSet<String> = folders.iter().map(|f| f.split('/').map(safe_name).fold(IMPORT_DIR.to_string(), |a, p| join(&a, &p))).collect();
        let taken: BTreeSet<String> = self.notes.notebooks.iter().filter(|(k, _)| k.as_str() != id).filter_map(|(_, v)| v.dir.clone()).collect();
        let name = safe_name(name);
        let mut path = join(&base, &name);
        let mut i = 2;
        // the requests folder is the plugin's: a reMarkable folder of that name never shares it
        while taken.contains(&path) || rm.contains(&path) || path == REQUESTS_DIR {
            path = join(&base, &format!("{name} ({i})"));
            i += 1;
        }
        path
    }

    /// Where the notebook lives now; moved when it was renamed or moved on the reMarkable.
    async fn resolve_notebook_dir(&mut self, id: &str, name: &str, folder: &str, folders: &[String]) -> Result<String> {
        let new = self.notebook_dir_for(id, name, folder, folders);
        if let Some(old) = self.notes.notebooks.get(id).and_then(|k| k.dir.clone()) {
            if old != new && self.is_dir(&old) && !self.is_dir(&new) {
                self.move_path(&old, &new).await?;
                let (ob, nb) = (base_of(&old).to_string(), base_of(&new).to_string());
                for (from, to) in [(format!("{new}/{ob}.md"), cover_of(&new)), (format!("{new}/{ob} Pages"), pages_dir(&new)), (format!("{new}/{ob} Images"), images_dir(&new))] {
                    if from != to && (self.exists(&from) || self.is_dir(&from)) && !self.exists(&to) {
                        self.move_path(&from, &to).await?;
                    }
                }
                let _ = nb;
                self.say(format!("Moved {old} -> {new} (renamed or moved on the reMarkable)"));
            }
        }
        Ok(new)
    }

    async fn cover_frozen(&self, cover: &str) -> bool {
        let Ok(text) = self.read_text(cover).await else { return false };
        FROZEN.captures(&text).is_some_and(|m| FROZEN_LINE.is_match(&m[1]))
    }

    /// Your notes stay above "## Pages"; the list of pages below it is the server's.
    async fn write_cover(&mut self, cover: &str, pdir: &str, names: &[String], whole: bool) -> Result<bool> {
        let part = if whole { String::new() } else { format!("#^{PAGE_BLOCK}") };
        let pages: Vec<String> = names
            .iter()
            .map(|p| {
                let n: u32 = p.split_whitespace().last().and_then(|x| x.parse().ok()).unwrap_or(0);
                format!("### [[{pdir}/{p}|Page {n}]]\n![[{pdir}/{p}{part}]]")
            })
            .collect();
        let block = format!("{PAGES_HEADING}\n\n{}\n", pages.join("\n\n"));
        let new = match self.read_text(cover).await {
            Ok(text) => {
                let head = match text.rfind(PAGES_HEADING) {
                    Some(i) => text[..i].to_string(),
                    None => format!("{}\n\n", text.trim_end_matches('\n')),
                };
                head + &block
            }
            Err(_) => block,
        };
        self.write(cover, new.as_bytes()).await
    }

    /// Brings one notebook into the vault. Returns what happened, in words.
    pub async fn import_notebook(&mut self, id: &str, name: &str, folder: &str, stamp: &str, folders: &[String]) -> Result<String> {
        // PDFs and ebooks belong to flow 2: their version is remembered, nothing is read
        if self.listing.by_id.get(id).is_some_and(|n| n.file_type != "notebook") {
            self.notes.notebooks.insert(id.to_string(), Notebook { stamp: Some(stamp.into()), kind: Some("other".into()), ..Default::default() });
            return Ok("skipped (not a notebook)".into());
        }
        let dir = self.resolve_notebook_dir(id, name, folder, folders).await?;
        let cover = cover_of(&dir);
        let pdir = pages_dir(&dir);
        let idir = images_dir(&dir);
        let images_on = self.settings.page_images;
        let previous = self.notes.notebooks.get(id).cloned().unwrap_or_default();
        let record = |files: Vec<String>, count: Option<usize>, pages| Notebook {
            stamp: Some(stamp.to_string()),
            dir: Some(dir.clone()),
            layout: Some(LAYOUT),
            view: Some(VIEW),
            images: Some(images_on),
            folder: Some(folder.to_string()),
            files,
            author: previous.author.clone(),
            count,
            pages,
            on: previous.on,
            name: previous.name.clone(),
            ..Default::default()
        };
        if self.cover_frozen(&cover).await {
            let mut nb = record(previous.files.clone(), previous.count, previous.pages.clone());
            nb.files = previous.files.clone();
            self.notes.notebooks.insert(id.to_string(), nb);
            return Ok("skipped (frozen)".into());
        }
        let files = self.acc.files(id)?;
        let content: serde_json::Value = files.get(&format!("{id}.content")).and_then(|c| serde_json::from_slice(c).ok()).unwrap_or(serde_json::json!({}));
        let ft = content.get("fileType").and_then(|f| f.as_str()).unwrap_or("");
        if !(ft.is_empty() || ft == "notebook") {
            self.notes.notebooks.insert(id.to_string(), Notebook { stamp: Some(stamp.into()), kind: Some("other".into()), ..Default::default() });
            return Ok("skipped (not a notebook)".into());
        }
        let paper = {
            let side = |k: &str| content.get(k).and_then(|v| v.as_f64()).filter(|v| *v >= 200.0);
            match (side("customZoomPageWidth"), side("customZoomPageHeight")) {
                (Some(w), Some(h)) => Some(rmapi::export::Paper::of(w, h)),
                _ => None,
            }
        };
        struct Pg {
            name: String,
            body: Option<String>,
            svg: Option<String>,
            id: String,
            text: String,
        }
        let mut pages: Vec<Pg> = Vec::new();
        let mut raws: HashMap<String, Vec<u8>> = HashMap::new();
        let mut heads: HashMap<String, String> = HashMap::new();
        for (n, (pid, template)) in page_order(&content).into_iter().enumerate() {
            let pname = format!("Page {:02}", n + 1);
            let raw = files.get(&format!("{id}/{pid}.rm"));
            let (mut text, mut image, mut svg_name) = (String::new(), String::new(), None);
            if let Some(raw) = raw {
                let read = super::engine::heavy(|| rmtext::page_text(raw).and_then(|(t, ink)| super::svg::page_svg(Some(raw), &template, paper).map(|(svg, _)| (t, ink, svg))));
                match read {
                    Err(e) => {
                        self.say(format!("{name} page {}: could not be read ({e}); kept as it was", n + 1));
                        pages.push(Pg { name: pname, body: None, svg: None, id: pid, text: String::new() });
                        continue;
                    }
                    Ok((t, ink, svg)) => {
                        text = t;
                        // with page images off, only pages with handwriting get one: their image is all there is
                        if ink || (!text.trim().is_empty() && images_on) {
                            let digest = &sha1_hex(svg.as_bytes())[..8];
                            let sname = format!("{pname}-{digest}.svg");
                            self.write(&format!("{idir}/{sname}"), svg.as_bytes()).await?;
                            image = format!("![[{idir}/{sname}]] ^{PAGE_BLOCK}");
                            svg_name = Some(sname);
                        }
                    }
                }
                raws.insert(pid.clone(), raw.clone());
                heads.insert(pid.clone(), image.clone());
            }
            let body = page_note_body(&image, &text);
            pages.push(Pg { name: pname, body: Some(body), svg: svg_name, id: pid, text });
        }

        let mut changed = 0;
        let mut kept: std::collections::BTreeMap<String, PageState> = std::collections::BTreeMap::new();
        let author = previous.author.clone().unwrap_or_default();
        for pg in &pages {
            let path = format!("{pdir}/{}.md", pg.name);
            let Some(body) = &pg.body else {
                if !self.exists(&path) {
                    self.write(&path, format!("*(this page could not be read; see the server's log)* ^{PAGE_BLOCK}\n").as_bytes()).await?;
                }
                continue;
            };
            let data = body.as_bytes();
            let old = previous.pages.get(&pg.id).cloned().unwrap_or_default();
            if let Some(hold) = &old.hold {
                if self.exists(hold) && self.exists(&path) {
                    kept.insert(pg.id.clone(), old.clone());
                    continue;
                }
            }
            let current = if self.exists(&path) { self.read(&path).await.ok() } else { None };
            let mine = current.as_ref().is_some_and(|c| !old.written.is_empty() && sha1_hex(c) != old.written);
            let clocked = old.clock_from.is_some() && old.clock_to.is_some() && old.before.is_some();
            if clocked && !mine && current.is_some() && raws.contains_key(&pg.id) && !same_words(&pg.text, &old.text) && self.settings.conflicts == "ask" {
                // the reMarkable merges by itself: text it wrote without having seen ours carries id counters no
                // higher than ours. With "always ask" the two sides are taken apart again and shown.
                let raw = &raws[&pg.id];
                let (from, to) = (old.clock_from.unwrap(), old.clock_to.unwrap());
                let newer = rmtext::apart_ids(raw, &author, from, None).unwrap_or_default();
                let made: Vec<u64> = newer.iter().copied().filter(|c| *c <= to).collect();
                self.say(format!(
                    "{}: the reMarkable's page after Obsidian's edits: its new text has counters {}; the page stood at {from} before Obsidian's edits and at {to} after; {} of {} written apart",
                    pg.name,
                    if newer.is_empty() { "none".to_string() } else { format!("{} to {}", newer[0], newer[newer.len() - 1]) },
                    made.len(),
                    newer.len()
                ));
                let remarkable_only = if made.is_empty() {
                    None
                } else {
                    let theirs = rmtext::without_ours(raw, &author, from, false).ok();
                    let rest = rmtext::without_ours(raw, &author, from, true).ok();
                    match (theirs, rest) {
                        (Some(t), Some(r)) => Some(super::merge::merge3(&r, old.before.as_deref().unwrap_or(""), &t, true).unwrap_or(t)),
                        _ => None,
                    }
                };
                if let Some(own) = remarkable_only.filter(|o| !same_words(o, &pg.text)) {
                    let copy = self.save_obsidian_copy(&path).await?;
                    let own_body = page_note_body(heads.get(&pg.id).map(|s| s.as_str()).unwrap_or(""), &own);
                    self.write(&path, own_body.as_bytes()).await?;
                    changed += 1;
                    kept.insert(pg.id.clone(), PageState { name: pg.name.clone(), text: pg.text.clone(), written: sha1_hex(own_body.as_bytes()), hold: Some(copy.clone()), ..Default::default() });
                    self.say(format!("{}: edited on the reMarkable and in Obsidian while the two were apart; the reMarkable's own edits are in the note, your Obsidian version is saved as {}", pg.name, base_of(&copy)));
                    continue;
                }
            }
            if mine {
                // edited since the server wrote it: kept; the write-back sends it, then the copy here is updated
                self.say(format!("{}: kept your edit (it will be sent to the reMarkable)", pg.name));
                kept.insert(pg.id.clone(), old);
                continue;
            }
            if self.write(&path, data).await? {
                changed += 1;
            }
            let mut st = PageState { name: pg.name.clone(), text: pg.text.clone(), written: sha1_hex(data), format_after: old.format_after, ..Default::default() };
            if clocked && same_words(&pg.text, &old.text) {
                st.before = old.before;
                st.clock_from = old.clock_from;
                st.clock_to = old.clock_to;
            }
            kept.insert(pg.id.clone(), st);
        }

        // only what the server made and no longer needs goes; old images stay a while for devices still showing them
        let names: Vec<String> = pages.iter().map(|p| p.name.clone()).collect();
        let mut current: BTreeSet<String> = pages.iter().filter_map(|p| p.svg.clone()).collect();
        for p in pages.iter().filter(|p| p.body.is_none()) {
            for f in self.under(&idir) {
                if base_of(&f).starts_with(&format!("{}-", p.name)) {
                    current.insert(base_of(&f).to_string());
                }
            }
        }
        for f in self.under(&idir) {
            let b = base_of(&f).to_string();
            if b.starts_with("Page ") && b.ends_with(".svg") && !current.contains(&b) && self.age(&f) > OLD_IMAGE_GRACE {
                self.delete(&f).await?;
            }
        }
        for f in self.under(&pdir) {
            if parent_of(&f) != pdir {
                continue;
            }
            let stem = stem_of(&f).to_string();
            if f.ends_with(".md") && PAGE_NOTE.is_match(&stem) && !names.contains(&stem) {
                self.delete(&f).await?;
            }
        }
        let cover_changed = self.write_cover(&cover, &pdir, &names, !images_on).await?;
        let mut tracked: Vec<String> = names.iter().map(|p| format!("{pdir}/{p}.md")).collect();
        tracked.extend(current.iter().map(|c| format!("{idir}/{c}")).filter(|p| self.exists(p)));
        tracked.push(cover.clone());
        let pages_state = kept.into_iter().filter(|(_, v)| !v.name.is_empty()).collect();
        let nb = record(tracked, Some(pages.len()), pages_state);
        self.notes.notebooks.insert(id.to_string(), nb);
        Ok(format!("{}, {changed} page(s) changed", if cover_changed { "cover updated" } else { "cover unchanged" }))
    }

    // ---------------------------------------------------------------- write-back

    /// Sends one edited page to the reMarkable. Returns a summary (None when nothing had to change). With `force`
    /// (after a conflict was settled) the page is taken as it stands and `md` written over it, in formatting steps.
    pub async fn push_page(&mut self, doc: &str, page: &str, base_text: &str, md: &str, author: &str, force: bool) -> Result<(Option<String>, u64, u64, String, String), PushError> {
        let files = self.acc.files(doc)?;
        let author_id = uuid::Uuid::parse_str(author).map_err(|e| anyhow!("{e}"))?;
        let (mut file, base_text) = match files.get(&format!("{doc}/{page}.rm")) {
            Some(raw) => {
                let current = rmtext::page_text(raw)?.0;
                if !force && current != base_text {
                    return Err(PushError::Changed(PageChanged { message: "the page's text changed on the reMarkable".into(), current: Some(current) }));
                }
                (RmFile::parse(raw)?, if force { current } else { base_text.to_string() })
            }
            None => {
                // a blank page has no file until something is on it: it must still be in the notebook
                let content: serde_json::Value = files.get(&format!("{doc}.content")).and_then(|c| serde_json::from_slice(c).ok()).unwrap_or_default();
                if !page_order(&content).iter().any(|(p, _)| p == page) {
                    return Err(PushError::Changed(PageChanged { message: "the page is gone on the reMarkable".into(), current: None }));
                }
                if !force && !base_text.is_empty() {
                    return Err(PushError::Changed(PageChanged { message: "the page's text changed on the reMarkable".into(), current: Some(String::new()) }));
                }
                (rmtext::blank_page(&author_id), String::new())
            }
        };
        let md = if force { defer_formatting(md, &base_text) } else { md.to_string() };
        let clock_was = file.clock();
        let summary = rmtext::apply_text(&mut file, &md, &author_id)?;
        let clock_now = file.clock();
        if summary.is_some() {
            self.acc.put_files(doc, &[(format!("{doc}/{page}.rm"), file.to_bytes())])?;
        }
        Ok((summary, clock_was, clock_now, base_text, md))
    }

    /// Adds pages at the end of a notebook, one per text. Returns the new page ids.
    async fn add_pages(&mut self, doc: &str, texts: &[String], author: &str) -> Result<Vec<String>> {
        let files = self.acc.files(doc)?;
        let cname = format!("{doc}.content");
        let mut content: serde_json::Value = serde_json::from_slice(files.get(&cname).ok_or_else(|| anyhow!("the notebook has no description file"))?)?;
        let author_id = uuid::Uuid::parse_str(author)?;
        let order = page_order(&content);
        let template = order.last().map(|p| p.1.clone()).filter(|t| !t.is_empty()).unwrap_or_else(|| "Blank".into());
        let cp = content.get_mut("cPages").filter(|c| c.get("pages").is_some_and(|p| p.is_array())).ok_or_else(|| anyhow!("this notebook uses an older page list format; add the page on the reMarkable"))?;
        if !cp.get("uuids").is_some_and(|u| u.is_array()) {
            cp["uuids"] = serde_json::json!([]);
        }
        let uuids = cp["uuids"].as_array().unwrap();
        let me = match uuids.iter().find(|a| a.get("first").and_then(|f| f.as_str()) == Some(author)) {
            Some(a) => a.get("second").and_then(|s| s.as_u64()).unwrap_or(2),
            None => {
                let n = uuids.iter().filter_map(|a| a.get("second").and_then(|s| s.as_u64())).max().unwrap_or(1).max(1) + 1;
                cp["uuids"].as_array_mut().unwrap().push(serde_json::json!({"first": author, "second": n}));
                n
            }
        };
        fn clocks(v: &serde_json::Value, out: &mut u64) {
            match v {
                serde_json::Value::Object(m) => {
                    if let Some(s) = m.get("timestamp").and_then(|t| t.as_str()) {
                        if let Some(c) = s.split(':').nth(1).and_then(|c| c.parse::<u64>().ok()) {
                            *out = (*out).max(c);
                        }
                    }
                    m.values().for_each(|x| clocks(x, out));
                }
                serde_json::Value::Array(a) => a.iter().for_each(|x| clocks(x, out)),
                _ => {}
            }
        }
        let mut clock = 0;
        clocks(cp, &mut clock);
        clock += 1;
        let mut last = cp["pages"].as_array().unwrap().iter().filter_map(|p| p.pointer("/idx/value").and_then(|v| v.as_str())).max().unwrap_or("").to_string();
        let mut new_ids = Vec::new();
        let mut put = Vec::new();
        for md in texts {
            let pid = uuid::Uuid::new_v4().to_string();
            last = next_idx(&last);
            let stamp = format!("{me}:{clock}");
            clock += 1;
            cp["pages"].as_array_mut().unwrap().push(serde_json::json!({"id": pid, "idx": {"timestamp": stamp, "value": last},
                "modifed": crate::storage::tree::now_millis(), "template": {"timestamp": stamp, "value": template}}));
            if !md.trim().is_empty() {
                put.push((format!("{doc}/{pid}.rm"), rmtext::page_with_text(md, &author_id)?));
            }
            new_ids.push(pid);
        }
        content["pageCount"] = page_order(&content).len().into();
        put.push((cname, serde_json::to_vec_pretty(&content)?));
        self.acc.put_files(doc, &put)?;
        Ok(new_ids)
    }

    /// Looks for page notes edited in Obsidian and sends them to the reMarkable. True while you may still be typing
    /// (the notebook is then not imported over your edit).
    pub async fn check_writeback(&mut self, id: &str, label: &str) -> Result<bool> {
        let Some(mut known) = self.notes.notebooks.get(id).cloned() else { return Ok(false) };
        let dir = known.dir.clone().unwrap_or_default();
        let pdir = pages_dir(&dir);
        let mut waiting = false;
        let author = known.author.clone().unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
        known.author = Some(author.clone());
        let page_ids: Vec<String> = known.pages.keys().cloned().collect();
        for pid in page_ids {
            let mut info = known.pages[&pid].clone();
            let path = format!("{pdir}/{}.md", info.name);
            if !self.exists(&path) {
                continue;
            }
            let plabel = format!("{label} {}", info.name);
            if let Some(hold) = info.hold.clone() {
                if self.exists(&hold) {
                    continue;
                }
                info.hold = None;
                info.force = true;
                self.say(format!("{plabel}: the choice is made; the note goes to the reMarkable"));
            }
            // found in step with this page text at this revision before: the note is not read again
            let rev = self.index.get(&path).map(|e| e.rev.clone()).unwrap_or_default();
            let digest = {
                use std::hash::{Hash, Hasher};
                let mut h = std::collections::hash_map::DefaultHasher::new();
                info.text.hash(&mut h);
                h.finish()
            };
            if !info.force && !rev.is_empty() && self.seen.lock().pages.get(&path).is_some_and(|(r, d)| *r == rev && *d == digest) {
                info.format_after = None;
                known.pages.insert(pid, info);
                continue;
            }
            let raw = self.read(&path).await?;
            let mut md = note_text(&String::from_utf8_lossy(&raw));
            if md == info.text && !info.force {
                if !rev.is_empty() {
                    self.seen.lock().pages.insert(path.clone(), (rev, digest));
                }
                info.format_after = None;
                known.pages.insert(pid, info);
                continue;
            }
            if info.format_after.is_some_and(|f| f > now()) {
                waiting = true;
                known.pages.insert(pid, info);
                continue;
            }
            if self.age(&path) < WRITEBACK_SETTLE && !info.force {
                waiting = true;
                known.pages.insert(pid, info);
                continue;
            }
            let mut written_raw = raw.clone();
            let mut base_text = info.text.clone();
            let force = std::mem::take(&mut info.force);
            let first = defer_formatting(&md, &base_text);
            let result = match self.push_page(id, &pid, &base_text, &first, &author, force).await {
                Ok(r) => Ok(r),
                Err(PushError::Changed(e)) if self.settings.conflicts == "join" && e.current.is_some() => {
                    // edits in different places are both kept: the reMarkable's page becomes what the note started
                    // from, the joined text becomes the note, and that goes to the reMarkable like any edit
                    let current = e.current.clone().unwrap();
                    match super::merge::merge3(&base_text, &md, &current, true) {
                        Some(joined) => {
                            let head = String::from_utf8_lossy(&raw).split('\n').find(|l| IMAGE_LINE.is_match(l)).unwrap_or("").to_string();
                            let body = page_note_body(&head, &joined);
                            self.write(&path, body.as_bytes()).await?;
                            written_raw = body.into_bytes();
                            md = joined;
                            base_text = current;
                            let first = defer_formatting(&md, &base_text);
                            let r = self.push_page(id, &pid, &base_text, &first, &author, false).await;
                            self.say(format!("{plabel}: edited in both places, in different spots; both are kept"));
                            r
                        }
                        None => Err(PushError::Changed(e)),
                    }
                }
                Err(e) => Err(e),
            };
            match result {
                Ok((summary, clock_was, clock_now, sent_base, sent_md)) => {
                    let (base_text, first) = if force {
                        (sent_base, sent_md)
                    } else {
                        let f = defer_formatting(&md, &base_text);
                        (base_text, f)
                    };
                    if summary.is_some() {
                        if info.clock_from.is_none() || base_text != info.text {
                            info.before = Some(base_text);
                            info.clock_from = Some(clock_was);
                        }
                        info.clock_to = Some(clock_now);
                        known.stamp = None;
                    }
                    info.text = first.clone();
                    info.written = sha1_hex(&written_raw);
                    self.say(format!("{plabel}: sent to the reMarkable ({})", summary.as_deref().unwrap_or("nothing to change")));
                    if first != md {
                        info.format_after = Some(now() + FORMAT_DELAY);
                        waiting = true;
                        self.say(format!("{plabel}: bold and italic for the new text follow in {FORMAT_DELAY:.0}s"));
                    }
                }
                Err(PushError::Changed(e)) => {
                    // both versions are kept: the reMarkable's goes into the note, the Obsidian one beside it
                    let copy = self.save_obsidian_copy(&path).await?;
                    if let Some(cur) = &e.current {
                        info.text = cur.clone();
                        let head = String::from_utf8_lossy(&raw).split('\n').find(|l| IMAGE_LINE.is_match(l)).unwrap_or("").to_string();
                        let body = page_note_body(&head, cur);
                        self.write(&path, body.as_bytes()).await?;
                        info.written = sha1_hex(body.as_bytes());
                    }
                    info.before = None;
                    info.clock_from = None;
                    info.clock_to = None;
                    info.format_after = None;
                    known.stamp = None;
                    self.say(format!("{plabel}: {} as well; the reMarkable's text is in the note, your version is in {}", e.message, base_of(&copy)));
                }
                Err(PushError::Other(e)) => {
                    known.pages.insert(pid, info);
                    self.notes.notebooks.insert(id.to_string(), known);
                    return Err(e);
                }
            }
            known.pages.insert(pid, info);
        }
        // new page notes: the next pages, in number order (a skipped number becomes the next page)
        let names: BTreeSet<String> = known.pages.values().map(|p| p.name.clone()).collect();
        let count = known.count.unwrap_or(known.pages.len());
        let mut new: Vec<(u32, String)> = self
            .under(&pdir)
            .into_iter()
            .filter(|p| parent_of(p) == pdir && p.ends_with(".md"))
            .filter_map(|p| {
                let stem = stem_of(&p).to_string();
                let n: u32 = PAGE_NOTE.captures(&stem)?[1].parse().ok()?;
                (!names.contains(&stem) && n as usize > count).then_some((n, p))
            })
            .collect();
        new.sort();
        if !new.is_empty() && new.iter().any(|(_, p)| self.age(p) < WRITEBACK_SETTLE) {
            self.notes.notebooks.insert(id.to_string(), known);
            return Ok(true);
        }
        if !new.is_empty() {
            let want: Vec<String> = (1..=new.len()).map(|k| format!("Page {:02}", count + k)).collect();
            let taken: Vec<&String> = new.iter().zip(&want).filter(|((_, p), n)| stem_of(p) != n.as_str() && self.exists(&format!("{pdir}/{n}.md"))).map(|(_, n)| n).collect();
            if !taken.is_empty() {
                self.say(format!("{label}: new page notes not added yet ({} already exist)", taken.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", ")));
                known.stamp = None;
                self.notes.notebooks.insert(id.to_string(), known);
                return Ok(waiting);
            }
            let mut raws = Vec::new();
            let mut texts = Vec::new();
            for (_, p) in &new {
                let r = self.read(p).await?;
                texts.push(note_text(&String::from_utf8_lossy(&r)));
                raws.push(r);
            }
            let firsts: Vec<String> = texts.iter().map(|t| defer_formatting(t, "")).collect();
            let ids = self.add_pages(id, &firsts, &author).await?;
            for (k, pid) in ids.iter().enumerate() {
                let (_, path) = &new[k];
                if stem_of(path) != want[k] {
                    self.rename(path, &format!("{pdir}/{}.md", want[k])).await?;
                }
                let mut st = PageState { name: want[k].clone(), text: firsts[k].clone(), written: sha1_hex(&raws[k]), ..Default::default() };
                if firsts[k] != texts[k] {
                    st.format_after = Some(now() + FORMAT_DELAY);
                }
                known.pages.insert(pid.clone(), st);
                let from = if stem_of(path) != want[k] { format!(" (from {})", stem_of(path)) } else { String::new() };
                self.say(format!("{label} {}: new page added on the reMarkable{from}", want[k]));
            }
            known.count = Some(count + ids.len());
            if firsts != texts {
                self.notes.notebooks.insert(id.to_string(), known);
                return Ok(true);
            }
            known.stamp = None;
        }
        self.notes.notebooks.insert(id.to_string(), known);
        Ok(waiting)
    }

    // ---------------------------------------------------------------- the notebooks of a pass

    pub async fn notebooks(&mut self, notebooks: &[NotebookRow], ticked: &BTreeSet<String>, folders: &[String]) {
        let listed: HashMap<&str, &NotebookRow> = notebooks.iter().map(|n| (n.0.as_str(), n)).collect();
        let empty = self.listing.docs.is_empty();
        // notebooks whose folder was switched off, or that were deleted on the reMarkable
        let known_ids: Vec<String> = self.notes.notebooks.keys().cloned().collect();
        for nid in known_ids {
            let k = self.notes.notebooks[&nid].clone();
            let Some(dir) = k.dir.clone() else { continue };
            match listed.get(nid.as_str()) {
                None => {
                    // an archived notebook is away on purpose: its notes stay until it is restored
                    if k.on && !empty && !k.archived && !self.listing.has_id(&nid) {
                        self.plan_removal(format!("nb:{nid}"), format!("{dir} in the vault (its notebook was deleted on the reMarkable)"), Removal::NotebookNotes { id: nid.clone(), dir });
                    }
                }
                Some(nb) if ticked.contains(&nb.2) => {
                    let e = self.notes.notebooks.get_mut(&nid).unwrap();
                    e.on = true;
                    e.name = Some(format!("{}/{}", if nb.2.is_empty() { TOP_LEVEL } else { &nb.2 }, nb.1));
                }
                // planned like every removal, so many at once wait for an OK
                Some(_) if k.on => self.plan_removal(format!("unimport:{nid}"), format!("{dir} in the vault"), Removal::Unimport { id: nid.clone(), dir }),
                Some(_) => {}
            }
        }
        for (id, name, folder, stamp) in notebooks {
            if !ticked.contains(folder) {
                continue;
            }
            let label = format!("{}/{name}", if folder.is_empty() { TOP_LEVEL } else { folder });
            let known = self.notes.notebooks.get(id).cloned().unwrap_or_default();
            if known.dropped {
                continue;
            }
            if let Some(dir) = &known.dir {
                if known.on && !self.is_dir(dir) {
                    // the notes made from this notebook were deleted in the vault
                    match self.settings.copy_deleted.as_str() {
                        "keep" => {
                            self.plan_removal(format!("drop:{id}"), format!("{label} (its notes were deleted in the vault)"), Removal::DropNotebook(id.clone()));
                            continue;
                        }
                        "delete" => {
                            let path = join(folder, name);
                            self.plan_removal(format!("tab:{id}"), format!("{label} on the reMarkable (its notes were deleted in the vault)"), Removal::DeleteNotebook { id: id.clone(), path });
                            continue;
                        }
                        _ => {}
                    }
                }
            }
            if self.settings.write_back && !known.pages.is_empty() && known.layout == Some(LAYOUT) {
                match self.check_writeback(id, &label).await {
                    Ok(true) => {
                        self.save_state();
                        continue;
                    }
                    Ok(false) => {}
                    Err(e) => self.say(format!("{label}: write-back ERROR {e}")),
                }
                self.save_state();
            }
            let known = self.notes.notebooks.get(id).cloned().unwrap_or_default();
            let unchanged = known.stamp.as_deref() == Some(stamp.as_str())
                && (known.kind.as_deref() == Some("other") || (known.dir.is_some() && !known.files.is_empty() && known.files.iter().all(|f| self.exists(f))))
                && (known.kind.as_deref() == Some("other") || known.images.unwrap_or(true) == self.settings.page_images)
                && known.layout.is_none_or(|l| l == LAYOUT);
            if unchanged {
                continue;
            }
            match self.import_notebook(id, name, folder, stamp, folders).await {
                Ok(result) => {
                    if let Some(k) = self.notes.notebooks.get_mut(id) {
                        if k.dir.is_some() {
                            k.on = true;
                            k.name = Some(label.clone());
                        }
                    }
                    self.say(format!("{label}: {result}"));
                }
                Err(e) => self.say(format!("{label}: ERROR {e}")),
            }
            self.save_state();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_notes() {
        let body = page_note_body("![[reMarkable/N/N Images/Page 01-0123abcd.svg]] ^page", "Hello\n- [ ] x");
        assert_eq!(body, "![[reMarkable/N/N Images/Page 01-0123abcd.svg]] ^page\n\nHello\n- [ ] x\n");
        assert_eq!(note_text(&body), "Hello\n- [ ] x");
        assert_eq!(page_note_body("", ""), "*(blank page)* ^page\n");
        assert_eq!(note_text("*(blank page)* ^page\n"), "");
    }
}
