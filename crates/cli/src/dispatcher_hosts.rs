//! Which worker machines take a worker: the usage hold of an agent on a worker machine, and why
//! a machine with free slots takes none while work is ready (`dispatch.host_rejected`, shown by
//! `gitoodo diagnose`).

use super::{Dispatcher, LOCAL, custom_worker_program, now_secs};
use crate::run_trace::now_ms;
use gitoodo_core::agent::AgentKind;
use gitoodo_core::logging::run::rfc3339_ms;
use gitoodo_core::orchestration::config::Config;
use gitoodo_core::orchestration::dispatch::host::{Constraint, Limits, WaitReason, unmet};
use gitoodo_core::orchestration::dispatch::pool::{LimitWindow, ProviderUsage, UsageWait};
use gitoodo_core::orchestration::dispatch::usage::MAX_SAVED_LOCK_SECS;
use std::collections::BTreeMap;
use std::sync::PoisonError;

/// Log event of a machine with free slots that takes no worker while work is ready.
pub(super) const HOST_REJECTED: &str = "dispatch.host_rejected";
/// Log event of the end of such a rejection: the machine takes work again, or none is ready.
pub(super) const HOST_REJECTED_END: &str = "dispatch.host_rejected_end";

/// Why a machine with free slots takes no worker: the furthest reason over the agents that may
/// start there, and per agent what holds it back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Rejection {
    pub reason: WaitReason,
    pub detail: String,
}

/// The rejections as last logged, per machine name, with since when (unix milliseconds).
#[derive(Debug, Default)]
pub(super) struct Rejections {
    current: BTreeMap<String, (Rejection, i64)>,
}

impl Rejections {
    /// Logs each machine whose rejection began or changed (`dispatch.host_rejected`) and each
    /// one that ended (`dispatch.host_rejected_end`); an unchanged one is not logged again.
    pub(super) fn note(&mut self, now_ms: i64, now: BTreeMap<String, Rejection>) {
        let ended: Vec<String> = self
            .current
            .keys()
            .filter(|host| !now.contains_key(*host))
            .cloned()
            .collect();
        for host in ended {
            if let Some((was, since)) = self.current.remove(&host) {
                let waited_ms = now_ms.saturating_sub(since);
                tracing::info!(
                    event = HOST_REJECTED_END,
                    component = "dispatch",
                    host = %host,
                    waited_for = was.reason.as_str(),
                    waited_ms,
                    "{host} takes work again after {waited_ms} ms: {}",
                    was.reason.as_str()
                );
            }
        }
        for (host, rejection) in now {
            let previous = self.current.get(&host).map(|(r, _)| r.reason);
            if self
                .current
                .get(&host)
                .is_some_and(|(r, _)| *r == rejection)
            {
                continue;
            }
            tracing::info!(
                event = HOST_REJECTED,
                component = "dispatch",
                host = %host,
                reason = rejection.reason.as_str(),
                detail = %rejection.detail,
                previous = previous.map(WaitReason::as_str),
                since = %rfc3339_ms(now_ms),
                "{host} has free slots but takes no worker: {}",
                rejection.reason.as_str()
            );
            self.current.insert(host, (rejection, now_ms));
        }
    }
}

/// The agent's name in log lines (as in the status the app reads).
const fn agent_name(agent: AgentKind) -> &'static str {
    agent.id()
}

/// A usage hold in words, for the log.
fn usage_words(wait: &UsageWait) -> String {
    match wait {
        UsageWait::NotReady => "not installed or not signed in there".to_owned(),
        UsageWait::Checking => "usage unknown: no current report from this machine".to_owned(),
        UsageWait::Budget { until } => format!(
            "at its monthly API-key budget until {}",
            rfc3339_ms(until.saturating_mul(1000))
        ),
        UsageWait::Limit { window, until } => {
            let window = match window {
                Some(LimitWindow::FiveHour) => "5-hour ",
                Some(LimitWindow::Week) => "weekly ",
                None => "",
            };
            let until = until
                .map(|t| format!(" until {}", rfc3339_ms(t.saturating_mul(1000))))
                .unwrap_or_default();
            format!("at its {window}limit{until}")
        }
    }
}

/// Whether the reset of the limit notice on `screen` was read in this computer's time, not the
/// worker machine's: it names no zone (read at two zones twelve hours apart, it differs) and
/// the machine reported none it knows (`facts`, an older satellite, #1539).
fn main_host_time(
    facts: &crate::fleet::SatFacts,
    agent: AgentKind,
    screen: &str,
    now: i64,
) -> bool {
    if facts.knows_zone() {
        return false;
    }
    let at = |hours: i8| {
        let zone = jiff::tz::TimeZone::fixed(jiff::tz::Offset::constant(hours));
        gitoodo_core::agent::limit_notice::find(agent, screen, now, &zone).and_then(|n| n.until)
    };
    at(0) != at(12)
}

impl Dispatcher {
    /// With every awake slot occupied or reserved, look for work a sleeping host could take.
    /// This pass only requests wakes. Fresh poll results feed the next round's start budget.
    pub(super) fn wake_waiting_issues(
        &self,
        config: &Config,
        model: &gitoodo_core::orchestration::read_model::ReadModel,
        limits: &Limits,
        agents: (AgentKind, bool),
        reserved: u32,
        (demands, places): (&[super::fair::Demand], &[(String, String)]),
    ) {
        if !self.fleet.has_sleeping_hosts()
            || self.global_count().saturating_add(reserved) >= limits.max_workers
        {
            return;
        }
        for (demand, (account, repo)) in demands.iter().zip(places) {
            if demand.ready > 0 {
                self.pick_ready(config, model, limits, agents, (account, repo), true);
            }
        }
    }

    /// Requests a matching sleeping host when no awake slot is available for this issue.
    pub(super) fn wake_for_issue(
        &self,
        config: &Config,
        limits: &Limits,
        agents: (AgentKind, bool),
        constraint: &Constraint,
    ) -> bool {
        if !self.fleet.has_sleeping_hosts() {
            return false;
        }
        let Ok((_, host, _)) = self.placement_host(config, limits, agents, constraint, true) else {
            return false;
        };
        self.fleet.request_wake(&host);
        // Keep looking for other ready issues while this machine wakes.
        true
    }

    /// The agents installed but signed out on each machine, on the agent's own word (this
    /// machine: `Hub::login_expired`; a worker machine: its usage report), for the settings.
    /// An agent started through a custom worker program needs no login and is left out; an
    /// unreachable worker machine reports nothing.
    pub(super) fn signed_out_hosts(&self) -> BTreeMap<String, Vec<AgentKind>> {
        let config = self.last_good_config().unwrap_or_default();
        let wanted = |agent: AgentKind| !custom_worker_program(&config, agent);
        let mut out = BTreeMap::new();
        let here: Vec<AgentKind> = AgentKind::ALL
            .into_iter()
            .filter(|a| wanted(*a) && self.hub.login_expired(*a))
            .collect();
        if !here.is_empty() {
            out.insert(LOCAL.to_owned(), here);
        }
        // A test machine runs no worker: its agents' sign-ins are none of Gitoodo's business.
        for (name, facts) in self
            .fleet
            .snapshot()
            .into_iter()
            .filter(|(name, _)| !config.is_test_machine(name))
        {
            let there: Vec<AgentKind> = facts
                .providers
                .iter()
                .filter(|p| facts.online && wanted(p.agent) && super::login_expired(p))
                .map(|p| p.agent)
                .collect();
            if !there.is_empty() {
                out.insert(name, there);
            }
        }
        out
    }

    /// What holds `agent` back on the satellite `host` for its usage: the hold of its report
    /// (limit, not ready, unknown usage in strict mode). Unknown usage there is not a reason to
    /// wait forever:
    /// - The figures of the same login on another machine (this one or another satellite) stand
    ///   in when they are current: limits belong to the login, not to the machine.
    /// - Otherwise it holds the machine back only while a worker of that agent started there in
    ///   the last [`PROBE_SECS`] (other than `exclude`, the worker being restarted): an idle
    ///   worker machine often cannot read its usage at all (the agent's access token there
    ///   expired, its credential store is closed to a session without a desktop), and only a run
    ///   of the agent there renews it. One worker finds out; a real limit stops it like any
    ///   other. A worker that brought no figures in that time (stuck at a prompt, signed out)
    ///   holds nothing back any more, so the machine never waits for a report that never comes.
    pub(super) fn satellite_usage_wait(
        &self,
        config: &Config,
        host: &str,
        facts: &crate::fleet::SatFacts,
        agent: AgentKind,
        strict: bool,
        exclude: Option<&str>,
    ) -> Option<UsageWait> {
        let provider = facts.providers.iter().find(|p| p.agent == agent)?;
        // The month's spend is shared by every machine on the same API key (#2373).
        if let Some(until) = self.hub.budget_held(agent, Some(host)) {
            return Some(UsageWait::Budget { until });
        }
        let now = now_secs();
        let threshold = config.dispatch.usage_threshold_percent;
        let wait = provider.wait_at(now, threshold, strict);
        if let Some(until) = self.seen_limit(host, provider, now) {
            return Some(UsageWait::Limit {
                window: None,
                until: Some(until),
            });
        }
        if let Some(held) = self.remembered_limit(host, provider, wait, now, threshold) {
            return Some(held);
        }
        if matches!(wait, Some(UsageWait::Limit { .. } | UsageWait::NotReady)) {
            return wait;
        }
        // Right after the start, a machine that works with another account waits for this
        // computer's sign-in instead of starting a worker with its own (`sign_in_pending`).
        if self.sign_in_pending_on(config, host, agent, provider.login.as_deref()) {
            tracing::debug!(event = "dispatch.sign_in_pending", host = %host, agent = agent.program(), "the worker machine waits for this computer's sign-in");
            return Some(UsageWait::Checking);
        }
        // The sign-in it holds from this computer ran out before the renewed one came
        // (#1673): no start there until it has the renewed one.
        if self.fleet.renewal_pending(host, agent, now) {
            tracing::debug!(event = "dispatch.sign_in_renewing", host = %host, agent = agent.program(), "the worker machine waits for this computer's renewed sign-in");
            return Some(UsageWait::Checking);
        }
        if wait != Some(UsageWait::Checking) {
            // Not strict: unknown usage there starts, but a limit the same login is known to
            // be at elsewhere still holds (limits belong to the login, not to the machine).
            if wait.is_none()
                && provider.wait_at(now, threshold, true) == Some(UsageWait::Checking)
                && let Some(Some(limit @ UsageWait::Limit { .. })) =
                    self.same_login_wait(host, provider, now, threshold)
            {
                return Some(limit);
            }
            return wait;
        }
        if let Some(known) = self.same_login_wait(host, provider, now, threshold) {
            return known;
        }
        if !self.agent_probing_on(host, agent, exclude, now) {
            return None;
        }
        wait
    }

    /// Locks the login of `agent` on `host` until `until` (an hour when the notice named no
    /// reset, never past [`MAX_SAVED_LOCK_SECS`]): the watchdog found the agent's usage limit
    /// notice on the screen of a run it ended there. The login's limit holds on every machine
    /// with it, this one's own tracker included when it is this computer's login.
    pub(super) fn note_seen_limit(
        &self,
        host: &str,
        agent: AgentKind,
        until: Option<i64>,
        now: i64,
    ) -> i64 {
        let login = if host == LOCAL {
            local_login(agent)
        } else {
            self.fleet
                .snapshot()
                .get(host)
                .and_then(|f| f.providers.iter().find(|p| p.agent == agent))
                .and_then(|p| p.login.clone())
        };
        let until = until
            .unwrap_or(now.saturating_add(UNNAMED_RESET_SECS))
            .min(now.saturating_add(MAX_SAVED_LOCK_SECS));
        if login.is_some() && login == local_login(agent) {
            self.hub.tracker_for(agent).limit_seen(Some(until), now);
        }
        let key = (
            login.unwrap_or_else(|| format!("host:{host}")),
            agent.program(),
        );
        let mut seen = self
            .remote_limits
            .seen
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let end = seen.entry(key).or_insert(until);
        *end = (*end).max(until);
        *end
    }

    /// The reset of the usage limit notice on the screen of `meta`'s run on `host`, read
    /// before the watchdog ends it as hung (`poll_remote`); the login is locked until then
    /// ([`Self::note_seen_limit`]). `None`: no notice there (or the screen could not be read),
    /// it hung. The flag: the reset named no zone and the machine reported none (an older
    /// satellite), so it was read in this computer's time ([`main_host_time`]).
    pub(super) async fn remote_limit_notice(
        &self,
        host: &str,
        link: &gitoodo_core::orchestration::dispatch::satellite::Link,
        meta: &super::Meta,
    ) -> Option<(Option<i64>, bool)> {
        let screen = remote_screen(link, &meta.key).await?;
        let now = now_secs();
        // A reset without a zone is the worker machine's time, not this computer's.
        let facts = self.fleet.snapshot().get(host).cloned().unwrap_or_default();
        let zone = facts.time_zone();
        let notice = gitoodo_core::agent::limit_notice::find(meta.agent, &screen, now, &zone)?;
        let host_time = main_host_time(&facts, meta.agent, &screen, now);
        let until = self.note_seen_limit(host, meta.agent, notice.until, now);
        tracing::info!(event = "dispatch.hung_at_limit", issue = %meta.key, host = %host, agent = ?meta.agent, reset = until, zone = facts.zone.as_deref().unwrap_or("unreported"), host_time, "silent at its usage limit there: limited, not hung");
        Some((Some(until), host_time))
    }

    /// The end of a limit the watchdog read for `provider`'s login ([`Self::note_seen_limit`]),
    /// while it lasts.
    fn seen_limit(&self, host: &str, provider: &ProviderUsage, now: i64) -> Option<i64> {
        let key = (
            provider
                .login
                .clone()
                .unwrap_or_else(|| format!("host:{host}")),
            provider.agent.program(),
        );
        let mut seen = self
            .remote_limits
            .seen
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        match seen.get(&key) {
            Some(until) if *until > now => Some(*until),
            Some(_) => {
                seen.remove(&key);
                None
            }
            None => None,
        }
    }

    /// The limit `host` last reported for `provider`'s agent while its report no longer knows
    /// its usage: kept until its end for the same login, so a machine that lost its figures (a
    /// restart, a query that failed) does not take a worker into the limit it was at. A report
    /// with current figures, or a limit it reports itself, replaces it.
    fn remembered_limit(
        &self,
        host: &str,
        provider: &ProviderUsage,
        wait: Option<UsageWait>,
        now: i64,
        threshold: u8,
    ) -> Option<UsageWait> {
        let mut known = self
            .remote_limits
            .reported
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let key = (host.to_owned(), provider.agent.program());
        if let Some(UsageWait::Limit {
            until: Some(until), ..
        }) = wait
            && (provider.locked_until.is_some_and(|t| t > now) || provider.blocked)
        {
            known.insert(key, (until, provider.login.clone()));
            return None;
        }
        let unknown = provider.wait_at(now, threshold, true) == Some(UsageWait::Checking);
        match known.get(&key) {
            Some((until, login)) if unknown && *until > now && *login == provider.login => {
                Some(UsageWait::Limit {
                    window: None,
                    until: Some(*until),
                })
            }
            Some(_) => {
                known.remove(&key);
                None
            }
            None => None,
        }
    }

    /// Whether `provider` on `host` has no current usage report of its own, yet the login it uses
    /// is already known dead (#2434): either it is running on this computer's transferred login
    /// while this computer's login expired, or its account fingerprint matches this computer's (or
    /// another online worker machine's) expired login. A machine with its own current figures is
    /// unaffected (its own token works).
    pub(super) fn same_login_expired(
        &self,
        host: &str,
        facts: &crate::fleet::SatFacts,
        provider: &ProviderUsage,
        now: i64,
        threshold: u8,
    ) -> bool {
        let unknown = provider.wait_at(now, threshold, true) == Some(UsageWait::Checking);
        let using_main = facts
            .logins
            .iter()
            .any(|h| h.agent == provider.agent && h.used);
        if using_main
            && self.hub.login_expired(provider.agent)
            && (unknown
                || provider.usage.problem
                    == Some(gitoodo_core::orchestration::dispatch::usage::Problem::Unsupported))
        {
            return true;
        }
        if !unknown {
            return false;
        }
        let Some(login) = provider.login.as_deref() else {
            return false;
        };
        if self.hub.login_expired(provider.agent)
            && (local_login(provider.agent).as_deref() == Some(login)
                || self.hub.follow().main(provider.agent) == Some(login))
        {
            return true;
        }
        self.fleet
            .snapshot()
            .iter()
            .filter(|(name, other)| name.as_str() != host && other.online)
            .flat_map(|(_, other)| other.providers.iter())
            .any(|p| {
                p.agent == provider.agent
                    && p.login.as_deref() == Some(login)
                    && super::login_expired(p)
            })
    }

    /// The hold of the current figures of `provider`'s login on another machine: this host
    /// when its own login is the same, else another reachable satellite. `None` when no other
    /// machine with that login has current figures.
    fn same_login_wait(
        &self,
        host: &str,
        provider: &ProviderUsage,
        now: i64,
        threshold: u8,
    ) -> Option<Option<UsageWait>> {
        let login = provider.login.as_deref()?;
        let known = |other: &ProviderUsage| {
            let wait = other.wait_at(now, threshold, true);
            (!matches!(wait, Some(UsageWait::Checking | UsageWait::NotReady))).then_some(wait)
        };
        if local_login(provider.agent).as_deref() == Some(login)
            && let Some(wait) = known(&self.hub.provider(provider.agent, now))
        {
            return Some(wait);
        }
        self.fleet
            .snapshot()
            .iter()
            .filter(|(name, facts)| name.as_str() != host && facts.online)
            .flat_map(|(_, facts)| facts.providers.iter())
            .filter(|p| p.agent == provider.agent && p.login.as_deref() == Some(login))
            .find_map(known)
    }

    /// Whether a worker of `agent` (other than `exclude`) this dispatcher runs on the satellite
    /// `host` started there less than [`PROBE_SECS`] ago, so its usage report may still come.
    fn agent_probing_on(
        &self,
        host: &str,
        agent: AgentKind,
        exclude: Option<&str>,
        now: i64,
    ) -> bool {
        probing(
            self.remote_map().iter().map(|(key, run)| Probe {
                key,
                host: &run.host,
                agent: run.meta.agent,
                running: !run.exited,
                started_at: run.started_at,
            }),
            host,
            agent,
            exclude,
            now,
        )
    }

    /// Logs each machine that has free slots but takes no worker while `ready` work waits, with
    /// the reason per agent that may start there, once per change (`dispatch.host_rejected`);
    /// a machine that is full, or no ready work, ends it. Built like the placement
    /// ([`Self::next_host`]): the agents of the worker distribution, else the default agent.
    pub(super) fn note_host_rejections(
        &self,
        config: &Config,
        limits: &Limits,
        agents: (AgentKind, bool),
        ready: bool,
    ) {
        let (default_agent, agent_missing) = agents;
        let mut now = BTreeMap::new();
        if ready && self.global_count() < limits.max_workers {
            let chosen: Vec<(AgentKind, bool, bool)> = match config.dispatch.worker_pool {
                Some(pool) => {
                    let weights = pool.weights().unwrap_or_default();
                    AgentKind::ALL
                        .iter()
                        .zip(weights)
                        .filter(|(_, weight)| *weight > 0)
                        .map(|(agent, _)| (*agent, pool.pause_unknown_usage, false))
                        .collect()
                }
                None => vec![(
                    default_agent,
                    default_agent == AgentKind::Codex,
                    agent_missing,
                )],
            };
            let redistribute = config
                .dispatch
                .worker_pool
                .is_some_and(|pool| pool.redistribute);
            let fleet = self.fleet.snapshot();
            // Per machine: the reason of each agent, `None` when one may start there.
            let mut per_host: BTreeMap<String, Vec<String>> = BTreeMap::new();
            let mut furthest: BTreeMap<String, Option<WaitReason>> = BTreeMap::new();
            for (agent, strict, missing) in chosen {
                for host in self.candidates(config, agent, strict, missing) {
                    let full = host.running >= host.capacity(limits);
                    let reason = unmet(&host, limits);
                    let next = if full { None } else { reason };
                    furthest
                        .entry(host.id.clone())
                        .and_modify(|entry| {
                            *entry = match (next, *entry) {
                                // One agent may start there, or the machine is full: no rejection.
                                (None, _) | (_, None) => None,
                                (Some(r), Some(e))
                                    if redistribute && r.needs_user() != e.needs_user() =>
                                {
                                    Some(if r.needs_user() { e } else { r })
                                }
                                (Some(r), Some(e)) => Some(r.max(e)),
                            };
                        })
                        .or_insert(next);
                    let Some(reason) = reason else {
                        continue;
                    };
                    let why = if host.id == LOCAL {
                        self.hub
                            .budget_held(agent, None)
                            .map(|until| UsageWait::Budget { until })
                            .or_else(|| {
                                self.hub.provider(agent, now_secs()).wait_at(
                                    now_secs(),
                                    config.dispatch.usage_threshold_percent,
                                    strict,
                                )
                            })
                    } else {
                        fleet.get(&host.id).and_then(|facts| {
                            self.satellite_usage_wait(config, &host.id, facts, agent, strict, None)
                        })
                    };
                    let words = match reason {
                        WaitReason::TestMachine => "test machine: runs no AI workers".to_owned(),
                        WaitReason::AgentMissing
                            if host.id != LOCAL && !config.host_allows_agent(&host.id, agent) =>
                        {
                            "switched off for this machine".to_owned()
                        }
                        WaitReason::AgentMissing
                            if host.id != LOCAL
                                && !custom_worker_program(config, agent)
                                && fleet.get(&host.id).is_some_and(|f| {
                                    f.providers.iter().all(|p| p.agent != agent)
                                }) =>
                        {
                            "this machine does not report it".to_owned()
                        }
                        WaitReason::AgentMissing | WaitReason::UsageGate => why
                            .as_ref()
                            .map_or_else(|| reason.as_str().to_owned(), usage_words),
                        _ => reason.as_str().to_owned(),
                    };
                    per_host.entry(host.id.clone()).or_default().push(format!(
                        "{} {}: {words}",
                        agent_name(agent),
                        reason.as_str()
                    ));
                }
            }
            for (id, reason) in furthest {
                let Some(reason) = reason else {
                    continue;
                };
                let name = if id == LOCAL {
                    config.local_name()
                } else {
                    id.clone()
                };
                now.insert(
                    name,
                    Rejection {
                        reason,
                        detail: per_host.remove(&id).unwrap_or_default().join("; "),
                    },
                );
            }
        }
        self.rejections
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .note(now_ms(), now);
    }
}

/// Seconds a worker of an agent whose usage a satellite cannot report yet holds further starts
/// of that agent there back: enough for its first status line or limit hit to bring figures.
pub(super) const PROBE_SECS: i64 = 10 * 60;

/// One satellite run as [`probing`] sees it.
struct Probe<'a> {
    key: &'a str,
    host: &'a str,
    agent: AgentKind,
    running: bool,
    started_at: i64,
}

/// Whether one of `runs` is a running worker of `agent` on `host` (other than `exclude`) that
/// started less than [`PROBE_SECS`] before `now`.
fn probing<'a>(
    mut runs: impl Iterator<Item = Probe<'a>>,
    host: &str,
    agent: AgentKind,
    exclude: Option<&str>,
    now: i64,
) -> bool {
    runs.any(|run| {
        run.running
            && run.host == host
            && run.agent == agent
            && exclude != Some(run.key)
            && now.saturating_sub(run.started_at) < PROBE_SECS
    })
}

/// How long a login stays locked after a limit notice that named no reset.
const UNNAMED_RESET_SECS: i64 = 3600;

/// The visible rows of the terminal of `issue`'s worker on the worker machine at `link`, read
/// through a watch-only attach (it never types and never sizes the terminal); `None` when the
/// machine is not reachable or shows nothing within a few seconds.
pub(super) async fn remote_screen(
    link: &gitoodo_core::orchestration::dispatch::satellite::Link,
    issue: &str,
) -> Option<String> {
    use gitoodo_core::dispatcher_rpc::{Frame, Request};
    use gitoodo_core::service_rpc::{MAX_REPLY, read_message, write_message};
    use std::time::Duration;
    let session = gitoodo_core::satellite_client::Session::open(link)
        .await
        .ok()?;
    let (read, mut write) = session.split();
    let attach = Request::Attach {
        issue: issue.to_owned(),
        interactive: false,
        sizing: false,
    };
    write_message(&mut write, &attach).await.ok()?;
    let mut reader = tokio::io::BufReader::new(read);
    let mut frames = Vec::new();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        // The backlog comes at once: a short pause after it ends the read.
        let pause = if frames.is_empty() {
            Duration::from_secs(5)
        } else {
            Duration::from_millis(500)
        };
        let until = deadline.min(tokio::time::Instant::now() + pause);
        let Ok(Ok(Some(frame))) =
            tokio::time::timeout_at(until, read_message::<Frame, _>(&mut reader, MAX_REPLY)).await
        else {
            break;
        };
        let last = matches!(frame, Frame::Exit { .. });
        frames.push(frame);
        if last {
            break;
        }
    }
    screen_of(&frames)
}

/// The visible rows a viewer of `frames` (an attach stream: the backlog and the terminal's
/// size) ends with; `None` without output. The backlog was drawn at the worker's size, which
/// the stream may name only after it.
fn screen_of(frames: &[gitoodo_core::dispatcher_rpc::Frame]) -> Option<String> {
    use gitoodo_core::dispatcher_rpc::{Frame, decode_hex};
    let size = frames.iter().find_map(|f| match f {
        Frame::Size { cols, rows } => Some((*cols, *rows)),
        _ => None,
    });
    let (cols, rows) = size.unwrap_or((200, 50));
    let mut screen = crate::screen::Screen::new(cols, rows);
    let mut seen = false;
    for frame in frames {
        match frame {
            Frame::Output { hex } => {
                if let Some(bytes) = decode_hex(hex) {
                    screen.process(&bytes);
                    seen = true;
                }
            }
            Frame::Size { cols, rows } => screen.resize(*cols, *rows),
            _ => {}
        }
    }
    seen.then(|| screen.rows_text())
}

/// The fingerprint of this host's login of `agent` (`agent::login`), read at most once a minute:
/// the gate asks for it on every pass while a satellite's usage is unknown.
fn local_login(agent: AgentKind) -> Option<String> {
    use std::sync::{Mutex, OnceLock};
    type Cached = Option<(i64, Option<String>)>;
    static CACHE: OnceLock<Mutex<[Cached; AgentKind::ALL.len()]>> = OnceLock::new();
    let slot = AgentKind::ALL.iter().position(|a| *a == agent)?;
    let now = now_secs();
    let mut cache = CACHE
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    if let Some((at, login)) = &cache[slot]
        && now.saturating_sub(*at) < 60
    {
        return login.clone();
    }
    let login = gitoodo_core::agent::login::fingerprint(agent);
    cache[slot] = Some((now, login.clone()));
    login
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A reset a worker machine's agent wrote without a zone is read in that machine's zone, as
    /// its status reports it; an older machine that reports none, or an unknown name, falls
    /// back to this computer's.
    #[test]
    fn a_reset_without_a_zone_is_the_worker_machines_time() {
        let now = 1_795_165_200; // 2026-11-20T09:00:00Z
        let line = "■ You've hit your usage limit. Try again at 3:05 PM.";
        let reset = |facts: &crate::fleet::SatFacts| {
            gitoodo_core::agent::limit_notice::find(AgentKind::Codex, line, now, &facts.time_zone())
                .and_then(|n| n.until)
        };
        let facts = crate::fleet::SatFacts {
            zone: Some("America/New_York".into()),
            ..Default::default()
        };
        // 3:05 PM in New York is 20:05Z.
        assert_eq!(reset(&facts), Some(1_795_205_100));
        let older = crate::fleet::SatFacts::default();
        let here = gitoodo_core::agent::limit_notice::find(
            AgentKind::Codex,
            line,
            now,
            &jiff::tz::TimeZone::system(),
        )
        .and_then(|n| n.until);
        assert_eq!(reset(&older), here);
        let unknown = crate::fleet::SatFacts {
            zone: Some("Nowhere/Else".into()),
            ..Default::default()
        };
        assert_eq!(reset(&unknown), here);
        // Only that fallback is named in the status as the main host's time; a reset that names
        // its own zone, or a machine that reports one, is not.
        assert!(!main_host_time(&facts, AgentKind::Codex, line, now));
        assert!(main_host_time(&older, AgentKind::Codex, line, now));
        assert!(main_host_time(&unknown, AgentKind::Codex, line, now));
        let zoned = "  ⎿  You've hit your limit · resets 3pm (Europe/Berlin)";
        assert!(!main_host_time(&older, AgentKind::ClaudeCode, zoned, now));
        // The report carries it; an older one without it still reads.
        let report: gitoodo_core::dispatcher_rpc::Reply =
            serde_json::from_str(r#"{"reply":"report","exits":[],"silent":[]}"#).unwrap();
        assert!(matches!(
            report,
            gitoodo_core::dispatcher_rpc::Reply::Report { zone: None, .. }
        ));
    }

    /// The attach stream of the resolver on gitoodo #1058 as it came from the Windows worker
    /// machine (backlog and size): the watchdog's look before it ends a silent run finds the
    /// Codex limit notice and its reset, whether the size comes before or after the backlog.
    #[test]
    fn the_watchdog_reads_the_limit_notice_off_a_recorded_remote_screen() {
        use base64::Engine;
        use gitoodo_core::dispatcher_rpc::{Frame, encode_hex};
        let mut frames: Vec<Frame> = include_str!("screen_fixtures/codex-limit.jsonl")
            .lines()
            .map(|line| {
                let v: serde_json::Value = serde_json::from_str(line).unwrap();
                if let Some(size) = v.get("size") {
                    let n = |i: usize| u16::try_from(size[i].as_u64().unwrap()).unwrap();
                    Frame::Size {
                        cols: n(0),
                        rows: n(1),
                    }
                } else {
                    let bytes = base64::engine::general_purpose::STANDARD
                        .decode(v["out"].as_str().unwrap())
                        .unwrap();
                    Frame::Output {
                        hex: encode_hex(&bytes),
                    }
                }
            })
            .collect();
        let now = 1_795_165_200; // 2026-11-20T09:00:00Z
        let tz = jiff::tz::TimeZone::fixed(jiff::tz::offset(1));
        let found = |frames: &[Frame]| {
            let screen = screen_of(frames).expect("a screen");
            gitoodo_core::agent::limit_notice::find(AgentKind::Codex, &screen, now, &tz)
                .and_then(|n| n.until)
        };
        assert_eq!(found(&frames), Some(1_795_527_540));
        let size = frames.remove(0);
        frames.push(size);
        assert_eq!(found(&frames), Some(1_795_527_540));
        assert_eq!(screen_of(&[]), None, "nothing came: no screen");
    }

    fn rejection(reason: WaitReason, detail: &str) -> Rejection {
        Rejection {
            reason,
            detail: detail.to_owned(),
        }
    }

    /// A rejection is logged when it begins and when its reason or detail changes, never again
    /// while it holds, and its end once.
    #[test]
    fn a_rejection_is_logged_once_per_change_and_its_end_once() {
        let mut rejections = Rejections::default();
        let gated = rejection(
            WaitReason::UsageGate,
            "claude_code usage_gate: usage unknown: no current report from this machine",
        );
        let lines = gitoodo_core::logging::capture_json("dispatcher", || {
            let one = |r: &Rejection| BTreeMap::from([("winpc".to_owned(), r.clone())]);
            rejections.note(1_000, one(&gated));
            rejections.note(2_000, one(&gated));
            rejections.note(3_000, one(&rejection(WaitReason::AgentMissing, "codex")));
            rejections.note(9_000, BTreeMap::new());
            rejections.note(10_000, BTreeMap::new());
        });
        let events: Vec<(&str, &str)> = lines
            .iter()
            .map(|l| {
                (
                    l["event"].as_str().unwrap(),
                    l["ctx"]["reason"]
                        .as_str()
                        .or(l["ctx"]["waited_for"].as_str())
                        .unwrap(),
                )
            })
            .collect();
        assert_eq!(
            events,
            [
                (HOST_REJECTED, "usage_gate"),
                (HOST_REJECTED, "agent_missing"),
                (HOST_REJECTED_END, "agent_missing"),
            ]
        );
        assert_eq!(lines[0]["ctx"]["host"], "winpc");
        assert!(
            lines[0]["ctx"]["detail"]
                .as_str()
                .unwrap()
                .contains("usage unknown")
        );
        assert_eq!(lines[1]["ctx"]["previous"], "usage_gate");
        assert_eq!(lines[2]["ctx"]["waited_ms"], 6_000);
    }

    #[test]
    fn usage_holds_read_as_words() {
        assert_eq!(
            usage_words(&UsageWait::Limit {
                window: Some(LimitWindow::FiveHour),
                until: Some(0),
            }),
            "at its 5-hour limit until 1970-01-01T00:00:00.000Z"
        );
        assert!(usage_words(&UsageWait::Checking).contains("usage unknown"));
    }
}
