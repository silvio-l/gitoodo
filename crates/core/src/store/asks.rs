//! `asks.json`: the time of the last ask shared by the rating request and the support card
//! (`crate::asks`). Never exported (see `transfer`), never sent.

use super::StoreError;
use super::fsutil::{MigrationStep, load_versioned, write_atomic};
use crate::asks::AskLedger;
use std::path::Path;

pub const ASKS_FILE: &str = "asks.json";

const STEPS: &[MigrationStep] = &[];

/// Loads the ledger; a missing or corrupt file yields the defaults.
///
/// # Errors
/// I/O failure or a file from a newer app version.
pub fn load_asks(dir: &Path) -> Result<AskLedger, StoreError> {
    let (ledger, _recovered): (AskLedger, bool) = load_versioned(&dir.join(ASKS_FILE), STEPS)?;
    Ok(ledger)
}

/// Saves the ledger.
///
/// # Errors
/// Encoding or I/O failure.
pub fn save_asks(dir: &Path, ledger: &AskLedger) -> Result<(), StoreError> {
    write_atomic(&dir.join(ASKS_FILE), &serde_json::to_vec(ledger)?)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::asks::{AskCap, AskKind};
    use crate::rating::{Moment, RatingState};
    use crate::store::{SupportState, load_rating, save_rating, save_support};

    #[test]
    fn missing_file_is_default_and_roundtrips() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(load_asks(dir.path()).unwrap(), AskLedger::default());
        let mut cap = AskCap::default();
        assert!(cap.claim(AskKind::Support, 1_800_000_000));
        save_asks(dir.path(), &cap.ledger).unwrap();
        assert_eq!(load_asks(dir.path()).unwrap(), cap.ledger);
    }

    /// Anti-gating: whatever someone answers on the support card ("Später", "Nicht mehr
    /// fragen", a payment link) never changes the rating state, the shared ledger or the rating
    /// decision. Only the moment of an ask is shared, never its answer.
    #[test]
    fn support_answers_never_change_the_rating_state() {
        let dir = tempfile::tempdir().unwrap();
        let mut rating = RatingState::default();
        for i in 0..20 {
            rating.record_answer(1_800_000_000 + i);
        }
        save_rating(dir.path(), &rating).unwrap();
        let ledger = AskLedger::default();
        save_asks(dir.path(), &ledger).unwrap();
        let now = 1_800_000_000 + 60 * 86_400;
        let moment = Moment {
            enabled: true,
            app_version: "1.0.0",
            now,
            uptime_secs: 3_600,
            answer_in_flight: false,
            automation: false,
            ui_calm: true,
            store_install: true,
            ask_cap_open: AskCap::new(load_asks(dir.path()).unwrap()).open(now),
        };
        let before = rating.check(&moment);
        assert_eq!(before, Ok(()));

        // The support answers, as `askLater`, `declineAsks` and `paymentLinkOpened` store them.
        for answer in [
            SupportState {
                asks: 1,
                paused_until: 9_999_999_999_999,
                ..SupportState::default()
            },
            SupportState {
                asks: 3,
                declined: true,
                ..SupportState::default()
            },
        ] {
            save_support(dir.path(), answer).unwrap();
            assert_eq!(load_rating(dir.path()).unwrap(), rating);
            assert_eq!(load_asks(dir.path()).unwrap(), ledger);
            let reloaded = load_rating(dir.path()).unwrap();
            let cap = AskCap::new(load_asks(dir.path()).unwrap());
            let again = Moment {
                ask_cap_open: cap.open(now),
                ..moment
            };
            assert_eq!(reloaded.check(&again), before);
        }
    }
}
