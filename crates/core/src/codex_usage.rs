//! Subscription usage through Codex's documented app-server protocol. Codex owns login and
//! refresh ([`renew`] only asks it to renew now); this module never opens auth.json. Only when
//! the app server cannot answer, [`fetch_with_fallback`] reads the same windows from the ChatGPT
//! endpoint ([`crate::codex_web`], #1517).
//!
//! A login whose refresh token was revoked still passes `codex login status`; only the app
//! server shows it (#994). [`fetch`] asks first for the account (`account/read`): no account
//! where Codex needs an OpenAI login is [`Error::SignedOut`] at once ([`account_signed_out`]).
//! Otherwise it tells a dead login apart from an outage by what Codex itself says: the error of
//! the usage query, a notification on the way or a line on its stderr. A timeout without such a
//! sign stays [`Error::Timeout`] (unknown), never a login problem.

use crate::agent::env;
use crate::orchestration::dispatch::usage::{Snapshot, Window};
use serde_json::{Value, json};
use std::path::Path;
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader};
use tokio::process::Command;

const MAX_REPLY: u64 = 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub snapshot: Snapshot,
    /// Explicit service denial (including spend controls), even without percentage windows.
    pub blocked: bool,
}

/// Parse an account/rateLimits/read result (or its JSON-RPC envelope).
/// `primary` is not always five hours: Pro may report a weekly primary with no secondary.
#[must_use]
pub fn parse(value: &Value) -> Option<Report> {
    let root = value.get("result").unwrap_or(value);
    let limits = root
        .get("rateLimitsByLimitId")
        .and_then(|v| v.get("codex"))
        .or_else(|| root.get("rateLimits"))?;
    if limits
        .get("limitId")
        .and_then(Value::as_str)
        .is_some_and(|s| s != "codex")
    {
        return None;
    }
    let mut snapshot = Snapshot::default();
    for name in ["primary", "secondary"] {
        let Some(value) = limits.get(name) else {
            continue;
        };
        let Some(used) = value.get("usedPercent").and_then(Value::as_f64) else {
            continue;
        };
        let Some(minutes) = value.get("windowDurationMins").and_then(Value::as_u64) else {
            continue;
        };
        if !used.is_finite() || !(0.0..=100.0).contains(&used) || minutes == 0 {
            continue;
        }
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "validated percentage"
        )]
        let percent = used.ceil() as u8;
        let window = Window {
            percent,
            resets_at: value.get("resetsAt").and_then(Value::as_i64),
        };
        match minutes {
            300 => snapshot.five_hour = Some(window),
            10080 => snapshot.seven_day = Some(window),
            // Preserve unrecognized windows for gating without mislabelling them as five hours.
            other => {
                snapshot.models.insert(format!("window_{other}m"), window);
            }
        }
    }
    Some(Report {
        snapshot,
        blocked: root.get("ordinaryUsageAllowed").and_then(Value::as_bool) == Some(false)
            || limits.get("spendControlReached").and_then(Value::as_bool) == Some(true),
    })
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Codex usage service could not be started")]
    Start,
    #[error("Codex usage service did not answer in time")]
    Timeout,
    #[error("Codex usage service returned no usable subscription report")]
    Unavailable,
    /// Codex says its login no longer works (no login, an access token it cannot refresh, a
    /// rejected refresh token, HTTP 401): only signing in again on that machine helps.
    #[error("Codex is no longer signed in there; sign in again with `codex login`")]
    SignedOut,
}

/// Lower-case signs in Codex's own words that its login no longer works (#994). Checked only on
/// a failed query, so a log line about a successful refresh never counts.
const SIGNED_OUT_SIGNS: [&str; 13] = [
    "could not be refreshed",
    "sign in again",
    "log in again",
    "re-run codex login",
    "refresh token",
    "refresh_token",
    "authentication required",
    "not logged in",
    "unauthorized",
    "token_expired",
    "token_invalidated",
    "token_revoked",
    "invalid_grant",
];

/// Whether `text` (an error message, a notification, a stderr line) says the login no longer
/// works. A usage limit ("You've hit your usage limit") is no such sign.
#[must_use]
pub fn signed_out_sign(text: &str) -> bool {
    let lower = text.to_lowercase();
    SIGNED_OUT_SIGNS.iter().any(|sign| lower.contains(sign)) || has_status_401(&lower)
}

/// `401` standing alone (`status 401`, `401 Unauthorized`), not inside a longer number.
fn has_status_401(text: &str) -> bool {
    let bytes = text.as_bytes();
    let part = |b: u8| b.is_ascii_alphanumeric() || b == b'.';
    text.match_indices("401").any(|(at, _)| {
        let before = at.checked_sub(1).map(|i| bytes[i]);
        let after = bytes.get(at + 3).copied();
        !before.is_some_and(part) && !after.is_some_and(part)
    })
}

/// Whether the app server said, besides the answer, that the login no longer works: in an error
/// reply or a notification. Nothing of the text is kept.
#[derive(Debug, Default)]
struct Heard {
    signed_out: bool,
}

impl Heard {
    fn note(&mut self, value: &Value) {
        if self.signed_out {
            return;
        }
        if let Some(text) = value.get("error").or_else(|| value.get("params")) {
            self.signed_out = signed_out_sign(&text.to_string());
        }
    }
}

/// Whether an `account/read` result says nobody is signed in where Codex needs an OpenAI login:
/// `account` is null and `requiresOpenaiAuth` true. That is Codex's own answer for a missing
/// login and for one whose refresh token no longer works (the TUI then shows its sign-in
/// screen). A login with an API key has an account; a setup without OpenAI (another model
/// provider) needs none. Only these two fields are read, nothing of the account is kept.
#[must_use]
pub fn account_signed_out(result: &Value) -> bool {
    result.get("account").is_some_and(Value::is_null)
        && result.get("requiresOpenaiAuth").and_then(Value::as_bool) == Some(true)
}

/// A failed query with a sign of a dead login is [`Error::SignedOut`]; without one it keeps its
/// own error, so a timeout stays unknown.
fn classify(result: Result<Report, Error>, signed_out: bool) -> Result<Report, Error> {
    match result {
        Err(Error::Timeout | Error::Unavailable) if signed_out => Err(Error::SignedOut),
        other => other,
    }
}

/// Reads stderr to its end (bounded) and sets `found` as soon as a line is a [`signed_out_sign`].
/// Setting the flag line by line (not only at EOF) keeps a sign already seen when a child of a
/// wrapper script (`.cmd` on Windows) holds stderr open past the timeout. The text is dropped
/// line by line and never logged.
async fn stderr_sign<R: tokio::io::AsyncRead + Unpin>(stderr: R, found: Arc<AtomicBool>) -> bool {
    let mut reader = BufReader::new(stderr.take(MAX_REPLY));
    let mut line = Vec::new();
    loop {
        line.clear();
        match reader.read_until(b'\n', &mut line).await {
            Ok(0) | Err(_) => return found.load(Ordering::Relaxed),
            Ok(_) => {
                if !found.load(Ordering::Relaxed)
                    && signed_out_sign(&String::from_utf8_lossy(&line))
                {
                    found.store(true, Ordering::Relaxed);
                }
            }
        }
    }
}

/// One bounded, read-only query. No thread or model turn is created and no reset is consumed.
/// The CLI environment preserves CODEX_HOME but excludes API keys and forge credentials.
pub async fn fetch(program: &Path) -> Result<Report, Error> {
    let mut command = Command::new(program);
    command
        .args(["app-server", "--stdio"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    env::apply(&mut command, env::from_process());
    let mut child = command.spawn().map_err(|_| Error::Start)?;
    let mut input = child.stdin.take().ok_or(Error::Start)?;
    let mut output = BufReader::new(child.stdout.take().ok_or(Error::Start)?);
    let stderr_found = Arc::new(AtomicBool::new(false));
    // Read all along, so a talkative server never blocks on a full pipe.
    let stderr = child.stderr.take().map(|e| {
        let found = Arc::clone(&stderr_found);
        tokio::spawn(stderr_sign(e, found))
    });
    let mut heard = Heard::default();
    let query = async {
        let init = json!({"id":1,"method":"initialize","params":{
            "clientInfo":{"name":"gitoodo-usage","version":env!("CARGO_PKG_VERSION")},
            "capabilities":{"experimentalApi":true}}});
        input
            .write_all(format!("{init}\n").as_bytes())
            .await
            .map_err(|_| Error::Unavailable)?;
        read_reply(&mut output, 1, &mut heard).await?;
        input.write_all(b"{\"method\":\"initialized\",\"params\":{}}\n{\"id\":3,\"method\":\"account/read\",\"params\":{}}\n")
            .await.map_err(|_| Error::Unavailable)?;
        // An older Codex without `account/read` answers with an error: the usage query decides.
        match read_reply(&mut output, 3, &mut heard).await {
            Ok(account) if account_signed_out(&account) => return Err(Error::SignedOut),
            Err(Error::SignedOut) => return Err(Error::SignedOut),
            _ => {}
        }
        input
            .write_all(b"{\"id\":2,\"method\":\"account/rateLimits/read\",\"params\":{}}\n")
            .await
            .map_err(|_| Error::Unavailable)?;
        parse(&read_reply(&mut output, 2, &mut heard).await?).ok_or(Error::Unavailable)
    };
    let result = tokio::time::timeout(Duration::from_secs(10), query)
        .await
        .unwrap_or(Err(Error::Timeout));
    drop(input);
    let _ = child.start_kill();
    let _ = tokio::time::timeout(Duration::from_secs(2), child.wait()).await;
    let Some(mut stderr) = stderr else {
        return classify(result, heard.signed_out);
    };
    if result.is_ok() {
        stderr.abort();
        return result;
    }
    // The server is gone, so its stderr ends; bounded in case a child of it keeps it open.
    // On a timeout we abort the reader and still keep any sign it already saw.
    let stderr_says = match tokio::time::timeout(Duration::from_secs(2), &mut stderr).await {
        Ok(Ok(found)) => found,
        _ => {
            stderr.abort();
            stderr_found.load(Ordering::Relaxed)
        }
    };
    classify(result, heard.signed_out || stderr_says)
}

/// [`fetch`], and when Codex's app server cannot answer (not started, no answer in time, no
/// usable report) the ChatGPT endpoint ([`crate::codex_web`], #1517), so usage is not unknown
/// only because the CLI is old or broken. A login Codex itself calls dead stays
/// [`Error::SignedOut`]; when the endpoint has nothing either, the app server's error stays.
pub async fn fetch_with_fallback(program: &Path, now: i64) -> Result<Report, Error> {
    or_web(fetch(program).await, || crate::codex_web::fetch_here(now)).await
}

/// The app server's `answer`, else (only when it could not answer) the endpoint's via `web`.
async fn or_web<F>(answer: Result<Report, Error>, web: impl FnOnce() -> F) -> Result<Report, Error>
where
    F: std::future::Future<Output = Result<Report, crate::codex_web::Error>>,
{
    match answer {
        Err(error @ (Error::Start | Error::Timeout | Error::Unavailable)) => match web().await {
            Ok(report) => {
                tracing::info!(event = "usage.codex_fallback", error = %error, "Codex usage read from the ChatGPT endpoint; its app server gave none");
                Ok(report)
            }
            Err(other) => {
                tracing::debug!(event = "usage.codex_fallback_failed", error = %other, "no Codex usage from the ChatGPT endpoint either");
                Err(error)
            }
        },
        other => other,
    }
}

/// Asks Codex on this computer to renew its own login now (`account/read` with
/// `refreshToken: true`, Codex's documented way for a host app), so a worker machine can get an
/// access token with time left (#1259). Codex itself renews and stores the login; nothing of it
/// passes through here. `true` when Codex answered with an account.
pub async fn renew(program: &Path) -> bool {
    let mut command = Command::new(program);
    command
        .args(["app-server", "--stdio"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    env::apply(&mut command, env::from_process());
    let Ok(mut child) = command.spawn() else {
        return false;
    };
    let (Some(mut input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
        return false;
    };
    let mut output = BufReader::new(output);
    let mut heard = Heard::default();
    let query = async {
        let init = json!({"id":1,"method":"initialize","params":{
            "clientInfo":{"name":"gitoodo-login","version":env!("CARGO_PKG_VERSION")},
            "capabilities":{"experimentalApi":true}}});
        input.write_all(format!("{init}\n").as_bytes()).await.ok()?;
        read_reply(&mut output, 1, &mut heard).await.ok()?;
        input
            .write_all(b"{\"method\":\"initialized\",\"params\":{}}\n{\"id\":3,\"method\":\"account/read\",\"params\":{\"refreshToken\":true}}\n")
            .await
            .ok()?;
        let account = read_reply(&mut output, 3, &mut heard).await.ok()?;
        Some(!account_signed_out(&account) && account.get("account").is_some_and(|a| !a.is_null()))
    };
    let renewed = tokio::time::timeout(Duration::from_secs(30), query)
        .await
        .ok()
        .flatten()
        .unwrap_or(false);
    drop(input);
    let _ = child.start_kill();
    let _ = tokio::time::timeout(Duration::from_secs(2), child.wait()).await;
    renewed
}

async fn read_reply<R: tokio::io::AsyncRead + Unpin>(
    reader: &mut BufReader<R>,
    id: u64,
    heard: &mut Heard,
) -> Result<Value, Error> {
    for _ in 0..64 {
        let mut bytes = Vec::new();
        let count = (&mut *reader)
            .take(MAX_REPLY + 1)
            .read_until(b'\n', &mut bytes)
            .await
            .map_err(|_| Error::Unavailable)?;
        if count == 0 || count as u64 > MAX_REPLY {
            return Err(Error::Unavailable);
        }
        let value: Value = serde_json::from_slice(&bytes).map_err(|_| Error::Unavailable)?;
        heard.note(&value);
        if value.get("id").and_then(Value::as_u64) == Some(id) {
            return match value.get("result") {
                Some(result) => Ok(result.clone()),
                None if heard.signed_out => Err(Error::SignedOut),
                None => Err(Error::Unavailable),
            };
        }
    }
    Err(Error::Unavailable)
}

#[cfg(test)]
mod tests {
    /// #1517: the endpoint is asked only when the app server could not answer; a login Codex
    /// calls dead stays dead, and with nothing from the endpoint either the app server's error
    /// stays (usage unknown, the lock as it was).
    #[tokio::test]
    async fn the_endpoint_stands_in_only_when_the_app_server_cannot_answer() {
        let full = Report {
            snapshot: Snapshot::default(),
            blocked: true,
        };
        let web_ok = || async {
            Ok(Report {
                snapshot: Snapshot::default(),
                blocked: true,
            })
        };
        for first in [Error::Start, Error::Timeout, Error::Unavailable] {
            assert_eq!(super::or_web(Err(first), web_ok).await.unwrap(), full);
        }
        let asked = std::sync::atomic::AtomicBool::new(false);
        let result = super::or_web(Err(Error::SignedOut), || {
            asked.store(true, std::sync::atomic::Ordering::Relaxed);
            web_ok()
        })
        .await;
        assert!(matches!(result, Err(Error::SignedOut)));
        assert!(!asked.load(std::sync::atomic::Ordering::Relaxed));
        let refused = || async { Err(crate::codex_web::Error::Refused) };
        assert!(matches!(
            super::or_web(Err(Error::Timeout), refused).await,
            Err(Error::Timeout)
        ));
        let own = Report {
            snapshot: Snapshot::default(),
            blocked: false,
        };
        assert_eq!(super::or_web(Ok(own.clone()), refused).await.unwrap(), own);
    }

    use super::*;

    #[test]
    fn window_duration_not_position_controls_labels() {
        for (minutes, five, week) in [
            (300, true, false),
            (10080, false, true),
            (1440, false, false),
        ] {
            let report = parse(&json!({"rateLimits":{"limitId":"codex","primary":{
                "usedPercent":1.1,"windowDurationMins":minutes,"resetsAt":2000},"secondary":null}}))
            .unwrap();
            assert_eq!(report.snapshot.five_hour.is_some(), five);
            assert_eq!(report.snapshot.seven_day.is_some(), week);
            assert!(!report.snapshot.is_empty());
        }
    }

    #[test]
    fn global_bucket_null_windows_and_spend_denials() {
        let report = parse(&json!({"ordinaryUsageAllowed":false,
            "rateLimits":{"limitId":"another-model","primary":{"usedPercent":100,"windowDurationMins":300}},
            "rateLimitsByLimitId":{"codex":{"primary":null,"secondary":null}}})).unwrap();
        assert!(report.blocked);
        assert!(report.snapshot.is_empty());
        assert!(parse(&json!({"error":{"message":"secret"}})).is_none());
        assert!(parse(&json!({"rateLimits":{"limitId":"another-model"}})).is_none());
    }

    #[tokio::test]
    async fn protocol_bounds_errors_and_notifications() {
        let mut valid = BufReader::new(&b"{\"method\":\"notice\"}\n{\"id\":2,\"result\":{}}\n"[..]);
        assert_eq!(
            read_reply(&mut valid, 2, &mut Heard::default())
                .await
                .unwrap(),
            json!({})
        );
        for bytes in [
            b"{\"id\":2,\"error\":{\"message\":\"private\"}}\n".to_vec(),
            b"not json\n".to_vec(),
            Vec::new(),
            vec![b'x'; usize::try_from(MAX_REPLY + 1).unwrap()],
            b"{\"method\":\"notice\"}\n".repeat(64),
        ] {
            let error = read_reply(
                &mut BufReader::new(bytes.as_slice()),
                2,
                &mut Heard::default(),
            )
            .await
            .unwrap_err();
            assert!(matches!(error, Error::Unavailable));
            assert!(!error.to_string().contains("private"));
        }
    }

    #[test]
    fn codex_words_for_a_dead_login_are_told_from_limits_and_outages() {
        // Codex's own texts for a login it cannot use any more (#994).
        for text in [
            "failed to fetch codex rate limits: unexpected status 401 Unauthorized, auth error: x",
            "Your access token could not be refreshed. Please log out and sign in again.",
            "OAuth refresh token was rejected: revoked",
            "codex account authentication required to read rate limits",
            "ChatGPT account ID not available, please re-run codex login",
            "{\"code\":\"refresh_token_failed\"}",
        ] {
            assert!(signed_out_sign(text), "{text}");
        }
        // A reached limit, an outage, a slow server and numbers containing 401 are not.
        for text in [
            "You've hit your usage limit. Visit https://chatgpt.com/settings/usage",
            "failed to fetch codex rate limits: no snapshots returned",
            "failed to fetch codex rate limits: unexpected status 503 Service Unavailable",
            "request timed out",
            "used 4012 tokens, version 1.401.2",
        ] {
            assert!(!signed_out_sign(text), "{text}");
        }
    }

    #[tokio::test]
    async fn an_auth_error_reply_is_signed_out_and_a_timeout_stays_unknown() {
        let reply = b"{\"id\":2,\"error\":{\"code\":-32600,\"message\":\"failed to fetch codex rate limits: unexpected status 401 Unauthorized\"}}\n";
        let error = read_reply(&mut BufReader::new(&reply[..]), 2, &mut Heard::default())
            .await
            .unwrap_err();
        assert!(matches!(error, Error::SignedOut));
        // The message names the fix, never the server's text.
        assert!(error.to_string().contains("codex login"));
        assert!(!error.to_string().contains("401"));

        // A notification on the way counts as the sign for a later failure.
        let mut heard = Heard::default();
        let lines = b"{\"method\":\"error\",\"params\":{\"message\":\"Your access token could not be refreshed. Please log out and sign in again.\"}}\n";
        assert!(
            read_reply(&mut BufReader::new(&lines[..]), 2, &mut heard)
                .await
                .is_err()
        );
        assert!(heard.signed_out);
        assert!(matches!(
            classify(Err(Error::Timeout), heard.signed_out),
            Err(Error::SignedOut)
        ));

        // Without a sign a timeout and an empty answer keep their own error.
        assert!(matches!(
            classify(Err(Error::Timeout), false),
            Err(Error::Timeout)
        ));
        assert!(matches!(
            classify(Err(Error::Unavailable), false),
            Err(Error::Unavailable)
        ));
        assert!(matches!(
            classify(Err(Error::Start), true),
            Err(Error::Start)
        ));
        let report = Report {
            snapshot: Snapshot::default(),
            blocked: true,
        };
        assert_eq!(classify(Ok(report.clone()), true).unwrap(), report);
    }

    /// Codex's answers to `account/read` (checked with Codex 0.162 and 0.169): signed out and a
    /// dead refresh token alike give no account where an OpenAI login is needed.
    #[test]
    fn no_account_where_codex_needs_a_login_is_signed_out() {
        assert!(account_signed_out(
            &json!({"account":null,"requiresOpenaiAuth":true})
        ));
        for fine in [
            json!({"account":{"type":"chatgpt","planType":"pro"},"requiresOpenaiAuth":true}),
            json!({"account":{"type":"apiKey"},"requiresOpenaiAuth":true}),
            // Another model provider: no OpenAI login needed.
            json!({"account":null,"requiresOpenaiAuth":false}),
            // An older Codex or an unexpected shape: unknown, never signed out.
            json!({}),
            json!({"requiresOpenaiAuth":true}),
        ] {
            assert!(!account_signed_out(&fine), "{fine}");
        }
    }

    #[tokio::test]
    async fn stderr_lines_are_read_for_the_sign_only() {
        let quiet = b"starting app server\nlistening on stdio\n";
        assert!(!stderr_sign(&quiet[..], Arc::new(AtomicBool::new(false))).await);
        let dead = b"starting\nERROR Failed to refresh token: refresh token revoked\n";
        assert!(stderr_sign(&dead[..], Arc::new(AtomicBool::new(false))).await);

        // Even when a grandchild (e.g. a `.cmd` wrapper on Windows) keeps stderr open past the
        // wait, a sign already printed to stderr is not lost on timeout.
        let (mut writer, reader) = tokio::io::duplex(512);
        let found = Arc::new(AtomicBool::new(false));
        let mut task = tokio::spawn(stderr_sign(reader, Arc::clone(&found)));
        writer
            .write_all(b"ERROR Failed to refresh token: Invalid 'refresh_token': empty string\n")
            .await
            .unwrap();
        let timed_out = tokio::time::timeout(Duration::from_millis(50), &mut task)
            .await
            .is_err();
        assert!(timed_out, "writer stays open so EOF has not arrived");
        task.abort();
        assert!(
            found.load(Ordering::Relaxed),
            "sign already seen on stderr survives timeout"
        );
        drop(writer);
    }

    #[tokio::test]
    #[ignore = "requires the user's installed, signed-in Codex CLI; no model turn"]
    async fn live_codex_subscription_report() {
        let program = crate::agent::acp::worker_binary(crate::agent::AgentKind::Codex);
        let ready = crate::agent::acp::readiness_for(
            crate::agent::AgentKind::Codex,
            program,
            &crate::agent::detect::search_dirs(),
            crate::agent::detect::home_dir().as_deref(),
            |_| None,
        );
        let crate::agent::acp::AgentReadiness::Ready { path, .. } = ready else {
            panic!("Codex not ready")
        };
        let report = fetch(&path).await.unwrap();
        assert!(!report.snapshot.is_empty() || report.blocked);
    }
}
