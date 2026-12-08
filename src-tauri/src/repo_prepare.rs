//! Prepares a repository on the forge once the autopilot is switched on there (#380): the
//! separate worker account gets write access and the repository gets Gitoodo's labels, both from
//! the user's own account and only for that repository. What that account may not do is named
//! (no admin rights for the access, no write access for the labels). The steps and every forge
//! call live in `gitoodo_core::orchestration::prepare`; tokens stay in the core and the system
//! store.

use crate::accounts::{Accounts, map_forge};
use crate::answer::adapter_of;
use crate::commands::AppState;
use crate::error::CmdError;
use crate::labels::{find_repo, orchestration};
use crate::sync::SyncHub;
use gitoodo_core::forge::http::Secret;
use gitoodo_core::forge::worker_setup::{Provisioner, RepoResult, RepoStatus};
use gitoodo_core::model::ForgeKind;
use gitoodo_core::orchestration::acting::write_account;
use gitoodo_core::orchestration::prepare::{self, Labels, OwnerGrant, Prepared, WorkerAccess};
use gitoodo_core::store::AccountConfig;
use tauri::State;

/// The way `person` (the user's own account) gives `worker` access. On GitHub the worker's own
/// token accepts the invitation; without it the invitation is left to the user.
pub(crate) fn owner_grant(
    accounts: &Accounts,
    person: &AccountConfig,
    worker: &AccountConfig,
) -> Result<OwnerGrant, CmdError> {
    let token = accounts.token(person).map_err(CmdError::Keychain)?;
    let owner =
        Provisioner::new(person.kind, &person.base_url, token.expose()).map_err(map_forge)?;
    let worker_token = if worker.kind == ForgeKind::GitHub {
        accounts.token(worker).ok().map(|t| Secret::new(t.expose()))
    } else {
        None
    };
    Ok(OwnerGrant {
        kind: person.kind,
        base_url: person.base_url.clone(),
        owner,
        worker_token,
    })
}

/// The access outcome in the shape of a grant result for `repo` (the "Grant access" button).
pub(crate) fn as_result(repo: &str, access: &WorkerAccess) -> RepoResult {
    let (status, detail) = match access {
        WorkerAccess::Own | WorkerAccess::Present { .. } => (RepoStatus::Unchanged, "write"),
        WorkerAccess::Granted { .. } => (RepoStatus::Done, "write"),
        WorkerAccess::NoAdmin { .. } => (RepoStatus::Manual, "no_admin"),
        WorkerAccess::Manual { detail, .. } => (RepoStatus::Manual, detail.as_str()),
        WorkerAccess::Failed { reason, .. } => (RepoStatus::Failed, reason.as_str()),
    };
    RepoResult {
        repo: repo.to_owned(),
        status,
        detail: Some(detail.to_owned()),
    }
}

/// Gives the worker account `worker` access to `repo` (full name), listed by the user's own
/// account `person`, unless it can write there already; admin rights are checked first.
pub(crate) async fn worker_access(
    accounts: &Accounts,
    state: &AppState,
    person: &AccountConfig,
    worker: &AccountConfig,
    repo: &str,
) -> Result<WorkerAccess, CmdError> {
    let adapter = adapter_of(accounts, state, &person.id)?;
    let found = find_repo(adapter.as_ref(), repo).await?;
    let grant = owner_grant(accounts, person, worker)?;
    Ok(prepare::worker_access(adapter.as_ref(), &found, Some((&worker.login, &grant))).await)
}

const fn access_kind(access: &WorkerAccess) -> &'static str {
    match access {
        WorkerAccess::Own => "own",
        WorkerAccess::Present { .. } => "present",
        WorkerAccess::Granted { .. } => "granted",
        WorkerAccess::NoAdmin { .. } => "no_admin",
        WorkerAccess::Manual { .. } => "manual",
        WorkerAccess::Failed { .. } => "failed",
    }
}

const fn labels_kind(labels: &Labels) -> &'static str {
    match labels {
        Labels::Present => "present",
        Labels::Created { .. } => "created",
        Labels::NoRight { .. } => "no_right",
        Labels::Failed { .. } => "failed",
    }
}

/// Prepares `repo` of the user's own `account` after the autopilot was switched on there (or
/// paused, which writes too): the worker account's access and the labels. Refused for a repo
/// that is only read, so nothing is written where the user did not switch it on.
#[tauri::command]
pub async fn prepare_repo(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    hub: State<'_, SyncHub>,
    account: String,
    repo: String,
) -> Result<Prepared, CmdError> {
    let config = orchestration(&state)?;
    if !config
        .states(&account)
        .get(&repo)
        .is_some_and(|s| s.writes())
    {
        return Err(CmdError::Store(
            "the autopilot is not switched on in this repository".into(),
        ));
    }
    let all = state.snapshot().accounts;
    let person = all
        .iter()
        .find(|a| a.id == account)
        .ok_or(CmdError::UnknownAccount)?;
    let worker = write_account(&config, &all, &account).filter(|w| w.id != account);
    let access = match worker {
        Some(worker) => worker_access(&accounts, &state, person, worker, &repo).await?,
        None => WorkerAccess::Own,
    };
    let adapter = adapter_of(&accounts, &state, &account)?;
    let found = find_repo(adapter.as_ref(), &repo).await?;
    let labels = prepare::labels(adapter.as_ref(), &found, &config.profile).await;
    tracing::info!(
        event = "repo_prepared",
        host = gitoodo_core::logging::host_of(&person.base_url),
        forge = person.kind.log_name(),
        access = access_kind(&access),
        labels = labels_kind(&labels),
        "repository prepared for the autopilot"
    );
    if let Labels::Failed { reason, .. } = &labels {
        tracing::warn!(event = "repo_labels_failed", reason = %reason, "labels not created");
    }
    if matches!(access, WorkerAccess::Granted { .. }) || matches!(labels, Labels::Created { .. }) {
        hub.changed(&account).await;
    }
    Ok(Prepared { access, labels })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_grant_button_learns_why_access_was_not_given() {
        let login = || "bot".to_owned();
        let cases = [
            (
                WorkerAccess::Granted { login: login() },
                RepoStatus::Done,
                "write",
            ),
            (
                WorkerAccess::Present { login: login() },
                RepoStatus::Unchanged,
                "write",
            ),
            (
                WorkerAccess::NoAdmin { login: login() },
                RepoStatus::Manual,
                "no_admin",
            ),
            (
                WorkerAccess::Manual {
                    login: login(),
                    detail: "accept_invitation".into(),
                },
                RepoStatus::Manual,
                "accept_invitation",
            ),
            (
                WorkerAccess::Failed {
                    login: login(),
                    reason: "forbidden".into(),
                },
                RepoStatus::Failed,
                "forbidden",
            ),
        ];
        for (access, status, detail) in cases {
            let result = as_result("o/r", &access);
            assert_eq!(result.repo, "o/r");
            assert_eq!(result.status, status);
            assert_eq!(result.detail.as_deref(), Some(detail));
        }
    }
}
