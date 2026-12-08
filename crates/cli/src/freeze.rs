//! Pausing and resuming a worker's whole process tree while the disk is critically full (#970):
//! the worker keeps its state and goes on where it stopped once space is back, instead of
//! losing its work to a kill or a full disk. Unix stops the processes (`SIGSTOP`/`SIGCONT`),
//! Windows suspends their threads. A process that is gone meanwhile is skipped.

use crate::nested_agents::Proc;

/// `root` and all its descendants in `procs`, `root` first, parents before children.
#[must_use]
pub fn tree(procs: &[Proc], root: u32) -> Vec<u32> {
    let mut out = vec![root];
    let mut next = 0;
    while let Some(&parent) = out.get(next) {
        next += 1;
        for p in procs {
            if p.ppid == parent && p.pid != parent && !out.contains(&p.pid) {
                out.push(p.pid);
            }
        }
    }
    out
}

/// Pauses (`pause`) or resumes the process tree below `root`. Returns the processes reached;
/// without a process list only `root` itself.
#[must_use]
pub fn set(root: u32, pause: bool) -> usize {
    let pids = crate::nested_agents::list().map_or_else(|| vec![root], |procs| tree(&procs, root));
    // Paused from the top so no parent starts a new child meanwhile; resumed from the bottom so
    // no parent finds a child still stopped.
    let ordered: Vec<u32> = if pause {
        pids
    } else {
        pids.into_iter().rev().collect()
    };
    signal(&ordered, pause)
}

#[cfg(unix)]
fn signal(pids: &[u32], pause: bool) -> usize {
    use nix::sys::signal::{Signal, kill};
    let sig = if pause {
        Signal::SIGSTOP
    } else {
        Signal::SIGCONT
    };
    pids.iter()
        .filter_map(|&p| i32::try_from(p).ok())
        .filter(|&p| kill(nix::unistd::Pid::from_raw(p), sig).is_ok())
        .count()
}

#[cfg(windows)]
fn signal(pids: &[u32], pause: bool) -> usize {
    if gitoodo_pipe_security::suspend_processes(pids, pause) > 0 {
        pids.len()
    } else {
        0
    }
}

#[cfg(not(any(unix, windows)))]
fn signal(_pids: &[u32], _pause: bool) -> usize {
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(pid: u32, ppid: u32) -> Proc {
        Proc {
            pid,
            ppid,
            name: String::new(),
        }
    }

    #[test]
    fn the_tree_holds_the_root_and_every_descendant_once() {
        let procs = [
            p(1, 0),
            p(10, 1),
            p(11, 10),
            p(12, 10),
            p(13, 11),
            p(20, 1),
            p(10, 10),
        ];
        assert_eq!(tree(&procs, 10), vec![10, 11, 12, 13]);
        assert_eq!(tree(&procs, 99), vec![99], "a gone root is only itself");
    }

    #[cfg(unix)]
    #[test]
    fn a_paused_tree_stops_until_resumed_and_a_gone_one_is_skipped() {
        use std::time::Duration;
        let mut child = std::process::Command::new("sh")
            .args(["-c", "sleep 30 & wait"])
            .spawn()
            .expect("sh");
        let pid = child.id();
        std::thread::sleep(Duration::from_millis(200));
        assert!(set(pid, true) >= 1);
        let state = |pid: u32| {
            String::from_utf8_lossy(
                &std::process::Command::new("ps")
                    .args(["-o", "stat=", "-p", &pid.to_string()])
                    .output()
                    .expect("ps")
                    .stdout,
            )
            .trim()
            .to_owned()
        };
        assert!(state(pid).starts_with('T'), "stopped: {}", state(pid));
        assert!(set(pid, false) >= 1);
        assert!(!state(pid).starts_with('T'), "running: {}", state(pid));
        let all = crate::nested_agents::list().map_or_else(|| vec![pid], |l| tree(&l, pid));
        for p in all.into_iter().rev() {
            let _ = crate::nested_agents::end(p);
        }
        child.wait().expect("wait");
        assert_eq!(signal(&[pid], false), 0, "gone");
    }

    /// A real tree (`cmd` → `powershell`) whose grandchild writes a file: while paused the file
    /// stops growing, once resumed it grows again.
    #[cfg(windows)]
    #[test]
    fn a_paused_tree_stops_writing_until_resumed_and_a_gone_one_is_skipped() {
        use std::time::Duration;
        let dir = tempfile::tempdir().expect("tempdir");
        let file = dir.path().join("beat.txt");
        let script = format!(
            "while($true){{[IO.File]::AppendAllText('{}','x'); Start-Sleep -Milliseconds 50}}",
            file.display()
        );
        let mut child = std::process::Command::new("cmd")
            .args(["/c", "powershell", "-NoProfile", "-Command", &script])
            .spawn()
            .expect("cmd");
        let pid = child.id();
        let len = || std::fs::metadata(&file).map_or(0, |m| m.len());
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        while len() < 3 {
            assert!(
                std::time::Instant::now() < deadline,
                "the script never wrote"
            );
            std::thread::sleep(Duration::from_millis(100));
        }
        let all = crate::nested_agents::list().map_or_else(|| vec![pid], |l| tree(&l, pid));
        assert!(all.len() >= 2, "cmd and its powershell: {all:?}");
        assert!(set(pid, true) >= 2);
        std::thread::sleep(Duration::from_millis(400));
        let paused = len();
        std::thread::sleep(Duration::from_millis(800));
        assert_eq!(len(), paused, "no writes while paused");
        assert!(set(pid, false) >= 2);
        std::thread::sleep(Duration::from_millis(800));
        assert!(len() > paused, "writes again once resumed");
        for p in all.into_iter().rev() {
            let _ = crate::nested_agents::end(p);
        }
        child.wait().expect("wait");
        assert_eq!(signal(&[pid], false), 0, "gone");
    }
}
