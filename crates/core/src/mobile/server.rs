//! The HTTP side of the phone access: a small HTTP/1.1 server on the local network that serves
//! the phone web app and its two encrypted endpoints (`docs/mobile.md`).
//!
//! It accepts only peers from private, link-local or loopback addresses, answers one request per
//! connection, caps header and body size, the number of open connections and the time a
//! connection may take. What a request does is up to the app ([`MobileBackend`]).

use super::{
    CallError, CallRequest, MobileError, MobileHub, Op, PairRequest, Protocol, Reply, shape_reply,
};
use crate::store::mobile::PairedDevice;
use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Semaphore, watch};

const MAX_HEADER: usize = 16 * 1024;
const MAX_BODY: usize = 512 * 1024;
const MAX_CONNECTIONS: usize = 16;
const CONNECTION_TIMEOUT: Duration = Duration::from_secs(30);

/// Content security policy of the phone page: own scripts and styles only, no frames, no forms
/// leaving the page, requests only to this server (and the relay, see [`csp`]).
pub const CSP: &str = "default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; \
    img-src 'self' data:; font-src 'self' data:; connect-src 'self'; manifest-src 'self'; \
    base-uri 'none'; frame-ancestors 'none'; form-action 'none'";

/// [`CSP`] with `relay` added to `connect-src`: the page calls the remote relay when the
/// desktop is not in reach (`docs/mobile.md`, "Choosing the path"). Only an origin of plain
/// address characters is added; anything else leaves the policy as it is.
#[must_use]
pub fn csp(relay: Option<&str>) -> String {
    let plain = |origin: &&str| {
        !origin.is_empty()
            && origin
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b".-:/[]".contains(&b))
    };
    match relay.filter(plain) {
        Some(origin) => CSP.replace(
            "connect-src 'self';",
            &format!("connect-src 'self' {origin};"),
        ),
        None => CSP.to_owned(),
    }
}

/// A file of the phone web app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asset {
    pub bytes: Vec<u8>,
    pub mime: String,
}

/// What the app provides to the server.
#[async_trait::async_trait]
pub trait MobileBackend: Send + Sync + 'static {
    /// A built file of the web app: `mobile.html`, `assets/<name>` or `icon.png`.
    fn asset(&self, path: &str) -> Option<Asset>;
    /// The desktop's name the phone shows ("Gitoodo on …").
    fn host_name(&self) -> String;
    /// Runs one opened request; the error is a category the phone shows (with its data). Never
    /// gets [`Op::Unsupported`], which the server answers itself.
    async fn call(&self, device: &PairedDevice, op: Op) -> Result<serde_json::Value, CallError>;
    /// A phone paired or the device list changed; the settings refresh.
    fn changed(&self);
}

/// Listens on all IPv4 interfaces: on `preferred` when it is free, otherwise on any free port.
///
/// # Errors
/// No port could be bound.
pub async fn listen(preferred: u16) -> io::Result<TcpListener> {
    match TcpListener::bind((Ipv4Addr::UNSPECIFIED, preferred)).await {
        Ok(listener) => Ok(listener),
        Err(_) => TcpListener::bind((Ipv4Addr::UNSPECIFIED, 0)).await,
    }
}

/// Whether `ip` may talk to the access: the local network and this machine only.
#[must_use]
pub fn local_peer(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_private() || v4.is_loopback() || v4.is_link_local(),
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return local_peer(IpAddr::V4(v4));
            }
            let first = v6.segments()[0];
            v6.is_loopback() || (first & 0xfe00) == 0xfc00 || (first & 0xffc0) == 0xfe80
        }
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

/// Serves until `stop` turns `true` (or its sender is dropped).
pub async fn serve(
    listener: TcpListener,
    hub: Arc<MobileHub>,
    backend: Arc<dyn MobileBackend>,
    mut stop: watch::Receiver<bool>,
) {
    let limit = Arc::new(Semaphore::new(MAX_CONNECTIONS));
    loop {
        tokio::select! {
            changed = stop.changed() => {
                if changed.is_err() || *stop.borrow() {
                    break;
                }
            }
            accepted = listener.accept() => {
                let Ok((stream, peer)) = accepted else {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    continue;
                };
                if !local_peer(peer.ip()) {
                    tracing::info!(event = "mobile_peer_refused", component = "mobile");
                    continue;
                }
                let Ok(permit) = Arc::clone(&limit).try_acquire_owned() else {
                    continue;
                };
                let hub = Arc::clone(&hub);
                let backend = Arc::clone(&backend);
                tokio::spawn(async move {
                    let _permit = permit;
                    let _ = tokio::time::timeout(
                        CONNECTION_TIMEOUT,
                        connection(stream, peer, &hub, backend.as_ref()),
                    )
                    .await;
                });
            }
        }
    }
}

async fn connection(
    mut stream: TcpStream,
    _peer: SocketAddr,
    hub: &MobileHub,
    backend: &dyn MobileBackend,
) {
    let response = match read_request(&mut stream).await {
        Ok(request) => respond(&request, hub, backend, now_ms()).await,
        Err(status) => Response::text(status, "bad request"),
    };
    let _ = stream.write_all(&response.bytes()).await;
    let _ = stream.shutdown().await;
}

/// A parsed request: method, path without query, body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub method: String,
    pub path: String,
    pub body: Vec<u8>,
}

fn header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n")
}

/// Parses the head of a request: method, path and `Content-Length`.
fn parse_head(head: &str) -> Result<(String, String, usize), u16> {
    let mut lines = head.split("\r\n");
    let mut first = lines.next().unwrap_or_default().split(' ');
    let method = first.next().unwrap_or_default().to_owned();
    let target = first.next().unwrap_or_default();
    if method.is_empty() || !target.starts_with('/') {
        return Err(400);
    }
    let path = target.split(['?', '#']).next().unwrap_or("/").to_owned();
    let mut length = 0;
    for line in lines {
        if let Some((name, value)) = line.split_once(':')
            && name.trim().eq_ignore_ascii_case("content-length")
        {
            length = value.trim().parse().map_err(|_| 400_u16)?;
        }
    }
    if length > MAX_BODY {
        return Err(413);
    }
    Ok((method, path, length))
}

async fn read_request(stream: &mut TcpStream) -> Result<Request, u16> {
    let mut buf = Vec::with_capacity(2048);
    let mut chunk = [0_u8; 4096];
    let end = loop {
        if let Some(end) = header_end(&buf) {
            break end;
        }
        if buf.len() > MAX_HEADER {
            return Err(431);
        }
        let read = stream.read(&mut chunk).await.map_err(|_| 400_u16)?;
        if read == 0 {
            return Err(400);
        }
        buf.extend_from_slice(&chunk[..read]);
    };
    let head = std::str::from_utf8(&buf[..end]).map_err(|_| 400_u16)?;
    let (method, path, length) = parse_head(head)?;
    let mut body = buf[end + 4..].to_vec();
    while body.len() < length {
        let read = stream.read(&mut chunk).await.map_err(|_| 400_u16)?;
        if read == 0 {
            return Err(400);
        }
        body.extend_from_slice(&chunk[..read]);
    }
    body.truncate(length);
    Ok(Request { method, path, body })
}

/// A response with the headers every answer of the access carries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Response {
    pub status: u16,
    pub mime: String,
    pub body: Vec<u8>,
    /// Hashed build files may be cached; everything else is `no-store`.
    pub immutable: bool,
    /// The relay origin the page may call besides this server ([`csp`]).
    pub relay: Option<String>,
}

impl Response {
    fn text(status: u16, body: &str) -> Self {
        Self {
            status,
            mime: "text/plain; charset=utf-8".into(),
            body: body.as_bytes().to_vec(),
            immutable: false,
            relay: None,
        }
    }

    fn json(status: u16, value: &serde_json::Value) -> Self {
        Self {
            status,
            mime: "application/json".into(),
            body: value.to_string().into_bytes(),
            immutable: false,
            relay: None,
        }
    }

    fn error(err: &MobileError) -> Self {
        let status = match err {
            MobileError::Malformed | MobileError::Outdated | MobileError::DesktopOutdated => 400,
            MobileError::Unpaired | MobileError::Clock | MobileError::Replay => 401,
            MobileError::NoPairing => 410,
            MobileError::Full => 409,
            MobileError::Keychain(_) | MobileError::Store(_) | MobileError::Random => 500,
        };
        let body = if matches!(err, MobileError::Outdated | MobileError::DesktopOutdated) {
            // The range, so the phone knows which side to update (`docs/mobile.md`,
            // "Compatibility").
            serde_json::json!({ "error": err.category(), "protocol": Protocol::OURS })
        } else {
            serde_json::json!({ "error": err.category() })
        };
        Self::json(status, &body)
    }

    const fn reason(&self) -> &'static str {
        match self.status {
            200 => "OK",
            400 => "Bad Request",
            401 => "Unauthorized",
            404 => "Not Found",
            405 => "Method Not Allowed",
            409 => "Conflict",
            410 => "Gone",
            413 => "Payload Too Large",
            431 => "Request Header Fields Too Large",
            503 => "Service Unavailable",
            _ => "Internal Server Error",
        }
    }

    /// The response on the wire.
    #[must_use]
    pub fn bytes(&self) -> Vec<u8> {
        let cache = if self.immutable {
            "public, max-age=31536000, immutable"
        } else {
            "no-store"
        };
        let policy = csp(self.relay.as_deref());
        let mut out = format!(
            "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nCache-Control: {cache}\r\n\
             Content-Security-Policy: {policy}\r\nX-Content-Type-Options: nosniff\r\n\
             Referrer-Policy: no-referrer\r\nX-Frame-Options: DENY\r\n\
             Cross-Origin-Resource-Policy: same-origin\r\nConnection: close\r\n\r\n",
            self.status,
            self.reason(),
            self.mime,
            self.body.len()
        )
        .into_bytes();
        out.extend_from_slice(&self.body);
        out
    }
}

/// Whether `name` is a plain file name of the build output (no folders, no dot files).
fn plain_file(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

fn manifest(host: &str) -> serde_json::Value {
    serde_json::json!({
        "id": "/",
        "name": "Gitoodo",
        "short_name": "Gitoodo",
        "description": host,
        "start_url": "/",
        "scope": "/",
        "display": "standalone",
        "background_color": "#0f1418",
        "theme_color": "#0f1418",
        "icons": [{ "src": "/icon.png", "sizes": "256x256", "type": "image/png", "purpose": "any" }]
    })
}

fn asset(backend: &dyn MobileBackend, path: &str, immutable: bool) -> Response {
    backend.asset(path).map_or_else(
        || Response::text(404, "not found"),
        |asset| Response {
            status: 200,
            mime: asset.mime,
            body: asset.bytes,
            immutable,
            relay: None,
        },
    )
}

/// Answers one request at `now_ms`.
pub async fn respond(
    request: &Request,
    hub: &MobileHub,
    backend: &dyn MobileBackend,
    now_ms: i64,
) -> Response {
    match (request.method.as_str(), request.path.as_str()) {
        ("GET", "/" | "/index.html") => {
            let mut page = asset(backend, "mobile.html", false);
            page.relay = hub.remote_settings().active;
            page
        }
        ("GET", "/icon.png") => asset(backend, "icon.png", false),
        ("GET", "/manifest.webmanifest") => {
            let mut response = Response::json(200, &manifest(&backend.host_name()));
            response.mime = "application/manifest+json".into();
            response
        }
        ("POST", "/api/pair") => pair(request, hub, backend, now_ms),
        ("POST", "/api/call") => call(request, hub, backend, now_ms).await,
        (_, "/api/pair" | "/api/call") => Response::text(405, "method not allowed"),
        ("GET", path) => match path.strip_prefix("/assets/") {
            Some(name) if plain_file(name) => asset(backend, &format!("assets/{name}"), true),
            _ => Response::text(404, "not found"),
        },
        _ => Response::text(404, "not found"),
    }
}

fn pair(request: &Request, hub: &MobileHub, backend: &dyn MobileBackend, now_ms: i64) -> Response {
    let Ok(pair) = serde_json::from_slice::<PairRequest>(&request.body) else {
        return Response::error(&MobileError::Malformed);
    };
    match hub.pair(&pair, now_ms, &backend.host_name()) {
        Ok((sealed, device)) => {
            tracing::info!(
                target: crate::logging::AUDIT_TARGET,
                event = "mobile_paired",
                component = "mobile",
                device = %device.id,
                "phone paired"
            );
            backend.changed();
            Response::json(200, &serde_json::json!({ "c": sealed }))
        }
        Err(err) => {
            tracing::warn!(
                event = "mobile_pair_refused",
                component = "mobile",
                category = err.category()
            );
            Response::error(&err)
        }
    }
}

const fn op_name(op: &Op) -> &'static str {
    match op {
        Op::Questions => "questions",
        Op::Sync(_) => "sync",
        Op::Answer(_) => "answer",
        Op::Comment(_) => "comment",
        Op::Close(_) => "close",
        Op::Finish(_) => "finish",
        Op::Tick(_) => "tick",
        Op::Snooze(_) => "snooze",
        Op::Unsnooze(_) => "unsnooze",
        Op::Repos => "repos",
        Op::Sessions(_) => "sessions",
        Op::Autopilot(_) => "autopilot",
        Op::Item(_) => "item",
        Op::Relay => "relay",
        Op::Push(_) => "push",
        Op::Status(_) => "status",
        Op::Releases => "releases",
        Op::Overview(_) => "overview",
        Op::Feedback(_) => "feedback",
        Op::Remember(_) => "remember",
        Op::MergeBlock(_) => "merge_block",
        Op::Unsupported => "unsupported",
    }
}

async fn call(
    request: &Request,
    hub: &MobileHub,
    backend: &dyn MobileBackend,
    now_ms: i64,
) -> Response {
    let Ok(call) = serde_json::from_slice::<CallRequest>(&request.body) else {
        return Response::error(&MobileError::Malformed);
    };
    match answer_call(&call, hub, backend, now_ms, Transport::Lan).await {
        Ok(reply) => Response::json(200, &serde_json::json!(reply)),
        Err(err) => Response::error(&err),
    }
}

/// The path a phone's call came by; only for the log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transport {
    /// The local network (this server).
    Lan,
    /// The remote relay (`super::link`).
    Relay,
}

impl Transport {
    const fn name(self) -> &'static str {
        match self {
            Self::Lan => "lan",
            Self::Relay => "relay",
        }
    }
}

/// Opens, runs and seals one call of a paired phone: the same checks (device, key, time window,
/// replay) and the same backend whichever way it came (#2127). An error means the call could
/// not be opened or its reply not sealed; a failed op is a sealed reply with `ok: false`.
///
/// # Errors
/// See [`MobileError`].
pub async fn answer_call(
    call: &CallRequest,
    hub: &MobileHub,
    backend: &dyn MobileBackend,
    now_ms: i64,
    transport: Transport,
) -> Result<gitoodo_mobile_protocol::relay::SealedReply, MobileError> {
    let via = transport.name();
    let (session, opened) = match hub.open_call(call, now_ms) {
        Ok(opened) => opened,
        Err(err) => {
            tracing::warn!(
                event = "mobile_call_refused",
                component = "mobile",
                via,
                category = err.category()
            );
            return Err(err);
        }
    };
    let op = op_name(&opened.op);
    let result = match opened.op {
        // A newer phone's op: only this call is refused, the phone hides what needs it.
        Op::Unsupported => Err(CallError::from("unsupported".to_owned())),
        // The push address is the hub's own state (`mobile.json`); the settings refresh. The
        // reply names the relay, so an app registered at another one registers again (#1897).
        Op::Relay => hub
            .relay_grant(&session.device.id, now_ms.div_euclid(1000))
            .map(|grant| serde_json::json!(grant)),
        Op::Push(registration) => {
            let stored = hub
                .set_push(&session.device.id, registration)
                .map_err(|e| CallError::from(e.category().to_owned()));
            if stored.is_ok() {
                backend.changed();
            }
            stored.map(|()| serde_json::json!({ "relay": hub.relay() }))
        }
        other => backend.call(&session.device, other).await.map(|mut data| {
            if op == "sync"
                && hub.remote_enabled()
                && let Some(caps) = data["caps"].as_array_mut()
            {
                caps.push(serde_json::json!("relay"));
            }
            shape_reply(op, session.version, data)
        }),
    };
    let category = result.as_ref().err().map_or("", |e| e.category.as_str());
    if matches!(op, "sync" | "repos" | "sessions" | "item") && result.is_ok() {
        // Every few seconds per open phone, or after each change it reports: reads only in the
        // debug log.
        tracing::debug!(event = "mobile_call", component = "mobile", device = %session.device.id, op, via, ok = true);
    } else {
        tracing::info!(
            event = "mobile_call",
            component = "mobile",
            device = %session.device.id,
            op,
            via,
            ok = result.is_ok(),
            category,
        );
    }
    let reply = match result {
        Ok(data) => Reply {
            re: opened.id,
            ok: true,
            data: Some(data),
            error: None,
        },
        Err(error) => Reply {
            re: opened.id,
            ok: false,
            data: error.data,
            error: Some(error.category),
        },
    };
    let c = MobileHub::seal_reply(&session, &reply)?;
    Ok(gitoodo_mobile_protocol::relay::SealedReply { c })
}

#[cfg(test)]
mod tests;
