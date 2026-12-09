//! Pi's RPC mode (#1821): `pi --mode rpc`, JSON lines on stdin and stdout (`docs/agents.md`).
//! Commands go in as `{"type":"prompt","message":…}`, `{"type":"abort"}`; the answer streams as
//! `message_update` events with `text_delta`s, and `agent_settled` ends the turn. Text
//! or Gitoodo-scoped tool calls run over this transport.
//!
//! Records are split on `\n` only (Pi's framing rule), never on other line separators.

use super::session::{AgentChannel, AgentConfig, PromptImage};
use crate::orchestrator_chat::{ChatEvent, Usage};
use async_trait::async_trait;
use serde_json::{Value, json};
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::{Mutex, mpsc};

type Emit = Arc<dyn Fn(ChatEvent) + Send + Sync>;
type Writer = Arc<Mutex<Box<dyn AsyncWrite + Send + Unpin>>>;

/// The id of the state request that names the session.
const STATE_ID: &str = "state";

/// Arguments of a Pi chat: RPC mode, no saved session, no tools and nothing of the user's own
/// setup that adds tools or text (extensions, skills, prompt templates, context files).
/// `instructions` set the role's system prompt; `model` is Pi's `--model`.
#[must_use]
pub fn pi_chat_args(
    model: Option<&str>,
    instructions: Option<&str>,
    thinking: Option<&str>,
) -> Vec<String> {
    let mut args: Vec<String> = [
        "--mode",
        "rpc",
        "--no-session",
        "--no-tools",
        "--no-extensions",
        "--no-skills",
        "--no-prompt-templates",
        "--no-context-files",
        "--offline",
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .collect();
    if let Some(text) = instructions {
        args.extend(["--system-prompt".to_owned(), text.to_owned()]);
    }
    args.extend([
        "--thinking".to_owned(),
        thinking
            .unwrap_or(super::worker::DEFAULT_REASONING_EFFORT)
            .to_owned(),
    ]);
    if let Some(model) = model {
        args.extend(["--model".to_owned(), model.to_owned()]);
    }
    args
}

/// The optional CA installed by the local AI server's Pi pairing on this machine.
/// Lean workers and RPC sessions disable the user's automatic TLS extension.
#[must_use]
pub fn paired_ca() -> Option<std::path::PathBuf> {
    let ca = super::detect::home_dir()?.join(".pi/agent/local-ai-lan.crt");
    ca.is_file().then_some(ca)
}

/// The child command of a Pi chat with the allowlisted environment.
#[must_use]
pub fn pi_command(config: &AgentConfig) -> Command {
    let shim = super::win_shim::direct(&config.program);
    let mut command = Command::new(&shim.program);
    command
        .args(&shim.args)
        .args(pi_chat_args(
            config.model.as_deref(),
            config.instructions.as_deref(),
            config.pi_thinking,
        ))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    super::env::apply(&mut command, config.env.clone());
    if let Some(ca) = paired_ca() {
        command.env("NODE_EXTRA_CA_CERTS", ca);
    }
    shim.set_path(command.as_std_mut());
    if let Some(cwd) = &config.cwd {
        command.current_dir(cwd);
    }
    command
}

/// A running Pi chat. Dropping it ends the task and kills the child.
pub struct PiSession {
    worker_profile: Option<tempfile::TempDir>,
    writer: Writer,
    busy: Arc<AtomicBool>,
    next: AtomicU64,
    stop: mpsc::Sender<()>,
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

impl PiSession {
    /// Starts a chat with its own private MCP configuration when the role needs Gitoodo tools.
    pub fn start(config: &AgentConfig, emit: Emit) -> Result<Self, String> {
        let mut command = pi_command(config);
        let mut profile = None;
        if !config.mcp_servers.is_empty() {
            let dir = tempfile::Builder::new()
                .prefix("gitoodo-pi-")
                .tempdir()
                .map_err(|e| e.to_string())?;
            let home = super::detect::home_dir()
                .ok_or("Pi home unavailable")?
                .join(".pi/agent");
            for name in ["models.json", "auth.json"] {
                match std::fs::copy(home.join(name), dir.path().join(name)) {
                    Ok(_) => {}
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(e) => return Err(e.to_string()),
                }
            }
            let servers: serde_json::Map<String, Value> = config
                .mcp_servers
                .iter()
                .map(|s| {
                    (
                        s.name.clone(),
                        json!({"command":s.command,"args":s.args,"exposure":"direct"}),
                    )
                })
                .collect();
            std::fs::write(
                dir.path().join("mcp.json"),
                json!({"mcpServers":servers}).to_string(),
            )
            .map_err(|e| e.to_string())?;
            command.arg("--agent-dir").arg(dir.path()).args([
                "--no-approve",
                "-e",
                "builtin:mcp",
                "--tools",
                "mcp__gitoodo__*",
            ]);
            profile = Some(dir);
        }
        let mut session = Self::from_command(command, emit)?;
        session.worker_profile = profile;
        Ok(session)
    }

    /// Spawns Pi from `command` (stdin and stdout piped) and asks for its state.
    ///
    /// # Errors
    /// The program cannot be started.
    pub fn from_command(mut command: Command, emit: Emit) -> Result<Self, String> {
        let program = command
            .as_std()
            .get_program()
            .to_string_lossy()
            .into_owned();
        let mut child = command
            .spawn()
            .map_err(|e| format!("{program} could not be started: {e}"))?;
        let stdin = child.stdin.take().ok_or("pi: no stdin")?;
        let stdout = child.stdout.take().ok_or("pi: no stdout")?;
        Ok(Self::start_io(stdout, stdin, Some(child), emit))
    }

    /// Runs the client over any duplex byte stream (tests use an in-process fake Pi).
    pub fn start_io<R, W>(reader: R, writer: W, child: Option<Child>, emit: Emit) -> Self
    where
        R: AsyncRead + Send + Unpin + 'static,
        W: AsyncWrite + Send + Unpin + 'static,
    {
        let writer: Writer = Arc::new(Mutex::new(Box::new(writer)));
        let busy = Arc::new(AtomicBool::new(false));
        let (stop, stop_rx) = mpsc::channel(1);
        let task = Task {
            writer: Arc::clone(&writer),
            busy: Arc::clone(&busy),
            emit,
            session_id: None,
            streamed: String::new(),
            failure: None,
            usage: Usage::default(),
            cost: None,
        };
        tokio::spawn(task.run(BufReader::new(reader), child, stop_rx));
        Self {
            worker_profile: None,
            writer,
            busy,
            next: AtomicU64::new(1),
            stop,
        }
    }

    async fn prompt(&self, text: &str, images: &[PromptImage]) -> Result<(), String> {
        if self.busy.swap(true, Ordering::SeqCst) {
            return Err("the agent is still answering the previous message".to_owned());
        }
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let mut command = json!({"id": format!("prompt-{id}"), "type": "prompt", "message": text});
        if !images.is_empty() {
            command["images"] = images
                .iter()
                .map(|i| json!({"type": "image", "data": i.base64, "mimeType": i.media_type}))
                .collect();
        }
        let sent = write_line(&self.writer, &command).await;
        if sent.is_err() {
            self.busy.store(false, Ordering::SeqCst);
        }
        sent
    }
}

#[async_trait]
impl AgentChannel for PiSession {
    async fn send(&self, text: &str) -> Result<(), String> {
        self.prompt(text, &[]).await
    }

    async fn send_with_images(&self, text: &str, images: &[PromptImage]) -> Result<bool, String> {
        self.prompt(text, images).await.map(|()| true)
    }

    async fn stop(&self) {
        let _ = self.stop.send(()).await;
    }

    async fn cancel(&self) {
        let _ = write_line(&self.writer, &json!({"type": "abort"})).await;
    }
}

struct Task {
    writer: Writer,
    busy: Arc<AtomicBool>,
    emit: Emit,
    session_id: Option<String>,
    /// Text streamed in the running turn.
    streamed: String,
    /// The error of the running turn (a refused prompt, an assistant message that failed).
    failure: Option<String>,
    usage: Usage,
    cost: Option<f64>,
}

impl Task {
    async fn run<R: AsyncRead + Unpin>(
        mut self,
        mut reader: BufReader<R>,
        mut child: Option<Child>,
        mut stop: mpsc::Receiver<()>,
    ) {
        let state = json!({"id": STATE_ID, "type": "get_state"});
        let mut failed = write_line(&self.writer, &state).await.is_err();
        let mut stopped = false;
        let mut buffer = Vec::new();
        while !failed {
            buffer.clear();
            tokio::select! {
                read = reader.read_until(b'\n', &mut buffer) => match read {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        let line = String::from_utf8_lossy(&buffer);
                        self.handle_line(line.trim_end_matches(['\n', '\r']));
                    }
                },
                _ = stop.recv() => { stopped = true; failed = true; }
            }
        }
        if !stopped && (self.busy.load(Ordering::SeqCst) || self.session_id.is_none()) {
            self.finish(Some("the agent exited unexpectedly".to_owned()));
        }
        let mut code = None;
        if let Some(child) = child.as_mut() {
            let _ = child.start_kill();
            code = child.wait().await.ok().and_then(|s| s.code());
        }
        (self.emit)(ChatEvent::Ended { code });
    }

    fn handle_line(&mut self, line: &str) {
        if line.trim().is_empty() {
            return;
        }
        let Ok(message) = serde_json::from_str::<Value>(line) else {
            (self.emit)(ChatEvent::Malformed {
                line: line.chars().take(200).collect(),
            });
            return;
        };
        let kind = message.get("type").and_then(Value::as_str).unwrap_or("");
        match kind {
            "response" => self.response(&message),
            "message_update" => {
                let event = message.get("assistantMessageEvent");
                if event.and_then(|e| e.get("type")).and_then(Value::as_str) == Some("text_delta")
                    && let Some(text) = event.and_then(|e| e.get("delta")).and_then(Value::as_str)
                {
                    self.streamed.push_str(text);
                    (self.emit)(ChatEvent::Text {
                        text: text.to_owned(),
                    });
                } else if event.and_then(|e| e.get("type")).and_then(Value::as_str)
                    == Some("thinking_delta")
                {
                    // Signal model activity without forwarding the contents of its reasoning.
                    (self.emit)(ChatEvent::Other {
                        kind: "thinking_delta".into(),
                    });
                }
            }
            "tool_execution_start" => (self.emit)(ChatEvent::ToolUse {
                id: str_field(&message, "toolCallId"),
                name: str_field(&message, "toolName"),
                input: message.get("args").cloned().unwrap_or(Value::Null),
            }),
            "tool_execution_end" => {
                let content = message.pointer("/result/content").and_then(Value::as_array);
                let text = content
                    .into_iter()
                    .flatten()
                    .filter_map(|v| v.get("text")?.as_str())
                    .collect::<Vec<_>>()
                    .join("\n");
                (self.emit)(ChatEvent::ToolResult {
                    id: str_field(&message, "toolCallId"),
                    text,
                    is_error: message
                        .get("isError")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                });
            }
            "auto_retry_start" => {
                self.streamed.clear();
                self.failure = None;
            }
            "agent_end" => self.take_messages(&message),
            "agent_settled" => {
                let failure = self.failure.take();
                self.finish(failure);
            }
            other => (self.emit)(ChatEvent::Other {
                kind: other.to_owned(),
            }),
        }
    }

    fn response(&mut self, message: &Value) {
        let id = message.get("id").and_then(Value::as_str).unwrap_or("");
        let ok = message.get("success").and_then(Value::as_bool) == Some(true);
        if id == STATE_ID {
            let data = message.get("data");
            let session_id = data
                .and_then(|d| d.get("sessionId"))
                .and_then(Value::as_str)
                .unwrap_or("pi")
                .to_owned();
            let model = data
                .and_then(|d| d.pointer("/model/id"))
                .and_then(Value::as_str)
                .map(str::to_owned);
            self.session_id = Some(session_id.clone());
            (self.emit)(ChatEvent::Started {
                session_id,
                model,
                tools: Vec::new(),
            });
            return;
        }
        if id.starts_with("prompt-") && !ok {
            let error = message
                .get("error")
                .and_then(Value::as_str)
                .unwrap_or("the agent refused the message")
                .to_owned();
            self.finish(Some(error));
        }
    }

    /// The run's assistant messages: their usage, and the error of one that failed.
    fn take_messages(&mut self, message: &Value) {
        let Some(messages) = message.get("messages").and_then(Value::as_array) else {
            return;
        };
        for m in messages
            .iter()
            .filter(|m| m.get("role").and_then(Value::as_str) == Some("assistant"))
        {
            if let Some(usage) = m.get("usage") {
                let n = |k: &str| usage.get(k).and_then(Value::as_u64).unwrap_or(0);
                self.usage.input_tokens += n("input");
                self.usage.output_tokens += n("output");
                self.usage.cache_read_tokens += n("cacheRead");
                self.usage.cache_creation_tokens += n("cacheWrite");
                if let Some(total) = usage.pointer("/cost/total").and_then(Value::as_f64) {
                    *self.cost.get_or_insert(0.0) += total;
                }
            }
            if let Some(content) = m.get("content").and_then(Value::as_array) {
                // Some providers send the final text without streaming text deltas.
                let text: String = content
                    .iter()
                    .filter(|part| part["type"] == "text")
                    .filter_map(|part| part["text"].as_str())
                    .collect();
                if !text.is_empty() {
                    self.streamed = text;
                }
            }
            self.failure =
                (m.get("stopReason").and_then(Value::as_str) == Some("error")).then(|| {
                    m.get("errorMessage")
                        .and_then(Value::as_str)
                        .unwrap_or("the agent's turn failed")
                        .to_owned()
                });
        }
    }

    fn finish(&mut self, failure: Option<String>) {
        if !self.busy.swap(false, Ordering::SeqCst) && failure.is_none() {
            return;
        }
        let text = std::mem::take(&mut self.streamed);
        (self.emit)(ChatEvent::TurnDone {
            session_id: self.session_id.clone(),
            is_error: failure.is_some(),
            result: failure.unwrap_or(text),
            usage: std::mem::take(&mut self.usage),
            cost_usd: self.cost.take(),
        });
    }
}

fn str_field(message: &Value, key: &str) -> String {
    message
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, duplex};

    fn collector() -> (Emit, Arc<std::sync::Mutex<Vec<ChatEvent>>>) {
        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let sink = Arc::clone(&events);
        let emit: Emit = Arc::new(move |e| sink.lock().unwrap().push(e));
        (emit, events)
    }

    async fn wait_for(
        events: &Arc<std::sync::Mutex<Vec<ChatEvent>>>,
        f: impl Fn(&ChatEvent) -> bool,
    ) {
        for _ in 0..200 {
            if events.lock().unwrap().iter().any(&f) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!("event not seen: {:?}", events.lock().unwrap());
    }

    #[test]
    fn chat_args_switch_tools_and_the_users_setup_off() {
        let args = pi_chat_args(Some("sonnet"), Some("only text"), None);
        for flag in [
            "--no-tools",
            "--no-session",
            "--no-extensions",
            "--no-context-files",
        ] {
            assert!(args.iter().any(|a| a == flag), "{flag}");
        }
        assert!(args.windows(2).any(|w| w == ["--mode", "rpc"]));
        assert!(args.windows(2).any(|w| w == ["--thinking", "medium"]));
        assert!(args.windows(2).any(|w| w == ["--model", "sonnet"]));
        assert!(
            args.windows(2)
                .any(|w| w == ["--system-prompt", "only text"])
        );
        assert!(
            !pi_chat_args(None, None, None)
                .iter()
                .any(|a| a == "--model")
        );
    }

    /// A fake Pi: answers the state request, streams two deltas for a prompt and settles.
    #[tokio::test]
    async fn a_turn_streams_text_and_ends_with_its_usage() {
        let (client, agent) = duplex(64 * 1024);
        let (agent_read, mut agent_write) = tokio::io::split(agent);
        let (client_read, client_write) = tokio::io::split(client);
        let (emit, events) = collector();
        let session = PiSession::start_io(client_read, client_write, None, emit);
        let fake = tokio::spawn(async move {
            let mut lines = BufReader::new(agent_read).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let v: Value = serde_json::from_str(&line).unwrap();
                let out = match v["type"].as_str().unwrap() {
                    "get_state" => vec![
                        json!({"type":"response","id":"state","command":"get_state","success":true,"data":{"sessionId":"s1","model":{"id":"m1"}}}),
                    ],
                    "prompt" => {
                        assert_eq!(v["message"], "hi");
                        vec![
                            json!({"type":"response","id":v["id"],"command":"prompt","success":true}),
                            json!({"type":"message_update","assistantMessageEvent":{"type":"text_delta","delta":"discarded partial text"}}),
                            json!({"type":"agent_end","messages":[{"role":"assistant","stopReason":"error","errorMessage":"503"}]}),
                            json!({"type":"auto_retry_start","attempt":1}),
                            json!({"type":"message_update","assistantMessageEvent":{"type":"text_delta","delta":"Hello\u{2028}"}}),
                            json!({"type":"message_update","assistantMessageEvent":{"type":"text_delta","delta":"lo"}}),
                            json!({"type":"agent_end","messages":[{"role":"assistant","stopReason":"stop","usage":{"input":10,"output":3,"cacheRead":1,"cacheWrite":0,"cost":{"total":0.5}}}]}),
                            json!({"type":"agent_settled"}),
                        ]
                    }
                    _ => vec![],
                };
                for m in out {
                    agent_write
                        .write_all(format!("{m}\n").as_bytes())
                        .await
                        .unwrap();
                }
            }
        });
        wait_for(&events, |e| matches!(e, ChatEvent::Started { .. })).await;
        session.send("hi").await.unwrap();
        wait_for(&events, |e| matches!(e, ChatEvent::TurnDone { .. })).await;
        let seen = events.lock().unwrap().clone();
        assert!(seen.contains(&ChatEvent::Started {
            session_id: "s1".into(),
            model: Some("m1".into()),
            tools: Vec::new()
        }));
        let done = seen
            .iter()
            .find_map(|e| match e {
                ChatEvent::TurnDone {
                    is_error,
                    result,
                    usage,
                    cost_usd,
                    ..
                } => Some((*is_error, result.clone(), usage.clone(), *cost_usd)),
                _ => None,
            })
            .unwrap();
        assert!(!done.0);
        assert_eq!(
            done.1, "Hello\u{2028}lo",
            "a U+2028 inside JSON is no line break"
        );
        assert_eq!(done.2.input_tokens, 10);
        assert_eq!(done.3, Some(0.5));
        // The next message may be sent.
        session.send("hi").await.unwrap();
        session.stop().await;
        wait_for(&events, |e| matches!(e, ChatEvent::Ended { .. })).await;
        fake.abort();
    }

    /// A fake Pi that answers the state request and then runs `on_prompt` for the first prompt.
    fn fake_pi(
        on_prompt: Option<Value>,
    ) -> (
        PiSession,
        Arc<std::sync::Mutex<Vec<ChatEvent>>>,
        tokio::task::JoinHandle<()>,
    ) {
        let (client, agent) = duplex(64 * 1024);
        let (agent_read, mut agent_write) = tokio::io::split(agent);
        let (client_read, client_write) = tokio::io::split(client);
        let (emit, events) = collector();
        let session = PiSession::start_io(client_read, client_write, None, emit);
        let fake = tokio::spawn(async move {
            let mut lines = BufReader::new(agent_read).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let v: Value = serde_json::from_str(&line).unwrap();
                if v["type"] == "get_state" {
                    let state =
                        b"{\"type\":\"response\",\"id\":\"state\",\"success\":true,\"data\":{}}\n";
                    agent_write.write_all(state).await.unwrap();
                }
                if v["type"] == "prompt" {
                    if let Some(out) = &on_prompt {
                        let settled = json!({"type":"agent_settled"});
                        agent_write
                            .write_all(format!("{out}\n{settled}\n").as_bytes())
                            .await
                            .unwrap();
                    }
                    return;
                }
            }
        });
        (session, events, fake)
    }

    #[tokio::test]
    async fn a_final_message_without_text_deltas_answers_the_turn() {
        let reply = json!({"type":"agent_end","messages":[{"role":"assistant","stopReason":"stop","content":[{"type":"thinking","thinking":"private"},{"type":"text","text":"final reply"}]}]});
        let (session, events, fake) = fake_pi(Some(reply));
        wait_for(&events, |e| matches!(e, ChatEvent::Started { .. })).await;
        session.send("go").await.unwrap();
        wait_for(&events, |e| matches!(e, ChatEvent::TurnDone { is_error: false, result, .. } if result == "final reply")).await;
        fake.await.unwrap();
    }

    #[tokio::test]
    async fn a_failed_turn_ends_with_its_error() {
        let failed = json!({"type":"agent_end","messages":[{"role":"assistant","stopReason":"error","errorMessage":"rate limited"}]});
        let (session, events, fake) = fake_pi(Some(failed));
        wait_for(&events, |e| matches!(e, ChatEvent::Started { .. })).await;
        session.send("go").await.unwrap();
        wait_for(&events, |e| {
            matches!(e, ChatEvent::TurnDone { is_error: true, result, .. } if result == "rate limited")
        })
        .await;
        fake.await.unwrap();
    }

    #[tokio::test]
    async fn a_crash_during_a_turn_ends_it_with_an_error() {
        let (session, events, fake) = fake_pi(None);
        wait_for(&events, |e| matches!(e, ChatEvent::Started { .. })).await;
        session.send("go").await.unwrap();
        fake.await.unwrap();
        wait_for(&events, |e| {
            matches!(e, ChatEvent::TurnDone { is_error: true, result, .. } if result.contains("exited"))
        })
        .await;
        wait_for(&events, |e| matches!(e, ChatEvent::Ended { .. })).await;
    }
}
