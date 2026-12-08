//! The user's own sessions per repository (#991): a coding agent the person starts by hand in a
//! repository and drives in the app, beside the autopilot's workers but never one of them.
//!
//! Each session runs under its own `gitoodo worker-host` (the host the dispatcher's workers use,
//! #965), started by the app and detached from it, so it survives page changes, a restart and an
//! update of the app. The dispatcher never learns about it: the session has no issue lease, no
//! run file in the dispatcher's `runs/` folder and no slot among the workers at once, and nothing
//! of the dispatcher stops, restarts or resumes it. Its record lives in
//! `<state>/own-sessions/<id>.json` ([`OwnSession`]) and holds no secret; the host serves the
//! terminal on `<id>.sock` beside it (on Windows a per-user named pipe). A copy of each record
//! stays in the mirror folder beside it ([`mirror_dir`], #2582), so a host whose record was
//! deleted by hand is found again ([`orphans`]); the record keeps the host's process ids, so a
//! host whose socket went too is still told apart from an ended one ([`OwnSession::host_runs`]).
//!
//! The host's orphan timer is off ([`NEVER_ORPHAN`]): only the person ends the session, by
//! closing it in the app or by ending the agent. Documented in `docs/agent-session.md`.

use crate::agent::AgentKind;
use crate::agent_session::Workspace;
use crate::hygiene::sessions;
use crate::orchestration::dispatch::handover;
use crate::store::fsutil::write_atomic;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Folder of the session records below the state folder.
pub const DIR: &str = "own-sessions";
/// Version of the record; a newer one is left alone.
pub const RECORD_VERSION: u32 = 1;
/// The terminal key of an own session in the app (`own:<id>`); worker keys never start so.
pub const KEY_PREFIX: &str = "own:";
/// The host never ends an own session for want of a viewer: only the person ends it.
pub const NEVER_ORPHAN: u64 = u64::MAX;

/// Folder of the session records below `state_dir`.
#[must_use]
pub fn dir(state_dir: &Path) -> PathBuf {
    state_dir.join(DIR)
}

/// The terminal key of session `id`.
#[must_use]
pub fn key(id: &str) -> String {
    format!("{KEY_PREFIX}{id}")
}

/// The session id of a terminal key, `None` for a worker key or a malformed one.
#[must_use]
pub fn id_of_key(key: &str) -> Option<&str> {
    key.strip_prefix(KEY_PREFIX)
        .filter(|id| handover::is_host_id(id))
}

/// One own session as the app recorded it at its start.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnSession {
    pub version: u32,
    /// The host id (`w-` and 12 hex digits): names the record and the socket.
    pub id: String,
    pub account: String,
    /// `owner/name`.
    pub repo: String,
    /// `None` for a leftover worktree found without its record (a crash, an earlier version).
    pub agent: Option<AgentKind>,
    pub workspace: Workspace,
    /// The folder the agent works in.
    pub cwd: PathBuf,
    /// The repository's working copy (the worktree's base, or `cwd` itself).
    pub copy: PathBuf,
    /// The new branch of a worktree session.
    #[serde(default)]
    pub branch: Option<String>,
    /// The issue the session was opened for.
    #[serde(default)]
    pub issue: Option<u64>,
    /// Start time, epoch milliseconds.
    pub started_at: i64,
    pub socket: PathBuf,
    /// The agent is gone and its worktree stays because it holds work: the app offers the
    /// cleanup choices (`crate::hygiene::sessions`).
    #[serde(default)]
    pub kept: bool,
    /// A plain shell instead of an agent (a release session in the terminal, #1146).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub terminal: bool,
    /// The release the session was opened for (#1146).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release: Option<crate::orchestration::release_run::session::ReleaseRef>,
    /// The process id of the session's host, as it said at its start (#2582).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host_pid: Option<u32>,
    /// The start time of the host ([`Process::started`]): with it an id the system gave to
    /// another process meanwhile does not count as the host.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host_started: Option<String>,
    /// The process id of the agent (or shell) the host runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_pid: Option<u32>,
    /// The start time of the agent ([`Process::started`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_started: Option<String>,
}

/// The folder of the record copies beside `dir` (`own-sessions.mirror`): they outlive a records
/// folder deleted by hand, while the hosts of its sessions run on.
#[must_use]
pub fn mirror_dir(dir: &Path) -> PathBuf {
    let name = dir
        .file_name()
        .map_or_else(|| DIR.to_owned(), |n| n.to_string_lossy().into_owned());
    dir.with_file_name(format!("{name}.mirror"))
}

/// The mirror copies in `dir`'s mirror folder whose record is missing in `dir`, oldest first:
/// sessions whose host may still run without the app knowing them. Ended ones are for the
/// caller to drop ([`OwnSession::forget_mirror`]).
#[must_use]
pub fn orphans(dir: &Path) -> Vec<OwnSession> {
    let mirror = mirror_dir(dir);
    if !mirror.is_dir() {
        return Vec::new();
    }
    OwnSession::load_all(&mirror)
        .into_iter()
        .filter(|s| !record_file(dir, &s.id).exists())
        .collect()
}

/// A running process as `ps` tells it (Unix).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Process {
    /// The parent's process id.
    pub ppid: u32,
    /// The start time, as `ps` prints it (`Mon Nov 30 14:18:31 2026`): with the id it names one
    /// process, as an id the system gives again later starts at another time.
    pub started: String,
    /// The command line.
    pub args: String,
}

/// The running process `pid`, `None` when there is none or it cannot be told (Windows).
#[must_use]
pub fn process(pid: u32) -> Option<Process> {
    #[cfg(unix)]
    {
        let out = std::process::Command::new("ps")
            .args(["-o", "ppid=,lstart=,args=", "-p", &pid.to_string()])
            .env("LC_ALL", "C")
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .output()
            .ok()?;
        parse_process(&String::from_utf8_lossy(&out.stdout))
    }
    #[cfg(not(unix))]
    {
        let _ = pid;
        None
    }
}

/// One line of `ps -o ppid=,lstart=,args=`: the parent, five words of start time, the command.
#[cfg(any(unix, test))]
fn parse_process(line: &str) -> Option<Process> {
    let mut words = line.split_whitespace();
    let ppid = words.next()?.parse().ok()?;
    let started: Vec<&str> = words.by_ref().take(5).collect();
    if started.len() < 5 {
        return None;
    }
    Some(Process {
        ppid,
        started: started.join(" "),
        args: words.collect::<Vec<_>>().join(" "),
    })
}

/// Whether a `ps` command line is a worker host's (`… worker-host` or `… worker-host --io …`).
fn is_host_command(line: &str) -> bool {
    line.split_whitespace().any(|word| word == "worker-host")
}

/// Ends the host of `session` and its agent without its socket (#2582): on macOS by removing
/// its launchd job (its label names the session), which ends the job's whole group; else by
/// asking the agent and the host to end (`SIGTERM`). Only processes that are still this
/// session's are touched: the host under its recorded id and start time, the agent under its
/// recorded id and start time as the host's child ([`OwnSession::host_runs`],
/// [`OwnSession::agent_runs`]). An id the system gave to another process meanwhile is left
/// alone.
pub fn stop_host(session: &OwnSession) {
    let Some(host) = session.host_pid.filter(|_| session.host_runs()) else {
        return;
    };
    #[cfg(target_os = "macos")]
    {
        let label = crate::worker_host_client::job_label(&session.id);
        let _ = std::process::Command::new("/bin/launchctl")
            .args(["remove", &label])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }
    #[cfg(unix)]
    {
        use nix::sys::signal::{Signal, kill};
        use nix::unistd::Pid;
        if session.agent_runs()
            && let Some(agent) = session.agent_pid.and_then(|p| i32::try_from(p).ok())
        {
            // The agent's own process group first (the host starts it as a session leader).
            let _ = kill(Pid::from_raw(-agent), Signal::SIGTERM);
            let _ = kill(Pid::from_raw(agent), Signal::SIGTERM);
        }
        if session.host_runs()
            && let Ok(host) = i32::try_from(host)
        {
            let _ = kill(Pid::from_raw(host), Signal::SIGTERM);
        }
    }
    #[cfg(not(unix))]
    {
        let _ = host;
    }
}

fn record_file(dir: &Path, id: &str) -> PathBuf {
    dir.join(format!("{id}.json"))
}

fn build_file(dir: &Path, id: &str) -> PathBuf {
    dir.join(format!("{id}.build.json"))
}

/// The build output Gitoodo removed from a session's worktree while it sat idle
/// (`crate::hygiene::idle_build`): the session's tile says so until it is closed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildCleared {
    /// Bytes removed, all removals together.
    pub bytes: u64,
    /// The last removal, epoch seconds.
    pub at: i64,
}

/// Adds a removal of `bytes` at `at` to what session `id` was told.
///
/// # Errors
/// The note cannot be written.
pub fn note_build_cleared(dir: &Path, id: &str, bytes: u64, at: i64) -> std::io::Result<()> {
    if !handover::is_host_id(id) {
        return Ok(());
    }
    let mut note = build_cleared(dir, id).unwrap_or_default();
    note.bytes = note.bytes.saturating_add(bytes);
    note.at = at;
    let text = serde_json::to_vec(&note).map_err(std::io::Error::other)?;
    write_atomic(&build_file(dir, id), &text).map_err(std::io::Error::other)
}

/// What Gitoodo removed from session `id`'s idle worktree, if anything.
#[must_use]
pub fn build_cleared(dir: &Path, id: &str) -> Option<BuildCleared> {
    if !handover::is_host_id(id) {
        return None;
    }
    let bytes = std::fs::read(build_file(dir, id)).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// The folder of the files session `id` gets besides its environment (the issues and notes of
/// a release session); it goes with the record.
#[must_use]
pub fn files_dir(dir: &Path, id: &str) -> PathBuf {
    dir.join(format!("{id}.files"))
}

/// Writes `files` (environment variable, file name, content) owner-only into the files folder
/// of session `id` and returns each variable with its file's path.
///
/// # Errors
/// The folder or a file cannot be written.
pub fn write_files(
    dir: &Path,
    id: &str,
    files: &[(&str, &str, Vec<u8>)],
) -> std::io::Result<Vec<(String, String)>> {
    if !handover::is_host_id(id) {
        return Err(std::io::Error::other("not a session id"));
    }
    if files.is_empty() {
        return Ok(Vec::new());
    }
    let folder = files_dir(dir, id);
    ensure_dir(&folder)?;
    let mut out = Vec::new();
    for (name, file, content) in files {
        if file.contains(['/', '\\']) || file.starts_with('.') {
            return Err(std::io::Error::other("not a plain file name"));
        }
        let path = folder.join(file);
        write_atomic(&path, content).map_err(std::io::Error::other)?;
        out.push(((*name).to_owned(), path.to_string_lossy().into_owned()));
    }
    Ok(out)
}

impl OwnSession {
    /// Whether this session's host still runs without its socket being asked: a
    /// `gitoodo worker-host` under the recorded id that started at the recorded time. `false`
    /// for a record without both (an older record) and where it cannot be told (Windows: a
    /// host's named pipe does not go with the records folder, it answers there).
    #[must_use]
    pub fn host_runs(&self) -> bool {
        let (Some(pid), Some(started)) = (self.host_pid, self.host_started.as_deref()) else {
            return false;
        };
        process(pid).is_some_and(|p| p.started == started && is_host_command(&p.args))
    }

    /// Whether this session's agent still runs: the process under the recorded id that started
    /// at the recorded time, a child of the session's host.
    #[must_use]
    pub fn agent_runs(&self) -> bool {
        let (Some(pid), Some(started), Some(host)) =
            (self.agent_pid, self.agent_started.as_deref(), self.host_pid)
        else {
            return false;
        };
        process(pid).is_some_and(|p| p.started == started && p.ppid == host)
    }

    /// Writes the record atomically, owner-only like every state file.
    ///
    /// # Errors
    /// The folder or file cannot be written.
    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        ensure_dir(dir)?;
        let bytes = serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?;
        write_atomic(&record_file(dir, &self.id), &bytes).map_err(std::io::Error::other)?;
        // The copy is a fallback: a record without one is still a record.
        let mirror = mirror_dir(dir);
        if ensure_dir(&mirror).is_ok() {
            let _ = write_atomic(&record_file(&mirror, &self.id), &bytes);
        }
        Ok(())
    }

    /// Drops the mirror copy of session `id` (its host is gone and no record names it).
    pub fn forget_mirror(dir: &Path, id: &str) {
        if handover::is_host_id(id) {
            let _ = std::fs::remove_file(record_file(&mirror_dir(dir), id));
        }
    }

    /// Removes the record, its mirror copy, the host's exit file and a socket file a host left.
    pub fn remove(dir: &Path, id: &str) {
        if !handover::is_host_id(id) {
            return;
        }
        let _ = std::fs::remove_file(record_file(dir, id));
        Self::forget_mirror(dir, id);
        let _ = std::fs::remove_file(build_file(dir, id));
        let _ = std::fs::remove_file(handover::exit_file(dir, id));
        let _ = std::fs::remove_dir_all(files_dir(dir, id));
        #[cfg(unix)]
        {
            let _ = std::fs::remove_file(handover::host_socket(dir, id));
        }
    }

    /// The record of session `id`.
    #[must_use]
    pub fn load(dir: &Path, id: &str) -> Option<Self> {
        if !handover::is_host_id(id) {
            return None;
        }
        let bytes = std::fs::read(record_file(dir, id)).ok()?;
        serde_json::from_slice::<Self>(&bytes)
            .ok()
            .filter(|r| r.version == RECORD_VERSION && r.id == id)
    }

    /// Every readable record in `dir`, oldest first; unreadable ones are removed.
    #[must_use]
    pub fn load_all(dir: &Path) -> Vec<Self> {
        let mut found = Vec::new();
        let Ok(entries) = std::fs::read_dir(dir) else {
            return found;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(id) = name.to_str().and_then(|n| n.strip_suffix(".json")) else {
                continue;
            };
            if !handover::is_host_id(id) {
                continue;
            }
            let read = std::fs::read(entry.path())
                .ok()
                .and_then(|b| serde_json::from_slice::<Self>(&b).ok());
            match read {
                Some(r) if r.version == RECORD_VERSION && r.id == id => found.push(r),
                Some(r) if r.version > RECORD_VERSION => {}
                _ => Self::remove(dir, id),
            }
        }
        found.sort_by(|a, b| a.started_at.cmp(&b.started_at).then(a.id.cmp(&b.id)));
        found
    }

    /// Whether the session belongs to `account`/`repo`.
    #[must_use]
    pub fn is_of(&self, account: &str, repo: &str) -> bool {
        self.account == account && self.repo == repo
    }
}

/// Moves the sessions of `account` in the repository renamed on the forge from `from` to `to`
/// (#2527): their records name `to` from now on, so they show under the repository's new name,
/// running or kept, and their host goes on untouched. Folders moved for the rename (`moves`, old
/// and new path) are followed too, so a kept session finds its worktree again. Returns the ids of
/// the records that changed; one that cannot be written is left as it was.
#[must_use]
pub fn follow_rename(
    dir: &Path,
    account: &str,
    (from, to): (&str, &str),
    moves: &[(PathBuf, PathBuf)],
) -> Vec<String> {
    let mut changed = Vec::new();
    for mut session in OwnSession::load_all(dir) {
        if session.account != account {
            continue;
        }
        let before = session.clone();
        if session.repo.eq_ignore_ascii_case(from) {
            session.repo = to.to_owned();
        }
        if session.repo == to {
            session.cwd = crate::repo_rename_local::moved(&session.cwd, moves);
            session.copy = crate::repo_rename_local::moved(&session.copy, moves);
        }
        if session != before && session.save(dir).is_ok() {
            changed.push(session.id);
        }
    }
    changed
}

/// Whether `session` works in one of `folders` (folders a rename waits for).
#[must_use]
pub fn works_in(session: &OwnSession, folders: &[PathBuf]) -> bool {
    folders.iter().any(|folder| session.cwd.starts_with(folder))
}

/// The issues a person works on by hand right now, as `<account>/<owner/repo>#n`: every record of
/// a "Solve with an agent" session ([`Workspace::Issue`]) in `dir`. The dispatcher's hygiene
/// leaves their worktrees alone while the record exists (the session runs, or ended and its tile
/// is still open), so nothing backs up or removes the folder under the person's agent.
#[must_use]
pub fn manual_issues(dir: &Path) -> std::collections::BTreeSet<String> {
    OwnSession::load_all(dir)
        .into_iter()
        .filter(|s| s.workspace == Workspace::Issue)
        .filter_map(|s| s.issue.map(|n| format!("{}/{}#{n}", s.account, s.repo)))
        .collect()
}

/// Creates `dir` readable only by the user (the sockets of the hosts live in it).
///
/// # Errors
/// The folder cannot be created.
pub fn ensure_dir(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

/// Whether closing `session` would leave work behind that the person may not want to lose
/// (blocking: runs `git`, no network): changed or new files in its folder, and for a worktree
/// also commits that no remote branch has. A folder git cannot read counts as having changes,
/// so the app asks rather than guesses.
#[must_use]
pub fn has_unsaved_work(session: &OwnSession) -> bool {
    use crate::orchestration::dispatch::worktree;
    match session.workspace {
        Workspace::Worktree => !worktree::untouched(&session.cwd).unwrap_or(false),
        // The issue's worktree stays when the session closes: the next worker goes on there.
        Workspace::Issue => false,
        Workspace::LocalCopy => {
            let out = std::process::Command::new("git")
                .arg("-C")
                .arg(&session.cwd)
                .args(["status", "--porcelain"])
                .env("GIT_TERMINAL_PROMPT", "0")
                .stdin(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .output();
            match out {
                Ok(o) if o.status.success() => !o.stdout.iter().all(u8::is_ascii_whitespace),
                _ => true,
            }
        }
    }
}

/// Credential-like variable names (upper case) an own session never inherits.
fn looks_like_credential(upper: &str) -> bool {
    crate::agent_session::launch::EXACT_CREDENTIAL_NAMES.contains(&upper)
        || upper.ends_with("_API_KEY")
        || upper.contains("_API_KEY_")
        || upper.contains("TOKEN")
        || upper.ends_with("_SECRET")
        || upper.ends_with("_PASSWORD")
        || upper.contains("CREDENTIALS")
}

/// The environment of an own session: the user's own (the person drives the agent as in a
/// terminal of their own: editor, SSH agent, proxy), minus every credential-like variable, the
/// markers a running agent leaves for its children and Gitoodo's own variables, with `path` as
/// `PATH` (the agent's folder first, so helpers installed beside it are found). Not UTF-8 names
/// or values are left out.
#[must_use]
pub fn session_env<I>(vars: I, path: Option<String>) -> Vec<(String, String)>
where
    I: IntoIterator<Item = (std::ffi::OsString, std::ffi::OsString)>,
{
    let mut env: Vec<(String, String)> = vars
        .into_iter()
        .filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?)))
        .filter(|(name, _)| {
            let upper = name.to_ascii_uppercase();
            !looks_like_credential(&upper)
                && !upper.starts_with("GITOODO_")
                && !crate::agent_session::launch::SESSION_MARKERS.contains(&name.as_str())
                && !(path.is_some() && upper == "PATH")
        })
        .collect();
    if let Some(path) = path {
        env.push(("PATH".to_owned(), path));
    }
    env.sort();
    env
}

/// `PATH` for an own session running `program`: its folder, then `dirs` (the folders agents are
/// searched in), each once.
#[must_use]
pub fn session_path(program: &Path, dirs: &[PathBuf]) -> Option<String> {
    crate::agent::detect::launch_path(program, dirs)
}

/// The base of this session from local Git. Older sessions used the local default branch.
#[must_use]
pub fn comparison_base(session: &OwnSession) -> Option<String> {
    sessions::recorded_base(&session.copy, session.branch.as_deref())
        .or_else(|| crate::agent_session::default_branch(&session.copy))
}

/// The worktree of `session` with fresh facts (blocking: runs `git`, no network), also when its
/// agent switched it to another branch ([`sessions::find_own`]). A folder git no longer knows as
/// a worktree but that still exists comes back as a leftover with its branch's facts when its
/// link is gone ([`sessions::leftover`]), else with unknown facts, so it counts as work; `None` when it is gone altogether or the session works in the working copy.
#[must_use]
pub fn worktree_of(session: &OwnSession, root: &Path) -> Option<sessions::SessionTree> {
    if session.workspace != Workspace::Worktree {
        return None;
    }
    let base = comparison_base(session).unwrap_or_default();
    let place = sessions::Place { root, base: &base };
    if let Some(tree) = sessions::find_own(
        &session.copy,
        &session.cwd,
        session.branch.as_deref(),
        &place,
    )
    .or_else(|| {
        sessions::leftover(
            &session.copy,
            &session.cwd,
            session.branch.as_deref(),
            &place,
        )
    }) {
        return Some(tree);
    }
    session.cwd.exists().then(|| sessions::SessionTree {
        checkout: session.copy.clone(),
        path: session.cwd.clone(),
        branch: session.branch.clone(),
        missing: false,
        facts: crate::hygiene::scan::Facts::default(),
        switched: false,
        leftover: false,
    })
}

/// Cleans up the worktree of `session` once its agent is gone (blocking): removed with its local
/// branch when that loses nothing, else kept ([`sessions::settle`]). A session in the working
/// copy and a worktree that is gone already count as removed: there is nothing left to clean.
///
/// # Errors
/// The folder is no session worktree (left alone), or git fails.
pub fn settle_worktree(session: &OwnSession, root: &Path) -> Result<sessions::Settled, String> {
    match worktree_of(session, root) {
        Some(tree) => sessions::settle(&tree, root, false),
        None => Ok(sessions::Settled::Removed),
    }
}

/// A record for a leftover session worktree the startup pass found without one (a crash, an
/// earlier version): it shows in the repository's work area with the cleanup choices.
#[must_use]
pub fn leftover_record(
    id: &str,
    account: &str,
    repo: &str,
    tree: &sessions::SessionTree,
    dir: &Path,
    now_ms: i64,
) -> OwnSession {
    let started_at = std::fs::metadata(&tree.path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .and_then(|d| i64::try_from(d.as_millis()).ok())
        .unwrap_or(now_ms);
    OwnSession {
        version: RECORD_VERSION,
        id: id.to_owned(),
        account: account.to_owned(),
        repo: repo.to_owned(),
        agent: None,
        workspace: Workspace::Worktree,
        cwd: tree.path.clone(),
        copy: tree.checkout.clone(),
        branch: tree.branch.clone(),
        issue: None,
        started_at,
        socket: handover::host_socket(dir, id),
        kept: true,
        terminal: false,
        release: None,
        host_pid: None,
        host_started: None,
        agent_pid: None,
        agent_started: None,
    }
}

/// The longest command a plain terminal gets typed into its prompt, in characters.
pub const MAX_PREFILL_CHARS: usize = 1000;

/// What a plain terminal (#1645) gets typed into its prompt from a question's option: `command`
/// on one line, without any control character, so it is never sent by itself (no line break, no
/// carriage return, no escape sequence); tabs become spaces. `None` when nothing is left or the
/// command is longer than [`MAX_PREFILL_CHARS`] (it is offered whole or not at all).
#[must_use]
pub fn prefill_text(command: &str) -> Option<String> {
    let text: String = command
        .chars()
        .map(|c| if c == '\t' { ' ' } else { c })
        .filter(|c| !c.is_control())
        .collect();
    let text = text.trim();
    (!text.is_empty() && text.chars().count() <= MAX_PREFILL_CHARS).then(|| text.to_owned())
}

/// The line a plain terminal (#1645) prints first: which repository, which folder and branch.
/// Free of control characters, so a branch name cannot move the cursor.
#[must_use]
pub fn terminal_banner(repo: &str, folder: &Path, branch: Option<&str>) -> String {
    let at = match branch {
        Some(branch) => format!(" on branch {branch}"),
        None => String::new(),
    };
    format!(
        "Gitoodo terminal: {repo} in {}{at}. No tokens are in this environment.",
        folder.display()
    )
    .chars()
    .filter(|c| !c.is_control())
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsString;
    #[cfg(unix)]
    use std::os::unix::process::ExitStatusExt;

    fn record(dir: &Path, id: &str, repo: &str, at: i64) -> OwnSession {
        OwnSession {
            version: RECORD_VERSION,
            id: id.into(),
            account: "a".into(),
            repo: repo.into(),
            agent: Some(AgentKind::Codex),
            workspace: Workspace::LocalCopy,
            cwd: dir.to_path_buf(),
            copy: dir.to_path_buf(),
            branch: None,
            issue: None,
            started_at: at,
            socket: handover::host_socket(dir, id),
            kept: false,
            terminal: false,
            release: None,
            host_pid: None,
            host_started: None,
            agent_pid: None,
            agent_started: None,
        }
    }

    #[test]
    fn a_session_whose_records_folder_was_deleted_is_found_again_from_its_mirror() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join(DIR);
        let mut kept = record(tmp.path(), "w-000000000001", "o/r", 1);
        kept.host_pid = Some(41);
        kept.host_started = Some("Mon Nov 30 14:18:31 2026".into());
        kept.agent_pid = Some(42);
        kept.agent_started = Some("Mon Nov 30 14:18:32 2026".into());
        kept.save(&dir).unwrap();
        record(tmp.path(), "w-000000000002", "o/r", 2)
            .save(&dir)
            .unwrap();
        assert_eq!(mirror_dir(&dir), tmp.path().join("own-sessions.mirror"));
        assert!(orphans(&dir).is_empty(), "every record is still there");

        // The person deletes the records folder; the hosts run on.
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(OwnSession::load_all(&dir).is_empty());
        let found = orphans(&dir);
        assert_eq!(
            found.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(),
            ["w-000000000001", "w-000000000002"]
        );
        assert_eq!(found[0], kept, "the copy keeps the host's process ids");

        // Restored, the session is no orphan any more.
        found[0].save(&dir).unwrap();
        assert_eq!(
            orphans(&dir)
                .iter()
                .map(|s| s.id.as_str())
                .collect::<Vec<_>>(),
            ["w-000000000002"]
        );
        // A session that ended goes with its copy.
        OwnSession::forget_mirror(&dir, "w-000000000002");
        assert!(orphans(&dir).is_empty());
        OwnSession::remove(&dir, "w-000000000001");
        assert!(OwnSession::load_all(&mirror_dir(&dir)).is_empty());
    }

    #[test]
    fn a_record_without_process_ids_still_reads() {
        let tmp = tempfile::tempdir().unwrap();
        let mut old = serde_json::to_value(record(tmp.path(), "w-000000000003", "o/r", 1)).unwrap();
        old.as_object_mut().unwrap().remove("host_pid");
        let read: OwnSession = serde_json::from_value(old).unwrap();
        assert_eq!(read.host_pid, None);
        assert_eq!(read.agent_pid, None);
    }

    #[test]
    fn only_a_worker_host_command_line_counts_as_a_host() {
        assert!(is_host_command(
            "/Applications/Gitoodo.app/Contents/MacOS/gitoodo worker-host\n"
        ));
        assert!(is_host_command(
            "/x/gitoodo-service worker-host --io /s/w-1.io"
        ));
        assert!(!is_host_command("/usr/bin/vim notes-worker-host.txt"));
        assert!(!is_host_command(""));
    }

    #[test]
    fn a_ps_line_gives_parent_start_time_and_command() {
        assert_eq!(
            parse_process("  812 Mon Nov 30 14:18:31 2026     /x/gitoodo worker-host --io /s\n"),
            Some(Process {
                ppid: 812,
                started: "Mon Nov 30 14:18:31 2026".into(),
                args: "/x/gitoodo worker-host --io /s".into(),
            })
        );
        assert_eq!(parse_process(""), None);
        assert_eq!(parse_process("812 Mon Nov 30"), None);
    }

    /// A stand-in for a host: a process whose command line names `worker-host`.
    #[cfg(unix)]
    fn fake_host() -> std::process::Child {
        std::process::Command::new("/bin/sh")
            .args(["-c", "sleep 60; :", "worker-host"])
            .spawn()
            .unwrap()
    }

    /// #2582 review: an id the system gave again (another start time) or another program's
    /// process is never taken for the session's host or agent, so closing or reconnecting the
    /// session never signals it.
    #[cfg(unix)]
    #[test]
    fn only_the_recorded_host_and_agent_count_and_others_are_left_alone() {
        let tmp = tempfile::tempdir().unwrap();
        let mut host = fake_host();
        let mut other = std::process::Command::new("/bin/sleep")
            .arg("60")
            .spawn()
            .unwrap();
        let mut session = record(tmp.path(), "w-000000000004", "o/r", 1);
        assert!(!session.host_runs(), "a record without ids has no host");

        // A worker host of somebody else under the recorded id: another start time.
        session.host_pid = Some(host.id());
        session.host_started = Some("Thu Jan  1 00:00:00 1970".into());
        assert!(!session.host_runs());
        stop_host(&session);
        // This test process is no host either, whatever its start time.
        let me = process(std::process::id()).unwrap();
        let mut not_host = session.clone();
        not_host.host_pid = Some(std::process::id());
        not_host.host_started = Some(me.started);
        assert!(!not_host.host_runs());

        // The recorded host, but under the agent's id runs a program that is not its child.
        session.host_started = Some(process(host.id()).unwrap().started);
        assert!(session.host_runs());
        session.agent_pid = Some(other.id());
        session.agent_started = Some(process(other.id()).unwrap().started);
        assert!(!session.agent_runs(), "not the host's child");
        stop_host(&session);
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert!(
            other.try_wait().unwrap().is_none(),
            "the foreign process was not signalled"
        );
        assert!(host.wait().unwrap().signal().is_some(), "the host ended");
        let _ = other.kill();
        let _ = other.wait();
    }

    #[test]
    fn a_build_clearing_note_adds_up_and_goes_with_the_record() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let id = "w-0123456789ab";
        record(dir, id, "o/r", 1).save(dir).unwrap();
        assert_eq!(build_cleared(dir, id), None);
        note_build_cleared(dir, id, 100, 10).unwrap();
        note_build_cleared(dir, id, 50, 20).unwrap();
        assert_eq!(
            build_cleared(dir, id),
            Some(BuildCleared { bytes: 150, at: 20 })
        );
        // The note is no record of its own.
        assert_eq!(OwnSession::load_all(dir).len(), 1);
        OwnSession::remove(dir, id);
        assert_eq!(build_cleared(dir, id), None);
        // A malformed id writes nothing.
        note_build_cleared(dir, "../x", 1, 1).unwrap();
        assert!(!dir.join("../x.build.json").exists());
    }

    #[test]
    fn keys_of_own_sessions_never_look_like_worker_keys() {
        let id = handover::new_host_id().unwrap();
        assert_eq!(id_of_key(&key(&id)), Some(id.as_str()));
        assert_eq!(id_of_key("a/o/r#7"), None);
        assert_eq!(id_of_key("own:../../etc"), None);
        assert_eq!(id_of_key("automation:x"), None);
    }

    #[test]
    fn records_round_trip_oldest_first_and_broken_ones_go() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join(DIR);
        let late = record(&dir, "w-00000000000b", "o/r", 20);
        let early = record(&dir, "w-00000000000a", "o/other", 10);
        late.save(&dir).unwrap();
        early.save(&dir).unwrap();
        std::fs::write(dir.join("w-00000000000c.json"), b"not json").unwrap();
        let all = OwnSession::load_all(&dir);
        assert_eq!(all, vec![early.clone(), late.clone()]);
        assert!(!dir.join("w-00000000000c.json").exists());
        assert!(all[1].is_of("a", "o/r"));
        assert!(!all[0].is_of("a", "o/r"));
        assert_eq!(OwnSession::load(&dir, "w-00000000000b"), Some(late));
        OwnSession::remove(&dir, "w-00000000000b");
        assert_eq!(OwnSession::load(&dir, "w-00000000000b"), None);
        assert_eq!(OwnSession::load(&dir, "../w-00000000000a"), None);
    }

    #[test]
    fn sessions_follow_a_repository_rename_and_its_folders() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join(DIR);
        let mut running = record(Path::new("/w/old/1"), "w-00000000000a", "o/old", 1);
        running.copy = PathBuf::from("/src/old");
        running.save(&dir).unwrap();
        let mut kept = record(Path::new("/w/old/2"), "w-00000000000b", "o/old", 2);
        kept.kept = true;
        kept.save(&dir).unwrap();
        let other = record(Path::new("/src/other"), "w-00000000000c", "o/other", 3);
        other.save(&dir).unwrap();
        let mut elsewhere = record(Path::new("/x"), "w-00000000000d", "o/old", 4);
        elsewhere.account = "b".into();
        elsewhere.save(&dir).unwrap();

        // The forge renamed the repository; its folders wait for the running session.
        let changed = follow_rename(&dir, "a", ("o/old", "o/new"), &[]);
        assert_eq!(changed, ["w-00000000000a", "w-00000000000b"]);
        let all = OwnSession::load_all(&dir);
        assert!(all[0].is_of("a", "o/new") && all[1].is_of("a", "o/new"));
        assert_eq!(all[0].cwd, PathBuf::from("/w/old/1"));
        assert_eq!(all[0].socket, running.socket);
        assert!(all[2].is_of("a", "o/other"));
        assert!(all[3].is_of("b", "o/old"));
        assert!(works_in(&all[0], &[PathBuf::from("/w/old")]));
        assert!(!works_in(&all[2], &[PathBuf::from("/w/old")]));
        // Asked again (every listing), nothing changes.
        assert!(follow_rename(&dir, "a", ("o/old", "o/new"), &[]).is_empty());

        // The folders moved: the sessions find them under the new name.
        let moves = [
            (PathBuf::from("/w/old"), PathBuf::from("/w/new")),
            (PathBuf::from("/src/old"), PathBuf::from("/src/new")),
        ];
        let changed = follow_rename(&dir, "a", ("o/old", "o/new"), &moves);
        assert_eq!(changed, ["w-00000000000a", "w-00000000000b"]);
        let all = OwnSession::load_all(&dir);
        assert_eq!(all[0].cwd, PathBuf::from("/w/new/1"));
        assert_eq!(all[0].copy, PathBuf::from("/src/new"));
        assert_eq!(all[1].cwd, PathBuf::from("/w/new/2"));
        assert!(all[1].kept);
        assert_eq!(all[2].cwd, PathBuf::from("/src/other"));
    }

    #[test]
    fn only_solve_sessions_mark_their_issue_as_worked_by_hand() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join(DIR);
        let mut solve = record(&dir, "w-00000000000a", "o/r", 1);
        solve.workspace = Workspace::Issue;
        solve.issue = Some(7);
        solve.save(&dir).unwrap();
        // A plain session focused on an issue (#518) leaves the issue to the autopilot.
        let mut focused = record(&dir, "w-00000000000b", "o/r", 2);
        focused.issue = Some(8);
        focused.save(&dir).unwrap();
        assert_eq!(
            manual_issues(&dir).into_iter().collect::<Vec<_>>(),
            ["a/o/r#7"]
        );
        // Closing a solve session never asks: its worktree stays for the next worker.
        assert!(!has_unsaved_work(&solve));
        OwnSession::remove(&dir, "w-00000000000a");
        assert!(manual_issues(&dir).is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn the_record_folder_is_private() {
        use std::os::unix::fs::PermissionsExt as _;
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join(DIR);
        record(&dir, "w-00000000000a", "o/r", 1).save(&dir).unwrap();
        let mode = std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o700);
    }

    #[test]
    fn the_session_environment_keeps_the_users_own_but_no_credentials() {
        let vars = [
            ("HOME", "/home/u"),
            ("EDITOR", "vim"),
            ("SSH_AUTH_SOCK", "/tmp/agent"),
            ("GITHUB_TOKEN", "x"),
            ("OPENAI_API_KEY", "x"),
            ("AWS_SECRET", "x"),
            ("AWS_SECRET_ACCESS_KEY", "x"),
            ("AWS_ACCESS_KEY_ID", "x"),
            ("DB_PASSWORD", "x"),
            ("GOOGLE_APPLICATION_CREDENTIALS", "x"),
            ("CLAUDECODE", "1"),
            ("GITOODO_PARENT_PID", "1"),
            ("PATH", "/usr/bin"),
        ]
        .map(|(k, v)| (OsString::from(k), OsString::from(v)));
        let env = session_env(vars, Some("/opt/agent/bin:/usr/bin".into()));
        let names: Vec<&str> = env.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(names, ["EDITOR", "HOME", "PATH", "SSH_AUTH_SOCK"]);
        assert!(env.contains(&("PATH".into(), "/opt/agent/bin:/usr/bin".into())));
    }

    #[cfg(unix)]
    #[test]
    fn the_session_path_puts_the_agents_folder_first_once() {
        let path = session_path(
            Path::new("/opt/agent/bin/codex"),
            &[
                PathBuf::from("/usr/bin"),
                PathBuf::from("/opt/agent/bin"),
                PathBuf::from("relative"),
            ],
        );
        assert_eq!(path.as_deref(), Some("/opt/agent/bin:/usr/bin"));
    }

    #[test]
    fn unsaved_work_is_found_in_a_working_copy() {
        let tmp = tempfile::tempdir().unwrap();
        let git = |args: &[&str]| {
            assert!(
                std::process::Command::new("git")
                    .arg("-C")
                    .arg(tmp.path())
                    .args(args)
                    .output()
                    .unwrap()
                    .status
                    .success()
            );
        };
        git(&["init", "-q"]);
        let session = record(tmp.path(), "w-00000000000a", "o/r", 1);
        assert!(!has_unsaved_work(&session));
        std::fs::write(tmp.path().join("new.txt"), "x").unwrap();
        assert!(has_unsaved_work(&session));
        let gone = record(&tmp.path().join("missing"), "w-00000000000b", "o/r", 1);
        assert!(has_unsaved_work(&gone));
    }
    #[test]
    fn a_release_session_keeps_its_release_and_files_until_the_record_goes() {
        use crate::orchestration::release_run::session::ReleaseRef;
        let tmp = tempfile::tempdir().unwrap();
        let id = "w-0000000000aa";
        let mut session = record(tmp.path(), id, "o/r", 5);
        session.terminal = true;
        session.agent = None;
        session.release = Some(ReleaseRef {
            milestone: 7,
            title: "v1.4.0".into(),
        });
        session.save(tmp.path()).unwrap();
        let back = OwnSession::load(tmp.path(), id).unwrap();
        assert_eq!(back, session);
        // An earlier record without the fields still reads.
        let plain = record(tmp.path(), "w-0000000000ab", "o/r", 6);
        let json = serde_json::to_string(&plain).unwrap();
        assert!(!json.contains("terminal") && !json.contains("release"));
        let env = write_files(
            tmp.path(),
            id,
            &[(
                "GITOODO_RELEASE_ISSUES",
                "release-issues.json",
                b"[]".to_vec(),
            )],
        )
        .unwrap();
        let path = PathBuf::from(&env[0].1);
        assert_eq!(env[0].0, "GITOODO_RELEASE_ISSUES");
        assert_eq!(std::fs::read(&path).unwrap(), b"[]");
        assert!(write_files(tmp.path(), id, &[("X", "../x", Vec::new())]).is_err());
        assert!(write_files(tmp.path(), "../x", &[("X", "x", Vec::new())]).is_err());
        // The files never count as records, and they go with the record.
        assert_eq!(OwnSession::load_all(tmp.path()).len(), 1);
        OwnSession::remove(tmp.path(), id);
        assert!(!path.exists());
        assert!(!files_dir(tmp.path(), id).exists());
    }

    #[test]
    fn a_prefilled_command_is_never_sent_by_itself() {
        assert_eq!(
            prefill_text("  git status  ").as_deref(),
            Some("git status")
        );
        assert_eq!(
            prefill_text("git push\r\nrm -rf /").as_deref(),
            Some("git pushrm -rf /")
        );
        assert_eq!(prefill_text("a\tb\x1b[2J").as_deref(), Some("a b[2J"));
        assert!(prefill_text(" \n ").is_none());
        assert!(prefill_text(&"x".repeat(MAX_PREFILL_CHARS + 1)).is_none());
        assert!(prefill_text("echo ä").is_some_and(|t| !t.contains('\n') && !t.contains('\r')));
    }

    #[test]
    fn the_terminal_banner_names_the_place_without_control_characters() {
        let text = terminal_banner("o/r", Path::new("/w/r-1"), Some("gitoodo/1-x\x1b[2J"));
        assert!(
            text.contains("o/r in /w/r-1 on branch gitoodo/1-x[2J"),
            "{text}"
        );
        assert!(!text.chars().any(char::is_control));
        assert!(!terminal_banner("o/r", Path::new("/w"), None).contains("branch"));
    }
}
