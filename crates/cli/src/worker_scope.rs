//! Linux (#2780): every worker's agent runs in its own systemd user scope, and the worker's end
//! ends everything in it, also what left the process tree (`setsid`, daemon mode, `nohup`):
//! SIGTERM first, SIGKILL after [`GRACE`]. Without a systemd user manager (and on every other
//! system) a worker keeps its process group alone.
//!
//! The scope holds the agent, not its `worker-host`: the host stays to end the scope. The
//! user's own sessions carry no run id and get no scope.

use gitoodo_core::logging::run::RUN_ID_ENV;
use portable_pty::CommandBuilder;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// Between SIGTERM and SIGKILL.
pub const GRACE: Duration = Duration::from_secs(10);
const POLL: Duration = Duration::from_millis(200);
/// A user bus that does not answer must not hold up the worker's start.
const COMMAND_WAIT: Duration = Duration::from_secs(5);
/// Newer `systemd-run` may expand `${…}` in arguments; a prompt must arrive as written. Older
/// ones do not know the option and expand nothing in a scope.
const NO_EXPAND: &str = "--expand-environment=no";
/// What `systemd-run` needs to find the user manager; a worker's cleaned environment has none.
const RUNTIME_DIR: &str = "XDG_RUNTIME_DIR";

/// The system calls, replaceable in tests (there is no Linux worker to run them against).
pub trait System {
    /// Runs `program` and says whether it succeeded.
    fn succeeds(&self, program: &str, args: &[&str]) -> bool;
    /// The processes in `unit` with their names; empty once the scope is gone, `None` when
    /// they cannot be listed.
    fn members(&self, unit: &str, timeout: Duration) -> Option<Vec<(u32, String)>>;
    /// Sends `signal` to everything in `unit`.
    fn signal(&self, unit: &str, signal: &str) -> bool;
    fn now(&self) -> Instant;
    fn sleep(&self, time: Duration);
    fn cleanup_failed(&self, unit: &str);
    /// Writes what was ended into the log.
    fn report(&self, unit: &str, ended: &[(u32, String)], killed: &[u32]);
}

/// The scope of one worker.
#[derive(Debug, PartialEq, Eq)]
pub struct Scope {
    unit: String,
}

/// Puts the command of a worker (`env` names its run) into a new scope: `command` then starts
/// `systemd-run`, which becomes the program (same process id and terminal). `None` leaves the
/// command as it is: no worker, or no systemd user manager.
pub fn enter(
    command: &mut CommandBuilder,
    env: &[(String, String)],
    runtime_dir: Option<OsString>,
    system: &dyn System,
) -> Option<Scope> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let (_, run) = env.iter().find(|(k, v)| k == RUN_ID_ENV && !v.is_empty())?;
    // A missing program must still fail the start itself, not inside the wrapper.
    if !found(command.get_argv().first()?, command.get_env("PATH")) {
        return None;
    }
    let probe = ["--user", "--scope", "--quiet", "--collect"];
    let expand = [NO_EXPAND, "--", "true"];
    let no_expand = system.succeeds("systemd-run", &[&probe[..], &expand].concat());
    if !no_expand && !system.succeeds("systemd-run", &[&probe[..], &["--", "true"]].concat()) {
        tracing::info!(event = "worker.no_scope", run_id = %run, "no systemd user manager; the worker keeps its process group only");
        return None;
    }
    let run: String = run
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .take(100)
        .collect();
    let unit = format!(
        "gitoodo-worker-{run}-{}-{}.scope",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    );
    let mut argv: Vec<OsString> = vec!["systemd-run".into()];
    argv.extend(probe.map(OsString::from));
    if no_expand {
        argv.push(NO_EXPAND.into());
    }
    argv.push("--description=Gitoodo worker".into());
    argv.push(format!("--unit={unit}").into());
    argv.push("--".into());
    if command.get_env(RUNTIME_DIR).is_none()
        && let Some(dir) = runtime_dir
    {
        // For `systemd-run` alone: the agent's environment stays as it was.
        command.env(RUNTIME_DIR, dir);
        argv.extend(["env", "-u", RUNTIME_DIR].map(OsString::from));
    }
    argv.append(command.get_argv_mut());
    *command.get_argv_mut() = argv;
    Some(Scope { unit })
}

/// [`enter`] on this machine: only Linux has scopes.
pub fn enter_here(command: &mut CommandBuilder, env: &[(String, String)]) -> Option<Scope> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    enter(command, env, std::env::var_os(RUNTIME_DIR), &Systemd)
}

/// Ends the scope a worker got from [`enter_here`].
pub fn end_here(scope: Option<Scope>) {
    if let Some(scope) = scope {
        scope.end(&Systemd);
    }
}

fn found(program: &OsString, path: Option<&std::ffi::OsStr>) -> bool {
    let program = Path::new(program);
    if program.components().count() > 1 {
        return program.exists();
    }
    path.is_some_and(|path| std::env::split_paths(path).any(|d| d.join(program).is_file()))
}

impl Scope {
    /// Ends everything left in the scope and returns once it is empty or was killed.
    pub fn end(&self, system: &dyn System) {
        let left = system.members(&self.unit, COMMAND_WAIT);
        if left.as_ref().is_some_and(Vec::is_empty) {
            return;
        }
        let mut ended = left.unwrap_or_default();
        system.signal(&self.unit, "SIGTERM");
        let deadline = system.now() + GRACE;
        let mut remaining = None;
        while system.now() < deadline {
            let time = deadline.saturating_duration_since(system.now());
            remaining = system.members(&self.unit, time.min(COMMAND_WAIT));
            if remaining.as_ref().is_some_and(Vec::is_empty) {
                break;
            }
            system.sleep(POLL.min(deadline.saturating_duration_since(system.now())));
        }
        let mut killed = Vec::new();
        if !remaining.as_ref().is_some_and(Vec::is_empty) {
            if !system.signal(&self.unit, "SIGKILL") {
                system.cleanup_failed(&self.unit);
                return;
            }
            for process in remaining.unwrap_or_default() {
                killed.push(process.0);
                if !ended.iter().any(|(pid, _)| *pid == process.0) {
                    ended.push(process);
                }
            }
        }
        system.report(&self.unit, &ended, &killed);
    }
}

/// The real [`System`]: `systemd-run`, `systemctl`, the cgroup tree and `/proc`.
pub struct Systemd;

/// Runs a short command with a time limit; its standard output when it succeeded.
fn output(program: &str, args: &[&str], timeout: Duration) -> Option<String> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let deadline = Instant::now() + timeout;
    while child.try_wait().ok()?.is_none() {
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return None;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let done = child.wait_with_output().ok()?;
    done.status
        .success()
        .then(|| String::from_utf8_lossy(&done.stdout).into_owned())
}

/// The process ids in a cgroup folder and the ones below it.
fn cgroup_pids(dir: &Path, pids: &mut Vec<u32>) -> std::io::Result<()> {
    let procs = std::fs::read_to_string(dir.join("cgroup.procs"))?;
    pids.extend(procs.lines().filter_map(|l| l.trim().parse::<u32>().ok()));
    for entry in std::fs::read_dir(dir)?.flatten() {
        if entry.file_type().is_ok_and(|t| t.is_dir()) {
            let _ = cgroup_pids(&entry.path(), pids);
        }
    }
    Ok(())
}

impl System for Systemd {
    fn succeeds(&self, program: &str, args: &[&str]) -> bool {
        output(program, args, COMMAND_WAIT).is_some()
    }

    fn members(&self, unit: &str, timeout: Duration) -> Option<Vec<(u32, String)>> {
        let group = output(
            "systemctl",
            &["--user", "show", "--property=ControlGroup", "--value", unit],
            timeout,
        )?;
        let group = group.trim().trim_start_matches('/');
        if group.is_empty() {
            return Some(Vec::new());
        }
        // Unified hierarchy, else systemd's own one of cgroup v1.
        let dir = ["/sys/fs/cgroup", "/sys/fs/cgroup/systemd"]
            .iter()
            .map(|root| PathBuf::from(root).join(group))
            .find(|dir| dir.join("cgroup.procs").exists())?;
        let mut pids = Vec::new();
        cgroup_pids(&dir, &mut pids).ok()?;
        Some(
            pids.into_iter()
                .map(|pid| {
                    // The program's name only, never its arguments or environment.
                    let name = std::fs::read_to_string(format!("/proc/{pid}/comm"));
                    (pid, name.unwrap_or_default().trim().to_owned())
                })
                .collect(),
        )
    }

    fn signal(&self, unit: &str, signal: &str) -> bool {
        let signal = format!("--signal={signal}");
        output(
            "systemctl",
            &["--user", "kill", &signal, unit],
            COMMAND_WAIT,
        )
        .is_some()
    }

    fn cleanup_failed(&self, unit: &str) {
        let _ = gitoodo_core::logging::init_service("worker-host");
        tracing::warn!(event = "worker.scope_cleanup_failed", %unit, "could not send SIGKILL to worker scope");
        gitoodo_core::logging::flush();
    }

    fn now(&self) -> Instant {
        Instant::now()
    }

    fn sleep(&self, time: Duration) {
        std::thread::sleep(time);
    }

    fn report(&self, unit: &str, ended: &[(u32, String)], killed: &[u32]) {
        // A worker host logs nothing else; a satellite already has its own log.
        let _ = gitoodo_core::logging::init_service("worker-host");
        let processes: Vec<String> = ended.iter().map(|(p, n)| format!("{p} {n}")).collect();
        tracing::info!(
            event = "worker.scope_ended",
            unit = %unit,
            processes = %processes.join(", "),
            killed = ?killed,
            "ended what the worker left running"
        );
        gitoodo_core::logging::flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    #[derive(Default)]
    struct Fake {
        /// Whether `systemd-run` works at all and knows [`NO_EXPAND`].
        manager: bool,
        modern: bool,
        /// Processes with whether SIGTERM ends them.
        running: RefCell<Vec<(u32, &'static str, bool)>>,
        unlisted: bool,
        query_delay: Duration,
        epoch: std::cell::OnceCell<Instant>,
        failed: Cell<bool>,
        reject_kill: bool,
        signals: RefCell<Vec<(&'static str, Duration)>>,
        clock: Cell<Duration>,
        reported: RefCell<Vec<(Vec<u32>, Vec<u32>)>>,
    }

    impl System for Fake {
        fn succeeds(&self, program: &str, args: &[&str]) -> bool {
            assert_eq!(program, "systemd-run");
            self.manager && (self.modern || !args.contains(&NO_EXPAND))
        }
        fn members(&self, _: &str, timeout: Duration) -> Option<Vec<(u32, String)>> {
            self.sleep(self.query_delay.min(timeout));
            if self.query_delay > timeout {
                return None;
            }
            let list = self.running.borrow();
            (!self.unlisted).then(|| list.iter().map(|p| (p.0, p.1.to_owned())).collect())
        }
        fn signal(&self, _: &str, signal: &str) -> bool {
            let signal = if signal == "SIGTERM" { "TERM" } else { "KILL" };
            self.signals.borrow_mut().push((signal, self.clock.get()));
            if signal == "KILL" && self.reject_kill {
                return false;
            }
            self.running
                .borrow_mut()
                .retain(|p| signal != "KILL" && !p.2);
            true
        }
        fn cleanup_failed(&self, _: &str) {
            self.failed.set(true);
        }
        fn now(&self) -> Instant {
            *self.epoch.get_or_init(Instant::now) + self.clock.get()
        }
        fn sleep(&self, time: Duration) {
            self.clock.set(self.clock.get() + time);
        }
        fn report(&self, _: &str, ended: &[(u32, String)], killed: &[u32]) {
            let ended = ended.iter().map(|p| p.0).collect();
            self.reported.borrow_mut().push((ended, killed.to_vec()));
        }
    }

    fn worker() -> (CommandBuilder, Vec<(String, String)>) {
        let mut command = CommandBuilder::new(std::env::current_exe().unwrap());
        command.arg("say ${HOME}");
        command.env_remove(RUNTIME_DIR);
        (command, vec![(RUN_ID_ENV.to_owned(), "r-1/x".to_owned())])
    }

    fn argv(command: &CommandBuilder) -> Vec<String> {
        let argv = command.get_argv().iter();
        argv.map(|a| a.to_string_lossy().into_owned()).collect()
    }

    #[test]
    fn a_worker_starts_in_a_scope_of_its_own() {
        let system = Fake {
            manager: true,
            modern: true,
            ..Fake::default()
        };
        let (mut command, env) = worker();
        let program = argv(&command)[0].clone();
        let scope = enter(&mut command, &env, Some("/run/user/7".into()), &system).unwrap();
        assert!(scope.unit.starts_with("gitoodo-worker-r-1x-"));
        assert!(scope.unit.ends_with(".scope"));
        let unit = format!("--unit={}", scope.unit);
        assert_eq!(
            argv(&command),
            [
                "systemd-run",
                "--user",
                "--scope",
                "--quiet",
                "--collect",
                NO_EXPAND,
                "--description=Gitoodo worker",
                &unit,
                "--",
                "env",
                "-u",
                RUNTIME_DIR,
                &program,
                "say ${HOME}"
            ]
        );
        let (mut other, env) = worker();
        let next = enter(&mut other, &env, None, &system).unwrap();
        assert_ne!(next, scope, "every worker has its own unit");
        assert!(!argv(&other).contains(&"env".to_owned()));
    }

    #[test]
    fn an_older_systemd_run_gets_no_unknown_option() {
        let system = Fake {
            manager: true,
            ..Fake::default()
        };
        let (mut command, env) = worker();
        enter(&mut command, &env, None, &system).unwrap();
        assert_eq!(argv(&command)[0], "systemd-run");
        assert!(!argv(&command).contains(&NO_EXPAND.to_owned()));
    }

    #[test]
    fn without_systemd_or_a_run_the_command_stays() {
        let (mut command, env) = worker();
        let before = argv(&command);
        assert_eq!(enter(&mut command, &env, None, &Fake::default()), None);
        let system = Fake {
            manager: true,
            ..Fake::default()
        };
        // The user's own session.
        assert_eq!(enter(&mut command, &[], None, &system), None);
        assert_eq!(argv(&command), before);
        let mut missing = CommandBuilder::new("/no/such/agent");
        assert_eq!(enter(&mut missing, &env, None, &system), None);
    }

    fn scope() -> Scope {
        Scope { unit: "u".into() }
    }

    #[test]
    fn the_end_terminates_then_kills_what_ignores_it() {
        let system = Fake {
            running: RefCell::new(vec![(11, "node", true), (12, "mysqld", false)]),
            ..Fake::default()
        };
        scope().end(&system);
        assert!(system.running.borrow().is_empty());
        assert_eq!(
            *system.signals.borrow(),
            [("TERM", Duration::ZERO), ("KILL", GRACE)]
        );
        assert_eq!(*system.reported.borrow(), [(vec![11, 12], vec![12])]);
    }

    #[test]
    fn slow_queries_count_towards_the_grace_period() {
        let system = Fake {
            query_delay: Duration::from_secs(4),
            unlisted: true,
            ..Fake::default()
        };
        scope().end(&system);
        let signals = system.signals.borrow();
        assert_eq!(signals[1].1 - signals[0].1, GRACE);
    }

    #[test]
    fn failed_kill_does_not_report_success() {
        let system = Fake {
            reject_kill: true,
            running: RefCell::new(vec![(12, "daemon", false)]),
            ..Fake::default()
        };
        scope().end(&system);
        assert!(system.reported.borrow().is_empty());
        assert!(system.failed.get());
    }

    #[test]
    fn a_process_that_obeys_term_is_not_killed() {
        let system = Fake {
            running: RefCell::new(vec![(11, "node", true)]),
            ..Fake::default()
        };
        scope().end(&system);
        assert_eq!(*system.signals.borrow(), [("TERM", Duration::ZERO)]);
        assert_eq!(*system.reported.borrow(), [(vec![11], vec![])]);
    }

    #[test]
    fn an_empty_scope_is_left_alone_and_an_unlisted_one_is_still_ended() {
        let empty = Fake::default();
        scope().end(&empty);
        assert!(empty.signals.borrow().is_empty() && empty.reported.borrow().is_empty());
        let unlisted = Fake {
            unlisted: true,
            ..Fake::default()
        };
        scope().end(&unlisted);
        assert_eq!(
            *unlisted.signals.borrow(),
            [("TERM", Duration::ZERO), ("KILL", GRACE)]
        );
    }
}
