use super::*;
use crate::mobile::crypto;
use crate::mobile::tests::{NOW, NOW_MS, call as sealed_call, hub, paired, phone_for};
use crate::mobile::{MIN_PEER, VERSION};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

#[derive(Default)]
struct Fake {
    changed: AtomicUsize,
    ops: Mutex<Vec<Op>>,
}

#[async_trait::async_trait]
impl MobileBackend for Fake {
    fn asset(&self, path: &str) -> Option<Asset> {
        (path == "mobile.html" || path == "assets/app-1.js").then(|| Asset {
            bytes: path.as_bytes().to_vec(),
            mime: "text/html".into(),
        })
    }

    fn host_name(&self) -> String {
        "Mac".into()
    }

    async fn call(&self, _device: &PairedDevice, op: Op) -> Result<serde_json::Value, CallError> {
        let result = match &op {
            Op::Comment(_) => Err(CallError::from("forge".to_owned())),
            Op::Answer(_) => Err(CallError {
                category: "already_answered".into(),
                data: Some(serde_json::json!({ "by": { "via": "phone", "name": "Phone" } })),
            }),
            Op::Sync(args) => Ok(serde_json::to_value(crate::mobile::SyncReply {
                orchestrator: Some("o1".into()),
                ..crate::mobile::sync_reply(serde_json::json!(["q"]), args.since.as_deref())
            })
            .unwrap()),
            Op::Questions => Ok(serde_json::json!(["q"])),
            // A close the forge refuses: only the category reaches the phone (#1876).
            Op::Close(args) if args.number == 9 => Err(CallError::from("close_blocked".to_owned())),
            Op::Close(_) | Op::Finish(_) | Op::Snooze(_) | Op::Unsnooze(_) => {
                Ok(serde_json::json!({}))
            }
            Op::Repos | Op::Sessions(_) | Op::Status(_) | Op::Releases | Op::Overview(_) => {
                Ok(serde_json::json!({}))
            }
            Op::Item(args) => Ok(serde_json::json!({ "older": args.before.unwrap_or(0) })),
            Op::Autopilot(_) => Err(CallError::from("unknown_repo".to_owned())),
            Op::Feedback(_) => Ok(serde_json::json!({ "kind": "queued" })),
            Op::Remember(args) => Ok(serde_json::json!({ "decided": args.id })),
            Op::MergeBlock(args) => Ok(serde_json::json!({ "pull": args.pull })),
            Op::Relay | Op::Push(_) => unreachable!("the hub handles device enrollment"),
            Op::Tick(args) => {
                Ok(serde_json::json!([{ "index": args.index, "checked": args.checked }]))
            }
            // The server answers it itself; reaching the app would be a bug.
            Op::Unsupported => Err(CallError::from("reached_the_app".to_owned())),
        };
        self.ops.lock().unwrap().push(op);
        result
    }

    fn changed(&self) {
        self.changed.fetch_add(1, Ordering::SeqCst);
    }
}

fn get(path: &str) -> Request {
    Request {
        method: "GET".into(),
        path: path.into(),
        body: Vec::new(),
    }
}

fn post(path: &str, body: &impl serde::Serialize) -> Request {
    Request {
        method: "POST".into(),
        path: path.into(),
        body: serde_json::to_vec(body).unwrap(),
    }
}

fn pair_json(request: &crate::mobile::PairRequest) -> serde_json::Value {
    serde_json::json!({ "v": request.v, "p": request.p, "h": request.h, "c": request.c })
}

#[tokio::test]
async fn serves_the_app_and_refuses_other_paths() {
    let (_dir, _secrets, hub) = hub();
    let fake = Fake::default();
    let page = respond(&get("/"), &hub, &fake, NOW_MS).await;
    assert_eq!(page.status, 200);
    assert_eq!(page.body, b"mobile.html");
    assert!(!page.immutable);
    let script = respond(&get("/assets/app-1.js"), &hub, &fake, NOW_MS).await;
    assert_eq!(script.status, 200);
    assert!(script.immutable);
    for path in [
        "/assets/../secret",
        "/assets/.env",
        "/assets/a/b.js",
        "/mobile.json",
        "/x",
    ] {
        assert_eq!(
            respond(&get(path), &hub, &fake, NOW_MS).await.status,
            404,
            "{path}"
        );
    }
    assert_eq!(
        respond(&get("/api/call"), &hub, &fake, NOW_MS).await.status,
        405
    );
    let manifest = respond(&get("/manifest.webmanifest"), &hub, &fake, NOW_MS).await;
    assert_eq!(manifest.mime, "application/manifest+json");
    let wire = String::from_utf8(page.bytes()).unwrap();
    assert!(wire.starts_with("HTTP/1.1 200 OK\r\n"));
    assert!(wire.contains("Content-Security-Policy: default-src 'none'"));
    assert!(wire.contains("Cache-Control: no-store"));
}

#[tokio::test]
async fn the_page_may_call_the_active_relay() {
    let (_dir, _secrets, hub) = hub();
    let fake = Fake::default();
    let policy = |response: &Response| {
        let wire = String::from_utf8(response.bytes()).unwrap();
        wire.lines()
            .find_map(|line| line.strip_prefix("Content-Security-Policy: "))
            .unwrap()
            .to_owned()
    };
    let page = respond(&get("/"), &hub, &fake, NOW_MS).await;
    assert_eq!(policy(&page), CSP);
    hub.set_remote_origin(Some("https://relay.example"))
        .unwrap();
    let page = respond(&get("/"), &hub, &fake, NOW_MS).await;
    assert!(policy(&page).contains("connect-src 'self' https://relay.example;"));
    // Only the page itself: other answers keep the plain policy.
    let script = respond(&get("/assets/app-1.js"), &hub, &fake, NOW_MS).await;
    assert_eq!(policy(&script), CSP);
}

#[test]
fn the_policy_takes_only_a_plain_origin() {
    assert_eq!(csp(None), CSP);
    assert!(
        csp(Some("http://127.0.0.1:8191")).contains("connect-src 'self' http://127.0.0.1:8191;")
    );
    for odd in [
        "",
        "https://a; script-src *",
        "https://a\r\nX: y",
        "https://a b",
    ] {
        assert_eq!(csp(Some(odd)), CSP, "{odd:?}");
    }
}

#[tokio::test]
async fn pairs_and_answers_encrypted_calls() {
    let (_dir, _secrets, hub) = hub();
    let fake = Fake::default();
    let offer = hub.start_pairing(NOW).unwrap();
    let phone = phone_for(&offer, NOW_MS, None);
    let response = respond(
        &post("/api/pair", &pair_json(&phone.request)),
        &hub,
        &fake,
        NOW_MS,
    )
    .await;
    assert_eq!(response.status, 200);
    assert_eq!(fake.changed.load(Ordering::SeqCst), 1);
    let body: serde_json::Value = serde_json::from_slice(&response.body).unwrap();
    let welcome: serde_json::Value = serde_json::from_slice(
        &crypto::open(
            &phone.key,
            b"gitoodo-mobile-v1 paired",
            body["c"].as_str().unwrap(),
        )
        .unwrap(),
    )
    .unwrap();
    let device = welcome["device"].as_str().unwrap().to_owned();

    let op = serde_json::json!({ "op": "questions" });
    let request = sealed_call(&phone.key, &device, "r1", NOW_MS, &op);
    let body = serde_json::json!({ "v": request.v, "d": request.d, "c": request.c });
    let response = respond(&post("/api/call", &body), &hub, &fake, NOW_MS).await;
    assert_eq!(response.status, 200);
    let sealed: serde_json::Value = serde_json::from_slice(&response.body).unwrap();
    let aad = format!("gitoodo-mobile-v1 reply {device}");
    let reply: serde_json::Value = serde_json::from_slice(
        &crypto::open(&phone.key, aad.as_bytes(), sealed["c"].as_str().unwrap()).unwrap(),
    )
    .unwrap();
    assert_eq!(
        reply,
        serde_json::json!({ "re": "r1", "ok": true, "data": ["q"] })
    );
    // The same request again is a replay.
    let again = respond(&post("/api/call", &body), &hub, &fake, NOW_MS).await;
    assert_eq!(again.status, 401);
    assert_eq!(again.body, br#"{"error":"replay"}"#);
}

#[tokio::test]
async fn backend_errors_reach_the_phone_as_a_category() {
    let (_dir, _secrets, hub, key, device) = paired();
    let fake = Fake::default();
    let op = serde_json::json!({
        "op": "comment",
        "args": { "account": "a", "repo": "o/r", "number": 1, "kind": "issue", "body": "hi" }
    });
    let request = sealed_call(&key, &device, "r1", NOW_MS, &op);
    let body = serde_json::json!({ "v": request.v, "d": request.d, "c": request.c });
    let response = respond(&post("/api/call", &body), &hub, &fake, NOW_MS).await;
    let sealed: serde_json::Value = serde_json::from_slice(&response.body).unwrap();
    let aad = format!("gitoodo-mobile-v1 reply {device}");
    let reply: serde_json::Value = serde_json::from_slice(
        &crypto::open(&key, aad.as_bytes(), sealed["c"].as_str().unwrap()).unwrap(),
    )
    .unwrap();
    assert_eq!(reply["ok"], false);
    assert_eq!(reply["error"], "forge");
    assert_eq!(fake.ops.lock().unwrap().len(), 1);
}

/// One sealed call of the paired phone, opened again: the reply as the phone reads it.
async fn round_trip(
    hub: &MobileHub,
    fake: &Fake,
    key: &crypto::Key,
    device: &str,
    id: &str,
    op: &serde_json::Value,
) -> serde_json::Value {
    let request = sealed_call(key, device, id, NOW_MS, op);
    let body = serde_json::json!({ "v": request.v, "d": request.d, "c": request.c });
    let response = respond(&post("/api/call", &body), hub, fake, NOW_MS).await;
    assert_eq!(response.status, 200);
    let sealed: serde_json::Value = serde_json::from_slice(&response.body).unwrap();
    let aad = format!("gitoodo-mobile-v1 reply {device}");
    serde_json::from_slice(
        &crypto::open(key, aad.as_bytes(), sealed["c"].as_str().unwrap()).unwrap(),
    )
    .unwrap()
}

#[tokio::test]
async fn a_refused_answer_names_where_the_answer_came_from() {
    let (_dir, _secrets, hub, key, device) = paired();
    let fake = Fake::default();
    let op = serde_json::json!({
        "op": "answer",
        "args": {
            "account": "a", "repo": "o/r", "number": 1, "kind": "issue", "block": "b1",
            "answers": [{ "kind": "yesno", "number": 1, "yes": true }]
        }
    });
    let reply = round_trip(&hub, &fake, &key, &device, "r1", &op).await;
    assert_eq!(
        reply,
        serde_json::json!({
            "re": "r1", "ok": false, "error": "already_answered",
            "data": { "by": { "via": "phone", "name": "Phone" } }
        })
    );
}

#[tokio::test]
async fn sync_sends_the_list_only_when_its_version_changed() {
    let (_dir, _secrets, hub, key, device) = paired();
    let fake = Fake::default();
    let first = round_trip(
        &hub,
        &fake,
        &key,
        &device,
        "r1",
        &serde_json::json!({ "op": "sync", "args": {} }),
    )
    .await;
    assert_eq!(first["ok"], true);
    assert_eq!(first["data"]["items"], serde_json::json!(["q"]));
    let version = first["data"]["version"].as_str().unwrap().to_owned();
    let op = serde_json::json!({ "op": "sync", "args": { "since": version } });
    let same = round_trip(&hub, &fake, &key, &device, "r2", &op).await;
    assert_eq!(same["data"]["version"], version.as_str());
    assert!(same["data"].get("items").is_none());
    let op = serde_json::json!({ "op": "sync", "args": { "since": "older" } });
    let other = round_trip(&hub, &fake, &key, &device, "r3", &op).await;
    assert_eq!(other["data"]["items"], serde_json::json!(["q"]));
    // A page from before #1873 still reads the plain list.
    let old = round_trip(
        &hub,
        &fake,
        &key,
        &device,
        "r4",
        &serde_json::json!({ "op": "questions" }),
    )
    .await;
    assert_eq!(old["data"], serde_json::json!(["q"]));
}

#[tokio::test]
async fn refuses_unpaired_and_malformed_requests() {
    let (_dir, _secrets, hub) = hub();
    let fake = Fake::default();
    let garbage = Request {
        method: "POST".into(),
        path: "/api/call".into(),
        body: b"{".to_vec(),
    };
    assert_eq!(respond(&garbage, &hub, &fake, NOW_MS).await.status, 400);
    let unknown = serde_json::json!({ "v": crate::mobile::VERSION, "d": "x", "c": "AAAA" });
    let response = respond(&post("/api/call", &unknown), &hub, &fake, NOW_MS).await;
    assert_eq!(response.status, 401);
    assert_eq!(response.body, br#"{"error":"unpaired"}"#);
    let offerless =
        serde_json::json!({ "v": crate::mobile::VERSION, "p": "AAAA", "h": "AAAA", "c": "AAAA" });
    let response = respond(&post("/api/pair", &offerless), &hub, &fake, NOW_MS).await;
    assert_eq!(response.status, 410);
    assert!(fake.ops.lock().unwrap().is_empty());
}

#[test]
fn only_local_peers_may_connect() {
    for ip in [
        "192.168.1.5",
        "10.0.0.2",
        "172.16.4.1",
        "127.0.0.1",
        "169.254.1.1",
        "::1",
        "fe80::1",
        "fd00::1",
        "::ffff:192.168.50.2",
    ] {
        assert!(local_peer(ip.parse().unwrap()), "{ip}");
    }
    for ip in ["8.8.8.8", "100.64.0.1", "2001:db8::1", "::ffff:8.8.8.8"] {
        assert!(!local_peer(ip.parse().unwrap()), "{ip}");
    }
}

#[test]
fn heads_parse_and_limits_hold() {
    assert_eq!(
        parse_head("POST /api/call?x=1 HTTP/1.1\r\nHost: a\r\ncontent-length: 12"),
        Ok(("POST".into(), "/api/call".into(), 12))
    );
    assert_eq!(parse_head("GET http://evil/ HTTP/1.1"), Err(400));
    assert_eq!(parse_head("POST / HTTP/1.1\r\nContent-Length: x"), Err(400));
    assert_eq!(
        parse_head(&format!(
            "POST / HTTP/1.1\r\nContent-Length: {}",
            MAX_BODY + 1
        )),
        Err(413)
    );
}

#[tokio::test]
async fn serves_over_a_socket_until_stopped() {
    let (_dir, _secrets, hub) = hub();
    let hub = Arc::new(hub);
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let (stop_tx, stop_rx) = watch::channel(false);
    let server = tokio::spawn(serve(listener, hub, Arc::new(Fake::default()), stop_rx));
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port))
        .await
        .unwrap();
    stream
        .write_all(b"GET / HTTP/1.1\r\nHost: x\r\n\r\n")
        .await
        .unwrap();
    let mut out = String::new();
    stream.read_to_string(&mut out).await.unwrap();
    assert!(out.starts_with("HTTP/1.1 200 OK"));
    assert!(out.ends_with("mobile.html"));
    stop_tx.send(true).unwrap();
    tokio::time::timeout(Duration::from_secs(5), server)
        .await
        .unwrap()
        .unwrap();
}

#[tokio::test]
async fn item_actions_travel_sealed_and_a_refusal_names_its_category() {
    let (_dir, _secrets, hub, key, device) = paired();
    let fake = Fake::default();
    let item = serde_json::json!({ "account": "a", "repo": "o/r", "number": 1, "kind": "issue" });
    let with = |extra: serde_json::Value| {
        let mut args = item.clone();
        for (k, v) in extra.as_object().unwrap() {
            args[k] = v.clone();
        }
        args
    };
    let ops = [
        serde_json::json!({ "op": "close", "args": with(serde_json::json!({ "reason": "done" })) }),
        serde_json::json!({ "op": "finish", "args": with(serde_json::json!({
            "finish": { "done": { "close": true } }, "lead": "Done.", "note": "ok", "label": "Note"
        })) }),
        serde_json::json!({ "op": "finish", "args": with(serde_json::json!({
            "finish": "hand_back", "lead": "Back to the orchestrator."
        })) }),
        serde_json::json!({ "op": "tick", "args": with(serde_json::json!({
            "index": 0, "text": "Check it", "checked": true
        })) }),
        serde_json::json!({ "op": "snooze", "args": {
            "account": "a", "repo": "o/r", "number": 1, "until": NOW + 3600
        } }),
        serde_json::json!({ "op": "unsnooze", "args": {
            "account": "a", "repo": "o/r", "number": 1
        } }),
    ];
    for (n, op) in ops.iter().enumerate() {
        let reply = round_trip(&hub, &fake, &key, &device, &format!("a{n}"), op).await;
        assert_eq!(reply["ok"], true, "{op}");
    }
    let names: Vec<&str> = fake.ops.lock().unwrap().iter().map(op_name).collect();
    assert_eq!(
        names,
        ["close", "finish", "finish", "tick", "snooze", "unsnooze"]
    );

    let blocked = serde_json::json!({ "op": "close", "args": {
        "account": "a", "repo": "o/r", "number": 9, "kind": "issue"
    } });
    let reply = round_trip(&hub, &fake, &key, &device, "b1", &blocked).await;
    assert_eq!(
        reply,
        serde_json::json!({ "re": "b1", "ok": false, "error": "close_blocked" })
    );

    // The same close again is a replay and never reaches the app.
    let request = sealed_call(&key, &device, "b1", NOW_MS, &blocked);
    let body = serde_json::json!({ "v": request.v, "d": request.d, "c": request.c });
    let again = respond(&post("/api/call", &body), &hub, &fake, NOW_MS).await;
    assert_eq!(again.body, br#"{"error":"replay"}"#);
    // A device that is not paired cannot close anything.
    let foreign = sealed_call(&key, "someone", "c1", NOW_MS, &blocked);
    let body = serde_json::json!({ "v": foreign.v, "d": foreign.d, "c": foreign.c });
    let refused = respond(&post("/api/call", &body), &hub, &fake, NOW_MS).await;
    assert_eq!(refused.body, br#"{"error":"unpaired"}"#);
    assert_eq!(fake.ops.lock().unwrap().len(), 7);
}

/// A call of the paired phone in protocol version `v` (and `m`, the oldest it speaks), as the
/// server answers it.
async fn call_as(
    hub: &MobileHub,
    fake: &Fake,
    key: &crypto::Key,
    device: &str,
    id: &str,
    version: (u8, Option<u8>),
    op: &serde_json::Value,
) -> Response {
    let request = sealed_call(key, device, id, NOW_MS, op);
    let mut body = serde_json::json!({ "v": version.0, "d": request.d, "c": request.c });
    if let Some(m) = version.1 {
        body["m"] = m.into();
    }
    respond(&post("/api/call", &body), hub, fake, NOW_MS).await
}

fn opened(key: &crypto::Key, device: &str, response: &Response) -> serde_json::Value {
    assert_eq!(response.status, 200);
    let sealed: serde_json::Value = serde_json::from_slice(&response.body).unwrap();
    let aad = format!("gitoodo-mobile-v1 reply {device}");
    serde_json::from_slice(
        &crypto::open(key, aad.as_bytes(), sealed["c"].as_str().unwrap()).unwrap(),
    )
    .unwrap()
}

/// An installed phone app of an older protocol cannot reload: the desktop serves it in the shape
/// it reads, down to `MIN_PEER` (`docs/mobile.md`, "Compatibility").
#[tokio::test]
async fn an_older_phone_is_served_in_its_own_shape() {
    let (_dir, _secrets, hub, key, device) = paired();
    let fake = Fake::default();
    let sync = serde_json::json!({ "op": "sync", "args": { "since": null } });
    for old in MIN_PEER..VERSION {
        let id = format!("o{old}");
        let response = call_as(&hub, &fake, &key, &device, &id, (old, None), &sync).await;
        let reply = opened(&key, &device, &response);
        assert_eq!(reply["ok"], true, "version {old}");
        assert_eq!(reply["data"]["items"], serde_json::json!(["q"]));
        // The orchestrator arrived with version 3: an older phone never sees its version.
        assert!(reply["data"].get("orchestrator").is_none(), "version {old}");
        // What it does not know it ignores; a newer app reads the range and the capabilities.
        assert_eq!(reply["data"]["protocol"]["version"], VERSION);
    }
    let current = call_as(&hub, &fake, &key, &device, "c", (VERSION, None), &sync).await;
    assert_eq!(
        opened(&key, &device, &current)["data"]["orchestrator"],
        "o1"
    );
}

#[tokio::test]
async fn a_phone_below_the_minimum_or_only_newer_is_told_which_side_to_update() {
    let (_dir, _secrets, hub, key, device) = paired();
    let fake = Fake::default();
    let op = serde_json::json!({ "op": "questions" });
    let range = serde_json::json!({ "version": VERSION, "min": MIN_PEER });
    let too_old = call_as(&hub, &fake, &key, &device, "r1", (MIN_PEER - 1, None), &op).await;
    assert_eq!(too_old.status, 400);
    let body: serde_json::Value = serde_json::from_slice(&too_old.body).unwrap();
    assert_eq!(
        body,
        serde_json::json!({ "error": "outdated", "protocol": range })
    );

    let newer = VERSION + 1;
    for (id, version) in [("r2", (newer, None)), ("r3", (newer, Some(newer)))] {
        let response = call_as(&hub, &fake, &key, &device, id, version, &op).await;
        assert_eq!(response.status, 400);
        let body: serde_json::Value = serde_json::from_slice(&response.body).unwrap();
        assert_eq!(
            body,
            serde_json::json!({ "error": "desktop_outdated", "protocol": range })
        );
    }
    assert!(fake.ops.lock().unwrap().is_empty());
    // A newer phone that still speaks this version is served in it.
    let served = call_as(
        &hub,
        &fake,
        &key,
        &device,
        "r4",
        (newer, Some(VERSION)),
        &op,
    )
    .await;
    assert_eq!(
        opened(&key, &device, &served)["data"],
        serde_json::json!(["q"])
    );
}

/// A newer phone's op this desktop does not know fails alone, sealed, and never reaches the app;
/// the next call of the same phone goes through.
#[tokio::test]
async fn an_unknown_op_is_refused_per_call() {
    let (_dir, _secrets, hub, key, device) = paired();
    let fake = Fake::default();
    let op = serde_json::json!({ "op": "teleport", "args": { "to": "moon" } });
    let reply = round_trip(&hub, &fake, &key, &device, "u1", &op).await;
    assert_eq!(
        reply,
        serde_json::json!({ "re": "u1", "ok": false, "error": "unsupported" })
    );
    assert!(fake.ops.lock().unwrap().is_empty());
    // Unknown fields in the envelope, the call and the arguments are ignored.
    let call = serde_json::json!({
        "op": "sync", "args": { "since": null, "extra": [1] }, "trace": "x"
    });
    let request = sealed_call(&key, &device, "u2", NOW_MS, &call);
    let body = serde_json::json!({
        "v": request.v, "d": request.d, "c": request.c, "relay": { "hop": 1 }
    });
    let response = respond(&post("/api/call", &body), &hub, &fake, NOW_MS).await;
    assert_eq!(opened(&key, &device, &response)["ok"], true);
}

#[tokio::test]
async fn an_older_phone_pairs_with_a_newer_desktop() {
    let (_dir, _secrets, hub) = hub();
    let fake = Fake::default();
    let offer = hub.start_pairing(NOW).unwrap();
    assert_eq!(offer.m, Some(MIN_PEER));
    let phone = phone_for(&offer, NOW_MS, None);
    let mut body = pair_json(&phone.request);
    body["v"] = 2.into();
    let response = respond(&post("/api/pair", &body), &hub, &fake, NOW_MS).await;
    assert_eq!(response.status, 200);
    // One below the minimum is told to update, with the range.
    let offer = hub.start_pairing(NOW).unwrap();
    let phone = phone_for(&offer, NOW_MS, None);
    let mut body = pair_json(&phone.request);
    body["v"] = (MIN_PEER - 1).into();
    let refused = respond(&post("/api/pair", &body), &hub, &fake, NOW_MS).await;
    assert_eq!(refused.status, 400);
    assert!(
        String::from_utf8(refused.body)
            .unwrap()
            .contains(r#""error":"outdated""#)
    );
}

/// The native phone app's client (`gitoodo_mobile_protocol::client`, #1894) against the real
/// server over HTTP: it pairs from the code the settings show and runs the ops of the page with
/// their refusals.
#[tokio::test]
async fn the_native_apps_client_pairs_and_calls_over_http() {
    use gitoodo_mobile_protocol::client::Client;
    use gitoodo_mobile_protocol::phone::{Refusal, read_link};

    let (_dir, _secrets, hub) = hub();
    let hub = Arc::new(hub);
    let fake = Arc::new(Fake::default());
    let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .await
        .unwrap();
    let port = listener.local_addr().unwrap().port();
    let (stop, stopped) = watch::channel(false);
    let backend: Arc<dyn MobileBackend> = fake.clone();
    let server = tokio::spawn(serve(listener, Arc::clone(&hub), backend, stopped));

    let offer = hub.start_pairing(now_ms() / 1000).unwrap();
    let url = crate::mobile::page_url(Ipv4Addr::LOCALHOST, port, Some(&offer));
    let link = read_link(&url).unwrap();
    let client = Client::new().unwrap();
    let paired = client.pair(&link, "iPhone · App", now_ms()).await.unwrap();
    assert_eq!(paired.host, "Mac");
    assert_eq!(hub.devices()[0].name, "iPhone · App");
    // The code is used up.
    let again = client.pair(&link, "Other", now_ms()).await.unwrap_err();
    assert_eq!(again.category, "pairing");

    let item = serde_json::json!({ "account": "a", "repo": "o/r", "number": 7, "kind": "issue" });
    let with = |extra: serde_json::Value| {
        let mut args = item.clone();
        args.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        args
    };
    let synced = client
        .call(
            &paired,
            "sync",
            &serde_json::json!({ "since": null }),
            now_ms(),
        )
        .await
        .unwrap();
    assert_eq!(synced["items"], serde_json::json!(["q"]));
    assert_eq!(
        synced["caps"],
        serde_json::json!([
            "item_actions",
            "orchestrator",
            "push",
            "snoozed",
            "status",
            "releases",
            "history",
            "memory",
            "merge_blocks"
        ])
    );
    assert_eq!(client.spoken(), VERSION);
    // The orchestrator's ops go out from the app as well.
    let repos = client
        .call(&paired, "repos", &serde_json::Value::Null, now_ms())
        .await;
    assert_eq!(repos.unwrap(), serde_json::json!({}));
    let version = synced["version"].clone();
    let unchanged = client
        .call(
            &paired,
            "sync",
            &serde_json::json!({ "since": version }),
            now_ms(),
        )
        .await
        .unwrap();
    assert!(unchanged.get("items").is_none());

    let answer = with(serde_json::json!({
        "block": "b1",
        "answers": [{ "kind": "yesno", "number": 1, "yes": true }],
        "note": null,
    }));
    assert_eq!(
        client
            .call(&paired, "answer", &answer, now_ms())
            .await
            .unwrap_err(),
        Refusal {
            category: "already_answered".into(),
            data: Some(serde_json::json!({ "by": { "via": "phone", "name": "Phone" } })),
        }
    );
    let comment = with(serde_json::json!({ "body": "Thanks" }));
    let refused = client.call(&paired, "comment", &comment, now_ms()).await;
    assert_eq!(refused.unwrap_err().category, "forge");
    let mut blocked = with(serde_json::json!({ "reason": null }));
    blocked["number"] = 9.into();
    let refused = client.call(&paired, "close", &blocked, now_ms()).await;
    assert_eq!(refused.unwrap_err().category, "close_blocked");
    let finish = with(serde_json::json!({
        "finish": "hand_back", "lead": "Back", "note": null, "label": null,
    }));
    assert_eq!(
        client
            .call(&paired, "finish", &finish, now_ms())
            .await
            .unwrap(),
        serde_json::json!({})
    );
    let tick = with(serde_json::json!({ "index": 2, "text": "Step", "checked": true }));
    assert_eq!(
        client.call(&paired, "tick", &tick, now_ms()).await.unwrap(),
        serde_json::json!([{ "index": 2, "checked": true }])
    );
    let snooze = serde_json::json!({ "account": "a", "repo": "o/r", "number": 7, "until": 1 });
    client
        .call(&paired, "snooze", &snooze, now_ms())
        .await
        .unwrap();
    assert_eq!(fake.ops.lock().unwrap().len(), 9);

    // A phone the desktop no longer knows is told so.
    hub.remove_device(&paired.device).unwrap();
    let lost = client
        .call(
            &paired,
            "sync",
            &serde_json::json!({ "since": null }),
            now_ms(),
        )
        .await
        .unwrap_err();
    assert_eq!(lost.category, "unpaired");

    stop.send(true).unwrap();
    server.await.unwrap();
}

#[tokio::test]
async fn the_push_op_stores_the_address_in_the_hub_without_the_app() {
    let (_dir, _secrets, hub, key, device) = paired();
    let fake = Fake::default();
    let op = serde_json::json!({ "op": "push", "args": {
        "platform": "fcm", "token": "tok:1", "grant": "g1" } });
    let reply = round_trip(&hub, &fake, &key, &device, "p1", &op).await;
    assert_eq!(reply["ok"], true, "{reply}");
    assert_eq!(reply["data"]["relay"], crate::mobile::push::DEFAULT_RELAY);
    let stored = hub.devices()[0].push.clone().unwrap();
    assert_eq!(stored.token, "tok:1");
    assert!(fake.ops.lock().unwrap().is_empty());
    assert_eq!(fake.changed.load(Ordering::SeqCst), 1);

    let bad = serde_json::json!({ "op": "push", "args": {
        "platform": "apns", "token": "has space", "grant": "g" } });
    let reply = round_trip(&hub, &fake, &key, &device, "p2", &bad).await;
    assert_eq!(reply["error"], "malformed");
    assert_eq!(hub.devices()[0].push.as_ref().unwrap().token, "tok:1");

    let off = serde_json::json!({ "op": "push", "args": null });
    let reply = round_trip(&hub, &fake, &key, &device, "p3", &off).await;
    assert_eq!(reply["ok"], true);
    assert!(hub.devices()[0].push.is_none());
}

#[tokio::test]
async fn relay_capability_and_sealed_grant_follow_remote_setting() {
    let (_dir, _secrets, hub) = hub();
    hub.set_remote_origin(Some("https://remote.example"))
        .unwrap();
    let offer = hub.start_pairing(NOW_MS / 1000).unwrap();
    let phone = phone_for(&offer, NOW_MS, None);
    let (_, device) = hub.pair(&phone.request, NOW_MS, "Desktop").unwrap();
    assert_eq!(
        hub.relay_registration(NOW_MS / 1000)
            .unwrap()
            .unwrap()
            .grants
            .len(),
        1
    );
    let fake = Fake::default();
    let relay = serde_json::json!({"op":"relay"});
    let reply = round_trip(&hub, &fake, &phone.key, &device.id, "grant", &relay).await;
    assert_eq!(reply["data"]["cid"], offer.cid.unwrap());
    assert_eq!(reply["data"]["relay_origin"], offer.relay_origin.unwrap());
    let sync = serde_json::json!({"op":"sync","args":{}});
    let reply = round_trip(&hub, &fake, &phone.key, &device.id, "enabled", &sync).await;
    assert!(
        reply["data"]["caps"]
            .as_array()
            .unwrap()
            .contains(&serde_json::json!("relay"))
    );
    hub.set_remote_origin(None).unwrap();
    let reply = round_trip(&hub, &fake, &phone.key, &device.id, "disabled", &relay).await;
    assert_eq!(reply["error"], "unsupported");
}
