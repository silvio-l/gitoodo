//! The prompt library (#1820): list, save, delete and note a use, plus import and export through
//! the system's file dialogs. The paths stay here: the UI gets what a file holds, never names a
//! path itself. Rules and file formats live in `gitoodo_core::prompts`.

use std::path::Path;
use std::sync::{Mutex, PoisonError};

use gitoodo_core::prompts::export::{self, Format};
use gitoodo_core::prompts::import::{self, FileProblem, MAX_FILE_BYTES};
use gitoodo_core::prompts::{Added, Draft, Library, Prompt, Refusal};
use gitoodo_core::store::{load_prompts, save_prompts};
use serde::Serialize;
use tauri::{AppHandle, Manager as _, State};
use tauri_plugin_dialog::{DialogExt as _, FileDialogBuilder, FilePath};

use crate::commands::AppState;
use crate::error::CmdError;
use crate::file_dialog::Shown;
use crate::tray::MAIN_WINDOW;

/// Every change reads, changes and writes the file under this lock.
static LOCK: Mutex<()> = Mutex::new(());

/// File extensions an import offers in its dialog.
const IMPORT_EXTENSIONS: &[&str] = &[
    "json", "csv", "tsv", "md", "markdown", "txt", "toml", "prompt", "mdc",
];
/// Most files one import reads.
const MAX_FILES: usize = 200;

fn change<T>(dir: &Path, apply: impl FnOnce(&mut Library) -> T) -> Result<(T, Library), CmdError> {
    let _guard = LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    let mut library = load_prompts(dir)?;
    let result = apply(&mut library);
    save_prompts(dir, &library)?;
    Ok((result, library))
}

/// The library after a save, or why the prompt was refused.
#[derive(Debug, Serialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum SaveReply {
    Ok { prompts: Vec<Prompt>, id: String },
    Refused { reason: Refusal },
}

/// The library after adding many prompts, and how many were added.
#[derive(Debug, Serialize)]
pub struct AddReply {
    prompts: Vec<Prompt>,
    added: Added,
}

/// What one picked file gave.
#[derive(Debug, Serialize)]
pub struct FileReport {
    /// The file's name, without its folder.
    name: String,
    found: usize,
    problem: Option<FileProblem>,
}

/// What an import would add; nothing is applied before the person confirms.
#[derive(Debug, Serialize)]
pub struct ImportPreview {
    prompts: Vec<Draft>,
    /// How many of `prompts` the library holds already (left out on import).
    known: usize,
    files: Vec<FileReport>,
}

/// Every prompt in the library.
#[tauri::command]
pub fn prompt_library(state: State<'_, AppState>) -> Result<Vec<Prompt>, CmdError> {
    let _guard = LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    Ok(load_prompts(state.dir())?.prompts)
}

/// Saves `draft` as a new prompt (`id` `None`) or over the prompt with `id`.
#[tauri::command]
pub fn prompt_save(
    state: State<'_, AppState>,
    id: Option<String>,
    draft: Draft,
) -> Result<SaveReply, CmdError> {
    let (saved, library) = change(state.dir(), |library| library.save(id.as_deref(), &draft))?;
    Ok(match saved {
        Ok(id) => SaveReply::Ok {
            prompts: library.prompts,
            id,
        },
        Err(reason) => SaveReply::Refused { reason },
    })
}

/// Deletes the prompt with `id`.
#[tauri::command]
pub fn prompt_delete(state: State<'_, AppState>, id: String) -> Result<Vec<Prompt>, CmdError> {
    let ((), library) = change(state.dir(), |library| {
        library.delete(&id);
    })?;
    Ok(library.prompts)
}

/// Notes that the prompt with `id` was just inserted; the picker lists it first next time.
#[tauri::command]
pub fn prompt_used(state: State<'_, AppState>, id: String) -> Result<(), CmdError> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX));
    change(state.dir(), |library| {
        library.mark_used(&id, now);
    })?;
    Ok(())
}

/// Adds the prompts of a confirmed import (or the examples); known texts are left out.
#[tauri::command]
pub fn prompt_add_all(
    state: State<'_, AppState>,
    drafts: Vec<Draft>,
) -> Result<AddReply, CmdError> {
    let (added, library) = change(state.dir(), |library| library.add_all(&drafts))?;
    tracing::info!(
        event = "prompts_added",
        component = "prompts",
        added = added.added,
        duplicates = added.duplicates,
        skipped = added.skipped
    );
    Ok(AddReply {
        prompts: library.prompts,
        added,
    })
}

fn dialog(app: &AppHandle, title: &str) -> FileDialogBuilder<tauri::Wry> {
    let mut dialog = app.dialog().file().set_title(title);
    if let Some(window) = app.get_webview_window(MAIN_WINDOW) {
        dialog = dialog.set_parent(&window);
    }
    dialog
}

fn into_path(path: FilePath) -> Option<std::path::PathBuf> {
    path.into_path().ok()
}

/// Reads one picked file: its prompts, or why it gave none.
fn read_file(path: &Path) -> Result<Vec<Draft>, FileProblem> {
    let size = std::fs::metadata(path)
        .map_err(|_| FileProblem::Unreadable)?
        .len();
    if size > MAX_FILE_BYTES {
        return Err(FileProblem::TooLarge);
    }
    let bytes = std::fs::read(path).map_err(|_| FileProblem::Unreadable)?;
    let content = import::decode(&bytes)?;
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    import::parse(name, &content)
}

/// Reads the picked files into one preview.
fn preview(dir: &Path, paths: &[std::path::PathBuf]) -> Result<ImportPreview, CmdError> {
    let mut prompts = Vec::new();
    let mut files = Vec::new();
    for path in paths.iter().take(MAX_FILES) {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        match read_file(path) {
            Ok(found) => {
                files.push(FileReport {
                    name,
                    found: found.len(),
                    problem: None,
                });
                prompts.extend(found);
            }
            Err(problem) => files.push(FileReport {
                name,
                found: 0,
                problem: Some(problem),
            }),
        }
    }
    let known = {
        let _guard = LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        load_prompts(dir)?.known(&prompts)
    };
    // Only counts and reasons are logged, never names or content.
    tracing::info!(
        event = "prompts_import_read",
        component = "prompts",
        files = files.len(),
        prompts = prompts.len(),
        known
    );
    Ok(ImportPreview {
        prompts,
        known,
        files,
    })
}

/// Asks for one or more files and reports what they hold; `None` when the dialog was cancelled.
/// `title` and `filter` come translated from the UI.
#[tauri::command]
pub async fn prompt_import_pick(
    app: AppHandle,
    state: State<'_, AppState>,
    title: String,
    filter: String,
) -> Result<Option<ImportPreview>, CmdError> {
    let picked = {
        let _shown = Shown::new(&app);
        dialog(&app, &title)
            .add_filter(&filter, IMPORT_EXTENSIONS)
            .blocking_pick_files()
    };
    let Some(picked) = picked else {
        return Ok(None);
    };
    let paths: Vec<_> = picked.into_iter().filter_map(into_path).collect();
    preview(state.dir(), &paths).map(Some)
}

/// Asks where to save and writes the prompts with `ids` (all for `None`) in `format`; the number
/// written, `None` when the dialog was cancelled. Texts come translated from the UI.
#[tauri::command]
pub async fn prompt_export_save(
    app: AppHandle,
    state: State<'_, AppState>,
    title: String,
    filter: String,
    file_name: String,
    format: Format,
    ids: Option<Vec<String>>,
) -> Result<Option<usize>, CmdError> {
    let prompts = {
        let _guard = LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        load_prompts(state.dir())?.selection(ids.as_deref())
    };
    let picked = {
        let _shown = Shown::new(&app);
        dialog(&app, &title)
            .add_filter(&filter, &[format.extension()])
            .set_file_name(format!("{file_name}.{}", format.extension()))
            .blocking_save_file()
    };
    let Some(path) = picked.and_then(into_path) else {
        return Ok(None);
    };
    std::fs::write(&path, export::render(&prompts, format))
        .map_err(|err| CmdError::Store(err.kind().to_string()))?;
    tracing::info!(
        event = "prompts_exported",
        component = "prompts",
        count = prompts.len(),
        format = format.extension()
    );
    Ok(Some(prompts.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_reports_each_file_and_known_texts() {
        let dir = tempfile::tempdir().unwrap();
        let mut library = Library::default();
        library
            .save(
                None,
                &Draft {
                    title: "A".into(),
                    text: "Known text".into(),
                    tags: vec![],
                },
            )
            .unwrap();
        save_prompts(dir.path(), &library).unwrap();
        let good = dir.path().join("two.csv");
        std::fs::write(&good, "title,prompt\nOne,Known text\nTwo,New text\n").unwrap();
        let binary = dir.path().join("pic.txt");
        std::fs::write(&binary, [0xFF, 0x00, 0xFE]).unwrap();
        let missing = dir.path().join("gone.md");
        let found = preview(dir.path(), &[good, binary, missing]).unwrap();
        assert_eq!(found.prompts.len(), 2);
        assert_eq!(found.known, 1);
        assert_eq!(found.files[0].found, 2);
        assert_eq!(found.files[1].problem, Some(FileProblem::NotText));
        assert_eq!(found.files[2].problem, Some(FileProblem::Unreadable));
    }
}
