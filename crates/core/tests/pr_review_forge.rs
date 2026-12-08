//! The pull request review on mocked forges (#2134): what `pr_review::publish` sends to Forgejo,
//! GitHub and GitLab for line comments, the summary and the status check, and the fallback when a
//! forge refuses a line.

#![expect(
    clippy::unwrap_used,
    reason = "test helpers outside #[test] functions are not covered by clippy.toml"
)]

use std::collections::BTreeSet;
use std::time::Duration;

use gitoodo_core::forge::RetryPolicy;
use gitoodo_core::forge::gitea::GiteaAdapter;
use gitoodo_core::forge::github::GithubAdapter;
use gitoodo_core::forge::gitlab::GitLabAdapter;
use gitoodo_core::forge_language::Locale;
use gitoodo_core::model::Repo;
use gitoodo_core::pr_review::findings::{Finding, Reconciled};
use gitoodo_core::pr_review::publish::{Publish, publish, set_status};
use gitoodo_core::pr_review::report::StatusOf;
use gitoodo_core::pr_review::{Lens, Level, Severity};
use serde_json::{Value, json};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

const FAST: RetryPolicy = RetryPolicy {
    max_retries: 0,
    base_delay: Duration::from_millis(1),
    max_delay: Duration::from_millis(1),
};

fn repo(full: &str, id: u64) -> Repo {
    let (owner, _) = full.split_once('/').unwrap();
    Repo {
        full_name: full.into(),
        owner: owner.into(),
        size_kb: None,
        forge_id: id,
        html_url: format!("http://internal/{full}"),
    }
}

fn finding(id: &str, line: u64, severity: Severity) -> Finding {
    Finding {
        id: id.into(),
        path: "src/a.rs".into(),
        line: Some(line),
        end_line: None,
        severity,
        title: format!("title {id}"),
        detail: format!("detail {id}"),
        lenses: [Lens::Logic].into(),
        inline: true,
    }
}

fn result(findings: Vec<Finding>) -> Reconciled {
    Reconciled {
        new: findings.iter().map(|f| f.id.clone()).collect(),
        findings,
        resolved: Vec::new(),
    }
}

fn comment(id: u64) -> Value {
    json!({"id": id, "user": {"login": "bot"}, "body": "x",
           "created_at": "2026-11-25T10:00:00Z", "html_url": format!("http://internal/c/{id}")})
}

async fn bodies(server: &MockServer, method: &str, at: &str) -> Vec<Value> {
    server
        .received_requests()
        .await
        .unwrap()
        .into_iter()
        .filter(|r: &Request| r.method.as_str() == method && r.url.path() == at)
        .map(|r| serde_json::from_slice(&r.body).unwrap())
        .collect()
}

fn publishing<'a>(repo: &'a Repo, handed: &'a BTreeSet<String>) -> Publish<'a> {
    Publish {
        repo,
        pull: 6,
        head: "abc1234567890",
        base: "dev",
        level: Level::Standard,
        cut: false,
        locale: Locale::De,
        summary: None,
        handed,
        usage: None,
    }
}

/// Forgejo: one review with the line comment at its line of the new file, one summary on the
/// conversation, the status check on the head; a finding off the diff stands in the summary.
#[tokio::test]
async fn forgejo_gets_one_review_one_summary_and_the_status() {
    let server = MockServer::start().await;
    for (m, p, status, body) in [
        (
            "POST",
            "/api/v1/repos/acme/app/pulls/6/reviews",
            200,
            json!({"id": 1}),
        ),
        (
            "POST",
            "/api/v1/repos/acme/app/issues/6/comments",
            201,
            comment(70),
        ),
        (
            "POST",
            "/api/v1/repos/acme/app/statuses/abc1234567890",
            201,
            json!({}),
        ),
    ] {
        Mock::given(method(m))
            .and(path(p))
            .respond_with(ResponseTemplate::new(status).set_body_json(body))
            .mount(&server)
            .await;
    }
    let forge = GiteaAdapter::new(&server.uri(), "tok")
        .unwrap()
        .with_retry(FAST);
    let repo = repo("acme/app", 7);
    let handed = BTreeSet::new();
    let mut off = finding("bb", 300, Severity::Note);
    off.inline = false;
    let mut result = result(vec![finding("aa", 3, Severity::Important), off]);
    let published = publish(&forge, &publishing(&repo, &handed), &mut result).await;
    assert_eq!((published.summary, published.placed), (Some(70), 1));
    assert_eq!(published.summary_url, "http://internal/c/70");
    let reviews = bodies(&server, "POST", "/api/v1/repos/acme/app/pulls/6/reviews").await;
    assert_eq!(reviews.len(), 1);
    assert_eq!(reviews[0]["event"], "COMMENT");
    assert_eq!(reviews[0]["commit_id"], "abc1234567890");
    let comments = reviews[0]["comments"].as_array().unwrap();
    assert_eq!(
        comments.len(),
        1,
        "only the finding on the diff goes on a line"
    );
    assert_eq!(
        (
            comments[0]["path"].as_str(),
            comments[0]["new_position"].as_u64()
        ),
        (Some("src/a.rs"), Some(3))
    );
    assert!(
        comments[0]["body"]
            .as_str()
            .unwrap()
            .contains("<!-- gitoodo:finding aa -->")
    );
    let summary =
        &bodies(&server, "POST", "/api/v1/repos/acme/app/issues/6/comments").await[0]["body"];
    let summary = summary.as_str().unwrap();
    assert!(summary.contains("Gitoodo-Prüfung") && summary.contains("2 Befund(e)"));
    assert!(summary.contains("title bb _(nicht an einer Zeile des Diffs)_"));
    assert!(summary.contains("<!-- gitoodo:auto -->"));
    set_status(
        &forge,
        &repo,
        "abc1234567890",
        (StatusOf::Done(&result.findings), Locale::De),
        &published.summary_url,
    )
    .await;
    let status = &bodies(
        &server,
        "POST",
        "/api/v1/repos/acme/app/statuses/abc1234567890",
    )
    .await[0];
    assert_eq!(status["state"], "failure");
    assert_eq!(status["context"], "gitoodo/review");
    assert_eq!(
        status["description"],
        "1 wichtige(r) Befund(e), 1 Hinweis(e)"
    );
    assert_eq!(status["target_url"], "http://internal/c/70");
}

/// A forge that refuses the whole review is asked line by line; a line it refuses too goes into
/// the summary instead (the fallback).
#[tokio::test]
async fn a_refused_line_falls_back_to_the_summary() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/v1/repos/acme/app/pulls/6/reviews"))
        .respond_with(|request: &Request| {
            let body: Value = serde_json::from_slice(&request.body).unwrap();
            let lines = body["comments"].as_array().map_or(0, Vec::len);
            let refused = body["comments"][0]["new_position"].as_u64() == Some(9);
            if lines > 1 || refused {
                ResponseTemplate::new(422).set_body_json(json!({"message": "line not in diff"}))
            } else {
                ResponseTemplate::new(200).set_body_json(json!({"id": 2}))
            }
        })
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/v1/repos/acme/app/issues/6/comments"))
        .respond_with(ResponseTemplate::new(201).set_body_json(comment(71)))
        .mount(&server)
        .await;
    let forge = GiteaAdapter::new(&server.uri(), "tok")
        .unwrap()
        .with_retry(FAST);
    let repo = repo("acme/app", 7);
    let handed = BTreeSet::new();
    let mut result = result(vec![
        finding("aa", 3, Severity::Important),
        finding("cc", 9, Severity::Important),
    ]);
    let published = publish(&forge, &publishing(&repo, &handed), &mut result).await;
    assert_eq!(published.placed, 1);
    assert!(
        result
            .findings
            .iter()
            .find(|f| f.id == "aa")
            .unwrap()
            .inline
    );
    assert!(
        !result
            .findings
            .iter()
            .find(|f| f.id == "cc")
            .unwrap()
            .inline
    );
    let summary = bodies(&server, "POST", "/api/v1/repos/acme/app/issues/6/comments").await;
    let summary = summary[0]["body"].as_str().unwrap();
    assert!(summary.contains("`src/a.rs:9` · title cc _(nicht an einer Zeile des Diffs)_"));
    assert!(summary.contains("detail cc"));
    assert!(
        !summary.contains("detail aa"),
        "a finding on its line keeps its text there"
    );
}

/// GitHub: the review's comments sit on the right side of the diff; the status names its context
/// and links the summary; a later review edits the summary instead of a new one.
#[tokio::test]
async fn github_gets_right_side_lines_and_an_edited_summary() {
    let server = MockServer::start().await;
    for (m, p, status, body) in [
        (
            "POST",
            "/api/v3/repos/o/r/pulls/6/reviews",
            200,
            json!({"id": 1}),
        ),
        (
            "PATCH",
            "/api/v3/repos/o/r/issues/comments/80",
            200,
            comment(80),
        ),
        (
            "POST",
            "/api/v3/repos/o/r/statuses/abc1234567890",
            201,
            json!({}),
        ),
    ] {
        Mock::given(method(m))
            .and(path(p))
            .respond_with(ResponseTemplate::new(status).set_body_json(body))
            .mount(&server)
            .await;
    }
    let forge = GithubAdapter::new(&server.uri(), "tok").unwrap();
    let repo = repo("o/r", 0);
    let handed = BTreeSet::new();
    let mut ranged = finding("aa", 3, Severity::Important);
    ranged.end_line = Some(5);
    let mut result = result(vec![ranged]);
    let published = publish(
        &forge,
        &Publish {
            summary: Some(80),
            ..publishing(&repo, &handed)
        },
        &mut result,
    )
    .await;
    assert_eq!(published.summary, Some(80));
    let review = &bodies(&server, "POST", "/api/v3/repos/o/r/pulls/6/reviews").await[0];
    let line = &review["comments"][0];
    assert_eq!(
        (line["line"].as_u64(), line["start_line"].as_u64()),
        (Some(5), Some(3))
    );
    assert_eq!(
        (line["side"].as_str(), line["start_side"].as_str()),
        (Some("RIGHT"), Some("RIGHT"))
    );
    assert_eq!(
        bodies(&server, "PATCH", "/api/v3/repos/o/r/issues/comments/80")
            .await
            .len(),
        1
    );
    set_status(
        &forge,
        &repo,
        "abc1234567890",
        (StatusOf::Done(&[]), Locale::En),
        "http://internal/c/80",
    )
    .await;
    let status = &bodies(&server, "POST", "/api/v3/repos/o/r/statuses/abc1234567890").await[0];
    assert_eq!(
        (status["state"].as_str(), status["description"].as_str()),
        (Some("success"), Some("No findings"))
    );
}

/// GitLab: one discussion per finding at its new line, placed with the merge request's diff
/// versions; a running review is `running`, a failed one `failed`.
#[tokio::test]
async fn gitlab_places_discussions_with_the_diff_versions() {
    let server = MockServer::start().await;
    for (m, p, status, body) in [
        (
            "GET",
            "/api/v4/projects/9/merge_requests/6",
            200,
            json!({"diff_refs": {"base_sha": "b0", "start_sha": "s0", "head_sha": "abc1234567890"}}),
        ),
        (
            "POST",
            "/api/v4/projects/9/merge_requests/6/discussions",
            201,
            json!({"id": "d1"}),
        ),
        (
            "POST",
            "/api/v4/projects/9/merge_requests/6/notes",
            201,
            json!({
                "id": 90, "author": {"username": "bot"}, "body": "x",
                "created_at": "2026-11-25T10:00:00Z"
            }),
        ),
        (
            "POST",
            "/api/v4/projects/9/statuses/abc1234567890",
            201,
            json!({}),
        ),
    ] {
        Mock::given(method(m))
            .and(path(p))
            .respond_with(ResponseTemplate::new(status).set_body_json(body))
            .mount(&server)
            .await;
    }
    let forge = GitLabAdapter::new(&server.uri(), "tok").unwrap();
    let repo = repo("g/r", 9);
    let handed = BTreeSet::new();
    let mut result = result(vec![
        finding("aa", 3, Severity::Important),
        finding("bb", 7, Severity::Note),
    ]);
    let published = publish(&forge, &publishing(&repo, &handed), &mut result).await;
    assert_eq!(published.placed, 2);
    let discussions = bodies(
        &server,
        "POST",
        "/api/v4/projects/9/merge_requests/6/discussions",
    )
    .await;
    assert_eq!(discussions.len(), 2);
    let position = &discussions[0]["position"];
    assert_eq!(position["base_sha"], "b0");
    assert_eq!(position["start_sha"], "s0");
    assert_eq!(position["head_sha"], "abc1234567890");
    assert_eq!(
        (position["new_path"].as_str(), position["new_line"].as_u64()),
        (Some("src/a.rs"), Some(3))
    );
    for (outcome, want) in [
        (StatusOf::Running(Level::Quick), "running"),
        (
            StatusOf::Failed(gitoodo_core::pr_review::report::Failure::Limit),
            "failed",
        ),
    ] {
        set_status(&forge, &repo, "abc1234567890", (outcome, Locale::En), "").await;
        let sent = bodies(&server, "POST", "/api/v4/projects/9/statuses/abc1234567890").await;
        let last = sent.last().unwrap();
        assert_eq!(
            (last["state"].as_str(), last["name"].as_str()),
            (Some(want), Some("gitoodo/review"))
        );
    }
}
