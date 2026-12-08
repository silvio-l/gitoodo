//! Interactive terminal for ACP workers. The worker host starts this client inside its PTY.
//! It streams the agent's text and tools, accepts follow-up lines while a turn runs, and
//! releases the worker slot after the last queued turn. Each prompt uses the original session.
//!
//! The agent reports nothing to the host's terminal itself, so this client reports its state
//! there as the status sequence (`OSC 7501`, like `pi-run`): `working` while a turn runs, `done`
//! at its end or an interrupt, `error` with the failure's text.
//!
//! * **Sign-in**: when the agent says its sign-in is needed, the client reports `blocked` with
//!   `kind=auth` and `waits=1` and stays open: it tries the stopped prompt again every
//!   [`SIGN_IN_RETRY`] (Enter tries at once; an agent that refused to start is started again),
//!   so once a person signed in the same worker goes on. The dispatcher holds such a worker for
//!   15 minutes, then stalls the run at the sign-in; the client gives up after [`SIGN_IN_HOLD`].
//! * **Usage limit**: `error` with `kind=limit` and the reset the agent's `retryAfterMs` names.
//!   The client stays open and waits; the dispatcher locks the agent's login until the reset
//!   and then types "continue", which sends the stopped prompt again when the turn had done
//!   nothing yet.

use gitoodo_core::agent::acp::AcpSession;
use gitoodo_core::agent::acp::map::TurnFailure;
use gitoodo_core::agent::session::PromptImage;
use gitoodo_core::agent::{AgentChannel, AgentConfig, AgentKind, live, session};
use gitoodo_core::orchestrator_chat::ChatEvent;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

/// What to run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcpRun {
    pub prompt: String,
    pub opencode_model: Option<String>,
    pub paste_dir: Option<PathBuf>,
    pub program: String,
    pub args: Vec<String>,
}

/// Reads `--prompt <text> -- <program> [args…]`.
///
/// # Errors
/// A missing prompt or program.
pub fn parse(words: &[&str]) -> Result<AcpRun, String> {
    let usage = "usage: gitoodo acp-run --prompt <text> -- <program> [args…]";
    let (paste_dir, words) = match words {
        ["--paste-dir", dir, rest @ ..] => (Some(PathBuf::from(dir)), rest),
        _ => (None, words),
    };
    let (opencode_model, words) = match words {
        ["--opencode-model", model, rest @ ..] => (Some((*model).to_owned()), rest),
        _ => (None, words),
    };
    let [flag, prompt, separator, program, args @ ..] = words else {
        return Err(usage.to_owned());
    };
    if *flag != "--prompt" || *separator != "--" || program.trim().is_empty() {
        return Err(usage.to_owned());
    }
    Ok(AcpRun {
        prompt: (*prompt).to_owned(),
        opencode_model,
        paste_dir,
        program: (*program).to_owned(),
        args: args.iter().map(|a| (*a).to_owned()).collect(),
    })
}

/// Resolves only references to private clipboard files kept by this PTY's host. The entered
/// text and attachments remain one prompt even when the line was queued or sent again.
/// Returns false when an unsupported image was the entire prompt.
async fn send(session: &AcpSession, line: &str, dir: Option<&Path>) -> Result<bool, String> {
    let Some(dir) = dir else {
        return session.send(line).await.map(|()| true);
    };
    let (text, images) = images_in(line, dir);
    if images.is_empty() {
        return session.send(line).await.map(|()| true);
    }
    let text = text.trim();
    if session.supports_images().await? {
        return session.send_with_images(text, &images).await;
    }
    show("\n[The agent does not support image attachments.]\n");
    if text.is_empty() {
        return Ok(false);
    }
    session.send(text).await.map(|()| true)
}

fn images_in(line: &str, dir: &Path) -> (String, Vec<PromptImage>) {
    const PREFIX: &str = "[Image:";
    let mut images = Vec::new();
    let mut parts = line.split(PREFIX);
    let mut text = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        if let Some((name, tail)) = part.split_once(']')
            && let Some(image) = read_image(dir, name)
        {
            images.push(image);
            text.push_str(tail);
        } else {
            text.push_str(PREFIX);
            text.push_str(part);
        }
    }
    (text, images)
}

fn read_image(dir: &Path, name: &str) -> Option<PromptImage> {
    use base64::Engine as _;
    use gitoodo_core::dispatcher_rpc::MAX_PASTE_FILE;
    use std::io::Read as _;
    if !name.starts_with("paste-")
        || !name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'-'))
    {
        return None;
    }
    let path = dir.join(name);
    let media_type = crate::paste_file::image_media_type(&path)?;
    if !path.symlink_metadata().ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    std::fs::File::open(&path)
        .ok()?
        .take(MAX_PASTE_FILE as u64 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.is_empty() || bytes.len() > MAX_PASTE_FILE {
        return None;
    }
    Some(PromptImage {
        media_type: media_type.into(),
        base64: base64::engine::general_purpose::STANDARD.encode(bytes),
        path,
    })
}

/// The agent's session as this worker starts it.
fn config(run: &AcpRun) -> AgentConfig {
    let mut config = AgentConfig::new(AgentKind::Acp, PathBuf::from(&run.program));
    config.env = gitoodo_core::agent::worker::worker_env(std::env::vars_os());
    config.cwd = std::env::current_dir().ok();
    config.args.clone_from(&run.args);
    for name in [
        "MAKEFLAGS",
        "CARGO_BUILD_JOBS",
        "CARGO_INCREMENTAL",
        "RUST_TEST_THREADS",
        "RAYON_NUM_THREADS",
        "NEXTEST_TEST_THREADS",
        "MUTANTS_JOBS",
        "CARGO_MUTANTS_JOBS",
        "UV_THREADPOOL_SIZE",
    ] {
        if let Some(value) = std::env::var_os(name) {
            config.env.push((name.into(), value));
        }
    }
    if let Some(model) = &run.opencode_model {
        // Carry the launcher's inline worker policy (including denied sub-agents) across
        // the second environment filter. OpenCode reads its model here even in ACP mode.
        let mut settings: serde_json::Value = std::env::var("OPENCODE_CONFIG_CONTENT")
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_else(|| serde_json::json!({}));
        if !model.is_empty() {
            settings["model"] = model.clone().into();
            config.model = Some(model.clone());
        }
        config.env.push((
            "OPENCODE_CONFIG_CONTENT".into(),
            settings.to_string().into(),
        ));
        config
            .env
            .push(("OPENCODE_DISABLE_AUTOUPDATE".into(), "1".into()));
    }
    config.grant_tools = true;
    config
}

/// The line the terminal shows for `event`, `None` for what it does not show.
fn shown(event: &ChatEvent) -> Option<String> {
    match event {
        ChatEvent::Text { text } => Some(text.clone()),
        ChatEvent::ToolUse { name, input, .. } => {
            let detail = input
                .get("command")
                .or_else(|| input.get("path"))
                .and_then(serde_json::Value::as_str);
            Some(match detail {
                Some(detail) => format!("\n▸ {name}  {detail}\n"),
                None => format!("\n▸ {name}\n"),
            })
        }
        ChatEvent::ToolResult { is_error, text, .. } => {
            let status = if *is_error { "failed" } else { "done" };
            Some(if text.is_empty() {
                format!("  ({status})\n")
            } else {
                format!("  ({status}) {text}\n")
            })
        }
        _ => None,
    }
}

/// Writes `text` to the worker's screen at once (a closed terminal is ignored).
fn show(text: &str) {
    let mut out = std::io::stdout().lock();
    let _ = out.write_all(text.as_bytes());
    let _ = out.flush();
}

/// Writes a failure line to standard error.
fn fail(line: &str) {
    let _ = writeln!(std::io::stderr(), "{line}");
}

/// How long the client waits for the agent's sign-in before it gives up: a little longer than
/// the dispatcher holds such a worker (15 minutes), so the dispatcher's stall at the sign-in
/// comes first.
const SIGN_IN_HOLD: Duration = Duration::from_secs(16 * 60);

/// How often the client tries the failed prompt again while it waits for the sign-in. A refused
/// sign-in costs no usage.
const SIGN_IN_RETRY: Duration = Duration::from_secs(30);

/// The line the dispatcher types once a usage limit reset (`dispatcher::CONTINUE_LINE`).
const CONTINUE: &str = "continue";

/// Reports the worker's state to the terminal (`OSC 7501`, [`live::status_sequence`]).
fn status(state: &str, kind: Option<&str>, msg: Option<&str>) {
    show(&live::status_sequence(state, kind, msg));
}

/// The status of a failed turn: the sign-in `blocked` with `kind=auth`, the usage limit `error`
/// with `kind=limit`, anything else `error`; all with the failure's text.
fn failed_status(failure: Option<TurnFailure>) -> (&'static str, Option<&'static str>) {
    match failure {
        Some(TurnFailure::SignIn) => ("blocked", Some("auth")),
        Some(TurnFailure::Limit) => ("error", Some("limit")),
        None => ("error", None),
    }
}

/// The reset of a usage limit the agent asked to wait `retry_ms` for, in unix seconds from
/// `now` (rounded up); `None` without a wait.
fn limit_reset(retry_ms: Option<u64>, now: i64) -> Option<i64> {
    let secs = retry_ms?.div_ceil(1000);
    Some(now.saturating_add(i64::try_from(secs).unwrap_or(i64::MAX)))
}

fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

/// What a line typed while the worker waits sends: after a usage limit that stopped the turn
/// before it did anything, "continue" sends the stopped prompt again (the agent may not have
/// kept it); any other line, and every line after a turn that did some work, goes as typed.
fn line_to_send<'a>(line: &'a str, limited: bool, progress: bool, last: &'a str) -> &'a str {
    if limited && !progress && line.trim().eq_ignore_ascii_case(CONTINUE) && !last.is_empty() {
        last
    } else {
        line
    }
}

/// Starts the agent's ACP session; its events go to `emit`.
fn start(
    config: &AgentConfig,
    emit: &Arc<dyn Fn(ChatEvent) + Send + Sync>,
) -> Result<AcpSession, String> {
    let mut command = session::acp_command(config);
    command.stderr(std::process::Stdio::inherit());
    AcpSession::from_command(command, config, Arc::clone(emit))
}

/// The wait for the agent's sign-in: since when, and when the failed prompt is tried again.
struct SignInWait {
    since: Instant,
    retry_at: Instant,
}

/// Runs the worker; see the module docs.
#[expect(
    clippy::too_many_lines,
    clippy::cognitive_complexity,
    reason = "one event loop; its states read best in one place"
)]
pub async fn run(run: AcpRun) -> ExitCode {
    let (tx, mut rx) = mpsc::unbounded_channel();
    let emit: Arc<dyn Fn(ChatEvent) + Send + Sync> = Arc::new(move |event| {
        let _ = tx.send(event);
    });
    show(&format!("Starting {} …\n", run.program));
    let config = config(&run);
    let mut session = match start(&config, &emit) {
        Ok(session) => session,
        Err(error) => {
            status("error", None, Some(&error));
            fail(&format!("gitoodo acp-run: {error}"));
            return ExitCode::FAILURE;
        }
    };
    let mut sent = false;
    // The prompt sent once the session started (the first one, or the one a sign-in stopped).
    let mut pending = Some(run.prompt.clone());
    let mut last_prompt = String::new();
    // The current turn showed text or a tool.
    let mut progress = false;
    let mut failure = None;
    let mut retry_ms = None;
    let mut reported_end = false;
    let mut code = ExitCode::FAILURE;
    // A thread blocked on the terminal must not keep the Tokio runtime alive at worker exit.
    let (input, mut lines) = mpsc::channel(32);
    std::thread::spawn(move || {
        use std::io::BufRead;
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            if input.blocking_send(line).is_err() {
                break;
            }
        }
    });
    let mut queued = std::collections::VecDeque::new();
    let mut reading = true;
    let mut interrupted = false;
    let mut waiting_for_input = false;
    let mut limited = false;
    let mut sign_in: Option<SignInWait> = None;
    // The agent ended while it waited for its sign-in: the next try starts it again.
    let mut session_gone = false;
    'events: loop {
        let retry_at = sign_in.as_ref().map(|w| w.retry_at);
        let event = tokio::select! {
            biased;
            line = lines.recv(), if reading => {
                match line {
                    None if waiting_for_input => break,
                    None => reading = false,
                    // Enter alone tries the sign-in again at once.
                    Some(line) if line.trim().is_empty() => {
                        if let Some(wait) = sign_in.as_mut() {
                            wait.retry_at = Instant::now();
                        }
                    }
                    Some(line) if line.trim() == "/interrupt" => {
                        if sent && !waiting_for_input {
                            interrupted = true;
                            session.cancel().await;
                        }
                    }
                    Some(line) if sign_in.is_some() => {
                        // A message typed while the sign-in is awaited replaces the stopped prompt.
                        last_prompt = line;
                        if let Some(wait) = sign_in.as_mut() {
                            wait.retry_at = Instant::now();
                        }
                    }
                    Some(line) if waiting_for_input => {
                        let text = line_to_send(&line, limited, progress, &last_prompt).to_owned();
                        match send(&session, &text, run.paste_dir.as_deref()).await {
                            Ok(true) => {}
                            Ok(false) => continue,
                            Err(error) => {
                                fail(&error);
                                break;
                            }
                        }
                        last_prompt = text;
                        progress = false;
                        status("working", None, None);
                        reported_end = false;
                        waiting_for_input = false;
                        limited = false;
                    }
                    Some(line) => {
                        queued.push_back(line);
                        show("\n[Message queued for the next turn]\n");
                    }
                }
                continue;
            }
            () = sleep_until(retry_at), if retry_at.is_some() => {
                let Some(wait) = sign_in.as_mut() else { continue };
                if wait.since.elapsed() >= SIGN_IN_HOLD {
                    status("blocked", Some("auth"), Some("the agent was not signed in in time"));
                    fail("\ngitoodo acp-run: the agent was not signed in in time");
                    break;
                }
                wait.retry_at = Instant::now() + SIGN_IN_RETRY;
                show("\nTrying again …\n");
                if session_gone {
                    session.stop().await;
                    match start(&config, &emit) {
                        Ok(next) => session = next,
                        Err(error) => {
                            fail(&format!("gitoodo acp-run: {error}"));
                            continue;
                        }
                    }
                    session_gone = false;
                    pending = Some(last_prompt.clone());
                } else {
                    match send(&session, &last_prompt, run.paste_dir.as_deref()).await {
                        Ok(true) => progress = false,
                        Ok(false) => {
                            sign_in = None;
                            waiting_for_input = true;
                            status("done", None, None);
                            reported_end = true;
                        }
                        // Its end follows; the next try starts the agent again.
                        Err(_) => session_gone = true,
                    }
                }
                continue;
            }
            event = rx.recv() => match event { Some(event) => event, None => break },
        };
        if let Some(text) = shown(&event) {
            show(&text);
            progress = true;
            if sign_in.take().is_some() {
                // Signed in: the stopped turn runs.
                status("working", None, None);
                reported_end = false;
            }
        }
        match event {
            ChatEvent::Started { .. } if pending.is_some() => {
                let prompt = pending.take().unwrap_or_default();
                if !sent {
                    show(
                        "Waiting for the agent’s response. Enter queues a follow-up. Type /interrupt to interrupt the current turn.\n",
                    );
                }
                sent = true;
                match send(&session, &prompt, run.paste_dir.as_deref()).await {
                    Ok(true) => {}
                    Ok(false) => {
                        sign_in = None;
                        waiting_for_input = true;
                        status("done", None, None);
                        reported_end = true;
                        continue;
                    }
                    Err(error) => {
                        fail(&format!("\ngitoodo acp-run: {error}"));
                        break;
                    }
                }
                last_prompt = prompt;
                progress = false;
                if sign_in.is_none() {
                    status("working", None, None);
                }
            }
            ChatEvent::Other { kind } => {
                if let Some(said) = TurnFailure::of_kind(&kind) {
                    failure = Some(said);
                    retry_ms = TurnFailure::retry_ms_of_kind(&kind);
                }
            }
            ChatEvent::TurnDone {
                is_error, result, ..
            } => {
                let was_interrupted = std::mem::take(&mut interrupted);
                let said = failure.take();
                let wait_ms = retry_ms.take();
                if is_error && said == Some(TurnFailure::SignIn) {
                    // The stopped prompt is tried again once signed in (a start that failed
                    // at the sign-in never sent it).
                    if let Some(prompt) = pending.take() {
                        last_prompt = prompt;
                    }
                    show(&live::sign_in_wait_sequence(Some(&result)));
                    reported_end = true;
                    if sign_in.is_none() {
                        fail(&format!("\ngitoodo acp-run: {result}"));
                        show(
                            "\nThe agent needs its sign-in. Sign in to it; this worker then goes on by itself (Enter tries at once). It waits up to 15 minutes.\n",
                        );
                        let now = Instant::now();
                        sign_in = Some(SignInWait {
                            since: now,
                            retry_at: now + SIGN_IN_RETRY,
                        });
                    }
                    continue;
                }
                sign_in = None;
                if is_error && said == Some(TurnFailure::Limit) && reading {
                    let until = limit_reset(wait_ms, now_secs());
                    show(&live::limit_sequence(Some(&result), until));
                    reported_end = true;
                    fail(&format!("\ngitoodo acp-run: {result}"));
                    show(
                        "\nThe agent’s usage limit is reached. This worker waits; it goes on with “continue” once the limit resets.\n",
                    );
                    limited = true;
                    waiting_for_input = true;
                    continue;
                }
                if !is_error {
                    while let Some(next) = queued.pop_front() {
                        show("\n");
                        match send(&session, &next, run.paste_dir.as_deref()).await {
                            Ok(true) => {
                                last_prompt = next;
                                progress = false;
                                continue 'events;
                            }
                            Ok(false) => {}
                            Err(error) => {
                                fail(&error);
                                break 'events;
                            }
                        }
                    }
                }
                if is_error {
                    let (state, kind) = failed_status(said);
                    status(state, kind, Some(&result));
                    reported_end = true;
                    fail(&format!("\ngitoodo acp-run: {result}"));
                } else if was_interrupted && reading {
                    waiting_for_input = true;
                    status("done", None, None);
                    reported_end = true;
                    show("\nInterrupted. Enter a message to continue.\n");
                    continue;
                } else {
                    status("done", None, None);
                    reported_end = true;
                    show("\n");
                    code = ExitCode::SUCCESS;
                }
                break;
            }
            // An agent that refused to start for its sign-in is started again at the next try.
            ChatEvent::Ended { .. } if sign_in.is_some() => session_gone = true,
            ChatEvent::Ended { .. } => break,
            _ => {}
        }
    }
    if !reported_end {
        // The agent went away, or a prompt could not be sent, without a turn's end.
        status(
            "error",
            None,
            Some("the agent ended without finishing its turn"),
        );
    }
    session.stop().await;
    code
}

/// Sleeps until `at` (never resolves without one; the caller guards it).
async fn sleep_until(at: Option<Instant>) {
    match at {
        Some(at) => tokio::time::sleep_until(at.into()).await,
        None => std::future::pending().await,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clipboard_images_have_an_individual_size_limit() {
        let dir = tempfile::tempdir().unwrap();
        let size = gitoodo_core::dispatcher_rpc::MAX_PASTE_FILE / 2 + 1;
        for name in ["paste-first.png", "paste-second.png"] {
            std::fs::File::create(dir.path().join(name))
                .unwrap()
                .set_len(size as u64)
                .unwrap();
        }
        let (text, images) = images_in(
            "Compare [Image:paste-first.png] [Image:paste-second.png]",
            dir.path(),
        );
        assert_eq!(images.len(), 2);
        assert_eq!(text.trim(), "Compare");
    }

    #[tokio::test]
    async fn clipboard_image_alone_sends_no_prompt_to_an_unsupported_agent() {
        use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader};

        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("paste-test.png"), b"fixture image").unwrap();
        let (client, agent) = tokio::io::duplex(8192);
        let (client_read, client_write) = tokio::io::split(client);
        let session = AcpSession::start_io(
            client_read,
            client_write,
            None,
            &AgentConfig::new(AgentKind::Acp, PathBuf::from("fixture")),
            Arc::new(|_| {}),
        );
        let (agent_read, mut agent_write) = tokio::io::split(agent);
        let mut requests = BufReader::new(agent_read).lines();
        for response in [
            "{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{\"protocolVersion\":1}}\n",
            "{\"jsonrpc\":\"2.0\",\"id\":2,\"result\":{\"sessionId\":\"fixture\"}}\n",
        ] {
            requests.next_line().await.unwrap().unwrap();
            agent_write.write_all(response.as_bytes()).await.unwrap();
        }
        send(&session, "[Image:paste-test.png]", Some(dir.path()))
            .await
            .unwrap();
        assert!(
            tokio::time::timeout(Duration::from_millis(100), requests.next_line())
                .await
                .is_err(),
            "the agent received a prompt after submitting only an unsupported image"
        );
        send(&session, "Text is still accepted", Some(dir.path()))
            .await
            .unwrap();
        let request = requests.next_line().await.unwrap().unwrap();
        assert!(request.contains("Text is still accepted"), "{request}");
    }

    #[test]
    fn the_command_line_names_prompt_and_program() {
        let run = parse(&["--prompt", "Work on #1", "--", "/opt/agent", "--acp", "-v"]).unwrap();
        assert_eq!(
            run,
            AcpRun {
                prompt: "Work on #1".into(),
                opencode_model: None,
                paste_dir: None,
                program: "/opt/agent".into(),
                args: vec!["--acp".into(), "-v".into()],
            }
        );
        assert!(parse(&["--prompt", "x", "--"]).is_err());
        assert!(parse(&["--prompt", "x", "/opt/agent"]).is_err());
        assert!(parse(&["x", "y", "--", "agent"]).is_err());
    }

    /// The worker grants the agent's permission requests and starts in its worktree, with the
    /// cleaned environment only.
    #[test]
    fn the_session_is_a_worker_of_the_acp_agent() {
        let run = parse(&["--prompt", "p", "--", "agent", "--acp"]).unwrap();
        let config = config(&run);
        assert_eq!(config.kind, AgentKind::Acp);
        assert!(config.grant_tools);
        assert_eq!(config.args, ["--acp"]);
        assert!(config.mcp_servers.is_empty());
        assert!(
            config
                .env
                .iter()
                .all(|(k, _)| !k.to_string_lossy().ends_with("_API_KEY"))
        );
    }

    /// A failed turn reports the sign-in as its own block, everything else as an error.
    #[test]
    fn a_failed_turn_reports_the_sign_in_apart() {
        assert_eq!(
            failed_status(Some(TurnFailure::SignIn)),
            ("blocked", Some("auth"))
        );
        assert_eq!(
            failed_status(Some(TurnFailure::Limit)),
            ("error", Some("limit"))
        );
        assert_eq!(failed_status(None), ("error", None));
        let seq = live::status_sequence("blocked", Some("auth"), Some("Authentication required"));
        let body = seq
            .strip_prefix("\x1b]7501;")
            .and_then(|s| s.strip_suffix("\x1b\\"))
            .unwrap();
        assert_eq!(
            live::status_of(&[body.as_bytes()]),
            Some(live::AgentStatus::Auth {
                msg: Some("Authentication required".into()),
                waits: false
            })
        );
    }

    /// The limit's wait (`retryAfterMs`) becomes its reset; "continue" after a limit that
    /// stopped the turn before it did anything sends the stopped prompt again.
    #[test]
    fn a_usage_limit_waits_for_its_reset() {
        assert_eq!(limit_reset(Some(30_000), 1_000), Some(1_030));
        assert_eq!(limit_reset(Some(1), 1_000), Some(1_001));
        assert_eq!(limit_reset(None, 1_000), None);
        assert_eq!(
            line_to_send("continue", true, false, "Work on #7"),
            "Work on #7"
        );
        assert_eq!(
            line_to_send("continue", true, true, "Work on #7"),
            "continue"
        );
        assert_eq!(
            line_to_send("continue", false, false, "Work on #7"),
            "continue"
        );
        assert_eq!(
            line_to_send("look at x", true, false, "Work on #7"),
            "look at x"
        );
        assert_eq!(line_to_send("continue", true, false, ""), "continue");
    }

    #[test]
    fn the_terminal_shows_text_and_tool_calls() {
        assert_eq!(
            shown(&ChatEvent::Text { text: "hi".into() }).as_deref(),
            Some("hi")
        );
        assert_eq!(
            shown(&ChatEvent::ToolUse {
                id: "1".into(),
                name: "Edit".into(),
                input: serde_json::Value::Null
            })
            .as_deref(),
            Some("\n▸ Edit\n")
        );
        assert_eq!(shown(&ChatEvent::Other { kind: "x".into() }), None);
    }
}
