//! Applies a repair option of a repository finding after the user confirmed it (#477). The core
//! re-reads the forge and refuses (`stale`) when the repository changed since the finding was shown.

use crate::accounts::{Accounts, map_forge};
use crate::answer::adapter_of;
use crate::commands::AppState;
use crate::error::CmdError;
use crate::labels::orchestration;
use crate::orchestrator::error;
use crate::sync::SyncHub;
use gitoodo_core::orchestration::findings::{self, ApplyError, Kind};
use tauri::State;

/// Applies `option` of the finding `kind` (with the `fingerprint` the user saw) in `repo`, then
/// refreshes the account. Returns the number of milestones closed. `leave` changes nothing.
#[tauri::command]
#[expect(
    clippy::too_many_arguments,
    reason = "flat arguments are the webview calling convention"
)]
pub async fn apply_finding(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    hub: State<'_, SyncHub>,
    account: String,
    repo: String,
    kind: Kind,
    fingerprint: String,
    option: String,
) -> Result<usize, CmdError> {
    let adapter = adapter_of(&accounts, &state, &account)?;
    let found = adapter
        .list_repos()
        .await
        .map_err(map_forge)?
        .into_iter()
        .find(|r| r.full_name == repo)
        .ok_or(CmdError::NotFound)?;
    let prefix = orchestration(&state)?
        .version_config(&account, &repo)
        .tag_prefix;
    let changed = findings::apply(
        adapter.as_ref(),
        &found,
        kind,
        &fingerprint,
        &option,
        &prefix,
    )
    .await
    .map_err(|e| match e {
        ApplyError::Stale => error("stale", e.to_string()),
        ApplyError::UnknownOption => error("unknown_option", e.to_string()),
        ApplyError::Forge(inner) => map_forge(inner),
    })?;
    hub.changed(&account).await;
    Ok(changed)
}
