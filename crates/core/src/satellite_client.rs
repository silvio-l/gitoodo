//! SSH bridge to a satellite (spec 7.9): starts `ssh <target> gitoodo satellite --stdio` with the
//! system `ssh` (no own crypto, no stored secrets, `BatchMode` so it never prompts) and speaks the
//! dispatcher protocol of [`crate::dispatcher_rpc`] over the pipe, one JSON object per line.
//!
//! `GITOODO_SSH` replaces the `ssh` program (tests point it at a script that runs
//! `gitoodo satellite --stdio` locally; the arguments are the real ones).

use crate::dispatcher_rpc::{Reply, Request};
use crate::orchestration::dispatch::satellite::{
    BuildCheck, BuildSide, Link, OUTDATED_BUILD, compare_builds, refused_as_unknown, ssh_args,
};
use crate::service_rpc::{MAX_REPLY, MAX_REQUEST, read_message, write_message};
use serde::{Deserialize, Serialize};
use std::process::Stdio;
use std::time::Duration;
use tokio::io::BufReader;
use tokio::process::{Child, ChildStdin, ChildStdout, Command};

/// Time one request/reply exchange may take, including the SSH connect.
#[cfg(not(test))]
const CALL_TIMEOUT: Duration = Duration::from_secs(45);
#[cfg(test)]
const CALL_TIMEOUT: Duration = Duration::from_millis(500);
/// The error of [`Session::call`] when no reply came within [`CALL_TIMEOUT`].
const NO_REPLY_IN_TIME: &str = "satellite did not answer in time";

/// What a satellite reported in its handshake.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct HostFacts {
    pub os: String,
    pub cores: u32,
    pub free_memory_mb: u64,
    pub workers: u32,
    /// Same version, but another build than this one (or one too old to name its build), or on
    /// another system another protocol or source state (#1435): the message names the fix. Requests for running workers still work; a new worker is refused
    /// ([`call_once`]), so an outdated satellite never starts work it may lack the code for.
    pub outdated: Option<String>,
    /// The current build is installed there already; the service takes it up once the workers
    /// running there are done (no action needed).
    pub updating: bool,
    /// The Git commit the satellite was built from; `None` from older satellites.
    pub commit: Option<String>,
    /// It speaks this build's [`crate::dispatcher_rpc::PROTOCOL`]: an outdated satellite may
    /// still restart a worker in the worktree it has ([`spawn_refusal`]).
    pub compatible: bool,
}

/// One SSH connection to a satellite. Dropping it ends the `ssh` process (workers on the
/// satellite keep running).
pub struct Session {
    child: Child,
    reader: BufReader<ChildStdout>,
    writer: ChildStdin,
    /// The last of what `ssh` and the bridge wrote to stderr: names why a connection failed
    /// (#2538).
    stderr: Tail,
}

/// Most of stderr kept for naming a failure; older text is dropped.
const STDERR_TAIL: usize = 4096;

/// The end of a child's stderr, read by its own task so the pipe never fills up.
struct Tail {
    text: std::sync::Arc<std::sync::Mutex<String>>,
    task: Option<tokio::task::JoinHandle<()>>,
}

impl Tail {
    fn read(pipe: Option<tokio::process::ChildStderr>) -> Self {
        let text = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
        let task = pipe.map(|mut pipe| {
            let text = std::sync::Arc::clone(&text);
            tokio::spawn(async move {
                use tokio::io::AsyncReadExt;
                let mut buf = [0u8; 1024];
                while let Ok(n @ 1..) = pipe.read(&mut buf).await {
                    let Ok(mut kept) = text.lock() else { return };
                    kept.push_str(&String::from_utf8_lossy(&buf[..n]));
                    if kept.len() > STDERR_TAIL {
                        let mut cut = kept.len() - STDERR_TAIL;
                        while !kept.is_char_boundary(cut) {
                            cut += 1;
                        }
                        kept.drain(..cut);
                    }
                }
            })
        });
        Self { text, task }
    }

    /// What was written, once the pipe closed (waits up to a second for the rest).
    async fn text(&mut self) -> String {
        if let Some(task) = self.task.take() {
            let _ = tokio::time::timeout(Duration::from_secs(1), task).await;
        }
        self.text.lock().map(|t| t.clone()).unwrap_or_default()
    }
}

/// Read half of a [`Session`]; keeps the `ssh` process alive.
pub struct Reader {
    _child: Child,
    inner: BufReader<ChildStdout>,
}

/// Write half of a [`Session`].
pub struct Writer {
    inner: ChildStdin,
}

impl tokio::io::AsyncRead for Reader {
    fn poll_read(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &mut tokio::io::ReadBuf<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.inner).poll_read(cx, buf)
    }
}

impl tokio::io::AsyncWrite for Writer {
    fn poll_write(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &[u8],
    ) -> std::task::Poll<std::io::Result<usize>> {
        std::pin::Pin::new(&mut self.inner).poll_write(cx, buf)
    }

    fn poll_flush(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.inner).poll_flush(cx)
    }

    fn poll_shutdown(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}

static PROGRAM_OVERRIDE: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// Replaces `ssh` for this process, once (tests of the dispatcher; `GITOODO_SSH` cannot be set
/// from safe code). Later calls are ignored.
pub fn override_ssh_program(program: &str) {
    let _ = PROGRAM_OVERRIDE.set(program.to_owned());
}

fn ssh_program() -> String {
    if let Some(p) = PROGRAM_OVERRIDE.get() {
        return p.clone();
    }
    std::env::var("GITOODO_SSH")
        .ok()
        .filter(|p| !p.trim().is_empty())
        .unwrap_or_else(|| "ssh".to_owned())
}

impl Session {
    /// Splits into independent halves (for streams that read and write at the same time).
    #[must_use]
    pub fn split(self) -> (Reader, Writer) {
        (
            Reader {
                _child: self.child,
                inner: self.reader,
            },
            Writer { inner: self.writer },
        )
    }

    /// Both directions of the connection, for exchanges beyond one request and one reply (a copy
    /// in chunks, `crate::satellite_copy`).
    pub fn io(&mut self) -> (&mut BufReader<ChildStdout>, &mut ChildStdin) {
        (&mut self.reader, &mut self.writer)
    }

    /// The `ssh` exit status once it has ended (waits up to two seconds); `None` while it runs or
    /// after a signal.
    async fn exit_code(&mut self) -> Option<i32> {
        tokio::time::timeout(Duration::from_secs(2), self.child.wait())
            .await
            .ok()?
            .ok()?
            .code()
    }

    /// Starts the bridge, through the last working address when the name does not resolve
    /// ([`crate::last_address::reach`], #2537).
    ///
    /// # Errors
    /// `ssh` cannot be started.
    pub async fn open(link: &Link) -> Result<Self, String> {
        let program = ssh_program();
        let link = crate::last_address::reach(&program, link).await;
        Self::open_with(&program, &link)
    }

    /// Starts the bridge with an explicit program in place of `ssh` (tests, `GITOODO_SSH`).
    ///
    /// # Errors
    /// The program cannot be started.
    pub fn open_with(program: &str, link: &Link) -> Result<Self, String> {
        let mut child = Command::new(program)
            .args(ssh_args(link))
            .envs(link.env())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| format!("cannot start ssh for {}: {e}", link.target))?;
        let writer = child.stdin.take().ok_or("ssh stdin unavailable")?;
        let stdout = child.stdout.take().ok_or("ssh stdout unavailable")?;
        let stderr = Tail::read(child.stderr.take());
        Ok(Self {
            child,
            reader: BufReader::new(stdout),
            writer,
            stderr,
        })
    }

    /// Sends one line.
    ///
    /// # Errors
    /// The pipe is closed.
    pub async fn send<T: Serialize>(&mut self, message: &T) -> Result<(), String> {
        write_message(&mut self.writer, message)
            .await
            .map_err(|e| format!("satellite connection: {e}"))
    }

    /// Reads one line; `None` when the satellite closed the connection.
    ///
    /// # Errors
    /// The line was invalid.
    pub async fn recv<T: for<'de> Deserialize<'de>>(&mut self) -> Result<Option<T>, String> {
        read_message(&mut self.reader, MAX_REPLY)
            .await
            .map_err(|e| format!("satellite connection: {e}"))
    }

    /// One request, one reply.
    ///
    /// # Errors
    /// Timeout, closed connection or an error reply.
    pub async fn call(&mut self, request: &Request) -> Result<Reply, String> {
        debug_assert!(serde_json::to_vec(request).is_ok_and(|v| v.len() < MAX_REQUEST as usize));
        let work = async {
            self.send(request).await?;
            self.recv::<Reply>()
                .await?
                .ok_or_else(|| "satellite closed the connection".to_owned())
        };
        match tokio::time::timeout(CALL_TIMEOUT, work).await {
            Err(_) => Err(NO_REPLY_IN_TIME.into()),
            // An older build refuses what it does not know: that is an outdated build, never
            // the git or copy error the request was about.
            Ok(Ok(Reply::Error { message })) if refused_as_unknown(&message) => Err(format!(
                "satellite: {OUTDATED_BUILD}: the satellite did not understand the request ({message}); update Gitoodo there in Settings → Worker machines"
            )),
            Ok(Ok(Reply::Error { message })) => Err(format!("satellite: {message}")),
            Ok(other) => other,
        }
    }
}

/// Why a handshake failed; the text of each names the fix.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum HelloError {
    /// The `ssh` program could not be started.
    #[error("{0}")]
    Start(String),
    /// The bridge did not come up: `cause` names why (name, network, ssh server, sign-in, or
    /// `gitoodo satellite` there), `message` what to do (#2538).
    #[error("{message}")]
    Unreachable {
        cause: crate::ssh_failure::Cause,
        message: String,
    },
    /// Reached and signed in (`ssh` ended with another status than its own 255), but
    /// `gitoodo satellite` did not start there: a `protocol` state, never "unreachable" (#958;
    /// cause [`crate::ssh_failure::Cause::SatelliteFailed`], #2538).
    #[error("{0}")]
    NotStarted(String),
    /// The satellite answered something other than a hello.
    #[error("{0}")]
    Protocol(String),
    /// Reached, but no `gitoodo` is installed there.
    #[error("{0}")]
    Missing(String),
    /// The satellite runs another version (`remote`).
    #[error("{message}")]
    Mismatch {
        remote: String,
        message: String,
        /// The current build is installed there already and waits for the workers to end.
        updating: bool,
    },
}

/// Connects, waking the machine if possible, compares versions and returns the host facts.
///
/// # Errors
/// Unreachable, a different version (message with the fix and a check command) or a bad answer.
pub async fn hello(link: &Link) -> Result<(Session, HostFacts), String> {
    handshake(&ssh_program(), link)
        .await
        .map_err(|e| e.to_string())
}

/// [`hello`] with an explicit program in place of `ssh` and a typed error.
///
/// # Errors
/// See [`HelloError`].
pub async fn handshake(program: &str, link: &Link) -> Result<(Session, HostFacts), HelloError> {
    handshake_in(
        program,
        link,
        crate::last_address::default_book().as_deref(),
    )
    .await
}

/// [`handshake`] for an explicit manual or desktop wake retry: sends Wake-on-LAN even right after
/// an earlier wake round gave up, while still never overlapping a round that is in flight.
///
/// # Errors
/// See [`HelloError`].
pub async fn handshake_waking(
    program: &str,
    link: &Link,
) -> Result<(Session, HostFacts), HelloError> {
    handshake_in_with(
        program,
        link,
        crate::last_address::default_book().as_deref(),
        true,
    )
    .await
}

/// [`handshake`] with the book of last working addresses at `book` (#2537): a machine whose
/// name does not resolve is reached at its last working address, checked against the name's host
/// key; an address the name resolved to is kept once the machine answered (it signed in).
/// Wake-on-LAN is tried when the machine does not answer and its saved card is on this network.
///
/// # Errors
/// See [`HelloError`].
pub async fn handshake_in(
    program: &str,
    link: &Link,
    book: Option<&std::path::Path>,
) -> Result<(Session, HostFacts), HelloError> {
    handshake_in_with(program, link, book, false).await
}

async fn handshake_in_with(
    program: &str,
    link: &Link,
    book: Option<&std::path::Path>,
    force_wake: bool,
) -> Result<(Session, HostFacts), HelloError> {
    match handshake_attempts(program, link, book).await {
        Err(Failed {
            error,
            asleep: Some(key),
            ..
        }) => wake(program, link, book, &key, error, force_wake).await,
        other => other.map_err(|f| f.error),
    }
}

/// A passive handshake failure and whether Wake-on-LAN is possible from this network.
#[derive(Debug)]
pub struct PassiveFailure {
    pub error: HelloError,
    pub wakeable: bool,
    pub known_address: bool,
}

/// Checks a satellite without sending Wake-on-LAN.
///
/// # Errors
/// See [`PassiveFailure`].
pub async fn handshake_passive(
    program: &str,
    link: &Link,
) -> Result<(Session, HostFacts), PassiveFailure> {
    handshake_passive_in(
        program,
        link,
        crate::last_address::default_book().as_deref(),
    )
    .await
}

async fn handshake_passive_in(
    program: &str,
    link: &Link,
    book: Option<&std::path::Path>,
) -> Result<(Session, HostFacts), PassiveFailure> {
    handshake_attempts(program, link, book)
        .await
        .map_err(|failed| {
            let key = failed.asleep.as_deref();
            PassiveFailure {
                wakeable: key.is_some_and(|key| saved_wake_plan(book, key).is_some()),
                known_address: key.is_some_and(|key| {
                    book.is_some_and(|book| crate::last_address::known(book, key).is_some())
                }),
                error: failed.error,
            }
        })
}

async fn handshake_attempts(
    program: &str,
    link: &Link,
    book: Option<&std::path::Path>,
) -> Result<(Session, HostFacts), Failed> {
    match attempt(program, link, book).await {
        // Right after waking up, the network, the ssh server or the service there is not ready
        // yet: one more try a moment later before naming a cause (#2538). Not after a bridge
        // that hung for the whole call timeout: a second wait would double it for nothing.
        Err(failed) if failed.retry => {
            tokio::time::sleep(RETRY_AFTER).await;
            attempt(program, link, book).await
        }
        other => other,
    }
}

/// Wakes the machine filed under `key` with Wake-on-LAN and tries again, a bounded number of
/// times (#2539). Without a kept MAC address, from another network, or while another round for
/// it runs or did not wake it shortly before, nothing is sent and `error` stays as it is.
async fn wake(
    program: &str,
    link: &Link,
    book: Option<&std::path::Path>,
    key: &str,
    error: HelloError,
    force: bool,
) -> Result<(Session, HostFacts), HelloError> {
    let Some(plan) = saved_wake_plan(book, key) else {
        return Err(error);
    };
    let Some(_round) = crate::wake_on_lan::start_round(key, force) else {
        return Err(error);
    };
    let mac = crate::wake_on_lan::format_mac(plan.mac);
    let mut error = error;
    for round in 1..=WAKE_TRIES {
        match crate::wake_on_lan::send(&plan) {
            Ok(()) => {
                tracing::info!(event = "remote.wake_sent", host = %link.target, mac = %mac, round, "sent Wake-on-LAN, waiting for the machine");
            }
            Err(e) => {
                tracing::warn!(event = "remote.wake_failed", host = %link.target, error = %e, "cannot send Wake-on-LAN");
                return Err(error);
            }
        }
        tokio::time::sleep(WAKE_WAIT).await;
        match attempt(program, link, book).await {
            Ok(opened) => {
                tracing::info!(event = "remote.woken", host = %link.target, round, "the machine woke and answered");
                return Ok(opened);
            }
            Err(failed) => error = failed.error,
        }
    }
    tracing::warn!(event = "remote.wake_gave_up", host = %link.target, mac = %mac, "the machine did not wake");
    Err(with_note(
        error,
        &format!(
            " (sent Wake-on-LAN to {mac} {WAKE_TRIES} times; it did not wake: Wake-on-LAN may be off in its firmware or network settings)"
        ),
    ))
}

/// The plan for waking a machine with its saved card, from this computer's networks now.
fn saved_wake_plan(book: Option<&std::path::Path>, key: &str) -> Option<crate::wake_on_lan::Plan> {
    let nic = crate::last_address::nic(book?, key)?;
    #[cfg(test)]
    if let Some(plan) = tests::WAKE_PLAN.with(|p| p.borrow().clone()) {
        return Some(plan);
    }
    crate::wake_on_lan::plan(Some(&nic), &crate::wake_on_lan::own_networks())
}

/// Adds `note` to the message of an unreachable machine.
fn with_note(error: HelloError, note: &str) -> HelloError {
    match error {
        HelloError::Unreachable { cause, mut message } => {
            message.push_str(note);
            HelloError::Unreachable { cause, message }
        }
        other => other,
    }
}

/// Magic packets sent per wake round, each followed by a connection try after [`WAKE_WAIT`].
const WAKE_TRIES: u32 = 4;
/// Wait after a magic packet before trying the connection: a machine needs a few seconds to
/// wake and join the network.
#[cfg(not(test))]
const WAKE_WAIT: Duration = Duration::from_secs(10);
#[cfg(test)]
const WAKE_WAIT: Duration = Duration::from_millis(20);

/// A failed [`attempt`] and whether a second one may help.
struct Failed {
    error: HelloError,
    retry: bool,
    /// The machine did not answer (asleep or not on the network): the name it is filed under,
    /// to wake it (#2539).
    asleep: Option<String>,
}

impl From<HelloError> for Failed {
    fn from(error: HelloError) -> Self {
        Self {
            error,
            retry: false,
            asleep: None,
        }
    }
}

/// Wait before the second try of a bridge that failed the way a waking machine does.
#[cfg(not(test))]
const RETRY_AFTER: Duration = Duration::from_secs(3);
#[cfg(test)]
const RETRY_AFTER: Duration = Duration::from_millis(50);

/// One try of [`handshake_in`]. The route is decided anew each time: after waking up, the name
/// may resolve again on the second try (#2537).
async fn attempt(
    program: &str,
    link: &Link,
    book: Option<&std::path::Path>,
) -> Result<(Session, HostFacts), Failed> {
    let routed = crate::last_address::route(program, link, book).await;
    let mut session = Session::open_with(program, &routed.link).map_err(HelloError::Start)?;
    let local = env!("CARGO_PKG_VERSION");
    let reply = match session
        .call(&Request::Hello {
            version: local.to_owned(),
        })
        .await
    {
        Ok(reply) => reply,
        // What `ssh` and the bridge said and the exit status name the cause (#958, #1335,
        // #2538): "install" only when the program is missing there.
        Err(error) => {
            let timed_out = error == NO_REPLY_IN_TIME;
            let exit = session.exit_code().await;
            let stderr = session.stderr.text().await;
            let mut cause = crate::ssh_failure::classify(exit, &stderr);
            // At the last working address (#2537), another host key means another computer
            // has that address now, not that this one was set up again: the name not resolving
            // is the cause, and confirming the key found there would be wrong.
            if routed.fallback.is_some() && cause == crate::ssh_failure::Cause::HostKeyChanged {
                cause = crate::ssh_failure::Cause::NameUnresolved;
            }
            // When ssh and the bridge said nothing, the call's own error is what is known.
            let said = if stderr.trim().is_empty() {
                error.clone()
            } else {
                stderr
            };
            let mut message = crate::ssh_failure::message(cause, link, exit, &said);
            if let Some(address) = &routed.fallback {
                message.push_str(&format!(
                    " (its name does not resolve; tried its last working address {address})"
                ));
            }
            let error = match cause {
                crate::ssh_failure::Cause::NotInstalled => HelloError::Missing(message),
                crate::ssh_failure::Cause::SatelliteFailed
                    if exit.is_some_and(|c| c != crate::remote_machine::SSH_FAILED) =>
                {
                    HelloError::NotStarted(message)
                }
                _ => HelloError::Unreachable { cause, message },
            };
            let retry = !timed_out
                && match &error {
                    HelloError::NotStarted(_) => true,
                    HelloError::Unreachable { cause, .. } => cause.retried(),
                    _ => false,
                };
            let asleep = matches!(
                cause,
                crate::ssh_failure::Cause::NoAnswer | crate::ssh_failure::Cause::NameUnresolved
            )
            .then(|| routed.key_name.clone())
            .flatten();
            return Err(Failed {
                error,
                retry,
                asleep,
            });
        }
    };
    // The bridge answered: `ssh` signed in, so the address the name resolved to worked.
    if matches!(reply, Reply::Hello { .. })
        && let Some(learned) = &routed.learned
    {
        learned.keep();
    }
    if let (Reply::Hello { nics, .. }, Some(key)) = (&reply, &routed.key_name) {
        crate::wake_on_lan::reached(key);
        keep_nic(book, key, routed.address, nics);
    }
    let Reply::Hello {
        version,
        os,
        cores,
        free_memory_mb,
        workers,
        build,
        arch,
        installed,
        commit,
        protocol,
        nics: _,
    } = reply
    else {
        return Err(
            HelloError::Protocol("satellite sent an unexpected reply to hello".into()).into(),
        );
    };
    let here = BuildSide {
        version: local,
        build: crate::build_id::reference(),
        os: std::env::consts::OS,
        arch: Some(std::env::consts::ARCH),
        commit: crate::build_id::commit(),
        protocol: Some(crate::dispatcher_rpc::PROTOCOL),
    };
    let there = BuildSide {
        version: &version,
        build: build.as_deref(),
        os: &os,
        arch: arch.as_deref(),
        commit: commit.as_deref(),
        protocol,
    };
    let compatible = protocol == Some(crate::dispatcher_rpc::PROTOCOL);
    let same_platform =
        os == std::env::consts::OS && arch.as_deref().is_none_or(|a| a == std::env::consts::ARCH);
    // Updated already, the service waits for its workers: on this build's system the installed
    // file is this build; on another one it is the build made there for this one (#1465).
    let updating = installed.is_some() && (!same_platform || installed.as_deref() == here.build);
    let outdated = match compare_builds(&here, &there, &link.target) {
        BuildCheck::Current => None,
        BuildCheck::OutdatedBuild(message) => Some(message),
        BuildCheck::OtherVersion(message) => {
            return Err(HelloError::Mismatch {
                remote: version,
                message,
                updating,
            }
            .into());
        }
    };
    Ok((
        session,
        HostFacts {
            os,
            cores,
            free_memory_mb,
            workers,
            updating: updating && outdated.is_some(),
            outdated,
            commit,
            compatible,
        },
    ))
}

/// Keeps the card of `nics` the machine was reached on at `address` (#2539), once it signed in.
/// A failure to write is logged, never fatal.
fn keep_nic(
    book: Option<&std::path::Path>,
    key: &str,
    address: Option<std::net::IpAddr>,
    nics: &[crate::wake_on_lan::Nic],
) {
    let (Some(book), Some(address)) = (book, address) else {
        return;
    };
    let address = address.to_string();
    let Some(nic) = nics.iter().find(|n| n.address == address) else {
        return;
    };
    if let Err(e) = crate::last_address::remember_nic(book, key, nic) {
        tracing::warn!(event = "remote.nic_unsaved", error = %e, "cannot keep the network card for Wake-on-LAN");
    }
}

/// The program used in place of `ssh` (override, `GITOODO_SSH`, else `ssh`).
#[must_use]
pub fn ssh_program_name() -> String {
    ssh_program()
}

/// Opens a connection, checks the version and sends one request. A satellite with an outdated
/// build gets no new worker: [`Request::Spawn`] is refused here with its
/// [`OUTDATED_BUILD`] message (as if the satellite had answered), every other request goes
/// through, so workers already running there are watched, delivered and stopped as usual.
///
/// # Errors
/// See [`hello`] and [`Session::call`].
pub async fn call_once(link: &Link, request: &Request) -> Result<Reply, String> {
    let (mut session, facts) = hello(link).await?;
    if let Some(message) = spawn_refusal(&facts, request) {
        return Err(message);
    }
    session.call(request).await
}

/// The refusal of a new worker on an outdated satellite (pure). A restart in the worktree the
/// satellite has (no `prepare`) goes through when it speaks this protocol (#1463): the dispatcher
/// sends one only after the update there waited too long, so the work goes on with the build it
/// runs.
#[must_use]
pub fn spawn_refusal(facts: &HostFacts, request: &Request) -> Option<String> {
    match (&facts.outdated, request) {
        (Some(_), Request::Spawn { prepare: None, .. }) if facts.compatible => None,
        (Some(message), Request::Spawn { .. }) => Some(format!("satellite: {message}")),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::orchestration::dispatch::fault::FaultKind;

    #[tokio::test]
    async fn sleeping_handshake_stays_passive() {
        let (_dir, book, ssh, link, listener) = passive_wake_fixture("192.0.2.56");
        let result = handshake_passive_in(ssh.to_str().unwrap(), &link, Some(&book)).await;
        assert_no_wake_packet(&listener);
        assert!(matches!(
            result,
            Err(PassiveFailure {
                error: HelloError::Unreachable {
                    cause: crate::ssh_failure::Cause::NoAnswer,
                    ..
                },
                wakeable: true,
                ..
            })
        ));
    }

    #[tokio::test]
    async fn revoking_a_sleeping_machine_sends_no_magic_packet() {
        let name = "192.0.2.57";
        let (_dir, book, ssh, link, listener) = passive_wake_fixture(name);
        crate::last_address::TEST_BOOK.with(|slot| *slot.borrow_mut() = Some(book));
        let result = crate::carry::revoke::deliver_with(ssh.to_str().unwrap(), &link, "main").await;
        crate::last_address::TEST_BOOK.with(|slot| slot.borrow_mut().take());
        crate::wake_on_lan::reached(name);
        assert_no_wake_packet(&listener);
        assert!(result.unwrap_err().contains("Operation timed out"));
    }

    fn passive_wake_fixture(
        name: &str,
    ) -> (
        tempfile::TempDir,
        std::path::PathBuf,
        std::path::PathBuf,
        Link,
        std::net::UdpSocket,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let book = dir.path().join(crate::last_address::FILE);
        let nic = crate::wake_on_lan::Nic {
            address: name.into(),
            prefix: 24,
            mac: "02:00:00:00:00:56".into(),
        };
        crate::last_address::remember_nic(&book, name, &nic).unwrap();
        let listener = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let std::net::SocketAddr::V4(at) = listener.local_addr().unwrap() else {
            panic!("not IPv4");
        };
        WAKE_PLAN.with(|plan| {
            *plan.borrow_mut() = Some(crate::wake_on_lan::Plan {
                mac: [2, 0, 0, 0, 0, 56],
                from: std::net::Ipv4Addr::LOCALHOST,
                to: vec![at],
            });
        });
        #[cfg(unix)]
        let (ssh, _) = sleeper(dir.path(), name, u32::MAX, "[]");
        #[cfg(windows)]
        let ssh = {
            let ssh = dir.path().join("ssh.cmd");
            std::fs::write(
                &ssh,
                format!(
                    "@echo off\r\nif \"%~1\"==\"-G\" (\r\n echo hostname {name}\r\n echo port 22\r\n exit /b 0\r\n)\r\necho ssh: connect to host {name} port 22: Operation timed out 1>&2\r\nexit /b 255\r\n"
                ),
            )
            .unwrap();
            ssh
        };
        let link = Link::key(&format!("me@{name}"));
        #[cfg(windows)]
        let link = link.with_shell(crate::remote_machine::RemoteShell::Cmd);
        (dir, book, ssh, link, listener)
    }

    fn assert_no_wake_packet(listener: &std::net::UdpSocket) {
        WAKE_PLAN.with(|plan| plan.borrow_mut().take());
        assert_eq!(
            listener.recv(&mut [0; 102]).map_err(|error| error.kind()),
            Err(std::io::ErrorKind::WouldBlock),
            "a passive connection sent a packet"
        );
    }

    thread_local! {
        /// Replaces the wake plan from this computer's networks in a test (#2539).
        pub(super) static WAKE_PLAN: std::cell::RefCell<Option<crate::wake_on_lan::Plan>> =
            const { std::cell::RefCell::new(None) };
    }

    /// A fake `ssh` for `name` whose first `asleep` bridges find nothing at the address, then
    /// one that answers the hello naming `nics`; each bridge adds a line to `tries`.
    #[cfg(unix)]
    fn sleeper(
        dir: &std::path::Path,
        name: &str,
        asleep: u32,
        nics: &str,
    ) -> (std::path::PathBuf, std::path::PathBuf) {
        use std::os::unix::fs::PermissionsExt;
        let ssh = dir.join("ssh");
        let tries = dir.join("tries");
        std::fs::write(
            &ssh,
            format!(
                "#!/bin/sh\n[ \"$1\" = -G ] && {{ printf 'hostname {name}\\nport 22\\n'; exit 0; }}\necho try >> '{tries}'\n[ $(wc -l < '{tries}') -le {asleep} ] && {{ echo 'ssh: connect to host {name} port 22: Operation timed out' >&2; exit 255; }}\nread -r line\necho '{{\"reply\":\"hello\",\"version\":\"{version}\",\"os\":\"x\",\"cores\":1,\"free_memory_mb\":1,\"workers\":0,\"nics\":{nics}}}'\n",
                tries = tries.display(),
                version = env!("CARGO_PKG_VERSION"),
            ),
        )
        .unwrap();
        std::fs::set_permissions(&ssh, std::fs::Permissions::from_mode(0o755)).unwrap();
        (ssh, tries)
    }

    #[cfg(unix)]
    fn tries(file: &std::path::Path) -> usize {
        std::fs::read_to_string(file).map_or(0, |t| t.lines().count())
    }

    /// #2539: the card the machine was reached on is kept after the sign-in.
    #[cfg(unix)]
    #[tokio::test]
    async fn the_card_it_was_reached_on_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let (ssh, _) = sleeper(
            dir.path(),
            "127.0.0.1",
            0,
            r#"[{"address":"10.9.9.9","prefix":24,"mac":"02:00:00:00:00:09"},{"address":"127.0.0.1","prefix":8,"mac":"02:00:00:00:00:01"}]"#,
        );
        let book = dir.path().join(crate::last_address::FILE);
        handshake_in(
            ssh.to_str().unwrap(),
            &Link::key("me@127.0.0.1"),
            Some(&book),
        )
        .await
        .map(drop)
        .unwrap();
        let nic = crate::last_address::nic(&book, "127.0.0.1").expect("kept");
        assert_eq!(nic.mac, "02:00:00:00:00:01");
        assert_eq!(nic.prefix, 8);
    }

    /// #2539: without a kept MAC address no packet goes out, the tries stay the usual two and
    /// the cause's message stays as it is.
    #[cfg(unix)]
    #[tokio::test]
    async fn without_a_mac_nothing_is_woken() {
        let dir = tempfile::tempdir().unwrap();
        let (ssh, tried) = sleeper(dir.path(), "192.0.2.8", 99, "[]");
        let book = dir.path().join(crate::last_address::FILE);
        WAKE_PLAN.with(|p| {
            *p.borrow_mut() = Some(crate::wake_on_lan::Plan {
                mac: [2, 0, 0, 0, 0, 8],
                from: std::net::Ipv4Addr::LOCALHOST,
                to: vec![],
            });
        });
        let Err(HelloError::Unreachable { cause, message }) = handshake_in(
            ssh.to_str().unwrap(),
            &Link::key("me@192.0.2.8"),
            Some(&book),
        )
        .await
        .map(drop) else {
            panic!("not unreachable");
        };
        assert_eq!(cause, crate::ssh_failure::Cause::NoAnswer);
        assert!(!message.contains("Wake-on-LAN"), "{message}");
        assert_eq!(tries(&tried), 2);
    }

    /// #2539: a sleeping machine whose card is kept gets the magic packet and is tried again
    /// until it answers.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_sleeping_machine_is_woken_and_answers() {
        let dir = tempfile::tempdir().unwrap();
        let (ssh, tried) = sleeper(dir.path(), "192.0.2.9", 3, "[]");
        let book = dir.path().join(crate::last_address::FILE);
        let nic = crate::wake_on_lan::Nic {
            address: "192.0.2.9".into(),
            prefix: 24,
            mac: "02:00:00:00:00:09".into(),
        };
        crate::last_address::remember_nic(&book, "192.0.2.9", &nic).unwrap();
        let listener = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        listener
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let std::net::SocketAddr::V4(at) = listener.local_addr().unwrap() else {
            panic!("not IPv4");
        };
        WAKE_PLAN.with(|p| {
            *p.borrow_mut() = Some(crate::wake_on_lan::Plan {
                mac: [2, 0, 0, 0, 0, 9],
                from: std::net::Ipv4Addr::LOCALHOST,
                to: vec![at],
            });
        });
        handshake_in(
            ssh.to_str().unwrap(),
            &Link::key("me@192.0.2.9"),
            Some(&book),
        )
        .await
        .map(drop)
        .expect("woken");
        assert_eq!(
            tries(&tried),
            4,
            "two tries, then one per packet until it answered"
        );
        let mut got = [0_u8; 200];
        let n = listener.recv(&mut got).unwrap();
        assert_eq!(
            got[..n],
            crate::wake_on_lan::magic_packet([2, 0, 0, 0, 0, 9])
        );
    }

    /// #2539: a machine that does not wake gets a bounded number of packets, and the message
    /// says so.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_machine_that_does_not_wake_is_given_up() {
        let dir = tempfile::tempdir().unwrap();
        let (ssh, tried) = sleeper(dir.path(), "192.0.2.10", 99, "[]");
        let book = dir.path().join(crate::last_address::FILE);
        let nic = crate::wake_on_lan::Nic {
            address: "192.0.2.10".into(),
            prefix: 24,
            mac: "02:00:00:00:00:10".into(),
        };
        crate::last_address::remember_nic(&book, "192.0.2.10", &nic).unwrap();
        WAKE_PLAN.with(|p| {
            *p.borrow_mut() = Some(crate::wake_on_lan::Plan {
                mac: [2, 0, 0, 0, 0, 10],
                from: std::net::Ipv4Addr::LOCALHOST,
                to: vec![std::net::SocketAddrV4::new(
                    std::net::Ipv4Addr::LOCALHOST,
                    9,
                )],
            });
        });
        let link = Link::key("me@192.0.2.10");
        let Err(HelloError::Unreachable { message, .. }) =
            handshake_in(ssh.to_str().unwrap(), &link, Some(&book))
                .await
                .map(drop)
        else {
            panic!("not unreachable");
        };
        assert!(
            message.contains("sent Wake-on-LAN to 02:00:00:00:00:0a"),
            "{message}"
        );
        assert_eq!(tries(&tried), 2 + WAKE_TRIES as usize);
        // The next check right after sends no second round.
        let _ = handshake_in(ssh.to_str().unwrap(), &link, Some(&book)).await;
        assert_eq!(tries(&tried), 4 + WAKE_TRIES as usize);
        // An explicit wake retry sends a fresh Wake-on-LAN round immediately.
        let _ = handshake_in_with(ssh.to_str().unwrap(), &link, Some(&book), true).await;
        assert_eq!(tries(&tried), 6 + 2 * WAKE_TRIES as usize);
        crate::wake_on_lan::reached("192.0.2.10");
    }

    fn facts(outdated: Option<&str>) -> HostFacts {
        HostFacts {
            os: "macos".into(),
            cores: 8,
            free_memory_mb: 1024,
            workers: 1,
            outdated: outdated.map(str::to_owned),
            updating: false,
            commit: None,
            compatible: false,
        }
    }

    fn spawn() -> Request {
        Request::Spawn {
            issue: "a/o/r#1".into(),
            worker: "gitoodo-1".into(),
            program: "claude".into(),
            args: vec![],
            cwd: "~/w".into(),
            env: vec![],
            assignment: None,
            prepare: None,
            agent: None,
            run_id: None,
            sub_agents: None,
            owner: None,
            resume: None,
        }
    }

    /// An outdated satellite gets no new worker (its old code may lack what the start needs), and
    /// the refusal reads as an outdated build, never as the git or copy error it would have made.
    /// Running workers stay reachable: every other request goes through.
    #[test]
    fn an_outdated_satellite_refuses_only_new_workers() {
        let stale = facts(Some(
            "outdated build: mbs runs another build of gitoodo 0.1.0",
        ));
        let refusal = spawn_refusal(&stale, &spawn()).unwrap();
        assert!(refusal.starts_with("satellite: outdated build"));
        assert_eq!(FaultKind::of(&refusal), FaultKind::Outdated);
        for request in [
            Request::List,
            Request::Report,
            Request::Kill {
                issue: "a/o/r#1".into(),
            },
        ] {
            assert_eq!(spawn_refusal(&stale, &request), None, "{request:?}");
        }
        assert_eq!(spawn_refusal(&facts(None), &spawn()), None);
    }

    /// #1463: an outdated satellite that speaks this protocol may restart a worker in the
    /// worktree it has; a new worker (with `prepare`) is still refused, and an older protocol
    /// refuses both.
    #[test]
    fn a_compatible_outdated_satellite_restarts_in_place() {
        let mut stale = facts(Some("outdated build: mbs runs another build"));
        assert!(spawn_refusal(&stale, &spawn()).is_some(), "older protocol");
        stale.compatible = true;
        assert_eq!(spawn_refusal(&stale, &spawn()), None);
        let Request::Spawn {
            issue,
            worker,
            program,
            args,
            cwd,
            env,
            agent,
            run_id,
            sub_agents,
            owner,
            resume,
            ..
        } = spawn()
        else {
            unreachable!()
        };
        let fresh = Request::Spawn {
            issue,
            worker,
            program,
            args,
            cwd,
            env,
            assignment: None,
            prepare: Some(crate::dispatcher_rpc::Prepare {
                clone: "~/c".into(),
                base: "dev".into(),
                branch: "gitoodo/1".into(),
                origin: None,
                synced: true,
            }),
            agent,
            run_id,
            sub_agents,
            owner,
            resume,
        };
        assert!(
            spawn_refusal(&stale, &fresh).is_some(),
            "a new worker waits"
        );
    }

    /// #1335: `ssh` itself failing (status 255) names the port it tried and a check command with
    /// that port, and does not guess at a missing installation.
    #[cfg(unix)]
    #[tokio::test]
    async fn an_unreached_machine_names_its_port_in_the_check() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let ssh = dir.path().join("ssh");
        std::fs::write(&ssh, "#!/bin/sh\nexit 255\n").unwrap();
        std::fs::set_permissions(&ssh, std::fs::Permissions::from_mode(0o755)).unwrap();
        let mut link = Link::key("127.0.0.1");
        link.port = Some(1);
        let Err(HelloError::Unreachable { message, .. }) =
            handshake(ssh.to_str().unwrap(), &link).await.map(|_| ())
        else {
            panic!("not unreachable");
        };
        assert!(message.contains("port 1"), "{message}");
        assert!(
            message.contains("ssh -p 1 127.0.0.1 gitoodo --version"),
            "{message}"
        );
        assert!(!message.contains("installed"), "{message}");
    }

    /// #958, #2538: a reached machine whose `gitoodo satellite` exits with status 1 is tried once
    /// more (it may just have woken up), then reported as not started, not unreachable, and
    /// without "install".
    #[cfg(unix)]
    #[tokio::test]
    async fn a_bridge_that_does_not_start_is_tried_again_and_not_unreachable() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let ssh = dir.path().join("ssh");
        let tries = dir.path().join("tries");
        std::fs::write(
            &ssh,
            format!(
                "#!/bin/sh\n[ \"$1\" = -G ] && exit 1\necho x >> '{}'\necho 'gitoodo satellite: boom' >&2\nexit 1\n",
                tries.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&ssh, std::fs::Permissions::from_mode(0o755)).unwrap();
        let link = Link::key("me@box");
        let Err(HelloError::NotStarted(message)) =
            handshake(ssh.to_str().unwrap(), &link).await.map(|_| ())
        else {
            panic!("not reported as not started");
        };
        assert!(message.contains("did not start"), "{message}");
        assert!(message.contains("exit status 1"), "{message}");
        assert!(!message.contains("install"), "{message}");
        assert_eq!(std::fs::read_to_string(&tries).unwrap().lines().count(), 2);
    }

    /// #2538: a bridge that hangs for the whole call timeout is not tried a second time (that
    /// would double the wait), and the message names the call's own error.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_hanging_bridge_is_not_tried_twice_and_names_the_timeout() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let ssh = dir.path().join("ssh");
        let tries = dir.path().join("tries");
        std::fs::write(
            &ssh,
            format!(
                "#!/bin/sh\n[ \"$1\" = -G ] && exit 1\necho x >> '{}'\nexec sleep 5\n",
                tries.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&ssh, std::fs::Permissions::from_mode(0o755)).unwrap();
        let link = Link::key("me@box");
        let error = handshake(ssh.to_str().unwrap(), &link)
            .await
            .map(|_| ())
            .unwrap_err();
        assert!(error.to_string().contains(NO_REPLY_IN_TIME), "{error}");
        assert_eq!(std::fs::read_to_string(&tries).unwrap().lines().count(), 1);
    }

    /// #2537: the address a name resolved to is kept only once the machine answered, i.e. `ssh`
    /// signed in; a refused or failed connection keeps nothing.
    #[cfg(unix)]
    #[tokio::test]
    async fn the_address_is_kept_only_after_the_sign_in() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let ssh = dir.path().join("ssh");
        let refuse = dir.path().join("refuse");
        std::fs::write(
            &ssh,
            format!(
                "#!/bin/sh\n[ \"$1\" = -G ] && {{ printf 'hostname localhost\\nport 22\\n'; exit 0; }}\n[ -e '{}' ] && exit 255\nread -r line\necho '{{\"reply\":\"hello\",\"version\":\"{}\",\"os\":\"x\",\"cores\":1,\"free_memory_mb\":1,\"workers\":0}}'\n",
                refuse.display(),
                env!("CARGO_PKG_VERSION")
            ),
        )
        .unwrap();
        std::fs::set_permissions(&ssh, std::fs::Permissions::from_mode(0o755)).unwrap();
        let book = dir.path().join(crate::last_address::FILE);
        let link = Link::key("me@localhost");
        std::fs::write(&refuse, "").unwrap();
        let refused = handshake_in(ssh.to_str().unwrap(), &link, Some(&book)).await;
        assert!(matches!(refused, Err(HelloError::Unreachable { .. })));
        assert_eq!(crate::last_address::known(&book, "localhost"), None);
        std::fs::remove_file(&refuse).unwrap();
        let _ = handshake_in(ssh.to_str().unwrap(), &link, Some(&book)).await;
        let kept = crate::last_address::known(&book, "localhost").expect("kept after sign-in");
        assert!(
            kept.parse::<std::net::IpAddr>().unwrap().is_loopback(),
            "{kept}"
        );
    }

    /// #2537: when the kept address shows another host key, another computer has it now: the
    /// cause is the name that does not resolve, never "confirm its new key", and the message
    /// names the address that was tried.
    #[cfg(unix)]
    #[tokio::test]
    async fn another_key_at_the_last_address_is_not_a_changed_key() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let ssh = dir.path().join("ssh");
        std::fs::write(
            &ssh,
            "#!/bin/sh\n[ \"$1\" = -G ] && { printf 'hostname gitoodo-worker.invalid\\nport 22\\n'; exit 0; }\necho 'Host key verification failed.' >&2\nexit 255\n",
        )
        .unwrap();
        std::fs::set_permissions(&ssh, std::fs::Permissions::from_mode(0o755)).unwrap();
        let book = dir.path().join(crate::last_address::FILE);
        crate::last_address::remember(
            &book,
            "gitoodo-worker.invalid",
            "192.0.2.7".parse().unwrap(),
        )
        .unwrap();
        let link = Link::key("me@gitoodo-worker.invalid");
        let Err(HelloError::Unreachable { cause, message }) =
            handshake_in(ssh.to_str().unwrap(), &link, Some(&book))
                .await
                .map(|_| ())
        else {
            panic!("not reported as unreachable");
        };
        assert_eq!(cause, crate::ssh_failure::Cause::NameUnresolved);
        assert!(
            message.contains("last working address 192.0.2.7"),
            "{message}"
        );
        assert!(!message.contains("confirm"), "{message}");
    }
}
