//! Throttling of repeated identical errors: the first occurrence is logged, equal ones inside the
//! window are counted, and the next line that gets through carries the counter.
//!
//! The throttle is pure (time is passed in) so it can be tested without sleeping.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

/// Default window in which an identical error is logged only once.
pub const DEFAULT_WINDOW: Duration = Duration::from_secs(10 * 60);
/// Distinct keys remembered at once; beyond this the oldest entries are forgotten.
const MAX_KEYS: usize = 64;

/// What to do with one occurrence of an error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// Log it. `suppressed` identical occurrences were swallowed since the last logged one.
    Emit { suppressed: u64 },
    /// Do not log it; it was counted.
    Suppress,
}

#[derive(Debug)]
struct Entry {
    last_emit: Instant,
    suppressed: u64,
}

/// Remembers recent error keys. Use one instance per source (one per account sync loop) or the
/// shared one through [`throttle_global`].
#[derive(Debug)]
pub struct Throttle {
    window: Duration,
    seen: HashMap<String, Entry>,
}

impl Throttle {
    #[must_use]
    pub fn new(window: Duration) -> Self {
        Self {
            window,
            seen: HashMap::new(),
        }
    }

    /// Registers one occurrence of the error identified by `key` at `now`.
    pub fn check(&mut self, key: &str, now: Instant) -> Verdict {
        if let Some(entry) = self.seen.get_mut(key) {
            if now.saturating_duration_since(entry.last_emit) < self.window {
                entry.suppressed += 1;
                return Verdict::Suppress;
            }
            let suppressed = std::mem::take(&mut entry.suppressed);
            entry.last_emit = now;
            return Verdict::Emit { suppressed };
        }
        if self.seen.len() >= MAX_KEYS {
            self.seen
                .retain(|_, e| now.saturating_duration_since(e.last_emit) < self.window);
            if self.seen.len() >= MAX_KEYS {
                // Still full of live keys: forget the stalest one.
                if let Some(oldest) = self
                    .seen
                    .iter()
                    .min_by_key(|(_, e)| e.last_emit)
                    .map(|(k, _)| k.clone())
                {
                    self.seen.remove(&oldest);
                }
            }
        }
        self.seen.insert(
            key.to_owned(),
            Entry {
                last_emit: now,
                suppressed: 0,
            },
        );
        Verdict::Emit { suppressed: 0 }
    }

    /// Forgets every key (the source recovered) and returns how many occurrences were swallowed
    /// and not yet reported.
    pub fn reset(&mut self) -> u64 {
        let total = self.seen.values().map(|e| e.suppressed).sum();
        self.seen.clear();
        total
    }
}

impl Default for Throttle {
    fn default() -> Self {
        Self::new(DEFAULT_WINDOW)
    }
}

/// Process-wide throttle for errors that have no owner object (keychain read failures).
/// Returns `Some(suppressed)` when the occurrence should be logged.
#[must_use]
pub fn throttle_global(key: &str) -> Option<u64> {
    static GLOBAL: OnceLock<Mutex<Throttle>> = OnceLock::new();
    let mut guard = GLOBAL
        .get_or_init(|| Mutex::new(Throttle::default()))
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    match guard.check(key, Instant::now()) {
        Verdict::Emit { suppressed } => Some(suppressed),
        Verdict::Suppress => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOW: Duration = Duration::from_secs(60);

    #[test]
    fn repeats_inside_the_window_are_counted_and_reported_later() {
        let mut t = Throttle::new(WINDOW);
        let t0 = Instant::now();
        assert_eq!(t.check("down", t0), Verdict::Emit { suppressed: 0 });
        for s in [1, 20, 59] {
            assert_eq!(
                t.check("down", t0 + Duration::from_secs(s)),
                Verdict::Suppress
            );
        }
        assert_eq!(
            t.check("down", t0 + Duration::from_secs(61)),
            Verdict::Emit { suppressed: 3 }
        );
        // The window restarts at the emitted occurrence.
        assert_eq!(
            t.check("down", t0 + Duration::from_secs(70)),
            Verdict::Suppress
        );
    }

    #[test]
    fn different_errors_do_not_hide_each_other() {
        let mut t = Throttle::new(WINDOW);
        let t0 = Instant::now();
        assert_eq!(t.check("a", t0), Verdict::Emit { suppressed: 0 });
        assert_eq!(t.check("b", t0), Verdict::Emit { suppressed: 0 });
        assert_eq!(t.check("a", t0), Verdict::Suppress);
        assert_eq!(t.check("b", t0), Verdict::Suppress);
    }

    #[test]
    fn reset_reports_the_pending_count_and_starts_over() {
        let mut t = Throttle::new(WINDOW);
        let t0 = Instant::now();
        t.check("a", t0);
        t.check("a", t0);
        t.check("a", t0);
        assert_eq!(t.reset(), 2);
        assert_eq!(t.reset(), 0);
        assert_eq!(t.check("a", t0), Verdict::Emit { suppressed: 0 });
    }

    #[test]
    fn memory_is_bounded() {
        let mut t = Throttle::new(WINDOW);
        let t0 = Instant::now();
        for n in 0..(MAX_KEYS * 3) {
            t.check(&format!("e{n}"), t0 + Duration::from_millis(n as u64));
        }
        assert!(t.seen.len() <= MAX_KEYS);
    }
}
