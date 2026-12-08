//! Review feedback back to the worker (#1567, `docs/orchestrator/dispatcher.md`, "Review
//! feedback"). While the dispatcher waits for a worker's pull request to merge, it reads the
//! reviews, line comments and conversation comments about once a minute. New points of trusted
//! people restart the worker on the same branch with a fresh brief that lists them
//! ([`gitoodo_core::review_feedback`]); after [`gitoodo_core::review_feedback::MAX_ROUNDS`]
//! rounds the person is asked whether the worker goes on. Points of anyone else are counted,
//! never handed over.

use super::{Dispatcher, LOCAL, Meta, Pending, now_secs};
use crate::pty_host::SpawnSpec;
use gitoodo_core::alerts::AlertKind;
use gitoodo_core::orchestration::config::Config;
use gitoodo_core::review_feedback::{self, Note, Step};
use std::time::{Duration, Instant};

/// How often the review feedback of a waiting pull request is read.
const REVIEW_RECHECK: Duration = Duration::from_secs(60);

impl Dispatcher {
    /// Reads the review feedback of `pending` when due and acts on it: `true` when the entry is
    /// settled (the worker restarted for the feedback, or a person was asked).
    pub(super) async fn review_round(&self, config: &Config, pending: &mut Pending) -> bool {
        let now = Instant::now();
        if pending.review_at.is_some_and(|at| now < at) {
            return false;
        }
        pending.review_at = Some(now + REVIEW_RECHECK);
        let meta = pending.meta.clone();
        let Ok(target) = self.target_for(config, &meta.account_id, &meta.repo).await else {
            return false;
        };
        let items = match target
            .adapter
            .review_feedback(&target.repo, pending.pull)
            .await
        {
            Ok(items) => items,
            Err(err) => {
                tracing::info!(event = "dispatch.review_unread", issue = %meta.key, pull = pending.pull, error = %err, "review feedback not read");
                return false;
            }
        };
        let stored =
            review_feedback::get(&self.state_dir, &meta.key).filter(|n| n.pull == pending.pull);
        if stored.as_ref().is_some_and(|n| n.manual) {
            return false;
        }
        let trusted = gitoodo_core::orchestration::intake::trusted_people(
            &target,
            config,
            items.iter().map(|i| i.author.as_str()),
        )
        .await;
        let is_trusted = |login: &str| trusted.contains(&login.to_ascii_lowercase());
        let mut sorted = review_feedback::sort(&items, stored.as_ref(), pending.since, &is_trusted);
        // `/gitoodo review` asks for the pull request review again (#2386), never for work.
        let commands = std::mem::take(&mut sorted.commands);
        self.review_commands(config, &target, pending, commands)
            .await;
        let mut note = stored.clone().unwrap_or_else(|| Note {
            pull: pending.pull,
            at: now_secs(),
            ..Note::default()
        });
        if let Some(id) = note.asked.clone() {
            // The rounds question was asked: its answer decides whether rounds go on.
            if let Some(go_on) = self.rounds_answer(&target, config, meta.work(), &id).await {
                tracing::info!(event = "dispatch.review_answered", issue = %meta.key, go_on, "the person answered the review rounds question");
                note = review_feedback::answered(note, go_on, now_secs());
            }
        }
        let (mut note, step) = review_feedback::advance(note, sorted, now_secs());
        if stored.as_ref() != Some(&note) {
            self.store_review(&meta, note.clone());
        }
        match step {
            Step::Wait => false,
            Step::Round { round } => {
                tracing::info!(event = "dispatch.review_round", issue = %meta.key, pull = pending.pull, round, points = note.open.len(), "review feedback goes back to the worker");
                let spec = self.review_spec(config, &meta, &pending.spec).await;
                // A review round is no failed attempt: it does not use up the restarts.
                self.restart_or_stall(config, meta, spec, pending.restarts.saturating_sub(1))
                    .await;
                true
            }
            Step::Ask => {
                let id = review_feedback::question_id(pending.pull, note.seen.len());
                tracing::info!(event = "dispatch.review_rounds_out", issue = %meta.key, pull = pending.pull, rounds = note.rounds, "review rounds ran out; the person is asked");
                if self.ask_rounds(&target, config, &meta, &note, &id).await {
                    note.asked = Some(id);
                    self.store_review(&meta, note);
                }
                self.needs_human(&meta, "review feedback after the last round")
                    .await
            }
        }
    }

    /// Drops the review note and the pull request review's record of `meta` (its pull request
    /// merged).
    pub(super) fn forget_review(&self, meta: &Meta) {
        if let Err(err) = review_feedback::clear(&self.state_dir, &meta.key) {
            tracing::warn!(event = "dispatch.review_note_unwritable", issue = %meta.key, error = %err, "review note not writable");
        }
        if let Err(err) = gitoodo_core::pr_review::store::clear(&self.state_dir, &meta.key) {
            tracing::warn!(event = "dispatch.pr_review_unwritable", issue = %meta.key, error = %err, "review record not writable");
        }
        if let Err(err) =
            gitoodo_core::pr_review::rerun::clear(&self.state_dir, &meta.key, now_secs())
        {
            tracing::warn!(event = "dispatch.pr_review_unwritable", issue = %meta.key, error = %err, "review reruns not writable");
        }
    }

    pub(super) fn store_review(&self, meta: &Meta, note: Note) {
        if let Err(err) = review_feedback::put(&self.state_dir, &meta.key, note) {
            tracing::warn!(event = "dispatch.review_note_unwritable", issue = %meta.key, error = %err, "review note not writable");
        }
    }

    /// The person's answer on the rounds question `id` of issue `number`, if any.
    async fn rounds_answer(
        &self,
        target: &gitoodo_core::orchestration::Target,
        config: &Config,
        work: gitoodo_core::work_key::WorkItem,
        id: &str,
    ) -> Option<bool> {
        let comments = target
            .adapter
            .list_comments(&target.repo, work.number(), work.kind())
            .await
            .ok()?;
        let trusted = gitoodo_core::orchestration::intake::trusted_people(
            target,
            config,
            comments.iter().map(|c| c.author.as_str()),
        )
        .await;
        review_feedback::answer_of(&comments, id, &|login| {
            trusted.contains(&login.to_ascii_lowercase())
        })
    }

    /// Posts the rounds question `id` on the issue of `meta`; `true` once it is there.
    pub(super) async fn ask_rounds(
        &self,
        target: &gitoodo_core::orchestration::Target,
        config: &Config,
        meta: &Meta,
        note: &Note,
        id: &str,
    ) -> bool {
        let title = target
            .adapter
            .get_issue(&target.repo, meta.number, meta.kind())
            .await
            .map(|i| format!("{}\n\n{}", i.title, i.body))
            .unwrap_or_default();
        let to = match config
            .repo(&meta.account_id, &meta.repo)
            .and_then(|r| r.human.clone())
        {
            Some(human) => human,
            None => target
                .adapter
                .current_user()
                .await
                .map(|u| u.login)
                .unwrap_or_default(),
        };
        let locale = config.forge_locale(&meta.account_id, &meta.repo, &title);
        let block = match review_feedback::question(note, id, &to, locale) {
            Ok(block) => block,
            Err(err) => {
                tracing::error!(event = "dispatch.review_ask_failed", issue = %meta.key, error = %err, "review rounds question not rendered");
                return false;
            }
        };
        match crate::ask_cmd::post_block(&meta.key, &block).await {
            Ok(()) => {
                self.alert(
                    AlertKind::Question,
                    meta,
                    "review feedback after the last round: the person is asked",
                );
                true
            }
            Err(err) => {
                tracing::warn!(event = "dispatch.review_ask_failed", issue = %meta.key, error = %err, "review rounds question not posted");
                false
            }
        }
    }

    /// The spawn of the worker restarted for review feedback: a fresh brief that lists the open
    /// points, at the place the worker ran. Without the issue the earlier spawn is kept; the
    /// worker then reads the points with `gitoodo worker context`.
    pub(super) async fn review_spec(
        &self,
        config: &Config,
        meta: &Meta,
        earlier: &SpawnSpec,
    ) -> SpawnSpec {
        let place = self
            .remote_map()
            .get(&meta.key)
            .map_or_else(|| LOCAL.to_owned(), |r| r.host.clone());
        let Ok(target) = self.target_for(config, &meta.account_id, &meta.repo).await else {
            return earlier.clone();
        };
        let Ok(issue) = target
            .adapter
            .get_issue(&target.repo, meta.number, meta.kind())
            .await
        else {
            return earlier.clone();
        };
        let brief = self.brief_for(config, meta, &issue, &place).await;
        self.spec_on(config, meta, &issue.title, &brief, &place)
            .unwrap_or_else(|_| earlier.clone())
    }
}
