//! Disk budget for the log folder: total size cap, age pruning and the usage readout.
//!
//! Every process that logs runs [`enforce`] at start and every [`CLEANUP_EVERY`] (see
//! [`start_cleanup`]); concurrent runs are harmless, deleting is idempotent. What counts: every
//! `*.log*` / `*.jsonl*` file in the log folder and one level below it (worker transcripts will
//! live in `runs/`). What happens, in this order:
//!
//! 1. `*.stderr.log` (bootstrap output a service manager appends to) is truncated, never
//!    deleted, once it passes [`Budget::stderr_cap`] or is older than [`Budget::max_age`].
//! 2. Files older than [`Budget::max_age`] are deleted.
//! 3. While the total is above [`Budget::total_bytes`], the oldest remaining files are deleted.
//!
//! The current file of a live writer is never deleted: a writer holds the lock on
//! `<file>.lock` ([`super::writer`]), and a file whose sidecar is locked is skipped. Each of
//! those files is bounded by its own per-file cap, so the total stays within the budget plus at
//! most one current file per running process.

use std::fs::{self, OpenOptions};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use serde::Serialize;

use super::writer::LOCK_SUFFIX;

const MIB: u64 = 1024 * 1024;
/// Default total budget of the log folder, in MiB.
pub const DEFAULT_TOTAL_MB: u32 = 75;
/// Smallest and largest budget the setting accepts, in MiB.
pub const TOTAL_MB_RANGE: (u32, u32) = (20, 500);
/// Default age after which a log file is deleted, in days.
pub const DEFAULT_MAX_AGE_DAYS: u32 = 14;
/// Shortest and longest age the setting accepts, in days.
pub const MAX_AGE_DAYS_RANGE: (u32, u32) = (1, 90);
/// How often a running process repeats the cleanup.
pub const CLEANUP_EVERY: Duration = Duration::from_secs(6 * 60 * 60);
/// Suffix of the stderr capture files of the services; truncated instead of deleted, because a
/// service manager keeps them open.
pub const STDERR_SUFFIX: &str = ".stderr.log";
/// Cap of one `*.stderr.log` file.
pub const STDERR_CAP_BYTES: u64 = MIB;
const DAY: u64 = 24 * 60 * 60;
/// How long a held lock is re-checked before its file counts as live (see [`is_live`]).
const LIVE_GRACE: Duration = Duration::from_millis(250);
const LIVE_RETRY: Duration = Duration::from_millis(5);

/// Limits for one install's log folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Budget {
    pub total_bytes: u64,
    pub max_age: Duration,
    pub stderr_cap: u64,
}

impl Default for Budget {
    fn default() -> Self {
        Self::from_settings(None, None)
    }
}

impl Budget {
    /// Budget from the two settings (`None` = default), each clamped to its range.
    #[must_use]
    pub fn from_settings(total_mb: Option<u32>, max_age_days: Option<u32>) -> Self {
        let total = total_mb
            .unwrap_or(DEFAULT_TOTAL_MB)
            .clamp(TOTAL_MB_RANGE.0, TOTAL_MB_RANGE.1);
        let days = max_age_days
            .unwrap_or(DEFAULT_MAX_AGE_DAYS)
            .clamp(MAX_AGE_DAYS_RANGE.0, MAX_AGE_DAYS_RANGE.1);
        Self {
            total_bytes: u64::from(total) * MIB,
            max_age: Duration::from_secs(u64::from(days) * DAY),
            stderr_cap: STDERR_CAP_BYTES,
        }
    }

    /// The budget configured in `settings.json` of this install (defaults when unreadable).
    #[must_use]
    pub fn configured() -> Self {
        crate::paths::config_dir()
            .ok()
            .and_then(|dir| crate::store::settings::load_settings(&dir).ok())
            .map_or_else(Self::default, |outcome| {
                Self::from_settings(
                    outcome.settings.log_budget_mb,
                    outcome.settings.log_max_age_days,
                )
            })
    }
}

/// What the log folder holds against its budget (status window readout).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Usage {
    pub total_bytes: u64,
    pub budget_bytes: u64,
    pub files: u64,
}

/// Result of one cleanup run.
#[derive(Debug, Default)]
pub struct Report {
    pub deleted: Vec<PathBuf>,
    pub truncated: Vec<PathBuf>,
    /// Size of the folder afterwards.
    pub total_bytes: u64,
}

struct Entry {
    path: PathBuf,
    len: u64,
    modified: SystemTime,
    stderr: bool,
    live: bool,
}

fn is_log_name(name: &str) -> bool {
    !name.ends_with(LOCK_SUFFIX) && (name.contains(".log") || name.contains(".jsonl"))
}

/// `true` while another handle (a live writer, possibly this process) holds `<file>.lock`.
///
/// A child process being spawned briefly shares every open file of its parent until its `exec`
/// closes them, the lock included: a writer that just stopped, or this very probe, can look held
/// for that moment whenever any thread of the process starts a command. Only a lock still held
/// after [`LIVE_GRACE`] counts; a live writer holds it for its whole life.
fn is_live(file: &Path) -> bool {
    let mut name = file.as_os_str().to_owned();
    name.push(LOCK_SUFFIX);
    let Ok(lock) = OpenOptions::new().write(true).open(PathBuf::from(name)) else {
        return false;
    };
    let deadline = Instant::now() + LIVE_GRACE;
    loop {
        match lock.try_lock() {
            Err(fs::TryLockError::WouldBlock) if Instant::now() < deadline => {
                std::thread::sleep(LIVE_RETRY);
            }
            result => return matches!(result, Err(fs::TryLockError::WouldBlock)),
        }
    }
}

/// Whether a live process writes `file` (it holds `<file>.lock`); `gitoodo diagnose` tells a
/// running service by its log.
#[must_use]
pub fn live_writer(file: &Path) -> bool {
    is_live(file)
}

/// Files of the folder and one level below it; links are never followed or counted.
fn scan(dir: &Path, depth: u8, out: &mut Vec<Entry>, locks: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.is_dir() {
            if depth == 0 {
                scan(&path, 1, out, locks);
            }
            continue;
        }
        if !meta.is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.ends_with(LOCK_SUFFIX) {
            locks.push(path);
            continue;
        }
        if !is_log_name(&name) {
            continue;
        }
        out.push(Entry {
            live: is_live(&path),
            stderr: name.ends_with(STDERR_SUFFIX),
            len: meta.len(),
            modified: meta.modified().unwrap_or(SystemTime::UNIX_EPOCH),
            path,
        });
    }
}

/// Current usage of `dir` against `budget`.
#[must_use]
pub fn usage(dir: &Path, budget: &Budget) -> Usage {
    let mut entries = Vec::new();
    scan(dir, 0, &mut entries, &mut Vec::new());
    Usage {
        total_bytes: entries.iter().map(|e| e.len).sum(),
        budget_bytes: budget.total_bytes,
        files: entries.len() as u64,
    }
}

/// Empties `path` once it is larger than `cap`; `true` when it did.
pub fn truncate_if_over(path: &Path, cap: u64) -> bool {
    let over = fs::symlink_metadata(path).is_ok_and(|m| m.is_file() && m.len() > cap);
    over && OpenOptions::new()
        .write(true)
        .truncate(true)
        .open(path)
        .is_ok()
}

/// One cleanup run over `dir` at time `now` (a parameter so tests can fake the clock).
pub fn enforce(dir: &Path, budget: &Budget, now: SystemTime) -> Report {
    let mut entries = Vec::new();
    let mut locks = Vec::new();
    scan(dir, 0, &mut entries, &mut locks);
    let mut report = Report::default();
    let too_old = |e: &Entry| {
        now.duration_since(e.modified)
            .is_ok_and(|age| age > budget.max_age)
    };
    let mut kept = Vec::with_capacity(entries.len());
    for mut entry in entries {
        if entry.stderr {
            if (entry.len > budget.stderr_cap || (too_old(&entry) && entry.len > 0))
                && OpenOptions::new()
                    .write(true)
                    .truncate(true)
                    .open(&entry.path)
                    .is_ok()
            {
                entry.len = 0;
                report.truncated.push(entry.path.clone());
            }
            kept.push(entry);
        } else if !entry.live && too_old(&entry) && fs::remove_file(&entry.path).is_ok() {
            report.deleted.push(entry.path);
        } else {
            kept.push(entry);
        }
    }
    let mut total: u64 = kept.iter().map(|e| e.len).sum();
    if total > budget.total_bytes {
        let mut candidates: Vec<&Entry> = kept.iter().filter(|e| !e.live && !e.stderr).collect();
        candidates.sort_by_key(|e| e.modified);
        let mut gone = Vec::new();
        for entry in candidates {
            if total <= budget.total_bytes {
                break;
            }
            // A file another process still holds (Windows) stays; the next run retries.
            if fs::remove_file(&entry.path).is_ok() {
                total -= entry.len;
                gone.push(entry.path.clone());
            }
        }
        report.deleted.extend(gone);
    }
    // Lock files whose log is gone and that nobody holds.
    for lock in locks {
        let text = lock.to_string_lossy();
        let Some(target) = text.strip_suffix(LOCK_SUFFIX).map(PathBuf::from) else {
            continue;
        };
        if !target.exists() && !is_live(&target) {
            fs::remove_file(&lock).ok();
        }
    }
    report.total_bytes = total;
    report
}

/// Runs [`enforce`] on `dir` now and then every [`CLEANUP_EVERY`] on a background thread,
/// reading the budget anew each time (the user may change it in the settings).
pub fn start_cleanup(dir: PathBuf, budget: fn() -> Budget) {
    std::thread::Builder::new()
        .name("gitoodo-log-cleanup".into())
        .spawn(move || {
            loop {
                let report = enforce(&dir, &budget(), SystemTime::now());
                if !report.deleted.is_empty() || !report.truncated.is_empty() {
                    tracing::info!(
                        event = "log.cleanup",
                        component = "logging",
                        deleted = report.deleted.len(),
                        truncated = report.truncated.len(),
                        total_bytes = report.total_bytes,
                        "log folder cleaned up"
                    );
                }
                std::thread::sleep(CLEANUP_EVERY);
            }
        })
        .ok();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::logging::writer::RotatingFile;
    use std::fs::File;

    const KIB: u64 = 1024;

    fn budget(total: u64, days: u64) -> Budget {
        Budget {
            total_bytes: total,
            max_age: Duration::from_secs(days * DAY),
            stderr_cap: 4 * KIB,
        }
    }

    fn write_aged(path: &Path, len: usize, modified: SystemTime) {
        fs::write(path, vec![b'x'; len]).unwrap();
        File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(modified)
            .unwrap();
    }

    #[test]
    fn settings_are_clamped() {
        let b = Budget::from_settings(None, None);
        assert_eq!(b.total_bytes, 75 * MIB);
        assert_eq!(b.max_age, Duration::from_secs(14 * DAY));
        let b = Budget::from_settings(Some(1), Some(1000));
        assert_eq!(b.total_bytes, 20 * MIB);
        assert_eq!(b.max_age, Duration::from_secs(90 * DAY));
    }

    #[test]
    fn files_older_than_the_limit_are_pruned_with_a_fake_clock() {
        let dir = tempfile::tempdir().unwrap();
        let now = SystemTime::now() + Duration::from_secs(100 * DAY);
        let old = now - Duration::from_secs(15 * DAY);
        let fresh = now - Duration::from_secs(13 * DAY);
        write_aged(&dir.path().join("dispatcher.jsonl.2"), 10, old);
        write_aged(&dir.path().join("gitoodo.log"), 10, old);
        write_aged(&dir.path().join("classifier.jsonl"), 10, fresh);
        fs::create_dir(dir.path().join("runs")).unwrap();
        write_aged(&dir.path().join("runs/r-1.log"), 10, old);
        write_aged(&dir.path().join("notes.txt"), 10, old);
        write_aged(&dir.path().join("dispatcher.stderr.log"), 10, old);
        let report = enforce(dir.path(), &budget(MIB, 14), now);
        assert_eq!(report.deleted.len(), 3, "{:?}", report.deleted);
        assert!(!dir.path().join("dispatcher.jsonl.2").exists());
        assert!(!dir.path().join("gitoodo.log").exists());
        assert!(!dir.path().join("runs/r-1.log").exists());
        assert!(dir.path().join("classifier.jsonl").exists());
        assert!(
            dir.path().join("notes.txt").exists(),
            "not a log: untouched"
        );
        // stderr capture is emptied, not deleted (a service manager holds it open).
        assert_eq!(
            fs::metadata(dir.path().join("dispatcher.stderr.log"))
                .unwrap()
                .len(),
            0
        );
        assert_eq!(report.total_bytes, 10);
    }

    #[test]
    fn a_live_writer_keeps_its_old_file() {
        let dir = tempfile::tempdir().unwrap();
        let mut writer = RotatingFile::new(dir.path().to_path_buf(), "satellite.jsonl", KIB, 1);
        assert!(writer.write_line(b"x\n"));
        let now = SystemTime::now() + Duration::from_secs(30 * DAY);
        let report = enforce(dir.path(), &budget(MIB, 14), now);
        assert!(report.deleted.is_empty());
        assert!(dir.path().join("satellite.jsonl").exists());
        drop(writer);
        let report = enforce(dir.path(), &budget(MIB, 14), now);
        assert_eq!(report.deleted.len(), 1);
        // The lock file of the gone log is cleaned up too.
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    /// A child process spawned by any thread shares the lock of a just-stopped writer (or of the
    /// probe itself) until its `exec`; such a short hold must not keep the file alive (#835).
    #[test]
    fn a_briefly_held_lock_is_not_a_live_writer() {
        let dir = tempfile::tempdir().unwrap();
        let mut writer = RotatingFile::new(dir.path().to_path_buf(), "satellite.jsonl", KIB, 1);
        assert!(writer.write_line(b"x\n"));
        drop(writer);
        let held = File::options()
            .write(true)
            .open(dir.path().join(format!("satellite.jsonl{LOCK_SUFFIX}")))
            .unwrap();
        held.lock().unwrap();
        let release = std::thread::spawn(move || {
            std::thread::sleep(LIVE_GRACE / 5);
            drop(held);
        });
        let now = SystemTime::now() + Duration::from_secs(30 * DAY);
        let report = enforce(dir.path(), &budget(MIB, 14), now);
        release.join().unwrap();
        assert_eq!(report.deleted.len(), 1);
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn total_budget_deletes_oldest_first() {
        let dir = tempfile::tempdir().unwrap();
        let now = SystemTime::now();
        for (i, name) in ["a.jsonl.3", "a.jsonl.2", "a.jsonl.1", "b.jsonl"]
            .iter()
            .enumerate()
        {
            let age = Duration::from_secs(60 * (10 - i as u64));
            write_aged(&dir.path().join(name), 4 * KIB as usize, now - age);
        }
        let report = enforce(dir.path(), &budget(9 * KIB, 14), now);
        assert_eq!(report.total_bytes, 8 * KIB);
        assert!(!dir.path().join("a.jsonl.3").exists());
        assert!(!dir.path().join("a.jsonl.2").exists());
        assert!(dir.path().join("a.jsonl.1").exists());
        let usage = usage(dir.path(), &budget(9 * KIB, 14));
        assert_eq!(usage.total_bytes, 8 * KIB);
        assert_eq!(usage.files, 2);
        assert_eq!(usage.budget_bytes, 9 * KIB);
    }

    /// Several writers (threads standing in for processes, each with its own file) write three
    /// times the budget while cleanups run in between: afterwards the folder is within the
    /// budget plus the live current files, and no file ever exceeds its cap.
    #[test]
    fn writing_past_the_budget_keeps_the_cap() {
        let dir = tempfile::tempdir().unwrap();
        let cap = 8 * KIB;
        let generations = 3;
        let limits = budget(48 * KIB, 14);
        let mut line = vec![b'y'; 255];
        line.push(b'\n');
        let writers = 3;
        let per_writer = usize::try_from(3 * limits.total_bytes / writers).unwrap() / line.len();
        std::thread::scope(|scope| {
            for w in 0..writers {
                let dir = dir.path().to_path_buf();
                let line = line.clone();
                scope.spawn(move || {
                    let mut file =
                        RotatingFile::new(dir.clone(), &format!("w{w}.jsonl"), cap, generations);
                    for i in 0..per_writer {
                        assert!(file.write_line(&line));
                        if i % 50 == 0 {
                            enforce(&dir, &limits, SystemTime::now());
                        }
                        let current = fs::metadata(dir.join(format!("w{w}.jsonl"))).unwrap();
                        assert!(current.len() <= cap);
                    }
                    // Keep the lock until every writer is done, like a running process.
                    std::thread::sleep(Duration::from_millis(50));
                    enforce(&dir, &limits, SystemTime::now());
                    drop(file);
                });
            }
        });
        let report = enforce(dir.path(), &limits, SystemTime::now());
        assert!(
            report.total_bytes <= limits.total_bytes,
            "{} > {}",
            report.total_bytes,
            limits.total_bytes
        );
        for entry in fs::read_dir(dir.path()).unwrap().flatten() {
            assert!(entry.metadata().unwrap().len() <= cap);
        }
    }

    #[test]
    fn oversized_file_is_truncated() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("daemon.log");
        fs::write(&path, vec![b'z'; 100]).unwrap();
        assert!(!truncate_if_over(&path, 100));
        assert!(truncate_if_over(&path, 99));
        assert_eq!(fs::metadata(&path).unwrap().len(), 0);
        assert!(!truncate_if_over(&dir.path().join("missing.log"), 1));
    }
}
