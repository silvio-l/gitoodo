//! Per-repo isolation (docs/robustness.md): a loop over repos keeps going when one repo fails,
//! logs that repo with its reason and fails as a whole only when every repo failed (then the
//! account itself is unreachable, which the caller reports and retries with backoff).

use std::fmt::Display;

/// Collects the outcome of one loop over repos.
#[derive(Debug)]
pub struct RepoIsolation<E> {
    event: &'static str,
    /// Whether the loop goes over the issues of one repo (the log line names an issue).
    issues: bool,
    tried: usize,
    failed: Vec<String>,
    first: Option<E>,
}

impl<E: Display> RepoIsolation<E> {
    /// `event` names the warn line logged per failing repo (e.g. `sync.repo_error`).
    #[must_use]
    pub const fn new(event: &'static str) -> Self {
        Self {
            event,
            issues: false,
            tried: 0,
            failed: Vec::new(),
            first: None,
        }
    }

    /// The same for a loop over the issues of one repo: a failing issue (`owner/name#n`) is
    /// logged as skipped, not its repo.
    #[must_use]
    pub const fn for_issues(event: &'static str) -> Self {
        Self {
            event,
            issues: true,
            tried: 0,
            failed: Vec::new(),
            first: None,
        }
    }

    /// The value of `result`, or `None` after logging the failure of `repo`.
    pub fn check<T>(&mut self, repo: &str, result: Result<T, E>) -> Option<T> {
        self.tried += 1;
        match result {
            Ok(value) => Some(value),
            Err(err) => {
                // The same failure every round (a repository gone on the forge) is logged once per
                // window with the count of the swallowed repeats, not on every round.
                let key = format!("{}\u{0}{repo}\u{0}{err}", self.event);
                match crate::logging::throttle::throttle_global(&key) {
                    Some(repeats) if self.issues => {
                        tracing::warn!(event = self.event, issue = %repo, error = %err, repeats, "issue skipped this round");
                    }
                    Some(repeats) => {
                        tracing::warn!(event = self.event, repo = %repo, error = %err, repeats, "repo skipped this round");
                    }
                    None if self.issues => {
                        tracing::debug!(event = self.event, issue = %repo, error = %err, "issue skipped this round");
                    }
                    None => {
                        tracing::debug!(event = self.event, repo = %repo, error = %err, "repo skipped this round");
                    }
                }
                self.failed.push(repo.to_owned());
                self.first.get_or_insert(err);
                None
            }
        }
    }

    /// Repos that failed, in loop order.
    #[must_use]
    pub fn failed(&self) -> &[String] {
        &self.failed
    }

    /// `value` unless every repo of the loop failed; then the first error.
    ///
    /// # Errors
    /// The first repo's error when no repo succeeded.
    pub fn finish<T>(self, value: T) -> Result<T, E> {
        match self.first {
            Some(err) if self.failed.len() == self.tried => Err(err),
            _ => Ok(value),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_failing_repo_keeps_the_others_and_all_failing_is_an_error() {
        let mut some = RepoIsolation::new("test.repo_error");
        assert_eq!(some.check("o/a", Ok::<_, String>(1)), Some(1));
        assert_eq!(some.check::<i32>("o/b", Err("501".to_owned())), None);
        assert_eq!(some.failed(), ["o/b"]);
        assert_eq!(some.finish(vec![1]), Ok(vec![1]));

        let mut all = RepoIsolation::new("test.repo_error");
        assert_eq!(all.check::<u8>("o/a", Err("timeout".to_owned())), None);
        assert_eq!(all.check::<u8>("o/b", Err("decode".to_owned())), None);
        assert_eq!(all.finish(()), Err("timeout".to_owned()));

        let none: RepoIsolation<String> = RepoIsolation::new("test.repo_error");
        assert_eq!(none.finish(0), Ok(0));
    }
}
