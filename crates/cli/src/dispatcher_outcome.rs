//! Why the runs of an issue ended without a pull request ([`NoResultReason`]): what the run
//! showed is noted while it happens, and taken when the issue stalls with `no_result`, so the
//! stall record, the log, the app and the resolver's question can say more than "no result".
//!
//! * a delivery `gitoodo worker pr|push` refused, until a later one went through
//!   ([`Outcomes::refused`], from the worker broker);
//! * a wait for a busy resource refused at the limit of waits, from the broker or with a worker
//!   machine's hand-back ([`Outcomes::wait_limit`]);
//! * an exit right after the run's start or restart ([`Outcomes::exited`], `on_exit`);
//! * the end of an idle worker's screen: still waiting for its own background work, or a question
//!   asked in its text ([`gitoodo_core::stall::idle_reason`], `Hub::check`);
//! * else whether the run changed anything against the base (`idle_done`).
//!
//! A delivery Gitoodo refused and a failed restart are Gitoodo's own stops
//! ([`NoResultReason::gitoodo_side`]): they do not count toward the resolver's "stuck again" rule.
//! Everything is kept per run (`run_id`): a note from an earlier run never explains a later one.
//! A worker machine reports neither its screen nor its worktree here, so its idle ends carry a
//! reason only when its delivery was refused or it exited at once.

use super::{Dispatcher, Hub, Meta, Running};
use gitoodo_core::stall::{NoResultReason, QUICK_EXIT_SECS};
use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};

/// What one run of an issue showed so far.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Facts {
    run_id: String,
    /// The last refusal of a delivery in this run; a delivery that went through clears it.
    refused: Option<String>,
    /// The resource whose wait this run was refused at the limit of waits.
    wait_limit: Option<String>,
    /// Unix seconds the run's agent last exited, the start of the next attempt's time.
    last_exit: Option<i64>,
    /// What the end of the run showed, when it showed something.
    noted: Option<(NoResultReason, Option<String>)>,
    /// The end of the agent's last message as its hooks reported it, one line: the detail of a
    /// reason that has none of its own.
    said: Option<String>,
}

/// The facts of every issue whose run is under way or just ended, keyed like the leases.
#[derive(Debug, Default)]
pub(crate) struct Outcomes {
    facts: Mutex<HashMap<String, Facts>>,
}

impl Outcomes {
    /// Changes the facts of `key`'s run `run_id`, starting afresh for a new run.
    fn with<R>(&self, key: &str, run_id: &str, change: impl FnOnce(&mut Facts) -> R) -> R {
        let mut all = self.facts.lock().unwrap_or_else(PoisonError::into_inner);
        let facts = all.entry(key.to_owned()).or_default();
        if facts.run_id != run_id {
            *facts = Facts {
                run_id: run_id.to_owned(),
                ..Facts::default()
            };
        }
        change(facts)
    }

    /// `gitoodo worker pr|push` of run `run_id` refused the delivery with `message`.
    pub(crate) fn refused(&self, key: &str, run_id: &str, message: &str) {
        self.with(key, run_id, |f| f.refused = Some(message.to_owned()));
    }

    /// A delivery of run `run_id` went through: an earlier refusal no longer explains anything.
    pub(crate) fn delivered(&self, key: &str, run_id: &str) {
        self.with(key, run_id, |f| f.refused = None);
    }

    /// A wait of run `run_id` for the busy resource `name` was refused at the limit of waits.
    pub(crate) fn wait_limit(&self, key: &str, run_id: &str, name: &str) {
        self.with(key, run_id, |f| f.wait_limit = Some(name.to_owned()));
    }

    /// The agent of run `run_id` exited at `now` (unix seconds) without a pull request; the run
    /// started at `started` (unix seconds, 0 when unknown). Notes [`NoResultReason::StartFailed`]
    /// when this attempt lived less than [`QUICK_EXIT_SECS`] since the run's start or its last
    /// exit, and forgets an earlier note otherwise. Returns what it noted.
    pub(crate) fn exited(
        &self,
        key: &str,
        run_id: &str,
        started: i64,
        now: i64,
    ) -> Option<NoResultReason> {
        self.with(key, run_id, |f| {
            let since = f.last_exit.unwrap_or(started).max(started);
            f.last_exit = Some(now);
            let quick = since > 0 && now.saturating_sub(since) < QUICK_EXIT_SECS;
            f.noted = quick.then_some((NoResultReason::StartFailed, None));
            quick.then_some(NoResultReason::StartFailed)
        })
    }

    /// The end of run `run_id` showed `reason` (with the line behind it); replaces an earlier
    /// note of the same run.
    pub(crate) fn note(
        &self,
        key: &str,
        run_id: &str,
        reason: NoResultReason,
        detail: Option<String>,
    ) {
        self.with(key, run_id, |f| f.noted = Some((reason, detail)));
    }

    /// The agent of run `run_id` last said `message` (its hooks, `hook_payload::message_tail`).
    pub(crate) fn said(&self, key: &str, run_id: &str, message: &str) {
        let line = gitoodo_core::stall::detail_line(message);
        self.with(key, run_id, |f| f.said = line);
    }

    /// Whether run `run_id` has a note or a refusal already.
    pub(crate) fn known(&self, key: &str, run_id: &str) -> bool {
        self.with(key, run_id, |f| {
            f.refused.is_some() || f.wait_limit.is_some() || f.noted.is_some()
        })
    }

    /// Why run `run_id` of `key` ended without a pull request, without forgetting it: a refused
    /// delivery first (the worker had work), then a wait refused at the limit of waits, else what
    /// its end showed.
    pub(crate) fn peek(&self, key: &str, run_id: &str) -> Option<(NoResultReason, Option<String>)> {
        self.with(key, run_id, |f| {
            f.refused
                .clone()
                .map(|refusal| (NoResultReason::DeliveryRefused, Some(refusal)))
                .or_else(|| {
                    f.wait_limit
                        .clone()
                        .map(|name| (NoResultReason::WaitLimit, Some(name)))
                })
                .or_else(|| {
                    f.noted
                        .clone()
                        .map(|(reason, detail)| (reason, detail.or_else(|| f.said.clone())))
                })
        })
    }

    /// [`Self::peek`], and the facts of `key` are gone: its stall is recorded.
    pub(crate) fn take(&self, key: &str, run_id: &str) -> Option<(NoResultReason, Option<String>)> {
        let found = self.peek(key, run_id);
        self.facts
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(key);
        found
    }
}

impl Hub {
    /// `gitoodo worker pr|push` of `meta`'s run refused the delivery with `message`.
    pub(crate) fn mark_refused(&self, meta: &Meta, message: &str) {
        self.outcomes.refused(&meta.key, &meta.run_id, message);
    }

    /// A wait of `meta`'s run for the busy resource `name` was refused at the limit of waits.
    pub(crate) fn mark_wait_limit(&self, meta: &Meta, name: &str) {
        self.outcomes.wait_limit(&meta.key, &meta.run_id, name);
    }

    /// The idle run ends ([`super::IdleStep::End`]): notes what the end of its screen shows.
    /// What the agent's hooks told (the work they still listed, a question in its last message)
    /// goes before the screen's reading of the same.
    pub(super) fn note_idle_end(&self, run: &Running, screen: &str) {
        if let Some(message) = run.hooks.message.as_deref() {
            self.outcomes.said(&run.meta.key, &run.meta.run_id, message);
        }
        if let Some((reason, detail)) = super::hook_state::hook_reason(&run.hooks)
            .or_else(|| gitoodo_core::stall::idle_reason(screen))
        {
            self.outcomes
                .note(&run.meta.key, &run.meta.run_id, reason, detail);
        }
    }

    /// What explains `meta`'s run so far, for the log.
    pub(super) fn no_result_reason(&self, meta: &Meta) -> Option<NoResultReason> {
        self.outcomes
            .peek(&meta.key, &meta.run_id)
            .map(|(reason, _)| reason)
    }

    /// Why `meta`'s run ended without a pull request; forgotten once taken.
    pub(super) fn take_no_result(&self, meta: &Meta) -> Option<(NoResultReason, Option<String>)> {
        self.outcomes.take(&meta.key, &meta.run_id)
    }
}

impl Dispatcher {
    /// `meta`'s agent exited without a pull request (`on_exit`): notes a failed start, else
    /// whether the run changed anything. `remote`: the worktree is on a worker machine.
    pub(super) async fn note_exit(&self, meta: &Meta, remote: bool) {
        let quick = self.hub.outcomes.exited(
            &meta.key,
            &meta.run_id,
            meta.run_started_ms / 1000,
            super::now_secs(),
        );
        if quick.is_none() && !remote {
            self.note_changes(meta).await;
        }
    }

    /// The run of `meta` ended without a pull request and nothing explains it yet: notes whether
    /// its local worktree changes anything against the base ([`NoResultReason::Undelivered`])
    /// or nothing ([`NoResultReason::NoChange`]). Unknown when the worktree cannot be read.
    pub(super) async fn note_changes(&self, meta: &Meta) {
        if self.hub.outcomes.known(&meta.key, &meta.run_id) {
            return;
        }
        let Ok(config) = self.current_config() else {
            return;
        };
        let base = self.work_base(&config, meta).await;
        if base.is_empty() {
            return;
        }
        let path = meta.worktree.clone();
        let read = tokio::task::spawn_blocking(move || {
            gitoodo_core::orchestration::dispatch::worktree::changes_against(&path, &base)
        })
        .await;
        let reason = match read {
            Ok(Ok(true)) => NoResultReason::Undelivered,
            Ok(Ok(false)) => NoResultReason::NoChange,
            _ => return,
        };
        self.hub
            .outcomes
            .note(&meta.key, &meta.run_id, reason, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refused_delivery_explains_the_run_until_one_goes_through() {
        let o = Outcomes::default();
        o.refused("k", "r-1", "not delivered: the branch has no commit");
        o.note("k", "r-1", NoResultReason::NoChange, None);
        assert_eq!(
            o.peek("k", "r-1"),
            Some((
                NoResultReason::DeliveryRefused,
                Some("not delivered: the branch has no commit".into())
            ))
        );
        o.delivered("k", "r-1");
        assert_eq!(o.peek("k", "r-1"), Some((NoResultReason::NoChange, None)));
        // Taken once: the stall is recorded and nothing is left.
        assert_eq!(o.take("k", "r-1"), Some((NoResultReason::NoChange, None)));
        assert_eq!(o.peek("k", "r-1"), None);
    }

    #[test]
    fn a_wait_refused_at_the_limit_explains_the_run() {
        let o = Outcomes::default();
        o.note("k", "r-1", NoResultReason::NoChange, None);
        o.wait_limit("k", "r-1", "lab slot");
        assert!(o.known("k", "r-1"));
        assert_eq!(
            o.take("k", "r-1"),
            Some((NoResultReason::WaitLimit, Some("lab slot".into())))
        );
        // A refused delivery still comes first: the worker had work.
        o.wait_limit("k", "r-2", "lab slot");
        o.refused("k", "r-2", "refused");
        assert_eq!(
            o.peek("k", "r-2").map(|(reason, _)| reason),
            Some(NoResultReason::DeliveryRefused)
        );
    }

    #[test]
    fn a_note_of_an_earlier_run_never_explains_a_later_one() {
        let o = Outcomes::default();
        o.refused("k", "r-1", "refused");
        assert!(o.known("k", "r-1"));
        assert_eq!(o.peek("k", "r-2"), None);
        assert!(!o.known("k", "r-2"));
    }

    #[test]
    fn an_exit_right_after_the_start_or_the_last_exit_is_a_failed_start() {
        let o = Outcomes::default();
        // The first attempt worked for half an hour: no sign.
        assert_eq!(o.exited("k", "r-1", 1_000, 2_800), None);
        // Its restarts each ended within seconds (an agent that refuses to start).
        assert_eq!(
            o.exited("k", "r-1", 1_000, 2_805),
            Some(NoResultReason::StartFailed)
        );
        assert_eq!(
            o.exited("k", "r-1", 1_000, 2_810),
            Some(NoResultReason::StartFailed)
        );
        // A restart that worked for a while forgets it again.
        assert_eq!(o.exited("k", "r-1", 1_000, 2_810 + QUICK_EXIT_SECS), None);
        assert_eq!(o.peek("k", "r-1"), None);
        // A run that ended right after its own start; an unknown start says nothing.
        assert_eq!(
            o.exited("j", "r-9", 5_000, 5_030),
            Some(NoResultReason::StartFailed)
        );
        assert_eq!(o.exited("i", "r-8", 0, 5_030), None);
    }
}
