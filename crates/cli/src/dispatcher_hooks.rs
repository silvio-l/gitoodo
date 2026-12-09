//! What the agents' own hooks report about a local worker's process beyond "alive"
//! (`gitoodo_core::agent::hook_payload`): the background work still running at a turn end, the
//! sub-agents under way, the agent's last message, why a turn failed, and whether its session
//! came up at all. Documented in `docs/orchestrator/dispatcher.md` ("What the hooks report").
//!
//! * Background work the turn-end hook lists holds the run like the same work seen on the
//!   screen, but without the screen's one-hour "not acting" limit: the hook says exactly what
//!   runs, so only [`super::BACKGROUND_HOLD_MAX_MS`] bounds it. Without a list (an older agent,
//!   another agent) the screen decides as before.
//! * A failed turn is sorted by its `error` ([`StopError`]): the usage limit waits for its reset
//!   as before, a refused sign-in stalls at once, a service failure or the output cap gets
//!   "continue" after a pause, a few times, a refused model starts the worker again on the
//!   machine's fallback model.
//! * A turn end without a result whose last message asks something gets a reminder that quotes
//!   it and names `gitoodo ask`; the run's end notes the question as its reason.
//! * An agent that exits right after its start before its session came up has its last lines
//!   read for the reason (sign-in, start confirmation, session in use, model) instead of being
//!   restarted into the same failure.

use super::{BACKGROUND_HOLD_MAX_MS, Hub, LOCAL, Running, now_secs};
use crate::pty_host::mono_ms;
use gitoodo_core::agent::AgentKind;
use gitoodo_core::agent::hook_payload::{HookDetail, StopError};
use gitoodo_core::dispatcher_rpc::HookEvent;
use gitoodo_core::stall::{NoResultReason, StallCause};
use gitoodo_core::turn_signs::{self, StartFailure};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Mutex, PoisonError};

/// Pauses before "continue" after a turn failed at the service, in milliseconds: the n-th try
/// waits the n-th; after the last one the failed turn counts as a turn end without a result.
pub(super) const RETRY_PAUSES_MS: [u64; 3] = [30_000, 60_000, 120_000];
/// Seconds after its start after which a worker that has neither taken its brief nor used a tool
/// has its screen read once for a dialog it cannot pass alone.
pub(super) const START_LOOK_SECS: i64 = 30;
/// Seconds after its start within which an exit before the session came up counts as a failed
/// start (as [`super::EARLY_RESTART_EXIT_SECS`]).
const START_EXIT_SECS: i64 = 30;

/// A failure a hook reported that ends the run at the next look (`Hub::check`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HookFault {
    /// The sign-in was refused: the run stalls at the sign-in, no restart.
    Login,
    /// The model was refused before any tool ran: the machine's fallback model
    /// (`dispatcher_models`).
    Model,
}

/// What the hooks of the current process said. Starts afresh with every process.
#[derive(Debug, Clone, Default)]
pub(super) struct HookState {
    /// The background work the last turn-end hook listed as running, named (`None`: no hook
    /// listed any, the screen decides).
    pub(super) background: Option<Vec<String>>,
    /// Running tasks beyond the named ones.
    pub(super) more: u32,
    /// Sub-agents started and not stopped yet.
    pub(super) subagents: BTreeSet<String>,
    /// [`mono_ms`] since which the hooks list running work.
    pub(super) since: Option<u64>,
    /// The end of the agent's last message, scrubbed (`hook_payload::message_tail`).
    pub(super) message: Option<String>,
    /// The session came up (`SessionStart`).
    pub(super) started: bool,
    /// Why the session ended (`SessionEnd`), if it said.
    pub(super) ended: Option<String>,
    /// The agent took a prompt or used a tool.
    pub(super) prompted: bool,
    /// The screen was read once for a start dialog ([`START_LOOK_SECS`]).
    pub(super) start_looked: bool,
    /// [`mono_ms`] at which "continue" is due after a failed turn.
    pub(super) retry_due: Option<u64>,
    /// "Continue" typed after failed turns of this process.
    pub(super) retries: usize,
    /// A failure that ends the run at the next look.
    pub(super) fault: Option<HookFault>,
    /// A person interrupted the last turn: its end is theirs, no reminder, no end without a
    /// result.
    pub(super) interrupted: bool,
    /// The last turn end said it is not fully idle (Antigravity's `fullyIdle: false`): work it
    /// started still runs. Without a list it holds the run only while the screen shows that work.
    pub(super) busy: bool,
    /// What the agent's terminal and session log said (`dispatcher_signals`).
    pub(super) signals: super::agent_signals::SignalState,
}

impl HookState {
    /// Whether the hooks list running work: `None` when they never listed any (the screen
    /// decides then).
    pub(super) fn lists_work(&self) -> Option<bool> {
        let tasks = self
            .background
            .as_ref()
            .map(|b| !b.is_empty() || self.more > 0);
        match (tasks, self.subagents.is_empty()) {
            (None, true) => None,
            (tasks, quiet) => Some(tasks.unwrap_or(false) || !quiet),
        }
    }

    /// The running work for a log line or a stall detail: its names, and how many more.
    pub(super) fn work_names(&self) -> Option<String> {
        let mut names: Vec<String> = self.background.clone().unwrap_or_default();
        if self.more > 0 {
            names.push(format!("{} more", self.more));
        }
        if !self.subagents.is_empty() {
            names.push(format!("{} sub-agent(s)", self.subagents.len()));
        }
        (!names.is_empty()).then(|| names.join("; "))
    }

    /// Whether the run is held for the work the hooks list at [`mono_ms`] `now_ms`: from its first
    /// listing up to [`BACKGROUND_HOLD_MAX_MS`]. `None` when the hooks list nothing.
    pub(super) fn hold(&mut self, now_ms: u64) -> Option<bool> {
        let listed = self.lists_work()?;
        if !listed {
            self.since = None;
            return Some(false);
        }
        let since = *self.since.get_or_insert(now_ms);
        Some(now_ms.saturating_sub(since) < BACKGROUND_HOLD_MAX_MS)
    }

    /// Notes what the hook `event` said (`detail`).
    pub(super) fn note(&mut self, event: HookEvent, detail: Option<&HookDetail>) {
        match event {
            HookEvent::Stop => {
                if let Some(detail) = detail {
                    if detail.background.is_some() {
                        self.background.clone_from(&detail.background);
                        self.more = detail.more_tasks;
                    }
                    if detail.message.is_some() {
                        self.message.clone_from(&detail.message);
                    }
                }
                // A turn that ended normally: the service works again.
                self.retries = 0;
                self.interrupted = detail.is_some_and(|d| d.interrupted);
                self.busy = detail.is_some_and(|d| d.busy);
                self.signals.dialog_since = None;
                self.signals.dialog_ask = None;
            }
            HookEvent::StopFailure => {
                if let Some(message) = detail.and_then(|d| d.message.clone()) {
                    self.message = Some(message);
                }
                self.signals.dialog_since = None;
                self.signals.dialog_ask = None;
            }
            HookEvent::SubagentStart => {
                if let Some(id) = detail.and_then(|d| d.agent_id.clone()) {
                    self.subagents.insert(id);
                }
            }
            HookEvent::SubagentStop => {
                if let Some(id) = detail.and_then(|d| d.agent_id.as_deref()) {
                    self.subagents.remove(id);
                }
            }
            HookEvent::SessionStart => {
                self.started = true;
                // A new session (a resume, a clear) knows nothing of the old one's sub-agents.
                self.subagents.clear();
            }
            HookEvent::SessionEnd => {
                self.ended = detail
                    .and_then(|d| d.reason.clone())
                    .or(Some(String::new()));
            }
            HookEvent::Activity | HookEvent::ToolStart | HookEvent::ToolEnd => {
                self.prompted = true;
                self.interrupted = false;
                // The dialog was answered: the agent works again.
                self.signals.dialog_since = None;
                self.signals.dialog_ask = None;
            }
            HookEvent::NeedsYou => {
                if self.signals.dialog_since.is_none() {
                    self.signals.dialog_since = Some(mono_ms());
                }
                self.signals.dialog_from_status = false;
            }
            HookEvent::StatusLine => {}
        }
    }

    /// Whether the one look at the screen for a start dialog is due: an agent whose hooks
    /// report its prompts that neither took its brief nor used a tool [`START_LOOK_SECS`] after
    /// its process started at `started` (unix seconds). Taken once per process.
    pub(super) fn start_look_due(&mut self, agent: AgentKind, started: i64, now: i64) -> bool {
        let due = !self.start_looked
            && !self.prompted
            && reports_prompts(agent)
            && started > 0
            && now.saturating_sub(started) >= START_LOOK_SECS;
        if due {
            self.start_looked = true;
        }
        due
    }
}

/// Whether `agent`'s worker hooks report a submitted prompt (`activity`).
const fn reports_prompts(agent: AgentKind) -> bool {
    matches!(agent, AgentKind::ClaudeCode | AgentKind::Codex)
}

/// What a failed turn does to an issue worker's run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FailureStep {
    /// The usage limit: as every failed turn before the `error` was read.
    Limited,
    /// "Continue" after this pause (milliseconds).
    Retry(u64),
    /// Out of tries: the turn counts as a turn end without a result.
    TurnEnd,
    /// The run ends at the next look.
    Fault(HookFault),
}

/// The step for a failed turn of class `error` after `retries` tries, in a run that already
/// used a tool (`used_tool`).
pub(crate) fn failure_step(error: StopError, retries: usize, used_tool: bool) -> FailureStep {
    match error {
        StopError::Limit | StopError::Other => FailureStep::Limited,
        StopError::Login => FailureStep::Fault(HookFault::Login),
        // A refusal after a tool ran is no refusal of the model (the request itself, its size):
        // the run's own turn end decides.
        StopError::Model if used_tool => FailureStep::TurnEnd,
        StopError::Model => FailureStep::Fault(HookFault::Model),
        StopError::Transient => RETRY_PAUSES_MS
            .get(retries)
            .map_or(FailureStep::TurnEnd, |&pause| FailureStep::Retry(pause)),
        // The agent goes on where its answer was cut off: no pause needed, the same budget.
        StopError::OutputCap => {
            if retries < RETRY_PAUSES_MS.len() {
                FailureStep::Retry(0)
            } else {
                FailureStep::TurnEnd
            }
        }
    }
}

/// The reminder for a worker whose turn ended asking `question` in its text instead of with
/// `gitoodo ask`. One line.
pub(crate) fn question_nudge(question: &str) -> String {
    let quote = question.split_whitespace().collect::<Vec<_>>().join(" ");
    format!(
        "Gitoodo: your turn ended with a question in your text, which nobody reads: \"{quote}\". \
         If a human must decide, ask it with `gitoodo ask` now and stop; otherwise decide \
         yourself, go on, and finish with `gitoodo worker pr`."
    )
}

/// Why the end of an idle run happened as the hooks tell it: the background work they still
/// listed, or the question in the agent's last message. `None` when they tell neither.
pub(super) fn hook_reason(hooks: &HookState) -> Option<(NoResultReason, Option<String>)> {
    if hooks.lists_work() == Some(true) {
        return Some((NoResultReason::WaitKilled, hooks.work_names()));
    }
    let question = hooks
        .message
        .as_deref()
        .and_then(turn_signs::message_question)?;
    Some((NoResultReason::AskedInText, Some(question)))
}

/// Failed starts read off the last lines of agents that exited before their session came up,
/// keyed by issue, for `after_no_result`.
#[derive(Debug)]
pub(super) struct StartFailures<T = StartFailure>(Mutex<HashMap<String, (String, T)>>);

impl<T> Default for StartFailures<T> {
    fn default() -> Self {
        Self(Mutex::new(HashMap::new()))
    }
}

impl<T> StartFailures<T> {
    /// Notes what the newest end of `key`'s run says; nothing forgets an earlier note.
    pub(super) fn set(&self, key: &str, run_id: &str, said: Option<T>) {
        match said {
            Some(said) => self.put(key, run_id, said),
            None => {
                self.0
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .remove(key);
            }
        }
    }

    pub(super) fn put(&self, key: &str, run_id: &str, failure: T) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(key.to_owned(), (run_id.to_owned(), failure));
    }

    /// The failure noted for `key`'s run `run_id`, forgotten once taken.
    pub(super) fn take(&self, key: &str, run_id: &str) -> Option<T> {
        let mut all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        match all.remove(key) {
            Some((id, failure)) if id == run_id => Some(failure),
            _ => None,
        }
    }
}

/// Whether a process that started at `started` and exits at `now` (unix seconds) with `code`
/// ended before its session came up soon enough to count as a failed start.
pub(super) fn exited_before_start(
    agent: AgentKind,
    hooks: &HookState,
    started: i64,
    now: i64,
    code: Option<u32>,
) -> bool {
    agent == AgentKind::ClaudeCode
        && !hooks.started
        && code.is_some_and(|c| c != 0)
        && started > 0
        && (0..START_EXIT_SECS).contains(&now.saturating_sub(started))
}

impl Hub {
    /// Why the local worker `run`, which exited with `code` before its session came up, failed:
    /// read off its last output and screen. `None` when it ran long enough, its session came up,
    /// or its last lines say nothing known.
    pub(super) fn start_failure_of(
        &self,
        run: &Running,
        code: Option<u32>,
    ) -> Option<StartFailure> {
        if !exited_before_start(
            run.meta.agent,
            &run.hooks,
            run.process_started,
            now_secs(),
            code,
        ) {
            return None;
        }
        let backlog = run.worker.subscribe().0;
        let tail = &backlog[backlog.len().saturating_sub(16 * 1024)..];
        let failure =
            turn_signs::start_failure(run.meta.agent, &gitoodo_core::stall::plain_text(tail))
                .or_else(|| turn_signs::start_failure(run.meta.agent, &run.worker.screen_rows()))?;
        tracing::warn!(
            event = "dispatch.start_failed_early",
            issue = %run.meta.key,
            host = LOCAL,
            agent = run.meta.agent.program(),
            code = ?code,
            ended = ?run.hooks.ended,
            reason = failure.says(),
            "the agent exited before its session came up; read off its last lines"
        );
        Some(failure)
    }

    /// The stall a failed start of `failure` is reported as, where it has one.
    pub(super) const fn start_stall(failure: StartFailure) -> Option<StallCause> {
        match failure {
            StartFailure::Login => Some(StallCause::LoginPrompt),
            StartFailure::Trust => Some(StallCause::TrustPrompt),
            StartFailure::SessionInUse | StartFailure::SessionMissing | StartFailure::Model => None,
        }
    }

    /// Ends the local worker `key` whose turn failed at a refused sign-in: it stalls at the
    /// sign-in like one whose screen shows it (`Event::Stalled`), never restarted.
    pub(super) fn end_signed_out(&self, map: &mut BTreeMap<String, Running>, key: &str) {
        let Some(run) = map.remove(key) else {
            return;
        };
        tracing::warn!(event = "dispatch.worker_prompt", issue = %key, cause = StallCause::LoginPrompt.as_str(), "the agent's sign-in was refused; the run ends");
        run.scope.revoke();
        run.worker.kill();
        self.forget(&run.worker);
        let _ = self.events.send(super::Event::Stalled {
            meta: run.meta,
            cause: StallCause::LoginPrompt,
        });
    }

    /// Types "continue" into `run` when a failed turn's pause is over. `true` when it did.
    pub(super) fn retry_failed_turn(&self, key: &str, run: &mut Running) -> bool {
        let Some(due) = run.hooks.retry_due else {
            return false;
        };
        if mono_ms() < due {
            // The pause is no silence of a hung agent.
            run.last_hook_ms = mono_ms();
            return false;
        }
        run.hooks.retry_due = None;
        run.hooks.retries = run.hooks.retries.saturating_add(1);
        run.last_hook_ms = mono_ms();
        tracing::info!(event = "dispatch.worker_retry", issue = %key, tries = run.hooks.retries, "the agent's turn failed at its service; it goes on");
        let _ = super::type_line(&run.worker, run.meta.agent, key, super::CONTINUE_LINE);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn detail(background: Option<&[&str]>, message: Option<&str>) -> HookDetail {
        HookDetail {
            background: background.map(|b| b.iter().map(|s| (*s).to_owned()).collect()),
            message: message.map(str::to_owned),
            ..HookDetail::default()
        }
    }

    /// A dialog's wait opens with the needs-you hook and ends with the agent's next sign of
    /// work; a person's interrupt holds until their next prompt.
    #[test]
    fn a_dialog_and_an_interrupt_last_until_the_agent_works_again() {
        let mut hooks = HookState::default();
        hooks.note(HookEvent::NeedsYou, None);
        let since = hooks.signals.dialog_since.expect("waits on a dialog");
        hooks.note(HookEvent::NeedsYou, None);
        assert_eq!(
            hooks.signals.dialog_since,
            Some(since),
            "the first one counts"
        );
        hooks.signals.dialog_ask = Some(std::sync::Arc::new(std::sync::Mutex::new(None)));
        hooks.note(HookEvent::ToolStart, None);
        assert_eq!(hooks.signals.dialog_since, None);
        assert!(
            hooks.signals.dialog_ask.is_none(),
            "the next dialog is asked about again"
        );
        let interrupted = HookDetail {
            interrupted: true,
            ..HookDetail::default()
        };
        hooks.note(HookEvent::Stop, Some(&interrupted));
        assert!(hooks.interrupted);
        hooks.note(HookEvent::Activity, None);
        assert!(!hooks.interrupted);
        hooks.note(HookEvent::Stop, Some(&interrupted));
        hooks.note(HookEvent::Stop, Some(&detail(None, Some("done"))));
        assert!(!hooks.interrupted, "a normal turn end is the agent's");
    }

    #[test]
    fn the_hooks_hold_while_they_list_work_up_to_the_cap() {
        let mut hooks = HookState::default();
        assert_eq!(hooks.hold(1_000), None, "no list: the screen decides");
        hooks.note(HookEvent::Stop, Some(&detail(Some(&["cargo test"]), None)));
        assert_eq!(hooks.hold(1_000), Some(true));
        // No one-hour "not acting" limit: the hook says exactly what runs.
        assert_eq!(hooks.hold(1_000 + 2 * 60 * 60 * 1000), Some(true));
        assert_eq!(hooks.hold(1_000 + BACKGROUND_HOLD_MAX_MS), Some(false));
        hooks.note(HookEvent::Stop, Some(&detail(Some(&[]), None)));
        assert_eq!(hooks.hold(2_000), Some(false));
        assert_eq!(hooks.since, None);
        // A Stop without a list (an older version) keeps what the last list said.
        hooks.note(HookEvent::Stop, Some(&detail(None, Some("done"))));
        assert_eq!(hooks.lists_work(), Some(false));
    }

    #[test]
    fn a_running_sub_agent_holds_until_it_stops() {
        let mut hooks = HookState::default();
        let sub = HookDetail {
            agent_id: Some("a1".into()),
            ..HookDetail::default()
        };
        hooks.note(HookEvent::SubagentStart, Some(&sub));
        assert_eq!(hooks.lists_work(), Some(true));
        assert_eq!(hooks.work_names().as_deref(), Some("1 sub-agent(s)"));
        hooks.note(HookEvent::SubagentStop, Some(&sub));
        assert_eq!(hooks.lists_work(), None);
    }

    #[test]
    fn failed_turns_take_the_step_their_error_calls_for() {
        assert_eq!(
            failure_step(StopError::Limit, 0, false),
            FailureStep::Limited
        );
        assert_eq!(
            failure_step(StopError::Other, 0, true),
            FailureStep::Limited
        );
        assert_eq!(
            failure_step(StopError::Login, 0, true),
            FailureStep::Fault(HookFault::Login)
        );
        assert_eq!(
            failure_step(StopError::Model, 0, false),
            FailureStep::Fault(HookFault::Model)
        );
        assert_eq!(
            failure_step(StopError::Model, 0, true),
            FailureStep::TurnEnd
        );
        assert_eq!(
            failure_step(StopError::Transient, 0, true),
            FailureStep::Retry(30_000)
        );
        assert_eq!(
            failure_step(StopError::Transient, 2, true),
            FailureStep::Retry(120_000)
        );
        assert_eq!(
            failure_step(StopError::Transient, 3, true),
            FailureStep::TurnEnd
        );
        assert_eq!(
            failure_step(StopError::OutputCap, 0, true),
            FailureStep::Retry(0)
        );
        assert_eq!(
            failure_step(StopError::OutputCap, 3, true),
            FailureStep::TurnEnd
        );
    }

    #[test]
    fn the_end_of_an_idle_run_names_what_the_hooks_told() {
        let mut hooks = HookState::default();
        assert_eq!(hook_reason(&hooks), None);
        hooks.note(
            HookEvent::Stop,
            Some(&detail(Some(&[]), Some("Shall I also update the docs?"))),
        );
        assert_eq!(
            hook_reason(&hooks),
            Some((
                NoResultReason::AskedInText,
                Some("Shall I also update the docs?".into())
            ))
        );
        hooks.note(HookEvent::Stop, Some(&detail(Some(&["npm run e2e"]), None)));
        assert_eq!(
            hook_reason(&hooks),
            Some((NoResultReason::WaitKilled, Some("npm run e2e".into())))
        );
        let nudge = question_nudge("Shall I\nupdate the docs?");
        assert!(nudge.contains("\"Shall I update the docs?\""), "{nudge}");
        assert!(nudge.contains("gitoodo ask") && !nudge.contains('\n'));
    }

    #[test]
    fn only_an_early_exit_before_the_session_came_up_is_read_as_a_failed_start() {
        let fresh = HookState::default();
        let t = 1_000_000;
        assert!(exited_before_start(
            AgentKind::ClaudeCode,
            &fresh,
            t,
            t + 2,
            Some(1)
        ));
        assert!(!exited_before_start(
            AgentKind::ClaudeCode,
            &fresh,
            t,
            t + 2,
            Some(0)
        ));
        assert!(!exited_before_start(
            AgentKind::ClaudeCode,
            &fresh,
            t,
            t + 2,
            None
        ));
        assert!(!exited_before_start(
            AgentKind::ClaudeCode,
            &fresh,
            t,
            t + START_EXIT_SECS,
            Some(1)
        ));
        assert!(!exited_before_start(
            AgentKind::Gemini,
            &fresh,
            t,
            t + 2,
            Some(1)
        ));
        let mut started = HookState::default();
        started.note(HookEvent::SessionStart, None);
        assert!(!exited_before_start(
            AgentKind::ClaudeCode,
            &started,
            t,
            t + 2,
            Some(1)
        ));
    }

    #[test]
    fn the_start_look_comes_once_and_only_without_a_prompt() {
        let mut hooks = HookState::default();
        let t = 1_000_000;
        assert!(!hooks.start_look_due(AgentKind::ClaudeCode, t, t + START_LOOK_SECS - 1));
        assert!(hooks.start_look_due(AgentKind::ClaudeCode, t, t + START_LOOK_SECS));
        assert!(!hooks.start_look_due(AgentKind::ClaudeCode, t, t + START_LOOK_SECS + 5));
        let mut prompted = HookState::default();
        prompted.note(HookEvent::Activity, None);
        assert!(!prompted.start_look_due(AgentKind::ClaudeCode, t, t + 60));
        assert!(!HookState::default().start_look_due(AgentKind::Gemini, t, t + 60));
    }

    #[test]
    fn a_noted_start_failure_belongs_to_its_run() {
        let failures = StartFailures::default();
        failures.put("k", "r1", StartFailure::SessionInUse);
        assert_eq!(failures.take("k", "r2"), None);
        failures.put("k", "r1", StartFailure::SessionInUse);
        assert_eq!(failures.take("k", "r1"), Some(StartFailure::SessionInUse));
        assert_eq!(failures.take("k", "r1"), None);
    }
}
