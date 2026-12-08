//! Worktrees of the user's own sessions (#991): `<worktree root>/<repo>/session-<stamp>` on the
//! branch `agent-session/<stamp>`. The issue hygiene leaves them alone ([`super::scan::is_ours`]);
//! this module cleans them up by the same rule as the hygiene's leftovers: a session worktree goes
//! only when removing it loses nothing ([`Facts::would_lose_work`]), else it stays and the app
//! offers the choices (open the folder, push the branch, back up, discard).
//!
//! Never removed: a worktree a running session uses (the caller says so), the repository's
//! working copy, anything that is not exactly `<root>/<repo>/session-…` on an `agent-session/…`
//! branch (a session's own folder the agent switched to another branch goes only without that
//! branch, [`find_own`]), and anything whose facts are unknown. Only `git worktree remove`, `git worktree
//! prune` and `git branch -D agent-session/…` run in the checkout; remote branches are never
//! touched.

use super::git;
use super::scan::{Facts, below, canon, facts, parse_worktrees};
use std::path::{Path, PathBuf};

/// Branch prefix of a session worktree (`agent-session/<stamp>`).
pub const BRANCH_PREFIX: &str = "agent-session/";
/// Folder prefix of a session worktree (`session-<stamp>`).
pub const FOLDER_PREFIX: &str = "session-";

pub(crate) const BASE_CONFIG_KEY: &str = "gitoodo-base";

/// The base recorded in the local repository when this session branch was created.
#[must_use]
pub fn recorded_base(checkout: &Path, branch: Option<&str>) -> Option<String> {
    let branch = branch.filter(|branch| is_session_branch(branch))?;
    let key = format!("branch.{branch}.{BASE_CONFIG_KEY}");
    let value = git(checkout, &["config", "--local", "--get", &key]).ok()?;
    let base = value.trim();
    (!base.is_empty()).then(|| base.to_owned())
}

/// `agent-session/<stamp>` with a non-empty stamp of one path segment.
#[must_use]
pub fn is_session_branch(branch: &str) -> bool {
    branch
        .strip_prefix(BRANCH_PREFIX)
        .is_some_and(|stamp| !stamp.is_empty() && !stamp.contains('/'))
}

/// `path` is exactly `<root>/<repo>/session-<stamp>` (compared canonically).
#[must_use]
pub fn is_session_path(path: &Path, root: &Path) -> bool {
    if !below(path, root) {
        return false;
    }
    let depth = canon(path)
        .strip_prefix(canon(root))
        .map(|rest| rest.components().count())
        .unwrap_or_default();
    let named = path
        .file_name()
        .and_then(|n| n.to_str())
        .and_then(|n| n.strip_prefix(FOLDER_PREFIX))
        .is_some_and(|stamp| !stamp.is_empty());
    depth == 2 && named
}

/// One session worktree with its facts.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SessionTree {
    /// The repository's working copy the worktree belongs to.
    pub checkout: PathBuf,
    pub path: PathBuf,
    /// `None` when detached: then the facts are unknown and it stays.
    pub branch: Option<String>,
    /// Registered, but the folder is gone.
    pub missing: bool,
    pub facts: Facts,
    /// The session's folder, but switched to a branch other than its session branch (the agent
    /// checked out another one). Removing it leaves that branch alone ([`find_own`]).
    #[serde(default)]
    pub switched: bool,
    /// The folder is still there, but git no longer knows it as a worktree: a removal stopped
    /// half way (git deleted the tracked files and its link, then a process that kept writing
    /// into the folder left it not empty). Only untracked or ignored files are left; the branch's
    /// facts come from the checkout ([`leftover`]).
    #[serde(default)]
    pub leftover: bool,
}

/// Where session worktrees live and what they are compared with.
#[derive(Debug, Clone, Copy)]
pub struct Place<'a> {
    /// The worktree root (expanded).
    pub root: &'a Path,
    /// The base for older worktrees without a record of their own base. Empty when unknown.
    pub base: &'a str,
}

/// What [`settle`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Settled {
    /// Nothing to lose: the worktree and its local branch are gone.
    Removed,
    /// It holds work (or its facts are unknown): it stays for the person.
    Kept(SessionTree),
    /// A running session uses it: untouched.
    Running,
}

/// The session worktrees of `checkout` below the root, read-only.
///
/// # Errors
/// `checkout` is no git repository.
pub fn scan(checkout: &Path, place: &Place<'_>) -> Result<Vec<SessionTree>, String> {
    entries(checkout, place, false)
}

/// `switched`: also worktrees on a branch other than a session branch (marked so); only for a
/// folder a session record names ([`find_own`]), never for the sweep.
fn entries(checkout: &Path, place: &Place<'_>, switched: bool) -> Result<Vec<SessionTree>, String> {
    let text = git(checkout, &["worktree", "list", "--porcelain"])?;
    let main = canon(checkout);
    let mut out = Vec::new();
    for (i, entry) in parse_worktrees(&text).into_iter().enumerate() {
        if i == 0 || canon(&entry.path) == main || !is_session_path(&entry.path, place.root) {
            continue;
        }
        let foreign = entry
            .branch
            .as_deref()
            .is_some_and(|b| !is_session_branch(b));
        if foreign && !switched {
            continue;
        }
        let missing = entry.prunable || !entry.path.exists();
        let mut tree = read(checkout, entry.path, entry.branch, missing, place);
        tree.switched = foreign;
        out.push(tree);
    }
    Ok(out)
}

fn read(
    checkout: &Path,
    path: PathBuf,
    branch: Option<String>,
    missing: bool,
    place: &Place<'_>,
) -> SessionTree {
    let base = recorded_base(checkout, branch.as_deref());
    let facts = facts(
        checkout,
        (!missing).then_some(path.as_path()),
        branch.as_deref(),
        base.as_deref().unwrap_or(place.base),
    );
    SessionTree {
        checkout: checkout.to_path_buf(),
        path,
        branch,
        missing,
        facts,
        switched: false,
        leftover: false,
    }
}

/// The session folder at `path` that git no longer knows as a worktree, with the facts of its
/// branch read from `checkout`. Its files are untracked, so removing them loses them: they count
/// as dirty while there is any. `None` when the folder still links to a repository (`.git`):
/// then it is no leftover, and its facts stay unknown.
#[must_use]
pub fn leftover(
    checkout: &Path,
    path: &Path,
    branch: Option<&str>,
    place: &Place<'_>,
) -> Option<SessionTree> {
    if path.join(".git").exists() || !path.is_dir() {
        return None;
    }
    let base = recorded_base(checkout, branch);
    let mut facts = facts(
        checkout,
        None,
        branch,
        base.as_deref().unwrap_or(place.base),
    );
    facts.dirty = std::fs::read_dir(path).is_ok_and(|mut entries| entries.next().is_some());
    Some(SessionTree {
        checkout: checkout.to_path_buf(),
        path: path.to_path_buf(),
        branch: branch.map(str::to_owned),
        missing: false,
        facts,
        switched: false,
        leftover: true,
    })
}

/// The session worktree at `path` of `checkout` with fresh facts; `None` when git does not know
/// it as a session worktree (already removed, or not one).
#[must_use]
pub fn find(checkout: &Path, path: &Path, place: &Place<'_>) -> Option<SessionTree> {
    let wanted = canon(path);
    scan(checkout, place)
        .ok()?
        .into_iter()
        .find(|t| canon(&t.path) == wanted)
}

/// The worktree at `path` that a session record names (its folder, made for that session), with
/// fresh facts, also when the agent switched it to another branch: then it is marked
/// [`SessionTree::switched`] and its facts are those of the branch it is on now. A switch to
/// another session's branch counts as switched too, so that branch is never deleted with it.
/// `None` when git does not know the folder as a worktree.
#[must_use]
pub fn find_own(
    checkout: &Path,
    path: &Path,
    recorded: Option<&str>,
    place: &Place<'_>,
) -> Option<SessionTree> {
    let wanted = canon(path);
    let mut tree = entries(checkout, place, true)
        .ok()?
        .into_iter()
        .find(|t| canon(&t.path) == wanted)?;
    if let (Some(now), Some(recorded)) = (tree.branch.as_deref(), recorded)
        && now != recorded
    {
        tree.switched = true;
    }
    Some(tree)
}

/// Removes `tree` when that loses nothing; keeps it otherwise. `running`: a live session works
/// there, so nothing happens.
///
/// # Errors
/// The worktree is not a session worktree, or git fails.
pub fn settle(tree: &SessionTree, root: &Path, running: bool) -> Result<Settled, String> {
    if running {
        return Ok(Settled::Running);
    }
    if tree.facts.would_lose_work() {
        return Ok(Settled::Kept(tree.clone()));
    }
    remove(tree, root, false)?;
    Ok(Settled::Removed)
}

/// The person chose to discard `tree` with whatever it holds. The caller made sure no session
/// runs there.
///
/// # Errors
/// The worktree is not a session worktree, or git fails.
pub fn discard(tree: &SessionTree, root: &Path) -> Result<(), String> {
    remove(tree, root, true)
}

/// Refuses anything that is not a session worktree of `tree.checkout`.
fn guard(tree: &SessionTree, root: &Path) -> Result<(), String> {
    let path = &tree.path;
    if !is_session_path(path, root) {
        return Err(format!(
            "{} is no session worktree below the worktree root; left alone",
            path.display()
        ));
    }
    if canon(path) == canon(&tree.checkout) {
        return Err(format!(
            "{} is the working copy; left alone",
            path.display()
        ));
    }
    if let Some(branch) = &tree.branch
        && !tree.switched
        && !is_session_branch(branch)
    {
        return Err(format!("{branch} is no session branch; left alone"));
    }
    if tree.leftover && path.join(".git").exists() {
        return Err(format!(
            "{} links to a repository again; left alone",
            path.display()
        ));
    }
    if !tree.missing && !tree.leftover && path.exists() {
        let head = git(path, &["symbolic-ref", "--quiet", "--short", "HEAD"]).ok();
        if head.as_deref().map(str::trim) != tree.branch.as_deref() {
            return Err(format!(
                "{} is not on its session branch any more; left alone",
                path.display()
            ));
        }
    }
    Ok(())
}

fn remove(tree: &SessionTree, root: &Path, force: bool) -> Result<(), String> {
    guard(tree, root)?;
    let checkout = &tree.checkout;
    if !tree.missing && !tree.leftover && tree.path.exists() {
        let target = tree.path.to_string_lossy();
        let mut args = vec!["worktree", "remove"];
        if force {
            args.push("--force");
        }
        args.push(&target);
        if let Err(e) = git(checkout, &args) {
            // Stopped half way: git already deleted the tracked files and its link, but the
            // folder was not empty (a process kept writing into it). What is left is untracked
            // output of that removal, so it goes too; with the link still there, git refused.
            if tree.path.join(".git").exists() {
                return Err(e);
            }
            remove_folder(&tree.path).map_err(|_| e)?;
        }
    }
    if tree.leftover {
        remove_folder(&tree.path)?;
    }
    git(checkout, &["worktree", "prune"])?;
    // A switched worktree's branch is not the session's: it stays, with its commits.
    if let Some(branch) = tree.branch.as_ref().filter(|_| !tree.switched) {
        let reference = format!("refs/heads/{branch}");
        if git(checkout, &["rev-parse", "--verify", "--quiet", &reference]).is_ok() {
            // Force: a squash or rebase merge leaves the branch looking unmerged; the facts or
            // the person decided.
            git(checkout, &["branch", "-D", branch])?;
        }
    }
    Ok(())
}

/// Removes a session folder git no longer links (`.git` gone), a few times over: a process that
/// still writes into it can add a file between reading and removing the folder.
fn remove_folder(path: &Path) -> Result<(), String> {
    let mut last = String::new();
    for _ in 0..3 {
        match std::fs::remove_dir_all(path) {
            Ok(()) => return Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => last = e.to_string(),
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    Err(format!(
        "{} could not be removed: {last}; a program may still be using it",
        path.display()
    ))
}

/// The backup branch of session branch `branch` at `stamp`
/// (`agent-session/20261112-101500` → `<prefix>-backup/session-20261112-101500-<stamp>`), like the
/// hygiene's backups outside `<prefix>/`, so no sweep deletes it.
#[must_use]
pub fn backup_name(branch: &str, prefix: &str, stamp: &str) -> String {
    let rest = branch.strip_prefix(BRANCH_PREFIX).unwrap_or(branch);
    format!("{prefix}-backup/session-{rest}-{stamp}")
}

/// What a pass over checkouts did.
#[derive(Debug, Default)]
pub struct Outcome {
    pub removed: Vec<PathBuf>,
    pub kept: Vec<SessionTree>,
    pub errors: Vec<String>,
}

/// The startup pass: every session worktree of `checkouts` that no running session uses is
/// settled ([`settle`]). `running` gets the worktree path.
pub fn pass(checkouts: &[PathBuf], place: &Place<'_>, running: &dyn Fn(&Path) -> bool) -> Outcome {
    let mut out = Outcome::default();
    for checkout in checkouts {
        let trees = match scan(checkout, place) {
            Ok(trees) => trees,
            Err(err) => {
                out.errors.push(format!("{}: {err}", checkout.display()));
                continue;
            }
        };
        for tree in trees {
            match settle(&tree, place.root, running(&tree.path)) {
                Ok(Settled::Removed) => out.removed.push(tree.path),
                Ok(Settled::Kept(tree)) => out.kept.push(tree),
                Ok(Settled::Running) => {}
                Err(err) => out.errors.push(err),
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_session_branches_and_folders_match() {
        assert!(is_session_branch("agent-session/20261112-101500"));
        assert!(!is_session_branch("agent-session/"));
        assert!(!is_session_branch("agent-session/a/b"));
        assert!(!is_session_branch("gitoodo/7-x"));
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("wt");
        std::fs::create_dir_all(root.join("app/session-1")).unwrap();
        assert!(is_session_path(&root.join("app/session-1"), &root));
        assert!(!is_session_path(&root.join("app/7"), &root));
        assert!(!is_session_path(&root.join("session-1"), &root));
        assert!(!is_session_path(&root.join("app/x/session-1"), &root));
        assert!(!is_session_path(&tmp.path().join("app/session-1"), &root));
        assert!(!is_session_path(&root.join("app/session-"), &root));
    }

    #[test]
    fn backups_leave_the_prefix() {
        assert_eq!(
            backup_name("agent-session/20261112-101500", "gitoodo", "1763"),
            "gitoodo-backup/session-20261112-101500-1763"
        );
    }
}
