//! Satellite workers across a dispatcher restart. A worker on a satellite runs under that
//! machine's service and outlives every update or restart of this dispatcher. The dispatcher
//! keeps what it needs to supervise such a worker in `remote-runs.json`
//! (`gitoodo_core::orchestration::dispatch::remote_runs`) and takes the workers over at its start,
//! like its local ones (`dispatcher_takeover`): their exits, hangs, idle and limit ends, delivery
//! and cleanup go the usual way again, and they show in the overview.
//!
//! It also tells each satellite after every poll which workers it owns (`Request::Claim`, under
//! its main host id), so a satellite can end a worker its main host no longer owns: its work
//! saved and delivered first.

use super::{Dispatcher, Meta, RemoteRun, now_secs, process_alive};
use crate::pty_host::SpawnSpec;
use gitoodo_core::agent::AgentKind;
use gitoodo_core::orchestration::config::Config;
use gitoodo_core::orchestration::dispatch::lease::{LeaseStore, WorktreeLease, parse_work_key};
use gitoodo_core::orchestration::dispatch::remote_runs::{self, RemoteRecord};
use gitoodo_core::orchestration::read_model::ReadModel;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::PoisonError;
use std::sync::atomic::{AtomicI64, Ordering};

/// How often a dispatcher asks the classifier for the lease id of a run taken over from its
/// lease alone, while one is missing.
const LEASE_ID_LOOK_SECS: i64 = 60;

fn meta_of(record: &RemoteRecord) -> Meta {
    Meta {
        account_id: record.account_id.clone(),
        repo: record.repo.clone(),
        number: record.number,
        key: record.key.clone(),
        worktree: record.worktree.clone(),
        branch: record.branch.clone(),
        lease_id: record.lease_id.clone(),
        worker: record.worker.clone(),
        agent: record.agent,
        run_id: record.run_id.clone(),
        run_started_ms: record.run_started_ms,
        // A resumed run keeps the model it started with (its session); the tier is only
        // chosen at the first start.
        model_labels: Vec::new(),
    }
}

fn record_of(run: &RemoteRun) -> RemoteRecord {
    let meta = &run.meta;
    RemoteRecord {
        model_choice: gitoodo_core::agent::issue_model::Choice::from_env(&run.spec.env),
        key: meta.key.clone(),
        host: run.host.clone(),
        account_id: meta.account_id.clone(),
        repo: meta.repo.clone(),
        number: meta.number,
        kind: meta.kind(),
        worktree: meta.worktree.clone(),
        branch: meta.branch.clone(),
        lease_id: meta.lease_id.clone(),
        worker: meta.worker.clone(),
        agent: meta.agent,
        run_id: meta.run_id.clone(),
        run_started_ms: meta.run_started_ms,
        program: run.spec.program.clone(),
        args: run.spec.args.clone(),
        cwd: run.cwd.clone(),
        clean_env: run.spec.clean_env,
        spawn_agent: run.spec.agent,
        restarts: run.restarts,
        started_at: run.started_at,
        exited: run.exited,
    }
}

/// Whether `lease` lets a dispatcher take over the recorded worker `record`: the same worker on
/// the same machine still holds the issue. A lease that is gone was released (the satellite was
/// unreachable too long, the worker was given up): its issue may run elsewhere now, and the
/// satellite ends the leftover worker by itself (no one claims it).
fn lease_fits(lease: Option<&WorktreeLease>, record: &RemoteRecord) -> bool {
    lease.is_some_and(|l| l.worker == record.worker && l.host == record.host)
}

/// The record of a worker from a lease alone (an earlier build kept no record): no start
/// command, so it is never restarted; its issue goes back into the queue when it ends or hangs.
/// Its lease id at the classifier is not in the local lease either: [`lease_id_in`] finds it.
fn record_from_lease(
    lease: &WorktreeLease,
    agent: AgentKind,
    worktree_root: &str,
) -> Option<RemoteRecord> {
    let work = parse_work_key(&lease.work)?;
    let cwd = gitoodo_core::orchestration::dispatch::satellite::worktree_path_for(
        worktree_root,
        &work.repo,
        work.item,
    );
    Some(RemoteRecord {
        model_choice: None,
        key: lease.work.clone(),
        host: lease.host.clone(),
        account_id: work.account,
        repo: work.repo,
        number: work.item.number(),
        kind: work.item.kind(),
        worktree: lease.worktree.clone().into(),
        branch: lease.branch.clone(),
        lease_id: String::new(),
        worker: lease.worker.clone(),
        agent,
        run_id: lease.run_id.clone(),
        run_started_ms: lease.acquired_at.saturating_mul(1000),
        program: String::new(),
        args: Vec::new(),
        cwd,
        clean_env: false,
        spawn_agent: None,
        restarts: 0,
        started_at: lease.acquired_at,
        exited: false,
    })
}

/// The id of the lease `meta`'s worker holds on its issue, as the classifier's read model shows
/// it; `None` for pull-request work keys (`!N`) or when the model does not show one for that
/// worker (an older classifier, or the lease went).
fn lease_id_in(model: &ReadModel, meta: &Meta) -> Option<String> {
    let number = meta.work().issue_number()?;
    model
        .repos
        .iter()
        .filter(|r| r.account_id == meta.account_id && r.full_name == meta.repo)
        .flat_map(|r| r.issues.iter())
        .find(|i| i.number == number)
        .and_then(|i| i.lease.as_ref())
        .filter(|l| l.worker == meta.worker && !l.id.is_empty())
        .map(|l| l.id.clone())
}

/// The issues per satellite this dispatcher owns: its tracked runs and those waiting for a
/// restart there.
fn claims_of<'a>(
    runs: impl Iterator<Item = (&'a str, &'a str)>,
) -> BTreeMap<String, BTreeSet<String>> {
    let mut claims: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (host, key) in runs {
        claims
            .entry(host.to_owned())
            .or_default()
            .insert(key.to_owned());
    }
    claims
}

impl Dispatcher {
    /// Keeps `remote-runs.json` in step with the tracked satellite runs and tells the satellites
    /// which workers are this dispatcher's. Call after every remote poll.
    pub(super) fn keep_remote_runs(&self) {
        let records: Vec<RemoteRecord> = self.remote_map().values().map(record_of).collect();
        if let Err(e) = remote_runs::save(&self.state_dir, &records) {
            tracing::warn!(event = "dispatch.remote_runs_unwritable", error = %e, "satellite runs not saved");
        }
        self.fleet.set_claims(
            self.main_host_id(),
            claims_of(records.iter().map(|r| (r.host.as_str(), r.key.as_str()))),
        );
    }

    /// This dispatcher's id for the satellites (`dispatcher_rpc::main_host_id`): it starts its
    /// workers there under it and claims them with it.
    pub(super) fn main_host_id(&self) -> String {
        gitoodo_core::dispatcher_rpc::main_host_id(&self.owner.machine, &self.state_dir)
    }

    /// Takes over the satellite workers of the previous dispatcher. Call after the instance
    /// locks and the control socket are held, before the first remote poll.
    pub(super) fn adopt_remote_runs(&self, config: &Config) -> u32 {
        let mut taken = 0;
        for record in remote_runs::load(&self.state_dir) {
            if self.remote_map().contains_key(&record.key) {
                continue;
            }
            if self.adopt_remote(config, record, "record") {
                taken += 1;
            }
        }
        self.keep_remote_runs();
        taken
    }

    /// Takes over the workers an earlier dispatcher of this machine started on a satellite
    /// without keeping a record: their lease is still there, its owner gone, and the satellite
    /// lists the worker. Each remote poll looks again until the satellite answered.
    pub(super) fn adopt_unrecorded(&self, config: &Config) {
        let fleet = self.fleet.snapshot();
        // Read only: the lease file is written only for a worker that is taken over.
        let Ok(store) = LeaseStore::load(&self.lease_file()) else {
            return;
        };
        let dead = remote_runs::dead_remote(store.iter(), super::LOCAL, &self.owner, process_alive);
        for lease in dead {
            if self.remote_map().contains_key(&lease.work) {
                continue;
            }
            let Some(facts) = fleet
                .get(&lease.host)
                .filter(|f| f.online && f.issues.contains(&lease.work))
            else {
                continue;
            };
            let agent = facts
                .workers
                .get(&lease.work)
                .and_then(|w| w.agent)
                .unwrap_or(AgentKind::ClaudeCode);
            let Some(record) = record_from_lease(&lease, agent, &config.dispatch.worktree_root)
            else {
                continue;
            };
            self.adopt_remote(config, record, "lease");
        }
    }

    /// Supervises `record`'s worker again when its lease still fits and no live dispatcher
    /// (another machine's, or another process here) owns it; `from` names the source for the
    /// log. Polls older than the takeover say nothing about it yet. A run whose worker had
    /// already ended is left to the usual recovery (see [`RemoteRecord::exited`]).
    fn adopt_remote(&self, config: &Config, record: RemoteRecord, from: &str) -> bool {
        if record.exited {
            self.ended_remote
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(record.key.clone());
            tracing::info!(event = "dispatch.remote_dropped", issue = %record.key, host = %record.host, reason = "ended", "satellite worker of the previous dispatcher had ended; its issue is recovered the usual way");
            return false;
        }
        let now = now_secs();
        let (ttl, grace) = (
            u64::from(config.lease_seconds),
            config.dispatch.lease_grace_seconds,
        );
        // Read first: the lease file is written only when the worker is taken over.
        let lease = LeaseStore::load(&self.lease_file())
            .ok()
            .and_then(|store| store.get(&record.key).cloned());
        let refusal = if !lease_fits(lease.as_ref(), &record) {
            Some("lease gone or another worker's")
        } else if !lease
            .as_ref()
            .is_some_and(|l| remote_runs::may_adopt(l.owner.as_ref(), &self.owner, process_alive))
        {
            Some("owned by another dispatcher")
        } else {
            None
        };
        let owned = refusal.is_none()
            && self.with_leases(|store| {
                // Again under the write: the lease may have changed since the read.
                let lease = store.get(&record.key).cloned();
                let Some(mut lease) = lease.filter(|l| {
                    lease_fits(Some(l), &record)
                        && remote_runs::may_adopt(l.owner.as_ref(), &self.owner, process_alive)
                }) else {
                    return false;
                };
                lease.owner = Some(self.owner.clone());
                store.take_over(lease, now, ttl, grace).is_ok()
            }) == Some(true);
        if !owned {
            let reason = refusal.unwrap_or("lease changed");
            tracing::info!(event = "dispatch.remote_dropped", issue = %record.key, host = %record.host, reason, "satellite worker of the previous dispatcher not taken over");
            return false;
        }
        let meta = meta_of(&record);
        let mut env = if record.program.is_empty() {
            Vec::new()
        } else {
            self.env_on(config, &meta, &record.program, &record.host)
        };
        if let Some(choice) = &record.model_choice {
            choice.write_env(&mut env);
        }
        let spec = SpawnSpec {
            program: record.program.clone(),
            args: record.args.clone(),
            cwd: record.worktree.clone(),
            env,
            clean_env: record.clean_env,
            agent: record.spawn_agent,
            transcript: None,
        };
        self.runs.open("worker.run", &meta.run().on(&record.host));
        tracing::info!(
            event = "dispatch.remote_reattached",
            issue = %record.key,
            host = %record.host,
            run_id = %record.run_id,
            from,
            "satellite worker of the previous dispatcher taken over"
        );
        self.fleet.clear_silent(&record.host, &record.key);
        self.remote_map().insert(
            record.key.clone(),
            RemoteRun {
                host: record.host,
                meta,
                spec,
                cwd: record.cwd,
                restarts: record.restarts,
                exited: false,
                started_at: record.started_at,
                adopted_at: now,
            },
        );
        true
    }

    /// Fills in the classifier's lease id of runs taken over from a lease alone, so their
    /// completion is accepted (`Done` names the lease). Asks the classifier at most once a
    /// minute, and only while such a run is missing its id.
    pub(super) async fn recover_lease_ids(&self) {
        static LAST: AtomicI64 = AtomicI64::new(0);
        if !self
            .remote_map()
            .values()
            .any(|r| r.meta.lease_id.is_empty())
        {
            return;
        }
        let now = now_secs();
        if now - LAST.load(Ordering::Relaxed) < LEASE_ID_LOOK_SECS {
            return;
        }
        LAST.store(now, Ordering::Relaxed);
        if let Ok(model) = gitoodo_core::service_rpc::read_model_now().await {
            self.fill_lease_ids(&model);
        }
    }

    /// [`Self::recover_lease_ids`] from `model`; how many runs got their id.
    pub(super) fn fill_lease_ids(&self, model: &ReadModel) -> usize {
        let mut filled = 0;
        for run in self
            .remote_map()
            .values_mut()
            .filter(|r| r.meta.lease_id.is_empty())
        {
            if let Some(id) = lease_id_in(model, &run.meta) {
                tracing::info!(event = "dispatch.remote_lease_found", issue = %run.meta.key, "lease of a satellite worker taken over from its lease alone found");
                run.meta.lease_id = id;
                filled += 1;
            }
        }
        if filled > 0 {
            self.keep_remote_runs();
        }
        filled
    }

    /// The lease id to report `meta`'s run done with: its own, or (taken over from a lease
    /// alone and not found yet) the one the classifier shows for its worker now.
    pub(super) async fn lease_id_for_done(&self, meta: &Meta) -> String {
        if !meta.lease_id.is_empty() || !self.remote_map().contains_key(&meta.key) {
            return meta.lease_id.clone();
        }
        let Ok(model) = gitoodo_core::service_rpc::read_model_now().await else {
            return String::new();
        };
        lease_id_in(&model, meta).unwrap_or_default()
    }

    /// Whether the satellite run of `key` can be started again: a run taken over from a lease
    /// alone has no start command.
    pub(super) fn remote_restartable(&self, key: &str) -> bool {
        self.remote_map()
            .get(key)
            .is_none_or(|run| !run.spec.program.is_empty())
    }

    /// Hands `meta`'s issue back to the queue instead of restarting a run without a start
    /// command (taken over from a lease alone).
    pub(super) async fn requeue_unrestartable(&self, meta: &Meta) {
        tracing::info!(event = "dispatch.remote_requeued", issue = %meta.key, "satellite worker taken over without its start command ended; its issue goes back into the queue");
        self.end_run(meta, "requeued");
        self.release_lease(&meta.key);
        self.deferred
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|(m, _, _)| m.key != meta.key);
        self.flag_meta(meta, gitoodo_core::service_rpc::Flag::InProgress)
            .await;
        self.flag_meta(meta, gitoodo_core::service_rpc::Flag::Release)
            .await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lease(work: &str, worker: &str, host: &str) -> WorktreeLease {
        WorktreeLease {
            work: work.into(),
            host: host.into(),
            worker: worker.into(),
            branch: "gitoodo/7-x".into(),
            worktree: "/wt/7".into(),
            acquired_at: 100,
            renewed_at: 100,
            expires_at: 200,
            run_id: "r-1".into(),
            owner: None,
        }
    }

    #[test]
    fn a_record_is_taken_over_only_while_its_own_lease_holds_the_issue() {
        let record =
            record_from_lease(&lease("acc/o/r#7", "w", "sat"), AgentKind::Codex, "~/wt").unwrap();
        assert!(lease_fits(Some(&lease("acc/o/r#7", "w", "sat")), &record));
        assert!(!lease_fits(None, &record), "released: may run elsewhere");
        assert!(!lease_fits(
            Some(&lease("acc/o/r#7", "other", "sat")),
            &record
        ));
        assert!(!lease_fits(
            Some(&lease("acc/o/r#7", "w", "local")),
            &record
        ));
    }

    #[test]
    fn a_lease_alone_gives_a_record_without_a_start_command() {
        let record =
            record_from_lease(&lease("acc/o/r#7", "w", "sat"), AgentKind::Codex, "~/wt").unwrap();
        assert_eq!(
            (
                record.account_id.as_str(),
                record.repo.as_str(),
                record.number
            ),
            ("acc", "o/r", 7)
        );
        assert!(record.program.is_empty());
        assert_eq!(record.run_id, "r-1");
        assert_eq!(record.agent, AgentKind::Codex);
        assert!(record.cwd.contains('7'));
        assert!(
            record_from_lease(&lease("session:x", "w", "sat"), AgentKind::Codex, "~").is_none()
        );
    }

    #[test]
    fn claims_group_the_issues_by_satellite() {
        let claims = claims_of([("a", "k#1"), ("b", "k#2"), ("a", "k#3")].into_iter());
        assert_eq!(claims.len(), 2);
        assert_eq!(claims["a"].len(), 2);
        assert!(claims["b"].contains("k#2"));
    }

    #[test]
    fn pull_request_leases_keep_pull_kind_and_never_borrow_issue_lease_ids() {
        use gitoodo_core::model::IssueKind;
        let pr = record_from_lease(
            &lease("gl/org/sub/proj!7", "w", "sat"),
            AgentKind::Codex,
            "~/wt",
        )
        .unwrap();
        assert_eq!(pr.kind, IssueKind::Pull);
        assert_eq!(pr.number, 7);
        assert_eq!(pr.cwd, "~/wt/proj/pr-7");

        let model: ReadModel = serde_json::from_value(serde_json::json!({
            "polled_at": null,
            "repos": [{
                "account_id": "gl",
                "full_name": "org/sub/proj",
                "state": "active",
                "issues": [{
                    "number": 7,
                    "title": "Issue 7",
                    "html_url": "",
                    "labels": [],
                    "readiness": "in-progress",
                    "dependencies": [],
                    "cycle": false,
                    "score": 0,
                    "lease": {
                        "worker": "w",
                        "host": "sat",
                        "expires_at": "1970-01-01T00:00:00Z",
                        "active": true,
                        "ours": true,
                        "id": "7-1-2-3"
                    }
                }]
            }]
        }))
        .unwrap();
        let issue_meta = meta_of(
            &record_from_lease(
                &lease("gl/org/sub/proj#7", "w", "sat"),
                AgentKind::Codex,
                "~/wt",
            )
            .unwrap(),
        );
        let pr_meta = meta_of(&pr);
        assert_eq!(lease_id_in(&model, &issue_meta).as_deref(), Some("7-1-2-3"));
        assert_eq!(lease_id_in(&model, &pr_meta), None);
    }
}
