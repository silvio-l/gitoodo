//! `rating.json`: the local counters of the store-build rating request (`crate::rating`). Never
//! exported (see `transfer`), never sent.

use super::StoreError;
use super::fsutil::{MigrationStep, load_versioned, write_atomic};
use crate::rating::RatingState;
use std::path::Path;

pub const RATING_FILE: &str = "rating.json";

const STEPS: &[MigrationStep] = &[];

/// Loads the counters; a missing or corrupt file yields the defaults.
///
/// # Errors
/// I/O failure or a file from a newer app version.
pub fn load_rating(dir: &Path) -> Result<RatingState, StoreError> {
    let (state, _recovered): (RatingState, bool) = load_versioned(&dir.join(RATING_FILE), STEPS)?;
    Ok(state)
}

/// Saves the counters.
///
/// # Errors
/// Encoding or I/O failure.
pub fn save_rating(dir: &Path, state: &RatingState) -> Result<(), StoreError> {
    write_atomic(&dir.join(RATING_FILE), &serde_json::to_vec(state)?)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrips_and_declines_survive_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(load_rating(dir.path()).unwrap(), RatingState::default());
        let mut state = RatingState::default();
        state.record_answer(5);
        state.decline();
        save_rating(dir.path(), &state).unwrap();
        assert_eq!(load_rating(dir.path()).unwrap(), state);
    }
}
