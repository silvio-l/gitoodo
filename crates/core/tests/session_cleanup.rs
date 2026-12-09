//! Cleanup of the user's own session worktrees (#991) end to end with a temp bare repo and a
//! temp working copy: a session worktree without work goes when its session ends, one with
//! uncommitted, untracked or unpushed work stays and is reported, a running one and one with
//! unknown facts are never touched, and neither are the working copy and remote branches.

#![cfg(unix)]
#![expect(
    clippy::unwrap_used,
    reason = "test helpers outside #[test] functions are not covered by clippy.toml"
)]

use gitoodo_core::agent_session::{session_branch, session_worktree_path};
use gitoodo_core::hygiene::sessions::{self, Place, SessionTree, Settled};
use gitoodo_core::orchestration::dispatch::worktree;
use std::path::{Path, PathBuf};
use std::process::Command;

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
        .args(["-c", "commit.gpgsign=false", "-c", "init.defaultBranch=dev"])
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn commit(dir: &Path, file: &str, text: &str) {
    std::fs::write(dir.join(file), text).unwrap();
    git(dir, &["add", file]);
    git(dir, &["commit", "-q", "-m", file]);
}

struct World {
    _tmp: tempfile::TempDir,
    copy: PathBuf,
    root: PathBuf,
}

fn world() -> World {
    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path().canonicalize().unwrap();
    let origin = base.join("origin.git");
    let copy = base.join("projects/app");
    let root = base.join("worktrees");
    std::fs::create_dir_all(&origin).unwrap();
    git(&origin, &["init", "-q", "--bare", "-b", "dev"]);
    git(
        &base,
        &[
            "clone",
            "-q",
            &origin.to_string_lossy(),
            &copy.to_string_lossy(),
        ],
    );
    commit(&copy, "README", "hello\n");
    git(&copy, &["push", "-q", "origin", "HEAD:dev"]);
    git(&copy, &["fetch", "-q", "origin"]);
    World {
        _tmp: tmp,
        copy,
        root,
    }
}

impl World {
    /// A session worktree as the app makes it: `<root>/app/session-<stamp>` on
    /// `agent-session/<stamp>`, cut from `origin/dev`.
    fn session(&self, stamp: &str) -> (PathBuf, String) {
        let path = session_worktree_path(&self.root, "owner/app", stamp);
        let branch = session_branch(stamp);
        worktree::create(&self.copy, &path, &branch, "dev", false).unwrap();
        (path, branch)
    }

    fn place(&self) -> Place<'_> {
        Place {
            root: &self.root,
            base: "dev",
        }
    }

    fn tree(&self, path: &Path) -> SessionTree {
        sessions::find(&self.copy, path, &self.place()).unwrap()
    }

    fn has_branch(&self, branch: &str) -> bool {
        !git(
            &self.copy,
            &["branch", "--list", "--format=%(refname:short)", branch],
        )
        .trim()
        .is_empty()
    }

    /// The working copy's own state: branches, HEAD, index and files.
    fn copy_state(&self) -> (String, String, String) {
        (
            git(
                &self.copy,
                &[
                    "for-each-ref",
                    "--format=%(refname) %(objectname)",
                    "refs/heads/dev",
                    "refs/heads/feature/",
                ],
            ),
            git(&self.copy, &["symbolic-ref", "HEAD"]),
            git(&self.copy, &["status", "--porcelain"]),
        )
    }
}

#[test]
fn a_clean_session_worktree_goes_when_its_session_ends() {
    let w = world();
    let (path, branch) = w.session("20261119-090000");
    let before = w.copy_state();
    let settled = sessions::settle(&w.tree(&path), &w.root, false).unwrap();
    assert_eq!(settled, Settled::Removed);
    assert!(!path.exists(), "the worktree folder is gone");
    assert!(!w.has_branch(&branch), "the local branch is gone");
    assert!(sessions::find(&w.copy, &path, &w.place()).is_none());
    assert_eq!(w.copy_state(), before, "the working copy is untouched");
}

#[test]
fn a_pushed_session_goes_and_its_remote_branch_stays() {
    let w = world();
    let (path, branch) = w.session("20261119-090500");
    commit(&path, "done.txt", "done\n");
    // Pushed under another name (as "Push as a branch" or a backup would); any `origin/*` counts.
    git(&path, &["push", "-q", "origin", "HEAD:pushed/session-work"]);
    let tree = w.tree(&path);
    assert_eq!(tree.facts.unique_commits, 0);
    assert_eq!(
        sessions::settle(&tree, &w.root, false).unwrap(),
        Settled::Removed
    );
    assert!(!path.exists() && !w.has_branch(&branch));
    let remote = git(
        &w.copy,
        &["ls-remote", "--heads", "origin", "pushed/session-work"],
    );
    assert!(
        !remote.trim().is_empty(),
        "the remote branch is never touched"
    );
}

#[test]
fn session_work_is_kept_and_reported() {
    let w = world();
    // Uncommitted change of a tracked file.
    let (changed, _) = w.session("20261119-091000");
    std::fs::write(changed.join("README"), "edited\n").unwrap();
    // A new, untracked file.
    let (untracked, _) = w.session("20261119-091100");
    std::fs::write(untracked.join("new.txt"), "new\n").unwrap();
    // A commit no remote branch has.
    let (unpushed, unpushed_branch) = w.session("20261119-091200");
    commit(&unpushed, "work.txt", "work\n");
    for path in [&changed, &untracked, &unpushed] {
        let tree = w.tree(path);
        match sessions::settle(&tree, &w.root, false).unwrap() {
            Settled::Kept(kept) => assert_eq!(kept.path, *path),
            other => panic!("{} not kept: {other:?}", path.display()),
        }
        assert!(path.exists(), "{} stays", path.display());
    }
    assert!(w.tree(&changed).facts.dirty && w.tree(&untracked).facts.dirty);
    assert_eq!(w.tree(&unpushed).facts.unique_commits, 1);
    assert!(w.has_branch(&unpushed_branch));

    // The person decides to discard: then it goes, work and all.
    sessions::discard(&w.tree(&unpushed), &w.root).unwrap();
    assert!(!unpushed.exists() && !w.has_branch(&unpushed_branch));
}

#[test]
fn a_running_session_is_untouched() {
    let w = world();
    let (path, branch) = w.session("20261119-092000");
    let tree = w.tree(&path);
    assert!(
        !tree.facts.would_lose_work(),
        "clean, so only `running` keeps it"
    );
    assert_eq!(
        sessions::settle(&tree, &w.root, true).unwrap(),
        Settled::Running
    );
    assert!(path.exists() && w.has_branch(&branch));
}

#[test]
fn unknown_facts_are_kept() {
    let w = world();
    // Detached: commits cannot be told apart from the base.
    let (detached, _) = w.session("20261119-093000");
    git(&detached, &["checkout", "-q", "--detach"]);
    let tree = w.tree(&detached);
    assert!(tree.branch.is_none() && !tree.facts.known);
    assert!(matches!(
        sessions::settle(&tree, &w.root, false).unwrap(),
        Settled::Kept(_)
    ));
    // A base git cannot resolve, also the one the worktree recorded at creation.
    let (path, branch) = w.session("20261119-093100");
    git(
        &w.copy,
        &[
            "config",
            "--local",
            &format!("branch.{branch}.gitoodo-base"),
            "no-such-base",
        ],
    );
    let place = Place {
        root: &w.root,
        base: "no-such-base",
    };
    let tree = sessions::find(&w.copy, &path, &place).unwrap();
    assert!(!tree.facts.known);
    assert!(matches!(
        sessions::settle(&tree, &w.root, false).unwrap(),
        Settled::Kept(_)
    ));
    assert!(detached.exists() && path.exists());
}

#[test]
fn a_valid_recorded_base_takes_precedence() {
    let w = world();
    let (path, _) = w.session("20261119-093200");
    let place = Place {
        base: "no-such-base",
        ..w.place()
    };
    let tree = sessions::find(&w.copy, &path, &place).unwrap();
    assert!(tree.facts.known, "the recorded dev base resolves");
    assert_eq!(
        sessions::settle(&tree, &w.root, false).unwrap(),
        Settled::Removed
    );
}

#[test]
fn the_guard_never_removes_the_working_copy_or_anything_outside_the_root() {
    let w = world();
    let (path, _) = w.session("20261119-094000");
    let tree = w.tree(&path);
    // The working copy itself (a session in the working copy has no worktree of its own).
    let copy = SessionTree {
        path: w.copy.clone(),
        ..tree.clone()
    };
    assert!(sessions::discard(&copy, &w.root).is_err());
    // A session worktree outside the configured root.
    let elsewhere = w.copy.parent().unwrap().join("app/session-20261119-094100");
    worktree::create(
        &w.copy,
        &elsewhere,
        "agent-session/20261119-094100",
        "dev",
        false,
    )
    .unwrap();
    let outside = SessionTree {
        path: elsewhere.clone(),
        branch: Some("agent-session/20261119-094100".into()),
        ..tree.clone()
    };
    assert!(sessions::discard(&outside, &w.root).is_err());
    // A session folder whose worktree was switched to another branch.
    git(&path, &["checkout", "-q", "-b", "feature/mine"]);
    assert!(sessions::discard(&tree, &w.root).is_err());
    assert!(w.copy.exists() && elsewhere.exists() && path.exists());
}

#[test]
fn the_startup_pass_removes_clean_leftovers_and_reports_the_rest() {
    let w = world();
    let before = w.copy_state();
    let (clean, clean_branch) = w.session("20261119-095000");
    let (work, _) = w.session("20261119-095100");
    std::fs::write(work.join("draft.txt"), "draft\n").unwrap();
    let (running, running_branch) = w.session("20261119-095200");
    // A crash leftover whose folder was deleted by hand: its branch holds nothing, so it goes.
    let (gone, gone_branch) = w.session("20261119-095300");
    std::fs::remove_dir_all(&gone).unwrap();
    // An issue worktree of the dispatcher is not a session worktree.
    let issue = worktree::worktree_path(&w.root, "owner/app", 7);
    worktree::create(&w.copy, &issue, "gitoodo/7-task", "dev", false).unwrap();

    let busy = running.clone();
    let out = sessions::pass(std::slice::from_ref(&w.copy), &w.place(), &|p| p == busy);
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    assert_eq!(out.removed.len(), 2, "{:?}", out.removed);
    assert!(out.removed.contains(&clean) && out.removed.contains(&gone));
    assert_eq!(out.kept.len(), 1);
    assert_eq!(out.kept[0].path, work);
    assert!(out.kept[0].facts.dirty);
    assert!(!clean.exists() && !w.has_branch(&clean_branch) && !w.has_branch(&gone_branch));
    assert!(work.exists() && running.exists() && w.has_branch(&running_branch));
    assert!(issue.exists() && w.has_branch("gitoodo/7-task"));
    assert_eq!(w.copy_state(), before, "the working copy is untouched");

    // A second pass changes nothing and reports the same.
    let again = sessions::pass(std::slice::from_ref(&w.copy), &w.place(), &|p| p == busy);
    assert!(again.removed.is_empty());
    assert_eq!(again.kept.len(), 1);
}

#[test]
fn ending_a_session_settles_only_its_own_worktree() {
    use gitoodo_core::agent_session::Workspace;
    use gitoodo_core::own_session::{self, OwnSession};
    let w = world();
    let before = w.copy_state();
    let record = |workspace, cwd: &Path, branch: Option<String>| OwnSession {
        version: own_session::RECORD_VERSION,
        id: "w-0123456789ab".into(),
        account: "acc".into(),
        repo: "owner/app".into(),
        agent: None,
        workspace,
        cwd: cwd.to_path_buf(),
        copy: w.copy.clone(),
        branch,
        issue: None,
        started_at: 0,
        socket: w.root.join("w-0123456789ab.sock"),
        kept: false,
        terminal: false,
        release: None,
        host_pid: None,
        host_started: None,
        agent_pid: None,
        agent_started: None,
    };
    // A session in the working copy: nothing to clean, and the copy stays as it is.
    std::fs::write(w.copy.join("notes.txt"), "mine\n").unwrap();
    let in_copy = record(Workspace::LocalCopy, &w.copy, None);
    assert!(own_session::worktree_of(&in_copy, &w.root).is_none());
    assert_eq!(
        own_session::settle_worktree(&in_copy, &w.root).unwrap(),
        Settled::Removed
    );
    assert!(w.copy.join("notes.txt").exists());
    std::fs::remove_file(w.copy.join("notes.txt")).unwrap();
    assert_eq!(w.copy_state(), before);

    // A clean worktree session goes; one with work stays.
    let (clean, clean_branch) = w.session("20261119-100000");
    let ended = record(Workspace::Worktree, &clean, Some(clean_branch.clone()));
    assert_eq!(
        own_session::settle_worktree(&ended, &w.root).unwrap(),
        Settled::Removed
    );
    assert!(!clean.exists() && !w.has_branch(&clean_branch));
    let (work, work_branch) = w.session("20261119-100100");
    commit(&work, "work.txt", "work\n");
    let ended = record(Workspace::Worktree, &work, Some(work_branch));
    assert!(matches!(
        own_session::settle_worktree(&ended, &w.root).unwrap(),
        Settled::Kept(_)
    ));
    assert!(work.exists());

    // A session folder git does not know (its registration is gone): unknown, so it stays.
    let stray = w.root.join("app/session-20261119-100200");
    std::fs::create_dir_all(&stray).unwrap();
    std::fs::write(stray.join("left.txt"), "?").unwrap();
    let ended = record(
        Workspace::Worktree,
        &stray,
        Some("agent-session/20261119-100200".into()),
    );
    match own_session::settle_worktree(&ended, &w.root).unwrap() {
        Settled::Kept(tree) => assert!(!tree.facts.known),
        other => panic!("not kept: {other:?}"),
    }
    assert!(stray.join("left.txt").exists());
}

#[test]
fn a_session_worktree_switched_to_another_branch_is_read_and_cleaned_without_that_branch() {
    use gitoodo_core::agent_session::Workspace;
    use gitoodo_core::own_session::{self, OwnSession};
    let w = world();
    let record = |cwd: &Path, branch: &str| OwnSession {
        version: own_session::RECORD_VERSION,
        id: "w-0123456789ab".into(),
        account: "acc".into(),
        repo: "owner/app".into(),
        agent: None,
        workspace: Workspace::Worktree,
        cwd: cwd.to_path_buf(),
        copy: w.copy.clone(),
        branch: Some(branch.to_owned()),
        issue: None,
        started_at: 0,
        socket: w.root.join("w-0123456789ab.sock"),
        kept: false,
        terminal: false,
        release: None,
        host_pid: None,
        host_started: None,
        agent_pid: None,
        agent_started: None,
    };

    // The agent switched to a new branch and deleted the session's: nothing unpushed, so the
    // folder goes when the session ends, and the agent's branch stays.
    let (clean, clean_branch) = w.session("20261121-123800");
    git(&clean, &["checkout", "-q", "-b", "test/clean"]);
    git(&w.copy, &["branch", "-D", &clean_branch]);
    let ended = record(&clean, &clean_branch);
    let tree = own_session::worktree_of(&ended, &w.root).unwrap();
    assert!(tree.switched && tree.facts.known, "{tree:?}");
    assert_eq!(tree.branch.as_deref(), Some("test/clean"));
    assert_eq!(
        own_session::settle_worktree(&ended, &w.root).unwrap(),
        Settled::Removed
    );
    assert!(!clean.exists() && w.has_branch("test/clean"));

    // With a commit of its own on the other branch it stays; discarding removes the folder, but
    // neither the other branch with its commit nor the session branch it came from.
    let (work, work_branch) = w.session("20261121-123900");
    git(&work, &["checkout", "-q", "-b", "test/work"]);
    commit(&work, "work.txt", "work\n");
    let ended = record(&work, &work_branch);
    let Settled::Kept(tree) = own_session::settle_worktree(&ended, &w.root).unwrap() else {
        panic!("not kept");
    };
    assert!(tree.switched && tree.facts.known && tree.facts.unique_commits == 1);
    sessions::discard(&tree, &w.root).unwrap();
    assert!(!work.exists());
    assert!(w.has_branch("test/work") && w.has_branch(&work_branch));
}

/// A removal that stopped half way: git deleted the tracked files and the folder's link and no
/// longer lists the worktree, but a program kept writing into the folder, so it stayed with
/// untracked files only.
fn half_removed(w: &World, path: &Path, branch: &str) {
    commit(path, "work.txt", "work\n");
    git(
        path,
        &[
            "push",
            "-q",
            "--no-verify",
            "origin",
            &format!("{branch}:feat/kept"),
        ],
    );
    git(&w.copy, &["fetch", "-q", "origin"]);
    std::fs::create_dir_all(path.join(".preview")).unwrap();
    std::fs::write(path.join(".preview/api.log"), "still writing\n").unwrap();
    for file in ["README", "work.txt", ".git"] {
        std::fs::remove_file(path.join(file)).unwrap();
    }
    git(&w.copy, &["worktree", "prune"]);
    assert!(
        !git(&w.copy, &["worktree", "list"]).contains(&*path.to_string_lossy()),
        "git no longer lists the worktree"
    );
}

#[test]
fn a_half_removed_session_folder_is_read_from_its_branch_and_can_be_discarded() {
    let w = world();
    let (path, branch) = w.session("20261124-164532");
    let state = tempfile::tempdir().unwrap();
    let record = gitoodo_core::own_session::leftover_record(
        "s1",
        "acc",
        "owner/app",
        &w.tree(&path),
        state.path(),
        0,
    );
    half_removed(&w, &path, &branch);

    let tree = gitoodo_core::own_session::worktree_of(&record, &w.root).unwrap();
    assert!(tree.leftover, "the folder is known as a leftover");
    assert!(
        tree.facts.known,
        "its branch's facts are read from the checkout"
    );
    assert_eq!(
        tree.facts.unique_commits, 0,
        "the work is on a remote branch"
    );
    assert!(tree.facts.dirty, "its untracked files would be lost");
    assert_eq!(
        sessions::settle(&tree, &w.root, false).unwrap(),
        Settled::Kept(tree.clone()),
        "files only the folder has stay until the person decides"
    );

    sessions::discard(&tree, &w.root).unwrap();
    assert!(!path.exists(), "the leftover folder is gone");
    assert!(!w.has_branch(&branch), "the local session branch is gone");
    assert!(
        !git(&w.copy, &["ls-remote", "origin", "feat/kept"]).is_empty(),
        "the remote branch stays"
    );
}

#[test]
fn a_leftover_that_links_to_a_repository_again_is_left_alone() {
    let w = world();
    let (path, branch) = w.session("20261124-170000");
    let state = tempfile::tempdir().unwrap();
    let record = gitoodo_core::own_session::leftover_record(
        "s2",
        "acc",
        "owner/app",
        &w.tree(&path),
        state.path(),
        0,
    );
    half_removed(&w, &path, &branch);
    let tree = gitoodo_core::own_session::worktree_of(&record, &w.root).unwrap();
    // Something made the folder a repository again before the person chose.
    git(&path, &["init", "-q"]);
    assert!(sessions::discard(&tree, &w.root).is_err());
    assert!(
        path.join(".preview/api.log").exists(),
        "nothing was deleted"
    );
    assert!(
        sessions::leftover(&w.copy, &path, Some(&branch), &w.place()).is_none(),
        "a folder with its own repository is no leftover"
    );
}
