//! Logging in the logrus text layout (`time="…" level=info msg="…"`) so existing log filters
//! (e.g. the documented fail2ban rules) keep matching. `LOGFORMAT=json` switches to one JSON object per line.

use crate::config::{ENV_LOG_FILE, ENV_LOG_FORMAT, ENV_LOG_LEVEL};
use std::fmt::Write as _;
use std::io::Write;
use std::sync::Arc;
use crate::sync::Mutex;
use tracing::field::{Field, Visit};
use tracing::{Event, Level, Subscriber};
use tracing_subscriber::fmt::format::Writer;
use tracing_subscriber::fmt::{FmtContext, FormatEvent, FormatFields, MakeWriter};
use tracing_subscriber::registry::LookupSpan;

/// The target of lines that say what an integration changed, and for which request. They are written at info and
/// shown also with `LOGLEVEL=warn`, so a later look at the log can tell which request made which change. They name
/// documents, notes and folders; never a token, an address with a key in it, or what a note holds.
pub const AUDIT: &str = "rmfakecloud::audit";

/// The level the audit lines are shown at: info, or the chosen level when that shows more. `LOGLEVEL=error` is the
/// one way to silence them.
fn audit_level(level: Level) -> Level {
    if level == Level::ERROR {
        Level::ERROR
    } else {
        level.max(Level::INFO)
    }
}

struct Logrus {
    json: bool,
}

tokio::task_local! {
    /// The short id of the request being answered: every line logged while it is answered carries it (`req=`), so
    /// the lines of one request can be told from those of another that ran at the same time.
    pub static REQUEST: String;
}

/// A new request id: 8 hex digits.
pub fn request_id() -> String {
    format!("{:08x}", rand::random::<u32>())
}

#[derive(Default)]
struct MessageVisitor {
    message: String,
    extra: String,
}

impl Visit for MessageVisitor {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        if field.name() == "message" {
            let _ = write!(self.message, "{value:?}");
        } else if !field.name().starts_with("log.") {
            let _ = write!(self.extra, " {}={:?}", field.name(), value);
        }
    }
}

fn level_name(l: &Level) -> &'static str {
    match *l {
        Level::ERROR => "error",
        Level::WARN => "warning",
        Level::INFO => "info",
        Level::DEBUG => "debug",
        Level::TRACE => "trace",
    }
}

impl<S, N> FormatEvent<S, N> for Logrus
where
    S: Subscriber + for<'a> LookupSpan<'a>,
    N: for<'a> FormatFields<'a> + 'static,
{
    fn format_event(&self, _ctx: &FmtContext<'_, S, N>, mut w: Writer<'_>, event: &Event<'_>) -> std::fmt::Result {
        let mut v = MessageVisitor::default();
        event.record(&mut v);
        let time = chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ");
        let level = level_name(event.metadata().level());
        let msg = format!("{}{}", v.message, v.extra);
        let req = REQUEST.try_with(|r| r.clone()).ok();
        if self.json {
            let mut line = serde_json::json!({"level": level, "msg": msg, "time": time.to_string()});
            if let Some(r) = req {
                line["req"] = r.into();
            }
            writeln!(w, "{line}")
        } else {
            // serde_json quoting equals Go's %q for everything a log line contains
            let req = req.map(|r| format!(" req={r}")).unwrap_or_default();
            writeln!(w, "time=\"{time}\" level={level} msg={}{req}", serde_json::Value::String(msg))
        }
    }
}

/// Writes to stderr and, when configured, appends to the log file.
#[derive(Clone)]
struct Tee {
    file: Option<Arc<Mutex<std::fs::File>>>,
}

/// The newest log lines, for the admin page.
static RECENT: Mutex<std::collections::VecDeque<String>> = Mutex::new(std::collections::VecDeque::new());
const RECENT_LINES: usize = 500;

pub fn recent() -> Vec<String> {
    RECENT.lock().iter().cloned().collect()
}

impl Write for Tee {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let _ = std::io::stderr().write_all(buf);
        {
            let mut recent = RECENT.lock();
            for line in String::from_utf8_lossy(buf).lines().filter(|l| !l.is_empty()) {
                if recent.len() == RECENT_LINES {
                    recent.pop_front();
                }
                recent.push_back(line.to_string());
            }
        }
        if let Some(f) = &self.file {
            let _ = f.lock().write_all(buf);
        }
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl<'a> MakeWriter<'a> for Tee {
    type Writer = Tee;
    fn make_writer(&'a self) -> Tee {
        self.clone()
    }
}

pub fn init() {
    let level = match std::env::var(ENV_LOG_LEVEL).unwrap_or_default().to_lowercase().as_str() {
        "trace" => Level::TRACE,
        "debug" => Level::DEBUG,
        "warn" | "warning" => Level::WARN,
        "error" | "fatal" | "panic" => Level::ERROR,
        _ => Level::INFO,
    };
    let file = match std::env::var(ENV_LOG_FILE) {
        Ok(name) if !name.is_empty() => match std::fs::OpenOptions::new().create(true).append(true).open(&name) {
            Ok(f) => Some(Arc::new(Mutex::new(f))),
            Err(_) => {
                eprintln!("cannot open log file '{name}' for writing");
                None
            }
        },
        _ => None,
    };
    let json = std::env::var(ENV_LOG_FORMAT).map(|f| f == "json").unwrap_or(false);
    // our own events at the chosen level, dependencies only when they have something to complain about
    let filter = tracing_subscriber::filter::Targets::new().with_target("rmfakecloud", level).with_target(AUDIT, audit_level(level)).with_default(Level::WARN);
    use tracing_subscriber::layer::SubscriberExt;
    use tracing_subscriber::util::SubscriberInitExt;
    let _ = tracing_subscriber::registry().with(tracing_subscriber::fmt::layer().event_format(Logrus { json }).with_writer(Tee { file }).with_filter(filter)).try_init();
}

use tracing_subscriber::Layer;

#[cfg(test)]
mod tests {
    use super::*;

    /// A line logged while a request is answered ends with its id; one logged outside a request has none.
    #[test]
    fn a_line_logged_for_a_request_carries_its_id() {
        #[derive(Clone, Default)]
        struct Buf(Arc<Mutex<Vec<u8>>>);
        impl Write for Buf {
            fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
                self.0.lock().extend_from_slice(b);
                Ok(b.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        use tracing_subscriber::layer::SubscriberExt;
        for json in [false, true] {
            let buf = Buf::default();
            let out = buf.clone();
            let sub = tracing_subscriber::registry().with(tracing_subscriber::fmt::layer().event_format(Logrus { json }).with_writer(move || out.clone()));
            tracing::subscriber::with_default(sub, || {
                REQUEST.sync_scope("0a1b2c3d".to_string(), || tracing::info!("during a request"));
                tracing::info!("outside any request");
            });
            let text = String::from_utf8(buf.0.lock().clone()).unwrap();
            let lines: Vec<&str> = text.lines().collect();
            if json {
                let first: serde_json::Value = serde_json::from_str(lines[0]).unwrap();
                assert_eq!((first["msg"].as_str(), first["req"].as_str()), (Some("during a request"), Some("0a1b2c3d")));
                assert!(serde_json::from_str::<serde_json::Value>(lines[1]).unwrap().get("req").is_none());
            } else {
                assert!(lines[0].ends_with(r#"msg="during a request" req=0a1b2c3d"#), "{text}");
                assert!(lines[1].ends_with(r#"msg="outside any request""#), "{text}");
            }
        }
        assert_eq!(request_id().len(), 8);
    }

    #[test]
    fn audit_lines_show_at_warn() {
        assert_eq!(audit_level(Level::WARN), Level::INFO, "LOGLEVEL=warn still shows what an integration changed");
        assert_eq!(audit_level(Level::INFO), Level::INFO);
        assert_eq!(audit_level(Level::DEBUG), Level::DEBUG);
        assert_eq!(audit_level(Level::ERROR), Level::ERROR, "LOGLEVEL=error silences them");
        let filter = tracing_subscriber::filter::Targets::new().with_target("rmfakecloud", Level::WARN).with_target(AUDIT, audit_level(Level::WARN)).with_default(Level::WARN);
        assert!(filter.would_enable(AUDIT, &Level::INFO));
        assert!(!filter.would_enable("rmfakecloud::obsidian::engine", &Level::INFO));
    }
}
