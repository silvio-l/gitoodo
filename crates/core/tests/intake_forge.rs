//! Intake (#566) contracts against the three forges: the author's real permission and the
//! milestone creation. Unknown or unreadable roles never count as trusted.

use gitoodo_core::forge::ForgeAdapter;
use gitoodo_core::forge::gitea::GiteaAdapter;
use gitoodo_core::forge::github::GithubAdapter;
use gitoodo_core::forge::gitlab::GitLabAdapter;
use gitoodo_core::model::Repo;
use gitoodo_core::orchestration::trust::Permission;
use serde_json::{Value, json};
use wiremock::matchers::{body_json, method, path, query_param};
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

async fn reply(server: &MockServer, m: &str, p: &str, status: u16, body: Value) {
    Mock::given(method(m))
        .and(path(p))
        .respond_with(ResponseTemplate::new(status).set_body_json(body))
        .mount(server)
        .await;
}

#[tokio::test]
async fn github_and_gitea_map_the_collaborator_role() {
    for (role, expected) in [
        ("admin", Permission::Admin),
        ("maintain", Permission::Maintain),
        ("write", Permission::Write),
        ("triage", Permission::Read),
        ("read", Permission::Read),
        ("none", Permission::Read),
        ("surprise", Permission::Unknown),
    ] {
        let server = MockServer::start().await;
        reply(
            &server,
            "GET",
            "/api/v3/repos/acme/app/collaborators/bob/permission",
            200,
            json!({"permission": role}),
        )
        .await;
        reply(
            &server,
            "GET",
            "/api/v1/repos/acme/app/collaborators/bob/permission",
            200,
            json!({"permission": role}),
        )
        .await;
        let github = GithubAdapter::new(&server.uri(), "t").unwrap();
        let gitea = GiteaAdapter::new(&server.uri(), "t").unwrap();
        assert_eq!(
            github.user_permission(&repo(), "bob").await.unwrap(),
            expected
        );
        assert_eq!(
            gitea.user_permission(&repo(), "bob").await.unwrap(),
            expected
        );
    }
}

#[tokio::test]
async fn a_failing_lookup_is_an_error_not_a_grant() {
    let server = MockServer::start().await;
    reply(
        &server,
        "GET",
        "/api/v3/repos/acme/app/collaborators/eve/permission",
        404,
        json!({}),
    )
    .await;
    let github = GithubAdapter::new(&server.uri(), "t").unwrap();
    assert!(github.user_permission(&repo(), "eve").await.is_err());
}

#[tokio::test]
async fn gitlab_resolves_the_user_then_the_inherited_member_level() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/v4/users"))
        .and(query_param("username", "bob"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([{"id": 42}])))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v4/users"))
        .and(query_param("username", "ghost"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v4/users"))
        .and(query_param("username", "stranger"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([{"id": 43}])))
        .mount(&server)
        .await;
    reply(
        &server,
        "GET",
        "/api/v4/projects/7/members/all/42",
        200,
        json!({"id": 42, "access_level": 40}),
    )
    .await;
    reply(
        &server,
        "GET",
        "/api/v4/projects/7/members/all/43",
        404,
        json!({"message": "404 Not found"}),
    )
    .await;
    let gitlab = GitLabAdapter::new(&server.uri(), "t").unwrap();
    assert_eq!(
        gitlab.user_permission(&repo(), "bob").await.unwrap(),
        Permission::Maintain
    );
    assert_eq!(
        gitlab.user_permission(&repo(), "ghost").await.unwrap(),
        Permission::Unknown
    );
    assert_eq!(
        gitlab.user_permission(&repo(), "stranger").await.unwrap(),
        Permission::Read
    );
}

#[tokio::test]
async fn milestones_are_created_with_the_title_on_every_forge() {
    let server = MockServer::start().await;
    for p in [
        "/api/v3/repos/acme/app/milestones",
        "/api/v1/repos/acme/app/milestones",
        "/api/v4/projects/7/milestones",
    ] {
        Mock::given(method("POST"))
            .and(path(p))
            .and(body_json(json!({"title": "v0.2.0"})))
            .respond_with(ResponseTemplate::new(201).set_body_json(json!({})))
            .expect(1)
            .mount(&server)
            .await;
    }
    GithubAdapter::new(&server.uri(), "t")
        .unwrap()
        .create_milestone(&repo(), "v0.2.0")
        .await
        .unwrap();
    GiteaAdapter::new(&server.uri(), "t")
        .unwrap()
        .create_milestone(&repo(), "v0.2.0")
        .await
        .unwrap();
    GitLabAdapter::new(&server.uri(), "t")
        .unwrap()
        .create_milestone(&repo(), "v0.2.0")
        .await
        .unwrap();
}

#[tokio::test]
async fn org_members_are_found_and_anything_else_is_no_member() {
    let server = MockServer::start().await;
    for prefix in ["/api/v3", "/api/v1"] {
        Mock::given(method("GET"))
            .and(path(format!("{prefix}/orgs/acme/members/bot")))
            .respond_with(ResponseTemplate::new(204))
            .mount(&server)
            .await;
        reply(
            &server,
            "GET",
            &format!("{prefix}/orgs/acme/members/eve"),
            404,
            json!({}),
        )
        .await;
    }
    let github = GithubAdapter::new(&server.uri(), "t").unwrap();
    let gitea = GiteaAdapter::new(&server.uri(), "t").unwrap();
    for adapter in [&github as &dyn ForgeAdapter, &gitea] {
        assert!(adapter.org_member(&repo(), "bot").await.unwrap());
        assert!(!adapter.org_member(&repo(), "eve").await.unwrap());
    }
}
