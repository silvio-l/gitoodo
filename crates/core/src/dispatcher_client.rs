//! Client side of the dispatcher's control channel (Unix socket, Windows named pipe), used by the
//! app's live terminal (#306). [`list_workers`] asks for the running workers, [`status`] for the
//! Claude usage behind the status bar (#307); [`attach`] turns a connection into a stream of
//! [`Event`]s (the size and the current screen first, then live output) and takes keystrokes and
//! size changes back. Dropping every [`AttachInput`] detaches: the dispatcher sees the end of the
//! input side, closes the stream, and the event stream ends with [`Event::Closed`]. The worker
//! keeps running.

use crate::dispatcher_rpc::{
    DispatcherStatus, Frame, Reply, Request, WorkerInfo, decode_hex, input_frames,
};
use crate::service_rpc::{ClientError, MAX_REPLY, read_message, write_message};
use serde::Deserialize;
use std::path::Path;
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt as _, BufReader};
use tokio::sync::mpsc;

/// What an attached viewer receives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// Terminal bytes (the first carry the current screen).
    Output(Vec<u8>),
    /// The worker terminal's size in cells (columns, rows); read-only viewers draw at it.
    Size(u16, u16),
    /// The worker ended; nothing follows.
    Exit(Option<u32>),
    /// The dispatcher refused the attach (no running worker for the issue); nothing follows.
    Refused(String),
    /// The connection ended without an exit (detached, dispatcher stopped or protocol error).
    Closed,
}

/// The first line of an attach stream is a frame, or an error reply instead of the stream.
#[derive(Deserialize)]
#[serde(untagged)]
enum Line {
    Frame(Frame),
    /// Boxed: a status reply is far larger than a frame.
    Reply(Box<Reply>),
}

/// The connection to the dispatcher: a Unix socket or a Windows named pipe.
#[cfg(unix)]
pub type Stream = tokio::net::UnixStream;
/// The connection to the dispatcher: a Unix socket or a Windows named pipe.
#[cfg(windows)]
pub type Stream = tokio::net::windows::named_pipe::NamedPipeClient;

/// Opens the control channel at `socket` (a socket path, or `\\.\pipe\...` on Windows).
///
/// # Errors
/// Nothing listens there, or this user may not open it.
#[cfg(unix)]
pub async fn connect(socket: &Path) -> std::io::Result<Stream> {
    tokio::net::UnixStream::connect(socket).await
}

/// Opens the control channel at `socket` (a socket path, or `\\.\pipe\...` on Windows).
///
/// # Errors
/// Nothing listens there, or this user may not open it.
#[cfg(windows)]
pub async fn connect(socket: &Path) -> std::io::Result<Stream> {
    use tokio::net::windows::named_pipe::ClientOptions;
    /// `ERROR_PIPE_BUSY`: every instance is serving a client; the server opens the next one
    /// within moments.
    const PIPE_BUSY: i32 = 231;
    let mut attempts = 0;
    loop {
        match ClientOptions::new().open(socket) {
            Err(e) if e.raw_os_error() == Some(PIPE_BUSY) && attempts < 20 => {
                attempts += 1;
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            }
            other => return other,
        }
    }
}

/// How long [`connect`] and fast in-memory requests (`Status`, `List`, …) wait for the dispatcher.
const FAST_REPLY_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(3);

/// Time one request/reply exchange with the local dispatcher may take before giving up.
fn reply_timeout(request: &Request) -> std::time::Duration {
    use std::time::Duration;
    match request {
        // Includes an in-flight passive SSH check plus the full Wake-on-LAN retry budget (420 s).
        Request::WakeDesktop { .. } => Duration::from_secs(430),
        Request::Worker { .. } => Duration::from_secs(120),
        Request::Recheck { .. } => Duration::from_secs(40),
        Request::Instruct { .. } | Request::Stop { .. } | Request::Cancel { .. } => {
            Duration::from_secs(20)
        }
        _ => FAST_REPLY_TIMEOUT,
    }
}

/// One request, one reply: the exchange behind [`list_workers`] and [`status`].
async fn exchange(socket: &Path, request: &Request) -> Result<Reply, ClientError> {
    let stream = match tokio::time::timeout(FAST_REPLY_TIMEOUT, connect(socket)).await {
        Ok(Ok(stream)) => stream,
        Ok(Err(err)) => return Err(ClientError::Unreachable(err)),
        Err(_) => {
            return Err(ClientError::Unreachable(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                "dispatcher connect timed out",
            )));
        }
    };
    exchange_over(stream, request).await
}

/// The exchange on an open connection; the same on every platform.
async fn exchange_over<S>(stream: S, request: &Request) -> Result<Reply, ClientError>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let work = async {
        let (read, mut write) = tokio::io::split(stream);
        write_message(&mut write, request)
            .await
            .map_err(ClientError::Protocol)?;
        let reply = read_message::<Reply, _>(&mut BufReader::new(read), MAX_REPLY)
            .await
            .map_err(ClientError::Protocol)?;
        match reply {
            Some(Reply::Error { message }) => {
                Err(ClientError::Protocol(std::io::Error::other(message)))
            }
            Some(reply) => Ok(reply),
            None => Err(ClientError::Protocol(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                "no reply",
            ))),
        }
    };
    tokio::time::timeout(reply_timeout(request), work)
        .await
        .unwrap_or_else(|_| {
            Err(ClientError::Protocol(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                "dispatcher did not answer in time",
            )))
        })
}

fn unexpected(what: &str, reply: &Reply) -> ClientError {
    ClientError::Protocol(std::io::Error::new(
        std::io::ErrorKind::InvalidData,
        format!("unexpected reply to {what}: {reply:?}"),
    ))
}

/// Running workers of the dispatcher at `socket`.
///
/// # Errors
/// [`ClientError::Unreachable`] when no dispatcher listens (not started), otherwise
/// [`ClientError::Protocol`].
pub async fn list_workers(socket: &Path) -> Result<Vec<WorkerInfo>, ClientError> {
    match exchange(socket, &Request::List).await? {
        Reply::Workers { workers } => Ok(workers),
        other => Err(unexpected("list", &other)),
    }
}

/// Steering of one worker (#352): `Park`, `Stop` or `Restart`. The dispatcher answers `Ok` or an
/// error naming why it refused (for example no running worker for that issue).
///
/// # Errors
/// [`ClientError::Unreachable`] when no dispatcher listens, otherwise [`ClientError::Protocol`]
/// (carrying the dispatcher's refusal).
pub async fn steer(socket: &Path, request: &Request) -> Result<(), ClientError> {
    match exchange(socket, request).await? {
        Reply::Ok => Ok(()),
        other => Err(unexpected("steering", &other)),
    }
}

/// Claude usage, lock state and worker counts of the dispatcher at `socket` (#307).
///
/// # Errors
/// [`ClientError::Unreachable`] when no dispatcher listens (not started), otherwise
/// [`ClientError::Protocol`].
pub async fn status(socket: &Path) -> Result<DispatcherStatus, ClientError> {
    match exchange(socket, &Request::Status).await? {
        Reply::Status { status } => Ok(*status),
        other => Err(unexpected("status", &other)),
    }
}

/// The queue waits the dispatcher measured and the spans of time it ran (#483).
///
/// # Errors
/// [`ClientError::Unreachable`] when no dispatcher listens, otherwise [`ClientError::Protocol`]
/// (also from an older dispatcher that does not know the request).
pub async fn queue_waits(
    socket: &Path,
) -> Result<crate::metrics::queue_wait::History, ClientError> {
    match exchange(socket, &Request::QueueWaits).await? {
        Reply::QueueWaits { history } => Ok(history),
        other => Err(unexpected("queue waits", &other)),
    }
}

/// "Resume now" for `agent` paused at its usage limit: the dispatcher asks the agent's usage
/// source again and answers with its status after that query.
///
/// # Errors
/// [`ClientError::Unreachable`] when no dispatcher listens, otherwise [`ClientError::Protocol`]
/// (also from an older dispatcher that does not know the request).
pub async fn recheck(
    socket: &Path,
    agent: crate::agent::AgentKind,
) -> Result<DispatcherStatus, ClientError> {
    match exchange(socket, &Request::Recheck { agent }).await? {
        Reply::Status { status } => Ok(*status),
        other => Err(unexpected("recheck", &other)),
    }
}

/// "Check the machines again": the dispatcher forgets the workers' hand-backs of missing
/// commands and probes the machines anew (`Request::RecheckTools`).
///
/// # Errors
/// [`ClientError::Unreachable`] when no dispatcher listens, otherwise [`ClientError::Protocol`]
/// (also from an older dispatcher that does not know the request).
pub async fn recheck_tools(socket: &Path) -> Result<(), ClientError> {
    match exchange(socket, &Request::RecheckTools).await? {
        Reply::Ok => Ok(()),
        other => Err(unexpected("recheck_tools", &other)),
    }
}

/// "Dismiss" on the note that chosen files were left in place on worker machine `host`
/// (`Request::FilesDismiss`): the dispatcher passes it on at the machine's next check.
///
/// # Errors
/// [`ClientError::Unreachable`] when no dispatcher listens, otherwise [`ClientError::Protocol`]
/// (also from an older dispatcher that does not know the request).
pub async fn files_dismiss(
    socket: &Path,
    host: &str,
    paths: Vec<String>,
) -> Result<(), ClientError> {
    let request = Request::FilesDismiss {
        host: host.to_owned(),
        paths,
    };
    match exchange(socket, &request).await? {
        Reply::Ok => Ok(()),
        other => Err(unexpected("files_dismiss", &other)),
    }
}

/// Sends keystrokes and size changes to an attached worker. Cheap to clone; the attach ends
/// when the last clone is dropped.
#[derive(Debug, Clone)]
pub struct AttachInput {
    frames: mpsc::UnboundedSender<Frame>,
}

impl AttachInput {
    /// Keystrokes for the worker; `false` once the stream is gone.
    pub fn send_input(&self, bytes: &[u8]) -> bool {
        input_frames(bytes).all(|frame| self.frames.send(frame).is_ok())
    }

    /// An image from the clipboard for the agent. The worker's machine keeps the image and
    /// inserts the attachment. Returns `false` once the stream is gone.
    pub fn send_file(&self, name: &str, bytes: &[u8]) -> bool {
        crate::dispatcher_rpc::file_frames(name, bytes, false)
            .all(|frame| self.frames.send(frame).is_ok())
    }

    /// Files dropped on the terminal, as paths on this machine; `false` once the stream is gone.
    pub fn send_paths(&self, paths: Vec<String>) -> bool {
        paths.is_empty() || self.frames.send(Frame::Paths { paths }).is_ok()
    }

    /// The viewer's terminal size; `false` once the stream is gone. The dispatcher ignores it
    /// while the viewer is read-only.
    pub fn resize(&self, cols: u16, rows: u16) -> bool {
        self.frames.send(Frame::Resize { cols, rows }).is_ok()
    }

    /// Switches between watching and typing; `false` once the stream is gone.
    pub fn set_interactive(&self, interactive: bool) -> bool {
        self.frames.send(Frame::Mode { interactive }).is_ok()
    }
}

/// Attaches to the terminal of `issue` (`account/owner/name#n`), read-only unless `interactive`;
/// with `sizing` the worker's terminal follows this view's size even while it only watches.
/// Returns at once; a refusal arrives as [`Event::Refused`] on the event stream.
///
/// # Errors
/// [`ClientError::Unreachable`] when no dispatcher listens, [`ClientError::Protocol`] when the
/// request cannot be sent.
pub async fn attach(
    socket: &Path,
    issue: &str,
    interactive: bool,
    sizing: bool,
) -> Result<(AttachInput, mpsc::Receiver<Event>), ClientError> {
    let stream = connect(socket).await.map_err(ClientError::Unreachable)?;
    attach_over(stream, issue, interactive, sizing).await
}

/// [`attach`] on an open connection; the same on every platform. Public for the test build's
/// simulated dispatcher, which serves the protocol over an in-memory stream.
///
/// # Errors
/// [`ClientError::Protocol`] when the request cannot be sent.
pub async fn attach_over<S>(
    stream: S,
    issue: &str,
    interactive: bool,
    sizing: bool,
) -> Result<(AttachInput, mpsc::Receiver<Event>), ClientError>
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let request = Request::Attach {
        issue: issue.to_owned(),
        interactive,
        sizing,
    };
    stream_with(stream, &request).await
}

/// Attaches to the worker host at `socket` directly (#991): the user's own sessions run under a
/// host of their own that no dispatcher knows. After its own attach request the host speaks the
/// dispatcher's frames; the app decides itself when the view types.
///
/// # Errors
/// [`ClientError::Unreachable`] when no host listens, [`ClientError::Protocol`] when the request
/// cannot be sent.
pub async fn attach_host(
    socket: &Path,
) -> Result<(AttachInput, mpsc::Receiver<Event>), ClientError> {
    let stream = connect(socket).await.map_err(ClientError::Unreachable)?;
    attach_host_over(stream).await
}

/// [`attach_host`] on an open connection.
///
/// # Errors
/// [`ClientError::Protocol`] when the request cannot be sent.
pub async fn attach_host_over<S>(
    stream: S,
) -> Result<(AttachInput, mpsc::Receiver<Event>), ClientError>
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    stream_with(
        stream,
        &crate::orchestration::dispatch::handover::HostRequest::Attach,
    )
    .await
}

/// Sends `request` and turns the connection into the attach stream that follows it.
async fn stream_with<S, R>(
    stream: S,
    request: &R,
) -> Result<(AttachInput, mpsc::Receiver<Event>), ClientError>
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    R: serde::Serialize + Sync,
{
    let (read, mut write) = tokio::io::split(stream);
    write_message(&mut write, request)
        .await
        .map_err(ClientError::Protocol)?;

    let (frames, mut outgoing) = mpsc::unbounded_channel::<Frame>();
    let (detached, mut detach) = tokio::sync::oneshot::channel::<()>();
    tokio::spawn(async move {
        while let Some(frame) = outgoing.recv().await {
            if write_message(&mut write, &frame).await.is_err() {
                break;
            }
        }
        // Every input handle is gone: ending the write side tells the dispatcher to detach. A
        // named pipe has no half-close, so the reader below lets go of the connection too.
        let _ = write.shutdown().await;
        drop(detached);
    });

    let (events, receiver) = mpsc::channel::<Event>(64);
    tokio::spawn(async move {
        let mut reader = BufReader::new(read);
        let last = loop {
            let line = tokio::select! {
                line = read_message::<Line, _>(&mut reader, MAX_REPLY) => line,
                _ = &mut detach => Ok(None),
            };
            let event = match line {
                Ok(Some(Line::Frame(Frame::Output { hex }))) => match decode_hex(&hex) {
                    Some(bytes) => Event::Output(bytes),
                    None => continue,
                },
                Ok(Some(Line::Frame(Frame::Size { cols, rows }))) => Event::Size(cols, rows),
                Ok(Some(Line::Frame(Frame::Exit { code }))) => break Event::Exit(code),
                Ok(Some(Line::Reply(reply))) => match *reply {
                    Reply::Error { message } => break Event::Refused(message),
                    _ => continue,
                },
                // Client-side frames or replies never arrive here; ignore them.
                Ok(Some(_)) => continue,
                Ok(None) => break Event::Closed,
                Err(e) => {
                    tracing::debug!(error = %e, "attach stream ended");
                    break Event::Closed;
                }
            };
            if events.send(event).await.is_err() {
                // The viewer is gone.
                return;
            }
        };
        let _ = events.send(last).await;
    });

    Ok((AttachInput { frames }, receiver))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dispatcher_rpc::encode_hex;
    use std::time::Duration;
    use tokio::io::DuplexStream;

    async fn next(rx: &mut mpsc::Receiver<Event>) -> Option<Event> {
        tokio::time::timeout(Duration::from_secs(5), rx.recv())
            .await
            .expect("event in time")
    }

    /// Reads the request of a client from the server end of a connection.
    async fn accept<S: AsyncRead + AsyncWrite>(
        server: S,
    ) -> (
        Request,
        BufReader<tokio::io::ReadHalf<S>>,
        tokio::io::WriteHalf<S>,
    ) {
        let (read, write) = tokio::io::split(server);
        let mut reader = BufReader::new(read);
        let request = read_message::<Request, _>(&mut reader, MAX_REPLY)
            .await
            .unwrap()
            .unwrap();
        (request, reader, write)
    }

    fn output(text: &str) -> Frame {
        Frame::Output {
            hex: encode_hex(text.as_bytes()),
        }
    }

    fn duplex() -> (DuplexStream, DuplexStream) {
        tokio::io::duplex(8192)
    }

    #[tokio::test]
    async fn unreachable_when_nothing_listens() {
        let dir = tempfile::tempdir().unwrap();
        #[cfg(unix)]
        let absent = dir.path().join("absent.sock");
        #[cfg(windows)]
        let absent =
            std::path::PathBuf::from(format!(r"\\.\pipe\gitoodo-absent-{}", std::process::id()));
        assert!(matches!(
            list_workers(&absent).await,
            Err(ClientError::Unreachable(_))
        ));
        assert!(matches!(
            status(&absent).await,
            Err(ClientError::Unreachable(_))
        ));
        drop(dir);
    }

    #[tokio::test]
    async fn list_reports_workers() {
        let (client, server) = duplex();
        let server = tokio::spawn(async move {
            let (request, _, mut write) = accept(server).await;
            assert_eq!(request, Request::List);
            let workers = vec![WorkerInfo {
                model_choice: None,
                issue: "a/o/n#7".into(),
                worker: "w1".into(),
                host: "mac".into(),
                restarts: 0,
                agent: None,
                started_at: None,
                held: false,
                disk_paused: false,
                limited: false,
                limited_until: None,
                idle: false,
                live: None,
                network_lost: false,
            }];
            write_message(&mut write, &Reply::Workers { workers })
                .await
                .unwrap();
        });
        let Reply::Workers { workers } = exchange_over(client, &Request::List).await.unwrap()
        else {
            panic!("workers expected");
        };
        assert_eq!(workers.len(), 1);
        assert_eq!(workers[0].issue, "a/o/n#7");
        server.await.unwrap();
    }

    fn sample_status() -> DispatcherStatus {
        use crate::orchestration::dispatch::usage::{UsageStatus, Window};
        DispatcherStatus {
            host_sleep: Default::default(),
            usage_agent: None,
            providers: Vec::new(),
            usage: UsageStatus {
                five_hour: Some(Window {
                    percent: 93,
                    resets_at: Some(2_000),
                }),
                seven_day: None,
                models: std::collections::BTreeMap::new(),
                updated_at: Some(1_000),
                stale: false,
                source: None,
                problem: None,
                seeded: false,
                weeks: Vec::new(),
                daily_runs: Vec::new(),
            },
            threshold_percent: 90,
            host_waits: 0,
            disk_low: false,
            host_wait_reasons: std::collections::BTreeMap::new(),
            unknown_hosts: std::collections::BTreeMap::new(),
            missing_platforms: std::collections::BTreeMap::new(),
            host_wait_machines: std::collections::BTreeMap::new(),
            host_wait_offline_causes: std::collections::BTreeMap::new(),
            host_wait_escalated: std::collections::BTreeMap::new(),
            config_problem: None,
            last_round: None,
            machine_faults: Vec::new(),
            machine_updates: Vec::new(),
            disk: None,
            disk_hosts: std::collections::BTreeMap::new(),
            signed_out: std::collections::BTreeMap::new(),
            login_offer: Vec::new(),
            transferred: std::collections::BTreeMap::new(),
            stranded: Vec::new(),
            accounts: Vec::new(),
            other_account: std::collections::BTreeMap::new(),
            carry: std::collections::BTreeMap::new(),
            machines: Vec::new(),
            places: Vec::new(),
            machine_models: Vec::new(),
            machine_usage: Vec::new(),
            stopped: None,
            full_disk_access: None,
            carry_leaving: Vec::new(),
            branch_notices: Vec::new(),
            files: std::collections::BTreeMap::new(),
            resolver: None,
            throttled: true,
            locked_until: None,
            workers: 2,
            max_workers: 4,
            queued: 7,
        }
    }

    #[tokio::test]
    async fn status_reports_usage_and_errors() {
        let sent = sample_status();
        let (client, server) = duplex();
        let reply = sent.clone();
        let server = tokio::spawn(async move {
            let (request, _, mut write) = accept(server).await;
            assert_eq!(request, Request::Status);
            write_message(
                &mut write,
                &Reply::Status {
                    status: Box::new(reply),
                },
            )
            .await
            .unwrap();
        });
        let Reply::Status { status } = exchange_over(client, &Request::Status).await.unwrap()
        else {
            panic!("status expected");
        };
        assert_eq!(*status, sent);
        server.await.unwrap();

        // A dispatcher answering with an error is a protocol failure, not a status.
        let (client, server) = duplex();
        let server = tokio::spawn(async move {
            let (_, _, mut write) = accept(server).await;
            let message = "busy".to_owned();
            write_message(&mut write, &Reply::Error { message })
                .await
                .unwrap();
        });
        assert!(matches!(
            exchange_over(client, &Request::Status).await,
            Err(ClientError::Protocol(_))
        ));
        server.await.unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn status_times_out_when_an_accepted_connection_never_answers() {
        let (client, server) = duplex();
        let held = tokio::spawn(async move {
            let (request, _reader, _write) = accept(server).await;
            assert_eq!(request, Request::Status);
            tokio::time::sleep(Duration::from_secs(600)).await;
        });
        let outcome = tokio::time::timeout(
            Duration::from_secs(10),
            exchange_over(client, &Request::Status),
        )
        .await
        .expect("exchange_over must end under its own timeout");
        assert!(
            outcome.as_ref().is_err_and(ClientError::is_busy),
            "{outcome:?}"
        );
        held.abort();
    }

    #[tokio::test]
    async fn replay_then_live_input_and_resize_then_exit() {
        let (client, server) = duplex();
        let server = tokio::spawn(async move {
            let (request, mut reader, mut write) = accept(server).await;
            assert_eq!(
                request,
                Request::Attach {
                    issue: "a/o/n#7".into(),
                    interactive: true,
                    sizing: false
                }
            );
            write_message(&mut write, &output("backlog\r\n"))
                .await
                .unwrap();
            write_message(
                &mut write,
                &Frame::Size {
                    cols: 120,
                    rows: 40,
                },
            )
            .await
            .unwrap();
            let input = read_message::<Frame, _>(&mut reader, MAX_REPLY)
                .await
                .unwrap();
            assert_eq!(
                input,
                Some(Frame::Input {
                    hex: encode_hex(b"y\r")
                })
            );
            write_message(&mut write, &output("live")).await.unwrap();
            let resize = read_message::<Frame, _>(&mut reader, MAX_REPLY)
                .await
                .unwrap();
            assert_eq!(resize, Some(Frame::Resize { cols: 90, rows: 25 }));
            let mode = read_message::<Frame, _>(&mut reader, MAX_REPLY)
                .await
                .unwrap();
            assert_eq!(mode, Some(Frame::Mode { interactive: false }));
            write_message(&mut write, &Frame::Exit { code: Some(0) })
                .await
                .unwrap();
        });

        let (input, mut events) = attach_over(client, "a/o/n#7", true, false).await.unwrap();
        assert_eq!(
            next(&mut events).await,
            Some(Event::Output(b"backlog\r\n".to_vec()))
        );
        assert_eq!(next(&mut events).await, Some(Event::Size(120, 40)));
        assert!(input.send_input(b"y\r"));
        assert_eq!(
            next(&mut events).await,
            Some(Event::Output(b"live".to_vec()))
        );
        assert!(input.resize(90, 25));
        assert!(input.set_interactive(false));
        assert_eq!(next(&mut events).await, Some(Event::Exit(Some(0))));
        assert_eq!(next(&mut events).await, None);
        server.await.unwrap();
    }

    /// The bug behind a large paste closing the session view: the paste went out as one frame
    /// over the dispatcher's line limit. It now arrives whole, in frames the dispatcher reads
    /// with its own limit.
    #[tokio::test]
    async fn a_large_paste_arrives_whole_within_the_line_limit() {
        let paste = "Grüße ─ → ❯ 🚀 \u{a0}line\n".repeat(8000).into_bytes();
        assert!(paste.len() * 2 > usize::try_from(crate::service_rpc::MAX_REQUEST).unwrap());
        let (client, server) = duplex();
        let expected = paste.clone();
        let server = tokio::spawn(async move {
            let (_, mut reader, _write) = accept(server).await;
            let mut got = Vec::new();
            while got.len() < expected.len() {
                let frame = read_message::<Frame, _>(&mut reader, crate::service_rpc::MAX_REQUEST)
                    .await
                    .unwrap();
                let Some(Frame::Input { hex }) = frame else {
                    panic!("{frame:?}");
                };
                got.extend(decode_hex(&hex).unwrap());
            }
            assert_eq!(got, expected);
        });
        let (input, _events) = attach_over(client, "a/o/n#7", true, false).await.unwrap();
        assert!(input.send_input(&paste));
        server.await.unwrap();
    }

    #[tokio::test]
    async fn refusal_arrives_as_event() {
        let (client, server) = duplex();
        let server = tokio::spawn(async move {
            let (_, _, mut write) = accept(server).await;
            let message = "no running worker for a/o/n#9".to_owned();
            write_message(&mut write, &Reply::Error { message })
                .await
                .unwrap();
        });
        let (_input, mut events) = attach_over(client, "a/o/n#9", false, false).await.unwrap();
        assert_eq!(
            next(&mut events).await,
            Some(Event::Refused("no running worker for a/o/n#9".into()))
        );
        assert_eq!(next(&mut events).await, None);
        server.await.unwrap();
    }

    #[tokio::test]
    async fn detach_ends_the_connection_and_the_stream() {
        let (client, server) = duplex();
        let server = tokio::spawn(async move {
            let (_, mut reader, mut write) = accept(server).await;
            write_message(&mut write, &output("hi")).await.unwrap();
            // The client detaches: the dispatcher sees the end of the input side.
            let end = read_message::<Frame, _>(&mut reader, MAX_REPLY)
                .await
                .unwrap();
            assert_eq!(end, None);
        });
        let (input, mut events) = attach_over(client, "a/o/n#7", false, false).await.unwrap();
        assert_eq!(next(&mut events).await, Some(Event::Output(b"hi".to_vec())));
        drop(input);
        server.await.unwrap();
        assert_eq!(next(&mut events).await, Some(Event::Closed));
        assert_eq!(next(&mut events).await, None);
    }

    /// The Unix socket behind [`connect`] carries the protocol.
    #[cfg(unix)]
    #[tokio::test]
    async fn unix_socket_carries_the_protocol() {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("dispatcher.sock");
        let listener = tokio::net::UnixListener::bind(&socket).unwrap();
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let (request, _, mut write) = accept(stream).await;
            assert_eq!(request, Request::List);
            write_message(&mut write, &Reply::Workers { workers: vec![] })
                .await
                .unwrap();
        });
        assert!(list_workers(&socket).await.unwrap().is_empty());
        server.await.unwrap();
    }

    /// The Windows named pipe behind [`connect`] carries the protocol (contract test, runs on a
    /// Windows host).
    #[cfg(windows)]
    #[tokio::test]
    async fn named_pipe_carries_the_protocol() {
        let name = format!(r"\\.\pipe\gitoodo-client-test-{}", std::process::id());
        let pipe = gitoodo_pipe_security::create_private_pipe(&name, true).unwrap();
        let server = tokio::spawn(async move {
            pipe.connect().await.unwrap();
            let (request, mut reader, mut write) = accept(pipe).await;
            assert_eq!(
                request,
                Request::Attach {
                    issue: "a/o/n#7".into(),
                    interactive: true,
                    sizing: false
                }
            );
            write_message(&mut write, &output("backlog")).await.unwrap();
            let input = read_message::<Frame, _>(&mut reader, MAX_REPLY)
                .await
                .unwrap();
            assert_eq!(
                input,
                Some(Frame::Input {
                    hex: encode_hex(b"y")
                })
            );
            let resize = read_message::<Frame, _>(&mut reader, MAX_REPLY)
                .await
                .unwrap();
            assert_eq!(resize, Some(Frame::Resize { cols: 80, rows: 24 }));
            write_message(&mut write, &Frame::Exit { code: Some(0) })
                .await
                .unwrap();
        });
        let (input, mut events) = attach(Path::new(&name), "a/o/n#7", true, false)
            .await
            .unwrap();
        assert_eq!(
            next(&mut events).await,
            Some(Event::Output(b"backlog".to_vec()))
        );
        assert!(input.send_input(b"y"));
        assert!(input.resize(80, 24));
        assert_eq!(next(&mut events).await, Some(Event::Exit(Some(0))));
        server.await.unwrap();
    }

    #[cfg(windows)]
    async fn serve_polling_terminal(
        pipe: tokio::net::windows::named_pipe::NamedPipeServer,
        server_name: String,
    ) {
        pipe.connect().await.unwrap();
        let poll = gitoodo_pipe_security::create_private_pipe(&server_name, false).unwrap();
        let (request, mut reader, mut write) = accept(pipe).await;
        assert_eq!(
            request,
            Request::Attach {
                issue: "a/o/n#7".into(),
                interactive: false,
                sizing: true,
            }
        );
        write_message(&mut write, &output("backlog")).await.unwrap();
        poll.connect().await.unwrap();
        let status_pipe = gitoodo_pipe_security::create_private_pipe(&server_name, false).unwrap();
        let (request, _, mut poll_write) = accept(poll).await;
        assert_eq!(request, Request::List);
        write_message(
            &mut poll_write,
            &Reply::Workers {
                workers: vec![WorkerInfo {
                    model_choice: None,
                    issue: "a/o/n#7".into(),
                    worker: "w1".into(),
                    host: "win".into(),
                    restarts: 0,
                    agent: None,
                    started_at: None,
                    held: false,
                    disk_paused: false,
                    limited: false,
                    limited_until: None,
                    idle: false,
                    live: None,
                    network_lost: false,
                }],
            },
        )
        .await
        .unwrap();
        status_pipe.connect().await.unwrap();
        let (request, _, mut status_write) = accept(status_pipe).await;
        assert_eq!(request, Request::Status);
        write_message(
            &mut status_write,
            &Reply::Status {
                status: Box::new(sample_status()),
            },
        )
        .await
        .unwrap();
        // A full read-only app view sizes the terminal, without enabling input.
        assert_eq!(
            read_message::<Frame, _>(&mut reader, MAX_REPLY)
                .await
                .unwrap(),
            Some(Frame::Resize {
                cols: 100,
                rows: 30
            })
        );
        write_message(
            &mut write,
            &Frame::Size {
                cols: 100,
                rows: 30,
            },
        )
        .await
        .unwrap();
        write_message(&mut write, &output("live")).await.unwrap();
        // Named pipes have no half-close: dropping every client half must release the server.
        let end = read_message::<Frame, _>(&mut reader, MAX_REPLY).await;
        assert!(
            matches!(end, Ok(None))
                || end.is_err_and(|e| matches!(
                    e.kind(),
                    std::io::ErrorKind::BrokenPipe | std::io::ErrorKind::ConnectionReset
                ))
        );
    }

    /// Polling the worker list and status uses separate pipe instances, also while a terminal
    /// stays attached. Use the same clients the app commands call, not an in-memory transport.
    #[cfg(windows)]
    #[tokio::test]
    async fn named_pipe_polling_while_attached_and_detach() {
        let name = format!(r"\\.\pipe\gitoodo-poll-test-{}", std::process::id());
        let pipe = gitoodo_pipe_security::create_private_pipe(&name, true).unwrap();
        let server_name = name.clone();
        let server = tokio::spawn(serve_polling_terminal(pipe, server_name));
        let (input, mut events) = attach(Path::new(&name), "a/o/n#7", false, true)
            .await
            .unwrap();
        assert_eq!(
            next(&mut events).await,
            Some(Event::Output(b"backlog".to_vec()))
        );
        let workers = tokio::time::timeout(Duration::from_secs(5), list_workers(Path::new(&name)))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(workers.len(), 1);
        assert_eq!(workers[0].issue, "a/o/n#7");
        assert_eq!(
            tokio::time::timeout(Duration::from_secs(5), status(Path::new(&name)))
                .await
                .unwrap()
                .unwrap(),
            sample_status()
        );
        assert!(input.resize(100, 30));
        assert_eq!(next(&mut events).await, Some(Event::Size(100, 30)));
        assert_eq!(
            next(&mut events).await,
            Some(Event::Output(b"live".to_vec()))
        );
        drop(input);
        assert_eq!(next(&mut events).await, Some(Event::Closed));
        assert_eq!(next(&mut events).await, None);
        tokio::time::timeout(Duration::from_secs(5), server)
            .await
            .unwrap()
            .unwrap();
    }
}
