//! When a machine works on its low disk by itself (#970, #1445, #1675): the main host's
//! dispatcher and every satellite decide the same way when their pass for a low disk is due and
//! how long they wait before the next one; on the main host builds that wait for room start the
//! same pass (#1804). Pure; the callers bring the readings and the clock.

use super::disk;

/// Seconds between two passes for a low disk once a pass reached its goal, and the longest wait
/// after passes that found nothing; a worse level starts one at once.
pub const EVERY_SECS: i64 = 30 * 60;
/// Shortest time between two passes, also when the level got worse: no clean-up storm. A pass
/// that freed something but not enough is followed by the next after this long.
pub const MIN_SECS: i64 = 5 * 60;
/// Seconds until the next try when the pass could not run (another cleanup did not end).
pub const BUSY_SECS: i64 = 60;

/// Whether the pass for a low disk is due: free space under the start of
/// [`disk::cleanup_bounds`] for the warning level `low` (twice the level), so it goes well before
/// the guard holds a worker back; once the last pass (at `last`, 0: none yet) is `wait` seconds
/// ago ([`next_gap`], 0: [`EVERY_SECS`]); when the level got `worse` (or a warning is owed its
/// pass) after [`MIN_SECS`] already. A guard that is off (`low` 0) never triggers it.
#[must_use]
pub fn due(free: u64, low: u64, worse: bool, last: i64, wait: i64, now: i64) -> bool {
    let gap = now - last;
    let wait = if wait > 0 { wait } else { EVERY_SECS };
    let (start, _) = disk::cleanup_bounds(low);
    low > 0 && free < start && (last == 0 || gap >= wait || (worse && gap >= MIN_SECS))
}

/// The free space a pass for builds that wait frees up to: the space kept free for the user
/// (`low`, the disk guard's warning level), the smallest build that waits (`build`) and a margin
/// ([`disk::margin`] of `low`), so the build still fits once it started writing. `None` while the
/// guard is off (then only the cap from the file holds builds back, and freeing the disk does
/// not help) or nothing waits (`build` 0).
#[must_use]
pub fn build_goal(low: u64, build: u64) -> Option<u64> {
    (low > 0 && build > 0).then(|| low.saturating_add(build).saturating_add(disk::margin(low)))
}

/// Whether the pass for builds that wait for room is due (#1804): the disk has less free than
/// their goal ([`build_goal`]), and the last pass (at `last`, 0: none yet) is `wait` seconds ago
/// ([`next_gap`], 0: [`EVERY_SECS`]); when the wait is new and owed its pass (`owed`) after
/// [`MIN_SECS`] already. The same rate limit as the pass for a low disk: it is the same pass.
#[must_use]
pub fn build_due(free: u64, goal: u64, owed: bool, last: i64, wait: i64, now: i64) -> bool {
    let gap = now - last;
    let wait = if wait > 0 { wait } else { EVERY_SECS };
    goal > 0 && free < goal && (last == 0 || gap >= wait || (owed && gap >= MIN_SECS))
}

/// The wait before the next pass for a low disk after one that ended (#1445): the regular gap
/// once it reached its goal; soon when it could not run or freed something but not enough, so a
/// disk that stays low is worked on again and again; after passes that found nothing the wait
/// doubles from [`MIN_SECS`] up to [`EVERY_SECS`] (builds that end make new output removable,
/// but walking every tree each minute is no help). `misses`: passes in a row that found
/// nothing; returns the wait and the new count.
#[must_use]
pub fn next_gap(misses: u32, freed: u64, busy: bool, reached: bool) -> (i64, u32) {
    if reached {
        (EVERY_SECS, 0)
    } else if busy {
        (BUSY_SECS, misses)
    } else if freed > 0 {
        (MIN_SECS, 0)
    } else {
        let wait = MIN_SECS.saturating_mul(1_i64 << misses.min(8));
        (wait.min(EVERY_SECS), misses.saturating_add(1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GIB: u64 = 1024 * 1024 * 1024;

    #[test]
    fn build_output_goes_before_the_guard_holds_workers_back() {
        let low = 10 * GIB;
        // Above twice the warning level: nothing to do.
        assert!(!due(21 * GIB, low, false, 0, 0, 1_000));
        // Below it, long before the level is reached: the first pass starts at once.
        assert!(due(19 * GIB, low, false, 0, 0, 1_000));
        assert!(due(11 * GIB, low, false, 0, 0, 1_000));
        assert!(due(9 * GIB, low, false, 0, 0, 1_000));
        // Then every half hour while the level stays, after a pass that reached its goal,
        assert!(!due(9 * GIB, low, false, 1_000, 0, 1_000 + 60));
        assert!(due(9 * GIB, low, false, 1_000, 0, 1_000 + EVERY_SECS));
        // sooner after one that did not (#1445),
        assert!(due(9 * GIB, low, false, 1_000, MIN_SECS, 1_000 + MIN_SECS));
        assert!(due(
            9 * GIB,
            low,
            false,
            1_000,
            BUSY_SECS,
            1_000 + BUSY_SECS
        ));
        // and when it got worse, but even then not twice within a few minutes (no storm).
        assert!(!due(GIB, low, true, 1_000, 0, 1_000 + 60));
        assert!(due(GIB, low, true, 1_000, 0, 1_000 + MIN_SECS));
        // A guard switched off never removes anything.
        assert!(!due(0, 0, true, 0, 0, 1_000));
    }

    #[test]
    fn builds_that_wait_get_the_pass_with_the_missing_space_as_goal() {
        let low = 16 * GIB;
        // 44 GB free, 16 GB kept free, a 58 GB build waits: the goal is what it needs.
        let goal = build_goal(low, 58 * GIB).unwrap();
        assert_eq!(goal, 16 * GIB + 58 * GIB + disk::margin(low));
        // Well above twice the warning level, where the pass for a low disk would not start.
        assert!(!due(44 * GIB, low, false, 0, 0, 1_000));
        assert!(build_due(44 * GIB, goal, true, 0, 0, 1_000));
        // Enough free: nothing to do.
        assert!(!build_due(goal, goal, true, 0, 0, 1_000));
        // The same rate limit as the pass for a low disk: not twice within a few minutes, also
        // when a new wait is owed its pass,
        assert!(!build_due(44 * GIB, goal, true, 1_000, 0, 1_000 + 60));
        assert!(build_due(44 * GIB, goal, true, 1_000, 0, 1_000 + MIN_SECS));
        // and a wait that had its pass waits for the gap the last pass set.
        assert!(!build_due(
            44 * GIB,
            goal,
            false,
            1_000,
            0,
            1_000 + MIN_SECS
        ));
        assert!(build_due(
            44 * GIB,
            goal,
            false,
            1_000,
            0,
            1_000 + EVERY_SECS
        ));
        assert!(build_due(
            44 * GIB,
            goal,
            false,
            1_000,
            MIN_SECS,
            1_000 + MIN_SECS
        ));
        // A guard switched off, or nothing that waits: no goal, never due.
        assert_eq!(build_goal(0, 58 * GIB), None);
        assert_eq!(build_goal(low, 0), None);
        assert!(!build_due(0, 0, true, 0, 0, 1_000));
    }

    #[test]
    fn a_disk_that_stays_low_is_worked_on_again_escalating() {
        // Reached its goal: the regular gap, the count of empty passes starts over.
        assert_eq!(next_gap(3, 5, false, true), (EVERY_SECS, 0));
        // Could not run (another pass): the next reading after a minute tries again.
        assert_eq!(next_gap(2, 0, true, false), (BUSY_SECS, 2));
        // Freed something, not enough: again after five minutes.
        assert_eq!(next_gap(4, 1, false, false), (MIN_SECS, 0));
        // Found nothing: 5, 10, 20, then every half hour at the most.
        let mut misses = 0;
        let mut waits = Vec::new();
        for _ in 0..5 {
            let (wait, m) = next_gap(misses, 0, false, false);
            waits.push(wait / 60);
            misses = m;
        }
        assert_eq!(waits, [5, 10, 20, 30, 30]);
        assert_eq!(next_gap(u32::MAX, 0, false, false).0, EVERY_SECS);
    }
}
