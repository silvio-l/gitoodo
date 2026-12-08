//! Leases (spec 7.6): one per work item (issue or pull/merge request), kept in a small JSON
//! file. Time is passed in (unix seconds).

use crate::store::fsutil::write_atomic;
pub use crate::work_key::{WorkItem, WorkKey};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// File name below the state folder.
pub const FILE_NAME: &str = "leases.json";

/// Path of the lease file below `state_dir`.
#[must_use]
pub fn file_path(state_dir: &Path) -> PathBuf {
    state_dir.join(FILE_NAME)
}

/// Key of a work item: `account/owner/name#number` for issues and `account/owner/name!number` for
/// pull/merge requests.
#[must_use]
pub fn work_key(account: &str, repo: &str, item: WorkItem) -> String {
    WorkKey::new(account, repo, item).to_string()
}

/// Parses a work key (`account/owner/name#number` or `account/owner/name!number`).
#[must_use]
pub fn parse_work_key(key: &str) -> Option<WorkKey> {
    WorkKey::parse(key)
}

/// Key of an issue: `account/owner/name#number` keeps equal numbers of different repos apart.
#[must_use]
pub fn issue_key(account: &str, repo: &str, number: u64) -> String {
    work_key(account, repo, WorkItem::Issue(number))
}

/// `account/owner/name#number` back into its parts (the inverse of [`issue_key`]). Returns `None`
/// for pull-request keys (`!N`); use [`parse_work_key`] when either kind is accepted.
#[must_use]
pub fn parse_issue_key(key: &str) -> Option<(String, String, u64)> {
    let parsed = WorkKey::parse(key)?;
    Some((parsed.account, parsed.repo, parsed.item.issue_number()?))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(Hash))]
pub struct WorktreeLease {
    /// Work key (`account/owner/name#N`, `account/owner/name!N`, or an automation session key).
    /// Older lease files wrote this field as `issue`.
    #[serde(alias = "issue")]
    pub work: String,
    pub host: String,
    pub worker: String,
    pub branch: String,
    pub worktree: String,
    pub acquired_at: i64,
    pub renewed_at: i64,
    pub expires_at: i64,
    /// Run ID of the attempt holding the lease (#749), so a satellite delivery and a restarted
    /// dispatcher log under the same run. Empty in files of older versions.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub run_id: String,
    /// The dispatcher process that took the lease (release-gate review M7). A restarted
    /// dispatcher frees a lease at once only when this owner is provably gone
    /// ([`LeaseStore::dead_local`]); absent in files of older versions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<LeaseOwner>,
}

/// One dispatcher process: the machine it runs on, its process id and its start (unix seconds),
/// so a reused process id is not mistaken for the old owner.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(Hash))]
pub struct LeaseOwner {
    pub machine: String,
    pub pid: u32,
    pub started_at: i64,
}

/// Where a lease stands at a given time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeaseState {
    /// Not expired.
    Live,
    /// Expired, inside the grace period: release only when the worker is provably dead.
    Expired,
    /// Expired longer than the grace period ago: release even when the host is unreachable.
    Abandoned,
}

impl WorktreeLease {
    /// Parses [`Self::work`] as a [`WorkKey`] (`None` for automation sessions).
    #[must_use]
    pub fn work_key(&self) -> Option<WorkKey> {
        WorkKey::parse(&self.work)
    }

    #[must_use]
    pub fn state(&self, now: i64, grace_seconds: u64) -> LeaseState {
        if now < self.expires_at {
            return LeaseState::Live;
        }
        let grace = i64::try_from(grace_seconds).unwrap_or(i64::MAX);
        if now.saturating_sub(self.expires_at) < grace {
            LeaseState::Expired
        } else {
            LeaseState::Abandoned
        }
    }
}

/// What [`LeaseStore::take_over`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TakeOver {
    /// The worker's own lease was still there: renewed under the new owner.
    Renewed,
    /// The lease was gone or abandoned: taken anew.
    Taken,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum LeaseError {
    #[error("issue {0} already has a live lease")]
    Held(String),
    #[error("no lease for issue {0}")]
    Unknown(String),
    #[error("lease of issue {0} belongs to another worker")]
    Foreign(String),
    #[error("lease of issue {0} has expired")]
    Expired(String),
    #[error("cannot read or write the lease file")]
    Io,
}

/// All leases, by issue key.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(Hash))]
#[serde(default)]
pub struct LeaseStore {
    leases: BTreeMap<String, WorktreeLease>,
    /// Snapshot supplied under the delivery lock for this transaction only.
    #[serde(skip)]
    pushing: BTreeSet<String>,
}

impl LeaseStore {
    /// Protects the current lease from release or replacement for this transaction.
    pub fn hold_for_push(&mut self, issue: &str) {
        self.pushing.insert(issue.to_owned());
    }

    /// Loads the file; a missing file is an empty store. A corrupt file is an error: leases are
    /// reconciled from the forge audit comments then (7.9), never silently dropped.
    ///
    /// # Errors
    /// [`LeaseError::Io`] when the file exists but cannot be read or parsed.
    pub fn load(path: &Path) -> Result<Self, LeaseError> {
        match std::fs::read(path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|_| LeaseError::Io),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(_) => Err(LeaseError::Io),
        }
    }

    /// Writes the file atomically.
    ///
    /// # Errors
    /// [`LeaseError::Io`] when it cannot be written.
    pub fn save(&self, path: &Path) -> Result<(), LeaseError> {
        let bytes = serde_json::to_vec_pretty(self).map_err(|_| LeaseError::Io)?;
        write_atomic(path, &bytes).map_err(|_| LeaseError::Io)
    }

    #[must_use]
    pub fn get(&self, issue: &str) -> Option<&WorktreeLease> {
        self.leases.get(issue)
    }

    pub fn iter(&self) -> impl Iterator<Item = &WorktreeLease> {
        self.leases.values()
    }

    /// Takes the lease of `issue`. Refused while an existing lease is live or expired inside the
    /// grace period (release it first when its worker is dead); an abandoned one is replaced.
    ///
    /// # Errors
    /// [`LeaseError::Held`] when another lease is still in force.
    pub fn acquire(
        &mut self,
        mut lease: WorktreeLease,
        now: i64,
        ttl_seconds: u64,
        grace_seconds: u64,
    ) -> Result<(), LeaseError> {
        if self.pushing.contains(&lease.work)
            || self
                .leases
                .get(&lease.work)
                .is_some_and(|old| old.state(now, grace_seconds) != LeaseState::Abandoned)
        {
            return Err(LeaseError::Held(lease.work));
        }
        lease.acquired_at = now;
        lease.renewed_at = now;
        lease.expires_at = now.saturating_add(i64::try_from(ttl_seconds).unwrap_or(i64::MAX));
        self.leases.insert(lease.work.clone(), lease);
        Ok(())
    }

    /// Extends the lease of `worker` by `ttl_seconds` from `now`.
    ///
    /// # Errors
    /// Unknown issue, another worker's lease, or a lease that already expired.
    pub fn renew(
        &mut self,
        issue: &str,
        worker: &str,
        now: i64,
        ttl_seconds: u64,
    ) -> Result<&WorktreeLease, LeaseError> {
        let lease = self
            .leases
            .get_mut(issue)
            .ok_or_else(|| LeaseError::Unknown(issue.to_owned()))?;
        if lease.worker != worker {
            return Err(LeaseError::Foreign(issue.to_owned()));
        }
        if now >= lease.expires_at {
            return Err(LeaseError::Expired(issue.to_owned()));
        }
        lease.renewed_at = now;
        lease.expires_at = now.saturating_add(i64::try_from(ttl_seconds).unwrap_or(i64::MAX));
        Ok(lease)
    }

    /// Removes the lease; with `worker` only when it is that worker's (the dispatcher passes
    /// `None` to release a dead worker's lease).
    ///
    /// # Errors
    /// Unknown issue or another worker's lease.
    pub fn release(
        &mut self,
        issue: &str,
        worker: Option<&str>,
    ) -> Result<WorktreeLease, LeaseError> {
        let lease = self
            .leases
            .get(issue)
            .ok_or_else(|| LeaseError::Unknown(issue.to_owned()))?;
        if self.pushing.contains(issue) {
            return Err(LeaseError::Held(issue.to_owned()));
        }
        if worker.is_some_and(|w| w != lease.worker) {
            return Err(LeaseError::Foreign(issue.to_owned()));
        }
        self.leases
            .remove(issue)
            .ok_or_else(|| LeaseError::Unknown(issue.to_owned()))
    }

    /// Local leases (`host == local`) whose owner is provably gone, for a dispatcher that just
    /// started (release-gate review M7). The caller must hold the dispatcher lock of this state
    /// folder and own its control socket: then no other dispatcher of this folder runs, so a
    /// lease of an earlier process of this machine is dead unless `alive` still finds its
    /// process (a reused id: kept, it expires by time). Leases without an owner come from a
    /// version without the lock and are free for the same reason. Leases owned on another
    /// machine and satellite leases are never freed here; they only expire by time or follow
    /// the unreachable policy.
    #[must_use]
    pub fn dead_local(
        &self,
        local: &str,
        me: &LeaseOwner,
        alive: impl Fn(u32) -> bool,
    ) -> Vec<String> {
        self.leases
            .values()
            .filter(|l| l.host == local)
            .filter(|l| match &l.owner {
                None => true,
                Some(owner) if owner == me => false,
                Some(owner) if owner.machine != me.machine => false,
                Some(owner) => owner.pid == me.pid || !alive(owner.pid),
            })
            .map(|l| l.work.clone())
            .collect()
    }

    /// A restarted dispatcher takes over the lease of a worker that outlived the dispatcher
    /// before it (#965), to re-attach to it or resume it: the lease of the same worker gets
    /// `lease.owner` and a fresh term, even when it expired while no dispatcher ran; a lease that
    /// is gone (or abandoned) is taken anew. Refused while another worker's lease holds the issue:
    /// then that worker owns it and the outlived one is a duplicate.
    ///
    /// # Errors
    /// [`LeaseError::Held`] when another worker's lease is still in force.
    pub fn take_over(
        &mut self,
        mut lease: WorktreeLease,
        now: i64,
        ttl_seconds: u64,
        grace_seconds: u64,
    ) -> Result<TakeOver, LeaseError> {
        let expires = now.saturating_add(i64::try_from(ttl_seconds).unwrap_or(i64::MAX));
        match self.leases.get_mut(&lease.work) {
            Some(old) if old.worker == lease.worker => {
                old.owner = lease.owner;
                old.renewed_at = now;
                old.expires_at = expires;
                Ok(TakeOver::Renewed)
            }
            Some(old)
                if self.pushing.contains(&lease.work)
                    || old.state(now, grace_seconds) != LeaseState::Abandoned =>
            {
                Err(LeaseError::Held(lease.work))
            }
            _ => {
                lease.acquired_at = now;
                lease.renewed_at = now;
                lease.expires_at = expires;
                self.leases.insert(lease.work.clone(), lease);
                Ok(TakeOver::Taken)
            }
        }
    }

    /// Whether [`Self::take_over`] would take `issue` for `worker` at `now`.
    #[must_use]
    pub fn may_take_over(&self, issue: &str, worker: &str, now: i64, grace_seconds: u64) -> bool {
        self.leases.get(issue).is_none_or(|old| {
            old.worker == worker
                || (!self.pushing.contains(issue)
                    && old.state(now, grace_seconds) == LeaseState::Abandoned)
        })
    }

    /// Work keys whose lease would refuse a claim at `now` ([`Self::acquire`]): in force, or
    /// expired inside the grace period. A ready item among them waits until its working copy is
    /// free instead of being claimed and refused (#1493).
    #[must_use]
    pub fn held(&self, now: i64, grace_seconds: u64) -> std::collections::BTreeSet<String> {
        self.leases
            .values()
            .filter(|l| {
                self.pushing.contains(&l.work)
                    || l.state(now, grace_seconds) != LeaseState::Abandoned
            })
            .map(|l| l.work.clone())
            .collect()
    }

    /// Whether a satellite's delivery of `branch` for `issue` belongs to the lease that holds the
    /// issue now (#582, #2345): the lease names that very host and branch, and the run the
    /// delivery comes from is the lease's run. A new attempt on the same satellite works on the
    /// same branch, so without the run a delivery of the attempt before it, still on its way when
    /// the new one started, would pass. `run_id` is `None` from older satellites and a lease of
    /// an older version has none; only a lease without an ID falls back to host and branch.
    #[must_use]
    pub fn delivery_fits(
        &self,
        host: &str,
        issue: &str,
        branch: &str,
        run_id: Option<&str>,
    ) -> bool {
        self.leases.get(issue).is_some_and(|lease| {
            lease.host == host
                && lease.branch == branch
                && (lease.run_id.is_empty() || run_id == Some(lease.run_id.as_str()))
        })
    }

    /// Issues whose lease is abandoned, for the dispatcher's release pass.
    #[must_use]
    pub fn abandoned(&self, now: i64, grace_seconds: u64) -> Vec<&WorktreeLease> {
        self.leases
            .values()
            .filter(|l| l.state(now, grace_seconds) == LeaseState::Abandoned)
            .collect()
    }
}

#[cfg(test)]
mod model;

#[cfg(test)]
mod tests {
    use super::*;

    const TTL: u64 = 100;
    const GRACE: u64 = 1800;

    fn lease(work: &str, worker: &str) -> WorktreeLease {
        WorktreeLease {
            work: work.to_owned(),
            host: "mac".to_owned(),
            worker: worker.to_owned(),
            branch: "gitoodo/1-x".to_owned(),
            worktree: "/w/1".to_owned(),
            acquired_at: 0,
            renewed_at: 0,
            expires_at: 0,
            run_id: String::new(),
            owner: None,
        }
    }

    fn owner(machine: &str, pid: u32, started_at: i64) -> LeaseOwner {
        LeaseOwner {
            machine: machine.to_owned(),
            pid,
            started_at,
        }
    }

    /// #965: a restarted dispatcher takes over the lease of a worker that outlived the one
    /// before it, also after it went stale meanwhile, but never one another worker holds now.
    #[test]
    fn a_restarted_dispatcher_takes_over_the_lease_of_an_outlived_worker() {
        let me = owner("mac", 60, 1000);
        let mut s = LeaseStore::default();
        let mut old = lease("a#1", "w1");
        old.owner = Some(owner("mac", 50, 900));
        s.acquire(old, 0, TTL, GRACE).unwrap();
        let mut mine = lease("a#1", "w1");
        mine.owner = Some(me.clone());
        // Live: renewed under the new owner.
        assert_eq!(
            s.take_over(mine.clone(), 50, TTL, GRACE),
            Ok(TakeOver::Renewed)
        );
        let held = s.get("a#1").unwrap();
        assert_eq!(held.owner.as_ref(), Some(&me));
        assert_eq!(held.expires_at, 150);
        // Stale (expired while no dispatcher renewed it): still the same worker's.
        assert_eq!(
            s.take_over(mine.clone(), 400, TTL, GRACE),
            Ok(TakeOver::Renewed)
        );
        assert_eq!(s.get("a#1").unwrap().expires_at, 500);
        // Another worker holds the issue now: the outlived one is a duplicate.
        let _ = s.release("a#1", None);
        s.acquire(lease("a#1", "w2"), 500, TTL, GRACE).unwrap();
        assert!(!s.may_take_over("a#1", "w1", 510, GRACE));
        assert!(s.may_take_over("a#1", "w2", 510, GRACE));
        assert!(s.may_take_over("a#2", "w1", 510, GRACE));
        assert_eq!(
            s.take_over(mine.clone(), 510, TTL, GRACE),
            Err(LeaseError::Held("a#1".into()))
        );
        assert_eq!(s.get("a#1").unwrap().worker, "w2");
        // Abandoned by that worker: taken anew.
        let late = 600 + i64::try_from(GRACE).unwrap() + 1;
        assert_eq!(s.take_over(mine, late, TTL, GRACE), Ok(TakeOver::Taken));
        assert_eq!(s.get("a#1").unwrap().worker, "w1");
        // Gone: taken anew.
        let _ = s.release("a#1", None);
        assert_eq!(
            s.take_over(lease("a#1", "w1"), late, TTL, GRACE),
            Ok(TakeOver::Taken)
        );
    }

    /// M7: a restarted dispatcher frees only leases whose owner is provably gone.
    #[test]
    fn only_leases_of_dead_local_owners_are_freed_at_start() {
        let me = owner("mac", 50, 900);
        let mut s = LeaseStore::default();
        let mut add = |issue: &str, host: &str, who: Option<LeaseOwner>| {
            let mut l = lease(issue, "w");
            l.host = host.to_owned();
            l.owner = who;
            s.acquire(l, 0, TTL, GRACE).unwrap();
        };
        add("a#1", "local", Some(owner("mac", 10, 100))); // dead earlier process
        add("a#2", "local", Some(owner("mac", 11, 100))); // still alive (reused id)
        add("a#3", "local", Some(owner("pc", 10, 100))); // another machine
        add("a#4", "sat-1", Some(owner("mac", 10, 100))); // satellite lease
        add("a#5", "local", None); // written by an older version
        add("a#6", "local", Some(me.clone())); // our own
        add("a#7", "local", Some(owner("mac", 50, 100))); // same id, earlier start: reused
        let freed = s.dead_local("local", &me, |pid| pid == 11 || pid == 50);
        assert_eq!(freed, ["a#1", "a#5", "a#7"]);
    }

    #[test]
    fn the_run_id_is_kept_and_older_lease_files_still_load() {
        let mut held = lease("a#1", "w1");
        let empty = serde_json::to_string(&held).unwrap();
        assert!(!empty.contains("run_id"), "{empty}");
        assert_eq!(serde_json::from_str::<WorktreeLease>(&empty).unwrap(), held);
        held.run_id = "r-7k2m9q4xzt".into();
        let json = serde_json::to_string(&held).unwrap();
        assert_eq!(serde_json::from_str::<WorktreeLease>(&json).unwrap(), held);
    }

    #[test]
    fn state_table() {
        let mut s = LeaseStore::default();
        s.acquire(lease("a#1", "w1"), 1000, TTL, GRACE).unwrap();
        let l = s.get("a#1").unwrap();
        for (now, want) in [
            (1000, LeaseState::Live),
            (1099, LeaseState::Live),
            (1100, LeaseState::Expired),
            (2899, LeaseState::Expired),
            (2900, LeaseState::Abandoned),
            (9999, LeaseState::Abandoned),
        ] {
            assert_eq!(l.state(now, GRACE), want, "now {now}");
        }
    }

    #[test]
    fn acquire_table() {
        // (existing acquired at 1000 with ttl 100, now, expect ok)
        for (now, ok) in [(1050, false), (1100, false), (2899, false), (2900, true)] {
            let mut s = LeaseStore::default();
            s.acquire(lease("a#1", "w1"), 1000, TTL, GRACE).unwrap();
            let r = s.acquire(lease("a#1", "w2"), now, TTL, GRACE);
            assert_eq!(r.is_ok(), ok, "now {now}");
            if ok {
                assert_eq!(s.get("a#1").unwrap().worker, "w2");
                assert_eq!(s.get("a#1").unwrap().expires_at, now + 100);
            } else {
                assert_eq!(r, Err(LeaseError::Held("a#1".to_owned())));
                assert_eq!(s.get("a#1").unwrap().worker, "w1");
            }
        }
    }

    #[test]
    fn different_issues_do_not_collide() {
        let mut s = LeaseStore::default();
        s.acquire(lease("a#1", "w1"), 0, TTL, GRACE).unwrap();
        s.acquire(lease("a#2", "w2"), 0, TTL, GRACE).unwrap();
        assert_eq!(s.iter().count(), 2);
    }

    #[test]
    fn renew_table() {
        let mut s = LeaseStore::default();
        s.acquire(lease("a#1", "w1"), 1000, TTL, GRACE).unwrap();
        assert_eq!(
            s.renew("a#2", "w1", 1010, TTL),
            Err(LeaseError::Unknown("a#2".into()))
        );
        assert_eq!(
            s.renew("a#1", "w9", 1010, TTL),
            Err(LeaseError::Foreign("a#1".into()))
        );
        assert_eq!(
            s.renew("a#1", "w1", 1100, TTL),
            Err(LeaseError::Expired("a#1".into()))
        );
        let l = s.renew("a#1", "w1", 1050, TTL).unwrap();
        assert_eq!(
            (l.acquired_at, l.renewed_at, l.expires_at),
            (1000, 1050, 1150)
        );
    }

    #[test]
    fn release_table() {
        let mut s = LeaseStore::default();
        s.acquire(lease("a#1", "w1"), 0, TTL, GRACE).unwrap();
        assert_eq!(
            s.release("a#1", Some("w2")),
            Err(LeaseError::Foreign("a#1".into()))
        );
        assert!(s.release("a#1", Some("w1")).is_ok());
        assert_eq!(
            s.release("a#1", None),
            Err(LeaseError::Unknown("a#1".into()))
        );
        s.acquire(lease("a#1", "w1"), 0, TTL, GRACE).unwrap();
        assert!(s.release("a#1", None).is_ok());
        assert!(s.get("a#1").is_none());
    }

    #[test]
    fn abandoned_lists_only_past_grace() {
        let mut s = LeaseStore::default();
        s.acquire(lease("a#1", "w1"), 0, TTL, GRACE).unwrap();
        s.acquire(lease("a#2", "w2"), 1500, TTL, GRACE).unwrap();
        let now = 2000;
        let got: Vec<_> = s
            .abandoned(now, GRACE)
            .iter()
            .map(|l| l.work.clone())
            .collect();
        assert_eq!(got, ["a#1"]);
    }

    #[test]
    fn persists_atomically_and_missing_file_is_empty() {
        let dir = tempfile::tempdir().unwrap();
        let path = file_path(dir.path());
        assert_eq!(LeaseStore::load(&path).unwrap(), LeaseStore::default());
        let mut s = LeaseStore::default();
        s.acquire(lease("a#1", "w1"), 5, TTL, GRACE).unwrap();
        s.save(&path).unwrap();
        assert_eq!(LeaseStore::load(&path).unwrap(), s);
        std::fs::write(&path, b"not json").unwrap();
        assert_eq!(LeaseStore::load(&path), Err(LeaseError::Io));
        // Any I/O error other than NotFound (here reading a directory) must fail, not return empty.
        assert_eq!(LeaseStore::load(dir.path()), Err(LeaseError::Io));
    }

    /// #2345: a delivery counts only for the run that holds the lease now; only older lease files without a run fall back to host and branch.
    #[test]
    fn a_delivery_of_an_earlier_run_does_not_fit_the_lease_of_the_next() {
        let mut s = LeaseStore::default();
        let mut held = lease("a#1", "w2");
        held.host = "sat".into();
        held.run_id = "r-2".into();
        s.acquire(held, 0, TTL, GRACE).unwrap();
        let branch = "gitoodo/1-x";
        assert!(s.delivery_fits("sat", "a#1", branch, Some("r-2")));
        assert!(!s.delivery_fits("sat", "a#1", branch, Some("r-1")));
        assert!(!s.delivery_fits("sat", "a#1", branch, None));
        assert!(!s.delivery_fits("mac", "a#1", branch, Some("r-2")));
        assert!(!s.delivery_fits("sat", "a#1", "other", Some("r-2")));
        assert!(!s.delivery_fits("sat", "a#2", branch, Some("r-2")));
        let _ = s.release("a#1", None);
        let mut older = lease("a#1", "w2");
        older.host = "sat".into();
        s.acquire(older, 0, TTL, GRACE).unwrap();
        assert!(s.delivery_fits("sat", "a#1", branch, Some("r-1")));
    }

    #[test]
    fn issue_key_separates_repos() {
        assert_ne!(issue_key("acc", "a/x", 1), issue_key("acc", "a/y", 1));
    }

    #[test]
    fn legacy_lease_file_loads_as_issue_key_and_gitlab_pull_does_not_collide() {
        let dir = tempfile::tempdir().unwrap();
        let path = file_path(dir.path());
        // Older version wrote the key in the `issue` field.
        let legacy = serde_json::json!({
            "leases": {
                "gl/org/sub/proj#7": {
                    "issue": "gl/org/sub/proj#7",
                    "host": "mac",
                    "worker": "w1",
                    "branch": "gitoodo/7-fix",
                    "worktree": "/w/7",
                    "acquired_at": 10,
                    "renewed_at": 10,
                    "expires_at": 100
                }
            }
        });
        std::fs::write(&path, serde_json::to_vec(&legacy).unwrap()).unwrap();
        let mut store = LeaseStore::load(&path).unwrap();
        let loaded = store.get("gl/org/sub/proj#7").unwrap();
        assert_eq!(loaded.work, "gl/org/sub/proj#7");
        assert_eq!(
            loaded.work_key(),
            Some(WorkKey::issue("gl", "org/sub/proj", 7))
        );
        // Same GitLab number as merge request (!7) lives side by side without colliding.
        let pr_key = work_key("gl", "org/sub/proj", WorkItem::Pull(7));
        assert_eq!(pr_key, "gl/org/sub/proj!7");
        assert_eq!(parse_issue_key(&pr_key), None);
        assert_eq!(
            parse_work_key(&pr_key),
            Some(WorkKey::pull("gl", "org/sub/proj", 7))
        );
        store.acquire(lease(&pr_key, "w2"), 20, TTL, GRACE).unwrap();
        assert_eq!(store.iter().count(), 2);
        assert_eq!(store.get(&pr_key).unwrap().worker, "w2");
        assert_eq!(store.get("gl/org/sub/proj#7").unwrap().worker, "w1");
        store.save(&path).unwrap();
        assert_eq!(LeaseStore::load(&path).unwrap(), store);
    }
}
