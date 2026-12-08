//! What a local issue worker's agent tells beyond its hooks, read at every look (`Hub::check`).
//! Documented in `docs/orchestrator/dispatcher.md` ("What the hooks report").
//!
//! * **Its status sequence** (`OSC 7501`, `gitoodo_core::agent::live::status_of`): a sign-in
//!   block that stands for [`AUTH_SETTLE_MS`] stalls the run at the sign-in like a refused
//!   sign-in its hook reported. A worker that waits for its sign-in by itself (`waits=1`,
//!   Gitoodo's ACP worker) is held instead, without reminders or a hang, for up to
//!   [`SIGN_IN_WAIT_MS`], so a person can sign in and the same worker goes on; only then it
//!   stalls at the sign-in. A usage limit (`kind=limit`, Gitoodo's ACP and Pi workers) locks the
//!   agent's login until its reset and stops the run like the limit notice on a screen. A failed
//!   turn is logged and kept as the run's detail.
//! * **A dialog it waits on** (its needs-you hook, or a blocked status): its silence is no hang
//!   and gets no reminder typed into the dialog, for at most [`DIALOG_HOLD_MS`]. Then the dialog
//!   read off the screen (`gitoodo_core::dialog_question`) is posted as a Gitoodo question on the
//!   issue, once per dialog, and the worker is parked like after `gitoodo ask` once it is there:
//!   the answer reaches it when it resumes. Nothing is declined for the person. A dialog the
//!   screen shows nothing of, or whose question could not be posted, is left to the usual checks.
//! * **A Codex worker's session log** (`gitoodo_core::agent::codex_turns`, plain or compressed):
//!   Codex sends no hook when a turn fails, so its last turn end is read there, each turn once.
//!   A failure takes the step its error calls for, like a failed turn's hook elsewhere; its usage
//!   limit locks the login until the reset its message names and stops the run, so the screen is
//!   no longer read for that notice once the log is found; a person's interrupt makes the turn
//!   end theirs (no reminder, no end without a result).

use super::{Hub, LIMIT_LOOK_TICKS, Running, hook_state::HookFault};
use crate::pty_host::mono_ms;
use gitoodo_core::agent::AgentKind;
use gitoodo_core::agent::codex_turns::{self, TurnEnd};
use gitoodo_core::agent::hook_payload::StopError;
use gitoodo_core::agent::live::AgentStatus;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// How long a sign-in block of the status sequence must stand before the run stalls at it: the
/// agent shows it for a moment while it renews its sign-in by itself.
pub(super) const AUTH_SETTLE_MS: u64 = 3_000;
/// How long a worker that waits for its sign-in by itself is held before the run stalls at it.
pub(super) const SIGN_IN_WAIT_MS: u64 = 15 * 60 * 1000;
/// How long a dialog holds the run before its question is posted.
pub(super) const DIALOG_HOLD_MS: u64 = 10 * 60 * 1000;

/// The question about a dialog being posted: `None` inside until the post ends.
pub(super) type DialogAsk = Arc<Mutex<Option<Result<(), String>>>>;

/// What the agent's terminal and session log said, per process (part of `HookState`).
#[derive(Debug, Clone, Default)]
pub(super) struct SignalState {
    /// [`mono_ms`] since which the status sequence shows a sign-in block.
    pub(super) auth_since: Option<u64>,
    /// The agent's text about its sign-in was kept as the run's detail (until another state).
    pub(super) auth_said: bool,
    /// The worker waits for its sign-in by itself and is held for it ([`SIGN_IN_WAIT_MS`]).
    pub(super) sign_in_held: bool,
    /// The failed turn of the status sequence was noted (until it shows another state).
    pub(super) error_noted: bool,
    /// The usage limit of the status sequence was acted on (until it shows another state).
    pub(super) limit_noted: bool,
    /// [`mono_ms`] since which the agent waits on a dialog.
    pub(super) dialog_since: Option<u64>,
    /// The wait was opened by the status sequence, not by a hook.
    pub(super) dialog_from_status: bool,
    /// The question about the dialog, once asked: `None` inside while it is being posted, then
    /// whether it was. Reset with the dialog's end.
    pub(super) dialog_ask: Option<DialogAsk>,
    /// The Codex session log, once found.
    pub(super) codex_log: Option<PathBuf>,
    /// The tick of the last look at it.
    pub(super) codex_looked: u64,
    /// Its last turn already acted on.
    pub(super) codex_turn: Option<String>,
}

/// What a sign-in block that stood `held_ms` does: hold the run (`true`) or stall it at the
/// sign-in. A worker that `waits` for the sign-in by itself is held [`SIGN_IN_WAIT_MS`], any
/// other [`AUTH_SETTLE_MS`] (the agent shows the block for a moment while it renews its sign-in).
pub(crate) const fn sign_in_holds(waits: bool, held_ms: u64) -> bool {
    held_ms
        < if waits {
            SIGN_IN_WAIT_MS
        } else {
            AUTH_SETTLE_MS
        }
}

/// Where the question about a dialog stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Asked {
    Not,
    Posting,
    Posted,
    Failed,
}

impl Asked {
    fn of(ask: Option<&DialogAsk>) -> Self {
        match ask.map(|a| a.lock().map(|r| r.as_ref().map(Result::is_ok))) {
            None => Self::Not,
            Some(Ok(None)) => Self::Posting,
            Some(Ok(Some(true))) => Self::Posted,
            Some(Ok(Some(false)) | Err(_)) => Self::Failed,
        }
    }
}

/// The step a dialog that waited `held_ms` takes: hold it, post its question, park the worker
/// once the question is there, or let it go to the usual checks when it could not be posted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum DialogStep {
    Hold,
    Ask,
    Park,
    Release,
}

pub(super) const fn dialog_step(held_ms: u64, asked: Asked) -> DialogStep {
    if held_ms < DIALOG_HOLD_MS {
        return DialogStep::Hold;
    }
    match asked {
        Asked::Not => DialogStep::Ask,
        Asked::Posting => DialogStep::Hold,
        Asked::Posted => DialogStep::Park,
        Asked::Failed => DialogStep::Release,
    }
}

/// What the dispatcher does about a Codex turn end it has not acted on yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CodexStep {
    /// Nothing (a finished turn, an unknown end).
    None,
    /// The usage limit.
    Limit,
    /// A failed turn, as a failed turn's hook would report it.
    Failed(StopError),
    /// A person interrupted it.
    Interrupted,
}

pub(super) fn codex_step(end: &TurnEnd) -> CodexStep {
    match end {
        TurnEnd::Interrupted => CodexStep::Interrupted,
        TurnEnd::Failed { .. } => match end.stop_error() {
            Some(StopError::Limit) => CodexStep::Limit,
            None => CodexStep::None,
            Some(error) => CodexStep::Failed(error),
        },
        TurnEnd::Completed | TurnEnd::Other => CodexStep::None,
    }
}

impl Hub {
    /// Reads what the issue worker `run`'s agent tells beyond its hooks (module docs). A sign-in
    /// it stalls at becomes the run's [`HookFault::Login`], which the caller acts on.
    pub(super) fn look_signals(&self, key: &str, run: &mut Running, now: u64) {
        let status = run.worker.terminal_signals().status;
        self.look_status(key, run, status.as_ref(), now);
        self.hold_dialog(key, run, status.as_ref());
        if run.meta.agent == AgentKind::Codex {
            self.look_codex_log(key, run, now);
        }
    }

    fn look_status(&self, key: &str, run: &mut Running, status: Option<&AgentStatus>, now: u64) {
        let signals = &mut run.hooks.signals;
        if !matches!(status, Some(AgentStatus::Auth { .. })) {
            signals.auth_since = None;
            signals.auth_said = false;
            signals.sign_in_held = false;
        }
        if !matches!(status, Some(AgentStatus::Limit { .. })) {
            signals.limit_noted = false;
        }
        match status {
            Some(AgentStatus::Auth { msg, waits }) => {
                let since = *signals.auth_since.get_or_insert_with(mono_ms);
                let say = !signals.auth_said;
                signals.auth_said = true;
                if *waits && say {
                    tracing::warn!(event = "dispatch.worker_sign_in_wait", issue = %key, "the agent's status says its sign-in is needed; the worker waits for it");
                    if let Some(msg) = msg {
                        self.outcomes.said(&run.meta.key, &run.meta.run_id, msg);
                    }
                }
                let holds = sign_in_holds(*waits, mono_ms().saturating_sub(since));
                signals.sign_in_held = *waits && holds;
                if *waits && holds {
                    // Waiting for a person is no silence of a hung agent.
                    run.last_hook_ms = mono_ms();
                }
                if !holds && run.hooks.fault.is_none() {
                    tracing::warn!(event = "dispatch.worker_signed_out", issue = %key, "the agent's status says its sign-in is needed");
                    if let Some(msg) = msg.as_ref().filter(|_| !*waits) {
                        self.outcomes.said(&run.meta.key, &run.meta.run_id, msg);
                    }
                    run.hooks.fault = Some(HookFault::Login);
                }
            }
            Some(AgentStatus::Limit { msg, until }) => {
                if !signals.limit_noted {
                    signals.limit_noted = true;
                    let at = super::now_secs();
                    self.tracker_for(run.meta.agent).limit_seen(*until, at);
                    tracing::info!(event = "dispatch.worker_limit_seen", issue = %key, agent = ?run.meta.agent, reset = ?until, "the agent's status says its usage limit is reached; the login waits for its reset");
                    if let Some(msg) = msg {
                        self.outcomes.said(&run.meta.key, &run.meta.run_id, msg);
                    }
                    if !run.limited {
                        self.stop_at_limit(key, run, *until, now);
                    }
                }
            }
            Some(AgentStatus::Error { msg }) => {
                if !signals.error_noted {
                    signals.error_noted = true;
                    tracing::warn!(event = "dispatch.worker_turn_error", issue = %key, "the agent's status says its turn failed");
                    if let Some(msg) = msg {
                        self.outcomes.said(&run.meta.key, &run.meta.run_id, msg);
                    }
                }
            }
            _ => signals.error_noted = false,
        }
    }

    fn hold_dialog(&self, key: &str, run: &mut Running, status: Option<&AgentStatus>) {
        // The status sequence opens a wait too. One it opened it also ends; one a hook opened
        // only the hooks end (the status may lag them).
        let signals = &mut run.hooks.signals;
        match status {
            Some(AgentStatus::NeedsYou | AgentStatus::Dialog) => {
                if signals.dialog_since.is_none() {
                    signals.dialog_since = Some(mono_ms());
                    signals.dialog_from_status = true;
                }
            }
            Some(_) if signals.dialog_from_status => {
                signals.dialog_since = None;
                signals.dialog_from_status = false;
                signals.dialog_ask = None;
            }
            _ => {}
        }
        let Some(since) = run.hooks.signals.dialog_since else {
            return;
        };
        let held = mono_ms().saturating_sub(since);
        let step = dialog_step(held, Asked::of(run.hooks.signals.dialog_ask.as_ref()));
        match step {
            // Waiting for a person is no silence of a hung agent.
            DialogStep::Hold => run.last_hook_ms = mono_ms(),
            DialogStep::Ask => {
                run.last_hook_ms = mono_ms();
                let posting = Arc::new(Mutex::new(None));
                run.hooks.signals.dialog_ask = Some(Arc::clone(&posting));
                let dialog = gitoodo_core::dialog_question::read(&run.worker.screen_rows());
                let (Some(dialog), Ok(runtime)) = (dialog, tokio::runtime::Handle::try_current())
                else {
                    tracing::info!(event = "dispatch.worker_dialog_released", issue = %key, "a dialog waited too long and the screen shows nothing of it to ask; the usual checks decide");
                    if let Ok(mut done) = posting.lock() {
                        *done = Some(Err("nothing to ask".into()));
                    }
                    run.hooks.signals.dialog_since = None;
                    return;
                };
                let facts = gitoodo_core::dialog_question::DialogFacts {
                    number: run.meta.work().number(),
                    agent: run.meta.agent,
                    minutes: held / 60_000,
                    at: super::now_secs(),
                    dialog,
                };
                let key = key.to_owned();
                runtime.spawn(async move {
                    let posted = crate::ask_cmd::post_dialog_question(&key, &facts).await;
                    match &posted {
                        Ok(()) => tracing::info!(event = "dispatch.worker_dialog_asked", issue = %key, "a dialog waited too long; its question is on the issue and the worker is parked"),
                        Err(error) => tracing::warn!(event = "dispatch.worker_dialog_ask_failed", issue = %key, error = %error, "a dialog waited too long and its question could not be posted; the usual checks decide"),
                    }
                    if let Ok(mut done) = posting.lock() {
                        *done = Some(posted);
                    }
                });
            }
            DialogStep::Park if !run.parked => {
                // As `Hub::park` after `gitoodo ask`: the exit is `Event::Parked`, the answer
                // resumes the issue.
                run.parked = true;
                run.asked = true;
                run.scope.revoke();
                run.worker.kill();
            }
            DialogStep::Park => {}
            DialogStep::Release => run.hooks.signals.dialog_since = None,
        }
    }

    fn look_codex_log(&self, key: &str, run: &mut Running, now: u64) {
        let signals = &mut run.hooks.signals;
        if now.saturating_sub(signals.codex_looked) < LIMIT_LOOK_TICKS {
            return;
        }
        signals.codex_looked = now;
        if signals.codex_log.is_none() {
            let home = gitoodo_core::agent::cleanup::Homes::from_env().codex;
            signals.codex_log = home.and_then(|home| {
                gitoodo_core::agent::resume::codex_rollout(
                    &home,
                    &run.meta.worktree,
                    run.process_started,
                )
            });
        }
        let Some(last) = signals
            .codex_log
            .as_deref()
            .and_then(codex_turns::last_turn)
        else {
            return;
        };
        if signals.codex_turn.as_deref() == Some(last.turn.as_str()) {
            return;
        }
        signals.codex_turn = Some(last.turn.clone());
        // A turn that ended before this process (a resumed session's log) is not this run's.
        if last.at.is_some_and(|at| at < run.process_started) {
            return;
        }
        match codex_step(&last.end) {
            CodexStep::None => {}
            CodexStep::Interrupted => {
                tracing::info!(event = "dispatch.worker_interrupted", issue = %key, "a person interrupted the agent's turn; it is theirs");
                run.hooks.interrupted = true;
            }
            CodexStep::Limit => {
                let at = super::now_secs();
                let until = last.limit_reset(at, &jiff::tz::TimeZone::system());
                self.tracker_for(AgentKind::Codex).limit_seen(until, at);
                tracing::info!(event = "dispatch.worker_limit_seen", issue = %key, agent = ?run.meta.agent, reset = ?until, "the agent's session log says its usage limit is reached; the login waits for its reset");
                if let Some(msg) = &last.message {
                    self.outcomes.said(&run.meta.key, &run.meta.run_id, msg);
                }
                if !run.limited {
                    self.stop_at_limit(key, run, until, now);
                }
            }
            CodexStep::Failed(error) => self.failed_turn(key, run, error),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sign_in_the_worker_waits_for_holds_a_quarter_hour() {
        assert!(sign_in_holds(false, 0));
        assert!(!sign_in_holds(false, AUTH_SETTLE_MS));
        assert!(sign_in_holds(true, AUTH_SETTLE_MS));
        assert!(sign_in_holds(true, SIGN_IN_WAIT_MS - 1));
        assert!(!sign_in_holds(true, SIGN_IN_WAIT_MS));
    }

    #[test]
    fn a_dialog_is_held_then_asked_once_and_the_worker_parked() {
        assert_eq!(dialog_step(0, Asked::Not), DialogStep::Hold);
        assert_eq!(
            dialog_step(DIALOG_HOLD_MS - 1, Asked::Not),
            DialogStep::Hold
        );
        assert_eq!(dialog_step(DIALOG_HOLD_MS, Asked::Not), DialogStep::Ask);
        assert_eq!(
            dialog_step(DIALOG_HOLD_MS, Asked::Posting),
            DialogStep::Hold
        );
        assert_eq!(dialog_step(DIALOG_HOLD_MS, Asked::Posted), DialogStep::Park);
        assert_eq!(
            dialog_step(DIALOG_HOLD_MS, Asked::Failed),
            DialogStep::Release
        );
    }

    #[test]
    fn the_question_reads_where_its_post_stands() {
        assert_eq!(Asked::of(None), Asked::Not);
        let ask = Arc::new(Mutex::new(None));
        assert_eq!(Asked::of(Some(&ask)), Asked::Posting);
        *ask.lock().unwrap() = Some(Ok(()));
        assert_eq!(Asked::of(Some(&ask)), Asked::Posted);
        *ask.lock().unwrap() = Some(Err("refused".into()));
        assert_eq!(Asked::of(Some(&ask)), Asked::Failed);
    }

    #[test]
    fn codex_turn_ends_take_their_step() {
        let failed = |w: &str| TurnEnd::Failed { error: w.into() };
        assert_eq!(codex_step(&TurnEnd::Completed), CodexStep::None);
        assert_eq!(codex_step(&TurnEnd::Other), CodexStep::None);
        assert_eq!(codex_step(&TurnEnd::Interrupted), CodexStep::Interrupted);
        assert_eq!(
            codex_step(&failed("usage_limit_exceeded")),
            CodexStep::Limit
        );
        assert_eq!(
            codex_step(&failed("unauthorized")),
            CodexStep::Failed(StopError::Login)
        );
        assert_eq!(
            codex_step(&failed("server_overloaded")),
            CodexStep::Failed(StopError::Transient)
        );
        assert_eq!(
            codex_step(&failed("context_window_exceeded")),
            CodexStep::None
        );
    }
}
