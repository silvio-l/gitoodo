//! Contract tests of the ACP transport (#424, #342) against an in-process fake agent (tokio duplex
//! pipes, no network, no real CLI): handshake, streamed text, tool call and permission request,
//! cancel, crash, plus the command line and detection of the known agents. Every contract test
//! runs once per ACP agent; the fake speaks that agent's dialect (its MCP tool-call titles).

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test helpers outside #[test] functions"
)]

use gitoodo_core::agent::acp::{
    AcpSession, AgentReadiness, LoginHint, RowNotice, RowState, acp_args, agent_rows_in,
    chat_readiness_at, credential_file, readiness_in, worker_rows_in,
};
use gitoodo_core::agent::session::{McpServer, acp_command};
use gitoodo_core::agent::{AgentChannel, AgentConfig, AgentKind, Transport};
use gitoodo_core::orchestration::config::AgentPrograms;
use gitoodo_core::orchestrator_chat::ChatEvent;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, DuplexStream, duplex};
use tokio::sync::mpsc;

/// What the fake agent saw, for assertions.
#[derive(Default)]
struct Seen {
    methods: Vec<String>,
    initialize: Option<Value>,
    prompt: Option<Value>,
    new_session: Option<Value>,
    permission_reply: Option<Value>,
}

async fn send(out: &mut DuplexStream, value: Value) {
    out.write_all(format!("{value}\n").as_bytes())
        .await
        .unwrap();
}

fn update(update: Value) -> Value {
    json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s1","update":update}})
}

/// The fake agent. Prompt "hello" streams text, calls a tool behind a permission request and
/// ends the turn; "wait" answers only after `session/cancel`; "crash" drops the connection.
/// The ACP agents the contract tests run against (Codex runs its app server instead, see
/// `agent_codex_app.rs`).
const ACP_AGENTS: [AgentKind; 4] = [
    AgentKind::Gemini,
    AgentKind::OpenCode,
    AgentKind::Antigravity,
    AgentKind::Acp,
];

/// How the agent titles a call of an MCP tool (see `normalize_tool_name`).
fn mcp_title(kind: AgentKind, server: &str, tool: &str) -> String {
    match kind {
        AgentKind::Gemini => format!("{tool} ({server} MCP Server)"),
        // OpenCode names an MCP tool `<server>_<tool>` (#1821).
        AgentKind::OpenCode => format!("{server}_{tool}"),
        // Antigravity titles it `Run mcp_<server>_<tool>` and names it apart ([`mcp_name`]).
        AgentKind::Antigravity => format!("Run mcp_{server}_{tool}"),
        // An unknown ACP agent in Claude Code's form.
        AgentKind::Acp => format!("mcp__{server}__{tool}"),
        AgentKind::Codex | AgentKind::ClaudeCode | AgentKind::Pi => {
            panic!("{kind:?} does not run over ACP")
        }
    }
}

/// The tool's own name beside the title, as only Antigravity sends it (`mcp_<server>_<tool>`).
fn mcp_name(kind: AgentKind, server: &str, tool: &str) -> Value {
    if kind == AgentKind::Antigravity {
        json!(format!("mcp_{server}_{tool}"))
    } else {
        Value::Null
    }
}

async fn fake_agent(
    kind: AgentKind,
    images: bool,
    input: DuplexStream,
    mut out: DuplexStream,
    seen: Arc<Mutex<Seen>>,
) {
    let mut lines = BufReader::new(input).lines();
    let mut prompt_id = Value::Null;
    let mut announced_call = None;
    while let Ok(Some(line)) = lines.next_line().await {
        let msg: Value = serde_json::from_str(&line).unwrap();
        if let Some(method) = msg.get("method").and_then(Value::as_str) {
            seen.lock().unwrap().methods.push(method.to_owned());
        }
        let id = msg.get("id").cloned().unwrap_or(Value::Null);
        match msg.get("method").and_then(Value::as_str) {
            Some("initialize") => {
                seen.lock().unwrap().initialize = Some(msg["params"].clone());
                send(
                    &mut out,
                    json!({"jsonrpc":"2.0","id":id,"result":{"protocolVersion":1,
                        "agentCapabilities":{"promptCapabilities":{"image":images}}}}),
                )
                .await;
            }
            Some("session/new") => {
                seen.lock().unwrap().new_session = Some(msg["params"].clone());
                send(
                    &mut out,
                    json!({"jsonrpc":"2.0","id":id,"result":{"sessionId":"s1"}}),
                )
                .await;
            }
            Some("session/prompt") => {
                seen.lock().unwrap().prompt = Some(msg["params"].clone());
                // The user's message is the last block (instructions may come first).
                let text = msg["params"]["prompt"]
                    .as_array()
                    .and_then(|blocks| blocks.last())
                    .and_then(|block| block["text"].as_str())
                    .unwrap()
                    .to_owned();
                match text.as_str() {
                    "hello" => {
                        announced_call = Some("t1");
                        for chunk in ["Hello ", "world"] {
                            send(
                                &mut out,
                                update(json!({"sessionUpdate":"agent_message_chunk",
                                "content":{"type":"text","text":chunk}})),
                            )
                            .await;
                        }
                        send(&mut out, update(json!({"sessionUpdate":"tool_call","toolCallId":"t1",
                            "title":"Run ls","kind":"execute","status":"pending","rawInput":{"cmd":"ls"}}))).await;
                        send(
                            &mut out,
                            json!({"jsonrpc":"2.0","id":100,"method":"session/request_permission",
                            "params":{"sessionId":"s1","toolCall":{"toolCallId":"t1"},"options":[
                                {"optionId":"allow","name":"Allow","kind":"allow_once"},
                                {"optionId":"deny","name":"Deny","kind":"reject_once"}]}}),
                        )
                        .await;
                        prompt_id = id;
                    }
                    "propose" | "unannounced" => {
                        let tool_call_id = if text == "propose" {
                            announced_call = Some("t2");
                            send(
                                &mut out,
                                update(json!({"sessionUpdate":"tool_call","toolCallId":"t2",
                                "title":mcp_title(kind, "gitoodo", "forge_propose_change"),
                                "name":mcp_name(kind, "gitoodo", "forge_propose_change"),
                                "status":"pending","rawInput":{"change":"comment"}})),
                            )
                            .await;
                            "t2"
                        } else {
                            "unknown"
                        };
                        send(
                            &mut out,
                            json!({"jsonrpc":"2.0","id":100,"method":"session/request_permission",
                            "params":{"sessionId":"s1","toolCall":{"toolCallId":tool_call_id},"options":[
                                {"optionId":"allow","name":"Allow","kind":"allow_once"},
                                {"optionId":"deny","name":"Deny","kind":"reject_once"}]}}),
                        )
                        .await;
                        prompt_id = id;
                    }
                    "wait" => prompt_id = id,
                    // The agent's sign-in is gone (ACP's `auth_required`).
                    "signed-out" => {
                        send(
                            &mut out,
                            json!({"jsonrpc":"2.0","id":id,"error":{"code":-32000,
                                "message":"Authentication required"}}),
                        )
                        .await;
                    }
                    _ => return, // crash: both pipe ends drop
                }
            }
            Some("session/cancel") => {
                send(
                    &mut out,
                    json!({"jsonrpc":"2.0","id":prompt_id,"result":{"stopReason":"cancelled"}}),
                )
                .await;
            }
            None if id == json!(100) => {
                seen.lock().unwrap().permission_reply = Some(msg["result"].clone());
                if let Some(tool_call_id) = announced_call.take() {
                    let (status, text) = if msg["result"]["outcome"]["optionId"] == "allow" {
                        ("completed", "proposed")
                    } else {
                        ("failed", "denied")
                    };
                    send(
                        &mut out,
                        update(json!({"sessionUpdate":"tool_call_update","toolCallId":tool_call_id,
                            "status":status,"content":[{"type":"content","content":{"type":"text","text":text}}]})),
                    )
                    .await;
                }
                send(
                    &mut out,
                    json!({"jsonrpc":"2.0","id":prompt_id,"result":{"stopReason":"end_turn"}}),
                )
                .await;
            }
            _ => {}
        }
    }
}

struct Harness {
    session: AcpSession,
    events: mpsc::UnboundedReceiver<ChatEvent>,
    seen: Arc<Mutex<Seen>>,
}

fn harness(kind: AgentKind) -> Harness {
    let mut config = AgentConfig::new(kind, PathBuf::from(kind.program()));
    config.cwd = Some(PathBuf::from("/work"));
    harness_with(&config)
}

fn harness_with(config: &AgentConfig) -> Harness {
    let (client_out, agent_in) = duplex(64 * 1024);
    let (agent_out, client_in) = duplex(64 * 1024);
    let seen = Arc::new(Mutex::new(Seen::default()));
    // A model named "with-images" makes the fake take images (`promptCapabilities.image`).
    tokio::spawn(fake_agent(
        config.kind,
        config.model.as_deref() == Some("with-images"),
        agent_in,
        agent_out,
        Arc::clone(&seen),
    ));
    let (tx, events) = mpsc::unbounded_channel();
    let emit: Arc<dyn Fn(ChatEvent) + Send + Sync> = Arc::new(move |e| {
        let _ = tx.send(e);
    });
    let session = AcpSession::start_io(client_in, client_out, None, config, emit);
    Harness {
        session,
        events,
        seen,
    }
}

/// Events up to and including the first one `last` accepts.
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
async fn handshake_then_streamed_turn_with_denied_tool_call() {
    for kind in ACP_AGENTS {
        streamed_turn_with_denied_tool_call(kind).await;
    }
}

async fn streamed_turn_with_denied_tool_call(kind: AgentKind) {
    let mut h = harness(kind);
    h.session.send("hello").await.unwrap();
    let events = until(&mut h.events, is_turn_done).await;

    assert!(matches!(&events[0], ChatEvent::Started { session_id, .. } if session_id == "s1"));
    let texts: Vec<&str> = events
        .iter()
        .filter_map(|e| {
            if let ChatEvent::Text { text } = e {
                Some(text.as_str())
            } else {
                None
            }
        })
        .collect();
    assert_eq!(texts, ["Hello ", "world"]);
    assert!(events.iter().any(|e| matches!(e,
        ChatEvent::ToolUse { id, name, input } if id == "t1" && name == "Run ls" && input["cmd"] == "ls")));
    assert!(
        events
            .iter()
            .any(|e| matches!(e, ChatEvent::Other { kind } if kind == "permission_denied"))
    );
    assert!(events.iter().any(|e| matches!(e,
        ChatEvent::ToolResult { id, text, is_error } if id == "t1" && text == "denied" && *is_error)));
    assert!(
        matches!(events.last(), Some(ChatEvent::TurnDone { is_error: false, result, .. }) if result == "Hello world")
    );

    let seen = h.seen.lock().unwrap();
    assert_eq!(
        &seen.methods[..3],
        ["initialize", "session/new", "session/prompt"]
    );
    let init = seen.initialize.as_ref().unwrap();
    assert_eq!(init["protocolVersion"], 1);
    assert_eq!(init["clientCapabilities"]["fs"]["readTextFile"], false);
    assert_eq!(seen.prompt.as_ref().unwrap()["sessionId"], "s1");
    assert_eq!(
        seen.permission_reply.as_ref().unwrap(),
        &json!({"outcome": {"outcome": "selected", "optionId": "deny"}})
    );
}

#[tokio::test]
async fn the_gitoodo_mcp_server_is_offered_and_only_its_tools_are_allowed() {
    for kind in ACP_AGENTS {
        only_gitoodo_tools_are_allowed(kind).await;
    }
}

async fn only_gitoodo_tools_are_allowed(kind: AgentKind) {
    let mut config = AgentConfig::new(kind, PathBuf::from(kind.program()));
    config.mcp_servers = vec![McpServer {
        name: "gitoodo".into(),
        command: PathBuf::from("/bin/gitoodo"),
        args: vec!["mcp".into(), "--scope".into(), "repo:a/b".into()],
    }];
    config.instructions = Some("You are the orchestrator assistant.".into());
    let mut h = harness_with(&config);
    h.session.send("propose").await.unwrap();
    let events = until(&mut h.events, is_turn_done).await;

    assert!(events.iter().any(|e| matches!(e,
        ChatEvent::ToolUse { id, name, .. } if id == "t2" && name == "mcp__gitoodo__forge_propose_change")));
    assert!(events.iter().any(|e| matches!(e,
        ChatEvent::ToolResult { id, is_error, .. } if id == "t2" && !*is_error)));
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, ChatEvent::Other { kind } if kind == "permission_denied"))
    );
    {
        let seen = h.seen.lock().unwrap();
        assert_eq!(
            seen.new_session.as_ref().unwrap()["mcpServers"],
            json!([{"name": "gitoodo", "command": "/bin/gitoodo",
                "args": ["mcp", "--scope", "repo:a/b"], "env": []}])
        );
        assert_eq!(
            seen.permission_reply.as_ref().unwrap(),
            &json!({"outcome": {"outcome": "selected", "optionId": "allow"}})
        );
        let prompt = &seen.prompt.as_ref().unwrap()["prompt"];
        assert_eq!(prompt[0]["text"], "You are the orchestrator assistant.");
        assert_eq!(prompt[1]["text"], "propose");
    }

    // Built-in tools and unknown call IDs are denied even with an MCP server configured.
    // Instructions are sent only with the first message.
    for prompt in ["unannounced", "hello"] {
        h.session.send(prompt).await.unwrap();
        let events = until(&mut h.events, is_turn_done).await;
        let seen = h.seen.lock().unwrap();
        assert_eq!(
            seen.prompt.as_ref().unwrap()["prompt"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            seen.permission_reply.as_ref().unwrap(),
            &json!({"outcome": {"outcome": "selected", "optionId": "deny"}}),
            "{kind:?}: {prompt}"
        );
        assert!(
            events
                .iter()
                .any(|e| matches!(e, ChatEvent::Other { kind } if kind == "permission_denied")),
            "{kind:?}: {prompt}"
        );
    }
}

#[tokio::test]
async fn second_message_is_refused_while_a_turn_runs_and_cancel_ends_it() {
    for kind in ACP_AGENTS {
        refused_while_running_then_cancelled(kind).await;
    }
}

async fn refused_while_running_then_cancelled(kind: AgentKind) {
    let mut h = harness(kind);
    h.session.send("wait").await.unwrap();
    assert!(h.session.send("again").await.is_err());
    h.session.cancel().await;
    let events = until(&mut h.events, is_turn_done).await;
    assert!(
        matches!(events.last(), Some(ChatEvent::TurnDone { is_error: false, result, .. }) if result == "cancelled")
    );
    assert!(
        h.seen
            .lock()
            .unwrap()
            .methods
            .contains(&"session/cancel".to_owned())
    );
    // The turn is over, so the next message is accepted again.
    h.session.send("wait").await.unwrap();
}

#[tokio::test]
async fn agent_crash_during_a_turn_is_an_error_event_then_ended() {
    for kind in ACP_AGENTS {
        let mut h = harness(kind);
        h.session.send("boom").await.unwrap();
        let events = until(&mut h.events, |e| matches!(e, ChatEvent::Ended { .. })).await;
        assert!(
            events
                .iter()
                .any(|e| matches!(e, ChatEvent::TurnDone { is_error: true, .. })),
            "{kind:?}"
        );
    }
}

/// A turn the agent refuses for its sign-in says so right before its failed end, so the worker
/// reports the sign-in and not a failed turn.
#[tokio::test]
async fn a_sign_in_error_is_told_before_the_turn_ends() {
    for kind in ACP_AGENTS {
        let mut h = harness(kind);
        h.session.send("signed-out").await.unwrap();
        let events = until(&mut h.events, is_turn_done).await;
        let n = events.len();
        assert!(n >= 2, "{kind:?}: {events:?}");
        assert_eq!(
            events[n - 2],
            ChatEvent::Other {
                kind: "acp_sign_in".into()
            },
            "{kind:?}"
        );
        assert!(
            matches!(&events[n - 1], ChatEvent::TurnDone { is_error: true, result, .. }
                if result == "Authentication required"),
            "{kind:?}: {events:?}"
        );
    }
}

#[tokio::test]
async fn stop_ends_the_stream() {
    for kind in ACP_AGENTS {
        let mut h = harness(kind);
        h.session.send("wait").await.unwrap();
        h.session.stop().await;
        let events = until(&mut h.events, |e| matches!(e, ChatEvent::Ended { .. })).await;
        assert!(!events.iter().any(is_turn_done), "{kind:?}");
    }
}

/// The question chat runs without MCP servers: an MCP tool call, too, is denied there.
#[tokio::test]
async fn without_mcp_servers_even_a_gitoodo_tool_is_denied() {
    for kind in ACP_AGENTS {
        let mut h = harness(kind);
        h.session.send("propose").await.unwrap();
        let events = until(&mut h.events, is_turn_done).await;
        // OpenCode's `<server>_<tool>` and Antigravity's `mcp_<server>_<tool>` are read as an MCP
        // tool only for a server handed over.
        let name = match kind {
            AgentKind::OpenCode => "gitoodo_forge_propose_change",
            AgentKind::Antigravity => "mcp_gitoodo_forge_propose_change",
            _ => "mcp__gitoodo__forge_propose_change",
        };
        assert!(
            events.iter().any(|e| matches!(e,
                ChatEvent::ToolUse { name: n, .. } if n == name)),
            "{kind:?}"
        );
        assert!(
            events
                .iter()
                .any(|e| matches!(e, ChatEvent::Other { kind } if kind == "permission_denied")),
            "{kind:?}"
        );
        assert_eq!(
            h.seen.lock().unwrap().permission_reply.as_ref().unwrap(),
            &json!({"outcome": {"outcome": "selected", "optionId": "deny"}}),
            "{kind:?}"
        );
    }
}

/// A chat with an installed Gemini CLI whose help lists `--acp` (0.33.0 on) starts it with that
/// switch; one that lists only `--experimental-acp` keeps the earlier spelling.
#[cfg(unix)]
#[test]
fn a_chat_spells_the_acp_switch_as_the_installed_gemini_takes_it() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = tempfile::tempdir().unwrap();
    let fake = |folder: &str, options: &str| {
        let at = dir.path().join(folder);
        std::fs::create_dir_all(&at).unwrap();
        let program = at.join("gemini");
        std::fs::write(
            &program,
            format!("#!/bin/sh\nif [ \"$1\" = --help ]; then printf 'Options:\\n{options}'; exit 0; fi\nexit 1\n"),
        )
        .unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        program
    };
    let args = |program: PathBuf| {
        let mut config = AgentConfig::new(AgentKind::Gemini, program);
        config.model = Some("gemini-2.5-pro".into());
        acp_command(&config)
            .as_std()
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect::<Vec<_>>()
    };
    let new = fake(
        "new",
        "      --acp               Starts the agent in ACP mode   [boolean]\\n      --experimental-acp  Starts the agent in ACP mode (deprecated, use --acp instead)\\n",
    );
    assert_eq!(args(new), ["--acp", "--model", "gemini-2.5-pro"]);
    let old = fake(
        "old",
        "      --experimental-acp  Starts the agent in ACP mode   [boolean]\\n",
    );
    assert_eq!(
        args(old),
        ["--experimental-acp", "--model", "gemini-2.5-pro"]
    );
}

fn args_of(kind: AgentKind, program: PathBuf, model: Option<&str>) -> Vec<String> {
    let mut config = AgentConfig::new(kind, program);
    config.model = model.map(str::to_owned);
    acp_command(&config)
        .as_std()
        .get_args()
        .map(|a| a.to_string_lossy().into_owned())
        .collect()
}

#[test]
fn agent_profiles_build_their_command_line() {
    // Use missing executables so capability probing cannot pick up a CLI from PATH.
    let programs = tempfile::tempdir().unwrap();
    let table: [(AgentKind, &str, Option<&str>, &[&str]); 4] = [
        (AgentKind::Gemini, "gemini", None, &["--experimental-acp"]),
        // OpenCode takes its model as inline configuration, not as an argument (#1821).
        (AgentKind::OpenCode, "opencode", None, &["acp"]),
        (
            AgentKind::OpenCode,
            "opencode",
            Some("ollama/qwen3"),
            &["acp"],
        ),
        (
            AgentKind::Gemini,
            "gemini",
            Some("gemini-2.5-pro"),
            &["--experimental-acp", "--model", "gemini-2.5-pro"],
        ),
    ];
    for (kind, program, model, expected) in table {
        assert_eq!(kind.program(), program);
        assert_eq!(kind.transport(), Transport::Acp);
        assert_eq!(acp_args(kind, model), expected);
        assert_eq!(
            args_of(kind, programs.path().join(program), model),
            expected
        );
    }
    assert_eq!(AgentKind::ClaudeCode.transport(), Transport::StreamJson);
    assert_eq!(AgentKind::Pi.transport(), Transport::PiRpc);
    assert_eq!(AgentKind::Acp.transport(), Transport::Acp);
    assert_eq!(AgentKind::Codex.program(), "codex");
    assert_eq!(AgentKind::Codex.transport(), Transport::AppServer);
}

/// The ACP agent the user configures (#1821) starts its program with exactly the arguments set
/// for it, nothing of Gitoodo's in between.
#[test]
fn the_configured_acp_agent_starts_with_its_own_arguments() {
    let mut config = AgentConfig::new(AgentKind::Acp, PathBuf::from("/opt/my-agent"));
    config.args = vec!["--acp".into(), "--profile".into(), "work tree".into()];
    config.model = Some("ignored".into());
    let command = acp_command(&config);
    assert_eq!(command.as_std().get_program(), "/opt/my-agent");
    let args: Vec<String> = command
        .as_std()
        .get_args()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert_eq!(args, ["--acp", "--profile", "work tree"]);
}

/// An OpenCode chat may only write text and call the tools of the MCP servers it was handed
/// (#1821): every other tool is denied in the inline configuration, the model set there too.
#[test]
fn an_opencode_chat_denies_every_tool_but_gitoodos() {
    let env_of = |config: &AgentConfig| -> serde_json::Value {
        let command = acp_command(config);
        let content = command
            .as_std()
            .get_envs()
            .find(|(k, _)| *k == "OPENCODE_CONFIG_CONTENT")
            .and_then(|(_, v)| v)
            .unwrap()
            .to_string_lossy()
            .into_owned();
        serde_json::from_str(&content).unwrap()
    };
    let mut config = AgentConfig::new(AgentKind::OpenCode, PathBuf::from("opencode"));
    let drafting = env_of(&config);
    assert_eq!(drafting["permission"], json!({"*": "deny"}));
    assert!(drafting.get("model").is_none());
    assert_eq!(
        drafting["compaction"],
        json!({"auto": true, "background": false})
    );
    config.model = Some("ollama/qwen3".into());
    config.mcp_servers = vec![McpServer {
        name: "gitoodo".into(),
        command: PathBuf::from("gitoodo"),
        args: vec!["mcp".into()],
    }];
    let chat = env_of(&config);
    assert_eq!(chat["model"], "ollama/qwen3");
    // OpenCode takes the last rule that matches: the server's tools after the catch-all.
    assert_eq!(
        serde_json::to_string(&chat["permission"]).unwrap(),
        r#"{"*":"deny","gitoodo_*":"allow"}"#
    );
    // Gemini CLI gets nothing of it.
    let gemini = AgentConfig::new(AgentKind::Gemini, PathBuf::from("gemini"));
    assert!(
        acp_command(&gemini)
            .as_std()
            .get_envs()
            .all(|(k, _)| k != "OPENCODE_CONFIG_CONTENT")
    );
}

/// The ACP agent has no program of its own to look for (#1821): without one set it is not
/// installed, with a reason that points to the dispatcher settings and no install command.
#[test]
fn the_acp_agent_needs_a_program_set() {
    let bin = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let dirs = [bin.path().to_path_buf()];
    let rows = agent_rows_in(&AgentPrograms::default(), &dirs, Some(home.path()));
    let acp = rows.iter().find(|r| r.kind == AgentKind::Acp).unwrap();
    assert_eq!(acp.state, RowState::NotInstalled);
    assert_eq!(acp.fix, None);
    assert!(
        acp.reason
            .as_deref()
            .unwrap()
            .contains("dispatcher settings")
    );
    fake_program(bin.path(), "my-agent");
    let mut programs = AgentPrograms::default();
    programs.set(AgentKind::Acp, "my-agent");
    let rows = agent_rows_in(&programs, &dirs, Some(home.path()));
    let acp = rows.iter().find(|r| r.kind == AgentKind::Acp).unwrap();
    assert_eq!(acp.state, RowState::Ready);
    assert_eq!(acp.login, Some(LoginHint::Unknown));
}

#[test]
fn the_acp_child_never_gets_an_api_key() {
    let mut config = AgentConfig::new(AgentKind::Gemini, PathBuf::from("gemini"));
    config.env = gitoodo_core::agent::env::filter([
        ("GEMINI_API_KEY".into(), "x".into()),
        ("OPENAI_API_KEY".into(), "x".into()),
        ("HOME".into(), "/h".into()),
    ]);
    let command = acp_command(&config);
    let vars: Vec<String> = command
        .as_std()
        .get_envs()
        .filter_map(|(k, v)| v.map(|_| k.to_string_lossy().into_owned()))
        .collect();
    assert_eq!(vars, ["HOME"]);
}

fn fake_program(dir: &std::path::Path, name: &str) -> PathBuf {
    let path = dir.join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
    std::fs::write(&path, "").unwrap();
    path
}

#[test]
fn detection_reports_installed_login_and_a_plain_reason() {
    let bin = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let dirs = [bin.path().to_path_buf()];
    let version = |_: &std::path::Path| Some("1.2.3".to_owned());

    for kind in [AgentKind::Gemini, AgentKind::Codex] {
        let missing = readiness_in(kind, &dirs, Some(home.path()), version);
        assert!(
            matches!(&missing, AgentReadiness::NotInstalled { reason } if reason.contains("npm install"))
        );

        let program = fake_program(bin.path(), kind.program());
        let logged_out = readiness_in(kind, &dirs, Some(home.path()), version);
        assert!(
            matches!(&logged_out, AgentReadiness::NotLoggedIn { version: Some(v), reason, .. }
            if v == "1.2.3" && reason.contains("not logged in"))
        );

        let credential = home.path().join(credential_file(kind).unwrap());
        std::fs::create_dir_all(credential.parent().unwrap()).unwrap();
        std::fs::write(&credential, "never read").unwrap();
        let ready = readiness_in(kind, &dirs, Some(home.path()), version);
        assert!(matches!(
            ready,
            AgentReadiness::Ready {
                login: LoginHint::LoggedIn,
                ..
            }
        ));
        std::fs::remove_file(program).unwrap();
    }
}

/// Gemini CLI signed in with a Google account (`oauth-personal`) is not usable: Google serves it
/// only with an API key; the row says so, pointing to Antigravity.
#[test]
fn a_gemini_subscription_login_is_named_as_ended() {
    let bin = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let dirs = [bin.path().to_path_buf()];
    fake_program(bin.path(), AgentKind::Gemini.program());
    let gemini = home.path().join(".gemini");
    std::fs::create_dir_all(&gemini).unwrap();
    std::fs::write(gemini.join("oauth_creds.json"), "never read").unwrap();
    std::fs::write(
        gemini.join("settings.json"),
        r#"{"security":{"auth":{"selectedType":"oauth-personal"}}}"#,
    )
    .unwrap();
    let rows = agent_rows_in(&AgentPrograms::default(), &dirs, Some(home.path()));
    let row = rows.iter().find(|r| r.kind == AgentKind::Gemini).unwrap();
    assert_eq!(row.state, RowState::NotLoggedIn);
    assert_eq!(row.notice, Some(RowNotice::SubscriptionEnded));
    assert!(row.reason.as_deref().unwrap().contains("Antigravity"));
    std::fs::write(
        gemini.join("settings.json"),
        r#"{"security":{"auth":{"selectedType":"gemini-api-key"}}}"#,
    )
    .unwrap();
    let rows = agent_rows_in(&AgentPrograms::default(), &dirs, Some(home.path()));
    let row = rows.iter().find(|r| r.kind == AgentKind::Gemini).unwrap();
    assert_eq!(row.state, RowState::Ready);
    assert_eq!(row.notice, None);
}

#[test]
fn settings_list_every_chat_agent_with_its_state_and_fix() {
    let bin = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let dirs = [bin.path().to_path_buf()];
    fake_program(bin.path(), AgentKind::ClaudeCode.program());
    fake_program(bin.path(), AgentKind::Codex.program());

    let rows = agent_rows_in(&AgentPrograms::default(), &dirs, Some(home.path()));
    let kinds: Vec<AgentKind> = rows.iter().map(|r| r.kind).collect();
    assert_eq!(kinds, AgentKind::ALL);
    // Claude Code keeps its login in the keychain: ready, login unknown.
    assert_eq!(rows[0].state, RowState::Ready);
    assert_eq!(rows[0].login, Some(LoginHint::Unknown));
    assert_eq!(rows[0].fix, None);
    assert_eq!(rows[3].state, RowState::NotInstalled);
    assert!(rows[3].fix.unwrap().contains("npm install"));
    assert!(rows[3].reason.is_some());
    // Antigravity installs with Google's own installer.
    assert_eq!(rows[2].state, RowState::NotInstalled);
    assert!(
        rows[2]
            .fix
            .unwrap()
            .contains("https://antigravity.google/cli/install.")
    );
    assert_eq!(rows[1].state, RowState::NotLoggedIn);
    assert_eq!(rows[1].fix, Some("codex login"));

    let json = serde_json::to_value(&rows[1]).unwrap();
    assert_eq!(json["kind"], "codex");
    assert_eq!(json["state"], "not_logged_in");
    assert!(json.get("path").is_none());
}

#[test]
fn worker_rows_check_the_program_the_dispatcher_starts() {
    let bin = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let dirs = [bin.path().to_path_buf()];
    let rows = worker_rows_in(&AgentPrograms::default(), &dirs, Some(home.path()));
    assert_eq!(rows[1].kind, AgentKind::Codex);
    assert_eq!(rows[1].state, RowState::NotInstalled);
    assert_eq!(rows[1].fix, Some("npm install -g @openai/codex"));

    fake_program(bin.path(), AgentKind::Codex.program());
    let auth = home.path().join(credential_file(AgentKind::Codex).unwrap());
    std::fs::create_dir_all(auth.parent().unwrap()).unwrap();
    std::fs::write(&auth, "never read").unwrap();
    let rows = worker_rows_in(&AgentPrograms::default(), &dirs, Some(home.path()));
    assert_eq!(rows[1].state, RowState::Ready);
    assert_eq!(rows[1].login, Some(LoginHint::LoggedIn));
    assert_eq!(rows[0].state, RowState::NotInstalled);
}

/// A worker program the user set for one agent (#963) counts for that agent only: a path must
/// exist, a missing one is "not installed" with its own reason.
#[test]
fn worker_rows_use_the_program_set_for_an_agent() {
    let elsewhere = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let program = elsewhere.path().join("my-claude");
    std::fs::write(&program, "").unwrap();
    let mut programs = AgentPrograms::default();
    programs.set(AgentKind::ClaudeCode, &program.display().to_string());
    programs.set(AgentKind::Gemini, "/no/such/gemini");
    let rows = worker_rows_in(&programs, &[], Some(home.path()));
    assert_eq!(rows[0].kind, AgentKind::ClaudeCode);
    assert_eq!(rows[0].state, RowState::Ready);
    assert_eq!(rows[3].kind, AgentKind::Gemini);
    assert_eq!(rows[3].state, RowState::NotInstalled);
    assert!(
        rows[3]
            .reason
            .as_deref()
            .unwrap()
            .contains("program set for Gemini CLI")
    );
    // Codex has no path: still looked for by its own name, found nowhere.
    assert_eq!(rows[1].state, RowState::NotInstalled);
}

/// The Codex chat starts `codex` itself (its app server): an installed and signed-in Codex is
/// ready for the chat exactly when it is ready for the workers, with no extra program (#338).
#[test]
fn the_codex_chat_needs_only_codex_itself() {
    let bin = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let dirs = [bin.path().to_path_buf()];
    let version = |_: &std::path::Path| Some("codex-cli 0.169.0".to_owned());

    let none = readiness_in(AgentKind::Codex, &dirs, Some(home.path()), version);
    assert!(
        matches!(&none, AgentReadiness::NotInstalled { reason } if reason.contains("@openai/codex")),
        "{none:?}"
    );

    let program = fake_program(bin.path(), AgentKind::Codex.program());
    let auth = home.path().join(credential_file(AgentKind::Codex).unwrap());
    std::fs::create_dir_all(auth.parent().unwrap()).unwrap();
    std::fs::write(&auth, "never read").unwrap();
    let ready = readiness_in(AgentKind::Codex, &dirs, Some(home.path()), version);
    assert!(
        matches!(&ready, AgentReadiness::Ready { path, .. } if *path == program),
        "{ready:?}"
    );
    let chat = &agent_rows_in(&AgentPrograms::default(), &dirs, Some(home.path()))[1];
    let worker = &worker_rows_in(&AgentPrograms::default(), &dirs, Some(home.path()))[1];
    assert_eq!(chat, worker);
    assert_eq!(chat.state, RowState::Ready);
}

/// The settings and the chat start resolve with the same inputs, including the program the user
/// set for an agent (#963): a ready row means the chat starts that very program.
#[test]
fn the_chat_uses_the_program_set_for_an_agent() {
    let elsewhere = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let program = elsewhere.path().join("my-claude");
    std::fs::write(&program, "").unwrap();
    let mut programs = AgentPrograms::default();
    programs.set(AgentKind::ClaudeCode, &program.display().to_string());
    let rows = agent_rows_in(&programs, &[], Some(home.path()));
    assert_eq!(rows[0].state, RowState::Ready);
    let ready = chat_readiness_at(
        AgentKind::ClaudeCode,
        Some(programs.get(AgentKind::ClaudeCode)),
        &[],
        Some(home.path()),
        |_| None,
    );
    assert!(matches!(ready, AgentReadiness::Ready { path, .. } if path == program));
}

/// What the user is told to install names only the agents' makers.
#[test]
fn install_commands_name_only_the_agents() {
    let bin = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let dirs = [bin.path().to_path_buf()];
    let rows = agent_rows_in(&AgentPrograms::default(), &dirs, Some(home.path()));
    assert!(rows.iter().all(|r| r.state == RowState::NotInstalled));
    for fix in rows.iter().filter_map(|r| r.fix) {
        // Antigravity's installer comes from Google's own site.
        if fix.contains("https://antigravity.google/cli/install.") {
            continue;
        }
        let package = fix.split_whitespace().last().unwrap();
        let owner = package.trim_start_matches('@').split('/').next().unwrap();
        assert!(
            [
                "anthropic-ai",
                "google",
                "openai",
                "opencode",
                "earendil-works"
            ]
            .contains(&owner),
            "{fix}"
        );
    }
}

/// The prompt the fake agent got, once it got one.
async fn prompt_seen(seen: &Arc<Mutex<Seen>>) -> Value {
    for _ in 0..100 {
        if let Some(prompt) = seen.lock().unwrap().prompt.clone() {
            return prompt;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("no prompt within 2 s");
}

#[tokio::test]
async fn images_go_in_only_where_the_agent_takes_them() {
    let image = gitoodo_core::agent::PromptImage {
        media_type: "image/png".into(),
        base64: "AAAA".into(),
        path: PathBuf::from("/tmp/x.png"),
    };
    for kind in ACP_AGENTS {
        let mut config = AgentConfig::new(kind, PathBuf::from(kind.program()));
        config.model = Some("with-images".into());
        let h = harness_with(&config);
        let sent = h
            .session
            .send_with_images("wait", std::slice::from_ref(&image))
            .await;
        assert_eq!(sent, Ok(true));
        let prompt = prompt_seen(&h.seen).await;
        let blocks = prompt["prompt"].as_array().unwrap();
        assert!(
            blocks.iter().any(|b| b["type"] == "image"
                && b["mimeType"] == "image/png"
                && b["data"] == "AAAA")
        );
        assert_eq!(blocks.last().unwrap()["text"], "wait");

        // Without the capability the text goes alone, and the caller hears so.
        let h = harness(kind);
        let sent = h
            .session
            .send_with_images("wait", std::slice::from_ref(&image))
            .await;
        assert_eq!(sent, Ok(false));
        let prompt = prompt_seen(&h.seen).await;
        assert!(
            !prompt["prompt"]
                .as_array()
                .unwrap()
                .iter()
                .any(|b| b["type"] == "image")
        );
    }
}
