//! The only place that talks to the chat service. One attempt, no retries; errors are reduced
//! to a category so the URL (part of the HTTP client's own error text) cannot leak.

use super::payload::{ChatTexts, Message, format_payload};
use super::{ChatError, ChatKind, WebhookUrl};
use std::time::Duration;

const TIMEOUT: Duration = Duration::from_secs(10);

fn client() -> Result<reqwest::Client, ChatError> {
    reqwest::Client::builder()
        .timeout(TIMEOUT)
        .redirect(reqwest::redirect::Policy::none())
        .user_agent(format!("Gitoodo/{}", crate::version()))
        .build()
        .map_err(|_| ChatError::Tls)
}

fn classify(error: &reqwest::Error) -> ChatError {
    if error.is_timeout() {
        ChatError::Timeout
    } else {
        ChatError::Unreachable
    }
}

/// Posts `msg` to the webhook once.
///
/// # Errors
/// A [`ChatError`] category; never contains the URL.
pub async fn send(
    url: &WebhookUrl,
    kind: ChatKind,
    msg: &Message,
    texts: &ChatTexts,
) -> Result<(), ChatError> {
    let response = client()?
        .post(url.expose())
        .header("content-type", "application/json")
        .body(format_payload(kind, msg, texts).to_string())
        .send()
        .await
        .map_err(|e| classify(&e))?;
    let status = response.status();
    if status.is_success() {
        Ok(())
    } else {
        Err(ChatError::Status(status.as_u16()))
    }
}

/// Sends the fixed test message.
///
/// # Errors
/// See [`send`].
pub async fn send_test(
    url: &WebhookUrl,
    kind: ChatKind,
    texts: &ChatTexts,
) -> Result<(), ChatError> {
    let msg = Message {
        title: texts.test_title.clone(),
        ..Message::default()
    };
    send(url, kind, &msg, texts).await
}
