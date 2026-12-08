//! Activity log of forge writes (#568): every write through the audited adapter is recorded
//! with repo, item, action and reason; no token reaches the file (the size bound is covered in forge_log).

use std::time::Duration;

use gitoodo_core::forge::audit::AuditedAdapter;
use gitoodo_core::forge::gitea::GiteaAdapter;
use gitoodo_core::forge::{ForgeAdapter, RetryPolicy};
use gitoodo_core::forge_log;
use gitoodo_core::model::{IssueKind, Repo};
use serde_json::json;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const TOKEN: &str = "s3cr3t-token-value";

const FAST: RetryPolicy = RetryPolicy {
    max_retries: 0,
    base_delay: Duration::from_millis(1),
    max_delay: Duration::from_millis(5),
};

fn repo() -> Repo {
    Repo {
        full_name: "acme/app".into(),
        owner: "acme".into(),
        size_kb: None,
        forge_id: 1,
        html_url: String::new(),
    }
}

#[tokio::test]
async fn forge_writes_are_logged_without_token_and_the_file_stays_bounded() {
    let server = MockServer::start().await;
    for (m, p, status, body) in [
        (
            "GET",
            "/api/v1/repos/acme/app/labels",
            200,
            json!([{"id": 12, "name": "agent:waiting"}]),
        ),
        ("GET", "/api/v1/orgs/acme/labels", 404, json!({})),
        (
            "POST",
            "/api/v1/repos/acme/app/issues/3/labels",
            200,
            json!([]),
        ),
        (
            "DELETE",
            "/api/v1/repos/acme/app/issues/3/labels/12",
            204,
            json!(null),
        ),
    ] {
        Mock::given(method(m))
            .and(path(p))
            .respond_with(ResponseTemplate::new(status).set_body_json(body))
            .mount(&server)
            .await;
    }
    let dir = tempfile::tempdir().unwrap();
    let inner = GiteaAdapter::new(&server.uri(), TOKEN)
        .unwrap()
        .with_retry(FAST);
    let adapter = AuditedAdapter::new(Box::new(inner), dir.path().to_path_buf(), "classifier");

    let labels = ["agent:waiting".to_owned()];
    adapter
        .add_labels(&repo(), 3, IssueKind::Issue, &labels)
        .await
        .unwrap();
    adapter
        .remove_label(&repo(), 3, IssueKind::Issue, "agent:waiting")
        .await
        .unwrap();

    let records = forge_log::read_recent(dir.path(), 10);
    assert_eq!(records.len(), 2);
    // Newest first.
    assert_eq!(records[0].action, "label_remove");
    assert_eq!(records[1].action, "label_add");
    for r in &records {
        assert_eq!(r.repo, "acme/app");
        assert_eq!(r.item, Some(3));
        assert_eq!(r.reason, "classifier");
        assert!(r.ok);
    }
    let raw = std::fs::read_to_string(forge_log::path_in(dir.path())).unwrap();
    assert!(!raw.contains(TOKEN), "the log never carries a token");
}
