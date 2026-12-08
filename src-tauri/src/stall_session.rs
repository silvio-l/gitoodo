//! "Solve with an agent" for an issue the autopilot gave up on (`stalled`): the person's own
//! session (#991) in the issue's worktree, the folder and branch its workers use, opened with
//! what Gitoodo knows about the stall (`gitoodo_core::stall_solve`).
//!
//! The issue keeps its `stalled` label while the session runs, so the autopilot never takes it;
//! the dispatcher's hygiene leaves the worktree alone while the session's record exists
//! (`own_session::manual_issues`). When the person is done, "Hand back to the autopilot" on
//! "Asked of me" sets `ready` (`resolve_need` with `retry`) and the next worker goes on from the
//! branch. Network (fetch, clone, the issue read) runs in core with the account's token from the
//! system store; the token never reaches the prompt, a file, a log or the frontend.

use crate::accounts::Accounts;
use crate::agent_session::{
    AGENTS, Prepared, error, forge_label, home, session_program, stamp, trusted_folders,
    worker_permissions,
};
use crate::answer::adapter_of;
use crate::commands::AppState;
use crate::error::CmdError;
use crate::own_session::{GATE, OwnSessionView, ended, launch, records_dir};
use gitoodo_core::agent::detect::search_dirs;
use gitoodo_core::agent::worker::model_for;
use gitoodo_core::agent::{AgentKind, AgentStep};
use gitoodo_core::agent_session::{Access, Workspace, repo_key, task_command};
use gitoodo_core::orchestration::dispatch::worktree;
use gitoodo_core::own_session::OwnSession;
use gitoodo_core::stall_solve::{self, SolveFacts};
use std::path::Path;
use tauri::State;

/// The branch checked out in `path`, `None` when git cannot tell (a detached head included).
fn current_branch(path: &Path) -> Option<String> {
    let mut command = std::process::Command::new("git");
    gitoodo_core::token_git::drop_tokens(&mut command);
    let out = command
        .arg("-C")
        .arg(path)
        .args(["symbolic-ref", "--quiet", "--short", "HEAD"])
        .stdin(std::process::Stdio::null())
        .output()
        .ok()?;
    let name = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    (out.status.success() && !name.is_empty()).then_some(name)
}

/// The agent of the session: the one asked for, else the last one used for the repository, else
/// the chat agent; the first installed one when that one is not installed here.
pub(crate) fn pick_agent(
    state: &AppState,
    config: Option<&gitoodo_core::orchestration::config::Config>,
    account: &str,
    repo: &str,
    asked: Option<AgentKind>,
) -> Result<(AgentKind, std::path::PathBuf), CmdError> {
    let settings = state.snapshot();
    let wanted = asked
        .or_else(|| {
            settings
                .ai
                .session
                .agents
                .get(&repo_key(account, repo))
                .copied()
        })
        .unwrap_or(settings.ai.agents.chat);
    let dirs = search_dirs();
    if let Some(program) = session_program(config, wanted, &dirs) {
        return Ok((wanted, program));
    }
    AGENTS
        .into_iter()
        .find_map(|kind| session_program(config, kind, &dirs).map(|p| (kind, p)))
        .ok_or_else(|| {
            error(
                "agent_missing",
                gitoodo_core::agent_session::interactive_program(wanted),
            )
        })
}

/// The base the clone itself records (`origin/HEAD`), for an existing worktree whose forge read
/// failed and whose repository has no configured target. `None` (an unknown base) when git
/// records none or its remote-tracking ref is missing locally.
fn local_base(copy: &Path) -> Option<String> {
    let git = |args: &[&str]| {
        let mut command = std::process::Command::new("git");
        gitoodo_core::token_git::drop_tokens(&mut command);
        command
            .arg("-C")
            .arg(copy)
            .args(args)
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .output()
            .ok()
            .filter(|o| o.status.success())
    };
    let head = git(&["symbolic-ref", "--short", "refs/remotes/origin/HEAD"])?;
    let name = gitoodo_core::agent_session::branch_from_symbolic_ref(&String::from_utf8_lossy(
        &head.stdout,
    ))?;
    git(&[
        "rev-parse",
        "--verify",
        "--quiet",
        &format!("refs/remotes/origin/{name}"),
    ])?;
    Some(name)
}

async fn issue_base(
    accounts: &Accounts,
    copy: &Path,
    account: &gitoodo_core::store::settings::AccountConfig,
    repo: &str,
    configured: Option<&str>,
    existing: bool,
) -> Result<String, CmdError> {
    let target = async {
        let adapter = accounts.adapter(account).map_err(CmdError::ForgeFailure)?;
        let found = crate::labels::find_repo(adapter.as_ref(), repo).await?;
        gitoodo_core::repo_branches::resolve(adapter.as_ref(), &found, configured, None)
            .await
            .map(|branches| branches.target)
            .map_err(|why| error("worktree_failed", why.text()))
    }
    .await;
    match target {
        Ok(branch) => Ok(branch),
        Err(_) if configured.is_some() => Ok(configured.unwrap_or_default().to_owned()),
        Err(_) if existing => {
            let copy = copy.to_owned();
            Ok(tokio::task::spawn_blocking(move || local_base(&copy))
                .await
                .ok()
                .flatten()
                .unwrap_or_default())
        }
        Err(err) => Err(err),
    }
}

/// The issue's worktree, the folder and branch its workers use: taken as it is when it exists,
/// else cut from the freshly fetched base like a worker's (with the branch from the forge when a
/// worker on another machine pushed it) and marked as Gitoodo's. The local copy is cloned first
/// when it is missing. Returns the local copy, the worktree, its branch and the base branch.
pub(crate) async fn issue_worktree(
    accounts: &Accounts,
    found: &gitoodo_core::store::settings::AccountConfig,
    config: &gitoodo_core::orchestration::config::Config,
    account: &str,
    repo: &str,
    number: u64,
    title: &str,
) -> Result<(std::path::PathBuf, std::path::PathBuf, String, String), CmdError> {
    use gitoodo_core::repo_clone::{Folder, clone_with_progress, inspect};
    use gitoodo_core::worker_pr::{fetch_base, push_username, remote_url};
    let fail = |e: String| error("worktree_failed", e);
    let url = remote_url(&found.base_url, repo).map_err(|e| fail(e.to_string()))?;
    let token = accounts.token(found).map_err(fail)?;
    let user = push_username(found.kind, &found.login);
    let askpass = crate::orchestrator::cli().map_err(|_| error("no_host", "no gitoodo CLI"))?;
    let credentials = (user.as_str(), &token, askpass.as_path());
    let copy = config
        .local_copy(&home(), account, &found.base_url, repo)
        .path;
    if matches!(inspect(&copy), Folder::Absent | Folder::Empty) {
        clone_with_progress(&url, &copy, None, credentials, |_| {})
            .await
            .map_err(|e| error("no_local_copy", e.to_string()))?;
    }
    let d = &config.dispatch;
    let key = format!("{account}/{repo}#{number}");
    let path = worktree::worktree_path(
        &worktree::expand_home(&d.worktree_root, &home()),
        repo,
        number,
    );
    let configured = gitoodo_core::repo_branches::configured_integration(config, account, repo);
    let base = issue_base(accounts, &copy, found, repo, configured, path.exists()).await?;
    // The base is fetched with the account (also for an existing worktree: the conflict files
    // are named against the current base); a failure only matters when the worktree is new.
    let fetched = fetch_base(&copy, &url, &base, credentials).await;
    let branch = if path.exists() {
        let at = path.clone();
        tokio::task::spawn_blocking(move || current_branch(&at))
            .await
            .ok()
            .flatten()
            .unwrap_or_else(|| worktree::branch_name(&d.branch_prefix, number, title))
    } else {
        fetched.map_err(|e| fail(e.to_string()))?;
        let branch = worktree::branch_name(&d.branch_prefix, number, title);
        // The branch a worker on another machine pushed comes along, as when a worker resumes.
        let on_forge = fetch_base(&copy, &url, &branch, credentials).await.is_ok();
        let (clone, at, name, base, owner) = (
            copy.clone(),
            path.clone(),
            branch.clone(),
            base.clone(),
            key.clone(),
        );
        let (token, user, askpass, url) =
            (token.clone(), user.clone(), askpass.clone(), url.clone());
        tokio::task::spawn_blocking(move || {
            if on_forge && let Err(e) = gitoodo_core::satellite_copy::adopt_branch(&clone, &name)
            {
                tracing::warn!(event = "stall_session.branch_adopt_failed", error = %e, "the branch from the forge was not taken over");
            }
            let auth = worktree::Auth {
                user: &user,
                token: &token,
                askpass: &askpass,
                url: &url,
            };
            worktree::create_as(&clone, &at, &name, &base, false, Some(&auth))
                .map_err(|e| e.to_string())?;
            // Gitoodo's marker, as on a worker's worktree: the hygiene knows it as the issue's.
            let marker = gitoodo_core::hygiene::marker::Marker {
                issue: owner,
                branch: name,
                created_at: time::OffsetDateTime::now_utc().unix_timestamp(),
                host: gitoodo_core::orchestration::dispatch::host::LOCAL_ID.to_owned(),
            };
            if let Err(e) = gitoodo_core::hygiene::marker::write(&at, &marker) {
                tracing::warn!(event = "stall_session.marker_failed", error = %e, "ownership marker not written");
            }
            Ok::<_, String>(())
        })
        .await
        .map_err(|e| fail(e.to_string()))?
        .map_err(fail)?;
        branch
    };
    // The repository's checkout files, as a worker's worktree has them.
    let (entries, at) = (config.checkout_files(account, repo), path.clone());
    let _ = tokio::task::spawn_blocking(move || {
        gitoodo_core::checkout_files::provide_logged(&entries, &home(), &at)
    })
    .await;

    Ok((copy, path, branch, base))
}

/// Why the issue `key` waits for a machine only the person can provide (`host-wait.json`), for
/// the session's opening message, with what the workers said about missing commands (the
/// machine named for people: this one by its own name). `None` when it does not wait.
fn waiting_for(
    state_dir: &Path,
    key: &str,
    config: &gitoodo_core::orchestration::config::Config,
) -> Option<String> {
    let wait = gitoodo_core::host_wait::load(state_dir).remove(key)?.wait;
    if !wait.reason.is_some_and(|r| r.needs_user()) {
        return None;
    }
    let marks: Vec<_> = gitoodo_core::machine_tools::State::load(state_dir)
        .marks
        .into_iter()
        .map(|mut mark| {
            if mark.host == gitoodo_core::orchestration::dispatch::host::LOCAL_ID {
                mark.host = config.local_name();
            }
            mark
        })
        .collect();
    Some(stall_solve::wait_text(&wait, &marks))
}

/// Opens the person's own session for the stalled issue `repo#number` in the issue's worktree,
/// with the issue, the stall and the end of the last worker run as its first message. A session
/// for the issue that still runs is returned instead of a second one.
#[tauri::command]
pub async fn stall_session_start(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    account: String,
    repo: String,
    number: u64,
    agent: Option<AgentKind>,
) -> Result<OwnSessionView, CmdError> {
    if cfg!(feature = "store") {
        return Err(error("no_host", "own sessions need the direct build"));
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
    for session in records.into_iter().filter(|s| {
        s.is_of(&account, &repo)
            && s.workspace == Workspace::Issue
            && s.issue == Some(number)
            && !crate::terminal_session::is_issue_terminal(s)
    }) {
        if !ended(&session).await {
            return Ok(OwnSessionView::new(&session, false, None));
        }
    }

    let settings = state.snapshot();
    let found = settings
        .accounts
        .iter()
        .find(|a| a.id == account)
        .cloned()
        .ok_or(CmdError::UnknownAccount)?;
    let config = crate::labels::orchestration(&state)?;
    let (kind, program) = pick_agent(&state, Some(&config), &account, &repo, agent)?;
    let adapter = adapter_of(&accounts, &state, &account)?;
    let issue = stall_solve::read_issue(adapter.as_ref(), &repo, number).await?;

    let (copy, path, branch, base) = issue_worktree(
        &accounts,
        &found,
        &config,
        &account,
        &repo,
        number,
        &issue.title,
    )
    .await?;
    let key = format!("{account}/{repo}#{number}");

    let state_dir = gitoodo_core::paths::state_dir().ok();
    let stall = state_dir
        .as_deref()
        .and_then(|dir| gitoodo_core::stall::load(dir).remove(&key));
    let (log_key, logs) = (key.clone(), gitoodo_core::paths::log_dir().ok());
    let tail = tokio::task::spawn_blocking(move || {
        logs.map(|dir| stall_solve::last_screen(&dir, &log_key))
            .unwrap_or_default()
    })
    .await
    .unwrap_or_default();
    let conflicts = if stall
        .as_ref()
        .is_some_and(|s| s.cause == gitoodo_core::stall::StallCause::Conflict)
    {
        let (clone, base, name) = (copy.clone(), base.clone(), branch.clone());
        tokio::task::spawn_blocking(move || stall_solve::conflicts(&clone, &base, &name))
            .await
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    let facts = SolveFacts {
        repo: repo.clone(),
        forge: forge_label(found.kind, &found.base_url),
        number,
        title: issue.title.clone(),
        body: issue.body.clone(),
        stall,
        base,
        branch: branch.clone(),
        folder: path.display().to_string(),
        tail,
        conflicts,
        language: settings.app_locale().english_name().to_owned(),
        wait: state_dir
            .as_deref()
            .and_then(|dir| waiting_for(dir, &key, &config)),
    };
    let prompt = stall_solve::prompt(&facts);
    if kind == AgentKind::ClaudeCode {
        // Claude Code keeps folder trust in its own config; the person opened this on purpose.
        let folder = path.clone();
        let _ = tokio::task::spawn_blocking(move || {
            if let Some(config) = gitoodo_core::agent::claude_trust::config_file()
                && let Err(e) = gitoodo_core::agent::claude_trust::trust_folder(&config, &folder)
            {
                tracing::warn!(event = "stall_session.trust_failed", error = %e, "cannot mark the issue's worktree as trusted for Claude Code");
            }
        })
        .await;
    }
    let model = model_for(kind, &settings.ai.models, AgentStep::Chat);
    // The session starts on the task at once and ends its first turn with a question to the
    // person, instead of an empty prompt.
    // The session runs like the issue's workers: same permissions, sandbox and trust.
    let (permissions, git_dir) = worker_permissions(&config, &account, &repo, &path).await;
    let trusted = trusted_folders(&path, &copy);
    let access = Access {
        permissions,
        git_dir: git_dir.as_deref(),
        trusted: &trusted,
    };
    // The person's reference documents: the glossary and those the task names in full.
    let prompt = gitoodo_core::knowledge::with_section(
        prompt.clone(),
        &gitoodo_core::knowledge::prompt_section_here(&[&prompt]),
    );
    let command = task_command(kind, program, &prompt, model.as_deref(), &access);
    let prepared = Prepared {
        kind: Some(kind),
        cwd: path,
        copy,
        branch: Some(branch),
        command,
        title: format!("Gitoodo: {repo} #{number}"),
        stamp: stamp(),
        env: Vec::new(),
        files: Vec::new(),
        release: None,
    };
    tracing::info!(event = "stall_session.start", agent = ?kind, "solve session for a stalled issue");
    launch(
        &state,
        &account,
        &repo,
        Workspace::Issue,
        Some(number),
        prepared,
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::local_base;
    use std::path::Path;

    fn git(dir: &Path, args: &[&str]) {
        let ok = std::process::Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .status()
            .unwrap()
            .success();
        assert!(ok, "git {args:?}");
    }

    fn repo() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        git(dir.path(), &["init", "-q", "-b", "dev"]);
        git(
            dir.path(),
            &[
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "commit",
                "-q",
                "--allow-empty",
                "-m",
                "x",
            ],
        );
        dir
    }

    #[test]
    fn local_base_uses_the_recorded_remote_default() {
        let dir = repo();
        git(
            dir.path(),
            &["update-ref", "refs/remotes/origin/dev", "HEAD"],
        );
        git(
            dir.path(),
            &[
                "symbolic-ref",
                "refs/remotes/origin/HEAD",
                "refs/remotes/origin/dev",
            ],
        );
        assert_eq!(local_base(dir.path()).as_deref(), Some("dev"));
    }

    #[test]
    fn local_base_is_unknown_when_the_ref_is_missing_or_unrecorded() {
        let dir = repo();
        assert_eq!(local_base(dir.path()), None);
        git(
            dir.path(),
            &[
                "symbolic-ref",
                "refs/remotes/origin/HEAD",
                "refs/remotes/origin/gone",
            ],
        );
        assert_eq!(local_base(dir.path()), None);
    }
}
