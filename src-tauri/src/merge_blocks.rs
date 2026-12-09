//! Merges a repository setting refuses (#942): the cards in "Asked of me" and their one action,
//! "Allow the merge account". The dispatcher writes the entries (`gitoodo_core::merge_block`);
//! the fix runs with the person's own account, which needs admin rights on the repository.

use crate::accounts::{Accounts, map_forge};
use crate::answer::adapter_of;
use crate::commands::AppState;
use crate::error::CmdError;
use gitoodo_core::forge::ForgeError;
use gitoodo_core::forge::settings::SettingFix;
use gitoodo_core::merge_block::{self, BlockCause, Entry};
use std::path::PathBuf;
use tauri::State;

fn state_dir() -> Result<PathBuf, CmdError> {
    gitoodo_core::paths::state_dir().map_err(|err| CmdError::Store(err.to_string()))
}

/// Every merge that waits for a repository setting, oldest first.
#[tauri::command]
pub fn merge_blocks() -> Result<Vec<Entry>, CmdError> {
    Ok(merge_block::load(&state_dir()?))
}

/// "Try again" on a card (#1880): the dispatcher tries the merge of the pull request at its next
/// round, whatever its back-off says. The card stays until that attempt settles it.
#[tauri::command]
pub fn merge_block_retry(account: String, repo: String, pull: u64) -> Result<Vec<Entry>, CmdError> {
    let dir = state_dir()?;
    if !merge_block::request_retry(&dir, &account, &repo, pull) {
        return Err(CmdError::NotFound);
    }
    Ok(merge_block::load(&dir))
}

/// The card of a merge held for promises (#3003) and the head it is about.
fn promise_card(
    dir: &std::path::Path,
    (account, repo, pull): (&str, &str, u64),
) -> Result<(Entry, String), CmdError> {
    let entry = merge_block::find(dir, account, repo, pull).ok_or(CmdError::NotFound)?;
    if entry.block.cause != BlockCause::Promise || entry.block.head.is_empty() {
        return Err(CmdError::NotFound);
    }
    let head = entry.block.head.clone();
    Ok((entry, head))
}

/// "Run the check" on a card of a merge held for promises (#3003): the dispatcher sends a worker
/// back for the head the card is about at its next round.
#[tauri::command]
pub fn merge_block_promise_rerun(
    account: String,
    repo: String,
    pull: u64,
) -> Result<Vec<Entry>, CmdError> {
    let dir = state_dir()?;
    let (_, head) = promise_card(&dir, (&account, &repo, pull))?;
    let key = gitoodo_core::promises::store::key(&account, &repo);
    if !gitoodo_core::promises::store::ask_rerun(&dir, &key, pull, &head) {
        return Err(CmdError::Store("the request could not be kept".into()));
    }
    merge_block::request_retry(&dir, &account, &repo, pull);
    Ok(merge_block::load(&dir))
}

/// "Merge anyway" on a card of a merge held for promises (#3003): the pull request merges on the
/// head the card is about; a new commit is checked afresh. The forge's own rules stay in force.
#[tauri::command]
pub fn merge_block_promise_waive(
    account: String,
    repo: String,
    pull: u64,
) -> Result<Vec<Entry>, CmdError> {
    let dir = state_dir()?;
    let (_, head) = promise_card(&dir, (&account, &repo, pull))?;
    let key = gitoodo_core::promises::store::key(&account, &repo);
    if !gitoodo_core::promises::store::waive(&dir, &key, pull, &head) {
        return Err(CmdError::Store("the decision could not be kept".into()));
    }
    merge_block::request_retry(&dir, &account, &repo, pull);
    Ok(merge_block::load(&dir))
}

/// Adds the merge account of one refused pull request to the merge allowlist of its rule, then
/// lets the dispatcher read the rule again at once. A 403 means the person's account has no
/// admin rights; the card then offers the link to the setting.
#[tauri::command]
pub async fn merge_block_fix(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    account: String,
    repo: String,
    pull: u64,
) -> Result<Vec<Entry>, CmdError> {
    let dir = state_dir()?;
    let entry = merge_block::find(&dir, &account, &repo, pull).ok_or(CmdError::NotFound)?;
    let block = &entry.block;
    if block.cause != BlockCause::MergeAllowlist || !block.fixable || block.login.is_empty() {
        return Err(CmdError::ForgeFailure(
            "this cause is fixed in the forge settings".into(),
        ));
    }
    let adapter = adapter_of(&accounts, &state, &account)?;
    let found = adapter
        .list_repos()
        .await
        .map_err(map_forge)?
        .into_iter()
        .find(|r| r.full_name == repo)
        .ok_or_else(|| map_forge(ForgeError::NotFound))?;
    let fix = SettingFix::AllowMerge {
        branch: block.branch.clone(),
        login: block.login.clone(),
    };
    adapter
        .apply_setting(&found, &fix)
        .await
        .map_err(map_forge)?;
    merge_block::mark_fixed(&dir, &account, &repo, pull);
    Ok(merge_block::load(&dir))
}
