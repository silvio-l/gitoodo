//! One temp root for Gitoodo's scratch files (#771): `<system temp>/gitoodo`. Scratch folders
//! (satellite bundle repos, downloads, session launchers) are made below it and removed when
//! dropped; a crashed process leaves them behind, so every service start sweeps entries older
//! than [`MAX_AGE_SECS`], plus the names older versions used directly in the system temp folder.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// Leftovers older than this are removed at start.
pub const MAX_AGE_SECS: u64 = 24 * 3600;

/// Names of older versions directly in the system temp folder.
const LEGACY: [&str; 2] = ["gitoodo-deliver-", "gitoodo-sessions"];
/// Folder below the root that many runs share (the app's session launch scripts).
pub const SHARED_DIR: &str = "sessions";

/// `<system temp>/gitoodo`.
#[must_use]
pub fn root() -> PathBuf {
    std::env::temp_dir().join("gitoodo")
}

/// Creates the root (owner-only on Unix).
///
/// # Errors
/// The folder cannot be made.
pub fn ensure_root() -> std::io::Result<PathBuf> {
    let root = root();
    std::fs::create_dir_all(&root)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let _ = std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700));
    }
    Ok(root)
}

/// A scratch folder made by [`scratch`].
pub type Scratch = tempfile::TempDir;

/// A scratch folder `<root>/<kind>-…`, removed with everything in it when dropped.
///
/// # Errors
/// The folder cannot be made.
pub fn scratch(kind: &str) -> std::io::Result<Scratch> {
    let root = ensure_root()?;
    tempfile::Builder::new()
        .prefix(&format!("{kind}-"))
        .tempdir_in(root)
}

/// A path for a scratch file `<root>/<kind>-<unique>.<ext>` (the caller removes it).
///
/// # Errors
/// The root cannot be made.
pub fn file_path(kind: &str, ext: &str) -> std::io::Result<PathBuf> {
    let root = ensure_root()?;
    let nanos = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    Ok(root.join(format!("{kind}-{}-{nanos}.{ext}", std::process::id())))
}

fn old(path: &Path, now: SystemTime, max_age: Duration) -> bool {
    std::fs::symlink_metadata(path)
        .and_then(|m| m.modified())
        .is_ok_and(|t| now.duration_since(t).is_ok_and(|age| age >= max_age))
}

fn remove(path: &Path) -> bool {
    let meta = std::fs::symlink_metadata(path);
    let done = if meta.is_ok_and(|m| m.is_dir()) {
        std::fs::remove_dir_all(path)
    } else {
        std::fs::remove_file(path)
    };
    done.is_ok()
}

/// Removes entries of `root` and legacy entries of `system_temp` older than `max_age`; returns
/// what was removed.
#[must_use]
pub fn sweep_in(
    root: &Path,
    system_temp: &Path,
    now: SystemTime,
    max_age: Duration,
) -> Vec<PathBuf> {
    let mut removed = Vec::new();
    if let Ok(entries) = std::fs::read_dir(root) {
        for entry in entries.flatten() {
            let path = entry.path();
            if entry.file_name() == crate::autoclean::run_tmp::DIR {
                // The workers' own temp folders go with their runs (and the cleanup's orphan
                // pass), never by the age of the parent.
                continue;
            }
            if old(&path, now, max_age) && remove(&path) {
                removed.push(path);
            } else if entry.file_name() == SHARED_DIR {
                // Shared by many runs, so it stays young: its entries age on their own.
                for inner in std::fs::read_dir(&path).into_iter().flatten().flatten() {
                    let inner = inner.path();
                    if old(&inner, now, max_age) && remove(&inner) {
                        removed.push(inner);
                    }
                }
            }
        }
    }
    if let Ok(entries) = std::fs::read_dir(system_temp) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let legacy = LEGACY.iter().any(|p| name.starts_with(p))
                || (name.starts_with("gitoodo-") && name.ends_with(".download"));
            let path = entry.path();
            if legacy && old(&path, now, max_age) && remove(&path) {
                removed.push(path);
            }
        }
    }
    removed
}

/// [`sweep_in`] on the real folders with [`MAX_AGE_SECS`].
#[must_use]
pub fn sweep() -> Vec<PathBuf> {
    sweep_in(
        &root(),
        &std::env::temp_dir(),
        SystemTime::now(),
        Duration::from_secs(MAX_AGE_SECS),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sweep_removes_old_entries_only() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("gitoodo");
        std::fs::create_dir_all(root.join("deliver-a")).unwrap();
        std::fs::write(root.join("deliver-a/x"), "x").unwrap();
        std::fs::write(tmp.path().join("gitoodo-deliver-1-2"), "x").unwrap();
        std::fs::write(tmp.path().join("someone-else"), "x").unwrap();
        let now = SystemTime::now();
        // Nothing is old yet.
        assert!(sweep_in(&root, tmp.path(), now, Duration::from_secs(3600)).is_empty());
        // An hour later everything of Gitoodo's is, the foreign file stays.
        let later = now + Duration::from_secs(7200);
        let removed = sweep_in(&root, tmp.path(), later, Duration::from_secs(3600));
        assert_eq!(removed.len(), 2);
        assert!(!root.join("deliver-a").exists());
        assert!(tmp.path().join("someone-else").exists());
    }

    #[test]
    fn old_scripts_in_the_shared_folder_go_while_it_stays() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("gitoodo");
        let shared = root.join(SHARED_DIR);
        std::fs::create_dir_all(&shared).unwrap();
        std::fs::write(shared.join("old.sh"), "x").unwrap();
        std::fs::write(shared.join("new.sh"), "x").unwrap();
        let now = SystemTime::now();
        std::fs::File::options()
            .write(true)
            .open(shared.join("old.sh"))
            .unwrap()
            .set_modified(now - Duration::from_secs(7200))
            .unwrap();
        let removed = sweep_in(&root, tmp.path(), now, Duration::from_secs(3600));
        assert_eq!(removed, vec![shared.join("old.sh")]);
        assert!(shared.join("new.sh").exists());
    }

    #[test]
    fn scratch_folders_go_when_dropped() {
        let dir = scratch("test").unwrap();
        let path = dir.path().to_path_buf();
        assert!(path.starts_with(root()));
        std::fs::write(path.join("f"), "x").unwrap();
        drop(dir);
        assert!(!path.exists());
    }
}
