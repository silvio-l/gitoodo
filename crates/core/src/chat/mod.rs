//! Outgoing chat notification through a Slack, Teams or Matrix/generic webhook.
//!
//! The webhook URL is a secret (it authorizes posting): it lives only in the OS keychain, is
//! never part of the settings file, a log line or an error text, and the frontend only learns
//! whether one is configured. The rules for duplicates, offline gaps and rate limits are in
//! `docs/chat-notification.md`.

mod notifier;
mod payload;
mod send;
mod webhook;

pub use notifier::{
    ForwardNotice, Limits, Notifier, Outcome, addressee, digest_message, message_for,
    send_test_message,
};
pub use payload::{
    ChatTexts, DigestItem, MAX_DIGEST_ITEMS, MAX_HANDLE_CHARS, MAX_TEXT_CHARS, Message,
    clean_handle, format_payload, truncate,
};
pub use send::{send, send_test};
pub use webhook::{WEBHOOK_KEY, WebhookUrl, clear_webhook, load_webhook, save_webhook};

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Chat service the webhook belongs to; decides the payload shape.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChatKind {
    #[default]
    Slack,
    Teams,
    /// Matrix (for example through hookshot) and other generic `{text, html}` webhooks.
    Matrix,
}

/// Most entries of the login-to-handle mapping.
pub const MAX_HANDLES: usize = 200;

/// Chat settings kept in the settings file. The webhook URL is deliberately not part of it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ChatConfig {
    pub enabled: bool,
    pub kind: ChatKind,
    /// Send the question text as well; off by default because it may be confidential.
    pub include_text: bool,
    /// One digest a day instead of single messages (#706); off by default.
    pub digest: bool,
    /// Forge login to chat handle (#706), so a message mentions the person asked: a Slack
    /// member id, a Teams sign-in address or a Matrix user id. Not a secret.
    pub handles: BTreeMap<String, String>,
}

impl ChatConfig {
    /// Keeps only usable mappings: a valid login (without `@`, any case kept once) and a clean
    /// handle, at most [`MAX_HANDLES`].
    pub fn normalize(&mut self) {
        let mut seen = std::collections::BTreeSet::new();
        self.handles = std::mem::take(&mut self.handles)
            .into_iter()
            .filter_map(|(login, handle)| {
                let login = crate::forward::clean_login(&login)?;
                let handle = clean_handle(&handle)?;
                seen.insert(login.to_ascii_lowercase())
                    .then_some((login, handle))
            })
            .take(MAX_HANDLES)
            .collect();
    }

    /// The usable chat handle of `login` (any case), if one is mapped.
    #[must_use]
    pub fn handle_for(&self, login: &str) -> Option<String> {
        self.handles
            .iter()
            .find(|(l, _)| l.trim().trim_start_matches('@').eq_ignore_ascii_case(login))
            .and_then(|(_, h)| clean_handle(h))
    }
}

/// Why a chat operation failed. Texts are fixed per category and never contain the URL (the
/// transport error of the HTTP client would).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ChatError {
    #[error("the webhook URL must be a valid http:// or https:// address")]
    Invalid,
    #[error("no webhook is configured")]
    NotConfigured,
    #[error("the chat service could not be reached")]
    Unreachable,
    #[error("the chat service did not answer in time")]
    Timeout,
    #[error("the secure connection to the chat service failed")]
    Tls,
    #[error("the chat service answered with status {0}")]
    Status(u16),
    #[error("the keychain could not be used")]
    Keychain,
}

impl ChatError {
    /// Short stable name for log lines and the frontend.
    #[must_use]
    pub const fn category(&self) -> &'static str {
        match self {
            Self::Invalid => "invalid",
            Self::NotConfigured => "not_configured",
            Self::Unreachable => "unreachable",
            Self::Timeout => "timeout",
            Self::Tls => "tls",
            Self::Status(_) => "status",
            Self::Keychain => "keychain",
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn handle_mappings_are_cleaned_and_looked_up_in_any_case() {
        let mut config = super::ChatConfig::default();
        for (login, handle) in [
            ("@Maik", "U0MAIK"),
            ("maik", "U0OTHER"),
            ("eva", "two words"),
            ("bad login", "U1"),
        ] {
            config.handles.insert(login.into(), handle.into());
        }
        config.normalize();
        assert_eq!(config.handles.len(), 1);
        assert_eq!(config.handle_for("MAIK").as_deref(), Some("U0MAIK"));
        assert_eq!(config.handle_for("eva"), None);
    }
}
