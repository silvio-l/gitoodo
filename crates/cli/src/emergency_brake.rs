//! The emergency brake (#2997, part of #2987): a process of a Gitoodo run ends at once, while
//! its worker still runs, when it
//!
//! * holds deleted but open files of more than [`DELETED_OPEN_BYTES`] (a stuck test server whose
//!   log was deleted keeps the disk full until it ends), or
//! * writes a file that grows by [`GROWTH_BYTES`] within [`GROWTH_WINDOW_SECS`].
//!
//! A process of a run is one that carries the worker's marker (`GITOODO_WORKER_ID`) or whose temp
//! folder (`TMPDIR`, set per run) lies below the run folders. A person's process has neither and
//! stays, as do apps, system programs, Gitoodo and this process's ancestors (the protection of
//! `orphan_watch`). `SIGKILL` at once: such a process fills the disk while it is asked.
//!
//! Each stop is logged as `worker.emergency_stop` (run, PID, program, reason, freed bytes) and
//! recorded for the run's card (`gitoodo_core::emergency_stop`).
//!
//! Measuring: Linux reads `/proc/<pid>/fd` and takes the allocated size (a sparse file counts
//! what it occupies); macOS has no such view and reads `lsof`, which names the apparent size.

use crate::orphan_watch::{Process, own_line, processes, protected, run_folder, signal};
#[cfg(not(target_os = "linux"))]
use gitoodo_core::autoclean::system::{Cmd, Host, Ran, System as _};
use gitoodo_core::emergency_stop::{
    DELETED_OPEN_BYTES, EmergencyStop, GROWTH_BYTES, GROWTH_WINDOW_SECS,
};
use nix::sys::signal::Signal;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// The limits; tests use small ones.
#[derive(Clone, Copy)]
pub struct Limits {
    pub deleted: u64,
    pub growth: u64,
    pub window: Duration,
}

pub const LIMITS: Limits = Limits {
    deleted: DELETED_OPEN_BYTES,
    growth: GROWTH_BYTES,
    window: Duration::from_secs(GROWTH_WINDOW_SECS),
};

/// A regular file a process holds open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Held {
    pub pid: u32,
    /// Names the file for this process (device and inode, else descriptor and path).
    pub key: String,
    pub path: PathBuf,
    pub size: u64,
    pub deleted: bool,
}

/// Sizes seen before: (process ID, start, file key) → (time, size) samples.
#[derive(Default)]
pub struct History {
    samples: HashMap<(u32, u64, String), Vec<(Instant, u64)>>,
    seen: HashSet<(u32, u64)>,
}

/// The file in the state folder that carries [`History`] from one look to the next: each look
/// runs in a short-lived process of its own (`orphan_watch::tick`).
const HISTORY_FILE: &str = "emergency-brake.json";

/// [`History`] on disk. An `Instant` means nothing in another process, so each sample keeps its
/// age in milliseconds at `saved`, the wall clock time of the write.
#[derive(Default, serde::Serialize, serde::Deserialize)]
struct Stored {
    saved: u64,
    samples: Vec<StoredFile>,
    seen: Vec<(u32, u64)>,
}

/// Process ID, start, file key, and the samples as (age in milliseconds, size).
type StoredFile = (u32, u64, String, Vec<(u64, u64)>);

fn wall_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

impl History {
    /// The history the previous look left in `path`; empty when there is none or it cannot be
    /// read (the next look starts afresh, as after a restart).
    pub fn load(path: &Path) -> Self {
        let Some(stored) = std::fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Stored>(&bytes).ok())
        else {
            return Self::default();
        };
        let now = Instant::now();
        let since = wall_ms().saturating_sub(stored.saved);
        let mut history = Self::default();
        for (pid, started, key, list) in stored.samples {
            let list: Vec<(Instant, u64)> = list
                .into_iter()
                .filter_map(|(age, size)| {
                    let back = Duration::from_millis(age.saturating_add(since));
                    Some((now.checked_sub(back)?, size))
                })
                .collect();
            if !list.is_empty() {
                history.samples.insert((pid, started, key), list);
            }
        }
        history.seen = stored.seen.into_iter().collect();
        history
    }

    /// Writes the history to `path` (through a temporary file, so a reader never sees half).
    pub fn save(&self, path: &Path) {
        let now = Instant::now();
        let stored = Stored {
            saved: wall_ms(),
            samples: self
                .samples
                .iter()
                .map(|((pid, started, key), list)| {
                    let list = list
                        .iter()
                        .map(|(t, size)| {
                            let age = now.saturating_duration_since(*t).as_millis();
                            (u64::try_from(age).unwrap_or(u64::MAX), *size)
                        })
                        .collect();
                    (*pid, *started, key.clone(), list)
                })
                .collect(),
            seen: self.seen.iter().copied().collect(),
        };
        let Ok(bytes) = serde_json::to_vec(&stored) else {
            return;
        };
        let part = path.with_extension("json.part");
        if std::fs::write(&part, bytes).is_ok() && std::fs::rename(&part, path).is_err() {
            let _ = std::fs::remove_file(&part);
        }
    }
}

/// One look of the service's `gitoodo process-watch`: the history of the previous look from the
/// state folder, the look, the history back.
pub fn look_once() {
    let root = gitoodo_core::autoclean::run_tmp::root();
    let Ok(state) = gitoodo_core::paths::state_dir() else {
        return;
    };
    let path = state.join(HISTORY_FILE);
    let mut history = History::load(&path);
    let _ = check(&root, &LIMITS, &mut history, true);
    history.save(&path);
}

/// The processes of a run: their marker or temp folder says so.
fn of_a_run(all: &BTreeMap<u32, Process>, root: &Path) -> Vec<u32> {
    let spare = own_line(all);
    all.iter()
        .filter(|(pid, p)| !spare.contains(pid) && !protected(p))
        .filter(|(_, p)| {
            p.marker.is_some()
                || p.tmp
                    .as_deref()
                    .is_some_and(|t| run_folder(t, root).is_some())
        })
        .map(|(pid, _)| *pid)
        .collect()
}

#[cfg(target_os = "linux")]
fn held_by(pids: &[u32]) -> Vec<Held> {
    use std::os::unix::fs::MetadataExt as _;
    let mut found = Vec::new();
    for pid in pids {
        for fd in std::fs::read_dir(format!("/proc/{pid}/fd"))
            .into_iter()
            .flatten()
            .flatten()
        {
            let Ok(link) = std::fs::read_link(fd.path()) else {
                continue;
            };
            let Ok(meta) = std::fs::metadata(fd.path()) else {
                continue;
            };
            if !meta.is_file() {
                continue;
            }
            let text = link.to_string_lossy().into_owned();
            let (plain, deleted) = text
                .strip_suffix(" (deleted)")
                .map_or((text.as_str(), false), |t| (t, true));
            found.push(Held {
                pid: *pid,
                key: format!("{}:{}", meta.dev(), meta.ino()),
                path: PathBuf::from(plain),
                // A sparse file counts what it occupies.
                size: meta.len().min(meta.blocks().saturating_mul(512)),
                deleted,
            });
        }
    }
    found
}

#[cfg(not(target_os = "linux"))]
fn held_by(pids: &[u32]) -> Vec<Held> {
    let mut found = Vec::new();
    if pids.is_empty() {
        return found;
    }
    let list = pids
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(",");
    let cmd = Cmd::new(
        Path::new("/usr/sbin/lsof"),
        &["-nP", "-w", "+L", "-p", &list, "-Fpftskn"],
        Path::new("/"),
        Duration::from_secs(20),
    );
    // `lsof` exits with 1 when it could not read something; what it listed holds.
    let Ran::Exited { stdout, .. } = Host.run(&cmd) else {
        return found;
    };
    let mut pid = None;
    let mut fd = String::new();
    let (mut regular, mut size, mut links) = (false, 0_u64, 1_i64);
    for line in stdout.lines() {
        let (tag, rest) = line.split_at(1.min(line.len()));
        match tag {
            "p" => pid = rest.parse::<u32>().ok(),
            "f" => {
                fd = rest.to_owned();
                (regular, size, links) = (false, 0, 1);
            }
            "t" => regular = rest == "REG",
            "s" => size = rest.parse().unwrap_or(0),
            "k" => links = rest.parse().unwrap_or(1),
            "n" => {
                if let (Some(pid), true) = (
                    pid,
                    regular && fd.chars().next().is_some_and(|c| c.is_ascii_digit()),
                ) {
                    found.push(Held {
                        pid,
                        key: format!("{fd} {rest}"),
                        path: PathBuf::from(rest),
                        size,
                        deleted: links < 1,
                    });
                }
            }
            _ => {}
        }
    }
    found
}

/// What the files of one process say.
struct Verdict {
    reason: &'static str,
    freed: u64,
    /// A file that grew, to remove when it lies in the run folder.
    grown: Option<PathBuf>,
}

fn judge(
    pid: u32,
    p: &Process,
    files: &[&Held],
    limits: &Limits,
    history: &mut History,
    now: Instant,
) -> Option<Verdict> {
    let id = (pid, p.started);
    let seen_before = history.seen.contains(&id);
    let young = p.started != 0
        && std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .is_ok_and(|n| n.as_secs().saturating_sub(p.started) < limits.window.as_secs());
    let mut deleted_total = 0_u64;
    let mut seen_keys = HashSet::new();
    let mut growing: Option<(&Held, u64)> = None;
    for f in files {
        if !seen_keys.insert(&f.key) {
            continue;
        }
        if f.deleted {
            deleted_total = deleted_total.saturating_add(f.size);
        }
        let samples = history
            .samples
            .entry((pid, p.started, f.key.clone()))
            .or_default();
        if samples.is_empty() {
            // A file first seen in a process that started within the window, or that was
            // watched before, began small.
            let first = if seen_before || young { 0 } else { f.size };
            samples.push((now.checked_sub(limits.window).unwrap_or(now), first));
        }
        samples.retain(|(t, _)| now.duration_since(*t) <= limits.window);
        let base = samples.first().map_or(f.size, |(_, s)| *s);
        samples.push((now, f.size));
        let grew = f.size.saturating_sub(base);
        if grew >= limits.growth && growing.is_none_or(|(_, g)| grew > g) {
            growing = Some((f, grew));
        }
    }
    if deleted_total > limits.deleted {
        return Some(Verdict {
            reason: "deleted_open",
            freed: deleted_total,
            grown: None,
        });
    }
    growing.map(|(f, _)| Verdict {
        reason: "growing",
        freed: 0,
        grown: (!f.deleted).then(|| f.path.clone()),
    })
}

/// One look: ends what breaks a limit and records it. `record` writes the card's note into the
/// state folder. Returns the process IDs it ended.
pub fn check(root: &Path, limits: &Limits, history: &mut History, record: bool) -> Vec<u32> {
    let mut system = sysinfo::System::new();
    let all = processes(&mut system);
    let pids = of_a_run(&all, root);
    let files = held_by(&pids);
    let now = Instant::now();
    let mut by_pid: BTreeMap<u32, Vec<&Held>> = BTreeMap::new();
    for f in &files {
        by_pid.entry(f.pid).or_default().push(f);
    }
    let mut ended = Vec::new();
    for (pid, held) in by_pid {
        let Some(p) = all.get(&pid) else { continue };
        let verdict = judge(pid, p, &held, limits, history, now);
        history.seen.insert((pid, p.started));
        let Some(mut verdict) = verdict else { continue };
        if !signal(pid, Signal::SIGKILL) {
            continue;
        }
        if let Some(path) = verdict.grown.as_ref()
            && run_folder(path, root).is_some()
            && std::fs::symlink_metadata(path).is_ok_and(|m| m.is_file())
        {
            let size = std::fs::metadata(path).map_or(0, |m| m.len());
            if std::fs::remove_file(path).is_ok() {
                verdict.freed = size;
            }
        }
        let folder = p
            .tmp
            .as_deref()
            .and_then(|t| run_folder(t, root))
            .or_else(|| p.cwd.as_deref().and_then(|c| run_folder(c, root)))
            .map(|f| {
                f.file_name()
                    .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
            })
            .unwrap_or_default();
        #[cfg(not(test))]
        let _ = gitoodo_core::logging::init_service("emergency-brake");
        tracing::warn!(
            event = "worker.emergency_stop",
            run = folder,
            pid,
            program = %p.name,
            reason = verdict.reason,
            freed = verdict.freed,
            "ended a process of a run that filled the disk"
        );
        if record
            && !folder.is_empty()
            && let Ok(state) = gitoodo_core::paths::state_dir()
        {
            let at = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0));
            gitoodo_core::emergency_stop::record(
                &state,
                &folder,
                EmergencyStop {
                    program: p.name.clone(),
                    reason: verdict.reason.to_owned(),
                    freed: verdict.freed,
                    at,
                },
            );
        }
        ended.push(pid);
    }
    history
        .samples
        .retain(|(pid, started, _), _| all.get(pid).is_some_and(|p| p.started == *started));
    history
        .seen
        .retain(|(pid, started)| all.get(pid).is_some_and(|p| p.started == *started));
    ended
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::orphan_watch::{MARKER_ENV, tests::sleeper};
    use std::io::Write as _;
    use std::process::{Child, Command, Stdio};

    /// Each look runs in a process of its own: the samples of the one before come from the file,
    /// with their age kept.
    #[test]
    fn the_history_carries_over_to_the_next_looks_process() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(HISTORY_FILE);
        let mut history = History::default();
        let before = Instant::now().checked_sub(Duration::from_secs(30)).unwrap();
        history
            .samples
            .insert((7, 100, "k".to_owned()), vec![(before, 5)]);
        history.seen.insert((7, 100));
        history.save(&path);
        let back = History::load(&path);
        assert_eq!(back.seen, history.seen);
        let (when, size) = back.samples[&(7, 100, "k".to_owned())][0];
        assert_eq!(size, 5);
        let age = Instant::now().duration_since(when);
        assert!(
            age >= Duration::from_secs(29) && age < Duration::from_secs(40),
            "{age:?}"
        );
        assert!(
            History::load(&dir.path().join("none.json"))
                .samples
                .is_empty()
        );
    }

    /// Both tests look at every process of the user, so they take turns.
    static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());

    /// Small limits, real data: the measurement is the same as with the real ones.
    const SMALL: Limits = Limits {
        deleted: 1 << 20,
        growth: 1 << 20,
        window: Duration::from_secs(600),
    };

    /// Only the deleted-files limit counts.
    const ONLY_DELETED: Limits = Limits {
        growth: u64::MAX,
        ..SMALL
    };

    /// A process that holds `file` open (descriptor 3) and sleeps; `delete` removes the name
    /// first, `bytes` are written before. `worker`: carries a worker's marker.
    fn holder(file: &Path, bytes: usize, delete: bool, worker: bool) -> Child {
        let script = format!(
            "exec 3<>\"$1\"; {} {} exec \"$2\" 60",
            if delete { "rm \"$1\";" } else { "" },
            if bytes > 0 {
                format!("head -c {bytes} /dev/zero >&3;")
            } else {
                String::new()
            }
        );
        let mut cmd = Command::new("/bin/sh");
        cmd.arg("-c")
            .arg(script)
            .arg("fixture")
            .arg(file)
            .arg(sleeper())
            .stdin(Stdio::null())
            .env_remove(MARKER_ENV);
        if worker {
            cmd.env(MARKER_ENV, format!("brake-{}", std::process::id()));
        }
        cmd.spawn().unwrap()
    }

    /// Waits until `sh` became the sleeper that holds the data.
    fn settle(child: &Child) {
        let pid = child.id();
        for _ in 0..100 {
            let all = processes(&mut sysinfo::System::new());
            if all.get(&pid).is_some_and(|p| {
                p.name.contains("sleep") && p.marker.is_some() || p.name.contains("sleep")
            }) {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        std::thread::sleep(Duration::from_millis(300));
    }

    fn gone(child: &mut Child) -> bool {
        for _ in 0..60 {
            if child.try_wait().unwrap().is_some() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        false
    }

    #[test]
    fn a_runs_process_with_big_deleted_open_files_ends_and_a_persons_stays() {
        let _turn = TURN
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap().join("runs");
        std::fs::create_dir_all(&root).unwrap();
        let big = 3 << 20;
        let mut run = holder(&dir.path().join("a"), big, true, true);
        let mut small = holder(&dir.path().join("b"), 1000, true, true);
        let mut person = holder(&dir.path().join("c"), big, true, false);
        for c in [&run, &small, &person] {
            settle(c);
        }

        let ended = check(&root, &ONLY_DELETED, &mut History::default(), false);

        let result = (
            ended.contains(&run.id()),
            gone(&mut run),
            small.try_wait().unwrap().is_none(),
            person.try_wait().unwrap().is_none(),
        );
        for c in [&mut small, &mut person] {
            let _ = c.kill();
            let _ = c.wait();
        }
        assert!(
            result.0 && result.1,
            "the process with big deleted files ends"
        );
        assert!(result.2, "small deleted files stay");
        assert!(result.3, "a person's process with the same file stays");
    }

    #[test]
    fn a_file_that_grows_too_fast_ends_its_process_and_goes_with_it() {
        let _turn = TURN
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap().join("runs");
        std::fs::create_dir_all(&root).unwrap();
        let (mine, theirs) = (root.join("aaaaaaaaaaaa-file"), dir.path().join("p"));
        let mut run = holder(&mine, 0, false, true);
        let mut person = holder(&theirs, 0, false, false);
        settle(&run);
        settle(&person);
        let mut history = History::default();
        assert!(check(&root, &SMALL, &mut history, false).is_empty());

        for file in [&mine, &theirs] {
            let mut f = std::fs::OpenOptions::new().append(true).open(file).unwrap();
            f.write_all(&vec![0_u8; 3 << 20]).unwrap();
        }
        let ended = check(&root, &SMALL, &mut history, false);

        let result = (
            ended.contains(&run.id()),
            gone(&mut run),
            person.try_wait().unwrap().is_none(),
            mine.exists(),
        );
        let _ = person.kill();
        let _ = person.wait();
        assert!(
            result.0 && result.1,
            "the fast growing file ends its process"
        );
        assert!(result.2, "a person's process stays");
        assert!(!result.3, "the file in the run folder is removed");
    }
}
