//! The window's last view on disk (#940) and its start timings. The window composes the view and
//! hands it over after it changed; the next start reads it back before the forges answer. The
//! cleaning (no secrets) and the file live in `gitoodo_core::store::start_view`.

use crate::commands::AppState;
use gitoodo_core::logging::startup::{StartTimings, record};
use gitoodo_core::store::start_view::{load_start_view as load, save_start_view as save};
use serde_json::Value;
use tauri::{AppHandle, Manager, Runtime};

fn dir<R: Runtime>(app: &AppHandle<R>) -> std::path::PathBuf {
    app.state::<AppState>().dir().to_path_buf()
}

/// The stored last view with its `savedAt`, or `null`. Read off the main thread.
#[tauri::command]
pub async fn load_start_view<R: Runtime>(app: AppHandle<R>) -> Option<Value> {
    let dir = dir(&app);
    tauri::async_runtime::spawn_blocking(move || load(&dir))
        .await
        .ok()
        .flatten()
}

/// Stores the window's view; a failed write only costs the quick start next time.
#[tauri::command]
pub async fn save_start_view<R: Runtime>(app: AppHandle<R>, view: Value) {
    let dir = dir(&app);
    let written = tauri::async_runtime::spawn_blocking(move || save(&dir, view)).await;
    if let Ok(Err(err)) = written {
        tracing::warn!(
            event = "start_view_save_failed",
            component = "sync",
            error = %err,
            "last view not stored"
        );
    }
}

/// Logs the window's start stages (`start_timings`).
#[tauri::command]
pub fn log_start_timings(timings: StartTimings) {
    record(&timings);
}
