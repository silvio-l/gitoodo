//! Typed events of Claude Code's `--output-format stream-json` and the input line it expects.
//! The parser is lenient: unknown event types become [`ChatEvent::Other`] and never fail, so a
//! newer Claude Code does not break the chat.

use serde::Serialize;
use serde_json::{Value, json};

/// Token counts of one finished turn (all optional: older versions omit them).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Usage {
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
    pub cache_creation_tokens: u64,
}

/// One event of the chat session, as the UI receives it (`type` is the tag).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ChatEvent {
    /// The session started (first line of the stream).
    Started {
        session_id: String,
        model: Option<String>,
        /// Tool names the session can use (`mcp__gitoodo__...`).
        tools: Vec<String>,
    },
    /// Assistant text of the current turn.
    Text { text: String },
    /// The assistant calls a tool.
    ToolUse {
        id: String,
        name: String,
        input: Value,
    },
    /// Result of a tool call.
    ToolResult {
        id: String,
        text: String,
        is_error: bool,
    },
    /// The turn is complete; the next message may be sent.
    TurnDone {
        session_id: Option<String>,
        is_error: bool,
        /// Final text, or the error description.
        result: String,
        usage: Usage,
        cost_usd: Option<f64>,
    },
    /// An event type this version does not know (kept for diagnostics, never shown).
    Other { kind: String },
    /// A line that is not JSON (stdout noise of the child).
    Malformed { line: String },
    /// The process ended; nothing follows.
    Ended { code: Option<i32> },
}

/// Parses one stdout line into zero or more events (an assistant message can carry several
/// content blocks). Empty lines give nothing.
#[must_use]
pub fn parse_line(line: &str) -> Vec<ChatEvent> {
    let line = line.trim();
    if line.is_empty() {
        return Vec::new();
    }
    let Ok(value) = serde_json::from_str::<Value>(line) else {
        return vec![ChatEvent::Malformed {
            line: line.chars().take(200).collect(),
        }];
    };
    let kind = value.get("type").and_then(Value::as_str).unwrap_or("");
    match kind {
        "system" if value.get("subtype").and_then(Value::as_str) == Some("init") => {
            vec![started(&value)]
        }
        "assistant" => content_blocks(&value, assistant_block),
        "user" => content_blocks(&value, user_block),
        "result" => vec![turn_done(&value)],
        other => vec![ChatEvent::Other {
            kind: other.to_owned(),
        }],
    }
}

fn str_of(value: &Value, key: &str) -> Option<String> {
    value.get(key).and_then(Value::as_str).map(str::to_owned)
}

fn started(value: &Value) -> ChatEvent {
    ChatEvent::Started {
        session_id: str_of(value, "session_id").unwrap_or_default(),
        model: str_of(value, "model"),
        tools: value
            .get("tools")
            .and_then(Value::as_array)
            .map(|tools| {
                tools
                    .iter()
                    .filter_map(|t| t.as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default(),
    }
}

fn content_blocks(value: &Value, block: fn(&Value) -> Option<ChatEvent>) -> Vec<ChatEvent> {
    let content = value.get("message").and_then(|m| m.get("content"));
    match content {
        Some(Value::Array(blocks)) => blocks.iter().filter_map(block).collect(),
        Some(Value::String(text)) => vec![ChatEvent::Text { text: text.clone() }],
        _ => Vec::new(),
    }
}

fn assistant_block(block: &Value) -> Option<ChatEvent> {
    match block.get("type").and_then(Value::as_str)? {
        "text" => Some(ChatEvent::Text {
            text: str_of(block, "text")?,
        }),
        "tool_use" => Some(ChatEvent::ToolUse {
            id: str_of(block, "id")?,
            name: str_of(block, "name")?,
            input: block.get("input").cloned().unwrap_or(Value::Null),
        }),
        _ => None,
    }
}

fn user_block(block: &Value) -> Option<ChatEvent> {
    if block.get("type").and_then(Value::as_str)? != "tool_result" {
        return None;
    }
    let text = match block.get("content") {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Array(parts)) => parts
            .iter()
            .filter_map(|p| p.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    };
    Some(ChatEvent::ToolResult {
        id: str_of(block, "tool_use_id")?,
        text,
        is_error: block
            .get("is_error")
            .and_then(Value::as_bool)
            .unwrap_or(false),
    })
}

fn turn_done(value: &Value) -> ChatEvent {
    let count = |key: &str| {
        value
            .get("usage")
            .and_then(|u| u.get(key))
            .and_then(Value::as_u64)
            .unwrap_or(0)
    };
    let subtype = str_of(value, "subtype").unwrap_or_default();
    let is_error = value
        .get("is_error")
        .and_then(Value::as_bool)
        .unwrap_or(subtype.starts_with("error"));
    ChatEvent::TurnDone {
        session_id: str_of(value, "session_id"),
        is_error,
        result: str_of(value, "result").unwrap_or(subtype),
        usage: Usage {
            input_tokens: count("input_tokens"),
            output_tokens: count("output_tokens"),
            cache_read_tokens: count("cache_read_input_tokens"),
            cache_creation_tokens: count("cache_creation_input_tokens"),
        },
        cost_usd: value.get("total_cost_usd").and_then(Value::as_f64),
    }
}

/// The stdin line for one user message (stream-json input), newline included.
#[must_use]
pub fn user_message_line(text: &str) -> String {
    user_content_line(text, &[])
}

/// The stdin line for one user message with images (#2062): each image a base64 content block
/// before the text, as the stream-json input takes them.
#[must_use]
pub fn user_content_line(text: &str, images: &[crate::agent::session::PromptImage]) -> String {
    let mut content: Vec<Value> = images
        .iter()
        .map(|image| {
            json!({
                "type": "image",
                "source": {"type": "base64", "media_type": image.media_type, "data": image.base64}
            })
        })
        .collect();
    content.push(json!({ "type": "text", "text": text }));
    let message = json!({
        "type": "user",
        "message": { "role": "user", "content": content }
    });
    format!("{message}\n")
}
