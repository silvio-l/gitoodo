//! Orchestrator chat (#309): the user's own agent session (Claude Code in stream-json mode, or
//! Gemini CLI / Codex over ACP as picked for the chat step, #425), wired to the ledger through
//! `gitoodo mcp`. The app only relays: messages in, typed events out. The session runs under the
//! user's own login; the core removes API keys from its environment (`docs/orchestrator/chat.md`).

use crate::accounts::Accounts;
use crate::agent::{chat_start_failed, chat_unready, role_program, role_selection};
use crate::answer::adapter_of;
use crate::commands::AppState;
use crate::error::CmdError;
use crate::repo_setup::{NewProject, check_folder, create_project, plan_project};
use crate::sync::SyncHub;
use gitoodo_core::agent::{
    AgentKind, AgentSession, AgentStep, ModelFallback, Selection, Transport,
};
use gitoodo_core::answer::find_repo;
use gitoodo_core::dispatcher_rpc::Request;
use gitoodo_core::forge::url::rewrite_origin;
use gitoodo_core::orchestration::config::RepoState;
use gitoodo_core::orchestration::dispatch::lease::issue_key;
use gitoodo_core::orchestrator_chat::{
    Change, ChatConfig, ChatEvent, ChatScope, Preview, Proposal, ProposalState, Refusal,
    SharedBook, answer_body, apply_answer, confirm, confirm_with, error_text, lock_book,
    plan_launch, preview, safe_text, start_launch,
};
use gitoodo_core::project_folder::FolderCheck;
use gitoodo_core::repo_setup::{Plan, StepResult};
use gitoodo_core::service_rpc;
use gitoodo_core::status::StatusMapping;
use serde::Serialize;
use std::sync::Arc;
use tauri::{AppHandle, Emitter as _, State};
use tokio::sync::Mutex;

/// Event carrying one [`ChatEvent`] (tagged by `type`) to the window.
pub const EVENT_CHAT: &str = "orchestrator-chat-event";

/// The running chat session, if any, and the agent the last one ran on.
#[derive(Default)]
pub struct ChatSlot(Mutex<ChatRun>);

#[derive(Default)]
struct ChatRun {
    session: Option<AgentSession>,
    kind: Option<AgentKind>,
}

/// The session `kind` may resume (#425): only Claude Code resumes, and only a session of its
/// own; after a switch the id belongs to another agent, so the chat starts fresh.
fn resume_for(last: Option<AgentKind>, kind: AgentKind, resume: Option<String>) -> Option<String> {
    let switched = last.is_some_and(|last| last != kind);
    if kind.transport() != Transport::StreamJson || switched {
        return None;
    }
    resume
}

/// Changes proposed in the chat (#340), fed from the session's events: forge writes, answers,
/// pausing or resuming a repository, stopping a worker. Nothing changes until the human confirms
/// one through [`orchestrator_chat_proposal_apply`].
#[derive(Default)]
pub struct ProposalSlot(Arc<SharedBook>);

fn error(reason: &'static str, message: String) -> CmdError {
    CmdError::Orchestrator { reason, message }
}

/// Starts the chat on the agent picked for the chat step (replacing a running one, so a switch
/// takes effect here). `resume` continues an earlier Claude session; `scope` narrows what the
/// chat looks at (#339), none = every repository.
#[tauri::command]
pub async fn orchestrator_chat_start(
    app: AppHandle,
    slot: State<'_, ChatSlot>,
    proposals: State<'_, ProposalSlot>,
    resume: Option<String>,
    scope: Option<ChatScope>,
    state: State<'_, AppState>,
) -> Result<Option<ModelFallback>, CmdError> {
    let ai = state.snapshot().ai;
    let kind = ai.agents.chat;
    #[cfg(feature = "test-access")]
    if crate::test_showcase::current().is_some() {
        let mut run = slot.0.lock().await;
        lock_book(&proposals.0).set_scope(scope.unwrap_or_default());
        let book = Arc::clone(&proposals.0);
        let emit: Arc<dyn Fn(ChatEvent) + Send + Sync> = Arc::new(move |event| {
            lock_book(&book).observe(&event);
            app.emit(EVENT_CHAT, event).ok();
        });
        let chat =
            crate::test_showcase::FixtureChat::start(emit, crate::test_access::FIXTURE_ACCOUNT_ID);
        run.kind = Some(kind);
        if let Some(old) = run.session.replace(Box::new(chat)) {
            old.stop().await;
        }
        return Ok(None);
    }
    // The orchestrator chat works through Gitoodo's MCP tools; Pi speaks no MCP (#1821).
    if !kind.takes_mcp() {
        return Err(chat_unready(
            "orchestrator",
            "agent_no_tools",
            kind,
            crate::agent::Unready {
                reason: "no_tools",
                fix: None,
                message: format!(
                    "{} cannot call Gitoodo's tools (it speaks no MCP). Pick another agent for \
                     the orchestrator chat in Settings → Coding agents.",
                    gitoodo_core::agent::acp::profile::display_name(kind)
                ),
            },
        ));
    }
    // The resolver of the settings list (#338): the chat starts whenever the settings call its
    // agent ready, from the very path they found, never a bare name the app's short PATH misses.
    // When the chat's agent cannot take it now, the next of the role's fallback order does (#2206).
    let (kind, program) =
        role_program(&state, AgentStep::Chat, true)
            .await
            .map_err(|(kind, unready)| {
                let reason = match unready.reason {
                    "not_logged_in" => "agent_not_logged_in",
                    _ => "agent_not_installed",
                };
                chat_unready("orchestrator", reason, kind, unready)
            })?;
    let Selection { model, fallback } =
        role_selection(&ai.models, AgentStep::Chat, ai.agents.chat, kind);
    let beside = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(std::path::Path::to_path_buf));
    let path_var = std::env::var_os("PATH");
    let cli = service_rpc::find_cli(beside.as_deref(), path_var.as_deref()).ok_or_else(|| {
        error(
            "cli_missing",
            format!(
                "`{}` was found neither next to the app nor on PATH",
                service_rpc::CLI_NAME
            ),
        )
    })?;
    // The chat's tools read the forge: through the keychain-entitled helper when there is one (#990).
    let cli = gitoodo_core::cli_install::token_reading_cli(&cli);
    let mut run = slot.0.lock().await;
    let config = ChatConfig {
        program: None,
        cli,
        resume: resume_for(run.kind, kind, resume),
        cwd: None,
        scope: scope.unwrap_or_default(),
        model,
        path: None,
        language: Some(state.snapshot().app_locale().english_name().to_owned()),
        // The glossary of the person's reference documents; the `knowledge` tool reads one in full.
        knowledge: gitoodo_core::knowledge::prompt_section(state.dir(), &[]),
    };
    lock_book(&proposals.0).set_scope(config.scope.clone());
    let book = Arc::clone(&proposals.0);
    let emit: Arc<dyn Fn(ChatEvent) + Send + Sync> = Arc::new(move |event| {
        // Recorded before the window sees the event, so a proposal card can load it at once.
        lock_book(&book).observe(&event);
        app.emit(EVENT_CHAT, event).ok();
    });
    let mut launch = plan_launch(kind, config, program.clone());
    if let gitoodo_core::orchestrator_chat::ChatLaunch::Agent(agent) = &mut launch {
        agent.args = crate::agent::chat_args(&state, kind);
    }
    let session = start_launch(&launch, emit).map_err(|message| {
        chat_start_failed("orchestrator", "chat_start_failed", kind, &program, message)
    })?;
    run.kind = Some(kind);
    if let Some(old) = run.session.replace(session) {
        old.stop().await;
    }
    Ok(fallback)
}

/// Sends one user message to the running chat.
#[tauri::command]
pub async fn orchestrator_chat_send(
    usage: State<'_, crate::usage::UsageState>,
    slot: State<'_, ChatSlot>,
    text: String,
) -> Result<(), CmdError> {
    let run = slot.0.lock().await;
    let session = run
        .session
        .as_ref()
        .ok_or_else(|| error("chat_not_running", "the chat is not running".to_owned()))?;
    session
        .send(&text)
        .await
        .map_err(|message| error("chat_send_failed", message))?;
    // Counted only; the text never leaves this function.
    usage.track(gitoodo_core::usage::Event::ChatMessage);
    Ok(())
}

/// Stops the chat; a no-op when none runs.
#[tauri::command]
pub async fn orchestrator_chat_stop(slot: State<'_, ChatSlot>) -> Result<(), CmdError> {
    let session = slot.0.lock().await.session.take();
    if let Some(session) = session {
        session.stop().await;
    }
    Ok(())
}

/// One proposal as the chat card shows it: the change, where it stands and, while it waits for
/// the OK, the target's current and resulting state.
#[derive(Debug, Serialize)]
pub struct ProposalView {
    pub id: String,
    pub proposal: Proposal,
    pub state: ProposalState,
    pub preview: Option<Preview>,
    /// Why the preview could not be read; safe to show.
    pub preview_error: Option<String>,
    /// A new repository's plan and folder check (#1654), as "New project" shows them.
    pub setup: Option<ProjectPreview>,
}

/// What a `create_repo` proposal will do: the setup plan and, with a folder, its check.
#[derive(Debug, Serialize)]
pub struct ProjectPreview {
    pub plan: Plan,
    pub folder: Option<FolderCheck>,
}

/// The "New project" input of a `create_repo` proposal: no secret-looking files without the
/// project page's explicit confirmation, paused unless the autopilot was asked for.
fn project_of(change: &Change) -> Option<NewProject> {
    let Change::CreateRepo {
        private,
        folder,
        autopilot,
    } = change
    else {
        return None;
    };
    Some(NewProject {
        private: *private,
        folder: folder.clone(),
        allow_secrets: false,
        activate: Some(if *autopilot {
            RepoState::Active
        } else {
            RepoState::Paused
        }),
        branch: None,
    })
}

/// A project the chat creates gets the gate workflow, as "New project" offers by default: its
/// required check then has a job that reports it (the setup writes it only where a runner can
/// take it, and requires the check only together with it).
const CHAT_CI: bool = true;

/// The failed steps of a run in words, safe to show after [`error_text`]'s scrubbing.
fn failed_steps(results: &[StepResult]) -> Option<String> {
    let failed: Vec<String> = results
        .iter()
        .filter(|r| !r.fine())
        .map(|r| {
            let kind = serde_json::to_value(r.kind)
                .ok()
                .and_then(|v| v.as_str().map(str::to_owned))
                .unwrap_or_default();
            let mut text = format!("{kind}: {}", r.error.as_deref().unwrap_or("failed"));
            if let Some(permission) = &r.missing_permission {
                text.push_str(&format!(" (missing permission: {permission})"));
            }
            if let Some(message) = r.message.as_deref().filter(|m| !m.is_empty()) {
                text.push_str(&format!(" – {message}"));
            }
            if let Some(url) = &r.settings_url {
                text.push_str(&format!(" (change it by hand: {url})"));
            }
            text
        })
        .collect();
    (!failed.is_empty()).then(|| failed.join("; "))
}

/// The new repository's plan and folder check for the proposal card; reads only.
async fn project_preview(
    accounts: &Accounts,
    state: &AppState,
    proposal: &Proposal,
    new: &NewProject,
) -> Result<ProjectPreview, CmdError> {
    let plan = plan_project(
        accounts,
        state,
        &proposal.account,
        &proposal.repo,
        Some(new),
        CHAT_CI,
    )
    .await?;
    let folder = match new.folder.as_deref() {
        Some(path) => Some(check_folder(state, &proposal.account, &proposal.repo, path).await?),
        _ => None,
    };
    Ok(ProjectPreview { plan, folder })
}

fn mapping_of(state: &AppState, account: &str) -> StatusMapping {
    state
        .snapshot()
        .status_mapping
        .get(account)
        .cloned()
        .unwrap_or_default()
}

fn refused(refusal: &Refusal) -> CmdError {
    match refusal {
        Refusal::Unknown => error(
            "proposal_unknown",
            "the chat proposed no such change".to_owned(),
        ),
        Refusal::Settled => error(
            "proposal_settled",
            "this change was already applied or discarded".to_owned(),
        ),
    }
}

fn entry(book: &SharedBook, id: &str) -> Result<(Proposal, ProposalState), CmdError> {
    lock_book(book)
        .get(id)
        .map(|(proposal, state)| (proposal.clone(), state.clone()))
        .ok_or_else(|| refused(&Refusal::Unknown))
}

/// The proposal of tool call `id`; reads the forge for the preview, never writes.
#[tauri::command]
pub async fn orchestrator_chat_proposal(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    hub: State<'_, SyncHub>,
    proposals: State<'_, ProposalSlot>,
    id: String,
) -> Result<ProposalView, CmdError> {
    let (proposal, phase) = entry(&proposals.0, &id)?;
    // A new repository shows the plan "New project" would run (#1654).
    if let Some(new) = project_of(&proposal.change) {
        let (setup, preview_error) = if phase == ProposalState::Pending {
            match project_preview(&accounts, &state, &proposal, &new).await {
                Ok(setup) => (Some(setup), None),
                Err(err) => (None, Some(safe_text(&err.to_string()))),
            }
        } else if matches!(phase, ProposalState::Applied { .. }) {
            let setup = plan_project(
                &accounts,
                &state,
                &proposal.account,
                &proposal.repo,
                Some(&new),
                CHAT_CI,
            )
            .await
            .ok()
            .map(|plan| ProjectPreview { plan, folder: None });
            (setup, None)
        } else {
            (None, None)
        };
        return Ok(ProposalView {
            id,
            proposal,
            state: phase,
            preview: None,
            preview_error,
            setup,
        });
    }
    let (preview, preview_error) = if phase == ProposalState::Pending {
        let adapter = adapter_of(&accounts, &state, &proposal.account)?;
        let mapping = mapping_of(&state, &proposal.account);
        let read = preview(adapter.as_ref(), &mapping, &proposal).await;
        // An answer shows the exact comment it posts on the open question card.
        let read = read.and_then(|mut shown| {
            if let Change::Answer { block_id, .. } = &proposal.change {
                let block = proposal
                    .number
                    .and_then(|n| hub.block(&proposal.account, &proposal.repo, n, block_id));
                shown.body = Some(answer_body(&proposal, block.as_ref())?);
            }
            Ok(shown)
        });
        match read {
            Ok(preview) => (Some(preview), None),
            Err(err) => (None, Some(error_text(&err))),
        }
    } else {
        (None, None)
    };
    Ok(ProposalView {
        id,
        proposal,
        state: phase,
        preview,
        preview_error,
        setup: None,
    })
}

/// The human's OK: applies proposal `id` once and returns its final state (applied with a link,
/// or failed with a safe error). Forge changes go through the core write paths, an answer through
/// the app's answer path on the open question card, pausing or resuming through the repository
/// state and stopping a worker through the dispatcher (the same paths as the app's own buttons).
#[tauri::command]
pub async fn orchestrator_chat_proposal_apply(
    app: AppHandle,
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    hub: State<'_, SyncHub>,
    proposals: State<'_, ProposalSlot>,
    id: String,
) -> Result<ProposalState, CmdError> {
    let (proposal, _) = entry(&proposals.0, &id)?;
    let account = proposal.account;
    let base_url = state
        .snapshot()
        .accounts
        .into_iter()
        .find(|a| a.id == account)
        .map(|a| a.base_url)
        .ok_or(CmdError::UnknownAccount)?;
    let book = &proposals.0;
    let outcome = match &proposal.change {
        Change::PauseRepo | Change::ResumeRepo => {
            let pause = proposal.change == Change::PauseRepo;
            confirm_with(book, &id, |p| {
                let done = crate::steering::set_paused(&state, &p.account, &p.repo, pause);
                async move { done.map(|_| String::new()).map_err(|e| e.to_string()) }
            })
            .await
        }
        Change::StopWorker => {
            let state = &*state;
            confirm_with(book, &id, |p| {
                let issue = issue_key(&p.account, &p.repo, p.number.unwrap_or_default());
                let request = Request::Park {
                    issue: issue.clone(),
                };
                async move {
                    crate::steering::worker(state, request, "park", issue)
                        .await
                        .map(|_| String::new())
                        .map_err(|e| e.to_string())
                }
            })
            .await
        }
        Change::CreateRepo { .. } => {
            // The same path as "New project": checks, steps, folder and activation (#1654).
            let new = project_of(&proposal.change);
            let (accounts, state, base_url) = (&*accounts, &*state, &base_url);
            confirm_with(book, &id, |p| async move {
                let results = create_project(
                    &app,
                    accounts,
                    state,
                    &p.account,
                    &p.repo,
                    new.as_ref(),
                    CHAT_CI,
                )
                .await
                .map_err(|e| e.to_string())?;
                if let Some(failed) = failed_steps(&results) {
                    return Err(failed);
                }
                let adapter = adapter_of(accounts, state, &p.account).map_err(|e| e.to_string())?;
                Ok(match find_repo(adapter.as_ref(), &p.repo).await {
                    Ok(repo) => rewrite_origin(&repo.html_url, base_url).unwrap_or(repo.html_url),
                    Err(_) => String::new(),
                })
            })
            .await
        }
        Change::Answer { block_id, .. } => {
            let block = proposal
                .number
                .and_then(|n| hub.block(&account, &proposal.repo, n, block_id));
            let adapter = adapter_of(&accounts, &state, &account)?;
            let (adapter, block, base_url) = (adapter.as_ref(), block.as_ref(), &base_url);
            confirm_with(book, &id, |p| async move {
                match apply_answer(adapter, &p, block).await {
                    Ok(link) => Ok(rewrite_origin(&link, base_url).unwrap_or(link)),
                    Err(err) => Err(error_text(&err)),
                }
            })
            .await
        }
        _ => {
            let adapter = adapter_of(&accounts, &state, &account)?;
            let mapping = mapping_of(&state, &account);
            confirm(book, &id, adapter.as_ref(), &mapping, &base_url).await
        }
    }
    .map_err(|refusal| refused(&refusal))?;
    hub.changed(&account).await;
    Ok(outcome)
}

/// Discards proposal `id`; nothing is written.
#[tauri::command]
pub async fn orchestrator_chat_proposal_discard(
    proposals: State<'_, ProposalSlot>,
    id: String,
) -> Result<(), CmdError> {
    lock_book(&proposals.0)
        .discard(&id)
        .map_err(|refusal| refused(&refusal))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_claude_resumes_and_only_its_own_session() {
        let id = || Some("earlier".to_owned());
        let claude = AgentKind::ClaudeCode;
        assert_eq!(resume_for(None, claude, id()), id());
        assert_eq!(resume_for(Some(claude), claude, id()), id());
        // The id came from a Gemini session: Claude starts fresh.
        assert_eq!(resume_for(Some(AgentKind::Gemini), claude, id()), None);
        assert_eq!(
            resume_for(Some(AgentKind::Codex), AgentKind::Codex, id()),
            None
        );
    }
}
