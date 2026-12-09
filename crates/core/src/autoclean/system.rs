//! What the cleanup asks of the machine: where a tool is (G1), its commands with a hard time
//! limit (G8), the process table (G3) and the open files (G4). [`Host`] asks the real system;
//! tests use a scripted stand-in. Every answer that cannot be had is `None` ("unknown"), and an
//! unknown answer skips the item, it never reads as "nothing runs" or "nothing is open".

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// One tool command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cmd {
    pub program: PathBuf,
    pub args: Vec<String>,
    /// Runs here (the home folder for queries, so no project config is picked up).
    pub cwd: PathBuf,
    pub env: Vec<(String, String)>,
    pub timeout: Duration,
}

impl Cmd {
    #[must_use]
    pub fn new(program: &Path, args: &[&str], cwd: &Path, timeout: Duration) -> Self {
        Self {
            program: program.to_path_buf(),
            args: args.iter().map(|a| (*a).to_owned()).collect(),
            cwd: cwd.to_path_buf(),
            env: Vec::new(),
            timeout,
        }
    }

    #[must_use]
    pub fn env(mut self, name: &str, value: &str) -> Self {
        self.env.push((name.to_owned(), value.to_owned()));
        self
    }

    /// `program args…` for the log.
    #[must_use]
    pub fn line(&self) -> String {
        let name = self
            .program
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        std::iter::once(name)
            .chain(self.args.iter().cloned())
            .collect::<Vec<_>>()
            .join(" ")
    }
}

/// How a command ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ran {
    Exited { code: i32, stdout: String },
    TimedOut,
    Failed(String),
}

impl Ran {
    /// The output of a successful run.
    #[must_use]
    pub fn ok(&self) -> Option<&str> {
        match self {
            Self::Exited { code: 0, stdout } => Some(stdout),
            _ => None,
        }
    }
}

/// One process: its id and full command line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Proc {
    pub pid: u32,
    pub command: String,
}

/// One process with its parent and how long it runs: what [`super::scratch::strays`] needs to
/// find what an ended run left running.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Running {
    pub pid: u32,
    pub parent: u32,
    /// Seconds since it started; `-1`: not known.
    pub age_secs: i64,
    pub command: String,
}

/// The machine as the cleanup sees it.
pub trait System: Send + Sync {
    /// The tool's program (G1), from the process `PATH`, the login shell's and the usual install
    /// folders.
    fn which(&self, name: &str) -> Option<PathBuf>;
    /// Runs a command with its time limit (G8).
    fn run(&self, cmd: &Cmd) -> Ran;
    /// Every process of the user (G3); `None`: not known.
    fn processes(&self) -> Option<Vec<Proc>>;
    /// Every path the user's processes hold open, their working folders included (G4); `None`:
    /// not known.
    fn open_paths(&self) -> Option<Vec<PathBuf>>;
    /// The readable working folders of the user's processes, with program names (G4 for build
    /// tools, #1447). Use `working_dirs_for` for the Windows guard that needs a complete answer
    /// for specific programs. `None`: no snapshot is available.
    fn working_dirs(&self) -> Option<Vec<(String, PathBuf)>>;
    /// A fresh working folder snapshot for the named programs. Backends may include other
    /// programs. Where the backend can identify a named program with an unreadable working
    /// folder, the answer is unknown.
    fn working_dirs_for(&self, _names: &[&str]) -> Option<Vec<(String, PathBuf)>> {
        self.working_dirs()
    }
    /// Free bytes of the volume holding `path` (a pass for a low disk stops once enough is
    /// free); `None`: not known.
    fn free_bytes(&self, path: &Path) -> Option<u64>;
    /// Every process with its parent and age (#1931); `None`: not known.
    fn running(&self) -> Option<Vec<Running>> {
        None
    }
    /// Ends the process `pid` (#1931); `false` when it could not.
    fn end(&self, _pid: u32) -> bool {
        false
    }
}

/// The real machine.
#[derive(Debug, Default, Clone, Copy)]
pub struct Host;

impl System for Host {
    fn which(&self, name: &str) -> Option<PathBuf> {
        let exts: &[&str] = if cfg!(windows) {
            &[".exe", ".cmd", ".bat", ""]
        } else {
            &[""]
        };
        crate::agent::detect::search_dirs()
            .iter()
            .filter(|d| d.is_absolute())
            .flat_map(|d| exts.iter().map(move |e| d.join(format!("{name}{e}"))))
            .find(|p| p.is_file())
    }

    fn run(&self, cmd: &Cmd) -> Ran {
        run(cmd)
    }

    fn processes(&self) -> Option<Vec<Proc>> {
        processes()
    }

    fn open_paths(&self) -> Option<Vec<PathBuf>> {
        open_paths()
    }

    fn working_dirs(&self) -> Option<Vec<(String, PathBuf)>> {
        working_dirs()
    }

    #[cfg(windows)]
    fn working_dirs_for(&self, names: &[&str]) -> Option<Vec<(String, PathBuf)>> {
        windows_working_dirs(Some(names))
    }

    fn free_bytes(&self, path: &Path) -> Option<u64> {
        crate::hygiene::disk::space(path).map(|s| s.free)
    }

    fn running(&self) -> Option<Vec<Running>> {
        process_tree()
    }

    fn end(&self, pid: u32) -> bool {
        let pid = pid.to_string();
        #[cfg(windows)]
        let cmd = Cmd::new(
            Path::new("taskkill.exe"),
            &["/F", "/PID", &pid],
            &std::env::temp_dir(),
            QUERY,
        );
        #[cfg(not(windows))]
        let cmd = Cmd::new(
            Path::new("/bin/kill"),
            &["-TERM", &pid],
            Path::new("/"),
            QUERY,
        );
        run(&cmd).ok().is_some()
    }
}

/// macOS: one `lsof` over the working folders of this user's processes.
#[cfg(target_os = "macos")]
fn working_dirs() -> Option<Vec<(String, PathBuf)>> {
    let uid = nix::unistd::getuid().to_string();
    let lsof = Cmd::new(
        Path::new("/usr/sbin/lsof"),
        &["-n", "-P", "-w", "-a", "-u", &uid, "-d", "cwd", "-Fcn"],
        Path::new("/"),
        Duration::from_secs(30),
    );
    match run(&lsof) {
        Ran::Exited {
            code: 0 | 1,
            stdout,
        } if !stdout.is_empty() => Some(parse_lsof_cwds(&stdout)),
        _ => None,
    }
}

/// `p<pid>`, `c<program>`, `f…`, `n<path>` lines of `lsof -F` → program and working folder.
#[must_use]
pub fn parse_lsof_cwds(text: &str) -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    let mut program = String::new();
    for line in text.lines() {
        if line.starts_with('p') {
            program.clear();
        } else if let Some(c) = line.strip_prefix('c') {
            c.clone_into(&mut program);
        } else if let Some(n) = line.strip_prefix('n')
            && n.starts_with('/')
        {
            out.push((program.clone(), PathBuf::from(n)));
        }
    }
    out
}

/// Linux: `/proc/<pid>/cwd` and `comm` of every process this user may read.
#[cfg(target_os = "linux")]
fn working_dirs() -> Option<Vec<(String, PathBuf)>> {
    use std::os::unix::fs::MetadataExt as _;
    let own = std::fs::metadata("/proc/self").ok()?.uid();
    let mut out = Vec::new();
    for entry in std::fs::read_dir("/proc").ok()?.flatten() {
        let name = entry.file_name();
        if name.to_str().is_none_or(|n| n.parse::<u32>().is_err()) {
            continue;
        }
        let dir = entry.path();
        if std::fs::metadata(&dir).is_ok_and(|m| m.uid() != own) {
            continue;
        }
        if let Ok(cwd) = std::fs::read_link(dir.join("cwd")) {
            let comm = std::fs::read_to_string(dir.join("comm")).unwrap_or_default();
            out.push((comm.trim().to_owned(), cwd));
        }
    }
    Some(out)
}

#[cfg(windows)]
fn working_dirs() -> Option<Vec<(String, PathBuf)>> {
    windows_working_dirs(None)
}

/// Windows: query owner SIDs separately from working folders, which may be inaccessible.
#[cfg(windows)]
fn windows_working_dirs(names: Option<&[&str]>) -> Option<Vec<(String, PathBuf)>> {
    use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, UpdateKind};
    let mut system = sysinfo::System::new();
    let kind = ProcessRefreshKind::nothing()
        .with_user(UpdateKind::Always)
        .with_cwd(UpdateKind::Always)
        .without_tasks();
    if system.refresh_processes_specifics(ProcessesToUpdate::All, true, kind) == 0 {
        return None;
    }
    let own_user = system
        .process(Pid::from_u32(std::process::id()))?
        .user_id()?;
    windows_working_dirs_snapshot(
        system.processes().values().map(|p| {
            let same_user = p.user_id().map(|user| user == own_user);
            (p.name().to_string_lossy(), p.cwd(), same_user)
        }),
        names,
    )
}

#[cfg(windows)]
fn windows_working_dirs_snapshot<'a>(
    processes: impl Iterator<Item = (std::borrow::Cow<'a, str>, Option<&'a Path>, Option<bool>)>,
    names: Option<&[&str]>,
) -> Option<Vec<(String, PathBuf)>> {
    // Unknown owners may still be this account's processes, including elevated runtimes.
    let processes = processes.filter(|(_, _, same_user)| *same_user != Some(false));
    if let Some(names) = names {
        return processes
            .filter(|(name, _, _)| names.iter().any(|n| exe_name(name).eq_ignore_ascii_case(n)))
            .map(|(name, cwd, _)| {
                let cwd = cwd.filter(|path| path.is_absolute())?;
                Some((name.into_owned(), cwd.to_path_buf()))
            })
            .collect();
    }
    let out: Vec<_> = processes
        .filter_map(|(name, cwd, _)| Some((name.into_owned(), cwd?.to_path_buf())))
        .collect();
    (!out.is_empty()).then_some(out)
}

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
fn working_dirs() -> Option<Vec<(String, PathBuf)>> {
    None
}

/// Runs `cmd`: no input, output read on its own thread, the child killed at its time limit. The
/// child gets a `PATH` that finds the tool's helpers and never a service token.
fn run(cmd: &Cmd) -> Ran {
    let mut command = Command::new(&cmd.program);
    crate::token_git::drop_tokens(&mut command);
    command
        .args(&cmd.args)
        .current_dir(&cmd.cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    if let Some(path) =
        crate::agent::detect::launch_path(&cmd.program, &crate::agent::detect::search_dirs())
    {
        command.env("PATH", path);
    }
    for (k, v) in &cmd.env {
        command.env(k, v);
    }
    let mut child = match command.spawn() {
        Ok(c) => c,
        Err(e) => return Ran::Failed(e.to_string()),
    };
    let reader = child.stdout.take().map(|mut out| {
        std::thread::spawn(move || {
            // Bytes, then lossy: one stray byte (a console code page) must not empty the whole
            // answer, else an unknown process table stops every cleanup (#1680).
            let mut bytes = Vec::new();
            let _ = std::io::Read::read_to_end(&mut out, &mut bytes);
            String::from_utf8_lossy(&bytes).into_owned()
        })
    });
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if started.elapsed() < cmd.timeout => {
                std::thread::sleep(Duration::from_millis(50));
            }
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Ran::TimedOut;
            }
            Err(e) => return Ran::Failed(e.to_string()),
        }
    };
    let stdout = reader.and_then(|r| r.join().ok()).unwrap_or_default();
    Ran::Exited {
        code: status.code().unwrap_or(-1),
        stdout,
    }
}

const QUERY: Duration = Duration::from_secs(20);

#[cfg(unix)]
fn processes() -> Option<Vec<Proc>> {
    let ps = Cmd::new(
        Path::new("/bin/ps"),
        &["-axww", "-o", "pid=,command="],
        Path::new("/"),
        QUERY,
    );
    let out = run(&ps);
    let text = out.ok()?;
    let procs: Vec<Proc> = text.lines().filter_map(parse_ps_line).collect();
    (!procs.is_empty()).then_some(procs)
}

#[cfg(windows)]
fn processes() -> Option<Vec<Proc>> {
    // UTF-8 out: the console code page would garble every non-ASCII command line (#1680).
    let script = "[Console]::OutputEncoding = [Text.Encoding]::UTF8; Get-CimInstance Win32_Process | ForEach-Object { \"$($_.ProcessId)`t$($_.ExecutablePath) $($_.CommandLine)\" }";
    let ps = Cmd::new(
        Path::new("powershell.exe"),
        &["-NoProfile", "-NonInteractive", "-Command", script],
        &std::env::temp_dir(),
        QUERY,
    );
    let out = run(&ps);
    let text = out.ok()?;
    let procs: Vec<Proc> = text
        .lines()
        .filter_map(|l| {
            let (pid, rest) = l.split_once('\t')?;
            Some(Proc {
                pid: pid.trim().parse().ok()?,
                command: rest.trim().to_owned(),
            })
        })
        .collect();
    (!procs.is_empty()).then_some(procs)
}

#[cfg(not(any(unix, windows)))]
fn processes() -> Option<Vec<Proc>> {
    None
}

#[cfg(unix)]
fn process_tree() -> Option<Vec<Running>> {
    let ps = Cmd::new(
        Path::new("/bin/ps"),
        &["-axww", "-o", "pid=,ppid=,etime=,command="],
        Path::new("/"),
        QUERY,
    );
    let out = run(&ps);
    let list: Vec<Running> = out.ok()?.lines().filter_map(parse_running_ps).collect();
    (!list.is_empty()).then_some(list)
}

#[cfg(windows)]
fn process_tree() -> Option<Vec<Running>> {
    let script = "[Console]::OutputEncoding = [Text.Encoding]::UTF8; $n = Get-Date; Get-CimInstance Win32_Process | ForEach-Object { $a = -1; if ($_.CreationDate) { $a = [long]($n - $_.CreationDate).TotalSeconds }; \"$($_.ProcessId)`t$($_.ParentProcessId)`t$a`t$($_.CommandLine)\" }";
    let ps = Cmd::new(
        Path::new("powershell.exe"),
        &["-NoProfile", "-NonInteractive", "-Command", script],
        &std::env::temp_dir(),
        QUERY,
    );
    let out = run(&ps);
    let list: Vec<Running> = out
        .ok()?
        .lines()
        .filter_map(|l| {
            let mut f = l.splitn(4, '\t');
            Some(Running {
                pid: f.next()?.trim().parse().ok()?,
                parent: f.next()?.trim().parse().ok()?,
                age_secs: f.next()?.trim().parse().ok()?,
                command: f.next().unwrap_or("").trim().to_owned(),
            })
        })
        .collect();
    (!list.is_empty()).then_some(list)
}

#[cfg(not(any(unix, windows)))]
fn process_tree() -> Option<Vec<Running>> {
    None
}

/// `  123     1  01-02:03:04 /usr/bin/foo --bar` (`ps -o pid=,ppid=,etime=,command=`) → the
/// process.
#[must_use]
pub fn parse_running_ps(line: &str) -> Option<Running> {
    let mut rest = line.trim_start();
    let mut field = || {
        let (head, tail) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
        rest = tail.trim_start();
        head
    };
    let pid = field().parse().ok()?;
    let parent = field().parse().ok()?;
    let age_secs = parse_etime(field())?;
    Some(Running {
        pid,
        parent,
        age_secs,
        command: rest.trim().to_owned(),
    })
}

/// `[[dd-]hh:]mm:ss` → seconds.
fn parse_etime(text: &str) -> Option<i64> {
    let (days, clock) = match text.split_once('-') {
        Some((d, c)) => (d.parse::<i64>().ok()?, c),
        None => (0, text),
    };
    let mut secs = 0i64;
    let parts: Vec<&str> = clock.split(':').collect();
    if parts.is_empty() || parts.len() > 3 {
        return None;
    }
    for part in parts {
        secs = secs * 60 + part.parse::<i64>().ok()?;
    }
    Some(days * 86_400 + secs)
}

/// `  123 /usr/bin/foo --bar` → the process.
#[must_use]
pub fn parse_ps_line(line: &str) -> Option<Proc> {
    let line = line.trim_start();
    let (pid, command) = line.split_once(char::is_whitespace)?;
    Some(Proc {
        pid: pid.parse().ok()?,
        command: command.trim().to_owned(),
    })
}

/// macOS: one `lsof` over every process of this user (files, folders, working folders).
#[cfg(target_os = "macos")]
fn open_paths() -> Option<Vec<PathBuf>> {
    let uid = nix::unistd::getuid().to_string();
    let lsof = Cmd::new(
        Path::new("/usr/sbin/lsof"),
        &["-n", "-P", "-w", "-Fn", "-u", &uid],
        Path::new("/"),
        Duration::from_secs(60),
    );
    match run(&lsof) {
        // lsof exits 1 when one process could not be inspected; its listing is still whole for
        // the others, and our own processes are always readable.
        Ran::Exited {
            code: 0 | 1,
            stdout,
        } if !stdout.is_empty() => Some(
            stdout
                .lines()
                .filter_map(|l| l.strip_prefix('n'))
                .filter(|n| n.starts_with('/'))
                .map(PathBuf::from)
                .collect(),
        ),
        _ => None,
    }
}

/// Linux: the open files and working folders of every process this user may read.
#[cfg(target_os = "linux")]
fn open_paths() -> Option<Vec<PathBuf>> {
    use std::os::unix::fs::MetadataExt as _;
    let own = std::fs::metadata("/proc/self").ok()?.uid();
    let mut paths = Vec::new();
    for entry in std::fs::read_dir("/proc").ok()?.flatten() {
        let name = entry.file_name();
        if name.to_str().is_none_or(|n| n.parse::<u32>().is_err()) {
            continue;
        }
        let dir = entry.path();
        if std::fs::metadata(&dir).is_ok_and(|m| m.uid() != own) {
            continue;
        }
        if let Ok(cwd) = std::fs::read_link(dir.join("cwd")) {
            paths.push(cwd);
        }
        match std::fs::read_dir(dir.join("fd")) {
            Ok(fds) => paths.extend(
                fds.flatten()
                    .filter_map(|fd| std::fs::read_link(fd.path()).ok()),
            ),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            // An own process the kernel keeps closed (not dumpable: `sshd-session`, `ssh-agent`,
            // `sd-pam`, programs that changed their credentials). Every machine reached over ssh
            // has one, so counting it as unknown would stop every check there (#1680); builds
            // and the tools that use build output are dumpable and listed.
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {}
            Err(_) => return None,
        }
    }
    Some(paths)
}

/// Windows has no listing of open files without privileges: the rename probe in
/// [`held_by_rename`] answers per folder instead.
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn open_paths() -> Option<Vec<PathBuf>> {
    None
}

/// Windows (G4): whether a process holds anything in `dir`, by renaming it to a sibling name and
/// straight back; a refused rename means held. `None`: it could not be put back (it waits under
/// the probe name and the item stops).
#[must_use]
pub fn held_by_rename(dir: &Path) -> Option<bool> {
    let name = dir.file_name()?.to_string_lossy().into_owned();
    let probe = dir.with_file_name(format!("{name}.gitoodo-probe-{}", std::process::id()));
    if probe.exists() {
        return None;
    }
    // The renames touch the parent folder; its time is put back, so the probe does not make a
    // build profile look freshly built (#1682).
    let parent = dir.parent()?;
    let touched = std::fs::metadata(parent).and_then(|m| m.modified()).ok();
    match std::fs::rename(dir, &probe) {
        Ok(()) => {
            let back = std::fs::rename(&probe, dir).ok().map(|()| false);
            if let Some(when) = touched {
                let _ = open_folder(parent).and_then(|f| f.set_modified(when));
            }
            back
        }
        Err(_) => Some(true),
    }
}

/// A folder opened so its times can be set: Windows needs write access and the backup flag.
fn open_folder(path: &Path) -> std::io::Result<std::fs::File> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt as _;
        std::fs::File::options()
            .write(true)
            .custom_flags(0x0200_0000)
            .open(path)
    }
    #[cfg(not(windows))]
    std::fs::File::open(path)
}

/// A program that owns a cache or build folder (G3): its executable name, and optionally a word
/// its arguments must hold (`node …/npm-cli.js`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Owner {
    pub exe: &'static str,
    pub arg: Option<&'static str>,
}

impl Owner {
    #[must_use]
    pub const fn exe(exe: &'static str) -> Self {
        Self { exe, arg: None }
    }

    #[must_use]
    pub const fn with(exe: &'static str, arg: &'static str) -> Self {
        Self {
            exe,
            arg: Some(arg),
        }
    }

    /// Whether `command` is this program: the file name of its first word (without `.exe`,
    /// ignoring case) and, when set, a later word that holds the argument.
    #[must_use]
    pub fn matches(&self, command: &str) -> bool {
        let mut words = command.split_whitespace();
        let Some(first) = words.next() else {
            return false;
        };
        if !exe_name(first).eq_ignore_ascii_case(self.exe) {
            // A program path with spaces (`/Applications/Visual Studio Code.app/…`): its name
            // is still the last part before the first argument.
            return self.arg.is_none()
                && app_exe(command).is_some_and(|n| n.eq_ignore_ascii_case(self.exe));
        }
        match self.arg {
            None => true,
            Some(arg) => words.any(|w| w.contains(arg)),
        }
    }
}

pub(crate) fn exe_name(word: &str) -> &str {
    let name = word.rsplit(['/', '\\']).next().unwrap_or(word);
    match name.rsplit_once('.') {
        Some((stem, ext)) if ext.eq_ignore_ascii_case("exe") => stem,
        _ => name,
    }
}

/// The executable name of a command whose program path holds spaces: the part after the last
/// separator before ` -` or the end.
pub(crate) fn app_exe(command: &str) -> Option<&str> {
    let lower = command.to_ascii_lowercase();
    let program = match lower.find(".exe") {
        Some(end) => &command[..end],
        None => command.split(" -").next()?,
    };
    program.rsplit(['/', '\\']).next().map(str::trim)
}

/// The first process that is one of `owners`; `None`: none runs.
#[must_use]
pub fn running<'a>(procs: &'a [Proc], owners: &[Owner]) -> Option<&'a Proc> {
    let me = std::process::id();
    procs
        .iter()
        .filter(|p| p.pid != me)
        .find(|p| owners.iter().any(|o| o.matches(&p.command)))
}

/// The first process whose command line names `dir` or a path inside it (G3: a tool working
/// there, a program started from there); program paths with spaces count too.
#[must_use]
pub fn naming<'a>(procs: &'a [Proc], dir: &Path) -> Option<&'a Proc> {
    naming_all(procs, dir).into_iter().next()
}

/// Every process whose command line names `dir` or a path inside it ([`naming`]), this one
/// left out.
#[must_use]
pub fn naming_all<'a>(procs: &'a [Proc], dir: &Path) -> Vec<&'a Proc> {
    naming_on(procs, dir, cfg!(windows))
}

/// [`naming_all`] by the rules of Windows (`windows`) or of the other systems (tests).
pub(crate) fn naming_on<'a>(procs: &'a [Proc], dir: &Path, windows: bool) -> Vec<&'a Proc> {
    let spellings = spellings_on(dir, windows);
    let me = std::process::id();
    procs
        .iter()
        .filter(|p| p.pid != me)
        .filter(|p| {
            let command = fold_on(&p.command, windows);
            spellings.iter().any(|d| mentions(&command, d))
        })
        .collect()
}

/// `\\?\C:\x` → `C:\x`, `\\?\UNC\host\x` → `\\host\x`: the form command lines use for a
/// path `canonicalize` returned on Windows (#1682); every other path as it is.
#[must_use]
pub fn plain(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    match text.strip_prefix(r"\\?\") {
        Some(rest) => match rest.strip_prefix(r"UNC\") {
            Some(share) => PathBuf::from(format!(r"\\{share}")),
            None => PathBuf::from(rest),
        },
        None => path.to_path_buf(),
    }
}

/// How a command line may spell `dir`: as it is and, on Windows, without the verbatim prefix,
/// with forward slashes and with backslashes only, case folded like [`fold_on`]. A path joined
/// from a `~/…` setting carries both separators (`C:\Users\me\gitoodo/worktrees\app\7`, #1901),
/// while command lines spell it with one kind.
fn spellings_on(dir: &Path, windows: bool) -> Vec<String> {
    let mut out = vec![fold_on(&dir.to_string_lossy(), windows)];
    if windows {
        let plain = fold_on(&plain(dir).to_string_lossy(), windows);
        out.push(plain.replace('\\', "/"));
        out.push(plain.replace('/', "\\"));
        out.push(plain);
    }
    out.sort();
    out.dedup();
    out
}

/// Windows paths ignore case; other systems' do not.
fn fold_on(text: &str, windows: bool) -> String {
    if windows {
        text.to_lowercase()
    } else {
        text.to_owned()
    }
}

/// Whether `text` holds `path` as a whole path, not as the start of a longer name.
fn mentions(text: &str, path: &str) -> bool {
    if path.is_empty() {
        return false;
    }
    let mut from = 0;
    while let Some(at) = text[from..].find(path) {
        let start = from + at;
        let end = start + path.len();
        let open = text[..start]
            .chars()
            .next_back()
            .is_none_or(|c| matches!(c, ' ' | '=' | '"' | '\'' | ':'));
        let close = text[end..]
            .chars()
            .next()
            .is_none_or(|c| matches!(c, '/' | '\\' | ' ' | '"' | '\''));
        if open && close {
            return true;
        }
        from = end;
    }
    false
}

/// The first open path at or inside `dir`.
#[must_use]
pub fn open_inside<'a>(open: &'a [PathBuf], dir: &Path) -> Option<&'a PathBuf> {
    open.iter().find(|p| p.starts_with(dir))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn an_unreadable_runtime_cwd_makes_the_runtime_snapshot_unknown() {
        let cwd = Path::new(r"C:\work");
        let snapshot = |unreadable| {
            windows_working_dirs_snapshot(
                [
                    ("app.exe".into(), Some(cwd), Some(true)),
                    (unreadable, None, Some(true)),
                ]
                .into_iter(),
                Some(&["node"]),
            )
        };
        assert_eq!(snapshot("editor.exe".into()), Some(Vec::new()));
        assert_eq!(snapshot("NODE.EXE".into()), None);
    }

    #[cfg(windows)]
    #[test]
    fn a_runtime_owned_by_another_user_does_not_make_cwds_unknown() {
        let cwd = Path::new(r"C:\work");
        let snapshot = |same_user| {
            windows_working_dirs_snapshot(
                [
                    ("bun.exe".into(), Some(cwd), Some(true)),
                    ("node.exe".into(), None, same_user),
                ]
                .into_iter(),
                Some(&["bun", "node"]),
            )
        };
        assert_eq!(
            snapshot(Some(false)),
            Some(vec![("bun.exe".to_owned(), cwd.to_path_buf())])
        );
        assert_eq!(snapshot(None), None);
    }

    /// `ps` gives the age as `[[dd-]hh:]mm:ss` (#1931).
    #[test]
    fn a_ps_line_with_parent_and_age_reads() {
        let p = parse_running_ps("  412   1 01-02:03:04 cargo build --release").unwrap();
        assert_eq!((p.pid, p.parent, p.age_secs), (412, 1, 93_784));
        assert_eq!(p.command, "cargo build --release");
        assert_eq!(parse_running_ps("7 6 05:09 sh").unwrap().age_secs, 309);
        assert_eq!(parse_running_ps("7 6 1:00:00 sh").unwrap().age_secs, 3600);
        assert!(parse_running_ps("7 6 soon sh").is_none());
    }

    /// A process table in a console code page (a "ü" as one Latin-1 byte) still reads: one
    /// stray byte must not empty the answer, which would stop every cleanup (#1680).
    #[cfg(unix)]
    #[test]
    fn output_that_is_not_utf8_still_reads() {
        let cmd = Cmd::new(
            Path::new("/bin/sh"),
            &["-c", "printf '12\\tM\\374nchen.exe\\n13\\tcargo build\\n'"],
            Path::new("/"),
            QUERY,
        );
        let Ran::Exited { code: 0, stdout } = run(&cmd) else {
            panic!("sh did not run");
        };
        let lines: Vec<&str> = stdout.lines().collect();
        assert_eq!(lines.len(), 2, "{stdout:?}");
        assert_eq!(lines[1], "13\tcargo build");
    }

    /// A satellite's worktree root comes from `~/gitoodo/worktrees`, so its paths carry both
    /// separators on Windows; the test app and the tools a worker left there spell them with
    /// backslashes only, and must still be found (#1901).
    #[test]
    fn a_windows_path_with_both_separators_is_found_in_command_lines() {
        let procs = vec![
            Proc {
                pid: 11,
                command: r"C:\Users\me\gitoodo\worktrees\app\7\target\debug\app.exe C:\Users\me\gitoodo\worktrees\app\7\target\debug\app.exe"
                    .into(),
            },
            Proc {
                pid: 12,
                command: r#""node" "C:/Users/me/gitoodo/worktrees/app/7/node_modules/.bin/../typescript/bin/tsc""#
                    .into(),
            },
            Proc {
                pid: 13,
                command: r"C:\Users\me\gitoodo\worktrees\app\70\target\debug\app.exe".into(),
            },
        ];
        let dir = Path::new(r"C:\Users\me\gitoodo/worktrees\app\7");
        let pids: Vec<u32> = naming_on(&procs, dir, true).iter().map(|p| p.pid).collect();
        assert_eq!(pids, [11, 12]);
        // Other systems keep case and separators as they are.
        assert!(naming_on(&procs, dir, false).is_empty());
    }

    #[test]
    fn working_folders_come_from_lsof_fields() {
        let text = "p12\nccargo\nfcwd\nn/Users/a/dev/x\np13\ncrustc\nfcwd\nn/Users/a/dev/x/.agent/worktrees/b\np14\ncodd\nnnot-a-path\n";
        assert_eq!(
            parse_lsof_cwds(text),
            [
                ("cargo".to_owned(), PathBuf::from("/Users/a/dev/x")),
                (
                    "rustc".to_owned(),
                    PathBuf::from("/Users/a/dev/x/.agent/worktrees/b")
                ),
            ]
        );
    }

    #[test]
    fn owners_match_by_program_and_argument() {
        let npm = Owner::exe("npm");
        assert!(npm.matches("/opt/homebrew/bin/npm install"));
        assert!(npm.matches("C:\\Program Files\\nodejs\\npm.exe ci"));
        assert!(!npm.matches("/usr/bin/npmx"));
        let cli = Owner::with("node", "npm-cli.js");
        assert!(cli.matches("node /usr/lib/node_modules/npm/bin/npm-cli.js ci"));
        assert!(!cli.matches("node server.js"));
        let code = Owner::exe("Electron");
        assert!(code.matches("/Applications/Visual Studio Code.app/Contents/MacOS/Electron"));
        let procs = vec![
            Proc {
                pid: 1,
                command: "/usr/bin/cargo build --manifest-path=/w/repo/Cargo.toml".into(),
            },
            Proc {
                pid: 2,
                command: "/bin/zsh".into(),
            },
        ];
        assert_eq!(
            running(&procs, &[Owner::exe("zsh")]).map(|p| p.pid),
            Some(2)
        );
        assert_eq!(running(&procs, &[Owner::exe("uv")]), None);
        assert_eq!(naming(&procs, Path::new("/w/repo")).map(|p| p.pid), Some(1));
        assert_eq!(naming(&procs, Path::new("/w/rep")), None);
        // A canonical Windows path is found as command lines spell it (#1682).
        if cfg!(windows) {
            let procs = vec![
                Proc {
                    pid: 3,
                    command: r"c:\tools\cargo.exe build --manifest-path=C:\W\Repo\Cargo.toml"
                        .into(),
                },
                Proc {
                    pid: 4,
                    command: "rustc C:/w/other/src/lib.rs".into(),
                },
            ];
            let at = |dir: &str| naming(&procs, Path::new(dir)).map(|p| p.pid);
            assert_eq!(at(r"\\?\C:\w\repo"), Some(3));
            assert_eq!(at(r"\\?\C:\w\other"), Some(4));
            assert_eq!(at(r"\\?\C:\w\rep"), None);
        }
        assert_eq!(plain(Path::new(r"\\?\C:\x")), PathBuf::from(r"C:\x"));
        assert_eq!(
            plain(Path::new(r"\\?\UNC\host\share")),
            PathBuf::from(r"\\host\share")
        );
        assert_eq!(plain(Path::new("/w/repo")), PathBuf::from("/w/repo"));
        // The rename probe leaves the parent's time as it was.
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("incremental");
        std::fs::create_dir(&dir).unwrap();
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(5 * 86_400);
        open_folder(tmp.path()).unwrap().set_modified(old).unwrap();
        assert_eq!(held_by_rename(&dir), Some(false));
        assert!(dir.is_dir());
        let after = std::fs::metadata(tmp.path()).unwrap().modified().unwrap();
        assert!(
            after.duration_since(old).unwrap_or_default().as_secs() < 2,
            "{after:?}"
        );
        assert_eq!(
            parse_ps_line("  42 /bin/ls -l").unwrap().command,
            "/bin/ls -l"
        );
        let open = vec![PathBuf::from("/w/repo/target/debug/.cargo-lock")];
        assert!(open_inside(&open, Path::new("/w/repo/target")).is_some());
        assert!(open_inside(&open, Path::new("/w/other")).is_none());
    }

    #[cfg(unix)]
    #[test]
    fn commands_end_at_their_time_limit() {
        let dir = tempfile::tempdir().unwrap();
        let sleep = Cmd::new(
            Path::new("/bin/sleep"),
            &["5"],
            dir.path(),
            Duration::from_millis(200),
        );
        let started = Instant::now();
        assert_eq!(run(&sleep), Ran::TimedOut);
        assert!(started.elapsed() < Duration::from_secs(4));
        let echo = Cmd::new(Path::new("/bin/echo"), &["hi"], dir.path(), QUERY);
        assert_eq!(run(&echo).ok(), Some("hi\n"));
        assert!(matches!(
            run(&Cmd::new(
                Path::new("/no/such/tool"),
                &[],
                dir.path(),
                QUERY
            )),
            Ran::Failed(_)
        ));
    }

    #[test]
    fn the_rename_probe_puts_the_folder_back() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("cache");
        std::fs::create_dir_all(&target).unwrap();
        assert_eq!(held_by_rename(&target), Some(false));
        assert!(target.is_dir());
    }
}
