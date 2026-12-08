//! Scratch folders for checks on other computers (#1680). A worker that checks its work on
//! another machine over ssh (a test machine the repository names) puts its checkouts and builds
//! there into `~/.gitoodo-scratch/<run>` ([`DIR`], [`name`]): the worker brief names the folder
//! (`orchestration::brief::scratch_rule`). Once the run ended, the folder goes on every machine
//! Gitoodo runs on: a worker machine in its own cleanup of ended runs, this computer in its
//! hourly pass. A run counts as ended when no issue the machine knows to be running or held has
//! that folder name, and the folder rested [`REST_SECS`] and nothing uses it.
//!
//! What an ended run left running there goes first ([`strays`], #1931): a check over ssh whose
//! connection broke keeps building on Windows, holds memory the machine's workers need and keeps
//! its folder "in use" forever.

use super::items::Guards;
use super::remove::{self, Scope};
use super::system::Running;
use super::{Cancel, Mode, run_tmp};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// The scratch root right in the home folder (the folder an ssh session starts in).
pub const DIR: &str = ".gitoodo-scratch";

/// Seconds a scratch folder of an ended run rests before it goes: a session over ssh between
/// two commands writes nothing for a while.
pub const REST_SECS: i64 = 3600;

/// Seconds a process naming the scratch folder of an ended run runs at least before it counts as
/// left behind: a run that just started is known everywhere by then.
pub const STRAY_AGE_SECS: i64 = 10 * 60;

/// The run folder names a command line names below a scratch root: `.gitoodo-scratch/<name>`
/// with either separator.
fn named_runs(command: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut rest = command;
    while let Some(at) = rest.find(DIR) {
        rest = &rest[at + DIR.len()..];
        let Some(tail) = rest.strip_prefix(['/', '\\']) else {
            continue;
        };
        let name: String = tail.chars().take_while(char::is_ascii_hexdigit).collect();
        let whole = tail[name.len()..]
            .chars()
            .next()
            .is_none_or(|c| !c.is_ascii_alphanumeric());
        if name.len() == 12 && whole && !found.contains(&name) {
            found.push(name);
        }
    }
    found
}

/// The processes an ended run left running (#1931): those whose command line names the scratch
/// folder of a run not `active`, that run [`STRAY_AGE_SECS`] and longer than `listed_for` (the
/// seconds since the list of active runs is known, so the list already knew their run), and
/// every process below them. A process that names an active run's folder stays, and so does
/// this process.
#[must_use]
pub fn strays(procs: &[Running], active: &[String], listed_for: i64) -> Vec<u32> {
    let keep: Vec<String> = active.iter().map(|k| name(k)).collect();
    let me = std::process::id();
    let mut found: Vec<u32> = procs
        .iter()
        .filter(|p| p.pid != me && p.age_secs >= STRAY_AGE_SECS.max(listed_for + 1))
        .filter(|p| {
            let runs = named_runs(&p.command);
            !runs.is_empty() && runs.iter().all(|r| !keep.contains(r))
        })
        .map(|p| p.pid)
        .collect();
    // Everything below them: a build's compilers name no scratch folder themselves. A child is
    // never older than its parent; one that is had a parent of the same id before (Windows reuses
    // ids and keeps the old parent id).
    let below = |p: &Running, found: &[u32]| {
        procs
            .iter()
            .find(|q| q.pid == p.parent)
            .is_some_and(|q| found.contains(&q.pid) && p.age_secs <= q.age_secs)
    };
    loop {
        let more: Vec<u32> = procs
            .iter()
            .filter(|p| p.pid != me && !found.contains(&p.pid) && below(p, &found))
            .map(|p| p.pid)
            .collect();
        if more.is_empty() {
            break;
        }
        found.extend(more);
    }
    found
}

/// Ends what ended runs left running ([`strays`]). Returns how many processes ended.
pub fn end_strays(active: &[String], listed_for: i64, sys: &dyn super::system::System) -> usize {
    let Some(procs) = sys.running() else {
        return 0;
    };
    let found = strays(&procs, active, listed_for);
    let mut ended = 0;
    for pid in found {
        let command = procs
            .iter()
            .find(|p| p.pid == pid)
            .map(|p| p.command.chars().take(160).collect::<String>())
            .unwrap_or_default();
        let done = sys.end(pid);
        ended += usize::from(done);
        tracing::info!(
            event = "autoclean.scratch_stray",
            pid,
            ended = done,
            command = %command,
            "process an ended run left running"
        );
    }
    ended
}

/// `~/.gitoodo-scratch`.
#[must_use]
pub fn root(home: &Path) -> PathBuf {
    home.join(DIR)
}

/// The folder name of the run of `key`: short and the same on every machine.
#[must_use]
pub fn name(key: &str) -> String {
    run_tmp::name(key)
}

/// The scratch folders of runs that ended, by the issues still `active` (running or held):
/// rested and used by nothing. Links are never followed.
#[must_use]
pub fn ended(home: &Path, active: &[String], now: i64, guards: &mut Guards<'_>) -> Vec<PathBuf> {
    let Ok(root) = std::fs::canonicalize(root(home)) else {
        return Vec::new();
    };
    // The root itself must be a real folder in the home folder, not a link elsewhere.
    if std::fs::symlink_metadata(home.join(DIR)).is_ok_and(|m| m.file_type().is_symlink()) {
        return Vec::new();
    }
    let keep: Vec<String> = active.iter().map(|k| name(k)).collect();
    let Ok(list) = std::fs::read_dir(&root) else {
        return Vec::new();
    };
    list.flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir() && !t.is_symlink()))
        .filter(|e| !keep.iter().any(|k| e.file_name() == k.as_str()))
        .map(|e| e.path())
        .filter(|p| {
            super::size::newest_write(
                p,
                3,
                super::size::Budget::new(Duration::from_secs(10), 200_000),
            )
            .is_some_and(|t| now - t >= REST_SECS)
        })
        .filter(|p| guards.uses(p).is_none())
        .collect()
}

/// Removes the scratch folders of ended runs ([`ended`]) with the checks of every removal:
/// bound again right before it goes, never through a link, the user's exclusions and keep
/// markers win; on Windows a folder something holds open stays. What ended runs left running
/// ends first ([`end_strays`]; `listed_for`: seconds since `active` is known). Returns the bytes
/// freed.
pub fn sweep(
    home: &Path,
    active: &[String],
    listed_for: i64,
    exclude: &[PathBuf],
    now: i64,
    sys: &dyn super::system::System,
) -> u64 {
    // Tests never end processes of the computer they run on.
    if !cfg!(test) {
        end_strays(active, listed_for, sys);
    }
    let mut guards = Guards::new(sys);
    let found = ended(home, active, now, &mut guards);
    if found.is_empty() {
        return 0;
    }
    let Ok(scope) = Scope::new(&root(home)) else {
        return 0;
    };
    let rules = remove::Rules {
        home: home.to_path_buf(),
        exclude: exclude.to_vec(),
    };
    let mut freed = 0;
    for dir in found {
        if let Err(why) = guards.check(&[], std::slice::from_ref(&dir), Mode::Real) {
            tracing::info!(event = "autoclean.scratch_kept", target = %dir.display(), reason = %why, "scratch folder in use");
            continue;
        }
        let cancel = Cancel::new().until(Instant::now() + Duration::from_secs(10 * 60));
        let done = remove::bind(&scope, &rules, &dir)
            .and_then(|b| remove::remove_scratch(&scope, &rules, &dir, b, &cancel));
        match done {
            Ok(done) => {
                freed += done.bytes;
                tracing::info!(
                    event = "autoclean.scratch_removed",
                    target = %dir.display(),
                    bytes = done.bytes,
                    complete = done.complete,
                    "scratch folder of an ended run removed"
                );
            }
            Err(why) => {
                tracing::info!(event = "autoclean.scratch_kept", target = %dir.display(), reason = %why.code(), "scratch folder not removed");
            }
        }
    }
    freed
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::autoclean::system::Host;

    /// Sets every entry below and including `path` to two hours ago.
    pub(crate) fn old(path: &Path) {
        let when = std::time::SystemTime::now() - Duration::from_secs(2 * 3600);
        for e in std::fs::read_dir(path).unwrap().flatten() {
            if e.file_type().unwrap().is_dir() {
                old(&e.path());
            } else {
                let file = std::fs::File::options().write(true).open(e.path());
                file.unwrap().set_modified(when).unwrap();
            }
        }
        // Folders: Unix opens them for reading; Windows needs the backup flag.
        #[cfg(windows)]
        let folder = {
            use std::os::windows::fs::OpenOptionsExt as _;
            std::fs::File::options()
                .write(true)
                .custom_flags(0x0200_0000)
                .open(path)
        };
        #[cfg(not(windows))]
        let folder = std::fs::File::open(path);
        folder.unwrap().set_modified(when).unwrap();
    }

    pub(crate) fn read_only(path: &Path) {
        let mut perm = std::fs::metadata(path).unwrap().permissions();
        perm.set_readonly(true);
        std::fs::set_permissions(path, perm).unwrap();
    }

    /// A checkout in the scratch folder of an ended run goes with its `.git`; that of a run
    /// still held, a fresh one and a keep-marked one stay. On every system.
    #[test]
    fn ended_runs_lose_their_scratch_folder_with_the_checkout() {
        let dir = tempfile::tempdir().unwrap();
        let home = std::fs::canonicalize(dir.path()).unwrap();
        let make = |key: &str| {
            let d = root(&home).join(name(key)).join("w1162");
            std::fs::create_dir_all(d.join(".git/objects")).unwrap();
            std::fs::create_dir_all(d.join("target/debug")).unwrap();
            std::fs::write(d.join(".git/objects/pack"), vec![1_u8; 4096]).unwrap();
            std::fs::write(d.join("target/debug/app"), vec![2_u8; 8192]).unwrap();
            d.parent().unwrap().to_path_buf()
        };
        let ended_run = make("o/r#1");
        let held = make("o/r#2");
        let fresh = make("o/r#3");
        let kept = make("o/r#4");
        std::fs::write(kept.join(crate::autoclean::guard::KEEP_MARKER), "").unwrap();
        for d in [&ended_run, &held, &kept] {
            old(d);
            // Git keeps its objects read-only (on Windows the read-only attribute).
            read_only(&d.join("w1162/.git/objects/pack"));
        }
        let now = crate::hygiene::now_secs();
        let active = vec!["o/r#2".to_owned()];
        let freed = sweep(&home, &active, 0, &[], now, &Host);
        assert!(freed >= 8192, "{freed}");
        assert!(!ended_run.exists());
        assert!(held.join("w1162/.git").exists());
        assert!(fresh.join("w1162/.git").exists());
        assert!(kept.join("w1162/.git").exists());
        // A user's exclusion wins as well; without it the rested folder goes.
        old(&fresh);
        assert_eq!(
            sweep(&home, &active, 0, std::slice::from_ref(&fresh), now, &Host),
            0
        );
        assert!(fresh.exists());
        assert!(sweep(&home, &active, 0, &[], now, &Host) > 0);
        assert!(!fresh.exists());
    }

    fn proc(pid: u32, parent: u32, age_secs: i64, command: &str) -> Running {
        Running {
            pid,
            parent,
            age_secs,
            command: command.into(),
        }
    }

    /// #1931: a build over ssh of a run that ended keeps running on Windows; it goes with all
    /// below it, what an active run or a fresh start runs stays.
    #[test]
    fn what_an_ended_run_left_running_goes_with_its_children() {
        let gone = name("o/r#1");
        let held = name("o/r#2");
        let procs = vec![
            proc(
                10,
                4,
                3600,
                &format!(
                    r#"powershell.exe -c "cd \"$env:USERPROFILE\.gitoodo-scratch\{gone}\src\"; npm run build""#
                ),
            ),
            proc(11, 10, 3500, "node tauri.js build"),
            proc(12, 11, 3400, "cargo build --release"),
            proc(13, 12, 60, "rustc --crate-name app"),
            proc(
                20,
                4,
                3600,
                &format!("bash -c 'cd ~/.gitoodo-scratch/{held} && cargo test'"),
            ),
            proc(21, 20, 3600, "cargo test"),
            // Just started: the list of active runs may not know the run yet.
            proc(30, 4, 120, &format!("sh -c 'cd ~/.gitoodo-scratch/{gone}'")),
            // Names another folder and an active run's: stays.
            proc(
                40,
                4,
                3600,
                &format!("cp ~/.gitoodo-scratch/{gone}/a ~/.gitoodo-scratch/{held}/a"),
            ),
            proc(50, 4, 3600, "cargo build"),
            // Older than the stray it names as parent: its parent had that id before.
            proc(60, 10, 9000, "explorer.exe"),
        ];
        let mut found = strays(&procs, &["o/r#2".to_owned()], 0);
        found.sort_unstable();
        assert_eq!(found, vec![10, 11, 12, 13]);
        // Older than the list of active runs only: one that started since may be a new run.
        assert!(strays(&procs, &["o/r#2".to_owned()], 7200).is_empty());
    }

    /// Only a whole run folder name counts, under either separator.
    #[test]
    fn a_run_folder_counts_only_whole() {
        let run = "0123456789ab";
        assert_eq!(
            named_runs(&format!("x ~/.gitoodo-scratch/{run}/t")),
            vec![run]
        );
        assert_eq!(
            named_runs(&format!(r"x C:\u\.gitoodo-scratch\{run}")),
            vec![run]
        );
        assert!(named_runs(&format!("x ~/.gitoodo-scratch/{run}0")).is_empty());
        assert!(named_runs("x ~/.gitoodo-scratch/0123").is_empty());
        assert!(named_runs("x ~/.gitoodo-scratch").is_empty());
    }

    /// Ending goes through the machine and counts what it could end.
    #[test]
    fn strays_end_through_the_machine() {
        struct Fake(std::sync::Mutex<Vec<u32>>);
        impl crate::autoclean::system::System for Fake {
            fn which(&self, _: &str) -> Option<PathBuf> {
                None
            }
            fn run(&self, _: &crate::autoclean::system::Cmd) -> crate::autoclean::system::Ran {
                crate::autoclean::system::Ran::Failed(String::new())
            }
            fn processes(&self) -> Option<Vec<crate::autoclean::system::Proc>> {
                None
            }
            fn open_paths(&self) -> Option<Vec<PathBuf>> {
                None
            }
            fn working_dirs(&self) -> Option<Vec<(String, PathBuf)>> {
                None
            }
            fn free_bytes(&self, _: &Path) -> Option<u64> {
                None
            }
            fn running(&self) -> Option<Vec<Running>> {
                let gone = name("o/r#1");
                Some(vec![
                    proc(10, 1, 3600, &format!("sh ~/.gitoodo-scratch/{gone}/b.sh")),
                    proc(11, 10, 3600, "cargo build"),
                ])
            }
            fn end(&self, pid: u32) -> bool {
                self.0.lock().unwrap().push(pid);
                pid == 10
            }
        }
        let fake = Fake(std::sync::Mutex::new(Vec::new()));
        assert_eq!(end_strays(&[], 0, &fake), 1);
        assert_eq!(*fake.0.lock().unwrap(), vec![10, 11]);
    }

    /// A link in place of the scratch root is never followed.
    #[cfg(unix)]
    #[test]
    fn a_linked_scratch_root_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let home = std::fs::canonicalize(dir.path()).unwrap();
        let elsewhere = home.join("elsewhere");
        std::fs::create_dir_all(elsewhere.join("abc")).unwrap();
        std::os::unix::fs::symlink(&elsewhere, root(&home)).unwrap();
        old(&elsewhere);
        let mut guards = Guards::new(&Host);
        assert!(ended(&home, &[], crate::hygiene::now_secs(), &mut guards).is_empty());
        assert!(elsewhere.join("abc").exists());
    }
}
