//! Where Gitoodo's working copies live (#755): the clone folder, chosen before anything is
//! cloned, and the folders that already hold the user's own checkouts. The onboarding step and
//! Settings › Orchestrierung use the same commands; nothing here clones (see `clones`).
//!
//! The folders the user names are the mechanism; the home scan only suggests folders that really
//! hold matching checkouts, and the user ticks them. Every path written to `orchestration.json`
//! starts with `~` when it lies in the home folder, so the file stays valid on another account.

use crate::accounts::Accounts;
use crate::accounts::map_forge;
use crate::commands::AppState;
use crate::error::CmdError;
use crate::labels::{CONFIG_WRITE, orchestration};
use crate::orchestrator::error;
use gitoodo_core::checkouts::{self, Checkout, Target};
use gitoodo_core::full_disk_access;
use gitoodo_core::orchestration::dispatch::worktree::expand_home;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tauri::{AppHandle, State};

/// Checkouts the last home scan found: lent to the clones as `--reference-if-able`, so a repo the
/// user already has on disk transfers only what that copy lacks.
static HOME_FOUND: Mutex<Vec<Checkout>> = Mutex::new(Vec::new());

pub(crate) fn home() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map_or_else(|| PathBuf::from("/"), PathBuf::from)
}

/// One repo of the run, as the frontend names it.
#[derive(Debug, Clone, Deserialize)]
pub struct RepoRef {
    pub account: String,
    pub repo: String,
}

/// A checkout of a picked repo in one of the named folders.
#[derive(Debug, Serialize)]
pub struct FoundCopy {
    account: String,
    repo: String,
    /// `~/…` when below the home folder.
    path: String,
}

/// The named folders as stored (`~/…`) and the checkouts found in them.
#[derive(Debug, Serialize)]
pub struct Scan {
    folders: Vec<String>,
    found: Vec<FoundCopy>,
}

/// A folder the home scan suggests: it holds copies of `repos` of the picked repos.
#[derive(Debug, Serialize)]
pub struct Suggested {
    /// As stored (`~/…`).
    folder: String,
    repos: usize,
}

/// The suggestions of the home scan, with what it left out and what the system refused.
#[derive(Debug, Serialize)]
pub struct HomeSuggest {
    suggestions: Vec<Suggested>,
    /// Folders the scan left out because the system asks before they are opened (`~/Desktop`,
    /// …; macOS only), and that were not searched this time.
    guarded: Vec<String>,
    /// Guarded folders searched on request whose contents the system refused to list.
    denied: Vec<String>,
}

/// The clone folder's volume and what the folder already holds.
#[derive(Debug, Serialize)]
pub struct Space {
    /// The folder, `~` expanded, for display.
    path: String,
    /// Free bytes on its volume (or that of its nearest existing parent); `None` if unknown.
    free_bytes: Option<u64>,
    /// Bytes the folder holds now (0 when it does not exist yet).
    used_bytes: u64,
    /// Above [`checkouts::LARGE_CLONE_FOLDER`].
    large: bool,
}

/// Result of moving the clones to a new clone folder.
#[derive(Debug, Default, Serialize)]
pub struct Moved {
    moved: Vec<String>,
    /// Left in place with the reason (`worktrees`, `exists`, or the error text).
    left: Vec<(String, String)>,
}

fn targets(state: &AppState, repos: &[RepoRef]) -> Vec<Target> {
    let accounts = state.snapshot().accounts;
    repos
        .iter()
        .filter_map(|r| {
            let account = accounts.iter().find(|a| a.id == r.account)?;
            Some(Target {
                account: r.account.clone(),
                base_url: account.base_url.clone(),
                full_name: r.repo.clone(),
            })
        })
        .collect()
}

fn found_copies(home: &Path, found: &[Checkout], targets: &[Target]) -> Vec<FoundCopy> {
    checkouts::match_targets(found, targets)
        .into_iter()
        .map(|(i, path)| FoundCopy {
            account: targets[i].account.clone(),
            repo: targets[i].full_name.clone(),
            path: checkouts::display_path(&path, home),
        })
        .collect()
}

async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> T + Send + 'static,
) -> Result<T, CmdError> {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| error("scan_failed", e.to_string()))
}

/// The picked repos with a checkout in `folders` (depth 3, matched by `origin`), and the folders
/// as they will be stored.
#[tauri::command]
pub async fn copies_scan(
    state: State<'_, AppState>,
    folders: Vec<String>,
    repos: Vec<RepoRef>,
) -> Result<Scan, CmdError> {
    let targets = targets(&state, &repos);
    blocking(move || {
        let home = home();
        let roots: Vec<PathBuf> = folders
            .iter()
            .map(|f| expand_home(f.trim(), &home))
            .collect();
        Scan {
            folders: roots
                .iter()
                .map(|r| checkouts::display_path(r, &home))
                .collect(),
            found: found_copies(&home, &checkouts::scan_folders(&roots), &targets),
        }
    })
    .await
}

/// Folders below the home folder that hold checkouts of the picked repos: a bounded scan (about
/// two seconds; Library, cloud folders and hidden folders skipped), offered for ticking only. On
/// macOS Desktop, Documents and Downloads are left out and named in `guarded`, as listing them asks
/// the user; with `guarded` set (the user's explained choice, #1114) they are searched too, and
/// those the system refuses come back in `denied`.
#[tauri::command]
pub async fn copies_suggest(
    app: AppHandle,
    state: State<'_, AppState>,
    repos: Vec<RepoRef>,
    guarded: Option<bool>,
) -> Result<HomeSuggest, CmdError> {
    let targets = targets(&state, &repos);
    let with_guarded = guarded.unwrap_or(false);
    let config_dir =
        crate::app_dirs::config_dir(&app).map_err(|err| CmdError::Window(err.to_string()))?;
    blocking(move || {
        let home = home();
        let mut found = checkouts::scan_home(&home, checkouts::HOME_SCAN_BUDGET);
        let guarded = checkouts::guarded_in_home(&home);
        let (left_out, denied) = if with_guarded {
            let scan = checkouts::scan_guarded(&guarded, checkouts::HOME_SCAN_BUDGET);
            found.extend(scan.found);
            // A declined prompt makes Full Disk Access worth offering (#2788).
            if !cfg!(feature = "store")
                && let Err(err) =
                    full_disk_access::record_listing(&config_dir, &scan.denied, &scan.listed)
            {
                tracing::warn!(event = "folder_refusal_not_saved", error = %err);
            }
            (Vec::new(), scan.denied)
        } else {
            (guarded, Vec::new())
        };
        let show = |paths: Vec<PathBuf>| {
            paths
                .iter()
                .map(|p| checkouts::display_path(p, &home))
                .collect()
        };
        let suggestions = checkouts::suggestions(&home, &found, &targets)
            .into_iter()
            .map(|s| Suggested {
                folder: checkouts::display_path(&s.folder, &home),
                repos: s.repos,
            })
            .collect();
        *HOME_FOUND
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = found;
        HomeSuggest {
            suggestions,
            guarded: show(left_out),
            denied: show(denied),
        }
    })
    .await
}

/// A checkout of `full_name` the last home scan found, to borrow objects from.
pub(crate) fn reference_for(base_url: &str, account: &str, full_name: &str) -> Option<PathBuf> {
    let found = HOME_FOUND
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let target = Target {
        account: account.to_owned(),
        base_url: base_url.to_owned(),
        full_name: full_name.to_owned(),
    };
    checkouts::match_targets(&found, std::slice::from_ref(&target))
        .into_values()
        .next()
}

/// Free space and current size of `clone_root` (`~` allowed; empty means the stored folder).
#[tauri::command]
pub async fn copies_space(
    state: State<'_, AppState>,
    clone_root: Option<String>,
) -> Result<Space, CmdError> {
    let root = match clone_root.filter(|r| !r.trim().is_empty()) {
        Some(root) => root,
        None => orchestration(&state)?.dispatch.clone_root,
    };
    blocking(move || {
        let path = expand_home(root.trim(), &home());
        let used_bytes = checkouts::folder_size(&path);
        Space {
            free_bytes: checkouts::free_space(&path),
            used_bytes,
            large: used_bytes > checkouts::LARGE_CLONE_FOLDER,
            path: path.display().to_string(),
        }
    })
    .await
}

/// Size in KiB of each repo of `account` as the forge reports it (`None` where it does not).
#[tauri::command]
pub async fn copies_repo_sizes(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    account: String,
) -> Result<BTreeMap<String, Option<u64>>, CmdError> {
    let found = state
        .snapshot()
        .accounts
        .into_iter()
        .find(|a| a.id == account)
        .ok_or(CmdError::UnknownAccount)?;
    let adapter = accounts.adapter(&found).map_err(CmdError::ForgeFailure)?;
    Ok(adapter
        .list_repos()
        .await
        .map_err(map_forge)?
        .into_iter()
        .map(|r| (r.full_name, r.size_kb))
        .collect())
}

/// Stores the clone folder and the checkout folders (`~/…` below the home folder).
#[tauri::command]
pub fn copies_apply(
    state: State<'_, AppState>,
    clone_root: String,
    projects_folders: Vec<String>,
) -> Result<(), CmdError> {
    let home = home();
    let tidy = |p: &str| {
        let p = p.trim();
        if p.starts_with('~') {
            p.to_owned()
        } else {
            checkouts::display_path(Path::new(p), &home)
        }
    };
    let clone_root = tidy(&clone_root);
    if clone_root.is_empty() {
        return Err(error("invalid_folder", "the clone folder is empty".into()));
    }
    let mut folders: Vec<String> = Vec::new();
    for folder in projects_folders.iter().map(|f| tidy(f)) {
        if !folder.is_empty() && !folders.contains(&folder) {
            folders.push(folder);
        }
    }
    let _guard = CONFIG_WRITE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut config = orchestration(&state)?;
    config.dispatch.clone_root = clone_root;
    config.dispatch.projects_folders = folders;
    config.save(state.dir()).map_err(CmdError::Store)
}

/// Moves the clones in `from` to `to` (both `~` allowed), one repo folder at a time. A clone
/// with worktrees in use, or whose name is taken in `to`, stays where it is; Gitoodo finds it there
/// as long as `from` is one of the checkout folders.
#[tauri::command]
pub async fn copies_move(from: String, to: String) -> Result<Moved, CmdError> {
    blocking(move || {
        let home = home();
        let (from, to) = (
            expand_home(from.trim(), &home),
            expand_home(to.trim(), &home),
        );
        move_clones(&from, &to)
    })
    .await?
}

/// Repo folders of a clone folder: `<root>/<name>` or `<root>/<owner>/<name>`.
fn clone_dirs(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(root) else {
        return out;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !entry.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        if path.join(".git").exists() {
            out.push(path);
        } else if let Ok(inner) = std::fs::read_dir(&path) {
            out.extend(
                inner
                    .flatten()
                    .map(|e| e.path())
                    .filter(|p| p.join(".git").exists()),
            );
        }
    }
    out.sort();
    out
}

fn has_worktrees(clone: &Path) -> bool {
    std::fs::read_dir(clone.join(".git/worktrees")).is_ok_and(|mut e| e.next().is_some())
}

fn move_clones(from: &Path, to: &Path) -> Result<Moved, CmdError> {
    if from == to {
        return Ok(Moved::default());
    }
    let home = home();
    let mut result = Moved::default();
    for clone in clone_dirs(from) {
        let Ok(rel) = clone.strip_prefix(from) else {
            continue;
        };
        let shown = checkouts::display_path(&clone, &home);
        let dest = to.join(rel);
        if has_worktrees(&clone) {
            result.left.push((shown, "worktrees".into()));
            continue;
        }
        if dest.exists() {
            result.left.push((shown, "exists".into()));
            continue;
        }
        let moved = dest
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::rename(&clone, &dest));
        match moved {
            Ok(()) => result.moved.push(checkouts::display_path(&dest, &home)),
            Err(e) => result.left.push((shown, e.to_string())),
        }
    }
    // Owner folders the move emptied.
    if let Ok(entries) = std::fs::read_dir(from) {
        for entry in entries.flatten() {
            let _ = std::fs::remove_dir(entry.path());
        }
    }
    tracing::info!(
        event = "clones_moved",
        component = "copies",
        moved = result.moved.len(),
        left = result.left.len()
    );
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo(path: &Path) {
        std::fs::create_dir_all(path.join(".git")).unwrap();
        std::fs::write(path.join("README.md"), "x").unwrap();
    }

    #[test]
    fn clones_move_except_those_in_use_or_in_the_way() {
        let tmp = tempfile::tempdir().unwrap();
        let (from, to) = (tmp.path().join("old"), tmp.path().join("new"));
        repo(&from.join("acme/app"));
        repo(&from.join("flat"));
        repo(&from.join("acme/busy"));
        std::fs::create_dir_all(from.join("acme/busy/.git/worktrees/7")).unwrap();
        repo(&from.join("acme/taken"));
        repo(&to.join("acme/taken"));
        let moved = move_clones(&from, &to).unwrap();
        assert_eq!(moved.moved.len(), 2, "{moved:?}");
        assert!(to.join("acme/app/README.md").exists());
        assert!(to.join("flat/README.md").exists());
        assert!(!from.join("flat").exists());
        let left: Vec<&str> = moved.left.iter().map(|(_, why)| why.as_str()).collect();
        assert_eq!(left, ["worktrees", "exists"]);
        assert!(from.join("acme/busy/.git").exists());
    }
}
