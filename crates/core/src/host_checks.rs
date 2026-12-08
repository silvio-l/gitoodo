//! The last check of each remote machine's coding agents (#957): installed, signed in, version.
//! Kept apart from `orchestration.json` because it is an observation, not a setting: the
//! machine list shows it next to the switches, and "Check again" replaces it. No secrets.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::remote_machine::AgentReport;
use crate::store::StoreError;

/// File in the app's data folder.
pub const FILE_NAME: &str = "host-checks.json";

/// What one check found on a machine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Seen {
    /// Every supported agent, ready or not.
    pub agents: Vec<AgentReport>,
    /// Seconds since the Unix epoch.
    pub checked_at: u64,
}

/// The last check per machine name; a missing or unreadable file is no check yet.
#[must_use]
pub fn load(dir: &Path) -> BTreeMap<String, Seen> {
    std::fs::read(dir.join(FILE_NAME))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn save(dir: &Path, all: &BTreeMap<String, Seen>) -> Result<(), StoreError> {
    let bytes = serde_json::to_vec_pretty(all)?;
    crate::store::fsutil::write_atomic(&dir.join(FILE_NAME), &bytes)
}

/// Stores what a check of `name` found now, replacing the earlier one.
///
/// # Errors
/// The file cannot be written.
pub fn record(dir: &Path, name: &str, agents: Vec<AgentReport>) -> Result<Seen, StoreError> {
    let checked_at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let seen = Seen { agents, checked_at };
    let mut all = load(dir);
    all.insert(name.to_owned(), seen.clone());
    save(dir, &all)?;
    Ok(seen)
}

/// Drops the check of a removed machine; nothing to drop is fine.
///
/// # Errors
/// The file cannot be written.
pub fn forget(dir: &Path, name: &str) -> Result<(), StoreError> {
    let mut all = load(dir);
    if all.remove(name).is_some() {
        save(dir, &all)?;
    }
    Ok(())
}

/// Moves the check of a renamed machine to its new name (#2549); nothing to move is fine.
///
/// # Errors
/// The file cannot be written.
pub fn rename(dir: &Path, old: &str, new: &str) -> Result<(), StoreError> {
    let mut all = load(dir);
    if let Some(seen) = all.remove(old) {
        all.insert(new.to_owned(), seen);
        save(dir, &all)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::remote_machine::{Agent, Login};

    fn claude(ready: bool) -> AgentReport {
        AgentReport {
            agent: Agent::Claude,
            installed: true,
            login: if ready { Login::Yes } else { Login::No },
            version: Some("2.1.0".into()),
            ready,
        }
    }

    #[test]
    fn the_last_check_per_machine_is_kept_and_forgotten() {
        let dir = tempfile::tempdir().unwrap();
        assert!(load(dir.path()).is_empty());
        record(dir.path(), "pc", vec![claude(false)]).unwrap();
        record(dir.path(), "mini", vec![claude(true)]).unwrap();
        // A new check replaces the earlier one.
        let seen = record(dir.path(), "pc", vec![claude(true)]).unwrap();
        let all = load(dir.path());
        assert_eq!(all["pc"], seen);
        assert!(all["pc"].agents[0].ready);
        assert!(seen.checked_at > 0);
        forget(dir.path(), "pc").unwrap();
        forget(dir.path(), "gone").unwrap();
        assert_eq!(load(dir.path()).keys().collect::<Vec<_>>(), ["mini"]);
    }

    #[test]
    fn an_unreadable_file_is_no_check() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(FILE_NAME), "not json").unwrap();
        assert!(load(dir.path()).is_empty());
    }
}
