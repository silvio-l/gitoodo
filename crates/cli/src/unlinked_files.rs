//! Large files with no remaining directory entry still occupy space while a process holds them.
use gitoodo_core::autoclean::guard;
use gitoodo_core::hygiene::{disk, status::UnlinkedFile};
use gitoodo_core::logging::{run, timeline};
use gitoodo_core::work_key;
use nix::sys::signal::{Signal, kill};
use std::collections::{BTreeMap, HashSet};
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::time::Duration;
use sysinfo::{Pid, ProcessRefreshKind, ProcessStatus, ProcessesToUpdate, System, UpdateKind};

/// Smaller files are unlikely to account for a low-disk warning.
const MIN_BYTES: u64 = 100 << 20;
const GRACE: Duration = Duration::from_secs(10);

struct File {
    info: UnlinkedFile,
    path: Option<PathBuf>,
}

fn finding(pid: u32, process: String, bytes: u64, path: Option<PathBuf>) -> File {
    File {
        info: UnlinkedFile {
            pid,
            process,
            bytes,
            run_id: None,
            issue: None,
        },
        path: path.filter(|p| p.is_absolute()),
    }
}

#[cfg(target_os = "linux")]
fn files(device: u64) -> Vec<File> {
    use std::os::unix::ffi::{OsStrExt as _, OsStringExt as _};

    let Ok(procs) = std::fs::read_dir("/proc") else {
        return Vec::new();
    };
    let uid = nix::unistd::geteuid().as_raw();
    let mut found = Vec::new();
    for proc in procs.flatten() {
        let Some(pid) = proc.file_name().to_str().and_then(|s| s.parse().ok()) else {
            continue;
        };
        let dir = proc.path();
        if !dir.metadata().is_ok_and(|m| m.uid() == uid) {
            continue;
        }
        let Ok(fds) = std::fs::read_dir(dir.join("fd")) else {
            continue;
        };
        let mut inodes = HashSet::new();
        for fd in fds.flatten() {
            let path = fd.path();
            let Ok(meta) = path.metadata() else { continue };
            if !meta.is_file()
                || meta.nlink() != 0
                || meta.len() < MIN_BYTES
                || meta.dev() != device
                || !inodes.insert(meta.ino())
            {
                continue;
            }
            let name = std::fs::read_to_string(dir.join("comm")).unwrap_or_default();
            let deleted = std::fs::read_link(path).ok().and_then(|p| {
                let name = p.as_os_str().as_bytes().strip_suffix(b" (deleted)")?;
                Some(PathBuf::from(std::ffi::OsString::from_vec(name.to_vec())))
            });
            found.push(finding(
                pid,
                name.trim_end().to_owned(),
                meta.len(),
                deleted,
            ));
        }
    }
    found
}

#[cfg(target_os = "macos")]
fn files(device: u64) -> Vec<File> {
    use gitoodo_core::autoclean::system::{Cmd, Host, Ran, System as _};
    let uid = nix::unistd::geteuid().to_string();
    let cmd = Cmd::new(
        Path::new("/usr/sbin/lsof"),
        &[
            "-nP",
            "-a",
            "-u",
            &uid,
            "+L1",
            "-s",
            "+c",
            "0",
            "-F0pcftDskin",
        ],
        Path::new("/"),
        GRACE,
    );
    // lsof may return 1 with usable records, for instance when a process exits during the scan.
    match Host.run(&cmd) {
        Ran::Exited {
            code: 0 | 1,
            stdout,
        } => parse_lsof(&stdout, device),
        _ => Vec::new(),
    }
}

#[cfg(any(test, target_os = "macos"))]
fn parse_lsof(output: &str, device: u64) -> Vec<File> {
    let mut found = Vec::new();
    let mut holder = None;
    let mut seen = HashSet::new();
    // With -F0, fields end with NUL and each process or file record ends with NUL + newline.
    for record in output.split("\0\n") {
        let field = |key| record.split('\0').find_map(|s| s.strip_prefix(key));
        if let Some(pid) = field('p') {
            holder = pid.parse::<u32>().ok().zip(field('c'));
        } else if let Some((pid, name)) = holder
            && field('f').is_some_and(|fd| fd.parse::<u32>().is_ok())
            && field('t') == Some("REG")
            && field('k') == Some("0")
            && field('D').and_then(|dev| u64::from_str_radix(dev.strip_prefix("0x")?, 16).ok())
                == Some(device)
            && let Some(bytes) = field('s').and_then(|s| s.parse::<u64>().ok())
            && bytes >= MIN_BYTES
            && let Some(inode) = field('i').and_then(|s| s.parse::<u64>().ok())
            && seen.insert((pid, inode))
        {
            found.push(finding(
                pid,
                name.to_owned(),
                bytes,
                field('n').map(PathBuf::from),
            ));
        }
    }
    found
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Holder {
    started: u64,
    issue: Option<String>,
    run_id: Option<String>,
    satellite: bool,
}

fn holders(pids: &[Pid]) -> BTreeMap<u32, Holder> {
    if pids.is_empty() {
        return BTreeMap::new();
    }
    let mut sys = System::new();
    sys.refresh_processes_specifics(
        ProcessesToUpdate::Some(pids),
        true,
        ProcessRefreshKind::nothing()
            .with_user(UpdateKind::Always)
            .with_environ(UpdateKind::Always),
    );
    let uid = nix::unistd::geteuid().as_raw();
    sys.processes()
        .iter()
        .filter(|(_, p)| !matches!(p.status(), ProcessStatus::Zombie | ProcessStatus::Dead))
        .filter(|(_, p)| p.start_time() > 0 && p.effective_user_id().is_some_and(|u| **u == uid))
        .map(|(pid, p)| {
            let env = |name| {
                p.environ().iter().filter_map(|s| s.to_str()).find_map(|s| {
                    let (key, value) = s.split_once('=')?;
                    (key == name).then_some(value)
                })
            };
            (
                pid.as_u32(),
                Holder {
                    started: p.start_time(),
                    issue: work_key::env_key_from(
                        env(work_key::WORK_ENV),
                        env(work_key::ISSUE_ENV),
                    ),
                    run_id: env(run::RUN_ID_ENV)
                        .filter(|s| run::is_run_id(s))
                        .map(str::to_owned),
                    satellite: env(crate::satellite::SATELLITE_ENV) == Some("1"),
                },
            )
        })
        .collect()
}

fn candidates(device: u64) -> (Vec<File>, BTreeMap<u32, Holder>) {
    let mut found = files(device);
    let pids: HashSet<_> = found.iter().map(|f| Pid::from_u32(f.info.pid)).collect();
    let holders = holders(&pids.into_iter().collect::<Vec<_>>());
    for file in &mut found {
        if let Some(holder) = holders.get(&file.info.pid) {
            file.info.issue.clone_from(&holder.issue);
            file.info.run_id.clone_from(&holder.run_id);
        }
    }
    (found, holders)
}

/// A log entry proves that the worker exited on this host. A missing or unreadable entry
/// leaves the process reportable. The process must have started before the recorded exit.
fn ended(
    log_dir: &Path,
    satellite: bool,
    holders: &BTreeMap<u32, Holder>,
) -> BTreeMap<(String, String), u64> {
    let wanted: HashSet<_> = holders
        .values()
        .filter(|h| h.satellite == satellite)
        .filter_map(|h| h.run_id.as_deref().zip(h.issue.as_deref()))
        .collect();
    if wanted.is_empty() {
        return BTreeMap::new();
    }
    let proc = if satellite { "satellite" } else { "dispatcher" };
    let logs: Vec<_> = timeline::log_files(log_dir)
        .into_iter()
        .filter(|p| {
            p.file_name()
                .and_then(|s| s.to_str())
                .is_some_and(|s| s.starts_with(proc))
        })
        .collect();
    let exits = timeline::read_files(&logs, |line| {
        line.proc == proc
            && match line.event.as_str() {
                "satellite.worker_exit" => satellite,
                "dispatch.local_worker_exit" => !satellite,
                "dispatch.worker_exit" => {
                    !satellite
                        && line
                            .ctx
                            .get("host_lost")
                            .and_then(serde_json::Value::as_bool)
                            == Some(false)
                }
                _ => false,
            }
            && line
                .run_id
                .as_deref()
                .zip(line.issue.as_deref())
                .is_some_and(|key| wanted.contains(&key))
    });
    let mut latest = BTreeMap::new();
    for line in exits {
        if let (Some(run), Some(issue), Ok(at)) =
            (line.run_id, line.issue, u64::try_from(line.at / 1000))
        {
            let stamp = latest.entry((run, issue)).or_insert(0);
            *stamp = (*stamp).max(at);
        }
    }
    latest
}

fn signal(file: &UnlinkedFile, how: Signal) -> bool {
    let pid = file.pid;
    let Ok(raw) = i32::try_from(pid) else {
        return false;
    };
    if raw <= 1 || pid == std::process::id() {
        return false;
    }
    match kill(nix::unistd::Pid::from_raw(raw), how) {
        Ok(()) => {
            tracing::info!(event = "autoclean.unlinked_holder", pid, process = %file.process,
                bytes = file.bytes, issue = file.issue.as_deref(), run_id = file.run_id.as_deref(),
                signal = ?how, "signalled a holder of a deleted file from an ended worker");
            true
        }
        Err(err) => {
            tracing::debug!(event = "autoclean.unlinked_signal_failed", pid, signal = ?how, error = %err);
            false
        }
    }
}

fn stop_holders(
    found: &[File],
    can_end: &impl Fn(&str, Option<&Path>) -> bool,
    how: Signal,
    eligible: impl Fn(u32) -> bool,
) -> HashSet<u32> {
    let mut by_pid = BTreeMap::<_, Vec<_>>::new();
    for file in found {
        by_pid.entry(file.info.pid).or_default().push(file);
    }
    let mut sent = HashSet::new();
    for (pid, files) in by_pid {
        if eligible(pid)
            && let Some(issue) = files[0].info.issue.as_deref()
            && files.iter().all(|f| {
                let path = f.path.as_deref();
                path.is_none_or(|p| !guard::kept(p, Path::new("/"))) && can_end(issue, path)
            })
            && signal(&files[0].info, how)
        {
            sent.insert(pid);
        }
    }
    sent
}

fn inspect(
    volume: &Path,
    log_dir: Option<&Path>,
    satellite: bool,
    can_end: impl Fn(&str, Option<&Path>) -> bool,
) -> (bool, Vec<UnlinkedFile>) {
    let Some(device) = volume
        .ancestors()
        .find_map(|p| p.metadata().ok().map(|m| m.dev()))
    else {
        return (false, Vec::new());
    };
    let (mut found, owners) = candidates(device);
    let exits = log_dir.map_or_else(BTreeMap::new, |p| ended(p, satellite, &owners));
    // Reading rotated logs can take long enough for a PID to be reused. Refresh its
    // identity before signalling and again before escalating.
    let pids: Vec<_> = owners.keys().copied().map(Pid::from_u32).collect();
    let current = if exits.is_empty() {
        BTreeMap::new()
    } else {
        holders(&pids)
    };
    let terminated = stop_holders(&found, &can_end, Signal::SIGTERM, |pid| {
        let Some(owner) = owners
            .get(&pid)
            .filter(|o| o.satellite == satellite && current.get(&pid) == Some(*o))
        else {
            return false;
        };
        owner
            .run_id
            .as_ref()
            .zip(owner.issue.as_ref())
            .is_some_and(|(run, issue)| {
                exits
                    .get(&(run.clone(), issue.clone()))
                    .is_some_and(|at| *at >= owner.started)
            })
    });
    let changed = !terminated.is_empty();
    if changed {
        std::thread::sleep(GRACE);
        let (remaining, current) = candidates(device);
        let killed = stop_holders(&remaining, &can_end, Signal::SIGKILL, |pid| {
            terminated.contains(&pid) && current.get(&pid) == owners.get(&pid)
        });
        found = if killed.is_empty() {
            remaining
        } else {
            // Let the kernel close the killed processes' descriptors before measuring again.
            std::thread::sleep(Duration::from_millis(100));
            candidates(device).0
        };
    }
    found.sort_unstable_by_key(|file| (std::cmp::Reverse(file.info.bytes), file.info.pid));
    (changed, found.into_iter().map(|file| file.info).collect())
}

pub(crate) fn pressure(
    volume: &Path,
    satellite: bool,
    can_end: impl Fn(&str, Option<&Path>) -> bool,
) -> (u64, Vec<UnlinkedFile>) {
    let before = disk::space(volume);
    let logs = gitoodo_core::paths::log_dir().ok();
    let (signalled, found) = inspect(volume, logs.as_deref(), satellite, can_end);
    let freed = if signalled {
        before
            .zip(disk::space(volume))
            .map_or(0, |(before, after)| after.free.saturating_sub(before.free))
    } else {
        0
    };
    (freed, found)
}

#[cfg(test)]
mod tests;
