//! Push relay of Gitoodo (#1897).
//!
//! The desktop app tells a paired phone's app about a new question or approval. Pushing to a
//! phone takes keys of Apple's and Google's push services, which must not ship in an app anyone
//! can unpack; the relay holds them and passes requests on. It keeps nothing on disk.
//!
//! - `POST /v1/register` `{v, platform, env, token}` from the phone's app: answers a grant, an
//!   HMAC of the relay over the push token. The app hands token and grant to the desktop at
//!   pairing (or with the `push` op); the desktop keeps them in `mobile.json`.
//! - `POST /v1/push` `{v, platform, env, token, grant, kind, c?}` from the desktop: sends one push
//!   when the grant fits the token. `c` is the content sealed with the pairing's device key, which
//!   only the phone holds; without it the push says "new question" only.
//!
//! What the relay sees: push tokens, grants, the kind and ciphertext; never a repository, a
//! question, an account or a key of the pairing. It logs kind, platform and outcome only.
//! Rate limits per sender address and per phone keep it from serving floods (`limit`).
//! Protocol, data flow and operation: `docs/mobile.md`, "Push".

pub mod apns;
pub mod config;
pub mod fcm;
pub mod http;
pub mod jwt;
pub mod limit;

use http::{Request, Response};
use limit::{Limits, Scope};
use ring::hmac;
use serde::{Deserialize, Serialize};
use std::io::Write as _;
use std::net::IpAddr;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Version of the relay protocol.
pub const VERSION: u8 = 1;
/// Longest push token taken; APNs tokens have 64 hex digits, FCM tokens about 160 characters.
const MAX_TOKEN: usize = 4096;
/// Longest sealed content; APNs and FCM take 4 KB per message.
pub const MAX_SEALED: usize = 3072;
const TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Platform {
    Apns,
    Fcm,
}

impl Platform {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Apns => "apns",
            Self::Fcm => "fcm",
        }
    }
}

/// APNs environment of a token (development builds get sandbox tokens); FCM ignores it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Env {
    #[default]
    Production,
    Sandbox,
}

impl Env {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Production => "production",
            Self::Sandbox => "sandbox",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Question,
    Approval,
}

impl Kind {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Question => "question",
            Self::Approval => "approval",
        }
    }
}

/// Why a push service did not take a push.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SendError {
    /// The service no longer knows the token.
    #[error("token gone")]
    Gone,
    #[error("throttled")]
    Rate,
    #[error("push service failed")]
    Upstream,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RegisterBody {
    v: u8,
    platform: Platform,
    #[serde(default)]
    env: Env,
    token: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct PushBody {
    v: u8,
    platform: Platform,
    #[serde(default)]
    env: Env,
    token: String,
    grant: String,
    kind: Kind,
    #[serde(default)]
    c: Option<String>,
}

/// Whether `token` has the form of the platform's push tokens: hex for APNs (it goes into the
/// request path there), the FCM token alphabet otherwise.
fn token_ok(platform: Platform, token: &str) -> bool {
    !token.is_empty()
        && token.len() <= MAX_TOKEN
        && match platform {
            Platform::Apns => token.bytes().all(|b| b.is_ascii_hexdigit()),
            Platform::Fcm => token
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_:.".contains(&b)),
        }
}

fn sealed_ok(sealed: &str) -> bool {
    !sealed.is_empty()
        && sealed.len() <= MAX_SEALED
        && sealed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
}

/// One log line on stderr: JSON with the event and its fields, never a token, grant or content.
pub fn log(event: &str, fields: &[(&str, &str)]) {
    let mut line = serde_json::Map::new();
    line.insert("event".into(), event.into());
    for (name, value) in fields {
        line.insert((*name).into(), (*value).into());
    }
    let _ = writeln!(std::io::stderr(), "{}", serde_json::Value::Object(line));
}

/// The relay: grants, limits and the push services it is configured for.
#[derive(Debug)]
pub struct Relay {
    secret: hmac::Key,
    apns: Option<apns::Apns>,
    fcm: Option<fcm::Fcm>,
    trust_proxy: bool,
    limits: Mutex<Limits>,
}

impl Relay {
    /// # Errors
    /// A push key cannot be read, or no HTTP client could be built.
    pub fn new(config: config::Config) -> Result<Self, config::ConfigError> {
        let http = reqwest::Client::builder()
            .timeout(TIMEOUT)
            .redirect(reqwest::redirect::Policy::none())
            .user_agent(concat!("gitoodo-push-relay/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|_| config::ConfigError::Http)?;
        let apns = config
            .apns
            .map(|c| apns::Apns::new(c, http.clone()))
            .transpose()
            .map_err(|_| config::ConfigError::Key("APNs"))?;
        let fcm = config
            .fcm
            .map(|c| fcm::Fcm::new(c, http))
            .transpose()
            .map_err(|_| config::ConfigError::Key("FCM"))?;
        Ok(Self {
            secret: hmac::Key::new(hmac::HMAC_SHA256, &config.secret),
            apns,
            fcm,
            trust_proxy: config.trust_proxy,
            limits: Mutex::new(Limits::new(config.quotas)),
        })
    }

    #[must_use]
    pub const fn trust_proxy(&self) -> bool {
        self.trust_proxy
    }

    fn grant_input(platform: Platform, env: Env, token: &str) -> String {
        format!(
            "gitoodo-push-relay grant v1\n{}\n{}\n{token}",
            platform.as_str(),
            env.as_str()
        )
    }

    /// The grant for a push token: base64url of the relay's HMAC over platform, env and token.
    #[must_use]
    pub fn grant(&self, platform: Platform, env: Env, token: &str) -> String {
        use base64::Engine as _;
        let tag = hmac::sign(
            &self.secret,
            Self::grant_input(platform, env, token).as_bytes(),
        );
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(tag.as_ref())
    }

    fn grant_fits(&self, platform: Platform, env: Env, token: &str, grant: &str) -> bool {
        use base64::Engine as _;
        let Ok(tag) = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(grant) else {
            return false;
        };
        hmac::verify(
            &self.secret,
            Self::grant_input(platform, env, token).as_bytes(),
            &tag,
        )
        .is_ok()
    }

    const fn serves(&self, platform: Platform) -> bool {
        match platform {
            Platform::Apns => self.apns.is_some(),
            Platform::Fcm => self.fcm.is_some(),
        }
    }

    fn allow(&self, scope: Scope, key: &str) -> bool {
        self.limits
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .allow(scope, key, Instant::now())
    }

    /// Answers one request from `peer`.
    pub async fn handle(&self, request: &Request, peer: IpAddr) -> Response {
        match (request.method.as_str(), request.path.as_str()) {
            ("GET", "/health") => Response::json(
                200,
                serde_json::json!({
                    "v": VERSION,
                    "apns": self.apns.is_some(),
                    "fcm": self.fcm.is_some(),
                }),
            ),
            ("POST", "/v1/register") => self.register(&request.body, peer),
            ("POST", "/v1/push") => self.push(&request.body, peer).await,
            (_, "/health" | "/v1/register" | "/v1/push") => Response::error(405, "method"),
            _ => Response::error(404, "path"),
        }
    }

    fn register(&self, body: &[u8], peer: IpAddr) -> Response {
        if !self.allow(Scope::RegisterPeer, &peer.to_string()) {
            log("register", &[("outcome", "rate")]);
            return Response::error(429, "rate");
        }
        let Ok(body) = serde_json::from_slice::<RegisterBody>(body) else {
            return Response::error(400, "malformed");
        };
        if body.v != VERSION || !token_ok(body.platform, &body.token) {
            return Response::error(400, "malformed");
        }
        if !self.serves(body.platform) {
            return Response::error(503, "unavailable");
        }
        log(
            "register",
            &[("platform", body.platform.as_str()), ("outcome", "ok")],
        );
        Response::json(
            200,
            serde_json::json!({
                "v": VERSION,
                "grant": self.grant(body.platform, body.env, &body.token),
            }),
        )
    }

    async fn push(&self, body: &[u8], peer: IpAddr) -> Response {
        if !self.allow(Scope::PushPeer, &peer.to_string()) {
            log("push", &[("outcome", "rate")]);
            return Response::error(429, "rate");
        }
        let Ok(body) = serde_json::from_slice::<PushBody>(body) else {
            return Response::error(400, "malformed");
        };
        if body.v != VERSION
            || !token_ok(body.platform, &body.token)
            || body.c.as_deref().is_some_and(|c| !sealed_ok(c))
        {
            return Response::error(400, "malformed");
        }
        // Only a token the relay granted to an app, in the hands the app gave it to.
        if !self.grant_fits(body.platform, body.env, &body.token, &body.grant) {
            log(
                "push",
                &[("platform", body.platform.as_str()), ("outcome", "grant")],
            );
            return Response::error(403, "grant");
        }
        if !self.allow(Scope::PushTarget, &body.grant) {
            log(
                "push",
                &[("platform", body.platform.as_str()), ("outcome", "rate")],
            );
            return Response::error(429, "rate");
        }
        let sealed = body.c.as_deref();
        let result = match body.platform {
            Platform::Apns => match &self.apns {
                Some(apns) => apns.send(body.env, &body.token, body.kind, sealed).await,
                None => return Response::error(503, "unavailable"),
            },
            Platform::Fcm => match &self.fcm {
                Some(fcm) => fcm.send(&body.token, body.kind, sealed).await,
                None => return Response::error(503, "unavailable"),
            },
        };
        let (response, outcome) = match result {
            Ok(()) => (
                Response::json(202, serde_json::json!({ "v": VERSION })),
                "ok",
            ),
            Err(SendError::Gone) => (Response::error(410, "gone"), "gone"),
            Err(SendError::Rate) => (Response::error(429, "rate"), "upstream_rate"),
            Err(SendError::Upstream) => (Response::error(502, "upstream"), "upstream"),
        };
        log(
            "push",
            &[
                ("platform", body.platform.as_str()),
                ("kind", body.kind.as_str()),
                ("content", if sealed.is_some() { "sealed" } else { "none" }),
                ("outcome", outcome),
            ],
        );
        response
    }
}

#[cfg(test)]
mod tests;
