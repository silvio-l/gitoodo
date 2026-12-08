//! Agent session per repository (#433): opens the user's own coding agent in the system
//! terminal, in the repo's working copy or a fresh worktree, with the Gitoodo primer. What runs
//! is decided in `gitoodo_core::agent_session` as data; this module only gathers the facts,
//! writes the launcher script and spawns the terminal. The session is a separate OS process, so
//! closing it never touches dispatcher workers (`docs/agent-session.md`).

use crate::commands::AppState;
use crate::error::CmdError;
use gitoodo_core::agent::acp::{AgentReadiness, detect_readiness_fast};
use gitoodo_core::agent::detect::{detect_program_in, ensure_login_dirs, search_dirs};
use gitoodo_core::agent::worker::model_for;
use gitoodo_core::agent::{AgentKind, AgentStep};
use gitoodo_core::agent_session::{
    Access, PrimerFacts, SessionConfig, Shell, Terminal, Workspace, agent_command,
    dispatcher_activity, interactive_program, render, repo_key, script_file_name, script_with_git,
    session_branch, session_worktree_path, terminal_command, with_focus,
};
use gitoodo_core::model::ForgeKind;
use gitoodo_core::orchestration::config::WorkerPermissions;
use gitoodo_core::orchestration::dispatch::worktree;
use gitoodo_core::worker_pr::{fetch_base, push_username, remote_url};
use std::path::{Path, PathBuf};
use tauri::State;

pub(crate) fn error(reason: &'static str, message: impl Into<String>) -> CmdError {
    CmdError::Agent {
        reason,
        message: message.into(),
    }
}

pub(crate) fn home() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map_or_else(|| PathBuf::from("/"), PathBuf::from)
}

/// `20261112-184500` in UTC: unique enough per repo for branch, folder and script names.
pub(crate) fn stamp() -> String {
    let now = time::OffsetDateTime::now_utc();
    format!(
        "{:04}{:02}{:02}-{:02}{:02}{:02}",
        now.year(),
        u8::from(now.month()),
        now.day(),
        now.hour(),
        now.minute(),
        now.second()
    )
}

/// `Forgejo/Gitea at git.example.org`: kind and host only, never the full URL.
pub(crate) fn forge_label(kind: ForgeKind, base_url: &str) -> String {
    let host = base_url
        .split_once("://")
        .map_or(base_url, |(_, rest)| rest)
        .split('/')
        .next()
        .unwrap_or_default();
    let host = host.rsplit('@').next().unwrap_or(host);
    let name = match kind {
        ForgeKind::Gitea => "Forgejo/Gitea",
        ForgeKind::GitHub => "GitHub",
        ForgeKind::GitLab => "GitLab",
    };
    format!("{name} at {host}")
}

/// The system terminal of this OS; `None` on Linux without a known emulator.
fn system_terminal() -> Option<Terminal> {
    if cfg!(target_os = "macos") {
        let iterm = Path::new("/Applications/iTerm.app").exists();
        return Some(gitoodo_core::agent_session::pick_mac(iterm));
    }
    if cfg!(windows) {
        let dirs = search_dirs();
        let wt = detect_program_in("wt", &dirs).is_some();
        return Some(if wt {
            Terminal::WindowsTerminal
        } else {
            Terminal::WindowsConsole
        });
    }
    let dirs = search_dirs();
    let preferred = std::env::var("TERMINAL").ok();
    gitoodo_core::agent_session::pick_linux(preferred.as_deref(), &|name| {
        detect_program_in(name, &dirs).is_some()
    })
}

/// Writes the launcher script readable only by the user, below Gitoodo's temp root (#771); it
/// deletes itself when it starts. One the terminal never ran goes with the start-up sweep, so a
/// script waiting for a terminal that opens late is not removed early.
fn write_script(name: &str, text: &str) -> Result<PathBuf, CmdError> {
    let dir = gitoodo_core::hygiene::temp::ensure_root()
        .map_err(|e| error("script_failed", e.to_string()))?
        .join(gitoodo_core::hygiene::temp::SHARED_DIR);
    std::fs::create_dir_all(&dir).map_err(|e| error("script_failed", e.to_string()))?;
    let path = dir.join(name);
    std::fs::write(&path, text).map_err(|e| error("script_failed", e.to_string()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700))
            .map_err(|e| error("script_failed", e.to_string()))?;
    }
    Ok(path)
}

/// The folders an agent session trusts: where it starts and the repository's working copy (Codex
/// resolves a worktree to that root), each as given and resolved.
pub(crate) fn trusted_folders(cwd: &Path, copy: &Path) -> Vec<PathBuf> {
    let mut folders = Vec::new();
    for folder in [cwd, copy] {
        folders.push(folder.to_path_buf());
        if let Ok(real) = std::fs::canonicalize(folder) {
            folders.push(real);
        }
    }
    folders
}

/// How a session of `account`/`repo` in `cwd` may act: like the repository's workers (their
/// permission mode, by default no prompts and no sandbox), with the clone's git directory as the
/// extra writable folder a guarded session commits into. Only a guarded session needs it.
pub(crate) async fn worker_permissions(
    config: &gitoodo_core::orchestration::config::Config,
    account: &str,
    repo: &str,
    cwd: &Path,
) -> (WorkerPermissions, Option<PathBuf>) {
    let permissions = config.worker_permissions(account, repo);
    if permissions.is_unattended() {
        return (permissions, None);
    }
    let folder = cwd.to_path_buf();
    let git_dir = tokio::task::spawn_blocking(move || worktree::common_git_dir(&folder))
        .await
        .ok()
        .flatten();
    (permissions, git_dir)
}

/// The built-in primer template, for the settings editor's reset.
#[tauri::command]
pub fn agent_session_default_template() -> &'static str {
    gitoodo_core::agent_session::DEFAULT_TEMPLATE
}

/// The program that runs `kind`'s session: the path or command name set for the agent in the
/// dispatcher settings (`dispatch.agent_programs`, #963), else the agent's own command as found on
/// this computer.
pub(crate) fn session_program(
    config: Option<&gitoodo_core::orchestration::config::Config>,
    kind: AgentKind,
    dirs: &[PathBuf],
) -> Option<PathBuf> {
    let configured = config
        .and_then(|c| c.dispatch.configured_program(kind))
        .map(str::trim)
        .filter(|p| !p.is_empty());
    match configured {
        Some(program) if program.contains('/') || program.contains('\\') => {
            Some(PathBuf::from(program)).filter(|p| p.is_file())
        }
        Some(program) => detect_program_in(program, dirs),
        None => detect_program_in(interactive_program(kind), dirs),
    }
}

/// The coding agents installed and signed in on this computer that can run an agent session, in
/// menu order (#2420).
#[tauri::command]
pub async fn agent_session_agents(state: State<'_, AppState>) -> Result<Vec<AgentKind>, CmdError> {
    let programs = crate::agent::agent_programs(&state);
    let mut ready = Vec::new();
    for kind in AGENTS {
        if matches!(
            detect_readiness_fast(kind, &programs).await,
            AgentReadiness::Ready { .. }
        ) {
            ready.push(kind);
        }
    }
    Ok(ready)
}

/// Every agent with a terminal UI in menu order; the ACP agent has none (#1821).
pub(crate) const AGENTS: [AgentKind; 6] = [
    AgentKind::ClaudeCode,
    AgentKind::Codex,
    AgentKind::Antigravity,
    AgentKind::Gemini,
    AgentKind::OpenCode,
    AgentKind::Pi,
];

/// A session ready to start: the agent's command (or a plain shell's) in its folder.
pub(crate) struct Prepared {
    /// `None` for a plain shell.
    pub kind: Option<AgentKind>,
    pub cwd: PathBuf,
    pub copy: PathBuf,
    /// The new branch of a fresh worktree.
    pub branch: Option<String>,
    pub command: gitoodo_core::agent_session::AgentCommand,
    pub title: String,
    pub stamp: String,
    /// Variables the session gets besides the person's own environment (a release session's).
    pub env: Vec<(String, String)>,
    /// Files the session gets: environment variable, file name, content; written owner-only
    /// beside the session's record, the variable names the path.
    pub files: Vec<(&'static str, &'static str, Vec<u8>)>,
    /// The release the session is for.
    pub release: Option<gitoodo_core::orchestration::release_run::session::ReleaseRef>,
}

/// Where a session works: the folder, the working copy, what the folder is in words, the base
/// branch and the new branch of a fresh worktree.
pub(crate) struct Place {
    pub cwd: PathBuf,
    pub copy: PathBuf,
    pub text: String,
    pub base: String,
    pub branch: Option<String>,
    pub stamp: String,
}

/// The branch a session of `repo` starts from, from [`gitoodo_core::repo_branches`] (#2711): the
/// repository's target branch, for a release session (`release`) its release branch when it has
/// one. Without a target branch a fresh session worktree cannot be created.
async fn session_base(
    accounts: &crate::accounts::Accounts,
    state: &AppState,
    account: &str,
    repo: &str,
    release: bool,
) -> Result<String, CmdError> {
    let config = crate::labels::orchestration(state)?;
    let rule = config
        .repos
        .iter()
        .find(|r| r.account_id == account && r.full_name == repo);
    let adapter = crate::answer::adapter_of(accounts, state, account)?;
    let found = crate::labels::find_repo(adapter.as_ref(), repo).await?;
    let branches = gitoodo_core::repo_branches::resolve(
        adapter.as_ref(),
        &found,
        rule.and_then(|r| r.integration_branch.as_deref()),
        rule.and_then(|r| r.release_branch.as_deref()),
    )
    .await
    .map_err(|reason| match reason {
        gitoodo_core::repo_branches::Reason::Forge(message) => CmdError::ForgeFailure(message),
        missing => error("no_target_branch", missing.text()),
    })?;
    Ok(if release {
        branches.release.unwrap_or(branches.target)
    } else {
        branches.target
    })
}

/// The working copy of `repo`, and with [`Workspace::Worktree`] a fresh worktree on its own new
/// branch from the repository's target or release branch. The local copy opens offline.
pub(crate) async fn place_session(
    accounts: &crate::accounts::Accounts,
    state: &AppState,
    account: &str,
    repo: &str,
    workspace: Workspace,
    release: bool,
) -> Result<Place, CmdError> {
    let settings = state.snapshot();
    let found = settings
        .accounts
        .iter()
        .find(|a| a.id == account)
        .cloned()
        .ok_or(CmdError::UnknownAccount)?;
    let config = crate::labels::orchestration(state)?;
    let copy = config
        .local_copy(&home(), account, &found.base_url, repo)
        .path;
    if !copy.join(".git").exists() {
        return Err(error("no_local_copy", copy.display().to_string()));
    }
    let stamp = stamp();
    if workspace == Workspace::LocalCopy {
        let dir = copy.clone();
        let base =
            tokio::task::spawn_blocking(move || gitoodo_core::agent_session::default_branch(&dir))
                .await
                .ok()
                .flatten()
                .unwrap_or_default();
        return Ok(Place {
            cwd: copy.clone(),
            text: format!("{} (the repository's own working copy)", copy.display()),
            copy,
            base,
            branch: None,
            stamp,
        });
    }
    if workspace == Workspace::Issue {
        return Err(error(
            "worktree_failed",
            "the issue's worktree opens through \"Solve with an agent\"",
        ));
    }
    let base = session_base(accounts, state, account, repo, release).await?;
    let fail = |message: String| error("worktree_failed", message);
    // The store builds can still open a worktree from a ref already in the copy.
    let credentials = if let Ok(askpass) = crate::orchestrator::cli() {
        let url = remote_url(&found.base_url, repo).map_err(|e| fail(e.to_string()))?;
        let token = accounts.token(&found).map_err(fail)?;
        let user = push_username(found.kind, &found.login);
        fetch_base(&copy, &url, &base, (&user, &token, &askpass))
            .await
            .map_err(|e| fail(e.to_string()))?;
        Some((user, token, askpass, url))
    } else {
        None
    };

    let worktree_root = worktree::expand_home(&config.dispatch.worktree_root, &home());
    let new_branch = session_branch(&stamp);
    let path = session_worktree_path(&worktree_root, repo, &stamp);
    let checkout = config.checkout_files(account, repo);
    tokio::task::spawn_blocking(move || {
        let auth = credentials
            .as_ref()
            .map(|(user, token, askpass, url)| worktree::Auth {
                user,
                token,
                askpass,
                url,
            });
        worktree::create_as(&copy, &path, &new_branch, &base, false, auth.as_ref())
            .map_err(|e| fail(e.to_string()))?;
        gitoodo_core::checkout_files::provide_logged(&checkout, &home(), &path);
        Ok(Place {
            text: format!(
                "{} (a fresh worktree on the new branch {new_branch} from {base})",
                path.display()
            ),
            cwd: path,
            copy,
            base,
            branch: Some(new_branch),
            stamp,
        })
    })
    .await
    .map_err(|e| fail(e.to_string()))?
}

/// Marks `folder` as trusted for Claude Code, which keeps folder trust in its own config; a
/// fresh worktree would ask first. The person opened it on purpose.
pub(crate) async fn trust_for_claude(kind: AgentKind, folder: &Path) {
    if kind != AgentKind::ClaudeCode {
        return;
    }
    let folder = folder.to_path_buf();
    let _ = tokio::task::spawn_blocking(move || {
        if let Some(config) = gitoodo_core::agent::claude_trust::config_file()
            && let Err(e) = gitoodo_core::agent::claude_trust::trust_folder(&config, &folder)
        {
            tracing::warn!(event = "agent_session.trust_failed", error = %e, "cannot mark the session folder as trusted for Claude Code");
        }
    })
    .await;
}

/// Finds the working copy and the agent, creates the worktree when asked, renders the primer and
/// builds the agent's command (#433). Shared by the terminal window and the in-app session.
pub(crate) async fn prepare(
    accounts: &crate::accounts::Accounts,
    state: &AppState,
    account: &str,
    repo: &str,
    workspace: Workspace,
    issue: Option<u64>,
    agent: Option<AgentKind>,
) -> Result<Prepared, CmdError> {
    let settings = state.snapshot();
    let config = crate::labels::orchestration(state)?;
    let kind = agent.unwrap_or(settings.ai.agents.chat);
    // The agent must be there before a worktree is made for it.
    let _ = tokio::task::spawn_blocking(ensure_login_dirs).await;
    session_program(Some(&config), kind, &search_dirs())
        .ok_or_else(|| error("agent_missing", interactive_program(kind)))?;
    let place = place_session(accounts, state, account, repo, workspace, false).await?;
    prepare_in(state, account, repo, issue, kind, place).await
}

/// [`prepare`] in a place that is there already: the primer and the agent's command for a
/// session in `place`. An own session reconnected after an update (`own_session_reconnect`)
/// starts this way in its own folder.
pub(crate) async fn prepare_in(
    state: &AppState,
    account: &str,
    repo: &str,
    issue: Option<u64>,
    kind: AgentKind,
    place: Place,
) -> Result<Prepared, CmdError> {
    let settings = state.snapshot();
    let found = settings
        .accounts
        .iter()
        .find(|a| a.id == account)
        .cloned()
        .ok_or(CmdError::UnknownAccount)?;
    let config = crate::labels::orchestration(state)?;
    let _ = tokio::task::spawn_blocking(ensure_login_dirs).await;
    let program = session_program(Some(&config), kind, &search_dirs())
        .ok_or_else(|| error("agent_missing", interactive_program(kind)))?;
    let (merge, _) = config.merge_style_for(account, repo);

    let workers = match gitoodo_core::dispatcher_rpc::socket_path() {
        Ok(socket) => gitoodo_core::dispatcher_client::list_workers(&socket)
            .await
            .ok(),
        Err(_) => None,
    };
    let facts = PrimerFacts {
        repo: repo.to_owned(),
        forge: forge_label(found.kind, &found.base_url),
        default_branch: place.base.clone(),
        merge_style: merge.to_string(),
        workspace: place.text.clone(),
        dispatcher: dispatcher_activity(workers.as_deref(), account, repo),
        language: settings.app_locale().english_name().to_owned(),
    };
    let primer = with_focus(&render(settings.ai.session.template(), &facts), issue);
    // The person's reference documents: the glossary and those the primer names in full.
    let primer = gitoodo_core::knowledge::with_section(
        primer.clone(),
        &gitoodo_core::knowledge::prompt_section_here(&[&primer]),
    );
    let model = model_for(kind, &settings.ai.models, AgentStep::Chat);
    let trusted = trusted_folders(&place.cwd, &place.copy);
    trust_for_claude(kind, &place.cwd).await;
    // The session runs like the repository's workers: same permissions, sandbox and trust.
    let (permissions, git_dir) = worker_permissions(&config, account, repo, &place.cwd).await;
    let access = Access {
        permissions,
        git_dir: git_dir.as_deref(),
        trusted: &trusted,
    };
    let command = agent_command(kind, program, &primer, model.as_deref(), &access);
    let title = match issue {
        Some(number) => format!("Gitoodo: {repo} #{number}"),
        None => format!("Gitoodo: {repo}"),
    };
    Ok(Prepared {
        kind: Some(kind),
        cwd: place.cwd,
        copy: place.copy,
        branch: place.branch,
        command,
        title,
        stamp: place.stamp,
        env: Vec::new(),
        files: Vec::new(),
        release: None,
    })
}

/// Remembers the workspace and the agent chosen for `account`/`repo`, preselected next time.
pub(crate) fn remember(
    state: &AppState,
    account: &str,
    repo: &str,
    workspace: Workspace,
    kind: AgentKind,
) -> Result<(), CmdError> {
    let key = repo_key(account, repo);
    state.update(|s| {
        let session: &mut SessionConfig = &mut s.ai.session;
        session.workspaces.insert(key.clone(), workspace);
        session.agents.insert(key, kind);
        Ok(())
    })
}

/// Opens the agent session of `repo` in `workspace` with `agent` (default: the chat agent) in a
/// window of the system terminal and remembers both choices for the repo. The app's own session
/// (#991, `own_session_start`) runs the same command in the app instead.
#[tauri::command]
pub async fn agent_session_open(
    accounts: State<'_, crate::accounts::Accounts>,
    state: State<'_, AppState>,
    account: String,
    repo: String,
    workspace: Workspace,
    issue: Option<u64>,
    agent: Option<AgentKind>,
) -> Result<(), CmdError> {
    let terminal = system_terminal().ok_or_else(|| error("no_terminal", "no terminal found"))?;
    let prepared = prepare(&accounts, &state, &account, &repo, workspace, issue, agent).await?;
    let shell = Shell::for_this_os();
    // A plain `git push` in the session authenticates as the orchestrator account of the forge
    // host, not with what the machine's keychain holds for it (`gitoodo_core::session_git`).
    let git = crate::own_session::git_env(&state);
    let text = script_with_git(
        shell,
        &prepared.title,
        &prepared.cwd,
        &prepared.command,
        git.pairs(),
    );
    let path = write_script(&script_file_name(shell, &repo, &prepared.stamp), &text)?;
    let open = terminal_command(&terminal, &prepared.title, &path);
    let mut child = std::process::Command::new(&open.program)
        .args(&open.args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| {
            let _ = std::fs::remove_file(&path);
            error("spawn_failed", e.to_string())
        })?;
    // Reap the launcher without blocking; the session itself lives in the terminal.
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    tracing::info!(event = "agent_session_opened", agent = ?prepared.kind, "agent session opened");
    match prepared.kind {
        Some(kind) => remember(&state, &account, &repo, workspace, kind),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_forge_label_never_carries_user_info_or_paths() {
        assert_eq!(
            forge_label(ForgeKind::Gitea, "https://user:pw@git.example.org/sub"),
            "Forgejo/Gitea at git.example.org"
        );
        assert_eq!(
            forge_label(ForgeKind::GitHub, "https://github.com"),
            "GitHub at github.com"
        );
    }

    #[test]
    fn session_agents_cover_every_agent_with_a_terminal_ui_including_antigravity() {
        let expected: Vec<AgentKind> = AgentKind::ALL
            .into_iter()
            .filter(|&kind| gitoodo_core::agent_session::launch::has_terminal_ui(kind))
            .collect();
        assert_eq!(AGENTS.as_slice(), expected.as_slice());
        assert!(AGENTS.contains(&AgentKind::Antigravity));
        assert!(!AGENTS.contains(&AgentKind::Acp));
    }

    #[test]
    fn session_program_resolves_configured_names_paths_and_antigravity_default() {
        let dir = tempfile::tempdir().unwrap();
        let agy = dir.path().join("agy");
        let custom = dir.path().join("my-agy");
        std::fs::write(&agy, "").unwrap();
        std::fs::write(&custom, "").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(&agy, std::fs::Permissions::from_mode(0o755)).unwrap();
            std::fs::set_permissions(&custom, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let dirs = vec![dir.path().to_path_buf()];
        assert_eq!(
            session_program(None, AgentKind::Antigravity, &dirs),
            Some(agy)
        );

        let mut config = gitoodo_core::orchestration::config::Config::default();
        config.dispatch.agent_programs.antigravity = "my-agy".to_owned();
        assert_eq!(
            session_program(Some(&config), AgentKind::Antigravity, &dirs),
            Some(custom.clone())
        );

        config.dispatch.agent_programs.antigravity = custom.display().to_string();
        assert_eq!(
            session_program(Some(&config), AgentKind::Antigravity, &dirs),
            Some(custom)
        );
    }
}
