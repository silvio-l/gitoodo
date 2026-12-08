//! Partial clones end to end (#755): the clone Gitoodo makes (`--filter=blob:none`, optionally
//! borrowing objects from a local copy) against a local bare repository serves the whole worker
//! path: base fetch, worktree, `git ls-files`, commit, push and the pull request (mocked forge).

#![expect(clippy::unwrap_used, reason = "tests")]

use std::path::Path;
use std::process::Command;
use std::sync::{Arc, Mutex};

use gitoodo_core::forge::gitea::GiteaAdapter;
use gitoodo_core::model::{IssueKind, Repo};
use gitoodo_core::orchestration::dispatch::worktree::{self, Auth};
use gitoodo_core::repo_clone::{clone_with_progress, tracked_files};
use gitoodo_core::secrets::Token;
use gitoodo_core::worker_pr::{fetch_base, open_pr, push_branch};
use serde_json::json;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const TOKEN: &str = "partial-clone-test-token";

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@t"])
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}: {out:?}");
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// A bare "server" repository that serves partial clones, with history on `dev`, and the working
/// copy it was made from (a user's own checkout of the same repository).
fn server(root: &Path) -> (std::path::PathBuf, std::path::PathBuf, String) {
    let work = root.join("work");
    std::fs::create_dir_all(&work).unwrap();
    git(&work, &["init", "--quiet", "-b", "dev"]);
    for i in 0..3 {
        std::fs::create_dir_all(work.join("src")).unwrap();
        std::fs::write(
            work.join(format!("src/f{i}.txt")),
            format!("v{i}\n").repeat(200),
        )
        .unwrap();
        std::fs::write(work.join("README.md"), format!("readme {i}\n")).unwrap();
        git(&work, &["add", "-A"]);
        git(&work, &["commit", "--quiet", "-m", &format!("c{i}")]);
    }
    let bare = root.join("server/acme/app.git");
    std::fs::create_dir_all(bare.parent().unwrap()).unwrap();
    git(
        root,
        &[
            "clone",
            "--quiet",
            "--bare",
            work.to_str().unwrap(),
            bare.to_str().unwrap(),
        ],
    );
    git(&bare, &["config", "uploadpack.allowFilter", "true"]);
    git(&bare, &["config", "uploadpack.allowAnySHA1InWant", "true"]);
    let url = format!("file://{}", bare.display());
    (work, bare, url)
}

/// Objects the clone knows of but does not hold (the file contents left on the server).
fn missing_objects(clone: &Path) -> usize {
    git(
        clone,
        &["rev-list", "--objects", "--all", "--missing=print"],
    )
    .lines()
    .filter(|l| l.starts_with('?'))
    .count()
}

async fn partial_clone_serves_the_worker_path(borrow: bool) {
    let tmp = tempfile::tempdir().unwrap();
    let (work, bare, url) = server(tmp.path());
    let token = Token::new(TOKEN);
    // The askpass helper is never asked over `file://`; any plain program path will do.
    let helper = Path::new("/usr/bin/true");
    let clone = tmp.path().join("clones/acme/app");

    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&seen);
    clone_with_progress(
        &url,
        &clone,
        borrow.then_some(work.as_path()),
        ("bot", &token, helper),
        move |p| log.lock().unwrap().push(p),
    )
    .await
    .unwrap();
    let seen = seen.lock().unwrap().clone();
    assert_eq!(seen.last(), Some(&100), "progress ends at 100: {seen:?}");
    assert!(seen.windows(2).all(|w| w[0] < w[1]), "rising: {seen:?}");
    assert_eq!(
        git(&clone, &["config", "remote.origin.promisor"]).trim(),
        "true"
    );
    assert_eq!(
        git(&clone, &["config", "remote.origin.partialclonefilter"]).trim(),
        "blob:none"
    );
    let alternates = clone.join(".git/objects/info/alternates");
    assert_eq!(
        alternates.exists(),
        borrow,
        "objects borrowed only when asked"
    );
    if !borrow {
        assert!(
            missing_objects(&clone) > 0,
            "older file contents stay on the server"
        );
    }
    assert_eq!(
        git(&clone, &["remote", "get-url", "origin"]).trim(),
        url,
        "origin is the plain URL"
    );
    assert!(
        tracked_files(&clone)
            .unwrap()
            .contains(&"src/f2.txt".to_owned())
    );

    // New work on the server; the dispatcher fetches the base from the explicit URL.
    std::fs::write(work.join("src/new.txt"), "new\n").unwrap();
    git(&work, &["add", "-A"]);
    git(&work, &["commit", "--quiet", "-m", "c3"]);
    git(&work, &["push", "--quiet", bare.to_str().unwrap(), "dev"]);
    fetch_base(&clone, &url, "dev", ("bot", &token, helper))
        .await
        .unwrap();

    // The worktree is cut from the fetched base; its checkout fetches what it lacks.
    let wt = tmp.path().join("worktrees/app/7");
    let auth = Auth {
        user: "bot",
        token: &token,
        askpass: helper,
        url: &url,
    };
    let branch = "gitoodo/7-partial";
    tokio::task::block_in_place(|| {
        worktree::create_as(&clone, &wt, branch, "dev", false, Some(&auth))
    })
    .unwrap();
    assert_eq!(
        std::fs::read_to_string(wt.join("src/new.txt")).unwrap(),
        "new\n"
    );
    assert_eq!(
        std::fs::read_to_string(wt.join("src/f0.txt")).unwrap(),
        "v0\n".repeat(200)
    );
    let files = tracked_files(&wt).unwrap();
    assert!(files.contains(&"src/new.txt".to_owned()), "{files:?}");
    // A worker looks at history: older contents arrive on demand.
    assert_eq!(git(&wt, &["show", "HEAD~2:README.md"]).trim(), "readme 1");

    // The worker's change, pushed with the account like `gitoodo worker push`.
    std::fs::write(wt.join("src/change.txt"), "change\n").unwrap();
    git(&wt, &["add", "src/change.txt"]);
    git(&wt, &["commit", "--quiet", "-m", "worker change"]);
    push_branch(&wt, &url, branch, "bot", &token, helper)
        .await
        .unwrap();
    assert_eq!(
        git(&bare, &["rev-parse", branch]).trim(),
        git(&wt, &["rev-parse", "HEAD"]).trim()
    );
    assert_eq!(
        git(&bare, &["show", &format!("{branch}:src/change.txt")]).trim(),
        "change"
    );

    // And the pull request of the pushed branch.
    let forge = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/v1/repos/acme/app/pulls"))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({"number": 8})))
        .mount(&forge)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v1/repos/acme/app/issues/8"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "number": 8, "title": "Partial (#7)", "body": "", "state": "open", "labels": [],
            "assignees": [], "user": {"login": "bot"}, "comments": 0,
            "updated_at": "2026-11-16T10:00:00Z",
            "html_url": "http://internal/acme/app/pulls/8",
            "pull_request": {"merged": false, "url": "x"}
        })))
        .mount(&forge)
        .await;
    let adapter = GiteaAdapter::new(&forge.uri(), TOKEN).unwrap();
    let repo = Repo {
        full_name: "acme/app".into(),
        owner: "acme".into(),
        forge_id: 7,
        html_url: "http://internal/acme/app".into(),
        size_kb: None,
    };
    let pull = open_pr(
        &adapter,
        &repo,
        7,
        branch,
        ("dev", &[]),
        "Partial (#7)",
        "Done.",
    )
    .await
    .unwrap();
    assert_eq!(pull.kind, IssueKind::Pull);

    worktree::remove(&clone, &wt).unwrap();
    let config = std::fs::read_to_string(clone.join(".git/config")).unwrap();
    assert!(!config.contains(TOKEN), "no token in the clone's config");
}

#[tokio::test(flavor = "multi_thread")]
async fn partial_clone_worktree_commit_push_and_pull_request() {
    partial_clone_serves_the_worker_path(false).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn partial_clone_borrowing_from_a_local_copy_works_the_same() {
    partial_clone_serves_the_worker_path(true).await;
}

/// A clone that is dropped half-way leaves nothing running; the caller removes the folder.
#[tokio::test(flavor = "multi_thread")]
async fn a_failed_clone_reports_without_the_token() {
    let tmp = tempfile::tempdir().unwrap();
    let token = Token::new(TOKEN);
    let err = clone_with_progress(
        &format!("file://{}", tmp.path().join("none.git").display()),
        &tmp.path().join("c/app"),
        None,
        ("bot", &token, Path::new("/usr/bin/true")),
        |_| {},
    )
    .await
    .unwrap_err();
    assert!(!err.to_string().contains(TOKEN));
    assert!(!err.to_string().is_empty());
}
