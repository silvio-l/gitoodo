//! The webhook URL as a secret, and its place in the keychain.

use super::ChatError;
use crate::secrets::{SecretStore, Token};
use std::fmt;

/// Keychain account under the `gitoodo` service that holds the webhook URL.
pub const WEBHOOK_KEY: &str = "chat-webhook";

/// A validated `http(s)` webhook address. Debug is redacted; the value is registered with the
/// log redaction on creation.
#[derive(Clone, PartialEq, Eq)]
pub struct WebhookUrl(Token);

impl WebhookUrl {
    /// # Errors
    /// `Invalid` unless the value is an `http` or `https` URL with a host.
    pub fn parse(value: &str) -> Result<Self, ChatError> {
        let value = value.trim();
        let ok = ::url::Url::parse(value)
            .is_ok_and(|u| matches!(u.scheme(), "http" | "https") && u.host_str().is_some());
        if !ok {
            return Err(ChatError::Invalid);
        }
        Ok(Self(Token::new(value)))
    }

    /// The raw URL. Use only to build the request; never log or store it.
    #[must_use]
    pub fn expose(&self) -> &str {
        self.0.expose()
    }

    /// Host (and port) for log lines.
    #[must_use]
    pub fn host(&self) -> String {
        crate::logging::host_of(self.expose())
    }
}

impl fmt::Debug for WebhookUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("WebhookUrl(***)")
    }
}

/// Reads the stored webhook; `None` when none is configured.
///
/// # Errors
/// `Keychain` when the keychain cannot be read, `Invalid` for a damaged entry.
pub fn load_webhook(store: &dyn SecretStore) -> Result<Option<WebhookUrl>, ChatError> {
    match store.get(WEBHOOK_KEY).map_err(|_| ChatError::Keychain)? {
        Some(token) => WebhookUrl::parse(token.expose()).map(Some),
        None => Ok(None),
    }
}

/// Validates and stores the webhook.
///
/// # Errors
/// `Invalid` for a bad URL, `Keychain` when it cannot be written.
pub fn save_webhook(store: &dyn SecretStore, value: &str) -> Result<(), ChatError> {
    let url = WebhookUrl::parse(value)?;
    store
        .set(WEBHOOK_KEY, &url.0)
        .map_err(|_| ChatError::Keychain)
}

/// Removes the stored webhook.
///
/// # Errors
/// `Keychain` when the keychain cannot be written.
pub fn clear_webhook(store: &dyn SecretStore) -> Result<(), ChatError> {
    store.delete(WEBHOOK_KEY).map_err(|_| ChatError::Keychain)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secrets::MemoryStore;

    #[test]
    fn only_http_urls_with_host_are_accepted() {
        assert!(WebhookUrl::parse("https://hooks.slack.test/T/B/x").is_ok());
        assert!(WebhookUrl::parse("  http://chat.test:8080/hook  ").is_ok());
        for bad in [
            "",
            "nonsense",
            "ftp://h/x",
            "file:///etc/passwd",
            "https://",
        ] {
            assert_eq!(WebhookUrl::parse(bad), Err(ChatError::Invalid), "{bad}");
        }
    }

    #[test]
    fn debug_never_shows_the_url() {
        let url = WebhookUrl::parse("https://hooks.test/SECRETPART").unwrap();
        assert!(!format!("{url:?}").contains("SECRETPART"));
        assert!(!format!("{:?}", Some(&url)).contains("SECRETPART"));
    }

    #[test]
    fn keychain_roundtrip_uses_the_secret_store() {
        let store = MemoryStore::new();
        assert!(load_webhook(&store).unwrap().is_none());
        save_webhook(&store, "https://hooks.test/abc").unwrap();
        assert_eq!(
            load_webhook(&store).unwrap().unwrap().expose(),
            "https://hooks.test/abc"
        );
        assert_eq!(save_webhook(&store, "bad"), Err(ChatError::Invalid));
        clear_webhook(&store).unwrap();
        assert!(load_webhook(&store).unwrap().is_none());
    }
}
