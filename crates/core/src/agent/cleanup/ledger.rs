//! The worktrees Gitoodo recorded as its own (#971), `agent-worktrees.json` in the state folder:
//! every worktree that carried Gitoodo's ownership marker when a worker started in it or a
//! clean-up pass saw it. It outlives the worktree, so the agent data of a removed worktree can
//! still be told apart from the user's (Gemini CLI records no branch). An entry is dropped once
//! its worktree is gone and its agent data went.

use std::path::{Path, PathBuf};

pub const FILE_NAME: &str = "agent-worktrees.json";

/// The recorded worktrees; a missing or broken file is none.
#[must_use]
pub fn load(state_dir: &Path) -> Vec<PathBuf> {
    std::fs::read(state_dir.join(FILE_NAME))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

/// Replaces the list.
///
/// # Errors
/// The file cannot be written.
pub fn save(state_dir: &Path, paths: &[PathBuf]) -> std::io::Result<()> {
    crate::hygiene::status::write(&state_dir.join(FILE_NAME), &paths)
}

/// Adds `worktree` (a worker starts in it).
///
/// # Errors
/// The file cannot be written.
pub fn record(state_dir: &Path, worktree: &Path) -> std::io::Result<()> {
    let mut paths = load(state_dir);
    if paths.iter().any(|p| p == worktree) {
        return Ok(());
    }
    paths.push(worktree.to_path_buf());
    save(state_dir, &paths)
}
