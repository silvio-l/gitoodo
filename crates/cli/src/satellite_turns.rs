//! Hook events of the satellite's own workers: `gitoodo hook stop|stop-failure|status-line|activity`
//! run there talk to this service, not to a dispatcher socket (a satellite has none). The service
//! holds the worker's terminal, its delivery and this machine's agent login, so it applies the
//! event here exactly as the main host's dispatcher does for a local worker (`Hub::hook`):
//!
//! * every hook is a sign of life: the silence the main host's hang policy reads (`report`) counts
//!   from the later of the last output and the last hook;
//! * a turn end without a result is looked at after the same grace: a person talking to the agent
//!   makes it idle (shown on the tile), the others get one reminder and then end; a long silence
//!   without a hook gets the reminder too, but never the end (a long build is silent as well);
//! * an idle worker whose login is stopped at its usage limit (a lock, a blocked report) waits
//!   for a reset that is near or unknown and gets "continue"; with the reset far off the process
//!   ends, then its work is committed and delivered to the branch through the main host, and its
//!   exit says [`RunEnding::Limited`], so the main host frees the slot and sends the issue back
//!   into the queue; one ended after its reminder saves its work the same way and its exit says
//!   [`RunEnding::Idle`], as does any whose work could not be delivered;
//! * a turn end after the pull request ends the run with success (Claude Code, Codex);
//! * `stop-failure` at the usage limit (or with an error Gitoodo does not know) marks the worker
//!   as stopped by it and locks this machine's Claude login; at the lock's end the worker gets
//!   "continue". Any other failed turn takes the main host's step (`dispatcher::failure_step`):
//!   a passing service error or a cut-off answer gets "continue" after a pause (three tries),
//!   then counts as a turn end; a refused sign-in is reported to the main host at once, which
//!   stalls the run at the sign-in; a refused model is left to the main host's look at the
//!   screen;
//! * the agent's status sequence (`OSC 7501`) is read as on the main host: a sign-in block stalls
//!   the run at the sign-in after a moment, one the worker waits for by itself
//!   (Gitoodo's ACP worker) after [`crate::dispatcher::sign_in_holds`]'s quarter hour, without
//!   reminders or a hang until then; a usage limit (`kind=limit`, Gitoodo's ACP and Pi workers)
//!   locks the agent's login here until its reset and stops the run like the notice on a
//!   screen;
//! * the status line's usage windows go into this machine's Claude figures (`report.providers`).
//!
//! Nothing is lost while the main host is away: the state lives here and reaches it with the next
//! `list` and `report`. The events carry no secret: an issue key, the event's name and usage
//! percentages.

use super::{State, lock};
use crate::dispatcher::{
    CONTINUE_LINE, FailureStep, HUMAN_QUIET, HookFault, IDLE_GRACE_TICKS, IdleFacts, IdleStep,
    LIMIT_LOOK_TICKS, LimitFact, NOTE_GRACE_TICKS, NUDGE_LINE, PROMPT_SILENCE_TICKS, WIP_IDLE,
    WIP_LIMIT, WIP_ORPHAN, background_hold, commit_wip, ends_after_delivery, failure_step,
    idle_step, limit_fact, limit_stops, may_type, screen_background, sign_in_holds, type_line,
};
use crate::pty_host::mono_ms;
use gitoodo_core::agent::AgentKind;
use gitoodo_core::agent::hook_payload::StopError;
use gitoodo_core::agent::live::AgentStatus;
use gitoodo_core::dispatcher_rpc::{
    CLAIM_ORPHAN_SECS, CLAIM_PRESENT_SECS, HookEvent, Reply, RunEnding, WorkerInfo,
};
use gitoodo_core::orchestration::dispatch::pool::ProviderUsage;
use gitoodo_core::orchestration::dispatch::usage::Snapshot;
use std::sync::atomic::Ordering;
use std::time::Duration;

/// How often the satellite looks at its workers' turns (the dispatcher's tick).
const TICK_MS: u64 = 1000;
/// Silence without output and hook after which an interactive worker gets its one reminder
/// (the dispatcher's `Timing::idle_silence_ticks`).
const IDLE_SILENCE_MS: u64 = 300 * TICK_MS;

/// What the hooks told about one worker process.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Turn {
    /// [`mono_ms`] of the last hook (or of a step that counts as one).
    pub last_hook_ms: u64,
    /// [`mono_ms`] of a turn end without a result that is still to be looked at.
    pub ended_ms: Option<u64>,
    /// That turn end is only a long silence, no `stop` hook: a reminder at most, never the end.
    pub quiet: bool,
    /// This process was reminded once.
    pub nudged: bool,
    /// The turn that delivered ended: the exit counts as success.
    pub done: bool,
    /// Ended by this service after an idle turn: the process ends, then its work is saved and
    /// its exit record says why.
    pub ending: Option<RunEnding>,
    /// [`mono_ms`] since which the screen shows the agent's own background work.
    pub background_since: Option<u64>,
    /// [`mono_ms`] of the agent's last tool hook (0: none yet): while it keeps acting, its
    /// background work holds the run longer ([`background_hold`]).
    pub last_tool_ms: u64,
    /// The input box is still to be looked at for a Gitoodo line left unsent there
    /// ([`stale_due`]): once, at the first silence after the worker came under supervision.
    pub stale_look: bool,
    /// [`mono_ms`] of the last look at the screen for a usage-limit notice.
    pub limit_looked_ms: u64,
    /// The notice seen at the last look, as a hash of its line: one notice counts once.
    pub limit_seen: Option<u64>,
    /// That notice stopped the run already: a "continue" after its reset does not make the
    /// same notice stop it again.
    pub limit_acted: bool,
    /// The reset the agent's own notice named (`agent::limit_notice`): the login is at its
    /// limit until then, even before the usage round locked it.
    pub limit_until: Option<i64>,
    /// The worker already ran a tool call, so its model was accepted and later tool/file output
    /// cannot trigger a startup model-refusal restart.
    pub used_tool: bool,
    /// [`mono_ms`] at which "continue" is due after a failed turn ([`on_failure`]).
    pub retry_due: Option<u64>,
    /// "Continue" typed after failed turns of this process.
    pub retries: usize,
    /// The agent's sign-in was refused, or its sign-in block stood too long: the main host
    /// stalls the run at the sign-in.
    pub signed_out: bool,
    /// [`mono_ms`] since which the status sequence shows a sign-in block.
    pub auth_since: Option<u64>,
    /// The worker waits for its sign-in by itself and is held for it.
    pub sign_in_held: bool,
    /// The usage limit of the status sequence was acted on (until it shows another state).
    pub limit_status_noted: bool,
}

impl Turn {
    pub(super) fn new() -> Self {
        Self {
            last_hook_ms: mono_ms(),
            stale_look: true,
            ..Self::default()
        }
    }
}

/// Whether the input box of a worker is looked at for a Gitoodo line left unsent there, as the
/// main host's dispatcher does for its own (`Hub::stale_line`): once after supervision began and
/// at every turn end due for its step, only while the agent sits idle at its prompt (silent for
/// [`NOTE_GRACE_TICKS`]; a busy agent redraws its spinner and is looked at again at its next
/// turn end). Never for a worker being ended.
pub(super) fn stale_due(turn: &Turn, last_output_ms: u64, now_ms: u64) -> bool {
    let end_due = turn
        .ended_ms
        .is_some_and(|ended| now_ms.saturating_sub(ended) >= IDLE_GRACE_TICKS * TICK_MS);
    (turn.stale_look || end_due)
        && turn.ending.is_none()
        && now_ms.saturating_sub(last_output_ms) >= NOTE_GRACE_TICKS * TICK_MS
}

/// Usage facts hooks brought for this machine's Claude login, and the limit notices the
/// workers' screens showed for any agent; the next usage round takes them.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct HookUsage {
    /// The latest status line's usage windows.
    pub snapshot: Option<Snapshot>,
    /// A turn ended at the usage limit (`stop-failure`).
    pub limit: bool,
    /// An agent showed its usage-limit notice, with the reset it named.
    pub notices: Vec<(AgentKind, Option<i64>)>,
}

/// What one look at a worker's screen found ([`look_for_limit`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LimitLook {
    /// Not looked, nothing new, or the run is not stopped by it.
    None,
    /// A new notice: the login waits for its reset (`until`).
    Seen(Option<i64>),
    /// A new notice that stopped the run: the turn counts as ended.
    Stopped(Option<i64>),
}

/// The look at a worker's screen for its agent's usage-limit notice every
/// [`LIMIT_LOOK_TICKS`], as the main host's `Hub::limit_look` does: a new notice locks the
/// login until its reset; one that stopped the run marks it limited and its turn ended, so the
/// idle step keeps it for a near reset or ends it to free its slot, the work saved.
pub(super) fn look_for_limit(
    turn: &mut Turn,
    info: &mut WorkerInfo,
    screen: impl FnOnce() -> String,
    (silent_ms, now_ms, now): (u64, u64, i64),
) -> LimitLook {
    if turn.ending.is_some()
        || now_ms.saturating_sub(turn.limit_looked_ms) < LIMIT_LOOK_TICKS * TICK_MS
    {
        return LimitLook::None;
    }
    turn.limit_looked_ms = now_ms;
    let agent = info.agent.unwrap_or(AgentKind::ClaudeCode);
    let Some(notice) = gitoodo_core::agent::limit_notice::find(
        agent,
        &screen(),
        now,
        &jiff::tz::TimeZone::system(),
    ) else {
        turn.limit_seen = None;
        return LimitLook::None;
    };
    let hash = {
        use std::hash::{Hash as _, Hasher as _};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        notice.line.hash(&mut h);
        h.finish()
    };
    let new = turn.limit_seen != Some(hash);
    if new {
        turn.limit_seen = Some(hash);
        turn.limit_acted = false;
        turn.limit_until = notice.until;
    }
    if turn.limit_acted || info.limited || !limit_stops(agent, silent_ms, TICK_MS) {
        return if new {
            LimitLook::Seen(notice.until)
        } else {
            LimitLook::None
        };
    }
    turn.limit_acted = true;
    info.limited = true;
    info.limited_until = notice.until;
    if turn.ended_ms.is_none() {
        turn.ended_ms = Some(now_ms.saturating_sub(IDLE_GRACE_TICKS * TICK_MS));
        turn.quiet = false;
    }
    LimitLook::Stopped(notice.until)
}

/// The step a failed turn that is not the usage limit takes here, as on the main host
/// (`Hub::failed_turn`): "continue" after a pause, a turn end without a result, or a refused
/// sign-in the main host learns at once ([`Turn::signed_out`]). A refused model is left to the
/// main host's look at the screen.
pub(super) fn on_failure(turn: &mut Turn, error: StopError, now_ms: u64) {
    match failure_step(error, turn.retries, turn.used_tool) {
        FailureStep::Limited | FailureStep::Fault(HookFault::Model) => {}
        FailureStep::Retry(pause) => {
            turn.ended_ms = None;
            turn.retry_due = Some(now_ms.saturating_add(pause));
        }
        FailureStep::TurnEnd => {
            if !turn.done {
                turn.ended_ms = Some(now_ms);
                turn.quiet = false;
            }
        }
        FailureStep::Fault(HookFault::Login) => {
            turn.ended_ms = None;
            turn.signed_out = true;
        }
    }
}

/// Whether the "continue" after a failed turn is due now; while it is not, the pause counts as
/// a sign of life.
pub(super) fn retry_due(turn: &mut Turn, now_ms: u64) -> bool {
    let Some(due) = turn.retry_due else {
        return false;
    };
    turn.last_hook_ms = now_ms;
    if now_ms < due {
        return false;
    }
    turn.retry_due = None;
    turn.retries = turn.retries.saturating_add(1);
    true
}

/// Reads the agent's status sequence (`OSC 7501`) as the main host does
/// (`dispatcher_signals`): a sign-in block marks the worker signed out once it stood its time
/// ([`sign_in_holds`]), one the worker waits for by itself holds it until then; a usage limit
/// stops the run like a notice on the screen. Returns the reset of a limit seen anew, for this
/// machine's lock of the agent's login.
pub(super) fn look_status(
    turn: &mut Turn,
    info: &mut WorkerInfo,
    status: Option<&AgentStatus>,
    now_ms: u64,
) -> Option<Option<i64>> {
    if !matches!(status, Some(AgentStatus::Auth { .. })) {
        turn.auth_since = None;
        turn.sign_in_held = false;
    }
    if !matches!(status, Some(AgentStatus::Limit { .. })) {
        turn.limit_status_noted = false;
    }
    match status {
        Some(AgentStatus::Auth { waits, .. }) => {
            let since = *turn.auth_since.get_or_insert(now_ms);
            let holds = sign_in_holds(*waits, now_ms.saturating_sub(since));
            turn.sign_in_held = *waits && holds;
            if turn.sign_in_held {
                // Waiting for a person is no silence of a hung agent.
                turn.last_hook_ms = now_ms;
            }
            if !holds {
                turn.signed_out = true;
            }
            None
        }
        Some(AgentStatus::Limit { until, .. }) if !turn.limit_status_noted => {
            turn.limit_status_noted = true;
            turn.limit_until = *until;
            if !info.limited && turn.ending.is_none() {
                turn.limit_acted = true;
                info.limited = true;
                info.limited_until = *until;
                if turn.ended_ms.is_none() {
                    turn.ended_ms = Some(now_ms.saturating_sub(IDLE_GRACE_TICKS * TICK_MS));
                    turn.quiet = false;
                }
            }
            Some(*until)
        }
        _ => None,
    }
}

/// What one hook asks of the worker's process.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum HookEffect {
    None,
    /// The turn that delivered ended: end the process, its exit is a success.
    Finish,
}

/// Applies `event` to a worker's turn state, as `Hub::hook` does for a local worker. `delivered`:
/// the worker opened its pull request in this run.
pub(super) fn on_hook(
    turn: &mut Turn,
    info: &mut WorkerInfo,
    event: HookEvent,
    delivered: bool,
    now_ms: u64,
) -> HookEffect {
    let agent = info.agent.unwrap_or(AgentKind::ClaudeCode);
    turn.last_hook_ms = now_ms;
    info.live =
        gitoodo_core::agent::live::on_hook(info.live.as_ref(), event, crate::run_trace::now_ms());
    let finished = delivered && ends_after_delivery(agent);
    match event {
        HookEvent::Stop if finished => {
            turn.ended_ms = None;
            if !turn.done {
                turn.done = true;
                return HookEffect::Finish;
            }
        }
        HookEvent::Stop if !turn.done => {
            turn.ended_ms = Some(now_ms);
            turn.quiet = false;
            // A turn that ended normally: the service works again.
            turn.retries = 0;
        }
        HookEvent::StopFailure => {
            info.limited = true;
            turn.ended_ms = None;
            turn.quiet = false;
            info.idle = false;
        }
        HookEvent::ToolStart | HookEvent::ToolEnd => {
            turn.used_tool = true;
            turn.last_tool_ms = now_ms;
            turn.ended_ms = None;
            turn.quiet = false;
            info.idle = false;
        }
        HookEvent::Activity | HookEvent::NeedsYou => {
            turn.ended_ms = None;
            turn.quiet = false;
            info.idle = false;
        }
        HookEvent::Stop
        | HookEvent::StatusLine
        | HookEvent::SessionStart
        | HookEvent::SessionEnd
        | HookEvent::SubagentStart
        | HookEvent::SubagentStop => {}
    }
    HookEffect::None
}

/// What a worker gets on a supervision tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Step {
    None,
    /// The usage limit ran out: type "continue".
    Continue,
    /// A turn ended without a result: remind it once.
    Nudge,
    /// The login's limit reset is near: wait for it (lock the login, "continue" follows).
    Hold,
    /// Idle at the usage limit until much later, or reminded already and idle again: save the
    /// work, then end the process with this ending.
    End(RunEnding),
}

/// What the tick knows beyond the worker's own state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Facts {
    /// The worker's login at its usage limit on this machine.
    pub limit: LimitFact,
    /// The login that stopped the worker is free again (its lock ended, Codex no longer blocked).
    pub free: bool,
    /// A person typed into the session lately or left unsent text in it.
    pub human: bool,
    /// The worker opened its pull request in this run: it owes no result.
    pub delivered: bool,
    /// The look at the screen for the agent's own background work this tick (`None`: not
    /// looked): a turn that waits for it goes on by itself ([`background_hold`]).
    pub background: Option<bool>,
}

impl Default for Facts {
    fn default() -> Self {
        Self {
            limit: LimitFact::Free,
            free: false,
            human: false,
            delivered: false,
            background: None,
        }
    }
}

/// One supervision step of a worker, as `Hub::check` and `Hub::poll_unlock` take it locally.
pub(super) fn step(
    turn: &mut Turn,
    info: &mut WorkerInfo,
    last_output_ms: u64,
    now_ms: u64,
    facts: Facts,
) -> Step {
    if turn.ending.is_some() {
        // Being ended: nothing is typed into it any more.
        return Step::None;
    }
    if info.limited && facts.free {
        info.limited = false;
        info.limited_until = None;
        // The silent wait must not count against the hang timeout.
        turn.last_hook_ms = now_ms;
        // A new start of the work (the limit is over, or the login switched to a free account,
        // #1535): the reminder before the stop is used up by nothing the worker did after it, so
        // its next idle turn end gets a reminder again instead of ending the run as "no result".
        turn.nudged = false;
        turn.ended_ms = None;
        turn.quiet = false;
        return Step::Continue;
    }
    if info.idle && last_output_ms > turn.last_hook_ms + 2 * TICK_MS {
        // The agent draws again: someone answered it.
        info.idle = false;
    }
    // Waiting for its own shells or monitors: its silence counts as a sign of life (the main
    // host's hang policy reads it) and its turn end owes no result yet.
    let background = background_hold(
        &mut turn.background_since,
        facts.background,
        now_ms,
        turn.last_tool_ms,
    );
    if background && turn.ended_ms.is_none() {
        turn.last_hook_ms = now_ms;
    }
    let agent = info.agent.unwrap_or(AgentKind::ClaudeCode);
    if turn.ended_ms.is_none()
        && !info.idle
        && !info.limited
        && !turn.nudged
        && !turn.done
        && !facts.delivered
        && ends_after_delivery(agent)
        && now_ms.saturating_sub(last_output_ms.max(turn.last_hook_ms)) >= IDLE_SILENCE_MS
    {
        // No turn-end hook came: the agent may sit at its prompt or wait for a long silent
        // command. A reminder suits both; the end needs a real turn end.
        turn.ended_ms = Some(now_ms.saturating_sub(IDLE_GRACE_TICKS * TICK_MS));
        turn.quiet = true;
    }
    let Some(ended) = turn.ended_ms else {
        return Step::None;
    };
    if now_ms.saturating_sub(ended) < IDLE_GRACE_TICKS * TICK_MS {
        return Step::None;
    }
    turn.ended_ms = None;
    // Every step counts as a sign of life: a still idle worker is looked at again after
    // another silence.
    turn.last_hook_ms = now_ms;
    let limit = match facts.limit {
        // Stopped by the limit before the usage round locked the login: wait for it.
        LimitFact::Free if info.limited => LimitFact::Soon,
        other => other,
    };
    match idle_step(IdleFacts {
        limit,
        human: facts.human,
        nudged: turn.nudged,
        quiet: std::mem::take(&mut turn.quiet),
        background,
    }) {
        IdleStep::Leave => {
            info.limited = true;
            Step::Hold
        }
        IdleStep::WaitForHuman => {
            // From here on new output means someone answered it.
            info.idle = true;
            Step::None
        }
        IdleStep::Wait => Step::None,
        IdleStep::Nudge => {
            turn.nudged = true;
            Step::Nudge
        }
        IdleStep::Release => {
            turn.ending = Some(RunEnding::Limited);
            Step::End(RunEnding::Limited)
        }
        IdleStep::End => {
            turn.ending = Some(RunEnding::Idle);
            Step::End(RunEnding::Idle)
        }
    }
}

/// Whether `agent`'s login on this machine is stopped at its usage limit (a lock in force or a
/// blocked report) and when that is expected to end, if known: the lock's end, else the reset of
/// the full windows. Figures alone, a window at 100 %, are no stop: they may be stale or
/// estimated, or extra usage goes on past them.
pub(super) fn login_limit(
    providers: &[ProviderUsage],
    agent: AgentKind,
    now: i64,
) -> (bool, Option<i64>) {
    let Some(p) = providers.iter().find(|p| p.agent == agent) else {
        return (false, None);
    };
    if let Some(until) = p.locked_until.filter(|until| *until > now) {
        return (true, Some(until));
    }
    if !p.blocked {
        return (false, None);
    }
    let full: Vec<_> = [p.usage.five_hour, p.usage.seven_day]
        .into_iter()
        .flatten()
        .chain(p.usage.models.values().copied())
        .filter(|w| w.effective_percent(now) >= 100)
        .collect();
    if full.is_empty() {
        return (true, None);
    }
    // The window that frees up last ends the limit; one without a reset time leaves it open.
    let reset = full
        .iter()
        .try_fold(i64::MIN, |latest, w| w.resets_at.map(|r| latest.max(r)));
    (true, reset)
}

/// [`login_limit`] with the reset the worker's own notice named: until then the login is at its
/// limit whatever the usage round knows yet, so a Codex worker gets no "continue" before it.
pub(super) fn with_notice(
    (at_limit, reset): (bool, Option<i64>),
    notice: Option<i64>,
    now: i64,
) -> (bool, Option<i64>) {
    match notice.filter(|until| *until > now) {
        Some(until) => (true, Some(reset.map_or(until, |r| r.max(until)))),
        None => (at_limit, reset),
    }
}

/// The lock end of `agent`'s login on this machine, if a lock is in force.
fn locked_until(providers: &[ProviderUsage], agent: AgentKind, now: i64) -> Option<i64> {
    providers
        .iter()
        .find(|p| p.agent == agent)
        .and_then(|p| p.locked_until)
        .filter(|until| *until > now)
}

/// The worker's figures for the main host's list: `limited_until` is this machine's lock end.
pub(super) fn listed(info: &WorkerInfo, providers: &[ProviderUsage], now: i64) -> WorkerInfo {
    let mut info = info.clone();
    if info.limited {
        let agent = info.agent.unwrap_or(AgentKind::ClaudeCode);
        info.limited_until = locked_until(providers, agent, now);
    }
    info
}

impl State {
    /// `gitoodo hook <event>` of the worker for `issue` on this machine.
    /// Always answered with `Ok`: a hook of a worker that is not here is ignored.
    pub(super) fn hook(
        &self,
        issue: &str,
        event: HookEvent,
        usage: Option<Snapshot>,
        detail: Option<&gitoodo_core::agent::hook_payload::HookDetail>,
    ) -> Reply {
        // A failed turn counts as the usage limit only when its agent says so, or says nothing
        // Gitoodo knows (`hook_payload::StopError`); the other failures take the main host's
        // step ([`on_failure`]).
        let failure = (event == HookEvent::StopFailure)
            .then(|| StopError::of(detail.and_then(|d| d.error.as_deref())));
        let limit_failure = failure.is_some_and(StopError::limited);
        let mut codex_turn = false;
        if let Some(run) = lock(&self.workers).get_mut(issue) {
            let delivered = lock(&self.delivered)
                .get(issue)
                .is_some_and(|s| s.confirmed && s.run_id == run.run_id);
            codex_turn = event == HookEvent::Stop && run.info.agent == Some(AgentKind::Codex);
            let was_limited = run.info.limited;
            let effect = on_hook(&mut run.turn, &mut run.info, event, delivered, mono_ms());
            if let Some(error) = failure.filter(|_| !limit_failure) {
                run.info.limited = was_limited;
                tracing::info!(event = "satellite.worker_turn_failed", issue = %issue, error = ?error, "the agent's turn failed; it takes the main host's step");
                on_failure(&mut run.turn, error, mono_ms());
            }
            if effect == HookEffect::Finish {
                tracing::info!(
                    event = "satellite.worker_finished",
                    issue = %issue,
                    run_id = run.run_id.as_deref(),
                    "the turn that delivered ended; the run ends"
                );
                run.worker.kill();
            }
        }
        if codex_turn {
            // A finished Codex turn asks for fresh Codex limits (at most every 30 seconds).
            self.usage_rechecks[1].store(true, Ordering::Release);
        }
        let limit = limit_failure;
        if usage.is_some() || limit {
            let mut hooked = lock(&self.hook_usage);
            if let Some(snapshot) = usage {
                hooked.snapshot = Some(snapshot);
            }
            hooked.limit |= limit;
        }
        if limit {
            self.usage_wake.notify_one();
        }
        Reply::Ok
    }

    /// One supervision round over the workers (every [`TICK_MS`]). Returns the workers to end
    /// after an idle turn, with their worktree and why; their work is saved first ([`end_idle`]).
    fn turns(&self) -> Vec<Idle> {
        let now_ms = mono_ms();
        let now = time::OffsetDateTime::now_utc().unix_timestamp();
        let claude_free = self.claude_unlocked.swap(false, Ordering::AcqRel);
        let providers = lock(&self.providers).clone();
        let mut hold = false;
        let mut ended = Vec::new();
        let mut workers = lock(&self.workers);
        let mut notices = Vec::new();
        for (issue, run) in workers.iter_mut().filter(|(_, r)| r.worker.alive()) {
            let agent = run.info.agent.unwrap_or(AgentKind::ClaudeCode);
            let silent_ms =
                now_ms.saturating_sub(run.worker.last_output_ms().max(run.turn.last_hook_ms));
            let status = run.worker.terminal_signals().status;
            if let Some(until) = look_status(&mut run.turn, &mut run.info, status.as_ref(), now_ms)
            {
                tracing::info!(event = "satellite.worker_limit_seen", issue = %issue, agent = agent.program(), reset = ?until, "the agent's status says its usage limit is reached; the login waits for its reset");
                notices.push((agent, until));
            }
            if run.turn.signed_out || run.turn.sign_in_held {
                // Its sign-in: the main host stalls the run (`report`), or a person signs in.
                continue;
            }
            if retry_due(&mut run.turn, now_ms) {
                tracing::info!(event = "satellite.worker_retry", issue = %issue, tries = run.turn.retries, "the agent's turn failed at its service; it goes on");
                let _ = type_line(&run.worker, agent, issue.as_str(), CONTINUE_LINE);
                continue;
            }
            if run.turn.retry_due.is_some() {
                continue;
            }
            match look_for_limit(
                &mut run.turn,
                &mut run.info,
                || run.worker.screen_rows(),
                (silent_ms, now_ms, now),
            ) {
                LimitLook::None => {}
                LimitLook::Seen(until) | LimitLook::Stopped(until) => {
                    tracing::info!(event = "satellite.worker_limit_seen", issue = %issue, agent = agent.program(), reset = ?until, "the agent shows its usage limit; the login waits for its reset");
                    notices.push((agent, until));
                }
            }
            let (at_limit, reset) = with_notice(
                login_limit(&providers, agent, now),
                run.turn.limit_until,
                now,
            );
            let facts = Facts {
                limit: limit_fact(at_limit, reset, now),
                // Claude Code goes on at the end of its lock; Codex once its login is no longer
                // stopped (its lock ended and no report says blocked), not before.
                free: match agent {
                    AgentKind::ClaudeCode => claude_free,
                    AgentKind::Codex
                    | AgentKind::Gemini
                    | AgentKind::OpenCode
                    | AgentKind::Pi
                    | AgentKind::Acp
                    | AgentKind::Antigravity => !at_limit,
                },
                human: crate::typed_line::pending(issue)
                    || crate::typed_line::typed_within(issue, HUMAN_QUIET),
                delivered: lock(&self.delivered)
                    .get(issue)
                    .is_some_and(|s| s.confirmed && s.run_id == run.run_id),
                background: (run.turn.ended_ms.is_some()
                    || now_ms
                        .saturating_sub(run.worker.last_output_ms().max(run.turn.last_hook_ms))
                        >= PROMPT_SILENCE_TICKS * TICK_MS)
                    .then(|| screen_background(&run.worker)),
            };
            let last_output = run.worker.last_output_ms();
            if stale_due(&run.turn, last_output, now_ms) {
                run.turn.stale_look = false;
                // Its own background work does not hold it back (`Hub::stale_line`).
                if may_type(
                    run.info.limited || at_limit,
                    facts.human,
                    false,
                    run.info.idle,
                ) && crate::submit::submit_stale(&run.worker, issue)
                {
                    // The turn end is used up: the agent starts a new turn with the line.
                    run.turn.ended_ms = None;
                    run.turn.quiet = false;
                    run.turn.last_hook_ms = now_ms;
                    continue;
                }
            }
            match step(&mut run.turn, &mut run.info, last_output, now_ms, facts) {
                Step::None => {}
                Step::Continue => {
                    tracing::info!(event = "satellite.worker_continued", issue = %issue, "usage limit over; the worker goes on");
                    let _ = type_line(&run.worker, agent, issue.as_str(), CONTINUE_LINE);
                }
                Step::Nudge => {
                    tracing::info!(event = "satellite.worker_nudged", issue = %issue, "turn ended without a result; reminded once");
                    let _ = type_line(&run.worker, agent, issue.as_str(), NUDGE_LINE);
                }
                Step::Hold => {
                    tracing::info!(event = "satellite.worker_limit_wait", issue = %issue, reset = ?reset, "idle at the usage limit; waits for its near reset");
                    // Claude Code needs the lock for its "continue"; a Codex login is stopped
                    // already (that is why it holds) and goes on once it no longer is.
                    hold |= agent == AgentKind::ClaudeCode;
                }
                Step::End(why) => {
                    match why {
                        RunEnding::Limited => {
                            tracing::info!(event = "satellite.worker_limit_idle", issue = %issue, reset = ?reset, "idle at the usage limit; work saved, then the run ends to free its slot")
                        }
                        RunEnding::Idle => {
                            tracing::warn!(event = "satellite.worker_idle", issue = %issue, "turn ended again without a result; work saved, then the run ends")
                        }
                    }
                    ended.push(Idle {
                        issue: issue.clone(),
                        worker: std::sync::Arc::clone(&run.worker),
                        why,
                        orphan: false,
                    });
                }
            }
        }
        drop(workers);
        if !notices.is_empty() {
            lock(&self.hook_usage).notices.extend(notices);
            self.usage_wake.notify_one();
        }
        if hold {
            // As a `stop-failure` would: the usage round locks the login until its reset, and
            // the lock's end brings the "continue".
            lock(&self.hook_usage).limit = true;
            self.usage_wake.notify_one();
        }
        ended
    }

    /// Ends an idle worker and saves its work: the process ends first, so nothing writes to the
    /// worktree any more; then what was not committed becomes one `WIP:` commit and the branch
    /// goes to the forge through the main host (as `gitoodo worker push` would). Only then the
    /// run's entry goes and its exit record says why it ended: the main host frees the slot
    /// once the work is there. A failed save is logged, the work stays in the worktree here,
    /// and the exit says [`RunEnding::Idle`], so the issue stalls instead of starting elsewhere
    /// without it.
    pub(super) async fn end_idle(&self, idle: Idle) {
        let mut exit = idle.worker.watch_exit();
        idle.worker.kill();
        while exit.borrow().is_none() {
            if exit.changed().await.is_err() {
                break;
            }
        }
        let code = (*exit.borrow()).flatten();
        let found = lock(&self.workers)
            .get(&idle.issue)
            .filter(|r| std::sync::Arc::ptr_eq(&r.worker, &idle.worker))
            .map(|r| (r.cwd.clone(), r.assigned.clone(), r.run_id.clone()));
        let Some((cwd, assigned, run_id)) = found else {
            return;
        };
        let message = match idle.why {
            RunEnding::Limited => WIP_LIMIT,
            RunEnding::Idle if idle.orphan => WIP_ORPHAN,
            RunEnding::Idle => WIP_IDLE,
        };
        let saved = match assigned {
            Some((branch, _)) => {
                self.save_idle(&idle.issue, &cwd, message, &branch, run_id)
                    .await
            }
            None => {
                tracing::warn!(event = "satellite.idle_save_failed", issue = %idle.issue, "no assigned branch here; the work stays in the worktree");
                false
            }
        };
        let ended = if saved { idle.why } else { RunEnding::Idle };
        self.idle_exit(&idle.issue, &idle.worker, code, ended);
    }
}

impl State {
    /// Commits an ended idle worker's unfinished work in `cwd` and delivers `branch` through
    /// the main host; whether all of it is on the forge now. A worker that changed nothing has
    /// nothing to deliver (the main host does the same with `worktree::untouched`); new files
    /// left out by their name make the save partial, so the issue stalls with them here.
    async fn save_idle(
        &self,
        issue: &str,
        cwd: &std::path::Path,
        message: &str,
        branch: &str,
        run_id: Option<String>,
    ) -> bool {
        let wip = match commit_wip(cwd, message, branch).await {
            Ok(wip) => wip,
            Err(error) => {
                tracing::warn!(event = "satellite.idle_save_failed", issue = %issue, error = %error, "unfinished work not committed; it stays in the worktree");
                return false;
            }
        };
        let path = cwd.to_path_buf();
        let untouched = tokio::task::spawn_blocking(move || {
            gitoodo_core::orchestration::dispatch::worktree::untouched(&path)
        })
        .await
        .is_ok_and(|r| r.unwrap_or(false));
        if untouched {
            return true;
        }
        if let Reply::Error { message } = self
            .deliver(issue.to_owned(), (false, false), (None, None), None, run_id)
            .await
        {
            tracing::warn!(event = "satellite.idle_push_failed", issue = %issue, error = %message, "the branch was not delivered; the work stays in the worktree");
            return false;
        }
        wip.withheld.is_empty()
    }
}

/// One claiming main host as this service saw it: since when it polls without a gap and its last
/// claim ([`mono_ms`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Presence {
    pub since_ms: u64,
    pub last_ms: u64,
}

impl Presence {
    /// The presence after a claim at `now_ms`: a gap longer than [`CLAIM_PRESENT_SECS`] starts
    /// it anew, so a main host back from a sleep has the full time to claim its workers again.
    pub(super) fn after_claim(before: Option<Self>, now_ms: u64) -> Self {
        let since_ms = before
            .filter(|p| now_ms.saturating_sub(p.last_ms) <= CLAIM_PRESENT_SECS * 1000)
            .map_or(now_ms, |p| p.since_ms);
        Self {
            since_ms,
            last_ms: now_ms,
        }
    }
}

/// Whether a worker last claimed (or started) at `claimed_ms` is an orphan at `now_ms`, given
/// the presence of the main host that owns it: that main host polls (its last claim is recent)
/// and has not named the worker for [`CLAIM_ORPHAN_SECS`] of that presence. Without its claims
/// (an older main host) or while it does not poll (asleep, offline) nothing is an orphan: the
/// work goes on and its next dispatcher takes it over.
pub(super) fn orphaned(claimed_ms: u64, presence: Option<Presence>, now_ms: u64) -> bool {
    let Some(p) = presence else {
        return false;
    };
    now_ms.saturating_sub(p.last_ms) <= CLAIM_PRESENT_SECS * 1000
        && now_ms.saturating_sub(claimed_ms.max(p.since_ms)) >= CLAIM_ORPHAN_SECS * 1000
}

impl State {
    /// [`gitoodo_core::dispatcher_rpc::Request::Claim`]: the main host `owner` owns the workers
    /// of `issues`, also one it did not start (an older build started it, or the main host's
    /// id changed). A claim without an owner (a build between) changes nothing.
    pub(super) fn claim(&self, owner: Option<&str>, issues: &[String]) -> Reply {
        if let Some(owner) = owner {
            self.claim_at(owner, issues, mono_ms());
            // Each poll's claim keeps that main host's carried setup here (#1416).
            super::carry::note_contact(owner);
        }
        Reply::Ok
    }

    /// [`Self::claim`] of `owner` at `now` ([`mono_ms`]).
    pub(super) fn claim_at(&self, owner: &str, issues: &[String], now: u64) {
        {
            let mut presence = lock(&self.claims);
            let before = presence.get(owner).copied();
            presence.insert(owner.to_owned(), Presence::after_claim(before, now));
        }
        for (issue, run) in lock(&self.workers).iter_mut() {
            if issues.contains(issue) {
                run.claimed_ms = now;
                if run.owner.as_deref() != Some(owner) {
                    run.owner = Some(owner.to_owned());
                }
            }
        }
    }

    /// The workers their main host no longer owns ([`orphaned`]): each is ended like an idle one,
    /// its work committed and delivered first, so its slot frees up (also for an update that
    /// waits for the workers here) and nothing is lost.
    fn orphans(&self) -> Vec<Idle> {
        self.orphans_at(mono_ms())
    }

    /// [`Self::orphans`] at `now` ([`mono_ms`]).
    pub(super) fn orphans_at(&self, now: u64) -> Vec<Idle> {
        let presence = lock(&self.claims).clone();
        let mut ended = Vec::new();
        for (issue, run) in lock(&self.workers)
            .iter_mut()
            .filter(|(_, r)| r.worker.alive() && r.turn.ending.is_none())
        {
            // A worker without an owner (started by an older main host) is never an orphan.
            let Some(owner) = run.owner.as_deref() else {
                continue;
            };
            if !orphaned(run.claimed_ms, presence.get(owner).copied(), now) {
                continue;
            }
            tracing::warn!(
                event = "satellite.worker_orphaned",
                issue = %issue,
                run_id = run.run_id.as_deref(),
                owner,
                unclaimed_secs = now.saturating_sub(run.claimed_ms) / 1000,
                "its main host no longer owns this worker; its work is saved, then it ends"
            );
            run.turn.ending = Some(RunEnding::Idle);
            ended.push(Idle {
                issue: issue.clone(),
                worker: std::sync::Arc::clone(&run.worker),
                why: RunEnding::Idle,
                orphan: true,
            });
        }
        ended
    }
}

/// A worker this service ends after an idle turn.
pub(super) struct Idle {
    pub(super) issue: String,
    pub(super) worker: std::sync::Arc<crate::pty_host::PtyWorker>,
    pub(super) why: RunEnding,
    /// Ended as an orphan: its `WIP:` commit says so (the exit still says [`RunEnding::Idle`]).
    pub(super) orphan: bool,
}

/// Watches the turns of this satellite's workers for the life of the service.
pub(super) async fn watch(state: std::sync::Arc<State>) {
    let mut interval = tokio::time::interval(Duration::from_millis(TICK_MS));
    loop {
        interval.tick().await;
        for idle in state.turns().into_iter().chain(state.orphans()) {
            let state = std::sync::Arc::clone(&state);
            tokio::spawn(async move { state.end_idle(idle).await });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(agent: AgentKind) -> WorkerInfo {
        WorkerInfo {
            model_choice: None,
            issue: "a/o/r#7".into(),
            worker: "w".into(),
            host: "satellite".into(),
            restarts: 0,
            agent: Some(agent),
            started_at: None,
            held: false,
            disk_paused: false,
            limited: false,
            limited_until: None,
            idle: false,
            live: None,
            network_lost: false,
        }
    }

    const GRACE: u64 = IDLE_GRACE_TICKS * TICK_MS;

    const CODEX_LIMIT: &str = "• Ran npm test\n\n■ You\u{2019}ve hit your usage limit. Visit https://chatgpt.com/settings/usage to purchase more credits or try again at Nov 24th, 2026 2:39 PM.\n\n  1 background terminal running · /ps to view · /stop to close\n\n› Ask Codex to do anything\n";

    /// A Codex worker at its limit notice keeps redrawing (its background terminal line), so no
    /// silence ever comes: the look at its screen still stops it within a look, its turn counts
    /// as ended, the login is at its limit until the named reset, and nothing types "continue"
    /// before it. The same notice is taken once.
    #[test]
    fn a_limit_notice_on_the_screen_stops_the_run_until_its_reset() {
        let now = 1_795_165_200; // 2026-11-20T09:00:00Z
        let until = gitoodo_core::agent::limit_notice::find(
            AgentKind::Codex,
            CODEX_LIMIT,
            now,
            &jiff::tz::TimeZone::system(),
        )
        .and_then(|n| n.until)
        .unwrap();
        let mut turn = Turn::new();
        let mut info = info(AgentKind::Codex);
        let start = 1_000_000;
        // Busy, not silent at all.
        let look = look_for_limit(&mut turn, &mut info, || CODEX_LIMIT.into(), (0, start, now));
        assert_eq!(look, LimitLook::Stopped(Some(until)));
        assert!(info.limited);
        assert_eq!(info.limited_until, Some(until));
        assert!(turn.ended_ms.is_some(), "its turn counts as ended");
        // Looked at again only after the next interval, and the same notice is not new.
        assert_eq!(
            look_for_limit(
                &mut turn,
                &mut info,
                || CODEX_LIMIT.into(),
                (0, start + 1, now)
            ),
            LimitLook::None
        );
        let later = start + LIMIT_LOOK_TICKS * TICK_MS;
        assert_eq!(
            look_for_limit(&mut turn, &mut info, || CODEX_LIMIT.into(), (0, later, now)),
            LimitLook::None
        );
        // No usage figures here yet: the notice alone holds the login, so no "continue".
        let (at_limit, reset) = with_notice(
            login_limit(&[], AgentKind::Codex, now),
            turn.limit_until,
            now,
        );
        assert_eq!((at_limit, reset), (true, Some(until)));
        assert_eq!(limit_fact(at_limit, reset, now), LimitFact::Far);
        let facts = Facts {
            limit: limit_fact(at_limit, reset, now),
            free: !at_limit,
            ..Facts::default()
        };
        let step = step(&mut turn, &mut info, later, later, facts);
        assert_eq!(
            step,
            Step::End(RunEnding::Limited),
            "far reset: the slot is freed"
        );
        // After the reset the notice no longer holds.
        assert_eq!(
            with_notice((false, None), turn.limit_until, until),
            (false, None)
        );
    }

    /// Gemini CLI may retry or switch models after a quota error and go on: its notice locks
    /// the login at once but stops the run only once it fell silent.
    #[test]
    fn a_gemini_quota_notice_stops_the_run_only_when_it_fell_silent() {
        let screen = "✕ [API Error: You have exhausted your daily quota on this model.]\n";
        let now = 1_795_165_200;
        let mut turn = Turn::new();
        let mut info = info(AgentKind::Gemini);
        let at = 1_000_000;
        let look = look_for_limit(&mut turn, &mut info, || screen.into(), (1000, at, now));
        assert!(matches!(look, LimitLook::Seen(Some(_))), "{look:?}");
        assert!(!info.limited);
        let silent = PROMPT_SILENCE_TICKS * TICK_MS;
        let next = at + LIMIT_LOOK_TICKS * TICK_MS;
        let look = look_for_limit(&mut turn, &mut info, || screen.into(), (silent, next, now));
        assert!(matches!(look, LimitLook::Stopped(Some(_))), "{look:?}");
        assert!(info.limited);
    }

    #[test]
    fn a_worker_is_an_orphan_only_while_a_claiming_main_host_leaves_it_unclaimed() {
        let (orphan, present) = (CLAIM_ORPHAN_SECS * 1000, CLAIM_PRESENT_SECS * 1000);
        let start = 1_000_000;
        assert!(
            !orphaned(0, None, start + 10 * orphan),
            "nobody claims: older main hosts"
        );
        let first = Presence::after_claim(None, start);
        assert_eq!(first.since_ms, start);
        let steady = Presence::after_claim(Some(first), start + present);
        assert_eq!(steady.since_ms, start, "polls without a gap");
        // Started before the main host came: it gets the full time from its arrival.
        assert!(!orphaned(0, Some(steady), start + present));
        let later = Presence {
            since_ms: start,
            last_ms: start + orphan,
        };
        assert!(orphaned(0, Some(later), start + orphan));
        assert!(
            !orphaned(start + 1, Some(later), start + orphan),
            "claimed lately"
        );
        // The main host went quiet (asleep, offline): nothing ends meanwhile.
        assert!(!orphaned(0, Some(later), start + orphan + present + 1));
        // Back after a gap: the time starts anew.
        let back = Presence::after_claim(Some(later), start + 3 * orphan);
        assert_eq!(back.since_ms, start + 3 * orphan);
        assert!(!orphaned(0, Some(back), start + 3 * orphan));
    }

    #[test]
    fn a_turn_end_without_a_result_is_nudged_once_then_ends() {
        let (mut turn, mut info) = (Turn::default(), info(AgentKind::ClaudeCode));
        assert_eq!(
            on_hook(&mut turn, &mut info, HookEvent::Stop, false, 1000),
            HookEffect::None
        );
        assert_eq!(turn.last_hook_ms, 1000);
        let calm = Facts::default();
        assert_eq!(
            step(&mut turn, &mut info, 0, 1000 + GRACE - 1, calm),
            Step::None
        );
        assert_eq!(
            step(&mut turn, &mut info, 0, 1000 + GRACE, calm),
            Step::Nudge
        );
        on_hook(&mut turn, &mut info, HookEvent::Stop, false, 50_000);
        assert_eq!(
            step(&mut turn, &mut info, 0, 50_000 + GRACE, calm),
            Step::End(RunEnding::Idle)
        );
        // Its work is being saved: nothing more happens until the process is gone.
        assert_eq!(turn.ending, Some(RunEnding::Idle));
        on_hook(&mut turn, &mut info, HookEvent::Stop, false, 60_000);
        assert_eq!(
            step(&mut turn, &mut info, 0, 60_000 + GRACE, calm),
            Step::None
        );
    }

    /// A turn that ended to wait for the agent's own shells or monitors is neither reminded nor
    /// ended, and its silence counts as a sign of life; once the screen no longer shows them,
    /// the next turn end without a result gets its reminder as before.
    #[test]
    fn a_turn_waiting_for_its_background_work_is_left_alone() {
        let busy = Facts {
            background: Some(true),
            ..Facts::default()
        };
        let (mut turn, mut info) = (Turn::default(), info(AgentKind::ClaudeCode));
        on_hook(&mut turn, &mut info, HookEvent::Stop, false, 1000);
        assert_eq!(
            step(&mut turn, &mut info, 0, 1000 + GRACE, busy),
            Step::None
        );
        assert!(!turn.nudged);
        // Long silent while it runs: no reminder, and the silence keeps counting as life.
        let later = 1000 + GRACE + 3 * IDLE_SILENCE_MS;
        assert_eq!(step(&mut turn, &mut info, 0, later, busy), Step::None);
        assert_eq!(turn.last_hook_ms, later);
        // Finished, and the agent ends its turn again without a result: the reminder.
        let gone = Facts {
            background: Some(false),
            ..Facts::default()
        };
        on_hook(&mut turn, &mut info, HookEvent::Stop, false, later + 1000);
        assert_eq!(
            step(&mut turn, &mut info, 0, later + 1000 + GRACE, gone),
            Step::Nudge
        );
    }

    /// whispaste #2467 on a worker machine: an agent that keeps acting while its background work
    /// runs (it checks on a benchmark, arms its monitor again) is held past the first hour; past
    /// the upper bound its next turn end without a result gets the reminder as before.
    #[test]
    fn an_acting_agent_is_held_past_the_first_hour_up_to_the_bound() {
        use crate::dispatcher::{BACKGROUND_HOLD_MAX_MS, BACKGROUND_HOLD_MS};
        let busy = Facts {
            background: Some(true),
            ..Facts::default()
        };
        let (mut turn, mut info) = (Turn::default(), info(AgentKind::ClaudeCode));
        let start = 1000;
        on_hook(&mut turn, &mut info, HookEvent::ToolStart, false, start);
        on_hook(&mut turn, &mut info, HookEvent::Stop, false, start);
        assert_eq!(
            step(&mut turn, &mut info, 0, start + GRACE, busy),
            Step::None
        );
        // 90 minutes in, the agent armed its monitor again and ended its turn: still held.
        let later = start + BACKGROUND_HOLD_MS + 30 * 60 * 1000;
        on_hook(&mut turn, &mut info, HookEvent::ToolEnd, false, later);
        on_hook(&mut turn, &mut info, HookEvent::Stop, false, later);
        assert_eq!(
            step(&mut turn, &mut info, 0, later + GRACE, busy),
            Step::None
        );
        assert!(!turn.nudged);
        // Past the bound, acting or not: the reminder.
        let past = start + BACKGROUND_HOLD_MAX_MS;
        on_hook(&mut turn, &mut info, HookEvent::ToolEnd, false, past);
        on_hook(&mut turn, &mut info, HookEvent::Stop, false, past);
        assert_eq!(
            step(&mut turn, &mut info, 0, past + GRACE, busy),
            Step::Nudge
        );
    }

    /// No hook at all (it did not run): a long silence of an interactive agent gets one
    /// reminder, never the end (it may be a long silent build; the main host's hang policy
    /// decides then); a real turn end after it ends the run. A headless agent (Gemini exits by
    /// itself) and a delivered one are never reminded for silence.
    #[test]
    fn a_long_silence_reminds_once_but_never_ends() {
        let calm = Facts::default();
        let (mut turn, mut codex) = (Turn::default(), info(AgentKind::Codex));
        turn.last_hook_ms = 1000;
        let quiet = 1000 + IDLE_SILENCE_MS;
        assert_eq!(
            step(&mut turn, &mut codex, 1000, quiet - 1, calm),
            Step::None
        );
        assert_eq!(step(&mut turn, &mut codex, 1000, quiet, calm), Step::Nudge);
        // Silent on, also far beyond another silence: nothing more from the idle look.
        for later in [
            quiet + 1000,
            quiet + IDLE_SILENCE_MS,
            quiet + 5 * IDLE_SILENCE_MS,
        ] {
            assert_eq!(step(&mut turn, &mut codex, 1000, later, calm), Step::None);
        }
        // At a far limit too, a silence only reminds.
        let far = Facts {
            limit: LimitFact::Far,
            ..calm
        };
        let (mut fresh, mut other) = (Turn::default(), info(AgentKind::Codex));
        assert_eq!(
            step(&mut fresh, &mut other, 0, IDLE_SILENCE_MS, far),
            Step::Nudge
        );
        // A real turn end after the reminder ends the run.
        let end = quiet + 6 * IDLE_SILENCE_MS;
        on_hook(&mut turn, &mut codex, HookEvent::Stop, false, end);
        assert_eq!(
            step(&mut turn, &mut codex, end, end + GRACE, calm),
            Step::End(RunEnding::Idle)
        );
        let (mut turn, mut gemini) = (Turn::default(), info(AgentKind::Gemini));
        assert_eq!(
            step(&mut turn, &mut gemini, 0, 10 * IDLE_SILENCE_MS, calm),
            Step::None
        );
        let (mut turn, mut claude) = (Turn::default(), info(AgentKind::ClaudeCode));
        let delivered = Facts {
            delivered: true,
            ..calm
        };
        assert_eq!(
            step(&mut turn, &mut claude, 0, 10 * IDLE_SILENCE_MS, delivered),
            Step::None
        );
    }

    /// Idle at the limit with the reset far off (a used-up week): the work is saved and the
    /// process ends as limited, without a reminder, so the main host frees the slot.
    #[test]
    fn an_idle_worker_at_a_far_limit_ends_as_limited() {
        let (mut turn, mut info) = (Turn::default(), info(AgentKind::Codex));
        on_hook(&mut turn, &mut info, HookEvent::Stop, false, 1000);
        let far = Facts {
            limit: LimitFact::Far,
            ..Facts::default()
        };
        assert_eq!(
            step(&mut turn, &mut info, 0, 1000 + GRACE, far),
            Step::End(RunEnding::Limited)
        );
        assert!(!turn.nudged);
    }

    /// callamingo #293 on a satellite: the input box is looked at for a Gitoodo line left in it
    /// once the worker came under supervision and at every turn end due for its step, only
    /// while the agent is silent at its prompt; a busy one is looked at again at its next turn
    /// end.
    #[test]
    fn a_stale_line_is_looked_at_once_and_at_turn_ends_of_an_idle_agent() {
        let silent = NOTE_GRACE_TICKS * TICK_MS;
        let mut turn = Turn {
            stale_look: true,
            ..Turn::default()
        };
        assert!(stale_due(&turn, 1000, 1000 + silent));
        // Busy: its spinner drew just now.
        assert!(!stale_due(&turn, 1000 + silent, 1000 + silent));
        turn.stale_look = false;
        assert!(!stale_due(&turn, 0, 100_000));
        // A turn end, due once its grace is over.
        turn.ended_ms = Some(100_000);
        assert!(!stale_due(&turn, 100_000, 100_000 + silent));
        let due = 100_000 + IDLE_GRACE_TICKS * TICK_MS;
        assert!(stale_due(&turn, 100_000, due));
        assert!(!stale_due(&turn, due, due));
    }

    /// Being ended comes first: a worker whose work is being saved gets nothing typed, not
    /// even the "continue" of a login that just got free.
    #[test]
    fn a_worker_being_ended_gets_nothing_typed() {
        // Not even the Enter for a Gitoodo line left in its input box.
        let mut ending = Turn::new();
        ending.ending = Some(RunEnding::Idle);
        assert!(!stale_due(&ending, 0, mono_ms() + 60_000));
        let (mut turn, mut info) = (Turn::default(), info(AgentKind::ClaudeCode));
        info.limited = true;
        turn.ending = Some(RunEnding::Limited);
        let free = Facts {
            free: true,
            ..Facts::default()
        };
        assert_eq!(step(&mut turn, &mut info, 0, 1000, free), Step::None);
        assert!(info.limited);
    }

    /// A Codex worker idle at a limit that resets soon holds, and gets "continue" only once its
    /// login is no longer stopped: never every few seconds while the window is still full.
    #[test]
    fn a_held_codex_worker_continues_once_at_its_reset() {
        use gitoodo_core::orchestration::dispatch::usage::{Snapshot, Source, Tracker, Window};
        let now = 1_000_000;
        let providers = |blocked: bool| {
            let mut tracker = Tracker::default();
            tracker.record(
                Snapshot {
                    five_hour: Some(Window {
                        percent: if blocked { 100 } else { 3 },
                        resets_at: Some(now + 600),
                    }),
                    ..Snapshot::default()
                },
                Source::CodexAppServer,
                now,
            );
            vec![ProviderUsage {
                subscription_ended: false,
                share: None,
                agent: AgentKind::Codex,
                ready: true,
                usage: tracker.status(now),
                blocked,
                locked_until: None,
                wait: None,
                login: None,
            }]
        };
        let facts = |providers: &[ProviderUsage]| {
            let (at_limit, reset) = login_limit(providers, AgentKind::Codex, now);
            Facts {
                limit: limit_fact(at_limit, reset, now),
                free: !at_limit,
                ..Facts::default()
            }
        };
        let (mut turn, mut info) = (Turn::default(), info(AgentKind::Codex));
        on_hook(&mut turn, &mut info, HookEvent::Stop, false, 1000);
        let stopped = facts(&providers(true));
        assert_eq!(
            step(&mut turn, &mut info, 0, 1000 + GRACE, stopped),
            Step::Hold
        );
        assert!(info.limited);
        for tick in 1..=120 {
            let at = 1000 + GRACE + tick * TICK_MS;
            assert_eq!(
                step(&mut turn, &mut info, at, at, stopped),
                Step::None,
                "tick {tick}"
            );
        }
        let free = facts(&providers(false));
        let at = 1000 + GRACE + 121 * TICK_MS;
        assert_eq!(step(&mut turn, &mut info, at, at, free), Step::Continue);
        assert_eq!(
            step(&mut turn, &mut info, at, at + TICK_MS, free),
            Step::None
        );
    }

    /// The stop comes from a lock or a blocked report, the reset from the lock or the full
    /// windows; figures alone (a window at 100 %, maybe stale) are no stop.
    #[test]
    fn the_login_limit_comes_from_the_lock_or_the_report() {
        use gitoodo_core::orchestration::dispatch::usage::{Snapshot, Source, Tracker, Window};
        let now = 1_000_000;
        let provider = |percent: u8, blocked: bool, locked_until: Option<i64>| {
            let mut tracker = Tracker::default();
            tracker.record(
                Snapshot {
                    seven_day: Some(Window {
                        percent,
                        resets_at: Some(now + 400_000),
                    }),
                    ..Snapshot::default()
                },
                Source::CodexAppServer,
                now,
            );
            vec![ProviderUsage {
                subscription_ended: false,
                share: None,
                agent: AgentKind::Codex,
                ready: true,
                usage: tracker.status(now),
                blocked,
                locked_until,
                wait: None,
                login: None,
            }]
        };
        let codex = AgentKind::Codex;
        assert_eq!(
            login_limit(&provider(98, false, None), codex, now),
            (false, None)
        );
        assert_eq!(
            login_limit(&provider(100, false, None), codex, now),
            (false, None)
        );
        assert_eq!(
            login_limit(&provider(100, true, None), codex, now),
            (true, Some(now + 400_000))
        );
        assert_eq!(
            login_limit(&provider(40, true, None), codex, now),
            (true, None)
        );
        assert_eq!(
            login_limit(&provider(40, false, Some(now + 60)), codex, now),
            (true, Some(now + 60))
        );
        assert_eq!(
            login_limit(&provider(100, false, None), AgentKind::ClaudeCode, now),
            (false, None)
        );
    }

    #[test]
    fn activity_cancels_the_turn_end() {
        let (mut turn, mut info) = (Turn::default(), info(AgentKind::Codex));
        on_hook(&mut turn, &mut info, HookEvent::Stop, false, 1000);
        on_hook(&mut turn, &mut info, HookEvent::Activity, false, 2000);
        assert_eq!(
            step(&mut turn, &mut info, 0, 2000 + GRACE, Facts::default()),
            Step::None
        );
    }

    #[test]
    fn a_session_someone_talks_to_shows_as_idle_until_it_draws_again() {
        let (mut turn, mut info) = (Turn::default(), info(AgentKind::ClaudeCode));
        on_hook(&mut turn, &mut info, HookEvent::Stop, false, 1000);
        let human = Facts {
            human: true,
            ..Facts::default()
        };
        let at = 1000 + GRACE;
        assert_eq!(step(&mut turn, &mut info, 0, at, human), Step::None);
        assert!(info.idle);
        // Output right after the step is the agent's last frame, not an answer.
        step(&mut turn, &mut info, at + TICK_MS, at + TICK_MS, human);
        assert!(info.idle);
        step(
            &mut turn,
            &mut info,
            at + 3 * TICK_MS,
            at + 3 * TICK_MS,
            human,
        );
        assert!(!info.idle);
    }

    #[test]
    fn the_turn_that_delivered_ends_the_run_once() {
        let (mut turn, mut info) = (Turn::default(), info(AgentKind::ClaudeCode));
        assert_eq!(
            on_hook(&mut turn, &mut info, HookEvent::Stop, true, 1000),
            HookEffect::Finish
        );
        assert!(turn.done);
        assert_eq!(
            on_hook(&mut turn, &mut info, HookEvent::Stop, true, 2000),
            HookEffect::None
        );
        assert_eq!(
            step(&mut turn, &mut info, 0, 2000 + GRACE, Facts::default()),
            Step::None
        );
    }

    #[test]
    fn an_antigravity_worker_ends_with_the_turn_that_delivered() {
        let (mut turn, mut info) = (Turn::default(), info(AgentKind::Antigravity));
        assert_eq!(
            on_hook(&mut turn, &mut info, HookEvent::Stop, true, 1000),
            HookEffect::Finish
        );
    }

    #[test]
    fn a_limit_stop_waits_for_the_reset_and_then_continues() {
        let (mut turn, mut info) = (Turn::default(), info(AgentKind::ClaudeCode));
        on_hook(&mut turn, &mut info, HookEvent::StopFailure, false, 1000);
        assert!(info.limited);
        on_hook(&mut turn, &mut info, HookEvent::Stop, false, 1500);
        let locked = Facts {
            limit: LimitFact::Soon,
            ..Facts::default()
        };
        // At a limit that resets soon a turn end is left alone: "continue" follows at the reset.
        assert_eq!(
            step(&mut turn, &mut info, 0, 1500 + GRACE, locked),
            Step::Hold
        );
        assert!(!turn.nudged);
        let free = Facts {
            free: true,
            ..Facts::default()
        };
        assert_eq!(step(&mut turn, &mut info, 0, 90_000, free), Step::Continue);
        assert!(!info.limited);
        assert_eq!(turn.last_hook_ms, 90_000);
    }

    /// #1535: a worker reminded before its usage limit stopped it goes on after "continue" (the
    /// reset, or a switch to a free account) with its reminder anew: its first idle turn end
    /// after that is reminded, not ended as "no result" half a minute later.
    #[test]
    fn a_continue_after_the_limit_gives_the_reminder_anew() {
        let (mut turn, mut info) = (Turn::default(), info(AgentKind::ClaudeCode));
        let calm = Facts::default();
        on_hook(&mut turn, &mut info, HookEvent::Stop, false, 1000);
        assert_eq!(
            step(&mut turn, &mut info, 0, 1000 + GRACE, calm),
            Step::Nudge
        );
        on_hook(&mut turn, &mut info, HookEvent::StopFailure, false, 40_000);
        assert!(info.limited && turn.nudged);
        let free = Facts {
            free: true,
            ..Facts::default()
        };
        assert_eq!(step(&mut turn, &mut info, 0, 90_000, free), Step::Continue);
        assert!(!turn.nudged);
        on_hook(&mut turn, &mut info, HookEvent::Stop, false, 92_000);
        assert_eq!(
            step(&mut turn, &mut info, 0, 92_000 + GRACE, calm),
            Step::Nudge
        );
        on_hook(&mut turn, &mut info, HookEvent::Stop, false, 150_000);
        assert_eq!(
            step(&mut turn, &mut info, 0, 150_000 + GRACE, calm),
            Step::End(RunEnding::Idle)
        );
    }

    #[test]
    fn the_list_names_this_machines_lock_end() {
        let mut worker = info(AgentKind::ClaudeCode);
        worker.limited = true;
        let providers = vec![ProviderUsage {
            subscription_ended: false,
            share: None,
            agent: AgentKind::ClaudeCode,
            ready: true,
            usage: gitoodo_core::orchestration::dispatch::usage::Tracker::default().status(0),
            blocked: false,
            locked_until: Some(5000),
            wait: None,
            login: None,
        }];
        assert_eq!(listed(&worker, &providers, 1000).limited_until, Some(5000));
        assert_eq!(listed(&worker, &providers, 6000).limited_until, None);
        assert_eq!(
            login_limit(&providers, AgentKind::ClaudeCode, 1000),
            (true, Some(5000))
        );
        assert_eq!(
            login_limit(&providers, AgentKind::Codex, 1000),
            (false, None)
        );
    }

    /// A failed turn on a worker machine takes the main host's step: a passing service error
    /// gets "continue" after its pause (three tries, then a turn end), a refused sign-in is
    /// reported at once, a refused model is left to the main host's look at the screen.
    #[test]
    fn a_failed_turn_takes_the_main_hosts_step() {
        let mut turn = Turn::default();
        let mut worker = info(AgentKind::ClaudeCode);
        on_hook(&mut turn, &mut worker, HookEvent::StopFailure, false, 1000);
        on_failure(&mut turn, StopError::of(Some("server_error")), 1000);
        assert_eq!(turn.retry_due, Some(31_000));
        assert!(!retry_due(&mut turn, 30_999));
        assert_eq!(turn.last_hook_ms, 30_999, "the pause is no silence");
        assert!(retry_due(&mut turn, 31_000));
        assert_eq!((turn.retries, turn.retry_due), (1, None));
        for _ in 0..2 {
            on_failure(&mut turn, StopError::Transient, 40_000);
            assert!(retry_due(&mut turn, 1_000_000));
        }
        // Out of tries: a turn end without a result.
        on_failure(&mut turn, StopError::Transient, 50_000);
        assert_eq!((turn.retry_due, turn.ended_ms), (None, Some(50_000)));
        // A normal turn end gives the tries back.
        on_hook(&mut turn, &mut worker, HookEvent::Stop, false, 60_000);
        assert_eq!(turn.retries, 0);
        // A cut-off answer goes on at once.
        on_failure(&mut turn, StopError::of(Some("max_output_tokens")), 70_000);
        assert_eq!(turn.retry_due, Some(70_000));

        let mut turn = Turn::default();
        on_failure(
            &mut turn,
            StopError::of(Some("authentication_failed")),
            1000,
        );
        assert!(turn.signed_out);
        let mut turn = Turn::default();
        on_failure(&mut turn, StopError::of(Some("model_not_found")), 1000);
        assert_eq!(turn, Turn::default());
    }

    /// The status sequence of a worker machine's agent is read as on the main host: a sign-in
    /// block marks it signed out after a moment, one its worker waits for holds it a quarter
    /// hour first; a usage limit stops the run once, with its reset.
    #[test]
    fn the_status_sequence_is_read_as_on_the_main_host() {
        use gitoodo_core::agent::live::{
            limit_sequence, sign_in_wait_sequence, status_of, status_sequence,
        };
        let read = |seq: String| {
            let body = seq
                .strip_prefix("\x1b]7501;")
                .and_then(|s| s.strip_suffix("\x1b\\"))
                .unwrap()
                .to_owned();
            status_of(&[body.as_bytes()])
        };
        let mut worker = info(AgentKind::ClaudeCode);
        let plain = read(status_sequence(
            "blocked",
            Some("auth"),
            Some("login required — run /login"),
        ));
        let mut turn = Turn::default();
        assert_eq!(
            look_status(&mut turn, &mut worker, plain.as_ref(), 1000),
            None
        );
        assert!(!turn.signed_out);
        look_status(&mut turn, &mut worker, plain.as_ref(), 4000);
        assert!(turn.signed_out);

        let mut worker = info(AgentKind::OpenCode);
        let waits = read(sign_in_wait_sequence(Some("Authentication required")));
        let mut turn = Turn::default();
        look_status(&mut turn, &mut worker, waits.as_ref(), 1000);
        look_status(&mut turn, &mut worker, waits.as_ref(), 600_000);
        assert!(turn.sign_in_held && !turn.signed_out);
        assert_eq!(
            turn.last_hook_ms, 600_000,
            "waiting for a person is no silence"
        );
        look_status(
            &mut turn,
            &mut worker,
            waits.as_ref(),
            1000 + 15 * 60 * 1000,
        );
        assert!(turn.signed_out && !turn.sign_in_held);

        let mut worker = info(AgentKind::Pi);
        let limit = read(limit_sequence(
            Some("You have hit your ChatGPT usage limit (plus plan). Try again in ~12 min."),
            Some(1_796_000_000),
        ));
        let mut turn = Turn::default();
        assert_eq!(
            look_status(&mut turn, &mut worker, limit.as_ref(), 100_000),
            Some(Some(1_796_000_000))
        );
        assert!(worker.limited && turn.limit_acted);
        assert_eq!(worker.limited_until, Some(1_796_000_000));
        assert_eq!(turn.ended_ms, Some(100_000 - GRACE));
        // Taken once while it stands.
        assert_eq!(
            look_status(&mut turn, &mut worker, limit.as_ref(), 101_000),
            None
        );
        let working = read(status_sequence("working", None, None));
        look_status(&mut turn, &mut worker, working.as_ref(), 102_000);
        assert!(!turn.limit_status_noted);
    }

    #[test]
    fn tool_hooks_mark_the_turn_as_having_used_a_tool() {
        let mut turn = Turn::default();
        let mut worker = info(AgentKind::Antigravity);
        assert!(!turn.used_tool);
        on_hook(&mut turn, &mut worker, HookEvent::Activity, false, 1000);
        assert!(!turn.used_tool);
        on_hook(&mut turn, &mut worker, HookEvent::ToolStart, false, 2000);
        assert!(turn.used_tool);
    }
}
