//! Removing a repository from Gitoodo's management (removal dialog): its orchestration rule,
//! its leases and Gitoodo's own worktrees of it. The forge is never touched here; deleting the
//! repository there is [`crate::forge::repo_delete`].
//!
//! * The rule leaves `orchestration.json`; the dispatcher then stops the repo's running workers
//!   in its next round and releases their leases (`enforce_control`), and assigns nothing new.
//! * Leases without a running worker (a parked worker, a dispatcher that is not running) are
//!   released by [`release_leases_in`] while no dispatcher holds the state folder, otherwise by
//!   the dispatcher's own pass over [`unmanaged_leases`].
//! * [`clean_worktrees`] removes Gitoodo's worktrees of the repo below the worktree root through
//!   the hygiene's guarded removal. The user's own checkout is never removed, and a worktree with
//!   unsaved work or a live lease stays.

use crate::hygiene::apply::{self, Guard};
use crate::hygiene::{marker, scan};
use crate::orchestration::config::{Config, RepoConfig};
use crate::orchestration::dispatch::lease::{self, LeaseStore, WorktreeLease};
use serde::Serialize;
use std::collections::BTreeSet;
use std::path::Path;

/// The instance lock file every dispatcher holds in its state folder (`crates/cli`).
pub const DISPATCHER_LOCK: &str = "dispatcher.lock";

/// Takes the rule of `account`/`repo` out of `config` and returns it (for an undo).
pub fn forget_rule(config: &mut Config, account: &str, repo: &str) -> Option<RepoConfig> {
    let at = config
        .repos
        .iter()
        .position(|r| r.account_id == account && r.full_name == repo)?;
    Some(config.repos.remove(at))
}

/// Puts a rule taken out by [`forget_rule`] back, unless the repo got a rule again meanwhile
/// (then the newer choice stands). Returns whether it was put back.
pub fn restore_rule(config: &mut Config, rule: RepoConfig) -> bool {
    if config
        .repos
        .iter()
        .any(|r| r.account_id == rule.account_id && r.full_name == rule.full_name)
    {
        return false;
    }
    config.repos.push(rule);
    true
}

/// Whether the lease of work key `work` belongs to `account`/`repo`.
fn of_repo(work: &str, account: &str, repo: &str) -> bool {
    crate::work_key::WorkKey::parse(work).is_some_and(|k| k.account == account && k.repo == repo)
}

/// Releases every lease of `account`/`repo` in `store`; returns the released ones.
pub fn release_leases(store: &mut LeaseStore, account: &str, repo: &str) -> Vec<WorktreeLease> {
    let keys: Vec<String> = store
        .iter()
        .filter(|l| of_repo(&l.work, account, repo))
        .map(|l| l.work.clone())
        .collect();
    keys.iter()
        .filter_map(|k| store.release(k, None).ok())
        .collect()
}

/// Work keys of the leases of `account`/`repo` in `store`.
#[must_use]
pub fn leases_of(store: &LeaseStore, account: &str, repo: &str) -> BTreeSet<String> {
    store
        .iter()
        .filter(|l| of_repo(&l.work, account, repo))
        .map(|l| l.work.clone())
        .collect()
}

/// Leases on `local` whose repository has no rule in `config` any more (it was removed from
/// Gitoodo) and whose worker is not `busy` (running, being stopped, deferred). The dispatcher
/// releases them; a repo that is only paused or observed keeps its rule and is not touched.
#[must_use]
pub fn unmanaged_leases(
    store: &LeaseStore,
    config: &Config,
    local: &str,
    busy: impl Fn(&str) -> bool,
) -> Vec<String> {
    store
        .iter()
        .filter(|l| l.host == local && !busy(&l.work))
        .filter(|l| {
            crate::work_key::WorkKey::parse(&l.work).is_some_and(|k| {
                !config
                    .repos
                    .iter()
                    .any(|r| r.account_id == k.account && r.full_name == k.repo)
            })
        })
        .map(|l| l.work.clone())
        .collect()
}

/// How the leases of a removed repo were handled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "by", rename_all = "snake_case")]
pub enum LeaseRelease {
    /// Released here; `count` leases.
    Released { count: usize },
    /// A dispatcher holds the state folder: it stops the workers and releases the leases in its
    /// next round.
    Dispatcher,
    /// The lease file could not be read or written; the leases expire by time.
    Failed,
}

/// Releases the leases of `account`/`repo` in `state_dir`, but only while no dispatcher runs
/// for that folder: the dispatcher is the only writer of the lease file while it runs, and its
/// instance lock is held here for the edit, so none can start in between.
#[must_use]
pub fn release_leases_in(state_dir: &Path, account: &str, repo: &str) -> LeaseRelease {
    let path = lease::file_path(state_dir);
    if !path.exists() {
        return LeaseRelease::Released { count: 0 };
    }
    let Ok(lock) = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(state_dir.join(DISPATCHER_LOCK))
    else {
        return LeaseRelease::Failed;
    };
    if lock.try_lock().is_err() {
        return LeaseRelease::Dispatcher;
    }
    let Ok(mut store) = LeaseStore::load(&path) else {
        let _ = lock.unlock();
        return LeaseRelease::Failed;
    };
    let released = release_leases(&mut store, account, repo);
    if !released.is_empty() && store.save(&path).is_err() {
        let _ = lock.unlock();
        return LeaseRelease::Failed;
    }
    // Unlock explicitly: a child process forked by another thread in the window before exec can
    // still share this descriptor, and a plain drop would leave the lock held until it execs.
    let _ = lock.unlock();
    LeaseRelease::Released {
        count: released.len(),
    }
}

/// What the worktree cleanup of a removed repo did.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct WorktreeCleanup {
    pub removed: u32,
    /// Kept: local changes or commits that are nowhere else.
    pub kept_unsaved: u32,
    /// Kept: a worker still holds its lease (it is being stopped).
    pub kept_busy: u32,
    /// Removal failures, without paths of other repos and without secrets.
    pub errors: Vec<String>,
}

/// Where the worktrees live and what is Gitoodo's: the worktree root, the branch prefix and the
/// base branch. When unset, the checkout's recorded remote default is used.
#[derive(Debug, Clone, Copy)]
pub struct WorktreeScope<'a> {
    pub root: &'a Path,
    pub prefix: &'a str,
    pub base: &'a str,
}

/// Gitoodo's worktrees of `account`/`repo` below the root: folders `<root>/<short>/<n>` whose
/// ownership marker names an issue of exactly this repo on this machine. Worktrees without a
/// marker are left alone, since two repos may share a short name.
#[must_use]
pub fn worktrees_of(
    root: &Path,
    account: &str,
    repo: &str,
) -> Vec<(std::path::PathBuf, marker::Marker)> {
    let short = repo.rsplit('/').next().unwrap_or(repo);
    let Ok(items) = std::fs::read_dir(root.join(short)) else {
        return Vec::new();
    };
    let mut out: Vec<_> = items
        .flatten()
        .map(|d| d.path())
        .filter(|p| p.is_dir())
        .filter_map(|p| marker::read_at(&p).map(|m| (p, m)))
        .filter(|(_, m)| of_repo(&m.issue, account, repo))
        .filter(|(_, m)| m.host.is_empty() || m.host == "local")
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

/// Removes Gitoodo's worktrees of `account`/`repo` (and their local `<prefix>/…` branches) from
/// the checkouts they belong to. A worktree whose issue is in `busy` (live lease) or that would
/// lose work (changes, unpushed commits, unknown state) stays.
#[must_use]
pub fn clean_worktrees(
    scope: &WorktreeScope<'_>,
    account: &str,
    repo: &str,
    busy: &BTreeSet<String>,
) -> WorktreeCleanup {
    let guard = Guard {
        root: scope.root,
        prefix: scope.prefix,
    };
    let mut out = WorktreeCleanup::default();
    for (path, mark) in worktrees_of(scope.root, account, repo) {
        if busy.contains(&mark.issue) {
            out.kept_busy += 1;
            continue;
        }
        let Some(checkout) = marker::git_dir(&path).and_then(|d| marker::checkout_of(&d)) else {
            out.kept_unsaved += 1;
            continue;
        };
        let branch = (!mark.branch.is_empty()).then_some(mark.branch.as_str());
        let default;
        let base = if scope.base.is_empty() {
            default = scan::local_default(&checkout);
            default.as_deref().unwrap_or_default()
        } else {
            scope.base
        };
        if base.is_empty() || scan::facts(&checkout, Some(&path), branch, base).would_lose_work() {
            out.kept_unsaved += 1;
            continue;
        }
        let number = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        match apply::remove_worktree(&checkout, &path, &guard) {
            Ok(()) => {
                out.removed += 1;
                if let Some(branch) = branch
                    && let Err(err) = apply::delete_branch(&checkout, branch, &guard)
                {
                    tracing::warn!(event = "repo.remove_branch_failed", repo = %repo, error = %err, "branch of a removed repo kept");
                }
            }
            Err(err) => {
                tracing::warn!(event = "repo.remove_worktree_failed", repo = %repo, error = %err, "worktree of a removed repo kept");
                out.errors.push(format!("#{number}"));
            }
        }
    }
    out
}

/// How the local files of a removed repo went: its working copy and Gitoodo's caches of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "by", rename_all = "snake_case")]
pub enum LocalFiles {
    /// The working copy went to the trash; `path` as shown (`~/…`).
    Trashed { path: String },
    /// There was no working copy on this machine; caches, if any, are gone.
    Nothing,
    /// Kept: worktrees still hang on the copy (running work or unsaved changes in them).
    KeptWorktrees { path: String },
    /// Kept: the folder is not a plain repository Gitoodo may remove (home, a projects folder …).
    KeptUnsafe { path: String },
    /// The trash refused it; the folder stays.
    Failed { path: String },
}

/// The folders a removal must never take, even if a repo's path points at them.
pub struct Protected<'a> {
    pub home: &'a Path,
    /// The clone root and the projects folders, `~` expanded.
    pub roots: &'a [std::path::PathBuf],
    pub state_dir: Option<&'a Path>,
}

impl Protected<'_> {
    /// `dir` is a plain repository (its `.git` is a folder) and neither the home folder, a root,
    /// nor an ancestor of one of them or of the state folder.
    #[must_use]
    pub fn allows(&self, dir: &Path) -> bool {
        let canon = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        let dir = canon(dir);
        if !dir.is_absolute() || !dir.join(".git").is_dir() {
            return false;
        }
        let guarded = std::iter::once(self.home)
            .chain(self.roots.iter().map(std::path::PathBuf::as_path))
            .chain(self.state_dir);
        for guard in guarded {
            if canon(guard).starts_with(&dir) {
                return false;
            }
        }
        true
    }
}

/// Linked worktrees git still knows for the checkout at `dir`.
fn linked_worktrees(dir: &Path) -> usize {
    std::fs::read_dir(dir.join(".git").join("worktrees"))
        .map(|items| items.flatten().filter(|d| d.path().is_dir()).count())
        .unwrap_or(0)
}

/// `dir` as shown to the user: `~/…` below the home folder.
fn shown(dir: &Path, home: &Path) -> String {
    crate::checkouts::display_path(dir, home)
}

/// Removes the local files of a removed repo: Gitoodo's caches of `copy` (`snapshots`) for good,
/// and the working copy `copy` itself into the trash, so nothing is lost beyond recall. A copy
/// that worktrees still hang on, or that is not a plain repository outside the protected
/// folders, stays. `trash` moves a folder to the system's trash (injected for tests).
pub fn remove_local_files(
    copy: Option<&Path>,
    snapshots: Option<&Path>,
    protected: &Protected<'_>,
    trash: impl FnOnce(&Path) -> Result<(), String>,
) -> LocalFiles {
    let Some(copy) = copy.filter(|c| c.exists()) else {
        return LocalFiles::Nothing;
    };
    if let Some(root) = snapshots {
        let cache = root.join(crate::repo_snapshot::copy_key(copy));
        if cache.is_dir() && std::fs::remove_dir_all(&cache).is_err() {
            tracing::warn!(
                event = "repo.remove_snapshots_failed",
                "snapshot cache of a removed repo kept"
            );
        }
    }
    let path = shown(copy, protected.home);
    if !protected.allows(copy) {
        return LocalFiles::KeptUnsafe { path };
    }
    if linked_worktrees(copy) > 0 {
        return LocalFiles::KeptWorktrees { path };
    }
    match trash(copy) {
        Ok(()) => {
            // An owner folder the clone leaves empty goes too.
            if let Some(parent) = copy.parent()
                && protected
                    .roots
                    .iter()
                    .any(|r| parent.starts_with(r) && parent != r.as_path())
            {
                std::fs::remove_dir(parent).ok();
            }
            LocalFiles::Trashed { path }
        }
        Err(err) => {
            tracing::warn!(event = "repo.trash_failed", error = %err, "working copy of a removed repo kept");
            LocalFiles::Failed { path }
        }
    }
}

/// Moves `dir` to the system's trash.
///
/// # Errors
/// The trash's reason, without the path.
pub fn to_trash(dir: &Path) -> Result<(), String> {
    // The error text names the path; only that it failed leaves here.
    trash::delete(dir).map_err(|_| "the trash refused the folder".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::orchestration::config::RepoState;

    fn lease(work: &str, host: &str) -> WorktreeLease {
        WorktreeLease {
            work: work.to_owned(),
            host: host.to_owned(),
            worker: "w".to_owned(),
            branch: "gitoodo/1-x".to_owned(),
            worktree: "/w/1".to_owned(),
            acquired_at: 0,
            renewed_at: 0,
            expires_at: 0,
            run_id: String::new(),
            owner: None,
        }
    }

    fn store(issues: &[(&str, &str)]) -> LeaseStore {
        let mut s = LeaseStore::default();
        for (issue, host) in issues {
            s.acquire(lease(issue, host), 0, 100, 1800).unwrap();
        }
        s
    }

    fn config(repos: &[(&str, &str, RepoState)]) -> Config {
        let mut c = Config::default();
        for (account, repo, state) in repos {
            c.set_state(account, repo, *state);
        }
        c
    }

    #[test]
    fn forgetting_a_rule_returns_it_and_restoring_puts_it_back_once() {
        let mut c = config(&[
            ("a1", "o/app", RepoState::Active),
            ("a1", "o/lib", RepoState::Paused),
        ]);
        let rule = forget_rule(&mut c, "a1", "o/app").unwrap();
        assert_eq!(rule.state, RepoState::Active);
        assert_eq!(c.repos.len(), 1);
        assert!(forget_rule(&mut c, "a1", "o/app").is_none());
        assert!(forget_rule(&mut c, "a2", "o/lib").is_none());
        assert!(restore_rule(&mut c, rule.clone()));
        assert_eq!(c.states("a1").get("o/app"), Some(&RepoState::Active));
        // A rule set again meanwhile wins over the undo.
        assert!(!restore_rule(&mut c, rule));
        assert_eq!(c.repos.len(), 2);
    }

    #[test]
    fn only_the_removed_repos_leases_are_released() {
        let mut s = store(&[
            ("a1/o/app#1", "local"),
            ("a1/o/app#2", "sat"),
            ("a1/o/application#3", "local"),
            ("a2/o/app#4", "local"),
        ]);
        let released = release_leases(&mut s, "a1", "o/app");
        let mut keys: Vec<_> = released.iter().map(|l| l.work.as_str()).collect();
        keys.sort_unstable();
        assert_eq!(keys, ["a1/o/app#1", "a1/o/app#2"]);
        assert_eq!(s.iter().count(), 2);
        assert!(leases_of(&s, "a1", "o/app").is_empty());
        assert_eq!(leases_of(&s, "a2", "o/app").len(), 1);
    }

    #[test]
    fn the_dispatcher_frees_only_idle_local_leases_of_repos_without_a_rule() {
        let s = store(&[
            ("a1/o/gone#1", "local"),
            ("a1/o/gone#2", "local"),
            ("a1/o/gone#3", "sat"),
            ("a1/o/paused#4", "local"),
            ("a1/o/active#5", "local"),
        ]);
        let c = config(&[
            ("a1", "o/paused", RepoState::Paused),
            ("a1", "o/active", RepoState::Active),
        ]);
        let freed = unmanaged_leases(&s, &c, "local", |k| k == "a1/o/gone#2");
        assert_eq!(freed, ["a1/o/gone#1"]);
    }

    #[test]
    fn leases_are_released_in_the_folder_unless_a_dispatcher_holds_it() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            release_leases_in(dir.path(), "a1", "o/app"),
            LeaseRelease::Released { count: 0 }
        );
        let path = lease::file_path(dir.path());
        store(&[("a1/o/app#1", "local"), ("a1/o/lib#2", "local")])
            .save(&path)
            .unwrap();
        // A running dispatcher holds its instance lock: the file is left to it.
        let held = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(dir.path().join(DISPATCHER_LOCK))
            .unwrap();
        held.try_lock().unwrap();
        assert_eq!(
            release_leases_in(dir.path(), "a1", "o/app"),
            LeaseRelease::Dispatcher
        );
        assert_eq!(LeaseStore::load(&path).unwrap().iter().count(), 2);
        // Unlock explicitly, like a stopping dispatcher: other tests fork processes, and a child
        // that inherited the descriptor before exec would keep a merely dropped lock held.
        held.unlock().unwrap();
        drop(held);
        assert_eq!(
            release_leases_in(dir.path(), "a1", "o/app"),
            LeaseRelease::Released { count: 1 }
        );
        let left = LeaseStore::load(&path).unwrap();
        assert_eq!(
            left.iter().map(|l| l.work.as_str()).collect::<Vec<_>>(),
            ["a1/o/lib#2"]
        );
    }

    fn plain_repo(dir: &Path) {
        std::fs::create_dir_all(dir.join(".git")).unwrap();
    }

    #[test]
    fn the_copy_goes_to_the_trash_with_its_cache_and_empty_owner_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("home");
        let root = home.join("gitoodo").join("repos");
        let copy = root.join("o").join("app");
        plain_repo(&copy);
        let snaps = home.join("state").join("interview-snapshots");
        let cache = snaps.join(crate::repo_snapshot::copy_key(&copy));
        std::fs::create_dir_all(&cache).unwrap();
        let roots = [root.clone()];
        let state_dir = home.join("state");
        let protected = Protected {
            home: &home,
            roots: &roots,
            state_dir: Some(&state_dir),
        };
        let mut trashed = None;
        let out = remove_local_files(Some(&copy), Some(&snaps), &protected, |d| {
            trashed = Some(d.to_path_buf());
            std::fs::remove_dir_all(d).map_err(|e| e.to_string())
        });
        assert_eq!(
            out,
            LocalFiles::Trashed {
                path: "~/gitoodo/repos/o/app".into()
            }
        );
        assert_eq!(trashed.as_deref(), Some(copy.as_path()));
        assert!(!cache.exists());
        assert!(!root.join("o").exists(), "the empty owner folder goes");
        assert!(root.exists(), "the clone root stays");

        // A checkout outside the home folder keeps its full display path.
        let outside = tmp.path().join("outside").join("app");
        plain_repo(&outside);
        let outside_shown = outside.display().to_string();
        let out = remove_local_files(Some(&outside), None, &protected, |d| {
            std::fs::remove_dir_all(d).map_err(|e| e.to_string())
        });
        assert_eq!(
            out,
            LocalFiles::Trashed {
                path: outside_shown
            }
        );
    }

    #[test]
    fn a_copy_with_worktrees_or_in_a_protected_place_stays() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path();
        let projects = home.join("dev");
        plain_repo(&projects);
        let busy = projects.join("o").join("busy");
        plain_repo(&busy);
        std::fs::create_dir_all(busy.join(".git").join("worktrees").join("12")).unwrap();
        let not_repo = projects.join("o").join("notes");
        std::fs::create_dir_all(&not_repo).unwrap();
        let refused = projects.join("o").join("refused");
        plain_repo(&refused);
        let roots = [projects.clone()];
        let protected = Protected {
            home,
            roots: &roots,
            state_dir: None,
        };
        let never = |_: &Path| -> Result<(), String> { panic!("nothing may be trashed") };
        assert_eq!(
            remove_local_files(Some(&busy), None, &protected, never),
            LocalFiles::KeptWorktrees {
                path: "~/dev/o/busy".into()
            }
        );
        assert_eq!(
            remove_local_files(Some(&projects), None, &protected, never),
            LocalFiles::KeptUnsafe {
                path: "~/dev".into()
            }
        );
        assert_eq!(
            remove_local_files(Some(&not_repo), None, &protected, never),
            LocalFiles::KeptUnsafe {
                path: "~/dev/o/notes".into()
            }
        );
        assert_eq!(
            remove_local_files(Some(&refused), None, &protected, |_| {
                Err("the trash refused the folder".into())
            }),
            LocalFiles::Failed {
                path: "~/dev/o/refused".into()
            }
        );
        plain_repo(home);
        assert_eq!(
            remove_local_files(Some(home), None, &protected, never),
            LocalFiles::KeptUnsafe { path: "~".into() }
        );
        assert_eq!(
            remove_local_files(Some(&home.join("gone")), None, &protected, never),
            LocalFiles::Nothing
        );
        assert!(busy.exists() && projects.exists() && refused.exists());
    }
}
