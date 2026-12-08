//! Atomic writes, versioned loading and corrupt-file recovery shared by the stores.

use super::StoreError;
use crate::links::{is_link, resolve_link};
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::ffi::OsString;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// One migration step from schema version `i` to `i + 1`.
pub(super) type MigrationStep = fn(Value) -> Value;

fn sibling(path: &Path, suffix: &str) -> PathBuf {
    let mut name: OsString = path.file_name().map(OsString::from).unwrap_or_default();
    name.push(suffix);
    path.with_file_name(name)
}

/// Writes `bytes` to a temp file next to the file `path` resolves to, flushes it and renames it
/// over that file. If `path` is a link, the link stays and its target is updated.
///
/// Every write has its own temp file (`.<name>.<random>.tmp`), so two processes writing the same
/// file at once never share or truncate each other's temp file (#1382): the last rename wins and
/// the file always holds one writer's complete content. A failed write removes its temp file.
pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), StoreError> {
    let path = resolve_link(path)?;
    let path = path.as_path();
    let parent = match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    };
    fs::create_dir_all(parent)?;
    let mut prefix = OsString::from(".");
    prefix.push(path.file_name().unwrap_or_default());
    prefix.push(".");
    let mut builder = tempfile::Builder::new();
    builder.prefix(&prefix).suffix(".tmp");
    // The same mode a plain create gives (0666 less the umask), as before the unique names.
    #[cfg(unix)]
    builder.permissions(std::os::unix::fs::PermissionsExt::from_mode(0o666));
    let mut file = builder.tempfile_in(parent)?;
    file.write_all(bytes)?;
    file.as_file().sync_all()?;
    file.persist(path).map_err(|e| e.error)?;
    Ok(())
}

/// How long [`lock_sidecar`] waits for another process before it reports the file as busy.
pub(crate) const LOCK_WAIT: Duration = Duration::from_secs(10);

/// Takes the exclusive advisory lock (`flock` / `LockFileEx`) on the sidecar `<name>.lock` next
/// to `path`, waiting up to `wait` for another holder. The lock is held until the returned file
/// is dropped. After `wait` the error has the kind [`std::io::ErrorKind::WouldBlock`]: another
/// process is still changing the file, and the caller may try again.
///
/// # Errors
/// The folder or the lock file cannot be created, or the lock stayed taken for `wait`.
pub(crate) fn lock_sidecar(path: &Path, wait: Duration) -> std::io::Result<fs::File> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent)?;
    }
    let file = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(sibling(path, ".lock"))?;
    let until = Instant::now() + wait;
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(file),
            Err(fs::TryLockError::WouldBlock) if Instant::now() < until => {
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(fs::TryLockError::WouldBlock) => {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::WouldBlock,
                    "another process is changing the file",
                ));
            }
            Err(fs::TryLockError::Error(err)) => return Err(err),
        }
    }
}

/// Runs the steps from the version stored in `value` (missing = 0) up to `steps.len()`.
pub(super) fn migrate_chain(
    mut value: Value,
    steps: &[MigrationStep],
) -> Result<Value, StoreError> {
    let supported = steps.len() as u64;
    let found = value
        .get("schema_version")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    if found > supported {
        return Err(StoreError::UnsupportedVersion { found, supported });
    }
    for (index, step) in steps
        .iter()
        .enumerate()
        .skip(usize::try_from(found).unwrap_or(0))
    {
        value = step(value);
        if let Some(object) = value.as_object_mut() {
            object.insert("schema_version".into(), Value::from(index as u64 + 1));
        }
    }
    Ok(value)
}

/// Loads a versioned JSON file. Missing file: defaults. Unreadable or corrupt content: the file
/// is moved to `<name>.corrupt` (a link stays; its target's content is copied there) and defaults are returned (second tuple member = `true`).
pub(super) fn load_versioned<T: DeserializeOwned + Default>(
    path: &Path,
    steps: &[MigrationStep],
) -> Result<(T, bool), StoreError> {
    let resolved = resolve_link(path)?;
    let bytes = match fs::read(&resolved) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok((T::default(), false)),
        Err(err) => return Err(err.into()),
    };
    let Ok(raw) = serde_json::from_slice::<Value>(&bytes) else {
        return recover(path);
    };
    let migrated = migrate_chain(raw, steps)?;
    match serde_json::from_value::<T>(migrated) {
        Ok(parsed) => Ok((parsed, false)),
        Err(_) => recover(path),
    }
}

fn recover<T: Default>(path: &Path) -> Result<(T, bool), StoreError> {
    if is_link(path) {
        // Keep the link in place: back up the target's content next to the link instead.
        fs::copy(path, sibling(path, ".corrupt"))?;
    } else {
        fs::rename(path, sibling(path, ".corrupt"))?;
    }
    Ok((T::default(), true))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::links::is_link;
    use std::os::unix::fs::symlink;

    type Loaded = std::collections::BTreeMap<String, String>;

    #[test]
    fn save_through_file_link_keeps_the_link() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("real.json");
        fs::write(&target, "{}").unwrap();
        symlink("real.json", dir.path().join("s.json")).unwrap(); // relative
        write_atomic(&dir.path().join("s.json"), b"{\"a\":\"b\"}").unwrap();
        assert!(is_link(&dir.path().join("s.json")));
        assert_eq!(fs::read(&target).unwrap(), b"{\"a\":\"b\"}");
        let (loaded, recovered): (Loaded, bool) =
            load_versioned(&dir.path().join("s.json"), &[]).unwrap();
        assert!(!recovered);
        assert_eq!(loaded["a"], "b");
    }

    #[test]
    fn linked_folder_works_for_save_and_load() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("real")).unwrap();
        symlink(dir.path().join("real"), dir.path().join("data")).unwrap(); // absolute
        write_atomic(&dir.path().join("data/s.json"), b"{\"k\":\"v\"}").unwrap();
        assert!(dir.path().join("real/s.json").exists());
        let (loaded, _): (Loaded, bool) =
            load_versioned(&dir.path().join("data/s.json"), &[]).unwrap();
        assert_eq!(loaded["k"], "v");
    }

    #[test]
    fn corrupt_target_is_backed_up_and_link_stays() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("real.json"), "garbage").unwrap();
        symlink("real.json", dir.path().join("s.json")).unwrap();
        let (loaded, recovered): (Loaded, bool) =
            load_versioned(&dir.path().join("s.json"), &[]).unwrap();
        assert!(recovered && loaded.is_empty());
        assert!(is_link(&dir.path().join("s.json")));
        assert_eq!(
            fs::read_to_string(dir.path().join("s.json.corrupt")).unwrap(),
            "garbage"
        );
    }

    #[test]
    fn parallel_writers_leave_one_complete_file_and_no_temp_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s.json");
        let writers: Vec<_> = (0..16)
            .map(|n| {
                let path = path.clone();
                std::thread::spawn(move || {
                    let body = format!("{{\"n\":\"{}\"}}", "x".repeat(4096 + n));
                    for _ in 0..20 {
                        write_atomic(&path, body.as_bytes()).unwrap();
                    }
                })
            })
            .collect();
        for writer in writers {
            writer.join().unwrap();
        }
        let (loaded, recovered): (Loaded, bool) = load_versioned(&path, &[]).unwrap();
        assert!(!recovered && loaded["n"].starts_with("xxxx"));
        let names: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .flatten()
            .map(|e| e.file_name())
            .collect();
        assert_eq!(names, vec![OsString::from("s.json")]);
    }

    #[test]
    fn a_taken_sidecar_lock_reports_busy_after_the_wait() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s.json");
        let held = lock_sidecar(&path, LOCK_WAIT).unwrap();
        let busy = lock_sidecar(&path, Duration::from_millis(30)).unwrap_err();
        assert_eq!(busy.kind(), std::io::ErrorKind::WouldBlock);
        drop(held);
        assert!(lock_sidecar(&path, Duration::from_millis(30)).is_ok());
    }

    #[test]
    fn dangling_and_looping_links_are_refused_without_writing() {
        let dir = tempfile::tempdir().unwrap();
        symlink("missing.json", dir.path().join("d.json")).unwrap();
        assert!(write_atomic(&dir.path().join("d.json"), b"{}").is_err());
        assert!(load_versioned::<Loaded>(&dir.path().join("d.json"), &[]).is_err());
        assert!(!dir.path().join("missing.json").exists());
        symlink("b.json", dir.path().join("a.json")).unwrap();
        symlink("a.json", dir.path().join("b.json")).unwrap();
        assert!(write_atomic(&dir.path().join("a.json"), b"{}").is_err());
        assert!(load_versioned::<Loaded>(&dir.path().join("a.json"), &[]).is_err());
        assert!(is_link(&dir.path().join("a.json")));
    }
}
