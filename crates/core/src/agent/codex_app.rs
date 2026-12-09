//! Codex chat transport: drives `codex app-server` (Codex's own JSON-RPC protocol over stdio, the
//! same mode its editor integrations use) behind the same [`super::AgentChannel`] as Claude Code
//! and the ACP agents, so the orchestrator chat and the answer draft run on Codex without any
//! adapter program. Only the `codex` CLI the workers start is needed.
//!
//! Handshake: `initialize`, the `initialized` notification, then `thread/start` with the working
//! folder, the picked model, the instructions as developer instructions, a read-only sandbox, the
//! approval policy `untrusted` and `ephemeral` (nothing is kept in Codex's history, like Claude
//! Code's `--no-session-persistence`). A message is a `turn/start`; the streamed text
//! (`item/agentMessage/delta`), MCP tool calls (`item/started`, `item/completed`) and the end of the
//! turn (`turn/completed`) become [`ChatEvent`]s. Cancel is `turn/interrupt`.
//!
//! The same app server lists the models the settings offer ([`list_models`], `model/list`, see
//! [`super::catalog`]).
//!
//! Safety: the child gets the allowlisted environment of [`super::env`] (no API key; Codex runs
//! under the user's own `codex login`). Its shell tools are switched off for the session
//! (`-c features.shell_tool=false`, `-c features.unified_exec=false`), its sandbox is read-only,
//! and every approval Codex asks for (a command, a file change, more permissions) is declined;
//! only a tool call of an MCP server the client handed over (the orchestrator chat's
//! `gitoodo mcp`, #425) is accepted.

use super::catalog::ListedModel;
use super::env;
use super::session::{AgentChannel, AgentConfig, McpServer, PromptImage};
use crate::orchestrator_chat::{ChatEvent, Usage};
use async_trait::async_trait;
use serde_json::{Value, json};
use std::process::Stdio;
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::{Mutex, mpsc, watch};

type Emit = Arc<dyn Fn(ChatEvent) + Send + Sync>;
type Writer = Arc<Mutex<Box<dyn AsyncWrite + Send + Unpin>>>;

const INIT_ID: u64 = 1;
const THREAD_ID: u64 = 2;
const FIRST_TURN_ID: u64 = 3;

/// The settings every Codex chat runs with, as `-c` overrides of the user's own config: no shell
/// tools, so the chat can only write text and call the MCP tools it was given.
const SAFE_OVERRIDES: [&str; 2] = ["features.shell_tool=false", "features.unified_exec=false"];

/// The command line of the Codex chat: `codex app-server`, the safe overrides and each MCP
/// server as `mcp_servers.<name>.command`/`.args` (TOML values; a JSON string or string array
/// is valid TOML).
#[must_use]
pub fn app_server_args(mcp_servers: &[McpServer]) -> Vec<String> {
    let mut args = vec!["app-server".to_owned()];
    for overrides in SAFE_OVERRIDES {
        args.push("-c".to_owned());
        args.push(overrides.to_owned());
    }
    args.extend(super::worker::codex_effort_args());
    for server in mcp_servers {
        let command = Value::String(server.command.to_string_lossy().into_owned());
        let list = Value::Array(server.args.iter().cloned().map(Value::String).collect());
        args.push("-c".to_owned());
        args.push(format!("mcp_servers.{}.command={command}", server.name));
        args.push("-c".to_owned());
        args.push(format!("mcp_servers.{}.args={list}", server.name));
    }
    args
}

/// The child command of the Codex chat: the app server with the allowlisted environment (no API
/// key is ever added).
#[must_use]
pub fn app_server_command(config: &AgentConfig) -> Command {
    let shim = super::win_shim::direct(&config.program);
    let mut command = Command::new(&shim.program);
    command
        .args(&shim.args)
        .args(app_server_args(&config.mcp_servers))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    env::apply(&mut command, config.env.clone());
    shim.set_path(command.as_std_mut());
    if let Some(cwd) = &config.cwd {
        command.current_dir(cwd);
    }
    command
}

#[derive(Default)]
struct Turn {
    next_id: u64,
    /// A turn runs: from `turn/start` until `turn/completed`.
    running: bool,
    /// The running turn's id once Codex named it, for `turn/interrupt`.
    turn_id: Option<String>,
}

/// A running Codex chat. Dropping it ends the task and kills the child.
pub struct CodexSession {
    writer: Writer,
    turn: Arc<std::sync::Mutex<Turn>>,
    thread: watch::Receiver<Option<String>>,
    stop: mpsc::Sender<()>,
}

async fn write_line(writer: &Writer, message: &Value) -> Result<(), String> {
    let mut line = message.to_string();
    line.push('\n');
    let mut writer = writer.lock().await;
    writer
        .write_all(line.as_bytes())
        .await
        .map_err(|e| format!("Codex ended: {e}"))?;
    writer
        .flush()
        .await
        .map_err(|e| format!("Codex ended: {e}"))
}

fn request(id: u64, method: &str, params: &Value) -> Value {
    json!({"id": id, "method": method, "params": params})
}

impl CodexSession {
    /// Spawns `codex app-server` from `command` (stdin and stdout piped) and starts the handshake
    /// in the background.
    ///
    /// # Errors
    /// The program cannot be started.
    pub fn from_command(
        mut command: Command,
        config: &AgentConfig,
        emit: Emit,
    ) -> Result<Self, String> {
        let program = command
            .as_std()
            .get_program()
            .to_string_lossy()
            .into_owned();
        let mut child = command
            .spawn()
            .map_err(|e| format!("{program} could not be started: {e}"))?;
        let stdin = child.stdin.take().ok_or("codex: no stdin")?;
        let stdout = child.stdout.take().ok_or("codex: no stdout")?;
        Ok(Self::start_io(stdout, stdin, Some(child), config, emit))
    }

    /// Runs the client over any duplex byte stream (`child` is killed at the end if given); used
    /// by [`Self::from_command`] and by tests with an in-process fake app server. From `config`
    /// it takes the working folder, the model, the MCP servers and the instructions.
    pub fn start_io<R, W>(
        reader: R,
        writer: W,
        child: Option<Child>,
        config: &AgentConfig,
        emit: Emit,
    ) -> Self
    where
        R: AsyncRead + Send + Unpin + 'static,
        W: AsyncWrite + Send + Unpin + 'static,
    {
        let writer: Writer = Arc::new(Mutex::new(Box::new(writer)));
        let turn = Arc::new(std::sync::Mutex::new(Turn {
            next_id: FIRST_TURN_ID,
            ..Turn::default()
        }));
        let (thread_tx, thread) = watch::channel(None);
        let (stop, stop_rx) = mpsc::channel(1);
        let cwd = config
            .cwd
            .clone()
            .or_else(|| std::env::current_dir().ok())
            .map_or_else(|| ".".to_owned(), |p| p.to_string_lossy().into_owned());
        let task = Task {
            writer: Arc::clone(&writer),
            turn: Arc::clone(&turn),
            thread_tx,
            emit,
            thread_params: thread_params(&cwd, config),
            mcp_servers: config.mcp_servers.iter().map(|s| s.name.clone()).collect(),
            streamed: String::new(),
            usage: Usage::default(),
        };
        tokio::spawn(task.run(BufReader::new(reader), child, stop_rx));
        Self {
            writer,
            turn,
            thread,
            stop,
        }
    }

    async fn thread_id(&self) -> Result<String, String> {
        let mut rx = self.thread.clone();
        loop {
            if let Some(id) = rx.borrow().clone() {
                return Ok(id);
            }
            rx.changed()
                .await
                .map_err(|_| "Codex ended before the chat started".to_owned())?;
        }
    }
}

/// The `thread/start` parameters: working folder, model, instructions and the safe policies.
fn thread_params(cwd: &str, config: &AgentConfig) -> Value {
    let mut params = json!({
        "cwd": cwd,
        "approvalPolicy": "untrusted",
        "sandbox": "read-only",
        "ephemeral": true,
    });
    if let Some(model) = config.model.as_deref().filter(|m| !m.trim().is_empty()) {
        params["model"] = json!(model);
    }
    if let Some(text) = config.instructions.as_deref() {
        params["developerInstructions"] = json!(text);
    }
    params
}

impl CodexSession {
    /// One `turn/start` with `input` (text, local images).
    async fn start_turn(&self, input: Vec<Value>) -> Result<(), String> {
        let thread_id = self.thread_id().await?;
        let id = {
            let mut turn = self.turn.lock().map_err(|_| "chat state poisoned")?;
            if turn.running {
                return Err("the agent is still answering the previous message".to_owned());
            }
            let id = turn.next_id;
            turn.next_id += 1;
            turn.running = true;
            turn.turn_id = None;
            id
        };
        let params = json!({"threadId": thread_id, "input": input});
        let result = write_line(&self.writer, &request(id, "turn/start", &params)).await;
        if result.is_err()
            && let Ok(mut turn) = self.turn.lock()
        {
            turn.running = false;
        }
        result
    }
}

/// The turn input: the images as local files (the app server reads them itself, no tool needed),
/// then the text.
fn turn_input(text: &str, images: &[PromptImage]) -> Vec<Value> {
    let mut input: Vec<Value> = images
        .iter()
        .map(|image| json!({"type": "localImage", "path": image.path.to_string_lossy()}))
        .collect();
    input.push(json!({"type": "text", "text": text, "text_elements": []}));
    input
}

#[async_trait]
impl AgentChannel for CodexSession {
    async fn send(&self, text: &str) -> Result<(), String> {
        self.start_turn(turn_input(text, &[])).await
    }

    async fn send_with_images(&self, text: &str, images: &[PromptImage]) -> Result<bool, String> {
        self.start_turn(turn_input(text, images))
            .await
            .map(|()| true)
    }

    async fn stop(&self) {
        let _ = self.stop.send(()).await;
    }

    /// Interrupts the running turn (`turn/interrupt`); it then ends with a
    /// [`ChatEvent::TurnDone`] whose result is `cancelled`.
    async fn cancel(&self) {
        let Some(thread_id) = self.thread.borrow().clone() else {
            return;
        };
        let (id, turn_id) = {
            let Ok(mut turn) = self.turn.lock() else {
                return;
            };
            let Some(turn_id) = turn.turn_id.clone().filter(|_| turn.running) else {
                return;
            };
            let id = turn.next_id;
            turn.next_id += 1;
            (id, turn_id)
        };
        let params = json!({"threadId": thread_id, "turnId": turn_id});
        let _ = write_line(&self.writer, &request(id, "turn/interrupt", &params)).await;
    }
}

/// How long a model list read may take in all (start, handshake, every page).
const LIST_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(20);

/// At most this many `model/list` pages are read.
const MAX_PAGES: u64 = 20;

/// The models the Codex at `program` offers (`model/list` of its app server, every page, in the
/// CLI's order; hidden ones marked). Runs `codex app-server` with the same safe overrides and
/// allowlisted environment as a chat, opens no thread and ends the child afterwards.
///
/// # Errors
/// Codex cannot be started, ends early, answers with an error or takes longer than 20 s.
pub async fn list_models(program: &std::path::Path) -> Result<Vec<ListedModel>, String> {
    let shim = super::win_shim::direct(program);
    let mut command = Command::new(&shim.program);
    command
        .args(&shim.args)
        .args(app_server_args(&[]))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    env::apply(
        &mut command,
        super::detect::launch_env(program, &super::detect::search_dirs()),
    );
    shim.set_path(command.as_std_mut());
    let mut child = command
        .spawn()
        .map_err(|e| format!("{} could not be started: {e}", program.display()))?;
    let stdin = child.stdin.take().ok_or("codex: no stdin")?;
    let stdout = child.stdout.take().ok_or("codex: no stdout")?;
    let result = tokio::time::timeout(LIST_TIMEOUT, list_models_io(stdout, stdin)).await;
    let _ = child.start_kill();
    let _ = child.wait().await;
    result.map_err(|_| "Codex did not list its models in time".to_owned())?
}

/// [`list_models`] over any duplex byte stream: `initialize`, `initialized`, then `model/list`
/// page by page (`cursor` = the last `nextCursor`). Requests of the server are refused,
/// notifications ignored.
///
/// # Errors
/// The stream ends, or Codex answers a request with an error.
pub async fn list_models_io<R, W>(reader: R, writer: W) -> Result<Vec<ListedModel>, String>
where
    R: AsyncRead + Send + Unpin + 'static,
    W: AsyncWrite + Send + Unpin + 'static,
{
    let writer: Writer = Arc::new(Mutex::new(Box::new(writer)));
    let mut lines = BufReader::new(reader).lines();
    let init = json!({
        "clientInfo": {"name": "gitoodo", "title": "Gitoodo", "version": env!("CARGO_PKG_VERSION")},
        "capabilities": {"experimentalApi": false, "requestAttestation": false},
    });
    write_line(&writer, &request(INIT_ID, "initialize", &init)).await?;
    answer(&mut lines, &writer, INIT_ID).await?;
    write_line(&writer, &json!({"method": "initialized"})).await?;
    let mut models = Vec::new();
    let mut cursor: Option<String> = None;
    for page in 0..MAX_PAGES {
        let id = THREAD_ID + page;
        let params = cursor
            .as_ref()
            .map_or_else(|| json!({}), |c| json!({"cursor": c}));
        write_line(&writer, &request(id, "model/list", &params)).await?;
        let result = answer(&mut lines, &writer, id).await?;
        let parsed = super::catalog::parse_model_page(&result);
        models.extend(parsed.models);
        match parsed.next_cursor {
            Some(next) if Some(&next) != cursor.as_ref() => cursor = Some(next),
            _ => break,
        }
    }
    Ok(models)
}

/// Reads lines until the answer to request `id`; its `result`, or its error as text.
async fn answer<R: AsyncRead + Unpin>(
    lines: &mut tokio::io::Lines<BufReader<R>>,
    writer: &Writer,
    id: u64,
) -> Result<Value, String> {
    loop {
        let line = lines
            .next_line()
            .await
            .map_err(|e| format!("Codex ended: {e}"))?
            .ok_or("Codex ended before it answered")?;
        let Ok(message) = serde_json::from_str::<Value>(line.trim()) else {
            continue;
        };
        let method = message.get("method").and_then(Value::as_str);
        match (method, message.get("id")) {
            (Some(method), Some(request_id)) => {
                let reply = json!({"id": request_id,
                    "error": {"code": -32601, "message": format!("method not supported: {method}")}});
                write_line(writer, &reply).await?;
            }
            (None, Some(answer_id)) if answer_id.as_u64() == Some(id) => {
                if let Some(error) = message.get("error") {
                    return Err(error_text(error));
                }
                return Ok(message.get("result").cloned().unwrap_or(Value::Null));
            }
            _ => {}
        }
    }
}

/// State of the reader task.
struct Task {
    writer: Writer,
    turn: Arc<std::sync::Mutex<Turn>>,
    thread_tx: watch::Sender<Option<String>>,
    emit: Emit,
    thread_params: Value,
    /// Names of the MCP servers handed over; only their tool calls are accepted.
    mcp_servers: Vec<String>,
    /// Text streamed in the running turn (becomes the turn's result).
    streamed: String,
    /// Token use of the running turn, from `thread/tokenUsage/updated`.
    usage: Usage,
}

enum Flow {
    Continue,
    Fail,
}

fn done(is_error: bool, result: String, usage: Usage) -> ChatEvent {
    ChatEvent::TurnDone {
        session_id: None,
        is_error,
        result,
        usage,
        cost_usd: None,
    }
}

fn error_text(error: &Value) -> String {
    error
        .get("message")
        .and_then(Value::as_str)
        .unwrap_or("Codex reported an error")
        .chars()
        .take(300)
        .collect()
}

impl Task {
    fn running(&self) -> bool {
        self.turn.lock().ok().is_some_and(|t| t.running)
    }

    async fn run<R: AsyncRead + Unpin>(
        mut self,
        reader: BufReader<R>,
        mut child: Option<Child>,
        mut stop: mpsc::Receiver<()>,
    ) {
        let mut lines = reader.lines();
        let init = request(
            INIT_ID,
            "initialize",
            &json!({
                "clientInfo": {"name": "gitoodo", "title": "Gitoodo", "version": env!("CARGO_PKG_VERSION")},
                "capabilities": {"experimentalApi": false, "requestAttestation": false},
            }),
        );
        let mut stopped = false;
        let mut failed = false;
        // A Codex that is gone before it reads the first request is reported like one that
        // ends during the handshake (below), not silently.
        let gone = write_line(&self.writer, &init).await.is_err();
        while !failed && !gone {
            tokio::select! {
                line = lines.next_line() => match line {
                    Ok(Some(line)) => {
                        if matches!(self.handle_line(&line).await, Flow::Fail) {
                            failed = true;
                        }
                    }
                    _ => break,
                },
                _ = stop.recv() => { stopped = true; break; }
            }
        }
        let started = self.thread_tx.borrow().is_some();
        if !stopped && !failed && (self.running() || !started) {
            // Codex went away while we waited for it: a crash, not a finished turn. A Codex
            // without the app server (an old version) ends here before the chat starts.
            let result = if started {
                "Codex exited unexpectedly".to_owned()
            } else {
                "Codex ended before the chat started. Update Codex with `npm install -g \
                 @openai/codex` and try again."
                    .to_owned()
            };
            (self.emit)(done(true, result, Usage::default()));
        }
        let mut code = None;
        if let Some(child) = child.as_mut() {
            let _ = child.start_kill();
            code = child.wait().await.ok().and_then(|s| s.code());
        }
        (self.emit)(ChatEvent::Ended { code });
    }

    async fn handle_line(&mut self, line: &str) -> Flow {
        let line = line.trim();
        if line.is_empty() {
            return Flow::Continue;
        }
        let Ok(message) = serde_json::from_str::<Value>(line) else {
            (self.emit)(ChatEvent::Malformed {
                line: line.chars().take(200).collect(),
            });
            return Flow::Continue;
        };
        let method = message.get("method").and_then(Value::as_str);
        let id = message.get("id").cloned();
        match (method, id) {
            (Some(method), Some(id)) => self.server_request(method, &id, &message).await,
            (Some(method), None) => {
                self.notification(method, &message);
                Flow::Continue
            }
            (None, Some(id)) => self.response(&id, &message).await,
            (None, None) => Flow::Continue,
        }
    }

    fn notification(&mut self, method: &str, message: &Value) {
        let params = message.get("params").unwrap_or(&Value::Null);
        match method {
            "item/agentMessage/delta" => {
                let text = params.get("delta").and_then(Value::as_str).unwrap_or("");
                if !text.is_empty() {
                    self.streamed.push_str(text);
                    (self.emit)(ChatEvent::Text {
                        text: text.to_owned(),
                    });
                }
            }
            "item/started" | "item/completed" => {
                let item = params.get("item").unwrap_or(&Value::Null);
                if let Some(event) = item_event(item, method == "item/completed") {
                    (self.emit)(event);
                }
            }
            "turn/started" => {
                let id = params
                    .get("turn")
                    .and_then(|t| t.get("id"))
                    .and_then(Value::as_str);
                if let (Some(id), Ok(mut turn)) = (id, self.turn.lock()) {
                    turn.turn_id = Some(id.to_owned());
                }
                (self.emit)(ChatEvent::Other {
                    kind: method.to_owned(),
                });
            }
            "thread/tokenUsage/updated" => {
                if let Some(last) = params.get("tokenUsage").and_then(|u| u.get("last")) {
                    self.usage = usage_of(last);
                }
            }
            "turn/completed" => self.turn_completed(params),
            other => (self.emit)(ChatEvent::Other {
                kind: other.to_owned(),
            }),
        }
    }

    fn turn_completed(&mut self, params: &Value) {
        let was_running = self.turn.lock().ok().is_some_and(|mut t| {
            let hit = t.running;
            t.running = false;
            t.turn_id = None;
            hit
        });
        if !was_running {
            return;
        }
        let text = std::mem::take(&mut self.streamed);
        let usage = std::mem::take(&mut self.usage);
        let turn = params.get("turn").unwrap_or(&Value::Null);
        let status = turn
            .get("status")
            .and_then(Value::as_str)
            .unwrap_or("completed");
        let event = match status {
            "interrupted" => done(false, "cancelled".to_owned(), usage),
            "failed" => done(
                true,
                turn.get("error")
                    .map_or_else(|| "Codex stopped".to_owned(), error_text),
                usage,
            ),
            _ => done(false, text, usage),
        };
        (self.emit)(event);
    }

    /// Requests of the app server. Approvals of commands, file changes and extra permissions are
    /// declined; an MCP elicitation (Codex asks before an MCP tool call) is accepted only for a
    /// server the client handed over. Everything else is "not supported".
    async fn server_request(&self, method: &str, id: &Value, message: &Value) -> Flow {
        let params = message.get("params").unwrap_or(&Value::Null);
        let result = match method {
            "item/commandExecution/requestApproval" | "item/fileChange/requestApproval" => {
                self.denied();
                Some(json!({"decision": "decline"}))
            }
            "execCommandApproval" | "applyPatchApproval" => {
                self.denied();
                Some(
                    json!({"decision": {"denied": {"rejection": "Gitoodo's chat only writes text"}}}),
                )
            }
            "item/permissions/requestApproval" => {
                self.denied();
                Some(json!({"permissions": {}, "scope": "turn"}))
            }
            "mcpServer/elicitation/request" => {
                let server = params.get("serverName").and_then(Value::as_str);
                let ours = server.is_some_and(|s| self.mcp_servers.iter().any(|m| m == s));
                if !ours {
                    self.denied();
                }
                let action = if ours { "accept" } else { "decline" };
                Some(
                    json!({"action": action, "content": if ours { json!({}) } else { Value::Null }, "_meta": null}),
                )
            }
            _ => None,
        };
        let reply = match result {
            Some(result) => json!({"id": id, "result": result}),
            None => json!({"id": id,
                "error": {"code": -32601, "message": format!("method not supported: {method}")}}),
        };
        if write_line(&self.writer, &reply).await.is_err() {
            return Flow::Fail;
        }
        Flow::Continue
    }

    fn denied(&self) {
        (self.emit)(ChatEvent::Other {
            kind: "permission_denied".to_owned(),
        });
    }

    async fn response(&mut self, id: &Value, message: &Value) -> Flow {
        let Some(id) = id.as_u64() else {
            return Flow::Continue;
        };
        if id == INIT_ID || id == THREAD_ID {
            return self.handshake_step(id, message).await;
        }
        // A refused `turn/start` ends that turn at once; its answer otherwise only names the turn.
        if let Some(error) = message.get("error") {
            let was_running = self.turn.lock().ok().is_some_and(|mut t| {
                let hit = t.running && t.turn_id.is_none();
                if hit {
                    t.running = false;
                }
                hit
            });
            if was_running {
                self.streamed.clear();
                (self.emit)(done(true, error_text(error), Usage::default()));
            }
            return Flow::Continue;
        }
        let turn_id = message
            .get("result")
            .and_then(|r| r.get("turn"))
            .and_then(|t| t.get("id"))
            .and_then(Value::as_str);
        if let (Some(turn_id), Ok(mut turn)) = (turn_id, self.turn.lock())
            && turn.running
            && turn.turn_id.is_none()
        {
            turn.turn_id = Some(turn_id.to_owned());
        }
        Flow::Continue
    }

    async fn handshake_step(&mut self, id: u64, message: &Value) -> Flow {
        if let Some(error) = message.get("error") {
            (self.emit)(done(true, error_text(error), Usage::default()));
            return Flow::Fail;
        }
        if id == INIT_ID {
            let initialized = json!({"method": "initialized"});
            let start = request(THREAD_ID, "thread/start", &self.thread_params);
            let sent = match write_line(&self.writer, &initialized).await {
                Ok(()) => write_line(&self.writer, &start).await,
                Err(e) => Err(e),
            };
            return if sent.is_ok() {
                Flow::Continue
            } else {
                Flow::Fail
            };
        }
        let result = message.get("result").unwrap_or(&Value::Null);
        let thread_id = result
            .get("thread")
            .and_then(|t| t.get("id"))
            .and_then(Value::as_str)
            .map(str::to_owned);
        let Some(thread_id) = thread_id else {
            (self.emit)(done(
                true,
                "Codex did not open a chat".to_owned(),
                Usage::default(),
            ));
            return Flow::Fail;
        };
        (self.emit)(ChatEvent::Started {
            session_id: thread_id.clone(),
            model: result
                .get("model")
                .and_then(Value::as_str)
                .map(str::to_owned),
            tools: Vec::new(),
        });
        let _ = self.thread_tx.send(Some(thread_id));
        Flow::Continue
    }
}

/// The event of a started or completed item: an MCP tool call reads like Claude Code's
/// (`mcp__<server>__<tool>`), so the chat and the proposal book recognize it; other items
/// (messages, reasoning) carry nothing the chat shows beyond the streamed text.
fn item_event(item: &Value, completed: bool) -> Option<ChatEvent> {
    let kind = item.get("type").and_then(Value::as_str)?;
    let id = item
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    match (kind, completed) {
        ("mcpToolCall", false) => {
            let server = item.get("server").and_then(Value::as_str).unwrap_or("");
            let tool = item.get("tool").and_then(Value::as_str).unwrap_or("");
            Some(ChatEvent::ToolUse {
                id,
                name: format!("mcp__{server}__{tool}"),
                input: item.get("arguments").cloned().unwrap_or(Value::Null),
            })
        }
        ("mcpToolCall", true) => {
            let failed = item.get("status").and_then(Value::as_str) == Some("failed");
            let text = if failed {
                item.get("error").map(error_text).unwrap_or_default()
            } else {
                item.get("result")
                    .and_then(|r| r.get("content"))
                    .map(content_text)
                    .unwrap_or_default()
            };
            Some(ChatEvent::ToolResult {
                id,
                text,
                is_error: failed,
            })
        }
        ("agentMessage" | "userMessage" | "reasoning", _) => None,
        (other, false) => Some(ChatEvent::Other {
            kind: format!("item/{other}"),
        }),
        (_, true) => None,
    }
}

/// The text blocks of an MCP result's content.
fn content_text(content: &Value) -> String {
    content
        .as_array()
        .map(|blocks| {
            blocks
                .iter()
                .filter_map(|b| b.get("text").and_then(Value::as_str))
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default()
}

fn usage_of(last: &Value) -> Usage {
    let n = |key: &str| last.get(key).and_then(Value::as_u64).unwrap_or(0);
    Usage {
        input_tokens: n("inputTokens"),
        output_tokens: n("outputTokens"),
        cache_read_tokens: n("cachedInputTokens"),
        cache_creation_tokens: n("cacheWriteInputTokens"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn command_line_switches_the_shell_off_and_hands_over_the_mcp_server() {
        let args = app_server_args(&[McpServer {
            name: "gitoodo".into(),
            command: PathBuf::from("/opt/Gitoodo \"x\"/gitoodo"),
            args: vec!["mcp".into(), "--scope".into(), "all".into()],
        }]);
        assert_eq!(args[0], "app-server");
        assert!(
            args.windows(2)
                .any(|w| w == ["-c", "features.shell_tool=false"])
        );
        assert!(
            args.windows(2)
                .any(|w| w == ["-c", "features.unified_exec=false"])
        );
        assert!(
            args.windows(2)
                .any(|w| w == ["-c", super::super::worker::CODEX_REASONING_EFFORT_MEDIUM])
        );
        assert!(
            args.contains(
                &r#"mcp_servers.gitoodo.command="/opt/Gitoodo \"x\"/gitoodo""#.to_owned()
            )
        );
        assert!(args.contains(&r#"mcp_servers.gitoodo.args=["mcp","--scope","all"]"#.to_owned()));
        assert!(
            !args
                .iter()
                .any(|a| a.to_ascii_lowercase().contains("api_key")),
            "never an API key"
        );
    }

    #[test]
    fn images_go_in_as_local_files_before_the_text() {
        let image = PromptImage {
            media_type: "image/png".into(),
            base64: "AAAA".into(),
            path: PathBuf::from("/tmp/gitoodo-interview-x/1.png"),
        };
        let input = turn_input("Look", &[image]);
        assert_eq!(
            input[0],
            json!({"type": "localImage", "path": "/tmp/gitoodo-interview-x/1.png"})
        );
        assert_eq!(input[1]["text"], "Look");
        assert_eq!(turn_input("Only", &[]).len(), 1);
    }

    #[test]
    fn thread_start_is_read_only_ephemeral_and_carries_model_and_instructions() {
        let mut config = AgentConfig::new(crate::agent::AgentKind::Codex, PathBuf::from("codex"));
        config.model = Some("gpt-6-astra".into());
        config.instructions = Some("only text".into());
        let params = thread_params("/work", &config);
        assert_eq!(params["sandbox"], "read-only");
        assert_eq!(params["approvalPolicy"], "untrusted");
        assert_eq!(params["ephemeral"], true);
        assert_eq!(params["model"], "gpt-6-astra");
        assert_eq!(params["developerInstructions"], "only text");
        config.model = None;
        assert!(thread_params("/work", &config).get("model").is_none());
    }

    #[test]
    fn mcp_items_read_like_claude_code_tools() {
        let started = item_event(
            &json!({"type":"mcpToolCall","id":"i1","server":"gitoodo","tool":"context_items",
                "status":"inProgress","arguments":{"repo":"o/r"}}),
            false,
        );
        assert_eq!(
            started,
            Some(ChatEvent::ToolUse {
                id: "i1".into(),
                name: "mcp__gitoodo__context_items".into(),
                input: json!({"repo":"o/r"}),
            })
        );
        let completed = item_event(
            &json!({"type":"mcpToolCall","id":"i1","server":"gitoodo","tool":"context_items",
                "status":"completed","result":{"content":[{"type":"text","text":"3 items"}]}}),
            true,
        );
        assert_eq!(
            completed,
            Some(ChatEvent::ToolResult {
                id: "i1".into(),
                text: "3 items".into(),
                is_error: false,
            })
        );
        assert_eq!(
            item_event(&json!({"type":"agentMessage","id":"m"}), false),
            None
        );
    }

    /// A fake app server: answers `initialize` and two `model/list` pages, sends a notification
    /// and a server request in between, and records what the client asked for.
    #[tokio::test]
    async fn the_model_list_reads_every_page_and_ignores_the_rest() {
        let (client, server) = tokio::io::duplex(64 * 1024);
        let (client_read, client_write) = tokio::io::split(client);
        let (server_read, mut server_write) = tokio::io::split(server);
        let fake = tokio::spawn(async move {
            let mut lines = BufReader::new(server_read).lines();
            let mut asked = Vec::new();
            while let Ok(Some(line)) = lines.next_line().await {
                let message: Value = serde_json::from_str(&line).unwrap();
                let method = message["method"].as_str().unwrap_or("").to_owned();
                let id = message.get("id").cloned();
                let reply = match method.as_str() {
                    "initialize" => json!({"id": id, "result": {"userAgent": "x/0.169.0"}}),
                    "model/list" if message["params"].get("cursor").is_none() => {
                        let noise = json!({"method": "account/updated", "params": {}});
                        let ask = json!({"id": 99, "method": "item/tool/call", "params": {}});
                        for extra in [noise, ask] {
                            server_write
                                .write_all(format!("{extra}\n").as_bytes())
                                .await
                                .unwrap();
                        }
                        json!({"id": id, "result": {"data": [
                            {"id": "gpt-6.2-sol", "displayName": "GPT-6.2-Sol", "isDefault": true},
                            {"id": "gpt-6-old", "hidden": true}
                        ], "nextCursor": "2"}})
                    }
                    "model/list" => json!({"id": id, "result": {"data": [
                        {"id": "gpt-6.2-astra", "displayName": "GPT-6.2-Astra"}
                    ], "nextCursor": null}}),
                    _ => {
                        asked.push(message);
                        continue;
                    }
                };
                asked.push(message);
                server_write
                    .write_all(format!("{reply}\n").as_bytes())
                    .await
                    .unwrap();
            }
            asked
        });
        let models = list_models_io(client_read, client_write).await.unwrap();
        let ids: Vec<_> = models.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, ["gpt-6.2-sol", "gpt-6-old", "gpt-6.2-astra"]);
        assert!(models[1].hidden);
        assert_eq!(models[2].label, "GPT-6.2-Astra");
        let asked = fake.await.unwrap();
        let methods: Vec<_> = asked
            .iter()
            .map(|m| m["method"].as_str().unwrap_or("").to_owned())
            .collect();
        // The refused server request is answered with an error, never accepted.
        assert_eq!(
            methods,
            ["initialize", "initialized", "model/list", "", "model/list"]
        );
        assert_eq!(asked[3]["id"], 99);
        assert!(asked[3].get("error").is_some());
        assert_eq!(asked[4]["params"]["cursor"], "2");
    }

    #[tokio::test]
    async fn an_error_answer_fails_the_model_list() {
        let (client, server) = tokio::io::duplex(4096);
        let (client_read, client_write) = tokio::io::split(client);
        let (server_read, mut server_write) = tokio::io::split(server);
        tokio::spawn(async move {
            let mut lines = BufReader::new(server_read).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let message: Value = serde_json::from_str(&line).unwrap();
                let Some(id) = message.get("id").cloned() else {
                    continue;
                };
                let reply = if message["method"] == "initialize" {
                    json!({"id": id, "result": {}})
                } else {
                    json!({"id": id, "error": {"code": -1, "message": "not logged in"}})
                };
                server_write
                    .write_all(format!("{reply}\n").as_bytes())
                    .await
                    .unwrap();
            }
        });
        let error = list_models_io(client_read, client_write).await.unwrap_err();
        assert_eq!(error, "not logged in");
    }
}
