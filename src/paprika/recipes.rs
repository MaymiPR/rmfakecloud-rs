//! Paprika's recipes on the reMarkable, read only: the recipes, their categories and cookbooks, kept in
//! `recipes.json` beside `state.json`, and each recipe's photo as small greyscale PNGs in `photos/`. Nothing here
//! writes to Paprika.
//!
//! Paprika lists only `{uid, hash}` for every recipe and gives each one by its own request, so a read fetches only the
//! recipes whose hash changed, a batch at a time, and keeps each one on disk as it comes: a read that stops goes on
//! where it stopped. What the app draws (the library's rows, a recipe's ingredients and steps) is made here, so the
//! app on the reMarkable only lays it out.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// The change counters of Paprika's status that say the recipes, categories or cookbooks changed.
pub const STATUS_KEYS: [&str; 3] = ["recipes", "categories", "cookbooks"];
/// Recipes fetched in one check; the next check follows a few seconds later while some are left.
pub const BATCH: usize = 40;
/// After a failed read the recipes are left alone this long (seconds); the lists go on as before.
const RETRY: f64 = 600.0;
/// The photo sizes kept: the library's rows and the recipe's header (the longer side, in pixels).
pub const SIZES: [(&str, u32); 2] = [("s", 160), ("l", 480)];
/// The name Paprika gives the cookbook a recipe without `cookbook_uid` is in.
const DEFAULT_COOKBOOK: &str = "My Cookbook";

use super::model::s;

/// What is crossed off and highlighted on a recipe; kept here only, never sent to Paprika.
#[derive(Default, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Marks {
    #[serde(default)]
    pub crossed: BTreeSet<usize>,
    #[serde(default)]
    pub step: Option<usize>,
}

#[derive(Default, Serialize, Deserialize)]
pub struct Data {
    /// every recipe read, by uid, as Paprika gave it
    #[serde(default)]
    recipes: BTreeMap<String, Value>,
    #[serde(default)]
    categories: Vec<Value>,
    #[serde(default)]
    cookbooks: Vec<Value>,
    /// Paprika's index at the last read: uid to hash; a recipe whose kept hash differs is fetched again
    #[serde(default)]
    index: BTreeMap<String, String>,
    /// the counters of `STATUS_KEYS` when the index was read; None before the first read
    #[serde(default)]
    seen: Option<Vec<Value>>,
    /// the photo each recipe's kept PNGs were made from: uid to `photo_hash`
    #[serde(default)]
    photos: BTreeMap<String, String>,
    #[serde(default)]
    marks: BTreeMap<String, Marks>,
}

pub struct Library {
    file: PathBuf,
    dir: PathBuf,
    pub data: Data,
    /// counts the changes of the library since the server started, so the app knows when to read it again
    pub generation: u64,
    /// when the last read failed, and why
    pub failed: Option<(f64, String)>,
    /// when the index was last read (since the server started)
    indexed_at: f64,
}

impl Library {
    /// The library kept in `dir`; an empty one when there is none or it cannot be read.
    pub fn load(dir: &Path) -> Library {
        let file = dir.join("recipes.json");
        let data = crate::kept::load_or_default(&file);
        Library { file, dir: dir.to_path_buf(), data, generation: 1, failed: None, indexed_at: 0.0 }
    }

    pub fn save(&self) {
        let res = std::fs::create_dir_all(&self.dir).map_err(anyhow::Error::from).and_then(|_| crate::storage::write_atomic(&self.file, &serde_json::to_vec(&self.data).unwrap_or_default()));
        if let Err(e) = res {
            tracing::warn!("paprika: the recipes could not be written to {}: {e}", self.file.display());
        }
    }

    fn photo_path(&self, uid: &str, size: &str) -> PathBuf {
        // a uid is Paprika's upper-case UUID; anything else in it never reaches the file name
        let safe: String = uid.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').collect();
        self.dir.join("photos").join(format!("{safe}-{size}.png"))
    }

    pub fn counters(status: &Value) -> Vec<Value> {
        STATUS_KEYS.iter().map(|k| status[*k].clone()).collect()
    }

    /// Whether Paprika's index must be read again: never read, a counter moved, or not read for six hours (in case
    /// Paprika's status has no counter for the recipes). Not for a while after a failure.
    pub fn index_due(&self, status: &Value, t: f64) -> bool {
        if self.recently_failed(t) {
            return false;
        }
        self.data.seen.as_ref() != Some(&Self::counters(status)) || t - self.indexed_at > 6.0 * 3600.0
    }

    pub fn recently_failed(&self, t: f64) -> bool {
        self.failed.as_ref().is_some_and(|(at, _)| t - at < RETRY)
    }

    /// The recipes of the index not kept yet, or kept with another hash.
    pub fn todo(&self, limit: usize) -> Vec<String> {
        self.data.index.iter().filter(|(uid, hash)| self.data.recipes.get(*uid).is_none_or(|r| s(r, "hash") != hash.as_str())).map(|(uid, _)| uid.clone()).take(limit).collect()
    }

    /// Whether a read is under way: recipes of the index are still to be fetched.
    pub fn reading(&self) -> bool {
        self.failed.is_none() && !self.todo(1).is_empty()
    }

    /// A new index with the categories and cookbooks read with it. Recipes gone from it are dropped with their photos
    /// and marks.
    pub fn set_index(&mut self, status: &Value, categories: Vec<Value>, cookbooks: Vec<Value>, index: &[Value], t: f64) {
        self.indexed_at = t;
        self.data.index = index.iter().filter(|r| !s(r, "uid").is_empty()).map(|r| (s(r, "uid").to_string(), s(r, "hash").to_string())).collect();
        let gone: Vec<String> = self.data.recipes.keys().filter(|u| !self.data.index.contains_key(*u)).cloned().collect();
        for uid in gone {
            self.data.recipes.remove(&uid);
            self.data.marks.remove(&uid);
            self.drop_photos(&uid);
        }
        self.data.categories = categories.into_iter().filter(|c| c.get("deleted") != Some(&Value::Bool(true))).collect();
        self.data.cookbooks = cookbooks.into_iter().filter(|c| c.get("deleted") != Some(&Value::Bool(true))).collect();
        self.data.seen = Some(Self::counters(status));
        self.failed = None;
        self.generation += 1;
    }

    fn drop_photos(&mut self, uid: &str) {
        for (size, _) in SIZES {
            let _ = std::fs::remove_file(self.photo_path(uid, size));
        }
        self.data.photos.remove(uid);
    }

    /// Whether this recipe's photo must be made: it has one, and not the one the kept PNGs were made from.
    pub fn photo_due(&self, recipe: &Value) -> Option<String> {
        let url = s(recipe, "photo_url");
        let key = if s(recipe, "photo_hash").is_empty() { s(recipe, "photo") } else { s(recipe, "photo_hash") };
        (!url.is_empty() && !key.is_empty() && self.data.photos.get(s(recipe, "uid")).map(String::as_str) != Some(key)).then(|| url.to_string())
    }

    /// A fetched recipe, with its photo's PNGs when they were made. A recipe that lost its photo loses the PNGs.
    pub fn put(&mut self, mut recipe: Value, photo: Option<Vec<(&'static str, Vec<u8>)>>) {
        let uid = s(&recipe, "uid").to_string();
        if uid.is_empty() {
            return;
        }
        let key = if s(&recipe, "photo_hash").is_empty() { s(&recipe, "photo") } else { s(&recipe, "photo_hash") }.to_string();
        if let Some(pngs) = photo {
            let _ = std::fs::create_dir_all(self.dir.join("photos"));
            let mut ok = true;
            for (size, png) in pngs {
                ok &= crate::storage::write_atomic(&self.photo_path(&uid, size), &png).is_ok();
            }
            if ok {
                self.data.photos.insert(uid.clone(), key);
            }
        } else if s(&recipe, "photo_url").is_empty() {
            self.drop_photos(&uid);
        }
        // the signed address expires within hours: it is asked for again with the recipe, never kept
        if let Some(o) = recipe.as_object_mut() {
            o.remove("photo_url");
        }
        self.data.recipes.insert(uid, recipe);
        self.generation += 1;
    }

    /// The uids of the categories there are.
    pub fn category_uids(&self) -> Vec<String> {
        self.data.categories.iter().map(|c| s(c, "uid").to_string()).collect()
    }

    /// Keeps a recipe the server has just saved to Paprika, with its new hash, so it is not read again for nothing.
    /// Its photos stay.
    pub fn edited(&mut self, recipe: Value) {
        let (uid, hash) = (s(&recipe, "uid").to_string(), s(&recipe, "hash").to_string());
        self.data.index.insert(uid, hash);
        self.put(recipe, None);
        self.save();
    }

    /// A kept photo as PNG bytes.
    pub fn photo(&self, uid: &str, size: &str) -> Option<Vec<u8>> {
        if !self.data.photos.contains_key(uid) {
            return None;
        }
        std::fs::read(self.photo_path(uid, size)).ok()
    }

    fn category_names(&self, recipe: &Value) -> Vec<String> {
        let by_uid: BTreeMap<&str, &str> = self.data.categories.iter().map(|c| (s(c, "uid"), s(c, "name"))).collect();
        recipe.get("categories").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(|c| by_uid.get(c).map(|n| n.to_string()).unwrap_or_else(|| c.to_string())).filter(|c| !c.is_empty()).collect()
    }

    fn cookbook_name(&self, recipe: &Value) -> String {
        let uid = s(recipe, "cookbook_uid");
        self.data.cookbooks.iter().find(|c| !uid.is_empty() && s(c, "uid") == uid).map(|c| s(c, "name").to_string()).filter(|n| !n.is_empty()).unwrap_or_else(|| DEFAULT_COOKBOOK.to_string())
    }

    /// The categories as the side menu lists them: Paprika's order, each under its parent.
    fn category_tree(&self) -> Vec<Value> {
        let mut cats: Vec<&Value> = self.data.categories.iter().collect();
        cats.sort_by(|a, b| a["order_flag"].as_i64().unwrap_or(0).cmp(&b["order_flag"].as_i64().unwrap_or(0)).then_with(|| fold(s(a, "name")).cmp(&fold(s(b, "name")))));
        let uids: BTreeSet<&str> = cats.iter().map(|c| s(c, "uid")).collect();
        let mut out = Vec::new();
        fn walk<'a>(cats: &[&'a Value], parent: &str, depth: usize, out: &mut Vec<Value>, seen: &mut BTreeSet<&'a str>) {
            for c in cats.iter().filter(|c| s(c, "parent_uid") == parent) {
                if depth > 8 || !seen.insert(s(c, "uid")) {
                    continue;
                }
                out.push(json!({"uid": s(c, "uid"), "name": s(c, "name"), "depth": depth}));
                walk(cats, s(c, "uid"), depth + 1, out, seen);
            }
        }
        let mut seen = BTreeSet::new();
        // the top: no parent, or a parent that is not there
        let tops: Vec<&Value> = cats.iter().filter(|c| s(c, "parent_uid").is_empty() || !uids.contains(s(c, "parent_uid"))).copied().collect();
        for t in tops {
            if seen.insert(s(t, "uid")) {
                out.push(json!({"uid": s(t, "uid"), "name": s(t, "name"), "depth": 0}));
                walk(&cats, s(t, "uid"), 1, &mut out, &mut seen);
            }
        }
        out
    }

    /// The library as the app lists it. `view`: all, recent, top, favorites, uncategorized or `category:<uid>`;
    /// `sort`: name, rating, recent or one of the times (empty: the view's own order); `query`: every word must be
    /// found, in part of a word, without regard to case or accents; `cookbook`: a cookbook's uid, empty for all.
    pub fn list(&self, view: &str, sort: &str, query: &str, cookbook: &str) -> Value {
        let words: Vec<String> = fold(query).split_whitespace().map(str::to_string).collect();
        let category = view.strip_prefix("category:");
        // a category and the ones under it
        let wanted: BTreeSet<String> = match category {
            Some(c) => {
                let mut set = BTreeSet::from([c.to_string()]);
                loop {
                    let more: Vec<String> = self.data.categories.iter().filter(|x| set.contains(s(x, "parent_uid")) && !set.contains(s(x, "uid"))).map(|x| s(x, "uid").to_string()).collect();
                    if more.is_empty() {
                        break;
                    }
                    set.extend(more);
                }
                set
            }
            None => BTreeSet::new(),
        };
        let names_of: BTreeMap<&str, &str> = self.data.categories.iter().map(|c| (s(c, "uid"), s(c, "name"))).collect();
        let mut rows: Vec<&Value> = self
            .data
            .recipes
            .values()
            .filter(|r| r.get("in_trash") != Some(&Value::Bool(true)))
            .filter(|r| cookbook.is_empty() || s(r, "cookbook_uid") == cookbook)
            .filter(|r| {
                let cats: Vec<&str> = r.get("categories").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect();
                match view {
                    "favorites" => r.get("on_favorites") == Some(&Value::Bool(true)),
                    "pinned" => r.get("is_pinned") == Some(&Value::Bool(true)),
                    "top" => r["rating"].as_i64().unwrap_or(0) > 0,
                    "uncategorized" => cats.is_empty(),
                    _ if category.is_some() => cats.iter().any(|c| wanted.contains(*c) || wanted.iter().any(|w| names_of.get(w.as_str()) == Some(c))),
                    _ => true,
                }
            })
            .filter(|r| {
                if words.is_empty() {
                    return true;
                }
                let hay = fold(&[s(r, "name"), s(r, "ingredients"), s(r, "directions"), s(r, "description"), s(r, "notes"), s(r, "source"), &self.category_names(r).join(" ")].join("\n"));
                words.iter().all(|w| hay.contains(w.as_str()))
            })
            .collect();
        let order = if sort.is_empty() {
            match view {
                "recent" => "recent",
                "top" => "rating",
                _ => "name",
            }
        } else {
            sort
        };
        let by_name = |a: &&Value, b: &&Value| fold(s(a, "name")).cmp(&fold(s(b, "name")));
        match order {
            "rating" => rows.sort_by(|a, b| b["rating"].as_i64().unwrap_or(0).cmp(&a["rating"].as_i64().unwrap_or(0)).then_with(|| by_name(a, b))),
            "recent" => rows.sort_by(|a, b| s(b, "created").cmp(s(a, "created")).then_with(|| by_name(a, b))),
            "prep" | "cook" | "total" => {
                let key = format!("{order}_time");
                rows.sort_by(|a, b| minutes(s(a, &key)).unwrap_or(u32::MAX).cmp(&minutes(s(b, &key)).unwrap_or(u32::MAX)).then_with(|| by_name(a, b)))
            }
            _ => rows.sort_by(by_name),
        }
        let recipes: Vec<Value> = rows
            .iter()
            .map(|r| {
                let cats = self.category_names(r);
                json!({
                    "uid": s(r, "uid"), "name": s(r, "name"), "rating": r["rating"].as_i64().unwrap_or(0).clamp(0, 5),
                    "category": if cats.is_empty() { "Uncategorized".to_string() } else { cats.join(", ") },
                    "photo": self.data.photos.contains_key(s(r, "uid")),
                })
            })
            .collect();
        json!({
            "ok": true, "version": self.generation, "count": recipes.len(), "recipes": recipes,
            "categories": self.category_tree(),
            "cookbooks": self.data.cookbooks.iter().map(|c| json!({"uid": s(c, "uid"), "name": s(c, "name")})).collect::<Vec<_>>(),
            "reading": self.reading(), "error": self.failed.as_ref().map(|(_, e)| e.clone()),
        })
    }

    /// One recipe as the app shows it, its ingredients scaled by `factor` and shown in `units` ("us", "metric", or
    /// empty for the recipe's own).
    pub fn detail(&self, uid: &str, factor: f64, units: &str) -> Option<Value> {
        let r = self.data.recipes.get(uid)?;
        let cats = self.category_names(r);
        let ingredients: Vec<Value> = lines(&plain(s(r, "ingredients")))
            .into_iter()
            .map(|l| match heading(&l) {
                // "line": the line as Paprika has it, which an edit of it names
                Some(h) => json!({"heading": true, "qty": "", "text": h, "line": l}),
                None => {
                    let (qty, rest) = quantity(&l);
                    let (qty, rest) = super::scale::apply(&qty, &rest, factor, units);
                    json!({"heading": false, "qty": qty, "text": rest, "line": l})
                }
            })
            .collect();
        // for cooking: each step's durations (timers) and the ingredients it names
        let named: Vec<(bool, String)> = ingredients.iter().map(|g| (g["heading"] == true, g["text"].as_str().unwrap_or("").to_string())).collect();
        let steps: Vec<Value> = paragraphs(&plain(s(r, "directions")))
            .into_iter()
            .map(|p| match heading(&p) {
                Some(h) => json!({"heading": true, "text": h, "pieces": [{"text": h}], "uses": []}),
                None => json!({"heading": false, "pieces": super::cook::pieces(&p), "uses": super::cook::uses(&named, &p), "text": p}),
            })
            .collect();
        let source = host(s(r, "source_url")).unwrap_or_else(|| s(r, "source").trim().to_string());
        Some(json!({
            "ok": true, "uid": uid, "name": s(r, "name"), "rating": r["rating"].as_i64().unwrap_or(0).clamp(0, 5),
            "favorite": r.get("on_favorites") == Some(&Value::Bool(true)), "pinned": r.get("is_pinned") == Some(&Value::Bool(true)),
            "categoryUids": r["categories"].as_array().cloned().unwrap_or_default(),
            "cookbook": self.cookbook_name(r), "categories": if cats.is_empty() { vec!["Uncategorized".to_string()] } else { cats },
            "prep": s(r, "prep_time").trim(), "cook": s(r, "cook_time").trim(), "total": s(r, "total_time").trim(),
            "servings": scaled_servings(&plain(s(r, "servings")), factor), "scale": factor, "units": units, "difficulty": plain(s(r, "difficulty")), "source": source,
            "description": plain(s(r, "description")), "notes": plain(s(r, "notes")), "nutrition": plain(s(r, "nutritional_info")),
            "ingredients": ingredients, "steps": steps,
            "photo": self.data.photos.contains_key(uid),
            "marks": self.marks(uid),
        }))
    }

    /// A recipe's name and its ingredient lines for the grocery list, scaled and converted as the app shows them:
    /// (index of the line among the ingredients, the line as it goes on the list, the ingredient's name).
    pub fn grocery_lines(&self, uid: &str, factor: f64, units: &str) -> Option<(String, Vec<GroceryLine>)> {
        let r = self.data.recipes.get(uid)?;
        let lines = lines(&plain(s(r, "ingredients")))
            .into_iter()
            .enumerate()
            .filter(|(_, l)| heading(l).is_none())
            .map(|(i, l)| {
                let (qty, rest) = quantity(&l);
                let (qty, rest) = super::scale::apply(&qty, &rest, factor, units);
                (i, format!("{qty} {rest}").trim().to_string(), super::scale::ingredient(&rest).to_lowercase())
            })
            .collect();
        Some((s(r, "name").to_string(), lines))
    }

    pub fn marks(&self, uid: &str) -> Value {
        let m = self.data.marks.get(uid).cloned().unwrap_or_default();
        json!({"crossed": m.crossed, "step": m.step})
    }

    /// Crosses an ingredient off or on, or highlights a step (the same step again: none). None for an unknown recipe.
    pub fn mark(&mut self, uid: &str, ingredient: Option<usize>, step: Option<usize>) -> Option<Value> {
        self.data.recipes.get(uid)?;
        let m = self.data.marks.entry(uid.to_string()).or_default();
        if let Some(i) = ingredient.filter(|i| *i < 1000) {
            if !m.crossed.remove(&i) {
                m.crossed.insert(i);
            }
        }
        if let Some(i) = step.filter(|i| *i < 1000) {
            m.step = if m.step == Some(i) { None } else { Some(i) };
        }
        if *m == Marks::default() {
            self.data.marks.remove(uid);
        }
        Some(self.marks(uid))
    }
}

/// One ingredient line for the grocery list: its index among the ingredients, the line, the ingredient's name.
pub type GroceryLine = (usize, String, String);

/// Servings times the scale: the number at the start changes ("4 servings" by 1.5 is "6 servings").
fn scaled_servings(text: &str, factor: f64) -> String {
    if factor == 1.0 {
        return text.to_string();
    }
    let digits: String = text.chars().take_while(|c| c.is_ascii_digit()).collect();
    match digits.parse::<f64>() {
        Ok(n) => {
            let v = n * factor;
            let v = if (v - v.round()).abs() < 0.05 { format!("{}", v.round()) } else { format!("{:.1}", v) };
            format!("{v}{}", &text[digits.len()..])
        }
        Err(_) => text.to_string(),
    }
}

/// Lower case without accents, for search and sorting.
pub fn fold(text: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    text.nfd().filter(|c| !unicode_normalization::char::is_combining_mark(*c)).collect::<String>().to_lowercase()
}

/// A time as Paprika's apps write it ("15 min", "1 hr 5 min", "1 hour 20 minutes", "45") in minutes.
pub fn minutes(text: &str) -> Option<u32> {
    let t = text.to_lowercase();
    let mut total = 0u32;
    let mut found = false;
    let mut number: Option<u32> = None;
    for word in t.split(|c: char| c.is_whitespace() || c == ',').filter(|w| !w.is_empty()) {
        let digits: String = word.chars().take_while(char::is_ascii_digit).collect();
        let unit: String = word.chars().skip_while(char::is_ascii_digit).collect();
        if !digits.is_empty() {
            number = digits.parse().ok();
        }
        let unit = if unit.is_empty() { continue } else { unit };
        if let Some(n) = number.take() {
            if unit.starts_with('h') {
                total += n * 60;
                found = true;
            } else if unit.starts_with('m') {
                total += n;
                found = true;
            }
        }
    }
    match (found, number) {
        (true, _) => Some(total),
        (false, Some(n)) => Some(n),
        _ => None,
    }
}

/// Text without markup: HTML tags (imported recipes keep `<p>` and the like), the entities and Markdown's emphasis.
pub fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text.replace("\r\n", "\n");
    // tags that end a line, then every other tag
    while let Some(open) = rest.find('<') {
        let Some(len) = rest[open..].find('>') else { break };
        let tag = rest[open + 1..open + len].trim().to_ascii_lowercase();
        let name: String = tag.trim_start_matches('/').chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
        // a "<" that starts no tag ("< 5 minutes") stays
        if name.is_empty() || !tag.starts_with(|c: char| c.is_ascii_alphabetic() || c == '/') {
            out.push_str(&rest[..open + 1]);
            rest = rest[open + 1..].to_string();
            continue;
        }
        out.push_str(&rest[..open]);
        match name.as_str() {
            "br" => out.push('\n'),
            "p" | "div" | "h1" | "h2" | "h3" | "h4" | "ul" | "ol" if tag.starts_with('/') => out.push_str("\n\n"),
            "li" if !tag.starts_with('/') => out.push_str("\n• "),
            _ => {}
        }
        rest = rest[open + len + 1..].to_string();
    }
    out.push_str(&rest);
    let out = out.replace("&nbsp;", " ").replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&#39;", "'").replace("&apos;", "'").replace("&amp;", "&");
    let out = out.replace("**", "").replace("__", "");
    // at most one empty line in a row, no spaces at the ends of lines
    let mut lines_out: Vec<&str> = Vec::new();
    for l in out.lines().map(str::trim) {
        if l.is_empty() && lines_out.last().is_none_or(|p| p.is_empty()) {
            continue;
        }
        lines_out.push(l);
    }
    while lines_out.last().is_some_and(|l| l.is_empty()) {
        lines_out.pop();
    }
    lines_out.join("\n")
}

fn lines(text: &str) -> Vec<String> {
    text.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_string).collect()
}

/// The steps: the paragraphs, or the lines when the directions have no empty line.
fn paragraphs(text: &str) -> Vec<String> {
    let paras: Vec<String> = text.split("\n\n").map(|p| p.split('\n').map(str::trim).collect::<Vec<_>>().join(" ").trim().to_string()).filter(|p| !p.is_empty()).collect();
    if paras.len() == 1 && text.contains('\n') {
        return lines(text);
    }
    paras
}

/// A section heading: a line ending in ":" (Paprika's rule) or a Markdown heading. Its text, without either mark.
fn heading(line: &str) -> Option<String> {
    if let Some(h) = line.strip_prefix('#') {
        return Some(h.trim_start_matches('#').trim().to_string());
    }
    (line.ends_with(':') && line.len() > 1).then(|| line.trim_end_matches(':').trim().to_string())
}

/// The quantity at the start of an ingredient line ("1 1/4", "1 ¼", "2-3", "½"), shown in bold, and the rest.
fn quantity(line: &str) -> (String, String) {
    const FRACTIONS: &str = "¼½¾⅓⅔⅛⅜⅝⅞⅕⅖⅗⅘⅙⅚⅐⅑⅒";
    let numeric = |c: char| c.is_ascii_digit() || FRACTIONS.contains(c) || "/⁄.,-–".contains(c);
    let mut end = 0;
    for (i, c) in line.char_indices() {
        if numeric(c) || (c == ' ' && line[i + 1..].starts_with(|n: char| n.is_ascii_digit() || FRACTIONS.contains(n))) {
            end = i + c.len_utf8();
        } else {
            break;
        }
    }
    let qty = line[..end].trim();
    if !qty.chars().any(|c| c.is_ascii_digit() || FRACTIONS.contains(c)) {
        return (String::new(), line.to_string());
    }
    (qty.trim_end_matches([',', '-', '–']).to_string(), line[end..].trim().to_string())
}

/// The host of an address, without "www.".
fn host(url: &str) -> Option<String> {
    let rest = url.trim().split_once("://")?.1;
    let h = rest.split(['/', '?', '#']).next()?.rsplit('@').next()?.split(':').next()?.to_ascii_lowercase();
    let h = h.strip_prefix("www.").unwrap_or(&h).to_string();
    (!h.is_empty()).then_some(h)
}

/// The largest side of a recipe photo that is decoded; a camera's photo is under it.
const PHOTO_SIDE: u32 = 8192;

/// A photo decoded within limits: one that says it is larger than [`PHOTO_SIDE`] on a side, or needs more memory
/// than an image of that size, is refused with [`image::ImageError::Limits`] before anything is allocated for it.
fn decode_photo(bytes: &[u8]) -> image::ImageResult<image::DynamicImage> {
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(PHOTO_SIDE);
    limits.max_image_height = Some(PHOTO_SIDE);
    limits.max_alloc = Some(PHOTO_SIDE as u64 * PHOTO_SIDE as u64 * 4);
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format()?;
    reader.limits(limits);
    reader.decode()
}

/// A photo as greyscale PNGs, one per size in `SIZES`, the longer side at most that many pixels.
pub fn grey_pngs(bytes: &[u8]) -> anyhow::Result<Vec<(&'static str, Vec<u8>)>> {
    let img = decode_photo(bytes)?;
    let mut out = Vec::new();
    for (name, side) in SIZES {
        let small = if img.width() > side || img.height() > side { img.resize(side, side, image::imageops::FilterType::Triangle) } else { img.clone() };
        let grey = image::DynamicImage::ImageLuma8(small.to_luma8());
        let mut png = std::io::Cursor::new(Vec::new());
        grey.write_to(&mut png, image::ImageFormat::Png)?;
        out.push((name, png.into_inner()));
    }
    Ok(out)
}

/// A PNG whose header says it is `side` pixels a side, its checksum right: what a photo that is too large looks
/// like before it is decoded.
#[cfg(test)]
pub(crate) fn png_claiming(side: u32) -> Vec<u8> {
    fn crc32(data: &[u8]) -> u32 {
        let mut c = !0u32;
        for &b in data {
            c ^= b as u32;
            for _ in 0..8 {
                c = if c & 1 != 0 { 0xedb8_8320 ^ (c >> 1) } else { c >> 1 };
            }
        }
        !c
    }
    let mut png = Vec::new();
    image::DynamicImage::new_luma8(64, 48).write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
    png[16..20].copy_from_slice(&side.to_be_bytes());
    png[20..24].copy_from_slice(&side.to_be_bytes());
    let crc = crc32(&png[12..29]);
    png[29..33].copy_from_slice(&crc.to_be_bytes());
    png
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_photo_that_says_it_is_huge_is_refused_before_it_is_decoded() {
        for side in [9_000u32, 100_000] {
            let e = grey_pngs(&png_claiming(side)).unwrap_err();
            assert!(matches!(e.downcast_ref::<image::ImageError>(), Some(image::ImageError::Limits(_))), "{side}: {e}");
        }
        let mut fine = Vec::new();
        image::DynamicImage::new_luma8(64, 48).write_to(&mut std::io::Cursor::new(&mut fine), image::ImageFormat::Png).unwrap();
        assert!(grey_pngs(&fine).is_ok(), "a photo within the limit decodes");
        assert!(grey_pngs(b"not an image").is_err());
    }

    #[test]
    fn markup_is_stripped_for_the_reader() {
        assert_eq!(plain("<p>A pie &amp; a <b>crust</b>.</p>"), "A pie & a crust.");
        assert_eq!(plain("<p>One</p><p>Two</p>"), "One\n\nTwo");
        assert_eq!(plain("Line<br/>next"), "Line\nnext");
        assert_eq!(plain("**Bold** and __this__"), "Bold and this");
        assert_eq!(plain("Bake < 5 minutes"), "Bake < 5 minutes");
        assert_eq!(plain("a\n\n\n\nb  \n"), "a\n\nb");
    }

    #[test]
    fn quantities_headings_and_steps() {
        assert_eq!(quantity("1 1⁄4 cup flour"), ("1 1⁄4".into(), "cup flour".into()));
        assert_eq!(quantity("3/4 tsp. salt, divided"), ("3/4".into(), "tsp. salt, divided".into()));
        assert_eq!(quantity("½ cup butter"), ("½".into(), "cup butter".into()));
        assert_eq!(quantity("2-3 eggs"), ("2-3".into(), "eggs".into()));
        assert_eq!(quantity("salt to taste"), ("".into(), "salt to taste".into()));
        assert_eq!(heading("For the crust:"), Some("For the crust".into()));
        assert_eq!(heading("## Filling"), Some("Filling".into()));
        assert_eq!(heading("2 eggs"), None);
        assert_eq!(paragraphs("Mix it\ntogether.\n\nBake."), ["Mix it together.", "Bake."]);
        assert_eq!(paragraphs("Mix.\nBake.\nCool."), ["Mix.", "Bake.", "Cool."]);
        assert_eq!(minutes("1 hr 5 min"), Some(65));
        assert_eq!(minutes("1 hour 20 minutes"), Some(80));
        assert_eq!(minutes("45"), Some(45));
        assert_eq!(minutes(""), None);
        assert_eq!(host("https://www.example.com/recipes/1"), Some("example.com".into()));
        assert_eq!(fold("Crème BRÛLÉE"), "creme brulee");
    }

    fn library() -> (tempfile::TempDir, Library) {
        let dir = tempfile::tempdir().unwrap();
        let mut lib = Library::load(dir.path());
        let status = json!({"recipes": 3, "categories": 1, "cookbooks": 1});
        let index = vec![json!({"uid": "R1", "hash": "h1"}), json!({"uid": "R2", "hash": "h2"}), json!({"uid": "R3", "hash": "h3"})];
        let cats = vec![json!({"uid": "C1", "name": "Desserts", "order_flag": 1, "parent_uid": null}), json!({"uid": "C2", "name": "Pies", "order_flag": 1, "parent_uid": "C1"}), json!({"uid": "C3", "name": "Gone", "deleted": true})];
        lib.set_index(&status, cats, vec![], &index, 0.0);
        lib.put(json!({"uid": "R1", "hash": "h1", "name": "Pumpkin pie", "rating": 4, "categories": ["C2"], "created": "2026-01-02 10:00:00", "ingredients": "For the crust:\n1 1/4 cup flour\n2 eggs, beaten", "directions": "<p>Mix.</p>\n<p>Bake 30 minutes.</p>", "description": "<p>A classic.</p>", "source_url": "https://www.example.com/pie", "on_favorites": true, "total_time": "1 hr 20 min"}), None);
        lib.put(json!({"uid": "R2", "hash": "h2", "name": "Apple crème", "rating": 0, "categories": [], "created": "2026-03-01 10:00:00", "ingredients": "3 apples"}), None);
        lib.put(json!({"uid": "R3", "hash": "h3", "name": "Old", "in_trash": true}), None);
        (dir, lib)
    }

    #[test]
    fn the_library_lists_views_searches_and_sorts() {
        let (_d, lib) = library();
        let names = |v: Value| v["recipes"].as_array().unwrap().iter().map(|r| r["name"].as_str().unwrap().to_string()).collect::<Vec<_>>();
        assert_eq!(names(lib.list("all", "", "", "")), ["Apple crème", "Pumpkin pie"], "by name, trash left out");
        assert_eq!(names(lib.list("recent", "", "", "")), ["Apple crème", "Pumpkin pie"]);
        assert_eq!(names(lib.list("top", "", "", "")), ["Pumpkin pie"]);
        assert_eq!(names(lib.list("favorites", "", "", "")), ["Pumpkin pie"]);
        assert!(names(lib.list("pinned", "", "", "")).is_empty(), "none pinned");
        assert_eq!(names(lib.list("uncategorized", "", "", "")), ["Apple crème"]);
        assert_eq!(names(lib.list("category:C1", "", "", "")), ["Pumpkin pie"], "a category holds its subcategories");
        assert_eq!(names(lib.list("all", "", "CREME", "")), ["Apple crème"], "case and accents do not matter");
        assert_eq!(names(lib.list("all", "", "eggs pie", "")), ["Pumpkin pie"], "every word, in any field");
        assert_eq!(names(lib.list("all", "rating", "", "")), ["Pumpkin pie", "Apple crème"]);
        let all = lib.list("all", "", "", "");
        assert_eq!(all["recipes"][1]["category"], "Pies");
        assert_eq!(all["recipes"][0]["category"], "Uncategorized");
        assert_eq!(all["categories"], json!([{"uid": "C1", "name": "Desserts", "depth": 0}, {"uid": "C2", "name": "Pies", "depth": 1}]));
    }

    #[test]
    fn a_recipe_is_shown_without_markup_and_its_marks_are_kept() {
        let (dir, mut lib) = library();
        let d = lib.detail("R1", 1.0, "").unwrap();
        assert_eq!(d["description"], "A classic.");
        assert_eq!(d["source"], "example.com");
        assert_eq!(d["cookbook"], "My Cookbook");
        assert_eq!(d["categories"], json!(["Pies"]));
        assert_eq!(d["ingredients"], json!([{"heading": true, "qty": "", "text": "For the crust", "line": "For the crust:"}, {"heading": false, "qty": "1 1/4", "text": "cup flour", "line": "1 1/4 cup flour"}, {"heading": false, "qty": "2", "text": "eggs, beaten", "line": "2 eggs, beaten"}]));
        assert_eq!(d["steps"][0], json!({"heading": false, "text": "Mix.", "pieces": [{"text": "Mix."}], "uses": []}));
        assert_eq!(d["steps"][1]["pieces"], json!([{"text": "Bake "}, {"text": "30 minutes", "seconds": 1800, "upto": 0}, {"text": "."}]));
        assert_eq!(lib.mark("R1", Some(1), None).unwrap(), json!({"crossed": [1], "step": null}));
        assert_eq!(lib.mark("R1", None, Some(0)).unwrap(), json!({"crossed": [1], "step": 0}));
        assert_eq!(lib.mark("R1", None, Some(0)).unwrap(), json!({"crossed": [1], "step": null}), "the same step again: none");
        assert!(lib.mark("nope", Some(1), None).is_none());
        lib.save();
        let again = Library::load(dir.path());
        assert_eq!(again.marks("R1"), json!({"crossed": [1], "step": null}), "kept on disk");
    }

    #[test]
    fn only_changed_recipes_are_fetched_and_gone_ones_dropped() {
        let (_d, mut lib) = library();
        assert!(lib.todo(10).is_empty());
        let status = json!({"recipes": 4, "categories": 1, "cookbooks": 1});
        assert!(lib.index_due(&status, 0.0));
        lib.set_index(&status, vec![], vec![], &[json!({"uid": "R1", "hash": "h1-new"}), json!({"uid": "R2", "hash": "h2"}), json!({"uid": "R4", "hash": "h4"})], 0.0);
        assert_eq!(lib.todo(10), ["R1", "R4"]);
        assert!(lib.detail("R3", 1.0, "").is_none(), "gone from the index: dropped");
        assert!(!lib.index_due(&status, 0.0));
        assert!(lib.index_due(&status, 6.0 * 3600.0 + 1.0), "read again after six hours");
        lib.failed = Some((100.0, "no".into()));
        assert!(!lib.index_due(&json!({"recipes": 5}), 200.0), "left alone after a failure");
        assert!(lib.index_due(&json!({"recipes": 5}), 100.0 + RETRY + 1.0));
    }

    #[test]
    fn photos_become_small_greyscale_pngs() {
        let img = image::RgbImage::from_fn(1200, 800, |x, _| image::Rgb([(x % 256) as u8, 40, 200]));
        let mut jpg = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgb8(img).write_to(&mut jpg, image::ImageFormat::Jpeg).unwrap();
        let pngs = grey_pngs(&jpg.into_inner()).unwrap();
        for ((name, png), (want, side)) in pngs.iter().zip(SIZES) {
            assert_eq!(*name, want);
            let back = image::load_from_memory(png).unwrap();
            assert_eq!((back.width(), back.color()), (side, image::ColorType::L8));
        }
    }
}
