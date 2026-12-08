//! New-item detection and notification bundling.

use super::{Snapshot, question_id};
use crate::model::{AccountId, Issue};
use crate::store::{AccountSeen, NotificationType};
use std::collections::BTreeSet;

/// Up to this many new items get one toast each; more are bundled into one summary.
pub const MAX_INDIVIDUAL_TOASTS: usize = 3;

/// Items that appeared since the previous snapshot.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NewItems {
    pub questions: Vec<Issue>,
}

/// Compares two snapshots of one account.
///
/// Without a previous snapshot (first poll after start) nothing is new: the first poll is the
/// baseline. Items already in `seen` (persisted across restarts) are never new again.
#[must_use]
pub fn diff(prev: Option<&Snapshot>, next: &Snapshot, seen: &AccountSeen) -> NewItems {
    let Some(prev) = prev else {
        return NewItems::default();
    };
    let questions = next
        .questions
        .iter()
        .filter(|q| {
            let id = question_id(q);
            !seen.questions.contains(&id) && !prev.questions.iter().any(|p| question_id(p) == id)
        })
        .cloned()
        .collect();
    NewItems { questions }
}

/// Marks everything in `snapshot` as seen.
pub fn record_seen(seen: &mut AccountSeen, snapshot: &Snapshot) {
    for question in &snapshot.questions {
        seen.questions.insert(&question_id(question));
    }
}

/// One system notification to show. Text is built by the UI layer (localised).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Toast {
    /// A single new item; clicking opens its detail.
    Item { account: AccountId, item: ToastItem },
    /// More than [`MAX_INDIVIDUAL_TOASTS`] new items of one account.
    Summary {
        account: AccountId,
        questions: usize,
        /// Repo of each new question, so the scope (#897) can drop some.
        repos: Vec<String>,
    },
}

impl Toast {
    /// Repos the toast is about.
    fn repos(&self) -> Vec<&str> {
        match self {
            Self::Item {
                item: ToastItem::Question { repo, .. },
                ..
            } => vec![repo.as_str()],
            Self::Summary { repos, .. } => repos.iter().map(String::as_str).collect(),
        }
    }
}

/// `toasts` without what is about repos outside `scope` (#897, the repos with the autopilot on);
/// `None` keeps all. A summary keeps the count of what stays and is dropped when nothing does.
#[must_use]
pub fn within_scope(toasts: Vec<Toast>, scope: Option<&[String]>) -> Vec<Toast> {
    let Some(scope) = scope else {
        return toasts;
    };
    let inside = |repo: &str| scope.iter().any(|r| r == repo);
    toasts
        .into_iter()
        .filter_map(|toast| match toast {
            Toast::Summary { account, repos, .. } => {
                let repos: Vec<String> = repos.into_iter().filter(|r| inside(r)).collect();
                let questions = repos.len();
                (questions > 0).then_some(Toast::Summary {
                    account,
                    questions,
                    repos,
                })
            }
            item => item.repos().iter().all(|r| inside(r)).then_some(item),
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToastItem {
    Question {
        repo: String,
        number: u64,
        title: String,
    },
}

/// Builds the toasts for one account, honouring the enabled notification types.
#[must_use]
pub fn plan_toasts(
    account: &str,
    new: &NewItems,
    enabled: &BTreeSet<NotificationType>,
) -> Vec<Toast> {
    let questions: &[Issue] = if enabled.contains(&NotificationType::Question) {
        &new.questions
    } else {
        &[]
    };
    let total = questions.len();
    if total == 0 {
        return Vec::new();
    }
    if total > MAX_INDIVIDUAL_TOASTS {
        return vec![Toast::Summary {
            account: account.to_owned(),
            questions: questions.len(),
            repos: questions.iter().map(|q| q.repo.clone()).collect(),
        }];
    }
    let question_toasts = questions.iter().map(|q| ToastItem::Question {
        repo: q.repo.clone(),
        number: q.number,
        title: q.title.clone(),
    });
    question_toasts
        .map(|item| Toast::Item {
            account: account.to_owned(),
            item,
        })
        .collect()
}

#[cfg(test)]
pub(crate) mod fixtures {
    use crate::model::{Issue, IssueKind};
    use time::OffsetDateTime;

    pub fn issue(repo: &str, number: u64) -> Issue {
        Issue {
            repo: repo.into(),
            number,
            kind: IssueKind::Issue,
            title: format!("Question {number}"),
            body: String::new(),
            labels: vec!["an:mensch".into()],
            assignees: vec!["me".into()],
            author: "agent".into(),
            last_commenter: Some("agent".into()),
            comments: 1,
            open: true,
            updated_at: OffsetDateTime::UNIX_EPOCH,
            html_url: String::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fixtures::issue;
    use super::*;

    fn snap(questions: &[(&str, u64)]) -> Snapshot {
        Snapshot {
            questions: questions.iter().map(|(r, n)| issue(r, *n)).collect(),
        }
    }

    fn enabled() -> BTreeSet<NotificationType> {
        BTreeSet::from([NotificationType::Question])
    }

    #[test]
    fn first_poll_is_baseline() {
        let next = snap(&[("o/r", 1)]);
        assert_eq!(
            diff(None, &next, &AccountSeen::default()),
            NewItems::default()
        );
    }

    #[test]
    fn detects_only_additions() {
        let prev = snap(&[("o/r", 1)]);
        let next = snap(&[("o/r", 1), ("o/r", 2)]);
        let new = diff(Some(&prev), &next, &AccountSeen::default());
        assert_eq!(new.questions.len(), 1);
        assert_eq!(new.questions[0].number, 2);
    }

    #[test]
    fn same_number_in_other_repo_is_new() {
        let prev = snap(&[("o/a", 1)]);
        let next = snap(&[("o/a", 1), ("o/b", 1)]);
        let new = diff(Some(&prev), &next, &AccountSeen::default());
        assert_eq!(new.questions.len(), 1);
        assert_eq!(new.questions[0].repo, "o/b");
    }

    #[test]
    fn seen_ids_suppress_items_across_restarts() {
        let prev = snap(&[]);
        let next = snap(&[("o/r", 5)]);
        let mut seen = AccountSeen::default();
        record_seen(&mut seen, &next);
        assert_eq!(diff(Some(&prev), &next, &seen), NewItems::default());
    }

    #[test]
    fn up_to_three_items_get_individual_toasts() {
        let new = NewItems {
            questions: snap(&[("o/r", 1), ("o/r", 2), ("o/r", 3)]).questions,
        };
        let toasts = plan_toasts("a", &new, &enabled());
        assert_eq!(toasts.len(), 3);
        assert!(
            toasts
                .iter()
                .all(|t| matches!(t, Toast::Item { account, .. } if account == "a"))
        );
    }

    #[test]
    fn more_than_three_become_one_summary() {
        let new = NewItems {
            questions: snap(&[("o/r", 1), ("o/r", 2), ("o/r", 3), ("o/r", 4)]).questions,
        };
        assert_eq!(
            plan_toasts("a", &new, &enabled()),
            vec![Toast::Summary {
                account: "a".into(),
                questions: 4,
                repos: vec!["o/r".into(); 4],
            }]
        );
    }

    #[test]
    fn the_scope_drops_toasts_of_repos_without_autopilot() {
        let item = |repo: &str| Toast::Item {
            account: "a".into(),
            item: ToastItem::Question {
                repo: repo.into(),
                number: 1,
                title: "t".into(),
            },
        };
        let summary = Toast::Summary {
            account: "a".into(),
            questions: 3,
            repos: vec!["o/on".into(), "o/off".into(), "o/on".into()],
        };
        let toasts = vec![item("o/on"), item("o/off"), summary];
        assert_eq!(within_scope(toasts.clone(), None), toasts);
        let scope = ["o/on".to_owned()];
        let kept = within_scope(toasts, Some(&scope));
        assert_eq!(kept.len(), 2);
        assert!(matches!(&kept[1], Toast::Summary { questions: 2, .. }));
        let none: [String; 0] = [];
        assert!(within_scope(vec![item("o/on")], Some(&none)).is_empty());
    }

    #[test]
    fn disabled_types_are_dropped_before_bundling() {
        let new = NewItems {
            questions: snap(&[("o/r", 1)]).questions,
        };
        let only_questions = BTreeSet::from([NotificationType::Question]);
        let toasts = plan_toasts("a", &new, &only_questions);
        assert_eq!(toasts.len(), 1);
        assert!(plan_toasts("a", &new, &BTreeSet::new()).is_empty());
    }
}
