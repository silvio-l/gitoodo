//! Leitstand status model: every open issue has exactly one [`Status`].
//!
//! Precedence, strongest first:
//! 1. the account's label mapping ([`StatusMapping`]),
//! 2. the standard labels ([`Status::standard_label`]),
//! 3. derivation from forge data (open question to the user, linked open pull request,
//!    assignee, otherwise open).
//!
//! When several labels of the same tier match, the most urgent status wins
//! (see [`Status::urgency`]), so the result never depends on label order.

use crate::model::{Issue, PullStatus};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};

/// The fixed set of statuses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// Nobody is working on it.
    Open,
    /// Somebody is assigned or working on it.
    InProgress,
    /// A linked pull request is open.
    InReview,
    /// Waiting for something that is not an answer from the user.
    Blocked,
    /// An open question waits for the user.
    NeedsUser,
}

impl Status {
    /// All statuses, in display order.
    pub const ALL: [Self; 5] = [
        Self::Open,
        Self::InProgress,
        Self::InReview,
        Self::Blocked,
        Self::NeedsUser,
    ];

    /// Recommended label name; matched case-insensitively.
    #[must_use]
    pub const fn standard_label(self) -> &'static str {
        match self {
            Self::Open => "status/open",
            Self::InProgress => "status/in-progress",
            Self::InReview => "status/in-review",
            Self::Blocked => "status/blocked",
            Self::NeedsUser => "status/needs-you",
        }
    }

    /// Higher wins when several labels of one tier match.
    const fn urgency(self) -> u8 {
        match self {
            Self::Open => 0,
            Self::InProgress => 1,
            Self::InReview => 2,
            Self::NeedsUser => 3,
            Self::Blocked => 4,
        }
    }

    pub(crate) fn from_standard_label(label: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|s| s.standard_label().eq_ignore_ascii_case(label))
            .or_else(|| Self::from_workflow_label(label))
    }

    /// The orchestrator's workflow labels (`orchestration::catalog`), so the board and the counts
    /// table agree on an orchestrated repo without a mapping (#337).
    pub(crate) fn from_workflow_label(label: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|s| s.workflow_label().eq_ignore_ascii_case(label))
    }

    /// The orchestrator's workflow label for this status.
    pub(crate) const fn workflow_label(self) -> &'static str {
        use crate::orchestration::catalog as c;
        match self {
            Self::Open => c::READY,
            Self::InProgress => c::IN_PROGRESS,
            Self::InReview => c::IN_REVIEW,
            Self::Blocked => c::BLOCKED,
            Self::NeedsUser => c::NEEDS_HUMAN,
        }
    }
}

/// Where a status came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StatusSource {
    Mapping,
    StandardLabel,
    Derived,
}

/// Status of one issue and why it has it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct IssueStatus {
    pub status: Status,
    pub source: StatusSource,
}

/// Label name (any label of the account's repos) to status, kept per account in the settings.
/// Keys compare case-insensitively.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct StatusMapping(pub BTreeMap<String, Status>);

impl StatusMapping {
    /// Trims names, drops empty ones and keeps one entry per case-insensitive name.
    pub fn normalize(&mut self) {
        let mut seen = HashSet::new();
        let entries = std::mem::take(&mut self.0);
        self.0 = entries
            .into_iter()
            .filter_map(|(label, status)| {
                let label = label.trim().to_owned();
                (!label.is_empty() && seen.insert(label.to_lowercase())).then_some((label, status))
            })
            .collect();
    }

    /// The first mapped label (in key order) that stands for `status`.
    #[must_use]
    pub fn label_for(&self, status: Status) -> Option<&str> {
        self.0
            .iter()
            .find_map(|(k, s)| (*s == status).then_some(k.as_str()))
    }

    pub(crate) fn lookup(&self, label: &str) -> Option<Status> {
        self.0
            .iter()
            .find_map(|(k, s)| k.eq_ignore_ascii_case(label).then_some(*s))
    }
}

/// Forge data of the issue beyond its own fields.
#[derive(Debug, Clone, Copy)]
pub struct StatusInputs<'a> {
    /// Open pull requests of the issue's repo.
    pub pulls: &'a [PullStatus],
    /// An open question to the user exists on this issue.
    pub open_question: bool,
}

/// The single status of `issue`.
#[must_use]
pub fn resolve_status(
    issue: &Issue,
    mapping: &StatusMapping,
    inputs: StatusInputs<'_>,
) -> IssueStatus {
    let pick = |lookup: &dyn Fn(&str) -> Option<Status>, source| {
        issue
            .labels
            .iter()
            .filter_map(|l| lookup(l))
            .max_by_key(|s| s.urgency())
            .map(|status| IssueStatus { status, source })
    };
    pick(&|l| mapping.lookup(l), StatusSource::Mapping)
        .or_else(|| pick(&Status::from_standard_label, StatusSource::StandardLabel))
        .unwrap_or_else(|| IssueStatus {
            status: derive_status(issue, inputs),
            source: StatusSource::Derived,
        })
}

/// Derivation from forge data only: open question, linked open pull request, assignee, open.
#[must_use]
pub fn derive_status(issue: &Issue, inputs: StatusInputs<'_>) -> Status {
    if inputs.open_question {
        Status::NeedsUser
    } else if inputs
        .pulls
        .iter()
        .any(|p| p.linked_issues.contains(&issue.number))
    {
        Status::InReview
    } else if !issue.assignees.is_empty() {
        Status::InProgress
    } else {
        Status::Open
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ChecksState, IssueKind, Mergeable};
    use time::OffsetDateTime;

    fn issue(number: u64, labels: &[&str], assignees: &[&str]) -> Issue {
        Issue {
            repo: "acme/app".into(),
            number,
            kind: IssueKind::Issue,
            title: "t".into(),
            body: String::new(),
            labels: labels.iter().map(|s| (*s).to_owned()).collect(),
            assignees: assignees.iter().map(|s| (*s).to_owned()).collect(),
            author: "a".into(),
            last_commenter: None,
            comments: 0,
            open: true,
            updated_at: OffsetDateTime::UNIX_EPOCH,
            html_url: String::new(),
        }
    }

    fn pull(linked: &[u64]) -> PullStatus {
        PullStatus {
            head_branch: String::new(),
            body: String::new(),
            labels: Vec::new(),
            author: String::new(),
            by_orchestrator: false,
            author_gone: false,
            outside_care: false,
            orphan: None,
            number: 99,
            title: "p".into(),
            html_url: String::new(),
            linked_issues: linked.to_vec(),
            checks: ChecksState::None,
            failed_checks: Vec::new(),
            mergeable: Mergeable::Unknown,
            updated_at: None,
            draft: false,
            fork: false,
        }
    }

    fn mapping(entries: &[(&str, Status)]) -> StatusMapping {
        StatusMapping(entries.iter().map(|(l, s)| ((*l).to_owned(), *s)).collect())
    }

    fn status(
        issue: &Issue,
        m: &StatusMapping,
        pulls: &[PullStatus],
        question: bool,
    ) -> IssueStatus {
        resolve_status(
            issue,
            m,
            StatusInputs {
                pulls,
                open_question: question,
            },
        )
    }

    #[test]
    fn derivation_order_question_pull_assignee_open() {
        let m = StatusMapping::default();
        let pulls = [pull(&[1])];
        let i = issue(1, &[], &["bob"]);
        assert_eq!(status(&i, &m, &pulls, true).status, Status::NeedsUser);
        assert_eq!(status(&i, &m, &pulls, false).status, Status::InReview);
        assert_eq!(status(&i, &m, &[], false).status, Status::InProgress);
        let unassigned = issue(1, &[], &[]);
        let s = status(&unassigned, &m, &[], false);
        assert_eq!((s.status, s.source), (Status::Open, StatusSource::Derived));
    }

    #[test]
    fn pull_linking_another_issue_does_not_count() {
        let i = issue(1, &[], &[]);
        assert_eq!(
            status(&i, &StatusMapping::default(), &[pull(&[2])], false).status,
            Status::Open
        );
    }

    #[test]
    fn standard_label_beats_derivation_case_insensitively() {
        let i = issue(1, &["Status/Blocked"], &["bob"]);
        let s = status(&i, &StatusMapping::default(), &[pull(&[1])], true);
        assert_eq!(
            (s.status, s.source),
            (Status::Blocked, StatusSource::StandardLabel)
        );
    }

    #[test]
    fn mapping_beats_standard_label_and_derivation() {
        let m = mapping(&[("warten", Status::Blocked)]);
        let i = issue(1, &["status/in-progress", "Warten"], &[]);
        let s = status(&i, &m, &[], false);
        assert_eq!(
            (s.status, s.source),
            (Status::Blocked, StatusSource::Mapping)
        );
    }

    #[test]
    fn mapping_may_remap_a_standard_label_name() {
        let m = mapping(&[("status/blocked", Status::Open)]);
        let i = issue(1, &["status/blocked"], &[]);
        assert_eq!(status(&i, &m, &[], false).status, Status::Open);
    }

    #[test]
    fn most_urgent_label_wins_regardless_of_order() {
        let a = issue(1, &["status/in-progress", "status/blocked"], &[]);
        let b = issue(1, &["status/blocked", "status/in-progress"], &[]);
        let m = StatusMapping::default();
        assert_eq!(status(&a, &m, &[], false).status, Status::Blocked);
        assert_eq!(status(&b, &m, &[], false).status, Status::Blocked);
    }

    #[test]
    fn unrelated_labels_fall_through_to_derivation() {
        let i = issue(1, &["bug"], &["bob"]);
        let s = status(&i, &mapping(&[("x", Status::Blocked)]), &[], false);
        assert_eq!(
            (s.status, s.source),
            (Status::InProgress, StatusSource::Derived)
        );
    }

    #[test]
    fn workflow_labels_resolve_like_standard_labels() {
        let i = issue(1, &["In-Review"], &["bob"]);
        let s = status(&i, &StatusMapping::default(), &[], false);
        assert_eq!(
            (s.status, s.source),
            (Status::InReview, StatusSource::StandardLabel)
        );
        let m = mapping(&[("in-review", Status::Blocked)]);
        assert_eq!(status(&i, &m, &[], false).status, Status::Blocked);
    }

    #[test]
    fn standard_labels_are_unique_and_round_trip() {
        let labels: HashSet<_> = Status::ALL.iter().map(|s| s.standard_label()).collect();
        assert_eq!(labels.len(), Status::ALL.len());
        for s in Status::ALL {
            assert_eq!(Status::from_standard_label(s.standard_label()), Some(s));
        }
    }

    #[test]
    fn normalize_trims_and_dedups_names() {
        let mut m = mapping(&[
            (" Warten ", Status::Blocked),
            ("warten", Status::Open),
            ("", Status::Open),
        ]);
        m.normalize();
        assert_eq!(m.0.len(), 1);
    }

    #[test]
    fn mapping_serializes_as_plain_object() {
        let m = mapping(&[("warten", Status::NeedsUser)]);
        assert_eq!(
            serde_json::to_string(&m).unwrap(),
            r#"{"warten":"needs_user"}"#
        );
    }
}
