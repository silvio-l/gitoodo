//! What every review run used, in `<state dir>/pr-review-runs.json` (#2386): one entry per run
//! that called the agent, kept for [`KEEP_SECS`] even after its pull request merged, so the
//! settings can show per repository how many reviews ran in the last 30 days and what they used.
//!
//! An entry holds the issue's key, the pull request, and the run's [`Usage`]: time, duration,
//! head, level, calls, tokens and the cost the agents reported. No prompt, no answer, no token.

use super::store::{Spent, Usage};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex, PoisonError};

pub const FILE_NAME: &str = "pr-review-runs.json";

/// Runs older than this are dropped on the next write and never counted.
pub const KEEP_SECS: i64 = 30 * 24 * 3600;

/// The most runs the file keeps (the newest).
const MAX_ENTRIES: usize = 5000;

/// Writes of this process one after another (two reviews may end at the same time).
static WRITE: LazyLock<Mutex<()>> = LazyLock::new(|| Mutex::new(()));

/// One run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    /// The issue's key (`<account>/<owner/repo>#n`).
    pub key: String,
    pub pull: u64,
    #[serde(flatten)]
    pub usage: Usage,
}

impl Entry {
    /// Whether the run belongs to repository `repo` of account `account`.
    #[must_use]
    pub fn of_repo(&self, account: &str, repo: &str) -> bool {
        crate::work_key::WorkKey::parse(&self.key)
            .is_some_and(|k| k.account == account && k.repo == repo)
    }
}

#[must_use]
pub fn path_in(state_dir: &Path) -> PathBuf {
    state_dir.join(FILE_NAME)
}

/// Every run in the file, oldest first; a missing or broken file holds none.
#[must_use]
pub fn load(state_dir: &Path) -> Vec<Entry> {
    std::fs::read_to_string(path_in(state_dir))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

/// Adds the run `usage` of `key`'s pull request `pull`; runs older than [`KEEP_SECS`] go.
///
/// # Errors
/// The file cannot be written.
pub fn log(state_dir: &Path, key: &str, pull: u64, usage: Usage) -> std::io::Result<()> {
    let _guard = WRITE.lock().unwrap_or_else(PoisonError::into_inner);
    let now = usage.at;
    let mut entries = load(state_dir);
    entries.push(Entry {
        key: key.to_owned(),
        pull,
        usage,
    });
    entries.retain(|e| now - e.usage.at <= KEEP_SECS);
    entries.sort_by_key(|e| e.usage.at);
    let extra = entries.len().saturating_sub(MAX_ENTRIES);
    entries.drain(..extra);
    std::fs::create_dir_all(state_dir)?;
    let path = path_in(state_dir);
    let tmp = path.with_extension("json.tmp");
    std::fs::write(
        &tmp,
        serde_json::to_vec_pretty(&entries).map_err(std::io::Error::other)?,
    )?;
    std::fs::rename(&tmp, &path)
}

/// What the reviews of one repository used in the last 30 days.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Totals {
    /// Review runs that called the agent (failed ones included).
    pub reviews: u32,
    /// Runs among them that ended without a result.
    pub failed: u32,
    /// Runs without a cost for every call: then the total cost is unknown or only a part.
    pub uncosted_reviews: u32,
    pub spent: Spent,
    /// The newest runs first, at most [`RECENT`].
    pub recent: Vec<Entry>,
}

/// Runs [`totals`] lists one by one.
pub const RECENT: usize = 10;

/// What the reviews of `account`'s repository `repo` used in the [`KEEP_SECS`] up to `now`.
#[must_use]
pub fn totals(entries: &[Entry], (account, repo): (&str, &str), now: i64) -> Totals {
    let mut out = Totals::default();
    let mut mine: Vec<&Entry> = entries
        .iter()
        .filter(|e| now - e.usage.at <= KEEP_SECS && e.of_repo(account, repo))
        .collect();
    for entry in &mine {
        out.reviews += 1;
        out.failed += u32::from(entry.usage.failed);
        out.uncosted_reviews += u32::from(entry.usage.spent.cost().is_none());
        out.spent.absorb(&entry.usage.spent);
    }
    mine.sort_by_key(|e| std::cmp::Reverse(e.usage.at));
    out.recent = mine.into_iter().take(RECENT).cloned().collect();
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pr_review::Level;

    fn usage(at: i64, input: u64, cost: Option<f64>) -> Usage {
        let mut spent = Spent::default();
        spent.add(&crate::triage::agent::Usage {
            input,
            cached: 0,
            output: 1,
            cost_usd: cost,
        });
        Usage {
            at,
            secs: 60,
            head: format!("h{at}"),
            level: Level::Standard,
            forced: false,
            failed: false,
            spent,
        }
    }

    /// Contract (#2386): every run is kept on its own, and the repository's 30 days sum only its
    /// own runs; a run without a cost makes the total's cost unknown, never a smaller number.
    #[test]
    fn runs_are_kept_one_by_one_and_summed_per_repository() {
        let dir = tempfile::tempdir().unwrap();
        let day = 24 * 3600;
        log(dir.path(), "a/o/r#1", 5, usage(day, 100, Some(0.5))).unwrap();
        log(dir.path(), "a/o/r#1", 5, usage(2 * day, 50, Some(0.25))).unwrap();
        log(dir.path(), "a/o/other#2", 6, usage(2 * day, 999, None)).unwrap();
        let entries = load(dir.path());
        assert_eq!(entries.len(), 3, "one entry per run, not one sum per issue");
        let totals = totals(&entries, ("a", "o/r"), 3 * day);
        assert_eq!((totals.reviews, totals.spent.input), (2, 150));
        assert_eq!(totals.spent.cost(), Some(0.75));
        assert_eq!(totals.recent[0].usage.at, 2 * day, "newest first");
        // Past 30 days the first run no longer counts.
        let later = super::totals(&entries, ("a", "o/r"), day + KEEP_SECS + 1);
        assert_eq!(later.reviews, 1);
        // A run without a cost: the cost is unknown for it and for the sum.
        log(dir.path(), "a/o/r#3", 7, usage(3 * day, 10, None)).unwrap();
        let mixed = super::totals(&load(dir.path()), ("a", "o/r"), 3 * day);
        assert_eq!((mixed.reviews, mixed.uncosted_reviews), (3, 1));
        assert_eq!(mixed.spent.cost(), None);
        assert_eq!(
            mixed.spent.cost_usd,
            Some(0.75),
            "the known part stays apart"
        );
        // A write drops what is older than 30 days.
        log(
            dir.path(),
            "a/o/r#3",
            7,
            usage(day + KEEP_SECS + 10, 1, None),
        )
        .unwrap();
        assert!(load(dir.path()).iter().all(|e| e.usage.at > day));
    }
}
