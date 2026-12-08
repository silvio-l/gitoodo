//! Remembered size of the popover window. The user drags an edge or corner (native resize of the
//! undecorated window, see `docs/window-frame.md`); the size is stored when the window hides and
//! applied, fitted to the screen's work area, every time it opens. Logic and file: the core's
//! `store::window`.

use crate::error::CmdError;
use crate::tray::MAIN_WINDOW;
use gitoodo_core::store::{WindowSize, load_window_size, save_window_size};
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};
use tauri::{AppHandle, LogicalSize, Manager, Runtime, State, WebviewWindow};

/// Managed state: the stored size and the size last applied by the app itself, so a window the
/// user did not resize (only shrunk to fit a smaller screen) does not overwrite the stored one.
pub struct WindowSizeStore {
    dir: PathBuf,
    stored: Mutex<WindowSize>,
    applied: Mutex<Option<WindowSize>>,
}

impl WindowSizeStore {
    /// Loads the stored size; any failure falls back to the default size (never fatal).
    pub fn load(dir: PathBuf) -> Self {
        let stored = load_window_size(&dir).unwrap_or_else(|err| {
            tracing::warn!("window size could not be loaded, using the default: {err}");
            WindowSize::default()
        });
        Self {
            dir,
            stored: Mutex::new(stored),
            applied: Mutex::new(None),
        }
    }

    /// The size the user chose last.
    pub fn stored(&self) -> WindowSize {
        *self.stored.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Records the size the app just gave the window.
    pub fn set_applied(&self, size: WindowSize) {
        *self.applied.lock().unwrap_or_else(PoisonError::into_inner) = Some(size);
    }

    fn save(&self, size: WindowSize) -> Result<WindowSize, CmdError> {
        let mut stored = self.stored.lock().unwrap_or_else(PoisonError::into_inner);
        let saved = save_window_size(&self.dir, size)?;
        *stored = saved;
        Ok(saved)
    }

    /// Stores `current` when the user changed the size since the app last applied one.
    fn remember(&self, current: WindowSize) {
        let applied = *self.applied.lock().unwrap_or_else(PoisonError::into_inner);
        if applied.is_some_and(|a| a.same_as(current)) || self.stored().same_as(current) {
            return;
        }
        match self.save(current) {
            Ok(saved) => self.set_applied(saved),
            Err(err) => tracing::warn!("window size could not be saved: {err:?}"),
        }
    }
}

/// Current inner size of the window in logical points.
pub fn logical_size<R: Runtime>(window: &WebviewWindow<R>) -> Option<WindowSize> {
    let scale = window.scale_factor().ok()?;
    let size = window.inner_size().ok()?.to_logical::<f64>(scale);
    Some(WindowSize::new(size.width, size.height))
}

/// Applies `size` to the window and records it as the app's own change.
pub fn apply<R: Runtime>(app: &AppHandle<R>, window: &WebviewWindow<R>, size: WindowSize) {
    window
        .set_size(LogicalSize::new(size.width, size.height))
        .ok();
    if let Some(store) = app.try_state::<WindowSizeStore>() {
        store.set_applied(size);
    }
}

/// Stores the window's size when the user resized it; called whenever the popover hides.
pub fn remember<R: Runtime>(app: &AppHandle<R>, window: &WebviewWindow<R>) {
    let (Some(store), Some(current)) = (app.try_state::<WindowSizeStore>(), logical_size(window))
    else {
        return;
    };
    store.remember(current);
}

/// Back to the default size (settings); an open window shrinks and stays at the tray icon.
#[tauri::command]
pub fn reset_window_size<R: Runtime>(
    app: AppHandle<R>,
    store: State<'_, WindowSizeStore>,
) -> Result<(), CmdError> {
    store.save(WindowSize::default())?;
    // The regular window goes back to its default frame; the docked panel to its default size.
    if crate::window_mode::mode(&app) == crate::window_mode::Mode::Popover {
        if let Some(window) = app.get_webview_window(MAIN_WINDOW) {
            crate::tray::place_main(&app, &window);
        }
    } else {
        crate::window_mode::reset_frame(&app);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_size_the_user_did_not_change_is_not_stored() {
        let dir = tempfile::tempdir().unwrap();
        let store = WindowSizeStore::load(dir.path().to_path_buf());
        store.save(WindowSize::new(900.0, 1000.0)).unwrap();
        // Shrunk by the app to fit a small screen: the wish for 900 x 1000 stays.
        store.set_applied(WindowSize::new(800.0, 700.0));
        store.remember(WindowSize::new(800.0, 700.0));
        assert_eq!(
            load_window_size(dir.path()).unwrap(),
            WindowSize::new(900.0, 1000.0)
        );
    }

    #[test]
    fn a_resize_by_the_user_is_stored() {
        let dir = tempfile::tempdir().unwrap();
        let store = WindowSizeStore::load(dir.path().to_path_buf());
        store.set_applied(WindowSize::default());
        store.remember(WindowSize::new(640.0, 820.0));
        assert_eq!(
            load_window_size(dir.path()).unwrap(),
            WindowSize::new(640.0, 820.0)
        );
        assert_eq!(store.stored(), WindowSize::new(640.0, 820.0));
    }
}
