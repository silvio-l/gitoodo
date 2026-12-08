//! What Gitoodo's runs hold on a machine and what was cleaned last (#971), for Settings →
//! Storage and `gitoodo clean`. After every clean-up pass the dispatcher (and a satellite for
//! itself) writes `storage.json` in the state folder: per agent what Gitoodo's runs still hold,
//! measured in that pass on the service's background thread, and the last removal. The app only
//! reads the file, so it never walks the agents' folders itself (nor needs access to them).
//! The dispatcher also measures what fills the worktree root's volume (#970, [`DiskUsage`]):
//! Gitoodo's worktrees, their removable build output, agent data, its own data and the rest.

use crate::agent::AgentKind;
use crate::agent::cleanup::{self, Entry, Usage};
use serde::{Deserialize, Serialize};
use std::path::Path;

pub const FILE_NAME: &str = "storage.json";

/// One clean-up: when, how many items, how many bytes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Freed {
    /// Unix seconds.
    pub at: i64,
    pub items: u32,
    pub bytes: u64,
}

/// The last clean-up of one agent's data.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentFreed {
    pub agent: AgentKind,
    #[serde(flatten)]
    pub freed: Freed,
}

/// `storage.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct StorageStatus {
    /// Unix seconds of the last measurement; 0 before the first pass.
    pub measured_at: i64,
    /// What Gitoodo's runs hold per agent after the last pass.
    pub held: Vec<Usage>,
    /// The last pass that removed something, per agent.
    pub agents: Vec<AgentFreed>,
    /// The last "Remove build output".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub build_output: Option<Freed>,
    /// The removal of build output that runs or ran last, with its progress, so the app can show
    /// it while it runs and what it freed when it is done.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub build_run: Option<BuildRun>,
    /// What fills the worktree root's volume (#970), as of the last measurement.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disk: Option<DiskUsage>,
    /// The worktrees that hold build output, largest first, as of the last measurement: which
    /// the removal reaches and which a worker uses (and whether it was reminded).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub copies: Vec<CopyUsage>,
    /// The build a new worker in each repository (`owner/name`) is expected to make
    /// (`priority::expected`, #1418): the median of the largest build output each of its working
    /// copies held within [`EXPECTED_KEEP_SECS`] ([`Self::expected_copies`], #1804).
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub expected: std::collections::BTreeMap<String, u64>,
    /// When each value of [`Self::expected`] was last measured (Unix seconds).
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub expected_at: std::collections::BTreeMap<String, i64>,
    /// How [`Self::expected`] was measured; values of an older way are dropped
    /// ([`EXPECTED_MEASURE`]).
    #[serde(skip_serializing_if = "is_zero")]
    pub expected_measure: u32,
    /// The largest build output each working copy of a repository held within
    /// [`EXPECTED_KEEP_SECS`], at most [`EXPECTED_COPIES`] per repository, newest last: what
    /// [`Self::expected`] is the median of.
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub expected_copies: std::collections::BTreeMap<String, Vec<CopyPeak>>,
    /// The budget for Gitoodo's own build output and whether it holds new workers back (#1418).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub budget: Option<BuildBudget>,
}

/// The way [`StorageStatus::expected`] is measured now: 2 counts the blocks a file holds and every hard
/// link once (`agent::cleanup::size_of`). Before, Cargo's linked programs counted twice and the
/// expected builds came out far too large, so workers waited for room they did not need.
/// 3 takes the median of the working copies' largest builds instead of the single largest
/// (#1804): output piles up in a copy that builds again and again, and one copy that built
/// everything once held every worker of the repository back for a week.
pub const EXPECTED_MEASURE: u32 = 3;

/// How long the largest build of a working copy counts for its repository's expected build (7
/// days).
pub const EXPECTED_KEEP_SECS: i64 = 7 * 24 * 60 * 60;

/// How many working copies per repository [`StorageStatus::expected_copies`] remembers.
pub const EXPECTED_COPIES: usize = 12;

/// The largest build output one working copy held (#1804).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CopyPeak {
    /// The working copy (its worktree key).
    pub copy: String,
    pub bytes: u64,
    /// When it was measured (Unix seconds).
    pub at: i64,
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's `skip_serializing_if` passes a reference"
)]
const fn is_zero(n: &u32) -> bool {
    *n == 0
}

impl StorageStatus {
    /// Takes one measured build of the working copy `copy` of `repo` (`bytes` at `at`) into
    /// [`Self::expected`]: each copy counts with its largest build within
    /// [`EXPECTED_KEEP_SECS`], the repository with the median of its copies, so neither one
    /// oversized copy nor output that piled up over many builds decides alone. Values of an
    /// older measurement go first.
    pub fn note_expected(&mut self, repo: &str, copy: &str, bytes: u64, at: i64) {
        if self.expected_measure != EXPECTED_MEASURE {
            self.expected.clear();
            self.expected_at.clear();
            self.expected_copies.clear();
            self.expected_measure = EXPECTED_MEASURE;
        }
        if bytes == 0 {
            return;
        }
        let peaks = self.expected_copies.entry(repo.to_owned()).or_default();
        peaks.retain(|p| at.saturating_sub(p.at) <= EXPECTED_KEEP_SECS);
        match peaks.iter().position(|p| p.copy == copy) {
            Some(i) if peaks[i].bytes > bytes => {}
            Some(i) => {
                peaks.remove(i);
                peaks.push(CopyPeak {
                    copy: copy.to_owned(),
                    bytes,
                    at,
                });
            }
            None => peaks.push(CopyPeak {
                copy: copy.to_owned(),
                bytes,
                at,
            }),
        }
        if peaks.len() > EXPECTED_COPIES {
            peaks.drain(..peaks.len() - EXPECTED_COPIES);
        }
        let median = median_of(peaks);
        self.expected.insert(repo.to_owned(), median);
        self.expected_at.insert(repo.to_owned(), at);
    }

    /// Drops the largest builds older than [`EXPECTED_KEEP_SECS`] at `now` from every
    /// repository, also from one no working copy was measured in since (#2533): a repository
    /// whose expected build does not fit starts no worker, so no new measurement would ever
    /// replace its old one, and its issues would wait for good. A repository left without a
    /// build counts as unmeasured again ([`crate::hygiene::priority::expected`]); the others get
    /// the median of what stays. Returns the repositories whose expected build changed.
    pub fn release_expired(&mut self, now: i64) -> Vec<String> {
        if self.expected_measure != EXPECTED_MEASURE {
            return Vec::new();
        }
        let mut changed = Vec::new();
        for (repo, peaks) in &mut self.expected_copies {
            let before = peaks.len();
            peaks.retain(|p| now.saturating_sub(p.at) <= EXPECTED_KEEP_SECS);
            if peaks.len() == before {
                continue;
            }
            if peaks.is_empty() {
                self.expected.remove(repo);
                self.expected_at.remove(repo);
            } else {
                self.expected.insert(repo.clone(), median_of(peaks));
            }
            changed.push(repo.clone());
        }
        self.expected_copies.retain(|_, peaks| !peaks.is_empty());
        changed
    }
}

/// The median of the copies' largest builds, rounded down; `peaks` is never empty.
fn median_of(peaks: &[CopyPeak]) -> u64 {
    let mut sizes: Vec<u64> = peaks.iter().map(|p| p.bytes).collect();
    sizes.sort_unstable();
    let mid = sizes.len() / 2;
    if sizes.len().is_multiple_of(2) {
        sizes[mid - 1] / 2 + sizes[mid] / 2 + (sizes[mid - 1] % 2 + sizes[mid] % 2) / 2
    } else {
        sizes[mid]
    }
}

/// Room for Gitoodo's builds on this machine (#1418, #1809): what stays free for the user and
/// whether new workers start, for the status line under "Für dich frei halten".
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BuildBudget {
    /// A cap on Gitoodo's build output from the file (`dispatch.build_budget_gb`) in bytes; `0`:
    /// none (the default), the builds may use what is free above `keep_free`.
    pub bytes: u64,
    /// Build output of Gitoodo's worktrees as of the last measurement.
    pub used: u64,
    /// What stays free for the user (the disk guard's warning level) in bytes; `0`: off.
    pub keep_free: u64,
    /// Build output new workers may still make here (`priority::room`); `None` before the
    /// dispatcher judged it or while nothing limits it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub room: Option<u64>,
    /// Why new workers wait (`build_budget`, `build_space`); `None` while they may start.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hold: Option<String>,
    /// The repositories whose next worker's build does not fit here, smallest shortfall first.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub held: Vec<HeldRepo>,
}

/// A repository whose next worker waits for room (#1809).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HeldRepo {
    /// `owner/name`.
    pub repo: String,
    /// The build its next worker is expected to make (`priority::expected`).
    pub need: u64,
    /// What is missing for it.
    pub short: u64,
}

/// Who uses a worktree that holds build output.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CopyUse {
    /// Nobody: "Remove build output" takes it (and Gitoodo itself while the disk runs low).
    #[default]
    Free,
    /// A worker runs in it on this machine: it is reminded to remove what it no longer needs.
    Worker,
    /// Held otherwise: a lease without a running worker here (a worker on another machine, a
    /// run being set up or waiting for an answer), the person's own session, or no known issue.
    Held,
}

/// One worktree with build output on the Storage page.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CopyUsage {
    /// `owner/name` of its repository; empty when not known.
    pub repo: String,
    /// Its issue; 0 when not known.
    pub number: u64,
    /// Its build output and the folders, relative to the worktree, largest first (at most a
    /// few; `build_folders` counts them all).
    pub build_bytes: u64,
    pub build_folders: u32,
    pub folders: Vec<String>,
    #[serde(rename = "use")]
    pub used: CopyUse,
    /// Unix seconds the worker was last reminded (typed at a turn end); 0: never.
    pub reminded_at: i64,
    /// A reminder waits for the worker's next turn end.
    pub reminder_pending: bool,
    /// What Gitoodo removed itself while the worker's agent sat idle, and when (0: never).
    pub cleared_bytes: u64,
    pub cleared_at: i64,
}

/// One removal of build output: asked for in the app, or started by Gitoodo itself while the
/// disk runs low.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BuildRun {
    /// Unix seconds it started.
    pub started_at: i64,
    /// Unix seconds it ended; 0 while it runs.
    pub finished_at: i64,
    /// Started by Gitoodo because the disk ran low, not by the user.
    pub auto: bool,
    /// Folders and bytes removed so far.
    pub folders: u32,
    pub bytes: u64,
    /// Worktrees whose build output could not be removed, and the first reason (token-free).
    pub failed: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl BuildRun {
    #[must_use]
    pub const fn running(&self) -> bool {
        self.finished_at == 0
    }
}

/// One writer at a time for `storage.json` in this process: the dispatcher's clean-up pass, the
/// removal of build output and the disk measurement run on their own tasks.
static WRITING: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Reads `storage.json` of `state_dir`, changes it with `change` and writes it back, one writer
/// at a time in this process.
///
/// # Errors
/// The file cannot be written.
pub fn update(state_dir: &Path, change: impl FnOnce(&mut StorageStatus)) -> std::io::Result<()> {
    let _one = WRITING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut status = StorageStatus::load(state_dir);
    change(&mut status);
    status.save(state_dir)
}

/// What fills the volume of the worktree root (#970), measured on the service's background
/// thread. The parts are disjoint: build output is counted apart from the worktrees it lies in,
/// agent and own data only when they lie on this volume; the rest of the used space belongs to
/// other programs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DiskUsage {
    /// Unix seconds of the measurement.
    pub at: i64,
    pub total_bytes: u64,
    pub free_bytes: u64,
    /// Gitoodo's worktrees on this machine and their size without the removable build output.
    pub worktrees: u32,
    pub worktree_bytes: u64,
    /// Of these, the kept leftovers (they hold unsaved work) and their size.
    pub kept: u32,
    pub kept_bytes: u64,
    /// Build output that "Remove build output" would remove now (worktrees without a worker).
    pub build_folders: u32,
    pub build_bytes: u64,
    /// Build output in worktrees a worker or session uses: not removable now, part of
    /// `worktree_bytes`; the workers are reminded to remove what they no longer need.
    pub busy_build_bytes: u64,
    /// What the coding agents keep of Gitoodo's runs.
    pub agent_bytes: u64,
    /// Gitoodo's own data: state, logs, settings.
    pub own_bytes: u64,
    /// Everything else in use on the volume.
    pub other_bytes: u64,
}

/// One measured worktree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tree {
    /// Its whole size, build output included.
    pub bytes: u64,
    /// A kept leftover.
    pub kept: bool,
}

/// Puts a measurement together. `agent_bytes` and `own_bytes` are 0 when they lie on another
/// volume; `build` is part of the trees' sizes.
#[must_use]
pub fn usage(
    space: super::disk::Space,
    trees: &[Tree],
    build: (u32, u64),
    agent_bytes: u64,
    own_bytes: u64,
    at: i64,
) -> DiskUsage {
    let all: u64 = trees.iter().map(|t| t.bytes).sum();
    let kept: Vec<&Tree> = trees.iter().filter(|t| t.kept).collect();
    let worktree_bytes = all.saturating_sub(build.1);
    let used = space.total.saturating_sub(space.free);
    DiskUsage {
        at,
        total_bytes: space.total,
        free_bytes: space.free,
        worktrees: u32::try_from(trees.len()).unwrap_or(u32::MAX),
        worktree_bytes,
        kept: u32::try_from(kept.len()).unwrap_or(u32::MAX),
        kept_bytes: kept.iter().map(|t| t.bytes).sum(),
        build_folders: build.0,
        build_bytes: build.1,
        busy_build_bytes: 0,
        agent_bytes,
        own_bytes,
        other_bytes: used
            .saturating_sub(all)
            .saturating_sub(agent_bytes)
            .saturating_sub(own_bytes),
    }
}

impl StorageStatus {
    /// Reads the file; a missing or broken one is the empty status.
    #[must_use]
    pub fn load(state_dir: &Path) -> Self {
        std::fs::read(state_dir.join(FILE_NAME))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    /// # Errors
    /// The file cannot be written.
    pub fn save(&self, state_dir: &Path) -> std::io::Result<()> {
        super::status::write(&state_dir.join(FILE_NAME), self)
    }

    /// The last clean-up of `agent`.
    #[must_use]
    pub fn last(&self, agent: AgentKind) -> Option<Freed> {
        self.agents
            .iter()
            .find(|a| a.agent == agent)
            .map(|a| a.freed)
    }

    /// Records a pass: what is left (`kept`) and what went; agents without removals keep their
    /// last entry.
    pub fn record(&mut self, removed: &[Entry], kept: &[Entry], at: i64) {
        self.measured_at = at;
        self.held = cleanup::usage(kept);
        for agent in cleanup::AGENTS {
            let mine: Vec<&Entry> = removed.iter().filter(|e| e.agent == agent).collect();
            if mine.is_empty() {
                continue;
            }
            let freed = Freed {
                at,
                items: u32::try_from(mine.len()).unwrap_or(u32::MAX),
                bytes: mine.iter().map(|e| e.bytes).sum(),
            };
            self.agents.retain(|a| a.agent != agent);
            self.agents.push(AgentFreed { agent, freed });
        }
    }
}

/// Records a clean-up pass in `storage.json` of `state_dir`.
pub fn record_pass(state_dir: &Path, removed: &[Entry], kept: &[Entry], at: i64) {
    if let Err(err) = update(state_dir, |status| status.record(removed, kept, at)) {
        tracing::debug!(event = "cleanup.storage_status", error = %err, "storage status not saved");
    }
}

/// One agent on the Storage page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct AgentStorage {
    pub agent: AgentKind,
    /// Runs (worktrees) whose data the agent still holds.
    pub runs: u32,
    pub bytes: u64,
    pub last: Option<Freed>,
}

/// The Storage page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StorageOverview {
    /// 0: no clean-up pass ran yet.
    pub measured_at: i64,
    /// Every agent in display order, also those without data.
    pub agents: Vec<AgentStorage>,
    pub build_output: Option<Freed>,
    /// The removal of build output that runs or ran last; `None` before the first.
    pub build_run: Option<BuildRun>,
    /// What fills the worktree root's volume (#970); `None` before the first measurement.
    pub disk: Option<DiskUsage>,
    /// The worktrees with build output, largest first.
    pub copies: Vec<CopyUsage>,
    /// The budget for Gitoodo's own build output; `None` before the first measurement.
    pub budget: Option<BuildBudget>,
    /// A removal of build output the user asked for waits for the dispatcher.
    pub build_pending: bool,
    /// The automatic cleanup (`autoclean`): last run, what other programs hold, suggestions;
    /// `None` before its first pass.
    pub auto: Option<crate::autoclean::status::Overview>,
}

impl From<&StorageStatus> for StorageOverview {
    fn from(status: &StorageStatus) -> Self {
        Self {
            measured_at: status.measured_at,
            agents: cleanup::AGENTS
                .iter()
                .map(|&agent| {
                    let held = status.held.iter().find(|u| u.agent == agent);
                    AgentStorage {
                        agent,
                        runs: held.map_or(0, |u| u.runs),
                        bytes: held.map_or(0, |u| u.bytes),
                        last: status.last(agent),
                    }
                })
                .collect(),
            build_output: status.build_output,
            build_run: status.build_run.clone(),
            disk: status.disk,
            copies: status.copies.clone(),
            budget: status.budget.clone(),
            build_pending: false,
            auto: None,
        }
    }
}

/// The Storage page from `storage.json` and `autoclean.json`.
#[must_use]
pub fn overview(state_dir: &Path) -> StorageOverview {
    let mut overview = StorageOverview::from(&StorageStatus::load(state_dir));
    overview.auto = crate::autoclean::status::overview(state_dir);
    overview.build_pending = super::status::pending(state_dir)
        .iter()
        .any(|r| r.action == super::status::LeftoverAction::BuildOutput);
    overview
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn entry(agent: AgentKind, tree: &str, bytes: u64) -> Entry {
        Entry {
            agent,
            path: PathBuf::from(format!("/h/{tree}/{bytes}")),
            worktree: PathBuf::from(tree),
            bytes,
        }
    }

    #[test]
    fn a_pass_records_what_is_held_and_the_last_removal_per_agent() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(overview(dir.path()).measured_at, 0);
        assert_eq!(overview(dir.path()).agents.len(), 4);
        record_pass(
            dir.path(),
            &[
                entry(AgentKind::ClaudeCode, "/w/a/1", 10),
                entry(AgentKind::ClaudeCode, "/w/a/1", 5),
            ],
            &[entry(AgentKind::Codex, "/w/a/2", 7)],
            2,
        );
        record_pass(dir.path(), &[], &[entry(AgentKind::Codex, "/w/a/2", 7)], 3);
        let view = overview(dir.path());
        assert_eq!(view.measured_at, 3);
        let claude = view.agents[0];
        assert_eq!(claude.agent, AgentKind::ClaudeCode);
        assert_eq!((claude.runs, claude.bytes), (0, 0));
        assert_eq!(
            claude.last,
            Some(Freed {
                at: 2,
                items: 2,
                bytes: 15
            })
        );
        assert_eq!((view.agents[1].runs, view.agents[1].bytes), (1, 7));
        assert_eq!(view.agents[1].last, None);
        assert_eq!(view.agents[2].agent, AgentKind::Gemini);
        assert_eq!(view.disk, None);
    }

    #[test]
    fn the_disk_breaks_down_into_disjoint_parts() {
        let space = super::super::disk::Space {
            free: 100,
            total: 1000,
        };
        let trees = [
            Tree {
                bytes: 300,
                kept: false,
            },
            Tree {
                bytes: 50,
                kept: true,
            },
        ];
        let u = usage(space, &trees, (2, 120), 30, 20, 9);
        assert_eq!((u.worktrees, u.worktree_bytes), (2, 230));
        assert_eq!((u.kept, u.kept_bytes), (1, 50));
        assert_eq!((u.build_folders, u.build_bytes), (2, 120));
        // 900 used: 350 worktrees (build output included), 30 agents, 20 own, 500 others.
        assert_eq!(u.other_bytes, 500);
        assert_eq!(
            u.worktree_bytes + u.build_bytes + u.agent_bytes + u.own_bytes + u.other_bytes,
            900
        );
        // Measured on a filling disk, the parts may exceed what was in use: never below zero.
        let tight = usage(space, &trees, (0, 0), 900, 0, 9);
        assert_eq!(tight.other_bytes, 0);
        // The measurement survives a pass of the agents' clean-up.
        let dir = tempfile::tempdir().unwrap();
        let mut status = StorageStatus {
            disk: Some(u),
            ..StorageStatus::default()
        };
        status.save(dir.path()).unwrap();
        record_pass(dir.path(), &[], &[], 10);
        assert_eq!(overview(dir.path()).disk, Some(u));
        status = StorageStatus::load(dir.path());
        assert_eq!(status.measured_at, 10);
    }

    #[test]
    fn a_removal_of_build_output_shows_its_progress_and_keeps_the_rest() {
        let dir = tempfile::tempdir().unwrap();
        update(dir.path(), |s| s.measured_at = 7).unwrap();
        let mut run = BuildRun {
            started_at: 100,
            ..BuildRun::default()
        };
        update(dir.path(), |s| s.build_run = Some(run.clone())).unwrap();
        assert!(overview(dir.path()).build_run.unwrap().running());
        run.folders = 3;
        run.bytes = 19_000_000_000;
        run.finished_at = 160;
        update(dir.path(), |s| s.build_run = Some(run.clone())).unwrap();
        let shown = overview(dir.path());
        assert_eq!(shown.measured_at, 7, "other fields survive the update");
        let done = shown.build_run.unwrap();
        assert!(!done.running());
        assert_eq!((done.folders, done.bytes), (3, 19_000_000_000));
        // Older files without the field still load.
        std::fs::write(dir.path().join(FILE_NAME), r#"{"measured_at":1}"#).unwrap();
        assert_eq!(overview(dir.path()).build_run, None);
    }

    /// #2533: a repository whose build did not fit started no worker, so nothing replaced its
    /// week-old builds and its issues waited for good; past their time they go, also unmeasured.
    #[test]
    fn expected_builds_past_their_time_are_released_without_a_new_measurement() {
        const GIB: u64 = 1 << 30;
        let mut s = StorageStatus::default();
        let day = 24 * 60 * 60;
        s.note_expected("o/big", "a/o/big#1", 60 * GIB, 0);
        s.note_expected("o/big", "a/o/big#2", 50 * GIB, 0);
        s.note_expected("o/mixed", "a/o/mixed#1", 40 * GIB, 0);
        s.note_expected("o/mixed", "a/o/mixed#2", 10 * GIB, 5 * day);
        s.note_expected("o/fresh", "a/o/fresh#1", 8 * GIB, 6 * day);
        // Within their time nothing changes.
        assert!(s.release_expired(EXPECTED_KEEP_SECS).is_empty());
        assert_eq!(s.expected["o/big"], 55 * GIB);
        // A week and a second later the first builds have had their time.
        let now = EXPECTED_KEEP_SECS + 1;
        assert_eq!(s.release_expired(now), ["o/big", "o/mixed"]);
        assert!(!s.expected.contains_key("o/big"), "counts as unmeasured");
        assert!(!s.expected_at.contains_key("o/big"));
        assert!(!s.expected_copies.contains_key("o/big"));
        assert_eq!(s.expected["o/mixed"], 10 * GIB, "the median of what stays");
        assert_eq!(s.expected["o/fresh"], 8 * GIB);
        assert!(s.release_expired(now).is_empty(), "once");
        // Values of an older way of measuring are left to `note_expected`.
        let mut old = StorageStatus {
            expected_measure: 2,
            ..s.clone()
        };
        assert!(old.release_expired(100 * EXPECTED_KEEP_SECS).is_empty());
    }
}
