//! What a worker's agent does right now (#1427): working, needs a person, or done with its turn.
//! The worker tiles show it instead of reading it from the issue's labels, which lag behind the
//! session and say nothing about a running one.
//!
//! Signals, strongest first:
//!
//! 1. **Hooks** (`gitoodo hook <event>`) decide. A prompt, a tool's start or end and a Codex sign
//!    of life mean working; a permission prompt or a question to the user (`AskUserQuestion`)
//!    means the agent needs a person; the end of the turn means done. Between a tool's start and
//!    its end the agent works, however long the tool is silent (a build, a test run).
//! 2. **The terminal** stands in only once hooks were quiet for [`HOOK_TRUST_SECS`] and no tool is
//!    open: a status sequence the agent writes (`OSC 7501`) or the window title it sets (a
//!    spinner is working, `✳` is waiting at the prompt, a raised hand or "permission" needs a
//!    person). A long tool call is hook-silent too, so the terminal never overrules an open tool.
//! 3. **Silence is no signal.** Without any signal the state stays as it was; the app shows how
//!    long nothing came ([`SILENT_SECS`]) instead of turning it into "waiting" or "idle".

use crate::dispatcher_rpc::HookEvent;
use serde::{Deserialize, Serialize};

/// How long hooks must be quiet before the terminal's own signals count.
pub const HOOK_TRUST_SECS: i64 = 120;

/// After this long without any signal from a working agent, the app says so (`SILENT_MS` in
/// `src/views/dashboard/workerGrid.ts` is the same).
pub const SILENT_SECS: i64 = 30 * 60;

/// How long a turn's end must stand before the tile says so (#1440): an agent that goes on at
/// once (a `continue`, the next queued prompt) never flickers to "turn ended" and back.
pub const DONE_SETTLE_MS: i64 = 1_500;

/// The tool through which Claude Code asks the user a question.
pub const ASK_TOOL: &str = "AskUserQuestion";

/// Antigravity's tool that asks the user (`ask_question`); its hook names the tool in
/// `toolCall.name`.
pub const ANTIGRAVITY_ASK_TOOL: &str = "ask_question";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LiveState {
    /// The agent works on its turn.
    Working,
    /// The agent waits for a person: a permission or a question in its session.
    NeedsYou,
    /// A dialog of the agent's own is open in its session (its status sequence says `blocked`
    /// without a kind): it waits there, for a person or a question Gitoodo posts after a while.
    Dialog,
    /// The turn ended; the agent waits at its prompt.
    Done,
}

/// Where the state came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LiveSource {
    #[default]
    Hook,
    /// The terminal's status sequence or title, while hooks were quiet.
    Terminal,
}

fn is_hook(source: &LiveSource) -> bool {
    *source == LiveSource::Hook
}

/// The live state of one worker's session (`WorkerInfo::live`). Times are unix seconds on the
/// clock of the machine the worker runs on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Live {
    pub state: LiveState,
    #[serde(default, skip_serializing_if = "is_hook")]
    pub source: LiveSource,
    /// The last signal of any kind.
    pub signal_at: i64,
    /// The last hook; absent while only the terminal spoke.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hook_at: Option<i64>,
    /// Since when a tool runs (started, not ended yet).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_since: Option<i64>,
    /// A turn's end not shown yet (#1440): unix ms from which it counts, see [`Live::settled`].
    /// Only on the worker's machine; what it lists is settled already.
    #[serde(skip)]
    pub done_due_ms: Option<i64>,
}

impl Live {
    fn hooked(state: LiveState, now: i64, tool_since: Option<i64>) -> Self {
        Self {
            state,
            source: LiveSource::Hook,
            signal_at: now,
            hook_at: Some(now),
            tool_since,
            done_due_ms: None,
        }
    }

    /// The state to list at `now_ms`: a turn's end shows once it stood [`DONE_SETTLE_MS`].
    #[must_use]
    pub fn settled(self, now_ms: i64) -> Self {
        match self.done_due_ms {
            Some(due) if now_ms >= due => Self {
                state: LiveState::Done,
                done_due_ms: None,
                ..self
            },
            _ => self,
        }
    }

    /// Whether the terminal's signals count now: hooks quiet long enough and no tool open.
    #[must_use]
    pub fn terminal_counts(prev: Option<&Self>, now: i64) -> bool {
        prev.is_none_or(|live| {
            live.tool_since.is_none()
                && live
                    .hook_at
                    .is_none_or(|at| now.saturating_sub(at) >= HOOK_TRUST_SECS)
        })
    }
}

/// The state after hook `event` at `now_ms` (unix ms). A status line redraw is only a sign of
/// life: it keeps the state (and starts none). The end of a working turn stays working for
/// [`DONE_SETTLE_MS`] ([`Live::settled`]); any hook of a new turn in that time cancels it.
#[must_use]
pub fn on_hook(prev: Option<&Live>, event: HookEvent, now_ms: i64) -> Option<Live> {
    let now = now_ms.div_euclid(1000);
    match event {
        // Signs of life that say nothing about the turn: the session started or ended, a
        // sub-agent (maybe one in the background, after the turn's end) started or finished.
        HookEvent::StatusLine
        | HookEvent::SessionStart
        | HookEvent::SessionEnd
        | HookEvent::SubagentStart
        | HookEvent::SubagentStop => prev.map(|live| Live {
            signal_at: now,
            hook_at: Some(now),
            ..*live
        }),
        HookEvent::ToolStart => {
            // A tool that was already open keeps its start (two hooks of one call).
            let since = prev
                .filter(|l| l.state == LiveState::Working)
                .and_then(|l| l.tool_since)
                .unwrap_or(now);
            Some(Live::hooked(LiveState::Working, now, Some(since)))
        }
        HookEvent::Activity | HookEvent::ToolEnd => {
            Some(Live::hooked(LiveState::Working, now, None))
        }
        HookEvent::NeedsYou => Some(Live::hooked(LiveState::NeedsYou, now, None)),
        HookEvent::Stop | HookEvent::StopFailure => {
            let mut done = Live::hooked(LiveState::Done, now, None);
            if prev.is_some_and(|l| l.state == LiveState::Working) {
                done.state = LiveState::Working;
                done.done_due_ms = Some(now_ms.saturating_add(DONE_SETTLE_MS));
            }
            Some(done)
        }
    }
}

/// The hook event of a tool's start (`gitoodo hook tool-start`): a question to the user is the
/// agent needing a person, any other tool is work. `input` is the hook's JSON.
#[must_use]
pub fn tool_start(input: Option<&str>) -> HookEvent {
    let tool = input
        .and_then(|text| serde_json::from_str::<serde_json::Value>(text).ok())
        .and_then(|json| {
            json.get("tool_name")
                .or_else(|| json.pointer("/toolCall/name"))?
                .as_str()
                .map(str::to_owned)
        });
    if matches!(tool.as_deref(), Some(ASK_TOOL | ANTIGRAVITY_ASK_TOOL)) {
        HookEvent::NeedsYou
    } else {
        HookEvent::ToolStart
    }
}

/// What the terminal says: the agent's status sequence (`OSC 7501`) first, else its title.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TerminalSignals {
    pub title: Option<String>,
    pub status: Option<AgentStatus>,
    /// The agent asked whether the terminal takes status sequences (`OSC 7501;?`) and was told
    /// so: it reports its state that way, so its title no longer counts.
    pub probed: bool,
}

/// What an agent's status sequence (`OSC 7501`) says about its main session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentStatus {
    /// `working`.
    Working,
    /// `idle` or `done`: at its prompt.
    Done,
    /// `blocked` on a permission or a question: a person is needed.
    NeedsYou,
    /// `blocked` without a kind: a dialog in the session is open.
    Dialog,
    /// `blocked` with `kind=auth`: the last turn failed at the sign-in. `msg` is the agent's own
    /// text, if it sent one. `waits` (`waits=1`): the worker stays open and goes on by itself
    /// once someone signed in (Gitoodo's ACP worker), instead of waiting for nobody.
    Auth { msg: Option<String>, waits: bool },
    /// `error`: the last turn failed. `msg` as above.
    Error { msg: Option<String> },
    /// `error` with `kind=limit`: the last turn hit the account's usage limit. `until` is the
    /// reset (unix seconds, `reset=`) when the agent named one; `msg` as above.
    Limit {
        msg: Option<String>,
        until: Option<i64>,
    },
}

impl AgentStatus {
    /// The state a tile shows for it: a failed turn is at the prompt, a dialog is its own state;
    /// a sign-in is none.
    #[must_use]
    pub fn live(&self) -> Option<LiveState> {
        match self {
            Self::Working => Some(LiveState::Working),
            Self::Done | Self::Error { .. } | Self::Limit { .. } => Some(LiveState::Done),
            Self::NeedsYou => Some(LiveState::NeedsYou),
            Self::Dialog => Some(LiveState::Dialog),
            Self::Auth { .. } => None,
        }
    }
}

/// The states and kinds of `OSC 7501` this terminal reads ([`status_of`]), as the answer to the
/// agent's `OSC 7501;?` names them.
pub const STATUS_STATES: &str = "idle,working,done,blocked,error";
pub const STATUS_KINDS: &str = "permission,question,auth,limit";

/// The longest text of a status sequence kept.
const STATUS_MSG_MAX: usize = 300;

/// The state a window title shows, if it shows one: a braille spinner, a turning circle
/// (`◐ ◑ ◒ ◓`, Claude Code 2.1 and later, #2279) or a working mark is work; `✳` (waiting at the
/// prompt) or `◇` is done; a raised hand or words like "permission", "action required" or
/// "waiting for" need a person.
#[must_use]
pub fn title_state(title: &str) -> Option<LiveState> {
    let text = title.trim();
    let lower = text.to_lowercase();
    if text.contains('✋')
        || ["action required", "permission", "waiting for"]
            .iter()
            .any(|w| lower.contains(w))
    {
        return Some(LiveState::NeedsYou);
    }
    let first = text.chars().next()?;
    match first {
        '\u{2800}'..='\u{28FF}' | '\u{25D0}'..='\u{25D3}' | '✦' => Some(LiveState::Working),
        '✳' | '◇' => Some(LiveState::Done),
        _ => None,
    }
}

/// The fields of an `OSC 7501` status sequence (`params` after the `7501`): `key=value` pairs
/// split at `:` and `;` (`state=blocked:app=…:kind=permission`), and bare words (`blocked`).
/// Keys and bare words are lower case; values keep their case (a `msg` is base64).
fn status_fields(params: &[&[u8]]) -> (Vec<(String, String)>, Vec<String>) {
    let mut pairs = Vec::new();
    let mut words = Vec::new();
    for param in params {
        for token in String::from_utf8_lossy(param).split([':', ';']) {
            match token.split_once('=') {
                Some((key, value)) => pairs.push((key.trim().to_lowercase(), value.to_owned())),
                None => words.extend(
                    token
                        .to_lowercase()
                        .split([',', ' '])
                        .filter(|w| !w.is_empty())
                        .map(str::to_owned),
                ),
            }
        }
    }
    (pairs, words)
}

/// The text a status sequence carries (`msg`, base64), shortened; `None` without one.
fn status_msg(value: &str) -> Option<String> {
    use base64::Engine as _;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(value.trim())
        .or_else(|_| base64::engine::general_purpose::STANDARD_NO_PAD.decode(value.trim()))
        .ok()?;
    let text = String::from_utf8_lossy(&bytes);
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    (!text.is_empty()).then(|| text.chars().take(STATUS_MSG_MAX).collect())
}

/// What an `OSC 7501` status sequence (`params` after the `7501`) says about the agent's main
/// session: `working`; `idle` or `done`; `blocked` with a permission or a question (needs a
/// person), with `auth` (its sign-in) or without a kind (a dialog); `error` (its last turn
/// failed), with `kind=limit` at the usage limit (a `reset=` in unix seconds names its end). A sequence about one of its tasks (it names an `id`), `state=clear` and anything
/// unknown say nothing.
#[must_use]
pub fn status_of(params: &[&[u8]]) -> Option<AgentStatus> {
    let (pairs, words) = status_fields(params);
    let value = |key: &str| {
        pairs
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    };
    if value("id").is_some() {
        return None;
    }
    let state = value("state").map(str::to_lowercase);
    let has = |w: &str| state.as_deref() == Some(w) || words.iter().any(|x| x == w);
    let kind = value("kind").map(str::to_lowercase).or_else(|| {
        ["permission", "question", "auth", "limit"]
            .into_iter()
            .find(|k| words.iter().any(|w| w == k))
            .map(str::to_owned)
    });
    let msg = || value("msg").and_then(status_msg);
    if has("blocked") {
        return match kind.as_deref() {
            Some("permission" | "question") => Some(AgentStatus::NeedsYou),
            Some("auth") => Some(AgentStatus::Auth {
                msg: msg(),
                waits: value("waits").is_some_and(|w| w.trim() == "1"),
            }),
            None => Some(AgentStatus::Dialog),
            Some(_) => None,
        };
    }
    if has("working") {
        Some(AgentStatus::Working)
    } else if has("error") && kind.as_deref() == Some("limit") {
        Some(AgentStatus::Limit {
            msg: msg(),
            until: value("reset").and_then(|r| r.trim().parse().ok()),
        })
    } else if has("error") {
        Some(AgentStatus::Error { msg: msg() })
    } else if has("idle") || has("done") {
        Some(AgentStatus::Done)
    } else {
        None
    }
}

/// Whether the status sequence `params` takes the main session's status back
/// (`state=clear` without an `id`): the agent leaves, its last status no longer holds.
#[must_use]
pub fn status_cleared(params: &[&[u8]]) -> bool {
    let (pairs, _) = status_fields(params);
    pairs.iter().all(|(k, _)| k != "id")
        && pairs
            .iter()
            .any(|(k, v)| k == "state" && v.eq_ignore_ascii_case("clear"))
}

/// The status sequence (`OSC 7501`, ST-terminated) a worker's own wrapper writes for its agent:
/// `state` (`working`, `done`, `error`, `blocked`, `clear`), a `kind` of a block and a text
/// (`msg`, base64), read back by [`status_of`].
#[must_use]
pub fn status_sequence(state: &str, kind: Option<&str>, msg: Option<&str>) -> String {
    use base64::Engine as _;
    let mut out = format!("\x1b]7501;state={state}:app=gitoodo");
    if let Some(kind) = kind {
        out.push_str(":kind=");
        out.push_str(kind);
    }
    if let Some(msg) = msg.map(str::trim).filter(|m| !m.is_empty()) {
        let short: String = msg.chars().take(STATUS_MSG_MAX).collect();
        out.push_str(":msg=");
        out.push_str(&base64::engine::general_purpose::STANDARD.encode(short));
    }
    out.push_str("\x1b\\");
    out
}

/// The status sequence a worker's own wrapper writes while it waits for its agent's sign-in and
/// goes on by itself once someone signed in: `state=blocked`, `kind=auth`, `waits=1` and the
/// agent's text, read back by [`status_of`] as [`AgentStatus::Auth`] that `waits`.
#[must_use]
pub fn sign_in_wait_sequence(msg: Option<&str>) -> String {
    let base = status_sequence("blocked", Some("auth"), msg);
    let body = base.strip_suffix("\x1b\\").unwrap_or(&base);
    format!("{body}:waits=1\x1b\\")
}

/// The status sequence a worker's own wrapper writes when its agent's turn hit the usage limit:
/// `state=error` with `kind=limit`, the reset (`until`, unix seconds) and the agent's text, read
/// back by [`status_of`] as [`AgentStatus::Limit`].
#[must_use]
pub fn limit_sequence(msg: Option<&str>, until: Option<i64>) -> String {
    let base = status_sequence("error", Some("limit"), msg);
    match until {
        Some(until) => {
            let body = base.strip_suffix("\x1b\\").unwrap_or(&base);
            format!("{body}:reset={until}\x1b\\")
        }
        None => base,
    }
}

/// The state a tile shows for an `OSC 7501` status sequence ([`status_of`]).
#[must_use]
pub fn status_state(params: &[&[u8]]) -> Option<LiveState> {
    status_of(params).as_ref().and_then(AgentStatus::live)
}

/// The state the terminal shows on its own: its status sequence first, else its window title.
/// An agent told that the terminal takes status sequences ([`TerminalSignals::probed`]) is read
/// from them alone.
#[must_use]
pub fn terminal_state(signals: &TerminalSignals) -> Option<LiveState> {
    let status = signals.status.as_ref().and_then(AgentStatus::live);
    if signals.probed {
        return status;
    }
    status.or_else(|| signals.title.as_deref().and_then(title_state))
}

/// The state after looking at the terminal at `now`: it counts only while
/// [`Live::terminal_counts`]. A working terminal is a sign of life; a state the terminal keeps
/// showing keeps its time, so a session that waits at its prompt for hours still shows since when.
#[must_use]
pub fn on_terminal(prev: Option<&Live>, signals: &TerminalSignals, now: i64) -> Option<Live> {
    if !Live::terminal_counts(prev, now) {
        return prev.copied();
    }
    let Some(state) = terminal_state(signals) else {
        return prev.copied();
    };
    let same = prev.is_some_and(|l| l.state == state);
    let signal_at = match prev {
        Some(live) if same && state != LiveState::Working => live.signal_at,
        _ => now,
    };
    Some(Live {
        state,
        source: if same {
            prev.map_or(LiveSource::Terminal, |l| l.source)
        } else {
            LiveSource::Terminal
        },
        signal_at,
        hook_at: prev.and_then(|l| l.hook_at),
        tool_since: None,
        done_due_ms: None,
    })
}

/// How recently a terminal must have printed for an own session whose state its terminal does
/// not show to count as working ([`own_session_state`]): an agent at work redraws its spinner
/// several times a second, one idle at its prompt prints nothing.
pub const OUTPUT_WORKING_MS: u64 = 5_000;

/// What an own session's agent does, from its host's answer (#2279): the state its terminal
/// shows (`live`, [`terminal_state`]); when it shows none (a title Gitoodo does not know, or a
/// host started by an older Gitoodo that did not read titles yet), working while the terminal
/// printed within [`OUTPUT_WORKING_MS`] (`silent_ms`), else nothing. Hooks do not exist there:
/// own sessions run without worker hooks.
#[must_use]
pub fn own_session_state(live: Option<LiveState>, silent_ms: Option<u64>) -> Option<LiveState> {
    live.or_else(|| {
        silent_ms
            .filter(|ms| *ms < OUTPUT_WORKING_MS)
            .map(|_| LiveState::Working)
    })
}

/// The state a worker list shows at `now_ms`: a pending turn's end settled ([`Live::settled`]),
/// then the terminal's `signals` of a live process ([`on_terminal`]).
#[must_use]
pub fn listed(prev: Option<Live>, signals: Option<&TerminalSignals>, now_ms: i64) -> Option<Live> {
    let settled = prev.map(|live| live.settled(now_ms));
    match signals {
        Some(signals) => on_terminal(settled.as_ref(), signals, now_ms.div_euclid(1000)),
        None => settled,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(secs: i64) -> i64 {
        secs * 1000
    }

    #[test]
    fn hooks_decide_and_a_tool_keeps_it_working() {
        let start = on_hook(None, HookEvent::ToolStart, ms(100)).unwrap();
        assert_eq!(start.state, LiveState::Working);
        assert_eq!(start.tool_since, Some(100));
        // An 8-minute silent build: still working, the terminal does not count.
        let quiet = TerminalSignals {
            title: Some("✳ Claude Code".into()),
            ..TerminalSignals::default()
        };
        let later = on_terminal(Some(&start), &quiet, 580).unwrap();
        assert_eq!(later, start);
        let end = on_hook(Some(&later), HookEvent::ToolEnd, ms(590)).unwrap();
        assert_eq!((end.state, end.tool_since), (LiveState::Working, None));
        let done = on_hook(Some(&end), HookEvent::Stop, ms(600))
            .unwrap()
            .settled(ms(600) + DONE_SETTLE_MS);
        assert_eq!(done.state, LiveState::Done);
        let back = on_hook(Some(&done), HookEvent::Activity, ms(610)).unwrap();
        assert_eq!(back.state, LiveState::Working);
    }

    #[test]
    fn the_terminal_alone_says_working_idle_or_nothing() {
        let signals = |title: &str, status: Option<AgentStatus>| TerminalSignals {
            title: Some(title.into()),
            status,
            probed: false,
        };
        assert_eq!(
            terminal_state(&signals("\u{2802} Fix the tests", None)),
            Some(LiveState::Working)
        );
        assert_eq!(
            terminal_state(&signals("✳ Claude Code", None)),
            Some(LiveState::Done)
        );
        // The status sequence wins over the title.
        assert_eq!(
            terminal_state(&signals("✳ Claude Code", Some(AgentStatus::Working))),
            Some(LiveState::Working)
        );
        // An agent that knows the terminal reads status sequences is read from them alone.
        let probed = |status| TerminalSignals {
            probed: true,
            ..signals("\u{2802} Fix the tests", status)
        };
        assert_eq!(terminal_state(&probed(None)), None);
        assert_eq!(
            terminal_state(&probed(Some(AgentStatus::Done))),
            Some(LiveState::Done)
        );
        assert_eq!(terminal_state(&signals("zsh", None)), None);
        assert_eq!(terminal_state(&TerminalSignals::default()), None);
    }

    #[test]
    fn claude_codes_turning_circle_is_work() {
        // Claude Code 2.1 titles, as read off its terminal (#2279): the circle turns while it
        // works, `✳` stands at the prompt.
        for title in ["◐ Claude Code", "◑ Lighthouse story", "◒ x", "◓ x"] {
            assert_eq!(title_state(title), Some(LiveState::Working), "{title}");
        }
        assert_eq!(title_state("✳ Lighthouse story"), Some(LiveState::Done));
        assert_eq!(title_state("○ x"), None);
    }

    #[test]
    fn an_own_session_without_a_known_title_works_while_it_prints() {
        // The terminal's state wins, however recent the output.
        assert_eq!(
            own_session_state(Some(LiveState::Done), Some(0)),
            Some(LiveState::Done)
        );
        assert_eq!(
            own_session_state(Some(LiveState::Working), Some(600_000)),
            Some(LiveState::Working)
        );
        // Without one, a spinner's redraws are work and silence is nothing.
        assert_eq!(own_session_state(None, Some(200)), Some(LiveState::Working));
        assert_eq!(own_session_state(None, Some(OUTPUT_WORKING_MS)), None);
        assert_eq!(own_session_state(None, None), None);
    }

    #[test]
    fn a_status_line_is_only_a_sign_of_life() {
        assert_eq!(on_hook(None, HookEvent::StatusLine, ms(5)), None);
        let done = on_hook(None, HookEvent::Stop, ms(5)).unwrap();
        let alive = on_hook(Some(&done), HookEvent::StatusLine, ms(9)).unwrap();
        assert_eq!((alive.state, alive.signal_at), (LiveState::Done, 9));
    }

    #[test]
    fn a_question_and_a_permission_are_one_state() {
        let ask = r#"{"tool_name":"AskUserQuestion","tool_input":{}}"#;
        assert_eq!(tool_start(Some(ask)), HookEvent::NeedsYou);
        assert_eq!(
            tool_start(Some(r#"{"tool_name":"Bash"}"#)),
            HookEvent::ToolStart
        );
        assert_eq!(tool_start(None), HookEvent::ToolStart);
        let needs = on_hook(None, HookEvent::NeedsYou, ms(1)).unwrap();
        assert_eq!(needs.state, LiveState::NeedsYou);
        assert_eq!(
            title_state("✋ Claude needs your permission"),
            Some(LiveState::NeedsYou)
        );
    }

    #[test]
    fn the_terminal_stands_in_only_when_hooks_are_quiet() {
        let working = on_hook(None, HookEvent::Activity, ms(1_000)).unwrap();
        let idle = TerminalSignals {
            title: Some("✳ Fix the tests".into()),
            ..TerminalSignals::default()
        };
        // Hooks spoke a minute ago: they win.
        assert_eq!(on_terminal(Some(&working), &idle, 1_060), Some(working));
        // Two minutes of quiet: the title counts.
        let now = on_terminal(Some(&working), &idle, 1_000 + HOOK_TRUST_SECS).unwrap();
        assert_eq!(
            (now.state, now.source),
            (LiveState::Done, LiveSource::Terminal)
        );
        // Without hooks at all (an agent without them) the terminal counts at once.
        let spinner = TerminalSignals {
            title: Some("\u{2810} Working".into()),
            ..TerminalSignals::default()
        };
        let fresh = on_terminal(None, &spinner, 5).unwrap();
        assert_eq!(fresh.state, LiveState::Working);
        // A title that shows nothing known keeps what was.
        let shell = TerminalSignals {
            title: Some("zsh".into()),
            ..TerminalSignals::default()
        };
        assert_eq!(on_terminal(Some(&fresh), &shell, 9), Some(fresh));
        // A waiting prompt keeps its time.
        let waits = on_terminal(None, &idle, 10).unwrap();
        assert_eq!(
            on_terminal(Some(&waits), &idle, 4_000).unwrap().signal_at,
            10
        );
    }

    #[test]
    fn the_status_sequence_wins_over_the_title() {
        assert_eq!(status_state(&[b"state=working"]), Some(LiveState::Working));
        assert_eq!(
            status_state(&[b"state=working:app=pi"]),
            Some(LiveState::Working)
        );
        assert_eq!(
            status_state(&[b"blocked", b"kind=permission"]),
            Some(LiveState::NeedsYou)
        );
        assert_eq!(status_state(&[b"blocked", b"kind=login"]), None);
        assert_eq!(status_state(&[b"idle"]), Some(LiveState::Done));
        let both = TerminalSignals {
            title: Some("✳ x".into()),
            status: Some(AgentStatus::Working),
            probed: false,
        };
        assert_eq!(
            on_terminal(None, &both, 1).unwrap().state,
            LiveState::Working
        );
    }

    /// The status sequence as the agent writes it once the terminal said it reads them: the state,
    /// the program, a kind for a block, its text in base64; one per task with an `id`.
    #[test]
    fn a_status_sequence_of_a_wrapper_reads_back() {
        let read = |seq: &str| {
            let body = seq
                .strip_prefix("\x1b]7501;")
                .and_then(|s| s.strip_suffix("\x1b\\"))
                .expect("an OSC 7501 with ST");
            status_of(&[body.as_bytes()])
        };
        assert_eq!(
            read(&status_sequence("working", None, None)),
            Some(AgentStatus::Working)
        );
        assert_eq!(
            read(&status_sequence(
                "blocked",
                Some("auth"),
                Some("Authentication required")
            )),
            Some(AgentStatus::Auth {
                msg: Some("Authentication required".into()),
                waits: false
            })
        );
        assert_eq!(
            read(&status_sequence("error", None, Some(" \n "))),
            Some(AgentStatus::Error { msg: None })
        );
        let long = "x".repeat(1000);
        let Some(AgentStatus::Error { msg: Some(msg) }) =
            read(&status_sequence("error", None, Some(&long)))
        else {
            panic!("an error with its text");
        };
        assert_eq!(msg.len(), STATUS_MSG_MAX);
        assert_eq!(
            read(&sign_in_wait_sequence(Some("Authentication required"))),
            Some(AgentStatus::Auth {
                msg: Some("Authentication required".into()),
                waits: true
            })
        );
        assert_eq!(
            read(&limit_sequence(
                Some("You have hit your ChatGPT usage limit (plus plan). Try again in ~12 min."),
                Some(1_796_000_000)
            )),
            Some(AgentStatus::Limit {
                msg: Some(
                    "You have hit your ChatGPT usage limit (plus plan). Try again in ~12 min."
                        .into()
                ),
                until: Some(1_796_000_000)
            })
        );
        assert_eq!(
            read(&limit_sequence(None, None)),
            Some(AgentStatus::Limit {
                msg: None,
                until: None
            })
        );
    }

    /// Antigravity names the tool of its hook in `toolCall.name`; its question to the user
    /// needs a person.
    #[test]
    fn antigravity_questions_need_a_person() {
        let ask = r#"{"toolCall":{"id":"toolu_01","name":"ask_question","args":{"Question":"Which?"}},"stepIdx":4,"conversationId":"ec33ebf9","hookEventName":"PreToolUse","cwd":"/w"}"#;
        assert_eq!(tool_start(Some(ask)), HookEvent::NeedsYou);
        let run = r#"{"toolCall":{"id":"toolu_02","name":"run_command","args":{"CommandLine":"npm test"}},"stepIdx":5,"hookEventName":"PreToolUse"}"#;
        assert_eq!(tool_start(Some(run)), HookEvent::ToolStart);
    }

    #[test]
    fn a_status_sequence_keeps_a_sign_in_and_a_failed_turn_apart() {
        use base64::Engine as _;
        let b64 = |t: &str| base64::engine::general_purpose::STANDARD.encode(t);
        let seq = |s: String| status_of(&[s.as_bytes()]);
        assert_eq!(
            seq("state=working:app=claude-code:progress=40".into()),
            Some(AgentStatus::Working)
        );
        assert_eq!(
            seq("state=blocked:app=claude-code:kind=question:msg=aW5wdXQgbmVlZGVk".into()),
            Some(AgentStatus::NeedsYou)
        );
        assert_eq!(
            seq(format!(
                "state=blocked:app=claude-code:kind=auth:msg={}",
                b64("login required — run /login")
            )),
            Some(AgentStatus::Auth {
                msg: Some("login required — run /login".into()),
                waits: false
            })
        );
        assert_eq!(
            seq(format!(
                "state=error:app=claude-code:msg={}",
                b64("API Error: 529 overloaded\n")
            )),
            Some(AgentStatus::Error {
                msg: Some("API Error: 529 overloaded".into())
            })
        );
        assert_eq!(
            seq("state=blocked:app=claude-code".into()),
            Some(AgentStatus::Dialog)
        );
        assert_eq!(AgentStatus::Dialog.live(), Some(LiveState::Dialog));
        assert_eq!(
            serde_json::to_string(&LiveState::Dialog).unwrap(),
            "\"dialog\""
        );
        assert_eq!(
            seq("state=done:app=claude-code".into()),
            Some(AgentStatus::Done)
        );
        // A task's own line, `clear` and a kind this terminal does not know say nothing.
        assert_eq!(
            seq("state=working:app=claude-code:id=b7f2:title=eA==".into()),
            None
        );
        assert_eq!(seq("state=clear".into()), None);
        assert!(status_cleared(&[b"state=clear"]));
        assert!(!status_cleared(&[b"state=clear:id=b7f2"]));
        assert_eq!(seq("state=blocked:kind=payment".into()), None);
        // A broken text is left out, the state stays.
        assert_eq!(
            seq("state=error:msg=%%%".into()),
            Some(AgentStatus::Error { msg: None })
        );
        // The tile: a failed turn is at its prompt, a sign-in or dialog is no state.
        assert_eq!(status_state(&[b"state=error"]), Some(LiveState::Done));
        assert_eq!(status_state(&[b"state=blocked:kind=auth"]), None);
    }

    /// #1440: a turn's end shows only once it stood 1.5 s; a new turn in that time keeps the
    /// tile working without a flicker.
    #[test]
    fn a_turns_end_settles_before_it_shows() {
        let working = on_hook(None, HookEvent::Activity, ms(100)).unwrap();
        let stop = on_hook(Some(&working), HookEvent::Stop, 100_200).unwrap();
        assert_eq!(stop.state, LiveState::Working);
        assert_eq!(stop.settled(101_000).state, LiveState::Working);
        assert_eq!(stop.settled(101_699).state, LiveState::Working);
        let shown = stop.settled(101_700);
        assert_eq!((shown.state, shown.done_due_ms), (LiveState::Done, None));
        // `continue` right away: never shown as done.
        let again = on_hook(Some(&stop), HookEvent::Activity, 100_900).unwrap();
        assert_eq!(again.settled(200_000).state, LiveState::Working);
        // A status line in between keeps the pending end.
        let line = on_hook(Some(&stop), HookEvent::StatusLine, 100_500).unwrap();
        assert_eq!(line.settled(101_700).state, LiveState::Done);
        // A turn's end without a working turn before it (the first signal) shows at once.
        let first = on_hook(None, HookEvent::Stop, ms(5)).unwrap();
        assert_eq!(first.state, LiveState::Done);
        // The pending end is not listed; the listing is settled first.
        assert!(!serde_json::to_string(&stop).unwrap().contains("due"));
    }

    #[test]
    fn serialized_compactly() {
        let live = on_hook(None, HookEvent::Stop, ms(7)).unwrap();
        assert_eq!(
            serde_json::to_string(&live).unwrap(),
            r#"{"state":"done","signal_at":7,"hook_at":7}"#
        );
    }
}
