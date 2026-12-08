//! Repo setup (#398) against recorded-shape API responses: the create-repo and put-file calls of
//! the three forge families and the required-check call. The plan logic is unit-tested in core.

use gitoodo_core::forge::ForgeAdapter;
use gitoodo_core::forge::gitea::GiteaAdapter;
use gitoodo_core::forge::github::GithubAdapter;
use gitoodo_core::forge::gitlab::GitLabAdapter;
use gitoodo_core::forge::settings::SettingFix;
use gitoodo_core::forge::setup::NewRepo;
use gitoodo_core::model::Repo;
use serde_json::{Value, json};
use wiremock::matchers::{body_partial_json, method, path};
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

fn new_repo(owner: Option<&str>) -> NewRepo {
    NewRepo {
        owner: owner.map(str::to_owned),
        name: "app".into(),
        private: true,
        default_branch: "dev".into(),
        init: true,
    }
}

async fn reply(server: &MockServer, m: &str, p: &str, status: u16, body: Value) {
    Mock::given(method(m))
        .and(path(p))
        .respond_with(ResponseTemplate::new(status).set_body_json(body))
        .mount(server)
        .await;
}

async fn expect(server: &MockServer, m: &str, p: &str, body: Value, answer: Value) {
    Mock::given(method(m))
        .and(path(p))
        .and(body_partial_json(body))
        .respond_with(ResponseTemplate::new(201).set_body_json(answer))
        .expect(1)
        .mount(server)
        .await;
}

#[tokio::test]
async fn creating_a_repo_posts_to_the_right_endpoint_per_forge() {
    let server = MockServer::start().await;
    let created = json!({"full_name": "acme/app", "id": 7, "html_url": "http://internal/acme/app"});
    expect(
        &server,
        "POST",
        "/api/v1/orgs/acme/repos",
        json!({"name": "app", "private": true, "default_branch": "dev"}),
        created.clone(),
    )
    .await;
    let made = GiteaAdapter::new(&server.uri(), "t")
        .unwrap()
        .create_repo(&new_repo(Some("acme")))
        .await
        .unwrap();
    assert_eq!(
        (made.full_name.as_str(), made.forge_id, made.owner.as_str()),
        ("acme/app", 7, "acme")
    );

    let server = MockServer::start().await;
    expect(
        &server,
        "POST",
        "/api/v3/user/repos",
        json!({"name": "app", "private": true}),
        created,
    )
    .await;
    let made = GithubAdapter::new(&server.uri(), "t")
        .unwrap()
        .create_repo(&new_repo(None))
        .await
        .unwrap();
    assert_eq!(made.full_name, "acme/app");

    let server = MockServer::start().await;
    reply(
        &server,
        "GET",
        "/api/v4/namespaces/acme",
        200,
        json!({"id": 5}),
    )
    .await;
    expect(
        &server,
        "POST",
        "/api/v4/projects",
        json!({"path": "app", "namespace_id": 5, "visibility": "private"}),
        json!({"path_with_namespace": "acme/app", "id": 7, "web_url": "http://internal/acme/app"}),
    )
    .await;
    let made = GitLabAdapter::new(&server.uri(), "t")
        .unwrap()
        .create_repo(&new_repo(Some("acme")))
        .await
        .unwrap();
    assert_eq!((made.full_name.as_str(), made.forge_id), ("acme/app", 7));
}

/// GitHub starts a new repository on the account's default branch; Gitoodo renames that branch to
/// the base branch, since the plan cannot switch to a branch that does not exist (#1653).
#[tokio::test]
async fn github_renames_its_start_branch_to_the_base_branch() {
    let server = MockServer::start().await;
    expect(
        &server,
        "POST",
        "/api/v3/user/repos",
        json!({"name": "app", "auto_init": true}),
        json!({"full_name": "acme/app", "id": 7, "html_url": "h", "default_branch": "main"}),
    )
    .await;
    expect(
        &server,
        "POST",
        "/api/v3/repos/acme/app/branches/main/rename",
        json!({"new_name": "dev"}),
        json!({"name": "dev"}),
    )
    .await;
    GithubAdapter::new(&server.uri(), "t")
        .unwrap()
        .create_repo(&new_repo(None))
        .await
        .unwrap();
}

/// A repository a local folder fills (#1653) starts empty on every forge, and GitHub has no
/// start branch to rename then.
#[tokio::test]
async fn a_repo_for_a_local_folder_starts_empty() {
    let empty = NewRepo {
        init: false,
        ..new_repo(None)
    };
    let server = MockServer::start().await;
    expect(
        &server,
        "POST",
        "/api/v1/user/repos",
        json!({"auto_init": false, "default_branch": "dev"}),
        json!({"full_name": "me/app", "id": 7, "html_url": "h"}),
    )
    .await;
    GiteaAdapter::new(&server.uri(), "t")
        .unwrap()
        .create_repo(&empty)
        .await
        .unwrap();

    let server = MockServer::start().await;
    expect(
        &server,
        "POST",
        "/api/v3/user/repos",
        json!({"auto_init": false}),
        json!({"full_name": "me/app", "id": 7, "html_url": "h", "default_branch": "main"}),
    )
    .await;
    // No rename mock: a rename call would answer 404 and fail the creation.
    GithubAdapter::new(&server.uri(), "t")
        .unwrap()
        .create_repo(&empty)
        .await
        .unwrap();

    let server = MockServer::start().await;
    expect(
        &server,
        "POST",
        "/api/v4/projects",
        json!({"initialize_with_readme": false}),
        json!({"path_with_namespace": "me/app", "id": 7, "web_url": "h"}),
    )
    .await;
    GitLabAdapter::new(&server.uri(), "t")
        .unwrap()
        .create_repo(&empty)
        .await
        .unwrap();
}

#[tokio::test]
async fn putting_a_file_creates_it_encoded_per_forge_and_leaves_an_existing_one() {
    // Gitea and GitHub take base64 ("hi" -> "aGk="); GitLab takes the plain text.
    let server = MockServer::start().await;
    reply(
        &server,
        "GET",
        "/api/v1/repos/acme/app/contents/.forgejo/workflows/gate.yml",
        404,
        json!({}),
    )
    .await;
    expect(
        &server,
        "POST",
        "/api/v1/repos/acme/app/contents/.forgejo/workflows/gate.yml",
        json!({"content": "aGk=", "branch": "dev"}),
        json!({}),
    )
    .await;
    let gitea = GiteaAdapter::new(&server.uri(), "t").unwrap();
    assert!(
        !gitea
            .repo_file_exists(&repo(), ".forgejo/workflows/gate.yml", "dev")
            .await
            .unwrap()
    );
    gitea
        .put_repo_file(&repo(), ".forgejo/workflows/gate.yml", "dev", "hi", "m")
        .await
        .unwrap();

    let server = MockServer::start().await;
    reply(
        &server,
        "GET",
        "/api/v3/repos/acme/app/contents/.github/workflows/gate.yml",
        200,
        json!({}),
    )
    .await;
    let github = GithubAdapter::new(&server.uri(), "t").unwrap();
    assert!(
        github
            .repo_file_exists(&repo(), ".github/workflows/gate.yml", "dev")
            .await
            .unwrap()
    );
    // An existing file means no PUT is mounted: a write would fail with 404.
    github
        .put_repo_file(&repo(), ".github/workflows/gate.yml", "dev", "hi", "m")
        .await
        .unwrap();

    let server = MockServer::start().await;
    reply(
        &server,
        "GET",
        "/api/v4/projects/7/repository/files/.gitlab-ci.yml",
        404,
        json!({}),
    )
    .await;
    expect(
        &server,
        "POST",
        "/api/v4/projects/7/repository/files/.gitlab-ci.yml",
        json!({"content": "hi", "branch": "dev"}),
        json!({}),
    )
    .await;
    GitLabAdapter::new(&server.uri(), "t")
        .unwrap()
        .put_repo_file(&repo(), ".gitlab-ci.yml", "dev", "hi", "m")
        .await
        .unwrap();
}

#[tokio::test]
async fn requiring_a_check_creates_the_rule_with_it_or_patches_the_existing_one() {
    let fix = SettingFix::RequireCheck {
        branch: "dev".into(),
        context: "gate / gate (pull_request)".into(),
    };
    let checks = json!({"enable_status_check": true, "status_check_contexts": ["gate / gate (pull_request)"]});

    // No rule yet: created with the check.
    let server = MockServer::start().await;
    reply(
        &server,
        "GET",
        "/api/v1/repos/acme/app/branch_protections",
        200,
        json!([]),
    )
    .await;
    expect(
        &server,
        "POST",
        "/api/v1/repos/acme/app/branch_protections",
        checks.clone(),
        json!({}),
    )
    .await;
    GiteaAdapter::new(&server.uri(), "t")
        .unwrap()
        .apply_setting(&repo(), &fix)
        .await
        .unwrap();

    // Rule without the check: patched.
    let server = MockServer::start().await;
    reply(
        &server,
        "GET",
        "/api/v1/repos/acme/app/branch_protections",
        200,
        json!([{"rule_name": "dev", "enable_status_check": false}]),
    )
    .await;
    expect(
        &server,
        "PATCH",
        "/api/v1/repos/acme/app/branch_protections/dev",
        checks,
        json!({}),
    )
    .await;
    GiteaAdapter::new(&server.uri(), "t")
        .unwrap()
        .apply_setting(&repo(), &fix)
        .await
        .unwrap();

    // Rule that already requires it: no write (none is mounted).
    let server = MockServer::start().await;
    reply(
        &server,
        "GET",
        "/api/v1/repos/acme/app/branch_protections",
        200,
        json!([{"rule_name": "dev", "enable_status_check": true}]),
    )
    .await;
    GiteaAdapter::new(&server.uri(), "t")
        .unwrap()
        .apply_setting(&repo(), &fix)
        .await
        .unwrap();
}
