//! AI Assist (#338): a chat about one question card over the user's own agent CLI, the one picked
//! for the drafting step (Claude Code, Gemini CLI or Codex, #425). The app relays messages and
//! typed events; the AI only drafts, the human sends. The chat needs the one-time consent and is
//! unavailable in the store build (`docs/ai-assist.md`).

use crate::commands::AppState;
use crate::error::CmdError;
use gitoodo_core::agent::acp::{
    AgentReadiness, AgentRow, agent_row, detect_agent_rows, detect_readiness, detect_worker_rows,
};
use gitoodo_core::agent::catalog::{self, AgentModels, Source};
use gitoodo_core::agent::worker::select_for_agent;
use gitoodo_core::agent::{
    self, AgentKind, AgentSession, AgentStep, AnswerDraft, ModelFallback, QuestionContext,
    Selection, question_chat,
};
use gitoodo_core::orchestration::config::AgentPrograms;
use gitoodo_core::orchestrator_chat::ChatEvent;
use gitoodo_core::question::Question;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::Arc;
use tauri::{AppHandle, Emitter as _, State};
use tokio::sync::Mutex;

/// Event carrying one [`ChatEvent`] (tagged by `type`) to the window.
pub const EVENT_AGENT: &str = "agent-chat-event";

/// The running chat, if any.
#[derive(Default)]
pub struct AgentSlot(Mutex<Option<AgentSession>>);

fn error(reason: &'static str, message: impl Into<String>) -> CmdError {
    CmdError::Agent {
        reason,
        message: message.into(),
    }
}

/// Why the chat must not start, if so. Pure, so the store gate is testable.
pub(crate) fn gate(store_build: bool, consent: bool) -> Result<(), CmdError> {
    if store_build {
        return Err(error(
            "store_build",
            "AI Assist is not available in the store build",
        ));
    }
    if !consent {
        return Err(error(
            "consent_missing",
            "AI Assist needs the one-time consent first",
        ));
    }
    Ok(())
}

/// Why a chat agent cannot start (#338): `reason` (`not_installed`, `not_logged_in`), the command that fixes it and the plain-English text for the log.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Unready {
    pub reason: &'static str,
    pub fix: Option<&'static str>,
    pub message: String,
}

/// The program of a chat agent that can run, or why it cannot (#425). Pure, so both chats map
/// readiness the same way, with the fixing command the settings row shows.
pub(crate) fn ready_program(
    kind: AgentKind,
    readiness: AgentReadiness,
) -> Result<PathBuf, Unready> {
    let fix = agent_row(kind, readiness.clone()).fix;
    let unready = |reason, message| Unready {
        reason,
        fix,
        message,
    };
    match readiness {
        AgentReadiness::Ready { path, .. } => Ok(path),
        AgentReadiness::NotInstalled { reason } => Err(unready("not_installed", reason)),
        AgentReadiness::NotLoggedIn { reason, .. } => Err(unready("not_logged_in", reason)),
    }
}

/// The program the user set per agent (#963); an unreadable file finds every agent by itself.
pub(crate) fn agent_programs(state: &AppState) -> AgentPrograms {
    gitoodo_core::orchestration::config::Config::load(state.dir())
        .map(|config| config.dispatch.agent_programs)
        .unwrap_or_default()
}

/// The arguments the user set for the ACP agent (#1821), which its chats start with; empty for
/// every other agent and for arguments with a quote left open (the settings refuse those).
pub(crate) fn chat_args(state: &AppState, kind: AgentKind) -> Vec<String> {
    if kind != AgentKind::Acp {
        return Vec::new();
    }
    agent_programs(state).acp_arguments().unwrap_or_default()
}

/// The program a chat on `kind` starts (#338): the one resolver of the settings list, so a chat
/// starts whenever the settings call its agent ready, from the very path they found. A Codex chat
/// first brings the model list up to date (at most daily or after a CLI update), so its model
/// choice follows the installed CLI.
pub(crate) async fn chat_program(state: &AppState, kind: AgentKind) -> Result<PathBuf, Unready> {
    let readiness = detect_readiness(kind, &agent_programs(state)).await;
    if kind == AgentKind::Codex
        && let AgentReadiness::Ready { path, version, .. } = &readiness
    {
        catalog::refresh_codex(path, version.as_deref()).await;
    }
    ready_program(kind, readiness)
}

/// The agent and program of a chat role (#2206): the role's own agent, or, when that one cannot
/// take the chat now (not installed, not signed in, at its usage limit), the first agent of the
/// role's fallback order that can. An agent at its limit is tried after the free ones, so a chat
/// still starts when every agent waits for a reset. With `tools` only agents that call Gitoodo's
/// tools stand in (the orchestrator chat). The error names the role's own agent.
pub(crate) async fn role_program(
    state: &AppState,
    step: AgentStep,
    tools: bool,
) -> Result<(AgentKind, PathBuf), (AgentKind, Unready)> {
    role_program_with_remaining(state, step, tools)
        .await
        .map(|(kind, path, _)| (kind, path))
}

/// Select a ready agent and keep the rest of the same ordered candidates for turn failures.
pub(crate) async fn role_program_with_remaining(
    state: &AppState,
    step: AgentStep,
    tools: bool,
) -> Result<(AgentKind, PathBuf, std::vec::IntoIter<AgentKind>), (AgentKind, Unready)> {
    role_program_from(state, step, tools, false).await
}

/// [`role_program_with_remaining`] as a black box over every available agent (#2471): after the
/// role's own agent and its configured fallbacks every other installed and signed-in agent stands
/// in, so a text-only helper such as the idea interview runs while any agent can.
pub(crate) async fn role_program_any(
    state: &AppState,
    step: AgentStep,
) -> Result<(AgentKind, PathBuf, std::vec::IntoIter<AgentKind>), (AgentKind, Unready)> {
    role_program_from(state, step, false, true).await
}

async fn role_program_from(
    state: &AppState,
    step: AgentStep,
    tools: bool,
    all: bool,
) -> Result<(AgentKind, PathBuf, std::vec::IntoIter<AgentKind>), (AgentKind, Unready)> {
    let first = state.snapshot().ai.agents.get(step);
    let (order, limited) = role_order(state, step, tools, all).await;
    let mut order = order.into_iter();
    let mut own = None;
    while let Some(kind) = order.next() {
        match chat_program(state, kind).await {
            Ok(path) => {
                if kind != first {
                    tracing::info!(
                        event = "chat.fallback",
                        role = ?step,
                        agent = kind.program(),
                        instead_of = first.program(),
                        "the role's agent could not take the chat; the next one of its order does"
                    );
                }
                let remaining = order
                    .filter(|next| !limited.contains(next))
                    .collect::<Vec<_>>();
                return Ok((kind, path, remaining.into_iter()));
            }
            Err(unready) if kind == first => own = Some(unready),
            Err(_) => {}
        }
    }
    Err((
        first,
        own.unwrap_or_else(|| Unready {
            reason: "not_installed",
            fix: None,
            message: format!("{} cannot take the chat now", first.program()),
        }),
    ))
}

/// The configured order (with `all` every other supported agent after it, #2471) with agents at
/// their current usage limit moved to the end, and those limited agents.
async fn role_order(
    state: &AppState,
    step: AgentStep,
    tools: bool,
    all: bool,
) -> (Vec<AgentKind>, Vec<AgentKind>) {
    use gitoodo_core::agent::role::{at_limit, try_order};
    let ai = state.snapshot().ai;
    let order = if all {
        ai.fallbacks.all_candidates(&ai.agents, step, tools)
    } else {
        ai.fallbacks.order(&ai.agents, step, tools)
    };
    if order.len() < 2 {
        return (order, Vec::new());
    }
    let providers = crate::dispatcher::current_status()
        .await
        .map(|status| status.providers)
        .unwrap_or_default();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX));
    let limited: Vec<_> = order
        .iter()
        .copied()
        .filter(|kind| at_limit(&providers, *kind, now))
        .collect();
    (try_order(&order, |kind| limited.contains(&kind)), limited)
}

/// Candidate agents for a blackbox one-shot AI helper (#2471), in try order: the role's own
/// agent, its configured fallbacks, then every other supported agent, with agents at their usage
/// limit (or budget stop) moved to the end.
pub(crate) async fn role_try_order(
    state: &AppState,
    step: AgentStep,
    tools: bool,
) -> Vec<AgentKind> {
    role_order(state, step, tools, true).await.0
}

/// Builds the [`gitoodo_core::agent::AgentConfig`] for one candidate of `step`: with `interview`
/// the read-only research chat (`interview_chat`), else text-only (`question_chat`).
pub(crate) fn role_agent_config(
    state: &AppState,
    ai: &gitoodo_core::store::settings::AiConfig,
    step: AgentStep,
    kind: AgentKind,
    path: PathBuf,
    interview: Option<Option<PathBuf>>,
) -> gitoodo_core::agent::AgentConfig {
    let model = role_selection(&ai.models, step, ai.agents.get(step), kind).model;
    let mut config = match interview {
        Some(checkout) => gitoodo_core::agent::interview_chat(kind, path, model, checkout),
        None => question_chat(kind, path, model),
    };
    config.args = chat_args(state, kind);
    config
}

/// Runs a one-shot AI prompt across every available agent of `step` as a black box (#2471):
/// the role's configured agent, its configured fallbacks, then every other ready agent, with
/// agents at their usage limit tried last. `build_prompt` receives each candidate's prepared
/// [`gitoodo_core::agent::AgentConfig`] (so research-aware prompts match the agent) and `accept`
/// parses/validates its answer. Logs `once.fallback` on each failed candidate and `chat.fallback`
/// when a stand-in answers.
#[expect(
    clippy::too_many_arguments,
    reason = "shared blackbox runner for all one-shot AI helpers"
)]
pub(crate) async fn role_ask_any<T>(
    state: &AppState,
    step: AgentStep,
    area: &'static str,
    interview: Option<Option<PathBuf>>,
    images: &[gitoodo_core::agent::PromptImage],
    wait: std::time::Duration,
    build_prompt: impl Fn(&gitoodo_core::agent::AgentConfig) -> String,
    watch: impl Fn(&ChatEvent),
    accept: impl FnMut(usize, String, bool) -> Option<T>,
) -> Result<(AgentKind, T), CmdError> {
    role_ask_with(
        state,
        step,
        area,
        interview,
        images,
        wait,
        false,
        build_prompt,
        watch,
        accept,
    )
    .await
}

/// [`role_ask_any`] on each agent's smallest model (the one triage runs, where the agent has
/// one), for a short text-only helper such as a translation.
pub(crate) async fn role_ask_small<T>(
    state: &AppState,
    step: AgentStep,
    area: &'static str,
    wait: std::time::Duration,
    build_prompt: impl Fn(&gitoodo_core::agent::AgentConfig) -> String,
    accept: impl FnMut(usize, String, bool) -> Option<T>,
) -> Result<(AgentKind, T), CmdError> {
    role_ask_with(
        state,
        step,
        area,
        None,
        &[],
        wait,
        true,
        build_prompt,
        |_| {},
        accept,
    )
    .await
}

/// The smallest model of `kind` for a short helper; `None` where the agent names none (its
/// default stays).
fn small_model(kind: AgentKind) -> Option<String> {
    Some(gitoodo_core::triage::plan::current_recommended_model(kind)).filter(|m| !m.is_empty())
}

#[expect(
    clippy::too_many_arguments,
    reason = "shared blackbox runner for all one-shot AI helpers"
)]
async fn role_ask_with<T>(
    state: &AppState,
    step: AgentStep,
    area: &'static str,
    interview: Option<Option<PathBuf>>,
    images: &[gitoodo_core::agent::PromptImage],
    wait: std::time::Duration,
    small: bool,
    build_prompt: impl Fn(&gitoodo_core::agent::AgentConfig) -> String,
    watch: impl Fn(&ChatEvent),
    accept: impl FnMut(usize, String, bool) -> Option<T>,
) -> Result<(AgentKind, T), CmdError> {
    use gitoodo_core::agent::once::{AnyFailure, PreparedOnce, ask_any_watching};
    let ai = state.snapshot().ai;
    let first = ai.agents.get(step);
    let candidates = role_try_order(state, step, false).await;
    let own_unready = std::sync::Mutex::new(None::<Unready>);
    let result = ask_any_watching(
        &candidates,
        images,
        wait,
        |&kind| {
            let ai = &ai;
            let interview = interview.clone();
            let build_prompt = &build_prompt;
            let own_unready = &own_unready;
            async move {
                match chat_program(state, kind).await {
                    Ok(path) => {
                        let mut config = role_agent_config(state, ai, step, kind, path, interview);
                        if small && let Some(model) = small_model(kind) {
                            config.model = Some(model);
                        }
                        // Every one-shot gets the person's reference documents: the glossary
                        // and the full text of those its prompt names.
                        let prompt = build_prompt(&config);
                        let prompt = gitoodo_core::knowledge::ahead(
                            &gitoodo_core::knowledge::prompt_section(state.dir(), &[&prompt]),
                            prompt,
                        );
                        Some(PreparedOnce {
                            start: move |emit| agent::start(&config, emit),
                            prompt,
                        })
                    }
                    Err(unready) => {
                        if kind == first {
                            *own_unready
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(unready);
                        }
                        None
                    }
                }
            }
        },
        watch,
        accept,
        |&kind, failure| {
            tracing::info!(
                event = "once.fallback",
                area,
                agent = kind.program(),
                reason = failure.reason(),
                "a one-shot AI agent failed; trying the next available agent"
            );
        },
    )
    .await;
    match result {
        Ok((index, value)) => {
            let used = candidates[index];
            if used != first {
                tracing::info!(
                    event = "chat.fallback",
                    role = ?step,
                    area,
                    agent = used.program(),
                    instead_of = first.program(),
                    "the role's agent could not take the request; another available agent did"
                );
            }
            Ok((used, value))
        }
        Err(AnyFailure::NoCandidate) => {
            let unready = own_unready
                .into_inner()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .unwrap_or_else(|| Unready {
                    reason: "not_installed",
                    fix: None,
                    message: format!("{} cannot take the chat now", first.program()),
                });
            Err(error(unready.reason, unready.message))
        }
        Err(AnyFailure::Failed(failure)) => Err(error(
            failure.reason(),
            format!("the AI wrote no usable answer ({})", failure.reason()),
        )),
    }
}

/// The model a role's chat runs on `kind`: the role's choice on its own agent; a stand-in from
/// the fallback order runs its recommended model, as the role's choice belongs to another agent.
pub(crate) fn role_selection(
    models: &gitoodo_core::agent::StepModels,
    step: AgentStep,
    own: AgentKind,
    kind: AgentKind,
) -> Selection {
    if kind == own {
        select_for_agent(kind, models, step)
    } else if kind == AgentKind::Pi {
        Selection {
            model: Some(models.workers.get(kind))
                .filter(|m| !m.is_empty())
                .map(str::to_owned),
            fallback: None,
        }
    } else {
        select_for_agent(kind, &gitoodo_core::agent::StepModels::default(), step)
    }
}

/// A chat start that failed: logged with the agent, the program and the cause, so the log the
/// error bar opens shows it, and returned with what the UI names.
pub(crate) fn chat_start_failed(
    area: &'static str,
    reason: &'static str,
    kind: AgentKind,
    program: &std::path::Path,
    message: String,
) -> CmdError {
    tracing::warn!(
        event = "chat.start_failed",
        area,
        agent = kind.program(),
        program = %program.display(),
        error = %message,
        "the chat's agent could not be started"
    );
    CmdError::ChatAgent {
        area,
        reason,
        agent: kind,
        program: Some(program.display().to_string()),
        fix: None,
        message,
    }
}

/// A chat agent that is not ready, as the error of `area` with its `reason` (#338).
pub(crate) fn chat_unready(
    area: &'static str,
    reason: &'static str,
    kind: AgentKind,
    unready: Unready,
) -> CmdError {
    tracing::info!(
        event = "chat.agent_unready",
        area,
        agent = kind.program(),
        reason = unready.reason,
        detail = %unready.message,
        "the chat's agent is not ready"
    );
    CmdError::ChatAgent {
        area,
        reason,
        agent: kind,
        program: None,
        fix: unready.fix,
        message: unready.message,
    }
}

/// Status of the question card's agent (the drafting step's, #425) for the UI.
#[derive(Debug, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum AgentStatusReply {
    Available {
        kind: AgentKind,
        version: Option<String>,
    },
    NotInstalled {
        kind: AgentKind,
    },
    NotLoggedIn {
        kind: AgentKind,
    },
    UnavailableInStore,
}

fn reply(store_build: bool, kind: AgentKind, readiness: AgentReadiness) -> AgentStatusReply {
    if store_build {
        return AgentStatusReply::UnavailableInStore;
    }
    match readiness {
        AgentReadiness::Ready { version, .. } => AgentStatusReply::Available { kind, version },
        AgentReadiness::NotInstalled { .. } => AgentStatusReply::NotInstalled { kind },
        AgentReadiness::NotLoggedIn { .. } => AgentStatusReply::NotLoggedIn { kind },
    }
}

#[tauri::command]
pub async fn agent_status(state: State<'_, AppState>) -> Result<AgentStatusReply, CmdError> {
    if cfg!(feature = "store") {
        return Ok(AgentStatusReply::UnavailableInStore);
    }
    // The drafting agent, or the first of its fallbacks that is ready (#2206).
    let ai = state.snapshot().ai;
    let programs = agent_programs(&state);
    let mut own = None;
    for kind in ai.fallbacks.order(&ai.agents, AgentStep::Drafting, false) {
        let readiness = detect_readiness(kind, &programs).await;
        if matches!(readiness, AgentReadiness::Ready { .. }) {
            return Ok(reply(false, kind, readiness));
        }
        own.get_or_insert_with(|| reply(false, kind, readiness));
    }
    Ok(own.unwrap_or(AgentStatusReply::NotInstalled {
        kind: ai.agents.drafting,
    }))
}

/// Every chat agent with its state for the settings (#425), plus the headless worker program of
/// each agent that the orchestrator step starts (#442); none in the store build, where no agent
/// runs.
#[derive(Debug, Serialize)]
pub struct AgentListReply {
    pub store_build: bool,
    pub agents: Vec<AgentRow>,
    pub workers: Vec<AgentRow>,
}

#[tauri::command]
pub async fn agent_list(state: State<'_, AppState>) -> Result<AgentListReply, CmdError> {
    if cfg!(feature = "store") {
        return Ok(AgentListReply {
            store_build: true,
            agents: Vec::new(),
            workers: Vec::new(),
        });
    }
    let programs = agent_programs(&state);
    Ok(AgentListReply {
        store_build: false,
        agents: detect_agent_rows(&programs).await,
        workers: detect_worker_rows(&programs).await,
    })
}

/// The model list of every agent for the settings: Codex's and Antigravity's read
/// from the installed CLI (kept for a day and per CLI version, else the last list, else the
/// built-in one), the others' aliases. The store build runs no agent: built-in lists only.
#[tauri::command]
pub async fn agent_models(state: State<'_, AppState>) -> Result<Vec<AgentModels>, CmdError> {
    let (source, codex) = if cfg!(feature = "store") {
        (Source::BuiltIn, None)
    } else {
        catalog::warm();
        // Antigravity's list comes with its login check (`agy models`, kept for a minute).
        let _ = detect_readiness(AgentKind::Antigravity, &agent_programs(&state)).await;
        match detect_readiness(AgentKind::Codex, &agent_programs(&state)).await {
            AgentReadiness::Ready { path, version, .. } => {
                let refreshed = catalog::refresh_codex(&path, version.as_deref()).await;
                (refreshed.source, refreshed.catalog)
            }
            // Not installed or signed out: the last list read, if any, marked as such.
            _ => match catalog::codex_snapshot() {
                Some(kept) => (Source::Stale, Some(kept)),
                None => (Source::BuiltIn, None),
            },
        }
    };
    let mut lists: Vec<_> = AgentKind::ALL
        .iter()
        .map(|&kind| catalog::agent_models(kind, source, codex.as_ref()))
        .collect();
    if !cfg!(feature = "store")
        && let AgentReadiness::Ready { path, version, .. } =
            detect_readiness(AgentKind::Pi, &agent_programs(&state)).await
        && let Some(ids) = agent::machine_model::read_pi_models(&path).await
        && let Some(list) = lists.iter_mut().find(|list| list.kind == AgentKind::Pi)
    {
        list.models = ids
            .into_iter()
            .map(|id| catalog::ModelChoice { id, label: None })
            .collect();
        list.source = Source::Cli;
        list.cli_version = version.as_deref().map(catalog::version_number);
        list.read_at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .ok()
            .map(|d| d.as_secs() as i64);
    }
    Ok(lists)
}

#[derive(Debug, Deserialize)]
pub struct AgentChatArgs {
    pub repo: String,
    pub issue_number: u64,
    #[serde(default)]
    pub item_kind: Option<gitoodo_core::model::IssueKind>,
    pub issue_title: String,
    pub question: Question,
    /// Language the AI answers in (a name such as "German").
    pub language: Option<String>,
}

/// Starts the chat for one question (replacing a running one) and sends the context as the
/// first message.
#[tauri::command]
pub async fn agent_chat_start(
    app: AppHandle,
    state: State<'_, AppState>,
    slot: State<'_, AgentSlot>,
    args: AgentChatArgs,
) -> Result<Option<ModelFallback>, CmdError> {
    let settings = state.snapshot();
    gate(cfg!(feature = "store"), settings.ai.agent_consent)?;
    let (kind, path) = role_program(&state, AgentStep::Drafting, false)
        .await
        .map_err(|(kind, unready)| chat_unready("agent", unready.reason, kind, unready))?;
    // An unknown or foreign model falls back to the step's recommended one with a note.
    let Selection { model, fallback } = role_selection(
        &settings.ai.models,
        AgentStep::Drafting,
        settings.ai.agents.drafting,
        kind,
    );
    let mut config = question_chat(kind, path, model);
    config.args = chat_args(&state, kind);
    let emit: Arc<dyn Fn(ChatEvent) + Send + Sync> = Arc::new(move |event| {
        app.emit(EVENT_AGENT, event).ok();
    });
    let session = agent::start(&config, emit)
        .map_err(|m| chat_start_failed("agent", "start_failed", kind, &config.program, m))?;
    let context = agent::build_context(
        &QuestionContext {
            repo: args.repo,
            work: gitoodo_core::work_key::WorkItem::new(
                args.item_kind
                    .unwrap_or(gitoodo_core::model::IssueKind::Issue),
                args.issue_number,
            ),
            issue_title: args.issue_title,
            question: args.question,
            language: args.language,
        },
        settings.ai.append_summary,
    );
    // The person's reference documents: the glossary and those the question names in full.
    let context = gitoodo_core::knowledge::with_section(
        context.clone(),
        &gitoodo_core::knowledge::prompt_section(state.dir(), &[&context]),
    );
    session
        .send(&context)
        .await
        .map_err(|m| error("send_failed", m))?;
    let mut guard = slot.0.lock().await;
    if let Some(old) = guard.replace(session) {
        old.stop().await;
    }
    Ok(fallback)
}

#[tauri::command]
pub async fn agent_chat_send(slot: State<'_, AgentSlot>, text: String) -> Result<(), CmdError> {
    let guard = slot.0.lock().await;
    let session = guard
        .as_ref()
        .ok_or_else(|| error("not_running", "the chat is not running"))?;
    session
        .send(&text)
        .await
        .map_err(|m| error("send_failed", m))
}

/// Stops the chat; a no-op when none runs.
#[tauri::command]
pub async fn agent_chat_stop(slot: State<'_, AgentSlot>) -> Result<(), CmdError> {
    if let Some(session) = slot.0.lock().await.take() {
        session.stop().await;
    }
    Ok(())
}

/// The last complete answer draft in an AI message, parsed in one place (the core).
#[tauri::command]
pub fn agent_parse_draft(text: String) -> Option<AnswerDraft> {
    agent::parse_draft(&text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn store_build_blocks_even_with_consent() {
        assert!(matches!(
            gate(true, true),
            Err(CmdError::Agent {
                reason: "store_build",
                ..
            })
        ));
    }

    #[test]
    fn consent_is_required() {
        assert!(matches!(
            gate(false, false),
            Err(CmdError::Agent {
                reason: "consent_missing",
                ..
            })
        ));
        assert!(gate(false, true).is_ok());
    }

    fn missing() -> AgentReadiness {
        AgentReadiness::NotInstalled {
            reason: "Gemini CLI was not found".into(),
        }
    }

    #[test]
    fn store_build_reports_unavailable() {
        assert!(matches!(
            reply(true, AgentKind::Gemini, missing()),
            AgentStatusReply::UnavailableInStore
        ));
        assert!(matches!(
            reply(false, AgentKind::Gemini, missing()),
            AgentStatusReply::NotInstalled {
                kind: AgentKind::Gemini
            }
        ));
    }

    #[test]
    fn an_agent_that_cannot_run_names_the_reason() {
        let path = PathBuf::from("/bin/codex");
        let ready = AgentReadiness::Ready {
            path: path.clone(),
            version: None,
            login: gitoodo_core::agent::acp::LoginHint::LoggedIn,
        };
        let codex = AgentKind::Codex;
        assert_eq!(ready_program(codex, ready), Ok(path.clone()));
        let missing = ready_program(AgentKind::Gemini, missing()).unwrap_err();
        assert_eq!(missing.reason, "not_installed");
        assert_eq!(missing.fix, Some("npm install -g @google/gemini-cli"));
        let logged_out = AgentReadiness::NotLoggedIn {
            path: path.clone(),
            version: None,
            reason: "run `codex login`".into(),
        };
        assert_eq!(
            ready_program(codex, logged_out),
            Err(Unready {
                reason: "not_logged_in",
                fix: Some("codex login"),
                message: "run `codex login`".to_owned()
            })
        );
    }

    /// The UI words a chat agent's failure from these fields (#338): which agent, the program it
    /// tried and the command that fixes it.
    #[test]
    fn a_chat_agent_error_carries_agent_program_and_fix() {
        let err = chat_start_failed(
            "orchestrator",
            "chat_start_failed",
            AgentKind::ClaudeCode,
            std::path::Path::new("/Users/a/.local/bin/claude"),
            "No such file or directory".into(),
        );
        let wire = serde_json::to_value(&err).unwrap();
        assert_eq!(wire["kind"], "orchestrator");
        assert_eq!(wire["reason"], "chat_start_failed");
        assert_eq!(wire["agent"], "claude_code");
        assert_eq!(wire["program"], "/Users/a/.local/bin/claude");
        assert!(wire.get("fix").is_none());
        let unready = Unready {
            reason: "not_installed",
            fix: Some("npm install -g @openai/codex"),
            message: "Codex was not found".into(),
        };
        let wire = serde_json::to_value(chat_unready(
            "agent",
            "not_installed",
            AgentKind::Codex,
            unready,
        ))
        .unwrap();
        assert_eq!(wire["kind"], "agent");
        assert_eq!(wire["agent"], "codex");
        assert_eq!(wire["fix"], "npm install -g @openai/codex");
        assert!(wire.get("program").is_none());
    }
}
