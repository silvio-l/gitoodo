//! `gitoodo worker pr` against the three forge adapters (mocked HTTP) and `worker push` against a
//! local bare repository: closing line, branch mapping, refusals, and token hygiene.

#![expect(clippy::unwrap_used, reason = "tests")]

use std::path::Path;
use std::process::Command;

use gitoodo_core::forge::gitea::GiteaAdapter;
use gitoodo_core::forge::github::GithubAdapter;
use gitoodo_core::forge::gitlab::GitLabAdapter;
use gitoodo_core::forge::{ForgeAdapter, ForgeError};
use gitoodo_core::model::{IssueKind, Repo};
use gitoodo_core::secrets::Token;
use gitoodo_core::worker_pr::{
    PullText, WorkerPrError, ensure_committed, open_or_reuse_pr, open_pr, push_branch,
    uncommitted_text,
};
use serde_json::{Value, json};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const TOKEN: &str = "s3cr3t-token-value";

fn repo() -> Repo {
    Repo {
        full_name: "acme/app".into(),
        owner: "acme".into(),
        size_kb: None,
        forge_id: 7,
        html_url: "http://internal/acme/app".into(),
    }
}

fn issue_json(n: u64) -> Value {
    json!({
        "number": n, "iid": n, "title": "Fix it", "body": "", "description": "", "state": "open",
        "labels": [], "assignees": [], "user": {"login": "bot"}, "author": {"username": "bot"},
        "comments": 0, "user_notes_count": 0, "updated_at": "2026-11-09T10:00:00Z",
        "html_url": format!("http://internal/acme/app/pulls/{n}"),
        "web_url": format!("http://internal/acme/app/-/merge_requests/{n}"),
        "pull_request": {"merged": false, "url": "x"}
    })
}

async fn mount(server: &MockServer, m: &str, p: &str, status: u16, body: Value) {
    Mock::given(method(m))
        .and(path(p))
        .respond_with(ResponseTemplate::new(status).set_body_json(body))
        .mount(server)
        .await;
}

/// The JSON body of the single POST the adapter sent.
async fn posted(server: &MockServer) -> String {
    let requests = server.received_requests().await.unwrap();
    let post = requests
        .iter()
        .find(|r| r.method.as_str() == "POST")
        .unwrap();
    String::from_utf8(post.body.clone()).unwrap()
}

async fn check(adapter: &dyn ForgeAdapter, server: &MockServer) {
    let pull = open_pr(
        adapter,
        &repo(),
        7,
        "gitoodo/7-fix",
        ("dev", &[]),
        "Fix it (#7)",
        "Did it.",
    )
    .await
    .unwrap();
    assert_eq!(pull.kind, IssueKind::Pull);
    let body = posted(server).await;
    assert!(body.contains("Did it.\\n\\nCloses #7"), "{body}");
    assert!(
        body.contains("gitoodo/7-fix") && body.contains("dev"),
        "{body}"
    );
    assert!(!body.contains(TOKEN));
}

#[tokio::test]
async fn pr_opens_with_closing_line_on_all_forges() {
    let gitea = MockServer::start().await;
    mount(
        &gitea,
        "POST",
        "/api/v1/repos/acme/app/pulls",
        201,
        json!({"number": 8}),
    )
    .await;
    mount(
        &gitea,
        "GET",
        "/api/v1/repos/acme/app/issues/8",
        200,
        issue_json(8),
    )
    .await;
    check(&GiteaAdapter::new(&gitea.uri(), TOKEN).unwrap(), &gitea).await;

    let github = MockServer::start().await;
    mount(
        &github,
        "POST",
        "/api/v3/repos/acme/app/pulls",
        201,
        json!({"number": 8}),
    )
    .await;
    mount(
        &github,
        "GET",
        "/api/v3/repos/acme/app/issues/8",
        200,
        issue_json(8),
    )
    .await;
    check(&GithubAdapter::new(&github.uri(), TOKEN).unwrap(), &github).await;

    let gitlab = MockServer::start().await;
    mount(
        &gitlab,
        "POST",
        "/api/v4/projects/7/merge_requests",
        201,
        json!({"iid": 8}),
    )
    .await;
    mount(
        &gitlab,
        "GET",
        "/api/v4/projects/7/merge_requests/8",
        200,
        issue_json(8),
    )
    .await;
    check(&GitLabAdapter::new(&gitlab.uri(), TOKEN).unwrap(), &gitlab).await;
}

#[tokio::test]
async fn existing_pull_is_a_forge_refusal_without_token() {
    let server = MockServer::start().await;
    mount(
        &server,
        "POST",
        "/api/v1/repos/acme/app/pulls",
        409,
        json!({"message": format!("pull request already exists ({TOKEN})")}),
    )
    .await;
    let adapter = GiteaAdapter::new(&server.uri(), TOKEN).unwrap();
    let err = open_pr(
        &adapter,
        &repo(),
        7,
        "gitoodo/7-fix",
        ("dev", &["main".into()]),
        "T",
        "",
    )
    .await
    .unwrap_err();
    assert!(matches!(
        err,
        WorkerPrError::Forge(ForgeError::Rejected { .. })
    ));
    assert!(!err.to_string().contains(TOKEN), "{err}");
    assert!(!format!("{err:?}").contains(TOKEN));
}

#[tokio::test]
async fn protected_branch_never_reaches_the_forge() {
    let server = MockServer::start().await;
    let adapter = GiteaAdapter::new(&server.uri(), TOKEN).unwrap();
    for head in ["dev", "main", "HEAD"] {
        let err = open_pr(
            &adapter,
            &repo(),
            7,
            head,
            ("dev", &["main".into()]),
            "T",
            "",
        )
        .await;
        assert!(matches!(err, Err(WorkerPrError::Invalid(_))), "{head}");
    }
    assert!(server.received_requests().await.unwrap().is_empty());
}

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

#[tokio::test]
async fn push_is_fast_forward_only_and_leaves_no_token_in_the_worktree() {
    let tmp = tempfile::tempdir().unwrap();
    let bare = tmp.path().join("remote.git");
    let work = tmp.path().join("work");
    std::fs::create_dir_all(&work).unwrap();
    git(
        tmp.path(),
        &["init", "--bare", "-b", "dev", bare.to_str().unwrap()],
    );
    git(&work, &["init", "-b", "gitoodo/7-fix"]);
    git(&work, &["commit", "--allow-empty", "-m", "one"]);
    let url = format!("file://{}", bare.display());
    let token = Token::new(TOKEN);
    let helper = Path::new("/usr/bin/true");

    push_branch(&work, &url, "gitoodo/7-fix", "bot", &token, helper)
        .await
        .unwrap();
    assert!(git(&bare, &["branch", "--list", "gitoodo/7-fix"]).contains("gitoodo/7-fix"));

    // A diverged history is refused: no force push.
    git(
        &work,
        &["commit", "--amend", "--allow-empty", "-m", "rewritten"],
    );
    let err = push_branch(&work, &url, "gitoodo/7-fix", "bot", &token, helper)
        .await
        .unwrap_err();
    assert!(matches!(err, WorkerPrError::Git(_)));
    assert!(!err.to_string().contains(TOKEN));

    let config = std::fs::read_to_string(work.join(".git/config")).unwrap();
    assert!(!config.contains(TOKEN) && !config.contains(&url));
}

/// A plain `worker pr` without `--title` or `--body`.
const PLAIN: PullText<'static> = PullText {
    title: "T",
    title_given: false,
    body: "",
    promises: "",
};

/// One open pull request on the mocked forge: its number, head branch and description.
struct Open<'a> {
    number: u64,
    head: &'a str,
    body: &'a str,
}

/// A Forgejo/Gitea server that refuses a new pull request (409, one is open from the branch) and
/// lists `pulls` as open. Each can be read and updated.
async fn server_with(pulls: &[Open<'_>]) -> MockServer {
    let server = MockServer::start().await;
    mount(
        &server,
        "POST",
        "/api/v1/repos/acme/app/pulls",
        409,
        json!({"message": format!("pull request already exists ({TOKEN})")}),
    )
    .await;
    let listed: Vec<Value> = pulls
        .iter()
        .map(|p| {
            json!({"number": p.number, "title": "pr", "body": p.body,
                   "html_url": format!("http://internal/acme/app/pulls/{}", p.number),
                   "mergeable": true, "head": {"ref": p.head, "sha": format!("h{}", p.number)}})
        })
        .collect();
    mount(
        &server,
        "GET",
        "/api/v1/repos/acme/app/pulls",
        200,
        json!(listed),
    )
    .await;
    for p in pulls {
        mount(
            &server,
            "GET",
            &format!("/api/v1/repos/acme/app/commits/h{}/status", p.number),
            200,
            json!({"state": "success", "total_count": 0, "statuses": []}),
        )
        .await;
        let mut item = issue_json(p.number);
        item["body"] = json!(p.body);
        item["title"] = json!("pr");
        let path = format!("/api/v1/repos/acme/app/issues/{}", p.number);
        mount(&server, "GET", &path, 200, item.clone()).await;
        mount(&server, "PATCH", &path, 201, item).await;
    }
    server
}

/// A Forgejo/Gitea server where the pull request from `head` closing `closes` is already open.
async fn server_with_open_pull(head: &str, closes: &[u64]) -> MockServer {
    let bodies: Vec<String> = closes.iter().map(|n| format!("Closes #{n}")).collect();
    let pulls: Vec<Open<'_>> = bodies
        .iter()
        .enumerate()
        .map(|(i, body)| Open {
            number: 12 + i as u64,
            head,
            body,
        })
        .collect();
    server_with(&pulls).await
}

/// The JSON bodies of the PATCH requests the adapter sent.
async fn patches(server: &MockServer) -> Vec<Value> {
    server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|r| r.method.as_str() == "PATCH")
        .map(|r| serde_json::from_slice(&r.body).unwrap())
        .collect()
}

#[tokio::test]
async fn a_repeated_pr_returns_the_pull_request_that_is_already_open() {
    let server = server_with_open_pull("gitoodo/7-fix", &[7]).await;
    let adapter = GiteaAdapter::new(&server.uri(), TOKEN).unwrap();
    let opened = open_or_reuse_pr(&adapter, &repo(), 7, "gitoodo/7-fix", ("dev", &[]), PLAIN)
        .await
        .unwrap();
    assert!(opened.existing);
    assert_eq!(opened.pull.number, 12);
    // Nothing to change: the title came from the issue, the description closes the issue.
    assert!(opened.adopted.is_empty());
    assert!(patches(&server).await.is_empty());
}

/// #1605 (whispaste #628): an older pull request from another branch also closes the issue; the
/// one from the worker's branch is still found and adopted, not refused.
#[tokio::test]
async fn the_branch_decides_even_when_another_pull_request_closes_the_issue() {
    let server = server_with(&[
        Open {
            number: 2080,
            head: "gitoodo/628-search",
            body: "Search.\n\nCloses #628",
        },
        Open {
            number: 1339,
            head: "feat/628-inhaltssuche",
            body: "Closes #628",
        },
    ])
    .await;
    let adapter = GiteaAdapter::new(&server.uri(), TOKEN).unwrap();
    let opened = open_or_reuse_pr(
        &adapter,
        &repo(),
        628,
        "gitoodo/628-search",
        ("dev", &[]),
        PLAIN,
    )
    .await
    .unwrap();
    assert!(opened.existing);
    assert_eq!(opened.pull.number, 2080);
}

/// An open pull request from the worker's branch that does not close the issue yet is adopted
/// and linked: its description gets the closing line; the worker's own title replaces its title.
#[tokio::test]
async fn an_adopted_pull_request_is_linked_and_takes_the_workers_title() {
    let server = server_with(&[Open {
        number: 12,
        head: "gitoodo/7-fix",
        body: "Work in progress.",
    }])
    .await;
    let adapter = GiteaAdapter::new(&server.uri(), TOKEN).unwrap();
    let text = PullText {
        title: "fix: it works (#7)",
        title_given: true,
        body: "",
        promises: "",
    };
    let opened = open_or_reuse_pr(&adapter, &repo(), 7, "gitoodo/7-fix", ("dev", &[]), text)
        .await
        .unwrap();
    assert!(opened.existing);
    assert_eq!(opened.adopted, vec!["title", "closing line"]);
    let sent = patches(&server).await;
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0]["title"], "fix: it works (#7)");
    assert_eq!(sent[0]["body"], "Work in progress.\n\nCloses #7");
    assert!(!sent[0].to_string().contains(TOKEN));
}

#[tokio::test]
async fn a_refusal_stays_a_refusal_when_no_pull_request_from_the_branch_is_open() {
    // Open from another branch: not this worker's pull request, even though it closes the issue.
    let server = server_with_open_pull("gitoodo/8-other", &[7]).await;
    let adapter = GiteaAdapter::new(&server.uri(), TOKEN).unwrap();
    let err = open_or_reuse_pr(&adapter, &repo(), 7, "gitoodo/7-fix", ("dev", &[]), PLAIN)
        .await
        .unwrap_err();
    assert!(matches!(
        err,
        WorkerPrError::Forge(ForgeError::Rejected { status: 409, .. })
    ));
    assert!(!err.to_string().contains(TOKEN), "{err}");
    assert!(patches(&server).await.is_empty());
}

#[tokio::test]
async fn a_new_pull_request_is_not_marked_existing() {
    let server = MockServer::start().await;
    mount(
        &server,
        "POST",
        "/api/v1/repos/acme/app/pulls",
        201,
        json!({"number": 13}),
    )
    .await;
    mount(
        &server,
        "GET",
        "/api/v1/repos/acme/app/issues/13",
        200,
        issue_json(13),
    )
    .await;
    let adapter = GiteaAdapter::new(&server.uri(), TOKEN).unwrap();
    let opened = open_or_reuse_pr(&adapter, &repo(), 7, "gitoodo/7-fix", ("dev", &[]), PLAIN)
        .await
        .unwrap();
    assert!(!opened.existing);
    assert_eq!(opened.pull.number, 13);
}

#[tokio::test]
async fn uncommitted_changes_refuse_the_delivery_until_they_are_committed() {
    let tmp = tempfile::tempdir().unwrap();
    let work = tmp.path();
    git(work, &["init", "-b", "gitoodo/7-fix"]);
    std::fs::write(work.join("a.txt"), "one").unwrap();
    git(work, &["add", "a.txt"]);
    git(work, &["commit", "-m", "one"]);
    ensure_committed(work).await.unwrap();

    // An edit to a tracked file, a staged file and a new untracked file each refuse.
    std::fs::write(work.join("a.txt"), "two").unwrap();
    let err = ensure_committed(work).await.unwrap_err();
    let WorkerPrError::Uncommitted { paths, more } = &err else {
        panic!("a modified tracked file must refuse: {err:?}");
    };
    assert_eq!((paths.as_slice(), *more), (&["M a.txt".to_owned()][..], 0));
    // The worker reads the cause, the fix and the file.
    let text = err.worker_text().expect("Gitoodo's own text");
    assert!(
        text.contains("not committed")
            && text.contains("git add -A && git commit")
            && text.contains("`gitoodo worker pr` again")
            && text.contains("a.txt"),
        "{text}"
    );
    git(work, &["checkout", "a.txt"]);

    // At most ten files are named, then how many more.
    for i in 0..12 {
        std::fs::write(work.join(format!("n{i:02}.txt")), "n").unwrap();
    }
    let Err(WorkerPrError::Uncommitted { paths, more }) = ensure_committed(work).await else {
        panic!("new files must refuse");
    };
    assert_eq!((paths.len(), more), (10, 2));
    assert!(uncommitted_text(&paths, more).ends_with("… and 2 more"));
    for i in 0..12 {
        std::fs::remove_file(work.join(format!("n{i:02}.txt"))).unwrap();
    }

    std::fs::write(work.join("b.txt"), "new").unwrap();
    assert!(ensure_committed(work).await.is_err(), "untracked file");
    git(work, &["add", "b.txt"]);
    assert!(ensure_committed(work).await.is_err(), "staged file");

    git(work, &["commit", "-m", "two"]);
    ensure_committed(work).await.unwrap();

    // Ignored files do not count.
    std::fs::write(work.join(".gitignore"), "out/\n").unwrap();
    git(work, &["add", ".gitignore"]);
    git(work, &["commit", "-m", "ignore"]);
    std::fs::create_dir(work.join("out")).unwrap();
    std::fs::write(work.join("out/x"), "x").unwrap();
    ensure_committed(work).await.unwrap();
}
