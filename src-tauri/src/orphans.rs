//! Orphaned work (#337): issues still labelled `in-progress` that no worker runs for go back into
//! the queue on the user's request. Each issue is read fresh and checked against the
//! dispatcher's running workers first; an issue a worker runs for is never touched. The forge
//! calls and the token stay in the core (`gitoodo_core::orchestration::orphans`).

use crate::accounts::Accounts;
use crate::answer::adapter_of;
use crate::commands::AppState;
use crate::error::CmdError;
use crate::labels::orchestration;
use crate::steering::require_orchestrator;
use crate::sync::SyncHub;
use gitoodo_core::dispatcher_client;
use gitoodo_core::orchestration::dispatch::lease::issue_key;
use gitoodo_core::orchestration::orphans::{self, Reset};
use gitoodo_core::service_rpc::ClientError;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use tauri::State;

/// One issue the user picked.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct OrphanRef {
    pub account: String,
    pub repo: String,
    pub number: u64,
}

/// What happened to one picked issue: `reset` (back in the queue), `unchanged` (already moved
/// on or closed), `running` (a worker runs for it after all, left alone) or `failed`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OrphanResult {
    pub account: String,
    pub repo: String,
    pub number: u64,
    pub outcome: &'static str,
}

impl OrphanResult {
    fn of(item: &OrphanRef, outcome: &'static str) -> Self {
        Self {
            account: item.account.clone(),
            repo: item.repo.clone(),
            number: item.number,
            outcome,
        }
    }
}

/// The issue keys the dispatcher runs workers for (here and on satellites). No dispatcher means
/// no worker runs; an answer that cannot be read refuses the whole request, so nothing is reset
/// on a guess.
async fn running_keys() -> Result<HashSet<String>, CmdError> {
    let Ok(socket) = gitoodo_core::dispatcher_rpc::socket_path() else {
        return Ok(HashSet::new());
    };
    match dispatcher_client::list_workers(&socket).await {
        Ok(workers) => Ok(workers.into_iter().map(|w| w.issue).collect()),
        Err(ClientError::Unreachable(_)) => Ok(HashSet::new()),
        Err(ClientError::Protocol(e)) => Err(CmdError::Steering {
            reason: "dispatcher_unclear",
            message: e.to_string(),
        }),
    }
}

/// Puts the picked orphaned issues back into the queue: `in-progress` goes, `ready` comes. One
/// failing issue or account never stops the others (docs/robustness.md); each gets its outcome.
#[tauri::command]
pub async fn reset_orphans(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    hub: State<'_, SyncHub>,
    items: Vec<OrphanRef>,
) -> Result<Vec<OrphanResult>, CmdError> {
    require_orchestrator(state.snapshot().app_mode)?;
    // The showcase's issues are not real: every pick is acknowledged and nothing is written.
    #[cfg(feature = "test-access")]
    if crate::test_showcase::current().is_some() {
        return Ok(items.iter().map(|i| OrphanResult::of(i, "reset")).collect());
    }
    let profile = orchestration(&state)?.profile;
    let running = running_keys().await?;
    let mut by_account: BTreeMap<String, Vec<OrphanRef>> = BTreeMap::new();
    for item in items {
        by_account
            .entry(item.account.clone())
            .or_default()
            .push(item);
    }
    let mut out = Vec::new();
    for (account, picked) in by_account {
        let repos = match adapter_of(&accounts, &state, &account) {
            Ok(adapter) => match adapter.list_repos().await {
                Ok(repos) => Some((adapter, repos)),
                Err(err) => {
                    tracing::warn!(event = "orphans.account_failed", account = %account, error = %err, "orphaned issues not reset");
                    None
                }
            },
            Err(_) => None,
        };
        let Some((adapter, repos)) = repos else {
            out.extend(picked.iter().map(|i| OrphanResult::of(i, "failed")));
            continue;
        };
        let mut changed = false;
        for item in &picked {
            if running.contains(&issue_key(&item.account, &item.repo, item.number)) {
                out.push(OrphanResult::of(item, "running"));
                continue;
            }
            let Some(repo) = repos.iter().find(|r| r.full_name == item.repo) else {
                out.push(OrphanResult::of(item, "failed"));
                continue;
            };
            let outcome = match orphans::reset(adapter.as_ref(), repo, item.number, &profile).await
            {
                Ok(Reset::Done) => {
                    changed = true;
                    tracing::info!(event = "orphans.reset", repo = %item.repo, issue = item.number, "orphaned issue back in the queue");
                    "reset"
                }
                Ok(Reset::Unchanged) => "unchanged",
                Err(err) => {
                    tracing::warn!(event = "orphans.reset_failed", repo = %item.repo, issue = item.number, error = %err, "orphaned issue not reset");
                    "failed"
                }
            };
            out.push(OrphanResult::of(item, outcome));
        }
        if changed {
            hub.changed(&account).await;
        }
    }
    Ok(out)
}
