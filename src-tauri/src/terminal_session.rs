//! A terminal without an agent (#1645): the person's own shell as one of their own sessions
//! (#991), for what they have to do by hand. It runs under the same detached
//! `gitoodo worker-host` as an agent session (`crate::own_session::launch`): the same cleaned
//! environment (no token, no credential-like variable), the same redaction of its screen in the
//! app, the same cleanup of a session worktree when it ends.
//!
//! Two ways in: "New session" of a repository with "Terminal (no agent)" (the working copy or a
//! fresh worktree), and "Open terminal" on a question, which opens the shell in the issue's
//! worktree on its branch, the folder its workers use. A command from the question's options can
//! be typed into the prompt; it is never sent: Gitoodo types it once the shell has drawn its
//! prompt, without a line break ([`gitoodo_core::own_session::prefill_text`]), and the person
//! presses Enter.
//!
//! The store builds run no host (no CLI, no process that outlives the app), so they offer
//! neither way in (`internal-notes`).

use crate::accounts::Accounts;
use crate::agent_session::{Prepared, error, place_session, stamp};
use crate::answer::adapter_of;
use crate::commands::AppState;
use crate::error::CmdError;
use crate::own_session::{GATE, OwnSessionView, ended, launch, records_dir};
use crate::release_session::shell;
use crate::stall_session::issue_worktree;
use gitoodo_core::agent_session::Workspace;
use gitoodo_core::own_session::{OwnSession, prefill_text, terminal_banner};
use std::path::PathBuf;
use std::time::Duration;
use tauri::State;

/// The plain shell of `repo` in `cwd`, with the banner naming the place.
fn prepared(
    repo: &str,
    cwd: PathBuf,
    copy: PathBuf,
    branch: Option<String>,
    title: String,
    at: String,
) -> Result<Prepared, CmdError> {
    let command = shell()?;
    let banner = terminal_banner(repo, &cwd, branch.as_deref());
    Ok(Prepared {
        kind: None,
        cwd,
        copy,
        branch,
        command,
        title,
        stamp: at,
        env: vec![("GITOODO_SESSION_BANNER".to_owned(), banner)],
        files: Vec::new(),
        release: None,
    })
}

/// The plain shell of the terminal session `session` again, in its folder (a reconnect,
/// `crate::own_session::own_session_reconnect`).
pub(crate) fn prepared_again(session: &OwnSession) -> Result<Prepared, CmdError> {
    let title = match session.issue {
        Some(number) => format!("Gitoodo: {} #{number}", session.repo),
        None => format!("Gitoodo: {}", session.repo),
    };
    let mut ready = prepared(
        &session.repo,
        session.cwd.clone(),
        session.copy.clone(),
        session.branch.clone(),
        title,
        stamp(),
    )?;
    ready.release.clone_from(&session.release);
    Ok(ready)
}

/// Starts a plain terminal of `repo` in `workspace` (the working copy or a fresh worktree).
#[tauri::command]
pub async fn own_terminal_start(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    account: String,
    repo: String,
    workspace: Workspace,
) -> Result<OwnSessionView, CmdError> {
    if cfg!(feature = "store") {
        return Err(error("no_host", "own sessions need the direct build"));
    }
    if workspace == Workspace::Issue {
        return Err(error(
            "worktree_failed",
            "the issue's terminal opens from its question",
        ));
    }
    // The shell first: a missing one is said before a worktree is made.
    shell()?;
    let _starting = GATE.lock().await;
    let place = place_session(&accounts, &state, &account, &repo, workspace, false).await?;
    let ready = prepared(
        &repo,
        place.cwd,
        place.copy,
        place.branch,
        format!("Gitoodo: {repo}"),
        place.stamp,
    )?;
    tracing::info!(event = "own_terminal.start", "plain terminal session");
    launch(&state, &account, &repo, workspace, None, ready).await
}

/// "Open terminal" on a question of the issue `repo#number`: a plain shell in the issue's
/// worktree on its branch (made like a worker's when it is missing). With `command`, that command
/// stands in the prompt, not sent. A terminal of the issue that still runs comes back instead of
/// a second one; the command is typed into it only when it is new.
#[tauri::command]
pub async fn issue_terminal_start(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    account: String,
    repo: String,
    number: u64,
    command: Option<String>,
) -> Result<OwnSessionView, CmdError> {
    if cfg!(feature = "store") {
        return Err(error("no_host", "own sessions need the direct build"));
    }
    shell()?;
    let _starting = GATE.lock().await;
    let dir = records_dir()?;
    crate::own_session::recover(&dir).await;
    let records = {
        let dir = dir.clone();
        tokio::task::spawn_blocking(move || OwnSession::load_all(&dir))
            .await
            .unwrap_or_default()
    };
    for session in records
        .into_iter()
        .filter(|s| s.is_of(&account, &repo) && is_issue_terminal(s) && s.issue == Some(number))
    {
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
    let adapter = adapter_of(&accounts, &state, &account)?;
    let issue = gitoodo_core::stall_solve::read_issue(adapter.as_ref(), &repo, number).await?;
    let (copy, path, branch, _) = issue_worktree(
        &accounts,
        &found,
        &config,
        &account,
        &repo,
        number,
        &issue.title,
    )
    .await?;
    let ready = prepared(
        &repo,
        path,
        copy,
        Some(branch),
        format!("Gitoodo: {repo} #{number}"),
        stamp(),
    )?;
    tracing::info!(
        event = "own_terminal.start_issue",
        prefill = command.is_some(),
        "plain terminal in an issue's worktree"
    );
    let view = launch(
        &state,
        &account,
        &repo,
        Workspace::Issue,
        Some(number),
        ready,
    )
    .await?;
    if let Some(text) = command.as_deref().and_then(prefill_text)
        && let Some(socket) = OwnSession::load(&dir, &view.id).map(|s| s.socket)
    {
        tauri::async_runtime::spawn(type_into(socket, text));
    }
    Ok(view)
}

/// How long the shell may take to draw its first output before the command is typed anyway.
const FIRST_OUTPUT: Duration = Duration::from_secs(10);
/// The quiet after the shell's output that counts as "the prompt stands".
const SETTLED: Duration = Duration::from_millis(400);
/// The longest wait for that quiet (a prompt that keeps redrawing, a slow profile).
const SETTLE_LIMIT: Duration = Duration::from_secs(10);

/// Types `text` (one line, no control characters) into the shell behind `socket` once its prompt
/// stands, without Enter, then detaches. Typed earlier, the terminal would echo it above the
/// prompt before the shell reads it.
async fn type_into(socket: PathBuf, text: String) {
    use gitoodo_core::dispatcher_client::Event;
    let Ok((input, mut events)) = gitoodo_core::dispatcher_client::attach_host(&socket).await
    else {
        tracing::warn!(
            event = "own_terminal.prefill_failed",
            "the terminal could not be reached"
        );
        return;
    };
    // Output and size changes go on; an exit, a refusal or the end of the stream stop.
    let goes_on = |event: &Option<Event>| matches!(event, Some(Event::Output(_) | Event::Size(..)));
    // The first output: the banner and the prompt are on their way.
    match tokio::time::timeout(FIRST_OUTPUT, events.recv()).await {
        Ok(event) if !goes_on(&event) => return,
        _ => {}
    }
    let until = tokio::time::Instant::now() + SETTLE_LIMIT;
    loop {
        let wait = SETTLED.min(until.saturating_duration_since(tokio::time::Instant::now()));
        match tokio::time::timeout(wait, events.recv()).await {
            Err(_) => break,
            Ok(event) if !goes_on(&event) => return,
            Ok(_) => {}
        }
    }
    if !input.send_input(text.as_bytes()) {
        tracing::warn!(
            event = "own_terminal.prefill_failed",
            "the command was not typed"
        );
        return;
    }
    tracing::info!(
        event = "own_terminal.prefilled",
        "command typed into the terminal, not sent"
    );
    // Let the frame go out before the attach ends.
    tokio::time::sleep(Duration::from_millis(200)).await;
    drop(input);
}

/// Whether `session` is a plain terminal of an issue (opened from a question), which a "Solve
/// with an agent" for the same issue does not take for its own session.
pub(crate) fn is_issue_terminal(session: &OwnSession) -> bool {
    session.terminal && session.release.is_none() && session.workspace == Workspace::Issue
}
