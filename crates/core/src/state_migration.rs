//! One-time move of the macOS state folder out of `~/Library/Caches` (#2572).
//!
//! Users, cleaning tools and macOS itself empty `~/Library/Caches` at any time; the state folder
//! lay there and took running sessions, leases and remote runs with it. The app and the command
//! line move it at start ([`migrate_here`]): a rename into
//! [`crate::paths::state_dir_for`], or entry by entry where the new folder exists already (an
//! entry it has wins, nothing is overwritten). The old path then becomes a symbolic link to the
//! new folder for processes of the previous version. Records that name a host's socket below the
//! old path are pointed at the new folder (`repoint_records`): the link lies in the caches
//! itself, and a session must not depend on it. Once the link is there a further run finds
//! nothing to move. Linux, Windows and a folder named by `GITOODO_STATE_DIR`
//! never move.

use std::path::{Path, PathBuf};

use crate::identity_migration::{MoveReport, move_folder};
use crate::paths::{self, Platform};

/// What [`migrate`] did, for the log.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct StateMove {
    /// The former folder, when it held anything to move.
    pub from: Option<PathBuf>,
    pub to: PathBuf,
    pub report: MoveReport,
    /// The former path now leads to the new folder.
    pub linked: bool,
    /// Records whose socket path pointed below the former folder and now names the new one.
    pub rewritten: usize,
}

/// Moves the former state folder `from` to `to` and leaves a link to `to` at `from` once `from`
/// is empty. Nothing happens when `from` is missing or already a link.
#[must_use]
pub fn migrate(from: &Path, to: &Path) -> StateMove {
    let mut out = StateMove {
        from: None,
        to: to.to_path_buf(),
        ..StateMove::default()
    };
    let Ok(meta) = std::fs::symlink_metadata(from) else {
        return out;
    };
    if meta.is_dir() {
        out.from = Some(from.to_path_buf());
        out.report = move_folder(from, to);
        // Entries the new folder had as well keep the old one; the link waits for the next run.
        if std::fs::symlink_metadata(from).is_err() {
            out.linked = link(to, from);
        }
    }
    // Also behind the link: a process of the previous version may have written a record since.
    out.rewritten = repoint_records(from, to);
    if out.rewritten > 0 && out.from.is_none() {
        out.from = Some(from.to_path_buf());
    }
    out
}

/// The folders of `state` whose records name a host's socket by its full path: the own
/// sessions, their mirror copies and the dispatcher's runs.
fn record_dirs(state: &Path) -> [PathBuf; 3] {
    let sessions = crate::own_session::dir(state);
    [
        crate::own_session::mirror_dir(&sessions),
        sessions,
        crate::orchestration::dispatch::handover::runs_dir(state),
    ]
}

/// Points every record in `to` whose `socket` lies below `from` at the same socket in `to`, so a
/// session started before the move stays reachable when the caches, and the link in them, are
/// emptied again. Only that field changes; fields of a newer version stay. Returns how many
/// records changed.
fn repoint_records(from: &Path, to: &Path) -> usize {
    let mut changed = 0;
    for dir in record_dirs(to) {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().is_some_and(|e| e == "json") && repoint(&path, from, to) {
                changed += 1;
            }
        }
    }
    changed
}

fn repoint(record: &Path, from: &Path, to: &Path) -> bool {
    let Ok(text) = std::fs::read_to_string(record) else {
        return false;
    };
    let Ok(mut value) = serde_json::from_str::<serde_json::Value>(&text) else {
        return false;
    };
    let Some(field) = value.get_mut("socket") else {
        return false;
    };
    let Some(rest) = field
        .as_str()
        .and_then(|s| Path::new(s).strip_prefix(from).ok())
    else {
        return false;
    };
    let Some(socket) = reachable(&to.join(rest)) else {
        return false;
    };
    let Some(socket) = socket.to_str() else {
        return false;
    };
    *field = serde_json::Value::String(socket.to_owned());
    serde_json::to_vec_pretty(&value)
        .ok()
        .is_some_and(|bytes| crate::store::fsutil::write_atomic(record, &bytes).is_ok())
}

/// A path to the socket `moved` that a client can connect to: `moved` itself, or, where it is
/// too long for a socket address (an account name over 14 characters), a link to it in the short
/// socket folder the host would use there now. `None` when neither works.
#[cfg(unix)]
fn reachable(moved: &Path) -> Option<PathBuf> {
    use crate::orchestration::dispatch::handover;
    let dir = moved.parent()?;
    let id = moved.file_stem()?.to_str()?;
    let short = handover::host_socket(dir, id);
    if short == moved {
        return Some(short);
    }
    // The host listens at `moved`; connecting through a link resolves it however long it is.
    // Only a link of an earlier run is replaced, never a socket.
    if let Ok(meta) = std::fs::symlink_metadata(&short) {
        if !meta.is_symlink() {
            return None;
        }
        std::fs::remove_file(&short).ok()?;
    }
    std::os::unix::fs::symlink(moved, &short).ok()?;
    Some(short)
}

#[cfg(not(unix))]
fn reachable(_moved: &Path) -> Option<PathBuf> {
    None
}

#[cfg(unix)]
fn link(target: &Path, at: &Path) -> bool {
    std::os::unix::fs::symlink(target, at).is_ok()
}

#[cfg(not(unix))]
fn link(_target: &Path, _at: &Path) -> bool {
    false
}

/// [`migrate`] for `platform` under `env`; `None` where the folder never moved.
#[must_use]
pub fn migrate_for(platform: Platform, env: &dyn Fn(&str) -> Option<String>) -> Option<StateMove> {
    let from = paths::legacy_state_dir_for(platform, env)?;
    let to = paths::state_dir_for(platform, env).ok()?;
    Some(migrate(&from, &to))
}

/// [`migrate_for`] on this platform with the process environment (the test profile applied); the
/// notes for the log, empty when there was nothing to move. The app and every command line process
/// (the services and session hosts among them) call it at start, before anything reads the state
/// folder; no library function does, so a test run never moves the folder of its machine.
#[must_use]
pub fn migrate_here() -> Vec<String> {
    migrate_for(Platform::current(), &paths::process_env)
        .map(|done| done.notes())
        .unwrap_or_default()
}

impl StateMove {
    /// One line per thing worth logging: the move, entries left behind, entries that failed.
    #[must_use]
    pub fn notes(&self) -> Vec<String> {
        let Some(from) = &self.from else {
            return Vec::new();
        };
        let mut notes = Vec::new();
        if self.report.moved > 0 || self.linked {
            notes.push(format!(
                "moved the state folder {} to {}{}",
                from.display(),
                self.to.display(),
                if self.linked {
                    " and linked the old path"
                } else {
                    ""
                }
            ));
        }
        if self.rewritten > 0 {
            notes.push(format!(
                "pointed {} session records at their sockets in {}",
                self.rewritten,
                self.to.display()
            ));
        }
        if !self.report.kept.is_empty() {
            notes.push(format!(
                "warning: kept {} entries in {} that {} has as well",
                self.report.kept.len(),
                from.display(),
                self.to.display()
            ));
        }
        for (path, error) in &self.report.failed {
            notes.push(format!(
                "warning: could not move {}: {error}; tried again at the next start",
                path.display()
            ));
        }
        notes
    }
}

#[cfg(test)]
#[cfg(unix)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn env(pairs: &[(&str, String)]) -> impl Fn(&str) -> Option<String> + use<> {
        let map: HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), v.clone()))
            .collect();
        move |key| map.get(key).cloned()
    }

    fn write(path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn read(path: &Path) -> String {
        std::fs::read_to_string(path).unwrap()
    }

    /// An installation from before #2572: the state moves out of the caches, the old path leads
    /// to it, and a second run changes nothing.
    #[test]
    fn moves_the_caches_folder_once_and_links_the_old_path() {
        let home = tempfile::tempdir().unwrap();
        let e = env(&[("HOME", home.path().display().to_string())]);
        let old = home.path().join("Library/Caches").join(paths::IDENTIFIER);
        write(&old.join("leases.json"), "leases");
        write(&old.join("own-sessions/w-000000000001.json"), "record");
        let config = home
            .path()
            .join("Library/Application Support")
            .join(paths::IDENTIFIER);
        write(&config.join("settings.json"), "settings");

        let done = migrate_for(Platform::MacOs, &e).unwrap();
        let new = paths::state_dir_for(Platform::MacOs, &e).unwrap();
        assert_eq!(done.from.as_deref(), Some(old.as_path()));
        assert_eq!(done.report.moved, 1);
        assert!(done.linked);
        assert_eq!(read(&new.join("leases.json")), "leases");
        assert_eq!(
            read(&new.join("own-sessions/w-000000000001.json")),
            "record"
        );
        assert_eq!(read(&config.join("settings.json")), "settings");
        assert!(std::fs::symlink_metadata(&old).unwrap().is_symlink());
        // A record naming its socket by the old path still reaches it.
        assert_eq!(
            read(&old.join("own-sessions/w-000000000001.json")),
            "record"
        );

        assert_eq!(done.notes().len(), 1, "{:?}", done.notes());

        let again = migrate_for(Platform::MacOs, &e).unwrap();
        assert!(again.notes().is_empty());
        assert_eq!(again.from, None);
        assert_eq!(again.report, MoveReport::default());
        assert!(std::fs::symlink_metadata(&old).unwrap().is_symlink());
        assert_eq!(read(&new.join("leases.json")), "leases");
    }

    /// A new folder made before the move (a service of the new version started first) keeps what
    /// it has; the rest joins it, and the old path becomes a link once it is empty.
    #[test]
    fn merges_into_an_existing_folder_and_the_new_entry_wins() {
        let home = tempfile::tempdir().unwrap();
        let e = env(&[("HOME", home.path().display().to_string())]);
        let old = home.path().join("Library/Caches").join(paths::IDENTIFIER);
        let new = paths::state_dir_for(Platform::MacOs, &e).unwrap();
        write(&old.join("leases.json"), "old leases");
        write(&old.join("own-sessions/a.json"), "a");
        write(&new.join("leases.json"), "new leases");
        write(&new.join("own-sessions/b.json"), "b");

        let done = migrate_for(Platform::MacOs, &e).unwrap();
        assert_eq!(done.report.kept, vec![old.join("leases.json")]);
        assert!(!done.linked, "the old folder still holds the kept entry");
        assert_eq!(read(&new.join("leases.json")), "new leases");
        assert_eq!(read(&new.join("own-sessions/a.json")), "a");
        assert_eq!(read(&new.join("own-sessions/b.json")), "b");

        // Once the kept entry is gone, the next run links the old path.
        std::fs::remove_file(old.join("leases.json")).unwrap();
        let later = migrate_for(Platform::MacOs, &e).unwrap();
        assert!(later.linked);
        assert!(std::fs::symlink_metadata(&old).unwrap().is_symlink());
    }

    /// Records written before the move name their socket below the caches: the move points them
    /// at the new folder, so they no longer depend on the link a further clean-up removes.
    #[test]
    fn records_name_the_socket_in_the_new_folder() {
        let home = tempfile::Builder::new()
            .prefix("sr")
            .tempdir_in("/tmp")
            .unwrap();
        let old = home.path().join("c");
        let new = home.path().join("s");
        let record = |dir: &str, id: &str| {
            serde_json::json!({
                "version": 1,
                "id": id,
                "socket": old.join(dir).join(format!("{id}.sock")),
                "future": "kept",
            })
            .to_string()
        };
        write(
            &old.join("own-sessions/w-000000000001.json"),
            &record("own-sessions", "w-000000000001"),
        );
        write(
            &old.join("own-sessions.mirror/w-000000000001.json"),
            &record("own-sessions", "w-000000000001"),
        );
        write(
            &old.join("runs/w-000000000002.json"),
            &record("runs", "w-000000000002"),
        );
        let elsewhere = r#"{"socket":"/elsewhere/w-000000000003.sock"}"#;
        write(&old.join("runs/w-000000000003.json"), elsewhere);
        write(&old.join("runs/broken.json"), "{");
        let listener = std::os::unix::net::UnixListener::bind({
            std::fs::create_dir_all(old.join("own-sessions")).unwrap();
            old.join("own-sessions/w-000000000001.sock")
        })
        .unwrap();

        let done = migrate(&old, &new);
        assert!(done.linked);
        assert_eq!(done.rewritten, 3);
        let socket = |file: &str| -> PathBuf {
            let value: serde_json::Value = serde_json::from_str(&read(&new.join(file))).unwrap();
            assert_eq!(value["future"], "kept", "{file}");
            PathBuf::from(value["socket"].as_str().unwrap())
        };
        let session = socket("own-sessions/w-000000000001.json");
        assert_eq!(session, new.join("own-sessions/w-000000000001.sock"));
        assert_eq!(
            socket("own-sessions.mirror/w-000000000001.json"),
            new.join("own-sessions/w-000000000001.sock")
        );
        assert_eq!(
            socket("runs/w-000000000002.json"),
            new.join("runs/w-000000000002.sock")
        );
        assert_eq!(read(&new.join("runs/w-000000000003.json")), elsewhere);
        assert_eq!(read(&new.join("runs/broken.json")), "{");

        // The caches are emptied again: the session stays reachable by its record.
        std::fs::remove_file(&old).unwrap();
        drop(std::os::unix::net::UnixStream::connect(&session).unwrap());
        assert_eq!(listener.incoming().take(1).filter(Result::is_ok).count(), 1);
        assert_eq!(migrate(&old, &new).rewritten, 0);
    }

    /// A session host listening when the folder moves stays reachable under both paths.
    #[test]
    fn a_listening_socket_stays_reachable() {
        // Short paths: a socket path has at most 104 bytes.
        let home = tempfile::Builder::new()
            .prefix("sm")
            .tempdir_in("/tmp")
            .unwrap();
        let old = home.path().join("c");
        let new = home.path().join("s");
        std::fs::create_dir_all(old.join("o")).unwrap();
        let listener = std::os::unix::net::UnixListener::bind(old.join("o/w.sock")).unwrap();

        let done = migrate(&old, &new);
        assert!(done.linked);
        drop(std::os::unix::net::UnixStream::connect(new.join("o/w.sock")).unwrap());
        drop(std::os::unix::net::UnixStream::connect(old.join("o/w.sock")).unwrap());
        assert_eq!(listener.incoming().take(2).filter(Result::is_ok).count(), 2);
    }

    /// Linux, Windows and an overridden folder have nothing to move.
    #[test]
    fn other_platforms_and_the_override_never_move() {
        let home = tempfile::tempdir().unwrap();
        let old = home.path().join("Library/Caches").join(paths::IDENTIFIER);
        write(&old.join("leases.json"), "leases");
        let plain = env(&[("HOME", home.path().display().to_string())]);
        assert_eq!(migrate_for(Platform::Linux, &plain), None);
        assert_eq!(migrate_for(Platform::Windows, &plain), None);
        let state = home.path().join("own");
        let overridden = env(&[
            ("HOME", home.path().display().to_string()),
            (paths::STATE_DIR_ENV, state.display().to_string()),
        ]);
        assert_eq!(migrate_for(Platform::MacOs, &overridden), None);
        assert_eq!(read(&old.join("leases.json")), "leases");
    }
}
