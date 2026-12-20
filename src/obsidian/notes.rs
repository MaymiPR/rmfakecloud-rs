//! Notes onto the reMarkable (rmObsidian's flow 2): the notes of the vault folders chosen for sending arrive as
//! PDFs in the reMarkable's folder "Obsidian/<same folders>". An edit replaces the PDF's pages in place, unless it was
//! written on: then the annotated copy is renamed "<name> (ink <date>)" and the new version goes next to it.
//!
//! A sent note can be switched to a notebook holding its text, which the reMarkable's keyboard can edit; what is
//! typed there goes into the note, and the switch back draws the PDF again (from the document's menu on the
//! reMarkable, the web ui, the plugin, or the reMarkable's tag "Edit"). Handwriting on a sent note comes back as an
//! ink note beside it.

use super::account::{page_order, pdf_pages};
use super::inknote;
use super::engine::*;
use super::mdline::{defer_formatting, key, same_words};
use super::mdpdf;
use super::merge;
use super::rmtext;
use super::state::*;
use anyhow::{anyhow, bail, Result};
use regex::Regex;
use std::collections::{BTreeMap, HashMap};
use std::sync::LazyLock;

pub const INK_DIR: &str = "reMarkable/Ink";
/// A note's PDF with the handwriting on it, in the note's folder under reMarkable/Ink.
const INK_PDF: &str = "PDF.pdf";
const INK_VERSION: u32 = 7;
pub(super) static INK_NOTE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r" \(ink( [^)]*)?\)$").unwrap());

impl Engine {
    /// The note prepared for drawing, with every vault file it shows fetched.
    async fn prepared(&self, rel: &str, text: &str) -> Result<(mdpdf::Prepared, Vec<String>, HashMap<String, Vec<u8>>)> {
        let paths: Vec<String> = self.index.keys().cloned().collect();
        let mut data: HashMap<String, Vec<u8>> = HashMap::new();
        for _ in 0..4 {
            let p = mdpdf::prepare(text, &mdpdf::Files { paths: &paths, data: &data }, parent_of(rel));
            if p.wanted.is_empty() {
                return Ok((p, paths, data));
            }
            for w in p.wanted {
                if let Ok(d) = self.read(&w).await {
                    data.insert(w, d);
                }
            }
        }
        let p = mdpdf::prepare(text, &mdpdf::Files { paths: &paths, data: &data }, parent_of(rel));
        Ok((p, paths, data))
    }

    /// The note's text plus the files it shows, so a changed image counts as an edit; a changed text size too.
    pub async fn note_hash(&self, rel: &str) -> Result<String> {
        // worked out once per revision of the note, while the files it shows and the text size stay as they were
        let rev = self.index.get(rel).map(|e| e.rev.clone()).unwrap_or_default();
        if let Some(known) = self.seen.lock().hashes.get(rel) {
            let same_files = known.used.iter().all(|(f, m)| self.index.get(f).map(|e| e.mtime) == Some(*m));
            if !rev.is_empty() && known.rev == rev && known.text_size == self.settings.text_size && known.paths_gen == self.paths_gen && same_files {
                return Ok(known.hash.clone());
            }
        }
        let text = self.read_note(rel).await?;
        let paths: Vec<String> = self.index.keys().cloned().collect();
        let none = HashMap::new();
        let p = mdpdf::prepare(&text, &mdpdf::Files { paths: &paths, data: &none }, parent_of(rel));
        let mut h = text;
        let mut used = p.used;
        used.sort();
        used.dedup();
        let mut shown = Vec::new();
        for f in used {
            let m = self.index.get(&f).map(|e| e.mtime).unwrap_or(0);
            h.push_str(&format!("{f}:{m}"));
            shown.push((f, m));
        }
        if self.settings.text_size != "medium" {
            h.push_str(&format!("text size:{}", self.settings.text_size));
        }
        let hash = sha1_hex(h.as_bytes());
        // a file the note names that is not in the vault has no time to compare: such a note is read each time
        if !rev.is_empty() && shown.iter().all(|(f, _)| self.exists(f)) {
            self.seen.lock().hashes.insert(rel.to_string(), NoteHash { rev, hash: hash.clone(), text_size: self.settings.text_size.clone(), paths_gen: self.paths_gen, used: shown });
        }
        Ok(hash)
    }

    async fn note_pdf(&self, rel: &str) -> Result<Vec<u8>> {
        let text = self.read_note(rel).await?;
        let (p, paths, data) = self.prepared(rel, &text).await?;
        super::engine::heavy(|| mdpdf::render(&p, &mdpdf::Files { paths: &paths, data: &data }, stem_of(rel), &self.settings.text_size))
    }

    /// The text on each page of the note's PDF, as it is drawn now.
    async fn note_page_texts(&self, rel: &str) -> Result<Vec<String>> {
        let text = self.read_note(rel).await?;
        let (p, paths, data) = self.prepared(rel, &text).await?;
        Ok(super::engine::heavy(|| mdpdf::render_pages(&p, &mdpdf::Files { paths: &paths, data: &data }, stem_of(rel), &self.settings.text_size))?.1)
    }

    /// For the handwriting on a note's PDF: the words each page held when it was first seen written on are kept. The
    /// PDF is drawn again when the note changes and the handwriting stays on its page: a page that holds mostly
    /// other words by then is marked, so the note says the handwriting may sit over text it was not written on.
    /// `was` is the form as the section showed it before, `sent` the hash of the note the PDF was drawn from.
    async fn mark_moved(&self, rel: &str, sent: &str, was: FormInk, entry: &mut FormInk) {
        entry.under = was.under.into_iter().filter(|(p, _)| entry.pages.contains(p)).collect();
        entry.moved = was.moved.into_iter().filter(|p| entry.pages.contains(p)).collect();
        let look = was.id != entry.id || entry.pages.iter().any(|p| !entry.under.contains_key(p));
        // only while the PDF on the reMarkable is the note as it is now
        if !look || !self.note_hash(rel).await.is_ok_and(|h| h == sent) {
            return;
        }
        let Ok(texts) = self.note_page_texts(rel).await else { return };
        entry.moved.clear();
        for p in entry.pages.clone() {
            let now = texts.get(p - 1).map(|t| inknote::words(t)).unwrap_or_default();
            match entry.under.get(&p) {
                Some(then) if inknote::mostly_other_words(then, &now) => entry.moved.push(p),
                Some(_) => {}
                None => {
                    entry.under.insert(p, now);
                }
            }
        }
    }

    /// Draws the note and puts it on the reMarkable. Returns its path there and what was done.
    pub async fn send_note(&mut self, rel: &str, folder: &str) -> Result<(String, String)> {
        let pdf = self.note_pdf(rel).await?;
        self.send_pdf(rel, folder, pdf).await
    }

    /// Puts `pdf` on the reMarkable as the note's copy. A copy written on is not replaced in place: its handwriting
    /// goes into the vault and the copy into this server's archive, so the reMarkable holds the one document.
    async fn send_pdf(&mut self, rel: &str, folder: &str, pdf: Vec<u8>) -> Result<(String, String)> {
        let dest = join(SEND_ROOT, folder);
        let name = stem_of(rel).to_string();
        let doc_path = join(&dest, &name);
        let known = self.notes.get(rel).cloned();
        let old = known.as_ref().map(|k| k.path.clone()).filter(|p| self.listing.docs.contains_key(p));
        let mut fresh = true;
        let what = match old {
            Some(old) if old != doc_path => {
                if self.listing.docs.contains_key(&doc_path) {
                    self.remarkable_move(&doc_path, &join(ARCHIVE, folder))?;
                }
                self.acc.put_pdf(&mut self.listing, &dest, &name, &pdf)?;
                "sent again (the reMarkable copy was moved)".to_string()
            }
            Some(old) => {
                let id = self.listing.docs[&old].id.clone();
                if self.acc.annotated(&id)? {
                    self.put_away(rel, &id, false).await?;
                    self.acc.put_pdf(&mut self.listing, &dest, &name, &pdf)?;
                } else {
                    self.acc.replace_pdf(&id, &pdf)?;
                    fresh = false;
                }
                "updated".to_string()
            }
            None => {
                if self.listing.docs.contains_key(&doc_path) {
                    self.remarkable_move(&doc_path, &join(ARCHIVE, folder))?;
                }
                self.acc.put_pdf(&mut self.listing, &dest, &name, &pdf)?;
                "sent".to_string()
            }
        };
        // a new document: what was written on the PDF it follows goes onto it
        let said = if fresh { self.ink_onto_pdf(rel, &doc_path).await } else { None };
        if fresh {
            let id = self.listing.docs.get(&doc_path).map(|n| n.id.clone());
            self.drop_covered_pdfs(rel, id.as_deref());
        }
        let what = match said {
            Some(said) => format!("{what}; {said}"),
            None => what,
        };
        Ok((doc_path, what))
    }

    /// Of the earlier PDFs kept with a note, only the ones with something of their own stay: one whose every page
    /// file is byte for byte on the PDF that followed it is dropped (see `Notes::drop_covered`). The last of them
    /// is followed by the note's PDF on the reMarkable, when the note is a PDF there and its files can be read.
    /// `doc`: the note's document when it was sent a moment ago and the record does not name it yet.
    pub(super) fn drop_covered_pdfs(&mut self, rel: &str, doc: Option<&str>) {
        let Some(known) = self.notes.get(rel) else { return };
        let key = known.key.clone();
        let node = doc.or(known.id.as_deref()).and_then(|id| self.listing.by_id.get(id)).filter(|n| n.parent != super::account::TRASH);
        let live = match node {
            Some(n) if n.file_type == "pdf" => match self.acc.files(&n.id) {
                Ok(files) => Some(files.iter().filter_map(|(name, raw)| Some((crate::notes::page_file(name)?, raw.clone()))).collect()),
                // not known what is on it: nothing is compared with it
                Err(_) => None,
            },
            _ => None,
        };
        let dropped = self.notes.drop_covered(&key, "pdf", live.as_ref());
        if !dropped.is_empty() {
            self.audit(format!("note {rel}: {} earlier PDF(s) dropped ({}): every page file of each is on the PDF that followed it", dropped.len(), dropped.join(", ")));
            self.say(format!("Versions: {rel}: {} earlier PDF(s) are no longer kept: all that was written on them is on the PDF that followed", dropped.len()));
        }
    }

    /// Puts the handwriting of the PDF kept with a note's record onto the PDF just sent for the note, each page's on
    /// the page of the same number. With all of it there, the kept PDF is set aside as an earlier one: it stays with the note's
    /// record, where Versions lists it, and nothing that was written on is deleted here. Handwriting on a page the new PDF
    /// does not have stays in the note, under "Earlier PDF", and the PDF it is on stays with the record.
    async fn ink_onto_pdf(&mut self, rel: &str, doc_path: &str) -> Option<String> {
        let key = self.notes.get(rel)?.key.clone();
        let kept = self.notes.kept(&key, "pdf")?;
        let id = self.listing.docs.get(doc_path)?.id.clone();
        let on_it = "what you wrote on the PDF is on this one too, page for page";
        match self.acc.carry_ink(&id, &kept) {
            Err(e) => Some(format!("the copy you wrote on is kept with the note (its handwriting could not be put on this one: {e})")),
            Ok((on, left)) if left.is_empty() => {
                if let Err(e) = self.notes.set_aside(&key, "pdf") {
                    self.say(format!("Send: {rel}: the PDF you wrote on stays kept as it is ({e})"));
                }
                (!on.is_empty()).then(|| on_it.to_string())
            }
            Ok((on, left)) => {
                if let Err(e) = self.keep_earlier(rel, &key, &left).await {
                    self.say(format!("Ink: {rel}: the handwriting of the earlier PDF could not be kept in the note ({e}); the PDF itself is kept with the note"));
                }
                let pages = left.iter().map(|n| n.to_string()).collect::<Vec<_>>().join(", ");
                let first = if on.is_empty() { String::new() } else { format!("{on_it}; ") };
                Some(format!("{first}what you wrote on page {pages} has no page on this PDF: it stays in the note under Earlier PDF, and the copy it is on is kept with the note"))
            }
        }
    }

    /// The note's section keeps showing the pages of a kept PDF whose handwriting found no page on the new one.
    async fn keep_earlier(&mut self, rel: &str, key: &str, left: &[usize]) -> Result<()> {
        let Some(mut shown) = self.state.shown.get(key).cloned() else { return Ok(()) };
        let Some(was) = shown.forms.remove("pdf") else { return Ok(()) };
        let Some(file) = was.files.first().filter(|f| self.exists(f)).cloned() else { return Ok(()) };
        // one from before stays as it is: this one is named with the time
        let (mut name, mut label) = ("earlier".to_string(), "Earlier PDF".to_string());
        let mut n = 1;
        while shown.forms.contains_key(&name) || self.exists(&format!("{}/{label}.pdf", ink_dir(rel))) {
            label = format!("Earlier PDF {}{}", chrono::Local::now().format("%Y-%m-%d %H%M"), if n > 1 { format!(" ({n})") } else { String::new() });
            name = label.to_lowercase();
            n += 1;
        }
        let to = format!("{}/{label}.pdf", ink_dir(rel));
        let data = self.read(&file).await?;
        self.write(&to, &data).await?;
        self.delete(&file).await?;
        shown.forms.insert(name, FormInk { id: was.id, pages: left.to_vec(), files: vec![to], label, ..Default::default() });
        shown.looked.remove("pdf");
        self.state.shown.insert(key.to_string(), shown);
        Ok(())
    }

    /// A note renamed or moved in the vault arrives as a note that is gone and a new one (LiveSync carries it so).
    /// When a new note holds what exactly one note that is gone held, the record moves to it, and so does the
    /// document on the reMarkable with everything written on it, instead of a removal and a fresh copy.
    async fn follow_renames(&mut self, wanted: &BTreeMap<String, String>) {
        let gone: Vec<String> = self.notes.iter().filter(|(r, k)| !k.dropped && !self.exists(r)).map(|(r, _)| r.clone()).collect();
        if gone.is_empty() {
            return;
        }
        let fresh: Vec<String> = wanted.keys().filter(|r| !self.notes.contains_key(*r)).cloned().collect();
        let mut taken: Vec<String> = Vec::new();
        for new in fresh {
            let Ok(h) = self.note_hash(&new).await else { continue };
            let same: Vec<&String> = gone.iter().filter(|g| !taken.contains(g) && self.notes.get(*g).is_some_and(|k| k.hash == h)).collect();
            // two notes that are gone held the same: which one this is cannot be told
            let [old] = same[..] else { continue };
            let old = old.clone();
            let Some(mut k) = self.notes.remove(&old) else { continue };
            taken.push(old.clone());
            let at = k.id.as_ref().and_then(|id| self.listing.docs.iter().find(|(_, n)| &n.id == id).map(|(p, _)| p.clone())).or_else(|| Some(k.path.clone()).filter(|p| self.listing.docs.contains_key(p)));
            let to = join(&join(SEND_ROOT, &wanted[&new]), stem_of(&new));
            let mut said = "its document on the reMarkable stays where it is".to_string();
            if let Some(at) = at {
                // only a document still where it was sent follows the note; one moved on the reMarkable stays
                if at == k.path && at != to && !self.listing.docs.contains_key(&to) {
                    match self.acc.move_doc(&mut self.listing, &at, &to) {
                        Ok(()) => {
                            k.path = to.clone();
                            said = format!("its document on the reMarkable is now {to}, with what is written on it");
                        }
                        Err(e) => said = format!("its document on the reMarkable could not be renamed ({e})"),
                    }
                } else {
                    k.path = at;
                }
            }
            if let Some(text) = self.notes.text.remove(&old) {
                self.notes.text.insert(new.clone(), text);
            }
            self.notes.insert(new.clone(), k);
            self.say(format!("Send: {new}: renamed from {old}; {said}"));
            self.save_state();
        }
    }

    /// Flow 2: sends, updates and archives the notes of the chosen vault folders.
    pub async fn send_notes(&mut self) -> Result<()> {
        let folders = self.vault_folders();
        let ticked = chosen(&self.settings.send, folders.iter().cloned());
        if self.listing.docs.is_empty() && self.notes.values().any(|k| !k.path.is_empty()) {
            self.say("Send: the reMarkable lists no documents at all, though some were sent before. Nothing is sent or removed until it lists them again");
            return Ok(());
        }
        let mut wanted: BTreeMap<String, String> = BTreeMap::new();
        for folder in &ticked {
            if !folder.is_empty() && !self.is_dir(folder) {
                continue;
            }
            let inside: Vec<String> = self.index.keys().filter(|p| parent_of(p) == folder.as_str() || parent_of(parent_of(p)) == folder.as_str()).cloned().collect();
            for p in inside {
                if !p.ends_with(".md") {
                    continue;
                }
                let direct = parent_of(&p) == folder.as_str();
                let note_folder = !direct && stem_of(&p) == base_of(parent_of(&p)) && self.is_note_folder(parent_of(&p));
                if !(direct || note_folder) || p.starts_with(&format!("{IMPORT_DIR}/")) || super::engine::in_inbox(&p) || INK_NOTE.is_match(stem_of(&p)) {
                    continue;
                }
                wanted.insert(p, folder.clone());
            }
        }
        self.follow_renames(&wanted).await;
        let docs_by_id: HashMap<String, String> = self.listing.docs.iter().map(|(p, n)| (n.id.clone(), p.clone())).collect();
        for (rel, folder) in wanted.clone() {
            let res: Result<()> = async {
                if self.age(&rel) < SEND_SETTLE {
                    return Ok(());
                }
                let mut known = self.notes.get(&rel).cloned();
                if known.as_ref().is_some_and(|k| k.dropped) {
                    return Ok(());
                }
                if let Some(k) = known.as_mut() {
                    // a copy moved on the reMarkable keeps its record
                    if !self.listing.docs.contains_key(&k.path) {
                        if let Some(p) = k.id.as_ref().and_then(|id| docs_by_id.get(id)) {
                            k.path = p.clone();
                        }
                    }
                    if k.notebook() && self.listing.docs.contains_key(&k.path) {
                        self.notes.insert(rel.clone(), k.clone());
                        return Ok(());
                    }
                    if let Some(n) = self.listing.docs.get(&k.path) {
                        k.id = Some(n.id.clone());
                    }
                    self.notes.insert(rel.clone(), k.clone());
                }
                let h = self.note_hash(&rel).await?;
                if known.as_ref().is_some_and(|k| k.hash == h && self.listing.docs.contains_key(&k.path)) {
                    return Ok(());
                }
                if let Some(k) = &known {
                    if let Some(id) = &k.id {
                        if !self.listing.docs.contains_key(&k.path) && !docs_by_id.contains_key(id) {
                            // the copy is gone, not merely moved: it was deleted on the reMarkable
                            match self.settings.copy_deleted.as_str() {
                                "keep" => {
                                    self.plan_removal(format!("drop:{rel}"), format!("{rel} (its copy was deleted on the reMarkable)"), Removal::DropNote(rel.clone()));
                                    return Ok(());
                                }
                                "delete" => {
                                    self.plan_removal(format!("note:{rel}"), format!("{rel} (its copy was deleted on the reMarkable)"), Removal::DeleteNote(rel.clone()));
                                    return Ok(());
                                }
                                _ => {}
                            }
                        }
                    }
                }
                let (path, what) = self.send_note(&rel, &folder).await?;
                self.notes.text.remove(&rel);
                let id = self.listing.docs.get(&path).map(|n| n.id.clone());
                // the note's record stays the same record: what is filed under its key (its handwriting) is its own
                // and the notebook put away at the last switch stays with it, to come back at the next
                let key = known.as_ref().map(|k| k.key.clone()).unwrap_or_else(|| Record::default().key);
                let shelf = known.and_then(|k| k.shelf);
                self.notes.insert(rel.clone(), Record { key, hash: h, path, id, shelf, ..Default::default() });
                self.say(format!("Send: {rel}: {what}"));
                Ok(())
            }
            .await;
            if let Err(e) = res {
                self.say(format!("Send: {rel}: ERROR {e}"));
            }
            self.save_state();
        }
        let gone: Vec<String> = self.notes.keys().filter(|r| !wanted.contains_key(*r)).cloned().collect();
        for rel in gone {
            let known = self.notes[&rel].clone();
            let path = known.path.clone();
            let res: Result<()> = async {
                if !self.exists(&rel) {
                    // deleted in the vault: its document leaves the reMarkable as any removed document does
                    let label = format!("{} on the reMarkable (the note {rel} is gone)", if path.is_empty() { &rel } else { &path });
                    self.plan_removal(format!("copy:{rel}"), label, Removal::Copy { rel: rel.clone(), path: path.clone() });
                } else {
                    // the note is still there: its folder was switched off. Planned like every removal, so many at
                    // once wait for an OK: a settings file read wrong looks just like every folder switched off
                    self.plan_removal(format!("unsend:{rel}"), format!("{rel} (its folder is no longer sent)"), Removal::Unsend(rel.clone()));
                }
                Ok(())
            }
            .await;
            if let Err(e) = res {
                self.say(format!("Send: {rel}: ERROR {e}"));
            }
            self.save_state();
        }
        Ok(())
    }

    // ---------------------------------------------------------------- editing as a notebook

    fn edit_tagged(content: &serde_json::Value) -> bool {
        ["tags", "pageTags"].iter().any(|k| content.get(*k).and_then(|t| t.as_array()).is_some_and(|a| a.iter().any(|t| t.get("name").and_then(|n| n.as_str()) == Some(EDIT_TAG))))
    }

    /// Swaps the PDF on the reMarkable for a notebook holding the note's text. `by`: "tag" or "menu".
    async fn make_notebook(&mut self, rel: &str, by: &str) -> Result<()> {
        let md = self.read_note(rel).await?;
        let remarkable_md = merge::remarkable_text(&md);
        let mut known = self.notes.get(rel).cloned().ok_or_else(|| anyhow!("not sent"))?;
        let old = known.path.clone();
        let (dest, name) = (parent_of(&old).to_string(), base_of(&old).to_string());
        let author = known.author.clone().unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
        known.author = Some(author.clone());
        // the reMarkable shows bold and italic only on words it already has: the words go first
        let first = defer_formatting(&remarkable_md, "");
        let page = rmtext::page_with_text(&first, &uuid::Uuid::parse_str(&author)?)?;
        let id = self.listing.docs.get(&old).map(|n| n.id.clone()).ok_or_else(|| anyhow!("the reMarkable does not have this note"))?;
        // the notebook Back to PDF put away comes back, with everything written in it. Has the note changed since,
        // the edit loop brings the notebook's text in step, as it does for any edit made in Obsidian.
        let shelf = known.shelf.take();
        let note_kept = if self.acc.annotated(&id)? {
            format!("; {}", self.put_away(rel, &id, false).await?)
        } else {
            self.acc.delete(&mut self.listing, &old)?;
            String::new()
        };
        if let Some(shelf) = shelf {
            // kept with the note's record; one put away by an earlier server is in the archive
            let back = match self.notes.kept(&known.key, "notebook") {
                Some(data) => self.acc.bring_in(&mut self.listing, &data, &old),
                None => self.acc.restore(&mut self.listing, &shelf.notebook, &old),
            };
            match back {
                Ok(back) => {
                    self.notes.drop_kept(&known.key, "notebook");
                    let mut record = shelf.record.clone();
                    // the note stays the note it was: what is kept and shown for it is filed under its key
                    record.key = known.key.clone();
                    record.id = Some(back);
                    record.path = old.clone();
                    record.shelf = None;
                    record.replaced = Some(id.clone());
                    record.taken = known.taken.clone();
                    record.took(&id);
                    self.notes.text.insert(rel.to_string(), shelf.base.clone());
                    self.notes.insert(rel.to_string(), record);
                    let from_pdf = self.pdf_ink_to_pages(rel).await;
                    self.say(format!("Edit: {rel}: your notebook is back on the reMarkable, with its handwriting{note_kept}{from_pdf}"));
                    return Ok(());
                }
                Err(e) => self.say(format!("Edit: {rel}: the notebook put away before can not come back ({e}); a new one is made")),
            }
        }
        let new_id = match self.acc.put_notebook(&mut self.listing, &dest, &name, &page, &author, by == "tag") {
            Ok(id) => id,
            Err(e) => {
                self.send_again(rel);
                return Err(e.context("the notebook could not be made; the PDF is sent again at the next sync"));
            }
        };
        self.notes.text.insert(rel.to_string(), md.clone());
        known.mode = Some("notebook".into());
        known.by = Some(by.into());
        known.tagged = by == "tag";
        known.text = None;
        known.fresh = Some(true);
        known.md = Some(sha1_hex(md.as_bytes()));
        known.seen = Some(String::new());
        known.tries = Some(0);
        known.id = Some(new_id);
        known.took(&id);
        known.replaced = Some(id);
        known.pushed = Some(rmtext::shown_text(&first)?);
        if first != remarkable_md {
            known.format_after = Some(now() + FORMAT_DELAY);
        }
        self.notes.insert(rel.to_string(), known);
        let from_pdf = self.pdf_ink_to_pages(rel).await;
        let stand_ins = merge::split(&md).1.iter().filter(|p| p.kind != "text").count();
        self.say(format!("Edit: {rel}: now a notebook on the reMarkable ({stand_ins} table(s), image(s) or other blocks shown as stand-ins){note_kept}{from_pdf}"));
        Ok(())
    }

    /// What is written on the PDF kept with a note goes into the note's notebook: a page added after the text for
    /// each PDF page with strokes on it. Returns what to say of it ("" when the PDF holds no strokes).
    async fn pdf_ink_to_pages(&mut self, rel: &str) -> String {
        match self.add_pdf_pages(rel).await {
            Ok(0) => String::new(),
            Ok(n) => format!("; what you wrote on the PDF is on {n} page(s) after the text, each in a layer named after its PDF page"),
            Err(e) => format!("; what you wrote on the PDF could not be put into the notebook ({e}): it stays shown in the note and is on the PDF again at Back to PDF"),
        }
    }

    async fn add_pdf_pages(&mut self, rel: &str) -> Result<usize> {
        let known = self.notes.get(rel).cloned().ok_or_else(|| anyhow!("not sent"))?;
        let id = known.id.clone().ok_or_else(|| anyhow!("the notebook has no id"))?;
        let Some(kept) = self.notes.kept(&known.key, "pdf") else { return Ok(0) };
        let pdf = super::account::KeptPdf::read(&kept)?;
        let author = uuid::Uuid::parse_str(known.author.as_deref().unwrap_or(""))?;
        let files = self.acc.files(&id)?;
        // the notebook's first page gives the paper
        let first = pdf_pages(&self.acc.content(&id)?).into_iter().next().map(|p| p.0).ok_or_else(|| anyhow!("the notebook has no page"))?;
        let like = files.get(&format!("{id}/{first}.rm")).ok_or_else(|| anyhow!("the notebook's page has no file"))?;
        let mut pages = Vec::new();
        let mut from_pdf = BTreeMap::new();
        let mut shown_as = Vec::new();
        for (_, behind, raw, at) in &pdf.pages {
            // a page file that cannot be read as strokes stays where it is: on the PDF
            if let Ok(Some(page)) = super::carry::added_page(raw, pdf.sizes[*behind], behind + 1, like, author) {
                let pid = uuid::Uuid::new_v4().to_string();
                from_pdf.insert(pid.clone(), behind + 1);
                pages.push((pid, page));
                shown_as.push(at + 1);
            }
        }
        if pages.is_empty() {
            return Ok(0);
        }
        self.acc.add_pages(&id, &pages)?;
        if let Some(k) = self.notes.get_mut(rel) {
            k.from_pdf = from_pdf;
        }
        // the note's section shows those pages as the notebook's from now on, not a second time as the PDF's
        if let Some(mut shown) = self.state.shown.get(&known.key).cloned() {
            if let Some(mut form) = shown.forms.remove("pdf") {
                form.pages.retain(|n| !shown_as.contains(n));
                if !form.pages.is_empty() {
                    shown.forms.insert("pdf".into(), form);
                } else {
                    for f in form.files.iter().filter(|f| self.exists(f)).cloned().collect::<Vec<_>>() {
                        self.delete(&f).await?;
                    }
                }
                self.state.shown.insert(known.key.clone(), shown);
            }
        }
        self.save_state();
        Ok(pages.len())
    }

    /// Before Back to PDF: what the pages added for the PDF's handwriting hold goes back to the PDF kept with the
    /// note (a page that was written on or erased in replaces its PDF page's file; the PDF as it was stays kept as
    /// an earlier version), and the added pages leave the notebook. With no PDF kept any more, the pages stay in
    /// the notebook as pages of its own.
    async fn pages_back(&mut self, rel: &str, id: &str) -> Result<()> {
        let known = self.notes.get(rel).cloned().ok_or_else(|| anyhow!("not sent"))?;
        if let Some(kept) = self.notes.kept(&known.key, "pdf") {
            let pdf = super::account::KeptPdf::read(&kept)?;
            let author = uuid::Uuid::parse_str(known.author.as_deref().unwrap_or(""))?;
            let files = self.acc.files(id)?;
            let there: Vec<String> = pdf_pages(&self.acc.content(id)?).into_iter().map(|p| p.0).collect();
            let mut changed = std::collections::HashMap::new();
            for (pid, number) in &known.from_pdf {
                let Some((on_pdf, behind, raw, _)) = pdf.pages.iter().find(|p| p.1 + 1 == *number) else { continue };
                // a page deleted on the reMarkable says nothing about the PDF page: that stays as it was
                let Some(added) = files.get(&format!("{id}/{pid}.rm")).filter(|_| there.contains(pid)) else { continue };
                match super::carry::back(added, raw, pdf.sizes[*behind], author)? {
                    super::carry::Back::Same => {}
                    super::carry::Back::Changed(page) => {
                        changed.insert(on_pdf.clone(), Some(page));
                    }
                    super::carry::Back::Erased => {
                        changed.insert(on_pdf.clone(), None);
                    }
                }
            }
            if !changed.is_empty() {
                self.notes.keep(&known.key, "pdf", &super::account::KeptPdf::with(&kept, &changed)?)?;
                self.say(format!("Edit: {rel}: what you changed on {} page(s) of the PDF's handwriting goes back onto the PDF", changed.len()));
            }
            self.acc.drop_pages(id, &known.from_pdf.keys().cloned().collect::<Vec<_>>())?;
            // the note's section no longer shows them as pages of the notebook: they are the PDF's again
            let places: Vec<usize> = there.iter().enumerate().filter(|(_, pid)| known.from_pdf.contains_key(*pid)).map(|(at, _)| at + 1).collect();
            if let Some(mut shown) = self.state.shown.get(&known.key).cloned() {
                if let Some(form) = shown.forms.remove("notebook") {
                    let mut left = FormInk { id: form.id.clone(), label: form.label.clone(), ..Default::default() };
                    for (n, file) in form.pages.iter().zip(&form.files) {
                        if !places.contains(n) {
                            left.pages.push(*n);
                            left.files.push(file.clone());
                        } else if self.exists(file) {
                            self.delete(file).await?;
                        }
                    }
                    if !left.pages.is_empty() {
                        shown.forms.insert("notebook".into(), left);
                    }
                    shown.looked.remove("notebook");
                    self.state.shown.insert(known.key.clone(), shown);
                }
            }
        }
        if let Some(k) = self.notes.get_mut(rel) {
            k.from_pdf.clear();
        }
        self.save_state();
        Ok(())
    }

    /// Swaps the notebook on the reMarkable for the PDF, drawn from the note as it is now.
    async fn make_pdf(&mut self, rel: &str, ink: bool) -> Result<()> {
        // the pages added for the PDF's handwriting first: they are not part of the notebook that becomes the PDF
        let added = self.notes.get(rel).filter(|k| !k.from_pdf.is_empty()).and_then(|k| k.id.clone());
        let ink = match added {
            Some(id) => {
                self.pages_back(rel, &id).await?;
                self.acc.files(&id).is_ok_and(|files| files.iter().any(|(name, raw)| name.ends_with(".rm") && rmtext::page_text(raw).is_ok_and(|x| x.1)))
            }
            None => ink,
        };
        let known = self.notes.get(rel).cloned().ok_or_else(|| anyhow!("not sent"))?;
        let path = known.path.clone();
        let folder = parent_of(&path).get(SEND_ROOT.len()..).unwrap_or("").trim_matches('/').to_string();
        let node = known.id.as_ref().and_then(|id| self.listing.by_id.get(id)).filter(|n| n.parent != super::account::TRASH).cloned().or_else(|| self.listing.docs.get(&path).cloned());
        let hash = self.note_hash(rel).await?;
        let was = node.as_ref().map(|n| n.id.clone());
        let mut shelf = None;
        // the PDF is drawn before the notebook leaves the reMarkable: a note that cannot be read or drawn just now
        // must not leave the note without a copy
        let pdf = match node.as_ref().filter(|_| ink) {
            // the notebook as it looks, typed text and handwriting
            Some(node) => super::engine::heavy(|| self.acc.pdf_with_ink(&node.id))?,
            None => self.note_pdf(rel).await?,
        };
        let note_kept = match node.filter(|_| ink) {
            Some(node) => {
                // the notebook goes to this server's archive (and comes back when switched again), its handwriting
                // into the vault
                let record = known.clone();
                let base = self.notes.text.get(rel).cloned().unwrap_or_default();
                let said = self.put_away(rel, &node.id, true).await?;
                shelf = Some(Box::new(Shelf { notebook: node.id.clone(), hash: hash.clone(), record: Record { shelf: None, ..record }, base, ink: Vec::new() }));
                format!(" with your handwriting on it; {said}")
            }
            None => {
                if self.listing.docs.contains_key(&path) {
                    self.acc.delete(&mut self.listing, &path)?;
                }
                String::new()
            }
        };
        // from here the notebook is gone: should the PDF not arrive, the note is sent again at the next pass
        self.send_again(rel);
        let (new_path, said) = self.send_pdf(rel, &folder, pdf).await?;
        // what became of the handwriting of the PDF this one follows
        let carried = said.split_once("; ").map(|x| format!("; {}", x.1)).unwrap_or_default();
        let id = self.listing.docs.get(&new_path).map(|n| n.id.clone());
        let k = self.notes.get_mut(rel).ok_or_else(|| anyhow!("the note's record is gone"))?;
        k.hash = hash;
        k.path = new_path;
        k.id = id;
        k.shelf = shelf;
        if let Some(was) = &was {
            k.took(was);
        }
        k.replaced = was;
        self.notes.text.remove(rel);
        self.say(format!("Edit: {rel}: a PDF again{note_kept}{carried}"));
        Ok(())
    }

    /// The note's copy left the reMarkable for a switch that did not finish: its record says so, and the next pass
    /// sends the PDF again. With the gone document's id left in it, the pass would take the copy for deleted on the
    /// reMarkable and stop syncing the note.
    pub(super) fn send_again(&mut self, rel: &str) {
        if let Some(k) = self.notes.get_mut(rel) {
            k.clear_edit();
            k.id = None;
            k.hash = String::new();
        }
        self.notes.text.remove(rel);
        self.save_state();
    }

    /// Keeps a note and its notebook in step; switches back to the PDF when asked (`back`), or when a notebook asked
    /// for with a tag lost the tag.
    async fn edit_sync(&mut self, rel: &str, back: bool) -> Result<()> {
        let mut known = self.notes.get(rel).cloned().ok_or_else(|| anyhow!("not sent"))?;
        // by id first, for the same reason as in sent_for_doc
        let by_id = known.id.as_ref().and_then(|id| self.listing.by_id.get(id)).filter(|n| n.parent != "trash").cloned();
        let node = by_id.or_else(|| self.listing.docs.get(&known.path).cloned()).ok_or_else(|| anyhow!("the notebook is not on the reMarkable"))?;
        let stamp = node.stamp.clone();
        let mut md_now = self.read_note(rel).await?;
        let mode = self.settings.conflicts.clone();
        if let Some(hold) = known.hold.clone() {
            if self.exists(&hold) && !back {
                return Ok(());
            }
            known.hold = None;
            known.force = true;
            known.md = Some(String::new());
            known.tries = Some(0);
            self.say(format!("Edit: {rel}: the choice is made; the note goes to the reMarkable"));
        }
        if !back && known.seen.as_deref() == Some(stamp.as_str()) && known.md.as_deref() == Some(sha1_hex(md_now.as_bytes()).as_str()) && known.format_after.is_none() {
            self.notes.insert(rel.to_string(), known);
            return Ok(());
        }
        let files = self.acc.files(&node.id)?;
        let content: serde_json::Value = files.get(&format!("{}.content", node.id)).and_then(|c| serde_json::from_slice(c).ok()).unwrap_or_default();
        let pages: Vec<String> = page_order(&content).into_iter().map(|p| p.0).collect();
        let mut texts = Vec::new();
        let mut ink = false;
        for pid in &pages {
            match files.get(&format!("{}/{pid}.rm", node.id)) {
                Some(raw) => {
                    let (t, drawn) = rmtext::page_text(raw)?;
                    texts.push(t);
                    ink |= drawn;
                }
                None => texts.push(String::new()),
            }
        }
        while texts.len() > 1 && texts.last().is_some_and(|t| t.trim().is_empty()) {
            texts.pop();
        }
        let text = texts.join("\n");
        let mut md_base = self.notes.text.get(rel).cloned().unwrap_or_else(|| md_now.clone());
        let sent_text = rmtext::shown_text(&merge::remarkable_text(&md_base))?;
        let pieces = merge::split(&md_base).1.len();

        // "text" is the reMarkable's own text at the last look; empty right after the server wrote the page, when the
        // page is compared with exactly what the server wrote ("pushed")
        let mut last = known.text.clone().filter(|l| l.split('\n').count() == pieces);
        let stamp_moved = !matches!(known.seen.as_deref(), Some("") | None) && known.seen.as_deref() != Some(stamp.as_str());
        let mut wrote = match &last {
            Some(l) => l.clone(),
            None => known.pushed.clone().filter(|w| w.split('\n').count() == pieces).unwrap_or(sent_text.clone()),
        };
        let mut fresh = if last.is_none() { true } else { known.fresh.unwrap_or(true) };
        let forced = std::mem::take(&mut known.force);
        if forced {
            // after a conflict was settled: the page is taken as it stands and the note written over it
            known.bases.clear();
            self.notes.text.insert(rel.to_string(), md_now.clone());
            md_base = md_now.clone();
            last = Some(text.clone());
            wrote = text.clone();
            fresh = false;
            known.text = Some(text.clone());
            known.pushed = Some(text.clone());
        }

        // the reMarkable merges by itself; its id counters tell the merge from an ordinary edit
        if !back && !known.bases.is_empty() && text != wrote && texts.len() == 1 && !pages.is_empty() && mode == "ask" && known.clock_from.is_some() && known.clock_to.is_some() {
            let raw = files.get(&format!("{}/{}.rm", node.id, pages[0])).cloned();
            let author = known.author.clone().unwrap_or_default();
            let (from, to) = (known.clock_from.unwrap(), known.clock_to.unwrap());
            let newer = raw.as_ref().map(|r| rmtext::apart_ids(r, &author, from, None).unwrap_or_default()).unwrap_or_default();
            let made: Vec<u64> = newer.iter().copied().filter(|c| *c <= to).collect();
            self.say(format!(
                "Edit: {rel}: the reMarkable's page after Obsidian's edits: its new text has counters {}; the page stood at {from} before Obsidian's edits and at {to} after; {} of {} written apart",
                if newer.is_empty() { "none".to_string() } else { format!("{} to {}", newer[0], newer[newer.len() - 1]) },
                made.len(),
                newer.len()
            ));
            if !made.is_empty() {
                let raw = raw.unwrap();
                let own = rmtext::without_ours(&raw, &author, from, false).ok().zip(rmtext::without_ours(&raw, &author, from, true).ok()).map(|(t, r)| merge::merge3(&r, &known.bases[0], &t, true).unwrap_or(t));
                if let Some(own) = own.filter(|o| !same_words(o, &text)) {
                    if let Ok(Some(new_note)) = merge::merge(&md_base, &wrote, &own, true) {
                        let copy = self.save_obsidian_copy(rel).await?;
                        self.write_note(rel, &new_note).await?;
                        self.notes.text.insert(rel.to_string(), new_note.clone());
                        known.bases.clear();
                        known.clock_from = None;
                        known.clock_to = None;
                        known.format_after = None;
                        known.text = None;
                        known.pushed = Some(text.clone());
                        known.fresh = Some(false);
                        known.md = Some(sha1_hex(new_note.as_bytes()));
                        known.tries = Some(99);
                        known.seen = Some(stamp);
                        known.hold = Some(copy.clone());
                        self.notes.insert(rel.to_string(), known);
                        self.say(format!("Edit: {rel}: edited on the reMarkable and in Obsidian while the two were apart; the reMarkable's own edits are in the note, your Obsidian version is saved as {}", base_of(&copy)));
                        return Ok(());
                    }
                }
            }
        }

        // a page arriving after edits from Obsidian were written may not have had them: the page it is nearest to,
        // of those it may have started from, is taken as its starting point
        let mut stale = false;
        let mut start = wrote.clone();
        if !known.bases.is_empty() && text != wrote {
            let bases = std::mem::take(&mut known.bases);
            let words = |p: &str| p.split('\n').map(key).collect::<Vec<_>>().join("\n");
            let target: Vec<char> = words(&text).chars().collect();
            let near = |p: &str| super::difflib::ratio(&words(p).chars().collect::<Vec<_>>(), &target);
            let mut candidates = bases;
            candidates.push(wrote.clone());
            // the newest of equals
            let mut best = candidates.last().unwrap().clone();
            let mut best_r = near(&best);
            for c in candidates.iter().rev().skip(1) {
                let r = near(c);
                if r > best_r {
                    best = c.clone();
                    best_r = r;
                }
            }
            start = best;
            stale = start != wrote;
        }
        let new_md: Option<String> = if forced {
            None
        } else if stale {
            let mut joined = merge::merge3(&start, &wrote, &text, true);
            if joined.is_some() && mode == "ask" && !same_words(&start, &text) {
                joined = None;
            }
            match joined {
                None => {
                    let copy = self.save_obsidian_copy(rel).await?;
                    self.say(format!("Edit: {rel}: edited here and on the reMarkable while the two were apart; the reMarkable's text is kept, your Obsidian version is saved as {}", base_of(&copy)));
                    merge::merge(&md_base, &wrote, &text, true).map_err(|e| anyhow!(e))?
                }
                Some(j) => {
                    let m = merge::merge(&md_base, &wrote, &j, true).map_err(|e| anyhow!(e))?;
                    if !same_words(&j, &text) {
                        self.say(format!("Edit: {rel}: the reMarkable's page did not have Obsidian's last edit; {}", if m.is_some() { "both edits are kept" } else { "it is sent again" }));
                        if m.is_none() {
                            known.text = Some(text.clone());
                            known.fresh = Some(false);
                            known.md = Some(String::new());
                        }
                    }
                    m
                }
            }
        } else if last.is_none() {
            let m = merge::merge(&md_base, &wrote, &text, true).map_err(|e| anyhow!(e))?;
            if m.is_none() {
                known.text = Some(text.clone());
                known.fresh = Some(true);
            }
            m
        } else {
            merge::merge(&md_base, last.as_deref().unwrap(), &text, fresh).map_err(|e| anyhow!(e))?
        };

        if let Some(mut nm) = new_md.clone() {
            // edited on the reMarkable: applied to the note the notebook was in step with
            if md_now != md_base && !stale {
                let now_shown = rmtext::shown_text(&merge::remarkable_text(&md_now))?;
                let both = if mode != "ask" { merge::merge3(&wrote, &now_shown, &text, fresh) } else { None };
                match both {
                    Some(b) => {
                        nm = merge::merge(&md_now, &now_shown, &b, true).ok().flatten().unwrap_or(md_now.clone());
                        self.say(format!("Edit: {rel}: edited in both places, in different spots; both are kept"));
                    }
                    None => {
                        let copy = self.save_obsidian_copy(rel).await?;
                        self.say(format!("Edit: {rel}: edited in both places; the reMarkable's text is kept, your Obsidian version is saved as {}", base_of(&copy)));
                    }
                }
            }
            self.write_note(rel, &nm).await?;
            md_now = nm;
            self.say(format!("Edit: {rel}: the reMarkable's edits are in the note"));
            self.notes.text.insert(rel.to_string(), md_now.clone());
            let settled = same_words(&text, &rmtext::shown_text(&merge::remarkable_text(&md_now))?);
            let waiting = known.format_after.is_some() && known.tries.unwrap_or(0) < 6;
            known.text = Some(text.clone());
            known.fresh = Some(false);
            known.md = Some(if settled { sha1_hex(md_now.as_bytes()) } else { String::new() });
            known.tries = Some(if waiting { known.tries.unwrap_or(0) } else { 99 });
        }
        let resend = stale && new_md.is_some() && known.md.as_deref() == Some("");
        if new_md.is_none() || resend {
            if new_md.is_none() {
                if let Some(l) = &last {
                    if &text != l {
                        known.text = Some(text.clone());
                        known.fresh = Some(false);
                    } else if stamp_moved {
                        known.fresh = Some(false);
                    }
                }
            }
            if texts.len() == 1 && !pages.is_empty() {
                // what changed in Obsidian, or formatting not there yet, goes in steps
                let remarkable_md = merge::remarkable_text(&md_now);
                let want = rmtext::shown_text(&remarkable_md)?;
                let md_changed = known.md.as_deref() != Some(sha1_hex(md_now.as_bytes()).as_str());
                if text == want || !(md_changed || known.tries.unwrap_or(0) < 6) {
                    known.format_after = None;
                } else if md_changed || now() >= known.format_after.unwrap_or(0.0) {
                    let step = defer_formatting(&remarkable_md, &text);
                    let author = known.author.clone().unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
                    known.author = Some(author.clone());
                    let pushed = self.push_page(&node.id, &pages[0], &text, &step, &author, false).await;
                    let (summary, clock_was, clock_now) = match pushed {
                        Ok((s, a, b, _, _)) => (s, a, b),
                        Err(super::notebooks::PushError::Changed(e)) => bail!("waiting ({})", e.message),
                        Err(super::notebooks::PushError::Other(e)) => return Err(e),
                    };
                    known.tries = Some(if md_changed { 0 } else { known.tries.unwrap_or(0) + 1 });
                    known.format_after = Some(now() + FORMAT_DELAY);
                    if known.bases.is_empty() || Some(&text) != known.pushed.as_ref() {
                        known.bases = vec![text.clone()];
                        known.clock_from = Some(clock_was);
                    } else {
                        known.bases.push(text.clone());
                        let n = known.bases.len();
                        if n > 6 {
                            known.bases.drain(..n - 6);
                        }
                        if known.clock_from.is_none() {
                            known.clock_from = Some(clock_was);
                        }
                    }
                    known.clock_to = Some(clock_now);
                    known.clock_was = Some(clock_was);
                    known.clock_now = Some(clock_now);
                    known.pushed = Some(rmtext::shown_text(&step)?);
                    if let Some(s) = summary {
                        known.text = None;
                        known.fresh = Some(true);
                        self.say(format!("Edit: {rel}: sent to the reMarkable ({s}){}", if step != remarkable_md { "; bold and italic follow" } else { "" }));
                    }
                }
            }
            self.notes.text.insert(rel.to_string(), md_now.clone());
            known.md = Some(sha1_hex(md_now.as_bytes()));
        }
        known.seen = Some(stamp);
        let has_tag = Self::edit_tagged(&content);
        let tagged_before = known.tagged;
        if has_tag {
            known.tagged = true;
        }
        self.notes.insert(rel.to_string(), known);
        if back || (tagged_before && !has_tag) {
            self.make_pdf(rel, ink).await?;
        }
        Ok(())
    }

    /// Looks at every sent note's reMarkable copy: switches tagged PDFs to notebooks, keeps notebooks and notes in
    /// step, and switches back when the tag is removed.
    pub async fn edit_switch(&mut self) -> Result<()> {
        let rels: Vec<String> = self.notes.keys().cloned().collect();
        for rel in rels {
            let known = self.notes[&rel].clone();
            // archived or no longer synced: its copy is away on purpose, and nothing about it changes here
            if known.dropped || known.archived {
                continue;
            }
            let node = self.listing.docs.get(&known.path).cloned();
            if !self.exists(&rel) || node.is_none() {
                if known.notebook() && !self.listing.docs.contains_key(&known.path) {
                    let k = self.notes.get_mut(&rel).unwrap();
                    k.clear_edit();
                    k.hash = String::new();
                    self.notes.text.remove(&rel);
                    self.say(format!("Edit: {rel}: its notebook is gone from the reMarkable; the PDF will be sent again"));
                    self.save_state();
                }
                continue;
            }
            let node = node.unwrap();
            let res: Result<()> = async {
                if known.notebook() {
                    self.edit_sync(&rel, false).await
                } else if known.seen.as_deref() != Some(node.stamp.as_str()) {
                    let content = self.acc.content(&node.id).unwrap_or_default();
                    if let Some(k) = self.notes.get_mut(&rel) {
                        k.seen = Some(node.stamp.clone());
                    }
                    if Self::edit_tagged(&content) {
                        self.make_notebook(&rel, "tag").await?;
                    }
                    Ok(())
                } else {
                    Ok(())
                }
            }
            .await;
            if let Err(e) = res {
                let m = e.to_string();
                if m.starts_with("waiting") {
                    self.say(format!("Edit: {rel}: {m}"));
                } else {
                    self.say(format!("Edit: {rel}: ERROR {m}"));
                }
            }
            self.save_state();
        }
        Ok(())
    }

    /// Switches a sent note to a notebook or to its PDF. Returns (mode, message, changed): asking for what the note
    /// is already changes nothing, so a request sent twice does no harm. `to` is "notebook" or "pdf"; "toggle" (the
    /// other one, whichever it is now) is what tablet patches before the named form send.
    ///
    /// The new document has an id of its own. One id for both is not safe: the reMarkable joins a document's page
    /// list with its own copy when a sync brings a change, so a PDF's pages and a notebook's would end up in one
    /// document, and a copy that was written on waits in this server's archive under its id, from where the same
    /// notebook comes back.
    /// What a switch of the sent note would make of it, refused as `switch_note` refuses it: (the form it becomes,
    /// whether that changes anything).
    fn note_switch_want(&self, rel: &str, to: &str) -> Result<(&'static str, bool)> {
        let known = self.notes.get(rel).filter(|k| !k.dropped).ok_or_else(|| anyhow!("this note is not being sent to the reMarkable"))?;
        if !self.listing.docs.contains_key(&known.path) {
            bail!("the reMarkable does not have this note yet; try again after its next sync");
        }
        if !self.exists(rel) {
            bail!("the note is no longer in the vault");
        }
        if self.settings.paused {
            // a notebook made now would not be kept in step with its note
            bail!("syncing is paused; turn Pause everything off, then switch");
        }
        let is_notebook = known.notebook();
        let node = known.id.as_ref().and_then(|id| self.listing.by_id.get(id)).or_else(|| self.listing.docs.get(&known.path));
        let holds_notebook = node.is_some_and(|n| n.file_type == "notebook");
        let want = match to {
            "toggle" if is_notebook || holds_notebook => "pdf",
            "toggle" => "notebook",
            "notebook" => "notebook",
            "pdf" => "pdf",
            other => bail!("a note is switched to \"notebook\" or \"pdf\", not to \"{other}\""),
        };
        let changes = (want == "pdf" && (is_notebook || holds_notebook)) || (want == "notebook" && !is_notebook);
        Ok((want, changes))
    }

    /// What the reMarkable's menu asking to switch `id` would do, without doing it: None when the reMarkable has no
    /// such document, else (the form it becomes, whether that changes anything, what to say when it does not).
    /// Refused as the switch itself would refuse it.
    pub fn switch_ahead(&self, id: &str, to: &str) -> Result<Option<(String, bool, String)>> {
        // a form a switch took off first: it shares its place with the note's document, which the place would find
        if let Some((_, mode)) = self.switched_from(id) {
            return Ok(Some((mode.to_string(), false, "switched already; the reMarkable brings the new document at its next sync".to_string())));
        }
        if let Some(rel) = self.sent_for_doc(id) {
            let (want, changes) = self.note_switch_want(&rel, to)?;
            return Ok(Some((want.to_string(), changes, format!("already a {}", if want == "notebook" { "notebook" } else { "PDF" }))));
        }
        self.plain_switch_want(id, to)
    }

    pub async fn switch_note(&mut self, rel: &str, to: &str) -> Result<(String, String, bool)> {
        let (want, _) = self.note_switch_want(rel, to)?;
        let known = self.notes.get(rel).cloned().ok_or_else(|| anyhow!("this note is not being sent to the reMarkable"))?;
        let is_notebook = known.notebook();
        // what the reMarkable holds decides: a notebook whose record says PDF (one restored from an archive made
        // before notebooks kept their record) turns into the PDF of the note as it is now
        let node = known.id.as_ref().and_then(|id| self.listing.by_id.get(id)).cloned().or_else(|| self.listing.docs.get(&known.path).cloned());
        let holds_notebook = node.as_ref().is_some_and(|n| n.file_type == "notebook");
        const DONE: &str = "close the document; the reMarkable brings the new one at its next sync";
        if want == "pdf" && holds_notebook && !is_notebook {
            // drawn on, not merely holding pages: a notebook always has page files
            let ink = node.as_ref().is_some_and(|n| self.acc.files(&n.id).is_ok_and(|files| files.iter().any(|(name, raw)| name.ends_with(".rm") && rmtext::page_text(raw).is_ok_and(|x| x.1))));
            self.make_pdf(rel, ink).await?;
            self.acc.notify();
            self.save_state();
            return Ok((want.to_string(), DONE.into(), true));
        }
        let res = match (want, is_notebook) {
            ("notebook", false) => self.make_notebook(rel, "menu").await,
            ("pdf", true) => self.edit_sync(rel, true).await,
            _ => {
                return Ok((want.to_string(), format!("already a {}", if is_notebook { "notebook" } else { "PDF" }), false));
            }
        };
        self.acc.notify();
        self.save_state();
        res?;
        Ok((want.to_string(), DONE.into(), true))
    }

    /// The switch as the reMarkable's menu asks for it, by the held document's id: a sent note's, else any PDF or
    /// notebook's. None: the reMarkable has no such document. A document that a switch just replaced, still shown by a reMarkable that has not synced since, is
    /// answered by that switch: whatever the tap asked for, nothing more changes.
    pub async fn switch_document(&mut self, id: &str, to: &str) -> Result<Option<(String, String, bool)>> {
        // a form a switch took off first: it shares its place with the note's document, which the place would find
        if let Some((_, mode)) = self.switched_from(id) {
            return Ok(Some((mode.to_string(), "switched already; the reMarkable brings the new document at its next sync".to_string(), false)));
        }
        if let Some(rel) = self.sent_for_doc(id) {
            return Ok(Some(self.switch_note(&rel, to).await?));
        }
        // any other PDF or notebook
        self.switch_plain(id, to)
    }

    /// The sent note a switch took `id` off the reMarkable for, and what the note is now ("notebook" or "pdf"). A
    /// reMarkable that has not synced since still shows that document, and a tap on it asks for the switch again.
    pub fn switched_from(&self, id: &str) -> Option<(String, &'static str)> {
        // any form a switch took off, not only the last: a reMarkable that had not synced may still show an older one,
        // and it must never be switched as a document of its own
        let (rel, k) = self.notes.iter().find(|(_, k)| !k.dropped && k.id.as_deref() != Some(id) && (k.replaced.as_deref() == Some(id) || k.taken.iter().any(|t| t == id)))?;
        Some((rel.clone(), if k.notebook() { "notebook" } else { "pdf" }))
    }

    /// The documents on the reMarkable that this server converts itself: the sent notes, whose convert changes the
    /// note in the vault, and the documents a switch of this server's keeps the other form of. The reMarkable's own
    /// converter (rm-convert) leaves them to the server; any other document it converts itself.
    pub fn server_converted(&self) -> Vec<String> {
        let mut ids = std::collections::BTreeSet::new();
        for (_, k) in self.notes.iter().filter(|(_, k)| !k.dropped) {
            ids.extend(k.id.iter().chain(k.replaced.iter()).chain(k.taken.iter()).cloned());
        }
        for s in self.state.switched.values() {
            ids.extend([&s.id, &s.replaced].into_iter().chain(s.taken.iter()).cloned());
        }
        ids.remove("");
        ids.into_iter().collect()
    }

    /// The sent note behind a reMarkable document id.
    /// By the document's id first: two documents of one name in one folder (a PDF the reMarkable brought back beside
    /// the notebook that replaced it) share a path, and the path finds only one of them.
    pub fn sent_for_doc(&self, id: &str) -> Option<String> {
        if let Some((rel, _)) = self.notes.iter().find(|(_, k)| !k.dropped && k.id.as_deref() == Some(id)) {
            return Some(rel.clone());
        }
        let path = self.listing.path_of(id)?;
        self.notes.iter().find(|(_, k)| k.path == path).map(|(r, _)| r.clone())
    }

    // ---------------------------------------------------------------- handwriting back

    /// Takes a document written on off the reMarkable without losing anything: the whole document is kept with the
    /// note's record, from where a later switch brings it back. What was written on it is in the note's handwriting
    /// section already, or is drawn into it first.
    async fn put_away(&mut self, rel: &str, id: &str, notebook: bool) -> Result<String> {
        if self.settings.bring_back {
            if let Err(e) = self.show_ink(rel).await {
                self.say(format!("Ink: {rel}: its handwriting could not be drawn into the note before the switch ({e})"));
            }
        }
        let key = self.notes.get(rel).map(|k| k.key.clone()).ok_or_else(|| anyhow!("not sent"))?;
        let form = if notebook { "notebook" } else { "pdf" };
        let notes = &self.notes;
        self.acc.take_out(&mut self.listing, id, |data| notes.keep(&key, form, data))?;
        Ok(format!("{} is kept with the note", if notebook { "the notebook" } else { "the copy you wrote on" }))
    }

    /// A form kept with a note's record, as the .rmdoc it is kept in, with a file name for it.
    pub fn kept_file(&self, rel: &str, name: &str) -> Result<(String, Vec<u8>)> {
        let key = self.notes.get(rel).map(|k| k.key.clone()).ok_or_else(|| anyhow!("this note is not sent"))?;
        if !self.notes.kept_list(&key).iter().any(|k| k.0 == name) {
            bail!("nothing of that name is kept with this note");
        }
        let data = self.notes.kept(&key, name).ok_or_else(|| anyhow!("it cannot be read"))?;
        let stem: String = stem_of(rel).chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '_')).collect();
        Ok((format!("{} ({name}).rmdoc", if stem.is_empty() { "note" } else { stem.as_str() }), data))
    }

    /// A form kept with a note's record (as the record lists it: "notebook", "pdf", or an earlier one with its time)
    /// goes to this server's archive, where Restore puts it on the reMarkable as a document of its own. Returns the
    /// document's name.
    pub fn kept_to_archive(&mut self, rel: &str, name: &str) -> Result<String> {
        let key = self.notes.get(rel).map(|k| k.key.clone()).ok_or_else(|| anyhow!("this note is not sent"))?;
        if !self.notes.kept_list(&key).iter().any(|k| k.0 == name) {
            bail!("nothing of that name is kept with this note");
        }
        let data = self.notes.kept(&key, name).ok_or_else(|| anyhow!("it cannot be read"))?;
        let doc = self.acc.archive_kept(&mut self.listing, &data)?;
        self.notes.drop_kept(&key, name);
        self.say(format!("Archive: {rel}: \"{doc}\", kept with the note, is in this server's archive now"));
        Ok(doc)
    }

    /// Draws what is written on one form of a note's document into `dir`: a notebook's pages as images, a PDF as
    /// the PDF with the handwriting on it. Returns the pages written on and the files, a notebook's in page order.
    async fn draw_ink(&mut self, dir: &str, id: &str, form: &str) -> Result<(Vec<usize>, Vec<String>)> {
        let content = self.acc.content(id)?;
        let files = self.acc.files(id)?;
        let drawn = |pid: &str| files.get(&format!("{id}/{pid}.rm")).is_some_and(|raw| rmtext::page_text(raw).map(|x| x.1).unwrap_or(false));
        if form != "notebook" {
            let pages: Vec<usize> = pdf_pages(&content).into_iter().enumerate().filter(|(_, (pid, _))| drawn(pid)).map(|(n, _)| n + 1).collect();
            if pages.is_empty() {
                return Ok((pages, vec![]));
            }
            let path = format!("{dir}/{INK_PDF}");
            let pdf = super::engine::heavy(|| self.acc.pdf_with_ink(id))?;
            self.write(&path, &pdf).await?;
            return Ok((pages, vec![path]));
        }
        let paper = {
            let side = |k: &str| content.get(k).and_then(|v| v.as_f64()).filter(|v| *v >= 200.0);
            side("customZoomPageWidth").zip(side("customZoomPageHeight")).map(|(w, h)| rmapi::export::Paper::of(w, h))
        };
        let mut images: Vec<(usize, String, String)> = Vec::new();
        for (n, (pid, template)) in page_order(&content).into_iter().enumerate() {
            if !drawn(&pid) {
                continue;
            }
            if let Some(raw) = files.get(&format!("{id}/{pid}.rm")) {
                let (svg, _) = super::engine::heavy(|| super::svg::page_svg(Some(raw), &template, paper))?;
                images.push((n + 1, format!("{dir}/Notebook page {:02}.svg", n + 1), svg));
            }
        }
        let mut out = Vec::new();
        for (_, path, svg) in &images {
            self.write(path, svg.as_bytes()).await?;
            out.push(path.clone());
        }
        Ok((images.into_iter().map(|i| i.0).collect(), out))
    }

    /// Brings one note's handwriting section up to date: what is written on its reMarkable document, in the form it
    /// has there, drawn into the note's own folder under reMarkable/Ink and shown at the end of the note. The
    /// handwriting of the form that was put away at the last switch stays in the section beside it.
    pub async fn show_ink(&mut self, rel: &str) -> Result<()> {
        self.show_ink_with(rel, false).await
    }

    /// `now`: the section is written in this pass also when the note was changed a moment ago (by the server itself).
    pub async fn show_ink_with(&mut self, rel: &str, now: bool) -> Result<()> {
        let Some(k) = self.notes.get(rel).cloned() else { return Ok(()) };
        if k.dropped || k.path.is_empty() || !self.exists(rel) {
            return Ok(());
        }
        let dir = ink_dir(rel);
        let before = self.state.shown.get(&k.key).cloned().unwrap_or_default();
        let mut shown = before.clone();
        let node = k.id.as_ref().and_then(|id| self.listing.by_id.get(id)).filter(|n| n.parent != super::account::TRASH).cloned().or_else(|| self.listing.docs.get(&k.path).cloned());
        let node = node.filter(|n| matches!(n.file_type.as_str(), "notebook" | "pdf") && (n.file_type == "notebook") == k.notebook());
        let live = node.as_ref().map(|n| n.file_type.clone());
        if let Some(node) = node {
            let form = node.file_type.clone();
            let look = format!("{} {}", node.id, node.stamp);
            let have = shown.forms.get(&form).cloned();
            let fresh = shown.v == INK_VERSION && shown.looked.get(&form) == Some(&look) && have.as_ref().is_none_or(|f| f.files.iter().all(|x| self.exists(x)));
            if !fresh {
                let (pages, files) = self.draw_ink(&dir, &node.id, &form).await?;
                if !pages.is_empty() {
                    for f in have.iter().flat_map(|h| h.files.iter()).filter(|f| !files.contains(f) && self.exists(f)).cloned().collect::<Vec<_>>() {
                        self.delete(&f).await?;
                    }
                    let mut entry = FormInk { id: node.id.clone(), pages, files, ..Default::default() };
                    if form == "pdf" {
                        Box::pin(self.mark_moved(rel, &k.hash, have.clone().unwrap_or_default(), &mut entry)).await;
                    }
                    shown.forms.insert(form.clone(), entry);
                    self.say(format!("Ink: {rel}: handwriting brought into the note"));
                } else if let Some(h) = have.filter(|h| h.id == node.id) {
                    // this document's handwriting was erased. What an earlier document of this form held (one put
                    // away at a switch) stays until this one is written on.
                    for f in h.files.iter().filter(|f| self.exists(f)).cloned().collect::<Vec<_>>() {
                        self.delete(&f).await?;
                    }
                    shown.forms.remove(&form);
                    self.say(format!("Ink: {rel}: no handwriting left on the reMarkable, it is taken out of the note"));
                }
                shown.looked.insert(form, look);
            }
        }
        shown.v = INK_VERSION;
        let want = inknote::section(&section_forms(&shown, live.as_deref()));
        let mtime = self.index.get(rel).map(|e| e.mtime).unwrap_or(0);
        if now || shown != before || mtime != before.mtime {
            if !now && mtime != before.mtime && self.age(rel) < SEND_SETTLE {
                // the note is being written in right now: its section waits for a later pass
                shown.mtime = before.mtime;
            } else {
                let text = self.read_text(rel).await?;
                let (body, has) = inknote::split(&text);
                if !inknote::same(&has, &want) {
                    if !want.is_empty() && inknote::stray_marker(&text) {
                        self.say(format!("Ink: {rel}: a handwriting section in it was changed by hand, so it is left as your text; the handwriting is written at the end of the note"));
                    }
                    self.write(rel, inknote::join(&body, &want).as_bytes()).await?;
                }
                shown.mtime = self.index.get(rel).map(|e| e.mtime).unwrap_or(0);
            }
        }
        self.state.shown.insert(k.key.clone(), shown);
        Ok(())
    }

    /// Every sent note's handwriting, into its note. What was drawn for a note that is no longer kept in step is
    /// taken away.
    pub async fn ink_back(&mut self) -> Result<()> {
        for rel in self.notes.keys().cloned().collect::<Vec<_>>() {
            if let Err(e) = self.show_ink(&rel).await {
                self.say(format!("Ink: {rel}: ERROR {e}"));
            }
            self.save_state();
        }
        let kept: Vec<String> = self.notes.values().map(|k| k.key.clone()).collect();
        for key in self.state.shown.keys().filter(|k| !kept.contains(k)).cloned().collect::<Vec<_>>() {
            // The drawings of the document that was on the reMarkable go: they are drawn from it, and it is kept
            // when it is written on. Those of earlier documents stay in the vault, where they are the only copy
            // that can be looked at. A note still there without a record shows what stays, and nothing else.
            let mut gone = self.state.shown.get(&key).cloned().unwrap_or_default();
            let dir = gone.forms.values().flat_map(|f| f.files.iter()).next().map(|f| parent_of(f).to_string());
            let res: Result<()> = async {
                for name in ["notebook", "pdf"] {
                    let Some(form) = gone.forms.get(name).filter(|f| f.label.is_empty()).cloned() else { continue };
                    for f in form.files.iter().filter(|f| self.exists(f)).cloned().collect::<Vec<_>>() {
                        self.delete(&f).await?;
                    }
                    gone.forms.remove(name);
                }
                gone.forms.retain(|_, f| f.files.iter().any(|x| self.exists(x)));
                let note = dir.as_ref().and_then(|d| d.strip_prefix(&format!("{INK_DIR}/"))).map(|d| format!("{d}.md"));
                if let Some(note) = note.filter(|n| self.exists(n) && !self.notes.contains_key(n)) {
                    let text = self.read_text(&note).await?;
                    let (body, has) = inknote::split(&text);
                    let want = inknote::section(&section_forms(&gone, None));
                    if !has.is_empty() && !inknote::same(&has, &want) {
                        self.write(&note, inknote::join(&body, &want).as_bytes()).await?;
                    }
                }
                Ok(())
            }
            .await;
            if let Err(e) = res {
                // tried again at the next pass
                self.say(format!("Ink: {}: ERROR {e}", dir.unwrap_or_default()));
                continue;
            }
            let left: usize = gone.forms.values().map(|f| f.files.len()).sum();
            if left > 0 {
                self.say(format!("Ink: {}: its note is no longer kept in step; the {left} drawing(s) of earlier documents stay in the vault", dir.unwrap_or_default()));
            }
            self.state.shown.remove(&key);
            self.save_state();
        }
        Ok(())
    }
}

/// What a note's section shows, in its order: the form on the reMarkable first (`live`), then the other, then what
/// earlier documents held.
fn section_forms(shown: &super::state::NoteInk, live: Option<&str>) -> Vec<inknote::Shown> {
    let mut forms: Vec<inknote::Shown> = Vec::new();
    let earlier: Vec<String> = shown.forms.keys().filter(|k| !matches!(k.as_str(), "notebook" | "pdf")).cloned().collect();
    for form in live.into_iter().chain(["notebook", "pdf"]).chain(earlier.iter().map(String::as_str)) {
        if forms.iter().any(|f| f.form == form) {
            continue;
        }
        if let Some(f) = shown.forms.get(form) {
            // one PDF shows its pages by number; images are one file a page
            let one_pdf = f.files.len() == 1 && f.files[0].ends_with(".pdf");
            let pages = match one_pdf {
                true => f.pages.iter().map(|n| (*n, format!("{}#page={n}", f.files[0]))).collect(),
                false => f.pages.iter().cloned().zip(f.files.iter().cloned()).collect(),
            };
            forms.push(inknote::Shown { form: form.to_string(), label: f.label.clone(), pages, moved: f.moved.clone() });
        }
    }
    forms
}

/// Where the files a note's handwriting section shows are kept: a folder of the note's own under reMarkable/Ink,
/// named as the note is in the vault.
pub fn ink_dir(rel: &str) -> String {
    format!("{INK_DIR}/{}", rel.strip_suffix(".md").unwrap_or(rel))
}
