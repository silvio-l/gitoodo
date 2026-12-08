//! The desktop's end of the iOS cross-test (#2211, `src-mobile/ios/Tests/GitoodoCryptoTests`):
//! a small HTTP peer on this computer that pairs, opens calls and seals replies and pushes with
//! Rust's backend (`ring`), as `gitoodo_core::mobile` does. The phone's end runs CryptoKit in the
//! iOS simulator. Started by `scripts/ios-crypto-test.sh`; never part of a product.
//!
//! `cargo run -p gitoodo-mobile-protocol --example crypto_peer [port]` prints
//! `listening http://127.0.0.1:<port>` and answers, all bodies JSON:
//!
//! - `GET /offer`: a fresh pairing's `{"k","t"}` (the QR code's key and token).
//! - `POST /pair` `{"p","h","c"}`: checks the proof (`403 pairing`), agrees on the device key,
//!   opens the hello (`401 unpaired`) and answers `{"c"}`, the sealed welcome
//!   `{"device","host","hello"}` with the hello it opened.
//! - `POST /call` `{"d","c"}`: opens the call (`401 unpaired`) and answers the sealed reply
//!   `{"re","ok":true,"data":{"op","args"}}`. `/call/tampered` flips the reply's last byte,
//!   `/call/wrong-aad` seals it with the call's associated data instead of the reply's.
//! - `POST /push` `{"d","n"}`: the sealed push `{"v":1,"n"}` for the device.

use gitoodo_mobile_protocol::crypto::{self, HostSecret, Key};
use gitoodo_mobile_protocol::{AAD_PAIR, AAD_PAIRED, aad_call, aad_push, aad_reply};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::{TcpListener, TcpStream};

#[derive(Default)]
struct Peer {
    offer: Option<HostSecret>,
    devices: HashMap<String, Key>,
}

type Answer = (u16, Value);

fn refuse(status: u16, category: &str) -> Answer {
    (status, json!({ "error": category }))
}

fn text<'a>(body: &'a Value, key: &str) -> Option<&'a str> {
    body.get(key).and_then(Value::as_str)
}

impl Peer {
    fn offer(&mut self) -> Answer {
        let Ok(secret) = HostSecret::generate() else {
            return refuse(500, "random");
        };
        let answer = json!({
            "k": crypto::encode(secret.public()),
            "t": crypto::encode(secret.token()),
        });
        self.offer = Some(secret);
        (200, answer)
    }

    fn pair(&mut self, body: &Value) -> Answer {
        let (Some(p), Some(h), Some(c)) = (text(body, "p"), text(body, "h"), text(body, "c"))
        else {
            return refuse(400, "malformed");
        };
        let (Ok(public), Ok(proof)) = (crypto::decode(p), crypto::decode(h)) else {
            return refuse(400, "malformed");
        };
        let Some(secret) = self.offer.take() else {
            return refuse(410, "pairing");
        };
        if !secret.verify_proof(&public, &proof) {
            // A request without the token leaves the pairing open.
            self.offer = Some(secret);
            return refuse(403, "pairing");
        }
        let Ok(key) = secret.agree(&public) else {
            return refuse(400, "malformed");
        };
        let Ok(hello) = crypto::open(&key, AAD_PAIR, c) else {
            return refuse(401, "unpaired");
        };
        let Ok(hello) = serde_json::from_slice::<Value>(&hello) else {
            return refuse(400, "malformed");
        };
        let device = format!("d{}", self.devices.len() + 1);
        let welcome = json!({ "device": device, "host": "crypto-peer", "hello": hello });
        let Ok(sealed) = crypto::seal(&key, AAD_PAIRED, welcome.to_string().as_bytes()) else {
            return refuse(500, "random");
        };
        self.devices.insert(device, key);
        (200, json!({ "c": sealed }))
    }

    fn call(&self, body: &Value, variant: &str) -> Answer {
        let (Some(device), Some(c)) = (text(body, "d"), text(body, "c")) else {
            return refuse(400, "malformed");
        };
        let Some(key) = self.devices.get(device) else {
            return refuse(401, "unpaired");
        };
        let Ok(plain) = crypto::open(key, &aad_call(device), c) else {
            return refuse(401, "unpaired");
        };
        let Ok(call) = serde_json::from_slice::<Value>(&plain) else {
            return refuse(400, "malformed");
        };
        let reply = json!({
            "re": call.get("id").cloned().unwrap_or(Value::Null),
            "ok": true,
            "data": { "op": call.get("op"), "args": call.get("args") },
        });
        let aad = if variant == "wrong-aad" {
            aad_call(device)
        } else {
            aad_reply(device)
        };
        let Ok(mut sealed) = crypto::seal(key, &aad, reply.to_string().as_bytes()) else {
            return refuse(500, "random");
        };
        if variant == "tampered" {
            let Ok(mut bytes) = crypto::decode(&sealed) else {
                return refuse(500, "malformed");
            };
            if let Some(last) = bytes.last_mut() {
                *last ^= 1;
            }
            sealed = crypto::encode(&bytes);
        }
        (200, json!({ "c": sealed }))
    }

    fn push(&self, body: &Value) -> Answer {
        let Some(device) = text(body, "d") else {
            return refuse(400, "malformed");
        };
        let Some(key) = self.devices.get(device) else {
            return refuse(401, "unpaired");
        };
        let content = json!({ "v": 1, "n": body.get("n") });
        match crypto::seal(key, &aad_push(device), content.to_string().as_bytes()) {
            Ok(sealed) => (200, json!({ "c": sealed })),
            Err(_) => refuse(500, "random"),
        }
    }
}

/// One request: its method, path and JSON body (`Null` when there is none).
fn read(stream: &TcpStream) -> Option<(String, String, Value)> {
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line).ok()?;
    let mut parts = line.split_whitespace();
    let method = parts.next()?.to_owned();
    let path = parts.next()?.to_owned();
    let mut length = 0;
    loop {
        let mut header = String::new();
        reader.read_line(&mut header).ok()?;
        let header = header.trim_end();
        if header.is_empty() {
            break;
        }
        if let Some((name, value)) = header.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            length = value.trim().parse().ok()?;
        }
    }
    if length > 1024 * 1024 {
        return None;
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).ok()?;
    let body = if body.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&body).ok()?
    };
    Some((method, path, body))
}

fn answer(mut stream: &TcpStream, (status, body): &Answer) {
    let body = body.to_string();
    let _ = write!(
        stream,
        "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.flush();
}

fn main() -> std::io::Result<()> {
    let port: u16 = std::env::args()
        .nth(1)
        .and_then(|p| p.parse().ok())
        .unwrap_or(0);
    let listener = TcpListener::bind(("127.0.0.1", port))?;
    // The script waits for this line, so it goes out at once.
    let mut out = std::io::stdout().lock();
    writeln!(out, "listening http://{}", listener.local_addr()?)?;
    out.flush()?;
    drop(out);
    let mut peer = Peer::default();
    for stream in listener.incoming() {
        let Ok(stream) = stream else { continue };
        let Some((method, path, body)) = read(&stream) else {
            answer(&stream, &refuse(400, "malformed"));
            continue;
        };
        let reply = match (method.as_str(), path.as_str()) {
            ("GET", "/offer") => peer.offer(),
            ("POST", "/pair") => peer.pair(&body),
            ("POST", "/call") => peer.call(&body, ""),
            ("POST", "/call/tampered") => peer.call(&body, "tampered"),
            ("POST", "/call/wrong-aad") => peer.call(&body, "wrong-aad"),
            ("POST", "/push") => peer.push(&body),
            _ => refuse(404, "not_found"),
        };
        answer(&stream, &reply);
    }
    Ok(())
}
