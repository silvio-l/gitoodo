//! What Gitoodo reads from the JSON an agent hands its hooks on stdin, beyond the event itself
//! ([`crate::dispatcher_rpc::HookEvent`]): the agent's own background work still in flight at a
//! turn's end, its last message, why a turn failed, how its session started and why it ended.
//! `gitoodo hook` reads it ([`parse`]) and sends the compact [`HookDetail`] to the dispatcher
//! with the event, so the worker's state follows what the agent says instead of what its screen
//! shows. Everything is optional: an agent version that sends less, or another agent, leaves the
//! field out and the dispatcher keeps its older ways (the screen) for it.
//!
//! Every text that leaves here is scrubbed of credentials and shortened: a command line may
//! carry a token, a message the agent's whole answer. The dispatcher never logs the message in
//! full either.

use crate::dispatcher_rpc::HookEvent;
use serde::{Deserialize, Serialize};

/// Set in the processes of the agent's own background jobs (sessions it moved to the background
/// and restarts from its jobs folder). Such a process inherits the worker's environment and
/// settings, so its hooks would report its turns as the worker's: `gitoodo hook` ignores every
/// hook there. A worker never starts with it (`pty_host` removes it), so the worker's own hooks
/// always count.
pub const JOB_DIR_ENV: &str = "CLAUDE_JOB_DIR";

/// Whether `gitoodo hook` runs inside one of the agent's background jobs ([`JOB_DIR_ENV`]).
#[must_use]
pub fn in_background_job(job_dir: Option<&std::ffi::OsStr>) -> bool {
    job_dir.is_some_and(|dir| !dir.is_empty())
}

/// At most this many characters of the agent's last message are kept, its end (a question
/// comes last).
pub const MAX_MESSAGE_CHARS: usize = 1200;
/// At most this many running background tasks are named.
pub const MAX_TASKS: usize = 8;
/// At most this many characters name one task.
pub const MAX_TASK_CHARS: usize = 120;

/// What one hook's input said, as far as the dispatcher uses it. Sent with
/// [`crate::dispatcher_rpc::Request::Hook`]; an older dispatcher ignores it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HookDetail {
    /// The agent's background work still running at a `Stop` or `SubagentStop`
    /// ([`task_running`]), each named by its command or its kind and description, scrubbed and
    /// shortened. `None`: the input had no task list (an older agent version, another agent);
    /// empty: nothing runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<Vec<String>>,
    /// Running tasks left out of [`Self::background`] beyond [`MAX_TASKS`].
    #[serde(default, skip_serializing_if = "is_zero")]
    pub more_tasks: u32,
    /// Scheduled wake-ups of the session (`session_crons`): the agent comes back by itself at
    /// their time. Counted only, they do not hold a run.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub crons: u32,
    /// The end of the agent's last message (`last_assistant_message`; at a `StopFailure` the
    /// error text it showed), scrubbed, at most [`MAX_MESSAGE_CHARS`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// Why a turn failed (`StopFailure`'s `error`), as the agent names it ([`StopError::of`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// How the session started (`SessionStart`'s `source`: `startup`, `resume`, …).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// Why the session ended (`SessionEnd`'s `reason`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// The sub-agent of a `SubagentStart` or `SubagentStop`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_id: Option<String>,
    /// A person interrupted the turn (`is_interrupt` on a turn end, where the agent sends one):
    /// no turn end without a result, no reminder.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub interrupted: bool,
    /// The agent says its turn end is not fully idle (Antigravity's `fullyIdle: false`): work it
    /// started still runs. It names no list, so it holds a run only while the screen shows that
    /// work too.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub busy: bool,
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if passes a reference"
)]
const fn is_zero(n: &u32) -> bool {
    *n == 0
}

impl HookDetail {
    /// Whether the input said anything the dispatcher uses.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// Task kinds the agents name in `background_tasks` (Claude Code's friendly labels). Any other
/// kind is unknown and counts as running ([`task_running`]).
const KNOWN_TASK_KINDS: [&str; 7] = [
    "shell",
    "subagent",
    "monitor",
    "workflow",
    "teammate",
    "cloud session",
    "mcp task",
];

/// Statuses that mean a task is over.
const TERMINAL_STATUSES: [&str; 16] = [
    "done",
    "completed",
    "complete",
    "finished",
    "succeeded",
    "success",
    "failed",
    "failure",
    "error",
    "errored",
    "killed",
    "timed_out",
    "timeout",
    "cancelled",
    "canceled",
    "stopped",
];

/// Whether a background task of `kind` in `status` still runs: a kind Gitoodo does not know
/// counts as running whatever its status, so does any status that is not one of a finished task
/// (`running`, `pending`, a new one). A missing status is not known to be over either.
#[must_use]
pub fn task_running(kind: Option<&str>, status: Option<&str>) -> bool {
    let known = kind.is_some_and(|k| {
        let k = k.trim().to_ascii_lowercase();
        KNOWN_TASK_KINDS.contains(&k.as_str())
    });
    let over = status.is_some_and(|s| {
        let s = s.trim().to_ascii_lowercase().replace([' ', '-'], "_");
        TERMINAL_STATUSES.contains(&s.as_str())
    });
    !known || !over
}

/// `text` scrubbed of credentials, on one line, at most `max` characters (the start).
fn one_line(text: &str, max: usize) -> Option<String> {
    let one = crate::stall_solve::clean(text)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if one.is_empty() {
        return None;
    }
    if one.chars().count() <= max {
        return Some(one);
    }
    let cut: String = one.chars().take(max.saturating_sub(1)).collect();
    Some(format!("{}…", cut.trim_end()))
}

/// The end of the agent's message `text`, scrubbed, its lines kept (numbered options are read
/// line by line), at most [`MAX_MESSAGE_CHARS`].
#[must_use]
pub fn message_tail(text: &str) -> Option<String> {
    let clean = crate::stall_solve::clean(text);
    let clean = clean.trim();
    if clean.is_empty() {
        return None;
    }
    let count = clean.chars().count();
    if count <= MAX_MESSAGE_CHARS {
        return Some(clean.to_owned());
    }
    let tail: String = clean
        .chars()
        .skip(count - (MAX_MESSAGE_CHARS - 1))
        .collect();
    Some(format!("…{}", tail.trim_start()))
}

/// The name of one running task: its command, else its kind with its description or name.
fn task_label(task: &serde_json::Value) -> Option<String> {
    let text = |key: &str| task.get(key).and_then(serde_json::Value::as_str);
    let kind = text("type").unwrap_or("task");
    let label = if let Some(command) = text("command").filter(|c| !c.trim().is_empty()) {
        command.to_owned()
    } else if let Some(what) = text("description")
        .or_else(|| text("name"))
        .or_else(|| text("agent_type"))
        .filter(|d| !d.trim().is_empty())
    {
        format!("{kind}: {what}")
    } else {
        kind.to_owned()
    };
    one_line(&label, MAX_TASK_CHARS)
}

/// The detail of the hook `event` from its stdin JSON `input`; `None` when the input is no JSON
/// object or says nothing the dispatcher uses.
#[must_use]
pub fn parse(event: HookEvent, input: &str) -> Option<HookDetail> {
    let json: serde_json::Value = serde_json::from_str(input.trim()).ok()?;
    let object = json.as_object()?;
    let text = |key: &str| object.get(key).and_then(serde_json::Value::as_str);
    let mut detail = HookDetail::default();
    match event {
        HookEvent::Stop | HookEvent::SubagentStop => {
            if let Some(tasks) = object
                .get("background_tasks")
                .and_then(serde_json::Value::as_array)
            {
                let running: Vec<&serde_json::Value> = tasks
                    .iter()
                    .filter(|t| {
                        let field = |k: &str| t.get(k).and_then(serde_json::Value::as_str);
                        t.is_object() && task_running(field("type"), field("status"))
                    })
                    .collect();
                let named: Vec<String> = running
                    .iter()
                    .take(MAX_TASKS)
                    .map(|t| task_label(t).unwrap_or_else(|| "task".to_owned()))
                    .collect();
                detail.more_tasks =
                    u32::try_from(running.len().saturating_sub(MAX_TASKS)).unwrap_or(u32::MAX);
                detail.background = Some(named);
            }
            detail.crons = object
                .get("session_crons")
                .and_then(serde_json::Value::as_array)
                .map_or(0, |c| u32::try_from(c.len()).unwrap_or(u32::MAX));
            detail.message = text("last_assistant_message").and_then(message_tail);
            // Codex's `Interrupt` hook reports as a turn end (`hook stop`); Antigravity names a
            // turn the user cancelled (`terminationReason`).
            detail.interrupted = object
                .get("is_interrupt")
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false)
                || text("hook_event_name") == Some("Interrupt")
                || text("terminationReason") == Some("USER_CANCELED");
            // Antigravity's turn end that is not fully idle: work it started still runs.
            detail.busy =
                object.get("fullyIdle").and_then(serde_json::Value::as_bool) == Some(false);
            // Antigravity's turn that ended on an error names it (`error`) instead of a message.
            if detail.message.is_none() && text("terminationReason") == Some("ERROR") {
                detail.message = text("error").and_then(message_tail);
            }
            if event == HookEvent::SubagentStop {
                detail.agent_id = text("agent_id").and_then(|id| one_line(id, MAX_TASK_CHARS));
            }
        }
        HookEvent::StopFailure => {
            detail.error = text("error").and_then(|e| one_line(e, 64));
            detail.message = text("last_assistant_message").and_then(message_tail);
        }
        HookEvent::SessionStart => {
            detail.source = text("source").and_then(|s| one_line(s, 64));
        }
        HookEvent::SessionEnd => {
            detail.reason = text("reason").and_then(|r| one_line(r, 64));
        }
        HookEvent::SubagentStart => {
            detail.agent_id = text("agent_id").and_then(|id| one_line(id, MAX_TASK_CHARS));
        }
        HookEvent::StatusLine
        | HookEvent::Activity
        | HookEvent::ToolStart
        | HookEvent::ToolEnd
        | HookEvent::NeedsYou => return None,
    }
    (!detail.is_empty()).then_some(detail)
}

/// What a failed turn (`StopFailure`) means for the worker, by the `error` its agent names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopError {
    /// The login's usage limit or its billing: the run waits for the reset like at a limit.
    Limit,
    /// The login does not work (signed out, refused, on hold, cloud credentials): the run stalls
    /// at the sign-in; a restart would fail the same way.
    Login,
    /// The service failed for a moment (an overload, an unknown error): "continue" after a pause,
    /// a few times.
    Transient,
    /// The answer hit its output cap: "continue" lets the agent go on.
    OutputCap,
    /// The request or the model was refused: the worker's model is not usable here.
    Model,
    /// A missing or unknown `error`: treated as before, like a usage limit.
    Other,
}

impl StopError {
    /// The class of a `StopFailure`'s `error`.
    #[must_use]
    pub fn of(error: Option<&str>) -> Self {
        match error.map(str::trim) {
            Some("rate_limit" | "billing_error") => Self::Limit,
            Some(
                "authentication_failed"
                | "oauth_org_not_allowed"
                | "account_on_hold"
                | "cloud_credential_error",
            ) => Self::Login,
            Some("server_error" | "unknown") => Self::Transient,
            Some("max_output_tokens") => Self::OutputCap,
            Some("invalid_request" | "model_not_found") => Self::Model,
            _ => Self::Other,
        }
    }

    /// Whether the login counts as at its limit (the behaviour of every `StopFailure` before
    /// the `error` was read).
    #[must_use]
    pub const fn limited(self) -> bool {
        matches!(self, Self::Limit | Self::Other)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stop_names_its_running_background_work_and_its_last_message() {
        let input = r#"{
            "session_id": "abc123",
            "transcript_path": "/home/u/.agent/projects/p/abc123.jsonl",
            "cwd": "/work",
            "permission_mode": "bypassPermissions",
            "hook_event_name": "Stop",
            "stop_hook_active": false,
            "last_assistant_message": "The build runs in the background; I will check it when it ends.",
            "background_tasks": [
                {"id": "b1", "type": "shell", "status": "running", "description": "build", "command": "cargo build --release"},
                {"id": "b2", "type": "subagent", "status": "pending", "description": "review the diff", "agent_type": "Explore"},
                {"id": "b3", "type": "shell", "status": "completed", "description": "done", "command": "ls"},
                {"id": "b4", "type": "local_quantum", "status": "completed", "description": "new kind"}
            ],
            "session_crons": [{"id": "c1", "schedule": "0 9 * * 1-5", "recurring": true, "prompt": "check"}]
        }"#;
        let detail = parse(HookEvent::Stop, input).expect("detail");
        assert_eq!(
            detail.background,
            Some(vec![
                "cargo build --release".to_owned(),
                "subagent: review the diff".to_owned(),
                "local_quantum: new kind".to_owned(),
            ])
        );
        assert_eq!(detail.crons, 1);
        assert_eq!(
            detail.message.as_deref(),
            Some("The build runs in the background; I will check it when it ends.")
        );
    }

    #[test]
    fn an_older_payload_without_the_new_fields_says_nothing_new() {
        // An agent version before the task list: no list at all, which is not "nothing runs".
        let input = r#"{"session_id":"s","transcript_path":"/t","cwd":"/w","hook_event_name":"Stop","stop_hook_active":false}"#;
        assert_eq!(parse(HookEvent::Stop, input), None);
        let input = r#"{"session_id":"s","hook_event_name":"Stop","stop_hook_active":false,"last_assistant_message":"Done.","background_tasks":[]}"#;
        let detail = parse(HookEvent::Stop, input).expect("detail");
        assert_eq!(detail.background, Some(Vec::new()));
        assert!(!detail.interrupted);
        // A turn end that says a person interrupted it (where the agent sends that).
        let input = r#"{"session_id":"s","hook_event_name":"Stop","stop_hook_active":false,"is_interrupt":true,"last_assistant_message":"Running the"}"#;
        assert!(parse(HookEvent::Stop, input).expect("detail").interrupted);
        let input = r#"{"session_id":"s","hook_event_name":"Stop","is_interrupt":"yes","last_assistant_message":"x"}"#;
        assert!(!parse(HookEvent::Stop, input).expect("detail").interrupted);
        // Antigravity's turn end: a cancelled turn is the person's, a failed one names its error.
        let input = r#"{"executionNum":0,"terminationReason":"USER_CANCELED","error":"","fullyIdle":true,"continuationActive":false,"conversationId":"ec33ebf9","hookEventName":"Stop","cwd":"/w"}"#;
        assert!(parse(HookEvent::Stop, input).expect("detail").interrupted);
        let input = r#"{"executionNum":0,"terminationReason":"ERROR","error":"RESOURCE_EXHAUSTED: quota","fullyIdle":true,"hookEventName":"Stop"}"#;
        let detail = parse(HookEvent::Stop, input).expect("detail");
        assert!(!detail.interrupted);
        assert_eq!(detail.message.as_deref(), Some("RESOURCE_EXHAUSTED: quota"));
        let input = r#"{"executionNum":0,"terminationReason":"NO_TOOL_CALL","error":"","fullyIdle":true,"hookEventName":"Stop"}"#;
        assert_eq!(parse(HookEvent::Stop, input), None);
        // Not fully idle: work it started still runs.
        let input = r#"{"executionNum":2,"terminationReason":"NO_TOOL_CALL","error":"","fullyIdle":false,"continuationActive":true,"conversationId":"ec33ebf9","hookEventName":"Stop","cwd":"/w"}"#;
        let detail = parse(HookEvent::Stop, input).expect("detail");
        assert!(detail.busy);
        assert!(!detail.interrupted);
        assert_eq!(detail.background, None);
        // Codex's interrupt hook, as its input schema names the fields.
        let input = r#"{"cwd":"/w","hook_event_name":"Interrupt","model":"gpt-5.5","permission_mode":"bypassPermissions","session_id":"019a","transcript_path":null,"turn_id":"t3"}"#;
        assert!(parse(HookEvent::Stop, input).expect("detail").interrupted);
        // A tool hook, garbage and an empty input carry nothing.
        assert_eq!(parse(HookEvent::ToolStart, r#"{"tool_name":"Bash"}"#), None);
        assert_eq!(parse(HookEvent::Stop, "not json"), None);
        assert_eq!(parse(HookEvent::Stop, ""), None);
        // An older dispatcher's request without the detail still reads.
        let old: HookDetail = serde_json::from_str("{}").unwrap();
        assert!(old.is_empty());
    }

    #[test]
    fn terminal_statuses_end_a_task_and_unknown_ones_do_not() {
        for status in [
            "done",
            "failed",
            "killed",
            "timed_out",
            "completed",
            "cancelled",
            "Canceled",
        ] {
            assert!(!task_running(Some("shell"), Some(status)), "{status}");
        }
        for status in ["running", "pending", "backgrounded", "waking"] {
            assert!(task_running(Some("shell"), Some(status)), "{status}");
        }
        assert!(task_running(Some("monitor"), None));
        // A kind Gitoodo does not know counts as running, whatever its status says.
        assert!(task_running(Some("hologram"), Some("completed")));
        assert!(task_running(None, Some("done")));
    }

    #[test]
    fn task_commands_are_scrubbed_and_shortened() {
        let long = "x".repeat(400);
        let input = format!(
            r#"{{"hook_event_name":"Stop","background_tasks":[
                {{"id":"1","type":"shell","status":"running","command":"curl -H 'Authorization: Bearer abcdefghijklmnopqrstuvwxyz0123456789' https://example.test"}},
                {{"id":"2","type":"shell","status":"running","command":"{long}"}}
            ]}}"#
        );
        let detail = parse(HookEvent::Stop, &input).expect("detail");
        let tasks = detail.background.expect("tasks");
        assert!(
            !tasks[0].contains("abcdefghijklmnopqrstuvwxyz0123456789"),
            "{}",
            tasks[0]
        );
        assert_eq!(tasks[1].chars().count(), MAX_TASK_CHARS);
        assert!(tasks[1].ends_with('…'));
    }

    #[test]
    fn many_tasks_are_counted_beyond_the_named_ones() {
        let tasks: Vec<String> = (0..12)
            .map(|i| {
                format!(r#"{{"id":"{i}","type":"shell","status":"running","command":"sleep {i}"}}"#)
            })
            .collect();
        let input = format!(
            r#"{{"hook_event_name":"Stop","background_tasks":[{}]}}"#,
            tasks.join(",")
        );
        let detail = parse(HookEvent::Stop, &input).expect("detail");
        assert_eq!(detail.background.map(|b| b.len()), Some(MAX_TASKS));
        assert_eq!(detail.more_tasks, 4);
    }

    #[test]
    fn the_message_keeps_its_end_and_lines() {
        let text = format!("{}\nWhich way?\n1. Keep\n2. Drop", "word ".repeat(400));
        let tail = message_tail(&text).expect("tail");
        assert!(tail.chars().count() <= MAX_MESSAGE_CHARS);
        assert!(tail.starts_with('…'));
        assert!(tail.ends_with("Which way?\n1. Keep\n2. Drop"));
    }

    #[test]
    fn stop_failure_session_and_subagent_inputs() {
        let failure = r#"{"session_id":"abc123","hook_event_name":"StopFailure","error":"rate_limit","error_details":"429 Too Many Requests","last_assistant_message":"API Error: Rate limit reached"}"#;
        let detail = parse(HookEvent::StopFailure, failure).expect("detail");
        assert_eq!(detail.error.as_deref(), Some("rate_limit"));
        assert_eq!(
            detail.message.as_deref(),
            Some("API Error: Rate limit reached")
        );
        let start = r#"{"session_id":"abc123","hook_event_name":"SessionStart","source":"resume","model":"some-model"}"#;
        assert_eq!(
            parse(HookEvent::SessionStart, start).and_then(|d| d.source),
            Some("resume".to_owned())
        );
        let end = r#"{"session_id":"abc123","hook_event_name":"SessionEnd","reason":"logout"}"#;
        assert_eq!(
            parse(HookEvent::SessionEnd, end).and_then(|d| d.reason),
            Some("logout".to_owned())
        );
        let sub = r#"{"session_id":"abc123","hook_event_name":"SubagentStart","agent_id":"agent-1","agent_type":"Explore"}"#;
        assert_eq!(
            parse(HookEvent::SubagentStart, sub).and_then(|d| d.agent_id),
            Some("agent-1".to_owned())
        );
        let sub_stop = r#"{"session_id":"abc123","hook_event_name":"SubagentStop","stop_hook_active":false,"agent_id":"agent-1","agent_type":"Explore","agent_transcript_path":"/t","last_assistant_message":"Found 3 issues.","background_tasks":[],"session_crons":[]}"#;
        let detail = parse(HookEvent::SubagentStop, sub_stop).expect("detail");
        assert_eq!(detail.agent_id.as_deref(), Some("agent-1"));
        assert_eq!(detail.background, Some(Vec::new()));
        // A turn end of the other agent: its last message, no task list.
        let other = r#"{"session_id":"s","turn_id":"t","cwd":"/w","hook_event_name":"Stop","model":"m","permission_mode":"default","stop_hook_active":false,"transcript_path":null,"last_assistant_message":"Should I go on?"}"#;
        let detail = parse(HookEvent::Stop, other).expect("detail");
        assert_eq!(detail.background, None);
        assert_eq!(detail.message.as_deref(), Some("Should I go on?"));
    }

    #[test]
    fn stop_errors_map_to_what_the_worker_needs() {
        let table = [
            ("rate_limit", StopError::Limit),
            ("billing_error", StopError::Limit),
            ("authentication_failed", StopError::Login),
            ("oauth_org_not_allowed", StopError::Login),
            ("account_on_hold", StopError::Login),
            ("cloud_credential_error", StopError::Login),
            ("server_error", StopError::Transient),
            ("unknown", StopError::Transient),
            ("max_output_tokens", StopError::OutputCap),
            ("invalid_request", StopError::Model),
            ("model_not_found", StopError::Model),
            ("something_new", StopError::Other),
        ];
        for (error, class) in table {
            assert_eq!(StopError::of(Some(error)), class, "{error}");
        }
        assert_eq!(StopError::of(None), StopError::Other);
        assert!(StopError::Other.limited());
        assert!(StopError::Limit.limited());
        assert!(!StopError::Transient.limited());
        assert!(!StopError::Login.limited());
    }
}
