use super::*;
use crate::crypto::{self, HostSecret};
use crate::{PairingOffer, VERSION};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

fn now_ms() -> i64 {
    i64::try_from(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis(),
    )
    .unwrap()
}

#[test]
fn pairing_tries_again_only_within_its_patience_and_the_offer() {
    let now = 1_800_000_000_000;
    let expiry = now / 1000 + 600;
    assert!(pair_again(Duration::ZERO, expiry, now));
    assert!(pair_again(Duration::from_secs(59), expiry, now));
    assert!(!pair_again(PAIR_PATIENCE, expiry, now));
    assert!(!pair_again(Duration::from_secs(1), now / 1000, now));
}

/// iOS refuses the first connection into the local network while its question shows: the
/// desktop's port answers only later, and the one scan still pairs (or here, reaches it).
#[tokio::test]
async fn pairing_waits_for_a_desktop_that_becomes_reachable() {
    // A free port that nothing listens on yet.
    let port = TcpListener::bind("127.0.0.1:0")
        .await
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let host = HostSecret::generate().unwrap();
    let link = Link {
        base: format!("http://127.0.0.1:{port}"),
        offer: PairingOffer {
            v: VERSION,
            m: None,
            k: crypto::encode(host.public()),
            t: crypto::encode(host.token()),
            x: now_ms() / 1000 + 600,
            r: None,
            relay_origin: None,
            cid: None,
        },
    };
    let desktop = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(1500)).await;
        let listener = TcpListener::bind(("127.0.0.1", port)).await.unwrap();
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut request = vec![0_u8; 8192];
        let _ = stream.read(&mut request).await.unwrap();
        let body = r#"{"error":"pairing"}"#;
        let reply = format!(
            "HTTP/1.1 410 Gone\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
            body.len()
        );
        stream.write_all(reply.as_bytes()).await.unwrap();
    });
    let started = Instant::now();
    let refused = Client::new()
        .unwrap()
        .pair(&link, "Phone", now_ms())
        .await
        .unwrap_err();
    // Reached after the port opened, and the desktop's own refusal ends the tries at once.
    assert_eq!(refused.category, "pairing");
    assert!(started.elapsed() >= Duration::from_millis(1500));
    assert!(started.elapsed() < Duration::from_secs(10));
    desktop.await.unwrap();
}

#[tokio::test]
async fn pairing_gives_up_on_an_expired_offer() {
    let port = TcpListener::bind("127.0.0.1:0")
        .await
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let host = HostSecret::generate().unwrap();
    let now = now_ms();
    let link = Link {
        base: format!("http://127.0.0.1:{port}"),
        offer: PairingOffer {
            v: VERSION,
            m: None,
            k: crypto::encode(host.public()),
            t: crypto::encode(host.token()),
            // Valid for this try only.
            x: now / 1000 + 1,
            r: None,
            relay_origin: None,
            cid: None,
        },
    };
    let started = Instant::now();
    let refused = Client::new()
        .unwrap()
        .pair(&link, "Phone", now)
        .await
        .unwrap_err();
    assert!(matches!(refused.category.as_str(), "network" | "expired"));
    assert!(started.elapsed() < Duration::from_secs(5));
}

/// A desktop that answers every request with `body` (status 400) and reports the versions the
/// requests named.
async fn refusing_desktop(
    body: &'static str,
    requests: usize,
) -> (u16, tokio::task::JoinHandle<Vec<u64>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let desktop = tokio::spawn(async move {
        let mut versions = Vec::new();
        for _ in 0..requests {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = Vec::new();
            let mut chunk = vec![0_u8; 8192];
            // Head and body: read until the JSON body is complete.
            let json = loop {
                let read = stream.read(&mut chunk).await.unwrap();
                request.extend_from_slice(&chunk[..read]);
                let text = String::from_utf8_lossy(&request).into_owned();
                if let Some((_, json)) = text.split_once("\r\n\r\n")
                    && let Ok(value) = serde_json::from_str::<serde_json::Value>(json)
                {
                    break value;
                }
            };
            versions.push(json["v"].as_u64().unwrap());
            let reply = format!(
                "HTTP/1.1 400 Bad Request\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(reply.as_bytes()).await.unwrap();
        }
        versions
    });
    (port, desktop)
}

fn paired_at(port: u16) -> Paired {
    let secret = serde_json::json!({
        "base": format!("http://127.0.0.1:{port}"),
        "device": "d1",
        "host": "Mac",
        "key": crypto::encode(&[7; 32]),
    });
    Paired::from_secret(&secret.to_string()).unwrap()
}

/// A desktop before the compatibility window refuses every version but its own with a bare
/// `outdated`: the app steps down through the versions it speaks, and once none is left the
/// desktop is the one to update.
#[tokio::test]
async fn a_desktop_before_the_window_is_tried_in_every_older_version() {
    let tries = usize::from(VERSION - crate::MIN_PEER) + 1;
    let (port, desktop) = refusing_desktop(r#"{"error":"outdated"}"#, tries).await;
    let client = Client::new().unwrap();
    let refused = client
        .call(
            &paired_at(port),
            "sync",
            &serde_json::json!({ "since": null }),
            now_ms(),
        )
        .await
        .unwrap_err();
    assert_eq!(refused.category, "desktop_outdated");
    let expected: Vec<u64> = (crate::MIN_PEER..=VERSION).rev().map(u64::from).collect();
    assert_eq!(desktop.await.unwrap(), expected);
}

/// A desktop since the window names its range with the refusal; the app does not try again.
#[tokio::test]
async fn a_desktop_that_names_its_range_is_believed() {
    let (port, desktop) = refusing_desktop(
        r#"{"error":"outdated","protocol":{"version":9,"min":8}}"#,
        1,
    )
    .await;
    let client = Client::new().unwrap();
    let refused = client
        .call(
            &paired_at(port),
            "questions",
            &serde_json::Value::Null,
            now_ms(),
        )
        .await
        .unwrap_err();
    assert_eq!(refused.category, "outdated");
    assert_eq!(desktop.await.unwrap(), [u64::from(VERSION)]);
    assert_eq!(client.spoken(), VERSION);
}

/// The relay answers a registration with its grant; the token goes out with platform and env.
#[tokio::test]
async fn registers_the_push_token_at_the_relay() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let relay = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut request = Vec::new();
        let mut chunk = vec![0_u8; 8192];
        let (head, json) = loop {
            let read = stream.read(&mut chunk).await.unwrap();
            request.extend_from_slice(&chunk[..read]);
            let text = String::from_utf8_lossy(&request).into_owned();
            if let Some((head, json)) = text.split_once("\r\n\r\n")
                && let Ok(value) = serde_json::from_str::<serde_json::Value>(json)
            {
                break (head.to_owned(), value);
            }
        };
        let body = r#"{"v":1,"grant":"g-1"}"#;
        let reply = format!(
            "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
            body.len()
        );
        stream.write_all(reply.as_bytes()).await.unwrap();
        (head, json)
    });
    let client = Client::new().unwrap();
    let grant = client
        .register_push(
            &format!("http://127.0.0.1:{port}"),
            "apns",
            "sandbox",
            "ab12",
        )
        .await
        .unwrap();
    assert_eq!(grant, "g-1");
    let (head, json) = relay.await.unwrap();
    assert!(head.starts_with("POST /v1/register "));
    assert_eq!(
        json,
        serde_json::json!({ "v": 1, "platform": "apns", "env": "sandbox", "token": "ab12" })
    );
}

/// A free port nothing listens on: the desktop out of reach.
async fn closed_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .await
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

/// Reads one HTTP request: its head and its JSON body.
async fn read_request(stream: &mut tokio::net::TcpStream) -> (String, serde_json::Value) {
    let mut request = Vec::new();
    let mut chunk = vec![0_u8; 8192];
    loop {
        let read = stream.read(&mut chunk).await.unwrap();
        request.extend_from_slice(&chunk[..read]);
        let text = String::from_utf8_lossy(&request).into_owned();
        if let Some((head, json)) = text.split_once("\r\n\r\n")
            && let Ok(value) = serde_json::from_str::<serde_json::Value>(json)
        {
            return (head.to_owned(), value);
        }
    }
}

async fn reply(stream: &mut tokio::net::TcpStream, status: &str, body: &str) {
    let reply = format!(
        "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(reply.as_bytes()).await.unwrap();
}

/// A pairing whose desktop is out of reach, with a grant for a relay at `relay_port`.
fn paired_with_relay(local_port: u16, relay_port: u16) -> Paired {
    let mut paired = paired_at(local_port);
    paired.grant = Some(Grant {
        relay_origin: format!("http://127.0.0.1:{relay_port}"),
        cid: crypto::Key::from_bytes([3; 32]).to_text().to_string(),
        salt: crypto::encode(&[5; 16]),
        expires: now_ms() / 1000 + 3600,
    });
    paired
}

/// Away from home the call goes through the relay, with the grant's bearer, and the desktop's
/// sealed reply opens as if it had come straight.
#[tokio::test]
async fn a_desktop_out_of_reach_is_called_through_the_relay() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let relay_port = listener.local_addr().unwrap().port();
    let paired = paired_with_relay(closed_port().await, relay_port);
    let grant = paired.grant.clone().unwrap();
    let bearer = paired.relay_bearer(&grant).unwrap().to_text().to_string();
    let key = crypto::Key::from_bytes([7; 32]);
    let device = paired.device.clone();
    let relay = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let (head, body) = read_request(&mut stream).await;
        let head = head.to_ascii_lowercase();
        assert!(head.starts_with(&format!(
            "post /v1/call/{} ",
            grant.cid.to_ascii_lowercase()
        )));
        assert!(head.contains(&format!(
            "authorization: bearer {}",
            bearer.to_ascii_lowercase()
        )));
        let call =
            crypto::open(&key, &crate::aad_call(&device), body["c"].as_str().unwrap()).unwrap();
        let call: serde_json::Value = serde_json::from_slice(&call).unwrap();
        let answer =
            serde_json::json!({ "re": call["id"], "ok": true, "data": { "seen": call["op"] } });
        let sealed = crypto::seal(
            &key,
            &crate::aad_reply(&device),
            answer.to_string().as_bytes(),
        )
        .unwrap();
        reply(
            &mut stream,
            "200 OK",
            &serde_json::json!({ "c": sealed }).to_string(),
        )
        .await;
    });
    let client = Client::new().unwrap();
    assert_eq!(client.route(), Route::Local);
    let data = client
        .call(&paired, "questions", &serde_json::Value::Null, now_ms())
        .await
        .unwrap();
    assert_eq!(data, serde_json::json!({ "seen": "questions" }));
    assert_eq!(client.route(), Route::Relay);
    relay.await.unwrap();
}

/// The relay's own refusal means the desktop never saw the call: the phone is offline to it.
#[tokio::test]
async fn a_relay_that_refuses_leaves_the_phone_without_the_desktop() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let relay_port = listener.local_addr().unwrap().port();
    let paired = paired_with_relay(closed_port().await, relay_port);
    let relay = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let _ = read_request(&mut stream).await;
        reply(
            &mut stream,
            "503 Service Unavailable",
            r#"{"error":"unavailable"}"#,
        )
        .await;
    });
    let client = Client::new().unwrap();
    let refused = client
        .call(&paired, "questions", &serde_json::Value::Null, now_ms())
        .await
        .unwrap_err();
    assert_eq!(refused.category, "network");
    assert_eq!(client.route(), Route::Local);
    relay.await.unwrap();
}

/// A desktop in reach takes the call directly even when a grant is there.
#[tokio::test]
async fn a_desktop_in_reach_is_called_directly() {
    let (port, desktop) = refusing_desktop(
        r#"{"error":"outdated","protocol":{"version":9,"min":8}}"#,
        1,
    )
    .await;
    let paired = paired_with_relay(port, closed_port().await);
    let client = Client::new().unwrap();
    let refused = client
        .call(&paired, "questions", &serde_json::Value::Null, now_ms())
        .await
        .unwrap_err();
    assert_eq!(refused.category, "outdated");
    assert_eq!(client.route(), Route::Local);
    desktop.await.unwrap();
}
