//! The confirmation of irreversible release steps (#1145).
//!
//! A tag, a forge release or a publishing script cannot be taken back, so they run only with a
//! [`Confirmed`] proof for exactly the plan the user saw. The proof follows the pattern of the
//! other approvals (the typed confirmation of a repository delete, the chat proposals that apply
//! only after the human's OK in the app):
//!
//! - Only [`ConfirmationBook::redeem`] makes a [`Confirmed`]; it has no public constructor and no
//!   `Deserialize`, so nothing read from a file, the forge, the CLI or the MCP becomes one.
//! - The book lives in the memory of the app process (Tauri state). [`ConfirmationBook::issue`]
//!   is called only by the app's preview command, which the app window shows before "Complete"
//!   or "Retry"; the token goes to the window and nowhere else (never into a file or a log).
//!   The background services, the CLI and `gitoodo mcp` run in other processes and have no book,
//!   so an agent, the chat or a script cannot get or forge a token.
//! - A token is random (128 bits from the OS), bound to one purpose (the plan's fingerprint:
//!   repository, milestone, version, tag, commit and the steps), used once and valid for
//!   [`CONFIRMATION_TTL`]. A plan that changed meanwhile (another commit on the base branch,
//!   edited steps) has another fingerprint, and the old token confirms nothing.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

/// How long a token stays valid after the preview.
pub const CONFIRMATION_TTL: Duration = Duration::from_secs(10 * 60);
/// Tokens kept at once; the oldest goes first.
const MAX_LIVE: usize = 32;

/// Proof that the user confirmed the plan with fingerprint [`Confirmed::purpose`] in the app.
#[derive(Debug, PartialEq, Eq)]
pub struct Confirmed {
    purpose: String,
}

impl Confirmed {
    /// Whether this proof confirms `purpose`.
    #[must_use]
    pub fn covers(&self, purpose: &str) -> bool {
        !purpose.is_empty() && self.purpose == purpose
    }

    /// The purpose (plan fingerprint) this proof confirms.
    #[must_use]
    pub fn purpose(&self) -> &str {
        &self.purpose
    }

    /// The proof for a run whose fingerprint changed by the user's own choice after this proof
    /// was redeemed ([`super::resolve`]); only the release run module can do this.
    pub(super) fn rebind(self, purpose: &str) -> Self {
        Self {
            purpose: purpose.to_owned(),
        }
    }
}

struct Entry {
    purpose: String,
    issued: Instant,
}

/// The app's live confirmation tokens.
#[derive(Default)]
pub struct ConfirmationBook {
    entries: Mutex<HashMap<String, Entry>>,
}

impl ConfirmationBook {
    /// A new token for `purpose`; `None` only when the OS has no randomness.
    #[must_use]
    pub fn issue(&self, purpose: &str) -> Option<String> {
        self.issue_at(purpose, Instant::now())
    }

    fn issue_at(&self, purpose: &str, now: Instant) -> Option<String> {
        let mut bytes = [0_u8; 16];
        getrandom::fill(&mut bytes).ok()?;
        let token: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        let mut entries = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        entries.retain(|_, e| now.saturating_duration_since(e.issued) < CONFIRMATION_TTL);
        while entries.len() >= MAX_LIVE {
            let Some(oldest) = entries
                .iter()
                .min_by_key(|(_, e)| e.issued)
                .map(|(k, _)| k.clone())
            else {
                break;
            };
            entries.remove(&oldest);
        }
        entries.insert(
            token.clone(),
            Entry {
                purpose: purpose.to_owned(),
                issued: now,
            },
        );
        Some(token)
    }

    /// The proof for `purpose` when `token` was issued for it and is still valid. The token is
    /// used up either way, so a wrong guess cannot be followed by the right purpose.
    #[must_use]
    pub fn redeem(&self, token: &str, purpose: &str) -> Option<Confirmed> {
        self.redeem_at(token, purpose, Instant::now())
    }

    fn redeem_at(&self, token: &str, purpose: &str, now: Instant) -> Option<Confirmed> {
        let entry = self
            .entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(token.trim())?;
        let fresh = now.saturating_duration_since(entry.issued) < CONFIRMATION_TTL;
        (fresh && !purpose.is_empty() && entry.purpose == purpose).then_some(Confirmed {
            purpose: entry.purpose,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_token_confirms_its_purpose_once() {
        let book = ConfirmationBook::default();
        let token = book.issue("plan-a").unwrap();
        assert_eq!(token.len(), 32);
        let proof = book.redeem(&token, "plan-a").unwrap();
        assert!(proof.covers("plan-a"));
        assert!(!proof.covers("plan-b"));
        assert!(book.redeem(&token, "plan-a").is_none(), "used once");
    }

    #[test]
    fn a_token_for_another_plan_or_a_guess_confirms_nothing() {
        let book = ConfirmationBook::default();
        let token = book.issue("plan-a").unwrap();
        assert!(
            book.redeem("0123456789abcdef0123456789abcdef", "plan-a")
                .is_none()
        );
        assert!(book.redeem(&token, "plan-b").is_none());
        // The wrong purpose used the token up.
        assert!(book.redeem(&token, "plan-a").is_none());
        assert!(book.redeem("", "").is_none());
        let empty = book.issue("").unwrap();
        assert!(
            book.redeem(&empty, "").is_none(),
            "an empty purpose never counts"
        );
    }

    #[test]
    fn a_token_expires() {
        let book = ConfirmationBook::default();
        let start = Instant::now();
        let token = book.issue_at("plan", start).unwrap();
        assert!(
            book.redeem_at(&token, "plan", start + CONFIRMATION_TTL)
                .is_none()
        );
        let token = book.issue_at("plan", start).unwrap();
        assert!(
            book.redeem_at(&token, "plan", start + Duration::from_secs(5))
                .is_some()
        );
    }

    #[test]
    fn the_book_keeps_only_the_newest_tokens() {
        let book = ConfirmationBook::default();
        let start = Instant::now();
        let first = book.issue_at("p", start).unwrap();
        for n in 1..=MAX_LIVE {
            let _ = book.issue_at("p", start + Duration::from_millis(n as u64));
        }
        assert!(book.redeem_at(&first, "p", start).is_none());
    }
}
