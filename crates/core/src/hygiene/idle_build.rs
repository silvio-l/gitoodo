//! The build output of the other worktrees below the worktree root: the person's own sessions
//! (`<root>/<repo>/session-<stamp>`) and the worktrees agents add there for their own ends (a
//! `preview-…` checkout to build a signed preview, …). Gitoodo's run worktrees have their own
//! pass ([`super::own_build`]); these carry neither its marker nor an issue branch, so that pass
//! leaves them alone, and their build output stayed until the person removed it.
//!
//! Once such a worktree has been idle for [`DEFAULT_IDLE_HOURS`] (the setting
//! `session_build_idle_hours`, 0: never), its build output goes: the folders git ignores as a
//! whole, as "Remove build output" defines them ([`super::apply::build_output`]). Idle means:
//!
//! * the session's agent does not work and its terminal printed nothing for that long (a session
//!   that ended, or a worktree without one, has no agent to wait for);
//! * nothing was checked out or committed there for that long (the git folder's `HEAD`, `index`
//!   and log);
//! * no build tool works in it and no script runtime has its working folder there
//!   ([`RUNTIMES`]: a dev server reads `node_modules`);
//! * per folder: nothing in it was written for that long, no program has a file in it open or
//!   names it, and it holds no git repository or worktree of its own.
//!
//! Folders whose name starts with a dot go only when they are a known build cache
//! ([`DOT_CACHES`]): an ignored `.idea`, `.vscode` or an agent's settings folder is the person's.
//! A folder with a `.gitoodo-keep` file stays with everything below it ([`apply::without_kept`]).
//! Tracked files, untracked files and the worktree itself always stay; the next build creates
//! the output again. While the disk runs low the idle time is at most [`PRESSURE_IDLE_SECS`].

use super::apply::{self, Guard};
use super::scan::{below, canon};
use crate::autoclean::items::Guards;
use crate::autoclean::system::{self, System};
use std::path::{Path, PathBuf};

/// Hours a worktree must be idle before its build output goes, unless the setting says other.
pub const DEFAULT_IDLE_HOURS: u64 = 2;
/// The idle time while the disk runs low, when the setting asks for a longer one.
pub const PRESSURE_IDLE_SECS: i64 = 30 * 60;
/// Script runtimes that read a worktree's ignored folders while they run (a dev server).
pub const RUNTIMES: &[&str] = &["node", "bun", "deno"];
/// Ignored folders with a leading dot that are build caches and may go.
pub const DOT_CACHES: &[&str] = &[
    ".angular",
    ".build",
    ".cache",
    ".dart_tool",
    ".gradle",
    ".mypy_cache",
    ".next",
    ".nuxt",
    ".parcel-cache",
    ".pytest_cache",
    ".ruff_cache",
    ".svelte-kit",
    ".turbo",
];
/// Entries a folder survey reads at most; a larger folder is left alone.
const SURVEY_CAP: usize = 200_000;
/// Folder depth a survey looks into.
const SURVEY_DEPTH: usize = 3;

/// What kind of worktree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// The person's own session (`session-<stamp>`).
    Session,
    /// A worktree an agent added (a preview build, …).
    Other,
}

impl Kind {
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Session => "session",
            Self::Other => "extra",
        }
    }
}

/// One worktree this pass may clean.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Extra {
    pub path: PathBuf,
    pub kind: Kind,
    /// When it was last checked out, committed or staged in (seconds), if known.
    pub touched: Option<i64>,
}

/// The idle time in seconds for the setting `hours` (`None`: the default; `0`: off), at most
/// [`PRESSURE_IDLE_SECS`] while the disk runs low.
#[must_use]
pub fn idle_secs(hours: Option<u64>, pressure: bool) -> Option<i64> {
    let hours = hours.unwrap_or(DEFAULT_IDLE_HOURS);
    if hours == 0 {
        return None;
    }
    let secs = i64::try_from(hours.saturating_mul(3600)).unwrap_or(i64::MAX);
    Some(if pressure {
        secs.min(PRESSURE_IDLE_SECS)
    } else {
        secs
    })
}

/// The linked worktrees directly in `<root>/<repo>/` that are neither Gitoodo's run worktrees
/// (marker, issue branch under `prefix`) nor a main checkout.
#[must_use]
pub fn extras(root: &Path, prefix: &str) -> Vec<Extra> {
    let mut out = Vec::new();
    let Ok(repos) = std::fs::read_dir(root) else {
        return out;
    };
    for repo in repos.flatten().filter(|d| real_dir(&d.path())) {
        let Ok(items) = std::fs::read_dir(repo.path()) else {
            continue;
        };
        for item in items.flatten() {
            let path = item.path();
            if !real_dir(&path) {
                continue;
            }
            if let Some(extra) = extra_at(&path, prefix) {
                out.push(extra);
            }
        }
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

fn extra_at(path: &Path, prefix: &str) -> Option<Extra> {
    let admin = super::marker::git_dir(path)?;
    let head = std::fs::read_to_string(admin.join("HEAD")).ok()?;
    let checkout = super::marker::checkout_of(&admin)?;
    if canon(&checkout) == canon(path) || super::marker::read(&admin).is_some() {
        return None;
    }
    let branch = head.trim().strip_prefix("ref: refs/heads/");
    if branch.is_some_and(|b| super::is_issue_branch(b, prefix)) {
        return None;
    }
    let session = path
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.starts_with(super::sessions::FOLDER_PREFIX));
    let touched = ["HEAD", "index", "logs/HEAD"]
        .iter()
        .filter_map(|f| modified(&admin.join(f)))
        .max();
    Some(Extra {
        path: path.to_path_buf(),
        kind: if session { Kind::Session } else { Kind::Other },
        touched,
    })
}

/// The agent of a session working in a worktree, as its host tells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Agent {
    /// No session runs there (none, or it ended).
    None,
    /// It runs and shows it works.
    Working,
    /// It runs and does not show work; its terminal printed nothing for `silent_secs` (`None`:
    /// an older host does not tell).
    Quiet { silent_secs: Option<u64> },
}

/// Why the build output of a worktree stays.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Keep {
    AgentWorking,
    TerminalActive,
    RecentGit,
    Busy(String),
    NotListed(String),
}

impl Keep {
    #[must_use]
    pub fn reason(&self) -> String {
        match self {
            Self::AgentWorking => "agent-working".to_owned(),
            Self::TerminalActive => "terminal-active".to_owned(),
            Self::RecentGit => "recent-git".to_owned(),
            Self::Busy(why) | Self::NotListed(why) => why.clone(),
        }
    }
}

/// Whether the worktree `extra` counts as idle for `idle` seconds before `now` with its `agent`
/// (the facts that need no process table).
///
/// # Errors
/// Why it stays.
pub fn idle(extra: &Extra, agent: Agent, idle: i64, now: i64) -> Result<(), Keep> {
    match agent {
        Agent::Working => return Err(Keep::AgentWorking),
        Agent::Quiet {
            silent_secs: Some(s),
        } if i64::try_from(s).unwrap_or(i64::MAX) < idle => return Err(Keep::TerminalActive),
        Agent::Quiet { .. } | Agent::None => {}
    }
    if extra.touched.is_some_and(|t| now - t < idle) {
        return Err(Keep::RecentGit);
    }
    Ok(())
}

/// What a pass works with.
pub struct Pass<'a> {
    pub guard: Guard<'a>,
    pub sys: &'a dyn System,
    /// Seconds a worktree and each folder must be idle ([`idle_secs`]).
    pub idle: i64,
    pub now: i64,
}

/// What went from one worktree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Freed {
    pub path: PathBuf,
    pub kind: Kind,
    pub bytes: u64,
    /// The folders removed, relative to the worktree.
    pub folders: Vec<String>,
}

/// Removes the idle build output of `extras` (see the module). `agent` tells the session in a
/// worktree; it is asked again before each folder, so a session that woke up keeps the rest.
/// Every removal and every skip is logged. Blocking.
pub fn clear(extras: &[Extra], pass: &Pass<'_>, agent: impl Fn(&Path) -> Agent) -> Vec<Freed> {
    let mut guards = Guards::new(pass.sys);
    let mut out = Vec::new();
    for extra in extras {
        let kept = |why: &Keep| {
            tracing::debug!(
                event = "autoclean.idle_skipped",
                path = %extra.path.display(),
                kind = extra.kind.name(),
                reason = %why.reason(),
                "idle build output stays"
            );
        };
        let ready = |guards: &mut Guards<'_>| -> Result<(), Keep> {
            idle(extra, agent(&extra.path), pass.idle, pass.now)?;
            busy(guards, &extra.path).map_err(Keep::Busy)
        };
        if let Err(why) = ready(&mut guards) {
            kept(&why);
            continue;
        }
        let folders = match folders(&extra.path, &pass.guard) {
            Ok(f) => f,
            Err(err) => {
                kept(&Keep::NotListed(err));
                continue;
            }
        };
        let mut freed = Freed {
            path: extra.path.clone(),
            kind: extra.kind,
            bytes: 0,
            folders: Vec::new(),
        };
        for folder in folders {
            let rel = folder
                .strip_prefix(&extra.path)
                .unwrap_or(&folder)
                .to_string_lossy()
                .into_owned();
            let size = crate::agent::cleanup::size_of(&folder);
            if let Err(why) = ready(&mut guards) {
                kept(&why);
                break;
            }
            // Re-read timestamps after sizing and the process checks: a short build could
            // have finished writing in the meantime.
            if let Err(why) = folder_idle(&folder, pass.idle, pass.now) {
                kept(&Keep::Busy(format!("{rel}:{why}")));
                continue;
            }
            if let Some(why) = guards.uses_now(&folder) {
                kept(&Keep::Busy(format!("{rel}:{why}")));
                continue;
            }
            match std::fs::remove_dir_all(&folder) {
                Ok(()) => {
                    freed.bytes += size;
                    freed.folders.push(rel);
                }
                Err(err) => {
                    // Part of it may be gone; the rest waits for the next pass.
                    tracing::warn!(
                        event = "autoclean.idle_failed",
                        path = %folder.display(),
                        error = %err,
                        "idle build output not removed"
                    );
                }
            }
        }
        if !freed.folders.is_empty() {
            tracing::info!(
                event = "autoclean.idle_freed",
                path = %freed.path.display(),
                kind = freed.kind.name(),
                bytes = freed.bytes,
                folders = %freed.folders.join(","),
                "idle build output removed"
            );
            out.push(freed);
        }
    }
    out
}

/// A build tool or a script runtime works in `tree`.
fn busy(guards: &mut Guards<'_>, tree: &Path) -> Result<(), String> {
    guards.builders(&[tree.to_path_buf()])?;
    let cwds = guards
        .working_dirs_for(RUNTIMES)
        .ok_or("working-folders-unknown")?;
    let compare_path = |path: &Path| {
        if cfg!(windows) {
            // A process may be working on an unrelated UNC share. Compare without opening it.
            PathBuf::from(system::plain(path).to_string_lossy().to_lowercase())
        } else {
            canon(path)
        }
    };
    let tree = compare_path(tree);
    if let Some((name, _)) = cwds.iter().find(|(name, cwd)| {
        let name = system::exe_name(name);
        RUNTIMES.iter().any(|r| name.eq_ignore_ascii_case(r))
            && compare_path(cwd).starts_with(&tree)
    }) {
        return Err(format!("program-running:{name}"));
    }
    Ok(())
}

/// The folders that may go at `path`: what "Remove build output" lists, without dot-folders
/// that are not a known build cache. Only a linked worktree below the guard's root.
///
/// # Errors
/// `path` is not below the root or not a linked worktree, or git fails.
pub fn folders(path: &Path, guard: &Guard<'_>) -> Result<Vec<PathBuf>, String> {
    if !below(path, guard.root) {
        return Err("not-below-root".to_owned());
    }
    if super::marker::git_dir(path).is_none() {
        return Err("not-a-linked-worktree".to_owned());
    }
    let listed = apply::ignored_folders(path)?
        .into_iter()
        .filter(|f| {
            f.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| !n.starts_with('.') || DOT_CACHES.contains(&n))
        })
        .collect();
    Ok(apply::without_kept(path, listed))
}

/// Whether nothing in `folder` was written for `idle` seconds before `now` and it holds no git
/// repository or worktree of its own (within [`SURVEY_DEPTH`] levels).
///
/// # Errors
/// Why it stays.
fn folder_idle(folder: &Path, idle: i64, now: i64) -> Result<(), &'static str> {
    let mut stack = vec![(folder.to_path_buf(), 0_usize)];
    let mut seen = 0_usize;
    let mut newest = modified(folder).unwrap_or(i64::MAX);
    while let Some((dir, depth)) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            seen += 1;
            if seen > SURVEY_CAP {
                return Err("too-large-to-survey");
            }
            if entry.file_name() == ".git" {
                return Err("holds-a-repository");
            }
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if let Some(at) = meta.modified().ok().and_then(secs) {
                newest = newest.max(at);
            }
            if meta.is_dir() && depth + 1 < SURVEY_DEPTH {
                stack.push((entry.path(), depth + 1));
            }
        }
    }
    if now - newest < idle {
        return Err("written-recently");
    }
    Ok(())
}

fn real_dir(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| m.is_dir())
}

fn modified(path: &Path) -> Option<i64> {
    secs(std::fs::symlink_metadata(path).ok()?.modified().ok()?)
}

fn secs(at: std::time::SystemTime) -> Option<i64> {
    let secs = at.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
    i64::try_from(secs).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::autoclean::guard::KEEP_MARKER;
    use crate::autoclean::system::{Cmd, Proc, Ran, System};
    use std::sync::Mutex;

    /// A machine where no program runs but, with `Some`, a dev server in that folder, named as
    /// this system names it.
    struct Machine(Mutex<Option<PathBuf>>);

    impl System for Machine {
        fn which(&self, _: &str) -> Option<PathBuf> {
            None
        }
        fn run(&self, _: &Cmd) -> Ran {
            Ran::Failed(String::new())
        }
        fn processes(&self) -> Option<Vec<Proc>> {
            Some(Vec::new())
        }
        fn open_paths(&self) -> Option<Vec<PathBuf>> {
            Some(Vec::new())
        }
        fn working_dirs(&self) -> Option<Vec<(String, PathBuf)>> {
            Some(
                self.0
                    .lock()
                    .unwrap()
                    .iter()
                    .map(|d| {
                        let node = format!("node{}", std::env::consts::EXE_SUFFIX);
                        (node, d.clone())
                    })
                    .collect(),
            )
        }
        fn free_bytes(&self, _: &Path) -> Option<u64> {
            None
        }
    }

    fn git(dir: &Path, args: &[&str]) {
        let ok = std::process::Command::new("git")
            .args(args)
            .current_dir(dir)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .output()
            .unwrap()
            .status
            .success();
        assert!(ok, "git {args:?}");
    }

    /// A checkout with a session worktree, a preview worktree and an issue worktree below
    /// `<tmp>/wt/app/`, each with build output and an ignored settings folder.
    fn setup() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let checkout = tmp.path().join("app");
        std::fs::create_dir_all(&checkout).unwrap();
        git(&checkout, &["init", "-q", "-b", "dev"]);
        std::fs::write(
            checkout.join(".gitignore"),
            "target/\nnode_modules/\n.idea/\n.next/\nkeep.log\n",
        )
        .unwrap();
        std::fs::write(checkout.join("README"), "x").unwrap();
        git(&checkout, &["add", "."]);
        git(
            &checkout,
            &[
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "commit",
                "-qm",
                "x",
            ],
        );
        let root = tmp.path().join("wt");
        std::fs::create_dir_all(root.join("app")).unwrap();
        for (name, branch) in [
            ("session-1", "agent-session/1"),
            ("preview-build", ""),
            ("7", "gitoodo/7-x"),
        ] {
            let path = root.join("app").join(name);
            let p = path.to_string_lossy().into_owned();
            if branch.is_empty() {
                git(&checkout, &["worktree", "add", "-q", "--detach", &p]);
            } else {
                git(&checkout, &["worktree", "add", "-q", "-b", branch, &p]);
            }
            for f in ["target/debug", "node_modules/x", ".idea", ".next"] {
                std::fs::create_dir_all(path.join(f)).unwrap();
                std::fs::write(path.join(f).join("f"), "0123456789").unwrap();
            }
            std::fs::write(path.join("keep.log"), "log").unwrap();
            std::fs::write(path.join("notes.txt"), "mine").unwrap();
        }
        (tmp, root, checkout)
    }

    fn later() -> i64 {
        crate::hygiene::now_secs() + 3 * 3600
    }

    #[test]
    fn the_idle_time_follows_the_setting_and_the_disk() {
        assert_eq!(idle_secs(None, false), Some(2 * 3600));
        assert_eq!(idle_secs(Some(5), false), Some(5 * 3600));
        assert_eq!(idle_secs(Some(5), true), Some(PRESSURE_IDLE_SECS));
        assert_eq!(idle_secs(Some(0), true), None);
    }

    #[test]
    fn only_session_and_other_worktrees_are_found() {
        let (_tmp, root, _) = setup();
        let found = extras(&root, "gitoodo");
        let names: Vec<(String, Kind)> = found
            .iter()
            .map(|e| {
                let n = e.path.file_name().unwrap().to_string_lossy().into_owned();
                (n, e.kind)
            })
            .collect();
        assert_eq!(
            names,
            [
                ("preview-build".to_owned(), Kind::Other),
                ("session-1".to_owned(), Kind::Session)
            ],
            "the issue worktree has its own pass"
        );
        assert!(found.iter().all(|e| e.touched.is_some()));
    }

    #[test]
    fn a_working_or_recently_active_session_keeps_its_build_output() {
        let extra = Extra {
            path: PathBuf::from("/x"),
            kind: Kind::Session,
            touched: Some(1_000),
        };
        let (idle_for, now) = (3600, 10_000);
        assert_eq!(
            idle(&extra, Agent::Working, idle_for, now),
            Err(Keep::AgentWorking)
        );
        assert_eq!(
            idle(
                &extra,
                Agent::Quiet {
                    silent_secs: Some(60)
                },
                idle_for,
                now
            ),
            Err(Keep::TerminalActive)
        );
        assert_eq!(
            idle(
                &extra,
                Agent::Quiet {
                    silent_secs: Some(3600)
                },
                idle_for,
                now
            ),
            Ok(())
        );
        assert_eq!(
            idle(&extra, Agent::Quiet { silent_secs: None }, idle_for, now),
            Ok(())
        );
        assert_eq!(idle(&extra, Agent::None, idle_for, now), Ok(()));
        // Checked out or committed in a short while ago.
        assert_eq!(
            idle(&extra, Agent::None, idle_for, 4_000),
            Err(Keep::RecentGit)
        );
    }

    #[test]
    fn idle_worktrees_lose_only_their_ignored_build_folders() {
        let (_tmp, root, _) = setup();
        let found = extras(&root, "gitoodo");
        let pass = Pass {
            guard: Guard {
                root: &root,
                prefix: "gitoodo",
            },
            sys: &Machine(Mutex::new(None)),
            idle: 3600,
            now: later(),
        };
        let freed = clear(&found, &pass, |_| Agent::None);
        assert_eq!(freed.len(), 2);
        for f in &freed {
            let mut folders = f.folders.clone();
            folders.sort();
            assert_eq!(folders, [".next", "node_modules", "target"]);
            assert!(f.bytes >= 30);
            assert!(!f.path.join("target").exists());
            // Settings, single ignored files, untracked and tracked files stay.
            for stays in [".idea/f", "keep.log", "notes.txt", "README"] {
                assert!(f.path.join(stays).exists(), "{stays}");
            }
        }
        // The issue worktree is not this pass's.
        assert!(root.join("app/7/target/debug/f").exists());
    }

    #[test]
    fn a_working_session_a_dev_server_or_fresh_writes_keep_it() {
        let (_tmp, root, _) = setup();
        let found = extras(&root, "gitoodo");
        let session = root.join("app/session-1");
        let (quiet, server) = (
            Machine(Mutex::new(None)),
            Machine(Mutex::new(Some(session.join("web")))),
        );
        let pass = |sys, now| Pass {
            guard: Guard {
                root: &root,
                prefix: "gitoodo",
            },
            sys,
            idle: 3600,
            now,
        };
        // Written a moment ago (and checked out a moment ago).
        let now = crate::hygiene::now_secs();
        assert!(clear(&found, &pass(&quiet, now), |_| Agent::None).is_empty());
        // The session's agent works: only the preview's go.
        let freed = clear(&found, &pass(&quiet, later()), |p| {
            if p.ends_with("session-1") {
                Agent::Working
            } else {
                Agent::None
            }
        });
        assert_eq!(freed.len(), 1);
        assert_eq!(freed[0].kind, Kind::Other);
        assert!(session.join("target/debug/f").exists());
        // A dev server works there.
        assert!(clear(&found, &pass(&server, later()), |_| Agent::None).is_empty());
        assert!(session.join("node_modules/x/f").exists());
        // Once it is gone, the session's build output goes too.
        assert_eq!(
            clear(&found, &pass(&quiet, later()), |_| Agent::None).len(),
            1
        );
    }

    #[cfg(windows)]
    #[test]
    fn a_runtime_cwd_matches_the_worktree_by_windows_path_components() {
        let machine = Machine(Mutex::new(Some(PathBuf::from(
            r"\\?\C:\GITOODO-path-test\session\web",
        ))));
        let mut guards = Guards::new(&machine);
        assert_eq!(
            busy(&mut guards, Path::new(r"c:/gitoodo-path-test/session")),
            Err("program-running:node.exe".into())
        );
        assert!(busy(&mut guards, Path::new(r"C:\GITOODO-path-test\sess")).is_ok());
    }

    #[cfg(windows)]
    #[test]
    fn a_dev_server_started_after_the_first_check_keeps_build_output() {
        let (_tmp, root, _) = setup();
        let session = root.join("app/session-1");
        let found: Vec<_> = extras(&root, "gitoodo")
            .into_iter()
            .filter(|e| e.kind == Kind::Session)
            .collect();
        let machine = Machine(Mutex::new(None));
        let pass = Pass {
            guard: Guard {
                root: &root,
                prefix: "gitoodo",
            },
            sys: &machine,
            idle: 3600,
            now: later(),
        };
        let first = std::cell::Cell::new(true);
        let freed = clear(&found, &pass, |_| {
            if !first.replace(false) {
                *machine.0.lock().unwrap() = Some(session.join("web"));
            }
            Agent::None
        });
        assert!(freed.is_empty(), "{freed:?}");
        assert!(session.join("node_modules/x/f").exists());
    }

    #[test]
    fn a_write_during_the_final_readiness_check_keeps_build_output() {
        let (_tmp, root, _) = setup();
        let found = extras(&root, "gitoodo");
        let session = found
            .iter()
            .find(|extra| extra.kind == Kind::Session)
            .unwrap();
        let outputs = [".next/f", "node_modules/x/f", "target/debug/f"];
        let pass = Pass {
            guard: Guard {
                root: &root,
                prefix: "gitoodo",
            },
            sys: &Machine(Mutex::new(None)),
            idle: 3600,
            now: later(),
        };
        let written_at = std::time::UNIX_EPOCH
            + std::time::Duration::from_secs(u64::try_from(pass.now).unwrap());
        let checks = std::cell::Cell::new(0);
        let freed = clear(std::slice::from_ref(session), &pass, |path| {
            if checks.replace(checks.get() + 1) == 1 {
                for output in outputs {
                    let file = path.join(output);
                    std::fs::write(&file, "rebuilt").unwrap();
                    std::fs::File::options()
                        .write(true)
                        .open(file)
                        .unwrap()
                        .set_modified(written_at)
                        .unwrap();
                }
            }
            Agent::None
        });
        assert!(freed.is_empty(), "{freed:?}");
        for output in outputs {
            assert!(session.path.join(output).exists(), "{output}");
        }
    }

    /// The real machine lists the working folder a dev server would have (#2893).
    #[test]
    fn the_host_lists_the_working_folder_of_a_running_program() {
        let tmp = tempfile::tempdir().unwrap();
        let (program, args): (&str, &[&str]) = if cfg!(windows) {
            ("ping", &["-n", "30", "127.0.0.1"])
        } else {
            ("sleep", &["30"])
        };
        let mut child = std::process::Command::new(program)
            .args(args)
            .current_dir(tmp.path())
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let listed = crate::autoclean::system::Host.working_dirs();
        child.kill().unwrap();
        child.wait().unwrap();
        let name = format!("{program}{}", std::env::consts::EXE_SUFFIX);
        assert!(
            listed
                .expect("working folders are known")
                .iter()
                .any(|(n, cwd)| n.eq_ignore_ascii_case(&name) && canon(cwd) == canon(tmp.path()))
        );
    }

    /// #2965: a release's state and notarized packages below `target/` went with the build output.
    #[test]
    fn a_marked_folder_stays_while_the_rest_of_the_build_output_goes() {
        let (_tmp, root, _) = setup();
        let session = root.join("app/session-1");
        let release = session.join("target/ship/1.0.0");
        std::fs::create_dir_all(&release).unwrap();
        std::fs::write(release.join(KEEP_MARKER), "").unwrap();
        std::fs::write(release.join("state"), "build-mac").unwrap();
        // A marker in the folder git ignores keeps all of it.
        std::fs::write(session.join("node_modules").join(KEEP_MARKER), "").unwrap();
        let found: Vec<Extra> = extras(&root, "gitoodo")
            .into_iter()
            .filter(|e| e.kind == Kind::Session)
            .collect();
        let pass = Pass {
            guard: Guard {
                root: &root,
                prefix: "gitoodo",
            },
            sys: &Machine(Mutex::new(None)),
            idle: 3600,
            now: later(),
        };
        let freed = clear(&found, &pass, |_| Agent::None);
        assert!(release.join("state").exists(), "{freed:?}");
        assert!(session.join("node_modules/x/f").exists());
        assert!(!session.join("target/debug").exists());
        assert!(!session.join(".next").exists());
    }

    #[test]
    fn a_folder_holding_a_repository_stays() {
        let (_tmp, root, _) = setup();
        let session = root.join("app/session-1");
        std::fs::create_dir_all(session.join("node_modules/dep/.git")).unwrap();
        let found: Vec<Extra> = extras(&root, "gitoodo")
            .into_iter()
            .filter(|e| e.kind == Kind::Session)
            .collect();
        let pass = Pass {
            guard: Guard {
                root: &root,
                prefix: "gitoodo",
            },
            sys: &Machine(Mutex::new(None)),
            idle: 3600,
            now: later(),
        };
        let freed = clear(&found, &pass, |_| Agent::None);
        assert_eq!(freed[0].folders.len(), 2);
        assert!(session.join("node_modules/dep/.git").exists());
    }

    #[test]
    fn nothing_outside_the_root_is_listed() {
        let (tmp, root, checkout) = setup();
        let guard = Guard {
            root: &root,
            prefix: "gitoodo",
        };
        assert!(folders(&checkout, &guard).is_err());
        assert!(folders(tmp.path(), &guard).is_err());
    }
}
