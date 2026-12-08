//! Live terminal of dispatcher workers (#306). Thin layer over `gitoodo_core::dispatcher_client`:
//! the app lists the running workers, attaches to one and streams its terminal to the webview
//! through a Tauri channel; keystrokes and size changes go back by session id. A dispatcher that
//! is not running is a normal state (`offline`), not an error. The status bar reads the agent
//! usage the dispatcher tracks (#307). The channel is a Unix socket, on Windows a named pipe (#354).
//!
//! Worker dashboard: a session is read-only unless the view asks to type (`interactive`), and
//! the switch is enforced twice, here and by the dispatcher. Everything shown passes the log
//! redaction (`gitoodo_core::logging::live`). Preview sessions (the dashboard's tiles) get their
//! output in batches of [`PREVIEW_MS`], so many tiles stay cheap for the webview.

use crate::error::CmdError;
use gitoodo_core::dispatcher_rpc::{DispatcherStatus, WorkerInfo};
use serde::Serialize;
use tauri::ipc::Channel;

/// Whether the dispatcher can be reached from this app.
#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Availability {
    Running,
    /// No dispatcher listens (not started); the list is empty.
    Offline,
}

#[derive(Debug, Serialize)]
pub struct Workers {
    state: Availability,
    workers: Vec<WorkerInfo>,
}

impl Workers {
    /// The running workers; `None` when no dispatcher answered (#1895).
    pub(crate) fn running(self) -> Option<Vec<WorkerInfo>> {
        match self.state {
            Availability::Running => Some(self.workers),
            Availability::Offline => None,
        }
    }
}

/// Answer of [`dispatcher_status`]: `status` only while the dispatcher runs.
#[derive(Debug, Serialize)]
pub struct Status {
    pub(crate) state: Availability,
    status: Option<DispatcherStatus>,
}

/// One message on the terminal channel. Output bytes travel base64-encoded.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TerminalEvent {
    Output {
        data: String,
    },
    /// The worker terminal's size in cells; read-only views draw at it.
    Size {
        cols: u16,
        rows: u16,
    },
    /// The worker ended; the session is over.
    Exit {
        code: Option<u32>,
    },
    /// The worker is no longer running; the session is over.
    Refused,
    /// The connection ended (detached or the dispatcher stopped); the session is over.
    Closed,
}

fn terminal_error(reason: &'static str, message: String) -> CmdError {
    CmdError::Terminal { reason, message }
}

mod sessions {
    use gitoodo_core::dispatcher_client::AttachInput;
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::{Mutex, MutexGuard, OnceLock};

    static NEXT: AtomicU32 = AtomicU32::new(1);

    /// One attached view: its input handle, whether it may type right now, and whether the
    /// worker's terminal follows its size while it only watches (#869).
    #[derive(Clone)]
    pub struct Session {
        pub input: AttachInput,
        pub interactive: bool,
        pub sizing: bool,
    }

    fn map() -> MutexGuard<'static, HashMap<u32, Session>> {
        static MAP: OnceLock<Mutex<HashMap<u32, Session>>> = OnceLock::new();
        MAP.get_or_init(Mutex::default)
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn insert(input: AttachInput, interactive: bool, sizing: bool) -> u32 {
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        map().insert(
            id,
            Session {
                input,
                interactive,
                sizing,
            },
        );
        id
    }

    pub fn get(id: u32) -> Option<Session> {
        map().get(&id).cloned()
    }

    /// Switches a session between watching and typing; `false` when it is gone.
    pub fn set_interactive(id: u32, interactive: bool) -> bool {
        map().get_mut(&id).is_some_and(|s| {
            s.interactive = interactive;
            s.input.set_interactive(interactive)
        })
    }

    /// Dropping the last input handle detaches from the worker.
    pub fn remove(id: u32) {
        map().remove(&id);
    }
}

fn socket() -> Option<std::path::PathBuf> {
    gitoodo_core::dispatcher_rpc::socket_path()
        .map_err(|e| tracing::debug!(error = %e, "no dispatcher socket path"))
        .ok()
}

/// Running workers; `offline` when no dispatcher listens. Never fails, so the dashboard can
/// poll it quietly.
#[tauri::command]
pub async fn dispatcher_workers() -> Workers {
    #[cfg(feature = "test-access")]
    if let Some(show) = crate::test_showcase::current() {
        if crate::test_showcase::services_down() {
            return Workers {
                state: Availability::Offline,
                workers: Vec::new(),
            };
        }
        return Workers {
            state: Availability::Running,
            workers: show.workers(crate::test_access::FIXTURE_ACCOUNT_ID),
        };
    }
    {
        use gitoodo_core::service_rpc::ClientError;
        let offline = Workers {
            state: Availability::Offline,
            workers: Vec::new(),
        };
        let Some(socket) = socket() else {
            return offline;
        };
        match gitoodo_core::dispatcher_client::list_workers(&socket).await {
            Ok(workers) => Workers {
                state: Availability::Running,
                workers,
            },
            Err(ClientError::Unreachable(_)) => offline,
            Err(ClientError::Protocol(e)) => {
                tracing::warn!(error = %e, "dispatcher list failed");
                offline
            }
        }
    }
}

/// The status of a running dispatcher, `None` without one (usage-limit warnings, #759).
pub async fn current_status() -> Option<DispatcherStatus> {
    dispatcher_status().await.status
}

/// Agent usage and worker counts for the status bar; `offline` when no dispatcher listens.
/// Never fails, so the footer can poll it quietly.
#[tauri::command]
pub async fn dispatcher_status() -> Status {
    #[cfg(feature = "test-access")]
    if let Some(show) = crate::test_showcase::current() {
        if crate::test_showcase::services_down() {
            return Status {
                state: Availability::Offline,
                status: None,
            };
        }
        return Status {
            state: Availability::Running,
            status: show.dispatcher_status(),
        };
    }
    {
        use gitoodo_core::service_rpc::ClientError;
        let offline = Status {
            state: Availability::Offline,
            status: None,
        };
        let Some(socket) = socket() else {
            return offline;
        };
        match gitoodo_core::dispatcher_client::status(&socket).await {
            Ok(status) => Status {
                state: Availability::Running,
                status: Some(status),
            },
            Err(ClientError::Unreachable(_)) => offline,
            Err(ClientError::Protocol(e)) => {
                tracing::warn!(error = %e, "dispatcher status failed");
                offline
            }
        }
    }
}

/// Answer of [`queue_wait_metrics`]: `waits` only from a running dispatcher that keeps them.
#[derive(Debug, Serialize)]
pub struct QueueWaitReport {
    state: QueueWaitState,
    waits: Option<gitoodo_core::metrics::queue_wait::QueueWaits>,
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum QueueWaitState {
    Running,
    /// No dispatcher listens: no data, never zero.
    Offline,
    /// The dispatcher is older and does not keep its queue waits.
    Unsupported,
}

/// Instants of the showcase (test app): a dispatcher that ran every week and picked up a few
/// issues each day, so the overview tile has figures to show.
#[cfg(feature = "test-access")]
fn showcase_queue_waits(now: i64) -> gitoodo_core::metrics::queue_wait::History {
    let mut history = gitoodo_core::metrics::queue_wait::History::default();
    let day = 86_400_000;
    for d in (0..28).rev() {
        let at = now - d * day;
        let minutes = u64::try_from(3 + (d * 7) % 11).unwrap_or(3);
        history.record(at - 3_600_000, minutes * 60_000);
        history.record(at, minutes * 30_000);
    }
    history
}

/// Queue waiting time per week (#483): the waits the running dispatcher measured, bucketed into
/// `weeks` (local week starts as RFC 3339 instants, oldest first) up to `end`. Without a
/// dispatcher, or from one that does not keep its waits, there is no data. Never fails, so the
/// overview can ask quietly.
#[tauri::command]
pub async fn queue_wait_metrics(weeks: Vec<String>, end: String) -> QueueWaitReport {
    use time::OffsetDateTime;
    use time::format_description::well_known::Rfc3339;
    let parse = |v: &str| OffsetDateTime::parse(v, &Rfc3339).ok();
    let none = |state| QueueWaitReport { state, waits: None };
    let (Some(starts), Some(end)) = (
        weeks.iter().map(|w| parse(w)).collect::<Option<Vec<_>>>(),
        parse(&end),
    ) else {
        return none(QueueWaitState::Unsupported);
    };
    #[cfg(feature = "test-access")]
    if crate::test_showcase::current().is_some() {
        let now = i64::try_from(end.unix_timestamp_nanos() / 1_000_000).unwrap_or(0);
        return QueueWaitReport {
            state: QueueWaitState::Running,
            waits: Some(gitoodo_core::metrics::queue_wait::weekly(
                &showcase_queue_waits(now),
                &starts,
                end,
            )),
        };
    }
    use gitoodo_core::service_rpc::ClientError;
    let Some(socket) = socket() else {
        return none(QueueWaitState::Offline);
    };
    match gitoodo_core::dispatcher_client::queue_waits(&socket).await {
        Ok(history) => QueueWaitReport {
            state: QueueWaitState::Running,
            waits: Some(gitoodo_core::metrics::queue_wait::weekly(
                &history, &starts, end,
            )),
        },
        Err(ClientError::Unreachable(_)) => none(QueueWaitState::Offline),
        Err(ClientError::Protocol(e)) => {
            tracing::debug!(error = %e, "dispatcher keeps no queue waits");
            none(QueueWaitState::Unsupported)
        }
    }
}

/// "Resume now" for an agent paused at its usage limit: the dispatcher asks the agent's usage
/// source again and answers with its status after that query (new workers start again when the
/// limit is gone). Never fails: without a dispatcher, or from an older one that does not know the
/// request, the answer is the plain status.
#[tauri::command]
pub async fn dispatcher_recheck(agent: gitoodo_core::agent::AgentKind) -> Status {
    #[cfg(feature = "test-access")]
    if crate::test_showcase::current().is_some() {
        return dispatcher_status().await;
    }
    if let Some(socket) = socket() {
        match gitoodo_core::dispatcher_client::recheck(&socket, agent).await {
            Ok(status) => {
                return Status {
                    state: Availability::Running,
                    status: Some(status),
                };
            }
            Err(e) => tracing::warn!(error = %e, "dispatcher recheck failed"),
        }
    }
    dispatcher_status().await
}

/// "Check the machines again" for an issue that waits for a command: the dispatcher forgets the
/// workers' hand-backs of missing commands and probes the machines anew; the wait ends by itself
/// at the next round when a machine has them.
///
/// # Errors
/// [`CmdError`] when no dispatcher runs or it does not know the request (an older one).
#[tauri::command]
pub async fn dispatcher_recheck_tools() -> Result<(), crate::error::CmdError> {
    #[cfg(feature = "test-access")]
    if crate::test_showcase::current().is_some() {
        return Ok(());
    }
    use crate::error::CmdError;
    use gitoodo_core::service_rpc::ClientError;
    let socket = socket().ok_or_else(|| CmdError::Steering {
        reason: "dispatcher_offline",
        message: "no dispatcher runs".to_owned(),
    })?;
    gitoodo_core::dispatcher_client::recheck_tools(&socket)
        .await
        .map_err(|e| match e {
            ClientError::Unreachable(_) => CmdError::Steering {
                reason: "dispatcher_offline",
                message: "no dispatcher runs".to_owned(),
            },
            ClientError::Protocol(message) => CmdError::Steering {
                reason: "protocol",
                message: message.to_string(),
            },
        })
}

/// "Dismiss" on the note that chosen files were left in place on worker machine `host`
/// (changed there, so Gitoodo did not remove them): gone from the status at once, passed on to
/// the machine at its next check. The files themselves stay as they are.
///
/// # Errors
/// [`CmdError`] when no dispatcher runs or it does not know the request (an older one).
#[tauri::command]
pub async fn host_files_dismiss(
    host: String,
    paths: Vec<String>,
) -> Result<(), crate::error::CmdError> {
    use crate::error::CmdError;
    use gitoodo_core::service_rpc::ClientError;
    let socket = socket().ok_or_else(|| CmdError::Steering {
        reason: "dispatcher_offline",
        message: "no dispatcher runs".to_owned(),
    })?;
    gitoodo_core::dispatcher_client::files_dismiss(&socket, &host, paths)
        .await
        .map_err(|e| match e {
            ClientError::Unreachable(_) => CmdError::Steering {
                reason: "dispatcher_offline",
                message: "no dispatcher runs".to_owned(),
            },
            ClientError::Protocol(message) => CmdError::Steering {
                reason: "protocol",
                message: message.to_string(),
            },
        })
}

/// Output batches of preview sessions (the dashboard's tiles): at most one message per period
/// (10 frames a second keeps a spinner moving, many tiles stay cheap).
pub const PREVIEW_MS: u64 = 100;
/// Held-back output of a full view goes out after this idle pause.
const IDLE_FLUSH_MS: u64 = 40;

/// Attaches to the worker of `issue` (`account/owner/name#n`) and streams its terminal to
/// `on_event`; returns the session id for input, resize, mode and detach. Read-only unless
/// `interactive`; `preview` batches the output for small live tiles. `sizing`: a full view the
/// worker's terminal follows in size while it watches (#869); previews never set it.
#[tauri::command]
pub async fn dispatcher_attach(
    issue: String,
    interactive: Option<bool>,
    preview: Option<bool>,
    sizing: Option<bool>,
    on_event: Channel<TerminalEvent>,
) -> Result<u32, CmdError> {
    use gitoodo_core::dispatcher_client::attach;
    use gitoodo_core::service_rpc::ClientError;

    let interactive = interactive.unwrap_or(false);
    let sizing = sizing.unwrap_or(false) && !preview.unwrap_or(false);
    let protocol = |e: ClientError| match e {
        ClientError::Unreachable(e) => terminal_error("offline", e.to_string()),
        ClientError::Protocol(e) => terminal_error("protocol", e.to_string()),
    };
    // The showcase's sessions have a simulated terminal behind the real protocol (#915). A
    // person's own session (`own:<id>`, e.g. a release session, #1146) runs a real host even in
    // the test build, so its terminal is the real one.
    #[cfg(feature = "test-access")]
    let simulated = match crate::test_showcase::current()
        .filter(|_| gitoodo_core::own_session::id_of_key(&issue).is_none())
    {
        Some(show) => {
            let (client, server) = tokio::io::duplex(1 << 16);
            tauri::async_runtime::spawn(crate::test_showcase_dispatcher::serve(
                server,
                show.title_of(&issue),
            ));
            Some(
                gitoodo_core::dispatcher_client::attach_over(client, &issue, interactive, sizing)
                    .await
                    .map_err(protocol)?,
            )
        }
        None => None,
    };
    #[cfg(not(feature = "test-access"))]
    let simulated = None;
    // An own session (#991) runs under a host of its own: attach to it, not to the dispatcher.
    // A host that is gone (the agent ended and was taken, a reboot) is an ended session.
    let own = match crate::own_session::socket_of_key(&issue) {
        Some(Ok(socket)) => match gitoodo_core::dispatcher_client::attach_host(&socket).await {
            Ok(attached) => Some(attached),
            Err(ClientError::Unreachable(_)) => {
                let _ = on_event.send(TerminalEvent::Exit { code: None });
                return Ok(0);
            }
            Err(e) => return Err(protocol(e)),
        },
        Some(Err(())) => {
            let _ = on_event.send(TerminalEvent::Exit { code: None });
            return Ok(0);
        }
        None => None,
    };
    let (input, events) = match simulated.or(own) {
        Some(attached) => attached,
        None => {
            let socket = socket().ok_or_else(|| {
                terminal_error("offline", "the dispatcher socket is unknown".to_owned())
            })?;
            attach(&socket, &issue, interactive, sizing)
                .await
                .map_err(protocol)?
        }
    };
    let id = sessions::insert(input, interactive, sizing);
    let batch = if preview.unwrap_or(false) {
        PREVIEW_MS
    } else {
        0
    };
    tauri::async_runtime::spawn(async move {
        forward(events, batch, |message| on_event.send(message).is_ok()).await;
        sessions::remove(id);
    });
    Ok(id)
}

fn output_event(bytes: &[u8]) -> TerminalEvent {
    use base64::Engine as _;
    TerminalEvent::Output {
        data: base64::engine::general_purpose::STANDARD.encode(bytes),
    }
}

/// Moves the dispatcher's events to the view: output redacted, batched every `batch_ms` (0: as
/// it comes, with the held-back tail after a short idle pause). Ends when the stream ends or
/// `send` fails (the view is gone).
async fn forward(
    mut events: tokio::sync::mpsc::Receiver<gitoodo_core::dispatcher_client::Event>,
    batch_ms: u64,
    mut send: impl FnMut(TerminalEvent) -> bool,
) {
    use gitoodo_core::dispatcher_client::Event;
    use gitoodo_core::logging::live::StreamRedactor;
    use std::time::Duration;
    use tokio::time::Instant;

    let mut redactor = StreamRedactor::new();
    let mut ready: Vec<u8> = Vec::new();
    // When the collected output (or the held-back tail) goes out next.
    let mut due: Option<Instant> = None;
    loop {
        let event = match due {
            Some(at) => match tokio::time::timeout_at(at, events.recv()).await {
                Ok(event) => event,
                Err(_) => {
                    ready.extend(redactor.flush());
                    due = None;
                    if !ready.is_empty() && !send(output_event(&std::mem::take(&mut ready))) {
                        return;
                    }
                    continue;
                }
            },
            None => events.recv().await,
        };
        let Some(event) = event else {
            break;
        };
        let (message, last) = match event {
            Event::Output(bytes) => {
                ready.extend(redactor.push(&bytes));
                // A batch keeps every byte: an agent draws by moving the cursor, so a stream with
                // its older part cut off (the screen a tile attaches with) draws fragments only.
                if batch_ms > 0 {
                    due.get_or_insert_with(|| Instant::now() + Duration::from_millis(batch_ms));
                    continue;
                }
                if redactor.has_pending() {
                    due = Some(Instant::now() + Duration::from_millis(IDLE_FLUSH_MS));
                }
                if ready.is_empty() {
                    continue;
                }
                (output_event(&std::mem::take(&mut ready)), false)
            }
            Event::Size(cols, rows) => {
                // The output before the size change is drawn for the old size: it goes first,
                // the view applies the change exactly where the worker's terminal had it. The
                // redactor's held tail goes too but its last two words, which may be the start
                // of a secret and wait for the rest (or the idle pause) as before.
                ready.extend(redactor.release_words());
                due = redactor
                    .has_pending()
                    .then(|| Instant::now() + Duration::from_millis(IDLE_FLUSH_MS));
                if !ready.is_empty() && !send(output_event(&std::mem::take(&mut ready))) {
                    return;
                }
                (TerminalEvent::Size { cols, rows }, false)
            }
            Event::Exit(code) => (TerminalEvent::Exit { code }, true),
            Event::Refused(_) => (TerminalEvent::Refused, true),
            Event::Closed => (TerminalEvent::Closed, true),
        };
        if last {
            ready.extend(redactor.finish());
            if !ready.is_empty() && !send(output_event(&std::mem::take(&mut ready))) {
                return;
            }
        }
        // A failed send means the view is gone: detach.
        if !send(message) || last {
            return;
        }
    }
    ready.extend(redactor.finish());
    if !ready.is_empty() {
        let _ = send(output_event(&ready));
    }
    let _ = send(TerminalEvent::Closed);
}

/// Switches a session between watching and typing (typing while the session view's terminal has
/// the focus, #944).
#[tauri::command]
pub fn dispatcher_interactive(session: u32, interactive: bool) -> bool {
    sessions::set_interactive(session, interactive)
}

/// Keystrokes from the terminal view; ignored once the session ended or while it only watches.
#[tauri::command]
pub fn dispatcher_input(session: u32, data: String) {
    if let Some(s) = sessions::get(session).filter(|s| s.interactive) {
        s.input.send_input(data.as_bytes());
    }
}

/// A file pasted into the terminal view (an image, base64). The worker's machine keeps it and
/// inserts the attachment into the agent's prompt. `false` when it is not sent (no typing session,
/// invalid data or over `MAX_PASTE_FILE`).
#[tauri::command]
pub fn dispatcher_paste_file(session: u32, name: String, data: String) -> bool {
    use base64::Engine as _;
    let Some(s) = sessions::get(session).filter(|s| s.interactive) else {
        return false;
    };
    let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(data) else {
        return false;
    };
    bytes.len() <= gitoodo_core::dispatcher_rpc::MAX_PASTE_FILE && s.input.send_file(&name, &bytes)
}

/// Files dropped on the terminal view, as paths on this computer: the agent gets the paths (a
/// worker on a satellite gets copies of the files).
#[tauri::command]
pub fn dispatcher_paste_paths(session: u32, paths: Vec<String>) -> bool {
    sessions::get(session)
        .filter(|s| s.interactive)
        .is_some_and(|s| s.input.send_paths(paths))
}

/// Size of the terminal view in cells; the worker's terminal follows it while the view types or
/// is a full (sizing) view.
#[tauri::command]
pub fn dispatcher_resize(session: u32, cols: u16, rows: u16) {
    if let Some(s) = sessions::get(session).filter(|s| s.interactive || s.sizing) {
        s.input.resize(cols, rows);
    }
}

/// Leaves the terminal; the worker keeps running.
#[tauri::command]
pub fn dispatcher_detach(session: u32) {
    sessions::remove(session);
}

#[cfg(test)]
mod tests {
    use super::*;
    use gitoodo_core::dispatcher_client::Event;

    fn text(message: &TerminalEvent) -> String {
        use base64::Engine as _;
        match message {
            TerminalEvent::Output { data } => String::from_utf8(
                base64::engine::general_purpose::STANDARD
                    .decode(data)
                    .unwrap_or_default(),
            )
            .unwrap_or_default(),
            other => format!("{other:?}"),
        }
    }

    async fn run(events: Vec<Event>, batch_ms: u64) -> Vec<String> {
        let (tx, rx) = tokio::sync::mpsc::channel(64);
        for event in events {
            tx.send(event).await.unwrap();
        }
        drop(tx);
        let mut out = Vec::new();
        forward(rx, batch_ms, |m| {
            out.push(text(&m));
            true
        })
        .await;
        out
    }

    #[tokio::test]
    async fn live_output_is_redacted_before_it_reaches_the_view() {
        gitoodo_core::logging::redact::register_secret("view-secret-abcdef0123456789");
        let out = run(
            vec![
                Event::Output(b"remote set-url with view-secret-abcdef".to_vec()),
                Event::Output(b"0123456789 ok\r\n".to_vec()),
                Event::Size(100, 30),
                Event::Exit(Some(0)),
            ],
            0,
        )
        .await;
        let all = out.join("|");
        assert!(!all.contains("view-secret"), "{all}");
        assert!(all.contains("[redacted] ok"), "{all}");
        assert!(all.contains("Size { cols: 100, rows: 30 }"), "{all}");
        assert!(out.last().is_some_and(|l| l.contains("Exit")), "{all}");
    }

    /// A size change comes exactly where the worker's terminal had it, batched or not: the
    /// output drawn for the old size before it, the output for the new one after it (#905).
    #[tokio::test]
    async fn a_size_change_keeps_its_place_in_the_output() {
        for batch in [0, PREVIEW_MS] {
            let out = run(
                vec![
                    Event::Output(b"\x1b[H> the old frame drawn\x1b[K\x1b[?25h".to_vec()),
                    Event::Size(120, 40),
                    Event::Output(b"new frame".to_vec()),
                    Event::Exit(None),
                ],
                batch,
            )
            .await;
            let at = |s: &str| out.iter().position(|m| m.contains(s)).unwrap();
            // All but the last two words (here the trailing escape sequences) come before it.
            assert!(at("old frame drawn") < at("Size"), "{batch}: {out:?}");
            assert!(at("Size") < at("new frame"), "{batch}: {out:?}");
        }
    }

    /// A secret split around a size change is still redacted: the size sends only what the
    /// redactor released, never the start of the secret it holds back.
    #[tokio::test]
    async fn a_size_change_inside_a_secret_does_not_release_it() {
        gitoodo_core::logging::redact::register_secret("size-secret-abcdef0123456789");
        for batch in [0, PREVIEW_MS] {
            let out = run(
                vec![
                    Event::Output(b"line one\r\nset-url size-secret-abc".to_vec()),
                    Event::Size(100, 30),
                    Event::Output(b"def0123456789 ok\r\n".to_vec()),
                    Event::Exit(Some(0)),
                ],
                batch,
            )
            .await;
            let all = out.join("|");
            assert!(!all.contains("size-secret"), "{batch}: {all}");
            assert!(all.contains("[redacted] ok"), "{batch}: {all}");
            let at = |s: &str| out.iter().position(|m| m.contains(s)).unwrap();
            assert!(at("line one") < at("Size"), "{batch}: {all}");
        }
    }

    /// A character split over two reads of the terminal is never cut by the idle flush: the
    /// view gets it whole, not as replacement characters (#905).
    #[tokio::test]
    async fn an_idle_pause_inside_a_character_keeps_it_whole() {
        let (tx, rx) = tokio::sync::mpsc::channel(64);
        let rule = "─".repeat(8).into_bytes();
        let (head, tail) = rule.split_at(7);
        let (head, tail) = (head.to_vec(), tail.to_vec());
        let feeder = tokio::spawn(async move {
            tx.send(Event::Output(head)).await.unwrap();
            tokio::time::sleep(std::time::Duration::from_millis(IDLE_FLUSH_MS * 4)).await;
            tx.send(Event::Output(tail)).await.unwrap();
            tx.send(Event::Exit(None)).await.unwrap();
        });
        let mut out = Vec::new();
        forward(rx, 0, |m| {
            out.push(text(&m));
            true
        })
        .await;
        feeder.await.unwrap();
        let all = out.concat();
        assert!(all.contains(&"─".repeat(8)), "{out:?}");
        assert!(!all.contains('\u{fffd}'), "{out:?}");
    }

    #[tokio::test]
    async fn previews_get_their_output_in_batches() {
        let (tx, rx) = tokio::sync::mpsc::channel(64);
        let feeder = tokio::spawn(async move {
            for i in 0..20 {
                tx.send(Event::Output(format!("line {i}\r\n").into_bytes()))
                    .await
                    .unwrap();
            }
            tokio::time::sleep(std::time::Duration::from_millis(PREVIEW_MS * 2)).await;
            tx.send(Event::Exit(None)).await.unwrap();
        });
        let mut out = Vec::new();
        forward(rx, PREVIEW_MS, |m| {
            out.push(text(&m));
            true
        })
        .await;
        feeder.await.unwrap();
        // Twenty chunks arrive as one message, then the end.
        assert_eq!(out.len(), 2, "{out:?}");
        assert!(out[0].starts_with("line 0") && out[0].contains("line 19"));
    }

    /// The screen a tile attaches with comes whole, however large: cut to its newest part, the
    /// cursor moves in it would draw only scattered fragments.
    #[tokio::test]
    async fn a_large_preview_batch_keeps_its_beginning() {
        let (tx, rx) = tokio::sync::mpsc::channel(64);
        let mut screen = b"\x1b[H\x1b[J> Fix the preview\r\n".to_vec();
        screen.extend(std::iter::repeat_n(b'x', 200 * 1024));
        let size = screen.len();
        tx.send(Event::Output(screen)).await.unwrap();
        tx.send(Event::Output(b"\x1b[1;3Hfixed".to_vec()))
            .await
            .unwrap();
        drop(tx);
        let mut out = Vec::new();
        forward(rx, PREVIEW_MS, |m| {
            out.push(text(&m));
            true
        })
        .await;
        let all = out.concat();
        assert!(all.contains("> Fix the preview"), "{}", &all[..80]);
        assert!(all.len() > size, "{}", all.len());
        assert!(all.contains("fixed"));
    }
}
