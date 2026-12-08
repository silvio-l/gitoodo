//! Binding, monitoring, and withdrawal of handed-over person pull requests (#2374, #2377).
//!
//! About once a minute (`CARE_EVERY_SECS`) the push round reads open pull requests of each
//! configured repository, runs [`care_order::detect`] and [`care_order::changes`] against the
//! persisted [`Book`], and applies the transitions:
//!
//! - **Started**: binds the existing pull request and its head branch into the dispatcher's
//!   existing Worker-PR pipeline (`waiting: Pending`) under its general work key
//!   `account/repo!N` ([`WorkKey::pull`]). From there, review feedback (`review_round`, 3-round
//!   cap), Gitoodo's own PR review (`pr_review_step`), house rules (`pr_care`), failed checks
//!   (including flaky reruns), branch updates / conflicts, and merge gating all run through the
//!   standard Worker-PR flows.
//! - **MergeChanged**: updates the merge choice (`MergeBy::Person` vs `MergeBy::Gitoodo`) in the
//!   book; `try_merge` uses `Style::prepare_only` unless `MergeBy::Gitoodo` is active.
//! - **Ended** (withdrawn, refused, closed): immediately stops any running worker via
//!   [`Hub::stop`] (revoking its broker capability and killing its process), removes any pending,
//!   watched or deferred entries, and releases leases and merge turns so no push, restart or merge
//!   can proceed.

use super::{
    Dispatcher, HeadClock, LOCAL, MergeRetry, Meta, Pending, home, load_settings, now_secs,
};
use crate::run_trace;
use futures_util::StreamExt as _;
use gitoodo_core::agent::AgentKind;
use gitoodo_core::care_order::book::{Applied, Book, Identity};
use gitoodo_core::care_order::{self, CareOrder, EndReason, MergeBy, Own};
use gitoodo_core::logging::run::new_run_id;
use gitoodo_core::merge_block;
use gitoodo_core::model::{Issue, IssueKind, PullStatus};
use gitoodo_core::orchestration::Target;
use gitoodo_core::orchestration::acting::{orchestrator_logins, write_account};
use gitoodo_core::orchestration::config::Config;
use gitoodo_core::orchestration::dispatch::worktree;
use gitoodo_core::work_key::{WorkItem, WorkKey};
use std::sync::PoisonError;
use std::sync::atomic::{AtomicI64, Ordering};

/// How often open pull requests are polled for care-order changes.
const CARE_EVERY_SECS: i64 = 60;

/// Repositories whose open pull requests a care round reads at once.
const CARE_PARALLEL: usize = 6;

/// Unix seconds of the last care round of this process.
static CARE_AT: AtomicI64 = AtomicI64::new(0);

/// Live verification result of a pull-request care order against the forge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CareLive {
    /// Care order is active on the forge with this merge choice.
    Active(MergeBy),
    /// Care order ended (absent from book, closed, or care label withdrawn); cleanup already ran.
    Ended,
    /// Forge target or issue could not be read; callers must fail closed (never start/merge).
    Unverified,
}

impl Dispatcher {
    /// Whether `key` currently has an active care order in the persisted book.
    pub(super) fn care_active(&self, key: &str) -> bool {
        Book::load(&self.state_dir).is_active(key)
    }

    /// Re-verifies a care order against the persisted book and live forge labels.
    /// If the PR was closed or the care label was removed between `care_round` polls, removes it
    /// from the book, runs [`Self::stop_care`], and returns [`CareLive::Ended`].
    pub(super) async fn care_live_check(&self, config: &Config, meta: &Meta) -> CareLive {
        if !self.care_active(&meta.key) {
            return CareLive::Ended;
        }
        let Ok(target) = self.target_for(config, &meta.account_id, &meta.repo).await else {
            return CareLive::Unverified;
        };
        self.care_live_check_on(config, &target, meta, meta.number)
            .await
    }

    async fn care_live_check_on(
        &self,
        config: &Config,
        target: &Target,
        meta: &Meta,
        pull: u64,
    ) -> CareLive {
        let book = Book::load(&self.state_dir);
        let Some(stored) = book.merge_by(&meta.key) else {
            return CareLive::Ended;
        };
        let Ok(issue) = target
            .adapter
            .get_issue(&target.repo, pull, IssueKind::Pull)
            .await
        else {
            return CareLive::Unverified;
        };
        if !issue.open {
            let _ = Book::update(&self.state_dir, |b| b.remove(&meta.key));
            self.stop_care(
                &meta.account_id,
                &meta.repo,
                &meta.key,
                pull,
                EndReason::Closed,
            )
            .await;
            return CareLive::Ended;
        }
        match care_order::requested(&issue.labels, &config.profile) {
            Some(MergeBy::Gitoodo) => {
                if stored != MergeBy::Gitoodo {
                    if !self.care_may_upgrade(config, target, meta, pull).await {
                        return CareLive::Active(stored);
                    }
                    let _ = Book::update(&self.state_dir, |b| {
                        b.set_merge_by(&meta.key, MergeBy::Gitoodo)
                    });
                }
                CareLive::Active(MergeBy::Gitoodo)
            }
            Some(MergeBy::Person) => {
                if stored != MergeBy::Person {
                    let _ = Book::update(&self.state_dir, |b| {
                        b.set_merge_by(&meta.key, MergeBy::Person)
                    });
                }
                CareLive::Active(MergeBy::Person)
            }
            None => {
                let _ = Book::update(&self.state_dir, |b| b.remove(&meta.key));
                self.stop_care(
                    &meta.account_id,
                    &meta.repo,
                    &meta.key,
                    pull,
                    EndReason::Withdrawn,
                )
                .await;
                CareLive::Ended
            }
        }
    }

    /// Whether a newly set merge label may take effect before the next care round: only when the
    /// pull request passes the same screening as in that round (fail-closed if it is unread).
    async fn care_may_upgrade(
        &self,
        config: &Config,
        target: &Target,
        meta: &Meta,
        pull: u64,
    ) -> bool {
        let Ok(mut pulls) = target.adapter.open_pulls(&target.repo).await else {
            return false;
        };
        pulls.retain(|p| p.number == pull);
        let logins = self.care_own_logins(config, &meta.account_id);
        let own = Own {
            branch_prefix: &config.dispatch.branch_prefix,
            logins: &logins,
        };
        let verdicts = care_order::detect(
            target.adapter.as_ref(),
            &target.repo,
            &pulls,
            &config.profile,
            own,
        )
        .await;
        care_order::accepted(&verdicts)
            .get(&pull)
            .is_some_and(|order| order.merge_by == MergeBy::Gitoodo)
    }

    /// Whether a recorded worker of `key` may be taken over after a dispatcher restart:
    /// issue/automation workers always follow normal handover rules; a pull-request care worker is
    /// only adopted when both the persisted book and the live forge labels confirm it is still
    /// active (fail-closed if the forge cannot be reached).
    pub(super) async fn care_adoptable(&self, config: &Config, key: &str) -> bool {
        let Some(work) = WorkKey::parse(key) else {
            return true;
        };
        if !work.is_pull() {
            return true;
        }
        if !self.care_active(key) {
            return false;
        }
        let Ok(target) = self.target_for(config, &work.account, &work.repo).await else {
            tracing::warn!(
                event = "care.adopt_unverified",
                issue = %key,
                "forge target unavailable on restart; refusing to adopt unverified care worker"
            );
            return false;
        };
        let Ok(issue) = target
            .adapter
            .get_issue(&target.repo, work.number(), IssueKind::Pull)
            .await
        else {
            tracing::warn!(
                event = "care.adopt_unverified",
                issue = %key,
                "forge unreachable on restart; refusing to adopt unverified care worker"
            );
            return false;
        };
        if !issue.open || care_order::requested(&issue.labels, &config.profile).is_none() {
            let _ = Book::update(&self.state_dir, |book| book.remove(key));
            return false;
        }
        true
    }

    /// The commit identity of Gitoodo's write account for `account_id`, used for worker commits
    /// and branch updates on a person's pull request (#2377).
    pub(super) fn care_write_identity(
        &self,
        config: &Config,
        account_id: &str,
    ) -> Option<Identity> {
        let settings = load_settings(&self.config_dir).ok()?.settings;
        let account = write_account(config, &settings.accounts, account_id)?;
        Some(care_order::book::identity(
            account.kind,
            &account.base_url,
            &account.login,
        ))
    }

    /// The orchestrator logins of `account_id`, used by [`care_order::Own`] to distinguish
    /// Gitoodo's own worker PRs from a person's PR.
    pub(super) fn care_own_logins(&self, config: &Config, account_id: &str) -> Vec<String> {
        let Ok(loaded) = load_settings(&self.config_dir) else {
            return Vec::new();
        };
        let settings = loaded.settings;
        settings
            .accounts
            .iter()
            .find(|a| a.id == account_id)
            .map(|own| orchestrator_logins(config, &settings.accounts, own))
            .unwrap_or_default()
    }

    /// Poll care orders across configured repositories, at most every [`CARE_EVERY_SECS`].
    pub(super) async fn care_round(&self) {
        let now = now_secs();
        let last = CARE_AT.load(Ordering::Relaxed);
        if now - last < CARE_EVERY_SECS
            || CARE_AT
                .compare_exchange(last, now, Ordering::Relaxed, Ordering::Relaxed)
                .is_err()
        {
            return;
        }
        let Ok(config) = self.current_config() else {
            return;
        };
        let book = Book::load(&self.state_dir);
        // New orders are only taken where Gitoodo writes; already active ones are still tracked
        // so a withdrawal stops running work even if the repo was paused.
        let repos: Vec<(String, String)> = config
            .repos
            .iter()
            .filter(|repo| {
                repo.state.writes()
                    || !book
                        .orders_for(&repo.account_id, &repo.full_name)
                        .is_empty()
            })
            .map(|repo| (repo.account_id.clone(), repo.full_name.clone()))
            .collect();
        // A few repositories at once: one after the other, the open pull requests of every
        // repository held the push lane for over 10 s each minute.
        let config = &config;
        futures_util::stream::iter(repos)
            .map(|(account, repo)| {
                Box::pin(async move { self.care_repo(config, &account, &repo).await })
                    as std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send + '_>>
            })
            .buffer_unordered(CARE_PARALLEL)
            .collect::<Vec<()>>()
            .await;
    }

    /// Detect and reconcile care orders for one repository `(account, repo)`.
    pub(super) async fn care_repo(&self, config: &Config, account: &str, repo: &str) {
        let Ok(target) = self.target_for(config, account, repo).await else {
            return;
        };
        let pulls = match target.adapter.open_pulls(&target.repo).await {
            Ok(pulls) => pulls,
            Err(err) => {
                // Transient forge error: never end an active order on an unread list.
                tracing::info!(
                    event = "care.pulls_unread",
                    repo = %repo,
                    error = %err,
                    "open pull requests not read; care orders unchanged"
                );
                return;
            }
        };
        let logins = self.care_own_logins(config, account);
        let own = Own {
            branch_prefix: &config.dispatch.branch_prefix,
            logins: &logins,
        };
        let verdicts = care_order::detect(
            target.adapter.as_ref(),
            &target.repo,
            &pulls,
            &config.profile,
            own,
        )
        .await;
        let open: Vec<u64> = pulls.iter().map(|p| p.number).collect();
        let now = now_secs();
        let applied = match Book::update(&self.state_dir, |book| {
            let before = book.orders_for(account, repo);
            let diff = care_order::changes(&before, &verdicts, &open);
            book.apply(account, repo, &diff, now)
        }) {
            Ok(applied) => applied,
            Err(err) => {
                tracing::warn!(
                    event = "care.book_unwritable",
                    repo = %repo,
                    error = %err,
                    "care orders file not writable"
                );
                return;
            }
        };
        for change in applied {
            match change {
                Applied::Started { key, order } => {
                    tracing::info!(
                        event = "care.started",
                        issue = %key,
                        pull = order.number,
                        branch = %order.head_branch,
                        merge_by = ?order.merge_by,
                        "care order started for person's pull request"
                    );
                }
                Applied::MergeChanged {
                    key,
                    number,
                    merge_by,
                } => {
                    tracing::info!(
                        event = "care.merge_changed",
                        issue = %key,
                        pull = number,
                        merge_by = ?merge_by,
                        "care order merge choice updated"
                    );
                }
                Applied::Ended {
                    key,
                    number,
                    reason,
                } => {
                    self.stop_care(account, repo, &key, number, reason).await;
                }
            }
        }
        // Only bind active orders into the Worker-PR pipeline while the repo writes and the
        // dispatcher is not paused.
        let writes = config.repo(account, repo).is_some_and(|r| r.state.writes());
        if !writes || self.paused() {
            return;
        }
        // The answers to the questions on orphaned pull requests (#2604).
        self.orphan_answers(config, &target, account, repo, &pulls)
            .await;
        let active = Book::load(&self.state_dir).orders_for(account, repo);
        let stalls = gitoodo_core::stall::load(&self.state_dir);
        for order in active.into_values() {
            let key = WorkKey::pull(account, repo, order.number).to_string();
            if self.has_active_work(&key) || stalls.contains_key(&key) {
                continue;
            }
            if self
                .care_has_unanswered_question(config, &target, order.number)
                .await
            {
                continue;
            }
            if let Some(pull) = pulls.iter().find(|p| p.number == order.number) {
                self.bind_care_order(config, &target, account, repo, &order, pull)
                    .await;
            }
        }
    }

    /// Immediately stop all work for a care order that ended (withdrawn, refused or closed),
    /// preventing any pending push, restart or merge.
    pub(super) async fn stop_care(
        &self,
        account: &str,
        repo: &str,
        key: &str,
        number: u64,
        reason: EndReason,
    ) {
        let mut stopped_worker = self.hub.stop(key);
        let mut remote_still_running = false;
        let remote_host = self.remote_map().get(key).map(|r| r.host.clone());
        if let Some(host) = remote_host {
            let killed = match self.fleet.snapshot().get(&host).map(|f| f.link.clone()) {
                Some(target) => {
                    let kill = gitoodo_core::dispatcher_rpc::Request::Kill {
                        issue: key.to_owned(),
                    };
                    match gitoodo_core::satellite_client::call_once(&target, &kill).await {
                        Ok(_) => true,
                        Err(err) => {
                            tracing::warn!(
                                event = "care.remote_stop_failed",
                                issue = %key,
                                host = %host,
                                error = %err,
                                "could not stop withdrawn care worker on satellite; will retry when reachable"
                            );
                            false
                        }
                    }
                }
                None => {
                    tracing::warn!(
                        event = "care.remote_stop_pending",
                        issue = %key,
                        host = %host,
                        "satellite not in fleet snapshot; keeping remote run active to retry stop"
                    );
                    false
                }
            };
            if killed {
                if let Some(run) = self.remote_map().get_mut(key) {
                    run.exited = true;
                }
                stopped_worker = true;
            } else {
                remote_still_running = true;
            }
        }
        let removed_waiting = {
            let mut waiting = self.waiting.lock().unwrap_or_else(PoisonError::into_inner);
            let before = waiting.len();
            waiting.retain(|p| p.meta.key != key);
            before != waiting.len()
        };
        let removed_watching = {
            let mut watching = self.watching.lock().unwrap_or_else(PoisonError::into_inner);
            let before = watching.len();
            watching.retain(|w| w.meta.key != key);
            before != watching.len()
        };
        if removed_watching {
            self.save_auto_merge();
        }
        {
            let mut deferred = self.deferred.lock().unwrap_or_else(PoisonError::into_inner);
            deferred.retain(|(m, _, _)| m.key != key);
        }
        self.tempfail_until
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(key);
        self.release_merge_turn(key);
        if !remote_still_running {
            self.release_lease(key);
        }
        merge_block::clear(&self.state_dir, account, repo, number);
        let _ = gitoodo_core::review_feedback::clear(&self.state_dir, key);
        let _ = gitoodo_core::pr_review::store::clear(&self.state_dir, key);
        let _ = gitoodo_core::pr_review::rerun::clear(&self.state_dir, key, now_secs());
        let _ = gitoodo_core::failed_checks::clear(&self.state_dir, key);
        let _ = gitoodo_core::stall::clear(&self.state_dir, key);
        tracing::info!(
            event = "care.ended",
            issue = %key,
            pull = number,
            reason = ?reason,
            stopped_worker,
            removed_waiting,
            removed_watching,
            "care order ended; running work stopped and pending actions cancelled"
        );
    }

    /// Whether pull request `number` currently has an unanswered `gitoodo:questions` block on it
    /// (for example after 3 review rounds or a worker `gitoodo ask`). Once a trusted person
    /// answers it, this returns `false` so the care order resumes.
    async fn care_has_unanswered_question(
        &self,
        config: &Config,
        target: &Target,
        number: u64,
    ) -> bool {
        use gitoodo_core::answer::{parse_marker_answer, parse_plain_answer};
        let Ok(comments) = target
            .adapter
            .list_comments(&target.repo, number, IssueKind::Pull)
            .await
        else {
            tracing::warn!(
                event = "care.comments_unread",
                repo = %target.repo.full_name,
                pull = number,
                "could not read pull request comments; deferring bind until verified"
            );
            return true;
        };
        let trusted = gitoodo_core::orchestration::intake::trusted_people(
            target,
            config,
            comments.iter().map(|c| c.author.as_str()),
        )
        .await;
        let is_trusted = |login: &str| trusted.contains(&login.to_ascii_lowercase());
        for (idx, comment) in comments.iter().enumerate() {
            for block in gitoodo_core::question::parse_questions(&comment.body) {
                let answered = comments[idx + 1..].iter().any(|later| {
                    if !is_trusted(&later.author)
                        || gitoodo_core::authorship::is_automated(&later.body)
                    {
                        return false;
                    }
                    match parse_marker_answer(&later.body) {
                        Some((id, _)) => id == block.id,
                        None => parse_plain_answer(&later.body, &block).is_some(),
                    }
                });
                if !answered {
                    return true;
                }
            }
        }
        false
    }

    /// Bind an active care order into the dispatcher's `waiting` (`Pending`) pipeline on its
    /// existing pull request and head branch.
    async fn bind_care_order(
        &self,
        config: &Config,
        target: &Target,
        account: &str,
        repo: &str,
        order: &CareOrder,
        pull: &PullStatus,
    ) {
        let work = WorkItem::Pull(order.number);
        let key = WorkKey::pull(account, repo, order.number).to_string();
        let path = worktree::worktree_path_for(
            &worktree::expand_home(&config.dispatch.worktree_root, &home()),
            repo,
            work,
        );
        let agent = self.pick_care_agent(config);
        let meta = Meta {
            account_id: account.to_owned(),
            repo: repo.to_owned(),
            number: order.number,
            key: key.clone(),
            worktree: path,
            branch: order.head_branch.clone(),
            lease_id: String::new(),
            worker: "care".to_owned(),
            agent,
            run_id: new_run_id(),
            run_started_ms: run_trace::now_ms(),
            model_labels: pull.labels.clone(),
        };
        let issue = target
            .adapter
            .get_issue(&target.repo, order.number, IssueKind::Pull)
            .await
            .unwrap_or_else(|_| Issue {
                repo: repo.to_owned(),
                number: order.number,
                kind: IssueKind::Pull,
                title: pull.title.clone(),
                body: String::new(),
                labels: pull.labels.clone(),
                assignees: Vec::new(),
                author: order.author.clone(),
                last_commenter: None,
                comments: 0,
                html_url: pull.html_url.clone(),
                updated_at: pull
                    .updated_at
                    .unwrap_or_else(time::OffsetDateTime::now_utc),
                open: true,
            });
        let brief = self.brief_for(config, &meta, &issue, LOCAL).await;
        let spec = match self.spec_on(config, &meta, &issue.title, &brief, LOCAL) {
            Ok(spec) => spec,
            Err(err) => {
                tracing::warn!(
                    event = "care.spec_failed",
                    issue = %key,
                    error = %err,
                    "care order could not build worker spec"
                );
                return;
            }
        };
        // `since = 0` lets existing open review comments on the handed-over PR be picked up on
        // the first look; once seen, `review_feedback::Note.seen` prevents duplicates.
        let pending = Pending {
            pull: order.number,
            meta,
            spec,
            restarts: 0,
            attempts: 0,
            updates: 0,
            update_failures: 0,
            clock: HeadClock::default(),
            backoff: MergeRetry::default(),
            blocked: None,
            reruns: merge_block::Reruns::default(),
            since: 0,
            review_at: None,
            pr_review: None,
            approval: None,
            promise_change: None,
            in_review_flagged: false,
            wait: Default::default(),
        };
        let mut waiting = self.waiting.lock().unwrap_or_else(PoisonError::into_inner);
        if !waiting.iter().any(|p| p.meta.key == key) {
            waiting.push(pending);
            tracing::info!(
                event = "care.bound",
                issue = %key,
                pull = order.number,
                branch = %order.head_branch,
                merge_by = ?order.merge_by,
                "person's pull request bound to worker-PR pipeline"
            );
        }
    }

    /// Re-verify live forge labels for a care-order PR right before a merge attempt.
    /// Returns `Some(merge_by)` if the order still holds, or `None` if it was withdrawn (in which
    /// case `stop_care` has already been executed).
    pub(super) async fn care_live_merge_choice(
        &self,
        config: &Config,
        target: &Target,
        meta: &Meta,
        pull: u64,
    ) -> Option<MergeBy> {
        match self.care_live_check_on(config, target, meta, pull).await {
            CareLive::Active(choice) => Some(choice),
            CareLive::Ended => None,
            // Cannot verify live labels: fall back to prepare-only rather than risking an
            // unintended merge after a withdrawal.
            CareLive::Unverified => Some(MergeBy::Person),
        }
    }
    /// Whether `try_merge` should run in `prepare_only` mode (`Some(true)`), merge (`Some(false)`),
    /// or settle immediately because a care order ended (`None`).
    pub(super) async fn care_merge_prepare_only(
        &self,
        config: &Config,
        target: &Target,
        meta: &Meta,
        pull: u64,
    ) -> Option<bool> {
        if !meta.work().is_pull() {
            return Some(false);
        }
        self.care_live_merge_choice(config, target, meta, pull)
            .await
            .map(|choice| choice != MergeBy::Gitoodo)
    }

    /// Picks an agent for a care order from the configured worker pool or orchestrator default.
    fn pick_care_agent(&self, config: &Config) -> AgentKind {
        config.dispatch.worker_pool.map_or_else(
            || self.ai_settings().agents.orchestrator,
            |pool| pool.lead(),
        )
    }
}

#[cfg(all(test, unix))]
#[expect(clippy::unwrap_used, reason = "test fixtures")]
mod tests {
    use super::*;
    use crate::dispatcher::tests::{
        bare_dispatcher, fast, hosted, leave_worker, no_homes, old_lease, sh,
    };
    use crate::dispatcher::{ROUND_TARGETS, Watch, forge_round};
    use gitoodo_core::dispatcher_rpc::WorkerAction;
    use gitoodo_core::forge::RetryPolicy;
    use gitoodo_core::forge::gitea::GiteaAdapter;
    use gitoodo_core::model::Repo;
    use gitoodo_core::orchestration::config::{AgentPrograms, RepoState};
    use gitoodo_core::store::settings::{Settings, save_settings};
    use serde_json::json;
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::time::Duration;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    const FAST_RETRY: RetryPolicy = RetryPolicy {
        max_retries: 0,
        base_delay: Duration::from_millis(1),
        max_delay: Duration::from_millis(1),
    };

    fn care_config(account: &str, repo: &str) -> Config {
        let mut config = Config::default();
        config.dispatch.ci_grace_seconds = 0;
        config.repos.push(
            serde_json::from_value(json!({
                "account_id": account,
                "full_name": repo,
                "state": RepoState::Active,
            }))
            .unwrap(),
        );
        config
    }

    fn care_settings(account: &str, base_url: &str, login: &str) -> Settings {
        serde_json::from_value(json!({
            "accounts": [{
                "id": account,
                "kind": "gitea",
                "label": "test",
                "base_url": base_url,
                "login": login,
            }]
        }))
        .unwrap()
    }

    fn target_for(server: &MockServer, account: &str, repo: &str) -> Target {
        let adapter = GiteaAdapter::new(&server.uri(), "tok")
            .unwrap()
            .with_retry(FAST_RETRY);
        Target {
            adapter: Arc::new(adapter),
            repo: Repo {
                full_name: repo.to_owned(),
                owner: repo.split('/').next().unwrap_or("o").to_owned(),
                forge_id: 1,
                html_url: format!("{}/{repo}", server.uri()),
                size_kb: None,
            },
            config: serde_json::from_value(json!({
                "account_id": account,
                "full_name": repo,
            }))
            .unwrap(),
            writers: Vec::new(),
            asked: None,
        }
    }

    fn pull_json(number: u64, branch: &str, labels: &[&str]) -> serde_json::Value {
        let label_objs: Vec<serde_json::Value> =
            labels.iter().map(|name| json!({ "name": name })).collect();
        json!({
            "number": number,
            "title": format!("Person PR {number}"),
            "body": "handover body",
            "state": "open",
            "draft": false,
            "mergeable": true,
            "user": { "login": "alice" },
            "labels": label_objs,
            "head": {
                "ref": branch,
                "sha": "h1",
                "repo_id": 1,
                "repo": { "full_name": "o/r" }
            },
            "base": {
                "ref": "dev",
                "sha": "b1",
                "repo_id": 1,
                "repo": { "full_name": "o/r" }
            },
            "html_url": format!("https://example/o/r/pulls/{number}"),
            "updated_at": "2026-11-28T10:00:00Z"
        })
    }

    async fn mount_care_forge(server: &MockServer, number: u64, branch: &str, labels: &[&str]) {
        let pr = pull_json(number, branch, labels);
        Mock::given(method("GET"))
            .and(path("/api/v1/repos/o/r/pulls"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([pr])))
            .mount(server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v1/repos/o/r/collaborators/alice/permission"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "permission": "write"
            })))
            .mount(server)
            .await;
        Mock::given(method("GET"))
            .and(path(format!("/api/v1/repos/o/r/issues/{number}")))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "number": number,
                "pull_request": {},
                "title": format!("Person PR {number}"),
                "body": "handover body",
                "state": "open",
                "labels": labels.iter().map(|n| json!({"name": n})).collect::<Vec<_>>(),
                "assignees": [],
                "user": { "login": "alice" },
                "updated_at": "2026-11-28T10:00:00Z",
                "html_url": format!("https://example/o/r/pulls/{number}")
            })))
            .mount(server)
            .await;
        Mock::given(method("GET"))
            .and(path(format!("/api/v1/repos/o/r/issues/{number}/comments")))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
            .mount(server)
            .await;
    }

    async fn mount_green_merge_checks(server: &MockServer, number: u64) {
        Mock::given(method("GET"))
            .and(path("/api/v1/repos/o/r"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "default_branch": "dev",
                "allow_merge_commits": true,
                "allow_rebase": true,
                "allow_squash_merge": true,
                "allow_fast_forward_only_merge": false
            })))
            .mount(server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v1/repos/o/r/branches/dev"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "commit": { "id": "b1" }
            })))
            .mount(server)
            .await;
        Mock::given(method("GET"))
            .and(path(format!("/api/v1/repos/o/r/pulls/{number}")))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "number": number,
                "state": "open",
                "mergeable": true,
                "changed_files": 2,
                "head": { "ref": "alice/fix-42", "sha": "h1" },
                "base": { "ref": "dev", "sha": "b1" }
            })))
            .mount(server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v1/repos/o/r/branch_protections"))
            .respond_with(ResponseTemplate::new(403).set_body_json(json!({})))
            .mount(server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v1/repos/o/r/commits/h1/status"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "state": "success",
                "statuses": [{ "context": "ci", "status": "success" }]
            })))
            .mount(server)
            .await;
    }

    fn pull_meta(key: &str, number: u64, branch: &str, worktree: PathBuf) -> Meta {
        Meta {
            account_id: "a".into(),
            repo: "o/r".into(),
            number,
            key: key.to_owned(),
            worktree,
            branch: branch.to_owned(),
            lease_id: String::new(),
            worker: "care".into(),
            agent: AgentKind::ClaudeCode,
            run_id: "run-care-1".into(),
            run_started_ms: 1,
            model_labels: Vec::new(),
        }
    }

    #[tokio::test]
    async fn care_repo_binds_person_pr_and_gates_merge_until_explicit_choice() {
        let dir = tempfile::tempdir().unwrap();
        let (hub, _rx) = fast(6000, 1);
        let d = bare_dispatcher(dir.path(), hub);
        // Stand-in programs: the spec resolves the worker's program, and this machine may have
        // none of the agents installed (a CI runner may have no Codex).
        let fake = dir.path().join("agent");
        std::fs::write(&fake, "#!/bin/sh\n").unwrap();
        let fake = fake.display().to_string();
        let programs = AgentPrograms {
            claude_code: fake.clone(),
            codex: fake.clone(),
            gemini: fake.clone(),
            antigravity: fake.clone(),
            opencode: fake.clone(),
            pi: fake,
            ..AgentPrograms::default()
        };
        *d.hub.programs.lock().unwrap() = programs.clone();
        let mut config = care_config("a", "o/r");
        config.dispatch.agent_programs = programs;
        let key = "a/o/r!42";

        // Phase 1: `gitoodo:care` (MergeBy::Person) binds the PR and refuses to auto-merge.
        let server1 = MockServer::start().await;
        save_settings(
            &d.config_dir,
            &care_settings("a", &server1.uri(), "gitoodo-bot"),
        )
        .unwrap();
        mount_care_forge(&server1, 42, "alice/fix-42", &["gitoodo:care"]).await;
        mount_green_merge_checks(&server1, 42).await;
        Mock::given(method("POST"))
            .and(path("/api/v1/repos/o/r/pulls/42/merge"))
            .respond_with(ResponseTemplate::new(200))
            .expect(0)
            .mount(&server1)
            .await;

        forge_round(async {
            ROUND_TARGETS.with(|t| {
                t.borrow_mut()
                    .insert(("a".into(), "o/r".into()), target_for(&server1, "a", "o/r"));
            });
            d.care_repo(&config, "a", "o/r").await;
            let book = Book::load(&d.state_dir);
            assert!(book.is_active(key));
            assert_eq!(book.merge_by(key), Some(MergeBy::Person));
            let mut pending = d.waiting.lock().unwrap().pop().expect("care PR bound");
            assert_eq!(pending.meta.key, key);
            assert_eq!(pending.meta.branch, "alice/fix-42");
            assert_eq!(pending.pull, 42);

            pending.attempts = 1;
            let settled = d.try_merge(&config, &mut pending).await;
            assert!(!settled, "MergeBy::Person must keep waiting, not merge");
            assert_eq!(
                pending.attempts, 0,
                "MergeOutcome::Ready must not burn attempts"
            );
            d.waiting.lock().unwrap().push(pending);
        })
        .await;

        // Phase 2: `gitoodo:care-merge` (MergeBy::Gitoodo) updates the book and allows merge.
        let server2 = MockServer::start().await;
        save_settings(
            &d.config_dir,
            &care_settings("a", &server2.uri(), "gitoodo-bot"),
        )
        .unwrap();
        mount_care_forge(&server2, 42, "alice/fix-42", &["gitoodo:care-merge"]).await;
        mount_green_merge_checks(&server2, 42).await;
        Mock::given(method("POST"))
            .and(path("/api/v1/repos/o/r/pulls/42/merge"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .expect(1)
            .mount(&server2)
            .await;

        forge_round(async {
            ROUND_TARGETS.with(|t| {
                t.borrow_mut()
                    .insert(("a".into(), "o/r".into()), target_for(&server2, "a", "o/r"));
            });
            d.care_repo(&config, "a", "o/r").await;
            assert_eq!(
                Book::load(&d.state_dir).merge_by(key),
                Some(MergeBy::Gitoodo)
            );
            let mut pending = d.waiting.lock().unwrap().pop().expect("pending kept");
            let settled = d.try_merge(&config, &mut pending).await;
            assert!(settled, "MergeBy::Gitoodo should merge when green");
            assert!(
                !Book::load(&d.state_dir).is_active(key),
                "merged care order is removed from the book"
            );
        })
        .await;
    }

    #[tokio::test]
    async fn care_live_merge_choice_blocks_merge_when_label_withdrawn_before_merge() {
        let dir = tempfile::tempdir().unwrap();
        let (hub, _rx) = fast(6000, 1);
        let d = bare_dispatcher(dir.path(), hub);
        let config = care_config("a", "o/r");
        let key = "a/o/r!42";

        // Book still thinks `MergeBy::Gitoodo` is active.
        Book::update(&d.state_dir, |book| {
            book.apply(
                "a",
                "o/r",
                &[care_order::Change::Started(CareOrder {
                    number: 42,
                    author: "alice".into(),
                    head_branch: "alice/fix-42".into(),
                    merge_by: MergeBy::Gitoodo,
                })],
                now_secs(),
            )
        })
        .unwrap();

        // Live forge shows the label was removed right before merge.
        let server = MockServer::start().await;
        save_settings(
            &d.config_dir,
            &care_settings("a", &server.uri(), "gitoodo-bot"),
        )
        .unwrap();
        mount_care_forge(&server, 42, "alice/fix-42", &[]).await;
        mount_green_merge_checks(&server, 42).await;
        Mock::given(method("POST"))
            .and(path("/api/v1/repos/o/r/pulls/42/merge"))
            .respond_with(ResponseTemplate::new(200))
            .expect(0)
            .mount(&server)
            .await;

        let meta = pull_meta(key, 42, "alice/fix-42", dir.path().join("wt"));
        let mut pending = Pending {
            pull: 42,
            meta,
            spec: sh("true"),
            restarts: 0,
            attempts: 1,
            updates: 0,
            update_failures: 0,
            clock: HeadClock::default(),
            backoff: MergeRetry::default(),
            blocked: None,
            reruns: merge_block::Reruns::default(),
            since: 0,
            review_at: None,
            pr_review: None,
            approval: None,
            promise_change: None,
            in_review_flagged: false,
            wait: Default::default(),
        };

        forge_round(async {
            ROUND_TARGETS.with(|t| {
                t.borrow_mut()
                    .insert(("a".into(), "o/r".into()), target_for(&server, "a", "o/r"));
            });
            let settled = d.try_merge(&config, &mut pending).await;
            assert!(settled, "withdrawn care order must settle without merging");
            assert!(!Book::load(&d.state_dir).is_active(key));
        })
        .await;
    }

    /// The live check of a `care-merge` pull request whose book entry still says `Person`.
    async fn upgraded_choice(permission: &str) -> (Option<MergeBy>, Option<MergeBy>) {
        let dir = tempfile::tempdir().unwrap();
        let (hub, _rx) = fast(6000, 1);
        let d = bare_dispatcher(dir.path(), hub);
        let config = care_config("a", "o/r");
        let key = "a/o/r!42";
        Book::update(&d.state_dir, |book| {
            book.apply(
                "a",
                "o/r",
                &[care_order::Change::Started(CareOrder {
                    number: 42,
                    author: "alice".into(),
                    head_branch: "alice/fix-42".into(),
                    merge_by: MergeBy::Person,
                })],
                now_secs(),
            )
        })
        .unwrap();
        let server = MockServer::start().await;
        // Mounted first, so it wins over the `write` answer of `mount_care_forge`.
        Mock::given(method("GET"))
            .and(path("/api/v1/repos/o/r/collaborators/alice/permission"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({ "permission": permission })),
            )
            .mount(&server)
            .await;
        mount_care_forge(&server, 42, "alice/fix-42", &["gitoodo:care-merge"]).await;
        let meta = pull_meta(key, 42, "alice/fix-42", dir.path().join("wt"));
        let choice = d
            .care_live_merge_choice(&config, &target_for(&server, "a", "o/r"), &meta, 42)
            .await;
        (choice, Book::load(&d.state_dir).merge_by(key))
    }

    #[tokio::test]
    async fn care_live_check_follows_a_new_merge_label_before_the_next_round() {
        let gitoodo = Some(MergeBy::Gitoodo);
        assert_eq!(upgraded_choice("write").await, (gitoodo, gitoodo));
    }

    #[tokio::test]
    async fn care_live_check_never_upgrades_a_refused_order_to_merge() {
        let person = Some(MergeBy::Person);
        assert_eq!(upgraded_choice("read").await, (person, person));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn care_withdrawal_stops_running_worker_and_blocks_push_and_restart() {
        let dir = tempfile::tempdir().unwrap();
        let wt = tempfile::tempdir().unwrap();
        let (hub, _rx) = fast(100_000, 2);
        hub.set_lease_file(dir.path().join("state/leases.json"));
        let d = bare_dispatcher(dir.path(), Arc::clone(&hub));
        let config = care_config("a", "o/r");
        let key = "a/o/r!42";

        // Active order in the book.
        Book::update(&d.state_dir, |book| {
            book.apply(
                "a",
                "o/r",
                &[care_order::Change::Started(CareOrder {
                    number: 42,
                    author: "alice".into(),
                    head_branch: "alice/fix-42".into(),
                    merge_by: MergeBy::Person,
                })],
                now_secs(),
            )
        })
        .unwrap();

        // Start a real running worker and populate waiting/watching/deferred queues.
        let meta = pull_meta(key, 42, "alice/fix-42", wt.path().to_path_buf());
        let mut sleep_spec = sh("sleep 30");
        sleep_spec.cwd = wt.path().to_path_buf();
        hub.start(meta.clone(), sleep_spec.clone(), 0).unwrap();
        let live_cap = hub.map()[key].scope.test_capability();
        assert!(hub.is_running(key));
        d.waiting.lock().unwrap().push(Pending {
            pull: 42,
            meta: meta.clone(),
            spec: sleep_spec.clone(),
            restarts: 0,
            attempts: 0,
            updates: 0,
            update_failures: 0,
            clock: HeadClock::default(),
            backoff: MergeRetry::default(),
            blocked: None,
            reruns: merge_block::Reruns::default(),
            since: 0,
            review_at: None,
            pr_review: None,
            approval: None,
            promise_change: None,
            in_review_flagged: false,
            wait: Default::default(),
        });
        d.watching.lock().unwrap().push(Watch {
            meta: meta.clone(),
            pull: 42,
            auto: true,
        });
        d.deferred
            .lock()
            .unwrap()
            .push((meta.clone(), sleep_spec.clone(), 0));

        // Forge now returns PR #42 without the care label (withdrawn).
        let server = MockServer::start().await;
        save_settings(
            &d.config_dir,
            &care_settings("a", &server.uri(), "gitoodo-bot"),
        )
        .unwrap();
        mount_care_forge(&server, 42, "alice/fix-42", &[]).await;

        forge_round(async {
            ROUND_TARGETS.with(|t| {
                t.borrow_mut()
                    .insert(("a".into(), "o/r".into()), target_for(&server, "a", "o/r"));
            });
            d.care_repo(&config, "a", "o/r").await;
        })
        .await;

        assert!(!Book::load(&d.state_dir).is_active(key));
        assert!(
            hub.worker_scope(key, &live_cap, wt.path()).is_err(),
            "running worker capability must be revoked immediately on withdrawal"
        );
        for _ in 0..40 {
            if !hub.is_running(key) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(
            !hub.is_running(key),
            "running worker must exit after stop_care"
        );
        assert!(d.waiting.lock().unwrap().is_empty());
        assert!(d.watching.lock().unwrap().is_empty());
        assert!(d.deferred.lock().unwrap().is_empty());

        // Racing keep_waiting / retry_deferred after withdrawal must drop the entry, not re-queue.
        d.keep_waiting(Pending {
            pull: 42,
            meta: meta.clone(),
            spec: sleep_spec.clone(),
            restarts: 0,
            attempts: 0,
            updates: 0,
            update_failures: 0,
            clock: HeadClock::default(),
            backoff: MergeRetry::default(),
            blocked: None,
            reruns: merge_block::Reruns::default(),
            since: 0,
            review_at: None,
            pr_review: None,
            approval: None,
            promise_change: None,
            in_review_flagged: false,
            wait: Default::default(),
        })
        .await;
        assert!(d.waiting.lock().unwrap().is_empty());
        d.deferred
            .lock()
            .unwrap()
            .push((meta.clone(), sleep_spec.clone(), 0));
        d.tempfail_until
            .lock()
            .unwrap()
            .insert(key.into(), now_secs() + 300);
        d.retry_deferred().await;
        assert!(!d.tempfail_until.lock().unwrap().contains_key(key));
        assert!(d.deferred.lock().unwrap().is_empty());
        assert!(!hub.is_running(key));

        // A pending restart after withdrawal must be skipped.
        d.restart_or_stall(&config, meta.clone(), sleep_spec.clone(), 0)
            .await;
        assert!(
            !hub.is_running(key),
            "withdrawn care order must never restart"
        );

        // A worker broker push/ask racing after withdrawal must be refused.
        hub.start(meta.clone(), sleep_spec, 0).unwrap();
        let cap = hub.map()[key].scope.test_capability();
        let (push_reply, _) =
            crate::worker_broker::answer(&hub, &cap, key, wt.path(), &WorkerAction::Push {}).await;
        let push_err = format!("{push_reply:?}");
        assert!(
            push_err.contains("care order was withdrawn"),
            "broker push must be refused after withdrawal: {push_err}"
        );
        hub.stop(key);
    }

    #[test]
    fn care_worker_env_uses_write_account_identity_only_for_pull_orders() {
        let dir = tempfile::tempdir().unwrap();
        let (hub, _rx) = fast(6000, 1);
        let d = bare_dispatcher(dir.path(), hub);
        let settings: Settings = serde_json::from_value(json!({
            "accounts": [
                {
                    "id": "person",
                    "kind": "github",
                    "label": "Alice",
                    "base_url": "https://api.github.com",
                    "login": "alice"
                },
                {
                    "id": "bot",
                    "kind": "github",
                    "label": "Gitoodo Bot",
                    "base_url": "https://api.github.com",
                    "login": "gitoodo-bot"
                }
            ]
        }))
        .unwrap();
        save_settings(&d.config_dir, &settings).unwrap();
        let mut config = Config::default();
        config.orchestrator_accounts.insert(
            gitoodo_core::orchestration::acting::host_key("https://api.github.com"),
            "bot".into(),
        );

        let pull_meta = Meta {
            account_id: "person".into(),
            repo: "o/r".into(),
            number: 42,
            key: "person/o/r!42".into(),
            worktree: dir.path().join("wt-pr"),
            branch: "alice/fix-42".into(),
            lease_id: String::new(),
            worker: "care".into(),
            agent: AgentKind::ClaudeCode,
            run_id: "run-1".into(),
            run_started_ms: 1,
            model_labels: Vec::new(),
        };
        let pull_env = d.env_on(&config, &pull_meta, "claude", LOCAL);
        fn find<'a>(env: &'a [(String, String)], k: &str) -> Option<&'a str> {
            env.iter()
                .find(|(key, _)| key == k)
                .map(|(_, v)| v.as_str())
        }
        assert_eq!(find(&pull_env, "GIT_AUTHOR_NAME"), Some("gitoodo-bot"));
        assert_eq!(
            find(&pull_env, "GIT_AUTHOR_EMAIL"),
            Some("gitoodo-bot@users.noreply.github.com")
        );
        assert_eq!(find(&pull_env, "GIT_COMMITTER_NAME"), Some("gitoodo-bot"));
        assert_eq!(
            find(&pull_env, "GIT_COMMITTER_EMAIL"),
            Some("gitoodo-bot@users.noreply.github.com")
        );

        let mut issue_meta = pull_meta;
        issue_meta.key = "person/o/r#42".into();
        let issue_env = d.env_on(&config, &issue_meta, "claude", LOCAL);
        assert_eq!(find(&issue_env, "GIT_AUTHOR_NAME"), None);
        assert_eq!(find(&issue_env, "GIT_COMMITTER_NAME"), None);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn dispatcher_restart_adopts_active_care_worker_and_drops_withdrawn_one() {
        let key = "a/o/r!42";

        // 1) Active care order verified live on the forge survives restart and is reattached.
        {
            let dir = tempfile::tempdir_in("/tmp").unwrap();
            let tree = tempfile::tempdir().unwrap();
            let (hub, _rx) = fast(100_000, 1);
            let d = bare_dispatcher(dir.path(), Arc::clone(&hub));
            hosted(&d);
            let config = care_config("a", "o/r");
            Book::update(&d.state_dir, |book| {
                book.apply(
                    "a",
                    "o/r",
                    &[care_order::Change::Started(CareOrder {
                        number: 42,
                        author: "alice".into(),
                        head_branch: "alice/fix-42".into(),
                        merge_by: MergeBy::Person,
                    })],
                    now_secs(),
                )
            })
            .unwrap();
            let server = MockServer::start().await;
            save_settings(
                &d.config_dir,
                &care_settings("a", &server.uri(), "gitoodo-bot"),
            )
            .unwrap();
            mount_care_forge(&server, 42, "alice/fix-42", &["gitoodo:care"]).await;
            old_lease(&d, key, "care", now_secs() - 60);
            let _left = leave_worker(&d, key, "care", "sleep 30", tree.path(), true).await;
            forge_round(async {
                ROUND_TARGETS.with(|t| {
                    t.borrow_mut()
                        .insert(("a".into(), "o/r".into()), target_for(&server, "a", "o/r"));
                });
                let taken = d.adopt_runs(&config, &no_homes()).await;
                assert_eq!(taken.reattached, 1, "{taken:?}");
                assert!(hub.is_running(key));
                hub.stop(key);
            })
            .await;
        }

        // 4) Unreachable forge / missing target on restart must NOT adopt unverified care worker.
        {
            let dir = tempfile::tempdir_in("/tmp").unwrap();
            let tree = tempfile::tempdir().unwrap();
            let (hub, _rx) = fast(100_000, 1);
            let d = bare_dispatcher(dir.path(), Arc::clone(&hub));
            hosted(&d);
            Book::update(&d.state_dir, |book| {
                book.apply(
                    "a",
                    "o/r",
                    &[care_order::Change::Started(CareOrder {
                        number: 42,
                        author: "alice".into(),
                        head_branch: "alice/fix-42".into(),
                        merge_by: MergeBy::Person,
                    })],
                    now_secs(),
                )
            })
            .unwrap();
            old_lease(&d, key, "care", now_secs() - 60);
            let _left = leave_worker(&d, key, "care", "sleep 30", tree.path(), true).await;
            let taken = d.adopt_runs(&Config::default(), &no_homes()).await;
            assert_eq!(taken.dropped, 1, "{taken:?}");
            assert!(!hub.is_running(key));
            assert!(
                Book::load(&d.state_dir).is_active(key),
                "book entry stays intact until forge is reachable"
            );
        }

        // 2) Withdrawn care order (absent from book) is dropped and killed on restart.
        {
            let dir = tempfile::tempdir_in("/tmp").unwrap();
            let tree = tempfile::tempdir().unwrap();
            let (hub, _rx) = fast(100_000, 1);
            let d = bare_dispatcher(dir.path(), Arc::clone(&hub));
            hosted(&d);
            old_lease(&d, key, "care", now_secs() - 60);
            let _left = leave_worker(&d, key, "care", "sleep 30", tree.path(), true).await;
            let taken = d.adopt_runs(&Config::default(), &no_homes()).await;
            assert_eq!(taken.dropped, 1, "{taken:?}");
            assert!(!hub.is_running(key));
        }

        // 3) Care order withdrawn on the forge during downtime is dropped on restart.
        {
            let dir = tempfile::tempdir_in("/tmp").unwrap();
            let tree = tempfile::tempdir().unwrap();
            let (hub, _rx) = fast(100_000, 1);
            let d = bare_dispatcher(dir.path(), Arc::clone(&hub));
            hosted(&d);
            let config = care_config("a", "o/r");
            Book::update(&d.state_dir, |book| {
                book.apply(
                    "a",
                    "o/r",
                    &[care_order::Change::Started(CareOrder {
                        number: 42,
                        author: "alice".into(),
                        head_branch: "alice/fix-42".into(),
                        merge_by: MergeBy::Gitoodo,
                    })],
                    now_secs(),
                )
            })
            .unwrap();
            let server = MockServer::start().await;
            save_settings(
                &d.config_dir,
                &care_settings("a", &server.uri(), "gitoodo-bot"),
            )
            .unwrap();
            mount_care_forge(&server, 42, "alice/fix-42", &[]).await;
            old_lease(&d, key, "care", now_secs() - 60);
            let _left = leave_worker(&d, key, "care", "sleep 30", tree.path(), true).await;
            forge_round(async {
                ROUND_TARGETS.with(|t| {
                    t.borrow_mut()
                        .insert(("a".into(), "o/r".into()), target_for(&server, "a", "o/r"));
                });
                let taken = d.adopt_runs(&config, &no_homes()).await;
                assert_eq!(taken.dropped, 1, "{taken:?}");
                assert!(!hub.is_running(key));
                assert!(!Book::load(&d.state_dir).is_active(key));
            })
            .await;
        }
    }

    fn git_ok(dir: &std::path::Path, args: &[&str]) -> String {
        let out = std::process::Command::new("git")
            .current_dir(dir)
            .env("GIT_AUTHOR_NAME", "Alice")
            .env("GIT_AUTHOR_EMAIL", "alice@example.com")
            .env("GIT_COMMITTER_NAME", "Alice")
            .env("GIT_COMMITTER_EMAIL", "alice@example.com")
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    }

    #[tokio::test]
    async fn care_ready_releases_merge_turn_for_other_prs() {
        let dir = tempfile::tempdir().unwrap();
        let (hub, _rx) = fast(6000, 1);
        let d = bare_dispatcher(dir.path(), hub);
        let config = care_config("a", "o/r");
        let key = "a/o/r!42";
        Book::update(&d.state_dir, |book| {
            book.apply(
                "a",
                "o/r",
                &[care_order::Change::Started(CareOrder {
                    number: 42,
                    author: "alice".into(),
                    head_branch: "alice/fix-42".into(),
                    merge_by: MergeBy::Person,
                })],
                now_secs(),
            )
        })
        .unwrap();

        let server = MockServer::start().await;
        save_settings(
            &d.config_dir,
            &care_settings("a", &server.uri(), "gitoodo-bot"),
        )
        .unwrap();
        mount_care_forge(&server, 42, "alice/fix-42", &["gitoodo:care"]).await;
        mount_green_merge_checks(&server, 42).await;

        let meta = pull_meta(key, 42, "alice/fix-42", dir.path().join("wt"));
        let mut pending = Pending {
            pull: 42,
            meta,
            spec: sh("true"),
            restarts: 0,
            attempts: 1,
            updates: 1,
            update_failures: 0,
            clock: HeadClock::default(),
            backoff: MergeRetry::default(),
            blocked: None,
            reruns: merge_block::Reruns::default(),
            since: 0,
            review_at: None,
            pr_review: None,
            approval: None,
            promise_change: None,
            in_review_flagged: false,
            wait: Default::default(),
        };

        // Simulate that the care PR previously took the repository's update slot.
        let now = std::time::Instant::now();
        let got = d.merge_turns.lock().unwrap().ask(
            ("a", "o/r"),
            &crate::dispatcher::merge_turns::plain(key),
            (now, 0),
            |_| true,
        );
        assert!(matches!(got, crate::dispatcher::merge_turns::Turn::Update));

        forge_round(async {
            ROUND_TARGETS.with(|t| {
                t.borrow_mut()
                    .insert(("a".into(), "o/r".into()), target_for(&server, "a", "o/r"));
            });
            let settled = d.try_merge(&config, &mut pending).await;
            assert!(!settled, "MergeBy::Person keeps waiting on Ready");
        })
        .await;
        d.keep_waiting(pending).await;

        // Another PR in the same repo must immediately get the update slot instead of waiting.
        let other = d.merge_turns.lock().unwrap().ask(
            ("a", "o/r"),
            &crate::dispatcher::merge_turns::plain("a/o/r#99"),
            (now, 0),
            |holder| d.awaits_merge(holder),
        );
        assert!(
            matches!(other, crate::dispatcher::merge_turns::Turn::Update),
            "Ready person PR must not hold the repository's update slot: {other:?}"
        );
    }

    #[tokio::test]
    async fn care_cleanup_merged_never_deletes_persons_local_branch() {
        let dir = tempfile::tempdir().unwrap();
        let clone = dir.path().join("repo");
        std::fs::create_dir_all(&clone).unwrap();
        git_ok(&clone, &["init", "-b", "dev"]);
        std::fs::write(clone.join("f.txt"), "base\n").unwrap();
        git_ok(&clone, &["add", "."]);
        git_ok(&clone, &["commit", "-m", "base"]);
        git_ok(&clone, &["checkout", "-b", "alice/fix-42"]);
        std::fs::write(clone.join("private.txt"), "unpublished\n").unwrap();
        git_ok(&clone, &["add", "."]);
        git_ok(&clone, &["commit", "-m", "private unpublished commit"]);
        git_ok(&clone, &["checkout", "dev"]);

        let (hub, _rx) = fast(6000, 1);
        let d = bare_dispatcher(dir.path(), hub);
        let mut config = care_config("a", "o/r");
        config.repos[0].local_path = Some(clone.display().to_string());
        let meta = pull_meta("a/o/r!42", 42, "alice/fix-42", dir.path().join("wt"));

        d.cleanup_merged(&config, &meta).await;

        let exists = std::process::Command::new("git")
            .current_dir(&clone)
            .args([
                "rev-parse",
                "--verify",
                "--quiet",
                "refs/heads/alice/fix-42",
            ])
            .status()
            .unwrap()
            .success();
        assert!(
            exists,
            "cleanup_merged must never delete the person's local branch"
        );
    }

    #[tokio::test]
    async fn care_repo_defers_bind_when_list_comments_fails() {
        let dir = tempfile::tempdir().unwrap();
        let (hub, _rx) = fast(6000, 1);
        let d = bare_dispatcher(dir.path(), hub);
        let config = care_config("a", "o/r");
        let server = MockServer::start().await;
        save_settings(
            &d.config_dir,
            &care_settings("a", &server.uri(), "gitoodo-bot"),
        )
        .unwrap();

        let pr = pull_json(42, "alice/fix-42", &["gitoodo:care"]);
        Mock::given(method("GET"))
            .and(path("/api/v1/repos/o/r/pulls"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([pr])))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v1/repos/o/r/collaborators/alice/permission"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "permission": "write"
            })))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v1/repos/o/r/issues/42/comments"))
            .respond_with(ResponseTemplate::new(500))
            .mount(&server)
            .await;

        forge_round(async {
            ROUND_TARGETS.with(|t| {
                t.borrow_mut()
                    .insert(("a".into(), "o/r".into()), target_for(&server, "a", "o/r"));
            });
            d.care_repo(&config, "a", "o/r").await;
        })
        .await;

        assert!(
            d.waiting.lock().unwrap().is_empty(),
            "PR must not be bound when list_comments fails"
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn care_retry_deferred_checks_live_forge_before_restarting() {
        let dir = tempfile::tempdir().unwrap();
        let wt = tempfile::tempdir().unwrap();
        let (hub, _rx) = fast(100_000, 2);
        let d = bare_dispatcher(dir.path(), Arc::clone(&hub));
        let config = care_config("a", "o/r");
        *d.config.last_good.lock().unwrap() = Some(config.clone());
        let key = "a/o/r!42";

        // Book still thinks the order is active (before next care_round).
        Book::update(&d.state_dir, |book| {
            book.apply(
                "a",
                "o/r",
                &[care_order::Change::Started(CareOrder {
                    number: 42,
                    author: "alice".into(),
                    head_branch: "alice/fix-42".into(),
                    merge_by: MergeBy::Person,
                })],
                now_secs(),
            )
        })
        .unwrap();

        let meta = pull_meta(key, 42, "alice/fix-42", wt.path().to_path_buf());
        let mut spec = sh("sleep 30");
        spec.cwd = wt.path().to_path_buf();
        d.deferred.lock().unwrap().push((meta, spec, 0));

        // Forge already had the care label removed.
        let server = MockServer::start().await;
        save_settings(
            &d.config_dir,
            &care_settings("a", &server.uri(), "gitoodo-bot"),
        )
        .unwrap();
        mount_care_forge(&server, 42, "alice/fix-42", &[]).await;

        forge_round(async {
            ROUND_TARGETS.with(|t| {
                t.borrow_mut()
                    .insert(("a".into(), "o/r".into()), target_for(&server, "a", "o/r"));
            });
            d.retry_deferred().await;
        })
        .await;

        assert!(
            !hub.is_running(key),
            "deferred care worker must not restart after live withdrawal"
        );
        assert!(!Book::load(&d.state_dir).is_active(key));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn care_review_feedback_does_not_restart_after_live_withdrawal() {
        let dir = tempfile::tempdir().unwrap();
        let wt = tempfile::tempdir().unwrap();
        let (hub, _rx) = fast(100_000, 2);
        let d = bare_dispatcher(dir.path(), Arc::clone(&hub));
        let config = care_config("a", "o/r");
        *d.config.last_good.lock().unwrap() = Some(config.clone());
        let key = "a/o/r!42";

        // Book still thinks the order is active.
        Book::update(&d.state_dir, |book| {
            book.apply(
                "a",
                "o/r",
                &[care_order::Change::Started(CareOrder {
                    number: 42,
                    author: "alice".into(),
                    head_branch: "alice/fix-42".into(),
                    merge_by: MergeBy::Person,
                })],
                now_secs(),
            )
        })
        .unwrap();

        let meta = pull_meta(key, 42, "alice/fix-42", wt.path().to_path_buf());
        let mut spec = sh("sleep 30");
        spec.cwd = wt.path().to_path_buf();
        d.waiting.lock().unwrap().push(Pending {
            pull: 42,
            meta,
            spec,
            restarts: 0,
            attempts: 0,
            updates: 0,
            update_failures: 0,
            clock: HeadClock::default(),
            backoff: MergeRetry::default(),
            blocked: None,
            reruns: merge_block::Reruns::default(),
            since: 0,
            review_at: None,
            pr_review: None,
            approval: None,
            promise_change: None,
            in_review_flagged: false,
            wait: Default::default(),
        });

        // Forge has review feedback from a trusted reviewer, AND the care label was removed.
        let server = MockServer::start().await;
        save_settings(
            &d.config_dir,
            &care_settings("a", &server.uri(), "gitoodo-bot"),
        )
        .unwrap();
        mount_care_forge(&server, 42, "alice/fix-42", &[]).await;
        Mock::given(method("GET"))
            .and(path("/api/v1/repos/o/r/pulls/42/reviews"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([{
                "id": 10,
                "user": { "login": "alice" },
                "body": "Please fix this",
                "state": "REQUEST_CHANGES",
                "submitted_at": "2026-11-28T11:00:00Z"
            }])))
            .mount(&server)
            .await;

        forge_round(async {
            ROUND_TARGETS.with(|t| {
                t.borrow_mut()
                    .insert(("a".into(), "o/r".into()), target_for(&server, "a", "o/r"));
            });
            d.retry_waiting_list().await;
        })
        .await;

        assert!(
            !hub.is_running(key),
            "review feedback must not restart worker when care label was withdrawn"
        );
        assert!(!Book::load(&d.state_dir).is_active(key));
        assert!(d.waiting.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn care_stop_keeps_remote_run_and_lease_when_satellite_unreachable() {
        let dir = tempfile::tempdir().unwrap();
        let (hub, _rx) = fast(6000, 1);
        let d = bare_dispatcher(dir.path(), hub);
        let key = "a/o/r!42";
        old_lease(&d, key, "care", now_secs());
        let meta = pull_meta(key, 42, "alice/fix-42", dir.path().join("wt"));
        d.remote_map().insert(
            key.to_owned(),
            super::super::RemoteRun {
                host: "sat-offline".into(),
                meta,
                spec: sh("sleep 30"),
                cwd: "/tmp/wt".into(),
                restarts: 0,
                exited: false,
                started_at: now_secs() - 10,
                adopted_at: 0,
            },
        );

        d.stop_care("a", "o/r", key, 42, EndReason::Withdrawn).await;

        assert!(
            !d.remote_map()[key].exited,
            "unreachable satellite must not be marked exited"
        );
        let leased = d
            .with_leases(|store| store.get(key).is_some())
            .unwrap_or(false);
        assert!(
            leased,
            "lease must stay held until satellite confirms worker stop"
        );
    }

    #[tokio::test]
    async fn care_worktree_ignores_unpublished_local_commits_on_persons_branch() {
        let dir = tempfile::tempdir().unwrap();
        let remote = dir.path().join("remote.git");
        let clone = dir.path().join("clone");
        let wt = dir.path().join("wt");
        std::fs::create_dir_all(&remote).unwrap();
        std::fs::create_dir_all(&clone).unwrap();
        git_ok(&remote, &["init", "--bare", "-b", "dev"]);
        git_ok(&clone, &["init", "-b", "dev"]);
        git_ok(
            &clone,
            &["remote", "add", "origin", remote.to_str().unwrap()],
        );
        std::fs::write(clone.join("f.txt"), "base\n").unwrap();
        git_ok(&clone, &["add", "."]);
        git_ok(&clone, &["commit", "-m", "base"]);
        git_ok(&clone, &["push", "-u", "origin", "dev"]);

        // Person creates PR branch and pushes commit 1.
        git_ok(&clone, &["checkout", "-b", "alice/fix-42"]);
        std::fs::write(clone.join("pr.txt"), "published\n").unwrap();
        git_ok(&clone, &["add", "."]);
        git_ok(&clone, &["commit", "-m", "published commit"]);
        let published_sha = git_ok(&clone, &["rev-parse", "HEAD"]);
        git_ok(&clone, &["push", "-u", "origin", "alice/fix-42"]);

        // Person adds an unpublished local commit on the same branch and switches back to dev.
        std::fs::write(clone.join("secret.txt"), "private\n").unwrap();
        git_ok(&clone, &["add", "."]);
        git_ok(&clone, &["commit", "-m", "private unpublished commit"]);
        git_ok(&clone, &["checkout", "dev"]);

        // Simulate ensure_worktree's care checkout path: create worktree from origin/alice/fix-42.
        let (hub, _rx) = fast(6000, 1);
        let d = bare_dispatcher(dir.path(), hub);
        let mut config = care_config("a", "o/r");
        config.repos[0].local_path = Some(clone.display().to_string());
        let meta = pull_meta("a/o/r!42", 42, "alice/fix-42", wt.clone());

        // Fetch remote branch as ensure_worktree does, then run care worktree creation helper.
        git_ok(
            &clone,
            &[
                "fetch",
                "origin",
                "+refs/heads/alice/fix-42:refs/remotes/origin/alice/fix-42",
            ],
        );
        Dispatcher::create_worktree_in_clone(
            &clone,
            &wt,
            "alice/fix-42",
            "dev",
            &meta.key,
            true,
            true,
            None,
            &d.state_dir,
        )
        .unwrap();

        let wt_head = git_ok(&wt, &["rev-parse", "HEAD"]);
        assert_eq!(
            wt_head, published_sha,
            "care worktree must start at forge head, never at unpublished local commit"
        );
        assert!(
            !wt.join("secret.txt").exists(),
            "unpublished local file must not appear in care worktree"
        );
    }

    #[tokio::test]
    async fn care_honors_the_update_ban_on_the_pull_requests_base() {
        let dir = tempfile::tempdir().unwrap();
        let (hub, _rx) = fast(6000, 1);
        let d = bare_dispatcher(dir.path(), hub);

        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/v1/repos/o/r/pulls/42"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "number": 42,
                "state": "open",
                "head": { "ref": "alice/fix-42", "sha": "h1" },
                "base": { "ref": "main", "sha": "b1" }
            })))
            .mount(&server)
            .await;

        use base64::Engine as _;
        use wiremock::matchers::query_param;
        Mock::given(method("GET"))
            .and(path("/api/v1/repos/o/r/contents/.gitoodo/pr-care.md"))
            .and(query_param("ref", "main"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "type": "file", "sha": "rules",
                "content": base64::engine::general_purpose::STANDARD.encode("## Base branch updates\nnever\n")
            })))
            .expect(1)
            .mount(&server).await;
        let mut config = care_config("care-base", "o/r");
        config.repos[0].integration_branch = Some("develop".into());
        config.dispatch.base_branch = "develop".into();
        let mut target = target_for(&server, "care-base", "o/r");
        target.config = config.repos[0].clone();
        let mut meta = pull_meta(
            "care-base/o/r!42",
            42,
            "alice/fix-42",
            dir.path().join("wt"),
        );
        meta.account_id = "care-base".into();
        let mut pending = Pending {
            pull: 42,
            meta,
            spec: sh("true"),
            restarts: 0,
            attempts: 1,
            updates: 0,
            update_failures: 0,
            clock: HeadClock::default(),
            backoff: MergeRetry::default(),
            blocked: None,
            reruns: merge_block::Reruns::default(),
            since: 0,
            review_at: None,
            pr_review: None,
            approval: None,
            promise_change: None,
            in_review_flagged: false,
            wait: Default::default(),
        };
        assert!(
            d.update_behind(
                &config,
                &target,
                &mut pending,
                gitoodo_core::orchestration::dispatch::merge::UpdateKind::Rebase
            )
            .await
        );
        assert_eq!(pending.updates, 0);
    }
}
