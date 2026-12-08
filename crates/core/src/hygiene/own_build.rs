//! The removal of Gitoodo's own build output by phase on one machine (#1418, #1675): the main
//! host's dispatcher for its worktrees and every satellite for its own run the same steps. The
//! order and the rules are [`priority`]; this brings the facts together (the phase of each
//! worktree, its incremental caches, whether a build runs there), carries the removals out and
//! logs every take and every skip with its reason. Before each folder it asks again that the
//! worktree is still in the phase it was planned in and that no build started: the build output
//! of a running worker never goes, its incremental caches only while the disk runs low.

use super::apply::{self, Guard};
use super::priority::{self, Phase, Take, Use, What};
use crate::autoclean::items::Guards;
use crate::autoclean::system::System;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// One of Gitoodo's worktrees with its measured build output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tree {
    /// The issue key of its run.
    pub key: String,
    pub path: PathBuf,
    /// Who uses it, as of the measurement.
    pub used: Use,
    /// Its build output folders (relative) with their size, largest first
    /// ([`apply::measure_build_folders`]).
    pub folders: Vec<(String, u64)>,
}

impl Tree {
    #[must_use]
    pub fn bytes(&self) -> u64 {
        self.folders.iter().map(|(_, b)| b).sum()
    }

    #[must_use]
    pub fn names(&self) -> Vec<String> {
        self.folders.iter().map(|(n, _)| n.clone()).collect()
    }
}

/// How one removal pass runs.
#[derive(Clone, Copy)]
pub struct Pass<'a> {
    /// What may be removed: Gitoodo's worktrees below the root.
    pub guard: Guard<'a>,
    pub sys: &'a dyn System,
    /// The disk runs low: the incremental caches of running workers may go as well.
    pub pressure: bool,
    /// Free bytes up to which those caches go (`disk::cleanup_bounds`).
    pub goal: u64,
    /// The build output of ended runs may go (the caller holds the one removal slot).
    pub ended: bool,
    pub now: i64,
}

/// Measures the build output of `trees` (key, folder, use); worktrees that are not Gitoodo's or
/// cannot be read are left out. Blocking (walks the folders).
#[must_use]
pub fn measure(trees: Vec<(String, PathBuf, Use)>, guard: &Guard<'_>) -> Vec<Tree> {
    trees
        .into_iter()
        .filter_map(|(key, path, used)| {
            let folders = apply::measure_build_folders(&path, guard).ok()?;
            Some(Tree {
                key,
                path,
                used,
                folders,
            })
        })
        .collect()
}

/// Whether a build runs in `tree`: a build tool works there (`autoclean::items::BUILDERS`).
/// Unknown counts as yes.
pub fn building(guards: &mut Guards<'_>, tree: &Path) -> bool {
    guards.builders(&[tree.to_path_buf()]).is_err()
}

/// Logs a build output that stays, with its reason.
pub fn log_kept(key: &str, phase: &str, bytes: u64, why: &str) {
    tracing::info!(
        event = "autoclean.own_skipped",
        issue = %key,
        phase,
        bytes,
        reason = why,
        "Gitoodo's own build output stays"
    );
}

/// Plans and carries out the removal of Gitoodo's own build output in `trees`
/// ([`priority::plan`]): ended runs (only with [`Pass::ended`]), waiting or paused workers, and
/// while the disk runs low the incremental caches of running workers until [`Pass::goal`] bytes
/// are free (`free` reads the volume). `still(key, phase)` says whether a worktree is still in
/// the phase it was planned in; it is asked before every folder. `cleared` hears of every take
/// that freed something. Blocking. Returns the bytes removed per issue.
pub fn clear(
    trees: &[Tree],
    pass: &Pass<'_>,
    still: impl Fn(&str, Phase) -> bool,
    free: impl Fn() -> Option<u64>,
    mut cleared: impl FnMut(&Take, u64, &[String]),
) -> BTreeMap<String, u64> {
    let guards = RefCell::new(Guards::new(pass.sys));
    let mut candidates: Vec<(priority::Candidate, &Tree)> = Vec::new();
    for tree in trees {
        let bytes = tree.bytes();
        if bytes == 0 {
            continue;
        }
        match priority::phase(tree.used) {
            Ok(phase) => {
                let incremental = if phase == Phase::Running
                    && (pass.pressure || bytes >= priority::LARGE_RUNNING_BYTES)
                {
                    priority::incremental_dirs(&tree.path, pass.now)
                        .iter()
                        .map(|d| crate::agent::cleanup::size_of(d))
                        .sum()
                } else {
                    0
                };
                candidates.push((
                    priority::Candidate {
                        key: tree.key.clone(),
                        phase,
                        bytes,
                        incremental,
                        building: building(&mut guards.borrow_mut(), &tree.path),
                    },
                    tree,
                ));
            }
            Err(skip) => log_kept(&tree.key, "held", bytes, skip.name()),
        }
    }
    let list: Vec<priority::Candidate> = candidates.iter().map(|(c, _)| c.clone()).collect();
    let plan = priority::plan(&list, pass.pressure);
    for (key, skip) in &plan.skips {
        let c = list.iter().find(|c| &c.key == key);
        log_kept(
            key,
            c.map_or("", |c| c.phase.name()),
            c.map_or(0, |c| c.bytes),
            skip.name(),
        );
    }
    let mut gone = BTreeMap::new();
    for take in &plan.takes {
        if take.phase == Phase::Ended && !pass.ended {
            log_kept(&take.key, take.phase.name(), take.bytes, "removal-running");
            continue;
        }
        if take.what == What::Incremental
            && !take.large
            && let Some(now_free) = free()
            && now_free >= pass.goal
        {
            log_kept(&take.key, take.phase.name(), take.bytes, "enough-free");
            continue;
        }
        let Some((_, tree)) = candidates.iter().find(|(c, _)| c.key == take.key) else {
            continue;
        };
        let check =
            || still(&take.key, take.phase) && !building(&mut guards.borrow_mut(), &tree.path);
        let result = remove(take.what, &tree.path, &pass.guard, check, pass.now);
        let what = match take.what {
            What::Whole => "build_output",
            What::Incremental => "incremental",
        };
        match result {
            Ok(bytes) if bytes > 0 => {
                cleared(take, bytes, &tree.names());
                tracing::info!(
                    event = "autoclean.own_freed",
                    issue = %take.key,
                    phase = take.phase.name(),
                    what,
                    bytes,
                    "Gitoodo's own build output removed"
                );
                *gone.entry(take.key.clone()).or_insert(0) += bytes;
            }
            Ok(_) => log_kept(&take.key, take.phase.name(), take.bytes, "phase-changed"),
            Err(err) => {
                tracing::warn!(event = "autoclean.own_failed", issue = %take.key, phase = take.phase.name(), what, error = %err, "Gitoodo's own build output not removed");
            }
        }
    }
    gone
}

/// Removes `what` of the worktree at `path`, asking `still` before each folder. Returns the
/// bytes removed.
fn remove(
    what: What,
    path: &Path,
    guard: &Guard<'_>,
    still: impl Fn() -> bool,
    now: i64,
) -> Result<u64, String> {
    match what {
        What::Whole => {
            apply::remove_build_output_while(path, guard, still, |_| {}).map(|(_, bytes)| bytes)
        }
        What::Incremental => {
            let mut bytes = 0;
            for dir in priority::incremental_dirs(path, now) {
                if !still() {
                    break;
                }
                let size = crate::agent::cleanup::size_of(&dir);
                std::fs::remove_dir_all(&dir)
                    .map_err(|e| format!("cannot remove {}: {e}", dir.display()))?;
                bytes += size;
            }
            Ok(bytes)
        }
    }
}
