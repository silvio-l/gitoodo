//! Picker candidates (#728) for all supported forge families, against mocked forges.

#![expect(clippy::unwrap_used, reason = "test helpers use fixture data")]

use gitoodo_core::forge::adapter_for;
use gitoodo_core::forge::candidates::{CandidateCache, Catalog, Source, load};
use gitoodo_core::model::ForgeKind;
use serde_json::{Value, json};
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

/// API prefix of the repository `owner/repo` (GitLab: project 7).
fn prefix(kind: ForgeKind) -> &'static str {
    match kind {
        ForgeKind::Gitea => "/api/v1/repos/owner/repo",
        ForgeKind::GitHub => "/api/v3/repos/owner/repo",
        ForgeKind::GitLab => "/api/v4/projects/7",
    }
}

fn root(kind: ForgeKind) -> &'static str {
    match kind {
        ForgeKind::Gitea => "/api/v1",
        ForgeKind::GitHub => "/api/v3",
        ForgeKind::GitLab => "/api/v4",
    }
}

fn user(kind: ForgeKind, login: &str, name: &str) -> Value {
    match kind {
        ForgeKind::GitLab => {
            json!({"username": login, "name": name, "avatar_url": "", "state": "active"})
        }
        ForgeKind::Gitea => json!({"login": login, "full_name": name, "avatar_url": ""}),
        ForgeKind::GitHub => json!({"login": login, "avatar_url": ""}),
    }
}

async fn mount_repo_list(server: &MockServer, kind: ForgeKind) {
    let (route, body) = match kind {
        ForgeKind::Gitea => (
            "/api/v1/user/repos",
            json!([{"full_name": "owner/repo", "owner": {"login": "owner"}, "id": 7, "html_url": ""}]),
        ),
        ForgeKind::GitHub => (
            "/api/v3/user/repos",
            json!([{"full_name": "owner/repo", "owner": {"login": "owner"}, "id": 7, "html_url": ""}]),
        ),
        ForgeKind::GitLab => (
            "/api/v4/projects",
            json!([{"path_with_namespace": "owner/repo", "namespace": {"full_path": "owner"}, "id": 7, "web_url": ""}]),
        ),
    };
    Mock::given(method("GET"))
        .and(path(route))
        .respond_with(ResponseTemplate::new(200).set_body_json(body))
        .mount(server)
        .await;
}

/// Collaborators refused for lack of a scope: the recently active people still come back, with
/// the refusal reported instead of an error.
async fn people_contract(kind: ForgeKind) {
    let server = MockServer::start().await;
    mount_repo_list(&server, kind).await;
    let collaborators = if kind == ForgeKind::GitLab {
        format!("{}/members/all", prefix(kind))
    } else {
        format!("{}/collaborators", prefix(kind))
    };
    Mock::given(method("GET"))
        .and(path(collaborators))
        .respond_with(
            ResponseTemplate::new(403).set_body_json(json!({"message": "insufficient scope"})),
        )
        .expect(1)
        .mount(&server)
        .await;
    if kind != ForgeKind::GitLab {
        Mock::given(method("GET"))
            .and(path(format!("{}/orgs/owner/members", root(kind))))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!([user(kind, "maik", "Maik M")])),
            )
            .mount(&server)
            .await;
    }
    let author_key = if kind == ForgeKind::GitLab {
        "author"
    } else {
        "user"
    };
    let thread = json!([{
        author_key: user(kind, "eva", "Eva K"),
        "assignees": [user(kind, "maik", "Maik M"), user(kind, "jo", "Jo")],
    }]);
    Mock::given(method("GET"))
        .and(path(format!("{}/issues", prefix(kind))))
        .respond_with(ResponseTemplate::new(200).set_body_json(thread.clone()))
        .mount(&server)
        .await;
    let second = if kind == ForgeKind::GitLab {
        format!("{}/merge_requests", prefix(kind))
    } else {
        format!("{}/issues/comments", prefix(kind))
    };
    Mock::given(method("GET"))
        .and(path(second))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([{
            author_key: user(kind, "ola", "Ola"),
        }])))
        .mount(&server)
        .await;

    let adapter = adapter_for(kind, &server.uri(), "fixture-token").unwrap();
    let cache = CandidateCache::default();
    let got = load(
        adapter.as_ref(),
        &cache,
        "acc",
        Some("owner/repo"),
        Catalog::People,
        "",
    )
    .await
    .unwrap();
    assert_eq!(got.limited, vec![Source::Collaborators], "{kind:?}");
    let logins: Vec<&str> = got.items.iter().map(|c| c.value.as_str()).collect();
    if kind == ForgeKind::GitLab {
        assert_eq!(logins, ["eva", "maik", "jo", "ola"], "{kind:?}");
    } else {
        assert_eq!(logins, ["maik", "eva", "jo", "ola"], "{kind:?}");
        assert_eq!(got.items[0].source, Source::Members);
    }
    assert!(got.items.iter().any(|c| c.source == Source::Recent));

    // Served from the cache: the collaborators mock expects exactly one call.
    let again = load(
        adapter.as_ref(),
        &cache,
        "acc",
        Some("owner/repo"),
        Catalog::People,
        " ",
    )
    .await
    .unwrap();
    assert_eq!(again, got);
}

#[tokio::test]
async fn people_fall_back_to_recent_on_every_forge() {
    for kind in [ForgeKind::Gitea, ForgeKind::GitHub, ForgeKind::GitLab] {
        people_contract(kind).await;
    }
}

async fn search_contract(kind: ForgeKind) {
    let server = MockServer::start().await;
    let (route, key, body) = match kind {
        ForgeKind::Gitea => (
            "/api/v1/users/search",
            "q",
            json!({"ok": true, "data": [user(kind, "evan", "Evan")]}),
        ),
        ForgeKind::GitHub => (
            "/api/v3/search/users",
            "q",
            json!({"items": [user(kind, "evan", "Evan")]}),
        ),
        ForgeKind::GitLab => (
            "/api/v4/users",
            "search",
            json!([user(kind, "evan", "Evan")]),
        ),
    };
    let value = if kind == ForgeKind::GitHub {
        "ev in:login in:name"
    } else {
        "ev"
    };
    Mock::given(method("GET"))
        .and(path(route))
        .and(query_param(key, value))
        .respond_with(ResponseTemplate::new(200).set_body_json(body))
        .expect(1)
        .mount(&server)
        .await;
    let adapter = adapter_for(kind, &server.uri(), "fixture-token").unwrap();
    let cache = CandidateCache::default();
    // The search needs no repository lookup.
    let got = load(
        adapter.as_ref(),
        &cache,
        "acc",
        Some("owner/repo"),
        Catalog::People,
        "Ev",
    )
    .await
    .unwrap();
    assert_eq!(got.items.len(), 1, "{kind:?}");
    assert_eq!(got.items[0].value, "evan");
    assert_eq!(got.items[0].source, Source::Search);
}

#[tokio::test]
async fn user_search_on_every_forge() {
    for kind in [ForgeKind::Gitea, ForgeKind::GitHub, ForgeKind::GitLab] {
        search_contract(kind).await;
    }
}

#[tokio::test]
async fn one_letter_is_no_search() {
    let server = MockServer::start().await;
    mount_repo_list(&server, ForgeKind::Gitea).await;
    Mock::given(method("GET"))
        .and(path("/api/v1/users/search"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"data": []})))
        .expect(0)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v1/repos/owner/repo/branches"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([{"name": "dev"}])))
        .mount(&server)
        .await;
    let adapter = adapter_for(ForgeKind::Gitea, &server.uri(), "fixture-token").unwrap();
    let got = load(
        adapter.as_ref(),
        &CandidateCache::default(),
        "acc",
        Some("owner/repo"),
        Catalog::Branches,
        "e",
    )
    .await
    .unwrap();
    assert_eq!(got.items[0].value, "dev");
}

async fn branches_contract(kind: ForgeKind) {
    let server = MockServer::start().await;
    mount_repo_list(&server, kind).await;
    let route = if kind == ForgeKind::GitLab {
        format!("{}/repository/branches", prefix(kind))
    } else {
        format!("{}/branches", prefix(kind))
    };
    // Every page is full: the listing must stop after three pages.
    let full: Vec<Value> = (0..50).map(|i| json!({"name": format!("b{i}")})).collect();
    Mock::given(method("GET"))
        .and(path(route))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!(full)))
        .expect(3)
        .mount(&server)
        .await;
    let adapter = adapter_for(kind, &server.uri(), "fixture-token").unwrap();
    let got = load(
        adapter.as_ref(),
        &CandidateCache::default(),
        "acc",
        Some("owner/repo"),
        Catalog::Branches,
        "",
    )
    .await
    .unwrap();
    // Same names on every page collapse to one entry each.
    assert_eq!(got.items.len(), 50, "{kind:?}");
}

#[tokio::test]
async fn branches_are_bounded_on_every_forge() {
    for kind in [ForgeKind::Gitea, ForgeKind::GitHub, ForgeKind::GitLab] {
        branches_contract(kind).await;
    }
}

async fn labels_contract(kind: ForgeKind) {
    let server = MockServer::start().await;
    mount_repo_list(&server, kind).await;
    Mock::given(method("GET"))
        .and(path(format!("{}/labels", prefix(kind))))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {"id": 1, "name": "status: ready", "color": "#0e8a16", "description": ""},
            {"id": 2, "name": "bug", "color": "d73a4a", "description": ""},
        ])))
        .mount(&server)
        .await;
    let adapter = adapter_for(kind, &server.uri(), "fixture-token").unwrap();
    let got = load(
        adapter.as_ref(),
        &CandidateCache::default(),
        "acc",
        Some("owner/repo"),
        Catalog::Labels,
        "",
    )
    .await
    .unwrap();
    let names: Vec<&str> = got.items.iter().map(|c| c.value.as_str()).collect();
    assert_eq!(names, ["bug", "status: ready"], "{kind:?}");
    assert_eq!(got.items[1].color.as_deref(), Some("0e8a16"));
}

#[tokio::test]
async fn labels_on_every_forge() {
    for kind in [ForgeKind::Gitea, ForgeKind::GitHub, ForgeKind::GitLab] {
        labels_contract(kind).await;
    }
}

async fn owners_contract(kind: ForgeKind) {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("{}/user", root(kind))))
        .respond_with(ResponseTemplate::new(200).set_body_json(user(kind, "me", "Me")))
        .mount(&server)
        .await;
    let (route, org) = match kind {
        ForgeKind::Gitea => (
            "/api/v1/user/orgs",
            json!({"username": "team", "full_name": "The Team"}),
        ),
        ForgeKind::GitHub => ("/api/v3/user/orgs", json!({"login": "team"})),
        ForgeKind::GitLab => (
            "/api/v4/groups",
            json!({"full_path": "team", "name": "The Team"}),
        ),
    };
    Mock::given(method("GET"))
        .and(path(route))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([org])))
        .mount(&server)
        .await;
    let adapter = adapter_for(kind, &server.uri(), "fixture-token").unwrap();
    let got = load(
        adapter.as_ref(),
        &CandidateCache::default(),
        "acc",
        None,
        Catalog::Owners,
        "",
    )
    .await
    .unwrap();
    let names: Vec<&str> = got.items.iter().map(|c| c.value.as_str()).collect();
    assert_eq!(names, ["me", "team"], "{kind:?}");
    assert_eq!(got.items[0].source, Source::Account);
}

#[tokio::test]
async fn owners_on_every_forge() {
    for kind in [ForgeKind::Gitea, ForgeKind::GitHub, ForgeKind::GitLab] {
        owners_contract(kind).await;
    }
}

#[tokio::test]
async fn account_people_without_repo() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/v3/user"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"login": "me"})))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v3/user/orgs"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([{"login": "team"}])))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v3/orgs/team/members"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([{"login": "eva"}])))
        .mount(&server)
        .await;
    let adapter = adapter_for(ForgeKind::GitHub, &server.uri(), "fixture-token").unwrap();
    let got = load(
        adapter.as_ref(),
        &CandidateCache::default(),
        "acc",
        None,
        Catalog::People,
        "",
    )
    .await
    .unwrap();
    let names: Vec<&str> = got.items.iter().map(|c| c.value.as_str()).collect();
    assert_eq!(names, ["me", "eva"]);
}

#[tokio::test]
async fn unreachable_forge_is_an_error() {
    let adapter = adapter_for(ForgeKind::Gitea, "http://127.0.0.1:9", "fixture-token").unwrap();
    let got = load(
        adapter.as_ref(),
        &CandidateCache::default(),
        "acc",
        None,
        Catalog::Owners,
        "",
    )
    .await;
    assert!(got.is_err());
}
