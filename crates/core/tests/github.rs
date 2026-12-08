//! GitHub adapter against a mock server: happy paths, pagination, error mapping, token hygiene.

#![expect(
    clippy::unwrap_used,
    reason = "test helpers outside #[test] functions are not covered by clippy.toml"
)]

use std::time::Duration;

use gitoodo_core::forge::github::GithubAdapter;
use gitoodo_core::forge::{ForgeAdapter, ForgeError, adapter_for};
use gitoodo_core::model::{ForgeKind, IssueKind, IssueQuery, Repo};
use serde_json::{Value, json};
use wiremock::matchers::{body_json, header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

const TOKEN: &str = "ghp_s3cr3t-token-value";

/// A non-github.com origin is treated as GHES: the adapter appends `/api/v3`.
fn adapter(server: &MockServer) -> GithubAdapter {
    GithubAdapter::new(&server.uri(), TOKEN).unwrap()
}

fn repo() -> Repo {
    Repo {
        full_name: "acme/app".into(),
        owner: "acme".into(),
        size_kb: None,
        forge_id: 7,
        html_url: "https://ghe/acme/app".into(),
    }
}

fn issue_json(n: u64, pull: bool) -> Value {
    let mut v = json!({
        "number": n, "title": format!("issue {n}"), "body": "text", "state": "open",
        "labels": [{"name": "an:mensch"}], "assignees": [{"login": "silvio"}],
        "user": {"login": "bot"}, "comments": 2,
        "updated_at": "2026-11-09T10:00:00Z", "html_url": format!("https://ghe/acme/app/issues/{n}")
    });
    if pull {
        v["pull_request"] = json!({"url": "x"});
    }
    v
}

fn assert_clean(err: &ForgeError) {
    assert!(!err.to_string().contains(TOKEN), "Display leaked: {err}");
    assert!(!format!("{err:?}").contains(TOKEN), "Debug leaked: {err:?}");
}

async fn mock_get(server: &MockServer, p: &str, response: ResponseTemplate) {
    Mock::given(method("GET"))
        .and(path(p))
        .respond_with(response)
        .mount(server)
        .await;
}

#[tokio::test]
async fn current_user_sends_bearer_and_api_headers() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/v3/user"))
        .and(header("authorization", format!("Bearer {TOKEN}").as_str()))
        .and(header("accept", "application/vnd.github+json"))
        .and(header("x-github-api-version", "2022-11-28"))
        .respond_with(ResponseTemplate::new(200).set_body_json(
            json!({"login": "silvio", "name": null, "avatar_url": "https://a/x.png"}),
        ))
        .mount(&server)
        .await;
    let user = adapter(&server).current_user().await.unwrap();
    assert_eq!(user.login, "silvio");
    assert_eq!(user.display_name, None);
    assert_eq!(user.avatar_url.as_deref(), Some("https://a/x.png"));
}

#[tokio::test]
async fn adapter_for_builds_github() {
    let server = MockServer::start().await;
    mock_get(
        &server,
        "/api/v3/user",
        ResponseTemplate::new(200).set_body_json(json!({"login": "s"})),
    )
    .await;
    let a = adapter_for(ForgeKind::GitHub, &server.uri(), TOKEN).unwrap();
    assert_eq!(a.current_user().await.unwrap().login, "s");
}

#[tokio::test]
async fn repos_are_paginated_over_link_header() {
    let server = MockServer::start().await;
    let repo_json = |id: u64| json!({"id": id, "full_name": format!("o/r{id}"), "html_url": "https://h/o", "owner": {"login": "o"}});
    Mock::given(path("/api/v3/user/repos"))
        .and(query_param("page", "1"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("Link", "<https://x/?page=2>; rel=\"next\"")
                .set_body_json(json!([repo_json(1), repo_json(2)])),
        )
        .mount(&server)
        .await;
    Mock::given(path("/api/v3/user/repos"))
        .and(query_param("page", "2"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("Link", "<https://x/?page=1>; rel=\"prev\"")
                .set_body_json(json!([repo_json(3)])),
        )
        .mount(&server)
        .await;
    let repos = adapter(&server).list_repos().await.unwrap();
    let ids: Vec<u64> = repos.iter().map(|r| r.forge_id).collect();
    assert_eq!(ids, vec![1, 2, 3]);
    assert_eq!(repos[0].owner, "o");
}

#[tokio::test]
async fn issues_endpoint_pulls_are_told_apart_and_filters_are_sent() {
    let server = MockServer::start().await;
    Mock::given(path("/api/v3/repos/acme/app/issues"))
        .and(query_param("state", "open"))
        .and(query_param("labels", "an:mensch,x"))
        .and(query_param("assignee", "silvio"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!([issue_json(1, false), issue_json(2, true)])),
        )
        .mount(&server)
        .await;
    let a = adapter(&server);
    let mut query = IssueQuery {
        labels: vec!["an:mensch".into(), "x".into()],
        assignee: Some("silvio".into()),
        kind: None,
    };
    let all = a.list_issues(&repo(), &query).await.unwrap();
    assert_eq!(all.len(), 2);
    assert_eq!(all[0].kind, IssueKind::Issue);
    assert_eq!(all[1].kind, IssueKind::Pull);
    assert_eq!(all[0].assignees, vec!["silvio"]);
    query.kind = Some(IssueKind::Pull);
    let pulls = a.list_issues(&repo(), &query).await.unwrap();
    assert_eq!(pulls.len(), 1);
    assert_eq!(pulls[0].number, 2);
}

#[tokio::test]
async fn pagination_without_link_header_stops_at_short_page() {
    let server = MockServer::start().await;
    let full: Vec<Value> = (1..=50).map(|n| issue_json(n, false)).collect();
    Mock::given(path("/api/v3/repos/acme/app/issues"))
        .and(query_param("page", "1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(full))
        .mount(&server)
        .await;
    Mock::given(path("/api/v3/repos/acme/app/issues"))
        .and(query_param("page", "2"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([issue_json(51, false)])))
        .mount(&server)
        .await;
    let got = adapter(&server)
        .list_issues(&repo(), &IssueQuery::default())
        .await
        .unwrap();
    assert_eq!(got.len(), 51);
}

/// GitHub's "blocked by" issue dependencies, here and in another repository; a server without
/// them (404) reports none.
#[tokio::test]
async fn issue_blockers_read_blocked_by() {
    let server = MockServer::start().await;
    mock_get(
        &server,
        "/api/v3/repos/acme/app/issues/5/dependencies/blocked_by",
        ResponseTemplate::new(200).set_body_json(json!([
            {"number": 2, "repository_url": "https://ghe/api/v3/repos/acme/app"},
            {"number": 9, "repository_url": "https://ghe/api/v3/repos/acme/lib"}
        ])),
    )
    .await;
    mock_get(
        &server,
        "/api/v3/repos/acme/app/issues/6/dependencies/blocked_by",
        ResponseTemplate::new(404).set_body_json(json!({"message": "Not Found"})),
    )
    .await;
    let a = adapter(&server);
    assert_eq!(
        a.issue_blockers(&repo(), 5).await.unwrap(),
        vec![("acme/app".to_owned(), 2), ("acme/lib".to_owned(), 9)]
    );
    assert!(a.issue_blockers(&repo(), 6).await.unwrap().is_empty());
}

#[tokio::test]
async fn get_issue_comments_and_post_comment() {
    let server = MockServer::start().await;
    mock_get(
        &server,
        "/api/v3/repos/acme/app/issues/5",
        ResponseTemplate::new(200).set_body_json(issue_json(5, false)),
    )
    .await;
    let comment = json!({"id": 9, "user": {"login": "bot"}, "body": "hi",
        "created_at": "2026-11-09T11:00:00Z", "html_url": "https://ghe/c/9"});
    mock_get(
        &server,
        "/api/v3/repos/acme/app/issues/5/comments",
        ResponseTemplate::new(200).set_body_json(json!([comment])),
    )
    .await;
    Mock::given(method("POST"))
        .and(path("/api/v3/repos/acme/app/issues/5/comments"))
        .respond_with(ResponseTemplate::new(201).set_body_json(comment))
        .mount(&server)
        .await;
    let a = adapter(&server);
    let one = a.get_issue(&repo(), 5, IssueKind::Issue).await.unwrap();
    assert_eq!(one.number, 5);
    let comments = a.list_comments(&repo(), 5, IssueKind::Issue).await.unwrap();
    assert_eq!(comments[0].author, "bot");
    let posted = a
        .post_comment(&repo(), 5, IssueKind::Issue, "hi")
        .await
        .unwrap();
    assert_eq!(posted.id, 9);
}

#[tokio::test]
async fn label_counts_ignore_pulls_and_keep_order() {
    let server = MockServer::start().await;
    Mock::given(path("/api/v3/repos/acme/app/issues"))
        .and(query_param("labels", "a"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            issue_json(1, false),
            issue_json(2, true),
            issue_json(3, false)
        ])))
        .mount(&server)
        .await;
    Mock::given(path("/api/v3/repos/acme/app/issues"))
        .and(query_param("labels", "b"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
        .mount(&server)
        .await;
    let counts = adapter(&server)
        .label_counts(&repo(), &["a".into(), "b".into()])
        .await
        .unwrap();
    assert_eq!(
        counts
            .iter()
            .map(|c| (c.label.as_str(), c.open))
            .collect::<Vec<_>>(),
        vec![("a", 2), ("b", 0)]
    );
}

#[tokio::test]
async fn classic_token_scopes_come_from_header() {
    let server = MockServer::start().await;
    mock_get(
        &server,
        "/api/v3/user",
        ResponseTemplate::new(200)
            .insert_header("X-OAuth-Scopes", "public_repo, read:user")
            .set_body_json(json!({"login": "s"})),
    )
    .await;
    let missing = adapter(&server).missing_scopes().await.unwrap();
    assert!(missing.is_empty());
}

#[tokio::test]
async fn delete_repo_is_an_extra_scope_of_classic_tokens() {
    let server = MockServer::start().await;
    mock_get(
        &server,
        "/api/v3/user",
        ResponseTemplate::new(200)
            .insert_header("X-OAuth-Scopes", "repo, read:user")
            .set_body_json(json!({"login": "s"})),
    )
    .await;
    let a = adapter(&server);
    assert!(a.missing_scopes().await.unwrap().is_empty());
    assert_eq!(a.missing_extra_scopes().await.unwrap(), vec!["delete_repo"]);

    // Fine-grained tokens reveal nothing: no extra scope is reported.
    let fine = MockServer::start().await;
    mock_get(
        &fine,
        "/api/v3/user",
        ResponseTemplate::new(200).set_body_json(json!({"login": "s"})),
    )
    .await;
    assert!(
        adapter(&fine)
            .missing_extra_scopes()
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn fine_grained_token_is_probed() {
    let server = MockServer::start().await;
    mock_get(
        &server,
        "/api/v3/user",
        ResponseTemplate::new(200).set_body_json(json!({"login": "s"})),
    )
    .await;
    mock_get(
        &server,
        "/api/v3/user/repos",
        ResponseTemplate::new(200).set_body_json(json!([])),
    )
    .await;
    let missing = adapter(&server).missing_scopes().await.unwrap();
    assert!(missing.is_empty());
}

#[tokio::test]
async fn unauthorized_maps_without_token() {
    let server = MockServer::start().await;
    mock_get(
        &server,
        "/api/v3/user",
        ResponseTemplate::new(401).set_body_json(json!({"message": "Bad credentials"})),
    )
    .await;
    let err = adapter(&server).current_user().await.unwrap_err();
    assert!(matches!(err, ForgeError::Unauthorized));
    assert_clean(&err);
}

#[tokio::test]
async fn forbidden_without_rate_limit_is_a_permission_error() {
    let server = MockServer::start().await;
    mock_get(
        &server,
        "/api/v3/user/repos",
        ResponseTemplate::new(403)
            .insert_header("x-ratelimit-remaining", "4000")
            .set_body_json(json!({"message": "Resource not accessible by personal access token"})),
    )
    .await;
    let err = adapter(&server).list_repos().await.unwrap_err();
    assert!(matches!(err, ForgeError::Forbidden { .. }), "{err:?}");
    assert_clean(&err);
}

#[tokio::test]
async fn forbidden_reports_the_accepted_scope_header() {
    let server = MockServer::start().await;
    mock_get(
        &server,
        "/api/v3/user/repos",
        ResponseTemplate::new(403)
            .insert_header("x-ratelimit-remaining", "4000")
            .insert_header("X-Accepted-OAuth-Scopes", "repo")
            .set_body_json(json!({"message": "Forbidden"})),
    )
    .await;
    let err = adapter(&server).list_repos().await.unwrap_err();
    assert!(
        matches!(&err, ForgeError::Forbidden { missing_scope: Some(s) } if s == "repo"),
        "{err:?}"
    );
}

#[tokio::test]
async fn forbidden_with_exhausted_quota_is_rate_limited() {
    let server = MockServer::start().await;
    let reset = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
        + 120;
    mock_get(
        &server,
        "/api/v3/user/repos",
        ResponseTemplate::new(403)
            .insert_header("x-ratelimit-remaining", "0")
            .insert_header("x-ratelimit-reset", reset.to_string().as_str())
            .set_body_json(json!({"message": "API rate limit exceeded"})),
    )
    .await;
    let err = adapter(&server).list_repos().await.unwrap_err();
    let ForgeError::RateLimited {
        retry_after: Some(wait),
    } = &err
    else {
        panic!("expected RateLimited with wait, got {err:?}");
    };
    assert!(*wait > Duration::from_secs(100) && *wait <= Duration::from_secs(120));
    assert_clean(&err);
}

#[tokio::test]
async fn secondary_rate_limit_uses_retry_after() {
    let server = MockServer::start().await;
    mock_get(
        &server,
        "/api/v3/user/repos",
        ResponseTemplate::new(403)
            .insert_header("retry-after", "60")
            .set_body_json(json!({"message": "You have exceeded a secondary rate limit."})),
    )
    .await;
    let err = adapter(&server).list_repos().await.unwrap_err();
    assert!(matches!(
        err,
        ForgeError::RateLimited { retry_after: Some(d) } if d == Duration::from_secs(60)
    ));
    mock_get(
        &server,
        "/api/v3/user",
        ResponseTemplate::new(429).insert_header("retry-after", "30"),
    )
    .await;
    let err = adapter(&server).current_user().await.unwrap_err();
    assert!(matches!(
        err,
        ForgeError::RateLimited { retry_after: Some(d) } if d == Duration::from_secs(30)
    ));
    assert_clean(&err);
}

#[tokio::test]
async fn server_error_and_unreachable_do_not_leak_token() {
    let server = MockServer::start().await;
    mock_get(&server, "/api/v3/user", ResponseTemplate::new(502)).await;
    let err = adapter(&server).current_user().await.unwrap_err();
    assert!(matches!(err, ForgeError::Server { status: 502, .. }));
    assert_clean(&err);

    let dead = GithubAdapter::new("http://127.0.0.1:1", TOKEN).unwrap();
    let err = dead.current_user().await.unwrap_err();
    assert!(matches!(err, ForgeError::Unreachable));
    assert_clean(&err);
    assert!(!format!("{dead:?}").contains(TOKEN));
}

#[tokio::test]
async fn open_pulls_combine_statuses_check_runs_and_merge_state() {
    use gitoodo_core::model::{ChecksState, Mergeable};
    let server = MockServer::start().await;
    Mock::given(path("/api/v3/repos/acme/app/pulls"))
        .and(query_param("state", "open"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {"number": 9, "title": "Feature", "body": "Fixes #3 and resolves #1",
             "html_url": "https://ghe/acme/app/pull/9",
             "head": {"sha": "abc", "ref": "gitoodo/3-feature"},
             "user": {"login": "alice-bot"}, "labels": [{"name": "bug"}, {"name": "ui"}]}
        ])))
        .mount(&server)
        .await;
    Mock::given(path("/api/v3/repos/acme/app/pulls/9"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"mergeable": true, "mergeable_state": "blocked"})),
        )
        .mount(&server)
        .await;
    Mock::given(path("/api/v3/repos/acme/app/commits/abc/status"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"state": "success", "total_count": 1})),
        )
        .mount(&server)
        .await;
    Mock::given(path("/api/v3/repos/acme/app/commits/abc/check-runs"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"check_runs": [
                {"status": "completed", "conclusion": "success"},
                {"status": "in_progress", "conclusion": null}
            ]})),
        )
        .mount(&server)
        .await;
    let pulls = adapter(&server).open_pulls(&repo()).await.unwrap();
    assert_eq!(pulls.len(), 1);
    assert_eq!(pulls[0].linked_issues, [1, 3]);
    assert_eq!(
        (pulls[0].checks, pulls[0].mergeable),
        (ChecksState::Pending, Mergeable::Blocked)
    );
    assert_eq!(pulls[0].author, "alice-bot");
    assert_eq!(pulls[0].body, "Fixes #3 and resolves #1");
    assert_eq!(pulls[0].labels, ["bug", "ui"]);
    assert_eq!(pulls[0].head_branch, "gitoodo/3-feature");
}

#[tokio::test]
async fn open_pulls_keep_statuses_when_check_runs_are_forbidden() {
    use gitoodo_core::model::ChecksState;
    let server = MockServer::start().await;
    Mock::given(path("/api/v3/repos/acme/app/pulls"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {"number": 2, "title": "x", "body": null,
             "html_url": "https://ghe/acme/app/pull/2", "head": {"sha": "def"}}
        ])))
        .mount(&server)
        .await;
    Mock::given(path("/api/v3/repos/acme/app/pulls/2"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"mergeable": null})))
        .mount(&server)
        .await;
    Mock::given(path("/api/v3/repos/acme/app/commits/def/status"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"state": "failure", "total_count": 1})),
        )
        .mount(&server)
        .await;
    Mock::given(path("/api/v3/repos/acme/app/commits/def/check-runs"))
        .respond_with(ResponseTemplate::new(403).set_body_json(json!({"message": "nope"})))
        .mount(&server)
        .await;
    let pulls = adapter(&server).open_pulls(&repo()).await.unwrap();
    assert_eq!(pulls[0].checks, ChecksState::Failure);
}

#[tokio::test]
async fn close_issue_patches_state_closed_for_issues_and_pulls() {
    let server = MockServer::start().await;
    Mock::given(method("PATCH"))
        .and(path("/api/v3/repos/acme/app/issues/5"))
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
        .and(path("/api/v3/repos/acme/app/issues/5"))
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
async fn reopen_issue_patches_state_open() {
    let server = MockServer::start().await;
    Mock::given(method("PATCH"))
        .and(path("/api/v3/repos/acme/app/issues/5"))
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
        .and(path("/api/v3/repos/acme/app/issues/5"))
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
async fn closed_page_sorts_by_update_and_tells_pulls_apart() {
    let server = MockServer::start().await;
    Mock::given(path("/api/v3/repos/acme/app/issues"))
        .and(query_param("state", "closed"))
        .and(query_param("sort", "updated"))
        .and(query_param("page", "1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {"number": 8, "title": "Merged", "state": "closed",
             "updated_at": "2026-11-02T10:00:00Z", "closed_at": "2026-11-02T09:00:00Z",
             "html_url": "https://ghe/acme/app/pull/8",
             "pull_request": {"merged_at": "2026-11-02T09:00:00Z"}},
            {"number": 2, "title": "Fixed", "state": "closed",
             "updated_at": "2026-11-01T10:00:00Z", "html_url": "https://ghe/acme/app/issues/2"}
        ])))
        .expect(1)
        .mount(&server)
        .await;
    let page = adapter(&server).closed_page(&repo(), 1).await.unwrap();
    assert!(!page.more);
    // One page holds them all: the count needs no search.
    assert_eq!(page.total, Some(2));
    let got: Vec<_> = page
        .items
        .iter()
        .map(|i| (i.issue.number, i.issue.kind, i.merged))
        .collect();
    assert_eq!(
        got,
        [(8, IssueKind::Pull, true), (2, IssueKind::Issue, false)]
    );
    assert_eq!(
        page.items[0].closed_at,
        Some(time::macros::datetime!(2026-11-02 09:00 UTC))
    );
}

#[tokio::test]
async fn closed_page_counts_a_long_history_through_the_search() {
    let server = MockServer::start().await;
    let full: Vec<_> = (1..=50)
        .map(|n| {
            json!({"number": n, "title": "t", "state": "closed",
                   "updated_at": "2026-11-01T10:00:00Z",
                   "html_url": format!("https://ghe/acme/app/issues/{n}")})
        })
        .collect();
    Mock::given(path("/api/v3/repos/acme/app/issues"))
        .and(query_param("state", "closed"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!(full)))
        .mount(&server)
        .await;
    for (kind, count) in [("issue", 120), ("pr", 18)] {
        Mock::given(path("/api/v3/search/issues"))
            .and(query_param(
                "q",
                format!("repo:acme/app is:{kind} is:closed"),
            ))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({"total_count": count, "items": []})),
            )
            .expect(1)
            .mount(&server)
            .await;
    }
    let page = adapter(&server).closed_page(&repo(), 1).await.unwrap();
    assert!(page.more);
    assert_eq!(page.total, Some(138));
    // Later pages do not count again.
    let page = adapter(&server).closed_page(&repo(), 2).await.unwrap();
    assert_eq!(page.total, None);
}

#[tokio::test]
async fn closed_page_reads_why_an_issue_was_closed_and_can_skip_the_count() {
    let server = MockServer::start().await;
    let mut full: Vec<_> = (3..=50)
        .map(|n| {
            json!({"number": n, "title": "t", "state": "closed",
                   "updated_at": "2026-11-01T10:00:00Z",
                   "html_url": format!("https://ghe/acme/app/issues/{n}")})
        })
        .collect();
    full.insert(
        0,
        json!({"number": 1, "title": "Won't do", "state": "closed",
        "state_reason": "not_planned", "updated_at": "2026-11-02T10:00:00Z",
        "html_url": "https://ghe/acme/app/issues/1"}),
    );
    full.insert(
        1,
        json!({"number": 2, "title": "Done", "state": "closed",
        "state_reason": "completed", "updated_at": "2026-11-02T09:00:00Z",
        "html_url": "https://ghe/acme/app/issues/2"}),
    );
    Mock::given(path("/api/v3/repos/acme/app/issues"))
        .and(query_param("state", "closed"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!(full)))
        .mount(&server)
        .await;
    Mock::given(path("/api/v3/search/issues"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"total_count": 1})))
        .expect(0)
        .mount(&server)
        .await;
    let page = adapter(&server)
        .closed_page_uncounted(&repo(), 1)
        .await
        .unwrap();
    assert!(page.more);
    assert_eq!(page.total, None, "no search for the count");
    let reasons: Vec<_> = page.items.iter().take(3).map(|i| i.reason).collect();
    assert_eq!(
        reasons,
        [
            Some(gitoodo_core::model::CloseReason::NotPlanned),
            Some(gitoodo_core::model::CloseReason::Completed),
            None
        ]
    );
}
