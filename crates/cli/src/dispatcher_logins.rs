//! This computer's agent sign-ins for worker machines (#1259, `agent::login_transfer`), and the
//! sign-in check of this machine's agents before a worker starts here.
//!
//! The dispatcher reads what it can hand on and gives it to the fleet, whose polls send it to
//! machines whose agent is signed out or that use it already (`fleet::login_order`): Codex and
//! Gemini CLI and Antigravity every [`crate::fleet::OFFER_SECS`] (Codex renewed here first when
//! less than a day is left; Gemini CLI's and Antigravity's only while the agent itself finds it
//! working here), Claude Code's
//! live login every usage round, so an access token Claude Code renewed here reaches the
//! machines that use it within a round; shortly before it ends Claude Code is asked to renew it
//! (`login_transfer::claude_grant`). Before a worker starts on a machine it goes there first;
//! after a start was refused for a sign-in, at once, so the next try works.
//!
//! Machines follow this computer's account (#1274): every usage round reads which account each
//! agent is signed in with here ([`gitoodo_core::agent::login::fingerprint`]). When it changed,
//! the old account's limit is dropped, the sign-ins are read again and go to the machines at
//! once, and the workers paused at the old account's limit start again once the new one is
//! free. A machine whose report names another account than this computer's gets the sign-in
//! too; the settings show which machine still works with another account (short tag only).

use super::{Dispatcher, Hub, LOCAL, Meta, custom_worker_program, now_secs};
use gitoodo_core::agent::AgentKind;
use gitoodo_core::agent::login;
use gitoodo_core::agent::login_transfer::{self as transfer, AccountTag, OfferState, Unavailable};
use gitoodo_core::agent::worker as agent_worker;
use gitoodo_core::orchestration::config::Config;
use gitoodo_core::orchestration::dispatch::satellite::SIGN_IN_RENEWING;
use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

/// What the status shows of handing on sign-ins.
#[derive(Debug, Clone, Default)]
pub(super) struct LoginView {
    /// What can be handed on, per agent.
    pub offer: Vec<OfferState>,
    /// The agents whose workers use it, per machine.
    pub transferred: BTreeMap<String, Vec<AgentKind>>,
    /// Machines left without any signed-in agent (`stranded_hosts`).
    pub stranded: Vec<String>,
    /// This computer's account per agent, as its short tag.
    pub accounts: Vec<AccountTag>,
    /// Per machine the agents that work with another account than this computer's there.
    pub other_account: BTreeMap<String, Vec<AccountTag>>,
}

/// The agents whose accounts are followed, in the order of [`Follow::main`].
const FOLLOWED: [AgentKind; 4] = [
    AgentKind::ClaudeCode,
    AgentKind::Codex,
    AgentKind::Gemini,
    AgentKind::Antigravity,
];

/// The accounts the agents used at the last usage round (#1274), only as fingerprints.
#[derive(Debug, Default)]
pub(super) struct Follow {
    /// This computer's account per agent of [`FOLLOWED`]; `None` before the first round.
    main: [Option<Option<String>>; 4],
    /// Agents whose account changed here: their workers paused at the limit start again once
    /// the new account is free.
    resume: Vec<AgentKind>,
    /// The account each machine reported per agent (by its program name) at the last round.
    remote: BTreeMap<(String, &'static str), Option<String>>,
}

/// The place of `agent` in [`FOLLOWED`]; `None` for the agents without a login Gitoodo reads
/// (#1821).
fn followed(agent: AgentKind) -> Option<usize> {
    FOLLOWED.iter().position(|k| *k == agent)
}

impl Follow {
    /// Takes this computer's accounts of this round; returns the agents whose account changed
    /// since the last one (not the first reading).
    pub(super) fn main_changed(&mut self, now: [Option<String>; 4]) -> Vec<AgentKind> {
        let mut changed = Vec::new();
        for (i, account) in now.into_iter().enumerate() {
            let before = self.main[i].replace(account.clone());
            if before.is_some_and(|b| b != account) {
                changed.push(FOLLOWED[i]);
                if !self.resume.contains(&FOLLOWED[i]) {
                    self.resume.push(FOLLOWED[i]);
                }
            }
        }
        changed
    }

    /// This computer's account of `agent` at the last round.
    pub(super) fn main(&self, agent: AgentKind) -> Option<&str> {
        self.main[followed(agent)?].as_ref()?.as_deref()
    }

    /// Takes a machine's report of `agent`'s account; true when it switched to this computer's
    /// account since the last report (its workers paused at the old account's limit may go on).
    pub(super) fn remote_joined(
        &mut self,
        host: &str,
        agent: AgentKind,
        account: Option<String>,
    ) -> bool {
        let main = self.main(agent).map(str::to_owned);
        let before = self
            .remote
            .insert((host.to_owned(), agent.program()), account.clone());
        main.is_some() && account == main && before.is_some_and(|b| b != account)
    }

    /// Takes the agents whose account changed here.
    pub(super) fn take_resume(&mut self) -> Vec<AgentKind> {
        std::mem::take(&mut self.resume)
    }
}

/// How long a sign-in check of this machine's agents before a start stays valid.
const LOCAL_CHECK_TTL: Duration = Duration::from_secs(60);

/// Last check of this machine's agents before a start: when, and whether Gemini CLI said it is
/// signed out (Claude Code and Codex go into the hub's own state).
static LOCAL_CHECK: Mutex<Option<Instant>> = Mutex::new(None);
static GEMINI_SIGNED_OUT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The app asked to read the sign-ins again at once (a machine's transfer switched, "send
/// now"): the next usage round does.
static OFFER_ASKED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Reads this computer's sign-ins again in the next usage round ("Resume now", #1259).
pub(super) fn ask_offer() {
    OFFER_ASKED.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// How long after the dispatcher's start a worker machine that works with another account waits
/// for this computer's sign-in before it takes a worker with its own.
pub(super) const SIGN_IN_WAIT: Duration = Duration::from_secs(300);

/// When this dispatcher started ([`mark_start`]).
static STARTED: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();

/// Notes the dispatcher's start, for [`SIGN_IN_WAIT`].
pub(super) fn mark_start() {
    let _ = STARTED.get_or_init(Instant::now);
}

fn since_start() -> Duration {
    STARTED.get_or_init(Instant::now).elapsed()
}

/// Whether a worker machine waits for this computer's sign-in of an agent before it takes a
/// worker of it (pure): right after the dispatcher's start (within [`SIGN_IN_WAIT`]), while the
/// machine reports another account than this computer's (`there`, `main`) and this computer's
/// sign-in is not read yet (`read`: `None`) or is being renewed (`ExpiresSoon`). A worker started
/// then ran with the machine's own account, at its limit, and stayed paused until its reset
/// although this computer's sign-in arrived a minute later. Once it is offered, the start sends it
/// first; when there is none to hand on, the machine works with its own.
pub(super) fn sign_in_pending(
    read: Option<Option<Unavailable>>,
    main: Option<&str>,
    there: Option<&str>,
    since_start: Duration,
) -> bool {
    // This computer's account not known: nothing tells the machine's apart.
    let Some(main) = main else {
        return false;
    };
    if since_start >= SIGN_IN_WAIT || there == Some(main) {
        return false;
    }
    matches!(read, None | Some(Some(Unavailable::ExpiresSoon)))
}

/// Whether Gemini CLI said at the last check that it is not signed in here, or is signed in
/// with a Google account, which Google no longer serves ([`gemini_subscription_here`]).
pub(super) fn gemini_signed_out_here() -> bool {
    GEMINI_SIGNED_OUT.load(std::sync::atomic::Ordering::Relaxed) || gemini_subscription_here()
}

/// The last look at Gemini CLI's chosen sign-in here: when, and whether it is the Google account.
static GEMINI_SUBSCRIPTION: Mutex<Option<(Instant, bool)>> = Mutex::new(None);

/// Whether Gemini CLI here is signed in with a Google account (`oauth-personal`), which Google
/// serves only for API keys since 2026-06-18: its workers would fail, a subscription runs on
/// Antigravity. Read from its settings at most every [`LOCAL_CHECK_TTL`].
pub(super) fn gemini_subscription_here() -> bool {
    let mut kept = GEMINI_SUBSCRIPTION
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    if let Some((at, ended)) = *kept
        && at.elapsed() < LOCAL_CHECK_TTL
    {
        return ended;
    }
    let ended = gitoodo_core::agent::detect::home_dir()
        .is_some_and(|home| gitoodo_core::agent::login::gemini_subscription_login(&home));
    *kept = Some((Instant::now(), ended));
    ended
}

/// What is handed on of an agent's sign-in (#1259, #1408): its login here (`read`), unless the
/// agent itself found it no longer working here (`signed_out`: expired, revoked or signed out):
/// then nothing (`NoLogin`), so the worker machines withdraw it too instead of working on with a
/// dead copy.
fn working_offer(
    read: Result<transfer::Grant, Unavailable>,
    signed_out: bool,
) -> Result<transfer::Grant, Unavailable> {
    match read {
        Ok(_) if signed_out => Err(Unavailable::NoLogin),
        other => other,
    }
}

/// Whether the sign-in of `agent` this round (`now`) differs from the one handed on before
/// (`before`, its states `states`): another token or account, or another reason it is missing.
fn changed(
    now: &Result<transfer::Grant, Unavailable>,
    agent: AgentKind,
    before: &crate::fleet::LoginOffer,
    states: &[OfferState],
) -> bool {
    let held = before.grants.iter().find(|g| g.agent == agent);
    let why = states
        .iter()
        .find(|s| s.agent == agent)
        .and_then(|s| s.unavailable);
    match (now, held) {
        (Ok(grant), Some(held)) => {
            grant.stamp != held.stamp || grant.fingerprint != held.fingerprint
        }
        (Ok(_), None) => true,
        (Err(_), Some(_)) => true,
        (Err(e), None) => why != Some(*e),
    }
}

/// The sign-in of `agent` as handed on before; `NoLogin` when nothing was read yet.
fn previous(
    agent: AgentKind,
    before: &crate::fleet::LoginOffer,
    states: &[OfferState],
) -> Result<transfer::Grant, Unavailable> {
    if let Some(grant) = before.grants.iter().find(|g| g.agent == agent) {
        return Ok(grant.clone());
    }
    Err(states
        .iter()
        .find(|s| s.agent == agent)
        .and_then(|s| s.unavailable)
        .unwrap_or(Unavailable::NoLogin))
}

impl Dispatcher {
    /// Reads this computer's sign-ins for worker machines when due (`force`: at once; Claude
    /// Code's every round) and hands them to the fleet; the status shows what can be handed on.
    pub(super) async fn refresh_login_offer(&self, force: bool) {
        let config = self.last_good_config().unwrap_or_default();
        let off: BTreeMap<String, Vec<AgentKind>> = config
            .hosts
            .iter()
            .map(|h| (h.name.clone(), h.login_transfer_blocked()))
            .collect();
        // The switches take effect within a round; the sign-ins are read when due.
        self.fleet.set_off(off.clone());
        let asked = OFFER_ASKED.swap(false, std::sync::atomic::Ordering::Relaxed);
        if config.hosts.is_empty() {
            self.fleet.set_offer(crate::fleet::LoginOffer::default());
            self.set_view(&config, Vec::new());
            return;
        }
        let due = self.fleet.offer_due(force || asked);
        let before = self.fleet.offer().unwrap_or_default();
        let before_states = self.hub.login_offer();
        let program = |agent| match self.hub.launch(agent) {
            agent_worker::WorkerLaunch::Ready { program } => Some(program),
            agent_worker::WorkerLaunch::Skip { .. } => None,
        };
        // Claude Code every round: its live access token, renewed by Claude Code here, unless
        // Claude Code itself says nobody is signed in here.
        let claude = working_offer(
            transfer::grant(
                AgentKind::ClaudeCode,
                program(AgentKind::ClaudeCode).as_deref(),
            )
            .await,
            self.hub.login_expired(AgentKind::ClaudeCode),
        );
        let claude_changed = changed(&claude, AgentKind::ClaudeCode, &before, &before_states);
        let renewed = claude_changed && claude.is_ok();
        if !due && !claude_changed {
            self.set_view(&config, before_states);
            return;
        }
        if claude_changed && let Err(Unavailable::ExpiresSoon) = claude {
            tracing::warn!(
                event = "dispatch.login_offer_ended",
                agent = "claude",
                "Claude Code's sign-in here ended and Claude Code did not renew it; worker \
                 machines with the same account use their own sign-in, the others start no \
                 Claude Code worker until it works here again"
            );
        }
        let codex = if due {
            working_offer(
                transfer::grant(AgentKind::Codex, program(AgentKind::Codex).as_deref()).await,
                self.hub.login_expired(AgentKind::Codex),
            )
        } else {
            previous(AgentKind::Codex, &before, &before_states)
        };
        let gemini = if due {
            working_offer(
                transfer::grant(AgentKind::Gemini, None).await,
                gemini_signed_out_here(),
            )
        } else {
            previous(AgentKind::Gemini, &before, &before_states)
        };
        let antigravity = if due {
            working_offer(
                transfer::grant(AgentKind::Antigravity, None).await,
                self.hub.login_expired(AgentKind::Antigravity),
            )
        } else {
            previous(AgentKind::Antigravity, &before, &before_states)
        };
        let mut grants = Vec::new();
        let mut states = Vec::new();
        let mut withdraw = Vec::new();
        for (agent, result) in [
            (AgentKind::ClaudeCode, claude),
            (AgentKind::Codex, codex),
            (AgentKind::Gemini, gemini),
            (AgentKind::Antigravity, antigravity),
        ] {
            match result {
                Ok(grant) => {
                    states.push(OfferState {
                        agent,
                        unavailable: None,
                    });
                    grants.push(grant);
                }
                Err(why) => {
                    tracing::debug!(
                        event = "dispatch.login_offer",
                        agent = agent.program(),
                        unavailable = why.as_str(),
                        "sign-in not available for worker machines"
                    );
                    // Gone here: the machines drop the old one instead of working on with it
                    // (#1274). A Claude Code token that ended stays; the machines no longer
                    // start with it and take the renewed one.
                    if matches!(why, Unavailable::NoLogin | Unavailable::ApiKey) {
                        withdraw.push(agent);
                    }
                    states.push(OfferState {
                        agent,
                        unavailable: Some(why),
                    });
                }
            }
        }
        self.fleet.set_offer(crate::fleet::LoginOffer {
            grants,
            off,
            withdraw,
        });
        self.set_view(&config, states);
        // A renewed Claude Code sign-in goes to the machines that use it at once, not with
        // their next poll (#1673): the one they hold may not last for a start any more.
        if renewed {
            let online: Vec<String> = self
                .fleet
                .snapshot()
                .into_iter()
                .filter(|(_, f)| f.online)
                .map(|(name, _)| name)
                .collect();
            for host in online {
                self.push_logins(&host, None).await;
            }
        }
    }

    /// The status of handing on sign-ins, with `offer` as what can be handed on.
    fn set_view(&self, config: &Config, offer: Vec<OfferState>) {
        let (accounts, other_account) = self.account_view(config);
        self.hub.set_login_view(LoginView {
            offer,
            transferred: self.transferred_hosts(),
            stranded: self.stranded_hosts(config),
            accounts,
            other_account,
        });
    }

    /// This computer's account tags, and per machine the enabled agents that work there with
    /// another account than this computer's (#1274).
    fn account_view(
        &self,
        config: &Config,
    ) -> (Vec<AccountTag>, BTreeMap<String, Vec<AccountTag>>) {
        let follow = self.hub.follow();
        let accounts = FOLLOWED
            .into_iter()
            .filter_map(|agent| {
                Some(AccountTag {
                    agent,
                    tag: login::tag(follow.main(agent)?),
                })
            })
            .collect();
        let other = self
            .fleet
            .snapshot()
            .into_iter()
            .filter_map(|(name, facts)| {
                let host = config.hosts.iter().find(|h| h.name == name)?;
                let tags: Vec<AccountTag> = facts
                    .providers
                    .iter()
                    .filter(|p| facts.online && host.allows(p.agent))
                    .filter(|p| !custom_worker_program(config, p.agent))
                    .filter_map(|p| {
                        let main = follow.main(p.agent)?;
                        let there = p.login.as_deref()?;
                        (there != main).then(|| AccountTag {
                            agent: p.agent,
                            tag: login::tag(there),
                        })
                    })
                    .collect();
                (!tags.is_empty()).then_some((name, tags))
            })
            .collect();
        (accounts, other)
    }

    /// Start of a usage round (#1274): reads which account each agent is signed in with here.
    /// When one changed, the old account's limit and holds go, its usage is asked again at once
    /// and the sign-ins go to the machines in this round. Returns whether Claude Code's changed
    /// (its usage client is then made anew).
    pub(super) fn follow_main_login(&self) -> bool {
        let now = FOLLOWED.map(login::fingerprint);
        let changed = self.hub.follow().main_changed(now);
        for agent in &changed {
            tracing::info!(
                event = "dispatch.login_switched",
                agent = agent.program(),
                "this computer's sign-in switched to another account; the worker machines follow"
            );
            self.hub.login_switched(*agent);
        }
        if !changed.is_empty() {
            ask_offer();
        }
        changed.contains(&AgentKind::ClaudeCode)
    }

    /// End of a usage round (#1274): local workers paused at the old account's limit start again
    /// once the new account is free (its own limit waits for its reset as before); on machines
    /// that switched to this computer's account, the same, once this computer's is free.
    pub(super) async fn resume_after_switch(&self) {
        let now = super::now_secs();
        for agent in self.hub.follow().take_resume() {
            if self.hub.login_limit(agent, now).0 {
                continue;
            }
            let restarted = self.hub.restart_limited(agent);
            if restarted > 0 {
                tracing::info!(
                    event = "dispatch.login_resumed",
                    agent = agent.program(),
                    restarted,
                    "workers paused at the old account's limit start again"
                );
            }
        }
        let mut joined = Vec::new();
        for (name, facts) in self.fleet.snapshot() {
            if !facts.online {
                continue;
            }
            for p in &facts.providers {
                let switched = self
                    .hub
                    .follow()
                    .remote_joined(&name, p.agent, p.login.clone());
                // Also without a switch seen (this dispatcher or the machine's build started
                // after it): workers paused at a limit there while it works with this
                // computer's free account wait for nothing (`dispatcher_resume`).
                let waiting = !switched && self.limited_on_main(&name, p.agent, p.login.as_deref());
                if (switched || waiting)
                    && p.agent != AgentKind::Gemini
                    && !self.hub.login_limit(p.agent, now).0
                {
                    joined.push((name.clone(), p.agent, switched));
                }
            }
        }
        for (host, agent, switched) in joined {
            if switched {
                self.hub.clear_limit_holds(agent);
            }
            self.restart_remote_limited(&host, agent).await;
        }
    }

    /// Worker machines that answer, have at least one enabled agent, and whose every enabled
    /// agent is signed out without this computer's sign-in to stand in: nothing starts there.
    pub(super) fn stranded_hosts(&self, config: &Config) -> Vec<String> {
        self.fleet
            .snapshot()
            .into_iter()
            .filter(|(name, facts)| {
                let Some(host) = config.hosts.iter().find(|h| &h.name == name) else {
                    return false;
                };
                let enabled: Vec<_> = facts
                    .providers
                    .iter()
                    .filter(|p| host.allows(p.agent) && !custom_worker_program(config, p.agent))
                    .collect();
                facts.online
                    && !enabled.is_empty()
                    && enabled.iter().all(|p| {
                        super::login_expired(p) && !self.transferable(config, name, p.agent)
                    })
            })
            .map(|(name, _)| name)
            .collect()
    }

    /// The agents whose workers use this computer's sign-in on each machine now.
    pub(super) fn transferred_hosts(&self) -> BTreeMap<String, Vec<AgentKind>> {
        self.fleet
            .snapshot()
            .into_iter()
            .filter_map(|(name, facts)| {
                let used: Vec<AgentKind> = facts
                    .logins
                    .iter()
                    .filter(|h| h.used)
                    .map(|h| h.agent)
                    .collect();
                (!used.is_empty()).then_some((name, used))
            })
            .collect()
    }

    /// Whether `host` gets this computer's sign-in of `agent` in place of its own (the user did
    /// not take it back, this computer has one to hand on, and it is not known signed out here).
    pub(super) fn transferable(&self, config: &Config, host: &str, agent: AgentKind) -> bool {
        config.host_transfers_login(host, agent)
            && self.fleet.offers(agent)
            && !self.hub.login_expired(agent)
    }

    /// Whether `host` waits for this computer's sign-in of `agent` (by its report `there`)
    /// before it takes a worker of it ([`sign_in_pending`]).
    pub(super) fn sign_in_pending_on(
        &self,
        config: &Config,
        host: &str,
        agent: AgentKind,
        there: Option<&str>,
    ) -> bool {
        if custom_worker_program(config, agent) || !config.host_transfers_login(host, agent) {
            return false;
        }
        let read = self.fleet.offer().map(|_| {
            self.hub
                .login_offer()
                .iter()
                .find(|s| s.agent == agent)
                .and_then(|s| s.unavailable)
        });
        let main = self.hub.follow().main(agent).map(str::to_owned);
        sign_in_pending(read, main.as_deref(), there, since_start())
    }

    /// Checks the sign-in of this machine's agents before a worker starts here, at most every
    /// [`LOCAL_CHECK_TTL`], each on its own word: Claude Code's `auth status`, Codex's app
    /// server, Gemini CLI itself. A signed-out agent then takes no worker here (`login_expired`)
    /// instead of one that stops at a sign-in screen.
    pub(super) async fn check_local_logins(&self, config: &Config) {
        {
            let mut at = LOCAL_CHECK.lock().unwrap_or_else(PoisonError::into_inner);
            if at.is_some_and(|t| t.elapsed() < LOCAL_CHECK_TTL) {
                return;
            }
            *at = Some(Instant::now());
        }
        let program = |agent: AgentKind| match self.hub.launch(agent) {
            agent_worker::WorkerLaunch::Ready { program }
                if !custom_worker_program(config, agent) =>
            {
                Some(program)
            }
            _ => None,
        };
        let (claude, codex, gemini, antigravity) = (
            program(AgentKind::ClaudeCode),
            program(AgentKind::Codex),
            program(AgentKind::Gemini),
            program(AgentKind::Antigravity),
        );
        let (claude_out, codex_out, gemini_out, antigravity_out) = tokio::join!(
            async {
                match &claude {
                    Some(p) => Some(gitoodo_core::agent::login::claude_signed_out(p).await),
                    None => None,
                }
            },
            async {
                match &codex {
                    Some(p) => Some(matches!(
                        gitoodo_core::codex_usage::fetch(p).await,
                        Err(gitoodo_core::codex_usage::Error::SignedOut)
                    )),
                    None => None,
                }
            },
            async {
                match &gemini {
                    Some(p) => gitoodo_core::agent::login::gemini_check(p).await,
                    None => false,
                }
            },
            async {
                match &antigravity {
                    Some(p) => Some(gitoodo_core::agent::login::antigravity_check(p).await),
                    None => None,
                }
            },
        );
        if claude_out == Some(true) {
            self.hub.note_claude_login(true);
        }
        if codex_out == Some(true) {
            self.hub.codex_signed_out();
        }
        let antigravity_was = self.hub.login_expired(AgentKind::Antigravity);
        let antigravity_out = match antigravity_out {
            Some(gitoodo_core::agent::login::AntigravityLogin::SignedOut) => {
                if !antigravity_was {
                    tracing::warn!(
                        event = "dispatch.usage_signed_out",
                        agent = "antigravity",
                        "Antigravity is not signed in on this machine; sign in by starting `agy`"
                    );
                    self.hub.antigravity_signed_out();
                }
                true
            }
            Some(gitoodo_core::agent::login::AntigravityLogin::Ready(_)) => {
                if antigravity_was {
                    self.hub.antigravity_signed_in();
                }
                false
            }
            _ => antigravity_was,
        };
        if antigravity_out != antigravity_was {
            // The worker machines get or drop this computer's Antigravity sign-in in this round.
            ask_offer();
        }
        let was = GEMINI_SIGNED_OUT.swap(gemini_out, std::sync::atomic::Ordering::Relaxed);
        if gemini_out && !was {
            tracing::warn!(
                event = "dispatch.usage_signed_out",
                agent = "gemini",
                "Gemini CLI is not signed in on this machine (or its sign-in expired); sign in by starting `gemini`"
            );
        }
        if gemini_out != was {
            // The worker machines get or drop this computer's Gemini CLI sign-in in this round.
            ask_offer();
        }
        if [
            claude_out == Some(true),
            codex_out == Some(true),
            gemini_out,
            antigravity_out,
        ]
        .iter()
        .any(|out| *out)
        {
            self.hub.set_signed_out(self.signed_out_hosts());
        }
    }

    /// A start of `meta`'s `agent` on `host` was refused for `reason`. When the sign-in the
    /// machine holds from this computer runs out and the renewed one has not arrived there
    /// ([`SIGN_IN_RENEWING`], #1673), Claude Code here is asked to renew it in this round, the
    /// renewed one goes there as soon as it is read, and `true`: the start waits for it (no
    /// fault, no failed attempt; the machine takes no start of that agent until then). `false`
    /// for any other reason, and once the machine waited too long for this sign-in.
    pub(super) async fn wait_for_renewal(
        &self,
        meta: &Meta,
        host: &str,
        agent: AgentKind,
        reason: &str,
    ) -> bool {
        if host == LOCAL || !reason.contains(SIGN_IN_RENEWING) {
            return false;
        }
        if !self.fleet.await_renewal(host, agent, now_secs()) {
            tracing::warn!(event = "dispatch.sign_in_renewal_late", issue = %meta.key, host = %host, agent = agent.program(), wait_secs = crate::fleet::RENEWAL_WAIT_SECS, "the renewed sign-in did not reach the worker machine in time; the start counts as failed");
            return false;
        }
        tracing::info!(event = "dispatch.sign_in_renewing", issue = %meta.key, host = %host, agent = agent.program(), "the sign-in handed on to the worker machine runs out and the renewed one has not arrived; the issue waits for it without a failed attempt");
        // The next usage round reads (and renews) this computer's sign-in at once.
        self.hub.recheck_wake.notify_one();
        self.push_logins(host, Some(agent)).await;
        true
    }

    /// Sends `host` this computer's sign-ins before a worker starts there; with `refused`, the
    /// agent a start there was just refused for (sent even before the next report says so).
    pub(super) async fn push_logins(&self, host: &str, refused: Option<AgentKind>) {
        self.push_logins_via(host, None, refused).await;
    }

    /// [`Self::push_logins`] on the open connection `via` of a start, with what its handshake
    /// said (#1424); without one on a connection of its own.
    pub(super) async fn push_logins_via(
        &self,
        host: &str,
        via: Option<(
            &mut gitoodo_core::satellite_client::Session,
            &gitoodo_core::satellite_client::HostFacts,
        )>,
        refused: Option<AgentKind>,
    ) {
        if host == LOCAL {
            return;
        }
        let Some(link) = self.fleet.snapshot().get(host).map(|f| f.link.clone()) else {
            return;
        };
        self.fleet.push_logins(host, &link, via, refused).await;
        let mut view = self.hub.login_view();
        view.transferred = self.transferred_hosts();
        self.hub.set_login_view(view);
    }
}

impl Hub {
    pub(super) fn follow(&self) -> std::sync::MutexGuard<'_, Follow> {
        self.follow.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// What can be handed on and where it is used, for the status.
    pub(super) fn set_login_view(&self, view: LoginView) {
        *self
            .login_view
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = view;
    }

    pub(super) fn login_offer(&self) -> Vec<OfferState> {
        self.login_view
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .offer
            .clone()
    }

    pub(super) fn login_view(&self) -> LoginView {
        self.login_view
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gitoodo_core::agent::login_transfer::{Grant, Secret};

    fn grant(token: &str, account: &str) -> Grant {
        Grant::new(
            AgentKind::ClaudeCode,
            Secret::new(token),
            Some(account.to_owned()),
        )
    }

    /// The 2026-11-20 case: after the start, this computer's Claude Code token was being
    /// renewed, a worker machine signed in with another account took a worker with it, hit that
    /// account's weekly limit and stayed paused, although this computer's sign-in came a minute
    /// later. Now the machine waits for it, for a while.
    #[test]
    fn right_after_the_start_a_machine_with_another_account_waits_for_the_sign_in() {
        let early = Duration::from_secs(60);
        let (main, other) = (Some("main-acct"), Some("own-acct"));
        // Not read yet, or being renewed: wait.
        assert!(sign_in_pending(None, main, other, early));
        assert!(sign_in_pending(
            Some(Some(Unavailable::ExpiresSoon)),
            main,
            other,
            early
        ));
        // Unknown account there counts as another one.
        assert!(sign_in_pending(None, main, None, early));
        // Offered: the start sends it first. None to hand on: the machine's own.
        assert!(!sign_in_pending(Some(None), main, other, early));
        assert!(!sign_in_pending(
            Some(Some(Unavailable::NoLogin)),
            main,
            other,
            early
        ));
        // Same account there, or this computer's not known: nothing to wait for.
        assert!(!sign_in_pending(None, main, main, early));
        assert!(!sign_in_pending(None, None, other, early));
        // Never longer than the wait after the start.
        assert!(!sign_in_pending(None, main, other, SIGN_IN_WAIT));
    }

    /// #1408, #2434: an agent's sign-in is handed on only while it works here; once the agent
    /// itself says it is signed out or revoked here (Gemini CLI, Codex, Claude Code, Antigravity),
    /// it turns into `NoLogin` so it is withdrawn from worker machines instead of handing on a
    /// dead copy.
    #[test]
    fn a_dead_sign_in_here_is_not_handed_on() {
        for agent in [
            AgentKind::ClaudeCode,
            AgentKind::Codex,
            AgentKind::Gemini,
            AgentKind::Antigravity,
        ] {
            let grant = Grant::new(agent, Secret::new("{}"), None);
            assert!(working_offer(Ok(grant.clone()), false).is_ok());
            assert_eq!(
                working_offer(Ok(grant), true).unwrap_err(),
                Unavailable::NoLogin
            );
        }
        assert_eq!(
            working_offer(Err(Unavailable::Keyring), true).unwrap_err(),
            Unavailable::Keyring
        );
    }

    /// Claude Code's live login is read every round; only a renewed token, another
    /// account or another reason it is missing counts as a change (and is handed on at once).
    #[test]
    fn a_renewed_or_switched_claude_login_is_a_change() {
        let held = grant("access-one", "aaaaaaaaaaaa");
        let before = crate::fleet::LoginOffer {
            grants: vec![held.clone()],
            ..Default::default()
        };
        let ready = [OfferState {
            agent: AgentKind::ClaudeCode,
            unavailable: None,
        }];
        let claude = AgentKind::ClaudeCode;
        assert!(!changed(&Ok(held.clone()), claude, &before, &ready));
        assert!(changed(
            &Ok(grant("access-two", "aaaaaaaaaaaa")),
            claude,
            &before,
            &ready
        ));
        assert!(changed(
            &Ok(grant("access-one", "bbbbbbbbbbbb")),
            claude,
            &before,
            &ready
        ));
        assert!(changed(
            &Err(Unavailable::ExpiresSoon),
            claude,
            &before,
            &ready
        ));
        let ended = [OfferState {
            agent: AgentKind::ClaudeCode,
            unavailable: Some(Unavailable::ExpiresSoon),
        }];
        let none = crate::fleet::LoginOffer::default();
        assert!(!changed(
            &Err(Unavailable::ExpiresSoon),
            claude,
            &none,
            &ended
        ));
        assert!(changed(&Err(Unavailable::NoLogin), claude, &none, &ended));
        assert!(changed(&Ok(held), claude, &none, &ended));
        // Between Codex readings its last state stands.
        assert_eq!(
            previous(AgentKind::Codex, &none, &ended).unwrap_err(),
            Unavailable::NoLogin
        );
    }
}
