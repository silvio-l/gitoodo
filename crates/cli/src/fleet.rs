//! The main host's view of its satellites: one watcher per configured host polls it over the SSH
//! bridge (`Hello`, `List`) and keeps the last answer. The dispatcher reads this table to build
//! host candidates and to decide what happens to the leases of unreachable hosts (spec 7.9).

#[path = "fleet_carry.rs"]
pub mod carry;
#[path = "fleet_files.rs"]
pub mod files;

use gitoodo_core::dispatcher_rpc::{ExitInfo, Reply, Request, SpendReport};
use gitoodo_core::orchestration::dispatch::satellite::Link;
use gitoodo_core::satellite_client::{handshake_passive, ssh_program_name};
use gitoodo_core::satellite_update::{self, Finished, Need, Observed};
use gitoodo_core::ssh_failure::Cause;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

/// Seconds between two polls of one satellite.
pub const POLL_SECS: u64 = 20;

/// Seconds between two polls of a satellite that did not answer the last one (#2541): a machine
/// that wakes or comes back to the network is found within seconds, not at the next interval.
pub const OFFLINE_POLL_SECS: u64 = 5;

/// Failed polls in a row that still get the short interval (5 minutes at 5 s): a machine that
/// stays away longer (switched off, broken setup) is polled at the regular interval again; when
/// it comes back, its restored subscription polls it at once (#2541).
pub const OFFLINE_FAST_POLLS: u32 = 60;

/// How long the watcher of `name` waits for its next poll: shorter while the machine is offline.
#[must_use]
pub const fn poll_interval(online: bool) -> Duration {
    Duration::from_secs(if online { POLL_SECS } else { OFFLINE_POLL_SECS })
}

/// "Check limits now" per metered agent (Claude Code, Codex): a count each request raises. Every
/// host watcher compares it with the last one it passed on, so each satellite gets each request
/// once, also one asked while the watcher was busy with a poll.
static RECHECKS: std::sync::LazyLock<tokio::sync::watch::Sender<[u64; 3]>> =
    std::sync::LazyLock::new(|| tokio::sync::watch::channel([0, 0, 0]).0);

/// Asks every satellite to check `agent`'s usage at once (its own login on that machine); the
/// fresh values arrive with the poll right after.
pub fn ask_recheck(agent: gitoodo_core::agent::AgentKind) {
    let index = match agent {
        gitoodo_core::agent::AgentKind::ClaudeCode => 0,
        gitoodo_core::agent::AgentKind::Codex => 1,
        gitoodo_core::agent::AgentKind::Antigravity => 2,
        gitoodo_core::agent::AgentKind::Gemini
        | gitoodo_core::agent::AgentKind::OpenCode
        | gitoodo_core::agent::AgentKind::Pi
        | gitoodo_core::agent::AgentKind::Acp => return,
    };
    RECHECKS.send_modify(|asked| asked[index] = asked[index].wrapping_add(1));
}

/// The agents asked for since `seen`, which then holds the current counts.
fn take_rechecks(current: [u64; 3], seen: &mut [u64; 3]) -> Vec<gitoodo_core::agent::AgentKind> {
    use gitoodo_core::agent::AgentKind;
    let agents = [
        AgentKind::ClaudeCode,
        AgentKind::Codex,
        AgentKind::Antigravity,
    ];
    let asked = (0..3)
        .filter(|&i| current[i] != seen[i])
        .map(|i| agents[i])
        .collect();
    *seen = current;
    asked
}

/// Passes the asked rechecks to the satellite; each answers once its query is done. An older
/// satellite that does not know the request answers with an error, which changes nothing.
async fn recheck(link: &Link, agents: &[gitoodo_core::agent::AgentKind]) {
    let Ok((mut session, _)) = handshake_passive(&ssh_program_name(), link).await else {
        return;
    };
    for agent in agents {
        let _ = session.call(&Request::Recheck { agent: *agent }).await;
    }
}

/// Keeps worker machines at this build by itself (#1181): the dispatcher's hub (decisions,
/// status, machine pauses) and its state folder (notices).
#[derive(Clone)]
pub struct AutoUpdate {
    pub hub: Arc<crate::dispatcher::Hub>,
    pub state_dir: std::path::PathBuf,
}

impl AutoUpdate {
    /// Takes in what a poll of `name` found; starts the install in the background when one is
    /// due, so the watcher keeps polling (running workers are watched as usual meanwhile).
    fn consider(&self, name: &str, link: &Link, need: &Need) {
        let observed = self
            .hub
            .updates()
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .observe(name, need, now_secs());
        match observed {
            // Runs this build: a pause its outdated build left ends (#1463).
            Observed::Idle if *need == Need::Current => self.hub.machine_updated(name),
            Observed::Idle => {}
            Observed::Resolved => self.hub.machine_updated(name),
            Observed::Install => {
                tracing::info!(event = "satellite.auto_update", host = %name, "the worker machine runs another build; installing this one");
                let (auto, name, link) = (self.clone(), name.to_owned(), link.clone());
                tokio::spawn(async move { auto.install(&name, &link).await });
            }
            Observed::Notice(notice) => {
                tracing::warn!(event = "satellite.auto_update_failed", host = %name, kind = notice.reason, "the worker machine runs another build again after its update");
                gitoodo_core::alerts::emit_machine_update(&self.state_dir, name, &notice);
            }
        }
        let switch = self
            .hub
            .updates()
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .switch_due(name, now_secs());
        if switch {
            let (name, link) = (name.to_owned(), link.clone());
            tokio::spawn(async move { ask_switch(&name, &link).await });
        }
    }

    /// Installs this build on `name` ([`satellite_update::install`]) and records the result.
    async fn install(&self, name: &str, link: &Link) {
        let cli = gitoodo_core::build_id::own_cli();
        let hub = Arc::clone(&self.hub);
        let building = name.to_owned();
        // How the build there goes on (#1466): the settings show its step, and the restarts that
        // wait for this machine keep waiting while it goes on.
        let on_build = move |progress| {
            let first = hub
                .updates()
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .note_build(&building, progress, now_secs());
            if first {
                tracing::info!(event = "satellite.auto_update_building", host = %building, "the worker machine runs another system; building this build's source there");
            }
        };
        let result = satellite_update::install(
            &gitoodo_core::satellite_host::Tools::from_env(),
            link,
            cli.as_deref(),
            gitoodo_core::remote_version::RELEASE_DOWNLOAD,
            &on_build,
        )
        .await;
        if let Err(err) = &result {
            tracing::warn!(event = "satellite.auto_update_failed", host = %name, kind = err.kind.as_str(), error = %err, "the worker machine was not updated");
        }
        let finished = self
            .hub
            .updates()
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .finish(name, result, now_secs());
        match finished {
            Finished::Done => {
                tracing::info!(event = "satellite.auto_updated", host = %name, "the worker machine runs this build now");
                self.hub.machine_updated(name);
            }
            Finished::Waiting => {
                tracing::info!(event = "satellite.auto_update_waiting", host = %name, "installed; the service there switches once its workers are done");
            }
            Finished::Retry => {}
            Finished::Notice(notice) => {
                gitoodo_core::alerts::emit_machine_update(&self.state_dir, name, &notice);
            }
        }
    }
}

/// Asks a worker machine that waits to take up its installed build to switch now (#1464):
/// its service does so only when no worker runs there (`satellite --restart-idle`), so this
/// never stops one. The next poll sees the result.
async fn ask_switch(name: &str, link: &Link) {
    use gitoodo_core::satellite_host::Restart;
    let tools = gitoodo_core::satellite_host::Tools::from_env();
    match gitoodo_core::satellite_host::restart_idle(&tools, link).await {
        Ok(Restart::Current) => {
            tracing::info!(event = "satellite.switch_asked", host = %name, result = "switched", "the worker machine took up its installed build");
        }
        Ok(Restart::Busy) => {
            tracing::debug!(event = "satellite.switch_asked", host = %name, result = "busy", "workers still run on the worker machine; it switches when they are done");
        }
        Ok(Restart::Pending) => {
            tracing::debug!(event = "satellite.switch_asked", host = %name, result = "pending", "the older service there switches when it ends");
        }
        Err(err) => {
            tracing::debug!(event = "satellite.switch_asked", host = %name, result = "failed", kind = err.kind.as_str(), "the worker machine was not asked to switch; asked again later");
        }
    }
}

fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

#[derive(Debug, Clone, Default)]
pub struct SatFacts {
    pub link: Link,
    /// The last poll succeeded.
    pub online: bool,
    /// The last poll found a sleep-compatible failure on a wakeable or test machine.
    pub sleeping: bool,
    /// A requested wake round is queued or running; passive polls still treat it as asleep.
    pub waking: bool,
    /// Last wake failure, kept to prevent automatic retries on every ready issue.
    pub wake_error: Option<String>,
    /// A saved Wake-on-LAN plan exists for it, so a wake request can send a packet.
    pub wakeable: bool,
    /// Why the last poll did not reach it (#2538), so the wait names the step; `None` while it
    /// answers or when the failure came after the handshake.
    pub cause: Option<gitoodo_core::ssh_failure::Cause>,
    /// Its handshake says it runs an older build or waits to take up the new one (#1181,
    /// `satellite_update::Need`): it cannot receive the repository, so it gets no new worker.
    pub outdated: bool,
    /// This build is installed there and waits for its service to take it up, which it does
    /// once no worker runs there (`satellite::watch_binary`).
    pub updating: bool,
    /// It speaks this build's satellite protocol (#1463): while its update waits, a worker that
    /// ended there may still be restarted on the build it runs.
    pub compatible: bool,
    pub os: String,
    pub cores: u32,
    pub free_memory_mb: u64,
    /// Issue keys of the workers the satellite reported.
    pub issues: BTreeSet<String>,
    /// The satellite's view of each worker (idle, stopped by the usage limit): what its hooks
    /// told it there. Older satellites report both as `false`.
    pub workers: BTreeMap<String, gitoodo_core::dispatcher_rpc::WorkerInfo>,
    /// Seconds since the last output of each running worker (hang policy input).
    pub silent: BTreeMap<String, u64>,
    /// Workers that sit silent at a sign-in or start confirmation there, with which.
    pub prompts: BTreeMap<String, gitoodo_core::stall::StallCause>,
    pub providers: Vec<gitoodo_core::orchestration::dispatch::pool::ProviderUsage>,
    /// The satellite's own disk (#970); `None` from older satellites.
    pub disk: Option<gitoodo_core::hygiene::disk::Report>,
    /// The main computer's sign-ins it holds (#1259), by stamp; empty from older satellites.
    pub logins: Vec<gitoodo_core::agent::login_transfer::Held>,
    /// Which of the commands the dispatcher asked about the machine has (`machine_tools`);
    /// `None` before the first answer, when nothing was asked, and from older satellites.
    pub tools: Option<gitoodo_core::machine_tools::Probe>,
    /// What the machine holds and does with this computer's carried setup (`fleet_carry`);
    /// `None` before the first answer and from older satellites.
    pub carry: Option<gitoodo_core::carry::HostStatus>,
    /// What the machine holds of the files chosen for the worker machines (`fleet_files`);
    /// `None` before the first answer, while nothing is carried, and from older satellites.
    pub files: Option<gitoodo_core::satellite_files::HostStatus>,
    /// Its time zone (IANA name), for times its agents write without one; `None` from older
    /// satellites.
    pub zone: Option<String>,
    /// How each agent's login there is billed (#1859); `None` before the first answer and from
    /// older satellites, which report no spend either.
    pub billing: Option<Vec<gitoodo_core::agent_spend::billing::AgentBillingInfo>>,
    /// What its agents offer as it read them (the Codex model list and version); `None` before
    /// the first answer and from older satellites, whose workers then run the agent's default
    /// model (`agent::machine_model`).
    pub agents: Option<Vec<gitoodo_core::agent::machine_model::AgentOffer>>,
}

impl SatFacts {
    /// The machine's time zone ([`Self::zone`]), this computer's where it is not known.
    #[must_use]
    pub fn time_zone(&self) -> jiff::tz::TimeZone {
        self.zone
            .as_deref()
            .and_then(|name| jiff::tz::TimeZone::get(name).ok())
            .unwrap_or_else(jiff::tz::TimeZone::system)
    }

    /// Whether the machine reported a time zone this computer knows ([`Self::time_zone`] is
    /// its own, not this computer's).
    #[must_use]
    pub fn knows_zone(&self) -> bool {
        self.zone
            .as_deref()
            .is_some_and(|name| jiff::tz::TimeZone::get(name).is_ok())
    }
}

impl SatFacts {
    /// The satellite's disk runs low (#970): it takes no new worker.
    #[must_use]
    pub fn disk_low(&self) -> bool {
        self.disk
            .as_ref()
            .is_some_and(|d| d.level >= gitoodo_core::hygiene::disk::Level::Low)
    }
}

/// The issues of the workers a dispatcher owns, per machine name.
pub type Claims = BTreeMap<String, BTreeSet<String>>;

/// What a dispatcher claims on one satellite: its main host id and the issues.
pub type Claim = (String, Vec<String>);

#[derive(Clone, Default)]
pub struct Fleet {
    facts: Arc<Mutex<BTreeMap<String, SatFacts>>>,
    /// Exit records fetched from satellites, until the dispatcher handled them.
    exits: Arc<Mutex<Vec<(String, ExitInfo)>>>,
    /// What the satellites' runs used (#1859), until the dispatcher recorded it.
    spend: Arc<Mutex<Vec<(String, SpendReport)>>>,
    /// Issues whose satellite worker asked a question that this host posted: the worker is
    /// parked there, until the dispatcher released its lease.
    parks: Arc<Mutex<Vec<String>>>,
    /// Issues whose satellite worker closed its umbrella issue through this host (#1816), until
    /// the dispatcher ended their runs.
    closes: Arc<Mutex<Vec<String>>>,
    /// Issues whose satellite worker split its issue (`true`) or recorded a dependency (`false`)
    /// through this host, until the dispatcher ended their runs.
    ends: Arc<Mutex<Vec<(String, bool)>>>,
    /// This dispatcher's main host id and the issues of the workers it owns per machine, sent
    /// with each poll ([`Request::Claim`]); `None` until the dispatcher took over its
    /// predecessor's workers, so nothing is claimed (or left unclaimed) before it knows them.
    claims: Arc<Mutex<Option<(String, Claims)>>>,
    /// What this computer hands to its worker machines (#1259); `None` until the dispatcher
    /// read it.
    offer: Arc<Mutex<Option<LoginOffer>>>,
    offer_at: Arc<Mutex<Option<std::time::Instant>>>,
    /// Worker machines that did not take a sign-in, and when to offer it again.
    retry: Arc<Mutex<LoginRetry>>,
    /// Worker machines whose start waits for this computer's renewed sign-in (#1673).
    renewal: Arc<Mutex<RenewalWait>>,
    /// Agents a worker machine refused to start (not signed in or not installed there, #2269).
    refused: Arc<Mutex<AgentRefusals>>,
    /// The commands each poll asks the machines about (`machine_tools`), as the dispatcher set
    /// them last.
    tool_names: Arc<Mutex<Vec<String>>>,
    /// What this computer carries to its worker machines (`fleet_carry`); `None` until the
    /// dispatcher discovered it.
    carry: Arc<Mutex<Option<carry::CarryOffer>>>,
    /// The files chosen for the worker machines (`fleet_files`); `None` until the dispatcher
    /// read them.
    files: Arc<Mutex<Option<files::FilesOffer>>>,
    /// Per-host wake channels: incremented when a host comes online or its sleeping or disabled
    /// state changes, so `satellite::watch_asks` can recheck its gate promptly.
    wakes: Arc<Mutex<BTreeMap<String, tokio::sync::watch::Sender<u64>>>>,
    /// Per-host "poll now" channels (#2541): raised when a machine says it woke or joined a
    /// network, when its subscription came back, or when this computer itself woke.
    polls: Arc<Mutex<BTreeMap<String, tokio::sync::watch::Sender<u64>>>>,
    /// A wake round returned fresh facts, so the dispatcher can place waiting issues now.
    pub ready_after_wake: Arc<tokio::sync::Notify>,
    /// The running watchers per host, started by [`Self::watch_all`] and matched to
    /// `orchestration.json` by [`Self::sync_hosts`] whenever it is read again (#2425, #2548).
    watchers: Arc<Mutex<Watchers>>,
    /// Hosts currently disabled for dispatch (`setup_pending` or removed from config), so
    /// `satellite::watch_asks` does not keep reconnecting to them (#2425).
    disabled: Arc<Mutex<BTreeSet<String>>>,
    /// Issues whose satellite delivery is currently pushing on this host (#2345), plus the lock
    /// shared with lease updates so authorization and lease release/acquisition never race.
    deliveries: Arc<Mutex<BTreeMap<String, ActiveDelivery>>>,
}

/// The host watchers of a dispatcher: empty and not started until [`Fleet::watch_all`], after
/// which every reread `orchestration.json` starts, stops or restarts them (#2548).
#[derive(Default)]
struct Watchers {
    /// The runtime and auto-update the watchers run with; `None` before [`Fleet::watch_all`].
    started: Option<(tokio::runtime::Handle, Option<AutoUpdate>)>,
    /// Whether the first match after the start ran: only later changes are logged.
    matched: bool,
    hosts: BTreeMap<String, HostWatch>,
}

/// One host's two watchers (poll, question forwarding) and the link they were started with.
struct HostWatch {
    link: Link,
    is_test: bool,
    tasks: Vec<tokio::task::AbortHandle>,
}

impl HostWatch {
    fn stop(&self) {
        for task in &self.tasks {
            task.abort();
        }
    }
}

/// What a reread `orchestration.json` changes about the watched hosts (#2548): hosts to watch
/// newly, hosts no longer configured, and hosts whose connection changed. A host whose link
/// stayed the same is in none of them, so it keeps its watchers and its connection.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct WatchPlan {
    pub start: Vec<String>,
    pub stop: Vec<String>,
    pub restart: Vec<String>,
}

/// Compares the watched hosts' links with the configured ones.
#[must_use]
pub fn plan_watchers(watched: &BTreeMap<String, Link>, configured: &[(String, Link)]) -> WatchPlan {
    let mut plan = WatchPlan::default();
    let mut seen = BTreeSet::new();
    for (name, link) in configured {
        if !seen.insert(name.as_str()) {
            continue;
        }
        match watched.get(name) {
            None => plan.start.push(name.clone()),
            Some(old) if old != link => plan.restart.push(name.clone()),
            Some(_) => {}
        }
    }
    plan.stop = watched
        .keys()
        .filter(|name| !seen.contains(name.as_str()))
        .cloned()
        .collect();
    plan
}

#[derive(Default, Debug)]
pub struct ActiveDelivery {
    count: usize,
    pub release_after_push: Option<std::path::PathBuf>,
}

/// Active hold on an issue while its satellite delivery pushes on the main host (#2345).
/// Dropped automatically when the push finishes, fails, or is cancelled.
pub struct DeliveryHold {
    deliveries: Arc<Mutex<BTreeMap<String, ActiveDelivery>>>,
    issue: String,
}

impl Drop for DeliveryHold {
    fn drop(&mut self) {
        let mut active = self
            .deliveries
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(push) = active.get_mut(&self.issue) {
            push.count -= 1;
            if push.count == 0 {
                if let Some(path) = &push.release_after_push {
                    use gitoodo_core::orchestration::dispatch::lease::LeaseStore;
                    let released = LeaseStore::load(path).and_then(|mut store| {
                        store.release(&self.issue, None)?;
                        store.save(path)
                    });
                    if let Err(error) = released {
                        tracing::error!(issue = %self.issue, %error, "could not release lease after push");
                    }
                }
                active.remove(&self.issue);
            }
        }
    }
}

/// How long a worker machine that did not take a sign-in is left alone: after the first, second
/// and every further refusal in a row. An older satellite does not know the request and ends the
/// session; its update waits until its workers are done, so asking every poll only fills the log.
const LOGIN_BACKOFF: [Duration; 3] = [
    Duration::from_secs(5 * 60),
    Duration::from_secs(15 * 60),
    Duration::from_secs(60 * 60),
];

/// What a satellite's handshake says about its build: another one means it restarted on another
/// build, so a sign-in it refused before is offered again at once.
type BuildSeen = (Option<String>, bool);

fn build_seen(facts: &gitoodo_core::satellite_client::HostFacts) -> BuildSeen {
    (facts.outdated.clone(), facts.updating)
}

/// Per worker machine, the sign-ins it refused in a row, on which build, and until when it is
/// left alone ([`LOGIN_BACKOFF`]).
#[derive(Debug, Default)]
struct LoginRetry(BTreeMap<String, (u32, BuildSeen, std::time::Instant)>);

impl LoginRetry {
    /// Whether `host` on `build` may be sent a sign-in at `now`; a new build ends the pause.
    fn allows(&mut self, host: &str, build: &BuildSeen, now: std::time::Instant) -> bool {
        match self.0.get(host) {
            None => true,
            Some((_, seen, _)) if seen != build => {
                self.0.remove(host);
                true
            }
            Some((_, _, until)) => now >= *until,
        }
    }

    /// Records a refusal; returns how many in a row (1 the first) and the pause before the next.
    fn refused(
        &mut self,
        host: &str,
        build: BuildSeen,
        now: std::time::Instant,
    ) -> (u32, Duration) {
        let count = match self.0.get(host) {
            Some((count, seen, _)) if *seen == build => count + 1,
            _ => 1,
        };
        let pause = LOGIN_BACKOFF[(count as usize - 1).min(LOGIN_BACKOFF.len() - 1)];
        self.0.insert(host.to_owned(), (count, build, now + pause));
        (count, pause)
    }

    fn taken(&mut self, host: &str) {
        self.0.remove(host);
    }
}

/// How long starts of an agent on a worker machine wait for this computer's renewed sign-in
/// after the machine refused one because the sign-in it holds runs out (#1673). Claude Code
/// renews its login in its last five minutes; a renewal that has not come by then is a fault
/// the user hears about.
pub const RENEWAL_WAIT_SECS: i64 = 15 * 60;

/// Per worker machine and agent, the sign-in (its stamp) the machine held when it refused a
/// start because that one runs out and the renewed one had not arrived (`SIGN_IN_RENEWING`),
/// and since when (seconds). Starts of that agent there wait until the machine holds another
/// sign-in, at most [`RENEWAL_WAIT_SECS`]; such a refusal is no failed attempt.
#[derive(Debug, Default)]
struct RenewalWait(BTreeMap<(String, &'static str), (Option<String>, i64)>);

impl RenewalWait {
    /// A start on `host` was refused while it holds `held`: `true` when the start waits for
    /// the renewed sign-in, `false` when it waited for this very one long enough already.
    fn refused(
        &mut self,
        host: &str,
        agent: gitoodo_core::agent::AgentKind,
        held: Option<String>,
        now: i64,
    ) -> bool {
        let key = (host.to_owned(), agent.program());
        match self.0.get(&key) {
            Some((stamp, since)) if *stamp == held => {
                now.saturating_sub(*since) < RENEWAL_WAIT_SECS
            }
            _ => {
                self.0.insert(key, (held, now));
                true
            }
        }
    }

    /// Whether starts of `agent` on `host`, which holds `held` now, still wait.
    fn pending(
        &mut self,
        host: &str,
        agent: gitoodo_core::agent::AgentKind,
        held: Option<&str>,
        now: i64,
    ) -> bool {
        let key = (host.to_owned(), agent.program());
        let Some((stamp, since)) = self.0.get(&key) else {
            return false;
        };
        if stamp.as_deref() != held {
            // The renewed sign-in is there.
            self.0.remove(&key);
            return false;
        }
        now.saturating_sub(*since) < RENEWAL_WAIT_SECS
    }
}

/// How long an agent a worker machine refused to start stays off it: after the first, second
/// and every further refusal in a row (#2269).
const AGENT_REFUSAL_HOLD: [i64; 3] = [10 * 60, 30 * 60, 60 * 60];

/// Per worker machine and agent, the starts it refused in a row because the agent is not signed
/// in or not installed there although its report said ready (Antigravity on hpbox, #2251), the
/// sign-in of this computer the machine held then, and until when (seconds). The agent takes no
/// worker there meanwhile, so its share of the worker distribution goes to the machines where it
/// starts, while the machine keeps taking the other agents. Another sign-in arriving there, or
/// a start that went through, ends the hold.
#[derive(Debug, Default)]
struct AgentRefusals(BTreeMap<(String, &'static str), (u32, Option<String>, i64)>);

impl AgentRefusals {
    fn refused(
        &mut self,
        host: &str,
        agent: gitoodo_core::agent::AgentKind,
        held: Option<String>,
        now: i64,
    ) {
        let entry = self
            .0
            .entry((host.to_owned(), agent.program()))
            .or_insert((0, None, now));
        let step = usize::try_from(entry.0).unwrap_or(usize::MAX);
        let hold = AGENT_REFUSAL_HOLD[step.min(AGENT_REFUSAL_HOLD.len() - 1)];
        *entry = (entry.0.saturating_add(1), held, now.saturating_add(hold));
    }

    fn holds(
        &mut self,
        host: &str,
        agent: gitoodo_core::agent::AgentKind,
        held: Option<&str>,
        now: i64,
    ) -> bool {
        let key = (host.to_owned(), agent.program());
        let Some((_, stamp, until)) = self.0.get(&key) else {
            return false;
        };
        if stamp.as_deref() != held {
            // Another sign-in reached the machine: the next start may work.
            self.0.remove(&key);
            return false;
        }
        now < *until
    }
}

/// How often this computer's sign-ins for worker machines are read again: a Codex access token
/// renewed here reaches the worker machines within this time.
pub const OFFER_SECS: u64 = 300;

/// This computer's sign-ins for worker machines (#1259) and, per machine, the agents for which
/// the user took it back.
#[derive(Debug, Clone, Default)]
pub struct LoginOffer {
    pub grants: Vec<gitoodo_core::agent::login_transfer::Grant>,
    pub off: BTreeMap<String, Vec<gitoodo_core::agent::AgentKind>>,
    /// Agents whose sign-in this computer no longer has to hand on (signed out here, #1274):
    /// every machine drops what it holds, so none keeps working with the old account.
    pub withdraw: Vec<gitoodo_core::agent::AgentKind>,
}

/// What to send a worker machine (`Request::Logins`): the grants of agents that are signed out
/// there (by its report), whose transferred sign-in it uses, or whose account there is another
/// than the grant's (#1274: the machine follows this computer's account), unless it holds that
/// very one already (or `force` names the agent: a start was just refused for it), and a revoke
/// for every held one the user took back or this computer withdrew. `None` when nothing is to be
/// sent.
#[must_use]
pub fn login_order(
    offer: &LoginOffer,
    host: &str,
    facts: &SatFacts,
    force: Option<gitoodo_core::agent::AgentKind>,
) -> Option<gitoodo_core::dispatcher_rpc::Request> {
    use gitoodo_core::agent::AgentKind;
    let off = offer.off.get(host).map(Vec::as_slice).unwrap_or_default();
    let held = |agent: AgentKind| facts.logins.iter().find(|h| h.agent == agent);
    let revoke: Vec<AgentKind> = facts
        .logins
        .iter()
        .filter(|h| off.contains(&h.agent) || offer.withdraw.contains(&h.agent))
        .map(|h| h.agent)
        .collect();
    let grants: Vec<_> = offer
        .grants
        .iter()
        .filter(|g| !off.contains(&g.agent))
        .filter(|g| {
            let signed_out = facts.providers.iter().any(|p| {
                p.agent == g.agent
                    && p.usage.problem
                        == Some(gitoodo_core::orchestration::dispatch::usage::Problem::NotSignedIn)
            });
            let other_account = g.fingerprint.is_some()
                && facts
                    .providers
                    .iter()
                    .any(|p| p.agent == g.agent && p.login != g.fingerprint);
            let held = held(g.agent);
            let needed = force == Some(g.agent)
                || signed_out
                || other_account
                || held.is_some_and(|h| h.used);
            needed && held.is_none_or(|h| h.stamp != g.stamp)
        })
        .cloned()
        .collect();
    (!grants.is_empty() || !revoke.is_empty())
        .then_some(gitoodo_core::dispatcher_rpc::Request::Logins { grants, revoke })
}

/// What is known of a configured machine before its first answer: how to reach it and the
/// system stored at setup, so an offline machine still counts for its platform.
fn seed(host: &gitoodo_core::orchestration::config::HostConfig) -> SatFacts {
    SatFacts {
        link: host.link(),
        os: host.platform.clone().unwrap_or_default(),
        ..SatFacts::default()
    }
}

impl Fleet {
    #[must_use]
    pub fn snapshot(&self) -> BTreeMap<String, SatFacts> {
        self.facts
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The commands the next polls ask each machine about (`machine_tools`).
    pub fn set_tool_names(&self, names: Vec<String>) {
        *self
            .tool_names
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = names;
    }

    /// What the next polls carry to the machines.
    pub fn set_carry(&self, offer: carry::CarryOffer) {
        *self.carry.lock().unwrap_or_else(PoisonError::into_inner) = Some(offer);
    }

    /// The user's choices per machine, from the current configuration; they take effect at
    /// the next poll.
    pub fn set_carry_choices(&self, choices: BTreeMap<String, carry::Choice>) {
        if let Some(offer) = self
            .carry
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_mut()
        {
            offer.choices = choices;
        }
    }

    /// What the next polls send of the chosen files; the machines' last checks stay with an
    /// offer of the same source.
    pub fn set_files(&self, offer: files::FilesOffer) {
        let mut slot = self.files.lock().unwrap_or_else(PoisonError::into_inner);
        let offer = match slot.as_ref() {
            Some(old) if old.source == offer.source => files::FilesOffer {
                last: Arc::clone(&old.last),
                ..offer
            },
            _ => offer,
        };
        *slot = Some(offer);
    }

    fn files_offer(&self) -> Option<files::FilesOffer> {
        self.files
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn carry_offer(&self) -> Option<carry::CarryOffer> {
        self.carry
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn tool_names(&self) -> Vec<String> {
        self.tool_names
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Checks `check` while holding the delivery lock and, on `Ok(())`, marks `issue` as
    /// delivering until the returned [`DeliveryHold`] drops (#2345). While held, the dispatcher
    /// neither releases nor replaces `issue`'s lease, so a push never lands under a successor's
    /// lease.
    ///
    /// # Errors
    /// Whatever `check` returned.
    pub fn hold_delivery<E>(
        &self,
        issue: &str,
        check: impl FnOnce() -> Result<(), E>,
    ) -> Result<DeliveryHold, E> {
        let mut active = self
            .deliveries
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        check()?;
        active.entry(issue.to_owned()).or_default().count += 1;
        Ok(DeliveryHold {
            deliveries: Arc::clone(&self.deliveries),
            issue: issue.to_owned(),
        })
    }

    /// Whether a satellite delivery for `issue` is currently pushing on this host.
    #[must_use]
    pub fn is_delivering(&self, issue: &str) -> bool {
        self.deliveries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains_key(issue)
    }

    /// Issues whose satellite delivery is currently pushing on this host.
    #[must_use]
    pub fn delivering_issues(&self) -> BTreeSet<String> {
        self.deliveries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .keys()
            .cloned()
            .collect()
    }

    /// Runs `work` under the same lock as [`Self::hold_delivery`], passing the map of issues
    /// whose satellite delivery is currently pushing.
    pub fn with_delivery_lock<T>(
        &self,
        work: impl FnOnce(&mut BTreeMap<String, ActiveDelivery>) -> T,
    ) -> T {
        let mut active = self
            .deliveries
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        work(&mut active)
    }

    /// Exit records fetched since the last call (host name, record), keeping records whose issue
    /// is currently pushing a satellite delivery for the next round.
    pub fn take_exits(&self, busy: &BTreeMap<String, ActiveDelivery>) -> Vec<(String, ExitInfo)> {
        let mut exits = self.exits.lock().unwrap_or_else(PoisonError::into_inner);
        if busy.is_empty() {
            return std::mem::take(&mut *exits);
        }
        let (keep, take): (Vec<_>, Vec<_>) = std::mem::take(&mut *exits)
            .into_iter()
            .partition(|(_, exit)| busy.contains_key(&exit.issue));
        *exits = keep;
        take
    }

    /// The satellites' spend readings fetched since the last call (host name, reading; #1859).
    pub fn take_spend(&self) -> Vec<(String, SpendReport)> {
        std::mem::take(&mut *self.spend.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Records that the satellite worker of `issue` is parked: its question is posted.
    pub fn note_parked(&self, issue: &str) {
        self.parks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(issue.to_owned());
    }

    /// Records that this host closed the umbrella issue of the satellite worker of `issue`
    /// (#1816): the satellite ends the worker without an exit record.
    pub fn note_closed(&self, issue: &str) {
        self.closes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(issue.to_owned());
    }

    /// Records that this host split the issue of the satellite worker of `issue` (`split`) or
    /// recorded its dependency: the satellite ends the worker without an exit record.
    pub fn note_ended(&self, issue: &str, split: bool) {
        self.ends
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((issue.to_owned(), split));
    }

    /// Satellite workers that split their issue (`true`) or recorded a dependency since the last
    /// call, deferring any whose satellite delivery is currently pushing.
    pub fn take_ended(&self) -> Vec<(String, bool)> {
        let busy = self.delivering_issues();
        let mut ends = self.ends.lock().unwrap_or_else(PoisonError::into_inner);
        if busy.is_empty() {
            return std::mem::take(&mut *ends);
        }
        let (keep, take): (Vec<_>, Vec<_>) = std::mem::take(&mut *ends)
            .into_iter()
            .partition(|(issue, _)| busy.contains(issue));
        *ends = keep;
        take
    }

    /// Satellite workers that closed their umbrella issue since the last call, deferring any
    /// whose satellite delivery is currently pushing.
    pub fn take_closes(&self) -> Vec<String> {
        let busy = self.delivering_issues();
        let mut closes = self.closes.lock().unwrap_or_else(PoisonError::into_inner);
        if busy.is_empty() {
            return std::mem::take(&mut *closes);
        }
        let (keep, take): (Vec<_>, Vec<_>) = std::mem::take(&mut *closes)
            .into_iter()
            .partition(|issue| busy.contains(issue));
        *closes = keep;
        take
    }

    /// Parked satellite workers recorded since the last call, deferring any whose satellite
    /// delivery is currently pushing.
    pub fn take_parks(&self) -> Vec<String> {
        let busy = self.delivering_issues();
        let mut parks = self.parks.lock().unwrap_or_else(PoisonError::into_inner);
        if busy.is_empty() {
            return std::mem::take(&mut *parks);
        }
        let (keep, take): (Vec<_>, Vec<_>) = std::mem::take(&mut *parks)
            .into_iter()
            .partition(|issue| busy.contains(issue));
        *parks = keep;
        take
    }

    /// The workers the dispatcher with main host id `owner` owns now, by machine name.
    pub fn set_claims(&self, owner: String, claims: Claims) {
        *self.claims.lock().unwrap_or_else(PoisonError::into_inner) = Some((owner, claims));
    }

    /// What to claim on `host`: `None` before the dispatcher set its claims. The workers on a
    /// machine no longer configured (renamed, removed) are claimed on every machine: the
    /// dispatcher cannot tell where they run now, and a claim too many only keeps a worker.
    fn claims_on(&self, host: &str) -> Option<Claim> {
        let known = self.facts.lock().unwrap_or_else(PoisonError::into_inner);
        let claims = self.claims.lock().unwrap_or_else(PoisonError::into_inner);
        let (owner, all) = claims.as_ref()?;
        let issues: BTreeSet<String> = all
            .iter()
            .filter(|(name, _)| name.as_str() == host || !known.contains_key(name.as_str()))
            .flat_map(|(_, issues)| issues.iter().cloned())
            .collect();
        Some((owner.clone(), issues.into_iter().collect()))
    }

    /// This computer's sign-ins for worker machines, as the dispatcher read them last.
    pub fn set_offer(&self, offer: LoginOffer) {
        *self.offer.lock().unwrap_or_else(PoisonError::into_inner) = Some(offer);
    }

    /// This computer's sign-ins for worker machines as last set; `None` before the first time.
    #[must_use]
    pub fn offer(&self) -> Option<LoginOffer> {
        self.offer
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Sends `host` this computer's sign-ins it needs now (before a worker starts there, or
    /// with `force` after a start was refused for that agent), on `via` (a start's open
    /// connection and its handshake, #1424) or in a session of its own; nothing when it needs
    /// none.
    pub async fn push_logins(
        &self,
        host: &str,
        link: &Link,
        via: Option<(
            &mut gitoodo_core::satellite_client::Session,
            &gitoodo_core::satellite_client::HostFacts,
        )>,
        force: Option<gitoodo_core::agent::AgentKind>,
    ) {
        let Some(order) = self.login_order_for(host, force) else {
            return;
        };
        let mut own = None;
        let (session, hello) = match via {
            Some((session, hello)) => (session, hello),
            None => {
                let Ok(opened) = gitoodo_core::satellite_client::hello(link).await else {
                    return;
                };
                let (session, hello) = own.insert(opened);
                (session, &*hello)
            }
        };
        let mut facts = self.snapshot().remove(host).unwrap_or_default();
        send_logins(
            host,
            session,
            &order,
            &mut facts,
            (&self.retry, build_seen(hello)),
        )
        .await;
        if let Some(known) = self
            .facts
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get_mut(host)
        {
            known.logins = facts.logins;
        }
    }

    /// The stamp of the sign-in of `agent` that `host` holds by its last facts.
    fn held_stamp(&self, host: &str, agent: gitoodo_core::agent::AgentKind) -> Option<String> {
        self.facts
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(host)?
            .logins
            .iter()
            .find(|h| h.agent == agent)
            .map(|h| h.stamp.clone())
    }

    /// `host` refused a start of `agent` because the agent is not signed in or not installed
    /// there (#2269): the agent takes no worker there for a while ([`AgentRefusals`]).
    pub fn refuse_agent(&self, host: &str, agent: gitoodo_core::agent::AgentKind, now: i64) {
        let held = self.held_stamp(host, agent);
        self.refused
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .refused(host, agent, held, now);
    }

    /// Whether `agent` takes no worker on `host` now after it refused one ([`Self::refuse_agent`]).
    #[must_use]
    pub fn agent_refused(
        &self,
        host: &str,
        agent: gitoodo_core::agent::AgentKind,
        now: i64,
    ) -> bool {
        let held = self.held_stamp(host, agent);
        self.refused
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .holds(host, agent, held.as_deref(), now)
    }

    /// A worker of `agent` started on `host`: an earlier refusal there no longer counts.
    pub fn agent_started(&self, host: &str, agent: gitoodo_core::agent::AgentKind) {
        self.refused
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .0
            .remove(&(host.to_owned(), agent.program()));
    }

    /// `host` refused a start of `agent` because the sign-in it holds from this computer runs
    /// out and the renewed one has not arrived (#1673): `true` when the start waits for it (no
    /// fault), `false` once it waited [`RENEWAL_WAIT_SECS`] for this one in vain.
    pub fn await_renewal(
        &self,
        host: &str,
        agent: gitoodo_core::agent::AgentKind,
        now: i64,
    ) -> bool {
        let held = self.held_stamp(host, agent);
        self.renewal
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .refused(host, agent, held, now)
    }

    /// Whether starts of `agent` on `host` wait for this computer's renewed sign-in
    /// ([`Self::await_renewal`]): until the machine holds another one.
    #[must_use]
    pub fn renewal_pending(
        &self,
        host: &str,
        agent: gitoodo_core::agent::AgentKind,
        now: i64,
    ) -> bool {
        let held = self.held_stamp(host, agent);
        self.renewal
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pending(host, agent, held.as_deref(), now)
    }

    /// Whether this computer's sign-ins are due to be read again: every [`OFFER_SECS`], at
    /// once after `force` (a change in the settings) or before the first time.
    pub fn offer_due(&self, force: bool) -> bool {
        let mut at = self.offer_at.lock().unwrap_or_else(PoisonError::into_inner);
        let due = force || at.is_none_or(|t| t.elapsed() >= Duration::from_secs(OFFER_SECS));
        if due {
            *at = Some(std::time::Instant::now());
        }
        due
    }

    /// The order for `host` by its last facts (`force`: a start was refused for that agent).
    #[must_use]
    pub fn login_order_for(
        &self,
        host: &str,
        force: Option<gitoodo_core::agent::AgentKind>,
    ) -> Option<gitoodo_core::dispatcher_rpc::Request> {
        let offer = self
            .offer
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()?;
        let facts = self.snapshot().remove(host)?;
        login_order(&offer, host, &facts, force)
    }

    /// Whether this computer has a sign-in of `agent` to hand on.
    #[must_use]
    pub fn offers(&self, agent: gitoodo_core::agent::AgentKind) -> bool {
        self.offer
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .is_some_and(|o| o.grants.iter().any(|g| g.agent == agent))
    }

    /// The agents the user took back per machine, from the current configuration.
    pub fn set_off(&self, off: BTreeMap<String, Vec<gitoodo_core::agent::AgentKind>>) {
        if let Some(offer) = self
            .offer
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_mut()
        {
            offer.off = off;
        }
    }

    /// Forgets the silence (and a prompt) of a worker that was just restarted or stopped (the next
    /// poll refills it).
    pub fn clear_silent(&self, host: &str, issue: &str) {
        if let Some(f) = self
            .facts
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get_mut(host)
        {
            f.silent.remove(issue);
            f.prompts.remove(issue);
        }
    }

    /// Test seam: what this dispatcher claims on `host` (its test runs on Unix only).
    #[cfg(all(test, unix))]
    pub fn claims_for_test(&self, host: &str) -> Option<Claim> {
        self.claims_on(host)
    }

    /// The watched hosts with the ids of their watcher tasks.
    #[cfg(test)]
    fn watched_for_test(&self) -> BTreeMap<String, Vec<tokio::task::Id>> {
        self.watchers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .hosts
            .iter()
            .map(|(name, watch)| {
                (
                    name.clone(),
                    watch
                        .tasks
                        .iter()
                        .map(tokio::task::AbortHandle::id)
                        .collect(),
                )
            })
            .collect()
    }

    #[cfg(test)]
    pub fn set_for_test(&self, name: &str, facts: SatFacts) {
        self.set(name, facts);
    }

    #[cfg(test)]
    #[cfg_attr(windows, expect(dead_code, reason = "only Unix tests use it"))]
    pub fn push_exit_for_test(&self, host: &str, exit: ExitInfo) {
        self.exits
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((host.to_owned(), exit));
    }

    /// Subscribes to changes that can affect `name`'s question subscription gate.
    #[must_use]
    pub fn host_wake(&self, name: &str) -> tokio::sync::watch::Receiver<u64> {
        self.wakes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entry(name.to_owned())
            .or_insert_with(|| tokio::sync::watch::Sender::new(0))
            .subscribe()
    }

    /// Signals `name`'s `watch_asks` loop to wake up from backoff or idle wait (#2425).
    pub fn wake_host(&self, name: &str) {
        let sender = self
            .wakes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(name)
            .cloned();
        if let Some(sender) = sender {
            sender.send_modify(|n| *n = n.wrapping_add(1));
        }
    }

    /// Subscribes to "poll now" signals for `name` (#2541).
    #[must_use]
    pub fn host_poll(&self, name: &str) -> tokio::sync::watch::Receiver<u64> {
        self.polls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entry(name.to_owned())
            .or_insert_with(|| tokio::sync::watch::Sender::new(0))
            .subscribe()
    }

    /// Polls `name` at once instead of at its next interval (#2541): it woke from sleep, joined
    /// a network or its subscription came back, so waiting work can start now.
    pub fn poll_now(&self, name: &str) {
        let sender = self
            .polls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(name)
            .cloned();
        if let Some(sender) = sender {
            sender.send_modify(|n| *n = n.wrapping_add(1));
        }
    }

    /// This computer woke from sleep or joined a network (#2541): every machine is polled at
    /// once and every subscription leaves its backoff, since the links of the sleep are gone.
    pub fn rejoin_all(&self) {
        let names: Vec<String> = self
            .watchers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .hosts
            .keys()
            .cloned()
            .collect();
        for name in names {
            self.poll_now(&name);
            self.wake_host(&name);
        }
    }

    /// Whether `name`'s last poll succeeded (#2425).
    #[must_use]
    pub fn is_host_online(&self, name: &str) -> bool {
        self.facts
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(name)
            .is_some_and(|f| f.online)
    }

    #[must_use]
    pub fn is_host_sleeping(&self, name: &str) -> bool {
        self.facts
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(name)
            .is_some_and(|f| f.sleeping)
    }

    pub fn has_sleeping_hosts(&self) -> bool {
        self.facts
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .values()
            .any(|facts| facts.sleeping)
    }

    pub fn host_sleep(&self) -> BTreeMap<String, gitoodo_core::dispatcher_rpc::HostSleep> {
        use gitoodo_core::dispatcher_rpc::HostSleep;
        let disabled = self
            .disabled
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        self.facts
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            // A disabled host (`setup_pending`) refuses wake requests, so it offers none.
            .filter(|(name, _)| !disabled.contains(*name))
            .map(|(name, facts)| {
                (
                    name.clone(),
                    HostSleep {
                        sleeping: facts.sleeping,
                        waking: facts.waking,
                        wakeable: facts.wakeable,
                        wake_failed: !facts.online && facts.wake_error.is_some(),
                    },
                )
            })
            .collect()
    }

    /// Queues a single wake round in the host's poll loop. Concurrent requests join that round.
    pub fn request_wake(&self, name: &str) -> bool {
        self.queue_wake(name, false)
    }

    fn queue_wake(&self, name: &str, retry_failed: bool) -> bool {
        if self.is_host_disabled(name) {
            return false;
        }
        let started = self
            .facts
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get_mut(name)
            .is_some_and(|facts| {
                let can_wake = facts.sleeping || (retry_failed && facts.wake_error.is_some());
                if !can_wake || facts.waking {
                    return false;
                }
                facts.sleeping = true;
                facts.waking = true;
                true
            });
        if started {
            self.poll_now(name);
        }
        started
    }

    /// Waits for the requested desktop's wake result, including when dispatch already queued it.
    pub async fn wake_for_desktop(&self, name: &str) -> Result<(), String> {
        let name = self
            .facts
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .keys()
            .find(|host| host.eq_ignore_ascii_case(name))
            .cloned();
        let Some(name) = name else {
            return Ok(());
        };
        if self.is_host_disabled(&name) {
            return Err(format!("{name} is not set up yet and cannot be woken"));
        }
        let mut changed = self.host_wake(&name);
        // A new desktop request can retry a failed wake through the same poll loop.
        self.queue_wake(&name, true);
        loop {
            let state = self
                .facts
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .get(&name)
                .map(|facts| (facts.waking, facts.wake_error.clone()));
            match state {
                Some((true, _)) => {}
                Some((false, Some(error))) => return Err(error),
                _ => return Ok(()),
            }
            if self.is_host_disabled(&name) || changed.changed().await.is_err() {
                return Err(format!("{name} is no longer available for a desktop check"));
            }
        }
    }

    /// Whether `name` currently has running workers that depend on ask/delivery forwarding (#2425).
    #[must_use]
    pub fn has_workers(&self, name: &str) -> bool {
        self.facts
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(name)
            .is_some_and(|f| !f.issues.is_empty())
    }

    /// Whether `name` is currently disabled (`setup_pending` or removed from config, #2425).
    #[must_use]
    pub fn is_host_disabled(&self, name: &str) -> bool {
        self.disabled
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains(name)
    }

    /// Syncs which configured hosts are disabled (`setup_pending` or removed from `config.hosts`)
    /// so `watch_asks` skips reconnects for them and wakes promptly when one becomes active (#2425).
    ///
    /// Once [`Self::watch_all`] ran, it also matches the watchers to `hosts` (#2548): a new host
    /// gets its watchers, a removed one loses them and its facts, and one whose connection
    /// changed (ssh target, port, password sign-in, shell) is watched anew. A host whose link
    /// stayed the same keeps its watchers, so its connection and its workers are not touched.
    pub fn sync_hosts(&self, hosts: &[gitoodo_core::orchestration::config::HostConfig]) {
        self.sync_watchers(hosts);
        let configured: BTreeMap<&str, bool> = hosts
            .iter()
            .map(|h| (h.name.as_str(), h.setup_pending))
            .collect();
        let watched: BTreeSet<String> = self
            .watchers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .hosts
            .keys()
            .cloned()
            .collect();
        let mut next = BTreeSet::new();
        for (name, pending) in &configured {
            if *pending {
                next.insert((*name).to_owned());
            }
        }
        for name in watched {
            if !configured.contains_key(name.as_str()) {
                next.insert(name);
            }
        }
        let changed: Vec<String> = {
            let mut disabled = self.disabled.lock().unwrap_or_else(PoisonError::into_inner);
            let diff = disabled.symmetric_difference(&next).cloned().collect();
            *disabled = next;
            diff
        };
        for name in changed {
            self.wake_host(&name);
        }
    }

    fn set(&self, name: &str, facts: SatFacts) {
        let (changed, woken) = {
            let mut map = self.facts.lock().unwrap_or_else(PoisonError::into_inner);
            let previous = map.get(name);
            let was_sleeping = previous.is_some_and(|f| f.sleeping);
            let changed = (facts.online && !previous.is_some_and(|f| f.online))
                || facts.sleeping != was_sleeping;
            let woken = facts.online && was_sleeping;
            map.insert(name.to_owned(), facts);
            (changed, woken)
        };
        if changed {
            self.wake_host(name);
        }
        if woken {
            self.ready_after_wake.notify_one();
        }
    }

    /// How long the watcher of `name` waits for its next poll after `failures` failed polls in a
    /// row: the short offline interval only for a machine that should take work and is away for
    /// less than [`OFFLINE_FAST_POLLS`] polls. A sleeping, disabled or removed machine keeps the
    /// regular interval.
    #[must_use]
    pub fn poll_wait(&self, name: &str, failures: u32) -> Duration {
        poll_interval(
            self.is_host_online(name)
                || self.is_host_sleeping(name)
                || self.is_host_disabled(name)
                || failures >= OFFLINE_FAST_POLLS,
        )
    }

    /// Records whether the machine has a saved Wake-on-LAN plan (from a passive poll).
    fn note_wakeable(&self, name: &str, wakeable: bool) {
        if let Some(facts) = self
            .facts
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get_mut(name)
        {
            facts.wakeable = wakeable;
        }
    }

    fn record_poll_failure(
        &self,
        name: &str,
        cause: Option<Cause>,
        wakeable_or_test: bool,
        wake_error: Option<&str>,
        auto: Option<&AutoUpdate>,
    ) -> bool {
        let (sleeping, sleep_changed) = self
            .facts
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get_mut(name)
            .map_or((false, false), |facts| {
                facts.online = false;
                facts.cause = cause;
                if let Some(error) = wake_error {
                    facts.wake_error = Some(error.to_owned());
                    facts.waking = false;
                }
                let sleeping = facts.waking
                    || (facts.wake_error.is_none()
                        && wakeable_or_test
                        && matches!(cause, Some(Cause::NoAnswer | Cause::NameUnresolved)));
                (
                    sleeping,
                    std::mem::replace(&mut facts.sleeping, sleeping) != sleeping,
                )
            });
        if sleep_changed {
            self.wake_host(name);
        }
        if let Some(auto) = auto {
            if sleeping || self.is_host_disabled(name) {
                auto.hub.host_reached(name);
            } else {
                auto.hub.host_away(&auto.state_dir, name, cause);
            }
        }
        sleeping
    }

    /// Why the machine was not reached on its last poll (#2538).
    #[must_use]
    pub fn offline_cause(&self, name: &str) -> Option<gitoodo_core::ssh_failure::Cause> {
        self.facts
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(name)
            .filter(|f| !f.online)
            .and_then(|f| f.cause)
    }

    /// Starts the watchers of all configured hosts (poll plus question forwarding); with `auto`,
    /// a machine that runs another build is updated by itself (#1181). From then on every
    /// [`Self::sync_hosts`] keeps them matched to the configuration (#2548).
    pub fn watch_all(
        &self,
        hosts: &[gitoodo_core::orchestration::config::HostConfig],
        auto: Option<AutoUpdate>,
    ) {
        self.watchers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .started = Some((tokio::runtime::Handle::current(), auto));
        self.sync_hosts(hosts);
    }

    /// Starts, stops and restarts the host watchers for `hosts` (#2548); nothing before
    /// [`Self::watch_all`].
    fn sync_watchers(&self, hosts: &[gitoodo_core::orchestration::config::HostConfig]) {
        let mut watchers = self.watchers.lock().unwrap_or_else(PoisonError::into_inner);
        let Some((runtime, auto)) = watchers.started.clone() else {
            return;
        };
        let watched: BTreeMap<String, Link> = watchers
            .hosts
            .iter()
            .map(|(name, watch)| (name.clone(), watch.link.clone()))
            .collect();
        let configured: Vec<(String, Link)> =
            hosts.iter().map(|h| (h.name.clone(), h.link())).collect();
        let plan = plan_watchers(&watched, &configured);
        let first = !std::mem::replace(&mut watchers.matched, true);
        for name in &plan.stop {
            if let Some(watch) = watchers.hosts.remove(name) {
                watch.stop();
            }
            self.facts
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .remove(name);
            self.wake_host(name);
            self.wakes
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .remove(name);
            tracing::info!(event = "dispatch.host_removed", host = %name, "worker machine removed; its watchers stopped");
        }
        for h in hosts {
            let restart = plan.restart.contains(&h.name);
            if !restart && !plan.start.contains(&h.name) {
                if let Some(watch) = watchers.hosts.get_mut(&h.name) {
                    watch.is_test = h.is_test();
                }
                continue;
            }
            if let Some(old) = watchers.hosts.remove(&h.name) {
                old.stop();
            }
            if restart {
                // Its workers and last answer stay; the next poll over the new link renews them.
                if let Some(facts) = self
                    .facts
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .get_mut(&h.name)
                {
                    facts.link = h.link();
                    facts.wake_error = None;
                }
                tracing::info!(event = "dispatch.host_changed", host = %h.name, "worker machine's connection changed; its watchers restarted");
            } else {
                self.set(&h.name, seed(h));
                if !first {
                    tracing::info!(event = "dispatch.host_added", host = %h.name, "worker machine added; its watchers started");
                }
            }
            let tasks = self.spawn_watchers(&runtime, h, auto.as_ref());
            watchers.hosts.insert(
                h.name.clone(),
                HostWatch {
                    link: h.link(),
                    is_test: h.is_test(),
                    tasks,
                },
            );
        }
    }

    /// Whether `name` is a test host, if it is still watched over `link`.
    fn watched_test_role(&self, name: &str, link: &Link) -> Option<bool> {
        self.watchers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .hosts
            .get(name)
            .filter(|watch| &watch.link == link)
            .map(|watch| watch.is_test)
    }

    /// Spawns `h`'s poll loop and question forwarding.
    fn spawn_watchers(
        &self,
        runtime: &tokio::runtime::Handle,
        h: &gitoodo_core::orchestration::config::HostConfig,
        auto: Option<&AutoUpdate>,
    ) -> Vec<tokio::task::AbortHandle> {
        let asks = runtime.spawn(crate::satellite::watch_asks(
            h.name.clone(),
            h.link(),
            self.clone(),
            auto.map(|a| Arc::clone(&a.hub)),
        ));
        let fleet = self.clone();
        let (name, link) = (h.name.clone(), h.link());
        let auto = auto.cloned();
        let mut poll_asked = self.host_poll(&name);
        let polls = runtime.spawn(async move {
            let mut last_error = String::new();
            let mut failures: u32 = 0;
            let mut last_skew: Option<i64> = None;
            let mut asked = RECHECKS.subscribe();
            let mut seen = *asked.borrow_and_update();
            loop {
                let wanted = take_rechecks(*asked.borrow_and_update(), &mut seen);
                if !wanted.is_empty() {
                    recheck(&link, &wanted).await;
                }
                poll_asked.borrow_and_update();
                let waking = !fleet.is_host_disabled(&name)
                    && fleet
                        .facts
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .get(&name)
                        .is_some_and(|facts| facts.waking);
                let (polled, need) = poll(
                    &link,
                    (fleet.claims_on(&name), fleet.tool_names()),
                    (fleet.offer(), fleet.carry_offer(), fleet.files_offer()),
                    &name,
                    &fleet.retry,
                    waking,
                )
                .await;
                // A stopped watcher must leave the last answer untouched (#2548).
                let Some(is_test) = fleet.watched_test_role(&name, &link) else {
                    return;
                };
                if let Some(auto) = &auto {
                    auto.consider(&name, &link, &need);
                }
                match polled {
                    Ok((facts, (exits, spend), clock)) => {
                        last_error.clear();
                        failures = 0;
                        if let Some(auto) = &auto {
                            auto.hub.host_reached(&name);
                        }
                        if let Some(clock) = clock {
                            note_clock(&name, clock, &mut last_skew);
                        }
                        fleet.set(&name, facts);
                        fleet
                            .exits
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner)
                            .extend(exits.into_iter().map(|e| (name.clone(), e)));
                        fleet
                            .spend
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner)
                            .extend(spend.into_iter().map(|s| (name.clone(), s)));
                    }
                    Err(failure) => {
                        if !waking {
                            fleet.note_wakeable(&name, failure.wakeable);
                        }
                        // A test machine counts as asleep without a wake plan only where its name
                        // resolved before: an unresolvable new name is a typo, not sleep.
                        let test_asleep = is_test
                            && (failure.cause != Some(Cause::NameUnresolved)
                                || failure.known_address);
                        if fleet.record_poll_failure(
                            &name,
                            failure.cause,
                            test_asleep || failure.wakeable,
                            waking.then_some(failure.message.as_str()),
                            auto.as_ref(),
                        ) {
                            last_error.clear();
                            failures = 0;
                        } else {
                            failures = failures.saturating_add(1);
                            if failure.message != last_error {
                                tracing::warn!(event = "dispatch.host_offline", host = %name, error = %failure.message, "satellite unreachable");
                                last_error = failure.message;
                            }
                        }
                    }
                }
                // The next poll after its interval (shorter while the machine does not answer),
                // or at once for "Check limits now" and for a machine back from sleep (#2541).
                tokio::select! {
                    () = tokio::time::sleep(fleet.poll_wait(&name, failures)) => {}
                    _ = asked.changed() => {}
                    _ = poll_asked.changed() => {}
                }
            }
        });
        vec![asks.abort_handle(), polls.abort_handle()]
    }
}

/// Clock skew below this is not worth a new `satellite.clock` line.
const SKEW_TOLERANCE_MS: i64 = 500;

/// Logs the satellite's clock against ours (#749) when the skew is new or changed, so traces
/// line up the satellite's log lines: `(satellite ts, our receive ts)` in unix milliseconds.
fn note_clock(host: &str, (satellite_ms, received_ms): (i64, i64), last: &mut Option<i64>) {
    use gitoodo_core::logging::run::rfc3339_ms;
    let skew_ms = satellite_ms.saturating_sub(received_ms);
    if last.is_some_and(|l| (l - skew_ms).abs() < SKEW_TOLERANCE_MS) {
        return;
    }
    *last = Some(skew_ms);
    tracing::info!(
        event = gitoodo_core::logging::timeline::CLOCK_EVENT,
        component = "satellite",
        host = %host,
        skew_ms,
        satellite_ts = %rfc3339_ms(satellite_ms),
        received_ts = %rfc3339_ms(received_ms),
        "satellite clock is {skew_ms} ms off"
    );
}

/// One poll: facts, exits and spend readings, and the satellite's clock against ours when it
/// tells it.
type Polled = (
    SatFacts,
    (Vec<ExitInfo>, Vec<SpendReport>),
    Option<(i64, i64)>,
);

/// What a poll offers the machine: this computer's sign-ins, its setup and the chosen files.
type Offers = (
    Option<LoginOffer>,
    Option<carry::CarryOffer>,
    Option<files::FilesOffer>,
);

struct PollFailure {
    message: String,
    cause: Option<Cause>,
    wakeable: bool,
    known_address: bool,
}

/// One poll, and what its handshake says about the machine's build (#1181).
async fn poll(
    link: &Link,
    asks: (Option<Claim>, Vec<String>),
    offer: Offers,
    name: &str,
    retry: &Mutex<LoginRetry>,
    waking: bool,
) -> (Result<Polled, PollFailure>, Need) {
    use gitoodo_core::satellite_client::{HelloError, PassiveFailure, handshake_waking};

    let ssh = ssh_program_name();
    let hello = if waking {
        handshake_waking(&ssh, link)
            .await
            .map_err(|error| PassiveFailure {
                error,
                wakeable: false,
                known_address: false,
            })
    } else {
        handshake_passive(&ssh, link).await
    };
    let need =
        satellite_update::need_of(hello.as_ref().map(|(_, facts)| facts).map_err(|f| &f.error));
    let polled = match hello {
        Ok((session, facts)) => poll_session(link, session, facts, asks, offer, name, retry)
            .await
            .map_err(|message| PollFailure {
                message,
                cause: None,
                wakeable: false,
                known_address: false,
            }),
        Err(PassiveFailure {
            error,
            wakeable,
            known_address,
        }) => {
            let cause = match &error {
                HelloError::Unreachable { cause, .. } => Some(*cause),
                HelloError::NotStarted(_) => Some(Cause::SatelliteFailed),
                _ => None,
            };
            Err(PollFailure {
                message: error.to_string(),
                cause,
                wakeable,
                known_address,
            })
        }
    };
    (polled, need)
}

async fn poll_session(
    link: &Link,
    mut session: gitoodo_core::satellite_client::Session,
    facts: gitoodo_core::satellite_client::HostFacts,
    (claims, tools): (Option<Claim>, Vec<String>),
    (offer, carried, chosen): Offers,
    name: &str,
    retry: &Mutex<LoginRetry>,
) -> Result<Polled, String> {
    let workers: BTreeMap<String, gitoodo_core::dispatcher_rpc::WorkerInfo> = match session
        .call(&Request::List)
        .await?
    {
        Reply::Workers { workers } => workers.into_iter().map(|w| (w.issue.clone(), w)).collect(),
        _ => BTreeMap::new(),
    };
    let issues = workers.keys().cloned().collect();
    let build = build_seen(&facts);
    let (
        exits,
        (silent, prompts),
        providers,
        clock,
        disk,
        (logins, zone),
        (spend, billing, agents),
    ) = match session.call(&Request::Report).await? {
        Reply::Report {
            exits,
            silent,
            providers,
            ts,
            disk,
            logins,
            zone,
            spend,
            billing,
            agents,
        } => (
            exits,
            (
                silent.iter().map(|s| (s.issue.clone(), s.secs)).collect(),
                silent
                    .into_iter()
                    .filter_map(|s| Some((s.issue, s.prompt?)))
                    .collect(),
            ),
            providers,
            ts.as_deref()
                .and_then(gitoodo_core::logging::timeline::parse_ts)
                .map(|at| (at, crate::run_trace::now_ms())),
            disk,
            (logins, zone),
            (spend, billing, agents),
        ),
        _ => (
            Vec::new(),
            (BTreeMap::new(), BTreeMap::new()),
            Vec::new(),
            None,
            None,
            (Vec::new(), None),
            (Vec::new(), None, None),
        ),
    };
    // Last: an older satellite answers the unknown request with an error and ends the session.
    if let Some((owner, issues)) = claims {
        let _ = session
            .call(&Request::Claim {
                issues,
                owner: Some(owner),
            })
            .await;
    }
    let mut facts = SatFacts {
        link: link.clone(),
        online: true,
        sleeping: false,
        waking: false,
        wake_error: None,
        // Noted again by the first passive poll that misses it.
        wakeable: false,
        cause: None,
        // As `satellite_update::need_of` reads the same handshake (`Update`, `Waiting`).
        outdated: facts.outdated.is_some() || facts.updating,
        updating: facts.updating,
        compatible: facts.compatible,
        os: facts.os,
        cores: facts.cores,
        free_memory_mb: facts.free_memory_mb,
        issues,
        workers,
        silent,
        prompts,
        providers,
        disk,
        logins,
        tools: None,
        carry: None,
        files: None,
        zone,
        billing,
        agents,
    };
    // After the claim, last: an older satellite answers it with an error and ends the session.
    if let Some(order) = offer.and_then(|o| login_order(&o, name, &facts, None)) {
        send_logins(name, &mut session, &order, &mut facts, (retry, build)).await;
    }
    // The commands the open issues need, last as well; an older satellite does not know the
    // request, and its commands stay unknown.
    if !tools.is_empty()
        && let Ok(Reply::Tools { found }) = session
            .call(&Request::Tools {
                names: tools.clone(),
            })
            .await
    {
        facts.tools = Some(gitoodo_core::machine_tools::Probe::new(&tools, &found));
    }
    // This computer's setup, last of all: an older satellite does not know the requests.
    if let Some(offer) = carried {
        facts.carry = carry::sync(&mut session, &offer, name).await;
    }
    // The chosen files after it, to the machines the switch above takes along (empty to the
    // others, which removes what Gitoodo placed there).
    if let (Some(chosen), Some(on)) = (chosen, facts.carry.as_ref().map(|c| c.on)) {
        facts.files = files::sync(&mut session, &chosen, on, name).await;
    }
    Ok((facts, (exits, spend), clock))
}

/// Sends a [`login_order`] in an open session; on success the facts hold what was sent, so the
/// next poll does not send it again before the satellite reports. A machine that did not take
/// it is left alone for a while ([`LOGIN_BACKOFF`]), unless it comes back on another build:
/// the first refusal is a warning, repeats only a debug line, and the user sees nothing (the
/// machine's update brings the request along).
async fn send_logins(
    name: &str,
    session: &mut gitoodo_core::satellite_client::Session,
    order: &Request,
    facts: &mut SatFacts,
    (retry, build): (&Mutex<LoginRetry>, BuildSeen),
) {
    let Request::Logins { grants, revoke } = order else {
        return;
    };
    let now = std::time::Instant::now();
    if !retry
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .allows(name, &build, now)
    {
        return;
    }
    let error = match session.call(order).await {
        Ok(Reply::Ok) => {
            retry
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .taken(name);
            let agents: Vec<_> = grants.iter().map(|g| g.agent.program()).collect();
            tracing::info!(event = "dispatch.login_sent", host = %name, agents = ?agents, revoked = revoke.len(), "this computer's sign-in sent to the worker machine");
            facts.logins.retain(|h| !revoke.contains(&h.agent));
            for grant in grants {
                facts.logins.retain(|h| h.agent != grant.agent);
                facts
                    .logins
                    .push(gitoodo_core::agent::login_transfer::Held {
                        agent: grant.agent,
                        stamp: grant.stamp.clone(),
                        used: false,
                    });
            }
            return;
        }
        Ok(Reply::Error { message }) => message,
        Ok(_) => return,
        Err(error) => error.to_string(),
    };
    let (count, pause) = retry
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .refused(name, build, now);
    let minutes = pause.as_secs() / 60;
    if count == 1 {
        tracing::warn!(event = "dispatch.login_failed", host = %name, error = %error, retry_min = minutes, "the worker machine did not take the sign-in; offered again later or after its update");
    } else {
        tracing::debug!(event = "dispatch.login_failed", host = %name, error = %error, refusals = count, retry_min = minutes, "the worker machine did not take the sign-in again");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sleeping_poll_failures_set_facts_and_clear_the_away_banner() {
        use gitoodo_core::orchestration::config::DispatchConfig;
        use gitoodo_core::orchestration::dispatch::hang::HangPolicy;
        use gitoodo_core::ssh_failure::Cause;

        let dir = tempfile::tempdir().unwrap();
        let (hub, _rx) = crate::dispatcher::Hub::new(
            HangPolicy::from(&DispatchConfig::default()),
            crate::dispatcher::Timing::PRODUCTION,
        );
        let auto = AutoUpdate {
            hub,
            state_dir: dir.path().to_owned(),
        };
        let fleet = Fleet::default();
        let online = || SatFacts {
            online: true,
            ..SatFacts::default()
        };
        let name = "test-host";
        fleet.set(name, online());

        for cause in [Cause::NoAnswer, Cause::NameUnresolved] {
            assert!(!fleet.record_poll_failure(name, Some(cause), false, None, Some(&auto)));
            assert!(!fleet.is_host_sleeping(name));
            assert_eq!(fleet.poll_wait(name, 1), poll_interval(false));
            assert_eq!(auto.hub.status(now_secs()).machine_faults.len(), 1);

            assert!(fleet.record_poll_failure(name, Some(cause), true, None, Some(&auto)));
            assert!(fleet.is_host_sleeping(name));
            assert!(!fleet.is_host_online(name));
            assert_eq!(fleet.poll_wait(name, 1), poll_interval(true));
            assert!(auto.hub.status(now_secs()).machine_faults.is_empty());

            fleet.set(name, online());
            assert!(!fleet.is_host_sleeping(name));
        }

        assert!(!fleet.record_poll_failure(
            name,
            Some(Cause::LoginRefused),
            true,
            None,
            Some(&auto)
        ));
        assert!(!fleet.is_host_sleeping(name));
        assert_eq!(auto.hub.status(now_secs()).machine_faults.len(), 1);
    }

    #[test]
    fn a_failed_wake_keeps_the_sleeping_host_unreachable() {
        let dir = tempfile::tempdir().unwrap();
        let (hub, _rx) = crate::dispatcher::Hub::new(
            gitoodo_core::orchestration::dispatch::hang::HangPolicy::from(
                &gitoodo_core::orchestration::config::DispatchConfig::default(),
            ),
            crate::dispatcher::Timing::PRODUCTION,
        );
        let auto = AutoUpdate {
            hub,
            state_dir: dir.path().to_owned(),
        };
        let fleet = Fleet::default();
        let name = "test-host";
        let cause = Some(Cause::NoAnswer);
        fleet.set(
            name,
            SatFacts {
                sleeping: true,
                ..SatFacts::default()
            },
        );
        assert!(fleet.request_wake(name));

        assert!(!fleet.record_poll_failure(name, cause, true, Some("did not wake"), Some(&auto)));
        assert!(!fleet.record_poll_failure(name, cause, true, None, Some(&auto)));
        assert!(!fleet.request_wake(name));
        let sleep = fleet.host_sleep()[name];
        assert!(!sleep.sleeping && !sleep.waking && sleep.wake_failed);
        assert_eq!(fleet.offline_cause(name), cause);
        let status = auto.hub.status(now_secs());
        assert_eq!(status.machine_faults.len(), 1);
        assert!(status.machine_faults[0].reason.contains("wake it up"));
    }

    #[tokio::test]
    async fn an_explicit_desktop_request_retries_after_a_failed_wake() {
        let fleet = Fleet::default();
        let name = "test-host";
        fleet.set(
            name,
            SatFacts {
                sleeping: true,
                ..SatFacts::default()
            },
        );
        let mut poll = fleet.host_poll(name);
        assert!(fleet.request_wake(name));
        poll.borrow_and_update();
        let cause = Some(Cause::NoAnswer);
        assert!(!fleet.record_poll_failure(name, cause, true, Some("did not wake"), None));
        assert!(!fleet.request_wake(name));

        let ready = fleet.wake_for_desktop(name);
        let mut ready = std::pin::pin!(ready);
        tokio::select! {
            result = &mut ready => panic!("desktop received the previous error: {result:?}"),
            result = poll.changed() => result.unwrap(),
            () = tokio::time::sleep(Duration::from_secs(2)) => panic!("no retry requested for the desktop"),
        }
        assert!(fleet.host_sleep()[name].waking);
        fleet.set(
            name,
            SatFacts {
                online: true,
                ..SatFacts::default()
            },
        );
        assert_eq!(ready.await, Ok(()));
        assert!(!fleet.host_sleep()[name].wake_failed);
    }

    #[tokio::test]
    async fn disabled_hosts_are_omitted_from_host_sleep_and_refused_by_wake_for_desktop() {
        use gitoodo_core::orchestration::config::HostConfig;
        let fleet = Fleet::default();
        let name = "test-host";
        fleet.set(
            name,
            SatFacts {
                sleeping: true,
                ..SatFacts::default()
            },
        );
        fleet.sync_hosts(&[HostConfig {
            name: name.into(),
            ssh: "me@test-host".into(),
            setup_pending: true,
            ..HostConfig::default()
        }]);
        assert!(!fleet.host_sleep().contains_key(name));
        assert!(fleet.wake_for_desktop(name).await.is_err());
    }

    /// The 2026-11-21 case (#1673): the sign-in handed on ran out before the renewed one came;
    /// each start there failed and used up an attempt. Now starts wait until the machine holds
    /// the renewed sign-in, but not for ever.
    /// #2269: an agent a worker machine refused to start stays off it for a while, longer
    /// after each refusal in a row; another sign-in there or a start ends the hold at once.
    #[test]
    fn a_refused_agent_stays_off_its_machine_for_a_while() {
        use gitoodo_core::agent::AgentKind;
        let mut refusals = AgentRefusals::default();
        let agy = AgentKind::Antigravity;
        refusals.refused("hpbox", agy, None, 1000);
        assert!(refusals.holds("hpbox", agy, None, 1000 + 9 * 60));
        assert!(!refusals.holds("hpbox", AgentKind::Codex, None, 1000));
        assert!(!refusals.holds("mini", agy, None, 1000));
        assert!(!refusals.holds("hpbox", agy, None, 1000 + 10 * 60));
        refusals.refused("hpbox", agy, None, 2000);
        assert!(refusals.holds("hpbox", agy, None, 2000 + 29 * 60));
        refusals.refused("hpbox", agy, None, 5000);
        refusals.refused("hpbox", agy, None, 5000);
        assert!(refusals.holds("hpbox", agy, None, 5000 + 59 * 60));
        assert!(!refusals.holds("hpbox", agy, None, 5000 + 60 * 60));
        // This computer's sign-in reached the machine: the next start may work.
        assert!(!refusals.holds("hpbox", agy, Some("stamp"), 5001));
        assert!(
            !refusals.holds("hpbox", agy, None, 5001),
            "the hold is gone"
        );
        let fleet = Fleet::default();
        fleet.refuse_agent("hpbox", agy, 1000);
        assert!(fleet.agent_refused("hpbox", agy, 1001));
        fleet.agent_started("hpbox", agy);
        assert!(!fleet.agent_refused("hpbox", agy, 1001));
    }

    #[test]
    fn starts_wait_for_the_renewed_sign_in_until_it_arrives() {
        use gitoodo_core::agent::AgentKind::{ClaudeCode, Codex};
        let mut wait = RenewalWait::default();
        let old = Some("6d57b2ca1c6f".to_owned());
        assert!(!wait.pending("mac", ClaudeCode, old.as_deref(), 0));
        assert!(wait.refused("mac", ClaudeCode, old.clone(), 0));
        assert!(wait.pending("mac", ClaudeCode, old.as_deref(), 60));
        assert!(!wait.pending("hpbox", ClaudeCode, old.as_deref(), 60));
        assert!(!wait.pending("mac", Codex, old.as_deref(), 60));
        // A refusal again before the renewed one came: still waits, from the first refusal on.
        assert!(wait.refused("mac", ClaudeCode, old.clone(), 300));
        assert!(!wait.pending("mac", ClaudeCode, old.as_deref(), RENEWAL_WAIT_SECS));
        // Waited too long for this sign-in: the next refusal is a fault.
        assert!(!wait.refused("mac", ClaudeCode, old.clone(), RENEWAL_WAIT_SECS));
        // The renewed sign-in arrived: no more waiting, and a later gap waits afresh.
        let mut wait = RenewalWait::default();
        assert!(wait.refused("mac", ClaudeCode, old.clone(), 0));
        assert!(!wait.pending("mac", ClaudeCode, Some("65c8bd11de0c"), 30));
        assert!(!wait.pending("mac", ClaudeCode, old.as_deref(), 31));
        let new = Some("65c8bd11de0c".to_owned());
        assert!(wait.refused("mac", ClaudeCode, new.clone(), 28_800));
        assert!(wait.pending("mac", ClaudeCode, new.as_deref(), 28_860));
    }

    #[test]
    fn a_machine_that_refuses_the_sign_in_is_asked_less_often_until_its_update() {
        let mut retry = LoginRetry::default();
        let start = std::time::Instant::now();
        let old: BuildSeen = (Some("older build".into()), true);
        assert!(retry.allows("hpbox", &old, start));
        let mut at = start;
        for (round, minutes) in [(1, 5), (2, 15), (3, 60), (4, 60)] {
            let (count, pause) = retry.refused("hpbox", old.clone(), at);
            assert_eq!((count, pause), (round, Duration::from_secs(minutes * 60)));
            assert!(
                !retry.allows("hpbox", &old, at + Duration::from_secs(POLL_SECS)),
                "not asked on the next poll"
            );
            assert!(!retry.allows("hpbox", &old, at + pause - Duration::from_secs(1)));
            assert!(
                retry.allows("other", &old, at),
                "other machines are not held back"
            );
            at += pause;
            assert!(
                retry.allows("hpbox", &old, at),
                "asked again after the pause"
            );
        }
        // Back on the new build: asked at once, and a later refusal starts the pauses over.
        let new: BuildSeen = (None, false);
        retry.refused("hpbox", old.clone(), at);
        assert!(retry.allows("hpbox", &new, at));
        assert_eq!(retry.refused("hpbox", new.clone(), at).0, 1);
        // Taken: no pause left.
        retry.taken("hpbox");
        assert!(retry.allows("hpbox", &new, at));
        assert_eq!(retry.refused("hpbox", new, at).0, 1);
    }
    use gitoodo_core::orchestration::config::HostConfig;
    use gitoodo_core::orchestration::dispatch::host::{
        Constraint, HostCandidate, Limits, WaitReason, place,
    };

    #[test]
    fn an_offline_machine_still_counts_for_its_stored_system() {
        let windows = HostConfig {
            name: "winpc".into(),
            ssh: "winpc".into(),
            platform: Some("windows".into()),
            ..HostConfig::default()
        };
        let facts = seed(&windows);
        assert!(!facts.online);
        assert_eq!(facts.os, "windows");
        let candidate = HostCandidate {
            id: "winpc".into(),
            online: facts.online,
            cores: 8,
            free_memory_mb: 8000,
            os: facts.os,
            ..HostCandidate::default()
        };
        let limits = Limits {
            cores_per_worker: 2,
            max_workers: 8,
            min_free_memory_mb: 1536,
        };
        let needs_windows = Constraint::from_labels(&["os:windows"]);
        assert_eq!(
            place(std::slice::from_ref(&candidate), &needs_windows, 0, &limits).err(),
            Some(WaitReason::Offline),
            "the Windows machine is offline, not missing"
        );
        let unknown = HostCandidate {
            os: seed(&HostConfig::default()).os,
            ..candidate
        };
        assert_eq!(
            place(&[unknown], &needs_windows, 0, &limits).err(),
            Some(WaitReason::NoPlatform),
            "without a stored system nothing is claimed"
        );
    }

    /// #970: a satellite whose disk runs low takes no new worker; an older one without a
    /// reading, or one whose disk is fine, does.
    #[test]
    fn each_watcher_passes_each_recheck_on_once() {
        use gitoodo_core::agent::AgentKind;
        let mut seen = [0, 0, 0];
        assert!(take_rechecks([0, 0, 0], &mut seen).is_empty());
        assert_eq!(
            take_rechecks([1, 0, 0], &mut seen),
            vec![AgentKind::ClaudeCode]
        );
        assert!(take_rechecks([1, 0, 0], &mut seen).is_empty(), "only once");
        assert_eq!(
            take_rechecks([2, 1, 1], &mut seen),
            vec![
                AgentKind::ClaudeCode,
                AgentKind::Codex,
                AgentKind::Antigravity
            ]
        );
    }

    /// Each satellite gets this dispatcher's main host id with its own workers; the workers of
    /// a machine no longer configured (renamed) go to every satellite, so none of them ends
    /// for a name change.
    #[test]
    fn claims_carry_the_main_host_and_follow_a_renamed_satellite() {
        let fleet = Fleet::default();
        assert_eq!(fleet.claims_on("sat"), None, "nothing before the takeover");
        fleet.set("sat", SatFacts::default());
        fleet.set("laptop", SatFacts::default());
        let mut claims = Claims::new();
        claims
            .entry("sat".into())
            .or_default()
            .insert("a/o/r#1".into());
        claims
            .entry("laptop".into())
            .or_default()
            .insert("a/o/r#2".into());
        claims
            .entry("old-name".into())
            .or_default()
            .insert("a/o/r#3".into());
        fleet.set_claims("studio-1a2b3c4d".into(), claims);
        assert_eq!(
            fleet.claims_on("sat"),
            Some((
                "studio-1a2b3c4d".into(),
                vec!["a/o/r#1".into(), "a/o/r#3".into()]
            ))
        );
        assert_eq!(
            fleet.claims_on("laptop").map(|(_, issues)| issues),
            Some(vec!["a/o/r#2".into(), "a/o/r#3".into()])
        );
    }

    #[test]
    fn a_satellite_with_a_low_disk_takes_no_new_worker() {
        use gitoodo_core::hygiene::disk::{Level, Report};
        let with = |level| SatFacts {
            disk: Some(Report {
                level,
                ..Report::default()
            }),
            ..SatFacts::default()
        };
        assert!(!SatFacts::default().disk_low());
        assert!(!with(Level::Ok).disk_low());
        assert!(with(Level::Low).disk_low());
        assert!(with(Level::Critical).disk_low());
    }

    /// #1259: a machine gets this computer's sign-in only for an agent signed out there (or one
    /// it uses, or after a refused start), never twice the same, Gemini CLI's too (#1408); a
    /// machine the user took it back from gets a revoke. Nothing secret shows in the order's Debug.
    #[test]
    fn a_machine_gets_the_sign_in_it_needs_and_loses_it_when_taken_back() {
        use gitoodo_core::agent::AgentKind;
        use gitoodo_core::agent::login_transfer::{Grant, Held, Secret};
        use gitoodo_core::dispatcher_rpc::Request;
        use gitoodo_core::orchestration::dispatch::usage::Problem;
        let signed_out = |agent: AgentKind| {
            serde_json::from_value(serde_json::json!({
                "agent": agent, "ready": false, "blocked": false, "locked_until": null,
                "usage": {"five_hour": null, "seven_day": null, "models": {}, "updated_at": null,
                          "stale": true, "source": null, "problem": Problem::NotSignedIn},
            }))
            .unwrap()
        };
        let codex = Grant::new(AgentKind::Codex, Secret::new("fleet-test-secret-c"), None);
        let gemini = Grant::new(AgentKind::Gemini, Secret::new("fleet-test-secret-g"), None);
        let claude = Grant::new(
            AgentKind::ClaudeCode,
            Secret::new("fleet-test-secret-a"),
            None,
        );
        let mut offer = LoginOffer {
            grants: vec![codex.clone(), gemini.clone(), claude.clone()],
            off: BTreeMap::new(),
            withdraw: Vec::new(),
        };
        let mut facts = SatFacts {
            providers: vec![signed_out(AgentKind::Codex), signed_out(AgentKind::Gemini)],
            ..SatFacts::default()
        };
        let Some(order @ Request::Logins { .. }) = login_order(&offer, "sat", &facts, None) else {
            panic!("a signed-out Codex gets the sign-in");
        };
        assert!(!format!("{order:?}").contains("fleet-test-secret"));
        let Request::Logins { grants, revoke } = order else {
            unreachable!()
        };
        assert_eq!(
            grants.iter().map(|g| g.agent).collect::<Vec<_>>(),
            vec![AgentKind::Codex, AgentKind::Gemini]
        );
        assert!(revoke.is_empty());
        facts.logins = vec![
            Held {
                agent: AgentKind::Codex,
                stamp: codex.stamp.clone(),
                used: true,
            },
            Held {
                agent: AgentKind::Gemini,
                stamp: gemini.stamp.clone(),
                used: true,
            },
        ];
        assert!(
            login_order(&offer, "sat", &facts, None).is_none(),
            "held already"
        );
        let Some(Request::Logins { grants, .. }) =
            login_order(&offer, "sat", &facts, Some(AgentKind::ClaudeCode))
        else {
            panic!("a refused start sends Claude Code's");
        };
        assert_eq!(grants[0].agent, AgentKind::ClaudeCode);
        offer.off.insert("sat".into(), vec![AgentKind::Codex]);
        let Some(Request::Logins { grants, revoke }) = login_order(&offer, "sat", &facts, None)
        else {
            panic!("taken back");
        };
        assert!(grants.is_empty());
        assert_eq!(revoke, vec![AgentKind::Codex]);
        assert!(login_order(&offer, "other", &SatFacts::default(), None).is_none());
    }

    /// #1274: a machine signed in with another account than this computer's gets this
    /// computer's sign-in, one on the same account does not; a sign-in this computer can no
    /// longer hand on is taken back everywhere. Only fingerprints are compared.
    #[test]
    fn a_machine_on_another_account_follows_and_a_withdrawn_sign_in_goes() {
        use gitoodo_core::agent::AgentKind;
        use gitoodo_core::agent::login_transfer::{Grant, Held, Secret};
        use gitoodo_core::dispatcher_rpc::Request;
        let signed_in = |agent: AgentKind, login: &str| {
            serde_json::from_value(serde_json::json!({
                "agent": agent, "ready": true, "blocked": false, "locked_until": null,
                "usage": {"five_hour": null, "seven_day": null, "models": {}, "updated_at": null,
                          "stale": true, "source": null, "problem": null},
                "login": login,
            }))
            .unwrap()
        };
        let claude = Grant::new(
            AgentKind::ClaudeCode,
            Secret::new("fleet-test-secret-a"),
            Some("aaaaaaaaaaaa".into()),
        );
        let mut offer = LoginOffer {
            grants: vec![claude.clone()],
            off: BTreeMap::new(),
            withdraw: Vec::new(),
        };
        let same = SatFacts {
            providers: vec![signed_in(AgentKind::ClaudeCode, "aaaaaaaaaaaa")],
            ..SatFacts::default()
        };
        assert!(
            login_order(&offer, "sat", &same, None).is_none(),
            "same account: its own sign-in serves"
        );
        let mut other = SatFacts {
            providers: vec![signed_in(AgentKind::ClaudeCode, "bbbbbbbbbbbb")],
            ..SatFacts::default()
        };
        let Some(Request::Logins { grants, revoke }) = login_order(&offer, "sat", &other, None)
        else {
            panic!("another account follows this computer's");
        };
        assert_eq!(grants.len(), 1);
        assert!(revoke.is_empty());
        other.logins = vec![Held {
            agent: AgentKind::ClaudeCode,
            stamp: claude.stamp.clone(),
            used: true,
        }];
        assert!(
            login_order(&offer, "sat", &other, None).is_none(),
            "held already"
        );
        // Claude Code renewed its access token here: the machine using it gets the new one.
        let renewed = Grant::new(
            AgentKind::ClaudeCode,
            Secret::new("renewed-access-token"),
            claude.fingerprint.clone(),
        );
        let mut fresh = offer.clone();
        fresh.grants = vec![renewed.clone()];
        let Some(Request::Logins { grants, .. }) = login_order(&fresh, "sat", &other, None) else {
            panic!("the renewed token goes to the machine using the old one");
        };
        assert_eq!(grants[0].stamp, renewed.stamp);
        // This computer signed out: the old one goes.
        offer.grants.clear();
        offer.withdraw = vec![AgentKind::ClaudeCode];
        let Some(Request::Logins { grants, revoke }) = login_order(&offer, "sat", &other, None)
        else {
            panic!("withdrawn");
        };
        assert!(grants.is_empty());
        assert_eq!(revoke, vec![AgentKind::ClaudeCode]);
    }

    /// #2425: `Fleet` wakes `watch_asks` on an offline → online transition (not on repeated online
    /// polls) and tracks disabled hosts (`setup_pending` or removed from `config.hosts`).
    #[tokio::test]
    async fn host_wake_fires_on_online_transition_and_disabled_changes() {
        let fleet = Fleet::default();
        let mut wake = fleet.host_wake("macbook-setup");

        // Offline seed does not wake.
        fleet.set("macbook-setup", SatFacts::default());
        assert!(!fleet.is_host_online("macbook-setup"));
        assert!(!wake.has_changed().unwrap());

        // Offline -> online fires wake once.
        let online = SatFacts {
            online: true,
            ..SatFacts::default()
        };
        fleet.set("macbook-setup", online.clone());
        assert!(fleet.is_host_online("macbook-setup"));
        assert!(wake.has_changed().unwrap());
        let _ = wake.borrow_and_update();

        // Already online -> repeated online poll does NOT wake again.
        fleet.set("macbook-setup", online.clone());
        assert!(!wake.has_changed().unwrap());

        // Offline -> online again wakes once more.
        fleet.record_poll_failure("macbook-setup", None, false, None, None);
        assert!(!fleet.is_host_online("macbook-setup"));
        assert!(!wake.has_changed().unwrap());
        fleet.set("macbook-setup", online);
        assert!(wake.has_changed().unwrap());
        let _ = wake.borrow_and_update();

        // setup_pending disables the host and wakes; clearing it re-enables and wakes.
        let pending = HostConfig {
            name: "macbook-setup".into(),
            ssh: "macbook-setup".into(),
            setup_pending: true,
            ..HostConfig::default()
        };
        fleet.sync_hosts(std::slice::from_ref(&pending));
        assert!(fleet.is_host_disabled("macbook-setup"));
        assert!(wake.has_changed().unwrap());
        let _ = wake.borrow_and_update();

        // Unchanged sync does not wake spuriously.
        fleet.sync_hosts(std::slice::from_ref(&pending));
        assert!(!wake.has_changed().unwrap());

        let active = HostConfig {
            setup_pending: false,
            ..pending
        };
        fleet.sync_hosts(&[active]);
        assert!(!fleet.is_host_disabled("macbook-setup"));
        assert!(wake.has_changed().unwrap());
    }

    /// #2548: a reread configuration starts the new machines, stops the removed ones and
    /// restarts the ones whose connection changed; an unchanged one is left alone.
    #[test]
    fn the_watcher_plan_follows_the_configuration() {
        let watched: BTreeMap<String, Link> = [
            ("same".to_owned(), Link::key("same")),
            ("moved".to_owned(), Link::key("old-host")),
            ("gone".to_owned(), Link::key("gone")),
        ]
        .into();
        let mut ported = Link::key("same-port");
        let mut configured = vec![
            ("same".to_owned(), Link::key("same")),
            ("moved".to_owned(), Link::key("new-host")),
            ("new".to_owned(), Link::key("new")),
        ];
        assert_eq!(
            plan_watchers(&watched, &configured),
            WatchPlan {
                start: vec!["new".into()],
                stop: vec!["gone".into()],
                restart: vec!["moved".into()],
            }
        );
        assert_eq!(
            plan_watchers(&watched, &configured[..1]).restart,
            Vec::<String>::new(),
            "an unchanged machine is not restarted"
        );
        // Port, password sign-in and shell count as a changed connection too.
        let mut before: BTreeMap<String, Link> = BTreeMap::new();
        before.insert("p".into(), ported.clone());
        ported.port = Some(2222);
        configured = vec![("p".into(), ported)];
        assert_eq!(
            plan_watchers(&before, &configured).restart,
            vec!["p".to_owned()]
        );
        let host = HostConfig {
            name: "p".into(),
            ssh: "p".into(),
            ..HostConfig::default()
        };
        before.insert("p".into(), host.link());
        let password = HostConfig {
            password: true,
            ..host.clone()
        };
        let windows = HostConfig {
            shell: gitoodo_core::remote_machine::RemoteShell::PowerShell,
            ..host.clone()
        };
        for changed in [password, windows] {
            assert_eq!(
                plan_watchers(&before, &[("p".into(), changed.link())]).restart,
                vec!["p".to_owned()]
            );
        }
        assert_eq!(
            plan_watchers(&before, &[("p".into(), host.link())]),
            WatchPlan::default()
        );
    }

    /// #2548: a machine added to `orchestration.json` while the dispatcher runs is watched
    /// (and shows up in the status) without a restart, a removed one is no longer watched and
    /// its facts are gone, and an unchanged one keeps its very watchers.
    #[tokio::test]
    async fn a_reread_configuration_starts_and_stops_watchers_without_a_restart() {
        let host = |name: &str, ssh: &str| HostConfig {
            name: name.into(),
            ssh: ssh.into(),
            ..HostConfig::default()
        };
        let fleet = Fleet::default();
        fleet.sync_hosts(&[host("before", "before")]);
        assert!(
            fleet.watched_for_test().is_empty(),
            "nothing before the start"
        );
        fleet.watch_all(
            &[
                host("stay", "stay"),
                host("gone", "gone"),
                host("moved", "a"),
            ],
            None,
        );
        let first = fleet.watched_for_test();
        assert_eq!(first.len(), 3);

        fleet.sync_hosts(&[host("stay", "stay"), host("moved", "b"), host("new", "new")]);
        let next = fleet.watched_for_test();
        assert_eq!(
            next.keys().map(String::as_str).collect::<Vec<_>>(),
            ["moved", "new", "stay"]
        );
        assert_eq!(
            next["stay"], first["stay"],
            "an unchanged machine keeps its watchers"
        );
        assert_ne!(
            next["moved"], first["moved"],
            "a changed one is watched anew"
        );
        let facts = fleet.snapshot();
        assert!(
            facts.contains_key("new"),
            "the new machine is in the status"
        );
        assert!(
            !facts.contains_key("gone"),
            "the removed machine's facts are gone"
        );
        assert_eq!(facts["moved"].link.target, "b");
        assert!(!fleet.is_host_disabled("gone"));
    }

    /// #2541: a machine back from sleep or on a new network is polled at once, and offline
    /// machines are looked at more often than online ones.
    #[test]
    fn a_rejoin_polls_at_once_and_offline_machines_more_often() {
        assert!(poll_interval(false) < poll_interval(true));
        assert_eq!(poll_interval(true), Duration::from_secs(POLL_SECS));
        let gone = Fleet::default();
        assert_eq!(gone.poll_wait("old-box", 1), poll_interval(false));
        // One that stays away for long is polled at the regular interval again.
        assert_eq!(
            gone.poll_wait("old-box", OFFLINE_FAST_POLLS - 1),
            poll_interval(false)
        );
        assert_eq!(
            gone.poll_wait("old-box", OFFLINE_FAST_POLLS),
            poll_interval(true)
        );
        // A disabled machine that does not answer is not polled more often.
        gone.sync_hosts(&[HostConfig {
            name: "old-box".into(),
            setup_pending: true,
            ..HostConfig::default()
        }]);
        assert_eq!(gone.poll_wait("old-box", 1), poll_interval(true));

        let fleet = Fleet::default();
        let mut poll = fleet.host_poll("hpbox");
        let other = fleet.host_poll("macstudio");
        assert!(!poll.has_changed().unwrap());
        fleet.poll_now("hpbox");
        assert!(poll.has_changed().unwrap());
        assert!(!other.has_changed().unwrap(), "only the machine that woke");
        let _ = poll.borrow_and_update();

        // This computer woke: every watched machine is polled and leaves its backoff.
        for name in ["hpbox", "macstudio"] {
            fleet.watchers.lock().unwrap().hosts.insert(
                name.to_owned(),
                HostWatch {
                    link: HostConfig::default().link(),
                    is_test: false,
                    tasks: Vec::new(),
                },
            );
        }
        let mut wake = fleet.host_wake("macstudio");
        fleet.rejoin_all();
        assert!(poll.has_changed().unwrap());
        assert!(other.has_changed().unwrap());
        assert!(wake.has_changed().unwrap());
        let _ = wake.borrow_and_update();
    }
}
