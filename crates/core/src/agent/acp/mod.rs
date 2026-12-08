//! ACP transport (#424): drives any Agent Client Protocol agent (JSON-RPC 2.0 over stdio, see
//! agentclientprotocol.com) behind the same [`super::AgentChannel`] as Claude Code and maps its
//! messages onto the existing [`crate::orchestrator_chat::ChatEvent`]s.
//!
//! Known agent: Gemini CLI (`gemini --acp`, `--experimental-acp` before 0.33.0); Codex runs its own app server instead
//! ([`super::codex_app`]). The detection here covers all three chat agents. They run under the
//! user's own CLI login; no API key is stored, passed or set (the child gets the
//! allowlisted environment of [`super::env`]). The client offers no file-system or terminal
//! capability and allows only the tools of the MCP servers it handed over (the orchestrator
//! chat's `gitoodo mcp`, #425); every other permission request is denied.

pub mod detect;
pub mod map;
pub mod profile;
pub mod session;

pub use detect::{
    AgentReadiness, AgentRow, CHAT_AGENTS, GEMINI_SUBSCRIPTION_ENDED, LoginHint, RowNotice,
    RowState, agent_row, agent_row_for, agent_rows_in, chat_readiness_at, detect_agent_rows,
    detect_readiness, detect_readiness_fast, detect_worker_rows, readiness_at, readiness_for,
    readiness_in, worker_rows_in,
};
pub use profile::{Binary, acp_args, credential_file, worker_binary};
pub use session::AcpSession;
