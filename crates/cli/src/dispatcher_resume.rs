//! Satellite workers that pick their agent session up again (`Request::Spawn`'s `resume`)
//! instead of holding the machine back. No wait for "the workers are done" may last forever:
//!
//! * **Update.** A worker machine with this build installed takes it up only once no worker
//!   runs there (`satellite::watch_binary`, `Request::RestartService`), and its workers are
//!   children of its service, so they cannot outlive the switch. Workers that wait anyway
//!   (paused at the usage limit, idle at a turn end, waiting for a person) held the update
//!   back for days, and with it the sign-in only the new build takes and the newer agent CLI
//!   a restart would load. When every worker there is such a one and this dispatcher's, they
//!   are ended (drained); once the machine runs the new build, each resumes its session in its
//!   worktree.
//! * **Upper bound.** An update that has waited [`FORCE_SECS`] is drained the same way, also
//!   workers that still work and whatever state the machine reports for them (an older build
//!   reports none): each resumes its session on the new build (#1464), logged as
//!   `dispatch.wait_stuck`. An update never waits longer for the work there. The wait is
//!   counted across restarts of this dispatcher ([`WAITS_FILE`] in its state folder), so app
//!   updates in a row do not start it anew each time.
//! * **Account switch.** A worker paused at the limit of the old account resumes once its
//!   machine works with this computer's account and that account is free, also when no switch
//!   was seen (a dispatcher that started after it, a machine that took its update after it).
//! * **Sign-in screen.** A worker that sat at its agent's sign-in screen there gets this
//!   computer's sign-in pushed and starts once more in place; only when the machine does not
//!   take it does the issue go elsewhere.
//!
//! Each issue is restarted this way at most once per [`RETRY_SECS`], so a machine that keeps
//! refusing never loops.
//!
//! A resolver run is drained like a worker but not resumed in place: its attempt goes back into
//! the resolver's queue without costing a start (`Dispatcher::resolver_drained`), so it starts
//! again in a system slot within the limits, on any machine with room.

use super::{Dispatcher, Meta, REMOTE_SETTLE_SECS, now_secs};
use gitoodo_core::agent::AgentKind;
use gitoodo_core::dispatcher_rpc::WorkerInfo;
use gitoodo_core::logging::run::{End, Outcome};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::{Mutex, PoisonError};

/// Least time between two restarts of one issue by this module.
pub(super) const RETRY_SECS: i64 = 15 * 60;
/// A drained machine that has not come back on the new build after this long gets its workers
/// back anyway (on the build it runs): the work goes on instead of waiting for the switch.
pub(super) const DRAIN_WAIT_SECS: i64 = 30 * 60;
/// Longest wait of an installed update for the workers there (#1464): then they are ended and
/// resume their sessions on the new build.
pub(super) const FORCE_SECS: i64 = 10 * 60;
/// The machines waiting to take up their update and since when, in the dispatcher's state
/// folder (JSON object, machine → unix seconds).
pub(super) const WAITS_FILE: &str = "update-waits.json";
/// A wait read back from [`WAITS_FILE`] that is older than this is not taken up: the
/// dispatcher was away long enough that it starts counting anew.
const WAITS_KEEP_SECS: i64 = 6 * 60 * 60;

/// Whether the satellite's worker waits without working: paused at the usage limit, idle at a
/// turn end, or waiting for a person.
#[must_use]
pub(super) fn parked(info: &WorkerInfo) -> bool {
    info.limited || info.idle || info.held
}

/// The workers to end so a machine takes up its installed update: all of `listed` (its
/// workers), when every one is this dispatcher's (`ours`) and either parked (`workers`) or the
/// wait reached [`FORCE_SECS`] (`forced`). Empty when one works before that, or belongs to
/// another dispatcher (which could not resume it), or nothing runs.
#[must_use]
pub(super) fn drain_plan(
    listed: &BTreeSet<String>,
    workers: &BTreeMap<String, WorkerInfo>,
    ours: &BTreeSet<String>,
    forced: bool,
) -> Vec<String> {
    let all = listed
        .iter()
        .all(|key| ours.contains(key) && (forced || workers.get(key).is_some_and(parked)));
    if all {
        listed.iter().cloned().collect()
    } else {
        Vec::new()
    }
}

/// Drained runs, waiting machines and the last restart of each issue.
#[derive(Debug, Default)]
pub(super) struct Resumes {
    inner: Mutex<Inner>,
}

#[derive(Debug, Default)]
struct Inner {
    /// Issue key → (machine, unix seconds it was drained).
    drained: BTreeMap<String, (String, i64)>,
    /// Issue key → unix seconds of its last restart here.
    tried: BTreeMap<String, i64>,
    /// Machine → unix seconds since it waits to take up its update.
    waiting: BTreeMap<String, i64>,
    /// Whether `waiting` was read back from [`WAITS_FILE`].
    waits_loaded: bool,
    /// Issue key → unix seconds since its restart waits for its machine's update (#1463).
    held: BTreeMap<String, i64>,
}

impl Resumes {
    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Notes whether `host` waits to take up its update at `now`; `true` once it has waited
    /// [`FORCE_SECS`] or longer. With `dir` (the state folder) the waits are read from and kept
    /// in [`WAITS_FILE`] there, so a restarted dispatcher counts on.
    pub(super) fn waits(&self, host: &str, waiting: bool, now: i64, dir: Option<&Path>) -> bool {
        let file = dir.map(|dir| dir.join(WAITS_FILE));
        let mut inner = self.lock();
        if !inner.waits_loaded {
            inner.waits_loaded = true;
            if let Some(read) = file.as_deref().and_then(|f| std::fs::read(f).ok()) {
                let read: BTreeMap<String, i64> = serde_json::from_slice(&read).unwrap_or_default();
                for (machine, since) in read {
                    if since <= now && now - since < WAITS_KEEP_SECS {
                        inner.waiting.entry(machine).or_insert(since);
                    }
                }
            }
        }
        let (changed, forced) = if waiting {
            let before = inner.waiting.len();
            let since = *inner.waiting.entry(host.to_owned()).or_insert(now);
            (inner.waiting.len() != before, now - since >= FORCE_SECS)
        } else {
            (inner.waiting.remove(host).is_some(), false)
        };
        if changed && let Some(file) = &file {
            let text = serde_json::to_vec(&inner.waiting).unwrap_or_default();
            let next = file.with_extension("json.tmp");
            if let Err(err) =
                std::fs::write(&next, text).and_then(|()| std::fs::rename(&next, file))
            {
                tracing::warn!(event = "dispatch.update_waits_unsaved", error = %err, "the update waits were not kept; a restart counts them anew");
            }
        }
        forced
    }

    /// Notes that `key` on `host` was ended for the machine's update at `now`.
    pub(super) fn drain(&self, key: &str, host: &str, now: i64) {
        self.lock()
            .drained
            .insert(key.to_owned(), (host.to_owned(), now));
    }

    /// The drained runs that still hold their slot of the total at `now` (#1531): a worker ended
    /// for its machine's update resumes after it, so no new start takes its slot meanwhile. One
    /// whose machine never comes back gives it up after twice [`DRAIN_WAIT_SECS`].
    pub(super) fn holding(&self, now: i64) -> Vec<String> {
        self.lock()
            .drained
            .iter()
            .filter(|(_, (_, at))| now - at < 2 * DRAIN_WAIT_SECS)
            .map(|(key, _)| key.clone())
            .collect()
    }

    /// The drained runs due to resume now and takes them: those on a machine `updated` says
    /// runs the new build, and those drained longer than [`DRAIN_WAIT_SECS`] ago on one that
    /// `reachable` says answers.
    pub(super) fn take_due(
        &self,
        now: i64,
        updated: impl Fn(&str) -> bool,
        reachable: impl Fn(&str) -> bool,
    ) -> Vec<(String, String)> {
        let mut inner = self.lock();
        let due: Vec<(String, String)> = inner
            .drained
            .iter()
            .filter(|(_, (host, at))| {
                updated(host) || (reachable(host) && now - at >= DRAIN_WAIT_SECS)
            })
            .map(|(key, (host, _))| (key.clone(), host.clone()))
            .collect();
        for (key, _) in &due {
            inner.drained.remove(key);
        }
        due
    }

    /// Notes that the restart of `key` waits for its machine's update from `now` on; `true`
    /// when it did not wait already (logged once).
    pub(super) fn hold(&self, key: &str, now: i64) -> bool {
        let mut inner = self.lock();
        if inner.held.contains_key(key) {
            return false;
        }
        inner.held.insert(key.to_owned(), now);
        true
    }

    /// Seconds the restart of `key` has waited for its machine's update; `None` while it does not.
    pub(super) fn held_for(&self, key: &str, now: i64) -> Option<i64> {
        self.lock().held.get(key).map(|since| now - since)
    }

    /// The restart of `key` no longer waits (done, or sent elsewhere).
    pub(super) fn release_hold(&self, key: &str) {
        self.lock().held.remove(key);
    }

    /// Whether `key` may be restarted now ([`RETRY_SECS`] since the last time); notes the
    /// restart when it may.
    pub(super) fn try_restart(&self, key: &str, now: i64) -> bool {
        let mut inner = self.lock();
        if inner.tried.get(key).is_some_and(|at| now - at < RETRY_SECS) {
            return false;
        }
        inner.tried.insert(key.to_owned(), now);
        true
    }
}

impl Dispatcher {
    /// Ends the waiting workers of machines that wait to take up their installed update
    /// ([`drain_plan`]); [`Self::resume_drained`] starts them again. Call every remote poll.
    pub(super) async fn drain_for_updates(&self) {
        let now = now_secs();
        for (host, facts) in self.fleet.snapshot() {
            let waiting = facts.online && facts.updating && !facts.issues.is_empty();
            let forced = self
                .resumes
                .waits(&host, waiting, now, Some(&self.state_dir));
            if !waiting {
                continue;
            }
            let ours: BTreeSet<String> = self
                .remote_map()
                .iter()
                .filter(|(_, r)| r.host == host && !r.exited && !r.spec.program.is_empty())
                .filter(|(_, r)| now - r.started_at.max(r.adopted_at) >= REMOTE_SETTLE_SECS)
                .map(|(k, _)| k.clone())
                .collect();
            let keys = drain_plan(&facts.issues, &facts.workers, &ours, forced);
            if forced && !keys.is_empty() {
                tracing::warn!(event = "dispatch.wait_stuck", host = %host, wait = "machine_update", workers = keys.len(), "the update waited its longest; the workers there are ended and resume their sessions after it");
            }
            for key in keys {
                // Ended before the kill, so its exit report is not taken for the end of its work.
                let meta = {
                    let mut runs = self.remote_map();
                    let Some(run) = runs.get_mut(&key) else {
                        continue;
                    };
                    run.exited = true;
                    run.meta.clone()
                };
                let resolver = self.is_resolver(&meta);
                if !resolver {
                    self.resumes.drain(&key, &host, now);
                }
                let kill = gitoodo_core::dispatcher_rpc::Request::Kill { issue: key.clone() };
                let _ = gitoodo_core::satellite_client::call_once(&facts.link, &kill).await;
                self.fleet.clear_silent(&host, &key);
                self.runs.close(
                    "worker.run",
                    &meta.run_id,
                    End::failed(Outcome::Cancelled, "machine_update", None),
                );
                tracing::info!(event = "dispatch.update_drained", issue = %key, host = %host, resolver, "worker waiting on a machine with an update ended; it resumes after the update");
                if resolver {
                    self.resolver_drained(&meta);
                }
            }
        }
    }

    /// Starts the drained workers again once their machine runs the new build (or waited
    /// [`DRAIN_WAIT_SECS`] in vain): each resumes its session, with the sign-in pushed first.
    pub(super) async fn resume_drained(&self) {
        let fleet = self.fleet.snapshot();
        // A drained worker held its slot of the total through the update (`Resumes::holding`):
        // reserved before it leaves the drained list, it resumes in that slot, never on top
        // and never pushed out by a start meanwhile (#1531).
        let max = self
            .last_good_config()
            .map_or(u32::MAX, |c| c.dispatch.max_workers);
        let _held: Vec<_> = self
            .resumes
            .holding(now_secs())
            .iter()
            .filter_map(|key| self.reserve_slot(key, max))
            .collect();
        let due = self.resumes.take_due(
            now_secs(),
            |h| fleet.get(h).is_some_and(|f| f.online && !f.outdated),
            |h| fleet.get(h).is_some_and(|f| f.online),
        );
        for (key, host) in due {
            let run = self
                .remote_map()
                .get(&key)
                .filter(|r| r.exited && r.host == host)
                .map(|r| (r.meta.clone(), r.spec.clone(), r.restarts));
            let Some((meta, spec, restarts)) = run else {
                continue;
            };
            tracing::info!(event = "dispatch.update_resumed", issue = %key, host = %host, "worker resumes its session after the machine's update");
            self.restart_remote(&host, &meta, spec, restarts, true)
                .await;
        }
    }

    /// The workers of `agent` on `host` paused at the limit, when the machine works with this
    /// computer's account (`login`, its report) and that account is free here: they resume
    /// with it (`restart_remote_limited`), also without a switch seen in between.
    pub(super) fn limited_on_main(
        &self,
        host: &str,
        agent: AgentKind,
        login: Option<&str>,
    ) -> bool {
        let main = self.hub.follow().main(agent).map(str::to_owned);
        if main.is_none() || login != main.as_deref() {
            return false;
        }
        let fleet = self.fleet.snapshot();
        let Some(facts) = fleet.get(host) else {
            return false;
        };
        self.remote_map().values().any(|r| {
            r.host == host
                && r.meta.agent == agent
                && !r.exited
                && facts.workers.get(&r.meta.key).is_some_and(|w| w.limited)
        })
    }

    /// A worker of `meta` sat at its agent's sign-in screen on `host`: this computer's sign-in
    /// goes there, and when the machine takes it, the worker starts once more in place
    /// (resuming its session). `false` when it does not (or it was tried within
    /// [`RETRY_SECS`]): the issue then goes elsewhere.
    pub(super) async fn retry_after_sign_in(&self, meta: &Meta, host: &str) -> bool {
        let run = self
            .remote_map()
            .get(&meta.key)
            .filter(|r| r.host == host && !r.spec.program.is_empty())
            .map(|r| (r.spec.clone(), r.restarts));
        let Some((spec, restarts)) = run else {
            return false;
        };
        if !self.resumes.try_restart(&meta.key, now_secs()) {
            return false;
        }
        self.push_logins(host, Some(meta.agent)).await;
        let taken = self.fleet.snapshot().get(host).is_some_and(|f| {
            f.logins
                .iter()
                .any(|h| h.agent == meta.agent && (h.used || meta.agent == AgentKind::ClaudeCode))
        });
        if !taken {
            return false;
        }
        tracing::info!(event = "dispatch.sign_in_retry", issue = %meta.key, host = %host, agent = meta.agent.program(), "worker at the sign-in screen starts again with this computer's sign-in");
        self.runs.close(
            "worker.run",
            &meta.run_id,
            End::failed(Outcome::Cancelled, "login_prompt", None),
        );
        self.restart_remote(host, meta, spec, restarts, true).await;
        true
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    pub(in crate::dispatcher) fn info(key: &str, limited: bool, idle: bool) -> WorkerInfo {
        WorkerInfo {
            model_choice: None,
            issue: key.to_owned(),
            worker: "w".to_owned(),
            host: "satellite".to_owned(),
            restarts: 0,
            agent: None,
            started_at: None,
            held: false,
            disk_paused: false,
            limited,
            limited_until: None,
            idle,
            live: None,
            network_lost: false,
        }
    }

    fn set(keys: &[&str]) -> BTreeSet<String> {
        keys.iter().map(|k| (*k).to_owned()).collect()
    }

    /// The update deadlock: workers paused at the limit or idle hold an installed update back
    /// no longer; one that works, or another dispatcher's, still does.
    #[test]
    fn only_a_machine_whose_workers_all_wait_is_drained() {
        let listed = set(&["a#1", "a#2"]);
        let mut workers = BTreeMap::new();
        workers.insert("a#1".to_owned(), info("a#1", true, false));
        workers.insert("a#2".to_owned(), info("a#2", false, true));
        let ours = set(&["a#1", "a#2"]);
        assert_eq!(
            drain_plan(&listed, &workers, &ours, false),
            vec!["a#1", "a#2"]
        );
        workers.insert("a#2".to_owned(), info("a#2", false, false));
        assert!(
            drain_plan(&listed, &workers, &ours, false).is_empty(),
            "one works"
        );
        workers.insert("a#2".to_owned(), info("a#2", true, false));
        assert!(
            drain_plan(&listed, &workers, &set(&["a#1"]), false).is_empty(),
            "another dispatcher's worker"
        );
        assert!(drain_plan(&BTreeSet::new(), &workers, &ours, false).is_empty());
    }

    /// The upper bound (#1464): a machine waits for its update while its workers work on (or
    /// report no state, an older build). Within [`FORCE_SECS`] it waits; then this
    /// dispatcher's workers are ended, also working ones, and resume after the switch. Another
    /// dispatcher's worker is never ended (nobody here could resume it).
    #[test]
    fn an_update_waits_for_working_workers_at_most_the_force_time() {
        let r = Resumes::default();
        let listed = set(&["a#1", "a#2"]);
        let ours = listed.clone();
        let working = BTreeMap::from([("a#1".to_owned(), info("a#1", false, false))]);
        let t0 = 1_000_000;
        let mut drained = Vec::new();
        for minute in 0..=20 {
            let forced = r.waits("mac", true, t0 + minute * 60, None);
            drained = drain_plan(&listed, &working, &ours, forced);
            if !drained.is_empty() {
                assert_eq!(minute * 60, FORCE_SECS, "forced right at the bound");
                break;
            }
        }
        assert_eq!(drained, vec!["a#1", "a#2"], "never an endless wait");
        assert!(drain_plan(&listed, &working, &set(&["a#1"]), true).is_empty());
        // The wait ends: its clock starts anew.
        assert!(!r.waits("mac", false, t0 + 3 * FORCE_SECS, None));
        assert!(!r.waits("mac", true, t0 + 3 * FORCE_SECS, None));
    }

    /// App updates in a row restart the dispatcher: the wait is read back from the state
    /// folder and the bound holds; a wait from long ago, or one that ended, is not taken up.
    #[test]
    fn the_update_wait_counts_across_restarts() {
        let dir = tempfile::tempdir().unwrap();
        let dir = Some(dir.path());
        let t0 = 1_000_000;
        assert!(!Resumes::default().waits("pc", true, t0, dir));
        assert!(!Resumes::default().waits("pc", true, t0 + FORCE_SECS - 1, dir));
        assert!(
            Resumes::default().waits("pc", true, t0 + FORCE_SECS, dir),
            "forced after restarts"
        );
        assert!(
            !Resumes::default().waits("pc", true, t0 + WAITS_KEEP_SECS, dir),
            "away too long: counted anew"
        );
        let r = Resumes::default();
        assert!(!r.waits("pc", false, t0 + WAITS_KEEP_SECS + 1, dir));
        assert!(
            !Resumes::default().waits("pc", true, t0 + WAITS_KEEP_SECS + FORCE_SECS, dir),
            "ended: counted anew"
        );
    }

    #[test]
    fn drained_runs_resume_once_the_machine_runs_the_new_build_or_after_the_wait() {
        let r = Resumes::default();
        r.drain("a#1", "mac", 1000);
        r.drain("a#2", "pc", 1000);
        assert!(r.take_due(1010, |_| false, |_| true).is_empty());
        assert_eq!(
            r.take_due(1010, |h| h == "mac", |_| true),
            vec![("a#1".to_owned(), "mac".to_owned())]
        );
        assert!(
            r.take_due(1000 + DRAIN_WAIT_SECS, |_| false, |_| false)
                .is_empty(),
            "not while unreachable"
        );
        assert_eq!(
            r.take_due(1000 + DRAIN_WAIT_SECS, |_| false, |_| true)
                .len(),
            1
        );
        assert!(
            r.take_due(1000 + DRAIN_WAIT_SECS, |_| true, |_| true)
                .is_empty()
        );
    }

    // `dispatcher::tests` (its fake dispatcher) is built for Unix only (#1682).
    #[cfg(unix)]
    fn run_on(d: &Dispatcher, key: &str, started_at: i64) {
        let spec = crate::pty_host::SpawnSpec {
            program: "claude".into(),
            args: vec!["brief".into()],
            cwd: std::env::temp_dir(),
            env: Vec::new(),
            clean_env: false,
            agent: Some(AgentKind::ClaudeCode),
            transcript: None,
        };
        d.remote_map().insert(
            key.to_owned(),
            super::super::RemoteRun {
                host: "sat".into(),
                meta: super::super::tests::meta(key),
                spec,
                cwd: "~/wt".into(),
                restarts: 0,
                exited: false,
                started_at,
                adopted_at: 0,
            },
        );
    }

    /// The production loop: a machine with the update installed waits "until its workers are
    /// done" while its three workers wait at the weekly limit. They are ended for the update
    /// (their runs kept, not ended as work), and resume once it runs the new build.
    // `dispatcher::tests` (its fake dispatcher) is built for Unix only (#1682).
    #[cfg(unix)]
    #[tokio::test]
    async fn limit_paused_workers_are_drained_for_the_update_and_resume_after_it() {
        let dir = tempfile::tempdir().unwrap();
        let (hub, _rx) = super::super::tests::fast(6000, 1);
        let d = super::super::tests::bare_dispatcher(dir.path(), hub);
        let keys = ["a/o/r#15", "a/o/r#1051", "a/o/r#4"];
        for key in keys {
            run_on(&d, key, 0);
        }
        let workers: BTreeMap<String, WorkerInfo> = keys
            .iter()
            .map(|k| ((*k).to_owned(), info(k, true, false)))
            .collect();
        let waiting = crate::fleet::SatFacts {
            online: true,
            outdated: true,
            updating: true,
            issues: keys.iter().map(|k| (*k).to_owned()).collect(),
            workers,
            ..crate::fleet::SatFacts::default()
        };
        d.fleet.set_for_test("sat", waiting);
        d.drain_for_updates().await;
        for key in keys {
            assert!(d.remote_map()[key].exited, "{key} ended for the update");
        }
        // Not yet on the new build: nothing restarts.
        d.resume_drained().await;
        assert_eq!(d.resumes.lock().drained.len(), 3);
        // On the new build: each is due (its restart is tried; this test has no machine).
        d.fleet.set_for_test(
            "sat",
            crate::fleet::SatFacts {
                online: true,
                ..crate::fleet::SatFacts::default()
            },
        );
        d.resume_drained().await;
        assert!(d.resumes.lock().drained.is_empty());
    }

    /// The account switch without a switch seen: the machine works with this computer's
    /// account, a worker there waits at the old account's limit, so it resumes.
    // `dispatcher::tests` (its fake dispatcher) is built for Unix only (#1682).
    #[cfg(unix)]
    #[tokio::test]
    async fn a_worker_paused_at_the_limit_on_this_computers_account_waits_for_nothing() {
        use gitoodo_core::orchestration::dispatch::pool::ProviderUsage;
        let dir = tempfile::tempdir().unwrap();
        let (hub, _rx) = super::super::tests::fast(6000, 1);
        let d = super::super::tests::bare_dispatcher(dir.path(), hub);
        d.hub
            .follow()
            .main_changed([Some("acct-new".into()), None, None, None]);
        run_on(&d, "a/o/r#2", 0);
        let facts = |limited: bool| crate::fleet::SatFacts {
            online: true,
            issues: set(&["a/o/r#2"]),
            workers: BTreeMap::from([("a/o/r#2".to_owned(), info("a/o/r#2", limited, false))]),
            providers: vec![ProviderUsage {
                subscription_ended: false,
                agent: AgentKind::ClaudeCode,
                ready: true,
                usage: gitoodo_core::orchestration::dispatch::usage::Tracker::default().status(0),
                blocked: false,
                locked_until: None,
                wait: None,
                login: Some("acct-new".into()),
                share: None,
            }],
            ..crate::fleet::SatFacts::default()
        };
        d.fleet.set_for_test("sat", facts(true));
        let main = Some("acct-new");
        assert!(d.limited_on_main("sat", AgentKind::ClaudeCode, main));
        assert!(!d.limited_on_main("sat", AgentKind::ClaudeCode, Some("acct-old")));
        assert!(!d.limited_on_main("sat", AgentKind::Codex, main));
        d.fleet.set_for_test("sat", facts(false));
        assert!(
            !d.limited_on_main("sat", AgentKind::ClaudeCode, main),
            "it works"
        );
    }

    #[test]
    fn an_issue_is_restarted_at_most_once_per_retry_window() {
        let r = Resumes::default();
        assert!(r.try_restart("a#1", 100));
        assert!(!r.try_restart("a#1", 100 + RETRY_SECS - 1));
        assert!(r.try_restart("a#2", 101));
        assert!(r.try_restart("a#1", 100 + RETRY_SECS));
    }
}
