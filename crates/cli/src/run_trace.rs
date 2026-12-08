//! Run IDs and timed steps of the dispatcher (#749): one `run_id` per issue attempt, a
//! `run.start`/`run.end` pair around it and `span.start`/`span.end` around each step
//! (`gitoodo_core::logging::run`, `docs/logging.md`). Waits are logged once per change.

use gitoodo_core::logging::run::{
    self, End, Outcome, RUN_END, RUN_START, RunRef, SpanBook, WaitChange, Waits,
};
use std::sync::{Mutex, PoisonError};

/// The log events of one kind of wait: the begin carries `reason` and `since`, the end
/// `waited_for` and `waited_ms` (so a wait's reason is counted once in `gitoodo diagnose`).
#[derive(Debug, Clone, Copy)]
pub struct WaitKind {
    pub began: &'static str,
    pub ended: &'static str,
}

/// The dispatcher as a whole starts no new worker (paused, classifier unreachable, ...).
pub const DISPATCH_WAIT: WaitKind = WaitKind {
    began: "dispatch.wait",
    ended: "dispatch.wait_end",
};

/// A ready issue waits for a host its `os:`/`host:` labels allow.
pub const HOST_WAIT: WaitKind = WaitKind {
    began: "dispatch.host_wait",
    ended: "dispatch.host_wait_end",
};

/// Subject of the dispatcher-wide wait in [`Runs::wait`].
pub const DISPATCH: &str = "dispatch";

/// Open spans and current waits of the dispatcher.
#[derive(Default)]
pub struct Runs {
    book: SpanBook,
    waits: Mutex<Waits>,
}

/// Unix milliseconds now.
#[must_use]
pub fn now_ms() -> i64 {
    run::unix_ms(time::OffsetDateTime::now_utc())
}

impl Runs {
    #[cfg(test)]
    pub fn with_clock(clock: std::sync::Arc<dyn run::Clock>) -> Self {
        Self {
            book: SpanBook::new(clock),
            waits: Mutex::default(),
        }
    }

    /// Opens step `name` of `run` (nothing for an empty run ID: automation sessions, recovered
    /// pull requests of an older version).
    pub fn open(&self, name: &'static str, run: &RunRef) {
        self.book.open(name, run);
    }

    /// Ends step `name` of `run_id` if it is open.
    pub fn close(&self, name: &str, run_id: &str, end: End<'_>) -> Option<u64> {
        if run_id.is_empty() {
            return None;
        }
        self.book.close(name, run_id, end)
    }

    /// Ends the run: open steps end as `end` (cancelled unless told otherwise), then `run.end`
    /// with the whole duration since `started_ms` (unix milliseconds) and `result`.
    pub fn end(&self, run: &RunRef, started_ms: i64, result: &str, end: End<'_>) {
        if run.run_id.is_empty() {
            return;
        }
        self.book.close_run(&run.run_id, end);
        let duration_ms = if started_ms > 0 {
            u64::try_from(now_ms().saturating_sub(started_ms)).unwrap_or(0)
        } else {
            0
        };
        let ok = matches!(result, "merged" | "watched" | "closed" | "split");
        macro_rules! emit {
            ($level:ident) => {
                tracing::$level!(
                    event = RUN_END,
                    component = "run",
                    run_id = run.run_id.as_str(),
                    issue = run.issue.as_str(),
                    host = run.host.as_deref(),
                    duration_ms,
                    result,
                    "run ended: {result}"
                )
            };
        }
        if ok {
            emit!(info);
        } else {
            emit!(warn);
        }
    }

    /// `subject` waits for `reason` (`None`: it no longer waits). Logs only a change: a new wait
    /// with `since` (the given start, else now), the end of one with how long it lasted.
    pub fn wait(
        &self,
        kind: WaitKind,
        subject: &str,
        reason: Option<&str>,
        since_ms: Option<i64>,
        detail: Option<&str>,
    ) {
        let issue = (subject != DISPATCH).then_some(subject);
        let now = now_ms();
        let mut waits = self.waits.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(reason) = reason else {
            if let Some((waited_for, waited_ms)) = waits.clear(subject, now) {
                tracing::info!(
                    event = kind.ended,
                    component = "dispatch",
                    issue,
                    waited_for = %waited_for,
                    waited_ms,
                    "wait over after {waited_ms} ms: {waited_for}"
                );
            }
            return;
        };
        if let WaitChange::Began { since, ended } = waits.note(subject, reason, now) {
            let since = run::rfc3339_ms(since_ms.unwrap_or(since));
            tracing::info!(
                event = kind.began,
                component = "dispatch",
                issue,
                reason,
                since = %since,
                detail,
                previous = ended.as_ref().map(|(r, _)| r.as_str()),
                previous_ms = ended.as_ref().map(|(_, ms)| *ms),
                "waiting: {reason}"
            );
        }
    }

    /// Ends the waits of `kind` whose subject is not in `still` (issues that stopped waiting).
    pub fn wait_over_except(&self, kind: WaitKind, still: &[String]) {
        let gone: Vec<String> = self
            .waits
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .subjects()
            .filter(|s| *s != DISPATCH && !still.iter().any(|k| k == s))
            .map(str::to_owned)
            .collect();
        for subject in gone {
            self.wait(kind, &subject, None, None, None);
        }
    }
}

/// Logs `run.start` of `run`: the classifier decision `cid` that made the issue ready, the
/// worker and the host.
pub fn run_start(run: &RunRef, cid: Option<&str>, worker: &str, agent: &str) {
    tracing::info!(
        event = RUN_START,
        component = "run",
        cid,
        run_id = run.run_id.as_str(),
        issue = run.issue.as_str(),
        host = run.host.as_deref(),
        worker,
        agent,
        "run started"
    );
}

/// Logs a step that already happened: `span.end` with `duration_ms` (no start line), e.g. the
/// queue wait from the classifier's ready decision to the pickup.
pub fn span_done(name: &str, run: &RunRef, duration_ms: u64, since_ms: Option<i64>) {
    match since_ms {
        Some(since) => tracing::info!(
            event = run::SPAN_END,
            component = "run",
            span = name,
            run_id = run.run_id.as_str(),
            issue = run.issue.as_str(),
            host = run.host.as_deref(),
            duration_ms,
            result = Outcome::Ok.as_str(),
            since = %run::rfc3339_ms(since),
            "{name} ok after {duration_ms} ms"
        ),
        None => run::span_end(name, run, duration_ms, End::OK),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gitoodo_core::logging::run::Clock;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU64, Ordering};

    struct Fake(AtomicU64);
    impl Clock for Fake {
        fn now_ms(&self) -> u64 {
            self.0.load(Ordering::SeqCst)
        }
    }

    fn capture(f: impl FnOnce()) -> Vec<serde_json::Value> {
        gitoodo_core::logging::capture_json("dispatcher", f)
    }

    #[test]
    fn steps_of_a_run_are_timed_and_ended_with_the_run() {
        let clock = Arc::new(Fake(AtomicU64::new(1000)));
        let runs = Runs::with_clock(clock.clone());
        let run = RunRef::new("r-7k2m9q4xzt", "acc/o/r#1").on("local");
        let lines = capture(|| {
            runs.open("worker.run", &run);
            clock.0.store(4000, Ordering::SeqCst);
            runs.open("checks.wait", &run);
            assert_eq!(runs.close("worker.run", &run.run_id, End::OK), Some(3000));
            clock.0.store(9000, Ordering::SeqCst);
            runs.end(
                &run,
                0,
                "gave_up",
                End::failed(Outcome::Timeout, "gave_up", None),
            );
            // Nothing for runs without an ID (automation sessions).
            runs.open("worker.run", &RunRef::new("", "acc/o/r#2"));
        });
        let events: Vec<(&str, Option<&str>)> = lines
            .iter()
            .map(|l| (l["event"].as_str().unwrap(), l["span"].as_str()))
            .collect();
        assert_eq!(
            events,
            [
                ("span.start", Some("worker.run")),
                ("span.start", Some("checks.wait")),
                ("span.end", Some("worker.run")),
                ("span.end", Some("checks.wait")),
                ("run.end", None),
            ]
        );
        assert_eq!(lines[3]["ctx"]["duration_ms"], 5000);
        assert_eq!(lines[3]["ctx"]["result"], "timeout");
        assert_eq!(lines[4]["level"], "warn");
        assert!(lines.iter().all(|l| l["run_id"] == "r-7k2m9q4xzt"));
        assert!(runs.book.is_empty());
    }

    #[test]
    fn a_wait_is_logged_once_per_reason_and_its_end_once() {
        let runs = Runs::default();
        let lines = capture(|| {
            runs.wait(DISPATCH_WAIT, DISPATCH, Some("paused"), None, None);
            runs.wait(DISPATCH_WAIT, DISPATCH, Some("paused"), None, None);
            runs.wait(
                HOST_WAIT,
                "acc/o/r#1",
                Some("host_offline"),
                Some(0),
                Some("mini"),
            );
            runs.wait(HOST_WAIT, "acc/o/r#1", Some("no_free_slot"), None, None);
            runs.wait_over_except(HOST_WAIT, &[]);
            runs.wait(DISPATCH_WAIT, DISPATCH, None, None, None);
        });
        let events: Vec<&str> = lines.iter().map(|l| l["event"].as_str().unwrap()).collect();
        assert_eq!(
            events,
            [
                "dispatch.wait",
                "dispatch.host_wait",
                "dispatch.host_wait",
                "dispatch.host_wait_end",
                "dispatch.wait_end"
            ]
        );
        assert_eq!(lines[0]["issue"], serde_json::Value::Null);
        assert_eq!(lines[1]["ctx"]["since"], "1970-01-01T00:00:00.000Z");
        assert_eq!(lines[2]["ctx"]["previous"], "host_offline");
        assert_eq!(lines[3]["ctx"]["waited_for"], "no_free_slot");
    }
}
