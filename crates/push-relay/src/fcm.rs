//! Firebase Cloud Messaging, HTTP v1 API: `POST /v1/projects/<id>/messages:send` with an access
//! token the service account's signed assertion buys at its `token_uri`. The message carries data
//! only; the app opens the ciphertext and shows the notification itself.

use crate::jwt::{KeyError, Rs256};
use crate::{Kind, SendError};
use serde::Deserialize;
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const API_URL: &str = "https://fcm.googleapis.com";
const SCOPE: &str = "https://www.googleapis.com/auth/firebase.messaging";
/// Renew the access token this long before it expires.
const MARGIN: Duration = Duration::from_secs(120);

/// The fields of the service account JSON file the relay reads.
#[derive(Clone, Deserialize)]
pub struct ServiceAccount {
    pub project_id: String,
    pub client_email: String,
    pub private_key: String,
    pub token_uri: String,
}

impl std::fmt::Debug for ServiceAccount {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ServiceAccount")
            .field("project_id", &self.project_id)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone)]
pub struct FcmConfig {
    pub account: ServiceAccount,
    pub api_url: String,
}

#[derive(Debug)]
pub struct Fcm {
    http: reqwest::Client,
    signer: Rs256,
    client_email: String,
    token_uri: String,
    send_url: String,
    access: Mutex<Option<(String, Instant)>>,
}

#[derive(Deserialize)]
struct AccessToken {
    access_token: String,
    #[serde(default = "an_hour")]
    expires_in: u64,
}

const fn an_hour() -> u64 {
    3600
}

/// The FCM message: data for the app and high priority, so it wakes the app to show it.
#[must_use]
pub fn message(token: &str, kind: Kind, sealed: Option<&str>) -> serde_json::Value {
    let mut data = serde_json::json!({ "gitoodo": "1", "k": kind.as_str() });
    if let Some(sealed) = sealed {
        data["c"] = sealed.into();
    }
    serde_json::json!({
        "message": {
            "token": token,
            "data": data,
            "android": { "priority": "HIGH", "ttl": "86400s", "collapse_key": kind.as_str() },
        }
    })
}

impl Fcm {
    /// # Errors
    /// The service account's key is no RSA PKCS#8 key.
    pub fn new(config: FcmConfig, http: reqwest::Client) -> Result<Self, KeyError> {
        let account = config.account;
        Ok(Self {
            signer: Rs256::from_pem(&account.private_key)?,
            http,
            client_email: account.client_email,
            token_uri: account.token_uri,
            send_url: format!(
                "{}/v1/projects/{}/messages:send",
                config.api_url.trim_end_matches('/'),
                account.project_id
            ),
            access: Mutex::new(None),
        })
    }

    async fn access_token(&self) -> Result<String, SendError> {
        {
            let cached = self
                .access
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some((token, until)) = cached.as_ref()
                && Instant::now() < *until
            {
                return Ok(token.clone());
            }
        }
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let assertion = self
            .signer
            .sign(&serde_json::json!({
                "iss": self.client_email,
                "scope": SCOPE,
                "aud": self.token_uri,
                "iat": now,
                "exp": now + 3600,
            }))
            .map_err(|_| SendError::Upstream)?;
        // The assertion is base64url and dots: nothing in it needs form encoding.
        let body = format!(
            "grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Ajwt-bearer&assertion={assertion}"
        );
        let response = self
            .http
            .post(&self.token_uri)
            .header("content-type", "application/x-www-form-urlencoded")
            .body(body)
            .send()
            .await
            .map_err(|_| SendError::Upstream)?;
        if !response.status().is_success() {
            return Err(SendError::Upstream);
        }
        let token: AccessToken = response.json().await.map_err(|_| SendError::Upstream)?;
        let life = Duration::from_secs(token.expires_in).saturating_sub(MARGIN);
        *self
            .access
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some((token.access_token.clone(), Instant::now() + life));
        Ok(token.access_token)
    }

    /// Sends one push.
    ///
    /// # Errors
    /// [`SendError::Gone`] when Firebase no longer knows the token, [`SendError::Rate`] when it
    /// throttles, [`SendError::Upstream`] otherwise.
    pub async fn send(
        &self,
        token: &str,
        kind: Kind,
        sealed: Option<&str>,
    ) -> Result<(), SendError> {
        let access = self.access_token().await?;
        let response = self
            .http
            .post(&self.send_url)
            .bearer_auth(access)
            .json(&message(token, kind, sealed))
            .send()
            .await
            .map_err(|_| SendError::Upstream)?;
        let status = response.status().as_u16();
        if status == 200 {
            return Ok(());
        }
        let text = response.text().await.unwrap_or_default();
        match status {
            // The token is the only part of the message that comes from outside: a refused one
            // (unknown, malformed, of another project) is useless from now on.
            404 => Err(SendError::Gone),
            400 | 403
                if text.contains("UNREGISTERED")
                    || text.contains("INVALID_ARGUMENT")
                    || text.contains("SENDER_ID_MISMATCH") =>
            {
                Err(SendError::Gone)
            }
            429 => Err(SendError::Rate),
            401 => {
                *self
                    .access
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
                Err(SendError::Upstream)
            }
            _ => Err(SendError::Upstream),
        }
    }
}
