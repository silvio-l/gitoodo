//! Workers that survive an update of the dispatcher (#965).
//!
//! Every local worker runs under its own small host process (`gitoodo worker-host`), detached
//! from the dispatcher: the host holds the worker's pseudo terminal, keeps its output and exit
//! code, and serves them on a private socket. Next to it the dispatcher keeps a run file
//! (`<state>/runs/<host id>.json`, [`RunRecord`]) with everything a later dispatcher needs to take
//! the worker over: the issue, its lease, the worktree, the start command (never the worker's
//! capability, only its hash) and the agent's session.
//!
//! A dispatcher that starts finds the run files, asks each host how its worker is
//! ([`Probe`]), and [`decide`]s: re-attach to a worker that still runs (or ended meanwhile, so
//! its end is handled as usual), resume the agent's session in the kept worktree when the host is
//! gone, start afresh in that worktree when there is no session, and drop the run when another
//! worker holds the issue now or the worktree is gone. Only one dispatcher of a state folder runs
//! at a time (its lock), and the lease decides who owns an issue, so a worker is never started
//! twice.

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

/// Folder of the run files below the state folder.
pub const RUNS_DIR: &str = "runs";
/// Version of the run file; a newer one is left alone.
pub const RECORD_VERSION: u32 = 1;
/// How long a host keeps a worker running with no dispatcher attached before it ends it; the
/// next dispatcher resumes the session then. Long enough for any update.
pub const ORPHAN_SECS: u64 = 15 * 60;
/// How long a host keeps the exit code of a finished worker for the next dispatcher.
pub const LINGER_SECS: u64 = 24 * 60 * 60;

/// Folder of the run files below `state_dir`.
#[must_use]
pub fn runs_dir(state_dir: &Path) -> PathBuf {
    state_dir.join(RUNS_DIR)
}

/// A short random host id (`w-` and 12 hex digits): it names the run file and the socket, and
/// a socket path has at most about a hundred bytes.
#[must_use]
pub fn new_host_id() -> Option<String> {
    let mut b = [0_u8; 6];
    getrandom::fill(&mut b).ok()?;
    Some(format!(
        "w-{}",
        b.iter().map(|x| format!("{x:02x}")).collect::<String>()
    ))
}

/// Whether `id` is a host id of this module (it becomes a file name).
#[must_use]
pub fn is_host_id(id: &str) -> bool {
    id.len() == 14 && id.starts_with("w-") && id[2..].bytes().all(|b| b.is_ascii_hexdigit())
}

/// The socket of host `id`: a socket file in the runs folder, on Windows a per-user named pipe.
#[must_use]
pub fn host_socket(runs_dir: &Path, id: &str) -> PathBuf {
    #[cfg(windows)]
    {
        let _ = runs_dir;
        let user: String = crate::paths::account_name()
            .unwrap_or_default()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect();
        PathBuf::from(format!(r"\\.\pipe\gitoodo-worker-{user}-{id}"))
    }
    #[cfg(not(windows))]
    {
        let direct = runs_dir.join(format!("{id}.sock"));
        if direct.as_os_str().len() <= MAX_SOCKET_PATH {
            return direct;
        }
        short_socket_dir(runs_dir, std::env::var_os("HOME").map(PathBuf::from))
            .map_or(direct, |dir| dir.join(format!("{id}.sock")))
    }
}

/// Longest socket path that fits `sun_path` on macOS (104 bytes with the NUL), with a margin.
#[cfg(not(windows))]
const MAX_SOCKET_PATH: usize = 100;

/// A short, durable folder for the sockets of `runs_dir` when its own path is too long for a
/// socket (an account name over 14 characters on macOS): `~/.gitoodo-sock/<hash of runs_dir>`,
/// created 0700. It lies outside every cache folder, so nothing clears it. `None` when no
/// short enough folder can be made.
#[cfg(not(windows))]
fn short_socket_dir(runs_dir: &Path, home: Option<PathBuf>) -> Option<PathBuf> {
    use sha2::{Digest as _, Sha256};
    use std::os::unix::fs::DirBuilderExt as _;
    let hash: String = Sha256::digest(runs_dir.as_os_str().as_encoded_bytes())
        .iter()
        .take(4)
        .map(|b| format!("{b:02x}"))
        .collect();
    let dir = home?.join(".gitoodo-sock").join(hash);
    if dir.join("w-000000000000.sock").as_os_str().len() > MAX_SOCKET_PATH {
        return None;
    }
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&dir)
        .ok()?;
    Some(dir)
}

/// File the host writes the exit code to when its worker ended and no dispatcher took it.
#[must_use]
pub fn exit_file(runs_dir: &Path, id: &str) -> PathBuf {
    runs_dir.join(format!("{id}.exit"))
}

fn record_file(runs_dir: &Path, id: &str) -> PathBuf {
    runs_dir.join(format!("{id}.json"))
}

/// The hash a run file keeps of the worker's capability: a later dispatcher recognises the
/// worker's requests by it, and the capability itself never touches the disk.
#[must_use]
pub fn capability_digest(capability: &str) -> String {
    use sha2::{Digest as _, Sha256};
    Sha256::digest(capability.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// One worker under a host, as the dispatcher that started it recorded it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunRecord {
    /// Non-secret selection metadata, retained when the launch environment is rebuilt.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_choice: Option<crate::agent::issue_model::Choice>,
    pub version: u32,
    pub host_id: String,
    /// The host's socket (named pipe on Windows).
    pub socket: PathBuf,
    /// The work key (`account/owner/name#number` or `account/owner/name!number`) or an
    /// automation session's key.
    pub key: String,
    pub account_id: String,
    pub repo: String,
    pub number: u64,
    /// Whether this run works on an issue or a pull/merge request; defaults to `Issue` in files
    /// written by older versions.
    #[serde(default = "default_kind", skip_serializing_if = "is_issue_kind")]
    pub kind: IssueKind,
    pub worktree: PathBuf,
    pub branch: String,
    pub lease_id: String,
    pub worker: String,
    pub agent: AgentKind,
    pub run_id: String,
    pub run_started_ms: i64,
    pub restarts: u32,
    /// Unix seconds this worker process started.
    pub started_at: i64,
    /// The agent's session to resume: preset for Claude Code, found later for Codex.
    #[serde(default)]
    pub session: Option<String>,
    /// [`capability_digest`] of the worker's capability.
    pub capability_digest: String,
    /// The start command Gitoodo built (agent options and brief). No environment: a dispatcher
    /// that takes the worker over builds it again as for any start, so nothing from it (the
    /// capability, a token, a credential in a URL) is ever written here.
    pub program: String,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    pub clean_env: bool,
    #[serde(default)]
    pub host_pid: Option<u32>,
    #[serde(default)]
    pub agent_pid: Option<u32>,
    /// Paused for lack of disk space (#970) when last written: the next dispatcher keeps it
    /// paused (its processes are stopped) and resumes it once the disk has space again.
    #[serde(default)]
    pub disk_paused: bool,
    /// The worker was reminded once after a turn end without a result: the next idle turn ends
    /// the run instead of a second reminder, also after a dispatcher change.
    #[serde(default)]
    pub nudged: bool,
    /// The worker's last turn ended without a result (a `Stop` hook) and was not looked at yet:
    /// the next dispatcher takes the step (reminder, end or release) after a full grace, since
    /// an idle agent sends no further hook.
    #[serde(default)]
    pub turn_ended: bool,
    /// The worker was stopped by its usage limit and waits for "continue" at the reset.
    #[serde(default)]
    pub limited: bool,
    /// Unix seconds a person last typed into the session: a session someone talks to stays
    /// theirs across a dispatcher change.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub typed_at: Option<i64>,
}

impl RunRecord {
    /// The work item this run works on, taken from [`Self::key`] when it parses as a [`WorkKey`]
    /// and falling back to [`Self::kind`] and [`Self::number`].
    #[must_use]
    pub fn work_item(&self) -> WorkItem {
        WorkKey::parse(&self.key).map_or_else(|| WorkItem::new(self.kind, self.number), |k| k.item)
    }

    /// Writes the run file atomically (owner-only on Unix like every state file).
    ///
    /// # Errors
    /// The folder or file cannot be written.
    pub fn save(&self, runs_dir: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(runs_dir)?;
        let bytes = serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?;
        write_atomic(&record_file(runs_dir, &self.host_id), &bytes).map_err(std::io::Error::other)
    }

    /// Removes the run file and the host's exit file.
    pub fn remove(runs_dir: &Path, id: &str) {
        if is_host_id(id) {
            let _ = std::fs::remove_file(record_file(runs_dir, id));
            let _ = std::fs::remove_file(exit_file(runs_dir, id));
        }
    }

    /// Every readable run file of this version in `runs_dir`, oldest first. Unreadable ones
    /// are reported by host id so the caller can remove them. Exit files no run file refers to
    /// (a host that wrote its code after its dispatcher had handled the end) are removed.
    #[must_use]
    pub fn load_all(runs_dir: &Path) -> (Vec<Self>, Vec<String>) {
        let mut good = Vec::new();
        let mut bad = Vec::new();
        let Ok(entries) = std::fs::read_dir(runs_dir) else {
            return (good, bad);
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            if let Some(id) = name.to_str().and_then(|n| n.strip_suffix(".exit"))
                && is_host_id(id)
                && !record_file(runs_dir, id).exists()
            {
                let _ = std::fs::remove_file(entry.path());
                continue;
            }
            let Some(id) = name.to_str().and_then(|n| n.strip_suffix(".json")) else {
                continue;
            };
            if !is_host_id(id) {
                continue;
            }
            match std::fs::read(entry.path())
                .ok()
                .and_then(|b| serde_json::from_slice::<Self>(&b).ok())
            {
                Some(r) if r.version == RECORD_VERSION && r.host_id == id => good.push(r),
                Some(r) if r.version > RECORD_VERSION => {}
                _ => bad.push(id.to_owned()),
            }
        }
        good.sort_by(|a, b| a.started_at.cmp(&b.started_at).then(a.key.cmp(&b.key)));
        (good, bad)
    }
}

/// The exit code a host left in its exit file (`Some(None)`: ended, code unknown).
#[must_use]
pub fn read_exit(runs_dir: &Path, id: &str) -> Option<Option<u32>> {
    let text = std::fs::read_to_string(exit_file(runs_dir, id)).ok()?;
    let text = text.trim();
    Some(text.parse().ok())
}

/// Leaves the exit code of host `id`'s worker for the next dispatcher (empty: unknown).
///
/// # Errors
/// The file cannot be written.
pub fn write_exit(runs_dir: &Path, id: &str, code: Option<u32>) -> std::io::Result<()> {
    let text = code.map_or_else(String::new, |c| c.to_string());
    write_atomic(&exit_file(runs_dir, id), text.as_bytes()).map_err(std::io::Error::other)
}

/// What a dispatcher found of a recorded worker's host.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Probe {
    /// The host answers and its worker runs.
    Running,
    /// The worker ended (the host still answers, or left its exit code).
    Exited(Option<u32>),
    /// No host and no exit code: the worker died with its host (or never started).
    Gone,
}

/// Why a recorded run is dropped instead of taken over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DropReason {
    /// Another worker holds the issue's lease now: taking this one over would run it twice.
    Held,
    /// The worktree is gone: nothing to resume; the issue goes back into the queue.
    WorktreeGone,
    /// An automation session whose process is gone: it is not resumed.
    SessionGone,
}

impl DropReason {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Held => "held_by_another_worker",
            Self::WorktreeGone => "worktree_gone",
            Self::SessionGone => "session_gone",
        }
    }
}

/// What a starting dispatcher does with one recorded worker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    /// Attach to the host and supervise the worker as if it had started it.
    Reattach,
    /// Start the agent again in the kept worktree, continuing `session`.
    Resume { session: String },
    /// Start the agent afresh in the kept worktree (no session to continue).
    Fresh,
    /// Forget the run (and end its host if it still runs).
    Drop(DropReason),
}

/// The decision for one recorded worker. `may_own` says whether its lease may be taken over
/// ([`super::lease::LeaseStore::may_take_over`]; always true for automation sessions, which
/// have none), `automation` whether it is an automation session, `session` the agent session
/// that can be resumed (already checked to exist).
#[must_use]
pub fn decide(
    probe: Probe,
    may_own: bool,
    automation: bool,
    worktree_exists: bool,
    session: Option<&str>,
) -> Decision {
    if !may_own {
        return Decision::Drop(DropReason::Held);
    }
    match probe {
        Probe::Running | Probe::Exited(_) => Decision::Reattach,
        Probe::Gone if automation => Decision::Drop(DropReason::SessionGone),
        Probe::Gone if !worktree_exists => Decision::Drop(DropReason::WorktreeGone),
        Probe::Gone => session.map_or(Decision::Fresh, |s| Decision::Resume {
            session: s.to_owned(),
        }),
    }
}

/// What the dispatcher sends a host (one JSON line per connection).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum HostRequest {
    /// The host's state ([`HostInfo`]).
    Info,
    /// Stream the worker's terminal: the attach frames of the dispatcher protocol
    /// (`crate::dispatcher_rpc::Frame`) follow in both directions.
    Attach,
    /// End the worker.
    Kill,
}

/// A host's answer to [`HostRequest::Info`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostInfo {
    /// The Gitoodo version of the host.
    pub version: String,
    pub pid: u32,
    #[serde(default)]
    pub agent_pid: Option<u32>,
    /// The worker ended.
    #[serde(default)]
    pub exited: bool,
    /// Its exit code, when known.
    #[serde(default)]
    pub code: Option<u32>,
    /// What the agent shows it does right now, from its terminal (status sequence or window
    /// title, [`crate::agent::live`]); absent when the terminal says nothing, the worker ended,
    /// or the host is older. The sidebar turns an own session's ring from it, from `silent_ms`
    /// where it is absent ([`crate::agent::live::own_session_state`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub live: Option<crate::agent::live::LiveState>,
    /// Milliseconds since the terminal last printed anything (the agent, or a program started
    /// there); absent from an older host. The build output of an own session's worktree goes
    /// only after a long silence ([`crate::hygiene::idle_build`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub silent_ms: Option<u64>,
}

impl HostInfo {
    /// `Some(code)` once the worker ended.
    #[must_use]
    pub const fn exit(&self) -> Option<Option<u32>> {
        if self.exited { Some(self.code) } else { None }
    }
}

/// What the dispatcher hands a new host on its standard input (never on the command line or
/// on disk: the environment carries the worker's capability).
#[derive(Clone, Serialize, Deserialize)]
pub struct HostSpec {
    pub program: String,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    pub env: Vec<(String, String)>,
    pub clean_env: bool,
    /// The agent of an own session, including when its executable has a custom name.
    #[serde(default)]
    pub agent: Option<AgentKind>,
    /// Log folder and run ID of the worker's transcript.
    #[serde(default)]
    pub transcript: Option<(PathBuf, String)>,
    pub socket: PathBuf,
    pub runs_dir: PathBuf,
    pub host_id: String,
    #[serde(default = "orphan_default")]
    pub orphan_secs: u64,
    /// A Windows satellite owns this host for the lifetime of its service process.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub supervisor_pid: Option<u32>,
}

impl std::fmt::Debug for HostSpec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HostSpec")
            .field("program", &self.program)
            .field("cwd", &self.cwd)
            .field("host_id", &self.host_id)
            .finish_non_exhaustive()
    }
}

const fn orphan_default() -> u64 {
    ORPHAN_SECS
}

/// The host's first and only line on its standard output: started, or why not.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostInfoLine {
    pub ok: bool,
    #[serde(default)]
    pub pid: Option<u32>,
    #[serde(default)]
    pub agent_pid: Option<u32>,
    #[serde(default)]
    pub error: Option<String>,
}

#[cfg(test)]
mod tests {
    #[cfg(not(windows))]
    #[test]
    fn long_account_name_gets_a_short_durable_socket_dir() {
        let home = tempfile::Builder::new()
            .prefix("h")
            .tempdir_in("/tmp")
            .expect("tmp");
        let runs = Path::new(
            "/Users/abcdefghijklmnopqrst/Library/Application Support/de.gitoodo.app/state/own-sessions",
        );
        assert!(runs.join("w-0123456789ab.sock").as_os_str().len() > super::MAX_SOCKET_PATH);
        let dir = super::short_socket_dir(runs, Some(home.path().to_path_buf())).expect("dir");
        assert!(dir.starts_with(home.path()));
        assert_eq!(
            dir,
            super::short_socket_dir(runs, Some(home.path().to_path_buf())).unwrap()
        );
        assert!(dir.is_dir());
        assert!(dir.join("w-0123456789ab.sock").as_os_str().len() <= super::MAX_SOCKET_PATH);
    }

    use super::*;

    fn record(id: &str, started_at: i64) -> RunRecord {
        RunRecord {
            model_choice: None,
            version: RECORD_VERSION,
            host_id: id.to_owned(),
            socket: PathBuf::from("/s"),
            key: "acc/o/r#7".into(),
            account_id: "acc".into(),
            repo: "o/r".into(),
            number: 7,
            kind: IssueKind::Issue,
            worktree: PathBuf::from("/w/7"),
            branch: "gitoodo/7-x".into(),
            lease_id: "l".into(),
            worker: "w1".into(),
            agent: AgentKind::ClaudeCode,
            run_id: "r".into(),
            run_started_ms: 1,
            restarts: 0,
            started_at,
            session: Some("0f8e4a1c-2b3d-4e5f-8a9b-0c1d2e3f4a5b".into()),
            capability_digest: capability_digest("secret"),
            program: "claude".into(),
            args: vec!["brief".into()],
            cwd: PathBuf::from("/w/7"),
            clean_env: true,
            host_pid: Some(10),
            agent_pid: Some(11),
            disk_paused: false,
            nudged: false,
            turn_ended: false,
            limited: false,
            typed_at: None,
        }
    }

    #[test]
    fn host_ids_are_short_and_safe_file_names() {
        let id = new_host_id().unwrap();
        assert!(is_host_id(&id), "{id}");
        assert!(!is_host_id("w-../../etc"));
        assert!(!is_host_id("x-0123456789ab"));
    }

    #[test]
    fn run_files_round_trip_without_the_capability() {
        let dir = tempfile::tempdir().unwrap();
        let mut a = record("w-00000000000a", 20);
        a.model_choice = Some(
            serde_json::from_value(serde_json::json!({
                "model": "sonnet", "rule": {"kind": "table", "properties": ["size_s"]}
            }))
            .unwrap(),
        );
        let b = record("w-00000000000b", 10);
        a.save(dir.path()).unwrap();
        b.save(dir.path()).unwrap();
        std::fs::write(dir.path().join("w-00000000000c.json"), "{").unwrap();
        std::fs::write(dir.path().join("other.json"), "{}").unwrap();
        let (all, bad) = RunRecord::load_all(dir.path());
        assert_eq!(all, [b.clone(), a.clone()]);
        assert_eq!(bad, ["w-00000000000c"]);
        let text = std::fs::read_to_string(dir.path().join("w-00000000000a.json")).unwrap();
        assert!(!text.contains("secret"), "{text}");
        assert_eq!(a.capability_digest, capability_digest("secret"));
        std::fs::write(exit_file(dir.path(), &a.host_id), "3\n").unwrap();
        assert_eq!(read_exit(dir.path(), &a.host_id), Some(Some(3)));
        assert_eq!(read_exit(dir.path(), &b.host_id), None);
        RunRecord::remove(dir.path(), &a.host_id);
        assert_eq!(RunRecord::load_all(dir.path()).0, std::slice::from_ref(&b));
        assert_eq!(read_exit(dir.path(), &a.host_id), None);
        // A code written after the run file went is swept, one with its run file kept.
        write_exit(dir.path(), &a.host_id, Some(1)).unwrap();
        write_exit(dir.path(), &b.host_id, Some(2)).unwrap();
        let _ = RunRecord::load_all(dir.path());
        assert_eq!(read_exit(dir.path(), &a.host_id), None);
        assert_eq!(read_exit(dir.path(), &b.host_id), Some(Some(2)));
    }

    /// Re-attach to a live worker, and to one that finished during the update (its end is then
    /// handled as usual); resume when the host is gone; never a second worker.
    #[test]
    fn decisions_after_a_restart() {
        let s = Some("sess");
        assert_eq!(
            decide(Probe::Running, true, false, true, s),
            Decision::Reattach
        );
        assert_eq!(
            decide(Probe::Exited(Some(0)), true, false, true, s),
            Decision::Reattach
        );
        assert_eq!(
            decide(Probe::Gone, true, false, true, s),
            Decision::Resume {
                session: "sess".into()
            }
        );
        assert_eq!(
            decide(Probe::Gone, true, false, true, None),
            Decision::Fresh
        );
        assert_eq!(
            decide(Probe::Gone, true, false, false, s),
            Decision::Drop(DropReason::WorktreeGone)
        );
        assert_eq!(
            decide(Probe::Gone, true, true, true, s),
            Decision::Drop(DropReason::SessionGone)
        );
        for probe in [Probe::Running, Probe::Exited(None), Probe::Gone] {
            assert_eq!(
                decide(probe, false, false, true, s),
                Decision::Drop(DropReason::Held)
            );
        }
    }

    #[test]
    fn host_messages_are_tagged_json() {
        assert_eq!(
            serde_json::to_string(&HostRequest::Attach).unwrap(),
            r#"{"op":"attach"}"#
        );
        let info: HostInfo =
            serde_json::from_str(r#"{"version":"1","pid":3,"exited":true}"#).unwrap();
        assert_eq!(info.exit(), Some(None));
        let info: HostInfo = serde_json::from_str(r#"{"version":"1","pid":3}"#).unwrap();
        assert_eq!(info.exit(), None);
    }

    #[test]
    fn legacy_run_files_load_as_issues_and_pull_records_preserve_kind() {
        let dir = tempfile::tempdir().unwrap();
        let mut issue_rec = record("w-000000000001", 10);
        // Strip `kind` as an older build wrote it.
        let mut legacy = serde_json::to_value(&issue_rec).unwrap();
        legacy.as_object_mut().unwrap().remove("kind");
        std::fs::write(
            dir.path().join("w-000000000001.json"),
            serde_json::to_vec(&legacy).unwrap(),
        )
        .unwrap();
        issue_rec.host_id = "w-000000000002".into();
        issue_rec.key = "gl/org/sub/proj!9".into();
        issue_rec.account_id = "gl".into();
        issue_rec.repo = "org/sub/proj".into();
        issue_rec.number = 9;
        issue_rec.kind = IssueKind::Pull;
        issue_rec.started_at = 20;
        issue_rec.save(dir.path()).unwrap();

        let (all, bad) = RunRecord::load_all(dir.path());
        assert!(bad.is_empty());
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].kind, IssueKind::Issue);
        assert_eq!(all[0].work_item(), WorkItem::Issue(7));
        assert_eq!(all[1].kind, IssueKind::Pull);
        assert_eq!(all[1].work_item(), WorkItem::Pull(9));
    }
}
