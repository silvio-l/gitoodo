//! "Files for worker machines" in the settings (`gitoodo_core::satellite_files`): the chosen
//! files and folders below the home folder with what each amounts to here (paths, counts,
//! sizes, links, what stays and why), the suggestions from the agents' instructions and skills,
//! and saving the list. The dispatcher sends the files; no content ever reaches the frontend.

use crate::commands::AppState;
use crate::error::CmdError;
use crate::hosts::error;
use crate::labels::{CONFIG_WRITE, orchestration};
use gitoodo_core::satellite_files::offer::{self, EntryKind, EntryReport, Suggestion};
use gitoodo_core::satellite_files::{
    Guard, MAX_ENTRIES, MAX_FILE, MAX_FILES, MAX_TOTAL, normalize,
};
use serde::Serialize;
use std::path::Path;
use tauri::State;

/// The limits the list keeps, for the settings' explanation.
#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct FilesLimits {
    pub entries: usize,
    pub file: u64,
    pub files: usize,
    pub total: u64,
}

/// The chosen files as they are on this computer.
#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct FilesList {
    pub entries: Vec<EntryReport>,
    pub limits: FilesLimits,
}

fn home() -> Result<std::path::PathBuf, CmdError> {
    gitoodo_core::agent::detect::home_dir()
        .ok_or_else(|| error("no_home", "this computer's home folder is unknown"))
}

fn list_of(list: &[String], home: &Path) -> FilesList {
    // Names, counts and sizes only: nothing is read.
    let survey = offer::survey(list, home, &Guard::here(home), false);
    FilesList {
        entries: survey.entries,
        limits: FilesLimits {
            entries: MAX_ENTRIES,
            file: MAX_FILE,
            files: MAX_FILES,
            total: MAX_TOTAL,
        },
    }
}

/// The chosen files, read now (names and sizes, no content).
#[tauri::command]
pub async fn host_files_list(state: State<'_, AppState>) -> Result<FilesList, CmdError> {
    let list = orchestration(&state)?.satellite_files;
    tauri::async_runtime::spawn_blocking(move || Ok(list_of(&list, &home()?)))
        .await
        .map_err(|e| error("files_failed", e.to_string()))?
}

/// The list `paths` checked: `~/…` paths, each once, none in a guarded place.
fn checked(paths: &[String], home: &Path) -> Result<Vec<String>, CmdError> {
    let list = normalize(paths).map_err(|m| error("files_invalid", m))?;
    let guard = Guard::here(home);
    if let Some(bad) = offer::survey(&list, home, &guard, false)
        .entries
        .iter()
        .find(|e| e.kind == EntryKind::Guarded)
    {
        return Err(error(
            "files_guarded",
            format!(
                "{} holds sign-ins or Gitoodo's own data and never goes along",
                bad.path
            ),
        ));
    }
    Ok(list)
}

/// Saves the chosen files (`paths`, `~/…`) and returns them as stored; the next round sends
/// them. Nothing is preselected: only what the person added is in the list.
#[tauri::command]
pub fn host_files_set(
    state: State<'_, AppState>,
    paths: Vec<String>,
) -> Result<Vec<String>, CmdError> {
    let list = checked(&paths, &home()?)?;
    {
        let _guard = CONFIG_WRITE
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut config = orchestration(&state)?;
        config.satellite_files.clone_from(&list);
        config.save(state.dir()).map_err(CmdError::Store)?;
    }
    tauri::async_runtime::spawn(async {
        // A round started at once reads the files again; the next poll sends them.
        crate::dispatcher::dispatcher_recheck(gitoodo_core::agent::AgentKind::ClaudeCode).await;
    });
    Ok(list)
}

/// Paths the agents' instruction files and skills name that exist here and are not in the list
/// yet; none is added before the person confirms it.
#[tauri::command]
pub async fn host_files_suggest(state: State<'_, AppState>) -> Result<Vec<Suggestion>, CmdError> {
    let list = orchestration(&state)?.satellite_files;
    tauri::async_runtime::spawn_blocking(move || {
        let home = home()?;
        let env = |name: &str| std::env::var(name).ok();
        let sources = offer::sources(&home, &env);
        Ok(offer::suggest(&home, &sources, &list, &Guard::here(&home)))
    })
    .await
    .map_err(|e| error("files_failed", e.to_string()))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_names_paths_and_sizes_and_never_content() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        std::fs::create_dir_all(home.join(".config/tool")).unwrap();
        std::fs::write(home.join(".config/tool/api.env"), "TOKEN=app-list-secret").unwrap();
        let list = list_of(&["~/.config/tool".into(), "~/gone".into()], home);
        let json = serde_json::to_string(&list).unwrap();
        assert!(json.contains("~/.config/tool"));
        assert!(!json.contains("app-list-secret"));
        assert_eq!(list.entries[0].files, 1);
        assert_eq!(list.entries[0].size, 21);
        assert_eq!(list.entries[1].kind, EntryKind::Missing);
    }

    #[test]
    fn sign_ins_and_paths_outside_the_home_folder_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        assert_eq!(
            checked(&["~/notes/".into(), "~/notes".into()], home).unwrap(),
            vec!["~/notes"]
        );
        assert!(checked(&["/etc/hosts".into()], home).is_err());
        assert!(checked(&["~/.codex/auth.json".into()], home).is_err());
        assert!(checked(&["~/.ssh".into()], home).is_err());
    }
}
