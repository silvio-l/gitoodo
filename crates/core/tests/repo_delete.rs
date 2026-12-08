//! Deleting a repository on the forge (removal dialog) against mock forges: the endpoint per
//! forge family, a missing scope, a missing role, a repository that is gone, and that nothing
//! is sent without the typed confirmation. No real forge is ever called.

use gitoodo_core::forge::repo_delete::{
    DeleteOutcome, MissingRight, RepoDeleter, Restore, confirm,
};
use gitoodo_core::model::ForgeKind;
use serde_json::json;
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const KINDS: [(ForgeKind, &str); 3] = [
    (ForgeKind::Gitea, "/api/v1/repos/acme/app"),
    (ForgeKind::GitHub, "/api/v3/repos/acme/app"),
    (ForgeKind::GitLab, "/api/v4/projects/acme%2Fapp"),
];

fn names() -> Vec<String> {
    vec!["acme/app".to_owned()]
}

async fn delete_answers(server: &MockServer, at: &str, answer: ResponseTemplate) {
    Mock::given(method("DELETE"))
        .and(path(at))
        .respond_with(answer)
        .expect(1)
        .mount(server)
        .await;
}

#[tokio::test]
async fn deleting_calls_the_forges_own_endpoint_once() {
    for (kind, at) in KINDS {
        let server = MockServer::start().await;
        let status = if kind == ForgeKind::GitLab { 202 } else { 204 };
        delete_answers(&server, at, ResponseTemplate::new(status)).await;
        let deleter = RepoDeleter::new(kind, &server.uri(), "t").unwrap();
        let ok = confirm("acme/app", &names());
        assert_eq!(
            deleter.delete("acme/app", ok.as_ref()).await,
            DeleteOutcome::Deleted {
                pending: kind == ForgeKind::GitLab
            },
            "{kind:?}"
        );
        server.verify().await;
    }
}

#[tokio::test]
async fn the_token_goes_in_the_forges_auth_header() {
    let server = MockServer::start().await;
    Mock::given(method("DELETE"))
        .and(path("/api/v1/repos/acme/app"))
        .and(header("authorization", "token secret-t"))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&server)
        .await;
    let deleter = RepoDeleter::new(ForgeKind::Gitea, &server.uri(), "secret-t").unwrap();
    let outcome = deleter
        .delete("acme/app", confirm("acme/app", &names()).as_ref())
        .await;
    assert_eq!(outcome, DeleteOutcome::Deleted { pending: false });
    // The outcome never carries the token.
    assert!(!format!("{outcome:?}").contains("secret"));
}

#[tokio::test]
async fn a_missing_scope_is_named() {
    let answers = [
        (
            ForgeKind::Gitea,
            "/api/v1/repos/acme/app",
            ResponseTemplate::new(403).set_body_json(json!({
                "message": "token does not have at least one of required scope(s): [write:repository]"
            })),
            "write:repository",
        ),
        (
            ForgeKind::GitHub,
            "/api/v3/repos/acme/app",
            ResponseTemplate::new(403)
                .insert_header("x-accepted-oauth-scopes", "delete_repo")
                .set_body_json(json!({"message": "Must have admin rights to Repository."})),
            "delete_repo",
        ),
        (
            ForgeKind::GitLab,
            "/api/v4/projects/acme%2Fapp",
            ResponseTemplate::new(403)
                .set_body_json(json!({"error": "insufficient_scope", "scope": "api"})),
            "api",
        ),
    ];
    for (kind, at, answer, scope) in answers {
        let server = MockServer::start().await;
        delete_answers(&server, at, answer).await;
        let deleter = RepoDeleter::new(kind, &server.uri(), "t").unwrap();
        assert_eq!(
            deleter
                .delete("acme/app", confirm("acme/app", &names()).as_ref())
                .await,
            DeleteOutcome::MissingScope {
                scope: scope.to_owned()
            },
            "{kind:?}"
        );
    }
}

#[tokio::test]
async fn a_bare_403_is_the_missing_role() {
    for (kind, at) in KINDS {
        let server = MockServer::start().await;
        delete_answers(
            &server,
            at,
            ResponseTemplate::new(403).set_body_json(json!({"message": "Forbidden"})),
        )
        .await;
        let deleter = RepoDeleter::new(kind, &server.uri(), "t").unwrap();
        let role = if kind == ForgeKind::GitLab {
            "owner"
        } else {
            "admin"
        };
        assert_eq!(
            deleter
                .delete("acme/app", confirm("acme/app", &names()).as_ref())
                .await,
            DeleteOutcome::MissingRole {
                role: role.to_owned()
            },
            "{kind:?}"
        );
    }
}

#[tokio::test]
async fn a_repo_that_is_gone_is_reported() {
    for (kind, at) in KINDS {
        let server = MockServer::start().await;
        delete_answers(
            &server,
            at,
            ResponseTemplate::new(404).set_body_json(json!({"message": "Not Found"})),
        )
        .await;
        let deleter = RepoDeleter::new(kind, &server.uri(), "t").unwrap();
        assert_eq!(
            deleter
                .delete("acme/app", confirm("acme/app", &names()).as_ref())
                .await,
            DeleteOutcome::NotFound,
            "{kind:?}"
        );
    }
}

#[tokio::test]
async fn nothing_is_sent_without_the_confirmation() {
    for (kind, _) in KINDS {
        let server = MockServer::start().await;
        // Any request at all would fail the test.
        Mock::given(wiremock::matchers::any())
            .respond_with(ResponseTemplate::new(204))
            .expect(0)
            .mount(&server)
            .await;
        let deleter = RepoDeleter::new(kind, &server.uri(), "t").unwrap();
        assert_eq!(
            deleter.delete("acme/app", None).await,
            DeleteOutcome::NotConfirmed
        );
        // A wrong name confirms nothing, and a confirmation of another repo does not cover it.
        assert!(confirm("acme/ap", &names()).is_none());
        let other = confirm("acme/other", &["acme/other".to_owned()]);
        assert_eq!(
            deleter.delete("acme/app", other.as_ref()).await,
            DeleteOutcome::NotConfirmed
        );
        server.verify().await;
    }
}

#[tokio::test]
async fn the_check_names_missing_scope_and_role_without_writing() {
    // GitHub: classic token without `delete_repo`, user only a writer.
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/v3/user"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("x-oauth-scopes", "repo, read:user")
                .set_body_json(json!({"login": "maik"})),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/acme/app"))
        .respond_with(ResponseTemplate::new(200).set_body_json(
            json!({"full_name": "acme/app", "permissions": {"admin": false, "push": true}}),
        ))
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .respond_with(ResponseTemplate::new(204))
        .expect(0)
        .mount(&server)
        .await;
    let check = RepoDeleter::new(ForgeKind::GitHub, &server.uri(), "t")
        .unwrap()
        .check("acme/app")
        .await
        .unwrap();
    assert_eq!(check.login, "maik");
    assert_eq!(
        check.missing,
        [
            MissingRight::Scope {
                scope: "delete_repo".into()
            },
            MissingRight::Role {
                role: "admin".into()
            }
        ]
    );
    assert!(!check.scope_unknown);
    assert_eq!(check.restore, Restore::GithubNinetyDays);

    // GitLab: `api` scope, Maintainer only (40): the Owner role is missing.
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/v4/user"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"username": "maik"})))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v4/projects/acme%2Fapp"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "permissions": {"project_access": {"access_level": 40}, "group_access": null}
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v4/personal_access_tokens/self"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"scopes": ["api"]})))
        .mount(&server)
        .await;
    let check = RepoDeleter::new(ForgeKind::GitLab, &server.uri(), "t")
        .unwrap()
        .check("acme/app")
        .await
        .unwrap();
    assert_eq!(
        check.missing,
        [MissingRight::Role {
            role: "owner".into()
        }]
    );

    // Forgejo/Gitea: admin; a forge that answers the scope probes with neither a refusal nor a
    // validation error leaves the scope to the delete. `acme` is an organisation (not the
    // token's user), so the delete needs `write:organization` (#978).
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/v1/user"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"login": "maik"})))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v1/repos/acme/app"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"permissions": {"admin": true}})),
        )
        .mount(&server)
        .await;
    let check = RepoDeleter::new(ForgeKind::Gitea, &server.uri(), "t")
        .unwrap()
        .check("acme/app")
        .await
        .unwrap();
    assert!(check.missing.is_empty());
    assert!(check.scope_unknown);
    assert_eq!(check.scope, "write:organization");
    assert_eq!(check.restore, Restore::Never);
    assert!(!check.not_found);
}

#[tokio::test]
async fn the_check_reads_a_forgejo_user_with_login_and_username() {
    // Forgejo and Gitea send both fields; an alias would reject the reply as a duplicate.
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/v1/user"))
        .respond_with(ResponseTemplate::new(200).set_body_json(
            json!({"id": 1, "login": "silvio", "username": "silvio", "full_name": "S"}),
        ))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v1/repos/acme/app"))
        .respond_with(ResponseTemplate::new(200).set_body_json(
            json!({"full_name": "acme/app", "permissions": {"admin": true, "push": true}}),
        ))
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .respond_with(ResponseTemplate::new(204))
        .expect(0)
        .mount(&server)
        .await;
    let check = RepoDeleter::new(ForgeKind::Gitea, &server.uri(), "t")
        .unwrap()
        .check("acme/app")
        .await
        .unwrap();
    assert_eq!(check.login, "silvio");
    assert!(check.missing.is_empty());
    assert!(!check.not_found);
}

/// Forgejo/Gitea answer a write with a missing scope by naming it before they read the body.
fn scope_refusal(scope: &str) -> ResponseTemplate {
    ResponseTemplate::new(403).set_body_json(json!({
        "message": format!("token does not have at least one of required scope(s): [{scope}]")
    }))
}

fn invalid_body() -> ResponseTemplate {
    ResponseTemplate::new(422).set_body_json(json!({"message": "[RepoName]: Required"}))
}

async fn gitea_with(server: &MockServer, login: &str, owner: &str, orgs: ResponseTemplate) {
    Mock::given(method("GET"))
        .and(path("/api/v1/user"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"login": login})))
        .mount(server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("/api/v1/repos/{owner}/app")))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"permissions": {"admin": true}})),
        )
        .mount(server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/v1/repos/migrate"))
        .respond_with(invalid_body())
        .mount(server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/v1/orgs"))
        .respond_with(orgs)
        .mount(server)
        .await;
    Mock::given(method("DELETE"))
        .respond_with(ResponseTemplate::new(204))
        .expect(0)
        .mount(server)
        .await;
}

#[tokio::test]
async fn the_gitea_check_names_the_organisation_scope_before_the_delete() {
    // The feedback of #978: `write:repository` is there, `write:organization` is not.
    let server = MockServer::start().await;
    gitea_with(
        &server,
        "silvio",
        "acme",
        scope_refusal("write:organization"),
    )
    .await;
    let check = RepoDeleter::new(ForgeKind::Gitea, &server.uri(), "t")
        .unwrap()
        .check("acme/app")
        .await
        .unwrap();
    assert_eq!(
        check.missing,
        [MissingRight::Scope {
            scope: "write:organization".into()
        }]
    );
    assert!(!check.scope_unknown);
    assert_eq!(check.scope, "write:organization");
    server.verify().await;

    // With the scope the delete may go through.
    let server = MockServer::start().await;
    gitea_with(&server, "silvio", "acme", invalid_body()).await;
    let check = RepoDeleter::new(ForgeKind::Gitea, &server.uri(), "t")
        .unwrap()
        .check("acme/app")
        .await
        .unwrap();
    assert!(check.missing.is_empty());
    assert!(!check.scope_unknown);
}

#[tokio::test]
async fn the_gitea_check_of_an_own_repo_asks_for_the_repository_scope_only() {
    let server = MockServer::start().await;
    gitea_with(
        &server,
        "silvio",
        "silvio",
        scope_refusal("write:organization"),
    )
    .await;
    let check = RepoDeleter::new(ForgeKind::Gitea, &server.uri(), "t")
        .unwrap()
        .check("silvio/app")
        .await
        .unwrap();
    assert!(check.missing.is_empty());
    assert!(!check.scope_unknown);
    assert_eq!(check.scope, "write:repository");
}
