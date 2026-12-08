//! `tracing` layer that turns events into fixed-schema JSON lines.
//!
//! One line per event, keys always present and in this order (schema [`SCHEMA_VERSION`], shared
//! by the app and every service; `docs/logging.md`):
//!
//! | key         | content                                                              |
//! |-------------|----------------------------------------------------------------------|
//! | `v`         | schema version                                                       |
//! | `ts`        | UTC time, RFC 3339 with milliseconds (`2026-11-16T10:00:00.123Z`)    |
//! | `seq`       | per-process sequence number, starts at 1 (orders lines of one `ts`)  |
//! | `level`     | `error`, `warn`, `info`, `debug` or `trace`                          |
//! | `proc`      | writing process: `app`, `classifier`, `dispatcher`, `satellite`      |
//! | `pid`       | operating system process id                                          |
//! | `component` | `component` field, else the module below the crate (`forge`, `sync`)  |
//! | `event`     | `event` field (`token_check`, `dispatch.host_wait`), else `log`       |
//! | `cid`       | `cid` field, else the id of the enclosing [`super::correlation_span`]  |
//! | `run_id`    | `run_id` field (one issue attempt) or null                           |
//! | `issue`     | `issue` field (`<account>/<owner>/<repo>#<n>`) or null                |
//! | `span`      | `span` field (name of a timed step) or null                          |
//! | `audit`     | `true` for events on [`super::AUDIT_TARGET`]                          |
//! | `msg`       | the message text or null                                              |
//! | `ctx`       | every other field, typed, redacted, escaped and length-capped        |

use std::fmt::{self, Write as _};
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};

use serde_json::{Map, Value};
use time::OffsetDateTime;
use time::macros::format_description;
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id};
use tracing::subscriber::Interest;
use tracing::{Event, Level, Metadata, Subscriber};
use tracing_subscriber::layer::{Context, Layer};
use tracing_subscriber::registry::LookupSpan;

use super::redact::{REDACTED, clean_field, is_sensitive_key, is_token_count_key};
use super::writer::LineSink;
use super::{AUDIT_TARGET, CORRELATION_SPAN, CORRELATION_TARGET, LogLevel};

/// Version of the line schema in the `v` key.
pub const SCHEMA_VERSION: u32 = 2;
/// Fields lifted out of `ctx` to top-level keys (null when absent).
const TOP_LEVEL_FIELDS: [&str; 3] = ["run_id", "issue", "span"];

/// More context fields than this are dropped (and counted in `ctx._dropped`).
pub const MAX_CTX_FIELDS: usize = 32;
const MAX_KEY_CHARS: usize = 64;

/// Correlation id stored on a correlation span.
struct Cid(String);

/// The JSON-lines layer. Level is shared so settings can change it at runtime.
pub struct JsonLayer {
    sink: Arc<dyn LineSink>,
    level: Arc<AtomicU8>,
    proc: &'static str,
    seq: AtomicU64,
    /// Also print a short human line to stderr (a service started in a terminal).
    echo: bool,
}

impl JsonLayer {
    pub fn new(
        sink: Arc<dyn LineSink>,
        level: Arc<AtomicU8>,
        proc: &'static str,
        echo: bool,
    ) -> Self {
        Self {
            sink,
            level,
            proc,
            seq: AtomicU64::new(1),
            echo,
        }
    }

    fn passes(&self, metadata: &Metadata<'_>) -> bool {
        let target = metadata.target();
        if target == AUDIT_TARGET {
            return true;
        }
        if metadata.is_span() {
            return target == CORRELATION_TARGET && metadata.name() == CORRELATION_SPAN;
        }
        let configured = self.level.load(Ordering::Relaxed);
        let own = target.starts_with("gitoodo");
        // Dependencies only contribute warnings and errors, whatever the configured level.
        let limit = if own {
            configured
        } else {
            configured.min(LogLevel::Warn as u8)
        };
        rank(metadata.level()) <= limit
    }
}

/// Same order as [`LogLevel`]: error = 1 ... trace = 5.
fn rank(level: &Level) -> u8 {
    match *level {
        Level::ERROR => LogLevel::Error as u8,
        Level::WARN => LogLevel::Warn as u8,
        Level::INFO => LogLevel::Info as u8,
        Level::DEBUG => LogLevel::Debug as u8,
        Level::TRACE => LogLevel::Trace as u8,
    }
}

fn level_name(level: &Level) -> &'static str {
    match *level {
        Level::ERROR => "error",
        Level::WARN => "warn",
        Level::INFO => "info",
        Level::DEBUG => "debug",
        Level::TRACE => "trace",
    }
}

/// `gitoodo_core::forge::http` -> `forge`; other crates -> their crate name.
fn component_from_target(target: &str) -> &str {
    let mut parts = target.split("::");
    let first = parts.next().unwrap_or(target);
    if first.starts_with("gitoodo") {
        parts.next().unwrap_or(first)
    } else {
        first
    }
}

impl<S> Layer<S> for JsonLayer
where
    S: Subscriber + for<'a> LookupSpan<'a>,
{
    fn register_callsite(&self, _metadata: &'static Metadata<'static>) -> Interest {
        // The level can change at runtime, so every callsite is asked again each time.
        Interest::sometimes()
    }

    fn enabled(&self, metadata: &Metadata<'_>, _ctx: Context<'_, S>) -> bool {
        self.passes(metadata)
    }

    fn on_new_span(&self, attrs: &Attributes<'_>, id: &Id, ctx: Context<'_, S>) {
        if attrs.metadata().name() != CORRELATION_SPAN {
            return;
        }
        let mut fields = Fields::default();
        attrs.record(&mut fields);
        if let (Some(Value::String(cid)), Some(span)) = (fields.ctx.remove("cid"), ctx.span(id)) {
            span.extensions_mut().insert(Cid(cid));
        }
    }

    fn on_event(&self, event: &Event<'_>, ctx: Context<'_, S>) {
        let mut fields = Fields::default();
        event.record(&mut fields);
        // A `cid` field on the event (a classifier decision the dispatcher refers to) wins over
        // the enclosing correlation span.
        let cid = match fields.ctx.remove("cid") {
            Some(Value::String(cid)) => Some(cid),
            _ => ctx.event_scope(event).and_then(|scope| {
                scope
                    .into_iter()
                    .find_map(|span| span.extensions().get::<Cid>().map(|c| c.0.clone()))
            }),
        };
        let metadata = event.metadata();
        let [run_id, issue, span] = TOP_LEVEL_FIELDS.map(|key| fields.ctx.remove(key));
        let line = Line {
            seq: self.seq.fetch_add(1, Ordering::Relaxed),
            proc: self.proc,
            run_id,
            issue,
            span,
            level: level_name(metadata.level()),
            component: fields
                .component
                .take()
                .unwrap_or_else(|| clean_field(component_from_target(metadata.target()))),
            event: fields.event.take().unwrap_or_else(|| "log".to_owned()),
            cid,
            audit: metadata.target() == AUDIT_TARGET,
            msg: fields.msg.take(),
            ctx: fields.finish(),
        };
        if self.echo {
            line.echo();
        }
        self.sink.send(line.render());
    }
}

struct Line {
    seq: u64,
    proc: &'static str,
    run_id: Option<Value>,
    issue: Option<Value>,
    span: Option<Value>,
    level: &'static str,
    component: String,
    event: String,
    cid: Option<String>,
    audit: bool,
    msg: Option<String>,
    ctx: Map<String, Value>,
}

/// `2026-11-16T10:00:00.123Z`: UTC, milliseconds, fixed width (sorts as text).
fn timestamp() -> String {
    OffsetDateTime::now_utc()
        .format(format_description!(
            "[year]-[month]-[day]T[hour]:[minute]:[second].[subsecond digits:3]Z"
        ))
        .unwrap_or_default()
}

impl Line {
    fn render(&self) -> Vec<u8> {
        let mut out = String::with_capacity(320);
        out.push('{');
        push_pair(&mut out, "v", &Value::from(SCHEMA_VERSION));
        push_pair(&mut out, "ts", &Value::String(timestamp()));
        push_pair(&mut out, "seq", &Value::from(self.seq));
        push_pair(&mut out, "level", &Value::from(self.level));
        push_pair(&mut out, "proc", &Value::from(self.proc));
        push_pair(&mut out, "pid", &Value::from(std::process::id()));
        push_pair(&mut out, "component", &Value::from(self.component.as_str()));
        push_pair(&mut out, "event", &Value::from(self.event.as_str()));
        push_pair(
            &mut out,
            "cid",
            &self.cid.as_deref().map_or(Value::Null, Value::from),
        );
        for (key, value) in [
            ("run_id", &self.run_id),
            ("issue", &self.issue),
            ("span", &self.span),
        ] {
            push_pair(&mut out, key, value.as_ref().unwrap_or(&Value::Null));
        }
        push_pair(&mut out, "audit", &Value::Bool(self.audit));
        push_pair(
            &mut out,
            "msg",
            &self.msg.as_deref().map_or(Value::Null, Value::from),
        );
        push_pair(&mut out, "ctx", &Value::Object(self.ctx.clone()));
        out.pop();
        out.push_str("}\n");
        out.into_bytes()
    }

    /// `gitoodo-dispatcher: warn dispatch.host_wait <issue>: <msg>` on stderr; the texts are
    /// already redacted.
    fn echo(&self) {
        use std::io::Write as _;
        let mut text = format!("gitoodo-{}: {} {}", self.proc, self.level, self.event);
        if let Some(Value::String(issue)) = &self.issue {
            write!(text, " {issue}").ok();
        }
        if let Some(msg) = &self.msg {
            write!(text, ": {msg}").ok();
        }
        let _ = writeln!(std::io::stderr(), "{text}");
    }
}

fn push_pair(out: &mut String, key: &str, value: &Value) {
    // serde_json escapes quotes, backslashes and C0 controls, so a value stays inside its string.
    let rendered = serde_json::to_string(value).unwrap_or_else(|_| "null".to_owned());
    write!(out, "\"{key}\":{rendered},").ok();
}

/// Line the writer emits when the queue overflowed.
pub fn dropped_line(count: u64) -> Vec<u8> {
    let mut ctx = Map::new();
    ctx.insert("count".into(), Value::from(count));
    Line {
        seq: 0,
        proc: super::process_name(),
        run_id: None,
        issue: None,
        span: None,
        level: "warn",
        component: "logging".into(),
        event: "log_lines_dropped".into(),
        cid: None,
        audit: false,
        msg: None,
        ctx,
    }
    .render()
}

#[derive(Default)]
struct Fields {
    component: Option<String>,
    event: Option<String>,
    msg: Option<String>,
    ctx: Map<String, Value>,
    dropped: u64,
}

impl Fields {
    fn finish(mut self) -> Map<String, Value> {
        if self.dropped > 0 {
            self.ctx
                .insert("_dropped".into(), Value::from(self.dropped));
        }
        self.ctx
    }

    fn put(&mut self, field: &Field, value: Value) {
        let name = field.name();
        // Token counter keys carry numeric telemetry only; redact non-numeric values on them as a
        // safety net in case text ever lands under such a field name.
        let redact = is_sensitive_key(name) || (is_token_count_key(name) && !value.is_number());
        let value = if redact { Value::from(REDACTED) } else { value };
        let as_text = || match &value {
            Value::String(s) => s.clone(),
            other => other.to_string(),
        };
        match name {
            "message" => self.msg = Some(as_text()),
            "event" => self.event = Some(as_text()),
            "component" => self.component = Some(as_text()),
            _ if self.ctx.len() >= MAX_CTX_FIELDS => self.dropped += 1,
            _ => {
                let key: String = clean_field(name).chars().take(MAX_KEY_CHARS).collect();
                self.ctx.insert(key, value);
            }
        }
    }

    fn put_text(&mut self, field: &Field, text: &str) {
        self.put(field, Value::String(clean_field(text)));
    }
}

impl Visit for Fields {
    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        self.put_text(field, &format!("{value:?}"));
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        self.put_text(field, value);
    }

    fn record_error(&mut self, field: &Field, value: &(dyn std::error::Error + 'static)) {
        let mut text = value.to_string();
        let mut source = value.source();
        while let Some(cause) = source {
            write!(text, ": {cause}").ok();
            source = cause.source();
        }
        self.put_text(field, &text);
    }

    fn record_i64(&mut self, field: &Field, value: i64) {
        self.put(field, Value::from(value));
    }

    fn record_u64(&mut self, field: &Field, value: u64) {
        self.put(field, Value::from(value));
    }

    fn record_bool(&mut self, field: &Field, value: bool) {
        self.put(field, Value::Bool(value));
    }

    fn record_f64(&mut self, field: &Field, value: f64) {
        self.put(field, Value::from(value));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn component_is_the_module_below_the_crate() {
        assert_eq!(component_from_target("gitoodo_core::forge::http"), "forge");
        assert_eq!(component_from_target("gitoodo_lib::accounts"), "accounts");
        assert_eq!(component_from_target("gitoodo::audit"), "audit");
        assert_eq!(component_from_target("hyper::client"), "hyper");
        assert_eq!(component_from_target("gitoodo_core"), "gitoodo_core");
    }

    #[test]
    fn dropped_line_follows_the_schema() {
        let line = String::from_utf8(dropped_line(3)).unwrap();
        assert!(line.ends_with('\n'));
        let value: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(value["event"], "log_lines_dropped");
        assert_eq!(value["ctx"]["count"], 3);
        assert_eq!(value["cid"], Value::Null);
        assert_eq!(value["v"], SCHEMA_VERSION);
    }

    #[test]
    fn timestamp_has_milliseconds_in_utc() {
        let ts = timestamp();
        assert_eq!(ts.len(), "2026-11-16T10:00:00.123Z".len(), "{ts}");
        assert!(ts.ends_with('Z'));
        assert!(OffsetDateTime::parse(&ts, &time::format_description::well_known::Rfc3339).is_ok());
    }
}
