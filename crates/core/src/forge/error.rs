//! Structured forge errors. Texts never contain the token: it is only ever held by
//! `http::Secret`, whose `Debug` is redacted, and never formatted into a message.

use std::time::Duration;

#[derive(Debug, thiserror::Error)]
pub enum ForgeError {
    /// 401: the token is invalid or expired.
    #[error("the token was rejected by the server (401)")]
    Unauthorized,
    /// 403: the token lacks a permission; the scope name is given where the forge reveals it.
    #[error("access denied (403){}", scope_hint(.missing_scope))]
    Forbidden { missing_scope: Option<String> },
    #[error("not found (404)")]
    NotFound,
    #[error("rate limited (429){}", retry_hint(.retry_after))]
    RateLimited { retry_after: Option<Duration> },
    /// Connection refused, DNS failure, timeout.
    #[error("the server is unreachable")]
    Unreachable,
    #[error("TLS error: the server certificate or handshake was rejected")]
    Tls,
    /// 5xx (and other unexpected statuses). `message` is the forge's own explanation from the
    /// body (`message`/`error`, capped, the token scrubbed out), empty when it gave none; it is
    /// not part of the display text, so logs keep the status only.
    #[error("server error ({status})")]
    Server { status: u16, message: String },
    /// 400/405/406/409/422: the forge understood the request and refused it (not mergeable, label
    /// unknown, branch missing …). Retrying cannot help. `message` is the forge's reason with
    /// the token scrubbed out.
    #[error("rejected by the server ({status}){}", reason_hint(.message))]
    Rejected { status: u16, message: String },
    #[error("unexpected response: {0}")]
    Decode(String),
    #[error("the server address is not a valid http(s) URL")]
    InvalidBaseUrl,
    /// The forge answered with a redirect to another origin (scheme, host or port). It is not
    /// followed, so the token never leaves the configured server; the target is not named.
    #[error("the forge redirected to another host; check the server URL")]
    Redirected,
}

impl ForgeError {
    /// A [`Self::Server`] without the forge's message.
    #[must_use]
    pub const fn server(status: u16) -> Self {
        Self::Server {
            status,
            message: String::new(),
        }
    }

    /// Stable snake_case category for logs.
    #[must_use]
    pub fn category(&self) -> &'static str {
        match self {
            Self::Unauthorized => "unauthorized",
            Self::Forbidden { .. } => "forbidden",
            Self::NotFound => "not_found",
            Self::RateLimited { .. } => "rate_limited",
            Self::Unreachable => "unreachable",
            Self::Tls => "tls",
            Self::Server { .. } => "server_error",
            Self::Rejected { .. } => "rejected",
            Self::Decode(_) => "decode",
            Self::InvalidBaseUrl => "invalid_url",
            Self::Redirected => "redirected",
        }
    }

    /// HTTP status behind the error, where there was a response.
    #[must_use]
    pub fn http_status(&self) -> Option<u16> {
        match self {
            Self::Unauthorized => Some(401),
            Self::Forbidden { .. } => Some(403),
            Self::NotFound => Some(404),
            Self::RateLimited { .. } => Some(429),
            Self::Server { status, .. } | Self::Rejected { status, .. } => Some(*status),
            _ => None,
        }
    }
}

fn scope_hint(scope: &Option<String>) -> String {
    scope
        .as_deref()
        .map(|s| format!(", missing scope: {s}"))
        .unwrap_or_default()
}

fn reason_hint(message: &str) -> String {
    if message.is_empty() {
        String::new()
    } else {
        format!(": {message}")
    }
}

fn retry_hint(after: &Option<Duration>) -> String {
    after
        .map(|d| format!(", retry after {} s", d.as_secs()))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn category_and_status_are_stable() {
        assert_eq!(ForgeError::Unauthorized.category(), "unauthorized");
        assert_eq!(ForgeError::Unauthorized.http_status(), Some(401));
        assert_eq!(
            ForgeError::Forbidden {
                missing_scope: None
            }
            .http_status(),
            Some(403)
        );
        assert_eq!(ForgeError::server(502).http_status(), Some(502));
        assert_eq!(ForgeError::Unreachable.http_status(), None);
        assert_eq!(ForgeError::Tls.category(), "tls");
        assert_eq!(ForgeError::Redirected.category(), "redirected");
        assert_eq!(ForgeError::Redirected.http_status(), None);
    }
}
