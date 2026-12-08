//! The desktop's outbound socket to the remote relay (#2127, `docs/mobile.md`, "Remote access
//! relay"): it keeps one authenticated WebSocket to `/v1/desktop` while the hub has a relay
//! registration, publishes the paired phones' verifiers, runs every forwarded call through the
//! same path as the local network ([`server::answer_call`]) and reconnects with backoff.
//!
//! The socket carries only sealed calls and replies; a call the desktop cannot open gets no
//! reply, so the relay answers the phone with its timeout and never confirms anything.

use super::server::{self, MobileBackend, Transport};
use super::{MobileHub, RelayRegistration};
use futures_util::{SinkExt as _, StreamExt as _};
use gitoodo_mobile_protocol::relay::{
    CallFrame, GrantSnapshot, MAX_FRAME_BYTES, MAX_OUTSTANDING, RegisteredGrant, ReplyFrame,
    SnapshotReady,
};
use serde::Serialize;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio::sync::{Semaphore, mpsc, watch};
use tokio::time::{Instant, sleep, timeout};
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest as _;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;

/// How long connecting (TCP, TLS, WebSocket handshake) may take.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
/// How long the relay may take to confirm a verifier snapshot; an unconfirmed withdrawal ends
/// the socket, so no revoked phone stays reachable.
const READY_TIMEOUT: Duration = Duration::from_secs(10);
/// The relay pings every 20 seconds; silence this long means the socket is dead.
const IDLE_TIMEOUT: Duration = Duration::from_secs(60);
const WRITE_TIMEOUT: Duration = Duration::from_secs(5);
const CHECK_EVERY: Duration = Duration::from_secs(5);
/// First and longest wait before connecting again.
const BACKOFF_MIN: Duration = Duration::from_secs(1);
const BACKOFF_MAX: Duration = Duration::from_secs(5 * 60);
/// A socket that stayed this long resets the backoff; a relay that drops at once is not hammered.
const STABLE: Duration = Duration::from_secs(30);

/// The link as the settings show it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkState {
    /// No registration: the switch is off or no phone is paired.
    Off,
    Connecting,
    /// The relay confirmed the verifiers; phones reach the desktop through it.
    Connected,
    /// The relay could not be reached; the link tries again after a pause.
    Offline,
}

/// Waits between attempts: doubling from [`BACKOFF_MIN`] to [`BACKOFF_MAX`], each with up to
/// half of it random, so many desktops do not reconnect at the same moment.
#[derive(Debug, Default)]
pub struct Backoff {
    attempt: u32,
}

impl Backoff {
    /// The wait before the next attempt.
    pub fn wait(&mut self) -> Duration {
        let base = BACKOFF_MIN
            .saturating_mul(1_u32 << self.attempt.min(16))
            .min(BACKOFF_MAX);
        self.attempt = self.attempt.saturating_add(1);
        let random = super::crypto::random(1).map_or(0, |bytes| bytes[0]);
        base / 2 + base / 2 * u32::from(random) / 255
    }

    pub const fn reset(&mut self) {
        self.attempt = 0;
    }
}

trait Io: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Io for T {}

type Socket = WebSocketStream<Box<dyn Io>>;

/// Why a connection attempt or a socket ended; a category, never an address or a credential.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Lost {
    Address,
    Connect,
    Tls,
    Handshake,
    Refused,
    Silent,
    Unconfirmed,
    Closed,
}

impl Lost {
    const fn category(self) -> &'static str {
        match self {
            Self::Address => "address",
            Self::Connect => "connect",
            Self::Tls => "tls",
            Self::Handshake => "handshake",
            Self::Refused => "refused",
            Self::Silent => "silent",
            Self::Unconfirmed => "unconfirmed",
            Self::Closed => "closed",
        }
    }
}

enum End {
    Stopped,
    /// The registration changed (other relay, switched off, no phone left): connect afresh.
    Changed,
    Lost(Lost),
}

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

/// `wss://<host>/v1/desktop` for an `https://` origin, `ws://` for a local trial relay.
fn socket_url(origin: &str) -> Option<url::Url> {
    let mut url = url::Url::parse(origin).ok()?;
    let scheme = match url.scheme() {
        "https" => "wss",
        "http" => "ws",
        _ => return None,
    };
    url.set_scheme(scheme).ok()?;
    url.set_path("/v1/desktop");
    Some(url)
}

fn tls_config() -> Result<Arc<tokio_rustls::rustls::ClientConfig>, Lost> {
    use rustls_platform_verifier::ConfigVerifierExt as _;
    let mut config =
        tokio_rustls::rustls::ClientConfig::with_platform_verifier().map_err(|_| Lost::Tls)?;
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(Arc::new(config))
}

async fn connect(registration: &RelayRegistration) -> Result<Socket, Lost> {
    let url = socket_url(&registration.origin).ok_or(Lost::Address)?;
    let host = url.host_str().ok_or(Lost::Address)?.to_owned();
    let port = url.port_or_known_default().ok_or(Lost::Address)?;
    let mut request = url
        .as_str()
        .into_client_request()
        .map_err(|_| Lost::Address)?;
    let mut bearer = HeaderValue::from_str(&format!(
        "Bearer {}",
        registration.secret.to_text().as_str()
    ))
    .map_err(|_| Lost::Address)?;
    bearer.set_sensitive(true);
    request.headers_mut().insert("authorization", bearer);
    let tcp = TcpStream::connect((host.trim_matches(['[', ']']), port))
        .await
        .map_err(|_| Lost::Connect)?;
    let _ = tcp.set_nodelay(true);
    let stream: Box<dyn Io> = if url.scheme() == "wss" {
        let name = tokio_rustls::rustls::pki_types::ServerName::try_from(
            host.trim_matches(['[', ']']).to_owned(),
        )
        .map_err(|_| Lost::Address)?;
        let tls = tokio_rustls::TlsConnector::from(tls_config()?)
            .connect(name, tcp)
            .await
            .map_err(|_| Lost::Tls)?;
        Box::new(tls)
    } else {
        Box::new(tcp)
    };
    let config = WebSocketConfig::default()
        .max_message_size(Some(MAX_FRAME_BYTES))
        .max_frame_size(Some(MAX_FRAME_BYTES))
        .max_write_buffer_size(2 * MAX_FRAME_BYTES);
    match tokio_tungstenite::client_async_with_config(request, stream, Some(config)).await {
        Ok((socket, _)) => Ok(socket),
        Err(tokio_tungstenite::tungstenite::Error::Http(_)) => Err(Lost::Refused),
        Err(_) => Err(Lost::Handshake),
    }
}

fn snapshot(grants: Vec<RegisteredGrant>) -> String {
    serde_json::to_string(&GrantSnapshot { grants }).unwrap_or_default()
}

async fn send(socket: &mut Socket, text: String) -> Result<(), Lost> {
    match timeout(WRITE_TIMEOUT, socket.send(Message::Text(text.into()))).await {
        Ok(Ok(())) => Ok(()),
        _ => Err(Lost::Closed),
    }
}

/// Reads until the relay confirms the first snapshot.
async fn first_ready(socket: &mut Socket) -> Result<(), Lost> {
    let wait = async {
        loop {
            match socket.next().await {
                Some(Ok(Message::Text(text))) => {
                    if serde_json::from_str::<SnapshotReady>(text.as_str()).is_ok_and(|r| r.ready) {
                        return Ok(());
                    }
                }
                Some(Ok(Message::Ping(_) | Message::Pong(_) | Message::Frame(_))) => {}
                _ => return Err(Lost::Closed),
            }
        }
    };
    timeout(READY_TIMEOUT, wait)
        .await
        .unwrap_or(Err(Lost::Unconfirmed))
}

/// Whether `next` is still the registration the socket authenticated with.
fn same_identity(socket: &RelayRegistration, next: Option<&RelayRegistration>) -> bool {
    next.is_some_and(|next| next.origin == socket.origin && next.cid == socket.cid)
}

/// What one socket needs besides itself.
struct Context<'a> {
    hub: &'a Arc<MobileHub>,
    backend: &'a Arc<dyn MobileBackend>,
    stop: &'a mut watch::Receiver<bool>,
    changes: &'a mut watch::Receiver<u64>,
    state: &'a watch::Sender<LinkState>,
}

/// Snapshots the relay has not confirmed yet, and by when the oldest must be.
#[derive(Default)]
struct Unconfirmed {
    count: u32,
    due: Option<Instant>,
}

impl Unconfirmed {
    fn sent(&mut self) {
        self.count += 1;
        self.due
            .get_or_insert_with(|| Instant::now() + READY_TIMEOUT);
    }

    fn confirmed(&mut self) {
        self.count = self.count.saturating_sub(1);
        self.due = (self.count > 0).then(|| Instant::now() + READY_TIMEOUT);
    }

    fn overdue(&self, now: Instant) -> bool {
        self.due.is_some_and(|due| now > due)
    }
}

/// Runs one connected socket until it ends.
async fn session(
    mut socket: Socket,
    registration: &RelayRegistration,
    cx: &mut Context<'_>,
    connected: &mut Option<Instant>,
) -> End {
    let mut published = snapshot(registration.grants.clone());
    if let Err(lost) = send(&mut socket, published.clone()).await {
        return End::Lost(lost);
    }
    if let Err(lost) = first_ready(&mut socket).await {
        return End::Lost(lost);
    }
    *connected = Some(Instant::now());
    cx.state.send_replace(LinkState::Connected);
    tracing::info!(event = "mobile_relay_connected", component = "mobile");
    let (replies, mut answered) = mpsc::channel::<(String, String)>(MAX_OUTSTANDING * 2);
    let running = Arc::new(Semaphore::new(MAX_OUTSTANDING));
    let mut unconfirmed = Unconfirmed::default();
    let mut heard = Instant::now();
    let mut check = tokio::time::interval(CHECK_EVERY);
    let end = loop {
        tokio::select! {
            changed = cx.stop.changed() => {
                if changed.is_err() || *cx.stop.borrow() {
                    break End::Stopped;
                }
            }
            changed = cx.changes.changed() => {
                if changed.is_err() {
                    break End::Stopped;
                }
                let next = cx.hub.relay_registration(now_secs()).ok().flatten();
                if !same_identity(registration, next.as_ref()) {
                    break End::Changed;
                }
                let text = snapshot(next.map(|n| n.grants).unwrap_or_default());
                if text != published {
                    if let Err(lost) = send(&mut socket, text.clone()).await {
                        break End::Lost(lost);
                    }
                    published = text;
                    unconfirmed.sent();
                }
            }
            incoming = socket.next() => {
                heard = Instant::now();
                match incoming {
                    Some(Ok(Message::Text(text))) => {
                        if let Ok(frame) = serde_json::from_str::<CallFrame>(text.as_str()) {
                            dispatch(frame, cx, &running, &replies);
                        } else if serde_json::from_str::<SnapshotReady>(text.as_str())
                            .is_ok_and(|r| r.ready)
                        {
                            unconfirmed.confirmed();
                        }
                    }
                    Some(Ok(Message::Ping(_) | Message::Pong(_) | Message::Frame(_) | Message::Binary(_))) => {}
                    Some(Ok(Message::Close(_)) | Err(_)) | None => break End::Lost(Lost::Closed),
                }
            }
            Some((request, c)) = answered.recv() => {
                let frame = ReplyFrame {
                    request,
                    reply: gitoodo_mobile_protocol::relay::SealedReply { c },
                };
                let Ok(text) = serde_json::to_string(&frame) else { continue };
                if let Err(lost) = send(&mut socket, text).await {
                    break End::Lost(lost);
                }
            }
            _ = check.tick() => {
                let now = Instant::now();
                if unconfirmed.overdue(now) {
                    break End::Lost(Lost::Unconfirmed);
                }
                if now.duration_since(heard) > IDLE_TIMEOUT {
                    break End::Lost(Lost::Silent);
                }
            }
        }
    };
    let _ = timeout(WRITE_TIMEOUT, socket.send(Message::Close(None))).await;
    end
}

/// Runs a forwarded call beside the socket; the reply goes back on it when it is still there.
/// A call that is not opened gets no reply (the relay times out), like a call nobody answers.
fn dispatch(
    frame: CallFrame,
    cx: &Context<'_>,
    running: &Arc<Semaphore>,
    replies: &mpsc::Sender<(String, String)>,
) {
    let Ok(permit) = Arc::clone(running).try_acquire_owned() else {
        tracing::warn!(
            event = "mobile_relay_busy",
            component = "mobile",
            category = "limited"
        );
        return;
    };
    let hub = Arc::clone(cx.hub);
    let backend = Arc::clone(cx.backend);
    let replies = replies.clone();
    tokio::spawn(async move {
        let _permit = permit;
        let CallFrame { request, call } = frame;
        if let Ok(reply) =
            server::answer_call(&call, &hub, backend.as_ref(), now_ms(), Transport::Relay).await
        {
            let _ = replies.send((request, reply.c)).await;
        }
    });
}

/// Waits until the registration is another one than `current`'s (or none); a new pairing alone
/// does not cut a pause short, the next socket publishes it anyway.
async fn identity_changed(
    hub: &MobileHub,
    changes: &mut watch::Receiver<u64>,
    current: &RelayRegistration,
) {
    loop {
        if changes.changed().await.is_err() {
            std::future::pending::<()>().await;
        }
        let next = hub.relay_registration(now_secs()).ok().flatten();
        if !same_identity(current, next.as_ref()) {
            return;
        }
    }
}

/// Keeps the link to the relay until `stop` turns `true` (or its sender is dropped). It idles
/// while the hub has no registration and follows every change of it at once: the switch, the
/// relay address, a new or removed phone, a renewed grant. `state` reports what it does.
pub async fn run(
    hub: Arc<MobileHub>,
    backend: Arc<dyn MobileBackend>,
    mut stop: watch::Receiver<bool>,
    state: watch::Sender<LinkState>,
) {
    let mut changes = hub.subscribe();
    let mut backoff = Backoff::default();
    // Failed attempts since the relay last held a socket: an outage is logged once at info, each
    // further attempt of it at debug (a relay that is not there would write a line every few
    // minutes for days).
    let mut failed: u32 = 0;
    loop {
        if *stop.borrow() {
            break;
        }
        changes.borrow_and_update();
        let registration = match hub.relay_registration(now_secs()) {
            Ok(Some(registration)) => registration,
            result => {
                if let Err(err) = result {
                    tracing::warn!(
                        event = "mobile_relay_unregistered",
                        component = "mobile",
                        category = err.category()
                    );
                }
                state.send_replace(LinkState::Off);
                tokio::select! {
                    changed = stop.changed() => if changed.is_err() { break },
                    changed = changes.changed() => if changed.is_err() { break },
                }
                continue;
            }
        };
        state.send_replace(LinkState::Connecting);
        let mut connected = None;
        let end = match timeout(CONNECT_TIMEOUT, connect(&registration)).await {
            Ok(Ok(socket)) => {
                let mut cx = Context {
                    hub: &hub,
                    backend: &backend,
                    stop: &mut stop,
                    changes: &mut changes,
                    state: &state,
                };
                session(socket, &registration, &mut cx, &mut connected).await
            }
            Ok(Err(lost)) => End::Lost(lost),
            Err(_) => End::Lost(Lost::Connect),
        };
        if connected.is_some_and(|since| since.elapsed() >= STABLE) {
            backoff.reset();
        }
        if connected.is_some() {
            failed = 0;
        }
        match end {
            End::Stopped => break,
            End::Changed => {
                tracing::info!(event = "mobile_relay_changed", component = "mobile");
            }
            End::Lost(lost) => {
                failed = failed.saturating_add(1);
                if failed == 1 {
                    tracing::info!(
                        event = "mobile_relay_lost",
                        component = "mobile",
                        category = lost.category()
                    );
                } else {
                    tracing::debug!(
                        event = "mobile_relay_lost",
                        component = "mobile",
                        category = lost.category(),
                        attempt = failed
                    );
                }
                state.send_replace(LinkState::Offline);
                let wait = backoff.wait();
                tokio::select! {
                    changed = stop.changed() => if changed.is_err() || *stop.borrow() { break },
                    () = sleep(wait) => {}
                    () = identity_changed(&hub, &mut changes, &registration) => {}
                }
            }
        }
    }
    state.send_replace(LinkState::Off);
}

#[cfg(test)]
mod tests;
