//! Satellite workers that survive a dispatcher restart.
//!
//! A worker on a satellite runs under the satellite's service, not under this dispatcher, so it
//! outlives every update or restart of the main host. What the dispatcher needs to supervise it
//! (the issue, its run, the start command for a restart, the worktree there) used to live only
//! in memory: after a restart the worker ran on unseen, its exit was dropped, its hang never
//! noticed, and its slot stayed taken. The dispatcher now keeps that in `remote-runs.json` in the
//! state folder ([`RemoteRecord`]) and takes the workers over at its start, as it does with the
//! local ones (`handover`). Like a run file it holds no environment, so no capability, token or
//! credential ever reaches it; the next dispatcher builds the environment again.
//!
//! A satellite lease of an earlier dispatcher process of this machine without a record (a
//! worker started by a build before this file existed) is taken over too, once the satellite
//! lists its worker ([`dead_remote`]): without a start command it is not restarted, its issue
//! goes back into the queue when it ends or hangs.

use super::lease::{LeaseOwner, WorktreeLease};
use crate::agent::AgentKind;
use crate::model::IssueKind;
use crate::store::fsutil::write_atomic;
use crate::work_key::{WorkItem, WorkKey};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const fn default_kind() -> IssueKind {
    IssueKind::Issue
}

const fn is_issue_kind(kind: &IssueKind) -> bool {
    matches!(kind, IssueKind::Issue)
}

/// File of the satellite runs below the state folder.
pub const FILE_NAME: &str = "remote-runs.json";
/// Version of the file; a newer one is left alone.
pub const VERSION: u32 = 1;

/// One worker on a satellite, as the dispatcher that started it (or took it over) knows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteRecord {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_choice: Option<crate::agent::issue_model::Choice>,
    /// The work key (`account/owner/name#number` or `account/owner/name!number`).
    pub key: String,
    /// The satellite's name in the configuration.
    pub host: String,
    pub account_id: String,
    pub repo: String,
    pub number: u64,
    /// Whether this run works on an issue or a pull/merge request; defaults to `Issue` in files
    /// written by older versions.
    #[serde(default = "default_kind", skip_serializing_if = "is_issue_kind")]
    pub kind: IssueKind,
    /// The worktree as the lease names it.
    pub worktree: PathBuf,
    pub branch: String,
    /// Lease id at the classifier (for `Done`); empty when not known.
    #[serde(default)]
    pub lease_id: String,
    pub worker: String,
    pub agent: AgentKind,
    pub run_id: String,
    pub run_started_ms: i64,
    /// The start command Gitoodo built; empty `program` when not known (taken over from a
    /// lease): such a run is not restarted, its issue goes back into the queue.
    pub program: String,
    pub args: Vec<String>,
    /// The worktree on the satellite, as configured (expanded there).
    pub cwd: String,
    pub clean_env: bool,
    /// The agent the satellite resolves its own program for (`Request::Spawn::agent`).
    #[serde(default)]
    pub spawn_agent: Option<AgentKind>,
    pub restarts: u32,
    /// Unix seconds of the last (re)start, kept over a takeover (the overview shows it).
    pub started_at: i64,
    /// The worker had ended and its end was being handled (merge, restart, completion) when the
    /// record was written. The next dispatcher does not take such a run over: the satellite no
    /// longer has its worker, and the usual recovery of an open pull request or an expired
    /// lease picks the issue up, as after the end of a local worker.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub exited: bool,
}

impl RemoteRecord {
    /// The work item this run works on, taken from [`Self::key`] when it parses as a [`WorkKey`]
    /// and falling back to [`Self::kind`] and [`Self::number`].
    #[must_use]
    pub fn work_item(&self) -> WorkItem {
        WorkKey::parse(&self.key).map_or_else(|| WorkItem::new(self.kind, self.number), |k| k.item)
    }
}

#[derive(Debug, Serialize, Deserialize)]
struct File {
    version: u32,
    runs: Vec<RemoteRecord>,
}

/// Path of the file below `state_dir`.
#[must_use]
pub fn file_path(state_dir: &Path) -> PathBuf {
    state_dir.join(FILE_NAME)
}

/// The file's bytes for `runs` (sorted by issue key, so an unchanged set gives the same bytes).
#[must_use]
pub fn encode(runs: &[RemoteRecord]) -> Vec<u8> {
    let mut runs = runs.to_vec();
    runs.sort_by(|a, b| a.key.cmp(&b.key));
    serde_json::to_vec_pretty(&File {
        version: VERSION,
        runs,
    })
    .unwrap_or_default()
}

/// Writes `runs` when they differ from the file (owner-only like every state file); an empty
/// set removes it. A file of a newer version (a newer build ran and was replaced by this one)
/// is neither overwritten nor removed: this build cannot tell what it would lose.
///
/// # Errors
/// The file cannot be written or removed.
pub fn save(state_dir: &Path, runs: &[RemoteRecord]) -> std::io::Result<()> {
    let path = file_path(state_dir);
    if newer(&path) {
        return Ok(());
    }
    if runs.is_empty() {
        return match std::fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    }
    let bytes = encode(runs);
    if std::fs::read(&path).is_ok_and(|old| old == bytes) {
        return Ok(());
    }
    write_atomic(&path, &bytes).map_err(std::io::Error::other)
}

/// Whether the file at `path` was written by a newer build.
fn newer(path: &Path) -> bool {
    #[derive(Deserialize)]
    struct Version {
        version: u32,
    }
    std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Version>(&bytes).ok())
        .is_some_and(|v| v.version > VERSION)
}

/// The records of the file; none when it is missing, unreadable or of a newer version.
#[must_use]
pub fn load(state_dir: &Path) -> Vec<RemoteRecord> {
    std::fs::read(file_path(state_dir))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<File>(&bytes).ok())
        .filter(|file| file.version <= VERSION)
        .map(|file| file.runs)
        .unwrap_or_default()
}

/// Satellite leases (`host != local`) of earlier dispatcher processes of this machine that are
/// gone: their workers may still run on the satellite with nobody supervising them. The caller
/// holds the dispatcher lock of this state folder, so no other dispatcher of it runs; a lease
/// owned on another machine, by this process or by a process `alive` still finds is not one.
#[must_use]
pub fn dead_remote<'a>(
    leases: impl Iterator<Item = &'a WorktreeLease>,
    local: &str,
    me: &LeaseOwner,
    alive: impl Fn(u32) -> bool,
) -> Vec<WorktreeLease> {
    leases
        .filter(|l| l.host != local)
        .filter(|l| l.owner.as_ref() != Some(me) && may_adopt(l.owner.as_ref(), me, &alive))
        .cloned()
        .collect()
}

/// Whether the dispatcher `me` may take over a satellite lease owned by `owner`: its own, one
/// without an owner (older builds), or one of a gone dispatcher process of this machine. A lease
/// owned on another machine never is: that machine's dispatcher supervises the worker.
#[must_use]
pub fn may_adopt(owner: Option<&LeaseOwner>, me: &LeaseOwner, alive: impl Fn(u32) -> bool) -> bool {
    match owner {
        None => true,
        Some(owner) if owner == me => true,
        Some(owner) if owner.machine != me.machine => false,
        Some(owner) => owner.pid == me.pid || !alive(owner.pid),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(key: &str) -> RemoteRecord {
        RemoteRecord {
            model_choice: None,
            key: key.into(),
            host: "sat".into(),
            account_id: "acc".into(),
            repo: "o/r".into(),
            number: 1,
            kind: IssueKind::Issue,
            worktree: "/w".into(),
            branch: "b".into(),
            lease_id: "l".into(),
            worker: "w".into(),
            agent: AgentKind::Codex,
            run_id: "r-1".into(),
            run_started_ms: 5,
            program: "codex".into(),
            args: vec!["--x".into()],
            cwd: "~/wt".into(),
            clean_env: true,
            spawn_agent: Some(AgentKind::Codex),
            restarts: 2,
            started_at: 9,
            exited: false,
        }
    }

    #[test]
    fn records_round_trip_and_an_empty_set_removes_the_file() {
        let dir = tempfile::tempdir().unwrap();
        assert!(load(dir.path()).is_empty(), "no file, no records");
        let mut runs = vec![record("acc/o/r#2"), record("acc/o/r#1")];
        runs[0].model_choice = Some(
            serde_json::from_value(serde_json::json!({
                "model": "gpt-6.2-astra", "rule": {"kind": "label", "label": "model:gone"},
                "fallback": {"requested": "gone", "reason": "unknown_or_unavailable_model"}
            }))
            .unwrap(),
        );
        save(dir.path(), &runs).unwrap();
        let back = load(dir.path());
        assert_eq!(back.len(), 2);
        assert_eq!(back[0].key, "acc/o/r#1", "sorted by key");
        assert_eq!(back[1], runs[0]);
        let text = std::fs::read_to_string(file_path(dir.path())).unwrap();
        assert!(!text.contains("\"env\""), "no environment is ever written");
        save(dir.path(), &[]).unwrap();
        assert!(!file_path(dir.path()).exists());
        save(dir.path(), &[]).unwrap();
    }

    #[test]
    fn a_newer_or_broken_file_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(file_path(dir.path()), b"{").unwrap();
        assert!(load(dir.path()).is_empty());
        let newer = br#"{"version":99,"runs":[]}"#;
        std::fs::write(file_path(dir.path()), newer).unwrap();
        assert!(load(dir.path()).is_empty());
        // A newer build's file stays as it is: neither overwritten nor removed.
        save(dir.path(), &[record("acc/o/r#1")]).unwrap();
        save(dir.path(), &[]).unwrap();
        assert_eq!(std::fs::read(file_path(dir.path())).unwrap(), newer);
    }

    #[test]
    fn an_ended_run_is_written_and_read_back_as_ended() {
        let dir = tempfile::tempdir().unwrap();
        let mut ended = record("acc/o/r#1");
        ended.exited = true;
        save(dir.path(), &[ended, record("acc/o/r#2")]).unwrap();
        let back = load(dir.path());
        assert!(back[0].exited);
        assert!(!back[1].exited);
        let text = std::fs::read_to_string(file_path(dir.path())).unwrap();
        assert_eq!(text.matches("exited").count(), 1, "only where it is set");
    }

    #[test]
    fn only_satellite_leases_of_gone_processes_of_this_machine_are_dead() {
        let me = LeaseOwner {
            machine: "mac".into(),
            pid: 10,
            started_at: 1,
        };
        let lease = |work: &str, host: &str, owner: Option<(&str, u32)>| WorktreeLease {
            work: work.into(),
            host: host.into(),
            worker: "w".into(),
            branch: "b".into(),
            worktree: "/w".into(),
            acquired_at: 0,
            renewed_at: 0,
            expires_at: 0,
            run_id: String::new(),
            owner: owner.map(|(machine, pid)| LeaseOwner {
                machine: machine.into(),
                pid,
                started_at: 0,
            }),
        };
        let leases = [
            lease("a#1", "sat", Some(("mac", 7))),
            lease("a#2", "sat", Some(("mac", 8))),
            lease("a#3", "sat", Some(("other", 7))),
            lease("a#4", "local", Some(("mac", 7))),
            lease("a#5", "sat", None),
            lease("a#6", "sat", Some(("mac", 10))),
        ];
        let mut leases = leases.to_vec();
        leases[5].owner = Some(me.clone());
        let dead: Vec<String> = dead_remote(leases.iter(), "local", &me, |pid| pid == 8)
            .into_iter()
            .map(|l| l.work)
            .collect();
        assert_eq!(dead, ["a#1", "a#5"]);
        let other = leases[2].owner.as_ref();
        assert!(!may_adopt(other, &me, |_| false), "another machine's lease");
        assert!(may_adopt(Some(&me), &me, |_| true));
        assert!(may_adopt(None, &me, |_| true));
        assert!(
            !may_adopt(leases[1].owner.as_ref(), &me, |pid| pid == 8),
            "alive here"
        );
    }

    #[test]
    fn legacy_remote_runs_default_to_issue_and_pull_records_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let legacy = serde_json::json!({
            "version": 1,
            "runs": [{
                "key": "acc/o/r#4",
                "host": "sat",
                "account_id": "acc",
                "repo": "o/r",
                "number": 4,
                "worktree": "/w/4",
                "branch": "gitoodo/4-x",
                "lease_id": "l",
                "worker": "w",
                "agent": "codex",
                "run_id": "r-1",
                "run_started_ms": 5,
                "program": "codex",
                "args": [],
                "cwd": "~/wt/4",
                "clean_env": true,
                "spawn_agent": "codex",
                "restarts": 0,
                "started_at": 9
            }]
        });
        std::fs::write(file_path(dir.path()), serde_json::to_vec(&legacy).unwrap()).unwrap();
        let loaded = load(dir.path());
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].kind, IssueKind::Issue);
        assert_eq!(loaded[0].work_item(), WorkItem::Issue(4));
        assert_eq!(loaded[0].model_choice, None);

        let mut pull_rec = record("gl/org/sub/proj!4");
        pull_rec.account_id = "gl".into();
        pull_rec.repo = "org/sub/proj".into();
        pull_rec.number = 4;
        pull_rec.kind = IssueKind::Pull;
        pull_rec.model_choice = Some(
            serde_json::from_value(serde_json::json!({
                "model": "example-model", "rule": {"kind": "label", "label": "model:example"}
            }))
            .unwrap(),
        );
        save(dir.path(), &[pull_rec.clone()]).unwrap();
        let back = load(dir.path());
        assert_eq!(back, vec![pull_rec]);
        assert_eq!(back[0].work_item(), WorkItem::Pull(4));
    }
}
