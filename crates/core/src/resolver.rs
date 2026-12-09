//! The resolver: one automatic attempt of a coding agent to get a stuck issue (`stalled`) moving
//! again before a human is asked (`docs/orchestrator/resolver.md`).
//!
//! When the dispatcher gives up on an issue it records why ([`crate::stall`]) and asks
//! [`decide`] whether the resolver takes it. The resolver is a worker of its own kind: it starts on
//! this computer in the issue's worktree and branch, ahead of new issues in the queue, with a
//! brief that says why the autopilot gave up ([`prompt`]). It diagnoses first, then fixes the
//! blocker or the code and ends with one outcome: `gitoodo worker resolved` (the issue goes back to
//! `ready`), `gitoodo worker resolved --requeue` (the blocker passed, a worker simply goes on) or a
//! question to the human (`gitoodo ask`). A resolver run that ends any other way, and a cause no AI
//! agent can fix, end in a question the dispatcher writes ([`question`]).
//!
//! One attempt per stuck episode: the state of every issue the resolver took lives in
//! `<state dir>/resolver.json` (keyed like the leases, `<account>/<owner/repo>#n`), survives a
//! dispatcher handover and keeps a second stall after a fix from starting the resolver again
//! ([`REPEAT_WINDOW_SECS`]). The forge labels stay the truth: the issue keeps `stalled` while the
//! resolver runs, so the queue and other workers leave it alone.

use crate::agent::AgentKind;
use crate::forge_language::Locale;
use crate::question::BlockKind;
use crate::question_render::{AskOption, AskQuestion, AskSpec, render_in};
use crate::stall::{NoResultReason, Stall, StallCause};
use crate::step_status::{FaultKind, StepFault, StepStatus};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

pub const FILE_NAME: &str = "resolver.json";

/// A stall within this time after the resolver got the issue moving belongs to the same episode:
/// the human is asked instead of a second resolver run.
pub const REPEAT_WINDOW_SECS: i64 = 7 * 24 * 3600;
/// A resolver that found no place on this computer for this long hands over to the human. Not for
/// the backlog ([`Entry::backlog`]): those wait for their turn.
pub const QUEUE_TIMEOUT_SECS: i64 = 3600;
/// The backlog sweep ([`sweep`]) runs at the dispatcher's start and then this often.
pub const SWEEP_EVERY_SECS: i64 = 600;
/// The sweep takes a stall only this long after it happened: a fresh one is its own trigger's
/// (`resolver_after_stall`), which also holds the stall's notice.
pub const SWEEP_AFTER_SECS: i64 = 300;
/// Starts of one attempt: a run lost with its dispatcher (no handover) is started once more.
pub const MAX_STARTS: u32 = 2;
/// Resolver attempts in a row for new mechanical stalls (a conflict or update failure after the
/// base moved on) after the resolver got the issue moving: each is a new conflict, nothing a
/// person decides, so the resolver solves it again this often before it asks (#1564).
pub const MAX_MECHANICAL_AGAIN: u32 = 3;
/// Records older than this are dropped on the next write.
const KEEP_SECS: i64 = 60 * 24 * 3600;
/// At most this many records are kept (the newest).
const MAX_ENTRIES: usize = 500;
/// The resolver's own sentence on what it did, as kept and posted.
pub const MAX_REASON_CHARS: usize = 300;

/// Where the resolver stands with one issue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// Waits for a place on this computer; starts before any new issue.
    Queued,
    /// Its run works on the issue.
    Running,
    /// It fixed the cause and delivered: the issue went back to `ready`.
    Resolved,
    /// The blocker passed: the issue went back to `ready` for a normal worker.
    Requeued,
    /// A human was asked (by the resolver or, after it failed, by the dispatcher).
    Asked,
    /// The attempt did not happen (switched off, paused, the issue moved on).
    Skipped,
    /// A person stopped the run; the issue stays stuck.
    Stopped,
}

impl State {
    /// The resolver still owes the issue its outcome.
    #[must_use]
    pub const fn active(self) -> bool {
        matches!(self, Self::Queued | Self::Running)
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Running => "running",
            Self::Resolved => "resolved",
            Self::Requeued => "requeued",
            Self::Asked => "asked",
            Self::Skipped => "skipped",
            Self::Stopped => "stopped",
        }
    }
}

/// The resolver's record of one issue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub state: State,
    /// Why the autopilot gave up.
    pub cause: StallCause,
    /// Runs the issue got before it stalled, when counted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runs: Option<u32>,
    /// Unix seconds of the stall that started this attempt.
    pub episode: i64,
    /// Unix seconds of the last change.
    pub at: i64,
    /// Starts of the resolver run so far ([`MAX_STARTS`]).
    #[serde(default)]
    pub starts: u32,
    /// Run ID of the resolver run while it runs and after.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub run_id: String,
    /// The coding agent of the resolver run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<AgentKind>,
    /// The coding agent of the run that stalled, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stalled_agent: Option<AgentKind>,
    /// The machine the stalled run ran on (`local` or a worker machine's name).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    /// The resolver's sentence on what it did, or why the attempt ended.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// Queued by the backlog sweep ([`sweep`]) for a stall its trigger missed (from before the
    /// resolver, or while the dispatcher was down): it starts only in slots new work leaves free,
    /// oldest stall first, and waits for its turn without asking anyone.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub backlog: bool,
    /// The machine the resolver run runs (or ran) on (`local` or a worker machine's name).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ran_on: Option<String>,
    /// The machine a run of this attempt hung on: the next start goes to another one when
    /// another takes it ([`retry_after_hang`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hung_on: Option<String>,
    /// Its last run stopped at its agent's usage limit: the attempt waits until an agent has
    /// usage left, the reset of that limit when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<UsageWait>,
    /// Attempts in a row before this one that got the issue moving, each followed by a new
    /// mechanical stall ([`again_mechanical`]): a base that keeps moving brings new conflicts the
    /// resolver solves again, up to [`MAX_MECHANICAL_AGAIN`] times, before a human is asked.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub again: u32,
    /// The base's commit that already does what the issue asks, as the resolver reported it
    /// (`gitoodo worker resolved --obsolete`, #1574); the issue is closed once the forge
    /// confirms it is on the base.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub obsolete: Option<String>,
    /// Why the stalled runs ended without a pull request ([`Stall::reason`]), when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub no_result: Option<NoResultReason>,
    /// The line behind [`Self::no_result`] ([`Stall::detail`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// The person's answer "wait until it is free" ([`Way::WaitForResource`]) to this attempt's
    /// question was acted on: the issue was held once; the answer does not hold it again.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub waited: bool,
}

impl Entry {
    /// The question of this attempt offered to wait until the resource is free, and that answer
    /// was not acted on yet ([`Self::waited`]).
    #[must_use]
    pub fn may_wait(&self) -> bool {
        self.state == State::Asked
            && !self.waited
            && ways(self.no_result).contains(&Way::WaitForResource)
    }
}

const fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// An attempt that waits for usage ([`Entry::usage`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageWait {
    /// Unix seconds of the reset, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<i64>,
    /// The reset was read in the main computer's time: the worker machine's agent named no zone
    /// and the machine reported none (an older satellite, #1539).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub host_time: bool,
}

impl Entry {
    /// A new attempt for a stall of `cause` at `episode`, waiting for its place.
    #[must_use]
    pub fn queued(stall: &Stall, stalled_agent: Option<AgentKind>, now: i64) -> Self {
        Self {
            state: State::Queued,
            cause: stall.cause,
            runs: stall.runs,
            episode: stall.at,
            at: now,
            starts: 0,
            run_id: String::new(),
            agent: None,
            stalled_agent,
            host: None,
            reason: None,
            backlog: false,
            ran_on: None,
            hung_on: None,
            usage: None,
            again: 0,
            obsolete: None,
            no_result: stall.reason,
            detail: stall.detail.clone(),
            waited: false,
        }
    }

    /// The stall this attempt is about.
    #[must_use]
    pub fn stall(&self) -> Stall {
        Stall::new(self.cause, self.runs, self.episode)
            .with_reason(self.no_result, self.detail.as_deref())
    }
}

/// Resolver records by key `<account>/<owner/repo>#<number>`.
pub type Resolvers = BTreeMap<String, Entry>;

#[must_use]
pub fn path_in(state_dir: &Path) -> PathBuf {
    state_dir.join(FILE_NAME)
}

/// Reads the file; a missing or broken one knows no attempt. An attempt skipped because the issue
/// had moved on never happened, so it is no record (#1493): stuck again, the issue is the
/// resolver's once more, never the person's for an attempt nobody made. Older versions kept such
/// records; they go here.
#[must_use]
pub fn load(state_dir: &Path) -> Resolvers {
    let mut all = load_persisted(state_dir);
    all.retain(|_, e| !(e.state == State::Skipped && e.reason.as_deref() == Some(MOVED_ON)));
    all
}

/// Reads all persisted records, including legacy entries that hygiene must inspect.
#[must_use]
pub fn load_persisted(state_dir: &Path) -> Resolvers {
    std::fs::read_to_string(path_in(state_dir))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

/// The reason of an attempt skipped because the issue was no longer stuck.
pub const MOVED_ON: &str = "moved_on";

fn save(state_dir: &Path, resolvers: &Resolvers) -> std::io::Result<()> {
    std::fs::create_dir_all(state_dir)?;
    let path = path_in(state_dir);
    let tmp = path.with_extension("json.tmp");
    std::fs::write(
        &tmp,
        serde_json::to_vec_pretty(resolvers).map_err(std::io::Error::other)?,
    )?;
    std::fs::rename(&tmp, &path)
}

/// Serialises the read-change-write of the file within this process (the dispatcher and its
/// worker broker); only the dispatcher writes it.
static WRITE: Mutex<()> = Mutex::new(());

/// Changes the records under the write lock and saves them, without records older than
/// [`KEEP_SECS`] before `now` (an active one stays) and at most [`MAX_ENTRIES`], the newest kept.
///
/// # Errors
/// The file cannot be written.
pub fn update<R>(
    state_dir: &Path,
    now: i64,
    change: impl FnOnce(&mut Resolvers) -> R,
) -> std::io::Result<R> {
    let _guard = WRITE.lock().unwrap_or_else(PoisonError::into_inner);
    let mut resolvers = load(state_dir);
    let result = change(&mut resolvers);
    prune(&mut resolvers, now);
    save(state_dir, &resolvers)?;
    Ok(result)
}

fn prune(resolvers: &mut Resolvers, now: i64) {
    resolvers.retain(|_, e| e.state.active() || now - e.at <= KEEP_SECS);
    if resolvers.len() > MAX_ENTRIES {
        let mut ages: Vec<i64> = resolvers.values().map(|e| e.at).collect();
        ages.sort_unstable_by(|a, b| b.cmp(a));
        let cut = ages[MAX_ENTRIES - 1];
        resolvers.retain(|_, e| e.state.active() || e.at >= cut);
    }
}

/// What the dispatcher does with a new stall.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    /// The resolver is switched off here, or the cause is nothing a run could reach (a working
    /// copy another run holds): the issue stays stuck as before.
    Off,
    /// An attempt for this issue is already queued or running.
    Already,
    /// The resolver takes it: queue it ahead of new issues.
    Solve,
    /// No attempt: ask the human right away, saying why.
    Ask(Tried),
}

/// Whether a run of a coding agent can do something about `cause`. A sign-in only the person can
/// make is out of reach; so is a working copy held by another run (the resolver could not take it
/// either, and the cause passes by itself).
#[must_use]
pub const fn reachable(cause: StallCause) -> bool {
    !matches!(cause, StallCause::LoginPrompt | StallCause::LeaseRefused)
}

/// What [`decide`] weighs of a stall: its cause, and whether Gitoodo itself stopped the runs
/// ([`Stall::gitoodo_side`]). A bare cause is a stall without that sign.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stop {
    pub cause: StallCause,
    pub gitoodo_side: bool,
}

impl From<StallCause> for Stop {
    fn from(cause: StallCause) -> Self {
        Self {
            cause,
            gitoodo_side: false,
        }
    }
}

impl From<&Stall> for Stop {
    fn from(stall: &Stall) -> Self {
        Self {
            cause: stall.cause,
            gitoodo_side: stall.gitoodo_side(),
        }
    }
}

/// Whether the resolver takes a stall (its cause, [`Stop`]) at `now`, given its earlier record of
/// the issue and whether it is switched on for the repository (global and per-repo switch,
/// Autopilot on).
#[must_use]
pub fn decide(prior: Option<&Entry>, stop: impl Into<Stop>, enabled: bool, now: i64) -> Decision {
    let stop = stop.into();
    let cause = stop.cause;
    if !enabled || cause == StallCause::LeaseRefused {
        return Decision::Off;
    }
    if let Some(prior) = prior {
        if prior.state.active() {
            return Decision::Already;
        }
        // One attempt per episode: stuck again soon after the resolver got it moving. A new
        // mechanical stall (the base moved on and brought a new conflict) is solved again, a few
        // times in a row (#1564); so is a stop Gitoodo caused itself.
        if matches!(prior.state, State::Resolved | State::Requeued)
            && now - prior.at < REPEAT_WINDOW_SECS
            && !again_mechanical(prior, stop)
        {
            return Decision::Ask(Tried::Again);
        }
    }
    if reachable(cause) {
        Decision::Solve
    } else {
        Decision::Ask(Tried::OutOfReach)
    }
}

/// Whether a stall after `prior` got the issue moving is solved once more: a conflict, a failed
/// update or a base that kept moving is what a moving base brings again and again, not the
/// resolver's failure (#1564); a delivery Gitoodo refused for a reason the worker could fix, or a
/// restart that failed, is Gitoodo's own stop, not the issue stuck again
/// ([`Stall::gitoodo_side`]). Either only as long as fewer than [`MAX_MECHANICAL_AGAIN`] such
/// attempts ran in a row, so a stop that keeps coming back reaches the human.
#[must_use]
pub fn again_mechanical(prior: &Entry, stop: impl Into<Stop>) -> bool {
    let stop = stop.into();
    matches!(prior.state, State::Resolved | State::Requeued)
        && (mechanical(stop.cause) || stop.gitoodo_side)
        && prior.again < MAX_MECHANICAL_AGAIN
}

/// A stall a moving base causes, which the resolver can solve the same way each time.
#[must_use]
pub const fn mechanical(cause: StallCause) -> bool {
    matches!(
        cause,
        StallCause::Conflict | StallCause::UpdateFailed | StallCause::BaseMoving
    )
}

/// The count of mechanical attempts in a row ([`Entry::again`]) for a new attempt after `prior`.
#[must_use]
pub fn again_count(prior: Option<&Entry>, stop: impl Into<Stop>) -> u32 {
    match prior {
        Some(p) if again_mechanical(p, stop) => p.again + 1,
        _ => 0,
    }
}

/// What the backlog sweep does with a stuck issue whose recorded stall is `stall`, given the
/// resolver's record of the issue: `None` leaves it (a fresh stall is its trigger's; an attempt
/// for this stall exists or existed: never twice), else as with a new stall ([`decide`]).
#[must_use]
pub fn sweep(prior: Option<&Entry>, stall: &Stall, enabled: bool, now: i64) -> Option<Decision> {
    if now - stall.at < SWEEP_AFTER_SECS {
        return None;
    }
    if prior.is_some_and(|p| p.state.active() || p.episode >= stall.at) {
        return None;
    }
    match decide(prior, stall, enabled, now) {
        Decision::Off | Decision::Already => None,
        other => Some(other),
    }
}

/// Whether the resolver still takes the stuck issue, so it is nobody's to look at yet: its attempt
/// is queued or runs, or one comes without anyone doing anything (the stall's trigger, else the
/// next backlog sweep: the same rules as [`sweep`] without its grace period). `stall` is the
/// recorded stall; without one the sweep records it and takes it, unless the resolver had the
/// issue before. `enabled` as with [`decide`], and the issue free for the resolver (no `extern`,
/// no question open, no session of a person's own). Off, out of reach, asked, or its attempt for
/// this stall over: the issue needs the person.
#[must_use]
pub fn takes(prior: Option<&Entry>, stall: Option<&Stall>, enabled: bool, now: i64) -> bool {
    if prior.is_some_and(|p| p.state.active()) {
        return true;
    }
    if !enabled {
        return false;
    }
    match stall {
        Some(stall) => {
            !prior.is_some_and(|p| p.episode >= stall.at)
                && decide(prior, stall, true, now) == Decision::Solve
        }
        None => prior.is_none(),
    }
}

/// A stall that passes by itself (a working copy another run held) stays out of sight this long;
/// longer than a lease lives with its grace by default, so a stall still there after it is
/// something else and goes to the person.
pub const PASSING_SECS: i64 = 6 * 3600;

/// Whose a stuck (`stalled`) issue is on "Asked of me" (#1493): the rule the read model applies
/// ([`stuck`]); only [`Stuck::Person`] shows as stuck.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stuck {
    /// Nobody's: it moves again by itself. A working copy a run held is free once that run ends
    /// and the dispatcher puts the issue back into the queue ([`crate::stall::resolved`]); the
    /// resolver got this very stall moving and its outcome is being applied.
    Nobody,
    /// The resolver's: its attempt is queued or runs, or comes without anyone doing anything
    /// ([`takes`]).
    Resolver,
    /// The person's: the resolver tried and gave up, is switched off here, cannot reach the
    /// cause, or the issue is not its to touch.
    Person,
}

/// Whose the stuck issue is ([`Stuck`]), from the resolver's record of it (`prior`), the recorded
/// stall, whether the resolver may take it (as with [`takes`]) and `now`.
#[must_use]
pub fn stuck(prior: Option<&Entry>, stall: Option<&Stall>, enabled: bool, now: i64) -> Stuck {
    if prior.is_some_and(|p| p.state.active()) {
        return Stuck::Resolver;
    }
    if let Some(stall) = stall {
        if stall.cause == StallCause::LeaseRefused && now - stall.at < PASSING_SECS {
            return Stuck::Nobody;
        }
        // Its outcome waits for the end of its run and a poll; it is applied within the hour.
        if prior.is_some_and(|p| {
            matches!(p.state, State::Resolved | State::Requeued)
                && p.episode >= stall.at
                && now - p.at < QUEUE_TIMEOUT_SECS
        }) {
            return Stuck::Nobody;
        }
    }
    if takes(prior, stall, enabled, now) {
        Stuck::Resolver
    } else {
        Stuck::Person
    }
}

/// What the resolver did on an issue it got moving, for the issue's detail in the app (#1493).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResolverDone {
    /// The blocker had passed (a worker simply goes on), rather than fixed by the resolver.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub requeued: bool,
    /// What was stuck.
    pub cause: StallCause,
    /// Unix seconds of its outcome.
    pub at: i64,
    /// The resolver's own sentence on what it did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// What the resolver did, when its record says it got the issue moving.
#[must_use]
pub fn done_view(entry: &Entry) -> Option<ResolverDone> {
    matches!(entry.state, State::Resolved | State::Requeued).then(|| ResolverDone {
        requeued: entry.state == State::Requeued,
        cause: entry.cause,
        at: entry.at,
        reason: entry.reason.clone(),
    })
}

/// What was tried before the human is asked; worded in the question.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tried {
    /// The resolver run ended without an outcome.
    Ended(AgentKind),
    /// Pi exhausted its network retries reaching the provider.
    ProviderUnavailable,
    /// The resolver run stopped giving signs of life.
    Hung(AgentKind),
    /// The resolver run's agent hit its usage limit.
    Limit(AgentKind),
    /// The resolver run was lost twice with its dispatcher.
    Interrupted,
    /// No place on this computer within [`QUEUE_TIMEOUT_SECS`].
    NoSlot,
    /// No run: the cause is outside an AI agent's reach.
    OutOfReach,
    /// The resolver got it moving once already in this episode, and it stuck again.
    Again,
    /// No run: the resolver is switched off where the stuck work lives. Only a care-order pull
    /// request is asked about then (it carries no `stalled` label a person would see).
    Off,
}

impl Tried {
    /// What the record says while the question about it goes out.
    #[must_use]
    pub const fn reason(self) -> &'static str {
        match self {
            Self::Ended(_) => "its run ended without an outcome",
            Self::Hung(_) => "its run hung",
            Self::ProviderUnavailable => "its model provider was unreachable",
            Self::Limit(_) => "its agent hit its usage limit",
            Self::Interrupted => "its run was lost twice",
            Self::NoSlot => "no free slot within an hour",
            Self::OutOfReach => "the cause is out of an agent's reach",
            Self::Again => "stuck again after the resolver's attempt",
            Self::Off => "the resolver is switched off",
        }
    }
}

/// The record's reason when the question could not go out on the forge.
pub const POST_FAILED: &str = "the question could not be posted";
/// Failed attempts in a row (within [`FAULT_WINDOW_SECS`]) from which the resolver counts as
/// disturbed on the status page.
pub const FAULT_STREAK: u32 = 3;
/// Give a restarting provider one minute before the bounded second resolver attempt.
pub const PROVIDER_RETRY_SECS: i64 = 60;

/// A queued retry retains its delay across a dispatcher restart.
#[must_use]
pub fn waiting_for_provider(entry: &Entry, now: i64) -> bool {
    entry.state == State::Queued
        && entry.reason.as_deref() == Some(Tried::ProviderUnavailable.reason())
        && now.saturating_sub(entry.at) < PROVIDER_RETRY_SECS
}

/// Only failures this recent count towards [`FAULT_STREAK`].
pub const FAULT_WINDOW_SECS: i64 = 24 * 3600;

/// Whether `entry` is an attempt that failed on the resolver's side: its run ended, hung or was
/// lost, or its question could not be posted. A usage limit, a missing slot, a person's stop or
/// a cause out of reach is no fault of the resolver.
fn failed(entry: &Entry) -> bool {
    entry.state == State::Asked
        && entry.reason.as_deref().is_some_and(|r| {
            r == POST_FAILED
                || [
                    Tried::Ended(AgentKind::ClaudeCode),
                    Tried::Hung(AgentKind::ClaudeCode),
                    Tried::Interrupted,
                ]
                .iter()
                .any(|t| t.reason() == r)
        })
}

/// The cause code of the resolver's fault on the status page: its attempts fail in a row.
pub const FAULT_DETAIL: &str = "attempts";

/// The resolver's line on the status page, in the shape every step has: on (`enabled`, the
/// global switch), the attempt running longest (`current`), the latest finished one, the
/// attempts waiting for a place (`held` while the disk guard holds them), and a fault from
/// [`FAULT_STREAK`] attempts in a row that failed on the resolver's side.
#[must_use]
pub fn status(
    resolvers: &Resolvers,
    enabled: bool,
    held: bool,
    now: i64,
    resolver_on: impl Fn(&str) -> bool,
) -> StepStatus {
    let mut running: Vec<(&String, &Entry)> = resolvers
        .iter()
        .filter(|(_, e)| e.state == State::Running)
        .collect();
    running.sort_by_key(|(_, e)| e.at);
    let mut finished: Vec<(&String, &Entry)> = resolvers
        .iter()
        .filter(|(_, e)| !e.state.active() && e.state != State::Skipped)
        .collect();
    finished.sort_by_key(|(_, e)| std::cmp::Reverse(e.at));
    let streak: Vec<&Entry> = finished
        .iter()
        .filter(|(key, _)| resolver_on(key))
        .map(|(_, e)| *e)
        .take_while(|e| now - e.at <= FAULT_WINDOW_SECS && failed(e))
        .collect();
    let fault = (enabled && streak.len() >= FAULT_STREAK as usize).then(|| StepFault {
        kind: FaultKind::Failing,
        detail: FAULT_DETAIL.to_owned(),
        since: streak.last().map_or(now, |e| e.at),
    });
    let waiting = u32::try_from(
        resolvers
            .values()
            .filter(|e| e.state == State::Queued)
            .count(),
    )
    .unwrap_or(u32::MAX);
    StepStatus {
        on: enabled,
        last_issue: finished.first().map(|(k, _)| (*k).clone()),
        last_at: finished.first().map(|(_, e)| e.at),
        waiting,
        fault,
        current: running.first().map(|(k, _)| (*k).clone()),
        current_host: running.first().and_then(|(_, e)| e.ran_on.clone()),
        current_since: running.first().map(|(_, e)| e.at),
        held: held && waiting > 0,
        system: None,
        triage: None,
    }
}

/// Name of the agent for people.
#[must_use]
pub const fn agent_name(agent: AgentKind) -> &'static str {
    crate::agent::acp::profile::display_name(agent)
}

/// Whether `run_id` is the resolver run of `key`.
#[must_use]
pub fn is_resolver_run(resolvers: &Resolvers, key: &str, run_id: &str) -> bool {
    !run_id.is_empty()
        && resolvers
            .get(key)
            .is_some_and(|e| e.state == State::Running && e.run_id == run_id)
}

/// The outcome a resolver run reports itself (`gitoodo worker resolved`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// It fixed the cause and delivered the work.
    Resolved,
    /// The blocker is gone; a normal worker goes on.
    Requeued,
    /// The base already does what the issue asks, in this commit (#1574): once the forge
    /// confirms the commit is on the base, the issue is closed with a note naming it.
    Obsolete(String),
}

impl Outcome {
    /// The outcome a resolver run reported (`gitoodo worker resolved`): `obsolete` with the
    /// base's commit, else `requeue` or resolved.
    ///
    /// # Errors
    /// `obsolete` is no commit id, or comes with `requeue`.
    pub fn reported(requeue: bool, obsolete: Option<&str>) -> Result<Self, String> {
        match (obsolete, requeue) {
            (Some(_), true) => Err("--obsolete and --requeue exclude each other".to_owned()),
            (Some(commit), false) => commit_id(commit).map(Self::Obsolete).ok_or_else(|| {
                format!("--obsolete wants the base's commit id (hex), not `{commit}`")
            }),
            (None, true) => Ok(Self::Requeued),
            (None, false) => Ok(Self::Resolved),
        }
    }
}

/// The commit a resolver names with `--obsolete`, checked to be a plain commit id (7 to 64 hex
/// digits, lower-cased); `None` for anything else.
#[must_use]
pub fn commit_id(text: &str) -> Option<String> {
    let id = text.trim().to_ascii_lowercase();
    ((7..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_hexdigit())).then_some(id)
}

/// The resolver's `reason`, one line, credentials scrubbed, at most [`MAX_REASON_CHARS`].
#[must_use]
pub fn clean_reason(reason: &str) -> String {
    let one: String = crate::stall_solve::clean(reason)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if one.chars().count() <= MAX_REASON_CHARS {
        return one;
    }
    let cut: String = one.chars().take(MAX_REASON_CHARS - 1).collect();
    format!("{}…", cut.trim_end())
}

/// After the run `run_id` of `entry` hung (no output and no change in its working copy for the
/// hang timeout, the watchdog of every run): `true` when the attempt starts once more, queued
/// again with the machine it hung on to be avoided; `false` once its starts are used up (then
/// the human is asked) or when `run_id` is no longer its run.
pub fn retry_after_hang(entry: &mut Entry, run_id: &str, now: i64) -> bool {
    if entry.state != State::Running || entry.run_id != run_id || entry.starts >= MAX_STARTS {
        return false;
    }
    entry.state = State::Queued;
    entry.hung_on = entry.ran_on.take();
    entry.run_id.clear();
    entry.at = now;
    true
}

/// Whether a pull request last updated at `updated` changed after the run that started at
/// `started_ms` (unix milliseconds) began (#1563). A forge that reports no update time is taken
/// at its word as before; a few seconds of clock skew between forge and dispatcher count as
/// before the start, never as a delivery.
#[must_use]
pub fn updated_since(updated: Option<time::OffsetDateTime>, started_ms: i64) -> bool {
    let Some(updated) = updated else {
        return true;
    };
    let updated_ms = i64::try_from(updated.unix_timestamp_nanos() / 1_000_000).unwrap_or(i64::MAX);
    updated_ms > started_ms.saturating_add(UPDATE_SKEW_MS)
}

/// Clock skew between the forge and this computer that [`updated_since`] allows for.
const UPDATE_SKEW_MS: i64 = 5_000;

/// A resolver run that ended (without an outcome) this soon after its start did no work: a
/// start failure on that machine (the agent did not run, its command was refused), not a failed
/// attempt. It starts once more like a hung one ([`retry_after_hang`]), another machine first,
/// before a human is asked (#1563).
pub const QUICK_END_MS: i64 = 120_000;

/// Whether a resolver run that started at `started_ms` and ended at `now_ms` without an outcome
/// ended so soon that it did no work ([`QUICK_END_MS`]).
#[must_use]
pub const fn quick_end(started_ms: i64, now_ms: i64) -> bool {
    started_ms > 0 && now_ms.saturating_sub(started_ms) < QUICK_END_MS
}

/// Puts the attempt whose run `run_id` sat at a sign-in or start confirmation on `host` back into
/// the queue (#1562): that run never began, so it costs no start, and the next start goes to
/// another machine first. Blocked on the same machine again (no other took it), the start counts,
/// and after [`MAX_STARTS`] the attempt ends (`false`): a machine that stays signed out never
/// holds it in a loop. `false` too when `entry` is not that running attempt.
pub fn requeue_blocked(entry: &mut Entry, run_id: &str, host: &str, now: i64) -> bool {
    if entry.state != State::Running || entry.run_id != run_id {
        return false;
    }
    let again = entry.hung_on.as_deref() == Some(host);
    if again && entry.starts >= MAX_STARTS {
        return false;
    }
    entry.state = State::Queued;
    if !again {
        entry.starts = entry.starts.saturating_sub(1);
    }
    entry.hung_on = Some(host.to_owned());
    entry.ran_on = None;
    entry.run_id.clear();
    entry.at = now;
    true
}

/// Records the outcome the resolver run `run_id` of `key` reports. Refused when `key` has no
/// running resolver with that run.
///
/// # Errors
/// Not a resolver run, or the file cannot be written.
pub fn report(
    state_dir: &Path,
    key: &str,
    run_id: &str,
    outcome: Outcome,
    reason: &str,
    now: i64,
) -> Result<(), String> {
    let reason = clean_reason(reason);
    if reason.is_empty() {
        return Err("--reason is empty: say in one sentence what you fixed".into());
    }
    update(state_dir, now, |resolvers| {
        if !is_resolver_run(resolvers, key, run_id) {
            return Err(
                "this is no resolver run: `gitoodo worker resolved` ends a resolver's attempt only"
                    .to_owned(),
            );
        }
        if let Some(entry) = resolvers.get_mut(key) {
            entry.state = match outcome {
                Outcome::Resolved | Outcome::Obsolete(_) => State::Resolved,
                Outcome::Requeued => State::Requeued,
            };
            entry.obsolete = match outcome {
                Outcome::Obsolete(commit) => Some(commit),
                _ => None,
            };
            entry.reason = Some(reason);
            entry.at = now;
        }
        Ok(())
    })
    .map_err(|e| e.to_string())?
}

/// What the read model shows of an attempt in progress, on the stuck row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResolverView {
    /// `queued` or `running`.
    pub state: State,
    /// Queued by the backlog sweep: waits for a slot new work leaves free.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub backlog: bool,
    /// Unix seconds since it is in this state.
    pub since: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<AgentKind>,
    /// Not queued yet: the stall's trigger or the next backlog sweep queues it ([`takes`]).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pending: bool,
    /// Waits for usage: its last run stopped at its agent's limit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<UsageWait>,
}

/// The view of `entry` while the resolver still owes the issue its outcome.
#[must_use]
pub fn view(entry: &Entry) -> Option<ResolverView> {
    entry.state.active().then_some(ResolverView {
        state: entry.state,
        backlog: entry.backlog,
        since: entry.at,
        agent: entry.agent,
        pending: false,
        usage: entry.usage.filter(|_| entry.state == State::Queued),
    })
}

/// The view of a stuck issue the resolver takes ([`takes`]) before its attempt is queued: it
/// waits like a backlog attempt, since the stall at `since`.
#[must_use]
pub const fn pending_view(since: i64) -> ResolverView {
    ResolverView {
        state: State::Queued,
        backlog: true,
        since,
        agent: None,
        pending: true,
        usage: None,
    }
}

/// What the resolver's brief is built from. Deliberately without any token or URL credentials.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ResolverFacts {
    pub number: u64,
    /// `owner/name`.
    pub repo: String,
    pub title: String,
    pub branch: String,
    pub base: String,
    pub stall: Option<Stall>,
    /// The machine the stalled run ran on, for people (`this computer` or its name).
    pub host: Option<String>,
    pub stalled_agent: Option<AgentKind>,
    /// The end of the last worker run's screen (plain text).
    pub tail: String,
    /// Files of the branch that conflict with the base.
    pub conflicts: Vec<String>,
    /// The run goes to a worker machine: it records no dependency there (`gitoodo worker
    /// blocked` is refused), it asks instead, and `gitoodo trace` shows only that machine's log.
    pub remote: bool,
}

/// How the resolver reports a wait for other issues: recorded through the dispatcher on its
/// computer, a question naming them on a worker machine.
const fn wait_command(remote: bool) -> &'static str {
    if remote {
        "a question (`gitoodo ask`) that names #N"
    } else {
        "`gitoodo worker blocked --on #N`"
    }
}

/// What the resolver may do per cause, the first thing to look at; `{wait}` stands for
/// [`wait_command`], `{trace}` for where the issue's log is.
fn approach(cause: Option<StallCause>, remote: bool) -> String {
    let trace = if remote {
        "and this machine's log of the issue: `gitoodo trace <owner/repo>#<number>` shows the \
         runs here and how they ended (the dispatcher's own log stays on its computer)"
    } else {
        "and the dispatcher's log of the issue: `gitoodo trace <owner/repo>#<number>` shows its \
         runs, their ends and why the autopilot stopped"
    };
    approach_text(cause)
        .replace("{wait}", wait_command(remote))
        .replace("{trace}", trace)
}

fn approach_text(cause: Option<StallCause>) -> &'static str {
    match cause {
        Some(StallCause::Hung) => {
            "The worker hung: look at the screen above for where it stopped (a command that \
             never returned, a watcher, an interactive prompt, a test that waits forever). Avoid \
             that step or bound it with a timeout, finish the work and deliver it."
        }
        Some(StallCause::NoResult) => {
            "The runs ended without a pull request: check whether the task is clear and small \
             enough for one run, what the branch already holds and what kept the workers from \
             delivering (an agent that exits right after its start, work left running in the \
             background, a dependency the worker named but never reported). Finish the work on \
             this branch and deliver it; if the task itself is unclear or its scope needs a \
             decision, ask."
        }
        Some(StallCause::ChecksFailing) => {
            "The checks of the pull request kept failing: read the failed checks in \
             `gitoodo worker context` (`failed_checks`) and reproduce them locally. If they fail \
             the same way on `origin/<base>` itself, the base is red: nothing on this branch can \
             fix that, ask. Otherwise fix the cause on this branch (not the checks), run them \
             again and deliver."
        }
        Some(StallCause::MergeFailed) => {
            "The merge was refused: find out why (open dependencies, branch protection, a \
             required review, a merge style the repository forbids, a failing required check). \
             A refusal for open dependencies (HTTP 412) is a wait, not a fault: report it with \
             {wait} for each open one. Fix what the branch can fix; \
             merge rights (HTTP 405), a review, a protection rule, a release step or a \
             repository setting only a human can change is a question."
        }
        Some(StallCause::Conflict | StallCause::UpdateFailed | StallCause::BaseMoving) => {
            "The branch does not go onto its base. First check whether `origin/<base>` already \
             does what this issue asks (`git log` and `git diff` of the touched files against \
             the issue's acceptance criteria): then do not redo the work but end with \
             `gitoodo worker resolved --obsolete <sha> --reason \"obsolete: <base> already does \
             this in <sha>: <one line why>\"` (`<sha>` the base's commit that does it; Gitoodo \
             checks it is on the base and closes the issue). Otherwise bring the branch up to date: rebase it onto \
             `origin/<base>` (merge `origin/<base>` in only where the repository's history is \
             made of merge commits), resolve every conflict keeping both intents (in a \
             changelog or a list keep both entries), run the tests and deliver with `gitoodo \
             worker pr` or `gitoodo worker push`: they replace your rebased branch on the forge \
             safely, as long as nobody else pushed to it. Never merge the branch's pre-rebase \
             state back in. A conflict is mechanical and yours to resolve; ask only when the two \
             sides want different behaviour, and then the question names every conflicting file \
             and, per file, what each side wants and why it matters. When another open issue \
             must land first, say so with the matching outcome below."
        }
        Some(StallCause::ChecksMissing) => {
            "A check the branch rule requires never reported anything for the pull request's \
             head, and nothing else ran: CI skipped it (a job whose condition was false) or never \
             started for that push. Compare the required checks with what the head reported \
             (`gitoodo worker context`). A new push of the branch starts CI again: bring the \
             branch up to date with `origin/<base>` (rebase it; merge `origin/<base>` in only \
             where the repository's history is made of merge commits), run the tests and deliver \
             with `gitoodo worker push`; when it is up to date already, deliver it with a fresh \
             commit that fixes something real if there is anything, else an empty one \
             (`git commit --allow-empty`). Never weaken the CI configuration or the checks to get \
             past them. When the workflow can never report that check for this branch (its \
             name or its conditions do not fit the branch rule), only a person can change that \
             setting: ask, naming the check."
        }
        Some(StallCause::TrustPrompt) => {
            "The agent sat at a start confirmation and never began: nothing in the code is \
             wrong. Check that the branch is in order and hand the issue back with \
             `gitoodo worker resolved --requeue`."
        }
        Some(StallCause::Unknown) => {
            "Nobody recorded why it is stuck: work out the cause yourself first. Read the issue \
             and its comments, the branch's commits against `origin/<base>`, any open pull \
             request with its state, mergeability and checks (`gitoodo worker context`), what \
             this worktree holds, {trace}. \
             Then act as for that cause: finish and deliver, bring the branch onto its base, \
             report a wait with {wait}, hand it back with \
             `gitoodo worker resolved --requeue` when nothing is wrong any more, or ask what \
             only a human can decide."
        }
        Some(StallCause::LoginPrompt | StallCause::LeaseRefused) | None => {
            "Look at the issue, its comments, its branch and any open pull request to find out \
             what holds it up, then fix that. A dependency the forge records, a human's answer \
             such as \"defer until #N\" or a worker's note that another issue must land first \
             is a wait: report it with {wait}."
        }
    }
}

/// The resolver's opening message: who it is and its one attempt, why the autopilot gave up with
/// what Gitoodo saw, how to diagnose and fix, and the outcomes it must end with, followed by the
/// worker brief (`brief`, the same the issue's workers get: language rule, issue, trusted
/// comments). Redacted and capped like the manual session's message.
#[must_use]
pub fn prompt(facts: &ResolverFacts, brief: &str) -> String {
    use crate::stall_solve::{MAX_PROMPT_CHARS, cause_text, clean, head, tail_of};
    let mut out = format!(
        "You are Gitoodo's resolver for issue #{number} of {repo} ({title}). Gitoodo's autopilot \
         gave up on this issue (it is stuck); you get exactly one attempt to get it moving again \
         before a human is asked. Your branch is `{branch}` (cut from `{base}`) and you are in \
         its worktree: it holds what the earlier workers committed.\n",
        number = facts.number,
        repo = facts.repo,
        title = facts.title.trim(),
        branch = facts.branch,
        base = facts.base,
    );
    out.push_str(&format!(
        "\n## Why the autopilot gave up\n{}\n",
        cause_text(facts.stall.as_ref())
    ));
    let mut seen = Vec::new();
    if let Some(agent) = facts.stalled_agent {
        seen.push(format!("agent {}", agent_name(agent)));
    }
    if let Some(host) = &facts.host {
        seen.push(format!("machine {host}"));
    }
    if !seen.is_empty() {
        out.push_str(&format!("The last run: {}.\n", seen.join(", ")));
    }
    if !facts.conflicts.is_empty() {
        let files: Vec<&str> = facts
            .conflicts
            .iter()
            .take(30)
            .map(String::as_str)
            .collect();
        out.push_str(&format!(
            "Files that conflict with `{}`: {}\n",
            facts.base,
            files.join(", ")
        ));
    }
    let screen = tail_of(&facts.tail);
    let steps = format!(
        "\n## How to go on\n\
         1. Diagnose first: run `gitoodo worker context`, look at the branch's commits against \
         `origin/{base}`, any open pull request and its checks, and the screen above. Name the \
         cause before you change anything.\n\
         2. Then fix what holds the issue up. {approach} Work like the issue's workers: commit \
         on this branch, deliver with `gitoodo worker pr` (opens or updates the pull request; \
         the repository's merge style applies when Gitoodo merges) or `gitoodo worker push`. \
         You have no forge credentials: never run `git push` or call the forge yourself, and \
         never change the issue's labels. {replace} Do not split the issue or propose \
         follow-ups.\n\
         3. End with exactly one outcome:\n\
         - `gitoodo worker resolved --reason \"<one sentence: the cause and what you fixed>\"` \
         once the fix is delivered;\n\
         - `gitoodo worker resolved --requeue --reason \"<why>\"` when the blocker is gone and a \
         normal worker can simply go on;\n\
         - `gitoodo ask` when only a human can decide or act (a review, a setting, access, an \
         unclear task): the question names the cause, what you tried, two or three ways on with \
         their consequences and your recommendation;\n\
         - {blocked} when other issues must land first.\n\
         A resolver run that ends without one of these hands the issue to a human with a \
         question. Never end your turn without one.\n",
        base = facts.base,
        approach = approach(facts.stall.as_ref().map(|s| s.cause), facts.remote),
        replace = crate::orchestration::brief::REPLACE_RULE,
        blocked = if facts.remote {
            "`gitoodo ask`, naming the issues and why (on this worker machine Gitoodo records no \
             dependency itself; the person does)"
        } else {
            "`gitoodo worker blocked --on #N --reason \"why\"`"
        },
    );
    let brief = format!("\n## The issue as its workers get it\n{}\n", brief.trim());
    // Over the limit, the screen's end gives way first (its newest lines stay), then the end of
    // the brief, where its oldest discussion sits: the steps and the resolved answer at the
    // brief's top stay whole.
    let max = MAX_PROMPT_CHARS + 6_000;
    let fixed =
        clean(&out).chars().count() + clean(&steps).chars().count() + clean(&brief).chars().count();
    let room = max.saturating_sub(fixed + 60);
    let count = screen.chars().count();
    let screen: String = screen.chars().skip(count.saturating_sub(room)).collect();
    if !screen.trim().is_empty() {
        out.push_str(&format!(
            "\nThe end of the last worker run's screen:\n```\n{}\n```\n",
            screen.trim_start()
        ));
    }
    out.push_str(&steps);
    let joined = clean(&(out + &brief));
    if joined.chars().count() <= max {
        return joined.trim().to_owned();
    }
    head(&joined, max)
}

/// What the dispatcher's question after a failed or skipped attempt is built from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AskFacts {
    pub number: u64,
    /// Unix seconds of the stall, part of the block id.
    pub episode: i64,
    /// Login of the human to address (the repo's routing readdresses it when posting).
    pub to: String,
    pub cause: StallCause,
    pub tried: Tried,
    pub branch: String,
    pub base: String,
    /// The files that conflict between the branch and its base as they are on the forge now,
    /// with what each side last did to them (#1575); empty when nothing conflicts or the cause
    /// is no conflict, `None` when they could not be determined (the question says so).
    pub conflicts: Option<Vec<crate::stall_solve::ConflictSide>>,
    /// Runs the issue got before it stalled, when counted: the question names the real number.
    pub runs: Option<u32>,
    /// Why the runs ended without a pull request ([`Stall::reason`]): the diagnosis, and which
    /// further ways on fit.
    pub no_result: Option<NoResultReason>,
    /// The line behind it ([`Stall::detail`]).
    pub detail: Option<String>,
}

/// How many conflicting files the question names one by one (#1575).
pub const QUESTION_CONFLICTS: usize = 8;

/// The question's line on the conflicting files (#1575): each with what the base and the branch
/// last did to it, at most [`QUESTION_CONFLICTS`] and how many more; `None` without conflicts.
fn conflict_line(texts: &Texts, facts: &AskFacts) -> Option<String> {
    let Some(conflicts) = &facts.conflicts else {
        return Some(texts.conflicts_unknown.to_owned());
    };
    if conflicts.is_empty() {
        return None;
    }
    let mut files: Vec<String> = conflicts
        .iter()
        .take(QUESTION_CONFLICTS)
        .map(|c| {
            texts
                .conflict_file
                .replace("{file}", &c.file)
                .replace("{base}", &facts.base)
                .replace("{base_change}", &c.base)
                .replace("{branch_change}", &c.branch)
        })
        .collect();
    let more = conflicts.len().saturating_sub(QUESTION_CONFLICTS);
    if more > 0 {
        files.push(texts.conflict_more.replace("{n}", &more.to_string()));
    }
    Some(texts.conflicts.replace("{files}", &files.join("; ")))
}

/// The block id of the question about episode `episode` of issue `number`.
#[must_use]
pub fn question_id(number: u64, episode: i64) -> String {
    format!("resolver-{number}-{episode}")
}

/// The question to the human after a failed or skipped attempt, in question format v2
/// (`docs/question-format.md`), its human-read text in `locale`: the cause, what was tried, the
/// branch, and how to go on ([`ways`], the one the diagnosis calls for recommended).
///
/// # Errors
/// The spec breaks the format (never for valid facts).
pub fn question(facts: &AskFacts, locale: Locale) -> Result<String, String> {
    let texts = texts(locale);
    let fill = |text: &str| {
        text.replace("{branch}", &facts.branch)
            .replace("{base}", &facts.base)
    };
    let cause = cause_line(texts, facts.cause, facts.runs);
    let intro = if facts.tried == Tried::OutOfReach {
        texts.intro_skipped
    } else {
        texts.intro
    };
    let reason = facts
        .no_result
        .filter(|_| facts.cause == StallCause::NoResult);
    let mut intro = intro.replace("{cause}", &cause);
    if let Some(reason) = reason {
        intro.push(' ');
        intro.push_str(&diagnosis(texts, reason, facts.detail.as_deref()));
    }
    let tried = match facts.tried {
        Tried::Ended(agent) => texts.tried_ended.replace("{agent}", agent_name(agent)),
        Tried::ProviderUnavailable => texts.provider_unavailable.to_owned(),
        Tried::Hung(agent) => texts.tried_hung.replace("{agent}", agent_name(agent)),
        Tried::Limit(agent) => texts.tried_limit.replace("{agent}", agent_name(agent)),
        Tried::Interrupted => texts.tried_interrupted.to_owned(),
        Tried::NoSlot => texts.tried_no_slot.to_owned(),
        Tried::OutOfReach => texts.tried_out_of_reach.to_owned(),
        Tried::Again => texts.tried_again.to_owned(),
        Tried::Off => texts.tried_off.to_owned(),
    };
    let spec = AskSpec {
        id: question_id(facts.number, facts.episode),
        to: facts.to.clone(),
        name: None,
        // The format allows three context lines: the conflicting files go with the branch's.
        context: vec![
            intro,
            tried,
            conflict_line(texts, facts).map_or_else(
                || fill(texts.branch),
                |files| format!("{} {files}", fill(texts.branch)),
            ),
        ],
        deadline: None,
        questions: vec![AskQuestion {
            text: texts.ask.to_owned(),
            kind: "single".to_owned(),
            options: ways(reason)
                .iter()
                .map(|way| way_option(texts, *way, &fill))
                .collect(),
            recommendation: Some(way_key(reason, recommended_way(reason)).to_owned()),
        }],
    };
    render_in(&spec, BlockKind::Worker, locale)
}

/// One way on the resolver's question offers, in the order of its options (a, b, …).
/// [`Way::as_str`] is its stable name: the answer to a question maps back to it with
/// [`way_answered`], so a later change can act on a chosen way instead of handing its words to
/// the next worker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    /// Go on with the work on the branch.
    Continue,
    /// Start over from the base.
    Restart,
    /// Accept the run's report and close the issue (the run changed nothing).
    Close,
    /// Wait until what the worker waited for is free (it was ended while it waited, or its waits
    /// ran out). The dispatcher holds the issue off every machine as for `gitoodo worker needs
    /// --resource` ([`crate::resource_wait`]): it waits outside a run, without a slot, and a
    /// worker goes on from the branch once the pause is over.
    WaitForResource,
}

impl Way {
    /// The stable name of the way, for logs and the code that acts on an answer.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Continue => "continue",
            Self::Restart => "restart",
            Self::Close => "close",
            Self::WaitForResource => "wait_for_resource",
        }
    }
}

/// The option keys of the question, in order.
const WAY_KEYS: [&str; 4] = ["a", "b", "c", "d"];

/// The ways the question offers: go on with the branch or start over, and where the stop calls
/// for it, accept the run's report and close (it changed nothing) or wait until what it waited
/// for is free (it was ended while it waited, or its waits for a busy resource ran out).
#[must_use]
pub fn ways(reason: Option<NoResultReason>) -> Vec<Way> {
    let mut ways = vec![Way::Continue, Way::Restart];
    match reason {
        Some(NoResultReason::NoChange) => ways.push(Way::Close),
        Some(NoResultReason::WaitKilled | NoResultReason::WaitLimit) => {
            ways.push(Way::WaitForResource);
        }
        _ => {}
    }
    ways
}

/// The way the question recommends: the one the diagnosis calls for (close after a run that
/// changed nothing, wait after one ended while it waited), else going on with the branch.
#[must_use]
pub const fn recommended_way(reason: Option<NoResultReason>) -> Way {
    match reason {
        Some(NoResultReason::NoChange) => Way::Close,
        Some(NoResultReason::WaitKilled) => Way::WaitForResource,
        _ => Way::Continue,
    }
}

/// The option key of `way` in the question asked for `reason` ("a" when it is not offered).
fn way_key(reason: Option<NoResultReason>, way: Way) -> &'static str {
    ways(reason)
        .iter()
        .position(|w| *w == way)
        .and_then(|i| WAY_KEYS.get(i))
        .copied()
        .unwrap_or("a")
}

/// The way an answer chose: `key` is the option key of the answer (`a`, `b`, …) to the question
/// asked for a stop with `reason` ([`Entry::no_result`]); `None` for a key the question did not
/// offer.
#[must_use]
pub fn way_answered(reason: Option<NoResultReason>, key: &str) -> Option<Way> {
    let index = WAY_KEYS
        .iter()
        .position(|k| k.eq_ignore_ascii_case(key.trim()))?;
    ways(reason).get(index).copied()
}

/// The way a trusted person chose on the question of `entry`'s attempt on issue `number`, read
/// from the issue's `comments`: the latest answer by hand after the question (`trusted` gets the
/// login; Gitoodo's own comments never count). `None` without a question or an answer.
#[must_use]
pub fn answered_way(
    comments: &[crate::model::Comment],
    number: u64,
    entry: &Entry,
    trusted: &dyn Fn(&str) -> bool,
) -> Option<Way> {
    use crate::answer::{Answer, parse_marker_answer, parse_plain_answer};
    let id = question_id(number, entry.episode);
    let (at, block) = comments.iter().enumerate().find_map(|(at, c)| {
        crate::question::parse_questions(&c.body)
            .into_iter()
            .find(|b| b.id == id)
            .map(|b| (at, b))
    })?;
    comments[at + 1..].iter().rev().find_map(|c| {
        if !trusted(&c.author) || crate::authorship::is_automated(&c.body) {
            return None;
        }
        let answers = match parse_marker_answer(&c.body) {
            Some((answered, answers)) if answered == id => answers,
            Some(_) => return None,
            None => parse_plain_answer(&c.body, &block)?,
        };
        answers.into_iter().find_map(|a| match a {
            Answer::Choice { number: 1, keys } => keys
                .first()
                .and_then(|key| way_answered(entry.no_result, key)),
            _ => None,
        })
    })
}

/// The option for `way`, in the question's language.
fn way_option(texts: &Texts, way: Way, fill: &dyn Fn(&str) -> String) -> AskOption {
    let (label, then) = match way {
        Way::Continue => (texts.continue_label.to_owned(), fill(texts.continue_then)),
        Way::Restart => (fill(texts.restart_label), fill(texts.restart_then)),
        Way::Close => (texts.close_label.to_owned(), texts.close_then.to_owned()),
        Way::WaitForResource => (texts.wait_label.to_owned(), texts.wait_then.to_owned()),
    };
    AskOption {
        label,
        consequence: Some(then),
    }
}

/// What runs without a result ended with, in one sentence for the question: the classified
/// reason and, quoted, the line behind it. The worker's words cannot open or close a block: the
/// comment markers in them are taken apart.
fn diagnosis(texts: &Texts, reason: NoResultReason, detail: Option<&str>) -> String {
    let words = match reason {
        NoResultReason::DeliveryRefused => texts.why_delivery_refused,
        NoResultReason::StartFailed => texts.why_start_failed,
        NoResultReason::WaitKilled => texts.why_wait_killed,
        NoResultReason::AskedInText => texts.why_asked_in_text,
        NoResultReason::NoChange => texts.why_no_change,
        NoResultReason::Undelivered => texts.why_undelivered,
        NoResultReason::WaitLimit => texts.why_wait_limit,
    };
    let detail = detail
        .and_then(crate::stall::detail_line)
        .map(|d| d.replace("<!--", "< !--").replace("-->", "-- >"));
    match detail {
        Some(detail) => texts
            .diagnosis_detail
            .replace("{reason}", words)
            .replace("{detail}", &detail),
        None => texts.diagnosis.replace("{reason}", words),
    }
}

/// The cause in words; for runs without a result with their real number, never "every run"
/// when there was one.
fn cause_line(texts: &Texts, cause: StallCause, runs: Option<u32>) -> String {
    match (cause, runs) {
        (StallCause::NoResult, Some(1)) => texts.cause_no_result_one.to_owned(),
        (StallCause::NoResult, Some(n)) if n > 1 => {
            texts.cause_no_result_runs.replace("{n}", &n.to_string())
        }
        _ => cause_words(texts, cause).to_owned(),
    }
}

/// The mark that makes the note of one resolver run findable on the issue (#1493), so a second
/// apply of the same outcome edits that note instead of adding one.
#[must_use]
pub fn note_marker(entry: &Entry) -> String {
    let run = if entry.run_id.is_empty() {
        format!("e{}", entry.episode)
    } else {
        entry.run_id.clone()
    };
    format!("<!-- gitoodo:resolver run={run} -->")
}

/// Whether `body` is a resolver's note on an issue ([`note_marker`]).
#[must_use]
pub fn is_note(body: &str) -> bool {
    body.contains("<!-- gitoodo:resolver run=")
}

/// The note on the issue when the resolver got it moving (#1493): one collapsed line in the
/// thread, unfolded what was stuck, what the resolver did and the result (with `pull`, the
/// issue's open pull request, when there is one), and its [`note_marker`].
#[must_use]
pub fn note(locale: Locale, entry: &Entry, pull: Option<&str>) -> String {
    note_ending(locale, entry, pull, &NoteEnd::Ready)
}

/// How the issue leaves the resolver, for its note (#1574).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoteEnd {
    /// Back into the queue (`stalled -> ready`).
    Ready,
    /// Closed: `base` already does it in the entry's [`Entry::obsolete`] commit, confirmed by the
    /// forge.
    Closed { base: String },
    /// Back into the queue: the resolver named a commit on `base` that the forge did not confirm.
    Unchecked { base: String },
}

/// [`note`] for an issue that leaves the resolver as `end` says (#1574).
#[must_use]
pub fn note_ending(locale: Locale, entry: &Entry, pull: Option<&str>, end: &NoteEnd) -> String {
    let texts = texts(locale);
    let commit = entry
        .obsolete
        .as_deref()
        .map(short_commit)
        .unwrap_or_default();
    let fill = |text: &str, base: &str| text.replace("{base}", base).replace("{commit}", &commit);
    let summary = match end {
        NoteEnd::Closed { .. } => texts.note_obsolete,
        _ if entry.state == State::Requeued => texts.note_requeued,
        _ => texts.note_resolved,
    };
    let mut lines = vec![
        texts
            .note_stuck
            .replace("{cause}", &cause_line(texts, entry.cause, entry.runs)),
    ];
    let reason = clean_reason(entry.reason.as_deref().unwrap_or_default());
    if !reason.is_empty() {
        lines.push(texts.note_did.replace("{reason}", &reason));
    }
    match end {
        NoteEnd::Ready => lines.push(texts.note_result.to_owned()),
        NoteEnd::Closed { base } => lines.push(fill(texts.note_closed, base)),
        NoteEnd::Unchecked { base } => {
            lines.push(fill(texts.note_unchecked, base));
            lines.push(texts.note_result.to_owned());
        }
    }
    if let Some(pull) = pull {
        lines.push(texts.note_pull.replace("{pull}", pull));
    }
    let list: String = lines.iter().map(|l| format!("- {l}\n")).collect();
    format!(
        "<details>\n<summary>{summary}</summary>\n\n{list}\n</details>\n\n{}",
        note_marker(entry)
    )
}

/// A commit id as notes show it: its first 12 digits.
fn short_commit(id: &str) -> String {
    id.chars().take(12).collect()
}

fn cause_words(texts: &Texts, cause: StallCause) -> &'static str {
    match cause {
        StallCause::Hung => texts.cause_hung,
        StallCause::NoResult => texts.cause_no_result,
        StallCause::ChecksFailing => texts.cause_checks,
        StallCause::MergeFailed => texts.cause_merge,
        StallCause::LeaseRefused => texts.cause_lease,
        StallCause::TrustPrompt => texts.cause_trust,
        StallCause::LoginPrompt => texts.cause_login,
        StallCause::Conflict => texts.cause_conflict,
        StallCause::UpdateFailed => texts.cause_update,
        StallCause::BaseMoving => texts.cause_base_moving,
        StallCause::ChecksMissing => texts.cause_checks_missing,
        StallCause::Unknown => texts.cause_unknown,
    }
}

#[path = "resolver_texts.rs"]
mod resolver_texts;
use resolver_texts::{Texts, texts};

/// Drops only issues confirmed closed beyond the hygiene grace period whose records
/// still match the snapshot taken before the forge queries.
///
/// # Errors
/// The state file cannot be written.
pub fn prune_closed(
    state_dir: &Path,
    closed: &std::collections::BTreeSet<String>,
    observed: &Resolvers,
) -> std::io::Result<()> {
    let _guard = WRITE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut records = load_persisted(state_dir);
    let before = records.len();
    records.retain(|key, value| !closed.contains(key) || observed.get(key) != Some(value));
    if records.len() != before {
        save(state_dir, &records)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_resolver_takes_what_it_will_still_try_and_nothing_else() {
        let now = 10_000;
        let stall = |cause, ago| Stall::new(cause, None, now - ago);
        let hung = stall(StallCause::Hung, 60);
        // Fresh (inside the sweep's grace) or older, never tried: it takes it.
        assert!(takes(None, Some(&hung), true, now));
        assert!(takes(None, Some(&stall(StallCause::Hung, 3600)), true, now));
        // Stuck without a record: the sweep records it and takes it.
        assert!(takes(None, None, true, now));
        // Queued or running: it takes it, even after a switch it has not seen yet.
        let mut entry = Entry::queued(&hung, None, now);
        assert!(takes(Some(&entry), Some(&hung), false, now));
        entry.state = State::Running;
        assert!(takes(Some(&entry), Some(&hung), true, now));
        // Its attempt for this stall is over (failed, asked, stopped, skipped): the person's.
        for state in [State::Asked, State::Stopped, State::Skipped] {
            entry.state = state;
            assert!(!takes(Some(&entry), Some(&hung), true, now), "{state:?}");
            assert!(!takes(Some(&entry), None, true, now), "{state:?}");
        }
        // Switched off, out of reach, a held working copy, or stuck again soon after it helped.
        assert!(!takes(None, Some(&hung), false, now));
        assert!(!takes(
            None,
            Some(&stall(StallCause::LoginPrompt, 60)),
            true,
            now
        ));
        assert!(!takes(
            None,
            Some(&stall(StallCause::LeaseRefused, 60)),
            true,
            now
        ));
        let mut helped = Entry::queued(&stall(StallCause::Hung, 7200), None, now - 3600);
        helped.state = State::Resolved;
        assert!(!takes(Some(&helped), Some(&hung), true, now));
        // The sweep agrees for every older stall it would queue.
        let old = stall(StallCause::Hung, SWEEP_AFTER_SECS + 1);
        assert_eq!(
            takes(None, Some(&old), true, now),
            sweep(None, &old, true, now) == Some(Decision::Solve)
        );
    }

    #[test]
    fn the_status_counts_running_and_waiting_attempts_and_a_streak_of_failures() {
        let stall = Stall::new(StallCause::ChecksFailing, None, 100);
        let entry = |state: State, at: i64, reason: Option<&str>| {
            let mut e = Entry::queued(&stall, None, at);
            e.state = state;
            e.reason = reason.map(str::to_owned);
            e
        };
        let mut r = Resolvers::new();
        r.insert("a/o/r#2".into(), entry(State::Running, 500, None));
        r.insert("a/o/r#1".into(), entry(State::Running, 400, None));
        r.insert("a/o/r#3".into(), entry(State::Queued, 600, None));
        r.insert("a/o/r#4".into(), entry(State::Queued, 600, None));
        let s = status(&r, true, false, 1_000, |_| true);
        assert_eq!(s.current.as_deref(), Some("a/o/r#1"));
        assert_eq!((s.waiting, s.fault.is_none(), s.held), (2, true, false));
        let fault = |r: &Resolvers, now: i64| status(r, true, false, now, |_| true).fault;

        let hung = Tried::Hung(AgentKind::Codex).reason();
        r.insert("a/o/r#5".into(), entry(State::Resolved, 700, Some("fixed")));
        r.insert("a/o/r#6".into(), entry(State::Asked, 800, Some(hung)));
        r.insert(
            "a/o/r#7".into(),
            entry(State::Asked, 810, Some(POST_FAILED)),
        );
        // A skipped attempt and a usage limit neither break nor extend the streak.
        r.insert("a/o/r#8".into(), entry(State::Skipped, 820, Some("off")));
        let limit = Tried::Limit(AgentKind::Codex).reason();
        r.insert("a/o/r#9".into(), entry(State::Asked, 830, Some(limit)));
        assert_eq!(fault(&r, 1_000), None);
        r.insert("a/o/r#10".into(), entry(State::Asked, 840, Some(hung)));
        r.insert("a/o/r#11".into(), entry(State::Asked, 850, Some(hung)));
        assert_eq!(fault(&r, 1_000), None, "two in a row are no fault yet");
        r.remove("a/o/r#9");
        let f = fault(&r, 1_000).unwrap();
        assert_eq!(
            (f.kind, f.detail.as_str(), f.since),
            (FaultKind::Failing, FAULT_DETAIL, 800)
        );
        let scoped = status(&r, true, false, 1_000, |key| {
            !matches!(key, "a/o/r#10" | "a/o/r#11")
        });
        assert!(scoped.fault.is_none());
        assert_eq!(scoped.last_issue.as_deref(), Some("a/o/r#11"));
        // Old failures no longer count, nor do they when the resolver is off.
        assert_eq!(fault(&r, 850 + FAULT_WINDOW_SECS + 1), None);
        assert_eq!(status(&r, false, false, 1_000, |_| true).fault, None);
        let s = status(&r, true, false, 1_000, |_| true);
        assert_eq!(
            (s.last_issue.as_deref(), s.last_at),
            (Some("a/o/r#11"), Some(850))
        );
        // The disk guard holds only what waits.
        assert!(status(&r, true, true, 1_000, |_| true).held);
        r.retain(|_, e| e.state != State::Queued);
        assert!(!status(&r, true, true, 1_000, |_| true).held);
    }

    /// The status names the machine and the start of the run it shows.
    #[test]
    fn the_status_names_where_the_current_run_runs_and_since_when() {
        let stall = Stall::new(StallCause::Hung, None, 100);
        let mut e = Entry::queued(&stall, None, 400);
        e.state = State::Running;
        e.ran_on = Some("hpbox".into());
        let mut r = Resolvers::new();
        r.insert("a/o/r#1".into(), e);
        let s = status(&r, true, false, 1_000, |_| true);
        assert_eq!(
            (
                s.current.as_deref(),
                s.current_host.as_deref(),
                s.current_since
            ),
            (Some("a/o/r#1"), Some("hpbox"), Some(400))
        );
        r.clear();
        let s = status(&r, true, false, 1_000, |_| true);
        assert_eq!((s.current_host, s.current_since), (None, None));
    }

    /// A hung run starts once more, away from its machine; then the human is asked.
    #[test]
    fn a_hung_run_starts_once_more_elsewhere_then_asks() {
        let stall = Stall::new(StallCause::Hung, None, 100);
        let mut e = Entry::queued(&stall, None, 400);
        e.state = State::Running;
        e.run_id = "run-1".into();
        e.starts = 1;
        e.ran_on = Some("hpbox".into());
        assert!(
            !retry_after_hang(&mut e.clone(), "run-0", 900),
            "not its run"
        );
        assert!(retry_after_hang(&mut e, "run-1", 900));
        assert_eq!(
            (
                e.state,
                e.run_id.as_str(),
                e.at,
                e.hung_on.as_deref(),
                e.ran_on.as_deref()
            ),
            (State::Queued, "", 900, Some("hpbox"), None)
        );
        // Its second run hangs too: its starts are used up.
        e.state = State::Running;
        e.run_id = "run-2".into();
        e.starts = MAX_STARTS;
        assert!(!retry_after_hang(&mut e, "run-2", 1_900));
        assert_eq!(e.state, State::Running, "the caller asks the human");
    }

    use super::*;
    use crate::question::parse_questions;

    const NOW: i64 = 1_800_000_000;

    fn entry(state: State, at: i64) -> Entry {
        Entry {
            state,
            at,
            ..Entry::queued(&Stall::new(StallCause::NoResult, Some(3), at), None, at)
        }
    }

    #[test]
    fn a_stall_starts_the_resolver_when_it_is_switched_on() {
        assert_eq!(
            decide(None, StallCause::NoResult, true, NOW),
            Decision::Solve
        );
        for cause in [
            StallCause::Hung,
            StallCause::ChecksFailing,
            StallCause::MergeFailed,
            StallCause::TrustPrompt,
            StallCause::Conflict,
            StallCause::UpdateFailed,
            StallCause::BaseMoving,
            StallCause::ChecksMissing,
        ] {
            assert_eq!(decide(None, cause, true, NOW), Decision::Solve, "{cause:?}");
        }
        assert_eq!(
            decide(None, StallCause::NoResult, false, NOW),
            Decision::Off
        );
    }

    #[test]
    fn the_sweep_takes_missed_stalls_once_and_leaves_fresh_ones_to_their_trigger() {
        let old = Stall::new(StallCause::NoResult, Some(3), NOW - 3 * 24 * 3600);
        // A stall from before the resolver (or while the dispatcher was down): no record.
        assert_eq!(sweep(None, &old, true, NOW), Some(Decision::Solve));
        assert_eq!(sweep(None, &old, false, NOW), None);
        // A fresh stall is its trigger's.
        let fresh = Stall::new(StallCause::NoResult, None, NOW - 10);
        assert_eq!(sweep(None, &fresh, true, NOW), None);
        // Out of reach: asked at once, as with a new stall; a held working copy is left.
        let login = Stall::new(StallCause::LoginPrompt, None, NOW - 3600);
        assert_eq!(
            sweep(None, &login, true, NOW),
            Some(Decision::Ask(Tried::OutOfReach))
        );
        let lease = Stall::new(StallCause::LeaseRefused, None, NOW - 3600);
        assert_eq!(sweep(None, &lease, true, NOW), None);
        // Never twice for the same stall, whatever became of the attempt.
        for state in [
            State::Queued,
            State::Running,
            State::Resolved,
            State::Requeued,
            State::Asked,
            State::Skipped,
            State::Stopped,
        ] {
            let prior = Entry {
                state,
                ..Entry::queued(&old, None, NOW - 3600)
            };
            assert_eq!(sweep(Some(&prior), &old, true, NOW), None, "{state:?}");
        }
        // A record of an earlier stall: the new one is taken like a new stall.
        let earlier = Entry {
            state: State::Asked,
            ..Entry::queued(
                &Stall::new(StallCause::Hung, None, old.at - 60 * 24 * 3600),
                None,
                old.at - 50 * 24 * 3600,
            )
        };
        assert_eq!(
            sweep(Some(&earlier), &old, true, NOW),
            Some(Decision::Solve)
        );
    }

    #[test]
    fn a_cause_out_of_reach_asks_the_human_right_away() {
        assert_eq!(
            decide(None, StallCause::LoginPrompt, true, NOW),
            Decision::Ask(Tried::OutOfReach)
        );
        // A held working copy passes by itself and the resolver could not take it either.
        assert_eq!(
            decide(None, StallCause::LeaseRefused, true, NOW),
            Decision::Off
        );
    }

    #[test]
    fn a_new_mechanical_stall_after_a_resolve_is_solved_again_a_few_times() {
        // #1564: the base moved on and brought a new conflict; nothing for a person to decide.
        for cause in [
            StallCause::Conflict,
            StallCause::UpdateFailed,
            StallCause::BaseMoving,
        ] {
            for state in [State::Resolved, State::Requeued] {
                let mut prior = entry(state, NOW - 600);
                for n in 0..MAX_MECHANICAL_AGAIN {
                    prior.again = n;
                    assert_eq!(decide(Some(&prior), cause, true, NOW), Decision::Solve);
                    assert_eq!(again_count(Some(&prior), cause), n + 1);
                }
                prior.again = MAX_MECHANICAL_AGAIN;
                assert_eq!(
                    decide(Some(&prior), cause, true, NOW),
                    Decision::Ask(Tried::Again)
                );
            }
        }
        // Not mechanical: asked at once; the count starts over for any other attempt.
        let prior = entry(State::Resolved, NOW - 600);
        assert_eq!(
            decide(Some(&prior), StallCause::ChecksFailing, true, NOW),
            Decision::Ask(Tried::Again)
        );
        assert_eq!(again_count(Some(&prior), StallCause::NoResult), 0);
        assert_eq!(again_count(None, StallCause::Conflict), 0);
        assert_eq!(
            again_count(Some(&entry(State::Asked, NOW)), StallCause::Conflict),
            0
        );
        // An old entry without the field reads as zero.
        let json = serde_json::to_string(&prior).unwrap();
        assert!(!json.contains("again"));
        let back: Entry = serde_json::from_str(&json).unwrap();
        assert_eq!(back.again, 0);
    }

    #[test]
    fn a_run_at_a_sign_in_screen_goes_back_into_the_queue_without_a_question() {
        let mut e = entry(State::Running, NOW - 60);
        e.run_id = "r-1".to_owned();
        e.starts = 1;
        assert!(!requeue_blocked(&mut e, "r-other", "win", NOW));
        assert!(requeue_blocked(&mut e, "r-1", "win", NOW));
        assert_eq!(e.state, State::Queued);
        assert_eq!(e.starts, 0, "a run that never began costs no start");
        assert_eq!(e.hung_on.as_deref(), Some("win"));
        assert!(e.run_id.is_empty());
        // Blocked on the same machine again (no other took it): the start counts ...
        e.state = State::Running;
        e.run_id = "r-2".to_owned();
        e.starts = 1;
        assert!(requeue_blocked(&mut e, "r-2", "win", NOW));
        assert_eq!(e.starts, 1);
        // ... and once they are used up, the attempt ends: no loop.
        e.state = State::Running;
        e.run_id = "r-3".to_owned();
        e.starts = MAX_STARTS;
        assert!(!requeue_blocked(&mut e, "r-3", "win", NOW));
        assert_eq!(e.state, State::Running);
    }

    #[test]
    fn only_a_pull_request_updated_during_the_run_counts_as_delivered() {
        let start = 1_800_000_000_000_i64;
        let at = |ms: i64| {
            Some(
                time::OffsetDateTime::from_unix_timestamp_nanos(i128::from(ms) * 1_000_000)
                    .unwrap(),
            )
        };
        assert!(
            !updated_since(at(start - 3_600_000), start),
            "open before the run"
        );
        assert!(
            !updated_since(at(start + 1_000), start),
            "within the clock skew"
        );
        assert!(updated_since(at(start + 60_000), start));
        assert!(updated_since(None, start), "no update time: as before");
    }

    #[test]
    fn a_run_that_ends_at_once_did_no_work() {
        let start = 1_800_000_000_000_i64;
        assert!(quick_end(start, start + 5_000));
        assert!(!quick_end(start, start + QUICK_END_MS));
        assert!(!quick_end(0, start), "unknown start");
    }

    /// A stop Gitoodo caused itself (a delivery it refused, a restart that failed) is not the
    /// issue stuck again after the resolver got it moving: the resolver takes it once more, a
    /// few times in a row at most, so it never loops. A stop of the work still goes to the human.
    #[test]
    fn a_stop_gitoodo_caused_does_not_count_as_stuck_again() {
        let stall = |reason| {
            Stall::new(StallCause::NoResult, Some(1), NOW - 10).with_reason(Some(reason), None)
        };
        for reason in [NoResultReason::DeliveryRefused, NoResultReason::StartFailed] {
            let own = stall(reason);
            assert!(own.gitoodo_side());
            for state in [State::Resolved, State::Requeued] {
                let mut prior = entry(state, NOW - 3600);
                for n in 0..MAX_MECHANICAL_AGAIN {
                    prior.again = n;
                    assert_eq!(decide(Some(&prior), &own, true, NOW), Decision::Solve);
                    assert_eq!(again_count(Some(&prior), &own), n + 1);
                }
                prior.again = MAX_MECHANICAL_AGAIN;
                assert_eq!(
                    decide(Some(&prior), &own, true, NOW),
                    Decision::Ask(Tried::Again)
                );
            }
        }
        for reason in [
            NoResultReason::WaitKilled,
            NoResultReason::AskedInText,
            NoResultReason::NoChange,
            NoResultReason::Undelivered,
            NoResultReason::WaitLimit,
        ] {
            let work = stall(reason);
            assert!(!work.gitoodo_side());
            let prior = entry(State::Resolved, NOW - 3600);
            assert_eq!(
                decide(Some(&prior), &work, true, NOW),
                Decision::Ask(Tried::Again),
                "{reason:?}"
            );
        }
        // Only runs without a result carry a reason; the attempt keeps it for its question.
        let hung = Stall::new(StallCause::Hung, None, NOW)
            .with_reason(Some(NoResultReason::StartFailed), Some("x"));
        assert_eq!((hung.reason, hung.detail), (None, None));
        let own = stall(NoResultReason::DeliveryRefused);
        let kept = Entry::queued(&own, None, NOW).stall();
        assert_eq!(kept.reason, Some(NoResultReason::DeliveryRefused));
        assert!(kept.gitoodo_side());
    }

    #[test]
    fn one_attempt_per_episode_never_loops() {
        // Queued or running: a second stall report changes nothing.
        for state in [State::Queued, State::Running] {
            let prior = entry(state, NOW - 10);
            assert_eq!(
                decide(Some(&prior), StallCause::Hung, true, NOW),
                Decision::Already
            );
        }
        // Stuck again after the resolver got it moving: the human, not a second run.
        for state in [State::Resolved, State::Requeued] {
            let prior = entry(state, NOW - 3600);
            assert_eq!(
                decide(Some(&prior), StallCause::NoResult, true, NOW),
                Decision::Ask(Tried::Again)
            );
            let old = entry(state, NOW - REPEAT_WINDOW_SECS - 1);
            assert_eq!(
                decide(Some(&old), StallCause::NoResult, true, NOW),
                Decision::Solve
            );
        }
        // After a human answered or the attempt never happened, a new stall is a new episode.
        for state in [State::Asked, State::Skipped, State::Stopped] {
            let prior = entry(state, NOW - 60);
            assert_eq!(
                decide(Some(&prior), StallCause::NoResult, true, NOW),
                Decision::Solve
            );
        }
    }

    #[test]
    fn only_the_running_resolver_run_may_report_an_outcome() {
        let dir = tempfile::tempdir().unwrap();
        let key = "a/o/r#7";
        update(dir.path(), NOW, |s| {
            let mut e = entry(State::Running, NOW);
            e.run_id = "run-1".into();
            s.insert(key.into(), e);
        })
        .unwrap();
        assert!(report(dir.path(), key, "other", Outcome::Resolved, "x", NOW).is_err());
        assert!(report(dir.path(), "a/o/r#8", "run-1", Outcome::Resolved, "x", NOW).is_err());
        assert!(report(dir.path(), key, "run-1", Outcome::Resolved, "  ", NOW).is_err());
        report(
            dir.path(),
            key,
            "run-1",
            Outcome::Resolved,
            concat!(
                "Fixed the flaky test\nand pushed token=gh",
                "p_abcdefghijklmnopqrstuvwxyz0123456789"
            ),
            NOW + 5,
        )
        .unwrap();
        let saved = load(dir.path());
        let e = &saved[key];
        assert_eq!(e.state, State::Resolved);
        assert_eq!(e.at, NOW + 5);
        let reason = e.reason.as_deref().unwrap();
        assert!(!reason.contains('\n'), "{reason}");
        assert!(!reason.contains("ghp_abcdefghij"), "{reason}");
        // Reported once: the run is no resolver run any more.
        assert!(report(dir.path(), key, "run-1", Outcome::Requeued, "again", NOW).is_err());
    }

    #[test]
    fn old_records_go_but_an_active_one_stays() {
        let mut s = Resolvers::new();
        s.insert("old".into(), entry(State::Asked, NOW - KEEP_SECS - 1));
        s.insert("queued".into(), entry(State::Queued, NOW - KEEP_SECS - 1));
        s.insert("new".into(), entry(State::Resolved, NOW));
        prune(&mut s, NOW);
        assert!(!s.contains_key("old"));
        assert!(s.contains_key("queued") && s.contains_key("new"));
    }

    #[test]
    fn the_view_shows_only_an_attempt_in_progress() {
        let mut e = entry(State::Running, NOW);
        e.agent = Some(AgentKind::Codex);
        let v = view(&e).unwrap();
        assert_eq!(v.state, State::Running);
        assert_eq!(v.agent, Some(AgentKind::Codex));
        assert_eq!(
            serde_json::to_value(&v).unwrap(),
            serde_json::json!({"state": "running", "since": NOW, "agent": "codex"})
        );
        assert!(view(&entry(State::Resolved, NOW)).is_none());
    }

    fn ask(tried: Tried, cause: StallCause) -> AskFacts {
        AskFacts {
            number: 42,
            episode: NOW,
            to: "maintainer".into(),
            cause,
            tried,
            branch: "gitoodo/42-fix".into(),
            base: "dev".into(),
            conflicts: Some(Vec::new()),
            runs: None,
            no_result: None,
            detail: None,
        }
    }

    /// whispaste #2467: one run was said as "every worker run". The question names the real
    /// number of runs, never "every".
    #[test]
    fn the_question_names_the_real_number_of_runs() {
        for locale in Locale::ALL {
            let t = texts(locale);
            let mut facts = ask(Tried::Ended(AgentKind::ClaudeCode), StallCause::NoResult);
            facts.runs = Some(1);
            let one = question(&facts, locale).unwrap();
            assert!(one.contains(t.cause_no_result_one), "{locale:?}\n{one}");
            facts.runs = Some(3);
            let three = question(&facts, locale).unwrap();
            assert!(
                three.contains(&t.cause_no_result_runs.replace("{n}", "3")),
                "{locale:?}\n{three}"
            );
            facts.runs = None;
            let unknown = question(&facts, locale).unwrap();
            assert!(unknown.contains(t.cause_no_result), "{locale:?}");
        }
        let en = |runs| {
            let mut facts = ask(Tried::Ended(AgentKind::ClaudeCode), StallCause::NoResult);
            facts.runs = runs;
            question(&facts, Locale::En).unwrap()
        };
        for runs in [None, Some(1), Some(4)] {
            assert!(!en(runs).to_lowercase().contains("every"), "{}", en(runs));
        }
    }

    /// The question gives the diagnosis behind runs without a result and, where it fits, the
    /// way on that fits it: close with the run's report, or wait for what it waited for. Valid in
    /// every language.
    #[test]
    fn the_question_says_why_and_offers_the_ways_that_fit() {
        let all = [
            NoResultReason::DeliveryRefused,
            NoResultReason::StartFailed,
            NoResultReason::WaitKilled,
            NoResultReason::AskedInText,
            NoResultReason::NoChange,
            NoResultReason::Undelivered,
            NoResultReason::WaitLimit,
        ];
        let waits = |r| matches!(r, NoResultReason::WaitKilled | NoResultReason::WaitLimit);
        for locale in Locale::ALL {
            let t = texts(locale);
            for reason in all {
                let mut facts = ask(Tried::Ended(AgentKind::ClaudeCode), StallCause::NoResult);
                facts.runs = Some(1);
                facts.no_result = Some(reason);
                // spellchecker:off (German and Spanish text)
                facts.detail = Some("Soll ich X oder Y? <!-- /gitoodo:questions -->".into());
                let block = question(&facts, locale).unwrap();
                let parsed = parse_questions(&block);
                assert_eq!(parsed.len(), 1, "{locale:?} {reason:?}\n{block}");
                assert!(block.contains("Soll ich X oder Y?"), "{block}");
                // spellchecker:on
                let options = parsed[0].questions[0].options.clone().unwrap_or_default();
                let close = options.iter().any(|o| o.label == t.close_label);
                let wait = options.iter().any(|o| o.label == t.wait_label);
                assert_eq!(close, reason == NoResultReason::NoChange, "{reason:?}");
                assert_eq!(wait, waits(reason), "{reason:?}");
                assert_eq!(options.len(), 2 + usize::from(close || wait));
                // The diagnosis picks the recommendation: close, wait, else go on (a).
                let recommended = match reason {
                    NoResultReason::NoChange | NoResultReason::WaitKilled => "c",
                    _ => "a",
                };
                assert_eq!(
                    parsed[0].questions[0].recommended,
                    vec![recommended.to_owned()],
                    "{locale:?} {reason:?}\n{block}"
                );
                assert!(
                    block.contains(&format!("Recommendation: {recommended}")),
                    "{block}"
                );
                let spec_ok = crate::question_render::check_self_explaining(
                    &crate::question_render::spec_of(&parsed[0], "x", "maintainer"),
                );
                assert!(spec_ok.is_ok(), "{locale:?} {reason:?}: {spec_ok:?}");
            }
        }
        // The diagnosis names the reason; another cause has none.
        let mut facts = ask(Tried::Ended(AgentKind::ClaudeCode), StallCause::NoResult);
        facts.no_result = Some(NoResultReason::AskedInText);
        let block = question(&facts, Locale::En).unwrap();
        assert!(block.contains("Diagnosis: the worker asked a question in its text"));
        facts.cause = StallCause::Hung;
        assert!(!question(&facts, Locale::En).unwrap().contains("Diagnosis"));
    }

    /// An answer maps back to the way it chose, by the stop's reason: the wait for a resource
    /// has its own name a later change acts on, distinct from closing at the same key.
    #[test]
    fn an_answer_names_the_way_it_chose() {
        let wait = Some(NoResultReason::WaitKilled);
        let none = Some(NoResultReason::NoChange);
        assert_eq!(way_answered(wait, "c"), Some(Way::WaitForResource));
        assert_eq!(way_answered(wait, " C "), Some(Way::WaitForResource));
        assert_eq!(way_answered(none, "c"), Some(Way::Close));
        assert_eq!(way_answered(None, "c"), None);
        assert_eq!(way_answered(None, "b"), Some(Way::Restart));
        assert_eq!(way_answered(wait, "a"), Some(Way::Continue));
        assert_eq!(Way::WaitForResource.as_str(), "wait_for_resource");
        // A person may let the issue wait again once its waits ran out.
        let limit = Some(NoResultReason::WaitLimit);
        assert_eq!(way_answered(limit, "c"), Some(Way::WaitForResource));
        assert_eq!(recommended_way(limit), Way::Continue);
        for reason in [
            None,
            wait,
            none,
            limit,
            Some(NoResultReason::DeliveryRefused),
        ] {
            let way = recommended_way(reason);
            assert!(ways(reason).contains(&way), "{reason:?}");
            assert_eq!(way_answered(reason, way_key(reason, way)), Some(way));
        }
    }

    /// The answer "wait until it is free" is read from the issue's comments once a trusted
    /// person gave it after the question; acted on once, the entry no longer offers it.
    #[test]
    fn the_wait_answer_is_read_from_trusted_people_once() {
        let comment = |id: i64, author: &str, body: &str| crate::model::Comment {
            id: u64::try_from(id).unwrap(),
            author: author.into(),
            body: body.into(),
            created_at: time::OffsetDateTime::from_unix_timestamp(id).unwrap(),
            html_url: String::new(),
        };
        let mut facts = ask(Tried::Ended(AgentKind::ClaudeCode), StallCause::NoResult);
        facts.no_result = Some(NoResultReason::WaitKilled);
        let block = question(&facts, Locale::En).unwrap();
        let mut e = entry(State::Asked, NOW);
        e.episode = NOW;
        e.no_result = facts.no_result;
        assert!(e.may_wait());
        let trusted = |login: &str| login == "maintainer";
        let mut comments = vec![comment(1, "gitoodo", &block)];
        assert_eq!(answered_way(&comments, 42, &e, &trusted), None);
        comments.push(comment(2, "stranger", "1c"));
        assert_eq!(answered_way(&comments, 42, &e, &trusted), None);
        comments.push(comment(3, "maintainer", "1a"));
        assert_eq!(
            answered_way(&comments, 42, &e, &trusted),
            Some(Way::Continue)
        );
        comments.push(comment(4, "maintainer", "1c"));
        assert_eq!(
            answered_way(&comments, 42, &e, &trusted),
            Some(Way::WaitForResource)
        );
        // Another issue's question is not this one's.
        assert_eq!(answered_way(&comments, 43, &e, &trusted), None);
        e.waited = true;
        assert!(!e.may_wait());
        // A stop that offered no wait never waits.
        let mut other = entry(State::Asked, NOW);
        other.no_result = Some(NoResultReason::NoChange);
        assert!(!other.may_wait());
    }

    /// #1575: the fallback question names the conflicting files and what each side did, in
    /// every language and within the question format.
    #[test]
    fn the_question_names_the_conflicting_files_and_both_sides() {
        let side = |n: usize| crate::stall_solve::ConflictSide {
            file: format!("src/f{n}.ts"),
            base: format!("9ad2cf0{n} fix(board): scroll the tray"),
            branch: format!("e863adb{n} fix(board): scroll the top bar"),
        };
        for locale in Locale::ALL {
            let mut facts = ask(Tried::Ended(AgentKind::Codex), StallCause::Conflict);
            facts.conflicts = Some((0..QUESTION_CONFLICTS + 2).map(side).collect());
            let block = question(&facts, locale).unwrap();
            let parsed = parse_questions(&block);
            assert_eq!(parsed.len(), 1, "{locale:?}\n{block}");
            assert!(block.contains("`src/f0.ts`"), "{block}");
            assert!(
                block.contains("9ad2cf00 fix(board): scroll the tray"),
                "{block}"
            );
            assert!(
                block.contains("e863adb0 fix(board): scroll the top bar"),
                "{block}"
            );
            assert!(block.contains("`src/f7.ts`"));
            assert!(
                !block.contains("`src/f8.ts`"),
                "only the first files one by one"
            );
            assert!(block.contains('2'), "how many more");
            let spec_ok = crate::question_render::check_self_explaining(
                &crate::question_render::spec_of(&parsed[0], "x", "maintainer"),
            );
            assert!(spec_ok.is_ok(), "{locale:?}: {spec_ok:?}");
        }
        // Without conflicts the question is as before.
        let plain = question(
            &ask(Tried::Ended(AgentKind::Codex), StallCause::Conflict),
            Locale::En,
        )
        .unwrap();
        assert!(!plain.contains("Conflicting files"));
        // Not determined: said neutrally, never an old list.
        for locale in Locale::ALL {
            let mut facts = ask(Tried::Ended(AgentKind::Codex), StallCause::Conflict);
            facts.conflicts = None;
            let block = question(&facts, locale).unwrap();
            assert_eq!(parse_questions(&block).len(), 1, "{locale:?}");
            assert!(block.contains(texts(locale).conflicts_unknown), "{block}");
        }
    }

    /// #1574: `--obsolete` takes a commit id only, never with `--requeue`.
    #[test]
    fn an_obsolete_outcome_names_a_commit() {
        assert_eq!(
            Outcome::reported(false, Some(" 9AD2CF08 ")),
            Ok(Outcome::Obsolete("9ad2cf08".into()))
        );
        assert!(Outcome::reported(false, Some("main")).is_err());
        assert!(
            Outcome::reported(false, Some("abc12")).is_err(),
            "too short"
        );
        assert!(Outcome::reported(true, Some("9ad2cf08")).is_err());
        assert_eq!(Outcome::reported(true, None), Ok(Outcome::Requeued));
        assert_eq!(Outcome::reported(false, None), Ok(Outcome::Resolved));
        // Recorded on the running attempt; a later plain outcome clears it.
        let dir = tempfile::tempdir().unwrap();
        let mut e = entry(State::Running, NOW);
        e.run_id = "r-1".into();
        update(dir.path(), NOW, |s| s.insert("a/o/r#1".into(), e)).unwrap();
        report(
            dir.path(),
            "a/o/r#1",
            "r-1",
            Outcome::Obsolete("9ad2cf08".into()),
            "dev does it",
            NOW,
        )
        .unwrap();
        let got = load(dir.path()).remove("a/o/r#1").unwrap();
        assert_eq!(
            (got.state, got.obsolete.as_deref()),
            (State::Resolved, Some("9ad2cf08"))
        );
        update(dir.path(), NOW, |s| {
            s.get_mut("a/o/r#1").unwrap().state = State::Running;
        })
        .unwrap();
        report(
            dir.path(),
            "a/o/r#1",
            "r-1",
            Outcome::Resolved,
            "fixed",
            NOW,
        )
        .unwrap();
        assert_eq!(load(dir.path()).remove("a/o/r#1").unwrap().obsolete, None);
    }

    /// #1574: a confirmed obsolete issue's note names the commit and says it is closed; an
    /// unconfirmed one says the claim could not be checked and that the issue goes back.
    #[test]
    fn the_obsolete_note_names_the_commit() {
        let mut e = entry(State::Resolved, NOW);
        e.reason = Some("dev already scrolls the bar".into());
        e.obsolete = Some("9ad2cf08aa11bb22cc33".into());
        let base = "dev".to_owned();
        for locale in Locale::ALL {
            let closed = note_ending(locale, &e, None, &NoteEnd::Closed { base: base.clone() });
            assert!(closed.contains("9ad2cf08aa11"), "{closed}");
            assert!(!closed.contains("9ad2cf08aa11bb"), "short id only");
            assert!(closed.contains("`dev`"));
            assert!(!closed.contains("stalled -> ready"));
            assert!(closed.contains(&note_marker(&e)));
            let unchecked =
                note_ending(locale, &e, None, &NoteEnd::Unchecked { base: base.clone() });
            assert!(unchecked.contains("9ad2cf08aa11"));
            assert!(unchecked.contains("stalled -> ready"));
        }
        let en = note_ending(Locale::En, &e, None, &NoteEnd::Closed { base });
        assert!(en.contains("already done"), "{en}");
        assert!(en.contains("the issue is closed"));
    }

    #[test]
    fn the_question_follows_the_format_in_every_language() {
        let tries = [
            Tried::Ended(AgentKind::ClaudeCode),
            Tried::Hung(AgentKind::Codex),
            Tried::Limit(AgentKind::Gemini),
            Tried::Interrupted,
            Tried::NoSlot,
            Tried::OutOfReach,
            Tried::Again,
            Tried::Off,
        ];
        for locale in Locale::ALL {
            for tried in tries {
                let block = question(&ask(tried, StallCause::ChecksFailing), locale).unwrap();
                let parsed = parse_questions(&block);
                assert_eq!(parsed.len(), 1, "{locale:?} {tried:?}\n{block}");
                let b = &parsed[0];
                assert_eq!(b.id, "resolver-42-1800000000");
                assert_eq!(b.kind.as_str(), "worker");
                assert_eq!(b.questions.len(), 1);
                assert_eq!(b.questions[0].options.as_ref().map(Vec::len), Some(2));
                assert!(block.contains("Recommendation: a"), "{block}");
                assert!(block.contains("@maintainer"), "{block}");
                assert!(block.contains("gitoodo/42-fix"), "{block}");
                assert!(block.contains("`dev`"), "{block}");
                let spec_ok = crate::question_render::check_self_explaining(
                    &crate::question_render::spec_of(b, "x", "maintainer"),
                );
                assert!(spec_ok.is_ok(), "{locale:?}: {spec_ok:?}");
            }
        }
    }

    #[test]
    fn the_question_names_the_cause_and_what_was_tried() {
        let block = question(
            &ask(Tried::Ended(AgentKind::Codex), StallCause::Conflict),
            Locale::En,
        )
        .unwrap();
        assert!(block.contains("conflicts with its base branch"), "{block}");
        assert!(block.contains("one resolver run with Codex"), "{block}");
        assert!(block.contains("1. How should Gitoodo go on with this issue?"));
        assert!(block.contains("a) Continue on the branch \u{2013} "));
        let skipped =
            question(&ask(Tried::OutOfReach, StallCause::LoginPrompt), Locale::De).unwrap();
        assert!(skipped.contains("kein KI-Agent"), "{skipped}");
        assert!(skipped.contains("abgemeldet"), "{skipped}");
        assert!(skipped.contains("(Antwort z. B."), "{skipped}");
    }

    #[test]
    fn the_prompt_says_why_how_to_diagnose_and_the_outcomes() {
        let facts = ResolverFacts {
            number: 9,
            repo: "o/r".into(),
            title: "Fix the login".into(),
            branch: "gitoodo/9-fix".into(),
            base: "main".into(),
            stall: Some(Stall::new(StallCause::ChecksFailing, Some(3), NOW)),
            host: Some("studio".into()),
            stalled_agent: Some(AgentKind::ClaudeCode),
            tail: concat!(
                "error: test failed\ntoken gh",
                "p_abcdefghijklmnopqrstuvwxyz0123456789"
            )
            .into(),
            conflicts: vec!["src/a.rs".into()],
            remote: false,
        };
        let text = prompt(&facts, "Write in English.\n\nThe issue body.");
        assert!(text.starts_with("You are Gitoodo's resolver for issue #9 of o/r"));
        assert!(text.contains("exactly one attempt"));
        assert!(text.contains("checks_failing"));
        assert!(text.contains("reproduce them locally"));
        assert!(text.contains("the base is red"));
        assert!(text.contains("agent Claude Code, machine studio"));
        assert!(text.contains("src/a.rs"));
        assert!(text.contains("Diagnose first"));
        assert!(text.contains("gitoodo worker resolved --reason"));
        assert!(text.contains("gitoodo worker resolved --requeue"));
        assert!(text.contains("`gitoodo ask`"));
        assert!(text.contains("The issue body."));
        // A branch replace is Gitoodo's step after an approval, never the person's (#1644).
        assert!(text.contains("gitoodo worker pr --replace"));
        assert!(!text.contains("ghp_abcdefghij"), "{text}");
    }

    /// A conflict (#1565): rebase and deliver through Gitoodo, which replaces the rebased branch;
    /// never merge the old state back; an already done issue ends as obsolete with its commit;
    /// a question only when the sides want different behaviour, named per file.
    #[test]
    fn a_conflict_prompt_rebases_checks_for_obsolete_and_asks_only_on_behaviour() {
        for cause in [
            StallCause::Conflict,
            StallCause::UpdateFailed,
            StallCause::BaseMoving,
        ] {
            let facts = ResolverFacts {
                number: 9,
                branch: "gitoodo/9-fix".into(),
                base: "dev".into(),
                stall: Some(Stall::new(cause, None, NOW)),
                ..ResolverFacts::default()
            };
            let text = prompt(&facts, "");
            assert!(text.contains("rebase it onto `origin/<base>`"), "{cause:?}");
            assert!(text.contains("where the repository's history is"));
            assert!(text.contains("replace your rebased branch on the forge"));
            assert!(text.contains("Never merge the branch's pre-rebase state back in"));
            assert!(text.contains("already does what this issue asks"));
            assert!(text.contains("--obsolete <sha>"));
            assert!(text.contains("closes the issue"));
            assert!(text.contains("do not redo the work"));
            assert!(text.contains("A conflict is mechanical and yours to resolve"));
            assert!(text.contains("ask only when the two sides want different behaviour"));
            assert!(text.contains("names every conflicting file"));
            assert!(text.contains("what each side wants and why it matters"));
        }
    }

    /// #2064: a required check that never reported is met by a new push (an update onto the
    /// base, else a fresh commit) that starts CI again; a rule CI can never meet is a question.
    #[test]
    fn a_missing_check_prompt_pushes_again_and_asks_only_for_a_setting() {
        let facts = ResolverFacts {
            number: 9,
            branch: "gitoodo/9-fix".into(),
            base: "dev".into(),
            stall: Some(Stall::new(StallCause::ChecksMissing, None, NOW)),
            ..ResolverFacts::default()
        };
        let text = prompt(&facts, "");
        assert!(text.contains("never reported anything"), "{text}");
        assert!(text.contains("A new push of the branch starts CI again"));
        assert!(text.contains("`gitoodo worker push`"));
        assert!(text.contains("`git commit --allow-empty`"));
        assert!(text.contains("Never weaken the CI configuration"));
        assert!(text.contains("ask, naming the check"));
        assert!(!mechanical(StallCause::ChecksMissing));
    }

    /// On a worker machine every command the prompt names works there: no dependency command
    /// (refused on satellites), a question for a wait, and the trace says it shows that machine.
    #[test]
    fn a_remote_prompt_names_only_commands_that_work_there() {
        for cause in [
            StallCause::MergeFailed,
            StallCause::Unknown,
            StallCause::LeaseRefused,
            StallCause::Conflict,
        ] {
            let facts = ResolverFacts {
                number: 9,
                repo: "o/r".into(),
                branch: "gitoodo/9-fix".into(),
                base: "main".into(),
                stall: Some(Stall::new(cause, None, NOW)),
                remote: true,
                ..ResolverFacts::default()
            };
            let text = prompt(&facts, "");
            assert!(!text.contains("worker blocked"), "{cause:?}: {text}");
            assert!(
                !text.contains("{wait}") && !text.contains("{trace}"),
                "{text}"
            );
            assert!(text.contains("`gitoodo worker context`"));
            assert!(text.contains("`gitoodo ask`"));
            let local = prompt(
                &ResolverFacts {
                    remote: false,
                    ..facts
                },
                "",
            );
            assert!(
                local.contains("`gitoodo worker blocked --on #N"),
                "{cause:?}"
            );
        }
        let unknown = ResolverFacts {
            stall: Some(Stall::unrecorded(None, NOW)),
            remote: true,
            ..ResolverFacts::default()
        };
        assert!(prompt(&unknown, "").contains("this machine's log"));
    }

    /// A stall recorded afterwards (cause unknown): the run works the cause out itself from the
    /// forge, the worktree and the dispatcher's log, and the question names it in every language.
    #[test]
    fn an_unknown_cause_is_worked_out_first() {
        let facts = ResolverFacts {
            number: 9,
            repo: "o/r".into(),
            branch: "gitoodo/9-fix".into(),
            base: "main".into(),
            stall: Some(Stall::unrecorded(None, NOW)),
            ..ResolverFacts::default()
        };
        let text = prompt(&facts, "");
        assert!(text.contains("cause `unknown`"), "{text}");
        assert!(text.contains("work out the cause yourself"));
        assert!(text.contains("`gitoodo worker context`"));
        assert!(text.contains("`gitoodo trace"));
        assert_eq!(
            decide(None, StallCause::Unknown, true, NOW),
            Decision::Solve
        );
        let entry = ask(Tried::Ended(AgentKind::Codex), StallCause::Unknown);
        assert!(
            question(&entry, Locale::De)
                .unwrap()
                .contains("nicht aufgezeichnet")
        );
        for locale in [
            Locale::En,
            Locale::Es,
            Locale::Ar,
            Locale::Hi,
            Locale::ZhHans,
        ] {
            assert!(question(&entry, locale).is_ok(), "{locale:?}");
        }
    }

    #[test]
    fn the_note_is_one_collapsed_line_with_what_was_stuck_what_was_done_and_the_result() {
        let mut entry = Entry::queued(&Stall::new(StallCause::Conflict, None, 100), None, 200);
        entry.state = State::Resolved;
        entry.run_id = "r-1".to_owned();
        entry.reason = Some("Rebased onto dev and fixed two tests.".to_owned());
        let note = note(Locale::En, &entry, Some("#7"));
        assert_eq!(
            note,
            "<details>\n<summary>gitoodo: the resolver got this issue moving again</summary>\n\n\
             - Stuck: the pull request conflicts with its base branch.\n\
             - Done: Rebased onto dev and fixed two tests.\n\
             - Result: stalled -> ready.\n\
             - Pull request: #7\n\n</details>\n\n<!-- gitoodo:resolver run=r-1 -->"
        );
        // One mark per run, so the same outcome applied twice finds its note.
        assert!(note.ends_with(&note_marker(&entry)));
        entry.state = State::Requeued;
        entry.reason = None;
        let de = super::note(Locale::De, &entry, None);
        assert!(
            de.contains("Hindernis") && !de.contains("Getan") && !de.contains("- Pull-Request:")
        );
        for locale in [Locale::Es, Locale::Ar, Locale::Hi, Locale::ZhHans] {
            assert!(super::note(locale, &entry, None).contains("stalled -> ready"));
        }
    }

    #[test]
    fn only_what_the_resolver_could_not_solve_is_the_persons() {
        let now = 100_000;
        let stall = |cause, ago| Stall::new(cause, None, now - ago);
        let conflict = stall(StallCause::Conflict, 60);
        // A working copy our own run held: it moves again by itself, shown nowhere.
        let lease = stall(StallCause::LeaseRefused, 60);
        assert_eq!(stuck(None, Some(&lease), true, now), Stuck::Nobody);
        assert_eq!(stuck(None, Some(&lease), false, now), Stuck::Nobody);
        // ... unless it lasts beyond any lease: then something else holds it.
        let held_long = stall(StallCause::LeaseRefused, PASSING_SECS + 1);
        assert_eq!(stuck(None, Some(&held_long), true, now), Stuck::Person);
        // The race of #1493: resolved, its outcome applied, a claim hit the run's lease; the
        // resolver's record already covers the episode.
        let mut done = Entry::queued(&conflict, None, now - 30);
        done.state = State::Resolved;
        assert_eq!(stuck(Some(&done), Some(&lease), true, now), Stuck::Nobody);
        // Resolved, outcome still to be applied: nobody's, it moves within the hour.
        assert_eq!(
            stuck(Some(&done), Some(&conflict), true, now),
            Stuck::Nobody
        );
        // Queued or running: the resolver's.
        let mut entry = Entry::queued(&conflict, None, now);
        assert_eq!(
            stuck(Some(&entry), Some(&conflict), false, now),
            Stuck::Resolver
        );
        // Not tried yet and on: the resolver's; off or out of reach: the person's.
        assert_eq!(stuck(None, Some(&conflict), true, now), Stuck::Resolver);
        assert_eq!(stuck(None, Some(&conflict), false, now), Stuck::Person);
        let login = stall(StallCause::LoginPrompt, 60);
        assert_eq!(stuck(None, Some(&login), true, now), Stuck::Person);
        // Tried and gave up: the person's.
        for state in [State::Asked, State::Stopped, State::Skipped] {
            entry.state = state;
            assert_eq!(
                stuck(Some(&entry), Some(&conflict), true, now),
                Stuck::Person
            );
        }
        // Stuck again with a new cause after it helped once: the person's.
        let later = Stall::new(StallCause::Hung, None, now);
        let mut helped = Entry::queued(&stall(StallCause::Hung, 7200), None, now - 3600);
        helped.state = State::Resolved;
        assert_eq!(stuck(Some(&helped), Some(&later), true, now), Stuck::Person);
    }

    #[test]
    fn an_attempt_skipped_as_moved_on_is_no_record() {
        let dir = tempfile::tempdir().unwrap();
        let stall = Stall::new(StallCause::Conflict, None, 100);
        update(dir.path(), 200, |s| {
            let mut skipped = Entry::queued(&stall, None, 200);
            skipped.state = State::Skipped;
            skipped.reason = Some(MOVED_ON.to_owned());
            s.insert("a/o/r#1".into(), skipped);
            let mut extern_ = Entry::queued(&stall, None, 200);
            extern_.state = State::Skipped;
            extern_.reason = Some("extern".to_owned());
            s.insert("a/o/r#2".into(), extern_);
        })
        .unwrap();
        let all = load(dir.path());
        assert_eq!(all.keys().collect::<Vec<_>>(), ["a/o/r#2"]);
        let snapshot = load_persisted(dir.path());
        assert_eq!(snapshot.len(), 2);
        prune_closed(dir.path(), &["a/o/r#1".into()].into(), &snapshot).unwrap();
        assert_eq!(load_persisted(dir.path()), all);
        // Stuck still: the resolver's again, not the person's.
        assert_eq!(
            stuck(all.get("a/o/r#1"), Some(&stall), true, 400),
            Stuck::Resolver
        );
    }

    #[test]
    fn what_the_resolver_did_shows_once_it_got_the_issue_moving() {
        let stall = Stall::new(StallCause::Conflict, None, 100);
        let mut entry = Entry::queued(&stall, None, 200);
        assert_eq!(done_view(&entry), None);
        entry.state = State::Resolved;
        entry.reason = Some("Merged dev.".to_owned());
        assert_eq!(
            done_view(&entry),
            Some(ResolverDone {
                requeued: false,
                cause: StallCause::Conflict,
                at: entry.at,
                reason: Some("Merged dev.".to_owned()),
            })
        );
        entry.state = State::Asked;
        assert_eq!(done_view(&entry), None);
    }
}
