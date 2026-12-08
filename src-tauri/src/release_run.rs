//! Completing a release and its automations from the app (#1145): the steps of a repository
//! (read, check, store), the preview with the confirmation token, the completion that raises
//! "release completed", the runs and their retry and skip. No view uses these yet; the release
//! view comes with the release management UI.
//!
//! The confirmation of steps that cannot be undone lives here: the [`Confirmations`] book is
//! Tauri state of this process, and only [`release_complete_preview`] and
//! [`release_run_confirmation`] hand out its tokens, to the app window. The CLI, `gitoodo mcp`
//! and the background services run in other processes without a book, so an agent or the chat
//! cannot confirm anything (see `gitoodo_core::orchestration::release_run::confirm`).
//!
//! A run asks for a poll as soon as it closed the milestone and once more when it ends, so the
//! release view and the dispatcher see the closed release at once, not at the classifier's next
//! regular poll. "Danach: Autopilot anhalten" (the default of the completion) stores the pause
//! before any step runs, so no worker starts on the next release in between.

use crate::accounts::Accounts;
use crate::answer::adapter_of;
use crate::commands::AppState;
use crate::copies::home;
use crate::error::CmdError;
use crate::labels::{CONFIG_WRITE, orchestration};
use crate::sync::SyncHub;
use gitoodo_core::forge::ForgeAdapter;
use gitoodo_core::model::{ForgeKind, Repo};
use gitoodo_core::orchestration::config::RepoState;
use gitoodo_core::orchestration::release_run::{
    self, CompleteRequest, CompletionError, ConfirmationBook, Confirmed, Plan, Refusal, ReleaseRun,
    ReleaseStep, RunEnv, Setup, StepProblem, StepState, TagResolution,
};
use gitoodo_core::orchestration::version::{self, ScriptPlace};
use std::ffi::OsString;
use std::path::PathBuf;
use tauri::{AppHandle, Manager, State};

/// The app's live confirmation tokens (in memory only).
#[derive(Default)]
pub struct Confirmations(ConfirmationBook);

fn state_dir() -> Result<PathBuf, CmdError> {
    gitoodo_core::paths::state_dir().map_err(|err| CmdError::Store(err.to_string()))
}

/// At app start, before anything runs: steps that were running when the app stopped fail as
/// "interrupted", so the user can retry or skip them.
pub fn recover() {
    match state_dir().map(|dir| release_run::recover(&dir)) {
        Ok(Ok(0)) => {}
        Ok(Ok(count)) => {
            tracing::warn!(
                event = "release_run_recover",
                count,
                "interrupted release steps"
            );
        }
        Ok(Err(err)) => tracing::warn!(event = "release_run_recover", error = %err),
        Err(err) => tracing::warn!(event = "release_run_recover", error = %err),
    }
}

/// The steps of `repo` in effect, and whether they are the defaults.
#[derive(serde::Serialize)]
pub struct ReleaseSteps {
    pub steps: Vec<ReleaseStep>,
    pub defaults: bool,
}

/// Result of storing steps: stored (as now in effect) or refused.
#[derive(serde::Serialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum ReleaseStepsSave {
    Saved { steps: Vec<ReleaseStep> },
    Invalid { problems: Vec<StepProblem> },
}

/// The plan of a completion with the token that confirms it, or why it cannot be completed.
#[derive(serde::Serialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum CompletePreview {
    /// `token` confirms exactly this plan once, for a few minutes; `None` when no step needs it.
    Plan {
        plan: Box<Plan>,
        token: Option<String>,
    },
    Refused {
        refusal: Refusal,
    },
}

/// A run that started (its steps go on in the background) or why it did not.
#[derive(serde::Serialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum RunStart {
    Started { run: Box<ReleaseRun> },
    Refused { refusal: Refusal },
}

/// The release automation steps of `repo` (the defaults when it has none of its own).
#[tauri::command]
pub fn release_steps(
    state: State<'_, AppState>,
    account: String,
    repo: String,
) -> Result<ReleaseSteps, CmdError> {
    let config = orchestration(&state)?;
    let own = config
        .repo(&account, &repo)
        .is_some_and(|r| r.release_automations.is_some());
    Ok(ReleaseSteps {
        steps: config.release_steps(&account, &repo),
        defaults: !own,
    })
}

/// The problems of `steps`, empty when they can be stored. Changes nothing.
#[tauri::command]
pub fn release_steps_validate(steps: Vec<ReleaseStep>) -> Vec<StepProblem> {
    release_run::validate(&steps)
}

/// Stores the steps of `repo` in the app's configuration; `None` goes back to the defaults.
#[tauri::command]
pub fn set_release_steps(
    state: State<'_, AppState>,
    account: String,
    repo: String,
    steps: Option<Vec<ReleaseStep>>,
) -> Result<ReleaseStepsSave, CmdError> {
    let _guard = CONFIG_WRITE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut stored = orchestration(&state)?;
    if let Err(problems) = stored.set_release_steps(&account, &repo, steps) {
        return Ok(ReleaseStepsSave::Invalid { problems });
    }
    stored.save(state.dir()).map_err(CmdError::Store)?;
    Ok(ReleaseStepsSave::Saved {
        steps: stored.release_steps(&account, &repo),
    })
}

/// Everything a completion or a run needs of one repository.
struct Place {
    adapter: Box<dyn ForgeAdapter>,
    kind: ForgeKind,
    repo: Repo,
    checkout: ScriptPlace,
    config: gitoodo_core::orchestration::config::Config,
    state_dir: PathBuf,
}

async fn place(
    accounts: &Accounts,
    state: &AppState,
    account: &str,
    repo: &str,
) -> Result<Place, CmdError> {
    let config = orchestration(state)?;
    let found = state
        .snapshot()
        .accounts
        .into_iter()
        .find(|a| a.id == account)
        .ok_or(CmdError::UnknownAccount)?;
    let checkout = match version::script_checkout(&config, &home(), account, &found.base_url, repo)
    {
        Ok(path) => ScriptPlace::Checkout(path),
        Err(reason) => ScriptPlace::Not(reason),
    };
    let adapter = adapter_of(accounts, state, account)?;
    let full = release_run::find_repo(adapter.as_ref(), repo).await?;
    Ok(Place {
        adapter,
        kind: found.kind,
        repo: full,
        checkout,
        config,
        state_dir: state_dir()?,
    })
}

fn inherit(name: &str) -> Option<OsString> {
    std::env::var_os(name)
}

fn env_of(place: &Place) -> RunEnv<'_> {
    RunEnv {
        adapter: place.adapter.as_ref(),
        kind: place.kind,
        repo: &place.repo,
        checkout: &place.checkout,
        state_dir: &place.state_dir,
        inherit: &inherit,
        step_ended: None,
    }
}

/// Asks for a poll of `account` now (the app's and the classifier's), in the background.
fn repoll_soon(app: &AppHandle, account: &str) {
    let (app, account) = (app.clone(), account.to_owned());
    tauri::async_runtime::spawn(async move {
        app.state::<SyncHub>().changed(&account).await;
    });
}

/// Runs the pending steps of run `id` in the background; progress lands in the state folder.
/// The closed milestone and the end of the run each ask for a poll of `account`, so the views
/// and the dispatcher do not wait for the classifier's regular one.
fn spawn_drive(
    app: AppHandle,
    account: String,
    place: Place,
    id: String,
    confirmed: Option<Confirmed>,
) {
    tauri::async_runtime::spawn(async move {
        let closed = |run: &ReleaseRun, index: usize| {
            let step = &run.steps[index];
            if step.step == ReleaseStep::CloseMilestone && step.state == StepState::Done {
                repoll_soon(&app, &account);
            }
        };
        let env = RunEnv {
            step_ended: Some(&closed),
            ..env_of(&place)
        };
        if let Err(err) = release_run::drive(&env, &id, confirmed.as_ref()).await {
            tracing::warn!(event = "release_run", run = %id, error = %err, "steps stopped");
        }
        app.state::<SyncHub>().changed(&account).await;
    });
}

/// What the autopilot of the repository does once the release is completed ("Danach").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum After {
    /// It stops: the user starts the next release when ready. The default.
    #[default]
    Pause,
    /// It goes on with the next release (or every issue) as soon as the milestone is closed.
    Continue,
}

/// Starts the steps of a completed release after the user's choice for the autopilot: with
/// [`After::Pause`] and an active autopilot, `pause` stores the pause first, so no worker starts
/// on the next release once the milestone is closed; only then `drive` runs the steps. A pause
/// that cannot be stored stops nothing: the steps run, the autopilot stays on. Returns whether
/// the autopilot was paused.
fn begin(
    after: After,
    current: Option<RepoState>,
    pause: impl FnOnce() -> Result<(), CmdError>,
    drive: impl FnOnce(),
) -> bool {
    let paused = after == After::Pause
        && current == Some(RepoState::Active)
        && match pause() {
            Ok(()) => true,
            Err(err) => {
                tracing::warn!(event = "release.autopilot_pause_failed", error = %err);
                false
            }
        };
    drive();
    paused
}

fn refused(err: CompletionError) -> Result<Refusal, CmdError> {
    match err {
        CompletionError::Refused(refusal) => Ok(refusal),
        CompletionError::Forge(err) => Err(CmdError::ForgeFailure(err.to_string())),
        CompletionError::Store(err) => Err(CmdError::Store(err)),
    }
}

/// What completing `request` would do, with the token that confirms it. Writes nothing. The
/// window shows the plan; "Complete" sends the token back with [`release_complete`].
#[tauri::command]
pub async fn release_complete_preview(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    book: State<'_, Confirmations>,
    account: String,
    repo: String,
    request: CompleteRequest,
) -> Result<CompletePreview, CmdError> {
    let place = place(&accounts, &state, &account, &repo).await?;
    let steps = place.config.release_steps(&account, &repo);
    let version = place.config.version_config(&account, &repo);
    let setup = Setup {
        adapter: place.adapter.as_ref(),
        kind: place.kind,
        account: &account,
        repo: &place.repo,
        steps: &steps,
        version: &version,
        profile: &place.config.profile,
        state_dir: &place.state_dir,
        integration: gitoodo_core::repo_branches::configured_integration(
            &place.config,
            &account,
            &repo,
        ),
        release_branch: place
            .config
            .repo(&account, &repo)
            .and_then(|r| r.release_branch.as_deref()),
    };
    match release_run::prepare(&setup, &request).await {
        Ok(plan) => {
            let token = if plan.needs_confirmation {
                Some(book.0.issue(&plan.fingerprint).ok_or_else(|| {
                    CmdError::Store("no randomness for the confirmation".to_owned())
                })?)
            } else {
                None
            };
            Ok(CompletePreview::Plan {
                plan: Box::new(plan),
                token,
            })
        }
        Err(err) => Ok(CompletePreview::Refused {
            refusal: refused(err)?,
        }),
    }
}

/// Completes the release: raises "release completed" and starts its steps. Steps that cannot be
/// undone need the `token` of [`release_complete_preview`] for the same plan. With `after`
/// "pause" (the default) an active autopilot of the repository is paused before the steps run.
#[tauri::command]
#[expect(
    clippy::too_many_arguments,
    reason = "flat arguments are the webview calling convention"
)]
pub async fn release_complete(
    app: AppHandle,
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    book: State<'_, Confirmations>,
    account: String,
    repo: String,
    request: CompleteRequest,
    token: Option<String>,
    after: Option<After>,
) -> Result<RunStart, CmdError> {
    let place = place(&accounts, &state, &account, &repo).await?;
    let started = {
        let steps = place.config.release_steps(&account, &repo);
        let version = place.config.version_config(&account, &repo);
        let setup = Setup {
            adapter: place.adapter.as_ref(),
            kind: place.kind,
            account: &account,
            repo: &place.repo,
            steps: &steps,
            version: &version,
            profile: &place.config.profile,
            state_dir: &place.state_dir,
            integration: gitoodo_core::repo_branches::configured_integration(
                &place.config,
                &account,
                &repo,
            ),
            release_branch: place
                .config
                .repo(&account, &repo)
                .and_then(|r| r.release_branch.as_deref()),
        };
        release_run::complete(&setup, &request, &book.0, token.as_deref()).await
    };
    match started {
        Ok((run, confirmed)) => {
            let current = place.config.repo(&account, &repo).map(|r| r.state);
            let id = run.id.clone();
            let paused = begin(
                after.unwrap_or_default(),
                current,
                || {
                    crate::labels::store_repo_state(
                        &app,
                        &state,
                        &account,
                        &repo,
                        RepoState::Paused,
                    )
                },
                || spawn_drive(app.clone(), account.clone(), place, id, confirmed),
            );
            let run = if paused {
                paused_autopilot(&account, &repo, run)
            } else {
                run
            };
            Ok(RunStart::Started { run: Box::new(run) })
        }
        Err(err) => Ok(RunStart::Refused {
            refusal: refused(err)?,
        }),
    }
}

/// Logs the pause of the completion, notes it on `run` and lets the classifier carry it at once.
fn paused_autopilot(account: &str, repo: &str, run: ReleaseRun) -> ReleaseRun {
    tracing::info!(
        target: gitoodo_core::logging::AUDIT_TARGET,
        event = "release.autopilot_paused",
        account = %account,
        repo = %repo,
        release = %run.event.version,
        run = %run.id,
        "autopilot paused with the release completion"
    );
    crate::service_access::nudge_classifier();
    let noted = state_dir()
        .and_then(|dir| release_run::note_paused(&dir, &run.id).map_err(CmdError::Store));
    match noted {
        Ok(Some(noted)) => noted,
        Ok(None) => run,
        Err(err) => {
            tracing::warn!(event = "release_run", run = %run.id, error = %err, "pause not noted");
            run
        }
    }
}

/// The release runs, newest first, narrowed to `account` and `repo` when given.
#[tauri::command]
pub fn release_runs(
    account: Option<String>,
    repo: Option<String>,
) -> Result<Vec<ReleaseRun>, CmdError> {
    Ok(release_run::runs(
        &state_dir()?,
        account.as_deref(),
        repo.as_deref(),
    ))
}

/// A token that confirms retrying or skipping into the irreversible steps of run `id`; the
/// window asks for it when the user confirms the dialog that names those steps.
#[tauri::command]
pub fn release_run_confirmation(
    book: State<'_, Confirmations>,
    id: String,
) -> Result<Option<String>, CmdError> {
    let Some(run) = release_run::run(&state_dir()?, &id) else {
        return Ok(None);
    };
    Ok(book.0.issue(&run.event.fingerprint))
}

#[expect(
    clippy::too_many_arguments,
    reason = "flat arguments are the webview calling convention"
)]
async fn resume(
    app: AppHandle,
    accounts: &Accounts,
    state: &AppState,
    book: &Confirmations,
    id: &str,
    step: usize,
    token: Option<&str>,
    skip: bool,
) -> Result<RunStart, CmdError> {
    let dir = state_dir()?;
    let Some(found) = release_run::run(&dir, id) else {
        return Ok(RunStart::Refused {
            refusal: Refusal::RunNotFound,
        });
    };
    let account = found.event.account.clone();
    let place = place(accounts, state, &account, &found.event.repo).await?;
    let resumed = if skip {
        release_run::skip(&dir, id, step, &book.0, token)
    } else {
        release_run::retry(&dir, id, step, &book.0, token)
    };
    match resumed {
        Ok((run, confirmed)) => {
            spawn_drive(app, account, place, run.id.clone(), confirmed);
            Ok(RunStart::Started { run: Box::new(run) })
        }
        Err(err) => Ok(RunStart::Refused {
            refusal: refused(err)?,
        }),
    }
}

/// "Retry this step": runs step `step` of run `id` again and goes on after it. Done steps are
/// never run again; an irreversible step needs the token of [`release_run_confirmation`].
#[tauri::command]
pub async fn release_run_retry(
    app: AppHandle,
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    book: State<'_, Confirmations>,
    id: String,
    step: usize,
    token: Option<String>,
) -> Result<RunStart, CmdError> {
    resume(
        app,
        &accounts,
        &state,
        &book,
        &id,
        step,
        token.as_deref(),
        false,
    )
    .await
}

/// "Skip": goes past step `step` of run `id`; later irreversible steps need the token.
#[tauri::command]
pub async fn release_run_skip(
    app: AppHandle,
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    book: State<'_, Confirmations>,
    id: String,
    step: usize,
    token: Option<String>,
) -> Result<RunStart, CmdError> {
    resume(
        app,
        &accounts,
        &state,
        &book,
        &id,
        step,
        token.as_deref(),
        true,
    )
    .await
}

/// A run as it is now, after a step changed it, or why it did not change.
#[derive(serde::Serialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum RunChange {
    Changed { run: Box<ReleaseRun> },
    Refused { refusal: Refusal },
}

/// Goes on at the failed tag or release step of run `id`, which met the version's tag on another
/// commit, with the user's choice (another version, the existing tag, or moving it). Needs the
/// token of [`release_run_confirmation`].
#[tauri::command]
#[expect(
    clippy::too_many_arguments,
    reason = "flat arguments are the webview calling convention"
)]
pub async fn release_run_resolve(
    app: AppHandle,
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    book: State<'_, Confirmations>,
    id: String,
    step: usize,
    choice: TagResolution,
    token: Option<String>,
) -> Result<RunStart, CmdError> {
    let dir = state_dir()?;
    let Some(found) = release_run::run(&dir, &id) else {
        return Ok(RunStart::Refused {
            refusal: Refusal::RunNotFound,
        });
    };
    let account = found.event.account.clone();
    let place = place(&accounts, &state, &account, &found.event.repo).await?;
    let resolved = {
        let env = env_of(&place);
        release_run::resolve(&env, &id, step, &choice, &book.0, token.as_deref()).await
    };
    match resolved {
        Ok((run, confirmed)) => {
            spawn_drive(app, account, place, run.id.clone(), confirmed);
            Ok(RunStart::Started { run: Box::new(run) })
        }
        Err(err) => Ok(RunStart::Refused {
            refusal: refused(err)?,
        }),
    }
}

/// Looks at the forge again for the failed tag or release step of run `id` and returns the run
/// with what it found (the taken tag and the choices, or nothing when a retry works now). Writes
/// nothing on the forge.
#[tauri::command]
pub async fn release_run_check(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    id: String,
) -> Result<RunChange, CmdError> {
    let dir = state_dir()?;
    let Some(found) = release_run::run(&dir, &id) else {
        return Ok(RunChange::Refused {
            refusal: Refusal::RunNotFound,
        });
    };
    let place = place(&accounts, &state, &found.event.account, &found.event.repo).await?;
    let env = env_of(&place);
    match release_run::refresh_conflict(&env, &id).await {
        Ok(run) => Ok(RunChange::Changed { run: Box::new(run) }),
        Err(err) => Ok(RunChange::Refused {
            refusal: refused(err)?,
        }),
    }
}

/// "Release verwerfen": removes run `id`, which failed or waits, from the list (the log keeps
/// it). Nothing it did on the forge is undone; with `reopen` the milestone it closed opens again.
#[tauri::command]
pub async fn release_run_discard(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    hub: State<'_, SyncHub>,
    id: String,
    reopen: bool,
) -> Result<RunChange, CmdError> {
    let dir = state_dir()?;
    let Some(found) = release_run::run(&dir, &id) else {
        return Ok(RunChange::Refused {
            refusal: Refusal::RunNotFound,
        });
    };
    let place = place(&accounts, &state, &found.event.account, &found.event.repo).await?;
    let env = env_of(&place);
    match release_run::discard(&env, &id, reopen).await {
        Ok(gone) => {
            let kept: Vec<&str> = gone
                .run
                .steps
                .iter()
                .filter(|s| s.state == release_run::StepState::Done)
                .map(|s| s.step.kind())
                .collect();
            tracing::info!(
                event = "release_run_discarded",
                run = %gone.run.id,
                repo = %gone.run.event.repo,
                version = %gone.run.event.version,
                kept = %kept.join(","),
                reopened = gone.reopened,
                "release run discarded"
            );
            // The release is open again: the views and the dispatcher see it now.
            if gone.reopened {
                hub.changed(&found.event.account).await;
            }
            Ok(RunChange::Changed {
                run: Box::new(gone.run),
            })
        }
        Err(err) => Ok(RunChange::Refused {
            refusal: refused(err)?,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    /// What [`begin`] did, in order.
    fn order(after: After, current: Option<RepoState>, stores: bool) -> (Vec<&'static str>, bool) {
        let log = RefCell::new(Vec::new());
        let paused = begin(
            after,
            current,
            || {
                log.borrow_mut().push("pause");
                if stores {
                    Ok(())
                } else {
                    Err(CmdError::Store("disk full".into()))
                }
            },
            || log.borrow_mut().push("drive"),
        );
        (log.into_inner(), paused)
    }

    #[test]
    fn the_pause_is_stored_before_the_steps_run() {
        assert_eq!(
            order(After::Pause, Some(RepoState::Active), true),
            (vec!["pause", "drive"], true)
        );
    }

    #[test]
    fn continuing_or_an_autopilot_that_is_not_on_pauses_nothing() {
        assert_eq!(
            order(After::Continue, Some(RepoState::Active), true),
            (vec!["drive"], false)
        );
        for current in [
            Some(RepoState::Paused),
            Some(RepoState::Observed),
            Some(RepoState::Off),
            None,
        ] {
            assert_eq!(order(After::Pause, current, true), (vec!["drive"], false));
        }
    }

    #[test]
    fn a_pause_that_cannot_be_stored_still_runs_the_steps() {
        assert_eq!(
            order(After::Pause, Some(RepoState::Active), false),
            (vec!["pause", "drive"], false)
        );
    }

    #[test]
    fn a_missing_choice_pauses() {
        assert_eq!(After::default(), After::Pause);
        let after: After = serde_json::from_str("\"continue\"").unwrap();
        assert_eq!(after, After::Continue);
    }
}
