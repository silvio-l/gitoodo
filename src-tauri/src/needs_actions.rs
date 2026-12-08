//! The ways out of what only a person can end, from "Asked of me": a stalled issue goes back into
//! the queue or is put back, an issue that waits for a machine Gitoodo does not have may run on
//! another one. The app writes the label change with the account's own token, like the label
//! dialog, and asks the classifier to poll, so the item leaves the list and the counts at once.

use crate::accounts::Accounts;
use crate::answer::adapter_of;
use crate::commands::AppState;
use crate::error::CmdError;
use crate::labels::orchestration;
use crate::sync::SyncHub;
use gitoodo_core::labels::LabelChange;
use gitoodo_core::orchestration::needs::{self, Action};
use tauri::State;

/// Applies `action` to `repo#number` (read fresh first) and asks for a poll. `None` when there was
/// nothing left to change.
#[tauri::command]
pub async fn resolve_need(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    hub: State<'_, SyncHub>,
    account: String,
    repo: String,
    number: u64,
    action: Action,
) -> Result<Option<LabelChange>, CmdError> {
    let profile = orchestration(&state)?.profile;
    let adapter = adapter_of(&accounts, &state, &account)?;
    let change = needs::apply(adapter.as_ref(), &profile, &repo, number, &action).await?;
    hub.changed(&account).await;
    Ok(change)
}
