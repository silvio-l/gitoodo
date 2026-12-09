//! Narrow, generation-scoped credential handoff for local managed workers.

use crate::dispatcher::{Hub, Meta};
use crate::pty_host::{Hosting, PtyWorker, SpawnSpec};
use gitoodo_core::agent::resume;
use gitoodo_core::dispatcher_rpc::{Reply, Request, WorkerAction, WorkerCapability};
use gitoodo_core::orchestration::dispatch::handover;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::sync::{Mutex, watch};

pub const CAPABILITY_ENV: &str = "GITOODO_WORKER_CAPABILITY";
/// How long a worker's request waits for a dispatcher that is being updated (#965).
const RECONNECT_WAIT: std::time::Duration = std::time::Duration::from_secs(180);
const MAX_TEXT: usize = 48 * 1024;

/// The capability of one worker process: its requests are recognised by the capability's hash
/// (`handover::capability_digest`), so a dispatcher that took the worker over after an update
/// (#965) recognises them too without the capability ever touching the disk.
pub struct Scope {
    digest: String,
    /// The capability itself, only for the tests that act as the worker.
    #[cfg_attr(
        not(all(test, unix)),
        expect(dead_code, reason = "read by the tests that act as the worker (unix)")
    )]
    capability: Option<WorkerCapability>,
    cwd: PathBuf,
    revoked: watch::Sender<bool>,
    serial: Mutex<()>,
}

/// One started worker process and what a run file records of it.
pub struct Launch {
    pub scope: Arc<Scope>,
    pub worker: Arc<PtyWorker>,
    /// The agent session preset at the start (Claude Code), for a later resume.
    pub session: Option<String>,
}

impl Scope {
    /// Starts the worker of `meta` with a new capability; under a detached host when `hosting`
    /// is set (#965), else as this process's child.
    pub fn spawn(
        meta: &Meta,
        spec: &SpawnSpec,
        hosting: Option<&Hosting>,
    ) -> Result<Launch, String> {
        let mut bytes = [0u8; 32];
        getrandom::fill(&mut bytes).map_err(|_| "cannot create worker capability")?;
        let capability = WorkerCapability(gitoodo_core::dispatcher_rpc::encode_hex(&bytes));
        let cwd = meta
            .worktree
            .canonicalize()
            .map_err(|_| "worker worktree is unavailable")?;
        if spec.cwd.canonicalize().ok().as_ref() != Some(&cwd) {
            return Err("worker worktree does not match its assignment".into());
        }
        let mut child = spec.clone();
        child.clean_env = true;
        child.env.retain(|(key, _)| key != CAPABILITY_ENV);
        guard(&mut child.env);
        child
            .env
            .push((CAPABILITY_ENV.into(), capability.0.clone()));
        // A known session id for each start of Claude Code, so a later dispatcher can resume it.
        let mut session = resume::session_in(&child.args);
        if let Some(id) = resume::new_session_id()
            && let Some(args) = resume::with_session(&child.program, &child.args, &id)
        {
            child.args = args;
            session = Some(id);
        }
        let worker = Arc::new(match hosting {
            Some(hosting) => PtyWorker::spawn_hosted(&child, hosting)?,
            None => PtyWorker::spawn(&child)?,
        });
        let scope = Self::with_digest(handover::capability_digest(&capability.0), cwd);
        let scope = Arc::new(Self {
            capability: Some(capability),
            ..scope
        });
        Ok(Launch {
            scope,
            worker,
            session,
        })
    }

    /// The scope of a worker a previous dispatcher started (#965), known by its capability's
    /// hash.
    pub fn adopted(digest: String, worktree: &Path) -> Result<Arc<Self>, String> {
        let cwd = worktree
            .canonicalize()
            .map_err(|_| "worker worktree is unavailable")?;
        Ok(Arc::new(Self::with_digest(digest, cwd)))
    }

    fn with_digest(digest: String, cwd: PathBuf) -> Self {
        let (revoked, _) = watch::channel(false);
        Self {
            digest,
            capability: None,
            cwd,
            revoked,
            serial: Mutex::new(()),
        }
    }

    /// The hash a run file keeps of the capability.
    pub fn digest(&self) -> &str {
        &self.digest
    }

    pub fn revoke(&self) {
        self.revoked.send_replace(true);
    }

    pub fn accepts(&self, capability: &WorkerCapability, cwd: &Path) -> bool {
        !*self.revoked.borrow() && self.matches(capability, cwd)
    }

    pub fn matches(&self, capability: &WorkerCapability, cwd: &Path) -> bool {
        handover::capability_digest(&capability.0) == self.digest
            && cwd.canonicalize().ok().as_ref() == Some(&self.cwd)
    }

    #[cfg(test)]
    #[cfg_attr(windows, expect(dead_code, reason = "only Unix tests use it"))]
    pub fn test_capability(&self) -> WorkerCapability {
        self.capability
            .clone()
            .unwrap_or_else(|| WorkerCapability(String::new()))
    }
}

pub fn managed() -> bool {
    std::env::var_os(CAPABILITY_ENV).is_some()
}

/// Whether `key` has an active care order in the dispatcher's state directory (#2377).
fn care_order_active(hub: &Hub, key: &str) -> bool {
    hub.state_dir()
        .or_else(|| gitoodo_core::paths::state_dir().ok())
        .is_some_and(|dir| gitoodo_core::care_order::book::Book::load(&dir).is_active(key))
}

async fn deliver_action(
    hub: &Hub,
    meta: &Meta,
    scope: &Scope,
    action: &WorkerAction,
) -> Result<serde_json::Value, String> {
    if meta.work().is_pull() && !care_order_active(hub, &meta.key) {
        scope.revoke();
        return Err(delivery_refused("care order was withdrawn; push refused"));
    }
    let command = match action {
        WorkerAction::Pr {
            title,
            body,
            replace,
            replies,
        } => crate::worker_cmd::WorkerCommand::Pr {
            title: title.clone(),
            body: body.clone(),
            replace: *replace,
            replies: replies.clone(),
        },
        _ => crate::worker_cmd::WorkerCommand::Push,
    };
    // Opening the pull request is the run's `pr.open` step (#749).
    let step = (matches!(action, WorkerAction::Pr { .. }) && !meta.run_id.is_empty()).then(|| {
        gitoodo_core::logging::run::Step::start(
            "pr.open",
            gitoodo_core::logging::run::RunRef::new(&meta.run_id, &meta.key),
        )
    });
    let delivered =
        crate::worker_cmd::deliver(command, &meta.key, &scope.cwd, Some(&meta.branch)).await;
    if delivered.is_ok() && matches!(action, WorkerAction::Pr { .. }) {
        hub.mark_delivered(meta);
    }
    if let Some(step) = step {
        step.result("delivery_failed", &delivered);
    }
    // A refusal explains a run that ends without a pull request (`dispatcher_outcome`), in the
    // words the worker read, never the raw forge error.
    if let Err(e) = &delivered {
        hub.mark_refused(meta, &delivery_refused(e));
    }
    // The full reason is in the log above; the worker reads one it can act on.
    delivered
        .map(|message| serde_json::json!({"message": message}))
        .map_err(|e| delivery_refused(&e))
}

/// Inside a worker (`GITOODO_ISSUE` set) every forge action goes through the dispatcher's broker
/// (a capability) or, on a satellite, through the main host. The keychain token of the account is
/// never read there: a worker whose capability is missing (stripped, or started by hand with
/// only the issue) is refused instead of falling back to it (release-gate review H2).
///
/// # Errors
/// A readable refusal when the process is a worker without a capability on the main host.
pub fn refuse_unmanaged_worker() -> Result<(), String> {
    unmanaged_refusal(
        gitoodo_core::work_key::in_worker_env(),
        managed(),
        std::env::var_os(crate::satellite::SATELLITE_ENV).is_some(),
    )
}

fn unmanaged_refusal(in_worker: bool, managed: bool, satellite: bool) -> Result<(), String> {
    if in_worker && !managed && !satellite {
        return Err(format!(
            "this runs inside a worker ({}/{} is set) without a worker capability; Gitoodo does \
             not use the account's keychain token there. Start the worker through the dispatcher, \
             or push with your own git credentials",
            gitoodo_core::work_key::WORK_ENV,
            crate::ask_cmd::ISSUE_ENV
        ));
    }
    Ok(())
}

pub async fn request(issue: &str, action: WorkerAction) -> Result<serde_json::Value, String> {
    let capability = std::env::var(CAPABILITY_ENV).map_err(|_| "worker capability is missing")?;
    let cwd = std::env::current_dir().map_err(|_| "worker directory is unavailable")?;
    let request = Request::Worker {
        capability: WorkerCapability(capability),
        issue: issue.into(),
        cwd,
        action,
    };
    // While Gitoodo is updated the dispatcher is away for a moment and the next one takes the
    // worker over (#965): a request that finds no dispatcher waits for it instead of failing.
    let deadline = std::time::Instant::now() + RECONNECT_WAIT;
    let reply = loop {
        match crate::control::request(&request).await {
            Err(e)
                if e.starts_with(crate::control::UNREACHABLE)
                    && std::time::Instant::now() < deadline =>
            {
                tokio::time::sleep(std::time::Duration::from_secs(2)).await;
            }
            other => break other?,
        }
    };
    match reply {
        Reply::Worker { result } => Ok(result),
        Reply::Error { message } => Err(message),
        _ => Err("unexpected worker broker reply".into()),
    }
}

fn validate(action: &WorkerAction) -> Result<(), String> {
    let size = match action {
        WorkerAction::Ask { spec } => spec.len(),
        WorkerAction::Pr {
            title,
            body,
            replies,
            ..
        } => {
            if replies
                .as_ref()
                .is_some_and(|r| r.len() > gitoodo_core::review_feedback::MAX_REPLIES_BYTES)
            {
                return Err("worker request is too large".into());
            }
            title.as_ref().map_or(0, String::len) + body.as_ref().map_or(0, String::len)
        }
        WorkerAction::FollowUp {
            title,
            body,
            label,
            size,
            repo,
        } => {
            title.len()
                + body.len()
                + label.as_ref().map_or(0, String::len)
                + size.as_ref().map_or(0, String::len)
                + repo.as_ref().map_or(0, String::len)
        }
        WorkerAction::Split { plan } => {
            return if plan.len() > gitoodo_core::orchestration::split::MAX_PLAN_BYTES {
                Err("worker request is too large".into())
            } else {
                Ok(())
            };
        }
        WorkerAction::Blocked { on, reason } => {
            on.iter().map(String::len).sum::<usize>() + reason.len()
        }
        WorkerAction::Resolved { reason, .. }
        | WorkerAction::Close {
            summary: reason, ..
        } => reason.len(),
        WorkerAction::Needs {
            tools,
            reason,
            data,
            desktops,
            resource,
        } => {
            tools
                .iter()
                .chain(data)
                .chain(desktops)
                .chain(resource.as_ref().map(|r| &r.name))
                .map(String::len)
                .sum::<usize>()
                + reason.len()
        }
        WorkerAction::Input { path } => path.len(),
        WorkerAction::Memory { memory } => memory.size(),
        WorkerAction::TestRun { commit, .. } => commit.len(),
        WorkerAction::Read { refs } => return crate::mcp::validate_read(refs),
        WorkerAction::Context {} | WorkerAction::Push {} => 0,
    };
    if size > MAX_TEXT {
        Err("worker request is too large".into())
    } else {
        Ok(())
    }
}

/// A successful question is parked only after the control handler flushes the reply.
pub async fn answer(
    hub: &Hub,
    capability: &WorkerCapability,
    issue: &str,
    cwd: &Path,
    action: &WorkerAction,
) -> (Reply, bool) {
    let result = async {
        validate(action)?;
        let (meta, scope, worker) = hub.worker_scope(issue, capability, cwd)?;
        let mut revoked = scope.revoked.subscribe();
        let mut exited = worker.watch_exit();
        let work = async {
            let _serial = scope.serial.lock().await;
            hub.worker_scope(issue, capability, cwd)?;
            match action {
                WorkerAction::Read { refs } => crate::mcp::worker_read(&meta.key, refs).await,
                WorkerAction::Context {} => crate::mcp::worker_context(&meta.key).await,
                WorkerAction::Ask { spec } => {
                    if meta.work().is_pull() && !care_order_active(hub, &meta.key) {
                        scope.revoke();
                        return Err(format!("{ASK_REFUSED}care order was withdrawn"));
                    }
                    // The check names what is wrong with the worker's own spec; the worker
                    // needs that reason to fix its question (#951).
                    let block = crate::ask_cmd::render_json(spec).map_err(|reason| {
                        tracing::info!(event = "worker.ask_refused", issue = %meta.key, "question spec refused");
                        format!("{ASK_REFUSED}{reason}")
                    })?;
                    crate::ask_cmd::post_block(&meta.key, &block).await?;
                    scope.revoke();
                    Ok(serde_json::json!({"posted": true}))
                }
                WorkerAction::FollowUp { title, body, label, size, repo } => {
                    let proposal = gitoodo_core::orchestration::follow_up::Proposal {
                        title: title.clone(),
                        body: body.clone(),
                        kind: label.clone(),
                        size: size.clone(),
                    };
                    follow_up(hub, &meta, &proposal, repo.as_deref()).await
                }
                WorkerAction::Split { plan } => {
                    let done = split(hub, &meta, plan).await;
                    if done.is_ok() {
                        // Its end is a split, not a failed attempt; the worker is stopped once
                        // the reply is out (#1012).
                        hub.mark_split(&meta.key);
                        scope.revoke();
                    }
                    done
                }
                WorkerAction::Blocked { on, reason } => {
                    let done = blocked(hub, &meta, on, reason).await;
                    if done.is_ok() {
                        // Its end is a wait for the dependency, not a failed attempt; the worker
                        // is stopped once the reply is out.
                        hub.mark_blocked(&meta.key);
                        scope.revoke();
                    }
                    done
                }
                WorkerAction::Close {
                    summary,
                    already_delivered,
                } => {
                    let done = close(hub, &meta, summary, *already_delivered).await;
                    if done.is_ok() {
                        // Its end is the closed umbrella, not a failed attempt; the worker is
                        // stopped once the reply is out (#1816).
                        hub.mark_closed(&meta.key);
                        scope.revoke();
                    }
                    done
                }
                WorkerAction::Input { path } => input(hub, &meta, &scope.cwd, path).await,
                WorkerAction::Memory { memory } => memory_of_run(&meta, memory).await,
                WorkerAction::TestRun { commit, stop } => {
                    test_run(hub, &meta, &scope.cwd, commit, *stop).await
                }
                WorkerAction::Needs {
                    resource: Some(resource),
                    reason,
                    ..
                } => {
                    // Its end is a wait for a resource someone else holds, not a failed attempt;
                    // the worker is stopped once the reply is out and the issue goes on later.
                    let done = needs_resource(hub, &meta, resource, reason);
                    if done.is_ok() {
                        hub.mark_blocked(&meta.key);
                        scope.revoke();
                    }
                    done
                }
                WorkerAction::Needs { data, .. } if !data.is_empty() => {
                    // A worker here runs where the local files are: it gets them instead of a
                    // hand-back to this very machine.
                    needs_data_here(hub, &meta, &scope.cwd, data).await
                }
                WorkerAction::Needs { desktops, reason, .. } if !desktops.is_empty() => {
                    // A worker here runs on the main machine, which reaches every test desktop:
                    // it is told how instead of a hand-back to this very machine, unless the
                    // desktop does not work now. Then the issue waits for it (no question to
                    // anyone) and starts again by itself once a check there passes.
                    let done = needs_desktop_here(hub, &meta, desktops, reason);
                    if done.is_ok() {
                        hub.mark_blocked(&meta.key);
                        scope.revoke();
                    }
                    done
                }
                WorkerAction::Needs { tools, reason, .. } => {
                    let done = needs(hub, &meta, tools, reason);
                    if done.is_ok() {
                        // Its end is a hand-back to a machine that has the commands, not a
                        // failed attempt; the worker is stopped once the reply is out.
                        hub.mark_blocked(&meta.key);
                        scope.revoke();
                    }
                    done
                }
                WorkerAction::Resolved {
                    reason,
                    requeue,
                    obsolete,
                } => {
                    let done = resolved(hub, &meta, reason, *requeue, obsolete.as_deref());
                    if done.is_ok() {
                        // Its end is the resolver's outcome, not a failed attempt; the worker is
                        // stopped once the reply is out (`docs/orchestrator/resolver.md`).
                        hub.mark_resolved(&meta.key);
                        scope.revoke();
                    }
                    done
                }
                WorkerAction::Push {} | WorkerAction::Pr { .. } => {
                    deliver_action(hub, &meta, &scope, action).await
                }
            }
        };
        tokio::select! {
            biased;
            _ = revoked.changed() => Err("worker scope expired".into()),
            _ = exited.changed() => Err("worker scope expired".into()),
            _ = tokio::time::sleep(std::time::Duration::from_secs(110)) => Err(match action {
                WorkerAction::Push {} | WorkerAction::Pr { .. } => delivery_refused("worker operation timed out"),
                _ => "worker operation timed out".into(),
            }),
            result = work => result,
        }
    }.await;
    match result {
        Ok(result) => (
            Reply::Worker { result },
            matches!(
                action,
                WorkerAction::Ask { .. }
                    | WorkerAction::Split { .. }
                    | WorkerAction::Blocked { .. }
                    | WorkerAction::Close { .. }
                    | WorkerAction::Needs { .. }
                    | WorkerAction::Resolved { .. }
            ),
        ),
        // Adapter/transport errors can contain response bodies. Never send them to the worker.
        Err(message) => (
            Reply::Error {
                message: safe_error(&message),
            },
            false,
        ),
    }
}

/// What a worker reads of a broker error `message` (for tests of the callers).
#[cfg(test)]
#[cfg_attr(windows, expect(dead_code, reason = "only Unix tests use it"))]
pub fn shown_error(message: &str) -> String {
    safe_error(message)
}

fn safe_error(message: &str) -> String {
    match message {
        "worker scope expired" | "worker request is too large" | "worker branch does not match its assignment" => message.into(),
        // Built only from fixed texts and the worker's own input (`follow_up_refused`).
        _ if message.starts_with(FOLLOW_UP_REFUSED) => message.into(),
        // Built only from fixed texts and the worker's own plan (`split_refused`).
        _ if message.starts_with(SPLIT_REFUSED) => message.into(),
        // Built only from fixed texts and the worker's own references (`blocked_refused`).
        _ if message.starts_with(BLOCKED_REFUSED) => message.into(),
        _ if message.starts_with(CLOSE_REFUSED) => message.into(),
        // Built only from fixed texts and the worker's own command names (`needs`).
        _ if message.starts_with(NEEDS_REFUSED) => message.into(),
        // Built only from fixed texts, the worker's own path and this machine's file errors
        // (`input`).
        _ if message.starts_with(INPUT_REFUSED) => message.into(),
        // Built only from fixed texts, the worker's own commit, the machine's and the test
        // account's names (`test_run_cmd`); forge and store errors are logged, never shown.
        _ if message.starts_with(crate::test_run_cmd::REFUSED) => message.into(),
        // Built only from fixed texts and the worker's own spec (`ask_cmd::render_json`).
        _ if message.starts_with(ASK_REFUSED) => message.into(),
        // Built only from fixed texts, the worker's own input and the memory's checks, which
        // name a secret's kind, never its value (`memory::learn::apply`).
        _ if message.starts_with(gitoodo_core::memory::learn::REFUSED) => message.into(),
        // Built only from fixed texts, the worker's branch and git's clipped first line
        // (`worker_cmd::worker_reason`).
        _ if message.starts_with(DELIVERY_REFUSED) => message.into(),
        _ => "worker operation refused or failed; check the assignment, connected account and repository".into(),
    }
}

/// The worker-readable refusal of `action` with `reason`, a fixed text: the forwarded follow-up,
/// split or dependency of a satellite's worker (`satellite::worker_forwarded`) uses it for what
/// the main host refuses before the broker's own checks.
pub(crate) fn refusal_of(action: &WorkerAction) -> impl Fn(&str) -> String + use<> {
    let prefix = match action {
        WorkerAction::Split { .. } => SPLIT_REFUSED,
        WorkerAction::Blocked { .. } => BLOCKED_REFUSED,
        _ => FOLLOW_UP_REFUSED,
    };
    move |reason: &str| format!("{prefix}{reason}")
}

/// The follow-up, split or dependency of the worker of `meta` on a satellite, once the main host
/// authorized it against the lease (`satellite::worker_forwarded`): the same checks, budgets and
/// forge work as for a worker here. Ending the run is the caller's: the satellite ends the worker,
/// the main host's dispatcher the run. `Ok` and `Err` are what the worker reads; an internal
/// error never reaches it ([`safe_error`]).
pub(crate) async fn forwarded(
    hub: &Hub,
    meta: &Meta,
    action: &WorkerAction,
) -> Result<String, String> {
    validate(action).map_err(|e| safe_error(&e))?;
    let done = match action {
        WorkerAction::FollowUp {
            title,
            body,
            label,
            size,
            repo,
        } => {
            let proposal = gitoodo_core::orchestration::follow_up::Proposal {
                title: title.clone(),
                body: body.clone(),
                kind: label.clone(),
                size: size.clone(),
            };
            follow_up(hub, meta, &proposal, repo.as_deref()).await
        }
        WorkerAction::Split { plan } => split(hub, meta, plan).await,
        WorkerAction::Blocked { on, reason } => blocked(hub, meta, on, reason).await,
        _ => Err("worker operation is not forwarded".to_owned()),
    };
    match done {
        Ok(result) => Ok(result
            .get("message")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
            .to_owned()),
        Err(message) => Err(safe_error(&message)),
    }
}

/// A local worker's memory request: the run id limits and bundles the run's proposals (#2236);
/// an automation session has none, so its lease stands in.
async fn memory_of_run(
    meta: &Meta,
    memory: &gitoodo_core::memory::learn::WorkerMemory,
) -> Result<serde_json::Value, String> {
    let run = if meta.run_id.is_empty() {
        &meta.lease_id
    } else {
        &meta.run_id
    };
    memory_for_worker((&meta.account_id, &meta.repo), (&meta.key, run), memory)
        .await
        .map(|message| serde_json::json!({"message": message}))
}

/// `gitoodo worker remember|dispute` of the worker of `issue` (its `run`) in `repo` of `account`
/// (#2073): the
/// memory file in this machine's config folder, which the worker never opens itself. The main
/// host does the same for a worker on a satellite (`satellite::memory_forwarded`).
///
/// # Errors
/// What the worker reads (`memory::learn::REFUSED`).
pub(crate) async fn memory_for_worker(
    (account, repo): (&str, &str),
    (issue, run): (&str, &str),
    memory: &gitoodo_core::memory::learn::WorkerMemory,
) -> Result<String, String> {
    let config_dir = gitoodo_core::paths::config_dir().map_err(|e| e.to_string())?;
    let (account, repo, issue, run, memory) = (
        account.to_owned(),
        repo.to_owned(),
        issue.to_owned(),
        run.to_owned(),
        memory.clone(),
    );
    tokio::task::spawn_blocking(move || {
        let done = gitoodo_core::memory::learn::apply(
            &config_dir,
            (&account, &repo),
            (&issue, &run),
            &memory,
        );
        let op = match memory {
            gitoodo_core::memory::learn::WorkerMemory::Remember { .. } => "remember",
            gitoodo_core::memory::learn::WorkerMemory::Dispute { .. } => "dispute",
            gitoodo_core::memory::learn::WorkerMemory::Knowledge { .. } => "knowledge",
        };
        match &done {
            Ok(_) => tracing::info!(event = "worker.memory", issue = %issue, op, "the worker's memory request was carried out"),
            Err(_) => tracing::info!(event = "worker.memory_refused", issue = %issue, op, "the worker's memory request was refused"),
        }
        done
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Start of every refused `gitoodo worker push|pr` (#1605); [`safe_error`] passes these through.
pub(crate) const DELIVERY_REFUSED: &str = "not delivered: ";

/// A failed delivery as the worker reads it: a reason it can act on
/// ([`crate::worker_cmd::worker_reason`]), never "refused or failed" without one.
pub(crate) fn delivery_refused(message: &str) -> String {
    if message.starts_with(DELIVERY_REFUSED) {
        return message.to_owned();
    }
    format!(
        "{DELIVERY_REFUSED}{}",
        crate::worker_cmd::worker_reason(message)
    )
}

/// Start of a refused question: the reason comes from the check of the worker's own spec.
const ASK_REFUSED: &str = "question not posted: ";

/// Start of every worker-facing follow-up refusal; [`safe_error`] passes these through.
const FOLLOW_UP_REFUSED: &str = "follow-up issue not created: ";

/// A follow-up refusal the worker may read. `reason` must be a fixed text or a
/// [`gitoodo_core::orchestration::follow_up::Refusal`], never a forge or transport error.
pub fn follow_up_refused(reason: &str) -> String {
    format!("{FOLLOW_UP_REFUSED}{reason}")
}

/// Start of every worker-facing refusal of `gitoodo worker blocked`; [`safe_error`] passes these
/// through.
const BLOCKED_REFUSED: &str = "dependency not recorded: ";

/// `gitoodo worker test-run` of a worker here (#2083): only while it holds the issue's lease.
async fn test_run(
    hub: &Hub,
    meta: &Meta,
    cwd: &Path,
    commit: &str,
    stop: bool,
) -> Result<serde_json::Value, String> {
    if !stop && !hub.holds_lease(meta, crate::dispatcher::now_secs()) {
        return Err(format!(
            "{}the issue has no live lease for this worker",
            crate::test_run_cmd::REFUSED
        ));
    }
    crate::test_run_cmd::local(&meta.key, cwd, commit, stop)
        .await
        .map(|message| serde_json::json!({ "message": message }))
}

/// A refusal of `gitoodo worker blocked` the worker may read; never a forge or transport error.
fn blocked_refused(meta: &Meta, refusal: &gitoodo_core::orchestration::blocked::Refusal) -> String {
    tracing::info!(event = "dispatch.blocked_refused", issue = %meta.key, reason = refusal.code(), "dependency not recorded");
    format!("{BLOCKED_REFUSED}{refusal}")
}

/// A worker's `gitoodo worker blocked` against the current `orchestration.json`: the dependency
/// goes into the issue's description with the account's token, which never reaches the worker.
/// Records the resolver's outcome (`gitoodo worker resolved`): only the running resolver run of the
/// issue may ([`gitoodo_core::resolver::report`]). The dispatcher posts the note and puts the issue
/// back into the queue once the run ended.
fn resolved(
    hub: &Hub,
    meta: &Meta,
    reason: &str,
    requeue: bool,
    obsolete: Option<&str>,
) -> Result<serde_json::Value, String> {
    use gitoodo_core::resolver::{Outcome, report};
    let state_dir = hub
        .state_dir()
        .ok_or("the dispatcher's state folder is unknown")?;
    let outcome = Outcome::reported(requeue, obsolete)?;
    let message = recorded_message(obsolete.is_some());
    report(
        &state_dir,
        &meta.key,
        &meta.run_id,
        outcome,
        reason,
        crate::dispatcher::now_secs(),
    )
    .inspect_err(|_| {
        tracing::info!(event = "resolver.outcome_refused", issue = %meta.key, run_id = %meta.run_id, "resolver outcome refused");
    })?;
    tracing::info!(event = "resolver.outcome", issue = %meta.key, run_id = %meta.run_id, requeue, "resolver reported its outcome");
    Ok(serde_json::json!({ "message": message }))
}

/// What `gitoodo worker resolved` tells the resolver once its outcome is recorded.
pub(crate) const fn recorded_message(obsolete: bool) -> &'static str {
    if obsolete {
        "recorded: once this run ended, Gitoodo checks the commit on the base and closes the issue; stop now"
    } else {
        "recorded: Gitoodo puts the issue back into the queue once this run ended; stop now"
    }
}

/// Start of every worker-facing refusal of `gitoodo worker needs`; [`safe_error`] passes these
/// through.
const NEEDS_REFUSED: &str = "issue not handed back: ";

/// Start of every worker-facing refusal of `gitoodo worker input`; [`safe_error`] passes these
/// through.
const INPUT_REFUSED: &str = "input not copied: ";

/// What a worker handed its issue back for (`gitoodo worker needs`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NeedKind {
    /// Commands its machine lacks (`--tool`).
    Tools,
    /// Local files only the main host has (`--data`).
    Data,
    /// Test desktops its machine cannot reach (`--desktop`).
    Desktop,
}

/// What `gitoodo worker needs` tells the worker once its hand-back is recorded.
pub(crate) fn needs_message(kind: NeedKind) -> String {
    match kind {
        NeedKind::Data => "recorded: the issue goes to the main machine, which has the local \
             files, once this run ended. Stop now: open no pull request for this issue."
            .to_owned(),
        NeedKind::Desktop => "recorded: the issue goes to the main machine, which reaches every \
             test desktop of this Gitoodo, once this run ended, and goes on there from your \
             branch (work you did not push with `gitoodo worker push` stays behind). Stop now: \
             open no pull request for this issue and ask nobody to register a desktop."
            .to_owned(),
        NeedKind::Tools => "recorded: the issue goes to a machine that has the command once this \
             run ended. Stop now: open no pull request for this issue."
            .to_owned(),
    }
}

/// What a worker here is told once its hand-back for a desktop that does not work is recorded.
const DESKTOP_DOWN_RECORDED: &str = "recorded: the issue waits until desktop control there works \
     again and then starts by itself; Gitoodo checks and repairs it and guides the person in its \
     app if needed. Stop now: open no pull request for this issue and ask nobody about it.";

/// `gitoodo worker needs --desktop` of a worker here, on the main machine: it reaches every test
/// desktop of this Gitoodo itself, so there is nothing to hand over. Says for each desktop how
/// to reach it or why it cannot be used now (always `Err`, so the worker keeps running).
///
/// A desktop whose Windows session does not work (`gitoodo_core::desktop_session`, recorded by
/// the session check) is the exception: the hand-back is recorded (`Ok`), the run ends and the
/// issue waits until a check there passes, so the worker neither waits nor asks anyone.
fn needs_desktop_here(
    hub: &Hub,
    meta: &Meta,
    desktops: &[String],
    reason: &str,
) -> Result<serde_json::Value, String> {
    let desktops = gitoodo_core::desktop_turn::parse_needed(&desktops.join(","))
        .map_err(|e| format!("{NEEDS_REFUSED}{e}"))?;
    let down: Vec<String> = desktops
        .iter()
        .filter(|name| crate::setup_cmd::desktop_down_here(name))
        .cloned()
        .collect();
    if !down.is_empty()
        && reason.len() <= gitoodo_core::machine_tools::MAX_REASON
        && !hub.is_resolver_run(meta)
        && hub.holds_lease(meta, crate::dispatcher::now_secs())
    {
        tracing::info!(event = "dispatch.needs_desktop_down", issue = %meta.key, desktops = ?down, "a worker here handed its issue back for a test desktop that does not work now; it waits for the desktop");
        hub.note_tool_need(
            &meta.key,
            gitoodo_core::orchestration::dispatch::host::LOCAL_ID,
            gitoodo_core::dispatcher_rpc::ToolNeed {
                tools: Vec::new(),
                reason: reason.to_owned(),
                data: Vec::new(),
                desktops: down,
                resource: None,
            },
        );
        return Ok(serde_json::json!({ "message": DESKTOP_DOWN_RECORDED }));
    }
    let lines: Vec<String> = desktops
        .iter()
        .map(|name| crate::setup_cmd::desktop_status_here(name))
        .collect();
    tracing::info!(event = "dispatch.needs_desktop_here", issue = %meta.key, desktops = ?desktops, "a worker on this computer asked for test desktops it reaches itself");
    Err(format!(
        "{NEEDS_REFUSED}you run on the main machine, which reaches every test desktop of this \
         Gitoodo itself; there is no machine to hand the issue to.\n{}",
        lines.join("\n")
    ))
}

/// `gitoodo worker input` of a worker here: copies the local input into its worktree `cwd`.
async fn input(
    hub: &Hub,
    meta: &Meta,
    cwd: &std::path::Path,
    path: &str,
) -> Result<serde_json::Value, String> {
    if !hub.holds_lease(meta, crate::dispatcher::now_secs()) && !hub.is_resolver_run(meta) {
        return Err(format!(
            "{INPUT_REFUSED}the issue has no live lease for this worker"
        ));
    }
    crate::inputs_fetch::local(&meta.key, cwd, path)
        .await
        .map(|message| serde_json::json!({ "message": message }))
        .map_err(|e| format!("{INPUT_REFUSED}{e}"))
}

/// `gitoodo worker needs --data` of a worker here, on the main machine: it has the local files,
/// so they are copied into the worktree and the worker goes on; what is not here is nowhere.
/// Never a hand-back (always `Err`, so the worker keeps running), never a `tool:` label.
async fn needs_data_here(
    hub: &Hub,
    meta: &Meta,
    cwd: &std::path::Path,
    data: &[String],
) -> Result<serde_json::Value, String> {
    let data = gitoodo_core::inputs::parse_data(&data.join(","))
        .map_err(|e| format!("{NEEDS_REFUSED}{e}"))?;
    let mut lines = Vec::new();
    for path in &data {
        if let Some(rest) = path.strip_prefix("~/") {
            lines.push(home_line(
                path,
                gitoodo_core::agent::detect::home_dir().map(|home| home.join(rest)),
            ));
            continue;
        }
        match input(hub, meta, cwd, path).await {
            Ok(value) => lines.push(
                value
                    .get("message")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
            ),
            Err(e) => lines.push(e.trim_start_matches(INPUT_REFUSED).to_owned()),
        }
    }
    tracing::info!(event = "dispatch.needs_data_here", issue = %meta.key, paths = data.len(), "a worker on this computer asked for local files; copied where found");
    Err(format!(
        "{NEEDS_REFUSED}you run on the main machine, which has every local file there is. Go on \
         with what this copied and do the rest without the files that are missing:\n{}",
        lines.join("\n")
    ))
}

/// The answer for a home-folder file (`~/path`) a worker on the main machine named: it is here,
/// to read and change in place, or it is nowhere.
fn home_line(shown: &str, full: Option<std::path::PathBuf>) -> String {
    match full {
        Some(full) if full.exists() => format!(
            "`{shown}` is on this machine at {}: read and change it there in place.",
            full.display()
        ),
        _ => format!("`{shown}` is not on this machine either."),
    }
}

/// A worker's `gitoodo worker needs`: this machine lacks commands the issue cannot be done
/// without. Noted on the run; once it ended the dispatcher labels the issue `tool:<name>`, marks
/// this machine and puts the issue back into the queue (`Dispatcher::blocked_done`), so it goes
/// to a machine that has them.
fn needs(
    hub: &Hub,
    meta: &Meta,
    tools: &[String],
    reason: &str,
) -> Result<serde_json::Value, String> {
    let tools = gitoodo_core::machine_tools::parse(&tools.join(","))
        .map_err(|e| format!("{NEEDS_REFUSED}{e}"))?;
    if reason.len() > gitoodo_core::machine_tools::MAX_REASON {
        return Err(format!("{NEEDS_REFUSED}the reason is too long"));
    }
    if hub.is_resolver_run(meta) || !hub.holds_lease(meta, crate::dispatcher::now_secs()) {
        tracing::info!(event = "dispatch.needs_refused", issue = %meta.key, reason = "lease", "hand-back not recorded");
        return Err(format!(
            "{NEEDS_REFUSED}the issue has no live lease for this worker"
        ));
    }
    if let Some(dests) = checkout_in_place(meta, &tools, reason) {
        tracing::info!(event = "dispatch.needs_checkout_files", issue = %meta.key, run_id = %meta.run_id, tools = ?tools, files = %dests.join(","), "a worker asked for a command that only fetches checkout files; they are in its worktree");
        return Err(format!(
            "{NEEDS_REFUSED}{}",
            gitoodo_core::checkout_files::in_place_answer(&dests)
        ));
    }
    tracing::info!(event = "dispatch.needs_tools", issue = %meta.key, run_id = %meta.run_id, tools = ?tools, reason = %reason, "the worker needs commands this machine lacks");
    hub.note_tool_need(
        &meta.key,
        gitoodo_core::orchestration::dispatch::host::LOCAL_ID,
        gitoodo_core::dispatcher_rpc::ToolNeed {
            tools,
            reason: reason.to_owned(),
            data: Vec::new(),
            desktops: Vec::new(),
            resource: None,
        },
    );
    Ok(serde_json::json!({ "message": needs_message(NeedKind::Tools) }))
}

/// A worker's `gitoodo worker needs --resource` (`gitoodo_core::resource_wait`): a shared resource
/// someone else holds keeps it from going on. Noted on the run; once it ended the dispatcher
/// saves the work to the branch, frees the slot and holds the issue for the pause
/// (`Dispatcher::resource_wait_done`). Refused for the resolver, which reports a passing blocker
/// with `gitoodo worker resolved --requeue`, and once the issue waited
/// [`gitoodo_core::resource_wait::MAX_WAITS`] times: then a person decides.
fn needs_resource(
    hub: &Hub,
    meta: &Meta,
    resource: &gitoodo_core::resource_wait::ResourceNeed,
    reason: &str,
) -> Result<serde_json::Value, String> {
    use gitoodo_core::resource_wait;
    let name =
        resource_wait::parse_name(&resource.name).map_err(|e| format!("{NEEDS_REFUSED}{e}"))?;
    if reason.len() > gitoodo_core::machine_tools::MAX_REASON {
        return Err(format!("{NEEDS_REFUSED}the reason is too long"));
    }
    if !meta.work().is_issue() {
        return Err(format!(
            "{NEEDS_REFUSED}only an issue waits for a resource; finish the pull request's work \
             without it or ask with `gitoodo ask`"
        ));
    }
    if hub.is_resolver_run(meta) {
        return Err(format!(
            "{NEEDS_REFUSED}a resolver run does not wait for a resource; if only the busy \
             resource holds the issue up, run `gitoodo worker resolved --requeue --reason \"why\"`"
        ));
    }
    if !hub.holds_lease(meta, crate::dispatcher::now_secs()) {
        tracing::info!(event = "dispatch.needs_refused", issue = %meta.key, reason = "lease", "resource wait not recorded");
        return Err(format!(
            "{NEEDS_REFUSED}the issue has no live lease for this worker"
        ));
    }
    if hub.resource_waits(&meta.key, crate::dispatcher::now_secs()) >= resource_wait::MAX_WAITS {
        tracing::info!(event = "dispatch.needs_resource_exhausted", issue = %meta.key, resource = %name, "the issue waited for resources often enough; the worker is told to finish or ask");
        hub.mark_wait_limit(meta, &name);
        return Err(format!(
            "{NEEDS_REFUSED}{}",
            resource_wait::exhausted(&name)
        ));
    }
    tracing::info!(event = "dispatch.needs_resource", issue = %meta.key, run_id = %meta.run_id, resource = %name, minutes = ?resource.minutes, reason = %reason, "the worker waits for a shared resource someone else holds");
    hub.note_tool_need(
        &meta.key,
        gitoodo_core::orchestration::dispatch::host::LOCAL_ID,
        gitoodo_core::dispatcher_rpc::ToolNeed {
            tools: Vec::new(),
            reason: reason.to_owned(),
            data: Vec::new(),
            desktops: Vec::new(),
            resource: Some(resource_wait::ResourceNeed {
                name,
                minutes: resource
                    .minutes
                    .map(|m| m.clamp(resource_wait::MIN_MINUTES, resource_wait::MAX_MINUTES)),
            }),
        },
    );
    Ok(serde_json::json!({ "message": resource_wait::ACCEPTED }))
}

/// The checkout files of `meta`'s repository when they cover a hand-back for `tools` with
/// `reason` (`gitoodo_core::checkout_files::covers`): Gitoodo placed them in the worktree.
fn checkout_in_place(meta: &Meta, tools: &[String], reason: &str) -> Option<Vec<String>> {
    let config_dir = gitoodo_core::paths::config_dir().ok()?;
    let config = gitoodo_core::orchestration::config::Config::load(&config_dir).ok()?;
    let entries = config.checkout_files(&meta.account_id, &meta.repo);
    if entries.is_empty() {
        return None;
    }
    let home = std::env::var_os("HOME").map_or_else(|| "/".into(), std::path::PathBuf::from);
    let dests = gitoodo_core::checkout_files::resolve(&entries, &home).dests();
    gitoodo_core::checkout_files::covers(tools, reason, &dests).then_some(dests)
}

async fn blocked(
    hub: &Hub,
    meta: &Meta,
    on: &[String],
    reason: &str,
) -> Result<serde_json::Value, String> {
    use gitoodo_core::orchestration::blocked::{self, Refusal};
    if !meta.work().is_issue() {
        return Err(format!(
            "{BLOCKED_REFUSED}only an issue can record dependencies"
        ));
    }
    if reason.trim().is_empty() {
        return Err(blocked_refused(meta, &Refusal::NoReason));
    }
    // The resolver's dependency is its diagnosis of the stuck issue, which it holds no lease of.
    let resolver = hub.is_resolver_run(meta);
    if !resolver && !hub.holds_lease(meta, crate::dispatcher::now_secs()) {
        tracing::info!(event = "dispatch.blocked_refused", issue = %meta.key, reason = "lease", "dependency not recorded");
        return Err(format!(
            "{BLOCKED_REFUSED}the issue has no live lease for this worker"
        ));
    }
    let config_dir = gitoodo_core::paths::config_dir().map_err(|e| e.to_string())?;
    let mut config = gitoodo_core::orchestration::config::Config::load(&config_dir)?;
    config
        .repos
        .retain(|r| r.account_id == meta.account_id && r.full_name == meta.repo);
    let settings = gitoodo_core::store::settings::load_settings(&config_dir)
        .map_err(|e| e.to_string())?
        .settings;
    let targets = crate::work::targets(&config, &settings).await?;
    let target = targets
        .first()
        .ok_or_else(|| format!("repository {} is not configured", meta.repo))?;
    let refs =
        blocked::parse(on, &target.repo, meta.number).map_err(|r| blocked_refused(meta, &r))?;
    let source = if resolver {
        blocked::Source::Diagnosis
    } else {
        blocked::Source::Worker(&meta.worker)
    };
    let recorded = blocked::record_dependency(
        target.adapter.as_ref(),
        &target.repo,
        meta.number,
        &refs,
        reason,
        source,
        // The note is in the language on the forge for the issue (#1890).
        &|text: &str| config.forge_locale(&meta.account_id, &meta.repo, text),
    )
    .await
    .map_err(|e| e.to_string())?
    .map_err(|r| blocked_refused(meta, &r))?;
    let waits = blocked::list(&recorded.open, &target.repo);
    tracing::info!(event = "dispatch.blocked_recorded", issue = %meta.key, waits_for = %waits, written = recorded.written, noted = recorded.noted, "dependency recorded; the issue waits for it");
    Ok(serde_json::json!({
        "message": format!(
            "recorded that #{} waits for {waits}; a worker picks it up again once that is \
             closed. Stop now: open no pull request for this issue.",
            meta.number
        )
    }))
}

/// Start of every worker-facing refusal of `gitoodo worker close` (#1816); [`safe_error`] passes
/// these through.
pub(crate) const CLOSE_REFUSED: &str = "issue not closed: ";

/// A worker's `gitoodo worker close` (#1816, #1880) against the current `orchestration.json`:
/// only the lease holder, only for an umbrella whose children are all closed or an issue the run
/// changes no file for ([`gitoodo_core::orchestration::umbrella::close`]); the account's token
/// never reaches the worker.
async fn close(
    hub: &Hub,
    meta: &Meta,
    summary: &str,
    already_delivered: bool,
) -> Result<serde_json::Value, String> {
    if !meta.work().is_issue() {
        return Err(format!("{CLOSE_REFUSED}only an issue can be closed"));
    }
    if !hub.holds_lease(meta, crate::dispatcher::now_secs()) {
        tracing::info!(event = "dispatch.close_refused", issue = %meta.key, reason = "lease", "issue not closed");
        return Err(format!(
            "{CLOSE_REFUSED}the issue has no live lease for this worker"
        ));
    }
    let message = close_for_worker(
        (&meta.account_id, &meta.repo, meta.number),
        (&meta.key, &meta.branch),
        &meta.worker,
        summary,
        CloseWorktree::Local(&meta.worktree),
        already_delivered,
    )
    .await?;
    Ok(serde_json::json!({ "message": message }))
}

pub(crate) enum CloseWorktree<'a> {
    Local(&'a Path),
    Satellite(&'a gitoodo_core::orchestration::dispatch::satellite::Link),
}

/// Compares the worker's files against the pinned base fetched for this close.
pub(crate) async fn close_worktree_changes(path: &Path, base_head: String) -> Result<bool, String> {
    let path = path.to_path_buf();
    tokio::task::spawn_blocking(move || {
        gitoodo_core::orchestration::dispatch::worktree::changes_against_revision(&path, &base_head)
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())
}

/// Fetches with the connected account. A satellite receives git objects through the copy
/// service and compares them against its own worktree.
async fn fresh_worktree_changes(
    worktree: CloseWorktree<'_>,
    key: &str,
    account: &gitoodo_core::store::settings::AccountConfig,
    target: &gitoodo_core::orchestration::Target,
    config: &gitoodo_core::orchestration::config::Config,
    base: &str,
) -> Result<bool, String> {
    use gitoodo_core::secrets::{KeyringStore, SecretStore, ServiceEnvStore};
    use gitoodo_core::worker_pr::{fetch_base, push_username, remote_url};
    let repo = &target.repo.full_name;
    // Most satellites already have the commit. Resolve it directly on the forge before
    // preparing a bundle, which is only needed when the satellite cannot compare it yet.
    if let CloseWorktree::Satellite(link) = &worktree
        && let Ok(Some(head)) = target.adapter.branch_head(&target.repo, base).await
        && let Ok(changed) = crate::satellite::compare_close_worktree(link, key, head).await
    {
        return Ok(changed);
    }
    let token = ServiceEnvStore::new(KeyringStore::new())
        .get(&account.id)
        .map_err(|e| e.to_string())?
        .ok_or("no token for the account")?;
    let url = remote_url(&account.base_url, repo).map_err(|e| e.to_string())?;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let user = push_username(account.kind, &account.login);
    let login = (user.as_str(), &token, exe.as_path());

    let link = match worktree {
        CloseWorktree::Local(path) => {
            let head = fetch_base(path, &url, base, login)
                .await
                .map_err(|e| e.to_string())?;
            return close_worktree_changes(path, head).await;
        }
        CloseWorktree::Satellite(link) => link,
    };
    let scratch = gitoodo_core::hygiene::temp::scratch("close-base").map_err(|e| e.to_string())?;
    crate::worker_cmd::git_local(scratch.path(), &["init", "--bare", "--quiet"]).await?;
    crate::worker_cmd::borrow_local_copy(
        scratch.path(),
        (config.clone(), account.id.clone(), account.base_url.clone()),
        repo.clone(),
        base,
    )
    .await;
    let head = fetch_base(scratch.path(), &url, base, login)
        .await
        .map_err(|e| e.to_string())?;
    crate::satellite::check_close_worktree(link, key, repo, scratch.path(), base, head).await
}

/// Whether `branch` on the forge changes a file against its merge base with `base`, fetched
/// into a scratch repository (#3001): the forge's comparison also names what merges of the base
/// brought in. `None` when git cannot tell (no such branch, no token, a failed fetch).
async fn branch_net_changes(
    account: &gitoodo_core::store::settings::AccountConfig,
    target: &gitoodo_core::orchestration::Target,
    config: &gitoodo_core::orchestration::config::Config,
    (branch, base): (&str, &str),
) -> Option<bool> {
    use gitoodo_core::secrets::{KeyringStore, SecretStore, ServiceEnvStore};
    use gitoodo_core::worker_pr::{fetch_base, push_username, remote_url};
    let repo = &target.repo.full_name;
    target
        .adapter
        .branch_head(&target.repo, branch)
        .await
        .ok()??;
    let token = ServiceEnvStore::new(KeyringStore::new())
        .get(&account.id)
        .ok()??;
    let url = remote_url(&account.base_url, repo).ok()?;
    let exe = std::env::current_exe().ok()?;
    let user = push_username(account.kind, &account.login);
    let login = (user.as_str(), &token, exe.as_path());
    let scratch = gitoodo_core::hygiene::temp::scratch("close-branch").ok()?;
    crate::worker_cmd::git_local(scratch.path(), &["init", "--bare", "--quiet"])
        .await
        .ok()?;
    crate::worker_cmd::borrow_local_copy(
        scratch.path(),
        (config.clone(), account.id.clone(), account.base_url.clone()),
        repo.clone(),
        base,
    )
    .await;
    let base = fetch_base(scratch.path(), &url, base, login).await.ok()?;
    let head = fetch_base(scratch.path(), &url, branch, login).await.ok()?;
    let range = format!("{base}...{head}");
    let path = scratch.path().to_owned();
    tokio::task::spawn_blocking(move || {
        gitoodo_core::orchestration::dispatch::worktree::differs(&path, &range)
    })
    .await
    .ok()?
    .ok()
}

/// Checks and closes issue `number` of `repo` for its `worker` (#1816, #1880), with the
/// account's token, once the caller authorized the worker against the lease: the broker here, the
/// main host for a satellite's worker (`satellite::close_forwarded`). An umbrella closes after
/// its children. For other issues, check the forge branch and the worktree against a fresh base.
/// `already_delivered` requires a clean worktree and no open PR from the branch.
/// `Err` is worker-readable: a
/// [`CLOSE_REFUSED`] reason, or a fixed text for a configuration or forge failure.
pub(crate) async fn close_for_worker(
    (account, repo, number): (&str, &str, u64),
    (key, branch): (&str, &str),
    worker: &str,
    summary: &str,
    worktree: CloseWorktree<'_>,
    already_delivered: bool,
) -> Result<String, String> {
    use gitoodo_core::orchestration::{split, umbrella};
    let failed = |e: String| {
        tracing::warn!(event = "dispatch.close_failed", issue = %key, error = %e, "umbrella not checked");
        format!("{CLOSE_REFUSED}the repository could not be read; try again later")
    };
    let config_dir = gitoodo_core::paths::config_dir().map_err(|e| failed(e.to_string()))?;
    let mut config = crate::work::load_config(&config_dir)
        .await
        .map_err(failed)?;
    config
        .repos
        .retain(|r| r.account_id == account && r.full_name == repo);
    let settings = gitoodo_core::store::settings::load_settings(&config_dir)
        .map_err(|e| failed(e.to_string()))?
        .settings;
    let targets = crate::work::targets(&config, &settings)
        .await
        .map_err(failed)?;
    let target = targets
        .first()
        .ok_or_else(|| format!("{CLOSE_REFUSED}repository {repo} is not configured"))?;
    let earlier = split::earlier_writers(&config);
    let item = gitoodo_core::work_key::WorkItem::Issue(number);
    let target_branch = target.target_branch_of(item).await.unwrap_or_default();
    let account_config = settings
        .accounts
        .iter()
        .find(|candidate| candidate.id == account)
        .ok_or_else(|| failed("the repository account is no longer configured".into()))?;
    let local = fresh_worktree_changes(worktree, key, account_config, target, &config, &target_branch)
            .await
            .map(Some)
            .map_err(|e| {
                tracing::warn!(event = "dispatch.close_worktree_unread", issue = %key, error = %e, "the worktree could not be verified against a fresh base");
                umbrella::LocalCheckFailed
            });
    let net = branch_net_changes(account_config, target, &config, (branch, &target_branch)).await;
    let run = umbrella::RunChanges {
        net,
        branch,
        base: &target_branch,
        local,
        already_delivered,
    };
    let closed = umbrella::close(
        target.adapter.as_ref(),
        &target.repo,
        &config.profile,
        (number, worker),
        summary,
        (&earlier, run),
        // The note is in the language on the forge for the issue (#1889).
        &|text: &str| config.forge_locale(account, repo, text),
    )
    .await
    .map_err(|refusal| {
        tracing::info!(event = "dispatch.close_refused", issue = %key, reason = refusal.code(), branch = %branch, detail = %refusal, "issue not closed");
        format!("{CLOSE_REFUSED}{refusal}")
    })?;
    Ok(match closed {
        umbrella::Closed::Umbrella(children) => {
            tracing::info!(event = "dispatch.umbrella_closed", issue = %key, children = children.len(), "umbrella issue closed after its children");
            format!(
                "closed #{number} with your summary; its children delivered it. Stop now: open no \
                 pull request for this issue."
            )
        }
        umbrella::Closed::NothingToChange => {
            tracing::info!(event = "dispatch.closed_unchanged", issue = %key, "issue closed without a pull request: nothing to change");
            format!(
                "closed #{number} with your summary: nothing to change. Stop now: open no pull \
                 request for this issue."
            )
        }
        umbrella::Closed::Report => {
            tracing::info!(event = "dispatch.closed_report", issue = %key, "result work closed with the worker's result report");
            format!(
                "closed #{number} with your result report. Stop now: open no pull request for \
                 this issue."
            )
        }
    })
}

/// Start of every worker-facing split refusal (#1012); [`safe_error`] passes these through.
const SPLIT_REFUSED: &str = "issue not split: ";

/// A split refusal the worker may read. `reason` must be a fixed text or a
/// [`gitoodo_core::orchestration::split::Refusal`], never a forge or transport error.
pub fn split_refused(reason: &str) -> String {
    format!("{SPLIT_REFUSED}{reason}")
}

/// A worker's split (#1012) against the current `orchestration.json`; the parts are created with
/// the account's token, which never reaches the worker.
async fn split(hub: &Hub, meta: &Meta, plan: &str) -> Result<serde_json::Value, String> {
    use gitoodo_core::orchestration::{follow_up::Origin, split};
    if !meta.work().is_issue() {
        return Err(split_refused("only an issue can be split"));
    }
    let config_dir = gitoodo_core::paths::config_dir().map_err(|e| e.to_string())?;
    let config = gitoodo_core::orchestration::config::Config::load(&config_dir)?;
    let create = async |clean: split::CleanPlan| {
        let mut config = config.clone();
        config
            .repos
            .retain(|r| r.account_id == meta.account_id && r.full_name == meta.repo);
        let settings = gitoodo_core::store::settings::load_settings(&config_dir)
            .map_err(|e| e.to_string())?
            .settings;
        let targets = crate::work::targets(&config, &settings).await?;
        let target = targets
            .first()
            .ok_or_else(|| format!("repository {} is not configured", meta.repo))?;
        let origin = Origin {
            parent: meta.number,
            worker: &meta.worker,
        };
        Ok(split::open(
            target.adapter.as_ref(),
            &target.repo,
            &config.profile,
            &clean,
            origin,
            (
                &split::earlier_writers(&config),
                // The note on the parent is in the language on the forge (#1890).
                &|text: &str| config.forge_locale(&meta.account_id, &meta.repo, text),
            ),
        )
        .await)
    };
    divide(hub, meta, plan, &config, create).await
}

type Divided = Result<
    Result<gitoodo_core::orchestration::split::Split, gitoodo_core::orchestration::split::Refusal>,
    String,
>;

/// The checks of a split in order: the plan's shape, the repo's setting (splitting goes with
/// worker follow-ups), a live lease of this worker, the repo's split budget; then `create` (the
/// forge part). Every refusal is a worker-facing text; the reservation is given back when no part
/// was created.
///
/// # Errors
/// A [`split_refused`] text, or an internal error that [`safe_error`] hides.
pub(crate) async fn divide(
    hub: &Hub,
    meta: &Meta,
    plan: &str,
    config: &gitoodo_core::orchestration::config::Config,
    create: impl AsyncFnOnce(gitoodo_core::orchestration::split::CleanPlan) -> Divided,
) -> Result<serde_json::Value, String> {
    use gitoodo_core::orchestration::split::{self, Refusal};
    let refused = |refusal: &Refusal| {
        tracing::info!(event = "dispatch.split_refused", issue = %meta.key, reason = refusal.code(), "split refused");
        split_refused(&refusal.to_string())
    };
    let clean = split::parse(plan)
        .and_then(|plan| split::validate(&plan))
        .map_err(|r| refused(&r))?;
    if !config.worker_follow_ups(&meta.account_id, &meta.repo) {
        return Err(refused(&Refusal::Disabled));
    }
    let now = crate::dispatcher::now_secs();
    hub.admit_split(meta, now).inspect_err(|_| {
        tracing::info!(event = "dispatch.split_refused", issue = %meta.key, reason = "admission", "split refused");
    })?;
    let done = match create(clean).await {
        Ok(Ok(done)) => done,
        Ok(Err(refusal)) => {
            hub.release_split(meta, now);
            return Err(refused(&refusal));
        }
        Err(message) => {
            hub.release_split(meta, now);
            return Err(message);
        }
    };
    if done.created == 0 {
        hub.release_split(meta, now);
    }
    let numbers: Vec<u64> = done.parts.iter().map(|p| p.number).collect();
    tracing::info!(event = "dispatch.split_created", issue = %meta.key, parts = ?numbers, created = done.created, noted = done.noted, "issue split into parts");
    let list = numbers
        .iter()
        .map(|n| format!("#{n}"))
        .collect::<Vec<_>>()
        .join(", ");
    let mut message = format!(
        "split #{} into parts {list} in {}; they wait for a maintainer's approval or start as the \
         repository allows, and #{} waits until all of them are closed. Stop now: open no pull \
         request for this issue.",
        meta.number, meta.repo, meta.number
    );
    if !done.noted {
        message.push_str(" (the note on your issue could not be posted)");
    }
    Ok(serde_json::json!({"message": message, "parts": numbers}))
}

/// A worker's follow-up proposal (spec 8.3) against the current `orchestration.json`; the issue
/// is created with the account's token, which never reaches the worker. `repo` is the worker's
/// `--repo` (#2683): another repository of the same account, checked by [`propose`].
async fn follow_up(
    hub: &Hub,
    meta: &Meta,
    proposal: &gitoodo_core::orchestration::follow_up::Proposal,
    repo: Option<&str>,
) -> Result<serde_json::Value, String> {
    use gitoodo_core::orchestration::follow_up::{self, Origin, Refusal};
    if !meta.work().is_issue() {
        return Err(follow_up_refused(
            "only an issue worker can propose a follow-up issue",
        ));
    }
    let config_dir = gitoodo_core::paths::config_dir().map_err(|e| e.to_string())?;
    let config = gitoodo_core::orchestration::config::Config::load(&config_dir)?;
    let create = async |clean: follow_up::Clean, to: Option<String>| {
        let mut config = config.clone();
        config.repos.retain(|r| {
            r.account_id == meta.account_id
                && (r.full_name == meta.repo || to.as_ref().is_some_and(|to| r.full_name == *to))
        });
        let settings = gitoodo_core::store::settings::load_settings(&config_dir)
            .map_err(|e| e.to_string())?
            .settings;
        let targets = crate::work::targets(&config, &settings).await?;
        let home = targets
            .iter()
            .find(|t| t.repo.full_name == meta.repo)
            .ok_or_else(|| format!("repository {} is not configured", meta.repo))?;
        let origin = Origin {
            parent: meta.number,
            worker: &meta.worker,
        };
        // The note on the parent is in the language on the forge (#1890).
        let locale = |text: &str| config.forge_locale(&meta.account_id, &meta.repo, text);
        let Some(to) = to else {
            return Ok(follow_up::open(
                home.adapter.as_ref(),
                &home.repo,
                &config.profile,
                &clean,
                origin,
                (
                    config.follow_up_approval(&meta.account_id, &meta.repo),
                    &locale,
                ),
            )
            .await);
        };
        // A target the account no longer reaches or that was hidden since is no target.
        let Some(there) = targets.iter().find(|t| t.repo.full_name == to) else {
            return Ok(Err(Refusal::UnknownTarget));
        };
        Ok(follow_up::open_in(
            (there.adapter.as_ref(), &there.repo),
            Some((home.adapter.as_ref(), &home.repo)),
            &config.profile,
            (&clean, origin),
            (config.follow_up_approval(&meta.account_id, &to), &locale),
        )
        .await)
    };
    propose(hub, meta, (proposal, repo), &config, create).await
}

type Opened = Result<
    Result<
        gitoodo_core::orchestration::follow_up::Created,
        gitoodo_core::orchestration::follow_up::Refusal,
    >,
    String,
>;

/// The checks of a follow-up proposal in order: shape and size, the repo's setting, the target
/// named with `--repo` (`repo`, #2683: another repository listed for the same account whose
/// worker follow-ups are on), a live lease of this worker, the run budget and the hourly budget
/// of the repository the issue goes to; then `create` (the forge part) with the target (`None`:
/// the worker's own repository). Every refusal is a worker-facing text; a reservation is given
/// back when nothing was created.
///
/// # Errors
/// A [`follow_up_refused`] text, or an internal error that [`safe_error`] hides.
pub(crate) async fn propose(
    hub: &Hub,
    meta: &Meta,
    (proposal, repo): (
        &gitoodo_core::orchestration::follow_up::Proposal,
        Option<&str>,
    ),
    config: &gitoodo_core::orchestration::config::Config,
    create: impl AsyncFnOnce(gitoodo_core::orchestration::follow_up::Clean, Option<String>) -> Opened,
) -> Result<serde_json::Value, String> {
    use gitoodo_core::orchestration::follow_up::{self, Refusal};
    let refused = |refusal: &Refusal| {
        tracing::info!(event = "dispatch.follow_up_refused", issue = %meta.key, reason = refusal.code(), "follow-up refused");
        follow_up_refused(&refusal.to_string())
    };
    let clean = follow_up::validate(proposal).map_err(|r| refused(&r))?;
    if !config.worker_follow_ups(&meta.account_id, &meta.repo) {
        return Err(refused(&Refusal::Disabled));
    }
    let to =
        follow_up::target(config, &meta.account_id, &meta.repo, repo).map_err(|r| refused(&r))?;
    let into = to.clone().unwrap_or_else(|| meta.repo.clone());
    let now = crate::dispatcher::now_secs();
    hub.admit_follow_up(meta, &into, config.dispatch.max_follow_ups_per_run, now)
        .inspect_err(|_| {
            tracing::info!(event = "dispatch.follow_up_refused", issue = %meta.key, reason = "admission", "follow-up refused");
        })?;
    let created = match create(clean, to).await {
        Ok(Ok(created)) => created,
        Ok(Err(refusal)) => {
            hub.release_follow_up(meta, &into, now);
            return Err(refused(&refusal));
        }
        Err(message) => {
            hub.release_follow_up(meta, &into, now);
            return Err(message);
        }
    };
    tracing::info!(event = "dispatch.follow_up_created", issue = %meta.key, follow_up = created.number, repo = %into, noted = created.noted, "follow-up created");
    let next = if config.follow_up_approval(&meta.account_id, &into) {
        "it waits for a maintainer's approval before a worker picks it up"
    } else {
        "it joins the queue like any other issue"
    };
    let mut message = format!(
        "opened follow-up issue #{} in {into}; {next}. Go on with your own issue.",
        created.number
    );
    if !created.noted {
        message.push_str(" (the note on your issue could not be posted)");
    }
    Ok(serde_json::json!({"message": message, "number": created.number}))
}

/// No keychain, password or git credential dialog from a worker on this computer (#1607,
/// `gitoodo_core::keychain_guard`): the quiet environment, and on macOS the guard's `security` and
/// `codesign` first on `PATH` with ad-hoc signing for Xcode builds. Tests get only the
/// environment: the guard's scripts would point at the test binary.
pub(crate) fn guard(env: &mut Vec<(String, String)>) {
    let place = if cfg!(test) {
        None
    } else {
        std::env::current_exe().ok().zip(
            gitoodo_core::paths::state_dir()
                .ok()
                .map(|state| gitoodo_core::keychain_guard::dir_in(&state)),
        )
    };
    gitoodo_core::keychain_guard::protect(
        env,
        place
            .as_ref()
            .map(|(exe, dir)| (exe.as_path(), dir.as_path())),
        std::env::var_os("PATH").as_deref(),
    );
}

#[cfg(test)]
mod tests {

    #[test]
    fn a_home_file_on_the_main_machine_is_read_in_place() {
        let dir = tempfile::tempdir().unwrap();
        let here = super::home_line("~/x/run.py", Some(dir.path().to_path_buf()));
        assert!(here.contains("read and change it there in place"), "{here}");
        let gone = super::home_line("~/x/run.py", Some(dir.path().join("missing")));
        assert!(gone.contains("not on this machine"), "{gone}");
        assert!(super::home_line("~/x", None).contains("not on this machine"));
    }
    use super::*;

    /// #1605: a refused `worker push|pr` reaches the worker with its reason, not the generic
    /// refusal that hid "a pull request from this branch is open already".
    #[test]
    fn a_refused_delivery_keeps_its_reason_through_the_broker() {
        let refused = delivery_refused(
            "rejected by the server (409): pull request already exists for these targets",
        );
        assert!(refused.starts_with(DELIVERY_REFUSED), "{refused}");
        assert_eq!(safe_error(&refused), refused);
        assert!(!refused.contains("for these targets"));
        assert_eq!(delivery_refused(&refused), refused, "never prefixed twice");
        assert!(safe_error("raw forge text").starts_with("worker operation refused or failed"));
    }

    /// #1816: a refused `worker close` reaches the worker with its reason, which never carries
    /// forge text.
    #[test]
    fn a_refused_close_keeps_its_reason() {
        use gitoodo_core::orchestration::umbrella::Refusal;
        let refused = format!("{CLOSE_REFUSED}{}", Refusal::OpenChildren("#12".into()));
        assert_eq!(safe_error(&refused), refused);
        assert!(refused.contains("#12 still open"), "{refused}");
        assert!(
            validate(&WorkerAction::Close {
                summary: "x".repeat(MAX_TEXT + 1),
                already_delivered: false,
            })
            .is_err()
        );
    }

    /// #1607: every worker gets the environment that keeps dialogs away.
    #[test]
    fn the_worker_environment_keeps_dialogs_away() {
        let mut env = vec![("GIT_TERMINAL_PROMPT".to_owned(), "1".to_owned())];
        guard(&mut env);
        for (key, value) in gitoodo_core::keychain_guard::QUIET_ENV {
            let found: Vec<_> = env.iter().filter(|(k, _)| k == key).collect();
            assert_eq!(found, [&((*key).to_owned(), (*value).to_owned())], "{key}");
        }
    }

    #[test]
    fn worker_broker_protocol_is_bounded_and_diagnostics_redact_capabilities() {
        let request = Request::Worker {
            capability: WorkerCapability("never-log-this-capability".into()),
            issue: "account/owner/repo#1".into(),
            cwd: PathBuf::from("/assigned"),
            action: WorkerAction::Context {},
        };
        assert!(!format!("{request:?}").contains("never-log-this-capability"));
        let wire = serde_json::to_string(&request).unwrap();
        assert_eq!(serde_json::from_str::<Request>(&wire).unwrap(), request);
        assert!(
            validate(&WorkerAction::Ask {
                spec: "x".repeat(MAX_TEXT + 1)
            })
            .is_err()
        );
        assert!(
            validate(&WorkerAction::Pr {
                title: Some("x".repeat(MAX_TEXT)),
                body: Some("x".into()),
                replace: false,
                replies: None,
            })
            .is_err()
        );
        assert!(
            serde_json::from_str::<WorkerAction>(
                r#"{"action":"push","url":"https://other.invalid"}"#
            )
            .is_err()
        );
        // `--replace` (#1644) is sent only when set; a plain `pr` stays as older brokers read it.
        let plain = WorkerAction::Pr {
            title: None,
            body: None,
            replace: false,
            replies: None,
        };
        assert_eq!(
            serde_json::to_string(&plain).unwrap(),
            r#"{"action":"pr","title":null,"body":null}"#
        );
        assert_eq!(
            serde_json::from_str::<WorkerAction>(r#"{"action":"pr","title":null,"body":null}"#)
                .unwrap(),
            plain
        );
        assert!(!safe_error("raw credential from a remote response").contains("raw credential"));
    }

    /// #951: the reason a question spec was refused reaches the worker, so it can fix it.
    #[test]
    fn a_refused_question_names_its_reason() {
        let reason = crate::ask_cmd::render_json("{}").unwrap_err();
        let shown = safe_error(&format!("{ASK_REFUSED}{reason}"));
        assert!(shown.starts_with(ASK_REFUSED), "{shown}");
        assert!(shown.contains(&reason), "{shown}");
    }

    #[test]
    fn a_worker_without_capability_never_falls_back_to_the_keychain() {
        assert!(unmanaged_refusal(true, false, false).is_err());
        assert!(unmanaged_refusal(true, true, false).is_ok());
        assert!(unmanaged_refusal(true, false, true).is_ok());
        assert!(unmanaged_refusal(false, false, false).is_ok());
    }
}
