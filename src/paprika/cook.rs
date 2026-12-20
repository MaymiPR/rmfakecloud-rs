//! Cooking from a recipe on the reMarkable: the durations in its steps, which ingredients each step uses, and the
//! timers started from them. Timers are kept in `timers.json` beside `recipes.json`, never sent to Paprika, so that a
//! restart of the app or of the reMarkable does not lose them.
//!
//! A timer is an end time, not a counter: a running one keeps when it ends, a paused one how much is left. The app is
//! told how many milliseconds are left as of its request and keeps its own end time from that, so the two clocks need
//! not agree.

use super::recipes::fold;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// The most timers kept at once.
pub const MAX_TIMERS: usize = 20;
/// The longest timer: a day.
const MAX_SECONDS: u64 = 24 * 3600;

/// A step's text cut into plain pieces and durations: `{"text"}` or `{"text", "seconds", "upto"}`, where `upto` is
/// the longer end of a range ("5 to 7 minutes") in seconds, or 0. A timer takes `seconds`, the shorter end.
pub fn pieces(text: &str) -> Vec<Value> {
    let words: Vec<(usize, &str)> = split_words(text);
    let mut out = Vec::new();
    let mut plain_from = 0;
    let mut i = 0;
    while i < words.len() {
        if let Some((len, secs, upto)) = duration_at(&words[i..]) {
            let start = words[i].0;
            let last = words[i + len - 1];
            let end = last.0 + last.1.len();
            if start > plain_from {
                out.push(json!({"text": &text[plain_from..start]}));
            }
            out.push(json!({"text": &text[start..end], "seconds": secs, "upto": upto}));
            plain_from = end;
            i += len;
        } else {
            i += 1;
        }
    }
    if plain_from < text.len() {
        out.push(json!({"text": &text[plain_from..]}));
    }
    out
}

/// The words of a text with their byte offsets; a word is a run of letters and digits, with "/" and "." inside
/// numbers ("1/2", "1.5"). Hyphens and dashes between numbers are words of their own, for ranges.
fn split_words(text: &str) -> Vec<(usize, &str)> {
    let mut out = Vec::new();
    let mut start: Option<usize> = None;
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    for (k, &(i, c)) in chars.iter().enumerate() {
        let inside_number = (c == '.' || c == '/') && start.is_some() && k + 1 < chars.len() && chars[k + 1].1.is_ascii_digit() && chars[k - 1].1.is_ascii_digit();
        if c.is_alphanumeric() || inside_number {
            start.get_or_insert(i);
        } else {
            if let Some(s) = start.take() {
                out.push((s, &text[s..i]));
            }
            if c == '-' || c == '–' || c == '—' {
                out.push((i, &text[i..i + c.len_utf8()]));
            }
        }
    }
    if let Some(s) = start {
        out.push((s, &text[s..]));
    }
    out
}

fn number(word: &str) -> Option<f64> {
    if let Some((a, b)) = word.split_once('/') {
        let (a, b): (f64, f64) = (a.parse().ok()?, b.parse().ok()?);
        return (b > 0.0).then(|| a / b);
    }
    match word {
        "½" => return Some(0.5),
        "¼" => return Some(0.25),
        "¾" => return Some(0.75),
        _ => {}
    }
    let lower = word.to_lowercase();
    let spelled = ["one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve"];
    if let Some(k) = spelled.iter().position(|w| *w == lower) {
        return Some((k + 1) as f64);
    }
    match lower.as_str() {
        "a" | "an" => return Some(1.0),
        "fifteen" => return Some(15.0),
        "twenty" => return Some(20.0),
        "thirty" => return Some(30.0),
        "forty" | "fourty" => return Some(40.0),
        "forty-five" => return Some(45.0),
        _ => {}
    }
    word.parse::<f64>().ok().filter(|n| n.is_finite() && *n >= 0.0)
}

/// Seconds in one of a unit word, or None.
fn unit(word: &str) -> Option<u64> {
    match word.to_lowercase().as_str() {
        "s" | "sec" | "secs" | "second" | "seconds" => Some(1),
        "m" | "min" | "mins" | "minute" | "minutes" => Some(60),
        "h" | "hr" | "hrs" | "hour" | "hours" => Some(3600),
        _ => None,
    }
}

/// A duration starting at the first word: "12 min", "1 hour 20 minutes", "1 1/2 hours", "5 to 7 minutes", "5-7
/// min", "15 minutes to 1 hour" is two. Returns how many words it takes, the seconds and the longer end (or 0).
fn duration_at(words: &[(usize, &str)]) -> Option<(usize, u64, u64)> {
    let w = |k: usize| words.get(k).map(|x| x.1);
    let a = number(w(0)?)?;
    // "a" and "an" count only right before a unit ("an hour"), never as the start of a range
    let article = matches!(w(0)?.to_lowercase().as_str(), "a" | "an");
    let mut k = 1;
    let mut first = a;
    // "1 1/2 hours"
    if !article {
        if let Some(frac) = w(k).filter(|x| x.contains('/')).and_then(number) {
            first += frac;
            k += 1;
        }
    }
    // a range: "5 to 7", "5-7", "5 or 6"
    let mut second: Option<f64> = None;
    if !article && matches!(w(k).map(str::to_lowercase).as_deref(), Some("to" | "-" | "–" | "—" | "or")) {
        if let Some(b) = w(k + 1).and_then(number) {
            if b > first && w(k + 2).and_then(unit).is_some() {
                second = Some(b);
                k += 2;
            }
        }
    }
    let per = unit(w(k)?)?;
    // a bare "m" or "s" after a number is too often something else ("5 m" of string)
    if matches!(w(k)?, "m" | "s") {
        return None;
    }
    k += 1;
    let mut secs = (first * per as f64).round() as u64;
    let mut upto = second.map(|b| (b * per as f64).round() as u64).unwrap_or(0);
    // "1 hour 20 minutes", "1 hr and 5 min"
    if second.is_none() && per > 1 {
        let skip = usize::from(w(k).map(str::to_lowercase).as_deref() == Some("and"));
        if let (Some(n), Some(p)) = (w(k + skip).and_then(number), w(k + skip + 1).and_then(unit)) {
            if p < per && !matches!(w(k + skip + 1), Some("m" | "s")) {
                secs += (n * p as f64).round() as u64;
                k += skip + 2;
            }
        }
    }
    if secs == 0 || secs > MAX_SECONDS {
        return None;
    }
    if upto <= secs {
        upto = 0;
    }
    Some((k, secs, upto.min(MAX_SECONDS)))
}

/// Words that never tell which ingredient a step uses.
const NOT_NAMES: &[&str] = &[
    "and", "or", "the", "a", "an", "of", "to", "for", "with", "into", "in", "on", "at", "about", "plus", "more", "taste", "divided", "optional", "fresh", "large", "small",
    "medium", "chopped", "diced", "minced", "sliced", "cut", "pieces", "piece", "whole", "ground", "cup", "cups", "tbsp", "tsp", "tablespoon", "tablespoons", "teaspoon",
    "teaspoons", "oz", "ounce", "ounces", "lb", "lbs", "pound", "pounds", "g", "kg", "ml", "l", "gram", "grams", "pinch", "dash", "can", "cans", "package", "packages",
    "clove", "cloves", "stick", "sticks", "slice", "slices", "room", "temperature", "softened", "melted", "beaten", "packed", "light", "dark", "finely", "roughly", "thinly",
];

/// The words that name an ingredient, without its quantity, units, preparation note or words like "fresh".
fn names(line: &str) -> Vec<String> {
    let main = line.split([',', '(']).next().unwrap_or(line);
    fold(main)
        .split(|c: char| !c.is_alphabetic())
        .filter(|w| w.len() >= 3 && !NOT_NAMES.contains(w))
        .map(str::to_string)
        .collect()
}

fn singular(word: &str) -> &str {
    if let Some(s) = word.strip_suffix("ies") {
        return s;
    }
    if word.ends_with("oes") || word.ends_with("ches") || word.ends_with("shes") {
        return &word[..word.len() - 2];
    }
    word.strip_suffix('s').filter(|s| !s.ends_with('s')).unwrap_or(word)
}

/// For each step, the ingredients (their indexes) whose name it mentions.
pub fn uses(ingredients: &[(bool, String)], step: &str) -> Vec<usize> {
    let words: Vec<String> = fold(step).split(|c: char| !c.is_alphabetic()).filter(|w| !w.is_empty()).map(|w| singular(w).to_string()).collect();
    ingredients
        .iter()
        .enumerate()
        .filter(|(_, (heading, _))| !heading)
        .filter(|(_, (_, line))| names(line).iter().any(|n| words.iter().any(|w| w == singular(n))))
        .map(|(i, _)| i)
        .collect()
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Timer {
    pub id: u64,
    pub name: String,
    #[serde(default)]
    pub recipe: String,
    #[serde(default)]
    pub step: Option<usize>,
    /// the length it was made with, in seconds
    pub seconds: u64,
    /// running: when it ends (ms since 1970, this server's clock)
    #[serde(default)]
    pub end: Option<i64>,
    /// paused: how much is left (ms)
    #[serde(default)]
    pub left: i64,
}

#[derive(Default, Serialize, Deserialize)]
struct Kept {
    #[serde(default)]
    timers: Vec<Timer>,
    #[serde(default)]
    next: u64,
}

pub struct Timers {
    file: PathBuf,
    kept: Kept,
    /// moves with every change, so the app knows when to read them again
    pub version: u64,
}

pub fn now_ms() -> i64 {
    (super::model::now() * 1000.0) as i64
}

impl Timers {
    pub fn load(dir: &Path) -> Timers {
        let file = dir.join("timers.json");
        let kept = crate::kept::load_or_default(&file);
        Timers { file, kept, version: 1 }
    }

    fn save(&mut self) {
        self.version += 1;
        let res = self.file.parent().map(std::fs::create_dir_all).transpose().map_err(anyhow::Error::from).and_then(|_| crate::storage::write_atomic(&self.file, &serde_json::to_vec(&self.kept).unwrap_or_default()));
        if let Err(e) = res {
            tracing::warn!("paprika: the timers could not be written to {}: {e}", self.file.display());
        }
    }

    /// The timers as the app shows them, oldest first: `left` is the milliseconds left as of now (0 or less: done).
    pub fn list(&self, t: i64) -> Value {
        let timers: Vec<Value> = self
            .kept
            .timers
            .iter()
            .map(|x| {
                let left = x.end.map(|e| e - t).unwrap_or(x.left);
                json!({"id": x.id, "name": x.name, "recipe": x.recipe, "step": x.step, "seconds": x.seconds, "running": x.end.is_some(), "left": left})
            })
            .collect();
        json!({"ok": true, "version": self.version, "timers": timers})
    }

    /// A change asked for by the app: `add` (paused, as Paprika makes them), `start`, `pause`, `remove`, or `set` (a
    /// new length, paused). Err with what is wrong.
    pub fn change(&mut self, what: &str, body: &Value, t: i64) -> Result<(), String> {
        let id = body["id"].as_u64();
        let find = |kept: &mut Kept| -> Result<usize, String> { kept.timers.iter().position(|x| Some(x.id) == id).ok_or_else(|| "no such timer".to_string()) };
        match what {
            "add" => {
                let seconds = body["seconds"].as_u64().filter(|s| (1..=MAX_SECONDS).contains(s)).ok_or("a timer needs seconds, from 1 to a day")?;
                if self.kept.timers.len() >= MAX_TIMERS {
                    return Err(format!("at most {MAX_TIMERS} timers"));
                }
                let name: String = body["name"].as_str().unwrap_or("").trim().chars().take(80).collect();
                self.kept.next += 1;
                let timer = Timer {
                    id: self.kept.next,
                    name: if name.is_empty() { "Timer".into() } else { name },
                    recipe: body["recipe"].as_str().unwrap_or("").chars().take(80).collect(),
                    step: body["step"].as_u64().map(|s| s as usize),
                    seconds,
                    end: None,
                    left: seconds as i64 * 1000,
                };
                self.kept.timers.push(timer);
            }
            "start" => {
                let k = find(&mut self.kept)?;
                let x = &mut self.kept.timers[k];
                if x.end.is_none() {
                    x.end = Some(t + x.left.max(0));
                }
            }
            "pause" => {
                let k = find(&mut self.kept)?;
                let x = &mut self.kept.timers[k];
                if let Some(e) = x.end.take() {
                    x.left = (e - t).max(0);
                }
            }
            "set" => {
                let seconds = body["seconds"].as_u64().filter(|s| (1..=MAX_SECONDS).contains(s)).ok_or("a timer needs seconds, from 1 to a day")?;
                let k = find(&mut self.kept)?;
                let x = &mut self.kept.timers[k];
                x.seconds = seconds;
                x.end = None;
                x.left = seconds as i64 * 1000;
            }
            "remove" => {
                let k = find(&mut self.kept)?;
                self.kept.timers.remove(k);
            }
            _ => return Err("no such change".into()),
        }
        self.save();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn timed(text: &str) -> Vec<(String, u64, u64)> {
        pieces(text).iter().filter(|p| p.get("seconds").is_some()).map(|p| (p["text"].as_str().unwrap().to_string(), p["seconds"].as_u64().unwrap(), p["upto"].as_u64().unwrap())).collect()
    }

    #[test]
    fn durations_are_found_in_steps() {
        assert_eq!(timed("Bake for 30 minutes, then rest 5 min."), [("30 minutes".into(), 1800, 0), ("5 min".into(), 300, 0)]);
        assert_eq!(timed("Simmer 1 hour 20 minutes."), [("1 hour 20 minutes".into(), 4800, 0)]);
        assert_eq!(timed("Cook 1 hr and 5 min"), [("1 hr and 5 min".into(), 3900, 0)]);
        assert_eq!(timed("Boil 5 to 7 minutes"), [("5 to 7 minutes".into(), 300, 420)]);
        assert_eq!(timed("Boil 15-17 minutes"), [("15-17 minutes".into(), 900, 1020)]);
        assert_eq!(timed("Rise 1 1/2 hours"), [("1 1/2 hours".into(), 5400, 0)]);
        assert_eq!(timed("Chill for an hour"), [("an hour".into(), 3600, 0)]);
        assert_eq!(timed("Stir for two minutes"), [("two minutes".into(), 120, 0)]);
        assert_eq!(timed("Rest 4 hours"), [("4 hours".into(), 14400, 0)]);
        assert_eq!(timed("Heat to 350 degrees and add 2 cups"), []);
        assert_eq!(timed("Cut 5 m of string"), []);
        // the pieces put the text back together
        let p = pieces("Bake 30 minutes until golden.");
        assert_eq!(p.iter().map(|x| x["text"].as_str().unwrap()).collect::<String>(), "Bake 30 minutes until golden.");
        assert_eq!(p.len(), 3);
    }

    #[test]
    fn steps_find_their_ingredients() {
        let ingredients: Vec<(bool, String)> = [(true, "For the crust"), (false, "cup flour"), (false, "eggs, beaten"), (false, "tsp. salt, divided"), (false, "fresh tomatoes (ripe)")]
            .iter()
            .map(|(h, t)| (*h, t.to_string()))
            .collect();
        assert_eq!(uses(&ingredients, "Whisk the egg with the flour."), [1, 2]);
        assert_eq!(uses(&ingredients, "Add the salt and a tomato."), [3, 4]);
        assert_eq!(uses(&ingredients, "Bake until golden."), Vec::<usize>::new());
    }

    #[test]
    fn timers_end_at_a_time_and_pause() {
        let dir = tempfile::tempdir().unwrap();
        let mut t = Timers::load(dir.path());
        t.change("add", &json!({"name": "Step 2", "recipe": "R1", "step": 1, "seconds": 600}), 0).unwrap();
        let x = &t.list(0)["timers"][0];
        assert_eq!((&x["running"], &x["left"], &x["name"]), (&json!(false), &json!(600_000), &json!("Step 2")), "made paused");
        t.change("start", &json!({"id": 1}), 1_000).unwrap();
        assert_eq!(t.list(61_000)["timers"][0]["left"], 540_000);
        t.change("pause", &json!({"id": 1}), 61_000).unwrap();
        assert_eq!(t.list(999_000)["timers"][0]["left"], 540_000, "paused: time stands still");
        t.change("start", &json!({"id": 1}), 100_000).unwrap();
        assert_eq!(t.list(700_000)["timers"][0]["left"], -60_000, "done a minute ago");
        let again = Timers::load(dir.path());
        assert_eq!(again.list(700_000)["timers"][0]["left"], -60_000, "kept on disk");
        assert!(t.change("add", &json!({"seconds": 0}), 0).is_err());
        assert!(t.change("start", &json!({"id": 9}), 0).is_err());
        t.change("set", &json!({"id": 1, "seconds": 60}), 0).unwrap();
        assert_eq!(t.list(0)["timers"][0]["left"], 60_000);
        t.change("remove", &json!({"id": 1}), 0).unwrap();
        assert_eq!(t.list(0)["timers"], json!([]));
        for _ in 0..MAX_TIMERS {
            t.change("add", &json!({"seconds": 5}), 0).unwrap();
        }
        assert!(t.change("add", &json!({"seconds": 5}), 0).is_err(), "at most {MAX_TIMERS}");
    }
}
