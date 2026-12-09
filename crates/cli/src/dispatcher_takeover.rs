//! Taking workers over after an update (#965). A dispatcher that starts finds the run files its
//! predecessor left (`gitoodo_core::orchestration::dispatch::handover`), asks each worker's host
//! how it is and takes the worker over before anything else touches the leases: it re-attaches
//! to a running worker (and to one that ended meanwhile, whose end then goes the usual way),
//! resumes the agent's session in the kept worktree when the host is gone, starts afresh there
//! when there is no session, and drops a run whose issue another worker holds now (ending its
//! host, so nothing runs twice) or whose worktree is gone (the issue goes back into the queue).

use super::{Dispatcher, LOCAL, Meta, now_secs};
use crate::pty_host::{HostRef, PtyWorker, SpawnSpec};
use crate::worker_broker::{Launch, Scope};
use gitoodo_core::agent::AgentKind;
use gitoodo_core::agent::cleanup::Homes;
use gitoodo_core::agent::resume;
use gitoodo_core::forge_language::Locale;
use gitoodo_core::orchestration::config::Config;
use gitoodo_core::orchestration::dispatch::fault::FaultKind;
use gitoodo_core::orchestration::dispatch::handover::{self, Decision, Probe, RunRecord};
use gitoodo_core::orchestration::dispatch::lease::WorktreeLease;
use std::path::Path;

/// What one run file came to, for the start's summary line.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) struct Taken {
    pub reattached: u32,
    pub resumed: u32,
    pub fresh: u32,
    pub dropped: u32,
}

/// How the host of `record` is.
async fn probe(runs_dir: &Path, record: &RunRecord) -> Probe {
    if let Some(info) = crate::worker_host::info(&record.socket).await {
        return info.exit().map_or(Probe::Running, Probe::Exited);
    }
    handover::read_exit(runs_dir, &record.host_id).map_or(Probe::Gone, Probe::Exited)
}

/// The agent session of `record` that can be resumed: Claude Code's preset one when its
/// transcript exists, Codex's newest session log in the worktree, Antigravity's last
/// conversation there.
fn resumable(homes: &Homes, record: &RunRecord) -> Option<String> {
    match record.agent {
        AgentKind::Codex => {
            let home = homes.codex.as_deref()?;
            resume::codex_session(home, &record.worktree, record.started_at)
        }
        AgentKind::Antigravity => {
            let home = homes.antigravity.as_deref()?;
            resume::antigravity_session(home, &record.worktree, record.started_at)
        }
        AgentKind::ClaudeCode
        | AgentKind::Gemini
        | AgentKind::OpenCode
        | AgentKind::Pi
        | AgentKind::Acp => {
            let home = homes.claude.as_deref()?;
            let id = record.session.as_deref()?;
            resume::claude_transcript(home, &record.worktree, id).map(|_| id.to_owned())
        }
    }
}

/// The quiet line below the last screen of a run whose host was lost (#1566), in the app's
/// language: its agent session resumed, or (no session to resume) the run started afresh in
/// its worktree.
pub(super) const fn host_loss_note(locale: Locale, resumed: bool) -> &'static str {
    match (locale, resumed) {
        (Locale::En, true) => "Session resumed",
        (Locale::En, false) => "Started again",
        (Locale::De, true) => "Sitzung fortgesetzt",
        (Locale::De, false) => "Neu gestartet",
        (Locale::Es, true) => "Sesión reanudada",
        (Locale::Es, false) => "Iniciada de nuevo",
        (Locale::Ar, true) => "استُؤنفت الجلسة",
        (Locale::Ar, false) => "بدأت من جديد",
        (Locale::Hi, true) => "सत्र फिर से शुरू हुआ",
        (Locale::Hi, false) => "नए सिरे से शुरू हुआ",
        (Locale::ZhHans, true) => "会话已恢复",
        (Locale::ZhHans, false) => "已重新开始",
    }
}

fn meta_of(record: &RunRecord) -> Meta {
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

impl Dispatcher {
    /// The start command of `record` with its environment built afresh, as for any start (the
    /// run file keeps none, so no secret ever reaches it).
    fn spec_of(&self, config: &Config, record: &RunRecord) -> SpawnSpec {
        let meta = meta_of(record);
        let mut env = self.env_on(config, &meta, &record.program, LOCAL);
        if let Some(choice) = &record.model_choice {
            choice.write_env(&mut env);
        }
        if record
            .key
            .starts_with(gitoodo_core::automations::prompt::SESSION_PREFIX)
        {
            env.extend(self.session_git_env(config));
        }
        SpawnSpec {
            program: record.program.clone(),
            args: record.args.clone(),
            cwd: record.cwd.clone(),
            env,
            clean_env: record.clean_env,
            agent: None,
            transcript: None,
        }
    }

    /// Starts workers under detached hosts from now on and takes over the previous dispatcher's
    /// workers (#965).
    pub(super) async fn take_over_workers(&self, config: &Config) -> Taken {
        if let Ok(exe) = std::env::current_exe() {
            self.hub.set_hosting(crate::pty_host::Hosting {
                exe: Some(exe),
                runs_dir: handover::runs_dir(&self.state_dir),
                supervisor: None,
            });
        }
        self.adopt_runs(config, &Homes::from_env()).await
    }

    /// Takes over the workers of the previous dispatcher (#965). Call after the instance locks
    /// and the control socket are held and before [`Self::release_dead_leases`].
    pub(super) async fn adopt_runs(&self, config: &Config, homes: &Homes) -> Taken {
        let mut taken = Taken::default();
        let Some(runs_dir) = self.hub.runs_dir() else {
            return taken;
        };
        let (records, broken) = RunRecord::load_all(&runs_dir);
        for id in broken {
            tracing::warn!(event = "dispatch.run_file_unreadable", host_id = %id, "unreadable run file removed");
            RunRecord::remove(&runs_dir, &id);
        }
        for record in records {
            match self.adopt_one(config, homes, &runs_dir, &record).await {
                Some(Decision::Reattach) => taken.reattached += 1,
                Some(Decision::Resume { .. }) => taken.resumed += 1,
                Some(Decision::Fresh) => taken.fresh += 1,
                Some(Decision::Drop(_)) => taken.dropped += 1,
                None => {}
            }
        }
        if taken != Taken::default() {
            tracing::info!(
                event = "dispatch.handover",
                reattached = taken.reattached,
                resumed = taken.resumed,
                fresh = taken.fresh,
                dropped = taken.dropped,
                "workers of the previous dispatcher taken over"
            );
        }
        taken
    }

    /// One run file; `None` when it was left alone (the lease file cannot be read).
    async fn adopt_one(
        &self,
        config: &Config,
        homes: &Homes,
        runs_dir: &Path,
        record: &RunRecord,
    ) -> Option<Decision> {
        let key = record.key.as_str();
        let found = probe(runs_dir, record).await;
        if !self.care_adoptable(config, key).await {
            tracing::info!(
                event = "dispatch.handover_care_ended",
                issue = %key,
                host_id = %record.host_id,
                "care order ended before restart; previous worker dropped"
            );
            if found == Probe::Running {
                crate::worker_host::kill(record.socket.clone()).await;
            }
            RunRecord::remove(runs_dir, &record.host_id);
            self.release_lease(key);
            return Some(Decision::Drop(handover::DropReason::Held));
        }
        let now = now_secs();
        let grace = config.dispatch.lease_grace_seconds;
        let may_own =
            self.with_leases(|store| store.may_take_over(key, &record.worker, now, grace))?;
        let session = if found == Probe::Gone {
            resumable(homes, record)
        } else {
            None
        };
        let decision = handover::decide(
            found,
            may_own,
            key.starts_with(gitoodo_core::automations::prompt::SESSION_PREFIX),
            record.worktree.is_dir(),
            session.as_deref(),
        );
        if let Decision::Drop(reason) = decision {
            tracing::info!(event = "dispatch.handover_dropped", issue = %key, host_id = %record.host_id, reason = reason.as_str(), "worker of the previous dispatcher not taken over");
            if found == Probe::Running {
                crate::worker_host::kill(record.socket.clone()).await;
            }
            RunRecord::remove(runs_dir, &record.host_id);
            return Some(decision);
        }
        let lease = WorktreeLease {
            work: key.to_owned(),
            host: LOCAL.to_owned(),
            worker: record.worker.clone(),
            branch: record.branch.clone(),
            worktree: record.worktree.display().to_string(),
            acquired_at: 0,
            renewed_at: 0,
            expires_at: 0,
            run_id: record.run_id.clone(),
            owner: Some(self.owner.clone()),
        };
        let ttl = u64::from(config.lease_seconds);
        let owned = self.with_leases(|store| store.take_over(lease, now, ttl, grace))?;
        if owned.is_err() {
            // Taken between the look and now: the other worker owns the issue.
            if found == Probe::Running {
                crate::worker_host::kill(record.socket.clone()).await;
            }
            RunRecord::remove(runs_dir, &record.host_id);
            return Some(Decision::Drop(handover::DropReason::Held));
        }
        let meta = meta_of(record);
        let run = meta.run();
        match &decision {
            Decision::Reattach => {
                if let Err(e) = self.reattach(config, record, found) {
                    // The host went away between the look and the attach: resume instead.
                    tracing::warn!(event = "dispatch.reattach_failed", issue = %key, error = %e, "cannot re-attach to the worker; resuming it");
                    RunRecord::remove(runs_dir, &record.host_id);
                    let session = resumable(homes, record);
                    return Some(
                        self.restart_in_worktree(config, record, session.as_deref())
                            .await,
                    );
                }
                self.runs.open("worker.run", &run);
                tracing::info!(event = "dispatch.worker_reattached", issue = %key, run_id = %record.run_id, ended = matches!(found, Probe::Exited(_)), "worker of the previous dispatcher re-attached");
                Some(decision)
            }
            Decision::Resume { session } => {
                RunRecord::remove(runs_dir, &record.host_id);
                Some(
                    self.restart_in_worktree(config, record, Some(session))
                        .await,
                )
            }
            Decision::Fresh | Decision::Drop(_) => {
                RunRecord::remove(runs_dir, &record.host_id);
                Some(self.restart_in_worktree(config, record, None).await)
            }
        }
    }

    /// Supervises the recorded worker again: attached to its host, or (ended with its host
    /// gone) as an ended worker whose end is handled at the first check.
    fn reattach(&self, config: &Config, record: &RunRecord, found: Probe) -> Result<(), String> {
        let host = HostRef {
            id: record.host_id.clone(),
            socket: record.socket.clone(),
            pid: record.host_pid,
        };
        let worker = match found {
            Probe::Exited(code) if crate::worker_host::connect_now(&record.socket).is_err() => {
                PtyWorker::ended(code, host)
            }
            _ => PtyWorker::attach_host(host, record.agent_pid, record.agent == AgentKind::Gemini)?,
        };
        if record.disk_paused {
            // Its processes are still stopped: the first disk reading resumes them, or keeps
            // them paused while the disk is still full (#970).
            worker.assume_frozen();
        }
        let scope = Scope::adopted(record.capability_digest.clone(), &record.worktree)?;
        // An update replaced the program its host runs (a host started before the hosts ran
        // from their own copy, `host_program`): the worker has no local network any more.
        let cut_off = matches!(found, Probe::Running)
            && record
                .host_pid
                .is_some_and(gitoodo_core::host_program::replaced);
        if cut_off {
            tracing::warn!(event = "dispatch.worker_cut_off", issue = %record.key, host_id = %record.host_id, "an update replaced the program of the worker's host; it starts again at a safe point");
        }
        let launch = Launch {
            scope,
            worker: std::sync::Arc::new(worker),
            session: record.session.clone(),
        };
        self.hub.adopt(
            meta_of(record),
            self.spec_of(config, record),
            record.restarts,
            launch,
            record.started_at,
            super::Carried {
                nudged: record.nudged,
                turn_ended: record.turn_ended,
                limited: record.limited,
                typed_at: record.typed_at,
                cut_off,
            },
        );
        Ok(())
    }

    /// Starts the recorded worker again in its kept worktree: resuming `session`, else with its
    /// original brief.
    async fn restart_in_worktree(
        &self,
        config: &Config,
        record: &RunRecord,
        session: Option<&str>,
    ) -> Decision {
        let mut spec = self.spec_of(config, record);
        let resumed = session.and_then(|id| {
            resume::resume_args(record.agent, &record.program, &record.args, id)
                .map(|args| (id.to_owned(), args))
        });
        let decision = match resumed {
            Some((id, args)) => {
                spec.args = args;
                Decision::Resume { session: id }
            }
            None => Decision::Fresh,
        };
        let meta = meta_of(record);
        let run = meta.run();
        // Started anew, it is a new start: outside the release focus it waits among the
        // deferred restarts (`focus_hold`), with its session kept in the arguments.
        if self.restart_outside_focus(&meta) {
            self.hold_for_focus(meta, spec, record.restarts);
            return decision;
        }
        // A run started anew takes its slot through the gate (#1531); with none free (a lowered
        // limit) it waits among the deferred restarts for the next free one.
        let Some(_slot) = self.reserve_worker(
            &meta.key,
            meta.agent,
            config.dispatch.max_workers,
            Some(config),
        ) else {
            tracing::info!(event = "dispatch.capacity_wait", issue = %meta.key, reason = "global_limit", "restart waits for a host");
            self.deferred
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push((meta, spec, record.restarts));
            return decision;
        };
        let note = host_loss_note(
            config.forge_writing.app,
            matches!(decision, Decision::Resume { .. }),
        );
        match self
            .hub
            .start_after_host_loss(meta.clone(), spec, record.restarts, note)
        {
            Ok(()) => {
                self.runs.open("worker.run", &run);
                tracing::info!(
                    event = "dispatch.worker_resumed",
                    issue = %meta.key,
                    run_id = %meta.run_id,
                    session = matches!(decision, Decision::Resume { .. }),
                    "worker started again in its kept worktree"
                );
            }
            Err(e) => {
                tracing::error!(event = "dispatch.resume_failed", issue = %meta.key, error = %e, "cannot start the worker again");
                self.machine_fault(&meta, LOCAL, FaultKind::of(&e), &e, false)
                    .await;
            }
        }
        decision
    }
}
