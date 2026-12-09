//! A4: every worker, on the main host and on a worker machine, gets its own temp folder (`TMPDIR`, `TEMP`, `TMP`), removed together
//! with its run. What agents and their tools leave in the temp folder (clones, builds, test
//! data) then goes with the run instead of piling up in the shared temp folder. A folder whose
//! run ended without its removal (a crash) is picked up by the cleanup's orphan pass.

use sha2::{Digest as _, Sha256};
use std::path::PathBuf;

/// The folder below Gitoodo's temp root that holds the run folders; the temp sweep leaves it
/// to the orphan pass.
pub const DIR: &str = "runs";

/// `<temp root>/runs`.
#[must_use]
pub fn root() -> PathBuf {
    crate::hygiene::temp::root().join(DIR)
}

/// The folder name of a run: a short hash of its issue key (short, so socket paths below it
/// stay within the system's limit).
#[must_use]
pub fn name(key: &str) -> String {
    let digest = Sha256::digest(key.as_bytes());
    digest.iter().take(6).map(|b| format!("{b:02x}")).collect()
}

/// The run folder of `key`.
#[must_use]
pub fn path(key: &str) -> PathBuf {
    root().join(name(key))
}

/// Makes the run folder of `key` (owner-only on Unix).
///
/// # Errors
/// The folder cannot be made.
pub fn create(key: &str) -> std::io::Result<PathBuf> {
    crate::hygiene::temp::ensure_root()?;
    let dir = path(key);
    std::fs::create_dir_all(&dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
    }
    Ok(dir)
}

/// The variables that point a worker's temp files into `dir`.
#[must_use]
pub fn env(dir: &std::path::Path) -> Vec<(String, String)> {
    let mut value = dir.display().to_string();
    if !cfg!(windows) && !value.ends_with('/') {
        value.push('/');
    }
    ["TMPDIR", "TEMP", "TMP"]
        .iter()
        .map(|k| ((*k).to_owned(), value.clone()))
        .collect()
}

/// Makes the run folder of `key` on this computer and returns the temp variables of its worker;
/// empty when the folder cannot be made (the worker then uses the system's temp folder).
#[must_use]
pub fn env_for(key: &str) -> Vec<(String, String)> {
    match create(key) {
        Ok(dir) => env(&dir),
        Err(e) => {
            tracing::warn!(event = "autoclean.run_temp_failed", item = "A4", error = %e, "worker uses the system temp folder");
            Vec::new()
        }
    }
}

/// Removes the run folder of `key` with everything in it (links are removed, never followed).
/// Returns whether something was removed.
pub fn remove(key: &str) -> bool {
    let dir = path(key);
    let is_dir = std::fs::symlink_metadata(&dir).is_ok_and(|m| m.is_dir());
    if is_dir {
        // Never under a process that still works in it (#2995).
        super::run_end::end_users(&dir, &name(key));
    }
    let gone = is_dir && std::fs::remove_dir_all(&dir).is_ok();
    if gone {
        tracing::info!(
            event = "autoclean.run_temp_removed",
            item = "A4",
            "run temp folder removed"
        );
    }
    gone
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn run_folders_are_short_stable_and_distinct() {
        assert_eq!(name("a/b#1"), name("a/b#1"));
        assert_ne!(name("a/b#1"), name("a/b#2"));
        assert_eq!(name("a/b#1").len(), 12);
        let env = env(std::path::Path::new("/t/runs/x"));
        assert_eq!(env.len(), 3);
        assert!(env.iter().all(|(_, v)| v.contains("runs")));
    }
}
