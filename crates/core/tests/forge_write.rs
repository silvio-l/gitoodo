//! Write calls of all three forge families against recorded-shape API responses: labels,
//! assignees, create/edit, open and merge pulls, required checks, retry and token hygiene.

#![expect(
    clippy::unwrap_used,
    reason = "test helpers outside #[test] functions are not covered by clippy.toml"
)]

use std::time::Duration;

use gitoodo_core::forge::gitea::GiteaAdapter;
use gitoodo_core::forge::github::GithubAdapter;
use gitoodo_core::forge::gitlab::GitLabAdapter;
use gitoodo_core::forge::{ForgeAdapter, ForgeError, RetryPolicy};
use gitoodo_core::model::{
    ChecksState, IssueEdit, IssueKind, MergeMethod, NewIssue, NewPull, Repo,
};
use serde_json::{Value, json};
use wiremock::matchers::{body_json, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

const TOKEN: &str = "s3cr3t-token-value";

const FAST: RetryPolicy = RetryPolicy {
    max_retries: 2,
    base_delay: Duration::from_millis(1),
    max_delay: Duration::from_millis(50),
};

fn repo() -> Repo {
    Repo {
        full_name: "acme/app".into(),
        owner: "acme".into(),
        size_kb: None,
        forge_id: 7,
        html_url: "http://internal/acme/app".into(),
    }
}

fn assert_clean(err: &ForgeError) {
    assert!(!err.to_string().contains(TOKEN), "Display leaked: {err}");
    assert!(!format!("{err:?}").contains(TOKEN), "Debug leaked: {err:?}");
}

fn new_issue() -> NewIssue {
    NewIssue {
        title: "Fix it".into(),
        body: "Details".into(),
        labels: vec!["bug".into()],
        assignees: vec!["silvio".into()],
    }
}

fn new_pull() -> NewPull {
    NewPull {
        title: "Fix (#1)".into(),
        body: "Closes #1".into(),
        head: "feat/x".into(),
        base: "dev".into(),
    }
}

async fn ok(server: &MockServer, m: &str, p: &str, status: u16, body: Value) {
    Mock::given(method(m))
        .and(path(p))
        .respond_with(ResponseTemplate::new(status).set_body_json(body))
        .mount(server)
        .await;
}

// ---------------------------------------------------------------- Gitea / Forgejo

fn gitea_issue(n: u64, pull: bool) -> Value {
    let mut v = json!({
        "number": n, "title": "Fix it", "body": "Details", "state": "open",
        "labels": [{"name": "bug"}], "assignees": [{"login": "silvio"}],
        "user": {"login": "bot"}, "comments": 0,
        "updated_at": "2026-11-09T10:00:00Z",
        "html_url": format!("http://internal/acme/app/issues/{n}")
    });
    if pull {
        v["pull_request"] = json!({"merged": false});
    }
    v
}

fn gitea(server: &MockServer) -> GiteaAdapter {
    GiteaAdapter::new(&server.uri(), TOKEN)
        .unwrap()
        .with_retry(FAST)
}

async fn gitea_labels(server: &MockServer) {
    ok(
        server,
        "GET",
        "/api/v1/repos/acme/app/labels",
        200,
        json!([{"id": 11, "name": "bug"}, {"id": 12, "name": "agent:waiting"}]),
    )
    .await;
    ok(server, "GET", "/api/v1/orgs/acme/labels", 404, json!({})).await;
}

#[tokio::test]
async fn gitea_labels_are_set_by_id_and_removed() {
    let server = MockServer::start().await;
    gitea_labels(&server).await;
    Mock::given(method("POST"))
        .and(path("/api/v1/repos/acme/app/issues/3/labels"))
        .and(body_json(json!({"labels": [11, 12]})))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .and(path("/api/v1/repos/acme/app/issues/3/labels/12"))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&server)
        .await;
    let a = gitea(&server);
    let labels = ["bug".to_owned(), "agent:waiting".to_owned()];
    a.add_labels(&repo(), 3, IssueKind::Issue, &labels)
        .await
        .unwrap();
    a.remove_label(&repo(), 3, IssueKind::Issue, "agent:waiting")
        .await
        .unwrap();
    // A label that does not exist is not set, so removing it succeeds.
    a.remove_label(&repo(), 3, IssueKind::Issue, "ghost")
        .await
        .unwrap();
}

#[tokio::test]
async fn gitea_unknown_label_is_rejected_with_reason() {
    let server = MockServer::start().await;
    gitea_labels(&server).await;
    let err = gitea(&server)
        .add_labels(&repo(), 3, IssueKind::Issue, &["nope".to_owned()])
        .await
        .unwrap_err();
    assert!(
        matches!(&err, ForgeError::Rejected { status: 422, message } if message.contains("nope"))
    );
}

#[tokio::test]
async fn gitea_create_edit_assign_and_open_pull() {
    let server = MockServer::start().await;
    gitea_labels(&server).await;
    Mock::given(method("POST"))
        .and(path("/api/v1/repos/acme/app/issues"))
        .and(body_json(json!({
            "title": "Fix it", "body": "Details", "labels": [11], "assignees": ["silvio"]
        })))
        .respond_with(ResponseTemplate::new(201).set_body_json(gitea_issue(5, false)))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("PATCH"))
        .and(path("/api/v1/repos/acme/app/issues/5"))
        .respond_with(ResponseTemplate::new(201).set_body_json(gitea_issue(5, false)))
        .expect(2)
        .mount(&server)
        .await;
    ok(
        &server,
        "POST",
        "/api/v1/repos/acme/app/pulls",
        201,
        json!({"number": 6}),
    )
    .await;
    ok(
        &server,
        "GET",
        "/api/v1/repos/acme/app/issues/6",
        200,
        gitea_issue(6, true),
    )
    .await;
    let a = gitea(&server);
    let created = a.create_issue(&repo(), &new_issue()).await.unwrap();
    assert_eq!(created.number, 5);
    let edit = IssueEdit {
        title: Some("New".into()),
        body: None,
    };
    a.update_issue(&repo(), 5, IssueKind::Issue, &edit)
        .await
        .unwrap();
    a.set_assignees(&repo(), 5, IssueKind::Issue, &["silvio".to_owned()])
        .await
        .unwrap();
    let pull = a.open_pull(&repo(), &new_pull()).await.unwrap();
    assert_eq!((pull.number, pull.kind), (6, IssueKind::Pull));
}

#[tokio::test]
async fn gitea_merge_refusal_carries_forge_reason_and_no_token() {
    let server = MockServer::start().await;
    ok(
        &server,
        "POST",
        "/api/v1/repos/acme/app/pulls/6/merge",
        405,
        json!({"message": format!("Not all required status checks successful ({TOKEN})")}),
    )
    .await;
    let err = gitea(&server)
        .merge_pull(&repo(), 6, MergeMethod::Squash, None)
        .await
        .unwrap_err();
    assert!(
        matches!(&err, ForgeError::Rejected { status: 405, message } if message.contains("required status checks"))
    );
    assert_clean(&err);
}

#[tokio::test]
async fn gitea_required_checks_follow_branch_protection() {
    let server = MockServer::start().await;
    ok(
        &server,
        "GET",
        "/api/v1/repos/acme/app/pulls/6",
        200,
        json!({"head": {"sha": "abc"}, "base": {"ref": "dev"}}),
    )
    .await;
    ok(
        &server,
        "GET",
        "/api/v1/repos/acme/app/commits/abc/status",
        200,
        json!({"state": "failure", "total_count": 2, "statuses": [
            {"context": "ci/linux", "status": "success"},
            {"context": "ci/windows", "status": "failure"},
            {"context": "extra", "status": "success"}
        ]}),
    )
    .await;
    ok(
        &server,
        "GET",
        "/api/v1/repos/acme/app/branch_protections",
        200,
        json!([
            {"rule_name": "dev", "enable_status_check": true,
             "status_check_contexts": ["ci/linux", "ci/windows", "ci/mac"]},
            {"rule_name": "main", "enable_status_check": true, "status_check_contexts": ["x"]}
        ]),
    )
    .await;
    let got = gitea(&server).required_checks(&repo(), 6).await.unwrap();
    assert!(got.required_known);
    let states: Vec<_> = got
        .checks
        .iter()
        .map(|c| (c.name.as_str(), c.state))
        .collect();
    assert_eq!(
        states,
        [
            ("ci/linux", ChecksState::Success),
            ("ci/windows", ChecksState::Failure),
            ("ci/mac", ChecksState::Pending),
        ]
    );
    assert_eq!(got.state(), ChecksState::Failure);
}

#[tokio::test]
async fn gitea_without_protection_access_reports_all_checks() {
    let server = MockServer::start().await;
    ok(
        &server,
        "GET",
        "/api/v1/repos/acme/app/pulls/6",
        200,
        json!({"head": {"sha": "abc"}, "base": {"ref": "dev"}}),
    )
    .await;
    ok(
        &server,
        "GET",
        "/api/v1/repos/acme/app/commits/abc/status",
        200,
        json!({"state": "success", "total_count": 1, "statuses": [
            {"context": "ci/linux", "status": "success"}]}),
    )
    .await;
    ok(
        &server,
        "GET",
        "/api/v1/repos/acme/app/branch_protections",
        403,
        json!({}),
    )
    .await;
    let got = gitea(&server).required_checks(&repo(), 6).await.unwrap();
    assert!(!got.required_known);
    assert_eq!(got.checks.len(), 1);
}

#[tokio::test]
async fn gitea_retries_rate_limit_then_succeeds_but_not_a_server_crash_on_post() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/v1/repos/acme/app/pulls/6/merge"))
        .respond_with(ResponseTemplate::new(429).insert_header("retry-after", "0"))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/v1/repos/acme/app/pulls/6/merge"))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&server)
        .await;
    gitea(&server)
        .merge_pull(&repo(), 6, MergeMethod::Merge, None)
        .await
        .unwrap();

    // A 500 on a non-idempotent call may have taken effect: reported after one attempt.
    let crash = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/v1/repos/acme/app/issues"))
        .respond_with(ResponseTemplate::new(500))
        .expect(1)
        .mount(&crash)
        .await;
    let err = gitea(&crash)
        .create_issue(
            &repo(),
            &NewIssue {
                labels: vec![],
                ..new_issue()
            },
        )
        .await
        .unwrap_err();
    assert!(matches!(err, ForgeError::Server { status: 500, .. }));
}

// ---------------------------------------------------------------- GitHub

fn github_issue(n: u64, pull: bool) -> Value {
    let mut v = json!({
        "number": n, "title": "Fix it", "body": "Details", "state": "open",
        "labels": [{"name": "bug"}], "assignees": [{"login": "silvio"}],
        "user": {"login": "bot"}, "comments": 0,
        "updated_at": "2026-11-09T10:00:00Z",
        "html_url": format!("http://internal/acme/app/issues/{n}")
    });
    if pull {
        v["pull_request"] = json!({"url": "x"});
    }
    v
}

fn github(server: &MockServer) -> GithubAdapter {
    GithubAdapter::new(&server.uri(), TOKEN)
        .unwrap()
        .with_retry(FAST)
}

#[tokio::test]
async fn github_labels_assignees_create_and_edit() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/v3/repos/acme/app/issues/3/labels"))
        .and(body_json(json!({"labels": ["bug"]})))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .and(path("/api/v3/repos/acme/app/issues/3/labels/agent:waiting"))
        .respond_with(ResponseTemplate::new(404).set_body_json(json!({"message": "Not Found"})))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("PATCH"))
        .and(path("/api/v3/repos/acme/app/issues/3"))
        .respond_with(ResponseTemplate::new(200).set_body_json(github_issue(3, false)))
        .expect(2)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/v3/repos/acme/app/issues"))
        .and(body_json(json!({
            "title": "Fix it", "body": "Details", "labels": ["bug"], "assignees": ["silvio"]
        })))
        .respond_with(ResponseTemplate::new(201).set_body_json(github_issue(9, false)))
        .expect(1)
        .mount(&server)
        .await;
    let a = github(&server);
    a.add_labels(&repo(), 3, IssueKind::Issue, &["bug".to_owned()])
        .await
        .unwrap();
    // 404: label not set — nothing to remove.
    a.remove_label(&repo(), 3, IssueKind::Issue, "agent:waiting")
        .await
        .unwrap();
    a.set_assignees(&repo(), 3, IssueKind::Issue, &["silvio".to_owned()])
        .await
        .unwrap();
    let edit = IssueEdit {
        title: Some("Fix it".into()),
        body: Some("Details".into()),
    };
    a.update_issue(&repo(), 3, IssueKind::Issue, &edit)
        .await
        .unwrap();
    assert_eq!(
        a.create_issue(&repo(), &new_issue()).await.unwrap().number,
        9
    );
}

#[tokio::test]
async fn github_open_and_merge_pull_with_refusal() {
    let server = MockServer::start().await;
    ok(
        &server,
        "POST",
        "/api/v3/repos/acme/app/pulls",
        201,
        json!({"number": 4}),
    )
    .await;
    ok(
        &server,
        "GET",
        "/api/v3/repos/acme/app/issues/4",
        200,
        github_issue(4, true),
    )
    .await;
    Mock::given(method("PUT"))
        .and(path("/api/v3/repos/acme/app/pulls/4/merge"))
        .and(body_json(json!({"merge_method": "squash"})))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"merged": true})))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path("/api/v3/repos/acme/app/pulls/5/merge"))
        .respond_with(
            ResponseTemplate::new(405).set_body_json(
                json!({"message": "Required status check \"ci/linux\" is expected."}),
            ),
        )
        .mount(&server)
        .await;
    let a = github(&server);
    let pull = a.open_pull(&repo(), &new_pull()).await.unwrap();
    assert_eq!((pull.number, pull.kind), (4, IssueKind::Pull));
    a.merge_pull(&repo(), 4, MergeMethod::Squash, None)
        .await
        .unwrap();
    let err = a
        .merge_pull(&repo(), 5, MergeMethod::Merge, None)
        .await
        .unwrap_err();
    assert!(
        matches!(&err, ForgeError::Rejected { status: 405, message } if message.contains("ci/linux"))
    );
    assert_clean(&err);
}

#[tokio::test]
async fn github_required_checks_combine_runs_and_statuses() {
    let server = MockServer::start().await;
    ok(
        &server,
        "GET",
        "/api/v3/repos/acme/app/pulls/4",
        200,
        json!({"head": {"sha": "abc"}, "base": {"ref": "dev"}}),
    )
    .await;
    ok(
        &server,
        "GET",
        "/api/v3/repos/acme/app/commits/abc/status",
        200,
        json!({"state": "success", "total_count": 1,
               "statuses": [{"context": "ci/linux", "state": "success"}]}),
    )
    .await;
    ok(
        &server,
        "GET",
        "/api/v3/repos/acme/app/commits/abc/check-runs",
        200,
        json!({"check_runs": [
            {"name": "build", "status": "completed", "conclusion": "failure"},
            {"name": "lint", "status": "in_progress", "conclusion": null}
        ]}),
    )
    .await;
    ok(
        &server,
        "GET",
        "/api/v3/repos/acme/app/branches/dev/protection/required_status_checks",
        200,
        json!({"contexts": ["ci/linux", "build"], "checks": [{"context": "build"}, {"context": "ci/windows"}]}),
    )
    .await;
    let got = github(&server).required_checks(&repo(), 4).await.unwrap();
    assert!(got.required_known);
    let states: Vec<_> = got
        .checks
        .iter()
        .map(|c| (c.name.as_str(), c.state))
        .collect();
    assert_eq!(
        states,
        [
            ("build", ChecksState::Failure),
            ("ci/linux", ChecksState::Success),
            ("ci/windows", ChecksState::Pending),
        ]
    );
}

#[tokio::test]
async fn github_unreadable_protection_reports_all_and_retry_covers_rate_limit() {
    let server = MockServer::start().await;
    ok(
        &server,
        "GET",
        "/api/v3/repos/acme/app/pulls/4",
        200,
        json!({"head": {"sha": "abc"}, "base": {"ref": "dev"}}),
    )
    .await;
    ok(
        &server,
        "GET",
        "/api/v3/repos/acme/app/commits/abc/status",
        200,
        json!({"state": "success", "total_count": 1,
               "statuses": [{"context": "ci/linux", "state": "success"}]}),
    )
    .await;
    ok(
        &server,
        "GET",
        "/api/v3/repos/acme/app/commits/abc/check-runs",
        200,
        json!({"check_runs": []}),
    )
    .await;
    // First answer is rate limited, the repeat is forbidden: both paths are exercised.
    Mock::given(method("GET"))
        .and(path(
            "/api/v3/repos/acme/app/branches/dev/protection/required_status_checks",
        ))
        .respond_with(ResponseTemplate::new(429).insert_header("retry-after", "0"))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    ok(
        &server,
        "GET",
        "/api/v3/repos/acme/app/branches/dev/protection/required_status_checks",
        403,
        json!({"message": "Resource not accessible"}),
    )
    .await;
    let got = github(&server).required_checks(&repo(), 4).await.unwrap();
    assert!(!got.required_known);
    assert_eq!(got.checks.len(), 1);
}

// ---------------------------------------------------------------- GitLab

fn gitlab_issue(iid: u64) -> Value {
    json!({
        "iid": iid, "title": "Fix it", "description": "Details", "state": "opened",
        "labels": ["bug"], "assignees": [{"username": "silvio"}],
        "author": {"username": "bot"}, "user_notes_count": 0,
        "updated_at": "2026-11-09T10:00:00Z",
        "web_url": format!("http://internal/acme/app/-/issues/{iid}")
    })
}

fn gitlab(server: &MockServer) -> GitLabAdapter {
    GitLabAdapter::new(&server.uri(), TOKEN)
        .unwrap()
        .with_retry(FAST)
}

async fn gitlab_user(server: &MockServer) {
    Mock::given(method("GET"))
        .and(path("/api/v4/users"))
        .and(query_param("username", "silvio"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([{"id": 42}])))
        .mount(server)
        .await;
}

#[tokio::test]
async fn gitlab_labels_assignees_create_and_edit() {
    let server = MockServer::start().await;
    gitlab_user(&server).await;
    Mock::given(method("PUT"))
        .and(path("/api/v4/projects/7/issues/3"))
        .and(body_json(json!({"add_labels": "bug,agent:waiting"})))
        .respond_with(ResponseTemplate::new(200).set_body_json(gitlab_issue(3)))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path("/api/v4/projects/7/issues/3"))
        .and(body_json(json!({"remove_labels": "agent:waiting"})))
        .respond_with(ResponseTemplate::new(200).set_body_json(gitlab_issue(3)))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path("/api/v4/projects/7/issues/3"))
        .and(body_json(json!({"assignee_ids": [42]})))
        .respond_with(ResponseTemplate::new(200).set_body_json(gitlab_issue(3)))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path("/api/v4/projects/7/issues/3"))
        .and(body_json(json!({"title": "New"})))
        .respond_with(ResponseTemplate::new(200).set_body_json(gitlab_issue(3)))
        .expect(1)
        .mount(&server)
        .await;
    ok(
        &server,
        "GET",
        "/api/v4/projects/7/issues/3",
        200,
        gitlab_issue(3),
    )
    .await;
    Mock::given(method("POST"))
        .and(path("/api/v4/projects/7/issues"))
        .and(body_json(json!({
            "title": "Fix it", "description": "Details", "labels": "bug", "assignee_ids": [42]
        })))
        .respond_with(ResponseTemplate::new(201).set_body_json(gitlab_issue(9)))
        .expect(1)
        .mount(&server)
        .await;
    let a = gitlab(&server);
    let labels = ["bug".to_owned(), "agent:waiting".to_owned()];
    a.add_labels(&repo(), 3, IssueKind::Issue, &labels)
        .await
        .unwrap();
    a.remove_label(&repo(), 3, IssueKind::Issue, "agent:waiting")
        .await
        .unwrap();
    a.set_assignees(&repo(), 3, IssueKind::Issue, &["silvio".to_owned()])
        .await
        .unwrap();
    let edit = IssueEdit {
        title: Some("New".into()),
        body: None,
    };
    a.update_issue(&repo(), 3, IssueKind::Issue, &edit)
        .await
        .unwrap();
    assert_eq!(
        a.create_issue(&repo(), &new_issue()).await.unwrap().number,
        9
    );
}

#[tokio::test]
async fn gitlab_unknown_assignee_is_rejected() {
    let server = MockServer::start().await;
    ok(&server, "GET", "/api/v4/users", 200, json!([])).await;
    let err = gitlab(&server)
        .set_assignees(&repo(), 3, IssueKind::Issue, &["ghost".to_owned()])
        .await
        .unwrap_err();
    assert!(
        matches!(&err, ForgeError::Rejected { status: 422, message } if message.contains("ghost"))
    );
}

#[tokio::test]
async fn gitlab_open_and_merge_request() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/v4/projects/7/merge_requests"))
        .and(body_json(json!({
            "source_branch": "feat/x", "target_branch": "dev",
            "title": "Fix (#1)", "description": "Closes #1"
        })))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({"iid": 4})))
        .expect(1)
        .mount(&server)
        .await;
    ok(
        &server,
        "GET",
        "/api/v4/projects/7/merge_requests/4",
        200,
        gitlab_issue(4),
    )
    .await;
    Mock::given(method("PUT"))
        .and(path("/api/v4/projects/7/merge_requests/4/merge"))
        .and(body_json(
            json!({"squash": true, "should_remove_source_branch": true}),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"state": "merged"})))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path("/api/v4/projects/7/merge_requests/5/merge"))
        .respond_with(
            ResponseTemplate::new(405).set_body_json(
                json!({"message": "405 Method Not Allowed - pipeline must succeed"}),
            ),
        )
        .mount(&server)
        .await;
    let a = gitlab(&server);
    let mr = a.open_pull(&repo(), &new_pull()).await.unwrap();
    assert_eq!((mr.number, mr.kind), (4, IssueKind::Pull));
    a.merge_pull(&repo(), 4, MergeMethod::Squash, None)
        .await
        .unwrap();
    let err = a
        .merge_pull(&repo(), 5, MergeMethod::Merge, None)
        .await
        .unwrap_err();
    assert!(
        matches!(&err, ForgeError::Rejected { status: 405, message } if message.contains("pipeline must succeed"))
    );
    assert_clean(&err);
    // No request is made for a rebase: GitLab cannot do it through the API.
    let err = a
        .merge_pull(&repo(), 4, MergeMethod::Rebase, None)
        .await
        .unwrap_err();
    assert!(matches!(err, ForgeError::Rejected { status: 405, .. }));
}

#[tokio::test]
async fn gitlab_required_checks_use_head_pipeline() {
    let server = MockServer::start().await;
    ok(
        &server,
        "GET",
        "/api/v4/projects/7/merge_requests/4",
        200,
        json!({
            "iid": 4, "title": "t", "description": "", "web_url": "http://x",
            "detailed_merge_status": "ci_still_running",
            "head_pipeline": {"status": "running"}
        }),
    )
    .await;
    let got = gitlab(&server).required_checks(&repo(), 4).await.unwrap();
    assert!(got.required_known);
    // Without "pipelines must succeed" GitLab requires nothing; the pipeline is still reported.
    assert!(got.checks.is_empty());
    assert_eq!(got.reported.len(), 1);
    assert_eq!(got.reported[0].state, ChecksState::Pending);
}

#[tokio::test]
async fn gitea_merge_options_auto_merge_and_freshness() {
    let server = MockServer::start().await;
    ok(
        &server,
        "GET",
        "/api/v1/repos/acme/app",
        200,
        json!({"allow_merge_commits": false, "allow_squash_merge": true,
               "allow_rebase": false, "allow_fast_forward_only_merge": true}),
    )
    .await;
    Mock::given(method("POST"))
        .and(path("/api/v1/repos/acme/app/pulls/6/merge"))
        .and(body_json(json!({
            "Do": "fast-forward-only",
            "merge_when_checks_succeed": true,
            "delete_branch_after_merge": true
        })))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&server)
        .await;
    ok(
        &server,
        "GET",
        "/api/v1/repos/acme/app/pulls/6",
        200,
        json!({"base": {"ref": "dev"}, "merge_base": "abc"}),
    )
    .await;
    ok(
        &server,
        "GET",
        "/api/v1/repos/acme/app/branches/dev",
        200,
        json!({"commit": {"id": "abc"}}),
    )
    .await;
    let a = gitea(&server);
    let options = a.merge_options(&repo()).await.unwrap();
    assert_eq!(
        options.methods,
        [MergeMethod::Squash, MergeMethod::FastForward]
    );
    assert!(options.auto_merge);
    a.enable_auto_merge(&repo(), 6, MergeMethod::FastForward)
        .await
        .unwrap();
    assert!(a.is_up_to_date(&repo(), 6).await.unwrap());
}

#[tokio::test]
async fn github_auto_merge_graphql_errors_are_rejections_and_fast_forward_is_refused() {
    let server = MockServer::start().await;
    ok(
        &server,
        "GET",
        "/api/v3/repos/acme/app/pulls/4",
        200,
        json!({"node_id": "PR_1", "base": {"ref": "dev"}, "head": {"sha": "h1"}}),
    )
    .await;
    ok(
        &server,
        "POST",
        "/api/v3/graphql",
        200,
        json!({"errors": [{"message": "Pull request is in clean status"}]}),
    )
    .await;
    let a = github(&server);
    let err = a
        .enable_auto_merge(&repo(), 4, MergeMethod::Squash)
        .await
        .unwrap_err();
    assert!(
        matches!(&err, ForgeError::Rejected { message, .. } if message.contains("clean status"))
    );
    let err = a
        .enable_auto_merge(&repo(), 4, MergeMethod::FastForward)
        .await
        .unwrap_err();
    assert!(matches!(err, ForgeError::Rejected { status: 405, .. }));
}

#[tokio::test]
async fn gitlab_auto_merge_waits_for_the_pipeline_and_has_no_rebase() {
    let server = MockServer::start().await;
    Mock::given(method("PUT"))
        .and(path("/api/v4/projects/7/merge_requests/4/merge"))
        .and(body_json(json!({
            "squash": true,
            "merge_when_pipeline_succeeds": true,
            "should_remove_source_branch": true
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"state": "opened"})))
        .expect(1)
        .mount(&server)
        .await;
    ok(
        &server,
        "GET",
        "/api/v4/projects/7",
        200,
        json!({"squash_option": "default_off"}),
    )
    .await;
    let a = gitlab(&server);
    a.enable_auto_merge(&repo(), 4, MergeMethod::Squash)
        .await
        .unwrap();
    let err = a
        .enable_auto_merge(&repo(), 4, MergeMethod::Rebase)
        .await
        .unwrap_err();
    assert!(matches!(err, ForgeError::Rejected { status: 405, .. }));
    assert_eq!(
        a.merge_options(&repo()).await.unwrap().methods,
        [MergeMethod::Merge, MergeMethod::Squash]
    );
}
