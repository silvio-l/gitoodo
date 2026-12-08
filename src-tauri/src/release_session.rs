//! The release session by hand (release management rule 11, #1146): from a release in the
//! release view the person opens one of their own sessions (#991) in the repository's working
//! copy or a fresh worktree, either a coding agent that starts on the repository's release task
//! with the release's version, issues and notes, or a plain shell with the same values in its
//! environment. What the session gets is built in `gitoodo_core::orchestration::release_run::
//! session`; this module gathers the facts (the forge read runs in core with the account's token
//! from the system store) and starts the session like "Solve with an agent" does
//! (`crate::stall_session`). The token never reaches the prompt, the files, the environment, a
//! log or the frontend.

use crate::accounts::Accounts;
use crate::agent_session::{
    Prepared, error, forge_label, place_session, trust_for_claude, trusted_folders,
    worker_permissions,
};
use crate::answer::adapter_of;
use crate::commands::AppState;
use crate::error::CmdError;
use crate::labels::{CONFIG_WRITE, orchestration};
use crate::own_session::{GATE, OwnSessionView, ended, launch, records_dir};
use crate::stall_session::pick_agent;
use gitoodo_core::agent::detect::{detect_program_in, search_dirs};
use gitoodo_core::agent::worker::model_for;
use gitoodo_core::agent::{AgentKind, AgentStep};
use gitoodo_core::agent_session::{Access, Workspace, task_command};
use gitoodo_core::orchestration::release_run::{
    self,
    session::{self, GatherError, ReleaseRef, SessionFacts, SessionMode},
};
use gitoodo_core::own_session::OwnSession;
use std::path::Path;
use tauri::State;

/// The release task of a repository as the settings show it.
#[derive(serde::Serialize)]
pub struct ReleaseSessionTask {
    /// The task in effect.
    pub task: String,
    /// It is the default (the repository has none of its own).
    pub default: bool,
    /// The default task, for "Standard-Aufgabe" in the settings.
    pub default_task: &'static str,
}

fn task_view(
    config: &gitoodo_core::orchestration::config::Config,
    account: &str,
    repo: &str,
) -> ReleaseSessionTask {
    let own = config.release_session_task(account, repo);
    ReleaseSessionTask {
        task: session::task_or_default(own).to_owned(),
        default: own.is_none(),
        default_task: session::DEFAULT_TASK,
    }
}

/// The release task of `repo` (its own, else the default).
#[tauri::command]
pub fn release_session_task(
    state: State<'_, AppState>,
    account: String,
    repo: String,
) -> Result<ReleaseSessionTask, CmdError> {
    Ok(task_view(&orchestration(&state)?, &account, &repo))
}

/// Stores the release task of `repo`; `None`, an empty text or the default itself goes back to
/// the default.
#[tauri::command]
pub fn set_release_session_task(
    state: State<'_, AppState>,
    account: String,
    repo: String,
    task: Option<String>,
) -> Result<ReleaseSessionTask, CmdError> {
    let _guard = CONFIG_WRITE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut stored = orchestration(&state)?;
    let task = task.filter(|t| t.trim() != session::DEFAULT_TASK);
    stored
        .set_release_session_task(&account, &repo, task)
        .map_err(|problem| CmdError::Store(problem.to_owned()))?;
    stored.save(state.dir()).map_err(CmdError::Store)?;
    Ok(task_view(&stored, &account, &repo))
}

/// The person's own shell for a plain release session.
pub(crate) fn shell() -> Result<gitoodo_core::agent_session::AgentCommand, CmdError> {
    let dirs = search_dirs();
    let shell = std::env::var("SHELL").ok();
    let comspec = std::env::var("ComSpec").ok();
    session::shell_command(
        cfg!(windows),
        shell.as_deref(),
        comspec.as_deref(),
        &|p: &Path| p.is_file(),
        &|name| detect_program_in(name, &dirs),
    )
    .ok_or_else(|| error("agent_missing", "no shell found"))
}

/// Opens a release session for release `milestone` of `repo`: with [`SessionMode::Agent`] the
/// coding agent (`agent`, else the last one used for the repository) starts on `task` (else the
/// repository's release task) with the release's facts; with [`SessionMode::Terminal`] the
/// person's own shell. Both get the version, the issues and the notes in their environment. A
/// session for the release that still runs is returned instead of a second one.
#[tauri::command]
#[expect(
    clippy::too_many_arguments,
    reason = "one Tauri command, its arguments are the dialog's"
)]
pub async fn release_session_start(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    account: String,
    repo: String,
    milestone: u64,
    mode: SessionMode,
    workspace: Workspace,
    agent: Option<AgentKind>,
    task: Option<String>,
) -> Result<OwnSessionView, CmdError> {
    if cfg!(feature = "store") {
        return Err(error("no_host", "own sessions need the direct build"));
    }
    if workspace == Workspace::Issue {
        return Err(error(
            "worktree_failed",
            "a release session runs in the working copy or a fresh worktree",
        ));
    }
    let _starting = GATE.lock().await;
    let dir = records_dir()?;
    crate::own_session::recover(&dir).await;
    let records = {
        let dir = dir.clone();
        tokio::task::spawn_blocking(move || OwnSession::load_all(&dir))
            .await
            .unwrap_or_default()
    };
    for running in records.into_iter().filter(|s| {
        s.is_of(&account, &repo) && s.release.as_ref().is_some_and(|r| r.milestone == milestone)
    }) {
        if !ended(&running).await {
            return Ok(OwnSessionView::new(&running, false, None));
        }
    }

    let settings = state.snapshot();
    let found = settings
        .accounts
        .iter()
        .find(|a| a.id == account)
        .cloned()
        .ok_or(CmdError::UnknownAccount)?;
    let config = orchestration(&state)?;
    // The program first: a missing agent or shell is said before anything is read or created.
    let program = match mode {
        SessionMode::Agent => Some(pick_agent(&state, Some(&config), &account, &repo, agent)?),
        SessionMode::Terminal => None,
    };
    let command_shell = match mode {
        SessionMode::Terminal => Some(shell()?),
        SessionMode::Agent => None,
    };
    let adapter = adapter_of(&accounts, &state, &account)?;
    let full = release_run::find_repo(adapter.as_ref(), &repo).await?;
    let version = config.version_config(&account, &repo);
    let gathered =
        match session::gather(adapter.as_ref(), found.kind, &full, &version, milestone).await {
            Ok(gathered) => gathered,
            Err(GatherError::Forge(err)) => return Err(err.into()),
            Err(err) => return Err(error("release_missing", err.to_string())),
        };
    let place = place_session(&accounts, &state, &account, &repo, workspace, true).await?;
    let mut facts = SessionFacts::of(&repo, gathered);
    facts.forge = forge_label(found.kind, &found.base_url);
    facts.kind = Some(found.kind);
    facts.folder = place.text.clone();
    facts.base = place.base.clone();
    facts.task = task
        .map(|t| t.trim().to_owned())
        .filter(|t| !t.is_empty() && session::task_problem(t).is_none())
        .unwrap_or_else(|| {
            session::task_or_default(config.release_session_task(&account, &repo)).to_owned()
        });
    facts.language = settings.app_locale().english_name().to_owned();
    facts.tag_prefix.clone_from(&version.tag_prefix);
    let release = ReleaseRef {
        milestone,
        title: facts.version.clone(),
    };

    let (kind, command) = match (program, command_shell) {
        (Some((kind, program)), _) => {
            trust_for_claude(kind, &place.cwd).await;
            let model = model_for(kind, &settings.ai.models, AgentStep::Chat);
            let prompt = session::prompt(&facts);
            // The person's reference documents: the glossary and those the release names in full.
            let prompt = gitoodo_core::knowledge::with_section(
                prompt.clone(),
                &gitoodo_core::knowledge::prompt_section_here(&[&prompt]),
            );
            // The session runs like the repository's workers: same permissions, sandbox and trust.
            let (permissions, git_dir) =
                worker_permissions(&config, &account, &repo, &place.cwd).await;
            let trusted = trusted_folders(&place.cwd, &place.copy);
            let access = Access {
                permissions,
                git_dir: git_dir.as_deref(),
                trusted: &trusted,
            };
            let command = task_command(kind, program, &prompt, model.as_deref(), &access);
            (Some(kind), command)
        }
        (None, Some(command)) => (None, command),
        (None, None) => return Err(error("agent_missing", "no program")),
    };
    let prepared = Prepared {
        kind,
        cwd: place.cwd,
        copy: place.copy,
        branch: place.branch,
        command,
        title: format!("Gitoodo: {repo} {}", facts.version),
        stamp: place.stamp,
        env: session::env(&facts),
        files: session::files(&facts),
        release: Some(release),
    };
    tracing::info!(event = "release_session.start", agent = ?kind, "release session");
    launch(&state, &account, &repo, workspace, None, prepared).await
}
