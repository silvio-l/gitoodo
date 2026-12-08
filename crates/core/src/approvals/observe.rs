//! Observation report of an approval policy in `mode: observe` (#2388): for every pull request
//! the policy looked at, what it would have decided (merge, wait, leave the merge to a person,
//! block) and what actually happened (merged by Gitoodo or someone else, closed without a merge).
//! Kept in `<state dir>/pr-approvals-observed.json` for 30 days, so the repository settings can
//! show the agreement beside the switch to `mode: enforce`.
//!
//! Nothing is noted in `mode: enforce` or without a policy file: only [`note`] adds entries, and
//! the approval check calls it in observe mode only.

use super::count::Verdict;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub const FILE_NAME: &str = "pr-approvals-observed.json";

/// Entries untouched for this long are dropped on the next write and left out of the report.
pub const KEEP_SECS: i64 = 30 * 24 * 3600;

/// What the observed policy would have done with the pull request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Decision {
    /// Gitoodo may merge.
    Merge,
    /// Still waiting for approvals (or for Gitoodo's own review).
    Wait,
    /// Approved, but a person merges (`gitoodo: waits`).
    ManualMerge,
    /// Blocked (`gitoodo: blocks`) or refused by a trusted person.
    Block,
}

impl Decision {
    #[must_use]
    pub fn of(verdict: &Verdict) -> Self {
        match verdict {
            Verdict::Allowed { .. } => Self::Merge,
            Verdict::ReviewPending | Verdict::Waiting { .. } => Self::Wait,
            Verdict::ManualMerge { .. } => Self::ManualMerge,
            Verdict::Blocked { .. } | Verdict::Rejected { .. } => Self::Block,
        }
    }
}

/// What actually happened to the pull request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Outcome {
    /// Merged: by Gitoodo itself (also through the forge's auto-merge it switched on), or by
    /// somebody else.
    Merged { by_gitoodo: bool },
    /// Closed without a merge.
    Closed,
}

/// How the policy's decision and the actual outcome differ.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Deviation {
    /// The policy would have blocked, the pull request was merged.
    BlockedButMerged,
    /// The policy would still have waited for approvals, the pull request was merged.
    WaitingButMerged,
    /// The policy would have left the merge to a person, Gitoodo merged.
    ManualButMergedByGitoodo,
    /// The policy would have merged, a person closed the pull request instead.
    MergeButClosed,
}

/// Compares the policy's `decision` with the actual `outcome`; `None` when they agree.
#[must_use]
pub fn compare(decision: Decision, outcome: Outcome) -> Option<Deviation> {
    match (decision, outcome) {
        (Decision::Block, Outcome::Merged { .. }) => Some(Deviation::BlockedButMerged),
        (Decision::Wait, Outcome::Merged { .. }) => Some(Deviation::WaitingButMerged),
        (Decision::ManualMerge, Outcome::Merged { by_gitoodo: true }) => {
            Some(Deviation::ManualButMergedByGitoodo)
        }
        (Decision::Merge, Outcome::Closed) => Some(Deviation::MergeButClosed),
        (Decision::Merge, Outcome::Merged { .. })
        | (Decision::ManualMerge, Outcome::Merged { by_gitoodo: false } | Outcome::Closed)
        | (Decision::Wait | Decision::Block, Outcome::Closed) => None,
    }
}

/// One observed pull request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Observation {
    pub pull: u64,
    /// The policy's last decision before the outcome.
    pub decision: Decision,
    /// Approvals the policy still missed at that decision.
    #[serde(default)]
    pub missing: u32,
    /// Who had approved at that decision.
    #[serde(default)]
    pub approved: Vec<String>,
    /// `None` while the pull request is open.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome: Option<Outcome>,
    /// Unix seconds of the last update (the outcome's time once settled).
    pub at: i64,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct File {
    #[serde(default)]
    entries: BTreeMap<String, Observation>,
}

fn path_in(state_dir: &Path) -> PathBuf {
    state_dir.join(FILE_NAME)
}

fn load(state_dir: &Path) -> File {
    let Ok(bytes) = std::fs::read(path_in(state_dir)) else {
        return File::default();
    };
    serde_json::from_slice(&bytes).unwrap_or_default()
}

fn save(state_dir: &Path, mut file: File, now: i64) -> Result<(), std::io::Error> {
    file.entries
        .retain(|_, o| now.saturating_sub(o.at) <= KEEP_SECS);
    std::fs::create_dir_all(state_dir)?;
    let path = path_in(state_dir);
    let tmp = path.with_extension("json.tmp");
    let data = serde_json::to_vec_pretty(&file).map_err(std::io::Error::other)?;
    std::fs::write(&tmp, data)?;
    std::fs::rename(&tmp, &path)
}

/// Notes the observed policy's `verdict` for the open pull request `pull` of issue `key`
/// (`account/owner/name#number`). A settled entry of the same pull request stays as it is.
///
/// # Errors
/// I/O error writing the state file.
pub fn note(
    state_dir: &Path,
    key: &str,
    pull: u64,
    verdict: &Verdict,
    now: i64,
) -> Result<(), std::io::Error> {
    let mut file = load(state_dir);
    if file
        .entries
        .get(key)
        .is_some_and(|o| o.pull == pull && o.outcome.is_some())
    {
        return Ok(());
    }
    let (missing, approved) = match verdict {
        Verdict::Allowed { approved, .. } | Verdict::ManualMerge { approved, .. } => {
            (0, approved.clone())
        }
        Verdict::Waiting {
            missing, approved, ..
        } => (missing.iter().map(|m| m.needed).sum(), approved.clone()),
        Verdict::ReviewPending | Verdict::Blocked { .. } | Verdict::Rejected { .. } => {
            (0, Vec::new())
        }
    };
    let observation = Observation {
        pull,
        decision: Decision::of(verdict),
        missing,
        approved,
        outcome: None,
        at: now,
    };
    if file.entries.get(key) == Some(&observation) {
        return Ok(());
    }
    file.entries.insert(key.to_owned(), observation);
    save(state_dir, file, now)
}

/// Drops the open observation of issue `key`: the policy now enforces, so its outcome no longer
/// tells how the observed rules would have done. A settled entry stays.
///
/// # Errors
/// I/O error writing the state file.
pub fn drop_open(state_dir: &Path, key: &str, now: i64) -> Result<(), std::io::Error> {
    let mut file = load(state_dir);
    if !file.entries.get(key).is_some_and(|o| o.outcome.is_none()) {
        return Ok(());
    }
    file.entries.remove(key);
    save(state_dir, file, now)
}

/// Settles the open observation of issue `key` with `outcome`. Without an open observation
/// (policy not observed, or already settled) nothing changes.
///
/// # Errors
/// I/O error writing the state file.
pub fn settle(
    state_dir: &Path,
    key: &str,
    outcome: Outcome,
    now: i64,
) -> Result<(), std::io::Error> {
    let mut file = load(state_dir);
    let Some(entry) = file.entries.get_mut(key).filter(|o| o.outcome.is_none()) else {
        return Ok(());
    };
    entry.outcome = Some(outcome);
    entry.at = now;
    save(state_dir, file, now)
}

fn repo_of(key: &str) -> Option<&str> {
    key.rsplit_once('#').map(|(repo, _)| repo)
}

/// One deviating pull request in the [`Report`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Deviating {
    pub pull: u64,
    /// The pull request's web page (filled by the caller, which knows the forge).
    pub url: String,
    pub kind: Deviation,
    pub decision: Decision,
    pub outcome: Outcome,
    pub missing: u32,
    pub approved: Vec<String>,
    pub at: i64,
}

/// Agreement of the observed policy with what happened, over the last 30 days.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Report {
    /// Pull requests with a decision and an outcome.
    pub observed: u32,
    /// Agreement in percent, rounded; `None` without observed pull requests.
    pub agreement: Option<u8>,
    /// The deviating pull requests, newest first.
    pub deviations: Vec<Deviating>,
}

/// The [`Report`] of repository `repo` (`account/owner/name`) at `now`; `link` gives the web page
/// of a pull request number.
#[must_use]
pub fn report(state_dir: &Path, repo: &str, now: i64, link: impl Fn(u64) -> String) -> Report {
    let settled: Vec<Observation> = load(state_dir)
        .entries
        .into_iter()
        .filter(|(key, o)| repo_of(key) == Some(repo) && now.saturating_sub(o.at) <= KEEP_SECS)
        .map(|(_, o)| o)
        .filter(|o| o.outcome.is_some())
        .collect();
    summarize(&settled, link)
}

fn summarize(settled: &[Observation], link: impl Fn(u64) -> String) -> Report {
    let mut deviations: Vec<Deviating> = settled
        .iter()
        .filter_map(|o| {
            let outcome = o.outcome?;
            let kind = compare(o.decision, outcome)?;
            Some(Deviating {
                pull: o.pull,
                url: link(o.pull),
                kind,
                decision: o.decision,
                outcome,
                missing: o.missing,
                approved: o.approved.clone(),
                at: o.at,
            })
        })
        .collect();
    deviations.sort_by(|a, b| b.at.cmp(&a.at).then(b.pull.cmp(&a.pull)));
    let observed = u32::try_from(settled.len()).unwrap_or(u32::MAX);
    let deviating = u32::try_from(deviations.len()).unwrap_or(u32::MAX);
    let agreement = (observed > 0).then(|| {
        let agreeing = u64::from(observed - deviating);
        let percent = (agreeing * 100 + u64::from(observed) / 2) / u64::from(observed);
        u8::try_from(percent).unwrap_or(100)
    });
    Report {
        observed,
        agreement,
        deviations,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::approvals::count::Missing;

    const DAY: i64 = 24 * 3600;

    fn merged(by_gitoodo: bool) -> Outcome {
        Outcome::Merged { by_gitoodo }
    }

    #[test]
    fn decision_and_outcome_compare_into_agreement_or_the_named_deviation() {
        use Decision::{Block, ManualMerge, Merge, Wait};
        use Deviation::{
            BlockedButMerged, ManualButMergedByGitoodo, MergeButClosed, WaitingButMerged,
        };
        let cases = [
            (Merge, merged(true), None),
            (Merge, merged(false), None),
            (Merge, Outcome::Closed, Some(MergeButClosed)),
            (Wait, merged(true), Some(WaitingButMerged)),
            (Wait, merged(false), Some(WaitingButMerged)),
            (Wait, Outcome::Closed, None),
            (ManualMerge, merged(true), Some(ManualButMergedByGitoodo)),
            (ManualMerge, merged(false), None),
            (ManualMerge, Outcome::Closed, None),
            (Block, merged(true), Some(BlockedButMerged)),
            (Block, merged(false), Some(BlockedButMerged)),
            (Block, Outcome::Closed, None),
        ];
        for (decision, outcome, expected) in cases {
            assert_eq!(
                compare(decision, outcome),
                expected,
                "{decision:?} {outcome:?}"
            );
        }
        assert_eq!(
            Decision::of(&Verdict::Rejected { by: "ann".into() }),
            Decision::Block
        );
        assert_eq!(Decision::of(&Verdict::ReviewPending), Decision::Wait);
    }

    #[test]
    fn report_counts_settled_pull_requests_of_the_repository_within_30_days() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path();
        let now = 100 * DAY;
        let waiting = Verdict::Waiting {
            missing: vec![Missing {
                req: crate::approvals::eval::Requirement {
                    seats: 3,
                    from: Vec::new(),
                    exclude_authors: true,
                    source: crate::approvals::eval::Source::Default,
                    files: Vec::new(),
                },
                have: Vec::new(),
                needed: 2,
            }],
            approved: vec!["ann".into()],
            expired: Vec::new(),
            waits_for_review: false,
        };
        let allowed = Verdict::Allowed {
            approved: vec!["bob".into()],
            unreviewed: Default::default(),
        };
        // Agrees: allowed and merged.
        note(state, "a/o/r#1", 11, &allowed, now - DAY).unwrap();
        settle(state, "a/o/r#1", merged(true), now - DAY).unwrap();
        // Deviates: still waiting, merged anyway.
        note(state, "a/o/r#2", 12, &waiting, now - 2 * DAY).unwrap();
        settle(state, "a/o/r#2", merged(true), now - 2 * DAY).unwrap();
        // Agrees: blocked and closed.
        note(
            state,
            "a/o/r#3",
            13,
            &Verdict::Blocked { source: None },
            now - DAY,
        )
        .unwrap();
        settle(state, "a/o/r#3", Outcome::Closed, now - DAY).unwrap();
        // Open: not counted.
        note(state, "a/o/r#4", 14, &allowed, now).unwrap();
        // Another repository and an entry older than 30 days: not counted.
        note(state, "a/o/x#1", 21, &allowed, now).unwrap();
        settle(state, "a/o/x#1", Outcome::Closed, now).unwrap();
        note(state, "a/o/r#5", 15, &allowed, now - 31 * DAY).unwrap();
        settle(state, "a/o/r#5", Outcome::Closed, now - 31 * DAY).unwrap();

        let report = report(state, "a/o/r", now, |n| format!("u/{n}"));
        assert_eq!(report.observed, 3);
        assert_eq!(report.agreement, Some(67));
        assert_eq!(report.deviations.len(), 1);
        let only = &report.deviations[0];
        assert_eq!(only.kind, Deviation::WaitingButMerged);
        assert_eq!((only.pull, only.url.as_str()), (12, "u/12"));
        assert_eq!(
            (only.missing, only.approved.clone()),
            (2, vec!["ann".to_owned()])
        );
    }

    #[test]
    fn without_observed_pull_requests_there_is_no_agreement() {
        let dir = tempfile::tempdir().unwrap();
        let report = report(dir.path(), "a/o/r", 0, |_| String::new());
        assert_eq!(report.observed, 0);
        assert_eq!(report.agreement, None);
    }

    #[test]
    fn a_settled_outcome_is_final_and_only_open_entries_are_settled_or_dropped() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path();
        let blocked = Verdict::Blocked { source: None };
        let allowed = Verdict::Allowed {
            approved: Vec::new(),
            unreviewed: Default::default(),
        };
        // Settling or dropping without an observation adds nothing (enforce mode, no policy).
        settle(state, "a/o/r#1", merged(true), 10).unwrap();
        drop_open(state, "a/o/r#1", 10).unwrap();
        assert_eq!(report(state, "a/o/r", 10, |_| String::new()).observed, 0);

        note(state, "a/o/r#1", 7, &blocked, 10).unwrap();
        settle(state, "a/o/r#1", merged(false), 20).unwrap();
        // Later notes and settles of the same pull request change nothing.
        note(state, "a/o/r#1", 7, &allowed, 30).unwrap();
        settle(state, "a/o/r#1", Outcome::Closed, 30).unwrap();
        drop_open(state, "a/o/r#1", 30).unwrap();
        let report_now = report(state, "a/o/r", 30, |_| String::new());
        assert_eq!(report_now.observed, 1);
        assert_eq!(report_now.deviations[0].kind, Deviation::BlockedButMerged);

        // An open entry goes when the policy enforces.
        note(state, "a/o/r#2", 8, &allowed, 40).unwrap();
        drop_open(state, "a/o/r#2", 40).unwrap();
        settle(state, "a/o/r#2", merged(true), 50).unwrap();
        assert_eq!(report(state, "a/o/r", 50, |_| String::new()).observed, 1);
    }
}
