//! Repo hygiene of the dispatcher (#771): reconcile rounds over every checkout Gitoodo uses and
//! the satellites' worktrees, the user's decisions on leftovers, the disk guard, stale remote
//! branches, git maintenance and the temp sweep. The decisions live in
//! `gitoodo_core::hygiene`; this module brings in leases, workers and the forge, and logs every
//! action as a `cleanup` step.

use super::{Dispatcher, GitAccess, home, now_secs, parse_key, short_name};
use gitoodo_core::agent::cleanup::{self as agent_cleanup, Homes};
use gitoodo_core::answer_lock::ItemTurn;
use gitoodo_core::dispatcher_rpc::{HygieneScope, Reply as SatReply, Request as SatRequest};
use gitoodo_core::hygiene::apply::{self, Guard};
use gitoodo_core::hygiene::engine::{self, Order};
use gitoodo_core::hygiene::plan::{self, Action, IssueState, Why};
use gitoodo_core::hygiene::scan::{self, Found, Options, canon};
use gitoodo_core::hygiene::status::{
    self, Blocked, DiskState, HygieneStatus, Leftover, LeftoverAction, Saved, UnlinkedFile,
};
use gitoodo_core::hygiene::{
    disk, low, maint, marker, nudge, own_build, priority, remote, storage, temp,
};
use gitoodo_core::logging::run::{RunRef, Step};
use gitoodo_core::orchestration::Target;
use gitoodo_core::orchestration::config::{Config, Rule};
use gitoodo_core::orchestration::dispatch::lease::{LeaseStore, issue_key};
use gitoodo_core::orchestration::dispatch::worktree;
use gitoodo_core::service_rpc::Flag;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

/// Time between two disk readings (#970): a statfs call per watched volume, cheap enough to
/// pause the workers well before a filling disk runs full.
pub(crate) const DISK_EVERY: std::time::Duration = std::time::Duration::from_secs(15);
/// Seconds between two measurements of what fills the disk (#970): they walk the worktrees.
const USAGE_EVERY_SECS: i64 = 15 * 60;
/// The same while the disk runs low: the running workers' reminders follow it.
const USAGE_LOW_EVERY_SECS: i64 = 10 * 60;
/// Seconds between two remote branch rounds.
const REMOTE_EVERY_SECS: i64 = 3600;
/// Seconds between two maintenance rounds.
const MAINT_EVERY_SECS: i64 = 6 * 3600;
/// Pause between two remote branch deletions (rate limit).
const REMOTE_PAUSE_MS: u64 = 1000;

/// What the hygiene remembers between rounds.
#[derive(Default)]
pub(super) struct State {
    /// Unix seconds of the last measurement of what fills the disk (#970); 0 forces the next.
    usage_at: AtomicI64,
    last_remote: AtomicI64,
    last_state: AtomicI64,
    closed_since: std::sync::Mutex<BTreeMap<String, i64>>,
    last_maint: AtomicI64,
    remote_deleted: AtomicU32,
    /// A removal of build output runs on its own task; a second one waits for it.
    build_busy: Arc<AtomicBool>,
    /// A measurement of what fills the disk runs on its own task (it walks every worktree).
    measuring: Arc<AtomicBool>,
    /// Unix seconds of the last removal of build output Gitoodo started because the disk ran
    /// low; 0 before the first.
    auto_at: AtomicI64,
    /// Seconds after `auto_at` before the next such pass ([`low::next_gap`]); 0: the regular gap.
    auto_gap: Arc<AtomicI64>,
    /// Passes for a low disk in a row that found nothing to free.
    auto_misses: Arc<AtomicU32>,
    unlinked_files: Arc<Mutex<Vec<UnlinkedFile>>>,
    /// Bytes the pass for a low disk should free: up to its goal (`disk::cleanup_bounds`).
    low_need: AtomicU64,
    /// Free bytes that goal stands for.
    low_goal: AtomicU64,
    /// The repositories whose ready issues wait because their build does not fit here (#1804),
    /// as of the last round: the pass frees up to their smallest build ([`low::build_goal`]).
    build_waits: std::sync::Mutex<BTreeSet<String>>,
    /// The issues with a worker here at the last reconcile round: when one ended, the round
    /// measures at once, so its build output goes right away (#1418).
    ran: std::sync::Mutex<BTreeSet<String>>,
    /// A removal freed space: the next tick reads the disk at once, so the warning, the guard
    /// and the storage page see the new free space without waiting for the 15-second reading.
    read_disk: Arc<AtomicBool>,
    /// A lasting full disk or build budget of this machine asked for its remedy (#2533,
    /// `host_wait::Remedy::FreeSpace`): the next disk reading runs one pass past the back-off.
    remedy_due: AtomicBool,
}

/// Why build output is removed.
#[derive(Debug, Clone, PartialEq, Eq)]
enum BuildWhy {
    /// The user asked in Settings › Storage: every worktree without a worker.
    Asked,
    /// The disk runs low: every worktree without a worker, before workers are held back.
    Low,
    /// Leftovers of closed or merged issues, by issue key.
    Finished(BTreeSet<String>),
}

impl BuildWhy {
    const fn auto(&self) -> bool {
        !matches!(self, Self::Asked)
    }

    /// Whether the page shows the removal from its start, before it removed anything.
    const fn shown_from_start(&self) -> bool {
        matches!(self, Self::Asked | Self::Low)
    }

    const fn name(&self) -> &'static str {
        match self {
            Self::Asked => "asked",
            Self::Low => "disk_low",
            Self::Finished(_) => "issue_finished",
        }
    }
}

/// One worktree whose build output goes: its issue key and folder.
struct BuildTarget {
    key: String,
    path: PathBuf,
}

/// A measurement of what fills the disk (#970), run off the main loop: it walks every worktree,
/// which takes minutes on a disk full of build output. Afterwards it removes Gitoodo's own build
/// output by its phase (#1418, [`priority`]): that of ended runs, of waiting or paused workers,
/// and while the disk runs low the incremental caches of running workers.
struct UsageJob {
    root: PathBuf,
    prefix: String,
    trees: Vec<TreeIn>,
    state_dir: PathBuf,
    lease_file: PathBuf,
    busy: Arc<AtomicBool>,
    hub: Arc<super::Hub>,
    /// Set once Gitoodo removed build output (`State::read_disk`).
    read_disk: Arc<AtomicBool>,
    /// The one removal of build output at a time (`State::build_busy`): ended runs go only when
    /// the job gets it, or when a removal that already holds it runs this job ([`Self::inside`]).
    build_busy: Arc<AtomicBool>,
    /// Run by a removal of build output, which removed the ended runs already.
    inside: bool,
    /// Cap on Gitoodo's own build output from the file (`dispatch.build_budget_gb`, 0: none).
    budget_gib: u64,
    /// Free bytes the pass this job runs in frees up to (`State::low_goal`), 0 outside one:
    /// below it the incremental caches of running workers may go too, also when the disk is not
    /// low yet but a build that waits needs the room.
    goal: u64,
}

/// One worktree to measure: its folder, whether it is a kept leftover, its issue and who uses it.
struct TreeIn {
    path: PathBuf,
    kept: bool,
    key: Option<String>,
    used: storage::CopyUse,
    /// Its worker ended and the restart waits for a host (`Dispatcher::deferred`): nothing runs
    /// in it.
    parked: bool,
}

/// The build output found in one worktree: its folders (relative) with their size, largest
/// first.
struct Measured {
    key: Option<String>,
    path: PathBuf,
    used: storage::CopyUse,
    /// See [`TreeIn::parked`].
    parked: bool,
    folders: Vec<(String, u64)>,
}

impl Measured {
    fn bytes(&self) -> u64 {
        self.folders.iter().map(|(_, b)| b).sum()
    }

    fn names(&self) -> Vec<String> {
        self.folders.iter().map(|(n, _)| n.clone()).collect()
    }
}

/// The worktree root's volume for [`nudge`], from the hub's last disk reading.
fn nudge_disk(hub: &super::Hub) -> Option<nudge::Disk> {
    let report = hub.disk_report()?;
    let volume = report
        .volumes
        .iter()
        .find(|v| v.roles.contains(&disk::Role::Worktrees))?;
    Some(nudge::Disk {
        free: volume.free_bytes?,
        low: volume.low_bytes,
    })
}

/// Most folders per worktree the Storage page names.
const COPY_FOLDERS: usize = 3;

/// The worktrees with build output for the Storage page, largest first, with what their workers
/// were told.
fn copies_of(measured: &[Measured], hub: &super::Hub) -> Vec<storage::CopyUsage> {
    let mut copies: Vec<storage::CopyUsage> = measured
        .iter()
        .filter_map(|m| {
            let note = m
                .key
                .as_deref()
                .filter(|_| m.used == storage::CopyUse::Worker)
                .and_then(|k| hub.note_state(k))
                .unwrap_or_default();
            // A worker whose build output Gitoodo removed stays listed with what went.
            if m.bytes() == 0 && note.cleared.0 == 0 {
                return None;
            }
            let (repo, number) = m
                .key
                .as_deref()
                .and_then(parse_key)
                .map_or((String::new(), 0), |(_, repo, n)| (repo, n));
            Some(storage::CopyUsage {
                repo,
                number,
                build_bytes: m.bytes(),
                build_folders: u32::try_from(m.folders.len()).unwrap_or(u32::MAX),
                folders: m.names().into_iter().take(COPY_FOLDERS).collect(),
                used: m.used,
                reminded_at: note.typed_at,
                reminder_pending: note.pending,
                cleared_bytes: note.cleared.0,
                cleared_at: note.cleared.1,
            })
        })
        .collect();
    copies.sort_by_key(|c| std::cmp::Reverse(c.build_bytes));
    copies
}

/// The build output each working copy in `measured` holds, merged into what was seen before: the
/// expected build of a new worker in its repository ([`priority::expected`], the median of the
/// copies' largest builds, #1804). Builds past their time go from every repository, measured now
/// or not (#2533); returns the repositories that lost one.
fn expected_builds(
    measured: &[Measured],
    status: &mut storage::StorageStatus,
    at: i64,
) -> Vec<String> {
    for m in measured {
        let Some(key) = m.key.as_deref() else {
            continue;
        };
        let Some((_, repo, _)) = parse_key(key) else {
            continue;
        };
        status.note_expected(&repo, key, m.bytes(), at);
    }
    status.release_expired(at)
}

/// Who uses a measured worktree, for [`priority::phase`]: a worker that left meanwhile counts as
/// held until the next measurement. A restart that waits for a host counts as a paused worker:
/// it often waits for the very space its build output holds, and held it would never go
/// (#2574).
fn use_of(hub: &super::Hub, m: &Measured) -> priority::Use {
    match m.used {
        storage::CopyUse::Free => priority::Use::Free,
        storage::CopyUse::Held if m.parked => priority::Use::Worker(priority::Worker {
            frozen: true,
            ..priority::Worker::default()
        }),
        storage::CopyUse::Held => priority::Use::Held,
        storage::CopyUse::Worker => m
            .key
            .as_deref()
            .and_then(|k| hub.worker_facts(k))
            .map_or(priority::Use::Held, priority::Use::Worker),
    }
}

impl UsageJob {
    /// Walks the worktrees and stores the result, reminds the running workers whose build
    /// output piles up and removes Gitoodo's own build output by its phase; frees `busy` at the
    /// end. Returns the bytes removed.
    async fn run(self) -> u64 {
        let Self {
            root,
            prefix,
            trees,
            state_dir,
            lease_file,
            busy,
            hub,
            read_disk,
            build_busy,
            inside,
            budget_gib,
            goal,
        } = self;
        let (state, walk_root, walk_prefix) = (state_dir.clone(), root.clone(), prefix.clone());
        let at = now_secs();
        let measured = super::chores::LocalIo::Filesystem
            .blocking(move || measure_usage(&walk_root, &walk_prefix, &trees, &state, at))
            .await
            .ok()
            .flatten();
        let Some((usage, measured)) = measured else {
            busy.store(false, Ordering::SeqCst);
            return 0;
        };
        remind_workers(&hub, &measured);
        let copies = copies_of(&measured, &hub);
        let own = usage.build_bytes.saturating_add(usage.busy_build_bytes);
        let mut released = Vec::new();
        if let Err(err) = storage::update(&state_dir, |s| {
            s.disk = Some(usage);
            s.copies = copies;
            released = expected_builds(&measured, s, at);
            let cap = priority::budget(budget_gib);
            let b = s.budget.get_or_insert_default();
            b.bytes = if cap == priority::NO_CAP { 0 } else { cap };
            b.used = own;
        }) {
            tracing::debug!(event = "dispatch.cleanup_status", error = %err, "storage status not saved");
        }
        if !released.is_empty() {
            // The next round judges the room with what stays (#2533).
            tracing::info!(
                event = "dispatch.expected_build_released",
                repos = ?released,
                "expected builds older than a week released; no measurement would have replaced them"
            );
        }
        // Ended runs need the one removal slot (a removal of build output may run them now);
        // inside such a removal they went already.
        let ended = !inside && !build_busy.swap(true, Ordering::SeqCst);
        let ctx = Own {
            hub: Arc::clone(&hub),
            root: root.clone(),
            prefix: prefix.clone(),
            state_dir: state_dir.clone(),
            lease_file,
            goal,
        };
        let gone = ctx.clear(&measured, ended).await;
        // Own sessions and the worktrees agents added below the root, idle for long, with the
        // same removal slot.
        let idle = if ended {
            idle_pass(&hub, &root, &prefix, &state_dir).await
        } else {
            0
        };
        if ended {
            build_busy.store(false, Ordering::SeqCst);
        }
        if idle > 0 {
            note_freed(&state_dir, now_secs(), idle, false);
            read_disk.store(true, Ordering::SeqCst);
            if hub.disk_cleanup().running {
                hub.update_cleanup(|c| c.freed_bytes = c.freed_bytes.saturating_add(idle));
            }
        }
        let freed: u64 = gone.values().sum();
        if freed > 0 {
            note_freed(&state_dir, now_secs(), freed, false);
            read_disk.store(true, Ordering::SeqCst);
            // Part of the clean-up for the low disk the app reports.
            if hub.disk_cleanup().running {
                hub.update_cleanup(|c| c.freed_bytes = c.freed_bytes.saturating_add(freed));
            }
            let remeasured: Vec<Measured> = measured
                .into_iter()
                .map(|mut m| {
                    if let Some(bytes) = m.key.as_ref().and_then(|k| gone.get(k)) {
                        // What stayed (a worker woke up halfway) shows at the next walk.
                        let mut left = *bytes;
                        m.folders.retain_mut(|(_, b)| {
                            let took = (*b).min(left);
                            left -= took;
                            *b -= took;
                            *b > 0
                        });
                    }
                    m
                })
                .collect();
            let copies = copies_of(&remeasured, &hub);
            let busy_gone: u64 = remeasured
                .iter()
                .filter(|m| m.used != storage::CopyUse::Free)
                .filter_map(|m| m.key.as_ref().and_then(|k| gone.get(k)))
                .sum();
            // The free space read again, not the removal added to the reading before it: other
            // writers (running builds) and the file system decide what is free now.
            let free_now = gitoodo_core::hygiene::disk::space(&root).map(|s| s.free);
            let _ = storage::update(&state_dir, |s| {
                s.copies = copies;
                if let Some(disk) = s.disk.as_mut() {
                    let free_gone = freed.saturating_sub(busy_gone);
                    disk.busy_build_bytes = disk.busy_build_bytes.saturating_sub(busy_gone);
                    disk.build_bytes = disk.build_bytes.saturating_sub(free_gone);
                    disk.worktree_bytes = disk.worktree_bytes.saturating_sub(busy_gone);
                    disk.free_bytes =
                        free_now.unwrap_or_else(|| disk.free_bytes.saturating_add(freed));
                }
                if let Some(b) = s.budget.as_mut() {
                    b.used = b.used.saturating_sub(freed);
                }
            });
        }
        busy.store(false, Ordering::SeqCst);
        freed.saturating_add(idle)
    }
}

/// Removes the build output of own sessions' worktrees and of the other worktrees agents added
/// below the worktree root once they sat idle ([`idle_build`], setting
/// `session_build_idle_hours`); a session whose build output went shows it on its tile. Returns
/// the bytes removed.
async fn idle_pass(hub: &super::Hub, root: &Path, prefix: &str, state_dir: &Path) -> u64 {
    use gitoodo_core::agent::live::LiveState;
    use gitoodo_core::hygiene::idle_build::{self, Agent};
    use gitoodo_core::own_session::{self, OwnSession};
    let settings = gitoodo_core::paths::config_dir()
        .map(|d| gitoodo_core::autoclean::status::Settings::load(&d))
        .unwrap_or_default();
    if settings.disabled {
        return 0;
    }
    let pressure = nudge_disk(hub).is_some_and(|d| d.low > 0 && d.free < 2 * d.low);
    let Some(idle) = idle_build::idle_secs(settings.session_build_idle_hours, pressure) else {
        return 0;
    };
    let (walk_root, walk_prefix) = (root.to_path_buf(), prefix.to_owned());
    let extras: Vec<idle_build::Extra> = super::chores::LocalIo::Filesystem
        .blocking(move || idle_build::extras(&walk_root, &walk_prefix))
        .await
        .unwrap_or_default()
        .into_iter()
        .filter(|e| {
            !settings
                .exclude
                .iter()
                .any(|x| canon(&e.path).starts_with(canon(x)))
        })
        .collect();
    if extras.is_empty() {
        return 0;
    }
    // What each session's host says, asked once: a host that does not answer has ended.
    let dir = own_session::dir(state_dir);
    let mut agents: Vec<(PathBuf, String, Agent)> = Vec::new();
    for session in OwnSession::load_all(&dir) {
        let cwd = canon(&session.cwd);
        if !extras.iter().any(|e| canon(&e.path) == cwd) {
            continue;
        }
        let agent = match gitoodo_core::worker_host_client::info(&session.socket).await {
            Some(info) if !info.exited && info.live == Some(LiveState::Working) => Agent::Working,
            Some(info) if !info.exited => Agent::Quiet {
                silent_secs: info.silent_ms.map(|ms| ms / 1000),
            },
            _ => Agent::None,
        };
        agents.push((cwd, session.id, agent));
    }
    let (root, prefix) = (root.to_path_buf(), prefix.to_owned());
    super::chores::LocalIo::Filesystem.blocking(move || {
        let host = gitoodo_core::autoclean::system::Host;
        let pass = idle_build::Pass {
            guard: Guard {
                root: &root,
                prefix: &prefix,
            },
            sys: &host,
            idle,
            now: now_secs(),
        };
        let freed = idle_build::clear(&extras, &pass, |path| {
            let path = canon(path);
            // Two sessions in one worktree: the busiest counts.
            agents
                .iter()
                .filter(|(cwd, _, _)| *cwd == path)
                .map(|(_, _, a)| *a)
                .max_by_key(|a| match a {
                    Agent::None => 0,
                    Agent::Quiet { .. } => 1,
                    Agent::Working => 2,
                })
                .unwrap_or(Agent::None)
        });
        let now = now_secs();
        for f in &freed {
            let path = canon(&f.path);
            for (_, id, _) in agents.iter().filter(|(cwd, _, _)| *cwd == path) {
                if let Err(err) = own_session::note_build_cleared(&dir, id, f.bytes, now) {
                    tracing::debug!(event = "autoclean.idle_note", error = %err, "session not told");
                }
            }
        }
        freed.iter().map(|f| f.bytes).sum()
    })
    .await
    .unwrap_or_default()
}

/// Takes a removal of Gitoodo's own build output into what the Storage page counts for the last
/// 24 hours (`autoclean::status::State::recent`): by itself, or on the person's request.
fn note_freed(state_dir: &Path, at: i64, bytes: u64, asked: bool) {
    if bytes == 0 {
        return;
    }
    if let Err(err) = gitoodo_core::autoclean::status::update(state_dir, |s| {
        s.note(at, bytes, gitoodo_core::autoclean::status::OWN_BUILD, asked);
    }) {
        tracing::debug!(event = "dispatch.cleanup_status", error = %err, "freed bytes not noted");
    }
}

/// What the removal of Gitoodo's own build output by phase works with.
struct Own {
    hub: Arc<super::Hub>,
    root: PathBuf,
    prefix: String,
    state_dir: PathBuf,
    lease_file: PathBuf,
    /// The goal of the pass this runs in ([`UsageJob::goal`]), 0 outside one.
    goal: u64,
}

impl Own {
    /// Plans and carries out the removal of Gitoodo's own build output
    /// ([`own_build::clear`]): ended runs (only with `ended`, the removal slot held), waiting or
    /// paused workers, and while the disk runs low the incremental caches of running workers
    /// until the volume has enough free again. Every take and every skip is logged; a waiting
    /// worker whose build output went is told at its next turn end. Returns the bytes removed
    /// per issue.
    async fn clear(&self, measured: &[Measured], ended: bool) -> BTreeMap<String, u64> {
        let disk = nudge_disk(&self.hub);
        let (start, goal) = disk.map_or((0, 0), |d| disk::cleanup_bounds(d.low));
        // A pass for builds that wait frees up to their goal, which may lie above the low
        // disk's: the same pressure below it (#1804).
        let pressure = disk.is_some_and(|d| {
            (d.low > 0 && d.free < start) || (self.goal > 0 && d.free < self.goal)
        });
        let goal = goal.max(self.goal);
        let trees: Vec<own_build::Tree> = measured
            .iter()
            .filter_map(|m| {
                Some(own_build::Tree {
                    key: m.key.clone()?,
                    path: m.path.clone(),
                    used: use_of(&self.hub, m),
                    folders: m.folders.clone(),
                })
            })
            .collect();
        let (hub, root, prefix) = (
            Arc::clone(&self.hub),
            self.root.clone(),
            self.prefix.clone(),
        );
        let (lease_file, state_dir) = (self.lease_file.clone(), self.state_dir.clone());
        super::chores::LocalIo::Filesystem
            .blocking(move || {
                let host = gitoodo_core::autoclean::system::Host;
                let pass = own_build::Pass {
                    guard: Guard {
                        root: &root,
                        prefix: &prefix,
                    },
                    sys: &host,
                    pressure,
                    goal,
                    ended,
                    now: now_secs(),
                };
                let still = |key: &str, phase: priority::Phase| match phase {
                    priority::Phase::Ended => !taken(&hub, &lease_file, &state_dir, key),
                    _ => hub
                        .worker_facts(key)
                        .and_then(|w| priority::phase(priority::Use::Worker(w)).ok())
                        .is_some_and(|p| p == phase),
                };
                let cleared = |take: &priority::Take, bytes: u64, names: &[String]| {
                    if take.phase != priority::Phase::Ended {
                        let line = match take.what {
                            priority::What::Whole => nudge::cleared(bytes, names),
                            priority::What::Incremental if take.large => {
                                nudge::trimmed_large(bytes)
                            }
                            priority::What::Incremental => nudge::trimmed(bytes),
                        };
                        hub.note_cleared(&take.key, bytes, line, now_secs());
                    }
                };
                own_build::clear(
                    &trees,
                    &pass,
                    still,
                    || disk::space(&root).map(|s| s.free),
                    cleared,
                )
            })
            .await
            .unwrap_or_default()
    }
}

/// Queues a reminder for every running worker here whose build output is due one
/// ([`nudge::due`]).
fn remind_workers(hub: &super::Hub, measured: &[Measured]) {
    let disk = nudge_disk(hub);
    let now = now_secs();
    for item in measured {
        let Some(key) = item.key.as_deref() else {
            continue;
        };
        if item.used != storage::CopyUse::Worker {
            continue;
        }
        let bytes = item.bytes();
        if let Some(why) = hub.remind_build(key, bytes, &item.names(), disk, now) {
            tracing::info!(
                event = "dispatch.worker_build_reminder",
                issue = %key,
                bytes,
                folders = item.folders.len(),
                why = why.name(),
                free_bytes = disk.map_or(0, |d| d.free),
                "build output piles up; the worker is reminded at its next turn end"
            );
        }
    }
}

/// A removal of build output (#971), run off the main loop so the dispatcher keeps placing and
/// watching workers while gigabytes go; its progress lands in `storage.json`.
struct BuildJob {
    why: BuildWhy,
    targets: Vec<BuildTarget>,
    /// Orphan folders below the root (#1901): their build output goes, the rest waits for its
    /// backup or for the person.
    orphans: Vec<PathBuf>,
    root: PathBuf,
    prefix: String,
    state_dir: PathBuf,
    lease_file: PathBuf,
    hub: Arc<super::Hub>,
    busy: Arc<AtomicBool>,
    /// Set once the removal freed something (`State::read_disk`).
    read_disk: Arc<AtomicBool>,
    /// The measurement afterwards; `None` when one runs already.
    usage: Option<UsageJob>,
    /// For a low disk: the automatic cleanup after the build output (caches, temp files …),
    /// part of the same pass and of the same total.
    low_pass: Option<super::autoclean::LowPass>,
    unlinked_files: Arc<Mutex<Vec<UnlinkedFile>>>,
    /// Where the wait before the next pass for a low disk goes (`State::auto_gap`) and the
    /// passes in a row that found nothing (`State::auto_misses`).
    auto_gap: Arc<AtomicI64>,
    auto_misses: Arc<AtomicU32>,
}

/// Whether a worker took `key` since the removal was planned: a lease (an unreadable lease file
/// counts as one), a running worker, or the person's own session in the issue's worktree.
fn taken(hub: &super::Hub, lease_file: &Path, state_dir: &Path, key: &str) -> bool {
    hub.is_running(key)
        || LeaseStore::load(lease_file).map_or(true, |store| store.get(key).is_some())
        || gitoodo_core::own_session::manual_issues(&gitoodo_core::own_session::dir(state_dir))
            .contains(key)
}

/// Stores the progress of a removal of build output.
fn record_run(state_dir: &Path, run: &storage::BuildRun) {
    if let Err(err) = storage::update(state_dir, |s| s.build_run = Some(run.clone())) {
        tracing::debug!(event = "dispatch.cleanup_status", error = %err, "storage status not saved");
    }
}

impl BuildJob {
    /// Removes the build output of the orphan folders ([`Self::orphans`], #1901).
    async fn orphan_build_output(&self, run: &mut storage::BuildRun) {
        for path in &self.orphans {
            let (root, prefix, path) = (self.root.clone(), self.prefix.clone(), path.clone());
            let shown = path.display().to_string();
            let result = super::chores::LocalIo::Filesystem
                .blocking(move || {
                    let guard = Guard {
                        root: &root,
                        prefix: &prefix,
                    };
                    apply::remove_orphan_build_output(&path, &guard)
                })
                .await
                .unwrap_or_else(|e| Err(e.to_string()));
            match result {
                Ok((n, b)) if n > 0 => {
                    run.folders += n;
                    run.bytes += b;
                    record_run(&self.state_dir, run);
                    tracing::info!(event = "dispatch.cleanup_orphan_build_output", path = %shown, folders = n, bytes = b, why = self.why.name(), "build output of an orphan folder removed");
                }
                Ok(_) => {}
                Err(err) => {
                    tracing::info!(event = "dispatch.cleanup_orphan_kept", path = %shown, reason = %err, "orphan folder left alone");
                }
            }
        }
    }

    async fn remove_target_builds(&self, run: &mut storage::BuildRun) {
        for target in &self.targets {
            if taken(&self.hub, &self.lease_file, &self.state_dir, &target.key) {
                own_build::log_kept(&target.key, "ended", 0, "held");
                continue;
            }
            let (root, prefix, path, state) = (
                self.root.clone(),
                self.prefix.clone(),
                target.path.clone(),
                self.state_dir.clone(),
            );
            let mut shown = run.clone();
            let result = super::chores::LocalIo::Filesystem
                .blocking(move || {
                    let guard = Guard {
                        root: &root,
                        prefix: &prefix,
                    };
                    apply::remove_build_output_with(&path, &guard, |size| {
                        shown.folders += 1;
                        shown.bytes += size;
                        record_run(&state, &shown);
                    })
                })
                .await
                .unwrap_or_else(|e| Err(e.to_string()));
            match result {
                Ok((n, b)) => {
                    run.folders += n;
                    run.bytes += b;
                    if n > 0 {
                        tracing::info!(event = "dispatch.cleanup_build_output", issue = %target.key, folders = n, bytes = b, why = self.why.name(), "build output removed");
                        tracing::info!(
                            event = "autoclean.own_freed",
                            issue = %target.key,
                            phase = "ended",
                            what = "build_output",
                            bytes = b,
                            "Gitoodo's own build output removed"
                        );
                    }
                }
                Err(err) => {
                    run.failed += 1;
                    run.error.get_or_insert_with(|| err.clone());
                    tracing::warn!(event = "dispatch.cleanup_failed", issue = %target.key, error = %err, "build output not removed");
                }
            }
        }
    }

    async fn unlinked_pass(&self, pass: &super::autoclean::LowPass) -> u64 {
        let volume = pass.volume.clone();
        let config_dir = pass.config_dir.clone();
        let state_dir = self.state_dir.clone();
        let lease = self.lease_file.clone();
        let hub = Arc::clone(&self.hub);
        let result = tokio::task::spawn_blocking(move || {
            crate::unlinked_files::pressure(&volume, false, |issue, path| {
                use gitoodo_core::autoclean::{guard, status::Settings};
                let rules = Settings::load(&config_dir);
                !rules.disabled
                    && path.map_or(rules.exclude.is_empty(), |path| {
                        !guard::excluded(path, &rules.exclude)
                    })
                    && !taken(&hub, &lease, &state_dir, issue)
            })
        })
        .await;
        let Ok((freed, found)) = result else { return 0 };
        *self
            .unlinked_files
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = found;
        freed
    }

    async fn run(self) {
        let started = now_secs();
        let auto = self.why.auto();
        let mut run = storage::BuildRun {
            started_at: started,
            auto,
            ..storage::BuildRun::default()
        };
        // The app shows the user's removal and one for a low disk from their start: a request
        // the user makes meanwhile waits for it, and the page says what runs instead of "not
        // started". The small ones for finished issues show once they remove something. An
        // automatic one that finds nothing gives the page its previous run back.
        let previous = storage::StorageStatus::load(&self.state_dir).build_run;
        if self.why.shown_from_start() {
            record_run(&self.state_dir, &run);
        }
        self.remove_target_builds(&mut run).await;
        self.orphan_build_output(&mut run).await;
        run.finished_at = now_secs().max(started);
        tracing::info!(
            event = "dispatch.build_output_done",
            why = self.why.name(),
            folders = run.folders,
            bytes = run.bytes,
            failed = run.failed,
            seconds = run.finished_at - started,
            "removal of build output finished"
        );
        // An automatic pass that found nothing leaves the page and the measurement as they were.
        let shown = !auto || run.folders > 0 || run.failed > 0;
        let saved = if shown {
            storage::update(&self.state_dir, |s| {
                s.build_output = Some(storage::Freed {
                    at: run.finished_at,
                    items: run.folders,
                    bytes: run.bytes,
                });
                s.build_run = Some(run.clone());
            })
        } else {
            storage::update(&self.state_dir, |s| s.build_run.clone_from(&previous))
        };
        if let Err(err) = saved {
            tracing::warn!(event = "dispatch.cleanup_status", error = %err, "storage status not saved");
        }
        note_freed(&self.state_dir, run.finished_at, run.bytes, !auto);
        // For a low disk, check unlinked files after removing ended runs' build output. The
        // measurement then removes the build output of waiting or paused workers and the
        // incremental caches of running ones (#1418), followed by automatic cleanup (tool caches, temp
        // files), still within this pass: one rate limit, one total. Then the pass is done: the
        // next disk reading (at once) settles it, so the app tells the user only with the free
        // space after it.
        let low = self.why == BuildWhy::Low;
        let unlinked = if let Some(pass) = &self.low_pass {
            self.unlinked_pass(pass).await
        } else {
            0
        };
        let mut usage = self.usage;
        let mut own = 0;
        if low && let Some(mut job) = usage.take() {
            job.inside = true;
            job.goal = self.low_pass.as_ref().map_or(0, |p| p.goal);
            own = job.run().await;
        }
        let outcome = match self.low_pass {
            Some(mut pass) if low => {
                pass.need = pass
                    .need
                    .saturating_sub(run.bytes.saturating_add(own).saturating_add(unlinked));
                Some(pass.run().await)
            }
            _ => None,
        };
        let more = outcome
            .map_or(0, |o| o.freed)
            .saturating_add(own)
            .saturating_add(unlinked);
        if more > 0 {
            tracing::info!(
                event = "dispatch.auto_cleanup_more",
                bytes = more,
                "the automatic cleanup freed more for the low disk"
            );
        }
        if let Some(o) = outcome {
            // A disk that stays low is worked on again soon, escalating (#1445).
            let misses = self.auto_misses.load(Ordering::Relaxed);
            let (wait, misses) =
                low::next_gap(misses, run.bytes.saturating_add(more), o.busy, o.reached);
            self.auto_gap.store(wait, Ordering::Relaxed);
            self.auto_misses.store(misses, Ordering::Relaxed);
            tracing::info!(
                event = "dispatch.auto_cleanup_next",
                freed = run.bytes.saturating_add(more),
                reached = o.reached,
                busy = o.busy,
                misses,
                next_in_secs = wait,
                "pass for the low disk ended"
            );
        }
        if low {
            let freed = run.bytes.saturating_add(more);
            // A pass whose removals failed and that freed nothing is the person's to hear of.
            let failed = freed == 0 && run.failed > 0;
            self.hub.update_cleanup(|c| {
                c.at = run.finished_at;
                c.freed_bytes = freed;
                c.failed = failed;
                c.reread = true;
            });
        }
        if run.bytes > 0 || more > 0 || low {
            self.read_disk.store(true, Ordering::SeqCst);
        }
        // The measurement afterwards also reminds the running workers of their build output
        // and removes that of waiting ones (for a low disk it ran above already).
        match usage {
            Some(mut job) if shown => {
                job.inside = true;
                job.run().await;
            }
            Some(job) => job.busy.store(false, Ordering::SeqCst),
            None => {}
        }
        self.busy.store(false, Ordering::SeqCst);
    }
}

/// One checkout Gitoodo uses for a configured repo.
struct Copy {
    path: PathBuf,
    account: String,
    repo: String,
}

/// Where Gitoodo's worktrees and branches are, from the config.
struct Where {
    root: PathBuf,
    clone_root: PathBuf,
    prefix: String,
    /// The target branch of each checkout (canonical path), determined per repository
    /// ([`gitoodo_core::repo_branches`], #2712); see [`Self::with_bases`].
    bases: BTreeMap<PathBuf, String>,
}

impl Where {
    fn of(config: &Config) -> Self {
        let d = &config.dispatch;
        Self {
            root: worktree::expand_home(&d.worktree_root, &home()),
            clone_root: worktree::expand_home(&d.clone_root, &home()),
            prefix: d.branch_prefix.clone(),
            bases: BTreeMap::new(),
        }
    }

    /// Takes the target branch of every copy whose repository has a target in `targets`.
    /// A copy without one (the forge does not answer, an empty repository) is judged against
    /// what its clone records as the remote's default branch, else nothing is judged merged.
    async fn with_bases(mut self, copies: &[Copy], targets: &[Target]) -> Self {
        for copy in copies {
            let Some(target) = targets
                .iter()
                .find(|t| t.config.account_id == copy.account && t.repo.full_name == copy.repo)
            else {
                continue;
            };
            if let Some(base) = target.target_branch().await {
                self.bases.insert(canon(&copy.path), base);
            }
        }
        self
    }

    /// The branch `checkout`'s work is measured against (empty: unknown).
    fn base_of(&self, checkout: &Path) -> String {
        Options {
            root: &self.root,
            prefix: &self.prefix,
            bases: &self.bases,
        }
        .base_of(checkout)
    }

    /// The scan of `paths` and the worktree root ([`engine::collect`]) on a blocking thread: it
    /// runs git in every worktree, seconds to tens of seconds with many of them, and the
    /// cleanup runs in the main loop's task (#2105), so a scan there held up every arm.
    async fn collect(&self, paths: Vec<PathBuf>) -> (Vec<Found>, Vec<String>) {
        let (root, prefix, bases) = (self.root.clone(), self.prefix.clone(), self.bases.clone());
        super::chores::LocalIo::Git
            .blocking(move || {
                engine::collect(
                    &paths,
                    &Options {
                        root: &root,
                        prefix: &prefix,
                        bases: &bases,
                    },
                )
            })
            .await
            .unwrap_or_else(|err| (Vec::new(), vec![format!("worktree scan failed: {err}")]))
    }

    fn guard(&self) -> Guard<'_> {
        Guard {
            root: &self.root,
            prefix: &self.prefix,
        }
    }
}

fn log_step(key: &str, host: &str, result: &Result<(), String>) {
    let step = Step::start("cleanup", RunRef::new("", key).on(host));
    step.result("cleanup_failed", result);
}

/// What fills the volume of `root` (#970): the worktrees `trees`, agent data from the last
/// clean-up pass, Gitoodo's own data in `state_dir` and the log folder, the rest; and the build
/// output of every worktree with a known issue, also those in use. Blocking (walks the
/// folders); `None` without a reading of the volume.
fn measure_usage(
    root: &Path,
    prefix: &str,
    trees: &[TreeIn],
    state_dir: &Path,
    at: i64,
) -> Option<(storage::DiskUsage, Vec<Measured>)> {
    let space = disk::space(root)?;
    let guard = Guard { root, prefix };
    let (mut build, mut busy) = ((0_u32, 0_u64), 0_u64);
    let mut measured = Vec::new();
    let sized: Vec<storage::Tree> = trees
        .iter()
        .map(|tree| {
            if tree.key.is_some()
                && let Ok(folders) = apply::measure_build_folders(&tree.path, &guard)
            {
                let item = Measured {
                    key: tree.key.clone(),
                    path: tree.path.clone(),
                    used: tree.used,
                    parked: tree.parked,
                    folders,
                };
                // Build output in use is not removable now; it counts as worktree.
                if tree.used == storage::CopyUse::Free {
                    build.0 += u32::try_from(item.folders.len()).unwrap_or(u32::MAX);
                    build.1 += item.bytes();
                } else {
                    busy += item.bytes();
                }
                measured.push(item);
            }
            storage::Tree {
                bytes: agent_cleanup::size_of(&tree.path),
                kept: tree.kept,
            }
        })
        .collect();
    let on_volume = |p: &Path| disk::same_volume(root, p);
    let agent_bytes = if on_volume(&home()) {
        storage::StorageStatus::load(state_dir)
            .held
            .iter()
            .map(|u| u.bytes)
            .sum()
    } else {
        0
    };
    let mut own = vec![state_dir.to_path_buf()];
    if let Ok(logs) = gitoodo_core::paths::log_dir()
        && !logs.starts_with(state_dir)
    {
        own.push(logs);
    }
    let own_bytes = own
        .iter()
        .filter(|p| on_volume(p))
        .map(|p| agent_cleanup::size_of(p))
        .sum();
    let mut usage = storage::usage(space, &sized, build, agent_bytes, own_bytes, at);
    usage.busy_build_bytes = busy;
    Some((usage, measured))
}

/// The issue as the cleanup sees it. A taken issue (`in-progress` or `in-review`, also by a legacy
/// alias, or assigned to someone) is [`IssueState::Active`] (#1813, #2415): its worktree stays
/// even without a lease, since a restart may be due.
fn state_of(issue: &gitoodo_core::model::Issue) -> IssueState {
    let waiting = |l: &String| l == Flag::NeedsHuman.label() || l == Flag::Stalled.label();
    let taken = |l: &String| {
        let canonical = gitoodo_core::orchestration::catalog::alias(l);
        canonical == gitoodo_core::orchestration::catalog::IN_PROGRESS
            || canonical == gitoodo_core::orchestration::catalog::IN_REVIEW
    };
    if !issue.open {
        IssueState::Closed
    } else if issue.labels.iter().any(taken) || !issue.assignees.is_empty() {
        IssueState::Active
    } else if issue.labels.iter().any(waiting) {
        IssueState::Waiting
    } else {
        IssueState::Open
    }
}

impl Dispatcher {
    /// At dispatcher start: the temp sweep, the hosts' unused program copies, then a reconcile
    /// round (workers of the earlier run died with it, their leases are free already).
    pub(super) async fn hygiene_start(&self, config: &Config) {
        let swept = super::chores::LocalIo::Filesystem
            .blocking(temp::sweep)
            .await
            .unwrap_or_default();
        for path in &swept {
            tracing::info!(event = "dispatch.cleanup_temp", path = %path.display(), "old temp files removed");
        }
        self.sweep_host_programs().await;
        self.reconcile(config).await;
    }

    /// Removes the worker hosts' program copies of earlier builds that no process runs any more
    /// (macOS, `host_program::sweep`); never the one in use, nor this build's.
    async fn sweep_host_programs(&self) {
        let exe = self.hub.host_exe();
        let _ = super::chores::LocalIo::Filesystem
            .blocking(move || gitoodo_core::host_program::sweep(exe.as_deref()))
            .await;
    }

    /// Every sweep interval: the lease sweep, reconcile, and the hourly remote and six-hourly maintenance rounds.
    /// Notes each part in `steps`, so a slow round names the slow part (#2317).
    pub(super) async fn hygiene_tick(&self, config: &Config, steps: &mut super::chores::Steps) {
        self.sweep(config).await;
        steps.done("leases");
        self.reconcile(config).await;
        steps.done("reconcile");
        let now = now_secs();
        if now - self.hygiene.last_state.load(Ordering::Relaxed) >= 3600 {
            self.hygiene.last_state.store(now, Ordering::Relaxed);
            self.prune_closed_state(config, now).await;
            steps.done("closed_state");
            self.close_orphaned_pulls(config).await;
            steps.done("orphaned_pulls");
            // A person's pull request nobody looks after: adopt it or ask (#2604).
            self.orphan_round(config).await;
            steps.done("orphan_person_pulls");
        }
        if now - self.hygiene.last_remote.load(Ordering::Relaxed) >= REMOTE_EVERY_SECS {
            self.hygiene.last_remote.store(now, Ordering::Relaxed);
            self.remote_round(config).await;
            steps.done("branches");
        }
        if now - self.hygiene.last_maint.load(Ordering::Relaxed) >= MAINT_EVERY_SECS {
            self.hygiene.last_maint.store(now, Ordering::Relaxed);
            self.maintenance(config).await;
            steps.done("maintenance");
        }
    }

    /// Closes Gitoodo's open pull requests whose issues were closed without them (#2594), in
    /// every repository; a forge that cannot be read is tried again next hour.
    async fn close_orphaned_pulls(&self, config: &Config) {
        let Ok(targets) = self.targets(config).await else {
            return;
        };
        let now = time::OffsetDateTime::now_utc();
        for target in &targets {
            let account = &target.config.account_id;
            let repo = &target.repo.full_name;
            let locale = |text: &str| config.forge_locale(account, repo, text);
            match gitoodo_core::orchestration::dispatch::merge::close_orphaned(
                target.adapter.as_ref(),
                &target.repo,
                &config.dispatch.branch_prefix,
                now,
                &locale,
            )
            .await
            {
                Ok(closed) if closed.is_empty() => {}
                Ok(closed) => {
                    tracing::info!(event = "dispatch.orphaned_closed", repo = %repo, closed = ?closed, "pull requests whose issues were closed without them closed");
                }
                Err(err) => {
                    tracing::debug!(event = "dispatch.orphaned_failed", repo = %repo, error = %err, "open pull requests not checked");
                }
            }
        }
    }

    /// Never infer closure from absence in a filtered queue or a failed poll.
    async fn prune_closed_state(&self, config: &Config, now: i64) {
        let snapshot = PruneSnapshot::load(&self.state_dir);
        let mut keys = BTreeSet::new();
        keys.extend(snapshot.resolver.keys().cloned());
        keys.extend(snapshot.stall.keys().cloned());
        keys.extend(snapshot.feedback.keys().cloned());
        keys.extend(snapshot.review.keys().cloned());
        keys.extend(snapshot.branches.branches.keys().cloned());
        keys.extend(snapshot.faults.issues.keys().cloned());
        if keys.is_empty() {
            self.hygiene
                .closed_since
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clear();
            return;
        }
        let Ok(targets) = self.targets(config).await else {
            self.hygiene
                .closed_since
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clear();
            return;
        };
        // Bound forge traffic while avoiding hundreds of serial requests on old state.
        use futures_util::{StreamExt, stream};
        let states: BTreeMap<String, (IssueState, i64)> = stream::iter(keys)
            .map(|key| {
                let targets = &targets;
                async move {
                    let mut state = (IssueState::Unknown, now);
                    if let Some(work) = gitoodo_core::work_key::WorkKey::parse(&key)
                        && let Some(number) = work.item.issue_number()
                        && let Some(target) = targets.iter().find(|t| {
                            t.config.account_id == work.account && t.repo.full_name == work.repo
                        })
                        && let Ok(issue) = target
                            .adapter
                            .get_issue(&target.repo, number, gitoodo_core::model::IssueKind::Issue)
                            .await
                    {
                        state = (state_of(&issue), issue.updated_at.unix_timestamp());
                    }
                    (key, state)
                }
            })
            .buffer_unordered(8)
            .collect()
            .await;
        let closed = closed_beyond_grace(
            &mut self
                .hygiene
                .closed_since
                .lock()
                .unwrap_or_else(PoisonError::into_inner),
            &states,
            now,
        );
        if closed.is_empty() {
            return;
        }
        self.prune_closed_files(&closed, &snapshot);
    }

    pub(super) fn prune_closed_files(&self, closed: &BTreeSet<String>, snapshot: &PruneSnapshot) {
        use gitoodo_core::orchestration::dispatch::overlap::BranchFiles;
        use gitoodo_core::{pr_review::store, resolver, review_feedback, stall};
        let dir = &self.state_dir;
        for result in [
            resolver::prune_closed(dir, closed, &snapshot.resolver),
            stall::prune_closed(dir, closed, &snapshot.stall),
            review_feedback::prune_closed(dir, closed, &snapshot.feedback),
            store::prune_closed(dir, closed, &snapshot.review),
            BranchFiles::prune_closed(dir, closed, &snapshot.branches),
        ] {
            if let Err(error) = result {
                tracing::warn!(event = "dispatch.state_prune_failed", %error, "closed issue state could not be pruned");
            }
        }
        self.with_ledger(|ledger| {
            let before = ledger.issues.len();
            ledger.issues.retain(|key, value| {
                !closed.contains(key) || snapshot.faults.issues.get(key) != Some(value)
            });
            before != ledger.issues.len()
        });
    }

    /// The checkouts of the configured repos on this host.
    async fn copies(&self, config: &Config) -> Vec<Copy> {
        let mut out = Vec::new();
        for r in &config.repos {
            let path = self.local_copy(config, &r.account_id, &r.full_name).await;
            if !path.as_os_str().is_empty() {
                out.push(Copy {
                    path,
                    account: r.account_id.clone(),
                    repo: r.full_name.clone(),
                });
            }
        }
        out
    }

    /// The issue key of a found item: its marker, else the repo of its checkout and the branch.
    fn key_of(found: &Found, copies: &[Copy], prefix: &str) -> Option<String> {
        if let Some(m) = &found.marker {
            return Some(m.issue.clone());
        }
        let number = issue_number_of(found, prefix)?;
        let checkout = canon(&found.checkout);
        copies
            .iter()
            .find(|c| canon(&c.path) == checkout)
            .map(|c| issue_key(&c.account, &c.repo, number))
    }

    /// Issue states by key, asked once per round.
    async fn issue_states(
        targets: &[Target],
        keys: impl Iterator<Item = String>,
    ) -> BTreeMap<String, IssueState> {
        let mut states = BTreeMap::new();
        for key in keys {
            if states.contains_key(&key) {
                continue;
            }
            let state = match gitoodo_core::work_key::WorkKey::parse(&key) {
                Some(work) => {
                    let target = targets.iter().find(|t| {
                        t.config.account_id == work.account && t.repo.full_name == work.repo
                    });
                    match target {
                        Some(t) => t
                            .adapter
                            .get_issue(&t.repo, work.number(), work.kind())
                            .await
                            .map_or(IssueState::Unknown, |i| state_of(&i)),
                        None => IssueState::Unknown,
                    }
                }
                None => IssueState::Unknown,
            };
            states.insert(key, state);
        }
        states
    }

    /// A branch without a worktree can still belong to an issue, and an orphan folder can
    /// lack an issue key. Lock both identities when known, always in the same order.
    pub(super) async fn removal_turn(
        &self,
        issue: Option<&str>,
        path: Option<&Path>,
    ) -> (Option<ItemTurn<'_>>, Option<ItemTurn<'_>>) {
        let issue = match issue {
            Some(key) => Some(self.removals.take(&format!("issue:{key}")).await),
            None => None,
        };
        let path = match path {
            Some(path) => Some(
                self.removals
                    .take(&format!("path:{}", canon(path).display()))
                    .await,
            ),
            None => None,
        };
        (issue, path)
    }

    /// Whether `key` is in use: a lease, a running worker here or on a satellite, work the
    /// dispatcher still tracks without a lease (a pull request waiting for its checks or merge, a
    /// restart waiting for a slot; #1491: such a worktree was removed as abandoned and the
    /// restart then failed), or the person's own "Solve with an agent" session in the issue's
    /// worktree.
    fn in_use(&self, key: Option<&str>) -> bool {
        let Some(key) = key else {
            return false;
        };
        let leased =
            LeaseStore::load(&self.lease_file()).map_or(true, |store| store.get(key).is_some());
        leased
            || self.has_active_work(key)
            || gitoodo_core::own_session::manual_issues(&gitoodo_core::own_session::dir(
                &self.state_dir,
            ))
            .contains(key)
    }

    /// Fetches the base of the configured checkouts that hold Gitoodo items, so "merged" is
    /// judged against the forge's current state.
    async fn refresh(&self, copies: &[Copy], found: &[Found], place: &Where) {
        for copy in copies {
            let path = canon(&copy.path);
            if !found.iter().any(|f| canon(&f.checkout) == path) {
                continue;
            }
            // No target branch known (forge silent, empty repository): nothing to fetch, and
            // nothing is judged merged either.
            let base = place.base_of(&copy.path);
            let base = base.as_str();
            if base.is_empty() {
                continue;
            }
            let access = match self.git_access_for(&copy.account, &copy.repo) {
                Ok(access) => access,
                Err(err) => {
                    tracing::warn!(event = "dispatch.cleanup_fetch", repo = %copy.repo, base, error = %err, "base not fetched");
                    continue;
                }
            };
            let credentials = (
                access.user.as_str(),
                &access.token,
                access.askpass.as_path(),
            );
            if let Err(err) =
                gitoodo_core::worker_pr::fetch_base(&copy.path, &access.url, base, credentials)
                    .await
                    .map(drop)
            {
                tracing::warn!(event = "dispatch.cleanup_fetch", repo = %copy.repo, base, error = %err, "base not fetched");
            }
        }
    }

    /// Consult the pulls of the checkout's repository once per round when git alone
    /// cannot account for a clean branch's commits.
    async fn check_merged_pull(
        found: &mut Found,
        place: &Where,
        copies: &[Copy],
        targets: &[Target],
        pulls: &mut BTreeMap<PathBuf, Vec<gitoodo_core::forge::branches::BranchPull>>,
    ) {
        let Some(branch) = found.branch.as_deref() else {
            return;
        };
        let checkout = canon(&found.checkout);
        let list = match pulls.entry(checkout) {
            std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::btree_map::Entry::Vacant(entry) => {
                let Some(copy) = copies.iter().find(|c| canon(&c.path) == *entry.key()) else {
                    return;
                };
                let Some(target) = targets
                    .iter()
                    .find(|t| t.config.account_id == copy.account && t.repo.full_name == copy.repo)
                else {
                    return;
                };
                entry.insert(
                    target
                        .adapter
                        .branch_pulls(&target.repo)
                        .await
                        .unwrap_or_default(),
                )
            }
        };
        if !list.is_empty() {
            let base = place.base_of(&found.checkout);
            found.facts =
                scan::facts_with_pulls(&found.checkout, found.path.as_deref(), branch, &base, list);
        }
    }

    /// Whether `found`'s facts differ from a fresh read the same way they were read: with the
    /// pull requests of its checkout when [`Self::check_merged_pull`] looked them up for it
    /// (`pulls`), so a squash merge reads the same again. Orphan folders are no worker's: they
    /// keep their scan.
    fn changed_since_scan(
        found: &Found,
        place: &Where,
        pulls: Option<&BTreeMap<PathBuf, Vec<gitoodo_core::forge::branches::BranchPull>>>,
    ) -> bool {
        if found.orphan {
            return false;
        }
        let base = place.base_of(&found.checkout);
        let base = base.as_str();
        let path = found.path.as_deref().filter(|_| !found.missing);
        let list = pulls
            .and_then(|pulls| pulls.get(&canon(&found.checkout)))
            .filter(|list| !list.is_empty());
        let fresh = match (found.branch.as_deref(), list) {
            (Some(branch), Some(list)) => {
                scan::facts_with_pulls(&found.checkout, path, branch, base, list)
            }
            (branch, _) => scan::facts(&found.checkout, path, branch, base),
        };
        fresh != found.facts
    }

    /// One reconcile round over this host's checkouts and the satellites; writes the status.
    pub(super) async fn reconcile(&self, config: &Config) {
        let copies = self.copies(config).await;
        let targets = self.targets(config).await.unwrap_or_default();
        let place = Where::of(config).with_bases(&copies, &targets).await;
        let paths: Vec<PathBuf> = copies.iter().map(|c| c.path.clone()).collect();
        let (found, _) = place.collect(paths.clone()).await;
        self.refresh(&copies, &found, &place).await;
        let (found, mut errors) = place.collect(paths).await;
        let keyed: Vec<(Found, Option<String>)> = found
            .into_iter()
            .map(|f| {
                let key = Self::key_of(&f, &copies, &place.prefix);
                (f, key)
            })
            .collect();
        let states =
            Self::issue_states(&targets, keyed.iter().filter_map(|(_, k)| k.clone())).await;
        let now = now_secs();
        let mut removed = 0;
        let mut leftovers = Vec::new();
        // Leftovers of a closed or merged issue: their work stays for the user, their build
        // output goes (git ignores it, and the next build creates it again).
        let mut finished = BTreeSet::new();
        let mut pulls = BTreeMap::new();
        for (mut found, key) in keyed {
            let issue = key
                .as_ref()
                .and_then(|k| states.get(k).copied())
                .unwrap_or(IssueState::Unknown);
            let running = key.as_deref().is_some_and(|k| self.hub.is_running(k));
            let mut input = engine::input_for(&found, self.in_use(key.as_deref()), running, issue);
            let looked_up = plan::decide(&input) == (Action::Report, Why::Unsaved)
                && input.facts.known
                && !input.facts.dirty;
            if looked_up {
                Self::check_merged_pull(&mut found, &place, &copies, &targets, &mut pulls).await;
                input.facts = found.facts;
            }
            let (action, why) = plan::decide(&input);
            match action {
                Action::Keep => {}
                Action::Report => {
                    let done = issue == IssueState::Closed || input.facts.merged();
                    if let Some(key) = key.as_ref().filter(|_| done && !input.orphan) {
                        finished.insert(key.clone());
                    }
                    leftovers.push(leftover_of(&found, super::LOCAL, why, key.as_deref(), now));
                }
                _ => {
                    // Push rounds, starts and worker ends run beside this round (#2105, #2317):
                    // under the removal turn, the last check and the removal, with no start
                    // between them (`Dispatcher::removals`).
                    let _turn = self
                        .removal_turn(key.as_deref(), found.path.as_deref())
                        .await;
                    if self.in_use(key.as_deref()) {
                        continue;
                    }
                    // A worker may have committed or left files here since the scan. Read once
                    // more; changed facts wait for the next round.
                    if Self::changed_since_scan(&found, &place, looked_up.then_some(&pulls)) {
                        continue;
                    }
                    let result = engine::carry(&found, action, &place.guard());
                    self.log_removal(&found, key.as_deref(), why, &result, super::LOCAL);
                    match result {
                        Ok(()) => removed += 1,
                        Err(err) => errors.push(err),
                    }
                }
            }
        }
        // The agents' data of the worktrees that are gone now goes with them (#971).
        self.agent_cleanup(&place).await;
        if !finished.is_empty() {
            self.build_output(config, BuildWhy::Finished(finished))
                .await;
        }
        // A run that ended since the last round: measure now, its build output goes at once.
        let running = self.hub.running_keys();
        let ended = {
            let mut ran = self
                .hygiene
                .ran
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let ended = ran.iter().any(|k| !running.contains(k));
            *ran = running;
            ended
        };
        self.disk_usage(config, ended).await;
        let mut unlinked_files = BTreeMap::new();
        let (more, sat_removed, sat_errors) = self
            .reconcile_satellites(config, &targets, &mut unlinked_files)
            .await;
        leftovers.extend(more);
        errors.extend(sat_errors);
        self.finish_round(
            config,
            removed + sat_removed,
            leftovers,
            errors,
            unlinked_files,
        )
        .await;
    }

    /// Removes what coding agents keep of Gitoodo's runs whose worktree is gone (#971): session
    /// transcripts, project and state folders. A lease keeps its worktree's data, as the run may
    /// resume; an unreadable lease file keeps everything.
    async fn agent_cleanup(&self, place: &Where) {
        let Ok(leases) = LeaseStore::load(&self.lease_file()) else {
            return;
        };
        let keep: Vec<PathBuf> = leases
            .iter()
            .map(|l| worktree::expand_home(&l.worktree, &home()))
            .collect();
        let (state, root, prefix) = (
            self.state_dir.clone(),
            place.root.clone(),
            place.prefix.clone(),
        );
        let out = super::chores::LocalIo::Filesystem
            .blocking(move || {
                let out =
                    agent_cleanup::sweep(&state, &root, &prefix, keep, &Homes::from_env(), false);
                storage::record_pass(&state, &out.removed, &out.kept, now_secs());
                out
            })
            .await
            .unwrap_or_default();
        for entry in &out.removed {
            tracing::info!(
                event = "dispatch.cleanup_agent_data",
                agent = ?entry.agent,
                path = %entry.path.display(),
                worktree = %entry.worktree.display(),
                bytes = entry.bytes,
                "agent data of a removed worktree cleaned up"
            );
        }
        for err in &out.errors {
            tracing::warn!(event = "dispatch.cleanup_failed", error = %err, "agent data not removed");
        }
    }

    /// Removes build output (#971): the git-ignored folders of Gitoodo's worktrees on this host in
    /// which no worker runs, here or on a satellite, and no lease or own session holds the issue.
    /// Worktrees without a known issue stay. Plans here and removes on its own task, so the main
    /// loop keeps going; a second removal while one runs is refused (`false`).
    async fn build_output(&self, config: &Config, why: BuildWhy) -> bool {
        if self.hygiene.build_busy.swap(true, Ordering::SeqCst) {
            return false;
        }
        let place = Where::of(config);
        let copies = self.copies(config).await;
        let paths: Vec<PathBuf> = copies.iter().map(|c| c.path.clone()).collect();
        let (found, _) = place.collect(paths).await;
        let mut targets = Vec::new();
        let mut orphans = Vec::new();
        for item in found {
            if item.orphan {
                orphans.extend(item.path);
                continue;
            }
            let Some(path) = item.path.clone().filter(|_| !item.missing) else {
                continue;
            };
            let Some(key) = Self::key_of(&item, &copies, &place.prefix) else {
                continue;
            };
            if self.in_use(Some(&key)) {
                continue;
            }
            if let BuildWhy::Finished(keys) = &why
                && !keys.contains(&key)
            {
                continue;
            }
            targets.push(BuildTarget { key, path });
        }
        let low = why == BuildWhy::Low;
        // A pass for a low disk always runs: without build output outside running workers the
        // automatic cleanup still frees what it may, and the measurement reminds the workers.
        if why.auto() && !low && targets.is_empty() && orphans.is_empty() {
            self.hygiene.build_busy.store(false, Ordering::SeqCst);
            return true;
        }
        let low_pass = low.then(|| {
            self.hub.update_cleanup(|c| c.running = true);
            super::autoclean::LowPass {
                state_dir: self.state_dir.clone(),
                config_dir: self.config_dir.clone(),
                config: config.clone(),
                volume: place.root.clone(),
                need: self.hygiene.low_need.load(Ordering::Relaxed),
                goal: self.hygiene.low_goal.load(Ordering::Relaxed),
            }
        });
        tracing::info!(
            event = "dispatch.build_output_started",
            why = why.name(),
            worktrees = targets.len(),
            "removing build output"
        );
        let usage = self.usage_job(config).await;
        let job = BuildJob {
            why,
            targets,
            orphans,
            root: place.root,
            prefix: place.prefix,
            state_dir: self.state_dir.clone(),
            lease_file: self.lease_file(),
            hub: Arc::clone(&self.hub),
            busy: Arc::clone(&self.hygiene.build_busy),
            read_disk: Arc::clone(&self.hygiene.read_disk),
            usage,
            low_pass,
            auto_gap: Arc::clone(&self.hygiene.auto_gap),
            auto_misses: Arc::clone(&self.hygiene.auto_misses),
            unlinked_files: Arc::clone(&self.hygiene.unlinked_files),
        };
        tokio::spawn(job.run());
        true
    }

    /// Before the disk guard holds workers back (#970, #1445): while the worktrees' volume has
    /// less free space than twice its warning level, removes the build output of every worktree
    /// without a worker, then runs the automatic cleanup up to three times the level
    /// ([`low::due`], [`disk::cleanup_bounds`]), again and again while the disk stays low
    /// ([`low::next_gap`]). Once the level holds workers back (or gets worse)
    /// this pass comes first, before the app tells the user (`disk::Cleanup`): a pass that ran
    /// within [`low::MIN_SECS`] counts for it instead of a second one.
    ///
    /// The same pass runs while ready issues wait because their build does not fit here
    /// (#1804, [`Self::note_build_waits`]): its goal is the free space the smallest of those
    /// builds needs above what stays free for the user ([`low::build_goal`]), with the same rate
    /// limit and the same back-off; the app announces the wait only once it ran
    /// (`Cleanup::build_settled`).
    async fn auto_build_output(
        &self,
        config: &Config,
        volume: Option<&disk::Volume>,
        level: disk::Level,
        worse: bool,
    ) {
        let cleanup = self.hub.disk_cleanup();
        let owed = cleanup.owed(level);
        let build_owed = cleanup.build_owed();
        let Some((free, low)) = volume.and_then(|v| v.free_bytes.map(|f| (f, v.low_bytes))) else {
            // No reading of the worktrees' volume (another volume is low): nothing to do.
            self.hub.update_cleanup(|c| {
                if owed {
                    c.skip(level);
                }
                c.skip_build();
            });
            return;
        };
        let now = now_secs();
        let last = self.hygiene.auto_at.load(Ordering::Relaxed);
        let wait = self.hygiene.auto_gap.load(Ordering::Relaxed);
        let for_disk = low::due(free, low, worse || owed, last, wait, now);
        let build = self.build_goal(low);
        let for_build =
            build.is_some_and(|(goal, _)| low::build_due(free, goal, build_owed, last, wait, now));
        let remedy = self.hygiene.remedy_due.load(Ordering::Relaxed);
        if for_disk || for_build || remedy {
            let (_, disk_goal) = disk::cleanup_bounds(low);
            let goal = match build.filter(|_| for_build || remedy) {
                Some((build_goal, _)) if for_disk || remedy => disk_goal.max(build_goal),
                Some((build_goal, _)) => build_goal,
                None => disk_goal,
            };
            let need = goal.saturating_sub(free);
            self.hygiene.low_need.store(need, Ordering::Relaxed);
            self.hygiene.low_goal.store(goal, Ordering::Relaxed);
            tracing::info!(
                event = "dispatch.auto_cleanup_due",
                free_bytes = free,
                goal_bytes = goal,
                need_bytes = need,
                level = ?level,
                why = if for_disk {
                    "disk_low"
                } else if for_build {
                    "build_waits"
                } else {
                    "wait_remedy"
                },
                build_bytes = build.map_or(0, |(_, b)| b),
                "the disk runs low or a waiting build does not fit: a pass frees up to the goal"
            );
            if self.build_output(config, BuildWhy::Low).await {
                self.hygiene.auto_at.store(now, Ordering::Relaxed);
                // The remedy ran with this pass; a refused one runs at the next reading.
                self.hygiene.remedy_due.store(false, Ordering::Relaxed);
            }
            // Refused while another removal runs: the next reading tries again.
            return;
        }
        if owed && !low::due(free, low, true, 0, 0, now) {
            // Another volume is low, or the guard is off here: nothing to remove for it.
            self.hub.update_cleanup(|c| c.skip(level));
        } else if owed {
            tracing::info!(
                event = "dispatch.auto_cleanup_rate_limited",
                level = ?level,
                why = "disk_low",
                since_secs = now - last,
                "the disk runs low again shortly after a clean-up; that pass counts"
            );
            self.hub.update_cleanup(|c| c.skip(level));
        }
        if build_owed {
            let helps = build.is_some_and(|(goal, _)| low::build_due(free, goal, true, 0, 0, now));
            if helps {
                tracing::info!(
                    event = "dispatch.auto_cleanup_rate_limited",
                    why = "build_waits",
                    since_secs = now - last,
                    "builds wait for room shortly after a clean-up; that pass counts"
                );
            } else {
                // The cap from the file holds them, or the guard is off: freeing the disk does
                // not help, and the wait may be announced at once.
                tracing::info!(
                    event = "dispatch.auto_cleanup_skipped",
                    why = "build_waits",
                    free_bytes = free,
                    "builds wait for room that freeing the disk does not give them: no pass"
                );
            }
            self.hub.update_cleanup(disk::Cleanup::skip_build);
        }
    }

    /// The remedy for a lasting full disk or build budget of this machine (#2533,
    /// `host_wait::Remedy::FreeSpace`): the next disk reading, at once, runs one pass for a low
    /// disk past its back-off and rate limit, also while only the cap from the file holds the
    /// builds. It removes what the pass always removes (`hygiene.md`, "Build output"): the
    /// folders git ignores as a whole in worktrees nobody uses, then the tool caches, never
    /// anything tracked or the user's repositories without their switch.
    pub(super) fn remedy_space(&self) {
        self.hygiene.remedy_due.store(true, Ordering::Relaxed);
        self.hygiene.read_disk.store(true, Ordering::Relaxed);
    }

    /// The goal of a pass for the builds that wait (#1804) and the smallest of those builds;
    /// `None` while none waits or the guard is off (`low` 0).
    fn build_goal(&self, low: u64) -> Option<(u64, u64)> {
        let repos = self
            .hygiene
            .build_waits
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let room = self.hub.build_room();
        let build = repos.iter().map(|r| room.expected(r)).min()?;
        low::build_goal(low, build).map(|goal| (goal, build))
    }

    /// The repositories whose ready issues wait because their build does not fit here (#1804),
    /// from the round's host waits: a new wait owes the pass of [`Self::auto_build_output`]
    /// before the app says anything; once none waits, the next wait owes one again.
    pub(super) fn note_build_waits(&self, repos: BTreeSet<String>) {
        let held = !repos.is_empty();
        *self
            .hygiene
            .build_waits
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = repos;
        self.hub.update_cleanup(|c| c.set_build_held(held));
    }

    /// Gitoodo's worktrees on this host (their paths, whether a kept leftover, and the issue
    /// key), from the checkouts of the configured repos.
    async fn worktrees(&self, config: &Config) -> Vec<(PathBuf, bool, Option<String>)> {
        let place = Where::of(config);
        let copies = self.copies(config).await;
        let paths: Vec<PathBuf> = copies.iter().map(|c| c.path.clone()).collect();
        let (found, _) = place.collect(paths).await;
        let kept: Vec<String> = HygieneStatus::load(&self.state_dir)
            .leftovers
            .into_iter()
            .filter(|l| l.host == super::LOCAL)
            .map(|l| l.id)
            .collect();
        found
            .into_iter()
            .filter(|f| !f.missing && !f.orphan)
            .filter_map(|f| {
                let key = Self::key_of(&f, &copies, &place.prefix);
                let leftover = kept.contains(&f.id());
                f.path.map(|p| (p, leftover, key))
            })
            .collect()
    }

    /// The measurement of what fills the worktree root's volume (#970), claimed for the caller;
    /// `None` while one runs already.
    async fn usage_job(&self, config: &Config) -> Option<UsageJob> {
        if self.hygiene.measuring.swap(true, Ordering::SeqCst) {
            return None;
        }
        self.hygiene.usage_at.store(now_secs(), Ordering::Relaxed);
        let place = Where::of(config);
        let trees: Vec<TreeIn> = self
            .worktrees(config)
            .await
            .into_iter()
            .map(|(path, kept, key)| {
                let used = match key.as_deref() {
                    Some(k) if self.hub.is_running(k) => storage::CopyUse::Worker,
                    Some(k) if !self.in_use(Some(k)) => storage::CopyUse::Free,
                    _ => storage::CopyUse::Held,
                };
                let parked = used == storage::CopyUse::Held
                    && key.as_deref().is_some_and(|k| self.restart_waits(k));
                TreeIn {
                    path,
                    kept,
                    key,
                    used,
                    parked,
                }
            })
            .collect();
        Some(UsageJob {
            root: place.root,
            prefix: place.prefix,
            trees,
            state_dir: self.state_dir.clone(),
            lease_file: self.lease_file(),
            busy: Arc::clone(&self.hygiene.measuring),
            hub: Arc::clone(&self.hub),
            read_disk: Arc::clone(&self.hygiene.read_disk),
            build_busy: Arc::clone(&self.hygiene.build_busy),
            inside: false,
            budget_gib: config.dispatch.build_budget_gb,
            goal: 0,
        })
    }

    /// Measures what fills the worktree root's volume (#970) and keeps it in `storage.json` for
    /// the Storage page: at most every quarter hour unless `fresh`, every ten minutes while the
    /// disk runs low (the same walk measures the running workers' build output for their
    /// reminders). The walk runs on its own task, so a disk full of build output never stalls
    /// the dispatcher.
    async fn disk_usage(&self, config: &Config, fresh: bool) {
        let now = now_secs();
        let every = if self.hub.disk_low.load(Ordering::Relaxed) {
            USAGE_LOW_EVERY_SECS
        } else {
            USAGE_EVERY_SECS
        };
        if !fresh && now - self.hygiene.usage_at.load(Ordering::Relaxed) < every {
            return;
        }
        if let Some(job) = self.usage_job(config).await {
            tokio::spawn(job.run());
        }
    }

    fn log_removal(
        &self,
        found: &Found,
        key: Option<&str>,
        why: Why,
        result: &Result<(), String>,
        host: &str,
    ) {
        let id = found.id();
        log_step(key.unwrap_or(&id), host, result);
        match result {
            Ok(()) => tracing::info!(
                event = "dispatch.cleanup_removed",
                issue = %key.unwrap_or_default(),
                host = %host,
                path = %id,
                reason = ?why,
                "Gitoodo worktree or branch cleaned up"
            ),
            Err(err) => tracing::warn!(
                event = "dispatch.cleanup_failed",
                issue = %key.unwrap_or_default(),
                host = %host,
                path = %id,
                error = %err,
                "cleanup failed"
            ),
        }
    }

    /// Expiry, report logging and the status file.
    async fn finish_round(
        &self,
        config: &Config,
        removed: u32,
        mut leftovers: Vec<Leftover>,
        errors: Vec<String>,
        mut unlinked_files: BTreeMap<String, Vec<UnlinkedFile>>,
    ) {
        {
            let local = self
                .hygiene
                .unlinked_files
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if !local.is_empty() {
                unlinked_files.insert(super::LOCAL.to_owned(), local.clone());
            }
        }
        let previous = HygieneStatus::load(&self.state_dir);
        let mut next = HygieneStatus {
            checked_at: now_secs(),
            removed,
            remote_deleted: self.hygiene.remote_deleted.load(Ordering::Relaxed),
            leftovers: std::mem::take(&mut leftovers),
            disk: self.disk_state(),
            unlinked_files,
            errors,
            saved: previous.saved.clone(),
        };
        next.carry_since(&previous);
        // Unsaved work of a worker that is gone is saved, not left for the user (#873): after
        // an hour it is pushed as a backup branch and the worktree removed. A failure stays a
        // leftover and is tried again next round.
        // A forge write: none while everything is halted.
        let due: Vec<Leftover> = if self.paused() {
            Vec::new()
        } else {
            // Satellites' leftovers too (#886), while the satellite is reachable.
            let online = self.fleet.snapshot();
            next.due_for_backup(next.checked_at)
                .into_iter()
                .filter(|l| l.host == super::LOCAL || online.get(&l.host).is_some_and(|f| f.online))
                .cloned()
                .collect()
        };
        for item in &due {
            match self
                .act(config, &item.id, &item.host, LeftoverAction::Backup)
                .await
            {
                Ok(branch) => {
                    tracing::info!(event = "dispatch.cleanup_auto_backup", issue = %item.issue.clone().unwrap_or_default(), path = %item.id, "leftover saved as a backup branch by itself");
                    next.leftovers
                        .retain(|l| !(l.id == item.id && l.host == item.host));
                    next.record_saved(Saved {
                        issue: item.issue.clone(),
                        branch: branch.unwrap_or_default(),
                        at: next.checked_at,
                    });
                }
                Err(err) => {
                    // Stays with its reason, and is tried again next round.
                    if let Some(l) = next
                        .leftovers
                        .iter_mut()
                        .find(|l| l.id == item.id && l.host == item.host)
                    {
                        l.block(Blocked::Failed);
                    }
                    next.errors.push(err);
                }
            }
        }
        let days = config.dispatch.leftover_expiry_days;
        let expired: Vec<Leftover> = next
            .expired(next.checked_at, days)
            .into_iter()
            .cloned()
            .collect();
        for item in &expired {
            tracing::info!(event = "dispatch.cleanup_expired", id = %item.id, host = %item.host, days, "leftover expired, discarding");
            match self
                .act(config, &item.id, &item.host, LeftoverAction::Discard)
                .await
            {
                Ok(_) => next
                    .leftovers
                    .retain(|l| !(l.id == item.id && l.host == item.host)),
                Err(err) => next.errors.push(err),
            }
        }
        for item in &next.leftovers {
            let first = self
                .reported
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(format!("hygiene:{}:{}", item.host, item.id));
            if first {
                tracing::warn!(
                    event = "dispatch.cleanup_leftover",
                    issue = %item.issue.clone().unwrap_or_default(),
                    host = %item.host,
                    path = %item.id,
                    reason = ?item.reason,
                    commits = item.commits,
                    dirty = item.dirty,
                    "leftover with unsaved work kept for the user"
                );
            }
        }
        if let Err(err) = next.save(&self.state_dir) {
            tracing::warn!(event = "dispatch.cleanup_status", error = %err, "hygiene status not saved");
        }
    }

    /// What a satellite scans: its own copies and worktrees, where the spawns put them
    /// (`dispatch::satellite`), never paths of this host; with the disk guard's limits, the
    /// user's cleanup settings and the issues this host holds, so a satellite cleans its own
    /// disk by the same rules (#1675).
    async fn scope(&self, config: &Config) -> HygieneScope {
        use gitoodo_core::orchestration::dispatch::satellite::{SATELLITE_CLONES, worktree_root};
        let d = &config.dispatch;
        let settings = gitoodo_core::autoclean::status::Settings::load(&self.config_dir);
        let guard = d.disk_guard();
        // The target branch of each repository (#2712): the satellite measures its clones
        // against it, as this host does.
        let mut bases = BTreeMap::new();
        for target in self.targets(config).await.unwrap_or_default() {
            if let Some(base) = target.target_branch().await {
                bases.insert(target.repo.full_name.clone(), base);
            }
        }
        HygieneScope {
            clone_root: SATELLITE_CLONES.to_owned(),
            worktree_root: worktree_root(&d.worktree_root),
            branch_prefix: d.branch_prefix.clone(),
            base_branch: String::new(),
            bases,
            min_free_disk_mb: Some(guard.min_free_mb),
            min_free_disk_percent: Some(guard.min_free_percent),
            min_free_floor_mb: (guard.floor_mb > 0).then_some(guard.floor_mb),
            min_free_floor_percent: (guard.floor_percent > 0).then_some(guard.floor_percent),
            cleanup: Some(gitoodo_core::dispatcher_rpc::CleanupScope::of(&settings)),
            held: self.held_keys(),
        }
    }

    /// The satellites' worktrees: they scan, the main host decides with its leases and the
    /// forge, they carry out. Their leftovers carry the host name.
    async fn reconcile_satellites(
        &self,
        config: &Config,
        targets: &[Target],
        unlinked_files: &mut BTreeMap<String, Vec<UnlinkedFile>>,
    ) -> (Vec<Leftover>, u32, Vec<String>) {
        let (mut leftovers, mut removed, mut errors) = (Vec::new(), 0, Vec::new());
        let scope = self.scope(config).await;
        for (host, facts) in self.fleet.snapshot() {
            if !facts.online {
                continue;
            }
            let request = SatRequest::HygieneScan {
                scope: scope.clone(),
            };
            let (found, running) =
                match gitoodo_core::satellite_client::call_once(&facts.link, &request).await {
                    Ok(SatReply::HygieneFound {
                        found,
                        errors: e,
                        running,
                        unlinked_files: open,
                    }) => {
                        if !open.is_empty() {
                            unlinked_files.insert(host.clone(), open);
                        }
                        errors.extend(e.into_iter().map(|e| format!("{host}: {e}")));
                        (found, running)
                    }
                    // An older satellite without hygiene, or unreachable: next round.
                    _ => continue,
                };
            let keyed: Vec<(Found, Option<String>)> = found
                .into_iter()
                .map(|f| {
                    let key = satellite_key(&f, config);
                    (f, key)
                })
                .collect();
            let states =
                Self::issue_states(targets, keyed.iter().filter_map(|(_, k)| k.clone())).await;
            let mut orders = Vec::new();
            let now = now_secs();
            for (found, key) in keyed {
                let issue = key
                    .as_ref()
                    .and_then(|k| states.get(k).copied())
                    .unwrap_or(IssueState::Unknown);
                let busy = key
                    .as_deref()
                    .is_some_and(|k| running.iter().any(|r| r == k));
                let input = engine::input_for(&found, self.in_use(key.as_deref()), busy, issue);
                match plan::decide(&input) {
                    (Action::Keep, _) => {}
                    (Action::Report, why) => {
                        leftovers.push(leftover_of(&found, &host, why, key.as_deref(), now));
                    }
                    (action, why) => {
                        self.log_removal(&found, key.as_deref(), why, &Ok(()), &host);
                        orders.push(Order::Apply {
                            id: found.id(),
                            action,
                            seen: Some(found.facts),
                        });
                    }
                }
            }
            if orders.is_empty() {
                continue;
            }
            removed += u32::try_from(orders.len()).unwrap_or(u32::MAX);
            errors.extend(self.satellite_orders(&host, config, orders).await);
        }
        (leftovers, removed, errors)
    }

    async fn satellite_orders(
        &self,
        host: &str,
        config: &Config,
        orders: Vec<Order>,
    ) -> Vec<String> {
        let Some(link) = self.fleet.snapshot().get(host).map(|f| f.link.clone()) else {
            return vec![format!("{host}: satellite not known any more")];
        };
        let request = SatRequest::HygieneApply {
            scope: self.scope(config).await,
            orders,
        };
        match gitoodo_core::satellite_client::call_once(&link, &request).await {
            Ok(SatReply::HygieneDone { errors }) => {
                errors.into_iter().map(|e| format!("{host}: {e}")).collect()
            }
            Ok(SatReply::Error { message }) => vec![format!("{host}: {message}")],
            Ok(other) => vec![format!("{host}: unexpected answer {other:?}")],
            Err(err) => vec![format!("{host}: satellite unreachable: {err}")],
        }
    }

    /// The user's decisions from the app ("Verwerfen", backup, "Clean up now").
    /// Whether [`Dispatcher::hygiene_requests`] has something to do: a disk reading asked for or
    /// a request from the app.
    pub(super) fn hygiene_pending(&self) -> bool {
        self.hygiene.read_disk.load(Ordering::SeqCst) || status::has_requests(&self.state_dir)
    }

    pub(super) async fn hygiene_requests(&self) {
        if self.hygiene.read_disk.swap(false, Ordering::SeqCst) {
            self.disk_tick().await;
        }
        let requests = status::take(&self.state_dir);
        if requests.is_empty() {
            return;
        }
        let Ok(config) = self.current_config() else {
            return;
        };
        let mut failed = Vec::new();
        let mut decided = false;
        for request in &requests {
            if request.action == LeftoverAction::Reconcile {
                decided = true;
                continue;
            }
            if request.action == LeftoverAction::BuildOutput {
                // One runs already (perhaps an automatic one): ask again once it is done, so the
                // user's click is never lost.
                if !self.build_output(&config, BuildWhy::Asked).await {
                    let _ = status::queue(&self.state_dir, request.clone());
                }
                continue;
            }
            if request.action == LeftoverAction::Suggestion {
                if let Err(err) = self
                    .satellite_suggestion(&config, &request.host, &request.id)
                    .await
                {
                    failed.push(err);
                }
                continue;
            }
            decided = true;
            tracing::info!(event = "dispatch.cleanup_request", id = %request.id, host = %request.host, action = ?request.action, "leftover decision from the app");
            if let Err(err) = self
                .act(&config, &request.id, &request.host, request.action)
                .await
            {
                tracing::warn!(event = "dispatch.cleanup_failed", path = %request.id, host = %request.host, error = %err, "leftover decision not carried out");
                failed.push(err);
            }
        }
        // Removing build output changes no leftover; a full round would only hold the loop up.
        if decided {
            self.reconcile(&config).await;
        }
        if !failed.is_empty() {
            let mut now = HygieneStatus::load(&self.state_dir);
            now.errors.extend(failed);
            let _ = now.save(&self.state_dir);
        }
    }

    /// The person confirmed suggestion `id` of satellite `host` (#1680): the satellite checks it
    /// once more and removes it; its next reports bring the outcome and the bytes freed. A
    /// refusal (no suggestion any more, in use) shows there as well, so only an unreachable
    /// machine or an unexpected answer is an error here.
    async fn satellite_suggestion(
        &self,
        config: &Config,
        host: &str,
        id: &str,
    ) -> Result<(), String> {
        let Some(link) = self.fleet.snapshot().get(host).map(|f| f.link.clone()) else {
            return Err(format!("{host}: unknown worker machine"));
        };
        tracing::info!(event = "dispatch.suggestion_confirmed", host = %host, id = %id, "suggestion of a worker machine confirmed");
        let request = SatRequest::SuggestionRemove {
            scope: self.scope(config).await,
            id: id.to_owned(),
        };
        match gitoodo_core::satellite_client::call_once(&link, &request).await {
            Ok(SatReply::Ok) => Ok(()),
            Ok(SatReply::Error { message }) => {
                tracing::info!(event = "dispatch.suggestion_refused", host = %host, id = %id, reason = %message, "worker machine kept the suggestion");
                Ok(())
            }
            Ok(other) => Err(format!("{host}: unexpected answer {other:?}")),
            Err(err) => Err(format!("{host}: satellite unreachable: {err}")),
        }
    }

    /// Discards or backs up one leftover.
    async fn act(
        &self,
        config: &Config,
        id: &str,
        host: &str,
        action: LeftoverAction,
    ) -> Result<Option<String>, String> {
        if host != super::LOCAL {
            // The satellite holds no token (#886): it bundles the branch, this host pushes the
            // backup branch, and only then is the leftover removed there.
            let backup = if action == LeftoverAction::Backup {
                Some(self.satellite_backup(config, id, host).await?)
            } else {
                None
            };
            let errors = self
                .satellite_orders(host, config, vec![Order::Discard { id: id.to_owned() }])
                .await;
            return errors.into_iter().next().map_or(Ok(backup), Err);
        }
        let copies = self.copies(config).await;
        let targets = self.targets(config).await.unwrap_or_default();
        let place = Where::of(config).with_bases(&copies, &targets).await;
        let paths: Vec<PathBuf> = copies.iter().map(|c| c.path.clone()).collect();
        let (found, _) = place.collect(paths).await;
        let item = found
            .into_iter()
            .find(|f| f.id() == id)
            .ok_or_else(|| format!("{id} is gone already"))?;
        let key = Self::key_of(&item, &copies, &place.prefix);
        if self.in_use(key.as_deref()) {
            return Err(format!("{id} is in use by a worker"));
        }
        let backup = if action == LeftoverAction::Backup {
            Some(self.backup(&item, key.as_deref(), &place).await?)
        } else {
            None
        };
        // A start may have leased it during the backup (#2317): checked again under the turn.
        let _turn = self
            .removal_turn(key.as_deref(), item.path.as_deref())
            .await;
        if self.in_use(key.as_deref()) {
            return Err(format!("{id} is in use by a worker"));
        }
        let result = engine::discard(&item, &place.guard());
        self.log_removal(&item, key.as_deref(), Why::Unsaved, &result, super::LOCAL);
        result.map(|()| backup)
    }

    /// "Push as backup branch": commits unsaved files, pushes the branch as
    /// `<prefix>-backup/<rest>-<stamp>` with the account's token.
    async fn backup(
        &self,
        item: &Found,
        key: Option<&str>,
        place: &Where,
    ) -> Result<String, String> {
        let (account, repo, _) = key
            .and_then(parse_key)
            .ok_or("the repo of this leftover is not known")?;
        let access: GitAccess = self.git_access_for(&account, &repo)?;
        // An orphan folder's files go on a branch of the checkout its git link names.
        let branch = match (&item.path, item.orphan) {
            (Some(path), true) => apply::commit_orphan(
                path,
                &item.checkout,
                &place.base_of(&item.checkout),
                &place.guard(),
            )?,
            _ => item.branch.clone().ok_or("no branch to back up")?,
        };
        if let (Some(path), false, false) = (&item.path, item.missing, item.orphan) {
            apply::commit_unsaved(path, &place.guard())?;
        }
        let stamp = time::OffsetDateTime::now_utc().unix_timestamp().to_string();
        let backup = apply::backup_name(&branch, &place.prefix, &stamp);
        // From a scratch git directory (#release-gate H2): hooks and configuration of the
        // worker's checkout never take part in a token-carrying push.
        let pushed = gitoodo_core::worker_pr::push_ref(
            &item.checkout,
            &access.url,
            &format!("refs/heads/{branch}"),
            &backup,
            None,
            (&access.user, &access.token, &access.askpass),
        )
        .await
        .map(|_| ())
        .map_err(|e| e.to_string());
        log_step(key.unwrap_or_default(), super::LOCAL, &pushed);
        pushed?;
        tracing::info!(event = "dispatch.cleanup_backup", issue = %key.unwrap_or_default(), branch = %backup, "leftover pushed as a backup branch");
        Ok(backup)
    }

    /// "Push as backup branch" for a satellite's leftover (#886): the satellite commits the
    /// unsaved files and sends the branch as a git bundle; this host pushes it as
    /// `<prefix>-backup/<rest>-<stamp>` with the account's token from a scratch repository.
    async fn satellite_backup(
        &self,
        config: &Config,
        id: &str,
        host: &str,
    ) -> Result<String, String> {
        let link = self
            .fleet
            .snapshot()
            .get(host)
            .map(|f| f.link.clone())
            .ok_or_else(|| format!("{host}: satellite not known any more"))?;
        let request = SatRequest::HygieneBundle {
            scope: self.scope(config).await,
            id: id.to_owned(),
        };
        let (found, branch, bundle) =
            match gitoodo_core::satellite_client::call_once(&link, &request).await {
                Ok(SatReply::HygieneBundled {
                    found,
                    branch,
                    bundle,
                }) => (found, branch, bundle),
                Ok(SatReply::Error { message }) => return Err(format!("{host}: {message}")),
                Ok(other) => return Err(format!("{host}: unexpected answer {other:?}")),
                Err(err) => return Err(format!("{host}: satellite unreachable: {err}")),
            };
        let key = satellite_key(&found, config)
            .ok_or_else(|| format!("{host}: the repo of {id} is not known"))?;
        if self.in_use(Some(&key)) {
            return Err(format!("{host}: {id} is in use by a worker"));
        }
        let pushed = self.push_bundle(config, &key, &branch, &bundle).await;
        log_step(&key, host, &pushed.as_ref().map(drop).map_err(Clone::clone));
        let backup = pushed?;
        tracing::info!(event = "dispatch.cleanup_backup", issue = %key, host = %host, branch = %backup, "satellite leftover pushed as a backup branch");
        Ok(backup)
    }

    /// Pushes `branch` from a satellite's bundle as a backup branch; returns its name.
    async fn push_bundle(
        &self,
        config: &Config,
        key: &str,
        branch: &str,
        bundle: &str,
    ) -> Result<String, String> {
        let (account, repo, _) = parse_key(key).ok_or("the repo of this leftover is not known")?;
        let access: GitAccess = self.git_access_for(&account, &repo)?;
        let bytes = base64::Engine::decode(&base64::engine::general_purpose::STANDARD, bundle)
            .map_err(|_| "the bundle is not valid base64".to_owned())?;
        // Below Gitoodo's temp root; removed when `scratch` drops, also on an early return.
        let scratch =
            temp::scratch("backup").map_err(|e| format!("cannot create a scratch folder: {e}"))?;
        let dir = scratch.path();
        crate::worker_cmd::git_local(dir, &["init", "--bare", "--quiet"]).await?;
        let file = dir.join("incoming.bundle");
        std::fs::write(&file, bytes).map_err(|e| format!("cannot store the bundle: {e}"))?;
        let credentials = (
            access.user.as_str(),
            &access.token,
            access.askpass.as_path(),
        );
        let base = self
            .target_for(config, &account, &repo)
            .await?
            .target_branch()
            .await
            .ok_or("the target branch of this repository is not known")?;
        gitoodo_core::worker_pr::fetch_base(dir, &access.url, &base, credentials)
            .await
            .map_err(|e| e.to_string())?;
        let spec = format!("refs/heads/{branch}:refs/heads/{branch}");
        crate::worker_cmd::git_local(
            dir,
            &[
                "fetch",
                "--quiet",
                "--no-tags",
                &file.to_string_lossy(),
                &spec,
            ],
        )
        .await
        .map_err(|e| format!("the bundle does not apply to the base branch: {e}"))?;
        let stamp = time::OffsetDateTime::now_utc().unix_timestamp().to_string();
        let backup = apply::backup_name(branch, &config.dispatch.branch_prefix, &stamp);
        gitoodo_core::worker_pr::push_ref(
            dir,
            &access.url,
            &format!("refs/heads/{branch}"),
            &backup,
            None,
            credentials,
        )
        .await
        .map_err(|e| e.to_string())?;
        Ok(backup)
    }

    /// The worktree root's volume for `hygiene.json`, from the last disk reading.
    fn disk_state(&self) -> Option<DiskState> {
        let report = self.hub.disk_report()?;
        let volume = report
            .volumes
            .iter()
            .find(|v| v.roles.contains(&disk::Role::Worktrees))?;
        Some(DiskState {
            free_bytes: volume.free_bytes?,
            total_bytes: volume.total_bytes?,
            min_free_bytes: volume.low_bytes,
            low: volume.level >= disk::Level::Low,
        })
    }

    /// The budget for Gitoodo's own build output before new local workers (#1418, #1804): its
    /// build output as of the last measurement plus the build a new worker of the issue's
    /// repository is expected to make (the largest seen in that repository) must stay within
    /// the budget and leave the disk above its warning level. Records the room on the hub, so
    /// each issue is admitted by its own repository's build; logs a change of the repositories
    /// held back. Returns the hold while not even the smallest build of a dispatching repository
    /// fits (no new local worker at all), stored for the Storage page; `None` otherwise (also
    /// before the first measurement).
    pub(super) fn build_budget(&self, config: &Config) -> Option<priority::Hold> {
        let status = storage::StorageStatus::load(&self.state_dir);
        let expected: BTreeMap<String, u64> = config
            .repos
            .iter()
            .map(|r| {
                (
                    r.full_name.clone(),
                    priority::expected(status.expected.get(&r.full_name).copied()),
                )
            })
            .collect();
        let dispatching: Vec<&String> = config
            .repos
            .iter()
            .filter(|r| r.state.dispatches())
            .map(|r| &r.full_name)
            .collect();
        let smallest = dispatching
            .iter()
            .filter_map(|r| expected.get(*r).copied())
            .min()
            .unwrap_or(priority::DEFAULT_EXPECTED_BYTES);
        let measured = status.disk.map(|usage| {
            let own = usage.build_bytes.saturating_add(usage.busy_build_bytes);
            let budget = priority::budget(config.dispatch.build_budget_gb);
            let (free, low) = nudge_disk(&self.hub).map_or((u64::MAX, 0), |d| (d.free, d.low));
            (own, budget, free, low)
        });
        let room = super::BuildRoom {
            room: measured.map(|(own, budget, free, low)| priority::room(own, budget, free, low)),
            expected,
        };
        let held_before: Vec<String> = {
            let before = self.hub.build_room();
            dispatching
                .iter()
                .filter(|r| before.holds(r))
                .map(|r| (*r).clone())
                .collect()
        };
        let held_now: Vec<String> = dispatching
            .iter()
            .filter(|r| room.holds(r))
            .map(|r| (*r).clone())
            .collect();
        if held_now != held_before {
            tracing::info!(
                event = "dispatch.build_budget_repos",
                held = ?held_now,
                room_bytes = room.room,
                "repositories whose new worker's build does not fit here changed"
            );
        }
        // What the status line under "Für dich frei halten" shows (#1809): what stays free,
        // the room left and which repositories wait for how much.
        let keep_free = measured.map_or(0, |(.., low)| low);
        let left = room.room.filter(|r| *r != priority::NO_CAP);
        let mut held: Vec<storage::HeldRepo> = held_now
            .iter()
            .map(|r| {
                let need = room.expected(r);
                storage::HeldRepo {
                    repo: r.clone(),
                    need,
                    short: need.saturating_sub(left.unwrap_or(0)),
                }
            })
            .collect();
        held.sort_by(|a, b| a.short.cmp(&b.short).then_with(|| a.repo.cmp(&b.repo)));
        self.hub.set_build_room(room);
        let hold = measured.and_then(|(own, budget, free, low)| {
            match priority::admit(own, smallest, budget, free, low) {
                priority::Admit::Start => None,
                priority::Admit::Hold { over, why } => Some((why, over, own, smallest, budget)),
            }
        });
        let was = self.hub.build_held.swap(hold.is_some(), Ordering::Relaxed);
        if (hold.is_some() && !was) || held_now.len() > held_before.len() {
            // Measure (and remove what may go) at the next round instead of in 15 minutes.
            self.hygiene.usage_at.store(0, Ordering::Relaxed);
        }
        let name = hold.map(|(why, ..)| why.name().to_owned());
        let shown = status
            .budget
            .as_ref()
            .map(|b| (b.keep_free, b.room, b.held.clone()));
        if shown.is_some() && shown != Some((keep_free, left, held.clone())) {
            let _ = storage::update(&self.state_dir, |s| {
                if let Some(b) = s.budget.as_mut() {
                    b.keep_free = keep_free;
                    b.room = left;
                    b.held.clone_from(&held);
                }
            });
        }
        if was != hold.is_some() || status.budget.as_ref().and_then(|b| b.hold.clone()) != name {
            match hold {
                Some((why, over, own, expected, budget)) => tracing::warn!(
                    event = "dispatch.build_budget_hold",
                    reason = why.name(),
                    over_bytes = over,
                    own_bytes = own,
                    expected_bytes = expected,
                    budget_bytes = (budget != priority::NO_CAP).then_some(budget),
                    keep_free_bytes = keep_free,
                    "not even the smallest new worker's build fits above what stays free for the user: no new local worker until there is room"
                ),
                None => tracing::info!(
                    event = "dispatch.build_budget_ok",
                    "a new worker's build fits again"
                ),
            }
            let _ = storage::update(&self.state_dir, |s| {
                if let Some(b) = s.budget.as_mut() {
                    b.hold.clone_from(&name);
                }
            });
        }
        hold.map(|(why, ..)| why)
    }

    /// The disk guard before new workers (#771): whether this machine's disk runs low, from the
    /// last reading (taken now when there is none yet).
    pub(super) async fn disk_guard(&self, config: &Config) -> bool {
        if self.hub.disk_report().is_none() {
            self.disk_reading(config).await;
        }
        self.hub.disk_low.load(Ordering::Relaxed)
    }

    /// Every [`DISK_EVERY`] (#970): reads the disk and pauses or resumes the workers.
    pub(super) async fn disk_tick(&self) {
        if let Some(config) = self.last_good_config() {
            self.disk_reading(&config).await;
        }
    }

    /// One disk reading (#970) of the worktree root's and the app data's volume, with the
    /// satellites' reports: logs a change of level, pauses this machine's workers while the
    /// disk is critically full and resumes them once it is not, and on running low cleans up
    /// and measures what fills the disk.
    async fn disk_reading(&self, config: &Config) {
        let mut steps = super::chores::Steps::default();
        let d = &config.dispatch;
        let guard = d.disk_guard();
        let places = disk::places(&Where::of(config).root, &self.state_dir);
        let previous = self.hub.disk_report().unwrap_or_default();
        let hub = std::sync::Arc::clone(&self.hub);
        let reading = super::chores::LocalIo::Filesystem
            .blocking(move || {
                let mut report = disk::measure(&previous, &places, guard, disk::space);
                report.paused = hub.hold_for_disk(report.level == disk::Level::Critical);
                (previous, report)
            })
            .await;
        steps.done("filesystem");
        let Ok((previous, report)) = reading else {
            return;
        };
        let hosts: BTreeMap<String, disk::Report> = self
            .fleet
            .snapshot()
            .into_iter()
            .filter_map(|(name, f)| {
                // Also a machine that is fine but offers suggestions or removes one the person
                // confirmed (#1680): the Storage page lists them.
                f.disk
                    .filter(|d| {
                        f.online
                            && (d.level > disk::Level::Ok
                                || !d.suggestions.is_empty()
                                || !d.removals.is_empty())
                    })
                    .map(|d| (name, d))
            })
            .collect();
        let was = previous.level;
        let level = report.level;
        let free = report.worst().and_then(|v| v.free_bytes).unwrap_or(0);
        let path = report.worst().map(|v| v.path.clone()).unwrap_or_default();
        let paused = report.paused;
        let worktrees = report
            .volumes
            .iter()
            .find(|v| v.roles.contains(&disk::Role::Worktrees))
            .cloned();
        if let Some((free, low)) = worktrees
            .as_ref()
            .and_then(|v| v.free_bytes.map(|f| (f, v.low_bytes)))
            && free >= disk::cleanup_bounds(low).0
        {
            self.hygiene
                .unlinked_files
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clear();
        }
        self.hub.set_disk(report, hosts);
        // A pass that ended is settled with this reading; then a low disk that is owed one
        // gets it before the app says anything.
        self.hub.update_cleanup(|c| c.after_reading(level));
        steps.done("report");
        self.auto_build_output(config, worktrees.as_ref(), level, level > was)
            .await;
        steps.done("build_output");
        steps.note_slow("disk");
        if level == was {
            return;
        }
        match level {
            disk::Level::Critical => tracing::warn!(
                event = "dispatch.disk_critical",
                free_bytes = free,
                path = %path,
                paused,
                "disk almost full: workers paused"
            ),
            disk::Level::Low => tracing::warn!(
                event = "dispatch.disk_low",
                free_bytes = free,
                path = %path,
                "little disk space: no new local worker"
            ),
            disk::Level::Ok => {
                tracing::info!(event = "dispatch.disk_ok", "disk space ok again");
            }
        }
        if was == disk::Level::Ok {
            self.hygiene.usage_at.store(0, Ordering::Relaxed);
            self.reconcile(config).await;
        }
    }

    /// Deletes remote `<prefix>/*` branches without pull request, lease or local work after the
    /// grace (#771), at most [`remote::MAX_PER_ROUND`] per round, one per second, each logged.
    async fn remote_round(&self, config: &Config) {
        let hours = config.dispatch.remote_branch_grace_hours;
        if hours == 0 {
            return;
        }
        let Ok(targets) = self.targets(config).await else {
            return;
        };
        let prefix = config.dispatch.branch_prefix.clone();
        let mut seen = remote::Seen::load(&self.state_dir);
        let leases = LeaseStore::load(&self.lease_file()).unwrap_or_default();
        let mut budget = remote::MAX_PER_ROUND;
        let mut deleted = 0;
        for target in &targets {
            let (account, repo) = (&target.config.account_id, &target.repo.full_name);
            if budget == 0 || !config.rule_on(account, repo, Rule::Sweep) {
                continue;
            }
            let repo_key = format!("{account}/{repo}");
            let Ok(branches) = target.adapter.list_branches(&target.repo, &prefix).await else {
                continue;
            };
            let names: Vec<String> = branches.iter().map(|b| b.name.clone()).collect();
            seen.keep_only(&repo_key, &names);
            if branches.is_empty() {
                continue;
            }
            let Ok(open) = target.adapter.open_pull_heads(&target.repo).await else {
                continue;
            };
            let copy = self.local_copy(config, account, repo).await;
            let keys = names.iter().filter_map(|n| {
                gitoodo_core::hygiene::issue_number(n, &prefix).map(|k| issue_key(account, repo, k))
            });
            let states = Self::issue_states(std::slice::from_ref(target), keys).await;
            let now = now_secs();
            let inputs: Vec<remote::Input> = branches
                .iter()
                .map(|b| {
                    let key = gitoodo_core::hygiene::issue_number(&b.name, &prefix)
                        .map(|n| issue_key(account, repo, n));
                    remote::Input {
                        name: b.name.clone(),
                        committed_at: b.committed_at,
                        first_seen: seen.note(&repo_key, &b.name, now),
                        open_pull: open.contains(&b.name),
                        leased: leases.iter().any(|l| l.branch == b.name)
                            || key.as_deref().is_some_and(|k| self.in_use(Some(k))),
                        local_work: local_branch(&copy, &b.name),
                        issue: key
                            .and_then(|k| states.get(&k).copied())
                            .unwrap_or(IssueState::Unknown),
                    }
                })
                .collect();
            let grace = i64::from(hours) * 3600;
            for name in remote::plan(&inputs, now, grace, budget) {
                // Push rounds run at this round's awaits (#2105): an issue leased since the
                // list keeps its branch.
                if self.branch_in_use(account, repo, &prefix, &name) {
                    continue;
                }
                let result = target
                    .adapter
                    .delete_remote_branch(&target.repo, &name)
                    .await
                    .map_err(|e| e.to_string());
                log_step(&format!("{repo_key}:{name}"), "forge", &result);
                match &result {
                    Ok(()) => {
                        deleted += 1;
                        tracing::info!(event = "dispatch.cleanup_remote_branch", repo = %repo, branch = %name, "stale remote branch deleted");
                    }
                    Err(err) => {
                        tracing::warn!(event = "dispatch.cleanup_failed", repo = %repo, branch = %name, error = %err, "remote branch not deleted")
                    }
                }
                budget = budget.saturating_sub(1);
                tokio::time::sleep(std::time::Duration::from_millis(REMOTE_PAUSE_MS)).await;
            }
        }
        if let Err(err) = seen.save(&self.state_dir) {
            tracing::warn!(event = "dispatch.cleanup_status", error = %err, "remote branch record not saved");
        }
        self.hygiene
            .remote_deleted
            .store(deleted, Ordering::Relaxed);
    }

    /// Whether a lease names `branch` or its issue is in use now; an unreadable lease file
    /// counts as in use.
    fn branch_in_use(&self, account: &str, repo: &str, prefix: &str, branch: &str) -> bool {
        let key = gitoodo_core::hygiene::issue_number(branch, prefix)
            .map(|n| issue_key(account, repo, n));
        LeaseStore::load(&self.lease_file())
            .map_or(true, |leases| leases.iter().any(|l| l.branch == branch))
            || key.as_deref().is_some_and(|k| self.in_use(Some(k)))
    }

    /// The hosts' unused program copies, `git worktree prune`, and in Gitoodo's own clones
    /// `remote prune` and `gc --auto` (#771).
    async fn maintenance(&self, config: &Config) {
        self.sweep_host_programs().await;
        let place = Where::of(config);
        for copy in self.copies(config).await {
            if !copy.path.join(".git").exists() {
                continue;
            }
            let owner = maint::owner(&copy.path, &place.clone_root);
            let access = (owner == maint::Owner::Gitoodo)
                .then(|| self.git_access_for(&copy.account, &copy.repo).ok())
                .flatten();
            let path = copy.path.clone();
            let problems = super::chores::LocalIo::Git
                .blocking(move || {
                    let auth = access.as_ref().map(|a| worktree::Auth {
                        user: &a.user,
                        token: &a.token,
                        askpass: &a.askpass,
                        url: &a.url,
                    });
                    maint::run(&path, owner, auth.as_ref())
                })
                .await
                .unwrap_or_default();
            let result = problems.first().map_or(Ok(()), |p| Err(p.clone()));
            log_step(&copy.repo, super::LOCAL, &result);
            for problem in problems {
                tracing::debug!(event = "dispatch.cleanup_maintenance", repo = %copy.repo, error = %problem, "maintenance step failed");
            }
        }
    }

    /// After a removal by the sweep: the local branch goes too once its work is on the base or
    /// its issue is closed without unsaved commits (#771).
    pub(super) fn drop_branch(
        config: &Config,
        clone: &Path,
        branch: &str,
        base: Option<&str>,
        issue_open: Option<bool>,
    ) {
        let place = Where::of(config);
        // Without a target branch nothing is known to be merged: the branch stays.
        let Some(base) = base else {
            return;
        };
        let facts = scan::facts(clone, None, Some(branch), base);
        let done = facts.known
            && (facts.merged() || (issue_open == Some(false) && facts.unique_commits == 0));
        if !done {
            return;
        }
        let result = apply::delete_branch(clone, branch, &place.guard());
        log_step(branch, super::LOCAL, &result);
        if let Err(err) = result {
            tracing::warn!(event = "dispatch.cleanup_failed", branch = %branch, error = %err, "branch not deleted");
        }
    }
}

/// Writes the ownership marker into a new worktree (#771) and records it for the agent clean-up
/// (#971); a failure is logged, the worktree is still recognised by its folder and branch.
pub(super) fn mark(path: &Path, key: &str, branch: &str, host: &str, state_dir: &Path) {
    if let Err(err) = agent_cleanup::ledger::record(state_dir, path) {
        tracing::debug!(event = "dispatch.agent_ledger", error = %err, "worktree not recorded for the agent clean-up");
    }
    let written = marker::write(
        path,
        &marker::Marker {
            issue: key.to_owned(),
            branch: branch.to_owned(),
            created_at: now_secs(),
            host: host.to_owned(),
        },
    );
    if let Err(err) = written {
        tracing::warn!(event = "dispatch.marker_failed", issue = %key, error = %err, "ownership marker not written");
    }
}

/// Whether the checkout has the local branch `name`.
fn local_branch(checkout: &Path, name: &str) -> bool {
    std::process::Command::new("git")
        .arg("-C")
        .arg(checkout)
        .args([
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("refs/heads/{name}"),
        ])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// The issue key of a satellite item: its marker, else the repo whose short name is the clone's
/// folder name.
/// The issue number of a found item: from its branch, or for an orphan folder that still names
/// its checkout from the folder (`<root>/<repo>/<n>`).
fn issue_number_of(found: &Found, prefix: &str) -> Option<u64> {
    if found.orphan {
        let path = found.path.as_deref()?;
        if found.checkout == path {
            return None;
        }
        return gitoodo_core::hygiene::orphan::repo_and_number(path).map(|(_, n)| n);
    }
    gitoodo_core::hygiene::issue_number(found.branch.as_deref()?, prefix)
}

/// The leftover of a reported item; one whose repository is not known cannot be backed up.
fn leftover_of(found: &Found, host: &str, why: Why, key: Option<&str>, now: i64) -> Leftover {
    let mut leftover = engine::leftover(found, host, why, key, now);
    if key.is_none() && leftover.blocked.is_none() {
        leftover.block(Blocked::RepoUnknown);
    }
    leftover
}

fn satellite_key(found: &Found, config: &Config) -> Option<String> {
    if let Some(m) = &found.marker {
        return Some(m.issue.clone());
    }
    let number = issue_number_of(found, &config.dispatch.branch_prefix)?;
    let folder = found.checkout.file_name()?.to_string_lossy().into_owned();
    let mut matching = config
        .repos
        .iter()
        .filter(|r| short_name(&r.full_name) == folder);
    let repo = matching.next()?;
    // Two repos with the same short name: cannot tell.
    if matching.next().is_some() {
        return None;
    }
    Some(issue_key(&repo.account_id, &repo.full_name, number))
}

/// Captured before forge reads; concurrent writers must keep their new records.
pub(super) struct PruneSnapshot {
    resolver: gitoodo_core::resolver::Resolvers,
    stall: gitoodo_core::stall::Stalls,
    feedback: gitoodo_core::review_feedback::Notes,
    review: gitoodo_core::pr_review::store::Records,
    branches: gitoodo_core::orchestration::dispatch::overlap::BranchFiles,
    faults: gitoodo_core::orchestration::dispatch::fault::Ledger,
}

impl PruneSnapshot {
    pub(super) fn load(dir: &Path) -> Self {
        Self {
            resolver: gitoodo_core::resolver::load_persisted(dir),
            stall: gitoodo_core::stall::load(dir),
            feedback: gitoodo_core::review_feedback::load(dir),
            review: gitoodo_core::pr_review::store::load(dir),
            branches: gitoodo_core::orchestration::dispatch::overlap::BranchFiles::load(dir),
            faults: gitoodo_core::orchestration::dispatch::fault::Ledger::load(dir),
        }
    }
}

/// A restart starts a new grace period; a reopen or an unknown state resets it.
fn closed_beyond_grace(
    since: &mut BTreeMap<String, i64>,
    states: &BTreeMap<String, (IssueState, i64)>,
    now: i64,
) -> BTreeSet<String> {
    since.retain(|key, _| {
        states
            .get(key)
            .is_some_and(|(state, _)| *state == IssueState::Closed)
    });
    states
        .iter()
        .filter_map(|(key, (state, updated))| {
            if *state != IssueState::Closed {
                return None;
            }
            let at = since.entry(key.clone()).or_insert(now);
            // A reopen/reclose can happen entirely between polls. Forge updates reset
            // the grace even when both observations say Closed.
            *at = (*at).max(*updated);
            (now.saturating_sub(*at) >= 3600).then(|| key.clone())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const GIB: u64 = 1024 * 1024 * 1024;

    #[cfg(unix)]
    fn git_in(dir: &Path, args: &[&str]) {
        let ok = std::process::Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@t"])
            .args(args)
            .current_dir(dir)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .output()
            .unwrap()
            .status
            .success();
        assert!(ok, "git {args:?}");
    }

    /// #2105: worker ends and push rounds run at the reconcile round's awaits, so a worktree
    /// may hold new work by the time its removal comes. The facts read again right before it
    /// show that; unchanged ones read the same, or nothing would ever be removed.
    #[cfg(unix)]
    #[test]
    fn a_removal_reads_the_facts_again_and_waits_when_a_worker_changed_them() {
        let tmp = tempfile::tempdir().unwrap();
        let checkout = tmp.path().join("app");
        std::fs::create_dir_all(&checkout).unwrap();
        git_in(&checkout, &["init", "-q", "-b", "dev"]);
        std::fs::write(checkout.join("README"), "x").unwrap();
        git_in(&checkout, &["add", "."]);
        git_in(&checkout, &["commit", "-qm", "x"]);
        git_in(
            &checkout,
            &["update-ref", "refs/remotes/origin/dev", "HEAD"],
        );
        let path = tmp.path().join("wt/app/7");
        let p = path.to_string_lossy().into_owned();
        git_in(
            &checkout,
            &["worktree", "add", "-q", "-b", "gitoodo/7-x", &p],
        );
        let scanned = |found: &Found| Found {
            facts: scan::facts(
                &found.checkout,
                found.path.as_deref(),
                found.branch.as_deref(),
                "dev",
            ),
            ..found.clone()
        };
        let found = scanned(&Found {
            checkout: checkout.clone(),
            path: Some(path.clone()),
            branch: Some("gitoodo/7-x".to_owned()),
            marker: None,
            missing: false,
            orphan: false,
            contents: None,
            facts: scan::Facts::default(),
        });
        assert!(found.facts.known);
        let place = Where {
            root: tmp.path().join("wt"),
            clone_root: tmp.path().to_path_buf(),
            prefix: "gitoodo".to_owned(),
            bases: BTreeMap::from([(canon(&checkout), "dev".to_owned())]),
        };
        let pulls = BTreeMap::new();
        assert!(!Dispatcher::changed_since_scan(&found, &place, None));
        assert!(!Dispatcher::changed_since_scan(
            &found,
            &place,
            Some(&pulls)
        ));

        // A worker left a file there,
        std::fs::write(path.join("draft.txt"), "work").unwrap();
        assert!(Dispatcher::changed_since_scan(&found, &place, None));
        // and committed it.
        git_in(&path, &["add", "."]);
        git_in(&path, &["commit", "-qm", "work"]);
        assert!(Dispatcher::changed_since_scan(&found, &place, None));
        // A scan after that reads the same again.
        assert!(!Dispatcher::changed_since_scan(
            &scanned(&found),
            &place,
            None
        ));
        // An orphan folder keeps its scan.
        let orphan = Found {
            orphan: true,
            ..found
        };
        assert!(!Dispatcher::changed_since_scan(&orphan, &place, None));
    }

    fn measured(key: Option<&str>, used: storage::CopyUse, bytes: &[u64]) -> Measured {
        Measured {
            key: key.map(str::to_owned),
            path: PathBuf::from("/w"),
            used,
            parked: false,
            folders: bytes
                .iter()
                .enumerate()
                .map(|(i, b)| (format!("f{i}"), *b))
                .collect(),
        }
    }

    /// #2574: a worker ended while the disk ran low and its restart waited for the space its
    /// own 38 GB of build output held. Counted as held, that build output never went and the
    /// disk filled up; a restart that waits counts as a paused worker, whose build output goes.
    /// Unix only, like the dispatcher test helpers it uses.
    #[cfg(unix)]
    #[tokio::test]
    async fn the_build_output_of_a_restart_that_waits_for_space_goes() {
        use super::super::tests::{bare_dispatcher, fast, meta, sh};
        let dir = tempfile::tempdir().unwrap();
        let (hub, _rx) = fast(6000, 3);
        let d = bare_dispatcher(dir.path(), Arc::clone(&hub));
        let key = "acc/o/r#2549";
        assert!(!d.restart_waits(key));
        d.deferred.lock().unwrap().push((meta(key), sh("true"), 1));
        assert!(d.restart_waits(key));
        let mut tree = measured(Some(key), storage::CopyUse::Held, &[38 * GIB]);
        tree.parked = d.restart_waits(key);
        let phase = priority::phase(use_of(&hub, &tree));
        assert_eq!(phase, Ok(priority::Phase::Waiting(priority::Wait::Paused)));
        let plan = priority::plan(
            &[priority::Candidate {
                key: key.to_owned(),
                phase: phase.unwrap(),
                bytes: tree.bytes(),
                incremental: 0,
                building: false,
            }],
            true,
        );
        assert_eq!(plan.takes.len(), 1);
        assert_eq!(plan.takes[0].bytes, 38 * GIB);
        // Held otherwise (a lease, another machine), it still stays.
        tree.parked = false;
        assert_eq!(
            priority::phase(use_of(&hub, &tree)),
            Err(priority::Skip::Held)
        );
    }

    /// #1804: 44 GB free, 16 GB kept for the user, a 58 GB build waits. The pass for a low disk
    /// would not start (free is above twice the level); the wait starts it with the missing
    /// space as its goal, under the same rate limit, and the wait is announced only after it.
    /// Unix only, like the dispatcher test helpers it uses.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_build_that_waits_starts_the_clean_up_with_the_missing_space_as_goal() {
        let dir = tempfile::tempdir().unwrap();
        let (hub, _rx) = super::super::tests::fast(6000, 3);
        let d = super::super::tests::bare_dispatcher(dir.path(), Arc::clone(&hub));
        let config = Config::default();
        let (low, free) = (16 * GIB, 44 * GIB);
        let volume = disk::Volume {
            roles: vec![disk::Role::Worktrees],
            path: "/w".to_owned(),
            free_bytes: Some(free),
            total_bytes: Some(500 * GIB),
            low_bytes: low,
            critical_bytes: low / 2,
            level: disk::Level::Ok,
            free_up_bytes: 0,
        };
        hub.set_build_room(super::super::BuildRoom {
            room: Some(free - low),
            expected: BTreeMap::from([("o/big".to_owned(), 58 * GIB)]),
        });
        // A removal runs already: the pass is refused and nothing on this machine is touched,
        // but what it would free up to is set.
        d.hygiene.build_busy.store(true, Ordering::SeqCst);

        // Nothing waits: no pass, nothing held.
        d.auto_build_output(&config, Some(&volume), disk::Level::Ok, false)
            .await;
        assert_eq!(d.hygiene.low_goal.load(Ordering::Relaxed), 0);
        assert!(hub.disk_cleanup().build_settled());

        // The build waits: a pass is owed, the wait is not announced yet,
        d.note_build_waits(BTreeSet::from(["o/big".to_owned()]));
        assert!(hub.disk_cleanup().build_owed());
        assert!(!hub.disk_cleanup().build_settled());
        // and the pass is due with the missing space as its goal.
        d.auto_build_output(&config, Some(&volume), disk::Level::Ok, false)
            .await;
        let goal = low + 58 * GIB + disk::margin(low);
        assert_eq!(d.hygiene.low_goal.load(Ordering::Relaxed), goal);
        assert_eq!(d.hygiene.low_need.load(Ordering::Relaxed), goal - free);
        assert!(!hub.disk_cleanup().build_settled(), "refused: tried again");

        // The pass ran a minute ago: the rate limit holds; that pass counts, and the wait may be
        // announced.
        d.hygiene.low_goal.store(0, Ordering::Relaxed);
        d.hygiene.auto_at.store(now_secs() - 60, Ordering::Relaxed);
        d.auto_build_output(&config, Some(&volume), disk::Level::Ok, false)
            .await;
        assert_eq!(
            d.hygiene.low_goal.load(Ordering::Relaxed),
            0,
            "no second pass"
        );
        assert!(hub.disk_cleanup().build_settled());

        // A pass that ran and ended settles the wait at the next reading.
        d.note_build_waits(BTreeSet::new());
        d.note_build_waits(BTreeSet::from(["o/big".to_owned()]));
        assert!(!hub.disk_cleanup().build_settled());
        hub.update_cleanup(|c| {
            c.running = true;
            c.reread = true;
        });
        hub.update_cleanup(|c| c.after_reading(disk::Level::Ok));
        assert!(hub.disk_cleanup().build_settled());

        // The guard is off: freeing the disk does not help, the wait is announced at once.
        d.note_build_waits(BTreeSet::new());
        d.note_build_waits(BTreeSet::from(["o/big".to_owned()]));
        d.hygiene.auto_at.store(0, Ordering::Relaxed);
        let off = disk::Volume {
            low_bytes: 0,
            ..volume
        };
        d.auto_build_output(&config, Some(&off), disk::Level::Ok, false)
            .await;
        assert_eq!(d.hygiene.low_goal.load(Ordering::Relaxed), 0);
        assert!(hub.disk_cleanup().build_settled());
    }

    /// #2533: a lasting full disk or build budget asks for one pass past the back-off, also
    /// while the disk is far from low and only the cap from the file holds the build, where the
    /// regular passes do not run. A refused pass (another removal runs) stays owed.
    #[cfg(unix)]
    #[tokio::test]
    async fn the_remedy_for_a_lasting_blockade_starts_one_pass_past_the_back_off() {
        let dir = tempfile::tempdir().unwrap();
        let (hub, _rx) = super::super::tests::fast(6000, 3);
        let d = super::super::tests::bare_dispatcher(dir.path(), Arc::clone(&hub));
        let config = Config::default();
        let low = 16 * GIB;
        let volume = disk::Volume {
            roles: vec![disk::Role::Worktrees],
            path: "/w".to_owned(),
            free_bytes: Some(200 * GIB),
            total_bytes: Some(500 * GIB),
            low_bytes: low,
            critical_bytes: low / 2,
            level: disk::Level::Ok,
            free_up_bytes: 0,
        };
        // Nothing on this machine is touched: the pass is refused.
        d.hygiene.build_busy.store(true, Ordering::SeqCst);
        // A pass a minute ago: the back-off holds, and the disk is fine anyway.
        d.hygiene.auto_at.store(now_secs() - 60, Ordering::Relaxed);
        d.auto_build_output(&config, Some(&volume), disk::Level::Ok, false)
            .await;
        assert_eq!(d.hygiene.low_goal.load(Ordering::Relaxed), 0, "no pass");

        d.remedy_space();
        assert!(d.hygiene.read_disk.load(Ordering::Relaxed), "read at once");
        d.auto_build_output(&config, Some(&volume), disk::Level::Ok, false)
            .await;
        let (_, goal) = disk::cleanup_bounds(low);
        assert_eq!(d.hygiene.low_goal.load(Ordering::Relaxed), goal);
        assert!(
            d.hygiene.remedy_due.load(Ordering::Relaxed),
            "refused: the next reading runs it"
        );
    }

    #[test]
    fn a_repository_expects_the_median_of_its_copies_largest_builds() {
        let day = 24 * 60 * 60;
        let mut status = storage::StorageStatus::default();
        let copies = [
            measured(Some("acc/o/a#1"), storage::CopyUse::Worker, &[3 * GIB, GIB]),
            measured(
                Some("acc/o/b#2"),
                storage::CopyUse::Free,
                &[5 * GIB, 2 * GIB],
            ),
            measured(Some("acc/o/b#3"), storage::CopyUse::Held, &[GIB]),
            // Removed meanwhile, or without a known issue: says nothing.
            measured(Some("acc/o/c#4"), storage::CopyUse::Free, &[]),
            measured(None, storage::CopyUse::Free, &[50 * GIB]),
        ];
        expected_builds(&copies, &mut status, day);
        // Two copies of o/b (7 and 1 GiB): the middle, not the largest.
        assert_eq!(
            status.expected,
            BTreeMap::from([("o/a".to_owned(), 4 * GIB), ("o/b".to_owned(), 4 * GIB)])
        );
        // One copy that built everything once (58 GiB) among copies of 3 to 5 GiB does not hold
        // every worker of the repository back (#1804).
        for (n, bytes) in [(5, 3 * GIB), (6, 5 * GIB), (7, 58 * GIB), (8, 4 * GIB)] {
            let key = format!("acc/o/d#{n}");
            expected_builds(
                &[measured(Some(&key), storage::CopyUse::Free, &[bytes])],
                &mut status,
                day,
            );
        }
        assert_eq!(status.expected["o/d"], 4 * GIB + GIB / 2);
        // A copy counts with its largest build: a smaller reading after a removal does not lower it,
        let small = measured(Some("acc/o/a#1"), storage::CopyUse::Worker, &[GIB]);
        expected_builds(std::slice::from_ref(&small), &mut status, 2 * day);
        assert_eq!(status.expected["o/a"], 4 * GIB);
        // and after a week it gives way to what the copy holds now.
        expected_builds(&[small], &mut status, 9 * day);
        assert_eq!(status.expected["o/a"], GIB);
        // At most a dozen copies per repository: the oldest go.
        for n in 0..20 {
            let key = format!("acc/o/e#{n}");
            let bytes = if n < 10 { 50 * GIB } else { 2 * GIB };
            expected_builds(
                &[measured(Some(&key), storage::CopyUse::Free, &[bytes])],
                &mut status,
                day + n,
            );
        }
        assert_eq!(
            status.expected_copies["o/e"].len(),
            storage::EXPECTED_COPIES
        );
        assert_eq!(status.expected["o/e"], 2 * GIB);
    }

    /// Values measured the old way (linked files counted twice, #2068 follow-up) are dropped
    /// once: they held workers back for room they did not need.
    #[test]
    fn expected_builds_of_the_old_measurement_are_dropped() {
        let mut status = storage::StorageStatus {
            expected: BTreeMap::from([("o/a".to_owned(), 60 * GIB), ("o/z".to_owned(), 80 * GIB)]),
            ..storage::StorageStatus::default()
        };
        expected_builds(
            &[measured(
                Some("acc/o/a#1"),
                storage::CopyUse::Worker,
                &[2 * GIB],
            )],
            &mut status,
            100,
        );
        assert_eq!(
            status.expected,
            BTreeMap::from([("o/a".to_owned(), 2 * GIB)])
        );
        assert_eq!(status.expected_measure, storage::EXPECTED_MEASURE);
        // An old file without the new fields still loads.
        let old: storage::StorageStatus =
            serde_json::from_str(r#"{"expected":{"o/a":64424509440}}"#).unwrap();
        assert_eq!(old.expected_measure, 0);
        assert!(old.expected_at.is_empty());
    }

    #[test]
    fn the_user_s_removal_and_one_for_a_low_disk_show_from_their_start() {
        assert!(!BuildWhy::Asked.auto());
        assert!(BuildWhy::Low.auto());
        assert!(BuildWhy::Finished(BTreeSet::new()).auto());
        // The page says an automatic removal for a low disk runs, not "not started yet".
        assert!(BuildWhy::Asked.shown_from_start());
        assert!(BuildWhy::Low.shown_from_start());
        assert!(!BuildWhy::Finished(BTreeSet::new()).shown_from_start());
    }

    #[test]
    fn in_review_issues_stay_active_for_worktree_hygiene() {
        let mut issue = gitoodo_core::model::Issue {
            repo: "o/r".into(),
            number: 2321,
            title: "t".into(),
            body: String::new(),
            labels: vec!["in-review".into()],
            assignees: Vec::new(),
            author: "a".into(),
            last_commenter: None,
            comments: 0,
            open: true,
            kind: gitoodo_core::model::IssueKind::Issue,
            html_url: String::new(),
            updated_at: time::OffsetDateTime::UNIX_EPOCH,
        };
        assert_eq!(state_of(&issue), IssueState::Active);
        issue.labels = vec!["in-progress".into()];
        assert_eq!(state_of(&issue), IssueState::Active);
        issue.labels = vec!["stalled".into()];
        assert_eq!(state_of(&issue), IssueState::Waiting);
        issue.open = false;
        assert_eq!(state_of(&issue), IssueState::Closed);
    }
}

#[cfg(test)]
mod state_pruning_tests {
    use super::*;
    #[test]
    fn a_reclose_between_polls_gets_a_new_grace_period() {
        let mut since = BTreeMap::from([("issue".into(), 1)]);
        let states = BTreeMap::from([("issue".into(), (IssueState::Closed, 3590))]);
        assert!(closed_beyond_grace(&mut since, &states, 3601).is_empty());
        assert_eq!(
            closed_beyond_grace(&mut since, &states, 7190),
            BTreeSet::from(["issue".into()])
        );
    }

    #[test]
    fn keeps_open_fresh_and_unknown_and_resets_reopened() {
        let mut since =
            BTreeMap::from([("old".into(), 1), ("open".into(), 1), ("unknown".into(), 1)]);
        let states = BTreeMap::from([
            ("old".into(), (IssueState::Closed, 0)),
            ("fresh".into(), (IssueState::Closed, 0)),
            ("open".into(), (IssueState::Open, 0)),
            ("unknown".into(), (IssueState::Unknown, 0)),
        ]);
        assert_eq!(
            closed_beyond_grace(&mut since, &states, 3601),
            BTreeSet::from(["old".into()])
        );
        assert!(!since.contains_key("open"));
        assert!(!since.contains_key("unknown"));
        assert_eq!(since["fresh"], 3601);
    }
}
