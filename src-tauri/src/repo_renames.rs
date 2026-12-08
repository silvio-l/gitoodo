//! Follows repository renames on the forge (#2524, `gitoodo_core::repo_rename`): after a listing
//! of an account's repositories, the names the app keeps that the listing lacks are asked about,
//! and a rename is written to `orchestration.json` and the settings and told to the window
//! ([`EVENT_REPO_RENAMED`]), which renames its own records (favourites, folders). The working copy
//! on this machine follows too (`gitoodo_core::repo_rename_local`): a rename is noted in
//! [`PENDING_FILE`] and done once no process works in its folders, tried again with each listing.

use crate::accounts::Accounts;
use crate::commands::AppState;
use crate::labels::CONFIG_WRITE;
use gitoodo_core::orchestration::config::Config;
use gitoodo_core::repo_rename::{self, Checked, Rename};
use std::sync::{LazyLock, Mutex, PoisonError};
use tauri::{AppHandle, Emitter, Manager, Runtime};

/// Payload: [`Rename`]; a repository of an account got another name on the forge.
pub const EVENT_REPO_RENAMED: &str = "repo-renamed";

static CHECKED: LazyLock<Mutex<Checked>> = LazyLock::new(|| Mutex::new(Checked::default()));

/// The renames whose working copy on this machine has not followed yet.
const PENDING_FILE: &str = "repo-renames-local.json";

/// Held while the working copies are brought in line, so two listings never move at once.
static LOCAL: Mutex<()> = Mutex::new(());

/// A rename whose working copy has not followed yet, with the folders that wait for a process
/// working inside them (their current paths), so the repository can name the session holding
/// them (#2527).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct Pending {
    #[serde(flatten)]
    rename: Rename,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    waiting: Vec<std::path::PathBuf>,
}

fn pending(dir: &std::path::Path) -> Vec<Pending> {
    std::fs::read(dir.join(PENDING_FILE))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

/// The folders of `account`'s repository `repo` (its new name) that wait for a process working
/// inside before they get the new name.
pub(crate) fn waiting_folders(
    dir: &std::path::Path,
    account: &str,
    repo: &str,
) -> Vec<std::path::PathBuf> {
    pending(dir)
        .into_iter()
        .filter(|p| p.rename.account == account && p.rename.to == repo)
        .flat_map(|p| p.waiting)
        .collect()
}

fn save_pending(dir: &std::path::Path, renames: &[Pending]) {
    let path = dir.join(PENDING_FILE);
    let result = if renames.is_empty() {
        std::fs::remove_file(&path).or_else(|err| {
            if err.kind() == std::io::ErrorKind::NotFound {
                Ok(())
            } else {
                Err(err)
            }
        })
    } else {
        serde_json::to_vec_pretty(renames)
            .map_err(std::io::Error::other)
            .and_then(|bytes| {
                let tmp = path.with_extension("json.tmp");
                std::fs::write(&tmp, bytes)?;
                std::fs::rename(&tmp, &path)
            })
    };
    if let Err(err) = result {
        tracing::warn!(event = "repo_rename_local_unsaved", component = "sync", error = %err, "pending local renames not saved");
    }
}

/// Moves the own sessions of `rename` to the new name and along the folders `moved` (#2527).
fn follow_sessions(rename: &Rename, moved: &[(std::path::PathBuf, std::path::PathBuf)]) {
    let Ok(dir) = crate::own_session::records_dir() else {
        return;
    };
    let changed = gitoodo_core::own_session::follow_rename(
        &dir,
        &rename.account,
        (&rename.from, &rename.to),
        moved,
    );
    if !changed.is_empty() {
        tracing::info!(event = "own_session.repo_renamed", component = "sync", from = %rename.from, to = %rename.to, sessions = changed.len(), "own sessions follow the repository rename");
    }
}

/// Brings the working copies of the pending renames in line, in the background; also when an own
/// session ended, so the folders it held move at once.
pub(crate) fn follow_locally<R: Runtime>(app: &AppHandle<R>) {
    let Some(state) = app.try_state::<AppState>() else {
        return;
    };
    let dir = state.dir().to_path_buf();
    if pending(&dir).is_empty() {
        return;
    }
    let settings = state.snapshot();
    tauri::async_runtime::spawn_blocking(move || {
        let Ok(_held) = LOCAL.try_lock() else {
            return;
        };
        let home = crate::agent_session::home();
        let mut left = Vec::new();
        for entry in pending(&dir) {
            let rename = entry.rename.clone();
            follow_sessions(&rename, &[]);
            let Some(account) = settings.accounts.iter().find(|a| a.id == rename.account) else {
                continue;
            };
            let Ok(config) = Config::load(&dir) else {
                left.push(entry);
                continue;
            };
            let base = &account.base_url;
            let own = config.local_copy(&home, &rename.account, base, &rename.to);
            let copy = if own.source == gitoodo_core::repo_clone::CopySource::CloneRoot {
                gitoodo_core::repo_clone::resolve(
                    None,
                    &config.dispatch.projects_folders,
                    &config.dispatch.clone_root,
                    &home,
                    base,
                    &rename.from,
                )
            } else {
                own
            };
            if copy.source == gitoodo_core::repo_clone::CopySource::CloneRoot || !copy.path.is_dir()
            {
                // No working copy on this machine: nothing to follow.
                continue;
            }
            match gitoodo_core::repo_rename_local::sync(
                &copy.path,
                base,
                (&rename.from, &rename.to),
                &config.dispatch.clone_root,
                &home,
            ) {
                gitoodo_core::repo_rename_local::Outcome::Done { copy: now, moved } => {
                    follow_sessions(&rename, &moved);
                    if copy.source == gitoodo_core::repo_clone::CopySource::Override
                        && now != copy.path
                    {
                        let _guard = CONFIG_WRITE.lock().unwrap_or_else(PoisonError::into_inner);
                        let path = now.to_string_lossy().into_owned();
                        let _ = Config::update(&dir, |config| {
                            config.set_local_path(&rename.account, &rename.to, Some(&path));
                            Ok(true)
                        });
                    }
                    tracing::info!(event = "repo_rename_local", component = "sync", from = %rename.from, to = %rename.to, moved = moved.len(), copy = %now.display(), "the working copy follows the repository rename");
                }
                gitoodo_core::repo_rename_local::Outcome::Busy { folders } => {
                    if folders != entry.waiting {
                        tracing::info!(event = "repo_rename_local_waits", component = "sync", from = %rename.from, to = %rename.to, folders = folders.len(), "the folders wait for a process working inside");
                    }
                    left.push(Pending {
                        rename,
                        waiting: folders,
                    });
                }
            }
        }
        save_pending(&dir, &left);
    });
}

/// Seconds between two tries started by a session the folders waited for.
const AFTER_SESSION_SECS: i64 = 10;
static AFTER_SESSION: Mutex<i64> = Mutex::new(0);

/// [`follow_locally`] after a session the folders waited for ended, at most every
/// [`AFTER_SESSION_SECS`]: the work area asks every few seconds, and another process may still
/// work in the folder.
pub(crate) fn follow_after_session<R: Runtime>(app: &AppHandle<R>) {
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    {
        let mut last = AFTER_SESSION.lock().unwrap_or_else(PoisonError::into_inner);
        if now - *last < AFTER_SESSION_SECS {
            return;
        }
        *last = now;
    }
    follow_locally(app);
}

/// Asks the forge about the names `account` keeps that its listing `listed` lacks, in the
/// background; never more often than `repo_rename::RECHECK_SECS` per name.
pub(crate) fn check<R: Runtime>(app: &AppHandle<R>, account: &str, listed: &[String]) {
    let Some(state) = app.try_state::<AppState>() else {
        return;
    };
    let settings = state.snapshot();
    let Some(config) = Config::load(state.dir()).ok() else {
        return;
    };
    follow_locally(app);
    let names = repo_rename::stored_names(&config, &settings, account, listed);
    if names.is_empty() {
        return;
    }
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    let due = CHECKED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .due(account, &names, now);
    let Some(account) = settings.accounts.into_iter().find(|a| a.id == account) else {
        return;
    };
    if due.is_empty() {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let Ok(adapter) = app.state::<Accounts>().adapter(&account) else {
            return;
        };
        for old in due {
            match adapter.repo_current_name(&old).await {
                Ok(current) => {
                    if let Some(new) = repo_rename::is_rename(&old, current.as_deref()) {
                        apply(
                            &app,
                            &Rename {
                                account: account.id.clone(),
                                from: old,
                                to: new,
                            },
                        );
                    }
                }
                Err(err) => tracing::debug!(
                    event = "repo_rename_check_failed",
                    component = "sync",
                    account = %account.id,
                    error = %err.category(),
                ),
            }
        }
    });
}

/// Writes `rename` to `orchestration.json` and the settings and tells the window.
fn apply<R: Runtime>(app: &AppHandle<R>, rename: &Rename) {
    let state = app.state::<AppState>();
    let Rename { account, from, to } = rename;
    let config = {
        let _guard = CONFIG_WRITE.lock().unwrap_or_else(PoisonError::into_inner);
        Config::update(state.dir(), |config| {
            Ok(repo_rename::rename_in(config, account, from, to))
        })
    };
    if let Err(err) = config {
        tracing::warn!(event = "repo_rename_failed", component = "sync", account = %account, error = %err, "orchestration.json not updated");
        return;
    }
    if let Err(err) =
        state.update(|settings| Ok(repo_rename::rename_in(settings, account, from, to)))
    {
        tracing::warn!(event = "repo_rename_failed", component = "sync", account = %account, error = ?err, "settings not updated");
    }
    tracing::info!(event = "repo_renamed", component = "sync", account = %account, from = %from, to = %to, "followed a repository rename on the forge");
    app.emit(EVENT_REPO_RENAMED, rename).ok();
    let mut renames = pending(state.dir());
    if !renames.iter().any(|p| p.rename == *rename) {
        renames.push(Pending {
            rename: rename.clone(),
            waiting: Vec::new(),
        });
        save_pending(state.dir(), &renames);
    }
    follow_locally(app);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn the_folders_waiting_for_a_session_are_kept_per_new_name() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        // A file written before the waiting folders were noted still reads.
        std::fs::write(
            dir.join(PENDING_FILE),
            br#"[{"account":"a","from":"o/old","to":"o/new"}]"#,
        )
        .unwrap();
        let mut renames = pending(dir);
        assert_eq!(renames.len(), 1);
        assert!(waiting_folders(dir, "a", "o/new").is_empty());
        renames[0].waiting = vec![PathBuf::from("/w/old")];
        save_pending(dir, &renames);
        assert_eq!(
            waiting_folders(dir, "a", "o/new"),
            [PathBuf::from("/w/old")]
        );
        assert!(waiting_folders(dir, "a", "o/old").is_empty());
        assert!(waiting_folders(dir, "b", "o/new").is_empty());
        save_pending(dir, &[]);
        assert!(!dir.join(PENDING_FILE).exists());
    }
}
