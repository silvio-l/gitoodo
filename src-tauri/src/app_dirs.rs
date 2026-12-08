//! The app's config folder. Release and store builds use Tauri's `app_config_dir()` (the folder of
//! the identifier, also [`gitoodo_core::paths::config_dir`] for the CLI and the daemon). The
//! test-access build (#1191) follows `GITOODO_CONFIG_DIR` and the test profile
//! (`GITOODO_TEST_PROFILE`) first, so parallel test instances with different folders share no
//! settings, window size or window mode (`docs/test-access.md`, "Parallel instances").

use std::path::PathBuf;
use tauri::{AppHandle, Manager as _, Runtime};

/// Folder of the app's settings and stores (`settings.json`, window size and mode, …).
///
/// # Errors
/// Tauri cannot resolve its config folder.
pub fn config_dir<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<PathBuf> {
    let dir = app.path().app_config_dir()?;
    #[cfg(feature = "test-access")]
    let dir = gitoodo_core::paths::test_access_config_dir(dir);
    Ok(dir)
}

/// Whether this instance keeps its folders apart from the other instances of its identifier: only a
/// test-access build started with its own config folder. Such an instance skips the single-instance
/// lock and opens its own webview storage.
#[must_use]
pub fn isolated() -> bool {
    cfg!(feature = "test-access") && gitoodo_core::paths::test_access_isolated()
}
