//! Token rights commands (#567): what each mode needs per forge, and what a stored account's
//! token really holds on one repo. The data and the check live in `gitoodo_core::forge::rights`;
//! the token stays in the core and never reaches the frontend.

use crate::accounts::{Accounts, map_forge};
use crate::answer::adapter_of;
use crate::commands::AppState;
use crate::error::CmdError;
use gitoodo_core::forge::rights::{self, Mode, RightNeed, RightsCheck};
use gitoodo_core::model::ForgeKind;
use tauri::State;

/// The rights `mode` needs on `forge`, for the token wizard (no account or token involved).
#[tauri::command]
#[must_use]
pub fn token_rights_required(forge: ForgeKind, mode: Mode) -> Vec<RightNeed> {
    rights::required(forge, mode)
}

/// The required rights of `mode` that the stored token of `account` lacks on `repo` (full name).
#[tauri::command]
pub async fn repo_rights_check(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    account: String,
    repo: String,
    mode: Mode,
) -> Result<RightsCheck, CmdError> {
    let kind = state
        .snapshot()
        .accounts
        .into_iter()
        .find(|a| a.id == account)
        .map(|a| a.kind)
        .ok_or(CmdError::UnknownAccount)?;
    let adapter = adapter_of(&accounts, &state, &account)?;
    rights::check(adapter.as_ref(), kind, &repo, mode)
        .await
        .map_err(map_forge)
}
