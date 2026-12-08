//! Steering from the overview (#352): park, stop or restart one worker, boost or unboost an issue
//! in the queue, approve an issue that waits for an approval (#1677), pause or resume a repo.
//! Every command reuses what exists: worker steering goes to the dispatcher over its control
//! socket, the boost and the approval are the forge labels the queue already reads, pause and
//! resume are the repo states of `orchestration.json`. All of it needs
//! orchestrator mode; direct mode has no dispatcher to steer and is refused with `direct_mode`.

use crate::accounts::Accounts;
use crate::answer::adapter_of;
use crate::commands::AppState;
use crate::error::CmdError;
use crate::labels::{CONFIG_WRITE, orchestration};
use crate::sync::SyncHub;
use gitoodo_core::dispatcher_client;
use gitoodo_core::dispatcher_rpc::Request;
use gitoodo_core::labels::{self, LabelChange};
use gitoodo_core::model::IssueKind;
use gitoodo_core::orchestration::catalog;
use gitoodo_core::orchestration::config::{Profile, RepoState, ScoreWeights};
use gitoodo_core::service_rpc::ClientError;
use gitoodo_core::store::settings::AppMode;
use serde::Serialize;
use tauri::State;

/// What a steering command did: the action and what it applied to (an issue key or a repo).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Steered {
    action: &'static str,
    target: String,
}

fn steering(reason: &'static str, message: impl Into<String>) -> CmdError {
    CmdError::Steering {
        reason,
        message: message.into(),
    }
}

/// Steering needs the dispatcher, which only orchestrator mode has.
pub(crate) fn require_orchestrator(mode: AppMode) -> Result<(), CmdError> {
    match mode {
        AppMode::Orchestrator => Ok(()),
        AppMode::Direct => Err(steering(
            "direct_mode",
            "steering needs orchestrator mode; direct mode has no dispatcher",
        )),
    }
}

/// The label change of a boost (`on`) or unboost: the manual label the queue score reads.
fn boost_change(weights: &ScoreWeights, on: bool) -> LabelChange {
    let label = vec![weights.boost_label.clone()];
    if on {
        LabelChange {
            add: label,
            remove: Vec::new(),
        }
    } else {
        LabelChange {
            add: Vec::new(),
            remove: label,
        }
    }
}

/// The label change of an approval (#1677): the repo's `ready` label, which the intake and the
/// read model count as a trusted person's yes ("a `ready` label already on the issue counts as
/// approved", spec 5.3), the same as setting it by hand on the forge.
fn approve_change(profile: &Profile) -> LabelChange {
    LabelChange {
        add: vec![profile.name(catalog::READY).to_owned()],
        remove: Vec::new(),
    }
}

/// The state a repo takes when paused (`pause`) or resumed. Pausing applies to an active repo,
/// resuming to a paused one; the same request twice is not an error.
fn repo_target(current: RepoState, pause: bool) -> Result<RepoState, CmdError> {
    let (from, to) = if pause {
        (RepoState::Active, RepoState::Paused)
    } else {
        (RepoState::Paused, RepoState::Active)
    };
    if current == from || current == to {
        Ok(to)
    } else {
        Err(steering(
            "invalid_state",
            format!(
                "a repo that is {current:?} cannot be {}",
                if pause { "paused" } else { "resumed" }
            ),
        ))
    }
}

pub(crate) async fn worker(
    state: &AppState,
    request: Request,
    action: &'static str,
    issue: String,
) -> Result<Steered, CmdError> {
    require_orchestrator(state.snapshot().app_mode)?;
    // The showcase's workers are simulated (#915): steering changes what its dispatcher lists.
    #[cfg(feature = "test-access")]
    if crate::test_showcase::current().is_some() {
        return crate::test_showcase_dispatcher::steer(&request)
            .map(|()| Steered {
                action,
                target: issue,
            })
            .map_err(|e| steering("refused", e));
    }
    let socket = gitoodo_core::dispatcher_rpc::socket_path()
        .map_err(|e| steering("dispatcher_offline", e))?;
    match dispatcher_client::steer(&socket, &request).await {
        Ok(()) => Ok(Steered {
            action,
            target: issue,
        }),
        Err(ClientError::Unreachable(_)) => Err(steering(
            "dispatcher_offline",
            "the dispatcher is not running",
        )),
        // A half line a human left in the worker's terminal (#883) has its own reason, so the app
        // can say what to do.
        Err(ClientError::Protocol(e))
            if e.to_string()
                .contains(gitoodo_core::dispatcher_rpc::HALF_TYPED) =>
        {
            Err(steering("half_typed", e.to_string()))
        }
        // The dispatcher's own refusal (no running worker, ...) travels as the message.
        Err(ClientError::Protocol(e)) => Err(steering("refused", e.to_string())),
    }
}

/// Parks the worker of `issue` (`<account>/<owner>/<repo>#<n>`): it ends without a restart and
/// keeps its lease, as for a question to a human.
#[tauri::command]
pub async fn park_worker(state: State<'_, AppState>, issue: String) -> Result<Steered, CmdError> {
    let request = Request::Park {
        issue: issue.clone(),
    };
    worker(&state, request, "park", issue).await
}

/// Stops the worker of `issue` for good: no restart, lease released, issue flagged for a human.
#[tauri::command]
pub async fn stop_worker(state: State<'_, AppState>, issue: String) -> Result<Steered, CmdError> {
    let request = Request::Stop {
        issue: issue.clone(),
    };
    worker(&state, request, "stop", issue).await
}

/// Sends an instruction into the terminal of the worker of `issue` (#883): one line, then Enter,
/// without taking the session over and without a forge comment. Refused with `half_typed` while
/// a human left unsent text in the worker's input line, with `invalid_instruction` when the text
/// is empty or too long.
#[tauri::command]
pub async fn instruct_worker(
    state: State<'_, AppState>,
    issue: String,
    text: String,
) -> Result<Steered, CmdError> {
    if gitoodo_core::dispatcher_rpc::instruction_line(&text).is_none() {
        return Err(steering(
            "invalid_instruction",
            format!(
                "an instruction needs 1 to {} characters",
                gitoodo_core::dispatcher_rpc::MAX_INSTRUCTION
            ),
        ));
    }
    let request = Request::Instruct {
        issue: issue.clone(),
        text,
    };
    worker(&state, request, "instruct", issue).await
}

/// Pauses the worker of `issue` softly (#884): the agent finishes its step and waits; the
/// dispatcher keeps its lease and does not count the quiet as a hang.
#[tauri::command]
pub async fn hold_worker(state: State<'_, AppState>, issue: String) -> Result<Steered, CmdError> {
    let request = Request::Hold {
        issue: issue.clone(),
    };
    worker(&state, request, "hold", issue).await
}

/// Ends the soft pause of the worker of `issue` (#884): the agent carries on.
#[tauri::command]
pub async fn unhold_worker(state: State<'_, AppState>, issue: String) -> Result<Steered, CmdError> {
    let request = Request::Resume {
        issue: issue.clone(),
    };
    worker(&state, request, "unhold", issue).await
}

/// Cancels the worker of `issue` (#884): the session ends and the issue goes back into the
/// queue, without a flag for a human.
#[tauri::command]
pub async fn cancel_worker(state: State<'_, AppState>, issue: String) -> Result<Steered, CmdError> {
    let request = Request::Cancel {
        issue: issue.clone(),
    };
    worker(&state, request, "cancel", issue).await
}

/// Restarts the worker of `issue` in its worktree.
#[tauri::command]
pub async fn restart_worker(
    state: State<'_, AppState>,
    issue: String,
) -> Result<Steered, CmdError> {
    let request = Request::Restart {
        issue: issue.clone(),
    };
    worker(&state, request, "restart", issue).await
}

async fn boost(
    accounts: &Accounts,
    state: &AppState,
    hub: &SyncHub,
    target: (String, String, u64, IssueKind),
    on: bool,
) -> Result<Steered, CmdError> {
    require_orchestrator(state.snapshot().app_mode)?;
    let (account, repo, number, kind) = target;
    let change = boost_change(&orchestration(state)?.score, on);
    let adapter = adapter_of(accounts, state, &account)?;
    labels::change_labels(adapter.as_ref(), &repo, number, kind, change).await?;
    hub.wake(&account);
    Ok(Steered {
        action: if on { "boost" } else { "unboost" },
        target: format!("{account}/{repo}#{number}"),
    })
}

/// Moves `repo#number` up the queue by adding the boost label.
#[tauri::command]
pub async fn boost_issue(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    hub: State<'_, SyncHub>,
    account: String,
    repo: String,
    number: u64,
    kind: IssueKind,
) -> Result<Steered, CmdError> {
    boost(&accounts, &state, &hub, (account, repo, number, kind), true).await
}

/// Takes the boost label off `repo#number` again.
#[tauri::command]
pub async fn unboost_issue(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    hub: State<'_, SyncHub>,
    account: String,
    repo: String,
    number: u64,
    kind: IssueKind,
) -> Result<Steered, CmdError> {
    boost(
        &accounts,
        &state,
        &hub,
        (account, repo, number, kind),
        false,
    )
    .await
}

/// Approves `repo#number` for the autopilot (#1677): an issue of an author the repo does not
/// trust that waits for an approval no question asks for yet (the repo is paused or does not ask
/// strangers, the run's question budget is used up). The person clicking is the trusted person,
/// so the label is their yes; the next poll takes the issue into the queue.
#[tauri::command]
pub async fn approve_issue(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    hub: State<'_, SyncHub>,
    account: String,
    repo: String,
    number: u64,
) -> Result<Steered, CmdError> {
    require_orchestrator(state.snapshot().app_mode)?;
    let change = approve_change(&orchestration(&state)?.profile);
    let adapter = adapter_of(&accounts, &state, &account)?;
    labels::change_labels(adapter.as_ref(), &repo, number, IssueKind::Issue, change).await?;
    hub.wake(&account);
    Ok(Steered {
        action: "approve",
        target: format!("{account}/{repo}#{number}"),
    })
}

pub(crate) fn set_paused(
    state: &AppState,
    account: &str,
    repo: &str,
    pause: bool,
) -> Result<Steered, CmdError> {
    require_orchestrator(state.snapshot().app_mode)?;
    let _guard = CONFIG_WRITE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut config = orchestration(state)?;
    let current = config
        .states(account)
        .get(repo)
        .copied()
        .unwrap_or(RepoState::Observed);
    let target = repo_target(current, pause)?;
    config.set_state(account, repo, target);
    config.save(state.dir()).map_err(CmdError::Store)?;
    Ok(Steered {
        action: if pause { "pause" } else { "resume" },
        target: format!("{account}/{repo}"),
    })
}

/// Pauses an active repo: the classifier keeps writing, the dispatcher assigns nothing new.
#[tauri::command]
pub fn pause_repo(
    state: State<'_, AppState>,
    account: String,
    repo: String,
) -> Result<Steered, CmdError> {
    set_paused(&state, &account, &repo, true)
}

/// Resumes a paused repo.
#[tauri::command]
pub fn resume_repo(
    state: State<'_, AppState>,
    account: String,
    repo: String,
) -> Result<Steered, CmdError> {
    set_paused(&state, &account, &repo, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reason(err: &CmdError) -> &'static str {
        match err {
            CmdError::Steering { reason, .. } => reason,
            other => panic!("not a steering error: {other:?}"),
        }
    }

    #[test]
    fn an_approval_sets_the_repos_own_ready_label() {
        let change = approve_change(&Profile::default());
        assert_eq!(change.add, vec!["ready".to_owned()]);
        assert!(change.remove.is_empty());
        let mut profile = Profile::default();
        profile.names.insert("ready".into(), "status:bereit".into());
        assert_eq!(
            approve_change(&profile).add,
            vec!["status:bereit".to_owned()]
        );
    }

    #[test]
    fn direct_mode_is_refused_with_a_named_reason() {
        assert!(require_orchestrator(AppMode::Orchestrator).is_ok());
        let err = require_orchestrator(AppMode::Direct).unwrap_err();
        assert_eq!(reason(&err), "direct_mode");
        let wire = serde_json::to_value(&err).unwrap();
        assert_eq!(wire["kind"], "steering");
        assert_eq!(wire["reason"], "direct_mode");
    }

    #[test]
    fn boost_toggles_the_configured_label_only() {
        let weights = ScoreWeights {
            boost_label: "rush".into(),
            ..ScoreWeights::default()
        };
        let on = boost_change(&weights, true);
        assert_eq!((on.add, on.remove), (vec!["rush".to_owned()], Vec::new()));
        let off = boost_change(&weights, false);
        assert_eq!((off.add, off.remove), (Vec::new(), vec!["rush".to_owned()]));
    }

    #[test]
    fn pause_and_resume_apply_to_matching_states_only() {
        assert_eq!(
            repo_target(RepoState::Active, true).unwrap(),
            RepoState::Paused
        );
        assert_eq!(
            repo_target(RepoState::Paused, true).unwrap(),
            RepoState::Paused
        );
        assert_eq!(
            repo_target(RepoState::Paused, false).unwrap(),
            RepoState::Active
        );
        assert_eq!(
            repo_target(RepoState::Active, false).unwrap(),
            RepoState::Active
        );
        for current in [RepoState::Observed, RepoState::Off] {
            for pause in [true, false] {
                let err = repo_target(current, pause).unwrap_err();
                assert_eq!(reason(&err), "invalid_state");
            }
        }
    }
}
