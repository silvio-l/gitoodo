//! Versioned host programs (macOS): the program every new `gitoodo worker-host` runs from, so an
//! app update never cuts a running worker or own session off the local network.
//!
//! macOS lets a program reach the local network by the Mach-O UUID of its executable
//! (`/Library/Preferences/com.apple.networkextension.uuidcache.plist` maps UUID to bundle id). On
//! every install or update of a bundle, `nehelper` removes all UUIDs of its bundle id and enters
//! only that of the preferred registered bundle. A process running another build of the same bundle
//! id (an old host copy, a program replaced at its path) then loses the network within seconds:
//! each new child (git, a build, python) gets "No route to host" for every address of the local
//! network, while Apple's own tools and open connections go on. Registering the copy does not help.
//!
//! The fix is the UUID: `scripts/mac-service-helper.sh` gives the service helper (only it, not the
//! bundled CLI or the app) a fixed `LC_UUID` derived from its bundle id and CPU type before signing,
//! so every build has the same UUID and the cache entry stays valid for every copy. The price: crash
//! reports of the helper cannot be symbolicated by UUID. Builds from before that change lose the
//! network once, at the transition.
//!
//! A host still never runs from the bundle: [`stable`] copies the whole signed helper bundle once per
//! build to `<bin>/hosts/<build>/GitoodoService.app` ([`crate::paths::hosts_dir`]), where the
//! folder name is the start of the executable's SHA-256: a copy is never written again, an update
//! makes a new folder beside it, and the hosts of the old build keep their unchanged file, which the
//! running process needs (a file replaced under a running program is no safe image). The copy keeps
//! signature, bundle id, team, profile and the fixed UUID, so the local-network permission the person
//! gave the helper applies to it (see `docs/orchestrator/dispatcher.md`). [`sweep`] removes the copies no process runs from.
//!
//! Hosts started before this existed run from the bundle. [`replaced`] tells whether a host's
//! program was replaced since it started, so the dispatcher restarts such a worker with its
//! agent's resume and the app offers to reconnect such a session.
//!
//! Elsewhere nothing changes: Linux keeps the old image's network, a running `.exe` cannot be
//! replaced on Windows, and the store builds ship no host at all.

use crate::cli_install::{HELPER_BUNDLE, helper_exe};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, SystemTime};

/// Hex digits of the build hash that name a copy's folder.
const TAG_LEN: usize = 16;

/// A copy younger than this is never removed: a host may be starting from it.
pub const SWEEP_GRACE: Duration = Duration::from_secs(10 * 60);

/// Prefix of the folder a copy is made in before it is renamed into place.
const NEW_PREFIX: &str = ".new-";

/// The helper bundle `program` is the executable of (`<dir>/GitoodoService.app` for
/// `<dir>/GitoodoService.app/Contents/MacOS/gitoodo`); `None` for any other program (a plain
/// CLI, a development build).
#[must_use]
pub fn helper_bundle_of(program: &Path) -> Option<PathBuf> {
    let macos = program.parent()?;
    let contents = macos.parent()?;
    let bundle = contents.parent()?;
    (macos.file_name()? == "MacOS"
        && contents.file_name()? == "Contents"
        && bundle.file_name()? == HELPER_BUNDLE)
        .then(|| bundle.to_path_buf())
}

/// The folder name of build `build` (its SHA-256 in hex).
#[must_use]
pub fn tag(build: &str) -> &str {
    build.get(..TAG_LEN).unwrap_or(build)
}

/// The executable of the copy of build `tag` below `hosts`.
#[must_use]
pub fn copy_exe(hosts: &Path, tag: &str) -> PathBuf {
    helper_exe(&hosts.join(tag).join(HELPER_BUNDLE))
}

/// What [`stable_in`] found or did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stable {
    /// Not a helper's program, or already a copy: it runs as it is.
    Same,
    /// The copy of this build was there already.
    Reused(PathBuf),
    /// The copy was made now.
    Copied(PathBuf),
}

impl Stable {
    /// The program a host runs: the copy's, else `program`.
    #[must_use]
    pub fn program(&self, program: &Path) -> PathBuf {
        match self {
            Self::Same => program.to_path_buf(),
            Self::Reused(exe) | Self::Copied(exe) => exe.clone(),
        }
    }
}

/// [`stable`] with its parts given: the copy of the helper whose executable is `program` (hash
/// `build`) below `hosts`. A copy of the build that is there is used as it is and never written
/// again (a host may run from it). A new one is made in a folder of its own beside it, checked
/// (`verify`: the signature; `measure`: the executable's hash must still be `build`, so a bundle
/// replaced while it was copied is never taken) and renamed into place; when another process
/// made it meanwhile, that one is used.
///
/// # Errors
/// The copy cannot be made or fails a check; nothing of it is left.
pub fn stable_in(
    program: &Path,
    hosts: &Path,
    build: &str,
    verify: &dyn Fn(&Path) -> Result<(), String>,
    measure: &dyn Fn(&Path) -> Option<String>,
) -> Result<Stable, String> {
    let Some(bundle) = helper_bundle_of(program) else {
        return Ok(Stable::Same);
    };
    if program.starts_with(hosts) {
        return Ok(Stable::Same);
    }
    let tag = tag(build);
    let folder = hosts.join(tag);
    let exe = copy_exe(hosts, tag);
    if exe.is_file() {
        // Fresh again for the sweep's grace: the host about to start is not listed yet.
        if let Ok(dir) = std::fs::File::open(&folder) {
            let _ = dir.set_modified(SystemTime::now());
        }
        return Ok(Stable::Reused(exe));
    }
    let at = |p: &Path, e: std::io::Error| format!("{}: {e}", p.display());
    std::fs::create_dir_all(&folder).map_err(|e| at(&folder, e))?;
    let work = folder.join(format!("{NEW_PREFIX}{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&work);
    let made = work.join(HELPER_BUNDLE);
    let checked = crate::cli_install::copy_tree(&bundle, &made)
        .and_then(|()| verify(&made))
        .and_then(|()| {
            if measure(&helper_exe(&made)).as_deref() == Some(build) {
                Ok(())
            } else {
                Err("the helper changed while it was copied".to_owned())
            }
        });
    if let Err(e) = checked {
        let _ = std::fs::remove_dir_all(&work);
        return Err(e);
    }
    let dest = folder.join(HELPER_BUNDLE);
    let renamed = std::fs::rename(&made, &dest);
    let _ = std::fs::remove_dir_all(&work);
    match renamed {
        Ok(()) => Ok(Stable::Copied(exe)),
        // Another process put its copy there first: the same build, used as it is.
        Err(_) if exe.is_file() => Ok(Stable::Reused(exe)),
        Err(e) => Err(at(&dest, e)),
    }
}

/// The build of `program` (SHA-256 of the file), measured once per file version.
fn build_of(program: &Path) -> Option<String> {
    static SEEN: Mutex<Option<(PathBuf, crate::build_id::Stamp, String)>> = Mutex::new(None);
    let stamp = crate::build_id::stamp(program)?;
    let mut seen = SEEN.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((path, at, build)) = seen.as_ref()
        && path == program
        && *at == stamp
    {
        return Some(build.clone());
    }
    let build = crate::build_id::of_file(program)?;
    *seen = Some((program.to_path_buf(), stamp, build.clone()));
    Some(build)
}

/// The program a new host runs instead of `program` (macOS, see the module text): the copy of
/// its helper bundle for this build, made on first use. Anything else, and any failure (noted
/// in the log), leaves `program` as it is: the host then runs from the bundle as before.
#[must_use]
pub fn stable(program: &Path) -> PathBuf {
    if !cfg!(target_os = "macos") || helper_bundle_of(program).is_none() {
        return program.to_path_buf();
    }
    let Ok(hosts) = crate::paths::hosts_dir() else {
        return program.to_path_buf();
    };
    if program.starts_with(&hosts) {
        return program.to_path_buf();
    }
    let Some(build) = build_of(program) else {
        tracing::warn!(
            event = "worker_host.program_copy_failed",
            error = "the program cannot be read",
            "worker host runs from the app bundle"
        );
        return program.to_path_buf();
    };
    match stable_in(
        program,
        &hosts,
        &build,
        &crate::cli_install::verify_signature,
        &crate::build_id::of_file,
    ) {
        Ok(found) => {
            if matches!(found, Stable::Copied(_)) {
                tracing::info!(
                    event = "worker_host.program_copied",
                    build = tag(&build),
                    "service helper copied for the worker hosts of this build"
                );
            }
            found.program(program)
        }
        Err(e) => {
            tracing::warn!(event = "worker_host.program_copy_failed", error = %e, "worker host runs from the app bundle");
            program.to_path_buf()
        }
    }
}

/// [`sweep`] with its parts given: removes each copy below `hosts` that is not build `keep`, that
/// none of the `running` programs lies in and that was made or used longer than
/// [`SWEEP_GRACE`] before `now`. Returns the removed folders.
#[must_use]
pub fn sweep_in(
    hosts: &Path,
    keep: Option<&str>,
    running: &[PathBuf],
    now: SystemTime,
) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(hosts) else {
        return Vec::new();
    };
    let mut removed = Vec::new();
    for entry in entries.flatten() {
        let folder = entry.path();
        if !entry.file_type().is_ok_and(|t| t.is_dir())
            || keep.is_some_and(|keep| entry.file_name() == keep)
            || running.iter().any(|program| program.starts_with(&folder))
        {
            continue;
        }
        let young = entry
            .metadata()
            .and_then(|m| m.modified())
            .map_or(true, |at| {
                now.duration_since(at).unwrap_or_default() < SWEEP_GRACE
            });
        if young {
            continue;
        }
        if std::fs::remove_dir_all(&folder).is_ok() {
            removed.push(folder);
        }
    }
    removed
}

/// The executables of every running process (`ps`); `None` when the list cannot be had.
#[cfg(target_os = "macos")]
fn running_programs() -> Option<Vec<PathBuf>> {
    let out = std::process::Command::new("/bin/ps")
        .args(["-axww", "-o", "comm="])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let list: Vec<PathBuf> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(PathBuf::from)
        .collect();
    (!list.is_empty()).then_some(list)
}

/// Removes the host program copies no process runs from any more (macOS; at the start of the
/// dispatcher and the app, and in the dispatcher's maintenance round). The copy of the build
/// `program` (the program the caller starts its hosts from) stays for the next host. Nothing is
/// removed when the process list cannot be read. Returns the removed folders.
#[must_use]
pub fn sweep(program: Option<&Path>) -> Vec<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        let Ok(hosts) = crate::paths::hosts_dir() else {
            return Vec::new();
        };
        if !hosts.is_dir() {
            return Vec::new();
        }
        let Some(running) = running_programs() else {
            return Vec::new();
        };
        let build = program
            .map(crate::cli_install::token_reading_cli)
            .filter(|p| helper_bundle_of(p).is_some())
            .and_then(|p| build_of(&p));
        let removed = sweep_in(
            &hosts,
            build.as_deref().map(tag),
            &running,
            SystemTime::now(),
        );
        for folder in &removed {
            tracing::info!(
                event = "worker_host.program_removed",
                build = %folder.file_name().unwrap_or_default().to_string_lossy(),
                "host program copy of an earlier build removed; no process runs it"
            );
        }
        removed
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = program;
        Vec::new()
    }
}

/// Whether the file at `exe` is not the one a process started at `started` runs: it was made
/// after that start (an update put another build there) or it is gone.
#[must_use]
pub fn born_after(exe: &Path, started: SystemTime) -> bool {
    /// `ps` tells a process's age in whole seconds.
    const SLACK: Duration = Duration::from_secs(2);
    match std::fs::metadata(exe) {
        Ok(meta) => meta.created().is_ok_and(|born| born > started + SLACK),
        Err(e) => e.kind() == std::io::ErrorKind::NotFound,
    }
}

/// The executable of process `pid` and when it started (`ps`).
#[cfg(target_os = "macos")]
fn process_of(pid: u32) -> Option<(PathBuf, SystemTime)> {
    let out = std::process::Command::new("/bin/ps")
        .args(["-o", "pid=,ppid=,etime=,comm=", "-p", &pid.to_string()])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let line = crate::autoclean::system::parse_running_ps(text.lines().next()?)?;
    if line.pid != pid || line.command.is_empty() {
        return None;
    }
    let age = Duration::from_secs(u64::try_from(line.age_secs).ok()?);
    Some((
        PathBuf::from(line.command),
        SystemTime::now().checked_sub(age)?,
    ))
}

/// Whether the program of the running worker host `pid` was replaced on disk since it started
/// (macOS, see the module text): its programs have no local network any more. `false` where
/// that cannot happen or cannot be told. A host's program and start are read once.
#[must_use]
pub fn replaced(pid: u32) -> bool {
    #[cfg(target_os = "macos")]
    {
        static SEEN: Mutex<Vec<(u32, PathBuf, SystemTime)>> = Mutex::new(Vec::new());
        let known = SEEN
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .find(|(p, _, _)| *p == pid)
            .map(|(_, exe, at)| (exe.clone(), *at));
        let Some((exe, started)) = known.or_else(|| {
            let found = process_of(pid)?;
            let mut seen = SEEN.lock().unwrap_or_else(PoisonError::into_inner);
            if seen.len() >= 256 {
                seen.clear();
            }
            seen.push((pid, found.0.clone(), found.1));
            Some(found)
        }) else {
            return false;
        };
        exe.is_absolute() && born_after(&exe, started)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = pid;
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn helper_in(dir: &Path, content: &[u8]) -> PathBuf {
        let exe = helper_exe(&dir.join(HELPER_BUNDLE));
        std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
        std::fs::write(&exe, content).unwrap();
        std::fs::write(
            dir.join(HELPER_BUNDLE).join("Contents").join("Info.plist"),
            b"plist",
        )
        .unwrap();
        exe
    }

    fn ok(_: &Path) -> Result<(), String> {
        Ok(())
    }

    fn hash(path: &Path) -> Option<String> {
        crate::build_id::of_file(path)
    }

    #[test]
    fn only_a_service_helper_is_copied() {
        let dir = tempfile::tempdir().unwrap();
        let hosts = dir.path().join("hosts");
        let app = dir.path().join("Gitoodo.app/Contents/Helpers");
        let program = helper_in(&app, b"build one");
        assert_eq!(
            helper_bundle_of(&program),
            Some(app.join(HELPER_BUNDLE)),
            "the helper inside the app"
        );
        // The plain CLI, a development build and the app's own program run as they are.
        for other in [
            dir.path().join("Gitoodo.app/Contents/MacOS/gitoodo"),
            dir.path().join("target/debug/gitoodo"),
            dir.path().join("Other.app/Contents/MacOS/gitoodo"),
        ] {
            assert_eq!(helper_bundle_of(&other), None, "{}", other.display());
            assert_eq!(
                stable_in(&other, &hosts, "abc", &ok, &hash).unwrap(),
                Stable::Same
            );
        }
        assert!(!hosts.exists(), "nothing copied for them");
    }

    #[test]
    fn each_build_gets_its_own_copy_that_is_never_written_again() {
        let dir = tempfile::tempdir().unwrap();
        let hosts = dir.path().join("hosts");
        let app = dir.path().join("Gitoodo.app/Contents/Helpers");
        let program = helper_in(&app, b"build one");
        let one = hash(&program).unwrap();
        let first = stable_in(&program, &hosts, &one, &ok, &hash).unwrap();
        let exe = copy_exe(&hosts, tag(&one));
        assert_eq!(first, Stable::Copied(exe.clone()));
        assert_eq!(first.program(&program), exe);
        assert_eq!(std::fs::read(&exe).unwrap(), b"build one");
        assert!(
            hosts
                .join(tag(&one))
                .join(HELPER_BUNDLE)
                .join("Contents/Info.plist")
                .is_file(),
            "the whole bundle"
        );
        assert_eq!(tag(&one).len(), TAG_LEN);
        // The same build again: the copy as it is.
        assert_eq!(
            stable_in(&program, &hosts, &one, &ok, &hash).unwrap(),
            Stable::Reused(exe.clone())
        );
        // An update puts another build into the app: a new folder, the old copy untouched.
        helper_in(&app, b"build two");
        let two = hash(&program).unwrap();
        let second = stable_in(&program, &hosts, &two, &ok, &hash).unwrap();
        assert_eq!(second, Stable::Copied(copy_exe(&hosts, tag(&two))));
        assert_ne!(tag(&one), tag(&two));
        assert_eq!(std::fs::read(&exe).unwrap(), b"build one");
        // A copy runs as it is.
        assert_eq!(
            stable_in(&exe, &hosts, &one, &ok, &hash).unwrap(),
            Stable::Same
        );
        // No work folder is left behind.
        let left: Vec<_> = std::fs::read_dir(hosts.join(tag(&two)))
            .unwrap()
            .flatten()
            .map(|e| e.file_name())
            .collect();
        assert_eq!(left, vec![std::ffi::OsString::from(HELPER_BUNDLE)]);
    }

    #[test]
    fn a_copy_that_fails_its_checks_is_not_kept() {
        let dir = tempfile::tempdir().unwrap();
        let hosts = dir.path().join("hosts");
        let program = helper_in(&dir.path().join("Gitoodo.app/Contents/Helpers"), b"one");
        let build = hash(&program).unwrap();
        let unsigned = |_: &Path| Err::<(), _>("signature check failed".to_owned());
        assert!(stable_in(&program, &hosts, &build, &unsigned, &hash).is_err());
        assert!(!copy_exe(&hosts, tag(&build)).exists());
        // Replaced while it was copied: the copy is not the build that was asked for.
        assert!(stable_in(&program, &hosts, &"f".repeat(64), &ok, &hash).is_err());
        assert!(!copy_exe(&hosts, &"f".repeat(TAG_LEN)).exists());
        assert_eq!(
            std::fs::read_dir(hosts.join(tag(&build)))
                .unwrap()
                .flatten()
                .count(),
            0,
            "no work folder left"
        );
    }

    // Touching a folder opens it as a file, which Windows refuses; the copies are macOS-only.
    #[cfg(unix)]
    #[test]
    fn the_sweep_keeps_copies_in_use_the_current_one_and_young_ones() {
        let dir = tempfile::tempdir().unwrap();
        let hosts = dir.path().join("hosts");
        for name in ["current", "in-use", "old", "young"] {
            helper_in(&hosts.join(name), name.as_bytes());
        }
        std::fs::write(hosts.join("stray-file"), b"").unwrap();
        let running = vec![
            PathBuf::from("/usr/bin/git"),
            helper_exe(&hosts.join("in-use").join(HELPER_BUNDLE)),
        ];
        let made = SystemTime::now();
        // All of them are young yet: nothing goes.
        assert!(sweep_in(&hosts, Some("current"), &running, made).is_empty());
        let later = made + SWEEP_GRACE + Duration::from_secs(1);
        // Young: touched just now (a host about to start from it).
        std::fs::File::open(hosts.join("young"))
            .unwrap()
            .set_modified(later)
            .unwrap();
        let removed = sweep_in(&hosts, Some("current"), &running, later);
        assert_eq!(removed, vec![hosts.join("old")]);
        for kept in ["current", "in-use", "young"] {
            assert!(hosts.join(kept).is_dir(), "{kept} stays");
        }
        assert!(
            hosts.join("stray-file").is_file(),
            "only folders are copies"
        );
        // Without a current build, an unused old copy goes too.
        let removed = sweep_in(&hosts, None, &running, later + SWEEP_GRACE);
        assert_eq!(removed.len(), 2, "{removed:?}");
        assert!(hosts.join("in-use").is_dir(), "a copy in use never goes");
        // No folder at all: nothing to do.
        assert!(sweep_in(&dir.path().join("none"), None, &[], later).is_empty());
    }

    #[test]
    fn a_program_made_after_the_start_was_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("gitoodo");
        std::fs::write(&exe, b"old build").unwrap();
        let now = SystemTime::now();
        // Started after the file was made: its own program.
        assert!(!born_after(&exe, now));
        // Started long before the file there now was made: replaced.
        assert!(born_after(&exe, now - Duration::from_secs(3600)));
        // Gone altogether.
        assert!(born_after(&dir.path().join("missing"), now));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn this_process_runs_its_own_program() {
        assert!(!replaced(std::process::id()));
        // No such process: nothing can be told.
        assert!(!replaced(u32::MAX - 1));
    }
}
