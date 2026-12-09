//! The dispatcher's local channel (`dispatcher.sock`, Windows: named pipe): `Park`, `Stop`, `Restart`, `Hook`, `List` and the `Attach`
//! terminal stream. Protocol: `gitoodo_core::dispatcher_rpc`, documented in
//! `docs/orchestrator/dispatcher.md`. A Unix socket, on Windows a per-user named pipe (the app
//! attaches over the same channel).

use crate::dispatcher::Hub;
use crate::pty_host::PtyWorker;
use crate::submit::SUBMIT_DELAY;
use gitoodo_core::dispatcher_rpc::{self as rpc, Frame, MAX_PASTE_FILE, Reply, Request};
use gitoodo_core::service_rpc::{MAX_REQUEST, read_message, read_stream_message, write_message};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWrite, BufReader};
use tokio::sync::broadcast::error::RecvError;

/// How long a client may take to send its request line.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);

/// Answers one non-streaming request.
pub fn answer(request: &Request, hub: &Hub) -> Reply {
    match request {
        Request::Worker { .. } => Reply::Error {
            message: "worker requests require the async broker".into(),
        },
        Request::Park { issue } => {
            if hub.park(issue) {
                Reply::Ok
            } else {
                Reply::Error {
                    message: format!("no running worker for {issue}"),
                }
            }
        }
        Request::Stop { issue } => {
            if hub.stop(issue) {
                Reply::Ok
            } else {
                Reply::Error {
                    message: format!("no running worker for {issue}"),
                }
            }
        }
        Request::Restart { issue } => match hub.restart(issue) {
            Ok(()) => Reply::Ok,
            Err(message) => Reply::Error { message },
        },
        Request::Hook {
            issue,
            event,
            usage,
            cost_micros,
            detail,
        } => {
            hub.hook_with(issue, *event, usage.clone(), detail.as_deref());
            if let Some(micros) = cost_micros {
                hub.note_cost(issue, *micros);
            }
            Reply::Ok
        }
        Request::List => Reply::Workers {
            workers: hub.list_all(),
        },
        Request::QueueWaits => Reply::QueueWaits {
            history: hub.queue_waits(),
        },
        Request::Status => Reply::Status {
            status: Box::new(hub.status(time::OffsetDateTime::now_utc().unix_timestamp())),
        },
        Request::Attach { .. } => Reply::Error {
            message: "attach is a stream".into(),
        },
        Request::RecheckTools => {
            hub.recheck_tools();
            Reply::Ok
        }
        Request::FilesDismiss { host, paths } => {
            hub.dismiss_files(host, paths);
            Reply::Ok
        }
        Request::Cancel { issue } => {
            if hub.cancel(issue) {
                Reply::Ok
            } else {
                Reply::Error {
                    message: format!("no running worker for {issue}"),
                }
            }
        }
        Request::Instruct { .. }
        | Request::Hold { .. }
        | Request::Resume { .. }
        | Request::Recheck { .. }
        | Request::WakeDesktop { .. } => Reply::Error {
            message: "this request needs the async channel".into(),
        },
        Request::Hello { .. }
        | Request::RestartService
        | Request::Retire
        | Request::Spawn { .. }
        | Request::Kill { .. }
        | Request::UpdateBranch { .. }
        | Request::CopyState { .. }
        | Request::CopyReceive { .. }
        | Request::InputsReceive { .. }
        | Request::Input { .. }
        | Request::InputDone { .. }
        | Request::TestRun { .. }
        | Request::TestRunDone { .. }
        | Request::Subscribe { .. }
        | Request::Report
        | Request::Claim { .. }
        | Request::Logins { .. }
        | Request::Ask { .. }
        | Request::Needs { .. }
        | Request::Resolved { .. }
        | Request::Context { .. }
        | Request::Read { .. }
        | Request::ReadDone { .. }
        | Request::ContextDone { .. }
        | Request::Close { .. }
        | Request::CloseCheck { .. }
        | Request::CloseDone { .. }
        | Request::Memory { .. }
        | Request::MemoryDone { .. }
        | Request::FollowUp { .. }
        | Request::Split { .. }
        | Request::Blocked { .. }
        | Request::ForwardDone { .. }
        | Request::Tools { .. }
        | Request::SetupState { .. }
        | Request::SetupBlob { .. }
        | Request::SetupCommit { .. }
        | Request::SetupCredentials { .. }
        | Request::SetupDrop { .. }
        | Request::FilesSync { .. }
        | Request::FilesBlob { .. }
        | Request::FilesDrop { .. }
        | Request::AskDone { .. }
        | Request::Deliver { .. }
        | Request::DeliverDone { .. }
        | Request::HygieneScan { .. }
        | Request::HygieneApply { .. }
        | Request::HygieneBundle { .. }
        | Request::SuggestionRemove { .. }
        | Request::TraceLines { .. }
        | Request::LogLines { .. } => Reply::Error {
            message: "this request is for `gitoodo satellite`".into(),
        },
    }
}

pub async fn handle<S: AsyncRead + AsyncWrite + Unpin + Send + 'static>(
    stream: S,
    hub: Arc<Hub>,
    fleet: crate::fleet::Fleet,
) {
    let (read, mut write) = tokio::io::split(stream);
    let mut reader = BufReader::new(read);
    let request = tokio::time::timeout(
        REQUEST_TIMEOUT,
        read_message::<Request, _>(&mut reader, MAX_REQUEST),
    )
    .await;
    let request = match request {
        Ok(Ok(Some(request))) => request,
        Ok(Ok(None)) => return,
        Ok(Err(_)) => {
            let message = "bad request".to_owned();
            let _ = write_message(&mut write, &Reply::Error { message }).await;
            return;
        }
        Err(_) => {
            let message = "request timed out".to_owned();
            let _ = write_message(&mut write, &Reply::Error { message }).await;
            return;
        }
    };
    let handoff = Handoff::received(&request);
    if let Request::Hold { issue } | Request::Resume { issue } = &request {
        let reply = hold(&hub, issue, matches!(request, Request::Hold { .. })).await;
        handoff.applied(&reply);
        let _ = write_message(&mut write, &reply).await;
        return;
    }
    if let Request::Stop { issue } | Request::Cancel { issue } = &request {
        let reply = steer(&hub, &request, issue).await;
        handoff.applied(&reply);
        let _ = write_message(&mut write, &reply).await;
        return;
    }
    if let Request::WakeDesktop { host } = &request {
        let reply = match crate::dispatcher::desktop::prepare_remote_desktop(&fleet, host).await {
            Ok(()) => Reply::Ok,
            Err(message) => Reply::Error { message },
        };
        let _ = write_message(&mut write, &reply).await;
        return;
    }
    if let Request::Recheck { agent } = &request {
        let mut status = hub.recheck(*agent).await;
        status.host_sleep = fleet.host_sleep();
        let reply = Reply::Status {
            status: Box::new(status),
        };
        handoff.applied(&reply);
        let _ = write_message(&mut write, &reply).await;
        return;
    }
    if let Request::Instruct { issue, text } = &request {
        let reply = instruct(&hub, issue, text).await;
        handoff.applied(&reply);
        let _ = write_message(&mut write, &reply).await;
        return;
    }
    if let Request::Worker {
        capability,
        issue,
        cwd,
        action,
    } = &request
    {
        let (reply, park) =
            crate::worker_broker::answer(&hub, capability, issue, cwd, action).await;
        handoff.applied(&reply);
        let _ = write_message(&mut write, &reply).await;
        if park {
            hub.park_scope(issue, capability, cwd);
        }
        return;
    }
    let Request::Attach {
        issue,
        interactive,
        sizing,
    } = &request
    else {
        let mut reply = answer(&request, &hub);
        if let Reply::Status { status } = &mut reply {
            status.host_sleep = fleet.host_sleep();
        }
        handoff.applied(&reply);
        let _ = write_message(&mut write, &reply).await;
        return;
    };
    // A short key (`owner/repo#n`, `n`) names the one worker it fits (#2251).
    let issue = &hub.attach_key(issue);
    if let Some(worker) = hub.worker(issue) {
        let follow = || hub.worker(issue);
        pump(&worker, reader, write, issue, *interactive, *sizing, follow).await;
        return;
    }
    // A worker on a satellite (#306): the stream goes through this dispatcher's SSH bridge, so
    // the app reaches every worker over the one local channel.
    if let Some(link) = hub.remote_link(issue) {
        match gitoodo_core::satellite_client::Session::open(&link).await {
            Ok(session) => {
                let (r, w) = session.split();
                relay(issue, *interactive, *sizing, reader, write, r, w).await;
            }
            Err(message) => {
                let _ = write_message(&mut write, &Reply::Error { message }).await;
            }
        }
        return;
    }
    let message = format!("no running worker for {issue}");
    let _ = write_message(&mut write, &Reply::Error { message }).await;
}

/// Whether a viewer may type: read-only viewers (live previews, a watching dashboard) never
/// reach the worker; `Mode` frames switch, and each switch is logged.
struct ViewMode {
    issue: String,
    interactive: bool,
    /// A full view the worker's terminal follows in size while it only watches (#869).
    sizing: bool,
}

impl ViewMode {
    fn new(issue: &str, interactive: bool, sizing: bool) -> Self {
        Self {
            issue: issue.to_owned(),
            interactive,
            sizing,
        }
    }

    /// Applies a `Mode` frame; other frames pass when they may reach the worker.
    fn admits(&mut self, frame: &Frame) -> bool {
        match frame {
            Frame::Mode { interactive } => {
                if self.interactive != *interactive {
                    self.interactive = *interactive;
                    tracing::info!(
                        event = "control.attach_mode",
                        issue = %self.issue,
                        interactive,
                        "viewer switched between watching and typing"
                    );
                }
                false
            }
            Frame::Input { .. } | Frame::File { .. } | Frame::Paths { .. } => self.interactive,
            Frame::Resize { .. } => self.interactive || self.sizing,
            Frame::Output { .. }
            | Frame::Exit { .. }
            | Frame::Size { .. }
            | Frame::Silent { .. } => false,
        }
    }
}

/// Handoff logging of the control channel (#749): a request that changes something (park, stop,
/// restart, a worker's context/ask/push/pr, attach) is logged when it arrives
/// (`control.received`) and with its outcome (`control.applied`: `result`, `duration_ms`,
/// `error`); queries and hook events only at debug level.
struct Handoff {
    cmd: String,
    action: Option<String>,
    issue: Option<String>,
    important: bool,
    started: std::time::Instant,
}

impl Handoff {
    fn received(request: &Request) -> Self {
        let value = serde_json::to_value(request).unwrap_or_default();
        let text = |v: &serde_json::Value, key: &str| {
            v.get(key)
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned)
        };
        let action = value.get("action").and_then(|a| text(a, "action"));
        let important = matches!(
            request,
            Request::Park { .. }
                | Request::Stop { .. }
                | Request::Restart { .. }
                | Request::Instruct { .. }
                | Request::Hold { .. }
                | Request::Resume { .. }
                | Request::Cancel { .. }
                | Request::Recheck { .. }
                | Request::Worker { .. }
                | Request::Attach { .. }
        );
        let handoff = Self {
            cmd: text(&value, "cmd").unwrap_or_else(|| "unknown".to_owned()),
            action,
            issue: text(&value, "issue"),
            important,
            started: std::time::Instant::now(),
        };
        if important {
            tracing::info!(
                event = "control.received",
                cmd = %handoff.cmd,
                action = handoff.action.as_deref(),
                issue = handoff.issue.as_deref(),
                "control request received"
            );
        } else {
            tracing::debug!(
                event = "control.received",
                cmd = %handoff.cmd,
                issue = handoff.issue.as_deref(),
                "control request received"
            );
        }
        handoff
    }

    fn applied(&self, reply: &Reply) {
        let error = match reply {
            Reply::Error { message } => Some(message.as_str()),
            _ => None,
        };
        let result = if error.is_some() { "error" } else { "ok" };
        let duration_ms = u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX);
        if self.important || error.is_some() {
            tracing::info!(
                event = "control.applied",
                cmd = %self.cmd,
                action = self.action.as_deref(),
                issue = self.issue.as_deref(),
                result,
                duration_ms,
                error,
                "control request answered"
            );
        } else {
            tracing::debug!(
                event = "control.applied",
                cmd = %self.cmd,
                result,
                duration_ms,
                "control request answered"
            );
        }
    }
}

/// Streams one worker's terminal over `reader`/`write` (size, current screen, live output, input
/// and resize frames, final exit frame). Shared by the dispatcher socket, the satellite service
/// and the worker host. The size comes first and the screen is drawn for it, so a viewer that
/// attaches mid-run (a tile, a dispatcher back from an update) shows the whole screen, not the
/// agent's last partial redraws. Every viewer subscribes on its own; a slow one blocks only
/// itself (the socket write waits), and when it falls behind the bounded broadcast it gets the
/// screen again after a terminal reset instead of a stream with holes. Input and size changes
/// count only while the viewer is interactive.
///
/// `follow` names the issue's current worker. When the watched process ends and `follow` names
/// another, live one (the dispatcher restarted the worker: hang, failed checks, steering), the
/// stream goes on with that one after a terminal reset, so a viewer never mistakes a restart for
/// the end of the worker; only a worker that is really gone sends the exit frame.
pub async fn pump<R, W>(
    worker: &Arc<PtyWorker>,
    mut reader: BufReader<R>,
    mut write: W,
    issue: &str,
    interactive: bool,
    sizing: bool,
    follow: impl Fn() -> Option<Arc<PtyWorker>>,
) where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let mut mode = ViewMode::new(issue, interactive, sizing);
    let mut worker = Arc::clone(worker);
    let mut exit = worker.watch_exit();
    let Ok(mut live) = send_screen(&mut write, &worker, false).await else {
        return;
    };
    // A worker that ended before the viewer came (a dispatcher back from an update, #965) gets
    // no further change: its end goes out at once.
    let mut ended = exit.borrow_and_update().is_some();
    let mut incoming = crate::paste_file::Incoming::default();
    let mut input_line = Vec::new();
    loop {
        if ended {
            // Restarted: the issue has a new, live process. Its screen replaces the old one.
            let Some(next) = follow().filter(|w| !Arc::ptr_eq(w, &worker) && w.exited().is_none())
            else {
                break;
            };
            while let Ok(chunk) = live.try_recv() {
                if send_chunk(&mut write, chunk).await.is_err() {
                    return;
                }
            }
            tracing::debug!(
                event = "control.attach_followed",
                issue,
                "viewer follows the restarted worker"
            );
            worker = next;
            exit = worker.watch_exit();
            match send_screen(&mut write, &worker, true).await {
                Ok(rx) => live = rx,
                Err(()) => return,
            }
            ended = exit.borrow_and_update().is_some();
            continue;
        }
        tokio::select! {
            chunk = live.recv() => match chunk {
                Ok(chunk) => {
                    if send_chunk(&mut write, chunk).await.is_err() {
                        return;
                    }
                }
                // Too slow: start over from the screen instead of drawing a broken one.
                Err(RecvError::Lagged(_)) => {
                    match send_screen(&mut write, &worker, true).await {
                        Ok(rx) => live = rx,
                        Err(()) => return,
                    }
                }
                Err(RecvError::Closed) => ended = true,
            },
            changed = exit.changed() => {
                if changed.is_err() || exit.borrow().is_some() {
                    ended = true;
                }
            }
            input = read_stream_message::<Frame, _>(&mut reader, &mut input_line, MAX_REQUEST) => match input {
                Ok(Some(frame)) => {
                    if !mode.admits(&frame) {
                        continue;
                    }
                    match frame {
                        Frame::Input { hex } => {
                            if let Some(bytes) = rpc::decode_hex(&hex) {
                                crate::typed_line::note(issue, &bytes);
                                let _ = worker.write_input(&bytes);
                            }
                        }
                        Frame::Resize { cols, rows } => worker.resize(cols, rows),
                        Frame::File { name, hex, last, dropped } => {
                            let piece = rpc::decode_hex(&hex).unwrap_or_default();
                            if let Some(bytes) = incoming.piece(&piece, last) {
                                paste_file(&worker, issue, &name, &bytes, dropped);
                            }
                        }
                        Frame::Paths { paths } => paste_dropped_paths(&worker, issue, &paths).await,
                        _ => {}
                    }
                }
                Ok(None) | Err(_) => return,
            },
        }
    }
    // Everything the worker printed before it ended, then the end marker.
    while let Ok(chunk) = live.try_recv() {
        if send_chunk(&mut write, chunk).await.is_err() {
            return;
        }
    }
    let code = worker.exited().flatten();
    let _ = write_message(&mut write, &Frame::Exit { code }).await;
}

/// Stage images through the same agent-specific input as clipboard images. Other paths,
/// including directories, can be pasted directly when the agent runs on this machine.
async fn paste_dropped_paths(worker: &PtyWorker, issue: &str, paths: &[String]) {
    for dropped in paths {
        let path = Path::new(dropped);
        if crate::paste_file::image_media_type(path).is_some()
            && let Some(bytes) = read_dropped_file(path).await
        {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            paste_file(worker, issue, &name, &bytes, false);
        } else {
            paste_paths(worker, issue, std::slice::from_ref(dropped));
        }
    }
}

/// Keeps a pasted file in this machine's temporary folder and pastes its path into the agent.
fn paste_file(worker: &PtyWorker, issue: &str, name: &str, bytes: &[u8], dropped: bool) {
    let result = if dropped {
        let dir = std::env::temp_dir().join(crate::paste_file::FOLDER);
        crate::paste_file::save(&dir, name, bytes)
            .map(|path| paste_paths(worker, issue, &[path.to_string_lossy().into_owned()]))
    } else {
        worker.paste_image(issue, name, bytes)
    };
    if let Err(e) = result {
        tracing::warn!(
            event = "control.paste_file_failed",
            issue,
            error = %e,
            "pasted file could not be sent"
        );
    }
}

/// Pastes file paths into the agent's prompt, as the agents take them (`paste_file::paste`).
fn paste_paths(worker: &PtyWorker, issue: &str, paths: &[String]) {
    let keys = crate::paste_file::paste(paths, worker.bracketed_paste(), cfg!(windows));
    if !keys.is_empty() {
        crate::typed_line::note(issue, &keys);
        let _ = worker.write_input(&keys);
    }
}

/// Sends the worker's size and then its current screen (after a terminal reset with `reset`);
/// returns the output and size changes that follow the screen, in the terminal's order.
async fn send_screen<W: AsyncWrite + Unpin>(
    write: &mut W,
    worker: &PtyWorker,
    reset: bool,
) -> Result<tokio::sync::broadcast::Receiver<crate::pty_host::Chunk>, ()> {
    let view = worker.view();
    let (cols, rows) = view.size;
    write_message(write, &Frame::Size { cols, rows })
        .await
        .map_err(|_| ())?;
    let mut bytes = if reset { RESET.to_vec() } else { Vec::new() };
    bytes.extend(view.screen);
    if !bytes.is_empty() {
        send_output(write, &bytes).await.map_err(|_| ())?;
    }
    Ok(view.live)
}

/// How long the satellite may take to open a worker's stream for an instruction.
const REMOTE_OPEN: Duration = Duration::from_secs(15);

/// Writes an instruction into a running worker's terminal (#883): the text as one line, then
/// Enter, the way a human types it. Refused while a human left unsent text in the input line
/// (`typed_line`), so nothing is glued to a half message. A worker on a satellite gets it over
/// its bridge like a typing viewer's keys.
pub(crate) async fn instruct(hub: &Hub, issue: &str, text: &str) -> Reply {
    let Some(line) = rpc::instruction_line(text) else {
        return Reply::Error {
            message: format!(
                "an instruction needs 1 to {} characters",
                rpc::MAX_INSTRUCTION
            ),
        };
    };
    if crate::typed_line::pending(issue) {
        return Reply::Error {
            message: format!("{}; send or clear it first", rpc::HALF_TYPED),
        };
    }
    if let Some(worker) = hub.worker(issue) {
        // The text now, the Enter on its own after a pause and checked on the screen.
        return match crate::submit::type_line(&worker, hub.agent_of(issue), issue, &line) {
            Ok(()) => Reply::Ok,
            Err(_) => Reply::Error {
                message: format!("cannot write to the worker for {issue}"),
            },
        };
    }
    let keys = crate::typed_line::keys(hub.agent_of(issue), &line);
    let Some(link) = hub.remote_link(issue) else {
        return Reply::Error {
            message: format!("no running worker for {issue}"),
        };
    };
    match tokio::time::timeout(REMOTE_OPEN, instruct_remote(&link, issue, &keys)).await {
        Ok(Ok(())) => Reply::Ok,
        Ok(Err(message)) => Reply::Error { message },
        Err(_) => Reply::Error {
            message: "satellite not reachable: timed out".into(),
        },
    }
}

/// How long a satellite may take to end a worker on the user's request.
const REMOTE_KILL: Duration = Duration::from_secs(20);

/// `stop` or `cancel` (#352, #884): a local worker as [`answer`] ends it; a worker on a
/// satellite through its bridge (#2891), its end noted first so the next remote poll settles it
/// as the user's stop instead of starting it again.
pub(crate) async fn steer(hub: &Hub, request: &Request, issue: &str) -> Reply {
    let reply = answer(request, hub);
    if reply == Reply::Ok {
        return reply;
    }
    let Some(link) = hub.remote_link(issue) else {
        return reply;
    };
    hub.note_remote_steer(issue, matches!(request, Request::Cancel { .. }));
    let kill = Request::Kill {
        issue: issue.to_owned(),
    };
    let ended = tokio::time::timeout(
        REMOTE_KILL,
        gitoodo_core::satellite_client::call_once(&link, &kill),
    )
    .await;
    match ended {
        Ok(Ok(Reply::Ok)) => Reply::Ok,
        failed => {
            hub.forget_remote_steer(issue);
            let message = match failed {
                Ok(Ok(Reply::Error { message }) | Err(message)) => message,
                Ok(Ok(_)) => "unexpected reply from the satellite".to_owned(),
                Err(_) => "satellite not reachable: timed out".to_owned(),
            };
            Reply::Error { message }
        }
    }
}

/// Soft pause (`on`) or resume of a local worker (#884): the agent gets the matching line the
/// way an instruction reaches it, so a half-typed input blocks it just the same; only once the
/// line is in does the dispatcher mark the worker held (no hang watch) or watch it again.
/// Satellite workers are steered on the satellite and answer `error` here.
pub(crate) async fn hold(hub: &Hub, issue: &str, on: bool) -> Reply {
    if hub.worker(issue).is_none() {
        return Reply::Error {
            message: format!("no running worker for {issue}"),
        };
    }
    if hub.is_held(issue) == Some(on) {
        return Reply::Ok;
    }
    let text = if on {
        rpc::HOLD_INSTRUCTION
    } else {
        rpc::RESUME_INSTRUCTION
    };
    let reply = instruct(hub, issue, text).await;
    if reply == Reply::Ok {
        hub.set_held(issue, on);
    }
    reply
}

async fn instruct_remote(
    link: &gitoodo_core::orchestration::dispatch::satellite::Link,
    issue: &str,
    keys: &[u8],
) -> Result<(), String> {
    let session = gitoodo_core::satellite_client::Session::open(link).await?;
    let (read, mut write) = session.split();
    let attach = Request::Attach {
        issue: issue.to_owned(),
        interactive: true,
        sizing: false,
    };
    write_message(&mut write, &attach)
        .await
        .map_err(|e| format!("satellite not reachable: {e}"))?;
    // The first line tells whether the stream is open: a frame, or a refusal.
    let mut reader = BufReader::new(read);
    let first =
        read_message::<serde_json::Value, _>(&mut reader, gitoodo_core::service_rpc::MAX_REPLY)
            .await
            .map_err(|e| format!("satellite not reachable: {e}"))?
            .ok_or("satellite closed the stream")?;
    if let Ok(Reply::Error { message }) = serde_json::from_value::<Reply>(first) {
        return Err(message);
    }
    for (bytes, pause) in [(keys, true), (b"\r".as_slice(), false)] {
        let frame = Frame::Input {
            hex: rpc::encode_hex(bytes),
        };
        write_message(&mut write, &frame)
            .await
            .map_err(|e| format!("satellite not reachable: {e}"))?;
        if pause {
            tokio::time::sleep(SUBMIT_DELAY).await;
        }
    }
    // Let the bridge deliver the last frame before it closes.
    tokio::time::sleep(SUBMIT_DELAY).await;
    Ok(())
}

/// Full terminal reset (RIS) before a screen that is sent again.
const RESET: &[u8] = b"\x1bc";

/// One step of the stream: output, or the terminal's new size where it happened in the output.
async fn send_chunk<W: AsyncWrite + Unpin>(
    write: &mut W,
    chunk: crate::pty_host::Chunk,
) -> std::io::Result<()> {
    match chunk {
        crate::pty_host::Chunk::Output(bytes) => send_output(write, &bytes).await,
        crate::pty_host::Chunk::Size(cols, rows) => {
            write_message(write, &Frame::Size { cols, rows }).await
        }
    }
}

async fn send_output<W: AsyncWrite + Unpin>(write: &mut W, bytes: &[u8]) -> std::io::Result<()> {
    let frame = Frame::Output {
        hex: rpc::encode_hex(bytes),
    };
    write_message(write, &frame).await
}

/// Passes the attach stream of a worker on a satellite through to a local viewer. The satellite
/// is asked for an interactive stream; this side decides what reaches it, so an older satellite
/// that knows no read-only mode still never sees a read-only viewer's keys. Ends when either side
/// does.
pub async fn relay<R, W, SR, SW>(
    issue: &str,
    interactive: bool,
    sizing: bool,
    mut reader: BufReader<R>,
    mut write: W,
    satellite_read: SR,
    mut satellite_write: SW,
) where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
    SR: AsyncRead + Unpin,
    SW: AsyncWrite + Unpin,
{
    let mut mode = ViewMode::new(issue, interactive, sizing);
    let request = Request::Attach {
        issue: issue.to_owned(),
        interactive: true,
        sizing: false,
    };
    if let Err(e) = write_message(&mut satellite_write, &request).await {
        let message = format!("satellite not reachable: {e}");
        let _ = write_message(&mut write, &Reply::Error { message }).await;
        return;
    }
    let mut satellite = BufReader::new(satellite_read);
    let mut input_line = Vec::new();
    let mut satellite_line = Vec::new();
    loop {
        tokio::select! {
            line = read_stream_message::<serde_json::Value, _>(&mut satellite, &mut satellite_line, gitoodo_core::service_rpc::MAX_REPLY) => {
                let Ok(Some(line)) = line else { return };
                let last = matches!(
                    serde_json::from_value::<Frame>(line.clone()),
                    Ok(Frame::Exit { .. })
                ) || serde_json::from_value::<Reply>(line.clone()).is_ok();
                if write_message(&mut write, &line).await.is_err() || last {
                    return;
                }
            }
            input = read_stream_message::<Frame, _>(&mut reader, &mut input_line, MAX_REQUEST) => match input {
                Ok(Some(frame)) => {
                    if !mode.admits(&frame) {
                        continue;
                    }
                    if let Frame::Input { hex } = &frame
                        && let Some(bytes) = rpc::decode_hex(hex)
                    {
                        crate::typed_line::note(issue, &bytes);
                    }
                    // Dropped files are on this machine, not the satellite's: they go along.
                    let frames = match frame {
                        Frame::Paths { paths } => dropped_files(&paths).await,
                        frame => vec![frame],
                    };
                    for frame in frames {
                        if write_message(&mut satellite_write, &frame).await.is_err() {
                            return;
                        }
                    }
                }
                Ok(None) | Err(_) => return,
            },
        }
    }
}

/// Dropped files for a worker on another machine: each readable file as `File` frames (folders
/// and files over `MAX_PASTE_FILE` are left out). Images use the clipboard attachment route.
async fn dropped_files(paths: &[String]) -> Vec<Frame> {
    let mut frames = Vec::new();
    for path in paths {
        let path = Path::new(path);
        let Some(bytes) = read_dropped_file(path).await else {
            continue;
        };
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let paste_as_path = crate::paste_file::image_media_type(path).is_none();
        frames.extend(rpc::file_frames(&name, &bytes, paste_as_path));
    }
    frames
}

async fn read_dropped_file(path: &Path) -> Option<Vec<u8>> {
    let meta = tokio::fs::metadata(path).await.ok()?;
    if !meta.is_file() || meta.len() > MAX_PASTE_FILE as u64 {
        return None;
    }
    let mut bytes = Vec::new();
    tokio::fs::File::open(path)
        .await
        .ok()?
        .take(MAX_PASTE_FILE as u64 + 1)
        .read_to_end(&mut bytes)
        .await
        .ok()?;
    (bytes.len() <= MAX_PASTE_FILE).then_some(bytes)
}

#[cfg(unix)]
pub type Listener = tokio::net::UnixListener;

/// This user's named pipe: the instance waiting for the next client.
#[cfg(windows)]
pub struct Listener {
    name: String,
    next: tokio::net::windows::named_pipe::NamedPipeServer,
}

/// Binds the socket (0600 in a 0700 folder); refuses when another dispatcher answers on it.
///
/// # Errors
/// The folder or socket cannot be set up.
#[cfg(unix)]
pub fn listen(socket: &std::path::Path) -> Result<Listener, String> {
    use std::os::unix::fs::PermissionsExt as _;
    if let Some(dir) = socket.parent() {
        crate::classifier::create_private_dir(dir)?;
    }
    if std::os::unix::net::UnixStream::connect(socket).is_ok() {
        return Err(format!(
            "another dispatcher already listens on {}",
            socket.display()
        ));
    }
    let _ = std::fs::remove_file(socket);
    let listener = tokio::net::UnixListener::bind(socket)
        .map_err(|e| format!("socket {}: {e}", socket.display()))?;
    std::fs::set_permissions(socket, std::fs::Permissions::from_mode(0o600))
        .map_err(|e| format!("socket {}: {e}", socket.display()))?;
    Ok(listener)
}

/// Creates the named pipe, openable only by the current user; refuses when another dispatcher
/// already owns it.
///
/// # Errors
/// The pipe cannot be created.
#[cfg(windows)]
pub fn listen(socket: &std::path::Path) -> Result<Listener, String> {
    let name = socket.to_string_lossy().into_owned();
    let next = gitoodo_pipe_security::create_private_pipe(&name, true)
        .map_err(|e| format!("pipe {name}: {e} (another dispatcher may own it)"))?;
    Ok(Listener { name, next })
}

#[cfg(unix)]
pub async fn serve(
    listener: Listener,
    hub: Arc<Hub>,
    fleet: crate::fleet::Fleet,
) -> Result<(), String> {
    loop {
        let (stream, _) = listener.accept().await.map_err(|e| e.to_string())?;
        tokio::spawn(handle(stream, Arc::clone(&hub), fleet.clone()));
    }
}

/// A named pipe serves one client per instance: the next instance is created before the
/// connected one is handed to its handler, so a client never finds the pipe missing.
#[cfg(windows)]
pub async fn serve(
    listener: Listener,
    hub: Arc<Hub>,
    fleet: crate::fleet::Fleet,
) -> Result<(), String> {
    let Listener { name, mut next } = listener;
    loop {
        next.connect().await.map_err(|e| e.to_string())?;
        let connected = std::mem::replace(
            &mut next,
            gitoodo_pipe_security::create_private_pipe(&name, false)
                .map_err(|e| format!("pipe {name}: {e}"))?,
        );
        tokio::spawn(handle(connected, Arc::clone(&hub), fleet.clone()));
    }
}

/// Start of [`request`]'s error when no dispatcher answers on the socket.
pub const UNREACHABLE: &str = "dispatcher not reachable";

/// One request/reply exchange with the running dispatcher (`gitoodo ask`, `gitoodo hook`).
///
/// # Errors
/// No dispatcher is running, or the exchange failed.
pub async fn request(request: &Request) -> Result<Reply, String> {
    let socket = rpc::socket_path()?;
    let work = async {
        let stream = gitoodo_core::dispatcher_client::connect(&socket)
            .await
            .map_err(|e| format!("{UNREACHABLE} at {}: {e}", socket.display()))?;
        let (read, mut write) = tokio::io::split(stream);
        write_message(&mut write, request)
            .await
            .map_err(|e| e.to_string())?;
        let mut reader = BufReader::new(read);
        read_message::<Reply, _>(&mut reader, gitoodo_core::service_rpc::MAX_REPLY)
            .await
            .map_err(|e| e.to_string())?
            .ok_or_else(|| "dispatcher closed the connection".to_owned())
    };
    let timeout = if matches!(request, Request::Worker { .. }) {
        120
    } else if matches!(request, Request::Recheck { .. }) {
        // The dispatcher answers after its usage query, at the latest after 30 seconds.
        40
    } else if matches!(request, Request::WakeDesktop { .. }) {
        crate::dispatcher::desktop::REMOTE_WAKE_SECS + REQUEST_TIMEOUT.as_secs()
    } else if matches!(request, Request::Instruct { .. }) {
        // Allow the remote delivery timeout to return its result first.
        20
    } else {
        10
    };
    tokio::time::timeout(Duration::from_secs(timeout), work)
        .await
        .map_err(|_| "dispatcher did not answer".to_owned())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    async fn frame<R: AsyncRead + Unpin>(reader: &mut BufReader<R>) -> Frame {
        tokio::time::timeout(
            Duration::from_secs(10),
            read_message::<Frame, _>(reader, MAX_REQUEST),
        )
        .await
        .expect("frame in time")
        .expect("readable")
        .expect("open")
    }

    /// Reads frames until one whose output contains `text`, an exit or the end; the output seen.
    #[cfg(unix)]
    async fn until<R: AsyncRead + Unpin>(reader: &mut BufReader<R>, text: &str) -> (String, bool) {
        let mut seen = String::new();
        loop {
            match frame(reader).await {
                Frame::Output { hex } => {
                    seen.push_str(&String::from_utf8_lossy(&rpc::decode_hex(&hex).unwrap()));
                    if seen.contains(text) {
                        return (seen, false);
                    }
                }
                Frame::Exit { .. } => return (seen, true),
                _ => {}
            }
        }
    }

    // `sh` runs on Unix only (#1682).
    #[cfg(unix)]
    fn sh(script: &str) -> Arc<PtyWorker> {
        let spec = crate::pty_host::SpawnSpec {
            program: "sh".into(),
            args: vec!["-c".into(), script.into()],
            cwd: std::env::temp_dir(),
            env: Vec::new(),
            clean_env: false,
            agent: None,
            transcript: None,
        };
        Arc::new(PtyWorker::spawn(&spec).expect("spawn"))
    }

    /// A worker restarted while a viewer watches (hang, steering): the stream goes on with the
    /// new process after a terminal reset; only a worker that is really gone sends the exit.
    #[cfg(unix)]
    #[tokio::test]
    async fn an_attached_viewer_follows_a_restarted_worker() {
        let old = sh("echo first; sleep 60");
        let current = Arc::new(std::sync::Mutex::new(Arc::clone(&old)));
        let follow = {
            let current = Arc::clone(&current);
            move || Some(Arc::clone(&current.lock().unwrap()))
        };
        let (client, server) = tokio::io::duplex(1 << 16);
        let (server_read, server_write) = tokio::io::split(server);
        let (client_read, _client_write) = tokio::io::split(client);
        let start = Arc::clone(&old);
        let viewer = tokio::spawn(async move {
            pump(
                &start,
                BufReader::new(server_read),
                server_write,
                "o/r#1",
                false,
                false,
                follow,
            )
            .await;
        });
        let mut reader = BufReader::new(client_read);
        let (seen, exited) = until(&mut reader, "first").await;
        assert!(!exited, "{seen}");
        // The restart: the new process is the issue's worker before the old one ends.
        let new = sh("echo second; sleep 60");
        *current.lock().unwrap() = Arc::clone(&new);
        old.kill();
        let (seen, exited) = until(&mut reader, "second").await;
        assert!(!exited, "a restart is not the worker's end: {seen}");
        assert!(
            seen.contains("\x1bc"),
            "the screen is reset for the new process"
        );
        // Really gone: no other worker for the issue.
        new.kill();
        let (_, exited) = until(&mut reader, "never").await;
        assert!(exited);
        viewer.await.unwrap();
    }

    /// The dispatcher sends each agent's clipboard input to the detached worker host. An
    /// unreadable drop stays a bracketed path, and a watching viewer cannot paste or drop files.
    #[cfg(unix)]
    #[tokio::test]
    async fn clipboard_image_reaches_workers_through_the_dispatcher() {
        images_reach_workers_through_the_dispatcher(false).await;
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn dropped_image_reaches_workers_through_the_satellite_relay() {
        images_reach_workers_through_the_dispatcher(true).await;
    }

    #[cfg(unix)]
    async fn images_reach_workers_through_the_dispatcher(remote_drop: bool) {
        use gitoodo_core::agent::AgentKind;
        use gitoodo_core::orchestration::dispatch::handover::{self, HostSpec};
        use std::os::unix::fs::PermissionsExt as _;

        for agent in [AgentKind::ClaudeCode, AgentKind::Codex, AgentKind::Gemini] {
            let dir = tempfile::tempdir().unwrap();
            let program = dir.path().join("terminal-fixture");
            std::fs::write(
                &program,
                "#!/bin/sh\nstty -echo -icanon\nprintf '\\033[?2004hready\\n'\nexec cat -v\n",
            )
            .unwrap();
            std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700)).unwrap();
            let id = handover::new_host_id().unwrap();
            let socket = handover::host_socket(dir.path(), &id);
            let host = tokio::spawn(crate::worker_host::host(HostSpec {
                program: program.to_string_lossy().into_owned(),
                args: Vec::new(),
                cwd: dir.path().into(),
                env: Vec::new(),
                clean_env: true,
                agent: Some(agent),
                transcript: None,
                socket: socket.clone(),
                runs_dir: dir.path().into(),
                host_id: id.clone(),
                orphan_secs: 60,
                supervisor_pid: None,
            }));
            let info = tokio::time::timeout(Duration::from_secs(10), async {
                loop {
                    if let Some(info) = gitoodo_core::worker_host_client::info(&socket).await {
                        break info;
                    }
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
            })
            .await
            .unwrap();
            let gemini = agent == AgentKind::Gemini;
            let worker = Arc::new(
                PtyWorker::attach_host(
                    crate::pty_host::HostRef {
                        id,
                        socket,
                        pid: Some(info.pid),
                    },
                    info.agent_pid,
                    gemini,
                )
                .unwrap(),
            );
            if remote_drop {
                check_remote_drop(&worker, gemini).await;
            } else {
                check_worker_paste(&worker, gemini).await;
            }
            host.await.unwrap().unwrap();
        }
    }

    #[cfg(unix)]
    async fn check_remote_drop(worker: &Arc<PtyWorker>, gemini: bool) {
        let viewer_dir = tempfile::tempdir().unwrap();
        let source = viewer_dir.path().join("Mein Bild.PNG");
        let image = vec![7u8; rpc::INPUT_CHUNK * 2 + 5];
        std::fs::write(&source, &image).unwrap();
        let (client, dispatcher) = tokio::io::duplex(1 << 16);
        let (relay_end, satellite) = tokio::io::duplex(1 << 16);
        let (client_read, mut client_write) = tokio::io::split(client);
        let (dispatcher_read, dispatcher_write) = tokio::io::split(dispatcher);
        let (relay_read, relay_write) = tokio::io::split(relay_end);
        let (satellite_read, satellite_write) = tokio::io::split(satellite);
        let bridge = tokio::spawn(relay(
            "o/r#1",
            true,
            false,
            BufReader::new(dispatcher_read),
            dispatcher_write,
            relay_read,
            relay_write,
        ));
        let pumped = Arc::clone(worker);
        let host = tokio::spawn(async move {
            let mut reader = BufReader::new(satellite_read);
            assert!(matches!(
                gitoodo_core::service_rpc::read_message::<Request, _>(&mut reader, MAX_REQUEST)
                    .await
                    .unwrap(),
                Some(Request::Attach {
                    interactive: true,
                    ..
                })
            ));
            pump(
                &pumped,
                reader,
                satellite_write,
                "o/r#1",
                true,
                false,
                || None,
            )
            .await;
        });
        let mut reader = BufReader::new(client_read);
        until(&mut reader, "ready").await;
        write_message(
            &mut client_write,
            &Frame::Paths {
                paths: vec![source.to_string_lossy().into_owned()],
            },
        )
        .await
        .unwrap();
        write_message(
            &mut client_write,
            &Frame::Input {
                hex: rpc::encode_hex(b"end-of-input\r"),
            },
        )
        .await
        .unwrap();
        let (seen, _) = until(&mut reader, "end-of-input").await;
        let (before, path) = seen.rsplit_once("^[[200~").unwrap();
        let (path, _) = path.split_once("^[[201~").unwrap();
        let kept = std::fs::read(path);
        let _ = std::fs::remove_file(path);
        worker.kill();
        drop(client_write);
        bridge.await.unwrap();
        host.await.unwrap();
        assert!(path.ends_with("-Mein_Bild.PNG"), "{seen:?}");
        assert_eq!(kept.unwrap(), image);
        assert_eq!(before.ends_with(" @"), gemini, "{seen:?}");
        if gemini {
            let dir = std::path::Path::new(path).parent().unwrap();
            assert!(
                dir.file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with("gitoodo-paste-")
            );
        }
    }

    #[cfg(unix)]
    async fn check_worker_paste(worker: &Arc<PtyWorker>, gemini: bool) {
        let (client, server) = tokio::io::duplex(1 << 16);
        let (server_read, server_write) = tokio::io::split(server);
        let (client_read, mut client_write) = tokio::io::split(client);
        let pumped = Arc::clone(worker);
        let viewer = tokio::spawn(async move {
            pump(
                &pumped,
                BufReader::new(server_read),
                server_write,
                "o/r#1",
                false,
                false,
                || None,
            )
            .await;
        });
        let mut reader = BufReader::new(client_read);
        until(&mut reader, "ready").await;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        while !worker.bracketed_paste() && tokio::time::Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let image = vec![7u8; rpc::INPUT_CHUNK * 2 + 5];
        let dropped = Frame::Paths {
            paths: vec!["/tmp/Mein Bild.png".into()],
        };
        // Watching: nothing arrives.
        write_message(&mut client_write, &dropped).await.unwrap();
        let mut frames = vec![Frame::Mode { interactive: true }, dropped];
        frames.extend(rpc::file_frames("Bildschirmfoto.png", &image, false));
        frames.push(Frame::Input {
            hex: rpc::encode_hex(b"\r"),
        });
        for frame in &frames {
            write_message(&mut client_write, frame).await.unwrap();
        }
        let (seen, _) = until(&mut reader, "Bildschirmfoto.png^[[201~ \r\n").await;
        assert_eq!(seen.matches("Mein").count(), 1, "{seen}");
        let dropped_path = "^[[200~/tmp/Mein\\ Bild.png^[[201~ ";
        let start = seen.rfind("^[[200~").unwrap() + "^[[200~".len();
        let end = seen.rfind("^[[201~").unwrap();
        let kept = std::path::PathBuf::from(&seen[start..end]);
        let directory = kept.parent().unwrap();
        assert_eq!(
            std::fs::read(&kept).unwrap_or_else(|error| panic!("{kept:?}: {error}: {seen:?}")),
            image
        );
        let _ = std::fs::remove_file(&kept);
        worker.kill();
        drop(client_write);
        viewer.await.unwrap();
        let before = &seen[..start - "^[[200~".len()];
        let (_, separator) = before
            .split_once(dropped_path)
            .unwrap_or_else(|| panic!("{seen}"));
        assert_eq!(separator, if gemini { " @" } else { "" }, "{seen}");
        if gemini {
            assert!(
                directory
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with("gitoodo-paste-")
            );
        } else {
            assert_eq!(
                directory,
                std::env::temp_dir().join(crate::paste_file::FOLDER)
            );
        }
    }

    /// #749: a stop from the overview is logged on arrival and with its outcome; a worker's
    /// pull request names its action but never its text.
    #[test]
    fn handoffs_are_logged_on_arrival_and_with_their_outcome() {
        let lines = gitoodo_core::logging::capture_json("dispatcher", || {
            let stop = Request::Stop {
                issue: "acc/o/r#7".into(),
            };
            Handoff::received(&stop).applied(&Reply::Error {
                message: "no running worker for acc/o/r#7".into(),
            });
            let pr = Request::Worker {
                capability: rpc::WorkerCapability("cap-secret-value".into()),
                issue: "acc/o/r#8".into(),
                cwd: "/w".into(),
                action: rpc::WorkerAction::Pr {
                    title: Some("private title".into()),
                    body: None,
                    replace: false,
                    replies: None,
                },
            };
            Handoff::received(&pr).applied(&Reply::Ok);
        });
        let events: Vec<(&str, &str)> = lines
            .iter()
            .map(|l| {
                (
                    l["event"].as_str().unwrap_or_default(),
                    l["level"].as_str().unwrap_or_default(),
                )
            })
            .collect();
        assert_eq!(
            events,
            [
                ("control.received", "info"),
                ("control.applied", "info"),
                ("control.received", "info"),
                ("control.applied", "info"),
            ]
        );
        assert_eq!(lines[0]["ctx"]["cmd"], "stop");
        assert_eq!(lines[0]["issue"], "acc/o/r#7");
        assert_eq!(lines[1]["ctx"]["result"], "error");
        assert!(lines[1]["ctx"]["duration_ms"].is_u64());
        assert_eq!(lines[2]["ctx"]["action"], "pr");
        assert_eq!(lines[3]["ctx"]["result"], "ok");
        let all = serde_json::to_string(&lines).unwrap_or_default();
        assert!(!all.contains("private title"), "{all}");
        assert!(!all.contains("cap-secret-value"), "{all}");
    }
}
