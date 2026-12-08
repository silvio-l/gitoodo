//! One triage pass over a repository, run by the classifier before its reconcile pass: answers
//! to duplicate questions are applied, then up to [`super::MAX_PER_PASS`] new or substantially
//! changed issues are triaged and the effects written (labels, dependencies, question, note).
//! A failed write is logged and the rest goes on; nothing here ends the classifier's poll.

use super::agent::{Agent, CallError, Usage, below};
use super::fingerprint::Fingerprint;
use super::output::{self, Duplicate, Readiness, Verdict};
use super::plan::{self, Due, Facts, Skip};
use super::store::{BacklogProgress, Caps, Outcome, Record, Store, Take, day_of};
use super::texts::{fill, texts};
use super::{
    ACCOUNT_FACTOR, BACKLOG_PER_PASS, ISSUE_CALLS_PER_DAY, MAX_PER_PASS, RUNAWAY_CALLS_PER_HOUR,
    event,
};
use crate::agent::AgentKind;
use crate::forge::ForgeError;
use crate::forge::maintenance::ManagedIssue;
use crate::forge_language::Locale;
use crate::model::{Issue, IssueKind};
use crate::orchestration::Target;
use crate::orchestration::catalog::{BLOCKED, NEEDS_HUMAN};
use crate::orchestration::config::{Backlog, Config};
use crate::question::BlockKind;
use crate::question_render::{AskOption, AskQuestion, AskSpec, render_in};
use crate::step_status::FaultKind;
use crate::store::settings::AiConfig;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use time::OffsetDateTime;

/// Id prefixes of triage's questions. Not the intake's (`intake-`), so the intake leaves them
/// to the generic answer detection; the duplicate answer is applied here first.
pub const DECISION_ID: &str = "triage-decision-";
pub const DUPLICATE_ID: &str = "triage-dup-";
/// Marks the triage note; `v1` is the note's version.
pub const NOTE_MARKER: &str = "<!-- gitoodo:triage v1";

/// What the pass needs besides the repository.
pub struct Context<'a> {
    pub agent: &'a dyn Agent,
    pub ai: &'a AiConfig,
    pub state_dir: &'a Path,
    pub now: OffsetDateTime,
    /// The daemon writer's gate: held for the forge writes, not during the model calls, so a
    /// worker's request never waits for a model.
    /// Only the triaged repository is held (`crate::orchestration::gate`).
    pub gate: Option<&'a crate::orchestration::gate::Gate>,
}

async fn hold<'g>(
    gate: Option<&'g crate::orchestration::gate::Gate>,
    repo: &str,
    issue: Option<u64>,
) -> Option<crate::orchestration::gate::RepoGuard<'g>> {
    match (gate, issue) {
        (Some(gate), Some(number)) => Some(gate.issue(repo, number).await),
        (Some(gate), None) => Some(gate.repo(repo).await),
        (None, _) => None,
    }
}
/// What one pass did, for the log and the tests.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Summary {
    pub baseline: usize,
    pub triaged: Vec<u64>,
    pub failed: Vec<u64>,
    pub calls: u32,
    pub usage: Usage,
    pub budget_exhausted: bool,
    pub duplicates_answered: usize,
    /// Older issues triaged in this pass (#1471), also in `triaged` or `failed`.
    pub backlog: Vec<u64>,
    /// Why the older issues waited in this pass; `None` when they ran or nothing is left.
    pub backlog_held: Option<Held>,
}

/// Why a pass stopped calling.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Held {
    /// Today's calls are used up (a cap the user chose).
    Budget,
    /// The agent is used beyond the user's threshold, as for new workers.
    Usage,
    /// More calls within the hour than ever needed: something loops, triage pauses until the
    /// next hour ([`super::RUNAWAY_CALLS_PER_HOUR`]).
    Runaway,
    /// No agent installed, or every one at its limit.
    NoAgent,
    /// The call failed; tried again on the next poll.
    CallFailed,
    /// The state file cannot be written: a call now would be forgotten and made again.
    Store,
    /// New issues still wait (older issues only).
    NewIssues,
}

impl Held {
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::Budget => "budget",
            Self::Usage => "usage",
            Self::Runaway => "runaway",
            Self::NoAgent => "no_agent",
            Self::CallFailed => "call_failed",
            Self::Store => "store",
            Self::NewIssues => "new_issues",
        }
    }
}

fn repo_key(target: &Target) -> String {
    format!("{}/{}", target.config.account_id, target.config.full_name)
}

fn issue_key(target: &Target, number: u64) -> String {
    format!("{}#{number}", repo_key(target))
}

fn write_failed(issue: &str, step: &str, err: &ForgeError) {
    tracing::warn!(
        event = event::WRITE_FAILED,
        component = "triage",
        issue = %issue,
        step = %step,
        error = %err,
        "triage write failed"
    );
}

/// Whether triage runs on `target` now: switched on for the repository and the autopilot on.
#[must_use]
pub fn enabled(target: &Target) -> bool {
    target.config.triage && target.config.state.dispatches()
}

/// One pass at a time in this process, across accounts and repositories: the passes share one
/// state file and one agent, and the calls run one after the other (#1471).
fn turn() -> &'static tokio::sync::Mutex<()> {
    static TURN: std::sync::OnceLock<tokio::sync::Mutex<()>> = std::sync::OnceLock::new();
    TURN.get_or_init(|| tokio::sync::Mutex::new(()))
}

/// The store a failed save could not write, per state folder: the next pass of this process
/// goes on from it instead of the older file, so nothing is triaged twice while the disk is
/// full.
fn unsaved() -> std::sync::MutexGuard<'static, BTreeMap<std::path::PathBuf, Store>> {
    static UNSAVED: std::sync::OnceLock<std::sync::Mutex<BTreeMap<std::path::PathBuf, Store>>> =
        std::sync::OnceLock::new();
    UNSAVED
        .get_or_init(std::sync::Mutex::default)
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn load(dir: &Path) -> Store {
    unsaved()
        .get(dir)
        .cloned()
        .unwrap_or_else(|| Store::load(dir))
}

/// Writes the store; `false` when it could not (logged, and kept for the next pass).
fn save(store: &Store, dir: &Path) -> bool {
    match store.save(dir) {
        Ok(()) => {
            unsaved().remove(dir);
            true
        }
        Err(err) => {
            tracing::warn!(event = event::WRITE_FAILED, component = "triage", step = "store", error = %err, "triage store not saved");
            unsaved().insert(dir.to_path_buf(), store.clone());
            false
        }
    }
}

/// Which issues a call is for: the new and changed ones, or the older ones (#1471).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    New,
    Backlog,
}

/// What came of one issue.
enum Flow {
    /// Nothing called (passed over, or left for later).
    Passed,
    /// A call was made: triaged, or given up after two invalid answers.
    Called,
    /// No further call in this pass.
    Stop(Held),
}

/// One pass's state over a repository.
struct Pass<'a> {
    target: &'a Target,
    config: &'a Config,
    ctx: &'a Context<'a>,
    repo: String,
    store: Store,
    repo_labels: Vec<String>,
    titles: Vec<(u64, String)>,
    listed: BTreeSet<u64>,
    others: BTreeMap<u64, &'a Issue>,
    usage: crate::orchestration::dispatch::usage::UsageCache,
    day: String,
    now: i64,
    summary: Summary,
    /// The machines workers run on and their systems (`super::machines`), read once per pass.
    machines: Vec<super::machines::Machine>,
    systems: BTreeSet<String>,
}

/// One pass over `target`. Reads the repository's issues once; a failed read ends the pass
/// (nothing is written from a partial read). New and changed issues first, oldest first; then,
/// where switched on and nothing new waits, a few of the older issues.
///
/// # Errors
/// The issues or labels could not be read.
pub async fn run(
    target: &Target,
    config: &Config,
    ctx: &Context<'_>,
) -> Result<Summary, ForgeError> {
    if !enabled(target) {
        return Ok(Summary::default());
    }
    let _turn = turn().lock().await;
    let repo = repo_key(target);
    let mut store = load(ctx.state_dir);
    if store.recheck_codex_login(ctx.agent).await {
        save(&store, ctx.state_dir);
    }
    let issues = target.adapter.managed_issues(&target.repo).await?;
    let open: Vec<&ManagedIssue> = issues
        .iter()
        .filter(|i| i.issue.open && i.issue.kind == IssueKind::Issue)
        .collect();
    let numbers: BTreeSet<u64> = open.iter().map(|i| i.issue.number).collect();
    store.retain_open(&repo, &numbers);
    let now = ctx.now.unix_timestamp();
    if !store.since.contains_key(&repo) {
        let summary = Summary {
            baseline: baseline(target, &mut store, &open, now),
            ..Summary::default()
        };
        save(&store, ctx.state_dir);
        return Ok(summary);
    }
    let bot = target.adapter.current_user().await?.login;
    let mut summary = Summary::default();
    {
        let _held = hold(ctx.gate, &repo, None).await;
        summary.duplicates_answered =
            duplicate_answers(target, config, &mut store, &open, &bot).await;
    }
    let repo_labels = label_names(target).await?;
    let (titles, listed) = listed(&open);
    let machines = super::machines::known(ctx.state_dir, config);
    let systems = super::machines::systems(&machines);
    let mut pass = Pass {
        target,
        config,
        ctx,
        repo: repo.clone(),
        store,
        repo_labels,
        titles,
        listed,
        others: open.iter().map(|i| (i.issue.number, &i.issue)).collect(),
        usage: crate::orchestration::dispatch::usage::UsageCache::load(ctx.state_dir),
        day: day_of(ctx.now),
        now,
        summary,
        machines,
        systems,
    };
    // Oldest first: the issue that waits longest is triaged first.
    let mut due: Vec<&ManagedIssue> = open.clone();
    due.sort_by_key(|a| a.created_at);
    let mut stopped = None;
    let mut calls = 0;
    for item in due {
        if calls >= MAX_PER_PASS {
            break;
        }
        match pass.one(item, Mode::New).await {
            Flow::Passed => {}
            Flow::Called => calls += 1,
            Flow::Stop(held) => {
                stopped = Some(held);
                break;
            }
        }
    }
    let left = waiting(target, config, (&pass.store, &pass.day), &open);
    let held = stopped.or_else(|| (!left.is_empty()).then_some(Held::NewIssues));
    if target.config.triage_backlog {
        pass.backlog(&open, held, MAX_PER_PASS.saturating_sub(calls))
            .await;
    } else {
        pass.store.backlog.remove(&repo);
    }
    if pass.store.backfill.contains(&repo) {
        // The older issues' progress counts those the backfill still labels too.
        let done = if target.config.triage_backlog {
            pass.store.backlog.get(&repo).is_none_or(|p| p.left == 0)
        } else {
            pass.relabel_left(&open) == 0
        };
        if done {
            pass.store.backfill.remove(&repo);
            tracing::info!(event = event::BACKLOG, component = "triage", repo = %repo, backfill = "done", "every open issue has its size and priority; the backfill ends");
        }
    }
    super::store::note_waiting(&mut pass.store, repo.clone(), left, now);
    if let Some(pending) = pass.store.pending.get_mut(&repo) {
        pending.held = stopped.map(|h| h.code().to_owned()).unwrap_or_default();
    }
    save(&pass.store, ctx.state_dir);
    Ok(pass.summary)
}

impl Pass<'_> {
    /// Triages `item` if it is due in `mode`.
    async fn one(&mut self, item: &ManagedIssue, mode: Mode) -> Flow {
        let issue = &item.issue;
        let key = issue_key(self.target, issue.number);
        let fingerprint = Fingerprint::of(&issue.title, &issue.body);
        let record = self.store.issues.get(&key).cloned();
        let due = plan::due(record.as_ref(), &fingerprint);
        match (mode, due) {
            (Mode::New, Due::Unchanged) if !unlabelled(record.as_ref(), issue, self.config) => {
                return Flow::Passed;
            }
            (Mode::New, _) => {}
            (Mode::Backlog, Due::Unchanged)
                if record
                    .as_ref()
                    .is_some_and(|r| r.outcome == Outcome::Baseline) => {}
            (Mode::Backlog, _) => return Flow::Passed,
        }
        if self.target.config.backlog_for(item.created_at) == Some(Backlog::New) {
            skipped(&key, "backlog");
            return Flow::Passed;
        }
        let previous = record
            .as_ref()
            .map(|r| r.labels.clone())
            .unwrap_or_default();
        let (human_labels, human_canonical, status) = people(self.config, issue, &previous);
        let facts = facts_of(item, &human_labels, &human_canonical);
        let busy = Facts {
            canonical: &status,
            ..facts.clone()
        };
        let skip = if plan::busy(&status) {
            Some(Skip::Busy)
        } else {
            plan::skip(&facts)
        };
        let only = plan::labels_only(skip, &issue.labels, &previous, &self.config.profile);
        // Read before and unchanged: only for the size or priority it lacks, never in full.
        let relabel = mode == Mode::New && due == Due::Unchanged;
        if relabel && !only.any() {
            return Flow::Passed;
        }
        // Counts as checked in the older issues' progress: one of them, or one the backfill
        // labels (`Store::backfill`).
        let backfilled =
            mode == Mode::Backlog || (relabel && self.store.backfill.contains(&self.repo));
        if let Some(skip) = skip.filter(|_| !only.any()) {
            skipped(&key, skip.code());
            if matches!(skip, Skip::Ours | Skip::Labelled) {
                let mut checked = plain(fingerprint, Outcome::Skipped, self.now, previous);
                checked.backlog = mode == Mode::Backlog;
                self.store.issues.insert(key, checked);
            }
            return Flow::Passed;
        }
        let locale = self.config.forge_writing.locale(
            self.target.config.forge_language,
            &format!("{}\n\n{}", issue.title, issue.body),
        );
        let (kind, asked) = match self.call(issue, mode, locale, &key).await {
            Ok(called) => called,
            Err(held) => return Flow::Stop(held),
        };
        let verdict = match asked {
            // A check on a real machine of a system a worker machine runs is the worker's.
            Asked::Verdict(mut verdict) => {
                verdict.hand_device_checks(&self.systems);
                verdict
            }
            Asked::Budget => {
                if mode == Mode::New {
                    self.summary.budget_exhausted = true;
                    // Once per repository and day; the next passes wait silently.
                    if self.store.spend.exhausted.insert(self.repo.clone()) {
                        let limit = self.ctx.ai.triage.cap();
                        tracing::info!(event = event::BUDGET_EXHAUSTED, component = "triage", repo = %self.repo, limit = ?limit, "triage budget of the day used up");
                    }
                }
                return Flow::Stop(Held::Budget);
            }
            Asked::Repeat => return Flow::Passed,
            Asked::Runaway => return Flow::Stop(Held::Runaway),
            Asked::CallFailed(err) => {
                tracing::warn!(event = event::CALL_FAILED, component = "triage", issue = %key, agent = ?kind, reason = err.code(), "triage call failed");
                self.store
                    .pulse
                    .failed(FaultKind::Failing, err.code(), self.now);
                return Flow::Stop(Held::CallFailed);
            }
            Asked::Invalid(reason) => {
                tracing::info!(event = event::FAILED, component = "triage", issue = %key, reason = reason, "triage gave up on the issue");
                self.summary.failed.push(issue.number);
                self.store
                    .pulse
                    .failed(FaultKind::Failing, "invalid", self.now);
                let mut failed = plain(fingerprint, Outcome::Failed, self.now, previous);
                failed.backlog = backfilled;
                self.store.issues.insert(key, failed);
                if mode == Mode::Backlog {
                    self.summary.backlog.push(issue.number);
                }
                return Flow::Called;
            }
        };
        // A valid verdict proves triage can reach a working agent again; clear any prior
        // agent/login fault even if the issue became busy, edited or closed while the call ran.
        self.store.pulse.fault = None;
        let _held = hold(self.ctx.gate, &self.repo, Some(issue.number)).await;
        if only.any() {
            let mut sized = label_only(
                self.target,
                self.config,
                (issue.number, fingerprint, self.now),
                &verdict,
                (&previous, &mut self.repo_labels),
            )
            .await;
            sized.backlog = backfilled;
            if mode == Mode::Backlog {
                self.summary.backlog.push(issue.number);
            }
            self.store.pulse.worked(&key, self.now);
            self.store.issues.insert(key, sized);
            return Flow::Called;
        }
        let Some(mut applied) = finish(
            self.target,
            self.config,
            (issue.number, fingerprint),
            &verdict,
            &busy,
            Applying {
                previous: &previous,
                repo_labels: &mut self.repo_labels,
                others: &self.others,
                locale,
                now: self.now,
                own_rules: super::rules::OwnRules {
                    general: &self.ctx.ai.triage.rules,
                    repo: &self.target.config.triage_rules,
                }
                .any(),
            },
        )
        .await
        else {
            return Flow::Called;
        };
        applied.backlog = mode == Mode::Backlog;
        self.summary.triaged.push(issue.number);
        if mode == Mode::Backlog {
            self.summary.backlog.push(issue.number);
        }
        self.store.pulse.worked(&key, self.now);
        self.store.issues.insert(key, applied);
        Flow::Called
    }

    /// The call for `issue` in `mode`: an agent that cannot answer any issue now (not signed in,
    /// at its limit, the model or its CLI unsupported) is passed over and the next one asked;
    /// each turn passes one more over, so this ends with an answer or without an agent.
    async fn call(
        &mut self,
        issue: &Issue,
        mode: Mode,
        locale: Locale,
        key: &str,
    ) -> Result<(AgentKind, Asked), Held> {
        // Copies: the loop passes agents over while the input stands.
        let (titles, labels, machines) = (
            self.titles.clone(),
            self.repo_labels.clone(),
            self.machines.clone(),
        );
        let input = super::prompt::Input {
            number: issue.number,
            title: &issue.title,
            body: &issue.body,
            open: &titles,
            labels: &labels,
            language: locale.english_name(),
            machines: &machines,
            rules: super::rules::OwnRules {
                general: &self.ctx.ai.triage.rules,
                repo: &self.target.config.triage_rules,
            },
        };
        // The one-time backfill runs without the daily cap (`Store::backfill`).
        let limit = match mode {
            _ if self.store.backfill.contains(&self.repo) => None,
            Mode::New => self.ctx.ai.triage.cap(),
            Mode::Backlog => self.ctx.ai.triage.backlog_cap(),
        };
        loop {
            let kind = self.agent(mode)?;
            // No call without a state file that takes its result: one that is not remembered
            // would be made again on the next poll, with a second note on the issue.
            if !save(&self.store, self.ctx.state_dir) {
                return Err(Held::Store);
            }
            self.note_day();
            let asked = ask(
                self.ctx,
                kind,
                &input,
                &self.listed,
                &mut self.store,
                (&self.day, &self.repo, limit),
                key,
                &mut self.summary,
            )
            .await;
            if let Asked::CallFailed(err) = &asked
                && let Some(until) = err.passed_over_until(self.now)
            {
                self.pass_over(kind, err, until);
                continue;
            }
            return Ok((kind, asked));
        }
    }

    /// Passes `kind` over until `until` after `err`, a cause that holds for every issue (#1407).
    fn pass_over(&mut self, kind: AgentKind, err: &CallError, until: i64) {
        let model = plan::model_for(kind, &self.ctx.ai.triage.models);
        tracing::warn!(event = event::PASSED_OVER, component = "triage", repo = %self.repo, agent = super::agent::key(kind), model = %model, reason = err.code(), until = until, "triage passes the agent over");
        self.store.passed_over.insert(
            super::agent::key(kind).to_owned(),
            super::store::PassedOver {
                reason: err.code().to_owned(),
                model: model.to_owned(),
                until,
            },
        );
    }

    /// The agent for the next call in `mode`: one below the user's threshold for new workers,
    /// as the workers start only below it (`Held::Usage` above it), and not passed over after a
    /// failed call ([`Store::passed_over`]).
    ///
    /// Triage is the orchestrator's work, not a worker's: the orchestrator's agent goes first,
    /// whatever its share of the workers. When it cannot, the agents with a share of the worker
    /// distribution stand in before those the user gave none (#2269), largest share first.
    fn agent(&mut self, mode: Mode) -> Result<AgentKind, Held> {
        let first = self.ctx.ai.agents.orchestrator;
        let shares = self
            .config
            .dispatch
            .worker_pool
            .and_then(crate::orchestration::dispatch::pool::WorkerPool::weights);
        let mut others: Vec<AgentKind> =
            AgentKind::ALL.into_iter().filter(|k| *k != first).collect();
        if let Some(shares) = shares {
            let share = |kind: &AgentKind| {
                AgentKind::ALL
                    .iter()
                    .position(|k| k == kind)
                    .map_or(0, |i| shares[i])
            };
            others.sort_by_key(|k| std::cmp::Reverse(share(k)));
        }
        let installed: Vec<AgentKind> = std::iter::once(first)
            .chain(others)
            // Triage needs an agent with usage figures and a one-shot mode it knows (#1821).
            .filter(|k| (k.reports_usage() || *k == AgentKind::Pi) && self.ctx.agent.installed(*k))
            .collect();
        let order: Vec<AgentKind> = installed
            .iter()
            .copied()
            .filter(|k| {
                let model = plan::model_for(*k, &self.ctx.ai.triage.models);
                self.store
                    .passed_over_at(super::agent::key(*k), &model, self.now)
                    .is_none()
            })
            .collect();
        let free = |percent: u8| {
            order
                .iter()
                .copied()
                .find(|k| below(&self.usage, *k, self.now, percent))
        };
        // Without a daily cap the user's threshold for new workers is where triage stops, for new
        // and older issues alike.
        let threshold = self.config.dispatch.usage_threshold_percent.min(100);
        match (free(threshold), free(100)) {
            (Some(kind), _) => Ok(kind),
            (None, Some(_)) => Err(Held::Usage),
            (None, None) => {
                // Every installed agent passed over: the first one that needs the person names
                // the fault; at their limits they come back by themselves.
                let person = installed.iter().find_map(|k| {
                    let model = plan::model_for(*k, &self.ctx.ai.triage.models);
                    self.store
                        .passed_over_at(super::agent::key(*k), &model, self.now)
                        .filter(|p| p.reason != "limit")
                        .map(|p| format!("{}:{}", p.reason, super::agent::key(*k)))
                });
                let limited = !installed.is_empty() && person.is_none();
                if mode == Mode::New {
                    no_agent(self.ctx, &mut self.store, &self.repo, self.now, person);
                }
                if limited {
                    Err(Held::Usage)
                } else {
                    Err(Held::NoAgent)
                }
            }
        }
    }

    /// Logs the day's limits with the first call of a new day.
    fn note_day(&self) {
        if self.store.spend.day == self.day {
            return;
        }
        let limit = self.ctx.ai.triage.cap();
        tracing::info!(
            event = event::DAY,
            component = "triage",
            repo = %self.repo,
            repo_limit = ?limit,
            account_limit = ?limit.map(|l| l.saturating_mul(ACCOUNT_FACTOR)),
            backlog_limit = ?self.ctx.ai.triage.backlog_cap(),
            "triage starts a new day"
        );
    }

    /// The older issues (#1471): newest first, those a person labelled or Gitoodo wrote are
    /// checked without a call, the others take up to `room` calls (at most
    /// [`BACKLOG_PER_PASS`]) unless `held`. Notes the progress for the app.
    async fn backlog(&mut self, open: &[&ManagedIssue], held: Option<Held>, room: usize) {
        let mut older: Vec<&ManagedIssue> = open
            .iter()
            .copied()
            .filter(|item| {
                let key = issue_key(self.target, item.issue.number);
                self.store.issues.get(&key).is_some_and(|r| {
                    r.outcome == Outcome::Baseline
                        && plan::due(
                            Some(r),
                            &Fingerprint::of(&item.issue.title, &item.issue.body),
                        ) == Due::Unchanged
                })
            })
            .collect();
        older.sort_by_key(|item| std::cmp::Reverse(item.created_at));
        let mut held = held;
        let mut calls = 0;
        let room = room.min(BACKLOG_PER_PASS);
        let mut checked = 0_u32;
        for item in older {
            let before = self
                .store
                .issues
                .get(&issue_key(self.target, item.issue.number))
                .map(|r| r.outcome);
            if held.is_some() || calls >= room {
                // Only the checks without a call; the rest waits.
                if self.sweep(item) {
                    checked += 1;
                }
                continue;
            }
            match self.one(item, Mode::Backlog).await {
                Flow::Passed => {
                    let after = self
                        .store
                        .issues
                        .get(&issue_key(self.target, item.issue.number))
                        .map(|r| r.outcome);
                    if before != after {
                        checked += 1;
                    }
                }
                Flow::Called => {
                    calls += 1;
                    checked += 1;
                }
                Flow::Stop(reason) => held = Some(reason),
            }
        }
        let progress = self.progress(open, held.filter(|_| calls == 0));
        if checked > 0 {
            tracing::info!(event = event::BACKLOG, component = "triage", repo = %self.repo, checked = checked, triaged = self.summary.backlog.len(), left = progress.left, held = %progress.held, "older issues triaged");
        } else if progress.left > 0 {
            tracing::debug!(event = event::BACKLOG, component = "triage", repo = %self.repo, checked = 0, triaged = 0, left = progress.left, held = %progress.held, "older issues wait");
        }
        self.summary.backlog_held = held.filter(|_| progress.left > 0);
        self.store.backlog.insert(self.repo.clone(), progress);
    }

    /// Marks an older issue checked without a call when it needs none (a person labelled it,
    /// Gitoodo wrote it); `true` when it did.
    fn sweep(&mut self, item: &ManagedIssue) -> bool {
        let key = issue_key(self.target, item.issue.number);
        let previous = Vec::new();
        let (labels, canonical, _) = people(self.config, &item.issue, &previous);
        let facts = facts_of(item, &labels, &canonical);
        let skip = plan::skip(&facts);
        if plan::labels_only(skip, &item.issue.labels, &previous, &self.config.profile).any() {
            return false;
        }
        match skip {
            Some(Skip::Ours | Skip::Labelled) => {
                let fingerprint = Fingerprint::of(&item.issue.title, &item.issue.body);
                let mut checked = plain(fingerprint, Outcome::Skipped, self.now, previous);
                checked.backlog = true;
                self.store.issues.insert(key, checked);
                true
            }
            _ => false,
        }
    }

    /// The issues read before that the one-time backfill (`Store::backfill`) still labels; 0
    /// where it does not run.
    fn relabel_left(&self, open: &[&ManagedIssue]) -> usize {
        if !self.store.backfill.contains(&self.repo) {
            return 0;
        }
        queue(self.target, self.config, (&self.store, &self.day), open)
            .into_iter()
            .filter(|(_, relabel)| *relabel)
            .count()
    }

    /// How far the older issues got: checked so far, and those still to check (not busy, not in
    /// a backlog the repository leaves alone), with those the backfill still labels.
    fn progress(&self, open: &[&ManagedIssue], held: Option<Held>) -> BacklogProgress {
        let prefix = format!("{}#", self.repo);
        let done = self
            .store
            .issues
            .iter()
            .filter(|(key, r)| r.backlog && key.starts_with(&prefix))
            .count();
        let left = open
            .iter()
            .filter(|item| {
                let key = issue_key(self.target, item.issue.number);
                let Some(record) = self.store.issues.get(&key) else {
                    return false;
                };
                if record.outcome != Outcome::Baseline
                    || self.target.config.backlog_for(item.created_at) == Some(Backlog::New)
                {
                    return false;
                }
                let canonical: Vec<String> = self
                    .config
                    .profile
                    .labels(&item.issue.labels)
                    .into_iter()
                    .collect();
                plan::skip(&Facts {
                    canonical: &canonical,
                    ..facts_of(item, &item.issue.labels, &canonical)
                }) != Some(Skip::Busy)
            })
            .count()
            + self.relabel_left(open);
        let left = u32::try_from(left).unwrap_or(u32::MAX);
        let done = u32::try_from(done).unwrap_or(u32::MAX);
        // The pace for the time left: measured since the run last stopped for a reason other than
        // new issues going first (usage, a cap, a fault), so a pause does not slow the estimate.
        let (since, from) = self
            .store
            .backlog
            .get(&self.repo)
            .filter(|p| {
                p.since > 0
                    && (p.held.is_empty() || p.held == Held::NewIssues.code())
                    && p.from <= done
            })
            .map_or((self.now, done), |p| (p.since, p.from));
        BacklogProgress {
            done,
            since,
            from,
            left,
            held: held
                .filter(|_| left > 0)
                .map(|h| h.code().to_owned())
                .unwrap_or_default(),
            at: self.now,
        }
    }
}

/// The issues of `open` triage would still take up: new or changed, not in the backlog, not
/// passed over; oldest first, the order it takes them. For the status page and the queue; reads
/// only the store, no forge, no model.
fn waiting(
    target: &Target,
    config: &Config,
    (store, day): (&Store, &str),
    open: &[&ManagedIssue],
) -> Vec<u64> {
    queue(target, config, (store, day), open)
        .into_iter()
        .map(|(number, _)| number)
        .collect()
}

/// [`waiting`], each with whether triage read it before and takes it up only for the size or
/// priority it lacks ([`plan::labels_only`]).
fn queue(
    target: &Target,
    config: &Config,
    (store, day): (&Store, &str),
    open: &[&ManagedIssue],
) -> Vec<(u64, bool)> {
    let mut due: Vec<(&&ManagedIssue, bool)> = open
        .iter()
        .filter_map(|item| {
            let issue = &item.issue;
            let record = store.issues.get(&issue_key(target, issue.number));
            let relabel =
                plan::due(record, &Fingerprint::of(&issue.title, &issue.body)) == Due::Unchanged;
            if (relabel && !unlabelled(record, issue, config))
                || target.config.backlog_for(item.created_at) == Some(Backlog::New)
            {
                return None;
            }
            let previous = record.map(|r| r.labels.clone()).unwrap_or_default();
            let (labels, canonical, status) = people(config, issue, &previous);
            let facts = facts_of(item, &labels, &canonical);
            let skip = plan::skip(&facts);
            let only = plan::labels_only(skip, &issue.labels, &previous, &config.profile).any();
            (!plan::busy(&status)
                && !store.repeated(day, &issue_key(target, issue.number))
                && (only || (skip.is_none() && !relabel)))
                .then_some((item, relabel))
        })
        .collect();
    due.sort_by_key(|(item, _)| item.created_at);
    due.into_iter()
        .map(|(item, relabel)| (item.issue.number, relabel))
        .collect()
}

/// Whether an issue triage read before (`record`: skipped, or triaged for its size alone) lacks
/// a size or priority label it may still set ([`plan::missing`]): it is taken up again for them.
fn unlabelled(record: Option<&Record>, issue: &Issue, config: &Config) -> bool {
    record.is_some_and(|r| {
        matches!(r.outcome, Outcome::Skipped | Outcome::Triaged)
            && plan::missing(&issue.labels, &r.labels, &config.profile).any()
    })
}

/// Re-reads the issue (the call took a while: a worker may have taken it, or it was closed) and
/// writes the verdict's effects. `None` when the issue is no longer triage's to touch.
async fn finish(
    target: &Target,
    config: &Config,
    (number, fingerprint): (u64, Fingerprint),
    verdict: &Verdict,
    busy: &Facts<'_>,
    with: Applying<'_>,
) -> Option<Record> {
    let key = issue_key(target, number);
    let fresh = target
        .adapter
        .get_issue(&target.repo, number, IssueKind::Issue)
        .await
        .ok()?;
    let fresh_canonical: Vec<String> = config.profile.labels(&fresh.labels).into_iter().collect();
    let gone = !fresh.open
        || plan::skip(&Facts {
            canonical: &fresh_canonical,
            ..busy.clone()
        }) == Some(Skip::Busy);
    if gone {
        skipped(&key, "busy");
        return None;
    }
    // A person rewrote the issue while its call ran: the answer is for the old text. Nothing is
    // written; the next pass triages the new text (a typo fix does not count).
    if fingerprint.substantially_changed(&Fingerprint::of(&fresh.title, &fresh.body)) {
        tracing::info!(event = event::EDITED, component = "triage", issue = %key, "issue changed during triage");
        return None;
    }
    let with_now = with.now;
    let applied = apply(target, config, &fresh, verdict, with).await;
    tracing::info!(
        event = event::DONE,
        component = "triage",
        issue = %key,
        r#type = verdict.kind.code(),
        priority = verdict.priority,
        size = verdict.size.code(),
        ui = verdict.ui,
        readiness = verdict.readiness.code(),
        labels = %applied.labels.join(","),
        dependencies = verdict.depends_on.len(),
        duplicate = verdict.duplicate.as_ref().map_or(0, |d| d.of),
        question_id = %applied.question.as_deref().unwrap_or(""),
        "issue triaged"
    );
    Some(Record {
        fingerprint,
        outcome: Outcome::Triaged,
        at: with_now,
        labels: applied.labels,
        question: applied.question,
        duplicate_of: applied.duplicate_of,
        backlog: false,
    })
}

/// Sets only the size and priority labels of `verdict` an issue triage otherwise leaves alone
/// still lacks ([`plan::labels_only`], #2534): no type, note, question or dependency, never over
/// a label a person set. Re-reads the issue first: one closed or taken by a worker is left as it
/// is, a label set meanwhile stays.
async fn label_only(
    target: &Target,
    config: &Config,
    (number, fingerprint, now): (u64, Fingerprint, i64),
    verdict: &Verdict,
    (previous, repo_labels): (&[String], &mut Vec<String>),
) -> Record {
    let key = issue_key(target, number);
    let adapter = target.adapter.as_ref();
    let mut labels = previous.to_vec();
    let record = |labels: Vec<String>, outcome| Record {
        fingerprint: fingerprint.clone(),
        outcome,
        at: now,
        labels,
        question: None,
        duplicate_of: None,
        backlog: false,
    };
    let Ok(fresh) = adapter
        .get_issue(&target.repo, number, IssueKind::Issue)
        .await
    else {
        // Given up for this text, so a forge that does not answer costs no call on every pass.
        return record(labels, Outcome::Failed);
    };
    let canonical: Vec<String> = config.profile.labels(&fresh.labels).into_iter().collect();
    let missing = plan::missing(&fresh.labels, previous, &config.profile);
    if !fresh.open || plan::busy(&canonical) || !missing.any() {
        skipped(&key, "busy");
        return record(labels, Outcome::Skipped);
    }
    let mut wanted = Vec::new();
    if missing.size {
        wanted.push(plan::size_label(verdict.size, repo_labels));
    }
    if missing.priority {
        wanted.push(plan::priority_label(
            verdict.priority,
            repo_labels,
            &config.profile,
        ));
    }
    let mut names = Vec::new();
    for (name, spec) in wanted {
        if let Some(spec) = spec
            && !repo_labels.contains(&spec.name)
        {
            match adapter.put_repo_label(&target.repo, None, &spec).await {
                Ok(()) => repo_labels.push(spec.name.clone()),
                Err(err) => {
                    write_failed(&key, "create_label", &err);
                    return record(labels, Outcome::Failed);
                }
            }
        }
        names.push(name);
    }
    match adapter
        .add_labels(&target.repo, number, IssueKind::Issue, &names)
        .await
    {
        Ok(()) => labels.extend(names.iter().cloned()),
        Err(err) => write_failed(&key, "add_labels", &err),
    }
    tracing::info!(event = event::DONE, component = "triage", issue = %key, scope = "labels", size = verdict.size.code(), priority = verdict.priority, labels = %names.join(","), "issue sized and prioritised");
    record(labels, Outcome::Triaged)
}

/// What [`plan::skip`] reads of `item`, with the labels a person set.
fn facts_of<'a>(
    item: &'a ManagedIssue,
    labels: &'a [String],
    canonical: &'a [String],
) -> Facts<'a> {
    Facts {
        open: item.issue.open,
        pull: item.issue.kind == IssueKind::Pull,
        body: &item.issue.body,
        labels,
        canonical,
        issue_type: item
            .issue_type
            .as_deref()
            .filter(|t| !t.eq_ignore_ascii_case("issue")),
    }
}

async fn label_names(target: &Target) -> Result<Vec<String>, ForgeError> {
    Ok(target
        .adapter
        .repo_labels(&target.repo)
        .await?
        .into_iter()
        .map(|l| l.spec.name)
        .collect())
}

/// The open issues for the prompt, newest first (a dependency or duplicate is most likely among
/// recent issues), and the numbers the model may name.
fn listed(open: &[&ManagedIssue]) -> (Vec<(u64, String)>, BTreeSet<u64>) {
    let mut listed: Vec<&ManagedIssue> = open.to_vec();
    listed.sort_by_key(|a| std::cmp::Reverse(a.created_at));
    let titles: Vec<(u64, String)> = listed
        .iter()
        .map(|i| (i.issue.number, i.issue.title.clone()))
        .collect();
    let numbers = titles
        .iter()
        .take(super::prompt::MAX_OPEN + 1)
        .map(|(n, _)| *n)
        .collect();
    (titles, numbers)
}

/// Records the issues open when triage starts on the repository: the backlog, read, never
/// triaged. Returns how many.
fn baseline(target: &Target, store: &mut Store, open: &[&ManagedIssue], now: i64) -> usize {
    for item in open {
        store.issues.insert(
            issue_key(target, item.issue.number),
            plain(
                Fingerprint::of(&item.issue.title, &item.issue.body),
                Outcome::Baseline,
                now,
                Vec::new(),
            ),
        );
    }
    let repo = repo_key(target);
    store.since.insert(repo.clone(), now);
    tracing::info!(event = event::BASELINE, component = "triage", repo = %repo, issues = open.len(), "triage started on the repository");
    open.len()
}

/// The issue's labels a person set (actual and canonical names), and all its canonical labels.
/// The labels triage set itself (`previous`) are no person's: they do not make it "labelled".
fn people(
    config: &Config,
    issue: &Issue,
    previous: &[String],
) -> (Vec<String>, Vec<String>, Vec<String>) {
    let human: Vec<String> = issue
        .labels
        .iter()
        .filter(|l| !previous.iter().any(|p| p.eq_ignore_ascii_case(l)))
        .cloned()
        .collect();
    let human_canonical = config.profile.labels(&human).into_iter().collect();
    let all = config.profile.labels(&issue.labels).into_iter().collect();
    (human, human_canonical, all)
}

/// A record without question or duplicate.
fn plain(fingerprint: Fingerprint, outcome: Outcome, at: i64, labels: Vec<String>) -> Record {
    Record {
        fingerprint,
        outcome,
        at,
        labels,
        question: None,
        duplicate_of: None,
        backlog: false,
    }
}

/// No agent can take the call. `person`: why one needs the person (`login:codex`, the code of
/// its failed call and the agent), which shows at once on the status page.
fn no_agent(ctx: &Context<'_>, store: &mut Store, repo: &str, now: i64, person: Option<String>) {
    tracing::info!(event = event::NO_AGENT, component = "triage", repo = %repo, reason = person.as_deref().unwrap_or_default(), "no agent with capacity for triage");
    // At its usage limit an agent comes back by itself; none installed, or one not signed in,
    // without the model or with a CLI too old, needs the user.
    if !AgentKind::ALL
        .into_iter()
        .any(|k| (k.reports_usage() || k == AgentKind::Pi) && ctx.agent.installed(k))
    {
        store.pulse.failed(FaultKind::NoModel, "", now);
    } else if let Some(detail) = person {
        store.pulse.failed(FaultKind::Failing, &detail, now);
    }
}

fn skipped(issue: &str, reason: &str) {
    tracing::debug!(event = event::SKIPPED, component = "triage", issue = %issue, reason = reason, "issue not triaged");
}

enum Asked {
    Verdict(Verdict),
    Budget,
    /// The issue had its calls today (the repeat guard): passed over, the others go on.
    Repeat,
    /// The hour's calls reached the runaway bound.
    Runaway,
    CallFailed(CallError),
    Invalid(&'static str),
}

/// The call with one retry after an invalid answer; each attempt takes one call from the budget.
#[expect(
    clippy::too_many_arguments,
    reason = "one call site, the pieces of one call"
)]
async fn ask(
    ctx: &Context<'_>,
    kind: AgentKind,
    input: &super::prompt::Input<'_>,
    listed: &BTreeSet<u64>,
    store: &mut Store,
    (day, repo, limit): (&str, &str, Option<u32>),
    key: &str,
    summary: &mut Summary,
) -> Asked {
    let model = plan::model_for(kind, &ctx.ai.triage.models);
    let system = super::prompt::system_with(input.language, &input.rules);
    // The person's reference documents: the glossary and those the issue names in full.
    let user = crate::knowledge::with_section(
        super::prompt::user(input),
        &crate::knowledge::prompt_section_here(&[input.title, input.body]),
    );
    let account = repo.split('/').next().unwrap_or_default();
    let mut message = user.clone();
    let mut reason = "schema";
    for attempt in 1..=2_u32 {
        let caps = Caps {
            repo: limit,
            account: limit.map(|l| l.saturating_mul(ACCOUNT_FACTOR)),
        };
        match store.take_call((day, ctx.now.unix_timestamp()), account, key, caps) {
            Take::Call => {}
            Take::Budget => return Asked::Budget,
            Take::Repeat { first } => {
                if first {
                    tracing::warn!(event = event::REPEAT, component = "triage", issue = %key, calls = ISSUE_CALLS_PER_DAY, "the issue had its triage calls for today; passed over until tomorrow");
                }
                return Asked::Repeat;
            }
            Take::Runaway { first } => {
                if first {
                    tracing::warn!(event = event::RUNAWAY, component = "triage", repo = %repo, calls = RUNAWAY_CALLS_PER_HOUR, "more triage calls within the hour than ever needed; triage pauses until the next hour");
                }
                return Asked::Runaway;
            }
        }
        summary.calls += 1;
        let started = std::time::Instant::now();
        // The mark shows the running call on the status page (`crate::system_slots`).
        let call = crate::system_slots::TriageCall::start_on(
            ctx.state_dir,
            OffsetDateTime::now_utc().unix_timestamp(),
            key,
        );
        let reply = ctx.agent.ask(kind, &model, &system, &message).await;
        drop(call);
        let reply = match reply {
            Ok(reply) => reply,
            Err(err) => return Asked::CallFailed(err),
        };
        summary.usage.input += reply.usage.input;
        summary.usage.cached += reply.usage.cached;
        summary.usage.output += reply.usage.output;
        if let Some(cost) = reply.usage.cost_usd {
            *summary.usage.cost_usd.get_or_insert(0.0) += cost;
        }
        tracing::info!(
            event = event::CALL,
            component = "triage",
            issue = %key,
            agent = ?kind,
            model = model,
            attempt = attempt,
            input_tokens = reply.usage.input,
            cached_tokens = reply.usage.cached,
            output_tokens = reply.usage.output,
            cost_usd = reply.usage.cost_usd.unwrap_or(0.0),
            ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
            "triage call"
        );
        match output::parse(&reply.text, input.number, listed) {
            Ok(verdict) => return Asked::Verdict(verdict),
            Err(invalid) => {
                reason = invalid.code();
                tracing::info!(event = event::INVALID, component = "triage", issue = %key, attempt = attempt, reason = reason, "triage answer invalid");
                message = super::prompt::retry(&user, reason);
            }
        }
    }
    Asked::Invalid(reason)
}

struct Applying<'a> {
    previous: &'a [String],
    repo_labels: &'a mut Vec<String>,
    others: &'a BTreeMap<u64, &'a Issue>,
    locale: Locale,
    now: i64,
    /// The user's own triage rules went into the call: the note says so.
    own_rules: bool,
}

/// What [`apply`] left on the issue.
#[derive(Debug, Default)]
struct Applied {
    labels: Vec<String>,
    question: Option<String>,
    duplicate_of: Option<u64>,
}

/// Whether `login` may answer and be asked as someone who steers the repository: the configured
/// human or anyone with write access (an untrusted author goes through the intake's approval,
/// which a triage question must not bypass).
async fn trusted(target: &Target, login: &str) -> bool {
    target
        .config
        .human
        .as_deref()
        .is_some_and(|h| h.trim_start_matches('@').eq_ignore_ascii_case(login))
        || crate::orchestration::intake::trusted_on_forge(
            target.adapter.as_ref(),
            &target.repo,
            login,
        )
        .await
}

async fn apply(
    target: &Target,
    config: &Config,
    issue: &Issue,
    verdict: &Verdict,
    with: Applying<'_>,
) -> Applied {
    let key = issue_key(target, issue.number);
    let adapter = target.adapter.as_ref();
    let mut applied = Applied::default();
    // (a) Labels, never over a person's.
    let labels = plan::labels(
        verdict,
        &issue.labels,
        with.previous,
        with.repo_labels,
        &config.profile,
    );
    for spec in &labels.create {
        match adapter.put_repo_label(&target.repo, None, spec).await {
            Ok(()) => with.repo_labels.push(spec.name.clone()),
            Err(err) => write_failed(&key, "create_label", &err),
        }
    }
    for name in &labels.remove {
        if let Err(err) = adapter
            .remove_label(&target.repo, issue.number, IssueKind::Issue, name)
            .await
        {
            write_failed(&key, "remove_label", &err);
        }
    }
    let mut held = labels.held.clone();
    if !labels.add.is_empty()
        && let Err(err) = adapter
            .add_labels(&target.repo, issue.number, IssueKind::Issue, &labels.add)
            .await
    {
        write_failed(&key, "add_labels", &err);
        held.retain(|l| !labels.add.contains(l));
    }
    applied.labels = held;
    // Dependencies, the one way every finder records them.
    let mut waits = Vec::new();
    if !verdict.depends_on.is_empty() {
        let refs: BTreeSet<(String, u64)> = verdict
            .depends_on
            .iter()
            .map(|n| (target.repo.full_name.clone(), *n))
            .collect();
        let locale = with.locale;
        match crate::orchestration::blocked::record_dependency(
            adapter,
            &target.repo,
            issue.number,
            &refs,
            "",
            crate::orchestration::blocked::Source::Triage,
            // The note is in the triage's language on the forge (#1890).
            &|_: &str| locale,
        )
        .await
        {
            Ok(Ok(recorded)) => {
                waits = recorded.open.iter().map(|(_, n)| *n).collect();
                let blocked = config.profile.name(BLOCKED).to_owned();
                ensure_label(target, config, with.repo_labels, &blocked).await;
                if let Err(err) = adapter
                    .add_labels(&target.repo, issue.number, IssueKind::Issue, &[blocked])
                    .await
                {
                    write_failed(&key, "blocked_label", &err);
                }
            }
            Ok(Err(_)) => {}
            Err(err) => write_failed(&key, "dependency", &err),
        }
    }
    // A question only to a trusted author's issue; a stranger's issue waits for the intake.
    let author_trusted = trusted(target, &issue.author).await;
    let to = target
        .config
        .human
        .clone()
        .unwrap_or_else(|| issue.author.clone());
    let stamp = with.now;
    let question = if !author_trusted {
        None
    } else if let Some(duplicate) = &verdict.duplicate {
        with.others.get(&duplicate.of).map(|old| {
            (
                duplicate_spec(issue, old, duplicate, &to, with.locale, stamp),
                Some(duplicate.of),
            )
        })
    } else {
        match &verdict.readiness {
            Readiness::Ready => None,
            Readiness::NeedsDecision { questions } => {
                Some((decision_spec(questions, &to, with.locale, stamp), None))
            }
        }
    };
    // The note first, the question last: the question is the newest comment people see.
    let note = note(
        verdict,
        &applied.labels,
        &waits,
        with.locale,
        with.own_rules,
    );
    if let Err(err) = adapter
        .post_comment(&target.repo, issue.number, IssueKind::Issue, &note)
        .await
    {
        write_failed(&key, "note", &err);
    }
    if let Some((spec, duplicate_of)) = question {
        match render_in(&spec, BlockKind::Clarification, with.locale) {
            Ok(body) => {
                let posted = adapter
                    .post_comment(&target.repo, issue.number, IssueKind::Issue, &body)
                    .await;
                log_posted(&key, &spec.id, posted.as_ref().err());
                if posted.is_ok() {
                    let flag = config.profile.name(NEEDS_HUMAN).to_owned();
                    ensure_label(target, config, with.repo_labels, &flag).await;
                    if let Err(err) = adapter
                        .add_labels(&target.repo, issue.number, IssueKind::Issue, &[flag])
                        .await
                    {
                        write_failed(&key, "needs_human", &err);
                    }
                    applied.question = Some(spec.id);
                    applied.duplicate_of = duplicate_of;
                }
            }
            Err(_) => write_failed(&key, "question", &ForgeError::Decode("render".into())),
        }
    }
    applied
}

/// Creates the catalog label `name` when the repository lacks it (a forge refuses unknown
/// labels); the classifier's label hygiene keeps it afterwards.
async fn ensure_label(target: &Target, config: &Config, repo_labels: &mut Vec<String>, name: &str) {
    if repo_labels.iter().any(|l| l == name) {
        return;
    }
    let Some(spec) = config
        .profile
        .catalog()
        .into_iter()
        .find(|s| s.name == name)
    else {
        return;
    };
    match target
        .adapter
        .put_repo_label(&target.repo, None, &spec)
        .await
    {
        Ok(()) => repo_labels.push(spec.name),
        Err(err) => write_failed(&issue_key(target, 0), "create_label", &err),
    }
}

fn log_posted(issue: &str, question_id: &str, failed: Option<&ForgeError>) {
    use crate::logging::question;
    match failed {
        None => {
            tracing::info!(event = question::POSTED, component = "question", issue = %issue, question_id = %question_id, kind = "clarification", via = "triage", "question posted")
        }
        Some(err) => {
            tracing::warn!(event = question::POST_FAILED, component = "question", issue = %issue, question_id = %question_id, kind = "clarification", via = "triage", error = %err, "question not posted")
        }
    }
}

/// The collapsed triage note.
#[must_use]
pub fn note(
    verdict: &Verdict,
    labels: &[String],
    waits: &[u64],
    locale: Locale,
    own_rules: bool,
) -> String {
    let t = texts(locale);
    let kind = t.kinds[output::Kind::ALL
        .iter()
        .position(|k| *k == verdict.kind)
        .unwrap_or(0)];
    let size = t.sizes[match verdict.size {
        output::Size::S => 0,
        output::Size::M => 1,
        output::Size::L => 2,
    }];
    let priority = format!("P{}", verdict.priority);
    let mut lines = vec![fill(t.why, &[("reason", &verdict.reason)])];
    lines.push(match &verdict.readiness {
        Readiness::Ready => t.ready.to_owned(),
        Readiness::NeedsDecision { questions } => {
            let asked: Vec<&str> = questions.iter().map(|q| q.text.as_str()).collect();
            fill(t.needs_decision, &[("question", &asked.join(" "))])
        }
    });
    // What the worker settles itself stands in the issue, so nobody is asked for it (#1566).
    for decision in &verdict.worker_decides {
        lines.push(fill(t.worker_decides, &[("decision", decision)]));
    }
    if !waits.is_empty() {
        let list: Vec<String> = waits.iter().map(|n| format!("#{n}")).collect();
        lines.push(fill(t.depends, &[("list", &list.join(", "))]));
    }
    if let Some(duplicate) = &verdict.duplicate {
        lines.push(fill(t.duplicate, &[("old", &duplicate.of.to_string())]));
    }
    if !labels.is_empty() {
        let list: Vec<String> = labels.iter().map(|l| format!("`{l}`")).collect();
        lines.push(fill(t.labels, &[("labels", &list.join(", "))]));
    }
    // Blank lines around every part: the forges read each tag as its own HTML block and the
    // Markdown between them as Markdown, whatever the summary or the reasons contain.
    let body = format!(
        "<details>\n<summary>{}</summary>\n\n{}\n\n<sub>{}</sub>\n\n</details>\n\n{NOTE_MARKER} type={} priority=p{} size={} ui={} readiness={} -->",
        fill(
            t.summary,
            &[("type", kind), ("priority", &priority), ("size", size)]
        ),
        lines.join("  \n"),
        if own_rules {
            format!("{} {}", t.footer, t.own_rules)
        } else {
            t.footer.to_owned()
        },
        verdict.kind.code(),
        verdict.priority,
        verdict.size.code(),
        verdict.ui,
        verdict.readiness.code(),
    );
    crate::authorship::mark(&body)
}

fn context_lines(lines: Vec<String>) -> Vec<String> {
    lines
        .into_iter()
        .filter(|l| !l.trim().is_empty())
        .take(3)
        .collect()
}

/// The questions when a person must decide (#1566): each one checked by `output::lint_parts`,
/// so every question says why it matters and has its options with consequences and the
/// recommendation, or names the one value it needs. The context holds the reasons (numbered when
/// there are several, as `(1)`: a `1.` would start a question), then the reply line, and the opening line while there is room.
#[must_use]
pub fn decision_spec(
    questions: &[output::Question],
    to: &str,
    locale: Locale,
    stamp: i64,
) -> AskSpec {
    let t = texts(locale);
    let several = questions.len() > 1;
    let mut context: Vec<String> = questions
        .iter()
        .enumerate()
        .map(|(at, q)| {
            let mut line = if several {
                format!("({}) {}", at + 1, q.why)
            } else {
                q.why.clone()
            };
            if let output::Ask::Value(value) = &q.ask {
                line.push(' ');
                line.push_str(&fill(t.needed, &[("value", value)]));
            }
            line
        })
        .collect();
    context.push(t.reply.to_owned());
    if context.len() < 3 {
        context.insert(0, t.decision_context.to_owned());
    }
    AskSpec {
        id: format!("{DECISION_ID}{stamp}"),
        to: to.to_owned(),
        name: None,
        context: context_lines(context),
        deadline: None,
        questions: questions
            .iter()
            .map(|q| match &q.ask {
                output::Ask::Choose {
                    options,
                    recommended,
                } => AskQuestion {
                    text: q.text.clone(),
                    kind: "single".into(),
                    options: options
                        .iter()
                        .map(|o| AskOption {
                            label: o.label.clone(),
                            consequence: Some(o.then.clone()),
                        })
                        .collect(),
                    recommendation: ('a'..='d').nth(*recommended).map(String::from),
                },
                output::Ask::Value(_) => AskQuestion {
                    text: q.text.clone(),
                    kind: "text".into(),
                    options: Vec::new(),
                    recommendation: None,
                },
            })
            .collect(),
    }
}

/// The duplicate question: both issues with their title and a one-line summary, what overlaps
/// and what differs, and the three ways on.
#[must_use]
pub fn duplicate_spec(
    new: &Issue,
    old: &Issue,
    duplicate: &Duplicate,
    to: &str,
    locale: Locale,
    stamp: i64,
) -> AskSpec {
    let t = texts(locale);
    let n = new.number.to_string();
    let o = old.number.to_string();
    let title = |issue: &Issue| output::clean_line(&issue.title).replace(['(', ')'], "");
    let vars = [("new", n.as_str()), ("old", o.as_str())];
    AskSpec {
        id: format!("{DUPLICATE_ID}{stamp}"),
        to: to.to_owned(),
        name: None,
        context: vec![
            fill(
                t.dup_this,
                &[
                    ("number", &n),
                    ("title", &title(new)),
                    ("summary", &duplicate.summary_new),
                ],
            ),
            fill(
                t.dup_other,
                &[
                    ("number", &o),
                    ("title", &title(old)),
                    ("summary", &duplicate.summary_old),
                ],
            ),
            fill(
                t.dup_compare,
                &[
                    ("overlap", &duplicate.overlap),
                    ("difference", &duplicate.difference),
                ],
            ),
        ],
        deadline: None,
        questions: vec![AskQuestion {
            text: fill(t.dup_question, &vars),
            kind: "single".into(),
            options: vec![
                AskOption {
                    label: t.dup_yes.to_owned(),
                    consequence: Some(fill(t.dup_yes_then, &vars)),
                },
                AskOption {
                    label: t.dup_no.to_owned(),
                    consequence: Some(fill(t.dup_no_then, &vars)),
                },
                AskOption {
                    label: t.dup_merge.to_owned(),
                    consequence: Some(fill(t.dup_merge_then, &vars)),
                },
            ],
            recommendation: None,
        }],
    }
}

/// What a person chose on a duplicate question.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DuplicateVerdict {
    Duplicate,
    NotDuplicate,
    Merge,
}

impl DuplicateVerdict {
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::Duplicate => "duplicate",
            Self::NotDuplicate => "not_duplicate",
            Self::Merge => "merge",
        }
    }
}

/// The answer to triage's duplicate question `id` among `comments`: the question must be by
/// Gitoodo (`ours`), the answer a later comment by someone `may_answer` accepts, no Gitoodo
/// comment. `None` while unanswered (or answered with "please explain").
#[must_use]
pub fn duplicate_answer(
    comments: &[crate::model::Comment],
    id: &str,
    ours: &dyn Fn(&str) -> bool,
    may_answer: &dyn Fn(&str) -> bool,
) -> Option<DuplicateVerdict> {
    let (index, block) = comments.iter().enumerate().find_map(|(index, c)| {
        if !ours(&c.author) {
            return None;
        }
        crate::question::parse_questions(&c.body)
            .into_iter()
            .find(|b| b.id == id)
            .map(|b| (index, b))
    })?;
    comments[index + 1..]
        .iter()
        .filter(|c| may_answer(&c.author) && !crate::authorship::is_automated(&c.body))
        .find_map(|c| match crate::answer::parse_marker_answer(&c.body) {
            Some((answered, answers)) => (answered == block.id).then_some(answers),
            None => crate::answer::parse_plain_answer(&c.body, &block),
        })
        .and_then(|answers| {
            answers.into_iter().find_map(|a| match a {
                crate::answer::Answer::Choice { number: 1, keys } => {
                    match keys.first().map(String::as_str) {
                        Some("a") => Some(DuplicateVerdict::Duplicate),
                        Some("b") => Some(DuplicateVerdict::NotDuplicate),
                        Some("c") => Some(DuplicateVerdict::Merge),
                        _ => None,
                    }
                }
                _ => None,
            })
        })
}

/// Applies the answers to open duplicate questions; returns how many were applied.
async fn duplicate_answers(
    target: &Target,
    config: &Config,
    store: &mut Store,
    open: &[&ManagedIssue],
    bot: &str,
) -> usize {
    let waiting: Vec<(String, u64, String, u64)> = store
        .issues
        .iter()
        .filter_map(|(key, record)| {
            let number = key.rsplit_once('#')?.1.parse::<u64>().ok()?;
            (key.starts_with(&format!("{}#", repo_key(target)))).then_some(())?;
            let id = record
                .question
                .clone()
                .filter(|q| q.starts_with(DUPLICATE_ID))?;
            Some((key.clone(), number, id, record.duplicate_of?))
        })
        .collect();
    let mut done = 0;
    for (key, number, id, old) in waiting {
        let Some(new) = open
            .iter()
            .find(|i| i.issue.number == number)
            .map(|i| &i.issue)
        else {
            continue;
        };
        let Ok(comments) = target
            .adapter
            .list_comments(&target.repo, number, IssueKind::Issue)
            .await
        else {
            continue;
        };
        let writers = target.writers.clone();
        let ours = |login: &str| crate::orchestration::wrote_as_gitoodo(login, bot, &writers);
        // Who may answer is checked per candidate login; the forge lookups run once each.
        let mut allowed = BTreeSet::new();
        for comment in &comments {
            if !allowed.contains(&comment.author) && trusted(target, &comment.author).await {
                allowed.insert(comment.author.clone());
            }
        }
        let may_answer = |login: &str| allowed.contains(login);
        let Some(verdict) = duplicate_answer(&comments, &id, &ours, &may_answer) else {
            continue;
        };
        let locale = config.forge_writing.locale(
            target.config.forge_language,
            &format!("{}\n\n{}", new.title, new.body),
        );
        let t = texts(locale);
        let o = old.to_string();
        let n = number.to_string();
        let adapter = target.adapter.as_ref();
        match verdict {
            DuplicateVerdict::NotDuplicate => {}
            DuplicateVerdict::Duplicate => {
                let text = crate::authorship::mark(&fill(t.closed_duplicate, &[("old", &o)]));
                if let Err(err) = adapter
                    .post_comment(&target.repo, number, IssueKind::Issue, &text)
                    .await
                {
                    write_failed(&key, "duplicate_note", &err);
                }
                if let Err(err) = adapter
                    .close_issue(&target.repo, number, IssueKind::Issue)
                    .await
                {
                    write_failed(&key, "close", &err);
                    continue;
                }
            }
            DuplicateVerdict::Merge => {
                let quoted: String = new
                    .body
                    .replace("<!--", "&lt;!--")
                    .lines()
                    .map(|l| format!("> {l}\n"))
                    .collect();
                let moved = crate::authorship::mark(&format!(
                    "{}\n\n> **{}**\n>\n{quoted}",
                    fill(t.merged_from, &[("new", &n)]),
                    output::clean_line(&new.title)
                ));
                if let Err(err) = adapter
                    .post_comment(&target.repo, old, IssueKind::Issue, &moved)
                    .await
                {
                    write_failed(&key, "merge", &err);
                    continue;
                }
                let text = crate::authorship::mark(&fill(t.merged_into, &[("old", &o)]));
                if let Err(err) = adapter
                    .post_comment(&target.repo, number, IssueKind::Issue, &text)
                    .await
                {
                    write_failed(&key, "merge_note", &err);
                }
                if let Err(err) = adapter
                    .close_issue(&target.repo, number, IssueKind::Issue)
                    .await
                {
                    write_failed(&key, "close", &err);
                    continue;
                }
            }
        }
        tracing::info!(event = event::DUPLICATE_ANSWERED, component = "triage", issue = %key, verdict = verdict.code(), of = old, "duplicate question answered");
        if let Some(record) = store.issues.get_mut(&key) {
            record.question = None;
            record.duplicate_of = None;
        }
        done += 1;
    }
    done
}

#[cfg(test)]
mod tests;
