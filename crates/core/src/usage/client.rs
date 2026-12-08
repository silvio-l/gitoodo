//! The only place that talks to the Matomo server, and the Forgejo probe. One attempt each, no
//! retries here (the queue keeps hits for the next round); errors carry no URL or body.

use std::time::Duration;

const TIMEOUT: Duration = Duration::from_secs(15);

/// Why a request did not go through.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SendError {
    #[error("usage statistics: client could not be built")]
    Client,
    #[error("usage statistics: server unreachable")]
    Unreachable,
    #[error("usage statistics: server answered {0}")]
    Status(u16),
}

fn client() -> Result<reqwest::Client, SendError> {
    reqwest::Client::builder()
        .timeout(TIMEOUT)
        .redirect(reqwest::redirect::Policy::none())
        // No version or platform here; both travel as dimensions.
        .user_agent("Gitoodo")
        .build()
        .map_err(|_| SendError::Client)
}

/// Posts one bulk body (`payload::bulk_body`) to `endpoint`.
///
/// # Errors
/// [`SendError`]; never contains the URL.
pub async fn send(endpoint: &str, body: String) -> Result<(), SendError> {
    let response = client()?
        .post(endpoint)
        .header("content-type", "application/json")
        .body(body)
        .send()
        .await
        .map_err(|_| SendError::Unreachable)?;
    let status = response.status();
    if status.is_success() {
        Ok(())
    } else {
        Err(SendError::Status(status.as_u16()))
    }
}

/// Whether the Gitea-API server at `base_url` is Forgejo: Forgejo answers its own unauthenticated
/// version endpoint, Gitea does not. `None` when the server could not be asked.
pub async fn is_forgejo(base_url: &str) -> Option<bool> {
    let url = format!("{}/api/forgejo/v1/version", base_url.trim_end_matches('/'));
    let response = reqwest::Client::builder()
        .timeout(TIMEOUT)
        .redirect(reqwest::redirect::Policy::none())
        .user_agent(format!("Gitoodo/{}", crate::version()))
        .build()
        .ok()?
        .get(url)
        .send()
        .await
        .ok()?;
    let status = response.status();
    if status.is_success() {
        Some(true)
    } else if status.is_client_error() {
        Some(false)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::{body_string_contains, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    #[tokio::test]
    async fn posts_the_bulk_body() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/matomo.php"))
            .and(body_string_contains(r#"{"requests":["#))
            .respond_with(ResponseTemplate::new(200))
            .expect(1)
            .mount(&server)
            .await;
        let endpoint = format!("{}/matomo.php", server.uri());
        let body = super::super::payload::bulk_body(&["?idsite=1".to_owned()]);
        assert_eq!(send(&endpoint, body).await, Ok(()));
    }

    #[tokio::test]
    async fn a_server_error_is_reported_without_the_url() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(503))
            .mount(&server)
            .await;
        let err = send(&format!("{}/matomo.php", server.uri()), String::new())
            .await
            .unwrap_err();
        assert_eq!(err, SendError::Status(503));
        assert!(!err.to_string().contains("127.0.0.1"));
    }

    #[tokio::test]
    async fn tells_forgejo_from_gitea() {
        let forgejo = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/forgejo/v1/version"))
            .respond_with(ResponseTemplate::new(200).set_body_string(r#"{"version":"9"}"#))
            .mount(&forgejo)
            .await;
        assert_eq!(is_forgejo(&forgejo.uri()).await, Some(true));
        let gitea = MockServer::start().await;
        assert_eq!(is_forgejo(&gitea.uri()).await, Some(false));
    }
}
