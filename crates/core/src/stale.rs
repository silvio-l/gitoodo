//! Stale detection of the Leitstand: an open issue is stale when nothing moved on it for longer
//! than the threshold (default 3 days, global, overridable per repo).
//!
//! The last movement is the newest of the issue's own `updated_at` (the forges bump it for
//! comments and label changes) and the `updated_at` of every open pull request that closes the
//! issue (bumped by pushes and comments). Both come with the lists the sync fetches anyway, so
//! stale detection adds no request.

use crate::model::{AccountId, Issue, PullStatus};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use time::{Duration, OffsetDateTime};

/// Threshold when nothing is configured.
pub const DEFAULT_STALE_DAYS: u32 = 3;
/// Largest accepted threshold.
pub const MAX_STALE_DAYS: u32 = 365;

/// Stale threshold settings: a global value and per-repo overrides (per account, by full name).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct StaleConfig {
    /// Global threshold in days.
    pub days: u32,
    /// Overrides in days per account id and repo full name.
    pub repos: BTreeMap<AccountId, BTreeMap<String, u32>>,
}

impl Default for StaleConfig {
    fn default() -> Self {
        Self {
            days: DEFAULT_STALE_DAYS,
            repos: BTreeMap::new(),
        }
    }
}

impl StaleConfig {
    /// Brings hand-edited values into range: `0` means "no value" (global: default, per repo:
    /// no override); everything is capped at [`MAX_STALE_DAYS`].
    pub fn normalize(&mut self) {
        self.days = match self.days {
            0 => DEFAULT_STALE_DAYS,
            d => d.min(MAX_STALE_DAYS),
        };
        for repos in self.repos.values_mut() {
            let entries = std::mem::take(repos);
            *repos = entries
                .into_iter()
                .filter(|(name, days)| *days > 0 && !name.trim().is_empty())
                .map(|(name, days)| (name.trim().to_owned(), days.min(MAX_STALE_DAYS)))
                .collect();
        }
        self.repos.retain(|_, repos| !repos.is_empty());
    }

    /// Threshold in days for one repo: its override, otherwise the global value.
    #[must_use]
    pub fn days_for(&self, account_id: &str, repo: &str) -> u32 {
        self.repos
            .get(account_id)
            .and_then(|repos| repos.get(repo))
            .copied()
            .unwrap_or(self.days)
    }
}

/// Newest movement on `issue`: its own update or an update of an open pull request closing it.
#[must_use]
pub fn last_movement(issue: &Issue, pulls: &[PullStatus]) -> OffsetDateTime {
    pulls
        .iter()
        .filter(|p| p.linked_issues.contains(&issue.number))
        .filter_map(|p| p.updated_at)
        .fold(issue.updated_at, OffsetDateTime::max)
}

/// Whether more than `days` days passed since `last_movement`; exactly `days` is not yet stale.
#[must_use]
pub fn is_stale(last_movement: OffsetDateTime, now: OffsetDateTime, days: u32) -> bool {
    now - last_movement > Duration::days(i64::from(days))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ChecksState, IssueKind, Mergeable};

    fn at(secs: i64) -> OffsetDateTime {
        OffsetDateTime::UNIX_EPOCH + Duration::seconds(secs)
    }

    const DAY: i64 = 86_400;

    fn issue(updated: OffsetDateTime) -> Issue {
        Issue {
            repo: "acme/app".into(),
            number: 7,
            kind: IssueKind::Issue,
            title: "t".into(),
            body: String::new(),
            labels: Vec::new(),
            assignees: Vec::new(),
            author: "a".into(),
            last_commenter: None,
            comments: 0,
            open: true,
            updated_at: updated,
            html_url: String::new(),
        }
    }

    fn pull(linked: &[u64], updated: Option<OffsetDateTime>) -> PullStatus {
        PullStatus {
            head_branch: String::new(),
            body: String::new(),
            labels: Vec::new(),
            author: String::new(),
            by_orchestrator: false,
            author_gone: false,
            outside_care: false,
            orphan: None,
            number: 9,
            title: "p".into(),
            html_url: String::new(),
            linked_issues: linked.to_vec(),
            checks: ChecksState::None,
            failed_checks: Vec::new(),
            mergeable: Mergeable::Unknown,
            updated_at: updated,
            draft: false,
            fork: false,
        }
    }

    #[test]
    fn issue_update_from_comment_or_label_resets() {
        // The forge bumps the issue's `updated_at` for both; a newer value means a later movement.
        let old = issue(at(0));
        let moved = issue(at(2 * DAY));
        let now = at(4 * DAY);
        assert!(is_stale(last_movement(&old, &[]), now, 3));
        assert!(!is_stale(last_movement(&moved, &[]), now, 3));
    }

    #[test]
    fn linked_pull_commit_resets() {
        let i = issue(at(0));
        let now = at(4 * DAY);
        let pulls = [pull(&[7], Some(at(2 * DAY)))];
        assert_eq!(last_movement(&i, &pulls), at(2 * DAY));
        assert!(!is_stale(last_movement(&i, &pulls), now, 3));
    }

    #[test]
    fn unlinked_or_undated_pull_does_not_reset() {
        let i = issue(at(0));
        let pulls = [pull(&[8], Some(at(3 * DAY))), pull(&[7], None)];
        assert_eq!(last_movement(&i, &pulls), at(0));
    }

    #[test]
    fn older_pull_does_not_move_back() {
        let i = issue(at(2 * DAY));
        let pulls = [pull(&[7], Some(at(DAY)))];
        assert_eq!(last_movement(&i, &pulls), at(2 * DAY));
    }

    #[test]
    fn boundary_is_exactly_the_threshold() {
        let last = at(0);
        assert!(!is_stale(last, at(3 * DAY), 3));
        assert!(is_stale(last, at(3 * DAY + 1), 3));
        assert!(!is_stale(last, at(3 * DAY - 1), 3));
    }

    #[test]
    fn repo_override_beats_global_threshold() {
        let mut c = StaleConfig::default();
        c.repos
            .entry("a1".into())
            .or_default()
            .insert("acme/app".into(), 7);
        assert_eq!(c.days_for("a1", "acme/app"), 7);
        assert_eq!(c.days_for("a1", "acme/lib"), DEFAULT_STALE_DAYS);
        assert_eq!(c.days_for("a2", "acme/app"), DEFAULT_STALE_DAYS);
        c.days = 10;
        assert_eq!(c.days_for("a1", "acme/lib"), 10);
        let last = at(0);
        let now = at(5 * DAY);
        assert!(!is_stale(last, now, c.days_for("a1", "acme/lib")));
        assert!(is_stale(last, now, 3));
    }

    #[test]
    fn normalize_defaults_caps_and_drops_empty_overrides() {
        let mut c = StaleConfig {
            days: 0,
            repos: BTreeMap::from([
                (
                    "a1".to_owned(),
                    BTreeMap::from([
                        (" x/y ".to_owned(), 9999),
                        ("zero".to_owned(), 0),
                        (" ".to_owned(), 2),
                    ]),
                ),
                ("a2".to_owned(), BTreeMap::from([("z".to_owned(), 0)])),
            ]),
        };
        c.normalize();
        assert_eq!(c.days, DEFAULT_STALE_DAYS);
        assert_eq!(c.repos.len(), 1);
        assert_eq!(c.repos["a1"]["x/y"], MAX_STALE_DAYS);
        assert_eq!(c.repos["a1"].len(), 1);
    }

    #[test]
    fn missing_fields_load_as_defaults() {
        let c: StaleConfig = serde_json::from_str("{}").unwrap();
        assert_eq!(c, StaleConfig::default());
        let c: StaleConfig = serde_json::from_str(r#"{"days":5}"#).unwrap();
        assert_eq!((c.days, c.repos.len()), (5, 0));
    }
}
