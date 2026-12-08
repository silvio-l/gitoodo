//! Forge requests follow redirects only within the configured origin: a redirect to another
//! host (here: a second mock server on another port) is refused with `ForgeError::Redirected`,
//! and the token never reaches that host, for GitLab (`PRIVATE-TOKEN`), GitHub and Gitea
//! (`Authorization`).

#![expect(
    clippy::unwrap_used,
    reason = "test helpers outside #[test] functions are not covered by clippy.toml"
)]

use gitoodo_core::forge::gitea::GiteaAdapter;
use gitoodo_core::forge::github::GithubAdapter;
use gitoodo_core::forge::gitlab::GitLabAdapter;
use gitoodo_core::forge::{ForgeAdapter, ForgeError};
use serde_json::json;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const TOKEN: &str = "s3cr3t-redirect-token";

/// The user path each adapter reads first, below the server root.
const GITLAB_USER: &str = "/api/v4/user";
const GITHUB_USER: &str = "/api/v3/user";
const GITEA_USER: &str = "/api/v1/user";

fn user_body() -> serde_json::Value {
    json!({"login": "s", "username": "s", "id": 1})
}

/// `forge` answers `user_path` with a redirect to the same path on `other`; the target URL
/// carries the token in its query, so a leak into the error text would show.
async fn redirect_to(forge: &MockServer, other: &MockServer, user_path: &str) {
    let location = format!("{}{user_path}?private_token={TOKEN}", other.uri());
    Mock::given(method("GET"))
        .and(path(user_path))
        .respond_with(ResponseTemplate::new(302).insert_header("location", location.as_str()))
        .mount(forge)
        .await;
    Mock::given(method("GET"))
        .and(path(user_path))
        .respond_with(ResponseTemplate::new(200).set_body_json(user_body()))
        .mount(other)
        .await;
}

async fn assert_refused(adapter: &dyn ForgeAdapter, other: &MockServer) {
    let err = adapter.current_user().await.unwrap_err();
    assert!(matches!(err, ForgeError::Redirected), "{err:?}");
    assert_eq!(err.category(), "redirected");
    let text = format!("{err} {err:?}");
    assert!(!text.contains(TOKEN), "error leaked the token: {text}");
    assert!(
        !text.contains(&other.uri()),
        "error names the target: {text}"
    );
    let received = other.received_requests().await.unwrap();
    assert!(
        received.is_empty(),
        "the other host was contacted: {received:?}"
    );
}

#[tokio::test]
async fn gitlab_token_never_follows_a_redirect_to_another_host() {
    let (forge, other) = (MockServer::start().await, MockServer::start().await);
    redirect_to(&forge, &other, GITLAB_USER).await;
    let adapter = GitLabAdapter::new(&forge.uri(), TOKEN).unwrap();
    assert_refused(&adapter, &other).await;
}

#[tokio::test]
async fn github_token_never_follows_a_redirect_to_another_host() {
    let (forge, other) = (MockServer::start().await, MockServer::start().await);
    redirect_to(&forge, &other, GITHUB_USER).await;
    let adapter = GithubAdapter::new(&forge.uri(), TOKEN).unwrap();
    assert_refused(&adapter, &other).await;
}

#[tokio::test]
async fn gitea_token_never_follows_a_redirect_to_another_host() {
    let (forge, other) = (MockServer::start().await, MockServer::start().await);
    redirect_to(&forge, &other, GITEA_USER).await;
    let adapter = GiteaAdapter::new(&forge.uri(), TOKEN).unwrap();
    assert_refused(&adapter, &other).await;
}

/// A redirect inside the configured origin (a moved path) is still followed, token included.
#[tokio::test]
async fn a_redirect_within_the_origin_is_followed_with_the_token() {
    let forge = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(GITLAB_USER))
        .respond_with(ResponseTemplate::new(301).insert_header("location", "/moved/api/v4/user"))
        .mount(&forge)
        .await;
    Mock::given(method("GET"))
        .and(path("/moved/api/v4/user"))
        .and(wiremock::matchers::header("private-token", TOKEN))
        .respond_with(ResponseTemplate::new(200).set_body_json(user_body()))
        .mount(&forge)
        .await;
    let adapter = GitLabAdapter::new(&forge.uri(), TOKEN).unwrap();
    assert_eq!(adapter.current_user().await.unwrap().login, "s");
}
