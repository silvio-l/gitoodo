//! Release assignment rules per repository from the app (#1143): read, check and store a
//! repository's rules, offer the templates, and list, approve or dismiss the suggestions of
//! suggesting rules. No view uses these yet; the release settings come with the repository
//! settings page.

use crate::accounts::Accounts;
use crate::answer::adapter_of;
use crate::commands::AppState;
use crate::error::CmdError;
use crate::labels::{CONFIG_WRITE, orchestration};
use crate::sync::SyncHub;
use gitoodo_core::orchestration::assignment::{
    self, Approved, AssignmentRule, RepoSuggestions, RuleProblem,
};
use std::path::PathBuf;
use tauri::State;

fn state_dir() -> Result<PathBuf, CmdError> {
    gitoodo_core::paths::state_dir().map_err(|err| CmdError::Store(err.to_string()))
}

/// The classifier's read model shows the old release until its next poll; ask for one now.
async fn repoll(hub: &SyncHub, account: &str) {
    hub.changed(account).await;
}

/// The rules of `repo` in effect, and whether they are the defaults.
#[derive(serde::Serialize)]
pub struct ReleaseRules {
    pub rules: Vec<AssignmentRule>,
    pub defaults: bool,
}

/// Result of storing rules: stored (as now in effect, with warnings such as a named release
/// that is not open on the forge) or refused.
#[derive(serde::Serialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum ReleaseRulesSave {
    Saved {
        rules: Vec<AssignmentRule>,
        warnings: Vec<RuleProblem>,
    },
    Invalid {
        problems: Vec<RuleProblem>,
    },
}

/// The assignment rules of `repo` (the defaults when it has none of its own).
#[tauri::command]
pub fn release_rules(
    state: State<'_, AppState>,
    account: String,
    repo: String,
) -> Result<ReleaseRules, CmdError> {
    let config = orchestration(&state)?;
    let own = config
        .repo(&account, &repo)
        .is_some_and(|r| r.release_rules.is_some());
    Ok(ReleaseRules {
        rules: config.release_rules(&account, &repo),
        defaults: !own,
    })
}

/// The problems of `rules`, empty when they can be stored. Changes nothing.
#[tauri::command]
pub fn release_rules_validate(rules: Vec<AssignmentRule>) -> Vec<RuleProblem> {
    assignment::validate(&rules)
}

/// The templates a new rule can start from.
#[tauri::command]
pub fn release_rule_templates() -> Vec<AssignmentRule> {
    assignment::templates()
}

/// Stores the rules of `repo`; `None` goes back to the defaults. A named release that is not
/// open on the forge is a warning, not a refusal; a forge that cannot be read leaves no warning.
#[tauri::command]
pub async fn set_release_rules(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    account: String,
    repo: String,
    rules: Option<Vec<AssignmentRule>>,
) -> Result<ReleaseRulesSave, CmdError> {
    let effective = {
        let _guard = CONFIG_WRITE
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut stored = orchestration(&state)?;
        if let Err(problems) = stored.set_release_rules(&account, &repo, rules) {
            return Ok(ReleaseRulesSave::Invalid { problems });
        }
        stored.save(state.dir()).map_err(CmdError::Store)?;
        stored.release_rules(&account, &repo)
    };
    let adapter = adapter_of(&accounts, &state, &account)?;
    let warnings = assignment::release_warnings(adapter.as_ref(), &repo, &effective)
        .await
        .unwrap_or_default();
    // The classifier applies the rules with its next poll: that poll starts now.
    crate::service_access::nudge_classifier();
    Ok(ReleaseRulesSave::Saved {
        rules: effective,
        warnings,
    })
}

/// The waiting suggestions, narrowed to `account` and `repo` when given.
#[tauri::command]
pub fn release_suggestions(
    account: Option<String>,
    repo: Option<String>,
) -> Result<Vec<RepoSuggestions>, CmdError> {
    Ok(assignment::suggestions(
        &state_dir()?,
        account.as_deref(),
        repo.as_deref(),
    ))
}

/// Approves the suggestion for `issue`: writes its release. `None` when the issue is in a
/// release meanwhile (the suggestion is dropped).
#[tauri::command]
pub async fn release_suggestion_approve(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    hub: State<'_, SyncHub>,
    account: String,
    repo: String,
    issue: u64,
) -> Result<Option<Approved>, CmdError> {
    let config = orchestration(&state)?;
    let adapter = adapter_of(&accounts, &state, &account)?;
    let approved = assignment::approve(
        adapter.as_ref(),
        &config.profile,
        &state_dir()?,
        &account,
        &repo,
        issue,
        &config.version_config(&account, &repo).tag_prefix,
    )
    .await?;
    if approved.is_some() {
        repoll(&hub, &account).await;
    }
    Ok(approved)
}

/// Dismisses the suggestion for `issue`: no rule puts it into that release again.
#[tauri::command]
pub fn release_suggestion_dismiss(
    account: String,
    repo: String,
    issue: u64,
) -> Result<(), CmdError> {
    assignment::dismiss(
        &state_dir()?,
        &account,
        &repo,
        issue,
        time::OffsetDateTime::now_utc(),
    )?;
    Ok(())
}
