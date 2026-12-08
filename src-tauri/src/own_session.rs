//! The user's own sessions per repository (#991): the agent session of #433, but in the app.
//! The agent runs under a `gitoodo worker-host` the app starts detached from itself
//! (`gitoodo_core::own_session`), shows as a tile in the repository's work area and is driven
//! there; the dispatcher never sees it. The terminal travels through the same commands as a
//! worker's (`dispatcher_attach` with the key `own:<id>`, see `crate::dispatcher`).
//!
//! Cleanup: once a worktree session's agent is gone (it exited, or the person closed it), its
//! worktree goes with its local branch when that loses nothing; otherwise the record stays as
//! "kept" and the work area offers the choices (`own_session_cleanup`). At start the app also
//! settles leftover session worktrees no running session uses ([`spawn_startup_pass`]).
//!
//! The store builds ship no CLI and may run no process that outlives the app: there the dialog
//! keeps opening the system terminal (`agent_session_open`).

use crate::accounts::Accounts;
use crate::agent_session::{AGENTS, Prepared, error, home, prepare, remember};
use crate::commands::AppState;
use crate::error::CmdError;
use gitoodo_core::agent::AgentKind;
use gitoodo_core::agent::acp::{AgentReadiness, detect_readiness_fast};
use gitoodo_core::agent::detect::search_dirs;
use gitoodo_core::agent::live::LiveState;
use gitoodo_core::agent_session::{Workspace, default_branch};
use gitoodo_core::hygiene::scan::canon;
use gitoodo_core::hygiene::sessions::{self, Place, Settled};
use gitoodo_core::orchestration::dispatch::{handover, worktree};
use gitoodo_core::orchestration::release_run::session::ReleaseRef;
use gitoodo_core::own_session::{self, OwnSession};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Manager as _, Runtime, State};
use tauri_plugin_opener::OpenerExt as _;

/// Held while a session starts and while the startup pass runs: a worktree made for a session
/// that is not recorded yet is never taken for a leftover.
pub(crate) static GATE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// What a kept worktree holds, as the work area shows it.
#[derive(Debug, Clone, Serialize)]
pub struct Holds {
    /// Uncommitted or untracked files.
    pub dirty: bool,
    /// Commits no remote branch has.
    pub commits: u32,
    /// The facts could be read; unknown ones count as work.
    pub known: bool,
    /// The branch the worktree is on now, when its agent switched it away from the session's
    /// branch: "Push as a branch" pushes this one.
    pub switched_to: Option<String>,
    /// Git no longer knows the folder as a worktree (a removal stopped half way); only untracked
    /// leftover files remain, the branch is read from the checkout.
    pub leftover: bool,
}

/// One own session as the work area shows it.
#[derive(Debug, Clone, Serialize)]
pub struct OwnSessionView {
    pub id: String,
    /// The terminal key for `dispatcher_attach` (`own:<id>`).
    pub key: String,
    pub account: String,
    pub repo: String,
    /// `None` for a leftover found without its record.
    pub agent: Option<AgentKind>,
    pub workspace: Workspace,
    pub branch: Option<String>,
    pub issue: Option<u64>,
    /// Epoch milliseconds.
    pub started_at: i64,
    /// The agent ended (or its host is gone, after a reboot); the tile keeps its last screen
    /// until the person closes it.
    pub ended: bool,
    /// The agent is gone and the worktree stays because it holds work: "Clean up…".
    pub kept: bool,
    /// What a kept worktree holds.
    pub holds: Option<Holds>,
    /// A plain shell instead of an agent (a release session in the terminal).
    pub terminal: bool,
    /// The release the session was opened for.
    pub release: Option<ReleaseRef>,
    /// An update replaced the program its host runs (macOS, a host started before the hosts
    /// ran from their own copy, `gitoodo_core::host_program`): the agent and everything it
    /// starts have no local network any more. The tile offers to reconnect the session
    /// ([`own_session_reconnect`]).
    pub network_lost: bool,
    /// Bytes of build output Gitoodo removed from the session's worktree while it sat idle
    /// (`gitoodo_core::hygiene::idle_build`); the tile says so. `None`: nothing went.
    pub build_cleared: Option<u64>,
    /// The repository was renamed on the forge and its folder keeps the old name while this
    /// session runs in it; it is renamed once the session ends (#2527).
    pub holds_rename: bool,
    /// The session's host still runs, but the app lost its socket (its records folder was
    /// deleted by hand, #2582): the tile shows the session as disconnected and offers to
    /// reconnect it ([`own_session_reconnect`]).
    pub detached: bool,
}

impl OwnSessionView {
    pub(crate) fn new(session: &OwnSession, ended: bool, holds: Option<Holds>) -> Self {
        Self {
            id: session.id.clone(),
            key: own_session::key(&session.id),
            account: session.account.clone(),
            repo: session.repo.clone(),
            agent: session.agent,
            workspace: session.workspace,
            branch: session.branch.clone(),
            issue: session.issue,
            started_at: session.started_at,
            ended: ended || session.kept,
            kept: session.kept,
            holds,
            terminal: session.terminal,
            release: session.release.clone(),
            network_lost: false,
            build_cleared: None,
            holds_rename: false,
            detached: false,
        }
    }
}

/// One agent in the dialog's choice.
#[derive(Debug, Clone, Serialize)]
pub struct AgentChoice {
    pub kind: AgentKind,
    pub installed: bool,
    /// Installed and signed in on this computer (#2420).
    pub ready: bool,
    /// How to install it, shown when no agent is ready.
    pub install: &'static str,
}

fn agent_choice(kind: AgentKind, readiness: &AgentReadiness) -> AgentChoice {
    AgentChoice {
        kind,
        installed: !matches!(readiness, AgentReadiness::NotInstalled { .. }),
        ready: matches!(readiness, AgentReadiness::Ready { .. }),
        install: gitoodo_core::agent::acp::worker_binary(kind).install,
    }
}

/// What the start dialog offers.
#[derive(Debug, Clone, Serialize)]
pub struct SessionOptions {
    /// The session runs in the app (direct build with its CLI); else in the system terminal.
    pub in_app: bool,
    pub agents: Vec<AgentChoice>,
}

/// The answer to [`own_session_close`].
#[derive(Debug, Clone, Serialize)]
pub struct CloseReply {
    pub closed: bool,
    /// Not closed: the folder holds changes; the dialog asks first.
    pub unsaved: bool,
    /// Closed, and the worktree stays because it holds work: the list offers "Clean up…".
    pub kept: bool,
}

/// What the person chose in "Clean up…".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CleanupAction {
    /// Opens the worktree folder; it stays.
    Open,
    /// Commits open changes, pushes the branch under its own name, then removes the worktree.
    Push,
    /// Commits open changes, pushes them as `<prefix>-backup/session-…`, then removes it.
    Backup,
    /// Removes the worktree and its local branch with whatever they hold (confirmed in the app).
    Discard,
}

/// The answer to [`own_session_cleanup`].
#[derive(Debug, Clone, Serialize)]
pub struct CleanupReply {
    /// The worktree and the record are gone.
    pub removed: bool,
    /// The branch name on the forge after a push or a backup.
    pub pushed: Option<String>,
}

pub(crate) fn records_dir() -> Result<PathBuf, CmdError> {
    gitoodo_core::paths::state_dir()
        .map(|dir| own_session::dir(&dir))
        .map_err(|e| error("host_failed", e.to_string()))
}

/// The worktree root as configured, expanded; `None` when the configuration cannot be read (then
/// nothing is removed).
pub(crate) fn worktree_root(state: &AppState) -> Option<PathBuf> {
    let config = crate::labels::orchestration(state).ok()?;
    Some(worktree::expand_home(
        &config.dispatch.worktree_root,
        &home(),
    ))
}

/// Whether own sessions can run in the app: never in a store build, else when the CLI that hosts
/// them is found.
fn in_app() -> bool {
    !cfg!(feature = "store") && crate::orchestrator::cli().is_ok()
}

/// The agents for the start dialog, with whether each one is installed and signed in (#2420).
#[tauri::command]
pub async fn agent_session_options(state: State<'_, AppState>) -> Result<SessionOptions, CmdError> {
    let programs = crate::agent::agent_programs(&state);
    let mut agents = Vec::with_capacity(AGENTS.len());
    for kind in AGENTS {
        let readiness = detect_readiness_fast(kind, &programs).await;
        agents.push(agent_choice(kind, &readiness));
    }
    Ok(SessionOptions {
        in_app: in_app(),
        agents,
    })
}

/// How the host of a session is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Host {
    /// It answers on its socket and its agent runs.
    Runs,
    /// It runs, but its socket is gone (#2582): the app cannot reach it any more.
    Detached,
    /// It is gone, or its agent ended.
    Gone,
}

/// How the host of `session` is. A kept record has no host.
pub(crate) async fn host_of(session: &OwnSession) -> Host {
    if session.kept {
        return Host::Gone;
    }
    if let Some(info) = gitoodo_core::worker_host_client::info(&session.socket).await {
        return if info.exited { Host::Gone } else { Host::Runs };
    }
    let session = session.clone();
    let runs = tokio::task::spawn_blocking(move || session.host_runs())
        .await
        .unwrap_or(false);
    if runs { Host::Detached } else { Host::Gone }
}

/// Whether the host of `session` is gone or its agent ended. A host that runs without its
/// socket has not ended: its folder is still in use.
pub(crate) async fn ended(session: &OwnSession) -> bool {
    host_of(session).await == Host::Gone
}

/// Brings back the records of sessions whose host still runs but whose record went (its folder
/// was deleted by hand, #2582), from their mirror copies; copies of ended ones go. A session is
/// never lost silently: it shows again, disconnected when its socket went too.
pub(crate) async fn recover(dir: &Path) {
    let found = {
        let dir = dir.to_path_buf();
        tokio::task::spawn_blocking(move || own_session::orphans(&dir))
            .await
            .unwrap_or_default()
    };
    for session in found {
        let host = host_of(&session).await;
        let dir = dir.to_path_buf();
        let _ = tokio::task::spawn_blocking(move || {
            if host == Host::Gone {
                OwnSession::forget_mirror(&dir, &session.id);
            } else if let Err(e) = session.save(&dir) {
                tracing::warn!(event = "own_session.restore_failed", error = %e, "session record not restored");
            } else {
                tracing::info!(event = "own_session.restored", detached = host == Host::Detached, "session record restored from its copy");
            }
        })
        .await;
    }
}

/// After the agent is gone (blocking): a worktree that holds nothing goes with its branch and
/// the record; one with work stays and the record is marked kept. A session in the working copy
/// is simply forgotten. Returns whether the record stays.
fn finish(dir: &Path, session: &OwnSession, root: Option<&Path>) -> bool {
    if session.workspace == Workspace::Worktree {
        let settled = match root {
            Some(root) => own_session::settle_worktree(session, root),
            None => Err("the worktree root is not known".to_owned()),
        };
        let keep = match settled {
            Ok(Settled::Removed) => false,
            Ok(Settled::Kept(_) | Settled::Running) => true,
            Err(e) => {
                tracing::warn!(event = "own_session.worktree_kept", error = %e, "session worktree left as it is");
                true
            }
        };
        if keep {
            let kept = OwnSession {
                kept: true,
                ..session.clone()
            };
            if let Err(e) = kept.save(dir) {
                tracing::warn!(event = "own_session.record_failed", error = %e, "kept session not recorded");
            }
            tracing::info!(
                event = "own_session.worktree_kept",
                "session worktree holds work; kept for the person"
            );
            return true;
        }
        tracing::info!(
            event = "own_session.worktree_removed",
            "session worktree held nothing; removed"
        );
    }
    OwnSession::remove(dir, &session.id);
    false
}

fn holds_of(session: &OwnSession, root: Option<&Path>) -> Option<Holds> {
    let tree = own_session::worktree_of(session, root?)?;
    Some(Holds {
        dirty: tree.facts.dirty,
        commits: tree.facts.unique_commits,
        known: tree.facts.known,
        leftover: tree.leftover,
        switched_to: tree.branch.filter(|_| tree.switched),
    })
}

/// The own sessions of `account`/`repo`, oldest first. A worktree session whose agent ended is
/// settled here ([`finish`]): it goes when nothing is lost, else it shows as kept.
#[tauri::command]
pub async fn own_session_list(
    app: AppHandle,
    state: State<'_, AppState>,
    account: String,
    repo: String,
) -> Result<Vec<OwnSessionView>, CmdError> {
    let Ok(dir) = records_dir() else {
        return Ok(Vec::new());
    };
    let root = worktree_root(&state);
    recover(&dir).await;
    let records = {
        let dir = dir.clone();
        tokio::task::spawn_blocking(move || OwnSession::load_all(&dir))
            .await
            .unwrap_or_default()
    };
    let waiting = crate::repo_renames::waiting_folders(state.dir(), &account, &repo);
    let mut views = Vec::new();
    for session in records.into_iter().filter(|s| s.is_of(&account, &repo)) {
        let host = host_of(&session).await;
        let done = host == Host::Gone;
        let holds_rename = own_session::works_in(&session, &waiting);
        if done && holds_rename {
            // The folders it held may move now.
            crate::repo_renames::follow_after_session(&app);
        }
        if done && !session.kept && session.workspace == Workspace::Worktree {
            // The agent exited: its host only keeps the last screen.
            gitoodo_core::worker_host_client::kill(session.socket.clone()).await;
            let (records, at) = (dir.clone(), root.clone());
            let record = session.clone();
            let stays =
                tokio::task::spawn_blocking(move || finish(&records, &record, at.as_deref()))
                    .await
                    .unwrap_or(true);
            if !stays {
                continue;
            }
            let kept = OwnSession {
                kept: true,
                ..session
            };
            let holds = holds_in(&kept, root.clone()).await;
            let mut view = OwnSessionView::new(&kept, true, holds);
            view.build_cleared = own_session::build_cleared(&dir, &kept.id).map(|b| b.bytes);
            views.push(view);
            continue;
        }
        let holds = if session.kept {
            holds_in(&session, root.clone()).await
        } else {
            None
        };
        let mut view = OwnSessionView::new(&session, done, holds);
        view.holds_rename = !done && holds_rename;
        view.detached = host == Host::Detached;
        view.network_lost =
            host == Host::Runs && reconnectable(&session) && network_lost(&session).await;
        view.build_cleared = own_session::build_cleared(&dir, &session.id).map(|b| b.bytes);
        views.push(view);
    }
    Ok(views)
}

/// What one running own session's agent does right now, for the sidebar's ring.
#[derive(Debug, Clone, Serialize)]
pub struct OwnSessionLive {
    pub account: String,
    /// `owner/name`.
    pub repo: String,
    pub state: LiveState,
}

/// What the agents of all running own sessions do right now, over every repository: the state
/// their terminals show (status sequence or window title, read by their hosts), or, where the
/// terminal shows none, working while it prints
/// ([`gitoodo_core::agent::live::own_session_state`], #2279). Plain shells, kept records and
/// silent sessions whose terminal says nothing are left out. Reads only: nothing is
/// settled or removed here, that stays with [`own_session_list`].
#[tauri::command]
pub async fn own_session_live() -> Vec<OwnSessionLive> {
    let Ok(dir) = records_dir() else {
        return Vec::new();
    };
    recover(&dir).await;
    let records = tokio::task::spawn_blocking(move || OwnSession::load_all(&dir))
        .await
        .unwrap_or_default();
    let mut out = Vec::new();
    for session in records {
        if session.kept || session.terminal || session.agent.is_none() {
            continue;
        }
        let Some(info) = gitoodo_core::worker_host_client::info(&session.socket).await else {
            continue;
        };
        if info.exited {
            continue;
        }
        if let Some(state) = gitoodo_core::agent::live::own_session_state(info.live, info.silent_ms)
        {
            out.push(OwnSessionLive {
                account: session.account,
                repo: session.repo,
                state,
            });
        }
    }
    out
}

/// Whether `session` can be reconnected: a running agent session (a plain shell has no session
/// to resume).
const fn reconnectable(session: &OwnSession) -> bool {
    !session.kept && !session.terminal && session.agent.is_some()
}

/// Whether an update replaced the program the host of `session` runs
/// (`gitoodo_core::host_program::replaced`).
async fn network_lost(session: &OwnSession) -> bool {
    let Some(info) = gitoodo_core::worker_host_client::info(&session.socket).await else {
        return false;
    };
    tokio::task::spawn_blocking(move || gitoodo_core::host_program::replaced(info.pid))
        .await
        .unwrap_or(false)
}

async fn holds_in(session: &OwnSession, root: Option<PathBuf>) -> Option<Holds> {
    let session = session.clone();
    tokio::task::spawn_blocking(move || holds_of(&session, root.as_deref()))
        .await
        .ok()
        .flatten()
}

/// Starts an own session of `repo` with `agent` in `workspace` and remembers both choices.
#[tauri::command]
pub async fn own_session_start(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    account: String,
    repo: String,
    workspace: Workspace,
    issue: Option<u64>,
    agent: Option<AgentKind>,
) -> Result<OwnSessionView, CmdError> {
    if cfg!(feature = "store") {
        return Err(error("no_host", "own sessions need the direct build"));
    }
    let _starting = GATE.lock().await;
    let prepared = prepare(&accounts, &state, &account, &repo, workspace, issue, agent).await?;
    launch(&state, &account, &repo, workspace, issue, prepared).await
}

/// Runs a prepared session under its own detached `gitoodo worker-host` and records it; the
/// caller holds [`GATE`]. A fresh worktree made for it goes again when the start fails. The
/// workspace and the agent are remembered for the start dialog, but never for a session in an
/// issue's worktree, which the dialog does not offer.
pub(crate) async fn launch(
    state: &AppState,
    account: &str,
    repo: &str,
    workspace: Workspace,
    issue: Option<u64>,
    prepared: Prepared,
) -> Result<OwnSessionView, CmdError> {
    let started_at = time::OffsetDateTime::now_utc().unix_timestamp() * 1000;
    let git = git_env(state);
    let started = run_host(account, repo, workspace, issue, &prepared, started_at, git).await;
    let session = match started {
        Ok(session) => session,
        Err((session, message)) => {
            // A worktree made for this session alone goes again (it holds nothing yet); an
            // issue's worktree stays for its workers.
            if let Some(session) = session
                && session.workspace == Workspace::Worktree
                && session.branch.is_some()
            {
                let root = worktree_root(state);
                let _ = tokio::task::spawn_blocking(move || {
                    if let Some(root) = root {
                        let _ = own_session::settle_worktree(&session, &root);
                    }
                })
                .await;
            }
            tracing::warn!(event = "own_session.start_failed", error = %message, "own session did not start");
            return Err(error("host_failed", message));
        }
    };
    tracing::info!(event = "own_session_started", agent = ?prepared.kind, "own session started");
    if workspace != Workspace::Issue
        && let Some(kind) = prepared.kind
    {
        remember(state, account, repo, workspace, kind)?;
    }
    Ok(OwnSessionView::new(&session, false, None))
}

/// The git configuration a session started now gets (`gitoodo_core::session_git`): on every
/// forge host with an orchestrator account, a plain `git push` authenticates as that account
/// through the token-reading `gitoodo` as credential helper, not with what the machine's keychain
/// holds for the host. Empty without such an account or without the CLI. Holds no token.
pub(crate) fn git_env(state: &AppState) -> GitEnv {
    let Ok(cli) = crate::orchestrator::cli() else {
        return GitEnv(Vec::new());
    };
    let Ok(config) = crate::labels::orchestration(state) else {
        return GitEnv(Vec::new());
    };
    let cli = gitoodo_core::cli_install::token_reading_cli(&cli);
    let origins: Vec<String> =
        gitoodo_core::session_git::routes(&config, &state.snapshot().accounts)
            .into_iter()
            .map(|r| r.origin)
            .collect();
    GitEnv(gitoodo_core::session_git::config_pairs(&origins, &cli))
}

/// The git configuration pairs of [`git_env`], set after the session's own ones.
pub(crate) struct GitEnv(Vec<(String, String)>);

impl GitEnv {
    /// The environment entries for a session whose environment so far is `env`.
    fn apply(self, env: &mut Vec<(String, String)>) {
        let extra = gitoodo_core::session_git::config_env(
            |name| {
                env.iter()
                    .rev()
                    .find(|(k, _)| k == name)
                    .map(|(_, v)| v.clone())
            },
            &self.0,
        );
        gitoodo_core::session_git::merge_into(env, extra);
    }

    /// The git configuration pairs (for the launcher script of a session in the system terminal).
    pub(crate) fn pairs(&self) -> &[(String, String)] {
        &self.0
    }
}

/// Starts `prepared` under a new detached `gitoodo worker-host` and records it as a session
/// started at `started_at` (epoch ms), with `git` as its git configuration. On failure: the
/// record that was meant (when it got that far) and what went wrong; nothing is recorded then.
async fn run_host(
    account: &str,
    repo: &str,
    workspace: Workspace,
    issue: Option<u64>,
    prepared: &Prepared,
    started_at: i64,
    git: GitEnv,
) -> Result<OwnSession, (Option<Box<OwnSession>>, String)> {
    let exe = crate::orchestrator::cli().map_err(|_| (None, "no gitoodo CLI".to_owned()))?;
    let dir = records_dir().map_err(|e| (None, e.to_string()))?;
    let id = handover::new_host_id().ok_or_else(|| (None, "no random id".to_owned()))?;
    let path = own_session::session_path(&prepared.command.program, &search_dirs());
    let mut env = own_session::session_env(std::env::vars_os(), path);
    env.extend(prepared.env.iter().cloned());
    if !prepared.files.is_empty() {
        let (dir, id, files) = (dir.clone(), id.clone(), prepared.files.clone());
        let written = tokio::task::spawn_blocking(move || {
            own_session::write_files(&dir, &id, &files).map_err(|e| e.to_string())
        })
        .await
        .unwrap_or_else(|e| Err(e.to_string()))
        .map_err(|e| (None, e))?;
        env.extend(written);
    }
    git.apply(&mut env);
    let spec = handover::HostSpec {
        program: prepared.command.program.to_string_lossy().into_owned(),
        args: prepared.command.args.clone(),
        cwd: prepared.cwd.clone(),
        env,
        clean_env: true,
        agent: prepared.kind,
        transcript: None,
        socket: handover::host_socket(&dir, &id),
        runs_dir: dir.clone(),
        host_id: id.clone(),
        orphan_secs: own_session::NEVER_ORPHAN,
        supervisor_pid: None,
    };
    let session = OwnSession {
        version: own_session::RECORD_VERSION,
        id: id.clone(),
        account: account.to_owned(),
        repo: repo.to_owned(),
        agent: prepared.kind,
        workspace,
        cwd: prepared.cwd.clone(),
        copy: prepared.copy.clone(),
        branch: prepared.branch.clone(),
        issue,
        started_at,
        socket: spec.socket.clone(),
        kept: false,
        terminal: prepared.kind.is_none(),
        release: prepared.release.clone(),
        host_pid: None,
        host_started: None,
        agent_pid: None,
        agent_started: None,
    };
    let started = {
        let (dir, session) = (dir.clone(), session.clone());
        tokio::task::spawn_blocking(move || {
            own_session::ensure_dir(&dir).map_err(|e| e.to_string())?;
            let (pid, line) = gitoodo_core::worker_host_client::launch(&exe, &spec)?;
            // The ids let a host be found and ended without its socket (#2582).
            // With their start times an id the system gives again later is not taken for them.
            let started = |pid: u32| own_session::process(pid).map(|p| p.started);
            let session = OwnSession {
                host_pid: Some(pid),
                host_started: started(pid),
                agent_pid: line.agent_pid,
                agent_started: line.agent_pid.and_then(started),
                ..session
            };
            session.save(&dir).map_err(|e| e.to_string())?;
            Ok(session)
        })
        .await
        .unwrap_or_else(|e| Err(e.to_string()))
    };
    match started {
        Ok(started) => Ok(started),
        Err(message) => Err((Some(Box::new(session)), message)),
    }
}

/// How long a reconnect waits for the old agent to end before the new one starts in its folder.
const OLD_HOST_WAIT: std::time::Duration = std::time::Duration::from_secs(5);

/// What the primer says about the folder of a session that is reconnected.
fn folder_text(session: &OwnSession, base: &str) -> String {
    let at = session.cwd.display();
    match (session.workspace, &session.branch) {
        (Workspace::LocalCopy, _) => format!("{at} (the repository's own working copy)"),
        (Workspace::Worktree, Some(branch)) if !base.is_empty() => {
            format!("{at} (the session's worktree on its branch {branch} from {base})")
        }
        (Workspace::Worktree, Some(branch)) => {
            format!("{at} (the session's worktree on its branch {branch})")
        }
        _ => format!("{at} (the session's worktree)"),
    }
}

/// Reconnects the own session `id` whose host an update cut off from the local network
/// ([`OwnSessionView::network_lost`]) or whose socket the app lost
/// ([`OwnSessionView::detached`], #2582): its agent ends (without a socket through its process
/// ids, [`own_session::stop_host`]) and starts again under a new host, which runs from the
/// current build's own copy (`gitoodo_core::host_program`), in the same folder on the same
/// branch, resuming its conversation (Claude Code `--resume`, Codex `resume`; Gemini CLI and a
/// session that is not found start afresh with the primer). A plain shell starts afresh in its
/// folder. The folder is never settled or removed here. Returns the new session, which takes
/// the old one's place, with a new record.
#[tauri::command]
pub async fn own_session_reconnect(
    state: State<'_, AppState>,
    id: String,
) -> Result<OwnSessionView, CmdError> {
    if cfg!(feature = "store") {
        return Err(error("no_host", "own sessions need the direct build"));
    }
    let _starting = GATE.lock().await;
    let dir = records_dir()?;
    recover(&dir).await;
    let session = OwnSession::load(&dir, &id)
        .ok_or_else(|| error("session_gone", "the session is not there any more"))?;
    if session.kept {
        return Err(error(
            "not_reconnectable",
            "only a running session reconnects",
        ));
    }
    let mut prepared = match session.agent {
        Some(kind) if !session.terminal => prepare_again(&state, &session, kind).await?,
        _ => crate::terminal_session::prepared_again(&session)?,
    };
    // The old agent ends first: two agents on one conversation would write over each other.
    stop(&session).await;
    let waited = tokio::time::Instant::now();
    while waited.elapsed() < OLD_HOST_WAIT && host_of(&session).await != Host::Gone {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    let resumed = match session.agent.filter(|_| !session.terminal) {
        Some(kind) => {
            let found = {
                let (folder, since) = (session.cwd.clone(), session.started_at / 1000);
                tokio::task::spawn_blocking(move || {
                    gitoodo_core::agent::resume::latest_in(
                        &gitoodo_core::agent::cleanup::Homes::from_env(),
                        kind,
                        &folder,
                        since,
                    )
                })
                .await
                .ok()
                .flatten()
            };
            prepared.command = gitoodo_core::agent_session::launch::resumed_command(
                kind,
                prepared.command,
                found.as_deref(),
            );
            found.is_some()
        }
        None => false,
    };
    let started = run_host(
        &session.account,
        &session.repo,
        session.workspace,
        session.issue,
        &prepared,
        session.started_at,
        git_env(&state),
    )
    .await;
    match started {
        Ok(new) => {
            // The old host only kept the last screen; its record gives way to the new one.
            stop(&session).await;
            OwnSession::remove(&dir, &session.id);
            tracing::info!(event = "own_session.reconnected", agent = ?session.agent, resumed, "own session reconnected");
            Ok(OwnSessionView::new(&new, false, None))
        }
        Err((_, message)) => {
            // The old record stays: the list shows the session as ended and settles its folder
            // the usual way, keeping any work in it.
            tracing::warn!(event = "own_session.reconnect_failed", error = %message, "own session could not be reconnected");
            Err(error("host_failed", message))
        }
    }
}

/// The agent session `session` prepared again in its folder, on its branch, for its issue.
async fn prepare_again(
    state: &AppState,
    session: &OwnSession,
    kind: AgentKind,
) -> Result<Prepared, CmdError> {
    let base = {
        let session = session.clone();
        tokio::task::spawn_blocking(move || own_session::comparison_base(&session))
            .await
            .ok()
            .flatten()
            .unwrap_or_default()
    };
    let place = crate::agent_session::Place {
        cwd: session.cwd.clone(),
        copy: session.copy.clone(),
        text: folder_text(session, &base),
        base,
        branch: session.branch.clone(),
        stamp: crate::agent_session::stamp(),
    };
    let mut prepared = crate::agent_session::prepare_in(
        state,
        &session.account,
        &session.repo,
        session.issue,
        kind,
        place,
    )
    .await?;
    prepared.release.clone_from(&session.release);
    Ok(prepared)
}

/// Ends the host of `session` through its socket, and only when its socket does not answer
/// through its recorded processes (#2582, [`own_session::stop_host`]).
pub(crate) async fn stop(session: &OwnSession) {
    if gitoodo_core::worker_host_client::info(&session.socket)
        .await
        .is_some()
    {
        gitoodo_core::worker_host_client::kill(session.socket.clone()).await;
    } else if session.host_pid.is_some() {
        let session = session.clone();
        let _ = tokio::task::spawn_blocking(move || own_session::stop_host(&session)).await;
    }
}

/// Ends the own session `id`. Without `confirmed` a session whose folder holds changes stays and
/// the answer says so, so the dialog asks first. A session worktree with no work of its own goes
/// with its branch; one with work stays as kept, with the cleanup choices in the list.
#[tauri::command]
pub async fn own_session_close(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    confirmed: bool,
) -> Result<CloseReply, CmdError> {
    let dir = records_dir()?;
    let Some(session) = OwnSession::load(&dir, &id) else {
        return Ok(CloseReply {
            closed: true,
            unsaved: false,
            kept: false,
        });
    };
    if session.kept {
        return Ok(CloseReply {
            closed: true,
            unsaved: false,
            kept: true,
        });
    }
    if !confirmed {
        let check = session.clone();
        let unsaved = tokio::task::spawn_blocking(move || own_session::has_unsaved_work(&check))
            .await
            .unwrap_or(true);
        if unsaved {
            return Ok(CloseReply {
                closed: false,
                unsaved: true,
                kept: false,
            });
        }
    }
    stop(&session).await;
    let root = worktree_root(&state);
    let kept = tokio::task::spawn_blocking(move || finish(&dir, &session, root.as_deref()))
        .await
        .map_err(|e| error("host_failed", e.to_string()))?;
    tracing::info!(event = "own_session_closed", kept, "own session closed");
    // A folder a repository rename waited for may move now (#2527).
    crate::repo_renames::follow_locally(&app);
    Ok(CloseReply {
        closed: true,
        unsaved: false,
        kept,
    })
}

/// "Clean up…" of a kept session worktree: open its folder, push its branch, back it up or
/// discard it. Pushes go with the account's token from the system store through core; the token
/// never reaches the frontend, a log or an error text.
#[tauri::command]
pub async fn own_session_cleanup(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    action: CleanupAction,
) -> Result<CleanupReply, CmdError> {
    let dir = records_dir()?;
    let session =
        OwnSession::load(&dir, &id).ok_or_else(|| error("cleanup_failed", "session not found"))?;
    if !ended(&session).await {
        return Err(error("cleanup_failed", "the session still runs"));
    }
    if action == CleanupAction::Open {
        app.opener()
            .open_path(session.cwd.to_string_lossy(), None::<&str>)
            .map_err(|e| error("cleanup_failed", e.to_string()))?;
        return Ok(CleanupReply {
            removed: false,
            pushed: None,
        });
    }
    let root = worktree_root(&state)
        .ok_or_else(|| error("cleanup_failed", "the worktree root is not known"))?;
    let tree = {
        let (session, root) = (session.clone(), root.clone());
        tokio::task::spawn_blocking(move || own_session::worktree_of(&session, &root))
            .await
            .map_err(|e| error("cleanup_failed", e.to_string()))?
    };
    let Some(tree) = tree else {
        // Gone already: nothing left to clean.
        OwnSession::remove(&dir, &id);
        return Ok(CleanupReply {
            removed: true,
            pushed: None,
        });
    };
    let pushed = match action {
        CleanupAction::Push | CleanupAction::Backup => {
            Some(push(&app, &state, &session, &tree, &root, action).await?)
        }
        CleanupAction::Open | CleanupAction::Discard => None,
    };
    let removed = {
        let (tree, root) = (tree.clone(), root.clone());
        tokio::task::spawn_blocking(move || sessions::discard(&tree, &root))
            .await
            .map_err(|e| error("cleanup_failed", e.to_string()))?
    };
    removed.map_err(|e| error("cleanup_failed", e))?;
    OwnSession::remove(&dir, &id);
    tracing::info!(event = "own_session.cleanup", action = ?action, "kept session worktree cleaned up");
    Ok(CleanupReply {
        removed: true,
        pushed,
    })
}

/// Commits open changes of `tree` (Gitoodo author, no hooks) and pushes its branch to the forge,
/// under its own name or as a backup branch. Returns the remote branch name.
async fn push<R: Runtime>(
    app: &AppHandle<R>,
    state: &AppState,
    session: &OwnSession,
    tree: &sessions::SessionTree,
    root: &Path,
    action: CleanupAction,
) -> Result<String, CmdError> {
    use gitoodo_core::worker_pr::{push_ref, push_username, remote_url};
    let fail = |e: String| error("cleanup_failed", e);
    let branch = tree
        .branch
        .clone()
        .ok_or_else(|| fail("no branch to push".into()))?;
    let settings = state.snapshot();
    let account = settings
        .accounts
        .iter()
        .find(|a| a.id == session.account)
        .cloned()
        .ok_or_else(|| fail("the account of this session is not connected".into()))?;
    let prefix = crate::labels::orchestration(state)
        .map(|c| c.dispatch.branch_prefix)
        .unwrap_or_else(|_| "gitoodo".to_owned());
    let remote = if action == CleanupAction::Backup {
        let stamp = time::OffsetDateTime::now_utc().unix_timestamp().to_string();
        // Named after the session, also when its agent switched to another branch.
        let session_branch = session.branch.as_deref().unwrap_or(&branch);
        sessions::backup_name(session_branch, &prefix, &stamp)
    } else {
        branch.clone()
    };
    // A leftover folder has no repository any more: its branch is pushed as it is.
    if !tree.missing && !tree.leftover {
        let (path, root, prefix) = (tree.path.clone(), root.to_path_buf(), prefix.clone());
        tokio::task::spawn_blocking(move || {
            let guard = gitoodo_core::hygiene::apply::Guard {
                root: &root,
                prefix: &prefix,
            };
            gitoodo_core::hygiene::apply::commit_unsaved(&path, &guard)
        })
        .await
        .map_err(|e| fail(e.to_string()))?
        .map_err(fail)?;
    }
    let url = remote_url(&account.base_url, &session.repo).map_err(|e| fail(e.to_string()))?;
    let token = app.state::<Accounts>().token(&account).map_err(fail)?;
    let user = push_username(account.kind, &account.login);
    let askpass = crate::orchestrator::cli().map_err(|e| fail(e.to_string()))?;
    push_ref(
        &tree.checkout,
        &url,
        &format!("refs/heads/{branch}"),
        &remote,
        None,
        (&user, &token, &askpass),
    )
    .await
    .map_err(|e| fail(e.to_string()))?;
    tracing::info!(
        event = "own_session.pushed",
        backup = action == CleanupAction::Backup,
        "kept session worktree pushed"
    );
    Ok(remote)
}

/// The startup pass, off the start-up path, then the sweep of unused host program copies
/// (`gitoodo_core::host_program::sweep`): leftover session worktrees of the configured
/// repositories that no running session uses are settled like a session that ends. Clean ones go
/// silently; those with work get a kept record once, so their repository lists them.
pub fn spawn_startup_pass<R: Runtime>(app: &AppHandle<R>) {
    if cfg!(feature = "store") {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        if let Err(e) = startup_pass(&app).await {
            tracing::warn!(event = "own_session.startup_pass_failed", error = %e, "session worktrees not checked");
        }
        // The hosts' program copies of earlier builds that no process runs any more (macOS),
        // also without a dispatcher; the copy of this build stays.
        let cli = crate::orchestrator::cli().ok();
        let _ =
            tokio::task::spawn_blocking(move || gitoodo_core::host_program::sweep(cli.as_deref()))
                .await;
    });
}

async fn startup_pass<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
    let state = app.state::<AppState>();
    let settings = state.snapshot();
    let config = crate::labels::orchestration(&state).map_err(|e| e.to_string())?;
    let root = worktree::expand_home(&config.dispatch.worktree_root, &home());
    let dir = records_dir().map_err(|e| e.to_string())?;
    let _gate = GATE.lock().await;
    // A session whose record went by hand keeps its worktree: its host may still run (#2582).
    recover(&dir).await;
    let records = {
        let dir = dir.clone();
        tokio::task::spawn_blocking(move || OwnSession::load_all(&dir))
            .await
            .map_err(|e| e.to_string())?
    };
    // Worktrees of records count as theirs: a running one is untouched, an ended one is settled
    // by the list; the pass only adds what no record covers.
    let mut covered = Vec::new();
    let mut running = Vec::new();
    for session in &records {
        covered.push(canon(&session.cwd));
        if !ended(session).await {
            running.push(canon(&session.cwd));
        }
    }
    let mut copies = Vec::new();
    for repo in &config.repos {
        let Some(account) = settings.accounts.iter().find(|a| a.id == repo.account_id) else {
            continue;
        };
        let copy = config
            .local_copy(&home(), &account.id, &account.base_url, &repo.full_name)
            .path;
        copies.push((account.id.clone(), repo.full_name.clone(), copy));
    }
    let now = time::OffsetDateTime::now_utc().unix_timestamp() * 1000;
    tokio::task::spawn_blocking(move || {
        let (mut removed, mut kept) = (0_usize, 0_usize);
        for (account, repo, copy) in copies {
            if !copy.join(".git").exists() {
                continue;
            }
            let base = default_branch(&copy).unwrap_or_default();
            let place = Place {
                root: &root,
                base: &base,
            };
            let busy = |path: &Path| {
                let path = canon(path);
                running.contains(&path) || covered.contains(&path)
            };
            let out = sessions::pass(std::slice::from_ref(&copy), &place, &busy);
            removed += out.removed.len();
            for error in &out.errors {
                tracing::warn!(event = "own_session.startup_pass_error", error = %error, "session worktree left as it is");
            }
            for tree in out.kept {
                let Some(id) = handover::new_host_id() else {
                    continue;
                };
                let record = own_session::leftover_record(&id, &account, &repo, &tree, &dir, now);
                if record.save(&dir).is_ok() {
                    kept += 1;
                }
            }
        }
        tracing::info!(event = "own_session.startup_pass", removed, kept, "leftover session worktrees settled");
    })
    .await
    .map_err(|e| e.to_string())
}

/// The socket of own session `key` (`own:<id>`); `None` for a worker key.
pub(crate) fn socket_of_key(key: &str) -> Option<Result<PathBuf, ()>> {
    let id = own_session::id_of_key(key)?;
    let found = records_dir()
        .ok()
        .and_then(|dir| OwnSession::load(&dir, id))
        .map(|s| s.socket);
    Some(found.ok_or(()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gitoodo_core::agent::acp::LoginHint;

    /// A stand-in for a running host: a process whose command line names `worker-host`.
    #[cfg(unix)]
    fn fake_host() -> std::process::Child {
        std::process::Command::new("/bin/sh")
            .args(["-c", "sleep 60; :", "worker-host"])
            .spawn()
            .unwrap()
    }

    #[cfg(unix)]
    fn record(dir: &Path, id: &str, host: Option<u32>) -> OwnSession {
        OwnSession {
            version: own_session::RECORD_VERSION,
            id: id.into(),
            account: "a".into(),
            repo: "o/r".into(),
            agent: Some(AgentKind::ClaudeCode),
            workspace: Workspace::LocalCopy,
            cwd: dir.to_path_buf(),
            copy: dir.to_path_buf(),
            branch: None,
            issue: None,
            started_at: 1,
            socket: handover::host_socket(dir, id),
            kept: false,
            terminal: false,
            release: None,
            host_started: host.and_then(own_session::process).map(|p| p.started),
            host_pid: host,
            agent_pid: None,
            agent_started: None,
        }
    }

    #[cfg(unix)]
    async fn gone_soon(session: &OwnSession) -> bool {
        for _ in 0..50 {
            if host_of(session).await == Host::Gone {
                return true;
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
        false
    }

    /// #2582: a host whose record went with its folder is found again and shows as
    /// disconnected, not as ended; one that ended leaves nothing behind.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_host_without_its_record_is_found_again_as_disconnected() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join(own_session::DIR);
        let mut host = fake_host();
        let running = record(tmp.path(), "w-00000000000a", Some(host.id()));
        running.save(&dir).unwrap();
        let gone = record(tmp.path(), "w-00000000000b", None);
        gone.save(&dir).unwrap();

        std::fs::remove_dir_all(&dir).unwrap();
        assert!(OwnSession::load_all(&dir).is_empty());
        recover(&dir).await;

        let found = OwnSession::load_all(&dir);
        assert_eq!(
            found,
            vec![running.clone()],
            "only the running host comes back"
        );
        assert_eq!(host_of(&found[0]).await, Host::Detached);
        assert!(!ended(&found[0]).await, "its folder is still in use");
        assert!(own_session::orphans(&dir).is_empty());
        assert!(
            OwnSession::load(&own_session::mirror_dir(&dir), "w-00000000000b").is_none(),
            "the copy of an ended session goes"
        );
        stop(&found[0]).await;
        let _ = host.wait();
    }

    /// #2582: a host with its record whose socket was deleted shows as disconnected and can be
    /// ended without its socket, as a reconnect does before it starts the new host.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_host_whose_socket_was_deleted_is_disconnected_and_can_be_ended() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join(own_session::DIR);
        let mut host = fake_host();
        let session = record(tmp.path(), "w-00000000000c", Some(host.id()));
        session.save(&dir).unwrap();
        assert!(!session.socket.exists());
        assert_eq!(host_of(&session).await, Host::Detached);

        let reaped = std::thread::spawn(move || host.wait());
        stop(&session).await;
        assert!(gone_soon(&session).await, "the old host ended");
        assert!(reaped.join().unwrap().is_ok());
        assert!(ended(&session).await);
    }

    #[test]
    fn agent_choice_marks_only_installed_and_signed_in_agents_ready() {
        let ready = agent_choice(
            AgentKind::Antigravity,
            &AgentReadiness::Ready {
                path: PathBuf::from("/usr/local/bin/agy"),
                version: None,
                login: LoginHint::LoggedIn,
            },
        );
        assert_eq!(ready.kind, AgentKind::Antigravity);
        assert!(ready.installed);
        assert!(ready.ready);
        assert!(!ready.install.is_empty());

        let signed_out = agent_choice(
            AgentKind::Codex,
            &AgentReadiness::NotLoggedIn {
                path: PathBuf::from("/usr/local/bin/codex"),
                version: None,
                reason: "not logged in".into(),
            },
        );
        assert!(signed_out.installed);
        assert!(!signed_out.ready);

        let missing = agent_choice(
            AgentKind::Pi,
            &AgentReadiness::NotInstalled {
                reason: "missing".into(),
            },
        );
        assert!(!missing.installed);
        assert!(!missing.ready);
    }
}
