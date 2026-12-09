//! A running agent chat: one long-lived child per chat. The transport is chosen by the agent's
//! [`Transport`]; callers only see [`AgentChannel`].

use super::acp::{AcpSession, acp_args};
use super::codex_app::{CodexSession, app_server_command};
use super::pi_rpc::PiSession;
use super::{AgentKind, Transport, env};
use crate::orchestrator_chat::{ChatEvent, ChatSession};
use async_trait::async_trait;
use std::ffi::OsString;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Arc;
use tokio::process::Command;

/// Appended to Claude Code's system prompt: text only, nothing is sent by the AI.
const SYSTEM_PROMPT: &str = "You are the answer assistant of Gitoodo. You only discuss and draft \
text; you have no tools and never post, send or change anything yourself.";

/// The same for a chat that may look things up ([`Research`], #2062): reading, never changing.
const RESEARCH_PROMPT: &str = "You are the interview assistant of Gitoodo. You discuss and draft \
text. You may only look things up with the read-only tools you have (reading and searching files \
of the repository in your working folder where you have them, searching and reading the web); \
you never post, send or change anything yourself.";

/// Claude Code's built-in tools for [`Research::Web`]: search and read web pages, nothing local.
pub const CLAUDE_WEB_TOOLS: &str = "WebSearch,WebFetch";
/// Claude Code's built-in tools for [`Research::RepoAndWeb`]: [`CLAUDE_WEB_TOOLS`] and reading
/// the files of the working folder. No tool that writes, edits or runs anything.
pub const CLAUDE_READ_TOOLS: &str = "Read,Grep,Glob,WebSearch,WebFetch";

/// What a text chat may look up on its own (#2062: the idea interview researches before it
/// asks). Only what Gitoodo itself can hold to reading: Claude Code gets exactly the read-only
/// tools of [`claude_args`], OpenCode its web tools ([`super::acp::profile::WEB_TOOLS`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Research {
    /// No tools: text only.
    #[default]
    None,
    /// Search and read the web.
    Web,
    /// Read the files of the working folder (a checkout of the repository) and the web.
    RepoAndWeb,
}

#[derive(Debug, Clone)]
pub struct AgentConfig {
    pub kind: AgentKind,
    /// The program; from [`super::detect`].
    pub program: PathBuf,
    /// The child's environment (allowlisted, see [`env`]).
    pub env: Vec<(OsString, OsString)>,
    pub cwd: Option<PathBuf>,
    /// `--model` value (#341); `None` = the CLI's default.
    pub model: Option<String>,
    /// MCP servers the agent gets (ACP `session/new`); the orchestrator chat's `gitoodo mcp`
    /// (#425). Their tool calls are the only permission requests the client allows.
    pub mcp_servers: Vec<McpServer>,
    /// Instructions for an agent without Claude Code's system prompt flag: an ACP agent gets them
    /// with the first message (ACP has no system prompt), Codex as the thread's developer
    /// instructions; `None` = none.
    pub instructions: Option<String>,
    /// The arguments the user set for the ACP agent (#1821), placed after its program; empty for
    /// every other agent, whose arguments Gitoodo builds.
    pub args: Vec<String>,
    /// Grant every permission request of an ACP agent (#1821): a worker of the ACP agent, which
    /// works unattended in its worktree like a Gemini CLI worker with `--yolo`. Chats keep it off
    /// and grant only the tools of their MCP servers.
    pub grant_tools: bool,
    /// Pi reasoning level override for interactive, latency-sensitive interviews.
    pub pi_thinking: Option<&'static str>,
    /// What the chat may look up on its own; [`Research::None`] for every chat but the idea
    /// interview (#2062).
    pub research: Research,
}

/// A stdio MCP server handed to an agent: `name` is the server's id inside the session, so its
/// tools read `mcp__<name>__<tool>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpServer {
    pub name: String,
    pub command: PathBuf,
    pub args: Vec<String>,
}

impl AgentConfig {
    /// A config with the allowlisted process environment and a `PATH` that starts at the
    /// program's folder and holds the folders agents are searched in ([`super::detect::launch_env`]).
    #[must_use]
    pub fn new(kind: AgentKind, program: PathBuf) -> Self {
        Self {
            kind,
            env: super::detect::launch_env(&program, &super::detect::search_dirs()),
            program,
            cwd: None,
            model: None,
            mcp_servers: Vec::new(),
            instructions: None,
            args: Vec::new(),
            grant_tools: false,
            pi_thinking: None,
            research: Research::None,
        }
    }
}

/// An image sent along with a message (#2062): its media type, its bytes in base64 (Claude Code
/// and ACP agents take it inline) and the private file it is kept in (Codex reads it from there).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PromptImage {
    pub media_type: String,
    pub base64: String,
    pub path: PathBuf,
}

/// A running chat, whatever the transport.
#[async_trait]
pub trait AgentChannel: Send + Sync {
    /// One user message; replies arrive through the event callback.
    async fn send(&self, text: &str) -> Result<(), String>;
    /// One user message with `images`. `Ok(true)` when the images went in (or there were none),
    /// `Ok(false)` when this agent takes no images: then the text went alone.
    async fn send_with_images(&self, text: &str, images: &[PromptImage]) -> Result<bool, String> {
        self.send(text).await.map(|()| images.is_empty())
    }
    /// Ends the chat; the event stream finishes with [`ChatEvent::Ended`].
    async fn stop(&self);
    /// Interrupts the running turn (ACP `session/cancel`); a no-op for transports without it.
    async fn cancel(&self) {}
}

pub type AgentSession = Box<dyn AgentChannel>;

#[async_trait]
impl AgentChannel for ChatSession {
    async fn send(&self, text: &str) -> Result<(), String> {
        Self::send(self, text).await
    }
    async fn send_with_images(&self, text: &str, images: &[PromptImage]) -> Result<bool, String> {
        self.send_content(text, images).await.map(|()| true)
    }
    async fn stop(&self) {
        Self::stop(self).await;
    }
}

/// Command line of Claude Code's headless mode: no saved session and, with [`Research::None`], no
/// tools. With research (#2062) only the read-only tools ([`CLAUDE_WEB_TOOLS`], with a checkout
/// [`CLAUDE_READ_TOOLS`]) exist at all, the web ones pre-approved (headless mode cannot ask; the
/// file tools need no approval inside the working folder and are refused outside it), only the
/// user's own settings are read (a repository's settings could add hooks or permissions) and no
/// MCP server of the repository is started.
#[must_use]
pub fn claude_args(model: Option<&str>, research: Research) -> Vec<String> {
    let (tools, prompt) = match research {
        Research::None => ("", SYSTEM_PROMPT),
        Research::Web => (CLAUDE_WEB_TOOLS, RESEARCH_PROMPT),
        Research::RepoAndWeb => (CLAUDE_READ_TOOLS, RESEARCH_PROMPT),
    };
    let mut args: Vec<String> = [
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        "--no-session-persistence",
        "--tools",
        tools,
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .collect();
    if research != Research::None {
        args.extend(
            [
                "--allowedTools",
                CLAUDE_WEB_TOOLS,
                "--setting-sources",
                "user",
                "--strict-mcp-config",
            ]
            .map(str::to_owned),
        );
    }
    args.push("--append-system-prompt".to_owned());
    args.push(prompt.to_owned());
    args.extend(super::worker::claude_effort_args(model));
    if let Some(model) = model {
        args.push("--model".to_owned());
        args.push(model.to_owned());
    }
    args
}

/// The child command of the stream-json transport.
#[must_use]
pub fn stream_json_command(config: &AgentConfig) -> Command {
    let shim = super::win_shim::direct(&config.program);
    let mut command = Command::new(&shim.program);
    command
        .args(&shim.args)
        .args(claude_args(config.model.as_deref(), config.research))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    env::apply(&mut command, config.env.clone());
    shim.set_path(command.as_std_mut());
    if let Some(cwd) = &config.cwd {
        command.current_dir(cwd);
    }
    command
}

/// The child command of the ACP transport: the agent's ACP arguments, the allowlisted
/// environment (no API key is ever added). Gemini CLI's agent-mode switch is spelled as the
/// installed version takes it ([`super::capability::gemini_acp_flag_of`]).
#[must_use]
pub fn acp_command(config: &AgentConfig) -> Command {
    let mut args = acp_args(config.kind, config.model.as_deref());
    args.extend(config.args.iter().cloned());
    let gemini = config.kind == AgentKind::Gemini
        || config
            .program
            .file_stem()
            .is_some_and(|s| s.eq_ignore_ascii_case("gemini"));
    if gemini
        && args
            .iter()
            .take_while(|a| *a != "--")
            .any(|a| a == super::capability::GEMINI_EXPERIMENTAL_ACP)
    {
        let flag = super::capability::gemini_acp_flag_of(&config.program);
        args = super::capability::with_gemini_acp_flag(&args, flag);
    }
    let shim = super::win_shim::direct(&config.program);
    let mut command = Command::new(&shim.program);
    command
        .args(&shim.args)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let mut vars = config.env.clone();
    let servers: Vec<&str> = config.mcp_servers.iter().map(|s| s.name.as_str()).collect();
    vars.extend(super::acp::profile::acp_env(
        config.kind,
        config.model.as_deref(),
        &servers,
        config.research != Research::None,
    ));
    env::apply(&mut command, vars);
    shim.set_path(command.as_std_mut());
    if let Some(cwd) = &config.cwd {
        command.current_dir(cwd);
    }
    command
}

/// The question card's chat on `kind` with `model` (#425). Gemini CLI (ACP, no system prompt) and
/// Codex (developer instructions) get the same text-only instructions as Claude Code's system
/// prompt.
#[must_use]
pub fn question_chat(kind: AgentKind, program: PathBuf, model: Option<String>) -> AgentConfig {
    let mut config = AgentConfig::new(kind, program);
    config.model = model;
    if kind.transport() != Transport::StreamJson {
        config.instructions = Some(SYSTEM_PROMPT.to_owned());
    }
    config
}

/// The idea interview's chat on `kind` with `model` (#2062): like [`question_chat`], plus the
/// research Gitoodo can hold to reading. `checkout` is the local copy of the repository the idea
/// is for, when this computer has one.
///
/// - Claude Code works in the checkout with only its read-only file tools and the web
///   ([`Research::RepoAndWeb`]); without a checkout it gets the web only and no folder, so its file
///   tools cannot reach anything.
/// - OpenCode gets the web only and no folder: a repository's own OpenCode configuration could
///   widen what its tools may do there.
/// - Codex works in the checkout as every Codex chat runs: a read-only sandbox, its shell tools
///   off, every approval declined. It reads the repository's agent guide on its own; it has no
///   tool to read further files.
/// - Gemini CLI, Pi and a configured ACP agent stay as they are, without a folder: Gitoodo cannot
///   hold them to reading. They work from the repository profile in the prompt.
#[must_use]
pub fn interview_chat(
    kind: AgentKind,
    program: PathBuf,
    model: Option<String>,
    checkout: Option<PathBuf>,
) -> AgentConfig {
    let mut config = question_chat(kind, program, model);
    match kind {
        AgentKind::ClaudeCode => {
            config.research = if checkout.is_some() {
                Research::RepoAndWeb
            } else {
                Research::Web
            };
            config.cwd = checkout;
        }
        AgentKind::OpenCode => {
            config.research = Research::Web;
            config.instructions = Some(RESEARCH_PROMPT.to_owned());
        }
        AgentKind::Codex => config.cwd = checkout,
        AgentKind::Pi => {
            config.pi_thinking = Some("off");
        }
        AgentKind::Gemini | AgentKind::Antigravity | AgentKind::Acp => {}
    }
    if kind != AgentKind::ClaudeCode {
        config.instructions = Some(format!(
            "{RESEARCH_PROMPT} Gitoodo also executes the read-only research requests described in your prompt. Return exactly one requested JSON object."
        ));
    }
    config
}

/// Starts a chat; every event goes to `emit` from a background task, the last one is
/// [`ChatEvent::Ended`].
///
/// # Errors
/// The transport is not implemented yet, or the program cannot be started.
pub fn start(
    config: &AgentConfig,
    emit: Arc<dyn Fn(ChatEvent) + Send + Sync>,
) -> Result<AgentSession, String> {
    match config.kind.transport() {
        Transport::StreamJson => {
            let session = ChatSession::from_command(stream_json_command(config), emit)?;
            Ok(Box::new(session))
        }
        Transport::Acp => {
            let session = AcpSession::from_command(acp_command(config), config, emit)?;
            Ok(Box::new(session))
        }
        Transport::AppServer => {
            let session = CodexSession::from_command(app_server_command(config), config, emit)?;
            Ok(Box::new(session))
        }
        Transport::PiRpc => {
            let session = PiSession::start(config, emit)?;
            Ok(Box::new(session))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        AgentKind, RESEARCH_PROMPT, Research, SYSTEM_PROMPT, acp_command, claude_args,
        interview_chat, question_chat,
    };
    use std::path::PathBuf;

    fn value_after<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
        args.iter()
            .position(|a| a == flag)
            .and_then(|i| args.get(i + 1))
            .map(String::as_str)
    }

    #[test]
    fn the_interview_reads_the_checkout_and_the_web_but_changes_nothing() {
        let checkout = PathBuf::from("/work/me/app");
        let claude = interview_chat(
            AgentKind::ClaudeCode,
            PathBuf::from("claude"),
            None,
            Some(checkout.clone()),
        );
        assert_eq!(claude.research, Research::RepoAndWeb);
        assert_eq!(claude.cwd.as_deref(), Some(checkout.as_path()));
        let args = claude_args(None, claude.research);
        let tools = value_after(&args, "--tools").expect("a tool list");
        assert_eq!(tools, "Read,Grep,Glob,WebSearch,WebFetch");
        for writer in ["Edit", "Write", "Bash", "NotebookEdit", "Agent", "Task"] {
            assert!(!tools.split(',').any(|t| t == writer), "{writer} offered");
        }
        // Only the web is pre-approved; the repository's own settings and MCP servers stay out.
        assert_eq!(
            value_after(&args, "--allowedTools"),
            Some("WebSearch,WebFetch")
        );
        assert_eq!(value_after(&args, "--setting-sources"), Some("user"));
        assert!(args.iter().any(|a| a == "--strict-mcp-config"));
        assert_eq!(
            value_after(&args, "--append-system-prompt"),
            Some(RESEARCH_PROMPT)
        );
        assert!(!args.iter().any(|a| a.contains("dangerously")));

        // Without a checkout: the web only, and no folder its file tools could reach.
        let fresh = interview_chat(AgentKind::ClaudeCode, PathBuf::from("claude"), None, None);
        assert_eq!(fresh.research, Research::Web);
        assert_eq!(fresh.cwd, None);
        let args = claude_args(None, fresh.research);
        assert_eq!(value_after(&args, "--tools"), Some("WebSearch,WebFetch"));

        // OpenCode: the web only, never the checkout.
        let opencode = interview_chat(
            AgentKind::OpenCode,
            PathBuf::from("opencode"),
            None,
            Some(checkout.clone()),
        );
        assert_eq!(opencode.cwd, None);
        assert_eq!(opencode.research, Research::Web);
        let content = acp_command(&opencode)
            .as_std()
            .get_envs()
            .find(|(k, _)| *k == "OPENCODE_CONFIG_CONTENT")
            .and_then(|(_, v)| v)
            .map(|v| v.to_string_lossy().into_owned())
            .unwrap_or_default();
        let config: serde_json::Value = serde_json::from_str(&content).unwrap_or_default();
        assert_eq!(
            config["permission"],
            serde_json::json!({"*": "deny", "webfetch": "allow", "websearch": "allow"})
        );

        // Codex: the checkout in its read-only sandbox, no research tools.
        let codex = interview_chat(
            AgentKind::Codex,
            PathBuf::from("codex"),
            None,
            Some(checkout.clone()),
        );
        assert_eq!(codex.cwd.as_deref(), Some(checkout.as_path()));
        assert_eq!(codex.research, Research::None);
        assert!(
            codex
                .instructions
                .as_deref()
                .unwrap()
                .contains("research requests")
        );

        // Agents Gitoodo cannot hold to reading get neither folder nor research.
        for kind in [AgentKind::Gemini, AgentKind::Pi, AgentKind::Acp] {
            let other = interview_chat(kind, PathBuf::from("agent"), None, Some(checkout.clone()));
            assert_eq!(other.cwd, None, "{kind:?}");
            assert_eq!(other.research, Research::None, "{kind:?}");
        }
    }

    #[test]
    fn other_chats_keep_no_tools() {
        let claude = question_chat(AgentKind::ClaudeCode, PathBuf::from("claude"), None);
        assert_eq!(claude.research, Research::None);
        let args = claude_args(None, claude.research);
        assert_eq!(value_after(&args, "--tools"), Some(""));
        assert!(!args.iter().any(|a| a == "--allowedTools"));
        assert_eq!(
            value_after(&args, "--append-system-prompt"),
            Some(SYSTEM_PROMPT)
        );
    }

    #[test]
    fn question_chat_gives_gemini_and_codex_the_text_only_instructions() {
        let claude = question_chat(AgentKind::ClaudeCode, PathBuf::from("claude"), None);
        assert_eq!(claude.instructions, None);
        for kind in [AgentKind::Gemini, AgentKind::Codex] {
            let acp = question_chat(kind, PathBuf::from("agent"), Some("m".into()));
            assert_eq!(acp.instructions.as_deref(), Some(SYSTEM_PROMPT));
            assert!(acp.mcp_servers.is_empty());
            assert_eq!(acp.model.as_deref(), Some("m"));
        }
    }

    #[test]
    fn model_flag_only_with_a_selection() {
        assert!(
            !claude_args(None, Research::None)
                .iter()
                .any(|a| a == "--model")
        );
        assert!(
            claude_args(Some("haiku"), Research::None)
                .windows(2)
                .any(|w| w == ["--model", "haiku"])
        );
        assert!(
            claude_args(None, Research::None)
                .windows(2)
                .any(|w| w == ["--effort", "medium"])
        );
        assert!(
            !claude_args(Some("haiku"), Research::None)
                .iter()
                .any(|a| a == "--effort"),
            "haiku omits --effort"
        );
        assert!(
            claude_args(Some("sonnet"), Research::None)
                .windows(2)
                .any(|w| w == ["--effort", "medium"])
        );
        assert!(
            claude_args(None, Research::None)
                .iter()
                .any(|a| a == "stream-json"),
            "still the subscription stream-json mode, no API key option"
        );
    }
}
