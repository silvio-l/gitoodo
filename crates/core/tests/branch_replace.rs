//! `gitoodo worker pr --replace` (#1644) against a local bare repository, with the product's own
//! push code: without a person's approval nothing is force-pushed, with it exactly one push under
//! `--force-with-lease` against the head the worker last saw replaces the branch, and a newer
//! commit of somebody else on the forge stops the replace. Rewriting previously delivered work
//! requires approval if the rewrite loses any of its content.

#![expect(clippy::unwrap_used, reason = "tests")]

use std::path::Path;
use std::process::Command;

use gitoodo_core::branch_replace::Approval;
use gitoodo_core::secrets::Token;
use gitoodo_core::token_git::push_arguments;
use gitoodo_core::worker_pr::{ReplaceRequest, Replacement, push_ref, replacement};

const BRANCH: &str = "gitoodo/7-fix";

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}: {out:?}");
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

fn commit(dir: &Path, file: &str) -> String {
    std::fs::write(dir.join(file), file).unwrap();
    git(dir, &["add", file]);
    git(dir, &["commit", "-qm", file]);
    git(dir, &["rev-parse", "HEAD"])
}

fn forge_head(bare: &Path) -> String {
    git(bare, &["rev-parse", &format!("refs/heads/{BRANCH}")])
}

/// A forge whose branch carries a commit (`dropped`) the worker's rewritten branch leaves out on
/// purpose; the worker fetched it, so its `origin/<branch>` is the forge's head. The forge's base
/// head (`base`) is not part of the rewritten branch.
struct Setup {
    _tmp: tempfile::TempDir,
    bare: std::path::PathBuf,
    work: std::path::PathBuf,
    url: String,
    base: String,
    dropped: String,
    rewritten: String,
}

fn setup() -> Setup {
    let tmp = tempfile::tempdir().unwrap();
    let bare = tmp.path().join("remote.git");
    let work = tmp.path().join("work");
    std::fs::create_dir_all(&work).unwrap();
    git(
        tmp.path(),
        &["init", "--bare", "-q", "-b", "dev", bare.to_str().unwrap()],
    );
    let url = format!("file://{}", bare.display());
    git(&work, &["init", "-q", "-b", "dev"]);
    commit(&work, "start");
    git(&work, &["checkout", "-qb", BRANCH]);
    commit(&work, "work");
    let dropped = commit(&work, "unwanted");
    git(&work, &["remote", "add", "origin", &url]);
    git(&work, &["push", "-q", "origin", "dev", BRANCH]);
    git(&work, &["fetch", "-q", "origin"]);
    // The base moves on, so this is no rebase onto it that #1565 replaces unasked.
    git(&work, &["checkout", "-q", "dev"]);
    let base = commit(&work, "base");
    git(&work, &["push", "-q", "origin", "dev"]);
    git(&work, &["checkout", "-q", BRANCH]);
    // The worker drops the unwanted commit: its branch no longer contains the forge's.
    git(&work, &["reset", "-q", "--hard", "HEAD~1"]);
    let rewritten = commit(&work, "better");
    Setup {
        _tmp: tmp,
        bare,
        work,
        url,
        base,
        dropped,
        rewritten,
    }
}

fn known(work: &Path) -> String {
    git(
        work,
        &["rev-parse", &format!("refs/remotes/origin/{BRANCH}")],
    )
}

#[test]
fn a_lease_push_carries_exactly_one_force_with_lease_and_never_force() {
    let dst = format!("refs/heads/{BRANCH}");
    let leased = push_arguments("file:///r.git", "abc", &dst, Some("old"));
    let leases: Vec<&String> = leased
        .iter()
        .filter(|a| a.starts_with("--force-with-lease"))
        .collect();
    assert_eq!(leases, [&format!("--force-with-lease={dst}:old")]);
    assert!(!leased.iter().any(|a| a == "--force" || a == "-f"));
    let plain = push_arguments("file:///r.git", "abc", &dst, None);
    assert!(!plain.iter().any(|a| a.starts_with("--force") || a == "-f"));
}

#[tokio::test]
async fn without_approval_nothing_is_force_pushed() {
    let s = setup();
    let forge = forge_head(&s.bare);
    let known = known(&s.work);
    let delivered = format!("refs/heads/{BRANCH}");
    for request in [ReplaceRequest::NotAsked, ReplaceRequest::Unapproved] {
        let plan = replacement(
            &s.work,
            &delivered,
            (&forge, Some(&known)),
            &s.base,
            &request,
            true,
        )
        .await;
        let expected = if request == ReplaceRequest::NotAsked {
            Replacement::Refused
        } else {
            Replacement::Unapproved
        };
        assert_eq!(plan, expected);
    }
    // The plain push the delivery falls back to never overwrites the forge's commit.
    let token = Token::new("t");
    let login = ("bot", &token, Path::new("/usr/bin/true"));
    assert!(
        push_ref(&s.work, &s.url, &delivered, BRANCH, None, login)
            .await
            .is_err()
    );
    assert_eq!(forge_head(&s.bare), s.dropped);
}

/// An approval by silvio whose question named `head` abbreviated to 8 characters.
fn approved_for(head: &str) -> ReplaceRequest {
    ReplaceRequest::Approved(Approval {
        by: "silvio".into(),
        heads: vec![head[..8].to_owned()],
    })
}

#[tokio::test]
async fn an_approved_replace_pushes_once_under_the_lease_of_the_known_head() {
    let s = setup();
    let forge = forge_head(&s.bare);
    let known = known(&s.work);
    let delivered = format!("refs/heads/{BRANCH}");
    let approved = approved_for(&s.dropped);
    let plan = replacement(
        &s.work,
        &delivered,
        (&forge, Some(&known)),
        &s.base,
        &approved,
        true,
    )
    .await;
    assert_eq!(plan, Replacement::Lease(s.dropped.clone()));
    let Replacement::Lease(lease) = plan else {
        unreachable!()
    };
    let token = Token::new("t");
    let login = ("bot", &token, Path::new("/usr/bin/true"));
    push_ref(&s.work, &s.url, &delivered, BRANCH, Some(&lease), login)
        .await
        .unwrap();
    assert_eq!(forge_head(&s.bare), s.rewritten);
}

#[tokio::test]
async fn a_newer_commit_of_somebody_else_stops_the_approved_replace() {
    let s = setup();
    // Somebody pushes on top of the forge's branch after the worker fetched it.
    let other = s.bare.parent().unwrap().join("other");
    git(
        s.bare.parent().unwrap(),
        &["clone", "-q", "-b", BRANCH, &s.url, other.to_str().unwrap()],
    );
    let theirs = commit(&other, "theirs");
    git(&other, &["push", "-q", "origin", BRANCH]);

    let forge = forge_head(&s.bare);
    assert_eq!(forge, theirs);
    let known = known(&s.work);
    assert_eq!(known, s.dropped);
    let delivered = format!("refs/heads/{BRANCH}");
    let approved = approved_for(&s.dropped);
    let plan = replacement(
        &s.work,
        &delivered,
        (&forge, Some(&known)),
        &s.base,
        &approved,
        true,
    )
    .await;
    assert_eq!(plan, Replacement::NotNamed(theirs[..12].to_owned()));
    // An approval that named their commit still waits until the worker has fetched it.
    let plan = replacement(
        &s.work,
        &delivered,
        (&forge, Some(&known)),
        &s.base,
        &approved_for(&theirs),
        true,
    )
    .await;
    assert_eq!(plan, Replacement::Moved);
    // Even a lease taken before their push is refused by git: their commit stays.
    let token = Token::new("t");
    let login = ("bot", &token, Path::new("/usr/bin/true"));
    assert!(
        push_ref(&s.work, &s.url, &delivered, BRANCH, Some(&known), login)
            .await
            .is_err()
    );
    assert_eq!(forge_head(&s.bare), theirs);
}

#[tokio::test]
async fn fetching_after_the_answer_never_widens_the_approval() {
    let s = setup();
    // The person approved dropping the forge's head they saw; then somebody pushes on top.
    let approved = approved_for(&s.dropped);
    let other = s.bare.parent().unwrap().join("other");
    git(
        s.bare.parent().unwrap(),
        &["clone", "-q", "-b", BRANCH, &s.url, other.to_str().unwrap()],
    );
    let theirs = commit(&other, "theirs");
    git(&other, &["push", "-q", "origin", BRANCH]);
    // The worker fetches again, so the forge's head is the one it last saw.
    git(&s.work, &["fetch", "-q", "origin"]);
    let forge = forge_head(&s.bare);
    let known = known(&s.work);
    assert_eq!(
        (forge.as_str(), known.as_str()),
        (theirs.as_str(), theirs.as_str())
    );
    let delivered = format!("refs/heads/{BRANCH}");
    let plan = replacement(
        &s.work,
        &delivered,
        (&forge, Some(&known)),
        &s.base,
        &approved,
        true,
    )
    .await;
    assert_eq!(plan, Replacement::NotNamed(theirs[..12].to_owned()));
    assert_eq!(forge_head(&s.bare), theirs);
}

fn write(dir: &Path, file: &str, text: &str) -> String {
    std::fs::write(dir.join(file), text).unwrap();
    git(dir, &["add", file]);
    git(dir, &["commit", "-qm", file]);
    git(dir, &["rev-parse", "HEAD"])
}

/// A worker's three previously delivered commits (`delivered`), fetched by the worker.
/// The base changed the same line and the worker rebased with
/// a resolved conflict (`rewritten`, so one commit's patch differs from the forge's), and the
/// base moved on again (`base`) before the delivery.
struct OwnSetup {
    _tmp: tempfile::TempDir,
    bare: std::path::PathBuf,
    work: std::path::PathBuf,
    url: String,
    base: String,
    delivered: String,
    rewritten: String,
}

fn own_setup() -> OwnSetup {
    let tmp = tempfile::tempdir().unwrap();
    let bare = tmp.path().join("remote.git");
    let work = tmp.path().join("work");
    std::fs::create_dir_all(&work).unwrap();
    git(
        tmp.path(),
        &["init", "--bare", "-q", "-b", "dev", bare.to_str().unwrap()],
    );
    let url = format!("file://{}", bare.display());
    git(&work, &["init", "-q", "-b", "dev"]);
    write(&work, "shared", "start\n");
    git(&work, &["checkout", "-qb", BRANCH]);
    commit(&work, "one");
    write(&work, "shared", "worker\n");
    let delivered = commit(&work, "three");
    git(&work, &["remote", "add", "origin", &url]);
    git(&work, &["push", "-q", "origin", "dev", BRANCH]);
    git(&work, &["fetch", "-q", "origin"]);
    // The base changes the same line: the rebase stops at a conflict the worker resolves.
    git(&work, &["checkout", "-q", "dev"]);
    write(&work, "shared", "base\n");
    git(&work, &["checkout", "-q", BRANCH]);
    let out = Command::new("git")
        .arg("-C")
        .arg(&work)
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "rebase",
            "-q",
            "dev",
        ])
        .output()
        .unwrap();
    assert!(!out.status.success(), "the rebase was expected to conflict");
    std::fs::write(work.join("shared"), "base and worker\n").unwrap();
    git(&work, &["add", "shared"]);
    git(&work, &["-c", "core.editor=true", "rebase", "--continue"]);
    let rewritten = git(&work, &["rev-parse", "HEAD"]);
    // The base moves on again before the delivery: no plain rebase onto the current base.
    git(&work, &["checkout", "-q", "dev"]);
    let base = commit(&work, "later");
    git(&work, &["push", "-q", "origin", "dev"]);
    git(&work, &["checkout", "-q", BRANCH]);
    OwnSetup {
        _tmp: tmp,
        bare,
        work,
        url,
        base,
        delivered,
        rewritten,
    }
}

impl OwnSetup {
    /// Somebody else's commit pushed on top of the forge's branch.
    fn push_theirs(&self) -> String {
        let other = self.bare.parent().unwrap().join("other");
        git(
            self.bare.parent().unwrap(),
            &[
                "clone",
                "-q",
                "-b",
                BRANCH,
                &self.url,
                other.to_str().unwrap(),
            ],
        );
        let theirs = commit(&other, "theirs");
        git(&other, &["push", "-q", "origin", BRANCH]);
        theirs
    }
}

#[tokio::test]
async fn a_changed_patch_from_an_earlier_gitoodo_push_requires_approval() {
    let s = own_setup();
    let forge = forge_head(&s.bare);
    assert_eq!(forge, s.delivered);
    let known = known(&s.work);
    let delivered = format!("refs/heads/{BRANCH}");
    let plan = replacement(
        &s.work,
        &delivered,
        (&forge, Some(&known)),
        &s.base,
        &ReplaceRequest::NotAsked,
        true,
    )
    .await;
    assert_eq!(plan, Replacement::Refused);
    assert_eq!(forge_head(&s.bare), s.delivered);
}

#[tokio::test]
async fn dropping_part_of_the_old_work_on_the_current_base_requires_approval() {
    let s = setup();
    git(&s.work, &["rebase", "-q", "dev"]);
    let forge = forge_head(&s.bare);
    let known = known(&s.work);
    let delivered = format!("refs/heads/{BRANCH}");
    let plan = replacement(
        &s.work,
        &delivered,
        (&forge, Some(&known)),
        &s.base,
        &ReplaceRequest::NotAsked,
        false,
    )
    .await;
    assert_eq!(plan, Replacement::Refused);
    assert_eq!(forge_head(&s.bare), s.dropped);
}

#[tokio::test]
async fn reverting_a_rebased_patch_requires_approval() {
    let s = setup();
    git(&s.work, &["reset", "-q", "--hard", &s.dropped]);
    git(&s.work, &["rebase", "-q", "dev"]);
    git(&s.work, &["revert", "--no-edit", "HEAD"]);
    let delivered = git(&s.work, &["rev-parse", "HEAD"]);
    git(&s.work, &["checkout", "-q", "dev"]);
    let newer = commit(&s.work, "newer");
    let plan = replacement(
        &s.work,
        &delivered,
        (&s.dropped, Some(&s.dropped)),
        &newer,
        &ReplaceRequest::NotAsked,
        true,
    )
    .await;
    assert_eq!(plan, Replacement::Refused);
    assert_eq!(forge_head(&s.bare), s.dropped);
}

#[tokio::test]
async fn reverting_a_shared_forge_commit_requires_approval() {
    let s = setup();
    git(&s.work, &["reset", "-q", "--hard", &s.dropped]);
    git(&s.work, &["reset", "-q", "--hard", "HEAD~1"]);
    git(&s.work, &["revert", "--no-edit", "HEAD"]);
    commit(&s.work, "different");
    git(&s.work, &["cherry-pick", &s.dropped]);
    let delivered = git(&s.work, &["rev-parse", "HEAD"]);
    let plan = replacement(
        &s.work,
        &delivered,
        (&s.dropped, Some(&s.dropped)),
        &s.base,
        &ReplaceRequest::NotAsked,
        true,
    )
    .await;
    assert_eq!(plan, Replacement::Refused);
    assert_eq!(forge_head(&s.bare), s.dropped);
}

#[tokio::test]
async fn a_forge_patch_already_extended_on_the_base_rebases_without_approval() {
    let s = setup();
    git(&s.work, &["checkout", "-q", "dev"]);
    let landed = git(&s.work, &["rev-parse", &format!("{}^", s.dropped)]);
    git(&s.work, &["cherry-pick", &landed]);
    let base = write(&s.work, "work", "work\nbase extension\n");
    git(&s.work, &["checkout", "-q", BRANCH]);
    git(&s.work, &["reset", "-q", "--hard", &s.dropped]);
    git(&s.work, &["rebase", "-q", "dev"]);
    let delivered = git(&s.work, &["rev-parse", "HEAD"]);
    let plan = replacement(
        &s.work,
        &delivered,
        (&s.dropped, Some(&s.dropped)),
        &base,
        &ReplaceRequest::NotAsked,
        false,
    )
    .await;
    assert_eq!(plan, Replacement::Lease(s.dropped));
}

#[tokio::test]
async fn skipping_a_forge_patch_that_the_base_reverted_requires_approval() {
    let s = setup();
    git(&s.work, &["checkout", "-q", "dev"]);
    let landed = git(&s.work, &["rev-parse", &format!("{}^", s.dropped)]);
    git(&s.work, &["cherry-pick", &landed]);
    git(&s.work, &["revert", "--no-edit", "HEAD"]);
    let base = git(&s.work, &["rev-parse", "HEAD"]);
    git(&s.work, &["checkout", "-q", BRANCH]);
    git(&s.work, &["reset", "-q", "--hard", &s.dropped]);
    git(&s.work, &["rebase", "-q", "dev"]);
    let delivered = git(&s.work, &["rev-parse", "HEAD"]);
    let plan = replacement(
        &s.work,
        &delivered,
        (&s.dropped, Some(&s.dropped)),
        &base,
        &ReplaceRequest::NotAsked,
        false,
    )
    .await;
    assert_eq!(plan, Replacement::Refused);
}

#[tokio::test]
async fn appending_to_a_file_added_by_the_forge_rebases_without_approval() {
    let s = setup();
    git(&s.work, &["reset", "-q", "--hard", &s.dropped]);
    git(&s.work, &["rebase", "-q", "dev"]);
    let delivered = write(&s.work, "work", "work\nnew work\n");
    let plan = replacement(
        &s.work,
        &delivered,
        (&s.dropped, Some(&s.dropped)),
        &s.base,
        &ReplaceRequest::NotAsked,
        false,
    )
    .await;
    assert_eq!(plan, Replacement::Lease(s.dropped));
}

#[tokio::test]
async fn independent_edits_to_the_same_file_after_rebase_need_no_approval() {
    let tmp = tempfile::tempdir().unwrap();
    let work = tmp.path();
    git(work, &["init", "-q", "-b", "dev"]);
    write(work, "shared", "old top\n1\n2\n3\n4\n5\nold end\n");
    git(work, &["checkout", "-qb", BRANCH]);
    let forge = write(work, "shared", "forge top\n1\n2\n3\n4\n5\nold end\n");
    git(work, &["checkout", "-q", "dev"]);
    let base = commit(work, "base");
    git(work, &["checkout", "-q", BRANCH]);
    git(work, &["rebase", "-q", "dev"]);
    let delivered = write(work, "shared", "forge top\n1\n2\n3\n4\n5\nnew end\n");
    let plan = replacement(
        work,
        &delivered,
        (&forge, Some(&forge)),
        &base,
        &ReplaceRequest::NotAsked,
        true,
    )
    .await;
    assert_eq!(plan, Replacement::Lease(forge));
}

#[tokio::test]
async fn dropping_a_forge_revert_with_no_net_path_change_requires_approval() {
    let s = setup();
    git(&s.work, &["checkout", "-qb", "forge", &s.dropped]);
    git(&s.work, &["revert", "--no-edit", "HEAD"]);
    let forge = git(&s.work, &["rev-parse", "HEAD"]);
    git(&s.work, &["checkout", "-q", BRANCH]);
    git(&s.work, &["reset", "-q", "--hard", &s.dropped]);
    git(&s.work, &["rebase", "-q", "dev"]);
    let delivered = git(&s.work, &["rev-parse", "HEAD"]);
    let plan = replacement(
        &s.work,
        &delivered,
        (&forge, Some(&forge)),
        &s.base,
        &ReplaceRequest::NotAsked,
        true,
    )
    .await;
    assert_eq!(plan, Replacement::Refused);
}

#[tokio::test]
async fn restoring_a_line_deleted_by_a_skipped_patch_requires_approval() {
    let tmp = tempfile::tempdir().unwrap();
    let work = tmp.path();
    git(work, &["init", "-q", "-b", "dev"]);
    write(work, "shared", "A\nB\nC\n");
    git(work, &["checkout", "-qb", BRANCH]);
    let deletion = write(work, "shared", "A\nC\n");
    let forge = commit(work, "worker");
    git(work, &["checkout", "-q", "dev"]);
    commit(work, "base");
    git(work, &["cherry-pick", &deletion]);
    git(work, &["revert", "--no-edit", "HEAD"]);
    let base = git(work, &["rev-parse", "HEAD"]);
    git(work, &["checkout", "-q", BRANCH]);
    git(work, &["rebase", "-q", "dev"]);
    let delivered = git(work, &["rev-parse", "HEAD"]);
    assert_eq!(
        replacement(
            work,
            &delivered,
            (&forge, Some(&forge)),
            &base,
            &ReplaceRequest::NotAsked,
            true
        )
        .await,
        Replacement::Refused,
    );
}

#[tokio::test]
async fn an_independent_base_edit_preserves_a_skipped_patch() {
    let tmp = tempfile::tempdir().unwrap();
    let work = tmp.path();
    git(work, &["init", "-q", "-b", "dev"]);
    write(work, "shared", "old top\n1\n2\n3\n4\n5\nold end\n");
    git(work, &["checkout", "-qb", BRANCH]);
    let change = write(work, "shared", "forge top\n1\n2\n3\n4\n5\nold end\n");
    let forge = commit(work, "worker");
    git(work, &["checkout", "-q", "dev"]);
    commit(work, "base");
    git(work, &["cherry-pick", &change]);
    let base = write(work, "shared", "forge top\n1\n2\n3\n4\n5\nbase end\n");
    git(work, &["checkout", "-q", BRANCH]);
    git(work, &["rebase", "-q", "dev"]);
    let delivered = git(work, &["rev-parse", "HEAD"]);
    assert_eq!(
        replacement(
            work,
            &delivered,
            (&forge, Some(&forge)),
            &base,
            &ReplaceRequest::NotAsked,
            true
        )
        .await,
        Replacement::Lease(forge),
    );
}

#[tokio::test]
async fn undoing_a_partial_forge_revert_after_replay_requires_approval() {
    let tmp = tempfile::tempdir().unwrap();
    let work = tmp.path();
    git(work, &["init", "-q", "-b", "dev"]);
    write(work, "shared", "old top\n1\n2\n3\n4\n5\nold end\n");
    git(work, &["checkout", "-qb", BRANCH]);
    write(work, "shared", "forge top\n1\n2\n3\n4\n5\nforge end\n");
    let forge = write(work, "shared", "forge top\n1\n2\n3\n4\n5\nold end\n");
    git(work, &["checkout", "-q", "dev"]);
    let base = commit(work, "base");
    git(work, &["checkout", "-q", BRANCH]);
    git(work, &["rebase", "-q", "dev"]);
    git(work, &["revert", "--no-edit", "HEAD"]);
    let delivered = git(work, &["rev-parse", "HEAD"]);
    assert_eq!(
        replacement(
            work,
            &delivered,
            (&forge, Some(&forge)),
            &base,
            &ReplaceRequest::NotAsked,
            true
        )
        .await,
        Replacement::Refused,
    );
}

#[tokio::test]
async fn an_unproven_large_blob_change_requires_approval() {
    let s = setup();
    let text = "line\n".repeat(900_000);
    git(&s.work, &["reset", "-q", "--hard", &s.dropped]);
    let added = write(&s.work, "large", &text);
    let forge = commit(&s.work, "worker");
    git(&s.work, &["checkout", "-q", "dev"]);
    git(&s.work, &["cherry-pick", &added]);
    let base = write(&s.work, "large", &(text + "base extension\n"));
    git(&s.work, &["checkout", "-q", BRANCH]);
    git(&s.work, &["rebase", "-q", "dev"]);
    let delivered = git(&s.work, &["rev-parse", "HEAD"]);
    assert_eq!(
        replacement(
            &s.work,
            &delivered,
            (&forge, Some(&forge)),
            &base,
            &ReplaceRequest::NotAsked,
            true
        )
        .await,
        Replacement::Refused,
    );
}

#[tokio::test]
async fn a_foreign_commit_on_top_of_own_commits_is_never_replaced_unasked() {
    let s = own_setup();
    let theirs = s.push_theirs();
    // The worker fetched it, so the forge's head is the one it last saw.
    git(&s.work, &["fetch", "-q", "origin"]);
    let forge = forge_head(&s.bare);
    assert_eq!(
        (forge.as_str(), known(&s.work).as_str()),
        (theirs.as_str(), theirs.as_str())
    );
    let plan = replacement(
        &s.work,
        &format!("refs/heads/{BRANCH}"),
        (&forge, Some(&forge)),
        &s.base,
        &ReplaceRequest::NotAsked,
        true,
    )
    .await;
    assert_eq!(plan, Replacement::Refused);
}

#[tokio::test]
async fn a_forge_that_moved_since_the_worker_looked_is_never_replaced_unasked() {
    let s = own_setup();
    let theirs = s.push_theirs();
    let known = known(&s.work);
    assert_eq!(known, s.delivered);
    let delivered = format!("refs/heads/{BRANCH}");
    let plan = replacement(
        &s.work,
        &delivered,
        (&theirs, Some(&known)),
        &s.base,
        &ReplaceRequest::NotAsked,
        true,
    )
    .await;
    assert_eq!(plan, Replacement::Refused);
    // A lease on the head the worker saw is refused by git as well.
    let token = Token::new("t");
    let login = ("bot", &token, Path::new("/usr/bin/true"));
    assert!(
        push_ref(&s.work, &s.url, &delivered, BRANCH, Some(&known), login)
            .await
            .is_err()
    );
    assert_eq!(forge_head(&s.bare), theirs);
}

#[tokio::test]
async fn a_merge_commit_on_the_forge_is_never_replaced_unasked() {
    let s = own_setup();
    // Gitoodo's own push of the delivered branch with a merge of a side branch on top.
    git(&s.work, &["checkout", "-q", "-b", "side", &s.delivered]);
    commit(&s.work, "side");
    git(&s.work, &["checkout", "-q", "-b", "merged", &s.delivered]);
    git(&s.work, &["merge", "-q", "--no-ff", "--no-edit", "side"]);
    let merged = git(&s.work, &["rev-parse", "HEAD"]);
    let plan = replacement(
        &s.work,
        &s.rewritten,
        (&merged, Some(&merged)),
        &s.base,
        &ReplaceRequest::NotAsked,
        true,
    )
    .await;
    assert_eq!(plan, Replacement::Refused);
}
