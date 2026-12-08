//! macOS keeps an unlinked file's blocks until its last descriptor closes. Directory sweeps
//! cannot find these logs. A detached test helper can keep writing one for hours after its
//! worker exits. This checks the regular own-output pass. Under disk pressure the shared
//! detector in `crate::unlinked_files` checks all descriptors.
use gitoodo_core::autoclean::guard;
use gitoodo_core::autoclean::system::{Cmd, Host, System as _};
use gitoodo_core::{logging::run, work_key};
use nix::sys::signal::{Signal, kill};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

/// lsof -F0 ends each process/file record with NUL + newline. Parse per file: evidence
/// from stdout must never be combined with a different descriptor's link count or path.
fn writers(output: &str) -> BTreeMap<u32, PathBuf> {
    let mut found = BTreeMap::new();
    let mut orphan = None;
    for record in output.split("\0\n") {
        let fields: Vec<_> = record.split('\0').collect();
        if let Some(pid) = fields[0].strip_prefix('p') {
            orphan = pid.parse::<u32>().ok().filter(|_| fields.contains(&"R1"));
        } else if let Some(pid) = orphan
            && matches!(fields[0], "f1" | "f2")
            && fields.contains(&"tREG")
            && fields.contains(&"k0")
            && (fields.contains(&"aw") || fields.contains(&"au"))
            && let Some(path) = fields.iter().find_map(|f| f.strip_prefix('n'))
        {
            found.insert(pid, PathBuf::from(path));
        }
    }
    found
}

fn deleted_logs() -> BTreeMap<u32, PathBuf> {
    let uid = nix::unistd::geteuid().to_string();
    let cmd = Cmd::new(
        Path::new("/usr/sbin/lsof"),
        &["-nP", "-a", "-u", &uid, "-d", "1,2", "+L1", "-F0pRfatkn"],
        Path::new("/"),
        Duration::from_secs(10),
    );
    Host.run(&cmd).ok().map(writers).unwrap_or_default()
}

#[derive(Debug, PartialEq, Eq)]
struct Worker {
    issue: String,
    run: String,
    started: i64,
}

/// Read only candidates' real environment entries. Never log the environment or arguments.
fn worker(pid: Pid) -> Option<Worker> {
    let mut sys = System::new();
    sys.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[pid]),
        true,
        ProcessRefreshKind::nothing().with_environ(UpdateKind::Always),
    );
    let process = sys.process(pid)?;
    if process.parent() != Some(Pid::from_u32(1)) {
        return None;
    }
    let env = |name: &str| {
        process
            .environ()
            .iter()
            .filter_map(|s| s.to_str())
            .find_map(|s| {
                let (key, value) = s.split_once('=')?;
                (key == name).then_some(value)
            })
    };
    let run = env(run::RUN_ID_ENV)?;
    if env(super::super::SATELLITE_ENV) != Some("1") || !run::is_run_id(run) {
        return None;
    }
    Some(Worker {
        issue: work_key::env_key_from(env(work_key::WORK_ENV), env(work_key::ISSUE_ENV))?,
        run: run.to_owned(),
        started: i64::try_from(process.start_time())
            .ok()
            .filter(|s| *s > 0)?,
    })
}

pub(super) fn sweep(can_end: impl Fn(&str, i64, &Path) -> bool) -> bool {
    let mut sent = BTreeMap::new();
    let tmp = std::fs::canonicalize(std::env::temp_dir()).ok();
    for signal in [Signal::SIGTERM, Signal::SIGKILL] {
        for (number, path) in deleted_logs() {
            let Some(root) = [Some(Path::new("/private/tmp")), tmp.as_deref()]
                .into_iter()
                .flatten()
                .find(|r| path.starts_with(r))
            else {
                continue;
            };
            // An unlinked stdout alone can mean normal log rotation. The entire log
            // directory must have disappeared, as happens to an ended test's scratchpad.
            if !path
                .parent()
                .is_some_and(|p| matches!(p.try_exists(), Ok(false)))
                || guard::kept(&path, root)
            {
                continue;
            }
            let pid = Pid::from_u32(number);
            let Some(owner) = worker(pid) else { continue };
            if signal == Signal::SIGKILL && sent.get(&number) != Some(&owner) {
                continue;
            }
            if !can_end(&owner.issue, owner.started, &path) {
                continue;
            }
            let Ok(raw) = i32::try_from(number) else {
                continue;
            };
            if raw > 1 && kill(nix::unistd::Pid::from_raw(raw), signal).is_ok() {
                tracing::info!(event = "satellite.unlinked_writer", pid = number, run_id = %owner.run, ?signal, "stopped an orphan holding a deleted worker log");
                sent.insert(number, owner);
            }
        }
        if sent.is_empty() {
            break;
        }
        if signal == Signal::SIGTERM {
            std::thread::sleep(Duration::from_secs(5));
        }
    }
    !sent.is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rechecks_ownership_before_stopping_a_stubborn_writer() {
        use std::process::{Command, Stdio};
        // The helper uses this test executable: macOS hides system binaries' environments.
        if std::env::var_os("GITOODO_TEST_DETACHED_WRITER").is_some() {
            std::thread::sleep(Duration::from_secs(60));
            return;
        }
        let owned = tempfile::tempdir().unwrap();
        let log_dir = owned.path().join("scratch");
        std::fs::create_dir(&log_dir).unwrap();
        let log = log_dir.join("log");
        let run = run::new_run_id();
        let key = format!("fixture/a/b#{run}");
        // The intermediate shell exits, leaving a detached helper that ignores TERM.
        let output = Command::new("/bin/sh")
            .arg("-c")
            .arg(r#"trap '' TERM; "$2" rechecks_ownership_before_stopping_a_stubborn_writer > "$1" 2>&1 & echo $!"#)
            .arg("fixture")
            .arg(&log)
            .arg(std::env::current_exe().unwrap())
            .env("GITOODO_TEST_DETACHED_WRITER", "1")
            .env(super::super::super::SATELLITE_ENV, "1")
            .env(run::RUN_ID_ENV, &run)
            .env(work_key::WORK_ENV, &key)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert!(output.status.success());
        let pid: u32 = std::str::from_utf8(&output.stdout)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        let matches_fixture = |candidate: &str, _: i64, _: &Path| candidate == key;
        for _ in 0..50 {
            if worker(Pid::from_u32(pid)).is_some_and(|p| p.issue == key) {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        assert_eq!(
            worker(Pid::from_u32(pid)).map(|p| p.issue),
            Some(key.clone())
        );
        assert!(!sweep(matches_fixture), "linked output");
        std::fs::remove_file(&log).unwrap();
        assert!(!sweep(matches_fixture), "log rotation keeps its directory");
        std::fs::remove_dir(&log_dir).unwrap();
        assert!(!sweep(|_, _, _| false), "the run is still held");
        assert!(sweep(matches_fixture));
        for _ in 0..50 {
            if !deleted_logs().contains_key(&pid) {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        panic!("ended helper still holds the unlinked output");
    }

    #[test]
    fn only_a_detached_writer_of_a_deleted_regular_output_is_selected() {
        let output = "p9\0R1\0\nf1\0aw\0tREG\0k0\0n/private/tmp/log\0\np10\0R7\0\nf1\0aw\0tREG\0k0\0n/private/tmp/active\0\np11\0R1\0\nf1\0ar\0tREG\0k0\0n/private/tmp/read\0\nf2\0aw\0tREG\0k1\0n/private/tmp/live\0\n";
        assert_eq!(
            writers(output),
            BTreeMap::from([(9, PathBuf::from("/private/tmp/log"))])
        );
    }
}
