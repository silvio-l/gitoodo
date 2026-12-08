//! Reminders to running workers about their build output. The automatic removal of build output
//! (#970, #971) only reaches worktrees without a worker; a long-running worker keeps piling up
//! build folders (several gigabytes per worktree are common). So the dispatcher measures each
//! running worker's build output with the same detection ([`super::apply::build_output`]) and
//! reminds the worker, at a turn boundary only, to remove what it no longer needs:
//!
//! * when its build output is large ([`LARGE_BYTES`]) or a large share of the free space, or
//!   the disk runs low (below its warning level plus the margin);
//! * at most every [`EVERY_SECS`] per worker, sooner ([`LOW_EVERY_SECS`]) while the disk runs
//!   low and keeps getting fuller;
//! * never for less than [`SMALL_BYTES`].
//!
//! The build output of a worker that waits, is paused or idles for long goes directly, and while
//! the disk runs low the incremental caches of a working one ([`super::priority`], #1418); the
//! worker is told with [`cleared`] or [`trimmed`]. The decisions are pure; the dispatcher brings
//! the facts.

use super::disk;

const MIB: u64 = 1024 * 1024;
const GIB: u64 = 1024 * MIB;

/// Build output from which a worker is reminded whatever the disk says.
pub const LARGE_BYTES: u64 = 5 * GIB;
/// Build output below which a worker is never reminded and nothing is removed for it.
pub const SMALL_BYTES: u64 = 512 * MIB;
/// Shortest time between two reminders to one worker.
pub const EVERY_SECS: i64 = 45 * 60;
/// Shortest time between two reminders while the disk runs low and keeps getting fuller.
pub const LOW_EVERY_SECS: i64 = 10 * 60;
/// How much fuller the disk must have got since the last reminder for a sooner one.
pub const FULLER_BY: u64 = GIB / 2;
/// Most folders a reminder names.
const NAMED: usize = 3;

/// The worktree root's volume: free bytes and its warning level (0: the guard is off).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Disk {
    pub free: u64,
    pub low: u64,
}

impl Disk {
    /// Runs low: under the warning level plus its margin, where the automatic removal of idle
    /// worktrees' build output starts too.
    #[must_use]
    pub fn low(&self) -> bool {
        self.low > 0 && self.free < self.low.saturating_add(disk::margin(self.low))
    }

    /// Under the warning level itself: new workers wait already.
    #[must_use]
    pub const fn short(&self) -> bool {
        self.low > 0 && self.free < self.low
    }
}

/// The last reminder to a worker: when, and the free space then.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Last {
    pub at: i64,
    pub free: u64,
}

/// Why a worker is reminded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// The disk runs low.
    DiskLow,
    /// Its build output reached [`LARGE_BYTES`].
    Large,
    /// Its build output is at least a quarter of the free space.
    Share,
}

impl Why {
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::DiskLow => "disk_low",
            Self::Large => "large",
            Self::Share => "share_of_free",
        }
    }
}

/// Whether a worker whose worktree holds `build` bytes of build output is reminded at `now`:
/// `disk` the worktree root's volume (`None`: no reading), `last` its last reminder.
#[must_use]
pub fn due(build: u64, disk: Option<Disk>, last: Option<Last>, now: i64) -> Option<Why> {
    if build < SMALL_BYTES {
        return None;
    }
    let low = disk.is_some_and(|d| d.low());
    let why = if low {
        Why::DiskLow
    } else if build >= LARGE_BYTES {
        Why::Large
    } else if disk.is_some_and(|d| build.saturating_mul(4) >= d.free) {
        Why::Share
    } else {
        return None;
    };
    let Some(last) = last else {
        return Some(why);
    };
    let gap = now.saturating_sub(last.at);
    let fuller = disk.is_some_and(|d| d.free.saturating_add(FULLER_BY) <= last.free);
    (gap >= EVERY_SECS || (low && fuller && gap >= LOW_EVERY_SECS)).then_some(why)
}

/// `bytes` as people read it: "12.3 GB", "850 MB".
#[must_use]
pub fn size(bytes: u64) -> String {
    const GB: u64 = 1_000_000_000;
    const MB: u64 = 1_000_000;
    if bytes >= GB {
        let tenths = (bytes + GB / 20) / (GB / 10);
        format!("{}.{} GB", tenths / 10, tenths % 10)
    } else {
        format!("{} MB", (bytes + MB / 2) / MB)
    }
}

/// The largest folders by name, at most [`NAMED`], "and N more" for the rest.
fn named(folders: &[String]) -> String {
    let mut text = folders
        .iter()
        .take(NAMED)
        .map(|f| format!("`{f}`"))
        .collect::<Vec<_>>()
        .join(", ");
    if folders.len() > NAMED {
        text.push_str(&format!(" and {} more", folders.len() - NAMED));
    }
    text
}

/// The reminder typed into a worker at a turn boundary: the size, the folders (largest first)
/// and the rule. One line.
#[must_use]
pub fn reminder(bytes: u64, folders: &[String], why: Why) -> String {
    let disk = if why == Why::DiskLow {
        " The disk is running low."
    } else {
        ""
    };
    format!(
        "Gitoodo: your worktree holds {} of build output ({}).{disk} Remove the build output you \
         no longer need now or as soon as your current build and test cycle is done: it is \
         git-ignored and the next build creates it again. Never delete sources, anything git \
         tracks, or caches outside your worktree. Then go on with your issue.",
        size(bytes),
        named(folders)
    )
}

/// What a worker is told once Gitoodo removed its build output while it waited (paused, at its
/// usage limit, waiting for a person or idle for long).
#[must_use]
pub fn cleared(bytes: u64, folders: &[String]) -> String {
    format!(
        "Gitoodo: while you were waiting, Gitoodo removed {} of build output from your worktree \
         ({}) to keep the disk from filling up. The next build creates it again; nothing else was \
         touched. Go on with your issue.",
        size(bytes),
        named(folders)
    )
}

/// What a working worker is told once Gitoodo removed its incremental build caches because the
/// disk ran low.
#[must_use]
pub fn trimmed(bytes: u64) -> String {
    format!(
        "Gitoodo: the disk ran low, so Gitoodo removed {} of incremental build caches \
         (`target/<profile>/incremental`) from your worktree while no build ran. The next build \
         takes a little longer; nothing else was touched. Go on with your issue.",
        size(bytes)
    )
}

/// What a working worker is told once Gitoodo removed its incremental build caches because its
/// worktree's build output grew large ([`super::priority::LARGE_RUNNING_BYTES`]). It starts like
/// a reminder, so a line left unsent in the input box is known as Gitoodo's.
#[must_use]
pub fn trimmed_large(bytes: u64) -> String {
    format!(
        "Gitoodo: your worktree holds more than {} of build output, so Gitoodo removed {} of \
         incremental build caches (`target/<profile>/incremental`) while no build ran. The next \
         build takes a little longer; nothing else was touched. Go on with your issue.",
        size(super::priority::LARGE_RUNNING_BYTES),
        size(bytes)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 100_000;
    /// A 460 GB disk with a warning level of 10 GiB.
    const fn disk(free: u64) -> Option<Disk> {
        Some(Disk {
            free,
            low: 10 * GIB,
        })
    }

    #[test]
    fn a_worker_is_reminded_when_its_build_output_is_large_or_the_disk_runs_low() {
        // Plenty of space and little build output: nothing.
        assert_eq!(due(2 * GIB, disk(200 * GIB), None, NOW), None);
        // Large build output on its own.
        assert_eq!(due(6 * GIB, disk(200 * GIB), None, NOW), Some(Why::Large));
        assert_eq!(due(6 * GIB, None, None, NOW), Some(Why::Large));
        // A quarter of the free space.
        assert_eq!(due(4 * GIB, disk(16 * GIB), None, NOW), Some(Why::Share));
        // The disk runs low (within the margin above the warning level): even 1 GiB is worth it.
        assert_eq!(due(GIB, disk(11 * GIB), None, NOW), Some(Why::DiskLow));
        assert_eq!(due(GIB, disk(5 * GIB), None, NOW), Some(Why::DiskLow));
        // Below the floor never, however full the disk.
        assert_eq!(due(SMALL_BYTES - 1, disk(GIB), None, NOW), None);
        // A guard switched off says nothing about the disk.
        let off = Some(Disk {
            free: 3 * GIB,
            low: 0,
        });
        assert_eq!(due(GIB, off, None, NOW), Some(Why::Share));
        assert_eq!(due(GIB / 2 + GIB / 4, None, None, NOW), None);
    }

    #[test]
    fn reminders_are_rate_limited_per_worker_and_sooner_while_the_disk_fills() {
        let last = |ago: i64, free: u64| {
            Some(Last {
                at: NOW - ago,
                free,
            })
        };
        // At most once per interval.
        assert_eq!(
            due(8 * GIB, disk(200 * GIB), last(60, 200 * GIB), NOW),
            None
        );
        assert_eq!(
            due(
                8 * GIB,
                disk(200 * GIB),
                last(EVERY_SECS - 1, 200 * GIB),
                NOW
            ),
            None
        );
        assert_eq!(
            due(8 * GIB, disk(200 * GIB), last(EVERY_SECS, 200 * GIB), NOW),
            Some(Why::Large)
        );
        // Low and getting fuller: sooner, but not before the short interval.
        assert_eq!(
            due(3 * GIB, disk(6 * GIB), last(LOW_EVERY_SECS, 8 * GIB), NOW),
            Some(Why::DiskLow)
        );
        assert_eq!(
            due(
                3 * GIB,
                disk(6 * GIB),
                last(LOW_EVERY_SECS - 1, 8 * GIB),
                NOW
            ),
            None
        );
        // Low but not fuller (or barely): the normal interval.
        assert_eq!(
            due(3 * GIB, disk(6 * GIB), last(LOW_EVERY_SECS, 6 * GIB), NOW),
            None
        );
        assert_eq!(
            due(
                3 * GIB,
                disk(6 * GIB),
                last(LOW_EVERY_SECS, 6 * GIB + FULLER_BY - 1),
                NOW
            ),
            None
        );
        // Fuller but not low: the normal interval.
        assert_eq!(
            due(
                6 * GIB,
                disk(100 * GIB),
                last(LOW_EVERY_SECS, 150 * GIB),
                NOW
            ),
            None
        );
    }

    #[test]
    fn the_texts_name_the_size_and_the_largest_folders() {
        let folders: Vec<String> = ["target", "web/node_modules", "dist", "out"]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let text = reminder(12_340_000_000, &folders, Why::Large);
        assert!(text.starts_with("Gitoodo: your worktree holds 12.3 GB of build output"));
        assert!(text.contains("(`target`, `web/node_modules`, `dist` and 1 more)"));
        assert!(text.contains("Never delete sources"));
        assert!(!text.contains("running low"));
        assert!(reminder(GIB, &folders[..1], Why::DiskLow).contains("The disk is running low."));
        let done = cleared(850_000_000, &folders[..1]);
        assert!(done.contains("removed 850 MB of build output from your worktree (`target`)"));
        assert!(done.contains("while you were waiting"));
        let trim = trimmed(3_000_000_000);
        assert!(trim.contains("removed 3.0 GB of incremental build caches"));
        assert!(!trim.contains('\n'));
        let large = trimmed_large(3_000_000_000);
        assert!(large.starts_with("Gitoodo: your worktree holds more than 8.6 GB"));
        assert!(large.contains("removed 3.0 GB of incremental build caches"));
        assert!(!large.contains('\n') && !large.contains("disk ran low"));
        assert!(done.contains("The next build creates it again"));
        assert!(
            !text.contains('\n') && !done.contains('\n'),
            "one line each"
        );
        assert_eq!(size(999_000_000), "999 MB");
        assert_eq!(size(1_049_999_999), "1.0 GB");
        assert_eq!(size(1_050_000_000), "1.1 GB");
    }
}
