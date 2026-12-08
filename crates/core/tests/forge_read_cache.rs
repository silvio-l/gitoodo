//! The forge HTTP layer's read cache and failure log against a mock server: repeats inside a poll
//! cost no request, a reply with an `ETag` is asked conditionally in the next poll, and every
//! failed attempt is one `forge.request_failed` line that names the endpoint but no data.

#![expect(clippy::unwrap_used, reason = "test; a panic is the failure")]

use gitoodo_core::forge::ForgeAdapter;
use gitoodo_core::forge::RetryPolicy;
use gitoodo_core::forge::gitea::GiteaAdapter;
use gitoodo_core::forge::read_cache::scoped;
use gitoodo_core::model::{IssueKind, Repo};
use serde_json::json;
use std::time::Duration;
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn repo() -> Repo {
    Repo {
        full_name: "acme/app".into(),
        owner: "acme".into(),
        size_kb: None,
        forge_id: 7,
        html_url: "http://internal/acme/app".into(),
    }
}

fn user() -> serde_json::Value {
    json!({"login": "me", "full_name": null, "avatar_url": null})
}

async fn hits(server: &MockServer, route: &str) -> usize {
    server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|r| r.url.path() == route)
        .count()
}

#[tokio::test]
async fn a_poll_reads_once_and_a_write_makes_the_repo_read_again() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/v1/repos/acme/app/issues/1/comments"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v1/user"))
        .respond_with(ResponseTemplate::new(200).set_body_json(user()))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/v1/repos/acme/app/issues/1/comments"))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({
            "id": 5, "user": {"login": "me"}, "body": "x",
            "created_at": "2026-11-01T10:00:00Z", "html_url": "u"})))
        .mount(&server)
        .await;
    let forge = GiteaAdapter::new(&server.uri(), "t").unwrap();
    let comments = "/api/v1/repos/acme/app/issues/1/comments";
    scoped(async {
        for _ in 0..3 {
            forge
                .list_comments(&repo(), 1, IssueKind::Issue)
                .await
                .unwrap();
            forge.current_user().await.unwrap();
        }
        assert_eq!(hits(&server, comments).await, 1);
        assert_eq!(hits(&server, "/api/v1/user").await, 1);
        forge
            .post_comment(&repo(), 1, IssueKind::Issue, "x")
            .await
            .unwrap();
        forge
            .list_comments(&repo(), 1, IssueKind::Issue)
            .await
            .unwrap();
    })
    .await;
    // 1 read + 1 write + 1 read after the write.
    assert_eq!(hits(&server, comments).await, 3);
    // Outside a poll nothing is kept.
    forge.current_user().await.unwrap();
    forge.current_user().await.unwrap();
    assert_eq!(hits(&server, "/api/v1/user").await, 3);
}

#[tokio::test]
async fn a_reply_with_an_etag_is_asked_conditionally_in_the_next_poll() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/v1/user"))
        .and(header("if-none-match", "\"v1\""))
        .respond_with(ResponseTemplate::new(304))
        .with_priority(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v1/user"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("etag", "\"v1\"")
                .set_body_json(user()),
        )
        .mount(&server)
        .await;
    let forge = GiteaAdapter::new(&server.uri(), "etag-token").unwrap();
    scoped(async { forge.current_user().await.unwrap() }).await;
    let again = scoped(async { forge.current_user().await.unwrap() }).await;
    assert_eq!(again.login, "me", "the kept body answers the 304");
    let requests = server.received_requests().await.unwrap();
    assert_eq!(requests.len(), 2);
    assert!(requests[1].headers.get("if-none-match").is_some());
}

#[test]
fn every_failed_attempt_is_logged_with_its_endpoint_and_outcome() {
    let lines = gitoodo_core::logging::capture_json("classifier", || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            let server = MockServer::start().await;
            Mock::given(method("GET"))
                .and(path("/api/v1/repos/acme/app/issues/42/comments"))
                .respond_with(ResponseTemplate::new(502))
                .up_to_n_times(2)
                .with_priority(1)
                .mount(&server)
                .await;
            Mock::given(method("GET"))
                .and(path("/api/v1/repos/acme/app/issues/42/comments"))
                .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
                .mount(&server)
                .await;
            Mock::given(method("GET"))
                .and(path("/api/v1/repos/acme/app/issues/43/comments"))
                .respond_with(ResponseTemplate::new(404).set_body_json(json!({})))
                .mount(&server)
                .await;
            let forge = GiteaAdapter::new(&server.uri(), "secret-token-value")
                .unwrap()
                .with_retry(RetryPolicy {
                    max_retries: 3,
                    base_delay: Duration::from_millis(1),
                    max_delay: Duration::from_millis(10),
                });
            forge
                .list_comments(&repo(), 42, IssueKind::Issue)
                .await
                .unwrap();
            assert!(
                forge
                    .list_comments(&repo(), 43, IssueKind::Issue)
                    .await
                    .is_err()
            );
        });
    });
    let failed: Vec<_> = lines
        .iter()
        .filter(|l| l["event"] == "forge.request_failed" && l["level"] == "warn")
        .collect();
    // The second identical failure inside 10 minutes is counted, not written.
    assert_eq!(failed.len(), 1, "{lines:#?}");
    let ctx = &failed[0]["ctx"];
    assert_eq!(ctx["endpoint"], "/api/v1/repos/*/*/issues/*/comments");
    assert_eq!(ctx["repo"], "acme/app");
    assert_eq!(ctx["status"], 502);
    assert_eq!(ctx["kind"], "server_error");
    assert_eq!(ctx["outcome"], "retrying");
    assert_eq!(ctx["attempt"], 1);
    assert!(ctx["host"].as_str().unwrap().starts_with("127.0.0.1:"));
    let recovered = lines
        .iter()
        .find(|l| l["event"] == "forge.request_recovered")
        .expect("recovery line");
    assert_eq!(recovered["ctx"]["attempts"], 3);
    // A 404 is an answer the callers handle: debug, not a warning.
    assert!(lines.iter().any(|l| {
        l["event"] == "forge.request_failed" && l["level"] == "debug" && l["ctx"]["status"] == 404
    }));
    let text = serde_json::to_string(&lines).unwrap();
    assert!(!text.contains("secret-token-value"));
    assert!(!text.contains("limit=50"), "no query in the log");
}
