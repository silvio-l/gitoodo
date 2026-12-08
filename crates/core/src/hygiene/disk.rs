//! Disk guard (#771, #970). Build artefacts of live worktrees (`target/`, `node_modules`) fill
//! disks fast, and a full disk breaks every worker. Two levels, each with a margin so a reading
//! that wobbles around a limit does not flap:
//!
//! * **low**: below what stays free for the user (`dispatch.keep_free_gb`, #1809; automatic:
//!   the smaller of [`AUTO_KEEP_FREE_MB`] and [`AUTO_KEEP_FREE_PERCENT`] of the volume) no new
//!   worker starts on the machine and the app tells the user;
//! * **critical**: below the smaller of [`CRITICAL_MB`] and [`CRITICAL_PERCENT`] of the volume
//!   (never above the low limit) the running workers are paused as well, so the disk never runs
//!   full; they resume once the space is back.
//!
//! A level ends only once the free space climbed [`margin`] above its limit. Both the volume of
//! the worktree root and that of the app data are watched (one reading when they are the same).
//! A volume without a reading (a missing drive, an error) never holds work back.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const MIB: u64 = 1024 * 1024;
const GIB: u64 = 1024 * MIB;

/// The critical level in MiB; the smaller of this and [`CRITICAL_PERCENT`] counts.
pub const CRITICAL_MB: u64 = 2 * 1024;
/// The critical level as a share of the volume in percent.
pub const CRITICAL_PERCENT: u8 = 1;

/// Free and total bytes of a volume.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Space {
    pub free: u64,
    pub total: u64,
}

/// What stays free for the user by default (#1809), in MiB: 15 GiB, or on a small volume
/// [`AUTO_KEEP_FREE_PERCENT`] of it when that is less.
pub const AUTO_KEEP_FREE_MB: u64 = 15 * 1024;
/// The automatic share of a small volume that stays free, in percent.
pub const AUTO_KEEP_FREE_PERCENT: u8 = 10;

/// The warning level from the dispatcher settings (`DispatchConfig::disk_guard`): the smaller of
/// `min_free_mb` MiB and `min_free_percent` % of the volume (`0` switches a part off, both `0`
/// the guard), but never below the floor kept from older settings (#1809), the smaller of
/// `floor_mb` MiB and `floor_percent` % (both `0`: no floor).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Guard {
    pub min_free_mb: u64,
    pub min_free_percent: u8,
    pub floor_mb: u64,
    pub floor_percent: u8,
}

impl Guard {
    /// "Automatisch" (#1809): 15 GiB, 10 % on a small volume.
    pub const AUTOMATIC: Self = Self::new(AUTO_KEEP_FREE_MB, AUTO_KEEP_FREE_PERCENT);
    /// The guard switched off.
    pub const OFF: Self = Self::new(0, 0);

    /// The smaller of `mb` MiB and `percent` %, without a floor.
    #[must_use]
    pub const fn new(mb: u64, percent: u8) -> Self {
        Self {
            min_free_mb: mb,
            min_free_percent: percent,
            floor_mb: 0,
            floor_percent: 0,
        }
    }

    /// Exactly `gib` GiB on every volume (`0`: off).
    #[must_use]
    pub const fn fixed_gib(gib: u64) -> Self {
        Self::new(gib.saturating_mul(1024), 0)
    }
}

impl Default for Guard {
    fn default() -> Self {
        Self::AUTOMATIC
    }
}

/// The smaller of `mb` MiB and `percent` % of `total` (a big disk is not held to a share of it,
/// a small one not to a fixed size), or the one that is set; `0` when both are off.
fn smaller(mb: u64, percent: u8, total: u64) -> u64 {
    let bytes = mb.saturating_mul(MIB);
    let share = total / 100 * u64::from(percent.min(100));
    match (bytes, share) {
        (0, s) => s,
        (b, 0) => b,
        (b, s) => b.min(s),
    }
}

/// The free bytes below which each level begins; `0` switches a level off.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Limits {
    pub low: u64,
    pub critical: u64,
}

impl Guard {
    /// The free bytes below which no worker starts: what stays free for the user.
    #[must_use]
    pub fn threshold(&self, total: u64) -> u64 {
        smaller(self.min_free_mb, self.min_free_percent, total).max(smaller(
            self.floor_mb,
            self.floor_percent,
            total,
        ))
    }

    /// Both limits for a volume of `total` bytes. The critical one never lies above the low one,
    /// and switching the guard off switches both off.
    #[must_use]
    pub fn limits(&self, total: u64) -> Limits {
        let low = self.threshold(total);
        Limits {
            low,
            critical: smaller(CRITICAL_MB, CRITICAL_PERCENT, total).min(low),
        }
    }
}

/// How far above a limit the free space must climb before its level ends: a fifth of the limit,
/// at least 1 GiB, at most the limit itself (so a small volume can still recover).
#[must_use]
pub fn margin(limit: u64) -> u64 {
    (limit / 5).max(GIB).min(limit)
}

/// Where the automatic clean-up for a low disk starts and how far it frees (#1445), for the
/// warning level `low`: it starts below twice the level (at least the level plus its margin),
/// well before the guard holds new workers back, and frees up to three times the level, so
/// builds running in parallel do not fill the disk again within minutes. `(0, 0)` while the
/// guard is off.
#[must_use]
pub fn cleanup_bounds(low: u64) -> (u64, u64) {
    if low == 0 {
        return (0, 0);
    }
    let start = low.saturating_mul(2).max(low.saturating_add(margin(low)));
    let goal = low.saturating_mul(3).max(start.saturating_add(margin(low)));
    (start, goal)
}

/// How full a volume is.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    #[default]
    Ok,
    /// No new worker starts on this machine.
    Low,
    /// The running workers are paused as well.
    Critical,
}

impl Level {
    /// The level after a reading of `free` bytes, coming from `self`. A level ends only once the
    /// free space is [`margin`] above its limit; an unknown reading never holds work back.
    #[must_use]
    pub fn next(self, free: Option<u64>, limits: Limits) -> Self {
        let Some(free) = free else {
            return Self::Ok;
        };
        let under = |limit: u64, held: bool| {
            limit > 0 && (free < limit || (held && free < limit.saturating_add(margin(limit))))
        };
        if under(limits.critical, self == Self::Critical) {
            Self::Critical
        } else if under(limits.low, self >= Self::Low) {
            Self::Low
        } else {
            Self::Ok
        }
    }
}

/// What a watched volume holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// Gitoodo's worktrees (`dispatch.worktree_root`).
    Worktrees,
    /// Gitoodo's own data (state, logs) and, next to it, the agents' data.
    AppData,
}

/// One watched volume as the status reports it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Volume {
    pub roles: Vec<Role>,
    /// The folder measured: the worktree root or the app data folder.
    pub path: String,
    /// `None`: the system gave no reading (a missing drive, an error).
    pub free_bytes: Option<u64>,
    pub total_bytes: Option<u64>,
    /// Below this no new worker starts (0: off or unknown).
    pub low_bytes: u64,
    /// Below this running workers are paused (0: off or unknown).
    pub critical_bytes: u64,
    pub level: Level,
    /// Bytes to free so the level ends ([`Self::release_bytes`] less the free space); 0 at
    /// [`Level::Ok`]. Every warning names it.
    #[serde(default)]
    pub free_up_bytes: u64,
}

impl Volume {
    /// Free bytes the level needs to end: its limit plus the margin; `None` at [`Level::Ok`].
    #[must_use]
    pub fn release_bytes(&self) -> Option<u64> {
        let limit = match self.level {
            Level::Ok => return None,
            Level::Low => self.low_bytes,
            Level::Critical => self.critical_bytes,
        };
        Some(limit.saturating_add(margin(limit)))
    }
}

/// The disk state of one machine.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Report {
    /// The worst level of [`Self::volumes`].
    pub level: Level,
    pub volumes: Vec<Volume>,
    /// Workers paused for lack of space.
    pub paused: u32,
    /// The automatic clean-up for a low disk on this machine: the main host's, and since #1675
    /// a satellite's own; absent from older satellites and dispatchers.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cleanup: Option<Cleanup>,
    /// A satellite's build output elsewhere in its home folder that goes only after the person
    /// confirmed it on the main host (#1680), largest first; absent from older satellites and
    /// from the main host's own reading (its Storage page lists its own).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub suggestions: Vec<crate::autoclean::suggest::Offer>,
    /// The removals the person confirmed there, running or ended a short while ago (#1680).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub removals: Vec<crate::autoclean::suggest::Removal>,
    /// How much the disk needs the person ([`Report::assess`]); the app shows its chip,
    /// notification and warning from this alone. Absent from older sides (the app falls back
    /// to the level).
    pub attention: Attention,
}

/// How much a low disk needs the person: a warning only when they must or can act. While the
/// automatic clean-up copes, the disk is no errand.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum Attention {
    /// The disk is fine.
    #[default]
    None,
    /// The disk runs low and the automatic clean-up copes: it runs, is about to, or its last
    /// pass freed space. A calm line, no warning; nothing for the person to do.
    Info,
    /// The disk stays low after the clean-up did all it may (its last pass freed nothing), or
    /// the clean-up failed: what is left goes only with the person (their repositories' build
    /// output, other programs' files). A warning with what they can do.
    Warn,
    /// Work stopped: the disk is almost full and running workers are paused (or nothing can
    /// start).
    Critical,
}

/// The automatic clean-up for a low disk: once the level that holds new workers back is
/// reached (or gets worse), Gitoodo first removes the build output it may remove by itself and
/// reminds the running workers. The app tells the user only once this pass is done for the
/// current level and the disk is still low ([`Cleanup::settled`]), with what it freed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Cleanup {
    /// A pass runs now.
    pub running: bool,
    /// The highest level whose pass is done; back to `Ok` once the disk is fine again.
    pub done_for: Level,
    /// Unix seconds the last pass ended (0: none yet) and the bytes it freed.
    pub at: i64,
    pub freed_bytes: u64,
    /// The last pass failed (an error and nothing freed): the person hears of it.
    pub failed: bool,
    /// The pass ended; the next reading settles it (`running` until then).
    #[serde(skip)]
    pub reread: bool,
    /// Ready issues wait because their repository's build does not fit here (the build budget,
    /// #1804): the same pass runs for them, with the missing space as its goal, before the app
    /// tells the user ([`Self::build_settled`]). Absent from older dispatchers.
    pub build_held: bool,
    /// The pass for the builds that wait is done (it ran, or one ran a moment ago, or there is
    /// nothing it could free): the wait may be announced. Back to `false` once nothing waits.
    pub build_done: bool,
}

impl Cleanup {
    /// After a reading at `level`: a pass that ended is settled with the free space after it,
    /// and a disk that is fine again owes nothing.
    pub fn after_reading(&mut self, level: Level) {
        if self.reread {
            self.reread = false;
            self.running = false;
            self.done_for = self.done_for.max(level);
            // A pass that ended while builds waited was theirs too (it frees up to the larger
            // of both goals).
            self.skip_build();
        }
        if level == Level::Ok && !self.running {
            self.done_for = Level::Ok;
        }
    }

    /// The pass for `level` is skipped: one ran a moment ago (the rate limit) or there is no
    /// reading to act on; the warning may be announced.
    pub fn skip(&mut self, level: Level) {
        self.done_for = self.done_for.max(level);
    }

    /// Whether the pass for `level` is done, so a warning at `level` may be announced.
    #[must_use]
    pub fn settled(&self, level: Level) -> bool {
        !self.running && self.done_for >= level
    }

    /// Whether a pass is owed for `level`: the disk runs low and none ran for it (or a worse
    /// level) yet, and none runs.
    #[must_use]
    pub fn owed(&self, level: Level) -> bool {
        level > Level::Ok && !self.running && self.done_for < level
    }

    /// Whether builds wait for room (`held`): a new wait owes a pass ([`Self::build_owed`]);
    /// once nothing waits, the next wait owes one again.
    pub fn set_build_held(&mut self, held: bool) {
        self.build_held = held;
        if !held {
            self.build_done = false;
        }
    }

    /// Whether a pass is owed to the builds that wait: they wait, none ran for them yet, and
    /// none runs.
    #[must_use]
    pub fn build_owed(&self) -> bool {
        self.build_held && !self.running && !self.build_done
    }

    /// The pass for the builds that wait is skipped (one ran a moment ago, or it could free
    /// nothing that helps): the wait may be announced.
    pub fn skip_build(&mut self) {
        if self.build_held {
            self.build_done = true;
        }
    }

    /// Whether the builds that wait may be announced: nothing waits, or their pass is done
    /// and no pass runs now.
    #[must_use]
    pub fn build_settled(&self) -> bool {
        !self.build_held || (!self.running && self.build_done)
    }
}

impl Report {
    /// How much the disk needs the person, from its level and its clean-up: nothing
    /// while fine; at `Low` only a calm line while the clean-up copes (it runs or is owed one,
    /// or its last pass freed space, so the disk is recovering), a warning once it settled
    /// without freeing anything or failed, and from a side that says nothing of a clean-up;
    /// `Critical` whenever work is stopped for lack of space.
    #[must_use]
    pub fn attention_now(&self) -> Attention {
        match self.level {
            Level::Ok => Attention::None,
            Level::Critical => Attention::Critical,
            Level::Low => match self.cleanup {
                None => Attention::Warn,
                Some(c) if c.running || !c.settled(Level::Low) => Attention::Info,
                Some(c) if c.failed => Attention::Warn,
                Some(c) if c.freed_bytes > 0 => Attention::Info,
                Some(_) => Attention::Warn,
            },
        }
    }

    /// Sets [`Self::attention`] from the report as it stands.
    pub fn assess(&mut self) {
        self.attention = self.attention_now();
    }

    /// The volume that sets the level, the one with the least free space among those at it;
    /// `None` while every volume is fine.
    #[must_use]
    pub fn worst(&self) -> Option<&Volume> {
        self.volumes
            .iter()
            .filter(|v| v.level == self.level && v.level != Level::Ok)
            .min_by_key(|v| v.free_bytes.unwrap_or(u64::MAX))
    }
}

/// A folder to watch and what it holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    pub path: PathBuf,
    pub roles: Vec<Role>,
}

/// The folders to watch: the worktree root, and the app data folder when it lies on another
/// volume.
#[must_use]
pub fn places(worktree_root: &Path, app_data: &Path) -> Vec<Place> {
    if same_volume(worktree_root, app_data) {
        return vec![Place {
            path: worktree_root.to_path_buf(),
            roles: vec![Role::Worktrees, Role::AppData],
        }];
    }
    vec![
        Place {
            path: worktree_root.to_path_buf(),
            roles: vec![Role::Worktrees],
        },
        Place {
            path: app_data.to_path_buf(),
            roles: vec![Role::AppData],
        },
    ]
}

/// A new reading of `places`, each volume coming from its level in `previous` (by path), so the
/// margins hold across readings. `read` is [`space`] outside tests.
#[must_use]
pub fn measure(
    previous: &Report,
    places: &[Place],
    guard: Guard,
    read: impl Fn(&Path) -> Option<Space>,
) -> Report {
    let volumes: Vec<Volume> = places
        .iter()
        .map(|place| {
            let path = place.path.display().to_string();
            let before = previous
                .volumes
                .iter()
                .find(|v| v.path == path)
                .map_or(Level::Ok, |v| v.level);
            let space = read(&place.path);
            let limits = space.map_or_else(Limits::default, |s| guard.limits(s.total));
            let mut volume = Volume {
                roles: place.roles.clone(),
                path,
                free_bytes: space.map(|s| s.free),
                total_bytes: space.map(|s| s.total),
                low_bytes: limits.low,
                critical_bytes: limits.critical,
                level: before.next(space.map(|s| s.free), limits),
                free_up_bytes: 0,
            };
            volume.free_up_bytes = volume
                .release_bytes()
                .map_or(0, |r| r.saturating_sub(volume.free_bytes.unwrap_or(0)));
            volume
        })
        .collect();
    Report {
        level: volumes.iter().map(|v| v.level).max().unwrap_or_default(),
        volumes,
        paused: previous.paused,
        cleanup: previous.cleanup,
        ..Report::default()
    }
}

/// The nearest existing folder at or above `path` (the root may not exist yet: the space it
/// will take is that of the volume it will be created on).
fn existing(path: &Path) -> Option<&Path> {
    path.ancestors()
        .find(|p| !p.as_os_str().is_empty() && p.exists())
}

/// Set by test harnesses that start Gitoodo as a separate process (#1410): every disk reading of
/// that process reports this space instead of the machine's, as `<free MiB>/<total MiB>`, so a
/// test does not depend on how full the disk of the machine running it is.
pub const TEST_DISK_ENV: &str = "GITOODO_TEST_DISK";

/// [`TEST_DISK_ENV`] read from `value`; `None` for anything that is not `<free>/<total>` in MiB
/// with a total above zero.
fn fixed_space(value: &str) -> Option<Space> {
    let (free, total) = value.trim().split_once('/')?;
    let free = free.trim().parse::<u64>().ok()?.saturating_mul(MIB);
    let total = total.trim().parse::<u64>().ok()?.saturating_mul(MIB);
    (total > 0).then_some(Space {
        free: free.min(total),
        total,
    })
}

/// Free (available to this user) and total space of the volume holding `path`; `None` when no
/// part of the path exists or the system does not tell. A system call, no process. With
/// [`TEST_DISK_ENV`] set, its fixed space for every existing path.
#[must_use]
pub fn space(path: &Path) -> Option<Space> {
    if let Some(fixed) = std::env::var(TEST_DISK_ENV)
        .ok()
        .and_then(|v| fixed_space(&v))
    {
        return existing(path).map(|_| fixed);
    }
    let stats = fs4::statvfs(existing(path)?).ok()?;
    (stats.total_space() > 0).then(|| Space {
        free: stats.available_space(),
        total: stats.total_space(),
    })
}

/// Whether `a` and `b` lie on the same volume (their nearest existing folders). Unknown counts
/// as different, so both are watched.
#[must_use]
pub fn same_volume(a: &Path, b: &Path) -> bool {
    let (Some(a), Some(b)) = (existing(a), existing(b)) else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        match (std::fs::metadata(a), std::fs::metadata(b)) {
            (Ok(a), Ok(b)) => a.dev() == b.dev(),
            _ => false,
        }
    }
    #[cfg(windows)]
    {
        // The drive or share of the full path (`C:`, `\\server\share`), compared without case.
        let prefix = |p: &Path| {
            let full = std::fs::canonicalize(p).ok()?;
            match full.components().next()? {
                std::path::Component::Prefix(prefix) => {
                    Some(prefix.as_os_str().to_string_lossy().to_lowercase())
                }
                _ => None,
            }
        };
        matches!((prefix(a), prefix(b)), (Some(x), Some(y)) if x == y)
    }
    #[cfg(not(any(unix, windows)))]
    {
        a == b
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GB: u64 = GIB;

    #[test]
    fn a_test_harness_fixes_the_disk_space_it_reports() {
        assert_eq!(
            fixed_space("102400/204800"),
            Some(Space {
                free: 100 * GB,
                total: 200 * GB
            })
        );
        assert_eq!(
            fixed_space(" 300 / 200 "),
            Some(Space {
                free: 200 * MIB,
                total: 200 * MIB
            }),
            "never more free than there is"
        );
        for broken in ["", "100", "a/b", "100/0", "-1/100"] {
            assert_eq!(fixed_space(broken), None, "{broken:?}");
        }
        // Fixed space reaches the levels like a real reading.
        let full = fixed_space("500/204800").unwrap();
        let report = measure(
            &Report::default(),
            &places(Path::new("/"), Path::new("/")),
            Guard::AUTOMATIC,
            |_| Some(full),
        );
        assert_eq!(report.level, Level::Critical);
    }

    #[test]
    fn the_low_disk_cleanup_starts_early_and_frees_well_above_the_level() {
        // Default level 10 GiB: starts below 20, frees up to 30.
        assert_eq!(cleanup_bounds(10 * GB), (20 * GB, 30 * GB));
        // A small level still keeps a margin between start and goal.
        assert_eq!(cleanup_bounds(GB), (2 * GB, 3 * GB));
        let (start, goal) = cleanup_bounds(GB / 2);
        assert!(start >= GB / 2 + margin(GB / 2) && goal > start);
        // Guard off: never.
        assert_eq!(cleanup_bounds(0), (0, 0));
    }

    fn guard() -> Guard {
        Guard::new(10 * 1024, 5)
    }

    #[test]
    fn threshold_takes_the_smaller_limit() {
        let guard = guard();
        assert_eq!(guard.threshold(1000 * GB), 10 * GB);
        assert_eq!(guard.threshold(100 * GB), 5 * GB);
        let off = Guard::new(0, 0);
        assert_eq!(off.limits(GB), Limits::default());
        let bytes_only = Guard::new(1024, 0);
        assert_eq!(bytes_only.threshold(1000 * GB), GB);
    }

    #[test]
    fn automatic_keeps_fifteen_gib_or_a_tenth_of_a_small_drive() {
        let auto = Guard::default();
        assert_eq!(auto, Guard::AUTOMATIC);
        assert_eq!(auto.threshold(1000 * GB), 15 * GB);
        assert_eq!(auto.threshold(150 * GB), 15 * GB);
        assert_eq!(auto.threshold(100 * GB), 10 * GB);
        // Never less than the former default (10 GiB, 5 %) on any volume.
        for total in [8, 32, 64, 128, 256, 512, 1000, 4000].map(|g| g * GB) {
            assert!(auto.threshold(total) >= guard().threshold(total), "{total}");
        }
        assert_eq!(Guard::fixed_gib(40).threshold(100 * GB), 40 * GB);
        assert_eq!(Guard::fixed_gib(0), Guard::OFF);
    }

    #[test]
    fn a_floor_from_older_settings_only_raises_the_level() {
        let floored = Guard {
            floor_mb: 50 * 1024,
            floor_percent: 20,
            ..Guard::AUTOMATIC
        };
        // Big drive: the old 50 GiB stay; small drive: the old 20 % stay.
        assert_eq!(floored.threshold(1000 * GB), 50 * GB);
        assert_eq!(floored.threshold(100 * GB), 20 * GB);
        // A floor below automatic changes nothing.
        let low = Guard {
            floor_mb: 1024,
            floor_percent: 1,
            ..Guard::AUTOMATIC
        };
        assert_eq!(low.threshold(1000 * GB), 15 * GB);
    }

    #[test]
    fn the_critical_limit_is_two_gib_or_one_percent_and_never_above_the_low_one() {
        let guard = guard();
        assert_eq!(guard.limits(1000 * GB).critical, 2 * GB);
        assert_eq!(guard.limits(100 * GB).critical, GB);
        // A guard of 1 GiB holds the critical limit to 1 GiB.
        let small = Guard::new(1024, 0);
        assert_eq!(
            small.limits(1000 * GB),
            Limits {
                low: GB,
                critical: GB
            }
        );
    }

    #[test]
    fn the_margin_is_a_fifth_at_least_a_gib_and_at_most_the_limit() {
        assert_eq!(margin(10 * GB), 2 * GB);
        assert_eq!(margin(2 * GB), GB);
        assert_eq!(margin(GB / 2), GB / 2);
        assert_eq!(margin(0), 0);
    }

    #[test]
    fn levels_begin_below_their_limit_and_end_only_above_the_margin() {
        let limits = guard().limits(1000 * GB);
        let step = |level: Level, free_gb: f64| {
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "test values are small and positive"
            )]
            let free = (free_gb * GB as f64) as u64;
            level.next(Some(free), limits)
        };
        assert_eq!(step(Level::Ok, 50.0), Level::Ok);
        assert_eq!(step(Level::Ok, 9.9), Level::Low);
        // Back above 10 GiB, but not above 12: still low (no flapping).
        assert_eq!(step(Level::Low, 10.5), Level::Low);
        assert_eq!(step(Level::Low, 11.9), Level::Low);
        assert_eq!(step(Level::Low, 12.0), Level::Ok);
        assert_eq!(
            step(Level::Ok, 10.5),
            Level::Ok,
            "coming from ok, 10.5 is fine"
        );
        assert_eq!(step(Level::Low, 1.9), Level::Critical);
        assert_eq!(
            step(Level::Ok, 1.0),
            Level::Critical,
            "a sudden drop skips low"
        );
        // Critical ends at 3 GiB (2 + 1 margin) and falls back to low, not to ok.
        assert_eq!(step(Level::Critical, 2.5), Level::Critical);
        assert_eq!(step(Level::Critical, 3.0), Level::Low);
        assert_eq!(step(Level::Critical, 20.0), Level::Ok);
    }

    #[test]
    fn a_missing_reading_never_holds_work_back() {
        let limits = guard().limits(1000 * GB);
        assert_eq!(Level::Critical.next(None, limits), Level::Ok);
        assert_eq!(Level::Ok.next(Some(0), Limits::default()), Level::Ok);
    }

    fn place(path: &str, roles: &[Role]) -> Place {
        Place {
            path: PathBuf::from(path),
            roles: roles.to_vec(),
        }
    }

    #[test]
    fn a_report_takes_the_worst_volume_and_keeps_the_levels_between_readings() {
        let places = [
            place("/w", &[Role::Worktrees]),
            place("/d", &[Role::AppData]),
        ];
        let free = std::cell::Cell::new((50 * GB, 50 * GB));
        let read = |p: &Path| {
            let (w, d) = free.get();
            Some(Space {
                free: if p == Path::new("/w") { w } else { d },
                total: 1000 * GB,
            })
        };
        let ok = measure(&Report::default(), &places, guard(), read);
        assert_eq!(ok.level, Level::Ok);
        assert_eq!(ok.worst(), None);
        free.set((50 * GB, GB));
        let critical = measure(&ok, &places, guard(), read);
        assert_eq!(
            critical.level,
            Level::Critical,
            "the app data volume counts"
        );
        let worst = critical.worst().unwrap();
        assert_eq!(worst.roles, [Role::AppData]);
        assert_eq!(worst.release_bytes(), Some(3 * GB));
        assert_eq!(worst.free_up_bytes, 3 * GB - worst.free_bytes.unwrap());
        free.set((50 * GB, 2 * GB + GB / 2));
        assert_eq!(
            measure(&critical, &places, guard(), read).level,
            Level::Critical
        );
        free.set((50 * GB, 13 * GB));
        assert_eq!(measure(&critical, &places, guard(), read).level, Level::Ok);
    }

    #[test]
    fn a_volume_without_a_reading_is_reported_and_holds_nothing_back() {
        let places = [place("/gone/worktrees", &[Role::Worktrees])];
        let held = Report {
            level: Level::Critical,
            volumes: vec![Volume {
                roles: vec![Role::Worktrees],
                path: "/gone/worktrees".into(),
                free_bytes: Some(0),
                total_bytes: Some(GB),
                low_bytes: GB,
                critical_bytes: GB,
                level: Level::Critical,
                free_up_bytes: 2 * GB,
            }],
            paused: 2,
            cleanup: None,
            ..Report::default()
        };
        let report = measure(&held, &places, guard(), |_| None);
        assert_eq!(report.level, Level::Ok, "the pause lifts");
        assert_eq!(report.volumes[0].free_bytes, None);
        assert_eq!(report.volumes[0].low_bytes, 0);
        assert_eq!(
            report.paused, 2,
            "the caller resumes and counts the workers"
        );
    }

    #[test]
    fn the_temp_folder_has_a_reading_and_a_missing_drive_has_none() {
        let s = space(&std::env::temp_dir().join("does/not/exist")).unwrap();
        assert!(s.total >= s.free && s.total > 0);
        assert!(space(Path::new("")).is_none());
        assert!(space(Path::new("no-such-relative-folder/x")).is_none());
    }

    #[test]
    fn folders_of_one_volume_are_watched_once() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("worktrees");
        let b = dir.path().join("state");
        std::fs::create_dir_all(&b).unwrap();
        assert!(
            same_volume(&a, &b),
            "a folder not created yet counts by its parent"
        );
        let both = places(&a, &b);
        assert_eq!(both.len(), 1);
        assert_eq!(both[0].roles, [Role::Worktrees, Role::AppData]);
        assert!(!same_volume(Path::new("no-such-relative-folder"), &b));
        assert_eq!(places(Path::new("no-such-relative-folder"), &b).len(), 2);
    }

    #[test]
    fn the_report_survives_the_wire_and_reads_older_answers() {
        let report = Report {
            level: Level::Low,
            volumes: Vec::new(),
            paused: 1,
            cleanup: Some(Cleanup {
                done_for: Level::Low,
                at: 5,
                freed_bytes: 7,
                ..Cleanup::default()
            }),
            ..Report::default()
        };
        let json = serde_json::to_string(&report).unwrap();
        assert!(json.contains("\"level\":\"low\""));
        assert!(json.contains("\"done_for\":\"low\""));
        assert_eq!(serde_json::from_str::<Report>(&json).unwrap(), report);
        assert_eq!(
            serde_json::from_str::<Report>("{}").unwrap(),
            Report::default()
        );
    }

    #[test]
    fn a_satellites_suggestions_travel_and_older_sides_ignore_them() {
        use crate::autoclean::suggest::{Offer, Removal, RemovalState};
        let report = Report {
            level: Level::Low,
            suggestions: vec![Offer {
                id: "build_elsewhere:abc".into(),
                kind: "build_elsewhere".into(),
                path: r"C:\Users\me\w1162\target".into(),
                bytes: 11 * GB,
                complete: true,
                changed: Some(100),
            }],
            removals: vec![Removal {
                id: "build_elsewhere:def".into(),
                path: r"C:\Users\me\src\app\target".into(),
                state: RemovalState::Done,
                bytes: 7 * GB,
                at: 200,
                reason: None,
            }],
            ..Report::default()
        };
        let json = serde_json::to_string(&report).unwrap();
        assert!(json.contains("\"suggestions\":["), "{json}");
        assert!(json.contains("\"state\":\"done\""), "{json}");
        assert_eq!(serde_json::from_str::<Report>(&json).unwrap(), report);
        // An older satellite sends neither; nothing empty goes on the wire.
        let plain = serde_json::to_string(&Report::default()).unwrap();
        assert!(!plain.contains("suggestions") && !plain.contains("removals"));
        // An older main host reads the new report with its fields unknown to it.
        #[derive(Deserialize)]
        struct Older {
            level: Level,
            paused: u32,
        }
        let older: Older = serde_json::from_str(&json).unwrap();
        assert_eq!((older.level, older.paused), (Level::Low, 0));
    }

    #[test]
    fn a_warning_comes_only_when_the_person_must_or_can_act() {
        let report = |level: Level, cleanup: Option<Cleanup>| {
            let mut r = Report {
                level,
                cleanup,
                ..Report::default()
            };
            r.assess();
            r.attention
        };
        let done = |freed_bytes: u64, failed: bool| Cleanup {
            done_for: Level::Low,
            at: 100,
            freed_bytes,
            failed,
            ..Cleanup::default()
        };
        assert_eq!(report(Level::Ok, Some(done(0, false))), Attention::None);
        // The clean-up copes: it runs, is owed a pass, or its last pass freed space.
        let running = Cleanup {
            running: true,
            ..Cleanup::default()
        };
        assert_eq!(report(Level::Low, Some(running)), Attention::Info);
        assert_eq!(
            report(Level::Low, Some(Cleanup::default())),
            Attention::Info,
            "owed a pass: it starts at once"
        );
        assert_eq!(
            report(Level::Low, Some(done(4 * GB, false))),
            Attention::Info
        );
        // Stuck below the level after it did all it may: the rest goes only with the person.
        assert_eq!(report(Level::Low, Some(done(0, false))), Attention::Warn);
        // The clean-up failed.
        assert_eq!(report(Level::Low, Some(done(0, true))), Attention::Warn);
        // A side that says nothing of a clean-up warns as before.
        assert_eq!(report(Level::Low, None), Attention::Warn);
        // Work stopped: critical, also while a pass runs.
        assert_eq!(report(Level::Critical, Some(running)), Attention::Critical);
        assert_eq!(report(Level::Critical, None), Attention::Critical);
        // On the wire, and absent from older sides.
        let json = serde_json::to_string(&Report {
            attention: Attention::Info,
            ..Report::default()
        })
        .unwrap();
        assert!(json.contains("\"attention\":\"info\""), "{json}");
        assert_eq!(
            serde_json::from_str::<Report>("{\"level\":\"low\"}")
                .unwrap()
                .attention,
            Attention::None
        );
    }

    #[test]
    fn a_low_disk_is_announced_only_after_its_clean_up() {
        let mut c = Cleanup::default();
        // The disk runs low: a pass is owed, nothing may be announced yet.
        assert!(c.owed(Level::Low));
        assert!(!c.settled(Level::Low));
        assert!(!c.owed(Level::Ok));
        c.running = true;
        assert!(!c.owed(Level::Low), "one pass at a time");
        c.after_reading(Level::Low);
        assert!(!c.settled(Level::Low), "still running");
        // The pass ended: the next reading settles it with the free space after it.
        c.reread = true;
        c.freed_bytes = 12;
        c.after_reading(Level::Low);
        assert!(c.settled(Level::Low));
        assert!(!c.owed(Level::Low));
        // Worse: a new pass is owed before the critical warning.
        assert!(c.owed(Level::Critical));
        assert!(!c.settled(Level::Critical));
        // A pass skipped (rate limit) lets the warning through.
        c.skip(Level::Critical);
        assert!(c.settled(Level::Critical));
        // Fine again: the next low disk owes a pass again.
        c.after_reading(Level::Ok);
        assert!(c.owed(Level::Low));
        // A pass that ends while the disk is fine again settles nothing for later.
        c.running = true;
        c.reread = true;
        c.after_reading(Level::Ok);
        assert!(!c.running);
        assert!(c.owed(Level::Low));
    }

    #[test]
    fn builds_that_wait_are_announced_only_after_their_clean_up() {
        let mut c = Cleanup::default();
        // Nothing waits: nothing owed, nothing to hold back.
        assert!(!c.build_owed());
        assert!(c.build_settled());
        // Builds wait for room: a pass is owed before the app says anything.
        c.set_build_held(true);
        assert!(c.build_owed());
        assert!(!c.build_settled());
        c.running = true;
        assert!(!c.build_owed(), "one pass at a time");
        assert!(!c.build_settled());
        // The pass ended; the next reading settles it, also at a disk level that is fine.
        c.reread = true;
        c.freed_bytes = 9;
        c.after_reading(Level::Ok);
        assert!(c.build_settled());
        assert!(!c.build_owed(), "no second pass for the same wait");
        // The wait ends; the next one owes a pass again.
        c.set_build_held(false);
        assert!(c.build_settled());
        c.set_build_held(true);
        assert!(c.build_owed());
        // A pass skipped for the rate limit counts: the wait may be announced.
        c.skip_build();
        assert!(c.build_settled());
        // Skipping without a wait marks nothing.
        let mut idle = Cleanup::default();
        idle.skip_build();
        assert!(!idle.build_done);
        // On the wire, and absent from older sides.
        let json = serde_json::to_string(&c).unwrap();
        assert!(json.contains(r#""build_held":true"#), "{json}");
        let old: Cleanup = serde_json::from_str(r#"{"running":false}"#).unwrap();
        assert!(old.build_settled());
    }
}
