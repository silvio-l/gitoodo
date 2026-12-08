//! Creating the worker account through the forge API (#764) against mock forges: the admin probe,
//! account creation and resumption, the token (Forgejo/Gitea via a one-time basic-auth password,
//! GitLab via the admin API), write access with partial failure and retry, the merge allowlist and
//! GitHub's invitation accepted with the worker's token. No real forge, no real credentials.
#![expect(
    clippy::unwrap_used,
    reason = "test helpers build adapters for mock forges"
)]

use gitoodo_core::forge::RetryPolicy;
use gitoodo_core::forge::http::Secret;
use gitoodo_core::forge::worker_setup::{
    ElevationError, LoginState, MARKER_NAME, MARKER_NOTE, PasswordSignIn, Provisioner, RepoStatus,
    Unavailable, accept_invitations,
};
use gitoodo_core::model::ForgeKind;
use serde_json::{Value, json};
use wiremock::matchers::{body_partial_json, header, header_regex, method, path, query_param};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

async fn reply(server: &MockServer, m: &str, p: &str, status: u16, body: Value) {
    Mock::given(method(m))
        .and(path(p))
        .respond_with(ResponseTemplate::new(status).set_body_json(body))
        .mount(server)
        .await;
}

fn provisioner(kind: ForgeKind, base: &str, token: &str) -> Provisioner {
    Provisioner::new(kind, base, token)
        .unwrap()
        .with_retry(RetryPolicy::none())
}

fn gitea(server: &MockServer) -> Provisioner {
    provisioner(ForgeKind::Gitea, &server.uri(), "admin-token")
}

fn gitlab(server: &MockServer) -> Provisioner {
    provisioner(ForgeKind::GitLab, &server.uri(), "admin-token")
}

fn bodies(requests: &[Request], m: &str, p: &str) -> Vec<Value> {
    requests
        .iter()
        .filter(|r| r.method.as_str() == m && r.url.path() == p)
        .map(|r| serde_json::from_slice(&r.body).unwrap_or(Value::Null))
        .collect()
}

#[tokio::test]
async fn gitea_probe_tells_admin_from_member_and_missing_scope() {
    let server = MockServer::start().await;
    reply(
        &server,
        "GET",
        "/api/v1/user",
        200,
        json!({"login": "alice", "email": "alice@example.org", "is_admin": true}),
    )
    .await;
    reply(&server, "GET", "/api/v1/admin/users", 200, json!([])).await;
    let probe = gitea(&server).probe().await.unwrap();
    assert_eq!(probe.login, "alice");
    assert_eq!(probe.email.as_deref(), Some("alice@example.org"));
    assert_eq!(probe.unavailable, None);

    let server = MockServer::start().await;
    reply(
        &server,
        "GET",
        "/api/v1/user",
        200,
        json!({"login": "alice", "is_admin": true}),
    )
    .await;
    reply(
        &server,
        "GET",
        "/api/v1/admin/users",
        403,
        json!({"message": "token does not have at least one of required scope(s): [read:admin]"}),
    )
    .await;
    let probe = gitea(&server).probe().await.unwrap();
    assert_eq!(probe.unavailable, Some(Unavailable::NoAdminScope));

    let server = MockServer::start().await;
    reply(
        &server,
        "GET",
        "/api/v1/user",
        200,
        json!({"login": "bob", "is_admin": false}),
    )
    .await;
    let probe = gitea(&server).probe().await.unwrap();
    assert_eq!(probe.unavailable, Some(Unavailable::NotAdmin));
    // A member is never asked for the admin list.
    let requests = server.received_requests().await.unwrap();
    assert!(requests.iter().all(|r| !r.url.path().contains("/admin/")));
}

#[tokio::test]
async fn gitea_creates_a_restricted_account_and_never_touches_a_foreign_one() {
    let server = MockServer::start().await;
    reply(
        &server,
        "GET",
        "/api/v1/users/alice-gitoodo",
        404,
        json!({}),
    )
    .await;
    Mock::given(method("POST"))
        .and(path("/api/v1/admin/users"))
        .and(body_partial_json(json!({
            "username": "alice-gitoodo",
            "email": "alice+gitoodo@example.org",
            "full_name": MARKER_NAME,
            "must_change_password": false,
            "send_notify": false,
            "restricted": true,
        })))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({"id": 9})))
        .expect(1)
        .mount(&server)
        .await;
    let created = gitea(&server)
        .ensure_user("alice-gitoodo", "alice+gitoodo@example.org")
        .await
        .unwrap();
    assert!(created);
    let sent = bodies(
        &server.received_requests().await.unwrap(),
        "POST",
        "/api/v1/admin/users",
    );
    let password = sent[0]["password"].as_str().unwrap();
    assert!(password.len() >= 40);

    // A login somebody else holds is refused without any write.
    let server = MockServer::start().await;
    reply(
        &server,
        "GET",
        "/api/v1/users/alice",
        200,
        json!({"login": "alice", "full_name": "Alice"}),
    )
    .await;
    let p = gitea(&server);
    assert_eq!(p.login_state("alice").await.unwrap(), LoginState::Taken);
    let err = p.ensure_user("alice", "a@example.org").await.unwrap_err();
    assert!(err.to_string().contains("did not create"), "{err}");
    let err = p.create_token("alice", "gitoodo-1").await.unwrap_err();
    assert!(err.to_string().contains("did not create"), "{err}");
    let requests = server.received_requests().await.unwrap();
    assert!(requests.iter().all(|r| r.method.as_str() == "GET"));
}

#[tokio::test]
async fn gitea_resumes_its_own_account_and_creates_the_token_by_one_time_password() {
    let server = MockServer::start().await;
    reply(
        &server,
        "GET",
        "/api/v1/users/alice-gitoodo",
        200,
        json!({"login": "alice-gitoodo", "full_name": MARKER_NAME}),
    )
    .await;
    Mock::given(method("PATCH"))
        .and(path("/api/v1/admin/users/alice-gitoodo"))
        .and(header("authorization", "token admin-token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .expect(2)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/v1/users/alice-gitoodo/tokens"))
        .and(header_regex("authorization", "^Basic "))
        .and(body_partial_json(json!({
            "name": "gitoodo-1",
            "scopes": ["read:user", "write:repository", "write:issue"],
        })))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({"sha1": "worker-token"})))
        .expect(1)
        .mount(&server)
        .await;
    let p = gitea(&server);
    // Resuming creates nothing new.
    assert!(
        !p.ensure_user("alice-gitoodo", "x@example.org")
            .await
            .unwrap()
    );
    let token = p.create_token("alice-gitoodo", "gitoodo-1").await.unwrap();
    assert_eq!(token.expose(), "worker-token");

    let requests = server.received_requests().await.unwrap();
    let patches = bodies(&requests, "PATCH", "/api/v1/admin/users/alice-gitoodo");
    let first = patches[0]["password"].as_str().unwrap().to_owned();
    let second = patches[1]["password"].as_str().unwrap().to_owned();
    // The token was made with the first password, which was replaced right after.
    assert_ne!(first, second);
    assert_eq!(patches[0]["must_change_password"], json!(false));
    let basic = requests
        .iter()
        .find(|r| r.url.path().ends_with("/tokens"))
        .and_then(|r| r.headers.get("authorization"))
        .and_then(|v| v.to_str().ok())
        .unwrap()
        .to_owned();
    use base64::Engine as _;
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(basic.trim_start_matches("Basic "))
        .unwrap();
    assert_eq!(
        String::from_utf8(decoded).unwrap(),
        format!("alice-gitoodo:{first}")
    );
}

#[tokio::test]
async fn gitea_token_errors_hide_the_password() {
    let server = MockServer::start().await;
    reply(
        &server,
        "GET",
        "/api/v1/users/w",
        200,
        json!({"login": "w", "full_name": MARKER_NAME}),
    )
    .await;
    reply(&server, "PATCH", "/api/v1/admin/users/w", 200, json!({})).await;
    // A forge echoing the request must not leak the password into the error.
    Mock::given(method("POST"))
        .and(path("/api/v1/users/w/tokens"))
        .respond_with(|req: &Request| {
            let auth = req
                .headers
                .get("authorization")
                .and_then(|v| v.to_str().ok())
                .unwrap_or_default()
                .to_owned();
            ResponseTemplate::new(422).set_body_json(json!({"message": format!("bad {auth}")}))
        })
        .mount(&server)
        .await;
    let err = gitea(&server)
        .create_token("w", "gitoodo-1")
        .await
        .unwrap_err();
    let text = err.to_string();
    assert!(text.contains("<redacted>"), "{text}");
    let requests = server.received_requests().await.unwrap();
    for body in bodies(&requests, "PATCH", "/api/v1/admin/users/w") {
        assert!(!text.contains(body["password"].as_str().unwrap()));
    }
}

#[tokio::test]
async fn gitea_access_continues_past_a_failure_and_a_retry_finishes_it() {
    let server = MockServer::start().await;
    // acme/app: already has write. acme/api: fails once, then works. me/tool: added.
    reply(
        &server,
        "GET",
        "/api/v1/repos/acme/app/collaborators/w/permission",
        200,
        json!({"permission": "write"}),
    )
    .await;
    for repo in ["acme/api", "me/tool"] {
        reply(
            &server,
            "GET",
            &format!("/api/v1/repos/{repo}/collaborators/w/permission"),
            404,
            json!({}),
        )
        .await;
    }
    Mock::given(method("PUT"))
        .and(path("/api/v1/repos/acme/api/collaborators/w"))
        .respond_with(ResponseTemplate::new(403).set_body_json(json!({"message": "no"})))
        .up_to_n_times(1)
        .with_priority(1)
        .mount(&server)
        .await;
    for repo in ["acme/api", "me/tool"] {
        Mock::given(method("PUT"))
            .and(path(format!("/api/v1/repos/{repo}/collaborators/w")))
            .and(body_partial_json(json!({"permission": "write"})))
            .respond_with(ResponseTemplate::new(204))
            .mount(&server)
            .await;
    }
    let repos = ["acme/app".to_owned(), "acme/api".into(), "me/tool".into()];
    let p = gitea(&server);
    let first = p.grant_all(&repos, "w").await;
    let status: Vec<RepoStatus> = first.iter().map(|r| r.status).collect();
    assert_eq!(
        status,
        [RepoStatus::Unchanged, RepoStatus::Failed, RepoStatus::Done]
    );
    assert!(first[1].detail.as_deref().unwrap().contains("403"));
    let again = p.grant_all(&repos[1..2], "w").await;
    assert_eq!(again[0].status, RepoStatus::Done);
}

#[tokio::test]
async fn gitea_adds_the_worker_to_the_merge_allowlist_only_where_one_is_on() {
    let server = MockServer::start().await;
    for (repo, rules) in [
        (
            "acme/app",
            json!([{"rule_name": "main", "enable_merge_whitelist": true,
                    "merge_whitelist_usernames": ["alice"]}]),
        ),
        (
            "acme/api",
            json!([{"rule_name": "main", "enable_merge_whitelist": false}]),
        ),
        ("me/tool", json!([])),
    ] {
        reply(
            &server,
            "GET",
            &format!("/api/v1/repos/{repo}"),
            200,
            json!({"default_branch": "main"}),
        )
        .await;
        reply(
            &server,
            "GET",
            &format!("/api/v1/repos/{repo}/branch_protections"),
            200,
            rules,
        )
        .await;
    }
    Mock::given(method("PATCH"))
        .and(path("/api/v1/repos/acme/app/branch_protections/main"))
        .and(body_partial_json(
            json!({"merge_whitelist_usernames": ["alice", "w"]}),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .expect(1)
        .mount(&server)
        .await;
    let repos = ["acme/app".to_owned(), "acme/api".into(), "me/tool".into()];
    let out = gitea(&server).allow_merge_all(&repos, "w").await;
    let status: Vec<RepoStatus> = out.iter().map(|r| r.status).collect();
    assert_eq!(
        status,
        [
            RepoStatus::Done,
            RepoStatus::Unchanged,
            RepoStatus::Unchanged
        ]
    );
}

#[tokio::test]
async fn gitea_empty_repository_guesses_no_main_branch() {
    let server = MockServer::start().await;
    reply(&server, "GET", "/api/v1/repos/acme/empty", 200, json!({})).await;
    let out = gitea(&server)
        .allow_merge_all(&["acme/empty".to_owned()], "w")
        .await;
    assert_eq!(out[0].status, RepoStatus::Unchanged, "{:?}", out[0]);
}

#[tokio::test]
async fn gitlab_probe_needs_an_admin_with_api_scope() {
    let server = MockServer::start().await;
    reply(
        &server,
        "GET",
        "/api/v4/user",
        200,
        json!({"username": "root", "email": "root@example.org", "is_admin": true}),
    )
    .await;
    reply(
        &server,
        "GET",
        "/api/v4/personal_access_tokens/self",
        200,
        json!({"scopes": ["api", "admin_mode"]}),
    )
    .await;
    reply(
        &server,
        "GET",
        "/api/v4/application/settings",
        200,
        json!({}),
    )
    .await;
    let probe = gitlab(&server).probe().await.unwrap();
    assert_eq!((probe.login.as_str(), probe.unavailable), ("root", None));

    // Admin mode on, token without `admin_mode`: the settings read is refused.
    let server = MockServer::start().await;
    reply(
        &server,
        "GET",
        "/api/v4/user",
        200,
        json!({"username": "root", "is_admin": true}),
    )
    .await;
    reply(
        &server,
        "GET",
        "/api/v4/personal_access_tokens/self",
        200,
        json!({"scopes": ["api"]}),
    )
    .await;
    reply(
        &server,
        "GET",
        "/api/v4/application/settings",
        403,
        json!({}),
    )
    .await;
    let probe = gitlab(&server).probe().await.unwrap();
    assert_eq!(probe.unavailable, Some(Unavailable::NoAdminScope));

    // gitlab.com and every non-admin: no `is_admin`.
    let server = MockServer::start().await;
    reply(
        &server,
        "GET",
        "/api/v4/user",
        200,
        json!({"username": "me"}),
    )
    .await;
    let probe = gitlab(&server).probe().await.unwrap();
    assert_eq!(probe.unavailable, Some(Unavailable::NotAdmin));
}

#[tokio::test]
async fn gitlab_creates_an_external_account_with_a_random_password_and_its_token() {
    let server = MockServer::start().await;
    // First lookup: free; after the creation: found and marked.
    Mock::given(method("GET"))
        .and(path("/api/v4/users"))
        .and(query_param("username", "root-gitoodo"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
        .up_to_n_times(1)
        .with_priority(1)
        .mount(&server)
        .await;
    reply(
        &server,
        "GET",
        "/api/v4/users",
        200,
        json!([{"id": 42, "username": "root-gitoodo"}]),
    )
    .await;
    reply(
        &server,
        "GET",
        "/api/v4/users/42",
        200,
        json!({"id": 42, "note": MARKER_NOTE}),
    )
    .await;
    Mock::given(method("POST"))
        .and(path("/api/v4/users"))
        .and(body_partial_json(json!({
            "username": "root-gitoodo",
            "email": "root+gitoodo@example.org",
            "force_random_password": true,
            "skip_confirmation": true,
            "external": true,
            "note": MARKER_NOTE,
        })))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({"id": 42})))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/v4/users/42/personal_access_tokens"))
        .and(body_partial_json(
            json!({"name": "gitoodo-1", "scopes": ["api"]}),
        ))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({"token": "glpat-worker"})))
        .expect(1)
        .mount(&server)
        .await;
    let p = gitlab(&server);
    assert!(
        p.ensure_user("root-gitoodo", "root+gitoodo@example.org")
            .await
            .unwrap()
    );
    let token = p.create_token("root-gitoodo", "gitoodo-1").await.unwrap();
    assert_eq!(token.expose(), "glpat-worker");
    let requests = server.received_requests().await.unwrap();
    let created = bodies(&requests, "POST", "/api/v4/users");
    assert!(created[0].get("password").is_none());
    let token_body = bodies(&requests, "POST", "/api/v4/users/42/personal_access_tokens");
    assert!(token_body[0]["expires_at"].as_str().unwrap().len() == 10);
}

#[tokio::test]
async fn gitlab_access_uses_maintainer_only_where_the_protected_branch_needs_it() {
    let server = MockServer::start().await;
    reply(
        &server,
        "GET",
        "/api/v4/users",
        200,
        json!([{"id": 42, "username": "w"}]),
    )
    .await;
    reply(&server, "GET", "/api/v4/users/42", 200, json!({"id": 42})).await;
    // grp/app: maintainers only; grp/api: developers may merge; grp/old: already Maintainer.
    for (project, levels) in [
        ("grp/app", json!([{"access_level": 40}])),
        ("grp/api", json!([{"access_level": 30}])),
        ("grp/old", json!([{"access_level": 40}])),
    ] {
        reply(
            &server,
            "GET",
            &format!("/api/v4/projects/{}", project.replace('/', "%2F")),
            200,
            json!({"default_branch": "main"}),
        )
        .await;
        reply(
            &server,
            "GET",
            &format!(
                "/api/v4/projects/{}/protected_branches/main",
                project.replace('/', "%2F")
            ),
            200,
            json!({"merge_access_levels": levels}),
        )
        .await;
    }
    reply(
        &server,
        "GET",
        "/api/v4/projects/grp%2Fold/members/all/42",
        200,
        json!({"access_level": 40}),
    )
    .await;
    for project in ["grp%2Fapp", "grp%2Fapi"] {
        reply(
            &server,
            "GET",
            &format!("/api/v4/projects/{project}/members/all/42"),
            404,
            json!({}),
        )
        .await;
        reply(
            &server,
            "GET",
            &format!("/api/v4/projects/{project}/members/42"),
            404,
            json!({}),
        )
        .await;
    }
    Mock::given(method("POST"))
        .and(path("/api/v4/projects/grp%2Fapp/members"))
        .and(body_partial_json(
            json!({"user_id": 42, "access_level": 40}),
        ))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({})))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/v4/projects/grp%2Fapi/members"))
        .and(body_partial_json(
            json!({"user_id": 42, "access_level": 30}),
        ))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({})))
        .expect(1)
        .mount(&server)
        .await;
    let repos = ["grp/app".to_owned(), "grp/api".into(), "grp/old".into()];
    let out = gitlab(&server).grant_all(&repos, "w").await;
    let got: Vec<(RepoStatus, Option<&str>)> = out
        .iter()
        .map(|r| (r.status, r.detail.as_deref()))
        .collect();
    assert_eq!(
        got,
        [
            (RepoStatus::Done, Some("maintainer")),
            (RepoStatus::Done, Some("developer")),
            (RepoStatus::Unchanged, Some("maintainer")),
        ]
    );
}

#[tokio::test]
async fn github_invites_with_the_own_token_and_accepts_with_the_worker_token() {
    let server = MockServer::start().await;
    let base = format!("{}/api/v3", server.uri());
    reply(
        &server,
        "GET",
        "/api/v3/repos/me/app/collaborators/w/permission",
        200,
        json!({"permission": "read"}),
    )
    .await;
    Mock::given(method("PUT"))
        .and(path("/api/v3/repos/me/app/collaborators/w"))
        .and(header("authorization", "Bearer own-token"))
        .and(body_partial_json(json!({"permission": "push"})))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({"id": 5})))
        .expect(1)
        .mount(&server)
        .await;
    let own = provisioner(ForgeKind::GitHub, &base, "own-token");
    let out = own.grant_all(&["me/app".to_owned()], "w").await;
    assert_eq!(
        (out[0].status, out[0].detail.as_deref()),
        (RepoStatus::Done, Some("invited"))
    );
    // GitHub has no API to create accounts: nothing is attempted.
    assert!(own.ensure_user("w", "w@example.org").await.is_err());

    Mock::given(method("GET"))
        .and(path("/api/v3/user/repository_invitations"))
        .and(header("authorization", "Bearer worker-token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {"id": 5, "repository": {"full_name": "me/app"}},
            {"id": 6, "repository": {"full_name": "stranger/other"}},
        ])))
        .mount(&server)
        .await;
    Mock::given(method("PATCH"))
        .and(path("/api/v3/user/repository_invitations/5"))
        .and(header("authorization", "Bearer worker-token"))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&server)
        .await;
    let accepted = accept_invitations(&base, "worker-token", &["me/app".to_owned()])
        .await
        .unwrap();
    assert_eq!(accepted, ["me/app"]);
}

// --- Temporary admin token from the user's password (Forgejo/Gitea) ---

const PASSWORD: &str = "correct horse battery staple";

fn sign_in(server: &MockServer, otp: Option<&str>) -> PasswordSignIn {
    PasswordSignIn::new(
        &server.uri(),
        "alice",
        Secret::new(PASSWORD),
        otp.map(Secret::new),
    )
}

fn basic(password: &str) -> String {
    use base64::Engine as _;
    format!(
        "Basic {}",
        base64::engine::general_purpose::STANDARD.encode(format!("alice:{password}"))
    )
}

/// Every request's headers and body as one text, to prove no secret travels where it must not.
fn no_secret_in(text: &str) {
    assert!(!text.contains(PASSWORD), "{text}");
    assert!(!text.contains("temp-admin-token"), "{text}");
    assert!(!text.contains("123456"), "{text}");
}

#[tokio::test]
async fn password_issues_a_temporary_admin_token_that_does_the_setup_and_is_deleted() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/v1/users/alice/tokens"))
        .and(header("authorization", basic(PASSWORD).as_str()))
        .and(body_partial_json(json!({
            "name": "gitoodo-setup-1",
            "scopes": ["write:admin", "write:repository", "write:user"],
        })))
        .respond_with(ResponseTemplate::new(201).set_body_json(
            json!({"id": 77, "name": "gitoodo-setup-1", "sha1": "temp-admin-token"}),
        ))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .and(path("/api/v1/users/alice/tokens/77"))
        .and(header("authorization", basic(PASSWORD).as_str()))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&server)
        .await;
    // The setup itself runs with the temporary token, never with the password.
    reply(
        &server,
        "GET",
        "/api/v1/users/alice-gitoodo",
        404,
        json!({}),
    )
    .await;
    Mock::given(method("POST"))
        .and(path("/api/v1/admin/users"))
        .and(header("authorization", "token temp-admin-token"))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({"id": 9})))
        .expect(1)
        .mount(&server)
        .await;

    let base = server.uri();
    let done = sign_in(&server, None)
        .with_temporary_token("gitoodo-setup-1", |token| async move {
            Provisioner::new(ForgeKind::Gitea, &base, token.expose())
                .unwrap()
                .with_retry(RetryPolicy::none())
                .ensure_user("alice-gitoodo", "alice+gitoodo@example.org")
                .await
        })
        .await
        .unwrap();
    assert!(done.value.unwrap());
    assert!(done.left.is_none());
    // Order: issue, work, delete.
    let requests = server.received_requests().await.unwrap();
    let order: Vec<String> = requests
        .iter()
        .map(|r| format!("{} {}", r.method, r.url.path()))
        .collect();
    assert_eq!(order.first().unwrap(), "POST /api/v1/users/alice/tokens");
    assert_eq!(
        order.last().unwrap(),
        "DELETE /api/v1/users/alice/tokens/77"
    );
}

#[tokio::test]
async fn the_temporary_token_is_deleted_when_the_setup_fails() {
    let server = MockServer::start().await;
    reply(
        &server,
        "POST",
        "/api/v1/users/alice/tokens",
        201,
        json!({"id": 5, "sha1": "temp-admin-token"}),
    )
    .await;
    Mock::given(method("DELETE"))
        .and(path("/api/v1/users/alice/tokens/5"))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&server)
        .await;
    reply(
        &server,
        "GET",
        "/api/v1/users/alice-gitoodo",
        500,
        json!({"message": "boom"}),
    )
    .await;
    let base = server.uri();
    let done = sign_in(&server, None)
        .with_temporary_token("gitoodo-setup-2", |token| async move {
            Provisioner::new(ForgeKind::Gitea, &base, token.expose())
                .unwrap()
                .with_retry(RetryPolicy::none())
                .ensure_user("alice-gitoodo", "alice+gitoodo@example.org")
                .await
        })
        .await
        .unwrap();
    let err = done.value.unwrap_err();
    no_secret_in(&err.to_string());
    assert!(done.left.is_none());
}

#[tokio::test]
async fn a_token_that_cannot_be_deleted_is_named_not_hidden() {
    let server = MockServer::start().await;
    reply(
        &server,
        "POST",
        "/api/v1/users/alice/tokens",
        201,
        json!({"id": 5, "sha1": "temp-admin-token"}),
    )
    .await;
    reply(
        &server,
        "DELETE",
        "/api/v1/users/alice/tokens/5",
        401,
        json!({"message": "invalid provided OTP"}),
    )
    .await;
    let done = sign_in(&server, Some("123456"))
        .with_temporary_token("gitoodo-setup-3", |_| async { 42 })
        .await
        .unwrap();
    assert_eq!(done.value, 42);
    assert_eq!(done.left.as_deref(), Some("gitoodo-setup-3"));
}

#[tokio::test]
async fn two_factor_asks_for_the_code_and_sends_it_under_both_header_names() {
    let server = MockServer::start().await;
    // Without a code the forge refuses with its OTP message.
    Mock::given(method("POST"))
        .and(path("/api/v1/users/alice/tokens"))
        .and(header("x-forgejo-otp", "123456"))
        .and(header("x-gitea-otp", "123456"))
        .respond_with(
            ResponseTemplate::new(201).set_body_json(json!({"id": 3, "sha1": "temp-admin-token"})),
        )
        .with_priority(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/v1/users/alice/tokens"))
        .respond_with(
            ResponseTemplate::new(401).set_body_json(json!({"message": "invalid provided OTP"})),
        )
        .with_priority(5)
        .mount(&server)
        .await;
    reply(
        &server,
        "DELETE",
        "/api/v1/users/alice/tokens/3",
        204,
        json!({}),
    )
    .await;

    let err = sign_in(&server, None)
        .create_token("gitoodo-setup-4")
        .await
        .err()
        .unwrap();
    assert!(matches!(err, ElevationError::OtpRequired), "{err}");
    let err = sign_in(&server, Some("000000"))
        .create_token("gitoodo-setup-4")
        .await
        .err()
        .unwrap();
    assert!(matches!(err, ElevationError::OtpInvalid), "{err}");
    no_secret_in(&err.to_string());
    let ran = sign_in(&server, Some("123456"))
        .with_temporary_token("gitoodo-setup-4", |token| async move {
            token.expose() == "temp-admin-token"
        })
        .await
        .unwrap();
    assert!(ran.value);
    assert!(ran.left.is_none());
}

#[tokio::test]
async fn a_wrong_password_or_blocked_sign_in_runs_nothing_and_leaks_nothing() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/v1/users/alice/tokens"))
        .respond_with(
            ResponseTemplate::new(401)
                .set_body_json(json!({"message": "user's password is invalid"})),
        )
        .mount(&server)
        .await;
    let mut ran = false;
    let err = sign_in(&server, None)
        .with_temporary_token("gitoodo-setup-5", |_| {
            ran = true;
            async {}
        })
        .await
        .err()
        .unwrap();
    assert!(!ran);
    assert!(matches!(err, ElevationError::WrongPassword), "{err}");
    no_secret_in(&format!("{err} {err:?}"));
    let requests = server.received_requests().await.unwrap();
    assert!(requests.iter().all(|r| r.method.as_str() == "POST"));

    let server = MockServer::start().await;
    reply(
        &server,
        "POST",
        "/api/v1/users/alice/tokens",
        401,
        json!({"message": "Basic authorization is not allowed while having security keys enrolled"}),
    )
    .await;
    let err = sign_in(&server, None)
        .create_token("gitoodo-setup-6")
        .await
        .err()
        .unwrap();
    assert!(matches!(err, ElevationError::PasswordBlocked), "{err}");

    // A forge that echoes the request in its refusal does not get the password into the error.
    let server = MockServer::start().await;
    reply(
        &server,
        "POST",
        "/api/v1/users/alice/tokens",
        422,
        json!({"message": format!("bad request for alice:{PASSWORD} code 123456")}),
    )
    .await;
    let err = sign_in(&server, Some("123456"))
        .create_token("gitoodo-setup-7")
        .await
        .err()
        .unwrap();
    assert!(matches!(err, ElevationError::Forge(_)), "{err}");
    no_secret_in(&format!("{err} {err:?}"));
}
