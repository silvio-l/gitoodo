//! Repo hygiene (#771) as the app sees it: the dispatcher's last cleanup round (`hygiene.json`
//! in the shared state folder: leftovers with unsaved work, the disk guard's reading) and the
//! user's decisions about leftovers, which the dispatcher picks up within seconds.

use crate::error::CmdError;
use gitoodo_core::hygiene::status::{self, HygieneStatus, LeftoverAction, Request};
use gitoodo_core::hygiene::storage::{self, StorageOverview};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

fn state_dir() -> Result<PathBuf, CmdError> {
    gitoodo_core::paths::state_dir().map_err(|err| CmdError::Store(err.to_string()))
}

/// The dispatcher's last cleanup round; before the first one the empty status (`checked_at` 0).
#[tauri::command]
pub fn hygiene_status() -> Result<HygieneStatus, CmdError> {
    Ok(HygieneStatus::load(&state_dir()?))
}

/// Queues a decision: `discard` or `backup` one leftover (`id`, `host` as reported), or
/// `reconcile` (empty `id` and `host`): run a cleanup round now.
#[tauri::command]
pub fn hygiene_request(id: String, host: String, action: LeftoverAction) -> Result<(), CmdError> {
    let at = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX));
    status::queue(
        &state_dir()?,
        Request {
            id,
            host,
            action,
            at,
        },
    )
    .map_err(|err| CmdError::Store(err.to_string()))
}

/// Settings → Storage (#971): per agent what Gitoodo's runs hold and what was cleaned last, as
/// the dispatcher measured it in its last clean-up pass. Read on a background thread.
#[tauri::command]
pub async fn storage_overview() -> Result<StorageOverview, CmdError> {
    let dir = state_dir()?;
    tauri::async_runtime::spawn_blocking(move || storage::overview(&dir))
        .await
        .map_err(|err| CmdError::Store(err.to_string()))
}

/// Settings → Storage: the user confirmed a cleanup suggestion (tier C, removable kinds only;
/// for agent history the age bands picked, lower bounds in days). The dispatcher carries it out
/// within seconds, under the same checks as its own cleanup.
#[tauri::command]
pub fn autoclean_act(id: String, days: Option<Vec<i64>>) -> Result<(), CmdError> {
    gitoodo_core::autoclean::service::request(&state_dir()?, &id, &days.unwrap_or_default())
        .map_err(|err| CmdError::Store(err.to_string()))
}

/// The configuration folder of the running app (`autoclean-settings.json` lives there).
fn config_dir<R: tauri::Runtime>(app: &tauri::AppHandle<R>) -> Result<PathBuf, CmdError> {
    use tauri::Manager as _;
    app.try_state::<crate::commands::AppState>()
        .map(|s| s.dir().to_path_buf())
        .ok_or_else(|| CmdError::Store("no configuration folder".to_owned()))
}

/// Settings → Storage: whether finished worktrees go by themselves (opt-in).
#[tauri::command]
pub fn autoclean_safe_worktrees<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
) -> Result<bool, CmdError> {
    let dir = config_dir(&app)?;
    Ok(gitoodo_core::autoclean::status::Settings::load(&dir).remove_safe_worktrees)
}

/// Settings → Storage: switches the removal of finished worktrees on or off.
#[tauri::command]
pub fn autoclean_set_safe_worktrees<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    on: bool,
) -> Result<(), CmdError> {
    let dir = config_dir(&app)?;
    let mut settings = gitoodo_core::autoclean::status::Settings::load(&dir);
    settings.remove_safe_worktrees = on;
    settings
        .save(&dir)
        .map_err(|err| CmdError::Store(err.to_string()))
}

/// Settings → Storage: whether the build output of the user's repositories goes by itself when
/// space is short (opt-in, #1804).
#[tauri::command]
pub fn autoclean_repo_build_when_short<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
) -> Result<bool, CmdError> {
    let dir = config_dir(&app)?;
    Ok(gitoodo_core::autoclean::status::Settings::load(&dir).repo_build_when_short)
}

/// Settings → Storage: switches the removal of the repositories' build output when space is
/// short on or off.
#[tauri::command]
pub fn autoclean_set_repo_build_when_short<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    on: bool,
) -> Result<(), CmdError> {
    let dir = config_dir(&app)?;
    let mut settings = gitoodo_core::autoclean::status::Settings::load(&dir);
    settings.repo_build_when_short = on;
    settings
        .save(&dir)
        .map_err(|err| CmdError::Store(err.to_string()))
}

/// Settings → Storage: shows the folder of a cleanup suggestion in the file manager.
#[tauri::command]
pub fn autoclean_reveal(app: tauri::AppHandle, id: String) -> Result<(), CmdError> {
    use tauri_plugin_opener::OpenerExt as _;
    let path = gitoodo_core::autoclean::suggest::path_of(&state_dir()?, &id)
        .ok_or_else(|| CmdError::Store("unknown suggestion".to_owned()))?;
    app.opener()
        .reveal_item_in_dir(&path)
        .map_err(|err| CmdError::Window(err.to_string()))
}
