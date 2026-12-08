//! Deadline reminders already shown, persisted across restarts so each question is reminded at
//! most once.

use super::StoreError;
use super::fsutil::{MigrationStep, load_versioned, write_atomic};
use crate::reminder::ReminderState;
use std::path::Path;

pub const REMINDERS_FILE: &str = "reminders.json";
const SCHEMA_VERSION: u32 = 1;

fn v0_to_v1(value: serde_json::Value) -> serde_json::Value {
    value
}

const STEPS: &[MigrationStep] = &[v0_to_v1];

/// Loads `<dir>/reminders.json`; a corrupt file is backed up and replaced by an empty state.
///
/// # Errors
/// I/O failure or a file from a newer schema version.
pub fn load_reminders(dir: &Path) -> Result<ReminderState, StoreError> {
    let (mut state, _) = load_versioned::<ReminderState>(&dir.join(REMINDERS_FILE), STEPS)?;
    state.schema_version = SCHEMA_VERSION;
    Ok(state)
}

/// Atomically writes `<dir>/reminders.json`.
///
/// # Errors
/// Encoding or I/O failure.
pub fn save_reminders(dir: &Path, state: &ReminderState) -> Result<(), StoreError> {
    write_atomic(&dir.join(REMINDERS_FILE), &serde_json::to_vec(state)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reminder::ReminderEntry;

    #[test]
    fn roundtrip_and_corrupt_reset() {
        let dir = tempfile::tempdir().unwrap();
        let mut state = ReminderState::default();
        state.accounts.entry("a".into()).or_default().insert(
            "o/r#1".into(),
            ReminderEntry {
                first_seen: 1,
                end: 2,
                fired: true,
            },
        );
        save_reminders(dir.path(), &state).unwrap();
        assert_eq!(load_reminders(dir.path()).unwrap(), state);
        std::fs::write(dir.path().join(REMINDERS_FILE), "garbage").unwrap();
        assert_eq!(
            load_reminders(dir.path()).unwrap(),
            ReminderState::default()
        );
    }
}
