//! Ownership marker (#771): a small JSON file `gitoodo-owner` in the git folder of each worktree
//! Gitoodo creates (`<checkout>/.git/worktrees/<name>/gitoodo-owner`). It lives outside the
//! working tree, so no `git status` shows it, and `git worktree remove` deletes it with the
//! worktree. A worktree without it is Gitoodo's only when it sits below the worktree root on a
//! `<prefix>/<n>-…` branch (worktrees from before the marker).

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const FILE_NAME: &str = "gitoodo-owner";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Marker {
    /// Issue key `<account>/<owner/repo>#<n>`.
    pub issue: String,
    pub branch: String,
    /// Unix seconds the worktree was created.
    pub created_at: i64,
    /// `local` or the satellite's name.
    #[serde(default)]
    pub host: String,
}

/// The git folder of the worktree at `worktree`, read from its `.git` file (`gitdir: …`, also a
/// relative one). `None` for a main checkout (`.git` is a folder) or a broken worktree.
#[must_use]
pub fn git_dir(worktree: &Path) -> Option<PathBuf> {
    let text = std::fs::read_to_string(worktree.join(".git")).ok()?;
    let target = text.lines().next()?.strip_prefix("gitdir:")?.trim();
    if target.is_empty() {
        return None;
    }
    let path = Path::new(target);
    Some(if path.is_absolute() {
        path.to_path_buf()
    } else {
        worktree.join(path)
    })
}

/// The checkout a worktree git folder belongs to: `<checkout>/.git/worktrees/<name>` →
/// `<checkout>` (through `commondir` when present).
#[must_use]
pub fn checkout_of(git_dir: &Path) -> Option<PathBuf> {
    let common = match std::fs::read_to_string(git_dir.join("commondir")) {
        Ok(text) => {
            let rel = Path::new(text.trim());
            if rel.is_absolute() {
                rel.to_path_buf()
            } else {
                git_dir.join(rel)
            }
        }
        Err(_) => git_dir.parent()?.parent()?.to_path_buf(),
    };
    let common = std::fs::canonicalize(&common).unwrap_or(common);
    // A normal checkout keeps its git folder as `<checkout>/.git`; a bare clone is its own root.
    if common.file_name().is_some_and(|n| n == ".git") {
        common.parent().map(Path::to_path_buf)
    } else {
        Some(common)
    }
}

/// Writes the marker into the git folder of the worktree at `worktree`.
///
/// # Errors
/// The worktree has no git folder of its own or the file cannot be written.
pub fn write(worktree: &Path, marker: &Marker) -> std::io::Result<()> {
    let dir = git_dir(worktree).ok_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::NotFound, "not a linked worktree")
    })?;
    let bytes = serde_json::to_vec_pretty(marker).map_err(std::io::Error::other)?;
    std::fs::write(dir.join(FILE_NAME), bytes)
}

/// The marker in the worktree git folder `git_dir`, if any.
#[must_use]
pub fn read(git_dir: &Path) -> Option<Marker> {
    let bytes = std::fs::read(git_dir.join(FILE_NAME)).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// The marker of the worktree at `worktree`, if any.
#[must_use]
pub fn read_at(worktree: &Path) -> Option<Marker> {
    read(&git_dir(worktree)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn git_dir_reads_absolute_and_relative_links() {
        let tmp = tempfile::tempdir().unwrap();
        let wt = tmp.path().join("wt");
        std::fs::create_dir_all(&wt).unwrap();
        // Git for Windows writes an absolute link with its drive (`C:/…`); `/x` alone is
        // relative to the drive there.
        let abs = if cfg!(windows) {
            "C:/x/.git/worktrees/7"
        } else {
            "/x/.git/worktrees/7"
        };
        std::fs::write(wt.join(".git"), format!("gitdir: {abs}\n")).unwrap();
        assert_eq!(git_dir(&wt), Some(PathBuf::from(abs)));
        std::fs::write(wt.join(".git"), "gitdir: ../c/.git/worktrees/7\n").unwrap();
        assert_eq!(git_dir(&wt), Some(wt.join("../c/.git/worktrees/7")));
        std::fs::remove_file(wt.join(".git")).unwrap();
        std::fs::create_dir(wt.join(".git")).unwrap();
        assert_eq!(git_dir(&wt), None);
    }

    #[test]
    fn checkout_of_follows_commondir() {
        let tmp = tempfile::tempdir().unwrap();
        let checkout = tmp.path().join("repo");
        let admin = checkout.join(".git/worktrees/7");
        std::fs::create_dir_all(&admin).unwrap();
        std::fs::write(admin.join("commondir"), "../..\n").unwrap();
        assert_eq!(
            checkout_of(&admin),
            Some(std::fs::canonicalize(&checkout).unwrap())
        );
    }
}
