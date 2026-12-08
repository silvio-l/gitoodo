//! Question snapshot against recorded-style responses of all three forge families.

#![expect(
    clippy::unwrap_used,
    reason = "test helpers outside #[test] functions are not covered by clippy.toml"
)]

use gitoodo_core::forge::ForgeAdapter;
use gitoodo_core::forge::gitea::GiteaAdapter;
use gitoodo_core::forge::github::GithubAdapter;
use gitoodo_core::forge::gitlab::GitLabAdapter;
use gitoodo_core::model::{IssueKind, Repo};
use gitoodo_core::store::views::IssueFilterConfig;
use gitoodo_core::sync::questions::{QuestionEntry, SnapshotError, question_snapshot};
use serde_json::{Value, json};
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

const CARD: &str = "<!-- gitoodo:questions v2 id=\"release-1\" kind=\"approval\" -->\n@silvio **Silvio**\n\
1. Release now? (yes/no)\n   Recommendation: yes\n<!-- /gitoodo:questions -->";

fn repo(forge_id: u64) -> Repo {
    Repo {
        full_name: "acme/app".into(),
        owner: "acme".into(),
        size_kb: None,
        forge_id,
        html_url: "http://internal/acme/app".into(),
    }
}

fn filter() -> IssueFilterConfig {
    IssueFilterConfig {
        labels_include: vec!["an:mensch".into()],
        assigned_to_me: true,
        kind: Some(IssueKind::Issue),
        ..IssueFilterConfig::default()
    }
}

async fn get(server: &MockServer, p: &str, query: &[(&str, &str)], body: Value) {
    let mut mock = Mock::given(method("GET")).and(path(p));
    for (k, v) in query {
        mock = mock.and(query_param(*k, *v));
    }
    mock.respond_with(ResponseTemplate::new(200).set_body_json(body))
        .mount(server)
        .await;
}

async fn status(server: &MockServer, p: &str, code: u16) {
    Mock::given(path(p))
        .respond_with(ResponseTemplate::new(code))
        .mount(server)
        .await;
}

/// Issue 1: bot asked, nobody answered. Issue 2: I answered last, so it is hidden.
fn assert_snapshot(entries: &[QuestionEntry], url_one: &str) {
    assert_eq!(entries.len(), 1, "{entries:?}");
    let e = &entries[0];
    assert_eq!((e.repo.as_str(), e.number), ("acme/app", 1));
    assert_eq!(e.title, "Release?");
    assert_eq!(e.url, url_one);
    assert_eq!(e.last_commenter, "bot");
    // The last comment (11:00), not the issue update (10:00), starts the wait.
    assert_eq!(e.waiting_since.unix_timestamp(), 1_794_222_000);
    assert_eq!(e.blocks.len(), 1);
    assert_eq!(e.blocks[0].id, "release-1");
    assert_eq!(e.blocks[0].kind.as_str(), "approval");
    assert_eq!(e.kind, IssueKind::Issue);
    assert_eq!(e.comments.len(), 1);
    assert_eq!(e.comments[0].author, "bot");
}

async fn snapshot(adapter: &dyn ForgeAdapter, base: &str, r: &Repo) -> Vec<QuestionEntry> {
    question_snapshot(adapter, base, "a1", &filter(), std::slice::from_ref(r))
        .await
        .unwrap()
}

#[tokio::test]
async fn gitea_uses_filter_hides_my_last_comment_and_parses_cards() {
    let s = MockServer::start().await;
    get(&s, "/api/v1/user", &[], json!({"login": "silvio"})).await;
    let item = |n: u64, title: &str| {
        json!({"number": n, "title": title, "body": "", "state": "open",
            "labels": [{"name": "an:mensch"}], "assignees": [{"login": "silvio"}],
            "user": {"login": "bot"}, "comments": 1, "updated_at": "2026-11-09T10:00:00Z",
            "html_url": format!("http://internal/acme/app/issues/{n}")})
    };
    get(
        &s,
        "/api/v1/repos/acme/app/issues",
        // "Assigned to me" is checked locally: a card can ask me without an assignment.
        &[("labels", "an:mensch")],
        json!([item(1, "Release?"), item(2, "Other")]),
    )
    .await;
    let note = |who: &str, body: &str| {
        json!([{"id": 5, "user": {"login": who}, "body": body,
            "created_at": "2026-11-09T11:00:00Z", "html_url": "http://internal/c"}])
    };
    get(
        &s,
        "/api/v1/repos/acme/app/issues/1/comments",
        &[],
        note("bot", CARD),
    )
    .await;
    get(
        &s,
        "/api/v1/repos/acme/app/issues/2/comments",
        &[],
        note("silvio", "done"),
    )
    .await;
    let a = GiteaAdapter::new(&s.uri(), "t").unwrap();
    let entries = snapshot(&a, &s.uri(), &repo(1)).await;
    assert_snapshot(&entries, &format!("{}/acme/app/issues/1", s.uri()));
}

#[tokio::test]
async fn github_uses_filter_hides_my_last_comment_and_parses_cards() {
    let s = MockServer::start().await;
    get(&s, "/api/v3/user", &[], json!({"login": "silvio"})).await;
    let item = |n: u64, title: &str| {
        json!({"number": n, "title": title, "body": "", "state": "open",
            "labels": [{"name": "an:mensch"}], "assignees": [{"login": "silvio"}],
            "user": {"login": "bot"}, "comments": 1, "updated_at": "2026-11-09T10:00:00Z",
            "html_url": format!("http://ghe/acme/app/issues/{n}")})
    };
    get(
        &s,
        "/api/v3/repos/acme/app/issues",
        &[("labels", "an:mensch")],
        json!([item(1, "Release?"), item(2, "Other")]),
    )
    .await;
    let note = |who: &str, body: &str| {
        json!([{"id": 5, "user": {"login": who}, "body": body,
            "created_at": "2026-11-09T11:00:00Z", "html_url": "http://ghe/c"}])
    };
    get(
        &s,
        "/api/v3/repos/acme/app/issues/1/comments",
        &[],
        note("bot", CARD),
    )
    .await;
    get(
        &s,
        "/api/v3/repos/acme/app/issues/2/comments",
        &[],
        note("silvio", "done"),
    )
    .await;
    let a = GithubAdapter::new(&s.uri(), "t").unwrap();
    let entries = snapshot(&a, &s.uri(), &repo(7)).await;
    assert_snapshot(&entries, &format!("{}/acme/app/issues/1", s.uri()));
}

#[tokio::test]
async fn gitlab_uses_filter_hides_my_last_comment_and_parses_cards() {
    let s = MockServer::start().await;
    get(&s, "/api/v4/user", &[], json!({"username": "silvio"})).await;
    let item = |iid: u64, title: &str| {
        json!({"iid": iid, "title": title, "description": "", "state": "opened",
            "labels": ["an:mensch"], "assignees": [{"username": "silvio"}],
            "author": {"username": "bot"}, "user_notes_count": 1,
            "updated_at": "2026-11-09T10:00:00.000Z",
            "web_url": format!("http://internal/acme/app/-/issues/{iid}")})
    };
    get(
        &s,
        "/api/v4/projects/7/issues",
        &[("labels", "an:mensch")],
        json!([item(1, "Release?"), item(2, "Other")]),
    )
    .await;
    let note = |who: &str, body: &str| {
        json!([{"id": 5, "author": {"username": who}, "body": body, "system": false,
            "created_at": "2026-11-09T11:00:00Z"}])
    };
    get(
        &s,
        "/api/v4/projects/7/issues/1/notes",
        &[],
        note("bot", CARD),
    )
    .await;
    get(
        &s,
        "/api/v4/projects/7/issues/2/notes",
        &[],
        note("silvio", "done"),
    )
    .await;
    let a = GitLabAdapter::new(&s.uri(), "t").unwrap();
    let entries = snapshot(&a, &s.uri(), &repo(7)).await;
    assert_snapshot(&entries, &format!("{}/acme/app/-/issues/1", s.uri()));
}

#[tokio::test]
async fn invalid_token_is_reported() {
    let s = MockServer::start().await;
    status(&s, "/api/v1/user", 401).await;
    let a = GiteaAdapter::new(&s.uri(), "t").unwrap();
    let err = question_snapshot(&a, &s.uri(), "a1", &filter(), &[repo(1)])
        .await
        .unwrap_err();
    assert_eq!(err, SnapshotError::InvalidToken);
}

#[tokio::test]
async fn missing_scope_is_named() {
    let s = MockServer::start().await;
    get(&s, "/api/v4/user", &[], json!({"username": "silvio"})).await;
    status(&s, "/api/v4/projects/7/issues", 403).await;
    Mock::given(path("/api/v4/personal_access_tokens/self"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"scopes": ["read_user"]})))
        .mount(&s)
        .await;
    let a = GitLabAdapter::new(&s.uri(), "t").unwrap();
    let err = question_snapshot(&a, &s.uri(), "a1", &filter(), &[repo(7)])
        .await
        .unwrap_err();
    assert!(
        matches!(err, SnapshotError::MissingScope(ref s) if !s.is_empty()),
        "{err:?}"
    );
}

#[tokio::test]
async fn unreachable_host_is_reported() {
    // Bind and release a port: nothing listens there afterwards.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let uri = format!("http://{}", listener.local_addr().unwrap());
    drop(listener);
    let a = GiteaAdapter::new(&uri, "t").unwrap();
    let err = question_snapshot(&a, &uri, "a1", &filter(), &[repo(1)])
        .await
        .unwrap_err();
    assert_eq!(err, SnapshotError::Unreachable);
}

#[tokio::test]
async fn tls_failure_is_reported() {
    // A server that answers the ClientHello with a fatal handshake_failure alert.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let https = format!("https://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let _ = tokio::io::AsyncWriteExt::write_all(
                &mut socket,
                &[0x15, 0x03, 0x03, 0x00, 0x02, 0x02, 0x28],
            )
            .await;
        }
    });
    let a = GiteaAdapter::new(&https, "t").unwrap();
    let err = question_snapshot(&a, &https, "a1", &filter(), &[repo(1)])
        .await
        .unwrap_err();
    assert_eq!(err, SnapshotError::Tls);
}
