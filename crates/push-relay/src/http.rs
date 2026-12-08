//! The relay's HTTP side: plain HTTP/1.1, one request per connection, small caps on header,
//! body, connections and time. TLS ends at the reverse proxy in front of it (`docs/mobile.md`).

use crate::Relay;
use std::io;
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Semaphore, watch};

const MAX_HEADER: usize = 8 * 1024;
pub const MAX_BODY: usize = 16 * 1024;
const MAX_CONNECTIONS: usize = 512;
const CONNECTION_TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub method: String,
    pub path: String,
    /// The last `X-Forwarded-For` entry: the address the proxy in front saw.
    pub forwarded: Option<IpAddr>,
    pub body: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Response {
    pub status: u16,
    pub body: serde_json::Value,
}

impl Response {
    #[must_use]
    pub fn json(status: u16, body: serde_json::Value) -> Self {
        Self { status, body }
    }

    /// An error answer: `{"error": category}`.
    #[must_use]
    pub fn error(status: u16, category: &str) -> Self {
        Self::json(status, serde_json::json!({ "error": category }))
    }

    fn bytes(&self) -> Vec<u8> {
        let reason = match self.status {
            200 => "OK",
            202 => "Accepted",
            400 => "Bad Request",
            403 => "Forbidden",
            404 => "Not Found",
            405 => "Method Not Allowed",
            410 => "Gone",
            413 => "Payload Too Large",
            429 => "Too Many Requests",
            502 => "Bad Gateway",
            503 => "Service Unavailable",
            _ => "",
        };
        let body = self.body.to_string();
        let mut out = format!(
            "HTTP/1.1 {} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\
             Cache-Control: no-store\r\nConnection: close\r\n\r\n",
            self.status,
            body.len()
        )
        .into_bytes();
        out.extend_from_slice(body.as_bytes());
        out
    }
}

fn header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n")
}

/// Method, path, body length and forwarded address of a request head; an error is the status.
fn parse_head(head: &str) -> Result<(String, String, usize, Option<IpAddr>), u16> {
    let mut lines = head.split("\r\n");
    let mut first = lines.next().unwrap_or_default().split(' ');
    let (Some(method), Some(path), Some(_version)) = (first.next(), first.next(), first.next())
    else {
        return Err(400);
    };
    let mut length = 0;
    let mut forwarded = None;
    for line in lines {
        let Some((name, value)) = line.split_once(':') else {
            return Err(400);
        };
        let value = value.trim();
        if name.eq_ignore_ascii_case("content-length") {
            length = value.parse().map_err(|_| 400u16)?;
        } else if name.eq_ignore_ascii_case("transfer-encoding") {
            return Err(400);
        } else if name.eq_ignore_ascii_case("x-forwarded-for") {
            forwarded = value
                .rsplit(',')
                .next()
                .and_then(|ip| ip.trim().parse().ok());
        }
    }
    if length > MAX_BODY {
        return Err(413);
    }
    Ok((method.to_owned(), path.to_owned(), length, forwarded))
}

/// Reads one request; an error is the status to answer with.
///
/// # Errors
/// Malformed or too large.
pub async fn read_request<S: tokio::io::AsyncRead + Unpin>(stream: &mut S) -> Result<Request, u16> {
    let mut buf = Vec::with_capacity(1024);
    let mut chunk = [0u8; 4096];
    let end = loop {
        if let Some(end) = header_end(&buf) {
            break end;
        }
        if buf.len() > MAX_HEADER {
            return Err(413);
        }
        let n = stream.read(&mut chunk).await.map_err(|_| 400u16)?;
        if n == 0 {
            return Err(400);
        }
        buf.extend_from_slice(&chunk[..n]);
    };
    let head = std::str::from_utf8(&buf[..end]).map_err(|_| 400u16)?;
    let (method, path, length, forwarded) = parse_head(head)?;
    let mut body = buf.split_off(end + 4);
    while body.len() < length {
        let n = stream.read(&mut chunk).await.map_err(|_| 400u16)?;
        if n == 0 {
            return Err(400);
        }
        body.extend_from_slice(&chunk[..n]);
    }
    body.truncate(length);
    Ok(Request {
        method,
        path,
        forwarded,
        body,
    })
}

async fn connection(mut stream: TcpStream, peer: SocketAddr, relay: &Relay) {
    let response = match read_request(&mut stream).await {
        Ok(request) => {
            let ip = if relay.trust_proxy() {
                request.forwarded.unwrap_or_else(|| peer.ip())
            } else {
                peer.ip()
            };
            relay.handle(&request, ip).await
        }
        Err(status) => Response::error(status, "malformed"),
    };
    let _ = stream.write_all(&response.bytes()).await;
    let _ = stream.shutdown().await;
}

/// Binds `addr`.
///
/// # Errors
/// The address cannot be bound.
pub async fn listen(addr: SocketAddr) -> io::Result<TcpListener> {
    TcpListener::bind(addr).await
}

/// Serves until `stop` turns `true` (or its sender is dropped).
pub async fn serve(listener: TcpListener, relay: Arc<Relay>, mut stop: watch::Receiver<bool>) {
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
                let Ok(permit) = Arc::clone(&limit).try_acquire_owned() else {
                    continue;
                };
                let relay = Arc::clone(&relay);
                tokio::spawn(async move {
                    let _permit = permit;
                    let _ = tokio::time::timeout(
                        CONNECTION_TIMEOUT,
                        connection(stream, peer, &relay),
                    )
                    .await;
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn reads_head_body_and_forwarded_address() {
        let raw = b"POST /v1/push HTTP/1.1\r\nHost: x\r\nContent-Length: 2\r\n\
            X-Forwarded-For: 10.0.0.1, 203.0.113.9\r\n\r\n{}";
        let request = read_request(&mut &raw[..]).await.unwrap();
        assert_eq!(request.method, "POST");
        assert_eq!(request.path, "/v1/push");
        assert_eq!(request.body, b"{}");
        assert_eq!(request.forwarded, Some("203.0.113.9".parse().unwrap()));
    }

    #[tokio::test]
    async fn refuses_chunked_oversized_and_broken_requests() {
        let chunked = b"POST / HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n";
        assert_eq!(read_request(&mut &chunked[..]).await, Err(400));
        let big = format!(
            "POST / HTTP/1.1\r\nContent-Length: {}\r\n\r\n",
            MAX_BODY + 1
        );
        assert_eq!(read_request(&mut big.as_bytes()).await, Err(413));
        assert_eq!(read_request(&mut &b"GET\r\n\r\n"[..]).await, Err(400));
        let short = b"POST / HTTP/1.1\r\nContent-Length: 5\r\n\r\nab";
        assert_eq!(read_request(&mut &short[..]).await, Err(400));
    }
}
