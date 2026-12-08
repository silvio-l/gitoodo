//! Push messages to paired phones (#1897): the desktop tells a phone's app about a new question
//! or approval through the push relay (`crates/push-relay`), which hands it to Apple's or
//! Google's push service. The keys for those services stay on the relay; the app ships none.
//!
//! What the relay sees: the phone's push token, the relay's grant for it, the kind (`question`
//! or `approval`) and, when the phone shows previews, a ciphertext sealed with the device key of
//! the pairing, which only the phone opens. Never the repository, the question or an account.
//! Protocol and data flow: `docs/mobile.md`, "Push".

use super::crypto::{self, Key};
use crate::store::mobile::{PushEnv, PushPlatform, PushTarget};
use serde::{Deserialize, Serialize};
use std::time::Duration;
use url::Url;

/// The GbR's push relay, used while the settings name no other (one source for the desktop and
/// the app).
pub use gitoodo_mobile_protocol::DEFAULT_RELAY;
use gitoodo_mobile_protocol::aad_push;
/// Version of the relay protocol (`POST /v1/push`).
pub const RELAY_VERSION: u8 = 1;
/// Version of the sealed content the phone opens.
pub const CONTENT_VERSION: u8 = 1;
/// Longest title a push carries; APNs takes 4 KB per message.
const MAX_TITLE: usize = 120;
/// Longest push token or grant taken from a phone.
const MAX_TOKEN: usize = 4096;
const MAX_GRANT: usize = 128;
const TIMEOUT: Duration = Duration::from_secs(15);

/// What a phone's app sends with the `push` op or at pairing: its push token and the relay's
/// grant for it (`POST /v1/register` at the relay).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PushRegistration {
    pub platform: PushPlatform,
    #[serde(default)]
    pub env: PushEnv,
    pub token: String,
    pub grant: String,
}

impl PushRegistration {
    /// The target to store, when the token and the grant have a plausible form.
    #[must_use]
    pub fn target(self) -> Option<PushTarget> {
        let plain = |text: &str, max: usize| {
            !text.is_empty()
                && text.len() <= max
                && text
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_:.".contains(&b))
        };
        if !(plain(&self.token, MAX_TOKEN) && plain(&self.grant, MAX_GRANT)) {
            return None;
        }
        Some(PushTarget {
            platform: self.platform,
            env: self.env,
            token: self.token,
            grant: self.grant,
        })
    }
}

/// What a push is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PushKind {
    Question,
    Approval,
}

impl PushKind {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Question => "question",
            Self::Approval => "approval",
        }
    }
}

/// One new item, or several of one account at once (`count` > 1, no item).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PushNotice {
    pub kind: PushKind,
    pub account: String,
    /// The item; `None` for a summary of `count` new questions.
    pub item: Option<PushItem>,
    pub count: usize,
    /// All questions and approvals waiting, as the phone's list counts them: the app icon's
    /// badge while the app is closed (#1898). `None` leaves the badge as it is.
    pub waiting: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PushItem {
    pub repo: String,
    pub number: u64,
    pub title: String,
}

/// The sealed content of a push, as the phone opens it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PushContent {
    pub v: u8,
    pub kind: PushKind,
    pub account: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub number: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub count: usize,
    /// See [`PushNotice::waiting`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waiting: Option<usize>,
    /// Unix seconds when the desktop sent it.
    pub ts: i64,
}

impl PushContent {
    #[must_use]
    pub fn of(notice: &PushNotice, now_secs: i64) -> Self {
        Self {
            v: CONTENT_VERSION,
            kind: notice.kind,
            account: notice.account.clone(),
            repo: notice.item.as_ref().map(|i| i.repo.clone()),
            number: notice.item.as_ref().map(|i| i.number),
            title: notice
                .item
                .as_ref()
                .map(|i| i.title.chars().take(MAX_TITLE).collect()),
            count: notice.count,
            waiting: notice.waiting,
            ts: now_secs,
        }
    }
}

/// Seals `content` for the phone `device` with its device key.
///
/// # Errors
/// The random generator failed.
pub fn seal_content(
    key: &Key,
    device: &str,
    content: &PushContent,
) -> Result<String, crypto::CryptoError> {
    let json = serde_json::to_vec(content).map_err(|_| crypto::CryptoError::Malformed)?;
    crypto::seal(key, &aad_push(device), &json)
}

/// Opens a sealed push content (the phone's side; here for the tests and the local trial).
///
/// # Errors
/// The ciphertext does not open with `key` for `device`, or is no content.
pub fn open_content(
    key: &Key,
    device: &str,
    sealed: &str,
) -> Result<PushContent, crypto::CryptoError> {
    let plain = crypto::open(key, &aad_push(device), sealed)?;
    serde_json::from_slice(&plain).map_err(|_| crypto::CryptoError::Malformed)
}

/// One push to send: a phone's target and what goes with it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PushJob {
    pub device: String,
    pub target: PushTarget,
    pub kind: PushKind,
    /// Sealed [`PushContent`]; `None` for a content-free push.
    pub sealed: Option<String>,
}

/// `POST /v1/push` at the relay.
#[derive(Debug, Clone, Serialize)]
struct RelayPush<'a> {
    v: u8,
    platform: PushPlatform,
    env: PushEnv,
    token: &'a str,
    grant: &'a str,
    kind: PushKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    c: Option<&'a str>,
}

/// Why a push did not go out. Carries no token, grant or content.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PushError {
    /// The relay address is no https URL (http only for this machine).
    #[error("the relay address is not valid")]
    Address,
    /// The push service no longer knows the token (app removed, token renewed): forget it.
    #[error("the phone's push token is no longer valid")]
    Gone,
    /// The relay refused the grant (another relay, or its secret changed): forget the target.
    #[error("the relay refused the grant")]
    Grant,
    #[error("the relay limits pushes right now")]
    Rate,
    /// The relay cannot reach that platform (no key configured there).
    #[error("the relay cannot send to this platform")]
    Unavailable,
    #[error("the relay answered {0}")]
    Refused(u16),
    #[error("the relay is not reachable")]
    Network,
    /// The relay address could not be saved.
    #[error("the setting could not be saved")]
    Store,
}

impl PushError {
    /// The category the log and the settings see.
    #[must_use]
    pub const fn category(&self) -> &'static str {
        match self {
            Self::Address => "address",
            Self::Gone => "gone",
            Self::Grant => "grant",
            Self::Rate => "rate",
            Self::Unavailable => "unavailable",
            Self::Refused(_) => "refused",
            Self::Network => "network",
            Self::Store => "store",
        }
    }

    /// Whether the stored target is useless from now on and is dropped.
    #[must_use]
    pub const fn forgets_target(&self) -> bool {
        matches!(self, Self::Gone | Self::Grant)
    }
}

/// Checks a relay address: https, or http on this machine (a local relay for trials).
///
/// # Errors
/// [`PushError::Address`].
pub fn relay_address(text: &str) -> Result<Url, PushError> {
    let parsed = Url::parse(text.trim()).map_err(|_| PushError::Address)?;
    let loopback = matches!(parsed.host_str(), Some("127.0.0.1" | "localhost" | "[::1]"));
    let scheme_ok = parsed.scheme() == "https" || (parsed.scheme() == "http" && loopback);
    if !scheme_ok
        || parsed.host_str().is_none()
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.query().is_some()
        || parsed.fragment().is_some()
    {
        return Err(PushError::Address);
    }
    Ok(parsed)
}

/// The client of the push relay.
#[derive(Debug, Clone)]
pub struct PushClient {
    http: reqwest::Client,
    endpoint: String,
}

impl PushClient {
    /// # Errors
    /// The address is not valid, or no HTTP client could be built.
    pub fn new(relay: &str) -> Result<Self, PushError> {
        let base = relay_address(relay)?;
        let http = reqwest::Client::builder()
            .timeout(TIMEOUT)
            .redirect(reqwest::redirect::Policy::none())
            .user_agent(format!("Gitoodo/{}", crate::version()))
            .build()
            .map_err(|_| PushError::Network)?;
        Ok(Self {
            http,
            endpoint: format!("{}/v1/push", base.as_str().trim_end_matches('/')),
        })
    }

    /// Sends one push through the relay.
    ///
    /// # Errors
    /// See [`PushError`].
    pub async fn send(&self, job: &PushJob) -> Result<(), PushError> {
        let body = RelayPush {
            v: RELAY_VERSION,
            platform: job.target.platform,
            env: job.target.env,
            token: &job.target.token,
            grant: &job.target.grant,
            kind: job.kind,
            c: job.sealed.as_deref(),
        };
        let response = self
            .http
            .post(&self.endpoint)
            .json(&body)
            .send()
            .await
            .map_err(|_| PushError::Network)?;
        match response.status().as_u16() {
            200..=299 => Ok(()),
            403 => Err(PushError::Grant),
            410 => Err(PushError::Gone),
            429 => Err(PushError::Rate),
            503 => Err(PushError::Unavailable),
            other => Err(PushError::Refused(other)),
        }
    }
}

/// Sends `notice` to every phone that takes pushes, through the relay the settings name, and
/// forgets a target the relay calls useless. Returns how many pushes went out. Logs the device,
/// the kind and the outcome category, never a token or content.
pub async fn deliver(hub: &super::MobileHub, notice: &PushNotice, now_secs: i64) -> usize {
    let jobs = hub.push_jobs(notice, now_secs);
    if jobs.is_empty() {
        return 0;
    }
    let relay = hub.relay();
    let client = match PushClient::new(&relay) {
        Ok(client) => client,
        Err(err) => {
            tracing::warn!(
                event = "mobile_push_failed",
                component = "mobile",
                category = err.category()
            );
            return 0;
        }
    };
    let mut sent = 0;
    for job in &jobs {
        match client.send(job).await {
            Ok(()) => {
                sent += 1;
                tracing::info!(event = "mobile_push", component = "mobile", device = %job.device, kind = job.kind.as_str(), ok = true);
            }
            Err(err) => {
                tracing::warn!(event = "mobile_push", component = "mobile", device = %job.device, kind = job.kind.as_str(), ok = false, category = err.category());
                if err.forgets_target() {
                    hub.forget_push(&job.device, &job.target.token);
                }
            }
        }
    }
    sent
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::{body_partial_json, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn target() -> PushTarget {
        PushTarget {
            platform: PushPlatform::Apns,
            env: PushEnv::Sandbox,
            token: "a1b2".into(),
            grant: "grant_1".into(),
        }
    }

    fn notice() -> PushNotice {
        PushNotice {
            kind: PushKind::Question,
            account: "acc".into(),
            item: Some(PushItem {
                repo: "o/r".into(),
                number: 7,
                title: "x".repeat(300),
            }),
            count: 1,
            waiting: Some(3),
        }
    }

    #[test]
    fn content_opens_only_for_its_device_and_caps_the_title() {
        let key = Key::from_bytes([7; 32]);
        let content = PushContent::of(&notice(), 100);
        let sealed = seal_content(&key, "dev", &content).unwrap();
        let opened = open_content(&key, "dev", &sealed).unwrap();
        assert_eq!(opened.title.as_deref().map(str::len), Some(MAX_TITLE));
        assert_eq!(opened.repo.as_deref(), Some("o/r"));
        assert_eq!(opened.waiting, Some(3));
        assert!(open_content(&key, "other", &sealed).is_err());
        assert!(open_content(&Key::from_bytes([8; 32]), "dev", &sealed).is_err());
    }

    #[test]
    fn registration_needs_plain_token_and_grant() {
        let ok = PushRegistration {
            platform: PushPlatform::Fcm,
            env: PushEnv::Production,
            token: "abc:DEF-1_2".into(),
            grant: "g".into(),
        };
        assert!(ok.clone().target().is_some());
        for (token, grant) in [("", "g"), ("a b", "g"), ("a", ""), ("a", "g\n")] {
            let bad = PushRegistration {
                token: token.into(),
                grant: grant.into(),
                ..ok.clone()
            };
            assert!(bad.target().is_none(), "{token:?} {grant:?}");
        }
        let long = PushRegistration {
            token: "a".repeat(MAX_TOKEN + 1),
            ..ok
        };
        assert!(long.target().is_none());
    }

    #[test]
    fn relay_address_is_https_or_local_http() {
        assert!(relay_address("https://push.example").is_ok());
        assert!(relay_address("http://127.0.0.1:8080").is_ok());
        for bad in [
            "http://push.example",
            "ftp://x",
            "https://u:p@x",
            "https://x/?a=1",
            "nope",
        ] {
            assert_eq!(relay_address(bad), Err(PushError::Address), "{bad}");
        }
    }

    #[tokio::test]
    async fn send_posts_the_relay_request_and_maps_answers() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v1/push"))
            .and(body_partial_json(serde_json::json!({
                "v": 1, "platform": "apns", "env": "sandbox", "token": "a1b2",
                "grant": "grant_1", "kind": "question", "c": "sealed"
            })))
            .respond_with(ResponseTemplate::new(202))
            .expect(1)
            .mount(&server)
            .await;
        let client = PushClient::new(&server.uri()).unwrap();
        let job = PushJob {
            device: "dev".into(),
            target: target(),
            kind: PushKind::Question,
            sealed: Some("sealed".into()),
        };
        assert_eq!(client.send(&job).await, Ok(()));

        for (status, expected) in [
            (403, PushError::Grant),
            (410, PushError::Gone),
            (429, PushError::Rate),
            (503, PushError::Unavailable),
            (500, PushError::Refused(500)),
        ] {
            let server = MockServer::start().await;
            Mock::given(method("POST"))
                .respond_with(ResponseTemplate::new(status))
                .mount(&server)
                .await;
            let client = PushClient::new(&server.uri()).unwrap();
            assert_eq!(client.send(&job).await, Err(expected));
        }
    }

    #[tokio::test]
    async fn content_free_push_carries_no_ciphertext() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(202))
            .mount(&server)
            .await;
        let client = PushClient::new(&server.uri()).unwrap();
        let job = PushJob {
            device: "dev".into(),
            target: target(),
            kind: PushKind::Approval,
            sealed: None,
        };
        client.send(&job).await.unwrap();
        let requests = server.received_requests().await.unwrap();
        let body: serde_json::Value = serde_json::from_slice(&requests[0].body).unwrap();
        assert!(body.get("c").is_none(), "{body}");
        assert_eq!(body["kind"], "approval");
    }

    #[tokio::test]
    async fn deliver_sends_to_each_phone_and_forgets_a_gone_token() {
        use crate::mobile::MobileHub;
        use crate::secrets::{MemoryStore, SecretStore as _, Token};
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(body_partial_json(serde_json::json!({ "token": "gone" })))
            .respond_with(ResponseTemplate::new(410))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(body_partial_json(serde_json::json!({ "token": "live" })))
            .respond_with(ResponseTemplate::new(202))
            .mount(&server)
            .await;
        let dir = tempfile::tempdir().unwrap();
        let secrets = std::sync::Arc::new(MemoryStore::new());
        let device = |id: &str, token: &str| crate::store::mobile::PairedDevice {
            id: id.into(),
            name: id.into(),
            paired_at: 1,
            last_seen: 1,
            push: Some(PushTarget {
                token: token.into(),
                ..target()
            }),
            push_enabled: true,
            push_preview: true,
        };
        let registry = crate::store::mobile::MobileRegistry {
            port: None,
            devices: vec![device("a", "gone"), device("b", "live")],
            push_relay: Some(server.uri()),
            ..Default::default()
        };
        crate::store::mobile::save_mobile(dir.path(), &registry).unwrap();
        for id in ["a", "b"] {
            let key = Key::from_bytes([1; 32]);
            secrets
                .set(
                    &crate::mobile::key_account(id),
                    &Token::new(key.to_text().as_str()),
                )
                .unwrap();
        }
        let hub = MobileHub::load(dir.path().to_path_buf(), secrets).unwrap();
        assert_eq!(deliver(&hub, &notice(), 5).await, 1);
        let devices = hub.devices();
        assert!(devices[0].push.is_none(), "gone token dropped");
        assert!(devices[1].push.is_some());
        // The relay saw ciphertext only: no repo name or title in any request.
        for request in server.received_requests().await.unwrap() {
            let body = String::from_utf8(request.body).unwrap();
            assert!(!body.contains("o/r") && !body.contains("xxx"), "{body}");
        }
    }
}
