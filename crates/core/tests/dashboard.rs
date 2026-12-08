//! Dashboard counts against recorded-style Gitea responses.

use gitoodo_core::forge::gitea::GiteaAdapter;
use gitoodo_core::model::Repo;
use gitoodo_core::stale::StaleConfig;
use gitoodo_core::status::{Status, StatusMapping, StatusSource};
use gitoodo_core::store::views::{DashboardConfig, RepoScope, WatchedRepo};
use gitoodo_core::sync::dashboard::{StatusSetup, dashboard_counts};
use serde_json::json;
use std::sync::LazyLock;
use time::OffsetDateTime;
use wiremock::matchers::{path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn repo(name: &str) -> Repo {
    Repo {
        full_name: format!("acme/{name}"),
        owner: "acme".into(),
        size_kb: None,
        forge_id: 1,
        html_url: format!("http://internal/acme/{name}"),
    }
}

static STALE: LazyLock<StaleConfig> = LazyLock::new(StaleConfig::default);

fn setup(mapping: &StatusMapping) -> StatusSetup<'_> {
    StatusSetup {
        mapping,
        questions: &[],
        stale: &STALE,
        now: OffsetDateTime::now_utc(),
    }
}

fn config(scope: RepoScope) -> DashboardConfig {
    DashboardConfig {
        accounts: Vec::new(),
        repos: scope,
        labels: vec!["status:bereit".into(), "an:mensch".into()],
    }
}

async fn mount_total(server: &MockServer, repo: &str, label: &str, total: &str) {
    Mock::given(path(format!("/api/v1/repos/acme/{repo}/issues")))
        .and(query_param("labels", label))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("X-Total-Count", total)
                .set_body_json(json!([])),
        )
        .mount(server)
        .await;
}

#[tokio::test]
async fn counts_each_label_per_repo_in_config_order() {
    let server = MockServer::start().await;
    mount_total(&server, "app", "status:bereit", "3").await;
    mount_total(&server, "app", "an:mensch", "1").await;
    mount_total(&server, "lib", "status:bereit", "0").await;
    // No total header: the adapter falls back to counting the page.
    Mock::given(path("/api/v1/repos/acme/lib/issues"))
        .and(query_param("labels", "an:mensch"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {"number": 1, "title": "a", "state": "open", "updated_at": "2026-11-09T10:00:00Z",
             "html_url": "http://h/1"},
            {"number": 2, "title": "b", "state": "open", "updated_at": "2026-11-09T10:00:00Z",
             "html_url": "http://h/2"}
        ])))
        .mount(&server)
        .await;
    let adapter = GiteaAdapter::new(&server.uri(), "t").unwrap();
    let rows = dashboard_counts(
        &adapter,
        "a1",
        &config(RepoScope::All),
        &[repo("app"), repo("lib")],
        setup(&StatusMapping::default()),
    )
    .await
    .unwrap();
    let flat: Vec<(String, Vec<(String, u32)>)> = rows
        .into_iter()
        .map(|r| {
            (
                r.full_name,
                r.counts.into_iter().map(|c| (c.label, c.open)).collect(),
            )
        })
        .collect();
    assert_eq!(
        flat,
        vec![
            (
                "acme/app".into(),
                vec![("status:bereit".into(), 3), ("an:mensch".into(), 1)]
            ),
            (
                "acme/lib".into(),
                vec![("status:bereit".into(), 0), ("an:mensch".into(), 2)]
            ),
        ]
    );
}

#[tokio::test]
async fn skips_repos_outside_selection_without_requests() {
    let server = MockServer::start().await;
    mount_total(&server, "app", "status:bereit", "3").await;
    mount_total(&server, "app", "an:mensch", "1").await;
    let adapter = GiteaAdapter::new(&server.uri(), "t").unwrap();
    let scope = RepoScope::Selection {
        repos: vec![WatchedRepo {
            account_id: "a1".into(),
            full_name: "acme/app".into(),
        }],
    };
    let rows = dashboard_counts(
        &adapter,
        "a1",
        &config(scope),
        &[repo("app"), repo("off")],
        setup(&StatusMapping::default()),
    )
    .await
    .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].full_name, "acme/app");
    // `off` has no mock: a request would have produced a 404 error above.
}

#[tokio::test]
async fn skips_account_not_listed_in_view() {
    let server = MockServer::start().await;
    let adapter = GiteaAdapter::new(&server.uri(), "t").unwrap();
    let mut cfg = config(RepoScope::All);
    cfg.accounts = vec!["other".into()];
    let rows = dashboard_counts(
        &adapter,
        "a1",
        &cfg,
        &[repo("app")],
        setup(&StatusMapping::default()),
    )
    .await
    .unwrap();
    assert!(rows.is_empty());
}

#[tokio::test]
async fn issues_carry_their_status() {
    let server = MockServer::start().await;
    mount_total(&server, "app", "status:bereit", "0").await;
    mount_total(&server, "app", "an:mensch", "0").await;
    let issue = |n: u64, labels: serde_json::Value, assignees: serde_json::Value| {
        json!({"number": n, "title": format!("i{n}"), "state": "open",
               "updated_at": "2026-11-09T10:00:00Z", "html_url": format!("http://h/{n}"),
               "labels": labels, "assignees": assignees, "body": format!("Body of {n}")})
    };
    Mock::given(path("/api/v1/repos/acme/app/issues"))
        .and(query_param("type", "issues"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            issue(2, json!([]), json!([{"login": "bob"}])),
            issue(1, json!([{"name": "Warten"}]), json!([])),
            issue(3, json!([]), json!([])),
        ])))
        .mount(&server)
        .await;
    let adapter = GiteaAdapter::new(&server.uri(), "t").unwrap();
    let mapping = StatusMapping([("warten".to_owned(), Status::Blocked)].into());
    let rows = dashboard_counts(
        &adapter,
        "a1",
        &config(RepoScope::All),
        &[repo("app")],
        setup(&mapping),
    )
    .await
    .unwrap();
    let got: Vec<_> = rows[0]
        .issues
        .iter()
        .map(|i| (i.number, i.status.status, i.status.source))
        .collect();
    assert_eq!(
        got,
        vec![
            (1, Status::Blocked, StatusSource::Mapping),
            (2, Status::InProgress, StatusSource::Derived),
            (3, Status::Open, StatusSource::Derived),
        ]
    ); // Labels and the body travel along for the repo page's search.
    assert_eq!(rows[0].issues[0].labels, ["Warten"]);
    assert_eq!(rows[0].issues[0].body, "Body of 1");
}

/// docs/robustness.md: a repo that answers 500 or garbage never hides the counts of the others;
/// only when every repo fails is the account's fetch an error.
#[tokio::test]
async fn a_failing_repo_never_hides_the_other_rows() {
    let server = MockServer::start().await;
    mount_total(&server, "app", "status:bereit", "3").await;
    mount_total(&server, "app", "an:mensch", "1").await;
    Mock::given(path("/api/v1/repos/acme/broken/issues"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&server)
        .await;
    Mock::given(path("/api/v1/repos/acme/garbled/issues"))
        .respond_with(ResponseTemplate::new(200).set_body_string("<html>"))
        .mount(&server)
        .await;
    let adapter = GiteaAdapter::new(&server.uri(), "t").unwrap();
    let rows = dashboard_counts(
        &adapter,
        "a1",
        &config(RepoScope::All),
        &[repo("broken"), repo("app"), repo("garbled")],
        setup(&StatusMapping::default()),
    )
    .await
    .unwrap();
    let names: Vec<_> = rows.iter().map(|r| r.full_name.as_str()).collect();
    assert_eq!(names, ["acme/app"]);
    assert!(
        dashboard_counts(
            &adapter,
            "a1",
            &config(RepoScope::All),
            &[repo("broken"), repo("garbled")],
            setup(&StatusMapping::default()),
        )
        .await
        .is_err()
    );
}
