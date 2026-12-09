//! #2995: a run folder goes only after its processes ended. A daemon (`setsid`, `--daemonize`)
//! that a worker left in the run's temp folder keeps its working folder and open files there; the
//! folder removed under it leaves a server that writes into a deleted log for hours (#2987, case
//! 1). So before a run folder is removed, the processes working in it or holding a file in it
//! are ended: `SIGTERM`, then `SIGKILL`.
//!
//! The rule is as narrow as the worker's end (`worker_reap`): only processes of this user whose
//! parent is the init system (a person's shell, editor or terminal child has a parent), never
//! a program from an app or the system, never Gitoodo, never this process or its ancestors.
//! The folder is matched by its path as it is now, so a folder that was renamed is found under
//! its new name. Every ended process is logged with the run, its ID, its program and the reason.

use std::path::Path;

/// One process that was ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ended {
    pub pid: u32,
    pub name: String,
    pub reason: &'static str,
}

/// Ends the orphaned processes working in `dir` or holding a file in it. Returns what it ended.
/// Blocking for a few seconds at most. Nothing on Windows (its workers run in a job that ends
/// with them).
pub fn end_users(dir: &Path, run: &str) -> Vec<Ended> {
    #[cfg(unix)]
    {
        unix::end_users(dir, run)
    }
    #[cfg(not(unix))]
    {
        let _ = (dir, run);
        Vec::new()
    }
}

#[cfg(unix)]
mod unix {
    use super::Ended;
    use crate::autoclean::system::{Cmd, Host, Ran, System as _};
    use nix::sys::signal::{Signal, kill};
    use nix::unistd::Pid;
    use std::collections::{BTreeMap, BTreeSet};
    use std::path::{Path, PathBuf};
    use std::time::{Duration, Instant};

    const GRACE: Duration = Duration::from_secs(5);

    struct Proc {
        parent: u32,
        name: String,
        exe: PathBuf,
    }

    /// Processes of this user, from `ps` (the same on macOS and Linux).
    fn table() -> BTreeMap<u32, Proc> {
        let uid = nix::unistd::geteuid().to_string();
        let cmd = Cmd::new(
            Path::new("/bin/ps"),
            &["-U", &uid, "-o", "pid=,ppid=,comm="],
            Path::new("/"),
            Duration::from_secs(10),
        );
        let Ran::Exited { stdout, .. } = Host.run(&cmd) else {
            return BTreeMap::new();
        };
        stdout
            .lines()
            .filter_map(|line| {
                let mut it = line.split_whitespace();
                let pid: u32 = it.next()?.parse().ok()?;
                let parent: u32 = it.next()?.parse().ok()?;
                let exe: PathBuf = it.collect::<Vec<_>>().join(" ").into();
                let name = exe.file_name()?.to_string_lossy().into_owned();
                Some((pid, Proc { parent, name, exe }))
            })
            .collect()
    }

    /// The processes with their working folder or an open file at or below `dir`, and why.
    fn holders(dir: &Path) -> BTreeMap<u32, &'static str> {
        let mut found = BTreeMap::new();
        #[cfg(target_os = "linux")]
        {
            for entry in std::fs::read_dir("/proc").into_iter().flatten().flatten() {
                let Some(pid) = entry
                    .file_name()
                    .to_str()
                    .and_then(|n| n.parse::<u32>().ok())
                else {
                    continue;
                };
                let base = entry.path();
                if std::fs::read_link(base.join("cwd")).is_ok_and(|c| c.starts_with(dir)) {
                    found.insert(pid, "working folder");
                } else if std::fs::read_dir(base.join("fd"))
                    .into_iter()
                    .flatten()
                    .flatten()
                    .filter_map(|f| std::fs::read_link(f.path()).ok())
                    .any(|p| p.starts_with(dir))
                {
                    found.insert(pid, "open file");
                }
            }
        }
        #[cfg(not(target_os = "linux"))]
        {
            let uid = nix::unistd::geteuid().to_string();
            let cmd = Cmd::new(
                Path::new("/usr/sbin/lsof"),
                &["-nP", "-w", "-a", "-u", &uid, "-Ffn"],
                Path::new("/"),
                Duration::from_secs(20),
            );
            // `lsof` exits with 1 when it could not read some process; what it listed holds.
            let Ran::Exited { stdout, .. } = Host.run(&cmd) else {
                return found;
            };
            let (mut pid, mut fd) = (None, String::new());
            for line in stdout.lines() {
                if let Some(n) = line.strip_prefix('p') {
                    pid = n.parse::<u32>().ok();
                } else if let Some(f) = line.strip_prefix('f') {
                    fd = f.to_owned();
                } else if let (Some(pid), Some(path)) = (pid, line.strip_prefix('n'))
                    && Path::new(path).starts_with(dir)
                {
                    let why = if fd == "cwd" {
                        "working folder"
                    } else {
                        "open file"
                    };
                    let slot = found.entry(pid).or_insert(why);
                    if why == "working folder" {
                        *slot = why;
                    }
                }
            }
        }
        found
    }

    fn init_like(table: &BTreeMap<u32, Proc>, parent: u32) -> bool {
        parent <= 1
            || table
                .get(&parent)
                .is_some_and(|p| matches!(p.name.as_str(), "systemd" | "init" | "launchd"))
    }

    fn protected(p: &Proc) -> bool {
        ["/Applications", "/System", "/usr/libexec", "/Library/Apple"]
            .iter()
            .any(|d| p.exe.starts_with(d))
            || p.name.to_ascii_lowercase().starts_with("gitoodo")
    }

    fn own_line(table: &BTreeMap<u32, Proc>) -> BTreeSet<u32> {
        let mut line = BTreeSet::new();
        let mut pid = std::process::id();
        while pid > 1 && line.insert(pid) {
            pid = table.get(&pid).map_or(0, |p| p.parent);
        }
        line
    }

    fn signal(pid: u32, signal: Signal) -> bool {
        i32::try_from(pid)
            .ok()
            .filter(|p| *p > 1)
            .is_some_and(|p| kill(Pid::from_raw(p), signal).is_ok())
    }

    pub fn end_users(dir: &Path, run: &str) -> Vec<Ended> {
        let mut ended: BTreeMap<u32, Ended> = BTreeMap::new();
        let mut termed = BTreeSet::new();
        let mut killed = BTreeSet::new();
        let deadline = Instant::now() + GRACE;
        loop {
            let table = table();
            let spare = own_line(&table);
            let mut targets: BTreeMap<u32, &'static str> = holders(dir)
                .into_iter()
                .filter(|(pid, _)| {
                    table.get(pid).is_some_and(|p| {
                        !spare.contains(pid) && init_like(&table, p.parent) && !protected(p)
                    })
                })
                .collect();
            // What an ended server started stays with it.
            loop {
                let more: Vec<u32> = table
                    .iter()
                    .filter(|(pid, p)| {
                        !targets.contains_key(pid)
                            && !spare.contains(pid)
                            && targets.contains_key(&p.parent)
                    })
                    .map(|(pid, _)| *pid)
                    .collect();
                if more.is_empty() {
                    break;
                }
                targets.extend(more.into_iter().map(|pid| (pid, "descendant")));
            }
            if targets.is_empty() {
                break;
            }
            let hard = Instant::now() >= deadline;
            for (pid, reason) in targets {
                let Some(p) = table.get(&pid) else { continue };
                let (sent, how) = if hard {
                    (&mut killed, Signal::SIGKILL)
                } else {
                    (&mut termed, Signal::SIGTERM)
                };
                if sent.insert(pid) && signal(pid, how) {
                    signal(pid, Signal::SIGCONT);
                    tracing::info!(
                        event = "autoclean.run_process_ended",
                        item = "A4",
                        run,
                        pid,
                        program = %p.name,
                        reason,
                        signal = %how,
                        "ended a process working in a run folder before its removal"
                    );
                    ended.entry(pid).or_insert(Ended {
                        pid,
                        name: p.name.clone(),
                        reason,
                    });
                }
            }
            if hard && killed.len() >= termed.len() {
                // One more look finds what died meanwhile; a survivor was killed above.
                std::thread::sleep(Duration::from_millis(200));
                if holders(dir).is_empty() || Instant::now() > deadline + GRACE {
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        ended.into_values().collect()
    }
}
