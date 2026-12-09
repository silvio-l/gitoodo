//! The emergency brake's record (#2997, part of #2987): the watchdog ends a process of a run at
//! once when it holds deleted but open files of more than [`DELETED_OPEN_BYTES`] or when a file
//! of the run grows by [`GROWTH_BYTES`] within [`GROWTH_WINDOW_SECS`]. What it ended is written
//! to `<state>/emergency-stops/<run folder>.json`, so the card of the run says it afterwards as
//! a finished note without a question ([`EmergencyStop`] on the board's issue).

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Deleted files a process keeps open: more than this ends it (1 GiB).
pub const DELETED_OPEN_BYTES: u64 = 1 << 30;
/// A file of the run that grows by this much within [`GROWTH_WINDOW_SECS`] ends its process (5 GiB).
pub const GROWTH_BYTES: u64 = 5 << 30;
/// The window of the growth limit: ten minutes.
pub const GROWTH_WINDOW_SECS: u64 = 10 * 60;
/// How long the board shows the note after the stop.
pub const SHOW_SECS: i64 = 24 * 3600;
/// Most notes kept per run.
const KEEP: usize = 5;

/// One process the brake ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EmergencyStop {
    /// The program's name.
    pub program: String,
    /// `deleted_open` or `growing`.
    pub reason: String,
    /// Bytes the stop gave back (0 when it is not known).
    pub freed: u64,
    /// Unix seconds.
    pub at: i64,
}

fn path(state_dir: &Path, run_folder: &str) -> PathBuf {
    let safe: String = run_folder
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        .collect();
    state_dir
        .join("emergency-stops")
        .join(format!("{safe}.json"))
}

/// Adds `stop` to the notes of the run folder `run_folder` (best effort).
pub fn record(state_dir: &Path, run_folder: &str, stop: EmergencyStop) {
    let mut all = load_all(state_dir, run_folder);
    all.push(stop);
    let skip = all.len().saturating_sub(KEEP);
    let all: Vec<_> = all.into_iter().skip(skip).collect();
    let file = path(state_dir, run_folder);
    if let Some(dir) = file.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(text) = serde_json::to_vec(&all) {
        let _ = std::fs::write(file, text);
    }
}

fn load_all(state_dir: &Path, run_folder: &str) -> Vec<EmergencyStop> {
    std::fs::read(path(state_dir, run_folder))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

/// The note the board shows for the run of `key`: the newest stop within [`SHOW_SECS`], its
/// freed space summed over the stops of that window.
#[must_use]
pub fn load(state_dir: &Path, key: &str, now: i64) -> Option<EmergencyStop> {
    let all: Vec<_> = load_all(state_dir, &crate::autoclean::run_tmp::name(key))
        .into_iter()
        .filter(|s| now - s.at <= SHOW_SECS)
        .collect();
    let mut last = all.last()?.clone();
    last.freed = all.iter().map(|s| s.freed).sum();
    Some(last)
}

/// Forgets the notes of the run of `key` (a new run starts clean).
pub fn clear(state_dir: &Path, key: &str) {
    let _ = std::fs::remove_file(path(state_dir, &crate::autoclean::run_tmp::name(key)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_board_reads_the_newest_stop_with_the_freed_space_summed() {
        let dir = tempfile::tempdir().unwrap();
        let key = "a/b#1";
        let name = crate::autoclean::run_tmp::name(key);
        assert!(load(dir.path(), key, 100).is_none());
        let stop = |at, freed| EmergencyStop {
            program: "node".into(),
            reason: "deleted_open".into(),
            freed,
            at,
        };
        record(dir.path(), &name, stop(10, 5));
        record(dir.path(), &name, stop(50, 7));
        let got = load(dir.path(), key, 100).unwrap();
        assert_eq!((got.at, got.freed), (50, 12));
        assert!(load(dir.path(), key, 50 + SHOW_SECS + 1).is_none());
        clear(dir.path(), key);
        assert!(load(dir.path(), key, 100).is_none());
    }
}
