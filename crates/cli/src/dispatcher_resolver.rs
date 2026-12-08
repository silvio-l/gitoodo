//! The resolver (`docs/orchestrator/resolver.md`): one run of a coding agent for an issue the autopilot
//! gave up on (`stalled`), before a human is asked.
//!
//! * A new stall queues an attempt ([`Dispatcher::resolver_after_stall`]) when the resolver is on for
//!   the repository (global and per-repo switch, Autopilot on). A cause out of an agent's reach
//!   (a sign-in) asks the human right away instead; a stall again soon after the resolver got the
//!   issue moving asks too. Never a second attempt for the same episode.
//! * The backlog sweep ([`Dispatcher::sweep_resolvers`]), at the dispatcher's start and every ten
//!   minutes, queues an attempt for every stuck issue whose trigger was missed (stuck from before
//!   the resolver, or while the dispatcher was down), with the same rules. Those start after the
//!   fresh stalls, oldest stall first, and wait for their turn without asking.
//! * Each round starts queued attempts before any new issue, within the resolver's share of the
//!   system slots ([`Dispatcher::start_resolvers`], [`gitoodo_core::system_slots`]), afterwards in
//!   the slots new work left free; always within the total worker limit and each machine's own
//!   maximum, on any machine that takes the issue (the one it stalled on first), preferring
//!   another agent of the pool than the one that stalled. It skips issues that moved on, carry
//!   `extern`, have an open question or a person's own session.
//! * The run reports its outcome with `gitoodo worker resolved` (resolved, or the blocker passed and
//!   a normal worker goes on): the issue goes back to `ready` with a note. A run that asks a
//!   question parks like a worker. Every other end (exit without outcome, hang, idle, usage
//!   limit, lost twice) asks the human with what was tried ([`gitoodo_core::resolver::question`]).
//!   A person's stop leaves the issue stuck; a pause skips the attempt.
//! * A care-order pull request (`account/repo!N`) never carries `stalled`: its stall record is
//!   the truth ([`Dispatcher::care_stalled`]). The resolver works on its head branch; its success
//!   or a question on it clears the record, so the care order is bound again or waits for the
//!   answer. With the resolver switched off, the person is asked once on the pull request.
//!
//! The record lives in `resolver.json` of the state folder, so a restarted dispatcher (handover)
//! keeps it: a running attempt whose run is gone starts once more, then asks.

use super::{Dispatcher, Event, LOCAL, Meta, Target, now_secs};
use gitoodo_core::agent::AgentKind;
use gitoodo_core::alerts::AlertKind;
use gitoodo_core::orchestration::catalog;
use gitoodo_core::orchestration::config::Config;
use gitoodo_core::orchestration::dispatch::host::{Constraint, Limits, place};
use gitoodo_core::orchestration::dispatch::lease::WorktreeLease;
use gitoodo_core::orchestration::dispatch::pool::Rotation;
use gitoodo_core::orchestration::dispatch::worktree;
use gitoodo_core::orchestration::read_model::{IssueModel, ReadModel, Readiness};
use gitoodo_core::resolver::{self, Decision, Entry, State, Tried};
use gitoodo_core::service_rpc::Flag;
use gitoodo_core::system_slots;
use std::sync::PoisonError;
use std::sync::atomic::Ordering;

/// The dispatcher's start until it knows what the resolver needs (#1422,
/// `docs/orchestrator/resolver.md`, "System slots").
#[derive(Debug, Default)]
pub(crate) struct StartPhase {
    /// Repos (`account/owner/name`) swept during the classifier's first poll.
    pub(super) swept: std::collections::BTreeSet<String>,
    pub(super) reserve: Reserve,
}

/// The system slots kept free of new issues at the start.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Reserve {
    /// Not looked at yet.
    #[default]
    Unset,
    /// Kept since `since` (unix seconds).
    Holding { since: i64 },
    /// The need is known; no slot is kept any more in this run.
    Done,
}

/// Whether the resolver's need is known from `model`: the classifier finished a whole poll in
/// its current run, or it read every repo the resolver may work in (Autopilot and resolver on)
/// since its start. The sweep of the same round has then seen their stuck issues.
pub(crate) fn need_known(config: &Config, model: &ReadModel) -> bool {
    model.polled_at.is_some()
        || resolver_repos(config).all(|(account, repo)| model.polled_at_of(account, repo).is_some())
}

/// The repos the resolver may work in: Autopilot and resolver on.
fn resolver_repos(config: &Config) -> impl Iterator<Item = (&str, &str)> {
    config
        .repos
        .iter()
        .filter(|r| r.state.dispatches() && config.resolver_on(&r.account_id, &r.full_name))
        .map(|r| (r.account_id.as_str(), r.full_name.as_str()))
}

/// Why an issue is not the resolver's to touch, if it is not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Hands {
    /// Free for the resolver.
    Free,
    /// Labelled `extern`: someone outside works on it.
    Extern,
    /// A question to a human is open on it.
    Asked,
    /// A person works on it in their own session.
    Session,
}

impl Hands {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Free => "free",
            Self::Extern => "extern",
            Self::Asked => "asked",
            Self::Session => "session",
        }
    }
}

/// Whether the resolver may touch issue `key` with `labels` (canonical names) while `sessions`
/// lists the issues people work on by hand.
pub(crate) fn hands(
    key: &str,
    labels: &std::collections::BTreeSet<String>,
    sessions: &std::collections::BTreeSet<String>,
) -> Hands {
    if labels.contains("extern") {
        Hands::Extern
    } else if labels.contains(catalog::NEEDS_HUMAN) {
        Hands::Asked
    } else if sessions.contains(key) {
        Hands::Session
    } else {
        Hands::Free
    }
}

/// Whether the repo of the issue `key` was read in `model` after `at` (seconds): only then do its
/// labels show a change made at `at`. Each repo counts on its own (#1422): during the
/// classifier's first poll the repos read so far are fresh, the others not yet.
fn polled_after(model: &ReadModel, key: &str, at: i64) -> bool {
    super::parse_key(key)
        .and_then(|(account, repo, _)| model.polled_at_of(&account, &repo))
        .is_some_and(|polled| polled.unix_timestamp() > at)
}

/// The issue `key` in `model`. Pull-request work keys (`!N`) never match an issue entry.
fn issue_in<'a>(model: &'a ReadModel, key: &str) -> Option<&'a IssueModel> {
    let work = gitoodo_core::work_key::WorkKey::parse(key)?;
    let number = work.issue_number()?;
    model
        .repos
        .iter()
        .find(|r| r.account_id == work.account && r.full_name == work.repo)?
        .issues
        .iter()
        .find(|i| i.number == number)
}

/// Whether `key` names a pull request (`!N`), not an issue.
fn is_pull_key(key: &str) -> bool {
    gitoodo_core::work_key::WorkKey::parse(key).is_some_and(|w| w.item.is_pull())
}

/// Why the sweep leaves a recorded stall, or what it does with it.
fn sweep_decision(
    prior: Option<&Entry>,
    stall: &gitoodo_core::stall::Stall,
    now: i64,
) -> Result<Decision, &'static str> {
    match resolver::sweep(prior, stall, true, now) {
        Some(decision) => Ok(decision),
        None if now - stall.at < resolver::SWEEP_AFTER_SECS => Err("fresh"),
        None if prior.is_some_and(|p| p.state.active()) => Err("active"),
        None if prior.is_some() => Err("tried"),
        None => Err("out_of_reach"),
    }
}

/// How a resolver run ended, as the dispatcher handles it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RunEnd {
    /// It reported an outcome (`gitoodo worker resolved`) or delivered a pull request.
    Reported,
    /// It asked a human itself.
    Asked,
    /// It ended without an outcome; the human is asked with this.
    Failed(Tried),
    /// Its agent's login hit the usage limit: the work is saved on its branch, and the attempt
    /// waits in the queue without costing a start until an agent with usage left can take it.
    Limited(AgentKind, Option<i64>),
    /// A person stopped it: the issue stays stuck.
    Stopped,
    /// A pause or a switched-off repository stopped it: no attempt.
    Paused,
}

impl Dispatcher {
    /// The system slots kept free of new issues this round (#1422): right after the start, the
    /// resolver's need is not known until the classifier read the repos it may work in; until
    /// then the system slots its runs do not use stay free, so a stuck issue found in the first
    /// poll does not wait behind workers that took every slot. Waiting attempts from
    /// `resolver.json` start in them meanwhile. Once the need is known nothing is kept: the
    /// resolver takes its share like in every round ([`system_slots::resolver_room`]), and with
    /// no need the slots are the workers' at once. The total and each machine's maximum hold
    /// throughout.
    pub(super) fn start_reserve(&self, config: &Config, model: &ReadModel) -> u32 {
        let mut start = self.start.lock().unwrap_or_else(PoisonError::into_inner);
        if start.reserve == Reserve::Done {
            return 0;
        }
        let total = config.dispatch.system_slots;
        let known =
            total == 0 || resolver_repos(config).next().is_none() || need_known(config, model);
        let need = self.system_need();
        let now = now_secs();
        let keep = system_slots::start_reserve(total, &need, known);
        match (start.reserve, known) {
            (Reserve::Holding { since }, true) => {
                tracing::info!(
                    event = "dispatch.system_reserve_end",
                    held_s = now - since,
                    resolver_running = need.resolver_running,
                    resolver_waiting = need.resolver_waiting,
                    "the resolver's need is known: the system slots kept at the start are free again"
                );
                start.reserve = Reserve::Done;
            }
            (_, true) => start.reserve = Reserve::Done,
            (Reserve::Unset, false) => {
                let unread = resolver_repos(config)
                    .filter(|(account, repo)| model.polled_at_of(account, repo).is_none())
                    .count();
                tracing::info!(
                    event = "dispatch.system_reserve_start",
                    slots = keep,
                    repos_unread = unread,
                    resolver_running = need.resolver_running,
                    resolver_waiting = need.resolver_waiting,
                    "system slots kept free of new issues until the resolver's need is known"
                );
                start.reserve = Reserve::Holding { since: now };
            }
            _ => {}
        }
        keep
    }

    /// The stall `entry` is about, with the checks that never reported from its record when the
    /// record still holds that stall (#2064): the resolver's prompt names them.
    /// Whether `key` is a stuck care-order pull request (#2374): an active care order with a stall
    /// record. A pull request never carries `stalled` (`flag_meta` labels issues only), so its
    /// record is the truth where an issue's label is.
    pub(super) fn care_stalled(&self, key: &str) -> bool {
        is_pull_key(key)
            && self.care_active(key)
            && gitoodo_core::stall::load(&self.state_dir).contains_key(key)
    }

    /// The person's branch of the active care order of pull request `key`.
    fn care_branch(&self, key: &str) -> Option<String> {
        if !is_pull_key(key) {
            return None;
        }
        gitoodo_core::care_order::book::Book::load(&self.state_dir)
            .get(key)
            .map(|o| o.order.head_branch.clone())
    }

    /// Whether the work item `key` is still stuck as of `model`: an issue by its `stalled` label,
    /// a care-order pull request by its stall record ([`Self::care_stalled`]).
    fn stuck_in(&self, model: &ReadModel, key: &str) -> bool {
        if is_pull_key(key) {
            self.care_stalled(key)
        } else {
            issue_in(model, key).is_some_and(|i| i.readiness == Readiness::Stalled)
        }
    }

    /// A care-order pull request leaves the resolver (it got it moving, or a question is on it):
    /// its stall record goes, so `care_repo` binds the order again, or holds it while the
    /// question is open (`care_has_unanswered_question`). An issue keeps its record (its label
    /// says whether it is stuck).
    fn care_unstall(&self, key: &str) {
        if !is_pull_key(key) {
            return;
        }
        match gitoodo_core::stall::clear(&self.state_dir, key) {
            Ok(()) => {
                tracing::info!(event = "resolver.care_unstalled", issue = %key, "the care order's stall record is cleared");
            }
            Err(err) => {
                tracing::warn!(event = "resolver.care_unstall_failed", issue = %key, error = %err, "the care order's stall record was not cleared");
            }
        }
    }

    /// The title and labels of the stuck care-order pull request `key` from the forge; empty
    /// when the forge does not answer (the run reads the pull request itself).
    async fn care_pull_view(&self, config: &Config, key: &str) -> (String, Vec<String>) {
        let Some(work) = gitoodo_core::work_key::WorkKey::parse(key) else {
            return Default::default();
        };
        let Ok(target) = self.target_for(config, &work.account, &work.repo).await else {
            return Default::default();
        };
        target
            .adapter
            .get_issue(&target.repo, work.number(), work.kind())
            .await
            .map(|i| (i.title, i.labels))
            .unwrap_or_default()
    }

    fn stall_of(&self, key: &str, entry: &Entry) -> gitoodo_core::stall::Stall {
        let stall = entry.stall();
        match gitoodo_core::stall::load(&self.state_dir).remove(key) {
            Some(recorded) if recorded.cause == stall.cause && recorded.at == stall.at => {
                stall.with_checks(recorded.checks)
            }
            _ => stall,
        }
    }

    fn resolvers_dir(&self) -> &std::path::Path {
        &self.state_dir
    }

    /// Changes the resolver records; a failed write is logged.
    fn with_resolvers<R>(&self, change: impl FnOnce(&mut resolver::Resolvers) -> R) -> Option<R> {
        match resolver::update(self.resolvers_dir(), now_secs(), change) {
            Ok(result) => Some(result),
            Err(err) => {
                tracing::error!(event = "resolver.file_unwritable", error = %err, "resolver file not writable");
                None
            }
        }
    }

    /// Puts the resolver's state from its records on the status (the status page's row).
    pub(super) fn publish_resolver(&self) {
        let config = self.last_good_config();
        let enabled = config.as_ref().is_some_and(|c| c.dispatch.resolver);
        let held = self.hub.disk_low.load(std::sync::atomic::Ordering::Relaxed);
        let mut status = resolver::status(
            &resolver::load(self.resolvers_dir()),
            enabled,
            held,
            now_secs(),
            |key| {
                config.as_ref().is_some_and(|c| {
                    super::parse_key(key)
                        .is_some_and(|(account, repo, _)| c.resolver_on(&account, &repo))
                })
            },
        );
        if status.current_host.as_deref() == Some(LOCAL) {
            status.current_host = self.last_good_config().map(|c| c.local_name());
        }
        status.system = *self
            .hub
            .system
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *self
            .hub
            .resolver
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(status);
    }

    /// The resolver runs of this dispatcher whose end is not handled yet.
    fn resolver_runs_mut(&self) -> std::sync::MutexGuard<'_, std::collections::HashSet<String>> {
        self.resolver_runs
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether `meta` is a resolver run: the one running now, or one that reported its outcome
    /// before its process ended.
    pub(super) fn is_resolver(&self, meta: &Meta) -> bool {
        !meta.run_id.is_empty()
            && resolver::load(self.resolvers_dir())
                .get(&meta.key)
                .is_some_and(|e| {
                    e.run_id == meta.run_id
                        && matches!(e.state, State::Running | State::Resolved | State::Requeued)
                })
    }

    /// After `meta`'s issue stalled (the record and the label are written): queues an attempt,
    /// asks the human right away, or leaves it. `true` when the resolver takes it, so the stall's
    /// notice waits for its outcome.
    /// `host` is the worker machine the run ran on, `None` for this computer.
    pub(super) async fn resolver_after_stall(&self, meta: &Meta, host: Option<String>) -> bool {
        let Ok(config) = self.current_config() else {
            return false;
        };
        let now = now_secs();
        let Some(stall) = gitoodo_core::stall::load(&self.state_dir)
            .get(&meta.key)
            .cloned()
        else {
            return false;
        };
        let enabled = config.resolver_on(&meta.account_id, &meta.repo);
        let prior = resolver::load(self.resolvers_dir()).get(&meta.key).cloned();
        let decision = resolver::decide(prior.as_ref(), &stall, enabled, now);
        tracing::info!(event = "resolver.decide", issue = %meta.key, cause = stall.cause.as_str(), reason = stall.reason.map_or("", |r| r.as_str()), decision = ?decision, "resolver decision on a stall");
        let host = host.unwrap_or_else(|| LOCAL.to_owned());
        match decision {
            // A care-order pull request has no `stalled` label anyone would see: with the
            // resolver switched off it would sit forever. The person is asked once instead.
            Decision::Off
                if !enabled
                    && self.care_asks_when_off(&config, &meta.key, prior.as_ref(), &stall) =>
            {
                let mut entry = Entry::queued(&stall, Some(meta.agent), now);
                entry.host = Some(host);
                self.with_resolvers(|s| s.insert(meta.key.clone(), entry));
                self.resolver_ask(&config, &meta.key, Tried::Off).await
            }
            Decision::Off | Decision::Already => false,
            Decision::Solve => {
                let mut entry = Entry::queued(&stall, Some(meta.agent), now);
                entry.host = Some(host);
                entry.again = resolver::again_count(prior.as_ref(), &stall);
                self.with_resolvers(|s| s.insert(meta.key.clone(), entry))
                    .is_some()
            }
            Decision::Ask(tried) => {
                let mut entry = Entry::queued(&stall, Some(meta.agent), now);
                entry.host = Some(host);
                self.with_resolvers(|s| s.insert(meta.key.clone(), entry));
                // The question replaces the stall's notice; without it the notice goes out.
                self.resolver_ask(&config, &meta.key, tried).await
            }
        }
    }

    /// Whether the stuck care-order pull request `key` (stall `stall`, resolver record `prior`)
    /// gets the question of a switched-off resolver: only where the autopilot works, never
    /// twice for the same stall, and never while an attempt of its own is under way.
    fn care_asks_when_off(
        &self,
        config: &Config,
        key: &str,
        prior: Option<&Entry>,
        stall: &gitoodo_core::stall::Stall,
    ) -> bool {
        let Some(work) = gitoodo_core::work_key::WorkKey::parse(key) else {
            return false;
        };
        work.item.is_pull()
            && self.care_stalled(key)
            && config
                .repo(&work.account, &work.repo)
                .is_some_and(|r| r.state.dispatches())
            && !prior.is_some_and(|p| p.state.active() || p.episode >= stall.at)
    }

    /// Asks the human about the stuck issue `key` after `tried`, unless it is not the resolver's
    /// to touch; the record says `asked` (or `skipped`) before anything is posted, so a failed
    /// post never leads to another attempt: the issue then stays stuck as before. `true` when
    /// the question is on the issue.
    async fn resolver_ask(&self, config: &Config, key: &str, tried: Tried) -> bool {
        let Some(work) = gitoodo_core::work_key::WorkKey::parse(key) else {
            return false;
        };
        let (account, repo, item) = (work.account, work.repo, work.item);
        let number = item.number();
        let Some(entry) = resolver::load(self.resolvers_dir()).get(key).cloned() else {
            return false;
        };
        self.resolver_state(key, State::Asked, Some(tried_reason(tried)));
        let Ok(target) = self.target_for(config, &account, &repo).await else {
            tracing::warn!(event = "resolver.ask_failed", issue = %key, reason = "forge", "resolver question not posted");
            self.resolver_state(key, State::Asked, Some(resolver::POST_FAILED));
            return false;
        };
        let issue = target
            .adapter
            .get_issue(&target.repo, number, item.kind())
            .await;
        let (labels, title) = issue
            .as_ref()
            .map(|i| (i.labels.clone(), i.title.clone()))
            .unwrap_or_default();
        let labels = config.profile.labels(&labels);
        let sessions = gitoodo_core::own_session::manual_issues(&gitoodo_core::own_session::dir(
            &self.state_dir,
        ));
        let hold = hands(key, &labels, &sessions);
        let stuck = if item.is_pull() {
            self.care_stalled(key)
        } else {
            labels.contains(catalog::STALLED)
        };
        if hold != Hands::Free || !stuck {
            tracing::info!(event = "resolver.skipped", issue = %key, reason = hold.as_str(), "no resolver question: the issue is not the resolver's");
            self.resolver_state(key, State::Skipped, Some(hold.as_str()));
            return false;
        }
        let to = match config.repo(&account, &repo).and_then(|r| r.human.clone()) {
            Some(human) => human,
            None => target
                .adapter
                .current_user()
                .await
                .map(|u| u.login)
                .unwrap_or_default(),
        };
        let branch = self.care_branch(key).unwrap_or_else(|| {
            worktree::branch_name(&config.dispatch.branch_prefix, number, &title)
        });
        let item = gitoodo_core::work_key::WorkItem::Issue(number);
        let base = target.target_branch_of(item).await.unwrap_or_default();
        // What conflicts, named in the question (#1575): read fresh from the forge, wherever
        // the branch was worked on; `None` (said so in the question) when that fails.
        let conflicts = if resolver::mechanical(entry.cause) {
            self.resolver_conflicts(config, &account, &repo, &branch, &base)
                .await
        } else {
            Some(Vec::new())
        };
        let facts = resolver::AskFacts {
            number,
            episode: entry.episode,
            to,
            cause: entry.cause,
            tried,
            branch,
            base,
            conflicts,
            runs: entry.runs,
            no_result: entry.no_result,
            detail: entry.detail.clone(),
        };
        let locale = config.forge_locale(&account, &repo, &title);
        let block = match resolver::question(&facts, locale) {
            Ok(block) => block,
            Err(err) => {
                tracing::error!(event = "resolver.ask_failed", issue = %key, error = %err, "resolver question not rendered");
                return false;
            }
        };
        match crate::ask_cmd::post_block(key, &block).await {
            Ok(()) => {
                tracing::info!(event = "resolver.asked", issue = %key, tried = ?tried, "the human is asked about the stuck issue");
                // A care-order pull request now waits for the answer to its question.
                self.care_unstall(key);
                let agent = entry
                    .agent
                    .or(entry.stalled_agent)
                    .unwrap_or(AgentKind::ClaudeCode);
                let meta = self.resolver_meta(config, key, &title, agent);
                self.alert(AlertKind::Question, &meta, "the resolver asks a question");
                true
            }
            Err(err) => {
                tracing::warn!(event = "resolver.ask_failed", issue = %key, error = %err, "resolver question not posted");
                self.resolver_state(key, State::Asked, Some(resolver::POST_FAILED));
                false
            }
        }
    }

    /// Sets the state (and a reason) of the record of `key`.
    fn resolver_state(&self, key: &str, state: State, reason: Option<&str>) {
        let now = now_secs();
        self.with_resolvers(|s| {
            if let Some(entry) = s.get_mut(key) {
                entry.state = state;
                entry.at = now;
                if let Some(reason) = reason {
                    entry.reason = Some(resolver::clean_reason(reason));
                }
            }
        });
    }

    /// The run identity of a resolver for work item `key` with `title`.
    fn resolver_meta(&self, config: &Config, key: &str, title: &str, agent: AgentKind) -> Meta {
        let (account, repo, item) = match gitoodo_core::work_key::WorkKey::parse(key) {
            Some(work) => (work.account, work.repo, work.item),
            None => (
                String::new(),
                String::new(),
                gitoodo_core::work_key::WorkItem::Issue(0),
            ),
        };
        let number = item.number();
        let d = &config.dispatch;
        Meta {
            account_id: account,
            repo: repo.clone(),
            number,
            key: key.to_owned(),
            worktree: worktree::worktree_path_for(
                &worktree::expand_home(&d.worktree_root, &super::home()),
                &repo,
                item,
            ),
            // A care-order pull request is worked on the person's own branch.
            branch: self
                .care_branch(key)
                .unwrap_or_else(|| worktree::branch_name(&d.branch_prefix, number, title)),
            lease_id: String::new(),
            worker: format!("gitoodo-{}", self.counter.fetch_add(1, Ordering::Relaxed)),
            agent,
            run_id: gitoodo_core::logging::run::new_run_id(),
            run_started_ms: crate::run_trace::now_ms(),
            // The resolver repairs a stalled issue: never on the smaller model of a small task.
            model_labels: Vec::new(),
        }
    }

    /// The paused dispatcher starts no attempt: the queued ones are skipped and their issues
    /// stay stuck, with "Solve" as before.
    pub(super) fn skip_resolvers(&self, why: &str) {
        let now = now_secs();
        let any = resolver::load(self.resolvers_dir())
            .values()
            .any(|e| e.state == State::Queued);
        if !any {
            return;
        }
        self.with_resolvers(|s| {
            // A backlog attempt never began: the sweep queues it again once dispatching resumes.
            s.retain(|_, e| !(e.state == State::Queued && e.backlog));
            for (key, entry) in s.iter_mut().filter(|(_, e)| e.state == State::Queued) {
                tracing::info!(event = "resolver.skipped", issue = %key, reason = why, "resolver attempt skipped");
                entry.state = State::Skipped;
                entry.reason = Some(why.to_owned());
                entry.at = now;
            }
        });
    }

    /// The disk guard holds new local work: queued attempts stay queued and their hour of waiting
    /// for a place starts again once there is space, so nobody is asked for a full disk.
    pub(super) fn hold_resolvers(&self) {
        let any = resolver::load(self.resolvers_dir())
            .values()
            .any(|e| e.state == State::Queued && !e.backlog);
        if !any {
            return;
        }
        let now = now_secs();
        self.with_resolvers(|s| {
            for entry in s
                .values_mut()
                .filter(|e| e.state == State::Queued && !e.backlog)
            {
                entry.at = now;
            }
        });
        tracing::debug!(
            event = "resolver.disk_hold",
            "disk almost full: resolver attempts wait"
        );
    }

    /// The backlog sweep, at the dispatcher's start and then every [`resolver::SWEEP_EVERY_SECS`]
    /// by the clock, independent of the stall trigger: every stuck issue of a repository with the
    /// resolver on whose stall has no attempt yet gets one queued (oldest stall first), or its
    /// question at once when the cause is out of an agent's reach. A stuck issue without a stall
    /// record (stuck before the records) gets one written first, cause unknown
    /// ([`gitoodo_core::stall::Stall::unrecorded`]), so it gets its one attempt like any other.
    /// One log line per sweep.
    ///
    /// During the classifier's first poll each repo is swept once as soon as it was read
    /// (#1422), so its stuck issues are known before its slots are given away; the first whole
    /// poll then sweeps everything (a repo swept already finds its attempts and leaves them).
    pub(super) async fn sweep_resolvers(&self, config: &Config, model: &ReadModel) {
        if !model.any_fresh() {
            return;
        }
        let now = now_secs();
        if model.polled_at.is_none() {
            let fresh: Vec<_> = {
                let mut start = self.start.lock().unwrap_or_else(PoisonError::into_inner);
                model
                    .repos
                    .iter()
                    .filter(|r| r.polled_at.is_some() && start.swept.insert(r.key()))
                    .cloned()
                    .collect()
            };
            if !fresh.is_empty() {
                let part = ReadModel {
                    polled_at: None,
                    repos: fresh,
                    release_only: Vec::new(),
                };
                self.sweep_now(config, &part, now).await;
            }
            return;
        }
        {
            let mut last = self
                .resolver_swept
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if last.is_some_and(|at| now - at < resolver::SWEEP_EVERY_SECS) {
                return;
            }
            *last = Some(now);
        }
        self.sweep_now(config, model, now).await;
    }

    /// One sweep at `now` ([`Self::sweep_resolvers`]).
    async fn sweep_now(&self, config: &Config, model: &ReadModel, now: i64) {
        let stalls = gitoodo_core::stall::load(&self.state_dir);
        let records = resolver::load(self.resolvers_dir());
        let sessions = gitoodo_core::own_session::manual_issues(&gitoodo_core::own_session::dir(
            &self.state_dir,
        ));
        let mut found = 0u32;
        let mut skipped: std::collections::BTreeMap<&'static str, u32> =
            std::collections::BTreeMap::new();
        let mut take = Vec::new();
        let mut unrecorded = Vec::new();
        for repo in &model.repos {
            for issue in repo
                .issues
                .iter()
                .filter(|i| i.readiness == Readiness::Stalled)
            {
                found += 1;
                let key = format!("{}/{}#{}", repo.account_id, repo.full_name, issue.number);
                let hold = hands(&key, &config.profile.labels(&issue.labels), &sessions);
                let why = if !config.resolver_on(&repo.account_id, &repo.full_name) {
                    Some("off")
                } else if hold != Hands::Free {
                    Some(hold.as_str())
                } else if let Some(stall) = stalls.get(&key) {
                    match sweep_decision(records.get(&key), stall, now) {
                        Ok(decision) => {
                            take.push((key, stall.clone(), decision));
                            None
                        }
                        Err(why) => Some(why),
                    }
                } else if let Some(prior) = records.get(&key) {
                    // The resolver had it already (its stall record is gone): never twice.
                    Some(if prior.state.active() {
                        "active"
                    } else {
                        "tried"
                    })
                } else {
                    // Stuck without a recorded cause (older than the stall records): a record
                    // is written below, and the resolver works the cause out itself.
                    unrecorded.push(key);
                    None
                };
                if let Some(why) = why {
                    *skipped.entry(why).or_default() += 1;
                }
            }
        }
        // Care-order pull requests carry no `stalled` label: their stall records say they are
        // stuck ([`Self::care_stalled`]), in the repos this sweep read.
        for (key, stall) in &stalls {
            let Some(work) = gitoodo_core::work_key::WorkKey::parse(key) else {
                continue;
            };
            if !work.item.is_pull()
                || !model
                    .repos
                    .iter()
                    .any(|r| r.account_id == work.account && r.full_name == work.repo)
                || !self.care_active(key)
            {
                continue;
            }
            found += 1;
            let prior = records.get(key);
            let why = if !config.resolver_on(&work.account, &work.repo) {
                if now - stall.at >= resolver::SWEEP_AFTER_SECS
                    && self.care_asks_when_off(config, key, prior, stall)
                {
                    take.push((key.clone(), stall.clone(), Decision::Ask(Tried::Off)));
                    None
                } else {
                    Some("off")
                }
            } else {
                match hands(key, &std::collections::BTreeSet::new(), &sessions) {
                    Hands::Free => match sweep_decision(prior, stall, now) {
                        Ok(decision) => {
                            take.push((key.clone(), stall.clone(), decision));
                            None
                        }
                        Err(why) => Some(why),
                    },
                    other => Some(other.as_str()),
                }
            };
            if let Some(why) = why {
                *skipped.entry(why).or_default() += 1;
            }
        }
        let mut recorded = 0u32;
        for key in unrecorded {
            let stall = self.record_unknown_stall(config, &key, now).await;
            recorded += 1;
            match resolver::sweep(None, &stall, true, now) {
                Some(decision) => take.push((key, stall, decision)),
                None => *skipped.entry("fresh").or_default() += 1,
            }
        }
        take.sort_by_key(|(_, stall, _)| stall.at);
        let (mut queued, mut asked) = (0u32, 0u32);
        for (key, stall, decision) in take {
            let mut entry = Entry::queued(&stall, None, now);
            entry.backlog = true;
            if self
                .with_resolvers(|s| s.insert(key.clone(), entry))
                .is_none()
            {
                continue;
            }
            if let Decision::Ask(tried) = decision {
                asked += 1;
                self.resolver_ask(config, &key, tried).await;
            } else {
                queued += 1;
            }
        }
        let skipped = skipped
            .iter()
            .map(|(why, n)| format!("{why}={n}"))
            .collect::<Vec<_>>()
            .join(",");
        tracing::info!(event = "resolver.sweep", found, queued, asked, recorded, skipped = %skipped, "resolver backlog sweep");
    }

    /// Writes the stall record of the stuck issue `key` that has none: cause unknown, stalled
    /// when the issue last changed on the forge, `now` when the forge does not answer. The
    /// record makes the attempt one like every other: the next sweep finds it and the
    /// resolver's entry, and leaves the issue.
    async fn record_unknown_stall(
        &self,
        config: &Config,
        key: &str,
        now: i64,
    ) -> gitoodo_core::stall::Stall {
        let mut updated_at = None;
        if let Some(work) = gitoodo_core::work_key::WorkKey::parse(key)
            && let Ok(target) = self.target_for(config, &work.account, &work.repo).await
            && let Ok(issue) = target
                .adapter
                .get_issue(&target.repo, work.number(), work.kind())
                .await
        {
            updated_at = Some(issue.updated_at.unix_timestamp());
        }
        let stall = gitoodo_core::stall::Stall::unrecorded(updated_at, now);
        let (dir, record_key, record) = (self.state_dir.clone(), key.to_owned(), stall.clone());
        let written = tokio::task::spawn_blocking(move || {
            gitoodo_core::stall::record(&dir, &record_key, record)
        })
        .await;
        if !matches!(written, Ok(Ok(()))) {
            tracing::warn!(event = "resolver.stall_unwritten", issue = %key, "stall record of a stuck issue not written");
        }
        tracing::info!(event = "resolver.stall_recorded", issue = %key, cause = "unknown", at = stall.at, "stuck issue without a record: recorded, cause unknown");
        stall
    }

    /// Starts queued attempts, each on a machine with a free slot within the total of `slots`
    /// and that machine's own maximum: `ahead` (before any new issue) only within the
    /// resolver's share of the system slots ([`system_slots::resolver_room`]), settling first
    /// the attempts whose run was lost (a restarted dispatcher) or whose outcome is not applied
    /// yet and asking about fresh stalls that waited too long; afterwards in the slots new work
    /// left free. Fresh stalls go first, then the backlog's, oldest stall first; the backlog
    /// waits for its turn without asking anyone.
    pub(super) async fn start_resolvers(
        &self,
        config: &Config,
        model: &ReadModel,
        limits: &Limits,
        agents: (AgentKind, bool),
        slots: u32,
        ahead: bool,
    ) {
        if !model.any_fresh() {
            return;
        }
        // The system slots in force before the first start of the round.
        self.note_system_slots(config);
        let room = if ahead {
            self.settle_resolvers(config, model).await;
            system_slots::resolver_room(config.dispatch.system_slots, &self.system_need())
        } else {
            u32::MAX
        };
        self.start_queued(config, model, limits, agents, slots, (room, ahead))
            .await;
    }

    /// The watchdog's end of a hung resolver run (no output and no change in its working copy for
    /// the hang timeout): its work is saved, its slot is free already, and the attempt starts
    /// once more, on another machine when one takes it. `false` once its starts are used up:
    /// then the human is asked.
    async fn resolver_retry_hung(&self, meta: &Meta, cause: &str) -> bool {
        let again = self.with_resolvers(|s| {
            s.get_mut(&meta.key).is_some_and(|e| {
                let queued = resolver::retry_after_hang(e, &meta.run_id, now_secs());
                if queued && cause == "provider_unavailable" {
                    e.reason = Some(Tried::ProviderUnavailable.reason().into());
                }
                queued
            })
        });
        if again != Some(true) {
            return false;
        }
        // A run here leaves its working copy here: committed and pushed, the next run (on any
        // machine) goes on from it.
        let saved = self.save_idle_work(meta, super::idle::WIP_IDLE).await;
        tracing::info!(event = "resolver.requeued", issue = %meta.key, run_id = %meta.run_id, cause, saved = ?saved, "the resolver run hung or ended at once; it starts once more, on another machine when one takes it");
        true
    }

    /// What the resolver needs now ([`system_slots::Need`]): its runs and waiting attempts.
    pub(super) fn system_need(&self) -> system_slots::Need {
        let entries = resolver::load(self.resolvers_dir());
        let now = now_secs();
        let count = |state: State| {
            u32::try_from(
                entries
                    .values()
                    .filter(|e| e.state == state && !resolver::waiting_for_provider(e, now))
                    .count(),
            )
            .unwrap_or(u32::MAX)
        };
        system_slots::Need {
            resolver_running: count(State::Running),
            resolver_waiting: count(State::Queued),
        }
    }

    /// Keeps the system slots in use for the status page's details.
    pub(super) fn note_system_slots(&self, config: &Config) {
        let total = config.dispatch.system_slots;
        let need = self.system_need();
        self.hub.set_system(gitoodo_core::step_status::SystemSlots {
            total,
            used: need.used(total),
        });
    }

    /// Starts queued attempts, at most `room`, fresh stalls first; `ahead` asks about the fresh
    /// ones that waited too long ([`Self::start_resolvers`]).
    async fn start_queued(
        &self,
        config: &Config,
        model: &ReadModel,
        limits: &Limits,
        agents: (AgentKind, bool),
        slots: u32,
        (room, ahead): (u32, bool),
    ) {
        let mut started = 0u32;
        let now = now_secs();
        let mut queued: Vec<(String, Entry)> = resolver::load(self.resolvers_dir())
            .into_iter()
            .filter(|(_, e)| e.state == State::Queued)
            .collect();
        if queued.is_empty() {
            return;
        }
        // Check this machine's logins before placing a resolver run, as `start_in` does for
        // workers (cached for 60 s, #2434).
        self.check_local_logins(config).await;
        queued.sort_by_key(|(_, e)| (e.backlog, e.episode));
        let sessions = gitoodo_core::own_session::manual_issues(&gitoodo_core::own_session::dir(
            &self.state_dir,
        ));
        for (key, entry) in queued {
            let backlog = entry.backlog;
            let Some((account, repo, _)) = super::parse_key(&key) else {
                continue;
            };
            // The issue's labels as of a poll from before its stall still say `in-progress`:
            // wait for a poll that saw the stall before reading anything from them.
            if !polled_after(model, &key, entry.at) {
                continue;
            }
            // The stuck item's title and labels: an issue's from the poll, a stuck care-order
            // pull request's (no `stalled` label, its record says it) from the forge.
            let item = if !config.resolver_on(&account, &repo) {
                None
            } else if is_pull_key(&key) {
                if self.care_stalled(&key) {
                    Some(self.care_pull_view(config, &key).await)
                } else {
                    None
                }
            } else {
                issue_in(model, &key)
                    .filter(|i| i.readiness == Readiness::Stalled)
                    .map(|i| (i.title.clone(), i.labels.clone()))
            };
            let skip = if !config.resolver_on(&account, &repo) {
                Some("off")
            } else {
                match &item {
                    Some((_, labels)) => {
                        match hands(&key, &config.profile.labels(labels), &sessions) {
                            Hands::Free => None,
                            other => Some(other.as_str()),
                        }
                    }
                    None => Some("moved_on"),
                }
            };
            if let Some(why) = skip {
                tracing::info!(event = "resolver.skipped", issue = %key, reason = why, backlog, "resolver attempt skipped");
                if (backlog && why == "off") || why == "moved_on" {
                    // Never began: switched on again, the sweep queues it anew. An issue that moved
                    // on keeps no record either: stuck again (or read too early), the sweep takes
                    // it up, never "the person's" for an attempt that did not happen (#1493).
                    self.with_resolvers(|s| s.remove(&key));
                } else {
                    self.resolver_state(&key, State::Skipped, Some(why));
                }
                continue;
            }
            let Some((title, labels)) = item else {
                continue;
            };
            if self.has_active_work(&key) || resolver::waiting_for_provider(&entry, now) {
                continue;
            }
            if ahead && !backlog && now - entry.at > resolver::QUEUE_TIMEOUT_SECS {
                self.resolver_ask(config, &key, Tried::NoSlot).await;
                continue;
            }
            if started >= room {
                return;
            }
            // Within the total like every run (#1531): the system slots give the resolver the
            // next free slot ahead of new issues, never one on top.
            if self.global_count() >= slots {
                tracing::debug!(event = "resolver.waits", issue = %key, backlog, "no free slot for the resolver");
                return;
            }
            let Some((agent, host, rotation)) =
                self.resolver_place(config, limits, agents, (&key, &entry), &labels)
            else {
                tracing::debug!(event = "resolver.waits", issue = %key, backlog, "no machine takes the resolver now");
                continue;
            };
            self.begin_resolver(config, &key, &title, (agent, &host, rotation), &entry)
                .await;
            started += 1;
        }
    }

    /// The agent and machine of a resolver run: any machine with a free slot within its own
    /// maximum that takes the issue under its `os:`/`host:` labels, by the same choice, sign-in
    /// and tool checks as a worker's, the one it stalled on first (its worktree is there).
    /// The agent follows the worker distribution's turns like a worker's start, among the
    /// agents other than the one that stalled when one of them can start, else among all; the
    /// returned turns are committed once the run starts. Without a distribution the AI
    /// settings' agent runs it.
    fn resolver_place(
        &self,
        config: &Config,
        limits: &Limits,
        (default_agent, agent_missing): (AgentKind, bool),
        (key, entry): (&str, &Entry),
        item_labels: &[String],
    ) -> Option<(AgentKind, String, Option<Rotation>)> {
        let (account, repo, _) = super::parse_key(key).unwrap_or_default();
        let labels = Constraint::from_labels_with(item_labels, &config.platform_aliases)
            .preferring(&self.tools_needed_by(&account, &repo))
            .building(self.hub.build_room().expected(&repo))
            .held_on(self.repo_held_on(&repo));
        let there = entry
            .host
            .clone()
            .filter(|_| !labels.is_pinned())
            .map(|host| Constraint {
                host: Some(host),
                ..labels.clone()
            });
        let count = self.global_count();
        let hung_on = entry.hung_on.as_deref();
        // The same usage gate as a worker's (`next_host`): a login whose usage is not known,
        // or is known spent, takes no resolver either. A resolver let through on unknown usage
        // sat at a Codex limit notice for 45 minutes while it read "working".
        let strict = |agent: AgentKind| {
            config
                .dispatch
                .worker_pool
                .map_or(agent == AgentKind::Codex, |pool| pool.pause_unknown_usage)
        };
        let takes = |agent: AgentKind, missing: bool| {
            if !self.agent_room(config, agent, Some(key)) {
                return None;
            }
            let hosts = self.candidates(config, agent, strict(agent), missing);
            // Another machine than the one its last run hung on first, that one only if no
            // other takes it.
            let others: Vec<_> = hosts
                .iter()
                .filter(|h| Some(h.id.as_str()) != hung_on)
                .cloned()
                .collect();
            [others.as_slice(), hosts.as_slice()]
                .iter()
                .find_map(|hosts| {
                    there
                        .iter()
                        .filter(|_| hung_on.is_none())
                        .chain(std::iter::once(&labels))
                        .find_map(|c| place(hosts, c, count, limits).ok().map(|h| h.id.clone()))
                })
        };
        if let Some(pool) = config.dispatch.worker_pool {
            // The worker distribution's turn, like a worker's start (`next_host`): each agent
            // with a machine that takes the run is available, the one that stalled only when no
            // other is (it may stall the same way). Committed once the run starts.
            let hosts = AgentKind::ALL.map(|agent| takes(agent, false));
            let available = hosts.each_ref().map(Option::is_some);
            let mut others = available;
            for (i, agent) in AgentKind::ALL.into_iter().enumerate() {
                others[i] &= Some(agent) != entry.stalled_agent;
            }
            let shares = pool.weights().unwrap_or_default();
            let other_ready = others
                .iter()
                .zip(shares)
                .any(|(ok, share)| *ok && share > 0);
            let current = self
                .hub
                .rotation
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone();
            // Without redistribution the turn may fall on the agent that stalled: then it takes
            // the run after all rather than none.
            let turn = |mask| {
                let mut rotation = current.clone();
                rotation.next(pool, mask).map(|agent| (agent, rotation))
            };
            let (agent, rotation) = other_ready
                .then(|| turn(others))
                .flatten()
                .or_else(|| turn(available))?;
            let index = AgentKind::ALL.iter().position(|kind| *kind == agent)?;
            let host = hosts[index].clone()?;
            return Some((agent, host, Some(rotation)));
        }
        takes(default_agent, agent_missing).map(|host| (default_agent, host, None))
    }

    /// Starts the resolver run of `key` with `agent` on `host`.
    async fn begin_resolver(
        &self,
        config: &Config,
        key: &str,
        title: &str,
        (agent, host, rotation): (AgentKind, &str, Option<Rotation>),
        entry: &Entry,
    ) {
        // Its slot of the total first, held until the run counts by itself (#1531).
        let Some(_slot) =
            self.reserve_worker(key, agent, config.dispatch.max_workers, Some(config))
        else {
            return;
        };
        let meta = self.resolver_meta(config, key, title, agent);
        let run = meta.run().on(host);
        let held = WorktreeLease {
            work: key.to_owned(),
            host: host.to_owned(),
            worker: meta.worker.clone(),
            branch: meta.branch.clone(),
            worktree: meta.worktree.display().to_string(),
            acquired_at: 0,
            renewed_at: 0,
            expires_at: 0,
            run_id: meta.run_id.clone(),
            owner: Some(self.owner.clone()),
        };
        let (ttl, grace) = (
            u64::from(config.lease_seconds),
            config.dispatch.lease_grace_seconds,
        );
        self.settle_remote_parks();
        if let Err(err) = self.acquire_lease(held, now_secs(), ttl, grace) {
            // Another run holds the working copy: the resolver waits for the next round.
            tracing::info!(event = "resolver.lease_wait", issue = %key, error = %err, "the worktree is held; the resolver waits");
            return;
        }
        let now = now_secs();
        let started = self.with_resolvers(|s| match s.get_mut(key) {
            Some(e) if e.state == State::Queued => {
                e.state = State::Running;
                e.run_id = meta.run_id.clone();
                e.agent = Some(agent);
                e.starts += 1;
                e.at = now;
                e.ran_on = Some(host.to_owned());
                e.usage = None;
                e.reason = None;
                true
            }
            _ => false,
        });
        if started != Some(true) {
            self.release_lease(key);
            return;
        }
        self.resolver_runs_mut().insert(meta.run_id.clone());
        // A resolver run is a start of the worker distribution like a worker's.
        if let Some(rotation) = rotation {
            self.commit_rotation(rotation);
        }
        tracing::info!(event = "resolver.start", issue = %key, run_id = %meta.run_id, agent = resolver::agent_name(agent), host = %host, cause = entry.cause.as_str(), "resolver starts on the stuck issue");
        let (prompt, inputs) = self
            .resolver_prompt(config, &meta, title, entry, host)
            .await;
        let launched = if host == LOCAL {
            // The local files the issue names, as its workers had them (#1585).
            if let Some(inputs) = inputs.filter(|i| !i.entries.is_empty()) {
                self.place_inputs(config, &meta, &run, inputs, true).await;
            }
            self.launch_local(config, &meta, &run, true, || {
                self.spec_prompted(config, &meta, &prompt, LOCAL)
            })
            .await
            .map_err(|(_, err)| err)
        } else {
            match self.spec_prompted(config, &meta, &prompt, host) {
                Ok(spec) => match self
                    .launch_remote(config, &meta, spec, host, inputs.as_ref())
                    .await
                {
                    Ok(()) => Ok(()),
                    Err(super::RemoteStart::Gone) => Err("the machine is gone".to_owned()),
                    // Its update is under way (#1463): no fault, the run starts elsewhere.
                    Err(super::RemoteStart::Held) => {
                        Err("the worker machine takes up its update first".to_owned())
                    }
                    // The renewed sign-in is on its way there (#1673): no fault either.
                    Err(super::RemoteStart::Renewing) => Err(
                        "the worker machine waits for this computer's renewed sign-in".to_owned(),
                    ),
                    Err(super::RemoteStart::Inputs(err)) => Err(err),
                    Err(super::RemoteStart::Fault(kind, err)) => {
                        // The machine is paused like after any failed start; the stuck issue
                        // stays as it is.
                        self.start_fault(host, kind, &err, agent, &meta.repo);
                        Err(err)
                    }
                },
                Err(err) => Err(err),
            }
        };
        if launched.is_ok() && host == LOCAL {
            self.hub.end_on_hang(key, config.dispatch.max_restarts);
        }
        if let Err(err) = launched {
            tracing::warn!(event = "resolver.start_failed", issue = %key, host = %host, error = %err, "the resolver run did not start");
            self.resolver_runs_mut().remove(&meta.run_id);
            self.end_run(&meta, "start_failed");
            self.release_lease(key);
            self.resolver_lost(config, key).await;
        }
    }

    /// A resolver run on a worker machine ended there (`poll_remote`): with the outcome it
    /// reported there (`gitoodo worker resolved`, sent along with its exit), or as a local run's
    /// end would be (an exit with a delivered pull request is reported; a hang, an idle end
    /// or a usage limit ask the human).
    pub(super) async fn resolver_remote_ended(
        &self,
        meta: Meta,
        code: Option<u32>,
        hung: bool,
        ended: Option<(gitoodo_core::dispatcher_rpc::RunEnding, Option<i64>)>,
        resolved: Option<gitoodo_core::dispatcher_rpc::ResolverReport>,
    ) {
        use gitoodo_core::dispatcher_rpc::RunEnding;
        if let Some(report) = resolved {
            // An `--obsolete` that does not hold as a commit id still counts as resolved.
            let outcome = resolver::Outcome::reported(report.requeue, report.obsolete.as_deref())
                .unwrap_or(if report.requeue {
                    resolver::Outcome::Requeued
                } else {
                    resolver::Outcome::Resolved
                });
            if resolver::report(
                &self.state_dir,
                &meta.key,
                &meta.run_id,
                outcome,
                &report.reason,
                now_secs(),
            )
            .is_ok()
            {
                tracing::info!(event = "resolver.outcome", issue = %meta.key, run_id = %meta.run_id, requeue = report.requeue, "resolver reported its outcome");
            }
        }
        tracing::info!(event = "resolver.exit", issue = %meta.key, code = ?code, ended = ?ended, hung, "resolver run on a worker machine ended");
        let end = if hung {
            RunEnd::Failed(Tried::Hung(meta.agent))
        } else if self.resolver_reported(&meta) || self.resolver_delivered(&meta).await {
            RunEnd::Reported
        } else if let Some((RunEnding::Limited, until)) = ended {
            RunEnd::Limited(meta.agent, until)
        } else {
            resolver_exit(meta.agent, code)
        };
        self.resolver_finish(&meta, end).await;
    }

    async fn resolver_house_rules(
        &self,
        target: &Target,
        meta: &Meta,
    ) -> Option<gitoodo_core::pr_care::Found> {
        if meta.work().is_pull() {
            return self.pull_house_rules(target, meta, meta.number).await;
        }
        let pulls = target.adapter.open_pulls(&target.repo).await.ok()?;
        if let Some(pull) = gitoodo_core::worker_pr::pull_from_branch(&pulls, &meta.branch) {
            return self.pull_house_rules(target, meta, pull.number).await;
        }
        let base = target.target_branch_of(meta.work()).await?;
        self.house_rules(target, meta, &base).await
    }

    /// The resolver's prompt for `meta`: the facts of the stall and the issue's brief, with the
    /// local inputs the issue names first; and those inputs, to place or send along (#1585).
    async fn resolver_prompt(
        &self,
        config: &Config,
        meta: &Meta,
        title: &str,
        entry: &Entry,
        place: &str,
    ) -> (String, Option<gitoodo_core::inputs::Resolved>) {
        let issue = match self.target_for(config, &meta.account_id, &meta.repo).await {
            Ok(target) => target
                .adapter
                .get_issue(&target.repo, meta.number, meta.kind())
                .await
                .ok(),
            Err(_) => None,
        };
        let stall = self.stall_of(&meta.key, entry);
        // A care-order pull request's title comes from this read when the start had none.
        let title = match &issue {
            Some(issue) if title.is_empty() => issue.title.clone(),
            _ => title.to_owned(),
        };
        let (brief, inputs) = match issue {
            Some(issue) => {
                let mut brief = self.brief_for(config, meta, &issue, place).await;
                // A run that brings the branch onto its base reads the house rules (#2137).
                if matches!(
                    stall.cause,
                    gitoodo_core::stall::StallCause::Conflict
                        | gitoodo_core::stall::StallCause::UpdateFailed
                        | gitoodo_core::stall::StallCause::BaseMoving
                ) && !brief.contains(gitoodo_core::pr_care::BRIEF_HEADING)
                    && let Ok(target) = self.target_for(config, &meta.account_id, &meta.repo).await
                    && let Some(found) = self.resolver_house_rules(&target, meta).await
                {
                    brief = format!(
                        "{}\n\n{brief}",
                        gitoodo_core::pr_care::brief_section(
                            &found,
                            gitoodo_core::pr_care::Run::Conflict
                        )
                    );
                }
                let (section, inputs) = self
                    .inputs_for_run(config, meta, &issue.body, place == LOCAL)
                    .await;
                if section.is_empty() {
                    (brief, inputs)
                } else {
                    (format!("{section}\n\n{brief}"), inputs)
                }
            }
            None => (String::new(), None),
        };
        let tail = gitoodo_core::paths::log_dir()
            .map(|dir| gitoodo_core::stall_solve::last_screen(&dir, &meta.key))
            .unwrap_or_default();
        let base = match self.issue_target(config, meta).await {
            Ok(Some(branch)) => branch,
            Ok(None) => {
                self.target_base_in(config, &meta.account_id, &meta.repo, &meta.worktree)
                    .await
            }
            Err(_) => String::new(),
        };
        let conflicts = if meta.worktree.exists() && !base.is_empty() {
            let (dir, base, branch) = (meta.worktree.clone(), base.clone(), meta.branch.clone());
            tokio::task::spawn_blocking(move || {
                gitoodo_core::stall_solve::conflicts(&dir, &base, &branch)
            })
            .await
            .unwrap_or_default()
        } else {
            Vec::new()
        };
        let host = entry.host.as_deref().map(|h| {
            if h == LOCAL {
                "this computer".to_owned()
            } else {
                h.to_owned()
            }
        });
        let facts = resolver::ResolverFacts {
            number: meta.number,
            repo: meta.repo.clone(),
            title,
            branch: meta.branch.clone(),
            base,
            stall: Some(stall),
            host,
            stalled_agent: entry.stalled_agent,
            tail,
            conflicts,
            remote: place != LOCAL,
        };
        (resolver::prompt(&facts, &brief), inputs)
    }

    /// The resolver run of `meta` on a worker machine asked a question there
    /// (`settle_remote_parks`): the attempt waits for the answer like a local one's.
    pub(super) fn resolver_asked(&self, meta: &Meta) {
        tracing::info!(event = "resolver.end", issue = %meta.key, run_id = %meta.run_id, result = "parked", "resolver run ended");
        self.resolver_runs_mut().remove(&meta.run_id);
        gitoodo_core::desktop_wait::clear(&self.state_dir, &meta.key);
        self.resolver_state(&meta.key, State::Asked, None);
        self.care_unstall(&meta.key);
    }

    /// The resolver run of `meta` was ended for its machine's update (`drain_for_updates`): the
    /// attempt goes back into the queue without costing a start and starts again like any
    /// waiting one, in a system slot within the limits, on any machine with room.
    pub(super) fn resolver_drained(&self, meta: &Meta) {
        self.resolver_runs_mut().remove(&meta.run_id);
        self.release_lease(&meta.key);
        let now = now_secs();
        let queued = self.with_resolvers(|s| match s.get_mut(&meta.key) {
            Some(e) if e.state == State::Running && e.run_id == meta.run_id => {
                e.state = State::Queued;
                e.run_id.clear();
                e.starts = e.starts.saturating_sub(1);
                e.at = now;
                true
            }
            _ => false,
        });
        if queued == Some(true) {
            tracing::info!(event = "resolver.requeued", issue = %meta.key, cause = "machine_update", "the resolver run was ended for its machine's update; it starts again in a free slot");
        }
    }

    /// The resolver run of `meta` on `host` sat at a screen its agent cannot pass alone (`cause`:
    /// the sign-in or a start confirmation) and was stopped there (#1562): it never began, so it
    /// is no attempt. The machine is paused for that agent like after a worker's blocked start
    /// (a start confirmation holds only the repository there, [`Self::start_fault`]),
    /// and the attempt goes back into the queue without costing a start, for another machine
    /// first (`hung_on`), without asking anyone.
    pub(super) async fn resolver_blocked(
        &self,
        meta: &Meta,
        host: &str,
        cause: gitoodo_core::stall::StallCause,
    ) {
        if cause == gitoodo_core::stall::StallCause::LoginPrompt {
            if host == LOCAL {
                match meta.agent {
                    AgentKind::ClaudeCode => self.hub.note_claude_login(true),
                    AgentKind::Codex => self.hub.codex_signed_out(),
                    AgentKind::Antigravity => self.hub.antigravity_signed_out(),
                    AgentKind::Gemini | AgentKind::OpenCode | AgentKind::Pi | AgentKind::Acp => {}
                }
            } else {
                self.fleet.refuse_agent(host, meta.agent, now_secs());
            }
        }
        if let Some((kind, reason)) =
            gitoodo_core::orchestration::dispatch::fault::blocked_start(meta.agent, cause)
        {
            self.start_fault(host, kind, &reason, meta.agent, &meta.repo);
        }
        let queued = self.with_resolvers(|s| {
            s.get_mut(&meta.key)
                .is_some_and(|e| resolver::requeue_blocked(e, &meta.run_id, host, now_secs()))
        });
        if queued != Some(true) {
            // Blocked there again and no other machine took it: the person signs in first.
            self.resolver_finish(meta, RunEnd::Failed(Tried::OutOfReach))
                .await;
            return;
        }
        tracing::info!(event = "resolver.end", issue = %meta.key, run_id = %meta.run_id, result = "start_blocked", "resolver run ended");
        self.end_run(meta, "start_blocked");
        gitoodo_core::desktop_wait::clear(&self.state_dir, &meta.key);
        self.resolver_runs_mut().remove(&meta.run_id);
        self.release_lease(&meta.key);
        tracing::info!(event = "resolver.requeued", issue = %meta.key, cause = cause.as_str(), host = %host, "the resolver run sat at a screen its agent cannot pass there; it starts again on another machine or with another agent");
    }

    /// The resolver run of `meta` stopped at `agent`'s usage limit, its work saved on the
    /// branch: no question, no fault. The attempt goes back into the queue without costing a
    /// start and waits like a backlog attempt (no timeout asks anyone) until the usage gate lets
    /// an agent start, another agent of the pool first, else this one after its reset.
    fn resolver_wait_for_usage(&self, meta: &Meta, agent: AgentKind, until: Option<i64>) {
        let now = now_secs();
        let queued = self.with_resolvers(|s| match s.get_mut(&meta.key) {
            Some(e) if e.state == State::Running && e.run_id == meta.run_id => {
                e.state = State::Queued;
                e.run_id.clear();
                e.starts = e.starts.saturating_sub(1);
                e.stalled_agent = Some(agent);
                e.backlog = true;
                e.at = now;
                e.usage = Some(resolver::UsageWait {
                    until,
                    host_time: false,
                });
                e.reason = Some(resolver::clean_reason("it waits for usage"));
                true
            }
            _ => false,
        });
        if queued == Some(true) {
            tracing::info!(event = "resolver.requeued", issue = %meta.key, cause = "usage_limit", agent = resolver::agent_name(agent), "the resolver run stopped at its usage limit; it starts again once an agent has usage left");
        }
    }

    /// The reset the attempt for `key` waits for was read in this computer's time: the worker
    /// machine named none and reported no zone (an older satellite, #1539); the status says so.
    pub(super) fn resolver_usage_in_host_time(&self, key: &str) {
        self.with_resolvers(|s| {
            if let Some(usage) = s.get_mut(key).and_then(|e| e.usage.as_mut())
                && usage.until.is_some()
            {
                usage.host_time = true;
            }
        });
    }

    /// The run of the attempt for `key` is gone without an outcome (its start failed, or the
    /// dispatcher was restarted without it): it starts once more, then the human is asked.
    async fn resolver_lost(&self, config: &Config, key: &str) {
        let now = now_secs();
        let again = self.with_resolvers(|s| match s.get_mut(key) {
            Some(e) if e.starts < resolver::MAX_STARTS => {
                e.state = State::Queued;
                e.run_id.clear();
                e.at = now;
                true
            }
            _ => false,
        });
        if again == Some(true) {
            tracing::info!(event = "resolver.requeued", issue = %key, "the resolver run was lost; it starts once more");
        } else {
            self.resolver_ask(config, key, Tried::Interrupted).await;
        }
    }

    /// Attempts that need the dispatcher once more: a running one whose run is gone (after a
    /// restart, once the recovery ran), and one whose reported outcome was not applied (the
    /// dispatcher ended between the report and the run's end).
    async fn settle_resolvers(&self, config: &Config, model: &ReadModel) {
        if !self.recovered.load(Ordering::Relaxed) {
            return;
        }
        let records = resolver::load(self.resolvers_dir());
        let held = self.held_leases(now_secs());
        for (key, entry) in records {
            if self.has_active_work(&key) {
                // A run taken over from the previous dispatcher: counted in the system slots
                // and watched as a resolver run again.
                if entry.state == State::Running
                    && !entry.run_id.is_empty()
                    && self.resolver_runs_mut().insert(entry.run_id.clone())
                {
                    self.hub.end_on_hang(&key, config.dispatch.max_restarts);
                }
                continue;
            }
            // Its end event is still on the way (the run left the hub already): a reported
            // outcome waits for it too (#1493). Applied now, the issue went back into the queue
            // while the run still held its working copy, and the next start was refused.
            if !entry.run_id.is_empty() && self.resolver_runs_mut().contains(&entry.run_id) {
                continue;
            }
            match entry.state {
                State::Running => {
                    tracing::info!(event = "resolver.run_lost", issue = %key, run_id = %entry.run_id, "the resolver run is gone without an outcome");
                    self.release_lease(&key);
                    self.resolver_lost(config, &key).await;
                }
                // Only a poll after the last change sees whether the unstall took: an older one
                // still shows `stalled` and would put the issue back (and note it) twice.
                // Never while a lease still holds the working copy: the run that reported is
                // not over yet (its end applies the outcome).
                State::Resolved | State::Requeued
                    if !held.contains(&key)
                        && self.stuck_in(model, &key)
                        && polled_after(model, &key, entry.at)
                        && now_secs() - entry.at < resolver::QUEUE_TIMEOUT_SECS =>
                {
                    self.resolver_unstall(config, &key, &entry).await;
                }
                _ => {}
            }
        }
    }

    /// Puts `key`'s issue back into the queue after the resolver's outcome, with a note.
    async fn resolver_unstall(&self, config: &Config, key: &str, entry: &Entry) {
        let Some(work) = gitoodo_core::work_key::WorkKey::parse(key) else {
            return;
        };
        let (account, repo, item) = (work.account, work.repo, work.item);
        let number = item.number();
        let base = match self.target_for(config, &account, &repo).await {
            Ok(target) => target.target_branch_of(item).await.unwrap_or_default(),
            Err(_) => String::new(),
        };
        let mut end = resolver::NoteEnd::Ready;
        if let Some(commit) = entry.obsolete.as_deref() {
            if self
                .resolver_close_obsolete(config, key, entry, commit)
                .await
            {
                return;
            }
            end = resolver::NoteEnd::Unchecked { base: base.clone() };
        }
        if let Ok(target) = self.target_for(config, &account, &repo).await {
            let kind = item.kind();
            let title = target
                .adapter
                .get_issue(&target.repo, number, kind)
                .await
                .map(|i| i.title)
                .unwrap_or_default();
            let locale = config.forge_locale(&account, &repo, &title);
            let pull = target
                .adapter
                .open_pulls(&target.repo)
                .await
                .ok()
                .and_then(|pulls| match item {
                    gitoodo_core::work_key::WorkItem::Pull(n) => {
                        pulls.into_iter().find(|p| p.number == n)
                    }
                    gitoodo_core::work_key::WorkItem::Issue(n) => {
                        // The dispatcher's own branch first (#1605): an older pull request that
                        // also closes the issue is not the one the resolver got moving.
                        let prefix = &config.dispatch.branch_prefix;
                        let own = pulls.iter().position(|p| {
                            p.linked_issues.contains(&n)
                                && gitoodo_core::orchestration::dispatch::merge::dispatcher_branch(
                                    &p.head_branch,
                                    prefix,
                                    n,
                                )
                        });
                        let any = || pulls.iter().position(|p| p.linked_issues.contains(&n));
                        own.or_else(any).map(|i| pulls[i].clone())
                    }
                })
                .map(|p| format!("[#{}]({})", p.number, p.html_url));
            let note = gitoodo_core::authorship::mark(&resolver::note_ending(
                locale,
                entry,
                pull.as_deref(),
                &end,
            ));
            // One note per run (#1493): an outcome applied twice edits the run's note.
            let marker = resolver::note_marker(entry);
            let earlier = target
                .adapter
                .list_comments(&target.repo, number, kind)
                .await
                .ok()
                .and_then(|comments| comments.into_iter().find(|c| c.body.contains(&marker)));
            let posted = match earlier {
                Some(c) if c.body.trim() == note.trim() => Ok(()),
                Some(c) => {
                    target
                        .adapter
                        .edit_comment(&target.repo, number, kind, c.id, &note)
                        .await
                }
                None => target
                    .adapter
                    .post_comment(&target.repo, number, kind, &note)
                    .await
                    .map(|_| ()),
            };
            if let Err(err) = posted {
                tracing::warn!(event = "resolver.note_failed", issue = %key, error = %err, "resolver note not posted");
            }
        }
        if let Some(issue_number) = item.issue_number() {
            self.flag(&account, &repo, issue_number, Flag::Unstall)
                .await;
        } else {
            // A care-order pull request: without its stall record `care_repo` binds it again.
            self.care_unstall(key);
        }
        // Stamped, so only a poll after the label change decides whether it has to go again.
        self.resolver_state(key, entry.state, None);
        tracing::info!(event = "resolver.resolved", issue = %key, state = entry.state.as_str(), "the resolver got the issue moving; it is ready again");
    }

    /// The files that conflict between `branch` and the base of `account`'s `repo` as they are
    /// on the forge now, each with what both sides last did (#1575): fetched fresh into the
    /// repository's clone here with the connected account. `None` when that fails; the reason
    /// is logged without the token.
    async fn resolver_conflicts(
        &self,
        config: &Config,
        account: &str,
        repo: &str,
        branch: &str,
        known: &str,
    ) -> Option<Vec<gitoodo_core::stall_solve::ConflictSide>> {
        use gitoodo_core::secrets::{KeyringStore, SecretStore, ServiceEnvStore};
        use gitoodo_core::worker_pr::{push_username, remote_url};
        let read = async {
            let settings = super::load_settings(&self.config_dir)
                .map_err(|e| e.to_string())?
                .settings;
            let acting = gitoodo_core::orchestration::acting::write_account(
                config,
                &settings.accounts,
                account,
            )
            .ok_or("the account of this issue is not connected")?;
            let token = ServiceEnvStore::new(KeyringStore::new())
                .get(&acting.id)
                .map_err(|e| e.to_string())?
                .ok_or("no token for the account")?;
            let url = remote_url(&acting.base_url, repo).map_err(|e| e.to_string())?;
            let exe = std::env::current_exe().map_err(|e| format!("own path: {e}"))?;
            let user = push_username(acting.kind, &acting.login);
            let clone = self.local_copy(config, account, repo).await;
            let base = if known.is_empty() {
                self.target_base_in(config, account, repo, &clone).await
            } else {
                known.to_owned()
            };
            if base.is_empty() {
                return Err("the repository's target branch is not known".to_owned());
            }
            gitoodo_core::orchestration::dispatch::update::fresh_conflicts(
                &clone,
                &url,
                &base,
                branch,
                (&user, &token, &exe),
                resolver::QUESTION_CONFLICTS,
            )
            .await
            .map_err(|e| e.to_string())
        };
        match read.await {
            Ok(files) => Some(files),
            Err(err) => {
                tracing::warn!(event = "resolver.conflicts_unknown", repo = %repo, branch = %branch, error = %err, "the conflicting files could not be read for the question");
                None
            }
        }
    }

    /// The resolver found the issue of `key` already done on the base in `commit` (#1574): when
    /// the forge confirms the commit is on the base branch, the issue gets one note naming it,
    /// loses `stalled` and is closed, never set back to `ready`. `false` (nothing done) when the
    /// forge cannot confirm it: the caller puts the issue back into the queue and says so.
    async fn resolver_close_obsolete(
        &self,
        config: &Config,
        key: &str,
        entry: &Entry,
        commit: &str,
    ) -> bool {
        let Some(work) = gitoodo_core::work_key::WorkKey::parse(key) else {
            return false;
        };
        let Some(number) = work.issue_number() else {
            return false;
        };
        let (account, repo) = (work.account, work.repo);
        let Ok(target) = self.target_for(config, &account, &repo).await else {
            return false;
        };
        let item = gitoodo_core::work_key::WorkItem::Issue(number);
        let base = target.target_branch_of(item).await.unwrap_or_default();
        let kind = gitoodo_core::model::IssueKind::Issue;
        let title = target
            .adapter
            .get_issue(&target.repo, number, kind)
            .await
            .map(|i| i.title)
            .unwrap_or_default();
        let locale = config.forge_locale(&account, &repo, &title);
        let note = gitoodo_core::authorship::mark(&resolver::note_ending(
            locale,
            entry,
            None,
            &resolver::NoteEnd::Closed { base: base.clone() },
        ));
        let marker = resolver::note_marker(entry);
        let closed = gitoodo_core::resolver_close::close_obsolete(
            target.adapter.as_ref(),
            &target.repo,
            &gitoodo_core::resolver_close::Obsolete {
                number,
                branch_prefix: &config.dispatch.branch_prefix,
                base: &base,
                commit,
                note: &note,
                marker: &marker,
            },
        )
        .await;
        if let Err(why) = closed {
            // Not confirmed, no evidence posted or not closed: back into the queue instead.
            tracing::warn!(event = "resolver.obsolete_not_closed", issue = %key, commit = %commit, base = %base, reason = ?why, "the obsolete issue was not closed; it goes back into the queue");
            return false;
        }
        self.resolver_state(key, State::Resolved, None);
        tracing::info!(event = "resolver.obsolete", issue = %key, commit = %commit, "the base already does what the issue asks; the issue is closed");
        true
    }

    /// Handles the end of a resolver run (any [`Event`] of `meta` with [`Self::is_resolver`]).
    pub(super) async fn resolver_ended(&self, event: Event) {
        let (meta, end) = match event {
            Event::Exited { meta, code, .. } => {
                tracing::info!(event = "resolver.exit", issue = %meta.key, code = ?code, "resolver run exited");
                let end = if self.resolver_reported(&meta) || self.resolver_delivered(&meta).await {
                    RunEnd::Reported
                } else {
                    resolver_exit(meta.agent, code)
                };
                (meta, end)
            }
            Event::Blocked { meta } if !self.resolver_reported(&meta) => {
                // `gitoodo worker blocked`: the issue waits for other issues; that is no longer
                // stuck, so it goes back into the queue, where it waits for them.
                self.resolver_record_reason(
                    &meta.key,
                    State::Requeued,
                    "it waits for other issues",
                );
                (meta, RunEnd::Reported)
            }
            Event::Split { meta } => {
                self.resolver_record_reason(
                    &meta.key,
                    State::Requeued,
                    "it split the issue into parts",
                );
                (meta, RunEnd::Reported)
            }
            Event::Blocked { meta } => (meta, RunEnd::Reported),
            Event::Stalled { meta, .. } => {
                let tried = Tried::Hung(meta.agent);
                (meta, RunEnd::Failed(tried))
            }
            Event::Idle { meta, named } => {
                let saved = self.save_idle_work(&meta, super::idle::WIP_IDLE).await;
                tracing::info!(event = "resolver.idle", issue = %meta.key, saved = ?saved, named = ?named, "resolver run ended idle");
                // It named the issue this one waits for without recording it: recorded the one
                // shared way, the issue waits for it like after `gitoodo worker blocked`.
                let recorded = match named {
                    Some(number) => self.record_named(&meta, number).await,
                    None => false,
                };
                if recorded {
                    self.resolver_record_reason(
                        &meta.key,
                        State::Requeued,
                        "it waits for other issues",
                    );
                    (meta, RunEnd::Reported)
                } else {
                    let tried = Tried::Ended(meta.agent);
                    (meta, RunEnd::Failed(tried))
                }
            }
            Event::Limited { meta, until } => {
                let saved = self.save_idle_work(&meta, super::idle::WIP_LIMIT).await;
                tracing::info!(event = "resolver.limited", issue = %meta.key, saved = ?saved, "resolver run hit its usage limit");
                let agent = meta.agent;
                (meta, RunEnd::Limited(agent, until))
            }
            Event::CompactionFailed { meta } => {
                let saved = self
                    .save_idle_work(&meta, super::idle::WIP_COMPACTION)
                    .await;
                tracing::warn!(event = "resolver.compaction_failed", issue = %meta.key, saved = ?saved, "resolver Pi run hit auto-compaction failure loop");
                (meta, RunEnd::Failed(Tried::Interrupted))
            }
            Event::Parked { meta } => (meta, RunEnd::Asked),
            Event::Stopped { meta } | Event::Cancelled { meta } => {
                let paused = self
                    .suspended
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .remove(&meta.key);
                (
                    meta,
                    if paused {
                        RunEnd::Paused
                    } else {
                        RunEnd::Stopped
                    },
                )
            }
            Event::Moved { meta, .. } | Event::ModelRefused { meta, .. } => {
                (meta, RunEnd::Failed(Tried::Interrupted))
            }
        };
        self.resolver_finish(&meta, end).await;
    }

    /// Whether the resolver run `meta` reported its outcome.
    fn resolver_reported(&self, meta: &Meta) -> bool {
        resolver::load(self.resolvers_dir())
            .get(&meta.key)
            .is_some_and(|e| {
                e.run_id == meta.run_id && matches!(e.state, State::Resolved | State::Requeued)
            })
    }

    /// Whether the resolver run `meta` left an open pull request for its issue, updated since the
    /// run started (it delivered and its agent ended with that turn): recorded as resolved.
    async fn resolver_delivered(&self, meta: &Meta) -> bool {
        let Ok(config) = self.current_config() else {
            return false;
        };
        let Ok(target) = self.target_for(&config, &meta.account_id, &meta.repo).await else {
            return false;
        };
        let pulls = target
            .adapter
            .open_pulls(&target.repo)
            .await
            .unwrap_or_default();
        // Only a pull request this run pushed to (#1563): one already open before it (a stall
        // over failing checks or a conflict always has one) is no delivery of a run that may
        // not have begun at all.
        // The one from the run's branch counts even before it names the issue (#1605).
        let Some(pull) = pulls.iter().find(|p| {
            let matches_work = match meta.work() {
                gitoodo_core::work_key::WorkItem::Issue(n) => p.linked_issues.contains(&n),
                gitoodo_core::work_key::WorkItem::Pull(n) => p.number == n,
            };
            (matches_work || (!meta.branch.is_empty() && p.head_branch == meta.branch))
                && resolver::updated_since(p.updated_at, meta.run_started_ms)
        }) else {
            return false;
        };
        self.resolver_record_reason(
            &meta.key,
            State::Resolved,
            &format!("its work is in pull request #{}", pull.number),
        );
        true
    }

    /// Records outcome `state` with `reason` for the resolver run of `key`.
    fn resolver_record_reason(&self, key: &str, state: State, reason: &str) {
        self.resolver_state(key, state, Some(reason));
    }

    /// Ends the resolver run `meta` as `end`.
    async fn resolver_finish(&self, meta: &Meta, end: RunEnd) {
        let result = match end {
            RunEnd::Reported => "resolved",
            RunEnd::Asked => "parked",
            RunEnd::Failed(_) => "resolver_failed",
            RunEnd::Limited(..) => "limited",
            RunEnd::Stopped => "user_stop",
            RunEnd::Paused => "paused",
        };
        tracing::info!(event = "resolver.end", issue = %meta.key, run_id = %meta.run_id, result, "resolver run ended");
        self.resolver_runs_mut().remove(&meta.run_id);
        self.end_run(meta, result);
        gitoodo_core::desktop_wait::clear(&self.state_dir, &meta.key);
        self.release_lease(&meta.key);
        let Ok(config) = self.current_config() else {
            return;
        };
        match end {
            RunEnd::Reported => {
                if let Some(entry) = resolver::load(self.resolvers_dir()).get(&meta.key).cloned() {
                    self.resolver_unstall(&config, &meta.key, &entry).await;
                }
            }
            RunEnd::Asked => {
                // The question is on the issue (`needs-human` took `stalled` off), or on the
                // care-order pull request, which now waits for its answer.
                self.resolver_state(&meta.key, State::Asked, None);
                self.care_unstall(&meta.key);
                self.alert(AlertKind::Question, meta, "the resolver asks a question");
            }
            RunEnd::Failed(Tried::ProviderUnavailable)
                if self.resolver_retry_hung(meta, "provider_unavailable").await => {}
            RunEnd::Failed(Tried::Hung(_)) if self.resolver_retry_hung(meta, "hung").await => {}
            // Ended at once without any work (a start failure there): once more, elsewhere
            // first, before a human is asked (#1563).
            RunEnd::Failed(Tried::Ended(_))
                if resolver::quick_end(meta.run_started_ms, crate::run_trace::now_ms())
                    && self.resolver_retry_hung(meta, "quick_end").await => {}
            RunEnd::Failed(tried) => {
                if !self.resolver_ask(&config, &meta.key, tried).await {
                    self.alert(AlertKind::Stalled, meta, "the worker stalled");
                }
            }
            RunEnd::Limited(agent, until) => self.resolver_wait_for_usage(meta, agent, until),
            RunEnd::Stopped => {
                // A person stopped it: the stall stays in the app, no notification about their
                // own action.
                self.resolver_state(&meta.key, State::Stopped, Some("stopped by a person"));
            }
            RunEnd::Paused => {
                self.resolver_state(&meta.key, State::Skipped, Some("paused"));
            }
        }
    }
}

fn resolver_exit(agent: AgentKind, code: Option<u32>) -> RunEnd {
    if agent == AgentKind::Pi && code == Some(75) {
        RunEnd::Failed(Tried::ProviderUnavailable)
    } else {
        RunEnd::Failed(Tried::Ended(agent))
    }
}

/// What the record says while the question about `tried` goes out.
const fn tried_reason(tried: Tried) -> &'static str {
    tried.reason()
}

#[cfg(test)]
#[cfg(unix)]
mod tests {
    use super::super::tests::{bare_dispatcher, fast, meta, sh};
    use super::*;
    use gitoodo_core::orchestration::config::{RepoState, Rule};
    use gitoodo_core::orchestration::dispatch::lease::{LeaseStore, WorktreeLease, issue_key};
    use gitoodo_core::stall::{Stall, StallCause};
    use std::collections::BTreeSet;

    const KEY: &str = "a/o/r#1";

    fn set(items: &[&str]) -> BTreeSet<String> {
        items.iter().map(|s| (*s).to_owned()).collect()
    }

    /// A dispatcher whose config has `a`/`o/r` in `state`, the resolver as `on` globally.
    fn scene(dir: &std::path::Path, state: RepoState, on: bool) -> Dispatcher {
        let (hub, _rx) = fast(6000, 1);
        let d = bare_dispatcher(dir, hub);
        let mut config = Config::default();
        config.set_state("a", "o/r", state);
        config.dispatch.resolver = on;
        config.save(&d.config_dir).unwrap();
        d
    }

    /// The scene without system slots: the resolver has only the worker pool.
    fn pool_only(d: &Dispatcher) -> Config {
        let mut config = d.current_config().unwrap();
        config.dispatch.system_slots = 0;
        config.save(&d.config_dir).unwrap();
        d.current_config().unwrap()
    }

    fn record(d: &Dispatcher) -> Option<Entry> {
        resolver::load(&d.state_dir).get(KEY).cloned()
    }

    fn stalled_notices(d: &Dispatcher) -> usize {
        gitoodo_core::alerts::read_after(&d.state_dir, 0)
            .iter()
            .filter(|a| a.kind == AlertKind::Stalled)
            .count()
    }

    fn spec() -> crate::pty_host::SpawnSpec {
        crate::pty_host::SpawnSpec {
            program: "true".into(),
            args: Vec::new(),
            cwd: std::env::temp_dir(),
            env: Vec::new(),
            clean_env: false,
            agent: None,
            transcript: None,
        }
    }

    /// The resolver's run of `KEY` as the record knows it.
    fn running(d: &Dispatcher) -> Meta {
        let m = meta(KEY);
        let mut entry = Entry::queued(&Stall::new(StallCause::NoResult, Some(3), 50), None, 50);
        entry.state = State::Running;
        entry.run_id = m.run_id.clone();
        entry.starts = 1;
        resolver::update(&d.state_dir, now_secs(), |s| s.insert(KEY.into(), entry)).unwrap();
        m
    }

    fn model(readiness: &str, labels: &[&str]) -> ReadModel {
        serde_json::from_value(serde_json::json!({
            // After every stall of the tests: a poll that saw it.
            "polled_at": "2099-01-01T00:00:00Z",
            "repos": [{"account_id": "a", "full_name": "o/r", "state": "active", "issues": [
                {"number": 1, "title": "t", "html_url": "u", "labels": labels,
                 "readiness": readiness, "dependencies": [], "cycle": false, "score": 0}]}]}))
        .unwrap()
    }

    #[test]
    fn the_resolver_keeps_its_hands_off_extern_asked_and_hand_worked_issues() {
        let key = "a/o/r#7";
        assert_eq!(hands(key, &set(&["stalled"]), &set(&[])), Hands::Free);
        assert_eq!(
            hands(key, &set(&["stalled", "extern"]), &set(&[])),
            Hands::Extern
        );
        assert_eq!(
            hands(key, &set(&["stalled", "needs-human"]), &set(&[])),
            Hands::Asked
        );
        assert_eq!(hands(key, &set(&["stalled"]), &set(&[key])), Hands::Session);
        assert_eq!(
            hands(key, &set(&["stalled"]), &set(&["a/o/r#8"])),
            Hands::Free
        );
    }

    /// Trigger: a stall queues exactly one attempt at once, with the stalled run's agent and
    /// machine, and its notice waits for the outcome; a second stall while it waits adds none.
    #[tokio::test]
    async fn a_stall_queues_one_attempt_and_holds_its_notice() {
        let dir = tempfile::tempdir().unwrap();
        let d = scene(dir.path(), RepoState::Active, true);
        d.give_up(&meta(KEY), StallCause::NoResult, Some(3)).await;
        let entry = record(&d).expect("queued");
        assert_eq!(entry.state, State::Queued);
        assert_eq!(entry.cause, StallCause::NoResult);
        assert_eq!(entry.runs, Some(3));
        assert_eq!(entry.stalled_agent, Some(AgentKind::ClaudeCode));
        assert_eq!(entry.host.as_deref(), Some(LOCAL));
        assert_eq!(stalled_notices(&d), 0, "the resolver goes first");
        d.give_up(&meta(KEY), StallCause::Hung, None).await;
        let again = record(&d).unwrap();
        assert_eq!(
            (again.state, again.cause, again.starts),
            (State::Queued, StallCause::NoResult, 0)
        );
    }

    /// A stall on a worker machine: the attempt knows the machine (it runs here, from the
    /// branch on the forge).
    #[tokio::test]
    async fn a_remote_stall_names_its_machine() {
        let dir = tempfile::tempdir().unwrap();
        let d = scene(dir.path(), RepoState::Active, true);
        d.remote_map().insert(
            KEY.into(),
            super::super::RemoteRun {
                host: "winpc".into(),
                meta: meta(KEY),
                spec: spec(),
                cwd: "~/wt".into(),
                restarts: 0,
                exited: true,
                started_at: now_secs(),
                adopted_at: 0,
            },
        );
        d.give_up(&meta(KEY), StallCause::Hung, None).await;
        assert_eq!(record(&d).unwrap().host.as_deref(), Some("winpc"));
    }

    /// Guards: the global switch, the repo's switch and a paused repository leave the stall as
    /// before, notice included.
    #[tokio::test]
    async fn no_attempt_where_the_resolver_or_the_autopilot_is_off() {
        for (state, on, rule) in [
            (RepoState::Active, false, true),
            (RepoState::Active, true, false),
            (RepoState::Paused, true, true),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let d = scene(dir.path(), state, on);
            let mut config = d.current_config().unwrap();
            config.set_rule("a", "o/r", Rule::Resolver, rule);
            config.save(&d.config_dir).unwrap();
            d.give_up(&meta(KEY), StallCause::NoResult, None).await;
            assert_eq!(record(&d), None, "{state:?} {on} {rule}");
            assert_eq!(stalled_notices(&d), 1);
        }
    }

    /// A cause out of an agent's reach starts no run: the human is asked right away (here the
    /// forge is unreachable, so the record says so and the stall's notice goes out instead).
    #[tokio::test]
    async fn a_sign_in_asks_the_human_without_a_run() {
        let dir = tempfile::tempdir().unwrap();
        let d = scene(dir.path(), RepoState::Active, true);
        d.give_up(&meta(KEY), StallCause::LoginPrompt, None).await;
        let entry = record(&d).unwrap();
        assert_eq!(entry.state, State::Asked);
        assert_eq!(entry.reason.as_deref(), Some(resolver::POST_FAILED));
        assert_eq!(stalled_notices(&d), 1);
    }

    /// No loop: every end of a resolver run is its outcome, never a new stall of the issue, and
    /// never a second run; a run that ends without an outcome asks the human, one that hung
    /// does once its second start hung too.
    #[tokio::test]
    async fn a_failed_resolver_run_never_stalls_or_starts_again() {
        for kind in ["stalled", "exited", "idle", "moved"] {
            let dir = tempfile::tempdir().unwrap();
            let d = scene(dir.path(), RepoState::Active, true);
            let m = running(&d);
            assert!(d.is_resolver(&m));
            if kind == "stalled" {
                // The watchdog's second start is its last.
                resolver::update(&d.state_dir, now_secs(), |s| {
                    s.get_mut(KEY).unwrap().starts = resolver::MAX_STARTS;
                })
                .unwrap();
            }
            let event = match kind {
                "stalled" => Event::Stalled {
                    meta: m,
                    cause: StallCause::Hung,
                },
                "exited" => Event::Exited {
                    meta: m,
                    spec: spec(),
                    restarts: 0,
                    code: Some(0),
                    tail: Vec::new(),
                    host_lost: false,
                    delivered: false,
                },
                "idle" => Event::Idle {
                    meta: m,
                    named: None,
                },
                _ => Event::Moved {
                    meta: m,
                    spec: spec(),
                    restarts: 0,
                    to: "sat".into(),
                },
            };
            d.on_event(event).await;
            let entry = record(&d).unwrap();
            assert_eq!(entry.state, State::Asked, "{kind}: {entry:?}");
            assert!(
                !gitoodo_core::stall::load(&d.state_dir).contains_key(KEY),
                "{kind}: no new stall"
            );
            d.start_resolvers(
                &d.current_config().unwrap(),
                &model("stalled", &["stalled"]),
                &Limits::from(&Config::default().dispatch),
                (AgentKind::ClaudeCode, false),
                4,
                true,
            )
            .await;
            assert_eq!(record(&d).unwrap().state, State::Asked, "{kind}");
        }
    }

    /// A resolver run that stopped at its agent's usage limit is no failure and asks nobody:
    /// the attempt waits in the queue without costing a start, notes the agent, and starts
    /// again once an agent has usage left. While the only agent's login is locked, it waits.
    #[tokio::test]
    async fn a_resolver_run_at_the_usage_limit_waits_in_the_queue() {
        let dir = tempfile::tempdir().unwrap();
        let d = scene(dir.path(), RepoState::Active, true);
        let m = running(&d);
        let until = now_secs() + 3 * 86_400;
        d.hub
            .tracker_for(AgentKind::ClaudeCode)
            .limit_seen(Some(until), now_secs());
        d.on_event(Event::Limited {
            meta: m,
            until: Some(until),
        })
        .await;
        let entry = record(&d).unwrap();
        assert_eq!(entry.state, State::Queued, "{entry:?}");
        assert!(
            entry.backlog,
            "waits without the queue timeout asking anyone"
        );
        assert_eq!(entry.starts, 0, "the stop cost no start");
        assert_eq!(entry.stalled_agent, Some(AgentKind::ClaudeCode));
        let view = resolver::view(&entry).unwrap();
        assert_eq!(
            view.usage,
            Some(resolver::UsageWait {
                until: Some(until),
                host_time: false
            }),
            "it says so"
        );
        assert_eq!(stalled_notices(&d), 0);
        assert!(!gitoodo_core::stall::load(&d.state_dir).contains_key(KEY));
        d.start_resolvers(
            &d.current_config().unwrap(),
            &model("stalled", &["stalled"]),
            &Limits::from(&Config::default().dispatch),
            (AgentKind::ClaudeCode, false),
            4,
            true,
        )
        .await;
        let entry = record(&d).unwrap();
        assert_eq!(
            entry.state,
            State::Queued,
            "the login is locked: it waits {entry:?}"
        );
        assert_eq!(stalled_notices(&d), 0);
    }

    /// Outcome: a run that reported `resolved` ends as such; when the issue stalls again soon
    /// after, the human is asked instead of a second attempt.
    #[tokio::test]
    async fn a_resolved_issue_that_stalls_again_asks_the_human() {
        let dir = tempfile::tempdir().unwrap();
        let d = scene(dir.path(), RepoState::Active, true);
        let m = running(&d);
        resolver::report(
            &d.state_dir,
            KEY,
            &m.run_id,
            resolver::Outcome::Resolved,
            "rebased the branch and fixed the failing test",
            now_secs(),
        )
        .unwrap();
        assert!(d.is_resolver(&m), "still its run until it ended");
        d.on_event(Event::Blocked { meta: m }).await;
        assert_eq!(record(&d).unwrap().state, State::Resolved);
        let mut later = meta(KEY);
        later.run_id = "r-later00001".into();
        assert!(!d.is_resolver(&later));
        d.give_up(&later, StallCause::ChecksFailing, None).await;
        let entry = record(&d).unwrap();
        assert_eq!(entry.state, State::Asked);
        assert_eq!(entry.cause, StallCause::ChecksFailing);
    }

    /// #1564: a new conflict after the resolver got the issue moving (the base moved on) is
    /// solved again, not asked about, until the streak runs out.
    #[tokio::test]
    async fn a_new_conflict_after_a_resolve_is_solved_again() {
        let dir = tempfile::tempdir().unwrap();
        let d = scene(dir.path(), RepoState::Active, true);
        for n in 1..=resolver::MAX_MECHANICAL_AGAIN + 1 {
            let mut m = running(&d);
            m.run_id = format!("r-again{n:05}");
            resolver::update(&d.state_dir, now_secs(), |s| {
                let e = s.get_mut(KEY).unwrap();
                e.run_id.clone_from(&m.run_id);
                e.again = n - 1;
            })
            .unwrap();
            resolver::report(
                &d.state_dir,
                KEY,
                &m.run_id,
                resolver::Outcome::Resolved,
                "rebased onto the base",
                now_secs(),
            )
            .unwrap();
            d.on_event(Event::Blocked { meta: m }).await;
            assert_eq!(record(&d).unwrap().state, State::Resolved);
            let mut later = meta(KEY);
            later.run_id = format!("r-later{n:05}");
            d.give_up(&later, StallCause::Conflict, None).await;
            let entry = record(&d).unwrap();
            if n <= resolver::MAX_MECHANICAL_AGAIN {
                assert_eq!((entry.state, entry.again), (State::Queued, n), "{entry:?}");
                assert_eq!(stalled_notices(&d), 0, "nobody is asked");
            } else {
                assert_eq!(entry.state, State::Asked, "the streak ran out");
            }
        }
    }

    /// #1562: a resolver run on a worker machine at the sign-in screen never began: the attempt
    /// goes back into the queue without a question and without costing a start.
    #[tokio::test]
    async fn a_resolver_run_at_the_sign_in_there_goes_back_into_the_queue() {
        let dir = tempfile::tempdir().unwrap();
        let d = scene(dir.path(), RepoState::Active, true);
        let m = running(&d);
        d.resolver_blocked(&m, "sat", StallCause::LoginPrompt).await;
        let entry = record(&d).unwrap();
        assert_eq!(
            (entry.state, entry.starts, entry.hung_on.as_deref()),
            (State::Queued, 0, Some("sat"))
        );
        assert_eq!(stalled_notices(&d), 0, "nobody is asked");
        assert!(
            d.fleet.agent_refused("sat", m.agent, now_secs()),
            "signed-out agent on the satellite is refused for further starts"
        );
        // Blocked there again with its starts used up: the person is asked.
        let m = running(&d);
        resolver::update(&d.state_dir, now_secs(), |s| {
            let e = s.get_mut(KEY).unwrap();
            e.starts = resolver::MAX_STARTS;
            e.hung_on = Some("sat".into());
        })
        .unwrap();
        d.resolver_blocked(&m, "sat", StallCause::LoginPrompt).await;
        assert_eq!(record(&d).unwrap().state, State::Asked);
    }

    /// A resolver run at a start confirmation holds only its repository on that machine, like a
    /// worker's: the machine keeps taking every other repository's work.
    #[tokio::test]
    async fn a_resolver_run_at_a_start_confirmation_holds_only_its_repository() {
        let dir = tempfile::tempdir().unwrap();
        let d = scene(dir.path(), RepoState::Active, true);
        let m = running(&d);
        d.resolver_blocked(&m, "sat", StallCause::TrustPrompt).await;
        let faults = d.hub.faults.lock().unwrap();
        assert!(
            !faults.blocks("sat", now_secs()),
            "the machine keeps starting"
        );
        assert_eq!(
            faults.repo_held_on(&m.repo, now_secs()),
            vec!["sat".to_owned()]
        );
    }

    /// #1563: a resolver run that ended at once without an outcome (its start failed there)
    /// starts once more before anyone is asked.
    #[tokio::test]
    async fn a_resolver_run_that_ends_at_once_starts_once_more() {
        let dir = tempfile::tempdir().unwrap();
        let d = scene(dir.path(), RepoState::Active, true);
        let mut m = running(&d);
        m.run_started_ms = crate::run_trace::now_ms() - 5_000;
        d.on_event(Event::Exited {
            meta: m,
            spec: spec(),
            restarts: 0,
            code: Some(1),
            tail: Vec::new(),
            host_lost: false,
            delivered: false,
        })
        .await;
        let entry = record(&d).unwrap();
        assert_eq!(entry.state, State::Queued, "{entry:?}");
        assert_eq!(stalled_notices(&d), 0);
    }

    /// A reported outcome is applied once: a poll from before the issue went back into the queue
    /// still shows `stalled` and must not put it back (and note it) a second time.
    #[tokio::test]
    async fn an_applied_outcome_is_not_applied_again_from_an_older_poll() {
        let dir = tempfile::tempdir().unwrap();
        let d = scene(dir.path(), RepoState::Active, true);
        let config = d.current_config().unwrap();
        let reported = now_secs() - 100;
        resolver::update(&d.state_dir, now_secs(), |s| {
            let mut entry = Entry::queued(
                &Stall::new(StallCause::NoResult, None, reported),
                None,
                reported,
            );
            entry.state = State::Resolved;
            s.insert(KEY.into(), entry);
        })
        .unwrap();
        let polled_at = |at: i64| {
            let mut m = model("stalled", &["stalled"]);
            m.polled_at = Some(time::OffsetDateTime::from_unix_timestamp(at).unwrap());
            m
        };
        d.settle_resolvers(&config, &polled_at(reported - 100))
            .await;
        assert_eq!(
            record(&d).unwrap().at,
            reported,
            "a poll from before the report"
        );
        d.settle_resolvers(&config, &model("stalled", &["stalled"]))
            .await;
        let applied = record(&d).unwrap().at;
        assert!(applied > reported, "applied once and stamped");
        d.settle_resolvers(&config, &polled_at(applied - 1)).await;
        assert_eq!(
            record(&d).unwrap().at,
            applied,
            "not again from an older poll"
        );
    }

    /// The race of #1493: the resolver run reported its outcome and left the hub, but its end
    /// (which frees the working copy) is still on the way. Applying the outcome then let a claim
    /// hit the run's own lease and stall the issue again; it waits for the end and the free
    /// working copy instead.
    #[tokio::test]
    async fn a_reported_outcome_waits_for_the_end_of_its_run_and_the_free_working_copy() {
        let dir = tempfile::tempdir().unwrap();
        let d = scene(dir.path(), RepoState::Active, true);
        let config = d.current_config().unwrap();
        let reported = now_secs() - 100;
        resolver::update(&d.state_dir, now_secs(), |s| {
            let mut entry = Entry::queued(
                &Stall::new(StallCause::Conflict, None, reported),
                None,
                reported,
            );
            entry.state = State::Resolved;
            entry.run_id = "r-race".to_owned();
            s.insert(KEY.into(), entry);
        })
        .unwrap();
        let stalled = model("stalled", &["stalled"]);
        // Its end event is pending.
        d.resolver_runs_mut().insert("r-race".to_owned());
        d.settle_resolvers(&config, &stalled).await;
        assert_eq!(record(&d).unwrap().at, reported, "not before its end");
        d.resolver_runs_mut().remove("r-race");
        // Ended, but its lease is not released yet.
        let mut store = LeaseStore::default();
        store
            .acquire(
                WorktreeLease {
                    work: KEY.to_owned(),
                    host: "local".to_owned(),
                    worker: "w".to_owned(),
                    branch: "b".to_owned(),
                    worktree: "/w".to_owned(),
                    acquired_at: 0,
                    renewed_at: 0,
                    expires_at: 0,
                    run_id: "r-race".to_owned(),
                    owner: None,
                },
                now_secs(),
                600,
                60,
            )
            .unwrap();
        store
            .save(&gitoodo_core::orchestration::dispatch::lease::file_path(
                &d.state_dir,
            ))
            .unwrap();
        d.settle_resolvers(&config, &stalled).await;
        assert_eq!(
            record(&d).unwrap().at,
            reported,
            "not while the lease holds"
        );
        LeaseStore::default()
            .save(&gitoodo_core::orchestration::dispatch::lease::file_path(
                &d.state_dir,
            ))
            .unwrap();
        d.settle_resolvers(&config, &stalled).await;
        assert!(record(&d).unwrap().at > reported, "applied once it is free");
    }

    /// `gitoodo worker blocked` from the resolver: the issue waits for others, no longer stuck.
    #[tokio::test]
    async fn a_resolver_that_finds_a_dependency_requeues() {
        let dir = tempfile::tempdir().unwrap();
        let d = scene(dir.path(), RepoState::Active, true);
        let m = running(&d);
        d.on_event(Event::Blocked { meta: m }).await;
        let entry = record(&d).unwrap();
        assert_eq!(entry.state, State::Requeued);
        assert_eq!(entry.reason.as_deref(), Some("it waits for other issues"));
    }

    /// A question of the resolver itself parks it; a person's stop leaves the issue stuck without
    /// a notice (they did it themselves); a pause skips the attempt.
    #[tokio::test]
    async fn asked_stopped_and_paused_runs() {
        let dir = tempfile::tempdir().unwrap();
        let d = scene(dir.path(), RepoState::Active, true);
        let m = running(&d);
        d.on_event(Event::Parked { meta: m }).await;
        assert_eq!(record(&d).unwrap().state, State::Asked);

        let m = running(&d);
        d.on_event(Event::Stopped { meta: m }).await;
        assert_eq!(record(&d).unwrap().state, State::Stopped);
        assert_eq!(stalled_notices(&d), 0);

        let m = running(&d);
        d.suspended.lock().unwrap().insert(KEY.into());
        d.on_event(Event::Stopped { meta: m }).await;
        assert_eq!(record(&d).unwrap().state, State::Skipped);
        assert!(d.suspended.lock().unwrap().is_empty());
    }

    /// Handover: after a restart the record survives; a run that is gone starts once more, then
    /// the human is asked.
    #[tokio::test]
    async fn a_lost_run_starts_once_more_then_asks() {
        let dir = tempfile::tempdir().unwrap();
        let d = scene(dir.path(), RepoState::Active, true);
        let config = d.current_config().unwrap();
        let m = running(&d);
        // A run of this dispatcher whose end event is still on the way is not lost.
        d.resolver_runs_mut().insert(m.run_id.clone());
        d.settle_resolvers(&config, &model("stalled", &["stalled"]))
            .await;
        assert_eq!(record(&d).unwrap().state, State::Running);
        d.resolver_runs_mut().clear();
        d.settle_resolvers(&config, &model("stalled", &["stalled"]))
            .await;
        let entry = record(&d).unwrap();
        assert_eq!((entry.state, entry.run_id.as_str()), (State::Queued, ""));
        resolver::update(&d.state_dir, now_secs(), |s| {
            let e = s.get_mut(KEY).unwrap();
            e.state = State::Running;
            e.run_id = "r-second0001".into();
            e.starts = resolver::MAX_STARTS;
        })
        .unwrap();
        d.settle_resolvers(&config, &model("stalled", &["stalled"]))
            .await;
        assert_eq!(record(&d).unwrap().state, State::Asked);
    }

    /// Before its start: an issue that moved on, carries `extern` or has an open question is
    /// skipped; one with no free slot waits (it goes first into the next free one), then asks; a
    /// paused dispatcher skips.
    #[tokio::test]
    async fn queued_attempts_are_skipped_or_wait() {
        let queue = |d: &Dispatcher, at: i64| {
            let entry = Entry::queued(&Stall::new(StallCause::NoResult, None, at), None, at);
            resolver::update(&d.state_dir, now_secs(), |s| s.insert(KEY.into(), entry)).unwrap();
        };
        // A poll from before the stall says nothing yet: the attempt waits for the next one.
        {
            let dir = tempfile::tempdir().unwrap();
            let d = scene(dir.path(), RepoState::Active, true);
            queue(&d, now_secs());
            let mut before = model("in-progress", &["in-progress"]);
            before.polled_at = Some(time::OffsetDateTime::UNIX_EPOCH);
            d.start_resolvers(
                &d.current_config().unwrap(),
                &before,
                &Limits::from(&Config::default().dispatch),
                (AgentKind::ClaudeCode, false),
                4,
                true,
            )
            .await;
            assert_eq!(record(&d).unwrap().state, State::Queued);
        }
        // Moved on: no record is left, so stuck again it goes back to the resolver's sweep
        // instead of to the person (#1493).
        {
            let dir = tempfile::tempdir().unwrap();
            let d = scene(dir.path(), RepoState::Active, true);
            queue(&d, now_secs());
            d.start_resolvers(
                &d.current_config().unwrap(),
                &model("ready", &["ready"]),
                &Limits::from(&Config::default().dispatch),
                (AgentKind::ClaudeCode, false),
                4,
                true,
            )
            .await;
            assert!(record(&d).is_none());
        }
        for (readiness, labels, why) in [
            ("stalled", vec!["stalled", "extern"], "extern"),
            ("stalled", vec!["stalled", "needs-human"], "asked"),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let d = scene(dir.path(), RepoState::Active, true);
            queue(&d, now_secs());
            d.start_resolvers(
                &d.current_config().unwrap(),
                &model(readiness, &labels),
                &Limits::from(&Config::default().dispatch),
                (AgentKind::ClaudeCode, false),
                4,
                true,
            )
            .await;
            let entry = record(&d).unwrap();
            assert_eq!(
                (entry.state, entry.reason.as_deref()),
                (State::Skipped, Some(why))
            );
        }
        let dir = tempfile::tempdir().unwrap();
        let d = scene(dir.path(), RepoState::Active, true);
        queue(&d, now_secs());
        let config = pool_only(&d);
        let stalled = model("stalled", &["stalled"]);
        let limits = Limits::from(&Config::default().dispatch);
        d.start_resolvers(
            &config,
            &stalled,
            &limits,
            (AgentKind::ClaudeCode, false),
            0,
            true,
        )
        .await;
        assert_eq!(record(&d).unwrap().state, State::Queued);
        queue(&d, now_secs() - resolver::QUEUE_TIMEOUT_SECS - 1);
        d.start_resolvers(
            &config,
            &stalled,
            &limits,
            (AgentKind::ClaudeCode, false),
            0,
            true,
        )
        .await;
        assert_eq!(record(&d).unwrap().state, State::Asked);
        queue(&d, now_secs());
        d.skip_resolvers("paused");
        assert_eq!(record(&d).unwrap().state, State::Skipped);
    }

    /// Only the run the record names is the resolver's: a normal worker of the same issue is not.
    #[test]
    fn only_the_recorded_run_is_the_resolver() {
        let dir = tempfile::tempdir().unwrap();
        let d = scene(dir.path(), RepoState::Active, true);
        let m = running(&d);
        assert!(d.is_resolver(&m));
        // The broker knows it too: its `worker blocked` needs no lease (`Source::Diagnosis`).
        d.hub.set_lease_file(d.lease_file());
        assert!(d.hub.is_resolver_run(&m));
        let mut other = m.clone();
        other.run_id = "r-other00001".into();
        assert!(!d.is_resolver(&other));
        assert!(!d.hub.is_resolver_run(&other));
        let mut none = m;
        none.run_id.clear();
        assert!(!d.is_resolver(&none));
        assert_eq!(issue_key("a", "o/r", 1), KEY);
    }

    /// The resolver runs in a system slot for a stuck issue: the release focus does not hold
    /// its restart, while a normal worker of an issue outside the focus waits.
    #[test]
    fn the_release_focus_does_not_hold_the_resolver() {
        let dir = tempfile::tempdir().unwrap();
        let d = scene(dir.path(), RepoState::Active, true);
        let m = running(&d);
        d.focus.leave_out("a/o/r", &[1]);
        assert!(!d.restart_outside_focus(&m));
        let mut worker = m;
        worker.run_id = "r-other00001".into();
        assert!(d.restart_outside_focus(&worker));
    }

    /// #2064: the resolver's stall names the checks of its record, never those of a later stall.
    #[test]
    fn the_resolvers_stall_names_the_missing_checks_of_its_record() {
        let dir = tempfile::tempdir().unwrap();
        let d = scene(dir.path(), RepoState::Active, true);
        let stall =
            Stall::new(StallCause::ChecksMissing, None, 1000).with_checks(vec!["gate/nas".into()]);
        gitoodo_core::stall::record(&d.state_dir, KEY, stall.clone()).unwrap();
        let entry = Entry::queued(&stall, None, 1000);
        assert_eq!(d.stall_of(KEY, &entry), stall);
        let earlier = Entry::queued(&Stall::new(StallCause::ChecksMissing, None, 10), None, 10);
        assert!(d.stall_of(KEY, &earlier).checks.is_empty());
        assert!(d.stall_of("a/o/r#9", &entry).checks.is_empty());
    }

    /// `KEY` stuck since `ago` seconds with a recorded cause, as a stall from before the resolver.
    fn stuck_since(d: &Dispatcher, ago: i64) -> Stall {
        let stall = Stall::new(StallCause::NoResult, Some(3), now_secs() - ago);
        gitoodo_core::stall::record(&d.state_dir, KEY, stall.clone()).unwrap();
        stall
    }

    fn limits() -> Limits {
        Limits::from(&Config::default().dispatch)
    }

    #[tokio::test]
    async fn a_missed_stall_is_picked_up_by_the_next_sweep() {
        let dir = tempfile::tempdir().unwrap();
        let d = scene(dir.path(), RepoState::Active, true);
        let config = d.current_config().unwrap();
        let stall = stuck_since(&d, 3 * 24 * 3600);
        // The trigger never ran (stuck before the update, or the dispatcher was down).
        assert!(record(&d).is_none());
        d.sweep_resolvers(&config, &model("stalled", &["stalled"]))
            .await;
        let entry = record(&d).unwrap();
        assert_eq!(
            (entry.state, entry.backlog, entry.episode),
            (State::Queued, true, stall.at)
        );
        // The next sweep is due ten minutes later, not on every round.
        resolver::update(&d.state_dir, now_secs(), |s| s.remove(KEY)).unwrap();
        d.sweep_resolvers(&config, &model("stalled", &["stalled"]))
            .await;
        assert!(record(&d).is_none());
        d.sweep_now(&config, &model("stalled", &["stalled"]), now_secs())
            .await;
        assert!(record(&d).is_some());
    }

    #[tokio::test]
    async fn the_sweep_follows_the_resolvers_rules() {
        // Switched off, paused, extern, asked or a fresh stall: nothing queued.
        for (state, on, labels, ago, recorded) in [
            (RepoState::Active, false, vec!["stalled"], 3600, true),
            (RepoState::Paused, true, vec!["stalled"], 3600, true),
            (
                RepoState::Active,
                true,
                vec!["stalled", "extern"],
                3600,
                true,
            ),
            (
                RepoState::Active,
                true,
                vec!["stalled", "needs-human"],
                3600,
                true,
            ),
            (RepoState::Active, true, vec!["stalled"], 10, true),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let d = scene(dir.path(), state, on);
            if recorded {
                stuck_since(&d, ago);
            }
            d.sweep_now(
                &d.current_config().unwrap(),
                &model("stalled", &labels),
                now_secs(),
            )
            .await;
            assert!(record(&d).is_none(), "{state:?} {on} {labels:?} {ago}");
        }
    }

    /// Stuck before the stall records: the sweep writes one (cause unknown), the resolver gets
    /// its one attempt from it, and never a second, not even once that record is gone.
    #[tokio::test]
    async fn a_stuck_issue_without_a_record_gets_one_and_its_one_attempt() {
        let dir = tempfile::tempdir().unwrap();
        let d = scene(dir.path(), RepoState::Active, true);
        let config = d.current_config().unwrap();
        let stalled = model("stalled", &["stalled"]);
        let now = now_secs();
        assert!(!gitoodo_core::stall::load(&d.state_dir).contains_key(KEY));
        // The forge does not answer here: stalled "now", so it waits the sweep's few minutes.
        d.sweep_now(&config, &stalled, now).await;
        let stall = gitoodo_core::stall::load(&d.state_dir)[KEY].clone();
        assert_eq!(
            (stall.cause, stall.at, stall.runs),
            (StallCause::Unknown, now, None)
        );
        assert!(record(&d).is_none());
        // The next sweep takes it, from the record written before.
        let later = now + resolver::SWEEP_AFTER_SECS + 1;
        d.sweep_now(&config, &stalled, later).await;
        let entry = record(&d).unwrap();
        assert_eq!(
            (
                entry.state,
                entry.backlog,
                entry.episode,
                entry.stall().cause
            ),
            (State::Queued, true, now, StallCause::Unknown)
        );
        assert_eq!(gitoodo_core::stall::load(&d.state_dir)[KEY], stall);
        // The attempt ended and its stall record is gone: no new record, no second attempt.
        resolver::update(&d.state_dir, later, |s| {
            s.get_mut(KEY).map(|e| e.state = State::Asked)
        })
        .unwrap();
        std::fs::remove_file(gitoodo_core::stall::path_in(&d.state_dir)).unwrap();
        d.sweep_now(&config, &stalled, later + 3600).await;
        assert_eq!(record(&d).unwrap().state, State::Asked);
        assert!(!gitoodo_core::stall::load(&d.state_dir).contains_key(KEY));
    }

    #[tokio::test]
    async fn the_sweep_never_tries_a_stall_twice() {
        for state in [
            State::Resolved,
            State::Requeued,
            State::Asked,
            State::Skipped,
            State::Stopped,
        ] {
            let dir = tempfile::tempdir().unwrap();
            let d = scene(dir.path(), RepoState::Active, true);
            let stall = stuck_since(&d, 3 * 24 * 3600);
            let entry = Entry {
                state,
                at: now_secs() - 8 * 24 * 3600,
                ..Entry::queued(&stall, None, stall.at)
            };
            resolver::update(&d.state_dir, now_secs(), |s| s.insert(KEY.into(), entry)).unwrap();
            d.sweep_now(
                &d.current_config().unwrap(),
                &model("stalled", &["stalled"]),
                now_secs(),
            )
            .await;
            assert_eq!(record(&d).unwrap().state, state, "{state:?}");
        }
    }

    #[tokio::test]
    async fn the_backlog_waits_for_free_slots_without_asking() {
        let dir = tempfile::tempdir().unwrap();
        let d = scene(dir.path(), RepoState::Active, true);
        let config = pool_only(&d);
        let stalled = model("stalled", &["stalled"]);
        // Queued by the sweep long ago, far beyond the hour a fresh stall may wait.
        let stall = stuck_since(&d, 30 * 24 * 3600);
        let mut entry = Entry::queued(&stall, None, now_secs() - 3 * resolver::QUEUE_TIMEOUT_SECS);
        entry.backlog = true;
        resolver::update(&d.state_dir, now_secs(), |s| s.insert(KEY.into(), entry)).unwrap();
        // No slot at all, before new work or after it: it waits, and nobody is asked.
        for ahead in [true, false] {
            d.start_resolvers(
                &config,
                &stalled,
                &limits(),
                (AgentKind::ClaudeCode, false),
                0,
                ahead,
            )
            .await;
            let entry = record(&d).unwrap();
            assert_eq!(
                (entry.state, entry.reason, entry.starts),
                (State::Queued, None, 0)
            );
        }
        // A pause drops it (it never began): the sweep queues it again afterwards.
        d.skip_resolvers("paused");
        assert!(record(&d).is_none());
    }

    const AGENTS: (AgentKind, bool) = (AgentKind::ClaudeCode, false);

    /// Attempts for issues 1 to `n` of `o/r`, each stuck an hour, and the poll that saw them.
    fn queue_stuck(d: &Dispatcher, n: u64, backlog: bool) -> ReadModel {
        let mut issues = Vec::new();
        for number in 1..=n {
            let key = issue_key("a", "o/r", number);
            let stall = Stall::new(StallCause::NoResult, Some(3), now_secs() - 3600);
            gitoodo_core::stall::record(&d.state_dir, &key, stall.clone()).unwrap();
            let mut entry = Entry::queued(&stall, None, now_secs() - 60);
            entry.backlog = backlog;
            resolver::update(&d.state_dir, now_secs(), |s| s.insert(key, entry)).unwrap();
            issues.push(
                serde_json::json!({"number": number, "title": "t", "html_url": "u",
                "labels": ["stalled"], "readiness": "stalled", "dependencies": [],
                "cycle": false, "score": 0}),
            );
        }
        serde_json::from_value(serde_json::json!({
            "polled_at": "2099-01-01T00:00:00Z",
            "repos": [{"account_id": "a", "full_name": "o/r", "state": "active",
                "issues": issues}]}))
        .unwrap()
    }

    /// Resolver runs begun (here their process cannot start, so each is queued again).
    fn starts(d: &Dispatcher) -> u32 {
        resolver::load(&d.state_dir)
            .values()
            .map(|e| e.starts)
            .sum()
    }

    /// The resolver takes both system slots before new issues, never more than wait; a running
    /// triage call takes none (#1426).
    #[tokio::test]
    async fn the_resolver_takes_the_system_slots_triage_none() {
        let dir = tempfile::tempdir().unwrap();
        let d = scene(dir.path(), RepoState::Active, true);
        let config = d.current_config().unwrap();
        assert_eq!(config.dispatch.system_slots, 2);
        let stuck = queue_stuck(&d, 3, true);
        let call = system_slots::TriageCall::start(&d.state_dir, now_secs());
        assert_eq!(d.global_count(), 0, "a triage call counts in no total");
        d.start_resolvers(&config, &stuck, &limits(), AGENTS, 4, true)
            .await;
        assert_eq!(starts(&d), 2, "two resolver runs before new issues");
        drop(call);
    }

    /// No system work waits or runs: every slot is the workers'.
    #[tokio::test]
    async fn idle_system_slots_go_to_the_workers() {
        let dir = tempfile::tempdir().unwrap();
        let d = scene(dir.path(), RepoState::Active, true);
        let config = d.current_config().unwrap();
        let slots: u32 = 2;
        assert_eq!(
            system_slots::resolver_room(2, &d.system_need()),
            0,
            "nothing goes first"
        );
        assert_eq!(
            slots.saturating_sub(d.global_count()),
            2,
            "both for workers"
        );
        d.note_system_slots(&config);
        let status = d.hub.system.lock().unwrap().unwrap();
        assert_eq!((status.total, status.used), (2, 0));
    }

    /// All slots are taken by workers: nothing is stopped for the resolver, and nothing starts
    /// on top of the total either (#1531). The slot the worker frees goes to the resolver first.
    #[tokio::test]
    async fn a_full_total_holds_the_resolver_too() {
        let dir = tempfile::tempdir().unwrap();
        let d = scene(dir.path(), RepoState::Active, true);
        let config = d.current_config().unwrap();
        let slots = 1;
        d.hub.start(meta("a/o/r#9"), sh("sleep 60"), 0).unwrap();
        let stuck = queue_stuck(&d, 1, false);
        d.start_resolvers(&config, &stuck, &limits(), AGENTS, slots, true)
            .await;
        assert_eq!(starts(&d), 0, "the total holds the resolver");
        assert!(
            d.hub.is_running("a/o/r#9"),
            "the running worker keeps its slot"
        );
        assert_eq!(d.global_count(), 1);
        d.hub.stop("a/o/r#9");
        for _ in 0..100 {
            if d.hub.local_count() == 0 {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        d.start_resolvers(&config, &stuck, &limits(), AGENTS, slots, true)
            .await;
        assert_eq!(starts(&d), 1, "the freed slot goes to the resolver first");
        assert!(d.global_count() <= slots, "never more than the total");
        d.hub.kill_all();
    }

    /// Resolver runs count in the total like any run (#1531): no system slot comes on top.
    #[tokio::test]
    async fn per_agent_limit_includes_pending_starts_and_is_independent_of_shares() {
        let dir = tempfile::tempdir().unwrap();
        let dispatcher = scene(dir.path(), RepoState::Active, true);
        let mut config = dispatcher.current_config().unwrap();
        for agent in AgentKind::ALL {
            config
                .dispatch
                .agent_worker_limits
                .insert(agent, 1.try_into().unwrap());
            let slot = dispatcher
                .reserve_worker("one", agent, 10, Some(&config))
                .unwrap();
            assert!(!dispatcher.agent_room(&config, agent, None));
            assert!(
                dispatcher
                    .reserve_worker("two", agent, 10, Some(&config))
                    .is_none()
            );
            let other = if agent == AgentKind::Pi {
                AgentKind::Codex
            } else {
                AgentKind::Pi
            };
            assert!(
                dispatcher
                    .reserve_worker("three", other, 10, Some(&config))
                    .is_some()
            );
            drop(slot);
            assert!(dispatcher.agent_room(&config, agent, None));
        }
    }

    #[tokio::test]
    async fn resolver_runs_count_in_the_total() {
        let dir = tempfile::tempdir().unwrap();
        let d = scene(dir.path(), RepoState::Active, true);
        let config = d.current_config().unwrap();
        d.note_system_slots(&config);
        d.hub.start(meta("a/o/r#9"), sh("sleep 60"), 0).unwrap();
        for n in 1..=3 {
            let mut m = meta(&format!("a/o/r#{n}"));
            m.run_id = format!("run-{n}");
            d.resolver_runs_mut().insert(m.run_id.clone());
            d.hub.start(m, sh("sleep 60"), 0).unwrap();
        }
        assert_eq!(d.hub.local_count(), 4, "every run is on this computer");
        assert_eq!(
            d.global_count(),
            4,
            "the worker and all three resolver runs"
        );
        assert!(
            d.reserve_slot("a/o/r#5", 4).is_none(),
            "no slot on top of the total"
        );
        assert!(d.reserve_slot("a/o/r#5", 5).is_some());
        for n in 1..=3 {
            d.hub.stop(&format!("a/o/r#{n}"));
        }
        d.hub.stop("a/o/r#9");
    }

    /// After a restart of the dispatcher, the runs it took over count (#1531): those adopted
    /// here, those on a worker machine from their record before its first report, and workers
    /// ended for their machine's update that resume after it. A full total takes no new start.
    #[tokio::test]
    async fn runs_taken_over_and_drained_count_in_the_total() {
        let dir = tempfile::tempdir().unwrap();
        let d = scene(dir.path(), RepoState::Active, true);
        d.hub.start(meta("a/o/r#1"), sh("sleep 60"), 0).unwrap();
        d.remote_map().insert(
            "a/o/r#2".into(),
            super::super::RemoteRun {
                host: "sat".into(),
                meta: meta("a/o/r#2"),
                spec: spec(),
                cwd: "/tmp".into(),
                restarts: 0,
                exited: false,
                started_at: 0,
                adopted_at: now_secs(),
            },
        );
        d.fleet
            .set_for_test("sat", super::super::tests::worker_machine("linux", 8, None));
        assert_eq!(d.global_count(), 2, "taken over here and there");
        d.resumes.drain("a/o/r#3", "sat", now_secs());
        assert_eq!(d.global_count(), 3, "the drained worker keeps its slot");
        assert!(d.reserve_slot("a/o/r#4", 3).is_none(), "full");
        // The drained worker resumes in its own slot.
        assert!(d.reserve_slot("a/o/r#3", 3).is_some());
        d.hub.kill_all();
    }

    /// A limit lowered below the runs going on stops none of them; no new start happens until
    /// the count is below it, and a run that goes on keeps its slot for a restart (#1531).
    #[tokio::test]
    async fn a_lowered_limit_lets_the_runs_finish_and_starts_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let d = scene(dir.path(), RepoState::Active, true);
        for n in 1..=3 {
            d.hub
                .start(meta(&format!("a/o/r#{n}")), sh("sleep 60"), 0)
                .unwrap();
        }
        assert!(d.reserve_slot("a/o/r#9", 2).is_none(), "no new start");
        assert!(
            d.reserve_slot("a/o/r#1", 2).is_some(),
            "a running one keeps its slot"
        );
        assert_eq!(d.hub.local_count(), 3, "nothing is stopped");
        d.hub.kill_all();
    }

    /// The gate counts the starts under way: a slot reserved for one start is not handed to
    /// the next before the first run shows, and it is free again once the reservation goes.
    #[tokio::test]
    async fn a_reserved_start_holds_its_slot_until_it_runs_or_fails() {
        let dir = tempfile::tempdir().unwrap();
        let d = scene(dir.path(), RepoState::Active, true);
        d.hub.start(meta("a/o/r#1"), sh("sleep 60"), 0).unwrap();
        let first = d.reserve_slot("start:w1", 2).expect("one free");
        assert_eq!(d.global_count(), 2);
        assert!(
            d.reserve_slot("start:w2", 2).is_none(),
            "the last slot is taken"
        );
        drop(first);
        assert_eq!(d.global_count(), 1, "freed once");
        assert!(d.reserve_slot("start:w2", 2).is_some());
        d.hub.kill_all();
    }

    /// The watchdog: a resolver run that hung (no output, no change in its working copy for the
    /// hang timeout) frees its slot and starts once more, on another machine than the one it
    /// hung on when one takes it; this computer only when no other does.
    #[tokio::test]
    async fn a_hung_resolver_run_starts_once_more_on_another_machine() {
        let dir = tempfile::tempdir().unwrap();
        let d = scene(dir.path(), RepoState::Active, true);
        let config = d.current_config().unwrap();
        let m = running(&d);
        resolver::update(&d.state_dir, now_secs(), |s| {
            s.get_mut(KEY).unwrap().ran_on = Some(LOCAL.into());
        })
        .unwrap();
        d.on_event(Event::Stalled {
            meta: m,
            cause: StallCause::Hung,
        })
        .await;
        let entry = record(&d).unwrap();
        assert_eq!(
            (entry.state, entry.hung_on.as_deref(), entry.run_id.as_str()),
            (State::Queued, Some(LOCAL), "")
        );
        assert!(d.resolver_runs_mut().is_empty(), "its run is over");
        assert_eq!(stalled_notices(&d), 0, "nobody is asked yet");
        assert!(!gitoodo_core::stall::load(&d.state_dir).contains_key(KEY));
        // It starts again in a free slot like any waiting attempt.
        d.start_resolvers(
            &config,
            &model("stalled", &["stalled"]),
            &limits(),
            AGENTS,
            4,
            true,
        )
        .await;
        assert_eq!(record(&d).unwrap().starts, 2);
    }

    #[tokio::test]
    async fn a_resolver_waits_for_a_restarting_pi_provider_without_reserving_a_slot() {
        let dir = tempfile::tempdir().unwrap();
        let d = scene(dir.path(), RepoState::Active, true);
        let mut meta = running(&d);
        meta.agent = AgentKind::Pi;
        d.resolver_finish(&meta, resolver_exit(meta.agent, Some(75)))
            .await;
        let entry = record(&d).unwrap();
        assert!(resolver::waiting_for_provider(&entry, entry.at + 59));
        assert!(!resolver::waiting_for_provider(&entry, entry.at + 60));
        assert_eq!(d.system_need().resolver_waiting, 0);
        assert_eq!(entry.starts, 1);
        assert!(matches!(
            resolver_exit(AgentKind::Codex, Some(75)),
            RunEnd::Failed(Tried::Ended(_))
        ));
    }

    /// A resolver run here ends at its first hang instead of starting again in place, so the
    /// next start may go to another machine.
    #[tokio::test]
    async fn a_resolver_run_here_ends_at_its_first_hang() {
        let dir = tempfile::tempdir().unwrap();
        let d = scene(dir.path(), RepoState::Active, true);
        d.hub.start(meta(KEY), sh("sleep 60"), 0).unwrap();
        d.hub.end_on_hang(KEY, 3);
        assert_eq!(d.hub.map().get(KEY).map(|r| r.hang.restarts), Some(3));
        d.hub.end_on_hang("a/o/r#404", 3);
        d.hub.stop(KEY);
    }

    /// A resolver run on a worker machine idle at its prompt, stopped there by its usage limit,
    /// is not excused like a worker that waits for the reset: past the hang timeout the
    /// watchdog ends it, frees its slot and starts the attempt once more elsewhere.
    #[tokio::test]
    async fn a_resolver_run_idle_at_the_limit_there_is_ended_by_the_watchdog() {
        let dir = tempfile::tempdir().unwrap();
        let (d, mut config, _) = super::super::tests::fleet_scene(dir.path(), &[]);
        config.set_state("a", "o/r", RepoState::Active);
        config.save(&d.config_dir).unwrap();
        let m = running(&d);
        resolver::update(&d.state_dir, now_secs(), |s| {
            s.get_mut(KEY).unwrap().ran_on = Some("winpc".into());
        })
        .unwrap();
        d.resolver_runs_mut().insert(m.run_id.clone());
        let mut facts = super::super::tests::worker_machine("windows", 8, None);
        facts.issues.insert(KEY.into());
        facts.silent.insert(KEY.into(), 3600);
        facts.workers.insert(
            KEY.into(),
            gitoodo_core::dispatcher_rpc::WorkerInfo {
                issue: KEY.into(),
                limited: true,
                ..Default::default()
            },
        );
        d.fleet.set_for_test("winpc", facts);
        d.remote_map().insert(
            KEY.into(),
            super::super::RemoteRun {
                host: "winpc".into(),
                meta: m,
                spec: spec(),
                cwd: "/tmp".into(),
                restarts: 0,
                exited: false,
                started_at: now_secs() - 3600,
                adopted_at: 0,
            },
        );
        d.poll_remote(&config, now_secs()).await;
        let entry = record(&d).unwrap();
        assert_eq!(
            (entry.state, entry.hung_on.as_deref()),
            (State::Queued, Some("winpc"))
        );
        assert!(
            d.remote_map().get(KEY).is_none_or(|r| r.exited),
            "its slot is free"
        );
    }

    /// #2269: resolver runs take the worker distribution's turns like workers (40/40/20 gives
    /// Antigravity every fifth, on the machine where it is ready), and a turn that falls on the
    /// agent the issue stalled with goes to another agent.
    #[tokio::test]
    async fn resolver_runs_follow_the_worker_distribution() {
        use gitoodo_core::orchestration::dispatch::pool::{ProviderUsage, WorkerPool};
        use gitoodo_core::orchestration::dispatch::usage::{Problem, Tracker};
        let dir = tempfile::tempdir().unwrap();
        let (d, mut config, _) = super::super::tests::fleet_scene(dir.path(), &[]);
        config.dispatch.worker_pool = Some(WorkerPool {
            codex_percent: 40,
            antigravity_percent: 20,
            pause_unknown_usage: false,
            ..WorkerPool::default()
        });
        config.set_state("a", "o/r", RepoState::Active);
        config.save(&d.config_dir).unwrap();
        let mut mac = super::super::tests::worker_machine("macos", 10, None);
        let mut tracker = Tracker::default();
        tracker.set_problem(Some(Problem::Unsupported));
        mac.providers.push(ProviderUsage {
            subscription_ended: false,
            share: None,
            agent: AgentKind::Antigravity,
            ready: true,
            usage: tracker.status(now_secs()),
            blocked: false,
            locked_until: None,
            wait: None,
            login: None,
        });
        d.fleet.set_for_test("macbook-setup", mac);
        let stuck = queue_stuck(&d, 1, false);
        let limits = Limits::from(&config.dispatch);
        let issue = issue_in(&stuck, KEY).unwrap();
        let entry = record(&d).unwrap();
        let mut agents = Vec::new();
        for _ in 0..5 {
            let (agent, host, rotation) = d
                .resolver_place(&config, &limits, AGENTS, (KEY, &entry), &issue.labels)
                .unwrap();
            if agent == AgentKind::Antigravity {
                assert_eq!(host, "macbook-setup", "where Antigravity is ready");
            }
            d.commit_rotation(rotation.expect("a turn of the distribution"));
            agents.push(agent);
        }
        let count = |kind| agents.iter().filter(|a| **a == kind).count();
        assert_eq!(
            (
                count(AgentKind::ClaudeCode),
                count(AgentKind::Codex),
                count(AgentKind::Antigravity)
            ),
            (2, 2, 1),
            "{agents:?}"
        );
        // The next turns are Claude Code, Codex, Antigravity again: the issue that stalled
        // with Antigravity gets another agent on Antigravity's turn.
        let mut stalled = entry.clone();
        stalled.stalled_agent = Some(AgentKind::Antigravity);
        for _ in 0..2 {
            let (_, _, rotation) = d
                .resolver_place(&config, &limits, AGENTS, (KEY, &entry), &issue.labels)
                .unwrap();
            d.commit_rotation(rotation.unwrap());
        }
        let (agent, _, _) = d
            .resolver_place(&config, &limits, AGENTS, (KEY, &entry), &issue.labels)
            .unwrap();
        assert_eq!(agent, AgentKind::Antigravity, "its turn");
        let (agent, _, _) = d
            .resolver_place(&config, &limits, AGENTS, (KEY, &stalled), &issue.labels)
            .unwrap();
        assert_ne!(
            agent,
            AgentKind::Antigravity,
            "not the agent it stalled with"
        );
    }

    /// The machine a run hung on goes last: another with a free slot takes the next start,
    /// even before the machine the issue stalled on; it only when no other does.
    #[tokio::test]
    async fn the_next_start_after_a_hang_goes_to_another_machine() {
        let dir = tempfile::tempdir().unwrap();
        let (d, mut config, _) = super::super::tests::fleet_scene(dir.path(), &[]);
        config.set_state("a", "o/r", RepoState::Active);
        config.save(&d.config_dir).unwrap();
        let stuck = queue_stuck(&d, 1, false);
        let limits = Limits::from(&config.dispatch);
        let issue = issue_in(&stuck, KEY).unwrap();
        let mut entry = record(&d).unwrap();
        entry.host = Some("macbook-setup".into());
        entry.hung_on = Some("macbook-setup".into());
        let (_, host, _) = d
            .resolver_place(&config, &limits, AGENTS, (KEY, &entry), &issue.labels)
            .unwrap();
        assert_eq!(host, "winpc");
        for n in 1..=2 {
            let key = format!("a/o/x#{n}");
            d.remote_map().insert(
                key.clone(),
                super::super::RemoteRun {
                    host: "winpc".into(),
                    meta: meta(&key),
                    spec: spec(),
                    cwd: "/tmp".into(),
                    restarts: 0,
                    exited: false,
                    started_at: now_secs(),
                    adopted_at: 0,
                },
            );
        }
        let (_, host, _) = d
            .resolver_place(&config, &limits, AGENTS, (KEY, &entry), &issue.labels)
            .unwrap();
        assert_eq!(host, "macbook-setup", "no other has a slot");
    }

    /// Mixed load: workers and resolver attempts never take more than the total limit or this
    /// computer's own maximum.
    #[tokio::test]
    async fn the_limits_hold_with_mixed_load() {
        let dir = tempfile::tempdir().unwrap();
        let d = scene(dir.path(), RepoState::Active, true);
        let mut config = d.current_config().unwrap();
        config.local_host.max_workers = Some(1);
        let slots = 3;
        d.hub.start(meta("a/o/r#9"), sh("sleep 60"), 0).unwrap();
        let stuck = queue_stuck(&d, 2, false);
        d.start_resolvers(&config, &stuck, &limits(), AGENTS, slots, true)
            .await;
        d.start_resolvers(&config, &stuck, &limits(), AGENTS, slots, false)
            .await;
        // This computer is full: no resolver starts on it.
        assert_eq!(starts(&d), 0);
        assert_eq!(d.hub.local_count(), 1);
        // Room here but not in the total: nothing on top of it (#1531).
        config.local_host.max_workers = Some(4);
        d.start_resolvers(&config, &stuck, &limits(), AGENTS, 1, false)
            .await;
        assert_eq!(starts(&d), 0, "the total of one is taken by the worker");
        // Room in both: the resolver takes what the total leaves, no more.
        d.start_resolvers(&config, &stuck, &limits(), AGENTS, slots, false)
            .await;
        assert_eq!(starts(&d), 2);
        assert!(d.global_count() <= slots);
        d.hub.stop("a/o/r#9");
    }

    /// This computer is full: the resolver run goes to a worker machine with a free slot.
    #[tokio::test]
    async fn a_resolver_run_goes_to_a_worker_machine_with_a_free_slot() {
        let dir = tempfile::tempdir().unwrap();
        let (d, mut config, _) = super::super::tests::fleet_scene(dir.path(), &[]);
        config.set_state("a", "o/r", RepoState::Active);
        config.save(&d.config_dir).unwrap();
        let stuck = queue_stuck(&d, 1, false);
        let limits = Limits::from(&config.dispatch);
        let entry = record(&d).unwrap();
        let issue = issue_in(&stuck, KEY).unwrap();
        let (_, host, _) = d
            .resolver_place(&config, &limits, AGENTS, (KEY, &entry), &issue.labels)
            .unwrap();
        assert_ne!(host, LOCAL, "this computer is at its maximum");
        // Where it stalled goes first, when that machine has a slot.
        let mut there = entry.clone();
        there.host = Some("macbook-setup".into());
        let (_, host, _) = d
            .resolver_place(&config, &limits, AGENTS, (KEY, &there), &issue.labels)
            .unwrap();
        assert_eq!(host, "macbook-setup");
        // A worker machine at its own maximum takes none either.
        d.remote_map().insert(
            "a/o/x#1".into(),
            super::super::RemoteRun {
                host: "winpc".into(),
                meta: meta("a/o/x#1"),
                spec: spec(),
                cwd: "/tmp".into(),
                restarts: 0,
                exited: false,
                started_at: now_secs(),
                adopted_at: 0,
            },
        );
        d.remote_map().insert(
            "a/o/x#2".into(),
            super::super::RemoteRun {
                host: "winpc".into(),
                meta: meta("a/o/x#2"),
                spec: spec(),
                cwd: "/tmp".into(),
                restarts: 0,
                exited: false,
                started_at: now_secs(),
                adopted_at: 0,
            },
        );
        let mut win = entry;
        win.host = Some("winpc".into());
        let (_, host, _) = d
            .resolver_place(&config, &limits, AGENTS, (KEY, &win), &issue.labels)
            .unwrap();
        assert_eq!(host, "macbook-setup", "winpc is full");
        d.hub.kill_all();
    }

    /// A resolver run on a worker machine that asked there waits for the answer: its attempt is
    /// not taken for a lost run that starts again.
    #[tokio::test]
    async fn a_remote_resolver_question_waits_for_the_answer() {
        let dir = tempfile::tempdir().unwrap();
        let d = scene(dir.path(), RepoState::Active, true);
        let m = running(&d);
        d.resolver_runs_mut().insert(m.run_id.clone());
        d.remote_map().insert(
            KEY.into(),
            super::super::RemoteRun {
                host: "sat".into(),
                meta: m.clone(),
                spec: spec(),
                cwd: "~/wt".into(),
                restarts: 0,
                exited: false,
                started_at: now_secs(),
                adopted_at: 0,
            },
        );
        d.fleet.note_parked(KEY);
        d.settle_remote_parks();
        assert_eq!(record(&d).unwrap().state, State::Asked);
        assert!(!d.resolver_runs_mut().contains(&m.run_id));
        assert!(!d.remote_map().contains_key(KEY), "its slot is free");
        d.hub.kill_all();
    }

    /// A machine drains its waiting runs for an update: a resolver run there is not resumed in
    /// place as a worker, its attempt waits for a system slot again without costing a start.
    #[tokio::test]
    async fn a_drained_resolver_run_goes_back_to_the_resolver_queue() {
        let dir = tempfile::tempdir().unwrap();
        let d = scene(dir.path(), RepoState::Active, true);
        let m = running(&d);
        d.resolver_runs_mut().insert(m.run_id.clone());
        d.remote_map().insert(
            KEY.into(),
            super::super::RemoteRun {
                host: "sat".into(),
                meta: m.clone(),
                spec: spec(),
                cwd: "~/wt".into(),
                restarts: 0,
                exited: false,
                started_at: 0,
                adopted_at: 0,
            },
        );
        let idle = super::super::resume_runs::tests::info(KEY, false, true);
        d.fleet.set_for_test(
            "sat",
            crate::fleet::SatFacts {
                online: true,
                outdated: true,
                updating: true,
                issues: set(&[KEY]),
                workers: std::iter::once((KEY.to_owned(), idle)).collect(),
                ..crate::fleet::SatFacts::default()
            },
        );
        d.drain_for_updates().await;
        // Its lease and remote run are gone: nothing holds a slot or waits to resume.
        assert!(!d.remote_map().contains_key(KEY), "ended for the update");
        let entry = record(&d).unwrap();
        assert_eq!(
            (entry.state, entry.run_id.as_str(), entry.starts),
            (State::Queued, "", 0),
            "back in the queue, the start not counted"
        );
        assert!(!d.resolver_runs_mut().contains(&m.run_id));
        assert_eq!(d.system_need().resolver_waiting, 1);
        // Not resumed in place as a worker once the machine runs the new build.
        d.fleet.set_for_test(
            "sat",
            crate::fleet::SatFacts {
                online: true,
                ..crate::fleet::SatFacts::default()
            },
        );
        d.resume_drained().await;
        assert!(!d.remote_map().contains_key(KEY), "no restart in place");
        d.hub.kill_all();
    }

    #[tokio::test]
    async fn a_full_disk_holds_attempts_without_asking() {
        let dir = tempfile::tempdir().unwrap();
        let d = scene(dir.path(), RepoState::Active, true);
        let config = d.current_config().unwrap();
        let at = now_secs() - resolver::QUEUE_TIMEOUT_SECS - 60;
        let entry = Entry::queued(&Stall::new(StallCause::NoResult, None, at), None, at);
        resolver::update(&d.state_dir, now_secs(), |s| s.insert(KEY.into(), entry)).unwrap();
        // The disk guard held new local work for the whole hour: the wait starts again.
        d.hold_resolvers();
        d.start_resolvers(
            &config,
            &model("stalled", &["stalled"]),
            &limits(),
            (AgentKind::ClaudeCode, false),
            0,
            true,
        )
        .await;
        assert_eq!(record(&d).unwrap().state, State::Queued);
    }

    /// The model during the classifier's first poll: `o/r` read in this run when `fresh`, the
    /// whole poll not ended yet.
    fn first_poll(fresh: bool, readiness: &str) -> ReadModel {
        let mut m = model(readiness, &[readiness]);
        m.polled_at = None;
        m.repos[0].polled_at =
            fresh.then(|| time::OffsetDateTime::from_unix_timestamp(4_000_000_000).unwrap());
        m
    }

    /// #1422: right after the start the system slots stay free of new issues until the repos
    /// the resolver may work in were read; then they are free again, also when nothing is stuck.
    #[test]
    fn the_start_keeps_the_system_slots_until_the_need_is_known() {
        let dir = tempfile::tempdir().unwrap();
        let d = scene(dir.path(), RepoState::Active, true);
        let config = d.current_config().unwrap();
        let unread = first_poll(false, "ready");
        assert!(!need_known(&config, &unread));
        let lines = gitoodo_core::logging::capture_json("dispatcher", || {
            assert_eq!(d.start_reserve(&config, &unread), 2);
            assert_eq!(d.start_reserve(&config, &unread), 2, "kept every round");
            // `o/r` read, nothing stuck: the need is zero and the slots go back at once.
            let read = first_poll(true, "ready");
            assert!(need_known(&config, &read));
            assert_eq!(d.start_reserve(&config, &read), 0);
            // Once known, never kept again in this run.
            assert_eq!(d.start_reserve(&config, &unread), 0);
        });
        let events: Vec<&str> = lines
            .iter()
            .filter_map(|l| l["event"].as_str())
            .filter(|e| e.starts_with("dispatch.system_reserve"))
            .collect();
        assert_eq!(
            events,
            [
                "dispatch.system_reserve_start",
                "dispatch.system_reserve_end"
            ]
        );
    }

    /// Nothing is kept when the resolver cannot need a slot: it is off, there are no system
    /// slots, or the classifier ended a whole poll already.
    #[test]
    fn nothing_is_kept_when_the_resolver_cannot_need_it() {
        let dir = tempfile::tempdir().unwrap();
        let off = scene(dir.path(), RepoState::Active, false);
        let config = off.current_config().unwrap();
        assert_eq!(off.start_reserve(&config, &first_poll(false, "ready")), 0);
        let dir = tempfile::tempdir().unwrap();
        let d = scene(dir.path(), RepoState::Active, true);
        assert_eq!(
            d.start_reserve(&pool_only(&d), &first_poll(false, "ready")),
            0
        );
        let dir = tempfile::tempdir().unwrap();
        let d = scene(dir.path(), RepoState::Active, true);
        let config = d.current_config().unwrap();
        assert_eq!(d.start_reserve(&config, &model("ready", &[])), 0);
    }

    /// An attempt waiting in `resolver.json` uses its system slot at once; only the rest is
    /// kept. Its repo is read first in the classifier's poll (`classifier::poll_order`), and the
    /// attempt starts as soon as a read of its repo in this run saw the stall.
    #[test]
    fn a_waiting_attempt_from_the_file_takes_its_slot_and_starts_on_its_repos_read() {
        let dir = tempfile::tempdir().unwrap();
        let d = scene(dir.path(), RepoState::Active, true);
        let config = d.current_config().unwrap();
        let stall = stuck_since(&d, 3600);
        let mut running = Entry::queued(&stall, None, now_secs() - 60);
        running.state = State::Running;
        resolver::update(&d.state_dir, now_secs(), |s| {
            s.insert("a/o/r#2".into(), running.clone());
        })
        .unwrap();
        assert_eq!(d.start_reserve(&config, &first_poll(false, "stalled")), 1);
        // The attempt's repo counts as read once the classifier read it in this run, before the
        // whole poll ended; a kept model from the last run does not count.
        let at = now_secs();
        assert!(!polled_after(&first_poll(false, "stalled"), KEY, at));
        assert!(polled_after(&first_poll(true, "stalled"), KEY, at));
        assert!(!polled_after(
            &first_poll(true, "stalled"),
            "a/o/other#1",
            at
        ));
    }

    /// #1422: during the classifier's first poll each repo is swept as soon as it was read, once;
    /// a repo not read yet waits.
    #[tokio::test]
    async fn the_first_poll_sweeps_each_repo_once_it_was_read() {
        let dir = tempfile::tempdir().unwrap();
        let d = scene(dir.path(), RepoState::Active, true);
        let config = d.current_config().unwrap();
        let stall = stuck_since(&d, 3 * 24 * 3600);
        d.sweep_resolvers(&config, &first_poll(false, "stalled"))
            .await;
        assert!(record(&d).is_none(), "not read yet");
        d.sweep_resolvers(&config, &first_poll(true, "stalled"))
            .await;
        let entry = record(&d).unwrap();
        assert_eq!(
            (entry.state, entry.backlog, entry.episode),
            (State::Queued, true, stall.at)
        );
        // Swept once: removed, the next round of the same poll leaves it.
        resolver::update(&d.state_dir, now_secs(), |s| s.remove(KEY)).unwrap();
        d.sweep_resolvers(&config, &first_poll(true, "stalled"))
            .await;
        assert!(record(&d).is_none());
        // The first whole poll sweeps everything.
        d.sweep_resolvers(&config, &model("stalled", &["stalled"]))
            .await;
        assert!(record(&d).is_some());
    }

    /// The adopted pull request of the care-order tests: no `stalled` label ever reaches it.
    const PULL: &str = "a/o/r!5";

    /// An active care order for [`PULL`] on the person's branch `alice/fix-5`.
    fn care_order(d: &Dispatcher) {
        use gitoodo_core::care_order::{CareOrder, Change, MergeBy, book::Book};
        Book::update(&d.state_dir, |book| {
            book.apply(
                "a",
                "o/r",
                &[Change::Started(CareOrder {
                    number: 5,
                    author: "ghost".into(),
                    head_branch: "alice/fix-5".into(),
                    merge_by: MergeBy::Gitoodo,
                })],
                now_secs(),
            )
        })
        .unwrap();
    }

    fn pull_meta() -> Meta {
        let mut m = meta(PULL);
        m.number = 5;
        m.branch = "alice/fix-5".into();
        m
    }

    fn pull_record(d: &Dispatcher) -> Option<Entry> {
        resolver::load(&d.state_dir).get(PULL).cloned()
    }

    fn pull_stalled(d: &Dispatcher) -> bool {
        gitoodo_core::stall::load(&d.state_dir).contains_key(PULL)
    }

    /// A care-order pull request whose update ran into a conflict (hellerio!140): it carries no
    /// `stalled` label, its stall record is the truth. The resolver takes it on the person's
    /// branch instead of dropping it as `moved_on`, and its success clears the record, so the
    /// care order is bound again.
    #[tokio::test]
    async fn a_stuck_care_pull_request_reaches_the_resolver() {
        let dir = tempfile::tempdir().unwrap();
        let d = scene(dir.path(), RepoState::Active, true);
        care_order(&d);
        let config = d.current_config().unwrap();
        d.give_up(&pull_meta(), StallCause::Conflict, None).await;
        assert_eq!(pull_record(&d).expect("queued").state, State::Queued);
        // The poll knows no issue of the pull request, and never a `stalled` label on it.
        d.start_resolvers(
            &config,
            &model("ready", &["ready"]),
            &limits(),
            AGENTS,
            4,
            true,
        )
        .await;
        let entry = pull_record(&d).expect("not dropped as moved on");
        // Begun (its process cannot start here, so it waits for its next start).
        assert_eq!((entry.state, entry.starts), (State::Queued, 1));
        assert_eq!(
            d.resolver_meta(&config, PULL, "t", AgentKind::ClaudeCode)
                .branch,
            "alice/fix-5",
            "the resolver works on the pull request's own branch"
        );
        // Resolved: the record goes, so the care order is bound again.
        let mut done = entry;
        done.state = State::Resolved;
        d.resolver_unstall(&config, PULL, &done).await;
        assert!(!pull_stalled(&d));
    }

    /// The sweep finds a stuck care-order pull request by its record, and a resolver run that
    /// asked a question there hands the pull request to that question.
    #[tokio::test]
    async fn the_sweep_takes_a_stuck_care_pull_request_and_its_question_parks_it() {
        let dir = tempfile::tempdir().unwrap();
        let d = scene(dir.path(), RepoState::Active, true);
        care_order(&d);
        let config = d.current_config().unwrap();
        let stall = Stall::new(StallCause::Conflict, None, now_secs() - 3600);
        gitoodo_core::stall::record(&d.state_dir, PULL, stall.clone()).unwrap();
        d.sweep_now(&config, &model("ready", &["ready"]), now_secs())
            .await;
        let entry = pull_record(&d).expect("queued by the sweep");
        assert_eq!(
            (entry.state, entry.backlog, entry.episode),
            (State::Queued, true, stall.at)
        );
        // Without a care order it is nobody's: the sweep leaves it.
        resolver::update(&d.state_dir, now_secs(), |s| s.remove(PULL)).unwrap();
        gitoodo_core::care_order::book::Book::update(&d.state_dir, |b| b.remove(PULL)).unwrap();
        d.sweep_now(&config, &model("ready", &["ready"]), now_secs())
            .await;
        assert!(pull_record(&d).is_none());
        // A run that asked on the pull request: the question parks the care order, not the
        // record.
        care_order(&d);
        d.resolver_asked(&pull_meta());
        assert!(!pull_stalled(&d));
    }

    /// With the resolver switched off a stuck care-order pull request is asked about once,
    /// instead of sitting forever (here the forge is unreachable, so the record says so).
    #[tokio::test]
    async fn a_stuck_care_pull_request_asks_once_where_the_resolver_is_off() {
        let dir = tempfile::tempdir().unwrap();
        let d = scene(dir.path(), RepoState::Active, false);
        care_order(&d);
        d.give_up(&pull_meta(), StallCause::Conflict, None).await;
        let entry = pull_record(&d).expect("asked");
        assert_eq!(
            (entry.state, entry.reason.as_deref()),
            (State::Asked, Some(resolver::POST_FAILED))
        );
        assert_eq!(stalled_notices(&d), 1);
        // The sweep does not ask a second time.
        d.sweep_now(
            &d.current_config().unwrap(),
            &model("ready", &["ready"]),
            now_secs() + 3600,
        )
        .await;
        assert_eq!(pull_record(&d).unwrap().at, entry.at);
    }
}
