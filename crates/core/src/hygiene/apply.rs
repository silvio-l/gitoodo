//! The only code of the hygiene that removes anything (#771). Every function checks first that
//! it acts on Gitoodo's own worktree or branch: a worktree below the worktree root, a branch
//! `<prefix>/<n>-…`. In a user checkout nothing else runs than `git worktree remove` of such a
//! worktree, `git worktree prune` and `git branch -D` of such a branch.

use super::scan::{below, canon};
use super::{git, is_issue_branch, marker};
use crate::autoclean::guard::{KEEP_MARKER, kept};
use std::path::{Path, PathBuf};

/// What may be removed: worktrees below `root`, branches under `prefix/`.
#[derive(Debug, Clone, Copy)]
pub struct Guard<'a> {
    pub root: &'a Path,
    pub prefix: &'a str,
}

impl Guard<'_> {
    fn worktree(&self, path: &Path) -> Result<(), String> {
        if below(path, self.root) {
            Ok(())
        } else {
            Err(format!(
                "{} is not below the worktree root; left alone",
                path.display()
            ))
        }
    }

    fn branch(&self, branch: &str) -> Result<(), String> {
        if is_issue_branch(branch, self.prefix) {
            Ok(())
        } else {
            Err(format!("{branch} is not a Gitoodo branch; left alone"))
        }
    }
}

/// Removes Gitoodo's worktree at `path` from `checkout` (also with local changes: the plan or the
/// user decided) and prunes stale entries. A folder that is already gone is fine.
///
/// # Errors
/// `path` is not Gitoodo's, or git fails.
pub fn remove_worktree(checkout: &Path, path: &Path, guard: &Guard<'_>) -> Result<(), String> {
    guard.worktree(path)?;
    if path.exists() {
        let marked = marker::read_at(path).is_some();
        let on_issue_branch = git(path, &["symbolic-ref", "--quiet", "--short", "HEAD"])
            .is_ok_and(|b| is_issue_branch(b.trim(), guard.prefix));
        if !marked && !on_issue_branch {
            return Err(format!(
                "{} carries neither the Gitoodo marker nor a Gitoodo branch; left alone",
                path.display()
            ));
        }
        // A program a worker left running there holds its files open on Windows: the removal
        // would stop halfway and leave a folder without its git link (#1901).
        super::release::processes_in(path);
        // Its checkout files go first, also when git leaves the folder behind.
        crate::checkout_files::remove(path);
        git(
            checkout,
            &["worktree", "remove", "--force", &path.to_string_lossy()],
        )?;
    }
    prune(checkout)
}

/// Removes the build output of Gitoodo's worktree at `path` ([`build_output`]). The caller makes
/// sure no worker runs there. Returns the folders and bytes removed.
///
/// # Errors
/// `path` is not Gitoodo's worktree, git fails, or a folder cannot be removed.
pub fn remove_build_output(path: &Path, guard: &Guard<'_>) -> Result<(u32, u64), String> {
    remove_build_output_with(path, guard, |_| {})
}

/// [`remove_build_output`], telling `removed` the size of each folder once it is gone, so a
/// caller can show the progress of a long removal.
///
/// # Errors
/// As [`remove_build_output`]; folders removed before the error stay removed and were told.
pub fn remove_build_output_with(
    path: &Path,
    guard: &Guard<'_>,
    removed: impl FnMut(u64),
) -> Result<(u32, u64), String> {
    remove_build_output_while(path, guard, || true, removed)
}

/// [`remove_build_output_with`] that asks `still` before each folder and stops once it says no:
/// the build output of a running worker whose agent sits idle goes only while it stays idle.
///
/// # Errors
/// As [`remove_build_output`].
pub fn remove_build_output_while(
    path: &Path,
    guard: &Guard<'_>,
    still: impl Fn() -> bool,
    mut removed: impl FnMut(u64),
) -> Result<(u32, u64), String> {
    let (mut folders, mut bytes) = (0_u32, 0_u64);
    for folder in build_output(path, guard)? {
        if !still() {
            break;
        }
        let size = crate::agent::cleanup::size_of(&folder);
        std::fs::remove_dir_all(&folder)
            .map_err(|e| format!("cannot remove {}: {e}", folder.display()))?;
        folders += 1;
        bytes += size;
        removed(size);
    }
    Ok((folders, bytes))
}

/// What [`remove_build_output`] would remove at `path`: folders and bytes (#970). Removes nothing.
///
/// # Errors
/// As [`build_output`].
pub fn measure_build_output(path: &Path, guard: &Guard<'_>) -> Result<(u32, u64), String> {
    let folders = measure_build_folders(path, guard)?;
    let bytes = folders.iter().map(|(_, b)| b).sum();
    Ok((u32::try_from(folders.len()).unwrap_or(u32::MAX), bytes))
}

/// Each folder [`remove_build_output`] would remove at `path`, relative to it, with its size,
/// largest first. Removes nothing.
///
/// # Errors
/// As [`build_output`].
pub fn measure_build_folders(path: &Path, guard: &Guard<'_>) -> Result<Vec<(String, u64)>, String> {
    let mut sized: Vec<(String, u64)> = build_output(path, guard)?
        .iter()
        .map(|f| {
            let rel = f.strip_prefix(path).unwrap_or(f);
            (
                rel.to_string_lossy().into_owned(),
                crate::agent::cleanup::size_of(f),
            )
        })
        .collect();
    sized.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    Ok(sized)
}

/// The build output of Gitoodo's worktree at `path` (#971): only folders git ignores as a whole
/// (`target/`, `node_modules/`, …), never a tracked, untracked or single ignored file, never
/// through a link, never what a keep marker holds ([`without_kept`]).
///
/// # Errors
/// `path` is not Gitoodo's worktree, or git fails.
pub fn build_output(path: &Path, guard: &Guard<'_>) -> Result<Vec<PathBuf>, String> {
    guard.worktree(path)?;
    let marked = marker::read_at(path).is_some();
    let on_issue_branch = git(path, &["symbolic-ref", "--quiet", "--short", "HEAD"])
        .is_ok_and(|b| is_issue_branch(b.trim(), guard.prefix));
    if !marked && !on_issue_branch {
        return Err(format!(
            "{} carries neither the Gitoodo marker nor a Gitoodo branch; left alone",
            path.display()
        ));
    }
    Ok(without_kept(path, ignored_folders(path)?))
}

/// What of `folders` below `tree` may go: a folder holding a keep marker
/// ([`KEEP_MARKER`]) stays with everything below it (#2965: a release's state and packages in
/// `target/`). Of a folder with a marked one further down, only the folders beside the way to it
/// go; a marker in `tree` itself keeps all.
pub(crate) fn without_kept(tree: &Path, folders: Vec<PathBuf>) -> Vec<PathBuf> {
    if tree.join(KEEP_MARKER).exists() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for folder in folders {
        if !kept(&folder, tree) {
            unmarked(&folder, &mut out);
        }
    }
    out
}

/// Adds `dir` to `out` when no keep marker lies in or below it, else its folders without one.
/// Returns whether a marker was found. Links are not followed.
fn unmarked(dir: &Path, out: &mut Vec<PathBuf>) -> bool {
    if dir.join(KEEP_MARKER).exists() {
        return true;
    }
    let mut free = Vec::new();
    let mut found = false;
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if entry.file_type().is_ok_and(|t| t.is_dir()) {
            found |= unmarked(&entry.path(), &mut free);
        }
    }
    if found {
        out.append(&mut free);
    } else {
        out.push(dir.to_path_buf());
    }
    found
}

/// The folders git ignores as a whole in the worktree at `path`, without a link on the way.
pub(crate) fn ignored_folders(path: &Path) -> Result<Vec<PathBuf>, String> {
    let listing = git(
        path,
        &[
            "status",
            "--porcelain",
            "-z",
            "--ignored=traditional",
            "--untracked-files=normal",
        ],
    )?;
    let mut folders = Vec::new();
    for item in listing.split('\0') {
        let Some(rel) = item.strip_prefix("!! ").and_then(|r| r.strip_suffix('/')) else {
            continue;
        };
        let rel = Path::new(rel);
        let plain = !rel.as_os_str().is_empty()
            && rel
                .components()
                .all(|c| matches!(c, std::path::Component::Normal(_)));
        if !plain {
            continue;
        }
        let folder = path.join(rel);
        // No link anywhere on the way: a linked folder is never entered or removed.
        let mut at = path.to_path_buf();
        let linked = rel.components().any(|c| {
            at.push(c);
            std::fs::symlink_metadata(&at).map_or(true, |m| m.file_type().is_symlink())
        });
        if linked || !std::fs::symlink_metadata(&folder).is_ok_and(|m| m.is_dir()) {
            continue;
        }
        folders.push(folder);
    }
    Ok(folders)
}

/// `git worktree prune`: drops entries whose folder is gone. Touches no branch, no file.
///
/// # Errors
/// git fails.
pub fn prune(checkout: &Path) -> Result<(), String> {
    git(checkout, &["worktree", "prune"]).map(drop)
}

/// Deletes Gitoodo's local branch from `checkout` (force: a squash or rebase merge leaves it
/// looking unmerged; the plan or the user decided). A branch that is gone already is fine.
///
/// # Errors
/// Not a Gitoodo branch, or git fails (for example while a worktree still has it checked out).
pub fn delete_branch(checkout: &Path, branch: &str, guard: &Guard<'_>) -> Result<(), String> {
    guard.branch(branch)?;
    let reference = format!("refs/heads/{branch}");
    if git(checkout, &["rev-parse", "--verify", "--quiet", &reference]).is_err() {
        return Ok(());
    }
    git(checkout, &["branch", "-D", branch]).map(drop)
}

/// Removes an orphan folder below the root: `<root>/<repo>/<n>` without a working git link.
///
/// # Errors
/// Not such a folder, or it cannot be removed.
pub fn remove_orphan(path: &Path, guard: &Guard<'_>) -> Result<(), String> {
    orphan_folder(path, guard)?;
    super::release::processes_in(path);
    std::fs::remove_dir_all(path).map_err(|e| format!("cannot remove {}: {e}", path.display()))
}

/// Removes the build output inside the orphan folder `path` ([`super::orphan::build_dirs`]) and
/// keeps everything else: an orphan with files saved nowhere waits for its backup or for the
/// person, and its build output (often gigabytes) must not hold the disk meanwhile (#1901).
/// A folder that cannot go now (in use) is left for the next pass. Returns the folders and
/// bytes removed.
///
/// # Errors
/// `path` is no orphan issue folder of Gitoodo's.
pub fn remove_orphan_build_output(path: &Path, guard: &Guard<'_>) -> Result<(u32, u64), String> {
    orphan_folder(path, guard)?;
    let (mut folders, mut bytes) = (0_u32, 0_u64);
    for folder in without_kept(path, super::orphan::build_dirs(path)) {
        let size = crate::agent::cleanup::size_of(&folder);
        if std::fs::remove_dir_all(&folder).is_ok() {
            folders += 1;
            bytes += size;
        }
    }
    Ok((folders, bytes))
}

/// Checks that `path` is an orphan issue folder of Gitoodo's: `<root>/<repo>/<n>` without a
/// working git link.
fn orphan_folder(path: &Path, guard: &Guard<'_>) -> Result<(), String> {
    guard.worktree(path)?;
    let depth = canon(path)
        .strip_prefix(canon(guard.root))
        .map(|rest| rest.components().count())
        .unwrap_or_default();
    let numeric = path
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
    if depth != 2 || !numeric {
        return Err(format!(
            "{} is not an issue folder; left alone",
            path.display()
        ));
    }
    if marker::git_dir(path).is_some_and(|d| d.join("HEAD").exists()) {
        return Err(format!(
            "{} is a working worktree, not an orphan",
            path.display()
        ));
    }
    Ok(())
}

/// The local branch an orphan folder's files are committed on for its backup
/// (`<root>/app/31` → `gitoodo/31-orphan`); `None` for a folder not named by an issue number.
#[must_use]
pub fn orphan_branch(path: &Path, prefix: &str) -> Option<String> {
    let (_, number) = super::orphan::repo_and_number(path)?;
    Some(format!("{prefix}/{number}-orphan"))
}

/// Commits what the orphan folder `path` holds on [`orphan_branch`] of `checkout` (the checkout
/// its broken git link names), on top of `base`, so a backup push keeps it. Returns the branch.
///
/// # Errors
/// Not an orphan issue folder of Gitoodo's, no such checkout, or git fails.
pub fn commit_orphan(
    path: &Path,
    checkout: &Path,
    base: &str,
    guard: &Guard<'_>,
) -> Result<String, String> {
    guard.worktree(path)?;
    let branch = orphan_branch(path, guard.prefix)
        .ok_or_else(|| format!("{} is not an issue folder; left alone", path.display()))?;
    guard.branch(&branch)?;
    if canon(checkout) == canon(path) || !checkout.join(".git").exists() {
        return Err(format!(
            "{} belongs to no checkout that is still there",
            path.display()
        ));
    }
    super::orphan::snapshot(path, checkout, base, &branch)?;
    Ok(branch)
}

/// The backup branch for `branch` at `stamp` (`gitoodo/7-x` → `gitoodo-backup/7-x-<stamp>`).
/// Outside `<prefix>/`, so the remote sweep never deletes it.
#[must_use]
pub fn backup_name(branch: &str, prefix: &str, stamp: &str) -> String {
    let rest = branch
        .strip_prefix(prefix)
        .and_then(|r| r.strip_prefix('/'))
        .unwrap_or(branch);
    format!("{prefix}-backup/{rest}-{stamp}")
}

/// Commits uncommitted files of Gitoodo's worktree at `path` (with a Gitoodo author, without
/// hooks), so a backup push keeps them. Clean worktrees stay as they are.
///
/// # Errors
/// Not Gitoodo's worktree, or git fails.
pub fn commit_unsaved(path: &Path, guard: &Guard<'_>) -> Result<bool, String> {
    guard.worktree(path)?;
    let status = git(path, &["status", "--porcelain", "--untracked-files=normal"])?;
    if status.trim().is_empty() {
        return Ok(false);
    }
    git(path, &["add", "-A"])?;
    git(
        path,
        &[
            "-c",
            "user.name=Gitoodo",
            "-c",
            "user.email=gitoodo@localhost",
            "commit",
            "--quiet",
            "--no-verify",
            "-m",
            "gitoodo: unsaved work kept as a backup",
        ],
    )?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guard_refuses_foreign_paths_and_branches() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("wt");
        std::fs::create_dir_all(root.join("app/7")).unwrap();
        let guard = Guard {
            root: &root,
            prefix: "gitoodo",
        };
        assert!(guard.worktree(&root.join("app/7")).is_ok());
        assert!(guard.worktree(&root).is_err());
        assert!(guard.worktree(tmp.path()).is_err());
        assert!(guard.branch("gitoodo/7-x").is_ok());
        assert!(guard.branch("main").is_err());
        assert!(guard.branch("gitoodo-backup/7-x").is_err());
        assert!(delete_branch(tmp.path(), "feature", &guard).is_err());
        // An orphan must be `<root>/<repo>/<n>`.
        assert!(remove_orphan(&root.join("app"), &guard).is_err());
        remove_orphan(&root.join("app/7"), &guard).unwrap();
        assert!(!root.join("app/7").exists());
    }

    /// #1901: an orphan whose files wait for their backup or for the person kept its build
    /// output too, 12 GB on a worker machine, and nothing ever freed it.
    #[test]
    fn an_orphans_build_output_goes_while_its_files_stay() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("wt");
        let orphan = root.join("app/7");
        for dir in ["target/debug", "node_modules/x", "web/dist", "src"] {
            std::fs::create_dir_all(orphan.join(dir)).unwrap();
        }
        std::fs::write(orphan.join("target/debug/app"), vec![0_u8; 4096]).unwrap();
        std::fs::write(orphan.join("node_modules/x/i.js"), "x").unwrap();
        std::fs::write(orphan.join("web/dist/app.js"), "x").unwrap();
        std::fs::write(orphan.join("src/main.rs"), "fn main() {}").unwrap();
        std::fs::write(orphan.join("notes.md"), "work").unwrap();
        let guard = Guard {
            root: &root,
            prefix: "gitoodo",
        };
        let (folders, bytes) = remove_orphan_build_output(&orphan, &guard).unwrap();
        assert_eq!(folders, 3);
        assert!(bytes >= 4096, "{bytes}");
        for gone in ["target", "node_modules", "web/dist"] {
            assert!(!orphan.join(gone).exists(), "{gone}");
        }
        assert!(orphan.join("src/main.rs").exists());
        assert!(orphan.join("notes.md").exists());
        assert!(orphan.join("web").is_dir());
        // Only orphan issue folders of Gitoodo's.
        assert!(remove_orphan_build_output(&root.join("app"), &guard).is_err());
        assert!(remove_orphan_build_output(tmp.path(), &guard).is_err());
    }

    #[test]
    fn backup_names_leave_the_prefix() {
        assert_eq!(
            backup_name("gitoodo/7-add-x", "gitoodo", "20261116-1530"),
            "gitoodo-backup/7-add-x-20261116-1530"
        );
    }
}
