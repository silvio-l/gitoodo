//! Automatic disk cleanup (`docs/orchestrator/storage-cleanup.md`): what regenerates by itself
//! goes without asking, under guards; what is the user's own is only suggested.
//!
//! * **Tier A** runs silently on its interval: `npm cache verify` (A1), `uv cache prune` (A2),
//!   each worker's own temp folder (A4, [`run_tmp`]), removed with its run, and workers'
//!   builds without incremental caches (A5, [`lean_build`]).
//! * **Tier B** runs when its conditions hold, and at once when the disk runs low
//!   ([`schedule`]): Xcode build data and unavailable simulators (B4, B5), tool caches through the tool's
//!   own command (B7–B12, B14, B21), old temp leftovers, crash reports, agent CLI versions,
//!   browser code-signing clones (B13, B15, B17–B19), program caches (B16, B20), packages
//!   `npx` installed for one run (B22) and old releases of agent packages (B23).
//! * **Tier C** is only listed ([`suggest`]); its actions run when the user confirms one.
//! * The build output of the user's own repositories and their worktrees (B1, B2, B3, B6,
//!   [`Item::users_repo`]) never goes on the interval. It goes when space is short, after
//!   everything else, by itself unless the user switched that off ([`Reason::ReposShort`]):
//!   caches inside build folders first, then whole build folders, the largest first, never
//!   one built in the last [`REPO_BUILT_RECENTLY_SECS`]; and when the user asks for it on the
//!   Storage page ([`Reason::Confirmed`]). Every removal is logged with its reason
//!   (`autoclean.freed`, `why`) and the Storage page says what went.
//!
//! Every step meets the guards G1–G9 ([`guard`], [`system`], [`remove`], [`size`]): the tool is
//! installed, its root comes from the tool, its owner does not run, nothing in it is open,
//! protected places are skipped, the target is bound again right before it goes, the user's
//! exclusions win, every step has a time limit, and only bytes that really went count. An answer
//! that cannot be had ("unknown") skips the step. Every action and every skip is logged with its
//! reason.
//!
//! [`run_automatic_cleanup`] is the single entry point; [`Mode::Plan`] runs the same plan with
//! every check and removes nothing.

pub mod breakdown;
pub mod decide;
pub mod guard;
pub mod items;
pub mod lean_build;
pub mod remove;
pub mod run_end;
pub mod run_tmp;
pub mod schedule;
pub mod scratch;
pub mod service;
pub mod size;
pub mod status;
pub mod suggest;
pub mod system;
pub mod update_build;

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use system::{Owner, System};

/// Seconds of a day.
pub const DAY: i64 = 86_400;

/// One rule of the cleanup, named as in the research report.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Item {
    /// npm cache: `npm cache verify`.
    NpmCache,
    /// uv cache: `uv cache prune`.
    UvCache,
    /// Orphaned per-run temp folders of Gitoodo's workers.
    RunTemp,
    /// Rust build folders (`target/`) of managed repositories and their worktrees.
    RustTarget,
    /// `node_modules` of long-idle managed repositories.
    NodeModules,
    /// Framework caches (`.next/cache`, `.turbo`, `__pycache__` …) in managed repositories.
    FrameworkCaches,
    /// Xcode `DerivedData` build output.
    XcodeDerived,
    /// Unavailable simulators.
    Simulators,
    /// SwiftPM build output (`.build/<triple>`).
    SwiftBuild,
    /// pnpm store: `pnpm store prune`.
    PnpmStore,
    /// Docker build cache above 20 GB.
    DockerBuildCache,
    /// Gradle caches of old versions.
    Gradle,
    /// NuGet HTTP cache, temp and plugin cache.
    Nuget,
    /// Old Homebrew downloads.
    BrewDownloads,
    /// CocoaPods cache.
    CocoaPods,
    /// Dart analysis server byte store.
    DartAnalysis,
    /// Go build cache, only while the disk runs low.
    GoCache,
    /// Old versions of the coding agent CLI.
    AgentCliVersions,
    /// Chromium and Electron cache folders.
    ElectronCaches,
    /// Leftover code-signing clones of the browser.
    CodeSignClones,
    /// Old temp leftovers.
    TempLeftovers,
    /// Old crash reports and app logs.
    CrashLogs,
    /// Program caches of installed, idle programs.
    ProgramCaches,
    /// Playwright browsers no package uses.
    PlaywrightBrowsers,
    /// Packages `npx` installed for one run, long unused.
    NpxCache,
    /// Old releases of agent packages next to the current one.
    AgentPackages,
}

/// The tier of an item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tier {
    A,
    B,
}

impl Item {
    pub const ALL: [Self; 26] = [
        Self::NpmCache,
        Self::UvCache,
        Self::RunTemp,
        Self::RustTarget,
        Self::NodeModules,
        Self::FrameworkCaches,
        Self::XcodeDerived,
        Self::Simulators,
        Self::SwiftBuild,
        Self::PnpmStore,
        Self::DockerBuildCache,
        Self::Gradle,
        Self::Nuget,
        Self::BrewDownloads,
        Self::CocoaPods,
        Self::DartAnalysis,
        Self::GoCache,
        Self::AgentCliVersions,
        Self::ElectronCaches,
        Self::CodeSignClones,
        Self::TempLeftovers,
        Self::CrashLogs,
        Self::ProgramCaches,
        Self::PlaywrightBrowsers,
        Self::NpxCache,
        Self::AgentPackages,
    ];

    /// The report's code (A1, B13 …) for logs and docs.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::NpmCache => "A1",
            Self::UvCache => "A2",
            Self::RunTemp => "A4",
            Self::RustTarget => "B1",
            Self::NodeModules => "B2",
            Self::FrameworkCaches => "B3",
            Self::XcodeDerived => "B4",
            Self::Simulators => "B5",
            Self::SwiftBuild => "B6",
            Self::PnpmStore => "B7",
            Self::DockerBuildCache => "B8",
            Self::Gradle => "B9",
            Self::Nuget => "B10",
            Self::BrewDownloads => "B11",
            Self::CocoaPods => "B12",
            Self::DartAnalysis => "B13",
            Self::GoCache => "B14",
            Self::AgentCliVersions => "B15",
            Self::ElectronCaches => "B16",
            Self::CodeSignClones => "B17",
            Self::TempLeftovers => "B18",
            Self::CrashLogs => "B19",
            Self::ProgramCaches => "B20",
            Self::PlaywrightBrowsers => "B21",
            Self::NpxCache => "B22",
            Self::AgentPackages => "B23",
        }
    }

    /// The part of "other programs" on the Storage page the item frees space in
    /// (`breakdown::Part::key`).
    #[must_use]
    pub const fn part(self) -> &'static str {
        match self {
            Self::RustTarget | Self::NodeModules | Self::FrameworkCaches | Self::SwiftBuild => {
                "build"
            }
            Self::XcodeDerived | Self::Simulators => "xcode",
            Self::AgentCliVersions | Self::AgentPackages => "agents",
            Self::RunTemp | Self::TempLeftovers | Self::CodeSignClones => "temp",
            Self::NpmCache
            | Self::UvCache
            | Self::PnpmStore
            | Self::DockerBuildCache
            | Self::Gradle
            | Self::Nuget
            | Self::BrewDownloads
            | Self::CocoaPods
            | Self::DartAnalysis
            | Self::GoCache
            | Self::ElectronCaches
            | Self::CrashLogs
            | Self::ProgramCaches
            | Self::PlaywrightBrowsers
            | Self::NpxCache => "caches",
        }
    }

    #[must_use]
    pub const fn tier(self) -> Tier {
        match self {
            Self::NpmCache | Self::UvCache | Self::RunTemp => Tier::A,
            _ => Tier::B,
        }
    }

    /// Seconds between two scheduled runs of the item (G8: 24 h unless the report says other).
    #[must_use]
    pub const fn interval(self) -> i64 {
        match self {
            Self::NpmCache | Self::UvCache | Self::PnpmStore | Self::DockerBuildCache => 7 * DAY,
            Self::RunTemp => DAY / 4,
            _ => DAY,
        }
    }

    /// Hard limit of the whole item (G8): a step still running then is ended, the rest skipped.
    #[must_use]
    pub const fn timeout(self) -> Duration {
        match self {
            Self::RustTarget | Self::DockerBuildCache | Self::PnpmStore | Self::NpmCache => {
                Duration::from_secs(20 * 60)
            }
            _ => Duration::from_secs(10 * 60),
        }
    }

    /// Whether the item works in the user's own repositories (their checkouts, linked worktrees
    /// and agent worktrees): it never runs on the interval, only when space is short
    /// ([`Reason::ReposShort`]) or after the user asked for it on the Storage page
    /// ([`Reason::Confirmed`], #1418).
    #[must_use]
    pub const fn users_repo(self) -> bool {
        matches!(
            self,
            Self::RustTarget | Self::NodeModules | Self::FrameworkCaches | Self::SwiftBuild
        )
    }

    /// Whether the item runs only while the disk runs low.
    #[must_use]
    pub const fn only_when_low(self) -> bool {
        matches!(self, Self::GoCache)
    }
}

/// Why a cleanup runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum Reason {
    /// The items whose interval passed, each under its own conditions.
    Scheduled,
    /// The disk runs low: every tier B item with its low-disk rule, in stages ([`Step::stage`]),
    /// until `need_bytes` went or the home folder's volume has `goal_free` bytes free again
    /// (0: only `need_bytes` counts).
    DiskLow {
        need_bytes: u64,
        #[serde(default, skip_serializing_if = "is_zero")]
        goal_free: u64,
    },
    /// The user confirmed "Remove build output of your repositories" (#1418): only the items in
    /// the user's own repositories ([`Item::users_repo`]), with their low-disk rules, so nothing
    /// a build uses right now goes.
    Confirmed,
    /// Space is short (the disk runs low, or a build that waits does not fit, #1804) after the
    /// pass for a low disk, and the removal of the user's build output when space is short is
    /// on (`status::Settings::repo_build_when_short`, on by default): only the items in the
    /// user's own repositories, recently used ones included. Never a folder something was built
    /// in within [`REPO_BUILT_RECENTLY_SECS`] ([`repo_guard`]), and every guard of a removal
    /// holds (no build tool works in the tree, cargo's lock is free, nothing in it is open, git
    /// ignores it and tracks nothing in it, the exclusions). In stages ([`repo_stage`]): caches
    /// inside build folders, whole build folders, `node_modules`, `__pycache__`; within one the
    /// largest first; until `need_bytes` went or the volume has `goal_free` bytes free.
    ReposShort {
        need_bytes: u64,
        #[serde(default, skip_serializing_if = "is_zero")]
        goal_free: u64,
    },
}

/// Seconds since the last build within which a folder of the user's build output stays in a
/// pass for short space ([`Reason::ReposShort`]): a build may be running or just paused.
pub const REPO_BUILT_RECENTLY_SECS: i64 = 15 * 60;

/// Days a candidate must rest before a pass under pressure takes it ([`Reason::rest_days`]):
/// what the user did not touch for a day goes before work waits or the disk runs full, also
/// when its normal rule waits for weeks. Never anything in use: the guards (G3, G4, locks,
/// build tools) hold as always.
pub const PRESSURE_REST_DAYS: i64 = 1;

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if passes a reference"
)]
const fn is_zero(v: &u64) -> bool {
    *v == 0
}

/// The stages of a pass for a low disk, in order (#1445, #1447): what costs the least to make
/// again goes first, within a stage the oldest first ([`Step::last_used`]).
pub mod stage {
    /// Rust incremental compilation data (`target/<profile>/incremental`).
    pub const INCREMENTAL: u8 = 1;
    /// Every other item: tool caches, temp leftovers, program caches …
    pub const OTHER: u8 = 2;
    /// Rust profiles not built for a day that are not the newest of their `target/`.
    pub const STALE_PROFILE: u8 = 3;
    /// Whole `target/` folders nothing built in for an hour.
    pub const WHOLE_TARGET: u8 = 4;
}

/// The stages of a pass for short space in the user's repositories ([`Reason::ReposShort`]):
/// what costs the least to make again first, within a stage the largest first.
pub mod repo_stage {
    /// Caches inside build folders: Rust incremental data, Rust profiles that are not the
    /// newest of their `target/`, framework caches (`.next/cache`, `.turbo` …).
    pub const CACHES: u8 = 1;
    /// Whole build folders: `target/`, SwiftPM output.
    pub const WHOLE: u8 = 2;
    /// `node_modules` (installed again from the lockfile, which may need the network).
    pub const MODULES: u8 = 3;
    /// `__pycache__` (small, many).
    pub const PYCACHE: u8 = 4;
}

impl Reason {
    /// Whether space is short: a pass with a goal, under pressure.
    #[must_use]
    pub const fn low(self) -> bool {
        matches!(self, Self::DiskLow { .. } | Self::ReposShort { .. })
    }

    /// Whether the low-disk rules apply: space is short, or the user confirmed the removal.
    #[must_use]
    pub const fn eager(self) -> bool {
        matches!(
            self,
            Self::DiskLow { .. } | Self::Confirmed | Self::ReposShort { .. }
        )
    }

    /// The days a candidate must rest whose normal rule waits `normal` days: under pressure
    /// ([`Self::low`]) at most [`PRESSURE_REST_DAYS`].
    #[must_use]
    pub const fn rest_days(self, normal: i64) -> i64 {
        if self.low() && normal > PRESSURE_REST_DAYS {
            PRESSURE_REST_DAYS
        } else {
            normal
        }
    }

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Scheduled => "scheduled",
            Self::DiskLow { .. } => "disk_low",
            Self::Confirmed => "confirmed",
            Self::ReposShort { .. } => "repos_short",
        }
    }
}

/// Removes, or only plans.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// Every check, nothing removed; the report says what would go.
    Plan,
    Real,
}

/// Sticky cancellation with a deadline: once it fired, no further step starts.
#[derive(Debug, Clone)]
pub struct Cancel {
    flag: Arc<AtomicBool>,
    until: Option<Instant>,
}

impl Default for Cancel {
    fn default() -> Self {
        Self::new()
    }
}

impl Cancel {
    #[must_use]
    pub fn new() -> Self {
        Self {
            flag: Arc::new(AtomicBool::new(false)),
            until: None,
        }
    }

    /// The same cancellation, also fired at `until`.
    #[must_use]
    pub fn until(&self, until: Instant) -> Self {
        Self {
            flag: Arc::clone(&self.flag),
            until: Some(self.until.map_or(until, |u| u.min(until))),
        }
    }

    pub fn cancel(&self) {
        self.flag.store(true, Ordering::SeqCst);
    }

    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.flag.load(Ordering::SeqCst) || self.until.is_some_and(|u| Instant::now() >= u)
    }

    /// Whether only the deadline fired (the item ran out of time, the run goes on).
    #[must_use]
    pub fn timed_out(&self) -> bool {
        !self.flag.load(Ordering::SeqCst) && self.until.is_some_and(|u| Instant::now() >= u)
    }
}

/// What one run works with. The machine is behind [`System`], so tests never touch real tools
/// or home folders.
pub struct Context<'a> {
    pub home: PathBuf,
    /// The user's temp folder (`$TMPDIR`, `%TEMP%`).
    pub temp: PathBuf,
    /// The shared temp folder (`/private/tmp`, `/tmp`); `None` on Windows.
    pub shared_temp: Option<PathBuf>,
    /// The parent of the workers' run temp folders ([`run_tmp::root`]).
    pub run_temp: PathBuf,
    /// Checkouts of the repositories Gitoodo manages on this machine.
    pub managed: Vec<PathBuf>,
    /// Folders Gitoodo cleans by its own rules (its run worktrees, their build output, its
    /// state): never touched here.
    pub elsewhere: Vec<PathBuf>,
    /// The user's exclusions (G7).
    pub exclude: Vec<PathBuf>,
    /// Items the user switched off.
    pub off: Vec<Item>,
    /// Unix seconds each item last ran.
    pub last: BTreeMap<Item, i64>,
    /// Issue keys with a lease (their run temp folders stay).
    pub active_runs: Vec<String>,
    /// Unix seconds now.
    pub now: i64,
    pub sys: &'a dyn System,
    pub cancel: Cancel,
    /// Told the bytes freed so far after every step that freed some (a pass the user waits
    /// for shows its progress).
    pub progress: Option<&'a dyn Fn(u64)>,
}

impl Context<'_> {
    /// The rules every removal meets.
    #[must_use]
    pub fn rules(&self) -> remove::Rules {
        remove::Rules {
            home: self.home.clone(),
            exclude: self.exclude.clone(),
        }
    }

    /// Whether `path` is one Gitoodo handles elsewhere (its own worktrees, its state).
    #[must_use]
    pub fn handled_elsewhere(&self, path: &Path) -> bool {
        self.elsewhere.iter().any(|e| path.starts_with(e))
    }

    /// Days since `at` (Unix seconds).
    #[must_use]
    pub const fn days_since(&self, at: i64) -> i64 {
        (self.now - at) / DAY
    }
}

/// How a step frees space.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// Removes the target through [`remove`], strictly below `scope`.
    Remove { scope: PathBuf },
    /// Runs the tool's own command; what it freed is `measure` before less after. `in_vm`: the
    /// data lives in a disk image that does not shrink, so the host frees nothing countable.
    Tool {
        cmd: system::Cmd,
        measure: Vec<PathBuf>,
        in_vm: bool,
    },
    /// Removes the files below the target untouched for `older_than` seconds, each bound on its
    /// own, strictly below `scope`; folders stay.
    Prune { scope: PathBuf, older_than: i64 },
    /// Nothing: a candidate that stays for `reason` (too recent, not regenerable …), so the
    /// report and the Storage page can say what is left and why.
    Keep { reason: String },
}

/// One planned step of an item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub item: Item,
    /// What it acts on.
    pub target: PathBuf,
    pub action: Action,
    /// Private bytes it would free, as measured when planned (`None`: only the tool knows).
    pub estimate: Option<u64>,
    /// Programs that must not run (G3).
    pub owners: Vec<Owner>,
    /// Nothing in here may be open, nor be named by a running command (G4).
    pub quiet: Vec<PathBuf>,
    /// Lock files a tool holds while it works (cargo's `.cargo-lock`): a lock that cannot be
    /// taken right now skips the step.
    pub locks: Vec<PathBuf>,
    /// Its place in a pass for a low disk ([`stage`]).
    pub stage: u8,
    /// Unix seconds it was last written (a build); within a stage the oldest goes first.
    pub last_used: Option<i64>,
    /// No build tool ([`items::BUILDERS`]) may work in these folders: none names them in its
    /// command line or has its working folder there.
    pub builds_in: Vec<PathBuf>,
}

impl Step {
    #[must_use]
    pub fn remove(item: Item, target: PathBuf, scope: PathBuf, estimate: u64) -> Self {
        Self {
            item,
            quiet: vec![target.clone()],
            target,
            action: Action::Remove { scope },
            estimate: Some(estimate),
            owners: Vec::new(),
            locks: Vec::new(),
            stage: stage::OTHER,
            last_used: None,
            builds_in: Vec::new(),
        }
    }

    #[must_use]
    pub fn tool(item: Item, target: PathBuf, cmd: system::Cmd, measure: Vec<PathBuf>) -> Self {
        Self {
            item,
            quiet: vec![target.clone()],
            target,
            action: Action::Tool {
                cmd,
                measure,
                in_vm: false,
            },
            estimate: None,
            owners: Vec::new(),
            locks: Vec::new(),
            stage: stage::OTHER,
            last_used: None,
            builds_in: Vec::new(),
        }
    }

    #[must_use]
    pub fn prune(
        item: Item,
        target: PathBuf,
        scope: PathBuf,
        older_than: i64,
        estimate: u64,
    ) -> Self {
        Self {
            item,
            quiet: Vec::new(),
            target,
            action: Action::Prune { scope, older_than },
            estimate: Some(estimate),
            owners: Vec::new(),
            locks: Vec::new(),
            stage: stage::OTHER,
            last_used: None,
            builds_in: Vec::new(),
        }
    }

    /// A candidate that stays: listed with `reason`, never acted on.
    #[must_use]
    pub fn keep(item: Item, target: PathBuf, reason: &str) -> Self {
        Self {
            item,
            quiet: Vec::new(),
            target,
            action: Action::Keep {
                reason: reason.to_owned(),
            },
            estimate: None,
            owners: Vec::new(),
            locks: Vec::new(),
            stage: stage::OTHER,
            last_used: None,
            builds_in: Vec::new(),
        }
    }

    #[must_use]
    pub fn owned_by(mut self, owners: &[Owner]) -> Self {
        self.owners.extend_from_slice(owners);
        self
    }
}

/// What happened to one step or item.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum Outcome {
    Freed {
        bytes: u64,
    },
    /// Plan mode: what the step would free (`None`: only the tool knows).
    WouldFree {
        bytes: Option<u64>,
    },
    Skipped {
        reason: String,
    },
    Failed {
        error: String,
    },
}

/// One line of the report.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub item: Item,
    /// The folder or tool it concerns; empty for the item as a whole.
    pub target: String,
    pub outcome: Outcome,
}

/// One run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Report {
    pub reason: Reason,
    pub mode: Mode,
    pub started_at: i64,
    pub finished_at: i64,
    pub entries: Vec<Entry>,
    /// Bytes that really went (G9).
    pub freed: u64,
    /// Plan mode: what would go, as far as measured.
    pub would_free: u64,
    pub cancelled: bool,
    /// Disk low: the bytes needed went.
    pub target_reached: bool,
}

impl Report {
    /// Items that ran (not skipped as a whole).
    #[must_use]
    pub fn ran_items(&self) -> Vec<Item> {
        let mut items: Vec<Item> = self
            .entries
            .iter()
            .filter(|e| !matches!(e.outcome, Outcome::Skipped { .. }) || !e.target.is_empty())
            .map(|e| e.item)
            .collect();
        items.dedup();
        items
    }

    /// Bytes per item (freed, or would free in plan mode).
    #[must_use]
    pub fn per_item(&self) -> BTreeMap<Item, u64> {
        let mut out = BTreeMap::new();
        for e in &self.entries {
            let b = match e.outcome {
                Outcome::Freed { bytes } | Outcome::WouldFree { bytes: Some(bytes) } => bytes,
                _ => 0,
            };
            *out.entry(e.item).or_insert(0) += b;
        }
        out
    }
}

fn log(entry: &Entry, mode: Mode, reason: Reason) {
    let item = entry.item.code();
    let target = entry.target.as_str();
    match &entry.outcome {
        Outcome::Freed { bytes } => tracing::info!(
            event = "autoclean.freed",
            item,
            target,
            bytes,
            why = reason.name(),
            "space freed"
        ),
        Outcome::WouldFree { bytes } => tracing::info!(
            event = "autoclean.would_free",
            item,
            target,
            bytes = bytes.unwrap_or(0),
            known = bytes.is_some(),
            "plan: would free"
        ),
        Outcome::Skipped { reason } => {
            tracing::info!(event = "autoclean.skipped", item, target, reason = %reason, plan = mode == Mode::Plan, "skipped")
        }
        Outcome::Failed { error } => {
            tracing::warn!(event = "autoclean.failed", item, target, error = %error, "not freed")
        }
    }
}

/// Whether `item` is due: not switched off, its interval passed (or the disk runs low and it has
/// a low-disk rule), and a low-disk-only item only then.
pub fn due(item: Item, ctx: &Context<'_>, reason: Reason) -> Result<(), &'static str> {
    if ctx.off.contains(&item) {
        return Err("switched-off-by-user");
    }
    // The user's own repositories, by themselves only when space is short (#1804).
    if matches!(reason, Reason::ReposShort { .. }) {
        return if item.users_repo() {
            Ok(())
        } else {
            Err("not-part-of-the-pass")
        };
    }
    // The user asked for the removal of their repositories' build output (#1418).
    if reason == Reason::Confirmed {
        return if item.users_repo() {
            Ok(())
        } else {
            Err("not-part-of-the-confirmation")
        };
    }
    if item.users_repo() {
        return Err("users-repo-only-when-short");
    }
    if reason.low() {
        // Tier A runs on its interval only; it frees little and the tools lock their caches.
        return if item.tier() == Tier::B {
            Ok(())
        } else {
            Err("tier-a-on-interval-only")
        };
    }
    if item.only_when_low() {
        return Err("only-when-disk-low");
    }
    let last = ctx.last.get(&item).copied().unwrap_or(0);
    if ctx.now - last < item.interval() {
        return Err("interval-not-passed");
    }
    Ok(())
}

/// Logs an item that is not due: the build output of the user's repositories at info level, so
/// every pass says why it stays (#1418); everything else at debug level.
fn log_not_due(item: Item, why: &str, mode: Mode) {
    if why == "users-repo-only-when-short" {
        tracing::info!(
            event = "autoclean.skipped",
            item = item.code(),
            target = "",
            reason = why,
            plan = mode == Mode::Plan,
            "skipped"
        );
    } else {
        tracing::debug!(
            event = "autoclean.not_due",
            item = item.code(),
            reason = why,
            "not due"
        );
    }
}

/// A step of a pass for short space in the user's repositories ([`Reason::ReposShort`]) in its
/// stage ([`repo_stage`]), or a candidate that stays because something was built in it within
/// [`REPO_BUILT_RECENTLY_SECS`] (`built-recently`); unknown counts as recent. Used recently is
/// no reason to stay: space is short and all of it can be built again. A build that runs now is
/// also the guards' to catch (build tools in the tree, cargo's lock, open files), as for every
/// removal.
fn repo_guard(mut step: Step, ctx: &Context<'_>) -> Step {
    if matches!(step.action, Action::Keep { .. }) {
        return step;
    }
    // Cargo writes a profile's top levels on every build ([`Step::last_used`]); elsewhere the
    // newest write below the folder counts.
    let built = step
        .last_used
        .or_else(|| items::newest_write(&step.target, step.item));
    match built {
        None => return Step::keep(step.item, step.target, "activity-unknown"),
        Some(t) if ctx.now - t < REPO_BUILT_RECENTLY_SECS => {
            return Step::keep(step.item, step.target, "built-recently");
        }
        Some(_) => {}
    }
    step.stage = repo_stage_of(&step);
    step
}

/// The stage of a step in the user's repositories ([`repo_stage`]).
fn repo_stage_of(step: &Step) -> u8 {
    match step.item {
        Item::RustTarget if step.stage == stage::WHOLE_TARGET => repo_stage::WHOLE,
        Item::SwiftBuild => repo_stage::WHOLE,
        Item::NodeModules => repo_stage::MODULES,
        Item::FrameworkCaches if step.target.file_name().is_some_and(|n| n == "__pycache__") => {
            repo_stage::PYCACHE
        }
        _ => repo_stage::CACHES,
    }
}

/// Candidates that stay are listed at once (never ordered or acted on); the rest go to `steps`.
fn sort_kept(
    planned: Vec<Step>,
    mode: Mode,
    reason: Reason,
    steps: &mut Vec<Step>,
    entries: &mut Vec<Entry>,
) {
    for step in planned {
        if let Action::Keep { reason: why } = &step.action {
            let entry = Entry {
                item: step.item,
                target: step.target.display().to_string(),
                outcome: Outcome::Skipped {
                    reason: why.clone(),
                },
            };
            log(&entry, mode, reason);
            entries.push(entry);
        } else {
            steps.push(step);
        }
    }
}

/// The order of a pass's steps. For a low disk in stages (#1445): within one, the oldest build
/// first, then the largest; a tool step without an estimate after the measured ones. In the
/// user's repositories in stages ([`repo_stage`]): within one, the largest first, then the least
/// recently built, so few removals reach the goal. The interval and a confirmation keep the order
/// of the items.
fn order(steps: &mut [Step], reason: Reason) {
    if matches!(reason, Reason::ReposShort { .. }) {
        steps.sort_by_key(|s| {
            (
                s.stage,
                std::cmp::Reverse(s.estimate.unwrap_or(0)),
                s.last_used.unwrap_or(i64::MIN),
            )
        });
    } else if reason.eager() {
        steps.sort_by_key(|s| {
            (
                s.stage,
                s.last_used.unwrap_or(i64::MIN),
                std::cmp::Reverse(s.estimate.unwrap_or(0)),
            )
        });
    }
}

/// The single entry point: plans every due item, then (in [`Mode::Real`]) carries the steps
/// out, each guarded again right before it acts. While the disk runs low the steps go largest
/// first and stop once `need_bytes` went.
pub fn run_automatic_cleanup(ctx: &Context<'_>, reason: Reason, mode: Mode) -> Report {
    let started_at = ctx.now;
    let mut entries = Vec::new();
    let mut steps = Vec::new();
    for item in Item::ALL {
        if ctx.cancel.is_cancelled() {
            break;
        }
        if let Err(why) = due(item, ctx, reason) {
            log_not_due(item, why, mode);
            continue;
        }
        match items::plan(item, ctx, reason) {
            Ok(planned) if planned.is_empty() => {
                let entry = Entry {
                    item,
                    target: String::new(),
                    outcome: Outcome::Skipped {
                        reason: "nothing-to-do".into(),
                    },
                };
                log(&entry, mode, reason);
                entries.push(entry);
            }
            Ok(planned) if matches!(reason, Reason::ReposShort { .. }) => {
                let guarded = planned.into_iter().map(|s| repo_guard(s, ctx)).collect();
                sort_kept(guarded, mode, reason, &mut steps, &mut entries);
            }
            Ok(planned) => sort_kept(planned, mode, reason, &mut steps, &mut entries),
            Err(skip) => {
                let entry = Entry {
                    item,
                    target: String::new(),
                    outcome: Outcome::Skipped { reason: skip },
                };
                log(&entry, mode, reason);
                entries.push(entry);
            }
        }
    }
    order(&mut steps, reason);
    let (need, goal) = match reason {
        Reason::DiskLow {
            need_bytes,
            goal_free,
        }
        | Reason::ReposShort {
            need_bytes,
            goal_free,
        } => (need_bytes, goal_free),
        Reason::Scheduled | Reason::Confirmed => (u64::MAX, 0),
    };
    let mut freed = 0_u64;
    let mut would = 0_u64;
    let mut recovered = false;
    // Plan mode: what earlier steps would free, so a folder holding one is not counted twice.
    let mut planned: Vec<(PathBuf, u64)> = Vec::new();
    let mut stage_now = 0_u8;
    let mut guards = items::Guards::new(ctx.sys);
    for step in &steps {
        if ctx.cancel.is_cancelled() {
            break;
        }
        if freed >= need || (mode == Mode::Plan && reason.low() && would >= need) {
            break;
        }
        // The disk may recover meanwhile (a build ended, the user removed something): stop once
        // the volume has enough free space again.
        if mode == Mode::Real
            && goal > 0
            && let Some(free) = ctx.sys.free_bytes(&ctx.home)
            && free >= goal
        {
            tracing::info!(
                event = "autoclean.disk_recovered",
                free_bytes = free,
                goal_bytes = goal,
                freed,
                "enough free space again: the pass stops"
            );
            recovered = true;
            break;
        }
        if reason.eager() && step.stage != stage_now {
            stage_now = step.stage;
            tracing::info!(
                event = "autoclean.stage",
                stage = stage_now,
                freed,
                plan = mode == Mode::Plan,
                "next stage of the pass for a low disk"
            );
        }
        let outcome = items::execute(step, ctx, mode, &mut guards);
        match outcome {
            Outcome::Freed { bytes } => {
                freed += bytes;
                if let Some(progress) = ctx.progress {
                    progress(freed);
                }
            }
            Outcome::WouldFree { bytes } => {
                let bytes = bytes.unwrap_or(0);
                let inside: u64 = planned
                    .iter()
                    .filter(|(p, _)| p.starts_with(&step.target))
                    .map(|(_, b)| *b)
                    .sum();
                would += bytes.saturating_sub(inside);
                planned.retain(|(p, _)| !p.starts_with(&step.target));
                planned.push((step.target.clone(), bytes));
            }
            _ => {}
        }
        let entry = Entry {
            item: step.item,
            target: step.target.display().to_string(),
            outcome,
        };
        log(&entry, mode, reason);
        entries.push(entry);
    }
    let finished_at = ctx.now + i64::try_from(started(ctx)).unwrap_or(0);
    let report = Report {
        reason,
        mode,
        started_at,
        finished_at,
        entries,
        freed,
        would_free: would,
        cancelled: ctx.cancel.is_cancelled(),
        target_reached: reason.low()
            && (recovered || freed >= need || (mode == Mode::Plan && would >= need)),
    };
    tracing::info!(
        event = "autoclean.done",
        reason = reason.name(),
        plan = mode == Mode::Plan,
        freed = report.freed,
        would_free = report.would_free,
        steps = steps.len(),
        target_reached = report.target_reached,
        cancelled = report.cancelled,
        "automatic cleanup finished"
    );
    report
}

/// Seconds the run took so far (the context's `now` is fixed for the whole run).
fn started(ctx: &Context<'_>) -> u64 {
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    u64::try_from((now - ctx.now).max(0)).unwrap_or(0)
}

#[cfg(test)]
mod tests;
