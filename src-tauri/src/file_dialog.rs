//! Native file dialogs for exporting and importing the settings. The popover hides when it loses
//! focus; while a dialog is open that is suppressed, so the dialog does not take the window away.
//! Only the chosen path goes back to the UI, which hands it to the transfer commands.

use crate::error::CmdError;
use crate::skill;
use crate::tray::MAIN_WINDOW;
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::{AppHandle, Manager as _};
use tauri_plugin_dialog::{DialogExt as _, FileDialogBuilder, FilePath};

static OPEN: AtomicBool = AtomicBool::new(false);

/// File extension of a settings export.
const EXTENSION: &str = "json";

/// True while a file dialog is shown; the popover then stays open on focus loss.
pub fn is_open() -> bool {
    OPEN.load(Ordering::SeqCst)
}

/// Clears the flag and gives the focus back to the window, also when the dialog fails.
pub(crate) struct Shown<'a>(&'a AppHandle);

impl Shown<'_> {
    pub(crate) fn new(app: &AppHandle) -> Shown<'_> {
        OPEN.store(true, Ordering::SeqCst);
        Shown(app)
    }
}

impl Drop for Shown<'_> {
    fn drop(&mut self) {
        OPEN.store(false, Ordering::SeqCst);
        if let Some(window) = self.0.get_webview_window(MAIN_WINDOW) {
            window.set_focus().ok();
        }
    }
}

fn builder(app: &AppHandle, title: &str, filter: &str) -> FileDialogBuilder<tauri::Wry> {
    let mut dialog = app
        .dialog()
        .file()
        .set_title(title)
        .add_filter(filter, &[EXTENSION]);
    if let Some(window) = app.get_webview_window(MAIN_WINDOW) {
        dialog = dialog.set_parent(&window);
    }
    dialog
}

fn into_string(path: Option<FilePath>) -> Option<String> {
    path?.into_path().ok()?.into_os_string().into_string().ok()
}

/// Asks where to save the export; `None` when the dialog was cancelled. `title`, `filter` and
/// `file_name` come translated from the UI.
#[tauri::command]
pub async fn choose_settings_export_file(
    app: AppHandle,
    title: String,
    filter: String,
    file_name: String,
) -> Option<String> {
    let _shown = Shown::new(&app);
    into_string(
        builder(&app, &title, &filter)
            .set_file_name(file_name)
            .blocking_save_file(),
    )
}

/// Asks for the skills folder of Claude Code and returns the resolved `~/.claude/skills` (created
/// when missing; store build: remembered for later). The user may pick the home folder, `.claude`
/// or `skills`; see `skill::resolve_skills_dir`. `title`, `message` (what to confirm) and `prompt`
/// (button text) come translated from the UI.
#[tauri::command]
pub async fn choose_claude_dir(
    app: AppHandle,
    title: String,
    message: String,
    prompt: String,
) -> Result<skill::FolderChoice, CmdError> {
    let _shown = Shown::new(&app);
    let start = skill::start_dir(&app);
    let picked = pick_folder(&app, &title, &message, &prompt, start).await;
    skill::finish_choice(&app, picked)
}

/// Native `NSOpenPanel` on the main thread. It opens at the real home (not the sandbox
/// container), shows hidden folders and can create folders.
#[cfg(target_os = "macos")]
async fn pick_folder(
    app: &AppHandle,
    _title: &str,
    message: &str,
    prompt: &str,
    start: std::path::PathBuf,
) -> Option<std::path::PathBuf> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let (message, prompt) = (message.to_owned(), prompt.to_owned());
    app.run_on_main_thread(move || {
        tx.send(open_panel(&message, &prompt, &start)).ok();
    })
    .ok()?;
    rx.await.ok()?
}

#[cfg(target_os = "macos")]
fn open_panel(message: &str, prompt: &str, start: &std::path::Path) -> Option<std::path::PathBuf> {
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSModalResponseOK, NSOpenPanel};
    use objc2_foundation::{NSString, NSURL};

    let mtm = MainThreadMarker::new()?;
    let panel = NSOpenPanel::openPanel(mtm);
    panel.setCanChooseDirectories(true);
    panel.setCanChooseFiles(false);
    panel.setCanCreateDirectories(true);
    panel.setShowsHiddenFiles(true);
    panel.setMessage(Some(&NSString::from_str(message)));
    panel.setPrompt(Some(&NSString::from_str(prompt)));
    let url =
        NSURL::fileURLWithPath_isDirectory(&NSString::from_str(&start.to_string_lossy()), true);
    panel.setDirectoryURL(Some(&url));
    if panel.runModal() != NSModalResponseOK {
        return None;
    }
    let path = panel.URL()?.path()?;
    Some(std::path::PathBuf::from(path.to_string()))
}

/// Other platforms keep the dialog plugin, starting in the home folder.
#[cfg(not(target_os = "macos"))]
async fn pick_folder(
    app: &AppHandle,
    title: &str,
    _message: &str,
    _prompt: &str,
    start: std::path::PathBuf,
) -> Option<std::path::PathBuf> {
    let mut dialog = app.dialog().file().set_title(title).set_directory(start);
    if let Some(window) = app.get_webview_window(MAIN_WINDOW) {
        dialog = dialog.set_parent(&window);
    }
    dialog.blocking_pick_folder()?.into_path().ok()
}

/// Native folder picker for a working copy or the clone folder (#592): Finder on macOS, the
/// system dialog elsewhere. Opens at `start` (`~` is the home folder) when that exists, else at
/// home; `None` when cancelled. Texts come translated from the UI.
#[tauri::command]
pub async fn choose_folder(
    app: AppHandle,
    title: String,
    message: String,
    prompt: String,
    start: Option<String>,
) -> Option<String> {
    let _shown = Shown::new(&app);
    let home = app.path().home_dir().unwrap_or_default();
    let start = start
        .map(|s| gitoodo_core::orchestration::dispatch::worktree::expand_home(s.trim(), &home))
        .into_iter()
        .flat_map(|dir| {
            dir.ancestors()
                .map(std::path::Path::to_path_buf)
                .collect::<Vec<_>>()
        })
        .find(|dir| dir.is_dir())
        .unwrap_or(home);
    let picked = pick_folder(&app, &title, &message, &prompt, start).await?;
    picked.into_os_string().into_string().ok()
}

/// Asks for a settings file to load; `None` when the dialog was cancelled.
#[tauri::command]
pub async fn choose_settings_import_file(
    app: AppHandle,
    title: String,
    filter: String,
) -> Option<String> {
    let _shown = Shown::new(&app);
    into_string(builder(&app, &title, &filter).blocking_pick_file())
}

/// Grants access to one backend-defined agent skills folder through the native picker.
#[tauri::command]
pub async fn choose_skill_target(
    app: AppHandle,
    target: crate::skill_catalog::Target,
    title: String,
    message: String,
    prompt: String,
) -> Result<skill::FolderChoice, CmdError> {
    let _shown = Shown::new(&app);
    let start = crate::skill_catalog::start_dir(&app, target)?;
    let picked = pick_folder(&app, &title, &message, &prompt, start).await;
    crate::skill_catalog::finish_choice(&app, target, picked)
}
