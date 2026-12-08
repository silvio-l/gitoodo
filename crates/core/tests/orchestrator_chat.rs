//! Contract tests of the chat backend: the stream-json parser against recorded lines, the child's
//! command line and environment, and a full session against a fake `claude`.

// Helpers outside `#[test]` functions; tests may unwrap and panic.
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test helpers outside #[test] functions"
)]

use gitoodo_core::orchestrator_chat::{
    CHAT_TOOLS, ChatConfig, ChatEvent, ChatScope, ChatSession, build_command, claude_args,
    mcp_config, parse_line, user_content_line, user_message_line,
};
use std::path::PathBuf;
use std::sync::Arc;
#[cfg(unix)]
use std::sync::Mutex;
#[cfg(unix)]
use std::time::Duration;

/// Recorded lines of a Claude Code 2.x stream (shortened), one case per event shape.
const INIT: &str = r#"{"type":"system","subtype":"init","session_id":"s-1","model":"claude-sonnet-5-5","tools":["mcp__gitoodo__ledger_list_items","mcp__gitoodo__dispatcher_status"],"mcp_servers":[{"name":"gitoodo","status":"connected"}]}"#;
const TEXT: &str = r#"{"type":"assistant","message":{"role":"assistant","content":[{"type":"text","text":"Two issues are ready."}]},"session_id":"s-1"}"#;
const TOOL_USE: &str = r#"{"type":"assistant","message":{"content":[{"type":"text","text":"Looking."},{"type":"tool_use","id":"toolu_1","name":"mcp__gitoodo__ledger_list_items","input":{"readiness":"ready"}}]}}"#;
const TOOL_RESULT: &str = r#"{"type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"toolu_1","content":[{"type":"text","text":"[]"}],"is_error":false}]}}"#;
const TOOL_ERROR: &str = r#"{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"toolu_2","content":"boom","is_error":true}]}}"#;
const RESULT: &str = r#"{"type":"result","subtype":"success","is_error":false,"result":"Done.","session_id":"s-1","total_cost_usd":0.012,"usage":{"input_tokens":10,"output_tokens":5,"cache_read_input_tokens":100,"cache_creation_input_tokens":7}}"#;
const RESULT_ERROR: &str = r#"{"type":"result","subtype":"error_max_turns","session_id":"s-1"}"#;

#[test]
fn parser_maps_recorded_lines() {
    let started = parse_line(INIT);
    assert_eq!(
        started,
        vec![ChatEvent::Started {
            session_id: "s-1".into(),
            model: Some("claude-sonnet-5-5".into()),
            tools: vec![
                "mcp__gitoodo__ledger_list_items".into(),
                "mcp__gitoodo__dispatcher_status".into()
            ],
        }]
    );
    assert_eq!(
        parse_line(TEXT),
        vec![ChatEvent::Text {
            text: "Two issues are ready.".into()
        }]
    );
    let blocks = parse_line(TOOL_USE);
    assert_eq!(blocks.len(), 2);
    assert!(matches!(&blocks[1], ChatEvent::ToolUse { id, name, input }
        if id == "toolu_1" && name == "mcp__gitoodo__ledger_list_items" && input["readiness"] == "ready"));
    assert_eq!(
        parse_line(TOOL_RESULT),
        vec![ChatEvent::ToolResult {
            id: "toolu_1".into(),
            text: "[]".into(),
            is_error: false
        }]
    );
    assert_eq!(
        parse_line(TOOL_ERROR),
        vec![ChatEvent::ToolResult {
            id: "toolu_2".into(),
            text: "boom".into(),
            is_error: true
        }]
    );
    let ChatEvent::TurnDone {
        session_id,
        is_error,
        result,
        usage,
        cost_usd,
    } = parse_line(RESULT).remove(0)
    else {
        unreachable!("a result line gives TurnDone")
    };
    assert_eq!(session_id.as_deref(), Some("s-1"));
    assert!(!is_error);
    assert_eq!(result, "Done.");
    assert_eq!(
        (
            usage.input_tokens,
            usage.output_tokens,
            usage.cache_read_tokens,
            usage.cache_creation_tokens
        ),
        (10, 5, 100, 7)
    );
    assert_eq!(cost_usd, Some(0.012));
    assert!(matches!(&parse_line(RESULT_ERROR)[0],
        ChatEvent::TurnDone { is_error: true, result, .. } if result == "error_max_turns"));
}

#[test]
fn parser_is_lenient() {
    assert!(parse_line("").is_empty());
    assert!(parse_line("   ").is_empty());
    assert!(
        matches!(&parse_line("not json")[0], ChatEvent::Malformed { line } if line == "not json")
    );
    assert_eq!(
        parse_line(r#"{"type":"stream_event"}"#),
        vec![ChatEvent::Other {
            kind: "stream_event".into()
        }]
    );
    assert!(
        parse_line(r#"{"type":"assistant","message":{"content":[{"type":"thinking"}]}}"#)
            .is_empty()
    );
    // Events serialize with the `type` tag the UI switches on.
    let json = serde_json::to_value(&parse_line(TEXT)[0]).unwrap();
    assert_eq!(json["type"], "text");
}

#[test]
fn images_go_before_the_text_as_base64_blocks() {
    let image = gitoodo_core::agent::PromptImage {
        media_type: "image/webp".into(),
        base64: "UklGRg==".into(),
        path: PathBuf::from("/tmp/a.webp"),
    };
    let line = user_content_line("What does it show?", &[image]);
    let value: serde_json::Value = serde_json::from_str(line.trim()).unwrap();
    let content = &value["message"]["content"];
    assert_eq!(content[0]["type"], "image");
    assert_eq!(content[0]["source"]["type"], "base64");
    assert_eq!(content[0]["source"]["media_type"], "image/webp");
    assert_eq!(content[0]["source"]["data"], "UklGRg==");
    assert_eq!(content[1]["text"], "What does it show?");
}

#[test]
fn input_line_is_one_stream_json_message() {
    let line = user_message_line("hello \"world\"\nsecond");
    assert!(line.ends_with('\n'));
    assert_eq!(
        line.matches('\n').count(),
        1,
        "newlines inside the text are escaped"
    );
    let value: serde_json::Value = serde_json::from_str(line.trim()).unwrap();
    assert_eq!(value["type"], "user");
    assert_eq!(value["message"]["role"], "user");
    assert_eq!(
        value["message"]["content"][0]["text"],
        "hello \"world\"\nsecond"
    );
}

fn config(program: Option<&str>) -> ChatConfig {
    ChatConfig {
        program: program.map(str::to_owned),
        cli: PathBuf::from("/opt/gitoodo"),
        resume: None,
        cwd: None,
        scope: ChatScope::All,
        model: None,
        path: None,
        language: None,
        knowledge: String::new(),
    }
}

#[test]
fn command_line_uses_subscription_stream_json_and_only_the_mcp_tools() {
    let args = claude_args(&config(None));
    let has = |a: &str| args.iter().any(|x| x == a);
    for flag in ["-p", "--verbose", "--strict-mcp-config"] {
        assert!(has(flag), "{flag}");
    }
    let value_of = |flag: &str| {
        let i = args.iter().position(|a| a == flag).unwrap();
        args[i + 1].clone()
    };
    assert_eq!(value_of("--input-format"), "stream-json");
    assert_eq!(value_of("--output-format"), "stream-json");
    assert_eq!(value_of("--tools"), "", "built-in tools are off");
    // Pre-approved by name, never the whole server: reads, explicit worker instructions and proposals.
    let allowed = value_of("--allowedTools");
    assert_ne!(allowed, "mcp__gitoodo", "not the whole server");
    let names: Vec<&str> = allowed.split(',').collect();
    assert_eq!(names.len(), CHAT_TOOLS.len());
    for name in &names {
        let tool = name.strip_prefix("mcp__gitoodo__").unwrap();
        assert!(CHAT_TOOLS.contains(&tool), "{tool}");
        assert!(
            ![
                "ledger_answer_question",
                "ledger_set_repo_state",
                "dispatcher_stop_worker"
            ]
            .contains(&tool),
            "{tool} writes without an OK"
        );
    }
    assert!(names.contains(&"mcp__gitoodo__forge_propose_change"));
    assert!(names.contains(&"mcp__gitoodo__dispatcher_instruct_worker"));
    let mcp: serde_json::Value = serde_json::from_str(&value_of("--mcp-config")).unwrap();
    assert_eq!(mcp["mcpServers"]["gitoodo"]["command"], "/opt/gitoodo");
    assert_eq!(mcp["mcpServers"]["gitoodo"]["args"][0], "mcp");
    assert_eq!(
        mcp["mcpServers"]["gitoodo"]["args"]
            .as_array()
            .unwrap()
            .len(),
        1,
        "the whole ledger without a scope"
    );
    assert_eq!(
        mcp_config(&PathBuf::from("/opt/gitoodo"), &ChatScope::All),
        value_of("--mcp-config")
    );
    assert!(!has("--resume"));
    assert!(!has("--model"), "no model flag means the CLI default");
    assert_eq!(value_of("--effort"), "medium");
    let mut modelled = config(None);
    modelled.model = Some("sonnet".into());
    assert!(
        claude_args(&modelled)
            .windows(2)
            .any(|w| w == ["--model", "sonnet"])
    );
    let mut haiku = config(None);
    haiku.model = Some("haiku".into());
    assert!(!claude_args(&haiku).iter().any(|a| a == "--effort"));
    // A narrowed scope (#339) reaches the MCP server and the system prompt.
    let mut scoped = config(None);
    scoped.scope = ChatScope::Item {
        account: "acc".into(),
        repo: "o/r".into(),
        number: 7,
    };
    let scoped_args = claude_args(&scoped);
    let scoped_value = |flag: &str| {
        let i = scoped_args.iter().position(|a| a == flag).unwrap();
        scoped_args[i + 1].clone()
    };
    let mcp: serde_json::Value = serde_json::from_str(&scoped_value("--mcp-config")).unwrap();
    assert_eq!(
        mcp["mcpServers"]["gitoodo"]["args"],
        serde_json::json!(["mcp", "--scope", "acc/o/r#7"])
    );
    assert!(scoped_value("--append-system-prompt").contains("#7 of o/r"));
    // The reply language is the app language (#2313); without one the prompt names none.
    assert!(!scoped_value("--append-system-prompt").contains("Reply to the user in"));
    let mut hindi = config(None);
    hindi.language = Some("Hindi".into());
    let hindi_args = claude_args(&hindi);
    let prompt = &hindi_args[hindi_args
        .iter()
        .position(|a| a == "--append-system-prompt")
        .unwrap()
        + 1];
    assert!(prompt.ends_with("Reply to the user in Hindi."), "{prompt}");
    let mut resumed = config(None);
    resumed.resume = Some("s-9".into());
    assert!(
        claude_args(&resumed)
            .windows(2)
            .any(|w| w == ["--resume", "s-9"])
    );
}

#[test]
fn child_environment_drops_api_keys() {
    let command = build_command(&config(Some("claude")));
    let envs: Vec<_> = command.as_std().get_envs().collect();
    for name in ["ANTHROPIC_API_KEY", "ANTHROPIC_AUTH_TOKEN"] {
        assert!(
            envs.iter().any(|(k, v)| *k == name && v.is_none()),
            "{name} must be removed"
        );
    }
}

#[cfg(unix)]
#[tokio::test]
async fn session_streams_events_from_a_fake_claude() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = tempfile::tempdir().unwrap();
    let fake = dir.path().join("claude");
    let script = format!(
        "#!/bin/sh\nprintf '%s\\n' '{INIT}'\nwhile read -r line; do\n  printf '%s\\n' '{TEXT}' '{RESULT}'\ndone\n"
    );
    std::fs::write(&fake, script).unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();

    let events = Arc::new(Mutex::new(Vec::new()));
    let sink = events.clone();
    let session = ChatSession::start(
        &config(fake.to_str()),
        Arc::new(move |e| sink.lock().unwrap().push(e)),
    )
    .unwrap();
    session.send("status?").await.unwrap();
    wait_for(&events, |e| matches!(e, ChatEvent::TurnDone { .. })).await;
    session.stop().await;
    wait_for(&events, |e| matches!(e, ChatEvent::Ended { .. })).await;

    let kinds: Vec<_> = events
        .lock()
        .unwrap()
        .iter()
        .map(|e| match e {
            ChatEvent::Started { .. } => "started",
            ChatEvent::Text { .. } => "text",
            ChatEvent::TurnDone { .. } => "done",
            ChatEvent::Ended { .. } => "ended",
            _ => "other",
        })
        .collect();
    assert_eq!(kinds, ["started", "text", "done", "ended"]);
}

#[tokio::test]
async fn missing_program_is_an_error() {
    let result = ChatSession::start(
        &config(Some("/nonexistent/claude-for-gitoodo")),
        Arc::new(|_| {}),
    );
    assert!(result.is_err());
}

#[cfg(unix)]
async fn wait_for(events: &Arc<Mutex<Vec<ChatEvent>>>, want: impl Fn(&ChatEvent) -> bool) {
    for _ in 0..100 {
        if events.lock().unwrap().iter().any(&want) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("event did not arrive");
}
