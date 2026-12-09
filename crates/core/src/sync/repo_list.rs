//! The repo list of an account as the forge reports it, kept current by every poll, by the sync
//! button, by the settings and by focusing the window (`docs/states.md`, "New and removed
//! repositories on the forge").
//!
//! A repo the forge lists for the first time is new and starts with the default state of a new
//! repo (observed, shown as paused); nothing is written for it. A repo that a successful listing
//! no longer contains is gone: its local settings stay until the user removes it. A failed
//! listing changes nothing, so a temporary error never drops a repo.

use std::time::Duration;

use serde::Serialize;

/// Repos found or lost between two successful listings of one account.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct RepoListChange {
    /// Listed now, not in the previous listing.
    pub added: Vec<String>,
    /// In the previous listing, not listed now.
    pub removed: Vec<String>,
}

impl RepoListChange {
    /// Nothing was found or lost.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.removed.is_empty()
    }
}

/// What changed from `previous` to `current` (both full names). Without a previous listing
/// (first listing since the start) nothing counts as new: the list is simply known from now on.
/// Names compare without regard to case, as the forges treat them.
#[must_use]
pub fn diff(previous: Option<&[String]>, current: &[String]) -> RepoListChange {
    let Some(previous) = previous else {
        return RepoListChange::default();
    };
    let missing_in =
        |list: &[String], name: &String| !list.iter().any(|other| other.eq_ignore_ascii_case(name));
    RepoListChange {
        added: current
            .iter()
            .filter(|n| missing_in(previous, n))
            .cloned()
            .collect(),
        removed: previous
            .iter()
            .filter(|n| missing_in(current, n))
            .cloned()
            .collect(),
    }
}

/// A listing at most this old is reused when the window gains focus; the sync button and the
/// periodic poll always list.
pub const FOCUS_REFRESH_AFTER: Duration = Duration::from_secs(60);

/// Whether focusing the window lists the repos of an account again: never listed since the
/// start, or the last listing is older than [`FOCUS_REFRESH_AFTER`].
#[must_use]
pub fn focus_refresh_due(age: Option<Duration>) -> bool {
    age.is_none_or(|age| age >= FOCUS_REFRESH_AFTER)
}

/// Full names of `repos`, sorted and deduplicated case-insensitively: the order of every
/// repo list the app shows. The first spelling in sorted order is kept.
#[must_use]
pub fn sorted_names(repos: &[crate::model::Repo]) -> Vec<String> {
    let mut names: Vec<String> = repos.iter().map(|r| r.full_name.clone()).collect();
    names.sort_by_cached_key(|n| (n.to_lowercase(), n.clone()));
    names.dedup_by(|a, b| a.to_lowercase() == b.to_lowercase());
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn the_first_listing_reports_nothing_new() {
        assert!(diff(None, &names(&["o/a", "o/b"])).is_empty());
    }

    #[test]
    fn a_repo_created_on_the_forge_is_new() {
        let change = diff(Some(&names(&["o/a"])), &names(&["o/a", "org/new"]));
        assert_eq!(change.added, names(&["org/new"]));
        assert!(change.removed.is_empty());
    }

    #[test]
    fn a_repo_no_longer_listed_is_removed() {
        let change = diff(Some(&names(&["o/a", "o/gone"])), &names(&["o/a"]));
        assert!(change.added.is_empty());
        assert_eq!(change.removed, names(&["o/gone"]));
    }

    #[test]
    fn a_renamed_case_is_the_same_repo() {
        assert!(diff(Some(&names(&["O/Repo"])), &names(&["o/repo"])).is_empty());
    }

    #[test]
    fn sorted_names_deduplicates_case_variants_in_case_insensitive_order() {
        let repos: Vec<_> = ["o/Äpfel", "o/Zulu", "o/alpha", "o/äpfel", "o/alpha"]
            .into_iter()
            .map(|name| crate::model::Repo {
                full_name: name.to_owned(),
                owner: "o".to_owned(),
                forge_id: 0,
                html_url: String::new(),
                size_kb: None,
            })
            .collect();

        assert_eq!(
            sorted_names(&repos),
            names(&["o/alpha", "o/Zulu", "o/Äpfel"])
        );
    }

    #[test]
    fn focus_lists_again_only_after_the_pause() {
        assert!(focus_refresh_due(None));
        assert!(!focus_refresh_due(Some(Duration::from_secs(5))));
        assert!(focus_refresh_due(Some(FOCUS_REFRESH_AFTER)));
    }
}
