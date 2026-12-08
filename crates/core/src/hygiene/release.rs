//! Programs a worker left running in its worktree (#1901): a test app, a dev server, a type
//! checker in watch mode. On Windows they hold their files open, so the removal of the worktree
//! (or of an orphan folder) stops halfway with "the file is used by another process": the git
//! link goes first, the rest stays as an orphan folder full of build output, and the next round
//! fails the same way. Before such a removal the programs whose command line names the folder
//! are ended. The caller has decided already that no worker runs there (no lease, no worker,
//! the issue done or the folder an orphan); a program that names the folder is a leftover.
//!
//! On the other systems an open file does not stop a removal, and nothing is ended there.

use crate::autoclean::system::{self, Host, Proc, System as _};
use std::path::Path;
use std::time::{Duration, Instant};

/// How long the removal waits for ended programs to let go of their files.
const LET_GO: Duration = Duration::from_secs(5);

/// The processes to end before `dir` goes: those whose command line names it (with the rules of
/// Windows when `windows`), this one left out. Pure.
#[must_use]
pub fn holders(procs: &[Proc], dir: &Path, windows: bool) -> Vec<u32> {
    if !windows {
        return Vec::new();
    }
    system::naming_on(procs, dir, true)
        .into_iter()
        .map(|p| p.pid)
        .collect()
}

/// Ends the programs that run from inside `dir` ([`holders`]) and waits a moment until they are
/// gone. Blocking. Returns how many were ended.
pub fn processes_in(dir: &Path) -> usize {
    if !cfg!(windows) {
        return 0;
    }
    let Some(procs) = Host.processes() else {
        return 0;
    };
    let pids = holders(&procs, dir, true);
    if pids.is_empty() {
        return 0;
    }
    let mut ended = 0;
    for pid in &pids {
        let program = procs
            .iter()
            .find(|p| p.pid == *pid)
            .and_then(|p| system::app_exe(&p.command))
            .unwrap_or_default()
            .to_owned();
        let done = end(*pid);
        tracing::info!(
            event = "hygiene.process_ended",
            pid = *pid,
            program = %program,
            path = %dir.display(),
            ended = done,
            "a program left running in a worktree that goes was ended"
        );
        ended += usize::from(done);
    }
    let started = Instant::now();
    while started.elapsed() < LET_GO {
        let left = Host
            .processes()
            .map(|now| now.iter().any(|p| pids.contains(&p.pid)));
        if left != Some(true) {
            break;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    ended
}

/// Ends `pid` with its children; `true` when it was ended.
fn end(pid: u32) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        std::process::Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            // CREATE_NO_WINDOW
            .creation_flags(0x0800_0000)
            .status()
            .is_ok_and(|s| s.success())
    }
    #[cfg(not(windows))]
    {
        let _ = pid;
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn proc(pid: u32, command: &str) -> Proc {
        Proc {
            pid,
            command: command.to_owned(),
        }
    }

    #[test]
    fn programs_left_in_a_worktree_that_goes_are_ended_on_windows_only() {
        let procs = vec![
            // The test app a worker started from its build output, and its type checker.
            proc(
                11,
                r"C:\Users\me\gitoodo\worktrees\app\7\target\debug\app.exe C:\Users\me\gitoodo\worktrees\app\7\target\debug\app.exe",
            ),
            proc(
                12,
                r#"C:\Program Files\nodejs\node.exe "node" "C:\Users\me\gitoodo\worktrees\app\7\node_modules\.bin\..\typescript\bin\tsc" -p tsconfig.json"#,
            ),
            // Another issue's worktree and an unrelated program stay.
            proc(
                13,
                r"C:\Users\me\gitoodo\worktrees\app\70\target\debug\app.exe",
            ),
            proc(14, r"C:\Windows\explorer.exe"),
        ];
        let dir = Path::new(r"C:\Users\me\gitoodo/worktrees\app\7");
        assert_eq!(holders(&procs, dir, true), [11, 12]);
        assert!(holders(&procs, dir, false).is_empty());
        assert_eq!(
            system::app_exe(&procs[0].command),
            Some("app"),
            "logged by its program name"
        );
    }

    #[cfg(not(windows))]
    #[test]
    fn nothing_is_ended_on_other_systems() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(processes_in(dir.path()), 0);
    }
}
