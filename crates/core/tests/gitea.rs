//! Gitea adapter against a mock server: happy paths, pagination, error mapping, token hygiene.

#![expect(
    clippy::unwrap_used,
    reason = "test helpers outside #[test] functions are not covered by clippy.toml"
)]

use std::time::Duration;

use gitoodo_core::forge::gitea::GiteaAdapter;
use gitoodo_core::forge::{ForgeAdapter, ForgeError, adapter_for};
use gitoodo_core::model::{ForgeKind, IssueKind, IssueQuery, Repo};
use serde_json::{Value, json};
use wiremock::matchers::{body_json, header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

const TOKEN: &str = "s3cr3t-token-value";

fn adapter(server: &MockServer) -> GiteaAdapter {
    GiteaAdapter::new(&server.uri(), TOKEN).unwrap()
}

fn repo() -> Repo {
    Repo {
        full_name: "acme/app".into(),
        owner: "acme".into(),
        size_kb: None,
        forge_id: 7,
        html_url: "http://internal/acme/app".into(),
    }
}

fn issue_json(n: u64, pull: bool) -> Value {
    let mut v = json!({
        "number": n, "title": format!("issue {n}"), "body": "text", "state": "open",
        "labels": [{"name": "agent:waiting"}], "assignees": [{"login": "silvio"}],
        "user": {"login": "bot"}, "comments": 2,
        "updated_at": "2026-11-09T10:00:00Z", "html_url": format!("http://internal/acme/app/issues/{n}")
    });
    if pull {
        v["pull_request"] = json!({"merged": false});
    }
    v
}

async fn mock_status(server: &MockServer, status: u16) -> ResponseTemplate {
    let _ = server;
    ResponseTemplate::new(status)
}

fn assert_clean(err: &ForgeError) {
    assert!(!err.to_string().contains(TOKEN), "Display leaked: {err}");
    assert!(!format!("{err:?}").contains(TOKEN), "Debug leaked: {err:?}");
}

#[tokio::test]
async fn current_user_sends_token_header_and_maps_empty_fields() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/v1/user"))
        .and(header("authorization", format!("token {TOKEN}").as_str()))
        .respond_with(ResponseTemplate::new(200).set_body_json(
            json!({"login": "silvio", "full_name": "", "avatar_url": "http://a/x.png"}),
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
        .and(path("/git/api/v1/user"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"login": "s"})))
        .mount(&server)
        .await;
    let a = GiteaAdapter::new(&format!("{}/git/", server.uri()), TOKEN).unwrap();
    assert_eq!(a.current_user().await.unwrap().login, "s");
}

#[tokio::test]
async fn repos_are_paginated_over_link_header() {
    let server = MockServer::start().await;
    let repo_json = |id: u64| json!({"id": id, "full_name": format!("o/r{id}"), "html_url": "http://h/o", "owner": {"login": "o"}});
    Mock::given(path("/api/v1/user/repos"))
        .and(query_param("page", "1"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("Link", "<http://x/?page=2>; rel=\"next\"")
                .set_body_json(json!([repo_json(1), repo_json(2)])),
        )
        .mount(&server)
        .await;
    Mock::given(path("/api/v1/user/repos"))
        .and(query_param("page", "2"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("Link", "<http://x/?page=1>; rel=\"prev\"")
                .set_body_json(json!([repo_json(3)])),
        )
        .mount(&server)
        .await;
    let repos = adapter(&server).list_repos().await.unwrap();
    let ids: Vec<u64> = repos.iter().map(|r| r.forge_id).collect();
    assert_eq!(ids, vec![1, 2, 3]);
    assert_eq!(repos[0].owner, "o");
}

/// The repo list covers every page and the organisations' repos, as `/user/repos` returns
/// them (own, collaborator and org member repos); nothing filters by owner.
#[tokio::test]
async fn repo_list_covers_every_page_and_org_repos() {
    let server = MockServer::start().await;
    let repo_json = |id: u64, owner: &str| {
        json!({"id": id, "full_name": format!("{owner}/r{id}"), "html_url": "http://h/o",
            "owner": {"login": owner}})
    };
    let full: Vec<Value> = (1..=50).map(|n| repo_json(n, "me")).collect();
    Mock::given(path("/api/v1/user/repos"))
        .and(query_param("page", "1"))
        .and(query_param("limit", "50"))
        .respond_with(ResponseTemplate::new(200).set_body_json(full))
        .mount(&server)
        .await;
    Mock::given(path("/api/v1/user/repos"))
        .and(query_param("page", "2"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([repo_json(51, "some-org")])))
        .mount(&server)
        .await;
    let repos = adapter(&server).list_repos().await.unwrap();
    assert_eq!(repos.len(), 51);
    let names = gitoodo_core::sync::repo_list::sorted_names(&repos);
    assert!(names.contains(&"some-org/r51".to_owned()));
    assert_eq!(repos[50].owner, "some-org");
    for request in server.received_requests().await.unwrap() {
        let query = request.url.query().unwrap_or_default();
        assert!(
            !query.contains("affiliation") && !query.contains("owner"),
            "{query}"
        );
    }
}

#[tokio::test]
async fn pagination_without_link_header_stops_at_short_page() {
    let server = MockServer::start().await;
    let full: Vec<Value> = (1..=50).map(|n| issue_json(n, false)).collect();
    Mock::given(path("/api/v1/repos/acme/app/issues"))
        .and(query_param("page", "1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(full))
        .mount(&server)
        .await;
    Mock::given(path("/api/v1/repos/acme/app/issues"))
        .and(query_param("page", "2"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([issue_json(51, true)])))
        .mount(&server)
        .await;
    let issues = adapter(&server)
        .list_issues(&repo(), &IssueQuery::default())
        .await
        .unwrap();
    assert_eq!(issues.len(), 51);
    assert_eq!(issues[50].kind, IssueKind::Pull);
    assert_eq!(issues[0].labels, vec!["agent:waiting"]);
    assert_eq!(issues[0].repo, "acme/app");
}

#[tokio::test]
async fn issue_query_is_translated_and_assignee_filtered() {
    let server = MockServer::start().await;
    Mock::given(path("/api/v1/repos/acme/app/issues"))
        .and(query_param("state", "open"))
        .and(query_param("type", "issues"))
        .and(query_param("labels", "a,b"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([issue_json(1, false)])))
        .mount(&server)
        .await;
    let query = IssueQuery {
        labels: vec!["a".into(), "b".into()],
        assignee: Some("silvio".into()),
        kind: Some(IssueKind::Issue),
    };
    let issues = adapter(&server).list_issues(&repo(), &query).await.unwrap();
    assert_eq!(issues.len(), 1);
    let sent = server.received_requests().await.unwrap();
    assert!(sent[0].url.query().unwrap().contains("assigned_by=silvio"));
    let other = IssueQuery {
        assignee: Some("nobody".into()),
        ..query
    };
    let none = adapter(&server).list_issues(&repo(), &other).await.unwrap();
    assert!(none.is_empty());
}

/// The issue dependencies of Forgejo and Gitea: the issues that block #3, here and in another
/// repository; a repository with dependencies switched off (404) has none.
#[tokio::test]
async fn issue_blockers_read_the_dependencies() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/v1/repos/acme/app/issues/3/dependencies"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {"number": 2, "state": "open", "repository": {"full_name": "acme/app"}},
            {"number": 8, "state": "closed", "repository": {"full_name": "acme/lib"}}
        ])))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v1/repos/acme/app/issues/4/dependencies"))
        .respond_with(ResponseTemplate::new(404).set_body_json(json!({"message": "off"})))
        .mount(&server)
        .await;
    let a = adapter(&server);
    assert_eq!(
        a.issue_blockers(&repo(), 3).await.unwrap(),
        vec![("acme/app".to_owned(), 2), ("acme/lib".to_owned(), 8)]
    );
    assert!(a.issue_blockers(&repo(), 4).await.unwrap().is_empty());
}

#[tokio::test]
async fn comments_list_and_post() {
    let server = MockServer::start().await;
    let comment = json!({"id": 5, "user": {"login": "bot"}, "body": "hi",
        "created_at": "2026-11-09T10:00:00+01:00", "html_url": "http://h/c"});
    Mock::given(method("GET"))
        .and(path("/api/v1/repos/acme/app/issues/3/comments"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([comment])))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/v1/repos/acme/app/issues/3/comments"))
        .respond_with(ResponseTemplate::new(201).set_body_json(comment.clone()))
        .expect(1)
        .mount(&server)
        .await;
    let a = adapter(&server);
    let listed = a.list_comments(&repo(), 3, IssueKind::Issue).await.unwrap();
    assert_eq!(listed[0].author, "bot");
    let posted = a
        .post_comment(&repo(), 3, IssueKind::Issue, "hi")
        .await
        .unwrap();
    assert_eq!(posted.id, 5);
    let sent = &server.received_requests().await.unwrap();
    let post = sent.iter().find(|r| r.method.as_str() == "POST").unwrap();
    let body: Value = serde_json::from_slice(&post.body).unwrap();
    assert_eq!(body, json!({"body": "hi"}));
}

#[tokio::test]
async fn label_counts_use_total_count_header() {
    let server = MockServer::start().await;
    Mock::given(path("/api/v1/repos/acme/app/issues"))
        .and(query_param("labels", "agent:waiting"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("X-Total-Count", "42")
                .set_body_json(json!([])),
        )
        .mount(&server)
        .await;
    let counts = adapter(&server)
        .label_counts(&repo(), &["agent:waiting".into()])
        .await
        .unwrap();
    assert_eq!(
        (counts[0].label.as_str(), counts[0].open),
        ("agent:waiting", 42)
    );
}

#[tokio::test]
async fn label_counts_fall_back_to_paging_without_total_header() {
    let server = MockServer::start().await;
    Mock::given(path("/api/v1/repos/acme/app/issues"))
        .and(query_param("labels", "agent:waiting"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {"number": 1, "title": "a", "state": "open", "updated_at": "2026-11-09T10:00:00Z",
             "html_url": "http://h/1"},
            {"number": 2, "title": "b", "state": "open", "updated_at": "2026-11-09T10:00:00Z",
             "html_url": "http://h/2"}
        ])))
        .mount(&server)
        .await;
    let counts = adapter(&server)
        .label_counts(&repo(), &["agent:waiting".into()])
        .await
        .unwrap();
    assert_eq!(counts[0].open, 2);
}

#[tokio::test]
async fn missing_scopes_collects_forbidden_probes_and_never_asks_for_notifications() {
    let server = MockServer::start().await;
    Mock::given(path("/api/v1/repos/issues/search"))
        .respond_with(ResponseTemplate::new(403).set_body_json(
            json!({"message": "token does not have at least one of required scope(s): [read:issue]"}),
        ))
        .mount(&server)
        .await;
    Mock::given(path("/api/v1/user"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"login": "s"})))
        .mount(&server)
        .await;
    Mock::given(path("/api/v1/user/repos"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
        .mount(&server)
        .await;
    let missing = adapter(&server).missing_scopes().await.unwrap();
    assert_eq!(missing, vec!["read:issue"]);
    let sent = server.received_requests().await.unwrap();
    assert!(sent.iter().all(|r| !r.url.path().contains("notifications")));
}

#[tokio::test]
async fn extra_scopes_are_probed_with_writes_the_forge_refuses() {
    // #978: a missing scope answers 403 naming it, a present one the validation error (422).
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/v1/repos/migrate"))
        .respond_with(ResponseTemplate::new(422).set_body_json(json!({"message": "invalid"})))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/v1/orgs"))
        .respond_with(ResponseTemplate::new(403).set_body_json(json!({
            "message": "token does not have at least one of required scope(s): [write:organization]"
        })))
        .expect(1)
        .mount(&server)
        .await;
    let missing = adapter(&server).missing_extra_scopes().await.unwrap();
    assert_eq!(missing, vec!["write:organization"]);
    // Only empty bodies are sent, so the forge has nothing it could create.
    for request in server.received_requests().await.unwrap() {
        assert_eq!(request.body, b"{}");
    }
    server.verify().await;

    // An older forge without scoped tokens or the endpoint: nothing is reported missing.
    let old = MockServer::start().await;
    assert!(
        adapter(&old)
            .missing_extra_scopes()
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn status_codes_map_to_structured_errors_without_token() {
    let server = MockServer::start().await;
    let a = adapter(&server);
    let cases = [
        (401, "Unauthorized"),
        (403, "Forbidden"),
        (404, "NotFound"),
        (500, "Server"),
        (503, "Server"),
    ];
    for (status, expected) in cases {
        server.reset().await;
        Mock::given(path("/api/v1/user"))
            .respond_with(mock_status(&server, status).await.set_body_string(TOKEN))
            .mount(&server)
            .await;
        let err = a.current_user().await.unwrap_err();
        assert_clean(&err);
        let dbg = format!("{err:?}");
        assert!(dbg.starts_with(expected), "{status}: {dbg}");
    }
}

#[tokio::test]
async fn forbidden_reports_missing_scope() {
    let server = MockServer::start().await;
    Mock::given(path("/api/v1/user"))
        .respond_with(ResponseTemplate::new(403).set_body_json(
            json!({"message": "token does not have at least one of required scope(s): [read:user]"}),
        ))
        .mount(&server)
        .await;
    let err = adapter(&server).current_user().await.unwrap_err();
    match err {
        ForgeError::Forbidden { missing_scope } => {
            assert_eq!(missing_scope.as_deref(), Some("read:user"));
        }
        other => panic!("unexpected {other:?}"),
    }
}

#[tokio::test]
async fn rate_limit_carries_retry_after() {
    // Keep the host gate's 17-second backoff off the pooled origins used by other tests.
    let server = MockServer::builder().start().await;
    Mock::given(path("/api/v1/user"))
        .respond_with(ResponseTemplate::new(429).insert_header("Retry-After", "17"))
        .mount(&server)
        .await;
    let err = adapter(&server).current_user().await.unwrap_err();
    assert_clean(&err);
    assert!(matches!(
        err,
        ForgeError::RateLimited { retry_after: Some(d) } if d == Duration::from_secs(17)
    ));
}

#[tokio::test]
async fn refused_connection_is_unreachable() {
    // Bind and release a port: nothing listens there afterwards.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let uri = format!("http://{}", listener.local_addr().unwrap());
    drop(listener);
    let err = GiteaAdapter::new(&uri, TOKEN)
        .unwrap()
        .current_user()
        .await
        .unwrap_err();
    assert!(matches!(err, ForgeError::Unreachable), "{err:?}");
    assert_clean(&err);
}

#[tokio::test]
async fn invalid_inputs_and_factory() {
    assert!(matches!(
        GiteaAdapter::new("not a url", TOKEN),
        Err(ForgeError::InvalidBaseUrl)
    ));
    let bad = GiteaAdapter::new("https://h.example", "bad\ntoken");
    let err = bad.unwrap_err();
    assert_clean(&err);
    assert!(adapter_for(ForgeKind::Gitea, "https://h.example", TOKEN).is_ok());
    assert!(adapter_for(ForgeKind::GitHub, "https://h.example", TOKEN).is_ok());
    assert!(adapter_for(ForgeKind::GitLab, "https://h.example", TOKEN).is_ok());
}

#[test]
fn adapter_debug_hides_token() {
    let a = GiteaAdapter::new("https://h.example", TOKEN).unwrap();
    assert!(!format!("{a:?}").contains(TOKEN));
}

#[tokio::test]
async fn open_pulls_map_combined_status_and_mergeable() {
    use gitoodo_core::model::{ChecksState, Mergeable};
    let server = MockServer::start().await;
    Mock::given(path("/api/v1/repos/acme/app/pulls"))
        .and(query_param("state", "open"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {"number": 5, "title": "Gate", "body": "Closes #170", "mergeable": true,
             "html_url": "http://internal/acme/app/pulls/5", "head": {"sha": "aaa"},
             "user": {"login": "alice-bot"}, "labels": [{"name": "status/in-review"}]},
            {"number": 6, "title": "Conflict", "body": null, "mergeable": false,
             "html_url": "http://internal/acme/app/pulls/6", "head": {"sha": "bbb"}}
        ])))
        .mount(&server)
        .await;
    Mock::given(path("/api/v1/repos/acme/app/commits/aaa/status"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"state": "failure", "total_count": 2})),
        )
        .mount(&server)
        .await;
    // Forgejo answers `pending` with zero statuses for a commit nothing reported on.
    Mock::given(path("/api/v1/repos/acme/app/commits/bbb/status"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"state": "pending", "total_count": 0})),
        )
        .mount(&server)
        .await;
    let pulls = adapter(&server).open_pulls(&repo()).await.unwrap();
    assert_eq!(pulls.len(), 2);
    assert_eq!(
        (pulls[0].number, pulls[0].linked_issues.as_slice()),
        (5, [170].as_slice())
    );
    assert_eq!(
        (pulls[0].checks, pulls[0].mergeable),
        (ChecksState::Failure, Mergeable::Yes)
    );
    assert_eq!(
        (pulls[1].checks, pulls[1].mergeable),
        (ChecksState::None, Mergeable::Conflict)
    );
    assert!(pulls[1].linked_issues.is_empty());
    // The author is read for #709; a missing user stays empty, and only the sync flags bots.
    assert_eq!(pulls[0].author, "alice-bot");
    assert_eq!(pulls[1].author, "");
    assert!(!pulls[0].by_orchestrator);
    // Body and labels feed the repo page's search; missing ones stay empty.
    assert_eq!(pulls[0].body, "Closes #170");
    assert_eq!(pulls[0].labels, ["status/in-review"]);
    assert_eq!((pulls[1].body.as_str(), pulls[1].labels.len()), ("", 0));
}

#[tokio::test]
async fn close_issue_patches_state_closed_for_issues_and_pulls() {
    let server = MockServer::start().await;
    Mock::given(method("PATCH"))
        .and(path("/api/v1/repos/acme/app/issues/5"))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({"number": 5})))
        .expect(2)
        .mount(&server)
        .await;
    let forge = adapter(&server);
    forge
        .close_issue(&repo(), 5, IssueKind::Issue)
        .await
        .unwrap();
    forge
        .close_issue(&repo(), 5, IssueKind::Pull)
        .await
        .unwrap();
    let sent = server.received_requests().await.unwrap();
    let body: Value = serde_json::from_slice(&sent[0].body).unwrap();
    assert_eq!(body, json!({"state": "closed"}));
}

#[tokio::test]
async fn close_issue_without_permission_is_forbidden() {
    let server = MockServer::start().await;
    Mock::given(method("PATCH"))
        .and(path("/api/v1/repos/acme/app/issues/5"))
        .respond_with(ResponseTemplate::new(403).set_body_json(json!({"message": "Forbidden"})))
        .mount(&server)
        .await;
    let err = adapter(&server)
        .close_issue(&repo(), 5, IssueKind::Issue)
        .await
        .unwrap_err();
    assert!(matches!(err, ForgeError::Forbidden { .. }), "{err:?}");
}

#[tokio::test]
async fn close_issue_precondition_is_rejected_without_retry() {
    let server = MockServer::start().await;
    Mock::given(method("PATCH"))
        .and(path("/api/v1/repos/acme/app/issues/5"))
        .respond_with(
            ResponseTemplate::new(412).set_body_json(json!({"message": "open dependencies"})),
        )
        .expect(1)
        .mount(&server)
        .await;
    let err = adapter(&server)
        .close_issue(&repo(), 5, IssueKind::Issue)
        .await
        .unwrap_err();
    assert!(
        matches!(err, ForgeError::Rejected { status: 412, .. }),
        "{err:?}"
    );
}

#[tokio::test]
async fn reopen_issue_patches_state_open() {
    let server = MockServer::start().await;
    Mock::given(method("PATCH"))
        .and(path("/api/v1/repos/acme/app/issues/5"))
        .and(body_json(json!({"state": "open"})))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({"number": 5})))
        .expect(1)
        .mount(&server)
        .await;
    adapter(&server)
        .reopen_issue(&repo(), 5, IssueKind::Issue)
        .await
        .unwrap();
}

#[tokio::test]
async fn reopen_issue_without_permission_is_forbidden() {
    let server = MockServer::start().await;
    Mock::given(method("PATCH"))
        .and(path("/api/v1/repos/acme/app/issues/5"))
        .respond_with(ResponseTemplate::new(403).set_body_json(json!({"message": "Forbidden"})))
        .mount(&server)
        .await;
    let err = adapter(&server)
        .reopen_issue(&repo(), 5, IssueKind::Issue)
        .await
        .unwrap_err();
    assert!(matches!(err, ForgeError::Forbidden { .. }), "{err:?}");
}

#[tokio::test]
async fn closed_page_reads_one_page_of_issues_and_pulls() {
    let server = MockServer::start().await;
    Mock::given(path("/api/v1/repos/acme/app/issues"))
        .and(query_param("state", "closed"))
        .and(query_param("sort", "recentupdate"))
        .and(query_param("page", "2"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header(
                    "Link",
                    "<http://x/api/v1/repos/acme/app/issues?page=3>; rel=\"next\"",
                )
                .insert_header("X-Total-Count", "138")
                .set_body_json(json!([
                    {"number": 4, "title": "Old bug", "state": "closed", "body": "Was broken",
                     "labels": [{"name": "bug"}], "updated_at": "2026-11-01T10:00:00Z",
                     "closed_at": "2026-10-31T09:00:00Z", "html_url": "http://h/4"},
                    {"number": 5, "title": "Old pull", "state": "closed",
                     "updated_at": "2026-11-02T10:00:00Z", "html_url": "http://h/5",
                     "pull_request": {"merged": true}},
                    {"number": 6, "title": "Dropped pull", "state": "closed",
                     "updated_at": "2026-11-03T10:00:00Z", "html_url": "http://h/6",
                     "pull_request": {"merged": false}}
                ])),
        )
        .expect(1)
        .mount(&server)
        .await;
    let page = adapter(&server).closed_page(&repo(), 2).await.unwrap();
    assert!(page.more);
    assert_eq!(page.total, Some(138));
    let got: Vec<_> = page
        .items
        .iter()
        .map(|i| (i.issue.number, i.issue.kind, i.issue.open, i.merged))
        .collect();
    assert_eq!(
        got,
        [
            (4, IssueKind::Issue, false, false),
            (5, IssueKind::Pull, false, true),
            (6, IssueKind::Pull, false, false)
        ]
    );
    assert_eq!(page.items[0].issue.labels, ["bug"]);
    assert_eq!(page.items[0].issue.body, "Was broken");
    assert_eq!(
        page.items[0].closed_at,
        Some(time::macros::datetime!(2026-10-31 09:00 UTC))
    );
    assert_eq!(page.items[1].closed_at, None);
}

#[tokio::test]
async fn closed_page_knows_no_close_reason() {
    let server = MockServer::start().await;
    Mock::given(path("/api/v1/repos/acme/app/issues"))
        .and(query_param("state", "closed"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {"number": 4, "title": "Done", "state": "closed",
             "updated_at": "2026-11-01T10:00:00Z", "html_url": "http://h/4"}
        ])))
        .mount(&server)
        .await;
    let page = adapter(&server)
        .closed_page_uncounted(&repo(), 1)
        .await
        .unwrap();
    assert_eq!(page.items[0].reason, None);
}
