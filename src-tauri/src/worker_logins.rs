//! Worker machines use this computer's agent sign-ins (#1259): the switch per machine and agent
//! lives in `orchestration.json`; the dispatcher hands the sign-ins on by itself (Claude Code's
//! live login, no setup here). No token ever reaches the frontend.

use crate::commands::AppState;
use crate::error::CmdError;
use crate::hosts::error;
use gitoodo_core::agent::AgentKind;
use gitoodo_core::secrets::SecretStore;
use std::sync::Arc;
use tauri::State;

/// Removes the Claude Code tokens for worker machines the settings set up earlier, once
/// per start and off the main thread (the keychain may be slow); nothing to do afterwards.
pub fn forget_setup_tokens(secrets: Arc<dyn SecretStore>) {
    std::thread::spawn(move || {
        let removed = gitoodo_core::agent::login_transfer::forget_setup_tokens(secrets.as_ref());
        if removed > 0 {
            tracing::info!(
                event = "worker_login_setup_tokens_removed",
                removed,
                "former Claude Code tokens for worker machines removed; the live sign-in is used"
            );
        }
    });
}

/// Whether worker machine `name` may use this computer's sign-in of `agent` (`claude`, `codex`,
/// `gemini`).
/// Off: the machine drops it with the next round and uses its own. Returns the stored state.
#[tauri::command]
pub fn host_login_transfer_set(
    state: State<'_, AppState>,
    name: String,
    agent: String,
    on: bool,
) -> Result<bool, CmdError> {
    let kind = gitoodo_core::remote_machine::Agent::parse(&agent)
        .map(gitoodo_core::remote_machine::Agent::kind)
        .ok_or_else(|| error("invalid_agent", format!("unknown coding agent {agent}")))?;
    let on = crate::hosts::set_login_transfer(&state, &name, kind, on)?;
    nudge();
    Ok(on)
}

/// Sends this computer's sign-ins to the worker machines that need one now: the dispatcher reads
/// them again in a usage round started at once.
#[tauri::command]
pub async fn host_login_transfer_now() -> crate::dispatcher::Status {
    nudge_now().await
}

fn nudge() {
    tauri::async_runtime::spawn(async {
        nudge_now().await;
    });
}

async fn nudge_now() -> crate::dispatcher::Status {
    // "Resume now" for Claude Code starts a usage round at once; that round reads the sign-ins
    // again and the next poll of each machine carries them.
    crate::dispatcher::dispatcher_recheck(AgentKind::ClaudeCode).await
}
