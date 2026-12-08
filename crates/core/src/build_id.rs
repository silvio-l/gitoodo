//! Build identity of a `gitoodo` CLI: the SHA-256 of its executable. Dev builds all report the
//! same version (`0.1.0`), so the version alone cannot tell an old build from this one; the file
//! hash can, and it is exactly what an install copies and verifies (`satellite_host::install`).
//!
//! A satellite reports the build it runs in its handshake ([`running`], measured when the
//! service starts, so a binary replaced on disk is not mistaken for the running code). The main
//! host compares it with its [`reference`]: the CLI process its own executable (the background
//! service in a macOS app bundle: the bundle's CLI, which is what an install sends), the app the CLI
//! it would install ([`compare_with_file`]).

use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// SHA-256 (lower-case hex) of the file at `path`; `None` when it cannot be read.
#[must_use]
pub fn of_file(path: &Path) -> Option<String> {
    use sha2::{Digest, Sha256};
    let mut file = std::fs::File::open(path).ok()?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0_u8; 256 * 1024];
    loop {
        let n = file.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Some(hasher.finalize().iter().fold(String::new(), |mut out, b| {
        use std::fmt::Write as _;
        let _ = write!(out, "{b:02x}");
        out
    }))
}

/// The executable of this process. On Linux `/proc/self/exe`, which stays the running image even
/// after the file was replaced.
fn own_executable() -> Option<PathBuf> {
    if cfg!(target_os = "linux") {
        let proc = PathBuf::from("/proc/self/exe");
        if proc.exists() {
            return Some(proc);
        }
    }
    std::env::current_exe().ok()
}

static RUNNING: OnceLock<Option<String>> = OnceLock::new();

/// The build this process runs (hash of its executable), measured once. Long-running services
/// call it at start, before anything could replace the file.
#[must_use]
pub fn running() -> Option<&'static str> {
    RUNNING
        .get_or_init(|| own_executable().and_then(|p| of_file(&p)))
        .as_deref()
}

enum Source {
    Running,
    File(Option<PathBuf>),
}

static SOURCE: OnceLock<Source> = OnceLock::new();
static REFERENCE: OnceLock<Option<String>> = OnceLock::new();

/// Makes the CLI at `path` the build satellites are compared with (the app: the CLI it copies to
/// a machine; `None` when it has none, then only versions are compared). Call it before the
/// first handshake; later calls are ignored.
pub fn compare_with_file(path: Option<PathBuf>) {
    let _ = SOURCE.set(Source::File(path));
}

/// The build a satellite must run to count as current; by default this process's own
/// ([`running`]). `None` when it cannot be measured: then only versions are compared.
#[must_use]
pub fn reference() -> Option<&'static str> {
    REFERENCE
        .get_or_init(|| match SOURCE.get_or_init(|| Source::Running) {
            Source::Running => own_executable()
                .and_then(|exe| installed_cli(&exe))
                .and_then(|cli| of_file(&cli))
                .or_else(|| running().map(str::to_owned)),
            Source::File(path) => path.as_deref().and_then(of_file),
        })
        .as_deref()
}

/// The CLI a macOS app bundle copies to worker machines, when `exe` is the copy of that CLI the
/// bundle runs as its background service (`<app>/Contents/Helpers/<service>.app/Contents/MacOS/
/// gitoodo`). That copy is signed as its own helper app, so its file hash differs from the CLI
/// in `<app>/Contents/MacOS/`, which is what an install sends; comparing worker machines with the
/// helper's own hash would call every one of them outdated.
fn installed_cli(exe: &Path) -> Option<PathBuf> {
    let macos = exe.parent()?;
    let helper_contents = macos.parent()?;
    let helper = helper_contents.parent()?;
    let helpers = helper.parent()?;
    let contents = helpers.parent()?;
    let is = |p: &Path, name: &str| p.file_name().is_some_and(|n| n == name);
    let bundle = |p: &Path| p.extension().is_some_and(|e| e == "app");
    if !(is(macos, "MacOS")
        && is(helper_contents, "Contents")
        && bundle(helper)
        && is(helpers, "Helpers")
        && is(contents, "Contents"))
    {
        return None;
    }
    let cli = contents.join("MacOS").join(exe.file_name()?);
    cli.is_file().then_some(cli)
}

/// The CLI a worker machine gets when the dispatcher updates it (#1181): the file whose hash is
/// [`reference`], so a machine is never given a build other than the one it is compared with
/// (an install could otherwise succeed and the machine still count as outdated, again and
/// again). Tried in order: the app bundle's CLI when this process is the service helper's copy
/// ([`installed_cli`]), then this process's own executable. `None` when neither matches (e.g. an
/// app update replaced the file and the service has not restarted yet) or nothing can be
/// measured.
#[must_use]
pub fn own_cli() -> Option<PathBuf> {
    let want = reference()?;
    let exe = own_executable()?;
    installed_cli(&exe)
        .into_iter()
        .chain(std::iter::once(exe))
        .find(|path| of_file(path).as_deref() == Some(want))
}

/// The Git commit this build was made from (#1465, `build.rs`), full and lower-case; `None` for
/// a build without Git metadata. Compared across systems, where the file hashes cannot be.
#[must_use]
pub fn commit() -> Option<&'static str> {
    Some(env!("GITOODO_BUILD_COMMIT")).filter(|c| !c.is_empty())
}

/// The Git folder this build was made from, when it still holds [`commit`]: the source a worker
/// machine on another system is built from (`satellite_update::source`). `None` for a build
/// without one (a release build from an archive, a folder removed since).
#[must_use]
pub fn git_dir() -> Option<PathBuf> {
    Some(env!("GITOODO_BUILD_GIT_DIR"))
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
        .filter(|d| d.is_dir())
}

/// A short form for messages and logs (the first 12 hex digits).
#[must_use]
pub fn short(build: &str) -> &str {
    build.get(..12).unwrap_or(build)
}

/// Size and modification time of a file: the cheap look before a hash ([`Settle`]).
pub type Stamp = (u64, Option<std::time::SystemTime>);

/// The [`Stamp`] of `path`; `None` when it cannot be read (missing while an install copies).
#[must_use]
pub fn stamp(path: &Path) -> Option<Stamp> {
    std::fs::metadata(path)
        .ok()
        .map(|m| (m.len(), m.modified().ok()))
}

/// How long a changed executable must stay unchanged before it is measured (#2068): an install
/// writes it in several steps, and a file that keeps changing is never taken for a new build.
pub const SETTLE: std::time::Duration = std::time::Duration::from_secs(10);

/// Debounce of a service's look at its own executable (#2068). Each look passes the file's
/// current [`Stamp`] (or any other cheap fingerprint) and the time since the watch began;
/// [`Settle::look`] says when the file changed and then stayed unchanged for [`SETTLE`], so that
/// it is worth a hash now. A file that keeps changing is never measured; one version is measured
/// once.
#[derive(Debug, Clone)]
pub struct Settle<T> {
    /// The fingerprint last measured (at first: the one the service started from).
    measured: Option<T>,
    /// A changed fingerprint and since when it is unchanged.
    pending: Option<(Option<T>, std::time::Duration)>,
}

impl<T: PartialEq> Settle<T> {
    /// A watch that takes `start` as measured (the file the service started from).
    #[must_use]
    pub const fn new(start: Option<T>) -> Self {
        Self {
            measured: start,
            pending: None,
        }
    }

    /// Whether the file is worth measuring at `at` (time since the watch began) with the
    /// fingerprint `now`: changed against the last measured one and unchanged for [`SETTLE`].
    /// A missing file is never worth it.
    pub fn look(&mut self, now: Option<T>, at: std::time::Duration) -> bool {
        if now == self.measured {
            self.pending = None;
            return false;
        }
        match &self.pending {
            Some((seen, since)) if *seen == now => {
                if at.saturating_sub(*since) < SETTLE {
                    return false;
                }
                let worth = now.is_some();
                self.measured = now;
                self.pending = None;
                worth
            }
            _ => {
                self.pending = Some((now, at));
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_replaced_executable_is_measured_once_it_stays_unchanged() {
        let secs = std::time::Duration::from_secs;
        let mut w = Settle::new(Some(1));
        // Unchanged: never measured.
        assert!(!w.look(Some(1), secs(5)));
        // Changed: measured only after it kept still for the settle time.
        assert!(!w.look(Some(2), secs(10)));
        assert!(!w.look(Some(2), secs(15)));
        assert!(w.look(Some(2), secs(20)));
        // Measured once, not again.
        assert!(!w.look(Some(2), secs(40)));
        // A file that keeps changing is never measured.
        for (i, stamp) in (3_u64..10).enumerate() {
            let at = secs(50 + 5 * u64::try_from(i).unwrap());
            assert!(!w.look(Some(stamp), at));
        }
        // Back to the measured one before anything settled: nothing to do.
        assert!(!w.look(Some(2), secs(100)));
        assert!(!w.look(Some(2), secs(200)));
        // Missing (an install between removing and copying) is waited out, never measured.
        assert!(!w.look(None, secs(300)));
        assert!(!w.look(None, secs(320)));
        assert!(!w.look(Some(4), secs(330)));
        assert!(w.look(Some(4), secs(340)));
    }

    #[test]
    fn a_stamp_follows_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("gitoodo");
        assert_eq!(stamp(&file), None);
        std::fs::write(&file, b"one").unwrap();
        let first = stamp(&file).unwrap();
        std::fs::write(&file, b"other build").unwrap();
        assert_ne!(stamp(&file), Some(first));
    }

    #[test]
    fn a_file_hash_matches_the_install_checksum() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("gitoodo");
        std::fs::write(&file, b"this build").unwrap();
        assert_eq!(
            of_file(&file).as_deref(),
            Some(crate::orchestration::dispatch::satellite::sha256_hex(b"this build").as_str())
        );
        assert_eq!(of_file(&dir.path().join("none")), None);
    }

    #[test]
    fn the_background_service_compares_with_the_cli_the_app_installs() {
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path().join("Gitoodo.app/Contents");
        let helper = app.join("Helpers/GitoodoService.app/Contents/MacOS/gitoodo");
        let cli = app.join("MacOS/gitoodo");
        std::fs::create_dir_all(helper.parent().unwrap()).unwrap();
        std::fs::create_dir_all(cli.parent().unwrap()).unwrap();
        std::fs::write(&helper, b"helper signature").unwrap();
        assert_eq!(installed_cli(&helper), None, "no CLI beside: own build");
        std::fs::write(&cli, b"app signature").unwrap();
        assert_eq!(installed_cli(&helper), Some(cli.clone()));
        // The CLI itself, or a CLI anywhere else, is its own reference.
        assert_eq!(installed_cli(&cli), None);
        assert_eq!(installed_cli(Path::new("/usr/local/bin/gitoodo")), None);
        let elsewhere = dir
            .path()
            .join("x/Contents/Other/Svc.app/Contents/MacOS/gitoodo");
        assert_eq!(installed_cli(&elsewhere), None);
    }

    #[test]
    fn the_running_build_is_measured() {
        let build = running().unwrap();
        assert_eq!(build.len(), 64);
        assert_eq!(short(build).len(), 12);
        assert_eq!(short("abc"), "abc");
        // Unchanged on disk: this process can install itself.
        assert!(own_cli().is_some());
    }

    /// The tests run from a Git checkout: the commit is embedded, full and lower-case hex.
    #[test]
    fn the_commit_is_embedded() {
        if let Some(commit) = commit() {
            assert!(commit.len() >= 7);
            assert!(
                commit
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            );
        }
    }
}
