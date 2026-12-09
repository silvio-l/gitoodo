//! Satellite hosts in the settings (#357): list, check, add, install and remove. The work is
//! `gitoodo_core::satellite_host` (the same code as `gitoodo host`); the app only keeps the
//! list in `orchestration.json` and names every failure with a stable `reason`.
//!
//! This machine's name and aliases for `host:` labels (#750) and the `host:` labels that name no
//! host live here too; they need no `ssh`, so they work in the store build as well.

use gitoodo_core::host_checks::{self, Seen};
use gitoodo_core::orchestration::config::{
    Config, DesktopUse, HostConfig, HostRole, normalize_host_name, validate_host_name,
    validate_ssh_target,
};
use gitoodo_core::orchestration::dispatch::host::{LOCAL_ID, Limits, host_capacity};
use gitoodo_core::orchestration::dispatch::satellite::Link;
use gitoodo_core::orchestration::host_labels::{self, Removal, UnknownHostLabel};
use gitoodo_core::orchestration::local_host::NameError;
use gitoodo_core::remote_machine::Agent;
use gitoodo_core::remote_version::{RELEASE_DOWNLOAD, VersionReport, check, update};
use gitoodo_core::satellite_host::{
    HostError, HostState, Tools, install, machine_check, probe, probe_waking,
};
use serde::Serialize;
use tauri::State;

use crate::accounts::Accounts;
use crate::answer::adapter_of;
use crate::commands::AppState;
use crate::error::CmdError;
use crate::labels::{CONFIG_WRITE, orchestration};
use crate::sync::SyncHub;
use gitoodo_core::forge::ForgeAdapter;
use std::collections::BTreeMap;

/// Satellites need the system `ssh`, which the sandboxed store build cannot run.
const SUPPORTED: bool = !cfg!(feature = "store");

pub(crate) fn error(reason: &'static str, message: impl Into<String>) -> CmdError {
    CmdError::Host {
        reason,
        message: message.into(),
    }
}

impl From<HostError> for CmdError {
    fn from(err: HostError) -> Self {
        error(err.kind.as_str(), err.message)
    }
}

/// One configured satellite (name and SSH target; secrets never go there).
#[derive(Debug, Serialize)]
pub struct HostEntry {
    pub name: String,
    /// Former names (#2549) that open issues may still use as `host:` labels; a new name may
    /// not take one. Not shown as the machine's name.
    pub aliases: Vec<String>,
    pub ssh: String,
    /// Stored ssh port; `None` leaves it to the user's ssh config (#1335: named in the hint).
    pub port: Option<u16>,
    /// The most workers it runs at once (#967); `None` = automatic by its cores.
    pub max_workers: Option<u32>,
    /// Coding agents switched off for it (#957): `claude`, `codex`, `gemini`.
    pub agents_off: Vec<&'static str>,
    /// Agents for which it no longer uses this computer's sign-in (#1259): `claude`, `codex`.
    pub login_transfer_off: Vec<&'static str>,
    /// Whether it gets this computer's setup ("take my setup along"); `None` = the default (on
    /// for the same person's machines).
    pub carry: Option<bool>,
    /// Whether the carried setup wins over the machine's own.
    pub carry_prefer: bool,
    /// Carried credentials switched off for it, by id (names only).
    pub carry_off: Vec<String>,
    /// What the last check found about its coding agents; `None` before the first check (a
    /// machine added with `gitoodo host add`).
    pub checked: Option<Seen>,
    /// What the last setup (by hand or automatic) found about Agent Desktop there (#995).
    pub desktop: Option<gitoodo_core::desktop_rollout::HostRecord>,
    /// Whether workers may use its desktop for checks in native apps (#995).
    pub desktop_use: DesktopUse,
    /// `worker` (AI agents run there) or `test` (tests only, never an AI agent).
    pub role: HostRole,
    /// The CI runner the user set it up as (`crate::host_ci_runner`); `None` while none.
    pub ci_runner: Option<gitoodo_core::ci_runner::CiRunnerConfig>,
}

/// The wire names of `agents` (`claude`, `codex`, `gemini`).
fn agent_ids(agents: &[gitoodo_core::agent::AgentKind]) -> Vec<&'static str> {
    agents.iter().map(|&a| Agent::of(a).id()).collect()
}

/// This machine as `host:` labels see it (#750).
#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct LocalEntry {
    /// Its name, e.g. `mac`.
    pub name: String,
    /// Further names the user added; `local` always counts and is not listed.
    pub aliases: Vec<String>,
    /// `macos`, `windows` or `linux`.
    pub os: &'static str,
    /// The most workers it runs at once (#967); `None` = automatic.
    pub max_workers: Option<u32>,
    /// What "automatic" means here: one worker per `dispatch.cores_per_worker` of its cores.
    pub auto_workers: u32,
    /// Whether workers may use its desktop for checks in native apps (#995).
    pub desktop_use: DesktopUse,
}

impl LocalEntry {
    fn of(config: &Config) -> Self {
        let cores =
            std::thread::available_parallelism().map_or(1, |n| u32::try_from(n.get()).unwrap_or(1));
        Self {
            name: config.local_name(),
            aliases: config.local_host.aliases.clone(),
            os: std::env::consts::OS,
            max_workers: config.local_host.max_workers,
            auto_workers: host_capacity(cores, &Limits::from(&config.dispatch)),
            desktop_use: config.local_host.desktop,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct HostsReply {
    /// `false` in the store build: the page explains instead of offering actions.
    pub supported: bool,
    /// This build's version; every satellite must run the same.
    pub app_version: &'static str,
    pub hosts: Vec<HostEntry>,
    pub local: LocalEntry,
    /// `dispatch.cores_per_worker`: a satellite's automatic maximum from the cores it reports.
    pub cores_per_worker: u32,
    /// Machines removed from the list that still hold this computer's setup or sign-ins: they
    /// drop them at their next contact (#1416).
    pub carry_leaving: Vec<crate::host_carry::CarryLeaving>,
}

pub(crate) fn ensure_supported() -> Result<(), CmdError> {
    if SUPPORTED {
        Ok(())
    } else {
        Err(error(
            "unsupported",
            "satellites need the direct build; the store build cannot run ssh",
        ))
    }
}

/// The configured satellites, without contacting them (fast).
#[tauri::command]
pub fn hosts_list(state: State<'_, AppState>) -> Result<HostsReply, CmdError> {
    let config = orchestration(&state)?;
    let mut checks = host_checks::load(state.dir());
    let mut desktop = gitoodo_core::desktop_rollout::load_records(state.dir());
    Ok(HostsReply {
        supported: SUPPORTED,
        app_version: gitoodo_core::version(),
        local: LocalEntry::of(&config),
        cores_per_worker: config.dispatch.cores_per_worker.max(1),
        carry_leaving: crate::host_carry::leaving(&config),
        hosts: config
            .hosts
            .into_iter()
            .map(|h| HostEntry {
                ssh: h.ssh,
                port: h.port,
                max_workers: h.max_workers,
                agents_off: agent_ids(&h.agents_off),
                login_transfer_off: agent_ids(&h.login_transfer_off),
                carry: h.carry,
                carry_prefer: h.carry_prefer,
                carry_off: h.carry_off,
                checked: checks.remove(&h.name),
                desktop: desktop.remove(&h.name),
                desktop_use: h.desktop,
                role: h.role,
                ci_runner: h.ci_runner,
                aliases: h.aliases,
                name: h.name,
            })
            .collect(),
    })
}

fn ssh_of(config: &Config, name: &str) -> Result<String, CmdError> {
    config
        .hosts
        .iter()
        .find(|h| h.name == name)
        .map(|h| h.ssh.clone())
        .ok_or_else(|| error("unknown_host", format!("unknown host {name}")))
}

/// How to reach a configured machine: its stored port and sign-in (#446).
fn link_of(config: &Config, name: &str) -> Result<Link, CmdError> {
    config
        .hosts
        .iter()
        .find(|h| h.name == name)
        .map(HostConfig::link)
        .ok_or_else(|| error("unknown_host", format!("unknown host {name}")))
}

/// Checks a saved machine's coding agents again (#957), the same check as the assistant's, and
/// keeps the result for the machine list. A shell that changed since (e.g. another
/// `DefaultShell` on Windows) is saved too, so later commands are written for it.
#[tauri::command]
pub async fn host_agents_check(state: State<'_, AppState>, name: String) -> Result<Seen, CmdError> {
    ensure_supported()?;
    let link = link_of(&orchestration(&state)?, &name)?;
    let report = machine_check(&Tools::from_env(), &link).await?;
    note_platform(&state, &name, &report.os)?;
    if report.shell != link.shell {
        let _guard = CONFIG_WRITE
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut config = orchestration(&state)?;
        if let Some(host) = config.hosts.iter_mut().find(|h| h.name == name) {
            host.shell = report.shell;
            config.save(state.dir()).map_err(CmdError::Store)?;
        }
    }
    Ok(host_checks::record(state.dir(), &name, report.agents)?)
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum SleepState {
    /// `wakeable`: a saved Wake-on-LAN plan exists, so "Wake now" can send a packet.
    Sleeping {
        wakeable: bool,
    },
    Waking,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum HostProbe {
    Sleep(SleepState),
    Checked(HostState),
}

const FLEET_SLEEP_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(3);

async fn fleet_sleep_within<F>(
    name: &str,
    limit: std::time::Duration,
    status: F,
) -> Option<gitoodo_core::dispatcher_rpc::HostSleep>
where
    F: std::future::Future<Output = Option<gitoodo_core::dispatcher_rpc::DispatcherStatus>>,
{
    tokio::time::timeout(limit, status)
        .await
        .ok()??
        .host_sleep
        .get(name)
        .copied()
}

async fn fleet_sleep(name: &str) -> Option<gitoodo_core::dispatcher_rpc::HostSleep> {
    fleet_sleep_within(
        name,
        FLEET_SLEEP_TIMEOUT,
        crate::dispatcher::current_status(),
    )
    .await
}

fn passive_probe_state(
    result: Result<
        gitoodo_core::satellite_client::HostFacts,
        gitoodo_core::satellite_client::PassiveFailure,
    >,
    is_test: bool,
    sleep: Option<gitoodo_core::dispatcher_rpc::HostSleep>,
) -> HostProbe {
    use gitoodo_core::satellite_client::HelloError;
    use gitoodo_core::ssh_failure::Cause;
    match result {
        Ok(facts) => HostProbe::Checked(HostState::from_handshake(Ok(facts))),
        // A test machine counts as asleep without a wake plan, but an unresolvable name only
        // where it resolved before: a new or mistyped name stays a connection error.
        Err(failure)
            if sleep.is_none()
                && match failure.error {
                    HelloError::Unreachable {
                        cause: Cause::NoAnswer,
                        ..
                    } => failure.wakeable || is_test,
                    HelloError::Unreachable {
                        cause: Cause::NameUnresolved,
                        ..
                    } => failure.wakeable || (is_test && failure.known_address),
                    _ => false,
                } =>
        {
            HostProbe::Sleep(SleepState::Sleeping {
                wakeable: failure.wakeable,
            })
        }
        Err(failure) => HostProbe::Checked(HostState::from_handshake(Err(failure.error))),
    }
}

/// Reads fleet sleep state, or checks the link without sending Wake-on-LAN.
#[tauri::command]
pub async fn host_probe(state: State<'_, AppState>, name: String) -> Result<HostProbe, CmdError> {
    ensure_supported()?;
    let config = orchestration(&state)?;
    let host = config
        .hosts
        .iter()
        .find(|h| h.name == name)
        .ok_or_else(|| error("unknown_host", format!("unknown host {name}")))?;
    let link = host.link();
    let is_test = host.is_test();
    let sleep = fleet_sleep(&name).await;
    if let Some(sleep) = sleep {
        if sleep.waking {
            return Ok(HostProbe::Sleep(SleepState::Waking));
        }
        if sleep.sleeping {
            return Ok(HostProbe::Sleep(SleepState::Sleeping {
                wakeable: sleep.wakeable,
            }));
        }
    }
    let found = passive_probe_state(
        gitoodo_core::satellite_client::handshake_passive(&Tools::from_env().ssh, &link)
            .await
            .map(|(_session, facts)| facts),
        is_test,
        sleep,
    );
    if let HostProbe::Checked(HostState::Online { os, .. }) = &found {
        note_platform(&state, &name, os)?;
    }
    Ok(found)
}

/// Explicit wake: join the fleet's wake round, or use the saved Wake-on-LAN link directly
/// when no dispatcher tracks this host.
#[tauri::command]
pub async fn hosts_wake(state: State<'_, AppState>, name: String) -> Result<HostProbe, CmdError> {
    ensure_supported()?;
    let link = link_of(&orchestration(&state)?, &name)?;
    if fleet_sleep(&name).await.is_some() {
        use gitoodo_core::dispatcher_rpc::{Request, socket_path};
        let socket = socket_path().map_err(|message| error("wake_failed", message))?;
        gitoodo_core::dispatcher_client::steer(
            &socket,
            &Request::WakeDesktop { host: name.clone() },
        )
        .await
        .map_err(|err| error("wake_failed", err.to_string()))?;
        return host_probe(state, name).await;
    }
    let found = probe_waking(&Tools::from_env(), &link).await;
    if let HostState::Online { os, .. } = &found {
        note_platform(&state, &name, os)?;
    }
    Ok(HostProbe::Checked(found))
}

/// Machines set up before their system was stored (#995) get it without anyone opening the
/// machine list: shortly after start every machine without a stored system is checked once, and
/// again every [`PLATFORM_RETRY`] while one of them is still unknown (an offline machine).
pub fn spawn_platform_fill<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    use tauri::Manager;
    if !SUPPORTED {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(PLATFORM_FIRST).await;
        loop {
            let Some(state) = app.try_state::<AppState>() else {
                return;
            };
            let Ok(config) = orchestration(&state) else {
                return;
            };
            let unknown = without_platform(&config);
            if unknown.is_empty() {
                return;
            }
            let tools = Tools::from_env();
            for host in unknown {
                if let Ok((_session, facts)) =
                    gitoodo_core::satellite_client::handshake_passive(&tools.ssh, &host.link())
                        .await
                    && facts.outdated.is_none()
                    && let Err(err) = note_platform(&state, &host.name, &facts.os)
                {
                    tracing::warn!(event = "hosts.platform_not_saved", host = %host.name, error = ?err, "the machine's system could not be saved");
                }
            }
            tokio::time::sleep(PLATFORM_RETRY).await;
        }
    });
}

/// Wait after start before the first fill, off the start-up path.
const PLATFORM_FIRST: std::time::Duration = std::time::Duration::from_secs(30);
/// Wait before checking machines whose system is still unknown again.
const PLATFORM_RETRY: std::time::Duration = std::time::Duration::from_secs(600);

/// The machines whose system is not stored yet.
fn without_platform(config: &Config) -> Vec<HostConfig> {
    config
        .hosts
        .iter()
        .filter(|h| h.platform.is_none())
        .cloned()
        .collect()
}

/// Saves the system a check of `name` reported when it differs from the stored one, so the
/// dispatcher knows the machine's platform while it is offline.
fn note_platform(state: &AppState, name: &str, os: &str) -> Result<(), CmdError> {
    let stored = orchestration(state)?;
    let Some(host) = stored.hosts.iter().find(|h| h.name == name) else {
        return Ok(());
    };
    if !host.clone().note_platform(os) {
        return Ok(());
    }
    let _guard = CONFIG_WRITE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    // Reload under the lock: the list may have changed while the machine was contacted.
    let mut config = orchestration(state)?;
    if let Some(host) = config.hosts.iter_mut().find(|h| h.name == name)
        && host.note_platform(os)
    {
        config.save(state.dir()).map_err(CmdError::Store)?;
    }
    Ok(())
}

/// Checks a new entry against the list (pure).
pub(crate) fn check_new(config: &Config, name: &str, ssh: &str) -> Result<(), CmdError> {
    validate_host_name(name).map_err(|m| error("invalid_name", m))?;
    validate_ssh_target(ssh).map_err(|m| error("invalid_target", m))?;
    if let Some(owner) = config.satellite_named(name) {
        return Err(error(
            "duplicate",
            if owner == name {
                format!("host {name} already exists")
            } else {
                format!("{name} is a former name of the remote machine {owner}")
            },
        ));
    }
    if config.names_this_machine(name) {
        return Err(error(
            "local_name",
            format!("{name} is this machine's name; rename this machine first"),
        ));
    }
    Ok(())
}

impl From<NameError> for CmdError {
    fn from(err: NameError) -> Self {
        error(err.reason(), err.message().to_owned())
    }
}

/// Changes one thing about this machine's names and saves (#750); returns the new state.
fn change_local(
    state: &AppState,
    change: impl FnOnce(&mut Config) -> Result<(), CmdError>,
) -> Result<LocalEntry, CmdError> {
    let _guard = CONFIG_WRITE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut config = orchestration(state)?;
    change(&mut config)?;
    config.save(state.dir()).map_err(CmdError::Store)?;
    Ok(LocalEntry::of(&config))
}

/// Renames this machine for `host:` labels; a satellite may not have the name.
#[tauri::command]
pub fn local_host_rename(state: State<'_, AppState>, name: String) -> Result<LocalEntry, CmdError> {
    change_local(&state, |c| Ok(c.set_local_name(&name)?))
}

/// Lets `host:<alias>` mean this machine too ("treat as this machine").
#[tauri::command]
pub fn local_host_alias_add(
    state: State<'_, AppState>,
    alias: String,
) -> Result<LocalEntry, CmdError> {
    change_local(&state, |c| {
        c.add_local_alias(&alias).map(|_| ()).map_err(Into::into)
    })
}

/// Drops an alias of this machine.
#[tauri::command]
pub fn local_host_alias_remove(
    state: State<'_, AppState>,
    alias: String,
) -> Result<LocalEntry, CmdError> {
    change_local(&state, |c| {
        c.remove_local_alias(&alias);
        Ok(())
    })
}

/// Sets the most workers a machine runs at once (#967): `local` for this machine, else a
/// satellite's name; `None` = automatic. Works in the store build too (no `ssh`). Returns the
/// stored value; the dispatcher reads it on its next round.
#[tauri::command]
pub fn host_max_workers_set(
    state: State<'_, AppState>,
    name: String,
    max: Option<u32>,
) -> Result<Option<u32>, CmdError> {
    let _guard = CONFIG_WRITE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut config = orchestration(&state)?;
    set_max_workers(&mut config, &name, max)?;
    config.save(state.dir()).map_err(CmdError::Store)?;
    Ok(config.host_max_workers(&name))
}

/// Sets how workers may use a machine's desktop for checks in native apps (#995): off, when
/// nobody worked there for a while, or always. `name` is a satellite's name or `local`. Returns
/// the stored value; new workers use it (running ones keep theirs). Works in the store build too.
#[tauri::command]
pub fn host_desktop_use_set(
    state: State<'_, AppState>,
    name: String,
    desktop: DesktopUse,
) -> Result<DesktopUse, CmdError> {
    let _guard = CONFIG_WRITE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut config = orchestration(&state)?;
    set_desktop_use(&mut config, &name, desktop)?;
    config.save(state.dir()).map_err(CmdError::Store)?;
    Ok(config.desktop_use(&name))
}

/// [`host_desktop_use_set`] without the file (pure), with named reasons.
fn set_desktop_use(config: &mut Config, name: &str, desktop: DesktopUse) -> Result<(), CmdError> {
    if name != LOCAL_ID {
        ssh_of(config, name)?;
    }
    config
        .set_desktop_use(name, desktop)
        .map_err(|m| error("invalid_desktop", m))
}

/// Makes a satellite a worker machine or a test machine. A test machine never runs an AI
/// worker, gets no sign-in or setup of this computer (what it holds is taken back at its next
/// contact), and its desktop stays free for workers' desktop checks ("any time" unless the user
/// chose otherwise). Returns the stored entry's role and desktop use; the dispatcher reads them on
/// its next round. Works in the store build too (no `ssh`).
#[tauri::command]
pub fn host_role_set(
    state: State<'_, AppState>,
    name: String,
    role: HostRole,
) -> Result<RoleReply, CmdError> {
    let _guard = CONFIG_WRITE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut config = orchestration(&state)?;
    let reply = set_role(&mut config, &name, role)?;
    config.save(state.dir()).map_err(CmdError::Store)?;
    Ok(reply)
}

/// What [`host_role_set`] stored.
#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct RoleReply {
    pub role: HostRole,
    pub desktop_use: DesktopUse,
}

/// [`host_role_set`] without the file (pure), with named reasons.
fn set_role(config: &mut Config, name: &str, role: HostRole) -> Result<RoleReply, CmdError> {
    ssh_of(config, name)?;
    config
        .set_host_role(name, role)
        .map_err(|m| error("unknown_host", m))?;
    Ok(RoleReply {
        role,
        desktop_use: config.desktop_use(name),
    })
}

/// Sets the coding agents switched off for a satellite (#957), by wire name; every other agent
/// that is ready there may run workers. Returns the stored list; the dispatcher reads it on its
/// next round. Works in the store build too (no `ssh`).
#[tauri::command]
pub fn host_agents_set(
    state: State<'_, AppState>,
    name: String,
    off: Vec<String>,
) -> Result<Vec<&'static str>, CmdError> {
    let _guard = CONFIG_WRITE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut config = orchestration(&state)?;
    set_agents_off(&mut config, &name, &off)?;
    config.save(state.dir()).map_err(CmdError::Store)?;
    Ok(config
        .hosts
        .iter()
        .find(|h| h.name == name)
        .map(|h| agent_ids(&h.agents_off))
        .unwrap_or_default())
}

/// [`host_agents_set`] without the file (pure), with named reasons.
fn set_agents_off(config: &mut Config, name: &str, off: &[String]) -> Result<(), CmdError> {
    ssh_of(config, name)?;
    let off = off
        .iter()
        .map(|id| {
            Agent::parse(id)
                .map(Agent::kind)
                .ok_or_else(|| error("invalid_agent", format!("unknown coding agent {id}")))
        })
        .collect::<Result<Vec<_>, _>>()?;
    config
        .set_host_agents_off(name, off)
        .map_err(|m| error("unknown_host", m))
}

/// Switches whether worker machine `name` uses this computer's sign-in of `agent` (#1259),
/// under the config-write lock; returns the stored state.
pub(crate) fn set_login_transfer(
    state: &AppState,
    name: &str,
    agent: gitoodo_core::agent::AgentKind,
    on: bool,
) -> Result<bool, CmdError> {
    let _guard = CONFIG_WRITE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut config = orchestration(state)?;
    ssh_of(&config, name)?;
    let mut off = config
        .hosts
        .iter()
        .find(|h| h.name == name)
        .map(|h| h.login_transfer_off.clone())
        .unwrap_or_default();
    off.retain(|a| *a != agent);
    if !on {
        off.push(agent);
    }
    config
        .set_host_login_transfer_off(name, off)
        .map_err(|m| error("unknown_host", m))?;
    config.save(state.dir()).map_err(CmdError::Store)?;
    Ok(config.host_transfers_login(name, agent))
}

/// [`host_max_workers_set`] without the file (pure), with named reasons.
fn set_max_workers(config: &mut Config, name: &str, max: Option<u32>) -> Result<(), CmdError> {
    if name != LOCAL_ID {
        ssh_of(config, name)?;
    }
    config
        .set_host_max_workers(name, max)
        .map_err(|m| error("invalid_max", m))
}

/// Writes this machine's default name into `orchestration.json` once (#750) and moves the former
/// single worker program to Claude Code's own path (#963), at start-up, under the config-write lock.
pub(crate) fn migrate_local_name(dir: &std::path::Path) {
    let _guard = CONFIG_WRITE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Err(err) = Config::migrate_file(dir) {
        tracing::warn!(event = "local_host_migration", "not migrated: {err}");
    }
}

/// `host:` labels on open issues of the enabled repos that name no host, with counts (#750).
#[tauri::command]
pub async fn host_labels_scan(
    state: State<'_, AppState>,
) -> Result<Vec<UnknownHostLabel>, CmdError> {
    let model = crate::orchestrator::orchestrator_read_model().await?;
    Ok(host_labels::scan(&model, &orchestration(&state)?))
}

/// Removes an unknown `host:` label from every open issue of the enabled repos that carries it,
/// after the user confirmed the count; one forge call per issue. A label that names a host by
/// now is left alone.
#[tauri::command]
pub async fn host_label_remove(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    hub: State<'_, SyncHub>,
    label: String,
) -> Result<Removal, CmdError> {
    let model = crate::orchestrator::orchestrator_read_model().await?;
    let issues = host_labels::issues_with(&model, &orchestration(&state)?, &label);
    let mut adapters: BTreeMap<String, Box<dyn ForgeAdapter>> = BTreeMap::new();
    for issue in &issues {
        if !adapters.contains_key(&issue.account_id)
            && let Ok(adapter) = adapter_of(&accounts, &state, &issue.account_id)
        {
            adapters.insert(issue.account_id.clone(), adapter);
        }
    }
    let out = host_labels::remove(&issues, &label, |account| {
        adapters.get(account).map(AsRef::as_ref)
    })
    .await;
    for account in adapters.keys() {
        hub.wake(account);
    }
    // The classifier's read model still lists the label until its next poll; ask for one now so
    // the unknown-label list and the waits catch up. A classifier that is not running needs none.
    if out.removed > 0 {
        let _ = gitoodo_core::service_rpc::poll_now().await;
    }
    Ok(out)
}

/// Turns a state that is not online into the named error of an add (pure).
fn require_online(state: HostState) -> Result<HostState, CmdError> {
    match state {
        HostState::Online { .. } => Ok(state),
        HostState::VersionMismatch { message, .. } => Err(error("version_mismatch", message)),
        HostState::Unreachable { message, .. } => Err(error("unreachable", message)),
        HostState::Protocol { message } => Err(error("protocol", message)),
        HostState::Missing { message } => Err(error("missing", message)),
    }
}

/// The state after an install: online, or updated while the service there waits for its running
/// workers to end (it takes up the new build by itself); anything else is the named error.
fn installed_state(state: HostState) -> Result<HostState, CmdError> {
    match state {
        HostState::VersionMismatch { updating: true, .. } => Ok(state),
        other => require_online(other),
    }
}

/// This build's CLI, which is what gets copied; it must be the app's version.
fn local_cli() -> Result<std::path::PathBuf, CmdError> {
    let cli = crate::orchestrator::cli().map_err(|e| error("cli_missing", e.to_string()))?;
    let app = gitoodo_core::version();
    match gitoodo_core::cli_install::installed_version(&cli) {
        Some(v) if v == app => Ok(cli),
        found => Err(error(
            "cli_version",
            format!(
                "{} is version {}, the app is {app}; update the CLI first",
                cli.display(),
                found.as_deref().unwrap_or("unknown")
            ),
        )),
    }
}

/// Adds a satellite. With `install`, this build is copied there first. The host is saved only
/// when it answers with the same version, as `gitoodo host add` does.
#[tauri::command]
pub async fn host_add(
    state: State<'_, AppState>,
    name: String,
    ssh: String,
    install_first: bool,
) -> Result<HostState, CmdError> {
    ensure_supported()?;
    let name = normalize_host_name(&name);
    let ssh = ssh.trim().to_owned();
    check_new(&orchestration(&state)?, &name, &ssh)?;
    let link = Link::key(&ssh);
    let tools = Tools::from_env();
    let found = if install_first {
        install(&tools, &link, &local_cli()?).await?
    } else {
        probe(&tools, &link).await
    };
    let found = require_online(found)?;
    let _guard = CONFIG_WRITE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    // Reload: the list may have changed while the host was contacted.
    let mut config = orchestration(&state)?;
    check_new(&config, &name, &ssh)?;
    let mut host = HostConfig {
        name,
        ssh,
        ..HostConfig::default()
    };
    if let HostState::Online { os, .. } = &found {
        host.note_platform(os);
    }
    config.hosts.push(host);
    config.save(state.dir()).map_err(CmdError::Store)?;
    Ok(found)
}

/// Points a saved machine to another SSH target and port (#2550) without removing it: the name
/// and every other setting stay. The new target is checked like a new machine (it must answer
/// with the version of this build), then saved under the config-write lock; the dispatcher
/// takes it over on its next reread without a restart.
#[tauri::command]
pub async fn host_target_set(
    state: State<'_, AppState>,
    name: String,
    ssh: String,
    port: Option<u16>,
) -> Result<HostState, CmdError> {
    ensure_supported()?;
    let ssh = ssh.trim().to_owned();
    let mut probe_config = orchestration(&state)?;
    set_target(&mut probe_config, &name, &ssh, port)?;
    let link = link_of(&probe_config, &name)?;
    let found = require_online(probe(&Tools::from_env(), &link).await)?;
    let _guard = CONFIG_WRITE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    // Reload: the list may have changed while the machine was contacted.
    let mut config = orchestration(&state)?;
    set_target(&mut config, &name, &ssh, port)?;
    if let HostState::Online { os, .. } = &found
        && let Some(host) = config.hosts.iter_mut().find(|h| h.name == name)
    {
        host.note_platform(os);
    }
    config.save(state.dir()).map_err(CmdError::Store)?;
    Ok(found)
}

/// Renames a saved machine (#2549, #2551): its name for `host:` labels, the list and the log.
/// The SSH target and every setting stay; the former name stays an alias while open issues
/// carry `host:<former name>` ([`host_alias_labels`] drops it after). Under the config-write
/// lock in one step: the entry, its kept password in the keychain, the last check and the
/// desktop rollout. A worker running there goes on: the dispatcher keeps the workers of a
/// machine it no longer knows by name claimed until it reads the new name. Returns the stored
/// name.
#[tauri::command]
pub fn host_rename(
    state: State<'_, AppState>,
    name: String,
    new_name: String,
) -> Result<String, CmdError> {
    let _guard = CONFIG_WRITE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut config = orchestration(&state)?;
    rename(
        &mut config,
        state.dir(),
        &name,
        &new_name,
        &crate::keychain::store(),
    )
}

/// [`host_rename`] with the loaded config and the keychain given (testable). The password is
/// copied before the config is saved and the old entry deleted only after, so a failure at any
/// step leaves a machine that still signs in.
fn rename(
    config: &mut Config,
    dir: &std::path::Path,
    old: &str,
    new: &str,
    secrets: &dyn gitoodo_core::secrets::SecretStore,
) -> Result<String, CmdError> {
    use gitoodo_core::remote_machine::password_account;
    let password = config.hosts.iter().any(|h| h.name == old && h.password);
    let new = config
        .rename_host(old, new)
        .map_err(|e| error(e.reason(), e.message().to_owned()))?;
    if new == old {
        return Ok(new);
    }
    let kept = if password {
        secrets
            .get(&password_account(old))
            .map_err(|e| CmdError::Keychain(e.to_string()))?
    } else {
        None
    };
    if let Some(kept) = &kept {
        secrets
            .set(&password_account(&new), kept)
            .map_err(|e| CmdError::Keychain(e.to_string()))?;
    }
    if let Err(err) = config.save(dir) {
        if kept.is_some() {
            let _ = secrets.delete(&password_account(&new));
        }
        return Err(CmdError::Store(err));
    }
    if kept.is_some()
        && let Err(err) = secrets.delete(&password_account(old))
    {
        tracing::warn!(
            event = "host_rename",
            "old password entry not removed: {err}"
        );
    }
    if let Err(err) = gitoodo_core::orchestration::host_rename::move_records(dir, old, &new) {
        tracing::warn!(event = "host_rename", "records not moved: {err}");
    }
    tracing::info!(event = "host_renamed", from = %old, to = %new, "worker machine renamed");
    Ok(new)
}

/// Former names of worker machines that open issues still carry as `host:` labels (#2551), for
/// the offer to move the labels to the new name. A former name no open issue carries any more
/// is dropped here, so it goes once its issues are done (only after a poll, before one nothing
/// is known).
#[tauri::command]
pub async fn host_alias_labels(
    state: State<'_, AppState>,
) -> Result<Vec<host_labels::AliasLabel>, CmdError> {
    let model = crate::orchestrator::orchestrator_read_model().await?;
    let config = orchestration(&state)?;
    if config.hosts.iter().any(|h| {
        h.aliases
            .iter()
            .any(|a| !host_labels::alias_in_use(&model, a))
    }) {
        let _guard = CONFIG_WRITE
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut config = orchestration(&state)?;
        let dropped = config.drop_unused_host_aliases(|a| host_labels::alias_in_use(&model, a));
        if !dropped.is_empty() {
            config.save(state.dir()).map_err(CmdError::Store)?;
            for (host, alias) in dropped {
                tracing::info!(event = "host_alias_dropped", host = %host, alias = %alias, "no open issue uses the former name any more");
            }
        }
    }
    Ok(host_labels::alias_labels(&model, &orchestration(&state)?))
}

/// Moves the open issues labelled with a machine's former name (`label`, e.g. `host:alt`) to its
/// name now (#2551), one forge call per issue; the former name then goes with the next
/// [`host_alias_labels`]. An issue whose new label could not be set keeps the old one.
#[tauri::command]
pub async fn host_alias_relabel(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    hub: State<'_, SyncHub>,
    label: String,
) -> Result<Removal, CmdError> {
    let model = crate::orchestrator::orchestrator_read_model().await?;
    let Some((host, issues)) = host_labels::alias_issues(&model, &orchestration(&state)?, &label)
    else {
        return Ok(Removal::default());
    };
    let mut adapters: BTreeMap<String, Box<dyn ForgeAdapter>> = BTreeMap::new();
    for issue in &issues {
        if !adapters.contains_key(&issue.account_id)
            && let Ok(adapter) = adapter_of(&accounts, &state, &issue.account_id)
        {
            adapters.insert(issue.account_id.clone(), adapter);
        }
    }
    let out = host_labels::relabel(&issues, &label, &format!("host:{host}"), |account| {
        adapters.get(account).map(AsRef::as_ref)
    })
    .await;
    for account in adapters.keys() {
        hub.wake(account);
    }
    if out.removed > 0 {
        let _ = gitoodo_core::service_rpc::poll_now().await;
    }
    Ok(out)
}

/// [`host_target_set`] without the machine and the file (pure), with named reasons.
fn set_target(
    config: &mut Config,
    name: &str,
    ssh: &str,
    port: Option<u16>,
) -> Result<(), CmdError> {
    ssh_of(config, name)?;
    validate_ssh_target(ssh).map_err(|m| error("invalid_target", m))?;
    if port == Some(0) {
        return Err(error(
            "invalid_port",
            "ssh port must be between 1 and 65535",
        ));
    }
    config
        .set_host_target(name, ssh, port)
        .map_err(|m| error("invalid_target", m))
}

/// Which Gitoodo version a configured machine has and where an update would come from (#441).
#[tauri::command]
pub async fn host_version(
    state: State<'_, AppState>,
    name: String,
) -> Result<VersionReport, CmdError> {
    ensure_supported()?;
    let link = link_of(&orchestration(&state)?, &name)?;
    Ok(check(&Tools::from_env(), &link).await?)
}

/// Sets up the assistants, the skills and Agent Desktop on a configured machine with the local
/// sign-ins (#995); `name` must run this app's Gitoodo version. Records the result for the
/// machine list, so an automatic run's failure is visible there.
pub(crate) async fn provision_host(
    state: &AppState,
    name: &str,
) -> Result<gitoodo_core::worker_setup::Report, CmdError> {
    let config = orchestration(state)?;
    let link = link_of(&config, name)?;
    let host = config
        .hosts
        .iter()
        .find(|host| host.name == name)
        .ok_or_else(|| error("unknown_host", "Worker computer is no longer configured"))?;
    // OpenCode and Pi are found there, never installed (#1821): their models and providers are
    // the person's own setup on that machine.
    let agents: Vec<_> = Agent::ALL
        .into_iter()
        .filter(|agent| host.allows(agent.kind()) && agent.kind().reports_usage())
        .collect();
    let tools = Tools::from_env();
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    let records = gitoodo_core::desktop_rollout::load_records(state.dir());
    let result = async {
        if !agents.is_empty() {
            let destination = check(&tools, &link).await?;
            gitoodo_core::worker_setup::validate_destination(&destination.system, &agents)?;
        }
        // A test machine gets Agent Desktop only: no agent, no agent skills.
        let skills = if host.is_test() {
            Vec::new()
        } else {
            crate::skill_catalog::worker_packages()
        };
        let prepared = gitoodo_core::worker_setup::prepare(&agents, skills)?;
        gitoodo_core::worker_setup::provision(&tools, &link, prepared).await
    }
    .await;
    let record = match &result {
        Ok(report) => gitoodo_core::desktop_rollout::HostRecord::of_report(report, now),
        Err(e) => gitoodo_core::desktop_rollout::HostRecord::failed(
            records.get(name),
            e.message.clone(),
            now,
        ),
    };
    if let Err(err) = gitoodo_core::desktop_rollout::save_record(state.dir(), name, Some(record)) {
        tracing::warn!(event = "desktop_rollout", "not recorded: {err}");
    }
    Ok(result?)
}

/// Installs or updates Gitoodo on a configured machine to this app's version (#441): a verified
/// copy of this build for the same system, else the matching release build. Reports the state
/// afterwards; a state other than online means the copy is in place but the check failed.
#[tauri::command]
pub async fn host_install(state: State<'_, AppState>, name: String) -> Result<HostState, CmdError> {
    ensure_supported()?;
    let link = link_of(&orchestration(&state)?, &name)?;
    let tools = Tools::from_env();
    let cli = local_cli()?;
    let before = orchestration(&state)?
        .hosts
        .iter()
        .any(|host| host.name == name && host.setup_pending);
    set_setup_pending(&state, &name, true)?;
    let outcome = async {
        let installed =
            installed_state(update(&tools, &link, Some(&cli), RELEASE_DOWNLOAD).await?)?;
        let report = provision_host(&state, &name).await?;
        Ok::<_, CmdError>((installed, report))
    }
    .await;
    // A failed attempt leaves the computer as it was; the satellite works for every part that is
    // ready, and what is left is named, never hidden.
    set_setup_pending(&state, &name, outcome.is_err() && before)?;
    let (installed, report) = outcome?;
    if let HostState::Online { os, .. } = &installed {
        note_platform(&state, &name, os)?;
    }
    if !report.complete() {
        let permission =
            gitoodo_core::desktop_rollout::HostRecord::of_report(&report, 0).needs_permission;
        return Err(error(
            if permission {
                "desktop_permission"
            } else {
                "setup_incomplete"
            },
            report.summary(),
        ));
    }
    Ok(installed)
}

/// Agent Desktop's permission state on a worker computer, as its workers see it. With `request`,
/// the computer opens its own settings with a guide so the person there can approve (#995).
#[tauri::command]
pub async fn host_desktop_permissions(
    state: State<'_, AppState>,
    name: String,
    request: bool,
) -> Result<Vec<gitoodo_core::agent_desktop::Permission>, CmdError> {
    ensure_supported()?;
    let link = link_of(&orchestration(&state)?, &name)?;
    let permissions =
        gitoodo_core::worker_setup::remote_permissions(&Tools::from_env(), &link, request).await?;
    // The machine list follows what the check found: approved there, revoked there, or still open.
    let mut records = gitoodo_core::desktop_rollout::load_records(state.dir());
    if let Some(record) = records.remove(&name)
        && let Some(updated) =
            gitoodo_core::desktop_rollout::with_permissions(&record, &permissions)
        && let Err(err) =
            gitoodo_core::desktop_rollout::save_record(state.dir(), &name, Some(updated))
    {
        tracing::warn!(event = "desktop_rollout", "not recorded: {err}");
    }
    Ok(permissions)
}

fn set_setup_pending(state: &AppState, name: &str, pending: bool) -> Result<(), CmdError> {
    let _guard = CONFIG_WRITE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut config = orchestration(state)?;
    let host = config
        .hosts
        .iter_mut()
        .find(|host| host.name == name)
        .ok_or_else(|| error("unknown_host", "Worker computer is no longer configured"))?;
    host.setup_pending = pending;
    config.save(state.dir()).map_err(CmdError::Store)
}

/// Removes a satellite from the list. Nothing else changes on the host, except that what this
/// computer carried there and the sign-ins it handed it are dropped (`host_carry::drop_on`).
#[tauri::command]
pub fn host_remove(state: State<'_, AppState>, name: String) -> Result<(), CmdError> {
    let _guard = CONFIG_WRITE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut config = orchestration(&state)?;
    let removed = config
        .hosts
        .iter()
        .find(|h| h.name == name)
        .cloned()
        .ok_or_else(|| error("unknown_host", format!("unknown host {name}")))?;
    config.hosts.retain(|h| h.name != name);
    config.save(state.dir()).map_err(CmdError::Store)?;
    // The last check belongs to the machine; a stale one would greet a new machine of that name.
    if let Err(err) = host_checks::forget(state.dir(), &name) {
        tracing::warn!(event = "host_check_forget", "not removed: {err}");
    }
    if let Err(err) = gitoodo_core::desktop_rollout::save_record(state.dir(), &name, None) {
        tracing::warn!(event = "desktop_rollout", "not removed: {err}");
    }
    // What this computer carried there goes with it, now or at the machine's next contact.
    if SUPPORTED {
        crate::host_carry::drop_on(&removed);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #2549: a rename moves the kept password and the records and keeps every setting.
    #[test]
    fn a_rename_moves_the_password_and_the_records() {
        use gitoodo_core::remote_machine::password_account;
        use gitoodo_core::secrets::{MemoryStore, SecretStore, Token};
        let dir = tempfile::tempdir().unwrap();
        let mut config = Config::default();
        config.local_host.name = Some("studio".into());
        config.hosts.push(HostConfig {
            name: "alt".into(),
            ssh: "me@alt".into(),
            password: true,
            max_workers: Some(2),
            ..Default::default()
        });
        config.save(dir.path()).unwrap();
        host_checks::record(dir.path(), "alt", Vec::new()).unwrap();
        let secrets = MemoryStore::new();
        secrets
            .set(&password_account("alt"), &Token::new("pw"))
            .unwrap();
        assert_eq!(
            rename(&mut config, dir.path(), "alt", "Air", &secrets).unwrap(),
            "air"
        );
        let saved = Config::load(dir.path()).unwrap();
        assert_eq!(saved.hosts[0].name, "air");
        assert_eq!(saved.hosts[0].ssh, "me@alt");
        assert_eq!(saved.hosts[0].max_workers, Some(2));
        assert_eq!(saved.host_aliases("air"), vec!["alt".to_owned()]);
        assert_eq!(
            secrets
                .get(&password_account("air"))
                .unwrap()
                .map(|t| t.expose().to_owned()),
            Some("pw".to_owned())
        );
        assert!(secrets.get(&password_account("alt")).unwrap().is_none());
        assert!(host_checks::load(dir.path()).contains_key("air"));

        let err = rename(&mut config, dir.path(), "air", "studio", &secrets).unwrap_err();
        assert!(matches!(
            err,
            CmdError::Host {
                reason: "local_name",
                ..
            }
        ));
        assert_eq!(Config::load(dir.path()).unwrap().hosts[0].name, "air");
    }

    /// #995: only machines without a stored system are checked in the background.
    #[test]
    fn only_machines_without_a_stored_system_are_filled_in() {
        let mut config = Config::default();
        for (name, platform) in [("hp", Some("windows")), ("mac", None)] {
            config.hosts.push(HostConfig {
                name: name.to_owned(),
                ssh: format!("u@{name}"),
                platform: platform.map(str::to_owned),
                ..Default::default()
            });
        }
        let names: Vec<String> = without_platform(&config)
            .into_iter()
            .map(|h| h.name)
            .collect();
        assert_eq!(names, ["mac"]);
    }
    use gitoodo_core::satellite_host::HostErrorKind;

    fn reason(err: &CmdError) -> String {
        serde_json::to_value(err).unwrap()["reason"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    #[test]
    fn new_entries_are_checked_with_named_reasons() {
        let mut config = Config::default();
        config.hosts.push(HostConfig {
            name: "box".into(),
            ssh: "me@box".into(),
            ..HostConfig::default()
        });
        assert!(check_new(&config, "build", "me@build").is_ok());
        assert_eq!(
            reason(&check_new(&config, "box", "me@other").unwrap_err()),
            "duplicate"
        );
        assert_eq!(
            reason(&check_new(&config, "local", "me@other").unwrap_err()),
            "invalid_name"
        );
        config.local_host.name = Some("mac".into());
        config.add_local_alias("studio").unwrap();
        for taken in ["mac", "studio"] {
            assert_eq!(
                reason(&check_new(&config, taken, "me@other").unwrap_err()),
                "local_name",
                "{taken}"
            );
        }
        assert_eq!(
            reason(&config.set_local_name("box").unwrap_err().into()),
            "duplicate"
        );
        assert_eq!(
            reason(&check_new(&config, "b2", "-oProxyCommand=x").unwrap_err()),
            "invalid_target"
        );
        assert_eq!(
            reason(&ssh_of(&config, "nope").unwrap_err()),
            "unknown_host"
        );
        assert_eq!(ssh_of(&config, "box").unwrap(), "me@box");
    }

    #[test]
    fn desktop_use_is_set_per_machine_with_named_reasons() {
        let mut config = Config::default();
        config.hosts.push(HostConfig {
            name: "box".into(),
            ssh: "me@box".into(),
            ..HostConfig::default()
        });
        set_desktop_use(&mut config, "box", DesktopUse::Always).unwrap();
        set_desktop_use(&mut config, LOCAL_ID, DesktopUse::Off).unwrap();
        assert_eq!(config.desktop_use("box"), DesktopUse::Always);
        assert_eq!(config.desktop_use(LOCAL_ID), DesktopUse::Off);
        assert_eq!(LocalEntry::of(&config).desktop_use, DesktopUse::Off);
        let odd = DesktopUse::WhenIdle { idle_seconds: 1 };
        assert_eq!(
            reason(&set_desktop_use(&mut config, "box", odd).unwrap_err()),
            "invalid_desktop"
        );
        assert_eq!(
            reason(&set_desktop_use(&mut config, "nope", DesktopUse::Off).unwrap_err()),
            "unknown_host"
        );
        assert_eq!(config.desktop_use("box"), DesktopUse::Always);
    }

    #[test]
    fn worker_maximums_are_set_per_machine_with_named_reasons() {
        let mut config = Config::default();
        config.hosts.push(HostConfig {
            name: "box".into(),
            ssh: "me@box".into(),
            ..HostConfig::default()
        });
        set_max_workers(&mut config, "box", Some(2)).unwrap();
        set_max_workers(&mut config, LOCAL_ID, Some(1)).unwrap();
        assert_eq!(config.host_max_workers("box"), Some(2));
        assert_eq!(LocalEntry::of(&config).max_workers, Some(1));
        assert!(LocalEntry::of(&config).auto_workers >= 1);
        assert_eq!(
            reason(&set_max_workers(&mut config, "box", Some(0)).unwrap_err()),
            "invalid_max"
        );
        assert_eq!(
            reason(&set_max_workers(&mut config, "nope", Some(1)).unwrap_err()),
            "unknown_host"
        );
        set_max_workers(&mut config, "box", None).unwrap();
        assert_eq!(config.host_max_workers("box"), None);
    }

    /// #2550: a machine's target is replaced alone; bad ones are refused with named reasons and
    /// change nothing.
    #[test]
    fn a_machines_target_is_replaced_with_named_reasons() {
        let mut config = Config::default();
        config.hosts.push(HostConfig {
            name: "box".into(),
            ssh: "me@box".into(),
            max_workers: Some(2),
            ..HostConfig::default()
        });
        set_target(&mut config, "box", "me@new", Some(2200)).unwrap();
        assert_eq!(
            (
                config.hosts[0].ssh.as_str(),
                config.hosts[0].port,
                config.hosts[0].max_workers
            ),
            ("me@new", Some(2200), Some(2))
        );
        let before = config.hosts.clone();
        for (name, ssh, port, why) in [
            ("box", "", None, "invalid_target"),
            ("box", "-x", None, "invalid_target"),
            ("box", "me@new", Some(0), "invalid_port"),
            ("nope", "me@new", None, "unknown_host"),
        ] {
            assert_eq!(
                reason(&set_target(&mut config, name, ssh, port).unwrap_err()),
                why
            );
            assert_eq!(config.hosts, before);
        }
    }

    /// A machine becomes a test machine and back: no agent while it is one, its default desktop
    /// use turns into "any time" and stays when it is a worker machine again.
    #[test]
    fn the_role_switches_with_named_reasons() {
        let mut config = Config::default();
        config.hosts.push(HostConfig {
            name: "box".into(),
            ssh: "me@box".into(),
            ..HostConfig::default()
        });
        let made = set_role(&mut config, "box", HostRole::Test).unwrap();
        assert_eq!(made.role, HostRole::Test);
        assert_eq!(made.desktop_use, DesktopUse::Always);
        assert!(!config.host_allows_agent("box", gitoodo_core::agent::AgentKind::ClaudeCode));
        assert_eq!(
            reason(&set_role(&mut config, "nope", HostRole::Test).unwrap_err()),
            "unknown_host"
        );
        set_role(&mut config, "box", HostRole::Worker).unwrap();
        assert!(config.host_allows_agent("box", gitoodo_core::agent::AgentKind::ClaudeCode));
        assert_eq!(config.desktop_use("box"), DesktopUse::Always, "kept");
    }

    /// #957: agents are switched off per machine by wire name; unknown names and machines are
    /// refused with named reasons.
    #[test]
    fn agents_are_switched_off_per_machine_with_named_reasons() {
        let mut config = Config::default();
        config.hosts.push(HostConfig {
            name: "box".into(),
            ssh: "me@box".into(),
            ..HostConfig::default()
        });
        set_agents_off(&mut config, "box", &["codex".into()]).unwrap();
        assert_eq!(agent_ids(&config.hosts[0].agents_off), ["codex"]);
        assert!(!config.host_allows_agent("box", gitoodo_core::agent::AgentKind::Codex));
        assert_eq!(
            reason(&set_agents_off(&mut config, "box", &["nope".into()]).unwrap_err()),
            "invalid_agent"
        );
        assert_eq!(agent_ids(&config.hosts[0].agents_off), ["codex"]);
        assert_eq!(
            reason(&set_agents_off(&mut config, "nope", &[]).unwrap_err()),
            "unknown_host"
        );
        set_agents_off(&mut config, "box", &[]).unwrap();
        assert!(config.hosts[0].agents_off.is_empty());
    }

    #[test]
    fn states_and_install_failures_become_host_errors() {
        let online = HostState::Online {
            version: "1".into(),
            os: "linux".into(),
            cores: 4,
            free_memory_mb: 1,
            workers: 0,
            commit: None,
        };
        assert!(require_online(online.clone()).is_ok());
        assert!(installed_state(online).is_ok());
        // Updated while workers run there: the install succeeded, the service follows by itself.
        let waiting = HostState::VersionMismatch {
            version: "0".into(),
            message: "m".into(),
            updating: true,
            facts: None,
        };
        assert!(installed_state(waiting.clone()).is_ok());
        assert!(require_online(waiting).is_err());
        let cases = [
            (
                HostState::VersionMismatch {
                    version: "0".into(),
                    message: "m".into(),
                    updating: false,
                    facts: None,
                },
                "version_mismatch",
            ),
            (
                HostState::Unreachable {
                    message: "m".into(),
                    cause: None,
                },
                "unreachable",
            ),
            (
                HostState::Protocol {
                    message: "m".into(),
                },
                "protocol",
            ),
        ];
        for (state, want) in cases {
            let err = require_online(state).unwrap_err();
            let wire = serde_json::to_value(&err).unwrap();
            assert_eq!(wire["kind"], "host");
            assert_eq!(wire["reason"], want);
            assert_eq!(wire["message"], "m");
        }
        let err: CmdError = HostError {
            kind: HostErrorKind::ChecksumMismatch,
            message: "differs".into(),
        }
        .into();
        assert_eq!(reason(&err), "checksum_mismatch");
    }

    #[test]
    fn passive_probe_treats_unanswered_test_machines_as_sleeping_without_dispatcher() {
        use gitoodo_core::satellite_client::{HelloError, PassiveFailure};
        use gitoodo_core::ssh_failure::Cause;

        let failure = |cause: Cause, wakeable: bool, known_address: bool| {
            Err(PassiveFailure {
                error: HelloError::Unreachable {
                    cause,
                    message: "offline".into(),
                },
                wakeable,
                known_address,
            })
        };
        assert_eq!(
            passive_probe_state(failure(Cause::NoAnswer, false, false), true, None),
            HostProbe::Sleep(SleepState::Sleeping { wakeable: false })
        );
        assert_eq!(
            passive_probe_state(failure(Cause::NoAnswer, true, false), false, None),
            HostProbe::Sleep(SleepState::Sleeping { wakeable: true })
        );
        assert_eq!(
            passive_probe_state(failure(Cause::NameUnresolved, false, true), true, None),
            HostProbe::Sleep(SleepState::Sleeping { wakeable: false })
        );
        assert!(matches!(
            passive_probe_state(failure(Cause::NameUnresolved, false, false), true, None),
            HostProbe::Checked(HostState::Unreachable {
                cause: Some(Cause::NameUnresolved),
                ..
            })
        ));
        for cause in [Cause::NoAnswer, Cause::NameUnresolved] {
            assert!(matches!(
                passive_probe_state(failure(cause, false, false), false, None),
                HostProbe::Checked(HostState::Unreachable { .. })
            ));
        }
        assert!(matches!(
            passive_probe_state(failure(Cause::LoginRefused, false, false), true, None),
            HostProbe::Checked(HostState::Unreachable {
                cause: Some(Cause::LoginRefused),
                ..
            })
        ));
    }

    #[tokio::test]
    async fn a_hanging_dispatcher_does_not_block_fleet_sleep() {
        let sleep = fleet_sleep_within(
            "lab",
            std::time::Duration::from_millis(20),
            std::future::pending::<Option<gitoodo_core::dispatcher_rpc::DispatcherStatus>>(),
        )
        .await;
        assert_eq!(sleep, None);
    }
}
