//! The shared cap of the rating request, the support card and the weekly review (#712, #707): one ask per session, 14
//! days between asks. The rules are in `gitoodo_core::asks`; this keeps the ledger (`asks.json`)
//! and the session flag. Only the moment of an ask is recorded, never what was answered.

use gitoodo_core::asks::{AskCap, AskKind, ReviewClaim};
use gitoodo_core::store::{StoreError, load_asks, save_asks};
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::State;

/// Managed state: the cap and where its ledger lives.
pub struct AskCapStore {
    dir: PathBuf,
    cap: Mutex<AskCap>,
}

pub fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

impl AskCapStore {
    /// # Errors
    /// Unreadable ledger from a newer app version.
    pub fn load(dir: PathBuf) -> Result<Self, StoreError> {
        Ok(Self {
            cap: Mutex::new(AskCap::new(load_asks(&dir)?)),
            dir,
        })
    }

    fn lock(&self) -> MutexGuard<'_, AskCap> {
        self.cap.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn save(&self, cap: &AskCap) {
        if let Err(err) = save_asks(&self.dir, &cap.ledger) {
            tracing::warn!(event = "asks_save_failed", component = "asks", error = %err);
        }
    }

    /// Whether an ask may run at `now`.
    pub fn open(&self, now: i64) -> bool {
        self.lock().open(now)
    }

    /// Claims the cap for an ask of `kind` at `now`; `true` when it was open (and is now used).
    pub fn claim(&self, kind: AskKind, now: i64) -> bool {
        let mut cap = self.lock();
        let claimed = cap.claim(kind, now);
        if claimed {
            self.save(&cap);
        }
        claimed
    }

    /// The weekly review's claim: `None` when the session already prompted, else whether it
    /// carries the support ask.
    pub fn claim_review(&self, carry_support: bool, now: i64) -> Option<bool> {
        let mut cap = self.lock();
        match cap.claim_review(carry_support, now) {
            ReviewClaim::Taken => None,
            ReviewClaim::Plain => Some(false),
            ReviewClaim::WithAsk => {
                self.save(&cap);
                Some(true)
            }
        }
    }

    /// Takes back an ask that never reached the user (rating `NetworkError`).
    #[cfg_attr(
        not(any(test, all(feature = "store", windows))),
        expect(
            dead_code,
            reason = "only the Windows store build learns about a NetworkError"
        )
    )]
    pub fn withdraw(&self, kind: AskKind, at: i64) {
        let mut cap = self.lock();
        if cap.withdraw(kind, at) {
            self.save(&cap);
        }
    }
}

/// The support card wants to show: `true` when the shared cap allows it (and is now used).
/// The card's answers never come back here.
#[tauri::command]
pub fn claim_support_ask(store: State<'_, AskCapStore>) -> bool {
    store.claim(AskKind::Support, now_secs())
}

/// The weekly review (#707) wants to show; `carry_ask`: the support card's own rules allow an
/// ask. `None` when this session already prompted (the review waits for a later session), else
/// whether the review carries the support ask (then it counts as one in the shared cap).
#[tauri::command]
pub fn claim_review(store: State<'_, AskCapStore>, carry_ask: bool) -> Option<bool> {
    store.claim_review(carry_ask, now_secs())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_review_with_the_ask_is_stored_a_plain_one_only_uses_the_session() {
        let dir = tempfile::tempdir().unwrap();
        let start = 1_800_000_000;
        let store = AskCapStore::load(dir.path().to_path_buf()).unwrap();
        assert_eq!(store.claim_review(false, start), Some(false));
        assert_eq!(store.claim_review(true, start), None);
        assert!(!store.claim(AskKind::Rating, start));
        let next = AskCapStore::load(dir.path().to_path_buf()).unwrap();
        assert!(next.open(start), "a plain review starts no spacing");
        assert_eq!(next.claim_review(true, start + 86_400), Some(true));
        let third = AskCapStore::load(dir.path().to_path_buf()).unwrap();
        assert!(!third.open(start + 14 * 86_400));
        assert!(third.open(start + 15 * 86_400));
    }

    #[test]
    fn the_cap_survives_a_restart_but_the_session_does_not_carry_over() {
        let dir = tempfile::tempdir().unwrap();
        let store = AskCapStore::load(dir.path().to_path_buf()).unwrap();
        let start = 1_800_000_000;
        assert!(store.claim(AskKind::Support, start));
        assert!(!store.claim(AskKind::Rating, start + 30 * 86_400));
        let next = AskCapStore::load(dir.path().to_path_buf()).unwrap();
        assert!(!next.open(start + 13 * 86_400));
        assert!(next.claim(AskKind::Rating, start + 14 * 86_400));
        next.withdraw(AskKind::Rating, start + 14 * 86_400);
        let third = AskCapStore::load(dir.path().to_path_buf()).unwrap();
        assert!(
            third.open(start + 14 * 86_400),
            "the withdrawn rating is not counted"
        );
    }
}
