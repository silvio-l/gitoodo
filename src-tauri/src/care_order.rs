//! The care order of a person's pull request in the app (#2374, #2378): the pull request view
//! shows whether Gitoodo looks after it and who merges, and lets a person with write access hand
//! it over, choose the merge or withdraw it. The app writes the same labels a person sets on the
//! forge (`care_order::change`), with the account the repository is connected with.

use crate::accounts::{Accounts, map_forge};
use crate::answer::adapter_of;
use crate::commands::AppState;
use crate::error::CmdError;
use crate::labels::{find_repo, orchestration};
use crate::sync::SyncHub;
use gitoodo_core::care_order::{self, CareState, ChangeError, MergeBy, Own};
use gitoodo_core::orchestration::acting::orchestrator_logins;
use gitoodo_core::orchestration::config::Config;
use tauri::State;

/// The orchestrator logins of `account` (its pull requests are worker pull requests).
fn own_logins(state: &AppState, config: &Config, account: &str) -> Vec<String> {
    let settings = state.snapshot();
    settings
        .accounts
        .iter()
        .find(|a| a.id == account)
        .map(|own| orchestrator_logins(config, &settings.accounts, own))
        .unwrap_or_default()
}

/// Where pull request `number` of `repo` stands: its order, why Gitoodo would not take it, and
/// whether the account may change it. Read only.
#[tauri::command]
pub async fn pull_care(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    account: String,
    repo: String,
    number: u64,
) -> Result<CareState, CmdError> {
    let config = orchestration(&state)?;
    let logins = own_logins(&state, &config, &account);
    let own = Own {
        branch_prefix: &config.dispatch.branch_prefix,
        logins: &logins,
    };
    let adapter = adapter_of(&accounts, &state, &account)?;
    let found = find_repo(adapter.as_ref(), &repo).await?;
    let care = care_order::state(adapter.as_ref(), &found, number, &config.profile, own)
        .await
        .map_err(map_forge)?;
    Ok(with_orphan(care, &account, &repo, number))
}

/// `care` with what the dispatcher did with the pull request as an orphaned one (#2604).
fn with_orphan(mut care: CareState, account: &str, repo: &str, number: u64) -> CareState {
    care.orphan = gitoodo_core::paths::state_dir()
        .ok()
        .and_then(|dir| care_order::orphan::Book::load(&dir).mark(account, repo, number));
    care
}

/// Hands pull request `number` over (`want` names who merges) or withdraws it (`want` null) by
/// its labels, then lets the account sync so the lists and the dispatcher see the change.
#[tauri::command]
pub async fn set_pull_care(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    hub: State<'_, SyncHub>,
    account: String,
    repo: String,
    number: u64,
    want: Option<MergeBy>,
) -> Result<CareState, CmdError> {
    let config = orchestration(&state)?;
    let logins = own_logins(&state, &config, &account);
    let own = Own {
        branch_prefix: &config.dispatch.branch_prefix,
        logins: &logins,
    };
    let adapter = adapter_of(&accounts, &state, &account)?;
    let found = find_repo(adapter.as_ref(), &repo).await?;
    let changed = care_order::change(adapter.as_ref(), &found, number, want, &config.profile, own)
        .await
        .map_err(|e| match e {
            ChangeError::Forge(err) => map_forge(err),
            other => CmdError::InvalidAnswer(other.to_string()),
        })?;
    hub.changed(&account).await;
    Ok(with_orphan(changed, &account, &repo, number))
}
