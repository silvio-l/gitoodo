//! The transport-only mobile relay. TLS terminates at the configured reverse proxy.

mod socket;
mod state;

use axum::body::{Body, to_bytes};
use axum::extract::{ConnectInfo, Path, Request, State, WebSocketUpgrade};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::middleware::map_response;
use axum::response::{IntoResponse as _, Response};
use axum::routing::{any, post};
use axum::{Json, Router};
use gitoodo_mobile_protocol::crypto::Key;
use gitoodo_mobile_protocol::relay::{
    CALL_TIMEOUT_SECS, CallFrame, CallRequest, MAX_FRAME_BYTES, fingerprint,
};
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpListener;
use tokio::sync::Semaphore;
use tokio::time::{Instant, timeout, timeout_at};

const MAX_SOCKETS: usize = 256;
const MAX_HTTP_CALLS: usize = 512;
const BODY_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Clone)]
struct Relay {
    state: state::Shared,
    proxy: Option<IpAddr>,
    sockets: Arc<Semaphore>,
    calls: Arc<Semaphore>,
}

/// Run the HTTP/1.1 backend. The configured proxy must append or overwrite X-Forwarded-For.
///
/// # Errors
/// An HTTP server error.
pub async fn serve(
    listener: TcpListener,
    proxy: Option<IpAddr>,
    stop: impl Future<Output = ()> + Send + 'static,
) -> std::io::Result<()> {
    let relay = Relay {
        state: Default::default(),
        proxy,
        sockets: Arc::new(Semaphore::new(MAX_SOCKETS)),
        calls: Arc::new(Semaphore::new(MAX_HTTP_CALLS)),
    };
    let app = Router::new()
        .route("/v1/desktop", any(desktop))
        .route(
            "/v1/call/{cid}",
            post(call).options(preflight).layer(map_response(cors)),
        )
        .with_state(relay);
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(stop)
    .await
}

fn authorized(headers: &HeaderMap) -> Option<Key> {
    let mut values = headers.get_all(header::AUTHORIZATION).iter();
    let (scheme, value) = values.next()?.to_str().ok()?.split_once(' ')?;
    if values.next().is_some() || !scheme.eq_ignore_ascii_case("bearer") {
        return None;
    }
    Key::from_text(value).ok()
}

impl Relay {
    fn admit_peer(&self, peer: SocketAddr, headers: &HeaderMap) -> bool {
        let mut ip = peer.ip();
        if self.proxy == Some(ip) {
            ip = headers
                .get_all("x-forwarded-for")
                .iter()
                .next_back()
                .and_then(|value| value.to_str().ok())
                .and_then(|value| value.rsplit(',').next()?.trim().parse().ok())
                .unwrap_or(ip);
        }
        state::lock(&self.state).allow_peer(ip)
    }
}

async fn desktop(
    State(relay): State<Relay>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    ws: Result<WebSocketUpgrade, axum::extract::ws::rejection::WebSocketUpgradeRejection>,
) -> Response {
    if !relay.admit_peer(peer, &headers) {
        return failure(StatusCode::TOO_MANY_REQUESTS);
    }
    let Some(secret) = authorized(&headers) else {
        return failure(StatusCode::FORBIDDEN);
    };
    let Ok(ws) = ws else {
        return failure(StatusCode::BAD_REQUEST);
    };
    let Ok(permit) = relay.sockets.try_acquire_owned() else {
        return failure(StatusCode::TOO_MANY_REQUESTS);
    };
    let cid = fingerprint(&secret);
    ws.max_message_size(MAX_FRAME_BYTES)
        .max_frame_size(MAX_FRAME_BYTES)
        .max_write_buffer_size(2 * MAX_FRAME_BYTES)
        .on_upgrade(move |ws| async move {
            let _permit = permit;
            socket::run(ws, relay.state, cid).await;
        })
}

async fn call(
    State(relay): State<Relay>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Path(cid): Path<String>,
    request: Request,
) -> Response {
    let deadline = Instant::now() + Duration::from_secs(CALL_TIMEOUT_SECS);
    if !relay.admit_peer(peer, request.headers()) {
        return failure(StatusCode::TOO_MANY_REQUESTS);
    }
    if Key::from_text(&cid).is_err() {
        return failure(StatusCode::FORBIDDEN);
    }
    if !state::lock(&relay.state).allow_cid(cid.clone()) {
        return failure(StatusCode::TOO_MANY_REQUESTS);
    }
    let Some(bearer) = authorized(request.headers()) else {
        return failure(StatusCode::FORBIDDEN);
    };
    let Ok(_permit) = relay.calls.try_acquire() else {
        return failure(StatusCode::TOO_MANY_REQUESTS);
    };
    let call = match read_call(request.into_body()).await {
        Ok(call) => call,
        Err(status) => return failure(status),
    };
    let (_lease, receiver) = match state::State::call(&relay.state, cid, &bearer, call) {
        Ok(pending) => pending,
        Err(status) => return failure(status),
    };
    match timeout_at(deadline, receiver).await {
        Ok(Ok(reply)) => ([(header::CACHE_CONTROL, "no-store")], Json(reply)).into_response(),
        Ok(Err(_)) => failure(StatusCode::SERVICE_UNAVAILABLE),
        Err(_) => failure(StatusCode::GATEWAY_TIMEOUT),
    }
}

/// The phone page runs on the desktop's local origin and calls the relay from there, so calls
/// allow any origin. They carry no cookies; the bearer is the only credential.
async fn cors(mut response: Response) -> Response {
    let headers = response.headers_mut();
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_ORIGIN,
        HeaderValue::from_static("*"),
    );
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_METHODS,
        HeaderValue::from_static("POST, OPTIONS"),
    );
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_HEADERS,
        HeaderValue::from_static("authorization, content-type"),
    );
    headers.insert(
        header::ACCESS_CONTROL_MAX_AGE,
        HeaderValue::from_static("600"),
    );
    response
}

async fn preflight() -> StatusCode {
    StatusCode::NO_CONTENT
}

async fn read_call(body: Body) -> Result<CallRequest, StatusCode> {
    let bytes = timeout(BODY_TIMEOUT, to_bytes(body, MAX_FRAME_BYTES))
        .await
        .map_err(|_| StatusCode::REQUEST_TIMEOUT)?
        .map_err(|_| StatusCode::PAYLOAD_TOO_LARGE)?;
    let call: CallRequest = serde_json::from_slice(&bytes).map_err(|_| StatusCode::BAD_REQUEST)?;
    // `v` and `m` are the mobile protocol's versions, which the desktop negotiates; the
    // transport's own version is the `/v1/` of the path.
    if call.v == 0 || !socket::device_id(&call.d) || !socket::ciphertext(&call.c) {
        return Err(StatusCode::BAD_REQUEST);
    }
    // Allow room for the request id and envelope in the outgoing WebSocket frame.
    let frame = CallFrame {
        request: u64::MAX.to_string(),
        call,
    };
    if serde_json::to_vec(&frame).map_or(true, |bytes| bytes.len() > MAX_FRAME_BYTES) {
        return Err(StatusCode::PAYLOAD_TOO_LARGE);
    }
    Ok(frame.call)
}

fn failure(status: StatusCode) -> Response {
    let category = match status {
        StatusCode::FORBIDDEN => "forbidden",
        StatusCode::TOO_MANY_REQUESTS => "limited",
        StatusCode::SERVICE_UNAVAILABLE => "unavailable",
        StatusCode::GATEWAY_TIMEOUT | StatusCode::REQUEST_TIMEOUT => "timeout",
        StatusCode::PAYLOAD_TOO_LARGE => "too_large",
        _ => "malformed",
    };
    (
        status,
        [(header::CACHE_CONTROL, "no-store")],
        Json(serde_json::json!({ "error": category })),
    )
        .into_response()
}
