//! Machine faults of the dispatcher (#982): a worker start that fails before the agent runs is
//! the machine's fault. The issue goes back into the queue without a restart counted or
//! `stalled`, the machine takes no new start until a retry after a back-off succeeds, and the user
//! hears about it once (alert, status). Issues an older version set `stalled` for nothing but such
//! faults go back into the queue at the start and after a machine recovered. The decisions live in
//! `gitoodo_core::orchestration::dispatch::fault`.

use super::{Dispatcher, LOCAL, Meta, now_secs};
use gitoodo_core::activity::{self, Record};
use gitoodo_core::agent::AgentKind;
use gitoodo_core::agent::detect;
use gitoodo_core::agent::worker as agent_worker;
use gitoodo_core::alerts::{self, MachineTarget};
use gitoodo_core::logging::run::{RUN_END, SPAN_START};
use gitoodo_core::logging::timeline;
use gitoodo_core::orchestration::config::Config;
use gitoodo_core::orchestration::dispatch::fault::{self, FaultKind, Ledger, Noted};
use gitoodo_core::orchestration::dispatch::lease::{issue_key, parse_issue_key};
use gitoodo_core::orchestration::read_model::Readiness;
use gitoodo_core::service_rpc::{self, Flag, Reply, Request};
use std::sync::PoisonError;
use std::sync::atomic::Ordering;

/// Stalled issues put back into the queue per push round (#988): each is a label write and a
/// comment on the forge, so a long list goes in small steps beside the dispatch.
pub(super) const RECOVER_BATCH: usize = 10;

/// The stalled issues of writable repositories whose stall no longer holds
/// ([`gitoodo_core::stall::resolved`]); `held` says whether a lease still refuses an issue's
/// claim (or work for it still runs here).
pub(super) fn resolved_stalls(
    repos: &[gitoodo_core::orchestration::read_model::RepoModel],
    held: impl Fn(&str) -> bool,
) -> Vec<String> {
    repos
        .iter()
        .filter(|r| r.state.writes())
        .flat_map(|r| {
            r.issues
                .iter()
                .filter(|i| i.readiness == Readiness::Stalled)
                .filter_map(|i| {
                    let key = issue_key(&r.account_id, &r.full_name, i.number);
                    let stall = i.stall.as_ref()?;
                    gitoodo_core::stall::resolved(stall, held(&key)).then_some(key)
                })
        })
        .collect()
}

impl Dispatcher {
    /// The name people know `host` by: this machine's name for `local`, else the satellite's.
    pub(super) fn machine_name(&self, host: &str) -> String {
        if host == LOCAL {
            self.last_good_config()
                .map(|c| c.local_name())
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| LOCAL.to_owned())
        } else {
            host.to_owned()
        }
    }

    /// Counts the end of `meta`'s run into the series of instant exits of its agent on its
    /// machine (#3013), or ends that series when it was none.
    pub(super) fn note_early_exit(&self, meta: &Meta) {
        let host = self
            .remote_map()
            .get(&meta.key)
            .map_or_else(|| LOCAL.to_owned(), |r| r.host.clone());
        let line = self.hub.early_lines.take(&meta.key, &meta.run_id);
        let name = self.machine_name(&host);
        let mut faults = self
            .hub
            .faults
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        match line {
            Some(line) => {
                faults.early_exit((&host, &name), meta.agent, &meta.repo, &line, now_secs())
            }
            None => faults.early_over(&host, meta.agent),
        }
    }

    /// Whether `host` takes no new start now: it is paused after a failed start and its back-off
    /// is not over (#982).
    pub(super) fn machine_blocked(&self, host: &str) -> bool {
        self.hub
            .faults
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .blocks(host, now_secs())
    }

    /// A start of `meta` on `host` failed before its agent ran (#982): the run ends as
    /// `start_failed`, the lease goes and the issue goes back into the queue (`in-progress` for
    /// `ready`), never `stalled`. Unless an earlier run of this attempt already reached the agent
    /// (`reached`, a restart), the issue is noted in the ledger. The machine is paused.
    pub(super) async fn machine_fault(
        &self,
        meta: &Meta,
        host: &str,
        kind: FaultKind,
        error: &str,
        reached: bool,
    ) {
        tracing::warn!(
            event = "dispatch.machine_fault",
            issue = %meta.key,
            host = %host,
            kind = kind.as_str(),
            error = %error,
            "the worker could not start on this machine; the issue goes back into the queue"
        );
        // The machine's notice speaks for every issue that failed there (one per machine, not
        // one per issue): the issue's record keeps the reason but raises no notice of its own.
        let mut record = Record::refused(Some(&meta.key), error);
        if let activity::Event::StartRefused { cause, .. } = &mut record.event {
            *cause = activity::Cause::Other;
        }
        self.activity(record);
        self.end_run(meta, "start_failed");
        self.release_lease(&meta.key);
        if !reached {
            self.with_ledger(|ledger| {
                ledger.note_fault(&meta.key, now_secs());
                true
            });
        }
        if reached {
            // A failed restart may still carry `in-review` from the checks/review wait (#2415);
            // move it back to `in-progress` first so `Requeue` returns it to the queue.
            self.flag_meta(meta, Flag::InProgress).await;
        }
        self.flag_meta(meta, Flag::Requeue).await;
        // The issue's own worktree is gone (#1491): other issues start there as before, so the
        // machine is not paused and nobody is told; the issue's next start cuts a new one.
        // A start confirmation that comes from the repository's own settings stops only its
        // workers: the repository waits on this machine, the machine keeps starting the others.
        if fault::cause_of(error) == Some(fault::CAUSE_START_CONFIRMATION) {
            self.start_fault(host, kind, error, meta.agent, &meta.repo);
            return;
        }
        if fault::issue_level(error) {
            tracing::info!(
                event = "dispatch.issue_fault",
                issue = %meta.key,
                host = %host,
                error = %error,
                "the issue's worktree was gone; it goes back into the queue, the machine keeps starting workers"
            );
            return;
        }
        self.pause_machine(host, kind, error, Some((meta.agent, meta.repo.as_str())));
    }

    /// A worker of `meta` on `host` sat silent at a screen it cannot pass alone (its sign-in, a
    /// start confirmation; `fault::blocked_start`) and was stopped: the issue goes back into the
    /// queue for another machine or agent, never `stalled`, and the machine is paused with the
    /// reason. A sign-in on this machine also marks that agent's login as gone here, so no other
    /// worker of it starts until it is signed in again.
    pub(super) async fn start_blocked(
        &self,
        meta: &Meta,
        host: &str,
        cause: gitoodo_core::stall::StallCause,
        kind: FaultKind,
        reason: &str,
    ) {
        tracing::warn!(
            event = "dispatch.start_blocked",
            issue = %meta.key,
            host = %host,
            cause = cause.as_str(),
            "the worker sat at a screen it cannot pass alone; it was stopped and the issue goes back into the queue"
        );
        if host == LOCAL && cause == gitoodo_core::stall::StallCause::LoginPrompt {
            match meta.agent {
                AgentKind::ClaudeCode => self.hub.note_claude_login(true),
                AgentKind::Codex => self.hub.codex_signed_out(),
                AgentKind::Antigravity => self.hub.antigravity_signed_out(),
                AgentKind::Gemini | AgentKind::OpenCode | AgentKind::Pi | AgentKind::Acp => {}
            }
        }
        // On a worker machine, this computer's sign-in may stand in (#1045): the worker starts
        // once more in place when the machine takes it.
        if host != LOCAL
            && cause == gitoodo_core::stall::StallCause::LoginPrompt
            && self.retry_after_sign_in(meta, host).await
        {
            return;
        }
        // Not signed in there after all: that agent's workers go to other machines for a while
        // (#2269, `Fleet::refuse_agent`); the others still start there.
        if host != LOCAL && cause == gitoodo_core::stall::StallCause::LoginPrompt {
            self.fleet.refuse_agent(host, meta.agent, now_secs());
        }
        self.machine_fault(meta, host, kind, reason, false).await;
    }

    /// A start of `agent` for `repo` failed on `host` with `reason`, for a worker or a resolver
    /// run alike: a start confirmation holds only the repository there ([`Self::hold_repo`]),
    /// anything else pauses the machine.
    pub(super) fn start_fault(
        &self,
        host: &str,
        kind: FaultKind,
        reason: &str,
        agent: AgentKind,
        repo: &str,
    ) {
        if fault::cause_of(reason) == Some(fault::CAUSE_START_CONFIRMATION) {
            self.hold_repo(host, kind, reason, repo);
        } else {
            self.pause_machine(host, kind, reason, Some((agent, repo)));
        }
    }

    /// Pauses `host` for new starts after a failed one, or lengthens its back-off when the retry
    /// failed. Alerts once per pause.
    pub(super) fn pause_machine(
        &self,
        host: &str,
        kind: FaultKind,
        reason: &str,
        context: Option<(AgentKind, &str)>,
    ) {
        let now = now_secs();
        let name = self.machine_name(host);
        // A worker machine that does not answer is retried by itself and its status in the
        // settings says offline; nobody can do anything about it from here right now, so it
        // raises no notification (work goes to the other machines meanwhile). An outdated worker
        // machine is updated by itself (#1181): its notice comes only when that update needs the
        // user.
        let quiet = host != LOCAL
            && (kind == FaultKind::Unreachable
                || (kind == FaultKind::Outdated && self.hub.updates_handle(host)));
        let (noted, fault, notice) = {
            let mut faults = self
                .hub
                .faults
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let noted = faults.record(host, &name, kind, reason, now);
            if let Some((agent, repo)) = context {
                faults.note_context(host, Some(agent), Some(repo));
            }
            // Only a pause that lasts is told (#1491): the retries after one and two minutes
            // usually end it, and then nobody needed to hear about it.
            let notice = !quiet && faults.notice_due(host, now);
            (noted, faults.get(host).cloned(), notice)
        };
        let Some(fault) = fault else {
            return;
        };
        let retry_in = fault.retry_at.saturating_sub(now);
        match noted {
            Noted::Paused => {
                tracing::warn!(
                    event = "dispatch.machine_paused",
                    host = %host,
                    kind = kind.as_str(),
                    retry_in_secs = retry_in,
                    reason = %reason,
                    "no new worker starts on this machine until a retry succeeds"
                );
            }
            Noted::StillPaused => {
                tracing::warn!(
                    event = "dispatch.machine_retry_failed",
                    host = %host,
                    kind = kind.as_str(),
                    failures = fault.failures,
                    retry_in_secs = retry_in,
                    "the retry on this machine failed; waiting longer"
                );
            }
        }
        if notice {
            alerts::emit_machine_fault(
                &self.state_dir,
                MachineTarget {
                    host: name,
                    local: host == LOCAL,
                    kind,
                    update: None,
                },
                reason,
                fault.repo.as_deref(),
            );
        }
    }

    /// The machines on which workers of `repo` (`owner/name`) are held back right now.
    pub(super) fn repo_held_on(&self, repo: &str) -> Vec<String> {
        self.hub
            .faults
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .repo_held_on(repo, now_secs())
    }

    /// Holds `repo` back on `host` after its worker sat at a start confirmation there, with the
    /// back-off of a paused machine; the machine itself takes other workers.
    /// Told once, when it came back [`fault::NOTICED_FAILURES`] times in a row (#1703).
    fn hold_repo(&self, host: &str, kind: FaultKind, reason: &str, repo: &str) {
        let now = now_secs();
        let hold = {
            let mut faults = self
                .hub
                .faults
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            faults.forget_repo_holds(now);
            faults.hold_repo(host, repo, now)
        };
        tracing::warn!(
            event = "dispatch.repo_held",
            host = %host,
            repo = %repo,
            failures = hold.failures,
            retry_in_secs = hold.retry_at.saturating_sub(now),
            "the repository's worker sat at a start confirmation on this machine; its workers wait there, the machine keeps starting the others"
        );
        if hold.failures == fault::NOTICED_FAILURES {
            alerts::emit_machine_fault(
                &self.state_dir,
                MachineTarget {
                    host: self.machine_name(host),
                    local: host == LOCAL,
                    kind,
                    update: None,
                },
                reason,
                Some(repo),
            );
        }
    }

    /// A worker started on `host` (`key` its issue): the machine's pause ends, and a machine
    /// that recovered triggers the recovery of issues stalled by its faults. The issue's run
    /// reached the agent, so its earlier machine faults leave the ledger.
    pub(super) fn machine_ok(&self, host: &str, key: &str) {
        let resumed = self
            .hub
            .faults
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .resume(host);
        if let Some(fault) = resumed {
            tracing::info!(
                event = "dispatch.machine_resumed",
                host = %host,
                kind = fault.kind.as_str(),
                failures = fault.failures,
                paused_secs = now_secs().saturating_sub(fault.since),
                "a worker started again on this machine"
            );
            self.hub.recovery.store(true, Ordering::Relaxed);
            self.hub.notify_pause_lifted();
            self.fleet.wake_host(host);
        }
        if !key.is_empty() {
            self.with_ledger(|ledger| ledger.reached(key));
        }
    }

    /// Loads the ledger, lets `change` work on it and saves it when `change` says it changed.
    pub(super) fn with_ledger(&self, change: impl FnOnce(&mut Ledger) -> bool) {
        let _guard = self
            .hub
            .ledger_lock
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let mut ledger = Ledger::load(&self.state_dir);
        if change(&mut ledger)
            && let Err(err) = ledger.save(&self.state_dir)
        {
            tracing::error!(event = "dispatch.fault_ledger_unwritable", error = %err, "start-fault file not writable");
        }
    }

    /// Puts issues back into the queue that are `stalled` only because of machine faults (#982),
    /// at the start and after a machine recovered, at most [`RECOVER_BATCH`] per round after
    /// that round's dispatch (#988). The first time, the ledger is filled from the dispatcher's
    /// run log, for issues an older version stalled that way. Waits for a read model and the
    /// classifier; goes on in the next round until all got through.
    pub(super) async fn recover_stalled(&self) {
        if !self.hub.recovery.load(Ordering::Relaxed) || !self.recovered.load(Ordering::Relaxed) {
            return;
        }
        let Ok(model) = service_rpc::read_model_now().await else {
            return;
        };
        if model.polled_at.is_none() {
            return;
        }
        let mut ledger = {
            let _guard = self
                .hub
                .ledger_lock
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            Ledger::load(&self.state_dir)
        };
        let seeding = !ledger.seeded;
        if seeding {
            let lines = tokio::task::spawn_blocking(seed_lines)
                .await
                .unwrap_or_default();
            let before = ledger.issues.len();
            ledger.seed(&lines);
            tracing::info!(
                event = "dispatch.fault_ledger_seeded",
                issues = ledger.issues.len().saturating_sub(before),
                "issues whose starts failed only on their machine, read from the run log"
            );
        }
        let stalled: Vec<String> = model
            .repos
            .iter()
            .filter(|r| r.state.writes())
            .flat_map(|r| {
                r.issues
                    .iter()
                    .filter(|i| i.readiness == Readiness::Stalled)
                    .map(|i| issue_key(&r.account_id, &r.full_name, i.number))
            })
            .collect();
        let recoverable = ledger.recoverable(stalled.iter().map(String::as_str));
        // A small batch per round (#988): hundreds of label writes would hold up the push round
        // for minutes; the rest follows in the next rounds, between dispatches.
        let mut done = recoverable.len() <= RECOVER_BATCH;
        let mut handled = Vec::new();
        for key in recoverable.into_iter().take(RECOVER_BATCH) {
            let Some((account_id, repo, issue)) = parse_issue_key(&key) else {
                continue;
            };
            let request = Request::Flag {
                account_id,
                repo,
                issue,
                flag: Flag::Restore,
            };
            match self.classifier(&request).await {
                Some(Reply::Flagged) => {
                    tracing::info!(event = "dispatch.stalled_recovered", issue = %key, "stalled by machine faults only; back in the queue");
                }
                Some(other) => {
                    tracing::warn!(event = "dispatch.stalled_recovery_refused", issue = %key, reply = ?other, "stalled issue not put back");
                }
                None => {
                    tracing::warn!(event = "dispatch.stalled_recovery_refused", issue = %key, "stalled issue not put back: classifier unreachable");
                    done = false;
                    break;
                }
            }
            handled.push(key);
        }
        // Faults noted meanwhile stay: only the seed and the handled issues change the file.
        self.with_ledger(|current| {
            if seeding {
                for (key, entry) in &ledger.issues {
                    current.issues.entry(key.clone()).or_insert(*entry);
                }
                current.seeded = true;
            }
            for key in &handled {
                current.issues.remove(key);
            }
            current.prune(now_secs());
            true
        });
        if done {
            self.hub.recovery.store(false, Ordering::Relaxed);
        }
    }

    /// Puts stalled issues back into the queue whose cause no longer holds
    /// ([`gitoodo_core::stall::resolved`]): a start dialog an update fixed since, or a refused
    /// lease this dispatcher no longer holds. At most [`RECOVER_BATCH`] per look, one look per
    /// [`super::ORPHAN_LOOK_SECS`]; the rest follows in the next looks.
    pub(super) async fn restore_resolved(&self) {
        if !self.recovered.load(Ordering::Relaxed) {
            return;
        }
        let now = now_secs();
        {
            let mut sweep = self.orphans.lock().unwrap_or_else(PoisonError::into_inner);
            let at = u64::try_from(now).unwrap_or_default();
            if at.saturating_sub(sweep.resolved_last) < super::ORPHAN_LOOK_SECS {
                return;
            }
            sweep.resolved_last = at;
        }
        let Ok(model) = service_rpc::read_model_now().await else {
            return;
        };
        if model.polled_at.is_none() {
            return;
        }
        let held = self.held_leases(now);
        let keys = resolved_stalls(&model.repos, |key| {
            held.contains(key) || self.has_active_work(key)
        });
        for key in keys.into_iter().take(RECOVER_BATCH) {
            let Some((account_id, repo, issue)) = parse_issue_key(&key) else {
                continue;
            };
            let request = Request::Flag {
                account_id,
                repo,
                issue,
                flag: Flag::Resolved,
            };
            match self.classifier(&request).await {
                Some(Reply::Flagged) => {
                    tracing::info!(event = "dispatch.stall_resolved", issue = %key, "the cause of the stall no longer holds; back in the queue");
                }
                Some(other) => {
                    tracing::warn!(event = "dispatch.stall_resolve_refused", issue = %key, reply = ?other, "stalled issue not put back");
                }
                None => {
                    tracing::warn!(event = "dispatch.stall_resolve_refused", issue = %key, "stalled issue not put back: classifier unreachable");
                    break;
                }
            }
        }
    }

    /// The service's start check (#982): reads the login shell's `PATH`, then looks for the
    /// worker program of the orchestrator's agent independent of the service's own `PATH`, and
    /// logs where it was found. A missing agent is logged, and while a repository has Autopilot
    /// on this machine is paused with an alert.
    pub(super) async fn check_agent(&self, config: &Config) {
        let login = tokio::task::spawn_blocking(detect::refresh_login_dirs)
            .await
            .unwrap_or_default();
        let kind = self.ai_settings().agents.orchestrator;
        let found = match kind {
            AgentKind::ClaudeCode => {
                let over = std::env::var("GITOODO_WORKER_PROGRAM").ok();
                let program = config.dispatch.claude_program(over.as_deref());
                detect::locate_worker(&program).map(|l| (l.path, l.source.as_str()))
            }
            other => {
                match agent_worker::resolve_with(other, config.dispatch.configured_program(other)) {
                    agent_worker::WorkerLaunch::Ready { program } => {
                        Ok((program, detect::Source::Path.as_str()))
                    }
                    agent_worker::WorkerLaunch::Skip { reason } => Err(reason),
                }
            }
        };
        match found {
            Ok((path, source)) => {
                tracing::info!(
                    event = "dispatch.agent_found",
                    agent = kind.program(),
                    path = %path.display(),
                    source,
                    login_dirs = login.len(),
                    "coding agent found"
                );
            }
            Err(reason) => {
                tracing::warn!(
                    event = "dispatch.agent_missing",
                    agent = kind.program(),
                    reason = %reason,
                    login_dirs = login.len(),
                    "coding agent not found on this machine"
                );
                if config.repos.iter().any(|r| r.state.dispatches()) {
                    self.pause_machine(LOCAL, FaultKind::of(&reason), &reason, None);
                }
            }
        }
    }
}

/// The dispatcher's run lines the ledger is seeded from: `run.end` and the `worker.run` step.
fn seed_lines() -> Vec<timeline::Line> {
    let Ok(dir) = gitoodo_core::paths::log_dir() else {
        return Vec::new();
    };
    timeline::read_files(&timeline::log_files(&dir), |line| {
        line.proc == "dispatcher"
            && (line.event == RUN_END
                || (line.event == SPAN_START && line.span.as_deref() == Some("worker.run")))
    })
}

#[cfg(test)]
mod resolved_tests {
    use super::resolved_stalls;
    use gitoodo_core::orchestration::read_model::RepoModel;
    use gitoodo_core::stall::{START_DIALOGS_FIXED, Stall, StallCause};

    fn issue(number: u64, readiness: &str, stall: Option<Stall>) -> serde_json::Value {
        serde_json::json!({
            "number": number,
            "title": format!("Issue {number}"),
            "html_url": "",
            "labels": [readiness],
            "readiness": readiness,
            "dependencies": [],
            "cycle": false,
            "score": 0,
            "stall": stall,
        })
    }

    fn repo(state: &str, issues: Vec<serde_json::Value>) -> RepoModel {
        serde_json::from_value(serde_json::json!({
            "account_id": "acc",
            "full_name": "o/r",
            "state": state,
            "issues": issues,
        }))
        .unwrap()
    }

    #[test]
    fn only_stalls_whose_cause_no_longer_holds_go_back() {
        let before = START_DIALOGS_FIXED - 3600;
        let after = START_DIALOGS_FIXED + 3600;
        let stall = |cause, at| Some(Stall::new(cause, None, at));
        let issues = vec![
            // A start dialog from before the fix: back.
            issue(1, "stalled", stall(StallCause::TrustPrompt, before)),
            // One recorded since: it stalled for another reason, stays.
            issue(2, "stalled", stall(StallCause::LoginPrompt, after)),
            // A refused lease that is released: back; one still held: stays.
            issue(3, "stalled", stall(StallCause::LeaseRefused, after)),
            issue(4, "stalled", stall(StallCause::LeaseRefused, after)),
            // Causes that repeat or need a person, and a stall without a known cause.
            issue(5, "stalled", stall(StallCause::Conflict, before)),
            issue(6, "stalled", None),
            // No longer stalled.
            issue(7, "ready", stall(StallCause::TrustPrompt, before)),
        ];
        let held = |key: &str| key.ends_with("#4");
        let repos = [repo("active", issues.clone())];
        assert_eq!(resolved_stalls(&repos, held), ["acc/o/r#1", "acc/o/r#3"]);
        // A read-only repository is never written.
        let repos = [repo("observed", issues)];
        assert!(resolved_stalls(&repos, held).is_empty());
    }
}
