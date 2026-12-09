//! Local protocol between `gitoodo`, the app and the classifier daemon: one JSON request line, one JSON reply
//! line, over a Unix socket (mode 0600 in a 0700 folder) or a per-user named pipe. No TCP.

use crate::orchestration::read_model::ReadModel;
use crate::queue::Picture;
use serde::{Deserialize, Serialize};
use std::path::Path;
use time::OffsetDateTime;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};

/// Longest request line the daemon reads; anything longer is refused.
pub const MAX_REQUEST: u64 = 64 * 1024;
/// Longest reply line the client reads.
pub const MAX_REPLY: u64 = 32 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum Request {
    Next {
        worker: String,
        host: String,
        repo: Option<String>,
        account_id: Option<String>,
        /// Operating system of `host`; issues with a different `os:` label are skipped.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        os: Option<String>,
        /// Commands `host` lacks (`machine_tools`); issues whose `tool:` labels name one are
        /// skipped. Daemons from before the field ignore it.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        lacks: Vec<String>,
        /// Sent by `gitoodo next` on the command line, not by the dispatcher: refused for a
        /// repository whose autopilot is on, which works that queue itself (#953).
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        cli: bool,
    },
    Done {
        worker: String,
        lease: String,
        result: String,
        /// Sent by `gitoodo done`: a lease in a repository whose autopilot is on is not completed
        /// from the command line (#953).
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        cli: bool,
    },
    Ping,
    Status,
    /// The classifier's read model (spec 6): repositories, readiness, scores, leases. Waits for
    /// the first poll after a start unless `immediate`: then the daemon answers at once with what
    /// it has, and `polled_at` is `None` while the first poll still runs. Daemons from before the
    /// field ignore it and wait.
    ReadModel {
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        immediate: bool,
    },
    /// The read model for placing work: like a plain [`Request::ReadModel`], but right after a
    /// start, before the first poll finished, the daemon answers at once with the model of its
    /// last poll before the restart (kept in the state folder), with `polled_at` `None`. The
    /// dispatcher's first round then does not wait the minutes a first poll over many repos takes;
    /// every assignment still reads its issue fresh from the forge. Without a kept model it waits
    /// like a plain request. Daemons from before the request refuse it (the caller falls back).
    DispatchModel,
    /// Store the digest of the current waking lines (`status --ack`).
    Ack,
    /// Poll now instead of after the wait, e.g. once the user granted keychain access: an
    /// account that needed approval is read again at once.
    Poll,
    /// How far the running poll is ([`PassProgress`]): the start dialog counts the repositories
    /// of the first look through the issues against the real total. Daemons from before the
    /// request refuse it (the app then shows only the running time).
    Pass,
    /// When the classifier polled last, how long that took and when it polls next
    /// ([`PollTimes`]). Daemons from before the request refuse it (the app then shows no countdown).
    PollTimes,
    /// Set `needs-human` or `stalled` on an issue and drop its `in-progress` status. The
    /// dispatcher and `gitoodo ask` use this instead of writing labels themselves (spec 8.3).
    Flag {
        account_id: String,
        repo: String,
        issue: u64,
        flag: Flag,
    },
}

/// A label the classifier sets on request of the dispatcher.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Flag {
    NeedsHuman,
    Stalled,
    /// Not a label to set: removes `in-progress` only, so the issue returns to the queue
    /// (pause, repo switched off; #568).
    Release,
    /// Not a label to set: an orphaned issue (`in-progress`, no worker anywhere, #868) goes back
    /// into the queue, `in-progress` for `ready` ([`crate::orchestration::orphans::reset`]).
    Requeue,
    /// Not a label to set: an issue that is `stalled` only because its machine could not start a
    /// worker (#982) goes back into the queue, `stalled` for `ready`, with a short note
    /// ([`crate::orchestration::recovery::restore`]).
    Restore,
    /// Not a label to set: a `stalled` issue whose cause no longer holds
    /// ([`crate::stall::resolved`]) goes back into the queue like [`Self::Restore`], with its own
    /// note ([`crate::orchestration::recovery::Note::Resolved`]).
    Resolved,
    /// Not a label to set: the resolver got a stuck issue moving again
    /// (`docs/orchestrator/resolver.md`): `stalled` goes, `ready` comes. The dispatcher posted the
    /// resolver's note before ([`crate::resolver::note`]).
    Unstall,
    /// Moves an open issue currently `in-progress` to `in-review` once its worker opened a pull
    /// request and exited into the checks/review/merge wait (#2415).
    InReview,
    /// Moves an open issue currently `in-review` back to `in-progress` when a restarted worker
    /// actually starts to fix failed checks or review feedback (#2415).
    InProgress,
}

impl Flag {
    /// Canonical label name.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::NeedsHuman => "needs-human",
            Self::Stalled => "stalled",
            Self::Release | Self::Requeue => "in-progress",
            Self::Restore | Self::Resolved | Self::Unstall => "stalled",
            Self::InReview => "in-review",
            Self::InProgress => "in-progress",
        }
    }
}

/// The classifier's poll clock ([`Request::PollTimes`]): what the app needs to say when the
/// next sync comes and when a change the user just made takes effect. A change on the forge
/// reaches the dispatcher with the end of the first poll that started after it; the dispatcher's
/// push round reads that model within [`PUSH_ROUND_SECS`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PollTimes {
    /// Start of the poll that runs now; `None` between two polls.
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub running_since: Option<OffsetDateTime>,
    /// End of the last finished poll; `None` before the first.
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub polled_at: Option<OffsetDateTime>,
    /// How long the last finished poll took, in milliseconds.
    #[serde(default)]
    pub last_took_ms: Option<u64>,
    /// When the next poll starts by itself; `None` while one runs.
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub next_at: Option<OffsetDateTime>,
    /// A poll was asked for ([`Request::Poll`]) and starts right after the current one.
    #[serde(default)]
    pub requested: bool,
}

/// How often the dispatcher's push round reads the classifier's model (seconds).
pub const PUSH_ROUND_SECS: u64 = 5;

impl PollTimes {
    /// A poll starts at `now`: the request it served is spent.
    pub fn start(&mut self, now: OffsetDateTime) {
        self.running_since = Some(now);
        self.next_at = None;
        self.requested = false;
    }

    /// The running poll ended at `now`; the next starts after `wait` unless asked for earlier.
    pub fn finish(&mut self, now: OffsetDateTime, wait: std::time::Duration) {
        if let Some(start) = self.running_since.take() {
            let took = (now - start).whole_milliseconds().max(0);
            self.last_took_ms = Some(u64::try_from(took).unwrap_or(u64::MAX));
        }
        self.polled_at = Some(now);
        self.next_at = Some(now + wait);
    }

    /// A poll was asked for: between polls it starts at once, during one right after it.
    pub fn request(&mut self, now: OffsetDateTime) {
        if self.running_since.is_some() {
            self.requested = true;
        } else {
            self.next_at = Some(now);
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatusReply {
    pub picture: Picture,
    /// Waking lines differ from the acknowledged digest, or an unsorted issue is open.
    pub changed: bool,
    pub digest: String,
    /// End of the last complete poll; `None` while the first poll runs.
    #[serde(with = "time::serde::rfc3339::option")]
    pub polled_at: Option<OffsetDateTime>,
    /// Accounts the last poll could not read (account id and error text, never a token).
    pub errors: Vec<String>,
    /// Where the daemon takes tokens from (`gitoodo doctor`); empty from an older daemon.
    #[serde(default)]
    pub secret_backend: String,
    /// Accounts whose token the daemon could not read without keychain approval in the last
    /// poll (account ids only, never a token). Cleared by the first poll that reads them; the
    /// daemon re-checks every cycle, so approving needs no restart (#521).
    #[serde(default)]
    pub approvals_needed: Vec<String>,
}

/// How far one poll of the classifier is (#1421). The total is fixed by what the poll plans to
/// read: each account adds the repositories it will read as soon as it listed them, so the total
/// is known once no account is left to list (`unlisted == 0`). `read` counts only repositories
/// whose read finished, and never passes the total. After the last repository the poll still
/// stores its picture (`finishing`): no count tells that part, so it has its own phase.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PassProgress {
    /// A poll runs.
    #[serde(default)]
    pub running: bool,
    /// Accounts of this poll whose repositories are not listed yet.
    #[serde(default)]
    pub unlisted: u32,
    /// Repositories this poll reads, of the accounts listed so far.
    #[serde(default)]
    pub planned: u32,
    /// Of those: read.
    #[serde(default)]
    pub read: u32,
    /// Every repository is read; the poll stores what it found.
    #[serde(default)]
    pub finishing: bool,
}

impl PassProgress {
    /// A poll over `accounts` accounts begins.
    #[must_use]
    pub fn begin(accounts: usize) -> Self {
        Self {
            running: true,
            unlisted: u32::try_from(accounts).unwrap_or(u32::MAX),
            ..Self::default()
        }
    }

    /// An account listed its repositories: `repos` of them are read in this poll.
    pub fn listed(&mut self, repos: usize) {
        self.unlisted = self.unlisted.saturating_sub(1);
        self.planned = self
            .planned
            .saturating_add(u32::try_from(repos).unwrap_or(u32::MAX));
    }

    /// An account is left out of this poll (no token, refused, failed before its list).
    pub fn skipped(&mut self) {
        self.unlisted = self.unlisted.saturating_sub(1);
    }

    /// `repos` repositories are read. A repository the plan did not count (added while the
    /// poll ran) raises the total with it, so the count never claims more than is done.
    pub fn read(&mut self, repos: usize) {
        let repos = u32::try_from(repos).unwrap_or(u32::MAX);
        self.read = self.read.saturating_add(repos);
        if self.unlisted == 0 && self.read > self.planned {
            self.planned = self.read;
        }
    }

    /// Every account is through; the poll stores its picture.
    pub fn finish_reads(&mut self) {
        self.unlisted = 0;
        self.finishing = true;
    }

    /// The poll ended.
    pub fn end(&mut self) {
        *self = Self::default();
    }

    /// Repositories this poll reads; `None` while an account is not listed yet.
    #[must_use]
    pub const fn total(&self) -> Option<u32> {
        if self.unlisted == 0 {
            Some(self.planned)
        } else {
            None
        }
    }
}

/// Deserialized by hand ([`Reply::deserialize`]): serde's derive for an internally tagged enum
/// buffers the body and then cannot read JSON map keys back as numbers, so one number-keyed map
/// anywhere in the read model made every reply unreadable.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "reply", rename_all = "snake_case")]
pub enum Reply {
    Assignment {
        assignment: Option<Box<crate::orchestration::Assignment>>,
    },
    Completed {
        lease: crate::orchestration::Lease,
    },
    Rejected {
        code: String,
        message: String,
    },
    Pong {
        version: String,
        /// The classifier's own Full Disk Access (macOS direct build); absent elsewhere and
        /// from older daemons.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        full_disk_access: Option<crate::full_disk_access::FullDiskAccess>,
    },
    Status(StatusReply),
    ReadModel(Box<ReadModel>),
    Acked {
        digest: String,
    },
    Flagged,
    /// The classifier polls as soon as the current poll (if any) finished.
    PollScheduled,
    Pass(PassProgress),
    PollTimes(PollTimes),
    Error {
        message: String,
    },
}

impl<'de> Deserialize<'de> for Reply {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        use serde::de::Error;
        use serde_json::Value;

        fn body<T, E>(value: Value) -> Result<T, E>
        where
            T: serde::de::DeserializeOwned,
            E: Error,
        {
            serde_json::from_value(value).map_err(E::custom)
        }

        #[derive(Deserialize)]
        struct AssignmentBody {
            assignment: Option<Box<crate::orchestration::Assignment>>,
        }
        #[derive(Deserialize)]
        struct CompletedBody {
            lease: crate::orchestration::Lease,
        }
        #[derive(Deserialize)]
        struct RejectedBody {
            code: String,
            message: String,
        }
        #[derive(Deserialize)]
        struct PongBody {
            version: String,
            #[serde(default)]
            full_disk_access: Option<crate::full_disk_access::FullDiskAccess>,
        }
        #[derive(Deserialize)]
        struct AckedBody {
            digest: String,
        }
        #[derive(Deserialize)]
        struct ErrorBody {
            message: String,
        }

        const VARIANTS: &[&str] = &[
            "assignment",
            "completed",
            "rejected",
            "pong",
            "status",
            "read_model",
            "acked",
            "flagged",
            "poll_scheduled",
            "pass",
            "poll_times",
            "error",
        ];

        let mut value = Value::deserialize(deserializer)?;
        let tag = match value.as_object_mut().and_then(|map| map.remove("reply")) {
            Some(Value::String(tag)) => tag,
            Some(_) => return Err(D::Error::custom("`reply` is not a string")),
            None => return Err(D::Error::missing_field("reply")),
        };
        Ok(match tag.as_str() {
            "assignment" => {
                let b: AssignmentBody = body(value)?;
                Self::Assignment {
                    assignment: b.assignment,
                }
            }
            "completed" => {
                let b: CompletedBody = body(value)?;
                Self::Completed { lease: b.lease }
            }
            "rejected" => {
                let b: RejectedBody = body(value)?;
                Self::Rejected {
                    code: b.code,
                    message: b.message,
                }
            }
            "pong" => {
                let b: PongBody = body(value)?;
                Self::Pong {
                    version: b.version,
                    full_disk_access: b.full_disk_access,
                }
            }
            "status" => Self::Status(body(value)?),
            "read_model" => Self::ReadModel(body(value)?),
            "acked" => {
                let b: AckedBody = body(value)?;
                Self::Acked { digest: b.digest }
            }
            "flagged" => Self::Flagged,
            "poll_scheduled" => Self::PollScheduled,
            "pass" => Self::Pass(body(value)?),
            "poll_times" => Self::PollTimes(body(value)?),
            "error" => {
                let b: ErrorBody = body(value)?;
                Self::Error { message: b.message }
            }
            other => return Err(D::Error::unknown_variant(other, VARIANTS)),
        })
    }
}

/// Reads one line of at most `limit` bytes; `None` at end of stream.
///
/// # Errors
/// I/O failure, a line over the limit or invalid JSON.
pub async fn read_message<T, R>(reader: &mut BufReader<R>, limit: u64) -> std::io::Result<Option<T>>
where
    T: for<'de> Deserialize<'de>,
    R: AsyncRead + Unpin,
{
    read_stream_message(reader, &mut Vec::new(), limit).await
}

/// Reads a streamed message. Keep the same buffer when a select branch drops the read
/// future: bytes read so far remain there and count towards the line limit.
/// # Errors
/// I/O failure, a line over the limit or invalid JSON.
pub async fn read_stream_message<T, R>(
    reader: &mut BufReader<R>,
    line: &mut Vec<u8>,
    limit: u64,
) -> std::io::Result<Option<T>>
where
    T: for<'de> Deserialize<'de>,
    R: AsyncRead + Unpin,
{
    reader
        .take(limit.saturating_sub(line.len() as u64))
        .read_until(b'\n', line)
        .await?;
    if line.is_empty() {
        return Ok(None);
    }
    if line.last() != Some(&b'\n') {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "message too long or not terminated",
        ));
    }
    let message = serde_json::from_slice(line)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e));
    line.clear();
    message.map(Some)
}

/// Writes `message` as one JSON line.
///
/// # Errors
/// I/O failure.
pub async fn write_message<T, W>(writer: &mut W, message: &T) -> std::io::Result<()>
where
    T: Serialize,
    W: AsyncWrite + Unpin,
{
    let mut line = serde_json::to_vec(message).map_err(std::io::Error::other)?;
    line.push(b'\n');
    writer.write_all(&line).await?;
    writer.flush().await
}

/// Why the classifier could not answer.
#[derive(Debug)]
pub enum ClientError {
    /// Nothing listens on the socket / pipe (classifier not installed or not running).
    Unreachable(std::io::Error),
    /// Connected, but the exchange failed; [`ClientError::is_busy`] when it did not end in time.
    Protocol(std::io::Error),
}

impl ClientError {
    /// The classifier took the connection but did not answer in time: it is busy, not broken.
    #[must_use]
    pub fn is_busy(&self) -> bool {
        matches!(self, Self::Protocol(e) if e.kind() == std::io::ErrorKind::TimedOut)
    }
}

impl std::fmt::Display for ClientError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unreachable(e) => write!(f, "classifier not reachable: {e}"),
            Self::Protocol(e) => write!(f, "classifier protocol: {e}"),
        }
    }
}

/// The classifier requests of one part of the work (#2317), counted by [`counted`]: how many
/// and how long they took together.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Calls {
    pub calls: u64,
    pub ms: u64,
}

#[derive(Default)]
struct CallPart {
    calls: std::sync::atomic::AtomicU64,
    ms: std::sync::atomic::AtomicU64,
}

impl CallPart {
    fn calls(&self) -> Calls {
        use std::sync::atomic::Ordering::Relaxed;
        Calls {
            calls: self.calls.load(Relaxed),
            ms: self.ms.load(Relaxed),
        }
    }
}

tokio::task_local! {
    static CALLS: std::sync::Arc<CallPart>;
}

/// Runs `future` and counts the classifier requests it sends ([`request_at`]); a nested
/// [`counted`] keeps its requests to itself.
pub async fn counted<F: std::future::Future>(future: F) -> (F::Output, Calls) {
    let part = std::sync::Arc::new(CallPart::default());
    let output = CALLS.scope(part.clone(), future).await;
    (output, part.calls())
}

/// What the innermost [`counted`] around the caller has counted so far; `None` outside one.
#[must_use]
pub fn calls_so_far() -> Option<Calls> {
    CALLS.try_with(|part| part.calls()).ok()
}

/// Sends `request` to the classifier listening at `socket`.
///
/// # Errors
/// See [`ClientError`].
pub async fn request_at(socket: &Path, request: &Request) -> Result<Reply, ClientError> {
    let started = std::time::Instant::now();
    let reply = request_once(socket, request).await;
    let _ = CALLS.try_with(|part| {
        use std::sync::atomic::Ordering::Relaxed;
        part.calls.fetch_add(1, Relaxed);
        part.ms.fetch_add(
            u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
            Relaxed,
        );
    });
    reply
}

async fn request_once(socket: &Path, request: &Request) -> Result<Reply, ClientError> {
    #[cfg(unix)]
    let stream = tokio::net::UnixStream::connect(socket)
        .await
        .map_err(ClientError::Unreachable)?;
    #[cfg(windows)]
    let stream = tokio::net::windows::named_pipe::ClientOptions::new()
        .open(socket)
        .map_err(ClientError::Unreachable)?;
    let (read, mut write) = tokio::io::split(stream);
    write_message(&mut write, request)
        .await
        .map_err(ClientError::Protocol)?;
    let mut reader = BufReader::new(read);
    read_message(&mut reader, MAX_REPLY)
        .await
        .map_err(ClientError::Protocol)?
        .ok_or_else(|| {
            ClientError::Protocol(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                "classifier closed the connection without a reply",
            ))
        })
}

/// Bounded retries with doubling waits for an idempotent request (#848): `attempts` tries at
/// most, each limited to `attempt_limit`, all of them together to `budget`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Retry {
    pub attempts: u32,
    /// Wait before the second attempt; doubles after each further failure.
    pub first_wait: std::time::Duration,
    pub attempt_limit: std::time::Duration,
    pub budget: std::time::Duration,
}

impl Retry {
    /// The `needs-human` flag of `gitoodo ask`: four tries (waits 1, 2, 4 s) within 15 s, inside
    /// the worker broker's 110 s and the satellite's 60 s for a whole question.
    pub const FLAG: Self = Self {
        attempts: 4,
        first_wait: std::time::Duration::from_secs(1),
        attempt_limit: std::time::Duration::from_secs(2),
        budget: std::time::Duration::from_secs(15),
    };
}

/// Whether the service explicitly declined the request permanently.
#[must_use]
pub fn final_rejection(reply: &Reply) -> bool {
    matches!(reply, Reply::Rejected { code, .. } if !matches!(code.as_str(), "forge_unavailable" | "outbox_full"))
}

/// Whether another try may succeed: the classifier was not reachable (restarting), closed the
/// connection, timed out, or the forge behind it was unavailable (5xx, rate limit, network). A
/// refusal (wrong lease, unknown repo, bad request) is final.
#[must_use]
pub fn transient(result: &Result<Reply, ClientError>) -> bool {
    use std::io::ErrorKind;
    match result {
        Ok(reply @ Reply::Rejected { .. }) => !final_rejection(reply),
        Ok(_) => false,
        Err(ClientError::Unreachable(_)) => true,
        Err(ClientError::Protocol(e)) => matches!(
            e.kind(),
            ErrorKind::UnexpectedEof
                | ErrorKind::ConnectionReset
                | ErrorKind::ConnectionAborted
                | ErrorKind::BrokenPipe
                | ErrorKind::TimedOut
        ),
    }
}

/// [`request_at`] retried on [`transient`] failures as `retry` allows. Only for idempotent
/// requests: an attempt that timed out or lost its connection may still have taken effect.
/// Returns the last result and the number of attempts made.
pub async fn request_retrying(
    socket: &Path,
    request: &Request,
    retry: Retry,
) -> (Result<Reply, ClientError>, u32) {
    let started = tokio::time::Instant::now();
    let mut wait = retry.first_wait;
    let mut attempt = 0;
    loop {
        attempt += 1;
        let left = retry.budget.saturating_sub(started.elapsed());
        let limit = retry.attempt_limit.min(left);
        let result = match tokio::time::timeout(limit, request_at(socket, request)).await {
            Ok(result) => result,
            Err(_) => Err(ClientError::Protocol(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                format!(
                    "the classifier did not answer within {} s",
                    limit.as_secs_f32()
                ),
            ))),
        };
        let out_of_time = started.elapsed() + wait >= retry.budget;
        if !transient(&result) || attempt >= retry.attempts || out_of_time {
            return (result, attempt);
        }
        tokio::time::sleep(wait).await;
        wait = wait.saturating_mul(2);
    }
}

/// Socket (or pipe) of this user's classifier, honouring the state-dir override.
///
/// # Errors
/// The platform folders cannot be determined.
pub fn socket() -> Result<std::path::PathBuf, ClientError> {
    crate::paths::socket_path()
        .map_err(|e| ClientError::Unreachable(std::io::Error::other(e.to_string())))
}

/// Asks the running classifier for its version.
///
/// # Errors
/// See [`ClientError`]; an unexpected reply is a protocol error.
pub async fn ping() -> Result<String, ClientError> {
    match request_at(&socket()?, &Request::Ping).await? {
        Reply::Pong { version, .. } => Ok(version),
        other => Err(unexpected(&other)),
    }
}

/// The running classifier's own Full Disk Access; `None` when it reports none.
///
/// # Errors
/// See [`ClientError`]; an unexpected reply is a protocol error.
pub async fn full_disk_access()
-> Result<Option<crate::full_disk_access::FullDiskAccess>, ClientError> {
    match request_at(&socket()?, &Request::Ping).await? {
        Reply::Pong {
            full_disk_access, ..
        } => Ok(full_disk_access),
        other => Err(unexpected(&other)),
    }
}

/// Asks the running classifier to poll now (after a keychain grant, #337).
///
/// # Errors
/// See [`ClientError`]; an unexpected reply (an older classifier) is a protocol error.
pub async fn poll_now() -> Result<(), ClientError> {
    match request_at(&socket()?, &Request::Poll).await? {
        Reply::PollScheduled => Ok(()),
        other => Err(unexpected(&other)),
    }
}

/// How far the classifier's running poll is ([`Request::Pass`]).
///
/// # Errors
/// See [`ClientError`]; an older classifier refuses the request (a protocol error).
pub async fn pass_progress() -> Result<PassProgress, ClientError> {
    match request_at(&socket()?, &Request::Pass).await? {
        Reply::Pass(pass) => Ok(pass),
        other => Err(unexpected(&other)),
    }
}

/// Asks the running classifier for its poll clock ([`PollTimes`]).
///
/// # Errors
/// See [`ClientError`]; an older classifier that refuses the request is a protocol error.
pub async fn poll_times() -> Result<PollTimes, ClientError> {
    match request_at(&socket()?, &Request::PollTimes).await? {
        Reply::PollTimes(times) => Ok(times),
        other => Err(unexpected(&other)),
    }
}

/// Fetches the classifier's read model, waiting for its first poll after a start.
///
/// # Errors
/// See [`ClientError`]; an unexpected reply is a protocol error.
pub async fn read_model() -> Result<ReadModel, ClientError> {
    match request_at(&socket()?, &Request::ReadModel { immediate: false }).await? {
        Reply::ReadModel(model) => Ok(*model),
        other => Err(unexpected(&other)),
    }
}

/// The read model for the dispatcher's placement ([`Request::DispatchModel`]): the kept model of
/// the last poll right after a classifier start, the current one after that. An older daemon that
/// does not know the request gets a plain [`read_model`] request instead.
///
/// # Errors
/// See [`ClientError`]; an unexpected reply is a protocol error.
pub async fn dispatch_model() -> Result<ReadModel, ClientError> {
    match request_at(&socket()?, &Request::DispatchModel).await? {
        Reply::ReadModel(model) => Ok(*model),
        Reply::Error { .. } => read_model().await,
        other => Err(unexpected(&other)),
    }
}

/// How long the app waits for the read model before it reports the classifier as busy.
pub const READ_MODEL_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15);

/// The read model for a view that must not hang: the daemon answers at once, also during its first
/// poll (then `polled_at` is `None`); an older daemon that waits for the poll, or one that does not
/// answer, ends after [`READ_MODEL_TIMEOUT`] as busy ([`ClientError::is_busy`]).
///
/// # Errors
/// See [`ClientError`].
pub async fn read_model_now() -> Result<ReadModel, ClientError> {
    read_model_within(&socket()?, READ_MODEL_TIMEOUT).await
}

/// [`read_model_now`] against `socket`, giving up after `limit`.
///
/// # Errors
/// See [`ClientError`].
pub async fn read_model_within(
    socket: &Path,
    limit: std::time::Duration,
) -> Result<ReadModel, ClientError> {
    let request = Request::ReadModel { immediate: true };
    match tokio::time::timeout(limit, request_at(socket, &request)).await {
        Ok(reply) => match reply? {
            Reply::ReadModel(model) => Ok(*model),
            other => Err(unexpected(&other)),
        },
        Err(_) => Err(ClientError::Protocol(std::io::Error::new(
            std::io::ErrorKind::TimedOut,
            format!(
                "the classifier did not answer within {} s (busy)",
                limit.as_secs_f32()
            ),
        ))),
    }
}

/// File name of the `gitoodo` CLI on this platform.
pub const CLI_NAME: &str = if cfg!(windows) {
    "gitoodo.exe"
} else {
    "gitoodo"
};

/// The `gitoodo` CLI that runs the classifier: first next to the calling binary (bundled sidecar,
/// or `target/<profile>` in development), then on `PATH`. `None` when neither has it.
#[must_use]
pub fn find_cli(
    beside: Option<&Path>,
    path_var: Option<&std::ffi::OsStr>,
) -> Option<std::path::PathBuf> {
    let beside = beside.map(|dir| dir.join(CLI_NAME));
    let on_path = path_var
        .into_iter()
        .flat_map(std::env::split_paths)
        .map(|dir| dir.join(CLI_NAME));
    beside.into_iter().chain(on_path).find(|c| c.is_file())
}

/// Set by the app on the classifier and dispatcher it starts itself: its process id. The child
/// stops once that process is gone (quit, crash, update), so the app leaves no orphan (#600), and
/// an app-started classifier hands over to a registered service (#593).
pub const PARENT_ENV: &str = "GITOODO_PARENT_PID";

/// Set by the service definitions (launchd, systemd): the process runs under a service manager.
/// A classifier service whose lock is held waits for it instead of exiting, so the manager does
/// not restart it in a loop (#593).
pub const SERVICE_ENV: &str = "GITOODO_SERVICE";

/// The argument the Windows scheduled task passes instead of [`SERVICE_ENV`] (Task Scheduler
/// cannot set environment variables): `gitoodo classifier --service`.
pub const SERVICE_FLAG: &str = "--service";

static SERVICE_MODE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Records that this process was started with [`SERVICE_FLAG`].
pub fn mark_service_manager() {
    SERVICE_MODE.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// Whether a service manager runs this process: [`SERVICE_ENV`] is set (launchd, systemd) or the
/// process was started with [`SERVICE_FLAG`] (Windows scheduled task).
#[must_use]
pub fn under_service_manager() -> bool {
    SERVICE_MODE.load(std::sync::atomic::Ordering::Relaxed)
        || std::env::var_os(SERVICE_ENV).is_some()
}

/// The parent process id an app-started child watches, from [`PARENT_ENV`]; `None` when unset,
/// invalid, or 0/1 (no real parent to watch).
#[must_use]
pub fn watched_parent(value: Option<&str>) -> Option<u32> {
    value?.trim().parse().ok().filter(|pid| *pid > 1)
}

/// Whether the child lost the app that started it: its parent process is no longer `watched`
/// (on Unix an orphan is re-parented, usually to launchd/init).
#[must_use]
pub const fn parent_gone(watched: u32, current_parent: u32) -> bool {
    watched != current_parent
}

/// Which app a child watches, decided once at its start (#600): the app named in [`PARENT_ENV`]
/// while that is still the parent, and also when that app is gone already (it quit or crashed
/// while the child was starting; the child was re-parented and stops at the first check instead
/// of running on as an orphan). A child already re-parented to init/launchd (pid 1) is an orphan
/// too, even while the quit app still shows as alive (a zombie its own parent has not reaped yet).
/// `None` for a grandchild that only inherited the variable from a child of the still running
/// app.
#[must_use]
pub const fn parent_to_watch(
    watched: u32,
    current_parent: u32,
    watched_alive: bool,
) -> Option<u32> {
    if !parent_gone(watched, current_parent) || !watched_alive || current_parent == 1 {
        Some(watched)
    } else {
        None
    }
}

/// Starts `cli classifier` detached from the caller (no inherited stdin/stdout, own process
/// group on Unix). It carries [`PARENT_ENV`] and stops with the app (#600). The classifier itself
/// refuses to run twice. It logs to `classifier.jsonl` itself; stderr (bootstrap errors, a crash
/// before logging starts) goes to the capped [`stderr_log`].
///
/// # Errors
/// The process could not be spawned.
pub fn spawn_classifier(cli: &Path) -> std::io::Result<()> {
    spawn_detached(cli, "classifier", stderr_log("classifier"))
}

/// Starts `gitoodo dispatcher` detached; it logs to `dispatcher.jsonl` itself, stderr goes to the
/// capped [`stderr_log`]. Callers check the control socket afterwards.
///
/// # Errors
/// The process could not be spawned.
pub fn spawn_dispatcher(cli: &Path) -> std::io::Result<()> {
    spawn_detached(cli, "dispatcher", stderr_log("dispatcher"))
}

/// `<log dir>/<service>.stderr.log` for appending, emptied first once it passed its cap; the
/// budget cleanup keeps it bounded afterwards. `null` when the folder is not writable: a service
/// must start even then.
#[must_use]
pub fn stderr_log(service: &str) -> std::process::Stdio {
    stderr_log_file(service).map_or_else(std::process::Stdio::null, Into::into)
}

/// `<log dir>/<service>.stderr.log` opened for appending (emptied first once it passed its cap);
/// `None` when the folder is not writable. A Windows scheduled-task service points its own
/// standard error here, as launchd's `StandardErrorPath` does on macOS.
#[must_use]
pub fn stderr_log_file(service: &str) -> Option<std::fs::File> {
    use crate::logging::budget;
    let dir = crate::paths::log_dir().ok()?;
    let path = dir.join(format!("{service}{}", budget::STDERR_SUFFIX));
    budget::truncate_if_over(&path, budget::STDERR_CAP_BYTES);
    std::fs::create_dir_all(&dir)
        .and_then(|()| {
            std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&path)
        })
        .ok()
}

fn spawn_detached(cli: &Path, command: &str, stderr: std::process::Stdio) -> std::io::Result<()> {
    let mut child = std::process::Command::new(cli);
    child
        .arg(command)
        .env(PARENT_ENV, std::process::id().to_string())
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(stderr);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        child.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW
        child.creation_flags(0x0000_0008 | 0x0000_0200 | 0x0800_0000);
    }
    child.spawn().map(drop)
}

/// Waits until the classifier answers a ping, polling every `step` for at most `limit`.
pub async fn wait_until_reachable(limit: std::time::Duration, step: std::time::Duration) -> bool {
    let start = std::time::Instant::now();
    loop {
        if ping().await.is_ok() {
            return true;
        }
        if start.elapsed() >= limit {
            return false;
        }
        tokio::time::sleep(step).await;
    }
}

fn unexpected(reply: &Reply) -> ClientError {
    let text = match reply {
        Reply::Error { message } | Reply::Rejected { message, .. } => message.clone(),
        _ => "unexpected reply".to_owned(),
    };
    ClientError::Protocol(std::io::Error::other(text))
}

#[cfg(test)]
mod tests {
    /// #1421: a pass over N repositories says N from the first count on, and `read` goes 0..N.
    #[test]
    fn a_pass_counts_against_its_planned_total() {
        use super::PassProgress;
        let mut pass = PassProgress::begin(2);
        assert!(pass.running);
        assert_eq!(pass.total(), None, "an account is not listed yet");
        pass.listed(3);
        assert_eq!(pass.total(), None);
        pass.listed(2);
        assert_eq!(pass.total(), Some(5));
        let mut seen = vec![pass.read];
        for _ in 0..5 {
            pass.read(1);
            seen.push(pass.read);
            assert_eq!(
                pass.total(),
                Some(5),
                "the total stays while the reads go on"
            );
            assert!(!pass.finishing);
        }
        assert_eq!(seen, vec![0, 1, 2, 3, 4, 5]);
        pass.finish_reads();
        assert!(pass.finishing);
        pass.end();
        assert_eq!(pass, PassProgress::default());
    }

    /// A failed account leaves the plan; a repository found mid-pass raises the total, never
    /// beyond what is planned before that.
    #[test]
    fn a_pass_adjusts_its_total_without_matching_it_to_the_reads() {
        use super::PassProgress;
        let mut pass = PassProgress::begin(2);
        pass.listed(4);
        pass.read(1);
        assert_eq!(pass.total(), None);
        pass.skipped();
        assert_eq!(pass.total(), Some(4));
        assert_eq!(pass.read, 1);
        pass.read(4);
        assert_eq!((pass.read, pass.total()), (5, Some(5)));
        let json = serde_json::to_string(&super::Reply::Pass(pass.clone())).expect("json");
        let back: super::Reply = serde_json::from_str(&json).expect("back");
        assert_eq!(back, super::Reply::Pass(pass));
        let old: super::PassProgress = serde_json::from_str("{}").expect("tolerant");
        assert_eq!(old, PassProgress::default());
    }

    use super::PollTimes;
    use std::time::Duration;
    use time::macros::datetime;

    #[test]
    fn the_poll_clock_follows_start_end_and_requests() {
        let mut clock = PollTimes::default();
        clock.start(datetime!(2026-11-20 10:00:00 UTC));
        assert_eq!(clock.next_at, None);
        clock.request(datetime!(2026-11-20 10:00:10 UTC));
        assert!(clock.requested, "a request during a poll waits for its end");
        clock.finish(datetime!(2026-11-20 10:00:40 UTC), Duration::from_secs(60));
        assert_eq!(clock.last_took_ms, Some(40_000));
        assert_eq!(clock.polled_at, Some(datetime!(2026-11-20 10:00:40 UTC)));
        assert_eq!(clock.next_at, Some(datetime!(2026-11-20 10:01:40 UTC)));
        clock.request(datetime!(2026-11-20 10:00:50 UTC));
        assert_eq!(
            clock.next_at,
            Some(datetime!(2026-11-20 10:00:50 UTC)),
            "between polls at once"
        );
        clock.start(datetime!(2026-11-20 10:00:50 UTC));
        assert!(!clock.requested);
        assert_eq!(
            clock.running_since,
            Some(datetime!(2026-11-20 10:00:50 UTC))
        );
    }

    #[test]
    fn poll_times_round_trip_and_tolerate_missing_fields() {
        let times: PollTimes = serde_json::from_str("{}").unwrap();
        assert_eq!(times, PollTimes::default());
        let reply = super::Reply::PollTimes(PollTimes {
            last_took_ms: Some(1200),
            ..PollTimes::default()
        });
        let text = serde_json::to_string(&reply).unwrap();
        assert!(text.contains("\"reply\":\"poll_times\""), "{text}");
        assert_eq!(serde_json::from_str::<super::Reply>(&text).unwrap(), reply);
    }

    use super::*;

    #[test]
    fn app_started_children_watch_their_parent() {
        assert_eq!(watched_parent(Some(" 4242 ")), Some(4242));
        assert_eq!(watched_parent(Some("1")), None, "launchd/init is no app");
        assert_eq!(watched_parent(Some("x")), None);
        assert_eq!(watched_parent(None), None);
        assert!(!parent_gone(4242, 4242));
        assert!(parent_gone(4242, 1), "re-parented: the app is gone");
        assert_eq!(parent_to_watch(4242, 4242, true), Some(4242));
        assert_eq!(
            parent_to_watch(4242, 1, false),
            Some(4242),
            "the app quit while the child started: watch it and stop"
        );
        assert_eq!(
            parent_to_watch(4242, 1, true),
            Some(4242),
            "orphaned while the quit app is still an unreaped zombie: watch it and stop"
        );
        assert_eq!(
            parent_to_watch(4242, 777, true),
            None,
            "a grandchild of the running app watches nothing"
        );
    }

    #[test]
    fn requests_are_tagged_json() {
        assert_eq!(
            serde_json::to_string(&Request::Status).unwrap(),
            r#"{"cmd":"status"}"#
        );
        assert_eq!(
            serde_json::from_str::<Request>(r#"{"cmd":"ack"}"#).unwrap(),
            Request::Ack
        );
        assert!(serde_json::from_str::<Request>(r#"{"cmd":"shutdown"}"#).is_err());
        // The plain read model request stays as it was; `immediate` only goes out when set.
        assert_eq!(
            serde_json::to_string(&Request::ReadModel { immediate: false }).unwrap(),
            r#"{"cmd":"read_model"}"#
        );
        assert_eq!(
            serde_json::from_str::<Request>(r#"{"cmd":"read_model"}"#).unwrap(),
            Request::ReadModel { immediate: false }
        );
        assert_eq!(
            serde_json::to_string(&Request::ReadModel { immediate: true }).unwrap(),
            r#"{"cmd":"read_model","immediate":true}"#
        );
        let flag = Request::Flag {
            account_id: "a".into(),
            repo: "o/n".into(),
            issue: 7,
            flag: Flag::NeedsHuman,
        };
        assert_eq!(
            serde_json::to_string(&flag).unwrap(),
            r#"{"cmd":"flag","account_id":"a","repo":"o/n","issue":7,"flag":"needs-human"}"#
        );
        for (variant, expected) in [
            (Flag::InReview, "in-review"),
            (Flag::InProgress, "in-progress"),
        ] {
            let req = Request::Flag {
                account_id: "a".into(),
                repo: "o/n".into(),
                issue: 7,
                flag: variant,
            };
            let encoded = serde_json::to_string(&req).unwrap();
            assert_eq!(
                encoded,
                format!(
                    r#"{{"cmd":"flag","account_id":"a","repo":"o/n","issue":7,"flag":"{expected}"}}"#
                )
            );
            assert_eq!(serde_json::from_str::<Request>(&encoded).unwrap(), req);
            assert_eq!(variant.label(), expected);
        }
    }

    #[test]
    fn cli_is_found_beside_the_app_before_path() {
        let beside = tempfile::tempdir().unwrap();
        let on_path = tempfile::tempdir().unwrap();
        assert_eq!(find_cli(Some(beside.path()), None), None);
        std::fs::write(on_path.path().join(CLI_NAME), b"").unwrap();
        let path_var = std::env::join_paths([on_path.path()]).unwrap();
        assert_eq!(
            find_cli(Some(beside.path()), Some(&path_var)),
            Some(on_path.path().join(CLI_NAME))
        );
        std::fs::write(beside.path().join(CLI_NAME), b"").unwrap();
        assert_eq!(
            find_cli(Some(beside.path()), Some(&path_var)),
            Some(beside.path().join(CLI_NAME))
        );
    }

    #[tokio::test]
    async fn messages_round_trip_and_long_lines_are_refused() {
        let mut buf = Vec::new();
        let reply = Reply::Acked { digest: "d".into() };
        write_message(&mut buf, &reply).await.unwrap();
        let mut reader = BufReader::new(buf.as_slice());
        let back: Option<Reply> = read_message(&mut reader, MAX_REPLY).await.unwrap();
        assert_eq!(back, Some(reply));
        let back: Option<Reply> = read_message(&mut reader, MAX_REPLY).await.unwrap();
        assert_eq!(back, None);

        let long = format!("{{\"cmd\":\"{}\"}}\n", "x".repeat(100));
        let mut reader = BufReader::new(long.as_bytes());
        let err = read_message::<Request, _>(&mut reader, 32)
            .await
            .unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);
    }

    #[tokio::test]
    async fn streamed_file_frame_survives_output_interrupting_a_partial_read() {
        use crate::dispatcher_rpc::{Frame, INPUT_CHUNK, file_frames};
        let frame = file_frames("screen.png", &vec![7; INPUT_CHUNK], false)
            .next()
            .unwrap();
        let mut encoded = Vec::new();
        write_message(&mut encoded, &frame).await.unwrap();
        let (mut writer, reader) = tokio::io::duplex(MAX_REQUEST as usize);
        let mut reader = BufReader::new(reader);
        let mut line = Vec::new();
        let (first, rest) = encoded.split_at(9000);
        writer.write_all(first).await.unwrap();
        assert!(
            tokio::time::timeout(
                std::time::Duration::from_millis(10),
                read_stream_message::<Frame, _>(&mut reader, &mut line, MAX_REQUEST),
            )
            .await
            .is_err()
        );
        writer.write_all(rest).await.unwrap();
        assert_eq!(
            read_stream_message(&mut reader, &mut line, MAX_REQUEST)
                .await
                .unwrap(),
            Some(frame)
        );
    }

    /// A daemon from before `immediate` (unit `read_model`) still understands the request.
    #[test]
    fn an_older_daemon_reads_an_immediate_request() {
        #[derive(Debug, PartialEq, Deserialize)]
        #[serde(tag = "cmd", rename_all = "snake_case")]
        enum Old {
            ReadModel,
        }
        let line = serde_json::to_string(&Request::ReadModel { immediate: true }).unwrap();
        assert_eq!(serde_json::from_str::<Old>(&line).unwrap(), Old::ReadModel);
    }

    /// A daemon that takes the connection but does not answer (busy with a long first poll) ends
    /// as busy after the limit instead of keeping the view waiting.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_silent_daemon_ends_as_busy() {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("d.sock");
        let listener = tokio::net::UnixListener::bind(&socket).unwrap();
        let held = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            tokio::time::sleep(std::time::Duration::from_secs(5)).await;
            drop(stream);
        });
        let err = read_model_within(&socket, std::time::Duration::from_millis(100))
            .await
            .unwrap_err();
        assert!(err.is_busy(), "{err}");
        held.abort();

        let missing = dir.path().join("none.sock");
        let err = read_model_within(&missing, std::time::Duration::from_millis(100))
            .await
            .unwrap_err();
        assert!(matches!(err, ClientError::Unreachable(_)));
        assert!(!err.is_busy());
    }

    #[cfg(unix)]
    fn quick(attempts: u32) -> Retry {
        Retry {
            attempts,
            first_wait: std::time::Duration::from_millis(5),
            attempt_limit: std::time::Duration::from_millis(300),
            budget: std::time::Duration::from_secs(5),
        }
    }

    #[cfg(unix)]
    fn needs_human() -> Request {
        Request::Flag {
            account_id: "a".into(),
            repo: "o/r".into(),
            issue: 7,
            flag: Flag::NeedsHuman,
        }
    }

    /// A mock classifier that answers connection `n` (from 0) with `script(n)`: `None` closes it
    /// without a reply, `Some(None)` holds it silent, `Some(Some(reply))` answers. It checks that
    /// every attempt repeats the same request and counts the connections.
    #[cfg(unix)]
    fn mock_classifier(
        socket: &Path,
        script: impl Fn(u32) -> Option<Option<Reply>> + Send + 'static,
    ) -> std::sync::Arc<std::sync::atomic::AtomicU32> {
        use std::sync::atomic::Ordering;
        let listener = tokio::net::UnixListener::bind(socket).unwrap();
        let seen = std::sync::Arc::new(std::sync::atomic::AtomicU32::new(0));
        let count = seen.clone();
        tokio::spawn(async move {
            loop {
                let (stream, _) = listener.accept().await.unwrap();
                let n = count.fetch_add(1, Ordering::SeqCst);
                let (read, mut write) = tokio::io::split(stream);
                let mut reader = BufReader::new(read);
                let request: Request = read_message(&mut reader, MAX_REQUEST)
                    .await
                    .unwrap()
                    .unwrap();
                assert_eq!(request, needs_human());
                match script(n) {
                    None => {}
                    Some(None) => {
                        tokio::spawn(async move {
                            tokio::time::sleep(std::time::Duration::from_secs(5)).await;
                            drop((reader, write));
                        });
                    }
                    Some(Some(reply)) => write_message(&mut write, &reply).await.unwrap(),
                }
            }
        });
        seen
    }

    /// #848: the classifier closed the connection without a reply (or did not answer in time);
    /// the flag request is sent again and the next answer counts.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_dropped_or_silent_flag_request_is_retried() {
        use std::sync::atomic::Ordering;
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("c.sock");
        let seen = mock_classifier(&socket, |n| match n {
            0 => None,
            1 => Some(None),
            2 => Some(Some(Reply::Rejected {
                code: "forge_unavailable".into(),
                message: "server error (502)".into(),
            })),
            _ => Some(Some(Reply::Flagged)),
        });
        let (result, attempts) = request_retrying(&socket, &needs_human(), quick(4)).await;
        assert!(matches!(result, Ok(Reply::Flagged)), "{result:?}");
        assert_eq!(attempts, 4);
        assert_eq!(seen.load(Ordering::SeqCst), 4);
    }

    /// A refusal is final; a classifier that keeps failing ends after the attempts with the last
    /// error.
    #[cfg(unix)]
    #[tokio::test]
    async fn refusals_are_final_and_retries_are_bounded() {
        use std::sync::atomic::Ordering;
        let dir = tempfile::tempdir().unwrap();
        let refused = dir.path().join("r.sock");
        let seen = mock_classifier(&refused, |_| {
            Some(Some(Reply::Rejected {
                code: "forge_error".into(),
                message: "rejected by the server (422)".into(),
            }))
        });
        let (result, attempts) = request_retrying(&refused, &needs_human(), quick(4)).await;
        assert!(matches!(result, Ok(Reply::Rejected { .. })));
        assert_eq!((attempts, seen.load(Ordering::SeqCst)), (1, 1));

        let closing = dir.path().join("x.sock");
        let seen = mock_classifier(&closing, |_| None);
        let (result, attempts) = request_retrying(&closing, &needs_human(), quick(3)).await;
        let err = result.unwrap_err();
        assert_eq!(
            err.to_string(),
            "classifier protocol: classifier closed the connection without a reply"
        );
        assert_eq!((attempts, seen.load(Ordering::SeqCst)), (3, 3));

        let missing = dir.path().join("none.sock");
        let (result, attempts) = request_retrying(&missing, &needs_human(), quick(2)).await;
        assert!(matches!(result, Err(ClientError::Unreachable(_))));
        assert_eq!(attempts, 2);
    }

    #[test]
    fn only_transient_failures_count_as_transient() {
        let eof = std::io::Error::new(std::io::ErrorKind::UnexpectedEof, "closed");
        assert!(transient(&Err(ClientError::Protocol(eof))));
        let bad = std::io::Error::new(std::io::ErrorKind::InvalidData, "bad json");
        assert!(!transient(&Err(ClientError::Protocol(bad))));
        assert!(!transient(&Ok(Reply::Flagged)));
        assert!(!transient(&Ok(Reply::Error {
            message: "bad request".into()
        })));
    }
}
