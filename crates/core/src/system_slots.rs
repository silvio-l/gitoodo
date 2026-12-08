//! System slots (`docs/orchestrator/resolver.md`, "System slots"): of the worker slots the user
//! allows, up to two go first to the resolver's runs on stuck issues while they wait. They are no
//! capacity of their own: the total worker limit and each machine's own maximum always hold.
//!
//! * Each round, waiting resolver attempts take the free slots before any new issue, up to the
//!   system slots ([`resolver_room`]). A running worker is never stopped for them; the next slot
//!   that frees goes to them.
//! * While no resolver attempt waits or runs, every slot is the workers'.
//! * Right after the dispatcher's start the resolver's need is not known until the classifier read
//!   the repositories it may work in: until then the system slots stay free of new issues
//!   ([`start_reserve`], #1422).
//! * Triage needs no slot (#1426): a call is a short model call of the classifier without a
//!   working copy, one at a time, so it never waits behind the workers. [`TriageCall`] marks a
//!   running call and its issue for the status page and the system line in the sessions.

use std::path::Path;

/// [`crate::orchestration::config::DispatchConfig::system_slots`] unless the config says
/// otherwise.
pub const DEFAULT: u32 = 2;

/// What the resolver needs this round.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Need {
    /// Resolver runs going on.
    pub resolver_running: u32,
    /// Resolver attempts waiting for a slot.
    pub resolver_waiting: u32,
}

impl Need {
    /// The system slots in use of `total`.
    #[must_use]
    pub fn used(&self, total: u32) -> u32 {
        self.resolver_running.min(total)
    }
}

/// Resolver runs that may start ahead of new issues now, in free slots: the system slots less
/// those running, never more than wait.
#[must_use]
pub fn resolver_room(total: u32, need: &Need) -> u32 {
    total
        .saturating_sub(need.resolver_running)
        .min(need.resolver_waiting)
}

/// System slots kept free of new issues right after the dispatcher's start (#1422): while the
/// resolver's need is not `known` yet, those of `total` its runs do not use; none once known.
#[must_use]
pub fn start_reserve(total: u32, need: &Need, known: bool) -> u32 {
    if known {
        0
    } else {
        total.saturating_sub(need.resolver_running)
    }
}

/// The file that says a triage call runs, with its start (unix seconds).
const CALL_FILE: &str = "triage-call";
/// Files of the slot handshake triage used before #1426; removed once at the dispatcher's start.
const RETIRED_FILES: [&str; 2] = ["triage-wait", "system-slots.json"];

/// How long a running call's mark holds without being renewed: longer than a call may take, so a
/// mark a crash left behind does not show a call forever.
pub const HOLD_SECS: i64 = crate::triage::agent::CALL_TIMEOUT.as_secs() as i64 + 30;

/// The mark's start and the issue it names (`<secs> <account/owner/repo#n>`, the issue absent in
/// marks of older builds).
fn read_mark(path: &Path) -> Option<(i64, Option<String>)> {
    let text = std::fs::read_to_string(path).ok()?;
    let mut parts = text.split_whitespace();
    let at = parts.next()?.parse().ok()?;
    Some((at, parts.next().map(str::to_owned)))
}

/// Whether a triage call runs now.
#[must_use]
pub fn triage_busy(state_dir: &Path, now: i64) -> bool {
    read_mark(&state_dir.join(CALL_FILE)).is_some_and(|(at, _)| now - at <= HOLD_SECS)
}

/// The issue (`account/owner/repo#n`) a triage call runs on now, for the system line in the
/// sessions (#1471).
#[must_use]
pub fn triage_current(state_dir: &Path, now: i64) -> Option<String> {
    read_mark(&state_dir.join(CALL_FILE))
        .filter(|(at, _)| now - at <= HOLD_SECS)
        .and_then(|(_, issue)| issue)
}

/// Removes the files of the retired slot handshake; missing files are fine.
pub fn forget_retired(state_dir: &Path) {
    for name in RETIRED_FILES {
        let _ = std::fs::remove_file(state_dir.join(name));
    }
}

/// A triage call that runs: written when it starts, removed when it ends (dropped).
pub struct TriageCall {
    path: std::path::PathBuf,
}

impl TriageCall {
    /// Marks a call starting at `now` in `state_dir`; a failed write leaves it unmarked.
    #[must_use]
    pub fn start(state_dir: &Path, now: i64) -> Self {
        Self::mark(state_dir, &now.to_string())
    }

    /// Marks a call on `issue` (`account/owner/repo#n`) starting at `now`.
    #[must_use]
    pub fn start_on(state_dir: &Path, now: i64, issue: &str) -> Self {
        Self::mark(state_dir, &format!("{now} {issue}"))
    }

    fn mark(state_dir: &Path, text: &str) -> Self {
        let path = state_dir.join(CALL_FILE);
        if let Err(err) = std::fs::write(&path, text) {
            tracing::debug!(event = "system_slots.mark_failed", error = %err, "triage call not marked");
        }
        Self { path }
    }
}

impl Drop for TriageCall {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn need(running: u32, queued: u32) -> Need {
        Need {
            resolver_running: running,
            resolver_waiting: queued,
        }
    }

    #[test]
    fn the_resolver_takes_the_system_slots_never_more_than_wait() {
        assert_eq!(resolver_room(2, &need(0, 3)), 2);
        assert_eq!(resolver_room(2, &need(1, 3)), 1);
        assert_eq!(resolver_room(2, &need(0, 1)), 1);
        assert_eq!(resolver_room(2, &need(2, 3)), 0);
        assert_eq!(resolver_room(2, &need(0, 0)), 0);
        // No system slots: nothing goes first.
        assert_eq!(resolver_room(0, &need(0, 3)), 0);
        assert_eq!(need(3, 0).used(2), 2);
    }

    /// #1422: until the need is known the system slots its runs do not use stay free; once
    /// known none.
    #[test]
    fn the_start_keeps_the_system_slots_until_the_need_is_known() {
        assert_eq!(start_reserve(2, &need(0, 0), false), 2);
        assert_eq!(
            start_reserve(2, &need(1, 0), false),
            1,
            "a running attempt uses one"
        );
        assert_eq!(start_reserve(2, &need(3, 0), false), 0);
        assert_eq!(
            start_reserve(2, &need(0, 0), true),
            0,
            "no need: all go back"
        );
        assert_eq!(start_reserve(2, &need(0, 4), true), 0);
        assert_eq!(start_reserve(0, &need(0, 0), false), 0);
    }

    #[test]
    fn a_call_mark_shows_while_it_runs_and_old_files_go() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        let call = TriageCall::start(d, 1_000);
        assert!(triage_busy(d, 1_010));
        assert!(
            !triage_busy(d, 1_000 + HOLD_SECS + 1),
            "a stale mark holds nothing"
        );
        assert_eq!(
            triage_current(d, 1_010),
            None,
            "an older mark names no issue"
        );
        drop(call);
        assert!(!triage_busy(d, 1_010));
        let call = TriageCall::start_on(d, 1_000, "a/o/r#7");
        assert!(triage_busy(d, 1_010));
        assert_eq!(triage_current(d, 1_010).as_deref(), Some("a/o/r#7"));
        assert_eq!(triage_current(d, 1_000 + HOLD_SECS + 1), None);
        drop(call);
        assert_eq!(triage_current(d, 1_010), None);
        for name in RETIRED_FILES {
            std::fs::write(d.join(name), "1").unwrap();
        }
        forget_retired(d);
        assert!(RETIRED_FILES.iter().all(|n| !d.join(n).exists()));
        forget_retired(d);
    }
}
