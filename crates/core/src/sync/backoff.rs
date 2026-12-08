//! Deterministic retry schedule (no jitter).

use std::time::Duration;

/// Upper bound of the exponential schedule.
pub const MAX_BACKOFF: Duration = Duration::from_secs(15 * 60);
/// A server-sent `Retry-After` is honoured up to this limit.
pub const MAX_RETRY_AFTER: Duration = Duration::from_secs(60 * 60);
/// First retry after a failed poll. A start right after login or wake often fails once because the
/// network is not up yet; retrying soon clears the "server unreachable" notice within seconds
/// instead of keeping it for twice the poll interval.
pub const QUICK_RETRY: Duration = Duration::from_secs(10);

/// Delay before the next poll of an account.
///
/// - 0 consecutive failures: `interval`.
/// - `n >= 1` failures: the smaller of `QUICK_RETRY * 2^(n-1)` and `interval * 2^n`, capped at
///   [`MAX_BACKOFF`]; short outages heal fast, long ones still back off.
/// - `retry_after` (rate limit) wins when larger, capped at [`MAX_RETRY_AFTER`].
#[must_use]
pub fn next_delay(interval: Duration, failures: u32, retry_after: Option<Duration>) -> Duration {
    let scheduled = if failures == 0 {
        interval
    } else {
        let quick = QUICK_RETRY.saturating_mul(1_u32 << (failures - 1).min(16));
        let slow = interval.saturating_mul(1_u32 << failures.min(16));
        quick.min(slow).min(MAX_BACKOFF)
    };
    match retry_after {
        Some(wait) => scheduled.max(wait.min(MAX_RETRY_AFTER)),
        None => scheduled,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S60: Duration = Duration::from_secs(60);

    #[test]
    fn success_uses_plain_interval() {
        assert_eq!(next_delay(S60, 0, None), S60);
    }

    #[test]
    fn doubles_per_failure_up_to_cap() {
        let secs: Vec<u64> = (1..=9)
            .map(|n| next_delay(S60, n, None).as_secs())
            .collect();
        assert_eq!(secs, vec![10, 20, 40, 80, 160, 320, 640, 900, 900]);
    }

    #[test]
    fn short_interval_is_not_stretched_by_quick_retry() {
        let s2 = Duration::from_secs(2);
        assert_eq!(next_delay(s2, 1, None), Duration::from_secs(4));
    }

    #[test]
    fn huge_failure_counts_do_not_overflow() {
        assert_eq!(next_delay(S60, u32::MAX, None), MAX_BACKOFF);
    }

    #[test]
    fn retry_after_wins_only_when_larger() {
        let small = Some(Duration::from_secs(5));
        assert_eq!(next_delay(S60, 1, small), Duration::from_secs(10));
        assert_eq!(next_delay(S60, 1, Some(S60)), S60);
        let big = Some(Duration::from_secs(1800));
        assert_eq!(next_delay(S60, 1, big), Duration::from_secs(1800));
        assert_eq!(next_delay(S60, 0, big), Duration::from_secs(1800));
    }

    #[test]
    fn retry_after_is_bounded() {
        let hostile = Some(Duration::from_secs(86_400));
        assert_eq!(next_delay(S60, 1, hostile), MAX_RETRY_AFTER);
    }
}
