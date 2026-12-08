//! The link against the real relay service (`gitoodo-mobile-relay`), started on a local port,
//! and a phone that calls it over HTTP like the app does on the go.

use super::*;
use crate::mobile::tests::{call as sealed_call, paired};
use crate::mobile::{CallError, CallRequest, Key, Op, aad_reply, crypto};
use crate::store::mobile::PairedDevice;
use std::net::SocketAddr;
use std::sync::Mutex;
use tokio::net::TcpListener;
use tokio::sync::oneshot;

#[derive(Default)]
struct Fake {
    ops: Mutex<Vec<&'static str>>,
}

#[async_trait::async_trait]
impl MobileBackend for Fake {
    fn asset(&self, _path: &str) -> Option<server::Asset> {
        None
    }

    fn host_name(&self) -> String {
        "Mac".into()
    }

    async fn call(&self, _device: &PairedDevice, op: Op) -> Result<serde_json::Value, CallError> {
        let (name, result) = match op {
            Op::Questions => ("questions", Ok(serde_json::json!(["q"]))),
            // The card was answered elsewhere first: the phone learns where from (#1873).
            Op::Answer(_) => (
                "answer",
                Err(CallError {
                    category: "already_answered".into(),
                    data: Some(serde_json::json!({ "by": { "via": "app" } })),
                }),
            ),
            _ => ("other", Err(CallError::from("unexpected".to_owned()))),
        };
        self.ops.lock().unwrap().push(name);
        result
    }

    fn changed(&self) {}
}

struct Relay {
    addr: SocketAddr,
    stop: Option<oneshot::Sender<()>>,
}

impl Relay {
    async fn start_on(listener: TcpListener) -> Self {
        let addr = listener.local_addr().unwrap();
        let (stop, stopped) = oneshot::channel::<()>();
        tokio::spawn(gitoodo_mobile_relay::serve(listener, None, async {
            let _ = stopped.await;
        }));
        Self {
            addr,
            stop: Some(stop),
        }
    }

    async fn start() -> Self {
        Self::start_on(TcpListener::bind("127.0.0.1:0").await.unwrap()).await
    }

    fn origin(&self) -> String {
        format!("http://{}", self.addr)
    }

    /// What the phone does on the go: post the sealed call with its bearer.
    async fn call(&self, cid: &str, bearer: &Key, call: &CallRequest) -> reqwest::Response {
        reqwest::Client::builder()
            .no_proxy()
            .build()
            .unwrap()
            .post(format!("http://{}/v1/call/{cid}", self.addr))
            .bearer_auth(bearer.to_text().as_str())
            .json(call)
            .timeout(Duration::from_secs(35))
            .send()
            .await
            .unwrap()
    }
}

impl Drop for Relay {
    fn drop(&mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
    }
}

struct Link {
    state: watch::Receiver<LinkState>,
    stop: watch::Sender<bool>,
    backend: Arc<Fake>,
}

impl Link {
    fn start(hub: &Arc<MobileHub>) -> Self {
        let (stop, stopped) = watch::channel(false);
        let (state, watching) = watch::channel(LinkState::Off);
        let backend = Arc::new(Fake::default());
        let dyn_backend: Arc<dyn MobileBackend> = backend.clone();
        tokio::spawn(run(Arc::clone(hub), dyn_backend, stopped, state));
        Self {
            state: watching,
            stop,
            backend,
        }
    }

    async fn reaches(&mut self, wanted: LinkState) {
        timeout(
            Duration::from_secs(15),
            self.state.wait_for(|state| *state == wanted),
        )
        .await
        .unwrap_or_else(|_| panic!("the link never reached {wanted:?}"))
        .unwrap();
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        let _ = self.stop.send(true);
    }
}

struct Phone {
    key: Key,
    device: String,
    cid: String,
    bearer: Key,
}

impl Phone {
    fn call(&self, id: &str, op: &serde_json::Value) -> CallRequest {
        sealed_call(&self.key, &self.device, id, now_ms(), op)
    }

    /// Opens a sealed reply as the phone does and checks it answers `id`.
    async fn open(&self, response: reqwest::Response, id: &str) -> serde_json::Value {
        assert_eq!(response.status(), 200);
        let body: serde_json::Value = response.json().await.unwrap();
        let plain = crypto::open(
            &self.key,
            &aad_reply(&self.device),
            body["c"].as_str().unwrap(),
        )
        .unwrap();
        let reply: serde_json::Value = serde_json::from_slice(&plain).unwrap();
        assert_eq!(reply["re"], id);
        reply
    }
}

/// A paired phone with a grant for `relay`, as after its `relay` op on the local network.
fn enrolled(relay: &Relay) -> (tempfile::TempDir, Arc<MobileHub>, Phone) {
    let (dir, _secrets, hub, key, device) = paired();
    hub.set_remote(true, Some(&relay.origin()), now_secs())
        .unwrap();
    let grant = hub.relay_grant(&device, now_secs()).unwrap();
    assert_eq!(grant.relay_origin, relay.origin());
    let bearer = grant.bearer(&key).unwrap();
    let phone = Phone {
        key,
        device,
        cid: grant.cid,
        bearer,
    };
    (dir, Arc::new(hub), phone)
}

/// Repeats the call until the relay gives `status`: a published change takes a moment.
async fn until_status(relay: &Relay, phone: &Phone, status: u16) {
    for attempt in 0..100 {
        let call = phone.call(
            &format!("probe-{status}-{attempt}"),
            &serde_json::json!({"op":"questions"}),
        );
        if relay.call(&phone.cid, &phone.bearer, &call).await.status() == status {
            return;
        }
        sleep(Duration::from_millis(50)).await;
    }
    panic!("the relay never answered {status}");
}

#[tokio::test]
async fn calls_take_the_local_path_and_the_switch_acts_at_once() {
    let relay = Relay::start().await;
    let (_dir, hub, phone) = enrolled(&relay);
    let mut link = Link::start(&hub);
    link.reaches(LinkState::Connected).await;

    let questions = phone.call("q1", &serde_json::json!({"op":"questions"}));
    let reply = phone
        .open(
            relay.call(&phone.cid, &phone.bearer, &questions).await,
            "q1",
        )
        .await;
    assert_eq!(reply["ok"], true);
    assert_eq!(reply["data"], serde_json::json!(["q"]));

    // "Answered once" stays the backend's: the relay only carries the sealed refusal.
    let answer = serde_json::json!({"op":"answer","args":{
        "account":"a","repo":"o/r","number":1,"kind":"issue","block":"b","answers":[]}});
    let reply = phone
        .open(
            relay
                .call(&phone.cid, &phone.bearer, &phone.call("a1", &answer))
                .await,
            "a1",
        )
        .await;
    assert_eq!(reply["ok"], false);
    assert_eq!(reply["error"], "already_answered");
    assert_eq!(reply["data"]["by"]["via"], "app");
    assert_eq!(*link.backend.ops.lock().unwrap(), ["questions", "answer"]);

    // Switched off: the socket closes and the relay refuses the phone at once.
    hub.set_remote(false, Some(&relay.origin()), now_secs())
        .unwrap();
    link.reaches(LinkState::Off).await;
    until_status(&relay, &phone, 403).await;

    // On again: the same registration and the phone's grant work without a new pairing.
    hub.set_remote(true, Some(&relay.origin()), now_secs())
        .unwrap();
    link.reaches(LinkState::Connected).await;
    until_status(&relay, &phone, 200).await;

    // Unpairing withdraws the verifier on the open socket.
    hub.remove_device(&phone.device).unwrap();
    until_status(&relay, &phone, 403).await;
}

#[tokio::test]
async fn a_new_grant_is_published_on_the_open_socket() {
    let relay = Relay::start().await;
    let (_dir, _secrets, hub, key, device) = paired();
    let hub = Arc::new(hub);
    hub.set_remote(true, Some(&relay.origin()), now_secs())
        .unwrap();
    let mut link = Link::start(&hub);
    link.reaches(LinkState::Connected).await;
    let grant = hub.relay_grant(&device, now_secs()).unwrap();
    let phone = Phone {
        bearer: grant.bearer(&key).unwrap(),
        key,
        device,
        cid: grant.cid,
    };
    until_status(&relay, &phone, 200).await;
}

#[tokio::test]
async fn reconnects_with_backoff_once_the_relay_is_up() {
    let spare = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = spare.local_addr().unwrap();
    drop(spare);
    let relay_origin = format!("http://{addr}");
    let (_dir, _secrets, hub, key, device) = paired();
    hub.set_remote(true, Some(&relay_origin), now_secs())
        .unwrap();
    let grant = hub.relay_grant(&device, now_secs()).unwrap();
    let hub = Arc::new(hub);
    let mut link = Link::start(&hub);
    link.reaches(LinkState::Offline).await;
    let relay = Relay::start_on(TcpListener::bind(addr).await.unwrap()).await;
    link.reaches(LinkState::Connected).await;
    let phone = Phone {
        bearer: grant.bearer(&key).unwrap(),
        key,
        device,
        cid: grant.cid,
    };
    until_status(&relay, &phone, 200).await;
}

#[tokio::test]
async fn a_call_the_desktop_cannot_open_gets_no_reply() {
    let relay = Relay::start().await;
    let (_dir, hub, phone) = enrolled(&relay);
    let mut link = Link::start(&hub);
    link.reaches(LinkState::Connected).await;
    let stale = sealed_call(
        &phone.key,
        &phone.device,
        "old",
        now_ms() - 10 * 60 * 1000,
        &serde_json::json!({"op":"questions"}),
    );
    let response = timeout(
        Duration::from_secs(40),
        relay.call(&phone.cid, &phone.bearer, &stale),
    )
    .await
    .unwrap();
    assert_eq!(response.status(), 504);
    assert!(link.backend.ops.lock().unwrap().is_empty());
    assert_eq!(*link.state.borrow(), LinkState::Connected);
}

#[test]
fn backoff_doubles_up_to_five_minutes_with_jitter() {
    let mut backoff = Backoff::default();
    let mut base = BACKOFF_MIN;
    for _ in 0..20 {
        let wait = backoff.wait();
        assert!(wait >= base / 2 && wait <= base, "{wait:?} for {base:?}");
        base = (base * 2).min(BACKOFF_MAX);
    }
    backoff.reset();
    assert!(backoff.wait() <= BACKOFF_MIN);
}

#[test]
fn socket_url_follows_the_origin() {
    assert_eq!(
        socket_url("https://relay.example").unwrap().as_str(),
        "wss://relay.example/v1/desktop"
    );
    assert_eq!(
        socket_url("http://127.0.0.1:8091").unwrap().as_str(),
        "ws://127.0.0.1:8091/v1/desktop"
    );
    assert!(socket_url("ftp://relay.example").is_none());
}
