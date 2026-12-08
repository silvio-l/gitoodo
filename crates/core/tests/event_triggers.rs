//! Event triggers (#350) against recorded Gitea responses: the delta of two polls yields the three
//! event types, untrusted authors never trigger, and an event fires only once, also after the
//! persisted state is reloaded (dispatcher restart).

#![expect(
    clippy::unwrap_used,
    reason = "test helpers outside #[test] functions are not covered by clippy.toml"
)]

use gitoodo_core::automations::events::{
    Event, EventKind, EventStore, JobEvents, Listen, evaluate, fetch,
};
use gitoodo_core::forge::gitea::GiteaAdapter;
use gitoodo_core::orchestration::trust::TrustRules;
use serde_json::{Value, json};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const REPO: &str = "acme/app";
const ALL: [EventKind; 3] = [
    EventKind::IssueOpened,
    EventKind::CommentCreated,
    EventKind::StatusChanged,
];

fn issue(n: u64, state: &str, author: &str, comments: u32) -> Value {
    json!({
        "number": n, "title": format!("issue {n}"), "body": "secret body text", "state": state,
        "labels": [], "assignees": [], "user": {"login": author}, "comments": comments,
        "updated_at": "2026-11-09T10:00:00Z",
        "html_url": format!("http://internal/acme/app/issues/{n}")
    })
}

fn comment(id: u64, author: &str) -> Value {
    json!({
        "id": id, "user": {"login": author}, "body": "text",
        "created_at": "2026-11-09T10:00:00Z",
        "html_url": format!("http://internal/acme/app/issues/2#issuecomment-{id}")
    })
}

async fn mount(server: &MockServer, route: &str, body: Value) {
    Mock::given(method("GET"))
        .and(path(route))
        .respond_with(ResponseTemplate::new(200).set_body_json(body))
        .mount(server)
        .await;
}

async fn forge(open: Vec<Value>, extra: Vec<(&str, Value)>) -> (MockServer, GiteaAdapter) {
    let server = MockServer::start().await;
    mount(
        &server,
        "/api/v1/user/repos",
        json!([{
            "full_name": REPO, "id": 7, "html_url": "http://internal/acme/app",
            "owner": {"login": "acme"}
        }]),
    )
    .await;
    mount(&server, "/api/v1/repos/acme/app/issues", Value::Array(open)).await;
    for (route, body) in extra {
        mount(&server, route, body).await;
    }
    let adapter = GiteaAdapter::new(&server.uri(), "test-token").unwrap();
    (server, adapter)
}

fn rules(trusted: &[String]) -> TrustRules<'_> {
    TrustRules {
        own_bot: "gitoodo-bot",
        trusted_authors: trusted,
    }
}

async fn poll(
    adapter: &GiteaAdapter,
    state: &JobEvents,
    trusted: &[String],
) -> (Vec<Event>, JobEvents) {
    let observed = fetch(adapter, REPO, &state.items).await.unwrap();
    let listen = Listen {
        kinds: &ALL,
        max_per_hour: 100,
    };
    let eval = evaluate(state, REPO, &listen, &observed, rules(trusted), 1_000);
    (eval.events, eval.next)
}

#[tokio::test]
async fn two_polls_yield_the_three_event_types_once_and_only_for_trusted_authors() {
    let trusted = vec!["maint".to_owned()];

    // Poll 1: baseline, nothing fires.
    let (_s1, first) = forge(
        vec![issue(1, "open", "maint", 0), issue(2, "open", "maint", 0)],
        vec![],
    )
    .await;
    let (events, state) = poll(&first, &JobEvents::default(), &trusted).await;
    assert!(events.is_empty(), "the first poll is a silent baseline");

    // Poll 2: #1 closed, #2 got a trusted and an untrusted comment, #3 opened by a trusted author,
    // #4 opened by a stranger.
    let (_s2, second) = forge(
        vec![
            issue(2, "open", "maint", 2),
            issue(3, "open", "maint", 0),
            issue(4, "open", "stranger", 0),
        ],
        vec![
            (
                "/api/v1/repos/acme/app/issues/1",
                issue(1, "closed", "maint", 0),
            ),
            (
                "/api/v1/repos/acme/app/issues/2/comments",
                json!([comment(10, "maint"), comment(11, "stranger")]),
            ),
        ],
    )
    .await;
    let (events, state) = poll(&second, &state, &trusted).await;
    let mut got: Vec<(EventKind, u64, String)> = events
        .iter()
        .map(|e| (e.kind, e.number, e.author.clone()))
        .collect();
    got.sort();
    assert_eq!(
        got,
        vec![
            (EventKind::IssueOpened, 3, "maint".to_owned()),
            (EventKind::CommentCreated, 2, "maint".to_owned()),
            (EventKind::StatusChanged, 1, "maint".to_owned()),
        ]
    );
    assert!(
        events.iter().all(|e| e.author != "stranger"),
        "untrusted authors never trigger"
    );

    // Same forge state again, also after a persisted restart: nothing fires twice.
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("automation-events.json");
    let mut store = EventStore::default();
    store.jobs.insert("job".to_owned(), state);
    store.save(&file).unwrap();
    let reloaded = EventStore::load(&file).jobs.remove("job").unwrap();
    let (events, _) = poll(&second, &reloaded, &trusted).await;
    assert!(events.is_empty(), "a handled event does not fire again");
}
