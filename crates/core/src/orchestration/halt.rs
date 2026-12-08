//! Emergency stop ("Alles anhalten") and what a start does with it.
//!
//! `halted` in `orchestration.json` stops all orchestration at once: the dispatcher starts no
//! new work and stops running workers (lease and in-progress label released, worktree kept),
//! merges and automations wait, and the classifier writes nothing; reading and showing go on.
//! The repos keep their own states, so resuming brings back exactly what ran before.
//!
//! The stop keeps its state across restarts of the app, the services and the machine (#925):
//! what ran when the app ended runs again, what was halted stays halted. A start only folds the
//! older global pause (`paused` in `control.json`, #568) into `halted` and drops the former
//! start-mode fields from the file.

use super::config::{Config, FILE_NAME};
use std::path::Path;

/// Prepares `orchestration.json` in `dir` for a start: folds the older global pause of
/// `state_dir` into `halted` and drops the former start-mode fields; `halted` itself is kept as
/// it was. A missing file (fresh install, nothing active) stays missing. Returns whether all
/// orchestration is halted.
///
/// # Errors
/// The file cannot be read, parsed or written.
pub fn apply_on_start(dir: &Path, state_dir: &Path) -> Result<bool, String> {
    if !dir.join(FILE_NAME).exists() {
        return Ok(false);
    }
    let mut changed = false;
    let config = Config::update(dir, |config| {
        changed =
            config.legacy_on_start.take().is_some() | config.legacy_start_session.take().is_some();
        changed |= fold_legacy_pause(config, state_dir);
        Ok(changed)
    })?;
    if changed {
        tracing::info!(
            event = "orchestration.start_mode",
            halted = config.halted,
            "former start mode removed; the emergency stop keeps its state"
        );
    }
    Ok(config.halted)
}

/// Moves `paused` of `control.json` (#568) into `halted`; the control file keeps its holds.
fn fold_legacy_pause(config: &mut Config, state_dir: &Path) -> bool {
    if !crate::control::ControlState::load(state_dir).paused {
        return false;
    }
    let _ = crate::control::update(state_dir, |s| s.paused = false);
    let was = config.halted;
    config.halted = true;
    !was
}

/// Whether all orchestration is halted: `halted` here or the older pause in `state_dir`.
#[must_use]
pub fn is_halted(config: &Config, state_dir: &Path) -> bool {
    config.halted || crate::control::ControlState::load(state_dir).paused
}

/// Halts (`true`) or resumes all orchestration and saves the file; the repos keep their
/// states. Resuming also clears the older pause. Returns the saved config.
///
/// # Errors
/// The file cannot be read, validated or written, or another process kept it locked
/// ([`super::config_write::BUSY`], retryable).
pub fn set_halted(dir: &Path, state_dir: &Path, halted: bool) -> Result<Config, String> {
    // Load, change and save under the lock: a parallel stop-all, resume or repo switch neither
    // gets lost nor breaks the file (#1382).
    let config = Config::update(dir, |config| {
        config.halted = halted;
        if !halted && crate::control::ControlState::load(state_dir).paused {
            crate::control::update(state_dir, |s| s.paused = false).map_err(|e| e.to_string())?;
        }
        Ok(true)
    })?;
    tracing::info!(
        event = "orchestration.halt",
        halted,
        "emergency stop switched"
    );
    Ok(config)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::orchestration::config::RepoState;

    fn with_active() -> Config {
        let mut config = Config::default();
        config.set_state("acc", "o/a", RepoState::Active);
        config.set_state("acc", "o/b", RepoState::Paused);
        config
    }

    #[test]
    fn a_start_keeps_the_emergency_stop_as_it_was() {
        let dir = tempfile::tempdir().unwrap();
        let state = tempfile::tempdir().unwrap();
        // Running when the app ended: running after the start (#925).
        with_active().save(dir.path()).unwrap();
        assert!(!apply_on_start(dir.path(), state.path()).unwrap());
        assert!(!Config::load(dir.path()).unwrap().halted);
        // Halted when the app ended: still halted.
        set_halted(dir.path(), state.path(), true).unwrap();
        assert!(apply_on_start(dir.path(), state.path()).unwrap());
        assert!(Config::load(dir.path()).unwrap().halted);
    }

    #[test]
    fn a_file_with_the_former_start_mode_loads_and_drops_it() {
        let dir = tempfile::tempdir().unwrap();
        let state = tempfile::tempdir().unwrap();
        let old = r#"{"repos":[{"account_id":"acc","full_name":"o/a","state":"active"}],"on_start":"resume","start_session":"boot-1"}"#;
        std::fs::write(dir.path().join(FILE_NAME), old).unwrap();
        assert!(!apply_on_start(dir.path(), state.path()).unwrap());
        let text = std::fs::read_to_string(dir.path().join(FILE_NAME)).unwrap();
        assert!(
            !text.contains("on_start") && !text.contains("start_session"),
            "{text}"
        );
        assert_eq!(
            Config::load(dir.path()).unwrap().states("acc")["o/a"],
            RepoState::Active
        );
    }

    #[test]
    fn a_fresh_install_writes_no_file() {
        let dir = tempfile::tempdir().unwrap();
        let state = tempfile::tempdir().unwrap();
        assert!(!apply_on_start(dir.path(), state.path()).unwrap());
        assert!(!dir.path().join(FILE_NAME).exists());
    }

    #[test]
    fn resume_restores_the_repo_states_and_clears_the_older_pause() {
        let dir = tempfile::tempdir().unwrap();
        let state = tempfile::tempdir().unwrap();
        with_active().save(dir.path()).unwrap();
        crate::control::update(state.path(), |s| s.paused = true).unwrap();
        let before = Config::load(dir.path()).unwrap().states("acc");
        assert!(apply_on_start(dir.path(), state.path()).unwrap());
        assert!(!crate::control::ControlState::load(state.path()).paused);
        let halted = set_halted(dir.path(), state.path(), true).unwrap();
        assert!(is_halted(&halted, state.path()));
        assert_eq!(halted.states("acc"), before);
        let resumed = set_halted(dir.path(), state.path(), false).unwrap();
        assert!(!is_halted(&resumed, state.path()));
        assert_eq!(resumed.states("acc"), before);
        assert_eq!(
            Config::load(dir.path()).unwrap().states("acc"),
            before,
            "nothing is reactivated beyond what was active"
        );
    }

    #[test]
    fn an_unset_worker_limit_is_two() {
        let config: Config = serde_json::from_str(r#"{"dispatch":{}}"#).unwrap();
        assert_eq!(config.dispatch.max_workers, 2);
        let config: Config = serde_json::from_str("{}").unwrap();
        assert_eq!(config.dispatch.max_workers, 2);
    }
}
