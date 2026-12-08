//! What the user has seen in the app, per account, persisted across restarts (`viewed.json`):
//! the seen marks of questions, so they survive a restart. Local only: never exported (see `transfer`), never sent.
//!
//! Rules (see `docs/counters.md`):
//! - An item counts as seen once it was visible in the opened list; the mark stores the item's
//!   activity time at that moment.
//! - Newer activity than the mark makes the item unseen again.
//! - A snoozed question is hidden until its wake-up time; new activity does not wake it early
//!   (keep it simple: the snooze is the user's explicit choice). Expired snoozes are inert and
//!   dropped on the next prune.

use super::StoreError;
use super::fsutil::{MigrationStep, load_versioned, write_atomic};
use crate::model::AccountId;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;
use time::OffsetDateTime;

pub const VIEWED_FILE: &str = "viewed.json";
const SCHEMA_VERSION: u32 = 1;

/// Item key (`q:<repo>#<number>`, `n:<id>`) to the activity time (unix seconds) seen last.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SeenMarks(BTreeMap<String, i64>);

impl SeenMarks {
    #[must_use]
    pub const fn new() -> Self {
        Self(BTreeMap::new())
    }

    /// Whether an item with this activity is unseen: never seen, or active since.
    #[must_use]
    pub fn is_unseen(&self, key: &str, activity: OffsetDateTime) -> bool {
        self.0
            .get(key)
            .is_none_or(|seen| *seen < activity.unix_timestamp())
    }

    /// Records the item as seen at `activity`; returns whether it was unseen before.
    pub fn mark_seen(&mut self, key: &str, activity: OffsetDateTime) -> bool {
        if !self.is_unseen(key, activity) {
            return false;
        }
        self.0.insert(key.to_owned(), activity.unix_timestamp());
        true
    }

    /// Keeps only the marks `keep` accepts (items that still exist); bounds the file.
    pub fn retain(&mut self, mut keep: impl FnMut(&str) -> bool) {
        self.0.retain(|key, _| keep(key));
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

/// Item key to the wake-up time (unix seconds) of a snoozed item.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SnoozeMarks(BTreeMap<String, i64>);

impl SnoozeMarks {
    #[must_use]
    pub const fn new() -> Self {
        Self(BTreeMap::new())
    }

    /// Whether the item is still snoozed at `now` (the wake-up time itself is awake).
    #[must_use]
    pub fn is_snoozed(&self, key: &str, now: OffsetDateTime) -> bool {
        self.0
            .get(key)
            .is_some_and(|until| *until > now.unix_timestamp())
    }

    /// Wake-up time (unix seconds) of the item while it is still snoozed at `now`.
    #[must_use]
    pub fn until(&self, key: &str, now: OffsetDateTime) -> Option<i64> {
        self.0
            .get(key)
            .copied()
            .filter(|until| *until > now.unix_timestamp())
    }

    /// Snoozes the item until `until`; a time not after `now` unsnoozes it instead.
    /// Returns whether anything changed.
    pub fn snooze(&mut self, key: &str, until: OffsetDateTime, now: OffsetDateTime) -> bool {
        if until <= now {
            return self.unsnooze(key);
        }
        self.0.insert(key.to_owned(), until.unix_timestamp()) != Some(until.unix_timestamp())
    }

    /// Wakes the item; returns whether it was snoozed.
    pub fn unsnooze(&mut self, key: &str) -> bool {
        self.0.remove(key).is_some()
    }

    /// Drops expired snoozes and those `keep` rejects (vanished items); bounds the file.
    pub fn prune(&mut self, now: OffsetDateTime, mut keep: impl FnMut(&str) -> bool) {
        let now = now.unix_timestamp();
        self.0.retain(|key, until| *until > now && keep(key));
    }

    /// The earliest wake-up time still ahead of `now`, to schedule the next refresh.
    #[must_use]
    pub fn next_wake(&self, now: OffsetDateTime) -> Option<OffsetDateTime> {
        let now = now.unix_timestamp();
        self.0
            .values()
            .filter(|until| **until > now)
            .min()
            .and_then(|until| OffsetDateTime::from_unix_timestamp(*until).ok())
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
pub struct AccountViewed {
    pub seen: SeenMarks,
    pub snoozed: SnoozeMarks,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ViewedState {
    pub schema_version: u32,
    pub accounts: BTreeMap<AccountId, AccountViewed>,
}

impl Default for ViewedState {
    fn default() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            accounts: BTreeMap::new(),
        }
    }
}

impl ViewedState {
    pub fn account_mut(&mut self, id: &str) -> &mut AccountViewed {
        self.accounts.entry(id.to_owned()).or_default()
    }

    /// Forget a removed account.
    pub fn remove_account(&mut self, id: &str) {
        self.accounts.remove(id);
    }
}

/// No v0 files exist in the wild; the step only gives the chain its first version.
fn v0_to_v1(value: Value) -> Value {
    value
}

const STEPS: &[MigrationStep] = &[v0_to_v1];

/// Loads `<dir>/viewed.json`; a corrupt file is backed up and replaced by an empty state.
///
/// # Errors
/// I/O failure or a file from a newer schema version.
pub fn load_viewed(dir: &Path) -> Result<ViewedState, StoreError> {
    let (mut state, _) = load_versioned::<ViewedState>(&dir.join(VIEWED_FILE), STEPS)?;
    state.schema_version = SCHEMA_VERSION;
    Ok(state)
}

/// Atomically writes `<dir>/viewed.json`.
///
/// # Errors
/// Encoding or I/O failure.
pub fn save_viewed(dir: &Path, state: &ViewedState) -> Result<(), StoreError> {
    write_atomic(&dir.join(VIEWED_FILE), &serde_json::to_vec(state)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(secs: i64) -> OffsetDateTime {
        OffsetDateTime::from_unix_timestamp(1_800_000_000 + secs).expect("valid time")
    }

    #[test]
    fn unseen_until_marked_and_again_after_new_activity() {
        let mut marks = SeenMarks::default();
        assert!(marks.is_unseen("q:o/r#1", at(10)));
        assert!(marks.mark_seen("q:o/r#1", at(10)));
        assert!(!marks.is_unseen("q:o/r#1", at(10)));
        assert!(
            !marks.mark_seen("q:o/r#1", at(10)),
            "marking twice changes nothing"
        );
        // Older activity (e.g. a stale list) never moves the mark back.
        assert!(!marks.mark_seen("q:o/r#1", at(5)));
        assert!(marks.is_unseen("q:o/r#1", at(11)), "new activity");
        assert!(
            marks.is_unseen("q:o/r#2", at(10)),
            "other items stay unseen"
        );
    }

    #[test]
    fn retain_drops_marks_of_vanished_items() {
        let mut marks = SeenMarks::default();
        marks.mark_seen("q:o/r#1", at(1));
        marks.mark_seen("q:o/r#7", at(1));
        marks.retain(|key| key == "q:o/r#7");
        assert_eq!(marks.len(), 1);
        assert!(marks.is_unseen("q:o/r#1", at(1)));
    }

    #[test]
    fn persists_marks() {
        let dir = tempfile::tempdir().unwrap();
        let mut state = ViewedState::default();
        let a1 = state.account_mut("a1");
        a1.seen.mark_seen("q:o/r#1", at(3));
        state.account_mut("a2").seen.mark_seen("q:o/r#9", at(1));
        save_viewed(dir.path(), &state).unwrap();

        let loaded = load_viewed(dir.path()).unwrap();
        assert_eq!(loaded, state);
        assert!(!loaded.accounts["a1"].seen.is_unseen("q:o/r#1", at(3)));
        assert!(loaded.accounts["a2"].seen.is_unseen("q:o/r#1", at(3)));
    }

    #[test]
    fn missing_or_corrupt_file_starts_empty() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(load_viewed(dir.path()).unwrap(), ViewedState::default());
        std::fs::write(dir.path().join(VIEWED_FILE), b"{not json").unwrap();
        assert_eq!(load_viewed(dir.path()).unwrap(), ViewedState::default());
    }

    #[test]
    fn snooze_expires_by_time_and_unsnoozes() {
        let mut snoozed = SnoozeMarks::default();
        assert!(!snoozed.is_snoozed("q:o/r#1", at(0)));
        assert!(snoozed.snooze("q:o/r#1", at(100), at(0)));
        assert!(
            !snoozed.snooze("q:o/r#1", at(100), at(0)),
            "same time again"
        );
        assert!(snoozed.is_snoozed("q:o/r#1", at(99)));
        assert_eq!(
            snoozed.until("q:o/r#1", at(99)),
            Some(at(100).unix_timestamp())
        );
        assert_eq!(snoozed.until("q:o/r#1", at(100)), None);
        assert!(
            !snoozed.is_snoozed("q:o/r#1", at(100)),
            "awake at the wake-up time"
        );
        assert!(!snoozed.is_snoozed("q:o/r#2", at(1)));
        assert_eq!(snoozed.next_wake(at(0)), Some(at(100)));
        assert_eq!(snoozed.next_wake(at(100)), None);
        assert!(snoozed.unsnooze("q:o/r#1"));
        assert!(!snoozed.unsnooze("q:o/r#1"));
        // A time in the past is no snooze.
        assert!(!snoozed.snooze("q:o/r#1", at(5), at(10)));
        assert!(snoozed.is_empty());
    }

    #[test]
    fn prune_drops_expired_and_vanished() {
        let mut snoozed = SnoozeMarks::default();
        snoozed.snooze("q:o/r#1", at(50), at(0));
        snoozed.snooze("q:o/r#2", at(500), at(0));
        snoozed.snooze("q:o/r#3", at(500), at(0));
        snoozed.prune(at(100), |key| key != "q:o/r#3");
        assert_eq!(snoozed.len(), 1);
        assert!(snoozed.is_snoozed("q:o/r#2", at(100)));
    }

    #[test]
    fn snoozes_persist_and_old_files_load() {
        let dir = tempfile::tempdir().unwrap();
        let mut state = ViewedState::default();
        state
            .account_mut("a1")
            .snoozed
            .snooze("q:o/r#1", at(100), at(0));
        save_viewed(dir.path(), &state).unwrap();
        let loaded = load_viewed(dir.path()).unwrap();
        assert_eq!(loaded, state);
        assert!(loaded.accounts["a1"].snoozed.is_snoozed("q:o/r#1", at(50)));

        // A file from before snoozing has no `snoozed` field.
        std::fs::write(
            dir.path().join(VIEWED_FILE),
            br#"{"schema_version":1,"accounts":{"a":{"seen":{"q:o/r#1":5}}}}"#,
        )
        .unwrap();
        let old = load_viewed(dir.path()).unwrap();
        assert!(old.accounts["a"].snoozed.is_empty());
        // Wrong-typed snooze data falls back to an empty state instead of failing.
        std::fs::write(
            dir.path().join(VIEWED_FILE),
            br#"{"accounts":{"a":{"snoozed":"x"}}}"#,
        )
        .unwrap();
        assert!(load_viewed(dir.path()).unwrap().accounts.is_empty());
    }

    #[test]
    fn remove_account_forgets_it() {
        let mut state = ViewedState::default();
        state.account_mut("a").seen.mark_seen("q:o/r#1", at(1));
        state.remove_account("a");
        assert!(state.accounts.is_empty());
    }
}
