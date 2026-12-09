//! The automatic disk cleanup on a satellite (#1675), by the main host's rules
//! (`docs/orchestrator/storage-cleanup.md`): the same engine (`gitoodo_core::autoclean`), the
//! same order for Gitoodo's own build output (`gitoodo_core::hygiene::own_build`) and the same
//! escalation while the disk runs low (`gitoodo_core::hygiene::low`).
//!
//! * Every quarter hour the build output of ended runs in the satellite's worktrees goes, and
//!   that of workers that wait (paused for disk space, waiting for a person, at their limit or
//!   long silent); a running worker's never.
//! * Every hour the due items of tiers A and B run (tool caches, old temp files, old agent CLI
//!   versions …), with the user's settings from the main host (`HygieneScope::cleanup`).
//! * Once the disk runs low, at once and in stages: ended runs, waiting workers, the incremental
//!   caches of running workers, then tier B with its low-disk rules, until the volume has the
//!   goal free again; again and again while it stays low. The pass is reported to the main host
//!   (`disk::Report::cleanup`), so the app says what the satellite freed and asks the person
//!   only once that was not enough.
//!
//! The build output of the user's own repositories needs the user's confirmation on the main
//! host and never goes here: a satellite has no checkout of the user's own
//! (`service::satellite_repos`) and runs no [`Reason::Confirmed`] pass. Its worktrees, clones
//! and state folder are left to their own rules. A worktree without a worker counts as ended
//! only when the main host's last word says nothing holds its issue (`HygieneScope::held`).

#[cfg(target_os = "macos")]
#[path = "satellite_unlinked.rs"]
mod unlinked;

use super::hygiene::{Place, remembered};
use super::{State, lock};
use gitoodo_core::autoclean::schedule::CHECK_EVERY_SECS;
use gitoodo_core::autoclean::status::{self, Settings};
use gitoodo_core::autoclean::suggest::{self, RemovalState};
use gitoodo_core::autoclean::system::Host;
use gitoodo_core::autoclean::{Cancel, Mode, Reason, scratch, service, update_build};
use gitoodo_core::dispatcher_rpc::HygieneScope;
use gitoodo_core::dispatcher_rpc::Reply;
use gitoodo_core::hygiene::disk;
use gitoodo_core::hygiene::priority::{self, Phase, Use};
use gitoodo_core::hygiene::scan::canon;
use gitoodo_core::hygiene::status::UnlinkedFile;
use gitoodo_core::hygiene::{low, now_secs, own_build};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Seconds between two looks at the clock.
const TICK_SECS: u64 = 60;
/// Seconds after the start before the first pass: the service answers its main host first.
const FIRST_AFTER_SECS: i64 = 5 * 60;
/// Seconds between two removals of the build output of ended and waiting runs.
const OWN_EVERY_SECS: i64 = 15 * 60;
/// Seconds a pass for a low disk waits for a running pass to end after it asked it to stop.
const WAIT_FOR_PASS_SECS: u64 = 120;
/// Seconds an ended confirmed removal stays in the reports, so the main host's app shows what
/// it freed.
const REMOVAL_SHOWN_SECS: i64 = 15 * 60;
/// Seconds between two surveys of the suggestions while the disk stays low after a pass.
const SURVEY_LOW_EVERY_SECS: i64 = 15 * 60;

/// What the satellite's cleanup remembers while the service runs.
#[derive(Default)]
pub(super) struct Clean {
    /// One pass at a time: scheduled, own build output, or for a low disk.
    busy: Arc<AtomicBool>,
    /// The cancellation of the scheduled pass that runs now: a pass for a low disk stops it.
    scheduled: Mutex<Option<Cancel>>,
    /// Unix seconds the service started its cleanup (0: not yet).
    started: AtomicI64,
    /// Unix seconds of the last removal of ended and waiting runs' build output.
    own_at: AtomicI64,
    /// Last hourly pass this service finished, even when a full disk refused its state file.
    checked_at: AtomicI64,
    /// Unix seconds of the last pass for a low disk; 0 before the first.
    auto_at: AtomicI64,
    /// Seconds after `auto_at` before the next such pass ([`low::next_gap`]); 0: the regular gap.
    auto_gap: AtomicI64,
    /// Passes for a low disk in a row that found nothing to free.
    auto_misses: AtomicU32,
    /// The pass for a low disk as the main host sees it.
    cleanup: Mutex<disk::Cleanup>,
    pub(super) unlinked_files: Mutex<Vec<UnlinkedFile>>,
    /// Unix seconds the main host's scope last came (its held issues are as of then); 0: none
    /// since the service started.
    scope_at: AtomicI64,
    /// Keep the live scope even if ENOSPC prevents saving the restart copy.
    pub(super) scope: Mutex<Option<HygieneScope>>,
    /// Unix seconds each issue last had a worker here.
    seen: Mutex<HashMap<String, i64>>,
    /// The suggestions for the person on the main host (#1680), from the last survey; `None`
    /// until read (then from the state folder, as kept by the survey before a restart).
    offers: Mutex<Option<Vec<suggest::Offer>>>,
    /// Unix seconds of the last survey of the suggestions (0: none since the start).
    survey_at: AtomicI64,
    /// One confirmed removal at a time.
    removing: Arc<AtomicBool>,
    /// The confirmed removals, running or ended a short while ago.
    removals: Mutex<Vec<suggest::Removal>>,
}

impl Clean {
    /// Puts the suggestions and the confirmed removals into the disk report for the main host
    /// (#1680). A suggestion being removed, or just removed, is not offered again.
    pub(super) fn offer(&self, report: &mut disk::Report) {
        let now = now_secs();
        let mut removals = lock(&self.removals);
        removals.retain(|r| r.state == RemovalState::Running || now - r.at < REMOVAL_SHOWN_SECS);
        report.removals.clone_from(&removals);
        let busy: Vec<String> = removals
            .iter()
            .filter(|r| r.state != RemovalState::Failed)
            .map(|r| r.id.clone())
            .collect();
        drop(removals);
        let mut offers = lock(&self.offers);
        if offers.is_none() && !cfg!(test) {
            let kept = gitoodo_core::paths::state_dir()
                .map(|d| service::satellite_suggestions(&d))
                .unwrap_or_default();
            *offers = Some(kept.iter().map(suggest::Offer::of).collect());
        }
        report.suggestions = offers
            .iter()
            .flatten()
            .filter(|o| !busy.contains(&o.id))
            .cloned()
            .collect();
    }

    fn removal(&self, done: suggest::Removal) {
        let mut removals = lock(&self.removals);
        removals.retain(|r| r.id != done.id);
        removals.push(done);
    }

    fn surveyed(&self, found: &[suggest::Suggestion]) {
        *lock(&self.offers) = Some(found.iter().map(suggest::Offer::of).collect());
        self.survey_at.store(now_secs(), Ordering::Relaxed);
    }

    fn drop_offer(&self, id: &str) {
        if let Some(list) = lock(&self.offers).as_mut() {
            list.retain(|o| o.id != id);
        }
    }
    /// The main host's scope came now ([`HygieneScope::held`] is fresh).
    pub(super) fn scope_came(&self) {
        self.scope_at.store(now_secs(), Ordering::Relaxed);
    }

    /// Brings the removal of ended runs' build output forward to the next minute once the main
    /// host's word came after a run here ended (its worktree is free only from that word on,
    /// [`use_of`]): a run that ended since the last such removal, none of `running` now.
    /// Returns whether it did.
    pub(super) fn own_soon(&self, running: &[String]) -> bool {
        let own_at = self.own_at.load(Ordering::Relaxed);
        let ended = lock(&self.seen)
            .iter()
            .any(|(key, at)| *at > own_at && !running.contains(key));
        if ended {
            self.own_at.store(0, Ordering::Relaxed);
        }
        ended
    }

    /// Notes the issues with a worker here now.
    pub(super) fn saw(&self, keys: impl IntoIterator<Item = String>) {
        let now = now_secs();
        let mut seen = lock(&self.seen);
        for key in keys {
            seen.insert(key, now);
        }
    }
}

/// The settings this satellite cleans by: the main host's, else (an older main host) the ones
/// kept here, by default on.
fn settings(scope: &HygieneScope) -> Settings {
    scope.cleanup.as_ref().map_or_else(
        || {
            gitoodo_core::paths::config_dir()
                .map(|d| Settings::load(&d))
                .unwrap_or_default()
        },
        gitoodo_core::dispatcher_rpc::CleanupScope::settings,
    )
}

/// Who uses the worktree of `key` at `path` now: a worker here (by issue or folder), else held
/// when the main host's last word holds the issue, does not say (an older main host, none since
/// the start) or predates the last worker here; else nobody.
fn use_of(state: &State, scope: &HygieneScope, key: &str, path: &Path) -> Use {
    let workers = lock(&state.workers);
    let worker = workers
        .get(key)
        .or_else(|| workers.values().find(|r| canon(&r.cwd) == canon(path)));
    if let Some(r) = worker {
        return Use::Worker(priority::Worker {
            frozen: r.worker.frozen(),
            limited: r.info.limited,
            waiting_for_person: r.info.idle,
            background: r.turn.background_since.is_some(),
            silent_secs: crate::pty_host::mono_ms().saturating_sub(r.worker.last_output_ms())
                / 1000,
        });
    }
    drop(workers);
    let scope_at = state.clean.scope_at.load(Ordering::Relaxed);
    let Some(held) = scope.held.as_ref().filter(|_| scope_at > 0) else {
        return Use::Held;
    };
    let ran_since = lock(&state.clean.seen)
        .get(key)
        .is_some_and(|at| *at >= scope_at);
    if ran_since || held.iter().any(|h| h == key) {
        Use::Held
    } else {
        Use::Free
    }
}

/// Removes the build output of the satellite's ended and waiting runs, and under `pressure` the
/// incremental caches of running workers until `goal` bytes are free ([`own_build::clear`]).
/// Blocking. Returns the bytes removed.
pub(super) fn own_pass(state: &State, scope: &HygieneScope, pressure: bool, goal: u64) -> u64 {
    #[cfg(target_os = "macos")]
    let orphan_bytes = if !pressure && !cfg!(test) && !settings(scope).disabled {
        let volume = super::expand(&scope.worktree_root);
        let before = disk::space(&volume);
        let signalled = unlinked::sweep(|key, started, path| {
            let current = lock(&state.clean.scope);
            let Some(current) = current.as_ref() else {
                return false;
            };
            let rules = settings(current);
            !rules.disabled
                && !gitoodo_core::autoclean::guard::excluded(path, &rules.exclude)
                && started < state.clean.scope_at.load(Ordering::Relaxed)
                && active_keys(state, current)
                    .is_some_and(|active| !active.iter().any(|k| k == key))
        });
        if let Some(before) = before.filter(|_| signalled) {
            disk::space(&volume).map_or(0, |after| after.free.saturating_sub(before.free))
        } else {
            0
        }
    } else {
        0
    };
    #[cfg(not(target_os = "macos"))]
    let orphan_bytes = 0;
    let build = own_build_pass(state, scope, pressure, goal);
    build
        .saturating_add(scratch_pass(state, scope))
        .saturating_add(orphan_bytes)
}

/// The issues that may still use a scratch folder here ([`scratch`]): the workers here, the
/// issues the main host holds and those that had a worker here since its word came. `None`
/// while the main host's word is unknown (an older main host, none since the start).
pub(super) fn active_keys(state: &State, scope: &HygieneScope) -> Option<Vec<String>> {
    let scope_at = state.clean.scope_at.load(Ordering::Relaxed);
    let held = scope.held.as_ref().filter(|_| scope_at > 0)?;
    let mut keys: Vec<String> = held.clone();
    keys.extend(lock(&state.workers).keys().cloned());
    keys.extend(
        lock(&state.clean.seen)
            .iter()
            .filter(|(_, at)| **at >= scope_at)
            .map(|(k, _)| k.clone()),
    );
    Some(keys)
}

/// Removes the scratch folders of runs that ended (#1680, [`scratch::sweep`]): what workers
/// checked here over ssh. Blocking. Returns the bytes removed.
fn scratch_pass(state: &State, scope: &HygieneScope) -> u64 {
    // Tests never reach into the home folder of the computer they run on.
    if cfg!(test) {
        return 0;
    }
    let Some(home) = gitoodo_core::agent::detect::home_dir().filter(|h| h.is_absolute()) else {
        return 0;
    };
    let home = std::fs::canonicalize(&home).unwrap_or(home);
    scratch_pass_in(state, scope, &home)
}

/// [`scratch_pass`] in the home folder `home`.
fn scratch_pass_in(state: &State, scope: &HygieneScope, home: &Path) -> u64 {
    let settings = settings(scope);
    if settings.disabled {
        return 0;
    }
    let Some(active) = active_keys(state, scope) else {
        return 0;
    };
    // Since the main host's word: a process older than that started while the word knew its run.
    let now = now_secs();
    let listed_for = now - state.clean.scope_at.load(Ordering::Relaxed);
    scratch::sweep(home, &active, listed_for, &settings.exclude, now, &Host)
}

/// Trims the build folder of this machine's own updates ([`update_build`]): all of its build
/// output under `pressure`, else what grew too large or rested. Blocking. Returns the bytes
/// removed.
fn update_build_pass(scope: &HygieneScope, pressure: bool) -> u64 {
    // Tests never reach into the home folder of the computer they run on.
    if cfg!(test) {
        return 0;
    }
    let settings = settings(scope);
    if settings.disabled {
        return 0;
    }
    let Some(home) = gitoodo_core::agent::detect::home_dir().filter(|h| h.is_absolute()) else {
        return 0;
    };
    let home = std::fs::canonicalize(&home).unwrap_or(home);
    update_build::trim(&home, pressure, &settings.exclude, now_secs()).bytes
}

/// [`own_pass`] for the build output of the satellite's worktrees.
fn own_build_pass(state: &State, scope: &HygieneScope, pressure: bool, goal: u64) -> u64 {
    let place = Place::of(scope);
    let (found, _) = place.collect();
    let orphans = orphan_build_output(state, &found, &place);
    let trees: Vec<(String, PathBuf, Use)> = found
        .into_iter()
        .filter(|f| !f.missing && !f.orphan)
        .filter_map(|f| {
            let key = f.marker.as_ref()?.issue.clone();
            let path = f.path?;
            let used = use_of(state, scope, &key, &path);
            Some((key, path, used))
        })
        .collect();
    if trees.is_empty() {
        return orphans;
    }
    let guard = place.guard();
    let measured = own_build::measure(trees, &guard);
    let host = Host;
    let pass = own_build::Pass {
        guard,
        sys: &host,
        pressure,
        goal,
        ended: true,
        now: now_secs(),
    };
    let still = |key: &str, phase: Phase| {
        measured
            .iter()
            .find(|t| t.key == key)
            .and_then(|t| priority::phase(use_of(state, scope, key, &t.path)).ok())
            .is_some_and(|p| p == phase)
    };
    let gone = own_build::clear(
        &measured,
        &pass,
        still,
        || disk::space(&place.root).map(|s| s.free),
        |_, _, _| {},
    );
    let freed: u64 = gone.values().sum::<u64>() + orphans;
    if freed > orphans {
        tracing::info!(
            event = "satellite.cleanup_build_output",
            worktrees = gone.len(),
            bytes = freed,
            pressure,
            "build output of ended or waiting runs removed"
        );
    }
    freed
}

/// Removes the build output of the orphan folders below the worktree root (#1901): no worker
/// runs in a folder without its git link, and its build output is never work, also while the
/// folder itself waits for its backup or for the person. Blocking. Returns the bytes freed.
fn orphan_build_output(
    state: &State,
    found: &[gitoodo_core::hygiene::scan::Found],
    place: &Place,
) -> u64 {
    let guard = place.guard();
    let (paths, keys) = super::hygiene::busy(state);
    let mut freed = 0;
    for path in found
        .iter()
        .filter(|f| f.orphan && !super::hygiene::is_busy(f, &paths, &keys))
        .filter_map(|f| f.path.as_deref())
    {
        match gitoodo_core::hygiene::apply::remove_orphan_build_output(path, &guard) {
            Ok((folders, bytes)) if folders > 0 => {
                tracing::info!(
                    event = "satellite.cleanup_orphan_build_output",
                    path = %path.display(),
                    folders,
                    bytes,
                    "build output of an orphan folder removed"
                );
                freed += bytes;
            }
            Ok(_) => {}
            Err(err) => {
                tracing::info!(event = "satellite.cleanup_orphan_kept", path = %path.display(), reason = %err, "orphan folder left alone");
            }
        }
    }
    freed
}

/// The engine's pass (tiers A and B) on this machine for `reason`, with the main host's
/// settings; never in the satellite's worktrees, clones or state folder. Blocking. `None`:
/// switched off, or no home folder.
fn tier_pass(
    state: &State,
    scope: &HygieneScope,
    state_dir: &Path,
    reason: Reason,
    cancel: Cancel,
) -> Option<gitoodo_core::autoclean::Report> {
    let place = Place::of(scope);
    let active: Vec<String> = lock(&state.workers).keys().cloned().collect();
    let repos = service::satellite_repos(&place.root, &place.clone_root, state_dir, active);
    service::run_with(
        state_dir,
        &settings(scope),
        &repos,
        reason,
        Mode::Real,
        cancel,
    )
}

/// What the next scheduled job does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Job {
    /// The due items of tiers A and B, then the own build output.
    Scheduled,
    /// The build output of ended and waiting runs.
    Own,
}

/// The scheduled job due at `now`, if any.
fn next_job(clean: &Clean, state_dir: &Path, now: i64) -> Option<Job> {
    let started = match clean
        .started
        .compare_exchange(0, now, Ordering::Relaxed, Ordering::Relaxed)
    {
        Ok(_) => now,
        Err(first) => first,
    };
    if now - started < FIRST_AFTER_SECS {
        return None;
    }
    let last_check = clean
        .checked_at
        .load(Ordering::Relaxed)
        .max(status::State::load(state_dir).last_check);
    if now - last_check >= CHECK_EVERY_SECS {
        return Some(Job::Scheduled);
    }
    (now - clean.own_at.load(Ordering::Relaxed) >= OWN_EVERY_SECS).then_some(Job::Own)
}

/// The satellite's scheduled cleanup: once a minute it looks whether a job is due and runs it
/// on a blocking thread, one at a time.
pub(super) async fn watch(state: Arc<State>) {
    let Ok(state_dir) = gitoodo_core::paths::state_dir() else {
        return;
    };
    let mut every = tokio::time::interval(Duration::from_secs(TICK_SECS));
    loop {
        every.tick().await;
        // Orphans of ended workers (#2996), whatever the cleanup does.
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        crate::orphan_watch::tick(lock(&state.workers).len());
        let Some(scope) = remembered(&state) else {
            continue;
        };
        let clean = &state.clean;
        if clean.busy.load(Ordering::SeqCst) {
            continue;
        }
        let Some(job) = next_job(clean, &state_dir, now_secs()) else {
            continue;
        };
        if clean.busy.swap(true, Ordering::SeqCst) {
            continue;
        }
        let (shared, dir) = (Arc::clone(&state), state_dir.clone());
        let _ = tokio::task::spawn_blocking(move || scheduled(&shared, &scope, &dir, job)).await;
        state.clean.busy.store(false, Ordering::SeqCst);
    }
}

/// Runs one scheduled job (the caller holds the pass slot).
fn scheduled(state: &State, scope: &HygieneScope, state_dir: &Path, job: Job) {
    if job == Job::Scheduled {
        let cancel = Cancel::new();
        *lock(&state.clean.scheduled) = Some(cancel.clone());
        let _ = tier_pass(state, scope, state_dir, Reason::Scheduled, cancel);
        *lock(&state.clean.scheduled) = None;
        let checked = now_secs();
        state.clean.checked_at.store(checked, Ordering::Relaxed);
        let _ = status::update(state_dir, |s| s.last_check = checked);
        update_build_pass(scope, false);
    }
    own_pass(state, scope, false, 0);
    state.clean.own_at.store(now_secs(), Ordering::Relaxed);
    if job == Job::Scheduled {
        survey(state, scope, state_dir);
    }
}

/// Measures the suggestions for the person on the main host (#1680) and keeps them. Blocking:
/// it walks the home folder.
fn survey(state: &State, scope: &HygieneScope, state_dir: &Path) {
    // Tests never measure the home folder of the computer they run on.
    if cfg!(test) {
        return;
    }
    let place = Place::of(scope);
    let Some(places) = service::satellite_places(&place.root, &place.clone_root, state_dir) else {
        return;
    };
    let found = service::satellite_survey(state_dir, &places);
    tracing::info!(
        event = "satellite.suggestions",
        count = found.len(),
        bytes = found.iter().map(|s| s.bytes).sum::<u64>(),
        "build output elsewhere that goes after a confirmation measured"
    );
    state.clean.surveyed(&found);
}

/// [`Request::SuggestionRemove`](gitoodo_core::dispatcher_rpc::Request::SuggestionRemove): the
/// person confirmed the suggestion `id` on the main host. Checked once more here; then removed
/// on a blocking thread, one at a time. The outcome comes with the next reports.
pub(super) async fn remove_suggestion(
    state: &Arc<State>,
    scope: HygieneScope,
    id: String,
) -> Reply {
    let Ok(state_dir) = gitoodo_core::paths::state_dir() else {
        return Reply::Error {
            message: "no state folder".into(),
        };
    };
    let place = Place::of(&scope);
    let Some(places) = service::satellite_places(&place.root, &place.clone_root, &state_dir) else {
        return Reply::Error {
            message: "no home folder".into(),
        };
    };
    if state.clean.removing.swap(true, Ordering::SeqCst) {
        return Reply::Error {
            message: "busy".into(),
        };
    }
    let (dir, check_id) = (state_dir.clone(), id.clone());
    let checked = tokio::task::spawn_blocking(move || {
        let places = places;
        service::satellite_check(&dir, &places, &check_id, &Host).map(|s| (s, places))
    })
    .await
    .unwrap_or_else(|_| Err("check-failed".into()));
    let (found, places) = match checked {
        Ok(v) => v,
        Err(reason) => {
            state.clean.removing.store(false, Ordering::SeqCst);
            tracing::info!(event = "satellite.suggestion_refused", id = %id, reason = %reason, "confirmed suggestion is none any more");
            if reason != "in-use" {
                state.clean.drop_offer(&id);
            }
            state.clean.removal(suggest::Removal {
                id,
                path: String::new(),
                state: RemovalState::Failed,
                bytes: 0,
                at: now_secs(),
                reason: Some(reason.clone()),
            });
            return Reply::Error { message: reason };
        }
    };
    let path = suggest::shown(&found.path);
    tracing::info!(event = "satellite.suggestion_confirmed", id = %id, target = %path, bytes = found.bytes, "confirmed suggestion goes");
    state.clean.removal(suggest::Removal {
        id: id.clone(),
        path: path.clone(),
        state: RemovalState::Running,
        bytes: 0,
        at: now_secs(),
        reason: None,
    });
    let exclude = settings(&scope).exclude;
    let shared = Arc::clone(state);
    tokio::task::spawn_blocking(move || {
        let result = service::satellite_remove(&state_dir, &places, &id, &exclude, &Host);
        let clean = &shared.clean;
        let done = match result {
            Ok(bytes) => {
                clean.drop_offer(&id);
                suggest::Removal {
                    id,
                    path,
                    state: RemovalState::Done,
                    bytes,
                    at: now_secs(),
                    reason: None,
                }
            }
            Err(reason) => {
                tracing::info!(event = "satellite.suggestion_failed", target = %path, reason = %reason, "confirmed suggestion not removed");
                suggest::Removal {
                    id,
                    path,
                    state: RemovalState::Failed,
                    bytes: 0,
                    at: now_secs(),
                    reason: Some(reason),
                }
            }
        };
        clean.removal(done);
        clean.removing.store(false, Ordering::SeqCst);
    });
    Reply::Ok
}

/// After each disk reading (`satellite_hygiene::watch_disk`): settles a pass for a low disk that
/// ended, starts one when it is due ([`low::due`]) and puts the pass's state into `report`, so
/// the main host and its app see that the satellite cleans up and what it freed.
pub(super) fn after_reading(state: &Arc<State>, report: &mut disk::Report, worse: bool) {
    let level = report.level;
    let clean = &state.clean;
    let worktrees = report
        .volumes
        .iter()
        .find(|v| v.roles.contains(&disk::Role::Worktrees))
        .and_then(|v| v.free_bytes.map(|f| (f, v.low_bytes)));
    let now = now_secs();
    let mut start = None;
    {
        let mut c = lock(&clean.cleanup);
        c.after_reading(level);
        let owed = c.owed(level);
        match worktrees {
            None => {
                if owed {
                    c.skip(level);
                }
            }
            Some((free, low_bytes)) => {
                if free >= disk::cleanup_bounds(low_bytes).0 {
                    lock(&clean.unlinked_files).clear();
                }
                let last = clean.auto_at.load(Ordering::Relaxed);
                let wait = clean.auto_gap.load(Ordering::Relaxed);
                if low::due(free, low_bytes, worse || owed, last, wait, now) {
                    let (_, goal) = disk::cleanup_bounds(low_bytes);
                    c.running = true;
                    clean.auto_at.store(now, Ordering::Relaxed);
                    start = Some((goal.saturating_sub(free), goal));
                } else if owed {
                    // Another volume is low, the guard is off here, or a pass ran a moment ago:
                    // that one counts.
                    c.skip(level);
                }
            }
        }
        report.cleanup = Some(*c);
    }
    if let Some((need, goal)) = start {
        tracing::info!(
            event = "satellite.auto_cleanup_due",
            need_bytes = need,
            goal_bytes = goal,
            level = ?level,
            "the disk runs low: a pass frees up to the goal"
        );
        tokio::spawn(low_pass(Arc::clone(state), need, goal));
    }
}

/// Takes the one pass slot for a pass for a low disk: at once when free, else after asking the
/// scheduled pass that holds it to stop and waiting for it a little.
async fn take_turn(clean: &Clean) -> bool {
    if !clean.busy.swap(true, Ordering::SeqCst) {
        return true;
    }
    if let Some(c) = lock(&clean.scheduled).as_ref() {
        c.cancel();
    }
    for _ in 0..WAIT_FOR_PASS_SECS {
        tokio::time::sleep(Duration::from_secs(1)).await;
        if !clean.busy.swap(true, Ordering::SeqCst) {
            return true;
        }
    }
    false
}

/// The pass for a low disk: Gitoodo's own build output in stages, then tier B with its low-disk
/// rules up to the goal; then the next reading settles it.
async fn low_pass(state: Arc<State>, need: u64, goal: u64) {
    let got = take_turn(&state.clean).await;
    let (freed, reached) = if got {
        let shared = Arc::clone(&state);
        let result = tokio::task::spawn_blocking(move || low_blocking(&shared, need, goal))
            .await
            .unwrap_or_default();
        state.clean.busy.store(false, Ordering::SeqCst);
        result
    } else {
        tracing::info!(
            event = "autoclean.low_skipped",
            reason = "pass-running",
            waited_secs = WAIT_FOR_PASS_SECS,
            "a cleanup pass still runs; the next reading tries again soon"
        );
        (0, false)
    };
    let clean = &state.clean;
    let misses = clean.auto_misses.load(Ordering::Relaxed);
    let (wait, misses) = low::next_gap(misses, freed, !got, reached);
    clean.auto_gap.store(wait, Ordering::Relaxed);
    clean.auto_misses.store(misses, Ordering::Relaxed);
    tracing::info!(
        event = "satellite.auto_cleanup_next",
        freed,
        reached,
        busy = !got,
        misses,
        next_in_secs = wait,
        "pass for the low disk ended"
    );
    let mut c = lock(&clean.cleanup);
    c.at = now_secs();
    c.freed_bytes = freed;
    c.reread = true;
}

/// The blocking part of [`low_pass`]: returns the bytes freed and whether the goal was reached.
/// When the disk stays low, the suggestions are measured anew (at most every quarter hour), so
/// the warning on the main host offers what the person can remove here.
fn low_blocking(state: &State, need: u64, goal: u64) -> (u64, bool) {
    let Some(scope) = remembered(state) else {
        return (0, false);
    };
    let (freed, reached) = low_free(state, &scope, need, goal);
    let last = state.clean.survey_at.load(Ordering::Relaxed);
    if !reached
        && now_secs() - last >= SURVEY_LOW_EVERY_SECS
        && let Ok(state_dir) = gitoodo_core::paths::state_dir()
    {
        survey(state, &scope, &state_dir);
    }
    (freed, reached)
}

/// The passes of [`low_blocking`].
fn low_free(state: &State, scope: &HygieneScope, need: u64, goal: u64) -> (u64, bool) {
    let root = Place::of(scope).root;
    let (unlinked, found) = crate::unlinked_files::pressure(&root, true, |issue, path| {
        let current = lock(&state.clean.scope);
        let current = current.as_ref().unwrap_or(scope);
        let rules = settings(current);
        !rules.disabled
            && path.map_or(rules.exclude.is_empty(), |path| {
                !gitoodo_core::autoclean::guard::excluded(path, &rules.exclude)
            })
            && !lock(&state.workers).contains_key(issue)
    });
    *lock(&state.clean.unlinked_files) = found;
    if unlinked >= need {
        return (unlinked, true);
    }
    let own = unlinked.saturating_add(own_pass(state, scope, true, goal));
    let need = need.saturating_sub(own);
    if need == 0 {
        return (own, true);
    }
    let home = gitoodo_core::agent::detect::home_dir().unwrap_or_default();
    if !disk::same_volume(&root, &home) {
        tracing::info!(
            event = "autoclean.low_skipped",
            reason = "other-volume",
            "the worktrees are on another volume than the home folder"
        );
        return (own, false);
    }
    // The build output of this machine's own updates: Gitoodo's, and the next update builds it
    // again in minutes (on the Windows worker machine it had grown to 50 GB).
    let updates = update_build_pass(scope, true);
    let own = own.saturating_add(updates);
    let need = need.saturating_sub(updates);
    if need == 0 {
        return (own, true);
    }
    let Ok(state_dir) = gitoodo_core::paths::state_dir() else {
        return (own, false);
    };
    let report = tier_pass(
        state,
        scope,
        &state_dir,
        Reason::DiskLow {
            need_bytes: need,
            goal_free: goal,
        },
        Cancel::new(),
    );
    let freed = own.saturating_add(report.as_ref().map_or(0, |r| r.freed));
    (freed, report.is_some_and(|r| r.target_reached))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gitoodo_core::hygiene::disk::Level;

    fn git(dir: &Path, args: &[&str]) {
        let status = std::process::Command::new("git")
            .arg("-C")
            .arg(dir)
            .args([
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(args)
            .status();
        assert!(status.is_ok_and(|s| s.success()), "git {args:?}");
    }

    /// A satellite world: a clone, a worktree of issue `key` with the ownership marker and an
    /// ignored `target/` of `bytes`, and the scope the main host sent.
    struct World {
        _dir: tempfile::TempDir,
        tree: PathBuf,
        scope: HygieneScope,
    }

    fn world(key: &str, bytes: usize) -> World {
        let dir = tempfile::tempdir().unwrap();
        let base = std::fs::canonicalize(dir.path()).unwrap();
        let clones = base.join("clones");
        let clone = clones.join("repo");
        let root = base.join("wt");
        std::fs::create_dir_all(&clone).unwrap();
        std::fs::create_dir_all(&root).unwrap();
        git(&clone, &["init", "--quiet", "-b", "main"]);
        std::fs::write(clone.join(".gitignore"), "target/\n").unwrap();
        git(&clone, &["add", ".gitignore"]);
        git(&clone, &["commit", "--quiet", "-m", "base"]);
        let tree = root.join("repo-1");
        git(
            &clone,
            &[
                "worktree",
                "add",
                "--quiet",
                "-b",
                "gitoodo/1",
                // Git refuses the Windows `\\?\` prefix of the canonical path (#1682).
                &gitoodo_core::autoclean::system::plain(&tree).to_string_lossy(),
            ],
        );
        gitoodo_core::hygiene::marker::write(
            &tree,
            &gitoodo_core::hygiene::marker::Marker {
                issue: key.to_owned(),
                branch: "gitoodo/1".into(),
                created_at: 1,
                host: "satellite".into(),
            },
        )
        .unwrap();
        std::fs::create_dir_all(tree.join("target/debug")).unwrap();
        std::fs::write(tree.join("target/debug/big.bin"), vec![7_u8; bytes]).unwrap();
        let scope = HygieneScope {
            clone_root: clones.to_string_lossy().into_owned(),
            worktree_root: root.to_string_lossy().into_owned(),
            branch_prefix: "gitoodo".into(),
            base_branch: "main".into(),
            bases: Default::default(),
            min_free_disk_mb: None,
            min_free_disk_percent: None,
            min_free_floor_mb: None,
            min_free_floor_percent: None,
            cleanup: None,
            held: Some(Vec::new()),
        };
        World {
            _dir: dir,
            tree,
            scope,
        }
    }

    const KEY: &str = "a/o/repo#1";

    /// #1675: the build output of an ended run in the satellite's worktree goes by itself; the
    /// sources and the worktree stay.
    #[test]
    fn an_ended_run_s_build_output_goes_on_the_satellite() {
        let w = world(KEY, 64 * 1024);
        let state = State::default();
        state.clean.scope_came();
        let freed = own_pass(&state, &w.scope, false, 0);
        assert!(freed >= 64 * 1024, "{freed}");
        assert!(!w.tree.join("target").exists());
        assert!(w.tree.join(".gitignore").exists());
    }

    /// What the main host holds stays, also when its word is unknown or older than the last
    /// worker here.
    #[test]
    fn a_worktree_the_main_host_holds_keeps_its_build_output() {
        let mut w = world(KEY, 64 * 1024);
        let state = State::default();
        // No scope since the start: the held list may be stale.
        assert_eq!(own_pass(&state, &w.scope, true, u64::MAX), 0);
        state.clean.scope_came();
        // The main host holds the issue (a lease: its worker waits for an answer).
        w.scope.held = Some(vec![KEY.to_owned()]);
        assert_eq!(own_pass(&state, &w.scope, true, u64::MAX), 0);
        // An older main host says nothing.
        w.scope.held = None;
        assert_eq!(own_pass(&state, &w.scope, true, u64::MAX), 0);
        // A worker ran here after the scope came: its main host did not know yet.
        w.scope.held = Some(Vec::new());
        state
            .clean
            .scope_at
            .store(now_secs() - 10, Ordering::Relaxed);
        state.clean.saw([KEY.to_owned()]);
        assert_eq!(own_pass(&state, &w.scope, true, u64::MAX), 0);
        assert!(w.tree.join("target/debug/big.bin").exists());
        // The next scope says nothing holds it: now it goes.
        state
            .clean
            .scope_at
            .store(now_secs() + 1, Ordering::Relaxed);
        assert!(own_pass(&state, &w.scope, false, 0) > 0);
        assert!(!w.tree.join("target").exists());
    }

    /// The main host's settings win; an older main host leaves the satellite's own, by default
    /// on. A finished worktree never goes by itself on a satellite.
    #[test]
    fn the_main_host_s_cleanup_settings_reach_the_satellite() {
        let mut w = world(KEY, 1);
        w.scope.cleanup = Some(gitoodo_core::dispatcher_rpc::CleanupScope {
            disabled: true,
            exclude: vec!["/keep".into()],
            off: vec!["go_cache".into()],
        });
        let s = settings(&w.scope);
        assert!(s.disabled);
        assert_eq!(s.off, [gitoodo_core::autoclean::Item::GoCache]);
        assert!(!s.remove_safe_worktrees);
    }

    /// A low disk starts the pass at once and reports it as running; a reading after it ended
    /// settles it with what it freed. A pass a moment ago counts for a worse level.
    #[tokio::test]
    async fn a_low_disk_starts_the_satellite_s_pass_and_reports_it() {
        const GIB: u64 = 1024 * 1024 * 1024;
        let state = Arc::new(State::default());
        let volume = |free: u64, level: Level| disk::Volume {
            roles: vec![disk::Role::Worktrees, disk::Role::AppData],
            path: "/wt".into(),
            free_bytes: Some(free),
            total_bytes: Some(100 * GIB),
            low_bytes: 10 * GIB,
            critical_bytes: 2 * GIB,
            level,
            free_up_bytes: 0,
        };
        let mut report = disk::Report {
            level: Level::Low,
            volumes: vec![volume(8 * GIB, Level::Low)],
            ..disk::Report::default()
        };
        // Hold the pass slot, so the pass waits and nothing real is touched.
        state.clean.busy.store(true, Ordering::SeqCst);
        after_reading(&state, &mut report, true);
        let c = report.cleanup.unwrap();
        assert!(c.running, "{c:?}");
        assert!(!c.settled(Level::Low));
        assert!(state.clean.auto_at.load(Ordering::Relaxed) > 0);
        // The pass ended (here: as the slot stayed taken) and freed 3 GiB.
        {
            let mut c = lock(&state.clean.cleanup);
            c.freed_bytes = 3 * GIB;
            c.reread = true;
        }
        after_reading(&state, &mut report, false);
        let c = report.cleanup.unwrap();
        assert!(c.settled(Level::Low), "{c:?}");
        assert_eq!(c.freed_bytes, 3 * GIB);
        // Critical a moment later: the pass that just ran counts, the warning may come.
        report.level = Level::Critical;
        report.volumes = vec![volume(GIB, Level::Critical)];
        after_reading(&state, &mut report, true);
        let c = report.cleanup.unwrap();
        assert!(c.settled(Level::Critical), "{c:?}");
        // Fine again: nothing owed.
        report.level = Level::Ok;
        report.volumes = vec![volume(50 * GIB, Level::Ok)];
        after_reading(&state, &mut report, false);
        assert_eq!(report.cleanup.unwrap().done_for, Level::Ok);
    }

    #[test]
    fn the_first_job_waits_then_the_hourly_check_then_the_quarter_hour() {
        let dir = tempfile::tempdir().unwrap();
        let clean = Clean::default();
        assert_eq!(next_job(&clean, dir.path(), 1_000_000), None);
        assert_eq!(
            next_job(&clean, dir.path(), 1_000_000 + FIRST_AFTER_SECS),
            Some(Job::Scheduled)
        );
        let now = 1_000_000 + FIRST_AFTER_SECS;
        clean.checked_at.store(now, Ordering::Relaxed);
        clean.own_at.store(now, Ordering::Relaxed);
        assert_eq!(next_job(&clean, dir.path(), now + 60), None);
        clean.checked_at.store(0, Ordering::Relaxed);
        status::update(dir.path(), |s| s.last_check = now).unwrap();
        clean.own_at.store(now, Ordering::Relaxed);
        assert_eq!(next_job(&clean, dir.path(), now + 60), None);
        assert_eq!(
            next_job(&clean, dir.path(), now + OWN_EVERY_SECS),
            Some(Job::Own)
        );
        assert_eq!(
            next_job(&clean, dir.path(), now + CHECK_EVERY_SECS),
            Some(Job::Scheduled)
        );
    }

    /// The main host's word after a run here ended brings the removal of its build output to
    /// the next minute; a run that still works, or one already cleaned after, does not.
    #[test]
    fn a_run_that_ended_is_cleaned_at_the_next_minute_once_its_word_came() {
        let dir = tempfile::tempdir().unwrap();
        let clean = Clean::default();
        let now = now_secs();
        clean
            .started
            .store(now - FIRST_AFTER_SECS, Ordering::Relaxed);
        status::update(dir.path(), |s| s.last_check = now).unwrap();
        clean.own_at.store(now - 60, Ordering::Relaxed);
        lock(&clean.seen).insert(KEY.to_owned(), now);
        assert_eq!(next_job(&clean, dir.path(), now), None);
        // It still works here.
        assert!(!clean.own_soon(&[KEY.to_owned()]));
        assert_eq!(next_job(&clean, dir.path(), now), None);
        // It ended.
        assert!(clean.own_soon(&[]));
        assert_eq!(next_job(&clean, dir.path(), now), Some(Job::Own));
        // Cleaned since: nothing owed.
        clean.own_at.store(now + 1, Ordering::Relaxed);
        assert!(!clean.own_soon(&[]));
    }

    /// Sets `path` and everything below it to two hours ago.
    fn rested(path: &Path) {
        let when = std::time::SystemTime::now() - std::time::Duration::from_secs(2 * 3600);
        for e in std::fs::read_dir(path).unwrap().flatten() {
            if e.file_type().unwrap().is_dir() {
                rested(&e.path());
            } else {
                let file = std::fs::File::options().write(true).open(e.path());
                file.unwrap().set_modified(when).unwrap();
            }
        }
        #[cfg(windows)]
        let folder = {
            use std::os::windows::fs::OpenOptionsExt as _;
            // FILE_FLAG_BACKUP_SEMANTICS: Windows opens a folder only with it.
            std::fs::File::options()
                .write(true)
                .custom_flags(0x0200_0000)
                .open(path)
        };
        #[cfg(not(windows))]
        let folder = std::fs::File::open(path);
        folder.unwrap().set_modified(when).unwrap();
    }

    /// #1680: what workers checked here over ssh goes once their run ended; a run the main host
    /// holds or that had a worker here keeps its folder, and nothing goes while the main host's
    /// word is unknown.
    #[test]
    fn scratch_folders_of_ended_runs_go_on_the_satellite() {
        let w = world(KEY, 16);
        let dir = tempfile::tempdir().unwrap();
        let home = std::fs::canonicalize(dir.path()).unwrap();
        let folder = |key: &str| {
            let f = scratch::root(&home).join(scratch::name(key)).join("w1162");
            std::fs::create_dir_all(f.join("target")).unwrap();
            std::fs::write(f.join("target/app"), vec![1_u8; 4096]).unwrap();
            let run = f.parent().unwrap().to_path_buf();
            rested(&run);
            run
        };
        let (ended, held, seen) = (folder("a/o/repo#9"), folder("a/o/repo#2"), folder(KEY));
        let state = State::default();
        let mut scope = w.scope.clone();
        scope.held = Some(vec!["a/o/repo#2".into()]);
        assert_eq!(
            scratch_pass_in(&state, &scope, &home),
            0,
            "the main host's word is unknown"
        );
        assert!(ended.exists());
        state.clean.scope_came();
        state.clean.saw([KEY.to_owned()]);
        assert!(scratch_pass_in(&state, &scope, &home) >= 4096);
        assert!(!ended.exists());
        assert!(held.exists() && seen.exists());
        // An older main host says nothing about what it holds: everything stays.
        scope.held = None;
        assert_eq!(active_keys(&state, &scope), None);
        assert_eq!(scratch_pass_in(&state, &scope, &home), 0);
    }

    /// #1680: the report offers the suggestions, but not one being removed or just removed; a
    /// refused one is offered again, and an ended removal is shown for a while.
    #[test]
    fn the_report_offers_suggestions_and_shows_confirmed_removals() {
        let clean = Clean::default();
        let offer = |id: &str| suggest::Offer {
            id: id.into(),
            kind: "build_elsewhere".into(),
            path: format!("C:\\Users\\me\\{id}\\target"),
            bytes: 10,
            complete: true,
            changed: Some(1),
        };
        *lock(&clean.offers) = Some(vec![offer("a"), offer("b"), offer("c")]);
        let removal = |id: &str, state, at| suggest::Removal {
            id: id.into(),
            path: String::new(),
            state,
            bytes: 7,
            at,
            reason: None,
        };
        let now = now_secs();
        clean.removal(removal("a", RemovalState::Running, now));
        clean.removal(removal("b", RemovalState::Failed, now));
        clean.removal(removal(
            "old",
            RemovalState::Done,
            now - REMOVAL_SHOWN_SECS - 1,
        ));
        let mut report = disk::Report::default();
        clean.offer(&mut report);
        let ids: Vec<&str> = report.suggestions.iter().map(|o| o.id.as_str()).collect();
        assert_eq!(ids, ["b", "c"]);
        let shown: Vec<&str> = report.removals.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(shown, ["a", "b"]);
        // Removed: no longer offered, its outcome replaces the running one.
        clean.drop_offer("a");
        clean.removal(removal("a", RemovalState::Done, now));
        let mut report = disk::Report::default();
        clean.offer(&mut report);
        assert_eq!(report.suggestions.len(), 2);
        assert_eq!(report.removals.len(), 2);
        assert!(
            report
                .removals
                .iter()
                .any(|r| r.id == "a" && r.state == RemovalState::Done)
        );
    }
}
