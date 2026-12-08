//! Files of a repository's local working copy for the chat's `@` suggestions (#432): the tracked
//! paths of the repo's working copy as the dispatcher resolves it (own path, found in the projects
//! folders, else its clone; #427), read with `git ls-files` without any network and kept for a short
//! while so typing never runs `git` again.

use crate::commands::AppState;
use crate::error::CmdError;
use crate::labels::orchestration;
use gitoodo_core::repo_clone;
use serde::Serialize;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::State;

/// How long a listing is reused before `git ls-files` runs again.
const FRESH_FOR: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, Serialize)]
pub struct RepoFiles {
    /// Absolute folder of the working copy; empty when there is none.
    root: String,
    /// Tracked paths relative to `root`; empty without a working copy.
    files: Vec<String>,
}

static CACHE: Mutex<Option<HashMap<String, (Instant, RepoFiles)>>> = Mutex::new(None);

fn home() -> PathBuf {
    std::env::var_os("HOME").map_or_else(|| PathBuf::from("/"), PathBuf::from)
}

/// The folder of `repo`'s working copy as the dispatcher resolves it: its own path, one found in
/// the projects folders, else its clone. `account` picks the listing account where two accounts
/// list the same name; `None` takes the first. The folder need not exist.
pub async fn working_copy(
    state: &AppState,
    account: Option<&str>,
    repo: &str,
) -> Result<Option<PathBuf>, CmdError> {
    let config = orchestration(state)?;
    // The account that lists the repo decides the forge used to recognise a found copy.
    let listed = config
        .repos
        .iter()
        .find(|r| r.full_name == repo && account.is_none_or(|a| r.account_id == a))
        .map(|r| r.account_id.clone());
    let base = listed.as_ref().and_then(|account| {
        state
            .snapshot()
            .accounts
            .into_iter()
            .find(|a| &a.id == account)
            .map(|a| a.base_url)
    });
    let name = repo.to_owned();
    Ok(tokio::task::spawn_blocking(move || match (listed, base) {
        (Some(account), Some(base)) => config.local_copy(&home(), &account, &base, &name).path,
        _ => repo_clone::clone_dir(&config.dispatch.clone_root, &home(), &name),
    })
    .await
    .ok())
}

/// The tracked files of `repo` (`owner/name`) in its local working copy; none without a clone.
#[tauri::command]
pub async fn repo_files(state: State<'_, AppState>, repo: String) -> Result<RepoFiles, CmdError> {
    if let Ok(guard) = CACHE.lock()
        && let Some((at, hit)) = guard.as_ref().and_then(|map| map.get(&repo))
        && at.elapsed() < FRESH_FOR
    {
        return Ok(hit.clone());
    }
    let dir = working_copy(&state, None, &repo).await?;
    let found = tokio::task::spawn_blocking(move || {
        dir.and_then(|dir| repo_clone::tracked_files(&dir).map(|files| (dir, files)))
    })
    .await
    .ok()
    .flatten();
    let reply = match found {
        Some((dir, files)) => RepoFiles {
            root: dir.display().to_string(),
            files,
        },
        None => RepoFiles {
            root: String::new(),
            files: Vec::new(),
        },
    };
    if let Ok(mut guard) = CACHE.lock() {
        guard
            .get_or_insert_with(HashMap::new)
            .insert(repo, (Instant::now(), reply.clone()));
    }
    Ok(reply)
}
