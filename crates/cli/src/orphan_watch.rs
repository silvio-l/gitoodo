//! A watchdog for what a worker left running (#2996, part of #2987). The cleanup at a worker's
//! end can miss a process: a daemon that changed its name, a worker host that died, a folder
//! the agent deleted under a server. So every few minutes, and at once when a worker ended,
//! each worker machine (the main host and every satellite, macOS and Linux) looks for orphans
//! and ends them (`SIGTERM`, then `SIGKILL`), logging run, ID, program and reason:
//!
//! * a process that carries the `GITOODO_WORKER_ID` of a worker that no longer runs (a worker
//!   runs while a process with its marker still has a parent), or
//! * a process without a parent (the init system adopted it) that works in the folder of an
//!   ended run (below the run folders, `autoclean::run_tmp`) or holds a file there open, also
//!   when the folder was deleted meanwhile (the system names it by its old path).
//!
//! The protection is that of the worker's end (`worker_reap`): only this user's processes, only
//! orphans, never an app or system program, never Gitoodo, never this process or its
//! ancestors. A person's process has a parent (terminal, editor, shell) and stays.

#[cfg(not(target_os = "linux"))]
use gitoodo_core::autoclean::system::{Cmd, Host, Ran, System as _};
use nix::sys::signal::{Signal, kill};
use nix::unistd::Pid;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use sysinfo::{ProcessRefreshKind, ProcessStatus, ProcessesToUpdate, UpdateKind};

/// One value per worker start, inherited by what it starts.
pub const MARKER_ENV: &str = "GITOODO_WORKER_ID";

/// Seconds between two looks when no worker ended.
const EVERY_SECS: i64 = 3 * 60;
/// How long a process has between `SIGTERM` and `SIGKILL`.
const GRACE: Duration = Duration::from_secs(10);

/// The command of the look's own process (`gitoodo process-watch [--orphans]`, internal).
pub const WATCH_COMMAND: &str = "process-watch";
/// Asks the look's process for the orphan sweep as well.
pub const ORPHANS_FLAG: &str = "--orphans";
/// How long one look may take before the service ends it (the sweep waits [`GRACE`] for each
/// round of signals, `lsof` gets 20 seconds).
const LOOK_LIMIT: Duration = Duration::from_secs(120);

static LAST: AtomicI64 = AtomicI64::new(0);
static RUNNING_NOW: AtomicBool = AtomicBool::new(false);
static ORPHANS_DUE: AtomicBool = AtomicBool::new(false);
static WORKERS: AtomicUsize = AtomicUsize::new(usize::MAX);

/// Called every minute with the number of workers on this machine: starts a look in the
/// background, the emergency brake every time and the orphan sweep when one is due (every few
/// minutes, and as soon as the number dropped: a worker or run ended).
///
/// The look runs in a short-lived process of its own ([`WATCH_COMMAND`]): it reads every process
/// of the machine, and the megabytes that takes would stay with a long-running service's
/// allocator for good (an idle dispatcher grew from 5 to 18 MB).
pub fn tick(workers: usize) {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0));
    let before = WORKERS.swap(workers, Ordering::Relaxed);
    if (before != usize::MAX && workers < before)
        || now - LAST.load(Ordering::Relaxed) >= EVERY_SECS
    {
        ORPHANS_DUE.store(true, Ordering::Relaxed);
    }
    if RUNNING_NOW.swap(true, Ordering::SeqCst) {
        return;
    }
    let orphans = ORPHANS_DUE.swap(false, Ordering::Relaxed);
    if orphans {
        LAST.store(now, Ordering::Relaxed);
    }
    let started = std::thread::Builder::new()
        .name("process-watch".to_owned())
        .spawn(move || {
            look_in_own_process(orphans);
            RUNNING_NOW.store(false, Ordering::SeqCst);
        });
    if started.is_err() {
        ORPHANS_DUE.fetch_or(orphans, Ordering::Relaxed);
        RUNNING_NOW.store(false, Ordering::SeqCst);
    }
}

/// Runs one look as `gitoodo process-watch` and waits for it, at most [`LOOK_LIMIT`].
fn look_in_own_process(orphans: bool) {
    let exe = match std::env::current_exe() {
        Ok(exe) => exe,
        Err(e) => {
            tracing::warn!(event = "worker.process_watch_failed", error = %e, "own path unknown");
            return;
        }
    };
    let mut command = std::process::Command::new(exe);
    command.arg(WATCH_COMMAND);
    if orphans {
        command.arg(ORPHANS_FLAG);
    }
    command
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(e) => {
            tracing::warn!(event = "worker.process_watch_failed", error = %e, "look not started");
            return;
        }
    };
    let deadline = Instant::now() + LOOK_LIMIT;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => return,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(250)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                tracing::warn!(
                    event = "worker.process_watch_failed",
                    "look ended after its limit"
                );
                return;
            }
        }
    }
}

/// The look itself, in the process [`tick`] started: the emergency brake, then the orphans when
/// asked.
pub fn run_once(orphans: bool) {
    crate::emergency_brake::look_once();
    if orphans {
        sweep(&gitoodo_core::autoclean::run_tmp::root());
    }
}

pub(crate) struct Process {
    pub(crate) parent: u32,
    pub(crate) started: u64,
    pub(crate) name: String,
    pub(crate) exe: PathBuf,
    pub(crate) cwd: Option<PathBuf>,
    pub(crate) marker: Option<String>,
    pub(crate) tmp: Option<PathBuf>,
}

pub(crate) fn processes(system: &mut sysinfo::System) -> BTreeMap<u32, Process> {
    let kind = ProcessRefreshKind::nothing()
        .with_user(UpdateKind::OnlyIfNotSet)
        .with_exe(UpdateKind::Always)
        .with_cwd(UpdateKind::Always)
        .with_environ(UpdateKind::Always);
    system.refresh_processes_specifics(ProcessesToUpdate::All, true, kind);
    let uid = nix::unistd::geteuid().as_raw();
    let var = |p: &sysinfo::Process, name: &str| {
        p.environ().iter().find_map(|e| {
            e.to_str()?
                .strip_prefix(name)?
                .strip_prefix('=')
                .map(str::to_owned)
        })
    };
    system
        .processes()
        .iter()
        .filter(|(_, p)| p.status() != ProcessStatus::Zombie)
        // Linux lists every thread as a process of its own. Its parent is the server, so a
        // thread of an orphaned server would keep the marker of its ended worker alive.
        .filter(|(pid, _)| !is_thread(pid.as_u32()))
        .filter(|(_, p)| p.user_id().is_some_and(|u| **u == uid))
        .filter(|(pid, _)| pid.as_u32() > 1)
        .map(|(pid, p)| {
            (
                pid.as_u32(),
                Process {
                    parent: p.parent().map_or(0, sysinfo::Pid::as_u32),
                    started: p.start_time(),
                    name: p.name().to_string_lossy().into_owned(),
                    exe: p.exe().map(Path::to_path_buf).unwrap_or_default(),
                    cwd: p.cwd().map(Path::to_path_buf),
                    marker: var(p, MARKER_ENV).filter(|m| !m.is_empty()),
                    tmp: var(p, "TMPDIR").map(PathBuf::from),
                },
            )
        })
        .collect()
}

/// Linux: whether `pid` names a thread of another process (its thread group is not itself).
#[cfg(target_os = "linux")]
fn is_thread(pid: u32) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/status")).is_ok_and(|status| {
        status
            .lines()
            .find_map(|l| l.strip_prefix("Tgid:"))
            .and_then(|t| t.trim().parse::<u32>().ok())
            .is_some_and(|tgid| tgid != pid)
    })
}

#[cfg(not(target_os = "linux"))]
fn is_thread(_pid: u32) -> bool {
    false
}

/// Whether the init system (or a user's init) is the parent: nobody is responsible any more.
pub(crate) fn orphaned(all: &BTreeMap<u32, Process>, p: &Process) -> bool {
    p.parent <= 1
        || all
            .get(&p.parent)
            .is_some_and(|q| matches!(q.name.as_str(), "systemd" | "init" | "launchd"))
}

pub(crate) fn protected(p: &Process) -> bool {
    let home_apps = gitoodo_core::agent::detect::home_dir().map(|h| h.join("Applications"));
    ["/Applications", "/System", "/usr/libexec", "/Library/Apple"]
        .iter()
        .any(|dir| p.exe.starts_with(dir))
        || home_apps.is_some_and(|dir| p.exe.starts_with(dir))
        || p.name.to_ascii_lowercase().starts_with("gitoodo")
}

/// This process and its ancestors.
pub(crate) fn own_line(all: &BTreeMap<u32, Process>) -> HashSet<u32> {
    let mut line = HashSet::new();
    let mut pid = std::process::id();
    while pid > 1 && line.insert(pid) {
        pid = all.get(&pid).map_or(0, |p| p.parent);
    }
    line
}

/// `<root>/<run>` of a path below `root` (a deleted file system object shows ` (deleted)`).
pub(crate) fn run_folder(path: &Path, root: &Path) -> Option<PathBuf> {
    let text = path.to_string_lossy();
    let plain = text.strip_suffix(" (deleted)").unwrap_or(&text);
    let rest = Path::new(plain).strip_prefix(root).ok()?;
    Some(root.join(rest.components().next()?))
}

/// The files processes hold open below `root`: ID and path.
fn open_below(root: &Path, pids: &BTreeSet<u32>) -> Vec<(u32, PathBuf)> {
    let mut found = Vec::new();
    if pids.is_empty() {
        return found;
    }
    #[cfg(target_os = "linux")]
    for pid in pids {
        for fd in std::fs::read_dir(format!("/proc/{pid}/fd"))
            .into_iter()
            .flatten()
            .flatten()
        {
            if let Ok(path) = std::fs::read_link(fd.path())
                && run_folder(&path, root).is_some()
            {
                found.push((*pid, path));
            }
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        let uid = nix::unistd::geteuid().to_string();
        let cmd = Cmd::new(
            Path::new("/usr/sbin/lsof"),
            &["-nP", "-w", "-a", "-u", &uid, "-Fpn"],
            Path::new("/"),
            Duration::from_secs(20),
        );
        // `lsof` exits with 1 when it could not read some process; what it listed holds.
        if let Ran::Exited { stdout, .. } = Host.run(&cmd) {
            let mut pid = None;
            for line in stdout.lines() {
                if let Some(n) = line.strip_prefix('p') {
                    pid = n.parse::<u32>().ok();
                } else if let (Some(pid), Some(path)) = (pid, line.strip_prefix('n'))
                    && pids.contains(&pid)
                    && run_folder(Path::new(path), root).is_some()
                {
                    found.push((pid, PathBuf::from(path)));
                }
            }
        }
    }
    found
}

/// The orphans among `all` with their reason and run (the marker, else the run folder's name).
fn select(all: &BTreeMap<u32, Process>, root: &Path) -> BTreeMap<u32, (&'static str, String)> {
    let spare = own_line(all);
    // A worker runs while a process with its marker has a parent.
    let live: HashSet<&str> = all
        .values()
        .filter(|p| !orphaned(all, p))
        .filter_map(|p| p.marker.as_deref())
        .collect();
    let live_folders: HashSet<PathBuf> = all
        .values()
        .filter(|p| p.marker.as_deref().is_some_and(|m| live.contains(m)))
        .filter_map(|p| p.tmp.as_deref().and_then(|t| run_folder(t, root)))
        .collect();
    let candidate =
        |pid: &u32, p: &Process| !spare.contains(pid) && orphaned(all, p) && !protected(p);
    let mut found: BTreeMap<u32, (&'static str, String)> = BTreeMap::new();
    let mut unmarked = BTreeSet::new();
    for (pid, p) in all {
        if !candidate(pid, p) {
            continue;
        }
        match p.marker.as_deref() {
            Some(m) if !live.contains(m) => {
                found.insert(*pid, ("marker of an ended worker", m.to_owned()));
            }
            Some(_) => {}
            None => {
                let folder = p.cwd.as_deref().and_then(|c| run_folder(c, root));
                if let Some(folder) = folder {
                    if !live_folders.contains(&folder) {
                        found.insert(*pid, ("working folder of an ended run", name_of(&folder)));
                    }
                } else {
                    unmarked.insert(*pid);
                }
            }
        }
    }
    for (pid, path) in open_below(root, &unmarked) {
        let Some(folder) = run_folder(&path, root) else {
            continue;
        };
        if !live_folders.contains(&folder) {
            found
                .entry(pid)
                .or_insert(("open file of an ended run", name_of(&folder)));
        }
    }
    // What an ended server started stays with it.
    loop {
        let more: Vec<(u32, String)> = all
            .iter()
            .filter(|(pid, p)| !found.contains_key(pid) && !spare.contains(pid) && !protected(p))
            .filter_map(|(pid, p)| Some((*pid, found.get(&p.parent)?.1.clone())))
            .collect();
        if more.is_empty() {
            return found;
        }
        for (pid, run) in more {
            found.insert(pid, ("descendant of an orphan", run));
        }
    }
}

pub(crate) fn name_of(folder: &Path) -> String {
    folder
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
}

pub(crate) fn signal(pid: u32, signal: Signal) -> bool {
    i32::try_from(pid)
        .ok()
        .filter(|p| *p > 1)
        .is_some_and(|p| kill(Pid::from_raw(p), signal).is_ok())
}

/// Ends the orphans once: `SIGTERM`, then `SIGKILL` after [`GRACE`]. Blocking. Returns the
/// IDs it ended.
pub fn sweep(root: &Path) -> Vec<u32> {
    let mut system = sysinfo::System::new();
    let mut ended = Vec::new();
    let mut termed: HashSet<(u32, u64)> = HashSet::new();
    let mut killed: HashSet<(u32, u64)> = HashSet::new();
    let mut deadline = None;
    loop {
        let all = processes(&mut system);
        let found = select(&all, root);
        if found.is_empty() {
            return ended;
        }
        let deadline = *deadline.get_or_insert_with(|| Instant::now() + GRACE);
        let hard = Instant::now() >= deadline;
        for (pid, (reason, run)) in found {
            let Some(p) = all.get(&pid) else { continue };
            let id = (pid, p.started);
            let (sent, how) = if hard {
                (&mut killed, Signal::SIGKILL)
            } else {
                (&mut termed, Signal::SIGTERM)
            };
            if sent.insert(id) && signal(pid, how) {
                // A paused process takes the signal only once it runs again.
                signal(pid, Signal::SIGCONT);
                #[cfg(not(test))]
                let _ = gitoodo_core::logging::init_service("orphan-watch");
                tracing::info!(
                    event = "worker.orphan_ended",
                    run,
                    pid,
                    program = %p.name,
                    reason,
                    signal = %how,
                    "ended a process an ended worker left running"
                );
                if !ended.contains(&pid) {
                    ended.push(pid);
                }
            }
        }
        if hard && killed.len() >= termed.len() {
            // Everything found was killed.
            std::thread::sleep(Duration::from_millis(300));
            return ended;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::process::{Command, Stdio};
    use std::sync::Mutex;

    /// A sweep looks at every process of the user, so these tests take turns.
    static TURN: Mutex<()> = Mutex::new(());

    /// Forks twice into a new session (parent: init), ignores nothing, writes its ID to `$1`,
    /// then becomes `$2…`.
    const DAEMON: &str = r#"perl -MPOSIX -e '
        my $file = shift; fork && exit; POSIX::setsid(); fork && exit;
        open my $f, ">", "$file.tmp"; print $f $$; close $f; rename "$file.tmp", $file;
        open STDIN, "<", "/dev/null"; open STDOUT, ">", "/dev/null"; open STDERR, ">", "/dev/null";
        exec @ARGV' "#;

    fn daemon(file: &Path, cwd: &Path, marker: Option<&str>) -> u32 {
        let sleeper = sleeper();
        let mut cmd = Command::new("/bin/sh");
        cmd.arg("-c")
            .arg(format!("{DAEMON} \"$1\" \"$2\" 60"))
            .arg("fixture")
            .arg(file)
            .arg(&sleeper)
            .current_dir(cwd)
            .env_remove(MARKER_ENV)
            .stdin(Stdio::null());
        if let Some(m) = marker {
            cmd.env(MARKER_ENV, m);
        }
        assert!(cmd.status().unwrap().success());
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

    /// macOS: a copy of `sleep` outside the system folders: it hides the environment of its own
    /// programs, a daemon's is readable.
    pub(crate) fn sleeper() -> PathBuf {
        // Linux reads every environment of the user; some `sleep` are one multi-call program
        // that does not run under another name.
        if cfg!(target_os = "linux") {
            return PathBuf::from("/bin/sleep");
        }
        static COPY: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
        COPY.get_or_init(|| {
            let path = std::env::temp_dir().join(format!("orphan-sleeper-{}", std::process::id()));
            let copied = Command::new("/bin/cp")
                .arg("/bin/sleep")
                .arg(&path)
                .status();
            assert!(copied.unwrap().success());
            // A copy loses its signature, and macOS kills it at once; signed ad hoc it runs.
            #[cfg(target_os = "macos")]
            assert!(
                Command::new("/usr/bin/codesign")
                    .args(["-f", "-s", "-"])
                    .arg(&path)
                    .status()
                    .unwrap()
                    .success()
            );
            path
        })
        .clone()
    }

    fn alive(pid: u32) -> bool {
        processes(&mut sysinfo::System::new()).contains_key(&pid)
    }

    fn reap(pids: &[u32]) {
        for pid in pids {
            signal(*pid, Signal::SIGKILL);
        }
    }

    #[test]
    fn a_daemon_with_the_marker_of_an_ended_worker_goes_but_a_running_workers_stays() {
        let _turn = TURN
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap().join("runs");
        std::fs::create_dir_all(&root).unwrap();
        let ended = format!("ended-{}", std::process::id());
        let running = format!("running-{}", std::process::id());
        // In a folder of its own that is then deleted, like `mktemp -d /tmp/…`.
        let scratch = dir.path().join("x");
        std::fs::create_dir_all(&scratch).unwrap();
        let gone = daemon(&dir.path().join("gone"), &scratch, Some(&ended));
        std::fs::remove_dir_all(&scratch).unwrap();
        // A worker that still runs: a process with its marker and a parent, and its daemon.
        let mut live = Command::new(sleeper())
            .arg("60")
            .env(MARKER_ENV, &running)
            .spawn()
            .unwrap();
        let kept = daemon(&dir.path().join("kept"), dir.path(), Some(&running));
        // A person's: no marker, a parent, and a daemon that is no worker's.
        let mut person = Command::new(sleeper())
            .arg("60")
            .env_remove(MARKER_ENV)
            .spawn()
            .unwrap();
        let stranger = daemon(&dir.path().join("stranger"), dir.path(), None);

        let ended_now = sweep(&root);

        let state = (
            alive(gone),
            alive(kept),
            alive(stranger),
            person.try_wait().unwrap(),
        );
        let _ = live.kill();
        let _ = person.kill();
        let _ = live.wait();
        let _ = person.wait();
        reap(&[gone, kept, stranger]);
        assert!(ended_now.contains(&gone));
        assert!(!state.0, "the ended worker's daemon went");
        assert!(state.1, "a running worker's daemon stays");
        assert!(
            state.2,
            "a daemon without marker outside the run folders stays"
        );
        assert!(state.3.is_none(), "a person's process stays");
    }

    #[test]
    fn a_daemon_in_the_deleted_folder_of_an_ended_run_goes() {
        let _turn = TURN
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap().join("runs");
        let ended = root.join("aaaaaaaaaaaa");
        let live = root.join("bbbbbbbbbbbb");
        std::fs::create_dir_all(&ended).unwrap();
        std::fs::create_dir_all(&live).unwrap();
        let running = format!("running-{}", std::process::id());
        let mut worker = Command::new(sleeper())
            .arg("60")
            .env(MARKER_ENV, &running)
            .env("TMPDIR", &live)
            .spawn()
            .unwrap();
        let orphan = daemon(&dir.path().join("orphan"), &ended, None);
        // Without a marker, in the folder of a run that still has its worker.
        let busy = daemon(&dir.path().join("busy"), &live, None);
        let stranger = daemon(&dir.path().join("stranger"), dir.path(), None);
        let mut person = Command::new(sleeper())
            .arg("60")
            .current_dir(&ended)
            .env_remove(MARKER_ENV)
            .spawn()
            .unwrap();
        std::fs::remove_dir_all(&ended).unwrap();

        let ended_now = sweep(&root);

        let state = (
            alive(orphan),
            alive(busy),
            alive(stranger),
            person.try_wait().unwrap(),
        );
        let _ = worker.kill();
        let _ = person.kill();
        let _ = worker.wait();
        let _ = person.wait();
        reap(&[orphan, busy, stranger]);
        assert!(ended_now.contains(&orphan));
        assert!(!state.0, "the daemon of the deleted run folder went");
        assert!(state.1, "the folder of a running worker is left");
        assert!(state.2, "a daemon elsewhere stays");
        assert!(state.3.is_none(), "a person's process stays");
    }

    /// Found by the real run with a MySQL server on Linux (#3000): a server's threads were
    /// listed as processes whose parent is the server, and kept the marker of the ended worker
    /// alive, so the orphaned server was never ended.
    #[cfg(target_os = "linux")]
    #[test]
    fn threads_are_not_processes() {
        let (stop, rx) = std::sync::mpsc::channel::<()>();
        let thread = std::thread::spawn(move || {
            let _ = rx.recv();
        });
        let own = std::process::id();
        let tasks: Vec<u32> = std::fs::read_dir("/proc/self/task")
            .unwrap()
            .flatten()
            .filter_map(|e| e.file_name().to_string_lossy().parse().ok())
            .filter(|t| *t != own)
            .collect();
        assert!(!tasks.is_empty());
        let listed = processes(&mut sysinfo::System::new());
        let _ = stop.send(());
        thread.join().unwrap();
        assert!(listed.contains_key(&own));
        assert!(
            tasks.iter().all(|t| !listed.contains_key(t)),
            "a thread is listed as a process"
        );
    }

    #[test]
    fn run_folders_are_read_also_when_deleted() {
        let root = Path::new("/t/runs");
        assert_eq!(
            run_folder(Path::new("/t/runs/ab/x (deleted)"), root),
            Some(PathBuf::from("/t/runs/ab"))
        );
        assert_eq!(run_folder(Path::new("/t/runs"), root), None);
        assert_eq!(run_folder(Path::new("/t/other/ab"), root), None);
    }
}
