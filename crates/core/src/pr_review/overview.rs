//! What the app's review settings show of one repository (#2386): the review's usage in the
//! last 30 days ([`super::ledger`]) and the pull requests the review knows that have not merged
//! yet, each with what its last review used and whether it can be started again
//! ([`super::rerun`]).

use super::ledger::{self, Totals};
use super::rerun::{self, State};
use super::store::{self, Outcome, Usage};
use crate::orchestration::dispatch::lease::parse_work_key;
use serde::{Deserialize, Serialize};
use std::path::Path;

/// A pull request of the repository the review knows (not merged yet).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Open {
    /// The issue's number.
    pub issue: u64,
    pub pull: u64,
    /// The head the last review answered.
    pub head: String,
    /// Unix seconds of the record's last change.
    pub at: i64,
    /// Whether the last review ran (else it could not).
    pub reviewed: bool,
    pub findings: usize,
    pub important: usize,
    /// What the last run that reviewed used on its own.
    pub last: Option<Usage>,
    pub rerun: State,
}

/// The review's usage and open pull requests of one repository.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Overview {
    pub totals: Totals,
    /// Newest first.
    pub open: Vec<Open>,
}

/// The [`Overview`] of `account`'s repository `repo` at `now`.
#[must_use]
pub fn of_repo(state_dir: &Path, (account, repo): (&str, &str), now: i64) -> Overview {
    let totals = ledger::totals(&ledger::load(state_dir), (account, repo), now);
    let reruns = rerun::load(state_dir);
    let mut open: Vec<Open> = store::load(state_dir)
        .into_iter()
        .filter_map(|(key, record)| {
            let parsed = parse_work_key(&key)?;
            (parsed.account == account && parsed.repo == repo && !record.head.is_empty()).then(
                || Open {
                    issue: parsed.number(),
                    pull: record.pull,
                    rerun: reruns.state(&key, record.pull, &record.head),
                    reviewed: record.outcome == Outcome::Reviewed,
                    findings: record.findings.len(),
                    important: super::findings::important(&record.findings),
                    head: record.head,
                    at: record.at,
                    last: record.last,
                },
            )
        })
        .collect();
    open.sort_by_key(|o| std::cmp::Reverse(o.at));
    Overview { totals, open }
}

/// Why the app's request to review again was not taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// The review knows no open pull request `pull` in the repository.
    Unknown,
    /// The head the review answered had its forced run already, or one waits.
    Used,
}

/// The app's "Review again" on pull request `pull` of `account`'s repository `repo`.
///
/// `Ok(false)` when a request waits already (or could not be written).
///
/// # Errors
/// [`Refused`] when there is nothing to start.
pub fn request_rerun(
    state_dir: &Path,
    (account, repo): (&str, &str),
    pull: u64,
    now: i64,
) -> Result<bool, Refused> {
    let (key, record) = store::load(state_dir)
        .into_iter()
        .find(|(key, r)| {
            r.pull == pull
                && parse_work_key(key).is_some_and(|k| k.account == account && k.repo == repo)
        })
        .ok_or(Refused::Unknown)?;
    let reruns = rerun::load(state_dir);
    if matches!(
        reruns.state(&key, pull, &record.head),
        State::Pending | State::Used
    ) {
        return Err(Refused::Used);
    }
    Ok(rerun::request(state_dir, &key, pull, now).unwrap_or(false))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pr_review::Level;

    #[test]
    fn the_overview_lists_the_open_reviews_of_the_repository_and_their_rerun() {
        let dir = tempfile::tempdir().unwrap();
        let mut record = store::Record::new(5, Level::Standard, 100);
        record.head = "h1".into();
        record.outcome = Outcome::Reviewed;
        store::put(dir.path(), "a/o/r#1", record.clone()).unwrap();
        store::put(dir.path(), "a/o/x#2", record).unwrap();
        let seen = of_repo(dir.path(), ("a", "o/r"), 100);
        assert_eq!(seen.open.len(), 1);
        assert_eq!((seen.open[0].issue, seen.open[0].pull), (1, 5));
        assert_eq!(seen.open[0].rerun, State::None);
        assert_eq!(
            request_rerun(dir.path(), ("a", "o/r"), 9, 100),
            Err(Refused::Unknown)
        );
        assert_eq!(request_rerun(dir.path(), ("a", "o/r"), 5, 100), Ok(true));
        assert_eq!(
            of_repo(dir.path(), ("a", "o/r"), 100).open[0].rerun,
            State::Wanted
        );
        assert!(rerun::take_wanted(dir.path(), "a/o/r#1", 5, 101));
        rerun::grant(dir.path(), "a/o/r#1", (5, "h1"), 101).unwrap();
        assert_eq!(
            request_rerun(dir.path(), ("a", "o/r"), 5, 102),
            Err(Refused::Used)
        );
    }
}
