//! Repo hygiene end to end (#771) with a temp bare repo and a temp "user checkout": workers are
//! killed mid-run and their leases lost (crash, reset), then a reconcile round cleans up or
//! reports every leftover, and the user's own branches, stash, index and files stay untouched.

#![cfg(unix)]
#![expect(
    clippy::unwrap_used,
    reason = "test helpers outside #[test] functions are not covered by clippy.toml"
)]

use gitoodo_core::hygiene::apply::{Guard, backup_name, commit_orphan};
use gitoodo_core::hygiene::engine::{
    Order, carry_out, collect, discard, execute, input_for, leftover,
};
use gitoodo_core::hygiene::marker::{self, Marker};
use gitoodo_core::hygiene::plan::{Action, IssueState, Why, decide};
use gitoodo_core::hygiene::scan::{Found, Options};
use gitoodo_core::hygiene::sessions::{self, Place};
use gitoodo_core::hygiene::status::Blocked;
use gitoodo_core::orchestration::dispatch::lease::{LeaseStore, WorktreeLease};
use gitoodo_core::orchestration::dispatch::worktree;
use gitoodo_core::secrets::Token;
use gitoodo_core::worker_pr::push_ref;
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
    origin: PathBuf,
    /// Stands for the user's own checkout (#755).
    user: PathBuf,
    /// A second clone that merges like the forge does.
    forge: PathBuf,
    root: PathBuf,
    /// The target branch of the user's checkout (#2712).
    bases: std::collections::BTreeMap<PathBuf, String>,
}

fn world() -> World {
    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path().canonicalize().unwrap();
    let origin = base.join("origin.git");
    let user = base.join("projects/app");
    let forge = base.join("forge");
    let root = base.join("worktrees");
    std::fs::create_dir_all(&origin).unwrap();
    git(&origin, &["init", "-q", "--bare", "-b", "dev"]);
    git(
        &base,
        &[
            "clone",
            "-q",
            &origin.to_string_lossy(),
            &forge.to_string_lossy(),
        ],
    );
    commit(&forge, "README", "hello\n");
    git(&forge, &["push", "-q", "origin", "HEAD:dev"]);
    git(
        &base,
        &[
            "clone",
            "-q",
            &origin.to_string_lossy(),
            &user.to_string_lossy(),
        ],
    );
    let bases = std::collections::BTreeMap::from([(user.clone(), "dev".to_owned())]);
    World {
        _tmp: tmp,
        origin,
        user,
        forge,
        root,
        bases,
    }
}

impl World {
    /// A worktree as the dispatcher makes it: cut from `origin/dev`, then marked.
    fn worktree(&self, n: u64) -> (PathBuf, String) {
        let path = worktree::worktree_path(&self.root, "owner/app", n);
        let branch = worktree::branch_name("gitoodo", n, "task");
        worktree::create(&self.user, &path, &branch, "dev", true).unwrap();
        marker::write(
            &path,
            &Marker {
                issue: format!("acc/owner/app#{n}"),
                branch: branch.clone(),
                created_at: 1,
                host: "local".into(),
            },
        )
        .unwrap();
        (path, branch)
    }

    /// The forge squash-merges `branch` into dev and deletes the remote branch.
    fn squash_merge(&self, branch: &str) {
        git(&self.forge, &["fetch", "-q", "origin"]);
        git(&self.forge, &["checkout", "-q", "dev"]);
        git(&self.forge, &["reset", "-q", "--hard", "origin/dev"]);
        git(
            &self.forge,
            &["merge", "-q", "--squash", &format!("origin/{branch}")],
        );
        git(&self.forge, &["commit", "-q", "-m", "squash"]);
        git(
            &self.forge,
            &["push", "-q", "origin", "dev", &format!(":{branch}")],
        );
    }

    fn opts(&self) -> Options<'_> {
        Options {
            root: &self.root,
            prefix: "gitoodo",
            bases: &self.bases,
        }
    }
}

/// The user's own state: branches, stash, staged and unstaged changes, current branch.
fn user_state(user: &Path) -> (String, String, String, String, String, String) {
    (
        git(
            user,
            &[
                "for-each-ref",
                "--format=%(refname) %(objectname)",
                "refs/heads/",
                "refs/stash",
            ],
        )
        .lines()
        // Gitoodo's branches: issue branches and those of session worktrees (#991).
        .filter(|l| {
            !l.starts_with("refs/heads/gitoodo/") && !l.starts_with("refs/heads/agent-session/")
        })
        .collect::<Vec<_>>()
        .join("\n"),
        git(user, &["stash", "list"]),
        git(user, &["diff", "--cached"]),
        git(user, &["diff"]),
        git(user, &["symbolic-ref", "HEAD"]),
        std::fs::read_to_string(user.join("notes.txt")).unwrap(),
    )
}

fn issue_of(found: &Found) -> Option<u64> {
    found
        .marker
        .as_ref()
        .and_then(|m| m.issue.rsplit_once('#'))
        .and_then(|(_, n)| n.parse().ok())
        .or_else(|| {
            found
                .branch
                .as_deref()
                .and_then(|b| gitoodo_core::hygiene::issue_number(b, "gitoodo"))
        })
}

/// The user's own work in their checkout: a branch, a stash, staged and unstaged changes.
fn user_work(user: &Path) {
    git(user, &["checkout", "-q", "-b", "feature/mine"]);
    commit(user, "mine.txt", "mine\n");
    std::fs::write(user.join("notes.txt"), "stashed\n").unwrap();
    git(user, &["add", "notes.txt"]);
    git(
        user,
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@e",
            "stash",
            "push",
            "-q",
            "-m",
            "user stash",
        ],
    );
    std::fs::write(user.join("mine.txt"), "staged\n").unwrap();
    git(user, &["add", "mine.txt"]);
    std::fs::write(user.join("notes.txt"), "dirty, not staged\n").unwrap();
}

/// The crash: dispatcher and worker die, the leases go with the restart.
fn crash(wt2: &Path, mut worker: std::process::Child) -> (tempfile::TempDir, PathBuf) {
    let state = tempfile::tempdir().unwrap();
    let leases = state.path().join("leases.json");
    let mut store = LeaseStore::default();
    store
        .acquire(
            WorktreeLease {
                work: "acc/owner/app#2".into(),
                host: "local".into(),
                worker: "w".into(),
                branch: "gitoodo/2-task".into(),
                worktree: wt2.display().to_string(),
                acquired_at: 0,
                renewed_at: 0,
                expires_at: 0,
                run_id: String::new(),
                owner: None,
            },
            1,
            60,
            60,
        )
        .unwrap();
    store.save(&leases).unwrap();
    worker.kill().unwrap();
    worker.wait().unwrap();
    let mut store = LeaseStore::load(&leases).unwrap();
    let _ = store.release("acc/owner/app#2", None);
    store.save(&leases).unwrap();
    (state, leases)
}

/// The session pass after the restart (#991): a running session stays whatever it holds, a
/// session with work stays and is reported, an ended clean one goes; issue worktrees and the
/// user's checkout are not its business.
fn session_pass(root: &Path, user: &Path, session: &Path, session_work: &Path, issue: &[&Path]) {
    let place = Place { root, base: "dev" };
    let user = user.to_path_buf();
    let pass = sessions::pass(std::slice::from_ref(&user), &place, &|p| p == session);
    assert!(pass.errors.is_empty(), "{:?}", pass.errors);
    assert!(pass.removed.is_empty(), "the running session stays");
    assert_eq!(pass.kept.len(), 1);
    assert_eq!(pass.kept[0].path, session_work);
    let pass = sessions::pass(std::slice::from_ref(&user), &place, &|_| false);
    assert_eq!(
        pass.removed,
        vec![session.to_path_buf()],
        "the ended clean session goes"
    );
    assert!(!session.exists() && session_work.exists());
    assert!(
        issue.iter().all(|p| p.exists()),
        "issue leftovers stay for the issue round"
    );
}

#[test]
fn merged_pull_confirms_only_the_squashed_tip_with_a_stale_base() {
    use gitoodo_core::forge::branches::{BranchPull, PullOpen};
    use gitoodo_core::hygiene::scan::{facts, facts_with_pulls};
    let w = world();
    let (wt, branch) = w.worktree(1);
    commit(&wt, "one.txt", "1");
    git(&wt, &["push", "-q", "origin", &branch]);
    w.squash_merge(&branch);
    let pulls = [BranchPull {
        branch: branch.clone(),
        number: 2,
        url: String::new(),
        state: PullOpen::Merged,
        head: Some(git(&wt, &["rev-parse", "HEAD"]).trim().into()),
        base: Some("dev".into()),
    }];
    git(
        &w.user,
        &["update-ref", "-d", &format!("refs/remotes/origin/{branch}")],
    );
    assert!(facts(&w.user, Some(&wt), Some(&branch), "dev").would_lose_work());
    let checked = |base| facts_with_pulls(&w.user, Some(&wt), &branch, base, &pulls);
    assert!(checked("dev").merged());
    assert!(!checked("dev").would_lose_work());
    std::fs::write(wt.join("later.txt"), "2").unwrap();
    assert!(checked("dev").would_lose_work());
    commit(&wt, "later.txt", "2");
    assert!(checked("dev").would_lose_work());
}

#[test]
fn crash_restart_cleans_or_reports_and_the_user_checkout_stays_untouched() {
    let w = world();
    let user = &w.user;
    user_work(user);
    // The user's own agent-session worktrees below the root are not issue worktrees: the issue
    // round leaves them alone, the session pass (#991) cleans them up by its own rules.
    let session = w.root.join("app/session-1");
    worktree::create(user, &session, "agent-session/1", "dev", false).unwrap();
    let session_work = w.root.join("app/session-2");
    worktree::create(user, &session_work, "agent-session/2", "dev", false).unwrap();
    std::fs::write(session_work.join("draft.txt"), "the user's draft\n").unwrap();
    let before = user_state(user);

    // #1: delivered and squash-merged on the forge.
    let (wt1, b1) = w.worktree(1);
    commit(&wt1, "one.txt", "1\n");
    git(&wt1, &["push", "-q", "origin", &format!("HEAD:{b1}")]);
    w.squash_merge(&b1);
    // #2: committed, never pushed, issue open: a worker killed mid-run.
    let (wt2, _) = w.worktree(2);
    commit(&wt2, "two.txt", "2\n");
    let worker = Command::new("sleep")
        .arg("30")
        .current_dir(&wt2)
        .spawn()
        .unwrap();
    // #3: started, nothing done yet, issue open.
    let (_wt3, _) = w.worktree(3);
    // #4: uncommitted files, issue closed.
    let (wt4, _) = w.worktree(4);
    std::fs::write(wt4.join("draft.txt"), "draft\n").unwrap();
    // #5: folder deleted by hand (reset), branch pushed, issue closed.
    let (wt5, b5) = w.worktree(5);
    commit(&wt5, "five.txt", "5\n");
    git(&wt5, &["push", "-q", "origin", &format!("HEAD:{b5}")]);
    std::fs::remove_dir_all(&wt5).unwrap();
    // #6: a branch without worktree whose pull request was merged.
    let (wt6, b6) = w.worktree(6);
    commit(&wt6, "six.txt", "6\n");
    git(&wt6, &["push", "-q", "origin", &format!("HEAD:{b6}")]);
    git(
        user,
        &["worktree", "remove", "--force", &wt6.to_string_lossy()],
    );
    w.squash_merge(&b6);
    // An orphan folder below the root, and the user's own agent-session worktree.
    std::fs::create_dir_all(w.root.join("app/99")).unwrap();
    std::fs::write(w.root.join("app/99/left.txt"), "?").unwrap();
    // And one that holds nothing but build output: it goes by itself.
    std::fs::create_dir_all(w.root.join("app/98/target/debug")).unwrap();
    std::fs::write(w.root.join("app/98/target/debug/app"), "bin").unwrap();

    let (_state, leases) = crash(&wt2, worker);

    // Restart: the forge moved on, a reconcile round runs with what the forge says.
    git(user, &["fetch", "-q", "origin"]);
    let closed = [1, 4, 5, 6];
    let round = |w: &World| {
        let (found, errors) = collect(std::slice::from_ref(&w.user), &w.opts());
        assert!(errors.is_empty(), "{errors:?}");
        let store = LeaseStore::load(&leases).unwrap();
        let items = found
            .into_iter()
            .map(|f| {
                let issue = match issue_of(&f) {
                    Some(n) if closed.contains(&n) => IssueState::Closed,
                    Some(_) => IssueState::Open,
                    None => IssueState::Unknown,
                };
                let held = issue_of(&f)
                    .is_some_and(|n| store.get(&format!("acc/owner/app#{n}")).is_some());
                let input = input_for(&f, held, false, issue);
                (f, input)
            })
            .collect();
        let guard = Guard {
            root: &w.root,
            prefix: "gitoodo",
        };
        execute(items, &guard, &|_| true)
    };
    let out = round(&w);
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    let why = |list: &[(Found, Why)], n: u64| {
        list.iter()
            .find(|(f, _)| issue_of(f) == Some(n))
            .map(|(_, why)| *why)
    };
    assert_eq!(why(&out.removed, 1), Some(Why::Merged), "squash-merged");
    assert_eq!(why(&out.reports, 2), Some(Why::Unsaved), "unpushed commits");
    // Nothing done yet (#1813): a fresh branch is not merged; without a lease and with the
    // issue open (not in progress) it is abandoned, and its branch stays for a new attempt.
    assert_eq!(
        why(&out.removed, 3),
        Some(Why::Abandoned),
        "nothing done yet"
    );
    assert_eq!(
        why(&out.reports, 4),
        Some(Why::Unsaved),
        "uncommitted files"
    );
    assert_eq!(why(&out.removed, 5), Some(Why::Missing), "folder gone");
    assert_eq!(
        why(&out.removed, 6),
        Some(Why::Merged),
        "branch only, merged"
    );
    assert!(out.reports.iter().any(|(f, why)| f.orphan
        && *why == Why::Orphan
        && f.contents.is_some_and(|c| c.unsaved == 1)));
    assert!(
        out.removed
            .iter()
            .any(|(f, why)| f.orphan && *why == Why::Orphan),
        "the build-output-only orphan goes"
    );
    assert!(!w.root.join("app/98").exists());

    let branches = git(
        user,
        &[
            "for-each-ref",
            "--format=%(refname:short)",
            "refs/heads/gitoodo/",
        ],
    );
    assert_eq!(
        branches.lines().collect::<Vec<_>>(),
        vec!["gitoodo/2-task", "gitoodo/3-task", "gitoodo/4-task"],
        "only the reported branches and the abandoned one's are left"
    );
    assert!(wt2.exists() && wt4.exists() && !wt1.exists());
    assert!(
        session.exists() && session_work.exists(),
        "the issue round never touches session worktrees"
    );
    assert_eq!(user_state(user), before, "the user's checkout is untouched");

    session_pass(&w.root, user, &session, &session_work, &[&wt2, &wt4]);
    assert_eq!(user_state(user), before, "the user's checkout is untouched");

    // A second round changes nothing and reports the same.
    let again = round(&w);
    assert!(again.removed.is_empty(), "{:?}", again.removed);
    assert_eq!(again.reports.len(), 3);

    // "Verwerfen" on #2 and the orphan.
    for (found, _) in &again.reports {
        if issue_of(found) == Some(2) || found.orphan {
            discard(
                found,
                &Guard {
                    root: &w.root,
                    prefix: "gitoodo",
                },
            )
            .unwrap();
        }
    }
    assert!(!wt2.exists() && !w.root.join("app/99").exists());
    assert_eq!(user_state(user), before, "still untouched");
    satellite_orders(&w, &wt4);
    assert_eq!(user_state(user), before, "still untouched");
    let _ = &w.origin;
}

/// A satellite carries out the main host's orders on a fresh scan; a busy worktree is skipped.
fn satellite_orders(w: &World, wt4: &Path) {
    let guard = Guard {
        root: &w.root,
        prefix: "gitoodo",
    };
    let (found, _) = collect(std::slice::from_ref(&w.user), &w.opts());
    let id = found
        .iter()
        .find(|f| issue_of(f) == Some(4))
        .map(Found::id)
        .unwrap();
    let orders = [
        Order::Discard { id: id.clone() },
        Order::Discard { id: "gone".into() },
    ];
    assert!(carry_out(&found, &orders, &guard, &|_| true).is_empty());
    assert!(wt4.exists(), "a worker runs there");
    assert!(carry_out(&found, &orders, &guard, &|_| false).is_empty());
    assert!(!wt4.exists());
}

/// An orphan folder with files saved nowhere is saved like an ended worker's worktree: its files
/// go on a branch of the checkout its broken git link names, out as a backup branch, then the
/// folder and that branch go. One that was never a git folder stays, and says why.
#[tokio::test]
async fn an_orphan_with_unsaved_files_is_backed_up_and_removed_one_without_git_says_why() {
    let w = world();
    let (wt, _) = w.worktree(31);
    std::fs::write(wt.join("notes.md"), "only here\n").unwrap();
    std::fs::write(wt.join("README"), "changed\n").unwrap();
    std::fs::write(wt.join(".env"), "ignored, but the user's\n").unwrap();
    std::fs::create_dir_all(wt.join("target/debug")).unwrap();
    std::fs::write(wt.join("target/debug/app"), "bin").unwrap();
    // The checkout forgot the worktree: its git link is broken, the folder an orphan.
    std::fs::remove_dir_all(w.user.join(".git/worktrees/31")).unwrap();
    std::fs::create_dir_all(w.root.join("app/77")).unwrap();
    std::fs::write(w.root.join("app/77/draft.txt"), "never in git").unwrap();
    std::fs::write(w.user.join("notes.txt"), "mine\n").unwrap();
    let before = user_state(&w.user);

    let (found, errors) = collect(std::slice::from_ref(&w.user), &w.opts());
    assert!(errors.is_empty(), "{errors:?}");
    let orphan = found
        .iter()
        .find(|f| f.path.as_deref() == Some(wt.as_path()))
        .unwrap();
    assert!(orphan.orphan);
    assert_eq!(orphan.checkout, w.user, "named by its broken git link");
    assert_eq!(orphan.contents.unwrap().unsaved, 3, "notes, README, .env");
    let input = input_for(orphan, false, false, IssueState::Open);
    assert_eq!(decide(&input), (Action::Report, Why::Orphan));
    let backed = leftover(orphan, "local", Why::Orphan, Some("acc/owner/app#31"), 0);
    assert!(backed.can_backup && backed.blocked.is_none());

    let never_git = found
        .iter()
        .find(|f| f.path.as_deref() == Some(w.root.join("app/77").as_path()))
        .unwrap();
    let stays = leftover(never_git, "local", Why::Orphan, None, 0);
    assert!(!stays.can_backup);
    assert_eq!(stays.blocked, Some(Blocked::NotGit));

    // The backup, as the dispatcher runs it after an hour.
    let guard = Guard {
        root: &w.root,
        prefix: "gitoodo",
    };
    let branch = commit_orphan(&wt, &orphan.checkout, "dev", &guard).unwrap();
    assert_eq!(branch, "gitoodo/31-orphan");
    let backup = backup_name(&branch, "gitoodo", "1");
    let url = format!("file://{}", w.origin.display());
    let token = Token::new("orphan-backup-test-token");
    push_ref(
        &orphan.checkout,
        &url,
        &format!("refs/heads/{branch}"),
        &backup,
        None,
        ("bot", &token, Path::new("/usr/bin/true")),
    )
    .await
    .unwrap();
    let saved = format!("refs/heads/{backup}");
    let files = git(&w.origin, &["ls-tree", "-r", "--name-only", &saved]);
    let files: Vec<&str> = files.lines().collect();
    assert_eq!(
        files,
        [".env", "README", "notes.md"],
        "build output left out"
    );
    assert_eq!(
        git(&w.origin, &["show", &format!("{saved}:README")]),
        "changed\n"
    );
    assert_eq!(
        git(&w.origin, &["rev-parse", &format!("{saved}^")]),
        git(&w.user, &["rev-parse", "origin/dev"]),
        "on top of the base branch"
    );
    discard(orphan, &guard).unwrap();
    assert!(!wt.exists(), "the folder goes once it is saved");
    assert!(
        git(&w.user, &["branch", "--list", &branch]).is_empty(),
        "and the branch its files were committed on"
    );
    assert_eq!(user_state(&w.user), before, "the user's checkout stays");
    assert!(w.root.join("app/77/draft.txt").exists());
}

/// #971: "Remove build output" takes only folders git ignores as a whole, only in Gitoodo's
/// worktrees, never a link's target, a single ignored file or untracked work.
#[test]
fn build_output_goes_only_as_ignored_folders_of_gitoodo_worktrees() {
    let w = world();
    commit(&w.forge, ".gitignore", "target/\nnode_modules/\n*.log\n");
    git(&w.forge, &["push", "-q", "origin", "HEAD:dev"]);
    git(&w.user, &["pull", "-q", "origin", "dev"]);
    let (wt, _) = w.worktree(5);
    std::fs::create_dir_all(wt.join("target/debug")).unwrap();
    std::fs::write(wt.join("target/debug/app"), "x".repeat(100)).unwrap();
    std::fs::create_dir_all(wt.join("web/node_modules/pkg")).unwrap();
    std::fs::write(wt.join("web/node_modules/pkg/index.js"), "x").unwrap();
    std::fs::write(wt.join("build.log"), "kept: a single ignored file").unwrap();
    std::fs::write(wt.join("work.txt"), "kept: untracked work").unwrap();
    let outside = w.user.parent().unwrap().join("precious");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("keep.txt"), "x").unwrap();
    std::fs::create_dir_all(wt.join("deps")).unwrap();
    std::os::unix::fs::symlink(&outside, wt.join("deps/node_modules")).unwrap();
    // The same folders in the user's checkout stay.
    std::fs::create_dir_all(w.user.join("target")).unwrap();
    let guard = Guard {
        root: &w.root,
        prefix: "gitoodo",
    };
    // #970: measuring names the same folders and bytes and removes nothing.
    let measured = gitoodo_core::hygiene::apply::measure_build_output(&wt, &guard).unwrap();
    assert!(wt.join("target/debug/app").exists());
    assert!(gitoodo_core::hygiene::apply::measure_build_output(&w.user, &guard).is_err());
    let (folders, bytes) = gitoodo_core::hygiene::apply::remove_build_output(&wt, &guard).unwrap();
    assert_eq!((folders, bytes), measured);
    assert_eq!(folders, 2);
    assert!(bytes >= 101);
    assert!(!wt.join("target").exists());
    assert!(!wt.join("web/node_modules").exists());
    assert!(wt.join("build.log").exists());
    assert!(wt.join("work.txt").exists());
    assert!(outside.join("keep.txt").exists());
    assert!(w.user.join("target").exists());
    assert!(gitoodo_core::hygiene::apply::remove_build_output(&w.user, &guard).is_err());
}

/// #2533: the remedy for a lasting full disk or build budget removes build output by the same
/// rule: an ignored folder that holds a tracked file (added with `--force`) is no build output
/// and stays whole, tracked files in it and beside it stay, only fully ignored folders go.
#[test]
fn the_remedy_for_a_full_disk_removes_nothing_tracked() {
    let w = world();
    commit(&w.forge, ".gitignore", "target/\ndist/\n");
    std::fs::create_dir_all(w.forge.join("dist")).unwrap();
    std::fs::write(
        w.forge.join("dist/keep.txt"),
        "tracked inside an ignored folder",
    )
    .unwrap();
    git(&w.forge, &["add", "--force", "dist/keep.txt"]);
    git(&w.forge, &["commit", "-qm", "ship dist/keep.txt"]);
    git(&w.forge, &["push", "-q", "origin", "HEAD:dev"]);
    git(&w.user, &["pull", "-q", "origin", "dev"]);
    let (wt, _) = w.worktree(9);
    assert!(wt.join("dist/keep.txt").exists());
    std::fs::write(wt.join("dist/bundle.js"), "x".repeat(50)).unwrap();
    std::fs::create_dir_all(wt.join("target/release")).unwrap();
    std::fs::write(wt.join("target/release/app"), "x".repeat(100)).unwrap();
    let guard = Guard {
        root: &w.root,
        prefix: "gitoodo",
    };
    let (folders, _) = gitoodo_core::hygiene::apply::remove_build_output(&wt, &guard).unwrap();
    assert_eq!(folders, 1, "only target/ goes");
    assert!(!wt.join("target").exists());
    assert_eq!(
        std::fs::read_to_string(wt.join("dist/keep.txt")).unwrap(),
        "tracked inside an ignored folder"
    );
    assert!(
        wt.join("dist/bundle.js").exists(),
        "its folder holds a tracked file"
    );
    assert!(wt.join(".gitignore").exists());
    assert!(
        git(&wt, &["status", "--porcelain"]).is_empty(),
        "no tracked file changed"
    );
}

/// The build output of a running worker whose agent sits idle (clean-up reminders): the folders
/// are named largest first with their size, and the removal stops before the next folder once
/// the agent is no longer idle; tracked and untracked files stay either way.
#[test]
fn build_output_of_an_idle_worker_goes_folder_by_folder_while_it_stays_idle() {
    use gitoodo_core::hygiene::apply::{measure_build_folders, remove_build_output_while};
    let w = world();
    commit(&w.forge, ".gitignore", "target/\ndist/\n");
    git(&w.forge, &["push", "-q", "origin", "HEAD:dev"]);
    git(&w.user, &["pull", "-q", "origin", "dev"]);
    let (wt, _) = w.worktree(6);
    std::fs::create_dir_all(wt.join("target")).unwrap();
    std::fs::write(wt.join("target/big"), "x".repeat(40_000)).unwrap();
    std::fs::create_dir_all(wt.join("dist")).unwrap();
    std::fs::write(wt.join("dist/small"), "x").unwrap();
    std::fs::write(wt.join("work.txt"), "untracked work").unwrap();
    let guard = Guard {
        root: &w.root,
        prefix: "gitoodo",
    };
    let folders = measure_build_folders(&wt, &guard).unwrap();
    let names: Vec<&str> = folders.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, ["target", "dist"], "largest first");
    assert!(folders[0].1 >= 40_000);
    // Not idle any more: nothing goes.
    assert_eq!(
        remove_build_output_while(&wt, &guard, || false, |_| {}).unwrap(),
        (0, 0)
    );
    assert!(wt.join("target/big").exists());
    // Idle for one folder, then busy again: the rest stays.
    let calls = std::cell::Cell::new(0);
    let still = || {
        calls.set(calls.get() + 1);
        calls.get() == 1
    };
    let (n, _) = remove_build_output_while(&wt, &guard, still, |_| {}).unwrap();
    assert_eq!(n, 1);
    assert_eq!(
        u8::from(wt.join("target").exists()) + u8::from(wt.join("dist").exists()),
        1
    );
    assert!(wt.join("work.txt").exists());
    // Never in the user's own checkout.
    assert!(remove_build_output_while(&w.user, &guard, || true, |_| {}).is_err());
}

/// #1813: a worker's fresh branch (cut from the base, no commit yet) is an ancestor of the base,
/// and the satellite's own round, which knows nothing of the forge, removed its worktree as
/// merged while the issue was in progress. A fresh branch is not merged, also after it moved
/// along the base; a branch whose own commit the forge fast-forwarded into the base is.
#[test]
fn a_fresh_branch_without_commits_is_not_cleaned_up_as_merged() {
    let w = world();
    // #7: started, nothing committed yet.
    let (fresh, _) = w.worktree(7);
    // #8: nothing committed, but brought up to date with a newer base.
    let (moved, _) = w.worktree(8);
    // #9: one commit of its own, fast-forwarded into the base by the forge.
    let (merged, b9) = w.worktree(9);
    commit(&merged, "nine.txt", "9\n");
    git(&merged, &["push", "-q", "origin", &format!("HEAD:{b9}")]);
    git(&w.forge, &["fetch", "-q", "origin"]);
    git(&w.forge, &["checkout", "-q", "dev"]);
    git(
        &w.forge,
        &["reset", "-q", "--hard", &format!("origin/{b9}")],
    );
    commit(&w.forge, "later.txt", "later\n");
    git(
        &w.forge,
        &["push", "-q", "origin", "dev", &format!(":{b9}")],
    );
    git(&w.user, &["fetch", "-q", "--prune", "origin"]);
    git(&moved, &["merge", "-q", "--ff-only", "origin/dev"]);

    let (found, errors) = collect(std::slice::from_ref(&w.user), &w.opts());
    assert!(errors.is_empty(), "{errors:?}");
    let of = |path: &Path| {
        found
            .iter()
            .find(|f| f.path.as_deref() == Some(path))
            .cloned()
            .unwrap()
    };
    for path in [&fresh, &moved] {
        let item = of(path);
        assert!(
            item.facts.content_merged,
            "{path:?}: an ancestor of the base"
        );
        assert!(!item.facts.own_commits, "{path:?}");
        assert!(!item.facts.merged(), "{path:?}");
        // The satellite's own round (forge unknown) and an open issue keep it.
        for issue in [IssueState::Unknown, IssueState::Waiting, IssueState::Active] {
            assert_eq!(
                decide(&input_for(&item, false, false, issue)),
                (Action::Keep, Why::InUse),
                "{path:?} {issue:?}"
            );
        }
    }
    let item = of(&merged);
    assert!(item.facts.merged(), "{:?}", item.facts);
    assert_eq!(
        decide(&input_for(&item, false, false, IssueState::Unknown)),
        (
            Action::Remove {
                delete_branch: true
            },
            Why::Merged
        )
    );
    // Taken (in progress, assigned): kept all the same.
    assert_eq!(
        decide(&input_for(&item, false, false, IssueState::Active)),
        (Action::Keep, Why::InUse)
    );

    // The round itself removes only the merged one.
    let items = found
        .into_iter()
        .map(|f| {
            let input = input_for(&f, false, false, IssueState::Unknown);
            (f, input)
        })
        .collect();
    let guard = Guard {
        root: &w.root,
        prefix: "gitoodo",
    };
    let out = execute(items, &guard, &|_| true);
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    assert!(fresh.exists() && moved.exists());
    assert!(!merged.exists());
}

/// #1901, as found on a Windows worker machine: a removal that a locked file stopped halfway
/// took the worktree's `.git` link and left the rest, build output (12 GB) included. Git then
/// forgot the worktree; the folder was an orphan "never in git", kept for the person for good,
/// and nothing ever freed its build output. A working worktree next to it names the checkout:
/// the files on the remote count as saved and the folder goes; one with work of its own is
/// saved as a backup branch. Its build output goes in any case.
#[test]
fn a_worktree_that_lost_its_git_link_halfway_is_cleaned_up_by_itself() {
    let w = world();
    let (half, _) = w.worktree(41);
    let (_running, _) = w.worktree(42);
    std::fs::create_dir_all(half.join("target/debug")).unwrap();
    std::fs::write(half.join("target/debug/app"), vec![0_u8; 4096]).unwrap();
    // The removal stopped after the link: git forgets the worktree on its next prune.
    std::fs::remove_file(half.join(".git")).unwrap();
    git(&w.user, &["worktree", "prune"]);

    let pick = |found: &[Found]| {
        found
            .iter()
            .find(|f| f.path.as_deref() == Some(half.as_path()))
            .cloned()
            .unwrap()
    };
    let (found, errors) = collect(std::slice::from_ref(&w.user), &w.opts());
    assert!(errors.is_empty(), "{errors:?}");
    let orphan = pick(&found);
    assert!(orphan.orphan);
    assert_eq!(orphan.checkout, w.user, "named by the worktree next to it");
    assert_eq!(
        orphan.contents.unwrap().unsaved,
        0,
        "README is on the remote"
    );
    let input = input_for(&orphan, false, false, IssueState::Unknown);
    assert_eq!(
        decide(&input),
        (
            Action::Remove {
                delete_branch: false
            },
            Why::Orphan
        )
    );

    // With work of its own it can be saved, not kept for good.
    std::fs::write(half.join("notes.md"), "only here\n").unwrap();
    let (found, _) = collect(std::slice::from_ref(&w.user), &w.opts());
    let orphan = pick(&found);
    assert_eq!(orphan.contents.unwrap().unsaved, 1);
    let kept = leftover(&orphan, "local", Why::Orphan, Some("acc/owner/app#41"), 0);
    assert!(kept.can_backup && kept.blocked.is_none(), "{kept:?}");

    // Meanwhile its build output goes, its files stay.
    let guard = Guard {
        root: &w.root,
        prefix: "gitoodo",
    };
    let (folders, bytes) =
        gitoodo_core::hygiene::apply::remove_orphan_build_output(&half, &guard).unwrap();
    assert_eq!(folders, 1);
    assert!(bytes >= 4096);
    assert!(!half.join("target").exists());
    assert!(half.join("notes.md").exists());
    let branch = commit_orphan(&half, &orphan.checkout, "dev", &guard).unwrap();
    assert_eq!(branch, "gitoodo/41-orphan");
}
