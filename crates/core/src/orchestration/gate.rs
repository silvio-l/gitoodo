//! The daemon writer's gate (`Writer`): forges offer no compare-and-swap on labels, so the
//! check that decides a write and the write itself must not interleave with another writer's.
//!
//! The gate is per repository (#1422) and held only for that check and the writes (#2316): a
//! step reads the forge first without the gate (a claim choosing its candidate, a `done` finding
//! its lease, a reconcile pass reading the issues), then takes the repository for the issue it
//! changes and checks again before it writes. Nothing holds every repository at once, so a slow
//! forge read never stops another writer.
//!
//! Every guard records the writes of its step when it is dropped (a write stamp per issue, or
//! for the whole repository). A step that read the forge before taking the gate asks
//! [`RepoGuard::overtaken`] whether another step changed the issue since its [`Stamp`], and
//! reads it again before it writes from that read.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use tokio::sync::OwnedMutexGuard;

/// See the module documentation.
#[derive(Default)]
pub struct Gate {
    /// One lock per repository (`account/owner/name`), made on first use.
    repos: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    /// The last write stamp handed out.
    seq: AtomicU64,
    /// The newest stamp per repository and issue; `None` stands for a step over the whole
    /// repository (any of its issues may have changed).
    touched: Mutex<HashMap<(String, Option<u64>), u64>>,
}

/// A point in the gate's write order: what a step read after it, it read after every write
/// stamped up to it ([`Gate::stamp`], [`RepoGuard::finish`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Stamp(u64);

/// Holds one repository of the [`Gate`]; stamps its step's writes when dropped.
pub struct RepoGuard<'a> {
    gate: &'a Gate,
    key: String,
    scope: Scope,
    stamped: bool,
    _repo: OwnedMutexGuard<()>,
}

/// What a guard's step changes, and so what its drop stamps.
#[derive(Debug, Clone, Copy)]
enum Scope {
    /// One issue.
    Issue(u64),
    /// Any issue of the repository.
    Repo,
    /// The issues the step names itself ([`RepoGuard::wrote`]); the drop stamps nothing.
    Checked,
}

impl Gate {
    /// The current point in the write order: take it before a read the writes depend on.
    #[must_use]
    pub fn stamp(&self) -> Stamp {
        Stamp(self.seq.load(Ordering::SeqCst))
    }

    /// Holds the repository `key` (`account/owner/name`) for a step that may change any of its
    /// issues, until the guard is dropped.
    pub async fn repo(&self, key: &str) -> RepoGuard<'_> {
        self.hold(key, Scope::Repo).await
    }

    /// Holds the repository `key` for a step that changes issue `number` only.
    pub async fn issue(&self, key: &str, number: u64) -> RepoGuard<'_> {
        self.hold(key, Scope::Issue(number)).await
    }

    /// Holds the repository `key` for a step that checks every issue it changes
    /// ([`RepoGuard::overtaken`]) and stamps each itself ([`RepoGuard::wrote`]), such as a
    /// reconcile pass; a write of the repository's own settings (its labels) stamps nothing.
    pub async fn checked(&self, key: &str) -> RepoGuard<'_> {
        self.hold(key, Scope::Checked).await
    }

    async fn hold(&self, key: &str, scope: Scope) -> RepoGuard<'_> {
        let lock = {
            let mut repos = self.repos.lock().unwrap_or_else(PoisonError::into_inner);
            Arc::clone(repos.entry(key.to_owned()).or_default())
        };
        RepoGuard {
            _repo: lock.lock_owned().await,
            gate: self,
            key: key.to_owned(),
            scope,
            stamped: false,
        }
    }

    fn mark(&self, key: &str, issue: Option<u64>) -> Stamp {
        let mut touched = self.touched.lock().unwrap_or_else(PoisonError::into_inner);
        let stamp = self.seq.fetch_add(1, Ordering::SeqCst) + 1;
        touched.insert((key.to_owned(), issue), stamp);
        Stamp(stamp)
    }
}

impl RepoGuard<'_> {
    /// Whether another step changed issue `number` of this repository after `since`, or ran
    /// over the whole repository after it: what was read before `since` is out of date.
    #[must_use]
    pub fn overtaken(&self, number: u64, since: Stamp) -> bool {
        let touched = self
            .gate
            .touched
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        [Some(number), None].into_iter().any(|issue| {
            touched
                .get(&(self.key.clone(), issue))
                .is_some_and(|stamp| *stamp > since.0)
        })
    }

    /// Stamps a write of issue `number` while the gate is held. The stamp returned is the
    /// step's own: a later [`Self::overtaken`] with it sees only the writes of other steps.
    pub fn wrote(&self, number: u64) -> Stamp {
        self.gate.mark(&self.key, Some(number))
    }

    /// Stamps this step's writes and gives the gate back; the stamp returned is the step's own
    /// (see [`Self::wrote`]).
    pub fn finish(mut self) -> Stamp {
        self.stamped = true;
        self.stamp()
    }

    fn stamp(&self) -> Stamp {
        match self.scope {
            Scope::Issue(number) => self.gate.mark(&self.key, Some(number)),
            Scope::Repo => self.gate.mark(&self.key, None),
            Scope::Checked => self.gate.stamp(),
        }
    }
}

impl Drop for RepoGuard<'_> {
    fn drop(&mut self) {
        if !self.stamped {
            self.stamp();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    const WAIT: Duration = Duration::from_millis(50);

    #[tokio::test]
    async fn two_repositories_go_at_once_one_repository_waits() {
        let gate = Gate::default();
        let a = gate.repo("acc/o/a").await;
        // Another repository is not held up.
        let b = tokio::time::timeout(WAIT, gate.repo("acc/o/b")).await;
        assert!(b.is_ok(), "another repository goes at once");
        // The same repository waits for the first, also for one issue of it.
        assert!(
            tokio::time::timeout(WAIT, gate.issue("acc/o/a", 1))
                .await
                .is_err()
        );
        drop(a);
        assert!(
            tokio::time::timeout(WAIT, gate.repo("acc/o/a"))
                .await
                .is_ok()
        );
    }

    #[tokio::test]
    async fn a_step_sees_the_writes_of_others_after_its_stamp() {
        let gate = Gate::default();
        let read = gate.stamp();
        drop(gate.issue("acc/o/a", 1).await);
        let guard = gate.issue("acc/o/a", 2).await;
        assert!(guard.overtaken(1, read), "issue 1 changed after the read");
        assert!(!guard.overtaken(2, read), "issue 2 did not");
        let own = guard.finish();
        let guard = gate.issue("acc/o/a", 2).await;
        assert!(!guard.overtaken(2, own), "its own write is no other step's");
        assert!(guard.overtaken(2, read));
        drop(guard);
        // Another repository's writes overtake nothing here.
        let later = gate.stamp();
        drop(gate.issue("acc/o/b", 3).await);
        assert!(!gate.issue("acc/o/a", 3).await.overtaken(3, later));
        // A step over the whole repository overtakes every issue of it.
        let later = gate.stamp();
        drop(gate.repo("acc/o/a").await);
        assert!(gate.issue("acc/o/a", 7).await.overtaken(7, later));
        // A checked step overtakes only the issues it names.
        let later = gate.stamp();
        let checked = gate.checked("acc/o/a").await;
        let own = checked.wrote(4);
        drop(checked);
        let guard = gate.issue("acc/o/a", 5).await;
        assert!(guard.overtaken(4, later) && !guard.overtaken(4, own));
        assert!(!guard.overtaken(5, later));
    }
}
