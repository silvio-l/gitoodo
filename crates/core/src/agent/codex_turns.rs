//! How a Codex worker's last turn ended, read off its session log (the rollout file
//! [`crate::agent::resume::codex_rollout`] finds, plain or compressed, `codex_log`). Codex sends
//! no hook when a turn fails (its usage limit, a refused sign-in, an overloaded service): the
//! log's last turn end says so, and a usage limit's message names its reset.
//!
//! Read defensively: only the last turn end counts (`event_msg` of type `task_complete` or
//! `turn_aborted`), and a shape this module does not know changes nothing.

use crate::agent::AgentKind;
use crate::agent::hook_payload::StopError;
use std::path::Path;

/// At most this many bytes at the end of the log are read.
const TAIL_BYTES: u64 = 256 * 1024;
/// At most this many characters of a failed turn's message are kept.
const MESSAGE_CHARS: usize = 400;

/// How a turn ended, as far as the dispatcher acts on it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TurnEnd {
    /// The turn finished without an error.
    Completed,
    /// The turn failed with `error` (Codex's own `codex_error_info` word, as is).
    Failed { error: String },
    /// A person interrupted the turn.
    Interrupted,
    /// The turn ended in a way this module does not know (an error without a known shape,
    /// another abort): nothing to act on, but older ends no longer count.
    Other,
}

/// The last turn end in a log, with the turn it belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LastTurn {
    /// The turn's id (`turn_id`), so one end is acted on once.
    pub turn: String,
    pub end: TurnEnd,
    /// When it ended, else when it started (unix seconds), if the log says: a resumed session's
    /// log holds turns from before the process that reads it.
    pub at: Option<i64>,
    /// A failed turn's message (`error.message`), shortened to [`MESSAGE_CHARS`].
    pub message: Option<String>,
}

impl LastTurn {
    /// The reset a usage limit's message names ("try again at Nov 21st, 2026 10:42 PM", "try
    /// again in 3 days"), resolved in `tz` relative to `now` (unix seconds).
    #[must_use]
    pub fn limit_reset(&self, now: i64, tz: &jiff::tz::TimeZone) -> Option<i64> {
        crate::agent::limit_notice::reset_named(AgentKind::Codex, self.message.as_deref()?, now, tz)
    }
}

impl TurnEnd {
    /// What a failed turn means for the worker, like a failed turn's hook elsewhere
    /// ([`StopError`]). `None` for a turn that did not fail, or an error the dispatcher does not
    /// act on (a full context: the agent compacts or ends by itself).
    #[must_use]
    pub fn stop_error(&self) -> Option<StopError> {
        let Self::Failed { error } = self else {
            return None;
        };
        match error.as_str() {
            "usage_limit_exceeded" | "rate_limit_exceeded" | "quota_exceeded" => {
                Some(StopError::Limit)
            }
            "unauthorized" => Some(StopError::Login),
            "server_overloaded"
            | "internal_server_error"
            | "http_connection_failed"
            | "response_stream_connection_failed"
            | "response_stream_disconnected"
            | "response_too_many_failed_attempts" => Some(StopError::Transient),
            "model_not_found" | "bad_request" => Some(StopError::Model),
            _ => None,
        }
    }
}

/// The error word of a `task_complete`'s `error`: `codex_error_info` as a word, or the one key of
/// an object (`{"http_connection_failed": {…}}`). `None` without one.
fn error_word(error: &serde_json::Value) -> Option<String> {
    let info = error.get("codex_error_info")?;
    match info {
        serde_json::Value::String(word) => Some(word.clone()),
        serde_json::Value::Object(map) if map.len() == 1 => map.keys().next().cloned(),
        _ => None,
    }
}

/// The turn end one log `line` records, if it records one.
fn turn_end_of(line: &str) -> Option<LastTurn> {
    if !line.contains("\"event_msg\"") {
        return None;
    }
    let json: serde_json::Value = serde_json::from_str(line).ok()?;
    if json.get("type")?.as_str()? != "event_msg" {
        return None;
    }
    let payload = json.get("payload")?;
    let turn = payload
        .get("turn_id")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let end = match payload.get("type")?.as_str()? {
        "task_complete" => match payload.get("error") {
            None | Some(serde_json::Value::Null) => TurnEnd::Completed,
            Some(error) => {
                error_word(error).map_or(TurnEnd::Other, |error| TurnEnd::Failed { error })
            }
        },
        "turn_aborted" => match payload.get("reason").and_then(serde_json::Value::as_str) {
            Some("interrupted") => TurnEnd::Interrupted,
            _ => TurnEnd::Other,
        },
        _ => return None,
    };
    let at = ["completed_at", "started_at"]
        .iter()
        .find_map(|k| payload.get(*k).and_then(serde_json::Value::as_i64));
    let message = payload
        .get("error")
        .and_then(|e| e.get("message"))
        .and_then(serde_json::Value::as_str)
        .map(|m| m.chars().take(MESSAGE_CHARS).collect());
    Some(LastTurn {
        turn,
        end,
        at,
        message,
    })
}

/// The last turn end in the log text `text`; `None` when it records none this module knows.
#[must_use]
pub fn last_turn_in(text: &str) -> Option<LastTurn> {
    text.lines().rev().find_map(turn_end_of)
}

/// The last turn end in the log at `path` (plain or compressed), read off its last
/// [`TAIL_BYTES`].
#[must_use]
pub fn last_turn(path: &Path) -> Option<LastTurn> {
    last_turn_in(&crate::agent::codex_log::tail(path, TAIL_BYTES)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Lines as Codex 0.172 writes them (ids and texts shortened).
    const LIMIT: &str = r#"{"timestamp":"2026-11-29T19:01:02.000Z","type":"event_msg","payload":{"type":"task_complete","root_turn_id":"01a1","turn_id":"01a2","last_agent_message":null,"completed_at":1795000000,"duration_ms":1200,"started_at":1794999990,"error":{"message":"You’ve hit your usage limit. Visit https://chatgpt.com/settings/usage to purchase more credits or try again in 3 days.","codex_error_info":"usage_limit_exceeded"}}}"#;
    const DONE: &str = r#"{"timestamp":"2026-11-29T19:00:00.000Z","type":"event_msg","payload":{"type":"task_complete","root_turn_id":"01a0","turn_id":"01a0","last_agent_message":"Done.","completed_at":1794999000,"duration_ms":5000,"started_at":1794998990,"time_to_first_token_ms":900}}"#;
    const ABORTED: &str = r#"{"timestamp":"2026-11-29T19:03:00.000Z","type":"event_msg","payload":{"type":"turn_aborted","root_turn_id":"01a3","turn_id":"01a3","reason":"interrupted","started_at":1794999849}}"#;
    const TOKENS: &str = r#"{"timestamp":"2026-11-29T19:01:01.000Z","type":"event_msg","payload":{"type":"token_count","info":null}}"#;

    #[test]
    fn the_last_turn_end_counts() {
        let log = [DONE, TOKENS, LIMIT, TOKENS].join("\n");
        let last = last_turn_in(&log).unwrap();
        assert_eq!(last.turn, "01a2");
        assert_eq!(last.at, Some(1_795_000_000));
        assert_eq!(
            last.end,
            TurnEnd::Failed {
                error: "usage_limit_exceeded".into()
            }
        );
        assert_eq!(last.end.stop_error(), Some(StopError::Limit));
        let log = [LIMIT, DONE].join("\n");
        assert_eq!(last_turn_in(&log).unwrap().end, TurnEnd::Completed);
        assert_eq!(TurnEnd::Completed.stop_error(), None);
        let log = [DONE, ABORTED].join("\n");
        let aborted = last_turn_in(&log).unwrap();
        assert_eq!(aborted.end, TurnEnd::Interrupted);
        assert_eq!(aborted.at, Some(1_794_999_849));
    }

    #[test]
    fn errors_map_like_failed_turn_hooks() {
        let failed = |word: &str| TurnEnd::Failed { error: word.into() }.stop_error();
        assert_eq!(failed("unauthorized"), Some(StopError::Login));
        assert_eq!(failed("server_overloaded"), Some(StopError::Transient));
        assert_eq!(failed("model_not_found"), Some(StopError::Model));
        assert_eq!(failed("context_window_exceeded"), None);
        assert_eq!(failed("something_new"), None);
        // The object form names its kind by its one key.
        let line = LIMIT.replace(
            r#""codex_error_info":"usage_limit_exceeded""#,
            r#""codex_error_info":{"http_connection_failed":{"http_status_code":502}}"#,
        );
        assert_eq!(
            last_turn_in(&line).unwrap().end.stop_error(),
            Some(StopError::Transient)
        );
    }

    #[test]
    fn unknown_shapes_change_nothing() {
        assert_eq!(last_turn_in(""), None);
        assert_eq!(last_turn_in(TOKENS), None);
        assert_eq!(last_turn_in("not json\n{\"type\":\"event_msg\"}"), None);
        // An error without a known word is no failure this module names, and an older end
        // before it no longer counts.
        let odd = LIMIT.replace(r#","codex_error_info":"usage_limit_exceeded""#, "");
        let log = [LIMIT.replace("01a2", "01a1"), odd].join("\n");
        let last = last_turn_in(&log).unwrap();
        assert_eq!((last.turn.as_str(), &last.end), ("01a2", &TurnEnd::Other));
        assert_eq!(last.end.stop_error(), None);
        let other_abort = ABORTED.replace("interrupted", "replaced");
        assert_eq!(last_turn_in(&other_abort).unwrap().end, TurnEnd::Other);
    }

    #[test]
    fn the_tail_of_a_file_is_read() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("rollout-x.jsonl");
        let filler = format!("{TOKENS}\n");
        let mut text = filler.repeat(3000);
        text.push_str(LIMIT);
        text.push('\n');
        std::fs::write(&path, &text).unwrap();
        assert_eq!(last_turn(&path).unwrap().turn, "01a2");
        assert_eq!(last_turn(&dir.path().join("missing.jsonl")), None);
        // The compressed log Codex keeps reads the same.
        let packed = dir.path().join("rollout-x.jsonl.zst");
        let bytes = ruzstd::encoding::compress_to_vec(
            text.as_bytes(),
            ruzstd::encoding::CompressionLevel::Fastest,
        );
        std::fs::write(&packed, bytes).unwrap();
        assert_eq!(last_turn(&packed).unwrap().turn, "01a2");
    }

    /// A usage limit's message names its reset, as a point in time or a duration.
    #[test]
    fn a_usage_limit_names_its_reset() {
        let tz = jiff::tz::TimeZone::UTC;
        let now = 1_794_772_174;
        // As Codex 0.172 wrote it (ids shortened).
        let at = r#"{"timestamp":"2026-11-15T19:49:34.189Z","ordinal":14,"type":"event_msg","payload":{"type":"task_complete","root_turn_id":"01a1","turn_id":"01a1","last_agent_message":null,"error":{"message":"You’ve hit your usage limit. Visit https://chatgpt.com/settings/usage to purchase more credits or try again at Nov 21st, 2026 10:42 PM.","codex_error_info":"usage_limit_exceeded"},"started_at":1794772172,"completed_at":1794772174,"duration_ms":1902}}"#;
        let last = last_turn_in(at).unwrap();
        assert_eq!(last.end.stop_error(), Some(StopError::Limit));
        let reset = jiff::civil::datetime(2026, 11, 21, 22, 42, 0, 0)
            .to_zoned(tz.clone())
            .unwrap()
            .timestamp()
            .as_second();
        assert_eq!(last.limit_reset(now, &tz), Some(reset));
        let last = last_turn_in(LIMIT).unwrap();
        assert_eq!(
            last.limit_reset(now, &tz),
            Some(now + 3 * 24 * 3600),
            "try again in 3 days"
        );
        // A finished turn names none.
        assert_eq!(last_turn_in(DONE).unwrap().limit_reset(now, &tz), None);
    }
}
