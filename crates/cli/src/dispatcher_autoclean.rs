//! The automatic disk cleanup in the dispatcher (`docs/orchestrator/storage-cleanup.md`): the
//! per-run temp folder of local workers (A4), a check every hour that runs the due items, the
//! survey of the Storage page and the suggestions the user confirmed there. A low disk has no
//! trigger of its own here: the disk guard's pass for a low disk (`dispatcher_hygiene.rs`, one
//! state, one rate limit, one notification) runs [`LowPass`] after the build output of idle
//! worktrees; it stops a scheduled pass or a survey that runs at that moment. A request the user
//! confirmed stops them too and starts within seconds; it waits only for a pass for a low disk
//! or another request. The work runs on its own thread, one pass at a time; the rules live in
//! `gitoodo_core::autoclean`.

use super::{Dispatcher, home, now_secs};
use gitoodo_core::autoclean::decide::Pulls;
use gitoodo_core::autoclean::schedule::CHECK_EVERY_SECS;
use gitoodo_core::autoclean::status::{self, State};
use gitoodo_core::autoclean::{Cancel, Mode, Reason, run_tmp, service};
use gitoodo_core::orchestration::config::Config;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex};

/// Seconds between two looks at the clock.
const TICK_EVERY_SECS: i64 = 60;
/// Seconds between two surveys of the Storage page (they walk the home folder).
const SURVEY_EVERY_SECS: i64 = 6 * 3600;
/// Seconds after the start before the first pass: the dispatcher settles its runs first.
const FIRST_AFTER_SECS: i64 = 5 * 60;

static STARTED: AtomicI64 = AtomicI64::new(0);
static LAST_TICK: AtomicI64 = AtomicI64::new(0);
static LAST_SURVEY: AtomicI64 = AtomicI64::new(0);
/// One pass at a time: scheduled, for a low disk, or a confirmed suggestion.
static BUSY: AtomicBool = AtomicBool::new(false);

/// Seconds a pass for a low disk waits for a running pass to end after it asked it to stop.
const WAIT_FOR_PASS_SECS: u64 = 120;

/// The cancellation of the scheduled pass or the survey that runs now: a pass for a low disk
/// and a request the user confirmed stop it ([`preempt`]).
static PREEMPTIBLE: Mutex<Option<Cancel>> = Mutex::new(None);

/// Seconds the pull requests of the repositories are kept (#1543): a removal confirmed right
/// after a survey checks with the same reading, a later one asks the forge again.
const PULLS_FOR_SECS: i64 = 5 * 60;

/// The last reading of the pull requests and when it was taken.
static PULLS: Mutex<Option<(i64, Arc<Pulls>)>> = Mutex::new(None);

/// The pull requests of every configured repository (#1543): one listing per repository, kept
/// [`PULLS_FOR_SECS`]. A repository the forge did not answer for stays "unknown", so the
/// Storage page never advises removing one of its worktrees.
/// With `cancel`, the reading ends once it fired (a removal the user asked for waits); then the
/// state of every pull request is unknown and nothing is kept.
fn pulls(
    handle: Option<&tokio::runtime::Handle>,
    config: &Config,
    config_dir: &Path,
    cancel: Option<&Cancel>,
) -> Arc<Pulls> {
    let Some(handle) = handle else {
        return Arc::new(Pulls::asked());
    };
    let now = now_secs();
    if let Ok(slot) = PULLS.lock()
        && let Some((at, pulls)) = slot.as_ref()
        && now - *at < PULLS_FOR_SECS
    {
        return pulls.clone();
    }
    let read = handle.block_on(async {
        tokio::select! {
            read = read_pulls(config, config_dir) => Some(read),
            () = fired(cancel) => None,
        }
    });
    let Some(read) = read.map(Arc::new) else {
        return Arc::new(Pulls::asked());
    };
    if let Ok(mut slot) = PULLS.lock() {
        *slot = Some((now, read.clone()));
    }
    read
}

/// Ends once `cancel` fired; never without one.
async fn fired(cancel: Option<&Cancel>) {
    let Some(cancel) = cancel else {
        return std::future::pending().await;
    };
    while !cancel.is_cancelled() {
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
    }
}

async fn read_pulls(config: &Config, config_dir: &Path) -> Pulls {
    use gitoodo_core::forge::url::rewrite_origin;
    let mut pulls = Pulls::asked();
    let Ok(settings) = gitoodo_core::store::settings::load_settings(config_dir).map(|o| o.settings)
    else {
        return pulls;
    };
    let targets = match crate::work::targets(config, &settings).await {
        Ok(t) => t,
        Err(e) => {
            tracing::warn!(event = "autoclean.pulls_unknown", error = %e, "pull requests not read: the Storage page shows their state as unknown");
            return pulls;
        }
    };
    let home = home();
    for t in &targets {
        let base_url = settings
            .accounts
            .iter()
            .find(|a| a.id == t.config.account_id)
            .map(|a| a.base_url.clone())
            .unwrap_or_default();
        let checkout = config
            .local_copy(&home, &t.config.account_id, &base_url, &t.repo.full_name)
            .path;
        let found = match t.adapter.branch_pulls(&t.repo).await {
            Ok(mut list) => {
                for p in &mut list {
                    if let Ok(url) = rewrite_origin(&p.url, &base_url) {
                        p.url = url;
                    }
                }
                Some(list)
            }
            Err(e) => {
                tracing::warn!(event = "autoclean.pulls_unknown", repo = %t.repo.full_name, error = %e, "pull requests not read: the Storage page shows their state as unknown");
                None
            }
        };
        pulls.add(&checkout, found);
        if let Some(branch) = t.target_branch().await {
            pulls.add_target(&checkout, &branch);
        }
    }
    pulls
}

/// The temp variables of a local worker of `key`; empty when its folder cannot be made (the
/// worker then uses the system's temp folder, as before).
pub(super) fn run_temp_env(key: &str) -> Vec<(String, String)> {
    match run_tmp::create(key) {
        Ok(dir) => run_tmp::env(&dir),
        Err(e) => {
            tracing::warn!(event = "autoclean.run_temp_failed", item = "A4", error = %e, "worker uses the system temp folder");
            Vec::new()
        }
    }
}

/// The second half of the disk guard's pass for a low disk: tier B with its low-disk rules, in
/// stages, until `need` bytes went or the volume has `goal` bytes free. Built where the pass
/// starts, run on its task after the build output of idle worktrees.
pub(super) struct LowPass {
    pub state_dir: PathBuf,
    pub config_dir: PathBuf,
    pub config: Config,
    /// The worktrees' volume: the pass runs only when it is the home folder's.
    pub volume: PathBuf,
    /// Bytes still missing up to the goal.
    pub need: u64,
    /// Free bytes the pass frees up to (`disk::cleanup_bounds`).
    pub goal: u64,
}

/// What the second half of a pass for a low disk did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct LowOutcome {
    /// Bytes that really went.
    pub freed: u64,
    /// It could not run now (another pass did not end in time): the next try comes soon.
    pub busy: bool,
    /// Enough is free again, or nothing was missing.
    pub reached: bool,
}

impl LowPass {
    /// Runs the pass. A scheduled pass that runs now is asked to stop first: the low disk wins.
    pub async fn run(self) -> LowOutcome {
        if self.need == 0 {
            return LowOutcome {
                reached: true,
                ..LowOutcome::default()
            };
        }
        // The same check on a Windows drive or share as on a Unix device (`disk::same_volume`).
        if !gitoodo_core::hygiene::disk::same_volume(&self.volume, &home()) {
            tracing::info!(
                event = "autoclean.low_skipped",
                reason = "other-volume",
                "the worktrees are on another volume than the home folder"
            );
            return LowOutcome::default();
        }
        if !take_turn().await {
            tracing::info!(
                event = "autoclean.low_skipped",
                reason = "pass-running",
                waited_secs = WAIT_FOR_PASS_SECS,
                "a cleanup pass still runs; the next reading tries again soon"
            );
            return LowOutcome {
                busy: true,
                ..LowOutcome::default()
            };
        }
        let Self {
            state_dir,
            config_dir,
            config,
            need,
            goal,
            ..
        } = self;
        let report = tokio::task::spawn_blocking(move || {
            let repos = service::repos(&config, &config_dir, &state_dir);
            let settings = status::Settings::load(&config_dir);
            let mut report = service::run(
                &state_dir,
                &config_dir,
                &repos,
                Reason::DiskLow {
                    need_bytes: need,
                    goal_free: goal,
                },
                Mode::Real,
                Cancel::new(),
            );
            // Last, only when the user switched it on (#1804): the build output of their own
            // repositories that rested, for what is still missing.
            let left = need.saturating_sub(report.as_ref().map_or(0, |r| r.freed));
            let reached = report.as_ref().is_some_and(|r| r.target_reached);
            if settings.repo_build_when_short && report.is_some() && !reached && left > 0 {
                tracing::info!(
                    event = "autoclean.repos_short",
                    need_bytes = left,
                    goal_bytes = goal,
                    "space is still short: the build output of the user's repositories goes too, except what was built in the last minutes"
                );
                let repos_pass = service::run(
                    &state_dir,
                    &config_dir,
                    &repos,
                    Reason::ReposShort {
                        need_bytes: left,
                        goal_free: goal,
                    },
                    Mode::Real,
                    Cancel::new(),
                );
                if let (Some(first), Some(second)) = (report.as_mut(), repos_pass) {
                    first.freed = first.freed.saturating_add(second.freed);
                    first.target_reached = second.target_reached;
                }
            } else if !settings.repo_build_when_short && !reached {
                tracing::info!(
                    event = "autoclean.skipped",
                    item = "repos",
                    target = "",
                    reason = "repo-build-auto-off",
                    "the build output of the user's repositories stays: removing it when space is short is switched off"
                );
            }
            // The disk warning offers the build output of the user's repositories (#1418):
            // with what it holds now, not as of the last survey.
            let list = service::repo_build(
                &gitoodo_core::autoclean::system::Host,
                &repos,
                &settings,
                &State::load(&state_dir),
            );
            let _ = status::update(&state_dir, |s| s.repo_build = list);
            report
        })
        .await
        .ok()
        .flatten();
        BUSY.store(false, Ordering::SeqCst);
        report.map_or_else(LowOutcome::default, |r| LowOutcome {
            freed: r.freed,
            busy: false,
            reached: r.target_reached,
        })
    }
}

/// Takes the one pass slot for a pass for a low disk: at once when free, else after asking the
/// scheduled pass or survey that holds it to stop and waiting for it a little.
async fn take_turn() -> bool {
    if !BUSY.swap(true, Ordering::SeqCst) {
        return true;
    }
    let stopped = preempt(&PREEMPTIBLE);
    tracing::info!(
        event = "autoclean.low_waits",
        stopped_scheduled = stopped,
        "a cleanup pass runs: the pass for the low disk waits for it"
    );
    for _ in 0..WAIT_FOR_PASS_SECS {
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        if !BUSY.swap(true, Ordering::SeqCst) {
            return true;
        }
    }
    false
}

/// Asks the scheduled pass or the survey registered in `slot` to stop; whether one was there.
/// A pass for a low disk and a removal the user asked for never wait for them.
fn preempt(slot: &Mutex<Option<Cancel>>) -> bool {
    slot.lock()
        .ok()
        .and_then(|c| c.as_ref().map(Cancel::cancel))
        .is_some()
}

/// Runs `work` with a cancellation registered in `slot`, so [`preempt`] can stop it.
fn preemptible<T>(slot: &Mutex<Option<Cancel>>, work: impl FnOnce(Cancel) -> T) -> T {
    let cancel = Cancel::new();
    if let Ok(mut s) = slot.lock() {
        *s = Some(cancel.clone());
    }
    let out = work(cancel);
    if let Ok(mut s) = slot.lock() {
        *s = None;
    }
    out
}

/// Whether a request is preempting (logged once per running pass).
static PREEMPTING: AtomicBool = AtomicBool::new(false);

/// What the next pass does, if anything.
enum Job {
    Requests(Vec<service::Request>),
    Scheduled,
    Survey,
}

impl Dispatcher {
    /// Looks once a minute whether a pass is due and starts it on its own thread.
    pub(super) fn autoclean_tick(&self) {
        let now = now_secs();
        let started = match STARTED.compare_exchange(0, now, Ordering::Relaxed, Ordering::Relaxed) {
            Ok(_) => now,
            Err(first) => first,
        };
        let state_dir = self.state_dir.clone();
        // A suggestion the user confirmed starts within a second; the rest once a minute.
        let asked = service::has_requests(&state_dir);
        if BUSY.load(Ordering::SeqCst) {
            // It does not wait for a scheduled pass or a survey: they stop, it starts once the
            // slot is free (a pass for a low disk or another request finish first).
            if asked && preempt(&PREEMPTIBLE) && !PREEMPTING.swap(true, Ordering::SeqCst) {
                tracing::info!(
                    event = "autoclean.request_preempts",
                    "a removal the user asked for waits: the running pass stops for it"
                );
            }
            return;
        }
        PREEMPTING.store(false, Ordering::SeqCst);
        let config_dir = self.config_dir.clone();
        if !asked {
            if now - LAST_TICK.load(Ordering::Relaxed) < TICK_EVERY_SECS
                || now - started < FIRST_AFTER_SECS
            {
                return;
            }
            LAST_TICK.store(now, Ordering::Relaxed);
        }
        let Ok(config) = self.current_config() else {
            return;
        };
        if BUSY.swap(true, Ordering::SeqCst) {
            return;
        }
        let Some(job) = next_job(&state_dir, now) else {
            BUSY.store(false, Ordering::SeqCst);
            return;
        };
        let handle = tokio::runtime::Handle::try_current().ok();
        let spawned = std::thread::Builder::new()
            .name("autoclean".to_owned())
            .spawn(move || {
                let repos = service::repos(&config, &config_dir, &state_dir);
                match job {
                    Job::Requests(requests) => {
                        // The removal of the repositories' build output needs no forge: it
                        // starts at once, the pull requests are read only for the others.
                        let pulls = if service::need_pulls(&requests) {
                            pulls(handle.as_ref(), &config, &config_dir, None)
                        } else {
                            Arc::new(Pulls::asked())
                        };
                        for request in &requests {
                            service::carry_out(&state_dir, &config_dir, &repos, &pulls, request);
                        }
                        // The page's figures follow in a survey of their own, which the next
                        // request may stop.
                        LAST_SURVEY.store(0, Ordering::Relaxed);
                    }
                    Job::Scheduled => {
                        // A pass for a low disk or a request may stop it.
                        let _ = preemptible(&PREEMPTIBLE, |cancel| {
                            service::run(
                                &state_dir,
                                &config_dir,
                                &repos,
                                Reason::Scheduled,
                                Mode::Real,
                                cancel,
                            )
                        });
                        // Checkouts workers of other machines made here over ssh (#1680).
                        service::scratch_sweep(&config_dir, &repos);
                        let _ = status::update(&state_dir, |s| s.last_check = now_secs());
                    }
                    Job::Survey => {
                        let done = preemptible(&PREEMPTIBLE, |cancel| {
                            let pulls = pulls(handle.as_ref(), &config, &config_dir, Some(&cancel));
                            !cancel.is_cancelled()
                                && service::survey(&state_dir, &config_dir, &repos, &pulls, &cancel)
                        });
                        if !done {
                            LAST_SURVEY.store(0, Ordering::Relaxed);
                        }
                    }
                }
                BUSY.store(false, Ordering::SeqCst);
            });
        if let Err(e) = spawned {
            BUSY.store(false, Ordering::SeqCst);
            tracing::warn!(event = "autoclean.thread_failed", error = %e, "cleanup not started");
        }
    }
}

/// Confirmed suggestions first, then the hourly check, then the survey.
fn next_job(state_dir: &Path, now: i64) -> Option<Job> {
    let requests = service::take_requests(state_dir);
    if !requests.is_empty() {
        return Some(Job::Requests(requests));
    }
    if now - State::load(state_dir).last_check >= CHECK_EVERY_SECS {
        return Some(Job::Scheduled);
    }
    if now - LAST_SURVEY.load(Ordering::Relaxed) >= SURVEY_EVERY_SECS {
        LAST_SURVEY.store(now, Ordering::Relaxed);
        return Some(Job::Survey);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A request the user confirmed stops the scheduled pass or the survey that runs (they
    /// register their cancellation) instead of waiting for it; with nothing registered there is
    /// nothing to stop.
    #[test]
    fn a_request_stops_a_running_scheduled_pass_or_survey() {
        let slot = Mutex::new(None);
        assert!(!preempt(&slot), "nothing runs");
        let stopped = preemptible(&slot, |cancel| {
            assert!(!cancel.is_cancelled());
            // The tick sees a request while this pass holds the slot.
            assert!(preempt(&slot));
            cancel.is_cancelled()
        });
        assert!(stopped, "the pass learns it should stop");
        assert!(!preempt(&slot), "the slot is free again once it ended");
    }

    /// A request goes before the hourly check and the survey.
    #[test]
    fn a_request_is_the_next_job() {
        let dir = tempfile::tempdir().unwrap();
        service::request(dir.path(), service::REPO_BUILD, &[]).unwrap();
        let Some(Job::Requests(list)) = next_job(dir.path(), i64::MAX / 2) else {
            panic!("the request first");
        };
        assert_eq!(list.len(), 1);
        assert!(matches!(
            next_job(dir.path(), i64::MAX / 2),
            Some(Job::Scheduled)
        ));
    }
}
