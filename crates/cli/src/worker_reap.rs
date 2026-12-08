//! macOS: when a worker ends, so does everything it started (#2779). macOS has no process
//! container a helper cannot leave: `setsid`, a daemon mode or `nohup` takes it out of the
//! worker's process group, and `launchd` becomes its parent. So a worker's processes are found
//! in three ways: the descendants seen while it ran, the worker's own marker in their
//! environment, and, for detached ones, a working folder, open file or argument in the
//! worker's folders (system programs hide their environment).
//!
//! The folder rule is narrow on purpose: it takes only processes `launchd` adopted that
//! started after the worker, never a program from `/Applications` or the system, never
//! Gitoodo, and never one that carries another worker's marker. A person's terminal, editor
//! or another worker in the same folder stays.

use gitoodo_core::autoclean::system::{Cmd, Host, Ran, System as _};
use gitoodo_core::logging::run;
use nix::sys::signal::{Signal, kill};
use nix::unistd::{Pid, getpgid};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use sysinfo::{ProcessRefreshKind, ProcessStatus, ProcessesToUpdate, UpdateKind};

/// One value per worker start, inherited by what it starts. The run ID alone is not enough: a
/// run that is started again would end its successor.
pub const MARKER_ENV: &str = "GITOODO_WORKER_ID";

/// How long a process has between `SIGTERM` and `SIGKILL`.
const GRACE: Duration = Duration::from_secs(10);
const TRACK_EVERY: Duration = Duration::from_secs(1);

/// A process, told apart from a later one with the same ID by its start time.
type Id = (u32, u64);

/// What belongs to one worker.
#[derive(Debug, Clone)]
pub struct Scope {
    marker: String,
    /// The worker's worktree and temporary folders; empty: no folder rule.
    roots: Vec<PathBuf>,
    /// Unix seconds of the worker's start.
    since: u64,
}

/// The scope of a worker started with `env` in `cwd`; `None` for anything that is not a
/// Gitoodo run (a person's own session keeps its background processes). Adds the marker to
/// `env` unless the starter put one there.
pub fn scope(env: &mut Vec<(String, String)>, cwd: &Path) -> Option<Scope> {
    let var = |env: &[(String, String)], name: &str| {
        env.iter()
            .rev()
            .find(|(k, v)| k == name && !v.is_empty())
            .map(|(_, v)| v.clone())
    };
    var(env, run::RUN_ID_ENV)?;
    let marker = var(env, MARKER_ENV).unwrap_or_else(|| {
        let marker = run::new_run_id();
        env.push((MARKER_ENV.to_owned(), marker.clone()));
        marker
    });
    let mut roots = Vec::new();
    // A linked worktree only: never a person's checkout, the home or the shared temp folder.
    if cwd.join(".git").is_file() {
        roots.push(cwd.to_path_buf());
        // Claude Code's scratch folder of the sessions in this worktree.
        let slug: String = cwd
            .to_string_lossy()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect();
        let uid = nix::unistd::geteuid();
        roots.push(PathBuf::from(format!("/private/tmp/claude-{uid}/{slug}")));
    }
    let run_tmp = gitoodo_core::autoclean::run_tmp::root();
    if let Some(tmp) = var(env, "TMPDIR").map(PathBuf::from)
        && tmp.starts_with(&run_tmp)
        && tmp != run_tmp
    {
        roots.push(tmp);
    }
    // The system reports resolved paths (`/private/var/…`), arguments may not.
    let resolved: Vec<PathBuf> = roots.iter().filter_map(|r| r.canonicalize().ok()).collect();
    roots.extend(resolved);
    roots.sort();
    roots.dedup();
    Some(Scope {
        marker,
        roots,
        since: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs()),
    })
}

struct Process {
    parent: u32,
    group: u32,
    started: u64,
    name: String,
    exe: PathBuf,
    cwd: Option<PathBuf>,
    args: Vec<String>,
    marker: Option<String>,
}

/// The live processes of this user. `details`: also what [`select`] reads beyond the tree.
fn processes(system: &mut sysinfo::System, details: bool) -> BTreeMap<u32, Process> {
    let mut kind = ProcessRefreshKind::nothing().with_user(UpdateKind::OnlyIfNotSet);
    if details {
        kind = kind
            .with_exe(UpdateKind::Always)
            .with_cwd(UpdateKind::Always)
            .with_cmd(UpdateKind::Always)
            .with_environ(UpdateKind::Always);
    }
    system.refresh_processes_specifics(ProcessesToUpdate::All, true, kind);
    let uid = nix::unistd::geteuid().as_raw();
    system
        .processes()
        .iter()
        .filter(|(_, p)| p.status() != ProcessStatus::Zombie)
        .filter(|(_, p)| p.user_id().is_some_and(|u| **u == uid))
        .filter_map(|(pid, p)| {
            let pid = pid.as_u32();
            let raw = i32::try_from(pid).ok().filter(|p| *p > 1)?;
            Some((
                pid,
                Process {
                    parent: p.parent().map_or(0, sysinfo::Pid::as_u32),
                    group: getpgid(Some(Pid::from_raw(raw)))
                        .ok()
                        .and_then(|g| u32::try_from(g.as_raw()).ok())
                        .unwrap_or(0),
                    started: p.start_time(),
                    name: p.name().to_string_lossy().into_owned(),
                    exe: p.exe().map(Path::to_path_buf).unwrap_or_default(),
                    cwd: p.cwd().map(Path::to_path_buf),
                    args: p
                        .cmd()
                        .iter()
                        .map(|a| a.to_string_lossy().into_owned())
                        .collect(),
                    marker: p.environ().iter().find_map(|e| {
                        e.to_str()?
                            .strip_prefix(MARKER_ENV)?
                            .strip_prefix('=')
                            .map(str::to_owned)
                    }),
                },
            ))
        })
        .collect()
}

/// Adds the children of `found` and the members of the process groups they lead.
fn add_descendants(
    all: &BTreeMap<u32, Process>,
    found: &mut BTreeMap<u32, &'static str>,
    spare: &HashSet<u32>,
) {
    loop {
        let more: Vec<u32> = all
            .iter()
            .filter(|(pid, p)| {
                !found.contains_key(pid)
                    && !spare.contains(pid)
                    && (found.contains_key(&p.parent) || found.contains_key(&p.group))
            })
            .map(|(pid, _)| *pid)
            .collect();
        if more.is_empty() {
            return;
        }
        found.extend(more.into_iter().map(|pid| (pid, "descendant")));
    }
}

/// This process and its ancestors: never ended.
fn own_line(all: &BTreeMap<u32, Process>) -> HashSet<u32> {
    let mut line = HashSet::new();
    let mut pid = std::process::id();
    while pid > 1 && line.insert(pid) {
        pid = all.get(&pid).map_or(0, |p| p.parent);
    }
    line
}

fn inside(path: &Path, roots: &[PathBuf]) -> bool {
    roots.iter().any(|r| path.starts_with(r))
}

/// Whether an argument names a root or something below it (also as `--datadir=<path>`).
fn names(arg: &str, roots: &[PathBuf]) -> bool {
    roots.iter().filter_map(|r| r.to_str()).any(|root| {
        arg.match_indices(root).any(|(at, _)| {
            arg[at + root.len()..]
                .chars()
                .next()
                .is_none_or(|c| matches!(c, '/' | ':' | ',' | ' ' | '"' | '\''))
        })
    })
}

/// Programs the folder rule never takes: apps, the system's own services (Spotlight reads in
/// every folder) and Gitoodo.
fn protected(p: &Process) -> bool {
    let home_apps = gitoodo_core::agent::detect::home_dir().map(|h| h.join("Applications"));
    ["/Applications", "/System", "/usr/libexec", "/Library/Apple"]
        .iter()
        .any(|dir| p.exe.starts_with(dir))
        || home_apps.is_some_and(|dir| p.exe.starts_with(dir))
        || p.name.to_ascii_lowercase().starts_with("gitoodo")
}

/// The processes of the worker among `all`, each with why.
fn select(
    all: &BTreeMap<u32, Process>,
    scope: &Scope,
    seen: &HashSet<Id>,
    open: &BTreeSet<u32>,
) -> BTreeMap<u32, &'static str> {
    let spare = own_line(all);
    let mut found = BTreeMap::new();
    for (pid, p) in all {
        if spare.contains(pid) {
            continue;
        }
        let detached = || {
            p.parent == 1
                && p.started >= scope.since
                && p.marker.is_none()
                && !protected(p)
                && !scope.roots.is_empty()
        };
        let why = if seen.contains(&(*pid, p.started)) {
            "descendant"
        } else if p.marker.as_deref() == Some(scope.marker.as_str()) {
            "worker environment"
        } else if !detached() {
            continue;
        } else if p.cwd.as_deref().is_some_and(|c| inside(c, &scope.roots)) {
            "working folder"
        } else if p.args.iter().any(|a| names(a, &scope.roots)) {
            "argument"
        } else if open.contains(pid) {
            "open file"
        } else {
            continue;
        };
        found.insert(*pid, why);
    }
    add_descendants(all, &mut found, &spare);
    found
}

/// The processes holding a file below one of `roots` open.
fn holding(roots: &[PathBuf]) -> BTreeSet<u32> {
    let mut found = BTreeSet::new();
    if roots.is_empty() {
        return found;
    }
    let uid = nix::unistd::geteuid().to_string();
    let cmd = Cmd::new(
        Path::new("/usr/sbin/lsof"),
        &["-nP", "-a", "-u", &uid, "-Fpn"],
        Path::new("/"),
        Duration::from_secs(10),
    );
    // `lsof` exits with 1 when it could not read some process; what it listed holds.
    let Ran::Exited { stdout, .. } = Host.run(&cmd) else {
        return found;
    };
    let mut pid = None;
    for line in stdout.lines() {
        if let Some(number) = line.strip_prefix('p') {
            pid = number.parse().ok();
        } else if let (Some(pid), Some(path)) = (pid, line.strip_prefix('n'))
            && inside(Path::new(path), roots)
        {
            found.insert(pid);
        }
    }
    found
}

fn signal(pid: u32, signal: Signal) -> bool {
    i32::try_from(pid)
        .ok()
        .filter(|p| *p > 1)
        .is_some_and(|p| kill(Pid::from_raw(p), signal).is_ok())
}

/// Ends the worker's processes: `SIGTERM`, then `SIGKILL` after [`GRACE`]. Blocking. Logs each
/// one with its ID, name and reason, never its arguments or environment.
pub fn reap(scope: &Scope, seen: HashSet<Id>) {
    end_all(scope, seen);
    // A worker host exits right after this.
    gitoodo_core::logging::flush();
}

fn end_all(scope: &Scope, mut seen: HashSet<Id>) {
    let mut system = sysinfo::System::new();
    let open = holding(&scope.roots);
    let deadline = Instant::now() + GRACE;
    let mut termed: HashSet<Id> = HashSet::new();
    let mut killed: HashSet<Id> = HashSet::new();
    // After the deadline a few more rounds catch what a dying process still started.
    let mut last_rounds = 10;
    while last_rounds > 0 {
        let all = processes(&mut system, true);
        let found = select(&all, scope, &seen, &open);
        if found.is_empty() {
            return;
        }
        let hard = Instant::now() >= deadline;
        for (pid, reason) in found {
            let Some(p) = all.get(&pid) else { continue };
            let id = (pid, p.started);
            // Stays a target when it changes its folder or loses its parent meanwhile.
            seen.insert(id);
            let (sent, how) = if hard {
                (&mut killed, Signal::SIGKILL)
            } else {
                (&mut termed, Signal::SIGTERM)
            };
            if sent.insert(id) && signal(pid, how) {
                // A paused process takes the signal only once it runs again.
                signal(pid, Signal::SIGCONT);
                log(pid, &p.name, reason, how);
            }
        }
        if hard {
            last_rounds -= 1;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

fn log(pid: u32, name: &str, reason: &str, signal: Signal) {
    // A worker host has no log of its own until it has something to say; elsewhere this does
    // nothing, the service's log is already set up.
    #[cfg(not(test))]
    let _ = gitoodo_core::logging::init_service("worker-host");
    tracing::info!(event = "worker.process_ended", pid, name, reason, signal = %signal, "ended a process the worker left running");
}

/// Remembers the descendants of a running worker: one that detaches later is still known.
pub struct Tracker {
    scope: Scope,
    stop: Sender<()>,
    thread: Option<JoinHandle<HashSet<Id>>>,
}

impl Tracker {
    pub fn start(scope: Scope, child: u32) -> Self {
        let (stop, stopped) = channel();
        let thread = std::thread::spawn(move || {
            let mut system = sysinfo::System::new();
            let mut seen: HashSet<Id> = HashSet::new();
            let mut first = true;
            loop {
                let all = processes(&mut system, false);
                let mut found: BTreeMap<u32, &'static str> = all
                    .iter()
                    .filter(|(pid, p)| {
                        (first && **pid == child) || seen.contains(&(**pid, p.started))
                    })
                    .map(|(pid, _)| (*pid, "descendant"))
                    .collect();
                first = false;
                add_descendants(&all, &mut found, &own_line(&all));
                seen = found
                    .keys()
                    .filter_map(|pid| all.get(pid).map(|p| (*pid, p.started)))
                    .collect();
                if stopped.recv_timeout(TRACK_EVERY) != Err(RecvTimeoutError::Timeout) {
                    return seen;
                }
            }
        });
        Self {
            scope,
            stop,
            thread: Some(thread),
        }
    }

    /// The worker ended: ends what it left running.
    pub fn finish(mut self) {
        let _ = self.stop.send(());
        let seen = self.thread.take().and_then(|t| t.join().ok());
        reap(&self.scope, seen.unwrap_or_default());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pty_host::{PtyWorker, SpawnSpec};
    use std::process::{Command, Stdio};

    const HELPER: &str = "GITOODO_TEST_REAP_HELPER";
    const NAME: &str = "worker_reap::tests::a_workers_end_takes_its_detached_processes_only";

    fn alive(pid: u32) -> bool {
        processes(&mut sysinfo::System::new(), false).contains_key(&pid)
    }

    fn pid_in(file: &Path) -> u32 {
        for _ in 0..200 {
            if let Some(pid) = std::fs::read_to_string(file)
                .ok()
                .and_then(|t| t.trim().parse().ok())
            {
                return pid;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("no process id in {}", file.display());
    }

    /// Forks twice into a new session, ignores `TERM`, writes its ID to `$1` and becomes `$2…`.
    const DAEMON: &str = r#"perl -MPOSIX -e '
        my $file = shift; fork && exit; POSIX::setsid(); fork && exit;
        $SIG{TERM} = "IGNORE";
        open my $f, ">", "$file.tmp"; print $f $$; close $f; rename "$file.tmp", $file;
        open STDIN, "<", "/dev/null"; open STDOUT, ">", "/dev/null"; open STDERR, ">", "/dev/null";
        exec @ARGV' "#;

    #[test]
    fn a_workers_end_takes_its_detached_processes_only() {
        // This test's program stands in for a daemon whose environment is readable.
        if std::env::var_os(HELPER).is_some() {
            std::thread::sleep(Duration::from_secs(60));
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let worktree = root.join("worktree");
        let outside = root.join("outside");
        std::fs::create_dir_all(&worktree).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(worktree.join(".git"), "gitdir: elsewhere\n").unwrap();
        // Detached like the worker's, but of no worker and elsewhere.
        let stranger = root.join("stranger");
        let started = Command::new("/bin/sh")
            .arg("-c")
            .arg(format!("{DAEMON} \"$1\" /bin/sleep 60"))
            .arg("fixture")
            .arg(&stranger)
            .current_dir(&outside)
            .env_remove(MARKER_ENV)
            .stdin(Stdio::null())
            .status()
            .unwrap();
        assert!(started.success());
        let marked = root.join("marked");
        let in_folder = root.join("in-folder");
        // `marked` is found by its environment (it works elsewhere); the system `sleep`, whose
        // environment macOS hides, by its working folder.
        let script = format!(
            "(cd /; {DAEMON} '{}' '{}' --exact {NAME}); {DAEMON} '{}' /bin/sleep 60; sleep 1",
            marked.display(),
            std::env::current_exe().unwrap().display(),
            in_folder.display(),
        );
        // A person's shell in the worktree, started meanwhile: it has a parent, so it stays.
        let worker = PtyWorker::spawn(&SpawnSpec {
            program: "/bin/sh".into(),
            args: vec!["-c".into(), script],
            cwd: worktree.clone(),
            env: vec![
                (run::RUN_ID_ENV.into(), run::new_run_id()),
                (HELPER.into(), "1".into()),
            ],
            clean_env: false,
            agent: None,
            transcript: None,
        })
        .unwrap();
        let mut person = Command::new("/bin/sleep")
            .arg("60")
            .current_dir(&worktree)
            .spawn()
            .unwrap();
        let pids = [pid_in(&marked), pid_in(&in_folder)];
        let stranger = pid_in(&stranger);
        let end = Instant::now() + Duration::from_secs(40);
        while worker.exited().is_none() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(100));
        }
        let left: Vec<bool> = pids.iter().map(|p| alive(*p)).collect();
        let kept = (alive(stranger), person.try_wait().unwrap().is_none());
        for pid in pids.into_iter().chain([stranger]) {
            signal(pid, Signal::SIGKILL);
        }
        let _ = person.kill();
        let _ = person.wait();
        assert!(worker.exited().is_some(), "the worker's end was announced");
        assert_eq!(left, [false, false], "marked, in the worktree");
        assert_eq!(kept, (true, true), "a stranger, a person's process");
    }

    #[test]
    fn only_a_gitoodo_run_has_a_scope_and_folders_are_matched_whole() {
        let mut env = Vec::new();
        assert!(scope(&mut env, Path::new("/")).is_none());
        env.push((run::RUN_ID_ENV.to_owned(), run::new_run_id()));
        let found = scope(&mut env, Path::new("/")).unwrap();
        assert!(found.roots.is_empty(), "no worktree, no folder rule");
        assert!(
            env.iter()
                .any(|(k, v)| k == MARKER_ENV && *v == found.marker)
        );
        let roots = [PathBuf::from("/w/12")];
        assert!(names("--datadir=/w/12/db", &roots));
        assert!(names("/w/12", &roots));
        assert!(!names("/w/123/db", &roots));
    }
}
