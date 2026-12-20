//! A package's README and changelog for its preview, as Vellum's metadata links them, and the pictures a README shows.
//! Only this server fetches them, and only from [`HOST`]: an address is taken from Vellum's metadata for a package in
//! the signed index, never from the browser, and a picture is asked for by its number in the README. Names resolve to
//! public addresses only and no redirect is followed ([`crate::integrations::net::fixed_client`]). Each answer has a
//! size cap, and a picture must be PNG, JPEG, GIF or WebP by its declared type and by its first bytes. What is fetched
//! is kept in `<data>/mods/previews/` up to [`STORE_BOUND`] bytes.
//!
//! The Markdown becomes HTML here, from a fixed set of tags: the README's own HTML is dropped (its pictures are kept),
//! every text and attribute is escaped, a link opens in a new tab with `rel="noopener noreferrer"`, and a picture is
//! shown only through this server.

use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use reqwest::Url;
use sha2::{Digest, Sha256};
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use crate::sync::Mutex;
use std::time::{Duration, SystemTime};

/// The one host READMEs, changelogs and their pictures come from.
pub const HOST: &str = "raw.githubusercontent.com";
/// The largest README or changelog read: Vellum's largest is about 55 KB.
pub const TEXT_CAP: u64 = 512 << 10;
/// The largest picture read.
pub const PICTURE_CAP: u64 = 4 << 20;
/// The most pictures one README shows.
pub const MOST_PICTURES: usize = 40;
/// How much the kept copies may take on disk; the oldest go first.
pub const STORE_BOUND: u64 = 64 << 20;
/// How long a fetch may take.
const FETCH_TIME: Duration = Duration::from_secs(20);
/// How long a kept README is used before it is read again (its address names a commit, so it rarely changes).
const TEXT_AGE: Duration = Duration::from_secs(24 * 3600);
const PICTURE_AGE: Duration = Duration::from_secs(30 * 24 * 3600);

/// What a fetch is for: it sets the cap and the types taken.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Want {
    Text,
    Picture,
}

/// What came back: the declared type and the body, already within its cap.
pub struct Fetched {
    pub content_type: String,
    pub body: Vec<u8>,
}

pub type Fetcher = Arc<dyn Fn(Url, Want) -> Pin<Box<dyn Future<Output = Result<Fetched, String>> + Send>> + Send + Sync>;

/// The fetcher of a running server: a public address of [`HOST`], no redirect, a cap and a time limit.
pub fn web_fetcher() -> Fetcher {
    Arc::new(|url: Url, want: Want| {
        Box::pin(async move {
            if !allowed(&url) {
                return Err("not an address the preview reads".into());
            }
            let http = crate::integrations::net::fixed_client(FETCH_TIME).map_err(|e| e.to_string())?;
            let resp = http.get(url).send().await.map_err(|e| e.without_url().to_string())?;
            if !resp.status().is_success() {
                return Err(format!("{HOST} answered {}", resp.status().as_u16()));
            }
            let content_type = resp.headers().get(reqwest::header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or_default().to_ascii_lowercase();
            let cap = if want == Want::Text { TEXT_CAP } else { PICTURE_CAP };
            let body = crate::integrations::net::read_capped(resp, cap).await.map_err(|e| e.to_string())?;
            Ok(Fetched { content_type, body })
        })
    })
}

/// Whether the preview may read `url`: https on [`HOST`], no port, no user.
pub fn allowed(url: &Url) -> bool {
    url.scheme() == "https" && url.host_str() == Some(HOST) && url.port().is_none() && url.username().is_empty() && url.password().is_none() && url.as_str().len() <= 600
}

/// A README or changelog address from the metadata that the preview may read.
pub fn source(url: &str) -> Option<Url> {
    Url::parse(url).ok().filter(allowed)
}

/// A picture's address as the README writes it, made absolute against the README's own: a picture on github.com's
/// `raw` or `blob` pages is read from [`HOST`] directly. None when it is not one the preview reads.
pub fn picture_url(base: &Url, src: &str) -> Option<Url> {
    let src = src.trim().replace("&amp;", "&");
    if let Some(rest) = src.strip_prefix("https://github.com/") {
        let path = rest.split(['?', '#']).next().unwrap_or_default();
        let parts: Vec<&str> = path.split('/').collect();
        if parts.len() >= 5 && matches!(parts[2], "raw" | "blob") {
            let url = format!("https://{HOST}/{}/{}/{}", parts[0], parts[1], parts[3..].join("/"));
            return Url::parse(&url).ok().filter(allowed);
        }
        return None;
    }
    base.join(&src).ok().filter(allowed)
}

/// A link's address as the README writes it, made absolute: http or https only; a link within the page is dropped.
fn link_url(base: &Url, href: &str) -> Option<Url> {
    let href = href.trim();
    if href.is_empty() || href.starts_with('#') {
        return None;
    }
    base.join(href).ok().filter(|u| matches!(u.scheme(), "http" | "https"))
}

fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

/// The pictures of a piece of the README's own HTML, as (address, words): its `<img>` tags only, at most `most`.
fn html_pictures(html: &str, most: usize) -> Vec<(String, String)> {
    use std::sync::LazyLock;
    static IMG: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"(?is)<img\b[^>]*>").expect("a fixed pattern"));
    static SRC: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r#"(?is)\ssrc\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>]+))"#).expect("a fixed pattern"));
    static ALT: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r#"(?is)\salt\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>]+))"#).expect("a fixed pattern"));
    let attr = |re: &regex::Regex, tag: &str| -> String { re.captures(tag).and_then(|c| c.get(1).or(c.get(2)).or(c.get(3))).map(|m| m.as_str().to_string()).unwrap_or_default() };
    IMG.find_iter(html).map(|m| (attr(&SRC, m.as_str()), attr(&ALT, m.as_str()))).filter(|(s, _)| !s.is_empty()).take(most).collect()
}

/// The README as HTML, and the pictures it shows in order: picture `n` is shown from `picture(n)`, an address of this
/// server.
pub fn render(md: &str, base: &Url, picture: &dyn Fn(usize) -> String) -> (String, Vec<Url>) {
    let mut out = String::new();
    let mut pictures: Vec<Url> = Vec::new();
    let mut closing: Vec<&'static str> = Vec::new();
    // the words of a picture being read, and its address when it is one shown
    let mut alt: Option<(String, Option<Url>)> = None;
    let mut in_head = false;
    let show = |url: Url, words: &str, out: &mut String, pictures: &mut Vec<Url>| {
        let n = match pictures.iter().position(|p| *p == url) {
            Some(n) => n,
            None if pictures.len() < MOST_PICTURES => {
                pictures.push(url);
                pictures.len() - 1
            }
            None => return,
        };
        out.push_str(&format!("<img src=\"{}\" alt=\"{}\" loading=\"lazy\">", esc(&picture(n)), esc(words)));
    };
    let options = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    for event in Parser::new_ext(md, options) {
        if let Some((words, _)) = alt.as_mut() {
            match event {
                Event::Text(t) | Event::Code(t) => words.push_str(&t),
                Event::End(TagEnd::Image) => {
                    let (words, url) = alt.take().unwrap_or_default();
                    if let Some(url) = url {
                        show(url, &words, &mut out, &mut pictures);
                    }
                    closing.pop();
                }
                _ => {}
            }
            continue;
        }
        match event {
            Event::Start(tag) => {
                let (open, close): (String, &'static str) = match tag {
                    Tag::Paragraph => ("<p>".into(), "</p>"),
                    Tag::Heading { level, .. } => match level {
                        HeadingLevel::H1 => ("<h3>".into(), "</h3>"),
                        HeadingLevel::H2 => ("<h4>".into(), "</h4>"),
                        _ => ("<h5>".into(), "</h5>"),
                    },
                    Tag::BlockQuote(_) => ("<blockquote>".into(), "</blockquote>"),
                    Tag::CodeBlock(CodeBlockKind::Fenced(_) | CodeBlockKind::Indented) => ("<pre><code>".into(), "</code></pre>"),
                    Tag::List(Some(n)) => (format!("<ol start=\"{n}\">"), "</ol>"),
                    Tag::List(None) => ("<ul>".into(), "</ul>"),
                    Tag::Item => ("<li>".into(), "</li>"),
                    Tag::Table(_) => ("<table>".into(), "</tbody></table>"),
                    Tag::TableHead => {
                        in_head = true;
                        ("<thead><tr>".into(), "</tr></thead><tbody>")
                    }
                    Tag::TableRow => ("<tr>".into(), "</tr>"),
                    Tag::TableCell if in_head => ("<th>".into(), "</th>"),
                    Tag::TableCell => ("<td>".into(), "</td>"),
                    Tag::Emphasis => ("<em>".into(), "</em>"),
                    Tag::Strong => ("<strong>".into(), "</strong>"),
                    Tag::Strikethrough => ("<del>".into(), "</del>"),
                    Tag::Link { dest_url, .. } => match link_url(base, &dest_url) {
                        Some(u) => (format!("<a href=\"{}\" target=\"_blank\" rel=\"noopener noreferrer\">", esc(u.as_str())), "</a>"),
                        None => (String::new(), ""),
                    },
                    Tag::Image { dest_url, .. } => {
                        alt = Some((String::new(), picture_url(base, &dest_url)));
                        (String::new(), "")
                    }
                    _ => (String::new(), ""),
                };
                out.push_str(&open);
                closing.push(close);
            }
            Event::End(end) => {
                if end == TagEnd::TableHead {
                    in_head = false;
                }
                out.push_str(closing.pop().unwrap_or_default());
            }
            Event::Text(t) => out.push_str(&esc(&t)),
            Event::Code(t) => out.push_str(&format!("<code>{}</code>", esc(&t))),
            Event::InlineMath(t) | Event::DisplayMath(t) => out.push_str(&esc(&t)),
            // once the pictures are all held, the README's own HTML is not read further
            Event::Html(h) | Event::InlineHtml(h) if pictures.len() < MOST_PICTURES => {
                for (src, words) in html_pictures(&h, MOST_PICTURES - pictures.len()) {
                    if let Some(url) = picture_url(base, &src) {
                        show(url, &words, &mut out, &mut pictures);
                    }
                }
            }
            Event::Html(_) | Event::InlineHtml(_) => {}
            Event::SoftBreak => out.push('\n'),
            Event::HardBreak => out.push_str("<br>"),
            Event::Rule => out.push_str("<hr>"),
            Event::TaskListMarker(done) => out.push_str(if done { "[x] " } else { "[ ] " }),
            Event::FootnoteReference(_) => {}
        }
    }
    (out, pictures)
}

/// The kind of a picture by its first bytes: PNG, JPEG, GIF or WebP, as its content type; None for any other.
pub fn picture_kind(body: &[u8]) -> Option<&'static str> {
    if body.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if body.starts_with(&[0xff, 0xd8, 0xff]) {
        Some("image/jpeg")
    } else if body.starts_with(b"GIF87a") || body.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if body.len() >= 12 && &body[..4] == b"RIFF" && &body[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

/// A picture as it came, checked: the declared type and the first bytes name the same kind.
fn checked_picture(f: &Fetched) -> Result<&'static str, String> {
    let declared = f.content_type.split(';').next().unwrap_or_default().trim();
    match picture_kind(&f.body) {
        Some(kind) if kind == declared || (kind == "image/jpeg" && declared == "image/jpg") => Ok(kind),
        _ => Err("not a PNG, JPEG, GIF or WebP picture".into()),
    }
}

/// The README fetches and the copies kept of them.
pub struct Previews {
    dir: PathBuf,
    fetcher: Mutex<Fetcher>,
    bound: u64,
}

impl Previews {
    pub fn new(dir: PathBuf) -> Previews {
        Previews { dir, fetcher: Mutex::new(web_fetcher()), bound: STORE_BOUND }
    }

    /// Another fetcher and bound: the tests' own.
    #[cfg(test)]
    pub fn with(dir: PathBuf, f: Fetcher, bound: u64) -> Previews {
        Previews { dir, fetcher: Mutex::new(f), bound }
    }

    fn path(&self, url: &Url) -> PathBuf {
        self.dir.join(format!("{:x}", Sha256::digest(url.as_str().as_bytes())))
    }

    /// The kept copy of `url` and whether it is younger than `age`.
    fn kept(&self, url: &Url, age: Duration) -> Option<(Vec<u8>, bool)> {
        let p = self.path(url);
        let fresh = std::fs::metadata(&p).and_then(|m| m.modified()).ok().and_then(|t| SystemTime::now().duration_since(t).ok()).is_some_and(|d| d < age);
        std::fs::read(&p).ok().map(|b| (b, fresh))
    }

    /// Keeps `body` for `url` (written aside, then renamed, so a reader never meets half a copy), then drops the
    /// oldest copies until all fit in the bound ([`STORE_BOUND`]).
    fn keep(&self, url: &Url, body: &[u8]) {
        let path = self.path(url);
        let aside = path.with_extension(format!("part{}", std::process::id()));
        if std::fs::create_dir_all(&self.dir).is_err() || std::fs::write(&aside, body).is_err() || std::fs::rename(&aside, &path).is_err() {
            let _ = std::fs::remove_file(&aside);
            return;
        }
        let Ok(entries) = std::fs::read_dir(&self.dir) else { return };
        let mut files: Vec<(SystemTime, u64, PathBuf)> = entries
            .filter_map(Result::ok)
            .filter_map(|e| e.metadata().ok().filter(|m| m.is_file()).map(|m| (m.modified().unwrap_or(SystemTime::UNIX_EPOCH), m.len(), e.path())))
            .collect();
        files.sort();
        let mut total: u64 = files.iter().map(|f| f.1).sum();
        for (_, len, path) in files {
            if total <= self.bound {
                break;
            }
            if std::fs::remove_file(&path).is_ok() {
                total -= len;
            }
        }
    }

    async fn fetch(&self, url: &Url, want: Want) -> Result<Fetched, String> {
        if !allowed(url) {
            return Err("not an address the preview reads".into());
        }
        let f = self.fetcher.lock().clone();
        f(url.clone(), want).await
    }

    /// A README or changelog's text: kept, or read again when it is a day old (the old copy serves when that fails).
    pub async fn text(&self, url: &Url) -> Result<String, String> {
        let kept = self.kept(url, TEXT_AGE);
        if let Some((body, true)) = &kept {
            return Ok(String::from_utf8_lossy(body).into_owned());
        }
        let got = self.fetch(url, Want::Text).await.and_then(|f| {
            if f.content_type.starts_with("text/plain") {
                Ok(f.body)
            } else {
                Err("not a text file".into())
            }
        });
        match (got, kept) {
            (Ok(body), _) => {
                self.keep(url, &body);
                Ok(String::from_utf8_lossy(&body).into_owned())
            }
            (Err(_), Some((body, _))) => Ok(String::from_utf8_lossy(&body).into_owned()),
            (Err(e), None) => {
                tracing::info!("package manager: a README could not be read: {e}");
                Err("the text could not be read from GitHub".into())
            }
        }
    }

    /// A picture and its content type: kept, or read and checked.
    pub async fn picture(&self, url: &Url) -> Result<(Vec<u8>, &'static str), String> {
        if let Some((body, true)) = self.kept(url, PICTURE_AGE) {
            if let Some(kind) = picture_kind(&body) {
                return Ok((body, kind));
            }
        }
        let f = self.fetch(url, Want::Picture).await?;
        let kind = checked_picture(&f)?;
        self.keep(url, &f.body);
        Ok((f.body, kind))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn base() -> Url {
        Url::parse("https://raw.githubusercontent.com/example/mod/0123abcd/README.md").unwrap()
    }

    #[test]
    fn only_https_addresses_on_the_one_host_are_read() {
        assert!(source("https://raw.githubusercontent.com/example/mod/0123abcd/README.md").is_some());
        for bad in [
            "http://raw.githubusercontent.com/example/mod/main/README.md",
            "https://raw.githubusercontent.com:8443/example/mod/main/README.md",
            "https://user@raw.githubusercontent.com/example/mod/main/README.md",
            "https://raw.githubusercontent.com.example.com/README.md",
            "https://salsa.debian.org/example/README.md",
            "https://192.0.2.10/README.md",
            "file:///etc/passwd",
        ] {
            assert!(source(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn a_picture_s_address_is_made_absolute_and_kept_on_the_host() {
        let b = base();
        let p = |s: &str| picture_url(&b, s).map(|u| u.to_string());
        assert_eq!(p("docs/shot.png").as_deref(), Some("https://raw.githubusercontent.com/example/mod/0123abcd/docs/shot.png"));
        assert_eq!(p("/example/mod/main/a.gif").as_deref(), Some("https://raw.githubusercontent.com/example/mod/main/a.gif"));
        assert_eq!(p("https://github.com/example/mod/raw/main/a.png").as_deref(), Some("https://raw.githubusercontent.com/example/mod/main/a.png"));
        assert_eq!(p("https://github.com/example/mod/blob/main/img/a.png?raw=true").as_deref(), Some("https://raw.githubusercontent.com/example/mod/main/img/a.png"));
        for bad in [
            "https://github.com/user-attachments/assets/0000",
            "https://img.shields.io/badge/x-y-green",
            "http://raw.githubusercontent.com/example/mod/main/a.png",
            "//example.com/a.png",
            "data:image/png;base64,AAAA",
            "javascript:alert(1)",
            "https://raw.githubusercontent.com@example.com/a.png",
        ] {
            assert_eq!(p(bad), None, "{bad}");
        }
    }

    #[test]
    fn markdown_becomes_html_of_fixed_tags_only() {
        let md = "# Title\n\nSome <b>bold</b> text & more.\n\n<script>alert(1)</script>\n\n<p align=\"center\"><img src=\"shot.png\" alt='The \"menu\"' onerror=\"alert(1)\"></p>\n\n\
            [site](https://example.com/a?b=1&c=2) [js](javascript:alert(1)) [here](#usage) [doc](docs/USE.md)\n\n\
            ![badge](https://img.shields.io/badge/x-y-green) ![shot](shot.png) ![other](docs/b.png)\n\n<iframe src=\"https://example.com\"></iframe>\n\n\
            | a | b |\n|---|---|\n| 1 | `<x>` |\n";
        let (html, pictures) = render(md, &base(), &|n| format!("/pictures/{n}"));
        for gone in ["<script", "alert(1)</", "<iframe", "onerror", "<b>", "javascript:", "shields", "align"] {
            assert!(!html.contains(gone), "{gone} in {html}");
        }
        assert!(html.contains("<h3>Title</h3>") && html.contains("text &amp; more."), "{html}");
        assert!(html.contains("<img src=\"/pictures/0\" alt=\"The &quot;menu&quot;\" loading=\"lazy\">"), "the README's own picture, its words escaped: {html}");
        assert!(html.contains("<img src=\"/pictures/0\" alt=\"shot\""), "the same picture twice is one picture: {html}");
        assert!(html.contains("<img src=\"/pictures/1\" alt=\"other\""), "{html}");
        assert!(html.contains("<a href=\"https://example.com/a?b=1&amp;c=2\" target=\"_blank\" rel=\"noopener noreferrer\">site</a>"), "{html}");
        assert!(html.contains("js here") || html.contains("js") && !html.contains("href=\"#"), "links to scripts and within the page are words only: {html}");
        assert!(html.contains("href=\"https://raw.githubusercontent.com/example/mod/0123abcd/docs/USE.md\""), "{html}");
        assert!(html.contains("<table><thead><tr><th>a</th><th>b</th></tr></thead><tbody><tr><td>1</td><td><code>&lt;x&gt;</code></td></tr></tbody></table>"), "{html}");
        let shown: Vec<String> = pictures.iter().map(|u| u.to_string()).collect();
        assert_eq!(shown, ["https://raw.githubusercontent.com/example/mod/0123abcd/shot.png", "https://raw.githubusercontent.com/example/mod/0123abcd/docs/b.png"]);
        // at most MOST_PICTURES, in Markdown and in the README's own HTML
        let many: String = (0..MOST_PICTURES + 5).map(|i| format!("![p](p{i}.png)\n")).collect();
        assert_eq!(render(&many, &base(), &|n| n.to_string()).1.len(), MOST_PICTURES);
        let tags: String = (0..20_000).map(|i| format!("<img src=\"q{i}.png\">")).collect();
        let started = std::time::Instant::now();
        let (html, shown) = render(&format!("<p>{tags}</p>\n\n{tags}\n"), &base(), &|n| n.to_string());
        assert_eq!((shown.len(), html.matches("<img").count()), (MOST_PICTURES, MOST_PICTURES));
        assert!(started.elapsed() < Duration::from_secs(2), "many tags render quickly: {:?}", started.elapsed());
    }

    #[test]
    fn a_picture_is_png_jpeg_gif_or_webp_by_its_type_and_its_bytes() {
        let png = b"\x89PNG\r\n\x1a\n0000".to_vec();
        let f = |t: &str, b: &[u8]| checked_picture(&Fetched { content_type: t.into(), body: b.to_vec() });
        assert_eq!(f("image/png", &png), Ok("image/png"));
        assert_eq!(f("image/gif", b"GIF89a00"), Ok("image/gif"));
        assert_eq!(f("image/webp", b"RIFF0000WEBPVP8 "), Ok("image/webp"));
        assert_eq!(f("image/jpeg", &[0xff, 0xd8, 0xff, 0xe0]), Ok("image/jpeg"));
        assert!(f("image/jpeg", &png).is_err(), "the type and the bytes must agree");
        assert!(f("image/svg+xml", b"<svg xmlns=\"http://www.w3.org/2000/svg\"></svg>").is_err());
        assert!(f("text/html", b"<html>").is_err());
        assert!(f("image/png", b"<svg></svg>").is_err());
    }

    fn fake(calls: Arc<AtomicUsize>, content_type: &'static str, body: &'static [u8]) -> Fetcher {
        Arc::new(move |_url, _want| {
            calls.fetch_add(1, Ordering::SeqCst);
            Box::pin(async move { Ok(Fetched { content_type: content_type.into(), body: body.to_vec() }) })
        })
    }

    #[tokio::test]
    async fn a_text_is_read_once_and_kept() {
        let dir = tempfile::tempdir().unwrap();
        let calls = Arc::new(AtomicUsize::new(0));
        let p = Previews::with(dir.path().join("previews"), fake(calls.clone(), "text/plain; charset=utf-8", b"# Hello"), STORE_BOUND);
        assert_eq!(p.text(&base()).await.unwrap(), "# Hello");
        assert_eq!(p.text(&base()).await.unwrap(), "# Hello");
        assert_eq!(calls.load(Ordering::SeqCst), 1, "the second comes from the kept copy");
        // another host is refused before anything is fetched
        assert!(p.text(&Url::parse("https://example.com/README.md").unwrap()).await.is_err());
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn an_old_copy_serves_when_the_host_fails_and_html_is_no_text() {
        let dir = tempfile::tempdir().unwrap();
        let p = Previews::with(dir.path().to_path_buf(), Arc::new(|_, _| Box::pin(async { Err("down".to_string()) })), STORE_BOUND);
        assert!(p.text(&base()).await.is_err());
        std::fs::write(p.path(&base()), "# Old").unwrap();
        let old = SystemTime::now() - TEXT_AGE - Duration::from_secs(60);
        std::fs::File::options().write(true).open(p.path(&base())).unwrap().set_modified(old).unwrap();
        assert_eq!(p.text(&base()).await.unwrap(), "# Old");
        let calls = Arc::new(AtomicUsize::new(0));
        let h = Previews::with(dir.path().join("other"), fake(calls, "text/html", b"<html>"), STORE_BOUND);
        assert!(h.text(&base()).await.is_err(), "only text/plain");
    }

    #[tokio::test]
    async fn pictures_are_checked_and_the_store_keeps_to_its_bound() {
        let dir = tempfile::tempdir().unwrap();
        let calls = Arc::new(AtomicUsize::new(0));
        let svg = Previews::with(dir.path().join("a"), fake(calls.clone(), "image/svg+xml", b"<svg></svg>"), STORE_BOUND);
        let url = |n: usize| Url::parse(&format!("https://raw.githubusercontent.com/example/mod/main/{n}.png")).unwrap();
        assert!(svg.picture(&url(0)).await.is_err());
        assert!(std::fs::read_dir(dir.path().join("a")).is_err(), "a refused picture is not kept");
        static PNG: &[u8] = b"\x89PNG\r\n\x1a\n0123456789012345678901";
        let p = Previews::with(dir.path().join("b"), fake(calls.clone(), "image/png", PNG), 3 * PNG.len() as u64);
        for n in 0..5 {
            assert_eq!(p.picture(&url(n)).await.unwrap(), (PNG.to_vec(), "image/png"));
            std::thread::sleep(Duration::from_millis(20));
        }
        let kept: Vec<_> = std::fs::read_dir(dir.path().join("b")).unwrap().collect();
        assert_eq!(kept.len(), 3, "the oldest copies go first");
        let before = calls.load(Ordering::SeqCst);
        p.picture(&url(4)).await.unwrap();
        assert_eq!(calls.load(Ordering::SeqCst), before, "a kept picture is not fetched again");
    }
}
