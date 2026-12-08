//! Finds the installed agent CLI: `PATH` first, then the folders of the user's login shell `PATH`
//! (read once by a service, [`refresh_login_dirs`]), then the usual install folders. A GUI app or
//! a background service often starts with a much shorter `PATH` than the user's shell (launchd:
//! `/usr/bin:/bin:/usr/sbin:/sbin`, #982). The version comes from `--version`; the agent is never
//! started in prompt mode for detection.

use super::{AgentKind, env};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

/// Whether the agent can be used.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum AgentStatus {
    Available {
        path: PathBuf,
        /// Output of `--version`; `None` when the probe failed or timed out.
        version: Option<String>,
    },
    NotInstalled,
}

/// File names to try per platform.
fn file_names(base: &str) -> Vec<String> {
    if cfg!(windows) {
        vec![format!("{base}.exe"), format!("{base}.cmd")]
    } else {
        vec![base.to_owned()]
    }
}

/// The first existing program in `dirs` (order = priority).
#[must_use]
pub fn detect_in(kind: AgentKind, dirs: &[PathBuf]) -> Option<PathBuf> {
    detect_program_in(kind.program(), dirs)
}

/// The first existing `program` (by base name) in `dirs`; shared by the chat and worker profiles.
/// Relative folders (an empty or `.` entry in `PATH`) are skipped: the result is always an
/// absolute path, never one that depends on the current folder.
#[must_use]
pub fn detect_program_in(program: &str, dirs: &[PathBuf]) -> Option<PathBuf> {
    let names = file_names(program);
    dirs.iter()
        .filter(|dir| dir.is_absolute())
        .flat_map(|dir| names.iter().map(move |n| dir.join(n)))
        .find(|candidate| candidate.is_file())
}

/// The program a local worker starts (#first-run): a bare name such as `claude` is looked up in
/// `dirs` (`PATH`, then the common install folders), because a background service starts with a
/// short `PATH` (`/usr/bin:/bin` under launchd) that misses `~/.local/bin` or Homebrew. A path
/// (absolute or relative) stays as it is. `Err` is the readable, token-free reason why no worker
/// can start, so the dispatcher waits instead of starting a worker that fails at once.
pub fn resolve_worker_program(program: &str, dirs: &[PathBuf]) -> Result<String, String> {
    let program = program.trim();
    if program.contains('/') || program.contains('\\') {
        return Ok(program.to_owned());
    }
    if program.is_empty() {
        return Err(NO_PROGRAM.to_owned());
    }
    detect_program_in(program, dirs)
        .map(|path| path.display().to_string())
        .ok_or_else(|| not_found(program))
}

const NO_PROGRAM: &str = "no worker program is set";

/// Why a bare worker `program` cannot start: found nowhere.
fn not_found(program: &str) -> String {
    format!(
        "{program} was not found in PATH, the login shell's PATH or the usual install folders \
         (~/.local/bin, ~/.claude/local, /opt/homebrew/bin, /usr/local/bin); install it or enter \
         the path to its program in the dispatcher settings"
    )
}

/// The system's own folders, which a service's short `PATH` consists of (launchd:
/// `/usr/bin:/bin:/usr/sbin:/sbin`). In a terminal they come after what the user's profile adds.
fn system_dir(dir: &Path) -> bool {
    ["/usr/bin", "/bin", "/usr/sbin", "/sbin"]
        .iter()
        .any(|d| dir == Path::new(d))
}

/// The folders a worker's shell searches, in the order a terminal of the user has them:
/// `current` (this process's `PATH`) without the system's own folders, then the login shell's
/// `PATH` (`login`, read by [`refresh_login_dirs`]: Homebrew, version managers, the user's own
/// folders), then the system folders of `current`, then the known install folders below `home`
/// that exist (Homebrew's prefixes among them). Each absolute folder once.
///
/// A service started by launchd, the Task Scheduler or a non-interactive ssh has only the system
/// folders on its `PATH`; with this, a worker finds the same commands as in the user's terminal
/// (`pod` from Homebrew, not only `/usr/bin`). The worker's `PATH` ([`worker_path`]) and the
/// probe for the commands a worker needs (`crate::machine_tools::worker_dirs`) both use it, so the
/// probe finds exactly what a worker finds.
#[must_use]
pub fn worker_dirs(
    current: Option<&std::ffi::OsStr>,
    login: &[PathBuf],
    home: Option<&Path>,
) -> Vec<PathBuf> {
    let current: Vec<PathBuf> = current
        .map(|p| std::env::split_paths(p).collect())
        .unwrap_or_default();
    let mut dirs: Vec<PathBuf> = Vec::new();
    let mut add = |dir: PathBuf| {
        if dir.is_absolute() && !dirs.contains(&dir) {
            dirs.push(dir);
        }
    };
    for dir in current.iter().filter(|d| !system_dir(d)).cloned() {
        add(dir);
    }
    for dir in login.iter().cloned() {
        add(dir);
    }
    for dir in current.iter().filter(|d| system_dir(d)).cloned() {
        add(dir);
    }
    for dir in common_dirs(home).into_iter().filter(|d| d.is_dir()) {
        add(dir);
    }
    dirs
}

/// `PATH` for an issue worker, here and on a worker machine (#965): the worker program's folder
/// first (helpers installed next to the agent, `node` for an npm install), then [`worker_dirs`].
#[must_use]
pub fn worker_path(
    program: &str,
    current: Option<&std::ffi::OsStr>,
    login: &[PathBuf],
    home: Option<&Path>,
) -> Option<String> {
    let mut dirs: Vec<PathBuf> = Path::new(program)
        .parent()
        .filter(|d| d.is_absolute())
        .map(Path::to_path_buf)
        .into_iter()
        .collect();
    for dir in worker_dirs(current, login, home) {
        if !dirs.contains(&dir) {
            dirs.push(dir);
        }
    }
    std::env::join_paths(dirs).ok()?.into_string().ok()
}

/// [`worker_path`] for this process: its `PATH`, the login shell's folders (read once, blocking
/// up to a few seconds the first time) and the install folders below the home folder.
#[must_use]
pub fn worker_path_here(program: &str) -> Option<String> {
    ensure_login_dirs();
    worker_path(
        program,
        std::env::var_os("PATH").as_deref(),
        &login_dirs(),
        home_dir().as_deref(),
    )
}

/// Common install folders of the agent CLIs, below `home`: the native installers
/// (`~/.local/bin`), npm's global folders (`~/.npm-global/bin`, Windows `%APPDATA%\npm`), bun,
/// volta and Homebrew.
#[must_use]
pub fn common_dirs(home: Option<&Path>) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    // npm's global folder on Windows, also when the roaming profile is not below the home folder.
    if cfg!(windows)
        && let Some(appdata) = std::env::var_os("APPDATA").map(PathBuf::from)
    {
        dirs.push(appdata.join("npm"));
    }
    if let Some(home) = home {
        for rel in [
            ".local/bin",
            ".cargo/bin",
            ".claude/local",
            ".npm-global/bin",
            ".bun/bin",
            ".volta/bin",
            "AppData/Roaming/npm",
        ] {
            dirs.push(
                rel.split('/')
                    .fold(home.to_path_buf(), |path, part| path.join(part)),
            );
        }
    }
    if !cfg!(windows) {
        // Homebrew on Apple silicon, on Intel Macs and on Linux, with their `sbin` folders.
        for dir in [
            "/opt/homebrew/bin",
            "/opt/homebrew/sbin",
            "/usr/local/bin",
            "/usr/local/sbin",
            "/usr/bin",
        ] {
            dirs.push(PathBuf::from(dir));
        }
    }
    // Linux Homebrew only on Linux: on macOS `/home` is an automounted folder, and every look
    // into it waits on the automounter (about 15 ms each, longer when it hangs). The dispatcher
    // looks for the agents many times per round, so these looks blocked it for seconds.
    if cfg!(target_os = "linux") {
        for dir in [
            "/home/linuxbrew/.linuxbrew/bin",
            "/home/linuxbrew/.linuxbrew/sbin",
        ] {
            dirs.push(PathBuf::from(dir));
        }
    }
    dirs
}

/// The user's home folder.
#[must_use]
pub fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

/// Where to look for agent programs: `PATH` first, then the login shell's folders (once read),
/// then the common install folders, each folder once (a missing program is looked for in every
/// folder, so a repeated one costs a look each time).
#[must_use]
pub fn search_dirs() -> Vec<PathBuf> {
    searched(
        process_path_dirs()
            .into_iter()
            .chain(login_dirs())
            .chain(common_dirs(home_dir().as_deref())),
        cfg!(target_os = "macos"),
        home_dir().as_deref(),
    )
}

/// The folders of `dirs` worth a look, each once (pure). On macOS (`macos`) the automounted
/// `/home` and `/net` are left out: every look into them waits on the automounter (about 50 ms
/// each), and a login shell's `PATH` names them when a shell profile shared with Linux adds
/// Linux Homebrew. The dispatcher looks for the agents many times per round, so these looks held
/// it up for seconds. A home folder that lies there itself stays searched.
fn searched(
    dirs: impl IntoIterator<Item = PathBuf>,
    macos: bool,
    home: Option<&Path>,
) -> Vec<PathBuf> {
    let automounted = |dir: &Path| {
        macos
            && (dir.starts_with("/home") || dir.starts_with("/net"))
            && home.is_none_or(|home| !dir.starts_with(home))
    };
    let mut out: Vec<PathBuf> = Vec::new();
    for dir in dirs {
        if !automounted(&dir) && !out.contains(&dir) {
            out.push(dir);
        }
    }
    out
}

/// The folders of this process's `PATH`.
#[must_use]
pub fn process_path_dirs() -> Vec<PathBuf> {
    std::env::var_os("PATH")
        .into_iter()
        .flat_map(|p| std::env::split_paths(&p).collect::<Vec<_>>())
        .collect()
}

/// `PATH` for an agent child started from `program` (#338): the program's folder first (helpers
/// installed next to it, such as `node` for an npm install), then `dirs` (this process's `PATH`,
/// the login shell's folders, the usual install folders), each absolute folder once. An app
/// started from the Finder has only the system folders on its `PATH`; with this, the child finds
/// what it finds in the user's terminal.
#[must_use]
pub fn launch_path(program: &Path, dirs: &[PathBuf]) -> Option<String> {
    let mut all: Vec<PathBuf> = Vec::new();
    for dir in program
        .parent()
        .into_iter()
        .map(Path::to_path_buf)
        .chain(dirs.iter().cloned())
    {
        if dir.is_absolute() && !all.contains(&dir) {
            all.push(dir);
        }
    }
    std::env::join_paths(all).ok()?.into_string().ok()
}

/// The environment of an agent chat started from `program`: the allowlisted variables of this
/// process (no API keys, no tokens, [`env`]) with `PATH` from [`launch_path`] over `dirs`.
#[must_use]
pub fn launch_env(
    program: &Path,
    dirs: &[PathBuf],
) -> Vec<(std::ffi::OsString, std::ffi::OsString)> {
    let mut vars: Vec<_> = env::from_process()
        .into_iter()
        .filter(|(name, _)| name != "PATH")
        .collect();
    if let Some(path) = launch_path(program, dirs) {
        vars.push(("PATH".into(), path.into()));
    }
    vars
}

/// Reads the login shell's `PATH` once per process ([`refresh_login_dirs`]), so the app's agent
/// detection and chat starts see the folders only the shell profile adds (a version manager, a
/// custom npm prefix). Blocking, at most 5 s, only the first time.
pub fn ensure_login_dirs() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        refresh_login_dirs();
    });
}

/// The login shell's `PATH` folders as last read by [`refresh_login_dirs`].
static LOGIN_DIRS: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

/// How long the login shell may take to print its `PATH`.
const LOGIN_SHELL_TIMEOUT: Duration = Duration::from_secs(5);

/// The folders of the user's login shell `PATH` as last read; empty until
/// [`refresh_login_dirs`] ran (never starts a shell itself).
#[must_use]
pub fn login_dirs() -> Vec<PathBuf> {
    LOGIN_DIRS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

/// Reads the user's login shell `PATH` (`$SHELL -l -c`, at most 5 s) and keeps its folders for
/// [`search_dirs`], so a service finds an agent installed by a version manager or in a folder
/// only the shell profile adds. On Windows the system and user `PATH` of the registry stand in
/// for it ([`read_registry_path`]). Blocking; returns the folders (empty when nothing could be
/// read). A failed read keeps the folders of the last one.
pub fn refresh_login_dirs() -> Vec<PathBuf> {
    let read = if cfg!(windows) {
        read_registry_path()
    } else {
        login_shell().and_then(|shell| read_login_path(&shell))
    };
    let Some(read) = read else {
        return login_dirs();
    };
    let dirs = parse_path_dirs(&read);
    LOGIN_DIRS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone_from(&dirs);
    dirs
}

/// The user's login shell: `$SHELL` when it is an absolute, existing file, else the system's
/// default shell. `None` on Windows.
#[must_use]
pub fn login_shell() -> Option<PathBuf> {
    if cfg!(windows) {
        return None;
    }
    let from_env = std::env::var_os("SHELL")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute() && p.is_file());
    from_env.or_else(|| {
        let fallback = if cfg!(target_os = "macos") {
            "/bin/zsh"
        } else {
            "/bin/sh"
        };
        Some(PathBuf::from(fallback)).filter(|p| p.is_file())
    })
}

/// Marks the start of the `PATH` in the login shell's output, so text a profile prints first is
/// not taken for it.
const PATH_MARK: &str = "__gitoodo_path__=";

/// `PATH` as `shell` prints it as a login shell (`-l -c`), without input, within
/// [`LOGIN_SHELL_TIMEOUT`]; `None` when it fails, hangs or prints nothing.
fn read_login_path(shell: &Path) -> Option<String> {
    use std::io::Read as _;
    let mut child = std::process::Command::new(shell)
        .args([
            "-l",
            "-c",
            &format!("printf '\\n{PATH_MARK}%s\\n' \"$PATH\""),
        ])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .ok()?;
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if started.elapsed() < LOGIN_SHELL_TIMEOUT => {
                std::thread::sleep(Duration::from_millis(25));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    let mut out = String::new();
    child.stdout.take()?.read_to_string(&mut out).ok()?;
    out.lines()
        .rev()
        .find_map(|line| line.strip_prefix(PATH_MARK))
        .map(str::to_owned)
        .filter(|p| !p.trim().is_empty())
}

/// Where Windows keeps the `PATH` a new sign-in gets: the system's part, then the user's.
const REGISTRY_PATHS: [&str; 2] = [
    r"HKLM\SYSTEM\CurrentControlSet\Control\Session Manager\Environment",
    r"HKCU\Environment",
];

/// Windows' counterpart of the login shell's `PATH`: the system and user `PATH` as a fresh
/// sign-in composes them from the registry (`reg query`), with `%NAME%` expanded. A service
/// started at sign-in keeps the `PATH` of that moment; this sees what was installed since (a
/// tool whose installer added its folder). `None` elsewhere or when nothing could be read.
fn read_registry_path() -> Option<String> {
    if !cfg!(windows) {
        return None;
    }
    let mut parts: Vec<String> = Vec::new();
    for key in REGISTRY_PATHS {
        let mut command = std::process::Command::new("reg");
        command
            .args(["query", key, "/v", "Path"])
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt as _;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        let Ok(out) = command.output() else {
            continue;
        };
        if let Some(value) = out
            .status
            .success()
            .then(|| registry_value(&String::from_utf8_lossy(&out.stdout)))
            .flatten()
        {
            parts.push(expand_percent(&value, |name| std::env::var(name).ok()));
        }
    }
    (!parts.is_empty()).then(|| parts.join(";"))
}

/// The `Path` value of a `reg query … /v Path` output (`    Path    REG_EXPAND_SZ    C:\…`).
fn registry_value(output: &str) -> Option<String> {
    output.lines().find_map(|line| {
        let line = line.trim();
        line.get(..4).filter(|n| n.eq_ignore_ascii_case("path"))?;
        let after = line.get(4..)?.trim_start();
        let value = after
            .strip_prefix("REG_EXPAND_SZ")
            .or_else(|| after.strip_prefix("REG_SZ"))?
            .trim();
        (!value.is_empty()).then(|| value.to_owned())
    })
}

/// `text` with every `%NAME%` that `lookup` knows replaced by its value; unknown ones stay.
pub(crate) fn expand_percent(text: &str, lookup: impl Fn(&str) -> Option<String>) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        match after.find('%') {
            Some(end) if end > 0 => {
                let name = &after[..end];
                match lookup(name) {
                    Some(value) => out.push_str(&value),
                    None => {
                        out.push('%');
                        out.push_str(name);
                        out.push('%');
                    }
                }
                rest = &after[end + 1..];
            }
            _ => {
                out.push('%');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// The absolute folders of a `PATH` text, each once, in order.
#[must_use]
pub fn parse_path_dirs(path: &str) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    for dir in std::env::split_paths(path.trim()) {
        if dir.is_absolute() && !dirs.contains(&dir) {
            dirs.push(dir);
        }
    }
    dirs
}

/// Where the worker program was found (#982), for the service's start check and its log.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// The path the user set for the agent (`dispatch.agent_programs`, #963).
    Configured,
    /// The process's own `PATH`.
    Path,
    /// The user's login shell `PATH`.
    LoginShell,
    /// One of the usual install folders.
    KnownFolder,
}

impl Source {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Configured => "configured",
            Self::Path => "path",
            Self::LoginShell => "login_shell",
            Self::KnownFolder => "known_folder",
        }
    }
}

/// The worker program and where it was found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Located {
    pub path: PathBuf,
    pub source: Source,
}

/// Finds the worker `program` independent of the service's `PATH` (#982): a configured path
/// must exist; a bare name is looked up in `path` (the process's `PATH`), then `login` (the login
/// shell's), then `known` (the usual install folders). `Err` is the readable, token-free reason.
pub fn locate_worker_program(
    program: &str,
    path: &[PathBuf],
    login: &[PathBuf],
    known: &[PathBuf],
) -> Result<Located, String> {
    let program = program.trim();
    if program.contains('/') || program.contains('\\') {
        let candidate = PathBuf::from(program);
        return if candidate.is_file() {
            Ok(Located {
                path: candidate,
                source: Source::Configured,
            })
        } else {
            Err(format!(
                "the worker program {program} does not exist; install the coding agent or \
                 correct its path in the dispatcher settings"
            ))
        };
    }
    if program.is_empty() {
        return Err(NO_PROGRAM.to_owned());
    }
    [
        (path, Source::Path),
        (login, Source::LoginShell),
        (known, Source::KnownFolder),
    ]
    .into_iter()
    .find_map(|(dirs, source)| {
        detect_program_in(program, dirs).map(|path| Located { path, source })
    })
    .ok_or_else(|| not_found(program))
}

/// [`locate_worker_program`] on this machine: this process's `PATH`, the login shell's folders
/// as last read and the usual install folders.
pub fn locate_worker(program: &str) -> Result<Located, String> {
    locate_worker_program(
        program,
        &process_path_dirs(),
        &login_dirs(),
        &common_dirs(home_dir().as_deref()),
    )
}

/// Runs `<program> --version` with the environment its start gets ([`launch_env`]: a script such as
/// `#!/usr/bin/env node` finds its interpreter under an app's short `PATH` too) and a short timeout.
pub async fn probe_version(program: &Path) -> Option<String> {
    let mut command = tokio::process::Command::new(program);
    command
        .arg("--version")
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true);
    env::apply(&mut command, launch_env(program, &search_dirs()));
    let output = tokio::time::timeout(Duration::from_secs(5), command.output())
        .await
        .ok()?
        .ok()?;
    if !output.status.success() {
        return None;
    }
    version_label(&String::from_utf8_lossy(&output.stdout))
}

/// The version from a `--version` output: its first line without a trailing note in parentheses
/// (`2.1.3 (Claude Code)` names the agent the settings row already shows).
fn version_label(text: &str) -> Option<String> {
    let mut line = text.lines().next()?.trim();
    if line.ends_with(')')
        && let Some(cut) = line.rfind(" (")
    {
        line = line[..cut].trim_end();
    }
    (!line.is_empty()).then(|| line.chars().take(80).collect())
}

/// Detects `kind` on this machine (`PATH`, then the common folders).
pub async fn detect(kind: AgentKind) -> AgentStatus {
    match detect_in(kind, &search_dirs()) {
        Some(path) => {
            let version = probe_version(&path).await;
            AgentStatus::Available { path, version }
        }
        None => AgentStatus::NotInstalled,
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn install(dir: &Path, name: &str) -> std::io::Result<()> {
        let path = dir.join(name);
        std::fs::write(&path, "#!/bin/sh\n")?;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
    }

    #[test]
    fn a_bare_worker_program_is_found_outside_a_short_service_path() {
        let service_path = tempfile::tempdir().unwrap();
        let local_bin = tempfile::tempdir().unwrap();
        install(local_bin.path(), "claude").unwrap();
        let dirs = vec![
            service_path.path().to_path_buf(),
            local_bin.path().to_path_buf(),
        ];
        let found = resolve_worker_program("claude", &dirs).unwrap();
        assert_eq!(found, local_bin.path().join("claude").display().to_string());
    }

    #[test]
    fn a_missing_worker_program_is_a_readable_reason() {
        let empty = tempfile::tempdir().unwrap();
        let err = resolve_worker_program("claude", &[empty.path().to_path_buf()]).unwrap_err();
        assert!(err.starts_with("claude was not found in PATH"), "{err}");
        assert!(resolve_worker_program("  ", &[]).is_err());
    }

    #[test]
    fn a_path_stays_as_it_is() {
        assert_eq!(
            resolve_worker_program("/opt/tools/claude", &[]).unwrap(),
            "/opt/tools/claude"
        );
        assert_eq!(
            resolve_worker_program("./bin/claude", &[]).unwrap(),
            "./bin/claude"
        );
    }

    #[test]
    fn a_relative_path_entry_is_never_a_hit() {
        let dir = tempfile::tempdir().unwrap();
        install(dir.path(), "claude").unwrap();
        let relative = PathBuf::from(".");
        let found = detect_program_in("claude", &[relative, dir.path().to_path_buf()]).unwrap();
        assert!(found.is_absolute());
    }

    #[test]
    fn the_worker_is_found_without_the_service_path_and_names_its_source() {
        let service = tempfile::tempdir().unwrap();
        let login = tempfile::tempdir().unwrap();
        let known = tempfile::tempdir().unwrap();
        let (s, l, k) = (
            vec![service.path().to_path_buf()],
            vec![login.path().to_path_buf()],
            vec![known.path().to_path_buf()],
        );
        let err = locate_worker_program("claude", &s, &l, &k).unwrap_err();
        assert!(err.contains("login shell"), "{err}");
        install(known.path(), "claude").unwrap();
        let found = locate_worker_program("claude", &s, &l, &k).unwrap();
        assert_eq!(found.source, Source::KnownFolder);
        install(login.path(), "claude").unwrap();
        let found = locate_worker_program("claude", &s, &l, &k).unwrap();
        assert_eq!(found.source, Source::LoginShell);
        assert_eq!(found.path, login.path().join("claude"));
        install(service.path(), "claude").unwrap();
        assert_eq!(
            locate_worker_program("claude", &s, &l, &k).unwrap().source,
            Source::Path
        );
        assert!(locate_worker_program(" ", &s, &l, &k).is_err());
    }

    #[test]
    fn a_configured_path_must_exist() {
        let dir = tempfile::tempdir().unwrap();
        install(dir.path(), "claude").unwrap();
        let program = dir.path().join("claude").display().to_string();
        let found = locate_worker_program(&program, &[], &[], &[]).unwrap();
        assert_eq!(found.source, Source::Configured);
        let missing = dir.path().join("gone").display().to_string();
        let err = locate_worker_program(&missing, &[], &[], &[]).unwrap_err();
        assert!(err.contains("does not exist"), "{err}");
    }

    #[test]
    fn a_path_text_gives_its_absolute_folders_once() {
        assert_eq!(
            parse_path_dirs("/a/bin:relative:/b:/a/bin:\n"),
            [PathBuf::from("/a/bin"), PathBuf::from("/b")]
        );
    }

    #[test]
    fn the_login_shell_path_is_read_past_profile_output() {
        let dir = tempfile::tempdir().unwrap();
        let shell = dir.path().join("shell");
        // A shell whose profile prints a greeting before the command's output.
        std::fs::write(
            &shell,
            "#!/bin/sh\necho 'Welcome'\nshift\nshift\nPATH=/opt/agent/bin:/usr/bin\neval \"$1\"\n",
        )
        .unwrap();
        std::fs::set_permissions(&shell, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(
            read_login_path(&shell).as_deref(),
            Some("/opt/agent/bin:/usr/bin")
        );
    }

    /// A service runs under the short `PATH` of launchd or a non-interactive ssh: its workers
    /// still find `~/.local/bin` (agent, `gitoodo`) and the login shell's folders, the latter
    /// before the system's own, as in the user's terminal (Homebrew's `pod`, not only
    /// `/usr/bin`).
    #[test]
    fn a_worker_path_is_the_terminal_path_under_a_service() {
        let home = tempfile::tempdir().unwrap();
        let local = home.path().join(".local").join("bin");
        std::fs::create_dir_all(&local).unwrap();
        let program = local.join("claude");
        let short = std::ffi::OsString::from("/usr/bin:/bin:/usr/sbin:/sbin");
        let login = [
            PathBuf::from("/opt/homebrew/bin"),
            PathBuf::from("/usr/bin"),
            PathBuf::from("relative"),
        ];
        let path = worker_path(
            &program.display().to_string(),
            Some(&short),
            &login,
            Some(home.path()),
        )
        .unwrap();
        let dirs: Vec<PathBuf> = std::env::split_paths(&path).collect();
        assert_eq!(dirs[0], local, "the agent's folder first");
        assert_eq!(dirs[1], PathBuf::from("/opt/homebrew/bin"));
        assert_eq!(dirs[2], PathBuf::from("/usr/bin"));
        assert!(dirs.contains(&PathBuf::from("/sbin")));
        assert!(!dirs.contains(&PathBuf::from("relative")));
        assert_eq!(
            dirs.iter().filter(|d| **d == local).count(),
            1,
            "no folder twice"
        );
        // Without a program folder, `~/.local/bin` comes from the known install folders.
        let path = worker_path("claude", Some(&short), &[], Some(home.path())).unwrap();
        assert!(std::env::split_paths(&path).any(|d| d == local));
    }

    /// A folder the process's own `PATH` adds on purpose (a test's fake tools, a custom
    /// installation) stays ahead of the login shell's; only the system folders move behind it.
    #[test]
    fn the_worker_folders_keep_the_process_own_folders_first() {
        let current = std::ffi::OsString::from("/opt/custom/bin:/usr/bin:/bin");
        let dirs = worker_dirs(
            Some(&current),
            &[PathBuf::from("/opt/homebrew/bin"), PathBuf::from("/bin")],
            None,
        );
        assert_eq!(
            &dirs[..4],
            &[
                PathBuf::from("/opt/custom/bin"),
                PathBuf::from("/opt/homebrew/bin"),
                PathBuf::from("/bin"),
                PathBuf::from("/usr/bin"),
            ]
        );
    }

    #[test]
    fn the_registry_path_is_read_and_expanded() {
        let out = "\r\nHKEY_CURRENT_USER\\Environment\r\n    Path    REG_EXPAND_SZ    \
                   %USERPROFILE%\\.cargo\\bin;C:\\Tools;%NOPE%\r\n\r\n";
        let value = registry_value(out).unwrap();
        assert_eq!(value, "%USERPROFILE%\\.cargo\\bin;C:\\Tools;%NOPE%");
        let lookup = |name: &str| (name == "USERPROFILE").then(|| "C:\\Users\\a".to_owned());
        assert_eq!(
            expand_percent(&value, lookup),
            "C:\\Users\\a\\.cargo\\bin;C:\\Tools;%NOPE%"
        );
        assert_eq!(
            registry_value("    Path    REG_SZ    C:\\x\r\n").as_deref(),
            Some("C:\\x")
        );
        assert_eq!(registry_value("    PATHEXT    REG_SZ    .EXE\r\n"), None);
        assert_eq!(registry_value("ERROR: not found"), None);
        assert_eq!(expand_percent("100% sure", |_| None), "100% sure");
    }

    /// An app started from the Finder has `PATH=/usr/bin:/bin` (#338): the chat resolver still
    /// finds every agent where a fresh user's installer put it, and the chat child gets a `PATH`
    /// that starts at the program's folder (so an npm install finds `node` next to it).
    #[test]
    fn a_minimal_path_still_finds_the_agents_and_gives_their_folder() {
        use crate::agent::AgentKind;
        use crate::agent::acp::{AgentReadiness, chat_readiness_at};
        let home = tempfile::tempdir().unwrap();
        let minimal = parse_path_dirs("/usr/bin:/bin");
        let cases = [
            (AgentKind::ClaudeCode, ".local/bin", "claude"),
            (AgentKind::Gemini, ".npm-global/bin", "gemini"),
            (AgentKind::Codex, ".local/bin", "codex"),
        ];
        for (kind, folder, program) in cases {
            let dir = home.path().join(folder);
            std::fs::create_dir_all(&dir).unwrap();
            install(&dir, program).unwrap();
            let mut dirs = minimal.clone();
            dirs.extend(common_dirs(Some(home.path())));
            let found = chat_readiness_at(kind, Some(""), &dirs, None, |_| None);
            let AgentReadiness::Ready { path, .. } = found else {
                panic!("{kind:?} not found under a minimal PATH: {found:?}");
            };
            assert_eq!(path, dir.join(program));
            let child = launch_path(&path, &dirs).unwrap();
            let child: Vec<PathBuf> = std::env::split_paths(&child).collect();
            assert_eq!(child[0], dir, "the program's folder first");
            assert!(child.contains(&PathBuf::from("/usr/bin")));
            assert!(child.contains(&PathBuf::from("/opt/homebrew/bin")));
        }
    }

    /// On macOS `/home` is automounted: a look into it waits on the automounter and blocked the
    /// dispatcher's rounds for seconds. No install folder lies below it there, and the search
    /// list names every folder once.
    #[test]
    fn the_install_folders_stay_out_of_automounted_home_on_macos() {
        let dirs = common_dirs(Some(Path::new("/Users/u")));
        let below_home = dirs.iter().any(|d| d.starts_with("/home"));
        assert_eq!(below_home, cfg!(target_os = "linux"), "{dirs:?}");
        let search = search_dirs();
        for (i, dir) in search.iter().enumerate() {
            assert!(!search[..i].contains(dir), "{dir:?} twice in {search:?}");
        }
    }

    /// A login shell's `PATH` that names Linux Homebrew (a profile shared with Linux) does not
    /// bring the automounted folders back on macOS; on Linux they are searched.
    #[test]
    fn automounted_folders_of_the_login_path_are_skipped_on_macos() {
        let path = |s: &str| PathBuf::from(s);
        let dirs = || {
            [
                "/opt/homebrew/bin",
                "/home/linuxbrew/.linuxbrew/bin",
                "/net/server/bin",
                "/opt/homebrew/bin",
            ]
            .map(path)
        };
        assert_eq!(
            searched(dirs(), true, Some(Path::new("/Users/u"))),
            vec![path("/opt/homebrew/bin")]
        );
        assert_eq!(
            searched(dirs(), false, Some(Path::new("/home/u"))),
            vec![
                path("/opt/homebrew/bin"),
                path("/home/linuxbrew/.linuxbrew/bin"),
                path("/net/server/bin")
            ]
        );
        // A network home folder below /home stays searched.
        let home = searched(
            [path("/home/u/.local/bin"), path("/home/linuxbrew/bin")],
            true,
            Some(Path::new("/home/u")),
        );
        assert_eq!(home, vec![path("/home/u/.local/bin")]);
    }

    #[test]
    fn the_version_drops_the_agent_name_in_parentheses() {
        assert_eq!(
            version_label("2.1.328 (Claude Code)\n").as_deref(),
            Some("2.1.328")
        );
        assert_eq!(
            version_label("codex-cli 0.80.0\n").as_deref(),
            Some("codex-cli 0.80.0")
        );
        assert_eq!(version_label("0.9.0").as_deref(), Some("0.9.0"));
        assert_eq!(version_label("\n"), None);
    }

    #[test]
    fn the_chat_environment_replaces_path_and_keeps_out_secrets() {
        let vars = launch_env(
            Path::new("/opt/agent/bin/claude"),
            &[PathBuf::from("/usr/bin")],
        );
        let paths: Vec<_> = vars.iter().filter(|(k, _)| k == "PATH").collect();
        assert_eq!(paths.len(), 1);
        assert_eq!(paths[0].1, "/opt/agent/bin:/usr/bin");
        assert!(
            vars.iter()
                .all(|(k, _)| env::is_allowed(&k.to_string_lossy()))
        );
    }

    #[test]
    fn the_program_folder_goes_first_in_the_worker_path() {
        let path = std::ffi::OsString::from("/usr/bin:/bin");
        let dirs =
            |p: Option<String>| -> Vec<PathBuf> { std::env::split_paths(&p.unwrap()).collect() };
        let with = dirs(worker_path(
            "/home/a/.local/bin/claude",
            Some(&path),
            &[],
            None,
        ));
        assert_eq!(with[0], PathBuf::from("/home/a/.local/bin"));
        assert_eq!(
            with[1..3],
            [PathBuf::from("/usr/bin"), PathBuf::from("/bin")]
        );
        let listed = dirs(worker_path("/usr/bin/claude", Some(&path), &[], None));
        assert_eq!(
            listed[..2],
            [PathBuf::from("/usr/bin"), PathBuf::from("/bin")]
        );
        let bare = dirs(worker_path("claude", Some(&path), &[], None));
        assert_eq!(bare[0], PathBuf::from("/usr/bin"));
    }
}
