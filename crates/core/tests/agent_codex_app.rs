//! Contract tests of the Codex chat transport (`codex app-server`) against an in-process fake app
//! server (tokio duplex pipes, no network, no real CLI): handshake, streamed text, MCP tool call,
//! declined approvals, accepted elicitation of the handed-over MCP server only, cancel, crash and
//! stop. The message shapes follow the protocol of Codex 0.169 (`codex app-server generate-ts`).

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test helpers outside #[test] functions"
)]

use gitoodo_core::agent::codex_app::{CodexSession, app_server_command};
use gitoodo_core::agent::session::{McpServer, question_chat};
use gitoodo_core::agent::{AgentChannel, AgentConfig, AgentKind};
use gitoodo_core::orchestrator_chat::ChatEvent;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, DuplexStream, duplex};
use tokio::sync::mpsc;

#[derive(Default)]
struct Seen {
    methods: Vec<String>,
    thread_start: Option<Value>,
    turn_start: Option<Value>,
    /// Replies of the client to the server's requests, by request id.
    replies: Vec<(u64, Value)>,
}

async fn send(out: &mut DuplexStream, value: Value) {
    out.write_all(format!("{value}\n").as_bytes())
        .await
        .unwrap();
}

fn note(method: &str, params: Value) -> Value {
    json!({"method": method, "params": params})
}

fn completed(status: &str) -> Value {
    let error = if status == "failed" {
        json!({"message": "usage limit reached", "codexErrorInfo": null, "additionalDetails": null, "misalignment": null})
    } else {
        Value::Null
    };
    note(
        "turn/completed",
        json!({"threadId": "th1", "turn": {"id": "tu1", "items": [], "status": status, "error": error}}),
    )
}

/// The fake app server. Message "hello" streams text, calls an MCP tool, asks to run a command
/// (declined) and ends the turn; "elicit" asks for the gitoodo server and for another one;
/// "wait" ends only after `turn/interrupt`; "fail" ends the turn as failed; "crash" drops the
/// connection.
async fn fake_server(input: DuplexStream, mut out: DuplexStream, seen: Arc<Mutex<Seen>>) {
    let mut lines = BufReader::new(input).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        let msg: Value = serde_json::from_str(&line).unwrap();
        assert!(
            msg.get("jsonrpc").is_none(),
            "the app server speaks JSON-RPC without the tag"
        );
        if let Some(method) = msg.get("method").and_then(Value::as_str) {
            seen.lock().unwrap().methods.push(method.to_owned());
        }
        let id = msg.get("id").cloned().unwrap_or(Value::Null);
        match msg.get("method").and_then(Value::as_str) {
            Some("initialize") => {
                send(
                    &mut out,
                    json!({"id": id, "result": {"userAgent": "codex", "codexHome": "/h/.codex",
                    "platformFamily": "unix", "platformOs": "macos"}}),
                )
                .await;
            }
            Some("initialized") => {}
            Some("thread/start") => {
                seen.lock().unwrap().thread_start = Some(msg["params"].clone());
                send(
                    &mut out,
                    json!({"id": id, "result": {"thread": {"id": "th1"}, "model": "gpt-6-astra"}}),
                )
                .await;
            }
            Some("turn/start") => {
                seen.lock().unwrap().turn_start = Some(msg["params"].clone());
                let text = msg["params"]["input"][0]["text"]
                    .as_str()
                    .unwrap()
                    .to_owned();
                send(&mut out, json!({"id": id, "result": {"turn": {"id": "tu1", "status": "inProgress", "items": []}}})).await;
                send(
                    &mut out,
                    note(
                        "turn/started",
                        json!({"threadId": "th1", "turn": {"id": "tu1"}}),
                    ),
                )
                .await;
                match text.as_str() {
                    "hello" => {
                        for delta in ["Hello ", "world"] {
                            send(&mut out, note("item/agentMessage/delta",
                                json!({"threadId": "th1", "turnId": "tu1", "itemId": "m1", "delta": delta}))).await;
                        }
                        send(&mut out, note("item/started", json!({"threadId": "th1", "turnId": "tu1",
                            "item": {"type": "mcpToolCall", "id": "c1", "server": "gitoodo",
                                "tool": "context_items", "status": "inProgress", "arguments": {"repo": "o/r"}}}))).await;
                        send(
                            &mut out,
                            note(
                                "item/completed",
                                json!({"threadId": "th1", "turnId": "tu1",
                            "item": {"type": "mcpToolCall", "id": "c1", "server": "gitoodo",
                                "tool": "context_items", "status": "completed", "arguments": {},
                                "result": {"content": [{"type": "text", "text": "3 items"}]}}}),
                            ),
                        )
                        .await;
                        send(&mut out, json!({"id": 100, "method": "item/commandExecution/requestApproval",
                            "params": {"threadId": "th1", "turnId": "tu1", "itemId": "x", "command": "rm -rf /"}})).await;
                    }
                    "elicit" => {
                        for (rid, server) in [(101, "gitoodo"), (102, "other")] {
                            send(&mut out, json!({"id": rid, "method": "mcpServer/elicitation/request",
                                "params": {"threadId": "th1", "turnId": "tu1", "serverName": server,
                                    "mode": "form", "_meta": null, "message": "Allow?", "requestedSchema": {}}})).await;
                        }
                    }
                    "fail" => send(&mut out, completed("failed")).await,
                    "wait" => {}
                    _ => return,
                }
            }
            Some("turn/interrupt") => {
                assert_eq!(msg["params"], json!({"threadId": "th1", "turnId": "tu1"}));
                send(&mut out, json!({"id": id, "result": {}})).await;
                send(&mut out, completed("interrupted")).await;
            }
            None => {
                let rid = id.as_u64().unwrap();
                seen.lock()
                    .unwrap()
                    .replies
                    .push((rid, msg["result"].clone()));
                // The end of the turn follows the last answer of each prompt.
                if rid == 100 || rid == 102 {
                    send(&mut out, completed("completed")).await;
                }
            }
            _ => {}
        }
    }
}

struct Harness {
    session: CodexSession,
    events: mpsc::UnboundedReceiver<ChatEvent>,
    seen: Arc<Mutex<Seen>>,
}

fn config() -> AgentConfig {
    let mut config = AgentConfig::new(AgentKind::Codex, PathBuf::from("codex"));
    config.cwd = Some(PathBuf::from("/work"));
    config.model = Some("gpt-6-astra".into());
    config.instructions = Some("You are the orchestrator.".into());
    config.mcp_servers = vec![McpServer {
        name: "gitoodo".into(),
        command: PathBuf::from("/opt/gitoodo"),
        args: vec!["mcp".into()],
    }];
    config
}

fn harness(config: &AgentConfig) -> Harness {
    let (client_out, server_in) = duplex(64 * 1024);
    let (server_out, client_in) = duplex(64 * 1024);
    let seen = Arc::new(Mutex::new(Seen::default()));
    tokio::spawn(fake_server(server_in, server_out, Arc::clone(&seen)));
    let (tx, events) = mpsc::unbounded_channel();
    let emit: Arc<dyn Fn(ChatEvent) + Send + Sync> = Arc::new(move |e| {
        let _ = tx.send(e);
    });
    let session = CodexSession::start_io(client_in, client_out, None, config, emit);
    Harness {
        session,
        events,
        seen,
    }
}

async fn until(
    rx: &mut mpsc::UnboundedReceiver<ChatEvent>,
    last: fn(&ChatEvent) -> bool,
) -> Vec<ChatEvent> {
    let mut out = Vec::new();
    loop {
        let Ok(Some(event)) = tokio::time::timeout(Duration::from_secs(5), rx.recv()).await else {
            panic!("no event within 5 s or the event stream closed");
        };
        let done = last(&event);
        out.push(event);
        if done {
            return out;
        }
    }
}

const fn is_turn_done(e: &ChatEvent) -> bool {
    matches!(e, ChatEvent::TurnDone { .. })
}

#[tokio::test]
async fn handshake_then_streamed_turn_with_tool_call_and_declined_command() {
    let mut h = harness(&config());
    h.session.send("hello").await.unwrap();
    let events = until(&mut h.events, is_turn_done).await;
    assert!(events.contains(&ChatEvent::Started {
        session_id: "th1".into(),
        model: Some("gpt-6-astra".into()),
        tools: Vec::new(),
    }));
    let text: String = events
        .iter()
        .filter_map(|e| match e {
            ChatEvent::Text { text } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(text, "Hello world");
    assert!(events.contains(&ChatEvent::ToolUse {
        id: "c1".into(),
        name: "mcp__gitoodo__context_items".into(),
        input: json!({"repo": "o/r"}),
    }));
    assert!(events.contains(&ChatEvent::ToolResult {
        id: "c1".into(),
        text: "3 items".into(),
        is_error: false,
    }));
    assert!(events.contains(&ChatEvent::Other {
        kind: "permission_denied".into()
    }));
    let Some(ChatEvent::TurnDone {
        is_error, result, ..
    }) = events.last()
    else {
        panic!("the turn ends");
    };
    assert!(!is_error);
    assert_eq!(result, "Hello world");

    let seen = h.seen.lock().unwrap();
    assert_eq!(
        seen.methods[..4],
        ["initialize", "initialized", "thread/start", "turn/start"]
    );
    let start = seen.thread_start.as_ref().unwrap();
    assert_eq!(start["cwd"], "/work");
    assert_eq!(start["model"], "gpt-6-astra");
    assert_eq!(start["sandbox"], "read-only");
    assert_eq!(start["approvalPolicy"], "untrusted");
    assert_eq!(start["ephemeral"], true);
    assert_eq!(start["developerInstructions"], "You are the orchestrator.");
    let turn = seen.turn_start.as_ref().unwrap();
    assert_eq!(turn["threadId"], "th1");
    assert_eq!(turn["input"][0]["text"], "hello");
    assert_eq!(seen.replies, [(100, json!({"decision": "decline"}))]);
}

#[tokio::test]
async fn only_the_handed_over_mcp_server_is_accepted() {
    let mut h = harness(&config());
    h.session.send("elicit").await.unwrap();
    until(&mut h.events, is_turn_done).await;
    let seen = h.seen.lock().unwrap();
    let action = |rid| {
        seen.replies
            .iter()
            .find(|(id, _)| *id == rid)
            .map(|(_, r)| r["action"].clone())
            .unwrap()
    };
    assert_eq!(action(101), "accept");
    assert_eq!(action(102), "decline");
}

#[tokio::test]
async fn a_question_card_chat_accepts_no_tool_at_all() {
    let config = question_chat(AgentKind::Codex, PathBuf::from("codex"), None);
    assert!(config.mcp_servers.is_empty());
    let mut h = harness(&config);
    h.session.send("elicit").await.unwrap();
    until(&mut h.events, is_turn_done).await;
    let seen = h.seen.lock().unwrap();
    assert!(seen.replies.iter().all(|(_, r)| r["action"] == "decline"));
    let start = seen.thread_start.as_ref().unwrap();
    assert!(start.get("model").is_none());
    assert!(
        start["developerInstructions"]
            .as_str()
            .unwrap()
            .contains("no tools")
    );
}

#[tokio::test]
async fn second_message_is_refused_while_a_turn_runs_and_cancel_ends_it() {
    let mut h = harness(&config());
    h.session.send("wait").await.unwrap();
    // The turn is named before cancel can address it.
    until(
        &mut h.events,
        |e| matches!(e, ChatEvent::Other { kind } if kind == "turn/started"),
    )
    .await
    .len();
    let refused = h.session.send("again").await.unwrap_err();
    assert!(refused.contains("still answering"));
    h.session.cancel().await;
    let events = until(&mut h.events, is_turn_done).await;
    assert!(matches!(
        events.last(),
        Some(ChatEvent::TurnDone { is_error: false, result, .. }) if result == "cancelled"
    ));
    assert!(
        h.seen
            .lock()
            .unwrap()
            .methods
            .contains(&"turn/interrupt".to_owned())
    );
    // The next message may go.
    h.session.send("fail").await.unwrap();
    let events = until(&mut h.events, is_turn_done).await;
    assert!(matches!(
        events.last(),
        Some(ChatEvent::TurnDone { is_error: true, result, .. }) if result == "usage limit reached"
    ));
}

#[tokio::test]
async fn a_crash_during_a_turn_is_an_error_then_ended() {
    let mut h = harness(&config());
    h.session.send("crash").await.unwrap();
    let events = until(&mut h.events, |e| matches!(e, ChatEvent::Ended { .. })).await;
    assert!(events.iter().any(|e| matches!(
        e,
        ChatEvent::TurnDone { is_error: true, result, .. } if result.contains("exited unexpectedly")
    )));
}

/// A Codex without the app server (too old) ends before the chat starts: the error says to update.
#[tokio::test]
async fn a_codex_that_ends_before_the_chat_starts_names_the_update() {
    let (client_out, server_in) = duplex(1024);
    let (server_out, client_in) = duplex(1024);
    drop((server_in, server_out));
    let (tx, mut events) = mpsc::unbounded_channel();
    let emit: Arc<dyn Fn(ChatEvent) + Send + Sync> = Arc::new(move |e| {
        let _ = tx.send(e);
    });
    let _session = CodexSession::start_io(client_in, client_out, None, &config(), emit);
    let events = until(&mut events, |e| matches!(e, ChatEvent::Ended { .. })).await;
    assert!(events.iter().any(|e| matches!(
        e,
        ChatEvent::TurnDone { is_error: true, result, .. } if result.contains("npm install -g @openai/codex")
    )));
}

#[tokio::test]
async fn stop_ends_the_stream() {
    let mut h = harness(&config());
    until(&mut h.events, |e| matches!(e, ChatEvent::Started { .. })).await;
    h.session.stop().await;
    let events = until(&mut h.events, |e| matches!(e, ChatEvent::Ended { .. })).await;
    assert!(!events.iter().any(is_turn_done));
}

#[test]
fn the_child_runs_the_app_server_without_an_api_key() {
    let mut config = config();
    config.env = gitoodo_core::agent::env::filter([
        ("OPENAI_API_KEY".into(), "x".into()),
        ("CODEX_API_KEY".into(), "x".into()),
        ("HOME".into(), "/h".into()),
    ]);
    let command = app_server_command(&config);
    let args: Vec<String> = command
        .as_std()
        .get_args()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert_eq!(args[0], "app-server");
    assert!(args.contains(&r#"mcp_servers.gitoodo.command="/opt/gitoodo""#.to_owned()));
    let vars: Vec<String> = command
        .as_std()
        .get_envs()
        .filter_map(|(k, v)| v.map(|_| k.to_string_lossy().into_owned()))
        .collect();
    assert_eq!(vars, ["HOME"]);
}
