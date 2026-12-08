//! Errors reported by the web frontend (uncaught errors, rejected promises, failed commands).
//!
//! The frontend has no log of its own: it sends a [`FrontendReport`] through the
//! `log_frontend_error` command and [`record`] writes it into the app log. The payload is
//! untrusted: unknown fields are rejected, every text is capped before redaction, identifiers are
//! reduced to `[a-z0-9_]`, and a rate limit keeps a looping error from flooding the file.
//!
//! The wire format is pinned by `tests/frontend-report.contract.json`, shared with the
//! TypeScript side (`src/core/log.ts`).

use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde::Deserialize;

/// Characters kept of the error message before redaction.
pub const MAX_MESSAGE_CHARS: usize = 512;
/// Characters kept of the script URL (query and fragment are dropped first).
pub const MAX_SOURCE_CHARS: usize = 256;
/// Characters kept of the stack trace; [`super::redact::clean_field`] caps further.
pub const MAX_STACK_CHARS: usize = 2048;
/// Lines kept of the stack trace.
pub const MAX_STACK_LINES: usize = 12;
/// Characters kept of command names and error kinds.
pub const MAX_IDENT_CHARS: usize = 64;
/// Reports written per [`RATE_WINDOW`]; further ones are counted and summarised.
pub const RATE_LIMIT: u32 = 20;
/// Length of one rate-limit window.
pub const RATE_WINDOW: Duration = Duration::from_secs(60);

/// What went wrong in the frontend.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FrontendErrorKind {
    /// Uncaught exception (`window.onerror`).
    Error,
    /// Unhandled promise rejection.
    Rejection,
    /// A Tauri command call failed.
    Invoke,
}

/// One report from the frontend. Arguments of failed commands are never part of it: they can
/// carry tokens.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FrontendReport {
    pub kind: FrontendErrorKind,
    pub message: String,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub line: Option<u32>,
    #[serde(default)]
    pub column: Option<u32>,
    #[serde(default)]
    pub stack: Option<String>,
    /// Name of the failed command (`invoke` only).
    #[serde(default)]
    pub command: Option<String>,
    /// `CmdError.kind` of the failed command (`invoke` only).
    #[serde(default)]
    pub error_kind: Option<String>,
}

/// Fixed-window rate limit; `now` is passed in so tests need no clock.
#[derive(Debug, Default)]
pub struct RateLimit {
    window_start: Option<Instant>,
    written: u32,
    dropped: u32,
}

/// Outcome of [`RateLimit::admit`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Admission {
    /// Whether this report may be written.
    pub write: bool,
    /// Reports dropped in the previous window, to be summarised once.
    pub dropped_before: u32,
}

impl RateLimit {
    pub fn admit(&mut self, now: Instant) -> Admission {
        let mut dropped_before = 0;
        let expired = self
            .window_start
            .is_none_or(|start| now.saturating_duration_since(start) >= RATE_WINDOW);
        if expired {
            dropped_before = self.dropped;
            self.window_start = Some(now);
            self.written = 0;
            self.dropped = 0;
        }
        let write = self.written < RATE_LIMIT;
        if write {
            self.written += 1;
        } else {
            self.dropped += 1;
        }
        Admission {
            write,
            dropped_before,
        }
    }
}

static LIMIT: Mutex<RateLimit> = Mutex::new(RateLimit {
    window_start: None,
    written: 0,
    dropped: 0,
});

/// Writes the report into the app log, subject to the global rate limit. Returns whether it was
/// written.
pub fn record(report: &FrontendReport) -> bool {
    let admission = LIMIT
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .admit(Instant::now());
    write_admitted(report, admission)
}

/// Writes `report` according to `admission`; split from [`record`] for tests.
pub fn write_admitted(report: &FrontendReport, admission: Admission) -> bool {
    if admission.dropped_before > 0 {
        tracing::warn!(
            event = "frontend_reports_dropped",
            component = "frontend",
            count = admission.dropped_before,
            "frontend reports over the rate limit were dropped"
        );
    }
    if admission.write {
        write(report);
    }
    admission.write
}

fn write(report: &FrontendReport) {
    let message = cap(&report.message, MAX_MESSAGE_CHARS);
    let source = report.source.as_deref().map(source_url);
    let stack = report.stack.as_deref().map(stack_trace);
    match report.kind {
        FrontendErrorKind::Error | FrontendErrorKind::Rejection => {
            let kind = if report.kind == FrontendErrorKind::Error {
                "error"
            } else {
                "rejection"
            };
            tracing::error!(
                event = "frontend_error",
                component = "frontend",
                kind,
                source = source.as_deref(),
                line = report.line,
                column = report.column,
                stack = stack.as_deref(),
                "{message}"
            );
        }
        FrontendErrorKind::Invoke => {
            let command = report.command.as_deref().and_then(ident);
            let error_kind = report.error_kind.as_deref().and_then(ident);
            tracing::warn!(
                event = "invoke_failed",
                component = "frontend",
                command = command.as_deref(),
                error_kind = error_kind.as_deref(),
                "{message}"
            );
        }
    }
}

fn cap(value: &str, max: usize) -> String {
    value.chars().take(max).collect()
}

/// Script URL without query or fragment (they can carry anything).
fn source_url(value: &str) -> String {
    let end = value.find(['?', '#']).unwrap_or(value.len());
    cap(&value[..end], MAX_SOURCE_CHARS)
}

fn stack_trace(value: &str) -> String {
    let lines: Vec<&str> = value.lines().take(MAX_STACK_LINES).collect();
    cap(&lines.join("\n"), MAX_STACK_CHARS)
}

/// Command names and error kinds are snake-case identifiers; anything else is dropped.
fn ident(value: &str) -> Option<String> {
    let kept: String = value
        .chars()
        .filter(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == '_')
        .take(MAX_IDENT_CHARS)
        .collect();
    (!kept.is_empty()).then_some(kept)
}
