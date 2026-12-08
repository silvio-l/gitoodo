//! Status and label changes from the Leitstand (#201) against recorded-shape API responses of all
//! three forge families: which label calls go out, in which order, and how refusals come back.

#![expect(
    clippy::unwrap_used,
    reason = "test helpers outside #[test] functions are not covered by clippy.toml"
)]

use std::time::Duration;

use gitoodo_core::answer::AnswerError;
use gitoodo_core::forge::RetryPolicy;
use gitoodo_core::forge::gitea::GiteaAdapter;
use gitoodo_core::forge::github::GithubAdapter;
use gitoodo_core::forge::gitlab::GitLabAdapter;
use gitoodo_core::labels::{LabelChange, change_labels, issue_labels, set_status};
use gitoodo_core::model::IssueKind;
use gitoodo_core::status::{Status, StatusMapping};
use gitoodo_core::sync::SnapshotError;
use serde_json::{Value, json};
use wiremock::matchers::{body_json, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const TOKEN: &str = "s3cr3t-token-value";

const FAST: RetryPolicy = RetryPolicy {
    max_retries: 2,
    base_delay: Duration::from_millis(1),
    max_delay: Duration::from_millis(50),
};

async fn reply(server: &MockServer, m: &str, p: &str, status: u16, body: Value) {
    Mock::given(method(m))
        .and(path(p))
        .respond_with(ResponseTemplate::new(status).set_body_json(body))
        .mount(server)
        .await;
}

/// `m p` with `body` must arrive exactly once.
async fn expect_once(server: &MockServer, m: &str, p: &str, body: Value, status: u16) {
    Mock::given(method(m))
        .and(path(p))
        .and(body_json(body))
        .respond_with(ResponseTemplate::new(status).set_body_json(json!({})))
        .expect(1)
        .mount(server)
        .await;
}

fn names(labels: &[&str]) -> Vec<String> {
    labels.iter().map(|s| (*s).to_owned()).collect()
}

// ---------------------------------------------------------------- Gitea / Forgejo

fn gitea(server: &MockServer) -> GiteaAdapter {
    GiteaAdapter::new(&server.uri(), TOKEN)
        .unwrap()
        .with_retry(FAST)
}

async fn gitea_issue(server: &MockServer, labels: &[&str]) {
    reply(
        server,
        "GET",
        "/api/v1/user/repos",
        200,
        json!([{"full_name": "acme/app", "id": 7, "html_url": "http://internal/acme/app",
                "owner": {"login": "acme"}}]),
    )
    .await;
    let labels: Vec<Value> = labels.iter().map(|l| json!({"name": l})).collect();
    reply(
        server,
        "GET",
        "/api/v1/repos/acme/app/issues/3",
        200,
        json!({
            "number": 3, "title": "Fix it", "body": "", "state": "open", "labels": labels,
            "assignees": [], "user": {"login": "bot"}, "comments": 0,
            "updated_at": "2026-11-09T10:00:00Z", "html_url": "http://internal/acme/app/issues/3"
        }),
    )
    .await;
    reply(server, "GET", "/api/v1/orgs/acme/labels", 404, json!({})).await;
}

fn gitea_label(id: u64, name: &str, color: &str) -> Value {
    json!({"id": id, "name": name, "color": color, "description": ""})
}

#[tokio::test]
async fn gitea_status_change_creates_the_missing_label_then_swaps() {
    let server = MockServer::start().await;
    gitea_issue(&server, &["bug", "status/in-progress"]).await;
    let before = json!([
        gitea_label(11, "bug", "ee0701"),
        gitea_label(12, "status/in-progress", "fbca04")
    ]);
    let after = json!([
        gitea_label(11, "bug", "ee0701"),
        gitea_label(12, "status/in-progress", "fbca04"),
        gitea_label(13, "status/in-review", "1d76db")
    ]);
    // The first lookup misses the new status label, so adding it is refused and it gets created.
    Mock::given(method("GET"))
        .and(path("/api/v1/repos/acme/app/labels"))
        .respond_with(ResponseTemplate::new(200).set_body_json(before))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    reply(&server, "GET", "/api/v1/repos/acme/app/labels", 200, after).await;
    expect_once(
        &server,
        "POST",
        "/api/v1/repos/acme/app/labels",
        json!({"name": "status/in-review", "color": "#1d76db", "description": ""}),
        201,
    )
    .await;
    expect_once(
        &server,
        "POST",
        "/api/v1/repos/acme/app/issues/3/labels",
        json!({"labels": [13]}),
        200,
    )
    .await;
    Mock::given(method("DELETE"))
        .and(path("/api/v1/repos/acme/app/issues/3/labels/12"))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&server)
        .await;
    let change = set_status(
        &gitea(&server),
        "acme/app",
        3,
        IssueKind::Issue,
        Status::InReview,
        &StatusMapping::default(),
    )
    .await
    .unwrap();
    assert_eq!(change.add, names(&["status/in-review"]));
    assert_eq!(change.remove, names(&["status/in-progress"]));
}

#[tokio::test]
async fn gitea_issue_labels_lists_current_and_repo_labels_with_status() {
    let server = MockServer::start().await;
    gitea_issue(&server, &["bug"]).await;
    reply(
        &server,
        "GET",
        "/api/v1/repos/acme/app/labels",
        200,
        json!([
            gitea_label(12, "doing", "fbca04"),
            gitea_label(11, "Bug", "ee0701")
        ]),
    )
    .await;
    let mapping = StatusMapping([("doing".to_owned(), Status::InProgress)].into());
    let got = issue_labels(&gitea(&server), "acme/app", 3, IssueKind::Issue, &mapping)
        .await
        .unwrap();
    assert_eq!(got.current, names(&["bug"]));
    let listed: Vec<(&str, &str, Option<Status>)> = got
        .available
        .iter()
        .map(|l| (l.name.as_str(), l.color.as_str(), l.status))
        .collect();
    assert_eq!(
        listed,
        [
            ("Bug", "ee0701", None),
            ("doing", "fbca04", Some(Status::InProgress))
        ]
    );
}

// ---------------------------------------------------------------- GitHub

fn github(server: &MockServer) -> GithubAdapter {
    GithubAdapter::new(&server.uri(), TOKEN)
        .unwrap()
        .with_retry(FAST)
}

async fn github_issue(server: &MockServer, labels: &[&str]) {
    reply(
        server,
        "GET",
        "/api/v3/user/repos",
        200,
        json!([{"full_name": "acme/app", "id": 7, "html_url": "http://internal/acme/app",
                "owner": {"login": "acme"}}]),
    )
    .await;
    let labels: Vec<Value> = labels.iter().map(|l| json!({"name": l})).collect();
    reply(
        server,
        "GET",
        "/api/v3/repos/acme/app/issues/3",
        200,
        json!({
            "number": 3, "title": "Fix it", "body": "", "state": "open", "labels": labels,
            "assignees": [], "user": {"login": "bot"}, "comments": 0,
            "updated_at": "2026-11-09T10:00:00Z", "html_url": "http://internal/acme/app/issues/3"
        }),
    )
    .await;
}

#[tokio::test]
async fn github_status_change_adds_the_new_and_removes_the_old_label() {
    let server = MockServer::start().await;
    github_issue(&server, &["status/blocked", "bug"]).await;
    expect_once(
        &server,
        "POST",
        "/api/v3/repos/acme/app/issues/3/labels",
        json!({"labels": ["status/open"]}),
        200,
    )
    .await;
    Mock::given(method("DELETE"))
        .and(path(
            "/api/v3/repos/acme/app/issues/3/labels/status%2Fblocked",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
        .expect(1)
        .mount(&server)
        .await;
    let change = set_status(
        &github(&server),
        "acme/app",
        3,
        IssueKind::Issue,
        Status::Open,
        &StatusMapping::default(),
    )
    .await
    .unwrap();
    assert_eq!(change.remove, names(&["status/blocked"]));
}

#[tokio::test]
async fn github_label_change_adds_and_removes_by_name() {
    let server = MockServer::start().await;
    github_issue(&server, &[]).await;
    expect_once(
        &server,
        "POST",
        "/api/v3/repos/acme/app/issues/3/labels",
        json!({"labels": ["ui"]}),
        200,
    )
    .await;
    Mock::given(method("DELETE"))
        .and(path("/api/v3/repos/acme/app/issues/3/labels/bug"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
        .expect(1)
        .mount(&server)
        .await;
    let change = LabelChange {
        add: names(&["ui", " ui"]),
        remove: names(&["bug"]),
    };
    let done = change_labels(&github(&server), "acme/app", 3, IssueKind::Issue, change)
        .await
        .unwrap();
    assert_eq!(done.add, names(&["ui"]));
}

#[tokio::test]
async fn github_missing_permission_names_the_scope_and_removes_nothing() {
    let server = MockServer::start().await;
    github_issue(&server, &["status/blocked"]).await;
    Mock::given(method("POST"))
        .and(path("/api/v3/repos/acme/app/issues/3/labels"))
        .respond_with(
            ResponseTemplate::new(403)
                .insert_header("x-accepted-oauth-scopes", "repo")
                .set_body_json(json!({"message": "Resource not accessible"})),
        )
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&server)
        .await;
    let err = set_status(
        &github(&server),
        "acme/app",
        3,
        IssueKind::Issue,
        Status::InProgress,
        &StatusMapping::default(),
    )
    .await
    .unwrap_err();
    assert!(
        matches!(&err, AnswerError::Forge(SnapshotError::MissingScope(s)) if s == "repo"),
        "{err:?}"
    );
    assert!(!format!("{err:?}").contains(TOKEN));
}

#[tokio::test]
async fn empty_label_change_is_invalid_without_a_request() {
    let server = MockServer::start().await;
    let change = LabelChange {
        add: names(&[" "]),
        remove: Vec::new(),
    };
    let err = change_labels(&github(&server), "acme/app", 3, IssueKind::Issue, change)
        .await
        .unwrap_err();
    assert!(matches!(err, AnswerError::Invalid(_)));
    assert!(server.received_requests().await.unwrap().is_empty());
}

// ---------------------------------------------------------------- GitLab

fn gitlab(server: &MockServer) -> GitLabAdapter {
    GitLabAdapter::new(&server.uri(), TOKEN)
        .unwrap()
        .with_retry(FAST)
}

fn gitlab_issue(labels: &[&str]) -> Value {
    json!({
        "iid": 3, "title": "Fix it", "description": "", "state": "opened", "labels": labels,
        "assignees": [], "author": {"username": "bot"}, "user_notes_count": 0,
        "updated_at": "2026-11-09T10:00:00Z", "web_url": "http://internal/acme/app/-/issues/3"
    })
}

#[tokio::test]
async fn gitlab_status_change_uses_the_mapped_label() {
    let server = MockServer::start().await;
    reply(
        &server,
        "GET",
        "/api/v4/projects",
        200,
        json!([{"id": 7, "path_with_namespace": "acme/app", "web_url": "http://internal/acme/app"}]),
    )
    .await;
    reply(
        &server,
        "GET",
        "/api/v4/projects/7/issues/3",
        200,
        gitlab_issue(&["status/open", "bug"]),
    )
    .await;
    Mock::given(method("PUT"))
        .and(path("/api/v4/projects/7/issues/3"))
        .and(body_json(json!({"add_labels": "doing"})))
        .respond_with(ResponseTemplate::new(200).set_body_json(gitlab_issue(&["doing"])))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path("/api/v4/projects/7/issues/3"))
        .and(body_json(json!({"remove_labels": "status/open"})))
        .respond_with(ResponseTemplate::new(200).set_body_json(gitlab_issue(&["doing"])))
        .expect(1)
        .mount(&server)
        .await;
    let mapping = StatusMapping([("doing".to_owned(), Status::InProgress)].into());
    let change = set_status(
        &gitlab(&server),
        "acme/app",
        3,
        IssueKind::Issue,
        Status::InProgress,
        &mapping,
    )
    .await
    .unwrap();
    assert_eq!(change.add, names(&["doing"]));
}
