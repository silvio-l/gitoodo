//! Maps ACP `session/update` notifications and prompt results onto [`ChatEvent`]s.

use crate::orchestrator_chat::{ChatEvent, Usage};
use serde_json::Value;

fn str_of(value: &Value, key: &str) -> Option<String> {
    value.get(key).and_then(Value::as_str).map(str::to_owned)
}

/// Text of an ACP content block (`{"type":"text","text":...}`), or of a tool-call content list.
fn block_text(content: &Value) -> String {
    match content {
        Value::Array(items) => items
            .iter()
            .map(block_text)
            .filter(|t| !t.is_empty())
            .collect::<Vec<_>>()
            .join("\n"),
        Value::Object(_) => {
            if let Some(text) = content.get("text").and_then(Value::as_str) {
                return text.to_owned();
            }
            // Tool-call content wraps the block: `{"type":"content","content":{...}}`.
            content.get("content").map(block_text).unwrap_or_default()
        }
        _ => String::new(),
    }
}

/// The events of one `session/update` payload (`params.update`).
#[must_use]
pub fn update_events(update: &Value) -> Vec<ChatEvent> {
    let kind = update
        .get("sessionUpdate")
        .and_then(Value::as_str)
        .unwrap_or("");
    match kind {
        "agent_message_chunk" => {
            let text = update.get("content").map(block_text).unwrap_or_default();
            if text.is_empty() {
                Vec::new()
            } else {
                vec![ChatEvent::Text { text }]
            }
        }
        "tool_call" => vec![ChatEvent::ToolUse {
            id: str_of(update, "toolCallId").unwrap_or_default(),
            // Antigravity names the tool apart from its title (`name`: `run_command`,
            // `mcp_<server>_<tool>`; `title`: `echo hi`, `Run mcp_…`).
            name: str_of(update, "name")
                .filter(|name| is_ident(name))
                .or_else(|| str_of(update, "title").map(|title| normalize_tool_name(&title)))
                .or_else(|| str_of(update, "kind"))
                .unwrap_or_else(|| "tool".to_owned()),
            input: update.get("rawInput").cloned().unwrap_or(Value::Null),
        }],
        "tool_call_update" => {
            let status = update.get("status").and_then(Value::as_str);
            match status {
                Some(done @ ("completed" | "failed")) => vec![ChatEvent::ToolResult {
                    id: str_of(update, "toolCallId").unwrap_or_default(),
                    text: update.get("content").map(block_text).unwrap_or_default(),
                    is_error: done == "failed",
                }],
                _ => Vec::new(),
            }
        }
        other => vec![ChatEvent::Other {
            kind: other.to_owned(),
        }],
    }
}

fn is_ident(part: &str) -> bool {
    !part.is_empty()
        && part
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// The tool name of an ACP tool-call title in Claude Code's form `mcp__<server>__<tool>`, so the
/// chat and the proposal book recognize MCP tools whatever the agent (#425). Known shapes:
/// `<tool> (<server> MCP Server)` (Gemini CLI), `Tool: <server>/<tool>` and `<server>/<tool>`
/// (Codex). Any other title (a built-in tool, a description) is kept as it is.
#[must_use]
pub fn normalize_tool_name(title: &str) -> String {
    let title = title.trim();
    if title.starts_with("mcp__") {
        return title.to_owned();
    }
    let joined = |server: &str, tool: &str| format!("mcp__{server}__{tool}");
    if let Some(head) = title.strip_suffix(" MCP Server)")
        && let Some((tool, server)) = head.split_once(" (")
        && is_ident(tool)
        && is_ident(server)
    {
        return joined(server, tool);
    }
    let path = title.strip_prefix("Tool: ").unwrap_or(title);
    if let Some((server, tool)) = path.split_once('/')
        && is_ident(server)
        && is_ident(tool)
    {
        return joined(server, tool);
    }
    title.to_owned()
}

/// What an agent's error says the worker needs, where it says it ([`turn_failure`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TurnFailure {
    /// The agent needs its sign-in (ACP's `auth_required`, a provider's refused key).
    SignIn,
    /// The account's usage limit or quota.
    Limit,
}

impl TurnFailure {
    /// The [`ChatEvent::Other`] kind the session sends right before the failed turn's end.
    #[must_use]
    pub const fn kind(self) -> &'static str {
        match self {
            Self::SignIn => "acp_sign_in",
            Self::Limit => "acp_limit",
        }
    }

    /// The [`ChatEvent::Other`] kind with the wait the agent asked for (`retryAfterMs`), as
    /// `acp_limit:30000`; [`Self::kind`] without one.
    #[must_use]
    pub fn kind_with(self, retry_ms: Option<u64>) -> String {
        match retry_ms {
            Some(ms) => format!("{}:{ms}", self.kind()),
            None => self.kind().to_owned(),
        }
    }

    /// The failure of a [`ChatEvent::Other`] kind, if it names one.
    #[must_use]
    pub fn of_kind(kind: &str) -> Option<Self> {
        let name = kind.split_once(':').map_or(kind, |(name, _)| name);
        [Self::SignIn, Self::Limit]
            .into_iter()
            .find(|f| f.kind() == name)
    }

    /// The wait in milliseconds a [`ChatEvent::Other`] kind carries ([`Self::kind_with`]).
    #[must_use]
    pub fn retry_ms_of_kind(kind: &str) -> Option<u64> {
        kind.split_once(':')
            .and_then(|(_, ms)| ms.trim().parse().ok())
    }
}

/// How long the agent's error asks to wait before the next try (`data.retryAfterMs`, as a
/// provider's rate-limit error carries it), in milliseconds.
#[must_use]
pub fn retry_after_ms(response: &Value) -> Option<u64> {
    let data = response.get("error")?.get("data")?;
    ["retryAfterMs", "retry_after_ms"]
        .iter()
        .find_map(|k| data.get(*k).and_then(Value::as_u64))
}

/// ACP's error code for "authentication required".
const AUTH_REQUIRED: i64 = -32000;

/// What the error of an agent's response says the worker needs: the sign-in (ACP's
/// `auth_required`, a status 401 or a provider error of type `provider.auth`) or a wait for the
/// usage limit (status 429, `provider.rate-limit`, `provider.quota`). Any other error or shape:
/// `None`, as before.
#[must_use]
pub fn turn_failure(response: &Value) -> Option<TurnFailure> {
    let error = response.get("error")?;
    if error.get("code").and_then(Value::as_i64) == Some(AUTH_REQUIRED) {
        return Some(TurnFailure::SignIn);
    }
    let data = error.get("data")?;
    let status = data.get("status").and_then(Value::as_u64);
    let name = ["type", "errorName", "name"]
        .iter()
        .find_map(|k| data.get(*k).and_then(Value::as_str))
        .unwrap_or("")
        .to_ascii_lowercase();
    if status == Some(401) || name == "provider.auth" || name.contains("autherror") {
        Some(TurnFailure::SignIn)
    } else if status == Some(429)
        || matches!(name.as_str(), "provider.rate-limit" | "provider.quota")
        || name.contains("ratelimit")
        || name.contains("quota")
    {
        Some(TurnFailure::Limit)
    } else {
        None
    }
}

/// The text of an agent's error: its `message`, with what its `data` adds (a text, or the
/// `message`/`errorName`/`type` and `status` of an object) where the message does not say it.
fn error_text(error: &Value) -> String {
    let message = error
        .get("message")
        .and_then(Value::as_str)
        .unwrap_or("the agent reported an error");
    let data = error.get("data");
    let mut extra: Vec<String> = Vec::new();
    match data {
        Some(Value::String(text)) => extra.push(text.clone()),
        Some(Value::Object(fields)) => {
            for key in ["message", "errorName", "type"] {
                if let Some(text) = fields.get(key).and_then(Value::as_str) {
                    extra.push(text.to_owned());
                }
            }
            if let Some(status) = fields.get("status").and_then(Value::as_u64) {
                extra.push(format!("status {status}"));
            }
        }
        _ => {}
    }
    extra.retain(|e| !e.trim().is_empty() && !message.contains(e.trim()));
    extra.dedup();
    let text = if extra.is_empty() {
        message.to_owned()
    } else {
        format!("{message} ({})", extra.join(", "))
    };
    text.chars().take(300).collect()
}

/// The end-of-turn event for a `session/prompt` result (`stopReason`) or error.
#[must_use]
pub fn turn_done(response: &Value, streamed: &str) -> ChatEvent {
    let done = |is_error: bool, result: String| ChatEvent::TurnDone {
        session_id: None,
        is_error,
        result,
        usage: Usage::default(),
        cost_usd: None,
    };
    if let Some(error) = response.get("error") {
        return done(true, error_text(error));
    }
    let reason = response
        .get("result")
        .and_then(|r| r.get("stopReason"))
        .and_then(Value::as_str)
        .unwrap_or("end_turn");
    match reason {
        "end_turn" => done(false, streamed.to_owned()),
        "cancelled" => done(false, "cancelled".to_owned()),
        "max_tokens" => done(
            true,
            "the agent stopped: its answer hit the token limit".to_owned(),
        ),
        "max_turn_requests" => done(
            true,
            "the agent stopped: the turn hit its limit of model requests".to_owned(),
        ),
        "refusal" => done(
            true,
            "the agent stopped: the model refused to go on".to_owned(),
        ),
        other => done(true, format!("the agent stopped: {other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn text_chunk_and_tool_updates_map_to_chat_events() {
        let text = update_events(
            &json!({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"hi"}}),
        );
        assert_eq!(text, vec![ChatEvent::Text { text: "hi".into() }]);
        let named = update_events(&json!({"sessionUpdate":"tool_call","toolCallId":"t2",
            "name":"run_command","title":"echo hi","kind":"execute"}));
        assert!(
            matches!(&named[..], [ChatEvent::ToolUse { name, .. }] if name == "run_command"),
            "{named:?}"
        );
        let call = update_events(
            &json!({"sessionUpdate":"tool_call","toolCallId":"t1","title":"Read","rawInput":{"p":1}}),
        );
        assert_eq!(
            call,
            vec![ChatEvent::ToolUse {
                id: "t1".into(),
                name: "Read".into(),
                input: json!({"p":1})
            }]
        );
        let failed = update_events(
            &json!({"sessionUpdate":"tool_call_update","toolCallId":"t1",
            "status":"failed","content":[{"type":"content","content":{"type":"text","text":"no"}}]}),
        );
        assert_eq!(
            failed,
            vec![ChatEvent::ToolResult {
                id: "t1".into(),
                text: "no".into(),
                is_error: true
            }]
        );
        assert!(
            update_events(&json!({"sessionUpdate":"tool_call_update","status":"in_progress"}))
                .is_empty()
        );
    }

    /// Errors as the agents send them: ACP's `auth_required`, a provider error with its type and
    /// status in `data`, a plain error.
    #[test]
    fn a_failed_turn_says_what_the_worker_needs() {
        let auth = json!({"jsonrpc":"2.0","id":3,"error":{"code":-32000,"message":"Authentication required"}});
        assert_eq!(turn_failure(&auth), Some(TurnFailure::SignIn));
        let key = json!({"jsonrpc":"2.0","id":4,"error":{"code":-32603,"message":"Internal error",
            "data":{"type":"provider.auth","message":"Invalid API key","status":401}}});
        assert_eq!(turn_failure(&key), Some(TurnFailure::SignIn));
        let ChatEvent::TurnDone {
            is_error, result, ..
        } = turn_done(&key, "")
        else {
            panic!("a turn end");
        };
        assert!(is_error);
        assert_eq!(
            result,
            "Internal error (Invalid API key, provider.auth, status 401)"
        );
        let limit = json!({"jsonrpc":"2.0","id":4,"error":{"code":-32603,"message":"Rate limit reached",
            "data":{"type":"provider.rate-limit","retryAfterMs":30000}}});
        assert_eq!(turn_failure(&limit), Some(TurnFailure::Limit));
        let quota = json!({"jsonrpc":"2.0","id":4,"error":{"code":-32603,"message":"x",
            "data":{"errorName":"QuotaExceededError","status":429}}});
        assert_eq!(turn_failure(&quota), Some(TurnFailure::Limit));
        let text = json!({"jsonrpc":"2.0","id":4,"error":{"code":-32603,"message":"Internal error",
            "data":"socket hang up"}});
        assert_eq!(turn_failure(&text), None);
        let ChatEvent::TurnDone { result, .. } = turn_done(&text, "") else {
            panic!("a turn end");
        };
        assert_eq!(result, "Internal error (socket hang up)");
        let fine = json!({"jsonrpc":"2.0","id":4,"result":{"stopReason":"end_turn"}});
        assert_eq!(turn_failure(&fine), None);
        for failure in [TurnFailure::SignIn, TurnFailure::Limit] {
            assert_eq!(TurnFailure::of_kind(failure.kind()), Some(failure));
        }
        // The wait the rate limit asks for travels with its kind.
        assert_eq!(retry_after_ms(&limit), Some(30_000));
        assert_eq!(retry_after_ms(&quota), None);
        let kind = TurnFailure::Limit.kind_with(retry_after_ms(&limit));
        assert_eq!(kind, "acp_limit:30000");
        assert_eq!(TurnFailure::of_kind(&kind), Some(TurnFailure::Limit));
        assert_eq!(TurnFailure::retry_ms_of_kind(&kind), Some(30_000));
        assert_eq!(TurnFailure::retry_ms_of_kind("acp_limit"), None);
        assert_eq!(TurnFailure::of_kind("permission_denied"), None);
        let capped = json!({"jsonrpc":"2.0","id":4,"result":{"stopReason":"max_tokens"}});
        assert!(matches!(
            turn_done(&capped, "half"),
            ChatEvent::TurnDone { is_error: true, result, .. } if result.contains("token limit")
        ));
    }

    #[test]
    fn mcp_tool_titles_of_every_agent_read_like_claude_code() {
        for (title, name) in [
            ("mcp__gitoodo__context_items", "mcp__gitoodo__context_items"),
            (
                "forge_propose_change (gitoodo MCP Server)",
                "mcp__gitoodo__forge_propose_change",
            ),
            (
                "Tool: gitoodo/context_overview",
                "mcp__gitoodo__context_overview",
            ),
            ("gitoodo/context_item", "mcp__gitoodo__context_item"),
            ("Read", "Read"),
            ("Run ls", "Run ls"),
            ("Read src/a.rs", "Read src/a.rs"),
            ("Tool: /x", "Tool: /x"),
        ] {
            assert_eq!(normalize_tool_name(title), name, "{title}");
        }
    }
}
