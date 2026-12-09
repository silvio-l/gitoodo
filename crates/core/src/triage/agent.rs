//! The one call per issue: the user's own agent CLI, non-interactive, with the triage model, no
//! tools, no MCP servers, no session kept, in an empty temporary folder (no repository access),
//! with the allowlisted environment of every agent start (no tokens, [`crate::agent::env`]).
//! The answer is the model's text and what the call cost in tokens.

use crate::agent::AgentKind;
use async_trait::async_trait;
use std::path::PathBuf;
use std::time::Duration;
use tokio::io::AsyncWriteExt;

/// Longest wait for one answer.
pub const CALL_TIMEOUT: Duration = Duration::from_secs(90);
/// Longest answer read; a triage answer is a few hundred bytes.
const MAX_OUTPUT_BYTES: usize = 256 * 1024;

/// Tokens one call used, as the agent reported them (0 where it reports nothing).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Usage {
    /// Input tokens, cache reads and writes included.
    pub input: u64,
    /// The part of `input` read from the agent's prompt cache.
    pub cached: u64,
    pub output: u64,
    /// What the agent says the call cost (Claude Code reports it), in US dollars.
    pub cost_usd: Option<f64>,
}

/// The model's answer.
#[derive(Debug, Clone, PartialEq)]
pub struct Reply {
    pub text: String,
    pub usage: Usage,
}

/// Longest stderr read; enough for the agent's error message.
const MAX_ERROR_BYTES: usize = 16 * 1024;
/// How long an agent whose call ended at its usage limit is passed over when its message names
/// no reset (Gemini CLI never does).
pub const LIMIT_COOLDOWN_SECS: i64 = 30 * 60;
/// How long an agent that is not signed in is passed over before triage tries it again.
pub const SIGNED_OUT_RETRY_SECS: i64 = 15 * 60;
/// How long an agent that does not know the triage model, or whose CLI lacks an option of the
/// call, is passed over before triage tries it again (a changed model setting tries at once).
pub const UNSUPPORTED_RETRY_SECS: i64 = 60 * 60;

/// Why a call gave no answer; codes only, no output of the agent (it may echo the issue).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CallError {
    #[error("the agent is not installed")]
    Missing,
    #[error("the agent could not be started")]
    Start,
    #[error("no answer within the time limit")]
    Timeout,
    #[error("the agent ended with an error")]
    Failed,
    #[error("the agent's output could not be read")]
    Output,
    /// The agent is not signed in, or its sign-in expired.
    #[error("the agent is not signed in")]
    SignedOut,
    /// The agent's login is at its usage limit; `until` (unix seconds) when its message names
    /// the reset.
    #[error("the agent is at its usage limit")]
    Limit { until: Option<i64> },
    /// The agent does not know the triage model, or the login may not use it.
    #[error("the agent cannot run the triage model")]
    Model,
    /// The agent's CLI lacks an option of the call: too old (or too new) for triage.
    #[error("the agent's CLI does not support the triage call")]
    Unsupported,
}

impl CallError {
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Missing => "missing",
            Self::Start => "start",
            Self::Timeout => "timeout",
            Self::Failed => "failed",
            Self::Output => "output",
            Self::SignedOut => "login",
            Self::Limit { .. } => "limit",
            Self::Model => "model",
            Self::Unsupported => "unsupported",
        }
    }

    /// Until when (unix seconds) the agent that gave this error is passed over, from `now`:
    /// `Some` for the errors that hold for every issue (sign-in, limit, model, CLI), so the
    /// pass goes on with the next agent instead of failing on each issue; `None` for an error
    /// of this one call.
    #[must_use]
    pub fn passed_over_until(&self, now: i64) -> Option<i64> {
        match self {
            Self::SignedOut => Some(now + SIGNED_OUT_RETRY_SECS),
            Self::Limit { until } => Some(
                until
                    .filter(|at| *at > now)
                    .unwrap_or(now + LIMIT_COOLDOWN_SECS),
            ),
            Self::Model | Self::Unsupported => Some(now + UNSUPPORTED_RETRY_SECS),
            Self::Missing | Self::Start | Self::Timeout | Self::Failed | Self::Output => None,
        }
    }

    /// Whether the person must act (sign in, choose another model, update the CLI); a usage
    /// limit ends by itself.
    #[must_use]
    pub const fn needs_person(&self) -> bool {
        matches!(self, Self::SignedOut | Self::Model | Self::Unsupported)
    }
}

/// What an agent's error message says, in its own words (`text`: the message of its JSON
/// output, or its stderr), as a [`CallError`]: `None` when it says none of the known causes.
/// Read only to pick the code; the text itself is never logged or kept.
#[must_use]
pub fn cause(kind: AgentKind, text: &str) -> Option<CallError> {
    let lower = text.to_lowercase().replace(['\u{2019}', '\u{2018}'], "'");
    let has = |parts: &[&str]| parts.iter().any(|p| lower.contains(p));
    // The CLI's own argument parser: an option of the call it does not know.
    if has(&[
        "unknown option",
        "unknown argument",
        "unexpected argument",
        "unrecognized option",
        "unrecognized argument",
        "unrecognized arguments",
    ]) {
        return Some(CallError::Unsupported);
    }
    if has(&[
        "usage limit",
        "hit your limit",
        "hit your weekly limit",
        "hit your session limit",
        "limit reached",
        "out of credits",
        "spend cap",
        "quota",
        "resource_exhausted",
        "rate limit",
        "rate_limit",
        "too many requests",
        "status 429",
        "code\":429",
        "\"code\": 429",
    ]) {
        return Some(CallError::Limit {
            until: reset_of(kind, text),
        });
    }
    if crate::codex_usage::signed_out_sign(&lower)
        || has(&[
            "/login",
            "please login",
            "please log in",
            "invalid api key",
            "api key not valid",
            "auth method",
            "gemini_api_key",
            "authentication",
            "oauth token has expired",
            "credentials",
        ])
    {
        return Some(CallError::SignedOut);
    }
    // Pi includes the quoted model ID between "Model" and "not found".
    let pi_missing_model = kind == AgentKind::Pi
        && lower.contains("error: model \"")
        && lower.contains("\" not found. use --list-models");
    if pi_missing_model
        || has(&[
            "selected model",
            "model_not_found",
            "model not found",
            "modelnotfound",
            "unknown model",
            "invalid model",
            "model is not supported",
            "not supported when using",
            "requested entity was not found",
            "does not have access to model",
            "do not have access to model",
        ])
        || (lower.contains("model") && lower.contains("does not exist"))
    {
        return Some(CallError::Model);
    }
    None
}

/// The reset a limit message names (`Claude AI usage limit reached|1748345600`, `try again at
/// …`, `resets 3pm`), read like the notice on a worker's screen.
fn reset_of(kind: AgentKind, text: &str) -> Option<i64> {
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    let tz = jiff::tz::TimeZone::system();
    text.lines()
        .filter_map(|line| {
            crate::agent::limit_notice::find(kind, line, now, &tz).and_then(|n| n.until)
        })
        .max()
        // Gemini's notice without a reset gets its cooldown from `find`; that is no reset.
        .filter(|at| {
            kind != AgentKind::Gemini
                || *at != now + crate::agent::limit_notice::GEMINI_COOLDOWN_SECS
        })
}

/// The agent's error in its output (`message`), as the cause it names or [`CallError::Failed`].
fn failed(kind: AgentKind, message: &str) -> CallError {
    cause(kind, message).unwrap_or(CallError::Failed)
}

/// A string at `key` of `value`, or the `message` of an object there.
fn message_at(value: &serde_json::Value, key: &str) -> String {
    match value.get(key) {
        Some(serde_json::Value::String(text)) => text.clone(),
        Some(other) => other.to_string(),
        None => String::new(),
    }
}

/// Who answers triage calls; the CLI agents in the classifier, a script in tests.
#[async_trait]
pub trait Agent: Send + Sync {
    /// Whether `kind` can be called on this machine.
    fn installed(&self, kind: AgentKind) -> bool;

    /// Whether a live account query confirms a previously failed Codex login.
    async fn codex_signed_in(&self) -> bool {
        false
    }

    /// One call: `system` holds the rules, `user` the issue.
    async fn ask(
        &self,
        kind: AgentKind,
        model: &str,
        system: &str,
        user: &str,
    ) -> Result<Reply, CallError>;
}

/// The program the triage call starts for `kind`: the plain CLIs (Codex's own `codex`, not its
/// ACP adapter, which has no one-shot mode).
#[must_use]
pub const fn program(kind: AgentKind) -> &'static str {
    match kind {
        AgentKind::ClaudeCode => "claude",
        AgentKind::Codex => "codex",
        AgentKind::Gemini => "gemini",
        AgentKind::Antigravity => "agy",
        // Triage runs on the three agents with usage figures only ([`AgentKind::reports_usage`]).
        AgentKind::Pi => "pi",
        AgentKind::OpenCode | AgentKind::Acp => "",
    }
}

/// Arguments of the call. The prompt goes on stdin (no length limit, never in `ps`).
#[must_use]
pub fn args(kind: AgentKind, model: &str, system: &str, dir: &str) -> Vec<String> {
    let owned = |list: &[&str]| list.iter().map(|a| (*a).to_owned()).collect::<Vec<_>>();
    match kind {
        // `--system-prompt` replaces the agent's own long system prompt: about 600 input tokens
        // instead of several thousand. No tools, no MCP servers, no slash commands, no memory,
        // nothing kept.
        AgentKind::ClaudeCode => {
            let mut a = owned(&[
                "-p",
                "--output-format",
                "json",
                "--model",
                model,
                "--no-session-persistence",
                "--tools",
                "",
                "--disable-slash-commands",
                "--strict-mcp-config",
                "--mcp-config",
                r#"{"mcpServers":{}}"#,
                "--settings",
                r#"{"autoMemoryEnabled":false}"#,
            ]);
            a.extend(crate::agent::worker::claude_effort_args(Some(model)));
            a.push("--system-prompt".to_owned());
            a.push(system.to_owned());
            a
        }
        // Read-only sandbox in an empty folder, no session file, no user config or rules; the
        // rules travel at the top of the prompt (`exec` has no system prompt option).
        AgentKind::Codex => owned(&[
            "exec",
            "--skip-git-repo-check",
            "--ephemeral",
            "--ignore-user-config",
            "--ignore-rules",
            "-c",
            crate::agent::worker::CODEX_REASONING_EFFORT_MEDIUM,
            "-s",
            "read-only",
            "-m",
            model,
            "--json",
            "-C",
            dir,
            "-",
        ]),
        // Non-interactive with the default approval mode: a tool call would need an approval
        // nobody gives, so none runs. The prompt on stdin is read before `-p`'s text.
        AgentKind::Gemini => owned(&[
            "--model",
            model,
            "--output-format",
            "json",
            "-p",
            "Answer as the instructions above say.",
        ]),
        // Print mode with the prompt as a stream-json message on stdin (`-p` alone takes it
        // from the command line only), no slash commands; a tool call would need an approval
        // nobody gives, so none runs.
        AgentKind::Antigravity => owned(&[
            "--input-format",
            "stream-json",
            "--output-format",
            "stream-json",
            "--disable-slash-commands",
            "--model",
            model,
            "-p=",
        ]),
        AgentKind::Pi => pi_print_args(model, None),
        AgentKind::OpenCode | AgentKind::Acp => Vec::new(),
    }
}

/// Pi print mode reads its prompt from stdin. Restrict tools independently of project settings.
#[must_use]
pub fn pi_print_args(model: &str, tools: Option<&str>) -> Vec<String> {
    let mut args = [
        "-p",
        "--offline",
        "--no-approve",
        "--no-session",
        "--no-extensions",
        "--no-skills",
        "--no-prompt-templates",
        "--no-context-files",
    ]
    .map(String::from)
    .to_vec();
    match tools {
        Some(read) => args.extend(["--tools".into(), read.into()]),
        None => args.push("--no-tools".into()),
    }
    if !model.is_empty() {
        args.extend(["--model".into(), model.into()]);
    }
    args
}

/// The stdin of the call: the user message, with the rules in front where the agent has no
/// system prompt option.
#[must_use]
pub fn stdin(kind: AgentKind, system: &str, user: &str) -> String {
    match kind {
        AgentKind::ClaudeCode => user.to_owned(),
        // One `user` message of its stream-json input.
        AgentKind::Antigravity => {
            let message = serde_json::json!({
                "event": "user",
                "message": {"role": "user", "content": format!("{system}\n\n{user}")},
            });
            format!("{message}\n")
        }
        AgentKind::Codex
        | AgentKind::Gemini
        | AgentKind::OpenCode
        | AgentKind::Pi
        | AgentKind::Acp => format!("{system}\n\n{user}"),
    }
}

fn number(value: &serde_json::Value, key: &str) -> u64 {
    value
        .get(key)
        .and_then(serde_json::Value::as_u64)
        .unwrap_or(0)
}

/// The answer in the agent's output.
///
/// # Errors
/// [`CallError::Failed`] when the agent reports an error, [`CallError::Output`] when the output
/// has no answer.
pub fn parse_output(kind: AgentKind, out: &str) -> Result<Reply, CallError> {
    match kind {
        // Triage never calls them ([`AgentKind::reports_usage`]).
        AgentKind::Pi if !out.trim().is_empty() => Ok(Reply {
            text: out.trim().to_owned(),
            usage: Usage::default(),
        }),
        AgentKind::OpenCode | AgentKind::Pi | AgentKind::Acp => Err(CallError::Output),
        AgentKind::ClaudeCode => {
            let value: serde_json::Value =
                serde_json::from_str(out.trim()).map_err(|_| CallError::Output)?;
            if value.get("is_error").and_then(serde_json::Value::as_bool) == Some(true) {
                // The message is in `result` (`Not logged in · Please run /login`, `Claude AI
                // usage limit reached|…`, `There's an issue with the selected model …`).
                let status = value
                    .get("api_error_status")
                    .and_then(serde_json::Value::as_u64)
                    .map(|s| format!(" status {s}"))
                    .unwrap_or_default();
                return Err(failed(
                    kind,
                    &format!("{}{status}", message_at(&value, "result")),
                ));
            }
            let text = value
                .get("result")
                .and_then(serde_json::Value::as_str)
                .ok_or(CallError::Output)?
                .to_owned();
            let usage = value.get("usage").cloned().unwrap_or_default();
            let cached = number(&usage, "cache_read_input_tokens");
            Ok(Reply {
                text,
                usage: Usage {
                    input: number(&usage, "input_tokens")
                        + number(&usage, "cache_creation_input_tokens")
                        + cached,
                    cached,
                    output: number(&usage, "output_tokens"),
                    cost_usd: value
                        .get("total_cost_usd")
                        .and_then(serde_json::Value::as_f64),
                },
            })
        }
        AgentKind::Codex => {
            let mut text = None;
            let mut usage = Usage::default();
            for line in out.lines() {
                let Ok(event) = serde_json::from_str::<serde_json::Value>(line) else {
                    continue;
                };
                match event.get("type").and_then(serde_json::Value::as_str) {
                    Some("item.completed") => {
                        let item = event.get("item").cloned().unwrap_or_default();
                        if item.get("type").and_then(serde_json::Value::as_str)
                            == Some("agent_message")
                        {
                            text = item
                                .get("text")
                                .and_then(serde_json::Value::as_str)
                                .map(str::to_owned);
                        }
                    }
                    Some("turn.completed") => {
                        let u = event.get("usage").cloned().unwrap_or_default();
                        usage.input += number(&u, "input_tokens");
                        usage.cached += number(&u, "cached_input_tokens");
                        usage.output += number(&u, "output_tokens");
                    }
                    // `{"type":"error","message":…}` or `{"type":"turn.failed","error":{"message":…}}`.
                    Some("error") => return Err(failed(kind, &message_at(&event, "message"))),
                    Some("turn.failed") => {
                        let error = event.get("error").cloned().unwrap_or_default();
                        return Err(failed(kind, &message_at(&error, "message")));
                    }
                    // Keep reading after other events, including item-level warnings.
                    _ => {}
                }
            }
            text.map(|text| Reply { text, usage })
                .ok_or(CallError::Output)
        }
        AgentKind::Antigravity => {
            // `{"event":"result","result":{"status":"SUCCESS","response":…,"error":…,"usage":…}}`
            let result = out
                .lines()
                .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
                .filter(|event| {
                    event.get("event").and_then(serde_json::Value::as_str) == Some("result")
                })
                .filter_map(|event| event.get("result").cloned())
                .next_back()
                .ok_or(CallError::Output)?;
            if result.get("status").and_then(serde_json::Value::as_str) != Some("SUCCESS") {
                return Err(failed(
                    kind,
                    &format!(
                        "{} {}",
                        message_at(&result, "status"),
                        message_at(&result, "error")
                    ),
                ));
            }
            let text = result
                .get("response")
                .and_then(serde_json::Value::as_str)
                .ok_or(CallError::Output)?
                .to_owned();
            let usage = result.get("usage").cloned().unwrap_or_default();
            let cached = number(&usage, "cache_read_tokens");
            Ok(Reply {
                text,
                usage: Usage {
                    input: number(&usage, "input_tokens"),
                    cached,
                    output: number(&usage, "output_tokens") + number(&usage, "thinking_tokens"),
                    cost_usd: None,
                },
            })
        }
        AgentKind::Gemini => {
            let value: serde_json::Value =
                serde_json::from_str(out.trim()).map_err(|_| CallError::Output)?;
            // `{"error":{"type":"FatalAuthenticationError","message":…,"code":41}}`.
            if let Some(error) = value.get("error").filter(|e| !e.is_null()) {
                return Err(failed(
                    kind,
                    &format!(
                        "{} {} code\":{}",
                        message_at(error, "type"),
                        message_at(error, "message"),
                        message_at(error, "code")
                    ),
                ));
            }
            let text = value
                .get("response")
                .and_then(serde_json::Value::as_str)
                .ok_or(CallError::Output)?
                .to_owned();
            let mut usage = Usage::default();
            if let Some(models) = value
                .pointer("/stats/models")
                .and_then(serde_json::Value::as_object)
            {
                for model in models.values() {
                    let tokens = model.get("tokens").cloned().unwrap_or_default();
                    usage.input += number(&tokens, "prompt");
                    usage.cached += number(&tokens, "cached");
                    usage.output += number(&tokens, "candidates");
                }
            }
            Ok(Reply { text, usage })
        }
    }
}

/// The installed agent CLIs, found like every agent start finds them (`PATH`, the login
/// shell's folders, the usual install folders).
pub struct CliAgent {
    dirs: Vec<PathBuf>,
}

impl CliAgent {
    #[must_use]
    pub fn new() -> Self {
        Self {
            dirs: crate::agent::detect::search_dirs(),
        }
    }

    fn locate(&self, kind: AgentKind) -> Option<PathBuf> {
        crate::agent::detect::detect_program_in(program(kind), &self.dirs)
    }
}

impl Default for CliAgent {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl Agent for CliAgent {
    fn installed(&self, kind: AgentKind) -> bool {
        self.locate(kind).is_some()
    }

    async fn codex_signed_in(&self) -> bool {
        let Some(program) = self.locate(AgentKind::Codex) else {
            return false;
        };
        // Status readers and repository passes share a check within each process. Keep only
        // unsuccessful checks briefly; a newly failed call must never reuse an earlier success.
        static LAST_FAILURE: tokio::sync::Mutex<Option<(PathBuf, std::time::Instant)>> =
            tokio::sync::Mutex::const_new(None);
        let mut last = LAST_FAILURE.lock().await;
        if last
            .as_ref()
            .is_some_and(|(path, at)| path == &program && at.elapsed() < Duration::from_secs(30))
        {
            return false;
        }
        let signed_in = crate::codex_usage::fetch_with_fallback(
            &program,
            time::OffsetDateTime::now_utc().unix_timestamp(),
        )
        .await
        .is_ok();
        *last = (!signed_in).then(|| (program, std::time::Instant::now()));
        signed_in
    }

    async fn ask(
        &self,
        kind: AgentKind,
        model: &str,
        system: &str,
        user: &str,
    ) -> Result<Reply, CallError> {
        let program = self.locate(kind).ok_or(CallError::Missing)?;
        // An empty folder: the agent sees no repository, no project settings, no memory file.
        let dir = tempfile::tempdir().map_err(|_| CallError::Start)?;
        let dir_text = dir.path().to_string_lossy().into_owned();
        let shim = crate::agent::win_shim::direct(&program);
        let mut command = tokio::process::Command::new(&shim.program);
        command
            .args(&shim.args)
            .args(args(kind, model, system, &dir_text))
            .current_dir(dir.path())
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true);
        crate::agent::env::apply(
            &mut command,
            crate::agent::detect::launch_env(&program, &self.dirs),
        );
        if kind == AgentKind::Pi
            && let Some(ca) = crate::agent::pi_rpc::paired_ca()
        {
            command.env("NODE_EXTRA_CA_CERTS", ca);
        }
        shim.set_path(command.as_std_mut());
        #[cfg(windows)]
        {
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = command.spawn().map_err(|_| CallError::Start)?;
        let input = stdin(kind, system, user);
        let mut pipe = child.stdin.take().ok_or(CallError::Start)?;
        let run = async move {
            pipe.write_all(input.as_bytes())
                .await
                .map_err(|_| CallError::Start)?;
            drop(pipe);
            child
                .wait_with_output()
                .await
                .map_err(|_| CallError::Output)
        };
        let output = tokio::time::timeout(CALL_TIMEOUT, run)
            .await
            .map_err(|_| CallError::Timeout)??;
        let mut bytes = output.stdout;
        bytes.truncate(MAX_OUTPUT_BYTES);
        let mut errors = output.stderr;
        errors.truncate(MAX_ERROR_BYTES);
        settle(
            kind,
            &String::from_utf8_lossy(&bytes),
            &String::from_utf8_lossy(&errors),
            output.status.success(),
        )
    }
}

/// The result of a finished call from its stdout, stderr and exit status: the answer, or the
/// cause the agent names. An agent that ended with an error and said nothing known in its output
/// is read from its stderr (Gemini CLI writes its JSON error there, a CLI its argument errors).
///
/// # Errors
/// The [`CallError`] of the call.
pub fn settle(kind: AgentKind, out: &str, err: &str, success: bool) -> Result<Reply, CallError> {
    match parse_output(kind, out) {
        Ok(reply) => Ok(reply),
        Err(known) if known.passed_over_until(0).is_some() => Err(known),
        Err(other) => match cause(kind, err) {
            Some(known) if !success || other == CallError::Failed => Err(known),
            _ if !success => Err(CallError::Failed),
            _ => Err(other),
        },
    }
}

/// The agent's key in the usage cache and in triage's state (its serde name).
#[must_use]
pub const fn key(kind: AgentKind) -> &'static str {
    kind.id()
}

/// Whether `kind` is at its usage limit now, as the dispatcher's usage cache says
/// (`<state dir>/usage-cache.json`): a lock in force, or a window used up. Gemini reports no
/// usage there and counts as free.
#[must_use]
pub fn at_limit(
    cache: &crate::orchestration::dispatch::usage::UsageCache,
    kind: AgentKind,
    now: i64,
) -> bool {
    !below(cache, kind, now, 100)
}

/// Whether `kind` is used less than `percent` in each of its windows and not locked now, as the
/// dispatcher's usage cache says. The pass over the older issues runs only below the user's
/// threshold for new workers (`dispatch.usage_threshold_percent`, #1471), so it never takes
/// the room the workers need. Gemini reports no usage there and counts as free.
#[must_use]
pub fn below(
    cache: &crate::orchestration::dispatch::usage::UsageCache,
    kind: AgentKind,
    now: i64,
    percent: u8,
) -> bool {
    if kind == AgentKind::Gemini {
        return true;
    }
    let key = key(kind);
    if cache.locks.get(key).is_some_and(|lock| now < lock.until) {
        return false;
    }
    cache.agents.get(key).is_none_or(|saved| {
        saved
            .snapshot
            .five_hour
            .iter()
            .chain(saved.snapshot.seven_day.iter())
            .all(|w| w.effective_percent(now) < percent)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claude_output_is_read_with_its_cost() {
        let out = r#"{"type":"result","is_error":false,"result":"{\"a\":1}","total_cost_usd":0.0012,"usage":{"input_tokens":900,"cache_creation_input_tokens":0,"cache_read_input_tokens":100,"output_tokens":120}}"#;
        let reply = parse_output(AgentKind::ClaudeCode, out).unwrap();
        assert_eq!(reply.text, r#"{"a":1}"#);
        assert_eq!(reply.usage.input, 1000);
        assert_eq!(reply.usage.cached, 100);
        assert_eq!(reply.usage.output, 120);
        assert_eq!(reply.usage.cost_usd, Some(0.0012));
        let failed = r#"{"type":"result","is_error":true,"result":"limit"}"#;
        assert_eq!(
            parse_output(AgentKind::ClaudeCode, failed),
            Err(CallError::Failed)
        );
        assert_eq!(
            parse_output(AgentKind::ClaudeCode, "oops"),
            Err(CallError::Output)
        );
    }

    #[test]
    fn codex_output_is_read_from_its_events() {
        let out = "{\"type\":\"thread.started\"}\n\
                   {\"type\":\"item.completed\",\"item\":{\"type\":\"reasoning\",\"text\":\"x\"}}\n\
                   {\"type\":\"item.completed\",\"item\":{\"type\":\"agent_message\",\"text\":\"{}\"}}\n\
                   {\"type\":\"turn.completed\",\"usage\":{\"input_tokens\":13800,\"cached_input_tokens\":10000,\"output_tokens\":90}}\n";
        let reply = parse_output(AgentKind::Codex, out).unwrap();
        assert_eq!(reply.text, "{}");
        assert_eq!(reply.usage.input, 13_800);
        assert_eq!(reply.usage.cached, 10_000);
        assert_eq!(
            parse_output(AgentKind::Codex, "{\"type\":\"turn.failed\"}"),
            Err(CallError::Failed)
        );
    }

    #[test]
    fn gemini_output_is_read() {
        let out = r#"{"response":"{}","stats":{"models":{"gemini-x":{"tokens":{"prompt":700,"candidates":80,"cached":0}}}}}"#;
        let reply = parse_output(AgentKind::Gemini, out).unwrap();
        assert_eq!(reply.text, "{}");
        assert_eq!(reply.usage.input, 700);
        assert_eq!(reply.usage.output, 80);
    }

    #[test]
    fn the_call_has_no_tools_and_no_session() {
        let claude = args(AgentKind::ClaudeCode, "haiku", "rules", "/tmp/x");
        for flag in [
            "--no-session-persistence",
            "--strict-mcp-config",
            "--disable-slash-commands",
        ] {
            assert!(claude.iter().any(|a| a == flag), "{flag}");
        }
        assert!(claude.windows(2).any(|w| w == ["--tools", ""]));
        assert!(claude.windows(2).any(|w| w == ["--model", "haiku"]));
        assert!(
            !claude.iter().any(|a| a == "--effort"),
            "haiku omits --effort"
        );
        assert_eq!(claude.last().map(String::as_str), Some("rules"));
        let claude_sonnet = args(AgentKind::ClaudeCode, "sonnet", "rules", "/tmp/x");
        assert!(
            claude_sonnet
                .windows(2)
                .any(|w| w == ["--effort", "medium"])
        );
        assert_eq!(claude_sonnet.last().map(String::as_str), Some("rules"));
        let codex = args(AgentKind::Codex, "gpt-6-luna", "rules", "/tmp/x");
        assert!(
            codex
                .windows(2)
                .any(|w| w == ["-c", crate::agent::worker::CODEX_REASONING_EFFORT_MEDIUM])
        );
        assert!(codex.windows(2).any(|w| w == ["-s", "read-only"]));
        assert!(codex.windows(2).any(|w| w == ["-C", "/tmp/x"]));
        assert!(codex.iter().any(|a| a == "--ephemeral"));
        assert!(
            !codex
                .iter()
                .any(|a| a.contains("dangerously") || a == "--yolo")
        );
        let gemini = args(AgentKind::Gemini, "flash-lite", "rules", "/tmp/x");
        assert!(gemini.windows(2).any(|w| w == ["--model", "flash-lite"]));
        assert!(!gemini.iter().any(|a| a == "--yolo" || a == "-y"));
        assert_eq!(stdin(AgentKind::ClaudeCode, "rules", "issue"), "issue");
        assert!(stdin(AgentKind::Codex, "rules", "issue").starts_with("rules"));
    }

    #[test]
    fn an_agent_at_its_limit_is_skipped() {
        use crate::orchestration::dispatch::usage::{Lock, UsageCache};
        let mut cache = UsageCache::default();
        assert!(!at_limit(&cache, AgentKind::ClaudeCode, 100));
        cache.locks.insert(
            "claude_code".into(),
            Lock {
                until: 200,
                known: true,
            },
        );
        assert!(at_limit(&cache, AgentKind::ClaudeCode, 100));
        assert!(
            !at_limit(&cache, AgentKind::ClaudeCode, 300),
            "the lock ran out"
        );
        assert!(!at_limit(&cache, AgentKind::Codex, 100));
        assert!(!at_limit(&cache, AgentKind::Gemini, 100));
    }

    /// Every answer form of the three CLIs (#1407): an answer, not signed in, at the limit, an
    /// unknown model, a CLI without an option of the call, an unusable output, an unknown error.
    #[test]
    fn every_answer_form_has_its_code() {
        use AgentKind::{ClaudeCode, Codex, Gemini};
        let code = |kind, out: &str, err: &str, ok: bool| match settle(kind, out, err, ok) {
            Ok(reply) => format!("ok:{}", reply.text),
            Err(e) => e.code().to_owned(),
        };
        let claude = |result: &str| {
            serde_json::json!({"type": "result", "is_error": true, "result": result}).to_string()
        };
        let codex =
            |message: &str| serde_json::json!({"type": "error", "message": message}).to_string();
        let gemini = |kind: &str, message: &str, code: u32| {
            serde_json::json!({"error": {"type": kind, "message": message, "code": code}})
                .to_string()
        };
        #[rustfmt::skip]
        let cases: Vec<(AgentKind, String, &str, bool, &str)> = vec![
            (ClaudeCode, r#"{"is_error":false,"result":"{}"}"#.into(), "", true, "ok:{}"),
            (ClaudeCode, claude("Not logged in · Please run /login"), "", false, "login"),
            (ClaudeCode, claude("Invalid API key · Please run /login"), "", false, "login"),
            (ClaudeCode, claude("Claude AI usage limit reached|4102444800"), "", false, "limit"),
            (ClaudeCode, claude("You've hit your limit · resets 3pm (Europe/Berlin)"), "", false, "limit"),
            (ClaudeCode, claude("There's an issue with the selected model (haiku-x). It may not exist or you may not have access to it."), "", false, "model"),
            (ClaudeCode, String::new(), "error: unknown option '--tools'", false, "unsupported"),
            (ClaudeCode, "Hello".into(), "", true, "output"),
            (ClaudeCode, claude("Overloaded"), "", false, "failed"),
            (ClaudeCode, String::new(), "", false, "failed"),
            (Codex, r#"{"type":"item.completed","item":{"type":"agent_message","text":"{}"}}"#.into(), "", true, "ok:{}"),
            (Codex, codex("unexpected status 401 Unauthorized: Not logged in"), "", false, "login"),
            (Codex, String::new(), "Error: Not logged in. Run `codex login`.", false, "login"),
            (Codex, codex("You've hit your usage limit. Try again at Nov 24th, 2099 2:39 PM."), "", false, "limit"),
            (Codex, r#"{"type":"turn.failed","error":{"message":"The 'gpt-x' model is not supported when using Codex with a ChatGPT account."}}"#.into(), "", false, "model"),
            (Codex, String::new(), "error: unexpected argument '--ephemeral' found", false, "unsupported"),
            (Codex, "{\"type\":\"item.completed\",\"item\":{\"type\":\"error\",\"message\":\"Model metadata not found\"}}\n{\"type\":\"turn.completed\"}".into(), "", true, "output"),
            (Codex, r#"{"type":"turn.failed","error":{"message":"stream disconnected"}}"#.into(), "", false, "failed"),
            (Gemini, r#"{"response":"{}"}"#.into(), "", true, "ok:{}"),
            (Gemini, String::new(), r#"{"error":{"type":"FatalAuthenticationError","message":"Please set an Auth method in your settings.json or specify one of the following environment variables before running: GEMINI_API_KEY","code":41}}"#, false, "login"),
            (Gemini, gemini("Error", "[API Error: You have exhausted your capacity on this model.]", 429), "", false, "limit"),
            (Gemini, String::new(), "Quota exceeded for quota metric 'Gemini requests' (RESOURCE_EXHAUSTED)", false, "limit"),
            (Gemini, gemini("ModelNotFoundError", "Requested entity was not found.", 404), "", false, "model"),
            (Gemini, String::new(), "Unknown arguments: output-format, outputFormat", false, "unsupported"),
            (Gemini, r#"{"response":null}"#.into(), "", true, "output"),
            (Gemini, gemini("Error", "socket hang up", 1), "", false, "failed"),
        ];
        for (kind, out, err, ok, want) in &cases {
            assert_eq!(code(*kind, out, err, *ok), *want, "{kind:?} {out} {err}");
        }
    }

    #[test]
    fn a_limit_keeps_its_reset_or_waits_its_cooldown() {
        let reset = |text: &str| match cause(AgentKind::ClaudeCode, text) {
            Some(CallError::Limit { until }) => until,
            other => panic!("{other:?}"),
        };
        assert_eq!(
            reset("Claude AI usage limit reached|4102444800"),
            Some(4_102_444_800)
        );
        let err = CallError::Limit { until: None };
        assert_eq!(err.passed_over_until(100), Some(100 + LIMIT_COOLDOWN_SECS));
        let err = CallError::Limit { until: Some(50) };
        assert_eq!(
            err.passed_over_until(100),
            Some(100 + LIMIT_COOLDOWN_SECS),
            "a reset in the past is none"
        );
        assert_eq!(CallError::Timeout.passed_over_until(100), None);
        assert_eq!(CallError::Failed.passed_over_until(100), None);
        assert!(CallError::SignedOut.needs_person());
        assert!(!CallError::Limit { until: None }.needs_person());
    }
}
