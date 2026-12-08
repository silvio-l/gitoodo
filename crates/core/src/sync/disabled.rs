//! The one place that hides repos the user switched off: questions, dashboard, counts,
//! unseen marks and toasts all read their data through [`without_disabled`].

/// `items` without those whose repo (as named by `repo_of`) is in `disabled`.
#[must_use]
pub fn without_disabled<T: Clone>(
    items: &[T],
    repo_of: impl Fn(&T) -> &str,
    disabled: &[&str],
) -> Vec<T> {
    items
        .iter()
        .filter(|item| !disabled.contains(&repo_of(item)))
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::IssueKind;
    use crate::sync::{QuestionEntry, RepoCounts, account_counts};
    use time::OffsetDateTime;

    fn question(repo: &str) -> QuestionEntry {
        QuestionEntry {
            repo: repo.into(),
            number: 1,
            title: "q".into(),
            author: "a".into(),
            url: String::new(),
            last_commenter: "x".into(),
            waiting_since: OffsetDateTime::UNIX_EPOCH,
            blocks: Vec::new(),
            kind: IssueKind::Issue,
            body: String::new(),
            comments: Vec::new(),
            checklist: Vec::new(),
            history: Default::default(),
        }
    }

    #[test]
    fn every_data_path_drops_disabled_repos() {
        let off = ["o/off"];
        let questions = without_disabled(&[question("o/on"), question("o/off")], |q| &q.repo, &off);
        let rows = without_disabled(
            &[
                RepoCounts {
                    full_name: "o/on".into(),
                    counts: Vec::new(),
                    pulls: Vec::new(),
                    issues: Vec::new(),
                },
                RepoCounts {
                    full_name: "o/off".into(),
                    counts: Vec::new(),
                    pulls: Vec::new(),
                    issues: Vec::new(),
                },
            ],
            |r| &r.full_name,
            &off,
        );
        assert_eq!(questions.len(), 1);
        assert_eq!(rows.len(), 1);
        // Counts follow the filtered lists, so tray and badges drop the repo at once.
        let counts = account_counts(&questions, &Default::default());
        // The fixture has no question block, so it counts as a task.
        assert_eq!((counts.tasks, counts.total), (1, 1));
        // Nothing disabled keeps everything (switching back on restores the items).
        assert_eq!(
            without_disabled(&[question("o/on"), question("o/off")], |q| &q.repo, &[]).len(),
            2
        );
    }
}
