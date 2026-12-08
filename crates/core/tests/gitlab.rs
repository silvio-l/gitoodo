//! GitLab adapter against a mock server: happy paths, merged issues and MRs, pagination,
//! error mapping, token hygiene.

#![expect(
    clippy::unwrap_used,
    reason = "test helpers outside #[test] functions are not covered by clippy.toml"
)]

use std::time::Duration;

use gitoodo_core::forge::gitlab::GitLabAdapter;
use gitoodo_core::forge::{ForgeAdapter, ForgeError, adapter_for};
use gitoodo_core::model::{ForgeKind, IssueKind, IssueQuery, Repo};
use serde_json::{Value, json};
use wiremock::matchers::{body_json, header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

const TOKEN: &str = "glpat-s3cr3t-token-value";

fn adapter(server: &MockServer) -> GitLabAdapter {
    GitLabAdapter::new(&server.uri(), TOKEN).unwrap()
}

fn repo() -> Repo {
    Repo {
        full_name: "acme/team/app".into(),
        owner: "acme/team".into(),
        size_kb: None,
        forge_id: 7,
        html_url: "http://internal/acme/team/app".into(),
    }
}

fn item_json(iid: u64, kind: &str) -> Value {
    json!({
        "iid": iid, "title": format!("{kind} {iid}"), "description": "text", "state": "opened",
        "labels": ["agent:waiting"], "assignees": [{"username": "silvio"}],
        "author": {"username": "bot"}, "user_notes_count": 2,
        "updated_at": "2026-11-09T10:00:00.000Z",
        "web_url": format!("http://internal/acme/team/app/-/{kind}/{iid}")
    })
}

fn assert_clean(err: &ForgeError) {
    assert!(!err.to_string().contains(TOKEN), "Display leaked: {err}");
    assert!(!format!("{err:?}").contains(TOKEN), "Debug leaked: {err:?}");
}

#[tokio::test]
async fn current_user_sends_private_token_header() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/v4/user"))
        .and(header("private-token", TOKEN))
        .respond_with(ResponseTemplate::new(200).set_body_json(
            json!({"username": "silvio", "name": "", "avatar_url": "http://a/x.png"}),
        ))
        .mount(&server)
        .await;
    let user = adapter(&server).current_user().await.unwrap();
    assert_eq!(user.login, "silvio");
    assert_eq!(user.display_name, None);
    assert_eq!(user.avatar_url.as_deref(), Some("http://a/x.png"));
}

#[tokio::test]
async fn sub_path_install_is_respected() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/gl/api/v4/user"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"username": "s"})))
        .mount(&server)
        .await;
    let a = GitLabAdapter::new(&format!("{}/gl/", server.uri()), TOKEN).unwrap();
    assert_eq!(a.current_user().await.unwrap().login, "s");
}

#[tokio::test]
async fn factory_builds_gitlab_adapter() {
    let server = MockServer::start().await;
    Mock::given(path("/api/v4/user"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"username": "s"})))
        .mount(&server)
        .await;
    let a = adapter_for(ForgeKind::GitLab, &server.uri(), TOKEN).unwrap();
    assert_eq!(a.current_user().await.unwrap().login, "s");
}

#[tokio::test]
async fn repos_are_paginated_over_next_page_header() {
    let server = MockServer::start().await;
    let project = |id: u64| json!({"id": id, "path_with_namespace": format!("grp/sub/r{id}"), "web_url": "http://h/grp"});
    Mock::given(path("/api/v4/projects"))
        .and(query_param("membership", "true"))
        .and(query_param("page", "1"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("X-Next-Page", "2")
                .set_body_json(json!([project(1), project(2)])),
        )
        .mount(&server)
        .await;
    Mock::given(path("/api/v4/projects"))
        .and(query_param("page", "2"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("X-Next-Page", "")
                .set_body_json(json!([project(3)])),
        )
        .mount(&server)
        .await;
    let repos = adapter(&server).list_repos().await.unwrap();
    let ids: Vec<u64> = repos.iter().map(|r| r.forge_id).collect();
    assert_eq!(ids, vec![1, 2, 3]);
    assert_eq!(repos[0].full_name, "grp/sub/r1");
    assert_eq!(repos[0].owner, "grp/sub");
}

#[tokio::test]
async fn issues_and_merge_requests_are_merged() {
    let server = MockServer::start().await;
    Mock::given(path("/api/v4/projects/7/issues"))
        .and(query_param("state", "opened"))
        .and(query_param("labels", "agent:waiting"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([item_json(1, "issues")])))
        .mount(&server)
        .await;
    Mock::given(path("/api/v4/projects/7/merge_requests"))
        .and(query_param("state", "opened"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!([item_json(1, "merge_requests")])),
        )
        .mount(&server)
        .await;
    let query = IssueQuery {
        labels: vec!["agent:waiting".into()],
        assignee: Some("Silvio".into()),
        kind: None,
    };
    let items = adapter(&server).list_issues(&repo(), &query).await.unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0].kind, IssueKind::Issue);
    assert_eq!(items[1].kind, IssueKind::Pull);
    assert_eq!(items[0].number, 1);
    assert_eq!(items[0].repo, "acme/team/app");
    assert_eq!(items[0].author, "bot");
    assert_eq!(items[0].comments, 2);
    assert!(items[0].open);

    let only_pulls = IssueQuery {
        kind: Some(IssueKind::Pull),
        ..IssueQuery::default()
    };
    let pulls = adapter(&server)
        .list_issues(&repo(), &only_pulls)
        .await
        .unwrap();
    assert_eq!(pulls.len(), 1);
    assert_eq!(pulls[0].kind, IssueKind::Pull);
}

#[tokio::test]
async fn get_issue_uses_the_endpoint_of_its_kind() {
    let server = MockServer::start().await;
    Mock::given(path("/api/v4/projects/7/issues/5"))
        .respond_with(ResponseTemplate::new(200).set_body_json(item_json(5, "issues")))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(path("/api/v4/projects/7/merge_requests/5"))
        .respond_with(ResponseTemplate::new(200).set_body_json(item_json(5, "merge_requests")))
        .expect(1)
        .mount(&server)
        .await;
    let a = adapter(&server);
    let issue = a.get_issue(&repo(), 5, IssueKind::Issue).await.unwrap();
    assert_eq!(issue.kind, IssueKind::Issue);
    let pull = a.get_issue(&repo(), 5, IssueKind::Pull).await.unwrap();
    assert_eq!(pull.kind, IssueKind::Pull);
    assert!(pull.html_url.contains("merge_requests"));
}

#[tokio::test]
async fn missing_item_is_not_probed_on_the_other_endpoint() {
    let server = MockServer::start().await;
    Mock::given(path("/api/v4/projects/7/issues/5"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&server)
        .await;
    Mock::given(path("/api/v4/projects/7/merge_requests/5"))
        .respond_with(ResponseTemplate::new(200).set_body_json(item_json(5, "merge_requests")))
        .expect(0)
        .mount(&server)
        .await;
    let err = adapter(&server)
        .get_issue(&repo(), 5, IssueKind::Issue)
        .await
        .unwrap_err();
    assert!(matches!(err, ForgeError::NotFound));
}

/// Only "is blocked by" links block; the project comes from the full reference or the web
/// address.
#[tokio::test]
async fn issue_blockers_keep_only_blocked_by_links() {
    let server = MockServer::start().await;
    Mock::given(path("/api/v4/projects/7/issues/3/links"))
        .and(method("GET"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {"iid": 2, "link_type": "is_blocked_by",
             "references": {"full": "acme/team/app#2"}},
            {"iid": 5, "link_type": "is_blocked_by",
             "web_url": "https://gl.example/acme/lib/-/issues/5"},
            {"iid": 6, "link_type": "relates_to", "references": {"full": "acme/team/app#6"}},
            {"iid": 7, "link_type": "blocks", "references": {"full": "acme/team/app#7"}}
        ])))
        .mount(&server)
        .await;
    let a = adapter(&server);
    assert_eq!(
        a.issue_blockers(&repo(), 3).await.unwrap(),
        vec![("acme/team/app".to_owned(), 2), ("acme/lib".to_owned(), 5)]
    );
}

#[tokio::test]
async fn comments_skip_system_notes_and_post_creates_a_note() {
    let server = MockServer::start().await;
    Mock::given(path("/api/v4/projects/7/issues/3/notes"))
        .and(method("GET"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {"id": 10, "author": {"username": "bot"}, "body": "label added", "system": true,
             "created_at": "2026-11-09T09:00:00Z"},
            {"id": 11, "author": {"username": "bot"}, "body": "question?", "system": false,
             "created_at": "2026-11-09T09:30:00Z"}
        ])))
        .mount(&server)
        .await;
    Mock::given(path("/api/v4/projects/7/issues/3/notes"))
        .and(method("POST"))
        .and(body_json(json!({"body": "answer"})))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!(
            {"id": 12, "author": {"username": "silvio"}, "body": "answer", "system": false,
             "created_at": "2026-11-09T10:00:00Z"}
        )))
        .mount(&server)
        .await;
    let a = adapter(&server);
    let comments = a.list_comments(&repo(), 3, IssueKind::Issue).await.unwrap();
    assert_eq!(comments.len(), 1);
    assert_eq!(comments[0].id, 11);
    assert_eq!(comments[0].author, "bot");
    let posted = a
        .post_comment(&repo(), 3, IssueKind::Issue, "answer")
        .await
        .unwrap();
    assert_eq!(posted.id, 12);
    assert_eq!(posted.author, "silvio");
}

#[tokio::test]
async fn scopes_come_from_the_token_endpoint() {
    let server = MockServer::start().await;
    Mock::given(path("/api/v4/personal_access_tokens/self"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"scopes": ["read_api"]})))
        .mount(&server)
        .await;
    assert_eq!(
        adapter(&server).missing_scopes().await.unwrap(),
        vec!["api".to_owned()]
    );
}

#[tokio::test]
async fn scopes_fall_back_to_probing_on_old_versions() {
    let server = MockServer::start().await;
    Mock::given(path("/api/v4/personal_access_tokens/self"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&server)
        .await;
    Mock::given(path("/api/v4/todos"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
        .mount(&server)
        .await;
    assert!(adapter(&server).missing_scopes().await.unwrap().is_empty());

    let denied = MockServer::start().await;
    Mock::given(path("/api/v4/personal_access_tokens/self"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&denied)
        .await;
    Mock::given(path("/api/v4/todos"))
        .respond_with(
            ResponseTemplate::new(403).set_body_json(json!({"error": "insufficient_scope"})),
        )
        .mount(&denied)
        .await;
    assert_eq!(
        adapter(&denied).missing_scopes().await.unwrap(),
        vec!["read_api".to_owned(), "api".to_owned()]
    );
}

#[tokio::test]
async fn label_counts_read_x_total_header() {
    let server = MockServer::start().await;
    Mock::given(path("/api/v4/projects/7/issues"))
        .and(query_param("labels", "agent:waiting"))
        .and(query_param("per_page", "1"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("X-Total", "13")
                .set_body_json(json!([item_json(1, "issues")])),
        )
        .mount(&server)
        .await;
    let counts = adapter(&server)
        .label_counts(&repo(), &["agent:waiting".to_owned()])
        .await
        .unwrap();
    assert_eq!(counts[0].open, 13);
    assert_eq!(counts[0].label, "agent:waiting");
}

#[tokio::test]
async fn label_counts_fall_back_to_paging_without_total_header() {
    let server = MockServer::start().await;
    Mock::given(path("/api/v4/projects/7/issues"))
        .and(query_param("per_page", "1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([item_json(1, "issues")])))
        .mount(&server)
        .await;
    Mock::given(path("/api/v4/projects/7/issues"))
        .and(query_param("per_page", "50"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!([item_json(1, "issues"), item_json(2, "issues")])),
        )
        .mount(&server)
        .await;
    let counts = adapter(&server)
        .label_counts(&repo(), &["agent:waiting".to_owned()])
        .await
        .unwrap();
    assert_eq!(counts[0].open, 2);
}

#[tokio::test]
async fn unauthorized_is_reported_without_the_token() {
    let server = MockServer::start().await;
    Mock::given(path("/api/v4/user"))
        .respond_with(
            ResponseTemplate::new(401).set_body_json(json!({"message": "401 Unauthorized"})),
        )
        .mount(&server)
        .await;
    let err = adapter(&server).current_user().await.unwrap_err();
    assert!(matches!(err, ForgeError::Unauthorized));
    assert_clean(&err);
}

#[tokio::test]
async fn insufficient_scope_is_forbidden() {
    let server = MockServer::start().await;
    Mock::given(path("/api/v4/projects/7/issues/3/notes"))
        .respond_with(ResponseTemplate::new(403).set_body_json(json!({
            "error": "insufficient_scope",
            "error_description": "Request was denied; requires scope api",
            "scope": "api"
        })))
        .mount(&server)
        .await;
    let err = adapter(&server)
        .post_comment(&repo(), 3, IssueKind::Issue, "x")
        .await
        .unwrap_err();
    assert!(matches!(
        err,
        ForgeError::Forbidden { missing_scope: Some(ref s) } if s == "api"
    ));
    assert_clean(&err);
}

#[tokio::test]
async fn rate_limit_carries_retry_after() {
    let server = MockServer::start().await;
    Mock::given(path("/api/v4/user"))
        .respond_with(ResponseTemplate::new(429).insert_header("Retry-After", "30"))
        .mount(&server)
        .await;
    let err = adapter(&server).current_user().await.unwrap_err();
    match &err {
        ForgeError::RateLimited { retry_after } => {
            assert_eq!(*retry_after, Some(Duration::from_secs(30)));
        }
        other => panic!("unexpected error: {other:?}"),
    }
    assert_clean(&err);
}

#[tokio::test]
async fn unreachable_host_does_not_leak_the_token() {
    let a = GitLabAdapter::new("http://127.0.0.1:1", TOKEN).unwrap();
    let err = a.current_user().await.unwrap_err();
    assert!(matches!(err, ForgeError::Unreachable));
    assert_clean(&err);
    assert!(!format!("{a:?}").contains(TOKEN));
}

#[tokio::test]
async fn open_pulls_read_head_pipeline_and_merge_status() {
    use gitoodo_core::model::{ChecksState, Mergeable};
    let server = MockServer::start().await;
    let mr = |pipeline: Value| {
        json!({"iid": 4, "title": "MR", "description": "Closes #12",
               "web_url": "http://internal/acme/team/app/-/merge_requests/4",
               "detailed_merge_status": "mergeable", "merge_status": "can_be_merged",
               "author": {"username": "alice-bot"}, "head_pipeline": pipeline,
               "labels": ["feature"], "source_branch": "gitoodo/12-mr"})
    };
    Mock::given(path("/api/v4/projects/7/merge_requests"))
        .and(query_param("state", "opened"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([mr(Value::Null)])))
        .mount(&server)
        .await;
    Mock::given(path("/api/v4/projects/7/merge_requests/4"))
        .respond_with(ResponseTemplate::new(200).set_body_json(mr(json!({"status": "running"}))))
        .mount(&server)
        .await;
    let pulls = adapter(&server).open_pulls(&repo()).await.unwrap();
    assert_eq!(pulls.len(), 1);
    assert_eq!(pulls[0].linked_issues, [12]);
    assert_eq!(
        (pulls[0].checks, pulls[0].mergeable),
        (ChecksState::Pending, Mergeable::Yes)
    );
    assert_eq!(pulls[0].author, "alice-bot");
    assert_eq!(pulls[0].body, "Closes #12");
    assert_eq!(pulls[0].labels, ["feature"]);
    assert_eq!(pulls[0].head_branch, "gitoodo/12-mr");
}

#[tokio::test]
async fn close_issue_puts_state_event_close_on_issue_or_merge_request() {
    let server = MockServer::start().await;
    for endpoint in ["issues", "merge_requests"] {
        Mock::given(method("PUT"))
            .and(path(format!("/api/v4/projects/7/{endpoint}/5")))
            .and(body_json(json!({"state_event": "close"})))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"iid": 5})))
            .expect(1)
            .mount(&server)
            .await;
    }
    let forge = adapter(&server);
    forge
        .close_issue(&repo(), 5, IssueKind::Issue)
        .await
        .unwrap();
    forge
        .close_issue(&repo(), 5, IssueKind::Pull)
        .await
        .unwrap();
}

#[tokio::test]
async fn close_issue_without_permission_is_forbidden() {
    let server = MockServer::start().await;
    Mock::given(method("PUT"))
        .and(path("/api/v4/projects/7/issues/5"))
        .respond_with(ResponseTemplate::new(403).set_body_json(json!({"message": "403 Forbidden"})))
        .mount(&server)
        .await;
    let err = adapter(&server)
        .close_issue(&repo(), 5, IssueKind::Issue)
        .await
        .unwrap_err();
    assert!(matches!(err, ForgeError::Forbidden { .. }), "{err:?}");
}

#[tokio::test]
async fn reopen_issue_puts_state_event_reopen_on_issue_or_merge_request() {
    let server = MockServer::start().await;
    for endpoint in ["issues", "merge_requests"] {
        Mock::given(method("PUT"))
            .and(path(format!("/api/v4/projects/7/{endpoint}/5")))
            .and(body_json(json!({"state_event": "reopen"})))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"iid": 5})))
            .expect(1)
            .mount(&server)
            .await;
    }
    let forge = adapter(&server);
    forge
        .reopen_issue(&repo(), 5, IssueKind::Issue)
        .await
        .unwrap();
    forge
        .reopen_issue(&repo(), 5, IssueKind::Pull)
        .await
        .unwrap();
}

#[tokio::test]
async fn closed_page_merges_issues_and_merge_requests() {
    let server = MockServer::start().await;
    let item = |iid: u64, at: &str| {
        json!({"iid": iid, "title": format!("t{iid}"), "state": "closed",
               "updated_at": at, "closed_at": at, "web_url": format!("http://h/{iid}")})
    };
    let merged = json!({"iid": 4, "title": "t4", "state": "merged",
        "updated_at": "2026-11-02T10:00:00Z", "merged_at": "2026-11-02T09:00:00Z",
        "web_url": "http://h/4"});
    Mock::given(path("/api/v4/projects/7/issues"))
        .and(query_param("state", "closed"))
        .and(query_param("page", "1"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("X-Next-Page", "2")
                .insert_header("X-Total", "30")
                .set_body_json(json!([item(3, "2026-11-01T10:00:00Z")])),
        )
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(path("/api/v4/projects/7/merge_requests"))
        .and(query_param("state", "closed"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("X-Next-Page", "")
                .insert_header("X-Total", "12")
                .set_body_json(json!([item(3, "2026-11-03T10:00:00Z"), merged])),
        )
        .expect(1)
        .mount(&server)
        .await;
    let page = adapter(&server).closed_page(&repo(), 1).await.unwrap();
    assert!(page.more);
    assert_eq!(page.total, Some(42));
    let got: Vec<_> = page
        .items
        .iter()
        .map(|i| (i.issue.number, i.issue.kind, i.merged))
        .collect();
    // Same number on both lists stays apart; the newer update comes first.
    assert_eq!(
        got,
        [
            (3, IssueKind::Pull, false),
            (4, IssueKind::Pull, true),
            (3, IssueKind::Issue, false)
        ]
    );
    // A merge request without `closed_at` was closed when it was merged.
    assert_eq!(
        page.items[1].closed_at,
        Some(time::macros::datetime!(2026-11-02 09:00 UTC))
    );
    // GitLab records no close reason.
    assert!(page.items.iter().all(|i| i.reason.is_none()));
}
