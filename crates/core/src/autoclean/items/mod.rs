//! The items: each plans its steps (what, where, under which owners), and [`execute`] carries a
//! step out after checking the guards once more right before it acts.

pub(crate) mod build;
mod misc;
mod programs;
mod tools;
mod xcode;

pub use build::trees;

use super::remove::{self, Scope};
use super::size::{self, Budget, Meter};
use super::system::{self, Cmd, Proc, Ran, System};
use super::{Action, Context, Item, Mode, Outcome, Reason, Step, guard};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// A program and the folder it works in.
type WorkingDir = (String, PathBuf);

/// The steps of `item` now; `Err`: the item is skipped as a whole, with the reason.
///
/// # Errors
/// Why the item does not run (tool missing, root refused, owner running, unsupported here …).
pub fn plan(item: Item, ctx: &Context<'_>, reason: Reason) -> Result<Vec<Step>, String> {
    match item {
        Item::NpmCache => tools::npm(ctx),
        Item::UvCache => tools::uv(ctx),
        Item::PnpmStore => tools::pnpm(ctx),
        Item::DockerBuildCache => tools::docker(ctx),
        Item::Gradle => tools::gradle(ctx, reason),
        Item::Nuget => tools::nuget(ctx, reason),
        Item::BrewDownloads => tools::brew(ctx, reason),
        Item::CocoaPods => tools::cocoapods(ctx, reason),
        Item::GoCache => tools::go(ctx),
        Item::PlaywrightBrowsers => tools::playwright(ctx, reason),
        Item::RunTemp => misc::run_temp(ctx),
        Item::RustTarget => build::rust(ctx, reason),
        Item::NodeModules => build::node_modules(ctx, reason),
        Item::FrameworkCaches => build::framework(ctx, reason),
        Item::SwiftBuild => build::swift(ctx, reason),
        Item::XcodeDerived => xcode::derived(ctx, reason),
        Item::Simulators => xcode::simulators(ctx),
        Item::DartAnalysis => misc::dart(ctx, reason),
        Item::AgentCliVersions => misc::agent_cli(ctx, reason),
        Item::CodeSignClones => misc::code_sign_clones(ctx),
        Item::TempLeftovers => misc::temp(ctx, reason),
        Item::CrashLogs => misc::crash_logs(ctx),
        Item::ElectronCaches => programs::electron(ctx, reason),
        Item::ProgramCaches => programs::caches(ctx, reason),
        Item::NpxCache => misc::npx(ctx, reason),
        Item::AgentPackages => misc::agent_packages(ctx, reason),
    }
}

/// Seconds a snapshot of the process table or the open files stays fresh.
const FRESH: Duration = Duration::from_secs(10);

/// Programs that write build output ([`Step::builds_in`], and the build output of Gitoodo's own
/// worktrees, `hygiene::priority`, #1418); a name ending in `-` is a prefix (build scripts are
/// `build-script-<name>`). An editor's language server that idles in a tree is none: it writes
/// only through `cargo`, which holds the build lock, and the files it loads are open (G4).
/// JavaScript tools run as `node`, which the agents themselves are too: they count through the
/// worker's own wait for background work instead.
pub const BUILDERS: &[&str] = &[
    "cargo",
    "rustc",
    "rustdoc",
    "clippy-driver",
    "cargo-clippy",
    "build-script-",
    "xcodebuild",
    "swift-build",
    "swift-frontend",
    "go",
    "make",
    "ninja",
    "cmake",
    "msbuild",
];

/// Whether `program` (a command line's first word or a process name) is one of [`BUILDERS`].
fn is_builder(program: &str) -> bool {
    let name = exe_of(program);
    let name = name.strip_suffix(".exe").unwrap_or(&name);
    BUILDERS.iter().any(|b| {
        b.strip_suffix('-').map_or_else(
            || name.eq_ignore_ascii_case(b),
            |prefix| name.starts_with(prefix) && name.len() > prefix.len(),
        )
    })
}

/// The process table and the open files, asked once and reused for a few seconds.
pub struct Guards<'a> {
    sys: &'a dyn System,
    procs: Option<(Instant, Option<Vec<Proc>>)>,
    open: Option<(Instant, Option<Vec<PathBuf>>)>,
    cwds: Option<(Instant, Option<Vec<WorkingDir>>)>,
}

impl<'a> Guards<'a> {
    #[must_use]
    pub fn new(sys: &'a dyn System) -> Self {
        Self {
            sys,
            procs: None,
            open: None,
            cwds: None,
        }
    }

    /// Drops the snapshots: processes were ended since they were taken.
    pub fn forget(&mut self) {
        self.procs = None;
        self.open = None;
        self.cwds = None;
    }

    fn cwds(&mut self) -> Option<&[(String, PathBuf)]> {
        if self
            .cwds
            .as_ref()
            .is_none_or(|(at, _)| at.elapsed() > FRESH)
        {
            self.cwds = Some((Instant::now(), self.sys.working_dirs()));
        }
        self.cwds.as_ref().and_then(|(_, p)| p.as_deref())
    }

    /// No build tool works in `trees`: none names one in its command line, none has its working
    /// folder inside one (#1447). On Windows working folders are not asked here: the rename
    /// probe of the folder and cargo's lock answer.
    ///
    /// # Errors
    /// The reason to skip.
    pub fn builders(&mut self, trees: &[PathBuf]) -> Result<(), String> {
        if trees.is_empty() {
            return Ok(());
        }
        let procs = self.procs().ok_or("process-table-unknown")?;
        let me = std::process::id();
        if let Some(p) = procs.iter().filter(|p| p.pid != me).find(|p| {
            is_builder(p.command.split_whitespace().next().unwrap_or_default())
                && trees.iter().any(|t| {
                    system::naming(std::slice::from_ref(*p), t).is_some()
                        && !names_only_inner(&p.command, t)
                })
        }) {
            return Err(format!("build-running:{}", exe_of(&p.command)));
        }
        if cfg!(windows) {
            return Ok(());
        }
        let cwds = self.cwds().ok_or("working-folders-unknown")?;
        if let Some((name, _)) = cwds
            .iter()
            .find(|(name, cwd)| is_builder(name) && trees.iter().any(|t| belongs(cwd, t)))
        {
            return Err(format!("build-running:{name}"));
        }
        Ok(())
    }

    fn procs(&mut self) -> Option<&[Proc]> {
        if self
            .procs
            .as_ref()
            .is_none_or(|(at, _)| at.elapsed() > FRESH)
        {
            self.procs = Some((Instant::now(), self.sys.processes()));
        }
        self.procs.as_ref().and_then(|(_, p)| p.as_deref())
    }

    fn open(&mut self) -> Option<&[PathBuf]> {
        if self
            .open
            .as_ref()
            .is_none_or(|(at, _)| at.elapsed() > FRESH)
        {
            self.open = Some((Instant::now(), self.sys.open_paths()));
        }
        self.open.as_ref().and_then(|(_, p)| p.as_deref())
    }

    /// G3 and G4 for `step`: none of its owners runs, no process names or holds anything in its
    /// quiet folders. Unknown answers skip.
    ///
    /// # Errors
    /// The reason to skip.
    pub fn check(
        &mut self,
        owners: &[system::Owner],
        quiet: &[PathBuf],
        mode: Mode,
    ) -> Result<(), String> {
        let procs = self.procs().ok_or("process-table-unknown")?;
        if let Some(p) = system::running(procs, owners) {
            return Err(format!("owner-running:{}", exe_of(&p.command)));
        }
        if let Some(p) = quiet.iter().find_map(|q| system::naming(procs, q)) {
            return Err(format!("in-use-by:{}", exe_of(&p.command)));
        }
        if quiet.is_empty() {
            return Ok(());
        }
        if cfg!(windows) {
            // No listing of open files: rename each folder away and back (only when acting; a
            // plan changes nothing).
            if mode == Mode::Real {
                for q in quiet.iter().filter(|q| q.is_dir()) {
                    match system::held_by_rename(q) {
                        Some(false) => {}
                        Some(true) => return Err("open-files".into()),
                        None => return Err("open-files-unknown".into()),
                    }
                }
            }
            return Ok(());
        }
        let open = self.open().ok_or("open-files-unknown")?;
        if quiet.iter().any(|q| system::open_inside(open, q).is_some()) {
            return Err("open-files".into());
        }
        Ok(())
    }

    /// What uses `path` right now: a program naming it or working in it, or files open inside
    /// (an unknown answer counts as use); `None`: nothing.
    pub fn uses(&mut self, path: &Path) -> Option<String> {
        self.check(&[], &[path.to_path_buf()], Mode::Plan).err()
    }

    /// [`Self::uses`] right before `path` goes: on Windows, which lists no open files, the folder
    /// is also renamed away and back, so a program holding a file inside keeps it (#1682).
    pub fn uses_now(&mut self, path: &Path) -> Option<String> {
        self.check(&[], &[path.to_path_buf()], Mode::Real).err()
    }

    /// Whether a running program names `word` (a session id) in its command line; unknown
    /// counts as named.
    pub fn names(&mut self, word: &str) -> bool {
        let me = std::process::id();
        self.procs().is_none_or(|procs| {
            procs
                .iter()
                .any(|p| p.pid != me && p.command.contains(word))
        })
    }

    /// The working folder of every program with its name; `None`: unknown.
    pub fn working_dirs(&mut self) -> Option<Vec<(String, PathBuf)>> {
        self.cwds().map(<[_]>::to_vec)
    }

    /// Windows runtime checks need a fresh snapshot at each deletion.
    pub(crate) fn working_dirs_for(&mut self, names: &[&str]) -> Option<Vec<WorkingDir>> {
        if cfg!(windows) {
            return self.sys.working_dirs_for(names);
        }
        self.working_dirs()
    }

    /// Whether `path` is open right now (`None`: unknown).
    fn is_open(&mut self, path: &Path) -> Option<bool> {
        if cfg!(windows) {
            return Some(false);
        }
        Some(self.open()?.iter().any(|p| p == path))
    }
}

fn exe_of(command: &str) -> String {
    let first = command.split_whitespace().next().unwrap_or_default();
    first.rsplit(['/', '\\']).next().unwrap_or(first).to_owned()
}

/// Carries `step` out (or, in plan mode, checks it and says what it would free).
pub fn execute(step: &Step, ctx: &Context<'_>, mode: Mode, guards: &mut Guards<'_>) -> Outcome {
    if let Action::Keep { reason } = &step.action {
        return Outcome::Skipped {
            reason: reason.clone(),
        };
    }
    if step.item == Item::RunTemp && mode == Mode::Real {
        // A run folder goes only after the processes working in it ended (#2995).
        let run = step
            .target
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        if !super::run_end::end_users(&step.target, &run).is_empty() {
            guards.forget();
        }
    }
    if let Err(reason) = guards.check(&step.owners, &step.quiet, mode) {
        return Outcome::Skipped { reason };
    }
    if let Err(reason) = guards.builders(&step.builds_in) {
        return Outcome::Skipped { reason };
    }
    let _locks = match take_locks(&step.locks) {
        Ok(l) => l,
        Err(reason) => return Outcome::Skipped { reason },
    };
    let cancel = ctx.cancel.until(Instant::now() + step.item.timeout());
    match &step.action {
        Action::Remove { scope } => remove_step(step, scope, ctx, mode, &cancel),
        Action::Tool {
            cmd,
            measure,
            in_vm,
        } => tool_step(step, cmd, measure, *in_vm, ctx, mode),
        Action::Prune { scope, older_than } => {
            prune_step(step, scope, *older_than, ctx, mode, &cancel, guards)
        }
        Action::Keep { reason } => Outcome::Skipped {
            reason: reason.clone(),
        },
    }
}

/// A lock this pass holds; released explicitly when dropped. Closing the file alone is not
/// enough: a child another thread starts at that moment shares the open file until it runs its
/// program and would keep the lock, so the next check would see a build that is none.
struct Held(std::fs::File);

impl Drop for Held {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

/// Takes every lock without waiting (G3: cargo holds `.cargo-lock` while it builds) and keeps
/// them for the step.
fn take_locks(paths: &[PathBuf]) -> Result<Vec<Held>, String> {
    let mut held = Vec::new();
    for path in paths {
        let file = match std::fs::File::open(path) {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(_) => return Err("lock-unknown".into()),
        };
        match file.try_lock() {
            Ok(()) => held.push(Held(file)),
            Err(std::fs::TryLockError::WouldBlock) => return Err("build-lock-held".into()),
            Err(std::fs::TryLockError::Error(_)) => return Err("lock-unknown".into()),
        }
    }
    Ok(held)
}

fn remove_step(
    step: &Step,
    scope: &Path,
    ctx: &Context<'_>,
    mode: Mode,
    cancel: &super::Cancel,
) -> Outcome {
    let Ok(scope) = Scope::new(scope) else {
        return Outcome::Skipped {
            reason: "scope-unverified".into(),
        };
    };
    let rules = ctx.rules();
    let binding = match remove::bind(&scope, &rules, &step.target) {
        Ok(b) => b,
        Err(r) => {
            return Outcome::Skipped {
                reason: r.code().into(),
            };
        }
    };
    if mode == Mode::Plan {
        return Outcome::WouldFree {
            bytes: step.estimate,
        };
    }
    if step.item == Item::RunTemp {
        // Gitoodo's own run folder: everything in it goes, clones agents made there included.
        let before = measured(std::slice::from_ref(&step.target), &ctx.home);
        if remove::bind(&scope, &rules, &step.target) != Ok(binding) {
            return Outcome::Skipped {
                reason: "identity-changed".into(),
            };
        }
        let _ = std::fs::remove_dir_all(&step.target);
        let after = measured(std::slice::from_ref(&step.target), &ctx.home);
        return Outcome::Freed {
            bytes: before.unwrap_or(0).saturating_sub(after.unwrap_or(0)),
        };
    }
    match remove::remove(&scope, &rules, &step.target, binding, cancel) {
        Ok(done) => {
            if !done.complete {
                tracing::info!(
                    event = "autoclean.partial",
                    item = step.item.code(),
                    target = %step.target.display(),
                    cancelled = done.cancelled,
                    failures = ?done.failures,
                    "removed in part"
                );
            }
            Outcome::Freed { bytes: done.bytes }
        }
        Err(r) => Outcome::Skipped {
            reason: r.code().into(),
        },
    }
}

/// Private bytes of `paths` together (each inode once); `None` when a walk did not finish.
fn measured(paths: &[PathBuf], home: &Path) -> Option<u64> {
    let mut meter = Meter::new(home);
    let mut total = 0_u64;
    for p in paths {
        let s = meter.measure(p, Budget::new(Duration::from_secs(120), 5_000_000));
        if !s.complete {
            return None;
        }
        total += s.bytes;
    }
    Some(total)
}

fn tool_step(
    step: &Step,
    cmd: &Cmd,
    measure: &[PathBuf],
    in_vm: bool,
    ctx: &Context<'_>,
    mode: Mode,
) -> Outcome {
    if mode == Mode::Plan {
        return Outcome::WouldFree {
            bytes: step.estimate,
        };
    }
    let before = measured(measure, &ctx.home);
    let mut cmd = cmd.clone();
    cmd.timeout = cmd.timeout.min(step.item.timeout());
    match ctx.sys.run(&cmd) {
        Ran::Exited { code: 0, .. } => {}
        // G9: a failed tool command is never followed by a removal of our own.
        Ran::Exited { code, .. } => {
            return Outcome::Failed {
                error: format!("{} exited with {code}", cmd.line()),
            };
        }
        Ran::TimedOut => {
            return Outcome::Failed {
                error: format!("{} timed out", cmd.line()),
            };
        }
        Ran::Failed(e) => {
            return Outcome::Failed {
                error: format!("{} did not start: {e}", cmd.line()),
            };
        }
    }
    if in_vm {
        // The space stays inside the disk image; the host gains nothing to count (G9).
        return Outcome::Freed { bytes: 0 };
    }
    let after = measured(measure, &ctx.home);
    let bytes = match (before, after) {
        (Some(b), Some(a)) => b.saturating_sub(a),
        _ => 0,
    };
    Outcome::Freed { bytes }
}

/// The files below `root` untouched for `older_than` seconds (links not followed), with their
/// private bytes, within a budget.
fn old_files(root: &Path, older_than: i64, ctx: &Context<'_>) -> Vec<(PathBuf, u64)> {
    let budget = Budget::new(Duration::from_secs(60), 2_000_000);
    let mut out = Vec::new();
    let mut seen = 0_u64;
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(list) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in list.flatten() {
            seen += 1;
            if seen > budget.entries || Instant::now() > budget.until {
                return out;
            }
            let path = entry.path();
            let Ok(meta) = std::fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.is_dir() {
                stack.push(path);
            } else if meta.is_file()
                && !size::dataless(&meta)
                && size::modified(&path).is_some_and(|t| ctx.now - t >= older_than)
            {
                let bytes = size::file_bytes(&path, &meta);
                out.push((path, bytes));
            }
        }
    }
    out
}

/// Estimate for a prune step: the private bytes of the files it would remove.
fn prune_estimate(root: &Path, older_than: i64, ctx: &Context<'_>) -> (usize, u64) {
    let files = old_files(root, older_than, ctx);
    (files.len(), files.iter().map(|(_, b)| *b).sum())
}

fn prune_step(
    step: &Step,
    scope: &Path,
    older_than: i64,
    ctx: &Context<'_>,
    mode: Mode,
    cancel: &super::Cancel,
    guards: &mut Guards<'_>,
) -> Outcome {
    if mode == Mode::Plan {
        return Outcome::WouldFree {
            bytes: step.estimate,
        };
    }
    let Ok(scope) = Scope::new(scope) else {
        return Outcome::Skipped {
            reason: "scope-unverified".into(),
        };
    };
    let rules = ctx.rules();
    let mut freed = 0_u64;
    for (file, _) in old_files(&step.target, older_than, ctx) {
        if cancel.is_cancelled() {
            break;
        }
        // An open file stays (G4); unknown stops the step.
        match guards.is_open(&file) {
            Some(false) => {}
            Some(true) => continue,
            None => break,
        }
        let Ok(binding) = remove::bind(&scope, &rules, &file) else {
            continue;
        };
        if let Ok(done) = remove::remove(&scope, &rules, &file, binding, cancel) {
            freed += done.bytes;
        }
    }
    Outcome::Freed { bytes: freed }
}

/// Asks a tool for its cache root (G2): in the home folder, with a short time limit, the last
/// line of its output, then checked by [`guard::valid_root`].
///
/// # Errors
/// The tool failed, or the root is refused.
fn tool_root(
    ctx: &Context<'_>,
    program: &Path,
    args: &[&str],
    env: &[(&str, &str)],
) -> Result<PathBuf, String> {
    let mut cmd = Cmd::new(program, args, &ctx.home, Duration::from_secs(10));
    for (k, v) in env {
        cmd = cmd.env(k, v);
    }
    let out = ctx.sys.run(&cmd);
    let text = out.ok().ok_or("root-query-failed")?;
    let line = text
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .ok_or("root-query-empty")?;
    let root = PathBuf::from(line.trim());
    guard::valid_root(&root, &ctx.home)?;
    if !guard::on_home_volume(&root, &ctx.home) {
        return Err("root-on-other-volume".into());
    }
    Ok(root)
}

/// The tool's program (G1).
///
/// # Errors
/// `tool-not-installed`.
fn need(ctx: &Context<'_>, name: &str) -> Result<PathBuf, String> {
    ctx.sys
        .which(name)
        .ok_or_else(|| "tool-not-installed".into())
}

/// Private size of one folder for an estimate.
fn estimate(path: &Path, ctx: &Context<'_>) -> u64 {
    size::of(
        path,
        &ctx.home,
        Budget::new(Duration::from_secs(60), 3_000_000),
    )
    .bytes
}

/// The newest write in `path` (deep), `None` when unknown.
fn newest(path: &Path) -> Option<i64> {
    size::newest_write(path, 64, Budget::new(Duration::from_secs(30), 1_000_000))
}

/// The last build in the build folder `path` of `item`, for the run's own checks (a pass for
/// short space, `Reason::ReposShort`); `None` when unknown. `node_modules` is too large to walk
/// whole: an install writes its top levels (`.package-lock.json`, `.modules.yaml`, the
/// packages' folders), a dev server its `.vite` or `.cache`.
pub(crate) fn newest_write(path: &Path, item: Item) -> Option<i64> {
    if item == Item::NodeModules {
        size::newest_write(path, 3, Budget::new(Duration::from_secs(20), 300_000))
    } else {
        newest(path)
    }
}

/// Whether nothing in `path` was written for `days` days (unknown is never old).
fn rested(path: &Path, days: i64, ctx: &Context<'_>) -> bool {
    newest(path).is_some_and(|t| ctx.now - t >= days * super::DAY)
}

/// The sub-folders of `dir` (no links).
fn subdirs(dir: &Path) -> Vec<PathBuf> {
    let Ok(list) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<PathBuf> = list
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir() && !t.is_symlink()))
        .map(|e| e.path())
        .collect();
    out.sort();
    out
}

/// An environment variable as an absolute path.
fn env_path(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
}

/// The macOS-only items skip elsewhere.
///
/// # Errors
/// `not-on-this-system`.
fn mac_only() -> Result<(), String> {
    if cfg!(target_os = "macos") {
        Ok(())
    } else {
        Err("not-on-this-system".into())
    }
}

/// Whether `path` lies in the checkout `tree` itself, not in a checkout nested inside it (an
/// agent worktree inside a repository has its own `.git` and its own `target`).
fn belongs(path: &Path, tree: &Path) -> bool {
    path.starts_with(tree)
        && !path
            .ancestors()
            .take_while(|a| *a != tree)
            .any(|a| a.starts_with(tree) && a.join(".git").exists())
}

/// Whether every path of `command` inside `tree` lies in a checkout nested inside it: a build
/// there does not use the outer tree's output. Without such paths (a path with spaces) the
/// command counts as naming the tree.
fn names_only_inner(command: &str, tree: &Path) -> bool {
    // Command lines spell Windows paths without the verbatim prefix (`C:\…`), in which `/`
    // separates too (#1682).
    let tree = system::plain(tree);
    let mut inside = command
        .split_whitespace()
        .map(|w| {
            let w = w.rsplit_once('=').map_or(w, |(_, v)| v);
            system::plain(Path::new(w.trim_matches(|c| c == '\'' || c == '"')))
        })
        .filter(|p| p.starts_with(&tree))
        .peekable();
    inside.peek().is_some() && inside.all(|p| !belongs(&p, &tree))
}
