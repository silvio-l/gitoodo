//! Feedback delivery through the mail relay (#206): the request, the mapping of the relay's
//! answers, the local outbox with backoff and the client cooldown.
//!
//! The relay (`POST /v1/feedback`) takes a public sender id, never a secret. One
//! message is sent once per attempt; a transient failure (offline, 429, 503, other 5xx) puts it
//! into the outbox, which retries it with the same idempotency id for up to 24 hours. Receipt is
//! reported only after the relay answered with a reference. Message texts are never logged.
//!
//! Screenshots (#207) travel in the same request (`attachments`, see [`attachment`]); they are
//! cleaned of metadata before the first attempt and wait in the outbox with their message.

mod attachment;

pub use attachment::{
    Attachment, ImageKind, InvalidAttachment, MAX_ATTACHMENT_BYTES, MAX_ATTACHMENTS, clean_all,
    strip_metadata,
};

use crate::store::StoreError;
use crate::store::fsutil::write_atomic;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use url::Url;

/// One send per this many seconds.
pub const COOLDOWN_SECS: i64 = 60;
/// A message that could not be delivered after this long is given up (calm message to the user).
pub const MAX_AGE_SECS: i64 = 24 * 60 * 60;
/// First retry delay; doubles per attempt up to [`BACKOFF_CAP_SECS`].
const BACKOFF_BASE_SECS: i64 = 30;
const BACKOFF_CAP_SECS: i64 = 10 * 60;
/// Finished entries stay readable this long, so a reopened dialog can show the outcome.
const KEEP_FINISHED_SECS: i64 = 7 * 24 * 60 * 60;
/// Relay limit for the message text, in characters.
pub const MAX_MESSAGE_CHARS: usize = 5000;
/// Limit for the JSON body without the screenshots, in bytes; multi-byte text can pass the
/// character limit and still exceed it.
pub const MAX_TEXT_BODY_BYTES: usize = 16 * 1024;
/// Relay limit for the whole JSON body of the app senders, in bytes (larger answers 413): the
/// text part plus 4 MB of screenshots in Base64 (4/3 of their size) with room to spare.
pub const MAX_BODY_BYTES: usize = 6 * 1024 * 1024;
/// Sender ids of the website contact form; the app never sends as one of them.
const WEB_SENDER_PREFIX: &str = "gitoodo-web";
const FILE: &str = "feedback-outbox.json";
const TIMEOUT: Duration = Duration::from_secs(15);
/// A message with screenshots may need a while on a slow line (up to about 6 MB).
const UPLOAD_TIMEOUT: Duration = Duration::from_secs(120);
const CATEGORIES: [&str; 3] = ["problem", "idea", "other"];

/// Current time as Unix seconds.
#[must_use]
pub fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

/// Why a message or the relay setting was refused before anything left the app.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum InvalidMessage {
    #[error("the relay URL is not an https URL")]
    RelayUrl,
    #[error("the sender id is not valid")]
    Sender,
    #[error("the idempotency id is not valid")]
    Id,
    #[error("the message text is empty or too long")]
    Text,
    #[error("the request body is too large for the relay")]
    Body,
    #[error("the category is unknown")]
    Category,
    #[error("the reply address is not valid")]
    Email,
    #[error("the app version is not valid")]
    Version,
    #[error("the screenshots are not valid: {0}")]
    Attachment(InvalidAttachment),
}

/// Where the relay lives and which public sender id the app uses (both from the build config).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RelayConfig {
    url: String,
    sender: String,
}

fn token(value: &str, max: usize, extra: &[char]) -> bool {
    !value.is_empty()
        && value.len() <= max
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || extra.contains(&c))
}

impl RelayConfig {
    /// `https` only; plain `http` is accepted for a loopback host (tests).
    ///
    /// # Errors
    /// [`InvalidMessage::RelayUrl`] or [`InvalidMessage::Sender`].
    pub fn parse(url: &str, sender: &str) -> Result<Self, InvalidMessage> {
        let parsed = Url::parse(url.trim()).map_err(|_| InvalidMessage::RelayUrl)?;
        let loopback = matches!(parsed.host_str(), Some("127.0.0.1" | "localhost" | "[::1]"));
        let scheme_ok = parsed.scheme() == "https" || (parsed.scheme() == "http" && loopback);
        if !scheme_ok
            || parsed.host_str().is_none()
            || !parsed.username().is_empty()
            || parsed.password().is_some()
            || parsed.query().is_some()
            || parsed.fragment().is_some()
        {
            return Err(InvalidMessage::RelayUrl);
        }
        if !token(sender, 64, &['-', '_']) || sender.starts_with(WEB_SENDER_PREFIX) {
            return Err(InvalidMessage::Sender);
        }
        Ok(Self {
            url: parsed.as_str().trim_end_matches('/').to_owned(),
            sender: sender.to_owned(),
        })
    }

    fn endpoint(&self) -> String {
        format!("{}/v1/feedback", self.url)
    }

    #[must_use]
    pub fn sender(&self) -> &str {
        &self.sender
    }
}

/// One feedback message exactly as it is sent. `message` already holds the user's text and the
/// blocks the user ticked (the frontend builds it from the preview); the reply address travels
/// in its own field and only when `anonymous` is off.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Message {
    /// Idempotency id generated by the app, one per message.
    pub id: String,
    pub category: Option<String>,
    pub message: String,
    pub email: Option<String>,
    pub anonymous: bool,
    pub app_version: String,
    /// Screenshots the user attached (#207); absent in outbox files written before them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<Attachment>,
}

impl Message {
    /// Checks what the relay would refuse, so a message that can never be accepted is not queued.
    ///
    /// # Errors
    /// The first [`InvalidMessage`] found.
    pub fn validate(&self) -> Result<(), InvalidMessage> {
        if !token(&self.id, 128, &['-', '_']) || self.id.len() < 8 {
            return Err(InvalidMessage::Id);
        }
        let chars = self.message.chars().count();
        if self.message.trim().is_empty() || chars > MAX_MESSAGE_CHARS {
            return Err(InvalidMessage::Text);
        }
        if let Some(category) = &self.category
            && !CATEGORIES.contains(&category.as_str())
        {
            return Err(InvalidMessage::Category);
        }
        if let Some(email) = &self.email {
            let plain = email.len() <= 254
                && email.split_once('@').is_some_and(|(local, domain)| {
                    !local.is_empty()
                        && domain.contains('.')
                        && !email
                            .chars()
                            .any(|c| c.is_whitespace() || "<>(),;:\"[]\\".contains(c))
                });
            if self.anonymous || !plain {
                return Err(InvalidMessage::Email);
            }
        }
        if !token(&self.app_version, 32, &['.', '_', '+', '-']) {
            return Err(InvalidMessage::Version);
        }
        if self.attachments.len() > MAX_ATTACHMENTS {
            return Err(InvalidMessage::Attachment(InvalidAttachment::TooMany));
        }
        let total = self
            .attachments
            .iter()
            .map(Attachment::size)
            .fold(0usize, usize::saturating_add);
        if total > MAX_ATTACHMENT_BYTES {
            return Err(InvalidMessage::Attachment(InvalidAttachment::TooLarge));
        }
        Ok(())
    }

    /// The message with every screenshot cleaned of metadata and named by the app.
    ///
    /// # Errors
    /// [`InvalidMessage::Attachment`] when a screenshot is not taken or they are too many or
    /// too large together.
    pub fn with_clean_attachments(mut self) -> Result<Self, InvalidMessage> {
        self.attachments = clean_all(&self.attachments).map_err(InvalidMessage::Attachment)?;
        Ok(self)
    }
}

/// The JSON body of the relay request. Fields the user did not give are absent, not empty.
#[must_use]
pub fn request_body(config: &RelayConfig, message: &Message) -> Value {
    let mut body = json!({
        "sender": config.sender,
        "message": message.message,
        "anonymous": message.anonymous,
        "app_version": message.app_version,
        "idempotency_key": message.id,
    });
    if let Some(category) = &message.category {
        body["category"] = json!(category);
    }
    if !message.anonymous
        && let Some(email) = &message.email
    {
        body["email"] = json!(email);
    }
    if !message.attachments.is_empty() {
        body["attachments"] = json!(message.attachments);
    }
    body
}

/// Checks the message and the size of the body the relay would receive: the text part within
/// [`MAX_TEXT_BODY_BYTES`] (multi-byte text can pass the character limit and still exceed it),
/// the whole body within [`MAX_BODY_BYTES`] (`413` above it).
///
/// # Errors
/// The first [`InvalidMessage`] found.
pub fn check(config: &RelayConfig, message: &Message) -> Result<(), InvalidMessage> {
    message.validate()?;
    let mut body = request_body(config, message);
    let size = serde_json::to_vec(&body).map_or(usize::MAX, |b| b.len());
    if let Some(fields) = body.as_object_mut() {
        fields.remove("attachments");
    }
    let text_size = serde_json::to_vec(&body).map_or(usize::MAX, |b| b.len());
    if text_size > MAX_TEXT_BODY_BYTES || size > MAX_BODY_BYTES {
        return Err(InvalidMessage::Body);
    }
    Ok(())
}

/// What one request to the relay came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// The relay accepted the message and named a reference.
    Accepted { reference: String },
    /// The relay will never accept this message (400, 403, 413, 415, …): not retried.
    Rejected { status: u16 },
    /// Offline, timeout, 429, 503 or another server error: try again later.
    Retry { after_secs: Option<i64> },
}

fn retry_after(value: Option<&str>, now: i64) -> Option<i64> {
    let text = value?.trim();
    if let Ok(secs) = text.parse::<i64>() {
        return Some(secs.clamp(0, MAX_AGE_SECS));
    }
    let date = httpdate::parse_http_date(text).ok()?;
    let at = i64::try_from(date.duration_since(UNIX_EPOCH).ok()?.as_secs()).ok()?;
    Some((at - now).clamp(0, MAX_AGE_SECS))
}

/// Maps the relay's answer (contract of `POST /v1/feedback`): `201` with `{"reference"}` accepts;
/// 429 and 5xx (503 is the mail transport being down) are transient; every other status refuses.
#[must_use]
pub fn classify(status: u16, retry_after_header: Option<&str>, body: &str, now: i64) -> Outcome {
    match status {
        200 | 201 => serde_json::from_str::<Value>(body)
            .ok()
            .and_then(|v| v.get("reference")?.as_str().map(str::to_owned))
            .filter(|r| !r.is_empty() && r.len() <= 64)
            .map_or(Outcome::Retry { after_secs: None }, |reference| {
                Outcome::Accepted { reference }
            }),
        408 | 429 | 500..=599 => Outcome::Retry {
            after_secs: retry_after(retry_after_header, now),
        },
        other => Outcome::Rejected { status: other },
    }
}

/// Sends the message once. The only network call of the feedback feature; a transport error
/// (offline, timeout, TLS) is a transient [`Outcome::Retry`] and carries no URL or text.
pub async fn post(config: &RelayConfig, message: &Message) -> Outcome {
    let timeout = if message.attachments.is_empty() {
        TIMEOUT
    } else {
        UPLOAD_TIMEOUT
    };
    let Ok(client) = reqwest::Client::builder()
        .timeout(timeout)
        .redirect(reqwest::redirect::Policy::none())
        .user_agent(format!("Gitoodo/{}", crate::version()))
        .build()
    else {
        return Outcome::Retry { after_secs: None };
    };
    let response = client
        .post(config.endpoint())
        .json(&request_body(config, message))
        .send()
        .await;
    let Ok(response) = response else {
        return Outcome::Retry { after_secs: None };
    };
    let status = response.status().as_u16();
    let header = response
        .headers()
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let body = response.text().await.unwrap_or_default();
    classify(status, header.as_deref(), &body, now_secs())
}

/// Delay before the next attempt after `attempts` failed ones: exponential, capped, and never
/// shorter than the relay's `Retry-After`.
#[must_use]
pub fn backoff_secs(attempts: u32, retry_after: Option<i64>) -> i64 {
    let exp = attempts.saturating_sub(1).min(16);
    let own = (BACKOFF_BASE_SECS << exp).min(BACKOFF_CAP_SECS);
    own.max(retry_after.unwrap_or(0))
}

/// Seconds left of the cooldown; 0 when a new send is allowed.
#[must_use]
pub fn cooldown_remaining(last_send: Option<i64>, now: i64) -> i64 {
    last_send.map_or(0, |last| {
        (last + COOLDOWN_SECS - now).clamp(0, COOLDOWN_SECS)
    })
}

/// Where a message stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Status {
    /// Waits in the outbox for the next attempt.
    Pending,
    Delivered {
        reference: String,
    },
    /// Not delivered within 24 hours.
    Expired,
    /// The relay refused it for good.
    Rejected,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Entry {
    message: Message,
    config: RelayConfig,
    created_at: i64,
    attempts: u32,
    next_attempt_at: i64,
    status: Status,
    finished_at: Option<i64>,
}

/// The outbox state as stored: entries plus the time of the last send for the cooldown.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Outbox {
    #[serde(default)]
    last_send: Option<i64>,
    #[serde(default)]
    entries: Vec<Entry>,
}

/// A change of one message's status, for the frontend.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StatusChange {
    pub id: String,
    pub status: Status,
}

impl Outbox {
    #[must_use]
    pub fn cooldown_remaining(&self, now: i64) -> i64 {
        cooldown_remaining(self.last_send, now)
    }

    pub fn mark_sent(&mut self, now: i64) {
        self.last_send = Some(now);
    }

    /// Queues a message whose first attempt failed transiently.
    pub fn enqueue(
        &mut self,
        config: RelayConfig,
        message: Message,
        retry_after: Option<i64>,
        now: i64,
    ) {
        self.entries.retain(|e| e.message.id != message.id);
        self.entries.push(Entry {
            message,
            config,
            created_at: now,
            attempts: 1,
            next_attempt_at: now + backoff_secs(1, retry_after),
            status: Status::Pending,
            finished_at: None,
        });
    }

    #[must_use]
    pub fn status(&self, id: &str) -> Option<&Status> {
        self.entries
            .iter()
            .find(|e| e.message.id == id)
            .map(|e| &e.status)
    }

    /// The screenshots of a message still waiting, so a reopened dialog shows what it carries.
    #[must_use]
    pub fn pending_attachments(&self, id: &str) -> Vec<Attachment> {
        self.entries
            .iter()
            .find(|e| e.message.id == id && e.status == Status::Pending)
            .map(|e| e.message.attachments.clone())
            .unwrap_or_default()
    }

    /// Pending messages whose next attempt is due.
    #[must_use]
    pub fn due(&self, now: i64) -> Vec<(RelayConfig, Message)> {
        self.entries
            .iter()
            .filter(|e| e.status == Status::Pending && e.next_attempt_at <= now)
            .map(|e| (e.config.clone(), e.message.clone()))
            .collect()
    }

    /// Applies the result of one retry. Gives up (expired) when the 24 hours are over.
    pub fn record(&mut self, id: &str, outcome: &Outcome, now: i64) -> Option<StatusChange> {
        let entry = self
            .entries
            .iter_mut()
            .find(|e| e.message.id == id && e.status == Status::Pending)?;
        let status = match outcome {
            Outcome::Accepted { reference } => Status::Delivered {
                reference: reference.clone(),
            },
            Outcome::Rejected { .. } => Status::Rejected,
            Outcome::Retry { after_secs } => {
                entry.attempts = entry.attempts.saturating_add(1);
                entry.next_attempt_at = now + backoff_secs(entry.attempts, *after_secs);
                if now - entry.created_at >= MAX_AGE_SECS {
                    Status::Expired
                } else {
                    return None;
                }
            }
        };
        entry.status = status.clone();
        entry.finished_at = Some(now);
        // A finished message keeps its status, not its screenshots.
        entry.message.attachments.clear();
        Some(StatusChange {
            id: id.to_owned(),
            status,
        })
    }

    /// Gives up pending messages older than 24 hours and drops long-finished entries.
    pub fn expire(&mut self, now: i64) -> Vec<StatusChange> {
        let mut changes = Vec::new();
        for entry in &mut self.entries {
            if entry.status == Status::Pending && now - entry.created_at >= MAX_AGE_SECS {
                entry.status = Status::Expired;
                entry.finished_at = Some(now);
                entry.message.attachments.clear();
                changes.push(StatusChange {
                    id: entry.message.id.clone(),
                    status: Status::Expired,
                });
            }
        }
        self.entries
            .retain(|e| e.finished_at.is_none_or(|at| now - at < KEEP_FINISHED_SECS));
        changes
    }
}

/// What the user is told about a send.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Submit {
    Accepted {
        reference: String,
    },
    /// Waiting in the outbox; not received yet.
    Queued,
    /// The relay refused it for good; the draft stays.
    Rejected,
    /// Too soon after the last send.
    Cooldown {
        wait_secs: i64,
    },
}

/// The outbox with its file; shared by the commands and the retry loop.
pub struct OutboxStore {
    path: PathBuf,
    inner: Mutex<Outbox>,
}

impl OutboxStore {
    /// Loads the outbox; a missing or unreadable file starts empty (the text is the user's own
    /// draft, which the dialog keeps anyway).
    #[must_use]
    pub fn load(dir: &Path) -> Self {
        let path = dir.join(FILE);
        let outbox = std::fs::read(&path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        Self {
            path,
            inner: Mutex::new(outbox),
        }
    }

    fn with<T>(&self, f: impl FnOnce(&mut Outbox) -> T) -> T {
        let mut guard = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        let out = f(&mut guard);
        // A failed save loses only the retry across a restart; the in-memory outbox still works.
        let _saved: Result<(), StoreError> = serde_json::to_vec(&*guard)
            .map_err(StoreError::from)
            .and_then(|bytes| write_atomic(&self.path, &bytes));
        out
    }

    /// Status of a message, `None` when unknown (e.g. pruned).
    #[must_use]
    pub fn status(&self, id: &str) -> Option<Status> {
        self.inner
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .status(id)
            .cloned()
    }

    /// Screenshots of a waiting message (empty when none or not waiting any more).
    #[must_use]
    pub fn pending_attachments(&self, id: &str) -> Vec<Attachment> {
        self.inner
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pending_attachments(id)
    }

    /// Sends a new message: screenshots cleaned of metadata, cooldown, one attempt, then
    /// accepted, queued (with its screenshots) or refused.
    ///
    /// # Errors
    /// [`InvalidMessage`] for a message the relay could never accept (nothing is sent).
    pub async fn submit(
        &self,
        config: &RelayConfig,
        message: Message,
        now: i64,
    ) -> Result<Submit, InvalidMessage> {
        let message = message.with_clean_attachments()?;
        check(config, &message)?;
        let wait = self.with(|o| {
            let wait = o.cooldown_remaining(now);
            if wait == 0 {
                o.mark_sent(now);
            }
            wait
        });
        if wait > 0 {
            return Ok(Submit::Cooldown { wait_secs: wait });
        }
        Ok(match post(config, &message).await {
            Outcome::Accepted { reference } => Submit::Accepted { reference },
            Outcome::Rejected { .. } => Submit::Rejected,
            Outcome::Retry { after_secs } => {
                self.with(|o| o.enqueue(config.clone(), message, after_secs, now));
                Submit::Queued
            }
        })
    }

    /// One pass of the retry loop: gives up what is too old, retries what is due.
    pub async fn tick(&self, now: i64) -> Vec<StatusChange> {
        let mut changes = self.with(|o| o.expire(now));
        let due = self.with(|o| o.due(now));
        for (config, message) in due {
            let outcome = post(&config, &message).await;
            if let Some(change) = self.with(|o| o.record(&message.id, &outcome, now_secs())) {
                changes.push(change);
            }
        }
        changes
    }
}

#[cfg(test)]
mod tests;
