//! Contract of the OAuth usage endpoint against a mock with a response of the recorded shape
//! (no real token): request headers, parsing, 429 with Retry-After, rejected token.

#![expect(
    clippy::unwrap_used,
    reason = "test helpers outside #[test] functions are not covered by clippy.toml"
)]

use gitoodo_core::claude_oauth::{
    AccessToken, FetchError, OAuthUsageClient, TokenSource, UsageSource,
};
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const RECORDED: &str = r#"{
  "five_hour": {"utilization": 37.0, "resets_at": "2025-11-04T04:59:59.943648+00:00"},
  "seven_day": {"utilization": 26.0, "resets_at": "2025-11-06T03:59:59.943679+00:00"},
  "seven_day_oauth_apps": null,
  "seven_day_opus": {"utilization": 0.0, "resets_at": null},
  "seven_day_sonnet": {"utilization": 1.0, "resets_at": "2025-11-06T03:59:59.943679+00:00"},
  "iguana_necktie": null,
  "extra_usage": {"is_enabled": false, "monthly_limit": null, "used_credits": null, "utilization": null}
}"#;

struct FakeToken;

impl TokenSource for FakeToken {
    fn token(&self, _now_ms: i64) -> Result<AccessToken, FetchError> {
        Ok(AccessToken::new("test-token"))
    }
}

async fn client(server: &MockServer) -> OAuthUsageClient<FakeToken> {
    OAuthUsageClient::new(format!("{}/api/oauth/usage", server.uri()), FakeToken).unwrap()
}

#[tokio::test]
async fn sends_bearer_and_beta_header_and_parses_the_recorded_shape() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/oauth/usage"))
        .and(header("authorization", "Bearer test-token"))
        .and(header("anthropic-beta", "oauth-2025-04-20"))
        .and(header(
            "user-agent",
            format!("gitoodo/{}", gitoodo_core::version()).as_str(),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_raw(RECORDED, "application/json"))
        .expect(1)
        .mount(&server)
        .await;
    let snap = client(&server).await.fetch(0).await.unwrap();
    assert_eq!(snap.five_hour.unwrap().percent, 37);
    assert_eq!(snap.seven_day.unwrap().percent, 26);
    assert_eq!(snap.models.len(), 2);
}

#[tokio::test]
async fn rate_limit_carries_retry_after() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(429).insert_header("Retry-After", "120"))
        .mount(&server)
        .await;
    let err = client(&server).await.fetch(0).await.unwrap_err();
    assert_eq!(
        err,
        FetchError::RateLimited {
            retry_after: Some(120)
        }
    );
    assert_eq!(err.retry_after(), Some(120));
}

#[tokio::test]
async fn failures_map_without_leaking_the_token() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(401))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(500))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200).set_body_string("{\"unrelated\":1}"))
        .mount(&server)
        .await;
    let c = client(&server).await;
    assert!(matches!(c.fetch(0).await, Err(FetchError::NoToken(_))));
    let e = c.fetch(0).await.unwrap_err();
    assert_eq!(e, FetchError::Failed("HTTP 500".into()));
    let e = c.fetch(0).await.unwrap_err();
    assert!(matches!(e, FetchError::Failed(_)));
    assert!(!e.to_string().contains("test-token"));
}
