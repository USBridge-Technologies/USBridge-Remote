//! The application log: a `tracing` layer feeding a bounded in-memory buffer
//! (the Application page) and a file. Every line is redacted first.

use std::{
    collections::VecDeque,
    fmt::Write as _,
    fs::File,
    io::Write as _,
    path::Path,
    sync::{Arc, Mutex, PoisonError, atomic::{AtomicU64, Ordering}},
};

use chrono::{DateTime, Local};
use regex::{Regex, RegexBuilder};
use tracing::{Event, Level, Subscriber, field::{Field, Visit}};
use tracing_subscriber::{EnvFilter, Layer, layer::{Context, SubscriberExt}, util::SubscriberInitExt};

use crate::redact::redact;

const CAPACITY: usize = 5000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Info,
    Warn,
    Error,
}

impl Severity {
    pub fn tag(self) -> &'static str {
        match self {
            Self::Info => "INF",
            Self::Warn => "WRN",
            Self::Error => "ERR",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Line {
    pub at: DateTime<Local>,
    pub severity: Severity,
    pub module: String,
    pub text: String,
}

impl std::fmt::Display for Line {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} {} [{}] {}", self.at.format("%H:%M:%S%.3f"), self.severity.tag(), self.module, self.text)
    }
}

#[derive(Default)]
pub struct Filter {
    pub severity: Option<Severity>,
    pub module: Option<String>,
    pattern: Option<Regex>,
}

impl Filter {
    /// `text` is a case-insensitive regex; an invalid one is searched literally,
    /// so half-typed patterns still filter.
    pub fn new(text: &str, severity: Option<Severity>, module: Option<String>) -> Self {
        let build = |p: &str| RegexBuilder::new(p).case_insensitive(true).size_limit(1 << 20).build();
        let pattern = (!text.is_empty()).then(|| build(text).or_else(|_| build(&regex::escape(text))).ok()).flatten();
        Self { severity, module, pattern }
    }

    fn matches(&self, line: &Line) -> bool {
        self.severity.is_none_or(|s| s == line.severity)
            && self.module.as_ref().is_none_or(|m| *m == line.module)
            && self.pattern.as_ref().is_none_or(|p| p.is_match(&line.text) || p.is_match(&line.module))
    }
}

#[derive(Clone, Default)]
pub struct LogBuffer {
    lines: Arc<Mutex<VecDeque<Line>>>,
    revision: Arc<AtomicU64>,
}

impl LogBuffer {
    fn lock(&self) -> std::sync::MutexGuard<'_, VecDeque<Line>> {
        self.lines.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn push(&self, line: Line) {
        let mut lines = self.lock();
        if lines.len() == CAPACITY {
            lines.pop_front();
        }
        lines.push_back(line);
        self.revision.fetch_add(1, Ordering::Release);
    }

    /// Changes whenever the content does, so the UI can skip idle refreshes.
    pub fn revision(&self) -> u64 {
        self.revision.load(Ordering::Acquire)
    }

    pub fn clear(&self) {
        self.lock().clear();
        self.revision.fetch_add(1, Ordering::Release);
    }

    pub fn select(&self, filter: &Filter) -> Vec<Line> {
        self.lock().iter().filter(|l| filter.matches(l)).cloned().collect()
    }

    pub fn modules(&self) -> Vec<String> {
        let mut names: Vec<_> = self.lock().iter().map(|l| l.module.clone()).collect();
        names.sort_unstable();
        names.dedup();
        names
    }
}

struct BufferLayer {
    buffer: LogBuffer,
    file: Option<Mutex<File>>,
}

#[derive(Default)]
struct Message(String);

impl Visit for Message {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        let _ = if field.name() == "message" {
            // Fields may be recorded before the message.
            let fields = std::mem::take(&mut self.0);
            write!(self.0, "{value:?}{fields}")
        } else {
            write!(self.0, " {}={value:?}", field.name())
        };
    }
}

impl<S: Subscriber> Layer<S> for BufferLayer {
    fn on_event(&self, event: &Event<'_>, _: Context<'_, S>) {
        let mut message = Message::default();
        event.record(&mut message);
        let severity = match *event.metadata().level() {
            Level::ERROR => Severity::Error,
            Level::WARN => Severity::Warn,
            _ => Severity::Info,
        };
        let module = event.metadata().target().rsplit("::").next().unwrap_or("app").to_owned();
        let line = Line { at: Local::now(), severity, module, text: redact(&message.0).into_owned() };
        if let Some(file) = &self.file {
            let _ = writeln!(file.lock().unwrap_or_else(PoisonError::into_inner), "{line}");
        }
        #[cfg(target_arch = "wasm32")]
        web_sys::console::log_1(&line.to_string().into());
        self.buffer.push(line);
    }
}

/// Installs the logger. `USBRIDGE_LOG` takes a `tracing` filter.
pub fn install(file: &Path) -> LogBuffer {
    let buffer = LogBuffer::default();
    let layer = BufferLayer { buffer: buffer.clone(), file: File::create(file).ok().map(Mutex::new) };
    let filter = EnvFilter::try_from_env("USBRIDGE_LOG").unwrap_or_else(|_| EnvFilter::new("warn,usbridge_core=info,usbridge_client=info,network=info,storage=info,sync=info,account=info,video=info,usb=info,audio=info"));
    let _ = tracing_subscriber::registry().with(filter).with(layer).try_init();
    buffer
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(severity: Severity, module: &str, text: &str) -> Line {
        Line { at: Local::now(), severity, module: module.into(), text: text.into() }
    }

    #[test]
    fn filters_by_level_module_and_pattern() {
        let log = LogBuffer::default();
        log.push(line(Severity::Info, "video", "decoder ready"));
        log.push(line(Severity::Error, "usb", "claim failed (busy)"));
        let count = |f: Filter| log.select(&f).len();
        assert_eq!(count(Filter::new("", None, None)), 2);
        assert_eq!(count(Filter::new("", Some(Severity::Error), None)), 1);
        assert_eq!(count(Filter::new("DEC.*ready", None, None)), 1);
        assert_eq!(count(Filter::new("(busy", None, None)), 1, "invalid regex is literal");
        assert_eq!(count(Filter::new("", None, Some("usb".into()))), 1);
        assert_eq!(log.modules(), ["usb", "video"]);
    }

    #[test]
    fn layer_redacts_and_formats_fields() {
        let buffer = LogBuffer::default();
        let layer = BufferLayer { buffer: buffer.clone(), file: None };
        tracing::subscriber::with_default(tracing_subscriber::registry().with(layer), || {
            tracing::warn!(target: "a::network", code = 7, "master_key=abcdef0123456789");
        });
        let lines = buffer.select(&Filter::default());
        assert_eq!((lines[0].module.as_str(), lines[0].severity), ("network", Severity::Warn));
        assert_eq!(lines[0].text, "master_key=abcd…6789 code=7");
    }

    #[test]
    fn buffer_is_bounded_and_revisioned() {
        let log = LogBuffer::default();
        for _ in 0..CAPACITY + 1 {
            log.push(line(Severity::Info, "m", "x"));
        }
        assert_eq!(log.select(&Filter::default()).len(), CAPACITY);
        let before = log.revision();
        log.clear();
        assert_ne!(log.revision(), before);
    }
}
