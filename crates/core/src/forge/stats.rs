//! Numbers of this process's forge HTTP requests between two summaries (#749): count, failures,
//! answers 404, rate limits, waits before a repeat, reads served without a request and latency
//! percentiles. The services log them once per cycle (`classifier.cycle`,
//! `dispatch.forge_summary`); no URL, host or path is kept.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

/// Latency samples kept per window; later requests replace older samples round robin.
const MAX_SAMPLES: usize = 1024;

#[derive(Debug, Default)]
struct Window {
    requests: u64,
    failures: u64,
    not_found: u64,
    rate_limited: u64,
    retry_wait_ms: u64,
    cached: u64,
    not_modified: u64,
    latencies: Vec<u64>,
}

static WINDOW: Mutex<Window> = Mutex::new(Window {
    requests: 0,
    failures: 0,
    not_found: 0,
    rate_limited: 0,
    retry_wait_ms: 0,
    cached: 0,
    not_modified: 0,
    latencies: Vec::new(),
});

/// How one request ended, for the counters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Ok,
    /// `304 Not Modified`: the kept reply was reused (see `read_cache`).
    NotModified,
    /// 404: an answer the callers expect (a missing label, an org that is a user).
    NotFound,
    RateLimited,
    /// Any other error; each one is logged as `forge.request_failed`.
    Failed,
}

/// Forge requests since the previous [`take`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Summary {
    pub requests: u64,
    /// Requests that ended in an error (transport or status) other than 404; rate limits count.
    pub failures: u64,
    /// Answers 404 (not counted as failures).
    pub not_found: u64,
    /// Answers 429 or a rate-limit 403.
    pub rate_limited: u64,
    /// Time spent waiting before repeating a request.
    pub retry_wait_ms: u64,
    /// Reads answered from the poll's read cache, without a request.
    pub cached: u64,
    /// Requests answered `304 Not Modified` (counted in `requests`).
    pub not_modified: u64,
    pub p50_ms: u64,
    pub p95_ms: u64,
    pub max_ms: u64,
}

fn window() -> std::sync::MutexGuard<'static, Window> {
    WINDOW.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Window {
    fn record(&mut self, latency_ms: u64, outcome: Outcome) {
        let slot = usize::try_from(self.requests).unwrap_or(0) % MAX_SAMPLES;
        self.requests += 1;
        self.failures += u64::from(matches!(outcome, Outcome::Failed | Outcome::RateLimited));
        self.not_found += u64::from(outcome == Outcome::NotFound);
        self.rate_limited += u64::from(outcome == Outcome::RateLimited);
        self.not_modified += u64::from(outcome == Outcome::NotModified);
        if self.latencies.len() < MAX_SAMPLES {
            self.latencies.push(latency_ms);
        } else {
            self.latencies[slot] = latency_ms;
        }
    }

    fn take(&mut self) -> Summary {
        let w = std::mem::take(self);
        let mut latencies = w.latencies;
        latencies.sort_unstable();
        Summary {
            requests: w.requests,
            failures: w.failures,
            not_found: w.not_found,
            rate_limited: w.rate_limited,
            retry_wait_ms: w.retry_wait_ms,
            cached: w.cached,
            not_modified: w.not_modified,
            p50_ms: crate::logging::timeline::percentile(&latencies, 50),
            p95_ms: crate::logging::timeline::percentile(&latencies, 95),
            max_ms: latencies.last().copied().unwrap_or(0),
        }
    }
}

/// Records one request (one HTTP round trip, repeats count separately).
pub fn record(latency_ms: u64, outcome: Outcome) {
    window().record(latency_ms, outcome);
    let _ = PART.try_with(|part| {
        part.requests.fetch_add(1, Ordering::Relaxed);
        part.ms.fetch_add(latency_ms, Ordering::Relaxed);
    });
}

/// Records a read answered from the read cache without a request.
pub fn record_cached() {
    let mut w = window();
    w.cached = w.cached.saturating_add(1);
    drop(w);
    let _ = PART.try_with(|part| part.cached.fetch_add(1, Ordering::Relaxed));
}

/// The requests of one part of the work, such as one repository's share of a classifier poll
/// (#1456): counted by [`counted`] while several parts run at once.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Count {
    /// HTTP round trips (repeats count separately).
    pub requests: u64,
    /// Reads answered without a request (read cache, kept comments).
    pub cached: u64,
    /// The round trips' time added up (#2317): more than the part took when several ran at
    /// once.
    pub ms: u64,
    /// Time spent waiting before repeating a request.
    pub wait_ms: u64,
}

#[derive(Default)]
struct Part {
    requests: AtomicU64,
    cached: AtomicU64,
    ms: AtomicU64,
    wait_ms: AtomicU64,
}

impl Part {
    fn count(&self) -> Count {
        Count {
            requests: self.requests.load(Ordering::Relaxed),
            cached: self.cached.load(Ordering::Relaxed),
            ms: self.ms.load(Ordering::Relaxed),
            wait_ms: self.wait_ms.load(Ordering::Relaxed),
        }
    }
}

tokio::task_local! {
    static PART: Arc<Part>;
}

/// Runs `future` and counts the requests it sends (also counted in the process window); a
/// nested [`counted`] keeps its requests to itself.
pub async fn counted<F: std::future::Future>(future: F) -> (F::Output, Count) {
    let part = Arc::new(Part::default());
    let output = PART.scope(part.clone(), future).await;
    (output, part.count())
}

/// What the innermost [`counted`] around the caller has counted so far; `None` outside one.
pub fn so_far() -> Option<Count> {
    PART.try_with(|part| part.count()).ok()
}

/// Records a wait before a repeated request.
pub fn record_wait(ms: u64) {
    let mut w = window();
    w.retry_wait_ms = w.retry_wait_ms.saturating_add(ms);
    drop(w);
    let _ = PART.try_with(|part| part.wait_ms.fetch_add(ms, Ordering::Relaxed));
}

/// The numbers since the last call, and starts a new window.
pub fn take() -> Summary {
    window().take()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_counts_and_ranks_then_starts_over() {
        let mut w = Window::default();
        for ms in 1..=100 {
            let outcome = match ms {
                100 => Outcome::RateLimited,
                99 => Outcome::NotFound,
                98 => Outcome::NotModified,
                _ if ms % 10 == 0 => Outcome::Failed,
                _ => Outcome::Ok,
            };
            w.record(ms, outcome);
        }
        w.retry_wait_ms = 1500;
        w.cached = 4;
        let s = w.take();
        assert_eq!(s.requests, 100);
        assert_eq!(
            s.failures, 10,
            "nine failures and the rate limit; 404 is no failure"
        );
        assert_eq!((s.not_found, s.not_modified, s.cached), (1, 1, 4));
        assert_eq!(s.rate_limited, 1);
        assert_eq!(s.retry_wait_ms, 1500);
        assert_eq!((s.p50_ms, s.p95_ms, s.max_ms), (50, 95, 100));
        assert_eq!(w.take(), Summary::default());
        for _ in 0..(MAX_SAMPLES * 2) {
            w.record(7, Outcome::Ok);
        }
        let s = w.take();
        assert_eq!(s.requests, (MAX_SAMPLES * 2) as u64);
        assert_eq!(s.max_ms, 7);
    }

    #[tokio::test]
    async fn a_counted_part_sees_only_its_own_requests() {
        record(1, Outcome::Ok);
        let ((), outer) = counted(async {
            record(1, Outcome::Ok);
            record_cached();
            let ((), inner) = counted(async {
                record(3, Outcome::NotFound);
                record(4, Outcome::Ok);
                record_wait(20);
            })
            .await;
            assert_eq!(
                inner,
                Count {
                    requests: 2,
                    cached: 0,
                    ms: 7,
                    wait_ms: 20,
                }
            );
            assert_eq!(
                so_far().map(|c| c.requests),
                Some(1),
                "the outer part so far"
            );
        })
        .await;
        assert_eq!(
            outer,
            Count {
                requests: 1,
                cached: 1,
                ms: 1,
                wait_ms: 0,
            }
        );
        assert_eq!(so_far(), None, "outside every part");
    }

    #[test]
    fn the_process_window_takes_what_was_recorded() {
        record(5, Outcome::Failed);
        record_wait(10);
        let s = take();
        // Other tests may record in parallel: at least this test's numbers are there.
        assert!(s.requests >= 1 && s.failures >= 1 && s.retry_wait_ms >= 10);
    }
}
