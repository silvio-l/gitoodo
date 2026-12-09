//! Host choice (spec 7.1 item 3, 7.3): a pure function over the current host facts.

use crate::orchestration::config::DispatchConfig;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Limits that decide whether a host may take another worker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub cores_per_worker: u32,
    pub max_workers: u32,
    pub min_free_memory_mb: u64,
}

impl From<&DispatchConfig> for Limits {
    fn from(c: &DispatchConfig) -> Self {
        Self {
            cores_per_worker: c.cores_per_worker,
            max_workers: c.max_workers,
            min_free_memory_mb: c.min_free_memory_mb,
        }
    }
}

/// Id of the machine that runs the dispatcher. It stays the id in leases and worker lists; the
/// machine's own name and its extra aliases (`config::LocalHost`, #750) only widen which `host:`
/// labels it takes.
pub const LOCAL_ID: &str = "local";

/// Whether the value of a `host:` label names the host with this id or one of its aliases. The
/// one matcher for the dispatcher's host choice and the daemon's `next` (#750); case does not
/// matter, so `host:Mac` names a host called `mac`.
#[must_use]
pub fn names_host<S: AsRef<str>>(label: &str, id: &str, aliases: &[S]) -> bool {
    let label = label.trim();
    !label.is_empty()
        && (label.eq_ignore_ascii_case(id)
            || aliases
                .iter()
                .any(|a| label.eq_ignore_ascii_case(a.as_ref())))
}

/// The systems a worker machine can run, in the host spelling of [`normalize_os`].
pub const PLATFORMS: [&str; 3] = ["macos", "linux", "windows"];

/// Built-in platform aliases for `host:` labels: label value → platform. A `host:` value that
/// names no machine but one of these means "any worker machine with this system", so labels
/// from older setups (`host:mac` = needs a Mac) work without renaming a machine. An exact
/// machine name always wins over an alias. `orchestration.json` › `platform_aliases` adds more
/// (`{"nixbox": "linux"}`) or overrides one of these. The one list; documented in
/// `docs/orchestrator/spec.md` 7.1.
pub const PLATFORM_ALIASES: [(&str, &str); 8] = [
    ("mac", "macos"),
    ("macos", "macos"),
    ("darwin", "macos"),
    ("win", "windows"),
    ("windows", "windows"),
    ("linux", "linux"),
    ("ubu", "linux"),
    ("ubuntu", "linux"),
];

/// The platform (`macos`, `linux`, `windows`) a `host:` label value stands for, if it is a
/// platform alias: the configured `extra` aliases first, then [`PLATFORM_ALIASES`]. Case does not
/// matter; an `extra` entry whose platform is none of [`PLATFORMS`] is ignored.
#[must_use]
pub fn platform_of(label: &str, extra: &BTreeMap<String, String>) -> Option<&'static str> {
    let label = label.trim();
    if label.is_empty() {
        return None;
    }
    let configured = extra
        .iter()
        .find(|(alias, _)| alias.trim().eq_ignore_ascii_case(label))
        .and_then(|(_, platform)| {
            let platform = normalize_os(platform.trim());
            PLATFORMS.into_iter().find(|p| *p == platform)
        });
    configured.or_else(|| {
        PLATFORM_ALIASES
            .iter()
            .find(|(alias, _)| alias.eq_ignore_ascii_case(label))
            .map(|(_, platform)| *platform)
    })
}

/// Whether the host with this id, aliases and system takes an issue labelled `host:<label>`:
/// the label names it (exact name, alias, case ignored), or it names no machine at all
/// (`names_a_machine` false) and is a platform alias for the host's system. The one rule for the
/// daemon's `next`; [`place`] applies the same rule over all hosts at once.
#[must_use]
pub fn label_fits<S: AsRef<str>>(
    label: &str,
    id: &str,
    aliases: &[S],
    os: Option<&str>,
    names_a_machine: bool,
    extra: &BTreeMap<String, String>,
) -> bool {
    if names_host(label, id, aliases) {
        return true;
    }
    !names_a_machine
        && os.is_some_and(|os| platform_of(label, extra).is_some_and(|p| p == normalize_os(os)))
}

/// What the dispatcher knows about one host right now.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct HostCandidate {
    pub id: String,
    /// Further names `host:` labels may use for this host (this machine: its name; #750).
    pub aliases: Vec<String>,
    /// Reachable (local, or SSH answered).
    pub online: bool,
    /// A passive poll found the host asleep or its requested wake is in progress.
    pub sleeping: bool,
    /// Paused after a failed start until its retry (#982): it answers, but takes no new worker
    /// for now.
    pub paused: bool,
    /// Its disk is nearly full (#771, #970): it answers, but takes no new worker until space is
    /// free again.
    pub disk_low: bool,
    /// How much more build output of Gitoodo's workers fits here (#1418, #1804): the room left
    /// in the build budget and above the disk guard. An issue whose repository is expected to
    /// build more ([`Constraint::build_bytes`]) does not go here; `None`: no limit.
    pub build_room: Option<u64>,
    /// A worker machine that runs an older build of Gitoodo, or whose update waits for its
    /// workers to end (#1181): it cannot receive the repository, so it gets no new worker until
    /// it runs this build; its running workers go on.
    pub outdated: bool,
    pub cores: u32,
    pub free_memory_mb: u64,
    /// Workers currently running on this host.
    pub running: u32,
    /// The agent's login on this host hit a limit or is at the threshold (7.7).
    pub login_locked: bool,
    /// The agent itself says its login on this host no longer works (#994), e.g. a revoked
    /// refresh token behind a "Logged in" status: no worker until someone signs in again there.
    pub login_expired: bool,
    /// The agent of this step is not installed or not signed in on this host.
    pub agent_missing: bool,
    /// The host already has the worktree of this issue's branch.
    pub has_worktree: bool,
    /// Operating system label (`macos`, `linux`, `windows`).
    pub os: String,
    /// The most workers the user allows on this machine at once (#967); `None` = automatic.
    pub max_workers: Option<u32>,
    /// Commands a worker there would not find, as far as is known (`machine_tools::lacking`):
    /// an issue that needs one of them (`tool:` label) does not go there.
    pub lacks: BTreeSet<String>,
    /// A test machine (`HostRole::Test`): it never takes a worker and offers no worker slots;
    /// its desktop stays available for desktop checks.
    pub test_machine: bool,
}

impl HostCandidate {
    /// Whether it answers and nothing about the machine itself (a pause after a failed start,
    /// a full disk, being a test machine) keeps new workers off it.
    #[must_use]
    pub const fn takes_work(&self) -> bool {
        self.online && !self.paused && !self.disk_low && !self.test_machine
    }

    /// Workers this host may run: [`host_capacity`], lowered to the user's maximum if set.
    #[must_use]
    pub fn capacity(&self, limits: &Limits) -> u32 {
        capped_capacity(self.cores, self.max_workers, limits)
    }

    /// Whether the user's maximum, not the cores, is what keeps this host full right now.
    fn at_own_limit(&self, limits: &Limits) -> bool {
        self.max_workers.is_some_and(|max| {
            max < host_capacity(self.cores, limits) && self.running >= max.max(1)
        })
    }
}

/// Placement constraints of an issue (`os:` and `host:` labels, spec 7.1).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Constraint {
    pub os: Option<String>,
    pub host: Option<String>,
    /// The platform the `host:` value stands for when it is a platform alias
    /// ([`platform_of`]); used only when the value names no machine.
    pub host_platform: Option<String>,
    /// Commands the issue needs (`tool:` labels, `machine_tools`): a host that lacks one does
    /// not take it.
    pub tools: Vec<String>,
    /// Commands the repository's workers needed before (`machine_tools::State::needed_by`): of
    /// the hosts that take the issue, one that has them goes first. Never a reason to wait.
    pub prefers: Vec<String>,
    /// Hosts that can reach the target desktop. A preference among eligible hosts only.
    pub desktop_hosts: BTreeSet<String>,
    /// The build output a new worker of the issue's repository is expected to make (#1804,
    /// `priority::expected`): a host without that much room ([`HostCandidate::build_room`])
    /// does not take it. 0: unknown, never holds the issue back.
    pub build_bytes: u64,
    /// Agents that may not run the issue's workers (#1821): in a repository whose workers run
    /// guarded, the agents without a sandbox of their own
    /// ([`crate::agent::worker::guarded_refusal`]). The others take its workers.
    pub refused: Vec<crate::agent::AgentKind>,
    /// Machines (host ids) on which the issue's repository is held back after its workers sat
    /// at a start confirmation there (`Faults::hold_repo`): they take no worker of it for now,
    /// shown as paused for this issue only.
    pub held_on: Vec<String>,
}

impl Constraint {
    /// This constraint with the agents that may not run the issue's workers.
    #[must_use]
    pub fn refusing(mut self, agents: Vec<crate::agent::AgentKind>) -> Self {
        self.refused = agents;
        self
    }

    /// This constraint with the machines on which the issue's repository is held back.
    #[must_use]
    pub fn held_on(mut self, hosts: Vec<String>) -> Self {
        self.held_on = hosts;
        self
    }

    /// Whether `agent` may run the issue's workers.
    #[must_use]
    pub fn allows(&self, agent: crate::agent::AgentKind) -> bool {
        !self.refused.contains(&agent)
    }

    /// Reads the `os:` and `host:` labels of an issue (canonical names) with the built-in
    /// platform aliases only. An `os:` value is normalised to the host spelling (`macos`,
    /// `linux`, `windows`); the first of each wins.
    #[must_use]
    pub fn from_labels<S: AsRef<str>>(labels: &[S]) -> Self {
        Self::from_labels_with(labels, &BTreeMap::new())
    }

    /// [`Self::from_labels`] with the configured platform aliases (`platform_aliases`).
    #[must_use]
    pub fn from_labels_with<S: AsRef<str>>(labels: &[S], extra: &BTreeMap<String, String>) -> Self {
        let value = |prefix: &str| {
            labels
                .iter()
                .find_map(|l| l.as_ref().strip_prefix(prefix))
                .map(str::to_owned)
        };
        let host = value("host:");
        Self {
            os: value("os:").map(|os| normalize_os(&os)),
            host_platform: host
                .as_deref()
                .and_then(|h| platform_of(h, extra))
                .map(str::to_owned),
            host,
            tools: crate::machine_tools::from_labels(labels),
            prefers: Vec::new(),
            desktop_hosts: BTreeSet::new(),
            build_bytes: 0,
            refused: Vec::new(),
            held_on: Vec::new(),
        }
    }

    /// The constraint with the commands the repository's workers needed before as preference.
    #[must_use]
    pub fn preferring(mut self, tools: &[String]) -> Self {
        self.prefers = tools.to_vec();
        self
    }

    /// The constraint with the build output its repository's new worker is expected to make.
    #[must_use]
    pub const fn building(mut self, bytes: u64) -> Self {
        self.build_bytes = bytes;
        self
    }

    /// Whether `host` has no room for the build output a new worker of the issue would make.
    fn build_held(&self, host: &HostCandidate) -> bool {
        host.build_room.is_some_and(|room| self.build_bytes > room)
    }

    /// The system an issue needs when no host has it: its `os:` label, else the platform its
    /// `host:` alias stands for.
    #[must_use]
    pub fn platform(&self) -> Option<&str> {
        self.os.as_deref().or(self.host_platform.as_deref())
    }

    /// Whether any constraint is set.
    #[must_use]
    pub fn is_pinned(&self) -> bool {
        self.os.is_some() || self.host.is_some() || !self.tools.is_empty()
    }

    /// Whether `host` has every command the issue needs, as far as is known.
    fn has_tools(&self, host: &HostCandidate) -> bool {
        self.tools.iter().all(|t| !host.lacks.contains(t))
    }

    /// Whether `host` has every command the repository's workers needed before.
    fn has_preferred(&self, host: &HostCandidate) -> bool {
        self.prefers.iter().all(|t| !host.lacks.contains(t))
    }

    fn names(&self, host: &HostCandidate) -> bool {
        self.host
            .as_ref()
            .is_none_or(|want| names_host(want, &host.id, &host.aliases))
    }

    fn os_fits(&self, host: &HostCandidate) -> bool {
        self.os
            .as_ref()
            .is_none_or(|want| *want == normalize_os(&host.os))
    }

    fn on_platform(host: &HostCandidate, platform: &str) -> bool {
        normalize_os(&host.os) == platform
    }
}

/// Whether a worker should be planned and briefed for desktop checks.
#[must_use]
pub fn desktop_work(labels: &[String], recent_platform: Option<&str>) -> bool {
    recent_platform.is_some() || labels.iter().any(|label| crate::triage::plan::is_ui(label))
}

/// The dispatcher can reach every usable desktop. Satellites can reach only their own.
#[must_use]
pub fn desktop_hosts(
    desktops: &[crate::desktop_turn::Desktop],
    platform: Option<&str>,
) -> BTreeSet<String> {
    let mut hosts = BTreeSet::new();
    for desktop in desktops
        .iter()
        .filter(|d| !d.needs_permission && platform.is_none_or(|p| p == d.platform))
    {
        hosts.insert(LOCAL_ID.to_owned());
        if !desktop.own {
            hosts.insert(desktop.name.clone());
        }
    }
    hosts
}

/// Maps OS spellings (`darwin`, `win`, `windows`, ...) to `macos`, `linux` or `windows`.
#[must_use]
pub fn normalize_os(os: &str) -> String {
    match os.to_ascii_lowercase().as_str() {
        "darwin" | "mac" | "macos" | "osx" => "macos".to_owned(),
        "win" | "win32" | "windows" => "windows".to_owned(),
        other => other.to_owned(),
    }
}

/// Workers a host may run automatically: one per `cores_per_worker` cores, at least one.
#[must_use]
pub fn host_capacity(cores: u32, limits: &Limits) -> u32 {
    (cores / limits.cores_per_worker.max(1)).max(1)
}

/// Workers a host may run with the user's maximum (#967): the automatic [`host_capacity`] or
/// the maximum, whichever is smaller; never below one.
#[must_use]
pub fn capped_capacity(cores: u32, max_workers: Option<u32>, limits: &Limits) -> u32 {
    let auto = host_capacity(cores, limits);
    max_workers.map_or(auto, |max| auto.min(max.max(1)))
}

/// Worker slots the reachable hosts offer together, never more than `max_workers` (#967). The
/// fair share splits these, so a machine capped below its cores does not promise slots no host
/// can fill.
#[must_use]
pub fn slots(hosts: &[HostCandidate], limits: &Limits) -> u32 {
    hosts
        .iter()
        .filter(|h| h.takes_work())
        .map(|h| h.capacity(limits))
        .fold(0_u32, u32::saturating_add)
        .min(limits.max_workers)
}

/// Each machine's running workers and places for the status bar, in `hosts` order. `local_id`
/// names this computer among the candidates, shown as `local_name`.
#[must_use]
pub fn machine_places(
    hosts: &[HostCandidate],
    limits: &Limits,
    local_id: &str,
    local_name: &str,
) -> Vec<crate::dispatcher_rpc::MachinePlaces> {
    hosts
        .iter()
        .map(|h| {
            let local = h.id == local_id;
            crate::dispatcher_rpc::MachinePlaces {
                name: if local {
                    local_name.to_owned()
                } else {
                    h.id.clone()
                },
                local,
                online: local || h.online,
                paused: h.paused || h.disk_low,
                running: h.running,
                // A test machine has no worker places.
                places: if h.test_machine {
                    0
                } else {
                    h.capacity(limits)
                },
            }
        })
        .collect()
}

/// The machine whose own maximum holds back an issue (#967): its name for people and the
/// maximum. Written with [`WaitReason::HostLimit`] into `host-wait.json` and the log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WaitLimit {
    /// The machine's name (this machine: its own name, not `local`).
    pub host: String,
    /// The most workers the user allows there at once.
    pub max: u32,
}

/// The machine whose coding agent's login no longer works, when that is why an issue waits
/// ([`WaitReason::LoginExpired`]): the user signs in there again, or lets the issue run elsewhere.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WaitLogin {
    /// The machine's name for people (this machine: its own name, not `local`).
    pub host: String,
    /// It is this machine, so the app can start the sign-in itself.
    pub local: bool,
    pub agent: crate::agent::AgentKind,
}

/// Why no host takes a pinned issue right now (#750). Written to `host-wait.json`, the
/// dispatcher log (`dispatch.host_wait`), the notification and the board. The order is the order
/// of the checks: of several matching hosts the one that got furthest names the reason.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WaitReason {
    /// The `host:` label names neither this machine (its name, an alias, `local`) nor a
    /// satellite, and is no platform alias.
    UnknownHost,
    /// No worker machine runs the system the issue needs (its `os:` label, or the platform its
    /// `host:` alias stands for, e.g. `host:win`). Ends by itself once such a machine is
    /// connected, so it notifies nobody.
    NoPlatform,
    /// The named host (or every host of the `host:` platform) runs another system than `os:`.
    OsMismatch,
    /// The matching host is a test machine: it never runs an AI worker. Ranked lowest of the
    /// host checks, so a worker machine that also matches names the wait instead.
    TestMachine,
    /// The matching host is set up but does not answer.
    Offline,
    /// The matching host is asleep or waking and cannot take work yet.
    Sleeping,
    /// The matching host answers but is paused after a failed start until its retry (#982).
    /// Ends by itself; the machine's own notice says why it failed.
    MachinePaused,
    /// The matching host answers but its disk is nearly full (#771, #970): no new worker there
    /// until space is free.
    DiskLow,
    /// The build output a new worker of the issue's repository is expected to make does not
    /// fit into the matching host's build budget (#1418, #1804): no new worker of that
    /// repository there until running workers' build output shrinks or the budget grows.
    /// Issues of repositories with a smaller build may still start there.
    BuildBudget,
    /// The matching worker machine runs an older Gitoodo build and is being updated (or its
    /// update waits for its running workers): no new worker there until it runs this build.
    /// Ends by itself.
    UpdatePending,
    /// The step's coding agent is not installed or not signed in on the matching host.
    AgentMissing,
    /// The agent's usage on the matching host is at its limit or the threshold (7.7).
    UsageGate,
    /// The agent's login on the matching host no longer works (#994): it says so itself, though
    /// its status may still read "Logged in". Checked before the usage gate, but ranked after
    /// it, so of two agents (the worker pool) the one only a person can fix names the wait.
    LoginExpired,
    /// The matching host has less free memory than `min_free_memory_mb`.
    LowMemory,
    /// Every slot of the matching host is taken.
    AtCapacity,
    /// The matching host runs as many workers as the user allows there (#967), fewer than its
    /// cores would take. Ends by itself; [`WaitLimit`] names the machine and its maximum.
    HostLimit,
    /// `max_workers` run over all hosts.
    GlobalLimit,
    /// Every machine that would take the issue lacks a command it needs (its `tool:` labels,
    /// `machine_tools`), e.g. after a worker handed it back with `gitoodo worker needs`. Ends by
    /// itself once the command is installed on one of them; ranked after the host checks, as it
    /// is checked after the machine choice.
    ToolMissing,
    /// Not a host check: the repository is at its fair share of the worker slots while another
    /// repository below its share has ready work (#959). Set by the dispatcher's planner
    /// ([`super::fair`]), never by [`place`]; ends by itself.
    RepoShare,
}

impl WaitReason {
    /// Every reason, in check order.
    pub const ALL: [Self; 19] = [
        Self::UnknownHost,
        Self::NoPlatform,
        Self::OsMismatch,
        Self::TestMachine,
        Self::Offline,
        Self::Sleeping,
        Self::MachinePaused,
        Self::DiskLow,
        Self::BuildBudget,
        Self::UpdatePending,
        Self::AgentMissing,
        Self::UsageGate,
        Self::LoginExpired,
        Self::LowMemory,
        Self::AtCapacity,
        Self::HostLimit,
        Self::GlobalLimit,
        Self::ToolMissing,
        Self::RepoShare,
    ];

    /// Stable name (the wire spelling).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::UnknownHost => "unknown_host",
            Self::NoPlatform => "no_platform",
            Self::OsMismatch => "os_mismatch",
            Self::TestMachine => "test_machine",
            Self::Offline => "offline",
            Self::Sleeping => "sleeping",
            Self::MachinePaused => "machine_paused",
            Self::DiskLow => "disk_low",
            Self::BuildBudget => "build_budget",
            Self::UpdatePending => "update_pending",
            Self::AgentMissing => "agent_missing",
            Self::UsageGate => "usage_gate",
            Self::LoginExpired => "login_expired",
            Self::LowMemory => "low_memory",
            Self::AtCapacity => "at_capacity",
            Self::HostLimit => "host_limit",
            Self::GlobalLimit => "global_limit",
            Self::ToolMissing => "tool_missing",
            Self::RepoShare => "repo_share",
        }
    }

    /// Whether only the user can end this wait, so it is worth a notification. Waits for a free
    /// slot, memory or the usage window end by themselves (#735).
    #[must_use]
    pub const fn needs_user(self) -> bool {
        matches!(
            self,
            Self::UnknownHost
                | Self::OsMismatch
                | Self::TestMachine
                | Self::Offline
                | Self::DiskLow
                | Self::BuildBudget
                | Self::AgentMissing
                | Self::LoginExpired
                | Self::ToolMissing
        )
    }

    /// One English sentence for the dispatcher log. `local` lists this machine's names (its name
    /// first, `local` last), `satellites` the configured satellite names.
    #[must_use]
    pub fn describe(
        self,
        constraint: &Constraint,
        local: &[String],
        satellites: &[String],
    ) -> String {
        if self == Self::RepoShare {
            return "waiting for a free slot of this repository: other repositories with Autopilot on are below their fair share".to_owned();
        }
        let target = match (&constraint.host, &constraint.os) {
            (Some(h), Some(o)) => format!("host `{h}` on {o}"),
            (Some(h), None) => format!("host `{h}`"),
            (None, Some(o)) => format!("a {o} host"),
            (None, None) => "a host".to_owned(),
        };
        let detail = match self {
            Self::UnknownHost => {
                let satellites = if satellites.is_empty() {
                    "none".to_owned()
                } else {
                    satellites.join(", ")
                };
                format!(
                    "no host with that name (this machine answers to {}; satellites: {satellites})",
                    local
                        .iter()
                        .map(|n| format!("`{n}`"))
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            }
            Self::NoPlatform => format!(
                "no worker machine runs {} yet",
                constraint.platform().unwrap_or("that system")
            ),
            Self::OsMismatch => "the host runs another operating system".to_owned(),
            Self::TestMachine => "test machine: runs no AI workers".to_owned(),
            Self::Offline => "the host does not answer".to_owned(),
            Self::Sleeping => "the host needs to wake up".to_owned(),
            Self::MachinePaused => {
                "the host is paused after a failed start until its retry".to_owned()
            }
            Self::DiskLow => "the host's disk is nearly full".to_owned(),
            Self::BuildBudget => {
                "the build this repository's next worker would make does not fit on the host without eating into what stays free for you".to_owned()
            }
            Self::UpdatePending => {
                "the worker machine runs an older Gitoodo build and is being updated".to_owned()
            }
            Self::AgentMissing => "the coding agent is missing or signed out there".to_owned(),
            Self::UsageGate => "the agent's usage limit is reached there".to_owned(),
            Self::LoginExpired => {
                "the agent's login there no longer works; sign in again on that machine".to_owned()
            }
            Self::LowMemory => "too little free memory there".to_owned(),
            Self::AtCapacity => "every slot there is taken".to_owned(),
            Self::HostLimit => "it runs the most workers set for it".to_owned(),
            Self::GlobalLimit => "the worker limit over all hosts is reached".to_owned(),
            Self::ToolMissing => format!(
                "no machine that takes it has {}",
                constraint
                    .tools
                    .iter()
                    .map(|t| format!("`{t}`"))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            Self::RepoShare => String::new(),
        };
        format!("waiting for {target}: {detail}")
    }
}

/// The first check a host fails (in [`WaitReason`] order), or `None` when it may take a worker.
/// The dispatcher also logs it for a machine with free slots that takes no worker
/// (`dispatch.host_rejected`).
#[must_use]
pub fn unmet(host: &HostCandidate, limits: &Limits) -> Option<WaitReason> {
    if host.test_machine {
        Some(WaitReason::TestMachine)
    } else if !host.online {
        Some(if host.sleeping {
            WaitReason::Sleeping
        } else {
            WaitReason::Offline
        })
    } else if host.paused {
        Some(WaitReason::MachinePaused)
    } else if host.disk_low {
        Some(WaitReason::DiskLow)
    } else if host.outdated {
        Some(WaitReason::UpdatePending)
    } else if host.agent_missing {
        Some(WaitReason::AgentMissing)
    } else if host.login_expired {
        Some(WaitReason::LoginExpired)
    } else if host.login_locked {
        Some(WaitReason::UsageGate)
    } else if host.free_memory_mb < limits.min_free_memory_mb {
        Some(WaitReason::LowMemory)
    } else if host.at_own_limit(limits) {
        Some(WaitReason::HostLimit)
    } else if host.running >= host.capacity(limits) {
        Some(WaitReason::AtCapacity)
    } else {
        None
    }
}

/// [`unmet`] for an issue with this constraint: also a host on which its repository is held back
/// (paused for this issue only), and a host without room for the build output its repository's
/// worker would make (#1804), checked right after the disk.
#[must_use]
pub fn unmet_for(
    host: &HostCandidate,
    constraint: &Constraint,
    limits: &Limits,
) -> Option<WaitReason> {
    let reason = unmet(host, limits);
    if reason.is_some_and(|r| r <= WaitReason::DiskLow) {
        return reason;
    }
    if reason.is_none_or(|r| r > WaitReason::MachinePaused) && constraint.held_on.contains(&host.id)
    {
        return Some(WaitReason::MachinePaused);
    }
    if constraint.build_held(host) {
        return Some(WaitReason::BuildBudget);
    }
    reason
}

/// The hosts an issue with this constraint may run on, before any load check, or why none:
/// the named machine (or every machine of the `host:` platform) that runs the `os:` system.
fn matching<'a>(
    hosts: &'a [HostCandidate],
    constraint: &Constraint,
) -> Result<Vec<&'a HostCandidate>, WaitReason> {
    // An exact machine name wins; a `host:` value that names no machine but a platform
    // (`host:mac`) takes every host with that system.
    let mut named: Vec<_> = hosts.iter().filter(|h| constraint.names(h)).collect();
    if named.is_empty()
        && let Some(platform) = &constraint.host_platform
    {
        named = hosts
            .iter()
            .filter(|h| Constraint::on_platform(h, platform))
            .collect();
    }
    if named.is_empty() {
        return Err(match (&constraint.host, &constraint.host_platform) {
            (Some(_), None) => WaitReason::UnknownHost,
            (Some(_), Some(_)) => WaitReason::NoPlatform,
            (None, _) if constraint.os.is_some() => WaitReason::NoPlatform,
            (None, _) => WaitReason::OsMismatch,
        });
    }
    let matching: Vec<_> = named
        .into_iter()
        .filter(|h| constraint.os_fits(h))
        .collect();
    if matching.is_empty() {
        // Without a `host:` label every host was a candidate, so none runs the `os:` system;
        // with one, the labels contradict each other.
        return Err(if constraint.host.is_none() {
            WaitReason::NoPlatform
        } else {
            WaitReason::OsMismatch
        });
    }
    let equipped: Vec<_> = matching
        .into_iter()
        .filter(|h| constraint.has_tools(h))
        .collect();
    if equipped.is_empty() {
        return Err(WaitReason::ToolMissing);
    }
    Ok(equipped)
}

/// The matching host the user's own maximum holds full (#967), when that is why an issue waits
/// ([`WaitReason::HostLimit`]); the dispatcher names it and its maximum.
#[must_use]
pub fn held_by_limit<'a>(
    hosts: &'a [HostCandidate],
    constraint: &Constraint,
    limits: &Limits,
) -> Option<&'a HostCandidate> {
    matching(hosts, constraint)
        .ok()?
        .into_iter()
        .find(|h| unmet_for(h, constraint, limits) == Some(WaitReason::HostLimit))
}

/// The matching hosts whose own state is why an issue waits (`reason`: [`WaitReason::Offline`],
/// [`WaitReason::MachinePaused`], [`WaitReason::DiskLow`], [`WaitReason::BuildBudget`]), in
/// their order, so the log, the wait
/// file and the app name the machine instead of a general "offline" (#1643).
#[must_use]
pub fn held_by<'a>(
    hosts: &'a [HostCandidate],
    constraint: &Constraint,
    limits: &Limits,
    reason: WaitReason,
) -> Vec<&'a HostCandidate> {
    if !matches!(
        reason,
        WaitReason::Offline
            | WaitReason::Sleeping
            | WaitReason::MachinePaused
            | WaitReason::DiskLow
            | WaitReason::BuildBudget
    ) {
        return Vec::new();
    }
    matching(hosts, constraint)
        .map(|hosts| {
            hosts
                .into_iter()
                .filter(|h| unmet_for(h, constraint, limits) == Some(reason))
                .collect()
        })
        .unwrap_or_default()
}

/// The matching host whose agent login expired ([`WaitReason::LoginExpired`]), when that is
/// why an issue waits: it answers and has the agent, but its login no longer works.
#[must_use]
pub fn expired_login<'a>(
    hosts: &'a [HostCandidate],
    constraint: &Constraint,
) -> Option<&'a HostCandidate> {
    matching(hosts, constraint)
        .ok()?
        .into_iter()
        .find(|h| h.takes_work() && !h.agent_missing && h.login_expired)
}

/// The machines an issue could run on if its `host:` label named them instead (or were gone):
/// every host whose system fits the `os:` label (all of them without one), in their order. With
/// `working`, only those that answer, have the agent and a login that works. A test machine is
/// never one of them: no issue runs there.
#[must_use]
pub fn other_hosts<'a>(
    hosts: &'a [HostCandidate],
    constraint: &Constraint,
    working: bool,
) -> Vec<&'a HostCandidate> {
    hosts
        .iter()
        .filter(|h| !h.test_machine && constraint.os_fits(h))
        .filter(|h| !working || (h.takes_work() && !h.agent_missing && !h.login_expired))
        .collect()
}

/// The commands of the issue's `tool:` labels that stand between it and a machine
/// ([`WaitReason::ToolMissing`]): of the machines that would take it otherwise (its `host:` and
/// `os:` fit, online, the agent there), those the one closest to it lacks, in label order. So the
/// person reads what to install on one machine, not every command the issue names (`flutter`,
/// which every machine has, stays out). Without such a machine, all of the labels' commands.
#[must_use]
pub fn missing_tools(hosts: &[HostCandidate], constraint: &Constraint) -> Vec<String> {
    let lacked = |h: &HostCandidate| -> Vec<String> {
        constraint
            .tools
            .iter()
            .filter(|t| h.lacks.contains(*t))
            .cloned()
            .collect()
    };
    hosts
        .iter()
        .filter(|h| constraint.names(h) || constraint.host.is_none())
        .filter(|h| constraint.os_fits(h))
        .filter(|h| h.takes_work() && !h.agent_missing)
        .map(lacked)
        .filter(|l| !l.is_empty())
        .min_by_key(Vec::len)
        .unwrap_or_else(|| constraint.tools.clone())
}

/// The machines a command wait ([`WaitReason::ToolMissing`]) could run on if the person says so
/// ("Run on …"): those that would take the issue but for its `tool:` labels (its `host:` and
/// `os:` fit, online, the agent there, signed in), the one lacking the fewest commands first.
#[must_use]
pub fn tool_hosts<'a>(
    hosts: &'a [HostCandidate],
    constraint: &Constraint,
) -> Vec<&'a HostCandidate> {
    let mut fitting: Vec<&HostCandidate> = hosts
        .iter()
        .filter(|h| constraint.names(h) || constraint.host.is_none())
        .filter(|h| constraint.os_fits(h))
        .filter(|h| h.takes_work() && !h.agent_missing && !h.login_expired)
        .collect();
    fitting.sort_by_key(|h| {
        constraint
            .tools
            .iter()
            .filter(|t| h.lacks.contains(*t))
            .count()
    });
    fitting
}

/// Picks the host for an issue, or says why none takes it. A host qualifies when it matches the
/// constraint, is online, has the agent, its login is not locked, has enough free memory and a
/// free slot, and none of the commands the issue needs is missing there; the global count must
/// be below the limit. Among those a host reaching the requested desktop wins, then one with the worktree, then one that
/// has the commands the repository's workers needed before, then the lowest load (`running / capacity`), then fewer workers, then the
/// smaller id.
///
/// # Errors
/// No host takes the issue; the reason is that of the matching host that got furthest.
pub fn place<'a>(
    hosts: &'a [HostCandidate],
    constraint: &Constraint,
    running_global: u32,
    limits: &Limits,
) -> Result<&'a HostCandidate, WaitReason> {
    let matching = matching(hosts, constraint)?;
    if running_global >= limits.max_workers {
        return Err(WaitReason::GlobalLimit);
    }
    let mut furthest = WaitReason::TestMachine;
    let mut best: Option<&HostCandidate> = None;
    for host in matching {
        if let Some(reason) = unmet_for(host, constraint, limits) {
            furthest = furthest.max(reason);
            continue;
        }
        let better = best.is_none_or(|b| {
            let (ca, cb) = (
                u64::from(host.capacity(limits)),
                u64::from(b.capacity(limits)),
            );
            // running_a / ca < running_b / cb, cross-multiplied.
            let load = (u64::from(host.running) * cb).cmp(&(u64::from(b.running) * ca));
            constraint
                .desktop_hosts
                .contains(&b.id)
                .cmp(&constraint.desktop_hosts.contains(&host.id))
                .then(b.has_worktree.cmp(&host.has_worktree))
                .then(
                    constraint
                        .has_preferred(b)
                        .cmp(&constraint.has_preferred(host)),
                )
                .then(load)
                .then(host.running.cmp(&b.running))
                .then_with(|| host.id.cmp(&b.id))
                .is_lt()
        });
        if better {
            best = Some(host);
        }
    }
    best.ok_or(furthest)
}

/// [`place`] without the reason: the host for an issue, or `None` when no host fits (the issue
/// is skipped, never stalls the queue).
#[must_use]
pub fn choose_host<'a>(
    hosts: &'a [HostCandidate],
    constraint: &Constraint,
    running_global: u32,
    limits: &Limits,
) -> Option<&'a HostCandidate> {
    place(hosts, constraint, running_global, limits).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIMITS: Limits = Limits {
        cores_per_worker: 2,
        max_workers: 8,
        min_free_memory_mb: 1536,
    };

    fn host(id: &str, cores: u32, running: u32) -> HostCandidate {
        HostCandidate {
            id: id.to_owned(),
            online: true,
            cores,
            free_memory_mb: 8000,
            running,
            os: "macos".to_owned(),
            ..HostCandidate::default()
        }
    }

    fn pick(hosts: &[HostCandidate], c: &Constraint, global: u32) -> Option<String> {
        choose_host(hosts, c, global, &LIMITS).map(|h| h.id.clone())
    }

    #[test]
    fn desktop_preference_respects_reachability_and_worker_constraints() {
        let desktop =
            |name: &str, platform: &str, own, needs_permission| crate::desktop_turn::Desktop {
                name: name.into(),
                platform: platform.into(),
                own,
                needs_permission,
                guard: 0,
            };
        let desktops = [
            desktop("studio", "macos", true, false),
            desktop("lab", "windows", false, false),
            desktop("locked", "windows", false, true),
        ];
        for label in ["area:ui", "bereich:ui"] {
            assert!(desktop_work(&[label.into()], None));
        }
        assert!(desktop_work(&[], Some("windows")));
        assert!(!desktop_work(&["area:docs".into()], None));
        let preferred = desktop_hosts(&desktops, Some("windows"));
        assert_eq!(preferred, BTreeSet::from([LOCAL_ID.into(), "lab".into()]));
        assert_eq!(
            desktop_hosts(&desktops, Some("macos")),
            BTreeSet::from([LOCAL_ID.into()])
        );
        assert!(desktop_hosts(&desktops, Some("linux")).is_empty());

        let hosts = [
            host("headless", 8, 0),
            host("lab", 8, 1),
            host(LOCAL_ID, 8, 2),
        ];
        let mut c = Constraint::default();
        assert_eq!(pick(&hosts, &c, 0).as_deref(), Some("headless"));
        c.desktop_hosts = preferred;
        assert_eq!(pick(&hosts, &c, 0).as_deref(), Some("lab"));
        assert_eq!(pick(&hosts[..1], &c, 0).as_deref(), Some("headless"));
        c.host = Some("headless".into());
        assert_eq!(pick(&hosts, &c, 0).as_deref(), Some("headless"));
    }

    #[test]
    fn labels_route_to_matching_host_only() {
        let mut win = host("win", 8, 0);
        win.os = "windows".to_owned();
        let hosts = [host("mac", 8, 1), win];
        let by = |labels: &[&str]| pick(&hosts, &Constraint::from_labels(labels), 0);
        assert_eq!(by(&["os:windows"]).as_deref(), Some("win"));
        assert_eq!(by(&["os:darwin"]).as_deref(), Some("mac"));
        assert_eq!(by(&["os:linux"]), None);
        assert_eq!(by(&["host:mac", "ready"]).as_deref(), Some("mac"));
        assert_eq!(by(&["host:nas"]), None);
        assert_eq!(by(&["ready"]).as_deref(), Some("win"));
    }

    #[test]
    fn capacity_is_cores_over_two_and_at_least_one() {
        for (cores, want) in [(1, 1), (2, 1), (3, 1), (4, 2), (10, 5), (0, 1)] {
            assert_eq!(host_capacity(cores, &LIMITS), want, "{cores} cores");
        }
    }

    type Case = (
        &'static str,
        Vec<HostCandidate>,
        Constraint,
        u32,
        Option<&'static str>,
    );

    #[test]
    #[expect(clippy::too_many_lines, reason = "one data table")]
    fn table() {
        let none = Constraint::default();
        let cases: Vec<Case> = vec![
            ("empty", vec![], none.clone(), 0, None),
            ("single", vec![host("a", 8, 0)], none.clone(), 0, Some("a")),
            (
                "global limit reached",
                vec![host("a", 8, 0)],
                none.clone(),
                8,
                None,
            ),
            (
                "global limit one below",
                vec![host("a", 8, 0)],
                none.clone(),
                7,
                Some("a"),
            ),
            ("host full", vec![host("a", 4, 2)], none.clone(), 2, None),
            (
                "one core host takes one",
                vec![host("a", 1, 0)],
                none.clone(),
                0,
                Some("a"),
            ),
            (
                "offline skipped",
                vec![
                    HostCandidate {
                        online: false,
                        ..host("a", 8, 0)
                    },
                    host("b", 8, 3),
                ],
                none.clone(),
                3,
                Some("b"),
            ),
            (
                "low memory skipped",
                vec![
                    HostCandidate {
                        free_memory_mb: 1535,
                        ..host("a", 8, 0)
                    },
                    host("b", 8, 3),
                ],
                none.clone(),
                3,
                Some("b"),
            ),
            (
                "memory exactly at minimum is enough",
                vec![HostCandidate {
                    free_memory_mb: 1536,
                    ..host("a", 8, 0)
                }],
                none.clone(),
                0,
                Some("a"),
            ),
            (
                "locked login skipped",
                vec![
                    HostCandidate {
                        login_locked: true,
                        ..host("a", 8, 0)
                    },
                    host("b", 8, 3),
                ],
                none.clone(),
                3,
                Some("b"),
            ),
            (
                "least loaded by ratio",
                vec![host("a", 8, 2), host("b", 16, 3)],
                none.clone(),
                5,
                Some("b"),
            ),
            (
                "worktree beats load",
                vec![
                    host("a", 8, 0),
                    HostCandidate {
                        has_worktree: true,
                        ..host("b", 8, 3)
                    },
                ],
                none.clone(),
                3,
                Some("b"),
            ),
            (
                "worktree host full falls back",
                vec![
                    host("a", 8, 0),
                    HostCandidate {
                        has_worktree: true,
                        ..host("b", 2, 1)
                    },
                ],
                none.clone(),
                1,
                Some("a"),
            ),
            (
                "tie broken by id",
                vec![host("b", 8, 1), host("a", 8, 1)],
                none.clone(),
                2,
                Some("a"),
            ),
            (
                "equal ratio prefers fewer workers",
                vec![host("a", 8, 2), host("b", 4, 1)],
                none.clone(),
                3,
                Some("b"),
            ),
            (
                "os constraint",
                vec![
                    host("a", 8, 0),
                    HostCandidate {
                        os: "windows".to_owned(),
                        ..host("w", 8, 3)
                    },
                ],
                Constraint {
                    os: Some("windows".to_owned()),
                    ..Constraint::default()
                },
                3,
                Some("w"),
            ),
            (
                "host constraint pins even when busier",
                vec![host("a", 8, 0), host("b", 8, 3)],
                Constraint {
                    host: Some("b".to_owned()),
                    ..Constraint::default()
                },
                3,
                Some("b"),
            ),
            (
                "constraint without match",
                vec![host("a", 8, 0)],
                Constraint {
                    os: Some("linux".to_owned()),
                    ..Constraint::default()
                },
                0,
                None,
            ),
        ];
        for (name, hosts, constraint, global, want) in cases {
            assert_eq!(pick(&hosts, &constraint, global).as_deref(), want, "{name}");
        }
    }

    /// This machine as the dispatcher builds it: id `local`, its name and aliases (#750).
    fn this_machine(names: &[&str]) -> HostCandidate {
        HostCandidate {
            aliases: names.iter().map(|n| (*n).to_owned()).collect(),
            ..host(LOCAL_ID, 8, 0)
        }
    }

    #[test]
    fn the_matcher_knows_name_alias_local_and_ignores_case() {
        let aliases = ["mac".to_owned(), "studio".to_owned()];
        for label in ["mac", "MAC", "Mac", " studio ", "local", "LOCAL"] {
            assert!(names_host(label, LOCAL_ID, &aliases), "{label}");
        }
        for label in ["ubu", "", "mac2", "loc"] {
            assert!(!names_host(label, LOCAL_ID, &aliases), "{label}");
        }
        assert!(names_host("win", "win", &[] as &[String]));
    }

    #[test]
    fn a_host_label_with_the_local_name_runs_here_without_satellites() {
        let hosts = [this_machine(&["mac"])];
        let by = |labels: &[&str]| pick(&hosts, &Constraint::from_labels(labels), 0);
        assert_eq!(by(&["host:mac"]).as_deref(), Some(LOCAL_ID));
        assert_eq!(by(&["host:Mac"]).as_deref(), Some(LOCAL_ID));
        assert_eq!(by(&["host:local"]).as_deref(), Some(LOCAL_ID));
        assert_eq!(by(&["host:nas"]), None, "an unknown host keeps waiting");
        assert_eq!(
            place(&hosts, &Constraint::from_labels(&["host:nas"]), 0, &LIMITS).map(|h| &h.id),
            Err(WaitReason::UnknownHost)
        );
    }

    #[test]
    fn every_wait_names_its_reason() {
        let pinned = |host: &str| Constraint::from_labels(&[format!("host:{host}")]);
        let on = |os: &str| Constraint::from_labels(&[format!("os:{os}")]);
        let full = host_capacity(8, &LIMITS);
        let offline = HostCandidate {
            online: false,
            ..host("ubu", 8, 0)
        };
        let sleeping = HostCandidate {
            sleeping: true,
            ..offline.clone()
        };
        let cases: Vec<(&str, Vec<HostCandidate>, Constraint, u32, WaitReason)> = vec![
            (
                "unknown host",
                vec![this_machine(&["mac"])],
                pinned("nas"),
                0,
                WaitReason::UnknownHost,
            ),
            (
                "no host with that os",
                vec![this_machine(&["mac"])],
                on("linux"),
                0,
                WaitReason::NoPlatform,
            ),
            (
                "no host for the platform alias",
                vec![this_machine(&["studio"])],
                Constraint::from_labels(&["host:win"]),
                0,
                WaitReason::NoPlatform,
            ),
            (
                "named host on another os",
                vec![this_machine(&["mac"])],
                Constraint::from_labels(&["os:windows", "host:mac"]),
                0,
                WaitReason::OsMismatch,
            ),
            (
                "test machine",
                vec![HostCandidate {
                    test_machine: true,
                    ..host("lab", 8, 0)
                }],
                pinned("lab"),
                0,
                WaitReason::TestMachine,
            ),
            (
                "offline",
                vec![offline],
                pinned("ubu"),
                0,
                WaitReason::Offline,
            ),
            (
                "sleeping",
                vec![sleeping],
                pinned("ubu"),
                0,
                WaitReason::Sleeping,
            ),
            (
                "agent missing",
                vec![HostCandidate {
                    agent_missing: true,
                    ..this_machine(&["mac"])
                }],
                pinned("mac"),
                0,
                WaitReason::AgentMissing,
            ),
            (
                "an older build being updated",
                vec![HostCandidate {
                    outdated: true,
                    agent_missing: true,
                    ..host("mini", 8, 0)
                }],
                pinned("mini"),
                0,
                WaitReason::UpdatePending,
            ),
            (
                "usage gate",
                vec![HostCandidate {
                    login_locked: true,
                    ..this_machine(&["mac"])
                }],
                pinned("mac"),
                0,
                WaitReason::UsageGate,
            ),
            (
                "low memory",
                vec![HostCandidate {
                    free_memory_mb: 10,
                    ..this_machine(&["mac"])
                }],
                pinned("mac"),
                0,
                WaitReason::LowMemory,
            ),
            (
                "at capacity",
                vec![HostCandidate {
                    running: full,
                    ..this_machine(&["mac"])
                }],
                pinned("mac"),
                full,
                WaitReason::AtCapacity,
            ),
            (
                "at its own maximum",
                vec![HostCandidate {
                    running: 1,
                    max_workers: Some(1),
                    ..this_machine(&["mac"])
                }],
                pinned("mac"),
                1,
                WaitReason::HostLimit,
            ),
            (
                "global limit",
                vec![this_machine(&["mac"])],
                pinned("mac"),
                8,
                WaitReason::GlobalLimit,
            ),
        ];
        let mut seen = std::collections::BTreeSet::new();
        for (name, hosts, constraint, global, want) in cases {
            assert_eq!(
                place(&hosts, &constraint, global, &LIMITS).map(|h| h.id.clone()),
                Err(want),
                "{name}"
            );
            seen.insert(want);
        }
        // `RepoShare` is the dispatcher's fair share (#959), not a host check; `LoginExpired`,
        // `ToolMissing`, `MachinePaused`, `DiskLow` and `BuildBudget` have their own tests below.
        assert_eq!(
            seen.len(),
            WaitReason::ALL.len() - 6,
            "every reason is covered"
        );
        assert!(!seen.contains(&WaitReason::RepoShare));
    }

    #[test]
    fn the_host_that_got_furthest_names_the_reason() {
        let full = host_capacity(8, &LIMITS);
        let hosts = [
            HostCandidate {
                online: false,
                os: "linux".into(),
                ..host("a", 8, 0)
            },
            HostCandidate {
                running: full,
                os: "linux".into(),
                ..host("b", 8, 0)
            },
        ];
        let linux = Constraint {
            os: Some("linux".to_owned()),
            ..Constraint::default()
        };
        assert_eq!(
            place(&hosts, &linux, full, &LIMITS).map(|h| h.id.clone()),
            Err(WaitReason::AtCapacity)
        );
    }

    #[test]
    fn the_wait_names_what_the_closest_machine_lacks_not_every_label() {
        let lacking = |id: &str, tools: &[&str]| HostCandidate {
            lacks: tools.iter().map(|t| (*t).to_owned()).collect(),
            ..host(id, 8, 0)
        };
        let needs = Constraint::from_labels(&["tool:flutter", "tool:pod"]);
        let hosts = [
            lacking("studio", &["pod"]),
            lacking("box", &["flutter", "pod"]),
        ];
        assert_eq!(missing_tools(&hosts, &needs), ["pod"]);
        // A machine that is off or has no agent is no way out.
        let off = HostCandidate {
            online: false,
            ..lacking("studio", &["pod"])
        };
        assert_eq!(
            missing_tools(&[off, hosts[1].clone()], &needs),
            ["flutter", "pod"]
        );
        assert_eq!(missing_tools(&[], &needs), ["flutter", "pod"]);
        // Pinned to a machine: what that one lacks.
        let pinned = Constraint::from_labels(&["tool:flutter", "tool:pod", "host:box"]);
        assert_eq!(missing_tools(&hosts, &pinned), ["flutter", "pod"]);
        // "Run on …": the machines that would take it but for the commands, closest first.
        let ids = |list: Vec<&HostCandidate>| list.iter().map(|h| h.id.clone()).collect::<Vec<_>>();
        let reversed = [hosts[1].clone(), hosts[0].clone()];
        assert_eq!(ids(tool_hosts(&reversed, &needs)), ["studio", "box"]);
        assert_eq!(ids(tool_hosts(&hosts, &pinned)), ["box"]);
        let expired = HostCandidate {
            login_expired: true,
            ..lacking("studio", &["pod"])
        };
        assert!(tool_hosts(&[expired], &needs).is_empty());
    }

    /// #994: a login the agent calls dead names the wait, even with the usage gate shut, and of
    /// several machines it wins over a usage limit elsewhere: only a person ends it.
    #[test]
    fn a_dead_login_names_the_wait_over_a_usage_limit() {
        let dead = HostCandidate {
            login_expired: true,
            login_locked: true,
            ..this_machine(&["mac"])
        };
        assert_eq!(
            place(&[dead], &Constraint::from_labels(&["host:mac"]), 0, &LIMITS)
                .map(|h| h.id.clone()),
            Err(WaitReason::LoginExpired)
        );
        let hosts = [
            HostCandidate {
                login_locked: true,
                os: "windows".into(),
                ..host("a", 8, 0)
            },
            HostCandidate {
                login_expired: true,
                os: "windows".into(),
                ..host("b", 8, 0)
            },
        ];
        assert_eq!(
            place(
                &hosts,
                &Constraint::from_labels(&["os:windows"]),
                0,
                &LIMITS
            )
            .map(|h| h.id.clone()),
            Err(WaitReason::LoginExpired)
        );
        assert!(WaitReason::LoginExpired > WaitReason::UsageGate);
    }

    #[test]
    fn only_waits_the_user_must_end_notify_and_the_log_names_the_label() {
        let user: Vec<_> = WaitReason::ALL.iter().filter(|r| r.needs_user()).collect();
        assert_eq!(
            user,
            [
                &WaitReason::UnknownHost,
                &WaitReason::OsMismatch,
                &WaitReason::TestMachine,
                &WaitReason::Offline,
                &WaitReason::DiskLow,
                &WaitReason::BuildBudget,
                &WaitReason::AgentMissing,
                &WaitReason::LoginExpired,
                &WaitReason::ToolMissing
            ]
        );
        let line = WaitReason::UnknownHost.describe(
            &Constraint {
                host: Some("mac".into()),
                ..Constraint::default()
            },
            &["studio".into(), LOCAL_ID.into()],
            &[],
        );
        assert_eq!(
            line,
            "waiting for host `mac`: no host with that name (this machine answers to `studio`, `local`; satellites: none)"
        );
        for reason in WaitReason::ALL {
            let wire = serde_json::to_string(&reason).unwrap();
            assert_eq!(wire, format!("\"{}\"", reason.as_str()));
        }
    }

    /// #1643: a machine that answers but is paused or nearly full is not "offline": the wait
    /// names its own reason and the machine, and it offers no slots.
    #[test]
    fn a_full_disk_or_a_pause_is_no_offline_machine() {
        let windows = |id: &str| HostCandidate {
            os: "windows".into(),
            ..host(id, 8, 0)
        };
        let full = HostCandidate {
            disk_low: true,
            ..windows("hpbox")
        };
        let gone = HostCandidate {
            online: false,
            ..windows("old")
        };
        let hosts = [gone.clone(), full.clone()];
        let wanted = Constraint::from_labels(&["os:windows"]);
        assert_eq!(
            place(&hosts, &wanted, 0, &LIMITS).map(|h| h.id.clone()),
            Err(WaitReason::DiskLow)
        );
        let ids = |list: Vec<&HostCandidate>| list.iter().map(|h| h.id.clone()).collect::<Vec<_>>();
        assert_eq!(
            ids(held_by(&hosts, &wanted, &LIMITS, WaitReason::DiskLow)),
            ["hpbox"]
        );
        assert_eq!(
            ids(held_by(&hosts, &wanted, &LIMITS, WaitReason::Offline)),
            ["old"]
        );
        assert!(held_by(&hosts, &wanted, &LIMITS, WaitReason::AtCapacity).is_empty());
        let paused = HostCandidate {
            paused: true,
            ..windows("hpbox")
        };
        assert_eq!(
            place(&[gone, paused.clone()], &wanted, 0, &LIMITS).map(|h| h.id.clone()),
            Err(WaitReason::MachinePaused)
        );
        assert!(
            !WaitReason::MachinePaused.needs_user(),
            "ends with its retry"
        );
        assert_eq!(slots(&[full, paused], &LIMITS), 0);
        // In check order: offline before paused, paused before a full disk, a full disk before
        // an update under way.
        let all = |online: bool, paused: bool| HostCandidate {
            online,
            paused,
            disk_low: true,
            outdated: true,
            ..windows("a")
        };
        assert_eq!(unmet(&all(false, true), &LIMITS), Some(WaitReason::Offline));
        assert_eq!(
            unmet(&all(true, true), &LIMITS),
            Some(WaitReason::MachinePaused)
        );
        assert_eq!(unmet(&all(true, false), &LIMITS), Some(WaitReason::DiskLow));
        assert!(
            WaitReason::DiskLow
                .describe(&wanted, &[], &[])
                .contains("disk")
        );
    }

    /// #1804: a full build budget holds back only the repositories whose build does not fit,
    /// names its own reason (never "disk nearly full") and leaves the machine's slots counted.
    #[test]
    fn a_full_build_budget_holds_only_the_repositories_whose_build_does_not_fit() {
        const GIB: u64 = 1024 * 1024 * 1024;
        let studio = HostCandidate {
            build_room: Some(30 * GIB),
            ..host("studio", 8, 0)
        };
        let hosts = [studio.clone()];
        let big = Constraint::default().building(76 * GIB);
        let small = Constraint::default().building(20 * GIB);
        assert_eq!(
            place(&hosts, &big, 0, &LIMITS).map(|h| h.id.clone()),
            Err(WaitReason::BuildBudget)
        );
        assert_eq!(
            place(&hosts, &small, 0, &LIMITS).map(|h| h.id.clone()),
            Ok("studio".to_owned())
        );
        // Unknown build output never holds an issue back, nor does a host without a limit.
        assert!(place(&hosts, &Constraint::default(), 0, &LIMITS).is_ok());
        let free = HostCandidate {
            build_room: None,
            ..host("free", 8, 0)
        };
        assert!(place(std::slice::from_ref(&free), &big, 0, &LIMITS).is_ok());
        // Another machine with room takes the big one.
        let both = [studio.clone(), free];
        assert_eq!(
            place(&both, &big, 0, &LIMITS).map(|h| h.id.clone()),
            Ok("free".to_owned())
        );
        let ids = |list: Vec<&HostCandidate>| list.iter().map(|h| h.id.clone()).collect::<Vec<_>>();
        assert_eq!(
            ids(held_by(&hosts, &big, &LIMITS, WaitReason::BuildBudget)),
            ["studio"]
        );
        assert!(held_by(&hosts, &small, &LIMITS, WaitReason::BuildBudget).is_empty());
        assert!(studio.takes_work());
        assert_eq!(
            slots(&hosts, &LIMITS),
            LIMITS.max_workers.min(studio.capacity(&LIMITS))
        );
        // After a full disk, before everything that follows it.
        let full = HostCandidate {
            disk_low: true,
            ..studio.clone()
        };
        assert_eq!(unmet_for(&full, &big, &LIMITS), Some(WaitReason::DiskLow));
        let busy = HostCandidate {
            agent_missing: true,
            ..studio
        };
        assert_eq!(
            unmet_for(&busy, &big, &LIMITS),
            Some(WaitReason::BuildBudget)
        );
        assert_eq!(
            unmet_for(&busy, &small, &LIMITS),
            Some(WaitReason::AgentMissing)
        );
        let line = WaitReason::BuildBudget.describe(&big, &[], &[]);
        assert!(line.contains("stays free for you"), "{line}");
        assert!(!line.contains("disk"), "{line}");
    }

    /// A repository held back on one machine (a start confirmation from its own settings) goes
    /// to another machine; the held machine keeps taking every other repository.
    #[test]
    fn a_held_repository_skips_only_its_machine() {
        let hosts = [host("mbs", 8, 0), host("hp", 8, 0)];
        let held = Constraint::default().held_on(vec!["mbs".to_owned()]);
        let first = place(&hosts[..1], &held, 0, &LIMITS).map(|h| h.id.clone());
        assert_eq!(first, Err(WaitReason::MachinePaused));
        assert_eq!(
            place(&hosts, &held, 0, &LIMITS).map(|h| h.id.clone()),
            Ok("hp".to_owned())
        );
        assert_eq!(
            place(&hosts[..1], &Constraint::default(), 0, &LIMITS).map(|h| h.id.clone()),
            Ok("mbs".to_owned())
        );
        let offline = HostCandidate {
            online: false,
            ..host("mbs", 8, 0)
        };
        assert_eq!(
            unmet_for(&offline, &held, &LIMITS),
            Some(WaitReason::Offline),
            "offline says more than the hold"
        );
    }

    #[test]
    fn machine_places_name_this_computer_and_count_each_machine() {
        let local = HostCandidate {
            disk_low: true,
            ..capped("local", 8, 2, Some(3))
        };
        let away = HostCandidate {
            online: false,
            ..host("hpbox", 4, 1)
        };
        let places = machine_places(&[local, away], &LIMITS, "local", "studio");
        assert_eq!(places.len(), 2);
        assert_eq!(places[0].name, "studio");
        assert!(places[0].local && places[0].online && places[0].paused);
        assert_eq!((places[0].running, places[0].places), (2, 3));
        assert_eq!(places[1].name, "hpbox");
        assert!(!places[1].local && !places[1].online && !places[1].paused);
        assert_eq!((places[1].running, places[1].places), (1, 2));
    }

    fn capped(id: &str, cores: u32, running: u32, max: Option<u32>) -> HostCandidate {
        HostCandidate {
            max_workers: max,
            ..host(id, cores, running)
        }
    }

    #[test]
    fn capacity_is_the_smaller_of_cores_and_the_set_maximum() {
        // 8 cores, 2 per worker: 4 automatically.
        for (max, want) in [
            (None, 4),
            (Some(1), 1),
            (Some(3), 3),
            (Some(4), 4),
            (Some(9), 4),
        ] {
            assert_eq!(capped("a", 8, 0, max).capacity(&LIMITS), want, "{max:?}");
        }
        assert_eq!(
            capped_capacity(1, Some(5), &LIMITS),
            1,
            "at least one, at most auto"
        );
        assert_eq!(
            capped_capacity(8, Some(0), &LIMITS),
            1,
            "a zero never stops a host"
        );
    }

    #[test]
    fn a_full_capped_machine_is_skipped_and_named() {
        let none = Constraint::default();
        // `big` has the lower load by cores but its maximum of 1 is reached.
        let hosts = [capped("big", 16, 1, Some(1)), capped("small", 4, 1, None)];
        assert_eq!(pick(&hosts, &none, 2).as_deref(), Some("small"));
        // Pinned to the capped machine: it waits, and the reason is the user's maximum.
        let pinned = Constraint::from_labels(&["host:big"]);
        assert_eq!(
            place(&hosts, &pinned, 2, &LIMITS),
            Err(WaitReason::HostLimit)
        );
        assert_eq!(
            held_by_limit(&hosts, &pinned, &LIMITS).map(|h| h.id.as_str()),
            Some("big")
        );
        // Full by its cores (maximum at or above them): the old reason, nobody named.
        let by_cores = [capped("big", 4, 2, Some(2))];
        let pinned = Constraint::from_labels(&["host:big"]);
        assert_eq!(
            place(&by_cores, &pinned, 2, &LIMITS),
            Err(WaitReason::AtCapacity)
        );
        assert_eq!(held_by_limit(&by_cores, &pinned, &LIMITS), None);
        // Below its maximum the machine takes work again.
        let freed = [capped("big", 16, 0, Some(1))];
        assert_eq!(pick(&freed, &pinned, 0).as_deref(), Some("big"));
    }

    #[test]
    fn the_load_order_uses_the_capped_capacity() {
        // Both run one: `capped` is half full (1 of 2), `wide` an eighth (1 of 8).
        let hosts = [
            capped("capped", 16, 1, Some(2)),
            capped("wide", 16, 1, None),
        ];
        assert_eq!(
            pick(&hosts, &Constraint::default(), 2).as_deref(),
            Some("wide")
        );
    }

    #[test]
    fn slots_add_the_capped_capacities_of_reachable_hosts() {
        let mut offline = capped("off", 16, 0, None);
        offline.online = false;
        let hosts = [capped("a", 8, 0, Some(1)), capped("b", 4, 0, None), offline];
        assert_eq!(slots(&hosts, &LIMITS), 3);
        assert_eq!(
            slots(&[capped("a", 64, 0, None)], &LIMITS),
            LIMITS.max_workers
        );
        assert_eq!(slots(&[], &LIMITS), 0);
    }

    #[test]
    fn the_host_limit_wait_is_calm_and_wired() {
        assert!(!WaitReason::HostLimit.needs_user());
        assert_eq!(
            serde_json::to_string(&WaitReason::HostLimit).unwrap(),
            "\"host_limit\""
        );
        let limit = WaitLimit {
            host: "studio".into(),
            max: 2,
        };
        let wire = serde_json::to_value(&limit).unwrap();
        assert_eq!(wire, serde_json::json!({"host": "studio", "max": 2}));
    }

    fn on(id: &str, os: &str) -> HostCandidate {
        HostCandidate {
            os: os.to_owned(),
            ..host(id, 8, 0)
        }
    }

    #[test]
    fn platform_aliases_name_any_host_with_that_system() {
        let none = BTreeMap::new();
        for (label, want) in [
            ("mac", "macos"),
            ("MacOS", "macos"),
            ("darwin", "macos"),
            ("win", "windows"),
            ("Windows", "windows"),
            ("linux", "linux"),
            ("ubu", "linux"),
            (" ubuntu ", "linux"),
        ] {
            assert_eq!(platform_of(label, &none), Some(want), "{label}");
        }
        for label in ["studio2", "", "local", "nas"] {
            assert_eq!(platform_of(label, &none), None, "{label}");
        }
        let extra = BTreeMap::from([
            ("nixbox".to_owned(), "Linux".to_owned()),
            ("ubu".to_owned(), "windows".to_owned()),
            ("odd".to_owned(), "beos".to_owned()),
        ]);
        assert_eq!(platform_of("NixBox", &extra), Some("linux"), "configured");
        assert_eq!(
            platform_of("ubu", &extra),
            Some("windows"),
            "config overrides"
        );
        assert_eq!(platform_of("odd", &extra), None, "unknown system ignored");

        // This Mac is called `macstudio`: `host:mac` runs here, `host:ubu` on the Linux box.
        let hosts = [this_machine(&["macstudio"]), on("lab", "linux")];
        let by = |labels: &[&str]| pick(&hosts, &Constraint::from_labels(labels), 0);
        assert_eq!(by(&["host:mac"]).as_deref(), Some(LOCAL_ID));
        assert_eq!(by(&["host:Darwin"]).as_deref(), Some(LOCAL_ID));
        assert_eq!(by(&["host:ubu"]).as_deref(), Some("lab"));
        assert_eq!(by(&["host:linux", "os:linux"]).as_deref(), Some("lab"));
        assert_eq!(
            place(&hosts, &Constraint::from_labels(&["host:win"]), 0, &LIMITS).map(|h| &h.id),
            Err(WaitReason::NoPlatform),
            "no Windows machine: waits calmly"
        );
        assert_eq!(
            place(
                &hosts,
                &Constraint::from_labels(&["host:mac", "os:linux"]),
                0,
                &LIMITS
            )
            .map(|h| &h.id),
            Err(WaitReason::OsMismatch),
            "contradicting labels"
        );
        let nix = Constraint::from_labels_with(&["host:nixbox"], &extra);
        assert_eq!(pick(&hosts, &nix, 0).as_deref(), Some("lab"));
        assert_eq!(nix.platform(), Some("linux"));
    }

    #[test]
    fn an_exact_machine_name_wins_over_the_platform_alias() {
        // A Linux satellite really called `mac` takes `host:mac`, the Mac does not.
        let hosts = [this_machine(&["macstudio"]), on("mac", "linux")];
        let c = Constraint::from_labels(&["host:mac"]);
        assert_eq!(pick(&hosts, &c, 0).as_deref(), Some("mac"));
        // Busy or offline, the named machine still is the only one.
        let busy = [
            this_machine(&["macstudio"]),
            HostCandidate {
                online: false,
                ..on("mac", "linux")
            },
        ];
        assert_eq!(
            place(&busy, &c, 0, &LIMITS).map(|h| &h.id),
            Err(WaitReason::Offline)
        );
        // This machine's own alias `win` (set by hand) beats the Windows alias.
        let aliased = [this_machine(&["macstudio", "win"])];
        assert_eq!(
            pick(&aliased, &Constraint::from_labels(&["host:win"]), 0).as_deref(),
            Some(LOCAL_ID)
        );
        let none = BTreeMap::new();
        assert!(label_fits(
            "mac",
            LOCAL_ID,
            &["macstudio"],
            Some("macos"),
            false,
            &none
        ));
        assert!(!label_fits(
            "mac",
            LOCAL_ID,
            &["macstudio"],
            Some("macos"),
            true,
            &none
        ));
        assert!(label_fits(
            "mac",
            "mac",
            &[] as &[String],
            Some("linux"),
            true,
            &none
        ));
        assert!(!label_fits(
            "win",
            LOCAL_ID,
            &["macstudio"],
            Some("macos"),
            false,
            &none
        ));
        assert!(!label_fits(
            "mac",
            LOCAL_ID,
            &["macstudio"],
            None,
            false,
            &none
        ));
    }

    #[test]
    fn an_unknown_name_that_is_no_platform_stays_unknown() {
        let hosts = [this_machine(&["macstudio"]), on("lab", "linux")];
        let c = Constraint::from_labels(&["host:studio2"]);
        assert_eq!(c.host_platform, None);
        assert_eq!(
            place(&hosts, &c, 0, &LIMITS).map(|h| &h.id),
            Err(WaitReason::UnknownHost)
        );
        assert!(!label_fits(
            "studio2",
            LOCAL_ID,
            &["macstudio"],
            Some("macos"),
            false,
            &BTreeMap::new()
        ));
    }

    #[test]
    fn an_expired_login_names_its_machine_and_the_others_that_fit() {
        let mut mac = host("mac", 8, 0);
        mac.os = "macos".into();
        mac.login_expired = true;
        let mut studio = host("studio", 8, 0);
        studio.os = "macos".into();
        let mut win = host("win", 8, 0);
        win.os = "windows".into();
        let mut off = host("off", 8, 0);
        off.os = "macos".into();
        off.online = false;
        let hosts = [mac, studio, win, off];
        let pinned = Constraint::from_labels(&["host:mac", "os:macos"]);
        assert_eq!(
            expired_login(&hosts, &pinned).map(|h| h.id.as_str()),
            Some("mac")
        );
        let others: Vec<_> = other_hosts(&hosts, &pinned, true)
            .into_iter()
            .map(|h| h.id.as_str())
            .collect();
        assert_eq!(others, ["studio"]);
        let all: Vec<_> = other_hosts(&hosts, &Constraint::from_labels(&["host:gone"]), false)
            .into_iter()
            .map(|h| h.id.as_str())
            .collect();
        assert_eq!(all, ["mac", "studio", "win", "off"]);
        assert!(expired_login(&hosts, &Constraint::from_labels(&["host:studio"])).is_none());
    }

    #[test]
    fn an_issue_that_needs_a_command_goes_only_where_it_is_not_missing() {
        let lacking = |id: &str, tools: &[&str]| HostCandidate {
            lacks: tools.iter().map(|t| (*t).to_owned()).collect(),
            ..host(id, 8, 0)
        };
        let hosts = [lacking("a", &["labctl"]), lacking("b", &[])];
        let needs = Constraint::from_labels(&["tool:labctl"]);
        assert!(needs.is_pinned());
        assert_eq!(needs.tools, ["labctl"]);
        assert_eq!(place(&hosts, &needs, 0, &LIMITS).unwrap().id, "b");
        // Every machine that would take it lacks the command: the user installs it somewhere.
        let pinned = Constraint::from_labels(&["tool:labctl", "host:a"]);
        assert_eq!(
            place(&hosts, &pinned, 0, &LIMITS).map(|h| h.id.clone()),
            Err(WaitReason::ToolMissing)
        );
        assert_eq!(
            WaitReason::ToolMissing.describe(&needs, &[], &[]),
            "waiting for a host: no machine that takes it has `labctl`"
        );
        // A machine that has it but is full makes the issue wait for a slot instead.
        let full = HostCandidate {
            running: host_capacity(8, &LIMITS),
            ..lacking("b", &[])
        };
        assert_eq!(
            place(&[lacking("a", &["labctl"]), full], &needs, 0, &LIMITS).map(|h| h.id.clone()),
            Err(WaitReason::AtCapacity)
        );
    }

    #[test]
    fn a_command_the_repository_needed_before_is_a_preference_never_a_wait() {
        let hosts = [
            HostCandidate {
                lacks: std::iter::once("labctl".to_owned()).collect(),
                ..host("a", 8, 0)
            },
            host("b", 8, 2),
        ];
        let plain = Constraint::default();
        assert_eq!(place(&hosts, &plain, 0, &LIMITS).unwrap().id, "a");
        let learned = Constraint::default().preferring(&["labctl".to_owned()]);
        assert!(!learned.is_pinned());
        assert_eq!(place(&hosts, &learned, 0, &LIMITS).unwrap().id, "b");
        // Only the machine that lacks it is free: it takes the issue all the same.
        let only = [hosts[0].clone()];
        assert_eq!(place(&only, &learned, 0, &LIMITS).unwrap().id, "a");
    }
}
