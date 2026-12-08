//! Repository readiness commands (#380): the checklist of one repo's forge settings against the
//! recommended profile, and one fix per call. The judgement lives in `gitoodo_core::readiness`;
//! tokens stay in the core and never reach the frontend.

use crate::accounts::{Accounts, map_forge};
use crate::answer::adapter_of;
use crate::commands::AppState;
use crate::error::CmdError;
use crate::labels::orchestration;
use gitoodo_core::orchestration::acting::write_account;
use gitoodo_core::readiness::{self, Item, ItemId, ReadinessError, ReadinessProfile};
use tauri::State;

/// The profile for repos added under `account`; the merge account is the one the orchestrator
/// writes with there (the worker account, else `account` itself, #942), and `account` itself
/// must be allowed to merge as well, since the person's own sessions merge with it (#2528). Read on every call, so a
/// changed review mode shows on the next read (#2387).
fn profile_of(state: &AppState, account: &str, repo: &str) -> Result<ReadinessProfile, CmdError> {
    let config = orchestration(state)?;
    let accounts = state.snapshot().accounts;
    let merge_login = write_account(&config, &accounts, account)
        .map(|a| a.login.clone())
        .filter(|login| !login.is_empty());
    // The person's own sessions merge with the account the repo was added under (#2528).
    let own_login = accounts
        .iter()
        .find(|a| a.id == account)
        .map(|a| a.login.clone())
        .filter(|login| !login.is_empty());
    Ok(ReadinessProfile {
        // The repository's own target branch; empty follows the forge's default (#2714).
        base_branch: gitoodo_core::repo_branches::configured_integration(&config, account, repo)
            .map(str::to_owned)
            .unwrap_or_default(),
        merge_method: config.dispatch.merge_method,
        labels: config.profile.catalog(),
        merge_login,
        own_login,
        review_required: config.pr_review_for(account, repo).mode
            == gitoodo_core::pr_review::Mode::Require,
        runner_label: config.dispatch.runner_label(),
    })
}

fn kind_of(state: &AppState, account: &str) -> Result<gitoodo_core::model::ForgeKind, CmdError> {
    state
        .snapshot()
        .accounts
        .into_iter()
        .find(|a| a.id == account)
        .map(|a| a.kind)
        .ok_or(CmdError::UnknownAccount)
}

/// The readiness checklist of `repo` (full name) on `account`.
#[tauri::command]
pub async fn repo_readiness(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    account: String,
    repo: String,
) -> Result<Vec<Item>, CmdError> {
    let adapter = adapter_of(&accounts, &state, &account)?;
    let kind = kind_of(&state, &account)?;
    let profile = profile_of(&state, &account, &repo)?;
    #[cfg(feature = "test-access")]
    tokio::time::sleep(crate::test_access::readiness_delay()).await;
    #[cfg(feature = "test-access")]
    if crate::test_access::readiness_fails() {
        return Err(CmdError::ForgeUnreachable);
    }
    readiness::check(adapter.as_ref(), kind, &repo, &profile)
        .await
        .map_err(map_forge)
}

/// Applies the change of one checklist item and returns the checklist read again.
#[tauri::command]
pub async fn repo_readiness_fix(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    account: String,
    repo: String,
    item: ItemId,
) -> Result<Vec<Item>, CmdError> {
    let adapter = adapter_of(&accounts, &state, &account)?;
    let kind = kind_of(&state, &account)?;
    let profile = profile_of(&state, &account, &repo)?;
    readiness::fix(adapter.as_ref(), kind, &repo, item, &profile)
        .await
        .map_err(|err| match err {
            ReadinessError::Forge(err) => map_forge(err),
            ReadinessError::NotFixable => CmdError::ForgeFailure(err.to_string()),
        })
}
