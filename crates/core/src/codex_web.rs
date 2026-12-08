//! Codex usage from the ChatGPT backend, only when Codex's app server cannot answer (#1517): an
//! older or broken CLI, a start error, a query that times out. Under "pause on unknown usage" no
//! Codex worker would start until the app server answers again.
//!
//! The endpoint (`/backend-api/wham/usage`) is the one Codex's own status display reads; it
//! serves the same windows for the signed-in login. The access token and account id come from
//! Codex's `auth.json` (`CODEX_HOME`, else `~/.codex`). They are only read, never written or
//! renewed (Codex owns its login), live in memory only (wiped on drop), are registered with the
//! log redaction and never appear in logs or error texts. A login kept in the system keyring,
//! with an API key or with an ended access token has no fallback: usage stays unknown, as before.
//! Nothing leaves this module but a [`Report`].

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::Value;
use zeroize::Zeroizing;

use crate::claude_oauth::AccessToken;
use crate::codex_usage::Report;
use crate::orchestration::dispatch::usage::{Snapshot, Window};

pub const USAGE_URL: &str = "https://chatgpt.com/backend-api/wham/usage";
const TIMEOUT: Duration = Duration::from_secs(15);
/// Largest reply read; the real one is below 2 KiB.
const MAX_BODY: usize = 256 * 1024;
/// An access token that ends within this many seconds is not used: Codex renews it itself.
const TOKEN_MARGIN_SECS: i64 = 60;

/// Why the fallback gave nothing. Texts never contain a token or an account id.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    /// No `auth.json` with a ChatGPT login (keyring, API key, signed out) or an ended token.
    #[error("no Codex login to read: {0}")]
    NoLogin(&'static str),
    /// HTTP 401/403: the server refused the token. Only Codex's app server decides whether the
    /// login is dead (#994), so this stays "unknown".
    #[error("usage endpoint refused the login")]
    Refused,
    #[error("usage endpoint failed: {0}")]
    Failed(String),
}

/// Codex's ChatGPT login as the endpoint wants it. Debug is redacted.
#[derive(Debug)]
pub struct Login {
    token: AccessToken,
    account: Option<AccountId>,
}

/// The ChatGPT account id, a header of the request. Debug is redacted.
struct AccountId(Zeroizing<String>);

impl std::fmt::Debug for AccountId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("AccountId(***)")
    }
}

/// The login in Codex's `auth.json` text, if its access token has time left at `now`.
///
/// # Errors
/// Broken JSON, no ChatGPT tokens, or an access token that ended (or ends within a minute).
pub fn login_from(json: &str, now: i64) -> Result<Login, Error> {
    let value: Zeroizing<String> = Zeroizing::new(json.to_owned());
    let auth: Value =
        serde_json::from_str(&value).map_err(|_| Error::NoLogin("auth.json unreadable"))?;
    let tokens = auth
        .get("tokens")
        .filter(|t| t.is_object())
        .ok_or(Error::NoLogin("not signed in with ChatGPT"))?;
    let token = tokens
        .get("access_token")
        .and_then(Value::as_str)
        .filter(|t| !t.is_empty())
        .ok_or(Error::NoLogin("no access token"))?;
    let token = AccessToken::new(token);
    if expires_at(token.expose()).is_some_and(|exp| exp <= now.saturating_add(TOKEN_MARGIN_SECS)) {
        return Err(Error::NoLogin("access token ended"));
    }
    let account = tokens
        .get("account_id")
        .and_then(Value::as_str)
        .filter(|a| !a.is_empty())
        .map(|a| AccountId(Zeroizing::new(a.to_owned())));
    Ok(Login { token, account })
}

/// `exp` of a JWT access token (unix seconds), unchecked: only to skip an ended token.
fn expires_at(token: &str) -> Option<i64> {
    use base64::Engine as _;
    let payload = token.split('.').nth(1)?;
    let bytes = Zeroizing::new(
        base64::engine::general_purpose::URL_SAFE_NO_PAD
            .decode(payload.trim_end_matches('='))
            .ok()?,
    );
    let claims: Value = serde_json::from_slice(&bytes).ok()?;
    claims.get("exp")?.as_i64()
}

/// Codex's home folder: `CODEX_HOME`, else `~/.codex`.
fn codex_home() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("CODEX_HOME").filter(|d| !d.is_empty()) {
        return Some(PathBuf::from(dir));
    }
    crate::agent::detect::home_dir().map(|h| h.join(".codex"))
}

/// This computer's Codex login from `auth.json` in `home` (default: [`codex_home`]).
///
/// # Errors
/// As [`login_from`]; no file is [`Error::NoLogin`].
pub fn read_login(home: Option<&Path>, now: i64) -> Result<Login, Error> {
    let dir = home
        .map(Path::to_path_buf)
        .or_else(codex_home)
        .ok_or(Error::NoLogin("no home folder"))?;
    let text = std::fs::read(dir.join("auth.json"))
        .map(Zeroizing::new)
        .map_err(|_| Error::NoLogin("no auth.json"))?;
    let text = std::str::from_utf8(&text).map_err(|_| Error::NoLogin("auth.json unreadable"))?;
    login_from(text, now)
}

/// One window of the reply: `used_percent`, its length and its reset.
fn window(value: &Value) -> Option<(u64, Window)> {
    let used = value.get("used_percent").and_then(Value::as_f64)?;
    let secs = value.get("limit_window_seconds").and_then(Value::as_u64)?;
    if !used.is_finite() || !(0.0..=100.0).contains(&used) || secs == 0 {
        return None;
    }
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "validated percentage"
    )]
    let percent = used.ceil() as u8;
    Some((
        secs,
        Window {
            percent,
            resets_at: value.get("reset_at").and_then(Value::as_i64),
        },
    ))
}

/// Parse a `wham/usage` reply into the same [`Report`] the app server gives: five hours and a
/// week by their length (a Pro login may have only a weekly primary), any other length kept
/// under its own name. `blocked` is the server's own word: not allowed, limit reached or the
/// spend control reached.
#[must_use]
pub fn parse(value: &Value) -> Option<Report> {
    let limit = value.get("rate_limit").filter(|l| l.is_object())?;
    let mut snapshot = Snapshot::default();
    for name in ["primary_window", "secondary_window"] {
        let Some((secs, window)) = limit.get(name).and_then(window) else {
            continue;
        };
        match secs {
            18_000 => snapshot.five_hour = Some(window),
            604_800 => snapshot.seven_day = Some(window),
            other => {
                snapshot
                    .models
                    .insert(format!("window_{}m", other / 60), window);
            }
        }
    }
    let yes = |v: Option<&Value>, want: bool| v.and_then(Value::as_bool) == Some(want);
    Some(Report {
        snapshot,
        blocked: yes(limit.get("allowed"), false)
            || yes(limit.get("limit_reached"), true)
            || yes(
                value.get("spend_control").and_then(|s| s.get("reached")),
                true,
            ),
    })
}

/// Asks `url` for the usage of `login`. Read-only; nothing of the reply but the [`Report`]
/// is kept.
///
/// # Errors
/// A refused token, a failed request, a reply without the limit.
pub async fn fetch(url: &str, login: &Login) -> Result<Report, Error> {
    let http = reqwest::Client::builder()
        .timeout(TIMEOUT)
        .user_agent(format!("gitoodo/{}", crate::version()))
        .build()
        .map_err(|_| Error::Failed("http client".into()))?;
    let mut request = http
        .get(url)
        .bearer_auth(login.token.expose())
        .header("Accept", "application/json");
    if let Some(account) = &login.account {
        request = request.header("ChatGPT-Account-Id", account.0.as_str());
    }
    let response = request.send().await.map_err(|e| {
        Error::Failed(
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
    let status = response.status().as_u16();
    if status == 401 || status == 403 {
        return Err(Error::Refused);
    }
    if !response.status().is_success() {
        return Err(Error::Failed(format!("HTTP {status}")));
    }
    let body = response
        .bytes()
        .await
        .map_err(|_| Error::Failed("body unreadable".into()))?;
    if body.len() > MAX_BODY {
        return Err(Error::Failed("reply too large".into()));
    }
    let value: Value =
        serde_json::from_slice(&body).map_err(|_| Error::Failed("reply not JSON".into()))?;
    parse(&value).ok_or_else(|| Error::Failed("reply without a limit".into()))
}

/// This computer's Codex usage from the endpoint, with the login in `auth.json`.
///
/// # Errors
/// As [`read_login`] and [`fetch`].
pub async fn fetch_here(now: i64) -> Result<Report, Error> {
    let login = tokio::task::spawn_blocking(move || read_login(None, now))
        .await
        .map_err(|_| Error::Failed("login task".into()))??;
    fetch(USAGE_URL, &login).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    /// A real reply of a Pro login at its weekly limit (account fields redacted).
    const REAL: &str = include_str!("usage_fixtures/codex-wham-usage.json");

    fn jwt(exp: i64) -> String {
        use base64::Engine as _;
        let enc = |s: &str| base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(s);
        format!(
            "{}.{}.sig",
            enc(r#"{"alg":"none"}"#),
            enc(&format!(r#"{{"exp":{exp}}}"#))
        )
    }

    fn auth(token: &str) -> String {
        format!(
            r#"{{"auth_mode":"chatgpt","OPENAI_API_KEY":null,"tokens":{{"id_token":"x","access_token":"{token}","refresh_token":"never-read","account_id":"acct-7"}},"last_refresh":"2026-11-20T08:00:00Z"}}"#
        )
    }

    #[test]
    fn the_real_reply_is_a_full_week_and_blocked() {
        let report = parse(&serde_json::from_str(REAL).unwrap()).unwrap();
        assert!(report.blocked);
        assert_eq!(
            report.snapshot.seven_day,
            Some(Window {
                percent: 100,
                resets_at: Some(1_795_527_560),
            })
        );
        assert_eq!(report.snapshot.five_hour, None);
        assert!(report.snapshot.models.is_empty());
    }

    #[test]
    fn windows_go_by_their_length_and_room_is_not_blocked() {
        let reply = serde_json::json!({"rate_limit":{"allowed":true,"limit_reached":false,
            "primary_window":{"used_percent":41.2,"limit_window_seconds":18000,"reset_at":100},
            "secondary_window":{"used_percent":7,"limit_window_seconds":604800,"reset_at":200}},
            "spend_control":{"reached":false}});
        let report = parse(&reply).unwrap();
        assert!(!report.blocked);
        assert_eq!(report.snapshot.five_hour.unwrap().percent, 42);
        assert_eq!(report.snapshot.seven_day.unwrap().resets_at, Some(200));
        let odd = serde_json::json!({"rate_limit":{"primary_window":
            {"used_percent":5,"limit_window_seconds":86400}}});
        assert!(
            parse(&odd)
                .unwrap()
                .snapshot
                .models
                .contains_key("window_1440m")
        );
        let spent = serde_json::json!({"rate_limit":{},"spend_control":{"reached":true}});
        assert!(parse(&spent).unwrap().blocked);
        for broken in [
            serde_json::json!({}),
            serde_json::json!({"rate_limit":null}),
            serde_json::json!({"detail":"Unauthorized"}),
        ] {
            assert_eq!(parse(&broken), None, "{broken}");
        }
    }

    #[test]
    fn only_a_chatgpt_login_with_time_left_is_used() {
        let now = 1_000_000;
        assert!(login_from(&auth(&jwt(now + 3600)), now).is_ok());
        // No exp to read: Codex decides, the server answers.
        assert!(login_from(&auth("opaque"), now).is_ok());
        let cases = [
            (auth(&jwt(now + 30)), "access token ended"),
            (auth(""), "no access token"),
            (
                r#"{"auth_mode":"apikey","OPENAI_API_KEY":"sk-x","tokens":null}"#.to_owned(),
                "not signed in with ChatGPT",
            ),
            ("{}".to_owned(), "not signed in with ChatGPT"),
            ("nope".to_owned(), "auth.json unreadable"),
        ];
        for (json, reason) in cases {
            assert_eq!(login_from(&json, now).unwrap_err(), Error::NoLogin(reason));
        }
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            read_login(Some(dir.path()), now).unwrap_err(),
            Error::NoLogin("no auth.json")
        );
    }

    #[test]
    fn the_token_never_shows_in_debug_errors_or_logs() {
        let token = jwt(i64::MAX / 2).replace("sig", "opaque-codex-token-91c3");
        let login = login_from(&auth(&token), 0).unwrap();
        let shown = format!("{login:?}");
        assert!(
            !shown.contains("opaque-codex-token") && !shown.contains("acct-7"),
            "{shown}"
        );
        let text = crate::logging::redact::scrub(&format!("call failed for {token}"));
        assert!(!text.contains("opaque-codex-token"), "{text}");
    }

    #[tokio::test]
    async fn the_endpoint_gets_the_token_and_account_and_its_answer_counts() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/backend-api/wham/usage"))
            .and(header("ChatGPT-Account-Id", "acct-7"))
            .respond_with(ResponseTemplate::new(200).set_body_string(REAL))
            .mount(&server)
            .await;
        let login = login_from(&auth("opaque"), 0).unwrap();
        let url = format!("{}/backend-api/wham/usage", server.uri());
        let report = fetch(&url, &login).await.unwrap();
        assert!(report.blocked);
        let auth_header = server.received_requests().await.unwrap()[0]
            .headers
            .get("authorization")
            .unwrap()
            .to_str()
            .unwrap()
            .to_owned();
        assert_eq!(auth_header, "Bearer opaque");
    }

    #[tokio::test]
    async fn a_refused_or_failed_request_gives_no_figures() {
        let login = login_from(&auth("opaque"), 0).unwrap();
        for (status, want) in [
            (401, Error::Refused),
            (403, Error::Refused),
            (429, Error::Failed("HTTP 429".into())),
            (500, Error::Failed("HTTP 500".into())),
        ] {
            let server = MockServer::start().await;
            Mock::given(method("GET"))
                .respond_with(ResponseTemplate::new(status))
                .mount(&server)
                .await;
            assert_eq!(fetch(&server.uri(), &login).await.unwrap_err(), want);
        }
    }
}
