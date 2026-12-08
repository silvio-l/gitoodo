//! Per-account sync state machine. One instance per account, so a failing account never
//! affects the schedule or snapshot of another.

use super::Snapshot;
use super::backoff::next_delay;
use super::notify::{Toast, diff, plan_toasts, record_seen};
use crate::model::AccountId;
use crate::store::{AccountSeen, NotificationType};
use std::collections::BTreeSet;
use std::time::Duration;

/// Why a poll failed. The text (for logs) must already be free of secrets; the app shows the
/// [`SyncCause`] in the user's language, never the text (#1088).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FetchError {
    #[error("rate limited")]
    RateLimited { retry_after: Option<Duration> },
    #[error("the token was rejected")]
    TokenRejected,
    #[error("the token lacks the scope {0}")]
    MissingScope(String),
    #[error("the server is unreachable")]
    Unreachable,
    #[error("TLS error")]
    Tls,
    /// The keychain waits for the user's approval before it releases the token.
    #[error("keychain access needs approval")]
    KeychainAccess,
    /// The user declined the keychain prompt.
    #[error("keychain access was denied")]
    KeychainDenied,
    /// Anything else (server error, bad payload, keychain failure).
    #[error("{0}")]
    Failed(String),
}

impl FetchError {
    /// What the app tells the user about this failure.
    #[must_use]
    pub fn cause(&self) -> SyncCause {
        match self {
            Self::RateLimited { .. } => SyncCause::RateLimited,
            Self::TokenRejected => SyncCause::TokenRejected,
            Self::MissingScope(scope) => SyncCause::MissingScope {
                scope: scope.clone(),
            },
            Self::Unreachable => SyncCause::Unreachable,
            Self::Tls => SyncCause::Tls,
            Self::KeychainAccess => SyncCause::KeychainAccess,
            Self::KeychainDenied => SyncCause::KeychainDenied,
            Self::Failed(_) => SyncCause::Failed,
        }
    }
}

/// The cause of a failed poll as the app shows it: a stable `code` (and the missing scope), which
/// the app words in the user's language (`src/core/errors.ts`).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "code", rename_all = "snake_case")]
pub enum SyncCause {
    TokenRejected,
    MissingScope { scope: String },
    Unreachable,
    Tls,
    RateLimited,
    KeychainAccess,
    KeychainDenied,
    Failed,
}

/// Result of applying one poll result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepOutcome {
    /// Wait this long before the next poll of the account.
    pub delay: Duration,
    pub toasts: Vec<Toast>,
    /// Error to show for this account (`None` after a success).
    pub error: Option<FetchError>,
}

#[derive(Debug, Clone, Default)]
pub struct AccountSync {
    snapshot: Option<Snapshot>,
    failures: u32,
    error: Option<FetchError>,
}

impl AccountSync {
    /// Last good snapshot; kept while the account is failing so notifications do not repeat.
    #[must_use]
    pub fn snapshot(&self) -> Option<&Snapshot> {
        self.snapshot.as_ref()
    }

    #[must_use]
    pub fn consecutive_failures(&self) -> u32 {
        self.failures
    }

    #[must_use]
    pub fn error(&self) -> Option<&FetchError> {
        self.error.as_ref()
    }

    /// Drops the last error and the failure count, e.g. after the user replaced a rejected token:
    /// the next poll judges the account afresh instead of keeping the old error shown.
    pub fn forget_error(&mut self) {
        self.error = None;
        self.failures = 0;
    }

    /// Feeds the outcome of one poll into the state; pure and time-free.
    pub fn apply(
        &mut self,
        account: &AccountId,
        interval: Duration,
        enabled: &BTreeSet<NotificationType>,
        seen: &mut AccountSeen,
        result: Result<Snapshot, FetchError>,
    ) -> StepOutcome {
        match result {
            Ok(next) => {
                let new = diff(self.snapshot.as_ref(), &next, seen);
                let toasts = plan_toasts(account, &new, enabled);
                record_seen(seen, &next);
                self.snapshot = Some(next);
                self.failures = 0;
                self.error = None;
                StepOutcome {
                    delay: next_delay(interval, 0, None),
                    toasts,
                    error: None,
                }
            }
            Err(err) => {
                self.failures = self.failures.saturating_add(1);
                let retry_after = match &err {
                    FetchError::RateLimited { retry_after } => *retry_after,
                    _ => None,
                };
                self.error = Some(err.clone());
                StepOutcome {
                    delay: next_delay(interval, self.failures, retry_after),
                    toasts: Vec::new(),
                    error: Some(err),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::notify::fixtures::issue;
    use super::*;

    const I: Duration = Duration::from_secs(60);

    fn snap(q: &[u64]) -> Snapshot {
        Snapshot {
            questions: q.iter().map(|x| issue("o/r", *x)).collect(),
        }
    }

    fn enabled() -> BTreeSet<NotificationType> {
        BTreeSet::from([NotificationType::Question])
    }

    fn step(
        s: &mut AccountSync,
        seen: &mut AccountSeen,
        r: Result<Snapshot, FetchError>,
    ) -> StepOutcome {
        s.apply(&"a".to_owned(), I, &enabled(), seen, r)
    }

    #[test]
    fn first_poll_silent_second_poll_notifies_once() {
        let (mut s, mut seen) = (AccountSync::default(), AccountSeen::default());
        assert!(step(&mut s, &mut seen, Ok(snap(&[1]))).toasts.is_empty());
        assert!(step(&mut s, &mut seen, Ok(snap(&[1]))).toasts.is_empty());
        assert_eq!(step(&mut s, &mut seen, Ok(snap(&[1, 2]))).toasts.len(), 1);
        assert!(step(&mut s, &mut seen, Ok(snap(&[1, 2]))).toasts.is_empty());
    }

    #[test]
    fn failures_back_off_and_success_resets() {
        let (mut s, mut seen) = (AccountSync::default(), AccountSeen::default());
        let fail = || Err(FetchError::Failed("down".into()));
        assert_eq!(
            step(&mut s, &mut seen, fail()).delay,
            Duration::from_secs(10)
        );
        assert_eq!(
            step(&mut s, &mut seen, fail()).delay,
            Duration::from_secs(20)
        );
        assert_eq!(s.consecutive_failures(), 2);
        let ok = step(&mut s, &mut seen, Ok(snap(&[])));
        assert_eq!(ok.delay, I);
        assert_eq!(s.consecutive_failures(), 0);
        assert!(s.error().is_none());
    }

    #[test]
    fn rate_limit_retry_after_is_honoured() {
        let (mut s, mut seen) = (AccountSync::default(), AccountSeen::default());
        let err = FetchError::RateLimited {
            retry_after: Some(Duration::from_secs(600)),
        };
        assert_eq!(
            step(&mut s, &mut seen, Err(err)).delay,
            Duration::from_secs(600)
        );
    }

    #[test]
    fn failure_keeps_last_snapshot() {
        let (mut s, mut seen) = (AccountSync::default(), AccountSeen::default());
        step(&mut s, &mut seen, Ok(snap(&[1, 2])));
        step(&mut s, &mut seen, Err(FetchError::Failed("x".into())));
        assert_eq!(s.snapshot(), Some(&snap(&[1, 2])));
    }

    #[test]
    fn accounts_are_independent() {
        let (mut bad, mut good) = (AccountSync::default(), AccountSync::default());
        let (mut seen_bad, mut seen_good) = (AccountSeen::default(), AccountSeen::default());
        for _ in 0..3 {
            step(&mut bad, &mut seen_bad, Err(FetchError::Failed("x".into())));
        }
        let ok = step(&mut good, &mut seen_good, Ok(snap(&[1])));
        assert_eq!(ok.delay, I);
        assert_eq!(good.consecutive_failures(), 0);
        assert_eq!(bad.consecutive_failures(), 3);
        assert!(bad.snapshot().is_none());
        assert_eq!(good.snapshot(), Some(&snap(&[1])));
    }
}
