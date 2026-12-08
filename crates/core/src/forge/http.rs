//! Shared HTTP plumbing for all forge adapters: client, auth, error mapping, pagination.

use std::future::Future;
use std::time::{Duration, SystemTime};

use reqwest::header::{HeaderMap, HeaderValue, RETRY_AFTER};
use reqwest::{Method, StatusCode};
use serde::de::DeserializeOwned;
use url::Url;

use super::error::ForgeError;
use super::host_gate::{self, HostGate};
use super::read_cache;
use super::stats::Outcome;

pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);
/// Page size requested from the forge (Gitea caps at 50 by default).
pub const PAGE_LIMIT: usize = 50;
/// Safety stop against a forge that never ends a listing.
const MAX_PAGES: u32 = 1000;

/// A credential that cannot be printed by accident.
#[derive(Clone)]
pub struct Secret(String);

impl Secret {
    #[must_use]
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    #[must_use]
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl Drop for Secret {
    /// The credential is overwritten when it is no longer needed (passwords, temporary tokens).
    fn drop(&mut self) {
        zeroize::Zeroize::zeroize(&mut self.0);
    }
}

impl Secret {
    /// `text` with the credential removed, so forge messages can be shown without a leak. Both
    /// the full header value (`token abc`) and its bare token part are blanked.
    #[must_use]
    pub fn scrub(&self, text: &str) -> String {
        let full = self.0.as_str();
        let bare = full.rsplit(' ').next().unwrap_or(full);
        let mut out = text.to_owned();
        for needle in [full, bare] {
            if !needle.is_empty() {
                out = out.replace(needle, "<redacted>");
            }
        }
        out
    }
}

/// Start of the `Decode` text for a reply whose body broke off mid-transfer (reset, timeout,
/// bad compression); such a read is repeated like an unreachable server.
const BODY_UNREADABLE: &str = "response body could not be read";

/// How often and how long a failed request is repeated before the error is reported.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetryPolicy {
    /// Repetitions after the first attempt.
    pub max_retries: u32,
    /// Wait before the first repetition; doubles each time.
    pub base_delay: Duration,
    /// Upper bound of one wait. A forge asking for a longer `Retry-After` is not waited for: the
    /// `RateLimited` error goes to the caller instead.
    pub max_delay: Duration,
}

impl RetryPolicy {
    /// Single attempt (reads in tests, one-shot probes).
    #[must_use]
    pub const fn none() -> Self {
        Self {
            max_retries: 0,
            base_delay: Duration::ZERO,
            max_delay: Duration::ZERO,
        }
    }

    /// Production default: three repetitions after 0.5 s, 1 s and 2 s, waits capped at 60 s.
    #[must_use]
    pub const fn standard() -> Self {
        Self {
            max_retries: 3,
            base_delay: Duration::from_millis(500),
            max_delay: Duration::from_secs(60),
        }
    }

    /// Wait before repetition number `attempt` (0-based), or `None` when the error is not worth
    /// repeating. For non-idempotent methods only requests that cannot have taken effect are
    /// repeated: a rate limit (429) and 503 are answered before the forge acts; a timeout or 500
    /// may have created the comment already.
    fn delay_for(&self, method: &Method, err: &ForgeError, attempt: u32) -> Option<Duration> {
        if attempt >= self.max_retries {
            return None;
        }
        let idempotent = matches!(
            *method,
            Method::GET | Method::HEAD | Method::PUT | Method::DELETE
        );
        let backoff = self
            .base_delay
            .saturating_mul(2u32.saturating_pow(attempt))
            .min(self.max_delay);
        match err {
            ForgeError::RateLimited { retry_after } => {
                let wait = retry_after.unwrap_or(backoff);
                (wait <= self.max_delay).then_some(wait)
            }
            ForgeError::Server { status: 503, .. } => Some(backoff),
            ForgeError::Decode(message) if idempotent && message.starts_with(BODY_UNREADABLE) => {
                Some(backoff)
            }
            ForgeError::Unreachable
            | ForgeError::Server {
                status: 500 | 502 | 504,
                ..
            } if idempotent => Some(backoff),
            _ => None,
        }
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret(<redacted>)")
    }
}

/// Build the shared client: rustls, 15 s timeout, `Gitoodo/<version>` user agent.
///
/// # Errors
/// Fails when the TLS backend cannot be initialised.
pub fn build_client() -> Result<reqwest::Client, ForgeError> {
    reqwest::Client::builder()
        .timeout(REQUEST_TIMEOUT)
        .user_agent(format!("Gitoodo/{}", crate::version()))
        .build()
        .map_err(map_transport_error)
}

/// Most redirects a forge request follows (reqwest's own default).
const MAX_REDIRECTS: usize = 10;

/// The redirect policy of authenticated forge requests: a redirect is followed only within the
/// origin (scheme, host and port) of the request, so the token header (`Authorization`, GitLab's
/// `PRIVATE-TOKEN`) never reaches another server. reqwest only strips `Authorization` and cookies
/// on a cross-host hop and would forward a custom header such as `PRIVATE-TOKEN`.
fn same_origin_redirects() -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(|attempt| {
        let Some(first) = attempt.previous().first() else {
            return attempt.follow();
        };
        if first.origin() != attempt.url().origin() {
            attempt.error(CrossOriginRedirect)
        } else if attempt.previous().len() > MAX_REDIRECTS {
            attempt.stop()
        } else {
            attempt.follow()
        }
    })
}

/// Marker error of a refused cross-origin redirect; carries no URL on purpose.
#[derive(Debug)]
struct CrossOriginRedirect;

impl std::fmt::Display for CrossOriginRedirect {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("redirect to another origin refused")
    }
}

impl std::error::Error for CrossOriginRedirect {}

/// The client of authenticated forge requests: [`build_client`] plus same-origin redirects.
fn build_forge_client() -> Result<reqwest::Client, ForgeError> {
    reqwest::Client::builder()
        .timeout(REQUEST_TIMEOUT)
        .user_agent(format!("Gitoodo/{}", crate::version()))
        .redirect(same_origin_redirects())
        .build()
        .map_err(map_transport_error)
}

/// A fully read response whose status was already checked.
#[derive(Debug)]
pub struct Reply {
    pub headers: HeaderMap,
    body: Vec<u8>,
}

impl Reply {
    /// # Errors
    /// `Decode` when the body is not the expected JSON.
    pub fn json<T: DeserializeOwned>(&self) -> Result<T, ForgeError> {
        serde_json::from_slice(&self.body).map_err(|e| ForgeError::Decode(e.to_string()))
    }

    /// The body as text (lossy), e.g. to read a refusal.
    #[must_use]
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }

    /// `rel="next"` present in the `Link` header; `None` when the header is absent.
    #[must_use]
    pub fn link_has_next(&self) -> Option<bool> {
        let link = self.headers.get("link")?.to_str().ok()?;
        Some(link_header_has_next(link))
    }

    /// Integer header such as `X-Total-Count`.
    #[must_use]
    pub fn header_u64(&self, name: &str) -> Option<u64> {
        self.headers.get(name)?.to_str().ok()?.trim().parse().ok()
    }
}

/// One page of a listing plus the server's hint whether another page follows.
pub struct Page<T> {
    pub items: Vec<T>,
    pub has_next: Option<bool>,
}

/// Authenticated client bound to one forge origin.
#[derive(Debug, Clone)]
pub struct HttpClient {
    client: reqwest::Client,
    base: Url,
    auth: Secret,
    /// Fingerprint of the credential (part of a SHA-256), so cached replies of two accounts
    /// never mix; the credential itself is not kept by the cache.
    auth_id: String,
    auth_header: &'static str,
    extra_headers: Vec<(&'static str, &'static str)>,
    retry: RetryPolicy,
    /// The host's shared limit and backoff (#1696), the same for every client of this host.
    gate: std::sync::Arc<HostGate>,
}

// Also invalidate on completion/cancellation: reads started during a write may be stale.
struct InvalidateOnDrop(Url);

impl Drop for InvalidateOnDrop {
    fn drop(&mut self) {
        read_cache::invalidate(&self.0);
    }
}

impl HttpClient {
    /// `auth_value` is the complete header value, e.g. `token abc`.
    ///
    /// # Errors
    /// `InvalidBaseUrl` for a non-http(s) address, `Unauthorized` for a token that cannot be sent.
    pub fn new(
        base_url: &str,
        auth_header: &'static str,
        auth_value: Secret,
    ) -> Result<Self, ForgeError> {
        let mut base = Url::parse(base_url.trim()).map_err(|_| ForgeError::InvalidBaseUrl)?;
        if !matches!(base.scheme(), "http" | "https") || base.cannot_be_a_base() {
            return Err(ForgeError::InvalidBaseUrl);
        }
        base.set_query(None);
        base.set_fragment(None);
        HeaderValue::from_str(auth_value.expose()).map_err(|_| ForgeError::Unauthorized)?;
        let auth_id = crate::orchestration::dispatch::satellite::sha256_hex(
            format!("{base}\n{auth_header}\n{}", auth_value.expose()).as_bytes(),
        )[..16]
            .to_owned();
        let gate = host_gate::for_url(&base);
        Ok(Self {
            client: build_forge_client()?,
            gate,
            base,
            auth: auth_value,
            auth_id,
            auth_header,
            extra_headers: Vec::new(),
            retry: RetryPolicy::none(),
        })
    }

    /// Fingerprint of the credential, for keys of what is kept per account.
    pub(super) fn auth_id(&self) -> &str {
        &self.auth_id
    }

    /// Static headers sent with every request (e.g. `Accept`, API version).
    #[must_use]
    pub fn with_extra_headers(mut self, headers: &[(&'static str, &'static str)]) -> Self {
        self.extra_headers.extend_from_slice(headers);
        self
    }

    /// Repeat failed requests according to `retry` (default: single attempt).
    #[must_use]
    pub const fn with_retry(mut self, retry: RetryPolicy) -> Self {
        self.retry = retry;
        self
    }

    /// Base URL with path segments (and query) appended; sub-path installs keep their prefix.
    #[must_use]
    pub fn endpoint(&self, segments: &[&str], query: &[(&str, String)]) -> Url {
        let mut url = self.base.clone();
        if let Ok(mut path) = url.path_segments_mut() {
            path.pop_if_empty().extend(segments);
        }
        if !query.is_empty() {
            let mut pairs = url.query_pairs_mut();
            for (key, value) in query {
                pairs.append_pair(key, value);
            }
        }
        url
    }

    /// Send a request and map transport failures and non-2xx statuses onto [`ForgeError`].
    /// Transient failures are repeated with backoff as the [`RetryPolicy`] allows; every failed
    /// attempt other than a 404 is logged as `forge.request_failed` (throttled per endpoint).
    /// Inside a [`read_cache::scoped`] poll a repeated GET is answered from memory.
    ///
    /// # Errors
    /// Any [`ForgeError`] except `Decode` and `InvalidBaseUrl`.
    pub async fn send(
        &self,
        method: Method,
        url: Url,
        body: Option<&serde_json::Value>,
    ) -> Result<Reply, ForgeError> {
        let cache_key = (method == Method::GET
            && (read_cache::active() || read_cache::optional_probe(&url)))
        .then(|| read_cache::key(&self.auth_id, &url));
        if let Some(hit) = cache_key.as_deref().and_then(read_cache::lookup) {
            super::stats::record_cached();
            return Ok(Reply {
                headers: hit.headers,
                body: hit.body,
            });
        }
        if let Some(err) = cache_key.as_deref().and_then(read_cache::forbidden) {
            super::stats::record_cached();
            return Err(err);
        }
        let access_epoch = (method == Method::GET && read_cache::optional_probe(&url))
            .then(|| read_cache::access_epoch(&url));
        let mut attempt = 0;
        loop {
            let err = match self
                .send_once(method.clone(), url.clone(), body, cache_key.as_deref())
                .await
            {
                Ok(reply) => {
                    if attempt > 0 {
                        log_recovered(&method, &url, attempt);
                    }
                    if let Some(key) = &cache_key
                        && read_cache::active()
                    {
                        read_cache::store(
                            key,
                            &url,
                            &read_cache::Stored {
                                headers: reply.headers.clone(),
                                body: reply.body.clone(),
                            },
                        );
                    }
                    return Ok(reply);
                }
                Err(err) => err,
            };
            let wait = self.retry.delay_for(&method, &err, attempt);
            if let (Some(key), ForgeError::Forbidden { missing_scope }, Some(epoch)) =
                (&cache_key, &err, &access_epoch)
            {
                read_cache::store_forbidden_if_current(key, &url, missing_scope, epoch);
                tracing::debug!(endpoint = %endpoint_pattern(url.path()), "optional forge probe forbidden");
            } else {
                log_failure(&method, &url, &err, attempt, wait);
            }
            let Some(wait) = wait else {
                return Err(err);
            };
            super::stats::record_wait(u64::try_from(wait.as_millis()).unwrap_or(u64::MAX));
            tokio::time::sleep(wait).await;
            attempt += 1;
        }
    }

    fn note_response(&self, response: &reqwest::Response) {
        let status = response.status();
        if status.is_server_error()
            || status == StatusCode::TOO_MANY_REQUESTS
            || (status == StatusCode::FORBIDDEN && is_rate_limited(response.headers(), ""))
        {
            let error = ForgeError::RateLimited {
                retry_after: retry_after_from(response.headers(), SystemTime::now()),
            };
            self.gate.note(Err(&error), &self.retry);
        } else if status.is_success() || status == StatusCode::NOT_MODIFIED {
            self.gate.note(Ok(()), &self.retry);
        }
    }

    async fn send_once(
        &self,
        method: Method,
        url: Url,
        body: Option<&serde_json::Value>,
        cache_key: Option<&str>,
    ) -> Result<Reply, ForgeError> {
        let started = std::time::Instant::now();
        let kept = cache_key.and_then(read_cache::tagged);
        let result = self.exchange(method, url, body, kept).await;
        let outcome = match &result {
            Ok((_, true)) => Outcome::NotModified,
            Ok((_, false)) => Outcome::Ok,
            Err(ForgeError::NotFound) => Outcome::NotFound,
            Err(ForgeError::RateLimited { .. }) => Outcome::RateLimited,
            Err(_) => Outcome::Failed,
        };
        super::stats::record(
            u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
            outcome,
        );
        result.map(|(reply, _)| reply)
    }

    /// One round trip. With `kept` (an `ETag` and the reply it belongs to) the request is
    /// conditional; a `304` returns the kept reply and `true`.
    async fn exchange(
        &self,
        method: Method,
        url: Url,
        body: Option<&serde_json::Value>,
        kept: Option<(String, read_cache::Stored)>,
    ) -> Result<(Reply, bool), ForgeError> {
        let condition = kept
            .as_ref()
            .and_then(|(etag, _)| HeaderValue::from_str(etag).ok())
            .map(|v| (reqwest::header::IF_NONE_MATCH, v));
        let (status, reply) = self
            .send_with(method, url, body, &[], condition.as_slice())
            .await?;
        if status == StatusCode::NOT_MODIFIED
            && let Some((_, stored)) = kept
        {
            return Ok((
                Reply {
                    headers: stored.headers,
                    body: stored.body,
                },
                true,
            ));
        }
        if let Some(err) = classify_status(status, &reply.headers, &reply.text()) {
            return Err(match err {
                ForgeError::Rejected { status, message } => ForgeError::Rejected {
                    status,
                    message: self.auth.scrub(&message),
                },
                ForgeError::Server { status, message } => ForgeError::Server {
                    status,
                    message: self.auth.scrub(&message),
                },
                other => other,
            });
        }
        Ok((reply, false))
    }

    /// One request with further credential headers (e.g. a one-time code), not repeated, whose
    /// status is returned instead of mapped, so the caller can read a refusal's own words (a 401
    /// asking for a one-time code). Only transport failures are errors. The extra values are
    /// marked sensitive like the auth header.
    ///
    /// # Errors
    /// `Unreachable`, `Tls`, `Redirected` or `Unauthorized` (a value that cannot be sent).
    pub async fn send_unchecked(
        &self,
        method: Method,
        url: Url,
        body: Option<&serde_json::Value>,
        secret_headers: &[(&'static str, &Secret)],
    ) -> Result<(StatusCode, Reply), ForgeError> {
        self.send_with(method, url, body, secret_headers, &[]).await
    }

    async fn send_with(
        &self,
        method: Method,
        url: Url,
        body: Option<&serde_json::Value>,
        secret_headers: &[(&'static str, &Secret)],
        plain_headers: &[(reqwest::header::HeaderName, HeaderValue)],
    ) -> Result<(StatusCode, Reply), ForgeError> {
        tracing::debug!(%method, endpoint = %endpoint_pattern(url.path()), "forge request");
        let _permit = self.gate.acquire(&self.auth_id).await;
        // A write (even a failed one may have taken effect) makes earlier reads of the repo stale.
        let _write = (method != Method::GET && method != Method::HEAD).then(|| {
            read_cache::invalidate(&url);
            InvalidateOnDrop(url.clone())
        });
        let sensitive = |secret: &Secret| {
            HeaderValue::from_str(secret.expose())
                .map(|mut value| {
                    value.set_sensitive(true);
                    value
                })
                .map_err(|_| ForgeError::Unauthorized)
        };
        let mut request = self
            .client
            .request(method, url)
            .header(self.auth_header, sensitive(&self.auth)?);
        for (name, extra) in &self.extra_headers {
            request = request.header(*name, *extra);
        }
        for (name, secret) in secret_headers {
            request = request.header(*name, sensitive(secret)?);
        }
        for (name, value) in plain_headers {
            request = request.header(name.clone(), value.clone());
        }
        if let Some(body) = body {
            request = request.json(body);
        }
        let response = request.send().await.map_err(map_transport_error)?;
        self.note_response(&response);
        let status = response.status();
        let headers = response.headers().clone();
        let bytes = response.bytes().await.map_err(body_read_error)?;
        if status == StatusCode::FORBIDDEN
            && !is_rate_limited(&headers, "")
            && is_rate_limited(&headers, &String::from_utf8_lossy(&bytes))
        {
            self.gate.note(
                Err(&ForgeError::RateLimited { retry_after: None }),
                &self.retry,
            );
        }
        Ok((
            status,
            Reply {
                headers,
                body: bytes.to_vec(),
            },
        ))
    }

    /// Uploads one file as `multipart/form-data` (field `field`) with POST (#1459). One attempt:
    /// a repeated upload would attach the file twice. Waits [`UPLOAD_TIMEOUT`], longer than a
    /// normal request, so a large screenshot on a slow line still arrives.
    ///
    /// # Errors
    /// Any [`ForgeError`] of [`HttpClient::send`]; a file the forge finds too large is
    /// `Server { status: 413 }`.
    pub async fn send_multipart(
        &self,
        url: Url,
        field: &str,
        file: &MultipartFile<'_>,
    ) -> Result<Reply, ForgeError> {
        tracing::debug!(endpoint = %endpoint_pattern(url.path()), "forge upload");
        read_cache::invalidate(&url);
        let boundary = multipart_boundary(file.bytes);
        let body = multipart_body(&boundary, field, file);
        let mut value =
            HeaderValue::from_str(self.auth.expose()).map_err(|_| ForgeError::Unauthorized)?;
        value.set_sensitive(true);
        let mut request = self
            .client
            .post(url)
            .timeout(UPLOAD_TIMEOUT)
            .header(self.auth_header, value)
            .header(
                reqwest::header::CONTENT_TYPE,
                format!("multipart/form-data; boundary={boundary}"),
            )
            .body(body);
        for (name, extra) in &self.extra_headers {
            request = request.header(*name, *extra);
        }
        let _permit = self.gate.acquire(&self.auth_id).await;
        let started = std::time::Instant::now();
        let result = async {
            let response = request.send().await.map_err(map_transport_error)?;
            self.note_response(&response);
            let status = response.status();
            let headers = response.headers().clone();
            let bytes = response.bytes().await.map_err(body_read_error)?;
            let reply = Reply {
                headers,
                body: bytes.to_vec(),
            };
            match classify_status(status, &reply.headers, &reply.text()) {
                Some(ForgeError::Rejected { status, message }) => Err(ForgeError::Rejected {
                    status,
                    message: self.auth.scrub(&message),
                }),
                Some(ForgeError::Server { status, message }) => Err(ForgeError::Server {
                    status,
                    message: self.auth.scrub(&message),
                }),
                Some(other) => Err(other),
                None => Ok(reply),
            }
        }
        .await;
        super::stats::record(
            u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
            if result.is_ok() {
                Outcome::Ok
            } else {
                Outcome::Failed
            },
        );
        result
    }

    /// The address of `path` (`/attachments/…`) on this forge; a sub-path install's prefix is
    /// added when `path` lacks it. `None` for anything but an absolute path.
    #[must_use]
    pub fn at_path(&self, path: &str) -> Option<Url> {
        if !path.starts_with('/') || path.starts_with("//") {
            return None;
        }
        let prefix = self.base.path().trim_end_matches('/');
        let full = if prefix.is_empty() || path == prefix || path.starts_with(&format!("{prefix}/"))
        {
            path.to_owned()
        } else {
            format!("{prefix}{path}")
        };
        let mut url = self.base.clone();
        url.set_path(&full);
        Some(url)
    }

    /// Whether `url` lies on this client's forge (scheme, host and port), the only place the
    /// token may go.
    #[must_use]
    pub fn same_origin(&self, url: &Url) -> bool {
        url.origin() == self.base.origin()
    }

    /// Reads the file at `url` on this forge, at most `max` bytes (#1459). Refuses an address on
    /// another origin before anything is sent, so the token stays on the forge.
    ///
    /// # Errors
    /// `InvalidBaseUrl` for another origin, `Rejected { status: 413 }` for a larger file, else
    /// the errors of [`HttpClient::send`].
    pub async fn download(&self, url: Url, max: usize) -> Result<Vec<u8>, ForgeError> {
        if !self.same_origin(&url) {
            return Err(ForgeError::InvalidBaseUrl);
        }
        tracing::debug!(endpoint = %endpoint_pattern(url.path()), "forge download");
        let _permit = self.gate.acquire(&self.auth_id).await;
        let mut value =
            HeaderValue::from_str(self.auth.expose()).map_err(|_| ForgeError::Unauthorized)?;
        value.set_sensitive(true);
        let mut request = self
            .client
            .get(url)
            .timeout(UPLOAD_TIMEOUT)
            .header(self.auth_header, value);
        for (name, extra) in &self.extra_headers {
            request = request.header(*name, *extra);
        }
        let mut response = request.send().await.map_err(map_transport_error)?;
        self.note_response(&response);
        let status = response.status();
        if !status.is_success() {
            let headers = response.headers().clone();
            let text = response.text().await.unwrap_or_default();
            return Err(classify_status(status, &headers, &text)
                .unwrap_or_else(|| ForgeError::server(status.as_u16())));
        }
        let too_large = || ForgeError::Rejected {
            status: 413,
            message: "the file is larger than allowed".to_owned(),
        };
        if response
            .content_length()
            .is_some_and(|len| usize::try_from(len).map_or(true, |len| len > max))
        {
            return Err(too_large());
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(body_read_error)? {
            if bytes.len() + chunk.len() > max {
                return Err(too_large());
            }
            bytes.extend_from_slice(&chunk);
        }
        Ok(bytes)
    }

    /// The last `keep` bytes of the CI log at `url` on this forge (#1568), starting on a whole
    /// line when anything was cut. The forge's answer may move to another origin once (GitHub
    /// serves job logs from signed storage addresses): that address is read without the token.
    /// At most [`LOG_READ_MAX`] bytes are streamed; an HTML page (a login form) is no log.
    ///
    /// # Errors
    /// `InvalidBaseUrl` for another origin or a bad redirect, `Rejected { status: 413 }` for a
    /// log longer than [`LOG_READ_MAX`], `Decode` for an HTML answer, else the errors of a request.
    pub async fn log_tail(&self, url: Url, keep: usize) -> Result<Vec<u8>, ForgeError> {
        if !self.same_origin(&url) {
            return Err(ForgeError::InvalidBaseUrl);
        }
        tracing::debug!(endpoint = %endpoint_pattern(url.path()), "forge log tail");
        let _permit = self.gate.acquire(&self.auth_id).await;
        let no_redirects = reqwest::Client::builder()
            .timeout(UPLOAD_TIMEOUT)
            .user_agent(format!("Gitoodo/{}", crate::version()))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(map_transport_error)?;
        let mut response = self.authorized(&no_redirects, url.clone())?.send().await;
        // One hop: within the forge with the token, elsewhere (https only) without it.
        if let Ok(first) = &response
            && first.status().is_redirection()
        {
            let target = first
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|l| l.to_str().ok())
                .and_then(|l| url.join(l).ok())
                .ok_or(ForgeError::InvalidBaseUrl)?;
            response = if self.same_origin(&target) {
                self.authorized(&no_redirects, target)?.send().await
            } else if target.scheme() == "https" || target.scheme() == url.scheme() {
                build_client()?
                    .get(target)
                    .timeout(UPLOAD_TIMEOUT)
                    .send()
                    .await
            } else {
                return Err(ForgeError::InvalidBaseUrl);
            };
        }
        let mut response = response.map_err(map_transport_error)?;
        if self.same_origin(response.url()) {
            self.note_response(&response);
        }
        let status = response.status();
        if !status.is_success() {
            let headers = response.headers().clone();
            let text = response.text().await.unwrap_or_default();
            return Err(classify_status(status, &headers, &text)
                .unwrap_or_else(|| ForgeError::server(status.as_u16())));
        }
        let html = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.to_ascii_lowercase().contains("html"));
        if html {
            return Err(ForgeError::Decode("an HTML page, not a log".to_owned()));
        }
        let mut bytes = Vec::new();
        let mut read = 0usize;
        let mut cut = false;
        while let Some(chunk) = response.chunk().await.map_err(body_read_error)? {
            read += chunk.len();
            if read > LOG_READ_MAX {
                return Err(ForgeError::Rejected {
                    status: 413,
                    message: "the log is longer than allowed".to_owned(),
                });
            }
            bytes.extend_from_slice(&chunk);
            if bytes.len() > keep.saturating_mul(2) {
                bytes.drain(..bytes.len() - keep);
                cut = true;
            }
        }
        if bytes.len() > keep {
            bytes.drain(..bytes.len() - keep);
            cut = true;
        }
        if cut && let Some(newline) = bytes.iter().position(|&b| b == b'\n') {
            bytes.drain(..=newline);
        }
        Ok(bytes)
    }

    /// A GET of `url` with the token and the static headers, on `client`.
    fn authorized(
        &self,
        client: &reqwest::Client,
        url: Url,
    ) -> Result<reqwest::RequestBuilder, ForgeError> {
        let mut value =
            HeaderValue::from_str(self.auth.expose()).map_err(|_| ForgeError::Unauthorized)?;
        value.set_sensitive(true);
        let mut request = client.get(url).header(self.auth_header, value);
        for (name, extra) in &self.extra_headers {
            request = request.header(*name, *extra);
        }
        Ok(request)
    }

    /// GET and decode one JSON document.
    ///
    /// # Errors
    /// See [`HttpClient::send`] and `Decode`.
    pub async fn get_json<T: DeserializeOwned>(&self, url: Url) -> Result<T, ForgeError> {
        self.send(Method::GET, url, None).await?.json()
    }
}

/// How long an upload or a download of an attachment may take (#1459).
pub const UPLOAD_TIMEOUT: Duration = Duration::from_secs(120);

/// Most bytes of a CI log streamed to reach its end (#1568); a longer log yields no excerpt.
pub const LOG_READ_MAX: usize = 32 * 1024 * 1024;

/// One file of a `multipart/form-data` upload.
#[derive(Debug, Clone, Copy)]
pub struct MultipartFile<'a> {
    pub name: &'a str,
    pub media_type: &'a str,
    pub bytes: &'a [u8],
}

/// A boundary that does not occur in `bytes` (a counter suffix until it is unique).
fn multipart_boundary(bytes: &[u8]) -> String {
    let mut n: u32 = 0;
    loop {
        let candidate = format!("gitoodo-boundary-{n:08x}");
        if !bytes
            .windows(candidate.len())
            .any(|w| w == candidate.as_bytes())
        {
            return candidate;
        }
        n += 1;
    }
}

/// The form body with one file part; the file name loses quotes, backslashes and line breaks,
/// which would end the header.
fn multipart_body(boundary: &str, field: &str, file: &MultipartFile<'_>) -> Vec<u8> {
    let name: String = file
        .name
        .chars()
        .map(|c| {
            if matches!(c, '"' | '\\' | '\r' | '\n') || c.is_control() {
                '_'
            } else {
                c
            }
        })
        .collect();
    let mut body = Vec::with_capacity(file.bytes.len() + 256);
    body.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"{field}\"; filename=\"{name}\"\r\nContent-Type: {}\r\n\r\n",
            file.media_type
        )
        .as_bytes(),
    );
    body.extend_from_slice(file.bytes);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    body
}

/// Path segments kept as they are in a logged endpoint; every other segment (owner, repo,
/// number, branch, label, SHA, login) becomes `*`, so the pattern names the call but no data.
const ENDPOINT_WORDS: &[&str] = &[
    "api",
    "v1",
    "v3",
    "v4",
    "repos",
    "repositories",
    "projects",
    "groups",
    "user",
    "users",
    "orgs",
    "issues",
    "pulls",
    "merge_requests",
    "comments",
    "notes",
    "labels",
    "milestones",
    "collaborators",
    "permission",
    "members",
    "all",
    "commits",
    "status",
    "statuses",
    "check-runs",
    "check-suites",
    "branches",
    "branch_protections",
    "protected_branches",
    "protection",
    "required_status_checks",
    "merge",
    "contents",
    "assignees",
    "reviews",
    "requested_reviewers",
    "timeline",
    "events",
    "search",
    "version",
    "settings",
    "hooks",
    "actions",
    "runs",
    "jobs",
    "pipelines",
    "git",
    "refs",
    "teams",
    "memberships",
    "invitations",
    "keys",
    "tokens",
    "admin",
    "forgejo",
    "auto_merge",
    "update",
    "files",
    "pull",
    "approve",
    "approvals",
    "subscriptions",
    "times",
    "reactions",
    "raw",
    "assets",
    "uploads",
    "attachments",
];

/// The endpoint of `path` without its data: `/api/v1/repos/*/*/issues/*/comments`.
#[must_use]
pub fn endpoint_pattern(path: &str) -> String {
    path.split('/')
        .map(|s| {
            if s.is_empty() || ENDPOINT_WORDS.contains(&s) {
                s
            } else {
                "*"
            }
        })
        .collect::<Vec<_>>()
        .join("/")
}

/// `owner/name` of a Gitea or GitHub API path, for the log's `repo` field.
fn repo_of(path: &str) -> Option<String> {
    let segments: Vec<&str> = path.split('/').collect();
    let at = segments.iter().position(|s| *s == "repos")?;
    let owner = segments.get(at + 1).filter(|s| !s.is_empty())?;
    let name = segments.get(at + 2).filter(|s| !s.is_empty())?;
    Some(format!(
        "{}/{}",
        percent_decode(owner),
        percent_decode(name)
    ))
}

fn percent_decode(segment: &str) -> String {
    url::form_urlencoded::parse(format!("x={segment}").as_bytes())
        .next()
        .map_or_else(|| segment.to_owned(), |(_, v)| v.into_owned())
}

/// Logs one failed attempt (#337 follow-up): host, method, endpoint pattern, repo, status and
/// kind, the attempt and what happens next. A 404 is an answer the callers expect and stays at
/// debug; the rest is a warning, at most once per 10 minutes per host, endpoint and kind (the
/// next line carries `repeats`).
fn log_failure(
    method: &Method,
    url: &Url,
    err: &ForgeError,
    attempt: u32,
    retry_in: Option<std::time::Duration>,
) {
    let host = crate::logging::host_of(url.as_str());
    let endpoint = endpoint_pattern(url.path());
    let repo = repo_of(url.path()).unwrap_or_default();
    let outcome = if retry_in.is_some() {
        "retrying"
    } else if attempt > 0 {
        "gave_up"
    } else {
        "not_retried"
    };
    let retry_in_ms = retry_in.map_or(0, |w| u64::try_from(w.as_millis()).unwrap_or(u64::MAX));
    if matches!(err, ForgeError::NotFound) {
        tracing::debug!(event = "forge.request_failed", host, %method, endpoint, repo, status = 404, kind = err.category(), attempt = attempt + 1, outcome, "forge request answered 404");
        return;
    }
    let key = format!(
        "forge.request_failed|{host}|{method}|{endpoint}|{}",
        err.category()
    );
    let Some(repeats) = crate::logging::throttle::throttle_global(&key) else {
        return;
    };
    tracing::warn!(
        event = "forge.request_failed",
        host,
        %method,
        endpoint,
        repo,
        status = err.http_status(),
        kind = err.category(),
        attempt = attempt + 1,
        outcome,
        retry_in_ms,
        repeats,
        "forge request failed"
    );
}

/// A request that failed `failures` times and then went through.
fn log_recovered(method: &Method, url: &Url, failures: u32) {
    let host = crate::logging::host_of(url.as_str());
    let endpoint = endpoint_pattern(url.path());
    let key = format!("forge.request_recovered|{host}|{method}|{endpoint}");
    if crate::logging::throttle::throttle_global(&key).is_none() {
        return;
    }
    tracing::info!(
        event = "forge.request_recovered",
        host,
        %method,
        endpoint,
        repo = repo_of(url.path()).unwrap_or_default(),
        attempts = failures + 1,
        "forge request went through after a repeat"
    );
}

/// Fetch pages (1-based) until the server says there is no next one. Without a `Link` header a
/// page shorter than [`PAGE_LIMIT`] ends the listing.
///
/// # Errors
/// The first error of any page request.
pub async fn collect_pages<T, F, Fut>(mut fetch: F) -> Result<Vec<T>, ForgeError>
where
    F: FnMut(u32) -> Fut,
    Fut: Future<Output = Result<Page<T>, ForgeError>>,
{
    let mut all = Vec::new();
    for page_no in 1..=MAX_PAGES {
        let page = fetch(page_no).await?;
        let more = page.has_next.unwrap_or(page.items.len() >= PAGE_LIMIT);
        let empty = page.items.is_empty();
        all.extend(page.items);
        if !more || empty {
            break;
        }
    }
    Ok(all)
}

fn link_header_has_next(link: &str) -> bool {
    link.split(',').any(|part| {
        let part = part.replace(' ', "");
        part.contains("rel=\"next\"") || part.contains("rel=next")
    })
}

/// `Retry-After` as delta-seconds or HTTP date, relative to `now`.
#[must_use]
pub fn parse_retry_after(value: &str, now: SystemTime) -> Option<Duration> {
    let value = value.trim();
    if let Ok(secs) = value.parse::<u64>() {
        return Some(Duration::from_secs(secs));
    }
    let at = httpdate::parse_http_date(value).ok()?;
    Some(at.duration_since(now).unwrap_or_default())
}

/// Map a non-success status to its error; `None` for 2xx.
#[must_use]
pub fn classify_status(status: StatusCode, headers: &HeaderMap, body: &str) -> Option<ForgeError> {
    if status.is_success() {
        return None;
    }
    Some(match status {
        StatusCode::UNAUTHORIZED => ForgeError::Unauthorized,
        // GitHub answers an exhausted quota (primary: `x-ratelimit-remaining: 0`, secondary:
        // `Retry-After` or a "rate limit" message) with 403; that is not a scope problem.
        StatusCode::FORBIDDEN if is_rate_limited(headers, body) => ForgeError::RateLimited {
            retry_after: retry_after_from(headers, SystemTime::now()),
        },
        StatusCode::FORBIDDEN => ForgeError::Forbidden {
            missing_scope: scope_from_headers(headers).or_else(|| scope_from_body(body)),
        },
        StatusCode::NOT_FOUND => ForgeError::NotFound,
        StatusCode::TOO_MANY_REQUESTS => ForgeError::RateLimited {
            retry_after: retry_after_from(headers, SystemTime::now()),
        },
        // GitLab answers a merge it cannot do (needs a rebase, not mergeable) with 406.
        StatusCode::BAD_REQUEST
        | StatusCode::METHOD_NOT_ALLOWED
        | StatusCode::NOT_ACCEPTABLE
        | StatusCode::CONFLICT
        | StatusCode::PRECONDITION_FAILED
        | StatusCode::UNPROCESSABLE_ENTITY => ForgeError::Rejected {
            status: status.as_u16(),
            message: reason_from_body(body),
        },
        other => ForgeError::Server {
            status: other.as_u16(),
            message: reason_from_body(body),
        },
    })
}

/// The forge's own explanation of a refusal: `message` (Gitea, GitHub, GitLab) or `error`; GitLab
/// may nest field errors in an object. Capped so an HTML error page cannot flood the UI.
fn reason_from_body(body: &str) -> String {
    let json = serde_json::from_str::<serde_json::Value>(body).ok();
    let text = json
        .as_ref()
        .and_then(|j| j.get("message").or_else(|| j.get("error")))
        .map(|m| match m.as_str() {
            Some(s) => s.to_owned(),
            None => m.to_string(),
        })
        .unwrap_or_default();
    text.trim().chars().take(300).collect()
}

fn header_str<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers.get(name)?.to_str().ok()
}

fn is_rate_limited(headers: &HeaderMap, body: &str) -> bool {
    header_str(headers, "x-ratelimit-remaining").is_some_and(|v| v.trim() == "0")
        || headers.contains_key(RETRY_AFTER)
        || body.to_lowercase().contains("rate limit")
}

/// `Retry-After`, else the wait until `x-ratelimit-reset` (epoch seconds), relative to `now`.
fn retry_after_from(headers: &HeaderMap, now: SystemTime) -> Option<Duration> {
    if let Some(wait) =
        header_str(headers, RETRY_AFTER.as_str()).and_then(|v| parse_retry_after(v, now))
    {
        return Some(wait);
    }
    let reset: u64 = header_str(headers, "x-ratelimit-reset")?
        .trim()
        .parse()
        .ok()?;
    let at = SystemTime::UNIX_EPOCH + Duration::from_secs(reset);
    Some(at.duration_since(now).unwrap_or_default())
}

/// GitHub names the scopes an endpoint accepts in `X-Accepted-OAuth-Scopes` (comma separated);
/// the first one is reported.
fn scope_from_headers(headers: &HeaderMap) -> Option<String> {
    let first = header_str(headers, "x-accepted-oauth-scopes")?
        .split(',')
        .next()?
        .trim();
    (!first.is_empty()).then(|| first.to_owned())
}

/// Gitea words it "token does not have at least one of required scope(s): [read:issue]";
/// GitLab answers `{"error":"insufficient_scope","scope":"api"}`.
fn scope_from_body(body: &str) -> Option<String> {
    let json = serde_json::from_str::<serde_json::Value>(body).ok()?;
    if json.get("error").and_then(serde_json::Value::as_str) == Some("insufficient_scope")
        && let Some(scope) = json
            .get("scope")
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
    {
        return Some(scope.to_owned());
    }
    let message = json.get("message")?.as_str().map(str::to_owned)?;
    let lower = message.to_lowercase();
    let at = lower.find("scope")?;
    let rest = &message[at..];
    let open = rest.find('[')?;
    let close = rest[open..].find(']')? + open;
    let scope = rest[open + 1..close].trim();
    (!scope.is_empty()).then(|| scope.to_owned())
}

/// A body that could not be read, with the cause chain (the URL is dropped, so no secret in it).
fn body_read_error(err: reqwest::Error) -> ForgeError {
    use std::error::Error;
    let err = err.without_url();
    let mut causes = vec![err.to_string()];
    let mut source = err.source();
    while let Some(e) = source {
        causes.push(e.to_string());
        source = e.source();
    }
    ForgeError::Decode(format!("{BODY_UNREADABLE}: {}", causes.join(": ")))
}

fn map_transport_error(err: reqwest::Error) -> ForgeError {
    use std::error::Error;
    let mut chain = String::new();
    let mut source: Option<&dyn Error> = Some(&err);
    while let Some(e) = source {
        chain.push_str(&e.to_string().to_lowercase());
        chain.push(' ');
        source = e.source();
    }
    let mut cause: Option<&dyn Error> = Some(&err);
    while let Some(e) = cause {
        if e.is::<CrossOriginRedirect>() {
            return ForgeError::Redirected;
        }
        cause = e.source();
    }
    let tls = ["certificate", "tls", "ssl", "handshake"]
        .iter()
        .any(|word| chain.contains(word));
    if err.is_decode() {
        body_read_error(err)
    } else if tls {
        ForgeError::Tls
    } else {
        ForgeError::Unreachable
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retry_after_seconds() {
        assert_eq!(
            parse_retry_after("120", SystemTime::now()),
            Some(Duration::from_secs(120))
        );
    }

    #[test]
    fn retry_after_http_date() {
        let now = httpdate::parse_http_date("Wed, 21 Oct 2015 07:28:00 GMT").unwrap();
        let got = parse_retry_after("Wed, 21 Oct 2015 07:28:30 GMT", now);
        assert_eq!(got, Some(Duration::from_secs(30)));
    }

    #[test]
    fn retry_after_past_date_is_zero_and_garbage_is_none() {
        let now = httpdate::parse_http_date("Wed, 21 Oct 2015 07:28:30 GMT").unwrap();
        assert_eq!(
            parse_retry_after("Wed, 21 Oct 2015 07:28:00 GMT", now),
            Some(Duration::ZERO)
        );
        assert_eq!(parse_retry_after("soon", now), None);
    }

    #[test]
    fn link_next_detection() {
        assert!(link_header_has_next(
            "<http://x/a?page=2>; rel=\"next\", <http://x/a?page=3>; rel=\"last\""
        ));
        assert!(!link_header_has_next(
            "<http://x/a?page=1>; rel=\"prev\", <http://x/a?page=1>; rel=\"first\""
        ));
    }

    #[test]
    fn scope_is_parsed_from_gitea_message() {
        let body =
            r#"{"message":"token does not have at least one of required scope(s): [read:issue]"}"#;
        assert_eq!(scope_from_body(body).as_deref(), Some("read:issue"));
        assert_eq!(scope_from_body("{}"), None);
    }

    #[test]
    fn scope_is_parsed_from_gitlab_body() {
        let body = r#"{"error":"insufficient_scope","error_description":"x","scope":"api"}"#;
        assert_eq!(scope_from_body(body).as_deref(), Some("api"));
        assert_eq!(scope_from_body(r#"{"error":"insufficient_scope"}"#), None);
    }

    #[test]
    fn forbidden_fills_scope_from_body_and_header() {
        let body = r#"{"error":"insufficient_scope","scope":"api"}"#;
        let got = classify_status(StatusCode::FORBIDDEN, &HeaderMap::new(), body);
        assert!(matches!(
            got,
            Some(ForgeError::Forbidden { missing_scope: Some(ref s) }) if s == "api"
        ));
        let mut h = HeaderMap::new();
        h.insert(
            "x-accepted-oauth-scopes",
            HeaderValue::from_static("notifications, repo"),
        );
        let got = classify_status(StatusCode::FORBIDDEN, &h, "{}");
        assert!(matches!(
            got,
            Some(ForgeError::Forbidden { missing_scope: Some(ref s) }) if s == "notifications"
        ));
    }

    #[test]
    fn forbidden_with_exhausted_quota_is_rate_limited() {
        assert!(is_rate_limited(
            &HeaderMap::new(),
            "Secondary RATE LIMIT reached"
        ));
        assert!(is_rate_limited(
            &[(RETRY_AFTER, HeaderValue::from_static("5"))]
                .into_iter()
                .collect(),
            ""
        ));
        let mut h = HeaderMap::new();
        h.insert("x-ratelimit-remaining", HeaderValue::from_static("0"));
        h.insert("x-ratelimit-reset", HeaderValue::from_static("1000"));
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(940);
        assert_eq!(retry_after_from(&h, now), Some(Duration::from_secs(60)));
        assert!(matches!(
            classify_status(StatusCode::FORBIDDEN, &h, "{}"),
            Some(ForgeError::RateLimited { .. })
        ));
        assert!(matches!(
            classify_status(StatusCode::FORBIDDEN, &HeaderMap::new(), "{}"),
            Some(ForgeError::Forbidden { .. })
        ));
    }

    #[test]
    fn scrub_removes_header_value_and_bare_token() {
        let secret = Secret::new("token abc123xyz");
        let got = secret.scrub("bad token abc123xyz / header 'token abc123xyz'");
        assert!(!got.contains("abc123xyz"));
        assert_eq!(Secret::new("").scrub("kept"), "kept");
    }

    #[test]
    fn retry_policy_repeats_only_what_is_safe() {
        let p = RetryPolicy::standard();
        let rate = ForgeError::RateLimited {
            retry_after: Some(Duration::from_secs(5)),
        };
        assert_eq!(
            p.delay_for(&Method::POST, &rate, 0),
            Some(Duration::from_secs(5))
        );
        let over = ForgeError::RateLimited {
            retry_after: Some(Duration::from_secs(600)),
        };
        assert_eq!(p.delay_for(&Method::GET, &over, 0), None);
        let busy = ForgeError::server(503);
        assert_eq!(
            p.delay_for(&Method::POST, &busy, 1),
            Some(Duration::from_secs(1))
        );
        let crash = ForgeError::server(500);
        assert_eq!(p.delay_for(&Method::POST, &crash, 0), None);
        assert_eq!(
            p.delay_for(&Method::GET, &crash, 2),
            Some(Duration::from_secs(2))
        );
        assert_eq!(p.delay_for(&Method::GET, &crash, 3), None);
        assert_eq!(
            p.delay_for(&Method::POST, &ForgeError::Unreachable, 0),
            None
        );
        assert_eq!(p.delay_for(&Method::GET, &ForgeError::NotFound, 0), None);
        let cut = ForgeError::Decode(format!("{BODY_UNREADABLE}: connection reset"));
        assert_eq!(
            p.delay_for(&Method::GET, &cut, 0),
            Some(Duration::from_millis(500))
        );
        assert_eq!(p.delay_for(&Method::POST, &cut, 0), None);
        let bad = ForgeError::Decode("invalid issue payload".into());
        assert_eq!(p.delay_for(&Method::GET, &bad, 0), None);
        let refused = ForgeError::Rejected {
            status: 422,
            message: String::new(),
        };
        assert_eq!(p.delay_for(&Method::PUT, &refused, 0), None);
        assert_eq!(RetryPolicy::none().delay_for(&Method::GET, &crash, 0), None);
    }

    #[test]
    fn refusals_carry_the_forge_reason() {
        let got = classify_status(
            StatusCode::UNPROCESSABLE_ENTITY,
            &HeaderMap::new(),
            r#"{"message":"Validation Failed"}"#,
        );
        assert!(matches!(
            got,
            Some(ForgeError::Rejected { status: 422, ref message }) if message == "Validation Failed"
        ));
        // GitLab's "branch cannot be merged" is a refusal, not a server fault.
        let got = classify_status(
            StatusCode::NOT_ACCEPTABLE,
            &HeaderMap::new(),
            r#"{"message":"Branch cannot be merged"}"#,
        );
        assert!(matches!(
            got,
            Some(ForgeError::Rejected { status: 406, ref message }) if message == "Branch cannot be merged"
        ));
    }

    #[test]
    fn secret_debug_is_redacted() {
        assert_eq!(
            format!("{:?}", Secret::new("hunter2")),
            "Secret(<redacted>)"
        );
    }

    #[test]
    fn endpoint_keeps_sub_path() {
        let c =
            HttpClient::new("https://h.example/git/", "Authorization", Secret::new("t")).unwrap();
        let u = c.endpoint(&["api", "v1", "user"], &[("a", "b c".into())]);
        assert_eq!(u.as_str(), "https://h.example/git/api/v1/user?a=b+c");
    }

    #[test]
    fn rejects_non_http_base() {
        let r = HttpClient::new("ftp://h.example", "Authorization", Secret::new("t"));
        assert!(matches!(r, Err(ForgeError::InvalidBaseUrl)));
    }

    #[tokio::test]
    async fn pagination_stops_on_short_page_without_link() {
        let got = collect_pages(|n| async move {
            let items = if n == 1 {
                vec![0; PAGE_LIMIT]
            } else {
                vec![1; 3]
            };
            Ok(Page {
                items,
                has_next: None,
            })
        })
        .await
        .unwrap();
        assert_eq!(got.len(), PAGE_LIMIT + 3);
    }

    #[test]
    fn multipart_body_holds_one_file_and_a_safe_name() {
        let file = MultipartFile {
            name: "shot \"1\"\r\n.png",
            media_type: "image/png",
            bytes: b"\x89PNG",
        };
        let body = multipart_body("b", "attachment", &file);
        let text = String::from_utf8_lossy(&body);
        assert!(text.starts_with("--b\r\nContent-Disposition: form-data; name=\"attachment\"; filename=\"shot _1___.png\"\r\nContent-Type: image/png\r\n\r\n"));
        assert!(text.ends_with("\r\n--b--\r\n"));
    }

    #[test]
    fn multipart_boundary_never_occurs_in_the_file() {
        let first = multipart_boundary(b"plain");
        assert_eq!(first, "gitoodo-boundary-00000000");
        let tricky = format!("x{first}y");
        assert_ne!(multipart_boundary(tricky.as_bytes()), first);
    }

    #[tokio::test]
    async fn download_refuses_another_origin_and_caps_the_size() {
        use wiremock::matchers::{header, method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/attachments/a"))
            .and(header("authorization", "token t"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(vec![7u8; 64]))
            .mount(&server)
            .await;
        let client =
            HttpClient::new(&server.uri(), "authorization", Secret::new("token t")).unwrap();
        let url = Url::parse(&format!("{}/attachments/a", server.uri())).unwrap();
        assert_eq!(client.download(url.clone(), 64).await.unwrap().len(), 64);
        assert!(matches!(
            client.download(url, 63).await,
            Err(ForgeError::Rejected { status: 413, .. })
        ));
        let foreign = Url::parse("https://elsewhere.example/attachments/a").unwrap();
        assert!(matches!(
            client.download(foreign, 64).await,
            Err(ForgeError::InvalidBaseUrl)
        ));
    }

    /// #1568: the log tail keeps whole lines from the end, follows one hop to storage elsewhere
    /// without the token, and takes no login page for a log.
    #[tokio::test]
    async fn a_log_tail_is_the_end_of_the_log_read_without_the_token_elsewhere() {
        use wiremock::matchers::{header, header_exists, method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};
        let forge = MockServer::start().await;
        let storage = MockServer::start().await;
        let log: String = (1..=100).map(|n| format!("line {n}\n")).collect();
        Mock::given(method("GET"))
            .and(path("/log"))
            .and(header("authorization", "token t"))
            .respond_with(ResponseTemplate::new(200).set_body_string(log.clone()))
            .mount(&forge)
            .await;
        Mock::given(method("GET"))
            .and(path("/moved"))
            .respond_with(
                ResponseTemplate::new(302)
                    .insert_header("location", format!("{}/blob", storage.uri()).as_str()),
            )
            .mount(&forge)
            .await;
        Mock::given(method("GET"))
            .and(path("/login"))
            .respond_with(
                ResponseTemplate::new(200).set_body_raw("<form>", "text/html; charset=utf-8"),
            )
            .mount(&forge)
            .await;
        Mock::given(method("GET"))
            .and(path("/blob"))
            .and(header_exists("authorization"))
            .respond_with(ResponseTemplate::new(500))
            .mount(&storage)
            .await;
        Mock::given(method("GET"))
            .and(path("/blob"))
            .respond_with(ResponseTemplate::new(200).set_body_string("stored 1\nstored 2\n"))
            .mount(&storage)
            .await;
        let client =
            HttpClient::new(&forge.uri(), "authorization", Secret::new("token t")).unwrap();
        let at = |p: &str| Url::parse(&format!("{}{p}", forge.uri())).unwrap();
        let tail = String::from_utf8(client.log_tail(at("/log"), 20).await.unwrap()).unwrap();
        assert_eq!(tail, "line 99\nline 100\n");
        let moved = client.log_tail(at("/moved"), 1024).await.unwrap();
        assert_eq!(moved, b"stored 1\nstored 2\n");
        assert!(matches!(
            client.log_tail(at("/login"), 1024).await,
            Err(ForgeError::Decode(_))
        ));
        let foreign = Url::parse(&format!("{}/blob", storage.uri())).unwrap();
        assert!(matches!(
            client.log_tail(foreign, 64).await,
            Err(ForgeError::InvalidBaseUrl)
        ));
    }
}
