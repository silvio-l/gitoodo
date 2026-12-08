//! Async polling loop for one account. Decisions come from [`AccountSync::apply`]; this file
//! only waits and calls the injected fetch function.

use super::Snapshot;
use super::state::{AccountSync, FetchError, StepOutcome};
use crate::logging::correlation_span;
use crate::logging::throttle::{Throttle, Verdict};
use crate::model::AccountId;
use crate::store::{AccountSeen, NotificationType};
use std::collections::BTreeSet;
use std::future::Future;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::Notify;
use tracing::Instrument as _;

/// What one poll returned, reduced to what the log needs.
enum RunSummary {
    Ok {
        questions: usize,
    },
    Failed {
        category: &'static str,
        text: String,
    },
}

impl RunSummary {
    fn of(result: &Result<Snapshot, FetchError>) -> Self {
        match result {
            Ok(s) => Self::Ok {
                questions: s.questions.len(),
            },
            Err(err @ FetchError::RateLimited { .. }) => Self::Failed {
                category: "rate_limited",
                text: err.to_string(),
            },
            Err(err) => Self::Failed {
                category: "failed",
                text: err.to_string(),
            },
        }
    }
}

/// Logs the runs of one account loop: one `sync_finished` or `sync_failed` per run, repeated
/// identical failures throttled and summarized by `repeats` on the next line that gets through.
struct RunLog {
    throttle: Throttle,
    failing: bool,
}

impl RunLog {
    fn new() -> Self {
        Self {
            throttle: Throttle::default(),
            failing: false,
        }
    }

    fn record(
        &mut self,
        config: &LoopConfig,
        summary: &RunSummary,
        elapsed: Duration,
        failures: u32,
        retry_in: Duration,
        now: Instant,
    ) {
        let account = config.account.as_str();
        let host = config.host.as_str();
        let duration_ms = u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX);
        match summary {
            RunSummary::Ok { questions } => {
                let suppressed = self.throttle.reset();
                if self.failing {
                    tracing::info!(
                        event = "sync_recovered",
                        account,
                        host,
                        suppressed_failures = suppressed,
                        "sync works again"
                    );
                }
                self.failing = false;
                tracing::info!(
                    event = "sync_finished",
                    account,
                    host,
                    duration_ms,
                    questions = *questions,
                    "sync finished"
                );
            }
            RunSummary::Failed { category, text } => {
                self.failing = true;
                if let Verdict::Emit { suppressed } = self.throttle.check(text, now) {
                    tracing::warn!(
                        event = "sync_failed",
                        account,
                        host,
                        category = *category,
                        error = %text,
                        duration_ms,
                        consecutive_failures = failures,
                        retry_in_ms = u64::try_from(retry_in.as_millis()).unwrap_or(u64::MAX),
                        repeats = suppressed,
                        "sync failed"
                    );
                }
            }
        }
    }
}

pub struct LoopConfig {
    pub account: AccountId,
    /// Host of the account's server (no path, no query), for log lines only.
    pub host: String,
    pub interval: Duration,
    pub enabled: BTreeSet<NotificationType>,
}

/// External control of a running loop.
#[derive(Clone, Default)]
pub struct ControlHandles {
    /// `notify_one()` triggers an immediate poll (wake-up, popover opened).
    pub wake: Arc<Notify>,
    /// `notify_one()` ends the loop (account removed, offline pause, settings changed).
    pub stop: Arc<Notify>,
}

/// Polls `fetch` for one account until `stop` fires. `on_step` receives each outcome, the
/// account state and the seen-ids (to persist them). Run one loop per account; they share nothing.
pub async fn run_account_loop<F, Fut, C>(
    config: LoopConfig,
    mut seen: AccountSeen,
    mut fetch: F,
    mut on_step: C,
    control: ControlHandles,
) where
    F: FnMut(AccountId) -> Fut,
    Fut: Future<Output = Result<Snapshot, FetchError>>,
    C: FnMut(&StepOutcome, &AccountSync, &AccountSeen),
{
    let mut state = AccountSync::default();
    let mut run_log = RunLog::new();
    loop {
        let span = correlation_span("sync");
        span.in_scope(|| {
            tracing::debug!(event = "sync_started", account = %config.account, host = %config.host);
        });
        let started = Instant::now();
        let result = tokio::select! {
            result = fetch(config.account.clone()).instrument(span.clone()) => result,
            () = control.stop.notified() => return,
        };
        let elapsed = started.elapsed();
        let summary = RunSummary::of(&result);
        let outcome = state.apply(
            &config.account,
            config.interval,
            &config.enabled,
            &mut seen,
            result,
        );
        span.in_scope(|| {
            run_log.record(
                &config,
                &summary,
                elapsed,
                state.consecutive_failures(),
                outcome.delay,
                Instant::now(),
            );
        });
        on_step(&outcome, &state, &seen);
        tokio::select! {
            () = tokio::time::sleep(outcome.delay) => {}
            () = control.wake.notified() => {}
            () = control.stop.notified() => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::logging::{LineSink, LogLevel, subscriber};
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicU8, AtomicU32, Ordering};

    #[derive(Default)]
    struct Lines(Mutex<Vec<serde_json::Value>>);

    impl LineSink for Lines {
        fn send(&self, line: Vec<u8>) {
            self.0
                .lock()
                .unwrap()
                .push(serde_json::from_slice(&line).unwrap());
        }
    }

    #[test]
    fn repeated_failures_are_throttled_and_recovery_is_reported() {
        let sink = Arc::new(Lines::default());
        let level = Arc::new(AtomicU8::new(LogLevel::Info as u8));
        let config = LoopConfig {
            account: "a".into(),
            host: "forge.test".into(),
            interval: Duration::from_secs(60),
            enabled: BTreeSet::new(),
        };
        let down = RunSummary::Failed {
            category: "failed",
            text: "the server is unreachable".into(),
        };
        let ok = RunSummary::Ok { questions: 2 };
        tracing::subscriber::with_default(subscriber(sink.clone(), level), || {
            let mut log = RunLog::new();
            let t0 = Instant::now();
            let step = Duration::from_secs(1);
            for n in 0..4_u32 {
                log.record(&config, &down, step, n + 1, step, t0 + step * n);
            }
            log.record(&config, &ok, step, 0, step, t0 + step * 4);
        });
        let lines = sink.0.lock().unwrap();
        let events: Vec<&str> = lines.iter().map(|l| l["event"].as_str().unwrap()).collect();
        assert_eq!(events, ["sync_failed", "sync_recovered", "sync_finished"]);
        assert_eq!(lines[0]["ctx"]["repeats"], 0);
        assert_eq!(lines[0]["ctx"]["host"], "forge.test");
        assert_eq!(lines[1]["ctx"]["suppressed_failures"], 3);
        assert_eq!(lines[2]["ctx"]["questions"], 2);
    }

    #[tokio::test]
    async fn polls_until_stopped_and_reports_each_step() {
        let control = ControlHandles::default();
        let calls = Arc::new(AtomicU32::new(0));
        let fetch_calls = Arc::clone(&calls);
        let stop = Arc::clone(&control.stop);
        let mut steps = 0_u32;
        run_account_loop(
            LoopConfig {
                account: "a".into(),
                host: "forge.test".into(),
                interval: Duration::from_millis(1),
                enabled: BTreeSet::new(),
            },
            AccountSeen::default(),
            move |_| {
                let n = fetch_calls.fetch_add(1, Ordering::SeqCst);
                async move {
                    if n == 0 {
                        Err(FetchError::Failed("down".into()))
                    } else {
                        Ok(Snapshot::default())
                    }
                }
            },
            |outcome, state, _| {
                steps += 1;
                if steps == 1 {
                    assert!(outcome.error.is_some());
                    assert_eq!(state.consecutive_failures(), 1);
                } else {
                    assert!(outcome.error.is_none());
                    stop.notify_one();
                }
            },
            control,
        )
        .await;
        assert_eq!(calls.load(Ordering::SeqCst), 2);
    }
}
