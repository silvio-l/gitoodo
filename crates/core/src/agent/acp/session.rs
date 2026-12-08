//! The ACP client: handshake (`initialize`, `session/new`), prompt turns, cancel and the agent's
//! requests. One reader task owns the agent's stdout; `send` only writes a request and returns,
//! the turn's events arrive through the callback like for the stream-json transport.

use super::map::{normalize_tool_name, retry_after_ms, turn_done, turn_failure, update_events};
use crate::agent::session::{AgentChannel, AgentConfig, McpServer, PromptImage};
use crate::orchestrator_chat::ChatEvent;
use async_trait::async_trait;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::process::Child;
use tokio::sync::{Mutex, mpsc, watch};

type Emit = Arc<dyn Fn(ChatEvent) + Send + Sync>;
type Writer = Arc<Mutex<Box<dyn AsyncWrite + Send + Unpin>>>;

const INIT_ID: u64 = 1;
const NEW_ID: u64 = 2;
const FIRST_PROMPT_ID: u64 = 3;
/// `session/set_model` after `session/new` (below the prompts' ids, after the handshake's).
const MODEL_ID: u64 = 0;
/// ACP protocol version this client speaks.
const PROTOCOL_VERSION: u64 = 1;

#[derive(Default)]
struct Turn {
    next_id: u64,
    pending: Option<u64>,
}

/// A running ACP chat. Dropping it ends the task and kills the child.
pub struct AcpSession {
    writer: Writer,
    turn: Arc<std::sync::Mutex<Turn>>,
    session: watch::Receiver<Option<String>>,
    stop: mpsc::Sender<()>,
    /// Instructions still to be sent with the first message (taken by the first `send`).
    instructions: std::sync::Mutex<Option<String>>,
    /// Whether the agent takes images in a prompt (`promptCapabilities.image` of `initialize`).
    images: Arc<AtomicBool>,
}

async fn write_line(writer: &Writer, message: &Value) -> Result<(), String> {
    let mut line = message.to_string();
    line.push('\n');
    let mut writer = writer.lock().await;
    writer
        .write_all(line.as_bytes())
        .await
        .map_err(|e| format!("agent ended: {e}"))?;
    writer
        .flush()
        .await
        .map_err(|e| format!("agent ended: {e}"))
}

fn request(id: u64, method: &str, params: &Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})
}

impl AcpSession {
    /// Spawns the agent from `command` (stdin and stdout piped by the caller) and starts the
    /// handshake in the background.
    ///
    /// # Errors
    /// The program cannot be started.
    pub fn from_command(
        mut command: tokio::process::Command,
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
        let stdin = child.stdin.take().ok_or("acp agent: no stdin")?;
        let stdout = child.stdout.take().ok_or("acp agent: no stdout")?;
        Ok(Self::start_io(stdout, stdin, Some(child), config, emit))
    }

    /// Runs the client over any duplex byte stream (`child` is killed at the end if given).
    /// Used by [`Self::from_command`] and by tests with an in-process fake agent. From `config`
    /// it takes the working directory, the MCP servers and the instructions.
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
            next_id: FIRST_PROMPT_ID,
            pending: None,
        }));
        let (session_tx, session) = watch::channel(None);
        let (stop, stop_rx) = mpsc::channel(1);
        let images = Arc::new(AtomicBool::new(false));
        let cwd = config
            .cwd
            .clone()
            .or_else(|| std::env::current_dir().ok())
            .map_or_else(|| ".".to_owned(), |p| p.to_string_lossy().into_owned());
        let task = Task {
            writer: Arc::clone(&writer),
            turn: Arc::clone(&turn),
            session_tx,
            emit,
            cwd,
            images: Arc::clone(&images),
            mcp_servers: config.mcp_servers.clone(),
            model: config.model.clone(),
            opened: None,
            grant_tools: config.grant_tools,
            tool_names: HashMap::new(),
            streamed: String::new(),
        };
        tokio::spawn(task.run(BufReader::new(reader), child, stop_rx));
        Self {
            writer,
            turn,
            session,
            stop,
            instructions: std::sync::Mutex::new(config.instructions.clone()),
            images,
        }
    }

    async fn session_id(&self) -> Result<String, String> {
        let mut rx = self.session.clone();
        loop {
            if let Some(id) = rx.borrow().clone() {
                return Ok(id);
            }
            rx.changed()
                .await
                .map_err(|_| "the agent ended before the session started".to_owned())?;
        }
    }

    /// Asks the agent to stop the running turn (`session/cancel`); the turn then ends with a
    /// [`ChatEvent::TurnDone`] whose result is `cancelled`.
    pub async fn cancel(&self) {
        let Some(id) = self.session.borrow().clone() else {
            return;
        };
        let note =
            json!({"jsonrpc": "2.0", "method": "session/cancel", "params": {"sessionId": id}});
        let _ = write_line(&self.writer, &note).await;
    }
}

impl AcpSession {
    /// Whether this agent accepts images, once the ACP handshake has finished.
    ///
    /// # Errors
    /// The agent ended before opening its session.
    pub async fn supports_images(&self) -> Result<bool, String> {
        self.session_id().await?;
        Ok(self.images.load(Ordering::Relaxed))
    }

    /// One `session/prompt` with `images` (already checked against the agent's capability).
    async fn prompt(&self, text: &str, images: &[PromptImage]) -> Result<(), String> {
        let session_id = self.session_id().await?;
        let id = {
            let mut turn = self.turn.lock().map_err(|_| "chat state poisoned")?;
            if turn.pending.is_some() {
                return Err("the agent is still answering the previous message".to_owned());
            }
            let id = turn.next_id;
            turn.next_id += 1;
            turn.pending = Some(id);
            id
        };
        let instructions = self.instructions.lock().ok().and_then(|mut i| i.take());
        let mut prompt: Vec<Value> = instructions
            .into_iter()
            .map(|i| json!({"type": "text", "text": i}))
            .collect();
        prompt.extend(images.iter().map(
            |image| json!({"type": "image", "mimeType": image.media_type, "data": image.base64}),
        ));
        prompt.push(json!({"type": "text", "text": text}));
        let params = json!({"sessionId": session_id, "prompt": prompt});
        let result = write_line(&self.writer, &request(id, "session/prompt", &params)).await;
        if result.is_err()
            && let Ok(mut turn) = self.turn.lock()
        {
            turn.pending = None;
        }
        result
    }
}

#[async_trait]
impl AgentChannel for AcpSession {
    async fn send(&self, text: &str) -> Result<(), String> {
        self.prompt(text, &[]).await
    }

    async fn send_with_images(&self, text: &str, images: &[PromptImage]) -> Result<bool, String> {
        if images.is_empty() || !self.supports_images().await? {
            return self.prompt(text, &[]).await.map(|()| images.is_empty());
        }
        self.prompt(text, images).await.map(|()| true)
    }

    async fn stop(&self) {
        let _ = self.stop.send(()).await;
    }

    async fn cancel(&self) {
        Self::cancel(self).await;
    }
}

/// State of the reader task.
struct Task {
    writer: Writer,
    turn: Arc<std::sync::Mutex<Turn>>,
    session_tx: watch::Sender<Option<String>>,
    emit: Emit,
    cwd: String,
    /// Set from `initialize`: the agent takes images in a prompt.
    images: Arc<AtomicBool>,
    /// MCP servers for `session/new`; their tools are the only ones a permission is granted for.
    mcp_servers: Vec<McpServer>,
    /// The model picked for the chat: set with `session/set_model` when the agent offers it in
    /// `session/new` and has another one selected (Antigravity's `acp` takes no `--model`).
    model: Option<String>,
    /// The session waiting for its `session/set_model` answer.
    opened: Option<String>,
    /// A worker (#1821): every permission is granted.
    grant_tools: bool,
    /// Normalized tool names by `toolCallId`, for permission requests that carry only the id.
    tool_names: HashMap<String, String>,
    /// Text streamed in the running turn (becomes the turn's result).
    streamed: String,
}

enum Flow {
    Continue,
    Fail,
}

impl Task {
    fn pending(&self) -> Option<u64> {
        self.turn.lock().ok().and_then(|t| t.pending)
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
                "protocolVersion": PROTOCOL_VERSION,
                // No file-system or terminal access: the agent can only write text.
                "clientCapabilities": {"fs": {"readTextFile": false, "writeTextFile": false}, "terminal": false},
            }),
        );
        let mut stopped = false;
        let mut failed = write_line(&self.writer, &init).await.is_err();
        while !failed {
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
        let handshake_done = self.session_tx.borrow().is_some();
        if !stopped && !failed && (self.pending().is_some() || !handshake_done) {
            // The agent went away while we waited for it: a crash, not a finished turn.
            (self.emit)(ChatEvent::TurnDone {
                session_id: None,
                is_error: true,
                result: "the agent exited unexpectedly".to_owned(),
                usage: crate::orchestrator_chat::Usage::default(),
                cost_usd: None,
            });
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
            (Some(method), Some(id)) => self.agent_request(method, &id, &message).await,
            (Some(method), None) => {
                self.notification(method, &message);
                Flow::Continue
            }
            (None, Some(id)) => self.response(&id, &message).await,
            (None, None) => Flow::Continue,
        }
    }

    fn notification(&mut self, method: &str, message: &Value) {
        if method != "session/update" {
            (self.emit)(ChatEvent::Other {
                kind: method.to_owned(),
            });
            return;
        }
        let Some(update) = message.get("params").and_then(|p| p.get("update")) else {
            return;
        };
        for mut event in update_events(update) {
            if let ChatEvent::ToolUse { name, .. } = &mut event {
                *name = self.server_tool(name);
            }
            match &event {
                ChatEvent::Text { text } => self.streamed.push_str(text),
                ChatEvent::ToolUse { id, name, .. } => {
                    self.tool_names.insert(id.clone(), name.clone());
                }
                _ => {}
            }
            (self.emit)(event);
        }
    }

    /// Requests of the agent: a permission is granted only for a tool of a configured MCP server
    /// (#425) and denied for everything else (files, shell); other methods are "not supported".
    async fn agent_request(&self, method: &str, id: &Value, message: &Value) -> Flow {
        let reply = if method == "session/request_permission" {
            let allow = self.grant_tools || self.is_mcp_tool(message);
            if !allow {
                (self.emit)(ChatEvent::Other {
                    kind: "permission_denied".to_owned(),
                });
            }
            json!({"jsonrpc": "2.0", "id": id,
                "result": {"outcome": permission_outcome(message, allow)}})
        } else {
            json!({"jsonrpc": "2.0", "id": id,
                "error": {"code": -32601, "message": format!("method not supported: {method}")}})
        };
        if write_line(&self.writer, &reply).await.is_err() {
            return Flow::Fail;
        }
        Flow::Continue
    }

    /// `name` in the form `mcp__<server>__<tool>` when it is OpenCode's `<server>_<tool>` (#1821)
    /// or Antigravity's `mcp_<server>_<tool>` of one of the configured servers; any other name
    /// stays.
    fn server_tool(&self, name: &str) -> String {
        let bare = name
            .strip_prefix("mcp_")
            .filter(|rest| !rest.starts_with('_'));
        self.mcp_servers
            .iter()
            .flat_map(|server| bare.into_iter().chain([name]).map(move |n| (server, n)))
            .find_map(|(server, candidate)| {
                candidate
                    .strip_prefix(server.name.as_str())
                    .and_then(|rest| rest.strip_prefix('_'))
                    .filter(|tool| !tool.is_empty() && !tool.starts_with('_'))
                    .map(|tool| format!("mcp__{}__{tool}", server.name))
            })
            .unwrap_or_else(|| name.to_owned())
    }

    /// Whether a permission request is for a tool of one of the configured MCP servers.
    fn is_mcp_tool(&self, message: &Value) -> bool {
        let call = message.get("params").and_then(|p| p.get("toolCall"));
        let by_id = call
            .and_then(|c| c.get("toolCallId"))
            .and_then(Value::as_str)
            .and_then(|id| self.tool_names.get(id).cloned());
        let by_title = || {
            let named = call
                .and_then(|c| c.get("name"))
                .and_then(Value::as_str)
                .map(str::to_owned);
            named.or_else(|| {
                call.and_then(|c| c.get("title"))
                    .and_then(Value::as_str)
                    .map(normalize_tool_name)
            })
        };
        let Some(name) = by_id.or_else(by_title).map(|n| self.server_tool(&n)) else {
            return false;
        };
        self.mcp_servers
            .iter()
            .any(|server| is_tool_of(&name, &server.name))
    }

    async fn response(&mut self, id: &Value, message: &Value) -> Flow {
        let Some(id) = id.as_u64() else {
            return Flow::Continue;
        };
        if id == INIT_ID || id == NEW_ID {
            return self.handshake_step(id, message).await;
        }
        if id == MODEL_ID {
            if let Some(session_id) = self.opened.take() {
                if message.get("error").is_some() {
                    tracing::warn!(
                        event = "agent.acp.set_model_failed",
                        "the agent kept its own model; it refused the one picked"
                    );
                }
                self.open(session_id);
            }
            return Flow::Continue;
        }
        let is_current = self.turn.lock().ok().is_some_and(|mut t| {
            let hit = t.pending == Some(id);
            if hit {
                t.pending = None;
            }
            hit
        });
        if is_current {
            let text = std::mem::take(&mut self.streamed);
            self.failure(message);
            (self.emit)(turn_done(message, &text));
        }
        Flow::Continue
    }

    /// Tells what a failed response says the worker needs (its sign-in, a wait for the limit) as
    /// a [`ChatEvent::Other`] right before the turn's end (`map::TurnFailure`).
    fn failure(&self, message: &Value) {
        if let Some(failure) = turn_failure(message) {
            (self.emit)(ChatEvent::Other {
                kind: failure.kind_with(retry_after_ms(message)),
            });
        }
    }

    async fn handshake_step(&mut self, id: u64, message: &Value) -> Flow {
        if message.get("error").is_some() {
            self.failure(message);
            (self.emit)(turn_done(message, ""));
            return Flow::Fail;
        }
        if id == INIT_ID {
            let images = message
                .pointer("/result/agentCapabilities/promptCapabilities/image")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            self.images.store(images, Ordering::Relaxed);
            let servers: Vec<Value> = self
                .mcp_servers
                .iter()
                .map(|s| {
                    json!({"name": s.name, "command": s.command.to_string_lossy(),
                        "args": s.args, "env": []})
                })
                .collect();
            let params = json!({"cwd": self.cwd, "mcpServers": servers});
            let sent = write_line(&self.writer, &request(NEW_ID, "session/new", &params)).await;
            return if sent.is_ok() {
                Flow::Continue
            } else {
                Flow::Fail
            };
        }
        let session_id = message
            .get("result")
            .and_then(|r| r.get("sessionId"))
            .and_then(Value::as_str)
            .map(str::to_owned);
        let Some(session_id) = session_id else {
            (self.emit)(ChatEvent::TurnDone {
                session_id: None,
                is_error: true,
                result: "the agent did not open a session".to_owned(),
                usage: crate::orchestrator_chat::Usage::default(),
                cost_usd: None,
            });
            return Flow::Fail;
        };
        if let Some(model) = model_to_set(message, self.model.as_deref()) {
            let params = json!({"sessionId": session_id, "modelId": model});
            self.opened = Some(session_id);
            let sent = write_line(
                &self.writer,
                &request(MODEL_ID, "session/set_model", &params),
            )
            .await;
            return if sent.is_ok() {
                Flow::Continue
            } else {
                Flow::Fail
            };
        }
        self.open(session_id);
        Flow::Continue
    }

    /// Announces the opened session; prompts wait for it.
    fn open(&self, session_id: String) {
        (self.emit)(ChatEvent::Started {
            session_id: session_id.clone(),
            model: self.model.clone(),
            tools: Vec::new(),
        });
        let _ = self.session_tx.send(Some(session_id));
    }
}

/// The model to select in the session `session/new` opened (`message`): `wanted` when the agent
/// lists it among its models and has another one selected.
fn model_to_set<'a>(message: &Value, wanted: Option<&'a str>) -> Option<&'a str> {
    let wanted = wanted?;
    let models = message.pointer("/result/models")?;
    let offered = models
        .get("availableModels")?
        .as_array()?
        .iter()
        .any(|m| m.get("modelId").and_then(Value::as_str) == Some(wanted));
    let current = models.get("currentModelId").and_then(Value::as_str);
    (offered && current != Some(wanted)).then_some(wanted)
}

/// `mcp__<server>__<tool>` with a non-empty tool name.
fn is_tool_of(name: &str, server: &str) -> bool {
    name.strip_prefix("mcp__")
        .and_then(|rest| rest.strip_prefix(server))
        .and_then(|rest| rest.strip_prefix("__"))
        .is_some_and(|tool| !tool.is_empty())
}

/// The answer to a permission request: when allowed, allow once if offered, else allow always;
/// otherwise reject once, else reject always. Nothing fitting offered: cancel.
fn permission_outcome(message: &Value, allow: bool) -> Value {
    let options = message
        .get("params")
        .and_then(|p| p.get("options"))
        .and_then(Value::as_array);
    let pick = |kind: &str| {
        options?
            .iter()
            .find(|o| o.get("kind").and_then(Value::as_str) == Some(kind))
            .and_then(|o| o.get("optionId").and_then(Value::as_str))
    };
    let picked = if allow {
        pick("allow_once").or_else(|| pick("allow_always"))
    } else {
        pick("reject_once").or_else(|| pick("reject_always"))
    };
    match picked {
        Some(option_id) => json!({"outcome": "selected", "optionId": option_id}),
        None => json!({"outcome": "cancelled"}),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_picked_model_is_set_only_when_offered_and_not_selected() {
        let opened = json!({"result": {"sessionId": "s", "models": {
            "availableModels": [{"modelId": "gemini-4-neon-high"}, {"modelId": "claude-opus-5-5-high"}],
            "currentModelId": "gemini-4-neon-high"}}});
        assert_eq!(
            model_to_set(&opened, Some("claude-opus-5-5-high")),
            Some("claude-opus-5-5-high")
        );
        assert_eq!(model_to_set(&opened, Some("gemini-4-neon-high")), None);
        assert_eq!(model_to_set(&opened, Some("unknown")), None);
        assert_eq!(model_to_set(&opened, None), None);
        assert_eq!(
            model_to_set(&json!({"result": {"sessionId": "s"}}), Some("x")),
            None
        );
    }
}
