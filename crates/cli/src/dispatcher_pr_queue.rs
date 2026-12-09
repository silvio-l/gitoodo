//! The pull requests that wait for their merge, in one order, and why each waits
//! (`docs/orchestrator/dispatcher.md`, "Pull requests before new work").
//!
//! - Order: [`pr_queue`] ranks them by the issue's priority, the repository's weight, the
//!   waiting time and the key. The merge round goes through them in it, a free review slot goes
//!   to the first that wants one ([`Dispatcher::review_may_start`]), a free update turn to the
//!   first that is behind (`merge_turns`).
//! - Finish before start: a review that waits for a slot holds that slot back from new workers
//!   ([`Dispatcher::review_hold`]), whatever the priorities; `max_workers`, the machine's own
//!   maximum and the agents' limits stay as they are.
//! - Visible: each round's reason per pull request goes to [`pr_queue::FILE_NAME`], which the
//!   classifier hands to the app with the read model, and a changed reason is logged once
//!   (`dispatch.pr_wait`).

use super::{Dispatcher, Pending, now_secs, pr_review_runs};
use gitoodo_core::orchestration::catalog;
use gitoodo_core::orchestration::config::Config;
use gitoodo_core::orchestration::dispatch::pr_queue::{self, Rank, Reason};
use gitoodo_core::orchestration::read_model::ReadModel;
use std::collections::{BTreeMap, HashMap};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

/// How long a review that did not get a slot counts as waiting for one after it last asked: the
/// review step looks again every 30 seconds, so a review that no longer asks soon frees what it
/// held back.
const WANT_FOR: Duration = Duration::from_secs(90);

/// The dispatcher's side of the order of waiting pull requests.
#[derive(Debug, Default)]
pub(super) struct PrQueue {
    /// Each issue's priority by work key, from the read model of the last push round.
    priorities: Mutex<HashMap<String, u32>>,
    /// The reviews that want a slot and did not get one, with their rank and last ask.
    wanted: Mutex<HashMap<String, (Rank, Instant)>>,
    /// The waits as last written (read from the file on first use).
    waits: Mutex<Option<pr_queue::Waits>>,
}

/// Why one waiting pull request waits this round.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(super) struct PendingWait {
    /// This round's reason, with the issue number ahead of it for [`Reason::UpdateTurn`].
    pub(super) now: Option<(Reason, Option<u64>)>,
    /// The review step's reason, kept as long as its last answer holds.
    pub(super) review: Option<Reason>,
}

impl PendingWait {
    pub(super) fn set(&mut self, reason: Reason) {
        self.now = Some((reason, None));
    }
}

/// The issue number of work key `key` (`<account>/<owner/repo>#<n>`).
fn number_of(key: &str) -> Option<u64> {
    gitoodo_core::work_key::WorkKey::parse(key).map(|k| k.number())
}

impl Dispatcher {
    /// Keeps each issue's priority of `model` for the order of the waiting pull requests.
    pub(super) fn note_priorities(&self, config: &Config, model: &ReadModel) {
        let priorities = model
            .repos
            .iter()
            .flat_map(|repo| {
                repo.issues.iter().map(move |issue| {
                    let key = format!("{}/{}#{}", repo.account_id, repo.full_name, issue.number);
                    let labels = config.profile.labels(&issue.labels);
                    (
                        key,
                        catalog::issue_priority(labels.iter().map(String::as_str)),
                    )
                })
            })
            .collect();
        *self
            .pr_queue
            .priorities
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = priorities;
    }

    /// The place of `pending` in the order: the priority from the read model (else from the
    /// labels it started with, else the default), its repository's weight and its wait.
    pub(super) fn pr_rank(&self, config: &Config, pending: &Pending) -> Rank {
        let meta = &pending.meta;
        let known = self
            .pr_queue
            .priorities
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&meta.key)
            .copied();
        let priority = known.unwrap_or_else(|| {
            let labels = config.profile.labels(&meta.model_labels);
            catalog::issue_priority(labels.iter().map(String::as_str))
        });
        Rank {
            priority,
            weight: config
                .repo(&meta.account_id, &meta.repo)
                .map(|c| c.weight)
                .unwrap_or_default(),
            since: pending.since,
            key: meta.key.clone(),
        }
    }

    /// The reviews that want a slot now, in no order.
    fn wanted_reviews(&self) -> Vec<Rank> {
        let now = Instant::now();
        let mut wanted = self
            .pr_queue
            .wanted
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        wanted.retain(|_, (_, asked)| now.saturating_duration_since(*asked) < WANT_FOR);
        wanted.values().map(|(rank, _)| rank.clone()).collect()
    }

    /// The review of `rank` wants a slot and did not get one.
    pub(super) fn want_review(&self, rank: &Rank) {
        self.pr_queue
            .wanted
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(rank.key.clone(), (rank.clone(), Instant::now()));
    }

    /// The review of `key` started, or its pull request no longer waits.
    pub(super) fn unwant_review(&self, key: &str) {
        self.pr_queue
            .wanted
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(key);
    }

    /// Whether the review of `rank` may take a slot now: fewer reviews that rank before it want
    /// one than there are free (`max_workers` and this computer's maximum, reviews included).
    pub(super) fn review_may_start(&self, config: &Config, rank: &Rank) -> bool {
        let global = config
            .dispatch
            .max_workers
            .max(1)
            .saturating_sub(self.global_count());
        let local = pr_review_runs::local_review_cap(config)
            .saturating_sub(self.hub.local_count() + pr_review_runs::running_count());
        pr_queue::may_take(rank, &self.wanted_reviews(), global.min(local), now_secs())
    }

    /// The slots that reviews waiting for one hold back from new workers (finish before start):
    /// `(total, this computer)`. Reviews run on this computer, so the whole count holds back
    /// its places; of the total only as many as this computer could take now, so a worker
    /// machine that no review can use keeps starting new work.
    pub(super) fn review_hold(&self, config: &Config) -> (u32, u32) {
        let wanted = u32::try_from(self.wanted_reviews().len()).unwrap_or(u32::MAX);
        if wanted == 0 {
            return (0, 0);
        }
        let room = pr_review_runs::local_review_cap(config)
            .saturating_sub(self.hub.local_count() + pr_review_runs::running_count());
        (wanted.min(room), wanted)
    }

    /// Writes why each waiting pull request waits after a merge round, and logs each new or
    /// changed reason once (`dispatch.pr_wait`), also those the steps hold without a log line
    /// of their own.
    pub(super) fn publish_pr_waits(&self) {
        let current: BTreeMap<String, (Reason, Option<u64>)> = self
            .waiting
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .filter_map(|p| p.wait.now.map(|wait| (p.meta.key.clone(), wait)))
            .collect();
        let mut last = self
            .pr_queue
            .waits
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let previous = last
            .get_or_insert_with(|| pr_queue::load(&self.state_dir))
            .clone();
        let (next, changed) = pr_queue::advance(&previous, &current, now_secs());
        for key in &changed {
            let wait = &next[key];
            tracing::info!(event = "dispatch.pr_wait", issue = %key, reason = ?wait.reason, behind = ?wait.behind, "the pull request waits for its merge");
        }
        if next != previous
            && let Err(err) = pr_queue::save(&self.state_dir, &next)
        {
            tracing::warn!(event = "dispatch.pr_wait_unwritable", error = %err, "pull request waits not saved");
        }
        *last = Some(next);
    }
}

/// The reason of an update turn that waits for `holder`.
pub(super) fn turn_wait(holder: &str) -> (Reason, Option<u64>) {
    (Reason::UpdateTurn, number_of(holder))
}

#[cfg(test)]
mod tests {
    use super::super::state_merge_tests::{bare_dispatcher, fast, meta, sh};
    use super::super::{LOCAL, Limits, merge_block};
    use super::*;
    use gitoodo_core::agent::AgentKind;
    use gitoodo_core::orchestration::config::RepoWeight;
    use gitoodo_core::orchestration::dispatch::host::Constraint;
    use gitoodo_core::orchestration::dispatch::merge::{HeadClock, MergeRetry};

    fn rank(key: &str, priority: u32) -> Rank {
        Rank {
            priority,
            weight: RepoWeight::Normal,
            since: now_secs(),
            key: key.to_owned(),
        }
    }

    fn pending(key: &str) -> Pending {
        Pending {
            meta: meta(key),
            spec: sh("true"),
            restarts: 0,
            pull: 3,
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
            wait: PendingWait::default(),
        }
    }

    /// Regression: a review shared the slots with new workers and only got what the fair share
    /// of the starts left over, so pull requests sat in review while new workers started.
    #[test]
    fn a_waiting_review_gets_the_free_slot_before_a_new_worker() {
        let dir = tempfile::tempdir().unwrap();
        let (hub, _rx) = fast(100_000, 1);
        let d = bare_dispatcher(dir.path(), hub);
        let mut config = Config::default();
        config.dispatch.max_workers = 1;
        let limits = Limits::from(&config.dispatch);
        let new_work = |d: &Dispatcher| {
            d.host_for(
                &config,
                &limits,
                AgentKind::ClaudeCode,
                false,
                &Constraint::default(),
                (false, false),
            )
        };
        assert_eq!(new_work(&d).as_deref(), Ok(LOCAL), "the slot is free");
        // A review of the lowest priority still comes first.
        d.want_review(&rank("a/o/r#1", 3));
        assert_eq!(d.review_hold(&config), (1, 1));
        assert!(new_work(&d).is_err(), "the free slot is the review's");
        d.unwant_review("a/o/r#1");
        assert_eq!(new_work(&d).as_deref(), Ok(LOCAL), "the review started");
    }

    #[test]
    fn the_best_ranked_review_takes_the_one_free_slot() {
        let dir = tempfile::tempdir().unwrap();
        let (hub, _rx) = fast(100_000, 1);
        let d = bare_dispatcher(dir.path(), hub);
        let mut config = Config::default();
        config.dispatch.max_workers = 1;
        let low = rank("a/o/r#1", 3);
        let urgent = rank("a/o/r#2", 0);
        d.want_review(&low);
        d.want_review(&urgent);
        assert!(
            !d.review_may_start(&config, &low),
            "the p0 review wants it too"
        );
        assert!(d.review_may_start(&config, &urgent));
        config.dispatch.max_workers = 2;
        assert!(d.review_may_start(&config, &low), "a slot for each");
    }

    #[test]
    fn the_merge_round_ranks_by_the_read_model_priority() {
        let dir = tempfile::tempdir().unwrap();
        let (hub, _rx) = fast(100_000, 1);
        let d = bare_dispatcher(dir.path(), hub);
        let config = Config::default();
        let model: ReadModel = serde_json::from_value(serde_json::json!({
            "polled_at": null,
            "repos": [{"account_id": "a", "full_name": "o/r", "state": "active", "issues": [
                {"number": 1, "title": "t", "html_url": "u", "labels": ["priority:p0"],
                 "readiness": "in-review", "dependencies": [], "cycle": false, "score": 0},
            ]}]
        }))
        .unwrap();
        d.note_priorities(&config, &model);
        assert_eq!(d.pr_rank(&config, &pending("a/o/r#1")).priority, 0);
        assert_eq!(
            d.pr_rank(&config, &pending("a/o/r#2")).priority,
            catalog::PRIORITY_DEFAULT,
            "not in the model: the default"
        );
    }

    #[test]
    fn the_waits_reach_the_file_and_go_when_settled() {
        let dir = tempfile::tempdir().unwrap();
        let (hub, _rx) = fast(100_000, 1);
        let d = bare_dispatcher(dir.path(), hub);
        let mut waiting = pending("a/o/r#4");
        waiting.wait.now = Some(turn_wait("a/o/r#3"));
        d.waiting.lock().unwrap().push(waiting);
        d.publish_pr_waits();
        let waits = pr_queue::load(&d.state_dir);
        assert_eq!(waits["a/o/r#4"].reason, Reason::UpdateTurn);
        assert_eq!(waits["a/o/r#4"].behind, Some(3));
        d.waiting.lock().unwrap().clear();
        d.publish_pr_waits();
        assert!(pr_queue::load(&d.state_dir).is_empty(), "settled: gone");
    }
}
