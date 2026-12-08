//! Structured log of the app and every service: JSON lines through `tracing`, one file per
//! process in [`crate::paths::log_dir`]: `gitoodo.log` (app, [`init`]) and `<proc>.jsonl`
//! (`classifier`, `dispatcher`, `satellite`; [`init_service`]). All files share one schema
//! (`layer.rs`, `docs/logging.md`).
//!
//! # Writing events
//! Use the normal `tracing` macros with an `event` field naming the event type (snake case in
//! the app, stable dotted names such as `dispatch.host_wait` in the services); the fields
//! `run_id`, `issue` and `span` become top-level keys, everything else becomes context:
//!
//! ```
//! tracing::warn!(event = "token_check", status = 401u16, host = "codeberg.org", "token rejected");
//! ```
//!
//! - `component` defaults to the module below the crate (`forge`, `sync`, `accounts`); set a
//!   `component` field to override it.
//! - Correlation: wrap one command or sync run in [`correlation_span`]; every event inside it,
//!   including nested async code instrumented with the span, carries the same `cid`.
//! - Audit: events with `target: AUDIT_TARGET` are written at every configured level and marked
//!   `"audit": true`.
//! - Secrets: never log tokens or bodies on purpose. As a safety net, [`redact`] removes them
//!   centrally: sensitive field names, every [`crate::secrets::Token`] value, and credential
//!   patterns. Control characters are escaped and values capped (see [`redact::clean_field`]).
//!
//! # Level criteria
//! - `error`: an operation the user asked for or relies on failed and the app cannot recover on
//!   its own (token rejected while adding an account, keychain write failed, settings not saved,
//!   panic).
//! - `warn`: something failed but the app carries on or retries (one sync run failed and will be
//!   retried, rate limit hit, corrupt file replaced by defaults, a malformed question skipped).
//! - `info`: state changes worth knowing in a support case, at most a few per user action or sync
//!   run (account added, settings changed, sync run finished with counts, app start/stop).
//! - `debug`: detail to trace a problem: individual requests (method, host, path without query),
//!   timings, decisions taken. Off in release builds unless switched on.
//! - `trace`: not used by the app; available for local investigation only.
//!
//! # Level selection
//! The environment variable [`ENV_VAR`] (`error` ... `trace`) wins over the `log_level` setting;
//! without either, release builds log `info` and debug builds `debug`. Dependencies contribute
//! only warnings and errors.
//!
//! # Storage
//! Each file rotates at [`writer::DEFAULT_MAX_FILE_BYTES`]; [`writer::DEFAULT_MAX_FILES`] rotated
//! generations are kept, older ones deleted, so one process holds at most 20 MiB. On top, the
//! whole folder has a disk budget (default 75 MiB, files older than 14 days are deleted), enforced
//! at start and every 6 hours by every process ([`budget`]). Writing happens on a background
//! thread; if the directory is not writable, lines are discarded and the process keeps running.

pub mod budget;
pub mod excerpt;
pub mod frontend;
mod layer;
pub mod live;
pub mod mirror;
pub mod question;
pub mod redact;
pub mod run;
pub mod share;
pub mod startup;
pub mod throttle;
pub mod timeline;
pub mod transcript;
pub mod writer;

use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tracing::Subscriber;
use tracing_subscriber::layer::SubscriberExt as _;

pub use layer::{MAX_CTX_FIELDS, SCHEMA_VERSION};
pub use redact::register_secret;
pub use writer::{FileSink, LOG_FILE_NAME, LineSink};

/// Environment variable that overrides the configured level, e.g. `GITOODO_LOG=debug`.
pub const ENV_VAR: &str = "GITOODO_LOG";
/// Target for audit events (account added, removed, renewed; token deleted). They bypass the
/// level filter and are marked `"audit": true`:
/// `tracing::info!(target: AUDIT_TARGET, event = "account_added", account_id = %id)`.
pub const AUDIT_TARGET: &str = "gitoodo::audit";
const CORRELATION_TARGET: &str = module_path!();
const CORRELATION_SPAN: &str = "correlation";
const FLUSH_TIMEOUT: Duration = Duration::from_secs(2);

/// Log verbosity, from least to most detailed (see the module docs for the criteria).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[repr(u8)]
pub enum LogLevel {
    Error = 1,
    Warn = 2,
    Info = 3,
    Debug = 4,
    Trace = 5,
}

impl FromStr for LogLevel {
    type Err = ();

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.trim().to_ascii_lowercase().as_str() {
            "error" => Ok(Self::Error),
            "warn" | "warning" => Ok(Self::Warn),
            "info" => Ok(Self::Info),
            "debug" => Ok(Self::Debug),
            "trace" => Ok(Self::Trace),
            _ => Err(()),
        }
    }
}

/// Effective level: a valid environment value, else the setting, else the build default.
#[must_use]
pub fn resolve_level(env: Option<&str>, setting: Option<LogLevel>, debug_build: bool) -> LogLevel {
    env.and_then(|v| v.parse().ok())
        .or(setting)
        .unwrap_or(if debug_build {
            LogLevel::Debug
        } else {
            LogLevel::Info
        })
}

fn level_for(setting: Option<LogLevel>) -> LogLevel {
    let env = std::env::var(ENV_VAR).ok();
    resolve_level(env.as_deref(), setting, cfg!(debug_assertions))
}

struct Logger {
    level: Arc<AtomicU8>,
    sink: FileSink,
    proc: &'static str,
}

static LOGGER: OnceLock<Logger> = OnceLock::new();

/// Process name of the app in the `proc` key.
pub const APP_PROC: &str = "app";

/// The `proc` value of this process: the name given to [`init`] / [`init_service`], else `app`.
#[must_use]
pub fn process_name() -> &'static str {
    LOGGER.get().map_or(APP_PROC, |logger| logger.proc)
}

/// Subscriber with the JSON layer writing to `sink` as the app; [`init`] installs it globally,
/// tests use it scoped.
pub fn subscriber(sink: Arc<dyn LineSink>, level: Arc<AtomicU8>) -> impl Subscriber + Send + Sync {
    subscriber_for(APP_PROC, false, sink, level)
}

/// Subscriber for process `proc`; `echo` also prints short lines to stderr.
pub fn subscriber_for(
    proc: &'static str,
    echo: bool,
    sink: Arc<dyn LineSink>,
    level: Arc<AtomicU8>,
) -> impl Subscriber + Send + Sync {
    #[cfg(test)]
    keep_callsites_enabled();
    tracing_subscriber::registry().with(layer::JsonLayer::new(sink, level, proc, echo))
}

/// Test-only: tests capture logs with thread-scoped subscribers while running in parallel. The
/// tracing callsite registry rebuilds its cached interest and max level non-atomically, so a
/// rebuild racing with another test's scoped subscriber can leave a callsite disabled and lose
/// events. A process-wide registry subscriber is always part of every rebuild, which keeps the
/// max level at TRACE and no callsite ever cached as "never"; scoped subscribers still take
/// precedence on their thread, so each test sees only its own events.
fn keep_callsites_enabled() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        tracing::subscriber::set_global_default(tracing_subscriber::registry()).ok();
    });
}

/// Test support for other crates: the JSON lines `f` logs on this thread as process `proc`,
/// parsed. Not for production use (it installs an empty global subscriber, see
/// `keep_callsites_enabled`).
#[doc(hidden)]
pub fn capture_json(proc: &'static str, f: impl FnOnce()) -> Vec<serde_json::Value> {
    struct Sink(std::sync::Mutex<Vec<Vec<u8>>>);
    impl LineSink for Sink {
        fn send(&self, line: Vec<u8>) {
            self.0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(line);
        }
    }
    keep_callsites_enabled();
    let sink = Arc::new(Sink(std::sync::Mutex::default()));
    let level = Arc::new(AtomicU8::new(LogLevel::Debug as u8));
    tracing::subscriber::with_default(
        tracing_subscriber::registry().with(layer::JsonLayer::new(
            sink.clone(),
            level,
            proc,
            false,
        )),
        f,
    );
    let lines = std::mem::take(
        &mut *sink
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner),
    );
    lines
        .iter()
        .filter_map(|l| serde_json::from_slice(l).ok())
        .collect()
}

/// Starts the app's logging into `<dir>/gitoodo.log`, installs the panic hook and starts the
/// budget cleanup of `dir`. Returns `false` (and leaves the app unaffected) when a global
/// subscriber already exists.
pub fn init(dir: &Path, setting: Option<LogLevel>) -> bool {
    start(dir, APP_PROC, LOG_FILE_NAME, setting, false)
}

/// Starts a service's logging into `<log dir>/<proc>.jsonl` ([`crate::paths::log_dir`]): level
/// from [`ENV_VAR`] or the `log_level` setting, panic hook, budget cleanup now and every 6 hours.
/// Started from a terminal, short lines are echoed to stderr as well. Returns the log folder, or
/// `None` when it cannot be resolved or logging was already set up.
pub fn init_service(proc: &'static str) -> Option<PathBuf> {
    let dir = crate::paths::log_dir().ok()?;
    let setting = crate::paths::config_dir()
        .ok()
        .and_then(|config| crate::store::settings::load_settings(&config).ok())
        .and_then(|outcome| outcome.settings.log_level);
    let echo = std::io::IsTerminal::is_terminal(&std::io::stderr());
    let file = format!("{proc}.jsonl");
    start(&dir, proc, &file, setting, echo).then_some(dir)
}

fn start(
    dir: &Path,
    proc: &'static str,
    file: &str,
    setting: Option<LogLevel>,
    echo: bool,
) -> bool {
    let level = Arc::new(AtomicU8::new(level_for(setting) as u8));
    let sink = FileSink::start(
        dir,
        file,
        writer::DEFAULT_MAX_FILE_BYTES,
        writer::DEFAULT_MAX_FILES,
    );
    let subscriber = subscriber_for(proc, echo, Arc::new(sink.clone()), Arc::clone(&level));
    if tracing::subscriber::set_global_default(subscriber).is_err() {
        return false;
    }
    LOGGER.set(Logger { level, sink, proc }).ok();
    if proc == APP_PROC {
        install_panic_hook();
    } else {
        install_service_panic_hook(proc);
    }
    budget::start_cleanup(dir.to_path_buf(), budget::Budget::configured);
    true
}

/// Re-evaluates the level after the `log_level` setting changed. Returns the effective level.
pub fn apply_level_setting(setting: Option<LogLevel>) -> LogLevel {
    let level = level_for(setting);
    if let Some(logger) = LOGGER.get() {
        logger.level.store(level as u8, Ordering::Relaxed);
    }
    level
}

/// Waits briefly until queued lines are on disk.
pub fn flush() {
    if let Some(logger) = LOGGER.get() {
        logger.sink.flush(FLUSH_TIMEOUT);
    }
}

/// New correlation id: `<kind>-<16 hex digits>`, unique within the process and random across
/// runs.
#[must_use]
pub fn new_correlation_id(kind: &str) -> String {
    use std::hash::{BuildHasher as _, Hasher as _};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    static SEED: OnceLock<std::collections::hash_map::RandomState> = OnceLock::new();
    let mut hasher = SEED.get_or_init(Default::default).build_hasher();
    hasher.write_u64(COUNTER.fetch_add(1, Ordering::Relaxed));
    let kind: String = kind
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
        .take(32)
        .collect();
    format!("{kind}-{:016x}", hasher.finish())
}

/// Span that gives every event inside it the same correlation id. Enter it for a synchronous
/// command, or attach it with `tracing::Instrument::instrument` for async work:
///
/// ```
/// use tracing::Instrument as _;
/// # async fn run() {}
/// # async fn demo() {
/// run().instrument(gitoodo_core::logging::correlation_span("sync")).await;
/// # }
/// ```
#[must_use]
pub fn correlation_span(kind: &str) -> tracing::Span {
    let cid = new_correlation_id(kind);
    tracing::span!(target: CORRELATION_TARGET, tracing::Level::ERROR, "correlation", cid = %cid)
}

/// Host (and port) of a URL for logging: no scheme, userinfo, path or query. A value without a
/// scheme is read as `https://<value>`; anything unparsable becomes `"invalid"`.
#[must_use]
pub fn host_of(url: &str) -> String {
    let url = url.trim();
    let candidate = if url.contains("://") {
        url.to_owned()
    } else {
        format!("https://{url}")
    };
    match url::Url::parse(&candidate) {
        Ok(parsed) => match (parsed.host_str(), parsed.port()) {
            (Some(host), Some(port)) => format!("{host}:{port}"),
            (Some(host), None) => host.to_owned(),
            _ => "invalid".to_owned(),
        },
        Err(_) => "invalid".to_owned(),
    }
}

/// The one stderr line of a service panic: location and the redacted payload. Services write
/// their stderr into `<service>.stderr.log`, so it must never carry a raw payload (#749).
#[must_use]
pub fn service_panic_line(proc: &str, location: Option<&str>, payload: &str) -> String {
    format!(
        "gitoodo-{proc}: panic at {}: {}",
        location.unwrap_or("unknown location"),
        redact::clean_field(payload)
    )
}

/// A service's panic hook: the `panic` event as in [`install_panic_hook`], then one redacted
/// line on stderr (and a backtrace when `RUST_BACKTRACE` asks for one) instead of the default
/// output with the raw payload.
fn install_service_panic_hook(proc: &'static str) {
    std::panic::set_hook(Box::new(move |info| {
        let location = info
            .location()
            .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()));
        let payload = panic_payload(info);
        tracing::error!(
            event = "panic",
            component = "panic",
            location = location.as_deref(),
            payload,
            "panic"
        );
        flush();
        let mut stderr = std::io::stderr().lock();
        let _ = std::io::Write::write_fmt(
            &mut stderr,
            format_args!(
                "{}\n",
                service_panic_line(proc, location.as_deref(), payload)
            ),
        );
        let trace = std::backtrace::Backtrace::capture();
        if trace.status() == std::backtrace::BacktraceStatus::Captured {
            let _ = std::io::Write::write_fmt(&mut stderr, format_args!("{trace}\n"));
        }
    }));
}

fn panic_payload<'a>(info: &'a std::panic::PanicHookInfo<'_>) -> &'a str {
    info.payload()
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| info.payload().downcast_ref::<String>().map(String::as_str))
        .unwrap_or("non-string panic payload")
}

/// Logs panics with their location (and scrubbed message), flushes, then runs the previous hook.
pub fn install_panic_hook() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let location = info
            .location()
            .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()));
        let payload = panic_payload(info);
        tracing::error!(
            event = "panic",
            component = "panic",
            location = location.as_deref(),
            payload,
            "panic"
        );
        flush();
        previous(info);
    }));
}

#[cfg(test)]
mod tests;
