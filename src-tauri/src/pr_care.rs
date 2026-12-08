//! The house rules for looking after pull requests in the repository settings (#2137): read
//! from the target branch with a suggestion from the reported checks, previewed as Gitoodo
//! reads them, and proposed as a pull request, since only the target branch counts.

use crate::accounts::{Accounts, map_forge};
use crate::answer::adapter_of;
use crate::commands::AppState;
use crate::error::CmdError;
use crate::labels::{find_repo, orchestration};
use gitoodo_core::pr_care::{self, HouseRules, Proposal, View};
use tauri::State;

/// The house rules of `repo` as they stand on its target branch, with a suggestion. Read only.
#[tauri::command]
pub async fn house_rules(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    account: String,
    repo: String,
) -> Result<View, CmdError> {
    let config = orchestration(&state)?;
    let integration = gitoodo_core::repo_branches::configured_integration(&config, &account, &repo);
    let adapter = adapter_of(&accounts, &state, &account)?;
    let found = find_repo(adapter.as_ref(), &repo).await?;
    pr_care::view(adapter.as_ref(), &found, integration)
        .await
        .map_err(map_forge)
}

/// What Gitoodo reads from `text`, for the preview while it is edited. No network.
#[tauri::command]
pub fn house_rules_preview(text: String) -> HouseRules {
    pr_care::parse(&text)
}

/// Proposes `text` as the house rules of `repo`: a pull request into its target branch, in the
/// repository's language on the forge.
#[tauri::command]
pub async fn propose_house_rules(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    account: String,
    repo: String,
    text: String,
) -> Result<Proposal, CmdError> {
    if text.trim().is_empty() {
        return Err(CmdError::InvalidAnswer("the house rules are empty".into()));
    }
    let config = orchestration(&state)?;
    let locale = config.forge_locale(&account, &repo, "");
    let integration = gitoodo_core::repo_branches::configured_integration(&config, &account, &repo);
    let adapter = adapter_of(&accounts, &state, &account)?;
    let found = find_repo(adapter.as_ref(), &repo).await?;
    let stamp = time::OffsetDateTime::now_utc().unix_timestamp();
    pr_care::propose(adapter.as_ref(), &found, integration, &text, stamp, locale)
        .await
        .map_err(map_forge)
}
