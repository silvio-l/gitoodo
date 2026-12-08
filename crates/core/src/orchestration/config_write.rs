//! Writing `orchestration.json` from several processes at once (#1382).
//!
//! The app, the services and the command line all change the file. Each change is
//! load-modify-save under the exclusive advisory lock on `orchestration.json.lock`
//! ([`Config::update`], [`ConfigLock`]), and every write goes through its own temp file, so
//! parallel writers neither lose each other's change nor leave a broken file. A lock another
//! process holds for longer than [`crate::store::fsutil::LOCK_WAIT`] is reported as a conflict the
//! caller may retry ([`BUSY`]).
//!
//! Each save also keeps the content it wrote as `orchestration.json.bak`, the last valid copy:
//! when the file was broken by hand or by an older version, [`Config::restore_backup`] puts that
//! copy back (`gitoodo restore-config`).

use super::config::{Config, FILE_NAME};
use crate::store::fsutil;
use std::cell::RefCell;
use std::marker::PhantomData;
use std::path::{Path, PathBuf};

/// File name of the last valid copy next to `orchestration.json`.
pub const BACKUP_NAME: &str = "orchestration.json.bak";

/// The message of a change that waited too long for another process: nothing was written, and
/// the same change can simply be tried again.
pub const BUSY: &str = "orchestration.json is being changed by another Gitoodo process; nothing was written, try again";

thread_local! {
    /// The config folders whose lock this thread holds, so a save inside [`Config::update`] (or
    /// inside the app's write guard) does not wait for its own lock.
    static HELD: RefCell<Vec<PathBuf>> = const { RefCell::new(Vec::new()) };
}

/// The exclusive lock on a config folder's `orchestration.json`, held until dropped. Taking it
/// again on the same thread while held is free. Not `Send`: the lock belongs to the thread that
/// took it.
#[must_use = "the lock is released when dropped"]
pub struct ConfigLock {
    held: Option<(PathBuf, std::fs::File)>,
    _thread: PhantomData<*const ()>,
}

impl ConfigLock {
    /// Takes the lock of `dir`, waiting up to [`fsutil::LOCK_WAIT`] for another process.
    ///
    /// # Errors
    /// [`BUSY`] when another process held it all that time; otherwise the lock file cannot be
    /// created.
    pub fn acquire(dir: &Path) -> Result<Self, String> {
        Self::acquire_within(dir, fsutil::LOCK_WAIT)
    }

    fn acquire_within(dir: &Path, wait: std::time::Duration) -> Result<Self, String> {
        let key = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
        if HELD.with(|held| held.borrow().contains(&key)) {
            return Ok(Self {
                held: None,
                _thread: PhantomData,
            });
        }
        let file = fsutil::lock_sidecar(&dir.join(FILE_NAME), wait).map_err(|e| {
            if e.kind() == std::io::ErrorKind::WouldBlock {
                BUSY.to_owned()
            } else {
                "cannot lock orchestration.json".to_owned()
            }
        })?;
        HELD.with(|held| held.borrow_mut().push(key.clone()));
        Ok(Self {
            held: Some((key, file)),
            _thread: PhantomData,
        })
    }
}

impl Drop for ConfigLock {
    fn drop(&mut self) {
        if let Some((key, file)) = self.held.take() {
            HELD.with(|held| {
                let mut held = held.borrow_mut();
                if let Some(at) = held.iter().rposition(|k| *k == key) {
                    held.remove(at);
                }
            });
            // Closing the handle releases the lock.
            drop(file);
        }
    }
}

impl Config {
    /// Loads the config of `dir`, lets `change` edit it and saves it, all under the lock, so no
    /// other process's change gets in between. `change` answers whether it changed anything;
    /// without a change nothing is written. Returns the config as it is now.
    ///
    /// # Errors
    /// [`BUSY`] (retryable), the file cannot be read, parsed, validated or written, or `change`
    /// failed; nothing is written then.
    pub fn update(
        dir: &Path,
        change: impl FnOnce(&mut Self) -> Result<bool, String>,
    ) -> Result<Self, String> {
        let _lock = ConfigLock::acquire(dir)?;
        let mut config = Self::load(dir)?;
        if change(&mut config)? {
            config.save(dir)?;
        }
        Ok(config)
    }

    /// Writes the validated `bytes` of a save and keeps them as the last valid copy.
    pub(super) fn write_locked(dir: &Path, bytes: &[u8]) -> Result<(), String> {
        let _lock = ConfigLock::acquire(dir)?;
        fsutil::write_atomic(&dir.join(FILE_NAME), bytes)
            .map_err(|_| "cannot write orchestration.json".to_owned())?;
        if let Err(err) = fsutil::write_atomic(&dir.join(BACKUP_NAME), bytes) {
            tracing::warn!(event = "orchestration.backup_failed", error = %err, "last valid copy not kept");
        }
        Ok(())
    }

    /// Whether `dir` has a last valid copy that [`Self::restore_backup`] can put back.
    #[must_use]
    pub fn has_backup(dir: &Path) -> bool {
        Self::read_backup(dir).is_ok()
    }

    fn read_backup(dir: &Path) -> Result<Vec<u8>, String> {
        let bytes = std::fs::read(dir.join(BACKUP_NAME))
            .map_err(|_| "no last valid copy of orchestration.json".to_owned())?;
        let config: Self = serde_json::from_slice(&bytes)
            .map_err(|_| "the last valid copy of orchestration.json cannot be read".to_owned())?;
        config.validate()?;
        Ok(bytes)
    }

    /// Replaces `orchestration.json` with the last valid copy a save kept; the broken file is
    /// kept as `orchestration.json.corrupt`. Returns the restored config.
    ///
    /// # Errors
    /// No usable copy, [`BUSY`], or the file cannot be written.
    pub fn restore_backup(dir: &Path) -> Result<Self, String> {
        let _lock = ConfigLock::acquire(dir)?;
        let bytes = Self::read_backup(dir)?;
        let path = dir.join(FILE_NAME);
        if let Ok(broken) = std::fs::read(&path)
            && broken != bytes
        {
            let _ = fsutil::write_atomic(&dir.join("orchestration.json.corrupt"), &broken);
        }
        fsutil::write_atomic(&path, &bytes)
            .map_err(|_| "cannot write orchestration.json".to_owned())?;
        tracing::info!(
            event = "orchestration.restored",
            "orchestration.json restored from the last valid copy"
        );
        Self::load(dir)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::orchestration::config::RepoState;
    use std::time::Duration;

    #[test]
    fn a_save_inside_an_update_does_not_wait_for_its_own_lock() {
        let dir = tempfile::tempdir().unwrap();
        let config = Config::update(dir.path(), |c| {
            c.set_state("acc", "o/a", RepoState::Active);
            Ok(true)
        })
        .unwrap();
        assert_eq!(config.states("acc")["o/a"], RepoState::Active);
        assert_eq!(
            Config::load(dir.path()).unwrap().states("acc")["o/a"],
            RepoState::Active
        );
    }

    #[test]
    fn another_holder_makes_a_change_report_a_retryable_conflict() {
        let dir = tempfile::tempdir().unwrap();
        Config::default().save(dir.path()).unwrap();
        let held = fsutil::lock_sidecar(&dir.path().join(FILE_NAME), fsutil::LOCK_WAIT).unwrap();
        let path = dir.path().to_path_buf();
        let busy = std::thread::spawn(move || {
            ConfigLock::acquire_within(&path, Duration::from_millis(30)).err()
        })
        .join()
        .unwrap();
        assert_eq!(busy.as_deref(), Some(BUSY));
        drop(held);
        assert!(ConfigLock::acquire(dir.path()).is_ok());
    }

    #[test]
    fn parallel_updates_keep_every_change_and_a_valid_file() {
        let dir = tempfile::tempdir().unwrap();
        Config::default().save(dir.path()).unwrap();
        let workers: Vec<_> = (0..25)
            .map(|n| {
                let dir = dir.path().to_path_buf();
                std::thread::spawn(move || {
                    Config::update(&dir, |c| {
                        c.set_state("acc", &format!("o/r{n}"), RepoState::Active);
                        c.halted = n % 2 == 0;
                        Ok(true)
                    })
                    .unwrap();
                })
            })
            .collect();
        for worker in workers {
            worker.join().unwrap();
        }
        let config = Config::load(dir.path()).unwrap();
        assert_eq!(config.states("acc").len(), 25, "no change lost");
    }

    #[test]
    fn a_broken_file_comes_back_from_the_last_valid_copy() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!Config::has_backup(dir.path()));
        let mut config = Config::default();
        config.set_state("acc", "o/a", RepoState::Paused);
        config.save(dir.path()).unwrap();
        std::fs::write(
            dir.path().join(FILE_NAME),
            "{\"repos\":[]}  \"halted\": true\n}",
        )
        .unwrap();
        assert!(Config::load(dir.path()).is_err());
        assert!(Config::has_backup(dir.path()));
        let restored = Config::restore_backup(dir.path()).unwrap();
        assert_eq!(restored.states("acc")["o/a"], RepoState::Paused);
        assert!(Config::load(dir.path()).is_ok());
        assert!(
            std::fs::read_to_string(dir.path().join("orchestration.json.corrupt"))
                .unwrap()
                .contains("halted")
        );
    }

    #[test]
    fn without_a_copy_restore_changes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(FILE_NAME), "garbage").unwrap();
        assert!(Config::restore_backup(dir.path()).is_err());
        assert_eq!(
            std::fs::read_to_string(dir.path().join(FILE_NAME)).unwrap(),
            "garbage"
        );
    }
}
