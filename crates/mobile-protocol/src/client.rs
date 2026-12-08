//! The phone's HTTP client of the desktop's access (`docs/mobile.md`, "Protocol"): sends what
//! [`crate::phone`] seals to the address the scanned code named, or through the relay when the
//! desktop is not in reach ([`crate::route`]), and opens the answers. The native phone app
//! (`src-mobile`) calls it from its Tauri commands; the page keeps its own client in
//! `src/mobile/client.ts`.

use crate::compat::{self, VERSION, negotiate};
use crate::phone::{self, Link, Paired, Refusal};
use crate::relay::Grant;
use crate::route::{self, LOCAL_WAIT, Route};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// How long the phone waits for the desktop to accept a connection.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// How long one request may take in all; an answer posts to the forge before the desktop replies.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(60);
/// How long the phone waits for the relay to accept a connection.
const RELAY_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// The relay gives the desktop 30 seconds (`relay::CALL_TIMEOUT_SECS`) and answers `timeout`
/// after that; the phone waits a little longer for that answer.
const RELAY_TIMEOUT: Duration = Duration::from_secs(40);
/// How long an idle connection to the relay is kept: one left over from another network after a
/// switch between Wi-Fi and mobile data is not used for long.
const RELAY_IDLE: Duration = Duration::from_secs(20);
/// How long pairing keeps trying a desktop it cannot reach. The first connection into the local
/// network brings up iOS's "Local Network" question and fails while it shows; the scan must not
/// be repeated after "Allow". A request that never reached the desktop leaves its offer open.
const PAIR_PATIENCE: Duration = Duration::from_secs(60);
/// The pause between two tries.
const PAIR_RETRY: Duration = Duration::from_secs(1);

/// Why a request got no reply from the desktop's access.
enum Failure {
    /// The request never reached the desktop: no connection, or something else answered at its
    /// address. The same sealed request may go the other way.
    NotSent,
    /// The connection broke after the request went out: the desktop may have run it.
    Unreachable,
    /// The desktop answered with a refusal.
    Refused(Refusal),
}

impl From<Failure> for Refusal {
    fn from(failure: Failure) -> Self {
        match failure {
            Failure::NotSent | Failure::Unreachable => Self::new("network"),
            Failure::Refused(refusal) => refusal,
        }
    }
}

/// Which way the last calls took, shared by the client's clones.
#[derive(Debug)]
struct Way {
    last: Route,
    /// When the local address last failed to take a call.
    local_failed: Option<Instant>,
}

/// Whether pairing tries again after a connection failed: within [`PAIR_PATIENCE`] of the first
/// try and while the offer (`expiry`, unix seconds) is valid at `now_ms`.
#[must_use]
pub fn pair_again(elapsed: Duration, expiry: i64, now_ms: i64) -> bool {
    elapsed < PAIR_PATIENCE && now_ms / 1000 < expiry
}

/// One client for the app's lifetime; requests run one by one or side by side, and its clones
/// share the spoken version and the way the calls take.
#[derive(Debug, Clone)]
pub struct Client {
    /// The desktop's local address when nothing else is there to try.
    http: reqwest::Client,
    /// The local address when the relay can take over: a short connection wait, and a new
    /// connection for every call, so one left over from another network never stalls a call.
    quick: reqwest::Client,
    /// The relay; `None` when this device could not build a client for it.
    relay: Option<reqwest::Client>,
    /// The protocol version the paired desktop takes (`docs/mobile.md`, "Compatibility"): this
    /// build's, or an older one a desktop before the compatibility window insists on.
    spoken: Arc<AtomicU8>,
    way: Arc<Mutex<Way>>,
}

impl Client {
    /// # Errors
    /// `malformed` when the HTTP client cannot be built.
    pub fn new() -> Result<Self, Refusal> {
        let local = |connect: Duration| {
            reqwest::Client::builder()
                // The desktop is in the local network: never through a configured proxy.
                .no_proxy()
                .connect_timeout(connect)
                .timeout(REQUEST_TIMEOUT)
                .redirect(reqwest::redirect::Policy::none())
        };
        let http = local(CONNECT_TIMEOUT)
            .build()
            .map_err(|_| Refusal::new("malformed"))?;
        let quick = local(LOCAL_WAIT)
            .pool_max_idle_per_host(0)
            .build()
            .map_err(|_| Refusal::new("malformed"))?;
        Ok(Self {
            http,
            quick,
            relay: relay_client(),
            spoken: Arc::new(AtomicU8::new(VERSION)),
            way: Arc::new(Mutex::new(Way {
                last: Route::Local,
                local_failed: None,
            })),
        })
    }

    /// The protocol version the calls go out in.
    #[must_use]
    pub fn spoken(&self) -> u8 {
        self.spoken.load(Ordering::Relaxed)
    }

    /// The way the last call reached the desktop.
    #[must_use]
    pub fn route(&self) -> Route {
        self.way.lock().unwrap_or_else(PoisonError::into_inner).last
    }

    async fn post(
        http: &reqwest::Client,
        url: &str,
        body: &serde_json::Value,
    ) -> Result<serde_json::Value, Failure> {
        let response = http.post(url).json(body).send().await.map_err(|err| {
            if err.is_connect() {
                Failure::NotSent
            } else {
                Failure::Unreachable
            }
        })?;
        let ok = response.status().is_success();
        let payload: Option<serde_json::Value> = response.json().await.ok();
        if ok {
            payload.ok_or_else(|| Failure::Refused(Refusal::new("malformed")))
        } else if payload.as_ref().and_then(|p| p.get("error")).is_some() {
            Err(Failure::Refused(phone::refusal_of(payload.as_ref())))
        } else {
            // Not the desktop's access: another device has its address in this network.
            Err(Failure::NotSent)
        }
    }

    /// Sends a sealed call through the relay. Its own refusals (`forbidden`, `unavailable`, …)
    /// mean the desktop never saw the call; only `timeout` leaves that open.
    async fn post_relay(
        &self,
        relay: &reqwest::Client,
        paired: &Paired,
        grant: &Grant,
        body: &serde_json::Value,
    ) -> Result<serde_json::Value, Failure> {
        let bearer = paired.relay_bearer(grant).map_err(|_| Failure::NotSent)?;
        let response = relay
            .post(route::call_url(grant))
            .bearer_auth(bearer.to_text().as_str())
            .json(body)
            .send()
            .await
            .map_err(|err| {
                if err.is_connect() {
                    Failure::NotSent
                } else {
                    Failure::Unreachable
                }
            })?;
        let status = response.status();
        if status.is_success() {
            return response
                .json()
                .await
                .map_err(|_| Failure::Refused(Refusal::new("malformed")));
        }
        if status == reqwest::StatusCode::GATEWAY_TIMEOUT {
            Err(Failure::Unreachable)
        } else {
            Err(Failure::NotSent)
        }
    }

    /// Sends one sealed call the ways [`route::order`] names, the next one only while the call
    /// has not reached the desktop, and remembers the way that worked.
    async fn send(
        &self,
        paired: &Paired,
        now: i64,
        body: &serde_json::Value,
    ) -> Result<serde_json::Value, Failure> {
        let relay = self
            .relay
            .as_ref()
            .zip(paired.grant.as_ref().filter(|g| route::usable(g, now)));
        let ways = {
            let way = self.way.lock().unwrap_or_else(PoisonError::into_inner);
            route::order(
                relay.is_some(),
                way.last,
                way.local_failed.map(|at| at.elapsed()),
            )
        };
        let local = format!("{}/api/call", paired.base);
        for way in ways {
            let result = match (way, relay) {
                (Route::Local, Some(_)) => Self::post(&self.quick, &local, body).await,
                (Route::Local, None) => Self::post(&self.http, &local, body).await,
                (Route::Relay, Some((client, grant))) => {
                    self.post_relay(client, paired, grant, body).await
                }
                (Route::Relay, None) => continue,
            };
            let mut state = self.way.lock().unwrap_or_else(PoisonError::into_inner);
            match result {
                Err(Failure::NotSent) => {
                    if way == Route::Local {
                        state.local_failed = Some(Instant::now());
                    }
                }
                Err(Failure::Unreachable) => return Err(Failure::Unreachable),
                answered => {
                    state.last = way;
                    if way == Route::Local {
                        state.local_failed = None;
                    }
                    return answered;
                }
            }
        }
        Err(Failure::NotSent)
    }

    /// Pairs with the desktop the scanned `link` names, under `name`, at `now_ms`.
    ///
    /// # Errors
    /// The categories of [`phone::start_pairing`], `network` when the desktop is not reachable,
    /// and the desktop's refusal (`pairing`, `full`, `clock`, `outdated`, …).
    /// A desktop it cannot reach is tried again every second for up to a minute while the offer
    /// is valid ([`pair_again`]), as long as iOS's "Local Network" question may be up.
    pub async fn pair(&self, link: &Link, name: &str, now_ms: i64) -> Result<Paired, Refusal> {
        let started = Instant::now();
        loop {
            let elapsed = started.elapsed();
            let now = now_ms.saturating_add(i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX));
            let start = phone::start_pairing(&link.offer, name, now)?;
            let url = format!("{}/api/pair", link.base);
            match Self::post(&self.http, &url, &start.body).await {
                Ok(reply) => {
                    let paired = phone::finish_pairing(start, &link.base, &reply)?;
                    // The version `start_pairing` agreed on with the offer.
                    if let Ok(spoken) = negotiate(link.offer.v, link.offer.m) {
                        self.spoken.store(spoken, Ordering::Relaxed);
                    }
                    return Ok(paired);
                }
                Err(Failure::NotSent | Failure::Unreachable)
                    if pair_again(started.elapsed(), link.offer.x, now) =>
                {
                    tokio::time::sleep(PAIR_RETRY).await;
                }
                Err(failure) => return Err(failure.into()),
            }
        }
    }

    /// Registers the phone's push `token` at `relay` (`POST /v1/register`, `docs/mobile.md`,
    /// "Push") and returns the relay's grant for it. `platform` is `apns` or `fcm`, `env`
    /// `production` or `sandbox`.
    ///
    /// # Errors
    /// `network` when the relay is not reachable, its refusal (`rate`, `malformed`, …), and
    /// `malformed` for an answer without a grant.
    pub async fn register_push(
        &self,
        relay: &str,
        platform: &str,
        env: &str,
        token: &str,
    ) -> Result<String, Refusal> {
        let body = serde_json::json!({ "v": 1, "platform": platform, "env": env, "token": token });
        let url = format!("{relay}/v1/register");
        let reply = Self::post(&self.http, &url, &body).await?;
        reply
            .get("grant")
            .and_then(serde_json::Value::as_str)
            .filter(|grant| !grant.is_empty())
            .map(str::to_owned)
            .ok_or_else(|| Refusal::new("malformed"))
    }

    /// Runs `op` with `args` on the paired desktop at `now_ms` and returns the reply's data.
    ///
    /// A desktop before the compatibility window that refuses the version gets the call again in
    /// the next older one this build speaks ([`phone::step_down`]); the version that worked is
    /// kept. A `sync` reply always names the desktop's range and capabilities
    /// ([`compat::complete_sync`]), and a desktop that speaks a newer version than the one in use
    /// is spoken to in that one from the next call.
    ///
    /// # Errors
    /// The categories of [`phone::seal_call`] and [`phone::open_reply`], `network` when the
    /// desktop is reachable neither at its address nor through the relay, and the desktop's refusal of the request (`unpaired`, `clock`,
    /// `replay`, `outdated`, `desktop_outdated`, …).
    pub async fn call(
        &self,
        paired: &Paired,
        op: &str,
        args: &serde_json::Value,
        now_ms: i64,
    ) -> Result<serde_json::Value, Refusal> {
        let now = now_ms.div_euclid(1000);
        let mut spoken = self.spoken();
        loop {
            let id = phone::call_id()?;
            let body = phone::seal_call_as(paired, spoken, &id, now_ms, op, args)?;
            match self.send(paired, now, &body).await {
                Ok(reply) => {
                    let mut data = phone::open_reply(paired, &id, &reply)?;
                    if op == "sync" {
                        compat::complete_sync(&mut data, spoken);
                        let range = data
                            .get("protocol")
                            .cloned()
                            .and_then(|p| serde_json::from_value::<compat::Protocol>(p).ok());
                        if let Some(Ok(newer)) = range.map(|p| negotiate(p.version, Some(p.min))) {
                            spoken = newer;
                        }
                    }
                    self.spoken.store(spoken, Ordering::Relaxed);
                    return Ok(data);
                }
                Err(Failure::Refused(refusal)) => match phone::step_down(&refusal, spoken) {
                    Some(lower) => spoken = lower,
                    None => return Err(phone::final_refusal(refusal)),
                },
                Err(failure) => return Err(failure.into()),
            }
        }
    }
}

/// The relay's client: through a configured proxy if there is one. Android's system roots are read
/// from its certificate folders, as the platform verifier there needs the app's Java side.
fn relay_client() -> Option<reqwest::Client> {
    let builder = reqwest::Client::builder()
        .connect_timeout(RELAY_CONNECT_TIMEOUT)
        .timeout(RELAY_TIMEOUT)
        .pool_idle_timeout(RELAY_IDLE)
        .redirect(reqwest::redirect::Policy::none());
    #[cfg(target_os = "android")]
    let builder = builder.tls_certs_only(android_roots());
    builder.build().ok()
}

/// The system's trusted roots: updated through the Conscrypt module since Android 14, in
/// `/system` before.
#[cfg(target_os = "android")]
fn android_roots() -> Vec<reqwest::Certificate> {
    [
        "/apex/com.android.conscrypt/cacerts",
        "/system/etc/security/cacerts",
    ]
    .iter()
    .find_map(|dir| {
        let roots: Vec<_> = std::fs::read_dir(dir)
            .ok()?
            .flatten()
            .filter_map(|entry| std::fs::read(entry.path()).ok())
            .filter_map(|pem| reqwest::Certificate::from_pem(&pem).ok())
            .collect();
        (!roots.is_empty()).then_some(roots)
    })
    .unwrap_or_default()
}

#[cfg(test)]
mod tests;
