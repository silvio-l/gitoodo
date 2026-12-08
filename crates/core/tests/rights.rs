//! Token rights check against a mock Gitea: which required right a repo role or token lacks.

use gitoodo_core::forge::ForgeError;
use gitoodo_core::forge::gitea::GiteaAdapter;
use gitoodo_core::forge::rights::{Mode, Right, check};
use gitoodo_core::model::ForgeKind;
use serde_json::json;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const TOKEN: &str = "s3cr3t-token-value";

async fn server(role: &str, probe_status: u16) -> MockServer {
    let server = MockServer::start().await;
    let ok = |body: serde_json::Value| ResponseTemplate::new(200).set_body_json(body);
    Mock::given(method("GET"))
        .and(path("/api/v1/user"))
        .respond_with(ok(json!({"login": "bot"})))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v1/user/repos"))
        .respond_with(ok(json!([{
            "full_name": "acme/app", "id": 7, "html_url": "http://x/acme/app",
            "owner": {"login": "acme"}
        }])))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v1/repos/acme/app/collaborators/bot/permission"))
        .respond_with(ok(json!({"permission": role})))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v1/repos/acme/app/issues"))
        .respond_with(ResponseTemplate::new(probe_status).set_body_json(json!([])))
        .mount(&server)
        .await;
    server
}

#[tokio::test]
async fn a_writer_lacks_only_the_repo_settings_in_orchestrator_mode() {
    let server = server("write", 200).await;
    let adapter = GiteaAdapter::new(&server.uri(), TOKEN).unwrap();
    let orchestrator = check(&adapter, ForgeKind::Gitea, "acme/app", Mode::Orchestrator)
        .await
        .unwrap();
    let missing: Vec<Right> = orchestrator.missing.iter().map(|m| m.right).collect();
    assert_eq!(missing, [Right::RepoSettings]);
    assert!(!format!("{orchestrator:?}").contains(TOKEN));
    let direct = check(&adapter, ForgeKind::Gitea, "acme/app", Mode::Direct)
        .await
        .unwrap();
    assert!(direct.complete());
}

#[tokio::test]
async fn a_reader_lacks_every_right_and_an_admin_none() {
    let reader = server("read", 200).await;
    let adapter = GiteaAdapter::new(&reader.uri(), TOKEN).unwrap();
    let all = check(&adapter, ForgeKind::Gitea, "acme/app", Mode::Orchestrator)
        .await
        .unwrap();
    assert_eq!(all.missing.len(), 6);
    let admin = server("admin", 200).await;
    let adapter = GiteaAdapter::new(&admin.uri(), TOKEN).unwrap();
    let none = check(&adapter, ForgeKind::Gitea, "acme/app", Mode::Orchestrator)
        .await
        .unwrap();
    assert!(none.complete());
}

#[tokio::test]
async fn an_unseen_repo_is_not_found() {
    let server = server("admin", 200).await;
    let adapter = GiteaAdapter::new(&server.uri(), TOKEN).unwrap();
    let err = check(&adapter, ForgeKind::Gitea, "acme/other", Mode::Direct)
        .await
        .unwrap_err();
    assert!(matches!(err, ForgeError::NotFound));
}
