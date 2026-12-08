//! Which of Gitoodo's own build output goes, and in which order (#1418). Gitoodo's run worktrees
//! hold build output in three phases of their run:
//!
//! * **ended**: no worker runs in the worktree and nothing holds it (the run ended, the issue
//!   waits for a person, its pull request is merged …). Its build output goes at once.
//! * **waiting**: a worker runs, but its agent does not work: it is paused for disk space,
//!   waits for a person, sits at its usage limit, or has been silent for [`IDLE_LONG_SECS`].
//!   Its build output goes too; the next build creates it again.
//! * **running**: a worker works. Its incremental caches (`target/<profile>/incremental`) go
//!   while the disk runs low, and also when its build output reached [`LARGE_RUNNING_BYTES`];
//!   never anything a build uses right now.
//!
//! A build that runs is never touched, in any phase ([`Candidate::building`]). Under pressure
//! the order is ended runs, then waiting or paused ones, then the incremental caches of running
//! workers; within each the largest first ([`plan`]).
//!
//! Gitoodo's own build output also has a budget ([`budget`]): a new worker starts only when its
//! expected build ([`expected`]) still fits ([`admit`]). The decisions are pure; the dispatcher
//! brings the facts and logs every take and every skip with its reason.

use super::nudge;
use std::path::{Path, PathBuf};

const MIB: u64 = 1024 * 1024;
const GIB: u64 = 1024 * MIB;

/// Seconds without output after which a working agent counts as idle for a long time.
pub const IDLE_LONG_SECS: u64 = 30 * 60;
/// Seconds an agent at its usage limit or waiting for a person must have been silent.
pub const IDLE_SHORT_SECS: u64 = 60;
/// Build output of a waiting worker below this stays: not worth a rebuild.
pub const MIN_WAITING_BYTES: u64 = nudge::SMALL_BYTES;
/// Incremental caches of a running worker below this stay.
pub const MIN_INCREMENTAL_BYTES: u64 = 64 * MIB;
/// Build output of a running worker from which its incremental caches go also while the disk is
/// fine: a worker builds once or a few times, and caches for the next edit only fill the disk.
pub const LARGE_RUNNING_BYTES: u64 = 8 * GIB;
/// Seconds an incremental cache must be unwritten before it may go: a build that just ended
/// often goes on with the next command.
pub const INCREMENTAL_QUIET_SECS: i64 = 10 * 60;
/// The expected build output of a repository Gitoodo has not measured yet.
pub const DEFAULT_EXPECTED_BYTES: u64 = 4 * GIB;
/// No cap of its own on Gitoodo's build output ([`budget`] of `0`, #1809).
pub const NO_CAP: u64 = u64::MAX;

/// What a worker running here does right now, as the dispatcher sees it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Worker {
    /// Paused because the disk is almost full (its processes are stopped).
    pub frozen: bool,
    /// Its login sits at the usage limit.
    pub limited: bool,
    /// It waits for a person.
    pub waiting_for_person: bool,
    /// It waits for its own background work (a build, a test run).
    pub background: bool,
    /// Seconds since its last output.
    pub silent_secs: u64,
}

/// Who uses a worktree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Use {
    /// Nobody: no worker, no lease, no session.
    Free,
    /// A worker runs in it here.
    Worker(Worker),
    /// A lease, a worker on another machine, work the dispatcher still tracks or the person's
    /// own session holds it.
    Held,
}

/// Why a worker counts as waiting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wait {
    Paused,
    Person,
    Limit,
    Idle,
}

impl Wait {
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Paused => "paused",
            Self::Person => "waiting_for_person",
            Self::Limit => "usage_limit",
            Self::Idle => "idle",
        }
    }
}

/// The phase of a worktree's run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Ended,
    Waiting(Wait),
    Running,
}

impl Phase {
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Ended => "ended",
            Self::Waiting(w) => w.name(),
            Self::Running => "running",
        }
    }

    /// The order under pressure: ended, waiting, running.
    const fn rank(self) -> u8 {
        match self {
            Self::Ended => 0,
            Self::Waiting(_) => 1,
            Self::Running => 2,
        }
    }
}

/// Why build output stays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Skip {
    /// A lease, another machine, tracked work or the person's own session holds the worktree.
    Held,
    /// A build runs in the worktree (a build tool works there, or the agent waits for one).
    BuildRunning,
    /// Too little to be worth a rebuild.
    Small,
    /// A worker works in it, the disk does not run low and its build output is not large: it
    /// removes its own.
    WorkerRunning,
}

impl Skip {
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Held => "held",
            Self::BuildRunning => "build-running",
            Self::Small => "too-small",
            Self::WorkerRunning => "worker-running",
        }
    }
}

/// The phase of a worktree used as `used`; `Err` when it is not Gitoodo's to touch now.
///
/// # Errors
/// [`Skip::Held`] for a worktree something else holds.
pub const fn phase(used: Use) -> Result<Phase, Skip> {
    match used {
        Use::Free => Ok(Phase::Ended),
        Use::Held => Err(Skip::Held),
        Use::Worker(w) => {
            if w.background {
                // It waits for its own build: that build runs (also when paused with it).
                Ok(Phase::Running)
            } else if w.frozen {
                Ok(Phase::Waiting(Wait::Paused))
            } else if w.waiting_for_person && w.silent_secs >= IDLE_SHORT_SECS {
                Ok(Phase::Waiting(Wait::Person))
            } else if w.limited && w.silent_secs >= IDLE_SHORT_SECS {
                Ok(Phase::Waiting(Wait::Limit))
            } else if w.silent_secs >= IDLE_LONG_SECS {
                Ok(Phase::Waiting(Wait::Idle))
            } else {
                Ok(Phase::Running)
            }
        }
    }
}

/// One worktree with build output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub key: String,
    pub phase: Phase,
    /// Its whole build output.
    pub bytes: u64,
    /// Its incremental caches that may go ([`incremental_dirs`]).
    pub incremental: u64,
    /// A build runs in it: nothing goes.
    pub building: bool,
}

/// What goes of one worktree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum What {
    /// Its whole build output.
    Whole,
    /// Only its incremental caches.
    Incremental,
}

/// One removal, in the order they run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Take {
    pub key: String,
    pub phase: Phase,
    pub what: What,
    pub bytes: u64,
    /// The incremental caches of a running worker whose build output is large
    /// ([`LARGE_RUNNING_BYTES`]): they go whatever the disk says, not only up to a goal.
    pub large: bool,
}

/// What goes and what stays.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Plan {
    pub takes: Vec<Take>,
    pub skips: Vec<(String, Skip)>,
}

/// The removals for `candidates`, in order: the build output of ended runs, then that of waiting
/// or paused workers, then the incremental caches of running workers, under `pressure` (the disk
/// runs low) or when their build output is large ([`LARGE_RUNNING_BYTES`]); each group largest
/// first. Never a worktree a build runs in.
#[must_use]
pub fn plan(candidates: &[Candidate], pressure: bool) -> Plan {
    let mut out = Plan::default();
    for c in candidates {
        let skip = |out: &mut Plan, why| out.skips.push((c.key.clone(), why));
        if c.bytes == 0 {
            continue;
        }
        if c.building {
            skip(&mut out, Skip::BuildRunning);
            continue;
        }
        let large = c.phase == Phase::Running && c.bytes >= LARGE_RUNNING_BYTES;
        let (what, bytes) = match c.phase {
            Phase::Ended => (What::Whole, c.bytes),
            Phase::Waiting(_) if c.bytes < MIN_WAITING_BYTES => {
                skip(&mut out, Skip::Small);
                continue;
            }
            Phase::Waiting(_) => (What::Whole, c.bytes),
            Phase::Running if !pressure && !large => {
                skip(&mut out, Skip::WorkerRunning);
                continue;
            }
            Phase::Running if c.incremental < MIN_INCREMENTAL_BYTES => {
                skip(&mut out, Skip::Small);
                continue;
            }
            Phase::Running => (What::Incremental, c.incremental),
        };
        out.takes.push(Take {
            key: c.key.clone(),
            phase: c.phase,
            what,
            bytes,
            large,
        });
    }
    out.takes.sort_by(|a, b| {
        a.phase
            .rank()
            .cmp(&b.phase.rank())
            .then(b.bytes.cmp(&a.bytes))
            .then_with(|| a.key.cmp(&b.key))
    });
    out
}

/// The cap on Gitoodo's own build output (#1418): `configured_gib` from the file, or with `0`
/// (the default since #1809) [`NO_CAP`], so the builds may use what is free above what stays
/// free for the user.
#[must_use]
pub const fn budget(configured_gib: u64) -> u64 {
    if configured_gib > 0 {
        configured_gib.saturating_mul(GIB)
    } else {
        NO_CAP
    }
}

/// The build output a new worker is expected to make: the largest one working copy of its
/// repository held so far (`seen`), at least 1 GiB, or [`DEFAULT_EXPECTED_BYTES`] before any.
#[must_use]
pub fn expected(seen: Option<u64>) -> u64 {
    seen.filter(|b| *b > 0)
        .map_or(DEFAULT_EXPECTED_BYTES, |b| b.max(GIB))
}

/// Whether a new worker may start on this machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Admit {
    Start,
    /// Its build does not fit: `over` bytes are missing in the budget or on the disk.
    Hold {
        over: u64,
        why: Hold,
    },
}

/// What is missing for a new worker's build.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hold {
    /// Gitoodo's own build output would exceed its budget.
    Budget,
    /// The disk would fall below its warning level.
    Disk,
}

impl Hold {
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Budget => "build_budget",
            Self::Disk => "build_space",
        }
    }
}

/// Whether a new worker whose build makes `expected` bytes may start: Gitoodo's build output
/// (`own`) plus it stays within `budget`, and the volume keeps more than its warning level `low`
/// free (`free` now; `low` 0: the guard is off).
#[must_use]
pub fn admit(own: u64, expected: u64, budget: u64, free: u64, low: u64) -> Admit {
    let total = own.saturating_add(expected);
    if total > budget {
        return Admit::Hold {
            over: total - budget,
            why: Hold::Budget,
        };
    }
    let needed = low.saturating_add(expected);
    if low > 0 && free < needed {
        return Admit::Hold {
            over: needed - free,
            why: Hold::Disk,
        };
    }
    Admit::Start
}

/// The build output a new worker may still make here (#1804): the room left in the `budget`
/// next to Gitoodo's build output (`own`) and above the disk's warning level `low` (`free` now;
/// `low` 0: the guard is off). A worker whose build makes more is held back: [`admit`] holds
/// exactly when `expected > room(..)`, so each repository can be judged by its own build.
#[must_use]
pub fn room(own: u64, budget: u64, free: u64, low: u64) -> u64 {
    let disk = if low > 0 {
        free.saturating_sub(low)
    } else {
        u64::MAX
    };
    budget.saturating_sub(own).min(disk)
}

/// The incremental caches of a Rust `target/` in `tree` that may go: `<profile>/incremental` of
/// every profile cargo built into (its `.cargo-lock` is there), never through a link, and only
/// when neither the cache nor the profile's lock were written in the last
/// [`INCREMENTAL_QUIET_SECS`] before `now`.
#[must_use]
pub fn incremental_dirs(tree: &Path, now: i64) -> Vec<PathBuf> {
    let target = tree.join("target");
    if !real_dir(&target) {
        return Vec::new();
    }
    let mut profiles = Vec::new();
    for dir in subdirs(&target) {
        if dir.join(".cargo-lock").is_file() {
            profiles.push(dir);
        } else {
            profiles.extend(
                subdirs(&dir)
                    .into_iter()
                    .filter(|d| d.join(".cargo-lock").is_file()),
            );
        }
    }
    profiles
        .into_iter()
        .map(|p| (p.join("incremental"), p.join(".cargo-lock")))
        .filter(|(inc, lock)| {
            real_dir(inc)
                && [inc, lock]
                    .iter()
                    .all(|p| modified(p).is_some_and(|t| now - t >= INCREMENTAL_QUIET_SECS))
        })
        .map(|(inc, _)| inc)
        .collect()
}

fn real_dir(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| m.is_dir())
}

fn subdirs(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .map(|e| e.path())
                .filter(|p| real_dir(p))
                .collect()
        })
        .unwrap_or_default()
}

fn modified(path: &Path) -> Option<i64> {
    let at = std::fs::symlink_metadata(path).ok()?.modified().ok()?;
    let secs = at.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
    i64::try_from(secs).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn worker(change: impl FnOnce(&mut Worker)) -> Use {
        let mut w = Worker::default();
        change(&mut w);
        Use::Worker(w)
    }

    fn cand(key: &str, phase: Phase, bytes: u64) -> Candidate {
        Candidate {
            key: key.to_owned(),
            phase,
            bytes,
            incremental: 0,
            building: false,
        }
    }

    #[test]
    fn a_run_without_worker_has_ended_and_a_held_worktree_is_left_alone() {
        assert_eq!(phase(Use::Free), Ok(Phase::Ended));
        assert_eq!(phase(Use::Held), Err(Skip::Held));
    }

    #[test]
    fn paused_waiting_and_long_idle_workers_count_as_waiting() {
        assert_eq!(
            phase(worker(|w| w.frozen = true)),
            Ok(Phase::Waiting(Wait::Paused))
        );
        // Paused while it waited for its own build: that build is never touched.
        assert_eq!(
            phase(worker(|w| {
                w.frozen = true;
                w.background = true;
            })),
            Ok(Phase::Running)
        );
        assert_eq!(
            phase(worker(|w| {
                w.waiting_for_person = true;
                w.silent_secs = IDLE_SHORT_SECS;
            })),
            Ok(Phase::Waiting(Wait::Person))
        );
        assert_eq!(
            phase(worker(|w| {
                w.limited = true;
                w.silent_secs = IDLE_SHORT_SECS;
            })),
            Ok(Phase::Waiting(Wait::Limit))
        );
        assert_eq!(
            phase(worker(|w| w.silent_secs = IDLE_LONG_SECS)),
            Ok(Phase::Waiting(Wait::Idle))
        );
    }

    #[test]
    fn a_working_agent_or_one_waiting_for_its_build_is_running() {
        assert_eq!(phase(worker(|_| {})), Ok(Phase::Running));
        assert_eq!(
            phase(worker(|w| w.silent_secs = IDLE_LONG_SECS - 1)),
            Ok(Phase::Running)
        );
        // Just turned to a person: not silent long enough yet.
        assert_eq!(
            phase(worker(|w| {
                w.waiting_for_person = true;
                w.silent_secs = IDLE_SHORT_SECS - 1;
            })),
            Ok(Phase::Running)
        );
        // Silent, but its own build runs in the background.
        assert_eq!(
            phase(worker(|w| {
                w.background = true;
                w.limited = true;
                w.silent_secs = IDLE_LONG_SECS;
            })),
            Ok(Phase::Running)
        );
    }

    #[test]
    fn ended_runs_go_first_then_waiting_ones_then_running_caches_largest_first() {
        let mut running = cand("run", Phase::Running, 20 * GIB);
        running.incremental = 3 * GIB;
        let mut small_running = cand("run-small", Phase::Running, 20 * GIB);
        small_running.incremental = 9 * GIB;
        let cands = [
            running,
            cand("wait-a", Phase::Waiting(Wait::Paused), 2 * GIB),
            cand("ended-a", Phase::Ended, GIB),
            cand("wait-b", Phase::Waiting(Wait::Person), 30 * GIB),
            cand("ended-b", Phase::Ended, 5 * GIB),
            small_running,
        ];
        let p = plan(&cands, true);
        let order: Vec<(&str, What)> = p.takes.iter().map(|t| (t.key.as_str(), t.what)).collect();
        assert_eq!(
            order,
            [
                ("ended-b", What::Whole),
                ("ended-a", What::Whole),
                ("wait-b", What::Whole),
                ("wait-a", What::Whole),
                ("run-small", What::Incremental),
                ("run", What::Incremental),
            ]
        );
        assert_eq!(
            p.takes[4].bytes,
            9 * GIB,
            "only the incremental caches count"
        );
        assert!(p.skips.is_empty());
    }

    #[test]
    fn without_pressure_running_workers_keep_everything_and_say_why() {
        let mut running = cand("run", Phase::Running, 6 * GIB);
        running.incremental = 3 * GIB;
        let p = plan(&[running, cand("ended", Phase::Ended, 100 * MIB)], false);
        // An ended run goes whatever its size and whatever the disk says.
        assert_eq!(p.takes.len(), 1);
        assert_eq!(p.takes[0].key, "ended");
        assert_eq!(p.skips, [("run".to_owned(), Skip::WorkerRunning)]);
    }

    #[test]
    fn a_large_running_build_loses_its_incremental_caches_without_pressure() {
        let mut large = cand("large", Phase::Running, LARGE_RUNNING_BYTES);
        large.incremental = 5 * GIB;
        let mut below = cand("below", Phase::Running, LARGE_RUNNING_BYTES - 1);
        below.incremental = 5 * GIB;
        let mut tiny = cand("tiny", Phase::Running, 20 * GIB);
        tiny.incremental = MIN_INCREMENTAL_BYTES - 1;
        let p = plan(&[large, below, tiny], false);
        assert_eq!(p.takes.len(), 1);
        assert_eq!(
            (p.takes[0].key.as_str(), p.takes[0].what, p.takes[0].bytes),
            ("large", What::Incremental, 5 * GIB)
        );
        assert!(p.takes[0].large, "it goes whatever the disk says");
        assert_eq!(
            p.skips,
            [
                ("below".to_owned(), Skip::WorkerRunning),
                ("tiny".to_owned(), Skip::Small)
            ]
        );
        // Under pressure every running worker's caches may go, up to the goal.
        let mut small = cand("small", Phase::Running, GIB);
        small.incremental = GIB / 2;
        let p = plan(&[small], true);
        assert!(!p.takes[0].large);
    }

    #[test]
    fn a_running_build_is_never_touched_in_any_phase() {
        let mut cands = vec![
            cand("ended", Phase::Ended, 10 * GIB),
            cand("wait", Phase::Waiting(Wait::Paused), 10 * GIB),
            cand("run", Phase::Running, 10 * GIB),
        ];
        for c in &mut cands {
            c.building = true;
            c.incremental = 5 * GIB;
        }
        let p = plan(&cands, true);
        assert!(p.takes.is_empty());
        assert_eq!(p.skips.len(), 3);
        assert!(p.skips.iter().all(|(_, s)| *s == Skip::BuildRunning));
    }

    #[test]
    fn small_build_output_of_waiting_or_running_workers_stays() {
        let mut running = cand("run", Phase::Running, 10 * GIB);
        running.incremental = MIN_INCREMENTAL_BYTES - 1;
        let p = plan(
            &[
                cand("wait", Phase::Waiting(Wait::Idle), MIN_WAITING_BYTES - 1),
                running,
                cand("empty", Phase::Ended, 0),
            ],
            true,
        );
        assert!(p.takes.is_empty());
        assert_eq!(
            p.skips,
            [
                ("wait".to_owned(), Skip::Small),
                ("run".to_owned(), Skip::Small)
            ]
        );
    }

    #[test]
    fn the_budget_is_a_cap_from_the_file_or_none() {
        assert_eq!(budget(50), 50 * GIB);
        assert_eq!(budget(0), NO_CAP);
    }

    #[test]
    fn without_a_cap_only_what_stays_free_for_the_user_holds_a_worker() {
        // 165 GiB free, 15 GiB stay free: up to 150 GiB for builds, whatever Gitoodo holds.
        assert_eq!(room(500 * GIB, NO_CAP, 165 * GIB, 15 * GIB), 150 * GIB);
        assert_eq!(
            admit(500 * GIB, 150 * GIB, NO_CAP, 165 * GIB, 15 * GIB),
            Admit::Start
        );
        // A build of 20 GiB with 30 GiB free and 15 GiB kept: 5 GiB short.
        assert_eq!(
            admit(0, 20 * GIB, NO_CAP, 30 * GIB, 15 * GIB),
            Admit::Hold {
                over: 5 * GIB,
                why: Hold::Disk
            }
        );
        // Kept free 0 (guard off) and no cap: always room.
        assert_eq!(room(0, NO_CAP, GIB, 0), NO_CAP);
        assert_eq!(admit(0, 100 * GIB, NO_CAP, GIB, 0), Admit::Start);
    }

    #[test]
    fn the_expected_build_is_the_largest_seen_or_a_default() {
        assert_eq!(expected(None), DEFAULT_EXPECTED_BYTES);
        assert_eq!(expected(Some(0)), DEFAULT_EXPECTED_BYTES);
        assert_eq!(expected(Some(12 * GIB)), 12 * GIB);
        assert_eq!(expected(Some(10 * MIB)), GIB);
    }

    #[test]
    fn a_new_worker_starts_only_when_its_build_fits() {
        // Room in the budget and on the disk.
        assert_eq!(
            admit(10 * GIB, 5 * GIB, 50 * GIB, 100 * GIB, 10 * GIB),
            Admit::Start
        );
        // Exactly at the budget still fits.
        assert_eq!(
            admit(45 * GIB, 5 * GIB, 50 * GIB, 100 * GIB, 10 * GIB),
            Admit::Start
        );
        // Over the budget.
        assert_eq!(
            admit(46 * GIB, 5 * GIB, 50 * GIB, 100 * GIB, 10 * GIB),
            Admit::Hold {
                over: GIB,
                why: Hold::Budget
            }
        );
        // In the budget, but the build would push the disk below its warning level.
        assert_eq!(
            admit(0, 5 * GIB, 50 * GIB, 12 * GIB, 10 * GIB),
            Admit::Hold {
                over: 3 * GIB,
                why: Hold::Disk
            }
        );
        // A guard switched off only checks the budget.
        assert_eq!(admit(0, 5 * GIB, 50 * GIB, GIB, 0), Admit::Start);
    }

    #[test]
    fn the_room_holds_exactly_what_admit_holds() {
        assert_eq!(room(10 * GIB, 50 * GIB, 100 * GIB, 10 * GIB), 40 * GIB);
        assert_eq!(room(0, 50 * GIB, 12 * GIB, 10 * GIB), 2 * GIB);
        assert_eq!(room(60 * GIB, 50 * GIB, 100 * GIB, 10 * GIB), 0);
        assert_eq!(room(0, 50 * GIB, GIB, 0), 50 * GIB);
        for own in [0, 10, 45, 46, 60] {
            for expected in [1, 5, 20, 76] {
                for (free, low) in [(100, 10), (12, 10), (1, 0), (5, 10)] {
                    let (own, expected) = (own * GIB, expected * GIB);
                    let (budget, free, low) = (50 * GIB, free * GIB, low * GIB);
                    assert_eq!(
                        admit(own, expected, budget, free, low) != Admit::Start,
                        expected > room(own, budget, free, low),
                        "own {own} expected {expected} free {free} low {low}"
                    );
                }
            }
        }
    }

    #[test]
    fn only_quiet_incremental_caches_of_real_profiles_are_found() {
        let dir = tempfile::tempdir().unwrap();
        let tree = dir.path();
        for p in [
            "target/debug",
            "target/aarch64-apple-darwin/release",
            "target/doc",
        ] {
            std::fs::create_dir_all(tree.join(p).join("incremental")).unwrap();
        }
        std::fs::write(tree.join("target/debug/.cargo-lock"), "").unwrap();
        std::fs::write(
            tree.join("target/aarch64-apple-darwin/release/.cargo-lock"),
            "",
        )
        .unwrap();
        let now = modified(&tree.join("target/debug/.cargo-lock")).unwrap();
        // Just written: a build may go on.
        assert!(incremental_dirs(tree, now).is_empty());
        let later = now + INCREMENTAL_QUIET_SECS;
        let mut found = incremental_dirs(tree, later);
        found.sort();
        assert_eq!(
            found,
            [
                tree.join("target/aarch64-apple-darwin/release/incremental"),
                tree.join("target/debug/incremental"),
            ],
            "no lock, no profile: `target/doc` stays"
        );
        // A linked `target/` is never entered.
        #[cfg(unix)]
        {
            let other = tempfile::tempdir().unwrap();
            std::os::unix::fs::symlink(tree.join("target"), other.path().join("target")).unwrap();
            assert!(incremental_dirs(other.path(), later).is_empty());
        }
    }
}
