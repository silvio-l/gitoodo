//! Per-account sync state for the UI: running flag, last success, last error. Pure logic; the
//! hub in `sync.rs` feeds it and emits the events.

use gitoodo_core::sync::{FetchError, SyncCause};
use serde::Serialize;
use std::time::{SystemTime, UNIX_EPOCH};

/// Emitted when a sync of an account begins (scheduled or manual).
pub const EVENT_SYNC_STARTED: &str = "sync-started";
/// Emitted when a sync of an account ended, successfully or not.
pub const EVENT_SYNC_FINISHED: &str = "sync-finished";

/// Longest error text handed to the frontend.
const MAX_ERROR_CHARS: usize = 200;

/// Sync state of one account (`account` is empty for the overall state).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncStatus {
    pub account: String,
    /// A sync is running right now.
    pub running: bool,
    /// True until the first sync attempt ended; "never synced" differs from "synced, no
    /// questions" (`!never_synced && last_error == None`).
    pub never_synced: bool,
    /// Unix milliseconds of the last successful sync.
    pub last_success_at: Option<u64>,
    /// Short English text of the last failed sync, for logs; cleared by the next success. Never
    /// a secret.
    pub last_error: Option<String>,
    /// What the app shows of that failure, in the user's language (#1088).
    pub last_cause: Option<SyncCause>,
    /// Consecutive failed polls since the last success; reset to 0 on success (#1491).
    #[serde(default)]
    pub failures: u32,
    /// Unix milliseconds of the first failure in the current failing streak (#1491).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed_since: Option<u64>,
}

impl SyncStatus {
    #[must_use]
    pub fn new(account: &str) -> Self {
        Self {
            account: account.to_owned(),
            never_synced: true,
            ..Self::default()
        }
    }

    pub fn start(&mut self) {
        self.running = true;
    }

    /// Records the end of a sync at `now_ms`.
    pub fn finish(&mut self, result: Result<(), &FetchError>, now_ms: u64) {
        self.running = false;
        self.never_synced = false;
        match result {
            Ok(()) => {
                self.last_success_at = Some(now_ms);
                self.forget_error();
            }
            Err(err) => {
                if self.failures == 0 {
                    self.failed_since = Some(now_ms);
                }
                self.failures = self.failures.saturating_add(1);
                self.last_error = Some(short_text(&err.to_string()));
                self.last_cause = Some(err.cause());
            }
        }
    }

    /// Drops the last error, e.g. right after the token was replaced.
    pub fn forget_error(&mut self) {
        self.last_error = None;
        self.last_cause = None;
        self.failures = 0;
        self.failed_since = None;
    }
}

/// One line, capped, so a long upstream message never reaches the UI whole.
fn short_text(text: &str) -> String {
    let line = text.lines().next().unwrap_or_default().trim();
    line.chars().take(MAX_ERROR_CHARS).collect()
}

/// Combined state of all accounts: running if any runs, newest success, first error.
#[must_use]
pub fn overall(accounts: &[SyncStatus]) -> SyncStatus {
    let failing = accounts.iter().find(|s| s.last_error.is_some());
    SyncStatus {
        account: String::new(),
        running: accounts.iter().any(|s| s.running),
        never_synced: accounts.is_empty() || accounts.iter().all(|s| s.never_synced),
        last_success_at: accounts.iter().filter_map(|s| s.last_success_at).max(),
        last_error: failing.and_then(|s| s.last_error.clone()),
        last_cause: failing.and_then(|s| s.last_cause.clone()),
        failures: failing.map_or(0, |s| s.failures),
        failed_since: failing.and_then(|s| s.failed_since),
    }
}

/// Result of `get_sync_state`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncState {
    pub accounts: Vec<SyncStatus>,
    pub overall: SyncStatus,
}

/// Payload of [`EVENT_SYNC_STARTED`] and [`EVENT_SYNC_FINISHED`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncStateEvent {
    pub account: SyncStatus,
    pub overall: SyncStatus,
}

#[must_use]
pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn down() -> FetchError {
        FetchError::Failed("down".into())
    }

    #[test]
    fn new_account_is_never_synced() {
        let s = SyncStatus::new("a");
        assert!(s.never_synced && !s.running && s.last_success_at.is_none());
    }

    #[test]
    fn running_to_ok_sets_success_and_ends_never_synced() {
        let mut s = SyncStatus::new("a");
        s.start();
        assert!(s.running && s.never_synced);
        s.finish(Ok(()), 1000);
        assert!(!s.running && !s.never_synced);
        assert_eq!(s.last_success_at, Some(1000));
        assert_eq!(s.last_error, None);
    }

    #[test]
    fn running_to_error_is_not_never_synced_and_has_no_success() {
        let mut s = SyncStatus::new("a");
        s.start();
        s.finish(Err(&FetchError::Unreachable), 1000);
        assert!(!s.running && !s.never_synced);
        assert_eq!(s.last_success_at, None);
        assert_eq!(s.last_error.as_deref(), Some("the server is unreachable"));
        assert_eq!(s.last_cause, Some(SyncCause::Unreachable));
        assert_eq!(s.failures, 1);
        assert_eq!(s.failed_since, Some(1000));
    }

    #[test]
    fn consecutive_failures_keep_first_timestamp_and_reset_on_success() {
        let mut s = SyncStatus::new("a");
        s.finish(Err(&FetchError::Unreachable), 1000);
        s.finish(Err(&FetchError::Unreachable), 11_000);
        s.finish(Err(&FetchError::Unreachable), 21_000);
        assert_eq!(s.failures, 3);
        assert_eq!(s.failed_since, Some(1000));
        s.finish(Ok(()), 30_000);
        assert_eq!(s.failures, 0);
        assert_eq!(s.failed_since, None);
    }

    #[test]
    fn error_then_ok_clears_error_and_error_keeps_old_success() {
        let mut s = SyncStatus::new("a");
        s.finish(Ok(()), 1000);
        s.finish(Err(&down()), 2000);
        assert_eq!(s.last_success_at, Some(1000));
        assert_eq!(s.last_error.as_deref(), Some("down"));
        assert_eq!(s.last_cause, Some(SyncCause::Failed));
        s.finish(Ok(()), 3000);
        assert_eq!(s.last_error, None);
        assert_eq!(s.last_cause, None);
        assert_eq!(s.last_success_at, Some(3000));
    }

    #[test]
    fn error_text_is_one_capped_line() {
        let mut s = SyncStatus::new("a");
        s.finish(
            Err(&FetchError::Failed(format!("{}\nsecond", "x".repeat(500)))),
            1,
        );
        assert_eq!(
            s.last_error.map(|e| e.chars().count()),
            Some(MAX_ERROR_CHARS)
        );
    }

    #[test]
    fn overall_combines_accounts() {
        let mut a = SyncStatus::new("a");
        let mut b = SyncStatus::new("b");
        assert!(overall(&[a.clone(), b.clone()]).never_synced);
        assert!(overall(&[]).never_synced);
        a.finish(Ok(()), 10);
        b.start();
        b.finish(Err(&down()), 20);
        let o = overall(&[a.clone(), b.clone()]);
        assert!(!o.never_synced && !o.running);
        assert_eq!(o.last_success_at, Some(10));
        assert_eq!(o.last_error.as_deref(), Some("down"));
        b.start();
        assert!(overall(&[a, b]).running);
    }
}
