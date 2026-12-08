//! Seen question ids per account, bounded, persisted across restarts.

use super::StoreError;
use super::fsutil::{MigrationStep, load_versioned, write_atomic};
use crate::model::AccountId;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, VecDeque};
use std::path::Path;

pub const SEEN_FILE: &str = "seen.json";
const SCHEMA_VERSION: u32 = 1;
/// Maximum ids remembered per list; the oldest are dropped first.
pub const MAX_SEEN_IDS: usize = 500;

/// Insertion-ordered id set with a size bound.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeenIds(VecDeque<String>);

impl SeenIds {
    #[must_use]
    pub fn contains(&self, id: &str) -> bool {
        self.0.iter().any(|seen| seen == id)
    }

    /// Returns `true` when the id was new.
    pub fn insert(&mut self, id: &str) -> bool {
        if self.contains(id) {
            return false;
        }
        self.0.push_back(id.to_owned());
        self.trim();
        true
    }

    fn trim(&mut self) {
        while self.0.len() > MAX_SEEN_IDS {
            self.0.pop_front();
        }
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AccountSeen {
    /// Question ids, see `sync::question_id`.
    pub questions: SeenIds,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SeenState {
    pub schema_version: u32,
    pub accounts: BTreeMap<AccountId, AccountSeen>,
}

impl Default for SeenState {
    fn default() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            accounts: BTreeMap::new(),
        }
    }
}

impl SeenState {
    pub fn account_mut(&mut self, id: &str) -> &mut AccountSeen {
        self.accounts.entry(id.to_owned()).or_default()
    }

    /// Forget a removed account.
    pub fn remove_account(&mut self, id: &str) {
        self.accounts.remove(id);
    }

    fn normalize(&mut self) {
        for seen in self.accounts.values_mut() {
            seen.questions.trim();
        }
    }
}

/// No v0 files exist in the wild; the step only gives the chain its first version.
fn v0_to_v1(value: Value) -> Value {
    value
}

const STEPS: &[MigrationStep] = &[v0_to_v1];

/// Loads `<dir>/seen.json`; a corrupt file is backed up and replaced by an empty state.
///
/// # Errors
/// I/O failure or a file from a newer schema version.
pub fn load_seen(dir: &Path) -> Result<SeenState, StoreError> {
    let (mut state, _) = load_versioned::<SeenState>(&dir.join(SEEN_FILE), STEPS)?;
    state.schema_version = SCHEMA_VERSION;
    state.normalize();
    Ok(state)
}

/// Atomically writes `<dir>/seen.json`.
///
/// # Errors
/// Encoding or I/O failure.
pub fn save_seen(dir: &Path, state: &SeenState) -> Result<(), StoreError> {
    write_atomic(&dir.join(SEEN_FILE), &serde_json::to_vec(state)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn insert_is_idempotent_and_bounded() {
        let mut ids = SeenIds::default();
        assert!(ids.insert("a"));
        assert!(!ids.insert("a"));
        for n in 0..(MAX_SEEN_IDS + 10) {
            ids.insert(&format!("id{n}"));
        }
        assert_eq!(ids.len(), MAX_SEEN_IDS);
        assert!(!ids.contains("a"));
        assert!(!ids.contains("id0"));
        assert!(ids.contains(&format!("id{}", MAX_SEEN_IDS + 9)));
    }

    #[test]
    fn persists_per_account() {
        let dir = tempfile::tempdir().unwrap();
        let mut state = SeenState::default();
        state.account_mut("a1").questions.insert("o/r#1");
        state.account_mut("a2").questions.insert("o/r#7");
        save_seen(dir.path(), &state).unwrap();
        let loaded = load_seen(dir.path()).unwrap();
        assert_eq!(loaded, state);
        assert!(loaded.accounts["a1"].questions.contains("o/r#1"));
        assert!(!loaded.accounts["a2"].questions.contains("o/r#1"));
    }

    #[test]
    fn oversized_file_is_trimmed_on_load() {
        let dir = tempfile::tempdir().unwrap();
        let ids: Vec<String> = (0..MAX_SEEN_IDS + 5).map(|n| format!("\"{n}\"")).collect();
        let json = format!(
            r#"{{"schema_version":1,"accounts":{{"a":{{"questions":[{}]}}}}}}"#,
            ids.join(",")
        );
        std::fs::write(dir.path().join(SEEN_FILE), json).unwrap();
        let loaded = load_seen(dir.path()).unwrap();
        assert_eq!(loaded.accounts["a"].questions.len(), MAX_SEEN_IDS);
        assert!(!loaded.accounts["a"].questions.contains("0"));
    }

    #[test]
    fn corrupt_file_resets_to_empty() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(SEEN_FILE), "garbage").unwrap();
        assert_eq!(load_seen(dir.path()).unwrap(), SeenState::default());
        assert!(dir.path().join("seen.json.corrupt").exists());
    }
}
