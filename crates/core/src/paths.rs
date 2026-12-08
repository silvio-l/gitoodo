//! Where app, CLI and daemon keep their files, resolved without Tauri.
//!
//! [`config_dir`] is the folder the app gets from Tauri's `app_config_dir()` (identifier
//! [`IDENTIFIER`]), so the CLI and the daemon read the same `settings.json` and the
//! same account list. [`state_dir`] holds the service state (the SQLite file, leases, the records
//! and sockets of running sessions); it lies where cleaning up caches does not reach it (#2572).
//! Environment overrides exist for tests and service setups.

use std::path::PathBuf;

/// The app identifier as a literal, for `concat!` (launchd labels, helper bundle id). The single
/// Rust source of the identifier; everything else derives from it. The files that cannot derive it
/// (Tauri config, Info.plists, entitlements, LaunchAgents, scripts) are held equal to it by
/// `scripts/check-identifier.py` and the tests in `src-tauri/src/identity_files.rs`.
#[macro_export]
macro_rules! app_identifier {
    () => {
        "de.gitoodo.app"
    };
}

/// Bundle identifier of the app (macOS bundle id, Tauri identifier, MSIX identity name); the
/// folder name below the platform's config, state and log roots.
pub const IDENTIFIER: &str = app_identifier!();

/// Bundle identifier of the service helper (`Gitoodo.app/Contents/Helpers/GitoodoService.app`).
pub const SERVICE_HELPER_IDENTIFIER: &str = concat!(app_identifier!(), ".service");

/// Identifier of the test build with the `test-access` feature (own folders, never the user's).
pub const TEST_ACCESS_IDENTIFIER: &str = concat!(app_identifier!(), ".testaccess");

macro_rules! apple_team_id {
    () => {
        "Q7V3X27S2U"
    };
}

/// Apple team that signs the macOS builds; prefix of the App IDs and the keychain access group.
pub const APPLE_TEAM_ID: &str = apple_team_id!();

/// The app's keychain access group (`<team>.<identifier>`), shared by app and service helper.
pub const KEYCHAIN_GROUP: &str = concat!(apple_team_id!(), ".", app_identifier!());

/// Overrides the config folder (settings, accounts).
pub const CONFIG_DIR_ENV: &str = "GITOODO_CONFIG_DIR";
/// Overrides the daemon state folder (SQLite, socket on macOS).
pub const STATE_DIR_ENV: &str = "GITOODO_STATE_DIR";

/// Test profile of the test-access build (#1191): one folder that holds every folder of that
/// instance (`config`, `state`, `logs`, `bin` below it) and wins over [`CONFIG_DIR_ENV`],
/// [`STATE_DIR_ENV`], [`LOG_DIR_ENV`] and [`BIN_DIR_ENV`]. Only a process that called
/// [`honour_test_profile`] reads it; release and store builds never do.
pub const TEST_PROFILE_ENV: &str = "GITOODO_TEST_PROFILE";

static TEST_PROFILE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Makes the path functions of this process follow [`TEST_PROFILE_ENV`]; the test-access app
/// calls it first thing.
pub fn honour_test_profile() {
    TEST_PROFILE.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// The value of `key` under `env` with the test profile applied: with [`TEST_PROFILE_ENV`] set,
/// each folder variable names its subfolder of the profile, whatever it says itself.
#[must_use]
pub fn with_test_profile(env: &dyn Fn(&str) -> Option<String>, key: &str) -> Option<String> {
    let sub = match key {
        CONFIG_DIR_ENV => "config",
        STATE_DIR_ENV => "state",
        LOG_DIR_ENV => "logs",
        BIN_DIR_ENV => "bin",
        _ => return env(key),
    };
    match non_empty(env, TEST_PROFILE_ENV) {
        Some(profile) => Some(profile.join(sub).to_string_lossy().into_owned()),
        None => env(key),
    }
}

/// Config folder of the test-access build: [`CONFIG_DIR_ENV`] (after the test profile, see
/// [`with_test_profile`]) when set, else `default`, Tauri's folder of the test identifier. Two
/// instances with different folders share no settings file.
#[must_use]
pub fn test_access_config_dir_for(
    env: &dyn Fn(&str) -> Option<String>,
    default: PathBuf,
) -> PathBuf {
    non_empty(&|key| with_test_profile(env, key), CONFIG_DIR_ENV).unwrap_or(default)
}

/// Log folder of the test-access build: the overrides of [`log_dir_for`] ([`LOG_DIR_ENV`], else
/// `<state dir>/logs`, after the test profile) when set, else `default`, Tauri's log folder of the
/// test identifier.
#[must_use]
pub fn test_access_log_dir_for(env: &dyn Fn(&str) -> Option<String>, default: PathBuf) -> PathBuf {
    log_dir_override(&|key| with_test_profile(env, key)).unwrap_or(default)
}

/// Whether the test-access build runs with a config folder of its own instead of the shared one of
/// its identifier.
#[must_use]
pub fn test_access_isolated_for(env: &dyn Fn(&str) -> Option<String>) -> bool {
    non_empty(&|key| with_test_profile(env, key), CONFIG_DIR_ENV).is_some()
}

/// [`test_access_config_dir_for`] with the process environment.
#[must_use]
pub fn test_access_config_dir(default: PathBuf) -> PathBuf {
    test_access_config_dir_for(&process_env, default)
}

/// [`test_access_log_dir_for`] with the process environment.
#[must_use]
pub fn test_access_log_dir(default: PathBuf) -> PathBuf {
    test_access_log_dir_for(&process_env, default)
}

/// [`test_access_isolated_for`] with the process environment.
#[must_use]
pub fn test_access_isolated() -> bool {
    test_access_isolated_for(&process_env)
}

/// Target platform the paths are resolved for; a parameter so all three are testable anywhere.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    Linux,
    MacOs,
    Windows,
}

impl Platform {
    /// The platform this build runs on (other Unixes resolve like Linux).
    #[must_use]
    pub const fn current() -> Self {
        if cfg!(target_os = "macos") {
            Self::MacOs
        } else if cfg!(windows) {
            Self::Windows
        } else {
            Self::Linux
        }
    }
}

/// The folder could not be resolved because the environment lacks the home or app data path.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
#[error("cannot resolve the {0} folder: environment variable {1} is not set")]
pub struct PathError(&'static str, &'static str);

fn non_empty(env: &dyn Fn(&str) -> Option<String>, key: &str) -> Option<PathBuf> {
    env(key).filter(|v| !v.is_empty()).map(PathBuf::from)
}

fn home(env: &dyn Fn(&str) -> Option<String>, what: &'static str) -> Result<PathBuf, PathError> {
    non_empty(env, "HOME").ok_or(PathError(what, "HOME"))
}

/// Config folder for `platform` under the environment `env`; matches Tauri's
/// `app_config_dir()`: `$XDG_CONFIG_HOME` or `~/.config` (Linux), `~/Library/Application Support`
/// (macOS, inside the sandbox container for store builds because `HOME` points there),
/// `%APPDATA%` (Windows), each joined with [`IDENTIFIER`].
///
/// # Errors
/// The needed home or app data variable is missing.
pub fn config_dir_for(
    platform: Platform,
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<PathBuf, PathError> {
    if let Some(dir) = non_empty(env, CONFIG_DIR_ENV) {
        return Ok(dir);
    }
    let root = match platform {
        Platform::Linux => match non_empty(env, "XDG_CONFIG_HOME") {
            Some(dir) => dir,
            None => home(env, "config")?.join(".config"),
        },
        Platform::MacOs => home(env, "config")?.join("Library/Application Support"),
        Platform::Windows => non_empty(env, "APPDATA").ok_or(PathError("config", "APPDATA"))?,
    };
    Ok(root.join(IDENTIFIER))
}

/// Service state folder: `$XDG_STATE_HOME` or `~/.local/state` (Linux), `%LOCALAPPDATA%`
/// (Windows), each joined with [`IDENTIFIER`]; `~/Library/Application Support/<id>/state` (macOS,
/// inside the sandbox container for store builds). Not `~/Library/Caches`: users, cleaning tools
/// and macOS itself empty that at any time, and with it went running sessions and leases
/// (#2572); [`legacy_state_dir_for`] is the folder it used to be, moved once by
/// [`crate::state_migration`].
///
/// # Errors
/// The needed home or app data variable is missing.
pub fn state_dir_for(
    platform: Platform,
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<PathBuf, PathError> {
    if let Some(dir) = non_empty(env, STATE_DIR_ENV) {
        return Ok(dir);
    }
    let root = match platform {
        Platform::Linux => match non_empty(env, "XDG_STATE_HOME") {
            Some(dir) => dir,
            None => home(env, "state")?.join(".local/state"),
        },
        Platform::MacOs => {
            return Ok(home(env, "state")?
                .join("Library/Application Support")
                .join(IDENTIFIER)
                .join(MAC_STATE_SUBDIR));
        }
        Platform::Windows => {
            non_empty(env, "LOCALAPPDATA").ok_or(PathError("state", "LOCALAPPDATA"))?
        }
    };
    Ok(root.join(IDENTIFIER))
}

/// Subfolder of the macOS config folder that holds the state, apart from the settings.
const MAC_STATE_SUBDIR: &str = "state";

/// Where the state folder was before #2572: `~/Library/Caches/<id>` on macOS; `None` on the other
/// platforms (their folder never moved) and when [`STATE_DIR_ENV`] names the folder.
#[must_use]
pub fn legacy_state_dir_for(
    platform: Platform,
    env: &dyn Fn(&str) -> Option<String>,
) -> Option<PathBuf> {
    if platform != Platform::MacOs || non_empty(env, STATE_DIR_ENV).is_some() {
        return None;
    }
    Some(
        home(env, "state")
            .ok()?
            .join("Library/Caches")
            .join(IDENTIFIER),
    )
}

/// Overrides the log folder of the app and the services.
pub const LOG_DIR_ENV: &str = "GITOODO_LOG_DIR";

/// Log folder shared by the app and every service process (one file per process, see
/// [`crate::logging`]): `~/Library/Logs/<id>` (macOS, Tauri's `app_log_dir()`),
/// `%LOCALAPPDATA%\<id>\logs` (Windows, the same), `$XDG_STATE_HOME/gitoodo/logs` or
/// `~/.local/state/gitoodo/logs` (Linux). [`LOG_DIR_ENV`] wins; with only [`STATE_DIR_ENV`] set
/// (tests, isolated setups) the logs go to `<state dir>/logs`, so they stay inside that setup.
///
/// # Errors
/// The needed home or app data variable is missing.
pub fn log_dir_for(
    platform: Platform,
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<PathBuf, PathError> {
    if let Some(dir) = log_dir_override(env) {
        return Ok(dir);
    }
    Ok(match platform {
        Platform::Linux => match non_empty(env, "XDG_STATE_HOME") {
            Some(dir) => dir,
            None => home(env, "log")?.join(".local/state"),
        }
        .join("gitoodo")
        .join("logs"),
        Platform::MacOs => home(env, "log")?.join("Library/Logs").join(IDENTIFIER),
        Platform::Windows => non_empty(env, "LOCALAPPDATA")
            .ok_or(PathError("log", "LOCALAPPDATA"))?
            .join(IDENTIFIER)
            .join("logs"),
    })
}

/// The log folder an override names: [`LOG_DIR_ENV`], else `<`[`STATE_DIR_ENV`]`>/logs`.
fn log_dir_override(env: &dyn Fn(&str) -> Option<String>) -> Option<PathBuf> {
    non_empty(env, LOG_DIR_ENV)
        .or_else(|| non_empty(env, STATE_DIR_ENV).map(|dir| dir.join("logs")))
}

/// [`log_dir_for`] on this platform with the process environment.
///
/// # Errors
/// See [`log_dir_for`].
pub fn log_dir() -> Result<PathBuf, PathError> {
    log_dir_for(Platform::current(), &process_env)
}

/// Overrides the folder of the stable CLI copy.
pub const BIN_DIR_ENV: &str = "GITOODO_BIN_DIR";

/// Stable per-user folder of the installed `gitoodo` CLI that the system services run (#355), so
/// moving or updating the app does not break them: `~/Library/Application Support/<id>/bin`
/// (macOS), `$XDG_DATA_HOME` or `~/.local/share` + `<id>/bin` (Linux),
/// `%LOCALAPPDATA%\<id>\bin` (Windows).
///
/// # Errors
/// The needed home or app data variable is missing.
pub fn bin_dir_for(
    platform: Platform,
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<PathBuf, PathError> {
    if let Some(dir) = non_empty(env, BIN_DIR_ENV) {
        return Ok(dir);
    }
    let root = match platform {
        Platform::Linux => match non_empty(env, "XDG_DATA_HOME") {
            Some(dir) => dir,
            None => home(env, "bin")?.join(".local/share"),
        },
        Platform::MacOs => home(env, "bin")?.join("Library/Application Support"),
        Platform::Windows => {
            non_empty(env, "LOCALAPPDATA").ok_or(PathError("bin", "LOCALAPPDATA"))?
        }
    };
    Ok(root.join(IDENTIFIER).join("bin"))
}

/// [`bin_dir_for`] on this platform with the process environment.
///
/// # Errors
/// See [`bin_dir_for`].
pub fn bin_dir() -> Result<PathBuf, PathError> {
    bin_dir_for(Platform::current(), &process_env)
}

/// Folder of the versioned host programs (macOS, `crate::host_program`): `<bin>/hosts`, one
/// subfolder per build of the service helper the worker hosts and own sessions run from, beside
/// the stable CLI copy and with its overrides (test profile, [`BIN_DIR_ENV`]).
///
/// # Errors
/// See [`bin_dir_for`].
pub fn hosts_dir_for(
    platform: Platform,
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<PathBuf, PathError> {
    bin_dir_for(platform, env).map(|dir| dir.join("hosts"))
}

/// [`hosts_dir_for`] on this platform with the process environment.
///
/// # Errors
/// See [`bin_dir_for`].
pub fn hosts_dir() -> Result<PathBuf, PathError> {
    hosts_dir_for(Platform::current(), &process_env)
}

/// Longest Unix socket path that fits `sun_path` on macOS (104 bytes with the NUL), with a margin.
pub const MAX_UNIX_SOCKET_PATH: usize = 100;

/// Subfolder of `HOME` that holds short socket folders when `<dir>/<name>` exceeds `sun_path`
/// (#2633, #2908). It lies outside every cache and temp folder, so nothing clears it.
pub const SHORT_SOCKET_DIR_NAME: &str = ".gitoodo-sock";

fn short_dir_hash(dir: &std::path::Path) -> String {
    use sha2::{Digest as _, Sha256};
    let clean: PathBuf = dir.components().collect();
    Sha256::digest(clean.as_os_str().as_encoded_bytes())
        .iter()
        .take(4)
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Per-user private folder in `/tmp` for the rare case where `HOME` is unset or so long itself
/// that `<HOME>/.gitoodo-sock/<hash>/<name>` would exceed `sun_path` as well. Verified to be a
/// real `0700` directory owned by this user so a squatter or link in `/tmp` is never used.
#[cfg(unix)]
fn user_temp_socket_root() -> Option<PathBuf> {
    use std::os::unix::fs::{DirBuilderExt as _, MetadataExt as _, PermissionsExt as _};
    let uid = nix::unistd::getuid().as_raw();
    let base = PathBuf::from(format!("/tmp/gitoodo-{uid}"));
    match std::fs::DirBuilder::new().mode(0o700).create(&base) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(_) => return None,
    }
    let meta = std::fs::symlink_metadata(&base).ok()?;
    if !meta.file_type().is_dir() || meta.uid() != uid {
        return None;
    }
    if meta.mode() & 0o777 != 0o700 {
        std::fs::set_permissions(&base, std::fs::Permissions::from_mode(0o700)).ok()?;
    }
    Some(base)
}

/// Path of the Unix socket `name` for `dir` under `env`: `<dir>/<name>` when it fits `sun_path`,
/// otherwise `<HOME>/.gitoodo-sock/<hash of dir>/<name>` (#2908), or
/// `/tmp/gitoodo-<uid>/<hash of dir>/<name>` when `HOME` is missing or too long itself.
#[must_use]
pub fn unix_socket_in_for(
    dir: &std::path::Path,
    name: &str,
    env: &dyn Fn(&str) -> Option<String>,
) -> PathBuf {
    let direct = dir.join(name);
    if direct.as_os_str().len() <= MAX_UNIX_SOCKET_PATH {
        return direct;
    }
    let hash = short_dir_hash(dir);
    if let Some(home) = non_empty(env, "HOME") {
        let in_home = home.join(SHORT_SOCKET_DIR_NAME).join(&hash).join(name);
        if in_home.as_os_str().len() <= MAX_UNIX_SOCKET_PATH {
            return in_home;
        }
    }
    #[cfg(unix)]
    if let Some(base) = user_temp_socket_root() {
        let in_tmp = base.join(&hash).join(name);
        if in_tmp.as_os_str().len() <= MAX_UNIX_SOCKET_PATH {
            return in_tmp;
        }
    }
    direct
}

/// [`unix_socket_in_for`] with the process environment.
#[must_use]
pub fn unix_socket_in(dir: &std::path::Path, name: &str) -> PathBuf {
    unix_socket_in_for(dir, name, &process_env)
}

/// Where the daemon listens. Unix: a socket file inside a 0700 folder (`$XDG_RUNTIME_DIR/gitoodo`
/// on Linux when set, otherwise the state folder, or a short per-user folder when that path is too
/// long for `sun_path`). Windows: a per-user named pipe.
///
/// # Errors
/// The needed home, app data or user variable is missing.
pub fn socket_path_for(
    platform: Platform,
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<PathBuf, PathError> {
    match platform {
        Platform::Windows => {
            let user =
                account_name_with(env, system_account_name).ok_or(PathError("pipe", "USERNAME"))?;
            let safe: String = user
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
                .collect();
            Ok(PathBuf::from(format!(r"\\.\pipe\gitoodo-{safe}")))
        }
        Platform::Linux if env(STATE_DIR_ENV).is_none_or(|v| v.is_empty()) => {
            let dir = match non_empty(env, "XDG_RUNTIME_DIR") {
                Some(dir) => dir.join("gitoodo"),
                None => state_dir_for(platform, env)?,
            };
            Ok(unix_socket_in_for(&dir, "daemon.sock", env))
        }
        _ => Ok(unix_socket_in_for(
            &state_dir_for(platform, env)?,
            "daemon.sock",
            env,
        )),
    }
}

/// The account name the per-user pipes carry on Windows: `USERNAME`, else what `system` says.
/// An agent CLI may run its commands without `USERNAME` (Codex on Windows does); taking the
/// variable alone, `gitoodo worker` then found neither the satellite nor its worker host.
#[must_use]
pub fn account_name_with(
    env: &dyn Fn(&str) -> Option<String>,
    system: impl FnOnce() -> Option<String>,
) -> Option<String> {
    env("USERNAME").filter(|v| !v.is_empty()).or_else(system)
}

/// [`account_name_with`] with the process environment and the system's answer (Windows).
#[must_use]
pub fn account_name() -> Option<String> {
    account_name_with(&process_env, system_account_name)
}

/// The account this process runs as, asked of the system; only Windows needs it.
fn system_account_name() -> Option<String> {
    #[cfg(windows)]
    {
        gitoodo_pipe_security::account_name()
    }
    #[cfg(not(windows))]
    {
        None
    }
}

fn plain_env(key: &str) -> Option<String> {
    std::env::var(key).ok()
}

/// The process environment, with the test profile applied once [`honour_test_profile`] ran.
pub(crate) fn process_env(key: &str) -> Option<String> {
    if TEST_PROFILE.load(std::sync::atomic::Ordering::Relaxed) {
        with_test_profile(&plain_env, key)
    } else {
        plain_env(key)
    }
}

/// [`config_dir_for`] on this platform with the process environment.
///
/// # Errors
/// See [`config_dir_for`].
pub fn config_dir() -> Result<PathBuf, PathError> {
    config_dir_for(Platform::current(), &process_env)
}

/// Whether `dir` is the configuration the registered services use. Their definitions (launchd,
/// login item, systemd, scheduled task) set no [`CONFIG_DIR_ENV`], so that is the default
/// folder; an isolated setup (tests, a second profile) has its own and no service to hand over
/// to (#593).
#[must_use]
pub fn is_service_config_for(
    platform: Platform,
    env: &dyn Fn(&str) -> Option<String>,
    dir: &std::path::Path,
) -> bool {
    let without_override = |key: &str| {
        if key == CONFIG_DIR_ENV {
            None
        } else {
            env(key)
        }
    };
    config_dir_for(platform, &without_override).is_ok_and(|default| default == dir)
}

/// [`is_service_config_for`] on this platform with the process environment.
#[must_use]
pub fn is_service_config(dir: &std::path::Path) -> bool {
    is_service_config_for(Platform::current(), &process_env, dir)
}

/// Whether `dir` is the state folder the registered services use (no [`STATE_DIR_ENV`] override to
/// a different folder).
#[must_use]
pub fn is_service_state_for(
    platform: Platform,
    env: &dyn Fn(&str) -> Option<String>,
    dir: &std::path::Path,
) -> bool {
    let without_override = |key: &str| {
        if key == STATE_DIR_ENV { None } else { env(key) }
    };
    state_dir_for(platform, &without_override).is_ok_and(|default| default == dir)
}

/// [`is_service_state_for`] on this platform with the process environment.
#[must_use]
pub fn is_service_state(dir: &std::path::Path) -> bool {
    is_service_state_for(Platform::current(), &process_env, dir)
}

/// [`state_dir_for`] on this platform with the process environment.
///
/// # Errors
/// See [`state_dir_for`].
pub fn state_dir() -> Result<PathBuf, PathError> {
    let dir = state_dir_for(Platform::current(), &process_env)?;
    static WATCH: std::sync::Mutex<StateDirWatch> = std::sync::Mutex::new(StateDirWatch::new());
    let missing = {
        let mut watch = WATCH
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        watch.observe(dir.exists())
    };
    if missing {
        tracing::warn!(
            event = "paths.state_dir_vanished",
            path = %dir.display(),
            "state folder is missing while running; it will be recreated empty"
        );
    }
    Ok(dir)
}

/// Remembers per process that the state folder existed, so a later disappearance is
/// reported once, while a fresh install without the folder stays silent.
struct StateDirWatch {
    seen: bool,
    warned: bool,
}

impl StateDirWatch {
    const fn new() -> Self {
        Self {
            seen: false,
            warned: false,
        }
    }

    /// Feeds one observation; returns `true` exactly once per disappearance.
    fn observe(&mut self, exists: bool) -> bool {
        if exists {
            self.seen = true;
            self.warned = false;
            return false;
        }
        if self.seen && !self.warned {
            self.warned = true;
            return true;
        }
        false
    }
}

/// [`socket_path_for`] on this platform with the process environment.
///
/// # Errors
/// See [`socket_path_for`].
pub fn socket_path() -> Result<PathBuf, PathError> {
    socket_path_for(Platform::current(), &process_env)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn vanished_state_dir_warns_once_and_a_fresh_install_never() {
        let mut fresh = StateDirWatch::new();
        assert!(!fresh.observe(false));
        assert!(!fresh.observe(false));

        let mut watch = StateDirWatch::new();
        assert!(!watch.observe(true));
        assert!(watch.observe(false), "first miss after it existed warns");
        assert!(!watch.observe(false), "no repeat while it stays gone");
        assert!(!watch.observe(true));
        assert!(watch.observe(false), "a new disappearance warns again");
    }

    fn env(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> + use<> {
        let map: HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        move |key| map.get(key).cloned()
    }

    #[test]
    fn only_the_default_config_is_the_services_config() {
        let default = PathBuf::from("/Users/u/Library/Application Support").join(IDENTIFIER);
        let plain = env(&[("HOME", "/Users/u")]);
        assert!(is_service_config_for(Platform::MacOs, &plain, &default));
        let isolated = env(&[("HOME", "/Users/u"), (CONFIG_DIR_ENV, "/tmp/x")]);
        assert!(!is_service_config_for(
            Platform::MacOs,
            &isolated,
            std::path::Path::new("/tmp/x")
        ));
        assert!(
            is_service_config_for(Platform::MacOs, &isolated, &default),
            "an override naming the default folder still shares it"
        );
        assert!(!is_service_config_for(Platform::MacOs, &env(&[]), &default));
    }

    #[test]
    fn test_access_folders_follow_config_dir_then_the_profile() {
        let default =
            PathBuf::from("/Users/u/Library/Application Support/de.gitoodo.app.testaccess");
        let logs = PathBuf::from("/Users/u/Library/Logs/de.gitoodo.app.testaccess");
        // Nothing set: Tauri's folders of the test identifier, shared by every test instance.
        let plain = env(&[("HOME", "/Users/u")]);
        assert_eq!(test_access_config_dir_for(&plain, default.clone()), default);
        assert_eq!(test_access_log_dir_for(&plain, logs.clone()), logs);
        assert!(!test_access_isolated_for(&plain));
        // GITOODO_CONFIG_DIR alone moves the settings, the state folder moves the logs.
        let a = env(&[
            (CONFIG_DIR_ENV, "/tmp/a/cfg"),
            (STATE_DIR_ENV, "/tmp/a/state"),
        ]);
        let b = env(&[(CONFIG_DIR_ENV, "/tmp/b/cfg")]);
        assert_eq!(
            test_access_config_dir_for(&a, default.clone()),
            PathBuf::from("/tmp/a/cfg")
        );
        assert_eq!(
            test_access_config_dir_for(&b, default.clone()),
            PathBuf::from("/tmp/b/cfg")
        );
        assert_eq!(
            test_access_log_dir_for(&a, logs.clone()),
            PathBuf::from("/tmp/a/state/logs")
        );
        assert_eq!(test_access_log_dir_for(&b, logs.clone()), logs);
        assert!(test_access_isolated_for(&a) && test_access_isolated_for(&b));
        // The profile wins over every folder variable and holds all four folders.
        let p = env(&[
            (TEST_PROFILE_ENV, "/tmp/p"),
            (CONFIG_DIR_ENV, "/tmp/a/cfg"),
            (LOG_DIR_ENV, "/tmp/a/logs"),
            ("HOME", "/Users/u"),
        ]);
        assert_eq!(
            test_access_config_dir_for(&p, default.clone()),
            PathBuf::from("/tmp/p/config")
        );
        assert_eq!(
            test_access_log_dir_for(&p, logs),
            PathBuf::from("/tmp/p/logs")
        );
        let profiled = |key: &str| with_test_profile(&p, key);
        assert_eq!(
            state_dir_for(Platform::MacOs, &profiled).unwrap(),
            PathBuf::from("/tmp/p/state")
        );
        assert_eq!(
            bin_dir_for(Platform::MacOs, &profiled).unwrap(),
            PathBuf::from("/tmp/p/bin")
        );
        assert_eq!(with_test_profile(&p, "HOME").as_deref(), Some("/Users/u"));
        // An empty profile counts as unset.
        let empty = env(&[(TEST_PROFILE_ENV, ""), (CONFIG_DIR_ENV, "/tmp/a/cfg")]);
        assert_eq!(
            test_access_config_dir_for(&empty, default),
            PathBuf::from("/tmp/a/cfg")
        );
    }

    #[test]
    fn release_folders_ignore_the_test_profile() {
        // The release resolution reads the variables as they are: the profile changes nothing.
        let e = env(&[("HOME", "/Users/u"), (TEST_PROFILE_ENV, "/tmp/p")]);
        assert_eq!(
            config_dir_for(Platform::MacOs, &e).unwrap(),
            PathBuf::from("/Users/u/Library/Application Support/de.gitoodo.app")
        );
        assert_eq!(
            state_dir_for(Platform::MacOs, &e).unwrap(),
            PathBuf::from("/Users/u/Library/Application Support/de.gitoodo.app/state")
        );
        assert_eq!(
            log_dir_for(Platform::MacOs, &e).unwrap(),
            PathBuf::from("/Users/u/Library/Logs/de.gitoodo.app")
        );
    }

    /// #2572: the state lies outside the caches on macOS, beside (not in) the settings; the other
    /// platforms and the override stay as they were.
    #[test]
    fn state_dir_per_platform_and_override() {
        let e = env(&[("HOME", "/Users/u"), ("LOCALAPPDATA", r"C:\L")]);
        let mac = state_dir_for(Platform::MacOs, &e).unwrap();
        assert_eq!(
            mac,
            PathBuf::from("/Users/u/Library/Application Support/de.gitoodo.app/state")
        );
        assert!(!mac.starts_with("/Users/u/Library/Caches"));
        assert_ne!(mac, config_dir_for(Platform::MacOs, &e).unwrap());
        assert_eq!(
            socket_path_for(Platform::MacOs, &e).unwrap(),
            mac.join("daemon.sock")
        );
        assert_eq!(
            legacy_state_dir_for(Platform::MacOs, &e),
            Some(PathBuf::from("/Users/u/Library/Caches/de.gitoodo.app"))
        );
        assert_eq!(
            state_dir_for(Platform::Linux, &e).unwrap(),
            PathBuf::from("/Users/u/.local/state/de.gitoodo.app")
        );
        assert_eq!(
            state_dir_for(Platform::Windows, &e).unwrap(),
            PathBuf::from(r"C:\L").join(IDENTIFIER)
        );
        assert_eq!(legacy_state_dir_for(Platform::Linux, &e), None);
        assert_eq!(legacy_state_dir_for(Platform::Windows, &e), None);
        // The override wins everywhere and has no former folder.
        let o = env(&[("HOME", "/Users/u"), (STATE_DIR_ENV, "/s")]);
        for platform in [Platform::MacOs, Platform::Linux, Platform::Windows] {
            assert_eq!(state_dir_for(platform, &o).unwrap(), PathBuf::from("/s"));
            assert_eq!(legacy_state_dir_for(platform, &o), None);
        }
        // The config override does not move the state.
        let c = env(&[("HOME", "/Users/u"), (CONFIG_DIR_ENV, "/c")]);
        assert_eq!(state_dir_for(Platform::MacOs, &c).unwrap(), mac);
    }

    /// The longest socket below the state folder (an own session's) fits into `sun_path` (104
    /// bytes with the closing zero) for account names up to 14 characters.
    #[test]
    fn session_sockets_fit_for_usual_account_names() {
        let home = "/Users/abcdefghijklmn";
        let dir = state_dir_for(Platform::MacOs, &env(&[("HOME", home)])).unwrap();
        let socket = crate::orchestration::dispatch::handover::runs_dir(&dir)
            .with_file_name(crate::own_session::DIR)
            .join("w-0123456789ab.sock");
        assert!(socket.as_os_str().len() < 104, "{}", socket.display());
    }

    #[test]
    fn identifiers_derive_from_the_one_literal() {
        assert_eq!(IDENTIFIER, "de.gitoodo.app");
        assert_eq!(SERVICE_HELPER_IDENTIFIER, format!("{IDENTIFIER}.service"));
        assert_eq!(TEST_ACCESS_IDENTIFIER, format!("{IDENTIFIER}.testaccess"));
        assert_eq!(KEYCHAIN_GROUP, format!("{APPLE_TEAM_ID}.{IDENTIFIER}"));
    }

    #[test]
    fn config_dir_matches_the_tauri_app_config_dir() {
        let e = env(&[
            ("HOME", "/home/u"),
            ("APPDATA", r"C:\Users\u\AppData\Roaming"),
        ]);
        assert_eq!(
            config_dir_for(Platform::Linux, &e).unwrap(),
            PathBuf::from("/home/u/.config/de.gitoodo.app")
        );
        assert_eq!(
            config_dir_for(Platform::MacOs, &e).unwrap(),
            PathBuf::from("/home/u/Library/Application Support/de.gitoodo.app")
        );
        assert_eq!(
            config_dir_for(Platform::Windows, &e).unwrap(),
            PathBuf::from(r"C:\Users\u\AppData\Roaming").join(IDENTIFIER)
        );
    }

    #[test]
    fn xdg_and_override_variables_win() {
        let e = env(&[("HOME", "/home/u"), ("XDG_CONFIG_HOME", "/xdg")]);
        assert_eq!(
            config_dir_for(Platform::Linux, &e).unwrap(),
            PathBuf::from("/xdg").join(IDENTIFIER)
        );
        let e = env(&[("HOME", "/home/u"), (CONFIG_DIR_ENV, "/tmp/cfg")]);
        assert_eq!(
            config_dir_for(Platform::MacOs, &e).unwrap(),
            PathBuf::from("/tmp/cfg")
        );
    }

    #[test]
    fn missing_home_is_an_error_not_a_relative_path() {
        let e = env(&[("HOME", "")]);
        assert_eq!(
            config_dir_for(Platform::Linux, &e),
            Err(PathError("config", "HOME"))
        );
        assert!(state_dir_for(Platform::Windows, &e).is_err());
    }

    #[test]
    fn stable_cli_folder_is_per_user_and_outside_the_app() {
        let e = env(&[("HOME", "/home/u"), ("LOCALAPPDATA", r"C:\L")]);
        assert_eq!(
            bin_dir_for(Platform::MacOs, &e).unwrap(),
            PathBuf::from("/home/u/Library/Application Support/de.gitoodo.app/bin")
        );
        assert_eq!(
            bin_dir_for(Platform::Linux, &e).unwrap(),
            PathBuf::from("/home/u/.local/share/de.gitoodo.app/bin")
        );
        assert_eq!(
            bin_dir_for(Platform::Windows, &e).unwrap(),
            PathBuf::from(r"C:\L").join(IDENTIFIER).join("bin")
        );
        let e = env(&[("HOME", "/h"), (BIN_DIR_ENV, "/b")]);
        assert_eq!(
            bin_dir_for(Platform::Linux, &e).unwrap(),
            PathBuf::from("/b")
        );
    }

    #[test]
    fn log_folder_per_platform_and_overrides() {
        let e = env(&[("HOME", "/home/u"), ("LOCALAPPDATA", r"C:\L")]);
        assert_eq!(
            log_dir_for(Platform::MacOs, &e).unwrap(),
            PathBuf::from("/home/u/Library/Logs/de.gitoodo.app")
        );
        assert_eq!(
            log_dir_for(Platform::Linux, &e).unwrap(),
            PathBuf::from("/home/u/.local/state/gitoodo/logs")
        );
        assert_eq!(
            log_dir_for(Platform::Windows, &e).unwrap(),
            PathBuf::from(r"C:\L").join(IDENTIFIER).join("logs")
        );
        let e = env(&[("HOME", "/home/u"), ("XDG_STATE_HOME", "/xs")]);
        assert_eq!(
            log_dir_for(Platform::Linux, &e).unwrap(),
            PathBuf::from("/xs/gitoodo/logs")
        );
        let e = env(&[("HOME", "/h"), (STATE_DIR_ENV, "/s")]);
        assert_eq!(
            log_dir_for(Platform::MacOs, &e).unwrap(),
            PathBuf::from("/s/logs")
        );
        let e = env(&[("HOME", "/h"), (STATE_DIR_ENV, "/s"), (LOG_DIR_ENV, "/l")]);
        assert_eq!(
            log_dir_for(Platform::Windows, &e).unwrap(),
            PathBuf::from("/l")
        );
        assert!(log_dir_for(Platform::Windows, &env(&[])).is_err());
    }

    #[test]
    fn socket_lives_in_the_runtime_dir_or_the_state_dir() {
        let e = env(&[("HOME", "/home/u"), ("XDG_RUNTIME_DIR", "/run/user/1000")]);
        assert_eq!(
            socket_path_for(Platform::Linux, &e).unwrap(),
            PathBuf::from("/run/user/1000/gitoodo/daemon.sock")
        );
        let e = env(&[("HOME", "/home/u")]);
        assert_eq!(
            socket_path_for(Platform::Linux, &e).unwrap(),
            PathBuf::from("/home/u/.local/state/de.gitoodo.app/daemon.sock")
        );
        let e = env(&[
            ("HOME", "/home/u"),
            ("XDG_RUNTIME_DIR", "/run/user/1000"),
            (STATE_DIR_ENV, "/s"),
        ]);
        assert_eq!(
            socket_path_for(Platform::Linux, &e).unwrap(),
            PathBuf::from("/s/daemon.sock")
        );
        let e = env(&[("USERNAME", "Alex L.")]);
        assert_eq!(
            socket_path_for(Platform::Windows, &e).unwrap(),
            PathBuf::from(r"\\.\pipe\gitoodo-Alex_L_")
        );
    }

    #[test]
    fn long_unix_state_paths_fall_back_to_isolated_short_socket_folders() {
        let long_a = format!("/var/folders/xx/{}/state-a", "y".repeat(95));
        let long_b = format!("/var/folders/xx/{}/state-b", "y".repeat(95));
        let ea = env(&[("HOME", "/Users/u"), (STATE_DIR_ENV, &long_a)]);
        let ea_slash = env(&[("HOME", "/Users/u"), (STATE_DIR_ENV, &format!("{long_a}/"))]);
        let eb = env(&[("HOME", "/Users/u"), (STATE_DIR_ENV, &long_b)]);

        let sock_a = socket_path_for(Platform::MacOs, &ea).unwrap();
        let sock_b = socket_path_for(Platform::MacOs, &eb).unwrap();
        assert!(
            sock_a.as_os_str().len() <= MAX_UNIX_SOCKET_PATH,
            "{}",
            sock_a.display()
        );
        assert!(sock_a.starts_with(PathBuf::from("/Users/u").join(SHORT_SOCKET_DIR_NAME)));
        assert_eq!(sock_a.file_name().unwrap(), "daemon.sock");
        assert_eq!(
            sock_a,
            socket_path_for(Platform::MacOs, &ea_slash).unwrap(),
            "a trailing slash on GITOODO_STATE_DIR resolves to the same socket"
        );
        assert_ne!(sock_a, sock_b, "distinct state folders stay isolated");

        let disp_a = unix_socket_in_for(std::path::Path::new(&long_a), "dispatcher.sock", &ea);
        let sat_a = unix_socket_in_for(std::path::Path::new(&long_a), "satellite.sock", &ea);
        assert!(disp_a.as_os_str().len() <= MAX_UNIX_SOCKET_PATH);
        assert!(sat_a.as_os_str().len() <= MAX_UNIX_SOCKET_PATH);
        assert_eq!(disp_a.parent(), sock_a.parent());
        assert_eq!(sat_a.parent(), sock_a.parent());

        #[cfg(unix)]
        {
            let long_home = format!("/var/folders/xx/{}/home", "h".repeat(80));
            let eh = env(&[("HOME", &long_home), (STATE_DIR_ENV, &long_a)]);
            let sock_tmp = socket_path_for(Platform::MacOs, &eh).unwrap();
            assert!(
                sock_tmp.as_os_str().len() <= MAX_UNIX_SOCKET_PATH,
                "{}",
                sock_tmp.display()
            );
            let uid = nix::unistd::getuid().as_raw();
            assert_eq!(
                sock_tmp.parent().and_then(std::path::Path::parent),
                Some(PathBuf::from(format!("/tmp/gitoodo-{uid}")).as_path()),
                "{}",
                sock_tmp.display()
            );
        }
    }

    #[test]
    fn the_account_name_comes_from_the_system_where_username_is_missing() {
        let from_system = || Some("alex".to_owned());
        assert_eq!(
            account_name_with(&env(&[("USERNAME", "Alex L.")]), from_system).as_deref(),
            Some("Alex L.")
        );
        // Codex on Windows runs its commands without `USERNAME` (or with it empty).
        assert_eq!(
            account_name_with(&env(&[]), from_system).as_deref(),
            Some("alex")
        );
        assert_eq!(
            account_name_with(&env(&[("USERNAME", "")]), from_system).as_deref(),
            Some("alex")
        );
        assert_eq!(account_name_with(&env(&[]), || None), None);
    }

    /// The pipes a worker inside Codex opens are the ones its services listen on, although
    /// Codex hands it no `USERNAME`.
    #[cfg(windows)]
    #[test]
    fn a_windows_pipe_is_found_without_username() {
        let account = gitoodo_pipe_security::account_name().expect("the account name");
        let safe: String = account
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect();
        assert_eq!(
            socket_path_for(Platform::Windows, &env(&[])).unwrap(),
            PathBuf::from(format!(r"\\.\pipe\gitoodo-{safe}"))
        );
    }
}
