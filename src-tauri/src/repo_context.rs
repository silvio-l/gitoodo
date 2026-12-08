//! The context optimisation in a repository's settings (#2241): its switch, its context files'
//! token count with the last run, a run on request, and the proposed changes of its local context
//! files to accept or discard (#2546), and the merge of duplicate ones (#2547). Everything is decided in
//! `gitoodo_core::repo_context`; the forge is read through the core with the keychain token.

use gitoodo_core::memory::Store;
use gitoodo_core::orchestration::config::RepoOptions;
use gitoodo_core::repo_context::proposals::{self, ProposalError};
use gitoodo_core::repo_context::{job, merges, pass};
use serde::Serialize;
use tauri::State;

use crate::accounts::Accounts;
use crate::commands::AppState;
use crate::error::CmdError;
use crate::labels::{CONFIG_WRITE, orchestration};

fn state_dir() -> Result<std::path::PathBuf, CmdError> {
    gitoodo_core::paths::state_dir().map_err(|e| CmdError::Store(e.to_string()))
}

/// Stores whether the context optimisation curates the repo (on by default).
#[tauri::command]
pub fn set_repo_context_optimization(
    state: State<'_, AppState>,
    account: String,
    repo: String,
    on: bool,
) -> Result<RepoOptions, CmdError> {
    let _guard = CONFIG_WRITE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut config = orchestration(&state)?;
    config.set_context_optimization(&account, &repo, on);
    config.save(state.dir()).map_err(CmdError::Store)?;
    Ok(config.repo_options(&account, &repo))
}

/// The repo's context: its switch, the token count of its context files (measured on the forge
/// first with `refresh`), the waiting notes and the last run.
#[tauri::command]
pub async fn repo_context(
    state: State<'_, AppState>,
    accounts: State<'_, Accounts>,
    account: String,
    repo: String,
    refresh: bool,
) -> Result<pass::View, CmdError> {
    let config = orchestration(&state)?;
    let enabled = config.context_optimization(&account, &repo);
    let integration = gitoodo_core::repo_branches::configured_integration(&config, &account, &repo);
    let adapter = if refresh {
        Some(crate::answer::adapter_of(&accounts, &state, &account)?)
    } else {
        None
    };
    let mut store = Store::open_in(state.dir()).map_err(|e| CmdError::Store(e.to_string()))?;
    pass::view(
        &mut store,
        &state_dir()?,
        (&account, &repo),
        enabled,
        adapter.as_deref(),
        integration,
    )
    .await
    .map_err(CmdError::Store)
}

/// Asks for a run of the repo's context optimisation now (through the usage gate; never while
/// its context pull request is open).
#[tauri::command]
pub fn request_repo_context(
    state: State<'_, AppState>,
    account: String,
    repo: String,
) -> Result<(), CmdError> {
    job::request(state.dir(), &state_dir()?, &account, &repo).map_err(CmdError::Store)
}

/// What became of a proposal a person accepted or discarded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum Decided {
    /// Accepted: the file has the proposed content; its former content is kept at `backup`.
    Accepted { backup: String },
    /// Discarded: the file stays as it is.
    Discarded,
    /// The file changed since the proposal (or is gone): nothing was written, the proposal stays.
    Stale,
    /// The proposal is gone (decided already, or replaced by a newer one).
    Missing,
}

/// The proposal `id` when it is one of `repo` of `account`.
fn own(
    state_dir: &std::path::Path,
    account: &str,
    repo: &str,
    id: &str,
) -> Result<Option<proposals::Proposal>, CmdError> {
    match proposals::get(state_dir, id) {
        Ok(proposal) if proposal.belongs_to(account, repo) => Ok(Some(proposal)),
        Ok(_) | Err(ProposalError::Missing(_)) => Ok(None),
        Err(e) => Err(CmdError::Store(e.to_string())),
    }
}

fn decided(result: Result<Decided, ProposalError>) -> Result<Decided, CmdError> {
    match result {
        Ok(done) => Ok(done),
        Err(ProposalError::Stale { .. }) => Ok(Decided::Stale),
        Err(ProposalError::Missing(_)) => Ok(Decided::Missing),
        Err(e @ ProposalError::Io(_)) => Err(CmdError::Store(e.to_string())),
    }
}

/// Accepts the proposed change `id` of one of the repo's local context files: keeps a backup in
/// the state folder, then writes the file (only while it is unchanged since the proposal).
#[tauri::command]
pub fn accept_context_proposal(
    account: String,
    repo: String,
    id: String,
) -> Result<Decided, CmdError> {
    let dir = state_dir()?;
    if own(&dir, &account, &repo, &id)?.is_none() {
        return Ok(Decided::Missing);
    }
    decided(
        proposals::accept(&dir, &id, jiff::Timestamp::now()).map(|backup| Decided::Accepted {
            backup: backup.display().to_string(),
        }),
    )
}

/// Discards the proposed change `id` of one of the repo's local context files; writes nothing.
#[tauri::command]
pub fn discard_context_proposal(
    account: String,
    repo: String,
    id: String,
) -> Result<Decided, CmdError> {
    let dir = state_dir()?;
    if own(&dir, &account, &repo, &id)?.is_none() {
        return Ok(Decided::Missing);
    }
    decided(proposals::discard(&dir, &id).map(|()| Decided::Discarded))
}

/// The merge proposal `id` when it is one of `repo` of `account`.
fn own_merge(
    state_dir: &std::path::Path,
    account: &str,
    repo: &str,
    id: &str,
) -> Result<Option<merges::Merge>, CmdError> {
    match merges::get(state_dir, id) {
        Ok(merge) if merge.belongs_to(account, repo) => Ok(Some(merge)),
        Ok(_) | Err(ProposalError::Missing(_)) => Ok(None),
        Err(e) => Err(CmdError::Store(e.to_string())),
    }
}

/// The folder of the backups `backups`, for the notice after a merge.
fn backup_folder(backups: &[std::path::PathBuf]) -> String {
    backups
        .first()
        .and_then(|b| b.parent())
        .map(|f| f.display().to_string())
        .unwrap_or_default()
}

/// Merges the repo's duplicate local context files of proposal `id` (#2547): backs every file up
/// in the state folder, keeps `source` and turns the others into a reference to it (a symlink, on
/// Windows a reference file). `backup` names the backups' folder.
#[tauri::command]
pub fn accept_context_merge(
    account: String,
    repo: String,
    id: String,
    source: String,
) -> Result<Decided, CmdError> {
    let dir = state_dir()?;
    if own_merge(&dir, &account, &repo, &id)?.is_none() {
        return Ok(Decided::Missing);
    }
    decided(
        merges::accept(
            &dir,
            &id,
            &source,
            jiff::Timestamp::now(),
            merges::Reference::native(),
        )
        .map(|backups| Decided::Accepted {
            backup: backup_folder(&backups),
        }),
    )
}

/// Discards the merge proposal `id` of the repo: writes nothing and keeps its files apart.
#[tauri::command]
pub fn discard_context_merge(
    account: String,
    repo: String,
    id: String,
) -> Result<Decided, CmdError> {
    let dir = state_dir()?;
    if own_merge(&dir, &account, &repo, &id)?.is_none() {
        return Ok(Decided::Missing);
    }
    decided(merges::discard(&dir, &id).map(|()| Decided::Discarded))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_outcome_has_the_shape_the_settings_read() {
        let accepted = serde_json::to_value(Decided::Accepted {
            backup: "/state/context-backups/x".into(),
        })
        .unwrap();
        assert_eq!(
            accepted,
            serde_json::json!({"outcome": "accepted", "backup": "/state/context-backups/x"})
        );
        for (decided, outcome) in [
            (Decided::Discarded, "discarded"),
            (Decided::Stale, "stale"),
            (Decided::Missing, "missing"),
        ] {
            assert_eq!(
                serde_json::to_value(decided).unwrap(),
                serde_json::json!({ "outcome": outcome })
            );
        }
    }

    #[test]
    fn a_merge_of_another_repository_is_not_found() {
        let state = tempfile::tempdir().unwrap();
        let copy = tempfile::tempdir().unwrap();
        let ok = std::process::Command::new("git")
            .arg("-C")
            .arg(copy.path())
            .args(["init", "-q"])
            .status()
            .unwrap()
            .success();
        assert!(ok);
        std::fs::write(copy.path().join(".gitignore"), "AGENTS.md\nCLAUDE.md\n").unwrap();
        let rules = "- one rule here\n- two rules here\n- three rules here\n";
        std::fs::write(copy.path().join("CLAUDE.md"), rules).unwrap();
        std::fs::write(copy.path().join("AGENTS.md"), rules).unwrap();
        let merge = merges::propose(
            state.path(),
            ("forge", "acme/app"),
            copy.path(),
            jiff::Timestamp::now(),
        )
        .unwrap()
        .unwrap();
        assert!(
            own_merge(state.path(), "forge", "acme/web", &merge.id)
                .unwrap()
                .is_none()
        );
        assert!(
            own_merge(state.path(), "forge", "ACME/app", &merge.id)
                .unwrap()
                .is_some()
        );
        let at = std::path::Path::new("state")
            .join("context-backups")
            .join("x");
        assert_eq!(
            backup_folder(&[at.join("CLAUDE.md"), at.join("AGENTS.md")]),
            at.display().to_string()
        );
    }

    #[test]
    fn a_proposal_of_another_repository_is_not_found() {
        let state = tempfile::tempdir().unwrap();
        let copy = tempfile::tempdir().unwrap();
        let stored = proposals::propose(
            state.path(),
            proposals::Proposal {
                id: String::new(),
                account: "forge".into(),
                repo: "acme/app".into(),
                file: "CLAUDE.md".into(),
                path: copy.path().join("CLAUDE.md"),
                before: String::new(),
                after: "new\n".into(),
                at: "2026-11-30T08:00:00Z".into(),
                tokens_before: 0,
                tokens_after: 1,
                changes: Vec::new(),
            },
            1_700,
        )
        .unwrap();
        assert!(
            own(state.path(), "forge", "acme/web", &stored.id)
                .unwrap()
                .is_none()
        );
        assert!(
            own(state.path(), "forge", "ACME/app", &stored.id)
                .unwrap()
                .is_some()
        );
        assert!(
            own(state.path(), "forge", "acme/app", "../x")
                .unwrap()
                .is_none()
        );
        assert_eq!(
            decided(Err(ProposalError::Stale {
                file: "CLAUDE.md".into()
            }))
            .unwrap(),
            Decided::Stale
        );
    }
}

/// Repository-specific sources that supplement or override the built-in test and CI guidance.
#[tauri::command]
pub async fn repository_instructions(
    state: State<'_, AppState>,
    accounts: State<'_, Accounts>,
    account: String,
    repo: String,
) -> Result<gitoodo_core::repository_instructions::Instructions, CmdError> {
    use gitoodo_core::repository_instructions::{sources, verified_working_copy};

    let config = orchestration(&state)?;
    let integration = gitoodo_core::repo_branches::configured_integration(&config, &account, &repo);
    let adapter = crate::answer::adapter_of(&accounts, &state, &account)?;
    let found = crate::labels::find_repo(adapter.as_ref(), &repo).await?;
    let copy = crate::repo_files::working_copy(&state, Some(&account), &repo).await?;
    let copy = match copy {
        Some(path) => verified_working_copy(adapter.as_ref(), &found, path)
            .await
            .map_err(crate::accounts::map_forge)?,
        None => None,
    };
    sources(adapter.as_ref(), &found, integration, copy.as_ref())
        .await
        .map_err(crate::accounts::map_forge)
}
