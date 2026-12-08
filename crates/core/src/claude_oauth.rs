//! Reads Claude's usage windows from the OAuth usage endpoint (spec 7.7, source 2), for the times
//! no session runs and so no statusLine report arrives.
//!
//! The access token is Claude Code's own: macOS keychain entry "Claude Code-credentials" under the
//! user's name, on other systems `~/.claude/.credentials.json` (both named after
//! `CLAUDE_CONFIG_DIR` when that is set, as Claude Code names them). It is only read, never written or refreshed, lives in
//! memory only (wiped on drop) and never appears in logs or error texts. Nothing leaves this
//! module but a [`Snapshot`], and [`LiveLogin`] for worker machines: the access token,
//! when it ends and its account, never the refresh token or other parts of the store.

use std::fmt;
use std::time::Duration;

use async_trait::async_trait;
use serde::Deserialize;
use zeroize::Zeroizing;

use crate::orchestration::dispatch::usage::{Snapshot, parse_oauth_usage};

pub const USAGE_URL: &str = "https://api.anthropic.com/api/oauth/usage";
const BETA_HEADER: &str = "oauth-2025-04-20";
const KEYCHAIN_SERVICE: &str = "Claude Code-credentials";
const TIMEOUT: Duration = Duration::from_secs(15);
/// Largest reply read; the real one is below 1 KiB.
const MAX_BODY: usize = 256 * 1024;

/// Why a fetch gave nothing. Texts never contain a token.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FetchError {
    /// No login found, or its token is expired or rejected: nothing to retry until the user logs in.
    #[error("no usable Claude login: {0}")]
    NoToken(&'static str),
    /// HTTP 429 (or 503) with the server's wait in seconds when it named one.
    #[error("usage endpoint asked to wait")]
    RateLimited { retry_after: Option<i64> },
    #[error("usage fetch failed: {0}")]
    Failed(String),
}

impl FetchError {
    /// Seconds the server asked to wait, for the poll scheduler.
    #[must_use]
    pub const fn retry_after(&self) -> Option<i64> {
        match self {
            Self::RateLimited { retry_after } => *retry_after,
            _ => None,
        }
    }

    /// The server refused a token that had not expired yet (HTTP 401/403): the login itself no
    /// longer works, which only signing in again ends (#994). An expired access token is not
    /// that; Claude Code renews it when a session starts.
    #[must_use]
    pub fn rejected(&self) -> bool {
        matches!(self, Self::NoToken(reason) if *reason == TOKEN_REJECTED)
    }

    /// The access token read has ended. Claude Code renews it itself (when a session starts or
    /// `claude auth status` runs), so this alone does not mean nobody is signed in (#1912).
    #[must_use]
    pub fn expired(&self) -> bool {
        matches!(self, Self::NoToken(reason) if *reason == TOKEN_EXPIRED)
    }
}

/// Reason of [`FetchError::NoToken`] for an access token past its `expiresAt`.
const TOKEN_EXPIRED: &str = "token expired";

/// Reason of [`FetchError::NoToken`] for a token the server refused.
const TOKEN_REJECTED: &str = "token rejected";

/// An OAuth access token. Debug is redacted.
pub struct AccessToken(Zeroizing<String>);

impl AccessToken {
    /// Wraps the token and registers it with the log redaction, so it never reaches a log line
    /// even inside an error text (#749).
    #[must_use]
    pub fn new(value: impl Into<String>) -> Self {
        let value = Zeroizing::new(value.into());
        crate::logging::register_secret(&value);
        Self(value)
    }
}

impl AccessToken {
    /// The raw value, only to hand it to Claude Code on a worker machine.
    #[must_use]
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for AccessToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("AccessToken(***)")
    }
}

/// Where the access token comes from (blocking, quick).
pub trait TokenSource: Send + Sync {
    /// # Errors
    /// No login, unreadable credentials or an expired token.
    fn token(&self, now_ms: i64) -> Result<AccessToken, FetchError>;
}

#[derive(Deserialize)]
struct Credentials {
    #[serde(rename = "claudeAiOauth")]
    oauth: Option<OauthPart>,
}

#[derive(Deserialize)]
struct OauthPart {
    #[serde(rename = "accessToken")]
    access_token: Option<String>,
    #[serde(rename = "expiresAt")]
    expires_at: Option<i64>,
    #[serde(rename = "accountUuid")]
    account_uuid: Option<String>,
    #[serde(rename = "organizationUuid")]
    organization_uuid: Option<String>,
}

/// This computer's live Claude Code login as worker machines get it: the access token,
/// when it ends and the account's fingerprint (`agent::login`). The refresh token is never read
/// into it: only Claude Code here renews the login. Debug is redacted.
#[derive(Debug)]
pub struct LiveLogin {
    pub token: AccessToken,
    /// `expiresAt` in milliseconds since the epoch; `None` when the store names none.
    pub expires_at_ms: Option<i64>,
    /// The account (`agent::login::claude_account`); `None` when the store names none.
    pub fingerprint: Option<String>,
}

/// The live login in Claude's credentials JSON, expired or not.
///
/// # Errors
/// Broken JSON, or no subscription login with an access token.
pub fn live_login_from(json: &str) -> Result<LiveLogin, FetchError> {
    let creds: Credentials =
        serde_json::from_str(json).map_err(|_| FetchError::NoToken("credentials unreadable"))?;
    let part = creds
        .oauth
        .ok_or(FetchError::NoToken("not logged in with a subscription"))?;
    let token = part
        .access_token
        .filter(|t| !t.is_empty())
        .ok_or(FetchError::NoToken("no access token"))?;
    let fingerprint = part.account_uuid.as_deref().and_then(|account| {
        crate::agent::login::claude_account(
            account,
            part.organization_uuid.as_deref().unwrap_or(""),
        )
    });
    Ok(LiveLogin {
        token: AccessToken::new(token),
        expires_at_ms: part.expires_at,
        fingerprint,
    })
}

/// Reads this computer's live Claude Code login from Claude Code's own store (read only).
///
/// # Errors
/// No login, or the store could not be read.
pub fn read_live_login() -> Result<LiveLogin, FetchError> {
    let json = Zeroizing::new(read_credentials()?);
    live_login_from(&json)
}

/// Picks the token out of Claude's credentials JSON; an expired one is an error, not refreshed.
///
/// # Errors
/// Broken JSON, no token, or `expiresAt` in the past.
pub fn token_from_credentials(json: &str, now_ms: i64) -> Result<AccessToken, FetchError> {
    let creds: Credentials =
        serde_json::from_str(json).map_err(|_| FetchError::NoToken("credentials unreadable"))?;
    let part = creds
        .oauth
        .ok_or(FetchError::NoToken("not logged in with a subscription"))?;
    let token = part
        .access_token
        .filter(|t| !t.is_empty())
        .ok_or(FetchError::NoToken("no access token"))?;
    if part.expires_at.is_some_and(|e| e <= now_ms) {
        return Err(FetchError::NoToken(TOKEN_EXPIRED));
    }
    Ok(AccessToken::new(token))
}

/// Claude Code's own credential store.
#[derive(Debug, Default, Clone, Copy)]
pub struct ClaudeCredentials;

impl TokenSource for ClaudeCredentials {
    fn token(&self, now_ms: i64) -> Result<AccessToken, FetchError> {
        let json = Zeroizing::new(read_credentials()?);
        token_from_credentials(&json, now_ms)
    }
}

#[cfg(target_os = "macos")]
fn read_credentials() -> Result<String, FetchError> {
    // Claude Code keeps its login under the user's name as the account and renews only that
    // item (#1912). Asked without the account, the keychain may answer with another item of the
    // same service (an older or foreign copy) whose token ended long ago. Only a machine whose
    // user name Claude Code would not take asks for any item.
    read_keychain(
        crate::agent::claude_store::keychain_account().as_deref(),
        &keychain_service(config_dir().as_deref()),
    )
}

/// `CLAUDE_CONFIG_DIR` when set: Claude Code then keeps its login in a store named after it.
fn config_dir() -> Option<String> {
    std::env::var("CLAUDE_CONFIG_DIR")
        .ok()
        .filter(|d| !d.is_empty())
}

/// Claude Code's keychain service: its plain name, or with `CLAUDE_CONFIG_DIR` set the one
/// named after that folder (as `agent::claude_store` names its own).
#[cfg_attr(
    all(not(target_os = "macos"), not(test)),
    expect(
        dead_code,
        reason = "only the macOS keychain read and the tests use it"
    )
)]
fn keychain_service(config_dir: Option<&str>) -> String {
    config_dir.map_or_else(
        || KEYCHAIN_SERVICE.to_owned(),
        crate::agent::claude_store::service_for,
    )
}

#[cfg(target_os = "macos")]
fn read_keychain(account: Option<&str>, service: &str) -> Result<String, FetchError> {
    // Read-only through the system tool, which carries Claude's own access to the item.
    let mut command = std::process::Command::new("/usr/bin/security");
    command.arg("find-generic-password");
    if let Some(account) = account {
        command.args(["-a", account]);
    }
    let out = command
        .args(["-s", service, "-w"])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .map_err(|_| FetchError::NoToken("keychain not readable"))?;
    if !out.status.success() {
        return Err(FetchError::NoToken("no Claude login in the keychain"));
    }
    String::from_utf8(out.stdout).map_err(|_| FetchError::NoToken("credentials unreadable"))
}

#[cfg(not(target_os = "macos"))]
fn read_credentials() -> Result<String, FetchError> {
    let dir = match config_dir() {
        Some(dir) => std::path::PathBuf::from(dir),
        None => std::path::Path::new(
            &std::env::var_os("HOME")
                .or_else(|| std::env::var_os("USERPROFILE"))
                .ok_or(FetchError::NoToken("no home folder"))?,
        )
        .join(".claude"),
    };
    let path = dir.join(".credentials.json");
    std::fs::read_to_string(path).map_err(|_| FetchError::NoToken("no Claude login found"))
}

/// A source of usage reports; a trait so the dispatcher's tests need no network.
#[async_trait]
pub trait UsageSource: Send + Sync {
    /// # Errors
    /// See [`FetchError`].
    async fn fetch(&self, now_ms: i64) -> Result<Snapshot, FetchError>;
}

/// The real endpoint.
pub struct OAuthUsageClient<T: TokenSource + 'static> {
    http: reqwest::Client,
    url: String,
    tokens: std::sync::Arc<T>,
}

/// Gitoodo names itself honestly (#759). The endpoint has a tight request budget; reliability
/// comes from the persisted last value, the backoff and honouring `Retry-After`, not from
/// posing as another client.
fn user_agent() -> String {
    format!("gitoodo/{}", crate::version())
}

impl<T: TokenSource + 'static> OAuthUsageClient<T> {
    /// # Errors
    /// The TLS backend cannot be initialised.
    pub fn new(url: impl Into<String>, tokens: T) -> Result<Self, FetchError> {
        let http = reqwest::Client::builder()
            .timeout(TIMEOUT)
            .user_agent(user_agent())
            .build()
            .map_err(|_| FetchError::Failed("http client".into()))?;
        Ok(Self {
            http,
            url: url.into(),
            tokens: std::sync::Arc::new(tokens),
        })
    }
}

/// `Retry-After` as seconds: a number or an HTTP date.
#[must_use]
pub fn parse_retry_after(value: &str, now: std::time::SystemTime) -> Option<i64> {
    let value = value.trim();
    if let Ok(secs) = value.parse::<i64>() {
        return Some(secs.max(0));
    }
    let date = httpdate::parse_http_date(value).ok()?;
    let wait = date.duration_since(now).map_or(0, |d| d.as_secs());
    i64::try_from(wait).ok()
}

#[async_trait]
impl<T: TokenSource + 'static> UsageSource for OAuthUsageClient<T> {
    async fn fetch(&self, now_ms: i64) -> Result<Snapshot, FetchError> {
        let tokens = self.tokens.clone();
        let token = tokio::task::spawn_blocking(move || tokens.token(now_ms))
            .await
            .map_err(|_| FetchError::Failed("token task".into()))??;
        let response = self
            .http
            .get(&self.url)
            .bearer_auth(&*token.0)
            .header("anthropic-beta", BETA_HEADER)
            .header("Accept", "application/json")
            .send()
            .await
            // The transport error text can echo the URL only, never the header.
            .map_err(|e| {
                FetchError::Failed(
                    if e.is_timeout() {
                        "timeout"
                    } else if e.is_connect() {
                        "connection failed"
                    } else {
                        "request failed"
                    }
                    .into(),
                )
            })?;
        let status = response.status();
        if status.as_u16() == 401 || status.as_u16() == 403 {
            return Err(FetchError::NoToken(TOKEN_REJECTED));
        }
        if status.as_u16() == 429 || status.as_u16() == 503 {
            let retry_after = response
                .headers()
                .get(reqwest::header::RETRY_AFTER)
                .and_then(|v| v.to_str().ok())
                .and_then(|v| parse_retry_after(v, std::time::SystemTime::now()));
            return Err(FetchError::RateLimited { retry_after });
        }
        if !status.is_success() {
            return Err(FetchError::Failed(format!("HTTP {}", status.as_u16())));
        }
        let body = response
            .bytes()
            .await
            .map_err(|_| FetchError::Failed("body unreadable".into()))?;
        if body.len() > MAX_BODY {
            return Err(FetchError::Failed("reply too large".into()));
        }
        let text =
            std::str::from_utf8(&body).map_err(|_| FetchError::Failed("reply not text".into()))?;
        parse_oauth_usage(text).ok_or_else(|| FetchError::Failed("reply without windows".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, SystemTime};

    /// #749: a Claude token read for the usage poll is scrubbed from every later log text.
    #[test]
    fn a_read_token_is_redacted_from_logs() {
        let json =
            r#"{"claudeAiOauth":{"accessToken":"opaque-claude-token-4f9a2c71","expiresAt":null}}"#;
        let _token = token_from_credentials(json, 0).unwrap();
        let text =
            crate::logging::redact::scrub("usage call failed for opaque-claude-token-4f9a2c71");
        assert!(!text.contains("opaque-claude-token-4f9a2c71"), "{text}");
    }

    #[test]
    fn credentials_table() {
        let now = 1_000_000;
        let cases: &[(&str, Result<(), &str>)] = &[
            (
                r#"{"claudeAiOauth":{"accessToken":"t","refreshToken":"r","expiresAt":2000000}}"#,
                Ok(()),
            ),
            (r#"{"claudeAiOauth":{"accessToken":"t"}}"#, Ok(())),
            (
                r#"{"claudeAiOauth":{"accessToken":"t","expiresAt":1000000}}"#,
                Err("token expired"),
            ),
            (
                r#"{"claudeAiOauth":{"accessToken":""}}"#,
                Err("no access token"),
            ),
            (r#"{"claudeAiOauth":{}}"#, Err("no access token")),
            (r#"{}"#, Err("not logged in with a subscription")),
            ("nope", Err("credentials unreadable")),
        ];
        for (json, expected) in cases {
            let got = token_from_credentials(json, now).map(|_| ());
            let want = expected.map_err(FetchError::NoToken);
            assert_eq!(
                got.map_err(|e| e.to_string()),
                want.map_err(|e| e.to_string()),
                "{json}"
            );
        }
    }

    /// #994: only a refused token counts as a login that needs signing in again.
    #[test]
    fn only_a_refused_token_is_a_dead_login() {
        assert!(FetchError::NoToken(TOKEN_REJECTED).rejected());
        for other in [
            FetchError::NoToken("token expired"),
            FetchError::NoToken("no Claude login found"),
            FetchError::RateLimited { retry_after: None },
            FetchError::Failed("HTTP 500".into()),
        ] {
            assert!(!other.rejected(), "{other}");
        }
    }

    /// #1912: an ended token is told apart from a refused one; Claude Code renews it itself.
    #[test]
    fn an_ended_token_is_not_a_refused_one() {
        let err = token_from_credentials(
            r#"{"claudeAiOauth":{"accessToken":"t","expiresAt":1000}}"#,
            2000,
        )
        .unwrap_err();
        assert!(err.expired());
        assert!(!err.rejected());
        assert!(!FetchError::NoToken(TOKEN_REJECTED).expired());
        assert!(!FetchError::NoToken("no Claude login found").expired());
    }

    /// #1912: the keychain item is the one Claude Code itself keeps, named after
    /// `CLAUDE_CONFIG_DIR` when that is set.
    #[test]
    fn the_keychain_service_follows_claude_config_dir() {
        assert_eq!(keychain_service(None), "Claude Code-credentials");
        let named = keychain_service(Some("/Users/someone/.claude-work"));
        assert_eq!(
            named,
            crate::agent::claude_store::service_for("/Users/someone/.claude-work")
        );
        assert!(named.starts_with("Claude Code-credentials-"), "{named}");
        assert_eq!(named.len(), "Claude Code-credentials-".len() + 8);
    }

    #[test]
    fn token_debug_and_errors_hide_the_secret() {
        let t = AccessToken::new("sk-ant-secret");
        assert!(!format!("{t:?}").contains("secret"));
        let e = token_from_credentials(
            r#"{"claudeAiOauth":{"accessToken":"sk-ant-secret","expiresAt":1}}"#,
            5,
        )
        .unwrap_err();
        assert!(!e.to_string().contains("secret"));
    }

    #[test]
    fn retry_after_seconds_and_date() {
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
        assert_eq!(parse_retry_after("120", now), Some(120));
        assert_eq!(parse_retry_after(" 7 ", now), Some(7));
        assert_eq!(parse_retry_after("-5", now), Some(0));
        let date = httpdate::fmt_http_date(now + Duration::from_secs(90));
        assert_eq!(parse_retry_after(&date, now), Some(90));
        let past = httpdate::fmt_http_date(now - Duration::from_secs(90));
        assert_eq!(parse_retry_after(&past, now), Some(0));
        assert_eq!(parse_retry_after("soon", now), None);
    }
}
