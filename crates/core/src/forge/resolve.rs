//! Resolves a host typed without scheme (`192.168.1.20:3000`) to a base URL: https first, http
//! when https cannot be reached. Only the bare server address is requested; no token is involved.

use std::future::Future;
use std::time::Duration;

use url::Url;

use super::error::ForgeError;

/// Per-attempt limit; a dead host must not block the wizard for the full request timeout twice.
const PROBE_TIMEOUT: Duration = Duration::from_secs(5);

/// Scheme-less hosts get `https://` first, then `http://`; an explicit `http(s)://` stays as typed
/// (minus trailing slashes). `probe` tells whether a base URL answers at all (any HTTP status).
///
/// # Errors
/// `InvalidBaseUrl` for an empty or malformed address or a scheme other than http(s);
/// `Unreachable` when neither https nor http answers.
pub async fn resolve_base_url_with<P, F>(raw: &str, probe: P) -> Result<String, ForgeError>
where
    P: Fn(String) -> F,
    F: Future<Output = bool>,
{
    let typed = raw.trim();
    let trimmed = typed.trim_end_matches('/');
    if trimmed.is_empty() {
        return Err(ForgeError::InvalidBaseUrl);
    }
    if typed.contains("://") {
        valid_http_url(trimmed)?;
        return Ok(trimmed.to_owned());
    }
    for scheme in ["https", "http"] {
        let candidate = format!("{scheme}://{trimmed}");
        valid_http_url(&candidate)?;
        if probe(candidate.clone()).await {
            return Ok(candidate);
        }
    }
    Err(ForgeError::Unreachable)
}

/// Resolves with real requests (rustls client, 5 s per attempt).
///
/// # Errors
/// See [`resolve_base_url_with`]; `Tls` when the HTTP client cannot be built.
pub async fn resolve_base_url(raw: &str) -> Result<String, ForgeError> {
    let client = reqwest::Client::builder()
        .timeout(PROBE_TIMEOUT)
        .user_agent(format!("Gitoodo/{}", crate::version()))
        .build()
        .map_err(|_| ForgeError::Tls)?;
    resolve_base_url_with(raw, |url| {
        let client = client.clone();
        async move { client.get(url).send().await.is_ok() }
    })
    .await
}

fn valid_http_url(candidate: &str) -> Result<(), ForgeError> {
    let url = Url::parse(candidate).map_err(|_| ForgeError::InvalidBaseUrl)?;
    if matches!(url.scheme(), "http" | "https") && url.host_str().is_some() {
        Ok(())
    } else {
        Err(ForgeError::InvalidBaseUrl)
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::Mutex;

    use super::{ForgeError, resolve_base_url, resolve_base_url_with};

    /// Probe that answers for the listed URLs only and records what was asked.
    async fn run(raw: &str, reachable: &[&str]) -> (Result<String, ForgeError>, Vec<String>) {
        let asked = Mutex::new(Vec::new());
        let result = resolve_base_url_with(raw, |url| {
            let ok = reachable.contains(&url.as_str());
            asked.lock().unwrap().push(url);
            async move { ok }
        })
        .await;
        (result, asked.into_inner().unwrap())
    }

    #[tokio::test]
    async fn prefers_https_when_reachable() {
        let (res, asked) = run("nas:3000", &["https://nas:3000", "http://nas:3000"]).await;
        assert_eq!(res.unwrap(), "https://nas:3000");
        assert_eq!(asked, ["https://nas:3000"]);
    }

    #[tokio::test]
    async fn falls_back_to_http_when_only_http_answers() {
        let (res, asked) = run(" 192.168.1.20:3000/ ", &["http://192.168.1.20:3000"]).await;
        assert_eq!(res.unwrap(), "http://192.168.1.20:3000");
        assert_eq!(
            asked,
            ["https://192.168.1.20:3000", "http://192.168.1.20:3000"]
        );
    }

    #[tokio::test]
    async fn explicit_scheme_stays_and_is_not_probed() {
        let (res, asked) = run("http://nas:3000/", &[]).await;
        assert_eq!(res.unwrap(), "http://nas:3000");
        let (res, more) = run("https://git.example/sub/", &[]).await;
        assert_eq!(res.unwrap(), "https://git.example/sub");
        assert!(asked.is_empty() && more.is_empty());
    }

    #[tokio::test]
    async fn nothing_reachable_is_reported_without_url_details() {
        let (res, asked) = run("down.example", &[]).await;
        let err = res.unwrap_err();
        assert!(matches!(err, ForgeError::Unreachable));
        assert_eq!(err.to_string(), "the server is unreachable");
        assert_eq!(asked.len(), 2);
    }

    #[tokio::test]
    async fn rejects_empty_and_foreign_schemes() {
        for bad in ["", "  ", "ftp://x", "http://"] {
            let (res, _) = run(bad, &[]).await;
            assert!(matches!(res, Err(ForgeError::InvalidBaseUrl)), "{bad}");
        }
    }

    /// Plain-http server on a local port: https fails at the handshake, http answers.
    #[tokio::test]
    async fn real_probe_finds_a_plain_http_server() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let mut buf = [0_u8; 1024];
                let _ = stream.read(&mut buf);
                let _ = stream.write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                );
            }
        });
        let resolved = resolve_base_url(&format!("127.0.0.1:{port}"))
            .await
            .unwrap();
        assert_eq!(resolved, format!("http://127.0.0.1:{port}"));
    }

    #[tokio::test]
    async fn real_probe_reports_a_closed_port() {
        let port = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let res = resolve_base_url(&format!("127.0.0.1:{port}")).await;
        assert!(matches!(res, Err(ForgeError::Unreachable)));
    }
}
