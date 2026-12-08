//! Orchestrator chat backend (spec 12, #309): the user's Claude Code in stream-json mode with
//! `gitoodo mcp` as the only tool source. Documented in `docs/orchestrator/chat.md`.

pub mod events;
pub mod launch;
pub mod proposal;
pub mod scope;
pub mod session;

pub use events::{ChatEvent, Usage, parse_line, user_content_line, user_message_line};
pub use launch::{ChatLaunch, plan as plan_launch, start as start_launch};
pub use proposal::{
    Change, PROPOSE_TOOL, Preview, Proposal, ProposalBook, ProposalError, ProposalState, Refusal,
    SharedBook, Side, answer_body, apply_answer, confirm, confirm_with, error_text,
    is_propose_tool, lock as lock_book, preview, safe_text,
};
pub use scope::ChatScope;
pub use session::{
    CHAT_TOOLS, ChatConfig, ChatSession, allowed_tools, build_command, claude_args, mcp_config,
};
