//! Questions already reported to the chat webhook, per account, persisted across restarts so
//! each question is announced at most once.

use super::StoreError;
use super::fsutil::{MigrationStep, load_versioned, write_atomic};
use super::seen::SeenIds;
use crate::model::AccountId;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;

pub const CHAT_NOTIFIED_FILE: &str = "chat-notified.json";
const SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ChatNotified {
    pub schema_version: u32,
    pub accounts: BTreeMap<AccountId, SeenIds>,
    /// Questions waiting for the next daily digest (#706); `mention` holds the forge login.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub digest: Vec<PendingDigest>,
    /// When the oldest waiting digest item was queued; the digest goes out a day later.
    #[serde(
        with = "time::serde::rfc3339::option",
        skip_serializing_if = "Option::is_none"
    )]
    pub digest_since: Option<time::OffsetDateTime>,
}

/// One queued digest line and the account it belongs to (removed with the account).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingDigest {
    pub account: AccountId,
    pub item: crate::chat::DigestItem,
}

impl Default for ChatNotified {
    fn default() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            accounts: BTreeMap::new(),
            digest: Vec::new(),
            digest_since: None,
        }
    }
}

fn v0_to_v1(value: Value) -> Value {
    value
}

const STEPS: &[MigrationStep] = &[v0_to_v1];

/// Loads `<dir>/chat-notified.json`; a corrupt file is backed up and replaced by an empty state.
///
/// # Errors
/// I/O failure or a file from a newer schema version.
pub fn load_chat_notified(dir: &Path) -> Result<ChatNotified, StoreError> {
    let (mut state, _) = load_versioned::<ChatNotified>(&dir.join(CHAT_NOTIFIED_FILE), STEPS)?;
    state.schema_version = SCHEMA_VERSION;
    Ok(state)
}

/// Atomically writes `<dir>/chat-notified.json`.
///
/// # Errors
/// Encoding or I/O failure.
pub fn save_chat_notified(dir: &Path, state: &ChatNotified) -> Result<(), StoreError> {
    write_atomic(&dir.join(CHAT_NOTIFIED_FILE), &serde_json::to_vec(state)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_corrupt_reset() {
        let dir = tempfile::tempdir().unwrap();
        let mut state = ChatNotified::default();
        state
            .accounts
            .entry("a".into())
            .or_default()
            .insert("o/r#1");
        save_chat_notified(dir.path(), &state).unwrap();
        assert_eq!(load_chat_notified(dir.path()).unwrap(), state);
        std::fs::write(dir.path().join(CHAT_NOTIFIED_FILE), "garbage").unwrap();
        assert_eq!(
            load_chat_notified(dir.path()).unwrap(),
            ChatNotified::default()
        );
    }
}
