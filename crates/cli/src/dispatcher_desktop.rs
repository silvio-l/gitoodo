//! Desktop tests on another machine (`gitoodo_core::desktop_move`): a worker here that waits too
//! long for a test desktop moves once to another machine whose desktop of that system is free,
//! and an issue whose run needed a desktop starts next time where a desktop is free.
//!
//! The look at another machine's desktop is `gitoodo desktop-turn --remote` with `probe` over
//! the same SSH sign-in the worker would use; it runs in the background and takes nothing there.

use super::{Dispatcher, LOCAL, Meta, commit_wip, now_secs};
use crate::pty_host::SpawnSpec;
use gitoodo_core::agent::AgentKind;
use gitoodo_core::desktop_move::{self as moving, Choice, Elsewhere, Needs, OtherDesktop};
use gitoodo_core::desktop_turn::{self as turn, Desktop, RemoteRequest, Turn};
use gitoodo_core::logging::run::End;
use gitoodo_core::orchestration::config::Config;
use gitoodo_core::orchestration::dispatch::fault::FaultKind;
use gitoodo_core::orchestration::dispatch::host::{Constraint, HostCandidate, Limits, names_host};
use gitoodo_core::orchestration::dispatch::lease::issue_key;
use gitoodo_core::orchestration::dispatch::pool::Rotation;
use gitoodo_core::orchestration::dispatch::satellite::Link;
use gitoodo_core::orchestration::dispatch::worktree;
use gitoodo_core::orchestration::read_model::ReadModel;
use gitoodo_core::service_rpc::Flag;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

/// How long one look at another machine's desktop may take.
const PROBE_TIMEOUT: Duration = Duration::from_secs(20);

/// The dispatcher's memory for desktop moves; in memory, except the remembered needs.
#[derive(Default)]
pub(super) struct State {
    /// The last look at each machine's desktop: when, and whether a turn would be granted.
    probes: Arc<Mutex<BTreeMap<String, (i64, bool)>>>,
    /// Machines whose desktop is being looked at.
    probing: Arc<Mutex<BTreeSet<String>>>,
    /// Runs (by run ID) that were moved or are being moved: at most one move per run.
    moved: Mutex<HashSet<String>>,
    /// Issue keys and when the last look found no other machine.
    pub(super) looked: Mutex<HashMap<String, i64>>,
    /// Issues whose run waited for a desktop, loaded on first use.
    needs: Mutex<Option<Needs>>,
    /// Issues held because every desktop of their system waits for a permission (logged once).
    held: Mutex<HashSet<String>>,
    /// Worker computers and when their Windows session was last checked from here.
    sessions: Arc<Mutex<BTreeMap<String, i64>>>,
}

impl State {
    fn probe(&self, name: &str, now: i64) -> Option<bool> {
        self.probes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(name)
            .filter(|(at, _)| now - at <= moving::PROBE_FRESH_SECS)
            .map(|(_, free)| *free)
    }

    /// Notes that run `run_id` is moved; `false` when it was already (at most one move a run).
    pub(super) fn claim_move(&self, run_id: &str) -> bool {
        self.moved
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(run_id.to_owned())
    }

    fn was_moved(&self, run_id: &str) -> bool {
        self.moved
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains(run_id)
    }

    /// Sets the last look at `name`'s desktop (tests).
    #[cfg(test)]
    pub(super) fn seed_probe(&self, name: &str, at: i64, free: bool) {
        self.probes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(name.to_owned(), (at, free));
    }

    fn with_needs<T>(&self, state_dir: &Path, work: impl FnOnce(&mut Needs) -> T) -> T {
        let mut needs = self.needs.lock().unwrap_or_else(PoisonError::into_inner);
        work(needs.get_or_insert_with(|| Needs::load(state_dir)))
    }
}

/// How often a worker computer whose Windows session does not work is checked again from here.
const SESSION_RECHECK_SECS: i64 = 120;

/// Whether `record` names a Windows session fault (nobody signed in or locked, or a session that
/// starts no programs, `gitoodo_core::desktop_session`).
fn session_fault(record: &gitoodo_core::desktop_rollout::HostRecord) -> bool {
    use gitoodo_core::desktop_session::{SIGNED_OUT, STUCK};
    record.needs_permission && record.missing.iter().any(|m| m == STUCK || m == SIGNED_OUT)
}

/// Whether a check is due for a computer last checked at `last` (none yet: due).
fn session_check_due(last: Option<i64>, now: i64) -> bool {
    last.is_none_or(|at| !(0..SESSION_RECHECK_SECS).contains(&(now - at)))
}

/// Whether desktop work waits for a macOS permission: there are desktops of its system, and
/// every one of them waits for a permission of the workers there (#1451).
fn permission_hold(desktops: &[Desktop]) -> bool {
    !desktops.is_empty() && desktops.iter().all(|d| d.needs_permission)
}

/// Whether the issue's `host:` label pins it to one machine (never moved): a value that names a
/// machine, or one that is no system either. `host:mac` without a machine of that name lets the
/// run go to any Mac.
fn pinned_to_machine(constraint: &Constraint, hosts: &[HostCandidate]) -> bool {
    moving::pinned(constraint.host.as_deref(), |label| {
        constraint.host_platform.is_none()
            || hosts.iter().any(|h| names_host(label, &h.id, &h.aliases))
    })
}

/// Whether `platform` (`macos`, …) fits the issue's labels: its `os:` and the system its
/// `host:` alias stands for.
fn platform_fits(constraint: &Constraint, platform: &str) -> bool {
    constraint.os.as_deref().is_none_or(|os| os == platform)
        && constraint
            .host_platform
            .as_deref()
            .is_none_or(|p| p == platform)
}

/// Includes an in-flight passive handshake and the full Wake-on-LAN retry budget.
pub(crate) const REMOTE_WAKE_SECS: u64 = 420;

/// Explicit remote desktop use joins the host's pending wake round before starting SSH.
pub(crate) async fn prepare_remote_desktop(
    fleet: &crate::fleet::Fleet,
    host: &str,
) -> Result<(), String> {
    tokio::time::timeout(
        Duration::from_secs(REMOTE_WAKE_SECS),
        fleet.wake_for_desktop(host),
    )
    .await
    .map_err(|_| format!("timed out waiting for {host} to wake for its desktop"))?
}

/// Asks the desktop of the machine behind `link` whether a turn would be granted now under
/// `guard`, without taking it. An older Gitoodo there takes the turn instead; it is handed back
/// at once. No answer counts as not free.
async fn probe(link: &Link, guard: u32) -> bool {
    let mut request = RemoteRequest {
        session: moving::PROBE_SESSION.to_owned(),
        what: String::new(),
        guard,
        done: false,
        probe: true,
    };
    let Some(line) = ask(link, &request).await else {
        return false;
    };
    let granted = serde_json::from_str::<Turn>(&line).is_ok_and(|t| t == Turn::Granted);
    if granted {
        request.done = true;
        request.probe = false;
        let _ = ask(link, &request).await;
    }
    granted
}

/// One `desktop-turn --remote` call over SSH; the last line of its answer.
async fn ask(link: &Link, request: &RemoteRequest) -> Option<String> {
    let payload = serde_json::to_vec(request).ok()?;
    let command = crate::setup_cmd::remote_gitoodo(link, "desktop-turn", "--remote", &payload);
    let tools = gitoodo_core::satellite_host::Tools::from_env();
    let link = &gitoodo_core::last_address::reach(&tools.ssh, link).await;
    let mut ssh = tokio::process::Command::new(&tools.ssh);
    ssh.args(gitoodo_core::orchestration::dispatch::satellite::ssh_exec_args(link, &command))
        .envs(link.env())
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true);
    let output = tokio::time::timeout(PROBE_TIMEOUT, ssh.output())
        .await
        .ok()?
        .ok()
        .filter(|o| o.status.success())?;
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .map(str::to_owned)
}

impl Dispatcher {
    /// Starts a look at the desktop of machine `name` unless one is under way or no runtime runs.
    fn kick_probe(&self, config: &Config, name: &str, guard: u32) {
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let Some(link) = config
            .hosts
            .iter()
            .find(|h| h.name == name)
            .map(gitoodo_core::orchestration::config::HostConfig::link)
        else {
            return;
        };
        if !self
            .desktop
            .probing
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(name.to_owned())
        {
            return;
        }
        let (probes, probing, name) = (
            Arc::clone(&self.desktop.probes),
            Arc::clone(&self.desktop.probing),
            name.to_owned(),
        );
        runtime.spawn(async move {
            let free = probe(&link, guard).await;
            probes
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(name.clone(), (now_secs(), free));
            probing
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .remove(&name);
        });
    }

    /// Whether the desktop `desktop` would grant a turn now: this machine's is asked directly,
    /// another's from the last look (a stale one starts a new look; until it is in: unknown).
    fn desktop_free(&self, config: &Config, desktop: &Desktop, now: i64) -> Option<bool> {
        if desktop.needs_permission {
            return Some(false);
        }
        if desktop.own {
            let free = turn::peek(
                &self.state_dir,
                turn::OWN,
                moving::PROBE_SESSION,
                now,
                turn::idle_seconds,
                desktop.guard,
            );
            return Some(matches!(free, Ok(Turn::Granted)));
        }
        if self.fleet.is_host_sleeping(&desktop.name) {
            return Some(false);
        }
        let known = self.desktop.probe(&desktop.name, now);
        if known.is_none() {
            self.kick_probe(config, &desktop.name, desktop.guard);
        }
        known
    }

    /// Moves local workers that wait too long for a test desktop to another machine whose
    /// desktop of that system is free (once per run), and notes their issues' desktop need.
    /// Runs each dispatch round.
    pub(super) fn desktop_moves(&self, config: &Config, model: &ReadModel, limits: &Limits) {
        let now = now_secs();
        let keys: Vec<String> = self.hub.map().keys().cloned().collect();
        let mut desktops = None;
        for key in keys {
            let Some(wait) = gitoodo_core::desktop_wait::load(&self.state_dir, &key, now) else {
                continue;
            };
            let Some(meta) = self.hub.meta_of(&key) else {
                continue;
            };
            let desktops = desktops.get_or_insert_with(|| self.desktops_for(config, LOCAL));
            let Some(waited) = desktops
                .iter()
                .find(|d| d.name.eq_ignore_ascii_case(&wait.target))
                .cloned()
            else {
                continue;
            };
            let noted = self.desktop.with_needs(&self.state_dir, |needs| {
                needs
                    .note(&key, &waited.platform, now)
                    .then(|| needs.clone())
            });
            if let Some(needs) = noted {
                needs.save(&self.state_dir);
            }
            if !moving::due(&wait, now) || self.desktop.was_moved(&meta.run_id) {
                continue;
            }
            let recent = self
                .desktop
                .looked
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .get(&key)
                .is_some_and(|at| now - at < moving::RECHECK_SECS);
            if recent {
                continue;
            }
            let labels = issue_labels(model, &meta);
            let constraint = Constraint::from_labels_with(&labels, &config.platform_aliases);
            // The worker keeps its agent; whether unknown usage holds a machine back follows
            // the worker distribution's setting, as for its first start ([`Self::next_host`]).
            let strict = config
                .dispatch
                .worker_pool
                .map_or(meta.agent == AgentKind::Codex, |pool| {
                    pool.pause_unknown_usage
                });
            let hosts = self.candidates(config, meta.agent, strict, false);
            let choice = if pinned_to_machine(&constraint, &hosts) {
                Choice::NoOther
            } else {
                let others = self.other_desktops(config, limits, &constraint, &hosts, desktops);
                moving::choose(&waited.platform, &waited.name, &others)
            };
            match choice {
                Choice::Move(to) => {
                    if self.hub.move_out(&key, &to) && self.desktop.claim_move(&meta.run_id) {
                        tracing::info!(event = "dispatch.desktop_move_started", issue = %key, from = %waited.name, to = %to, waited_secs = now - wait.since, "the worker waits for a desktop; it moves to a free one");
                    }
                }
                Choice::Pending => {}
                Choice::NoOther => {
                    let first = self
                        .desktop
                        .looked
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .insert(key.clone(), now)
                        .is_none();
                    if first {
                        tracing::info!(event = "dispatch.desktop_no_other", issue = %key, desktop = %waited.name, "the worker waits for a desktop; no other machine can take its desktop tests");
                    }
                    moving::save_elsewhere(&self.state_dir, &key, &Elsewhere::NoOther { at: now });
                }
            }
        }
    }

    /// The other machines' desktops as [`moving::choose`] weighs them for a run with
    /// `constraint`: the satellites with a usable desktop, whether each takes a worker now
    /// (its load, agent and labels) and whether its desktop is free.
    fn other_desktops(
        &self,
        config: &Config,
        limits: &Limits,
        constraint: &Constraint,
        hosts: &[HostCandidate],
        desktops: &[Desktop],
    ) -> Vec<OtherDesktop> {
        let now = now_secs();
        desktops
            .iter()
            .filter(|d| !d.own)
            .map(|d| {
                let takes_worker = platform_fits(constraint, &d.platform)
                    && hosts.iter().any(|h| {
                        h.id == d.name
                            && gitoodo_core::orchestration::dispatch::host::unmet(h, limits)
                                .is_none()
                    });
                OtherDesktop {
                    name: d.name.clone(),
                    platform: d.platform.clone(),
                    guard: d.guard,
                    takes_worker,
                    free: if takes_worker {
                        self.desktop_free(config, d, now)
                    } else {
                        Some(false)
                    },
                }
            })
            .collect()
    }

    /// For an issue whose earlier run needed a desktop: a machine that takes it and whose
    /// desktop of that system is free right now, before the usual placement. `None` when the
    /// issue needed none, is pinned to a machine, or no such desktop is free.
    /// Whether the issue `key`, whose earlier run needed a desktop, waits for a permission:
    /// every desktop of that system lacks one for the workers there. Starts again by itself once
    /// a check finds it granted; the app shows the person the request meanwhile.
    pub(super) fn desktop_permission_hold(&self, config: &Config, key: &str) -> bool {
        let now = now_secs();
        let Some(platform) = self.desktop.with_needs(&self.state_dir, |needs| {
            needs.platform(key, now).map(str::to_owned)
        }) else {
            return false;
        };
        let desktops: Vec<Desktop> = self
            .desktops_for(config, LOCAL)
            .into_iter()
            .filter(|d| d.platform == platform)
            .collect();
        let hold = permission_hold(&desktops);
        let mut held = self
            .desktop
            .held
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if hold {
            if held.insert(key.to_owned()) {
                tracing::info!(
                    event = "dispatch.desktop_permission_hold",
                    issue = %key,
                    platform = %platform,
                    "desktop work waits until a desktop of its system works (a macOS permission, a Windows session)"
                );
            }
        } else if held.remove(key) {
            tracing::info!(
                event = "dispatch.desktop_permission_released",
                issue = %key,
                "a desktop of its system works again; the issue starts again"
            );
        }
        hold
    }

    /// Checks every worker computer again whose record says its Windows session does not work,
    /// at most every [`SESSION_RECHECK_SECS`] each, in the background: the check there repairs
    /// Gitoodo's own leftovers (`gitoodo_core::desktop_session`), and one that passes clears the
    /// record, so held desktop work starts again by itself and the app's recovery card goes.
    /// Runs once a minute.
    pub(super) fn session_tick(&self, config: &Config) {
        let records = gitoodo_core::desktop_rollout::load_records(&self.config_dir);
        for host in config.hosts.iter().filter(|h| !h.setup_pending) {
            if records.get(&host.name).is_some_and(session_fault)
                && !self.fleet.is_host_sleeping(&host.name)
            {
                self.check_session(host, false);
            }
        }
    }

    /// Checks the Windows session of the worker computer `host` in the background and records
    /// what it found; `now` checks even when the last check is young (a worker just found it
    /// down). Without a runtime nothing runs.
    fn check_session(&self, host: &gitoodo_core::orchestration::config::HostConfig, now: bool) {
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let at = now_secs();
        {
            let mut last = self
                .desktop
                .sessions
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if !now && !session_check_due(last.get(&host.name).copied(), at) {
                return;
            }
            last.insert(host.name.clone(), at);
        }
        let (link, name, dir) = (host.link(), host.name.clone(), self.config_dir.clone());
        runtime.spawn(async move {
            let tools = gitoodo_core::satellite_host::Tools::from_env();
            match gitoodo_core::worker_setup::remote_permissions(&tools, &link, false).await {
                Ok(permissions) => {
                    use gitoodo_core::desktop_rollout as rollout;
                    let records = rollout::load_records(&dir);
                    let Some(updated) = records
                        .get(&name)
                        .and_then(|r| rollout::with_permissions(r, &permissions))
                    else {
                        return;
                    };
                    tracing::info!(
                        event = "desktop_session.host_checked",
                        host = %name,
                        missing = %updated.missing.join(","),
                        "the desktop session of a worker computer was checked again and changed"
                    );
                    if let Err(err) = rollout::save_record(&dir, &name, Some(updated)) {
                        tracing::warn!(event = "desktop_rollout", "not recorded: {err}");
                    }
                }
                Err(err) => tracing::info!(
                    event = "desktop_session.host_unchecked",
                    host = %name,
                    "cannot check the desktop session there now: {}",
                    err.message
                ),
            }
        });
    }

    /// A worker handed its issue back for the test desktops `names` (`gitoodo worker needs
    /// --desktop`): the issue's need for their system is noted, so its next start waits while
    /// every desktop of that system is down or lacks a permission
    /// ([`Self::desktop_permission_hold`]) and starts by itself once a check passes; the named
    /// worker computers are checked again now.
    pub(super) fn note_desktop_hand_back(&self, config: &Config, key: &str, names: &[String]) {
        use gitoodo_core::orchestration::dispatch::host::normalize_os;
        let named = |name: &str| names.iter().any(|n| n.eq_ignore_ascii_case(name));
        let online = self.online_os();
        let platform = if named(&config.local_name()) {
            Some(normalize_os(std::env::consts::OS))
        } else {
            config
                .hosts
                .iter()
                .filter(|h| named(&h.name))
                .find_map(|h| {
                    online
                        .get(&h.name)
                        .map(String::as_str)
                        .or(h.platform.as_deref())
                        .map(normalize_os)
                        .filter(|p| !p.is_empty())
                })
        };
        for host in config.hosts.iter().filter(|h| named(&h.name)) {
            self.check_session(host, true);
        }
        let Some(platform) = platform else {
            return;
        };
        let now = now_secs();
        let noted = self.desktop.with_needs(&self.state_dir, |needs| {
            needs.note(key, &platform, now).then(|| needs.clone())
        });
        if let Some(needs) = noted {
            needs.save(&self.state_dir);
        }
        tracing::info!(
            event = "dispatch.desktop_need_noted",
            issue = %key,
            platform = %platform,
            desktops = ?names,
            "the issue needs a test desktop of this system; it waits while none of them works"
        );
    }

    /// Reads the grants of this process (the workers' client, #1449) again, off the async
    /// threads, once the last record is [`CHECK_EVERY_SECS`] old; a younger one (also from the
    /// app or a worker) is kept. Without Agent Desktop nothing is read. Not awaited: a read ends
    /// within its 40 s deadline, before the next minute's call.
    ///
    /// [`CHECK_EVERY_SECS`]: gitoodo_core::desktop_access::CHECK_EVERY_SECS
    pub(super) fn access_tick(&self) {
        if !cfg!(target_os = "macos") {
            return;
        }
        let state = self.state_dir.clone();
        drop(tokio::task::spawn_blocking(move || {
            gitoodo_core::desktop_access::missing_here(
                &state,
                now_secs(),
                gitoodo_core::desktop_access::CHECK_EVERY_SECS,
                gitoodo_core::desktop_access::identity_here,
            )
        }));
    }

    /// A recent desktop need in this repository also informs first runs without triage labels.
    pub(super) fn recent_desktop_platform(&self, key: &str) -> Option<String> {
        let (repo, _) = key.rsplit_once('#')?;
        let prefix = format!("{repo}#");
        let now = now_secs();
        self.desktop.with_needs(&self.state_dir, |needs| {
            if let Some(platform) = needs.platform(key, now) {
                return Some(platform.to_owned());
            }
            needs
                .issues
                .range(prefix.clone()..)
                .take_while(|(key, _)| key.starts_with(&prefix))
                .filter(|(key, _)| needs.platform(key, now).is_some())
                .max_by_key(|(_, need)| need.at)
                .map(|(_, need)| need.platform.clone())
        })
    }

    pub(super) fn desktop_host(
        &self,
        config: &Config,
        limits: &Limits,
        agents: (AgentKind, bool),
        key: &str,
        constraint: &Constraint,
    ) -> Option<(AgentKind, String, Option<Rotation>)> {
        let now = now_secs();
        let platform = self.desktop.with_needs(&self.state_dir, |needs| {
            needs.platform(key, now).map(str::to_owned)
        })?;
        if !platform_fits(constraint, &platform) {
            return None;
        }
        let hosts = self.candidates(config, agents.0, false, agents.1);
        if pinned_to_machine(constraint, &hosts) {
            return None;
        }
        let mut desktops: Vec<Desktop> = self
            .desktops_for(config, LOCAL)
            .into_iter()
            .filter(|d| d.platform == platform)
            .collect();
        desktops.sort_by(|a, b| (a.guard > 0, &a.name).cmp(&(b.guard > 0, &b.name)));
        desktops.into_iter().find_map(|d| {
            if self.desktop_free(config, &d, now) != Some(true) {
                return None;
            }
            let only = Constraint {
                os: constraint.os.clone(),
                host: Some(if d.own { LOCAL.to_owned() } else { d.name }),
                host_platform: None,
                ..constraint.clone()
            };
            self.next_host(config, limits, agents.0, agents.1, &only)
                .ok()
        })
    }

    /// Fetches the worker branch of `meta` from the forge into `clone` when an earlier run of
    /// the issue may have pushed it from another machine (it needed a desktop, so it may have
    /// been moved): a run here then goes on from that work. Says whether the branch was fetched.
    pub(super) async fn forge_branch_for(
        &self,
        meta: &Meta,
        clone: &Path,
        access: &super::GitAccess,
    ) -> bool {
        let needed = self.desktop.with_needs(&self.state_dir, |needs| {
            needs.platform(&meta.key, now_secs()).is_some()
        });
        needed
            && gitoodo_core::worker_pr::fetch_base(
                clone,
                &access.url,
                &meta.branch,
                (
                    access.user.as_str(),
                    &access.token,
                    access.askpass.as_path(),
                ),
            )
            .await
            .is_ok()
    }

    /// Forgets the desktop need of a finished issue.
    pub(super) fn forget_desktop_need(&self, key: &str) {
        let forgotten = self.desktop.with_needs(&self.state_dir, |needs| {
            needs.forget(key).then(|| needs.clone())
        });
        if let Some(needs) = forgotten {
            needs.save(&self.state_dir);
        }
    }

    /// The worker of `meta` was ended to go on at `to` for its desktop tests: its work is saved
    /// to the forge (a `WIP:` commit for what was not committed, then the branch pushed), the
    /// lease moves along and the run starts there with a note in the brief. When the work cannot
    /// be saved the run goes on here, as it was; when the start there fails, the issue goes back
    /// into the queue with the work kept here and on the forge.
    pub(super) async fn finish_move(&self, meta: Meta, spec: SpawnSpec, restarts: u32, to: &str) {
        gitoodo_core::desktop_wait::clear(&self.state_dir, &meta.key);
        let from = self
            .current_config()
            .map_or_else(|_| LOCAL.to_owned(), |c| c.local_name());
        let saved = match self.current_config() {
            Ok(config) => self.save_for_move(&meta, to).await.map(|()| config),
            Err(e) => Err(e),
        };
        // The run left its slot when it ended for the move: it takes one again through the gate
        // (#1531), here or there; with none free it goes back into the queue.
        let max = self
            .last_good_config()
            .map_or(u32::MAX, |c| c.dispatch.max_workers);
        let Some(_slot) =
            self.reserve_worker(&meta.key, meta.agent, max, self.last_good_config().as_ref())
        else {
            tracing::warn!(event = "dispatch.desktop_move_failed", issue = %meta.key, to = %to, "no free worker slot for the moved run; the issue goes back into the queue");
            self.runs.close("worker.run", &meta.run_id, End::OK);
            self.release_lease(&meta.key);
            self.flag_meta(&meta, Flag::Requeue).await;
            return;
        };
        let config = match saved {
            Ok(config) => config,
            Err(error) => {
                tracing::warn!(event = "dispatch.desktop_move_refused", issue = %meta.key, to = %to, error = %error, "the work cannot be saved for the move; the worker goes on here");
                if let Err(err) = self.hub.start(meta.clone(), spec, restarts) {
                    self.machine_fault(&meta, LOCAL, FaultKind::of(&err), &err, false)
                        .await;
                }
                return;
            }
        };
        let issue = match self.target_for(&config, &meta.account_id, &meta.repo).await {
            Ok(target) => target
                .adapter
                .get_issue(&target.repo, meta.number, meta.kind())
                .await
                .map_err(|e| e.to_string()),
            Err(e) => Err(e),
        };
        let issue = match issue {
            Ok(issue) => issue,
            Err(error) => {
                // The work is on the forge: the issue goes back into the queue, nothing is lost.
                tracing::warn!(event = "dispatch.desktop_move_failed", issue = %meta.key, to = %to, error = %error, "the issue cannot be read for the move; it goes back into the queue");
                self.runs.close("worker.run", &meta.run_id, End::OK);
                self.release_lease(&meta.key);
                self.flag_meta(&meta, Flag::Requeue).await;
                return;
            }
        };
        self.with_leases_guarded(|store, delivering| {
            if delivering.contains_key(&meta.key) {
                return;
            }
            if let Ok(mut lease) = store.release(&meta.key, None) {
                lease.host = to.to_owned();
                let (ttl, grace) = (
                    u64::from(config.lease_seconds),
                    config.dispatch.lease_grace_seconds,
                );
                let _ = store.acquire(lease, now_secs(), ttl, grace);
            }
        });
        let mut brief = self.brief_for(&config, &meta, &issue, to).await;
        brief.push_str("\n\n");
        brief.push_str(&moving::moved_note(&from, to));
        // The local files the issue names go along to the other machine (#1585).
        let (section, inputs) = self
            .inputs_for_run(&config, &meta, &issue.body, false)
            .await;
        if !section.is_empty() {
            brief = format!("{section}\n\n{brief}");
        }
        self.runs.close("worker.run", &meta.run_id, End::OK);
        self.begin_remote(&config, &meta, &issue.title, &brief, to, inputs.as_ref())
            .await;
        if !self.remote_map().contains_key(&meta.key) {
            // `begin_remote` ended the run and sent the issue back (or freed its lease).
            tracing::warn!(event = "dispatch.desktop_move_failed", issue = %meta.key, to = %to, "the run did not start on the other machine; its work is on the forge");
            return;
        }
        moving::save_elsewhere(
            &self.state_dir,
            &meta.key,
            &Elsewhere::Moved {
                from: from.clone(),
                to: to.to_owned(),
                at: now_secs(),
            },
        );
        tracing::info!(event = "dispatch.desktop_moved", issue = %meta.key, from = %from, to = %to, "moved to another machine for its desktop tests");
        // The branch is on the forge; the copy here goes, so a later run here starts from there.
        let clone = self.local_copy(&config, &meta.account_id, &meta.repo).await;
        let (path, branch) = (meta.worktree.clone(), meta.branch.clone());
        let _ = tokio::task::spawn_blocking(move || {
            worktree::remove(&clone, &path).and_then(|()| worktree::delete_branch(&clone, &branch))
        })
        .await;
    }

    /// Commits the worker's unfinished work and pushes its branch with the account, so the run
    /// can go on elsewhere without losing anything. New files named like secrets would not go
    /// along and the worktree here goes after the move: those refuse it.
    async fn save_for_move(&self, meta: &Meta, to: &str) -> Result<(), String> {
        let wip = commit_wip(&meta.worktree, &moving::wip_message(to), &meta.branch).await?;
        if wip.committed {
            tracing::info!(event = "dispatch.desktop_move_wip", issue = %meta.key, "unfinished work committed for the move");
        }
        if !wip.withheld.is_empty() {
            return Err(format!(
                "{} new file(s) named like secrets would stay behind",
                wip.withheld.len()
            ));
        }
        let access = self.git_access(meta)?;
        gitoodo_core::worker_pr::push_assigned_branch(
            &meta.worktree,
            &access.url,
            &meta.branch,
            &access.user,
            &access.token,
            &access.askpass,
        )
        .await
        .map_err(|e| e.to_string())?;
        Ok(())
    }
}

/// The labels of `meta`'s issue in the read model; none when it is not there.
fn issue_labels(model: &ReadModel, meta: &Meta) -> Vec<String> {
    model
        .repos
        .iter()
        .filter(|r| r.account_id == meta.account_id && r.full_name == meta.repo)
        .flat_map(|r| r.issues.iter())
        .find(|i| issue_key(&meta.account_id, &meta.repo, i.number) == meta.key)
        .map(|i| i.labels.clone())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::super::state_merge_tests::{bare_dispatcher, fast};
    use super::*;
    use crate::fleet::SatFacts;
    use gitoodo_core::orchestration::config::HostConfig;

    #[tokio::test]
    async fn a_targeted_desktop_turn_waits_for_its_sleeping_host() {
        use gitoodo_core::dispatcher_rpc::{Reply, Request};
        use gitoodo_core::service_rpc::{MAX_REPLY, read_message, write_message};

        let fleet = crate::fleet::Fleet::default();
        for host in ["test-host", "other"] {
            fleet.set_for_test(
                host,
                SatFacts {
                    sleeping: true,
                    ..SatFacts::default()
                },
            );
        }
        let mut poll = fleet.host_poll("test-host");
        let other = fleet.host_poll("other");
        let (hub, _rx) = fast(6000, 1);
        let (mut client, server) = tokio::io::duplex(4096);
        let handle = tokio::spawn(crate::control::handle(server, hub, fleet.clone()));

        write_message(
            &mut client,
            &Request::WakeDesktop {
                host: "Test-Host".into(),
            },
        )
        .await
        .unwrap();
        let mut read = tokio::io::BufReader::new(client);
        let mut reply = std::pin::pin!(read_message::<Reply, _>(&mut read, MAX_REPLY));
        tokio::select! {
            result = &mut reply => panic!("desktop turn proceeded before the host woke: {result:?}"),
            result = poll.changed() => result.unwrap(),
            () = tokio::time::sleep(Duration::from_secs(2)) => panic!("no wake requested for the target"),
        }
        assert!(!other.has_changed().unwrap());
        assert!(fleet.host_sleep()["test-host"].waking);
        fleet.set_for_test(
            "test-host",
            SatFacts {
                online: true,
                ..SatFacts::default()
            },
        );
        assert_eq!(reply.await.unwrap(), Some(Reply::Ok));
        handle.await.unwrap();
    }

    #[tokio::test]
    async fn sleeping_desktop_is_unavailable_and_not_probed() {
        let dir = tempfile::tempdir().unwrap();
        let (hub, _rx) = fast(6000, 1);
        let dispatcher = bare_dispatcher(dir.path(), hub);
        let host = HostConfig {
            name: "test-host".into(),
            ..HostConfig::default()
        };
        let desktop = desk(&host.name, false);
        let config = Config {
            hosts: vec![host],
            ..Config::default()
        };
        let at = now_secs();
        dispatcher.fleet.set_for_test(
            &desktop.name,
            SatFacts {
                sleeping: true,
                ..SatFacts::default()
            },
        );
        assert_eq!(dispatcher.desktop_free(&config, &desktop, at), Some(false));
        assert!(dispatcher.desktop.probing.lock().unwrap().is_empty());

        dispatcher.desktop.seed_probe(&desktop.name, at, true);
        assert_eq!(dispatcher.desktop_free(&config, &desktop, at), Some(false));
        dispatcher.fleet.set_for_test(
            &desktop.name,
            SatFacts {
                online: true,
                ..SatFacts::default()
            },
        );
        assert_eq!(dispatcher.desktop_free(&config, &desktop, at), Some(true));
    }

    #[tokio::test]
    async fn sleeping_windows_sessions_are_not_rechecked() {
        use gitoodo_core::desktop_rollout::{HostRecord, save_record};

        let dir = tempfile::tempdir().unwrap();
        let (hub, _rx) = fast(6000, 1);
        let dispatcher = bare_dispatcher(dir.path(), hub);
        let host = HostConfig {
            name: "test-host".into(),
            ..HostConfig::default()
        };
        save_record(
            &dispatcher.config_dir,
            &host.name,
            Some(HostRecord {
                needs_permission: true,
                missing: vec![gitoodo_core::desktop_session::STUCK.into()],
                ..HostRecord::default()
            }),
        )
        .unwrap();
        dispatcher.fleet.set_for_test(
            &host.name,
            SatFacts {
                sleeping: true,
                ..SatFacts::default()
            },
        );
        dispatcher.session_tick(&Config {
            hosts: vec![host],
            ..Config::default()
        });
        assert!(dispatcher.desktop.sessions.lock().unwrap().is_empty());
    }

    fn desk(name: &str, needs_permission: bool) -> Desktop {
        Desktop {
            name: name.into(),
            platform: "macos".into(),
            guard: 120,
            own: name == "mac",
            needs_permission,
        }
    }

    /// #1451: desktop work waits only while every desktop it could use lacks a permission; no
    /// desktop at all is no permission problem, and one usable desktop lets it start.
    #[test]
    fn desktop_work_is_held_only_while_every_desktop_lacks_a_permission() {
        assert!(!permission_hold(&[]));
        // A Windows session that starts nothing holds like a missing permission.
        let record = |missing: &[&str]| gitoodo_core::desktop_rollout::HostRecord {
            version: Some("1".into()),
            needs_permission: !missing.is_empty(),
            missing: missing.iter().map(|m| (*m).to_owned()).collect(),
            ..Default::default()
        };
        assert!(session_fault(&record(&["session_stuck"])));
        assert!(session_fault(&record(&["interactive_session"])));
        assert!(!session_fault(&record(&["accessibility"])));
        assert!(!session_fault(&record(&[])));
        assert!(session_check_due(None, 1_000));
        assert!(!session_check_due(
            Some(1_000),
            1_000 + SESSION_RECHECK_SECS - 1
        ));
        assert!(session_check_due(Some(1_000), 1_000 + SESSION_RECHECK_SECS));
        assert!(permission_hold(&[desk("mac", true)]));
        assert!(permission_hold(&[desk("mac", true), desk("mini", true)]));
        assert!(!permission_hold(&[desk("mac", true), desk("winpc", false)]));
        assert!(!permission_hold(&[desk("mac", false)]));
    }

    fn host(id: &str, aliases: &[&str]) -> HostCandidate {
        HostCandidate {
            id: id.into(),
            aliases: aliases.iter().map(|a| (*a).to_owned()).collect(),
            online: true,
            sleeping: false,
            paused: false,
            disk_low: false,
            build_room: None,
            outdated: false,
            cores: 8,
            free_memory_mb: 8000,
            running: 0,
            login_locked: false,
            login_expired: false,
            agent_missing: false,
            has_worktree: false,
            os: "macos".into(),
            max_workers: None,
            lacks: std::collections::BTreeSet::new(),
            test_machine: false,
        }
    }

    /// A `host:` label naming a machine pins the run there; one standing for a system only
    /// (`host:mac`) lets it go to another Mac, never to another system.
    #[test]
    fn a_machine_label_pins_the_run_and_a_system_label_keeps_its_system() {
        let hosts = [host(LOCAL, &["studio"]), host("laptop", &[])];
        let labels = |l: &[&str]| Constraint::from_labels(l);
        assert!(pinned_to_machine(&labels(&["host:studio"]), &hosts));
        assert!(pinned_to_machine(&labels(&["host:laptop"]), &hosts));
        assert!(pinned_to_machine(&labels(&["host:nowhere"]), &hosts));
        assert!(!pinned_to_machine(&labels(&["host:mac"]), &hosts));
        assert!(!pinned_to_machine(&labels(&["os:macos"]), &hosts));
        assert!(!pinned_to_machine(&labels(&[]), &hosts));
        assert!(platform_fits(&labels(&["host:mac"]), "macos"));
        assert!(!platform_fits(&labels(&["host:mac"]), "windows"));
        assert!(!platform_fits(&labels(&["os:windows"]), "macos"));
        assert!(platform_fits(&labels(&[]), "linux"));
    }

    fn git(dir: &Path, args: &[&str]) -> String {
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}: {out:?}");
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    /// No work is lost in a move: what was not committed becomes one `WIP:` commit, changed
    /// and new files alike; a clean worktree gets no commit.
    #[tokio::test]
    async fn unfinished_work_is_committed_before_a_move() {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path();
        git(repo, &["init", "-q", "-b", "work"]);
        git(repo, &["config", "user.name", "Test"]);
        git(repo, &["config", "user.email", "test@example.invalid"]);
        std::fs::write(repo.join("a.txt"), "one").unwrap();
        git(repo, &["add", "-A"]);
        git(repo, &["commit", "-q", "-m", "start"]);
        assert!(
            !commit_wip(repo, &moving::wip_message("laptop"), "work")
                .await
                .unwrap()
                .committed
        );
        std::fs::write(repo.join("a.txt"), "two").unwrap();
        std::fs::write(repo.join("b.txt"), "new").unwrap();
        assert!(
            commit_wip(repo, &moving::wip_message("laptop"), "work")
                .await
                .unwrap()
                .committed
        );
        assert!(git(repo, &["status", "--porcelain"]).trim().is_empty());
        let subject = git(repo, &["log", "-1", "--format=%s"]);
        assert!(subject.starts_with("WIP: ") && subject.contains("laptop"));
        let files = git(repo, &["show", "--name-only", "--format=", "HEAD"]);
        assert!(files.contains("a.txt") && files.contains("b.txt"));
    }

    /// A worktree git cannot commit in refuses the move; the caller keeps the run here.
    #[tokio::test]
    async fn a_failed_save_refuses_the_move() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("gone");
        assert!(
            commit_wip(&missing, &moving::wip_message("laptop"), "work")
                .await
                .is_err()
        );
    }

    #[test]
    fn a_run_is_moved_at_most_once() {
        let state = State::default();
        assert!(!state.was_moved("r1"));
        assert!(state.claim_move("r1"));
        assert!(!state.claim_move("r1"));
        assert!(state.was_moved("r1"));
        assert!(state.claim_move("r2"));
    }
}
