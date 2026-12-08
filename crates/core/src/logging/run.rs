//! Run IDs and timed steps of one issue attempt (#749, `docs/logging.md`).
//!
//! A run is one attempt at an issue: from the moment the dispatcher picks it up through the
//! worker, the pull request, the checks and the merge to the cleanup. Its [`new_run_id`] is on
//! every line of that attempt in every process (dispatcher, satellite, worker supervision) and
//! reaches the worker as [`RUN_ID_ENV`]. Each step is a span: a `span.start` line when it begins
//! and one `span.end` line with `duration_ms`, `result` ([`Outcome`]) and an `error_kind`, so the
//! read side (`gitoodo trace`, `gitoodo diagnose`, [`super::timeline`]) can tell where an issue
//! waits and how long each step takes.
//!
//! Steps that live inside one function use [`Step`]; steps that begin in one place and end in
//! another (the worker run, the wait for checks) use a [`SpanBook`]. Both take a [`Clock`], so
//! tests drive the time.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Instant;

/// Environment variable that carries the run ID into the worker process.
pub const RUN_ID_ENV: &str = "GITOODO_RUN_ID";

/// Event names of the run lines.
pub const SPAN_START: &str = "span.start";
pub const SPAN_END: &str = "span.end";
pub const RUN_START: &str = "run.start";
pub const RUN_END: &str = "run.end";

/// The named steps of a run, in their usual order.
pub const STEPS: [&str; 10] = [
    "queue.wait",
    "host.select",
    "clone.ensure",
    "worktree.create",
    "worker.spawn",
    "worker.run",
    "pr.open",
    "checks.wait",
    "merge",
    "cleanup",
];

/// Where a span sorts among the steps (#1424): a named step by its place in [`STEPS`], a part of
/// one (`clone.ensure/fetch`) right after it, anything else after all of them. The second value
/// tells a part from its step.
#[must_use]
pub fn step_rank(span: &str) -> (usize, bool) {
    let (step, part) = span
        .split_once('/')
        .map_or((span, false), |(step, _)| (step, true));
    (
        STEPS.iter().position(|s| *s == step).unwrap_or(STEPS.len()),
        part,
    )
}

/// Whether `span` is a part of a step (`clone.ensure/fetch`): it lies inside that step's span.
#[must_use]
pub fn is_part(span: &str) -> bool {
    span.contains('/')
}

/// Most spans a [`SpanBook`] keeps open; beyond it new spans are not tracked (a leak guard, a
/// dispatcher has far fewer runs at a time).
const MAX_OPEN: usize = 4096;

/// Crockford base32, lower case: no `i`, `l`, `o`, `u`.
const BASE32: &[u8; 32] = b"0123456789abcdefghjkmnpqrstvwxyz";

/// New run ID: `r-` and 10 base32 characters (50 random bits), e.g. `r-7k2m9q4xzt`.
#[must_use]
pub fn new_run_id() -> String {
    let mut bytes = [0u8; 8];
    if getrandom::fill(&mut bytes).is_err() {
        // No OS randomness: a process-unique fallback is still good enough to tell runs apart.
        bytes = fallback_bits().to_le_bytes();
    }
    run_id_from(u64::from_le_bytes(bytes))
}

/// The run ID of the 50 low bits of `bits`.
#[must_use]
pub fn run_id_from(bits: u64) -> String {
    let mut out = String::with_capacity(12);
    out.push_str("r-");
    for index in (0..10).rev() {
        let digit = (bits >> (index * 5)) & 0x1f;
        out.push(char::from(BASE32[usize::try_from(digit).unwrap_or(0)]));
    }
    out
}

/// Whether `text` has the shape of a run ID (`r-` and 10 base32 characters).
#[must_use]
pub fn is_run_id(text: &str) -> bool {
    text.strip_prefix("r-")
        .is_some_and(|rest| rest.len() == 10 && rest.bytes().all(|b| BASE32.contains(&b)))
}

fn fallback_bits() -> u64 {
    use std::hash::{BuildHasher as _, Hasher as _};
    static SEED: OnceLock<std::collections::hash_map::RandomState> = OnceLock::new();
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let mut hasher = SEED.get_or_init(Default::default).build_hasher();
    hasher.write_u64(COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
    hasher.finish()
}

/// How a step ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Ok,
    Error,
    Cancelled,
    Timeout,
}

impl Outcome {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Error => "error",
            Self::Cancelled => "cancelled",
            Self::Timeout => "timeout",
        }
    }
}

/// Monotonic milliseconds for span durations; tests use a fake.
pub trait Clock: Send + Sync {
    fn now_ms(&self) -> u64;
}

/// Milliseconds since the first use in this process.
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now_ms(&self) -> u64 {
        static START: OnceLock<Instant> = OnceLock::new();
        u64::try_from(START.get_or_init(Instant::now).elapsed().as_millis()).unwrap_or(u64::MAX)
    }
}

/// The process clock as a shared [`Clock`].
#[must_use]
pub fn system_clock() -> Arc<dyn Clock> {
    static CLOCK: OnceLock<Arc<dyn Clock>> = OnceLock::new();
    Arc::clone(CLOCK.get_or_init(|| Arc::new(SystemClock)))
}

/// Who a span belongs to: the run, its issue and the host it runs on (if it matters).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RunRef {
    pub run_id: String,
    pub issue: String,
    pub host: Option<String>,
}

impl RunRef {
    #[must_use]
    pub fn new(run_id: &str, issue: &str) -> Self {
        Self {
            run_id: run_id.to_owned(),
            issue: issue.to_owned(),
            host: None,
        }
    }

    #[must_use]
    pub fn on(mut self, host: &str) -> Self {
        self.host = Some(host.to_owned());
        self
    }
}

/// How a span ended, for [`span_end`].
#[derive(Debug, Clone, Copy)]
pub struct End<'a> {
    pub outcome: Outcome,
    /// Short machine category of a failure (`fetch_failed`, `checks_failed`, `exit_code`).
    pub kind: Option<&'a str>,
    /// Readable reason (redacted by the log layer).
    pub error: Option<&'a str>,
}

impl End<'_> {
    pub const OK: End<'static> = End {
        outcome: Outcome::Ok,
        kind: None,
        error: None,
    };
}

impl<'a> End<'a> {
    #[must_use]
    pub const fn failed(outcome: Outcome, kind: &'a str, error: Option<&'a str>) -> Self {
        Self {
            outcome,
            kind: Some(kind),
            error,
        }
    }
}

/// Logs the start of step `span`.
pub fn span_start(span: &str, run: &RunRef) {
    tracing::info!(
        event = SPAN_START,
        component = "run",
        span,
        run_id = run.run_id.as_str(),
        issue = run.issue.as_str(),
        host = run.host.as_deref(),
        "{span} started"
    );
}

/// Logs the end of step `span` after `duration_ms`: `info` when it went well, `warn` otherwise.
pub fn span_end(span: &str, run: &RunRef, duration_ms: u64, end: End<'_>) {
    macro_rules! emit {
        ($level:ident) => {
            tracing::$level!(
                event = SPAN_END,
                component = "run",
                span,
                run_id = run.run_id.as_str(),
                issue = run.issue.as_str(),
                host = run.host.as_deref(),
                duration_ms,
                result = end.outcome.as_str(),
                error_kind = end.kind,
                error = end.error,
                "{span} {} after {duration_ms} ms",
                end.outcome.as_str()
            )
        };
    }
    if end.outcome == Outcome::Ok {
        emit!(info);
    } else {
        emit!(warn);
    }
}

/// A step that starts and ends within one scope. Dropped without an end (an early return, a
/// cancelled future), it ends as `cancelled` with the kind `dropped`.
pub struct Step {
    name: &'static str,
    run: RunRef,
    clock: Arc<dyn Clock>,
    started: u64,
    done: bool,
}

impl Step {
    /// Starts step `name` on the process clock and logs `span.start`.
    #[must_use]
    pub fn start(name: &'static str, run: RunRef) -> Self {
        Self::start_with(system_clock(), name, run)
    }

    #[must_use]
    pub fn start_with(clock: Arc<dyn Clock>, name: &'static str, run: RunRef) -> Self {
        span_start(name, &run);
        let started = clock.now_ms();
        Self {
            name,
            run,
            clock,
            started,
            done: false,
        }
    }

    #[must_use]
    pub fn elapsed_ms(&self) -> u64 {
        self.clock.now_ms().saturating_sub(self.started)
    }

    /// Ends the step; returns its duration.
    pub fn end(mut self, end: End<'_>) -> u64 {
        self.finish(end)
    }

    pub fn ok(self) -> u64 {
        self.end(End::OK)
    }

    /// Ends the step as an error of `kind` with the readable `error`.
    pub fn fail(self, kind: &str, error: &str) -> u64 {
        self.end(End::failed(Outcome::Error, kind, Some(error)))
    }

    /// Ends the step with `result`: `Ok` as ok, `Err` as an error of `kind`.
    pub fn result<T, E: std::fmt::Display>(self, kind: &str, result: &Result<T, E>) -> u64 {
        match result {
            Ok(_) => self.ok(),
            Err(err) => self.fail(kind, &err.to_string()),
        }
    }

    fn finish(&mut self, end: End<'_>) -> u64 {
        self.done = true;
        let duration = self.elapsed_ms();
        span_end(self.name, &self.run, duration, end);
        duration
    }
}

impl Drop for Step {
    fn drop(&mut self) {
        if !self.done {
            self.finish(End::failed(Outcome::Cancelled, "dropped", None));
        }
    }
}

struct Open {
    run: RunRef,
    started: u64,
}

/// Spans that begin in one place and end in another, by run ID and step name.
pub struct SpanBook {
    clock: Arc<dyn Clock>,
    open: Mutex<HashMap<(String, &'static str), Open>>,
}

impl Default for SpanBook {
    fn default() -> Self {
        Self::new(system_clock())
    }
}

impl SpanBook {
    #[must_use]
    pub fn new(clock: Arc<dyn Clock>) -> Self {
        Self {
            clock,
            open: Mutex::new(HashMap::new()),
        }
    }

    fn map(&self) -> std::sync::MutexGuard<'_, HashMap<(String, &'static str), Open>> {
        self.open.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Opens step `name` of `run` and logs `span.start`; a step already open keeps its start.
    pub fn open(&self, name: &'static str, run: &RunRef) {
        let mut map = self.map();
        let key = (run.run_id.clone(), name);
        if run.run_id.is_empty() || map.contains_key(&key) || map.len() >= MAX_OPEN {
            return;
        }
        span_start(name, run);
        map.insert(
            key,
            Open {
                run: run.clone(),
                started: self.clock.now_ms(),
            },
        );
    }

    #[must_use]
    pub fn is_open(&self, name: &str, run_id: &str) -> bool {
        self.map().keys().any(|(id, n)| id == run_id && *n == name)
    }

    /// Ends step `name` of `run_id` and logs `span.end`; `None` when it was not open.
    pub fn close(&self, name: &str, run_id: &str, end: End<'_>) -> Option<u64> {
        let key = self
            .map()
            .keys()
            .find(|(id, n)| id == run_id && *n == name)
            .cloned()?;
        let open = self.map().remove(&key)?;
        let duration = self.clock.now_ms().saturating_sub(open.started);
        span_end(key.1, &open.run, duration, end);
        Some(duration)
    }

    /// Ends every open step of `run_id` (the run is over), oldest first.
    pub fn close_run(&self, run_id: &str, end: End<'_>) {
        let mut ended: Vec<((String, &'static str), Open)> = {
            let mut map = self.map();
            let keys: Vec<_> = map.keys().filter(|(id, _)| id == run_id).cloned().collect();
            keys.into_iter()
                .filter_map(|key| map.remove(&key).map(|open| (key, open)))
                .collect()
        };
        ended.sort_by_key(|(_, open)| open.started);
        let now = self.clock.now_ms();
        for ((_, name), open) in ended {
            span_end(name, &open.run, now.saturating_sub(open.started), end);
        }
    }

    /// Number of open spans (status and tests).
    #[must_use]
    pub fn len(&self) -> usize {
        self.map().len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// Waits that are logged once per change, not on every poll: a subject (`dispatch`, an issue
/// key) waits for one reason since a time; a new reason starts a new wait.
#[derive(Debug, Default)]
pub struct Waits {
    current: HashMap<String, (String, i64)>,
}

/// What [`Waits::note`] found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WaitChange {
    /// Same reason as before: nothing to log.
    Same,
    /// A new wait (or a new reason) since `since` (unix milliseconds); the earlier one, if any,
    /// with its reason and how long it lasted.
    Began {
        since: i64,
        ended: Option<(String, i64)>,
    },
}

/// Reasons that all mean "every slot it may use is taken". Between them a queued issue changes
/// from one poll to the next as workers start and end elsewhere; that is one wait, not a new one
/// each time (171 queued issues wrote half the dispatcher log that way).
const FULL: [&str; 4] = ["host_limit", "global_limit", "repo_share", "at_capacity"];

/// Whether going from `current` to `reason` continues the same wait.
fn same_wait(current: &str, reason: &str) -> bool {
    current == reason || (FULL.contains(&current) && FULL.contains(&reason))
}

impl Waits {
    /// `subject` waits for `reason` at `now_ms` (unix milliseconds). A change between the reasons
    /// that all mean the slots are full continues the wait under its first reason.
    pub fn note(&mut self, subject: &str, reason: &str, now_ms: i64) -> WaitChange {
        match self.current.get(subject) {
            Some((current, _)) if same_wait(current, reason) => WaitChange::Same,
            previous => {
                let ended = previous.map(|(r, since)| (r.clone(), now_ms.saturating_sub(*since)));
                self.current
                    .insert(subject.to_owned(), (reason.to_owned(), now_ms));
                WaitChange::Began {
                    since: now_ms,
                    ended,
                }
            }
        }
    }

    /// `subject` no longer waits: its reason and how long it waited, if it did.
    pub fn clear(&mut self, subject: &str, now_ms: i64) -> Option<(String, i64)> {
        self.current
            .remove(subject)
            .map(|(reason, since)| (reason, now_ms.saturating_sub(since)))
    }

    /// Subjects that wait now.
    pub fn subjects(&self) -> impl Iterator<Item = &str> {
        self.current.keys().map(String::as_str)
    }
}

/// Unix milliseconds of `at`.
#[must_use]
pub fn unix_ms(at: time::OffsetDateTime) -> i64 {
    i64::try_from(at.unix_timestamp_nanos() / 1_000_000).unwrap_or(i64::MAX)
}

/// `2026-11-16T10:00:00.123Z` of unix milliseconds (the `ts` format of the log lines).
#[must_use]
pub fn rfc3339_ms(ms: i64) -> String {
    use time::macros::format_description;
    time::OffsetDateTime::from_unix_timestamp_nanos(i128::from(ms) * 1_000_000)
        .ok()
        .and_then(|at| {
            at.format(format_description!(
                "[year]-[month]-[day]T[hour]:[minute]:[second].[subsecond digits:3]Z"
            ))
            .ok()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::logging::{LineSink, LogLevel, subscriber_for};
    use serde_json::Value;
    use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};

    #[derive(Default)]
    struct Sink(Mutex<Vec<String>>);

    impl LineSink for Sink {
        fn send(&self, line: Vec<u8>) {
            self.0
                .lock()
                .unwrap()
                .push(String::from_utf8(line).unwrap());
        }
    }

    #[derive(Default)]
    struct FakeClock(AtomicU64);

    impl FakeClock {
        fn advance(&self, ms: u64) {
            self.0.fetch_add(ms, Ordering::SeqCst);
        }
    }

    impl Clock for FakeClock {
        fn now_ms(&self) -> u64 {
            self.0.load(Ordering::SeqCst)
        }
    }

    fn capture(f: impl FnOnce()) -> Vec<Value> {
        let sink = Arc::new(Sink::default());
        let level = Arc::new(AtomicU8::new(LogLevel::Info as u8));
        tracing::subscriber::with_default(
            subscriber_for("dispatcher", false, sink.clone(), level),
            f,
        );
        let lines = sink.0.lock().unwrap().clone();
        lines
            .iter()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }

    #[test]
    fn run_ids_are_short_stable_in_shape_and_distinct() {
        let a = new_run_id();
        let b = new_run_id();
        assert!(is_run_id(&a), "{a}");
        assert_ne!(a, b);
        assert_eq!(run_id_from(0), "r-0000000000");
        assert_eq!(run_id_from(u64::MAX), "r-zzzzzzzzzz");
        assert_eq!(run_id_from(31), "r-000000000z");
        assert!(!is_run_id("r-0000000001x"));
        assert!(!is_run_id("r-000000000i"));
        assert!(!is_run_id("sync-0000000000"));
    }

    /// #1424: the parts of a step (`clone.ensure/fetch`) sort right after it, before the next
    /// step; unknown spans come last.
    #[test]
    fn parts_of_a_step_sort_right_after_it() {
        let mut spans = vec![
            "worker.spawn",
            "inputs.send",
            "clone.ensure/fetch",
            "worker.spawn/request",
            "clone.ensure",
            "worktree.create",
            "clone.ensure/connect",
        ];
        spans.sort_by_key(|s| step_rank(s));
        assert_eq!(
            spans,
            [
                "clone.ensure",
                "clone.ensure/fetch",
                "clone.ensure/connect",
                "worktree.create",
                "worker.spawn",
                "worker.spawn/request",
                "inputs.send",
            ]
        );
        assert!(is_part("clone.ensure/send") && !is_part("clone.ensure"));
    }

    #[test]
    fn a_step_reports_its_duration_on_the_fake_clock() {
        let clock = Arc::new(FakeClock::default());
        let lines = capture(|| {
            let step = Step::start_with(
                clock.clone(),
                "worktree.create",
                RunRef::new("r-abc", "acc/o/r#1").on("local"),
            );
            clock.advance(1250);
            assert_eq!(step.ok(), 1250);
            let failing = Step::start_with(
                clock.clone(),
                "clone.ensure",
                RunRef::new("r-abc", "acc/o/r#1"),
            );
            clock.advance(40);
            failing.fail(
                "fetch_failed",
                "token ghp_0123456789abcdefghijABCDEFGHIJ0123 refused",
            );
            let dropped = Step::start_with(
                clock.clone(),
                "worker.spawn",
                RunRef::new("r-abc", "acc/o/r#1"),
            );
            clock.advance(5);
            drop(dropped);
        });
        let ends: Vec<&Value> = lines.iter().filter(|l| l["event"] == SPAN_END).collect();
        assert_eq!(lines.len(), 6);
        assert_eq!(ends[0]["span"], "worktree.create");
        assert_eq!(ends[0]["run_id"], "r-abc");
        assert_eq!(ends[0]["issue"], "acc/o/r#1");
        assert_eq!(ends[0]["ctx"]["duration_ms"], 1250);
        assert_eq!(ends[0]["ctx"]["result"], "ok");
        assert_eq!(ends[0]["ctx"]["host"], "local");
        assert_eq!(ends[0]["level"], "info");
        assert_eq!(ends[1]["ctx"]["result"], "error");
        assert_eq!(ends[1]["ctx"]["error_kind"], "fetch_failed");
        assert_eq!(ends[1]["level"], "warn");
        assert!(!ends[1].to_string().contains("ghp_0123"), "{}", ends[1]);
        assert_eq!(ends[2]["ctx"]["result"], "cancelled");
        assert_eq!(ends[2]["ctx"]["error_kind"], "dropped");
        assert_eq!(ends[2]["ctx"]["duration_ms"], 5);
    }

    #[test]
    fn a_span_book_times_spans_across_calls_and_closes_a_run() {
        let clock = Arc::new(FakeClock::default());
        let book = SpanBook::new(clock.clone());
        let run = RunRef::new("r-1", "acc/o/r#2");
        let lines = capture(|| {
            book.open("worker.run", &run);
            clock.advance(100);
            book.open("worker.run", &run);
            clock.advance(900);
            assert_eq!(book.close("worker.run", "r-1", End::OK), Some(1000));
            assert_eq!(book.close("worker.run", "r-1", End::OK), None);
            book.open("checks.wait", &run);
            clock.advance(10);
            book.open("merge", &run);
            clock.advance(20);
            book.close_run("r-1", End::failed(Outcome::Cancelled, "needs_human", None));
        });
        assert!(book.is_empty());
        let ends: Vec<(String, u64, String)> = lines
            .iter()
            .filter(|l| l["event"] == SPAN_END)
            .map(|l| {
                (
                    l["span"].as_str().unwrap().to_owned(),
                    l["ctx"]["duration_ms"].as_u64().unwrap(),
                    l["ctx"]["result"].as_str().unwrap().to_owned(),
                )
            })
            .collect();
        assert_eq!(
            ends,
            [
                ("worker.run".to_owned(), 1000, "ok".to_owned()),
                ("checks.wait".to_owned(), 30, "cancelled".to_owned()),
                ("merge".to_owned(), 20, "cancelled".to_owned()),
            ]
        );
        assert_eq!(
            lines.iter().filter(|l| l["event"] == SPAN_START).count(),
            3,
            "a span opened twice starts once"
        );
    }

    #[test]
    fn waits_change_once_per_reason() {
        let mut waits = Waits::default();
        assert_eq!(
            waits.note("dispatch", "paused", 1000),
            WaitChange::Began {
                since: 1000,
                ended: None
            }
        );
        assert_eq!(waits.note("dispatch", "paused", 2000), WaitChange::Same);
        assert_eq!(
            waits.note("dispatch", "usage_locked", 5000),
            WaitChange::Began {
                since: 5000,
                ended: Some(("paused".to_owned(), 4000))
            }
        );
        assert_eq!(
            waits.clear("dispatch", 6000),
            Some(("usage_locked".to_owned(), 1000))
        );
        assert_eq!(waits.clear("dispatch", 7000), None);
    }

    #[test]
    fn full_slots_under_another_reason_are_the_same_wait() {
        let mut waits = Waits::default();
        assert!(matches!(
            waits.note("o/r#1", "host_limit", 1000),
            WaitChange::Began { .. }
        ));
        for (reason, at) in [
            ("global_limit", 2000),
            ("repo_share", 3000),
            ("host_limit", 4000),
        ] {
            assert_eq!(
                waits.note("o/r#1", reason, at),
                WaitChange::Same,
                "{reason}"
            );
        }
        assert_eq!(
            waits.note("o/r#1", "offline", 5000),
            WaitChange::Began {
                since: 5000,
                ended: Some(("host_limit".to_owned(), 4000))
            }
        );
    }

    #[test]
    fn timestamps_round_trip_in_the_log_format() {
        assert_eq!(rfc3339_ms(0), "1970-01-01T00:00:00.000Z");
        let at = time::macros::datetime!(2026-11-16 10:00:00.123 UTC);
        assert_eq!(rfc3339_ms(unix_ms(at)), "2026-11-16T10:00:00.123Z");
    }
}
