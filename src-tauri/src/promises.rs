//! The repository's promises in its settings (#2349, `docs/orchestrator/promises.md`): what
//! `.gitoodo/promises.md` on the repository's target branch keeps (the file the workers and
//! the merge step read), the commit each promise was last
//! green on, and which are stale because their paths changed since. Read only: the file changes through a
//! pull request like any other.

use crate::accounts::{Accounts, map_forge};
use crate::answer::adapter_of;
use crate::commands::AppState;
use crate::error::CmdError;
use crate::labels::find_repo;
use gitoodo_core::promises::{self, View};
use tauri::State;

/// The promises of `repo` with how each stands on its base branch.
#[tauri::command]
pub async fn repo_promises(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    account: String,
    repo: String,
) -> Result<View, CmdError> {
    let state_dir =
        gitoodo_core::paths::state_dir().map_err(|err| CmdError::Store(err.to_string()))?;
    let adapter = adapter_of(&accounts, &state, &account)?;
    let found = find_repo(adapter.as_ref(), &repo).await?;
    let config = gitoodo_core::orchestration::config::Config::load(state.dir()).unwrap_or_default();
    let base = gitoodo_core::repo_branches::configured_integration(&config, &account, &repo);
    promises::view(
        adapter.as_ref(),
        &found,
        (&state_dir, &promises::store::key(&account, &repo)),
        base.unwrap_or_default(),
    )
    .await
    .map_err(map_forge)
}
