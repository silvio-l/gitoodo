//! Picker candidates (#728): people, owners, labels, milestones, branches and teams the
//! identifier fields offer instead of free text. The forge work and the cache live in
//! `gitoodo_core::forge::candidates`; the token stays in the system store.

use crate::accounts::{Accounts, map_forge};
use crate::answer::adapter_of;
use crate::commands::AppState;
use crate::error::CmdError;
use gitoodo_core::forge::candidates::{self, CandidateCache, Candidates, Catalog};
use tauri::State;

/// Candidates of `catalog` for `account` and `repo` (`owner/name`, absent for account-wide
/// lists). A `query` of two or more characters searches the forge's users (people only).
#[tauri::command]
pub async fn forge_candidates(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    cache: State<'_, CandidateCache>,
    account: String,
    repo: Option<String>,
    catalog: Catalog,
    query: Option<String>,
) -> Result<Candidates, CmdError> {
    let adapter = adapter_of(&accounts, &state, &account)?;
    candidates::load(
        adapter.as_ref(),
        &cache,
        &account,
        repo.as_deref(),
        catalog,
        query.as_deref().unwrap_or_default(),
    )
    .await
    .map_err(map_forge)
}
