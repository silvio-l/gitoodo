//! Version logic per repository from the app (#1142): read, check and store a repository's
//! version config, and suggest the next version (the release view names new releases with it).

use crate::accounts::Accounts;
use crate::answer::adapter_of;
use crate::commands::AppState;
use crate::copies::home;
use crate::error::CmdError;
use crate::labels::{CONFIG_WRITE, orchestration};
use gitoodo_core::orchestration::version::{
    self, ScriptPlace, Suggestion, VersionConfig, VersionError, VersionFailure, VersionProblem,
};
use tauri::State;

/// A suggestion, or why there is none (an invalid config, a pattern that cannot count on, the
/// script's failure with its output). Forge failures are command errors as everywhere.
#[derive(serde::Serialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum VersionOutcome {
    Suggested { suggestion: Suggestion },
    Failed { failure: VersionFailure },
}

/// Result of storing a version config: stored (as it is now in effect) or refused.
#[derive(serde::Serialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum VersionConfigSave {
    Saved { config: VersionConfig },
    Invalid { problems: Vec<VersionProblem> },
}

/// The version config of `repo` (the default when it has none).
#[tauri::command]
pub fn version_config(
    state: State<'_, AppState>,
    account: String,
    repo: String,
) -> Result<VersionConfig, CmdError> {
    Ok(orchestration(&state)?.version_config(&account, &repo))
}

/// The problems of `config`, empty when it can be stored. Changes nothing.
#[tauri::command]
pub fn version_config_validate(config: VersionConfig) -> Vec<VersionProblem> {
    version::validate(&config)
}

/// Stores the version config of `repo`; `None` goes back to the default.
#[tauri::command]
pub fn set_version_config(
    state: State<'_, AppState>,
    account: String,
    repo: String,
    config: Option<VersionConfig>,
) -> Result<VersionConfigSave, CmdError> {
    let _guard = CONFIG_WRITE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut stored = orchestration(&state)?;
    if let Err(problems) = stored.set_version_config(&account, &repo, config) {
        return Ok(VersionConfigSave::Invalid { problems });
    }
    stored.save(state.dir()).map_err(CmdError::Store)?;
    Ok(VersionConfigSave::Saved {
        config: stored.version_config(&account, &repo),
    })
}

/// The tag prefix most of `repo`'s version tags have (`v`), to offer in the settings; `None`
/// when the tags have none, too few have one or the tags cannot be read. Read only, never stored.
#[tauri::command]
pub async fn version_tag_prefix_suggestion(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    account: String,
    repo: String,
) -> Result<Option<String>, CmdError> {
    let adapter = adapter_of(&accounts, &state, &account)?;
    let Ok(full) = gitoodo_core::answer::find_repo(adapter.as_ref(), &repo).await else {
        return Ok(None);
    };
    let tags = adapter.tag_names(&full).await.unwrap_or_default();
    Ok(version::suggest_tag_prefix(tags.iter().map(String::as_str)))
}

/// Suggests the next version of `repo` from the issues of its next release; with `new_release`
/// the version of a release created now, after the open ones (`version::suggest_new`). Read
/// only; with the script scheme the repository's script runs in the user's local checkout
/// (never a worktree), without a token.
#[tauri::command]
pub async fn version_suggest(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    account: String,
    repo: String,
    new_release: Option<bool>,
) -> Result<VersionOutcome, CmdError> {
    let config = orchestration(&state)?;
    let found = state
        .snapshot()
        .accounts
        .into_iter()
        .find(|a| a.id == account)
        .ok_or(CmdError::UnknownAccount)?;
    let logic = config.version_config(&account, &repo);
    let place = match version::script_checkout(&config, &home(), &account, &found.base_url, &repo) {
        Ok(path) => ScriptPlace::Checkout(path),
        Err(reason) => ScriptPlace::Not(reason),
    };
    let adapter = adapter_of(&accounts, &state, &account)?;
    let today = time::OffsetDateTime::now_utc().date();
    let suggested = if new_release.unwrap_or(false) {
        version::suggest_new(
            adapter.as_ref(),
            &config.profile,
            &logic,
            &repo,
            &place,
            today,
        )
        .await
    } else {
        version::suggest(
            adapter.as_ref(),
            &config.profile,
            &logic,
            &repo,
            &place,
            today,
        )
        .await
    };
    match suggested {
        Ok(suggestion) => Ok(VersionOutcome::Suggested { suggestion }),
        Err(VersionError::Failed(failure)) => Ok(VersionOutcome::Failed { failure }),
        Err(VersionError::Forge(err)) => Err(err.into()),
    }
}
