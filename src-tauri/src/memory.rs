//! The memory page in the settings (#2075): list, add, edit, pin, the selection's Remember,
//! Remove (archive, with undo) and Change scope, deleting archived entries, history with undo, and "optimise with AI" with its proposals. Everything is decided in
//! `gitoodo_core::memory::page`; this only finds the folders and the configured repositories.

use gitoodo_core::memory::Scope;
use gitoodo_core::memory::page::{Home, Reply, Request, handle_at};
use gitoodo_core::orchestration::config::Config;
use tauri::State;

use crate::commands::AppState;
use crate::error::CmdError;

/// Applies `request` and returns the memory afterwards, or the core's refusal. The home folder
/// is for the pointer check and the one-time scan of the instruction files (`internal-notes`).
#[tauri::command]
pub fn memory(state: State<'_, AppState>, request: Request) -> Result<Reply, CmdError> {
    let state_dir = gitoodo_core::paths::state_dir().map_err(|e| CmdError::Store(e.to_string()))?;
    let home = gitoodo_core::agent::detect::home_dir();
    let env = |key: &str| std::env::var(key).ok().filter(|v| !v.is_empty());
    Ok(handle_at(
        state.dir(),
        &state_dir,
        &configured_repos(&state),
        home.as_deref().map(|dir| Home { dir, env: &env }),
        request,
    ))
}

/// The configured repositories as scopes. A broken orchestration config only takes the
/// repository suggestions away.
fn configured_repos(state: &AppState) -> Vec<Scope> {
    Config::load(state.dir())
        .map(|config| {
            config
                .repos
                .iter()
                .filter_map(|r| Scope::repo(&r.account_id, &r.full_name).ok())
                .collect()
        })
        .unwrap_or_default()
}

/// The accounts as far as the cards' issue links need them.
fn inbox_accounts(state: &AppState) -> Vec<gitoodo_core::memory::inbox::AccountLink> {
    state
        .snapshot()
        .accounts
        .iter()
        .map(|a| gitoodo_core::memory::inbox::AccountLink {
            id: a.id.clone(),
            kind: a.kind,
            base_url: a.base_url.clone(),
        })
        .collect()
}

/// `request` against the cards with the configured accounts' links: the window's command and
/// the phone's `remember` and `sync` (#2236).
pub(crate) fn inbox_reply(
    state: &AppState,
    request: &gitoodo_core::memory::inbox::Request,
) -> gitoodo_core::memory::inbox::Reply {
    gitoodo_core::memory::inbox::handle(
        state.dir(),
        &inbox_accounts(state),
        &configured_repos(state),
        request,
    )
}

/// The "Remember?" cards under "Asked of me" (#2236): lists them or carries out a person's
/// decision on one proposed entry or the ticked ones, then lists them again. Decided in
/// `gitoodo_core::memory::inbox`.
#[tauri::command]
pub fn memory_inbox(
    state: State<'_, AppState>,
    request: gitoodo_core::memory::inbox::Request,
) -> gitoodo_core::memory::inbox::Reply {
    inbox_reply(&state, &request)
}
