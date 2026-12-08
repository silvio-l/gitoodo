//! Remote `<prefix>/*` branches (#771), pure: which ones to delete through the forge. Covers
//! pull requests closed without a merge, stalled and abandoned runs, and GitHub repos without
//! "delete branch on merge". A branch goes only when it has no open pull request, no lease, no
//! worktree on any known host, its issue is closed or not waiting for a human, and it is older
//! than the grace period. At most [`MAX_PER_ROUND`] per repo and round.

use super::plan::IssueState;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Default grace before a remote branch counts as stale.
pub const DEFAULT_GRACE_HOURS: u32 = 24;
/// Deletions per repo and round (rate limit).
pub const MAX_PER_ROUND: usize = 10;
/// File with the first-seen times below the state folder.
pub const FILE_NAME: &str = "remote-branches.json";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Input {
    pub name: String,
    /// Unix seconds of the tip commit when the forge reports it (Gitea, GitLab); GitHub does not.
    pub committed_at: Option<i64>,
    /// When Gitoodo first saw the branch (the age where the forge reports no date).
    pub first_seen: i64,
    pub open_pull: bool,
    pub leased: bool,
    /// A worktree or local branch of it is known on some host (it is reported there instead).
    pub local_work: bool,
    pub issue: IssueState,
}

/// The branches to delete, oldest first, at most `limit`.
#[must_use]
pub fn plan(inputs: &[Input], now: i64, grace_secs: i64, limit: usize) -> Vec<String> {
    let mut due: Vec<(i64, &str)> = inputs
        .iter()
        .filter(|b| !b.open_pull && !b.leased && !b.local_work)
        .filter(|b| matches!(b.issue, IssueState::Closed | IssueState::Open))
        .filter_map(|b| {
            // The younger of both ages: a fresh push after the first sighting restarts the grace.
            let since = b.committed_at.map_or(b.first_seen, |c| c.max(b.first_seen));
            (now.saturating_sub(since) >= grace_secs).then_some((since, b.name.as_str()))
        })
        .collect();
    due.sort_unstable();
    due.into_iter()
        .take(limit)
        .map(|(_, n)| n.to_owned())
        .collect()
}

/// First sightings by `<account>/<owner/repo>:<branch>`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Seen(pub BTreeMap<String, i64>);

impl Seen {
    #[must_use]
    pub fn path_in(state_dir: &Path) -> PathBuf {
        state_dir.join(FILE_NAME)
    }

    #[must_use]
    pub fn load(state_dir: &Path) -> Self {
        std::fs::read(Self::path_in(state_dir))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    /// # Errors
    /// The file cannot be written.
    pub fn save(&self, state_dir: &Path) -> std::io::Result<()> {
        let bytes = serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?;
        crate::store::fsutil::write_atomic(&Self::path_in(state_dir), &bytes)
            .map_err(|e| std::io::Error::other(e.to_string()))
    }

    /// The first sighting of `branch` in `repo_key`, recorded now when new.
    pub fn note(&mut self, repo_key: &str, branch: &str, now: i64) -> i64 {
        *self.0.entry(format!("{repo_key}:{branch}")).or_insert(now)
    }

    /// Forgets the branches of `repo_key` that are not in `present` any more.
    pub fn keep_only(&mut self, repo_key: &str, present: &[String]) {
        let prefix = format!("{repo_key}:");
        self.0.retain(|key, _| {
            key.strip_prefix(&prefix)
                .is_none_or(|b| present.iter().any(|p| p == b))
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const H: i64 = 3600;

    fn input(name: &str) -> Input {
        Input {
            name: name.into(),
            committed_at: None,
            first_seen: 0,
            open_pull: false,
            leased: false,
            local_work: false,
            issue: IssueState::Closed,
        }
    }

    type Edit = fn(&mut Input);

    #[test]
    fn remote_table() {
        let now = 100 * H;
        let cases: [(&str, Edit, bool); 10] = [
            ("closed issue, old: delete", |_| {}, true),
            ("open pull request: keep", |b| b.open_pull = true, false),
            ("leased: keep", |b| b.leased = true, false),
            ("local work: keep", |b| b.local_work = true, false),
            (
                "waiting for a human: keep",
                |b| b.issue = IssueState::Waiting,
                false,
            ),
            (
                "forge unknown: keep",
                |b| b.issue = IssueState::Unknown,
                false,
            ),
            (
                "open and stalled, old: delete",
                |b| b.issue = IssueState::Open,
                true,
            ),
            ("seen just now: keep", |b| b.first_seen = 99 * H, false),
            (
                "old commit but first seen just now: keep",
                |b| {
                    b.committed_at = Some(0);
                    b.first_seen = 99 * H;
                },
                false,
            ),
            (
                "fresh commit: keep",
                |b| b.committed_at = Some(99 * H),
                false,
            ),
        ];
        for (name, edit, want) in cases {
            let mut b = input("gitoodo/1-x");
            edit(&mut b);
            assert_eq!(!plan(&[b], now, 24 * H, 10).is_empty(), want, "{name}");
        }
    }

    #[test]
    fn rate_limit_takes_the_oldest() {
        let list: Vec<Input> = (0..5)
            .map(|i| Input {
                first_seen: i * H,
                ..input(&format!("gitoodo/{i}-x"))
            })
            .collect();
        assert_eq!(
            plan(&list, 100 * H, 24 * H, 2),
            vec!["gitoodo/0-x".to_owned(), "gitoodo/1-x".to_owned()]
        );
    }

    #[test]
    fn seen_book_records_and_forgets() {
        let mut seen = Seen::default();
        assert_eq!(seen.note("a/o/r", "gitoodo/1", 10), 10);
        assert_eq!(seen.note("a/o/r", "gitoodo/1", 20), 10);
        seen.note("a/o/r", "gitoodo/2", 20);
        seen.note("a/o/s", "gitoodo/1", 20);
        seen.keep_only("a/o/r", &["gitoodo/2".to_owned()]);
        assert_eq!(seen.0.len(), 2);
        assert!(seen.0.contains_key("a/o/s:gitoodo/1"));
    }
}
