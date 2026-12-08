//! Running workers and their build output ([`gitoodo_core::hygiene::nudge`]): the dispatcher's
//! measurement of what fills the disk finds the build output of every worktree, also of those a
//! worker runs in, which the removal of build output never touches. Such a worker is reminded,
//! through the same channel as its other reminders: a line typed into its session, only at a
//! turn boundary (after its `Stop`, with no own next turn, no person typing, no background work,
//! not at its usage limit), never mid-turn. A worker that waits, is paused or idles for long
//! loses its build output directly, a running one only its incremental caches while the disk
//! runs low ([`gitoodo_core::hygiene::priority`]); it is told at its next turn boundary.

use super::{HUMAN_QUIET, Hub, Running, mono_ms, type_line};
use gitoodo_core::hygiene::nudge::{self, Disk, Last, Why};
use gitoodo_core::hygiene::priority;

/// Ticks after a turn end before a reminder is typed: room for the agent's own next turn.
pub(crate) const NOTE_GRACE_TICKS: u64 = 5;

/// What a running worker was told about its build output.
#[derive(Debug, Default)]
pub(super) struct BuildNote {
    /// The line typed at its next turn boundary.
    pending: Option<String>,
    /// The last reminder queued (rate limit, [`nudge::due`]).
    last: Option<Last>,
    /// Unix seconds the last line was typed; 0: never.
    typed_at: i64,
    /// What Gitoodo removed itself while the agent sat idle, and when.
    cleared: (u64, i64),
}

/// What the Storage page shows of a worker's reminders.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct NoteState {
    pub(crate) typed_at: i64,
    pub(crate) pending: bool,
    pub(crate) cleared: (u64, i64),
}

/// Whether a line may be typed into an issue worker now that its turn ended: none while its
/// login sits at the usage limit, a person talks to it or left text in it, it waits for its own
/// background work, or it was marked idle for a person.
pub(crate) const fn may_type(
    limited: bool,
    human: bool,
    background: bool,
    waiting_for_person: bool,
) -> bool {
    !(limited || human || background || waiting_for_person)
}

impl Hub {
    /// Queues a reminder for the worker of `key` when [`nudge::due`]: its worktree holds `bytes`
    /// of build output in `folders` (largest first), `disk` is the worktree root's volume. A
    /// reminder still waiting gets the new figures. Returns why one was queued now.
    pub(crate) fn remind_build(
        &self,
        key: &str,
        bytes: u64,
        folders: &[String],
        disk: Option<Disk>,
        now: i64,
    ) -> Option<Why> {
        let mut map = self.map();
        let run = map.get_mut(key)?;
        let note = &mut run.build;
        if note.pending.is_some() {
            if let Some(why) = nudge::due(bytes, disk, None, now) {
                note.pending = Some(nudge::reminder(bytes, folders, why));
            }
            return None;
        }
        let why = nudge::due(bytes, disk, note.last, now)?;
        note.pending = Some(nudge::reminder(bytes, folders, why));
        note.last = Some(Last {
            at: now,
            free: disk.map_or(0, |d| d.free),
        });
        Some(why)
    }

    /// The issues with a worker on this machine now.
    pub(crate) fn running_keys(&self) -> std::collections::BTreeSet<String> {
        self.map().keys().cloned().collect()
    }

    /// What the worker of `key` does now, for the order of the cleanup
    /// ([`gitoodo_core::hygiene::priority`]); `None` when none runs here.
    pub(crate) fn worker_facts(&self, key: &str) -> Option<priority::Worker> {
        self.map().get(key).map(|run| priority::Worker {
            frozen: run.worker.frozen(),
            limited: run.limited,
            waiting_for_person: run.info.idle,
            background: run.background,
            silent_secs: mono_ms().saturating_sub(run.worker.last_output_ms()) / 1000,
        })
    }

    /// Gitoodo removed `bytes` of the worker's build output while its agent waited, or its
    /// incremental caches while the disk ran low: it is told `line` at its next turn boundary,
    /// instead of a reminder still waiting.
    pub(crate) fn note_cleared(&self, key: &str, bytes: u64, line: String, now: i64) {
        if let Some(run) = self.map().get_mut(key) {
            run.build.pending = Some(line);
            run.build.cleared = (bytes, now);
        }
    }

    /// What the worker of `key` was told; `None` when none runs here.
    pub(crate) fn note_state(&self, key: &str) -> Option<NoteState> {
        self.map().get(key).map(|run| NoteState {
            typed_at: run.build.typed_at,
            pending: run.build.pending.is_some(),
            cleared: run.build.cleared,
        })
    }

    /// At a turn boundary of `run` (its `Stop` [`NOTE_GRACE_TICKS`] ago, silent since): types a
    /// waiting build-output line ([`may_type`]). The turn end is used up, as the agent starts a
    /// new turn; a later one gets the usual idle step. `true` when it typed.
    pub(super) fn deliver_build_note(
        &self,
        key: &str,
        run: &mut Running,
        now: u64,
        tick_ms: u64,
    ) -> bool {
        let Some(ended) = run.turn_end else {
            return false;
        };
        if run.build.pending.is_none()
            || run.turn_quiet
            || now.saturating_sub(ended) < NOTE_GRACE_TICKS
        {
            return false;
        }
        let silent_ms = mono_ms().saturating_sub(run.worker.last_output_ms());
        if silent_ms < NOTE_GRACE_TICKS.saturating_mul(tick_ms) {
            return false;
        }
        let (at_limit, _) = self.login_limit(run.meta.agent, super::now_secs());
        let human =
            crate::typed_line::pending(key) || crate::typed_line::typed_within(key, HUMAN_QUIET);
        if !may_type(
            run.limited || at_limit,
            human,
            run.background,
            run.info.idle,
        ) {
            return false;
        }
        let Some(line) = run.build.pending.take() else {
            return false;
        };
        if type_line(&run.worker, run.meta.agent, key, &line).is_err() {
            run.build.pending = Some(line);
            return false;
        }
        run.build.typed_at = super::now_secs();
        run.turn_end = None;
        run.last_hook_ms = mono_ms();
        tracing::info!(event = "dispatch.worker_build_reminded", issue = %key, "reminder about its build output typed at a turn end");
        self.record(run);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reminder_is_typed_only_at_a_free_turn_end() {
        assert!(may_type(false, false, false, false));
        // At the usage limit, a person talking or typing, its own background work, or waiting
        // for a person: never.
        assert!(!may_type(true, false, false, false));
        assert!(!may_type(false, true, false, false));
        assert!(!may_type(false, false, true, false));
        assert!(!may_type(false, false, false, true));
    }
}
