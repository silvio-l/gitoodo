//! Removing a repo from Gitoodo cleans up Gitoodo's own worktrees of it (temp bare repo and a
//! temp "user checkout"): clean worktrees go, one with unsaved work or a live lease stays, a
//! worktree of another repo with the same short name stays, and the user's checkout is untouched.

#![cfg(unix)]
#![expect(
    clippy::unwrap_used,
    reason = "test helpers outside #[test] functions are not covered by clippy.toml"
)]

use gitoodo_core::hygiene::marker::{self, Marker};
use gitoodo_core::orchestration::dispatch::worktree;
use gitoodo_core::repo_remove::{WorktreeScope, clean_worktrees, worktrees_of};
use std::collections::BTreeSet;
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

fn checkout(base: &Path, name: &str) -> PathBuf {
    let origin = base.join(format!("{name}.git"));
    let seed = base.join(format!("{name}-seed"));
    let user = base.join(format!("projects/{name}"));
    std::fs::create_dir_all(&origin).unwrap();
    git(&origin, &["init", "-q", "--bare", "-b", "dev"]);
    git(
        base,
        &[
            "clone",
            "-q",
            &origin.to_string_lossy(),
            &seed.to_string_lossy(),
        ],
    );
    std::fs::write(seed.join("README"), "hello\n").unwrap();
    git(&seed, &["add", "README"]);
    git(&seed, &["commit", "-q", "-m", "init"]);
    git(&seed, &["push", "-q", "origin", "HEAD:dev"]);
    git(
        base,
        &[
            "clone",
            "-q",
            &origin.to_string_lossy(),
            &user.to_string_lossy(),
        ],
    );
    user
}

fn worktree(user: &Path, root: &Path, issue_repo: &str, n: u64) -> PathBuf {
    let path = worktree::worktree_path(root, issue_repo, n);
    let branch = worktree::branch_name("gitoodo", n, "task");
    worktree::create(user, &path, &branch, "dev", true).unwrap();
    marker::write(
        &path,
        &Marker {
            issue: format!("acc/{issue_repo}#{n}"),
            branch,
            created_at: 1,
            host: "local".into(),
        },
    )
    .unwrap();
    path
}

#[test]
fn removing_after_migration_uses_the_local_default_without_a_configured_branch() {
    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path().canonicalize().unwrap();
    let root = base.join("worktrees");
    let user = checkout(&base, "app");
    let path = worktree(&user, &root, "owner/app", 1);
    let scope = WorktreeScope {
        root: &root,
        prefix: "gitoodo",
        base: "",
    };
    let out = clean_worktrees(&scope, "acc", "owner/app", &BTreeSet::new());
    assert_eq!(out.removed, 1, "{out:?}");
    assert!(!path.exists());
}

#[test]
fn removing_cleans_only_gitoodos_safe_worktrees_of_that_repo() {
    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path().canonicalize().unwrap();
    let root = base.join("worktrees");
    let user = checkout(&base, "app");
    let other = checkout(&base, "other-app");

    let clean = worktree(&user, &root, "owner/app", 1);
    let dirty = worktree(&user, &root, "owner/app", 2);
    std::fs::write(dirty.join("notes.txt"), "unsaved\n").unwrap();
    let busy = worktree(&user, &root, "owner/app", 3);
    // Same short name, other owner: must stay.
    let foreign = worktree(&other, &root, "someone/app", 4);

    assert_eq!(worktrees_of(&root, "acc", "owner/app").len(), 3);
    let scope = WorktreeScope {
        root: &root,
        prefix: "gitoodo",
        base: "dev",
    };
    let leased: BTreeSet<String> = ["acc/owner/app#3".to_owned()].into();
    let out = clean_worktrees(&scope, "acc", "owner/app", &leased);

    assert_eq!(out.removed, 1, "{out:?}");
    assert_eq!(out.kept_unsaved, 1);
    assert_eq!(out.kept_busy, 1);
    assert!(out.errors.is_empty());
    assert!(!clean.exists());
    assert!(dirty.join("notes.txt").exists());
    assert!(busy.exists());
    assert!(foreign.exists());
    // The user's checkout and its files are untouched; the clean worktree's branch is gone.
    assert!(user.join("README").exists());
    let branches = git(&user, &["branch", "--list", "gitoodo/*"]);
    assert!(!branches.contains("gitoodo/1-"), "{branches}");
    assert!(branches.contains("gitoodo/2-"));
}
