//! `gitoodo satellite`: the service on a remote host (spec 7.9). It holds worker PTYs and takes
//! its orders from the main host over the dispatcher protocol (`gitoodo_core::dispatcher_rpc`).
//!
//! * `gitoodo satellite` runs the service. It listens only on a Unix socket in the state folder
//!   (0600 in a 0700 folder), on Windows on a named pipe only this user may open (#958), never on
//!   a network port, so workers survive dropped SSH sessions.
//! * `gitoodo satellite --stdio` is what `ssh <target> gitoodo satellite --stdio` runs: it starts
//!   the service when it is not running and pipes stdin/stdout to its socket.
//!
//! The satellite holds no forge token. A worker's `gitoodo ask` sends [`Request::Ask`] here; the
//! service forwards it to the subscribed main host, which posts it with its keychain token.

#[path = "satellite_hygiene.rs"]
mod hygiene;

#[path = "satellite_autoclean.rs"]
mod autoclean;

#[path = "satellite_turns.rs"]
mod turns;

#[path = "satellite_logins.rs"]
mod logins;

#[path = "satellite_carry.rs"]
mod carry;

#[path = "satellite_files.rs"]
mod files;

#[path = "satellite_spend.rs"]
mod spend_book;

#[path = "satellite_awake.rs"]
mod awake;

#[cfg(all(test, unix))]
#[path = "satellite_copy_tests.rs"]
mod copy_tests;

#[cfg(unix)]
use crate::control::listen;
use crate::control::pump;
use crate::pty_host::{PtyWorker, SpawnSpec, free_memory_mb, mono_ms};
use gitoodo_core::agent::worker as agent_worker;
use gitoodo_core::dispatcher_rpc::{
    self as rpc, ExitInfo, Reply, Request, SATELLITE_SOCKET_NAME, SilentInfo, WorkerInfo,
};
use gitoodo_core::logging::run;
use gitoodo_core::orchestration::dispatch::fault;
use gitoodo_core::orchestration::dispatch::satellite::Link;
use gitoodo_core::orchestration::dispatch::usage;
use gitoodo_core::service_rpc::{MAX_REQUEST, read_message, write_message};

use std::collections::HashMap;
use std::path::Path;
use std::process::ExitCode;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncWrite, BufReader};
use tokio::sync::{mpsc, oneshot};

/// Marks processes started by the satellite: `gitoodo ask` there forwards instead of posting.
pub const SATELLITE_ENV: &str = "GITOODO_SATELLITE";

const ASK_TIMEOUT: Duration = Duration::from_secs(60);
/// Push plus pull request on the main host; longer than the main host's own limit below.
const DELIVER_TIMEOUT: Duration = Duration::from_secs(200);
/// How long a worker's `gitoodo worker context` waits for the main host's forge read.
const CONTEXT_TIMEOUT: Duration = Duration::from_secs(60);
/// Leave time for the main host to return a timed-out read before the satellite stops waiting.
const HOST_READ_LIMIT: Duration = Duration::from_secs(55);
/// How long a worker's `gitoodo worker close` waits for the main host to check and close the
/// umbrella issue (#1816): it reads every child first.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(90);
/// The longest `gitoodo worker input` waits for the main host to send a fetched input.
const INPUT_TIMEOUT: Duration = Duration::from_secs(15 * 60);
/// How long a worker's `gitoodo worker test-run` waits for the main host to check the approval
/// (#2083): it reads the issue's answers first.
const TEST_RUN_TIMEOUT: Duration = Duration::from_secs(90);
/// How long a worker's `gitoodo worker follow-up|split|blocked` waits for the main host, which
/// works on it for at most [`HOST_FORWARD_LIMIT`].
const FORWARD_TIMEOUT: Duration = Duration::from_secs(120);
/// The longest the main host works on a forwarded follow-up, split or dependency, as the broker
/// does for a worker here.
const HOST_FORWARD_LIMIT: Duration = Duration::from_secs(100);
/// The largest context the main host hands a satellite worker: the issue with its comments,
/// cut by `mcp::worker_context`, stays far below it.
const MAX_CONTEXT: usize = 1024 * 1024;
/// The largest forwarded context with the issue's files in it (base64, a third larger).
const MAX_FORWARDED: usize = MAX_CONTEXT + crate::issue_files::MAX_INLINE / 3 * 4 + 4096;
/// The longest the main host works on one delivery (#1491). With the base taken from its own copy
/// of the repository a delivery takes seconds; the margin is for a first delivery without such a
/// copy, which fetches the whole base from the forge.
const HOST_DELIVER_LIMIT: Duration = Duration::from_secs(180);
/// Largest git bundle sent to the main host (base64 grows it by a third; replies cap at 32 MiB).
const MAX_BUNDLE: usize = 16 * 1024 * 1024;

struct Running {
    info: WorkerInfo,
    worker: Arc<PtyWorker>,
    /// Worktree, assigned branch and base of the worker; `None` without a prepared worktree.
    cwd: std::path::PathBuf,
    assigned: Option<(String, String)>,
    /// Run ID and whether the repository allows sub-agents (#952); `None` from older main hosts,
    /// whose workers are only watched.
    run_id: Option<String>,
    sub_agents: Option<bool>,
    /// What the worker's hooks told (`gitoodo hook ...` here, see `satellite_turns.rs`).
    turn: turns::Turn,
    /// [`mono_ms`] of its start or of the last [`Request::Claim`] that named it: a worker its
    /// main host no longer owns is ended as an orphan (`satellite_turns.rs`).
    claimed_ms: u64,
    /// The main host that owns the worker (`dispatcher_rpc::main_host_id`): from the spawn or
    /// the last claim that named it; `None` from older main hosts, whose workers never end as
    /// orphans.
    owner: Option<String>,
    /// The worker handed the issue back for commands this machine lacks (`gitoodo worker
    /// needs`); reported with its exit.
    needs: Option<gitoodo_core::dispatcher_rpc::ToolNeed>,
    /// The resolver run's outcome (`gitoodo worker resolved`); reported with its exit.
    resolved: Option<gitoodo_core::dispatcher_rpc::ResolverReport>,
}

/// How long a "Check limits now" waits for this machine's usage query before it answers.
const RECHECK_WAIT: Duration = Duration::from_secs(20);

#[derive(Default)]
struct DeliveryStatus {
    run_id: Option<String>,
    confirmed: bool,
}

#[derive(Default)]
struct State {
    /// Where inputs wait for their worktree (`docs/orchestrator/inputs.md`); `None` is the
    /// service's state folder (tests name their own).
    inputs_root: Option<std::path::PathBuf>,
    workers: Mutex<HashMap<String, Running>>,
    /// Branch and base per issue, kept after the worker ended: a restart into the same worktree
    /// (after an answer) comes without `prepare` but must still be able to deliver.
    assignments: Mutex<HashMap<String, (String, String)>>,
    /// The last prepared start per issue (copy, branch, base), kept after the worker ended: a
    /// restart without `prepare` whose worktree is gone (removed by a cleanup) cuts it again
    /// from it (#1813), never starts elsewhere.
    prepared: Mutex<HashMap<String, gitoodo_core::dispatcher_rpc::Prepare>>,
    subscriber: Mutex<Option<mpsc::UnboundedSender<Reply>>>,
    /// The subscription that asked for [`Reply::Rejoin`] notices (#2541), if the current one did.
    rejoin_to: Mutex<Option<mpsc::UnboundedSender<Reply>>>,
    pending: Mutex<HashMap<u64, oneshot::Sender<Result<String, String>>>>,
    pending_test_runs:
        Mutex<HashMap<u64, oneshot::Sender<Result<gitoodo_core::test_run::TestGrant, String>>>>,
    next_ask: Mutex<u64>,
    /// Workers that ended on their own, until the main host fetched them with `Report`.
    exits: Mutex<Vec<ExitInfo>>,
    /// Last started run per issue and whether the main host confirmed its pull request.
    /// Kept after process exit so a resumed run observes a late confirmation.
    delivered: Mutex<HashMap<String, DeliveryStatus>>,
    /// Status line usage and limit stops of this machine's Claude login, for the next usage round.
    hook_usage: Mutex<turns::HookUsage>,
    /// A Claude limit that stopped workers ran out: they get "continue" on the next turn round.
    claude_unlocked: std::sync::atomic::AtomicBool,
    providers: Mutex<Vec<gitoodo_core::orchestration::dispatch::pool::ProviderUsage>>,
    /// What this machine's agents offer, read by [`watch_offers`]; `None` until the first read.
    offers: Mutex<Option<Vec<gitoodo_core::agent::machine_model::AgentOffer>>>,
    codex_refresh: std::sync::atomic::AtomicBool,
    usage_wake: tokio::sync::Notify,
    /// "Check limits now" from the main host per metered agent (Claude Code, Codex,
    /// Antigravity): the next usage round asks that login at once (at most every 30 seconds).
    usage_rechecks: [std::sync::atomic::AtomicBool; 3],
    /// Whether this machine's latest Antigravity worker runs a Claude or GPT model (#2251): its
    /// usage round then reads that group's windows, not the Gemini group's (the main host
    /// decides the same from the workers' model, `antigravity_usage::third_party`).
    antigravity_third_party: std::sync::atomic::AtomicBool,
    /// Signals the end of each usage round, so a recheck answers once its query is done.
    usage_done: tokio::sync::Notify,
    /// A main host asked for a report; until then the satellite reads no subscription usage
    /// (no keychain, no HTTP client, no agent process), so an idle satellite stays small (#769).
    usage_wanted: std::sync::atomic::AtomicBool,
    /// Wakes every task waiting for [`State::usage_wanted`] ([`usage_demand`]): the usage rounds
    /// and the offers reader. `usage_wake` wakes only one of them, so the usage rounds slept on
    /// after an update when the offers reader took the wake-up, and the main host read this
    /// machine's agents as missing for minutes.
    usage_asked: tokio::sync::Notify,
    /// This machine's last disk reading (#970), reported to the main host.
    disk: Mutex<Option<gitoodo_core::hygiene::disk::Report>>,
    /// The automatic disk cleanup here (#1675).
    clean: autoclean::Clean,
    /// Ends the service (no worker runs): asked by a main host after an update
    /// ([`Request::RestartService`]) or by [`watch_binary`] once the installed binary changed.
    restart: tokio::sync::Notify,
    /// The build installed over the running one, while the service waits for its workers to end
    /// before it takes it up ([`watch_binary`]); reported in the hello.
    installed: Mutex<Option<String>>,
    /// Per claiming main host (its id): since when it polls without a gap, and its last
    /// [`Request::Claim`] ([`mono_ms`]). Only a worker's own main host can leave it an orphan.
    claims: Mutex<HashMap<String, turns::Presence>>,
    /// The main computer's agent sign-ins held here (#1259) and the start check's cache.
    logins: logins::Logins,
    /// What this machine's runs used, for the main host's API-key budget (#1859).
    spend: spend_book::Spend,
    /// Whether this computer is a worker computer, for its sleep lock (#2536).
    awake: awake::Awake,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Operating system label as the dispatcher's `os:` labels spell it.
fn os_label() -> String {
    std::env::consts::OS.to_owned()
}

fn expand(path: &str) -> std::path::PathBuf {
    // `HOME`, else `USERPROFILE` (a Windows satellite, #958).
    let home = gitoodo_core::agent::detect::home_dir().unwrap_or_else(|| "/".into());
    gitoodo_core::orchestration::dispatch::worktree::expand_home(path, &home)
}

impl State {
    fn hello(&self) -> Reply {
        Reply::Hello {
            version: env!("CARGO_PKG_VERSION").to_owned(),
            os: os_label(),
            cores: std::thread::available_parallelism()
                .map_or(1, |n| u32::try_from(n.get()).unwrap_or(1)),
            free_memory_mb: free_memory_mb(),
            workers: u32::try_from(lock(&self.workers).len()).unwrap_or(u32::MAX),
            build: gitoodo_core::build_id::running().map(str::to_owned),
            arch: Some(std::env::consts::ARCH.to_owned()),
            installed: lock(&self.installed).clone(),
            commit: gitoodo_core::build_id::commit().map(str::to_owned),
            protocol: Some(gitoodo_core::dispatcher_rpc::PROTOCOL),
            nics: gitoodo_core::wake_on_lan::own_nics(),
        }
    }

    /// Answers [`Request::RestartService`]: `Ok` when no worker runs (the caller then ends the service),
    /// else a `busy:` refusal. Workers are never stopped for an update.
    fn restart_reply(&self) -> Reply {
        match lock(&self.workers).len() {
            0 => Reply::Ok,
            n => Reply::Error {
                message: format!(
                    "{RESTART_BUSY} {n} worker(s) still run here; the service takes up the installed build once they are done"
                ),
            },
        }
    }

    fn list(&self) -> Reply {
        let providers = lock(&self.providers).clone();
        let now = time::OffsetDateTime::now_utc().unix_timestamp();
        let mut workers: Vec<WorkerInfo> = lock(&self.workers)
            .values_mut()
            .map(|r| {
                // A turn's end once it stood (#1440); while its hooks are quiet, the terminal
                // tells what the agent does (#1427).
                let signals = r.worker.alive().then(|| r.worker.terminal_signals());
                r.info.live = gitoodo_core::agent::live::listed(
                    r.info.live,
                    signals.as_ref(),
                    crate::run_trace::now_ms(),
                );
                turns::listed(&r.info, &providers, now)
            })
            .collect();
        workers.sort_by(|a, b| a.issue.cmp(&b.issue));
        Reply::Workers { workers }
    }

    /// "Check limits now" for `agent` from the main host: the next usage round asks this
    /// machine's login at once; answers after that round, or after [`RECHECK_WAIT`] as it is.
    async fn recheck(&self, agent: gitoodo_core::agent::AgentKind) -> Reply {
        use std::sync::atomic::Ordering;
        let slot = match agent {
            gitoodo_core::agent::AgentKind::ClaudeCode => &self.usage_rechecks[0],
            gitoodo_core::agent::AgentKind::Codex => &self.usage_rechecks[1],
            gitoodo_core::agent::AgentKind::Antigravity => &self.usage_rechecks[2],
            gitoodo_core::agent::AgentKind::Gemini
            | gitoodo_core::agent::AgentKind::OpenCode
            | gitoodo_core::agent::AgentKind::Pi
            | gitoodo_core::agent::AgentKind::Acp => return Reply::Ok,
        };
        let done = self.usage_done.notified();
        tokio::pin!(done);
        done.as_mut().enable();
        slot.store(true, Ordering::Release);
        self.want_usage();
        self.usage_wake.notify_one();
        let _ = tokio::time::timeout(RECHECK_WAIT, done).await;
        Reply::Ok
    }

    /// A main host asks for reports: the tasks that wait for it ([`usage_demand`]) all start.
    fn want_usage(&self) {
        if !self
            .usage_wanted
            .swap(true, std::sync::atomic::Ordering::AcqRel)
        {
            self.usage_asked.notify_waiters();
        }
    }

    /// Drains the exit records and reports the silence of the running workers.
    fn report(&self) -> Reply {
        self.want_usage();
        let exits = std::mem::take(&mut *lock(&self.exits));
        let (spend, billing) = self.spend_report();
        let now = mono_ms();
        let mut silent: Vec<SilentInfo> = lock(&self.workers)
            .iter()
            .map(|(issue, r)| {
                // A hook is a sign of life, as for a local worker. A worker this service ends
                // while it saves its work is not silent: the hang policy must not restart it
                // in the middle of the save.
                let secs = if r.turn.ending.is_some() {
                    0
                } else {
                    now.saturating_sub(r.worker.last_output_ms().max(r.turn.last_hook_ms)) / 1000
                };
                // Silent that long at a sign-in or start confirmation, as the main host reads a
                // local worker's screen: it says so, and the main host gives the issue away.
                // A refused sign-in (its hook or its status sequence) says so at once; a worker
                // that waits for its sign-in by itself is not read until it gave up.
                let prompt = if r.turn.signed_out {
                    Some(gitoodo_core::stall::StallCause::LoginPrompt)
                } else if r.turn.sign_in_held {
                    None
                } else {
                    (secs >= crate::dispatcher::PROMPT_SILENCE_TICKS && !r.info.idle)
                        .then(|| crate::dispatcher::screen_prompt(&r.worker))
                        .flatten()
                };
                SilentInfo {
                    issue: issue.clone(),
                    secs,
                    prompt,
                }
            })
            .collect();
        silent.sort_by(|a, b| a.issue.cmp(&b.issue));
        Reply::Report {
            exits,
            silent,
            providers: lock(&self.providers).clone(),
            ts: Some(run::rfc3339_ms(crate::run_trace::now_ms())),
            disk: lock(&self.disk).clone().map(|mut d| {
                self.clean.offer(&mut d);
                d
            }),
            logins: self.logins.held(),
            zone: jiff::tz::TimeZone::system().iana_name().map(str::to_owned),
            spend,
            billing: Some(billing),
            agents: lock(&self.offers).clone(),
        }
    }

    /// The spend of this machine's runs and its logins' billing for a report (#1859): the runs
    /// still going are read again once their sweep is due.
    fn spend_report(
        &self,
    ) -> (
        Vec<gitoodo_core::dispatcher_rpc::SpendReport>,
        Vec<gitoodo_core::agent_spend::billing::AgentBillingInfo>,
    ) {
        let now = crate::run_trace::now_ms();
        let running = lock(&self.workers)
            .iter()
            .map(|(issue, r)| {
                (
                    spend_book::run_name(issue, r.run_id.as_deref()),
                    r.cwd.clone(),
                )
            })
            .collect();
        self.spend.sweep(running, now);
        self.spend.report(now)
    }

    /// Claude Code's status line of the worker for `issue` reported `micros` as its session's
    /// cost so far (#1859).
    fn note_cost(&self, issue: &str, micros: u64) {
        let run = lock(&self.workers)
            .get(issue)
            .map(|r| spend_book::run_name(issue, r.run_id.as_deref()));
        if let Some(run) = run {
            self.spend.cost(&run, micros);
        }
    }

    /// The worker `run` of `issue` left the map: its last reading is taken (#1859).
    fn spend_ended(&self, issue: &str, run: &Running) {
        gitoodo_core::test_run::stop(issue);
        self.spend.ended(issue, run, crate::run_trace::now_ms());
    }

    /// Why a worker for `issue` cannot start here now: one runs already, or the disk is full.
    fn refuse_spawn(&self, issue: &str) -> Option<String> {
        if lock(&self.workers).contains_key(issue) {
            return Some(format!("{issue} already has a worker here"));
        }
        // A disk this full pauses the workers already here (#970); a new one would only wait.
        lock(&self.disk)
            .as_ref()
            .is_some_and(|d| d.level == gitoodo_core::hygiene::disk::Level::Critical)
            .then(|| "the disk of this machine is almost full; free up space there".to_owned())
    }

    /// A `Request::Spawn`: the sign-in check, then the worker.
    async fn start(self: Arc<Self>, request: Request) -> Reply {
        let issue = match &request {
            Request::Spawn { issue, .. } => issue.clone(),
            _ => String::new(),
        };
        let reply = match self.sign_in_before_start(request).await {
            Ok(request) => self.spawn(request),
            Err(message) => Reply::Error { message },
        };
        match &reply {
            Reply::Error { message } => tracing::warn!(
                event = "satellite.spawn_failed",
                issue = %issue,
                error = %message,
                "worker not started"
            ),
            _ => tracing::info!(
                event = "satellite.worker_started",
                issue = %issue,
                "worker started"
            ),
        }
        reply
    }

    /// The main computer's sign-ins sent with `Request::Logins` (#1259).
    fn take_logins(
        &self,
        grants: Vec<gitoodo_core::agent::login_transfer::Grant>,
        revoke: &[gitoodo_core::agent::AgentKind],
    ) -> Reply {
        use std::sync::atomic::Ordering;
        let reply = match self.logins.receive(grants, revoke) {
            Ok(()) => Reply::Ok,
            Err(message) => Reply::Error { message },
        };
        // Re-check revoked logins right away even when a restored backup has the same fingerprint.
        for agent in revoke {
            match agent {
                gitoodo_core::agent::AgentKind::ClaudeCode => {
                    self.usage_rechecks[0].store(true, Ordering::Release);
                }
                gitoodo_core::agent::AgentKind::Codex => {
                    self.usage_rechecks[1].store(true, Ordering::Release);
                }
                gitoodo_core::agent::AgentKind::Antigravity => {
                    self.usage_rechecks[2].store(true, Ordering::Release);
                }
                _ => {}
            }
        }
        // The next report tells whether workers use it.
        self.usage_wake.notify_one();
        reply
    }

    /// The sign-in check before a worker starts (#1259): the spawn with the variables a
    /// transferred sign-in adds, or the reason to refuse. A worker started through another
    /// program than the agent's own CLI needs no sign-in here.
    async fn sign_in_before_start(&self, mut request: Request) -> Result<Request, String> {
        let Request::Spawn {
            program,
            agent,
            env,
            ..
        } = &mut request
        else {
            return Ok(request);
        };
        let kind = agent.unwrap_or(gitoodo_core::agent::AgentKind::ClaudeCode);
        if agent.is_none() && !is_claude_program(program) {
            return Ok(request);
        }
        let cli = match agent_worker::resolve(kind) {
            agent_worker::WorkerLaunch::Ready { program } => Some(program),
            agent_worker::WorkerLaunch::Skip { .. } => None,
        };
        let extra = self.logins.before_start(kind, cli.as_deref()).await?;
        env.extend(extra);
        Ok(request)
    }

    /// A Codex worker failed: its login may have run out, so Codex' usage is read again now.
    /// A login already known signed out keeps `NotSignedIn` until the fresh query proves otherwise
    /// (#2434), instead of clearing back to unknown usage.
    fn codex_failed(&self) {
        self.codex_refresh
            .store(true, std::sync::atomic::Ordering::Release);
        for provider in lock(&self.providers)
            .iter_mut()
            .filter(|p| p.agent == gitoodo_core::agent::AgentKind::Codex)
        {
            if provider.usage.problem != Some(usage::Problem::NotSignedIn) {
                provider.usage = usage::Tracker::default().status(0);
            }
        }
        self.usage_wake.notify_one();
    }

    /// Notes the model group an Antigravity worker started with `args` uses, for the usage round.
    fn note_model(&self, agent: Option<gitoodo_core::agent::AgentKind>, args: &[String]) {
        if agent == Some(gitoodo_core::agent::AgentKind::Antigravity) {
            self.antigravity_third_party.store(
                gitoodo_core::antigravity_usage::third_party(model_arg(args)),
                std::sync::atomic::Ordering::Release,
            );
        }
    }

    /// The key of the worker `wanted` names in full or in short (`owner/repo#n`, `n`); `wanted`
    /// itself when none or several fit.
    fn attach_key(&self, wanted: String) -> String {
        let workers = lock(&self.workers);
        gitoodo_core::dispatcher_rpc::attach_key(&wanted, workers.keys().map(String::as_str))
            .unwrap_or(wanted)
    }

    /// The branch and base of `issue`'s worktree: a new run's (`prepare`, its pull request still
    /// to come), else the one noted for the issue.
    fn assign(
        &self,
        issue: &str,
        prepare: Option<&gitoodo_core::dispatcher_rpc::Prepare>,
        assignment: Option<(String, String)>,
    ) -> Option<(String, String)> {
        let assigned = prepare
            .map(|p| (p.branch.clone(), p.base.clone()))
            .or_else(|| lock(&self.assignments).get(issue).cloned())
            .or(assignment);
        if let Some(a) = &assigned {
            lock(&self.assignments).insert(issue.to_owned(), a.clone());
        }
        assigned
    }

    fn spawn(self: &Arc<Self>, request: Request) -> Reply {
        let Request::Spawn {
            issue,
            worker,
            program,
            args,
            cwd,
            mut env,
            assignment,
            prepare,
            agent,
            run_id,
            sub_agents,
            owner,
            resume,
        } = request
        else {
            return Reply::Error {
                message: "not a spawn request".into(),
            };
        };
        self.note_model(agent, &args);
        if let Some(message) = self.refuse_spawn(&issue) {
            return Reply::Error { message };
        }
        // Before the worktree: an agent missing here leaves nothing behind.
        let (program, clean_env) = match launch(program, agent, agent_worker::resolve) {
            Ok(found) => found,
            Err(message) => return Reply::Error { message },
        };
        let cwd = expand(&cwd);
        let assigned = self.assign(&issue, prepare.as_ref(), assignment);
        // The satellite's own steps of the run (#749), under the main host's run ID.
        let run = run_id.as_deref().map(|id| run::RunRef::new(id, &issue));
        let step = |name| run.clone().map(|r| run::Step::start(name, r));
        let refill = prepare.clone();
        if let Err(message) = self.worktree_for(&issue, &cwd, prepare, step) {
            return Reply::Error { message };
        }
        self.place_inputs(&cwd, &issue);
        let args = match resume {
            Some(r) => resumed_args(&issue, agent, &program, args, &cwd, r.since),
            None => args,
        };
        let mut args = unused_session(&issue, agent, &program, args, &cwd);
        env.push((SATELLITE_ENV.to_owned(), "1".to_owned()));
        add_run_id_env(&mut env, run_id.as_deref());
        add_worker_path(&mut env, &program);
        // A4: this machine's own run folder; the main host cannot name one here.
        env.extend(gitoodo_core::autoclean::run_tmp::env_for(&issue));
        // A5: leaner builds by this machine's own environment and cargo configuration.
        gitoodo_core::autoclean::lean_build::add_here(&mut env, &cwd);
        let carried = carry::apply(owner.as_deref(), agent, &program, &mut args, &mut env);
        // Last, so the guard's scripts come first on `PATH`, before carried tools too.
        crate::worker_broker::guard(&mut env);
        // A Pi worker runs behind its progress wrapper (#2477), as it does on the main host:
        // its print mode writes nothing until the turn ends; the wrapper streams the events.
        let (program, args) = if agent == Some(gitoodo_core::agent::AgentKind::Pi) {
            match crate::pi_run::wrap(&program, &args) {
                Ok(command) => command,
                Err(message) => return Reply::Error { message },
            }
        } else {
            (program, args)
        };
        let worktree = cwd.clone();
        let spec = SpawnSpec {
            program,
            args,
            cwd,
            env,
            clean_env,
            agent: None,
            transcript: run_id
                .as_deref()
                .and_then(crate::dispatcher::transcript_target),
        };
        let has_model = gitoodo_core::agent::machine_model::model_of(&spec.args).is_some();
        let spawning = step("worker.spawn");
        #[cfg(windows)]
        let spawned = PtyWorker::spawn_satellite(&spec);
        #[cfg(not(windows))]
        let spawned = PtyWorker::spawn(&spec);
        spawning.map(|s| s.result("spawn_failed", &spawned));
        let pty = match spawned {
            Ok(w) => Arc::new(w),
            Err(message) => return Reply::Error { message },
        };
        self.awake.worker_started();
        // The next start in this repository takes the spare made now (#1424).
        refill.iter().for_each(|p| refill_spare(p, &worktree));
        let started_ms = crate::run_trace::now_ms();
        self.spend.started(
            &spend_book::run_name(&issue, run_id.as_deref()),
            agent.unwrap_or(gitoodo_core::agent::AgentKind::ClaudeCode),
            owner.clone(),
            started_ms,
        );
        let info = WorkerInfo {
            model_choice: gitoodo_core::agent::issue_model::Choice::from_env(&spec.env),
            issue: issue.clone(),
            worker,
            host: "satellite".to_owned(),
            restarts: 0,
            agent: Some(agent.unwrap_or(gitoodo_core::agent::AgentKind::ClaudeCode)),
            started_at: Some(time::OffsetDateTime::now_utc().unix_timestamp()),
            ..WorkerInfo::default()
        };
        {
            let mut workers = lock(&self.workers);
            let mut deliveries = lock(&self.delivered);
            let status = deliveries.entry(issue.clone()).or_default();
            if status.run_id != run_id || (run_id.is_none() && refill.is_some()) {
                *status = DeliveryStatus {
                    run_id: run_id.clone(),
                    confirmed: false,
                };
            }
            workers.insert(
                issue.clone(),
                Running {
                    info,
                    worker: Arc::clone(&pty),
                    cwd: worktree,
                    assigned,
                    run_id: run_id.clone(),
                    sub_agents,
                    turn: turns::Turn::new(),
                    claimed_ms: mono_ms(),
                    owner,
                    needs: None,
                    resolved: None,
                },
            );
        }
        let state = Arc::clone(self);
        let mut exit = pty.watch_exit();
        tokio::spawn(async move {
            while exit.borrow().is_none() {
                if exit.changed().await.is_err() {
                    break;
                }
            }
            state.awake.worker_exited();
            let code = (*exit.borrow()).flatten();
            drop(carried);
            state.record_worker_exit(&pty, (issue, run_id), agent, has_model, started_ms, code);
        });
        Reply::Ok
    }

    fn record_worker_exit(
        &self,
        pty: &Arc<PtyWorker>,
        (issue, run_id): (String, Option<String>),
        agent: Option<gitoodo_core::agent::AgentKind>,
        has_model: bool,
        started_ms: i64,
        code: Option<u32>,
    ) {
        let mut map = lock(&self.workers);
        // A worker ended after an idle turn is reported once its work is saved (`end_idle`).
        if !map
            .get(&issue)
            .is_some_and(|r| Arc::ptr_eq(&r.worker, pty) && r.turn.ending.is_none())
        {
            return;
        }
        // After the turn that delivered a success.
        let delivered = lock(&self.delivered)
            .get(&issue)
            .is_some_and(|s| s.confirmed && s.run_id == run_id);
        let removed = map.remove(&issue);
        drop(map);
        if let Some(run) = &removed {
            self.spend_ended(&issue, run);
        }
        let used_tool = removed.as_ref().is_some_and(|r| r.turn.used_tool);
        let (code, needs, resolved) = exit_of(removed, code);
        let model_refused = exit_model_refused(
            pty,
            agent,
            code,
            has_model,
            used_tool,
            needs.is_some() || resolved.is_some(),
        );
        if agent == Some(gitoodo_core::agent::AgentKind::Codex) && code != Some(0) {
            self.codex_failed();
        }
        let at = crate::run_trace::now_ms();
        let error_line = (!delivered && needs.is_none() && resolved.is_none())
            .then(|| {
                fault::early_exit_line(
                    code,
                    at.saturating_sub(started_ms) / 1000,
                    &pty.subscribe().0,
                )
            })
            .flatten();
        tracing::info!(
            event = "satellite.worker_exit",
            issue = %issue,
            run_id = run_id.as_deref(),
            code,
            duration_ms = at.saturating_sub(started_ms),
            "worker ended"
        );
        lock(&self.exits).push(ExitInfo {
            delivered,
            model_refused,
            issue,
            code,
            run_id,
            at: Some(run::rfc3339_ms(at)),
            ended: None,
            needs,
            resolved,
            error_line,
        });
    }

    /// The worker's worktree before it starts: cut by a prepared start, else (a restart) the
    /// one it had. A restart whose worktree is gone (#1813) cuts it again from the last prepared
    /// start, or is refused as the issue's own fault, so the main host starts the issue afresh
    /// with `prepare` (`fault::issue_level`) instead of trying again here.
    fn worktree_for(
        &self,
        issue: &str,
        cwd: &std::path::Path,
        prepare: Option<gitoodo_core::dispatcher_rpc::Prepare>,
        step: impl Fn(&'static str) -> Option<run::Step>,
    ) -> Result<(), String> {
        if let Some(p) = prepare {
            prepare_worktree(&p, cwd, issue, step)?;
            lock(&self.prepared).insert(issue.to_owned(), p);
        } else if !cwd.is_dir() {
            let known = lock(&self.prepared).get(issue).cloned();
            rebuild_worktree(known.as_ref(), cwd, issue, step)?;
        }
        Ok(())
    }

    /// The exit of a worker ended after an idle turn, once its work was saved (`end_idle`):
    /// the run's entry goes and its exit record says why it ended.
    fn idle_exit(
        &self,
        issue: &str,
        worker: &Arc<PtyWorker>,
        code: Option<u32>,
        ended: gitoodo_core::dispatcher_rpc::RunEnding,
    ) {
        let mut map = lock(&self.workers);
        if !map
            .get(issue)
            .is_some_and(|r| Arc::ptr_eq(&r.worker, worker))
        {
            return;
        }
        let removed = map.remove(issue);
        drop(map);
        if let Some(run) = &removed {
            self.spend_ended(issue, run);
        }
        let run_id = removed.and_then(|r| r.run_id);
        tracing::info!(
            event = "satellite.worker_exit",
            issue = %issue,
            run_id = run_id.as_deref(),
            code,
            ended = ?ended,
            "worker ended after an idle turn"
        );
        lock(&self.exits).push(ExitInfo {
            delivered: false,
            model_refused: false,
            issue: issue.to_owned(),
            code,
            run_id,
            at: Some(run::rfc3339_ms(crate::run_trace::now_ms())),
            ended: Some(ended),
            needs: None,
            resolved: None,
            error_line: None,
        });
    }

    /// `gitoodo worker needs` of the worker of `issue`: noted for its exit report, then the
    /// worker is ended. The main host labels the issue and places it elsewhere.
    fn needs(&self, request: Request) -> Reply {
        let Request::Needs {
            issue,
            tools,
            reason,
            data,
            desktops,
            resource,
        } = request
        else {
            return Reply::Error {
                message: "not a hand-back".to_owned(),
            };
        };
        let issue = issue.as_str();
        let resource = match resource
            .map(|r| {
                gitoodo_core::resource_wait::parse_name(&r.name).map(|name| {
                    gitoodo_core::resource_wait::ResourceNeed {
                        name,
                        minutes: r.minutes.map(|m| {
                            m.clamp(
                                gitoodo_core::resource_wait::MIN_MINUTES,
                                gitoodo_core::resource_wait::MAX_MINUTES,
                            )
                        }),
                    }
                })
            })
            .transpose()
        {
            Ok(resource) => resource,
            Err(message) => return Reply::Error { message },
        };
        let parsed = if resource.is_some() {
            // A wait for a shared resource names nothing else.
            Ok((Vec::new(), Vec::new(), Vec::new()))
        } else if !desktops.is_empty() {
            gitoodo_core::desktop_turn::parse_needed(&desktops.join(","))
                .map(|d| (Vec::new(), Vec::new(), d))
        } else if data.is_empty() {
            gitoodo_core::machine_tools::parse(&tools.join(","))
                .map(|t| (t, Vec::new(), Vec::new()))
        } else {
            gitoodo_core::inputs::parse_data(&data.join(",")).map(|d| (Vec::new(), d, Vec::new()))
        };
        let (tools, data, desktops) = match parsed {
            Ok(parsed) => parsed,
            Err(message) => return Reply::Error { message },
        };
        let reason: String = reason
            .chars()
            .take(gitoodo_core::machine_tools::MAX_REASON)
            .collect();
        let mut map = lock(&self.workers);
        let Some(run) = map.get_mut(issue) else {
            return Reply::Error {
                message: format!("no running worker for {issue}"),
            };
        };
        if let Some(resource) = &resource {
            tracing::info!(event = "satellite.needs_resource", issue = %issue, resource = %resource.name, minutes = ?resource.minutes, "the worker waits for a shared resource someone else holds; it ends and the main host holds the issue");
        } else {
            tracing::info!(event = "satellite.needs_tools", issue = %issue, tools = ?tools, data = data.len(), desktops = ?desktops, "the worker needs commands, local files or test desktops this machine lacks");
        }
        run.needs = Some(gitoodo_core::dispatcher_rpc::ToolNeed {
            tools,
            reason,
            data,
            desktops,
            resource,
        });
        let worker = Arc::clone(&run.worker);
        drop(map);
        // Ended after the reply is out, so the worker reads it first.
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(2)).await;
            worker.kill();
        });
        Reply::Ok
    }

    /// `gitoodo worker resolved` of the resolver run of `issue`: noted for its exit report,
    /// then the run is ended. The main host records the outcome.
    /// [`Request::Resolved`]: the resolver run of its issue reported its outcome.
    fn resolved(&self, request: Request) -> Reply {
        let Request::Resolved {
            issue,
            reason,
            requeue,
            obsolete,
        } = request
        else {
            return Reply::Error {
                message: "not a resolver outcome".to_owned(),
            };
        };
        let issue = issue.as_str();
        let reason: String = reason
            .chars()
            .take(2 * gitoodo_core::resolver::MAX_REASON_CHARS)
            .collect();
        let mut map = lock(&self.workers);
        let Some(run) = map.get_mut(issue) else {
            return Reply::Error {
                message: format!("no running worker for {issue}"),
            };
        };
        tracing::info!(event = "satellite.resolved", issue = %issue, requeue, "the resolver run reported its outcome");
        run.resolved = Some(gitoodo_core::dispatcher_rpc::ResolverReport {
            reason,
            requeue,
            obsolete,
        });
        let worker = Arc::clone(&run.worker);
        drop(map);
        // Ended after the reply is out, so the run reads it first.
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(2)).await;
            worker.kill();
        });
        Reply::Ok
    }

    /// Asks the main host for the assigned context of a worker running here: the satellite
    /// holds no forge token.
    async fn context(&self, issue: String, refs: Option<Vec<String>>) -> Reply {
        let error = |message: &str| Reply::Error {
            message: message.to_owned(),
        };
        if !lock(&self.workers).contains_key(&issue) {
            return error("no worker runs here for this issue");
        }
        let Some(tx) = lock(&self.subscriber).clone() else {
            return error("the main host is not connected; try again later");
        };
        if let Some(refs) = &refs
            && let Err(message) = crate::mcp::validate_read(refs)
        {
            return Reply::Error { message };
        }
        let id = {
            let mut n = lock(&self.next_ask);
            *n += 1;
            *n
        };
        let (done_tx, done_rx) = oneshot::channel();
        lock(&self.pending).insert(id, done_tx);
        let read = refs.is_some();
        let forward = match refs {
            Some(refs) => Reply::ReadForward { id, issue, refs },
            None => Reply::ContextForward {
                id,
                issue,
                files: true,
            },
        };
        if tx.send(forward).is_err() {
            lock(&self.pending).remove(&id);
            return error("the main host is not connected; try again later");
        }
        let result = tokio::time::timeout(CONTEXT_TIMEOUT, done_rx).await;
        lock(&self.pending).remove(&id);
        match result {
            Ok(Ok(Ok(context))) => Reply::Context {
                context: if read {
                    context
                } else {
                    crate::issue_files::save_inline(&context)
                },
            },
            Ok(Ok(Err(message))) => Reply::Error { message },
            _ => error("the main host did not send the context; try again later"),
        }
    }

    /// `gitoodo worker close` of the worker of `issue` (#1816, #1880): the main host checks the
    /// umbrella against the lease and its children, or that the run changes no file, and closes
    /// it with its token. The main host sends the fresh base for this machine to compare with
    /// the worktree. Once closed, the worker
    /// is ended after the reply is out and leaves no exit record: the main host ends the run as
    /// `closed` itself. A refusal keeps the worker running, so it can do what the reason says.
    async fn close(&self, issue: String, summary: String, already_delivered: bool) -> Reply {
        let error = |message: &str| Reply::Error {
            message: message.to_owned(),
        };
        if !lock(&self.workers).contains_key(&issue) {
            return error("no worker runs here for this issue");
        }
        let Some(tx) = lock(&self.subscriber).clone() else {
            return error("the main host is not connected; try `gitoodo worker close` again later");
        };
        let id = {
            let mut n = lock(&self.next_ask);
            *n += 1;
            *n
        };
        let (done_tx, done_rx) = oneshot::channel();
        lock(&self.pending).insert(id, done_tx);
        let forward = Reply::CloseForward {
            id,
            issue: issue.clone(),
            summary,
            already_delivered,
        };
        if tx.send(forward).is_err() {
            lock(&self.pending).remove(&id);
            return error("the main host is not connected; try `gitoodo worker close` again later");
        }
        let result = tokio::time::timeout(CLOSE_TIMEOUT, done_rx).await;
        lock(&self.pending).remove(&id);
        match result {
            Ok(Ok(Ok(message))) => {
                tracing::info!(event = "satellite.issue_closed", issue = %issue, "the main host closed the issue");
                let removed = lock(&self.workers).remove(&issue);
                if let Some(run) = removed {
                    self.spend_ended(&issue, &run);
                    // Ended after the reply is out, so the worker reads it first.
                    tokio::spawn(async move {
                        tokio::time::sleep(Duration::from_secs(2)).await;
                        run.worker.kill();
                    });
                }
                Reply::Delivered { message }
            }
            Ok(Ok(Err(message))) => Reply::Error { message },
            _ => error("the main host did not confirm the close; try again later"),
        }
    }

    async fn close_check(&self, issue: &str, base_head: String) -> Reply {
        let cwd = lock(&self.workers).get(issue).map(|run| run.cwd.clone());
        let Some(cwd) = cwd else {
            return Reply::Error {
                message: "no worker runs here for this issue".into(),
            };
        };
        match crate::worker_broker::close_worktree_changes(&cwd, base_head).await {
            Ok(changed) => Reply::CloseChecked { changed },
            Err(message) => Reply::Error { message },
        }
    }

    /// `gitoodo worker input` of the worker of `issue`: asks the main host for the local input
    /// `path`, which sends it over a connection of its own into staging, then places it in the
    /// worker's worktree.
    async fn input(&self, issue: String, path: String) -> Reply {
        let error = |message: &str| Reply::Error {
            message: message.to_owned(),
        };
        let Some(cwd) = lock(&self.workers).get(&issue).map(|r| r.cwd.clone()) else {
            return error("no worker runs here for this issue");
        };
        let Some(tx) = lock(&self.subscriber).clone() else {
            return error("the main host is not connected; try `gitoodo worker input` again later");
        };
        let id = {
            let mut n = lock(&self.next_ask);
            *n += 1;
            *n
        };
        let (done_tx, done_rx) = oneshot::channel();
        lock(&self.pending).insert(id, done_tx);
        let forward = Reply::InputForward {
            id,
            issue: issue.clone(),
            cwd: cwd.display().to_string(),
            path,
        };
        if tx.send(forward).is_err() {
            lock(&self.pending).remove(&id);
            return error("the main host is not connected; try `gitoodo worker input` again later");
        }
        let result = tokio::time::timeout(INPUT_TIMEOUT, done_rx).await;
        lock(&self.pending).remove(&id);
        match result {
            Ok(Ok(Ok(message))) => {
                self.place_inputs(&cwd, &issue);
                Reply::Delivered { message }
            }
            Ok(Ok(Err(message))) => Reply::Error { message },
            _ => error("the main host did not send the input; try again later"),
        }
    }

    async fn memory(
        &self,
        issue: String,
        memory: gitoodo_core::memory::learn::WorkerMemory,
    ) -> Reply {
        let error = |message: &str| Reply::Error {
            message: message.to_owned(),
        };
        if !lock(&self.workers).contains_key(&issue) {
            return error("no worker runs here for this issue");
        };
        let Some(tx) = lock(&self.subscriber).clone() else {
            return error("the main host is not connected; try `the memory command` again later");
        };
        let id = {
            let mut n = lock(&self.next_ask);
            *n += 1;
            *n
        };
        let (done_tx, done_rx) = oneshot::channel();
        lock(&self.pending).insert(id, done_tx);
        let forward = Reply::MemoryForward { id, issue, memory };
        if tx.send(forward).is_err() {
            lock(&self.pending).remove(&id);
            return error("the main host is not connected; try `the memory command` again later");
        }
        let result = tokio::time::timeout(INPUT_TIMEOUT, done_rx).await;
        lock(&self.pending).remove(&id);
        match result {
            Ok(Ok(Ok(message))) => Reply::Delivered { message },
            Ok(Ok(Err(message))) => Reply::Error { message },
            _ => error("the main host did not answer the memory request; try again later"),
        }
    }

    /// A request of a worker on this machine (`gitoodo ask`, `gitoodo worker …`).
    async fn worker_request(&self, request: Request) -> Reply {
        match request {
            Request::Ask { issue, block } => self.ask(issue, block).await,
            Request::Context { issue } => self.context(issue, None).await,
            Request::Read { issue, refs } => self.context(issue, Some(refs)).await,
            Request::Close {
                issue,
                summary,
                already_delivered,
            } => self.close(issue, summary, already_delivered).await,
            request @ Request::Needs { .. } => self.needs(request),
            Request::Memory { issue, memory } => self.memory(issue, memory).await,
            Request::Input { issue, path } => self.input(issue, path).await,
            Request::TestRun {
                issue,
                commit,
                stop,
            } => self.test_run(issue, commit, stop).await,
            request @ Request::Resolved { .. } => self.resolved(request),
            request => self.forward(request).await,
        }
    }

    /// `gitoodo worker follow-up|split|blocked` of the worker of `issue`: only the main host can
    /// write to the forge, so the request goes out on its subscription ([`Forwarded::reply`]) and
    /// its answer comes back as is: a fixed text or the worker's own input, never a forge error.
    /// A split or a recorded dependency ends the worker after the reply is out and leaves no
    /// exit record: the main host ends the run itself. A refusal keeps the worker running, so it
    /// can do what the reason says. An older main host that does not know the request drops
    /// the subscription; the worker reads that, with what to do instead.
    async fn forward(&self, request: Request) -> Reply {
        let error = |message: String| Reply::Error { message };
        let Some((issue, forwarded)) = Forwarded::of_request(request) else {
            return error("unexpected request".to_owned());
        };
        let command = forwarded.command();
        if !lock(&self.workers).contains_key(&issue) {
            return error("no worker runs here for this issue".to_owned());
        }
        let Some(tx) = lock(&self.subscriber).clone() else {
            return error(format!(
                "the main host is not connected; try `gitoodo worker {command}` again later"
            ));
        };
        let id = {
            let mut n = lock(&self.next_ask);
            *n += 1;
            *n
        };
        let (done_tx, done_rx) = oneshot::channel();
        lock(&self.pending).insert(id, done_tx);
        let ends = forwarded.ends();
        let fallback = forwarded.fallback();
        if tx.send(forwarded.reply(id, issue.clone())).is_err() {
            lock(&self.pending).remove(&id);
            return error(format!(
                "the main host is not connected; try `gitoodo worker {command}` again later"
            ));
        }
        let result = tokio::select! {
            result = tokio::time::timeout(FORWARD_TIMEOUT, done_rx) => result.ok(),
            // An older main host cannot read the request and drops the subscription.
            () = tx.closed() => None,
        };
        lock(&self.pending).remove(&id);
        match result {
            Some(Ok(Ok(message))) => {
                if ends {
                    tracing::info!(event = "satellite.worker_ended_by_main_host", issue = %issue, command, "the main host carried out the worker's request; the worker ends");
                    let removed = lock(&self.workers).remove(&issue);
                    if let Some(run) = removed {
                        self.spend_ended(&issue, &run);
                        // Ended after the reply is out, so the worker reads it first.
                        tokio::spawn(async move {
                            tokio::time::sleep(Duration::from_secs(2)).await;
                            run.worker.kill();
                        });
                    }
                }
                Reply::Delivered { message }
            }
            Some(Ok(Err(message))) => Reply::Error { message },
            _ => error(format!(
                "the main host did not answer `gitoodo worker {command}`; try again later. If it \
                 runs an older Gitoodo, it cannot do this for worker machines yet: {fallback}"
            )),
        }
    }

    /// `gitoodo worker test-run` of the worker of `issue` (#2083): resolves the commit in its
    /// worktree, asks the main host for the approval and the test account, then builds and starts
    /// the run here. `stop` ends it. The token stays with this service and the run's processes.
    async fn test_run(&self, issue: String, commit: String, stop: bool) -> Reply {
        let error = |message: &str| Reply::Error {
            message: message.to_owned(),
        };
        if stop {
            return Reply::Delivered {
                message: crate::test_run_cmd::stop_here(&issue),
            };
        }
        let Some((cwd, worker)) = lock(&self.workers)
            .get(&issue)
            .map(|r| (r.cwd.clone(), Arc::clone(&r.worker)))
        else {
            return error("no worker runs here for this issue");
        };
        let commit = match crate::test_run_cmd::resolve_commit(&cwd, &commit).await {
            Ok(commit) => commit,
            Err(message) => return Reply::Error { message },
        };
        let Some(tx) = lock(&self.subscriber).clone() else {
            return error(
                "the main host is not connected; try `gitoodo worker test-run` again later",
            );
        };
        let id = {
            let mut n = lock(&self.next_ask);
            *n += 1;
            *n
        };
        let (done_tx, done_rx) = oneshot::channel();
        lock(&self.pending_test_runs).insert(id, done_tx);
        let forward = Reply::TestRunForward {
            id,
            issue: issue.clone(),
            commit: commit.clone(),
        };
        if tx.send(forward).is_err() {
            lock(&self.pending_test_runs).remove(&id);
            return error(
                "the main host is not connected; try `gitoodo worker test-run` again later",
            );
        }
        let result = tokio::time::timeout(TEST_RUN_TIMEOUT, done_rx).await;
        lock(&self.pending_test_runs).remove(&id);
        let grant = match result {
            Ok(Ok(Ok(grant))) => grant,
            Ok(Ok(Err(message))) => return Reply::Error { message },
            _ => return error("the main host did not answer the test run; try again later"),
        };
        let workers = lock(&self.workers);
        if !workers
            .get(&issue)
            .is_some_and(|r| Arc::ptr_eq(&r.worker, &worker))
        {
            return error("the worker ended before the test run could start");
        }
        match crate::test_run_cmd::start_here(&issue, &cwd, &commit, grant) {
            Ok(message) => Reply::Delivered { message },
            Err(message) => Reply::Error { message },
        }
    }

    fn kill(&self, issue: &str) -> Reply {
        let removed = lock(&self.workers).remove(issue);
        match removed {
            Some(r) => {
                r.worker.kill();
                self.spend_ended(issue, &r);
                Reply::Ok
            }
            None => Reply::Error {
                message: format!("no running worker for {issue}"),
            },
        }
    }

    /// Forwards a question to the main host and parks the worker once it was posted.
    async fn ask(&self, issue: String, block: String) -> Reply {
        let Some(tx) = lock(&self.subscriber).clone() else {
            return Reply::Error {
                message: "the main host is not connected; the question was not posted".into(),
            };
        };
        let id = {
            let mut n = lock(&self.next_ask);
            *n += 1;
            *n
        };
        let (done_tx, done_rx) = oneshot::channel();
        lock(&self.pending).insert(id, done_tx);
        if tx
            .send(Reply::AskForward {
                id,
                issue: issue.clone(),
                block,
            })
            .is_err()
        {
            lock(&self.pending).remove(&id);
            return Reply::Error {
                message: "the main host is not connected; the question was not posted".into(),
            };
        }
        let result = tokio::time::timeout(ASK_TIMEOUT, done_rx).await;
        lock(&self.pending).remove(&id);
        match result {
            Ok(Ok(Ok(_))) => {
                let _ = self.kill(&issue);
                Reply::Ok
            }
            Ok(Ok(Err(message))) => Reply::Error { message },
            _ => Reply::Error {
                message: "the main host did not confirm the question".into(),
            },
        }
    }

    async fn deliver_request(&self, request: Request) -> Reply {
        let Request::Deliver {
            issue,
            pr,
            title,
            body,
            replace,
            replies,
            run_id,
        } = request
        else {
            return Reply::Error {
                message: "not a delivery request".into(),
            };
        };
        self.deliver(issue, (pr, replace), (title, body), replies, run_id)
            .await
    }

    fn confirm_delivery(&self, issue: &str, run_id: Option<&str>, worker: &Arc<PtyWorker>) {
        let workers = lock(&self.workers);
        if run_id.is_none()
            && !workers
                .get(issue)
                .is_some_and(|r| Arc::ptr_eq(&r.worker, worker))
        {
            return;
        }
        if let Some(status) = lock(&self.delivered).get_mut(issue)
            && status.run_id.as_deref() == run_id
        {
            status.confirmed = true;
        }
    }

    /// Bundles the worker's commits beyond its base and has the main host push them and open the
    /// pull request (#582). The worker keeps running on any failure, so it can try again; the
    /// satellite never holds a forge token.
    async fn deliver(
        &self,
        issue: String,
        (pr, replace): (bool, bool),
        (title, body): (Option<String>, Option<String>),
        replies: Option<String>,
        caller_run_id: Option<String>,
    ) -> Reply {
        let error = |message: &str| Reply::Error {
            message: message.to_owned(),
        };
        let key = issue.clone();
        let found = lock(&self.workers).get(&issue).map(|r| {
            (
                r.cwd.clone(),
                r.assigned.clone(),
                r.run_id.clone(),
                Arc::clone(&r.worker),
            )
        });
        let Some((cwd, Some((branch, base)), active_run_id, worker)) = found else {
            return error("this worker has no assigned branch here to deliver");
        };
        // A late request from an earlier attempt must never receive the successor's run_id (#2345).
        let run_id = match (&active_run_id, caller_run_id) {
            (Some(active), Some(caller)) if caller == *active => Some(caller),
            (Some(_), None) => {
                return error(
                    "delivery refused: the worker CLI must send its run ID; update gitoodo on the worker machine",
                );
            }
            (Some(_), Some(_)) => {
                return error(
                    "this run no longer owns the issue here; another run has taken over, delivery \
                     refused",
                );
            }
            (None, caller) => caller,
        };
        // The bundle holds only commits: a pull request would lack what is not committed, like
        // on the main host (#2634), so the worker is told to commit it first.
        if pr && let Err(e) = gitoodo_core::worker_pr::ensure_committed(&cwd).await {
            return error(&crate::worker_cmd::pr_failure(e));
        }
        let Some(tx) = lock(&self.subscriber).clone() else {
            return error("the main host is not connected; nothing was delivered, try again later");
        };
        let bundle = match make_bundle(&cwd, &branch, &base).await {
            Ok(bytes) => bytes,
            Err(message) => return Reply::Error { message },
        };
        let replaces =
            gitoodo_core::token_git::resolve_in(&cwd, &format!("refs/remotes/origin/{branch}"))
                .await
                .ok();
        if !lock(&self.workers)
            .get(&issue)
            .is_some_and(|r| Arc::ptr_eq(&r.worker, &worker))
        {
            return error("the worker ended before the delivery could be sent");
        }
        let id = {
            let mut n = lock(&self.next_ask);
            *n += 1;
            *n
        };
        let (done_tx, done_rx) = oneshot::channel();
        lock(&self.pending).insert(id, done_tx);
        let forward = Reply::DeliverForward {
            id,
            issue,
            branch,
            pr,
            title,
            body,
            bundle: base64::Engine::encode(&base64::engine::general_purpose::STANDARD, bundle),
            replaces,
            replace,
            replies,
            run_id,
        };
        if tx.send(forward).is_err() {
            lock(&self.pending).remove(&id);
            return error("the main host is not connected; nothing was delivered, try again later");
        }
        let result = tokio::time::timeout(DELIVER_TIMEOUT, done_rx).await;
        lock(&self.pending).remove(&id);
        match result {
            Ok(Ok(Ok(message))) => {
                if pr {
                    self.confirm_delivery(&key, active_run_id.as_deref(), &worker);
                }
                Reply::Delivered { message }
            }
            Ok(Ok(Err(message))) => Reply::Error { message },
            _ => {
                error("the main host did not confirm the delivery; check the issue before retrying")
            }
        }
    }

    /// Tells the subscribed main host that this computer woke or joined a network (#2541), so it
    /// looks at it again now. A main host that did not ask for it hears nothing.
    fn rejoin(&self, reason: gitoodo_core::rejoin::Reason) {
        tracing::info!(
            event = "satellite.rejoin",
            reason = reason.as_str(),
            "this computer woke or joined a network; telling the main host"
        );
        if let Some(tx) = lock(&self.rejoin_to).as_ref() {
            let _ = tx.send(Reply::Rejoin { reason });
        }
    }

    /// A subscription: forwards asks and deliveries out, takes their `...Done` lines in.
    async fn subscribe<R, W>(&self, mut reader: BufReader<R>, mut write: W, rejoin: bool)
    where
        R: AsyncRead + Unpin,
        W: AsyncWrite + Unpin,
    {
        let (tx, mut rx) = mpsc::unbounded_channel();
        *lock(&self.subscriber) = Some(tx.clone());
        *lock(&self.rejoin_to) = rejoin.then(|| tx.clone());
        if write_message(&mut write, &Reply::Ok).await.is_err() {
            return;
        }
        // A sign of life a minute: the bridge of a live subscription never idles out, and a gone
        // main host shows as a failed write instead of a silent pipe.
        let mut alive = tokio::time::interval(SUBSCRIPTION_ALIVE);
        alive.tick().await;
        let send = async {
            loop {
                let reply = tokio::select! {
                    _ = alive.tick() => Reply::Ok,
                    out = rx.recv() => match out {
                        Some(reply) => reply,
                        None => break,
                    },
                };
                if write_message(&mut write, &reply).await.is_err() {
                    break;
                }
            }
        };
        // Keep reading the same frame while concurrent workers send more forwards.
        let receive = async {
            loop {
                match read_message::<Request, _>(&mut reader, MAX_FORWARDED as u64 + MAX_REQUEST)
                    .await
                {
                    Ok(Some(Request::AskDone { id, error })) => {
                        if let Some(done) = lock(&self.pending).remove(&id) {
                            let _ = done.send(error.map_or(Ok(String::new()), Err));
                        }
                    }
                    Ok(Some(Request::TestRunDone { id, grant, error })) => {
                        if let Some(done) = lock(&self.pending_test_runs).remove(&id) {
                            let result = match (grant, error) {
                                (_, Some(error)) => Err(error),
                                (Some(grant), None) => Ok(grant),
                                (None, None) => {
                                    Err("the main host sent no test account".to_owned())
                                }
                            };
                            let _ = done.send(result);
                        }
                    }
                    Ok(Some(
                        Request::DeliverDone { id, message, error }
                        | Request::MemoryDone { id, message, error }
                        | Request::InputDone { id, message, error }
                        | Request::CloseDone { id, message, error }
                        | Request::ForwardDone { id, message, error }
                        | Request::ReadDone {
                            id,
                            context: message,
                            error,
                        }
                        | Request::ContextDone {
                            id,
                            context: message,
                            error,
                        },
                    )) => {
                        if let Some(done) = lock(&self.pending).remove(&id) {
                            let _ = done.send(error.map_or(Ok(message.unwrap_or_default()), Err));
                        }
                    }
                    Ok(Some(_)) => {}
                    Ok(None) | Err(_) => break,
                }
            }
        };
        tokio::select! { () = send => {}, () = receive => {} }
        for held in [&self.subscriber, &self.rejoin_to] {
            let mut sub = lock(held);
            if sub.as_ref().is_some_and(|s| s.same_channel(&tx)) {
                *sub = None;
            }
        }
    }
}

/// Tells a subscribed main host when this computer woke or joined a network (#2541).
async fn watch_rejoin(state: Arc<State>) {
    gitoodo_core::rejoin::watch(|reason| state.rejoin(reason)).await;
}

/// Cuts the worktree of a restart again (#1813): the cleanup removed it while the worker was
/// ended. It comes from the last prepared start's copy, branch and base, without a fetch: the
/// branch as it is here, else a new one from the base this copy has. `Err` (no prepared start
/// since the service started, the copy gone, git failing) names the worktree as unavailable,
/// which the main host takes as the issue's own fault: it starts the issue afresh with
/// `prepare`, once, and the machine keeps starting workers.
fn rebuild_worktree(
    known: Option<&gitoodo_core::dispatcher_rpc::Prepare>,
    cwd: &std::path::Path,
    issue: &str,
    step: impl Fn(&'static str) -> Option<run::Step>,
) -> Result<(), String> {
    let unavailable = |why: &str| {
        format!(
            "worker worktree is unavailable: {} is gone and {why}; the issue starts afresh",
            cwd.display()
        )
    };
    let Some(p) = known else {
        return Err(unavailable("this machine knows no start to cut it from"));
    };
    let clone = expand(&p.clone);
    if !matches!(
        gitoodo_core::repo_clone::inspect(&clone),
        gitoodo_core::repo_clone::Folder::Repo { .. }
    ) {
        return Err(unavailable("the copy of the repository is gone too"));
    }
    let creating = step("worktree.create");
    // The removed folder may still be registered.
    let _ = std::process::Command::new("git")
        .arg("-C")
        .arg(&clone)
        .args(["worktree", "prune"])
        .output();
    let created = gitoodo_core::orchestration::dispatch::worktree::create(
        &clone, cwd, &p.branch, &p.base, false,
    )
    .map_err(|e| unavailable(&format!("cutting it again failed ({e})")))
    .and_then(|()| {
        if cwd.is_dir() {
            Ok(())
        } else {
            Err(unavailable("cutting it again left no folder"))
        }
    });
    creating.map(|s| s.result("worktree_failed", &created));
    created?;
    tracing::warn!(event = "satellite.worktree_rebuilt", issue = %issue, branch = %p.branch, path = %cwd.display(), "the worker's worktree was gone before its restart; cut again from its branch");
    hygiene::mark(cwd, issue, &p.branch);
    Ok(())
}

/// The satellite's own copy (cloned on first use) and the worker's worktree in it (#965). `Err`
/// is the token-free reason, `checkout:` or `worktree:` first.
fn prepare_worktree(
    p: &gitoodo_core::dispatcher_rpc::Prepare,
    cwd: &std::path::Path,
    issue: &str,
    step: impl Fn(&'static str) -> Option<run::Step>,
) -> Result<(), String> {
    let clone = expand(&p.clone);
    let copying = step("clone.ensure");
    // A copy the main host has just sent needs no forge access here (#965); otherwise (older
    // main hosts) this machine clones and fetches with its own git access.
    let copied = if p.synced {
        synced_copy(&clone, &p.branch, issue)
    } else {
        ensure_copy(&clone, p.origin.as_deref())
    };
    copying.map(|s| s.result("clone_failed", &copied));
    copied?;
    let creating = step("worktree.create");
    // A sent copy is complete: the clone's spare worktree becomes this one (#1424), else it is
    // cut with a checkout of every file.
    if p.synced && take_spare(&clone, cwd, &p.branch, &p.base) {
        tracing::info!(event = "satellite.spare_taken", issue = %issue, path = %cwd.display(), "the worktree came from the clone's spare worktree");
    }
    let created = gitoodo_core::orchestration::dispatch::worktree::create(
        &clone, cwd, &p.branch, &p.base, !p.synced,
    )
    .map_err(|e| format!("worktree: {e}"))
    .and_then(|()| {
        // A worktree kept from an earlier run follows the forge's branch too.
        if p.synced && gitoodo_core::satellite_copy::catch_up(cwd, &p.branch)? {
            tracing::info!(event = "satellite.worktree_caught_up", issue = %issue, branch = %p.branch, "the kept worktree now holds the branch as the forge has it");
        }
        Ok(())
    });
    creating.map(|s| s.result("worktree_failed", &created));
    created?;
    hygiene::mark(cwd, issue, &p.branch);
    Ok(())
}

/// Takes the clone's spare worktree for `cwd` (#1424); `false` when it has none to give.
fn take_spare(clone: &std::path::Path, cwd: &std::path::Path, branch: &str, base: &str) -> bool {
    use gitoodo_core::orchestration::dispatch::worktree;
    worktree::spare_path(cwd).is_some_and(|spare| {
        !cwd.exists() && worktree::take_spare(clone, &spare, cwd, branch, base)
    })
}

/// Makes the clone's next spare worktree beside `cwd` in the background (#1424), after a start
/// from a sent copy: the next start in this repository then needs no full checkout. A partial
/// copy (from an older build) gets none, its checkout would need the forge.
fn refill_spare(p: &gitoodo_core::dispatcher_rpc::Prepare, cwd: &std::path::Path) {
    use gitoodo_core::orchestration::dispatch::worktree;
    let clone = expand(&p.clone);
    let (Some(spare), true) = (worktree::spare_path(cwd), p.synced) else {
        return;
    };
    let base = p.base.clone();
    tokio::task::spawn_blocking(move || {
        if spare.exists() || gitoodo_core::satellite_copy::is_partial(&clone) {
            return;
        }
        let started = std::time::Instant::now();
        match worktree::make_spare(&clone, &spare, &base) {
            Ok(true) => {
                tracing::info!(event = "satellite.spare_made", path = %spare.display(), duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX), "spare worktree ready for the next start");
            }
            Ok(false) => {}
            Err(e) => {
                tracing::warn!(event = "satellite.spare_failed", path = %spare.display(), error = %e, "no spare worktree; the next start checks out every file");
            }
        }
    });
}

/// The copy the main host sent just before the spawn: it must be there, and a worker branch the
/// forge already has becomes the local branch, so a restarted worker goes on with its pushed work
/// (`satellite_copy::adopt_branch`).
fn synced_copy(clone: &std::path::Path, branch: &str, issue: &str) -> Result<(), String> {
    use gitoodo_core::repo_clone::{Folder, inspect};
    use gitoodo_core::satellite_copy::{Adopted, adopt_branch};
    if !matches!(inspect(clone), Folder::Repo { .. }) {
        return Err(format!(
            "checkout: the copy at {} is missing although the main host sent it",
            clone.display()
        ));
    }
    if let Adopted::Replaced { kept } = adopt_branch(clone, branch)? {
        tracing::warn!(event = "satellite.branch_kept", issue = %issue, branch = %branch, kept = %kept, "the branch here had commits the forge's branch lacks; the worker goes on with the forge's branch, the old commits stay kept");
    }
    Ok(())
}

/// Ensures `GITOODO_RUN_ID` is present in the worker's environment whenever `run_id` is set (#2345).
fn add_run_id_env(env: &mut Vec<(String, String)>, run_id: Option<&str>) {
    if let Some(id) = run_id.filter(|id| !id.is_empty())
        && !env
            .iter()
            .any(|(k, _)| k == gitoodo_core::logging::run::RUN_ID_ENV)
    {
        env.push((
            gitoodo_core::logging::run::RUN_ID_ENV.to_owned(),
            id.to_owned(),
        ));
    }
}

/// A service started by a non-interactive ssh has only the system folders on its `PATH`: the
/// worker gets the agent's folder, the login shell's and the known install folders, like a worker
/// on the main host (`gitoodo`, `node` and the agent in `~/.local/bin`, #965).
fn add_worker_path(env: &mut Vec<(String, String)>, program: &str) {
    if env.iter().any(|(k, _)| k == "PATH") {
        return;
    }
    if let Some(path) = gitoodo_core::agent::detect::worker_path_here(program) {
        env.push(("PATH".to_owned(), path));
    }
}

/// How often a quiet subscription sends a sign of life (see [`BRIDGE_IDLE`]).
const SUBSCRIPTION_ALIVE: Duration = Duration::from_secs(60);

/// The commits of `branch` beyond `origin/<base>` as a git bundle. Uncommitted work is not part of
/// it; an empty branch is refused with a readable reason. The `Err` text carries no secrets.
pub(super) async fn make_bundle(
    cwd: &std::path::Path,
    branch: &str,
    base: &str,
) -> Result<Vec<u8>, String> {
    let out = tokio::process::Command::new("git")
        .arg("-C")
        .arg(cwd)
        .args(["bundle", "create", "-"])
        .arg(format!("refs/heads/{branch}"))
        .arg(format!("^origin/{base}"))
        // The refusal below is recognised by git's English text; a translated git would hide it.
        .env("LC_ALL", "C")
        .env_remove("LANGUAGE")
        .stdin(std::process::Stdio::null())
        .output()
        .await
        .map_err(|e| format!("cannot run git: {e}"))?;
    if !out.status.success() {
        let text = String::from_utf8_lossy(&out.stderr);
        return Err(if text.contains("empty bundle") {
            format!("{branch} has no commits beyond origin/{base}; commit the work first")
        } else {
            format!(
                "cannot bundle {branch}: {}",
                text.lines().next().unwrap_or_default()
            )
        });
    }
    if out.stdout.len() > MAX_BUNDLE {
        return Err(format!(
            "the new commits of {branch} are larger than {} MiB; deliver a smaller change",
            MAX_BUNDLE / (1024 * 1024)
        ));
    }
    Ok(out.stdout)
}

/// Brings the worktree's branch up to date with its base and pushes it (#391). The satellite holds
/// no token: fetch and push go to `origin` with whatever git credentials this host has, so no
/// extra forge permission is needed beyond what the satellite already uses to clone and fetch. A
/// missing or refused credential comes back as a readable reason for the main host's run log.
async fn update_branch(
    cwd: &str,
    base: &str,
    branch: &str,
    expected_head: &str,
    kind: gitoodo_core::orchestration::dispatch::merge::UpdateKind,
    via_host: bool,
) -> Reply {
    use gitoodo_core::orchestration::dispatch::update::{Access, BranchUpdate, update_branch_with};
    let dir = expand(cwd);
    let update = BranchUpdate {
        dir: &dir,
        url: "origin",
        base,
        branch,
        expected_head,
        kind,
        identity: None,
    };
    if !via_host {
        return match update_branch_with(&update, Access::HostGit).await {
            Ok(outcome) => Reply::BranchUpdated {
                outcome,
                bundle: None,
            },
            Err(e) => Reply::Error {
                message: e.to_string(),
            },
        };
    }
    // The main host sent the base just before and pushes the result with its token (#965).
    let outcome = match update_branch_with(&update, Access::Offline).await {
        Ok(outcome) => outcome,
        Err(e) => {
            return Reply::Error {
                message: e.to_string(),
            };
        }
    };
    let bundle = match &outcome {
        gitoodo_core::orchestration::dispatch::update::UpdateOutcome::Updated { .. } => {
            match make_bundle(&dir, branch, base).await {
                Ok(bytes) => Some(base64::Engine::encode(
                    &base64::engine::general_purpose::STANDARD,
                    bytes,
                )),
                Err(message) => return Reply::Error { message },
            }
        }
        _ => None,
    };
    Reply::BranchUpdated { outcome, bundle }
}

impl State {
    /// Where the inputs of the worktree `cwd` wait for its worker (`docs/orchestrator/inputs.md`).
    fn inputs_staging(&self, cwd: &std::path::Path) -> Result<std::path::PathBuf, String> {
        let state = match &self.inputs_root {
            Some(root) => root.clone(),
            None => gitoodo_core::paths::state_dir().map_err(|e| format!("inputs: {e}"))?,
        };
        Ok(gitoodo_core::inputs::staging_dir(&state, cwd))
    }

    /// Moves the staged inputs of `cwd` into the worktree; a failure is logged, the worker
    /// starts.
    fn place_inputs(&self, cwd: &std::path::Path, issue: &str) {
        let Ok(staging) = self.inputs_staging(cwd) else {
            return;
        };
        match gitoodo_core::inputs::place_staged(&staging, cwd) {
            Ok(0) => {}
            Ok(files) => {
                tracing::info!(event = "satellite.inputs_placed", issue = %issue, files, "local inputs placed in the worktree");
            }
            Err(e) => {
                tracing::warn!(event = "satellite.inputs_failed", issue = %issue, error = %e, "local inputs not placed in the worktree");
            }
        }
    }
}

/// Receives the local inputs of the worker that starts in `cwd` and stages them until its
/// worktree exists. `Err` is the reason to answer with before the connection closes.
async fn inputs_receive<R: AsyncRead + Unpin>(
    state: &State,
    reader: &mut BufReader<R>,
    cwd: &str,
    size: u64,
    sha256: &str,
) -> Result<Reply, String> {
    let cwd = expand(cwd);
    let staging = state.inputs_staging(&cwd)?;
    if let Some(root) = staging.parent().and_then(std::path::Path::parent) {
        gitoodo_core::inputs::sweep_staging(root);
    }
    let files = gitoodo_core::inputs::archive::receive(reader, &staging, size, sha256).await?;
    tracing::info!(event = "satellite.inputs_received", path = %cwd.display(), files, bytes = size, "local inputs staged for the worker");
    Ok(Reply::Ok)
}

/// A request followed by chunks: the main host's copy (#965) or the local inputs of a worker. `Err`
/// is the reason to answer with before the connection closes, since unread chunks may follow.
async fn receive_stream<R: AsyncRead + Unpin>(
    state: &State,
    reader: &mut BufReader<R>,
    request: Request,
) -> Result<Reply, String> {
    match request {
        Request::CopyReceive {
            clone,
            origin,
            refs,
            remove,
            size,
            sha256,
        } => {
            let offer = gitoodo_core::satellite_copy::Offer {
                origin,
                refs,
                remove,
                size,
                sha256,
            };
            copy_receive(reader, &clone, offer).await
        }
        Request::InputsReceive { cwd, size, sha256 } => {
            inputs_receive(state, reader, &cwd, size, &sha256).await
        }
        _ => Ok(Reply::Error {
            message: "not a transfer".into(),
        }),
    }
}

/// What the copy at `clone` holds (#965).
async fn copy_state(clone: &str) -> Reply {
    let clone = expand(clone);
    tokio::task::spawn_blocking(move || gitoodo_core::satellite_copy::state_reply(&clone))
        .await
        .unwrap_or_else(|e| Reply::Error {
            message: format!("checkout: {e}"),
        })
}

/// Receives the main host's bundle into the copy at `clone` (#965). `Err` is the reason to
/// answer with before the connection closes, since unread chunks may follow.
async fn copy_receive<R: AsyncRead + Unpin>(
    reader: &mut BufReader<R>,
    clone: &str,
    offer: gitoodo_core::satellite_copy::Offer,
) -> Result<Reply, String> {
    let clone = expand(clone);
    let size = offer.size;
    match gitoodo_core::satellite_copy::receive(reader, &clone, offer).await {
        Ok(()) => {
            tracing::info!(event = "satellite.copy_received", path = %clone.display(), bytes = size, "copy updated from the main host");
            Ok(Reply::Ok)
        }
        Err(message) => {
            tracing::warn!(event = "satellite.copy_failed", path = %clone.display(), error = %message, "copy not updated");
            Err(message)
        }
    }
}

/// The cleanup requests of the main host. Their blocking file-system work goes off the runtime:
/// on its threads a scan held up every other client, and on Windows the pipe refused new ones
/// (20-40 s per cleanup round).
async fn hygiene_request(state: &Arc<State>, request: Request) -> Reply {
    let done = match request {
        Request::HygieneScan { scope } => {
            off_runtime(state, move |state| hygiene::scan(state, &scope)).await
        }
        Request::HygieneApply { scope, orders } => {
            off_runtime(state, move |state| hygiene::apply(state, &scope, &orders)).await
        }
        Request::HygieneBundle { scope, id } => {
            Ok(hygiene::bundle(Arc::clone(state), scope, id).await)
        }
        _ => Err("not a cleanup request".to_owned()),
    };
    done.unwrap_or_else(|message| Reply::Error { message })
}

/// Runs a request's blocking work on tokio's blocking pool, so the runtime's threads keep
/// answering the other clients and accepting new ones meanwhile.
async fn off_runtime<T: Send + 'static>(
    state: &Arc<State>,
    work: impl FnOnce(&State) -> T + Send + 'static,
) -> Result<T, String> {
    let shared = Arc::clone(state);
    tokio::task::spawn_blocking(move || work(&shared))
        .await
        .map_err(|err| format!("the request's work ended unexpectedly: {err}"))
}

async fn handle<S: AsyncRead + AsyncWrite + Unpin + Send + 'static>(stream: S, state: Arc<State>) {
    let (read, mut write) = tokio::io::split(stream);
    let mut reader = BufReader::new(read);
    // A bridge session runs several requests in a row (handshake, then the real one); streaming
    // requests end the loop. The first request must arrive quickly, a quiet bridge is allowed after.
    let mut first = true;
    loop {
        let read = read_message::<Request, _>(&mut reader, MAX_REQUEST);
        let request = if first {
            first = false;
            tokio::time::timeout(Duration::from_secs(10), read)
                .await
                .unwrap_or(Ok(None))
        } else {
            read.await
        };
        let request = match request {
            Ok(Some(r)) => r,
            Ok(None) => return,
            Err(e) => {
                let message = format!("bad request: {e}");
                let _ = write_message(&mut write, &Reply::Error { message }).await;
                return;
            }
        };
        let reply = match request {
            Request::Hello { .. } => state.hello(),
            Request::Retire => {
                tracing::info!(
                    event = "satellite.retired",
                    "a main host removed this computer"
                );
                Reply::Ok
            }
            Request::RestartService => {
                let reply = state.restart_reply();
                let _ = write_message(&mut write, &reply).await;
                if reply == Reply::Ok {
                    tracing::info!(
                        event = "satellite.restart",
                        "restart asked while idle; the service ends and the installed build takes over"
                    );
                    state.restart.notify_one();
                }
                return;
            }
            Request::List => state.list(),
            Request::Report => state.report(),
            Request::Claim { issues, owner } => state.claim(owner.as_deref(), &issues),
            Request::Recheck { agent } => state.recheck(agent).await,
            Request::TraceLines { run_id, issue } => trace_lines(run_id, issue).await,
            Request::LogLines { since_ms } => log_lines(since_ms).await,
            Request::Deliver { .. } => state.deliver_request(request).await,
            Request::Logins { grants, revoke } => state.take_logins(grants, &revoke),
            Request::Spawn { .. } => Arc::clone(&state).start(request).await,
            request @ (Request::HygieneScan { .. }
            | Request::HygieneApply { .. }
            | Request::HygieneBundle { .. }) => hygiene_request(&state, request).await,
            Request::SuggestionRemove { scope, id } => {
                autoclean::remove_suggestion(&state, scope, id).await
            }
            Request::Kill { issue } => {
                tracing::info!(event = "satellite.kill", issue = %issue, "worker stop requested");
                state.kill(&issue)
            }
            Request::UpdateBranch {
                cwd,
                base,
                branch,
                expected_head,
                kind,
                via_host,
                ..
            } => update_branch(&cwd, &base, &branch, &expected_head, kind, via_host).await,
            Request::CopyState { clone } => copy_state(&clone).await,
            Request::CloseCheck { issue, base_head } => state.close_check(&issue, base_head).await,
            request @ (Request::CopyReceive { .. } | Request::InputsReceive { .. }) => {
                match receive_stream(&state, &mut reader, request).await {
                    Ok(reply) => reply,
                    Err(message) => {
                        // Unread chunks may follow: answer and close.
                        let _ = write_message(&mut write, &Reply::Error { message }).await;
                        return;
                    }
                }
            }
            request @ (Request::Ask { .. }
            | Request::Read { .. }
            | Request::Context { .. }
            | Request::Close { .. }
            | Request::Needs { .. }
            | Request::Memory { .. }
            | Request::FollowUp { .. }
            | Request::Split { .. }
            | Request::Blocked { .. }
            | Request::Input { .. }
            | Request::TestRun { .. }
            | Request::Resolved { .. }) => state.worker_request(request).await,
            Request::Tools { names } => probe_tools(names).await,
            Request::SetupState { .. }
            | Request::SetupBlob { .. }
            | Request::SetupCommit { .. }
            | Request::SetupCredentials { .. }
            | Request::SetupDrop { .. } => carry::handle(request).await,
            Request::FilesSync { .. } | Request::FilesBlob { .. } | Request::FilesDrop { .. } => {
                files::handle(request).await
            }
            Request::Hook {
                issue,
                event,
                usage,
                cost_micros,
                detail,
            } => {
                if let Some(micros) = cost_micros {
                    state.note_cost(&issue, micros);
                }
                state.hook(&issue, event, usage, detail.as_deref())
            }
            Request::Subscribe { rejoin } => {
                state.subscribe(reader, write, rejoin).await;
                return;
            }
            Request::Attach {
                issue,
                interactive,
                sizing,
            } => {
                let issue = state.attach_key(issue);
                let follow = || {
                    lock(&state.workers)
                        .get(&issue)
                        .map(|r| Arc::clone(&r.worker))
                };
                match follow() {
                    Some(w) => {
                        pump(&w, reader, write, &issue, interactive, sizing, follow).await;
                        return;
                    }
                    None => Reply::Error {
                        message: format!("no running worker for {issue}"),
                    },
                }
            }
            _ => Reply::Error {
                message: "the satellite does not handle this request".into(),
            },
        };
        if write_message(&mut write, &reply).await.is_err() {
            return;
        }
    }
}

/// Most lines one [`Request::TraceLines`] answers (newest kept), and their total size: well
/// below the 32 MiB reply cap, so a long run never breaks the protocol.
const MAX_TRACE_LINES: usize = 2000;
const MAX_TRACE_BYTES: usize = 4 * 1024 * 1024;

/// This satellite's own log lines of one run or issue (#749, `gitoodo trace`). Read-only; the
/// lines were redacted when they were written.
async fn trace_lines(run_id: Option<String>, issue: Option<String>) -> Reply {
    let Ok(dir) = gitoodo_core::paths::log_dir() else {
        return Reply::TraceLines {
            lines: Vec::new(),
            truncated: false,
        };
    };
    let found = tokio::task::spawn_blocking(move || {
        gitoodo_core::logging::timeline::matching_lines(
            &dir,
            run_id.as_deref(),
            issue.as_deref(),
            MAX_TRACE_LINES,
            MAX_TRACE_BYTES,
        )
    })
    .await
    .unwrap_or_default();
    Reply::TraceLines {
        lines: found.0,
        truncated: found.1,
    }
}

/// This satellite's warn and error lines after `since_ms`, for the main host's mirror (#2558).
async fn log_lines(since_ms: i64) -> Reply {
    let Ok(dir) = gitoodo_core::paths::log_dir() else {
        return Reply::LogLines {
            lines: Vec::new(),
            more: false,
        };
    };
    let (lines, more) = tokio::task::spawn_blocking(move || {
        gitoodo_core::logging::mirror::lines_since(&dir, since_ms)
    })
    .await
    .unwrap_or_default();
    Reply::LogLines { lines, more }
}

/// The process trees of this satellite's workers (#952), as the main host checks its own:
/// another agent session a worker starts is logged, and ended where the repository does not
/// allow sub-agents.
async fn watch_nested(state: Arc<State>) {
    let watch = Arc::new(crate::nested_agents::Watch::default());
    let mut interval = tokio::time::interval(crate::nested_agents::CHECK_EVERY);
    loop {
        interval.tick().await;
        let roots: Vec<crate::nested_agents::Root> = lock(&state.workers)
            .iter()
            .filter(|(_, r)| r.worker.alive())
            .filter_map(|(issue, r)| {
                Some(crate::nested_agents::Root {
                    issue: issue.clone(),
                    run_id: r.run_id.clone().unwrap_or_default(),
                    pid: r.worker.pid()?,
                    agent: r
                        .info
                        .agent
                        .unwrap_or(gitoodo_core::agent::AgentKind::ClaudeCode),
                    allowed: r.sub_agents.unwrap_or(true),
                })
            })
            .collect();
        if roots.is_empty() {
            continue;
        }
        let watch = Arc::clone(&watch);
        let _ = tokio::task::spawn_blocking(move || watch.check(&roots)).await;
    }
}

/// Each satellite reads its own subscriptions; no auth material crosses the SSH link. Starts with
/// the first report a main host asks for ([`State::report`]), not at service start (#769).
/// Drops a sign-in fault or failed query of Claude Code here while its workers use the main
/// computer's sign-in (#1259): that one is signed in, whatever this machine's own login says.
fn clear_login_problem(tracker: &mut gitoodo_core::orchestration::dispatch::usage::Tracker) {
    use gitoodo_core::orchestration::dispatch::usage::Problem;
    if matches!(
        tracker.problem(),
        Some(Problem::NotSignedIn | Problem::Failed { .. })
    ) {
        tracker.set_problem(None);
    }
}

#[expect(
    clippy::too_many_lines,
    reason = "one usage round over every agent; its steps share the round's trackers"
)]
async fn poll_usage(state: Arc<State>) {
    use gitoodo_core::agent::AgentKind;
    use gitoodo_core::claude_oauth::{ClaudeCredentials, OAuthUsageClient};
    use gitoodo_core::orchestration::dispatch::pool::ProviderUsage;
    use gitoodo_core::orchestration::dispatch::usage::{Poller, Source, Tracker};
    let mut trackers = [Tracker::default(), Tracker::default()];
    // Gemini CLI: its quota when it can be read (#1516), else only its own quota notice's lock.
    let (mut gemini, mut gemini_poll) = (Tracker::default(), Default::default());
    // Antigravity: its 5-hour and weekly windows (`agy -p /usage`) and its quota notice's lock.
    let (mut antigravity, mut antigravity_poll) = (
        Tracker::default(),
        gitoodo_core::antigravity_usage::Poll::default(),
    );
    // OpenCode and Pi: no usage source, only the lock of the limit their workers report.
    let mut unmetered = [Tracker::default(), Tracker::default()];
    let mut blocked = [false, false];
    // The main host's schedule (#2047): the Claude endpoint's budget is per account, and this
    // machine often follows the main computer's account.
    let mut pollers = [Poller::oauth(), Poller::oauth()];
    let mut accounts: [Option<Option<String>>; 2] = [None, None];
    // One client for the life of the service: its TLS set-up is the costly part.
    let mut claude: Option<OAuthUsageClient<ClaudeCredentials>> = None;
    usage_demand(&state).await;
    note_installed(&state, |agent| {
        matches!(
            agent_worker::resolve(agent),
            agent_worker::WorkerLaunch::Ready { .. }
        )
    });
    let mut interval = tokio::time::interval(Duration::from_secs(30));
    loop {
        tokio::select! {
            _ = interval.tick() => {},
            () = state.usage_wake.notified() => {},
        }
        let round = std::time::Instant::now();
        let mut slowest: Option<(AgentKind, Duration)> = None;
        if state
            .codex_refresh
            .swap(false, std::sync::atomic::Ordering::AcqRel)
        {
            refresh_codex(&mut trackers[1], &mut pollers[1]);
        }
        let now = time::OffsetDateTime::now_utc().unix_timestamp();
        follow_accounts(
            &state,
            &mut accounts,
            (&mut trackers, &mut pollers, &mut blocked),
            now,
        );
        let notices = take_hook_usage(&state, &mut trackers[0], now);
        take_notices(
            notices,
            (&mut trackers, &mut gemini, &mut antigravity, &mut unmetered),
            now,
        );
        let mut reports = Vec::new();
        for (i, agent) in [AgentKind::ClaudeCode, AgentKind::Codex]
            .into_iter()
            .enumerate()
        {
            let launch = agent_worker::resolve(agent);
            // At the limit this host's login is asked again just after its known reset, else
            // every 5 minutes, so the main host sees it free within seconds of the reset.
            pollers[i].pace(trackers[i].limit_state(now));
            // "Check limits now" from the main host: at once, at most every 30 seconds.
            let forced = state.usage_rechecks[i].swap(false, std::sync::atomic::Ordering::AcqRel)
                && pollers[i].force(now);
            // While this machine's Claude Code workers report through their status line, the
            // endpoint is left alone, as on the main host (#2047).
            let wanted = forced || agent != AgentKind::ClaudeCode || trackers[i].wants_poll(now);
            // The endpoint's own wait (`Retry-After`) when it refused the query for its limit.
            let mut throttled = None;
            if let agent_worker::WorkerLaunch::Ready { program } = &launch
                && wanted
                && pollers[i].due(now)
            {
                let asked = std::time::Instant::now();
                // `Err(true)`: the agent itself says its login no longer works (#994).
                let result = if agent == AgentKind::Codex {
                    // A failed query on a login whose access token ended: Codex cannot renew it
                    // and waits at its sign-in screen (#1045).
                    gitoodo_core::codex_usage::fetch_with_fallback(program, now)
                        .await
                        .map_err(|e| {
                            matches!(e, gitoodo_core::codex_usage::Error::SignedOut)
                                || state.logins.codex_stale()
                        })
                } else {
                    let (result, limited) = query_claude(&state, &mut claude, program, now).await;
                    throttled = limited;
                    result
                };
                // A dead Codex login here with the main computer's sign-in held: that one is
                // written now, and asked at once instead of reporting "not signed in" (#1259).
                let result = match result {
                    Err(true) if agent == AgentKind::Codex && state.logins.codex_signed_out() => {
                        pollers[i].force(now);
                        Err(false)
                    }
                    other => other,
                };
                let took = asked.elapsed();
                if slowest.is_none_or(|(_, t)| took > t) {
                    slowest = Some((agent, took));
                }
                let source = if agent == AgentKind::Codex {
                    Source::CodexAppServer
                } else {
                    Source::Oauth
                };
                // Following the main computer's Claude Code account (#1274): the query read this
                // machine's own login, another account's figures; only its dead-or-alive counts.
                let result = match result {
                    Ok(_)
                        if agent == AgentKind::ClaudeCode
                            && state.logins.claude_in_use().is_some() =>
                    {
                        Err(false)
                    }
                    other => other,
                };
                take_usage(
                    (&mut trackers[i], &mut blocked[i], &mut pollers[i]),
                    result,
                    throttled,
                    source,
                    now,
                );
            }
            if agent == AgentKind::ClaudeCode && trackers[i].take_unlock(now) {
                state
                    .claude_unlocked
                    .store(true, std::sync::atomic::Ordering::Release);
            }
            // Workers here use the main computer's Claude Code sign-in (#1259): signed in, and
            // its figures are the main computer's (same fingerprint, #1274: the account the
            // workers here use now).
            let login = state.logins.effective_login(agent);
            if agent == AgentKind::ClaudeCode && state.logins.claude_in_use().is_some() {
                clear_login_problem(&mut trackers[i]);
            }
            reports.push(ProviderUsage {
                subscription_ended: false,
                share: None,
                agent,
                ready: matches!(launch, agent_worker::WorkerLaunch::Ready { .. }),
                usage: trackers[i].status(now),
                blocked: blocked[i],
                locked_until: trackers[i].locked_until(now),
                wait: None,
                login,
            });
        }
        reports.push(gemini_report(&state, (&mut gemini, &mut gemini_poll), now).await);
        reports
            .push(antigravity_report(&state, (&mut antigravity, &mut antigravity_poll), now).await);
        reports.extend(unmetered_reports(&unmetered, now));
        let mut providers = lock(&state.providers);
        if state
            .codex_refresh
            .load(std::sync::atomic::Ordering::Acquire)
        {
            for provider in reports.iter_mut().filter(|p| p.agent == AgentKind::Codex) {
                if provider.usage.problem
                    != Some(gitoodo_core::orchestration::dispatch::usage::Problem::NotSignedIn)
                {
                    provider.usage = Tracker::default().status(now);
                }
            }
        }
        *providers = reports;
        drop(providers);
        state.usage_done.notify_waiters();
        note_slow_round(round.elapsed(), slowest);
    }
}

/// A usage round slower than this is logged: until its first round ends, the main host knows
/// this machine's agents only from [`note_installed`].
const SLOW_USAGE_ROUND: Duration = Duration::from_secs(60);

fn note_slow_round(took: Duration, slowest: Option<(gitoodo_core::agent::AgentKind, Duration)>) {
    if took < SLOW_USAGE_ROUND {
        return;
    }
    let (agent, agent_secs) = slowest.map_or(("none", 0), |(a, t)| (a.program(), t.as_secs()));
    tracing::warn!(
        event = "satellite.usage_slow",
        secs = took.as_secs(),
        agent,
        agent_secs,
        "a usage round of this machine took long"
    );
}

/// Before the first usage round has ended, the report names the agents installed here (usage
/// unknown), so a main host never reads a slow first round as "the agent is missing here"
/// (`agent_missing`, a notice only a person can clear). A finished round replaces it.
fn note_installed(state: &State, installed: impl Fn(gitoodo_core::agent::AgentKind) -> bool) {
    use gitoodo_core::agent::AgentKind;
    use gitoodo_core::orchestration::dispatch::pool::ProviderUsage;
    use gitoodo_core::orchestration::dispatch::usage::Tracker;
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    let mut providers = lock(&state.providers);
    if !providers.is_empty() {
        return;
    }
    *providers = AgentKind::ALL
        .into_iter()
        .map(|agent| ProviderUsage {
            subscription_ended: false,
            share: None,
            agent,
            ready: agent != AgentKind::Acp && installed(agent),
            usage: Tracker::default().status(now),
            blocked: false,
            locked_until: None,
            wait: None,
            login: state.logins.effective_login(agent),
        })
        .collect();
}

/// The entries of the agents without a usage source (#1821): OpenCode and Pi say only whether
/// they can start here, so the main host gives their share of the worker distribution to this
/// machine when they are installed and to the others when not. The ACP agent runs on the main
/// computer only and is never ready on a worker machine. `locks` (OpenCode, Pi) hold the limit
/// their workers reported (`take_notices`).
fn unmetered_reports(
    locks: &[gitoodo_core::orchestration::dispatch::usage::Tracker; 2],
    now: i64,
) -> Vec<gitoodo_core::orchestration::dispatch::pool::ProviderUsage> {
    use gitoodo_core::agent::AgentKind;
    use gitoodo_core::orchestration::dispatch::pool::ProviderUsage;
    use gitoodo_core::orchestration::dispatch::usage::{Problem, Tracker};
    [AgentKind::OpenCode, AgentKind::Pi, AgentKind::Acp]
        .into_iter()
        .map(|agent| {
            let ready = agent != AgentKind::Acp
                && matches!(
                    agent_worker::resolve(agent),
                    agent_worker::WorkerLaunch::Ready { .. }
                );
            let mut tracker = Tracker::default();
            tracker.set_problem(Some(if ready {
                Problem::Unsupported
            } else {
                Problem::NotInstalled
            }));
            ProviderUsage {
                subscription_ended: false,
                share: None,
                agent,
                ready,
                usage: tracker.status(now),
                blocked: false,
                locked_until: match agent {
                    AgentKind::OpenCode => locks[0].locked_until(now),
                    AgentKind::Pi => locks[1].locked_until(now),
                    _ => None,
                },
                wait: None,
                login: None,
            }
        })
        .collect()
}

/// Asks this machine's Gemini CLI quota when due (#1516); no figures leave the last lock.
async fn gemini_quota(
    tracker: &mut gitoodo_core::orchestration::dispatch::usage::Tracker,
    poll: &mut gitoodo_core::gemini_quota::Poll,
    now: i64,
) {
    if !matches!(
        agent_worker::resolve(gitoodo_core::agent::AgentKind::Gemini),
        agent_worker::WorkerLaunch::Ready { .. }
    ) {
        return;
    }
    match poll.ask(tracker.limit_state(now), now).await {
        Some(Ok(snapshot)) => gitoodo_core::gemini_quota::take(tracker, snapshot, now),
        Some(Err(error)) => {
            tracing::debug!(event = "satellite.usage_failed", agent = "gemini", error = %error, "no Gemini CLI quota");
        }
        None => {}
    }
}

/// Gemini CLI's entry in the usage report, its quota asked first when due.
async fn gemini_report(
    state: &State,
    (tracker, poll): (
        &mut gitoodo_core::orchestration::dispatch::usage::Tracker,
        &mut gitoodo_core::gemini_quota::Poll,
    ),
    now: i64,
) -> gitoodo_core::orchestration::dispatch::pool::ProviderUsage {
    gemini_quota(tracker, poll, now).await;
    use gitoodo_core::agent::AgentKind;
    use gitoodo_core::orchestration::dispatch::pool::ProviderUsage;
    use gitoodo_core::orchestration::dispatch::usage::Tracker;
    // Its quota figures when current (#1516), else no usage source (#963): then only whether
    // it can start, so the worker distribution places Gemini workers on this machine too. Installed without its login
    // file, it is "not signed in", not missing, so the main host names the fix.
    // Gemini CLI itself is asked (#1259), at most every 5 minutes: a login file that is
    // there but expired or revoked is "not signed in" too.
    let gemini_cli = match agent_worker::resolve(AgentKind::Gemini) {
        agent_worker::WorkerLaunch::Ready { program } => Some(program),
        agent_worker::WorkerLaunch::Skip { .. } => None,
    };
    let gemini_out = state
        .logins
        .gemini_signed_out(gemini_cli.as_deref(), Duration::from_secs(300))
        .await;
    let usage = if gemini_out {
        let mut none = Tracker::default();
        none.set_problem(Some(
            gitoodo_core::orchestration::dispatch::usage::Problem::NotSignedIn,
        ));
        none.status(now)
    } else {
        gitoodo_core::gemini_quota::usage_status(tracker, now)
    };
    ProviderUsage {
        subscription_ended: false,
        share: None,
        agent: AgentKind::Gemini,
        ready: gemini_out
            || matches!(
                agent_worker::resolve(AgentKind::Gemini),
                agent_worker::WorkerLaunch::Ready { .. }
            ),
        usage,
        blocked: false,
        // Its own quota notice (`take_notices`) or a spent model locks it.
        locked_until: tracker.locked_until(now),
        wait: None,
        login: state.logins.effective_login(AgentKind::Gemini),
    }
}

/// The model a worker's arguments name (`--model <m>` or `--model=<m>`).
fn model_arg(args: &[String]) -> Option<&str> {
    let mut words = args.iter();
    while let Some(word) = words.next() {
        if word == "--model" {
            return words.next().map(String::as_str);
        }
        if let Some(model) = word.strip_prefix("--model=") {
            return Some(model);
        }
    }
    None
}

/// Antigravity's entry in the usage report: its windows asked first when due (at once for
/// "Check limits now"), with this machine's own sign-in, or the main computer's written here
/// (#1259). Signed out with a grant of the main computer held, that one is written and asked
/// again at once.
async fn antigravity_report(
    state: &State,
    (tracker, poll): (
        &mut gitoodo_core::orchestration::dispatch::usage::Tracker,
        &mut gitoodo_core::antigravity_usage::Poll,
    ),
    now: i64,
) -> gitoodo_core::orchestration::dispatch::pool::ProviderUsage {
    use gitoodo_core::agent::AgentKind;
    use gitoodo_core::orchestration::dispatch::pool::ProviderUsage;
    let launch = agent_worker::resolve(AgentKind::Antigravity);
    state.logins.antigravity_follow();
    if let agent_worker::WorkerLaunch::Ready { program } = &launch {
        let force = state.usage_rechecks[2].swap(false, std::sync::atomic::Ordering::AcqRel);
        let third_party = state
            .antigravity_third_party
            .load(std::sync::atomic::Ordering::Acquire);
        let state_now = tracker.limit_state(now);
        if let Some(result) = poll.ask(program, third_party, state_now, force, now).await {
            let result = match result {
                Err(gitoodo_core::antigravity_usage::Error::SignedOut)
                    if state.logins.antigravity_signed_out() =>
                {
                    poll.ask(program, third_party, state_now, true, now)
                        .await
                        .unwrap_or(Err(gitoodo_core::antigravity_usage::Error::SignedOut))
                }
                other => other,
            };
            if let Err(error) = &result {
                tracing::debug!(event = "satellite.usage_failed", agent = "antigravity", error = %error, "no Antigravity usage");
            }
            gitoodo_core::antigravity_usage::take(tracker, result, now);
        }
    }
    let _ = tracker.take_unlock(now);
    ProviderUsage {
        subscription_ended: false,
        share: None,
        agent: AgentKind::Antigravity,
        ready: matches!(launch, agent_worker::WorkerLaunch::Ready { .. }),
        usage: gitoodo_core::antigravity_usage::usage_status(tracker, now),
        blocked: false,
        locked_until: tracker.locked_until(now),
        wait: None,
        login: state.logins.effective_login(AgentKind::Antigravity),
    }
}

/// The account each agent's workers here use, checked every usage round (#1274): a Codex grant
/// of the main computer goes in where the login file names another account, and when the
/// account changed (this machine switched to the main computer's, or the main computer's
/// changed) the figures, the limit and the pace of the old one go, so its limit holds nothing
/// back any more and the new account is asked at once.
fn follow_accounts(
    state: &State,
    accounts: &mut [Option<Option<String>>; 2],
    (trackers, pollers, blocked): (
        &mut [gitoodo_core::orchestration::dispatch::usage::Tracker; 2],
        &mut [gitoodo_core::orchestration::dispatch::usage::Poller; 2],
        &mut [bool; 2],
    ),
    now: i64,
) {
    use gitoodo_core::agent::AgentKind;
    state.logins.codex_follow();
    for (i, agent) in [AgentKind::ClaudeCode, AgentKind::Codex]
        .into_iter()
        .enumerate()
    {
        let account = state.logins.effective_login(agent);
        let before = accounts[i].replace(account.clone());
        if before.is_none_or(|b| b == account) {
            continue;
        }
        tracing::info!(
            event = "satellite.login_switched",
            agent = agent.program(),
            "the workers here use another account now; its limits start fresh"
        );
        trackers[i] = gitoodo_core::orchestration::dispatch::usage::Tracker::default();
        pollers[i] = gitoodo_core::orchestration::dispatch::usage::Poller::new(300, 3600);
        pollers[i].force(now);
        blocked[i] = false;
    }
}

/// Takes one usage query of an agent into its tracker. `Err(true)` is a login the agent itself
/// calls dead (#994): the report says "not signed in" instead of the old values, so the main host
/// names that instead of a usage limit, and the next query comes at the normal pace, so signing
/// in again shows soon. Any other failure keeps the last values and what was known about the
/// login, and backs off.
fn take_usage(
    (tracker, blocked, poller): (
        &mut gitoodo_core::orchestration::dispatch::usage::Tracker,
        &mut bool,
        &mut gitoodo_core::orchestration::dispatch::usage::Poller,
    ),
    result: Result<gitoodo_core::codex_usage::Report, bool>,
    throttled: Option<Option<i64>>,
    source: gitoodo_core::orchestration::dispatch::usage::Source,
    now: i64,
) {
    use gitoodo_core::orchestration::dispatch::usage::{Problem, Tracker};
    match result {
        Ok(report) => {
            // A limit stop's lock stays until the report shows room or its end has passed, so
            // the workers it stopped get their "continue" (as on the main host).
            let lock = tracker.saved_lock();
            *tracker = Tracker::default();
            if let Some(lock) = lock {
                tracker.restore_lock(lock, now);
            }
            tracker.record(report.snapshot, source, now);
            *blocked = report.blocked;
            poller.on_success(now);
        }
        Err(true) => {
            *tracker = Tracker::default();
            tracker.set_problem(Some(Problem::NotSignedIn));
            *blocked = false;
            poller.on_success(now);
        }
        // A rate limit keeps the server's `Retry-After` and never asks sooner than after a
        // success (#2047).
        Err(false) => match throttled {
            Some(retry_after) => poller.on_rate_limited(now, retry_after),
            None => poller.on_failure(now, None),
        },
    }
}

/// Takes what this machine's workers' hooks said about the Claude login (`gitoodo hook`): the
/// status line's windows and a limit stop, in that order, as the main host does. Returns the
/// limit notices the workers' screens showed, per agent, for the caller's trackers.
fn take_hook_usage(
    state: &State,
    tracker: &mut gitoodo_core::orchestration::dispatch::usage::Tracker,
    now: i64,
) -> Vec<(gitoodo_core::agent::AgentKind, Option<i64>)> {
    let hooked = std::mem::take(&mut *lock(&state.hook_usage));
    if let Some(snapshot) = hooked.snapshot {
        tracker.record(
            snapshot,
            gitoodo_core::orchestration::dispatch::usage::Source::StatusLine,
            now,
        );
    }
    if hooked.limit {
        tracker.limit_reached(now);
    }
    hooked.notices
}

/// Codex's figures are asked for anew at once; a limit Codex itself named stays until its end
/// or until they show room (`take_usage`), and a login already known signed out keeps
/// `NotSignedIn` until the fresh query succeeds (#2434).
fn refresh_codex(
    tracker: &mut gitoodo_core::orchestration::dispatch::usage::Tracker,
    poller: &mut gitoodo_core::orchestration::dispatch::usage::Poller,
) {
    use gitoodo_core::orchestration::dispatch::usage::{Poller, Problem, Tracker};
    let signed_out = tracker.problem() == Some(Problem::NotSignedIn);
    let lock = tracker.saved_lock();
    *tracker = Tracker::default();
    tracker.keep_lock(lock, time::OffsetDateTime::now_utc().unix_timestamp());
    if signed_out {
        tracker.set_problem(Some(Problem::NotSignedIn));
    }
    *poller = Poller::new(300, 3600);
}

/// Locks each agent's login here until the reset its workers' limit notices named
/// (`agent::limit_notice`, or the status sequence of Gitoodo's own ACP and Pi workers): Claude
/// Code, Codex, Gemini CLI, Antigravity, OpenCode and Pi.
fn take_notices(
    notices: Vec<(gitoodo_core::agent::AgentKind, Option<i64>)>,
    (trackers, gemini, antigravity, unmetered): (
        &mut [gitoodo_core::orchestration::dispatch::usage::Tracker; 2],
        &mut gitoodo_core::orchestration::dispatch::usage::Tracker,
        &mut gitoodo_core::orchestration::dispatch::usage::Tracker,
        &mut [gitoodo_core::orchestration::dispatch::usage::Tracker; 2],
    ),
    now: i64,
) {
    use gitoodo_core::agent::AgentKind;
    for (agent, until) in notices {
        match agent {
            AgentKind::ClaudeCode => trackers[0].limit_seen(until, now),
            AgentKind::Codex => trackers[1].limit_seen(until, now),
            AgentKind::Gemini => gemini.limit_seen(until, now),
            AgentKind::Antigravity => antigravity.limit_seen(until, now),
            AgentKind::OpenCode => unmetered[0].limit_seen(until, now),
            AgentKind::Pi => unmetered[1].limit_seen(until, now),
            AgentKind::Acp => {}
        }
    }
    // A Gemini lock that ended is over; its stopped workers go on at the next tick (`turns`).
    let _ = gemini.take_unlock(now);
}

/// One query of this machine's Claude Code login. `Err(true)`: Claude Code says nobody is
/// signed in here, or the server refused the login (#994). The second value is set when the
/// endpoint refused the query for its rate limit, with its `Retry-After` (#2047).
async fn query_claude(
    state: &State,
    claude: &mut Option<
        gitoodo_core::claude_oauth::OAuthUsageClient<gitoodo_core::claude_oauth::ClaudeCredentials>,
    >,
    program: &std::path::Path,
    now: i64,
) -> (
    Result<gitoodo_core::codex_usage::Report, bool>,
    Option<Option<i64>>,
) {
    use gitoodo_core::claude_oauth::{FetchError, UsageSource as _};
    let mut throttled = None;
    let fetched = match claude_client(claude) {
        Some(client) => client
            .fetch(now.saturating_mul(1000))
            .await
            .map(|snapshot| gitoodo_core::codex_usage::Report {
                snapshot,
                blocked: false,
            })
            .map_err(|e| {
                if let FetchError::RateLimited { retry_after } = e {
                    throttled = Some(retry_after);
                }
                e.rejected()
            }),
        None => Err(false),
    };
    // No usage figures may be an access token Claude Code renews by itself; only its own
    // "nobody is signed in" holds this machine's workers back.
    let result = match fetched {
        Err(false) => Err(gitoodo_core::agent::login::claude_signed_out(program).await),
        other => other,
    };
    state.logins.note_claude_own(match &result {
        Ok(_) => Some(false),
        Err(true) => Some(true),
        Err(false) => None,
    });
    (result, throttled)
}

/// Returns once a main host asked for a report.
async fn usage_demand(state: &State) {
    loop {
        // Registered before the flag is read, so a report in between is not missed.
        let asked = state.usage_asked.notified();
        tokio::pin!(asked);
        asked.as_mut().enable();
        if state
            .usage_wanted
            .load(std::sync::atomic::Ordering::Acquire)
        {
            return;
        }
        asked.await;
    }
}

/// How often this machine reads what its agents offer again (the Codex model list, its version).
const OFFERS_EVERY: Duration = Duration::from_secs(10 * 60);

/// Reads what this machine's agents offer (`agent::machine_model::read_here`) once a main host
/// asks for reports, then every [`OFFERS_EVERY`]; the report carries it, so the main host starts
/// workers here with a model this machine's agent has. The list read is the settings' own
/// reader with its cache, so it asks the CLI at most when that list is due.
async fn watch_offers(state: Arc<State>) {
    usage_demand(&state).await;
    loop {
        let offers = gitoodo_core::agent::machine_model::read_here().await;
        let changed = lock(&state.offers).as_ref() != Some(&offers);
        if changed {
            for offer in &offers {
                tracing::info!(
                    event = "satellite.agent_models",
                    agent = offer.agent.program(),
                    version = offer.version.as_deref().unwrap_or(""),
                    models = offer.models.as_ref().map_or(0, Vec::len),
                    listed = offer.models.is_some(),
                    recommended = offer.recommended.as_deref().unwrap_or(""),
                    "read what this machine's agent offers"
                );
            }
            *lock(&state.offers) = Some(offers);
        }
        tokio::time::sleep(OFFERS_EVERY).await;
    }
}

/// The Claude usage client, built on first use and kept.
fn claude_client(
    slot: &mut Option<
        gitoodo_core::claude_oauth::OAuthUsageClient<gitoodo_core::claude_oauth::ClaudeCredentials>,
    >,
) -> Option<
    &gitoodo_core::claude_oauth::OAuthUsageClient<gitoodo_core::claude_oauth::ClaudeCredentials>,
> {
    use gitoodo_core::claude_oauth::{ClaudeCredentials, OAuthUsageClient, USAGE_URL};
    if slot.is_none() {
        *slot = OAuthUsageClient::new(USAGE_URL, ClaudeCredentials).ok();
    }
    slot.as_ref()
}

/// The satellite's own copy of a repository (#965): kept below its home
/// (`dispatch::satellite::clone_path`), cloned on first use from `origin` (an address without
/// credentials) with this machine's own git access, as a partial clone so the first start stays
/// quick. The main host's token never comes here. The error names the repository, the machine's
/// git error and the fix, and starts with `checkout:` so the main host sorts it as a copy fault.
fn ensure_copy(clone: &std::path::Path, origin: Option<&str>) -> Result<(), String> {
    use gitoodo_core::repo_clone::{Folder, inspect};
    let name = clone
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    if !matches!(inspect(clone), Folder::Absent | Folder::Empty) {
        return Ok(());
    }
    let Some(origin) = origin else {
        return Err(format!(
            "checkout: this machine has no copy of {name} yet and was not told where to clone it from"
        ));
    };
    if let Some(parent) = clone.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("checkout: cannot create {}: {e}", parent.display()))?;
    }
    tracing::info!(event = "satellite.clone_started", path = %clone.display(), "cloning the missing copy");
    // Never a prompt, never a sign-in window: without access here the clone fails at once with
    // git's reason (#2068); inherited credential helpers are disabled.
    let out = gitoodo_core::orchestration::dispatch::worktree::own_access_git()
        .args(gitoodo_core::orchestration::dispatch::worktree::OWN_ACCESS_CONFIG)
        .args([
            "clone",
            "--quiet",
            "--filter=blob:none",
            "--no-checkout",
            origin,
        ])
        .arg(clone)
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| format!("checkout: cannot run git: {e}"))?;
    if out.status.success() {
        return Ok(());
    }
    let _ = std::fs::remove_dir_all(clone);
    let reason = gitoodo_core::orchestration::dispatch::worktree::short_reason(
        &String::from_utf8_lossy(&out.stderr),
    );
    let reason = if reason.is_empty() {
        "git clone failed"
    } else {
        reason.as_str()
    };
    Err(format!(
        "checkout: could not create the copy of {name}: {}",
        gitoodo_core::logging::redact::clean_field(reason)
    ))
}

/// Starts a [`Request::RestartService`] refusal while workers run.
const RESTART_BUSY: &str = "busy:";

/// How often the service looks whether its installed binary was replaced.
const BINARY_CHECK: Duration = Duration::from_secs(60);

/// How often a service with another build installed looks whether its last worker ended
/// (#1464): it takes up the new build within seconds of that, not up to a minute later.
const IDLE_CHECK: Duration = Duration::from_secs(2);

/// The wait before the next look of [`watch_binary`] (pure).
const fn binary_wait(installed: bool) -> Duration {
    if installed { IDLE_CHECK } else { BINARY_CHECK }
}

/// Once the binary this service was started from is replaced by another build (an update), the
/// service ends as soon as no worker runs, so the next connection starts the installed build.
/// Running workers are never stopped for it: the service waits until they are done.
async fn watch_binary(state: Arc<State>) {
    let (Ok(path), Some(running)) = (std::env::current_exe(), gitoodo_core::build_id::running())
    else {
        return;
    };
    let mut seen = gitoodo_core::build_id::stamp(&path);
    loop {
        let waits = lock(&state.installed).is_some();
        tokio::time::sleep(binary_wait(waits)).await;
        let now = gitoodo_core::build_id::stamp(&path);
        if now.is_some() && now != seen {
            let file = path.clone();
            let Ok(Some(build)) =
                tokio::task::spawn_blocking(move || gitoodo_core::build_id::of_file(&file)).await
            else {
                continue;
            };
            seen = now;
            *lock(&state.installed) = (build != running).then_some(build);
        }
        let Some(build) = lock(&state.installed).clone() else {
            continue;
        };
        if lock(&state.workers).is_empty() {
            tracing::info!(
                event = "satellite.restart",
                installed = gitoodo_core::build_id::short(&build),
                running = gitoodo_core::build_id::short(running),
                "another build was installed; the idle service ends so it takes over"
            );
            state.restart.notify_one();
            return;
        }
    }
}

/// What `gitoodo satellite --restart-idle` found or did, printed as `restart=<word>` for the main
/// host (`satellite_host::restart_idle`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Restarted {
    /// No service ran: the next connection starts the installed build.
    None,
    /// The service already runs this build.
    Current,
    /// Workers run there; the service takes up the installed build once they are done.
    Busy,
    /// The idle service ended and the installed build was started.
    Done,
    /// An older service that cannot be ended from here (Windows): it takes up the installed
    /// build when it ends.
    Unsupported,
}

impl Restarted {
    const fn word(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Current => "current",
            Self::Busy => "busy",
            Self::Done => "done",
            Self::Unsupported => "unsupported",
        }
    }
}

/// `gitoodo satellite --drop-carried` (#1416): removes everything main hosts carried here, and
/// the copies of their chosen files Gitoodo placed (those changed here since stay).
pub fn drop_carried() -> ExitCode {
    files::drop_everything();
    carry::drop_everything()
}

/// `gitoodo satellite --restart-idle`, run over ssh with the installed binary right after an
/// update: makes the service run the installed build without stopping a worker. A service that
/// runs another build and has no worker ends ([`Request::RestartService`]; an older one that does not
/// know it gets SIGTERM, found by the socket's peer), then the installed build starts.
pub fn restart_idle() -> ExitCode {
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(r) => r,
        Err(e) => {
            crate::err(&format!("runtime: {e}"));
            return ExitCode::FAILURE;
        }
    };
    match runtime.block_on(restart_service()) {
        Ok(done) => {
            crate::out(&format!("restart={}", done.word()));
            ExitCode::SUCCESS
        }
        Err(message) => {
            crate::err(&format!("gitoodo satellite --restart-idle: {message}"));
            ExitCode::FAILURE
        }
    }
}

async fn restart_service() -> Result<Restarted, String> {
    let socket = rpc::satellite_socket_path()?;
    let Ok(stream) = connect_service(&socket).await else {
        return Ok(Restarted::None);
    };
    let (read, mut write) = tokio::io::split(stream);
    let mut reader = BufReader::new(read);
    let mut ask = async |request: &Request| -> Result<Reply, String> {
        write_message(&mut write, request)
            .await
            .map_err(|e| e.to_string())?;
        read_message::<Reply, _>(&mut reader, gitoodo_core::service_rpc::MAX_REPLY)
            .await
            .map_err(|e| e.to_string())?
            .ok_or_else(|| "the satellite service closed the connection".to_owned())
    };
    let hello = ask(&Request::Hello {
        version: env!("CARGO_PKG_VERSION").to_owned(),
    })
    .await?;
    let Reply::Hello { build, workers, .. } = hello else {
        return Err("the satellite service answered the handshake unexpectedly".into());
    };
    let own = gitoodo_core::build_id::running();
    if own.is_some() && build.as_deref() == own {
        return Ok(Restarted::Current);
    }
    if workers > 0 {
        return Ok(Restarted::Busy);
    }
    match ask(&Request::RestartService).await {
        Ok(Reply::Ok) => {}
        Ok(Reply::Error { message }) if message.starts_with(RESTART_BUSY) => {
            return Ok(Restarted::Busy);
        }
        // An older service does not know the request (it answers with an error and closes).
        _ => {
            if !stop_older_service(&socket).await? {
                return Ok(Restarted::Unsupported);
            }
        }
    }
    for _ in 0..50 {
        if connect_service(&socket).await.is_err() {
            start_service()?;
            return Ok(Restarted::Done);
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    Err("the satellite service did not end".into())
}

/// Ends an older service (one that does not know [`Request::RestartService`]) after checking again that
/// no worker runs there: SIGTERM to the process at the other end of its socket. `false` where
/// that is not possible (Windows).
#[cfg(unix)]
async fn stop_older_service(socket: &std::path::Path) -> Result<bool, String> {
    let stream = connect_service(socket)
        .await
        .map_err(|e| format!("satellite service: {e}"))?;
    let pid = peer_pid(&stream)?;
    let (read, mut write) = tokio::io::split(stream);
    let mut reader = BufReader::new(read);
    write_message(
        &mut write,
        &Request::Hello {
            version: env!("CARGO_PKG_VERSION").to_owned(),
        },
    )
    .await
    .map_err(|e| e.to_string())?;
    match read_message::<Reply, _>(&mut reader, gitoodo_core::service_rpc::MAX_REPLY).await {
        Ok(Some(Reply::Hello { workers: 0, .. })) => {}
        Ok(Some(Reply::Hello { .. })) => return Ok(false),
        _ => return Err("the satellite service answered the handshake unexpectedly".into()),
    }
    tracing::info!(
        event = "satellite.restart",
        pid,
        "an older idle service is ended so the installed build takes over"
    );
    nix::sys::signal::kill(
        nix::unistd::Pid::from_raw(pid),
        nix::sys::signal::Signal::SIGTERM,
    )
    .map_err(|e| format!("cannot end the satellite service: {e}"))?;
    Ok(true)
}

#[cfg(windows)]
async fn stop_older_service(_socket: &std::path::Path) -> Result<bool, String> {
    Ok(false)
}

#[cfg(not(any(unix, windows)))]
async fn stop_older_service(_socket: &std::path::Path) -> Result<bool, String> {
    Ok(false)
}

/// The process id of the service at the other end of `stream`.
#[cfg(unix)]
fn peer_pid(stream: &tokio::net::UnixStream) -> Result<i32, String> {
    #[cfg(any(target_os = "linux", target_os = "android"))]
    let pid = nix::sys::socket::getsockopt(stream, nix::sys::socket::sockopt::PeerCredentials)
        .map(|c| c.pid());
    #[cfg(target_vendor = "apple")]
    let pid = nix::sys::socket::getsockopt(stream, nix::sys::socket::sockopt::LocalPeerPid);
    #[cfg(not(any(target_os = "linux", target_os = "android", target_vendor = "apple")))]
    let pid: Result<i32, nix::errno::Errno> = Err(nix::errno::Errno::ENOTSUP);
    pid.map_err(|e| format!("cannot identify the satellite service: {e}"))
}

/// The runtime of the service: several threads, so a task that waits synchronously (a git or
/// file call, a write to a worker's terminal) never holds up the channel with it. On one thread
/// a Windows service took no connection for up to 71 s ("all pipe instances are busy"): workers
/// could not deliver or ask, their hooks went nowhere and the main host saw the machine offline.
/// The bridge only pipes bytes for one SSH session and keeps one thread.
fn runtime_for(stdio: bool) -> std::io::Result<tokio::runtime::Runtime> {
    if stdio {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
    } else {
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
    }
}

/// `gitoodo satellite` (service) and `gitoodo satellite --stdio` (bridge).
pub fn run(stdio: bool) -> ExitCode {
    if !stdio {
        // Measured now, before anything could replace the binary (`watch_binary`).
        let _ = gitoodo_core::build_id::running();
    }
    let runtime = match runtime_for(stdio) {
        Ok(r) => r,
        Err(e) => {
            crate::err(&format!("runtime: {e}"));
            return ExitCode::FAILURE;
        }
    };
    let result = if stdio {
        let result = runtime.block_on(bridge());
        // The stdin reader is a blocking thread that may still wait for input nobody sends any
        // more (the service ended the connection): it must not keep this process alive (#965).
        runtime.shutdown_timeout(Duration::from_millis(100));
        gitoodo_core::logging::flush();
        // On stderr, which `ssh` hands back: the dispatcher names the cause from it (#2538).
        if let Err(message) = &result {
            crate::err(&format!(
                "gitoodo satellite: {}",
                gitoodo_core::logging::redact::clean_field(message)
            ));
        }
        std::process::exit(i32::from(result.is_err()));
    } else {
        runtime.block_on(serve())
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            tracing::error!(
                event = "service.fatal",
                component = "service",
                error = %message,
                "satellite stopped with an error"
            );
            gitoodo_core::logging::flush();
            crate::err(&format!(
                "gitoodo satellite: {}",
                gitoodo_core::logging::redact::clean_field(&message)
            ));
            ExitCode::FAILURE
        }
    }
}

#[cfg(unix)]
async fn serve() -> Result<(), String> {
    let state_dir = gitoodo_core::paths::state_dir().map_err(|e| e.to_string())?;
    crate::classifier::create_private_dir(&state_dir)?;
    let socket = rpc::satellite_socket_path()?;
    let listener = listen(&socket)?;
    let state = Arc::new(State::default());
    // Only the service that owns the channel gets here; a store left by an earlier run has no
    // grant behind it.
    state.logins.clear_store();
    let usage_task = tokio::spawn(poll_usage(Arc::clone(&state)));
    let hygiene_task = tokio::spawn(hygiene::rounds(Arc::clone(&state)));
    let nested_task = tokio::spawn(watch_nested(Arc::clone(&state)));
    let disk_task = tokio::spawn(hygiene::watch_disk(Arc::clone(&state)));
    let tools = Arc::clone(&state);
    let updates = tokio::spawn(crate::agent_updates::watch(move |kind| {
        lock(&tools.workers)
            .values()
            .any(|r| r.info.agent == Some(kind) && r.worker.exited().is_none())
    }));
    let clean_task = tokio::spawn(autoclean::watch(Arc::clone(&state)));
    let binary_task = tokio::spawn(watch_binary(Arc::clone(&state)));
    let turns_task = tokio::spawn(turns::watch(Arc::clone(&state)));
    let expiry_task = tokio::spawn(async {
        tokio::join!(carry::watch_expiry(), files::watch_expiry());
    });
    let offers_task = tokio::spawn(watch_offers(Arc::clone(&state)));
    let rejoin_task = tokio::spawn(watch_rejoin(Arc::clone(&state)));
    let awake_task = tokio::spawn(awake::watch(Arc::clone(&state)));
    tracing::info!(
        event = "satellite.listening",
        build = gitoodo_core::build_id::running().map_or("unknown", gitoodo_core::build_id::short),
        "satellite service listening"
    );
    let shutdown = crate::classifier::shutdown_signal();
    tokio::pin!(shutdown);
    loop {
        tokio::select! {
            () = &mut shutdown => break,
            () = state.restart.notified() => break,
            accepted = listener.accept() => {
                let (stream, _) = accepted.map_err(|e| e.to_string())?;
                tokio::spawn(handle(stream, Arc::clone(&state)));
            }
        }
    }
    usage_task.abort();
    hygiene_task.abort();
    nested_task.abort();
    disk_task.abort();
    updates.abort();
    clean_task.abort();
    binary_task.abort();
    turns_task.abort();
    expiry_task.abort();
    offers_task.abort();
    rejoin_task.abort();
    awake_task.abort();
    tracing::info!(
        event = "satellite.shutdown",
        workers = lock(&state.workers).len(),
        "shutting down; stopping the workers"
    );
    for r in lock(&state.workers).values() {
        r.worker.kill();
    }
    state.logins.clear_store();
    let _ = std::fs::remove_file(&socket);
    Ok(())
}

/// The Windows service (#958): one private named pipe instance per client; the next instance is
/// created before a connected one is handed over, so a client never finds the pipe missing.
#[cfg(windows)]
async fn serve() -> Result<(), String> {
    let pipe = rpc::satellite_socket_path()?;
    let name = pipe.to_string_lossy().into_owned();
    let mut next = gitoodo_pipe_security::create_private_pipe(&name, true)
        .map_err(|e| format!("pipe {name}: {e} (another satellite service may own it)"))?;
    let state = Arc::new(State::default());
    // Only the service that owns the channel gets here; a store left by an earlier run has no
    // grant behind it.
    state.logins.clear_store();
    let usage_task = tokio::spawn(poll_usage(Arc::clone(&state)));
    let hygiene_task = tokio::spawn(hygiene::rounds(Arc::clone(&state)));
    let nested_task = tokio::spawn(watch_nested(Arc::clone(&state)));
    let disk_task = tokio::spawn(hygiene::watch_disk(Arc::clone(&state)));
    let tools = Arc::clone(&state);
    let updates = tokio::spawn(crate::agent_updates::watch(move |kind| {
        lock(&tools.workers)
            .values()
            .any(|r| r.info.agent == Some(kind) && r.worker.exited().is_none())
    }));
    let clean_task = tokio::spawn(autoclean::watch(Arc::clone(&state)));
    let binary_task = tokio::spawn(watch_binary(Arc::clone(&state)));
    let turns_task = tokio::spawn(turns::watch(Arc::clone(&state)));
    let expiry_task = tokio::spawn(async {
        tokio::join!(carry::watch_expiry(), files::watch_expiry());
    });
    let offers_task = tokio::spawn(watch_offers(Arc::clone(&state)));
    let rejoin_task = tokio::spawn(watch_rejoin(Arc::clone(&state)));
    let awake_task = tokio::spawn(awake::watch(Arc::clone(&state)));
    tracing::info!(
        event = "satellite.listening",
        build = gitoodo_core::build_id::running().map_or("unknown", gitoodo_core::build_id::short),
        "satellite service listening"
    );
    let shutdown = crate::classifier::shutdown_signal();
    tokio::pin!(shutdown);
    let result = loop {
        tokio::select! {
            () = &mut shutdown => break Ok(()),
            () = state.restart.notified() => break Ok(()),
            connected = next.connect() => {
                if let Err(e) = connected {
                    break Err(e.to_string());
                }
                match gitoodo_pipe_security::create_private_pipe(&name, false) {
                    Ok(fresh) => {
                        let client = std::mem::replace(&mut next, fresh);
                        tokio::spawn(handle(client, Arc::clone(&state)));
                    }
                    Err(e) => break Err(format!("pipe {name}: {e}")),
                }
            }
        }
    };
    usage_task.abort();
    hygiene_task.abort();
    nested_task.abort();
    disk_task.abort();
    updates.abort();
    clean_task.abort();
    binary_task.abort();
    turns_task.abort();
    expiry_task.abort();
    offers_task.abort();
    rejoin_task.abort();
    awake_task.abort();
    tracing::info!(
        event = "satellite.shutdown",
        workers = lock(&state.workers).len(),
        "shutting down; stopping the workers"
    );
    for r in lock(&state.workers).values() {
        r.worker.kill();
    }
    state.logins.clear_store();
    result
}

/// Connects to this user's satellite service (Unix socket or named pipe).
async fn connect_service(
    socket: &std::path::Path,
) -> std::io::Result<gitoodo_core::dispatcher_client::Stream> {
    gitoodo_core::dispatcher_client::connect(socket).await
}

async fn bridge() -> Result<(), String> {
    let socket = rpc::satellite_socket_path()?;
    let first = connect_service(&socket).await;
    // Only where nothing listens is a service started: a service busy with other connections
    // (Windows: every pipe instance taken for longer than the client waits) is there, and a
    // second one only ends at once because the first owns the pipe.
    if first.as_ref().is_err_and(nothing_listens) {
        start_service()?;
    }
    let mut stream = first.ok();
    if stream.is_none() {
        // Up to ten seconds: right after waking up, the service takes longer to answer (#2538).
        for _ in 0..100 {
            tokio::time::sleep(Duration::from_millis(100)).await;
            if let Ok(s) = connect_service(&socket).await {
                stream = Some(s);
                break;
            }
        }
    }
    let stream = stream.ok_or_else(|| {
        format!("the satellite service did not start ({SATELLITE_SOCKET_NAME} in the state folder)")
    })?;
    let hangup = hangup_signal();
    pipe(
        tokio::io::stdin(),
        tokio::io::stdout(),
        stream,
        BRIDGE_IDLE,
        hangup,
    )
    .await
}

/// Whether a failed connection to the service means none runs: no socket or pipe, or a socket
/// file left behind. A busy or refused pipe has a service behind it.
fn nothing_listens(error: &std::io::Error) -> bool {
    matches!(
        error.kind(),
        std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused
    )
}

/// A bridge with no byte in either direction for this long ends: its ssh session is gone without
/// the pipe telling (a sleeping or vanished main host). Every main host connection either asks
/// and is answered within seconds or is a subscription the satellite writes to at least every
/// few seconds, so a live one never comes near it.
const BRIDGE_IDLE: Duration = Duration::from_secs(15 * 60);

/// Ends when the ssh session hangs up (SIGHUP); never on Windows, where the pipe closes instead.
async fn hangup_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        if let Ok(mut hup) = signal(SignalKind::hangup()) {
            hup.recv().await;
            return;
        }
    }
    std::future::pending::<()>().await;
}

/// Pipes `input` to the service and the service to `output` until one side ends (end of stdin,
/// the service closed the connection), the session hangs up, or nothing moved for `idle`. The
/// bridge process then exits (#965: bridges of gone sessions used to stay forever).
async fn pipe<I, O, S>(
    mut input: I,
    mut output: O,
    service: S,
    idle: Duration,
    hangup: impl std::future::Future<Output = ()>,
) -> Result<(), String>
where
    I: tokio::io::AsyncRead + Unpin,
    O: tokio::io::AsyncWrite + Unpin,
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite,
{
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    let (mut sock_read, mut sock_write) = tokio::io::split(service);
    let (mut up, mut down) = (vec![0_u8; 64 * 1024], vec![0_u8; 64 * 1024]);
    tokio::pin!(hangup);
    loop {
        tokio::select! {
            () = &mut hangup => return Ok(()),
            () = tokio::time::sleep(idle) => {
                tracing::info!(event = "satellite.bridge_idle", "no traffic; the bridge ends");
                return Ok(());
            }
            read = input.read(&mut up) => {
                let n = read.map_err(|e| e.to_string())?;
                if n == 0 {
                    return Ok(());
                }
                sock_write.write_all(&up[..n]).await.map_err(|e| e.to_string())?;
                sock_write.flush().await.map_err(|e| e.to_string())?;
            }
            read = sock_read.read(&mut down) => {
                let n = read.map_err(|e| e.to_string())?;
                if n == 0 {
                    return Ok(());
                }
                output.write_all(&down[..n]).await.map_err(|e| e.to_string())?;
                output.flush().await.map_err(|e| e.to_string())?;
            }
        }
    }
}

/// Starts the service detached from this SSH session (own process group, no terminal).
#[cfg(unix)]
fn start_service() -> Result<(), String> {
    use std::os::unix::process::CommandExt as _;
    use std::process::{Command, Stdio};
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    // macOS: workers need the unlocked keychain and the desktop's privacy approvals (#995).
    // An isolated setup (`GITOODO_STATE_DIR` / `GITOODO_CONFIG_DIR`) starts its own process
    // instead of the desktop session's shared launchd job.
    if gitoodo_core::gui_session::needed()
        && let Ok(dir) = gitoodo_core::paths::state_dir()
        && gitoodo_core::paths::is_service_state(&dir)
        && gitoodo_core::paths::config_dir()
            .is_ok_and(|c| gitoodo_core::paths::is_service_config(&c))
        && gitoodo_core::gui_session::start_satellite(&exe, &dir).is_ok()
    {
        return Ok(());
    }
    Command::new(exe)
        .arg("satellite")
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("cannot start the satellite service: {e}"))
}

/// Starts the service detached from this SSH session (#958): no console, its own process group,
/// and out of the session's job object where Windows allows it, so the service and its workers
/// outlive the connection.
#[cfg(windows)]
fn start_service() -> Result<(), String> {
    use std::os::windows::process::CommandExt as _;
    use std::process::{Command, Stdio};
    const DETACHED_PROCESS: u32 = 0x0000_0008;
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
    const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let spawn = |flags: u32| {
        Command::new(&exe)
            .arg("satellite")
            .creation_flags(flags)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
    };
    let detached = DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP;
    spawn(detached | CREATE_BREAKAWAY_FROM_JOB)
        .or_else(|_| spawn(detached))
        .map(|_| ())
        .map_err(|e| format!("cannot start the satellite service: {e}"))
}

#[cfg(not(any(unix, windows)))]
async fn serve() -> Result<(), String> {
    Err("gitoodo satellite runs on Linux, macOS and Windows only".into())
}

#[cfg(not(any(unix, windows)))]
fn start_service() -> Result<(), String> {
    Err("gitoodo satellite runs on Linux, macOS and Windows only".into())
}

/// `gitoodo ask` on a satellite: hands the question to the local service, which forwards it to the
/// main host. Returns once the main host confirmed the post.
///
/// # Errors
/// The service is not running, the main host is not connected, or the post failed.
pub async fn forward_ask(issue: &str, block: &str) -> Result<(), String> {
    let socket = rpc::satellite_socket_path()?;
    let work = async {
        let stream = connect_service(&socket)
            .await
            .map_err(|e| format!("satellite service not reachable: {e}"))?;
        let (read, mut write) = tokio::io::split(stream);
        let request = Request::Ask {
            issue: issue.to_owned(),
            block: block.to_owned(),
        };
        write_message(&mut write, &request)
            .await
            .map_err(|e| e.to_string())?;
        let mut reader = BufReader::new(read);
        match read_message::<Reply, _>(&mut reader, gitoodo_core::service_rpc::MAX_REPLY).await {
            Ok(Some(Reply::Ok)) => Ok(()),
            Ok(Some(Reply::Error { message })) => Err(message),
            Ok(_) => Err("unexpected answer from the satellite service".to_owned()),
            Err(e) => Err(e.to_string()),
        }
    };
    tokio::time::timeout(ASK_TIMEOUT + Duration::from_secs(5), work)
        .await
        .map_err(|_| "the satellite service did not answer".to_owned())?
}

/// Whether a failed satellite worker exited on a refusal of its model, mirroring local
/// `exited_on_model` (`machine_model::exit_refusal`). Checked only when `--model` was passed,
/// before any tool executed, and on a non-zero exit without `needs` or `resolved`.
fn exit_model_refused(
    worker: &PtyWorker,
    agent: Option<gitoodo_core::agent::AgentKind>,
    code: Option<u32>,
    has_model: bool,
    used_tool: bool,
    hand_back: bool,
) -> bool {
    if !code.is_some_and(|c| c != 0) || !has_model || used_tool || hand_back || agent.is_none() {
        return false;
    }
    let backlog = worker.subscribe().0;
    exit_model_refused_in(&backlog, agent, code, has_model, used_tool, hand_back)
}

/// Pure core of [`exit_model_refused`] on raw PTY `backlog` bytes.
fn exit_model_refused_in(
    backlog: &[u8],
    agent: Option<gitoodo_core::agent::AgentKind>,
    code: Option<u32>,
    has_model: bool,
    used_tool: bool,
    hand_back: bool,
) -> bool {
    if !code.is_some_and(|c| c != 0) || !has_model || used_tool || hand_back {
        return false;
    }
    let Some(kind) = agent else {
        return false;
    };
    let tail = &backlog[backlog.len().saturating_sub(16 * 1024)..];
    let text = gitoodo_core::stall::plain_text(tail);
    gitoodo_core::agent::machine_model::exit_refusal(kind, &text)
}

/// The exit code to report for a worker that ended (a success once its turn delivered one) and
/// the commands it handed its issue back for.
fn exit_of(
    run: Option<Running>,
    code: Option<u32>,
) -> (
    Option<u32>,
    Option<gitoodo_core::dispatcher_rpc::ToolNeed>,
    Option<gitoodo_core::dispatcher_rpc::ResolverReport>,
) {
    match run {
        Some(r) => (
            if r.turn.done { Some(0) } else { code },
            r.needs,
            r.resolved,
        ),
        None => (code, None, None),
    }
}

/// Which of `names` this machine has (`Request::Tools`), on a blocking thread.
async fn probe_tools(names: Vec<String>) -> Reply {
    let names: Vec<String> = names
        .into_iter()
        .filter(|n| gitoodo_core::machine_tools::valid_name(n))
        .take(64)
        .collect();
    match tokio::task::spawn_blocking(move || gitoodo_core::machine_tools::probe(&names)).await {
        Ok(found) => Reply::Tools { found },
        Err(e) => Reply::Error {
            message: e.to_string(),
        },
    }
}

/// `gitoodo worker needs` on a satellite: tells this machine's service, which ends the worker
/// and reports the need to the main host with the exit.
///
/// # Errors
/// The service is not running or refused it.
pub async fn forward_needs(
    issue: &str,
    (tools, data, desktops): (Vec<String>, Vec<String>, Vec<String>),
    resource: Option<gitoodo_core::resource_wait::ResourceNeed>,
    reason: String,
) -> Result<String, String> {
    use crate::worker_broker::NeedKind;
    let socket = rpc::satellite_socket_path()?;
    let message = if resource.is_some() {
        gitoodo_core::resource_wait::ACCEPTED.to_owned()
    } else {
        crate::worker_broker::needs_message(if !desktops.is_empty() {
            NeedKind::Desktop
        } else if data.is_empty() {
            NeedKind::Tools
        } else {
            NeedKind::Data
        })
    };
    let request = Request::Needs {
        issue: issue.to_owned(),
        tools,
        reason,
        data,
        desktops,
        resource,
    };
    match hook_to(&socket, &request, Duration::from_secs(10)).await {
        Some(Reply::Ok) => Ok(message),
        Some(Reply::Error { message }) => Err(message),
        _ => Err("the satellite service did not take the hand-back".to_owned()),
    }
}

/// `gitoodo worker input` on a satellite: this machine's service asks the main host for the local
/// input `path` and places it in the worktree.
///
/// # Errors
/// The service is not running, the main host is not connected, or it refused.
pub async fn forward_input(issue: &str, path: &str) -> Result<String, String> {
    let socket = rpc::satellite_socket_path()?;
    let request = Request::Input {
        issue: issue.to_owned(),
        path: path.to_owned(),
    };
    match hook_to(&socket, &request, INPUT_TIMEOUT + Duration::from_secs(10)).await {
        Some(Reply::Delivered { message }) => Ok(message),
        Some(Reply::Error { message }) => Err(message),
        _ => Err("the satellite service did not answer".to_owned()),
    }
}

pub(crate) async fn forward_memory(
    issue: &str,
    memory: gitoodo_core::memory::learn::WorkerMemory,
) -> Result<String, String> {
    let socket = rpc::satellite_socket_path()?;
    let request = Request::Memory {
        issue: issue.to_owned(),
        memory,
    };
    match hook_to(&socket, &request, INPUT_TIMEOUT + Duration::from_secs(10)).await {
        Some(Reply::Delivered { message }) => Ok(message),
        Some(Reply::Error { message }) => Err(message),
        _ => Err("the satellite service did not answer".to_owned()),
    }
}

/// `gitoodo worker test-run` on a satellite (#2083): this machine's service asks the main host
/// for the approval and the test account, then builds and starts the run.
///
/// # Errors
/// The service is not running, the main host is not connected, or it refused the run.
pub async fn forward_test_run(issue: &str, commit: String, stop: bool) -> Result<String, String> {
    let socket = rpc::satellite_socket_path()?;
    let request = Request::TestRun {
        issue: issue.to_owned(),
        commit,
        stop,
    };
    match hook_to(
        &socket,
        &request,
        TEST_RUN_TIMEOUT + Duration::from_secs(30),
    )
    .await
    {
        Some(Reply::Delivered { message }) => Ok(message),
        Some(Reply::Error { message }) => Err(message),
        _ => Err("the satellite service did not answer".to_owned()),
    }
}

/// `gitoodo worker resolved` on a satellite: tells this machine's service, which ends the run
/// and reports the outcome to the main host with its exit.
pub async fn forward_resolved(
    issue: &str,
    reason: String,
    requeue: bool,
    obsolete: Option<String>,
) -> Result<String, String> {
    let socket = rpc::satellite_socket_path()?;
    let message = crate::worker_broker::recorded_message(obsolete.is_some());
    let request = Request::Resolved {
        issue: issue.to_owned(),
        reason,
        requeue,
        obsolete,
    };
    match hook_to(&socket, &request, Duration::from_secs(10)).await {
        Some(Reply::Ok) => Ok(message.to_owned()),
        Some(Reply::Error { message }) => Err(message),
        _ => Err("the satellite service did not take the outcome".to_owned()),
    }
}

/// `gitoodo worker context` on a satellite: the assigned context, read by the main host with its
/// token and handed over through this machine's service.
///
/// # Errors
/// The service is not running, the main host is not connected, or it could not read the context.
pub async fn forward_context(issue: &str) -> Result<String, String> {
    forward_context_request(Request::Context {
        issue: issue.to_owned(),
    })
    .await
}

pub async fn forward_read(issue: &str, refs: Vec<String>) -> Result<String, String> {
    forward_context_request(Request::Read {
        issue: issue.to_owned(),
        refs,
    })
    .await
}

async fn forward_context_request(request: Request) -> Result<String, String> {
    let socket = rpc::satellite_socket_path()?;
    let work = async {
        let stream = connect_service(&socket)
            .await
            .map_err(|e| format!("satellite service not reachable: {e}"))?;
        let (read, mut write) = tokio::io::split(stream);
        write_message(&mut write, &request)
            .await
            .map_err(|e| e.to_string())?;
        let mut reader = BufReader::new(read);
        match read_message::<Reply, _>(&mut reader, gitoodo_core::service_rpc::MAX_REPLY).await {
            Ok(Some(Reply::Context { context })) => Ok(context),
            Ok(Some(Reply::Error { message })) => Err(message),
            Ok(_) => Err("unexpected answer from the satellite service".to_owned()),
            Err(e) => Err(e.to_string()),
        }
    };
    tokio::time::timeout(CONTEXT_TIMEOUT + Duration::from_secs(10), work)
        .await
        .map_err(|_| "the satellite service did not answer".to_owned())?
}

/// Main host: the assigned context of `issue` for a worker on satellite `host`, only while the
/// lease says the issue's worker runs there, so a satellite reads no issue it was never given.
fn check_context_lease(host: &str, issue: &str) -> Result<(), String> {
    use gitoodo_core::orchestration::dispatch::lease::{LeaseStore, file_path};
    let state_dir =
        gitoodo_core::paths::state_dir().map_err(|_| "cannot locate the lease store")?;
    let leases =
        LeaseStore::load(&file_path(&state_dir)).map_err(|_| "cannot read the lease store")?;
    if authorize_worker(&leases, host, issue, crate::dispatcher::now_secs()).is_none() {
        return Err("the worker has no live lease for this issue on this host".into());
    }
    Ok(())
}

async fn context_forwarded(host: &str, issue: &str, files: bool) -> Result<String, String> {
    check_context_lease(host, issue)?;
    let files = if files {
        crate::issue_files::Files::Inline
    } else {
        crate::issue_files::Files::Links
    };
    let context = crate::mcp::worker_context_with(issue, files)
        .await?
        .to_string();
    if context.len() > MAX_FORWARDED {
        return Err("the assigned context is too large to hand over".to_owned());
    }
    Ok(context)
}

/// A worker's request on a satellite that only the main host can carry out on the forge
/// ([`State::forward`]): a follow-up issue, a split or a dependency.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Forwarded {
    FollowUp {
        title: String,
        body: String,
        label: Option<String>,
        size: Option<String>,
        /// `--repo` (#2683): another repository of the same account; the main host checks it.
        repo: Option<String>,
    },
    Split {
        plan: String,
    },
    Blocked {
        on: Vec<String>,
        reason: String,
    },
}

impl Forwarded {
    /// The `gitoodo worker` command it came from.
    const fn command(&self) -> &'static str {
        match self {
            Self::FollowUp { .. } => "follow-up",
            Self::Split { .. } => "split",
            Self::Blocked { .. } => "blocked",
        }
    }

    /// Whether the run ends once the main host carried it out.
    const fn ends(&self) -> bool {
        !matches!(self, Self::FollowUp { .. })
    }

    /// What the worker does when the main host cannot take the request (an older build).
    const fn fallback(&self) -> &'static str {
        match self {
            Self::FollowUp { .. } => "mention the finding in the pull request description",
            Self::Split { .. } => "do the whole issue in this run",
            Self::Blocked { .. } => {
                "ask with `gitoodo ask` and name the issues that must land first"
            }
        }
    }

    /// The worker's request to this machine's service.
    fn request(self, issue: String) -> Request {
        match self {
            Self::FollowUp {
                title,
                body,
                label,
                size,
                repo,
            } => Request::FollowUp {
                issue,
                title,
                body,
                label,
                size,
                repo,
            },
            Self::Split { plan } => Request::Split { issue, plan },
            Self::Blocked { on, reason } => Request::Blocked { issue, on, reason },
        }
    }

    /// The issue and request of a worker's [`Self::request`]; `None` for any other request.
    fn of_request(request: Request) -> Option<(String, Self)> {
        Some(match request {
            Request::FollowUp {
                issue,
                title,
                body,
                label,
                size,
                repo,
            } => (
                issue,
                Self::FollowUp {
                    title,
                    body,
                    label,
                    size,
                    repo,
                },
            ),
            Request::Split { issue, plan } => (issue, Self::Split { plan }),
            Request::Blocked { issue, on, reason } => (issue, Self::Blocked { on, reason }),
            _ => return None,
        })
    }

    /// The forward on the main host's subscription.
    fn reply(self, id: u64, issue: String) -> Reply {
        match self {
            Self::FollowUp {
                title,
                body,
                label,
                size,
                repo,
            } => Reply::FollowUpForward {
                id,
                issue,
                title,
                body,
                label,
                size,
                repo,
            },
            Self::Split { plan } => Reply::SplitForward { id, issue, plan },
            Self::Blocked { on, reason } => Reply::BlockedForward {
                id,
                issue,
                on,
                reason,
            },
        }
    }

    /// The broker's action for the same request of a worker on the main host.
    fn action(self) -> gitoodo_core::dispatcher_rpc::WorkerAction {
        use gitoodo_core::dispatcher_rpc::WorkerAction;
        match self {
            Self::FollowUp {
                title,
                body,
                label,
                size,
                repo,
            } => WorkerAction::FollowUp {
                title,
                body,
                label,
                size,
                repo,
            },
            Self::Split { plan } => WorkerAction::Split { plan },
            Self::Blocked { on, reason } => WorkerAction::Blocked { on, reason },
        }
    }
}

/// `gitoodo worker follow-up|split|blocked` on a satellite: this machine's service asks the main
/// host, which checks the request against the lease and carries it out with its own token.
///
/// # Errors
/// The service is not running, the main host is not connected, or it refused the request.
pub(crate) async fn forward_worker(issue: &str, forwarded: Forwarded) -> Result<String, String> {
    let socket = rpc::satellite_socket_path()?;
    let request = forwarded.request(issue.to_owned());
    // The service reads one line of at most `MAX_REQUEST`; an escaped plan can grow past it.
    if serde_json::to_vec(&request).map_or(true, |line| line.len() as u64 >= MAX_REQUEST) {
        return Err("the request is too large to hand to the main host; shorten it".to_owned());
    }
    match hook_to(&socket, &request, FORWARD_TIMEOUT + Duration::from_secs(10)).await {
        Some(Reply::Delivered { message }) => Ok(message),
        Some(Reply::Error { message }) => Err(message),
        _ => Err("the satellite service did not answer".to_owned()),
    }
}

/// Main host: carries out the follow-up, split or dependency of the worker of `issue` on satellite
/// `host`, only while a live lease says the issue's worker runs there. The checks and the forge
/// work are the broker's own for a worker here (`worker_broker::forwarded`): the repository's
/// settings, the budgets, the plan and the references. `Err` is what the worker may read.
async fn worker_forwarded(
    hub: Option<&crate::dispatcher::Hub>,
    host: &str,
    issue: &str,
    forwarded: Forwarded,
) -> Result<String, String> {
    use gitoodo_core::orchestration::dispatch::lease::{LeaseStore, file_path};
    let refused = crate::worker_broker::refusal_of(&forwarded.clone().action());
    let Some(hub) = hub else {
        return Err(refused(
            "the main host takes no such request now; try again later",
        ));
    };
    let leases = gitoodo_core::paths::state_dir()
        .map_err(|e| e.to_string())
        .and_then(|dir| LeaseStore::load(&file_path(&dir)).map_err(|e| e.to_string()))
        .map_err(|e| {
            tracing::warn!(event = "satellite.forward_failed", host = %host, issue = %issue, error = %e, "the leases could not be read");
            refused("the main host could not read its leases; try again later")
        })?;
    let lease =
        authorize_worker(&leases, host, issue, crate::dispatcher::now_secs()).ok_or_else(|| {
            refused(&format!(
                "the issue has no live lease for a worker on {host}"
            ))
        })?;
    let meta = hub
        .satellite_meta(&lease)
        .ok_or_else(|| refused("the issue key is not valid"))?;
    let action = forwarded.action();
    let work = crate::worker_broker::forwarded(hub, &meta, &action);
    match tokio::time::timeout(HOST_FORWARD_LIMIT, work).await {
        Ok(result) => result,
        Err(_) => Err(refused("the main host took too long; try again later")),
    }
}

/// `gitoodo worker close` on a satellite (#1816): this machine's service asks the main host,
/// which checks the umbrella issue against the lease and its children and closes it.
///
/// # Errors
/// The service is not running, the main host is not connected, or it refused the close.
pub async fn forward_close(
    issue: &str,
    summary: &str,
    already_delivered: bool,
) -> Result<String, String> {
    let socket = rpc::satellite_socket_path()?;
    let request = Request::Close {
        issue: issue.to_owned(),
        summary: summary.to_owned(),
        already_delivered,
    };
    match hook_to(&socket, &request, CLOSE_TIMEOUT + Duration::from_secs(10)).await {
        Some(Reply::Delivered { message }) => Ok(message),
        Some(Reply::Error { message }) => Err(message),
        _ => Err("the satellite service did not answer".to_owned()),
    }
}

/// Main host: closes `issue` for its worker on satellite `host` (#1816, #1880), only while a live
/// lease says the issue's worker runs there, so a satellite closes no issue it was never given.
/// The main host fetches the base with its own credentials and has the satellite compare its
/// worktree against that commit.
async fn close_forwarded(
    host: &str,
    link: &Link,
    issue: &str,
    summary: &str,
    already_delivered: bool,
) -> Result<String, String> {
    use gitoodo_core::orchestration::dispatch::lease::{LeaseStore, file_path};
    let state_dir = gitoodo_core::paths::state_dir().map_err(|e| e.to_string())?;
    let leases = LeaseStore::load(&file_path(&state_dir)).map_err(|e| e.to_string())?;
    let lease = authorize_close(&leases, host, issue, crate::dispatcher::now_secs())?;
    let work = gitoodo_core::work_key::WorkKey::parse(issue)
        .ok_or_else(|| format!("{issue} is not a work key"))?;
    let number = work.issue_number().ok_or_else(|| {
        format!(
            "{}only an issue can be closed",
            crate::worker_broker::CLOSE_REFUSED
        )
    })?;
    crate::worker_broker::close_for_worker(
        (&work.account, &work.repo, number),
        (issue, &lease.branch),
        &lease.worker,
        summary,
        crate::worker_broker::CloseWorktree::Satellite(link),
        already_delivered,
    )
    .await
}

/// Sends only the base to the satellite and asks it to compare against the fetched commit ID.
pub(crate) async fn check_close_worktree(
    link: &Link,
    issue: &str,
    repo: &str,
    clone: &Path,
    base: &str,
    base_head: String,
) -> Result<bool, String> {
    use gitoodo_core::satellite_copy::{MAX_BUNDLE_BYTES, Source, Target, transfer};
    let mut session = gitoodo_core::satellite_client::Session::open(link).await?;
    let source = Source {
        clone,
        base,
        branch: None,
        branch_on_forge: false,
    };
    let target = Target {
        clone: gitoodo_core::orchestration::dispatch::satellite::clone_path(repo),
        origin: None,
    };
    let (reader, writer) = session.io();
    transfer(reader, writer, &source, &target, MAX_BUNDLE_BYTES)
        .await
        .map_err(|e| e.to_string())?;
    close_check_on(&mut session, issue, base_head).await
}

/// Compares against a forge commit when the satellite already has its objects.
pub(crate) async fn compare_close_worktree(
    link: &Link,
    issue: &str,
    base_head: String,
) -> Result<bool, String> {
    let mut session = gitoodo_core::satellite_client::Session::open(link).await?;
    close_check_on(&mut session, issue, base_head).await
}

async fn close_check_on(
    session: &mut gitoodo_core::satellite_client::Session,
    issue: &str,
    base_head: String,
) -> Result<bool, String> {
    match session
        .call(&Request::CloseCheck {
            issue: issue.to_owned(),
            base_head,
        })
        .await?
    {
        Reply::CloseChecked { changed } => Ok(changed),
        _ => Err("the worker machine did not verify the worktree".to_owned()),
    }
}

async fn memory_forwarded(
    host: &str,
    issue: &str,
    memory: &gitoodo_core::memory::learn::WorkerMemory,
) -> Result<String, String> {
    use gitoodo_core::orchestration::dispatch::lease::{LeaseStore, file_path};
    let state_dir = gitoodo_core::paths::state_dir().map_err(|e| e.to_string())?;
    let leases = LeaseStore::load(&file_path(&state_dir)).map_err(|e| e.to_string())?;
    let lease = authorize_close(&leases, host, issue, crate::dispatcher::now_secs())
        .map_err(|_| format!("the issue has no live lease for a worker on {host}"))?;
    let (account, repo, _) = crate::dispatcher::parse_key(issue)
        .ok_or_else(|| format!("{issue} is not an issue key"))?;
    // The run id limits and bundles the run's proposals (#2236); a lease of an older version
    // has none, so its start stands in.
    let run = if lease.run_id.is_empty() {
        format!("{issue}@{}", lease.acquired_at)
    } else {
        lease.run_id
    };
    crate::worker_broker::memory_for_worker((&account, &repo), (issue, &run), memory).await
}

/// Main host: may satellite `host` close `issue` (#1816)? Only while the issue's lease is live
/// and says its worker runs on that very host. The lease of the worker is returned.
///
/// # Errors
/// The worker-readable reason the close is refused.
pub fn authorize_close(
    leases: &gitoodo_core::orchestration::dispatch::lease::LeaseStore,
    host: &str,
    issue: &str,
    now: i64,
) -> Result<gitoodo_core::orchestration::dispatch::lease::WorktreeLease, String> {
    authorize_worker(leases, host, issue, now).ok_or_else(|| {
        format!(
            "{}the issue has no live lease for a worker on {host}",
            crate::worker_broker::CLOSE_REFUSED
        )
    })
}

/// Main host: the live lease of `issue` when it says the issue's worker runs on satellite `host`;
/// what a satellite's worker may ask the main host to do on the forge hangs on it.
pub fn authorize_worker(
    leases: &gitoodo_core::orchestration::dispatch::lease::LeaseStore,
    host: &str,
    issue: &str,
    now: i64,
) -> Option<gitoodo_core::orchestration::dispatch::lease::WorktreeLease> {
    use gitoodo_core::orchestration::dispatch::lease::LeaseState;
    leases
        .get(issue)
        .filter(|lease| lease.host == host && lease.state(now, 0) == LeaseState::Live)
        .cloned()
}

/// The longest a worker's `gitoodo hook` waits for this machine's service: the hook must never
/// hold the agent up.
const HOOK_TIMEOUT: Duration = Duration::from_secs(3);

/// `gitoodo hook <event>` on a satellite: hands the event to the local service, which applies it
/// to the worker it holds (`satellite_turns.rs`). Best effort: a missing, older or slow service
/// is ignored, as a missing dispatcher is on the main host.
pub async fn forward_hook(
    issue: String,
    event: rpc::HookEvent,
    usage: Option<gitoodo_core::orchestration::dispatch::usage::Snapshot>,
    cost_micros: Option<u64>,
    detail: Option<Box<gitoodo_core::agent::hook_payload::HookDetail>>,
) {
    let Ok(socket) = rpc::satellite_socket_path() else {
        return;
    };
    let request = Request::Hook {
        issue,
        event,
        usage,
        cost_micros,
        detail,
    };
    hook_to(&socket, &request, HOOK_TIMEOUT).await;
}

/// Sends one hook request to the service at `socket` and waits at most `limit` for its answer.
/// Any answer will do: an older service that does not know the request refuses it, and that is
/// as good as no service at all.
async fn hook_to(socket: &std::path::Path, request: &Request, limit: Duration) -> Option<Reply> {
    let work = async {
        let stream = connect_service(socket).await.ok()?;
        let (read, mut write) = tokio::io::split(stream);
        write_message(&mut write, request).await.ok()?;
        // Wait for the answer, so the service has read the line before the pipe closes.
        let mut reader = BufReader::new(read);
        read_message::<Reply, _>(&mut reader, gitoodo_core::service_rpc::MAX_REPLY)
            .await
            .ok()
            .flatten()
    };
    tokio::time::timeout(limit, work).await.ok().flatten()
}

/// `gitoodo worker push|pr` on a satellite (#582): hands the finished branch to the local service,
/// which bundles it for the main host. Returns the main host's summary once the branch is pushed
/// (and the pull request opened).
///
/// # Errors
/// The service is not running, the main host is not connected or refused, or the push failed.
pub async fn forward_deliver(
    issue: &str,
    (pr, replace): (bool, bool),
    (title, body): (Option<String>, Option<String>),
    replies: Option<String>,
) -> Result<String, String> {
    let socket = rpc::satellite_socket_path()?;
    let work = async {
        let stream = connect_service(&socket)
            .await
            .map_err(|e| format!("satellite service not reachable: {e}"))?;
        let (read, mut write) = tokio::io::split(stream);
        let run_id = std::env::var(gitoodo_core::logging::run::RUN_ID_ENV)
            .ok()
            .filter(|id| !id.is_empty());
        let request = Request::Deliver {
            issue: issue.to_owned(),
            pr,
            title,
            body,
            replace,
            replies,
            run_id,
        };
        write_message(&mut write, &request)
            .await
            .map_err(|e| e.to_string())?;
        let mut reader = BufReader::new(read);
        match read_message::<Reply, _>(&mut reader, gitoodo_core::service_rpc::MAX_REPLY).await {
            Ok(Some(Reply::Delivered { message })) => Ok(message),
            Ok(Some(Reply::Error { message })) => Err(message),
            Ok(_) => Err("unexpected answer from the satellite service".to_owned()),
            Err(e) => Err(e.to_string()),
        }
    };
    tokio::time::timeout(DELIVER_TIMEOUT + Duration::from_secs(10), work)
        .await
        .map_err(|_| "the satellite service did not answer".to_owned())?
}

/// Main host: may satellite `host` deliver `branch` of `issue` from run `run_id`? Only while the
/// lease table says the issue's worker runs on that very host with that very branch (#582), so a
/// satellite cannot push or open a pull request for work it was never given, and only for the
/// run the lease names (#2345): a delivery of an earlier attempt still on its way never lands
/// under the lease of the next one ([`LeaseStore::delivery_fits`]).
///
/// [`LeaseStore::delivery_fits`]: gitoodo_core::orchestration::dispatch::lease::LeaseStore::delivery_fits
///
/// # Errors
/// The readable reason the delivery is refused.
pub fn authorize_delivery(
    leases: &gitoodo_core::orchestration::dispatch::lease::LeaseStore,
    host: &str,
    issue: &str,
    (branch, run_id): (&str, Option<&str>),
) -> Result<(), String> {
    if leases.delivery_fits(host, issue, branch, run_id) {
        return Ok(());
    }
    Err(format!(
        "{host} holds no lease on {issue} for branch {branch} of this run; the delivery was refused"
    ))
}

fn authorize_delivery_file(
    lease_file: &std::path::Path,
    host: &str,
    issue: &str,
    target: (&str, Option<&str>),
) -> Result<(), String> {
    let leases = gitoodo_core::orchestration::dispatch::lease::LeaseStore::load(lease_file)
        .map_err(|_| "the lease file is unreadable on the main host".to_owned())?;
    authorize_delivery(&leases, host, issue, target)
}

/// Main host: pushes a forwarded bundle and opens the pull request with the connected account.
/// Failures are logged and written to the activity feed, the lease stays, so the issue waits for
/// the worker's retry instead of being lost. The text is token-free.
async fn deliver_forwarded(
    host: &str,
    link: &Link,
    fleet: &crate::fleet::Fleet,
    forward: Reply,
) -> Result<String, String> {
    let Reply::DeliverForward {
        issue,
        branch,
        pr,
        title,
        body,
        bundle,
        replaces,
        replace,
        replies,
        run_id,
        ..
    } = forward
    else {
        return Err("not a delivery".into());
    };
    // Opening the pull request on behalf of the satellite is the run's `pr.open` step (#749).
    let step = pr
        .then(|| lease_run_id(&issue))
        .flatten()
        .map(|id| run::Step::start("pr.open", run::RunRef::new(&id, &issue).on(host)));
    let progress = crate::worker_cmd::DeliveryProgress::default();
    let bundle_bytes = bundle.len() / 4 * 3;
    let outcome = async {
        let state_dir = gitoodo_core::paths::state_dir().map_err(|e| e.to_string())?;
        let lease_file = gitoodo_core::orchestration::dispatch::lease::file_path(&state_dir);
        let check_lease =
            || authorize_delivery_file(&lease_file, host, &issue, (&branch, run_id.as_deref()));
        // Fast fail before decoding and fetching; the authoritative check runs again under the
        // delivery hold right before `push_ref` (#2345).
        check_lease()?;
        let before_push = || fleet.hold_delivery(&issue, check_lease);
        let bytes = base64::Engine::decode(&base64::engine::general_purpose::STANDARD, bundle)
            .map_err(|_| "the bundle is not valid base64".to_owned())?;
        let command = if pr {
            crate::worker_cmd::WorkerCommand::Pr {
                title,
                body,
                replace,
                replies,
            }
        } else {
            crate::worker_cmd::WorkerCommand::Push
        };
        // A forge that did not answer once is tried again after a short wait, within the same
        // limit (#1491): the worker then never hears of it.
        let deadline = tokio::time::Instant::now() + HOST_DELIVER_LIMIT;
        let mut attempt = 0;
        let delivered = loop {
            let left = deadline.saturating_duration_since(tokio::time::Instant::now());
            let tried = tokio::time::timeout(
                left,
                crate::worker_cmd::deliver_bundle(
                    command.clone(),
                    &issue,
                    &branch,
                    &bytes,
                    replaces.as_deref(),
                    &progress,
                    Some(&before_push),
                ),
            )
            .await
            .map_err(|_| {
                format!(
                    "the main host timed out delivering the branch ({})",
                    phase_text(progress.phase())
                )
            })?;
            let wait = match &tried {
                Err((message, None)) => retry_wait(attempt, message, left),
                _ => None,
            };
            let Some(wait) = wait else {
                break tried;
            };
            attempt += 1;
            tracing::info!(
                event = "satellite.delivery_retry",
                host = %host,
                issue = %issue,
                attempt,
                wait_secs = wait.as_secs(),
                phase = progress.phase().unwrap_or("-"),
                "the forge did not answer; delivering again"
            );
            tokio::time::sleep(wait).await;
        };
        match delivered {
            Ok(message) => Ok(message),
            Err((message, None)) => Err(message),
            // The forge's branch moved on: its commits go to the worker, which integrates them
            // and delivers again. Nothing is pushed over them.
            Err((message, Some(ahead))) => Err(
                match send_forge_branch(link, &issue, &branch, &ahead).await {
                    Ok(()) => format!(
                        "{message}. They are now in this repository as origin/{branch}: bring \
                         them in (`git rebase origin/{branch}`, or `git merge origin/{branch}`), \
                         resolve any conflicts, run the checks and deliver again"
                    ),
                    Err(e) => format!(
                        "{message}. They could not be sent to this machine ({e}); deliver again \
                         in a minute, and if it keeps failing ask with `gitoodo ask`"
                    ),
                },
            ),
        }
    }
    .await;
    if let Some(step) = step {
        step.result("delivery_failed", &outcome);
    }
    // What each phase took, for a slow delivery's diagnosis (#1491, `docs/logging.md`).
    let (phases, reused_copy) = progress.summary();
    match &outcome {
        Ok(_) => {
            tracing::info!(
                event = "satellite.delivered",
                host = %host,
                issue = %issue,
                bundle_bytes,
                reused_copy,
                phases = %phases,
                "branch delivered"
            );
            if let Ok(dir) = gitoodo_core::paths::state_dir() {
                gitoodo_core::activity::record_in(
                    &dir,
                    &gitoodo_core::activity::Record::delivered(&issue, host),
                );
            }
        }
        Err(message) => {
            tracing::warn!(
                event = "satellite.delivery_failed",
                host = %host,
                issue = %issue,
                error = %message,
                bundle_bytes,
                reused_copy,
                phase = progress.phase().unwrap_or("-"),
                phases = %phases,
                "branch delivery failed"
            );
            if let Ok(dir) = gitoodo_core::paths::state_dir() {
                gitoodo_core::activity::record_in(
                    &dir,
                    &gitoodo_core::activity::Record::delivery_failed(&issue, host, message),
                );
            }
        }
    }
    outcome
}

/// How long a delivery waits before its next attempt after `message` failed the `attempt`-th
/// retry (0 for the first try), with `left` of its time remaining; `None` when it gives up:
/// after two retries, on a failure a retry does not change (refused, conflicting, invalid), or
/// when too little time is left for another push.
fn retry_wait(attempt: u32, message: &str, left: Duration) -> Option<Duration> {
    use gitoodo_core::activity::Cause;
    let wait = match attempt {
        0 => Duration::from_secs(5),
        1 => Duration::from_secs(15),
        _ => return None,
    };
    // git's words for a connection that broke off or a forge that was briefly unavailable.
    const PASSING: [&str; 6] = [
        "rpc failed",
        "remote end hung up",
        "early eof",
        "error: 502",
        "error: 503",
        "error: 504",
    ];
    let lower = message.to_ascii_lowercase();
    let passing = matches!(
        gitoodo_core::activity::cause_of(message),
        Cause::Network | Cause::ForgeServer
    ) || PASSING.iter().any(|p| lower.contains(p));
    (passing && left > wait + Duration::from_secs(30)).then_some(wait)
}

/// A delivery phase (`worker_cmd::DeliveryProgress`) in the words of a timeout's reason.
fn phase_text(phase: Option<&str>) -> &'static str {
    match phase {
        Some("base_fetch") => "while fetching the base branch from the forge",
        Some("bundle_apply") => "while unpacking the worker's commits",
        Some("forge_branch") => "while reading the branch on the forge",
        Some("push") => "while pushing to the forge",
        Some("pull_request") => "while opening the pull request",
        _ => "while preparing",
    }
}

/// Main host: sends the forge's worker branch and base, fetched into the refused delivery's
/// scratch repository, to the satellite's copy of the issue's repository (#965), so its worker
/// finds them as `origin/<branch>`. The token stays here; only git objects travel.
async fn send_forge_branch(
    link: &Link,
    issue: &str,
    branch: &str,
    ahead: &crate::worker_cmd::ForgeAhead,
) -> Result<(), String> {
    use gitoodo_core::satellite_copy::{MAX_BUNDLE_BYTES, Source, Target, transfer};
    let (_, repo, _) = crate::dispatcher::parse_key(issue).ok_or("invalid issue key")?;
    let (mut session, _) = gitoodo_core::satellite_client::hello(link).await?;
    let source = Source {
        clone: ahead.fetched.path(),
        base: &ahead.base,
        branch: Some(branch),
        branch_on_forge: true,
    };
    let target = Target {
        clone: gitoodo_core::orchestration::dispatch::satellite::clone_path(&repo),
        origin: None,
    };
    let (reader, writer) = session.io();
    transfer(reader, writer, &source, &target, MAX_BUNDLE_BYTES)
        .await
        .map(drop)
        .map_err(|e| e.to_string())
}

/// Run ID in the main host's lease of `issue`, if any (#749).
fn lease_run_id(issue: &str) -> Option<String> {
    use gitoodo_core::orchestration::dispatch::lease::{LeaseStore, file_path};
    let state_dir = gitoodo_core::paths::state_dir().ok()?;
    let leases = LeaseStore::load(&file_path(&state_dir)).ok()?;
    leases
        .get(issue)
        .map(|l| l.run_id.clone())
        .filter(|id| !id.is_empty())
}

/// First wait after a lost satellite question subscription (#2425).
const SUBSCRIPTION_BACKOFF_MIN: Duration = Duration::from_secs(20);
/// Longest wait between reconnect attempts of an offline satellite (#2425).
const SUBSCRIPTION_BACKOFF_MAX: Duration = Duration::from_secs(5 * 60);
/// How long a subscription must stay up before a later disconnect counts as a fresh outage
/// and resets the backoff (#2425).
const SUBSCRIPTION_STABLE: Duration = Duration::from_secs(30);

/// Decision for one disconnect or failed connect attempt of [`SubscriptionBackoff`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct DisconnectPlan {
    /// Emit `satellite.subscription_lost` at `warn` (first loss of an outage); further failed
    /// retries of the same outage log at `debug`.
    warn: bool,
    /// Total failed or unstable attempts in the current outage (1-based).
    attempts: u32,
    /// Jittered wait before the next reconnect attempt.
    wait: Duration,
}

/// Reconnect backoff and log-hygiene state for one satellite's [`watch_asks`] loop (#2425).
///
/// Doubles from `min` to `max` with ±20% jitter (capped at `max`). Resets on a stable session
/// (`>= stable_after`) or when `Fleet` signals the host came back online.
#[derive(Debug, Clone)]
struct SubscriptionBackoff {
    min: Duration,
    max: Duration,
    stable_after: Duration,
    /// Current exponential step (0-based before increment); reset on stable session or wake.
    step: u32,
    /// Total failed/unstable attempts in the current outage (for `satellite.subscription_restored`).
    outage_attempts: u32,
    /// Whether the initial `warn` for the current outage has been emitted.
    outage_warned: bool,
}

impl Default for SubscriptionBackoff {
    fn default() -> Self {
        Self::new(
            SUBSCRIPTION_BACKOFF_MIN,
            SUBSCRIPTION_BACKOFF_MAX,
            SUBSCRIPTION_STABLE,
        )
    }
}

impl SubscriptionBackoff {
    const fn new(min: Duration, max: Duration, stable_after: Duration) -> Self {
        Self {
            min,
            max,
            stable_after,
            step: 0,
            outage_attempts: 0,
            outage_warned: false,
        }
    }

    /// Jittered delay for 1-based `step`: doubles from `min` to `max` with ±20% jitter,
    /// never exceeding `max`.
    fn delay_for(&self, step: u32, random: u8) -> Duration {
        let shift = step.saturating_sub(1).min(16);
        let base = self.min.saturating_mul(1_u32 << shift).min(self.max);
        let low = (base / 5) * 4;
        let high = ((base / 5) * 6).min(self.max);
        let span = high.saturating_sub(low);
        low + span * u32::from(random) / 255
    }

    /// Called once the satellite acknowledges `Request::Subscribe`. Returns `Some(attempts)` once
    /// when recovering from a prior outage so `satellite.subscription_restored` is logged once.
    fn on_established(&mut self) -> Option<u32> {
        if self.outage_warned {
            self.outage_warned = false;
            Some(self.outage_attempts.max(1))
        } else {
            None
        }
    }

    /// Called when `Fleet` signals the host came back online or a pause/disable ended: resets the
    /// backoff step so a transient retry starts from `min`, while keeping `outage_warned` so
    /// recovery still logs `satellite.subscription_restored` without duplicate warnings.
    fn on_host_online(&mut self) {
        self.step = 0;
    }

    /// Records a disconnect or failed connect attempt; resets first when the session stayed up
    /// for at least `stable_after`.
    fn on_disconnect(&mut self, connected_for: Option<Duration>, random: u8) -> DisconnectPlan {
        if connected_for.is_some_and(|d| d >= self.stable_after) {
            self.step = 0;
            self.outage_attempts = 0;
            self.outage_warned = false;
        }
        self.step = self.step.saturating_add(1);
        self.outage_attempts = self.outage_attempts.saturating_add(1);
        let warn = !self.outage_warned && self.outage_attempts == 1;
        self.outage_warned = true;
        let wait = self.delay_for(self.step, random);
        DisconnectPlan {
            warn,
            attempts: self.outage_attempts,
            wait,
        }
    }
}

fn random_jitter_byte() -> u8 {
    let mut buf = [0_u8; 1];
    let _ = getrandom::fill(&mut buf);
    buf[0]
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HostGate {
    Connect,
    Disabled,
    Sleeping,
    Paused(Duration),
}

fn host_gate(
    name: &str,
    fleet: &crate::fleet::Fleet,
    hub: Option<&Arc<crate::dispatcher::Hub>>,
) -> HostGate {
    if fleet.is_host_disabled(name) {
        return HostGate::Disabled;
    }
    if !fleet.has_workers(name) {
        if fleet.is_host_sleeping(name) {
            return HostGate::Sleeping;
        }
        if let Some(remaining) = hub.and_then(|h| h.machine_pause_remaining(name)) {
            return HostGate::Paused(remaining);
        }
    }
    HostGate::Connect
}

async fn wait_optional_watch(rx: &mut Option<tokio::sync::watch::Receiver<u64>>) -> bool {
    match rx.as_mut() {
        Some(rx) => rx.changed().await.is_ok(),
        None => std::future::pending().await,
    }
}

async fn wait_for_wake_or_sleep(
    wait: Option<Duration>,
    fleet_wake: &mut tokio::sync::watch::Receiver<u64>,
    pause_wake: &mut Option<tokio::sync::watch::Receiver<u64>>,
) -> Option<bool> {
    match wait {
        Some(delay) => tokio::select! {
            () = tokio::time::sleep(delay) => Some(false),
            changed = fleet_wake.changed() => changed.ok().map(|()| true),
            changed = wait_optional_watch(pause_wake) => changed.then_some(true),
        },
        None => tokio::select! {
            changed = fleet_wake.changed() => changed.ok().map(|()| true),
            changed = wait_optional_watch(pause_wake) => changed.then_some(true),
        },
    }
}

async fn run_subscription_attempt<F, Fut>(
    name: &str,
    fleet: &crate::fleet::Fleet,
    backoff: &mut SubscriptionBackoff,
    connect: &mut F,
) -> (Option<Duration>, String)
where
    F: FnMut(oneshot::Sender<()>) -> Fut,
    Fut: Future<Output = Result<(), String>>,
{
    let (est_tx, mut est_rx) = oneshot::channel();
    let fut = connect(est_tx);
    tokio::pin!(fut);
    let mut est_open = true;
    let mut established_at: Option<tokio::time::Instant> = None;
    let error = loop {
        tokio::select! {
            biased;
            est = &mut est_rx, if est_open => {
                est_open = false;
                if est.is_ok() {
                    established_at = Some(tokio::time::Instant::now());
                    if let Some(attempts) = backoff.on_established() {
                        tracing::info!(
                            event = "satellite.subscription_restored",
                            host = %name,
                            attempts,
                            "question subscription to the satellite restored"
                        );
                        // Back after an outage (#2541): waiting work starts now, not at the
                        // next regular poll.
                        fleet.poll_now(name);
                    }
                }
            }
            res = &mut fut => {
                break res.err().unwrap_or_else(|| "connection closed".to_owned());
            }
        }
    };
    (established_at.map(|since| since.elapsed()), error)
}

/// Main host: keeps a subscription to one satellite and posts the questions its workers forward.
/// The token stays here; the satellite only ever sees the finished block. Reconnects with
/// exponential backoff, jitter, and wake signals from `Fleet`/dispatcher until the process ends
/// (#2425). A posted question parks the worker there; `fleet` learns it at once, so the
/// dispatcher releases the lease before a quick answer re-claims the issue.
pub async fn watch_asks(
    name: String,
    link: Link,
    fleet: crate::fleet::Fleet,
    hub: Option<Arc<crate::dispatcher::Hub>>,
) {
    watch_asks_with(
        name.clone(),
        fleet.clone(),
        hub.clone(),
        SubscriptionBackoff::default(),
        move |established| {
            let (name, link, fleet, hub) = (name.clone(), link.clone(), fleet.clone(), hub.clone());
            async move { subscription(&name, &link, &fleet, hub.as_ref(), Some(established)).await }
        },
    )
    .await;
}

async fn watch_asks_with<F, Fut>(
    name: String,
    fleet: crate::fleet::Fleet,
    hub: Option<Arc<crate::dispatcher::Hub>>,
    mut backoff: SubscriptionBackoff,
    mut connect: F,
) where
    F: FnMut(oneshot::Sender<()>) -> Fut,
    Fut: Future<Output = Result<(), String>>,
{
    let mut fleet_wake = fleet.host_wake(&name);
    let mut pause_wake = hub.as_ref().map(|h| h.subscribe_pause_wake());
    loop {
        let _ = fleet_wake.borrow_and_update();
        if let Some(rx) = pause_wake.as_mut() {
            let _ = rx.borrow_and_update();
        }
        match host_gate(&name, &fleet, hub.as_ref()) {
            gate @ (HostGate::Disabled | HostGate::Sleeping) => {
                tracing::debug!(
                    event = "satellite.subscription_paused",
                    host = %name,
                    reason = if gate == HostGate::Sleeping { "sleeping" } else { "disabled" },
                    "waiting for the satellite before reconnecting the question subscription"
                );
                if wait_for_wake_or_sleep(None, &mut fleet_wake, &mut pause_wake)
                    .await
                    .is_none()
                {
                    return;
                }
                backoff.on_host_online();
                continue;
            }
            HostGate::Paused(remaining) => {
                tracing::debug!(
                    event = "satellite.subscription_paused",
                    host = %name,
                    reason = "machine_paused",
                    wait_secs = remaining.as_secs(),
                    "satellite is paused; waiting before reconnecting question subscription"
                );
                let Some(woken) =
                    wait_for_wake_or_sleep(Some(remaining), &mut fleet_wake, &mut pause_wake).await
                else {
                    return;
                };
                if woken && fleet.is_host_online(&name) {
                    backoff.on_host_online();
                }
                continue;
            }
            HostGate::Connect => {}
        }
        let (connected_for, message) =
            run_subscription_attempt(&name, &fleet, &mut backoff, &mut connect).await;
        let plan = backoff.on_disconnect(connected_for, random_jitter_byte());
        if plan.warn {
            tracing::warn!(
                event = "satellite.subscription_lost",
                host = %name,
                error = %message,
                retry_in_secs = plan.wait.as_secs(),
                "question subscription to the satellite lost; reconnecting"
            );
        } else {
            tracing::debug!(
                event = "satellite.subscription_lost",
                host = %name,
                error = %message,
                attempt = plan.attempts,
                retry_in_secs = plan.wait.as_secs(),
                offline = !fleet.is_host_online(&name),
                "question subscription to the satellite still unavailable; backing off"
            );
        }
        let Some(woken) =
            wait_for_wake_or_sleep(Some(plan.wait), &mut fleet_wake, &mut pause_wake).await
        else {
            return;
        };
        if woken && (fleet.is_host_online(&name) || !fleet.is_host_disabled(&name)) {
            backoff.on_host_online();
        }
    }
}

/// Receive the next non-read forward and return completed reads on the same subscription.
async fn next_forward<R, W, F>(
    reader: &mut BufReader<R>,
    writer: &mut W,
    reads: &mut tokio::task::JoinSet<Request>,
    limit: Duration,
    read: impl Fn(String, Vec<String>) -> F,
) -> Result<Option<Reply>, String>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
    F: Future<Output = Result<serde_json::Value, String>> + Send + 'static,
{
    loop {
        // read_message owns its partial line. Keep polling the same future while sending
        // completions so a split SSH frame survives an intervening write.
        let frame = read_message(reader, gitoodo_core::service_rpc::MAX_REPLY);
        tokio::pin!(frame);
        let frame = loop {
            tokio::select! {
                Some(done) = reads.join_next(), if !reads.is_empty() => {
                    let response = done.map_err(|e| e.to_string())?;
                    write_message(writer, &response).await.map_err(|e| e.to_string())?;
                }
                incoming = &mut frame => break incoming.map_err(|e| e.to_string())?,
            }
        };
        let Some(Reply::ReadForward { id, issue, refs }) = frame else {
            return Ok(frame);
        };
        if reads.len() >= 32 {
            let busy = Request::ReadDone {
                id,
                context: None,
                error: Some("too many concurrent reads".into()),
            };
            write_message(writer, &busy)
                .await
                .map_err(|e| e.to_string())?;
            continue;
        }
        let batch = read(issue, refs);
        reads.spawn(async move {
            let result = tokio::time::timeout(limit, batch).await;
            let (context, error) = match result {
                Ok(Ok(items)) => (Some(items.to_string()), None),
                Ok(Err(error)) => (None, Some(error)),
                Err(_) => (None, Some("forge read timed out".into())),
            };
            Request::ReadDone { id, context, error }
        });
    }
}

/// The id, issue and request of a follow-up, split or blocked forward; `None` for any other reply.
fn forwarded_of(forward: Reply) -> Option<(u64, String, Forwarded)> {
    Some(match forward {
        Reply::FollowUpForward {
            id,
            issue,
            title,
            body,
            label,
            size,
            repo,
        } => (
            id,
            issue,
            Forwarded::FollowUp {
                title,
                body,
                label,
                size,
                repo,
            },
        ),
        Reply::SplitForward { id, issue, plan } => (id, issue, Forwarded::Split { plan }),
        Reply::BlockedForward {
            id,
            issue,
            on,
            reason,
        } => (id, issue, Forwarded::Blocked { on, reason }),
        _ => return None,
    })
}

async fn open_subscription(link: &Link) -> Result<gitoodo_core::satellite_client::Session, String> {
    use gitoodo_core::satellite_client::{
        HelloError, Session, handshake_passive, ssh_program_name,
    };

    let mut session = match handshake_passive(&ssh_program_name(), link).await {
        Ok((session, _)) => session,
        // Keep forwarding for workers on an older build while an update waits for them.
        Err(failure) if matches!(failure.error, HelloError::Mismatch { .. }) => {
            Session::open(link).await?
        }
        Err(failure) => return Err(failure.error.to_string()),
    };
    session.send(&Request::Subscribe { rejoin: true }).await?;
    Ok(session)
}

async fn subscription(
    name: &str,
    link: &Link,
    fleet: &crate::fleet::Fleet,
    hub: Option<&Arc<crate::dispatcher::Hub>>,
    mut established: Option<oneshot::Sender<()>>,
) -> Result<(), String> {
    let mut session = open_subscription(link).await?;
    let mut reads = tokio::task::JoinSet::new();
    loop {
        let (reader, writer) = session.io();
        let forward = next_forward(
            reader,
            writer,
            &mut reads,
            HOST_READ_LIMIT,
            |issue, refs| {
                let lease = check_context_lease(name, &issue);
                async move {
                    lease?;
                    crate::mcp::worker_read(&issue, &refs).await
                }
            },
        )
        .await?;
        if forward.is_some()
            && let Some(tx) = established.take()
        {
            let _ = tx.send(());
        }
        match forward {
            Some(Reply::AskForward { id, issue, block }) => {
                let error = crate::ask_cmd::post_block(&issue, &block).await.err();
                if error.is_none() {
                    fleet.note_parked(&issue);
                }
                session.send(&Request::AskDone { id, error }).await?;
            }
            Some(Reply::MemoryForward { id, issue, memory }) => {
                let (message, error) = match memory_forwarded(name, &issue, &memory).await {
                    Ok(message) => (Some(message), None),
                    Err(error) => (None, Some(error)),
                };
                session
                    .send(&Request::MemoryDone { id, message, error })
                    .await?;
            }
            Some(
                forward @ (Reply::FollowUpForward { .. }
                | Reply::SplitForward { .. }
                | Reply::BlockedForward { .. }),
            ) => {
                let Some((id, issue, forwarded)) = forwarded_of(forward) else {
                    continue;
                };
                let ends = forwarded.ends();
                let split = matches!(forwarded, Forwarded::Split { .. });
                let (message, error) =
                    match worker_forwarded(hub.map(|h| &**h), name, &issue, forwarded).await {
                        Ok(message) => (Some(message), None),
                        Err(error) => (None, Some(error)),
                    };
                if error.is_none() && ends {
                    // The satellite ends the worker without an exit record; the run ends here.
                    fleet.note_ended(&issue, split);
                }
                session
                    .send(&Request::ForwardDone { id, message, error })
                    .await?;
            }
            Some(Reply::ContextForward { id, issue, files }) => {
                let (context, error) = match context_forwarded(name, &issue, files).await {
                    Ok(context) => (Some(context), None),
                    Err(error) => (None, Some(error)),
                };
                session
                    .send(&Request::ContextDone { id, context, error })
                    .await?;
            }
            Some(Reply::CloseForward {
                id,
                issue,
                summary,
                already_delivered,
            }) => {
                let (message, error) =
                    match close_forwarded(name, link, &issue, &summary, already_delivered).await {
                        Ok(message) => (Some(message), None),
                        Err(error) => (None, Some(error)),
                    };
                if error.is_none() {
                    fleet.note_closed(&issue);
                }
                session
                    .send(&Request::CloseDone { id, message, error })
                    .await?;
            }
            Some(Reply::InputForward {
                id,
                issue,
                cwd,
                path,
            }) => {
                let (message, error) =
                    match crate::inputs_fetch::forwarded(name, link, &issue, &cwd, &path).await {
                        Ok(message) => (Some(message), None),
                        Err(error) => (None, Some(error)),
                    };
                session
                    .send(&Request::InputDone { id, message, error })
                    .await?;
            }
            Some(Reply::TestRunForward { id, issue, commit }) => {
                let (grant, error) =
                    match crate::test_run_cmd::forwarded(name, &issue, &commit).await {
                        Ok(grant) => (Some(grant), None),
                        Err(error) => (None, Some(error)),
                    };
                session
                    .send(&Request::TestRunDone { id, grant, error })
                    .await?;
            }
            Some(forward @ Reply::DeliverForward { .. }) => {
                let Reply::DeliverForward { id, .. } = &forward else {
                    continue;
                };
                let id = *id;
                let (message, error) = match deliver_forwarded(name, link, fleet, forward).await {
                    Ok(message) => (Some(message), None),
                    Err(error) => (None, Some(error)),
                };
                session
                    .send(&Request::DeliverDone { id, message, error })
                    .await?;
            }
            Some(Reply::Rejoin { reason }) => {
                tracing::info!(
                    event = "satellite.rejoined",
                    host = %name,
                    reason = reason.as_str(),
                    "the satellite woke or joined a network; polling it now"
                );
                fleet.poll_now(name);
            }
            Some(_) => {}
            None => return Err("connection closed".into()),
        }
    }
}

/// A Claude Code program the main host named by a path that does not exist here (its own
/// configured path, `/…/claude` or `C:\…\claude.exe`): only its name, found on this host's
/// `PATH`. A bare name or a path that exists here stays.
/// Whether the worker program of a Claude Code spawn is Claude Code's own CLI (`claude`, with a
/// folder or `.exe`/`.cmd`), not a custom worker program.
fn is_claude_program(program: &str) -> bool {
    let name = program.rsplit(['/', '\\']).next().unwrap_or(program);
    let lower = name.to_ascii_lowercase();
    ["claude", "claude.exe", "claude.cmd"].contains(&lower.as_str())
}

fn own_program(program: String) -> String {
    let name = program.rsplit(['/', '\\']).next().unwrap_or(&program);
    if name == program || std::path::Path::new(&program).exists() {
        return program;
    }
    let lower = name.to_ascii_lowercase();
    let stem = [".exe", ".cmd", ".bat"]
        .iter()
        .find_map(|ext| {
            lower
                .ends_with(ext)
                .then(|| &name[..name.len() - ext.len()])
        })
        .unwrap_or(name);
    stem.to_owned()
}

/// The program of a spawn request and whether it runs in the clean environment. A worker of
/// another agent than Claude Code (#442) is found and checked on this host by `resolve`; the
/// main host's program name is not trusted as a path. `Err` is the token-free reason.
/// The arguments of a restart that picks the worker's agent session in `cwd` up again (after an
/// update of this machine or a switch of the account): the session found here, else the
/// original start (`args`) in the kept worktree, where the work so far is on disk.
fn resumed_args(
    issue: &str,
    agent: Option<gitoodo_core::agent::AgentKind>,
    program: &str,
    args: Vec<String>,
    cwd: &std::path::Path,
    since: i64,
) -> Vec<String> {
    // A program of its own (not an agent's CLI) has no session Gitoodo can resume.
    if agent.is_none() && !is_claude_program(program) {
        return args;
    }
    let kind = agent.unwrap_or(gitoodo_core::agent::AgentKind::ClaudeCode);
    let homes = gitoodo_core::agent::cleanup::Homes::from_env();
    match gitoodo_core::agent::resume::resume_in(&homes, kind, program, &args, cwd, since) {
        Some(resumed) => {
            tracing::info!(event = "satellite.worker_resumed", issue = %issue, agent = ?kind, "worker resumes its session");
            resumed
        }
        None => {
            tracing::info!(event = "satellite.resume_missing", issue = %issue, agent = ?kind, "no session to resume; the worker starts afresh in its worktree");
            args
        }
    }
}

/// `args` with a fresh Claude Code session id when their preset one is used in `cwd` already
/// (a restart with the start's arguments, by a main host that did not ask for a resume or
/// whose session was not found): Claude Code would refuse it and exit at once ("Session ID …
/// is already in use").
fn unused_session(
    issue: &str,
    agent: Option<gitoodo_core::agent::AgentKind>,
    program: &str,
    args: Vec<String>,
    cwd: &std::path::Path,
) -> Vec<String> {
    if agent.is_none() && !is_claude_program(program) {
        return args;
    }
    let kind = agent.unwrap_or(gitoodo_core::agent::AgentKind::ClaudeCode);
    let Some(home) = gitoodo_core::agent::cleanup::Homes::from_env().claude else {
        return args;
    };
    match gitoodo_core::agent::resume::fresh_session(&home, kind, program, &args, cwd) {
        Some(fresh) => {
            tracing::info!(event = "satellite.session_renewed", issue = %issue, "the preset session is used already; the worker starts with a fresh one");
            fresh
        }
        None => args,
    }
}

fn launch(
    program: String,
    agent: Option<gitoodo_core::agent::AgentKind>,
    resolve: impl FnOnce(gitoodo_core::agent::AgentKind) -> agent_worker::WorkerLaunch,
) -> Result<(String, bool), String> {
    match agent.map(resolve) {
        None => Ok((own_program(program), false)),
        Some(agent_worker::WorkerLaunch::Ready { program }) => {
            Ok((program.display().to_string(), true))
        }
        Some(agent_worker::WorkerLaunch::Skip { reason }) => Err(reason),
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::{
        Forwarded, State, authorize_close, authorize_delivery, authorize_worker, launch, lock,
        make_bundle, model_arg, note_installed, take_usage, usage_demand, worker_forwarded,
    };

    #[tokio::test]
    async fn a_stalled_read_allows_other_forwards_and_expires() {
        use super::{
            BufReader, MAX_REQUEST, Reply, Request, next_forward, read_message, write_message,
        };
        use std::time::Duration;
        let (peer, host) = tokio::io::duplex(8192);
        let (input, mut output) = tokio::io::split(host);
        let (responses, mut requests) = tokio::io::split(peer);
        let mut responses = BufReader::new(responses);
        let host = tokio::spawn(async move {
            let mut input = BufReader::new(input);
            let mut reads = tokio::task::JoinSet::new();
            next_forward(
                &mut input,
                &mut output,
                &mut reads,
                Duration::from_millis(100),
                |issue, _| async move {
                    if issue == "slow" {
                        std::future::pending().await
                    } else {
                        Ok(serde_json::json!([]))
                    }
                },
            )
            .await
            .unwrap()
        });
        for (id, issue) in [(1, "slow"), (2, "fast")] {
            write_message(
                &mut requests,
                &Reply::ReadForward {
                    id,
                    issue: issue.into(),
                    refs: vec!["#3".into()],
                },
            )
            .await
            .unwrap();
        }
        // The next frame starts arriving while the two reads are still outstanding.
        use tokio::io::AsyncWriteExt;
        let frame = serde_json::to_vec(&Reply::Ok).unwrap();
        requests.write_all(&frame[..1]).await.unwrap();
        tokio::time::timeout(Duration::from_secs(3), async {
            assert!(matches!(
                read_message(&mut responses, MAX_REQUEST).await.unwrap(),
                Some(Request::ReadDone {
                    id: 2,
                    context: Some(_),
                    error: None
                })
            ));
            assert!(matches!(
                read_message(&mut responses, MAX_REQUEST).await.unwrap(),
                Some(Request::ReadDone {
                    id: 1,
                    context: None,
                    error: Some(_)
                })
            ));
        })
        .await
        .expect("reads should complete independently");
        requests.write_all(&frame[1..]).await.unwrap();
        requests.write_all(b"\n").await.unwrap();
        assert_eq!(host.await.unwrap(), Some(Reply::Ok));
    }

    /// #2251: a satellite read the Gemini group's limits for an Antigravity worker on Claude; it
    /// takes the model from the worker's arguments, like the main host.
    #[test]
    fn the_workers_model_comes_from_its_arguments() {
        let args = |a: &[&str]| a.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert_eq!(
            model_arg(&args(&["--model", "claude-sonnet-4-6", "-p"])),
            Some("claude-sonnet-4-6")
        );
        assert_eq!(
            model_arg(&args(&["--model=gemini-3-pro"])),
            Some("gemini-3-pro")
        );
        assert_eq!(model_arg(&args(&["--yolo"])), None);
        assert!(gitoodo_core::antigravity_usage::third_party(model_arg(
            &args(&["--model", "claude-opus-4-6"])
        )));
        assert!(!gitoodo_core::antigravity_usage::third_party(model_arg(
            &args(&[])
        )));
    }

    /// hpbox, 2026-11-24: after an update the satellite ran for 30 minutes without a finished
    /// usage round, its report named no agent, and the main computer told the user that the
    /// coding agent was missing there. Until the first round ends, the report names what is
    /// installed (usage unknown): the main host waits for the figures instead.
    #[test]
    fn the_report_names_the_installed_agents_before_the_first_usage_round() {
        use gitoodo_core::agent::AgentKind;
        use gitoodo_core::orchestration::dispatch::pool::UsageWait;
        let state = State::default();
        assert!(lock(&state.providers).is_empty());
        note_installed(&state, |agent| agent == AgentKind::Codex);
        let providers = lock(&state.providers).clone();
        let codex = providers
            .iter()
            .find(|p| p.agent == AgentKind::Codex)
            .unwrap();
        let claude = providers
            .iter()
            .find(|p| p.agent == AgentKind::ClaudeCode)
            .unwrap();
        // Installed: not "missing", its usage is still being checked.
        assert_eq!(codex.wait_at(0, 90, true), Some(UsageWait::Checking));
        assert_eq!(codex.wait_at(0, 90, false), None);
        // Not installed: still "not ready", as a finished round reports it.
        assert_eq!(claude.wait_at(0, 90, true), Some(UsageWait::NotReady));
        // A finished round's report is never replaced.
        lock(&state.providers).retain(|p| p.agent == AgentKind::Codex);
        note_installed(&state, |_| true);
        assert_eq!(lock(&state.providers).len(), 1);
    }

    /// A cleanup scan walks and measures every worktree, tens of seconds on a large Windows
    /// disk. It ran on the service's runtime, so while the main host's cleanup round scanned,
    /// other requests waited and the Windows pipe refused new clients (hpbox: 20-40 s per
    /// round). It runs off the runtime now: on a single-threaded runtime the service still
    /// answers while a scan is held.
    #[tokio::test]
    async fn a_slow_cleanup_scan_does_not_hold_up_other_requests() {
        use super::{Reply, Request, handle, hygiene::scan_hold};
        use gitoodo_core::dispatcher_rpc::HygieneScope;
        use gitoodo_core::service_rpc::{read_message, write_message};
        use std::sync::Arc;
        use std::sync::atomic::Ordering;
        use std::time::{Duration, Instant};
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("worktrees").to_string_lossy().into_owned();
        let scope = HygieneScope {
            clone_root: dir.path().join("clones").to_string_lossy().into_owned(),
            worktree_root: root.clone(),
            branch_prefix: "gitoodo".into(),
            base_branch: "main".into(),
            bases: Default::default(),
            min_free_disk_mb: None,
            min_free_disk_percent: None,
            min_free_floor_mb: None,
            min_free_floor_percent: None,
            cleanup: None,
            held: None,
        };
        scan_hold::hold(&root);
        let state = Arc::new(State::default());
        let (mut scan, near) = tokio::io::duplex(1 << 16);
        tokio::spawn(handle(near, Arc::clone(&state)));
        write_message(&mut scan, &Request::HygieneScan { scope })
            .await
            .unwrap();
        let start = Instant::now();
        while !scan_hold::ENTERED.load(Ordering::SeqCst)
            && start.elapsed() < Duration::from_secs(10)
        {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(
            scan_hold::ENTERED.load(Ordering::SeqCst),
            "the scan started"
        );
        let (mut other, near) = tokio::io::duplex(1 << 16);
        tokio::spawn(handle(near, Arc::clone(&state)));
        write_message(&mut other, &Request::List).await.unwrap();
        let mut reader = tokio::io::BufReader::new(&mut other);
        let answered = read_message::<Reply, _>(&mut reader, 1 << 20).await;
        let waited = start.elapsed();
        let scan_still_held = !scan_hold::LEFT.load(Ordering::SeqCst);
        scan_hold::release();
        assert!(matches!(answered, Ok(Some(_))), "{answered:?}");
        assert!(
            scan_still_held && waited < Duration::from_secs(2),
            "the other request waited {waited:?} for the scan"
        );
        let mut reader = tokio::io::BufReader::new(&mut scan);
        let found = read_message::<Reply, _>(&mut reader, 1 << 20).await;
        assert!(
            matches!(found, Ok(Some(Reply::HygieneFound { .. }))),
            "{found:?}"
        );
    }

    /// #1491: a forge that did not answer is tried again twice, 5 and 15 s later, while time is
    /// left; a refusal or a conflict is not.
    #[test]
    fn a_delivery_retries_a_passing_forge_fault_with_backoff() {
        use std::time::Duration;
        let left = Duration::from_secs(170);
        let timeout = "push: fatal: unable to access: Operation timed out";
        assert_eq!(
            super::retry_wait(0, timeout, left),
            Some(Duration::from_secs(5))
        );
        assert_eq!(
            super::retry_wait(1, timeout, left),
            Some(Duration::from_secs(15))
        );
        assert_eq!(super::retry_wait(2, timeout, left), None);
        assert_eq!(super::retry_wait(0, timeout, Duration::from_secs(20)), None);
        assert_eq!(
            super::retry_wait(
                0,
                "error: RPC failed; HTTP 503 curl 22 The requested URL returned error: 503",
                left
            ),
            Some(Duration::from_secs(5))
        );
        assert_eq!(
            super::retry_wait(0, "the bundle does not apply to the base branch", left),
            None
        );
        assert_eq!(super::retry_wait(0, "403 Forbidden", left), None);
    }

    /// #1464: with another build installed, the service looks every few seconds whether its
    /// last worker ended, so it switches right after; otherwise once a minute.
    #[test]
    fn a_waiting_service_switches_soon_after_its_last_worker() {
        assert_eq!(super::binary_wait(true), super::IDLE_CHECK);
        assert_eq!(super::binary_wait(false), super::BINARY_CHECK);
        assert!(super::IDLE_CHECK.as_secs() <= 5);
    }

    /// #1465: the hello names the commit and the protocol, so a main host on another system
    /// can tell this build from its own.
    #[test]
    fn the_hello_names_commit_and_protocol() {
        let gitoodo_core::dispatcher_rpc::Reply::Hello {
            commit, protocol, ..
        } = State::default().hello()
        else {
            panic!("not a hello");
        };
        assert_eq!(protocol, Some(gitoodo_core::dispatcher_rpc::PROTOCOL));
        assert_eq!(commit.as_deref(), gitoodo_core::build_id::commit());
    }

    /// A Windows worker machine started a second service, which died at once ("another
    /// satellite service may own it"), whenever a bridge found the busy pipe: only a missing
    /// service is started.
    #[test]
    fn a_bridge_starts_the_service_only_where_none_listens() {
        use std::io::{Error, ErrorKind};
        assert!(super::nothing_listens(&Error::from(ErrorKind::NotFound)));
        assert!(super::nothing_listens(&Error::from(
            ErrorKind::ConnectionRefused
        )));
        // A busy or refused pipe: a service is there.
        assert!(!super::nothing_listens(&Error::from(
            ErrorKind::PermissionDenied
        )));
        assert!(!super::nothing_listens(&Error::other("busy")));
    }

    /// #965: a bridge whose ssh session ended (stdin closed) ends, also while the service side
    /// stays open; nothing keeps the process waiting.
    #[tokio::test]
    async fn the_bridge_ends_when_its_stdin_closes() {
        let (stdin_far, stdin) = tokio::io::duplex(1024);
        let (stdout, _stdout_far) = tokio::io::duplex(1024);
        let (service, _service_far) = tokio::io::duplex(1024);
        drop(stdin_far);
        let ended = tokio::time::timeout(
            Duration::from_secs(2),
            super::pipe(
                stdin,
                stdout,
                service,
                Duration::from_secs(600),
                std::future::pending(),
            ),
        )
        .await;
        assert_eq!(ended.expect("ends at once"), Ok(()));
    }

    /// The bytes go both ways; the bridge ends when the service closes, on a hangup, and after
    /// the idle time without traffic.
    #[tokio::test]
    async fn the_bridge_pipes_and_ends_on_hangup_close_or_idle() {
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
        let (mut stdin_far, stdin) = tokio::io::duplex(1024);
        let (stdout, mut stdout_far) = tokio::io::duplex(1024);
        let (service, mut service_far) = tokio::io::duplex(1024);
        let bridge = tokio::spawn(super::pipe(
            stdin,
            stdout,
            service,
            Duration::from_secs(600),
            std::future::pending(),
        ));
        stdin_far.write_all(b"ping\n").await.unwrap();
        let mut got = [0_u8; 5];
        service_far.read_exact(&mut got).await.unwrap();
        assert_eq!(&got, b"ping\n");
        service_far.write_all(b"pong\n").await.unwrap();
        stdout_far.read_exact(&mut got).await.unwrap();
        assert_eq!(&got, b"pong\n");
        drop(service_far);
        let ended = tokio::time::timeout(Duration::from_secs(2), bridge).await;
        assert_eq!(
            ended.expect("ends when the service closes").unwrap(),
            Ok(())
        );

        let (_a, stdin) = tokio::io::duplex(64);
        let (stdout, _b) = tokio::io::duplex(64);
        let (service, _c) = tokio::io::duplex(64);
        let hung_up = tokio::time::timeout(
            Duration::from_secs(2),
            super::pipe(stdin, stdout, service, Duration::from_secs(600), async {}),
        )
        .await;
        assert_eq!(hung_up.expect("ends on a hangup"), Ok(()));

        let (_a, stdin) = tokio::io::duplex(64);
        let (stdout, _b) = tokio::io::duplex(64);
        let (service, _c) = tokio::io::duplex(64);
        let idle = tokio::time::timeout(
            Duration::from_secs(2),
            super::pipe(
                stdin,
                stdout,
                service,
                Duration::from_millis(50),
                std::future::pending(),
            ),
        )
        .await;
        assert_eq!(idle.expect("ends after the idle time"), Ok(()));
    }

    /// #965: the first start on a machine without a copy clones it from the credential-free
    /// address with the machine's own git; a copy that cannot be made is a `checkout:` error
    /// that names git's reason, and leaves nothing behind.
    #[test]
    fn a_missing_copy_is_cloned_on_first_use() {
        let dir = tempfile::tempdir().unwrap();
        let origin = dir.path().join("origin");
        let git = |cwd: &std::path::Path, args: &[&str]| {
            let out = std::process::Command::new("git")
                .current_dir(cwd)
                .args(args)
                .env("GIT_AUTHOR_NAME", "t")
                .env("GIT_AUTHOR_EMAIL", "t@example.invalid")
                .env("GIT_COMMITTER_NAME", "t")
                .env("GIT_COMMITTER_EMAIL", "t@example.invalid")
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "{args:?}: {}",
                String::from_utf8_lossy(&out.stderr)
            );
        };
        std::fs::create_dir_all(&origin).unwrap();
        git(&origin, &["init", "-q", "-b", "dev"]);
        std::fs::write(origin.join("f"), "x").unwrap();
        git(&origin, &["add", "f"]);
        git(&origin, &["commit", "-qm", "c"]);
        let url = format!("file://{}", origin.display());
        let clone = dir
            .path()
            .join("home")
            .join("gitoodo")
            .join("repos")
            .join("o")
            .join("r");
        super::ensure_copy(&clone, Some(&url)).unwrap();
        assert!(clone.join(".git").exists(), "cloned");
        // The worktree is cut from it as on any start.
        let wt = dir.path().join("wt");
        gitoodo_core::orchestration::dispatch::worktree::create(&clone, &wt, "b", "dev", true)
            .unwrap();
        assert_eq!(std::fs::read_to_string(wt.join("f")).unwrap(), "x");
        // A second start uses the copy as it is.
        super::ensure_copy(&clone, None).unwrap();

        let missing = dir.path().join("other");
        let err = super::ensure_copy(&missing, Some("file:///nonexistent/repo")).unwrap_err();
        assert!(
            err.starts_with("checkout: could not create the copy of other"),
            "{err}"
        );
        assert!(!missing.exists(), "nothing left behind");
        assert_eq!(
            gitoodo_core::orchestration::dispatch::fault::FaultKind::of(&format!(
                "satellite: {err}"
            )),
            gitoodo_core::orchestration::dispatch::fault::FaultKind::NoCheckout
        );
        let err = super::ensure_copy(&missing, None).unwrap_err();
        assert!(err.starts_with("checkout: "), "{err}");
    }

    /// #2269: OpenCode, Pi and the ACP agent are reported too, so the main host gives their
    /// share only to machines where they can start; the ACP agent is never ready here.
    #[test]
    fn agents_without_usage_figures_say_whether_they_can_start() {
        use gitoodo_core::agent::AgentKind;
        use gitoodo_core::agent::worker as agent_worker;
        use gitoodo_core::orchestration::dispatch::usage::Problem;
        use gitoodo_core::orchestration::dispatch::usage::Tracker;
        let reports = super::unmetered_reports(&[Tracker::default(), Tracker::default()], 1000);
        let agents: Vec<_> = reports.iter().map(|r| r.agent).collect();
        assert_eq!(agents, [AgentKind::OpenCode, AgentKind::Pi, AgentKind::Acp]);
        for report in &reports {
            let ready = report.agent != AgentKind::Acp
                && matches!(
                    agent_worker::resolve(report.agent),
                    agent_worker::WorkerLaunch::Ready { .. }
                );
            assert_eq!(report.ready, ready, "{:?}", report.agent);
            assert_eq!(
                report.usage.problem,
                Some(if ready {
                    Problem::Unsupported
                } else {
                    Problem::NotInstalled
                })
            );
        }
        assert!(!reports[2].ready);
        assert!(reports.iter().all(|r| r.locked_until.is_none()));
        // The limit an OpenCode or Pi worker reported locks that agent's login here.
        let (mut claude, mut gemini, mut antigravity) = Default::default();
        let mut unmetered = [Tracker::default(), Tracker::default()];
        super::take_notices(
            vec![(AgentKind::Pi, Some(1600))],
            (&mut claude, &mut gemini, &mut antigravity, &mut unmetered),
            1000,
        );
        let reports = super::unmetered_reports(&unmetered, 1000);
        let locks: Vec<_> = reports.iter().map(|r| r.locked_until).collect();
        assert_eq!(locks, [None, Some(1600), None]);
    }

    /// #994: a dead login replaces the old values with "not signed in"; a mere failure keeps
    /// both the values and that knowledge, and a good report clears it.
    #[test]
    fn a_dead_login_is_reported_apart_from_a_failed_query() {
        use gitoodo_core::codex_usage::Report;
        use gitoodo_core::orchestration::dispatch::usage::{
            Poller, Problem, Snapshot, Source, Tracker, Window,
        };
        let now = 1_000_000;
        let full = Snapshot {
            seven_day: Some(Window {
                percent: 100,
                resets_at: Some(now + 3600),
            }),
            ..Snapshot::default()
        };
        let (mut tracker, mut blocked, mut poller) =
            (Tracker::default(), false, Poller::new(300, 3600));
        let mut take = |result: Result<Report, bool>, at: i64| {
            take_usage(
                (&mut tracker, &mut blocked, &mut poller),
                result,
                None,
                Source::CodexAppServer,
                at,
            );
            (tracker.status(at), blocked, poller.next_at())
        };
        let (status, _, _) = take(
            Ok(Report {
                snapshot: full.clone(),
                blocked: true,
            }),
            now,
        );
        assert_eq!(status.seven_day.map(|w| w.percent), Some(100));
        assert_eq!(status.problem, None);
        let (status, blocked_now, next) = take(Err(true), now + 300);
        assert_eq!(status.problem, Some(Problem::NotSignedIn));
        assert!(
            status.seven_day.is_none(),
            "no limit is claimed for a dead login"
        );
        assert!(!blocked_now);
        assert_eq!(next, now + 600, "signing in again shows at the normal pace");
        let (status, _, _) = take(Err(false), now + 600);
        assert_eq!(status.problem, Some(Problem::NotSignedIn));
        let (_, _, next) = take(Err(false), now + 900);
        assert_eq!(next, now + 1500, "failed queries back off");
        let (status, _, _) = take(
            Ok(Report {
                snapshot: full,
                blocked: false,
            }),
            now + 5000,
        );
        assert_eq!(status.problem, None);
    }

    #[test]
    fn refreshing_codex_preserves_a_known_expired_login() {
        use gitoodo_core::orchestration::dispatch::usage::{Poller, Problem, Tracker};

        let mut tracker = Tracker::default();
        tracker.set_problem(Some(Problem::NotSignedIn));
        super::refresh_codex(&mut tracker, &mut Poller::new(300, 3600));
        assert_eq!(tracker.problem(), Some(Problem::NotSignedIn));
    }

    /// #2047: a worker machine asks the Claude usage endpoint no more often than the main host
    /// (every 15 minutes after a success), keeps the server's `Retry-After` when it is throttled
    /// and never asks a throttled endpoint sooner than a healthy one.
    #[test]
    fn a_throttled_usage_query_waits_for_the_server() {
        use gitoodo_core::codex_usage::Report;
        use gitoodo_core::orchestration::dispatch::usage::{
            OAUTH_POLL_SUCCESS_SECS, Poller, Snapshot, Source, Tracker,
        };
        let now = 1_000_000;
        let (mut tracker, mut blocked, mut poller) = (Tracker::default(), false, Poller::oauth());
        let mut take = |result: Result<Report, bool>, throttled, at: i64| {
            take_usage(
                (&mut tracker, &mut blocked, &mut poller),
                result,
                throttled,
                Source::Oauth,
                at,
            );
            poller.next_at()
        };
        let ok = Report {
            snapshot: Snapshot::default(),
            blocked: false,
        };
        assert_eq!(take(Ok(ok), None, now), now + OAUTH_POLL_SUCCESS_SECS);
        let at = now + OAUTH_POLL_SUCCESS_SECS;
        assert_eq!(
            take(Err(false), Some(Some(3600)), at),
            at + 3600,
            "the server's wait holds"
        );
        let at = at + 3600;
        assert_eq!(
            take(Err(false), Some(None), at),
            at + OAUTH_POLL_SUCCESS_SECS,
            "a throttle without a wait still rests as long as after a success"
        );
    }

    /// A limit stop's lock (a worker's `stop-failure` hook) outlives the next usage query, so the
    /// worker it stopped still gets its "continue"; a report with room ends it at once.
    #[test]
    fn a_limit_stop_survives_the_next_usage_query() {
        use gitoodo_core::codex_usage::Report;
        use gitoodo_core::orchestration::dispatch::usage::{
            Poller, Snapshot, Source, Tracker, Window,
        };
        let now = 1_000_000;
        let at = |percent| Snapshot {
            five_hour: Some(Window {
                percent,
                resets_at: Some(now + 3600),
            }),
            ..Snapshot::default()
        };
        let (mut tracker, mut blocked, mut poller) =
            (Tracker::default(), false, Poller::new(300, 3600));
        tracker.record(at(100), Source::StatusLine, now);
        tracker.limit_reached(now);
        let full = Report {
            snapshot: at(100),
            blocked: false,
        };
        take_usage(
            (&mut tracker, &mut blocked, &mut poller),
            Ok(full),
            None,
            Source::Oauth,
            now + 10,
        );
        assert_eq!(tracker.locked_until(now + 10), Some(now + 3600));
        let room = Report {
            snapshot: at(20),
            blocked: false,
        };
        take_usage(
            (&mut tracker, &mut blocked, &mut poller),
            Ok(room),
            None,
            Source::Oauth,
            now + 20,
        );
        assert!(!tracker.locked(now + 20));
        assert!(tracker.take_unlock(now + 20), "the stopped workers go on");
    }
    use gitoodo_core::agent::AgentKind;
    use gitoodo_core::agent::worker::resolve_in;
    use gitoodo_core::dispatcher_rpc::{HookEvent, Reply, Request};
    use gitoodo_core::orchestration::dispatch::lease::{LeaseStore, WorktreeLease};
    use std::time::Duration;

    #[test]
    fn a_remote_worker_runs_the_agent_installed_on_the_satellite() {
        let bin = tempfile::tempdir().unwrap();
        let home = tempfile::tempdir().unwrap();
        let dirs = [bin.path().to_path_buf()];
        let find = |kind| resolve_in(kind, &dirs, Some(home.path()));

        // Claude Code (no agent): the program as sent, inherited environment.
        assert_eq!(
            launch("claude".into(), None, find),
            Ok(("claude".into(), false))
        );
        // The main host's own path to it means nothing here: found by name on this host.
        for sent in [
            "/Users/someone/.local/bin/claude",
            r"C:\Users\Some One\.local\bin\claude.exe",
        ] {
            assert_eq!(
                launch(sent.into(), None, find),
                Ok(("claude".into(), false))
            );
        }
        let here = bin.path().join("claude-wrapper").display().to_string();
        std::fs::write(&here, "#!/bin/sh\n").unwrap();
        assert_eq!(launch(here.clone(), None, find), Ok((here, false)));
        // Gemini missing here: refused with the plain reason, nothing started.
        let missing = launch("gemini".into(), Some(AgentKind::Gemini), find).unwrap_err();
        assert!(missing.contains("not found"), "{missing}");

        // Installed and logged in on the satellite: its own path, clean environment.
        let program = bin.path().join("gemini");
        std::fs::write(&program, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(
            &program,
            std::os::unix::fs::PermissionsExt::from_mode(0o755),
        )
        .unwrap();
        let creds = home.path().join(".gemini/oauth_creds.json");
        std::fs::create_dir_all(creds.parent().unwrap()).unwrap();
        std::fs::write(&creds, "never read").unwrap();
        assert_eq!(
            launch("gemini".into(), Some(AgentKind::Gemini), find),
            Ok((program.display().to_string(), true))
        );
    }

    fn lease(work: &str, host: &str, branch: &str) -> WorktreeLease {
        WorktreeLease {
            work: work.into(),
            host: host.into(),
            worker: "w".into(),
            branch: branch.into(),
            worktree: "/w".into(),
            acquired_at: 0,
            renewed_at: 0,
            expires_at: i64::MAX,
            run_id: String::new(),
            owner: None,
        }
    }

    #[test]
    fn a_satellite_delivers_only_for_the_lease_it_holds() {
        let mut leases = LeaseStore::default();
        leases
            .acquire(lease("a/o/r#1", "sat1", "gitoodo/1"), 0, 3600, 0)
            .unwrap();
        assert!(authorize_delivery(&leases, "sat1", "a/o/r#1", ("gitoodo/1", None)).is_ok());
        // Another satellite, another branch and an issue without lease are all refused.
        assert!(authorize_delivery(&leases, "sat2", "a/o/r#1", ("gitoodo/1", None)).is_err());
        assert!(authorize_delivery(&leases, "sat1", "a/o/r#1", ("other", None)).is_err());
        assert!(authorize_delivery(&leases, "sat1", "a/o/r#2", ("gitoodo/1", None)).is_err());
    }

    /// #2345: the next attempt on the same satellite works on the same branch; a delivery of the
    /// attempt before it that arrives late is refused, the one of the lease's run is taken.
    #[test]
    fn a_late_delivery_of_the_previous_run_is_refused() {
        let mut leases = LeaseStore::default();
        let mut next = lease("a/o/r#1", "sat1", "gitoodo/1");
        next.run_id = "r-2".into();
        leases.acquire(next, 0, 3600, 0).unwrap();
        let refused = authorize_delivery(&leases, "sat1", "a/o/r#1", ("gitoodo/1", Some("r-1")));
        assert!(refused.unwrap_err().contains("refused"));
        assert!(authorize_delivery(&leases, "sat1", "a/o/r#1", ("gitoodo/1", Some("r-2"))).is_ok());
    }

    /// #1816: a satellite closes an umbrella only for a live lease of its own worker; the refusal
    /// is one the worker may read.
    #[test]
    fn a_satellite_closes_only_the_umbrella_it_holds_the_lease_for() {
        let mut leases = LeaseStore::default();
        leases
            .acquire(lease("a/o/r#1", "sat1", "gitoodo/1"), 0, 3600, 0)
            .unwrap();
        let held = authorize_close(&leases, "sat1", "a/o/r#1", 10).unwrap();
        assert_eq!(held.worker, "w");
        // Another satellite, an issue without lease and an expired lease are all refused.
        for (host, issue, now) in [
            ("sat2", "a/o/r#1", 10),
            ("sat1", "a/o/r#2", 10),
            ("sat1", "a/o/r#1", 10_000),
        ] {
            let refused = authorize_close(&leases, host, issue, now).unwrap_err();
            assert!(
                refused.starts_with(crate::worker_broker::CLOSE_REFUSED),
                "{refused}"
            );
        }
    }

    /// `Request::Close` and its forward survive the wire as the main host and satellite read them.
    #[test]
    fn close_messages_survive_the_wire() {
        let request = Request::Close {
            issue: "a/o/r#1".into(),
            summary: "All three children delivered the goals.".into(),
            already_delivered: false,
        };
        let text = serde_json::to_string(&request).unwrap();
        assert_eq!(serde_json::from_str::<Request>(&text).unwrap(), request);
        let forward = Reply::CloseForward {
            id: 7,
            issue: "a/o/r#1".into(),
            summary: "done".into(),
            already_delivered: false,
        };
        let text = serde_json::to_string(&forward).unwrap();
        assert_eq!(serde_json::from_str::<Reply>(&text).unwrap(), forward);
        let done = Request::CloseDone {
            id: 7,
            message: None,
            error: Some("issue not closed: #2 is still open".into()),
        };
        let text = serde_json::to_string(&done).unwrap();
        assert_eq!(serde_json::from_str::<Request>(&text).unwrap(), done);
    }

    #[test]
    fn delivery_messages_survive_the_wire() {
        let request = Request::Deliver {
            issue: "a/o/r#1".into(),
            pr: true,
            title: None,
            body: Some("b".into()),
            replace: true,
            replies: Some("[]".into()),
            run_id: Some("r-1".into()),
        };
        let wire = serde_json::to_string(&request).unwrap();
        assert_eq!(serde_json::from_str::<Request>(&wire).unwrap(), request);
        let forward = Reply::DeliverForward {
            id: 7,
            issue: "a/o/r#1".into(),
            branch: "gitoodo/1".into(),
            pr: false,
            title: None,
            body: None,
            bundle: "AAAA".into(),
            replaces: Some("abc".into()),
            replace: false,
            replies: None,
            run_id: Some("r-1".into()),
        };
        let wire = serde_json::to_string(&forward).unwrap();
        assert_eq!(serde_json::from_str::<Reply>(&wire).unwrap(), forward);
        // An older satellite sends no `replaces`: still a delivery, one that replaces nothing.
        let older = wire.replace(r#","replaces":"abc""#, "");
        assert!(!older.contains("replaces"));
        let Reply::DeliverForward { replaces, .. } = serde_json::from_str(&older).unwrap() else {
            panic!("not a delivery");
        };
        assert_eq!(replaces, None);
        // An older satellite sends no run (#2345): only a lease without an ID accepts this delivery.
        let unrun = wire.replace(r#","run_id":"r-1""#, "");
        assert!(!unrun.contains("run_id"));
        let Reply::DeliverForward { run_id, .. } = serde_json::from_str(&unrun).unwrap() else {
            panic!("not a delivery");
        };
        assert_eq!(run_id, None);
        // `replace` travels only when set (#1644): older peers read every other delivery as
        // before, and a message without it asks for no replace.
        assert!(!wire.contains("\"replace\""));
        let plain = r#"{"cmd":"deliver","issue":"a/o/r#1","pr":true}"#;
        let Request::Deliver {
            replace, run_id, ..
        } = serde_json::from_str::<Request>(plain).unwrap()
        else {
            panic!("not a delivery");
        };
        assert!(!replace);
        assert_eq!(run_id, None);
        assert!(
            serde_json::to_string(&request)
                .unwrap()
                .contains("\"replace\":true")
        );
    }

    /// #2345: a late `Request::Deliver` from an earlier run (or without a run id) after a new
    /// run took the issue's slot on the satellite is refused and never gets the successor's
    /// `run_id`.
    #[tokio::test]
    async fn a_late_deliver_request_from_an_earlier_run_does_not_get_the_successors_run_id() {
        let state = std::sync::Arc::new(State::default());
        let key = "a/o/r#14";
        let dir = tempfile::tempdir().unwrap();
        let mut spawn = sleeper(key, dir.path());
        if let Request::Spawn { run_id, .. } = &mut spawn {
            *run_id = Some("r-2".into());
        }
        assert_eq!(call(&state, &spawn).await, Some(Reply::Ok));
        lock(&state.workers).get_mut(key).unwrap().assigned =
            Some(("gitoodo/14".into(), "dev".into()));
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        *lock(&state.subscriber) = Some(tx);

        for stale in [Some("r-1".to_owned()), None] {
            let reply = state
                .deliver(key.into(), (true, false), (None, None), None, stale)
                .await;
            let Reply::Error { message } = reply else {
                panic!("expected refusal, got {reply:?}");
            };
            assert!(message.contains("refused"), "{message}");
            assert!(
                rx.try_recv().is_err(),
                "stale delivery must not be forwarded under the successor's run_id"
            );
        }
        let _ = call(&state, &Request::Kill { issue: key.into() }).await;
    }

    /// #2634 on a satellite: the bundle holds only commits, so `worker pr` with changes that are
    /// not committed is refused there with the files and the fix, and nothing is forwarded.
    #[tokio::test]
    async fn a_satellite_pr_with_uncommitted_changes_is_refused_with_the_fix() {
        let state = std::sync::Arc::new(State::default());
        let key = "a/o/r#15";
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        git(p, &["init", "--quiet", "-b", "main"]);
        git(p, &["commit", "--quiet", "--allow-empty", "-m", "base"]);
        git(p, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
        git(p, &["checkout", "--quiet", "-b", "gitoodo/15"]);
        git(p, &["commit", "--quiet", "--allow-empty", "-m", "work"]);
        std::fs::write(p.join("left.txt"), "not committed").unwrap();
        let mut spawn = sleeper(key, p);
        if let Request::Spawn { run_id, .. } = &mut spawn {
            *run_id = Some("r-1".into());
        }
        assert_eq!(call(&state, &spawn).await, Some(Reply::Ok));
        lock(&state.workers).get_mut(key).unwrap().assigned =
            Some(("gitoodo/15".into(), "main".into()));
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        *lock(&state.subscriber) = Some(tx);

        let reply = state
            .deliver(
                key.into(),
                (true, false),
                (None, None),
                None,
                Some("r-1".into()),
            )
            .await;
        let Reply::Error { message } = reply else {
            panic!("expected refusal, got {reply:?}");
        };
        assert!(
            message.starts_with("not delivered: the worktree has changes that are not committed")
                && message.contains("git add -A && git commit")
                && message.contains("left.txt"),
            "{message}"
        );
        assert!(
            rx.try_recv().is_err(),
            "nothing is forwarded to the main host"
        );
        let _ = call(&state, &Request::Kill { issue: key.into() }).await;
    }

    /// #2345: if the lease switches from `r-1` to `r-2` after initial authorization (while the
    /// bundle is decoded or fetched), the pre-push hold refuses the push and never marks the
    /// issue as delivering.
    #[test]
    fn hold_delivery_refuses_push_after_lease_switches_to_next_run() {
        let dir = tempfile::tempdir().unwrap();
        let path = gitoodo_core::orchestration::dispatch::lease::file_path(dir.path());
        let mut leases = LeaseStore::default();
        let mut first = lease("a/o/r#1", "sat1", "gitoodo/1");
        first.run_id = "r-1".into();
        leases.acquire(first, 0, 3600, 0).unwrap();
        leases.save(&path).unwrap();

        let check = || {
            let current = LeaseStore::load(&path).map_err(|_| "unreadable".to_owned())?;
            authorize_delivery(&current, "sat1", "a/o/r#1", ("gitoodo/1", Some("r-1")))
        };
        assert!(check().is_ok(), "initial authorization succeeds");

        // Lease moves to the next attempt before `push_ref` runs.
        let _ = leases.release("a/o/r#1", None);
        let mut second = lease("a/o/r#1", "sat1", "gitoodo/1");
        second.run_id = "r-2".into();
        leases.acquire(second, 10, 3600, 0).unwrap();
        leases.save(&path).unwrap();

        let fleet = crate::fleet::Fleet::default();
        let err = fleet.hold_delivery("a/o/r#1", check).err().unwrap();
        assert!(err.contains("refused"), "{err}");
        assert!(!fleet.is_delivering("a/o/r#1"));
    }

    fn git(dir: &std::path::Path, args: &[&str]) {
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

    #[tokio::test]
    async fn the_bundle_holds_the_new_commits_and_an_empty_branch_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        git(p, &["init", "--quiet", "-b", "main"]);
        git(p, &["commit", "--quiet", "--allow-empty", "-m", "base"]);
        git(p, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
        git(p, &["branch", "gitoodo/1"]);
        let empty = make_bundle(p, "gitoodo/1", "main").await.unwrap_err();
        assert!(empty.contains("no commits"), "{empty}");
        git(p, &["checkout", "--quiet", "gitoodo/1"]);
        git(p, &["commit", "--quiet", "--allow-empty", "-m", "work"]);
        let bundle = make_bundle(p, "gitoodo/1", "main").await.unwrap();
        assert!(bundle.starts_with(b"# v2 git bundle") || bundle.starts_with(b"# v3 git bundle"));
    }

    /// #1813: the cleanup removed a worker's worktree while it was ended, and its restart (no
    /// `prepare`) then ran in the home folder. The satellite now cuts the worktree again from
    /// the last prepared start; without one it refuses with the issue's own fault, so the main
    /// host starts the issue afresh with `prepare`, and nothing runs anywhere else.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_restart_without_its_worktree_cuts_it_again_or_starts_afresh() {
        use gitoodo_core::orchestration::dispatch::fault::issue_level;
        let dir = tempfile::tempdir().unwrap();
        let origin = dir.path().join("origin");
        std::fs::create_dir_all(&origin).unwrap();
        git(&origin, &["init", "--quiet", "-b", "dev"]);
        std::fs::write(origin.join("f"), "x").unwrap();
        git(&origin, &["add", "f"]);
        git(&origin, &["commit", "--quiet", "-m", "c"]);
        let clone = dir.path().join("copy");
        let prepare = gitoodo_core::dispatcher_rpc::Prepare {
            clone: clone.display().to_string(),
            base: "dev".into(),
            branch: "gitoodo/1110-x".into(),
            origin: Some(format!("file://{}", origin.display())),
            synced: false,
        };
        let wt = dir.path().join("worktrees/r/1110");
        let mark = dir.path().join("pwd");
        let spawn = |prepare: Option<gitoodo_core::dispatcher_rpc::Prepare>| Request::Spawn {
            issue: "a/o/r#1110".into(),
            worker: "w".into(),
            program: "sh".into(),
            args: vec!["-c".into(), format!("pwd > '{}'; sleep 30", mark.display())],
            cwd: wt.display().to_string(),
            env: Vec::new(),
            assignment: None,
            prepare,
            agent: None,
            run_id: None,
            sub_agents: None,
            owner: None,
            resume: None,
        };
        let ran_in = || async {
            for _ in 0..100 {
                if let Ok(text) = std::fs::read_to_string(&mark)
                    && !text.trim().is_empty()
                {
                    return std::fs::canonicalize(text.trim()).unwrap();
                }
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            }
            panic!("the worker never wrote its folder");
        };
        let state = std::sync::Arc::new(State::default());
        assert_eq!(call(&state, &spawn(Some(prepare))).await, Some(Reply::Ok));
        assert_eq!(ran_in().await, std::fs::canonicalize(&wt).unwrap());
        assert_eq!(state.kill("a/o/r#1110"), Reply::Ok);
        // After a service restart the host supplies the assignment with the existing worktree.
        let restarted = std::sync::Arc::new(State::default());
        let mut request = spawn(None);
        if let Request::Spawn {
            assignment,
            resume,
            run_id,
            ..
        } = &mut request
        {
            *resume = Some(gitoodo_core::dispatcher_rpc::Resume { since: 0 });
            *assignment = Some(("gitoodo/1110-x".into(), "dev".into()));
            *run_id = Some("restarted-run".into());
        }
        assert_eq!(call(&restarted, &request).await, Some(Reply::Ok));
        git(&wt, &["commit", "--allow-empty", "-m", "worker change"]);
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        *lock(&restarted.subscriber) = Some(tx);
        let delivery = restarted.deliver(
            "a/o/r#1110".into(),
            (true, false),
            (None, None),
            None,
            Some("restarted-run".into()),
        );
        let host = async {
            let Some(Reply::DeliverForward {
                id,
                branch,
                bundle,
                run_id,
                ..
            }) = rx.recv().await
            else {
                panic!("expected delivery");
            };
            assert_eq!(branch, "gitoodo/1110-x");
            assert_eq!(run_id.as_deref(), Some("restarted-run"));
            assert!(!bundle.is_empty());
            assert_eq!(restarted.kill("a/o/r#1110"), Reply::Ok);
            lock(&restarted.pending)
                .remove(&id)
                .unwrap()
                .send(Ok("ok".into()))
                .unwrap();
        };
        let (reply, ()) = tokio::time::timeout(std::time::Duration::from_secs(10), async {
            tokio::join!(delivery, host)
        })
        .await
        .unwrap();
        assert!(matches!(reply, Reply::Delivered { .. }));
        assert_eq!(call(&restarted, &request).await, Some(Reply::Ok));
        assert!(lock(&restarted.delivered)["a/o/r#1110"].confirmed);
        assert_eq!(restarted.kill("a/o/r#1110"), Reply::Ok);
        // The cleanup takes the worktree while the worker is ended.
        std::fs::remove_dir_all(&wt).unwrap();
        std::fs::remove_file(&mark).unwrap();
        assert_eq!(call(&state, &spawn(None)).await, Some(Reply::Ok));
        assert_eq!(ran_in().await, std::fs::canonicalize(&wt).unwrap());
        assert_eq!(std::fs::read_to_string(wt.join("f")).unwrap(), "x");
        assert_eq!(state.kill("a/o/r#1110"), Reply::Ok);

        // A service that knows no prepared start (started since): refused, nothing runs.
        std::fs::remove_dir_all(&wt).unwrap();
        std::fs::remove_file(&mark).unwrap();
        let fresh = std::sync::Arc::new(State::default());
        match call(&fresh, &spawn(None)).await {
            Some(Reply::Error { message }) => {
                assert!(issue_level(&message), "{message}");
                assert!(message.contains("1110"), "{message}");
            }
            other => panic!("{other:?}"),
        }
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        assert!(!mark.exists(), "the worker ran somewhere");
        assert!(!wt.exists());
        assert!(lock(&fresh.workers).is_empty());
        // Its copy gone as well: the same refusal, the issue starts afresh.
        lock(&fresh.prepared).insert(
            "a/o/r#1110".into(),
            gitoodo_core::dispatcher_rpc::Prepare {
                clone: dir.path().join("gone").display().to_string(),
                base: "dev".into(),
                branch: "gitoodo/1110-x".into(),
                origin: None,
                synced: false,
            },
        );
        match call(&fresh, &spawn(None)).await {
            Some(Reply::Error { message }) => assert!(issue_level(&message), "{message}"),
            other => panic!("{other:?}"),
        }
        assert!(!mark.exists());
    }

    #[tokio::test]
    async fn a_failed_delivery_keeps_the_worker_and_reports_why() {
        let state = std::sync::Arc::new(State::default());
        // No worker: refused. The reply is an error, never a silent success.
        let reply = state
            .deliver("a/o/r#1".into(), (true, false), (None, None), None, None)
            .await;
        assert!(matches!(reply, Reply::Error { .. }), "{reply:?}");
    }

    /// `gitoodo worker context` on a worker machine: the service asks the main host on its
    /// subscription and hands the context back; without a worker here or without the main host
    /// it refuses with a reason.
    #[tokio::test]
    async fn a_worker_reads_its_context_through_the_main_host() {
        use gitoodo_core::service_rpc::{MAX_REQUEST, read_message, write_message};
        use tokio::io::BufReader;
        let state = std::sync::Arc::new(State::default());
        let key = "a/o/r#3";
        let ask = Request::Context { issue: key.into() };
        assert!(
            matches!(call(&state, &ask).await, Some(Reply::Error { .. })),
            "no worker here"
        );
        let dir = tempfile::tempdir().unwrap();
        let spawn = Request::Spawn {
            issue: key.into(),
            worker: "w".into(),
            program: "sh".into(),
            args: vec!["-c".into(), "sleep 30".into()],
            cwd: dir.path().display().to_string(),
            env: Vec::new(),
            assignment: None,
            prepare: None,
            agent: None,
            run_id: Some("r-context".into()),
            sub_agents: None,
            owner: None,
            resume: None,
        };
        assert_eq!(call(&state, &spawn).await, Some(Reply::Ok));
        match call(&state, &ask).await {
            Some(Reply::Error { message }) => assert!(message.contains("main host"), "{message}"),
            other => panic!("{other:?}"),
        }
        // The main host's subscription: it answers the forwarded request.
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        *lock(&state.subscriber) = Some(tx);
        let host = std::sync::Arc::clone(&state);
        tokio::spawn(async move {
            if let Some(Reply::ContextForward { id, issue, files }) = rx.recv().await {
                assert_eq!(issue, "a/o/r#3");
                assert!(files, "a new satellite takes the files");
                if let Some(done) = lock(&host.pending).remove(&id) {
                    let _ = done.send(Ok(r#"{"number":3}"#.to_owned()));
                }
            }
        });
        assert_eq!(
            call(&state, &ask).await,
            Some(Reply::Context {
                context: r#"{"number":3}"#.into()
            })
        );
        // Read uses a real subscription in both directions, including the ReadDone frame.
        let (ours, theirs) = tokio::io::duplex(8192);
        tokio::spawn(super::handle(theirs, state.clone()));
        let (read, mut write) = tokio::io::split(ours);
        let mut reader = BufReader::new(read);
        write_message(&mut write, &Request::Subscribe { rejoin: false })
            .await
            .unwrap();
        assert_eq!(
            read_message(&mut reader, MAX_REQUEST).await.unwrap(),
            Some(Reply::Ok)
        );
        let refs = vec!["#245".to_owned(), "#246".to_owned()];
        let request = Request::Read {
            issue: key.into(),
            refs: refs.clone(),
        };
        let worker = state.clone();
        let reply = tokio::spawn(async move { call(&worker, &request).await });
        let Some(Reply::ReadForward {
            id,
            issue,
            refs: forwarded,
        }) = read_message(&mut reader, MAX_REQUEST).await.unwrap()
        else {
            panic!("expected read forward")
        };
        assert_eq!(issue, key);
        assert_eq!(forwarded, refs);
        let context = r#"[{"kind":"issue"},{"kind":"pull"}]"#.to_owned();
        write_message(
            &mut write,
            &Request::ReadDone {
                id,
                context: Some(context.clone()),
                error: None,
            },
        )
        .await
        .unwrap();
        assert_eq!(reply.await.unwrap(), Some(Reply::Context { context }));
        let _ = state.kill(key);
    }

    /// #2541: a worker machine that woke or joined a network tells a main host that asked for it,
    /// and nobody else: an older main host never sees the new notice.
    #[tokio::test]
    async fn a_woken_machine_tells_the_main_host_that_asked() {
        use gitoodo_core::rejoin::Reason;
        use gitoodo_core::service_rpc::{MAX_REQUEST, read_message, write_message};
        use tokio::io::BufReader;
        let state = std::sync::Arc::new(State::default());
        state.rejoin(Reason::Woke);

        for wants in [false, true] {
            let (ours, theirs) = tokio::io::duplex(8192);
            tokio::spawn(super::handle(theirs, state.clone()));
            let (read, mut write) = tokio::io::split(ours);
            let mut reader = BufReader::new(read);
            write_message(&mut write, &Request::Subscribe { rejoin: wants })
                .await
                .unwrap();
            assert_eq!(
                read_message(&mut reader, MAX_REQUEST).await.unwrap(),
                Some(Reply::Ok)
            );
            state.rejoin(Reason::Network);
            let next = tokio::time::timeout(
                Duration::from_millis(300),
                read_message::<Reply, _>(&mut reader, MAX_REQUEST),
            )
            .await;
            if wants {
                assert_eq!(
                    next.expect("the notice").unwrap(),
                    Some(Reply::Rejoin {
                        reason: Reason::Network
                    })
                );
            } else {
                assert!(next.is_err(), "no notice for a main host that did not ask");
            }
        }
    }

    /// `gitoodo worker close` on a worker machine (#1816): the service forwards the summary on the
    /// main host's subscription; a refusal keeps the worker running, a close ends it.
    #[tokio::test]
    async fn a_worker_closes_its_umbrella_through_the_main_host() {
        let state = std::sync::Arc::new(State::default());
        let key = "a/o/r#5";
        let close = Request::Close {
            issue: key.into(),
            summary: "The children delivered every goal.".into(),
            already_delivered: false,
        };
        assert!(
            matches!(call(&state, &close).await, Some(Reply::Error { .. })),
            "no worker here"
        );
        let dir = tempfile::tempdir().unwrap();
        let spawn = Request::Spawn {
            issue: key.into(),
            worker: "w".into(),
            program: "sh".into(),
            args: vec!["-c".into(), "sleep 30".into()],
            cwd: dir.path().display().to_string(),
            env: Vec::new(),
            assignment: None,
            prepare: None,
            agent: None,
            run_id: Some("r-close".into()),
            sub_agents: None,
            owner: None,
            resume: None,
        };
        assert_eq!(call(&state, &spawn).await, Some(Reply::Ok));
        match call(&state, &close).await {
            Some(Reply::Error { message }) => assert!(message.contains("main host"), "{message}"),
            other => panic!("{other:?}"),
        }
        // The main host refuses first (a child is open), then closes.
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        *lock(&state.subscriber) = Some(tx);
        let host = std::sync::Arc::clone(&state);
        tokio::spawn(async move {
            let mut answers = [
                Err("issue not closed: #6 is still open".to_owned()),
                Ok("closed #5".to_owned()),
            ]
            .into_iter();
            while let Some(Reply::CloseForward {
                id, issue, summary, ..
            }) = rx.recv().await
            {
                assert_eq!(issue, "a/o/r#5");
                assert_eq!(summary, "The children delivered every goal.");
                if let (Some(done), Some(answer)) =
                    (lock(&host.pending).remove(&id), answers.next())
                {
                    let _ = done.send(answer);
                }
            }
        });
        match call(&state, &close).await {
            Some(Reply::Error { message }) => assert!(message.contains("#6"), "{message}"),
            other => panic!("{other:?}"),
        }
        assert!(lock(&state.workers).contains_key(key), "a refusal keeps it");
        assert_eq!(
            call(&state, &close).await,
            Some(Reply::Delivered {
                message: "closed #5".into()
            })
        );
        assert!(!lock(&state.workers).contains_key(key), "closed: it ends");
    }

    /// The spawn of a worker that sleeps, for the tests of forwarded requests.
    fn sleeper(key: &str, cwd: &std::path::Path) -> Request {
        Request::Spawn {
            issue: key.into(),
            worker: "w".into(),
            program: "sh".into(),
            args: vec!["-c".into(), "sleep 30".into()],
            cwd: cwd.display().to_string(),
            env: Vec::new(),
            assignment: None,
            prepare: None,
            agent: None,
            run_id: Some("r-forward".into()),
            sub_agents: None,
            owner: None,
            resume: None,
        }
    }

    /// #2998: a worker on a worker machine gets its run's own temp folder, as on the main host.
    #[tokio::test]
    async fn a_satellite_worker_gets_the_run_temp_folder() {
        use gitoodo_core::autoclean::run_tmp;
        let state = std::sync::Arc::new(State::default());
        let key = "a/o/r#2998";
        let dir = tempfile::tempdir().unwrap();
        let mut spawn = sleeper(key, dir.path());
        if let Request::Spawn { args, .. } = &mut spawn {
            args[1] =
                r#"printf '%s\n' "$TMPDIR" "$TEMP" "$TMP" > env.tmp; mv env.tmp env; sleep 30"#
                    .into();
        }
        assert_eq!(call(&state, &spawn).await, Some(Reply::Ok));
        let file = dir.path().join("env");
        for _ in 0..200 {
            if file.exists() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let seen = std::fs::read_to_string(&file).unwrap();
        let _ = call(&state, &Request::Kill { issue: key.into() }).await;
        let want = run_tmp::env(&run_tmp::path(key)).remove(0).1;
        assert!(run_tmp::path(key).is_dir());
        run_tmp::remove(key);
        assert_eq!(seen.lines().collect::<Vec<_>>(), [&want, &want, &want]);
    }

    /// `gitoodo worker follow-up` on a worker machine: the service forwards the proposal on the
    /// main host's subscription and hands its answer back as is; the worker goes on either way.
    #[tokio::test]
    async fn a_worker_proposes_a_follow_up_through_the_main_host() {
        let state = std::sync::Arc::new(State::default());
        let key = "a/o/r#7";
        let follow_up = Request::FollowUp {
            issue: key.into(),
            title: "Fix the stale docs".into(),
            body: "The guide still names the old flag.".into(),
            label: Some("docs".into()),
            size: Some("s".into()),
            repo: Some("o/tools".into()),
        };
        assert!(
            matches!(call(&state, &follow_up).await, Some(Reply::Error { .. })),
            "no worker here"
        );
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            call(&state, &sleeper(key, dir.path())).await,
            Some(Reply::Ok)
        );
        match call(&state, &follow_up).await {
            Some(Reply::Error { message }) => {
                assert!(message.contains("main host"), "{message}");
                assert!(message.contains("worker follow-up"), "{message}");
            }
            other => panic!("{other:?}"),
        }
        // The main host refuses first (the repo's setting), then creates it.
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        *lock(&state.subscriber) = Some(tx);
        let host = std::sync::Arc::clone(&state);
        tokio::spawn(async move {
            let mut answers = [
                Err("follow-up issue not created: worker follow-ups are switched off".to_owned()),
                Ok("opened follow-up issue #8 in o/r".to_owned()),
            ]
            .into_iter();
            while let Some(Reply::FollowUpForward {
                id,
                issue,
                title,
                body,
                label,
                size,
                repo,
            }) = rx.recv().await
            {
                assert_eq!(issue, "a/o/r#7");
                assert_eq!(size.as_deref(), Some("s"), "the size reaches the main host");
                assert_eq!(
                    repo.as_deref(),
                    Some("o/tools"),
                    "the target repository reaches the main host (#2683)"
                );
                assert_eq!(title, "Fix the stale docs");
                assert_eq!(body, "The guide still names the old flag.");
                assert_eq!(label.as_deref(), Some("docs"));
                if let (Some(done), Some(answer)) =
                    (lock(&host.pending).remove(&id), answers.next())
                {
                    let _ = done.send(answer);
                }
            }
        });
        match call(&state, &follow_up).await {
            Some(Reply::Error { message }) => {
                assert!(
                    message.starts_with("follow-up issue not created"),
                    "{message}"
                );
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(
            call(&state, &follow_up).await,
            Some(Reply::Delivered {
                message: "opened follow-up issue #8 in o/r".into()
            })
        );
        assert!(
            lock(&state.workers).contains_key(key),
            "a follow-up keeps the worker"
        );
        let _ = state.kill(key);
    }

    /// `gitoodo worker split` and `gitoodo worker blocked` on a worker machine: a refusal keeps
    /// the worker running, a split or a recorded dependency ends it.
    #[tokio::test]
    async fn a_worker_splits_and_records_a_dependency_through_the_main_host() {
        let dir = tempfile::tempdir().unwrap();
        for (key, request) in [
            (
                "a/o/r#11",
                Request::Split {
                    issue: "a/o/r#11".into(),
                    plan: r#"{"reason":"too big","parts":[]}"#.into(),
                },
            ),
            (
                "a/o/r#12",
                Request::Blocked {
                    issue: "a/o/r#12".into(),
                    on: vec!["#3".into()],
                    reason: "needs the new API".into(),
                },
            ),
        ] {
            let state = std::sync::Arc::new(State::default());
            assert_eq!(
                call(&state, &sleeper(key, dir.path())).await,
                Some(Reply::Ok)
            );
            let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
            *lock(&state.subscriber) = Some(tx);
            let host = std::sync::Arc::clone(&state);
            tokio::spawn(async move {
                let mut answers = [
                    Err(
                        "issue not split: the issue has no live lease for a worker on sat"
                            .to_owned(),
                    ),
                    Ok("done. Stop now: open no pull request for this issue.".to_owned()),
                ]
                .into_iter();
                while let Some(forward) = rx.recv().await {
                    let id = match forward {
                        Reply::SplitForward { id, issue, plan } => {
                            assert_eq!(issue, "a/o/r#11");
                            assert!(plan.contains("too big"));
                            id
                        }
                        Reply::BlockedForward {
                            id,
                            issue,
                            on,
                            reason,
                        } => {
                            assert_eq!(issue, "a/o/r#12");
                            assert_eq!(on, ["#3"]);
                            assert_eq!(reason, "needs the new API");
                            id
                        }
                        other => panic!("{other:?}"),
                    };
                    if let (Some(done), Some(answer)) =
                        (lock(&host.pending).remove(&id), answers.next())
                    {
                        let _ = done.send(answer);
                    }
                }
            });
            assert!(matches!(
                call(&state, &request).await,
                Some(Reply::Error { .. })
            ));
            assert!(lock(&state.workers).contains_key(key), "a refusal keeps it");
            assert!(matches!(
                call(&state, &request).await,
                Some(Reply::Delivered { .. })
            ));
            assert!(
                !lock(&state.workers).contains_key(key),
                "carried out: it ends"
            );
        }
    }

    /// A main host of an older build cannot read the forward and drops the subscription: the
    /// worker reads that at once, with what to do instead, and keeps running.
    #[tokio::test]
    async fn an_older_main_host_leaves_the_worker_a_way_on() {
        let state = std::sync::Arc::new(State::default());
        let key = "a/o/r#13";
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            call(&state, &sleeper(key, dir.path())).await,
            Some(Reply::Ok)
        );
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        *lock(&state.subscriber) = Some(tx);
        let host = std::sync::Arc::clone(&state);
        tokio::spawn(async move {
            // It reads a line it does not know and ends the subscription.
            let _ = rx.recv().await;
            *lock(&host.subscriber) = None;
            drop(rx);
        });
        let follow_up = Request::FollowUp {
            issue: key.into(),
            title: "t".into(),
            body: "b".into(),
            label: None,
            size: None,
            repo: None,
        };
        let started = std::time::Instant::now();
        match call(&state, &follow_up).await {
            Some(Reply::Error { message }) => {
                assert!(message.contains("older Gitoodo"), "{message}");
                assert!(message.contains("pull request description"), "{message}");
            }
            other => panic!("{other:?}"),
        }
        assert!(
            started.elapsed() < Duration::from_secs(30),
            "no wait for the timeout"
        );
        assert!(lock(&state.workers).contains_key(key));
        let _ = state.kill(key);
    }

    /// A satellite's follow-up, split or dependency is carried out only for a live lease of its
    /// own worker; without a dispatcher, or for another machine's or no lease, the worker reads
    /// a refusal of the command it ran, which the broker passes through.
    #[tokio::test]
    async fn the_main_host_forwards_only_for_the_lease_on_that_host() {
        let mut leases = LeaseStore::default();
        leases
            .acquire(lease("a/o/r#1", "sat1", "gitoodo/1"), 0, 3600, 0)
            .unwrap();
        assert_eq!(
            authorize_worker(&leases, "sat1", "a/o/r#1", 10).map(|l| l.worker),
            Some("w".to_owned())
        );
        for (host, issue, now) in [
            ("sat2", "a/o/r#1", 10),
            ("sat1", "a/o/r#2", 10),
            ("sat1", "a/o/r#1", 10_000),
        ] {
            assert!(authorize_worker(&leases, host, issue, now).is_none());
        }
        for (forwarded, start) in [
            (
                Forwarded::FollowUp {
                    title: "t".into(),
                    body: "b".into(),
                    label: None,
                    size: None,
                    repo: Some("o/tools".into()),
                },
                "follow-up issue not created: ",
            ),
            (Forwarded::Split { plan: "{}".into() }, "issue not split: "),
            (
                Forwarded::Blocked {
                    on: vec!["#2".into()],
                    reason: "r".into(),
                },
                "dependency not recorded: ",
            ),
        ] {
            let refused = worker_forwarded(None, "sat1", "a/o/r#1", forwarded)
                .await
                .unwrap_err();
            assert!(refused.starts_with(start), "{refused}");
            assert_eq!(crate::worker_broker::shown_error(&refused), refused);
            let lease_refusal = crate::worker_broker::refusal_of(
                &Forwarded::Split {
                    plan: String::new(),
                }
                .action(),
            )("the issue has no live lease for a worker on sat2");
            assert_eq!(
                crate::worker_broker::shown_error(&lease_refusal),
                lease_refusal
            );
        }
    }

    /// The forwarded requests and their answer survive the wire as the main host and satellite
    /// read them.
    #[test]
    fn forwarded_worker_requests_survive_the_wire() {
        for request in [
            Request::FollowUp {
                issue: "a/o/r#1".into(),
                title: "t".into(),
                body: "b".into(),
                label: None,
                size: Some("m".into()),
                repo: Some("o/tools".into()),
            },
            Request::Split {
                issue: "a/o/r#1".into(),
                plan: "{}".into(),
            },
            Request::Blocked {
                issue: "a/o/r#1".into(),
                on: vec!["#2".into()],
                reason: "r".into(),
            },
            Request::ForwardDone {
                id: 3,
                message: Some("opened".into()),
                error: None,
            },
        ] {
            let text = serde_json::to_string(&request).unwrap();
            assert_eq!(serde_json::from_str::<Request>(&text).unwrap(), request);
        }
        for forwarded in [
            Forwarded::FollowUp {
                title: "t".into(),
                body: "b".into(),
                label: Some("bug".into()),
                size: Some("l".into()),
                repo: Some("o/tools".into()),
            },
            Forwarded::Split { plan: "{}".into() },
            Forwarded::Blocked {
                on: vec!["#2".into()],
                reason: "r".into(),
            },
        ] {
            let forward = forwarded.reply(9, "a/o/r#1".into());
            let text = serde_json::to_string(&forward).unwrap();
            assert_eq!(serde_json::from_str::<Reply>(&text).unwrap(), forward);
        }
    }

    /// The main host supplies the fresh base even when both base refs in the satellite's clone
    /// are stale. A dirty worktree still prevents the close.
    #[tokio::test]
    async fn a_satellite_close_says_whether_the_worktree_changes_files() {
        let dir = tempfile::tempdir().unwrap();
        let git = |cwd: &std::path::Path, args: &[&str]| {
            let out = std::process::Command::new("git")
                .current_dir(cwd)
                .args(args)
                .env("GIT_AUTHOR_NAME", "t")
                .env("GIT_AUTHOR_EMAIL", "t@example.invalid")
                .env("GIT_COMMITTER_NAME", "t")
                .env("GIT_COMMITTER_EMAIL", "t@example.invalid")
                .output()
                .unwrap();
            assert!(out.status.success(), "{args:?}");
            String::from_utf8(out.stdout).unwrap().trim().to_owned()
        };
        let origin = dir.path().join("origin");
        std::fs::create_dir_all(&origin).unwrap();
        git(&origin, &["init", "-q", "-b", "dev"]);
        git(&origin, &["commit", "-q", "--allow-empty", "-m", "init"]);
        let clone = dir.path().join("clone");
        git(
            dir.path(),
            &["clone", "-q", &origin.display().to_string(), "clone"],
        );
        let wt = dir.path().join("wt");
        gitoodo_core::orchestration::dispatch::worktree::create(&clone, &wt, "b", "dev", true)
            .unwrap();
        // The worker has the latest base commit, but both of its base refs are stale.
        std::fs::write(origin.join("delivered.txt"), "already on dev").unwrap();
        git(&origin, &["add", "delivered.txt"]);
        git(&origin, &["commit", "-qm", "delivered elsewhere"]);
        let base_head = git(&origin, &["rev-parse", "HEAD"]);
        git(&wt, &["fetch", "--refmap=", "origin", "refs/heads/dev"]);
        git(&wt, &["merge", "--ff-only", "FETCH_HEAD"]);
        git(
            &wt,
            &[
                "commit",
                "-q",
                "--allow-empty",
                "-m",
                "close #9 as delivered",
            ],
        );

        let state = std::sync::Arc::new(State::default());
        let key = "a/o/r#9";
        let spawn = Request::Spawn {
            issue: key.into(),
            worker: "w".into(),
            program: "sh".into(),
            args: vec!["-c".into(), "sleep 30".into()],
            cwd: wt.display().to_string(),
            env: Vec::new(),
            assignment: None,
            prepare: None,
            agent: None,
            run_id: Some("r-close".into()),
            sub_agents: None,
            owner: None,
            resume: None,
        };
        assert_eq!(call(&state, &spawn).await, Some(Reply::Ok));
        lock(&state.workers).get_mut(key).unwrap().assigned = Some(("b".into(), "dev".into()));
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        *lock(&state.subscriber) = Some(tx);
        let host = std::sync::Arc::clone(&state);
        let (seen_tx, mut seen) = tokio::sync::mpsc::unbounded_channel();
        tokio::spawn(async move {
            while let Some(Reply::CloseForward { id, issue, .. }) = rx.recv().await {
                let check = Request::CloseCheck {
                    issue,
                    base_head: base_head.clone(),
                };
                let Some(Reply::CloseChecked { changed }) = call(&host, &check).await else {
                    panic!("the satellite verifies the worktree against the supplied commit");
                };
                let _ = seen_tx.send(changed);
                let answer = if changed {
                    Err("issue not closed: your branch or worktree changes files".to_owned())
                } else {
                    Ok("closed #9 with your summary: nothing to change".to_owned())
                };
                if let Some(done) = lock(&host.pending).remove(&id) {
                    let _ = done.send(answer);
                }
            }
        });
        let close = Request::Close {
            issue: key.into(),
            summary: "Delivered by #4 already.".into(),
            already_delivered: false,
        };
        // A new file: the main host refuses, the worker keeps running.
        std::fs::write(wt.join("stray.txt"), "x").unwrap();
        assert!(matches!(
            call(&state, &close).await,
            Some(Reply::Error { .. })
        ));
        assert_eq!(seen.recv().await, Some(true));
        assert!(lock(&state.workers).contains_key(key), "a refusal keeps it");
        // Only the empty commit is left: nothing changes, the issue closes and the worker ends.
        std::fs::remove_file(wt.join("stray.txt")).unwrap();
        assert!(matches!(
            call(&state, &close).await,
            Some(Reply::Delivered { .. })
        ));
        assert_eq!(seen.recv().await, Some(false));
        assert!(!lock(&state.workers).contains_key(key), "closed: it ends");
    }

    /// `gitoodo worker input` on a worker machine: the service forwards the path on the main
    /// host's subscription, the main host stages the files, and the service places them in the
    /// worker's worktree and answers with what came.
    #[tokio::test]
    async fn a_worker_fetches_a_local_input_through_the_main_host() {
        let tmp = tempfile::tempdir().unwrap();
        let state = std::sync::Arc::new(State {
            inputs_root: Some(tmp.path().join("state")),
            ..State::default()
        });
        let key = "a/o/r#4";
        let ask = Request::Input {
            issue: key.into(),
            path: ".work/data/meta.tsv".into(),
        };
        assert!(
            matches!(call(&state, &ask).await, Some(Reply::Error { .. })),
            "no worker here"
        );
        let cwd = tmp.path().join("wt");
        std::fs::create_dir_all(&cwd).unwrap();
        let spawn = Request::Spawn {
            issue: key.into(),
            worker: "w".into(),
            program: "sh".into(),
            args: vec!["-c".into(), "sleep 30".into()],
            cwd: cwd.display().to_string(),
            env: Vec::new(),
            assignment: None,
            prepare: None,
            agent: None,
            run_id: Some("r-input".into()),
            sub_agents: None,
            owner: None,
            resume: None,
        };
        assert_eq!(call(&state, &spawn).await, Some(Reply::Ok));
        let source = tmp.path().join("main-meta.tsv");
        std::fs::write(&source, "id\n").unwrap();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        *lock(&state.subscriber) = Some(tx);
        let host = std::sync::Arc::clone(&state);
        tokio::spawn(async move {
            if let Some(Reply::InputForward {
                id,
                issue,
                cwd,
                path,
            }) = rx.recv().await
            {
                assert_eq!(
                    (issue.as_str(), path.as_str()),
                    (key, ".work/data/meta.tsv")
                );
                // The main host's side: the files arrive in the staging of that worktree.
                let resolved = gitoodo_core::inputs::Resolved {
                    entries: vec![gitoodo_core::inputs::Entry {
                        source,
                        dest: ".work/data/meta.tsv".into(),
                        size: 3,
                    }],
                    ..Default::default()
                };
                let packed = gitoodo_core::inputs::archive::pack(&resolved).unwrap();
                let staging = host.inputs_staging(&super::expand(&cwd)).unwrap();
                gitoodo_core::inputs::archive::unpack(packed.file.path(), &staging).unwrap();
                if let Some(done) = lock(&host.pending).remove(&id) {
                    let _ = done.send(Ok("copied".to_owned()));
                }
            }
        });
        assert_eq!(
            call(&state, &ask).await,
            Some(Reply::Delivered {
                message: "copied".into()
            })
        );
        assert_eq!(
            std::fs::read_to_string(cwd.join(".work/data/meta.tsv")).unwrap(),
            "id\n"
        );
        let _ = state.kill(key);
    }

    /// One request to the satellite's real handler for `state`, and its answer.
    async fn call(state: &std::sync::Arc<State>, request: &Request) -> Option<Reply> {
        use gitoodo_core::service_rpc::{MAX_REPLY, read_message, write_message};
        let (ours, theirs) = tokio::io::duplex(64 * 1024);
        tokio::spawn(super::handle(theirs, std::sync::Arc::clone(state)));
        let (read, mut write) = tokio::io::split(ours);
        write_message(&mut write, request).await.ok()?;
        let mut reader = tokio::io::BufReader::new(read);
        read_message::<Reply, _>(&mut reader, MAX_REPLY)
            .await
            .ok()
            .flatten()
    }

    fn hook(issue: &str, event: HookEvent) -> Request {
        Request::Hook {
            issue: issue.into(),
            event,
            usage: None,
            cost_micros: None,
            detail: None,
        }
    }

    /// A worker that stopped at its limit before it changed anything has nothing to deliver:
    /// the save counts as done (no "no commits beyond" refusal), so its exit says `limited` and
    /// the issue goes on later instead of stalling. While it is being ended it is not reported
    /// silent, so the main host's hang policy cannot restart it in the middle of the save.
    #[tokio::test]
    async fn an_untouched_worker_at_its_limit_frees_its_slot_without_a_delivery() {
        use gitoodo_core::dispatcher_rpc::RunEnding;
        let state = std::sync::Arc::new(State::default());
        let dir = tempfile::tempdir().unwrap();
        let tree = dir.path();
        git(tree, &["init", "-q", "-b", "gitoodo/8"]);
        git(tree, &["commit", "-q", "--allow-empty", "-m", "start"]);
        // The branch starts at the base on the forge.
        git(tree, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
        let key = "a/o/r#8";
        let spawn = Request::Spawn {
            issue: key.into(),
            worker: "w".into(),
            program: "sh".into(),
            args: vec!["-c".into(), "sleep 30".into()],
            cwd: tree.display().to_string(),
            env: Vec::new(),
            assignment: None,
            prepare: None,
            agent: None,
            run_id: Some("r-untouched".into()),
            sub_agents: None,
            owner: None,
            resume: None,
        };
        assert_eq!(call(&state, &spawn).await, Some(Reply::Ok));
        tokio::time::sleep(Duration::from_millis(1100)).await;
        let silent = |state: &State| match state.report() {
            Reply::Report { silent, .. } => silent.iter().find(|s| s.issue == key).unwrap().secs,
            other => panic!("{other:?}"),
        };
        assert!(silent(&state) >= 1);
        let worker = {
            let mut workers = lock(&state.workers);
            let run = workers.get_mut(key).unwrap();
            run.assigned = Some(("gitoodo/8".into(), "main".into()));
            run.turn.ending = Some(RunEnding::Limited);
            std::sync::Arc::clone(&run.worker)
        };
        assert_eq!(silent(&state), 0, "being ended: not silent");
        state
            .end_idle(super::turns::Idle {
                issue: key.into(),
                worker,
                why: RunEnding::Limited,
                orphan: false,
            })
            .await;
        let exits = lock(&state.exits).clone();
        assert_eq!(exits.len(), 1, "{exits:?}");
        assert_eq!(exits[0].ended, Some(RunEnding::Limited));
    }

    /// An idle worker the service ends: the process ends first (nothing writes to the worktree
    /// any more), then its work is committed, then the delivery is tried; only after that the
    /// run's entry goes and one exit record says why. Here the main host is away, so the
    /// delivery fails and the exit says `idle`: the issue stalls instead of going on elsewhere
    /// without the work, which stays committed in the worktree.
    #[tokio::test]
    async fn an_idle_worker_ends_before_its_work_is_saved_and_reported() {
        use gitoodo_core::dispatcher_rpc::RunEnding;
        let state = std::sync::Arc::new(State::default());
        let dir = tempfile::tempdir().unwrap();
        let tree = dir.path();
        git(tree, &["init", "-q", "-b", "gitoodo/7"]);
        git(tree, &["config", "user.name", "Test"]);
        git(tree, &["config", "user.email", "test@example.invalid"]);
        git(tree, &["commit", "-q", "--allow-empty", "-m", "start"]);
        let key = "a/o/r#7";
        let spawn = Request::Spawn {
            issue: key.into(),
            worker: "w".into(),
            program: "sh".into(),
            // Writes on and on until it is killed.
            args: vec![
                "-c".into(),
                "i=0; while true; do i=$((i+1)); echo $i > work.txt; sleep 0.01; done".into(),
            ],
            cwd: tree.display().to_string(),
            env: Vec::new(),
            assignment: None,
            prepare: None,
            agent: None,
            run_id: Some("r-idle".into()),
            sub_agents: None,
            owner: None,
            resume: None,
        };
        assert_eq!(call(&state, &spawn).await, Some(Reply::Ok));
        tokio::time::sleep(Duration::from_millis(200)).await;
        let worker = {
            let mut workers = lock(&state.workers);
            let run = workers.get_mut(key).unwrap();
            run.assigned = Some(("gitoodo/7".into(), "main".into()));
            run.turn.ending = Some(RunEnding::Limited);
            std::sync::Arc::clone(&run.worker)
        };
        state
            .end_idle(super::turns::Idle {
                issue: key.into(),
                worker: std::sync::Arc::clone(&worker),
                why: RunEnding::Limited,
                orphan: false,
            })
            .await;
        assert!(!worker.alive());
        // Committed after the end: nothing changed since.
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(tree)
            .args(["status", "--porcelain"])
            .output()
            .unwrap();
        assert!(String::from_utf8_lossy(&out.stdout).trim().is_empty());
        tokio::time::sleep(Duration::from_millis(200)).await;
        let exits = lock(&state.exits).clone();
        assert_eq!(exits.len(), 1, "one exit record, from the save: {exits:?}");
        assert_eq!(
            exits[0].ended,
            Some(RunEnding::Idle),
            "not delivered: stalls"
        );
        assert_eq!(exits[0].run_id.as_deref(), Some("r-idle"));
        assert!(!lock(&state.workers).contains_key(key));
    }

    /// A worker its own main host no longer owns (its dispatcher restarted without taking it
    /// over) is ended by the satellite once that main host has claimed for `CLAIM_ORPHAN_SECS`
    /// without naming it: like an idle one, its work committed first, and its slot frees up.
    /// The claims go through the request handler as a main host sends them. A claimed worker,
    /// another main host's worker (that one quiet), a worker of an older main host (no owner),
    /// and every worker while no main host claims at all (older builds, asleep) run on.
    #[tokio::test]
    async fn an_unclaimed_worker_is_saved_and_ended_by_the_satellite() {
        use gitoodo_core::dispatcher_rpc::{CLAIM_ORPHAN_SECS, CLAIM_PRESENT_SECS, RunEnding};
        let state = std::sync::Arc::new(State::default());
        let dir = tempfile::tempdir().unwrap();
        let spawn = |key: &str, tree: &std::path::Path, owner: Option<&str>| Request::Spawn {
            issue: key.into(),
            worker: "w".into(),
            program: "sh".into(),
            args: vec!["-c".into(), "echo work > work.txt; sleep 60".into()],
            cwd: tree.display().to_string(),
            env: Vec::new(),
            assignment: None,
            prepare: None,
            agent: None,
            run_id: Some(format!("r-{}", key.rsplit('#').next().unwrap())),
            sub_agents: None,
            owner: owner.map(str::to_owned),
            resume: None,
        };
        let (a, b) = ("studio-1a2b3c4d", "laptop-5e6f7a8b");
        // #7 and #8 are a's, #9 is b's, #6 an older main host's (no owner).
        let (orphan, owned, others, legacy) = ("a/o/r#7", "a/o/r#8", "a/o/r#9", "a/o/r#6");
        for (key, owner) in [
            (orphan, Some(a)),
            (owned, Some(a)),
            (others, Some(b)),
            (legacy, None),
        ] {
            let tree = dir.path().join(key.rsplit('#').next().unwrap());
            std::fs::create_dir(&tree).unwrap();
            git(&tree, &["init", "-q", "-b", "gitoodo/x"]);
            git(&tree, &["config", "user.name", "Test"]);
            git(&tree, &["config", "user.email", "test@example.invalid"]);
            git(&tree, &["commit", "-q", "--allow-empty", "-m", "start"]);
            assert_eq!(
                call(&state, &spawn(key, &tree, owner)).await,
                Some(Reply::Ok)
            );
            lock(&state.workers).get_mut(key).unwrap().assigned =
                Some(("gitoodo/x".into(), "main".into()));
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
        let far = crate::pty_host::mono_ms() + 10 * CLAIM_ORPHAN_SECS * 1000;
        assert!(
            state.orphans_at(far).is_empty(),
            "no main host claims: nothing is an orphan"
        );
        // A dispatcher build without an owner id sends claims without one: they change nothing.
        let ownerless = Request::Claim {
            issues: Vec::new(),
            owner: None,
        };
        assert_eq!(call(&state, &ownerless).await, Some(Reply::Ok));
        assert!(
            state.orphans_at(far).is_empty(),
            "an ownerless claim ends nothing"
        );
        let claim = |owner: &str, issues: &[&str]| Request::Claim {
            issues: issues.iter().map(|i| (*i).to_owned()).collect(),
            owner: Some(owner.into()),
        };
        // b claims its worker once and goes quiet; a keeps claiming #8 only.
        assert_eq!(call(&state, &claim(b, &[others])).await, Some(Reply::Ok));
        assert_eq!(call(&state, &claim(a, &[owned])).await, Some(Reply::Ok));
        assert!(
            state.orphans_at(crate::pty_host::mono_ms()).is_empty(),
            "a main host just came: it has time"
        );
        // Later: a kept claiming (a poll every minute) for longer than the orphan time, never
        // naming #7.
        let start = crate::pty_host::mono_ms();
        let step = CLAIM_PRESENT_SECS * 1000 / 2;
        let mut now = start;
        while now < start + CLAIM_ORPHAN_SECS * 1000 + step {
            now += step;
            state.claim_at(a, &[owned.to_owned()], now);
        }
        let ended = state.orphans_at(now);
        assert_eq!(
            ended.iter().map(|i| i.issue.as_str()).collect::<Vec<_>>(),
            [orphan],
            "only a's unnamed worker: not b's (b is quiet), not the ownerless one"
        );
        assert!(state.orphans_at(now).is_empty(), "ended once");
        let worker = std::sync::Arc::clone(&ended[0].worker);
        state.end_idle(ended.into_iter().next().unwrap()).await;
        assert!(!worker.alive());
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(dir.path().join("7"))
            .args(["log", "-1", "--format=%s"])
            .output()
            .unwrap();
        assert_eq!(
            String::from_utf8_lossy(&out.stdout).trim(),
            crate::dispatcher::WIP_ORPHAN,
            "work committed under the orphan message"
        );
        tokio::time::sleep(Duration::from_millis(200)).await;
        let exits = lock(&state.exits).clone();
        assert_eq!(exits.len(), 1);
        assert_eq!(exits[0].ended, Some(RunEnding::Idle));
        assert!(!lock(&state.workers).contains_key(orphan));
        for key in [owned, others, legacy] {
            assert!(lock(&state.workers).contains_key(key), "{key} runs on");
        }
        // A main host whose id changed (renamed machine, moved state folder) claims a worker
        // another id started: it is its own from then on.
        state.claim_at(b, &[others.to_owned(), legacy.to_owned()], now);
        assert_eq!(lock(&state.workers)[legacy].owner.as_deref(), Some(b));
        for key in [owned, others, legacy] {
            lock(&state.workers)[key].worker.kill();
        }
    }

    /// A worker's `gitoodo hook` on a satellite reaches the service, which applies it to the
    /// worker; the main host reads the result from the list and the report. No main host needs to
    /// be connected for it.
    #[tokio::test]
    async fn a_workers_hooks_are_applied_on_the_satellite() {
        let state = std::sync::Arc::new(State::default());
        let dir = tempfile::tempdir().unwrap();
        let key = "a/o/r#7";
        // A hook of a worker that is not here is answered and ignored.
        assert_eq!(
            call(&state, &hook("a/o/r#9", HookEvent::Stop)).await,
            Some(Reply::Ok)
        );
        let spawn = Request::Spawn {
            issue: key.into(),
            worker: "w".into(),
            program: "sh".into(),
            args: vec!["-c".into(), "sleep 30".into()],
            cwd: dir.path().display().to_string(),
            env: Vec::new(),
            assignment: None,
            prepare: None,
            agent: None,
            run_id: None,
            sub_agents: None,
            owner: None,
            resume: None,
        };
        assert_eq!(call(&state, &spawn).await, Some(Reply::Ok));
        let listed = |reply: Option<Reply>| match reply {
            Some(Reply::Workers { mut workers }) => workers.remove(0),
            other => panic!("{other:?}"),
        };
        assert!(!listed(call(&state, &Request::List).await).limited);

        // The limit stop: listed as limited, and this machine's Claude login is told.
        let snapshot = gitoodo_core::orchestration::dispatch::usage::Snapshot {
            five_hour: Some(gitoodo_core::orchestration::dispatch::usage::Window {
                percent: 100,
                resets_at: Some(4_000_000_000),
            }),
            ..Default::default()
        };
        let status_line = Request::Hook {
            issue: key.into(),
            event: HookEvent::StatusLine,
            usage: Some(snapshot.clone()),
            // Claude Code's session cost goes with the run's spend to the main host (#1859).
            cost_micros: Some(2_500_000),
            detail: None,
        };
        assert_eq!(call(&state, &status_line).await, Some(Reply::Ok));
        assert_eq!(
            call(&state, &hook(key, HookEvent::StopFailure)).await,
            Some(Reply::Ok)
        );
        assert!(listed(call(&state, &Request::List).await).limited);
        {
            let hooked = lock(&state.hook_usage);
            assert_eq!(hooked.snapshot, Some(snapshot));
            assert!(hooked.limit);
        }
        let mut tracker = gitoodo_core::orchestration::dispatch::usage::Tracker::default();
        super::take_hook_usage(&state, &mut tracker, 1_000);
        assert_eq!(tracker.locked_until(1_000), Some(4_000_000_000));
        assert_eq!(*lock(&state.hook_usage), super::turns::HookUsage::default());

        // After the pull request, the turn's end ends the run with success.
        let worker = lock(&state.workers)[key].worker.clone();
        state.confirm_delivery(key, Some("previous-run"), &worker);
        assert_eq!(
            call(&state, &hook(key, HookEvent::Stop)).await,
            Some(Reply::Ok)
        );
        assert!(!lock(&state.workers)[key].turn.done);
        state.confirm_delivery(key, None, &worker);
        assert_eq!(
            call(&state, &hook(key, HookEvent::Stop)).await,
            Some(Reply::Ok)
        );
        let mut exits = Vec::new();
        let mut spend = Vec::new();
        let mut billing = None;
        for _ in 0..100 {
            if let Some(Reply::Report {
                exits: found,
                spend: read,
                billing: logins,
                ..
            }) = call(&state, &Request::Report).await
            {
                exits.extend(found);
                spend = read;
                billing = logins;
            }
            if !exits.is_empty() && !spend.is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert_eq!(exits.len(), 1, "the worker ended");
        assert_eq!(exits[0].code, Some(0));
        // Its last reading, named by the issue (no run id), with the cost and the billing here.
        assert_eq!(spend.len(), 1, "{spend:?}");
        assert_eq!(spend[0].spend.run, key);
        assert_eq!(spend[0].spend.cost_micros, Some(2_500_000));
        assert!(spend[0].spend.billing.is_some());
        assert_eq!(billing.map(|b| b.len()), Some(4), "every agent's billing");
        // The next report repeats it: the main host counts it once (`Ledger::record` replaces
        // the run's earlier reading). Its time may have moved on, as the worker's end can land
        // between the two reports.
        let Some(Reply::Report { spend: again, .. }) = call(&state, &Request::Report).await else {
            panic!("no report")
        };
        let same = |r: &[gitoodo_core::dispatcher_rpc::SpendReport]| {
            r.iter()
                .map(|r| gitoodo_core::agent_spend::RunSpend {
                    at: 0,
                    ..r.spend.clone()
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(same(&again), same(&spend));
    }

    /// The hook never holds the agent up: no service, a service that never answers and an older
    /// service that refuses the request all end the hook within its limit.
    #[tokio::test]
    async fn a_hook_without_a_working_service_returns_at_once() {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("satellite.sock");
        let request = hook("a/o/r#7", HookEvent::Stop);
        let limit = Duration::from_millis(300);
        let started = std::time::Instant::now();
        assert_eq!(super::hook_to(&socket, &request, limit).await, None);
        assert!(started.elapsed() < limit);

        let listener = tokio::net::UnixListener::bind(&socket).unwrap();
        let silent = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            tokio::time::sleep(Duration::from_secs(30)).await;
            drop(stream);
        });
        let started = std::time::Instant::now();
        assert_eq!(super::hook_to(&socket, &request, limit).await, None);
        assert!(started.elapsed() < limit * 3);
        silent.abort();

        let _ = std::fs::remove_file(&socket);
        let listener = tokio::net::UnixListener::bind(&socket).unwrap();
        tokio::spawn(async move {
            use gitoodo_core::service_rpc::write_message;
            let (stream, _) = listener.accept().await.unwrap();
            let (_read, mut write) = tokio::io::split(stream);
            let refusal = Reply::Error {
                message: "the satellite does not handle this request".into(),
            };
            write_message(&mut write, &refusal).await.unwrap();
        });
        let answer = super::hook_to(&socket, &request, Duration::from_secs(5)).await;
        assert!(matches!(answer, Some(Reply::Error { .. })), "{answer:?}");
    }

    /// #769: an idle satellite reads no usage until a main host asks for a report.
    #[tokio::test]
    async fn usage_is_read_only_after_the_first_report() {
        let state = std::sync::Arc::new(State::default());
        let waiter = tokio::spawn({
            let state = std::sync::Arc::clone(&state);
            async move { usage_demand(&state).await }
        });
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(!waiter.is_finished(), "polled before anyone asked");
        let _ = state.report();
        tokio::time::timeout(Duration::from_secs(5), waiter)
            .await
            .unwrap()
            .unwrap();
        // Later reports do not wake it again.
        let _ = state.report();
        assert!(
            tokio::time::timeout(Duration::from_millis(20), state.usage_wake.notified())
                .await
                .is_err()
        );
    }

    /// The usage rounds and the offers reader both wait for the first report; one report wakes
    /// both (with a single wake-up the usage rounds slept on after an update, and the main host
    /// read the machine's agents as missing for ten minutes).
    #[tokio::test]
    async fn the_first_report_wakes_every_waiting_task() {
        let state = std::sync::Arc::new(State::default());
        let waiters: Vec<_> = (0..2)
            .map(|_| {
                let state = std::sync::Arc::clone(&state);
                tokio::spawn(async move { usage_demand(&state).await })
            })
            .collect();
        tokio::time::sleep(Duration::from_millis(50)).await;
        let _ = state.report();
        for waiter in waiters {
            tokio::time::timeout(Duration::from_secs(5), waiter)
                .await
                .expect("a task slept on after the first report")
                .unwrap();
        }
        // Asked before it waits: it does not wait at all.
        tokio::time::timeout(Duration::from_secs(1), usage_demand(&state))
            .await
            .unwrap();
    }

    /// A task of the service that waits synchronously does not stop the others: the channel
    /// still takes connections (on one thread the pipe was gone for up to 71 s).
    #[test]
    fn a_service_task_that_blocks_does_not_stop_the_others() {
        let runtime = crate::satellite::runtime_for(false).unwrap();
        let elapsed = runtime.block_on(async {
            let started = std::time::Instant::now();
            let blocker = tokio::spawn(async {
                std::thread::sleep(Duration::from_millis(1500));
            });
            tokio::task::yield_now().await;
            tokio::spawn(async { tokio::time::sleep(Duration::from_millis(20)).await })
                .await
                .unwrap();
            let elapsed = started.elapsed();
            blocker.await.unwrap();
            elapsed
        });
        assert!(
            elapsed < Duration::from_millis(1000),
            "another task waited {elapsed:?} for the blocked one"
        );
    }

    #[test]
    fn satellite_exit_model_refusal_checks_guards_and_agent_markers() {
        use gitoodo_core::agent::AgentKind;
        let unmarked = b"Error: model does not exist\n";
        assert!(!super::exit_model_refused_in(
            unmarked,
            Some(AgentKind::Antigravity),
            Some(1),
            true,
            false,
            false,
        ));

        let marked = "✕ [API Error: Unknown model gemini-retired]\n".as_bytes();
        assert!(super::exit_model_refused_in(
            marked,
            Some(AgentKind::Antigravity),
            Some(1),
            true,
            false,
            false,
        ));
        assert!(!super::exit_model_refused_in(
            marked,
            Some(AgentKind::Antigravity),
            Some(1),
            true,
            true,
            false,
        ));
        assert!(!super::exit_model_refused_in(
            marked,
            Some(AgentKind::Antigravity),
            Some(1),
            false,
            false,
            false,
        ));
        assert!(!super::exit_model_refused_in(
            marked,
            Some(AgentKind::Antigravity),
            Some(1),
            true,
            false,
            true,
        ));
        assert!(!super::exit_model_refused_in(
            marked,
            Some(AgentKind::Antigravity),
            Some(0),
            true,
            false,
            false,
        ));
        assert!(!super::exit_model_refused_in(
            marked,
            Some(AgentKind::Antigravity),
            None,
            true,
            false,
            false,
        ));
        assert!(!super::exit_model_refused_in(
            marked,
            None,
            Some(1),
            true,
            false,
            false,
        ));

        let claude = "  ⎿  There is an issue with the selected model (claude-x).\n".as_bytes();
        assert!(!super::exit_model_refused_in(
            claude,
            Some(AgentKind::ClaudeCode),
            Some(1),
            true,
            false,
            false,
        ));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn satellite_exit_model_refusal_ignores_unmarked_or_post_tool_output() {
        use crate::pty_host::{PtyWorker, SpawnSpec};
        use gitoodo_core::agent::AgentKind;
        async fn wait_exit(worker: &PtyWorker) -> Option<u32> {
            let mut rx = worker.watch_exit();
            while rx.borrow().is_none() {
                if rx.changed().await.is_err() {
                    break;
                }
            }
            (*rx.borrow()).flatten()
        }

        let dir = tempfile::tempdir().unwrap();
        let run = |script: &str| {
            let spec = SpawnSpec {
                program: "sh".into(),
                args: vec!["-c".into(), script.into()],
                cwd: dir.path().to_path_buf(),
                env: Vec::new(),
                clean_env: false,
                agent: None,
                transcript: None,
            };
            PtyWorker::spawn(&spec).unwrap()
        };

        // Unmarked tool/file output never triggers a model refusal on Antigravity exit.
        let plain = run("printf 'Error: model does not exist\\n'; exit 1");
        let code = wait_exit(&plain).await;
        assert!(!super::exit_model_refused(
            &plain,
            Some(AgentKind::Antigravity),
            code,
            true,
            false,
            false,
        ));

        // A marked Antigravity API error counts only before any tool ran and when --model was set.
        let marked = run("printf '✕ [API Error: Unknown model gemini-retired]\\n'; exit 1");
        let code = wait_exit(&marked).await;
        assert!(super::exit_model_refused(
            &marked,
            Some(AgentKind::Antigravity),
            code,
            true,
            false,
            false,
        ));
        assert!(!super::exit_model_refused(
            &marked,
            Some(AgentKind::Antigravity),
            code,
            true,
            true,
            false,
        ));
        assert!(!super::exit_model_refused(
            &marked,
            Some(AgentKind::Antigravity),
            code,
            false,
            false,
            false,
        ));
        assert!(!super::exit_model_refused(
            &marked,
            Some(AgentKind::Antigravity),
            code,
            true,
            false,
            true,
        ));

        // Screen-only agents (Claude Code) are not read from PTY history on exit.
        let claude =
            run("printf '  ⎿  There is an issue with the selected model (claude-x).\\n'; exit 1");
        let code = wait_exit(&claude).await;
        assert!(!super::exit_model_refused(
            &claude,
            Some(AgentKind::ClaudeCode),
            code,
            true,
            false,
            false,
        ));
    }
}

#[cfg(test)]
mod watch_asks_tests {
    use super::*;
    use gitoodo_core::logging::{LineSink, LogLevel, subscriber_for};
    use gitoodo_core::orchestration::config::{DispatchConfig, HostConfig};
    use gitoodo_core::orchestration::dispatch::fault::FaultKind;
    use gitoodo_core::orchestration::dispatch::hang::HangPolicy;
    use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering};
    use tracing::instrument::WithSubscriber as _;

    #[derive(Default)]
    struct MemorySink(Mutex<Vec<String>>);

    impl LineSink for MemorySink {
        fn send(&self, line: Vec<u8>) {
            self.0
                .lock()
                .unwrap()
                .push(String::from_utf8(line).unwrap());
        }
    }

    fn parsed_lines(sink: &MemorySink) -> Vec<serde_json::Value> {
        sink.0
            .lock()
            .unwrap()
            .iter()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }

    fn test_hub() -> Arc<crate::dispatcher::Hub> {
        let (hub, _rx) = crate::dispatcher::Hub::new(
            HangPolicy::from(&DispatchConfig::default()),
            crate::dispatcher::Timing::PRODUCTION,
        );
        hub
    }

    /// #2425: exponential backoff doubles from 20 s to 5 min with ±20% jitter, emits only one
    /// initial warning per outage, resets on stable connections or host-online signals, and does
    /// not reset on rapid flapping.
    #[test]
    fn backoff_doubles_with_jitter_caps_at_five_minutes_and_resets() {
        let mut backoff = SubscriptionBackoff::default();
        assert_eq!(backoff.on_established(), None, "no outage yet");

        let bounds = [
            (Duration::from_secs(16), Duration::from_secs(24)),
            (Duration::from_secs(32), Duration::from_secs(48)),
            (Duration::from_secs(64), Duration::from_secs(96)),
            (Duration::from_secs(128), Duration::from_secs(192)),
            (Duration::from_secs(240), Duration::from_secs(300)),
            (Duration::from_secs(240), Duration::from_secs(300)),
        ];
        for (idx, (low, high)) in bounds.into_iter().enumerate() {
            let plan = backoff.on_disconnect(None, if idx % 2 == 0 { 0 } else { 255 });
            assert_eq!(plan.warn, idx == 0, "only first disconnect warns");
            assert_eq!(plan.attempts, u32::try_from(idx + 1).unwrap());
            assert!(
                plan.wait >= low && plan.wait <= high,
                "step {idx}: {:?} not in [{low:?}, {high:?}]",
                plan.wait
            );
            assert!(plan.wait <= SUBSCRIPTION_BACKOFF_MAX);
        }

        // Host-online wake resets step to 20 s while preserving outage_warned so recovery still
        // emits subscription_restored and a transient retry does not duplicate the warning.
        backoff.on_host_online();
        let transient = backoff.on_disconnect(None, 128);
        assert!(!transient.warn);
        assert!(
            transient.wait >= Duration::from_secs(16) && transient.wait <= Duration::from_secs(24)
        );

        // Establishing after an outage reports total outage attempts once.
        assert_eq!(backoff.on_established(), Some(7));
        assert_eq!(backoff.on_established(), None);

        // Rapid flapping (< stable_after) keeps growing backoff without spamming warnings.
        let flap = backoff.on_disconnect(Some(Duration::from_secs(2)), 128);
        assert!(!flap.warn);
        assert!(flap.wait >= Duration::from_secs(32) && flap.wait <= Duration::from_secs(48));

        // After a stable connection (>= stable_after), the next disconnect starts a fresh outage.
        let _ = backoff.on_established();
        let fresh = backoff.on_disconnect(Some(SUBSCRIPTION_STABLE), 128);
        assert!(fresh.warn);
        assert_eq!(fresh.attempts, 1);
        assert!(fresh.wait >= Duration::from_secs(16) && fresh.wait <= Duration::from_secs(24));

        // Simulated 1-hour permanent outage with 5 s SSH timeout produces 1 warn and <= 16 attempts.
        let mut sim = SubscriptionBackoff::default();
        let mut elapsed = Duration::ZERO;
        let mut warns = 0_u32;
        let mut attempts = 0_u32;
        while elapsed < Duration::from_secs(3600) {
            attempts += 1;
            elapsed += Duration::from_secs(5);
            let plan = sim.on_disconnect(None, 128);
            if plan.warn {
                warns += 1;
            }
            elapsed += plan.wait;
        }
        assert_eq!(warns, 1);
        assert!(
            attempts <= 16,
            "expected <= 16 attempts/hour, got {attempts}"
        );
    }

    /// Regression test for #2425: a permanently offline satellite (scaled 1000x: 5 ms timeout +
    /// 20 ms base wait) emits only 1 initial warning, logs retries at debug, and backs off.
    #[tokio::test]
    async fn offline_satellite_does_not_flood_warnings_or_reconnects() {
        let sink = Arc::new(MemorySink::default());
        let level = Arc::new(AtomicU8::new(LogLevel::Debug as u8));
        let sub = subscriber_for("dispatcher", false, sink.clone(), level);
        let attempts = Arc::new(AtomicU32::new(0));
        let attempts_in = Arc::clone(&attempts);
        let fleet = crate::fleet::Fleet::default();
        let backoff = SubscriptionBackoff::new(
            Duration::from_millis(20),
            Duration::from_millis(300),
            Duration::from_millis(50),
        );
        let task = tokio::spawn(
            watch_asks_with("macbook-setup".into(), fleet, None, backoff, move |_est| {
                let attempts = Arc::clone(&attempts_in);
                async move {
                    attempts.fetch_add(1, Ordering::Relaxed);
                    tokio::time::sleep(Duration::from_millis(5)).await;
                    Err("connection closed".to_owned())
                }
            })
            .with_subscriber(sub),
        );
        tokio::time::sleep(Duration::from_millis(450)).await;
        task.abort();

        let lines = parsed_lines(&sink);
        let warn_lost = lines
            .iter()
            .filter(|l| l["event"] == "satellite.subscription_lost" && l["level"] == "warn")
            .count();
        let debug_lost = lines
            .iter()
            .filter(|l| l["event"] == "satellite.subscription_lost" && l["level"] == "debug")
            .count();
        let restored = lines
            .iter()
            .filter(|l| l["event"] == "satellite.subscription_restored")
            .count();
        let total_attempts = attempts.load(Ordering::Relaxed);
        assert_eq!(
            warn_lost, 1,
            "expected exactly 1 initial warning, got {warn_lost} (attempts={total_attempts})"
        );
        assert!(
            debug_lost >= 1,
            "expected throttled retries at debug, got {debug_lost}"
        );
        assert_eq!(restored, 0);
        assert!(
            total_attempts <= 6,
            "expected exponentially backed-off reconnects in 450 ms, got {total_attempts}"
        );
    }

    /// #2425: when `Fleet` marks an offline host online again, `watch_asks` wakes from long
    /// backoff immediately and logs `satellite.subscription_restored` once at `info`.
    #[tokio::test]
    async fn host_online_signal_wakes_backed_off_subscription_and_logs_restored_once() {
        let sink = Arc::new(MemorySink::default());
        let level = Arc::new(AtomicU8::new(LogLevel::Info as u8));
        let sub = subscriber_for("dispatcher", false, sink.clone(), level);
        let fleet = crate::fleet::Fleet::default();
        fleet.set_for_test("hpbox", crate::fleet::SatFacts::default());
        // #2541: a subscription that came back polls the machine at once.
        let poll = fleet.host_poll("hpbox");

        let online = Arc::new(AtomicBool::new(false));
        let online_in = Arc::clone(&online);
        let connected = Arc::new(tokio::sync::Notify::new());
        let connected_in = Arc::clone(&connected);
        let backoff = SubscriptionBackoff::new(
            Duration::from_secs(10),
            Duration::from_secs(60),
            Duration::from_millis(30),
        );
        let task = tokio::spawn(
            watch_asks_with(
                "hpbox".into(),
                fleet.clone(),
                None,
                backoff,
                move |est_tx| {
                    let online = Arc::clone(&online_in);
                    let connected = Arc::clone(&connected_in);
                    async move {
                        if !online.load(Ordering::Relaxed) {
                            return Err("connection closed".to_owned());
                        }
                        let _ = est_tx.send(());
                        connected.notify_one();
                        std::future::pending::<Result<(), String>>().await
                    }
                },
            )
            .with_subscriber(sub),
        );

        // Wait until the first failed attempt has entered the 10 s backoff sleep.
        tokio::time::sleep(Duration::from_millis(40)).await;
        // Host comes back online: Fleet signals wake and watch_asks reconnects well under 10 s.
        online.store(true, Ordering::Relaxed);
        let started = std::time::Instant::now();
        fleet.set_for_test(
            "hpbox",
            crate::fleet::SatFacts {
                online: true,
                ..crate::fleet::SatFacts::default()
            },
        );
        tokio::time::timeout(Duration::from_secs(2), connected.notified())
            .await
            .expect("watch_asks did not wake promptly on host online signal");
        assert!(started.elapsed() < Duration::from_secs(2));
        tokio::time::sleep(Duration::from_millis(30)).await;
        task.abort();

        let lines = parsed_lines(&sink);
        let warns = lines
            .iter()
            .filter(|l| l["event"] == "satellite.subscription_lost" && l["level"] == "warn")
            .count();
        let restored = lines
            .iter()
            .filter(|l| l["event"] == "satellite.subscription_restored" && l["level"] == "info")
            .count();
        assert_eq!(warns, 1, "expected 1 initial warning: {lines:?}");
        assert_eq!(restored, 1, "expected 1 restored info event: {lines:?}");
        assert!(
            poll.has_changed().unwrap(),
            "polled at once after the restore"
        );
    }

    #[tokio::test]
    async fn sleeping_host_reconnects_only_after_fleet_reports_it_awake() {
        use crate::fleet::{Fleet, SatFacts};

        let fleet = Fleet::default();
        let name = "test-host";
        let mut sleeping = SatFacts {
            sleeping: true,
            ..SatFacts::default()
        };
        sleeping.issues.insert("a/o/r#1".into());
        fleet.set_for_test(name, sleeping.clone());
        assert_eq!(host_gate(name, &fleet, None), HostGate::Connect);
        sleeping.issues.clear();
        fleet.set_for_test(name, sleeping);

        let connected = Arc::new(tokio::sync::Notify::new());
        let notify = Arc::clone(&connected);
        let task = tokio::spawn(watch_asks_with(
            name.into(),
            fleet.clone(),
            None,
            SubscriptionBackoff::default(),
            move |_| {
                notify.notify_one();
                std::future::pending::<Result<(), String>>()
            },
        ));
        assert!(
            tokio::time::timeout(Duration::from_millis(120), connected.notified())
                .await
                .is_err(),
            "an idle sleeping host attempted to reconnect"
        );
        fleet.set_for_test(
            name,
            SatFacts {
                online: true,
                ..SatFacts::default()
            },
        );
        tokio::time::timeout(Duration::from_secs(2), connected.notified())
            .await
            .expect("an awake host did not reconnect promptly");
        task.abort();
    }

    /// #2425: disabled (`setup_pending`) and fault-paused hosts without active workers do not
    /// blindly reconnect, wake promptly once re-enabled/resumed, and a paused host with active
    /// workers still keeps its subscription gate open.
    #[tokio::test]
    async fn disabled_and_paused_hosts_do_not_blindly_reconnect() {
        let fleet = crate::fleet::Fleet::default();
        let pending = HostConfig {
            name: "macbook-setup".into(),
            ssh: "macbook-setup".into(),
            setup_pending: true,
            ..HostConfig::default()
        };
        fleet.sync_hosts(std::slice::from_ref(&pending));

        let attempts = Arc::new(AtomicU32::new(0));
        let attempts_in = Arc::clone(&attempts);
        let connected = Arc::new(tokio::sync::Notify::new());
        let connected_in = Arc::clone(&connected);
        let backoff = SubscriptionBackoff::new(
            Duration::from_millis(20),
            Duration::from_millis(100),
            Duration::from_millis(30),
        );
        let task = tokio::spawn(watch_asks_with(
            "macbook-setup".into(),
            fleet.clone(),
            None,
            backoff.clone(),
            move |est_tx| {
                let attempts = Arc::clone(&attempts_in);
                let connected = Arc::clone(&connected_in);
                async move {
                    attempts.fetch_add(1, Ordering::Relaxed);
                    let _ = est_tx.send(());
                    connected.notify_one();
                    std::future::pending::<Result<(), String>>().await
                }
            },
        ));

        tokio::time::sleep(Duration::from_millis(120)).await;
        assert_eq!(
            attempts.load(Ordering::Relaxed),
            0,
            "disabled host must not attempt SSH reconnects"
        );
        fleet.sync_hosts(&[HostConfig {
            setup_pending: false,
            ..pending
        }]);
        tokio::time::timeout(Duration::from_secs(2), connected.notified())
            .await
            .expect("re-enabled host did not wake watch_asks");
        assert_eq!(attempts.load(Ordering::Relaxed), 1);
        task.abort();

        // Paused host without running workers waits; resuming it wakes watch_asks immediately.
        let hub = test_hub();
        let fleet = crate::fleet::Fleet::default();
        hub.pause_machine_for_test("hpbox", FaultKind::Unreachable, "host unreachable");
        assert!(matches!(
            host_gate("hpbox", &fleet, Some(&hub)),
            HostGate::Paused(_)
        ));
        // If a worker is active on a paused host, keep the gate open for ask/delivery forwarding.
        let mut with_worker = crate::fleet::SatFacts::default();
        with_worker.issues.insert("a/o/r#1".into());
        fleet.set_for_test("hpbox", with_worker);
        assert_eq!(host_gate("hpbox", &fleet, Some(&hub)), HostGate::Connect);

        // Clear workers so the pause gate applies, then verify watch_asks does not connect until
        // the pause is lifted.
        fleet.set_for_test("hpbox", crate::fleet::SatFacts::default());
        let paused_attempts = Arc::new(AtomicU32::new(0));
        let paused_attempts_in = Arc::clone(&paused_attempts);
        let resumed_connect = Arc::new(tokio::sync::Notify::new());
        let resumed_connect_in = Arc::clone(&resumed_connect);
        let task = tokio::spawn(watch_asks_with(
            "hpbox".into(),
            fleet.clone(),
            Some(Arc::clone(&hub)),
            backoff,
            move |est_tx| {
                let attempts = Arc::clone(&paused_attempts_in);
                let notify = Arc::clone(&resumed_connect_in);
                async move {
                    attempts.fetch_add(1, Ordering::Relaxed);
                    let _ = est_tx.send(());
                    notify.notify_one();
                    std::future::pending::<Result<(), String>>().await
                }
            },
        ));
        tokio::time::sleep(Duration::from_millis(120)).await;
        assert_eq!(
            paused_attempts.load(Ordering::Relaxed),
            0,
            "paused host without workers must not attempt reconnects"
        );
        hub.resume_machine_for_test("hpbox");
        tokio::time::timeout(Duration::from_secs(2), resumed_connect.notified())
            .await
            .expect("resumed host did not wake watch_asks");
        assert_eq!(paused_attempts.load(Ordering::Relaxed), 1);
        task.abort();
    }
}
