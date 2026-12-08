//! Gemini CLI's quota before a start (#1516): its code-assist backend names, per model, the
//! share left and when it resets. Without it a Gemini worker was held back only by the quota
//! notice it printed itself.
//!
//! Two read-only calls, as Gemini CLI makes them: `loadCodeAssist` names the login's project,
//! `retrieveUserQuota` its buckets. The access token is Gemini CLI's own
//! (`~/.gemini/oauth_creds.json`). It is only read, never written or renewed: renewing would
//! mean posing as Gemini CLI's OAuth client and racing it over its login. It lives in memory only
//! (wiped on drop), is registered with the log redaction and never appears in logs or error
//! texts. An ended token, a login kept in the system keyring or one with an API key has no
//! figures; then only the quota notice holds Gemini back, as before. Nothing leaves this module
//! but a [`Snapshot`].

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Value, json};
use zeroize::Zeroizing;

use crate::claude_oauth::AccessToken;
use crate::orchestration::dispatch::usage::{
    LimitState, Poller, Problem, Snapshot, Source, Tracker, UsageStatus, Window,
};

pub const ENDPOINT: &str = "https://cloudcode-pa.googleapis.com/v1internal";
const TIMEOUT: Duration = Duration::from_secs(15);
/// Largest reply read; the real ones are a few KiB.
const MAX_BODY: usize = 256 * 1024;
/// A token that ends within this many milliseconds is not used.
const TOKEN_MARGIN_MS: i64 = 60_000;

/// Why the query gave nothing. Texts never contain a token or a project.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    /// No Google login file, no access token, or one that ended: nothing until Gemini CLI runs
    /// again (it renews its token by itself) or the user signs in.
    #[error("no Gemini CLI login to read: {0}")]
    NoLogin(&'static str),
    /// HTTP 401/403: the server refused the token.
    #[error("quota endpoint refused the login")]
    Refused,
    /// HTTP 429 or 503, with the server's wait in seconds when it named one.
    #[error("quota endpoint asked to wait")]
    RateLimited { retry_after: Option<i64> },
    #[error("quota query failed: {0}")]
    Failed(String),
}

impl Error {
    /// Seconds the server asked to wait, for the poll scheduler.
    #[must_use]
    pub const fn retry_after(&self) -> Option<i64> {
        match self {
            Self::RateLimited { retry_after } => *retry_after,
            _ => None,
        }
    }
}

/// The access token in Gemini CLI's `oauth_creds.json` text, if it has time left at `now_ms`.
///
/// # Errors
/// Broken JSON, no access token, or one that ended (or ends within a minute).
pub fn token_from(json: &str, now_ms: i64) -> Result<AccessToken, Error> {
    let creds: Value =
        serde_json::from_str(json).map_err(|_| Error::NoLogin("credentials unreadable"))?;
    let token = creds
        .get("access_token")
        .and_then(Value::as_str)
        .filter(|t| !t.is_empty())
        .ok_or(Error::NoLogin("no access token"))?;
    let token = AccessToken::new(token);
    if creds
        .get("expiry_date")
        .and_then(Value::as_i64)
        .is_some_and(|end| end <= now_ms.saturating_add(TOKEN_MARGIN_MS))
    {
        return Err(Error::NoLogin("access token ended"));
    }
    Ok(token)
}

fn gemini_home() -> Option<PathBuf> {
    crate::agent::detect::home_dir().map(|h| h.join(".gemini"))
}

/// This computer's Gemini CLI token from `oauth_creds.json` in `home` (default `~/.gemini`).
///
/// # Errors
/// As [`token_from`]; no file is [`Error::NoLogin`].
pub fn read_token(home: Option<&Path>, now_ms: i64) -> Result<AccessToken, Error> {
    let dir = home
        .map(Path::to_path_buf)
        .or_else(gemini_home)
        .ok_or(Error::NoLogin("no home folder"))?;
    let bytes = std::fs::read(dir.join("oauth_creds.json"))
        .map(Zeroizing::new)
        .map_err(|_| Error::NoLogin("not signed in with Google"))?;
    let text = std::str::from_utf8(&bytes).map_err(|_| Error::NoLogin("credentials unreadable"))?;
    token_from(text, now_ms)
}

/// The project of a `loadCodeAssist` reply, else the one the user set for Gemini CLI.
#[must_use]
pub fn project_of(reply: &Value, configured: Option<&str>) -> Option<String> {
    reply
        .get("cloudaicompanionProject")
        .and_then(Value::as_str)
        .filter(|p| !p.is_empty())
        .or(configured.filter(|p| !p.is_empty()))
        .map(str::to_owned)
}

/// Parse a `retrieveUserQuota` reply: one window per model (the most used when a model has
/// several buckets), percent used = 1 − the fraction left, the reset from `resetTime`.
#[must_use]
pub fn parse(value: &Value) -> Option<Snapshot> {
    let buckets = value.get("buckets")?.as_array()?;
    let mut snapshot = Snapshot::default();
    for bucket in buckets {
        let Some(model) = bucket.get("modelId").and_then(Value::as_str) else {
            continue;
        };
        let Some(left) = bucket.get("remainingFraction").and_then(Value::as_f64) else {
            continue;
        };
        if !left.is_finite() || !(0.0..=1.0).contains(&left) {
            continue;
        }
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "validated fraction"
        )]
        let percent = ((1.0 - left) * 100.0).round() as u8;
        let resets_at = bucket
            .get("resetTime")
            .and_then(Value::as_str)
            .and_then(|t| t.parse::<jiff::Timestamp>().ok())
            .map(jiff::Timestamp::as_second);
        let window = Window { percent, resets_at };
        let slot = snapshot.models.entry(model.to_owned()).or_insert(window);
        if window.percent > slot.percent {
            *slot = window;
        }
    }
    (!snapshot.models.is_empty()).then_some(snapshot)
}

/// The query's client: Gemini's endpoint (or a test server) and a reused HTTP client.
#[derive(Debug, Clone)]
pub struct Client {
    http: reqwest::Client,
    base: String,
}

impl Client {
    /// # Errors
    /// The TLS backend cannot be initialised.
    pub fn new(base: impl Into<String>) -> Result<Self, Error> {
        let http = reqwest::Client::builder()
            .timeout(TIMEOUT)
            .user_agent(format!("gitoodo/{}", crate::version()))
            .build()
            .map_err(|_| Error::Failed("http client".into()))?;
        Ok(Self {
            http,
            base: base.into(),
        })
    }

    async fn call(&self, method: &str, token: &AccessToken, body: &Value) -> Result<Value, Error> {
        let response = self
            .http
            .post(format!("{}:{method}", self.base))
            .bearer_auth(token.expose())
            .json(body)
            .send()
            .await
            .map_err(|e| {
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
        if status == 429 || status == 503 {
            let retry_after = response
                .headers()
                .get(reqwest::header::RETRY_AFTER)
                .and_then(|v| v.to_str().ok())
                .and_then(|v| {
                    crate::claude_oauth::parse_retry_after(v, std::time::SystemTime::now())
                });
            return Err(Error::RateLimited { retry_after });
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
        serde_json::from_slice(&body).map_err(|_| Error::Failed("reply not JSON".into()))
    }

    /// The quota of the login with `token`; `configured` is the project the user set for
    /// Gemini CLI (`GOOGLE_CLOUD_PROJECT`), used when the backend names none.
    ///
    /// # Errors
    /// A refused token, a wait, a failed request, no project or no buckets.
    pub async fn fetch(
        &self,
        token: &AccessToken,
        configured: Option<&str>,
    ) -> Result<Snapshot, Error> {
        let mut load = json!({"metadata": {
            "ideType": "IDE_UNSPECIFIED",
            "platform": "PLATFORM_UNSPECIFIED",
            "pluginType": "GEMINI",
        }});
        if let Some(project) = configured.filter(|p| !p.is_empty()) {
            load["cloudaicompanionProject"] = json!(project);
            load["metadata"]["duetProject"] = json!(project);
        }
        let loaded = self.call("loadCodeAssist", token, &load).await?;
        let project = project_of(&loaded, configured)
            .ok_or_else(|| Error::Failed("no code-assist project".into()))?;
        let quota = self
            .call("retrieveUserQuota", token, &json!({ "project": project }))
            .await?;
        parse(&quota).ok_or_else(|| Error::Failed("reply without quota".into()))
    }

    /// This computer's Gemini CLI quota.
    ///
    /// # Errors
    /// As [`read_token`] and [`Self::fetch`].
    pub async fn fetch_here(&self, now_ms: i64) -> Result<Snapshot, Error> {
        let token = tokio::task::spawn_blocking(move || read_token(None, now_ms))
            .await
            .map_err(|_| Error::Failed("token task".into()))??;
        let configured = std::env::var("GOOGLE_CLOUD_PROJECT")
            .or_else(|_| std::env::var("GOOGLE_CLOUD_PROJECT_ID"))
            .ok();
        self.fetch(&token, configured.as_deref()).await
    }
}

/// The quota query's schedule and client on one machine: asked when due (5 minutes, more
/// often near a known reset, backing off to an hour while it fails), the client kept.
pub struct Poll {
    poller: Poller,
    client: Option<Client>,
}

impl Default for Poll {
    fn default() -> Self {
        Self {
            poller: Poller::new(300, 3600),
            client: None,
        }
    }
}

impl Poll {
    /// Asks this computer's quota when due at `now`, at the pace `state` sets; `None` when it
    /// is not due. A failure backs off (honouring the server's wait).
    pub async fn ask(&mut self, state: LimitState, now: i64) -> Option<Result<Snapshot, Error>> {
        self.poller.pace(state);
        if !self.poller.due(now) {
            return None;
        }
        if self.client.is_none() {
            self.client = Client::new(ENDPOINT).ok();
        }
        let result = match self.client.as_ref() {
            Some(client) => client.fetch_here(now.saturating_mul(1000)).await,
            None => Err(Error::Failed("http client".into())),
        };
        match &result {
            Ok(_) => self.poller.on_success(now),
            Err(error) => self.poller.on_failure(now, error.retry_after()),
        }
        Some(result)
    }

    /// When the next query is due (unix seconds).
    #[must_use]
    pub fn next_at(&self) -> i64 {
        self.poller.next_at()
    }
}

/// Takes a quota report into Gemini CLI's tracker: a model with nothing left locks the login
/// until its reset (the latest when several are spent), as Gemini CLI's own quota notice does;
/// a lock with a known end stays until the figures show room again.
pub fn take(tracker: &mut Tracker, snapshot: Snapshot, now: i64) {
    let spent = snapshot
        .models
        .values()
        .any(|w| w.effective_percent(now) >= 100);
    tracker.record(snapshot, Source::GeminiQuota, now);
    if spent {
        tracker.limit_reached(now);
    }
}

/// Gemini CLI's usage as the gate and the views see it: its current quota figures, else (no
/// login to read, an ended token, a failed query, figures gone stale) "no usage source", so only
/// the lock of a quota notice or a spent model holds it back and "pause on unknown usage" never
/// waits for figures that may not come.
#[must_use]
pub fn usage_status(tracker: &Tracker, now: i64) -> UsageStatus {
    let status = tracker.status(now);
    if !status.stale && !status.models.is_empty() {
        return status;
    }
    let mut none = Tracker::default();
    none.set_problem(Some(Problem::Unsupported));
    none.status(now)
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::{body_partial_json, header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    const LOAD: &str = include_str!("usage_fixtures/gemini-load-code-assist.json");
    const QUOTA: &str = include_str!("usage_fixtures/gemini-retrieve-user-quota.json");

    #[test]
    fn buckets_become_one_window_per_model() {
        let snapshot = parse(&serde_json::from_str(QUOTA).unwrap()).unwrap();
        let pro = snapshot.models["gemini-2.5-pro"];
        assert_eq!(pro.percent, 100);
        assert_eq!(pro.resets_at, Some(1_795_737_600));
        assert_eq!(snapshot.models["gemini-2.5-flash"].percent, 12);
        assert_eq!(snapshot.five_hour, None);
        assert_eq!(snapshot.seven_day, None);
        // Two buckets of one model: the more used one counts.
        let two = json!({"buckets":[
            {"modelId":"m","remainingFraction":0.9,"tokenType":"REQUESTS"},
            {"modelId":"m","remainingFraction":0.25,"tokenType":"INPUT_TOKENS"}]});
        assert_eq!(parse(&two).unwrap().models["m"].percent, 75);
        for empty in [
            json!({}),
            json!({"buckets":[]}),
            json!({"buckets":[{"modelId":"m"},{"remainingFraction":0.5},
                {"modelId":"m","remainingFraction":7.0}]}),
        ] {
            assert_eq!(parse(&empty), None, "{empty}");
        }
    }

    #[test]
    fn a_spent_model_locks_until_its_reset_and_old_figures_count_as_none() {
        let now = 1_795_700_000;
        let mut tracker = Tracker::default();
        take(
            &mut tracker,
            parse(&serde_json::from_str(QUOTA).unwrap()).unwrap(),
            now,
        );
        assert_eq!(tracker.locked_until(now), Some(1_795_737_600));
        let status = usage_status(&tracker, now);
        assert_eq!(status.problem, None);
        assert_eq!(status.models.len(), 3);
        // Ten minutes and more without a new answer: no figures, the lock stays.
        let later = now + 3600;
        assert_eq!(
            usage_status(&tracker, later).problem,
            Some(Problem::Unsupported)
        );
        assert!(usage_status(&tracker, later).models.is_empty());
        assert_eq!(tracker.locked_until(later), Some(1_795_737_600));
        // Room in every model: no lock.
        let mut free = Tracker::default();
        let room = json!({"buckets":[{"modelId":"m","remainingFraction":0.6}]});
        take(&mut free, parse(&room).unwrap(), now);
        assert_eq!(free.locked_until(now), None);
        assert_eq!(
            usage_status(&Tracker::default(), now).problem,
            Some(Problem::Unsupported)
        );
    }

    #[test]
    fn the_project_comes_from_the_backend_else_the_users_setting() {
        let loaded: Value = serde_json::from_str(LOAD).unwrap();
        assert_eq!(
            project_of(&loaded, Some("mine")).as_deref(),
            Some("proj-redacted-123")
        );
        assert_eq!(
            project_of(&json!({}), Some("mine")).as_deref(),
            Some("mine")
        );
        assert_eq!(
            project_of(&json!({"cloudaicompanionProject":""}), None),
            None
        );
    }

    #[test]
    fn only_a_token_with_time_left_is_used() {
        let now = 1_000_000_000;
        let creds = |exp: i64| {
            format!(
                r#"{{"access_token":"ya29.x","refresh_token":"never-read","expiry_date":{exp}}}"#
            )
        };
        assert!(token_from(&creds(now + 3_600_000), now).is_ok());
        assert!(token_from(r#"{"access_token":"ya29.x"}"#, now).is_ok());
        for (json, reason) in [
            (creds(now + 30_000), "access token ended"),
            (r#"{"access_token":""}"#.to_owned(), "no access token"),
            ("{}".to_owned(), "no access token"),
            ("nope".to_owned(), "credentials unreadable"),
        ] {
            assert_eq!(token_from(&json, now).unwrap_err(), Error::NoLogin(reason));
        }
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            read_token(Some(dir.path()), now).unwrap_err(),
            Error::NoLogin("not signed in with Google")
        );
    }

    #[test]
    fn the_token_never_shows_in_debug_or_logs() {
        let token = token_from(r#"{"access_token":"ya29.opaque-gemini-token-5b1e"}"#, 0).unwrap();
        assert!(!format!("{token:?}").contains("opaque"));
        let text =
            crate::logging::redact::scrub("quota call failed for ya29.opaque-gemini-token-5b1e");
        assert!(!text.contains("opaque-gemini-token"), "{text}");
    }

    #[tokio::test]
    async fn the_project_then_the_quota_is_asked_with_the_token() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v1internal:loadCodeAssist"))
            .and(header("authorization", "Bearer ya29.x"))
            .respond_with(ResponseTemplate::new(200).set_body_string(LOAD))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/v1internal:retrieveUserQuota"))
            .and(body_partial_json(json!({"project":"proj-redacted-123"})))
            .respond_with(ResponseTemplate::new(200).set_body_string(QUOTA))
            .mount(&server)
            .await;
        let client = Client::new(format!("{}/v1internal", server.uri())).unwrap();
        let token = token_from(r#"{"access_token":"ya29.x"}"#, 0).unwrap();
        let snapshot = client.fetch(&token, None).await.unwrap();
        assert_eq!(snapshot.models["gemini-2.5-pro"].percent, 100);
    }

    #[tokio::test]
    async fn a_refused_or_failed_query_gives_no_figures() {
        let token = token_from(r#"{"access_token":"ya29.x"}"#, 0).unwrap();
        for (status, want) in [
            (401, Error::Refused),
            (403, Error::Refused),
            (
                429,
                Error::RateLimited {
                    retry_after: Some(30),
                },
            ),
            (500, Error::Failed("HTTP 500".into())),
        ] {
            let server = MockServer::start().await;
            Mock::given(method("POST"))
                .respond_with(ResponseTemplate::new(status).insert_header("Retry-After", "30"))
                .mount(&server)
                .await;
            let client = Client::new(format!("{}/v1internal", server.uri())).unwrap();
            assert_eq!(client.fetch(&token, None).await.unwrap_err(), want);
        }
        // A backend that names no project and none set: no quota to ask for.
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v1internal:loadCodeAssist"))
            .respond_with(ResponseTemplate::new(200).set_body_string("{}"))
            .mount(&server)
            .await;
        let client = Client::new(format!("{}/v1internal", server.uri())).unwrap();
        assert_eq!(
            client.fetch(&token, None).await.unwrap_err(),
            Error::Failed("no code-assist project".into())
        );
    }
}
