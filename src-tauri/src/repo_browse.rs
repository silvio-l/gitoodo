//! The file browser of a repository's working copy (#2057): the commands behind the repo page's
//! "Files" dialog. The folder is the one the dispatcher uses ([`working_copy`]); every step runs
//! off the async runtime and answers with a [`Reply`], so a refused step (a changed file, a binary
//! one) is an answer for the page, not an error for the log.

use crate::commands::AppState;
use crate::error::CmdError;
use crate::repo_files::working_copy;
use gitoodo_core::repo_browse::{self, BrowseError, Listing, TextFile};
use serde::Serialize;
use std::path::PathBuf;
use tauri::State;

#[derive(Debug, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Reply<T> {
    Ok {
        value: T,
    },
    /// The step was refused; `reason` says why.
    Failed {
        reason: BrowseError,
    },
    /// The repository has no working copy on this computer (yet).
    NoCopy,
}

/// Runs `step` on the working copy of `account`/`repo` off the async runtime.
async fn on_copy<T, F>(
    state: &AppState,
    account: &str,
    repo: &str,
    step: F,
) -> Result<Reply<T>, CmdError>
where
    T: Send + 'static,
    F: FnOnce(PathBuf) -> Result<T, BrowseError> + Send + 'static,
{
    let Some(dir) = working_copy(state, Some(account), repo).await? else {
        return Ok(Reply::NoCopy);
    };
    let reply = tokio::task::spawn_blocking(move || {
        if !dir.is_dir() {
            return Reply::NoCopy;
        }
        match step(dir) {
            Ok(value) => Reply::Ok { value },
            Err(reason) => Reply::Failed { reason },
        }
    })
    .await
    .unwrap_or(Reply::Failed {
        reason: BrowseError::Io,
    });
    Ok(reply)
}

/// Where the working copy lies, for the dialog's head; empty without one.
#[tauri::command]
pub async fn repo_browse_root(
    state: State<'_, AppState>,
    account: String,
    repo: String,
) -> Result<String, CmdError> {
    let dir = working_copy(&state, Some(&account), &repo).await?;
    Ok(dir
        .filter(|dir| dir.is_dir())
        .map(|dir| dir.display().to_string())
        .unwrap_or_default())
}

/// The entries of the folder `path` (`""` for the top).
#[tauri::command]
pub async fn repo_browse_list(
    state: State<'_, AppState>,
    account: String,
    repo: String,
    path: String,
) -> Result<Reply<Listing>, CmdError> {
    on_copy(&state, &account, &repo, move |dir| {
        repo_browse::list(&dir, &path)
    })
    .await
}

/// The text file `path` with the revision a save checks against.
#[tauri::command]
pub async fn repo_browse_read(
    state: State<'_, AppState>,
    account: String,
    repo: String,
    path: String,
) -> Result<Reply<TextFile>, CmdError> {
    on_copy(&state, &account, &repo, move |dir| {
        repo_browse::read(&dir, &path)
    })
    .await
}

/// Saves the text file `path` when it is still at `revision`; answers its new revision.
#[tauri::command]
pub async fn repo_browse_save(
    state: State<'_, AppState>,
    account: String,
    repo: String,
    path: String,
    content: String,
    revision: String,
) -> Result<Reply<String>, CmdError> {
    on_copy(&state, &account, &repo, move |dir| {
        repo_browse::save(&dir, &path, &content, &revision)
    })
    .await
}

/// Creates the empty text file `path`; answers its revision.
#[tauri::command]
pub async fn repo_browse_create(
    state: State<'_, AppState>,
    account: String,
    repo: String,
    path: String,
) -> Result<Reply<String>, CmdError> {
    on_copy(&state, &account, &repo, move |dir| {
        repo_browse::create(&dir, &path)
    })
    .await
}

/// Deletes the file `path` when it is still at `revision`.
#[tauri::command]
pub async fn repo_browse_delete(
    state: State<'_, AppState>,
    account: String,
    repo: String,
    path: String,
    revision: String,
) -> Result<Reply<()>, CmdError> {
    on_copy(&state, &account, &repo, move |dir| {
        repo_browse::delete(&dir, &path, &revision)
    })
    .await
}
