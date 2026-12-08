//! Timing of the app's poll against a simulated Forgejo (docs/startup.md, "Start cost", #1695):
//! 36 repositories with 120 open issues each (three pages), two of them waiting for me, every
//! reply delayed like a forge on the local network. Prints the time and the requests of a cold
//! poll and of warm polls in which nothing changed. Not part of the regular run:
//!
//! `cargo test -p gitoodo-core --test sync_poll_timing -- --ignored --nocapture`

#![expect(clippy::unwrap_used, reason = "test; a panic is the failure")]

use std::time::{Duration, Instant};

use gitoodo_core::forge::gitea::GiteaAdapter;
use gitoodo_core::stale::StaleConfig;
use gitoodo_core::status::StatusMapping;
use gitoodo_core::store::views::{IssueFilterConfig, ViewConfig, ViewType};
use gitoodo_core::sync::fetch::{FetchOptions, fetch_account};
use serde_json::{Value, json};
use wiremock::matchers::{method, path, path_regex};
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

const REPOS: usize = 36;
const OPEN: u64 = 120;
const PAGE: u64 = 50;
const DELAY: Duration = Duration::from_millis(40);

fn query(request: &Request, key: &str) -> Option<String> {
    request
        .url
        .query_pairs()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.into_owned())
}

fn issue(repo: &str, n: u64) -> Value {
    let labels = if n <= 2 {
        json!([{"name": "an:mensch"}])
    } else {
        json!([])
    };
    json!({
        "number": n, "title": format!("#{n}"), "body": "", "state": "open", "labels": labels,
        "assignees": [{"login": "me"}], "user": {"login": "bot"}, "comments": 0,
        "updated_at": "2026-11-25T08:00:00Z",
        "html_url": format!("http://forge/acme/{repo}/issues/{n}")
    })
}

/// The issues endpoint of one repository: label counts, filtered and whole listings, changes.
struct Issues;

impl Respond for Issues {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        let repo = request
            .url
            .path()
            .split('/')
            .nth(5)
            .unwrap_or_default()
            .to_owned();
        let reply = |items: Vec<Value>| {
            ResponseTemplate::new(200)
                .set_delay(DELAY)
                .insert_header("date", "Wed, 25 Nov 2026 12:00:00 GMT")
                .set_body_json(items)
        };
        if query(request, "since").is_some() {
            return reply(Vec::new());
        }
        let labelled = query(request, "labels");
        if query(request, "limit").as_deref() == Some("1") {
            return reply(vec![issue(&repo, 1)]).insert_header("x-total-count", "2");
        }
        let all: Vec<Value> = (1..=OPEN)
            .rev()
            .map(|n| issue(&repo, n))
            .filter(|i| labelled.is_none() || i["labels"].as_array().is_some_and(|l| !l.is_empty()))
            .collect();
        let page: u64 = query(request, "page")
            .and_then(|p| p.parse().ok())
            .unwrap_or(1);
        let start = usize::try_from((page - 1) * PAGE).unwrap();
        reply(all.into_iter().skip(start).take(PAGE as usize).collect())
    }
}

async fn forge() -> MockServer {
    let server = MockServer::start().await;
    let ok = |body: Value| {
        ResponseTemplate::new(200)
            .set_delay(DELAY)
            .set_body_json(body)
    };
    Mock::given(method("GET"))
        .and(path("/api/v1/user"))
        .respond_with(ok(json!({"login": "me"})))
        .mount(&server)
        .await;
    let repos: Vec<Value> = (0..REPOS)
        .map(|i| {
            json!({"id": i, "full_name": format!("acme/r{i}"), "owner": {"login": "acme"},
                "html_url": format!("http://forge/acme/r{i}")})
        })
        .collect();
    Mock::given(method("GET"))
        .and(path("/api/v1/user/repos"))
        .respond_with(ok(json!(repos)))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path_regex(r"^/api/v1/repos/acme/[^/]+/issues$"))
        .respond_with(Issues)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path_regex(
            r"^/api/v1/repos/acme/[^/]+/issues/\d+/comments$",
        ))
        .respond_with(ok(json!([])))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path_regex(
            r"^/api/v1/(repos/acme/[^/]+/(pulls|labels)|orgs/acme/labels)$",
        ))
        .respond_with(ok(json!([])))
        .mount(&server)
        .await;
    server
}

fn views() -> Vec<ViewConfig> {
    vec![ViewConfig {
        id: "mine".into(),
        name: "mine".into(),
        config: ViewType::WaitingForMe(IssueFilterConfig {
            labels_include: vec!["an:mensch".into()],
            assigned_to_me: true,
            counts_in_tray: true,
            ..IssueFilterConfig::default()
        }),
    }]
}

/// One poll: its time and the requests it sent.
async fn poll(
    server: &MockServer,
    adapter: &GiteaAdapter,
    with_dashboard: bool,
) -> (Duration, usize) {
    let before = server.received_requests().await.unwrap().len();
    let started = Instant::now();
    let fetched = fetch_account(
        adapter,
        &server.uri(),
        "a1",
        &views(),
        FetchOptions {
            disabled: &[],
            status_mapping: &StatusMapping::default(),
            stale: &StaleConfig::default(),
            with_dashboard,
            orchestrator: &[],
            care: None,
            orphans: None,
            asking: None,
            progress: None,
        },
    )
    .await
    .unwrap();
    let took = started.elapsed();
    assert_eq!(fetched.entries.len(), REPOS * 2);
    let sent = server.received_requests().await.unwrap().len() - before;
    (took, sent)
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "measurement, run by hand"]
async fn measure_cold_and_warm_polls() {
    for with_dashboard in [false, true] {
        let server = forge().await;
        let token = format!("timing-{with_dashboard}");
        let adapter = GiteaAdapter::new(&server.uri(), &token).unwrap();
        let (cold, cold_sent) = poll(&server, &adapter, with_dashboard).await;
        let mut warm = Vec::new();
        for _ in 0..3 {
            warm.push(poll(&server, &adapter, with_dashboard).await);
        }
        let warm_ms: Vec<u128> = warm.iter().map(|(t, _)| t.as_millis()).collect();
        println!(
            "dashboard={with_dashboard}: cold {} ms / {cold_sent} requests; warm {warm_ms:?} ms / {} requests",
            cold.as_millis(),
            warm[0].1
        );
    }
}
