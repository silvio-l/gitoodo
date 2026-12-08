//! Human control over the orchestrator (#568): one global pause switch and per-PR holds and
//! vetoes, persisted in `<state dir>/control.json` so they survive restarts and are seen by the
//! classifier, the dispatcher and the app alike (each re-reads the small file when it acts).
//!
//! * `paused`: no automation writes (classifier) and no new assignments or merges
//!   (dispatcher). Resuming continues where it stopped; nothing is forgotten.
//! * `held`: the pull request is not auto-merged until the hold is lifted; the merge simply
//!   waits.
//! * `vetoed`: the pull request is never auto-merged; the issue stays visible to a human.
//!
//! Pull requests are keyed `account/owner/name#number` like the dispatcher's issue keys.

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

pub const FILE_NAME: &str = "control.json";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ControlState {
    pub paused: bool,
    pub held: BTreeSet<String>,
    pub vetoed: BTreeSet<String>,
}

/// How a pull request stands against the human switches.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MergeGate {
    Open,
    Held,
    Vetoed,
}

#[must_use]
pub fn path_in(state_dir: &Path) -> PathBuf {
    state_dir.join(FILE_NAME)
}

/// Key of a pull request in `held` and `vetoed`.
#[must_use]
pub fn pull_key(account_id: &str, repo: &str, number: u64) -> String {
    format!("{account_id}/{repo}#{number}")
}

impl ControlState {
    /// Reads the file. A missing or unreadable file is the default (not paused, nothing held): a
    /// broken file must not silently stop or silently resume anything, so it fails open only
    /// into the state a fresh install has.
    #[must_use]
    pub fn load(state_dir: &Path) -> Self {
        std::fs::read_to_string(path_in(state_dir))
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    /// Writes the file atomically (temp file, rename).
    ///
    /// # Errors
    /// The file cannot be written.
    pub fn save(&self, state_dir: &Path) -> std::io::Result<()> {
        let bytes = serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?;
        // A temp file of its own per write, so parallel writers never share one (#1382).
        crate::store::fsutil::write_atomic(&path_in(state_dir), &bytes).map_err(|e| match e {
            crate::store::StoreError::Io(err) => err,
            other => std::io::Error::other(other.to_string()),
        })
    }

    #[must_use]
    pub fn gate(&self, key: &str) -> MergeGate {
        if self.vetoed.contains(key) {
            MergeGate::Vetoed
        } else if self.held.contains(key) {
            MergeGate::Held
        } else {
            MergeGate::Open
        }
    }

    /// Sets `key` to `gate`; `Open` removes it from both lists.
    pub fn set_gate(&mut self, key: &str, gate: MergeGate) {
        self.held.remove(key);
        self.vetoed.remove(key);
        match gate {
            MergeGate::Open => {}
            MergeGate::Held => {
                self.held.insert(key.to_owned());
            }
            MergeGate::Vetoed => {
                self.vetoed.insert(key.to_owned());
            }
        }
    }
}

/// Reads, changes and saves the control file in one step, under the lock on
/// `control.json.lock`, so a parallel change of another process is not lost (#1382).
///
/// # Errors
/// The file cannot be written, or another process kept it locked (kind `WouldBlock`, retryable).
pub fn update(
    state_dir: &Path,
    change: impl FnOnce(&mut ControlState),
) -> std::io::Result<ControlState> {
    let _lock =
        crate::store::fsutil::lock_sidecar(&path_in(state_dir), crate::store::fsutil::LOCK_WAIT)?;
    let mut state = ControlState::load(state_dir);
    change(&mut state);
    state.save(state_dir)?;
    Ok(state)
}

/// Pull requests whose auto-merge the dispatcher enabled at the forge (#583): the forge merges
/// them by itself, so a hold or veto here no longer stops them. The dispatcher rewrites
/// `<state dir>/auto-merge.json` whenever its watch list changes; the classifier marks the rows.
pub const AUTO_MERGE_FILE: &str = "auto-merge.json";

/// Reads the pull keys with forge auto-merge; a missing or broken file means none.
#[must_use]
pub fn load_auto_merge(state_dir: &Path) -> BTreeSet<String> {
    std::fs::read_to_string(state_dir.join(AUTO_MERGE_FILE))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

/// Writes the pull keys with forge auto-merge atomically (temp file, rename).
///
/// # Errors
/// The file cannot be written.
pub fn save_auto_merge(state_dir: &Path, keys: &BTreeSet<String>) -> std::io::Result<()> {
    std::fs::create_dir_all(state_dir)?;
    let path = state_dir.join(AUTO_MERGE_FILE);
    let tmp = path.with_extension("json.tmp");
    std::fs::write(
        &tmp,
        serde_json::to_vec(keys).map_err(std::io::Error::other)?,
    )?;
    std::fs::rename(&tmp, &path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_merge_keys_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        assert!(load_auto_merge(dir.path()).is_empty());
        let keys: BTreeSet<String> = [pull_key("acc", "o/n", 7)].into();
        save_auto_merge(dir.path(), &keys).unwrap();
        assert_eq!(load_auto_merge(dir.path()), keys);
        std::fs::write(dir.path().join(AUTO_MERGE_FILE), "[1,").unwrap();
        assert!(load_auto_merge(dir.path()).is_empty());
    }

    #[test]
    fn the_global_switch_and_gates_survive_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(ControlState::load(dir.path()), ControlState::default());
        let key = pull_key("acc", "o/n", 7);
        update(dir.path(), |s| {
            s.paused = true;
            s.set_gate(&key, MergeGate::Held);
        })
        .unwrap();
        let loaded = ControlState::load(dir.path());
        assert!(loaded.paused);
        assert_eq!(loaded.gate(&key), MergeGate::Held);
        update(dir.path(), |s| s.set_gate(&key, MergeGate::Vetoed)).unwrap();
        let loaded = ControlState::load(dir.path());
        assert_eq!(loaded.gate(&key), MergeGate::Vetoed);
        assert!(loaded.held.is_empty());
        update(dir.path(), |s| {
            s.paused = false;
            s.set_gate(&key, MergeGate::Open);
        })
        .unwrap();
        assert_eq!(ControlState::load(dir.path()), ControlState::default());
    }

    #[test]
    fn a_broken_file_reads_as_the_default() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(path_in(dir.path()), "{not json").unwrap();
        assert!(!ControlState::load(dir.path()).paused);
    }
}
