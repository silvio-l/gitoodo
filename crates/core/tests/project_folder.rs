//! A new project's local folder (#1653) against a bare repository standing in for the empty
//! forge repository: what a folder means, and the first push from it.

#![expect(clippy::unwrap_used, reason = "tests")]

use gitoodo_core::project_folder::{
    Author, Destination, FolderCheck, PublishError, Refusal, check, publish,
};
use gitoodo_core::secrets::Token;
use std::path::{Path, PathBuf};
use std::process::Command;

const BASE: &str = "https://git.example";
const NAME: &str = "me/app";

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
            "-c",
            "init.defaultBranch=main",
        ])
        .args(args)
        .env("LC_ALL", "C")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

/// An empty bare repository: the forge repository created without a first commit.
fn remote(root: &Path) -> (PathBuf, String) {
    let bare = root.join("remote.git");
    std::fs::create_dir_all(&bare).unwrap();
    git(&bare, &["init", "--quiet", "--bare"]);
    let url = url::Url::from_file_path(&bare).unwrap().to_string();
    (bare, url)
}

fn author() -> Author {
    Author {
        name: "me".into(),
        email: "me@git.example".into(),
    }
}

async fn push(dir: &Path, url: &str, allow_secrets: bool) -> Result<(), PublishError> {
    let token = Token::new("not-used-by-file-urls");
    let askpass = PathBuf::from("/usr/bin/false");
    publish(
        dir,
        &Destination {
            url,
            base_url: BASE,
            full_name: NAME,
            branch: "dev",
        },
        ("me", &token, &askpass),
        &author(),
        allow_secrets,
    )
    .await
}

fn write(dir: &Path, path: &str, text: &str) {
    let file = dir.join(path);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, text).unwrap();
}

#[test]
fn a_missing_or_empty_folder_is_cloned_into() {
    let tmp = tempfile::tempdir().unwrap();
    assert_eq!(
        check(&tmp.path().join("new"), BASE, NAME),
        FolderCheck::Clone
    );
    assert_eq!(check(tmp.path(), BASE, NAME), FolderCheck::Clone);
}

#[test]
fn a_plain_folder_is_published_with_what_gitignore_lets_in() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    write(dir, "README.md", "hi");
    write(dir, "src/main.rs", "fn main() {}");
    write(dir, ".gitignore", "target/\n");
    write(dir, "target/big.bin", "x");
    write(dir, ".env", "TOKEN=x");
    let FolderCheck::Publish {
        init,
        commit,
        files,
        gitignore,
        secrets,
        uncommitted,
        ..
    } = check(dir, BASE, NAME)
    else {
        panic!("not publishable")
    };
    assert!(init && commit && gitignore && !uncommitted);
    // README, main.rs, .gitignore, .env; target/ is ignored.
    assert_eq!(files, 4);
    assert_eq!(secrets, vec![".env".to_owned()]);
}

#[test]
fn a_file_a_folder_inside_a_repo_and_a_foreign_clone_are_refused() {
    let tmp = tempfile::tempdir().unwrap();
    write(tmp.path(), "file.txt", "x");
    assert!(matches!(
        check(&tmp.path().join("file.txt"), BASE, NAME),
        FolderCheck::Refused {
            reason: Refusal::NotFolder,
            ..
        }
    ));

    let outer = tmp.path().join("outer");
    write(&outer, "sub/a.txt", "x");
    git(&outer, &["init", "--quiet"]);
    assert!(matches!(
        check(&outer.join("sub"), BASE, NAME),
        FolderCheck::Refused {
            reason: Refusal::InsideRepo,
            ..
        }
    ));

    git(
        &outer,
        &[
            "remote",
            "add",
            "origin",
            "https://u:secret@git.example/other/app.git",
        ],
    );
    assert_eq!(
        check(&outer, BASE, NAME),
        FolderCheck::Refused {
            reason: Refusal::Foreign,
            detail: Some("https://git.example/other/app.git".into()),
        }
    );
    // Its own address is no refusal.
    git(
        &outer,
        &["remote", "set-url", "origin", "git@git.example:me/app.git"],
    );
    assert!(matches!(
        check(&outer, BASE, NAME),
        FolderCheck::Publish { init: false, .. }
    ));
}

#[test]
fn a_folder_whose_files_are_all_ignored_has_nothing_to_publish() {
    let tmp = tempfile::tempdir().unwrap();
    write(tmp.path(), ".gitignore", "*\n");
    write(tmp.path(), "a.log", "x");
    assert!(matches!(
        check(tmp.path(), BASE, NAME),
        FolderCheck::Refused {
            reason: Refusal::NoFiles,
            ..
        }
    ));
}

#[tokio::test]
async fn a_plain_folder_becomes_the_first_commit_on_the_base_branch() {
    let tmp = tempfile::tempdir().unwrap();
    let (bare, url) = remote(tmp.path());
    let dir = tmp.path().join("project");
    write(&dir, "README.md", "hi");
    write(&dir, ".env", "TOKEN=x");

    // Secret-looking files stop the push until the person confirms them; nothing is written.
    let refused = push(&dir, &url, false).await.unwrap_err();
    assert_eq!(refused, PublishError::Secrets(vec![".env".into()]));
    assert!(!dir.join(".git").exists());

    write(&dir, ".gitignore", ".env\n");
    push(&dir, &url, false).await.unwrap();
    let pushed = git(&bare, &["rev-parse", "refs/heads/dev"]);
    assert_eq!(git(&dir, &["rev-parse", "HEAD"]), pushed);
    // The configured git author, else the account's login.
    let configured = Command::new("git")
        .args(["config", "--get", "user.name"])
        .current_dir(&dir)
        .output()
        .unwrap();
    let expected = String::from_utf8_lossy(&configured.stdout)
        .trim()
        .to_owned();
    let expected = if expected.is_empty() {
        "me".to_owned()
    } else {
        expected
    };
    assert_eq!(
        git(&bare, &["log", "--format=%s|%an", "-1", "dev"]),
        format!("Initial commit|{expected}")
    );
    let tree = git(&bare, &["ls-tree", "--name-only", "dev"]);
    assert_eq!(tree, ".gitignore\nREADME.md");
    assert_eq!(git(&dir, &["symbolic-ref", "--short", "HEAD"]), "dev");
    assert_eq!(git(&dir, &["config", "remote.origin.url"]), url);
    assert_eq!(git(&dir, &["config", "branch.dev.merge"]), "refs/heads/dev");
    assert_eq!(git(&dir, &["rev-parse", "refs/remotes/origin/dev"]), pushed);

    // A second run changes nothing.
    push(&dir, &url, false).await.unwrap();
    assert_eq!(git(&bare, &["rev-parse", "refs/heads/dev"]), pushed);
    assert_eq!(git(&dir, &["rev-list", "--count", "HEAD"]), "1");

    // Setup can add files on the forge after the first push. The local folder's commit
    // is already published even though the branch has advanced.
    let setup = git(
        &bare,
        &[
            "commit-tree",
            "dev^{tree}",
            "-p",
            "dev",
            "-m",
            "Set up baseline CI",
        ],
    );
    git(&bare, &["update-ref", "refs/heads/dev", &setup]);
    push(&dir, &url, false).await.unwrap();
    assert_eq!(git(&bare, &["rev-parse", "refs/heads/dev"]), setup);
    assert_eq!(git(&dir, &["rev-parse", "refs/remotes/origin/dev"]), setup);
    assert_eq!(git(&dir, &["rev-parse", "HEAD"]), pushed);
}

#[tokio::test]
async fn a_repository_keeps_its_history_and_its_branch_goes_up_as_the_base_branch() {
    let tmp = tempfile::tempdir().unwrap();
    let (bare, url) = remote(tmp.path());
    let dir = tmp.path().join("project");
    write(&dir, "a.txt", "1");
    git(&dir, &["init", "--quiet"]);
    git(&dir, &["add", "a.txt"]);
    git(&dir, &["commit", "--quiet", "-m", "one"]);
    write(&dir, "a.txt", "2");
    git(&dir, &["commit", "--quiet", "-am", "two"]);
    write(&dir, "draft.txt", "not committed");

    let FolderCheck::Publish {
        init,
        commit,
        uncommitted,
        branch,
        files,
        ..
    } = check(&dir, BASE, NAME)
    else {
        panic!("not publishable")
    };
    assert!(!init && !commit && uncommitted);
    assert_eq!(branch.as_deref(), Some("main"));
    assert_eq!(files, 1);

    push(&dir, &url, false).await.unwrap();
    assert_eq!(git(&bare, &["rev-list", "--count", "dev"]), "2");
    assert_eq!(
        git(&bare, &["rev-parse", "dev"]),
        git(&dir, &["rev-parse", "HEAD"])
    );
    // The checked-out branch keeps its name; only the forge's branch is the base branch.
    assert_eq!(git(&dir, &["symbolic-ref", "--short", "HEAD"]), "main");
    assert!(dir.join("draft.txt").exists());
}

#[tokio::test]
async fn a_forge_branch_with_other_commits_is_never_overwritten() {
    let tmp = tempfile::tempdir().unwrap();
    let (bare, url) = remote(tmp.path());
    let other = tmp.path().join("other");
    write(&other, "x.txt", "x");
    git(&other, &["init", "--quiet"]);
    git(&other, &["add", "x.txt"]);
    git(&other, &["commit", "--quiet", "-m", "theirs"]);
    git(&other, &["push", "--quiet", &url, "HEAD:refs/heads/dev"]);
    let theirs = git(&bare, &["rev-parse", "dev"]);

    let dir = tmp.path().join("project");
    write(&dir, "README.md", "mine");
    let err = push(&dir, &url, false).await.unwrap_err();
    assert_eq!(err.code(), "push_rejected", "{err:?}");
    assert_eq!(git(&bare, &["rev-parse", "dev"]), theirs);
}

#[tokio::test]
async fn an_empty_repository_without_commits_gets_its_first_commit() {
    let tmp = tempfile::tempdir().unwrap();
    let (bare, url) = remote(tmp.path());
    let dir = tmp.path().join("project");
    write(&dir, "README.md", "hi");
    git(&dir, &["init", "--quiet"]);
    assert!(matches!(
        check(&dir, BASE, NAME),
        FolderCheck::Publish {
            init: false,
            commit: true,
            files: 1,
            ..
        }
    ));
    push(&dir, &url, false).await.unwrap();
    assert_eq!(git(&bare, &["rev-list", "--count", "dev"]), "1");
}
