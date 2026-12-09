//! Gitoodo's own review of a worker's pull request before the merge (#2134,
//! `docs/orchestrator/pr-review.md`). While the dispatcher waits for a merge it asks the gate of
//! [`gitoodo_core::pr_review::store::gate`] what to do: start a review of the current head in the
//! background, wait for it, hand its important findings to the worker through the review
//! feedback round, hold the merge where the review must pass, or let the merge go on.
//!
//! A review runs as a background task on this computer, at most [`MAX_RUNNING`] at a time and
//! only while the agent's login is below the usage threshold for new workers; its result lands
//! in `<state dir>/pr-review.json`, which the next merge round reads.
//!
//! A person with write access can start the review again for the current head (#2386): with
//! the comment `/gitoodo review` ([`Dispatcher::review_commands`], read with the review feedback)
//! or the app's action ([`gitoodo_core::pr_review::rerun::request`], taken here). Each head gets
//! one forced run; a second command on it starts nothing and gets an answer that says so.

use super::{Dispatcher, LOCAL, Pending, SlotReservation, load_settings, now_secs};
use gitoodo_core::agent::AgentKind;
use gitoodo_core::alerts::AlertKind;
use gitoodo_core::forge::review::ReviewItem;
use gitoodo_core::model::PullState;
use gitoodo_core::orchestration::Target;
use gitoodo_core::orchestration::config::Config;
use gitoodo_core::orchestration::dispatch::pool::{AGENTS, Rotation};
use gitoodo_core::orchestration::dispatch::pr_queue::Reason;
use gitoodo_core::orchestration::dispatch::usage::UsageCache;
use gitoodo_core::pr_review::rerun::{self, Command, Grant};
use gitoodo_core::pr_review::run::Reviewer;
use gitoodo_core::pr_review::store::{self, Gate};
use gitoodo_core::pr_review::{Mode, Settings, job, publish, report};
use gitoodo_core::review_feedback::{self, Note, Step};
use std::collections::HashSet;
use std::sync::{LazyLock, Mutex, PoisonError};

/// How often the review step looks at a waiting pull request again.
const RECHECK: std::time::Duration = std::time::Duration::from_secs(30);

/// The issues whose review runs now (by key).
static RUNNING: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(|| Mutex::new(HashSet::new()));

/// Starts the worker slot key of a pull request review.
pub(super) const SLOT_PREFIX: &str = "pr-review:";

fn review_slot_key(key: &str) -> String {
    format!("{SLOT_PREFIX}{key}")
}

pub(super) fn local_review_cap(config: &Config) -> u32 {
    let global = config.dispatch.max_workers.max(1);
    config
        .host_max_workers(LOCAL)
        .map_or(global, |host| global.min(host.max(1)))
}

/// The reviews that run now.
pub(super) fn running_count() -> u32 {
    let set = RUNNING.lock().unwrap_or_else(PoisonError::into_inner);
    u32::try_from(set.len()).unwrap_or(u32::MAX)
}

fn running(key: &str) -> bool {
    RUNNING
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .contains(key)
}

/// Takes a local place for the review of `key`; `false` when the host is already at `local_cap`
/// (workers + reviews) or this review already runs.
fn take_place(key: &str, local_workers: u32, local_cap: u32) -> bool {
    let mut set = RUNNING.lock().unwrap_or_else(PoisonError::into_inner);
    let running_reviews = u32::try_from(set.len()).unwrap_or(u32::MAX);
    if local_workers.saturating_add(running_reviews) >= local_cap || set.contains(key) {
        return false;
    }
    set.insert(key.to_owned())
}

fn free_place(key: &str) {
    RUNNING
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .remove(key);
}

/// Frees the place and the dispatcher worker slot of a review when its task ends, however it ends.
struct Place {
    key: String,
    _slot: SlotReservation,
}

impl Drop for Place {
    fn drop(&mut self) {
        free_place(&self.key);
    }
}

/// What the merge round does after the review step.
pub(super) enum Review {
    /// Go on to the merge attempt.
    Proceed,
    /// No merge attempt this round; the entry keeps waiting.
    Hold,
    /// The entry is settled (the worker restarted for the findings, or a person was asked).
    Settled,
}

impl Dispatcher {
    /// The review step of `pending` before its merge attempt, read again at most every
    /// [`RECHECK`]; in between the last answer holds.
    pub(super) async fn pr_review_step(&self, config: &Config, pending: &mut Pending) -> Review {
        let now = std::time::Instant::now();
        if let Some((until, proceed)) = pending.pr_review
            && now < until
        {
            return if proceed {
                Review::Proceed
            } else {
                Review::Hold
            };
        }
        pending.wait.review = None;
        let step = self.pr_review_look(config, pending).await;
        pending.pr_review = match step {
            Review::Proceed => Some((now + RECHECK, true)),
            Review::Hold => Some((now + RECHECK, false)),
            Review::Settled => None,
        };
        step
    }

    async fn pr_review_look(&self, config: &Config, pending: &mut Pending) -> Review {
        let meta = pending.meta.clone();
        let settings = config.pr_review_for(&meta.account_id, &meta.repo);
        if settings.mode == Mode::Off {
            return Review::Proceed;
        }
        let hold_or_go = if settings.mode == Mode::Require {
            Review::Hold
        } else {
            Review::Proceed
        };
        let Ok(target) = self.target_for(config, &meta.account_id, &meta.repo).await else {
            return hold_or_go;
        };
        let head = match target
            .adapter
            .pull_head_sha(&target.repo, pending.pull)
            .await
        {
            Ok(head) => head,
            Err(err) => {
                tracing::info!(event = "dispatch.pr_review_head_unread", issue = %meta.key, error = %err, "the pull request's head was not read for the review");
                return hold_or_go;
            }
        };
        let record = store::get(&self.state_dir, &meta.key);
        let now = now_secs();
        // The app's "Review again" (#2386): granted for the head the forge reports now.
        if rerun::take_wanted(&self.state_dir, &meta.key, pending.pull, now) {
            match rerun::grant(&self.state_dir, &meta.key, (pending.pull, &head), now) {
                Ok(Grant::Granted) => {
                    tracing::info!(event = "dispatch.pr_review_rerun", issue = %meta.key, pull = pending.pull, by = "app", "the pull request review starts again on request");
                }
                Ok(Grant::Used) => {
                    tracing::info!(event = "dispatch.pr_review_rerun_used", issue = %meta.key, pull = pending.pull, by = "app", "the head already had its forced review");
                }
                Err(err) => {
                    tracing::warn!(event = "dispatch.pr_review_unwritable", issue = %meta.key, error = %err, "review reruns not writable");
                }
            }
        }
        let gate = store::gate(
            record.as_ref(),
            (pending.pull, &head),
            settings.mode,
            store::Now {
                running: running(&meta.key),
                forced: rerun::pending(&self.state_dir, &meta.key, &head),
            },
            (now, now - pending.since),
        );
        if matches!(gate, Gate::Start | Gate::HandOver | Gate::Hold { .. })
            && let Some(action) = review_for_pull_state(&target, pending.pull).await
        {
            if matches!(action, Review::Hold) {
                return action;
            }
            tracing::info!(event = "dispatch.pr_review_skipped_closed", issue = %meta.key, pull = pending.pull, "the pull request is no longer open");
            self.forget_review(&meta);
            self.watch(&meta, pending.pull, false);
            return Review::Settled;
        }
        if gate != Gate::Start {
            self.unwant_review(&meta.key);
        }
        match gate {
            Gate::Pass => Review::Proceed,
            Gate::Wait => {
                pending.wait.review = Some(Reason::ReviewRunning);
                Review::Hold
            }
            Gate::Start => {
                let started = self
                    .start_pr_review(config, &target, pending, &head, &settings)
                    .await;
                pending.wait.review = Some(if started {
                    Reason::ReviewRunning
                } else {
                    Reason::ReviewSlot
                });
                Review::Hold
            }
            Gate::HandOver => {
                let Some(record) = record else {
                    return Review::Hold;
                };
                self.hand_findings(config, &target, pending, record, settings.mode)
                    .await
            }
            Gate::Hold { failed } => {
                pending.wait.review = Some(Reason::Approval);
                let why = if failed {
                    "the pull request review must pass and could not run"
                } else {
                    "the pull request review must pass and its important findings stay"
                };
                self.alert(AlertKind::MergeFailed, &meta, why);
                if self.needs_human(&meta, why).await {
                    Review::Settled
                } else {
                    Review::Hold
                }
            }
        }
    }

    /// Chooses the reviewing agent for a pull request:
    /// 1. An explicit `settings.agent` override (when it can review) is honored directly.
    /// 2. Otherwise, when `dispatch.worker_pool` is configured and includes at least one
    ///    review-capable agent, the review follows the exact same weighted rotation and
    ///    redistribution (`self.hub.rotation`) as workers, resolvers and automations.
    /// 3. Without a pool (or when the pool only contains non-reviewing agents), falls back to
    ///    [`Settings::agent_for`].
    fn choose_review_agent(
        &self,
        config: &Config,
        settings: &Settings,
        worker_agent: AgentKind,
        cache: &UsageCache,
        now: i64,
        installed: impl Fn(AgentKind) -> bool,
    ) -> Option<(AgentKind, Option<Rotation>)> {
        let threshold = config.dispatch.usage_threshold_percent;
        let eligible = |agent: AgentKind| {
            gitoodo_core::pr_review::can_review(agent)
                && installed(agent)
                && self.agent_room(config, agent, None)
                && self.hub.budget_held(agent, None).is_none()
                && gitoodo_core::triage::agent::below(cache, agent, now, threshold)
        };
        if let Some(explicit) = settings
            .agent
            .filter(|a| gitoodo_core::pr_review::can_review(*a))
        {
            return eligible(explicit).then_some((explicit, None));
        }
        if let Some(pool) = config.dispatch.worker_pool {
            let shares = pool.weights().unwrap_or([0; AGENTS]);
            let pool_has_reviewer = AgentKind::ALL
                .into_iter()
                .zip(shares)
                .any(|(a, s)| gitoodo_core::pr_review::can_review(a) && s > 0);
            if pool_has_reviewer {
                let available = AgentKind::ALL.map(eligible);
                let mut rotation = self
                    .hub
                    .rotation
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .clone();
                return rotation.next(pool, available).map(|k| (k, Some(rotation)));
            }
        }
        let fallback = settings.agent_for(worker_agent, config.dispatch.worker_pool);
        eligible(fallback).then_some((fallback, None))
    }

    /// Starts the review of `head` in the background when a worker slot is free and an eligible
    /// reviewing agent has usage room; otherwise the next round tries again. `true` when it
    /// started.
    ///
    /// A review that waits for a slot holds it back from new workers until it starts (finish
    /// before start, [`Dispatcher::review_hold`]); of the reviews that wait, the best ranked
    /// in the order of the waiting pull requests take the free slots first
    /// ([`Dispatcher::review_may_start`]).
    async fn start_pr_review(
        &self,
        config: &Config,
        target: &Target,
        pending: &Pending,
        head: &str,
        settings: &Settings,
    ) -> bool {
        use gitoodo_core::secrets::{KeyringStore, SecretStore, ServiceEnvStore};
        use gitoodo_core::worker_pr::{push_username, remote_url};
        let meta = &pending.meta;
        let now = now_secs();
        let cache = UsageCache::load(&self.state_dir);
        let reviewer = gitoodo_core::pr_review::run::CliReviewer::new();
        let Some((kind, next_rotation)) =
            self.choose_review_agent(config, settings, meta.agent, &cache, now, |a| {
                reviewer.installed(a)
            })
        else {
            tracing::debug!(event = "dispatch.pr_review_deferred", issue = %meta.key, "the review waits for an eligible reviewing agent in the worker distribution");
            return false;
        };
        let rank = self.pr_rank(config, pending);
        if !self.review_may_start(config, &rank) {
            self.want_review(&rank);
            return false;
        }
        let max_workers = config.dispatch.max_workers.max(1);
        let local_cap = local_review_cap(config);
        let Some(slot) =
            self.reserve_worker(&review_slot_key(&meta.key), kind, max_workers, Some(config))
        else {
            self.want_review(&rank);
            return false;
        };
        if !take_place(&meta.key, self.hub.local_count(), local_cap) {
            self.want_review(&rank);
            return false;
        }
        self.unwant_review(&meta.key);
        let place = Place {
            key: meta.key.clone(),
            _slot: slot,
        };
        let prepared = async {
            let accounts = load_settings(&self.config_dir)
                .map_err(|e| e.to_string())?
                .settings
                .accounts;
            let account = gitoodo_core::orchestration::acting::write_account(
                config,
                &accounts,
                &meta.account_id,
            )
            .ok_or("the account of this issue is not connected")?;
            let token = ServiceEnvStore::new(KeyringStore::new())
                .get(&account.id)
                .map_err(|e| e.to_string())?
                .ok_or("no token for the account")?;
            let url =
                remote_url(&account.base_url, &target.repo.full_name).map_err(|e| e.to_string())?;
            let exe = std::env::current_exe().map_err(|e| format!("own path: {e}"))?;
            Ok::<_, String>((push_username(account.kind, &account.login), token, url, exe))
        }
        .await;
        let (user, token, url, exe) = match prepared {
            Ok(parts) => parts,
            Err(err) => {
                drop(place);
                tracing::warn!(event = "dispatch.pr_review_unprepared", issue = %meta.key, error = %err, "the review could not start");
                return false;
            }
        };
        if let Some(rotation) = next_rotation {
            *self
                .hub
                .rotation
                .lock()
                .unwrap_or_else(PoisonError::into_inner) = rotation;
        }
        self.hub.note_run(kind, now);
        // Never exceed `max_workers`, `local_cap`, or per-agent `agent_worker_limits` across
        // workers + internal review calls.
        let global_remaining = max_workers
            .min(local_cap)
            .saturating_sub(self.global_count());
        let agent_remaining =
            config
                .dispatch
                .agent_worker_limits
                .get(&kind)
                .map_or(global_remaining, |cap| {
                    let agent_used = self
                        .agent_ledger(kind)
                        .count(&self.agent_running(kind), None);
                    cap.get().saturating_sub(agent_used)
                });
        let remaining = global_remaining.min(agent_remaining);
        let max_parallel = usize::try_from(1u32.saturating_add(remaining)).unwrap_or(1);
        let (title, body) = target
            .adapter
            .get_issue(&target.repo, meta.number, meta.kind())
            .await
            .map(|i| (i.title, i.body))
            .unwrap_or_default();
        let locale =
            config.forge_locale(&meta.account_id, &meta.repo, &format!("{title}\n\n{body}"));
        let model = job::model_for(settings, kind, &self.ai_settings().models);
        let clone = self.local_copy(config, &meta.account_id, &meta.repo).await;
        let (adapter, repo) = (target.adapter.clone(), target.repo.clone());
        let (key, pull, branch) = (meta.key.clone(), pending.pull, meta.branch.clone());
        let head = head.to_owned();
        let (settings, state_dir) = (settings.clone(), self.state_dir.clone());
        tracing::info!(event = "dispatch.pr_review_started", issue = %key, pull, agent = kind.id(), level = ?settings.level, max_parallel, "the pull request review starts");
        tokio::spawn(async move {
            let _place = place;
            let req = job::Request {
                key: &key,
                repo: &repo,
                pull,
                title: &title,
                body: &body,
                clone: &clone,
                url: &url,
                branch: &branch,
                head: &head,
                credentials: (&user, &token, &exe),
                settings: &settings,
                kind,
                model: &model,
                locale,
                state_dir: &state_dir,
                max_parallel,
            };
            let (_, done) = job::run(adapter.as_ref(), &reviewer, &req, now_secs()).await;
            tracing::info!(event = "dispatch.pr_review_finished", issue = %key, pull, outcome = ?done, "the pull request review ended");
        });
        true
    }

    /// Hands the important findings of `record` to the worker as review feedback and restarts
    /// it on its branch (a round of [`review_feedback`]).
    async fn hand_findings(
        &self,
        config: &Config,
        target: &Target,
        pending: &mut Pending,
        mut record: store::Record,
        mode: Mode,
    ) -> Review {
        let meta = pending.meta.clone();
        let items = target
            .adapter
            .review_feedback(&target.repo, pending.pull)
            .await
            .unwrap_or_default();
        let author = target
            .adapter
            .current_user()
            .await
            .map(|u| u.login)
            .unwrap_or_default();
        let locale = config.forge_locale(&meta.account_id, &meta.repo, "");
        let now = now_secs();
        let findings = record.to_hand_over();
        let ids: Vec<String> = findings.iter().map(|f| f.id.clone()).collect();
        let handed = publish::worker_items(
            &findings,
            &items,
            (&author, &record.summary_url),
            locale,
            time::OffsetDateTime::now_utc(),
        );
        let note = review_feedback::get(&self.state_dir, &meta.key)
            .filter(|n| n.pull == pending.pull)
            .unwrap_or_else(|| Note {
                pull: pending.pull,
                at: now,
                ..Note::default()
            });
        let (mut note, step) = review_feedback::hand_over(note, handed, now);
        self.store_review(&meta, note.clone());
        record.handed.extend(ids);
        record.at = now;
        if let Err(err) = store::put(&self.state_dir, &meta.key, record) {
            tracing::warn!(event = "dispatch.pr_review_unwritable", issue = %meta.key, error = %err, "review record not writable");
        }
        match step {
            Step::Wait => {
                if mode == Mode::Require {
                    Review::Hold
                } else {
                    Review::Proceed
                }
            }
            Step::Round { round } => {
                tracing::info!(event = "dispatch.pr_review_round", issue = %meta.key, pull = pending.pull, round, points = note.open.len(), "the review's important findings go back to the worker");
                let spec = self.review_spec(config, &meta, &pending.spec).await;
                // A review round is no failed attempt: it does not use up the restarts.
                self.restart_or_stall(config, meta, spec, pending.restarts.saturating_sub(1))
                    .await;
                Review::Settled
            }
            Step::Ask => {
                let id = review_feedback::question_id(pending.pull, note.seen.len());
                tracing::info!(event = "dispatch.review_rounds_out", issue = %meta.key, pull = pending.pull, rounds = note.rounds, "review rounds ran out; the person is asked");
                if self.ask_rounds(target, config, &meta, &note, &id).await {
                    note.asked = Some(id);
                    self.store_review(&meta, note);
                }
                self.needs_human(&meta, "review findings after the last round")
                    .await;
                Review::Settled
            }
        }
    }
}

impl Dispatcher {
    /// The `/gitoodo review` comments of a look at `pending`'s pull request (#2386): from a
    /// person with write access (or more) on the repository each grants the forced run of the
    /// current head, once per head; a second one gets an answer that nothing starts. Anyone
    /// else's command starts nothing and gets no answer.
    pub(super) async fn review_commands(
        &self,
        config: &Config,
        target: &Target,
        pending: &mut Pending,
        commands: Vec<ReviewItem>,
    ) {
        if commands.is_empty() {
            return;
        }
        let meta = pending.meta.clone();
        let mut allowed = Vec::new();
        for item in commands {
            let permission = gitoodo_core::orchestration::intake::permission_of(
                target.adapter.as_ref(),
                &target.repo,
                &item.author,
            )
            .await;
            allowed.push((item, permission));
        }
        if !allowed.iter().any(|(_, p)| p.trusted()) {
            tracing::info!(event = "dispatch.pr_review_command_refused", issue = %meta.key, pull = pending.pull, "a review command without write access starts nothing");
            return;
        }
        let head = match target
            .adapter
            .pull_head_sha(&target.repo, pending.pull)
            .await
        {
            Ok(head) => head,
            Err(err) => {
                tracing::info!(event = "dispatch.pr_review_head_unread", issue = %meta.key, error = %err, "the pull request's head was not read for the review command");
                return;
            }
        };
        let settings = config.pr_review_for(&meta.account_id, &meta.repo);
        let locale = config.forge_locale(&meta.account_id, &meta.repo, "");
        for (item, permission) in allowed {
            let decided = rerun::on_command(
                &self.state_dir,
                &meta.key,
                (pending.pull, &head),
                (permission, settings.mode != Mode::Off),
                now_secs(),
            );
            let answer = match decided {
                Ok(Command::Refused) => {
                    tracing::info!(event = "dispatch.pr_review_command_refused", issue = %meta.key, pull = pending.pull, permission = ?permission, "a review command without write access starts nothing");
                    None
                }
                Ok(Command::Off) => Some(report::rerun_off(&head, locale)),
                Ok(Command::Granted) => {
                    tracing::info!(event = "dispatch.pr_review_rerun", issue = %meta.key, pull = pending.pull, by = "comment", "the pull request review starts again on request");
                    // The review step looks at once, not after its pause.
                    pending.pr_review = None;
                    None
                }
                Ok(Command::Used) => {
                    tracing::info!(event = "dispatch.pr_review_rerun_used", issue = %meta.key, pull = pending.pull, by = "comment", "the head already had its forced review");
                    Some(report::rerun_used(&head, locale))
                }
                Err(err) => {
                    tracing::warn!(event = "dispatch.pr_review_unwritable", issue = %meta.key, error = %err, "review reruns not writable");
                    None
                }
            };
            if let Some(answer) = answer
                && let Err(err) = target
                    .adapter
                    .reply_review(&target.repo, pending.pull, &item, &answer)
                    .await
            {
                tracing::info!(event = "dispatch.pr_review_answer_failed", issue = %meta.key, category = err.category(), "the answer on the review command was not posted");
            }
        }
    }

    /// The review's part of the merge style (#2134): its own check gates through the review
    /// step, not as CI, and where it must pass only the head it passed merges.
    pub(super) fn review_style(
        &self,
        config: &Config,
        meta: &super::Meta,
        pull: u64,
        style: &mut gitoodo_core::orchestration::dispatch::merge::Style,
    ) {
        style.own_checks = vec![gitoodo_core::pr_review::STATUS_CONTEXT.to_owned()];
        style.reviewed_head = reviewed_head(
            &config.pr_review_for(&meta.account_id, &meta.repo),
            store::get(&self.state_dir, &meta.key).as_ref(),
            pull,
        );
    }
}

/// Only open pulls can proceed. Keep the pending entry when the forge is unavailable.
async fn review_for_pull_state(target: &Target, pull: u64) -> Option<Review> {
    match target.adapter.pull_state(&target.repo, pull).await {
        Ok(PullState::Open) => None,
        Ok(_) => Some(Review::Settled),
        Err(error) => {
            tracing::warn!(event = "dispatch.pr_review_state_unavailable", pull, %error, "deferring pull request review");
            Some(Review::Hold)
        }
    }
}

/// The head the merge may take where the review must pass: the one it passed on, or none (the
/// merge waits). `None` where the review does not gate the merge.
#[must_use]
fn reviewed_head(settings: &Settings, record: Option<&store::Record>, pull: u64) -> Option<String> {
    if settings.mode != Mode::Require {
        return None;
    }
    Some(
        record
            .filter(|r| r.pull == pull && r.passed(&r.head))
            .map(|r| r.head.clone())
            .unwrap_or_default(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use gitoodo_core::forge::{ForgeAdapter, ForgeError};
    use gitoodo_core::model::{Comment, Issue, IssueKind, IssueQuery, LabelCount, Repo, User};
    use gitoodo_core::orchestration::config::RepoConfig;
    use std::sync::Arc;

    struct StateForge(Result<PullState, ()>);

    #[async_trait]
    impl ForgeAdapter for StateForge {
        async fn current_user(&self) -> Result<User, ForgeError> {
            Err(ForgeError::server(501))
        }
        async fn missing_scopes(&self) -> Result<Vec<String>, ForgeError> {
            Ok(Vec::new())
        }
        async fn list_repos(&self) -> Result<Vec<Repo>, ForgeError> {
            Ok(Vec::new())
        }
        async fn list_issues(
            &self,
            _repo: &Repo,
            _query: &IssueQuery,
        ) -> Result<Vec<Issue>, ForgeError> {
            Ok(Vec::new())
        }
        async fn get_issue(
            &self,
            _repo: &Repo,
            _number: u64,
            _kind: IssueKind,
        ) -> Result<Issue, ForgeError> {
            Err(ForgeError::server(501))
        }
        async fn list_comments(
            &self,
            _repo: &Repo,
            _number: u64,
            _kind: IssueKind,
        ) -> Result<Vec<Comment>, ForgeError> {
            Ok(Vec::new())
        }
        async fn post_comment(
            &self,
            _repo: &Repo,
            _number: u64,
            _kind: IssueKind,
            _body: &str,
        ) -> Result<Comment, ForgeError> {
            Err(ForgeError::server(501))
        }
        async fn close_issue(
            &self,
            _repo: &Repo,
            _number: u64,
            _kind: IssueKind,
        ) -> Result<(), ForgeError> {
            Ok(())
        }
        async fn label_counts(
            &self,
            _repo: &Repo,
            _labels: &[String],
        ) -> Result<Vec<LabelCount>, ForgeError> {
            Ok(Vec::new())
        }
        async fn pull_state(&self, _repo: &Repo, _number: u64) -> Result<PullState, ForgeError> {
            match self.0 {
                Ok(state) => Ok(state),
                Err(()) => Err(ForgeError::Unreachable),
            }
        }
    }

    fn target_with(state: Result<PullState, ()>) -> Target {
        Target {
            config: RepoConfig::observed("a", "o/r"),
            writers: Vec::new(),
            asked: None,
            adapter: Arc::new(StateForge(state)),
            repo: Repo {
                full_name: "o/r".into(),
                owner: "o".into(),
                forge_id: 1,
                html_url: "https://example.invalid/o/r".into(),
                size_kb: None,
            },
        }
    }

    #[tokio::test]
    async fn review_waits_for_known_pull_state() {
        assert!(
            review_for_pull_state(&target_with(Ok(PullState::Open)), 1)
                .await
                .is_none()
        );
        for state in [PullState::Closed, PullState::Merged] {
            assert!(matches!(
                review_for_pull_state(&target_with(Ok(state)), 1).await,
                Some(Review::Settled)
            ));
        }
        assert!(matches!(
            review_for_pull_state(&target_with(Err(())), 1).await,
            Some(Review::Hold)
        ));
    }

    #[test]
    fn review_agent_rotates_and_redistributes_with_worker_pool() {
        use super::super::{HangPolicy, Hub, LeaseOwner, Timing};
        use gitoodo_core::orchestration::dispatch::pool::WorkerPool;
        use gitoodo_core::orchestration::dispatch::usage::{Saved, Snapshot, Source, Window};

        let dir = tempfile::tempdir().unwrap();
        let mut config = Config::default();
        config.dispatch.worker_pool = Some(WorkerPool {
            codex_percent: 50,
            redistribute: true,
            ..WorkerPool::default()
        });
        let (hub, _events) = Hub::new(HangPolicy::from(&config.dispatch), Timing::PRODUCTION);
        let d = Dispatcher::new(
            dir.path().join("cfg"),
            dir.path().join("state"),
            hub,
            LeaseOwner {
                machine: "test".into(),
                pid: 1,
                started_at: 0,
            },
        );
        let settings = Settings::default();
        let cache = UsageCache::default();

        // Both ClaudeCode and Codex eligible: rotates according to the 50/50 worker pool.
        let (first, rot1) = d
            .choose_review_agent(&config, &settings, AgentKind::Pi, &cache, 1000, |_| true)
            .expect("first review agent");
        *d.hub.rotation.lock().unwrap() = rot1.expect("pool rotation");
        let (second, _) = d
            .choose_review_agent(&config, &settings, AgentKind::Pi, &cache, 1000, |_| true)
            .expect("second review agent");
        assert_ne!(
            first, second,
            "50/50 worker pool must alternate PR review agents instead of pinning one"
        );

        // When ClaudeCode is at 100%, redistribution picks Codex instead of stalling.
        let mut full_claude = UsageCache::default();
        full_claude.agents.insert(
            "claude".into(),
            Saved {
                snapshot: Snapshot {
                    five_hour: Some(Window {
                        percent: 100,
                        resets_at: Some(5000),
                    }),
                    seven_day: None,
                    models: Default::default(),
                },
                updated_at: 1000,
                source: Source::Oauth,
            },
        );
        let (picked, _) = d
            .choose_review_agent(
                &config,
                &settings,
                AgentKind::ClaudeCode,
                &full_claude,
                1000,
                |_| true,
            )
            .expect("redistributed to codex");
        assert_eq!(picked, AgentKind::Codex);
    }

    #[test]
    fn review_cap_respects_global_and_local_max_workers() {
        let mut config = Config::default();
        config.dispatch.max_workers = 2;
        assert_eq!(local_review_cap(&config), 2);
        config.local_host.max_workers = Some(1);
        assert_eq!(local_review_cap(&config), 1);

        // With 1 local worker running and cap=1, no review place is granted.
        assert!(!take_place("test/cap-blocked#1", 1, 1));
        // With 1 local worker running and cap=2, one review place is granted, then full.
        assert!(take_place("test/cap-ok#1", 1, 2));
        assert!(!take_place("test/cap-ok#2", 1, 2));
        free_place("test/cap-ok#1");
    }
}
