//! The build folder of this machine's own updates (`~/.cache/gitoodo-build`, #1465): a machine
//! on another system than its main host builds each Gitoodo update there from source
//! (`remote_build`). Cargo keeps every build's output in `target/` so the next update compiles
//! only what changed, and nothing ever removed it: the incremental caches of the `satellite`
//! profile and the output of profiles no longer built grew by gigabytes with every update, on
//! a Windows worker machine to 50 GB while its disk ran low and its cleanup found nothing.
//!
//! [`trim`] keeps it in bounds (#2694). Only build output goes, never the update's sources,
//! its log or the `installed-commit` marker: the next update builds everything once more, which
//! takes minutes. `target/` goes as a whole when the disk runs low, when it grew past
//! [`CAP_BYTES`], or when no update was built for [`IDLE_SECS`]; the output of another profile (`release` of
//! builds before #1927) goes once it rested [`IDLE_SECS`]. The build's own lock
//! (`remote_build::lock_command`) guards it: while a build holds the folder nothing goes, and
//! while this machine moves the output out of the way a build waits for it. What goes is first
//! renamed into a trash folder (one atomic step) and removed after the lock is given back, with
//! the checks of every removal ([`super::remove`]); a trash folder left behind goes next time.

use super::remove::{self, Scope};
use super::size::{self, Budget};
use super::{Cancel, DAY};
use crate::remote_build::{LOCK, PROFILE, STALE_SECS};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Build output of the updates larger than this goes, also with enough free space.
pub const CAP_BYTES: u64 = 20 * 1024 * 1024 * 1024;

/// Build output no update used for this long goes.
pub const IDLE_SECS: i64 = 7 * DAY;

/// The prefix of a folder that holds what goes, right in the build folder.
const TRASH: &str = "trash-";

/// The longest a removal may take.
const REMOVE_SECS: u64 = 30 * 60;

/// The build folder of this machine's updates below `home`.
#[must_use]
pub fn root(home: &Path) -> PathBuf {
    home.join(".cache").join("gitoodo-build")
}

/// When the build output goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// The disk runs low.
    DiskLow,
    /// It grew past [`CAP_BYTES`].
    TooLarge,
    /// No update used it for [`IDLE_SECS`].
    Idle,
    /// Output of a profile updates no longer build.
    OldProfile,
    /// Left behind by an earlier pass.
    Trash,
}

impl Why {
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::DiskLow => "disk_low",
            Self::TooLarge => "too_large",
            Self::Idle => "idle",
            Self::OldProfile => "old_profile",
            Self::Trash => "trash",
        }
    }
}

/// What [`trim`] found and did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Trimmed {
    /// Bytes that went.
    pub bytes: u64,
    /// What went, and why.
    pub gone: Vec<(PathBuf, Why)>,
    /// An update was being built: nothing of its output went.
    pub building: bool,
}

/// Removes the build output of this machine's updates below `home` when it is due (see the
/// module): all of it under `pressure`. `exclude`: the user's exclusions, which win. Blocking:
/// a large folder takes a while to measure and to remove.
#[must_use]
pub fn trim(home: &Path, pressure: bool, exclude: &[PathBuf], now: i64) -> Trimmed {
    let mut out = Trimmed::default();
    let Ok(scope) = Scope::new(&root(home)) else {
        return out;
    };
    let rules = remove::Rules {
        home: home.to_path_buf(),
        exclude: exclude.to_vec(),
    };
    let dir = scope.root().to_path_buf();
    // Trash of an earlier pass that stopped midway: no build ever uses it.
    let mut trash: Vec<(PathBuf, Why)> = entries(&dir)
        .into_iter()
        .filter(|p| name_of(p).starts_with(TRASH))
        .map(|p| (p, Why::Trash))
        .collect();
    let due: Vec<(PathBuf, Why)> = due(&dir, home, pressure, now)
        .into_iter()
        .filter(|(p, _)| !super::guard::excluded(p, exclude))
        .collect();
    if !due.is_empty() {
        match Lock::take(&dir, now) {
            Ok(Some(lock)) => {
                for (n, (path, why)) in due.into_iter().enumerate() {
                    let to = dir.join(format!("{TRASH}{}-{n}", lock.token));
                    match std::fs::rename(&path, &to) {
                        Ok(()) => trash.push((to, why)),
                        Err(e) => {
                            tracing::info!(event = "autoclean.update_build_kept", target = %path.display(), reason = %e, "update build output not moved");
                        }
                    }
                }
                lock.give_back();
            }
            Ok(None) => {
                out.building = true;
                tracing::info!(
                    event = "autoclean.update_build_kept",
                    target = %dir.display(),
                    reason = "building",
                    "an update is being built"
                );
            }
            Err(e) => {
                tracing::info!(event = "autoclean.update_build_kept", target = %dir.display(), reason = %e, "build folder not locked");
            }
        }
    }
    for (path, why) in trash {
        let cancel = Cancel::new().until(Instant::now() + Duration::from_secs(REMOVE_SECS));
        let done = remove::bind(&scope, &rules, &path)
            .and_then(|b| remove::remove(&scope, &rules, &path, b, &cancel));
        match done {
            Ok(done) => {
                tracing::info!(
                    event = "autoclean.update_build_removed",
                    target = %path.display(),
                    bytes = done.bytes,
                    complete = done.complete,
                    why = why.code(),
                    "build output of this machine's updates removed"
                );
                out.bytes = out.bytes.saturating_add(done.bytes);
                out.gone.push((path, why));
            }
            Err(why) => {
                tracing::info!(event = "autoclean.update_build_kept", target = %path.display(), reason = %why.code(), "update build output not removed");
            }
        }
    }
    out
}

/// What of the build output in `dir` is due, and why.
fn due(dir: &Path, home: &Path, pressure: bool, now: i64) -> Vec<(PathBuf, Why)> {
    let target = dir.join("target");
    if !target.is_dir() {
        return Vec::new();
    }
    if pressure {
        return vec![(target, Why::DiskLow)];
    }
    let budget = || Budget::new(Duration::from_secs(60), 2_000_000);
    // The entries of a profile folder (the program, `deps`, …) change with every build; unknown
    // is never "idle".
    let rested = |p: &Path, depth: usize| {
        size::newest_write(p, depth, budget()).is_some_and(|at| now.saturating_sub(at) >= IDLE_SECS)
    };
    if rested(&target, 2) {
        return vec![(target, Why::Idle)];
    }
    if size::of(&target, home, budget()).bytes >= CAP_BYTES {
        return vec![(target, Why::TooLarge)];
    }
    entries(&target)
        .into_iter()
        .filter(|p| p.is_dir() && name_of(p) != PROFILE && rested(p, 1))
        .map(|p| (p, Why::OldProfile))
        .collect()
}

fn entries(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir)
        .map(|list| list.flatten().map(|e| e.path()).collect())
        .unwrap_or_default()
}

fn name_of(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// The build folder's lock, held by this machine's cleanup (the protocol of
/// `remote_build::lock_command`): a build that comes meanwhile waits.
struct Lock {
    path: PathBuf,
    token: String,
}

impl Lock {
    /// Takes the lock of `dir`; `None` while a build holds it (a beat within [`STALE_SECS`]).
    /// A lock left behind is taken over, as a build would.
    fn take(dir: &Path, now: i64) -> io::Result<Option<Self>> {
        let path = dir.join(LOCK);
        let token = token();
        if path.exists() {
            let beat = std::fs::read_to_string(path.join("beat"))
                .ok()
                .and_then(|b| b.split_whitespace().next()?.parse::<i64>().ok())
                .or_else(|| size::modified(&path));
            if beat.is_none_or(|b| now.saturating_sub(b) <= STALE_SECS) {
                return Ok(None);
            }
            let stale = dir.join(format!("{LOCK}.stale-{token}"));
            if std::fs::rename(&path, &stale).is_err() {
                return Ok(None);
            }
            let _ = std::fs::remove_dir_all(&stale);
        }
        match std::fs::create_dir(&path) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => return Ok(None),
            Err(e) => return Err(e),
        }
        let lock = Self { path, token };
        std::fs::write(lock.path.join("owner"), format!("{}\n", lock.token))?;
        std::fs::write(lock.path.join("beat"), format!("{now} 0\n"))?;
        Ok(Some(lock))
    }

    /// Gives the lock back, only while it is still this one.
    fn give_back(self) {
        let owner = std::fs::read_to_string(self.path.join("owner")).unwrap_or_default();
        if owner.trim() == self.token {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }
}

/// A token of letters and digits, unique across processes in practice.
fn token() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    format!("clean{:x}{nanos:x}", std::process::id())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A build folder as an update leaves it: sources, log, marker and the output of the
    /// current profile and of an older one, `bytes` each.
    fn build_folder(home: &Path, bytes: usize) -> PathBuf {
        let d = root(home);
        std::fs::create_dir_all(d.join("src/crates")).unwrap();
        std::fs::write(d.join("src/Cargo.toml"), "[workspace]").unwrap();
        std::fs::write(d.join("build.log"), "Finished").unwrap();
        std::fs::write(d.join("installed-commit"), "abc1234\n").unwrap();
        for profile in [PROFILE, "release"] {
            let p = d.join("target").join(profile);
            std::fs::create_dir_all(p.join("incremental/s-1")).unwrap();
            crate::autoclean::tests::write_synced(&p.join("incremental/s-1/a.o"), 1, bytes);
        }
        std::fs::write(
            d.join("target/CACHEDIR.TAG"),
            super::super::guard::CACHEDIR_SIGNATURE,
        )
        .unwrap();
        d
    }

    fn home() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let home = std::fs::canonicalize(dir.path()).unwrap();
        (dir, home)
    }

    fn kept_sources(d: &Path) {
        assert!(d.join("src/Cargo.toml").exists());
        assert!(d.join("build.log").exists());
        assert!(d.join("installed-commit").exists());
        assert!(!d.join(LOCK).exists(), "the lock is given back");
    }

    /// The fault on the Windows worker machine: a low disk takes all of the update build's
    /// output; its sources, log and marker stay.
    #[test]
    fn a_low_disk_takes_the_update_build_output() {
        let (_t, home) = home();
        let d = build_folder(&home, 64 * 1024);
        let now = crate::hygiene::now_secs();
        let done = trim(&home, true, &[], now);
        assert!(done.bytes >= 2 * 64 * 1024, "{done:?}");
        assert_eq!(done.gone.len(), 1);
        assert_eq!(done.gone[0].1, Why::DiskLow);
        assert!(!d.join("target").exists());
        kept_sources(&d);
        // Nothing left behind: a second pass finds nothing.
        assert_eq!(trim(&home, true, &[], now), Trimmed::default());
    }

    /// With enough space a fresh, small build output stays; an older profile's goes once it
    /// rested, and everything once no update was built for a week.
    #[test]
    fn fresh_output_stays_and_rested_output_goes() {
        let (_t, home) = home();
        let d = build_folder(&home, 1024);
        let now = crate::hygiene::now_secs();
        assert_eq!(trim(&home, false, &[], now), Trimmed::default());
        assert!(d.join("target").join(PROFILE).exists());
        // The current profile was built just now, the old one long ago.
        let later = now + IDLE_SECS + 10;
        std::fs::write(d.join("target").join(PROFILE).join("fresh"), "1").unwrap();
        let p = d.join("target").join(PROFILE);
        set_modified(&p, later);
        set_modified(&p.join("incremental"), later);
        set_modified(&p.join("fresh"), later);
        set_modified(&d.join("target"), later);
        let done = trim(&home, false, &[], later);
        assert_eq!(done.gone.len(), 1, "{done:?}");
        assert_eq!(done.gone[0].1, Why::OldProfile);
        assert!(!d.join("target/release").exists());
        assert!(d.join("target").join(PROFILE).exists());
        // A week later nothing was built: all of it goes.
        let done = trim(&home, false, &[], later + IDLE_SECS + 10);
        assert_eq!(done.gone.len(), 1, "{done:?}");
        assert_eq!(done.gone[0].1, Why::Idle);
        assert!(!d.join("target").exists());
        kept_sources(&d);
    }

    /// While a build holds the folder nothing goes; a lock left behind is taken over, and the
    /// user's exclusion wins.
    #[test]
    fn a_running_build_and_the_users_exclusion_keep_it() {
        let (_t, home) = home();
        let d = build_folder(&home, 4096);
        let now = crate::hygiene::now_secs();
        std::fs::create_dir(d.join(LOCK)).unwrap();
        std::fs::write(d.join(LOCK).join("owner"), "builder1234\n").unwrap();
        std::fs::write(d.join(LOCK).join("beat"), format!("{} 12\n", now - 10)).unwrap();
        let done = trim(&home, true, &[], now);
        assert!(done.building && done.gone.is_empty(), "{done:?}");
        assert!(d.join("target").exists());
        assert_eq!(
            std::fs::read_to_string(d.join(LOCK).join("owner")).unwrap(),
            "builder1234\n",
            "the build keeps its lock"
        );
        // The build died long ago, but the user excluded the folder.
        let later = now + STALE_SECS + 10;
        let excluded = trim(&home, true, std::slice::from_ref(&d), later);
        assert_eq!(excluded, Trimmed::default());
        assert!(d.join("target").exists());
        // Without the exclusion the lock left behind is taken over.
        let done = trim(&home, true, &[], later);
        assert_eq!(done.gone.len(), 1, "{done:?}");
        assert!(!d.join("target").exists());
        kept_sources(&d);
    }

    /// Trash an earlier pass left behind goes, also with enough space.
    #[test]
    fn trash_left_behind_goes() {
        let (_t, home) = home();
        let d = build_folder(&home, 1024);
        std::fs::create_dir_all(d.join("trash-clean1-0/satellite")).unwrap();
        std::fs::write(d.join("trash-clean1-0/satellite/a.o"), vec![1_u8; 4096]).unwrap();
        let done = trim(&home, false, &[], crate::hygiene::now_secs());
        assert_eq!(done.gone.len(), 1, "{done:?}");
        assert_eq!(done.gone[0].1, Why::Trash);
        assert!(done.bytes >= 4096);
        assert!(!d.join("trash-clean1-0").exists());
        assert!(d.join("target").join(PROFILE).exists());
        kept_sources(&d);
    }

    /// No build folder: nothing to do.
    #[test]
    fn no_build_folder_is_nothing_to_do() {
        let (_t, home) = home();
        assert_eq!(
            trim(&home, true, &[], crate::hygiene::now_secs()),
            Trimmed::default()
        );
    }

    fn set_modified(path: &Path, at: i64) {
        let when = std::time::UNIX_EPOCH + Duration::from_secs(u64::try_from(at).unwrap());
        #[cfg(windows)]
        let file = {
            use std::os::windows::fs::OpenOptionsExt as _;
            std::fs::File::options()
                .write(true)
                .custom_flags(0x0200_0000)
                .open(path)
        };
        #[cfg(not(windows))]
        let file = if path.is_dir() {
            std::fs::File::open(path)
        } else {
            std::fs::File::options().write(true).open(path)
        };
        file.unwrap().set_modified(when).unwrap();
    }
}
