//! Apple Push Notification service: `POST /3/device/<token>` over HTTP/2 with a provider token
//! (ES256 JWT of the developer account's push key), renewed every 40 minutes.

use crate::jwt::{Es256, KeyError};
use crate::{Env, Kind, SendError};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const PRODUCTION_URL: &str = "https://api.push.apple.com";
pub const SANDBOX_URL: &str = "https://api.sandbox.push.apple.com";
/// Apple accepts a provider token for an hour and refuses renewals more often than every 20 min.
const TOKEN_LIFE: Duration = Duration::from_secs(40 * 60);
/// A push not delivered within a day is dropped: by then the question is in the app anyway.
const EXPIRATION_SECS: u64 = 24 * 60 * 60;

/// The relay's APNs settings.
#[derive(Debug, Clone)]
pub struct ApnsConfig {
    /// The `.p8` push key (PKCS#8 PEM).
    pub key_pem: String,
    pub key_id: String,
    pub team_id: String,
    /// The app's bundle identifier.
    pub topic: String,
    pub production_url: String,
    pub sandbox_url: String,
}

#[derive(Debug)]
pub struct Apns {
    http: reqwest::Client,
    signer: Es256,
    key_id: String,
    team_id: String,
    topic: String,
    production_url: String,
    sandbox_url: String,
    token: Mutex<Option<(String, Instant)>>,
}

/// The APNs body: an alert the app localizes, and the relay's own key with the kind and the
/// ciphertext the app's notification extension opens (`mutable-content`).
#[must_use]
pub fn payload(kind: Kind, sealed: Option<&str>) -> serde_json::Value {
    let mut aps = serde_json::json!({
        "alert": {
            "title-loc-key": "GITOODO_PUSH_TITLE",
            "loc-key": match kind {
                Kind::Question => "GITOODO_PUSH_QUESTION",
                Kind::Approval => "GITOODO_PUSH_APPROVAL",
            },
        },
        "sound": "default",
        "thread-id": kind.as_str(),
    });
    let mut gitoodo = serde_json::json!({ "v": 1, "k": kind.as_str() });
    if let Some(sealed) = sealed {
        aps["mutable-content"] = 1.into();
        gitoodo["c"] = sealed.into();
    }
    serde_json::json!({ "aps": aps, "gitoodo": gitoodo })
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

impl Apns {
    /// # Errors
    /// The push key is no P-256 PKCS#8 key.
    pub fn new(config: ApnsConfig, http: reqwest::Client) -> Result<Self, KeyError> {
        Ok(Self {
            signer: Es256::from_pem(&config.key_pem)?,
            http,
            key_id: config.key_id,
            team_id: config.team_id,
            topic: config.topic,
            production_url: config.production_url.trim_end_matches('/').to_owned(),
            sandbox_url: config.sandbox_url.trim_end_matches('/').to_owned(),
            token: Mutex::new(None),
        })
    }

    fn provider_token(&self) -> Result<String, SendError> {
        let mut cached = self
            .token
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((token, at)) = cached.as_ref()
            && at.elapsed() < TOKEN_LIFE
        {
            return Ok(token.clone());
        }
        let token = self
            .signer
            .sign(
                serde_json::json!({ "kid": self.key_id }),
                &serde_json::json!({ "iss": self.team_id, "iat": unix_now() }),
            )
            .map_err(|_| SendError::Upstream)?;
        *cached = Some((token.clone(), Instant::now()));
        Ok(token)
    }

    fn drop_provider_token(&self) {
        *self
            .token
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
    }

    /// Sends one push.
    ///
    /// # Errors
    /// [`SendError::Gone`] when Apple no longer knows the token, [`SendError::Rate`] when it
    /// throttles, [`SendError::Upstream`] otherwise.
    pub async fn send(
        &self,
        env: Env,
        token: &str,
        kind: Kind,
        sealed: Option<&str>,
    ) -> Result<(), SendError> {
        let base = match env {
            Env::Production => &self.production_url,
            Env::Sandbox => &self.sandbox_url,
        };
        let bearer = self.provider_token()?;
        let response = self
            .http
            .post(format!("{base}/3/device/{token}"))
            .header("authorization", format!("bearer {bearer}"))
            .header("apns-topic", &self.topic)
            .header("apns-push-type", "alert")
            .header("apns-priority", "10")
            .header(
                "apns-expiration",
                (unix_now() + EXPIRATION_SECS).to_string(),
            )
            .json(&payload(kind, sealed))
            .send()
            .await
            .map_err(|_| SendError::Upstream)?;
        let status = response.status().as_u16();
        if status == 200 {
            return Ok(());
        }
        let reason = response
            .json::<serde_json::Value>()
            .await
            .ok()
            .and_then(|v| v.get("reason").and_then(|r| r.as_str()).map(str::to_owned))
            .unwrap_or_default();
        match (status, reason.as_str()) {
            (410, _) | (400, "BadDeviceToken" | "DeviceTokenNotForTopic") => Err(SendError::Gone),
            (429, _) => Err(SendError::Rate),
            (403, "ExpiredProviderToken" | "InvalidProviderToken") => {
                self.drop_provider_token();
                Err(SendError::Upstream)
            }
            _ => Err(SendError::Upstream),
        }
    }
}
