//! Local PTY host (spec 7.3): runs one worker program in a pseudo terminal, keeps a bounded ring
//! of its output (for reading its text), its current screen (for viewers that attach later) and
//! the time of the last output for the hang policy, and fans the output out to attach clients.

use crate::screen::Screen;
use crate::terminal_queries::{Part, Queries, Query, answer};
use gitoodo_core::dispatcher_rpc::Frame;
use gitoodo_core::logging::transcript::Transcript;
use gitoodo_core::orchestration::dispatch::handover;
use gitoodo_core::service_rpc::{MAX_REPLY, read_message, write_message};
use portable_pty::{CommandBuilder, MasterPty, PtySize, native_pty_system};
use std::collections::VecDeque;
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::Instant;
use tokio::sync::{broadcast, watch};

/// Output kept for late attach clients.
pub const RING_BYTES: usize = 256 * 1024;

/// The cursor position request ConPTY sends first (it is started to inherit the cursor) and
/// waits for before the program's output comes through.
#[cfg(any(windows, test))]
const CONPTY_START: &[u8] = b"\x1b[6n";

/// On the first read (Windows): answers ConPTY's start request itself, as a fresh terminal
/// (cursor at the top left), so a worker nobody watches (a detached host, #965) does not wait
/// for a viewer, and takes the request out of the output, so a viewer attaching later does not
/// answer it again into the agent's input. Returns the length of what is left in `buf`.
#[cfg(any(windows, test))]
fn answer_conpty_start(
    handshake: &mut Option<Arc<Mutex<Box<dyn std::io::Write + Send>>>>,
    buf: &mut [u8],
    n: usize,
) -> usize {
    let Some(writer) = handshake.take() else {
        return n;
    };
    if !buf[..n].starts_with(CONPTY_START) {
        return n;
    }
    let mut writer = lock(&writer);
    let _ = writer.write_all(b"\x1b[1;1R");
    let _ = writer.flush();
    buf.copy_within(CONPTY_START.len()..n, 0);
    n - CONPTY_START.len()
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Where [`mono_ms`] starts: a worker taken over from its host carries the silence it had there
/// (`Frame::Silent`), which may reach back before this process started.
const MONO_BASE_MS: u64 = 30 * 86_400_000;

/// Milliseconds since the first call in this process (monotonic), plus [`MONO_BASE_MS`].
pub fn mono_ms() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    u64::try_from(START.get_or_init(Instant::now).elapsed().as_millis())
        .unwrap_or(u64::MAX)
        .saturating_add(MONO_BASE_MS)
}

#[derive(Clone)]
pub struct SpawnSpec {
    pub program: String,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    pub env: Vec<(String, String)>,
    /// Start from the allowlisted environment (no API keys or tokens) instead of inheriting this
    /// process's; used by workers of other agents (#428).
    pub clean_env: bool,
    /// The worker's agent when a satellite resolves the program itself (#442); `None` locally
    /// and for Claude Code.
    pub agent: Option<gitoodo_core::agent::AgentKind>,
    /// Keep the output as the transcript of this run: log folder and run ID (#749,
    /// `gitoodo_core::logging::transcript`). `None` for automations and tests.
    pub transcript: Option<(PathBuf, String)>,
}

impl std::fmt::Debug for SpawnSpec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SpawnSpec")
            .field("program", &self.program)
            .field("cwd", &self.cwd)
            .field("clean_env", &self.clean_env)
            .field("agent", &self.agent)
            .finish_non_exhaustive()
    }
}

/// Claude Code checks the worktree and, for repository-level tool permissions, its clone.
fn trust_worktree(spec: &SpawnSpec) {
    use gitoodo_core::agent::claude_trust;
    let claude = Path::new(&spec.program)
        .file_stem()
        .is_some_and(|s| s.eq_ignore_ascii_case("claude"));
    if !claude {
        return;
    }
    let Some(config) = claude_trust::config_file() else {
        return;
    };
    trust_worker_folders(&config, &spec.cwd);
}

fn trust_worker_folders(config: &Path, worktree: &Path) {
    let common = gitoodo_core::orchestration::dispatch::worktree::common_git_dir(worktree);
    // Only a clone's .git directory identifies its parent as the checkout.
    let clone = common
        .as_deref()
        .filter(|dir| dir.ends_with(".git"))
        .and_then(Path::parent);
    for folder in std::iter::once(worktree).chain(clone) {
        if let Err(e) = gitoodo_core::agent::claude_trust::trust_folder(config, folder) {
            tracing::warn!(event = "worker.trust_failed", folder = %folder.display(), error = %e, "cannot mark folder as trusted for Claude Code");
        }
    }
}

/// A Codex worker (#934) gets its worktree's folder trust as session settings in front of its
/// arguments, built here because only the starting host knows how its file system spells the
/// folder (`gitoodo_core::agent::worker::codex_trust_args`). Nothing for other programs.
fn codex_trust(spec: &SpawnSpec) -> Vec<String> {
    let codex = Path::new(&spec.program)
        .file_stem()
        .is_some_and(|s| s.eq_ignore_ascii_case("codex"));
    if !codex {
        return Vec::new();
    }
    let mut folders = vec![spec.cwd.clone()];
    if let Ok(real) = spec.cwd.canonicalize() {
        folders.push(real);
    }
    gitoodo_core::agent::worker::codex_trust_args(&spec.args, &folders)
}

fn is_antigravity_program(program: &str) -> bool {
    Path::new(program)
        .file_stem()
        .is_some_and(|s| s.eq_ignore_ascii_case("agy"))
}

/// An Antigravity worker gets its hook folder, its folder trust and its session settings in front
/// of its arguments (`gitoodo_core::agent::worker::antigravity_host_args`), built here because
/// only the starting host knows its own `gitoodo` for the hooks and how its file system spells
/// the worktree. Nothing for other programs or for own sessions that already carry `--settings`.
fn antigravity_start(spec: &SpawnSpec) -> Vec<String> {
    if !is_antigravity_program(&spec.program) {
        return Vec::new();
    }
    if spec
        .args
        .iter()
        .any(|a| a == "--settings" || a.starts_with("--settings="))
    {
        return Vec::new();
    }
    use gitoodo_core::agent::worker;
    // Hooks only some versions know go into a hook file of their own (one per set of hooks).
    let version = program_version(Path::new(&spec.program));
    let session_start = worker::antigravity_takes_session_start(version.as_deref());
    let hooks_dir = gitoodo_core::paths::state_dir()
        .ok()
        .map(|state| state.join(worker::antigravity_hooks_dir(session_start)));
    let program = gitoodo_core::agent::hook_cli::own_programs().codex;
    antigravity_start_with(spec, hooks_dir.as_deref(), &program, session_start)
}

fn antigravity_start_with(
    spec: &SpawnSpec,
    hooks_dir: Option<&Path>,
    hook_program: &str,
    session_start: bool,
) -> Vec<String> {
    use gitoodo_core::agent::worker;
    if !is_antigravity_program(&spec.program)
        || spec
            .args
            .iter()
            .any(|a| a == "--settings" || a.starts_with("--settings="))
    {
        return Vec::new();
    }
    let mut folders = vec![spec.cwd.clone()];
    if let Ok(real) = spec.cwd.canonicalize() {
        folders.push(real);
    }
    let hooks = hooks_dir.and_then(|dir| match write_antigravity_hooks(dir, hook_program, session_start) {
        Ok(()) => Some(dir),
        Err(e) => {
            tracing::warn!(event = "worker.hooks_failed", folder = %dir.display(), error = %e, "cannot write the Antigravity hook file; the worker runs without hooks");
            None
        }
    });
    worker::antigravity_host_args(&spec.args, &folders, hooks)
}

/// Writes the hook file of this host's Antigravity workers below `dir`, when it differs; with
/// `session_start` the version-dependent `SessionStart` hook too.
fn write_antigravity_hooks(dir: &Path, program: &str, session_start: bool) -> std::io::Result<()> {
    let text = gitoodo_core::agent::worker::antigravity_hooks_json(program, session_start);
    let file = dir.join(".agents").join("hooks.json");
    if std::fs::read_to_string(&file).is_ok_and(|old| old == text) {
        return Ok(());
    }
    std::fs::create_dir_all(dir.join(".agents"))?;
    let temp = file.with_extension("json.tmp");
    std::fs::write(&temp, text)?;
    std::fs::rename(&temp, &file)
}

/// The arguments of a start on Windows with a prompt too long for its command line moved into a
/// file (#1561): an npm-installed agent is a `.cmd` shim that `cmd.exe` runs, whose line ends at
/// 8191 characters. Unchanged on other systems and for a line that fits.
fn fit_windows_line(spec: &SpawnSpec, args: Vec<String>) -> Vec<String> {
    use gitoodo_core::agent::command_line;
    if !cfg!(windows) {
        return args;
    }
    if command_line::windows_length(&spec.program, &args) <= command_line::CMD_SHIM_BOUND {
        return args;
    }
    let path = spec
        .env
        .iter()
        .rev()
        .find(|(key, _)| key.eq_ignore_ascii_case("PATH"))
        .map(|(_, value)| std::ffi::OsString::from(value))
        .or_else(|| std::env::var_os("PATH"));
    let dirs: Vec<PathBuf> = path
        .as_deref()
        .map(|p| std::env::split_paths(p).collect())
        .unwrap_or_default();
    // The Pi wrapper starts the actual agent with the same prompt. Its npm shim
    // can have a shorter command-line limit than the wrapper executable.
    let launched = match args.as_slice() {
        [command, separator, pi, ..]
            if command == gitoodo_core::agent::worker::PI_RUN && separator == "--" =>
        {
            pi
        }
        _ => &spec.program,
    };
    let ext =
        command_line::start_extension(launched, &dirs, std::env::var("PATHEXT").ok().as_deref());
    let Ok(state) = gitoodo_core::paths::state_dir() else {
        return args;
    };
    let fitted = command_line::fit(
        true,
        &spec.program,
        ext.as_deref(),
        args.clone(),
        &state.join("prompts"),
    );
    if fitted != args {
        tracing::info!(event = "worker.prompt_file", program = %spec.program, "the prompt is too long for the command line here; the worker reads it from a file");
    }
    fitted
}

/// The arguments the agent of `spec` starts with on this host: a lean worker's
/// (`gitoodo_core::agent::lean`) are completed from this computer's agent configuration (the
/// user's plugins, the Codex MCP servers and hooks), read where the process starts because a
/// worker machine has its own. The configuration folders follow the environment the agent will
/// see. The hook commands of a worker a satellite runs get this host's own `gitoodo`
/// (`gitoodo_core::agent::hook_cli`). Other arguments stay as they are.
fn host_args(spec: &SpawnSpec) -> Vec<String> {
    let var = |name: &str| {
        spec.env
            .iter()
            .rev()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.clone())
            .or_else(|| {
                (!spec.clean_env || gitoodo_core::agent::env::is_allowed(name))
                    .then(|| std::env::var(name).ok())
                    .flatten()
            })
    };
    // A worker another machine sent calls this host's `gitoodo` in its hooks.
    let args = gitoodo_core::agent::hook_cli::with_own_cli(
        &spec.args,
        &gitoodo_core::agent::hook_cli::own_programs(),
    );
    let args = gitoodo_core::agent::lean::for_host(
        Path::new(&spec.program),
        &args,
        &var,
        gitoodo_core::agent::detect::home_dir().as_deref(),
    );
    // Hooks only some versions know, added where the agent's version (read once) takes them: a
    // Codex reports each tool's start (#1441), a Claude Code a dialog the moment it opens.
    let program = Path::new(&spec.program);
    let stem = program
        .file_stem()
        .map(|s| s.to_string_lossy().to_lowercase());
    match stem.as_deref() {
        Some("codex") => {
            use gitoodo_core::agent::worker;
            let version = program_version(program);
            let takes = worker::codex_takes_tool_start(version.as_deref());
            let args = worker::with_codex_tool_start(&args, takes);
            worker::with_codex_version_hooks(
                &args,
                version.as_deref().and_then(worker::codex_version),
            )
        }
        Some("claude") if args.iter().any(|a| a == "--settings") => {
            let version = program_version(program);
            let takes = gitoodo_core::agent::worker::claude_takes_prompt_hooks(version.as_deref());
            gitoodo_core::agent::worker::with_claude_prompt_hooks(&args, takes)
        }
        _ => args,
    }
}

/// The `--version` output of the agent at `program`, read once per program file on this machine
/// (`gitoodo_core::agent::capability`, an update is read again at its next start).
fn program_version(program: &Path) -> Option<String> {
    gitoodo_core::agent::capability::version(program)
}

/// `args` without the options Gitoodo adds that the installed agent of `spec` does not list in
/// its `--help` (`gitoodo_core::agent::capability`): an older version then starts without them
/// instead of refusing the start. An unreadable help, and other programs, keep every option.
fn known_flags(spec: &SpawnSpec, args: Vec<String>) -> Vec<String> {
    use gitoodo_core::agent::capability;
    let program = Path::new(&spec.program);
    let optional: &[(&str, usize)] = match program
        .file_stem()
        .map(|s| s.to_string_lossy().to_lowercase())
        .as_deref()
    {
        Some("codex") => &capability::CODEX_OPTIONAL_FLAGS,
        Some("agy") => &capability::ANTIGRAVITY_OPTIONAL_FLAGS,
        _ => return args,
    };
    if !args
        .iter()
        .take_while(|a| *a != "--")
        .any(|a| optional.iter().any(|(flag, _)| a == flag))
    {
        return args;
    }
    let help = capability::help(program);
    capability::without_unknown_flags(&args, help.as_deref(), optional)
}

/// Sets the spec's own variables. macOS: with the worker's marker, and returns what goes with
/// the worker when it ends (#2779).
#[cfg(target_os = "macos")]
fn set_spec_env(
    command: &mut CommandBuilder,
    spec: &SpawnSpec,
) -> Option<crate::worker_reap::Scope> {
    let mut env = spec.env.clone();
    let reap = crate::worker_reap::scope(&mut env, &spec.cwd);
    for (key, value) in env {
        command.env(key, value);
    }
    reap
}

#[cfg(target_os = "macos")]
fn track(
    reap: Option<crate::worker_reap::Scope>,
    pid: Option<u32>,
) -> Option<crate::worker_reap::Tracker> {
    reap.zip(pid)
        .map(|(scope, pid)| crate::worker_reap::Tracker::start(scope, pid))
}

#[cfg(target_os = "macos")]
fn finish(tracker: Option<crate::worker_reap::Tracker>) {
    if let Some(tracker) = tracker {
        tracker.finish();
    }
}

// Elsewhere nothing is tracked here.
#[cfg(not(target_os = "macos"))]
fn set_spec_env(command: &mut CommandBuilder, spec: &SpawnSpec) -> Option<()> {
    for (key, value) in &spec.env {
        command.env(key, value);
    }
    // Linux: the marker lets the orphan watchdog tell what an ended worker left (#2996).
    #[cfg(target_os = "linux")]
    {
        use crate::orphan_watch::MARKER_ENV;
        let has = |name: &str| spec.env.iter().any(|(k, v)| k == name && !v.is_empty());
        if has(gitoodo_core::logging::run::RUN_ID_ENV) && !has(MARKER_ENV) {
            command.env(MARKER_ENV, gitoodo_core::logging::run::new_run_id());
        }
    }
    None
}

#[cfg(not(target_os = "macos"))]
fn track(_reap: Option<()>, _pid: Option<u32>) -> Option<()> {
    None
}

#[cfg(not(target_os = "macos"))]
fn finish(_tracker: Option<()>) {}

/// What the output builds up: the raw tail and the screen it draws.
struct Output {
    ring: VecDeque<u8>,
    screen: Screen,
    /// The screen viewers get when it differs from [`Self::screen`] (#1566): a run started
    /// again after its host was lost shows its last screen from the transcript above the new
    /// output. Only viewers see it; what the dispatcher reads off the screen (prompts, limit
    /// notices, a named blocker) comes from [`Self::screen`], so old text never counts again.
    view: Option<Screen>,
}

impl Output {
    fn new() -> Self {
        Self {
            ring: VecDeque::new(),
            screen: Screen::new(START_SIZE.0, START_SIZE.1),
            view: None,
        }
    }

    fn push(&mut self, bytes: &[u8]) {
        self.ring.extend(bytes);
        let over = self.ring.len().saturating_sub(RING_BYTES);
        self.ring.drain(..over);
        self.screen.process(bytes);
        if let Some(view) = self.view.as_mut() {
            view.process(bytes);
        }
    }

    fn resize(&mut self, cols: u16, rows: u16) {
        self.screen.resize(cols, rows);
        if let Some(view) = self.view.as_mut() {
            view.resize(cols, rows);
        }
    }
}

/// What a viewer gets on attaching: the terminal size, the bytes that draw the current screen
/// on a fresh terminal of that size, and the output and size changes after them.
pub struct View {
    pub size: (u16, u16),
    pub screen: Vec<u8>,
    pub live: broadcast::Receiver<Chunk>,
}

/// One step of a worker's terminal as a viewer follows it: output, or a new size. Both travel in
/// one stream, in the order the terminal saw them: the output an agent draws after a size change
/// (its repaint for the new grid) always comes after that change, so a viewer never draws a
/// frame for one grid on a terminal of another (rows that wrap into the next one, a prompt drawn
/// twice).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Chunk {
    Output(Vec<u8>),
    Size(u16, u16),
}

struct Shared {
    alive: AtomicBool,
    output: Mutex<Output>,
    /// Held across a whole resize, so two resizes never interleave (see [`Shared::resize_with`]).
    resizing: Mutex<()>,
    last_output_ms: AtomicU64,
    /// The host said how long its worker was silent ([`Frame::Silent`]): the screen it sends
    /// next redraws what was there, it is no sign of life.
    replay: AtomicBool,
    /// The worker's host went away without saying how the worker ended (#1566): it crashed or
    /// was killed, the agent with it.
    lost: AtomicBool,
    out: broadcast::Sender<Vec<u8>>,
    /// Output and size changes in order, for viewers ([`PtyWorker::view`]).
    chunks: broadcast::Sender<Chunk>,
    exit: watch::Sender<Option<Option<u32>>>,
    /// Terminal size in cells (columns, rows), for viewers that draw at the worker's size.
    size: watch::Sender<(u16, u16)>,
}

impl Shared {
    fn new() -> Self {
        let (out, _) = broadcast::channel(256);
        let (chunks, _) = broadcast::channel(256);
        let (exit, _) = watch::channel(None);
        let (size, _) = watch::channel(START_SIZE);
        Self {
            alive: AtomicBool::new(true),
            output: Mutex::new(Output::new()),
            resizing: Mutex::new(()),
            last_output_ms: AtomicU64::new(mono_ms()),
            replay: AtomicBool::new(false),
            lost: AtomicBool::new(false),
            out,
            chunks,
            exit,
            size,
        }
    }

    /// Output of the worker: kept, and sent to every reader and viewer under the lock, so each
    /// sees every byte exactly once and in order with the size changes.
    fn emit(&self, bytes: &[u8]) {
        // The first output after the host's word on the silence is the screen it redraws.
        if !self.replay.swap(false, Ordering::AcqRel) {
            self.last_output_ms.store(mono_ms(), Ordering::Relaxed);
        }
        let mut output = lock(&self.output);
        output.push(bytes);
        let _ = self.out.send(bytes.to_vec());
        let _ = self.chunks.send(Chunk::Output(bytes.to_vec()));
    }

    /// The worker was silent `ms` at its host when this process attached: its last output was
    /// then, and the screen the host sends next is a redraw of it.
    fn carry_silence(&self, ms: u64) {
        self.last_output_ms
            .store(mono_ms().saturating_sub(ms), Ordering::Relaxed);
        self.replay.store(true, Ordering::Release);
    }

    /// The answer to an agent's question to its terminal, from the screen as drawn up to it.
    fn answer(&self, query: &Query) -> Vec<u8> {
        let mut output = lock(&self.output);
        if matches!(query, Query::StatusProbe { .. }) {
            output.screen.note_status_probe();
        }
        answer(query, &output.screen)
    }

    /// The terminal's new size: the screen follows it, every viewer hears of it.
    fn set_size(&self, cols: u16, rows: u16) {
        self.resize_with(cols, rows, || true);
    }

    /// Applies a new size with `apply` (the pseudo terminal's own resize, which sends the
    /// program `SIGWINCH`). The screen and the viewers' stream get the new size first, under the
    /// output lock: whatever the program draws for the new size is read after it. The resize
    /// itself runs outside that lock: on Windows the console may wait until its pending output
    /// is read, and the reader needs the lock for that. If it fails, the old size is put back.
    fn resize_with(&self, cols: u16, rows: u16, apply: impl FnOnce() -> bool) {
        if cols == 0 || rows == 0 {
            return;
        }
        let _resizing = lock(&self.resizing);
        let before = *self.size.borrow();
        self.mark_size(cols, rows);
        if !apply() {
            self.mark_size(before.0, before.1);
        }
    }

    /// Records a size change in the output's order: the screen follows it, every viewer hears
    /// of it.
    fn mark_size(&self, cols: u16, rows: u16) {
        let mut output = lock(&self.output);
        output.resize(cols, rows);
        let changed = self.size.send_if_modified(|now| {
            let changed = *now != (cols, rows);
            *now = (cols, rows);
            changed
        });
        if changed {
            let _ = self.chunks.send(Chunk::Size(cols, rows));
        }
    }
}

/// Size of a new worker's pseudo terminal (columns, rows).
pub const START_SIZE: (u16, u16) = (120, 40);

pub struct PtyWorker {
    shared: Arc<Shared>,
    backend: Backend,
    /// The started program's process id, the root of the worker's process tree (#952).
    pid: Option<u32>,
    /// Paused for lack of disk space (#970): its processes are stopped.
    frozen: Mutex<bool>,
    /// The detached host holding the worker's terminal (#965); `None` for a child of this
    /// process.
    host: Option<HostRef>,
}

/// Where the worker's terminal lives.
enum Backend {
    /// A pseudo terminal of this process.
    Local {
        writer: Arc<Mutex<Box<dyn std::io::Write + Send>>>,
        killer: Mutex<Box<dyn portable_pty::ChildKiller + Send + Sync>>,
        // Keeps the pseudo terminal open until the worker is dropped; resized by viewers.
        master: Mutex<Box<dyn MasterPty + Send>>,
        images: crate::paste_file::Images,
    },
    /// A detached `gitoodo worker-host` holds it (#965); input and size go there as attach
    /// frames.
    Hosted {
        frames: Mutex<tokio::sync::mpsc::UnboundedSender<Frame>>,
        runtime: tokio::runtime::Handle,
        gemini: bool,
    },
    /// Taken over after it had ended (#965): only its exit code is left.
    Ended,
}

/// Starting workers under detached hosts (#965): the `gitoodo` program and the folder of the
/// run files and sockets. Without the program (tests) workers start as children, and only
/// workers taken over from run files have a host.
#[derive(Debug, Clone)]
pub struct Hosting {
    pub exe: Option<PathBuf>,
    pub runs_dir: PathBuf,
    /// The process the host ends with (Windows); `None` for a host that outlives its starter.
    pub supervisor: Option<u32>,
}

/// The host of a hosted worker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostRef {
    pub id: String,
    pub socket: PathBuf,
    /// The host process (`None` when taken over: the run file has it).
    pub pid: Option<u32>,
}

/// The worker's folder must be a folder that is there (#1813): `portable_pty` starts in the home
/// folder instead of one that is missing, and a worker there works outside its repository.
///
/// # Errors
/// The folder is missing or not a folder.
pub fn check_cwd(cwd: &Path) -> Result<(), String> {
    if cwd.as_os_str().is_empty() {
        return Err(
            "worker worktree is unavailable: no folder given; the worker is not started".into(),
        );
    }
    if cwd.is_dir() {
        Ok(())
    } else {
        Err(format!(
            "worker worktree is unavailable: {} is not there; the worker is not started",
            cwd.display()
        ))
    }
}

/// Claude Code's switch that turns off its own updater, set for every worker.
pub const NO_SELF_UPDATE: (&str, &str) = ("DISABLE_AUTOUPDATER", "1");

/// Complete the worker launch on the machine that owns the PTY.
fn worker_command(
    spec: &SpawnSpec,
    mut args: Vec<String>,
    images: &crate::paste_file::Images,
) -> Result<(CommandBuilder, Option<tempfile::TempPath>), String> {
    use gitoodo_core::agent::worker::{ACP_TERMINAL, PI_RUN, PI_WORKER_EXTENSION, acp_run_args};
    if let [marker, protocol, rest @ .., prompt] = args.as_slice()
        && marker == ACP_TERMINAL
    {
        let own = std::env::current_exe().map_err(|e| e.to_string())?;
        let mut command = CommandBuilder::new(own);
        let mut child = vec![protocol.clone()];
        let model = if protocol == "acp" {
            let [model] = rest else {
                return Err("missing OpenCode worker model argument".into());
            };
            Some(model)
        } else {
            child.extend_from_slice(rest);
            None
        };
        let mut wrapper = acp_run_args(prompt, &spec.program, &child);
        if let Some(dir) = images.acp_dir() {
            wrapper.splice(
                1..1,
                ["--paste-dir".into(), dir.to_string_lossy().into_owned()],
            );
        }
        if let Some(model) = model {
            wrapper.splice(1..1, ["--opencode-model".into(), model.clone()]);
        }
        command.args(wrapper);
        return Ok((command, None));
    }
    let mut extension = None;
    let pi_offset = match args.as_slice() {
        [command, separator, _, ..] if command == PI_RUN && separator == "--" => 3,
        _ => 0,
    };
    if args[pi_offset..].starts_with(&["--extension".into(), PI_WORKER_EXTENSION.into()]) {
        let mut file = tempfile::Builder::new()
            .suffix(".mjs")
            .tempfile()
            .map_err(|e| e.to_string())?;
        std::io::Write::write_all(&mut file, include_bytes!("pi_worker.mjs"))
            .map_err(|e| e.to_string())?;
        let path = file.into_temp_path();
        args[pi_offset + 1] = path.to_string_lossy().into_owned();
        extension = Some(path);
    }
    let (program, args) = windows_start(spec, args)?;
    let mut command = CommandBuilder::new(&program);
    command.args(args);
    Ok((command, extension))
}

/// The folders of the `PATH` the worker of `spec` gets.
fn spec_dirs(spec: &SpawnSpec) -> Vec<PathBuf> {
    let path = spec
        .env
        .iter()
        .rev()
        .find(|(key, _)| key.eq_ignore_ascii_case("PATH"))
        .map(|(_, value)| std::ffi::OsString::from(value))
        .or_else(|| std::env::var_os("PATH"));
    path.as_deref()
        .map(|p| std::env::split_paths(p).collect())
        .unwrap_or_default()
}

/// Puts the folders the worker's resolved shim adds (Gitoodo's launcher: its own Node.js and
/// assistants) in front of the `PATH` the worker gets, as the shim did (#3011). Nothing elsewhere
/// or for a program started as it is.
fn set_shim_path(command: &mut CommandBuilder, spec: &SpawnSpec) {
    if !cfg!(windows) {
        return;
    }
    let Some(found) = gitoodo_core::agent::win_shim::resolve_here(&spec.program, &spec_dirs(spec))
    else {
        return;
    };
    if found.path_prepend.is_empty() {
        return;
    }
    let base = command
        .get_env("PATH")
        .map(std::ffi::OsStr::to_os_string)
        .or_else(|| std::env::var_os("PATH"));
    if let Some(path) =
        gitoodo_core::agent::win_shim::prepended(&found.path_prepend, base.as_deref())
    {
        command.env("PATH", path);
    }
}

/// The program and arguments a start runs on Windows (#3011). `cmd.exe` reads the command line
/// of a `.cmd` shim with its own rules, where a `|` in `--settings` is a pipe: the shim is
/// resolved to the real program and started directly. Claude Code's settings go in a file.
/// A shim of an unknown form runs from a batch file that quotes every argument for `cmd`; an
/// argument that cannot be carried (a prompt among them moves into a file) stops the start with
/// the reason. Elsewhere nothing changes.
fn windows_start(spec: &SpawnSpec, mut args: Vec<String>) -> Result<(String, Vec<String>), String> {
    use gitoodo_core::agent::{command_line, win_shim};
    if !cfg!(windows) {
        return Ok((spec.program.clone(), args));
    }
    let state = gitoodo_core::paths::state_dir().map_err(|e| e.to_string())?;
    let is_claude = Path::new(&spec.program)
        .file_stem()
        .is_some_and(|s| s.eq_ignore_ascii_case("claude"));
    if is_claude
        && let Some(at) = args.iter().position(|a| a == "--settings")
        && let Some(value) = args.get_mut(at + 1)
        && value.trim_start().starts_with('{')
    {
        let file = command_line::store_as(&state.join("settings"), "settings", "json", value)
            .map_err(|e| format!("cannot store the worker settings: {e}"))?;
        *value = file.display().to_string();
    }
    let dirs = spec_dirs(spec);
    if let Some(found) = win_shim::resolve_here(&spec.program, &dirs) {
        let mut all = found.args;
        all.extend(args);
        return Ok((found.program.display().to_string(), all));
    }
    let ext = command_line::start_extension(
        &spec.program,
        &dirs,
        std::env::var("PATHEXT").ok().as_deref(),
    );
    if !matches!(ext.as_deref(), Some("cmd" | "bat")) {
        return Ok((spec.program.clone(), args));
    }
    let named = Path::new(&spec.program);
    let shim = if named.extension().is_some() {
        named.to_path_buf()
    } else if named.components().count() == 1 {
        win_shim::first_on_path(
            &spec.program,
            &dirs,
            std::env::var("PATHEXT").ok().as_deref(),
        )
        .ok_or_else(|| format!("{} was not found", spec.program))?
    } else {
        named.with_extension(ext.as_deref().unwrap_or("cmd"))
    };
    if let Some(at) = command_line::prompt_index(&args)
        && win_shim::unsafe_arg(&args[at]).is_some()
    {
        let file = command_line::store(&state.join("prompts"), &args[at])
            .map_err(|e| format!("cannot store the prompt: {e}"))?;
        args[at] = command_line::pointer(&file);
    }
    let text = win_shim::batch_file(&shim, &args).map_err(|why| {
        format!(
            "cannot start {} through its .cmd shim: {why} that cmd.exe cannot pass on; install the agent as a program (.exe) or use a shim Gitoodo can read",
            shim.display()
        )
    })?;
    let file = command_line::store_as(&state.join("shims"), "shim", "cmd", &text)
        .map_err(|e| format!("cannot write the start file: {e}"))?;
    Ok((
        "cmd.exe".to_owned(),
        vec!["/d".into(), "/c".into(), file.display().to_string()],
    ))
}

/// Prepare the agent's command and the clipboard folder it can read.
fn spawn_command(
    spec: &SpawnSpec,
) -> Result<
    (
        CommandBuilder,
        Option<tempfile::TempPath>,
        crate::paste_file::Images,
    ),
    String,
> {
    let mut args = codex_trust(spec);
    args.extend(antigravity_start(spec));
    args.extend(host_args(spec));
    let mut args = known_flags(spec, args);
    let images = crate::paste_file::Images::for_session(spec.agent, &args)
        .map_err(|error| format!("clipboard image folder: {error}"))?;
    images.launch_args(&mut args);
    let (command, pi_extension) = worker_command(spec, fit_windows_line(spec, args), &images)?;
    Ok((command, pi_extension, images))
}

/// Starts `command` in the terminal; a Linux worker in a scope of its own (#2780).
fn start_program(
    slave: &dyn portable_pty::SlavePty,
    mut command: CommandBuilder,
    spec: &SpawnSpec,
) -> Result<
    (
        Box<dyn portable_pty::Child + Send + Sync>,
        Option<crate::worker_scope::Scope>,
    ),
    String,
> {
    let scope = crate::worker_scope::enter_here(&mut command, &spec.env);
    let child = slave
        .spawn_command(command)
        .map_err(|e| format!("cannot start {}: {e}", spec.program))?;
    Ok((child, scope))
}

impl PtyWorker {
    /// Starts the program in a new pseudo terminal.
    ///
    /// # Errors
    /// No pseudo terminal or the program cannot be started.
    pub fn spawn(spec: &SpawnSpec) -> Result<Self, String> {
        // The pseudo terminal's command falls back to the home folder for a folder that is not
        // there (#1813): a worker there reads and writes outside every repository. It never
        // starts so; on every machine.
        check_cwd(&spec.cwd)?;
        let pair = native_pty_system()
            .openpty(PtySize {
                rows: START_SIZE.1,
                cols: START_SIZE.0,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|e| format!("pty: {e}"))?;
        // A fresh machine's agent would wait at its theme or onboarding screens (#2251); the
        // folder trust below needs Claude Code's config file that this creates.
        gitoodo_core::agent::first_run::prepare(Path::new(&spec.program));
        trust_worktree(spec);
        let (mut command, pi_extension, images) = spawn_command(spec)?;
        command.cwd(&spec.cwd);
        if spec.clean_env {
            command.env_clear();
            for (key, value) in gitoodo_core::agent::worker::worker_env(std::env::vars_os()) {
                command.env(key, value);
            }
        }
        if pi_extension.is_some() {
            // Pi reports its own state via OSC 7501 in an interactive terminal (#1427);
            // through `pi-run` the wrapper reports on its behalf. Either way the variable
            // enables the OSC directly without waiting for a terminal capability query.
            command.env("PI_PROGRAM_STATUS", "1");
            if let Some(ca) = gitoodo_core::agent::pi_rpc::paired_ca() {
                command.env("NODE_EXTRA_CA_CERTS", ca);
            }
        }
        if is_antigravity_program(&spec.program) {
            // Antigravity reports its state as the status sequence (`OSC 7501`) once it knows
            // the terminal reads it; the switch tells it so without its question.
            command.env("AGY_CLI_OSC7501", "on");
        }
        // A full-colour terminal (#869): a dispatcher started by the app or the service manager
        // has no `TERM`, and agents then draw in reduced colours. The spec may override both.
        command.env("TERM", "xterm-256color");
        command.env("COLORTERM", "truecolor");
        // Synchronized output (#928): agents wrap each redraw in `CSI ? 2026 h/l`, so the view
        // shows the finished frame instead of the cursor jumping through it. Claude Code sends
        // the frames only for terminals it recognises (by `TERM_PROGRAM` or an answered mode
        // query, which the host answers now: `terminal_queries`); the switch keeps them on for
        // workers whose host is older than that.
        command.env("TERM_PROGRAM", "gitoodo");
        command.env("CLAUDE_CODE_FORCE_SYNC_OUTPUT", "1");
        // No agent updates itself inside a running worker: Claude Code's own updater replaced
        // its program under the session and then asked for a restart nobody gives ("Update
        // installed · Restart to update" on a worker machine). Agents are updated with the
        // machine, not by a worker.
        command.env(NO_SELF_UPDATE.0, NO_SELF_UPDATE.1);
        // A dispatcher started from an agent's background job would hand its job folder on, and
        // the worker's hooks would take themselves for a job's and stay silent
        // (`hook_payload::JOB_DIR_ENV`).
        command.env_remove(gitoodo_core::agent::hook_payload::JOB_DIR_ENV);
        let reap = set_spec_env(&mut command, spec);
        set_shim_path(&mut command, spec);
        // Text in UTF-8, as in any terminal: without a UTF-8 locale an agent's copy of its
        // selection (`pbcopy` on macOS) reaches the clipboard as mojibake.
        #[cfg(unix)]
        if let Some((key, value)) = gitoodo_core::agent::env::utf8_ctype(|name| {
            command
                .get_env(name)
                .map(|v| v.to_string_lossy().into_owned())
        }) {
            command.env(key, value);
        }
        let (mut child, scope) = start_program(pair.slave.as_ref(), command, spec)?;
        drop(pair.slave);
        let mut reader = pair
            .master
            .try_clone_reader()
            .map_err(|e| format!("pty reader: {e}"))?;
        let writer: Arc<Mutex<Box<dyn std::io::Write + Send>>> = Arc::new(Mutex::new(
            pair.master
                .take_writer()
                .map_err(|e| format!("pty writer: {e}"))?,
        ));
        #[cfg(windows)]
        let mut handshake = Some(Arc::clone(&writer));
        let replies = Arc::clone(&writer);
        let killer = child.clone_killer();
        let pid = child.process_id();
        #[cfg(unix)]
        if let Some(pid) = pid {
            lower_worker_priority(pid);
        }
        let tracker = track(reap, pid);
        let shared = Arc::new(Shared::new());
        let sink = Arc::clone(&shared);
        let mut transcript = spec
            .transcript
            .as_ref()
            .and_then(|(dir, run)| Transcript::create(dir, run).map(|t| (t, run.clone())));
        // Disconnected when the reader ends (Windows: see the wait below).
        #[cfg(windows)]
        let (drain, drained) = std::sync::mpsc::channel::<()>();
        let reading = std::thread::spawn(move || {
            #[cfg(windows)]
            let _drain = drain;
            let mut buf = [0u8; 4096];
            // The agent's questions to its terminal: answered here, kept from the viewers
            // (`terminal_queries`).
            let mut queries = Queries::new();
            while let Ok(n) = reader.read(&mut buf) {
                if n == 0 {
                    break;
                }
                #[cfg(windows)]
                let n = answer_conpty_start(&mut handshake, &mut buf, n);
                if n == 0 {
                    continue;
                }
                if let Some((t, _)) = transcript.as_mut() {
                    t.write(&buf[..n]);
                }
                for part in queries.split(&buf[..n]) {
                    match part {
                        Part::Output(bytes) => sink.emit(&bytes),
                        Part::Query(query) => {
                            let reply = sink.answer(&query);
                            let mut input = lock(&replies);
                            let _ = input.write_all(&reply).and_then(|()| input.flush());
                        }
                    }
                }
            }
            if let Some((t, run_id)) = transcript {
                match t.finish() {
                    Some(path) => tracing::info!(
                        event = "worker.transcript",
                        run_id = %run_id,
                        path = %path.display(),
                        "worker output kept"
                    ),
                    None => tracing::warn!(
                        event = "worker.transcript_failed",
                        run_id = %run_id,
                        "worker output not written out; kept for the next start"
                    ),
                }
            }
        });
        let ended = Arc::clone(&shared);
        std::thread::spawn(move || {
            let code = child.wait().ok().map(|s| s.exit_code());
            drop(pi_extension);
            ended.alive.store(false, Ordering::Release);
            // Before the drain: a left process may hold the terminal open. Before the exit is
            // announced: the host ends with it, and the dispatcher cleans the worktree.
            finish(tracker);
            crate::worker_scope::end_here(scope);
            // Drain what is left before announcing the end. ConPTY keeps its output open until
            // the pseudo console is closed (when the worker is dropped), so on Windows the
            // reader gets a moment to drain, not an end that would never come.
            #[cfg(windows)]
            {
                let _ = drained.recv_timeout(std::time::Duration::from_secs(1));
                drop(reading);
            }
            #[cfg(not(windows))]
            let _ = reading.join();
            ended.exit.send_replace(Some(code));
        });
        Ok(Self {
            shared,
            backend: Backend::Local {
                writer,
                killer: Mutex::new(killer),
                master: Mutex::new(pair.master),
                images,
            },
            pid,
            frozen: Mutex::new(false),
            host: None,
        })
    }

    fn new_shared() -> Arc<Shared> {
        Arc::new(Shared::new())
    }

    /// A worker that ended while no dispatcher watched it (#965): its exit code is all that is
    /// left, and the dispatcher handles its end as usual.
    pub fn ended(code: Option<u32>, host: HostRef) -> Self {
        let shared = Self::new_shared();
        shared.alive.store(false, Ordering::Release);
        shared.exit.send_replace(Some(code));
        Self {
            shared,
            backend: Backend::Ended,
            pid: None,
            frozen: Mutex::new(false),
            host: Some(host),
        }
    }

    /// Starts the worker under a detached host (#965): `gitoodo worker-host` gets the start
    /// command on its standard input, starts the program in its own pseudo terminal and serves it
    /// on a private socket; this process attaches to it like any viewer. The host outlives this
    /// process, so an update of the dispatcher does not end the worker.
    ///
    /// # Errors
    /// The host cannot be started, or it could not start the program.
    pub fn spawn_hosted(spec: &SpawnSpec, hosting: &Hosting) -> Result<Self, String> {
        // Before a host starts: it would refuse the same folder (#1813).
        check_cwd(&spec.cwd)?;
        let Some(exe) = hosting.exe.as_deref() else {
            return Self::spawn(spec);
        };
        Self::launch_host(spec, exe, &hosting.runs_dir, hosting.supervisor)
    }

    /// A Windows satellite supervises its own worker host. The host gives the agent a job
    /// before it starts and ends the job if the satellite service goes away.
    #[cfg(windows)]
    pub fn spawn_satellite(spec: &SpawnSpec) -> Result<Self, String> {
        check_cwd(&spec.cwd)?;
        let exe = std::env::current_exe().map_err(|error| error.to_string())?;
        let state = gitoodo_core::paths::state_dir().map_err(|error| error.to_string())?;
        Self::launch_host(spec, &exe, &state, Some(std::process::id()))
    }

    fn launch_host(
        spec: &SpawnSpec,
        exe: &Path,
        runs_dir: &Path,
        supervisor_pid: Option<u32>,
    ) -> Result<Self, String> {
        let id = handover::new_host_id().ok_or("cannot create a host id")?;
        let socket = handover::host_socket(runs_dir, &id);
        if supervisor_pid.is_none() {
            crate::classifier::create_private_dir(runs_dir)?;
        }
        let host_spec = handover::HostSpec {
            program: spec.program.clone(),
            args: spec.args.clone(),
            cwd: spec.cwd.clone(),
            env: spec.env.clone(),
            clean_env: spec.clean_env,
            agent: spec.agent,
            transcript: spec.transcript.clone(),
            socket: socket.clone(),
            runs_dir: runs_dir.to_path_buf(),
            host_id: id.clone(),
            orphan_secs: handover::ORPHAN_SECS,
            supervisor_pid,
        };
        let (host_pid, ready) = crate::worker_host::launch(exe, &host_spec)?;
        let host = HostRef {
            id,
            socket,
            pid: Some(host_pid),
        };
        Self::attach_host(
            host,
            ready.agent_pid,
            crate::paste_file::gemini_acp(&spec.args)
                || spec.agent == Some(gitoodo_core::agent::AgentKind::Gemini),
        )
    }

    /// Attaches to the host `host` serves its worker on (after [`Self::spawn_hosted`], or a
    /// worker a previous dispatcher started).
    ///
    /// # Errors
    /// No async runtime, or the host does not answer.
    pub fn attach_host(
        host: HostRef,
        agent_pid: Option<u32>,
        gemini: bool,
    ) -> Result<Self, String> {
        let runtime = tokio::runtime::Handle::try_current().map_err(|e| e.to_string())?;
        let stream = {
            let _entered = runtime.enter();
            crate::worker_host::connect_now(&host.socket)
                .map_err(|e| format!("worker host {}: {e}", host.id))?
        };
        let shared = Self::new_shared();
        let (frames, mut queue) = tokio::sync::mpsc::unbounded_channel::<Frame>();
        let (read, mut write) = tokio::io::split(stream);
        runtime.spawn(async move {
            if write_message(&mut write, &handover::HostRequest::Attach)
                .await
                .is_err()
            {
                return;
            }
            while let Some(frame) = queue.recv().await {
                if write_message(&mut write, &frame).await.is_err() {
                    return;
                }
            }
        });
        let sink = Arc::clone(&shared);
        runtime.spawn(async move {
            let mut reader = tokio::io::BufReader::new(read);
            let mut code = None;
            loop {
                match read_message::<Frame, _>(&mut reader, MAX_REPLY).await {
                    Ok(Some(Frame::Output { hex })) => {
                        let Some(bytes) = gitoodo_core::dispatcher_rpc::decode_hex(&hex) else {
                            continue;
                        };
                        sink.emit(&bytes);
                    }
                    // A dispatcher back from a restart or update keeps the worker's silence
                    // (#1058): the hang watchdog's clock does not start over with the attach.
                    Ok(Some(Frame::Silent { ms })) => sink.carry_silence(ms),
                    // The host says its size before the screen it draws at that size.
                    Ok(Some(Frame::Size { cols, rows })) => sink.set_size(cols, rows),
                    Ok(Some(Frame::Exit { code: c })) => {
                        code = c;
                        break;
                    }
                    Ok(Some(_)) => {}
                    // The host is gone without saying how the worker ended.
                    Ok(None) | Err(_) => {
                        sink.lost.store(true, Ordering::Release);
                        break;
                    }
                }
            }
            sink.alive.store(false, Ordering::Release);
            sink.exit.send_replace(Some(code));
        });
        Ok(Self {
            shared,
            backend: Backend::Hosted {
                frames: Mutex::new(frames),
                runtime,
                gemini,
            },
            pid: agent_pid,
            frozen: Mutex::new(false),
            host: Some(host),
        })
    }

    /// Whether the worker's host went away without the worker's exit (#1566): the run is
    /// started again resuming its agent session, not as a worker that ended by itself.
    pub fn host_lost(&self) -> bool {
        self.shared.lost.load(Ordering::Acquire)
    }

    /// The detached host of this worker, if it has one.
    pub const fn host(&self) -> Option<&HostRef> {
        self.host.as_ref()
    }

    /// The process id of the started program; `None` where the system does not say.
    pub const fn pid(&self) -> Option<u32> {
        self.pid
    }

    /// Raw output so far (bounded) and a receiver for everything after it; for reading the
    /// worker's text. A viewer takes [`Self::view`]: the raw tail of a long run holds only the
    /// agent's last partial redraws, not its screen.
    pub fn subscribe(&self) -> (Vec<u8>, broadcast::Receiver<Vec<u8>>) {
        let output = lock(&self.shared.output);
        let rx = self.shared.out.subscribe();
        (output.ring.iter().copied().collect(), rx)
    }

    /// The current screen for a viewer that attaches now, and the output and size changes after
    /// it. After [`Self::show_before`] it carries the earlier screen above the new output.
    pub fn view(&self) -> View {
        let output = lock(&self.shared.output);
        let live = self.shared.chunks.subscribe();
        let screen = output.view.as_ref().unwrap_or(&output.screen);
        View {
            size: screen.size(),
            screen: screen.snapshot(),
            live,
        }
    }

    /// The bytes that draw the worker's own screen with its scrollback, for reading text off
    /// it: never the earlier screen [`Self::show_before`] put above it for viewers.
    pub fn own_screen(&self) -> Vec<u8> {
        lock(&self.shared.output).screen.snapshot()
    }

    /// Shows viewers `earlier` (terminal bytes: the run's last screen before its host was lost,
    /// #1566) above everything this worker printed so far and prints from now on. The worker's
    /// own screen, which the dispatcher reads, stays without it.
    pub fn show_before(&self, earlier: &[u8]) {
        let mut output = lock(&self.shared.output);
        let (cols, rows) = output.screen.size();
        let mut view = Screen::new(cols, rows);
        view.process(earlier);
        let (front, back) = output.ring.as_slices();
        view.process(front);
        view.process(back);
        output.view = Some(view);
    }

    /// The text the worker's terminal shows now, row by row, without escape sequences.
    pub fn screen_text(&self) -> String {
        lock(&self.shared.output).screen.text()
    }

    /// The visible rows of the worker's terminal, one line each ([`Screen::rows_text`]): for
    /// reading a message off the screen line by line, such as the agent's usage-limit notice.
    pub fn screen_rows(&self) -> String {
        lock(&self.shared.output).screen.rows_text()
    }

    /// The agent's latest window title and status sequence, for its live state (#1427).
    pub fn terminal_signals(&self) -> gitoodo_core::agent::live::TerminalSignals {
        lock(&self.shared.output).screen.signals()
    }

    /// Whether the agent takes pastes bracketed (`CSI ? 2004 h`), as its screen shows it now.
    pub fn bracketed_paste(&self) -> bool {
        lock(&self.shared.output).screen.private_mode(2004) == Some(true)
    }

    /// Process liveness, independent of descendants still keeping terminal output open.
    pub fn alive(&self) -> bool {
        self.shared.alive.load(Ordering::Acquire)
    }

    /// Keystrokes for the worker.
    ///
    /// # Errors
    /// The terminal is closed.
    pub fn write_input(&self, bytes: &[u8]) -> std::io::Result<()> {
        match &self.backend {
            Backend::Local { writer, .. } => {
                let mut writer = lock(writer);
                writer.write_all(bytes)?;
                writer.flush()
            }
            Backend::Hosted { frames, .. } => {
                let frames = lock(frames);
                for frame in gitoodo_core::dispatcher_rpc::input_frames(bytes) {
                    frames
                        .send(frame)
                        .map_err(|_| std::io::Error::from(std::io::ErrorKind::BrokenPipe))?;
                }
                Ok(())
            }
            Backend::Ended => Err(std::io::ErrorKind::BrokenPipe.into()),
        }
    }

    /// A clipboard image goes to the process holding the PTY when it owns the attachment folder.
    /// The frame batch stays together when more than one viewer sends a file.
    pub fn paste_image(&self, issue: &str, name: &str, bytes: &[u8]) -> std::io::Result<()> {
        let images = match &self.backend {
            Backend::Local { images, .. } => images,
            Backend::Hosted {
                frames,
                gemini: true,
                ..
            } => {
                let frames = lock(frames);
                let name = crate::paste_file::safe_name(name);
                for frame in gitoodo_core::dispatcher_rpc::file_frames(&name, bytes, false) {
                    frames
                        .send(frame)
                        .map_err(|_| std::io::ErrorKind::BrokenPipe)?;
                }
                crate::typed_line::note(issue, &crate::paste_file::acp_draft_keys(&name));
                return Ok(());
            }
            _ => &crate::paste_file::Images::Paths,
        };
        let keys = images.keep_and_paste(name, bytes, self.bracketed_paste())?;
        if !keys.is_empty() {
            crate::typed_line::note(issue, &keys);
            self.write_input(&keys)?;
        }
        Ok(())
    }

    /// Follows the size of an interactive viewer (the worker gets `SIGWINCH`). Zero sizes are
    /// ignored; the last viewer to resize wins. Every viewer hears of the new size.
    pub fn resize(&self, cols: u16, rows: u16) {
        if cols == 0 || rows == 0 {
            return;
        }
        let master = match &self.backend {
            Backend::Local { master, .. } => master,
            // The host resizes its terminal and reports the size back.
            Backend::Hosted { frames, .. } => {
                let _ = lock(frames).send(Frame::Resize { cols, rows });
                return;
            }
            Backend::Ended => return,
        };
        self.shared.resize_with(cols, rows, || {
            lock(master)
                .resize(PtySize {
                    rows,
                    cols,
                    pixel_width: 0,
                    pixel_height: 0,
                })
                .is_ok()
        });
    }

    /// The terminal size (columns, rows) and a receiver for its changes. Viewers get the size in
    /// stream order as a [`Chunk::Size`] instead; this is for (Unix) tests.
    #[cfg(all(test, unix))]
    pub fn watch_size(&self) -> watch::Receiver<(u16, u16)> {
        self.shared.size.subscribe()
    }

    /// [`mono_ms`] at the last output (or the start). A paused worker is never silent: the
    /// hang policy waits while it is paused.
    pub fn last_output_ms(&self) -> u64 {
        if self.frozen() {
            return mono_ms();
        }
        self.shared.last_output_ms.load(Ordering::Relaxed)
    }

    /// Paused for lack of disk space (#970).
    pub fn frozen(&self) -> bool {
        *lock(&self.frozen)
    }

    /// Taken over while paused for lack of disk space (#965, #970): the previous dispatcher
    /// stopped its processes, so this one counts it as paused and resumes it once the disk has
    /// space again. Sends no signal.
    pub fn assume_frozen(&self) {
        if self.alive() {
            *lock(&self.frozen) = true;
        }
    }

    /// Pauses (`pause`) or resumes the worker's process tree (#970); blocking (it lists the
    /// processes). Returns whether the state changed: a worker that ended stays as it is, a
    /// second pause or resume does nothing. Resuming starts the silence over.
    pub fn set_frozen(&self, pause: bool) -> bool {
        let mut frozen = lock(&self.frozen);
        if *frozen == pause || (pause && !self.alive()) {
            return false;
        }
        if let Some(pid) = self.pid {
            let _ = crate::freeze::set(pid, pause);
        }
        *frozen = pause;
        if !pause {
            self.shared
                .last_output_ms
                .store(mono_ms(), Ordering::Relaxed);
        }
        true
    }

    /// `Some(code)` once the worker ended (`code` is `None` when it is unknown).
    pub fn exited(&self) -> Option<Option<u32>> {
        *self.shared.exit.borrow()
    }

    pub fn watch_exit(&self) -> watch::Receiver<Option<Option<u32>>> {
        self.shared.exit.subscribe()
    }

    /// Ends the worker; a paused one is resumed first, so it can take the signal.
    pub fn kill(&self) {
        let _ = self.set_frozen(false);
        match &self.backend {
            Backend::Local { killer, .. } => {
                let _ = lock(killer).kill();
            }
            Backend::Hosted { runtime, .. } => {
                if let Some(host) = &self.host {
                    let socket = host.socket.clone();
                    runtime.spawn(crate::worker_host::kill(socket));
                }
            }
            Backend::Ended => {}
        }
    }
}

/// Lowers the scheduling priority (`nice +10`) of a worker's process group on Unix so builds and
/// test suites inside workers yield immediately to interactive desktop applications while still
/// saturating idle CPU. Best-effort and non-blocking.
#[cfg(unix)]
fn lower_worker_priority(pid: u32) {
    let id = pid.to_string();
    let _ = std::thread::Builder::new()
        .name("worker-renice".to_owned())
        .spawn(move || {
            let ok = std::process::Command::new("renice")
                .args(["10", "-g", &id])
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .is_ok_and(|s| s.success());
            if !ok {
                let _ = std::process::Command::new("renice")
                    .args(["10", "-p", &id])
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .status();
            }
        });
}

/// Parses `sysctl -n kern.memorystatus_vm_pressure_level` output: `1` = normal, `2` = warning,
/// `4` = critical.
#[cfg(any(target_os = "macos", all(test, unix)))]
fn macos_memory_under_pressure(sysctl_output: &str) -> bool {
    sysctl_output
        .trim()
        .parse::<u32>()
        .is_ok_and(|level| level >= 2)
}

/// Free memory in MB; `u64::MAX` where it cannot be read (the check is then skipped).
pub fn free_memory_mb() -> u64 {
    #[cfg(target_os = "linux")]
    {
        if let Ok(text) = std::fs::read_to_string("/proc/meminfo")
            && let Some(kb) = text
                .lines()
                .find_map(|l| l.strip_prefix("MemAvailable:"))
                .and_then(|v| v.trim().trim_end_matches("kB").trim().parse::<u64>().ok())
        {
            return kb / 1024;
        }
    }
    #[cfg(target_os = "macos")]
    {
        // On macOS, `vm_stat`'s `Pages inactive` includes compressed/swap-backed memory and can
        // report several GB "free" while the system is already swapping heavily and feels sluggish.
        // Respect the kernel's own memory pressure level first: `2` (warning) or `4` (critical)
        // holds new local worker starts until pressure returns to `1` (normal).
        if let Ok(out) = std::process::Command::new("sysctl")
            .args(["-n", "kern.memorystatus_vm_pressure_level"])
            .output()
            && out.status.success()
            && macos_memory_under_pressure(&String::from_utf8_lossy(&out.stdout))
        {
            return 0;
        }
        if let Ok(out) = std::process::Command::new("vm_stat").output() {
            let text = String::from_utf8_lossy(&out.stdout);
            let page: u64 = text
                .split("page size of ")
                .nth(1)
                .and_then(|r| r.split_whitespace().next())
                .and_then(|n| n.parse().ok())
                .unwrap_or(16384);
            let pages = |key: &str| -> u64 {
                text.lines()
                    .find(|l| l.starts_with(key))
                    .and_then(|l| l.split(':').nth(1))
                    .and_then(|v| v.trim().trim_end_matches('.').parse().ok())
                    .unwrap_or(0)
            };
            let free = pages("Pages free") + pages("Pages inactive") + pages("Pages speculative");
            return free * page / (1024 * 1024);
        }
    }
    #[cfg(windows)]
    {
        if let Some(bytes) = gitoodo_pipe_security::available_memory_bytes() {
            return bytes / (1024 * 1024);
        }
    }
    u64::MAX
}

#[cfg(test)]
mod conpty_tests {
    use super::*;

    #[derive(Clone, Default)]
    struct Sent(Arc<Mutex<Vec<u8>>>);

    impl std::io::Write for Sent {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            lock(&self.0).extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    fn handshake(sent: &Sent) -> Option<Arc<Mutex<Box<dyn std::io::Write + Send>>>> {
        Some(Arc::new(Mutex::new(Box::new(sent.clone()))))
    }

    /// The start request is answered once, as a fresh terminal, and kept out of the output;
    /// the same bytes later are the program's own and go through untouched.
    #[test]
    fn the_conpty_start_request_is_answered_once_and_not_shown() {
        let sent = Sent::default();
        let mut once = handshake(&sent);
        let mut buf = [0u8; 64];
        let first = b"\x1b[6nhello";
        buf[..first.len()].copy_from_slice(first);
        let n = answer_conpty_start(&mut once, &mut buf, first.len());
        assert_eq!(&buf[..n], b"hello");
        assert_eq!(lock(&sent.0).as_slice(), b"\x1b[1;1R");
        let n = answer_conpty_start(&mut once, &mut buf, first.len());
        assert_eq!(n, first.len());
        assert_eq!(lock(&sent.0).len(), 6);
        // A start without the request is left as it is.
        let quiet = Sent::default();
        let mut other = handshake(&quiet);
        buf[..5].copy_from_slice(b"plain");
        assert_eq!(answer_conpty_start(&mut other, &mut buf, 5), 5);
        assert!(lock(&quiet.0).is_empty());
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::time::Duration;

    fn hosted_gemini() -> (PtyWorker, tokio::sync::mpsc::UnboundedReceiver<Frame>) {
        let (frames, received) = tokio::sync::mpsc::unbounded_channel();
        let worker = PtyWorker {
            shared: PtyWorker::new_shared(),
            backend: Backend::Hosted {
                frames: Mutex::new(frames),
                runtime: tokio::runtime::Handle::current(),
                gemini: true,
            },
            pid: None,
            frozen: Mutex::new(false),
            host: None,
        };
        (worker, received)
    }

    #[tokio::test]
    async fn clipboard_image_forwarding_uses_a_bounded_filename() {
        let (worker, mut received) = hosted_gemini();
        let issue = "clipboard/o/r#1";
        let name = format!("{}.png", "Screenshot".repeat(12));
        worker.paste_image(issue, &name, b"fixture").unwrap();
        crate::typed_line::clear(issue);
        let Frame::File { name, .. } = received.try_recv().unwrap() else {
            panic!("expected a clipboard file frame");
        };
        assert!(name.len() <= 60, "{name}");
        assert!(name.ends_with(".png"), "{name}");
    }

    #[tokio::test]
    async fn clipboard_image_draft_survives_backspace_until_erased() {
        let (worker, _received) = hosted_gemini();
        let issue = "clipboard/o/r#2";
        let name = "Mein Bild.png";
        let bytes = b"fixture";
        let args = [
            gitoodo_core::agent::worker::ACP_TERMINAL.into(),
            "--experimental-acp".into(),
        ];
        let images = crate::paste_file::Images::for_session(None, &args).unwrap();
        let keys = images.keep_and_paste(name, bytes, false).unwrap();
        worker.paste_image(issue, name, bytes).unwrap();
        let backspaces = vec![0x7f; keys.len() - 1];
        crate::typed_line::note(issue, &backspaces[..1]);
        let after_one = crate::typed_line::pending(issue);
        crate::typed_line::note(issue, &backspaces[1..]);
        let after_all_but_one = crate::typed_line::pending(issue);
        crate::typed_line::note(issue, b"\x7f");
        let after_all = crate::typed_line::pending(issue);
        crate::typed_line::clear(issue);
        assert!(after_one);
        assert!(after_all_but_one);
        assert!(!after_all);
    }

    #[test]
    fn trusts_the_clone_even_when_the_worktree_is_already_trusted() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let clone = root.join("clone");
        let worktree = root.join("worker");
        for args in [
            vec!["init", "clone"],
            vec![
                "-C",
                "clone",
                "-c",
                "user.name=test",
                "-c",
                "user.email=test@example.org",
                "-c",
                "commit.gpgSign=false",
                "commit",
                "--allow-empty",
                "-m",
                "init",
            ],
            vec!["-C", "clone", "worktree", "add", "--detach", "../worker"],
        ] {
            assert!(
                std::process::Command::new("git")
                    .current_dir(&root)
                    .args(args)
                    .output()
                    .unwrap()
                    .status
                    .success()
            );
        }
        let config = root.join(".claude.json");
        std::fs::write(&config, "{}").unwrap();
        gitoodo_core::agent::claude_trust::trust_folder(&config, &worktree).unwrap();
        trust_worker_folders(&config, &worktree);
        let data: serde_json::Value =
            serde_json::from_slice(&std::fs::read(config).unwrap()).unwrap();
        for folder in [&clone, &worktree] {
            assert_eq!(
                data["projects"][folder.to_str().unwrap()]["hasTrustDialogAccepted"],
                true
            );
        }
        assert_eq!(data["projects"].as_object().unwrap().len(), 2);
    }

    fn spec(script: &str) -> SpawnSpec {
        SpawnSpec {
            program: "/bin/sh".into(),
            args: vec!["-c".into(), script.into()],
            cwd: std::env::temp_dir(),
            env: vec![("GITOODO_TEST".into(), "yes".into())],
            clean_env: false,
            agent: None,
            transcript: None,
        }
    }

    async fn collect(worker: &PtyWorker) -> String {
        let (mut bytes, mut rx) = worker.subscribe();
        let mut exit = worker.watch_exit();
        let _ = tokio::time::timeout(Duration::from_secs(10), exit.wait_for(Option::is_some)).await;
        while let Ok(more) = rx.try_recv() {
            bytes.extend(more);
        }
        String::from_utf8_lossy(&bytes).into_owned()
    }

    /// The bug behind a prompt drawn twice in the session view: the viewer heard of a new size
    /// at some point in the output, not where the terminal changed. A viewer now gets the size
    /// change before anything the program draws for the new size.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_viewer_gets_the_new_size_before_the_repaint_for_it() {
        let worker = PtyWorker::spawn(&spec(
            "trap 'echo \"size=$(stty size)\"' WINCH; echo ready; while :; do sleep 0.02; done",
        ))
        .unwrap();
        let mut live = worker.view().live;
        let mut seen = String::new();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        while !seen.contains("ready") && tokio::time::Instant::now() < deadline {
            if let Ok(Ok(Chunk::Output(bytes))) =
                tokio::time::timeout(Duration::from_millis(200), live.recv()).await
            {
                seen.push_str(&String::from_utf8_lossy(&bytes));
            }
        }
        for (cols, rows) in [(70, 12), (90, 20), (61, 15)] {
            worker.resize(cols, rows);
            let mut sized = false;
            let mut text = String::new();
            let want = format!("size={rows} {cols}");
            while !text.contains(&want) && tokio::time::Instant::now() < deadline {
                match tokio::time::timeout(Duration::from_millis(200), live.recv()).await {
                    Ok(Ok(Chunk::Size(c, r))) => {
                        assert_eq!((c, r), (cols, rows));
                        sized = true;
                    }
                    Ok(Ok(Chunk::Output(bytes))) => {
                        text.push_str(&String::from_utf8_lossy(&bytes));
                        assert!(sized || !text.contains(&want), "{text:?}");
                    }
                    _ => {}
                }
            }
            assert!(sized && text.contains(&want), "{text:?}");
            assert_eq!(worker.view().size, (cols, rows));
        }
        worker.kill();
    }

    /// The terminal's resize may wait until its output is read (Windows console): the reader
    /// then needs the output lock, so the resize must not hold it. The size still comes first.
    #[test]
    fn a_resize_reads_output_while_the_terminal_resizes() {
        let shared = Arc::new(Shared::new());
        let mut live = shared.chunks.subscribe();
        let reader = Arc::clone(&shared);
        shared.resize_with(80, 24, || {
            std::thread::spawn(move || reader.emit(b"drawn for 80x24"))
                .join()
                .is_ok()
        });
        assert_eq!(live.try_recv().unwrap(), Chunk::Size(80, 24));
        assert_eq!(
            live.try_recv().unwrap(),
            Chunk::Output(b"drawn for 80x24".to_vec())
        );
    }

    /// A resize the terminal refused puts the old size back, for the screen and the viewers.
    #[test]
    fn a_failed_resize_keeps_the_old_size() {
        let shared = Shared::new();
        let mut live = shared.chunks.subscribe();
        shared.resize_with(80, 24, || false);
        assert_eq!(*shared.size.borrow(), START_SIZE);
        assert_eq!(live.try_recv().unwrap(), Chunk::Size(80, 24));
        assert_eq!(
            live.try_recv().unwrap(),
            Chunk::Size(START_SIZE.0, START_SIZE.1)
        );
        assert_eq!(lock(&shared.output).screen.size(), START_SIZE);
    }

    #[test]
    fn only_a_codex_worker_gets_the_folder_trust_of_its_worktree() {
        let dir = tempfile::tempdir().unwrap();
        let mut codex = spec("");
        codex.program = "/opt/bin/codex".into();
        codex.args = vec!["--dangerously-bypass-approvals-and-sandbox".into()];
        codex.cwd = dir.path().to_path_buf();
        let trust = codex_trust(&codex);
        assert_eq!(trust[0], "-c");
        let real = dir.path().canonicalize().unwrap().display().to_string();
        assert!(
            trust[1].contains(&format!("\"{real}\"={{trust_level=\"trusted\"}}")),
            "{trust:?}"
        );
        codex.args.clear();
        assert!(codex_trust(&codex)[1].contains("untrusted"));
        assert!(codex_trust(&spec("")).is_empty());
    }

    #[test]
    fn antigravity_start_passes_session_settings_matching_the_permission_mode() {
        let dir = tempfile::tempdir().unwrap();
        let hooks = tempfile::tempdir().unwrap();
        let hooks_dir = hooks.path().join("antigravity-hooks");
        let hook_program = "'/bin/gitoodo'";
        let mut agy = spec("");
        agy.program = "/opt/bin/agy".into();
        agy.cwd = dir.path().to_path_buf();
        agy.args = vec![
            "--dangerously-skip-permissions".into(),
            "--mode".into(),
            "accept-edits".into(),
            "-i".into(),
            "task".into(),
        ];
        let start = antigravity_start_with(&agy, Some(&hooks_dir), hook_program, false);
        let add_dir = start.iter().position(|a| a == "--add-dir").unwrap();
        assert_eq!(Path::new(&start[add_dir + 1]), hooks_dir.as_path());
        let hooks_file = hooks_dir.join(".agents").join("hooks.json");
        let hooks_text = std::fs::read_to_string(&hooks_file).unwrap();
        assert!(
            hooks_text.contains("'/bin/gitoodo' hook tool-start"),
            "{hooks_text}"
        );

        let at = start.iter().position(|a| a == "--settings").unwrap();
        let settings: serde_json::Value = serde_json::from_str(&start[at + 1]).unwrap();
        assert_eq!(settings["agentMode"], "accept-edits");
        assert_eq!(settings["toolPermission"], "always-proceed");
        assert_eq!(settings["enableTerminalSandbox"], false);
        assert_eq!(settings["allowNonWorkspaceAccess"], true);
        assert_eq!(settings["artifactReviewPolicy"], "always-proceed");

        agy.args = vec!["--mode".into(), "auto".into(), "--sandbox".into()];
        let guarded = antigravity_start_with(&agy, Some(&hooks_dir), hook_program, false);
        let at = guarded.iter().position(|a| a == "--settings").unwrap();
        let settings: serde_json::Value = serde_json::from_str(&guarded[at + 1]).unwrap();
        assert_eq!(settings["toolPermission"], "proceed-in-sandbox");
        assert_eq!(settings["allowNonWorkspaceAccess"], false);

        let unused = hooks.path().join("unused-hooks");
        agy.args = vec!["--settings".into(), "{}".into()];
        assert!(antigravity_start_with(&agy, Some(&unused), hook_program, false).is_empty());
        assert!(antigravity_start_with(&spec(""), Some(&unused), hook_program, false).is_empty());
        assert!(!unused.exists());
    }

    /// An Antigravity that knows `SessionStart` (1.5.5 on) gets it in a hook file of its own;
    /// an older one keeps the file without it, so both can run on one host.
    #[test]
    fn the_antigravity_hook_file_follows_its_version() {
        let hooks = tempfile::tempdir().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let mut agy = spec("");
        agy.program = "/opt/bin/agy".into();
        agy.cwd = dir.path().to_path_buf();
        agy.args = vec!["-i".into(), "task".into()];
        let read = |folder: &Path| {
            std::fs::read_to_string(folder.join(".agents").join("hooks.json")).unwrap()
        };
        let worker = gitoodo_core::agent::worker::antigravity_takes_session_start;
        assert!(worker(Some("1.5.21\n")));
        assert!(worker(Some("1.5.5")));
        assert!(!worker(Some("1.5.4")));
        assert!(!worker(None));

        let new = hooks
            .path()
            .join(gitoodo_core::agent::worker::antigravity_hooks_dir(true));
        antigravity_start_with(&agy, Some(&new), "'/bin/gitoodo'", true);
        let text = read(&new);
        let parsed: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(
            parsed["gitoodo"]["SessionStart"][0]["command"],
            "'/bin/gitoodo' hook session-start"
        );
        assert_eq!(
            parsed["gitoodo"]["Stop"][0]["command"],
            "'/bin/gitoodo' hook stop"
        );

        let old = hooks
            .path()
            .join(gitoodo_core::agent::worker::antigravity_hooks_dir(false));
        assert_ne!(new, old);
        antigravity_start_with(&agy, Some(&old), "'/bin/gitoodo'", false);
        assert!(!read(&old).contains("SessionStart"));
        // The newer file stays as it was.
        assert_eq!(read(&new), text);
    }

    /// An option Gitoodo adds that the installed Codex does not list in its help is left out, so
    /// an older Codex starts instead of refusing it; one that lists it (or an unreadable help)
    /// keeps it.
    #[cfg(unix)]
    #[test]
    fn options_the_installed_agent_lacks_are_left_out() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().unwrap();
        let fake = |folder: &str, help: &str| {
            let at = dir.path().join(folder);
            std::fs::create_dir_all(&at).unwrap();
            let program = at.join("codex");
            std::fs::write(
                &program,
                format!(
                    "#!/bin/sh\nif [ \"$1\" = --help ]; then printf '%s\\n' '{help}'; else echo 'codex-cli 0.172.0'; fi\n"
                ),
            )
            .unwrap();
            std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
            program
        };
        let args: Vec<String> = [
            "--enable",
            "hooks",
            "--dangerously-bypass-hook-trust",
            "-c",
            "x=1",
            "--",
            "p",
        ]
        .map(str::to_owned)
        .into();
        let start = |program: &Path| {
            let mut codex = spec("");
            codex.program = program.display().to_string();
            known_flags(&codex, args.clone())
        };
        let full = fake(
            "full",
            "Options:\n  -c, --config <key=value>\n      --enable <FEATURE>\n      --dangerously-bypass-hook-trust\n",
        );
        assert_eq!(start(&full), args);
        let older = fake(
            "older",
            "Options:\n  -c, --config <key=value>\n      --enable <FEATURE>\n",
        );
        assert_eq!(start(&older), ["--enable", "hooks", "-c", "x=1", "--", "p"]);
        assert_eq!(start(&dir.path().join("missing").join("codex")), args);
        assert_eq!(known_flags(&spec("echo"), args.clone()), args);
    }

    /// #1441: a host whose Codex knows `PreToolUse` gets the tool-start hook; an older one (or
    /// one whose version cannot be read) starts as before.
    #[cfg(unix)]
    #[test]
    fn the_tool_start_hook_follows_the_hosts_codex_version() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().unwrap();
        let fake = |folder: &str, version: &str| {
            let at = dir.path().join(folder);
            std::fs::create_dir_all(&at).unwrap();
            let program = at.join("codex");
            std::fs::write(&program, format!("#!/bin/sh\necho 'codex-cli {version}'\n")).unwrap();
            std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
            program
        };
        let with_hooks = |program: &Path| {
            let mut codex = spec("");
            codex.program = program.display().to_string();
            codex.args = gitoodo_core::agent::worker::codex_args(
                None,
                "p",
                gitoodo_core::orchestration::config::WorkerPermissions::Unattended,
                None,
                Some("'/bin/gitoodo'"),
                true,
                None,
            );
            host_args(&codex)
        };
        let pre = |args: &[String]| args.iter().any(|a| a.starts_with("hooks.PreToolUse="));
        assert!(pre(&with_hooks(&fake("new", "0.169.0"))));
        assert!(!pre(&with_hooks(&fake("old", "0.116.0"))));
        assert!(!pre(&with_hooks(&dir.path().join("missing").join("codex"))));
    }

    /// A lean Codex worker is completed from the configuration its own environment points to
    /// (`CODEX_HOME` in the worker's environment, also with a clean environment).
    #[test]
    fn a_lean_worker_is_completed_from_the_hosts_own_agent_config() {
        let home = tempfile::tempdir().unwrap();
        std::fs::write(
            home.path().join("config.toml"),
            "[mcp_servers.mail]\ncommand = \"m\"\n[mcp_servers.docs]\ncommand = \"d\"\n",
        )
        .unwrap();
        let mut codex = spec("");
        codex.program = "/opt/bin/codex".into();
        codex.clean_env = true;
        codex.env = vec![("CODEX_HOME".into(), home.path().display().to_string())];
        codex.args = gitoodo_core::agent::lean::codex_args(&["docs".to_owned()]);
        codex.args.extend(["--".to_owned(), "p".to_owned()]);
        let args = host_args(&codex);
        assert!(
            args.contains(&"mcp_servers.mail.enabled=false".to_owned()),
            "{args:?}"
        );
        assert!(!args.iter().any(|a| a.contains("mcp_servers.docs")));
        assert!(!args.iter().any(|a| a.starts_with("gitoodo_worker_mcp")));
        assert_eq!(args[args.len() - 2..], ["--", "p"]);
        // Anything else starts as given.
        assert_eq!(host_args(&spec("echo")), spec("echo").args);
    }

    /// A worker the main host sent to a satellite calls the satellite's own `gitoodo` in its
    /// hooks and status line, never the main host's path.
    #[test]
    fn hooks_of_a_sent_worker_call_this_hosts_own_program() {
        use gitoodo_core::agent::hook_cli::{OWN_CLI, own_program};
        let mut claude = spec("");
        claude.program = "claude".into();
        let settings = serde_json::json!({
            "statusLine": {"type": "command", "command": format!("{OWN_CLI} hook status-line")},
        });
        claude.args = vec![
            "--settings".into(),
            settings.to_string(),
            "work on it".into(),
        ];
        let args = host_args(&claude);
        let parsed: serde_json::Value = serde_json::from_str(&args[1]).unwrap();
        assert_eq!(
            parsed["statusLine"]["command"],
            format!("{} hook status-line", own_program())
        );
        let exe = std::env::current_exe().unwrap().display().to_string();
        assert!(args[1].contains(&exe.replace('\\', "\\\\")), "{args:?}");
        assert!(!args.iter().any(|a| a.contains(OWN_CLI)));
    }

    /// #1813: a worktree removed before a restart left the worker in the home folder, where
    /// `portable_pty` falls back to for a missing folder. The start now fails instead, with the
    /// reason the dispatcher reads as the issue's own fault, and the program never runs.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_missing_folder_stops_the_start_and_never_falls_back_to_home() {
        let dir = tempfile::tempdir().unwrap();
        let mark = dir.path().join("ran");
        let gone = dir.path().join("worktrees/app/1110");
        let mut missing = spec(&format!("pwd > '{}'", mark.display()));
        missing.cwd.clone_from(&gone);
        let err = PtyWorker::spawn(&missing).err().expect("refused");
        assert!(err.contains("1110"), "{err}");
        assert!(
            gitoodo_core::orchestration::dispatch::fault::issue_level(&err),
            "{err}"
        );
        let hosting = Hosting {
            supervisor: None,
            exe: Some(std::env::current_exe().unwrap()),
            runs_dir: dir.path().join("runs"),
        };
        assert!(PtyWorker::spawn_hosted(&missing, &hosting).is_err());
        // A file is no folder either, and an empty path is none.
        let file = dir.path().join("file");
        std::fs::write(&file, "x").unwrap();
        missing.cwd = file;
        assert!(PtyWorker::spawn(&missing).is_err());
        missing.cwd = PathBuf::new();
        assert!(PtyWorker::spawn(&missing).is_err());
        assert!(!dir.path().join("runs").exists());
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert!(!mark.exists(), "the program ran");
        // The worker's own folder still starts it there.
        std::fs::create_dir_all(&gone).unwrap();
        missing.cwd.clone_from(&gone);
        let worker = PtyWorker::spawn(&missing).unwrap();
        collect(&worker).await;
        let pwd = std::fs::read_to_string(&mark).unwrap();
        assert_eq!(
            std::fs::canonicalize(pwd.trim()).unwrap(),
            std::fs::canonicalize(&gone).unwrap()
        );
    }

    #[tokio::test]
    async fn output_env_and_exit_code_reach_the_host() {
        let worker = PtyWorker::spawn(&spec("echo hello-$GITOODO_TEST; exit 3")).unwrap();
        let text = collect(&worker).await;
        assert!(text.contains("hello-yes"), "{text:?}");
        assert_eq!(worker.exited(), Some(Some(3)));
        // A late client still gets the buffered output.
        assert!(String::from_utf8_lossy(&worker.subscribe().0).contains("hello-yes"));
    }

    #[tokio::test]
    async fn a_clean_environment_drops_everything_outside_the_allowlist() {
        // Cargo sets CARGO_MANIFEST_DIR for tests; it stands in for an API key here.
        let script = "echo manifest=[$CARGO_MANIFEST_DIR] key=[$ANTHROPIC_API_KEY$OPENAI_API_KEY$GEMINI_API_KEY$GOOGLE_API_KEY] issue=[$GITOODO_TEST]; exit 4";
        let inherited = PtyWorker::spawn(&spec(script)).unwrap();
        let text = collect(&inherited).await;
        assert!(!text.contains("manifest=[]"), "{text:?}");
        let mut clean = spec(script);
        clean.clean_env = true;
        let worker = PtyWorker::spawn(&clean).unwrap();
        let text = collect(&worker).await;
        assert!(text.contains("manifest=[] key=[] issue=[yes]"), "{text:?}");
        // The terminal the view emulates, also in a clean environment (#869, #928).
        let mut terminal = spec(
            "echo term=[$TERM/$COLORTERM/$TERM_PROGRAM/$CLAUDE_CODE_FORCE_SYNC_OUTPUT/$DISABLE_AUTOUPDATER]",
        );
        terminal.clean_env = true;
        let text = collect(&PtyWorker::spawn(&terminal).unwrap()).await;
        // No agent updates itself inside a worker either.
        assert!(
            text.contains("term=[xterm-256color/truecolor/gitoodo/1/1]"),
            "{text:?}"
        );
        assert_eq!(worker.exited(), Some(Some(4)));
    }

    /// The bug behind slow starts and plain colours: a worker without a focused viewer got no
    /// answer to its questions to the terminal. The host answers them itself (the cursor where
    /// the program drew up to the question), at once, and viewers never see the questions, so
    /// no viewer answers them a second time.
    #[cfg(unix)]
    #[tokio::test]
    async fn the_host_answers_the_programs_terminal_questions_and_keeps_them_from_viewers() {
        // Raw input without echo; each answer is read up to its last byte and shown with ESC
        // as `E`, so the answers themselves draw nothing.
        let script = r#"stty raw -echo
ask() { printf "$1"; r=$(dd bs=1 count="$2" 2>/dev/null | tr '\033\007' 'EB'); printf '<%s>' "$r"; }
printf '\033[3;5Habc'
ask '\033[6n' 6
ask '\033[c' 7
ask '\033]11;?\007' 24
stty sane; printf '\r\n'"#;
        let worker = PtyWorker::spawn(&spec(script)).unwrap();
        let text = collect(&worker).await;
        assert!(text.contains("abc<E[3;8R><E[?1;2c>"), "{text:?}");
        assert!(text.contains("<E]11;rgb:0808/0808/0808B>"), "{text:?}");
        for question in ["\x1b[c", "\x1b[6n", "\x1b]11;?"] {
            assert!(
                !text.contains(question),
                "{question:?} reached the viewers: {text:?}"
            );
        }
    }

    /// The bug behind pasted mojibake: an app started without `LANG` gave its agents no UTF-8
    /// locale, and an agent's copy of its selection (`pbcopy`) stored `─` as `‚îÄ`. Workers now
    /// always run with a UTF-8 character type; a UTF-8 locale of the user's stays as it is.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_worker_always_gets_a_utf8_character_type() {
        let mut bare = spec("echo charmap=[$(locale charmap)] ctype=[$LC_CTYPE]");
        bare.clean_env = true;
        bare.env = vec![
            ("LANG".into(), String::new()),
            ("LC_ALL".into(), String::new()),
            ("LC_CTYPE".into(), String::new()),
        ];
        let text = collect(&PtyWorker::spawn(&bare).unwrap()).await;
        assert!(text.contains("charmap=[UTF-8]"), "{text:?}");
        // A UTF-8 locale every system has: glibc's `C.UTF-8` (a bare container lacks
        // `en_US.UTF-8`, whose charmap is then ASCII), macOS's own `en_US.UTF-8`.
        let own_locale = if cfg!(target_os = "macos") {
            "en_US.UTF-8"
        } else {
            "C.UTF-8"
        };
        let mut own = bare.clone();
        own.env = vec![
            ("LANG".into(), own_locale.into()),
            ("LC_ALL".into(), String::new()),
            ("LC_CTYPE".into(), String::new()),
        ];
        let text = collect(&PtyWorker::spawn(&own).unwrap()).await;
        assert!(text.contains("charmap=[UTF-8] ctype=[]"), "{text:?}");
    }

    #[tokio::test]
    async fn input_reaches_the_worker_and_kill_ends_it() {
        let worker = PtyWorker::spawn(&spec("read line; echo got:$line; sleep 30")).unwrap();
        let (_, mut rx) = worker.subscribe();
        worker.write_input(b"ping\n").unwrap();
        let mut seen = String::new();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        while !seen.contains("got:ping") && tokio::time::Instant::now() < deadline {
            if let Ok(Ok(chunk)) = tokio::time::timeout(Duration::from_millis(200), rx.recv()).await
            {
                seen.push_str(&String::from_utf8_lossy(&chunk));
            }
        }
        assert!(seen.contains("got:ping"), "{seen:?}");
        worker.kill();
        let mut exit = worker.watch_exit();
        tokio::time::timeout(Duration::from_secs(10), exit.wait_for(Option::is_some))
            .await
            .unwrap()
            .unwrap();
    }

    #[tokio::test]
    async fn resize_reaches_the_worker() {
        let worker = PtyWorker::spawn(&spec("read line; stty size")).unwrap();
        let size = worker.watch_size();
        assert_eq!(*size.borrow(), START_SIZE);
        worker.resize(100, 30);
        worker.resize(0, 0);
        assert_eq!(*size.borrow(), (100, 30));
        worker.write_input(b"go\n").unwrap();
        let text = collect(&worker).await;
        assert!(text.contains("30 100"), "{text:?}");
    }

    /// #749: the output of a run is kept as its transcript once the worker ended.
    #[tokio::test]
    async fn a_run_leaves_its_transcript() {
        let log = tempfile::tempdir().unwrap();
        let mut with =
            spec("printf '\\033[1mbold\\033[0m line\\r\\n'; echo token=abcdefghijklmnop; exit 2");
        with.transcript = Some((log.path().to_path_buf(), "r-7k2m9q4xzt".into()));
        let worker = PtyWorker::spawn(&with).unwrap();
        let mut exit = worker.watch_exit();
        tokio::time::timeout(Duration::from_secs(10), exit.wait_for(Option::is_some))
            .await
            .unwrap()
            .unwrap();
        let found = gitoodo_core::logging::transcript::find(log.path(), "r-7k2m9q4xzt");
        assert_eq!(found.len(), 1, "{found:?}");
        let text = gitoodo_core::logging::transcript::read(&found[0], u64::MAX).unwrap();
        assert!(text.contains("bold line\n"), "{text}");
        assert!(!text.contains("abcdefghijklmnop"), "{text}");
    }

    /// #1566: a run started again after its host was lost shows its viewers the last screen
    /// from its transcript, a quiet note and the new output; the screen the dispatcher reads
    /// (prompts, limit notices) has only the new output, so an old notice never counts again.
    #[tokio::test]
    async fn a_run_started_again_after_a_lost_host_shows_its_last_screen_to_viewers_only() {
        let log = tempfile::tempdir().unwrap();
        let mut first = spec("echo '> Fix the preview'; echo 'You have hit your limit'; exit 1");
        first.transcript = Some((log.path().to_path_buf(), "r-9k2m9q4xzt".into()));
        let worker = PtyWorker::spawn(&first).unwrap();
        let mut exit = worker.watch_exit();
        tokio::time::timeout(Duration::from_secs(10), exit.wait_for(Option::is_some))
            .await
            .unwrap()
            .unwrap();
        let earlier = gitoodo_core::logging::transcript::last_lines(
            log.path(),
            "r-9k2m9q4xzt",
            crate::screen::HISTORY_LINES,
        );
        assert_eq!(
            earlier.as_deref(),
            Some("> Fix the preview\nYou have hit your limit")
        );
        let shown = crate::screen::earlier_screen(earlier.as_deref(), "Sitzung fortgesetzt");
        let again = PtyWorker::spawn(&spec("echo resumed-here; sleep 5")).unwrap();
        again.show_before(&shown);
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while !again.screen_text().contains("resumed-here") && std::time::Instant::now() < deadline
        {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let view = again.view();
        let mut viewer = crate::screen::Screen::new(view.size.0, view.size.1);
        viewer.process(&view.screen);
        let text = viewer.rows_text();
        let at = |needle: &str| {
            text.find(needle)
                .unwrap_or_else(|| panic!("{needle}: {text}"))
        };
        assert!(at("> Fix the preview") < at("Sitzung fortgesetzt"));
        assert!(at("Sitzung fortgesetzt") < at("resumed-here"));
        assert!(!again.screen_rows().contains("hit your limit"));
        assert!(!again.screen_rows().contains("Sitzung fortgesetzt"));
        assert!(!gitoodo_core::stall::plain_text(&again.own_screen()).contains("Fix the preview"));
        again.kill();
    }

    #[test]
    fn the_ring_is_bounded() {
        let worker =
            PtyWorker::spawn(&spec("head -c 600000 /dev/zero | tr '\\0' x; sleep 1")).unwrap();
        std::thread::sleep(Duration::from_millis(1500));
        assert!(worker.subscribe().0.len() <= RING_BYTES);
    }

    #[test]
    fn macos_memory_pressure_detects_warning_and_critical_levels() {
        assert!(!macos_memory_under_pressure("1\n"));
        assert!(macos_memory_under_pressure("2\n"));
        assert!(macos_memory_under_pressure("4\n"));
        assert!(!macos_memory_under_pressure(""));
        assert!(!macos_memory_under_pressure("unknown"));
    }

    #[test]
    fn pi_extension_placeholder_is_replaced_behind_the_progress_wrapper() {
        use gitoodo_core::agent::worker::{PI_WORKER_EXTENSION, pi_args, pi_run_args};
        let wrapped = pi_run_args("/opt/pi", &pi_args(None, "task", true));
        let spawn = SpawnSpec {
            program: "/usr/local/bin/gitoodo".into(),
            args: wrapped.clone(),
            cwd: std::env::temp_dir(),
            env: Vec::new(),
            clean_env: false,
            agent: None,
            transcript: None,
        };
        let (command, extension) =
            worker_command(&spawn, wrapped, &crate::paste_file::Images::Paths).unwrap();
        let ext_path = extension.expect("extension tempfile must be created for wrapped Pi");
        assert!(ext_path.exists());
        let argv: Vec<String> = command
            .get_argv()
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(argv[4], "--extension");
        assert_ne!(argv[5], PI_WORKER_EXTENSION);
        assert_eq!(argv[5], ext_path.to_string_lossy());
    }
}
