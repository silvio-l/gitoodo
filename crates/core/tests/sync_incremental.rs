//! The app's sync reads open issues and pulls incrementally (#1695): the first poll lists them
//! whole, later polls only what changed since the forge's time of the last read (`since` on
//! Forgejo and GitHub, `updated_after` on GitLab) in every state, merged into the kept listing so
//! closed and merged items drop out; an unchanged request is asked with `If-None-Match` and a
//! `304` reuses the kept reply.

#![expect(clippy::unwrap_used, reason = "test; a panic is the failure")]

use gitoodo_core::forge::ForgeAdapter;
use gitoodo_core::forge::gitea::GiteaAdapter;
use gitoodo_core::forge::github::GithubAdapter;
use gitoodo_core::forge::gitlab::GitLabAdapter;
use gitoodo_core::forge::read_cache::scoped;
use gitoodo_core::model::{Issue, IssueKind, Repo};
use gitoodo_core::stale::StaleConfig;
use gitoodo_core::status::StatusMapping;
use gitoodo_core::store::views::{IssueFilterConfig, ViewConfig, ViewType};
use gitoodo_core::sync::fetch::{FetchOptions, fetch_account};
use serde_json::{Value, json};
use wiremock::matchers::{header, method, path, query_param, query_param_is_missing};
use wiremock::{Mock, MockServer, ResponseTemplate};

/// The forge's time of its replies: the next read starts from it, whatever the local clock says.
const FORGE_DATE: &str = "Wed, 25 Nov 2026 12:00:00 GMT";
const LATER_DATE: &str = "Wed, 25 Nov 2026 12:05:00 GMT";
/// [`FORGE_DATE`] less the overlap of one minute.
const SINCE: &str = "2026-11-25T11:59:00Z";
const LATER_SINCE: &str = "2026-11-25T12:04:00Z";

fn repo(html_url: &str) -> Repo {
    Repo {
        full_name: "acme/app".into(),
        owner: "acme".into(),
        size_kb: None,
        forge_id: 7,
        html_url: html_url.into(),
    }
}

fn numbers(items: &[Issue]) -> Vec<(u64, IssueKind)> {
    let mut all: Vec<_> = items.iter().map(|i| (i.number, i.kind)).collect();
    all.sort_by_key(|(n, k)| (*n, *k == IssueKind::Pull));
    all
}

fn reply(body: Value, date: &str) -> ResponseTemplate {
    ResponseTemplate::new(200)
        .insert_header("date", date)
        .set_body_json(body)
}

/// A Forgejo/Gitea or GitHub issue (GitHub marks pulls with `pull_request`).
fn item(n: u64, state: &str, labels: &[&str], updated: &str) -> Value {
    json!({
        "number": n, "title": format!("#{n}"), "body": "", "state": state,
        "labels": labels.iter().map(|l| json!({"name": l})).collect::<Vec<_>>(),
        "assignees": [{"login": "silvio"}], "user": {"login": "bot"}, "comments": 0,
        "updated_at": updated, "html_url": format!("http://internal/acme/app/issues/{n}")
    })
}

fn gitlab_item(iid: u64, kind: &str, state: &str, updated: &str) -> Value {
    json!({
        "iid": iid, "title": format!("{kind} {iid}"), "description": "", "state": state,
        "labels": [], "assignees": [], "author": {"username": "bot"}, "user_notes_count": 0,
        "updated_at": updated, "web_url": format!("http://internal/acme/app/-/{kind}/{iid}")
    })
}

async fn requests_to(server: &MockServer, route: &str) -> Vec<wiremock::Request> {
    server
        .received_requests()
        .await
        .unwrap()
        .into_iter()
        .filter(|r| r.url.path() == route)
        .collect()
}

fn query_of(request: &wiremock::Request, key: &str) -> Option<String> {
    request
        .url
        .query_pairs()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.into_owned())
}

#[tokio::test]
async fn forgejo_reads_changes_since_its_own_time_and_drops_closed_issues() {
    let server = MockServer::start().await;
    let route = "/api/v1/repos/acme/app/issues";
    Mock::given(method("GET"))
        .and(path(route))
        .and(query_param("state", "open"))
        .respond_with(reply(
            json!([
                item(3, "open", &[], "2026-11-25T10:00:00Z"),
                item(2, "open", &[], "2026-11-25T09:00:00Z"),
                item(1, "open", &[], "2026-11-25T08:00:00Z"),
            ]),
            FORGE_DATE,
        ))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(route))
        .and(query_param("state", "all"))
        .and(query_param("since", SINCE))
        .respond_with(reply(
            json!([
                item(4, "open", &["new"], "2026-11-25T12:01:00Z"),
                item(2, "closed", &[], "2026-11-25T12:02:00Z"),
                item(1, "open", &["edited"], "2026-11-25T12:03:00Z"),
            ]),
            LATER_DATE,
        ))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(route))
        .and(query_param("state", "all"))
        .and(query_param("since", LATER_SINCE))
        .respond_with(reply(json!([]), "Wed, 25 Nov 2026 12:10:00 GMT"))
        .mount(&server)
        .await;
    let forge = GiteaAdapter::new(&server.uri(), "forgejo-incremental").unwrap();
    let r = repo("http://internal/forgejo/acme/app");
    let first = scoped(forge.open_items(&r)).await.unwrap();
    assert_eq!(numbers(&first).len(), 3);
    let second = scoped(forge.open_items(&r)).await.unwrap();
    assert_eq!(
        numbers(&second),
        [
            (1, IssueKind::Issue),
            (3, IssueKind::Issue),
            (4, IssueKind::Issue)
        ],
        "#2 was closed, #4 is new"
    );
    let one = second.iter().find(|i| i.number == 1).unwrap();
    assert_eq!(
        one.labels,
        ["edited"],
        "a changed issue replaces the kept one"
    );
    // Nothing changed since: the kept listing stays, and the next read starts at the same time.
    let third = scoped(forge.open_items(&r)).await.unwrap();
    assert_eq!(numbers(&third), numbers(&second));
    let fourth = scoped(forge.open_items(&r)).await.unwrap();
    assert_eq!(numbers(&fourth), numbers(&second));
    let sent = requests_to(&server, route).await;
    let since: Vec<Option<String>> = sent.iter().map(|r| query_of(r, "since")).collect();
    assert_eq!(
        since,
        [
            None,
            Some(SINCE.to_owned()),
            Some(LATER_SINCE.to_owned()),
            Some(LATER_SINCE.to_owned())
        ]
    );
    // Issues and pulls in one listing: no `type`, no label filter on the forge.
    assert!(sent.iter().all(|r| query_of(r, "type").is_none()));
    assert!(sent.iter().all(|r| query_of(r, "labels").is_none()));
}

#[tokio::test]
async fn outside_a_poll_every_read_lists_the_open_items_whole() {
    let server = MockServer::start().await;
    let route = "/api/v1/repos/acme/app/issues";
    Mock::given(method("GET"))
        .and(path(route))
        .and(query_param("state", "open"))
        .respond_with(reply(
            json!([item(1, "open", &[], "2026-11-25T08:00:00Z")]),
            FORGE_DATE,
        ))
        .mount(&server)
        .await;
    let forge = GiteaAdapter::new(&server.uri(), "forgejo-unscoped").unwrap();
    let r = repo("http://internal/unscoped/acme/app");
    forge.open_items(&r).await.unwrap();
    forge.open_items(&r).await.unwrap();
    let sent = requests_to(&server, route).await;
    assert_eq!(sent.len(), 2);
    assert!(sent.iter().all(|r| query_of(r, "since").is_none()));
}

#[tokio::test]
async fn github_asks_an_unchanged_since_listing_with_its_etag_and_takes_the_304() {
    let server = MockServer::start().await;
    let route = "/api/v3/repos/acme/app/issues";
    let mut pull = item(5, "open", &[], "2026-11-25T09:00:00Z");
    pull["pull_request"] = json!({"url": "x"});
    Mock::given(method("GET"))
        .and(path(route))
        .and(query_param("state", "open"))
        .respond_with(
            reply(
                json!([pull, item(1, "open", &[], "2026-11-25T08:00:00Z")]),
                FORGE_DATE,
            )
            .insert_header("etag", "\"full\""),
        )
        .mount(&server)
        .await;
    // The changed listing: #5 was merged (closed on the issues endpoint).
    let mut merged = item(5, "closed", &[], "2026-11-25T12:01:00Z");
    merged["pull_request"] = json!({"url": "x"});
    Mock::given(method("GET"))
        .and(path(route))
        .and(query_param("state", "all"))
        .and(query_param("since", SINCE))
        .respond_with(reply(json!([merged]), LATER_DATE).insert_header("etag", "\"since-1\""))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(route))
        .and(query_param("since", LATER_SINCE))
        .and(header("if-none-match", "\"since-2\""))
        .respond_with(ResponseTemplate::new(304))
        .with_priority(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(route))
        .and(query_param("state", "all"))
        .and(query_param("since", LATER_SINCE))
        .respond_with(reply(json!([]), LATER_DATE).insert_header("etag", "\"since-2\""))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    let forge = GithubAdapter::new(&server.uri(), "github-incremental").unwrap();
    let r = repo("https://ghe/acme/app");
    let mut detail = item(5, "open", &[], "2026-11-25T09:00:00Z");
    detail["head"] = json!({"sha": "abc"});
    detail["mergeable"] = json!(true);
    Mock::given(path("/api/v3/repos/acme/app/pulls/5"))
        .respond_with(reply(detail, FORGE_DATE))
        .expect(1)
        .mount(&server)
        .await;
    let first = scoped(async {
        let items = forge.open_items(&r).await.unwrap();
        let pulls = forge.open_pulls(&r).await.unwrap();
        assert_eq!(pulls[0].number, 5);
        items
    })
    .await;
    assert_eq!(
        numbers(&first),
        [(1, IssueKind::Issue), (5, IssueKind::Pull)]
    );
    let second = scoped(forge.open_items(&r)).await.unwrap();
    assert_eq!(
        numbers(&second),
        [(1, IssueKind::Issue)],
        "the merged pull drops out"
    );
    for _ in 0..3 {
        let again = scoped(forge.open_items(&r)).await.unwrap();
        assert_eq!(numbers(&again), [(1, IssueKind::Issue)]);
    }
    let sent = requests_to(&server, route).await;
    assert_eq!(sent.len(), 5, "one request per poll");
    // Poll 3 read the empty change list; polls 4 and 5 asked it conditionally and got 304.
    assert_eq!(query_of(&sent[2], "since").as_deref(), Some(LATER_SINCE));
    for later in &sent[3..] {
        assert_eq!(query_of(later, "since").as_deref(), Some(LATER_SINCE));
        assert_eq!(
            later
                .headers
                .get("if-none-match")
                .unwrap()
                .to_str()
                .unwrap(),
            "\"since-2\""
        );
    }
}

#[tokio::test]
async fn gitlab_reads_issues_and_merge_requests_updated_after_and_drops_merged_ones() {
    let server = MockServer::start().await;
    let issues = "/api/v4/projects/7/issues";
    let mrs = "/api/v4/projects/7/merge_requests";
    for (route, kind) in [(issues, "issues"), (mrs, "merge_requests")] {
        Mock::given(method("GET"))
            .and(path(route))
            .and(query_param("state", "opened"))
            .respond_with(
                reply(
                    json!([gitlab_item(1, kind, "opened", "2026-11-25T08:00:00.000Z")]),
                    FORGE_DATE,
                )
                .insert_header("etag", format!("W/\"{kind}-full\"")),
            )
            .mount(&server)
            .await;
    }
    Mock::given(method("GET"))
        .and(path(issues))
        .and(query_param("updated_after", SINCE))
        .and(query_param_is_missing("state"))
        .respond_with(
            reply(
                json!([gitlab_item(
                    2,
                    "issues",
                    "opened",
                    "2026-11-25T12:01:00.000Z"
                )]),
                LATER_DATE,
            )
            .insert_header("etag", "W/\"issues-1\""),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(mrs))
        .and(query_param("updated_after", SINCE))
        .and(query_param_is_missing("state"))
        .respond_with(
            reply(
                json!([gitlab_item(
                    1,
                    "merge_requests",
                    "merged",
                    "2026-11-25T12:02:00.000Z"
                )]),
                LATER_DATE,
            )
            .insert_header("etag", "W/\"mrs-1\""),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(issues))
        .and(query_param("updated_after", LATER_SINCE))
        .respond_with(reply(json!([]), LATER_DATE))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(mrs))
        .and(query_param("updated_after", LATER_SINCE))
        .respond_with(reply(json!([]), LATER_DATE))
        .mount(&server)
        .await;
    let forge = GitLabAdapter::new(&server.uri(), "gitlab-incremental").unwrap();
    let r = repo("http://internal/gitlab/acme/app");
    let first = scoped(forge.open_items(&r)).await.unwrap();
    assert_eq!(
        numbers(&first),
        [(1, IssueKind::Issue), (1, IssueKind::Pull)],
        "issue 1 and merge request 1 are two items"
    );
    let second = scoped(forge.open_items(&r)).await.unwrap();
    assert_eq!(
        numbers(&second),
        [(1, IssueKind::Issue), (2, IssueKind::Issue)],
        "the merged request drops out, the new issue comes in"
    );
    let third = scoped(forge.open_items(&r)).await.unwrap();
    assert_eq!(numbers(&third), numbers(&second));
    let sent_mrs = requests_to(&server, mrs).await;
    assert_eq!(
        sent_mrs
            .iter()
            .map(|r| query_of(r, "updated_after"))
            .collect::<Vec<_>>(),
        [None, Some(SINCE.to_owned()), Some(LATER_SINCE.to_owned())]
    );
}

#[tokio::test]
async fn gitlab_takes_a_304_for_an_unchanged_updated_after_listing() {
    let server = MockServer::start().await;
    let issues = "/api/v4/projects/7/issues";
    let mrs = "/api/v4/projects/7/merge_requests";
    for (route, kind) in [(issues, "issues"), (mrs, "merge_requests")] {
        Mock::given(method("GET"))
            .and(path(route))
            .and(query_param("state", "opened"))
            .respond_with(reply(
                json!([gitlab_item(1, kind, "opened", "2026-11-25T08:00:00.000Z")]),
                FORGE_DATE,
            ))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path(route))
            .and(query_param("updated_after", SINCE))
            .and(header("if-none-match", format!("W/\"{kind}-0\"")))
            .respond_with(ResponseTemplate::new(304))
            .with_priority(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path(route))
            .and(query_param("updated_after", SINCE))
            .respond_with(
                reply(json!([]), LATER_DATE).insert_header("etag", format!("W/\"{kind}-0\"")),
            )
            .mount(&server)
            .await;
    }
    let forge = GitLabAdapter::new(&server.uri(), "gitlab-etag").unwrap();
    let r = repo("http://internal/gitlab-etag/acme/app");
    for _ in 0..3 {
        let open = scoped(forge.open_items(&r)).await.unwrap();
        assert_eq!(open.len(), 2);
    }
    let conditional = server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|r| r.headers.get("if-none-match").is_some())
        .count();
    assert_eq!(
        conditional, 2,
        "the third poll asks both listings with their ETag"
    );
}

fn waiting_view() -> ViewConfig {
    ViewConfig {
        id: "mine".into(),
        name: "mine".into(),
        config: ViewType::WaitingForMe(IssueFilterConfig {
            labels_include: vec!["an:mensch".into()],
            assigned_to_me: true,
            counts_in_tray: true,
            ..IssueFilterConfig::default()
        }),
    }
}

async fn poll(forge: &dyn ForgeAdapter, base: &str) -> Vec<u64> {
    let fetched = fetch_account(
        forge,
        base,
        "a1",
        &[waiting_view()],
        FetchOptions {
            disabled: &[],
            status_mapping: &StatusMapping::default(),
            stale: &StaleConfig::default(),
            with_dashboard: false,
            orchestrator: &[],
            care: None,
            orphans: None,
            asking: None,
            progress: None,
        },
    )
    .await
    .unwrap();
    let mut numbers: Vec<u64> = fetched.entries.iter().map(|e| e.number).collect();
    numbers.sort_unstable();
    numbers
}

#[tokio::test]
async fn the_apps_poll_reads_changes_only_and_a_closed_question_leaves_the_list() {
    let server = MockServer::start().await;
    let get = |route: &'static str, body: Value| {
        Mock::given(method("GET"))
            .and(path(route))
            .respond_with(reply(body, FORGE_DATE))
    };
    get("/api/v1/user", json!({"login": "silvio"}))
        .mount(&server)
        .await;
    get(
        "/api/v1/user/repos",
        json!([{"id": 7, "full_name": "acme/app", "owner": {"login": "acme"},
            "html_url": "http://internal/poll/acme/app"}]),
    )
    .mount(&server)
    .await;
    for n in 1..=3 {
        Mock::given(method("GET"))
            .and(path(format!("/api/v1/repos/acme/app/issues/{n}/comments")))
            .respond_with(reply(json!([]), FORGE_DATE))
            .mount(&server)
            .await;
    }
    let route = "/api/v1/repos/acme/app/issues";
    Mock::given(method("GET"))
        .and(path(route))
        .and(query_param("state", "open"))
        .respond_with(reply(
            json!([
                item(2, "open", &["an:mensch"], "2026-11-25T09:00:00Z"),
                item(1, "open", &["an:mensch"], "2026-11-25T08:00:00Z"),
            ]),
            FORGE_DATE,
        ))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(route))
        .and(query_param("state", "all"))
        .and(query_param("since", SINCE))
        .respond_with(reply(
            json!([
                item(3, "open", &["an:mensch"], "2026-11-25T12:01:00Z"),
                item(2, "closed", &["an:mensch"], "2026-11-25T12:02:00Z"),
                // The label went: the question no longer waits, though the issue is open.
                item(1, "open", &[], "2026-11-25T12:03:00Z"),
            ]),
            LATER_DATE,
        ))
        .mount(&server)
        .await;
    let forge = GiteaAdapter::new(&server.uri(), "forgejo-poll").unwrap();
    assert_eq!(poll(&forge, &server.uri()).await, [1, 2]);
    assert_eq!(poll(&forge, &server.uri()).await, [3]);
    let listings = requests_to(&server, route).await;
    assert_eq!(listings.len(), 2, "one listing per poll");
    assert_eq!(query_of(&listings[1], "since").as_deref(), Some(SINCE));
}
