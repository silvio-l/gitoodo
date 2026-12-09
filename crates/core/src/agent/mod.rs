//! The agent interface (#338, spec 12): one trait-shaped surface for "an installed AI CLI the
//! user is logged in to", with transports behind it. Claude Code runs over its headless
//! stream-json mode ([`Transport::StreamJson`]), Gemini CLI over ACP ([`Transport::Acp`], #342) and
//! Codex over its own app server ([`Transport::AppServer`]); callers only see [`AgentChannel`].
//!
//! Rules: the child runs with the user's own login and a minimal allowlisted environment (no API
//! keys, no forge tokens, see [`env`]); it gets no tools, so it can only write text; the app
//! shows the answer draft and the human sends it. Nothing is persisted. Documented in
//! `docs/ai-assist.md`.

pub mod acp;
pub mod antigravity_login;
pub mod capability;
pub mod catalog;
pub mod claude_store;
pub mod claude_trust;
pub mod cleanup;
pub mod codex_app;
pub mod codex_log;
pub mod codex_turns;
pub mod command_line;
pub mod context;
pub mod detect;
pub mod draft;
pub mod env;
pub mod first_run;
pub mod hook_cli;
pub mod hook_payload;
pub mod issue_model;
pub mod lean;
pub mod limit_notice;
pub mod live;
pub mod login;
pub mod login_transfer;
pub mod machine_model;
pub mod model;
pub mod once;
pub mod pi_rpc;
pub mod resume;
pub mod role;
pub mod session;
pub mod win_shim;
pub mod worker;

pub use context::{QuestionContext, build_context};
pub use detect::{AgentStatus, detect, detect_in, probe_version};
pub use draft::{AnswerDraft, DRAFT_CLOSE, DRAFT_OPEN, parse_draft};
pub use model::{
    AgentStep, DEFAULT_MODEL, MODELS, ModelFallback, Selection, StepModels, is_unset, recommended,
    select_for, select_model,
};
pub use session::{
    AgentChannel, AgentConfig, AgentSession, McpServer, PromptImage, Research, interview_chat,
    question_chat, start,
};

/// A supported agent CLI: Claude Code (stream-json), Gemini CLI (ACP, #424), Antigravity (ACP),
/// Codex (its app server), OpenCode (ACP), Pi (its RPC mode) and an ACP agent the user configures (#1821).
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum AgentKind {
    ClaudeCode,
    /// Gemini CLI, native ACP (`gemini --acp`, `--experimental-acp` before 0.33.0). Since 2026-06-18 Google serves it
    /// only with an API key; subscriptions run on [`Self::Antigravity`].
    Gemini,
    /// Google's Antigravity CLI (`agy`): chats over its ACP server (`agy acp`), workers in its
    /// terminal UI with hooks like Claude Code and Codex. The path of Google AI subscriptions.
    Antigravity,
    /// Codex, its chats over `codex app-server`, its workers in its terminal UI.
    Codex,
    /// OpenCode (#1821): chats over ACP (`opencode acp`), workers over an interactive ACP terminal.
    #[serde(rename = "opencode")]
    OpenCode,
    /// Pi (#1821): chats over its RPC mode (`pi --mode rpc`), workers in the Pi terminal UI.
    Pi,
    /// Any ACP agent the user configures by its command line (#1821): chats over ACP, workers
    /// through `gitoodo acp-run`, which drives it as an ACP client.
    Acp,
}

/// How the app talks to an agent CLI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transport {
    /// Headless JSON lines on stdin/stdout (Claude Code).
    StreamJson,
    /// Agent Client Protocol, JSON-RPC 2.0 over stdio (#424, see [`acp`]; Gemini CLI).
    Acp,
    /// Codex's own app-server protocol, JSON-RPC over stdio (see [`codex_app`]).
    AppServer,
    /// Pi's RPC mode, JSON lines over stdio (see [`pi_rpc`]).
    PiRpc,
}

impl AgentKind {
    /// Every supported coding agent, in the order the settings list them side by side.
    pub const ALL: [Self; 7] = [
        Self::ClaudeCode,
        Self::Codex,
        Self::Antigravity,
        Self::Gemini,
        Self::OpenCode,
        Self::Pi,
        Self::Acp,
    ];

    /// Program name looked up on `PATH`. The ACP agent has none of its own: its program is the
    /// one the user sets ([`crate::orchestration::config::AgentPrograms`]).
    #[must_use]
    pub const fn program(self) -> &'static str {
        match self {
            Self::ClaudeCode => "claude",
            Self::Gemini => "gemini",
            Self::Antigravity => "agy",
            Self::Codex => "codex",
            Self::OpenCode => "opencode",
            Self::Pi => "pi",
            Self::Acp => "",
        }
    }

    #[must_use]
    pub const fn transport(self) -> Transport {
        match self {
            Self::ClaudeCode => Transport::StreamJson,
            Self::Gemini | Self::Antigravity | Self::OpenCode | Self::Acp => Transport::Acp,
            Self::Codex => Transport::AppServer,
            Self::Pi => Transport::PiRpc,
        }
    }

    /// The stable id of settings, logs and the app (`claude_code`, `opencode`, …).
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::ClaudeCode => "claude_code",
            Self::Gemini => "gemini",
            Self::Antigravity => "antigravity",
            Self::Codex => "codex",
            Self::OpenCode => "opencode",
            Self::Pi => "pi",
            Self::Acp => "acp",
        }
    }

    /// Whether the worker process exits by itself when the task is done.
    #[must_use]
    pub const fn headless_worker(self) -> bool {
        !matches!(self, Self::ClaudeCode | Self::Codex | Self::Antigravity)
    }

    /// Whether Gitoodo reads usage limits, quota and hook events of this agent. The agents of
    /// #1821 report none: Gitoodo sees their process end and `gitoodo worker …` commands only.
    #[must_use]
    pub const fn reports_usage(self) -> bool {
        matches!(
            self,
            Self::ClaudeCode | Self::Codex | Self::Gemini | Self::Antigravity
        )
    }

    /// All supported chat transports can call the scoped Gitoodo MCP server.
    #[must_use]
    pub const fn takes_mcp(self) -> bool {
        true
    }

    /// Whether a satellite can run its workers: the ACP agent's command line belongs to this
    /// computer only.
    #[must_use]
    pub const fn runs_on_satellites(self) -> bool {
        !matches!(self, Self::Acp)
    }
}
