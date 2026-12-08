//! Real-network tests using the standalone service and simulated paired endpoints.

#![expect(
    clippy::unwrap_used,
    clippy::panic,
    reason = "a failed test helper should fail the calling integration test"
)]

use futures_util::{SinkExt as _, StreamExt as _};
use gitoodo_mobile_protocol::crypto::{self, Key};
use gitoodo_mobile_protocol::relay::{
    CallFrame, CallRequest, Grant, GrantSnapshot, MAX_FRAME_BYTES, MAX_OUTSTANDING,
    RegisteredGrant, ReplyFrame, SealedReply, SnapshotReady, VERSION, fingerprint,
};
use reqwest::{Client, Response, StatusCode};
use std::net::SocketAddr;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::net::TcpStream;
use tokio::time::{sleep, timeout};
use tokio_tungstenite::tungstenite::{Message, client::IntoClientRequest as _};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async};

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

struct Relay {
    addr: SocketAddr,
    child: Option<Child>,
    dir: tempfile::TempDir,
    http: Client,
}

impl Relay {
    async fn start(trust_proxy: bool) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let socket = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = socket.local_addr().unwrap();
        drop(socket);
        let mut command = Command::new(env!("CARGO_BIN_EXE_gitoodo-mobile-relay"));
        command
            .current_dir(dir.path())
            .env("GITOODO_MOBILE_RELAY_LISTEN", addr.to_string())
            .env_remove("GITOODO_MOBILE_RELAY_PROXY")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if trust_proxy {
            command.env("GITOODO_MOBILE_RELAY_PROXY", "127.0.0.1");
        }
        let relay = Self {
            addr,
            child: Some(command.spawn().unwrap()),
            dir,
            http: Client::builder()
                .no_proxy()
                .timeout(Duration::from_secs(35))
                .build()
                .unwrap(),
        };
        timeout(Duration::from_secs(5), async {
            while TcpStream::connect(addr).await.is_err() {
                sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        relay
    }

    async fn socket(&self, secret: &Key) -> Socket {
        let mut request = format!("ws://{}/v1/desktop", self.addr)
            .into_client_request()
            .unwrap();
        request.headers_mut().insert(
            "authorization",
            format!("Bearer {}", secret.to_text().as_str())
                .parse()
                .unwrap(),
        );
        connect_async(request).await.unwrap().0
    }

    fn request(&self, cid: &str) -> reqwest::RequestBuilder {
        self.http
            .post(format!("http://{}/v1/call/{cid}", self.addr))
    }

    async fn call(&self, cid: &str, bearer: &Key, call: &CallRequest) -> Response {
        self.request(cid)
            .bearer_auth(bearer.to_text().as_str())
            .json(call)
            .send()
            .await
            .unwrap()
    }

    fn assert_no_retention(mut self) {
        let mut child = self.child.take().unwrap();
        child.kill().unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(output.stdout.is_empty());
        assert_eq!(
            String::from_utf8(output.stderr).unwrap(),
            "{\"event\":\"listening\"}\n"
        );
        assert_eq!(self.dir.path().read_dir().unwrap().count(), 0);
    }
}

impl Drop for Relay {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

struct Paired {
    secret: Key,
    cid: String,
    grant: RegisteredGrant,
    key: Key,
    bearer: Key,
    call: CallRequest,
}

impl Paired {
    fn new(expires_in: i64) -> Self {
        let secret = Key::generate().unwrap();
        let key = Key::generate().unwrap();
        let cid = fingerprint(&secret);
        let now = i64::try_from(
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_secs(),
        )
        .unwrap();
        let grant = Grant {
            relay_origin: "https://relay.example".to_owned(),
            cid: cid.clone(),
            salt: crypto::encode(&[3; 16]),
            expires: now + expires_in,
        };
        let bearer = grant.bearer(&key).unwrap();
        let verifier = fingerprint(&bearer);
        let device = crypto::encode(&crypto::random(16).unwrap());
        let call = CallRequest {
            v: VERSION,
            m: Some(3),
            d: device.clone(),
            c: crypto::seal(&key, b"call", b"private request").unwrap(),
        };
        Self {
            secret,
            cid,
            key,
            bearer,
            call,
            grant: RegisteredGrant {
                device,
                verifier,
                expires: grant.expires,
            },
        }
    }

    async fn register(&self, relay: &Relay) -> Socket {
        let mut socket = relay.socket(&self.secret).await;
        update(&mut socket, vec![self.grant.clone()]).await;
        socket
    }

    fn reply(&self, request: String) -> ReplyFrame {
        ReplyFrame {
            request,
            reply: SealedReply {
                c: crypto::seal(&self.key, b"reply", b"private response").unwrap(),
            },
        }
    }
}

async fn read(socket: &mut Socket) -> String {
    timeout(Duration::from_secs(5), async {
        loop {
            match socket.next().await.unwrap().unwrap() {
                Message::Text(text) => return text.to_string(),
                Message::Ping(_) => socket.flush().await.unwrap(),
                other => panic!("unexpected WebSocket message: {other:?}"),
            }
        }
    })
    .await
    .unwrap()
}

async fn update(socket: &mut Socket, grants: Vec<RegisteredGrant>) {
    let text = serde_json::to_string(&GrantSnapshot { grants }).unwrap();
    socket.send(Message::Text(text.into())).await.unwrap();
    assert!(
        serde_json::from_str::<SnapshotReady>(&read(socket).await)
            .unwrap()
            .ready
    );
}

async fn forwarded(socket: &mut Socket) -> CallFrame {
    serde_json::from_str(&read(socket).await).unwrap()
}

async fn send_reply(socket: &mut Socket, reply: ReplyFrame) {
    socket
        .send(Message::Text(serde_json::to_string(&reply).unwrap().into()))
        .await
        .unwrap();
}

#[tokio::test]
async fn round_trip_routes_only_ciphertext_and_leaves_no_logs_or_files() {
    let relay = Relay::start(false).await;
    let phone = Paired::new(60);
    let mut desktop = phone.register(&relay).await;
    let http = relay.call(&phone.cid, &phone.bearer, &phone.call);
    let finish = async {
        let frame = forwarded(&mut desktop).await;
        assert_eq!(frame.call.c, phone.call.c);
        assert_eq!(frame.call.d, phone.call.d);
        assert_eq!(frame.call.m, phone.call.m);
        assert_eq!(
            &*crypto::open(&phone.key, b"call", &frame.call.c).unwrap(),
            b"private request"
        );
        send_reply(&mut desktop, phone.reply("0".into())).await;
        let reply = phone.reply(frame.request);
        let ciphertext = reply.reply.c.clone();
        send_reply(&mut desktop, reply).await;
        ciphertext
    };
    let (response, ciphertext) = tokio::join!(http, finish);
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["cache-control"], "no-store");
    let reply: SealedReply = response.json().await.unwrap();
    assert_eq!(reply.c, ciphertext);
    assert_eq!(
        &*crypto::open(&phone.key, b"reply", &reply.c).unwrap(),
        b"private response"
    );
    let malformed = relay
        .request(&phone.cid)
        .bearer_auth(phone.bearer.to_text().as_str())
        .body("private malformed request")
        .send()
        .await
        .unwrap();
    assert_eq!(malformed.status(), StatusCode::BAD_REQUEST);
    relay.assert_no_retention();
}

#[tokio::test]
async fn foreign_credentials_and_expired_grants_get_the_same_refusal() {
    let relay = Relay::start(false).await;
    let phone = Paired::new(60);
    let other = Paired::new(-1);
    let mut desktop = phone.register(&relay).await;
    let _other_desktop = other.register(&relay).await;
    let cid_as_secret = Key::from_text(&phone.cid).unwrap();
    let mut impostor = relay.socket(&cid_as_secret).await;
    update(&mut impostor, vec![]).await;

    let mut wrong_device = phone.call.clone();
    wrong_device.d.clone_from(&other.call.d);
    for (cid, bearer, call) in [
        (&other.cid, &phone.bearer, &phone.call),
        (&phone.cid, &other.bearer, &phone.call),
        (&phone.cid, &phone.bearer, &wrong_device),
        (&other.cid, &other.bearer, &other.call),
    ] {
        let response = relay.call(cid, bearer, call).await;
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        assert_eq!(
            response.json::<serde_json::Value>().await.unwrap(),
            serde_json::json!({"error": "forbidden"})
        );
    }
    assert!(
        timeout(Duration::from_millis(50), desktop.next())
            .await
            .is_err()
    );
    let desktop_reply = async {
        let frame = forwarded(&mut desktop).await;
        send_reply(&mut desktop, phone.reply(frame.request)).await;
    };
    let (valid, ()) = tokio::join!(
        relay.call(&phone.cid, &phone.bearer, &phone.call),
        desktop_reply
    );
    assert_eq!(valid.status(), StatusCode::OK);
}

/// The phone page calls from the desktop's local origin: the preflight passes and refusals stay
/// readable for it.
#[tokio::test]
async fn calls_allow_the_phone_page_from_any_origin() {
    let relay = Relay::start(false).await;
    let phone = Paired::new(60);
    let url = format!("http://{}/v1/call/{}", relay.addr, phone.cid);
    let preflight = relay
        .http
        .request(reqwest::Method::OPTIONS, &url)
        .header("origin", "http://desktop.local:8765")
        .header("access-control-request-method", "POST")
        .header(
            "access-control-request-headers",
            "authorization, content-type",
        )
        .send()
        .await
        .unwrap();
    assert_eq!(preflight.status(), StatusCode::NO_CONTENT);
    let allowed = |response: &Response, name: &str| {
        response
            .headers()
            .get(name)
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned)
    };
    assert_eq!(
        allowed(&preflight, "access-control-allow-origin").as_deref(),
        Some("*")
    );
    assert!(
        allowed(&preflight, "access-control-allow-headers")
            .is_some_and(|h| h.contains("authorization") && h.contains("content-type"))
    );
    assert!(
        allowed(&preflight, "access-control-allow-methods").is_some_and(|m| m.contains("POST"))
    );
    let refused = relay.call(&phone.cid, &phone.bearer, &phone.call).await;
    assert_eq!(refused.status(), StatusCode::FORBIDDEN);
    assert_eq!(
        allowed(&refused, "access-control-allow-origin").as_deref(),
        Some("*")
    );
}

#[tokio::test]
async fn snapshot_revokes_pending_calls_and_replacement_cancels_the_old_socket() {
    let relay = Relay::start(false).await;
    let phone = Paired::new(60);
    let survivor = Paired::new(60);
    let mut desktop = relay.socket(&phone.secret).await;
    update(
        &mut desktop,
        vec![phone.grant.clone(), survivor.grant.clone()],
    )
    .await;
    let revoke = async {
        let frame = forwarded(&mut desktop).await;
        update(&mut desktop, vec![survivor.grant.clone()]).await;
        send_reply(&mut desktop, phone.reply(frame.request)).await;
    };
    let (pending, ()) = tokio::join!(relay.call(&phone.cid, &phone.bearer, &phone.call), revoke);
    assert_eq!(pending.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(
        relay
            .call(&phone.cid, &phone.bearer, &phone.call)
            .await
            .status(),
        StatusCode::FORBIDDEN
    );
    let replace = async {
        let _frame = forwarded(&mut desktop).await;
        let replacement = phone.register(&relay).await;
        let closed = timeout(Duration::from_secs(5), desktop.next())
            .await
            .unwrap();
        assert!(matches!(closed, Some(Ok(Message::Close(_))) | None));
        replacement
    };
    let (pending, mut replacement) = tokio::join!(
        relay.call(&phone.cid, &survivor.bearer, &survivor.call),
        replace
    );
    assert_eq!(pending.status(), StatusCode::SERVICE_UNAVAILABLE);
    let respond = async {
        let frame = forwarded(&mut replacement).await;
        send_reply(&mut replacement, phone.reply(frame.request)).await;
    };
    let (response, ()) = tokio::join!(relay.call(&phone.cid, &phone.bearer, &phone.call), respond);
    assert_eq!(response.status(), StatusCode::OK);
}

#[tokio::test]
async fn bounds_frames_and_outstanding_calls() {
    let relay = Relay::start(false).await;
    let phone = Paired::new(60);
    let mut desktop = phone.register(&relay).await;
    let oversized = relay
        .request(&phone.cid)
        .bearer_auth(phone.bearer.to_text().as_str())
        .body(vec![b'x'; MAX_FRAME_BYTES + 1])
        .send()
        .await
        .unwrap();
    assert_eq!(oversized.status(), StatusCode::PAYLOAD_TOO_LARGE);

    let mut waiting = tokio::task::JoinSet::new();
    let mut frames = Vec::new();
    for _ in 0..MAX_OUTSTANDING {
        waiting.spawn(
            relay
                .request(&phone.cid)
                .bearer_auth(phone.bearer.to_text().as_str())
                .json(&phone.call)
                .send(),
        );
        frames.push(forwarded(&mut desktop).await);
    }
    assert_eq!(
        relay
            .call(&phone.cid, &phone.bearer, &phone.call)
            .await
            .status(),
        StatusCode::TOO_MANY_REQUESTS
    );
    for frame in frames {
        send_reply(&mut desktop, phone.reply(frame.request)).await;
    }
    while let Some(response) = waiting.join_next().await {
        assert_eq!(response.unwrap().unwrap().status(), StatusCode::OK);
    }
    // The server can close as soon as it sees the oversized frame header.
    let _ = desktop
        .send(Message::Text("x".repeat(MAX_FRAME_BYTES + 1).into()))
        .await;
    let end = timeout(Duration::from_secs(5), desktop.next())
        .await
        .unwrap();
    assert!(matches!(end, Some(Ok(Message::Close(_)) | Err(_)) | None));
}

#[tokio::test]
async fn rate_limits_count_refusals_and_ignore_untrusted_forwarded_addresses() {
    let relay = Relay::start(false).await;
    let cid = fingerprint(&Key::generate().unwrap());
    let other = fingerprint(&Key::generate().unwrap());
    // An untrusted peer cannot change its address with a header.
    for key in [&cid, &other] {
        for _ in 0..300 {
            let response = relay
                .request(key)
                .header("x-forwarded-for", "203.0.113.1")
                .send()
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::FORBIDDEN);
        }
    }
    let fresh = fingerprint(&Key::generate().unwrap());
    let limited = relay
        .request(&fresh)
        .header("x-forwarded-for", "203.0.113.2")
        .send()
        .await
        .unwrap();
    assert_eq!(limited.status(), StatusCode::TOO_MANY_REQUESTS);
    let registration = relay
        .http
        .get(format!("http://{}/v1/desktop", relay.addr))
        .send()
        .await
        .unwrap();
    assert_eq!(registration.status(), StatusCode::TOO_MANY_REQUESTS);
}

#[tokio::test]
async fn cid_limit_is_shared_across_addresses_behind_a_trusted_proxy() {
    let relay = Relay::start(true).await;
    let cid = fingerprint(&Key::generate().unwrap());
    for _ in 0..300 {
        let response = relay
            .request(&cid)
            .header("x-forwarded-for", "203.0.113.1")
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
    }
    let limited = relay
        .request(&cid)
        .header("x-forwarded-for", "203.0.113.1, 203.0.113.2")
        .send()
        .await
        .unwrap();
    assert_eq!(limited.status(), StatusCode::TOO_MANY_REQUESTS);
    let fresh = fingerprint(&Key::generate().unwrap());
    assert_eq!(
        relay
            .request(&fresh)
            .header("x-forwarded-for", "203.0.113.2")
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::FORBIDDEN
    );
}
