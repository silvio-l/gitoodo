//! The repository approval policy in the repository settings and setup assistant (#2135): read
//! from the target branch with a starter example in observation mode, live-parsed preview with
//! exact line errors, and proposed as a pull request (since only the target branch counts).

use crate::accounts::{Accounts, map_forge};
use crate::answer::adapter_of;
use crate::commands::AppState;
use crate::error::CmdError;
use crate::labels::{find_repo, orchestration};
use gitoodo_core::approvals::observe::{self, Report};
use gitoodo_core::approvals::{self, Preview, Proposal, View};
use gitoodo_core::merge_block::pull_url;
use gitoodo_core::paths;
use gitoodo_core::store::AccountConfig;
use tauri::State;

/// The approval policy of `repo` on its target branch, with a starter example. Read only.
#[tauri::command]
pub async fn approval_policy(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    account: String,
    repo: String,
) -> Result<View, CmdError> {
    let config = orchestration(&state)?;
    let integration = gitoodo_core::repo_branches::configured_integration(&config, &account, &repo);
    let adapter = adapter_of(&accounts, &state, &account)?;
    let found = find_repo(adapter.as_ref(), &repo).await?;
    approvals::view(adapter.as_ref(), &found, integration)
        .await
        .map_err(map_forge)
}

/// What Gitoodo reads from `text` (valid policy or line-numbered parse errors) with its gaps
/// (#2372). With `account` and `repo`, the gaps know Gitoodo's own login and the teams the text
/// names; when those cannot be read, the preview is the one without network.
#[tauri::command]
pub async fn approval_policy_preview(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    text: String,
    account: Option<String>,
    repo: Option<String>,
) -> Result<Preview, CmdError> {
    let (Some(account), Some(repo)) = (account, repo) else {
        return Ok(approvals::preview(&text));
    };
    let Ok(adapter) = adapter_of(&accounts, &state, &account) else {
        return Ok(approvals::preview(&text));
    };
    let Ok(found) = find_repo(adapter.as_ref(), &repo).await else {
        return Ok(approvals::preview(&text));
    };
    Ok(approvals::preview_for(adapter.as_ref(), &found, &text).await)
}

/// The observation report of `repo` (#2388): over the last 30 days, how often the observed
/// policy's decision matched what happened, with the deviating pull requests. Read from the
/// service's state; a forge that cannot be reached only leaves the links empty.
#[tauri::command]
pub async fn approval_observation(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    account: String,
    repo: String,
) -> Result<Report, CmdError> {
    let config: AccountConfig = state
        .snapshot()
        .accounts
        .into_iter()
        .find(|a| a.id == account)
        .ok_or(CmdError::UnknownAccount)?;
    let html_url = match accounts.adapter(&config) {
        Ok(adapter) => find_repo(adapter.as_ref(), &repo)
            .await
            .map(|found| found.html_url)
            .unwrap_or_default(),
        Err(_) => String::new(),
    };
    let dir = paths::state_dir().map_err(|err| CmdError::Store(err.to_string()))?;
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    Ok(observe::report(
        &dir,
        &format!("{account}/{repo}"),
        now,
        |pull| {
            if html_url.is_empty() {
                String::new()
            } else {
                pull_url(config.kind, &html_url, pull)
            }
        },
    ))
}

/// Proposes `text` as `.gitoodo/approvals.yml` of `repo`: a pull request into its default
/// branch, in the repository's forge language. An enforcing policy with gaps goes only with
/// `gaps_confirmed` (#2372).
#[tauri::command]
pub async fn propose_approval_policy(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    account: String,
    repo: String,
    text: String,
    gaps_confirmed: Option<bool>,
) -> Result<Proposal, CmdError> {
    if text.trim().is_empty() {
        return Err(CmdError::InvalidAnswer(
            "the approval policy is empty".into(),
        ));
    }
    let config = orchestration(&state)?;
    let locale = config.forge_locale(&account, &repo, "");
    let integration = gitoodo_core::repo_branches::configured_integration(&config, &account, &repo);
    let adapter = adapter_of(&accounts, &state, &account)?;
    let found = find_repo(adapter.as_ref(), &repo).await?;
    let stamp = time::OffsetDateTime::now_utc().unix_timestamp();
    approvals::propose(
        adapter.as_ref(),
        &found,
        integration,
        &text,
        gaps_confirmed.unwrap_or(false),
        stamp,
        locale,
    )
    .await
    .map_err(map_forge)
}
