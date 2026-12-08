//! The repository's target and release branch in its settings (#2715, part of #2708): the two
//! optional settings and what Gitoodo finds on its own, as `gitoodo_core::repo_branches` decides.

use crate::accounts::Accounts;
use crate::answer::adapter_of;
use crate::commands::AppState;
use crate::error::CmdError;
use crate::labels::{CONFIG_WRITE, find_repo, orchestration};
use gitoodo_core::orchestration::config::branch_problem;
use gitoodo_core::repo_branches::{missing, target};
use tauri::State;

/// The branch settings of one repository as the settings page shows them.
#[derive(Debug, Clone, serde::Serialize)]
pub struct RepoBranches {
    /// The own target branch; `None` is automatic.
    integration: Option<String>,
    /// The own release branch; `None` is automatic.
    release: Option<String>,
    /// What "automatic" is for the target branch now: the forge's default branch. `None` when
    /// the forge names none or did not answer.
    detected: Option<String>,
    /// The set target branch the forge does not have; the default branch is used instead.
    target_missing: Option<String>,
    /// The set release branch the forge does not have.
    release_missing: Option<String>,
    /// Set when the forge could not confirm the branch settings.
    #[serde(skip_serializing_if = "Option::is_none")]
    branch_check_failed: Option<bool>,
}

/// The stored settings alone, the reply of [`set_repo_branches`].
#[derive(Debug, Clone, serde::Serialize)]
pub struct OwnBranches {
    integration: Option<String>,
    release: Option<String>,
}

fn view(
    config: &gitoodo_core::orchestration::config::Config,
    account: &str,
    repo: &str,
) -> OwnBranches {
    let (integration, release) = config.branch_settings_for(account, repo);
    OwnBranches {
        integration,
        release,
    }
}

/// The repository's own branch settings with the detected target branch.
#[tauri::command]
pub async fn repo_branches(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    account: String,
    repo: String,
) -> Result<RepoBranches, CmdError> {
    let OwnBranches {
        integration,
        release,
    } = view(&orchestration(&state)?, &account, &repo);
    let adapter = adapter_of(&accounts, &state, &account)?;
    let found = find_repo(adapter.as_ref(), &repo).await?;
    // Without a setting the target is the default branch: that is what "automatic" shows.
    let detected = target(adapter.as_ref(), &found, None).await;
    // A set branch that is gone must show: work would otherwise go elsewhere without notice.
    let gone = missing(
        adapter.as_ref(),
        &found,
        integration.as_deref(),
        release.as_deref(),
    )
    .await;
    let branch_check_failed = (detected.is_err() || gone.is_err()).then_some(true);
    let gone = gone.unwrap_or_default();
    Ok(RepoBranches {
        integration,
        release,
        detected: detected.unwrap_or_default(),
        target_missing: gone.target,
        release_missing: gone.release,
        branch_check_failed,
    })
}

/// Stores the repository's target and release branch; a blank name or `None` is automatic. A
/// name git would refuse is turned down before anything is stored.
#[tauri::command]
pub fn set_repo_branches(
    state: State<'_, AppState>,
    account: String,
    repo: String,
    integration: Option<String>,
    release: Option<String>,
) -> Result<OwnBranches, CmdError> {
    for name in [&integration, &release].into_iter().flatten() {
        let name = name.trim();
        if !name.is_empty() && branch_problem(name).is_some() {
            return Err(CmdError::InvalidAnswer(format!("branch name: {name}")));
        }
    }
    let _guard = CONFIG_WRITE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut config = orchestration(&state)?;
    config.set_branch_settings(&account, &repo, integration.as_deref(), release.as_deref());
    config.save(state.dir()).map_err(CmdError::Store)?;
    Ok(view(&config, &account, &repo))
}
