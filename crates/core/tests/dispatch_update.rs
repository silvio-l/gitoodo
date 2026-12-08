//! Behind-base updates (#383) against local bare repositories: no network, no forge.

#![expect(
    clippy::unwrap_used,
    reason = "test helpers outside #[test] functions are not covered by clippy.toml"
)]

use gitoodo_core::orchestration::dispatch::merge::UpdateKind;
use gitoodo_core::orchestration::dispatch::update::{BranchUpdate, UpdateOutcome, update_branch};
use gitoodo_core::secrets::Token;
use gitoodo_core::worker_pr::WorkerPrError;
use std::path::{Path, PathBuf};
use std::process::Command;

const BRANCH: &str = "gitoodo/7-fix";

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@t"])
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}: {out:?}");
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

fn commit_file(dir: &Path, name: &str, text: &str, message: &str) {
    std::fs::write(dir.join(name), text).unwrap();
    git(dir, &["add", name]);
    git(dir, &["commit", "-m", message]);
}

struct Fixture {
    _tmp: tempfile::TempDir,
    bare: PathBuf,
    url: String,
    /// The worker's worktree, on `BRANCH`, pushed.
    work: PathBuf,
    /// Another clone that moves the base branch.
    other: PathBuf,
}

fn fixture() -> Fixture {
    let tmp = tempfile::tempdir().unwrap();
    let bare = tmp.path().join("remote.git");
    git(
        tmp.path(),
        &["init", "--bare", "-b", "dev", bare.to_str().unwrap()],
    );
    let url = format!("file://{}", bare.display());
    let other = tmp.path().join("other");
    git(tmp.path(), &["clone", &url, other.to_str().unwrap()]);
    git(&other, &["checkout", "-b", "dev"]);
    commit_file(&other, "a.txt", "base\n", "base");
    git(&other, &["push", "origin", "dev"]);
    let work = tmp.path().join("work");
    git(tmp.path(), &["clone", &url, work.to_str().unwrap()]);
    git(&work, &["checkout", "-b", BRANCH]);
    commit_file(&work, "mine.txt", "mine\n", "worker change");
    git(&work, &["push", "origin", BRANCH]);
    Fixture {
        _tmp: tmp,
        bare,
        url,
        work,
        other,
    }
}

fn advance_base(f: &Fixture, name: &str, text: &str) {
    commit_file(&f.other, name, text, "base moves");
    git(&f.other, &["push", "origin", "dev"]);
}

async fn run(
    f: &Fixture,
    kind: UpdateKind,
    expected: &str,
) -> Result<UpdateOutcome, WorkerPrError> {
    let token = Token::new("secret-token");
    update_branch(
        &BranchUpdate {
            dir: &f.work,
            url: &f.url,
            base: "dev",
            branch: BRANCH,
            expected_head: expected,
            kind,
            identity: None,
        },
        ("bot", &token, Path::new("/usr/bin/true")),
    )
    .await
}

fn head(dir: &Path) -> String {
    git(dir, &["rev-parse", "HEAD"])
}

fn remote_head(f: &Fixture) -> String {
    git(&f.bare, &["rev-parse", &format!("refs/heads/{BRANCH}")])
}

fn contains_base(f: &Fixture) -> bool {
    Command::new("git")
        .arg("-C")
        .arg(&f.bare)
        .args(["merge-base", "--is-ancestor", "refs/heads/dev"])
        .arg(format!("refs/heads/{BRANCH}"))
        .status()
        .unwrap()
        .success()
}

fn parents(f: &Fixture) -> usize {
    git(&f.bare, &["rev-list", "--parents", "-n", "1", BRANCH])
        .split_whitespace()
        .count()
        - 1
}

#[tokio::test]
async fn a_behind_branch_is_rebased_for_linear_history_and_pushed_with_a_lease() {
    let f = fixture();
    let old = head(&f.work);
    advance_base(&f, "other.txt", "x\n");
    assert!(!contains_base(&f));

    let got = run(&f, UpdateKind::Rebase, &old).await.unwrap();

    let UpdateOutcome::Updated { head: new } = got else {
        panic!("{got:?}");
    };
    assert_ne!(new, old);
    assert_eq!(remote_head(&f), new);
    assert!(contains_base(&f));
    assert_eq!(
        parents(&f),
        1,
        "linear: the rebased commit, no merge commit"
    );
    // The token never lands in the worktree's git config.
    let config = std::fs::read_to_string(f.work.join(".git/config")).unwrap();
    assert!(!config.contains("secret-token"));
}

#[tokio::test]
async fn squash_and_merge_styles_merge_the_base_in() {
    let f = fixture();
    let old = head(&f.work);
    advance_base(&f, "other.txt", "x\n");

    let got = run(&f, UpdateKind::MergeBase, &old).await.unwrap();

    assert!(matches!(got, UpdateOutcome::Updated { .. }));
    assert!(contains_base(&f));
    assert_eq!(parents(&f), 2, "a merge commit on top of the old head");
    assert!(git(&f.bare, &["rev-list", "--parents", "-n", "1", BRANCH]).contains(&old));
}

#[tokio::test]
async fn a_branch_that_has_the_base_is_left_alone() {
    let f = fixture();
    let old = head(&f.work);
    for kind in [UpdateKind::Rebase, UpdateKind::MergeBase] {
        assert_eq!(run(&f, kind, &old).await.unwrap(), UpdateOutcome::UpToDate);
    }
    assert_eq!(remote_head(&f), old);
}

#[tokio::test]
async fn a_real_conflict_names_the_files_and_changes_nothing() {
    let f = fixture();
    // The worker and the base both rewrite a.txt.
    commit_file(&f.work, "a.txt", "worker\n", "worker edits a");
    git(&f.work, &["push", "origin", BRANCH]);
    let old = head(&f.work);
    advance_base(&f, "a.txt", "base moved\n");

    for kind in [UpdateKind::Rebase, UpdateKind::MergeBase] {
        let got = run(&f, kind, &old).await.unwrap();
        assert_eq!(
            got,
            UpdateOutcome::Conflict {
                files: vec!["a.txt".into()]
            },
            "{kind:?}"
        );
        assert_eq!(head(&f.work), old, "{kind:?}: the update was undone");
        assert!(git(&f.work, &["status", "--porcelain"]).is_empty());
        assert_eq!(remote_head(&f), old);
    }
}

#[tokio::test]
async fn somebody_elses_push_is_never_overwritten() {
    let f = fixture();
    let old = head(&f.work);
    advance_base(&f, "other.txt", "x\n");
    // A second push to the branch lands after the orchestrator read its head.
    let third = f.work.parent().unwrap().join("third");
    git(
        f.work.parent().unwrap(),
        &["clone", &f.url, third.to_str().unwrap()],
    );
    git(&third, &["checkout", BRANCH]);
    commit_file(&third, "late.txt", "late\n", "late push");
    git(&third, &["push", "origin", BRANCH]);
    let theirs = remote_head(&f);

    let err = run(&f, UpdateKind::Rebase, &old).await.unwrap_err();

    assert!(matches!(err, WorkerPrError::Git(_)), "{err:?}");
    assert_eq!(remote_head(&f), theirs);
}

#[tokio::test]
async fn only_the_expected_clean_branch_checkout_is_rewritten() {
    let f = fixture();
    let old = head(&f.work);
    advance_base(&f, "other.txt", "x\n");

    let stale = run(&f, UpdateKind::Rebase, "0".repeat(40).as_str()).await;
    assert!(matches!(stale, Err(WorkerPrError::Invalid(_))));

    std::fs::write(f.work.join("mine.txt"), "dirty\n").unwrap();
    let dirty = run(&f, UpdateKind::Rebase, &old).await;
    assert!(matches!(dirty, Err(WorkerPrError::Invalid(_))));
    git(&f.work, &["checkout", "--", "mine.txt"]);

    git(&f.work, &["checkout", "-b", "other-branch"]);
    let wrong = run(&f, UpdateKind::Rebase, &old).await;
    assert!(matches!(wrong, Err(WorkerPrError::Invalid(_))));
    assert_eq!(remote_head(&f), old);
}

#[tokio::test]
async fn the_base_is_fetched_with_the_account_and_the_token_stays_out_of_everything() {
    use gitoodo_core::worker_pr::{fetch_base, fetch_base_args};
    let f = fixture();
    let token = Token::new("secret-token");
    let creds = ("bot", &token, Path::new("/usr/bin/true"));
    let before = git(&f.work, &["rev-parse", "origin/dev"]);
    advance_base(&f, "later.txt", "x\n");

    fetch_base(&f.work, &f.url, "dev", creds).await.unwrap();

    let after = git(&f.work, &["rev-parse", "origin/dev"]);
    assert_ne!(before, after);
    assert_eq!(after, git(&f.bare, &["rev-parse", "dev"]));
    // Not in the git config, and not in this process's environment (only the git child gets it).
    let config = std::fs::read_to_string(f.work.join(".git/config")).unwrap();
    assert!(!config.contains("secret-token"));
    assert!(std::env::vars().all(|(_, v)| !v.contains("secret-token")));
    assert!(
        fetch_base_args(&f.url, "dev")
            .iter()
            .all(|a| !a.contains("secret-token"))
    );
}

#[tokio::test]
async fn a_failing_fetch_gives_an_error_without_the_token() {
    use gitoodo_core::worker_pr::fetch_base;
    let f = fixture();
    let token = Token::new("secret-token");
    // The token is part of the address on purpose: git echoes it in its error, the redaction
    // must remove it.
    let url = format!("file://{}/secret-token.git", f._tmp.path().display());
    let creds = ("bot", &token, Path::new("/usr/bin/true"));
    let err = fetch_base(&f.work, &url, "dev", creds).await.unwrap_err();
    let WorkerPrError::Git(text) = &err else {
        panic!("{err:?}");
    };
    assert!(!text.contains("secret-token"), "{text}");
    assert!(!err.to_string().contains("secret-token"));
}

// A satellite holds no token (#391): the update runs through the host's own git credentials,
// addressed as `origin`, and ends in the same outcomes as the main host's.
async fn run_on_host(
    f: &Fixture,
    url: &str,
    kind: UpdateKind,
    expected: &str,
) -> Result<UpdateOutcome, WorkerPrError> {
    use gitoodo_core::orchestration::dispatch::update::{Access, update_branch_with};
    update_branch_with(
        &BranchUpdate {
            dir: &f.work,
            url,
            base: "dev",
            branch: BRANCH,
            expected_head: expected,
            kind,
            identity: None,
        },
        Access::HostGit,
    )
    .await
}

#[tokio::test]
async fn a_satellite_updates_in_the_active_style_without_a_token() {
    for (kind, parents_after) in [(UpdateKind::Rebase, 1), (UpdateKind::MergeBase, 2)] {
        let f = fixture();
        let old = head(&f.work);
        advance_base(&f, "other.txt", "x\n");

        let got = run_on_host(&f, "origin", kind, &old).await.unwrap();

        let UpdateOutcome::Updated { head: new } = got else {
            panic!("{kind:?}: {got:?}");
        };
        assert_eq!(remote_head(&f), new, "{kind:?}");
        assert!(contains_base(&f), "{kind:?}");
        assert_eq!(parents(&f), parents_after, "{kind:?}");
    }
}

#[tokio::test]
async fn a_satellite_conflict_and_lost_lease_behave_like_the_main_host() {
    let f = fixture();
    commit_file(&f.work, "a.txt", "worker\n", "worker edits a");
    git(&f.work, &["push", "origin", BRANCH]);
    let old = head(&f.work);
    advance_base(&f, "a.txt", "base moved\n");
    assert_eq!(
        run_on_host(&f, "origin", UpdateKind::Rebase, &old)
            .await
            .unwrap(),
        UpdateOutcome::Conflict {
            files: vec!["a.txt".into()]
        }
    );
    assert_eq!(head(&f.work), old);

    let stale = run_on_host(&f, "origin", UpdateKind::Rebase, &"0".repeat(40)).await;
    assert!(matches!(stale, Err(WorkerPrError::Invalid(_))));
}

#[tokio::test]
async fn a_satellite_without_a_usable_remote_says_why_instead_of_hanging() {
    let f = fixture();
    let old = head(&f.work);
    advance_base(&f, "other.txt", "x\n");
    let missing = format!("file://{}/nope.git", f._tmp.path().display());

    let err = run_on_host(&f, &missing, UpdateKind::Rebase, &old)
        .await
        .unwrap_err();

    assert!(matches!(err, WorkerPrError::Git(_)), "{err:?}");
    assert_eq!(head(&f.work), old);
}

#[test]
fn host_git_arguments_drop_only_the_credential_overrides() {
    use gitoodo_core::worker_pr::{explain_host_git_failure, lease_push_args, without_overrides};
    let args = without_overrides(lease_push_args("origin", BRANCH, "abc"));
    assert_eq!(args[0], "push");
    assert!(args.iter().all(|a| !a.contains("credential.helper")));
    assert!(args.iter().any(|a| a.starts_with("--force-with-lease=")));
    // Arguments without the overrides stay as they are.
    assert_eq!(without_overrides(vec!["fetch".into()]), vec!["fetch"]);
    // A refused login names the host's own credential, not the connected account.
    let text = explain_host_git_failure("fatal: Authentication failed for 'https://x/y.git'");
    assert!(
        text.contains("this host has no usable git credential"),
        "{text}"
    );
    assert!(!text.contains("reconnect the account"), "{text}");
    // Other failures pass through.
    assert_eq!(explain_host_git_failure("boom"), "boom");
}

// The worker's worktree is gone (cleaned up, a restart) or holds other commits than the pull
// request (a later run that never pushed): the update runs in a detached worktree of the clone
// from the head the forge reported, and the worker's worktree stays as it is.
async fn run_detached(
    f: &Fixture,
    worktree: &Path,
    kind: UpdateKind,
    expected: &str,
) -> Result<UpdateOutcome, WorkerPrError> {
    use gitoodo_core::orchestration::dispatch::update::update_branch_or_detached;
    let token = Token::new("secret-token");
    update_branch_or_detached(
        &f.work,
        &BranchUpdate {
            dir: worktree,
            url: &f.url,
            base: "dev",
            branch: BRANCH,
            expected_head: expected,
            kind,
            identity: None,
        },
        ("bot", &token, Path::new("/usr/bin/true")),
    )
    .await
}

fn worktrees(dir: &Path) -> usize {
    git(dir, &["worktree", "list", "--porcelain"])
        .lines()
        .filter(|l| l.starts_with("worktree "))
        .count()
}

#[tokio::test]
async fn a_missing_worktree_is_updated_from_the_clone() {
    for (kind, parents_after) in [(UpdateKind::Rebase, 1), (UpdateKind::MergeBase, 2)] {
        let f = fixture();
        let old = head(&f.work);
        advance_base(&f, "other.txt", "x\n");
        let gone = f._tmp.path().join("worktrees/app/7");

        let got = run_detached(&f, &gone, kind, &old).await.unwrap();

        let UpdateOutcome::Updated { head: new } = got else {
            panic!("{kind:?}: {got:?}");
        };
        assert_eq!(remote_head(&f), new, "{kind:?}");
        assert!(contains_base(&f), "{kind:?}");
        assert_eq!(parents(&f), parents_after, "{kind:?}");
        assert_eq!(
            worktrees(&f.work),
            1,
            "{kind:?}: the temporary worktree is gone"
        );
        assert!(!gone.exists());
    }
}

#[tokio::test]
async fn a_worktree_with_unpushed_commits_is_left_alone_and_the_pull_request_updated() {
    let f = fixture();
    let old = head(&f.work);
    commit_file(&f.work, "later.txt", "never pushed\n", "a later run");
    let local = head(&f.work);
    advance_base(&f, "other.txt", "x\n");

    let got = run_detached(&f, &f.work, UpdateKind::Rebase, &old)
        .await
        .unwrap();

    assert!(matches!(got, UpdateOutcome::Updated { .. }), "{got:?}");
    assert!(contains_base(&f));
    assert_eq!(
        head(&f.work),
        local,
        "the worker's commits stay where they were"
    );
    assert!(
        !git(&f.bare, &["ls-tree", "--name-only", BRANCH]).contains("later.txt"),
        "only the pull request's own commits are pushed"
    );
    assert_eq!(worktrees(&f.work), 1);
}

#[tokio::test]
async fn a_detached_update_reports_a_conflict_and_a_moved_branch_without_pushing() {
    let f = fixture();
    commit_file(&f.work, "a.txt", "worker\n", "worker edits a");
    git(&f.work, &["push", "origin", BRANCH]);
    let old = head(&f.work);
    advance_base(&f, "a.txt", "base moved\n");
    let gone = f._tmp.path().join("gone");

    let got = run_detached(&f, &gone, UpdateKind::Rebase, &old)
        .await
        .unwrap();
    assert_eq!(
        got,
        UpdateOutcome::Conflict {
            files: vec!["a.txt".into()]
        }
    );
    assert_eq!(remote_head(&f), old);
    assert_eq!(worktrees(&f.work), 1);

    let stale = run_detached(&f, &gone, UpdateKind::Rebase, &"0".repeat(40)).await;
    assert!(matches!(stale, Err(WorkerPrError::Git(_))), "{stale:?}");
    assert_eq!(remote_head(&f), old);
}

const LOG: &str =
    "# Changelog\n\n## [Unreleased]\n\n### Fixed\n\n- an old fix\n\n## [1.0.0]\n\n- first\n";

/// A fixture where the worker and the base each added a changelog entry at the same place
/// (#1493), the worker with one more commit after it; the worker's pushed head.
fn changelog_race(f: &Fixture) -> String {
    commit_file(&f.other, "CHANGELOG.md", LOG, "changelog");
    git(&f.other, &["push", "origin", "dev"]);
    git(&f.work, &["fetch", "origin", "dev"]);
    git(&f.work, &["rebase", "origin/dev"]);
    let mine = LOG.replace("- an old fix\n", "- the worker's fix\n- an old fix\n");
    commit_file(&f.work, "CHANGELOG.md", &mine, "worker entry");
    commit_file(&f.work, "mine.txt", "mine, more\n", "worker more");
    git(&f.work, &["push", "--force", "origin", BRANCH]);
    let old = head(&f.work);
    let theirs = LOG.replace("- an old fix\n", "- the base's fix\n- an old fix\n");
    advance_base(f, "CHANGELOG.md", &theirs);
    old
}

#[tokio::test]
async fn a_conflict_only_in_the_changelog_keeps_both_entries_and_is_no_conflict() {
    for kind in [UpdateKind::Rebase, UpdateKind::MergeBase] {
        let f = fixture();
        let old = changelog_race(&f);

        let got = run(&f, kind, &old).await.unwrap();

        assert!(
            matches!(got, UpdateOutcome::Updated { .. }),
            "{kind:?}: {got:?}"
        );
        assert!(contains_base(&f), "{kind:?}");
        let log = std::fs::read_to_string(f.work.join("CHANGELOG.md")).unwrap();
        // Both entries, in their section, no markers.
        let fixed = log.find("### Fixed").unwrap();
        let released = log.find("## [1.0.0]").unwrap();
        for entry in [
            "- the worker's fix\n",
            "- the base's fix\n",
            "- an old fix\n",
        ] {
            let at = log
                .find(entry)
                .unwrap_or_else(|| panic!("{kind:?}: {entry} in {log}"));
            assert!(fixed < at && at < released, "{kind:?}: {log}");
        }
        assert!(
            !log.contains("<<<<<<<") && !log.contains(">>>>>>>"),
            "{log}"
        );
        assert_eq!(log.matches("- an old fix").count(), 1);
        assert!(git(&f.work, &["status", "--porcelain"]).is_empty());
        assert_eq!(remote_head(&f), head(&f.work));
    }
}

#[tokio::test]
async fn a_changelog_conflict_next_to_a_real_one_is_still_a_conflict() {
    for kind in [UpdateKind::Rebase, UpdateKind::MergeBase] {
        let f = fixture();
        let _ = changelog_race(&f);
        commit_file(&f.work, "a.txt", "worker\n", "worker edits a");
        git(&f.work, &["push", "origin", BRANCH]);
        let old = head(&f.work);
        advance_base(&f, "a.txt", "base moved\n");

        let got = run(&f, kind, &old).await.unwrap();

        let UpdateOutcome::Conflict { files } = got else {
            panic!("{kind:?}: {got:?}");
        };
        assert!(files.contains(&"a.txt".to_owned()), "{kind:?}: {files:?}");
        assert_eq!(head(&f.work), old, "{kind:?}: the update was undone");
        assert!(git(&f.work, &["status", "--porcelain"]).is_empty());
        assert_eq!(remote_head(&f), old);
    }
}

#[test]
fn a_changelog_conflict_is_read_back_with_both_sides() {
    use gitoodo_core::orchestration::dispatch::update::{is_changelog, union_conflicts};
    let text = "a\n<<<<<<< HEAD\n- one\n- same\n=======\n- two\n- same\n>>>>>>> b\nz\n";
    assert_eq!(
        union_conflicts(text).as_deref(),
        Some("a\n- one\n- same\n- two\nz\n")
    );
    let diff3 = "<<<<<<< HEAD\n- one\n||||||| base\n=======\n- two\n>>>>>>> b\n";
    assert_eq!(union_conflicts(diff3).as_deref(), Some("- one\n- two\n"));
    assert_eq!(union_conflicts("no conflict\n"), None);
    assert_eq!(union_conflicts("<<<<<<< HEAD\n- one\n"), None);
    assert!(is_changelog("CHANGELOG.md") && is_changelog("docs/changelog.txt"));
    assert!(is_changelog("CHANGES.md") && !is_changelog("src/changes_view.rs"));
    assert!(!is_changelog("README.md"));
}

/// #1575: the conflicting files are read from the forge as it is now, not from the clone's old
/// copy: a branch pushed from elsewhere (a worker machine) and a base that moved since the clone
/// last fetched still give the current conflict, with both sides' last commit; a branch that is
/// not on the forge is an error, never an old list.
#[tokio::test]
async fn the_conflicting_files_come_fresh_from_the_forge() {
    use gitoodo_core::orchestration::dispatch::update::fresh_conflicts;
    let f = fixture();
    let token = Token::new("secret-token");
    let creds = ("bot", &token, Path::new("/usr/bin/true"));
    // The clone here (`work`) knows nothing yet of what follows.
    let clone = f._tmp.path().join("clone");
    git(
        f._tmp.path(),
        &["clone", "-q", &f.url, clone.to_str().unwrap()],
    );
    let none = fresh_conflicts(&clone, &f.url, "dev", BRANCH, creds, 8)
        .await
        .unwrap();
    assert!(none.is_empty(), "{none:?}");
    // The branch changes `a.txt` on another machine, the base too, both pushed.
    let remote = f._tmp.path().join("remote-machine");
    git(
        f._tmp.path(),
        &["clone", "-q", &f.url, remote.to_str().unwrap()],
    );
    git(&remote, &["checkout", "-q", BRANCH]);
    commit_file(&remote, "a.txt", "branch\n", "branch wants this");
    git(&remote, &["push", "-q", "origin", BRANCH]);
    advance_base(&f, "a.txt", "base\nmore\n");
    let got = fresh_conflicts(&clone, &f.url, "dev", BRANCH, creds, 8)
        .await
        .unwrap();
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(got[0].file, "a.txt");
    assert!(got[0].base.ends_with(" base moves"), "{got:?}");
    assert!(got[0].branch.ends_with(" branch wants this"), "{got:?}");
    // No such branch on the forge: an error, so the question says it could not be read.
    assert!(
        fresh_conflicts(&clone, &f.url, "dev", "gitoodo/8-gone", creds, 8)
            .await
            .is_err()
    );
}

/// #2377: when updating a handed-over person's PR branch, the explicit Gitoodo write-account
/// identity overrides the worktree's own person git identity for both author and committer.
#[tokio::test]
async fn explicit_identity_overrides_worktree_git_identity() {
    let f = fixture();
    git(&f.work, &["config", "user.name", "Alice Person"]);
    git(&f.work, &["config", "user.email", "alice@example.com"]);
    let expected = head(&f.work);
    advance_base(&f, "other.txt", "from base\n");

    let token = Token::new("secret-token");
    let got = update_branch(
        &BranchUpdate {
            dir: &f.work,
            url: &f.url,
            base: "dev",
            branch: BRANCH,
            expected_head: &expected,
            kind: UpdateKind::MergeBase,
            identity: Some(("gitoodo-bot", "gitoodo-bot@noreply.forge.local")),
        },
        ("bot", &token, Path::new("/usr/bin/true")),
    )
    .await
    .unwrap();
    assert!(matches!(got, UpdateOutcome::Updated { .. }), "{got:?}");

    let ident = git(&f.work, &["log", "-1", "--format=%an <%ae> | %cn <%ce>"]);
    assert_eq!(
        ident,
        "gitoodo-bot <gitoodo-bot@noreply.forge.local> | gitoodo-bot <gitoodo-bot@noreply.forge.local>"
    );
}

/// The base holds `für.svg` with a decomposed `ü`, the branch is on it, and then the base
/// renames the file to the precomposed spelling (#2624). On macOS both names are one file, so a
/// checkout stops ("untracked working tree files would be overwritten") although nothing
/// conflicts; the update has to work anyway.
fn unicode_rename(f: &Fixture) -> String {
    let decomposed = "fu\u{308}r.svg";
    let precomposed = "f\u{fc}r.svg";
    let raw = ["-c", "core.precomposeunicode=false"];
    let blob = {
        std::fs::write(f.other.join("icon.tmp"), "icon\n").unwrap();
        let blob = git(&f.other, &["hash-object", "-w", "icon.tmp"]);
        std::fs::remove_file(f.other.join("icon.tmp")).unwrap();
        blob
    };
    let info = |name: &str| format!("100644,{blob},{name}");
    let add = |name: &str| {
        let mut args = raw.to_vec();
        let info = info(name);
        args.extend(["update-index", "--add", "--cacheinfo", &info]);
        git(&f.other, &args);
    };
    add(decomposed);
    git(&f.other, &["commit", "-m", "icon"]);
    git(&f.other, &["push", "origin", "dev"]);
    git(&f.work, &["fetch", "origin", "dev"]);
    git(&f.work, &["rebase", "origin/dev"]);
    git(&f.work, &["push", "-f", "origin", BRANCH]);
    let mut remove = raw.to_vec();
    remove.extend(["rm", "-q", "--cached", decomposed]);
    git(&f.other, &remove);
    add(precomposed);
    git(&f.other, &["commit", "-m", "normalize the icon name"]);
    git(&f.other, &["reset", "-q", "--hard"]);
    git(&f.other, &["push", "origin", "dev"]);
    head(&f.work)
}

#[tokio::test]
async fn a_base_that_respells_a_file_name_does_not_stop_the_update() {
    for (kind, parents_after) in [(UpdateKind::Rebase, 1), (UpdateKind::MergeBase, 2)] {
        for owned in [true, false] {
            let f = fixture();
            let old = unicode_rename(&f);
            let gone = f._tmp.path().join("worktrees/app/7");
            let dir = if owned { f.work.clone() } else { gone };

            let got = run_detached(&f, &dir, kind, &old).await;

            let Ok(UpdateOutcome::Updated { head: new }) = got else {
                panic!("{kind:?} owned={owned}: {got:?}");
            };
            assert_eq!(remote_head(&f), new, "{kind:?}");
            assert!(contains_base(&f), "{kind:?}");
            assert_eq!(parents(&f), parents_after, "{kind:?}");
            let files = git(
                &f.bare,
                &[
                    "-c",
                    "core.quotepath=false",
                    "ls-tree",
                    "--name-only",
                    BRANCH,
                ],
            );
            assert!(files.contains("mine.txt"), "{files}");
            assert!(files.contains("f\u{fc}r.svg"), "{files}");
            assert!(!files.contains("fu\u{308}r.svg"), "{files}");
            let author = git(&f.bare, &["log", "-1", "--format=%an %s", BRANCH]);
            if kind == UpdateKind::Rebase {
                assert_eq!(author, "t worker change");
            }
            assert_eq!(
                worktrees(&f.work),
                1,
                "{kind:?}: the temporary worktree is gone"
            );
        }
    }
}
