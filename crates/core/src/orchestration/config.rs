//! Daemon-owned configuration, separate from app settings and foreign tool configuration.

use super::catalog;
use crate::agent::AgentKind;
use crate::forge::maintenance::LabelSpec;
use crate::forge_language::{ForgeLanguage, Locale};
use crate::remote_machine::RemoteShell;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// Only explicitly enabled repositories are written to.
    pub repos: Vec<RepoConfig>,
    pub lease_seconds: u32,
    pub profile: Profile,
    /// Logins that count as trusted besides maintainers and the own worker account (spec 5.3).
    pub trusted_authors: Vec<String>,
    /// Weights of the dispatcher order (spec 7.1 item 4).
    pub score: ScoreWeights,
    /// Dispatcher limits, naming and merge style (spec 7).
    pub dispatch: DispatchConfig,
    /// Satellite hosts reached over SSH (spec 7.9, `gitoodo host add`).
    pub hosts: Vec<HostConfig>,
    /// Files and folders below the home folder that go to the same place on every worker
    /// machine that takes this computer's setup along (`satellite_files`), as `~/<path>`;
    /// empty unless the person chose some.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub satellite_files: Vec<String>,
    /// This machine's name and aliases for `host:` labels (#750); absent in older configs.
    #[serde(skip_serializing_if = "super::local_host::LocalHost::is_unset")]
    pub local_host: super::local_host::LocalHost,
    /// More platform aliases for `host:` labels besides the built-in ones
    /// (`dispatch::host::PLATFORM_ALIASES`): label value → `macos`, `linux` or `windows`, e.g.
    /// `{"nixbox": "linux"}`. A value that names a machine still means that machine.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub platform_aliases: BTreeMap<String, String>,
    /// The account the orchestrator writes with, per forge origin (#764): forge origin as
    /// [`super::acting::host_key`] → account id from the app settings. A host without an entry
    /// writes with each repo's own account (configs written before this field existed).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub orchestrator_accounts: BTreeMap<String, String>,
    /// The user saw the one-time hint recommending a separate worker account (#764).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub orchestrator_hint_done: bool,
    /// Logins the orchestrator wrote with per forge host, kept across account switches (#764):
    /// host key → logins, newest last, at most [`super::acting::WRITER_HISTORY`]. Their lease
    /// comments still count, so in-flight issues keep their lease after a switch.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub orchestrator_writers: BTreeMap<String, Vec<String>>,
    /// Emergency stop ("Alles anhalten"): no new work, running workers are stopped and released,
    /// no classifier writes. The repos keep their own states, so resuming restores them as they
    /// were (`docs/orchestrator/dispatcher.md`, emergency stop).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub halted: bool,
    /// Former single test desktop (#986, until the per-machine setting): read so older files
    /// still load, moved into the named machine's [`DesktopUse`] on load, never written again.
    #[serde(default, skip_serializing, rename = "test_desktop")]
    pub legacy_test_desktop: Option<LegacyTestDesktop>,
    /// Former start mode (`halted`/`resume`, until #925): read so older files still load, never
    /// written again. The emergency stop now always keeps its state across restarts.
    #[serde(default, skip_serializing, rename = "on_start")]
    pub legacy_on_start: Option<String>,
    /// Former boot marker of the start mode (until #925): read, never written again.
    #[serde(default, skip_serializing, rename = "start_session")]
    pub legacy_start_session: Option<String>,
    /// The global "Language on the forge" and the app language from the app settings (#980).
    /// Not part of this file: [`Self::load_checked`] reads it from `settings.json` next to it; the
    /// repos' overrides are in [`RepoConfig::forge_language`].
    #[serde(skip)]
    pub forge_writing: crate::forge_language::ForgeWriting,
}

/// How workers may use one machine's desktop for checks in native apps (Agent Desktop, #986,
/// #995). Every machine with Agent Desktop ready and a use other than [`Self::Off`] is a test
/// desktop for its platform; workers take turns there (`gitoodo desktop-turn`), never side by
/// side.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
pub enum DesktopUse {
    /// Workers never use this desktop.
    Off,
    /// Workers start a turn only after nobody has used mouse or keyboard there for
    /// `idle_seconds` (30-3600).
    WhenIdle { idle_seconds: u32 },
    /// Workers may act there while someone works at it (a dedicated test machine).
    Always,
}

impl Default for DesktopUse {
    fn default() -> Self {
        Self::WhenIdle {
            idle_seconds: Self::DEFAULT_IDLE_SECONDS,
        }
    }
}

impl DesktopUse {
    pub const DEFAULT_IDLE_SECONDS: u32 = 120;

    #[must_use]
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// The idle threshold `gitoodo desktop-turn` enforces: `None` when workers may not use the
    /// desktop, 0 when they may act regardless.
    #[must_use]
    pub fn guard(&self) -> Option<u32> {
        match self {
            Self::Off => None,
            Self::WhenIdle { idle_seconds } => Some((*idle_seconds).clamp(30, 3600)),
            Self::Always => Some(0),
        }
    }

    /// Checks a new setting: the idle time lies between 30 s and an hour.
    ///
    /// # Errors
    /// Names the field and the rule.
    pub fn validate(&self) -> Result<(), String> {
        match self {
            Self::WhenIdle { idle_seconds } if !(30..=3600).contains(idle_seconds) => {
                Err("desktop: idle seconds must be between 30 and 3600".into())
            }
            _ => Ok(()),
        }
    }
}

/// The single test desktop of #986 as older files stored it: a target machine (`None` = the
/// computer the dispatcher runs on) and whether workers may act while someone works there.
/// Only read, see [`Config::migrate_test_desktop`].
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LegacyTestDesktop {
    pub target: Option<String>,
    pub while_in_use: bool,
    pub idle_seconds: u32,
}

impl Default for LegacyTestDesktop {
    fn default() -> Self {
        Self {
            target: None,
            while_in_use: false,
            idle_seconds: DesktopUse::DEFAULT_IDLE_SECONDS,
        }
    }
}

impl LegacyTestDesktop {
    /// The per-machine setting it stands for.
    #[must_use]
    pub fn desktop_use(&self) -> DesktopUse {
        if self.while_in_use {
            DesktopUse::Always
        } else {
            DesktopUse::WhenIdle {
                idle_seconds: self.idle_seconds.clamp(30, 3600),
            }
        }
    }
}

/// What a remote machine is for: running Gitoodo's AI workers, or tests only.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HostRole {
    /// A worker machine: the coding agents that are ready there run workers (the default).
    #[default]
    Worker,
    /// A test machine: it never runs an AI coding agent, whichever agents are installed there
    /// now or later. Its desktop stays available for workers' desktop checks (#995); no sign-in,
    /// carried setup or agent install of this computer goes there.
    Test,
}

impl HostRole {
    #[must_use]
    pub fn is_worker(&self) -> bool {
        *self == Self::Worker
    }

    /// The wire and CLI spelling (`worker`, `test`).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Worker => "worker",
            Self::Test => "test",
        }
    }

    /// Reads [`Self::as_str`].
    ///
    /// # Errors
    /// Any other word.
    pub fn parse(word: &str) -> Result<Self, String> {
        match word {
            "worker" => Ok(Self::Worker),
            "test" => Ok(Self::Test),
            other => Err(format!("unknown machine role {other} (worker or test)")),
        }
    }
}

/// A remote machine (internally "satellite host"). Holds only what is needed to reach it; keys
/// stay in the SSH agent and config of the user, a kept password only in the system keychain.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HostConfig {
    /// Short name used by `host:<name>` labels and `gitoodo attach`.
    pub name: String,
    /// Former names (#2549): `host:<former name>` still means this machine while open issues
    /// carry such a label; dropped once none does (`Config::drop_unused_host_aliases`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub aliases: Vec<String>,
    /// What is passed to `ssh` (`host`, `user@host` or an `~/.ssh/config` alias).
    pub ssh: String,
    /// SSH port when not 22 (#429); configs without it keep meaning port 22.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    /// The user kept password sign-in (#429): the password is in the keychain under
    /// `remote_machine::password_account(name)`, never here.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub password: bool,
    /// The most workers this machine runs at once (#967), at least 1; `None` = automatic (one
    /// per `dispatch.cores_per_worker` cores). The lower of both counts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_workers: Option<u32>,
    /// The shell its ssh server runs commands in (#958), detected when the machine was added;
    /// absent means a POSIX shell (Linux, macOS).
    #[serde(default, skip_serializing_if = "RemoteShell::is_posix")]
    pub shell: RemoteShell,
    /// Coding agents the user switched off for this machine (#957). Every other agent that is
    /// ready there may run workers, so an agent installed later is used without a new setup.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub agents_off: Vec<crate::agent::AgentKind>,
    /// Agents for which this machine does not get this computer's sign-in when its own does not
    /// work (#1259, `agent::login_transfer`): the user took it back. Every other agent that can
    /// be transferred (Claude Code, Codex) gets it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub login_transfer_off: Vec<crate::agent::AgentKind>,
    /// "Take my setup along" (`crate::carry`): whether this computer's git hooks, agent
    /// instructions and hooks, the scripts they call and the credentials they reference go to
    /// this machine for Gitoodo's workers there. `None` = the default: on for a machine of the
    /// same person (its account name or global git e-mail matches this computer's, compared as
    /// fingerprints, `carry::identity`), off for anyone else's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub carry: Option<bool>,
    /// The carried setup wins over the machine's own where both have one (hooks folder, config
    /// hooks, agent instructions and hooks, credential variables); off: the machine's own wins.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub carry_prefer: bool,
    /// Ids of the carried credentials the user switched off for this machine
    /// (`carry::CredentialRef::id`); every other referenced credential goes along.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub carry_off: Vec<String>,
    /// Installation has started but has not completed successfully. Never dispatch workers yet.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub setup_pending: bool,
    /// Whether workers may use its desktop for checks in native apps (#995); absent while it is
    /// the default.
    #[serde(default, skip_serializing_if = "DesktopUse::is_default")]
    pub desktop: DesktopUse,
    /// Worker machine or test machine; absent means a worker machine.
    #[serde(default, skip_serializing_if = "HostRole::is_worker")]
    pub role: HostRole,
    /// The system it runs (`macos`, `windows`, `linux`), seen when it was set up and on every
    /// later check. The dispatcher starts from it, so a machine that is offline still counts as
    /// a machine of its system ("offline", not "no such machine"); absent before the first check.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub platform: Option<String>,
    /// The CI runner the user set this machine up as (`crate::ci_runner`); absent while it is
    /// none. Holds no token: the runner keeps its own credentials on the machine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ci_runner: Option<crate::ci_runner::CiRunnerConfig>,
}

impl HostConfig {
    /// Keeps the system a check reported (any spelling of [`super::dispatch::host::normalize_os`],
    /// also `uname -sm` such as `Darwin arm64`); says whether the entry changed. An unknown or
    /// empty system changes nothing.
    pub fn note_platform(&mut self, os: &str) -> bool {
        let os = super::dispatch::host::normalize_os(os.split_whitespace().next().unwrap_or(""));
        if !super::dispatch::host::PLATFORMS.contains(&os.as_str())
            || self.platform.as_deref() == Some(os.as_str())
        {
            return false;
        }
        self.platform = Some(os);
        true
    }

    /// Whether this is a test machine ([`HostRole::Test`]): no AI worker ever runs there.
    #[must_use]
    pub fn is_test(&self) -> bool {
        self.role == HostRole::Test
    }

    /// Whether workers of `agent` may run on this machine: never on a test machine (whatever
    /// the agent, also one supported later), else unless the user switched it off.
    #[must_use]
    pub fn allows(&self, agent: crate::agent::AgentKind) -> bool {
        !self.is_test() && !self.agents_off.contains(&agent)
    }

    /// Whether this machine may use this computer's sign-in of `agent` when its own does not
    /// work (#1259; Gemini CLI too since #1408), unless the user took it back. A test machine
    /// never gets one.
    #[must_use]
    pub fn transfers_login(&self, agent: crate::agent::AgentKind) -> bool {
        !self.is_test() && !self.login_transfer_off.contains(&agent)
    }

    /// The agents whose sign-in of this computer the machine must not hold (#1259): those the
    /// user took back, every agent on a test machine (so a former grant is taken back too).
    #[must_use]
    pub fn login_transfer_blocked(&self) -> Vec<crate::agent::AgentKind> {
        if self.is_test() {
            crate::agent::AgentKind::ALL.to_vec()
        } else {
            self.login_transfer_off.clone()
        }
    }

    /// Whether this computer's setup goes to this machine ("take my setup along"): the user's
    /// choice (`None` = the default by identity), always off for a test machine.
    #[must_use]
    pub fn carry_choice(&self) -> Option<bool> {
        if self.is_test() {
            Some(false)
        } else {
            self.carry
        }
    }

    /// Sets the role; a machine that becomes a test machine while its desktop use is still the
    /// default gets "any time" (nobody works at a dedicated test machine).
    pub fn set_role(&mut self, role: HostRole) {
        self.role = role;
        if role == HostRole::Test && self.desktop.is_default() {
            self.desktop = DesktopUse::Always;
        }
    }

    /// How to connect to this machine: its stored port and its sign-in (#446). A kept password is
    /// served to `ssh` by this very program acting as askpass helper (`askpass_serve`), so the
    /// password stays in the keychain.
    #[must_use]
    pub fn link(&self) -> super::dispatch::satellite::Link {
        self.link_with(
            std::env::current_exe().unwrap_or_else(|_| std::path::PathBuf::from("gitoodo")),
        )
    }

    /// [`Self::link`] with an explicit askpass helper (tests).
    #[must_use]
    pub fn link_with(&self, helper: std::path::PathBuf) -> super::dispatch::satellite::Link {
        use crate::remote_machine::{SignIn, password_account};
        super::dispatch::satellite::Link {
            target: self.ssh.clone(),
            port: self.port,
            sign_in: if self.password {
                SignIn::Password {
                    helper,
                    account: password_account(&self.name),
                }
            } else {
                SignIn::Key
            },
            shell: self.shell,
            extra: Vec::new(),
        }
    }
}

/// Checks a machine's own worker maximum (#967): absent (automatic) or at least one.
///
/// # Errors
/// A set maximum of zero.
pub fn check_max_workers(max: Option<u32>) -> Result<(), String> {
    match max {
        Some(0) => Err("max_workers must be at least 1 (leave it out for automatic)".into()),
        _ => Ok(()),
    }
}

/// Longest host name: `host:` plus 32 stays within the 50 characters GitHub, Gitea and
/// Forgejo allow for a label name (GitLab allows more).
pub const HOST_NAME_MAX: usize = 32;

/// The name reserved for the machine that runs the dispatcher.
pub const RESERVED_HOST_NAME: &str = "local";

/// Why a host name is refused. The app has a twin of this rule (`src/core/hostName.ts`); both
/// follow the case table in `tests/host-names.contract.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostNameProblem {
    Empty,
    /// Characters other than lowercase letters, digits and dashes (in order, each once); upper
    /// case letters are reported on their own as [`Self::Uppercase`].
    InvalidChar(Vec<char>),
    /// Upper case letters (in order, each once); entry points lower-case a name first.
    Uppercase(Vec<char>),
    /// Starts or ends with a dash.
    EdgeDash,
    /// Longer than [`HOST_NAME_MAX`] bytes.
    TooLong(usize),
    /// [`RESERVED_HOST_NAME`].
    Reserved,
}

impl HostNameProblem {
    /// Stable code, the same the app uses.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Empty => "empty",
            Self::InvalidChar(_) => "invalid_char",
            Self::Uppercase(_) => "uppercase",
            Self::EdgeDash => "edge_dash",
            Self::TooLong(_) => "too_long",
            Self::Reserved => "reserved",
        }
    }

    /// The offending characters, if the problem has any.
    #[must_use]
    pub fn chars(&self) -> &[char] {
        match self {
            Self::InvalidChar(c) | Self::Uppercase(c) => c,
            _ => &[],
        }
    }
}

/// The first problem of a host name, in the order empty, other characters, upper case, edge
/// dash, length, reserved; `None` when the name is fine.
#[must_use]
pub fn host_name_problem(name: &str) -> Option<HostNameProblem> {
    if name.is_empty() {
        return Some(HostNameProblem::Empty);
    }
    let mut invalid: Vec<char> = Vec::new();
    let mut upper: Vec<char> = Vec::new();
    for c in name.chars() {
        let list = if c.is_ascii_uppercase() {
            &mut upper
        } else if c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' {
            continue;
        } else {
            &mut invalid
        };
        if !list.contains(&c) {
            list.push(c);
        }
    }
    if !invalid.is_empty() {
        return Some(HostNameProblem::InvalidChar(invalid));
    }
    if !upper.is_empty() {
        return Some(HostNameProblem::Uppercase(upper));
    }
    if name.starts_with('-') || name.ends_with('-') {
        return Some(HostNameProblem::EdgeDash);
    }
    if name.len() > HOST_NAME_MAX {
        return Some(HostNameProblem::TooLong(name.len()));
    }
    if name == RESERVED_HOST_NAME {
        return Some(HostNameProblem::Reserved);
    }
    None
}

/// A typed host name as it is stored: trimmed, ASCII letters lower-cased (names are label
/// values, which the dispatcher matches without case anyway).
#[must_use]
pub fn normalize_host_name(raw: &str) -> String {
    raw.trim().to_ascii_lowercase()
}

/// Checks a host name (a satellite's, or this machine's name or alias): lowercase slug, not
/// `local`. The error names the name, the reason code and the offending characters, so a log
/// line tells what was wrong (a machine name is no secret).
///
/// # Errors
/// The name is empty, too long, uses other characters or is reserved.
pub fn validate_host_name(name: &str) -> Result<(), String> {
    let Some(problem) = host_name_problem(name) else {
        return Ok(());
    };
    let code = problem.code();
    let detail = match &problem {
        HostNameProblem::InvalidChar(c) | HostNameProblem::Uppercase(c) => format!(
            " {}",
            c.iter()
                .map(|c| format!("{c:?}"))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        HostNameProblem::TooLong(len) => format!(" {len} > {HOST_NAME_MAX}"),
        _ => String::new(),
    };
    let rule = if problem == HostNameProblem::Reserved {
        "`local` is reserved for this machine"
    } else {
        "host name must be 1-32 lowercase letters, digits or dashes"
    };
    Err(format!(
        "invalid host name {name:?} ({code}{detail}): {rule}"
    ))
}

/// Checks an SSH target: no option injection, no whitespace or control characters, and no
/// password in the target (`user:pass@host`).
///
/// # Errors
/// The target is unsafe or empty.
pub fn validate_ssh_target(target: &str) -> Result<(), String> {
    if target.is_empty()
        || target.len() > 255
        || target.starts_with('-')
        || target.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err("ssh target must be a host, user@host or ssh config alias without spaces or a leading dash".into());
    }
    if target.split('@').next().is_some_and(|u| u.contains(':')) && target.contains('@') {
        return Err("ssh target must not contain a password; use keys or the ssh agent".into());
    }
    Ok(())
}

/// The bare name of the Claude Code CLI, the former default of `worker_program`.
const CLAUDE_PROGRAM: &str = "claude";

/// The worker program per coding agent on this machine (#963). Empty means found automatically
/// (`PATH`, the login shell's `PATH`, the usual install folders); a value is a path or a bare
/// name the user set because the agent was not found. Satellites find their own agents.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AgentPrograms {
    pub claude_code: String,
    pub codex: String,
    pub gemini: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub antigravity: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub opencode: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub pi: String,
    /// The program of the ACP agent (#1821); it has no name of its own to look for, so empty
    /// means "not set up". Its arguments are [`AcpAgent::args`].
    #[serde(skip_serializing_if = "String::is_empty")]
    pub acp: String,
    /// The ACP agent's arguments after its program, split like a shell line (quotes group).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub acp_args: String,
    /// The whole command line that starts the ACP agent for a guarded worker (#1821): an
    /// administrator wraps the agent into a sandbox of their own and answers for its limits.
    /// Empty: no guarded worker starts on the ACP agent.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub acp_guarded: String,
}

impl AgentPrograms {
    /// The trimmed program of `kind`, empty when it is found automatically.
    #[must_use]
    pub fn get(&self, kind: AgentKind) -> &str {
        match kind {
            AgentKind::ClaudeCode => self.claude_code.trim(),
            AgentKind::Codex => self.codex.trim(),
            AgentKind::Gemini => self.gemini.trim(),
            AgentKind::Antigravity => self.antigravity.trim(),
            AgentKind::OpenCode => self.opencode.trim(),
            AgentKind::Pi => self.pi.trim(),
            AgentKind::Acp => self.acp.trim(),
        }
    }

    /// Sets `kind`'s program, trimmed; empty means found automatically.
    pub fn set(&mut self, kind: AgentKind, program: &str) {
        let slot = match kind {
            AgentKind::ClaudeCode => &mut self.claude_code,
            AgentKind::Codex => &mut self.codex,
            AgentKind::Gemini => &mut self.gemini,
            AgentKind::Antigravity => &mut self.antigravity,
            AgentKind::OpenCode => &mut self.opencode,
            AgentKind::Pi => &mut self.pi,
            AgentKind::Acp => &mut self.acp,
        };
        program.trim().clone_into(slot);
    }

    /// The ACP agent's arguments, split ([`split_command_line`]); `Err` names a quote left open.
    ///
    /// # Errors
    /// An unclosed quote.
    pub fn acp_arguments(&self) -> Result<Vec<String>, String> {
        split_command_line(&self.acp_args)
    }

    /// The guarded command line of the ACP agent, split: program first. `Ok(None)` when none is
    /// set.
    ///
    /// # Errors
    /// An unclosed quote.
    pub fn acp_guarded_command(&self) -> Result<Option<(String, Vec<String>)>, String> {
        let mut words = split_command_line(&self.acp_guarded)?.into_iter();
        Ok(words.next().map(|program| (program, words.collect())))
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        AgentKind::ALL.iter().all(|&kind| self.get(kind).is_empty())
            && self.acp_args.trim().is_empty()
            && self.acp_guarded.trim().is_empty()
    }
}

/// Splits a command line into words like a POSIX shell without expansions: whitespace separates,
/// single quotes keep everything literal, double quotes group and take `\"` and `\\`, a backslash
/// outside quotes keeps the next character. Nothing is run through a shell.
///
/// # Errors
/// A quote left open.
pub fn split_command_line(line: &str) -> Result<Vec<String>, String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut in_word = false;
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match c {
            c if c.is_whitespace() => {
                if in_word {
                    words.push(std::mem::take(&mut word));
                    in_word = false;
                }
            }
            '\'' => {
                in_word = true;
                loop {
                    match chars.next() {
                        Some('\'') => break,
                        Some(c) => word.push(c),
                        None => return Err("a single quote is not closed".to_owned()),
                    }
                }
            }
            '"' => {
                in_word = true;
                loop {
                    match chars.next() {
                        Some('"') => break,
                        Some('\\') => match chars.next() {
                            Some(c @ ('"' | '\\')) => word.push(c),
                            Some(c) => {
                                word.push('\\');
                                word.push(c);
                            }
                            None => return Err("a double quote is not closed".to_owned()),
                        },
                        Some(c) => word.push(c),
                        None => return Err("a double quote is not closed".to_owned()),
                    }
                }
            }
            '\\' => {
                in_word = true;
                if let Some(c) = chars.next() {
                    word.push(c);
                }
            }
            c => {
                in_word = true;
                word.push(c);
            }
        }
    }
    if in_word {
        words.push(word);
    }
    Ok(words)
}

/// What the one-time move of the former `worker_program` did (#963), for the app's log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProgramMigration {
    /// The bare `claude`: nothing to keep, the CLI is found automatically.
    Automatic,
    /// Moved to Claude Code's own program path.
    Moved,
    /// A path to a file that does not exist: dropped, the CLI is found automatically.
    Missing,
    /// Claude Code already had its own path; that one stays.
    AlreadySet,
}

impl ProgramMigration {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Automatic => "automatic",
            Self::Moved => "moved",
            Self::Missing => "missing",
            Self::AlreadySet => "already_set",
        }
    }
}

/// Dispatcher settings (spec 7). Defaults are the spec defaults; every field is optional in the
/// file so configs written before this section keep working.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DispatchConfig {
    /// Branch prefix, `<prefix>/<issue>-<title>` (7.2).
    pub branch_prefix: String,
    /// Worktree root per host; `~` is the home folder. Worktrees live in `<root>/<repo>/<issue>`.
    pub worktree_root: String,
    /// Folder with the local clones, `<clone_root>/<owner>/<repo>` (#592); `~` is the home folder.
    /// Clones already in it are found by `origin`, whatever their layout. Defaults to a folder of
    /// Gitoodo's own, not the user's checkout folder (#735): missing repos are cloned here.
    pub clone_root: String,
    /// Folders (any depth) that already hold working copies (#427); a repo found there is used
    /// instead of a clone in `clone_root`. Empty by default; `~` is the home folder.
    pub projects_folders: Vec<String>,
    /// The program of each coding agent's workers on this machine (#963); empty means Gitoodo
    /// finds the agent's CLI by itself. `GITOODO_WORKER_PROGRAM` overrides it (tests use a fake
    /// worker script).
    #[serde(skip_serializing_if = "AgentPrograms::is_empty")]
    pub agent_programs: AgentPrograms,
    /// The single worker program from before #963 (it only ever started Claude Code workers).
    /// Read for the one-time move to [`AgentPrograms::claude_code`]
    /// ([`Self::migrate_worker_program`]); never written once empty.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub worker_program: String,
    /// Former global base branch, kept until the per-repository migration finishes.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub base_branch: String,
    /// One worker per this many CPU cores on a host (7.1).
    pub cores_per_worker: u32,
    /// Workers over all hosts (7.1). Defaults to 2 so a first setup does not start a worker in
    /// many repos at once; raise it once the first runs went well.
    pub max_workers: u32,
    /// No new worker below this much free memory (7.3).
    pub min_free_memory_mb: u64,
    /// Silence (no output, no git change) after which a worker counts as hung (7.4).
    pub hang_timeout_seconds: u64,
    /// Restarts before an issue is `stalled` (7.4).
    pub max_restarts: u32,
    /// Wait after a lease expired on an unreachable host before it is released (7.6).
    pub lease_grace_seconds: u64,
    /// How pull requests are merged (7.8); Forgejo repos may only allow fast-forward.
    pub merge_method: crate::model::MergeMethod,
    /// The runner label (`runs-on`) of the gate workflow the repository setup writes on
    /// Forgejo/Gitea, for when the forge does not list its runners to the token (only site
    /// admins list the instance's). Empty: the setup picks from the runners the forge lists.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub ci_runner_label: String,
    /// How long the merge gate waits for checks to appear on a new head before it treats the
    /// repo as one without CI and merges (0-3600 s).
    pub ci_grace_seconds: u64,
    /// No new worker on a Claude login at or above this usage percentage in any window (7.7, 13).
    pub usage_threshold_percent: u8,
    /// Fleet-wide concurrent workers per agent. An absent agent has no additional limit.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub agent_worker_limits: BTreeMap<AgentKind, std::num::NonZeroU32>,
    /// The worker distribution over the agents. `None` (files from before it became the one
    /// setting) behaves exactly like [`super::dispatch::pool::WorkerPool::single`] of the agent
    /// in the AI settings; the app shows it that way and writes it on the next save.
    pub worker_pool: Option<super::dispatch::pool::WorkerPool>,
    /// What stays free for the user on each machine's disk in GiB (#1809), the one storage
    /// setting: a new worker starts only if at least this much stays free after its repository's
    /// expected build; the clean-up and the critical level follow from it ([`Self::disk_guard`]).
    /// `None`: automatic (15 GiB, 10 % of a small drive) or, in a file from before #1809, what
    /// the former settings below amount to; `0` switches the disk guard off.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keep_free_gb: Option<u64>,
    /// Former disk guard (#771), read for the migration only ([`Self::disk_guard`]): the smaller
    /// of this many MiB and [`Self::min_free_disk_percent`]. Saving "Für dich frei halten"
    /// resets both, so they leave the file.
    #[serde(skip_serializing_if = "is_legacy_mb")]
    pub min_free_disk_mb: u64,
    /// Former disk guard share of the volume in percent, read for the migration only.
    #[serde(skip_serializing_if = "is_legacy_percent")]
    pub min_free_disk_percent: u8,
    /// A cap on the build output of Gitoodo's own worktrees in GiB (#1418), only from the file
    /// since #1809: a new worker starts only while its expected build fits. `0` (the default):
    /// no cap of its own, the builds may use what is free above [`Self::keep_free_gb`].
    #[serde(skip_serializing_if = "is_automatic")]
    pub build_budget_gb: u64,
    /// Leftovers with unsaved work are discarded after this many days (#771); `0` is off.
    pub leftover_expiry_days: u32,
    /// Remote `<prefix>/*` branches without pull request and lease are deleted after this many
    /// hours (#771); `0` switches the remote cleanup off.
    pub remote_branch_grace_hours: u32,
    /// Follow-up issues one worker run may propose (spec 8.3, 0-20); `0` switches them off for
    /// every repo.
    pub max_follow_ups_per_run: u32,
    /// Whether a follow-up a worker proposed waits for a maintainer's approval before a worker
    /// picks it up, in every repo without a choice of its own ([`RepoConfig::follow_up_approval`]).
    /// Off by default: breaking work into issues is the workers' job, so a follow-up goes straight
    /// into the queue.
    pub follow_up_approval: bool,
    /// The resolver (`docs/orchestrator/resolver.md`) on every computer: a stuck issue gets one
    /// automatic attempt of a coding agent before a human is asked. On by default; each repo can
    /// switch it off ([`Rule::Resolver`]).
    #[serde(default = "yes", skip_serializing_if = "is_yes")]
    pub resolver: bool,
    /// System slots ([`crate::system_slots`]): of the worker slots within [`Self::max_workers`]
    /// and each machine's maximum, as many go first to waiting triage calls and resolver runs;
    /// while neither waits nor runs, the workers use them. 0 lets them wait for a slot like new
    /// issues. No setting in the app; the config file may change it.
    #[serde(skip_serializing_if = "is_default_system_slots")]
    pub system_slots: u32,
    /// Also allow automatic replacement after a content-preserving rebase when the base moved
    /// on again before delivery (#2044). The forge's head must still match the worker's last
    /// fetch. A rewrite that loses forge changes always needs approval (`replace-branch`, #1644).
    #[serde(default = "yes", skip_serializing_if = "is_yes")]
    pub replace_rebased: bool,
    /// Tokens the memory section of a worker's brief may take (#2072,
    /// [`super::brief::memory_section`]); `0` gives workers no memory. No setting in the app;
    /// the config file may change it, values above [`super::brief::MAX_MEMORY_TOKENS`] count as
    /// that.
    #[serde(skip_serializing_if = "is_default_memory_tokens")]
    pub memory_tokens: usize,
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if passes a reference"
)]
const fn is_default_memory_tokens(n: &usize) -> bool {
    *n == super::brief::MEMORY_TOKENS
}

const fn is_default_system_slots(n: &u32) -> bool {
    *n == crate::system_slots::DEFAULT
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if passes a reference"
)]
const fn is_automatic(n: &u64) -> bool {
    *n == 0
}

/// The largest budget for Gitoodo's own build output in GiB (#1418).
pub const MAX_BUILD_BUDGET_GB: u64 = 100_000;
/// The most "Für dich frei halten" accepts in GiB (#1809).
pub const MAX_KEEP_FREE_GB: u64 = 100_000;
/// The former disk guard's defaults (#771), which mean "automatic" since #1809.
const LEGACY_FREE_MB: u64 = 10 * 1024;
const LEGACY_FREE_PERCENT: u8 = 5;

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if passes a reference"
)]
const fn is_legacy_mb(n: &u64) -> bool {
    *n == LEGACY_FREE_MB
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if passes a reference"
)]
const fn is_legacy_percent(n: &u8) -> bool {
    *n == LEGACY_FREE_PERCENT
}

/// "Für dich frei halten" as the settings show it (#1809).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeepFree {
    /// 15 GiB, 10 % of a small drive (with a floor kept from older settings, if any).
    Automatic,
    /// This many GiB on every drive; `0` switches the disk guard off.
    Gib(u64),
}

impl Default for DispatchConfig {
    fn default() -> Self {
        Self {
            branch_prefix: "gitoodo".to_owned(),
            worktree_root: "~/gitoodo/worktrees".to_owned(),
            clone_root: "~/gitoodo/repos".to_owned(),
            projects_folders: Vec::new(),
            agent_programs: AgentPrograms::default(),
            worker_program: String::new(),
            base_branch: String::new(),
            cores_per_worker: 2,
            max_workers: 2,
            min_free_memory_mb: 1536,
            hang_timeout_seconds: 600,
            max_restarts: 3,
            lease_grace_seconds: 1800,
            merge_method: crate::model::MergeMethod::Squash,
            ci_runner_label: String::new(),
            ci_grace_seconds: super::dispatch::merge::DEFAULT_CI_GRACE.as_secs(),
            usage_threshold_percent: 90,
            agent_worker_limits: BTreeMap::new(),
            worker_pool: None,
            keep_free_gb: None,
            min_free_disk_mb: LEGACY_FREE_MB,
            min_free_disk_percent: LEGACY_FREE_PERCENT,
            build_budget_gb: 0,
            leftover_expiry_days: 0,
            remote_branch_grace_hours: crate::hygiene::remote::DEFAULT_GRACE_HOURS,
            max_follow_ups_per_run: super::follow_up::DEFAULT_MAX_PER_RUN,
            follow_up_approval: false,
            resolver: true,
            system_slots: crate::system_slots::DEFAULT,
            replace_rebased: true,
            memory_tokens: super::brief::MEMORY_TOKENS,
        }
    }
}

impl DispatchConfig {
    /// [`Self::ci_runner_label`] when set.
    #[must_use]
    pub fn runner_label(&self) -> Option<String> {
        Some(self.ci_runner_label.trim().to_owned()).filter(|l| !l.is_empty())
    }

    /// "Für dich frei halten" (#1809). A file from before it maps its former disk guard: the
    /// former defaults (10 GiB, 5 %) and any share become automatic (a share keeps its old level
    /// as a floor, [`Self::disk_guard`]), a fixed size alone becomes that many GiB (rounded up),
    /// both off stays off.
    #[must_use]
    pub fn keep_free(&self) -> KeepFree {
        if let Some(gib) = self.keep_free_gb {
            return KeepFree::Gib(gib);
        }
        match (self.min_free_disk_mb, self.min_free_disk_percent) {
            (0, 0) => KeepFree::Gib(0),
            (mb, 0) => KeepFree::Gib(mb.div_ceil(1024)),
            _ => KeepFree::Automatic,
        }
    }

    /// The disk guard (#771, #1809) from "Für dich frei halten". Never lower than the former
    /// settings of a file from before it: automatic keeps a former share and size as a floor,
    /// and a former size alone stays exact to the MiB.
    #[must_use]
    pub fn disk_guard(&self) -> crate::hygiene::disk::Guard {
        use crate::hygiene::disk::Guard;
        if let Some(gib) = self.keep_free_gb {
            return Guard::fixed_gib(gib);
        }
        match (self.min_free_disk_mb, self.min_free_disk_percent) {
            (0, 0) => Guard::OFF,
            (mb, 0) => Guard::new(mb, 0),
            (LEGACY_FREE_MB, LEGACY_FREE_PERCENT) => Guard::AUTOMATIC,
            (mb, percent) => Guard {
                floor_mb: mb,
                floor_percent: percent,
                ..Guard::AUTOMATIC
            },
        }
    }

    /// Sets "Für dich frei halten" (#1809) and drops the former disk guard settings, so the file
    /// holds only the one setting.
    pub fn set_keep_free(&mut self, keep: KeepFree) {
        self.keep_free_gb = match keep {
            KeepFree::Automatic => None,
            KeepFree::Gib(gib) => Some(gib),
        };
        self.min_free_disk_mb = LEGACY_FREE_MB;
        self.min_free_disk_percent = LEGACY_FREE_PERCENT;
    }

    /// The worker distribution the dispatcher follows: the stored one, or for a file without
    /// one every start on `agent` (the AI settings' workers' agent), as it always did.
    #[must_use]
    pub fn effective_pool(&self, agent: AgentKind) -> super::dispatch::pool::WorkerPool {
        self.worker_pool
            .unwrap_or_else(|| super::dispatch::pool::WorkerPool::single(agent))
    }

    /// The program the user set for `kind`'s workers, `None` when Gitoodo finds the agent by
    /// itself. A former `worker_program` not yet moved ([`Self::migrate_worker_program`]) still
    /// counts for Claude Code, so a dispatcher reading an unmigrated file behaves the same.
    #[must_use]
    pub fn configured_program(&self, kind: AgentKind) -> Option<&str> {
        let own = self.agent_programs.get(kind);
        if !own.is_empty() {
            return Some(own);
        }
        let legacy = self.worker_program.trim();
        (kind == AgentKind::ClaudeCode && !legacy.is_empty() && legacy != CLAUDE_PROGRAM)
            .then_some(legacy)
    }

    /// The program that runs a Claude Code worker: `GITOODO_WORKER_PROGRAM` (passed as `env`)
    /// wins over the configured path, which wins over the bare `claude`. An empty override is
    /// ignored. Never saved back into the file.
    #[must_use]
    pub fn claude_program(&self, env: Option<&str>) -> String {
        env.map(str::trim)
            .filter(|p| !p.is_empty())
            .or_else(|| self.configured_program(AgentKind::ClaudeCode))
            .unwrap_or(CLAUDE_PROGRAM)
            .to_owned()
    }

    /// Whether a program other than the `claude` CLI starts Claude Code workers (a wrapper, a
    /// stub in tests): then whether the CLI is installed or signed in on a host does not matter
    /// (#337). Only Claude Code takes such a program; the other agents always run their CLI.
    #[must_use]
    pub fn custom_claude_program(&self) -> bool {
        self.configured_program(AgentKind::ClaudeCode)
            .is_some_and(|p| p != CLAUDE_PROGRAM)
    }

    /// Moves the former single `worker_program` to Claude Code's own program path once (#963),
    /// the only agent it ever started. Empty and the bare `claude` (the old default) need no
    /// path: the CLI is found automatically. A path to a file that `exists` does not find is not
    /// moved either, so a stale path does not hide an installed CLI. An own Claude Code path
    /// already set wins. The old field is cleared in every case; `None` when it was empty.
    pub fn migrate_worker_program(
        &mut self,
        exists: impl Fn(&Path) -> bool,
    ) -> Option<ProgramMigration> {
        let legacy = std::mem::take(&mut self.worker_program);
        let legacy = legacy.trim();
        if legacy.is_empty() {
            return None;
        }
        let outcome = if legacy == CLAUDE_PROGRAM {
            ProgramMigration::Automatic
        } else if !self.agent_programs.claude_code.trim().is_empty() {
            ProgramMigration::AlreadySet
        } else if (legacy.contains('/') || legacy.contains('\\')) && !exists(Path::new(legacy)) {
            ProgramMigration::Missing
        } else {
            legacy.clone_into(&mut self.agent_programs.claude_code);
            ProgramMigration::Moved
        };
        Some(outcome)
    }

    /// Whether the worktree folder is, holds or lies inside the clone folder or a projects folder
    /// (#735). Copies are found there by `origin`, so worktrees inside would be taken for the
    /// user's copies, and the sweeper's `git worktree remove --force` would act inside them.
    #[must_use]
    pub fn worktrees_overlap(&self) -> bool {
        let worktrees = folder_key(&self.worktree_root);
        if worktrees.is_empty() {
            return false;
        }
        std::iter::once(&self.clone_root)
            .chain(&self.projects_folders)
            .map(|f| folder_key(f))
            .filter(|f| !f.is_empty())
            .any(|f| nested(&worktrees, &f))
    }

    /// Whether `kind`'s share of the worker distribution fits into what the agents before it
    /// leave of 100.
    fn share_problem(&self, kind: AgentKind) -> Option<Problem> {
        self.worker_pool.and_then(|p| {
            let room = 100u64.saturating_sub(p.taken_before(kind));
            in_range(u64::from(p.percent(kind).unwrap_or(0)), 0, room)
        })
    }

    /// Every problem of the dispatcher settings, at most one per field, in field order. The
    /// daemon and the settings page share these rules (#368).
    pub fn field_errors(&self) -> Vec<FieldError> {
        let checks = [
            (
                DispatchField::CodexPercent,
                self.worker_pool
                    .and_then(|p| in_range(u64::from(p.codex_percent), 0, 100)),
            ),
            (
                DispatchField::AntigravityPercent,
                self.share_problem(AgentKind::Antigravity),
            ),
            (
                DispatchField::GeminiPercent,
                self.share_problem(AgentKind::Gemini),
            ),
            (
                DispatchField::OpenCodePercent,
                self.share_problem(AgentKind::OpenCode),
            ),
            (DispatchField::PiPercent, self.share_problem(AgentKind::Pi)),
            (
                DispatchField::AcpPercent,
                self.share_problem(AgentKind::Acp),
            ),
            (
                DispatchField::BranchPrefix,
                (!is_slug(&self.branch_prefix)).then_some(Problem::Slug),
            ),
            (
                DispatchField::MaxWorkers,
                at_least(u64::from(self.max_workers), 1),
            ),
            (DispatchField::CloneRoot, text_problem(&self.clone_root)),
            (
                DispatchField::WorktreeRoot,
                text_problem(&self.worktree_root)
                    .or_else(|| self.worktrees_overlap().then_some(Problem::Overlap)),
            ),
            (
                DispatchField::ClaudeCodeProgram,
                program_problem(&self.agent_programs.claude_code),
            ),
            (
                DispatchField::CodexProgram,
                program_problem(&self.agent_programs.codex),
            ),
            (
                DispatchField::AntigravityProgram,
                program_problem(&self.agent_programs.antigravity),
            ),
            (
                DispatchField::GeminiProgram,
                program_problem(&self.agent_programs.gemini),
            ),
            (
                DispatchField::OpenCodeProgram,
                program_problem(&self.agent_programs.opencode),
            ),
            (
                DispatchField::PiProgram,
                program_problem(&self.agent_programs.pi),
            ),
            (
                DispatchField::AcpProgram,
                program_problem(&self.agent_programs.acp),
            ),
            (
                DispatchField::AcpArgs,
                command_problem(&self.agent_programs.acp_args),
            ),
            (
                DispatchField::AcpGuarded,
                command_problem(&self.agent_programs.acp_guarded),
            ),
            (
                DispatchField::UsageThresholdPercent,
                in_range(u64::from(self.usage_threshold_percent), 1, 100),
            ),
            (
                DispatchField::CoresPerWorker,
                at_least(u64::from(self.cores_per_worker), 1),
            ),
            (
                DispatchField::MaxRestarts,
                in_range(u64::from(self.max_restarts), 0, 20),
            ),
            (
                DispatchField::HangTimeoutSeconds,
                at_least(self.hang_timeout_seconds, 60),
            ),
            (
                DispatchField::LeaseGraceSeconds,
                at_least(self.lease_grace_seconds, 60),
            ),
            (
                DispatchField::CiGraceSeconds,
                in_range(self.ci_grace_seconds, 0, 3600),
            ),
            (
                DispatchField::MinFreeDiskPercent,
                in_range(u64::from(self.min_free_disk_percent), 0, 50),
            ),
            (
                DispatchField::KeepFreeGb,
                in_range(self.keep_free_gb.unwrap_or(0), 0, MAX_KEEP_FREE_GB),
            ),
            (
                DispatchField::LeftoverExpiryDays,
                in_range(u64::from(self.leftover_expiry_days), 0, 365),
            ),
            (
                DispatchField::BuildBudgetGb,
                in_range(self.build_budget_gb, 0, MAX_BUILD_BUDGET_GB),
            ),
            (
                DispatchField::RemoteBranchGraceHours,
                in_range(u64::from(self.remote_branch_grace_hours), 0, 24 * 90),
            ),
            (
                DispatchField::MaxFollowUpsPerRun,
                in_range(
                    u64::from(self.max_follow_ups_per_run),
                    0,
                    u64::from(super::follow_up::MAX_PER_RUN_LIMIT),
                ),
            ),
        ];
        checks
            .into_iter()
            .filter_map(|(field, problem)| problem.map(|problem| FieldError { field, problem }))
            .collect()
    }
}

fn is_slug(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 32
        && s.bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
        && !s.starts_with('-')
        && !s.ends_with('-')
}

fn at_least(value: u64, min: u64) -> Option<Problem> {
    (value < min).then_some(Problem::AtLeast { min })
}

fn in_range(value: u64, min: u64, max: u64) -> Option<Problem> {
    (!(min..=max).contains(&value)).then_some(Problem::Range { min, max })
}

/// A folder or program: something besides blanks, and no control characters.
/// A folder setting compared as text: trimmed, without trailing slashes; `~` stays as it is.
fn folder_key(value: &str) -> String {
    let trimmed = value.trim();
    let key = trimmed.trim_end_matches('/');
    if key.is_empty() && !trimmed.is_empty() {
        "/".to_owned()
    } else {
        key.to_owned()
    }
}

/// `a` and `b` are the same folder or one lies inside the other.
fn nested(a: &str, b: &str) -> bool {
    let inside = |inner: &str, outer: &str| {
        inner == outer
            || outer == "/"
            || inner
                .strip_prefix(outer)
                .is_some_and(|rest| rest.starts_with('/'))
    };
    inside(a, b) || inside(b, a)
}

fn text_problem(value: &str) -> Option<Problem> {
    if value.trim().is_empty() {
        Some(Problem::Empty)
    } else if value.chars().any(char::is_control) {
        Some(Problem::Control)
    } else {
        None
    }
}

/// An agent's program path: empty is fine (found automatically), control characters are not.
fn program_problem(value: &str) -> Option<Problem> {
    value
        .chars()
        .any(char::is_control)
        .then_some(Problem::Control)
}

/// A command line of the ACP agent (#1821): no control characters, every quote closed.
fn command_problem(value: &str) -> Option<Problem> {
    program_problem(value).or_else(|| split_command_line(value).is_err().then_some(Problem::Quote))
}

/// Why `value` is no usable branch name; also the check of a repository's own branch settings.
#[must_use]
pub fn branch_problem(value: &str) -> Option<Problem> {
    if value.is_empty() {
        return Some(Problem::Empty);
    }
    let ok = !value.starts_with(['-', '/'])
        && !value.contains("..")
        && value
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'/' | b'.'));
    (!ok).then_some(Problem::BranchName)
}

/// A forge login in `trusted_authors`: no blanks, commas or control characters, no option-like
/// leading dash, at most 255 characters.
#[must_use]
pub fn login_problem(login: &str) -> Option<Problem> {
    let ok = !login.is_empty()
        && login.chars().count() <= 255
        && !login.starts_with('-')
        && !login
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || c == ',');
    (!ok).then(|| Problem::Login {
        login: login.chars().filter(|c| !c.is_control()).take(64).collect(),
    })
}

/// A setting the daemon checks, named as in `orchestration.json` (`dispatch.<field>`, except
/// `trusted_authors` at the top level).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DispatchField {
    MaxWorkers,
    CloneRoot,
    WorktreeRoot,
    MergeMethod,
    ClaudeCodeProgram,
    CodexProgram,
    AntigravityProgram,
    GeminiProgram,
    #[serde(rename = "opencode_program")]
    OpenCodeProgram,
    PiProgram,
    AcpProgram,
    AcpArgs,
    AcpGuarded,
    TrustedAuthors,
    UsageThresholdPercent,
    CodexPercent,
    AntigravityPercent,
    GeminiPercent,
    #[serde(rename = "opencode_percent")]
    OpenCodePercent,
    PiPercent,
    AcpPercent,
    BranchPrefix,
    CoresPerWorker,
    MaxRestarts,
    HangTimeoutSeconds,
    LeaseGraceSeconds,
    CiGraceSeconds,
    MinFreeDiskMb,
    MinFreeDiskPercent,
    KeepFreeGb,
    BuildBudgetGb,
    LeftoverExpiryDays,
    RemoteBranchGraceHours,
    MaxFollowUpsPerRun,
}

impl DispatchField {
    const fn key(self) -> &'static str {
        match self {
            Self::MaxWorkers => "dispatch.max_workers",
            Self::CloneRoot => "dispatch.clone_root",
            Self::WorktreeRoot => "dispatch.worktree_root",
            Self::MergeMethod => "dispatch.merge_method",
            Self::ClaudeCodeProgram => "dispatch.agent_programs.claude_code",
            Self::CodexProgram => "dispatch.agent_programs.codex",
            Self::AntigravityProgram => "dispatch.agent_programs.antigravity",
            Self::GeminiProgram => "dispatch.agent_programs.gemini",
            Self::OpenCodeProgram => "dispatch.agent_programs.opencode",
            Self::PiProgram => "dispatch.agent_programs.pi",
            Self::AcpProgram => "dispatch.agent_programs.acp",
            Self::AcpArgs => "dispatch.agent_programs.acp_args",
            Self::AcpGuarded => "dispatch.agent_programs.acp_guarded",
            Self::TrustedAuthors => "trusted_authors",
            Self::UsageThresholdPercent => "dispatch.usage_threshold_percent",
            Self::CodexPercent => "dispatch.worker_pool.codex_percent",
            Self::AntigravityPercent => "dispatch.worker_pool.antigravity_percent",
            Self::GeminiPercent => "dispatch.worker_pool.gemini_percent",
            Self::OpenCodePercent => "dispatch.worker_pool.opencode_percent",
            Self::PiPercent => "dispatch.worker_pool.pi_percent",
            Self::AcpPercent => "dispatch.worker_pool.acp_percent",
            Self::BranchPrefix => "dispatch.branch_prefix",
            Self::CoresPerWorker => "dispatch.cores_per_worker",
            Self::MaxRestarts => "dispatch.max_restarts",
            Self::HangTimeoutSeconds => "dispatch.hang_timeout_seconds",
            Self::LeaseGraceSeconds => "dispatch.lease_grace_seconds",
            Self::CiGraceSeconds => "dispatch.ci_grace_seconds",
            Self::MinFreeDiskMb => "dispatch.min_free_disk_mb",
            Self::MinFreeDiskPercent => "dispatch.min_free_disk_percent",
            Self::KeepFreeGb => "dispatch.keep_free_gb",
            Self::BuildBudgetGb => "dispatch.build_budget_gb",
            Self::LeftoverExpiryDays => "dispatch.leftover_expiry_days",
            Self::RemoteBranchGraceHours => "dispatch.remote_branch_grace_hours",
            Self::MaxFollowUpsPerRun => "dispatch.max_follow_ups_per_run",
        }
    }
}

/// Why a value is refused. The app words it per field; [`FieldError::message`] is the daemon's
/// wording.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Problem {
    /// Required and blank.
    Empty,
    /// Contains a control character.
    Control,
    /// Not a whole number.
    Number,
    Range {
        min: u64,
        max: u64,
    },
    AtLeast {
        min: u64,
    },
    /// Not a branch name git and the forges accept.
    BranchName,
    /// Not 1-32 lowercase letters, digits or dashes.
    Slug,
    /// This entry is not a login.
    Login {
        login: String,
    },
    /// The worktree folder is, holds or lies inside the clone folder or a projects folder.
    Overlap,
    /// A command line with a quote left open (#1821).
    Quote,
}

/// One refused setting.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldError {
    pub field: DispatchField,
    pub problem: Problem,
}

impl FieldError {
    /// Daemon wording, e.g. `dispatch.max_workers must be at least 1`.
    pub fn message(&self) -> String {
        let key = self.field.key();
        match &self.problem {
            Problem::Empty => format!("{key} must not be empty"),
            Problem::Control => format!("{key} must not contain control characters"),
            Problem::Quote => format!("{key} has a quote that is not closed"),
            Problem::Number => format!("{key} must be a whole number"),
            Problem::Range { min, max } => format!("{key} must be {min}-{max}"),
            Problem::AtLeast { min } => format!("{key} must be at least {min}"),
            Problem::BranchName => format!("{key} is not a valid branch name"),
            Problem::Slug => format!("{key} must be 1-32 lowercase letters, digits or dashes"),
            Problem::Login { .. } => {
                format!("{key} must be logins without blanks, commas or a leading dash")
            }
            Problem::Overlap => {
                format!("{key} must be apart from the clone folder and the projects folders")
            }
        }
    }
}

/// Dispatcher score weights (spec 7.1 item 4). Defaults are the proposal of the spec.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ScoreWeights {
    pub p0: i64,
    pub p1: i64,
    pub p2: i64,
    pub p3: i64,
    /// Added per full hour since the issue was created, so nothing starves.
    pub age_per_hour: i64,
    /// Added for the manual boost label.
    pub boost: i64,
    /// Added for an issue of the next release, in full when no due date is set or it is due
    /// within a day (or overdue); see [`Self::release_bonus_at`] (#1850).
    pub release_bonus: i64,
    /// Days before its due date at which the next release's bonus starts to grow (#1850): due
    /// this many days away or later, an issue of it gets `release_far_percent` of
    /// `release_bonus`; due in one day or less (or overdue) all of it; linear in between. Also
    /// the window in which a due release moves its repository ahead in the fair share.
    pub release_due_days: i64,
    /// Percent of `release_bonus` a release due `release_due_days` or more away still adds.
    pub release_far_percent: i64,
    /// Actual name of the manual boost label.
    pub boost_label: String,
}

impl ScoreWeights {
    /// Highest points one priority, the boost or the release bonus may add (#1349).
    pub const MAX_POINTS: i64 = 10_000;
    /// Highest points per hour of age (#1349): beyond it age would drown every other weight.
    pub const MAX_PER_HOUR: i64 = 1_000;
    /// Longest window before a release's due date (#1850): one year.
    pub const MAX_DUE_DAYS: i64 = 365;

    /// The release bonus for an issue of the next release due in `due_in_days` (#1850; negative:
    /// overdue, `None`: no due date). No due date and due in at most one day (today, tomorrow,
    /// overdue) add the full `release_bonus`; due `release_due_days` or more away adds
    /// `release_far_percent` of it; in between it falls linearly, rounded down. So a nearer
    /// deadline never ranks below a later one, and a release without a date keeps the bonus it
    /// always had.
    #[must_use]
    pub fn release_bonus_at(&self, due_in_days: Option<i64>) -> i64 {
        let full = self.release_bonus;
        let Some(days) = due_in_days else {
            return full;
        };
        let far = full * self.release_far_percent.clamp(0, 100) / 100;
        let window = self.release_due_days.max(1);
        if days <= 1 {
            full
        } else if days >= window {
            far
        } else {
            // 1 < days < window, so window >= 3 here.
            far + (full - far) * (window - days) / (window - 1)
        }
    }

    /// The weights outside their range, as `key must be min-max` (#1349). A negative or huge
    /// weight would silently turn the dispatch order upside down, so it is refused.
    pub fn validate(&self) -> Result<(), String> {
        let ranged = [
            ("p0", self.p0, 0, Self::MAX_POINTS),
            ("p1", self.p1, 0, Self::MAX_POINTS),
            ("p2", self.p2, 0, Self::MAX_POINTS),
            ("p3", self.p3, 0, Self::MAX_POINTS),
            ("age_per_hour", self.age_per_hour, 0, Self::MAX_PER_HOUR),
            ("boost", self.boost, 0, Self::MAX_POINTS),
            ("release_bonus", self.release_bonus, 0, Self::MAX_POINTS),
            (
                "release_due_days",
                self.release_due_days,
                1,
                Self::MAX_DUE_DAYS,
            ),
            ("release_far_percent", self.release_far_percent, 0, 100),
        ];
        match ranged
            .iter()
            .find(|(_, value, min, max)| !(*min..=*max).contains(value))
        {
            Some((key, _, min, max)) => Err(format!("{key} must be {min}-{max}")),
            None => Ok(()),
        }
    }
}

impl Default for ScoreWeights {
    fn default() -> Self {
        Self {
            p0: 1000,
            p1: 300,
            p2: 100,
            p3: 30,
            age_per_hour: 1,
            boost: 500,
            release_bonus: 200,
            release_due_days: 14,
            release_far_percent: 25,
            boost_label: "boost".to_owned(),
        }
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            repos: Vec::new(),
            lease_seconds: 14_400,
            profile: Profile::default(),
            trusted_authors: Vec::new(),
            score: ScoreWeights::default(),
            dispatch: DispatchConfig::default(),
            hosts: Vec::new(),
            satellite_files: Vec::new(),
            local_host: super::local_host::LocalHost::default(),
            platform_aliases: BTreeMap::new(),
            orchestrator_accounts: BTreeMap::new(),
            orchestrator_hint_done: false,
            orchestrator_writers: BTreeMap::new(),
            halted: false,
            legacy_test_desktop: None,
            legacy_on_start: None,
            legacy_start_session: None,
            forge_writing: crate::forge_language::ForgeWriting::default(),
        }
    }
}

/// How far the orchestrator may go in a repository (spec 13).
///
/// Migration default: a repository listed in `orchestration.json` before this field existed
/// was already written to and dispatched from, so a missing `state` means `Active`. Repositories
/// that are not listed stay read only (`Observed`), and `Settings::disabled_repos` means `Off`;
/// see [`RepoState::resolve`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RepoState {
    /// Not polled, not touched.
    Off,
    /// Read only: no labels, comments or other forge writes.
    Observed,
    /// Writes (labels, comments), no dispatching of workers.
    Paused,
    /// Writes and dispatching.
    #[default]
    Active,
}

impl RepoState {
    pub const fn writes(self) -> bool {
        matches!(self, Self::Paused | Self::Active)
    }

    pub const fn dispatches(self) -> bool {
        matches!(self, Self::Active)
    }

    /// State of a repo from the shared settings (`disabled`) and its orchestration rule.
    pub fn resolve(disabled: bool, rule: Option<&RepoConfig>) -> Self {
        if disabled {
            Self::Off
        } else {
            rule.map_or(Self::Observed, |r| r.state)
        }
    }
}

/// Relative share of worker slots for a repository.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RepoWeight {
    High,
    #[default]
    Normal,
    Low,
}

impl RepoWeight {
    fn is_normal(&self) -> bool {
        *self == Self::Normal
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RepoConfig {
    /// Created for a weight preference before the repository had an orchestration state.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub implicit_state: bool,
    #[serde(default, skip_serializing_if = "RepoWeight::is_normal")]
    pub weight: RepoWeight,
    pub account_id: String,
    pub full_name: String,
    /// Human whose pending questions should be assigned to them; absent disables this rule.
    #[serde(default)]
    pub human: Option<String>,
    #[serde(default = "yes")]
    pub releases: bool,
    #[serde(default)]
    pub state: RepoState,
    /// Merge style of this repo; absent uses the dispatcher's default (#383).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub merge_method: Option<crate::model::MergeMethod>,
    /// Built-in rules switched off for this repo (#347); every other rule is on.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub rules_off: BTreeSet<Rule>,
    /// Explicit working copy of this repo (#427); absent searches the projects folders and then
    /// `clone_root`. `~` is the home folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_path: Option<String>,
    /// Score weights of this repo (#569); absent uses the global `score`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub score: Option<ScoreWeights>,
    /// Status checks that must be green before the orchestrator merges, on top of the checks
    /// the forge requires (#569, spec 7.5); empty means the forge's required checks only.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub required_checks: Vec<String>,
    /// What the intake does with the issues that were already open when the repo was turned on
    /// (#598). Absent keeps the old behaviour (`Ask`): configs written before this field existed
    /// were already classified.
    #[serde(default, skip_serializing_if = "Backlog::is_ask")]
    pub backlog: Backlog,
    /// When the maintainer turned the repo on; the line between backlog and new issues (#598).
    #[serde(
        default,
        with = "time::serde::rfc3339::option",
        skip_serializing_if = "Option::is_none"
    )]
    pub adopted_at: Option<time::OffsetDateTime>,
    /// Whether the `needs-human` label description links the question format spec, so a foreign
    /// author who sees the label learns how questions work (#705). Off by default.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub label_spec_link: bool,
    /// Question routing (#704): a worker's question on an issue with `label` goes to `to`
    /// instead of `human`; the first matching rule wins, without a match `human` is asked.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub routes: Vec<Route>,
    /// How the repo's workers run: without permission prompts (default) or under the agent's own
    /// permission checks and sandbox (release-gate review H1, `docs/security.md`).
    #[serde(default, skip_serializing_if = "WorkerPermissions::is_unattended")]
    pub worker_permissions: WorkerPermissions,
    /// Whether the repo's workers may propose follow-up issues (`gitoodo worker follow-up`, spec
    /// 8.3); the dispatcher creates them and the intake asks for approval. On by default.
    #[serde(default = "yes", skip_serializing_if = "is_yes")]
    pub worker_follow_ups: bool,
    /// Whether new and changed issues of the repo are triaged by a small model (type, priority,
    /// size, dependencies, duplicates, readiness; `crate::triage`). On by default.
    #[serde(default = "yes", skip_serializing_if = "is_yes")]
    pub triage: bool,
    /// Whether triage also works through the issues open before it started, a few per poll,
    /// after the new ones and only below the usage threshold (#1471). On by default; it runs
    /// only where [`Self::triage`] does.
    #[serde(default = "yes", skip_serializing_if = "is_yes")]
    pub triage_backlog: bool,
    /// The repo's own triage rules (`crate::triage::rules`): free text, at most
    /// [`crate::triage::rules::MAX_RULES_CHARS`] characters. They add to the general ones
    /// (`ai.triage.rules`) and win over them and over the built-in rules where they conflict.
    /// Empty by default.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub triage_rules: String,
    /// Whether the built-in context optimisation curates the repo's agent context files by pull
    /// request (#2241, `crate::repo_context`). On by default.
    #[serde(default = "yes", skip_serializing_if = "is_yes")]
    pub context_optimization: bool,
    /// Whether a follow-up a worker proposed waits for a maintainer's approval before a worker
    /// picks it up; absent follows `dispatch.follow_up_approval` (off by default). Configs from
    /// before this field that switched the rule `follow_up_approval` off keep it off
    /// ([`Config::follow_up_approval_of`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follow_up_approval: Option<bool>,
    /// Whether the repo's workers may use their agent's sub-agents (#952). Off by default: the
    /// sub-agent tool and the multi-agent features are switched off per run, and an agent program
    /// a worker starts from its shell is ended (`docs/security.md`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub worker_sub_agents: bool,
    /// The MCP servers the repo's workers may load, by name. Workers start lean
    /// (`agent::lean`): none of the user's MCP servers, plugins or skills load unless named here.
    /// Empty by default.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub worker_mcp_servers: Vec<String>,
    /// Local files and folders of the repository's working copy that go into every new worktree
    /// (#1583), relative to the repository: copied or sent like the files an issue names
    /// (`docs/orchestrator/inputs.md`). A file named like a credential only by its exact path.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub worktree_files: Vec<String>,
    /// The repository's checkout files (`crate::checkout_files`): git-ignored files every
    /// worktree gets, each a source on the main machine and a target in the repository. Empty by
    /// default; only entries the person confirmed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub checkout_files: Vec<crate::checkout_files::CheckoutFile>,
    /// The language Gitoodo writes in on this repo's forge (#980); absent uses the app setting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forge_language: Option<crate::forge_language::ForgeLanguage>,
    /// The repo's version logic (#1142): scheme, which labels and issue types raise which part,
    /// or its own script; absent is SemVer with every preset ([`super::version`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<super::version::VersionConfig>,
    /// The repo's release assignment rules (#1143), in order; absent uses the default rules
    /// ([`super::assignment::default_rules`]: follow-ups join their parent's release, and with
    /// release planning on, urgent issues join the next release), which is how existing configs
    /// keep their behaviour without being rewritten.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_rules: Option<Vec<super::assignment::AssignmentRule>>,
    /// The steps that run when one of the repo's releases is completed (#1145), in order;
    /// absent uses [`super::release_run::default_steps`] (close milestone, notes, tag, draft
    /// release).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_automations: Option<Vec<super::release_run::ReleaseStep>>,
    /// The task a release session's agent starts on (#1146); absent uses
    /// [`super::release_run::session::DEFAULT_TASK`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_session_task: Option<String>,
    /// Which issues the autopilot starts new workers on (#1442): the next release (default),
    /// one chosen release or everything. Triage, the resolver and running work are never
    /// scoped. Configs from before this field load as [`ReleaseFocus::Next`].
    #[serde(default, skip_serializing_if = "ReleaseFocus::is_next")]
    pub release_focus: ReleaseFocus,
    /// The person's explicit permission for the autopilot to start ready issues in no release
    /// while nothing in the release focus can start (`docs/orchestrator/release.md`, "Release
    /// focus"); never an issue of another release. Off by default: the focus holds and the
    /// autopilot stands still. Configs from before this field load as off.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub release_focus_overflow: bool,
    /// Issues the person let start without a release while the release focus held ("Start
    /// without a release"); only these and what they depend on, never one of another release.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub release_focus_admitted: Vec<u64>,
    /// Gitoodo's own review of the repo's worker pull requests before the merge (#2134,
    /// `docs/orchestrator/pr-review.md`): off, report only (default) or must pass, its level,
    /// agent and model.
    #[serde(
        default,
        skip_serializing_if = "crate::pr_review::Settings::is_default"
    )]
    pub pr_review: crate::pr_review::Settings,
    /// The account whose token an approved test run of the repository's own app gets (#2083,
    /// `docs/test-access.md`, "Approved test run with a real account"); absent: the repository
    /// has no test runs with a real account.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub test_account: Option<TestAccount>,
    /// The branch pull requests and worker branches of this repository go to (#2710,
    /// [`crate::repo_branches`]); absent follows the forge's default branch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub integration_branch: Option<String>,
    /// The branch releases are cut from (#2710); absent when the repository has none of its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_branch: Option<String>,
}

/// Where an approved test run's account and its token come from (#2083). Only the main host
/// reads the token, on demand, and hands it to the run's processes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "source", rename_all = "snake_case", deny_unknown_fields)]
pub enum TestAccount {
    /// An account connected in this Gitoodo: its settings entry and its token in Gitoodo's store.
    Connected { id: String },
    /// An account Gitoodo does not use itself (a test forge): its entry kept here, its token in
    /// an entry of the system store the person keeps (`service`, `entry`), read without a
    /// prompt. Nothing needs to be copied into Gitoodo.
    Store {
        account: crate::store::settings::AccountConfig,
        service: String,
        entry: String,
    },
}

impl TestAccount {
    /// The id of the account the run gets (its token variable is `GITOODO_TOKEN_<ID>`).
    #[must_use]
    pub fn id(&self) -> &str {
        match self {
            Self::Connected { id } => id,
            Self::Store { account, .. } => &account.id,
        }
    }
}

/// The release the autopilot of a repository works on (#1442, `docs/orchestrator/release.md`,
/// "Release focus"). Only new worker starts follow it; the issues a focused issue depends on are
/// always in. Without any release (no open release milestone, no `release:next`) it has no effect.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ReleaseFocus {
    /// Only the next release: its milestone, `release:next` and their dependencies.
    #[default]
    Next,
    /// One open release milestone, held by its forge id so a rename keeps it; `title` is the
    /// title it had when it was chosen, for the app while the milestones are not read. A
    /// release that is closed, deleted or no version any more falls back to [`Self::Next`].
    Release {
        id: u64,
        #[serde(default)]
        title: String,
    },
    /// Every ready issue: the next release first, then the rest (the behaviour before #1442).
    All,
}

impl ReleaseFocus {
    pub const fn is_next(&self) -> bool {
        matches!(self, Self::Next)
    }
}

/// How the workers of a repo run (`docs/security.md`). In both modes only the issue (opened by a
/// trusted author) and the comments of trusted people steer a worker.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkerPermissions {
    /// No permission prompts (the agent's "skip permissions"/"yolo" mode), so a worker finishes
    /// without anyone watching. Comments of untrusted people never reach the worker.
    #[default]
    Unattended,
    /// The agent's own permission checks and sandbox stay on (Claude Code `auto` mode, Codex
    /// `workspace-write` sandbox, Gemini sandbox). Comments of untrusted people reach the worker
    /// as fenced, quoted data, never as instructions.
    Guarded,
}

impl WorkerPermissions {
    pub const fn is_unattended(&self) -> bool {
        matches!(self, Self::Unattended)
    }
}

/// One routing rule of a repo (#704): issues carrying `label` ask `to`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Route {
    pub label: String,
    pub to: String,
}

/// Most routing rules per repo; more is a sign of a team structure the labels should carry.
pub const MAX_ROUTES: usize = 50;

/// The maintainer's choice for the issues already open when a repo is turned on (#598).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Backlog {
    /// Classify every open issue and ask where needed (approval, clarification).
    #[default]
    Ask,
    /// Take the backlog as approved: every issue opened before `adopted_at` becomes ready
    /// without a question.
    Ready,
    /// Leave the backlog alone: no labels, comments or milestones on issues and pull requests
    /// opened before `adopted_at`. The default when a repo is turned on in the app.
    New,
}

impl Backlog {
    pub const fn is_ask(&self) -> bool {
        matches!(self, Self::Ask)
    }
}

impl RepoConfig {
    fn weight_preference(account: &str, repo: &str, weight: RepoWeight) -> Self {
        Self {
            implicit_state: true,
            weight,
            ..Self::observed(account, repo)
        }
    }

    /// A listed but observed repo with every option at its default.
    #[must_use]
    pub fn observed(account: &str, repo: &str) -> Self {
        Self {
            account_id: account.to_owned(),
            full_name: repo.to_owned(),
            human: None,
            releases: true,
            state: RepoState::Observed,
            implicit_state: false,
            weight: RepoWeight::Normal,
            merge_method: None,
            rules_off: BTreeSet::new(),
            local_path: None,
            score: None,
            required_checks: Vec::new(),
            backlog: Backlog::Ask,
            adopted_at: None,
            label_spec_link: false,
            routes: Vec::new(),
            worker_permissions: WorkerPermissions::Unattended,
            worker_follow_ups: true,
            triage: true,
            triage_backlog: true,
            triage_rules: String::new(),
            context_optimization: true,
            follow_up_approval: None,
            worker_sub_agents: false,
            worker_mcp_servers: Vec::new(),
            worktree_files: Vec::new(),
            checkout_files: Vec::new(),
            forge_language: None,
            version: None,
            release_rules: None,
            release_automations: None,
            release_session_task: None,
            release_focus: ReleaseFocus::Next,
            release_focus_overflow: false,
            release_focus_admitted: Vec::new(),
            test_account: None,
            integration_branch: None,
            release_branch: None,
            pr_review: crate::pr_review::Settings::default(),
        }
    }

    /// The assignment rules in effect (#1143): the repo's own list, else the default rules for
    /// its release planning switch.
    #[must_use]
    pub fn effective_release_rules(&self) -> Vec<super::assignment::AssignmentRule> {
        self.release_rules
            .clone()
            .unwrap_or_else(|| super::assignment::default_rules(self.releases))
    }

    /// Whether the issue or pull request opened at `created_at` belongs to the backlog that
    /// existed before the repo was turned on (#598). Without `adopted_at` nothing is backlog.
    pub fn in_backlog(&self, created_at: time::OffsetDateTime) -> bool {
        self.adopted_at.is_some_and(|at| created_at < at)
    }

    /// The backlog handling for the item opened at `created_at`; `None` for new items.
    pub fn backlog_for(&self, created_at: time::OffsetDateTime) -> Option<Backlog> {
        self.in_backlog(created_at).then_some(self.backlog)
    }

    /// Whether `rule` may write to the forge for this repo: the state must write and the
    /// rule must be switched on (#347).
    pub fn rule_writes(&self, rule: Rule) -> bool {
        rule_writes(self.state, !self.rules_off.contains(&rule))
    }
}

/// Options of one repo that only `orchestration.json` held before (#569): whose questions get
/// assigned, whether release planning runs and the question routing rules (#704).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoOptions {
    #[serde(default)]
    pub weight: RepoWeight,
    pub human: Option<String>,
    pub releases: bool,
    /// The `needs-human` label description links the question format spec (#705).
    pub label_spec_link: bool,
    #[serde(default)]
    pub routes: Vec<Route>,
    /// How the repo's workers run (release-gate review H1).
    #[serde(default)]
    pub worker_permissions: WorkerPermissions,
    /// Whether the repo's workers may propose follow-up issues (spec 8.3).
    #[serde(default = "yes")]
    pub worker_follow_ups: bool,
    /// Whether new and changed issues are triaged (`crate::triage`); on by default.
    #[serde(default = "yes")]
    pub triage: bool,
    /// Whether triage also works through the older issues (#1471); on by default.
    #[serde(default = "yes")]
    pub triage_backlog: bool,
    /// The repo's own triage rules; empty by default.
    #[serde(default)]
    pub triage_rules: String,
    /// Whether the context optimisation curates the repo's agent context files (#2241); on by
    /// default.
    #[serde(default = "yes")]
    pub context_optimization: bool,
    /// Whether the repo's worker follow-ups wait for approval, as in effect: the repo's own
    /// choice, else the default for all repos (off).
    #[serde(default)]
    pub follow_up_approval: bool,
    /// Whether the repo's workers may use sub-agents (#952); off by default.
    #[serde(default)]
    pub worker_sub_agents: bool,
    /// The MCP servers the repo's workers may load (none by default).
    #[serde(default)]
    pub worker_mcp_servers: Vec<String>,
    /// Local files that go into every new worktree (#1583); none by default.
    #[serde(default)]
    pub worktree_files: Vec<String>,
    /// The repository's checkout files (`crate::checkout_files`); none by default.
    #[serde(default)]
    pub checkout_files: Vec<crate::checkout_files::CheckoutFile>,
    /// The repo's own "Language on the forge" (#980); `None` follows the app setting.
    #[serde(default)]
    pub forge_language: Option<crate::forge_language::ForgeLanguage>,
    /// The repo's own merge style (#383, #926); `None` follows the default for new repositories,
    /// `dispatch.merge_method`.
    #[serde(default)]
    pub merge_method: Option<crate::model::MergeMethod>,
}

impl Default for RepoOptions {
    fn default() -> Self {
        Self {
            human: None,
            releases: true,
            label_spec_link: false,
            routes: Vec::new(),
            worker_permissions: WorkerPermissions::Unattended,
            worker_follow_ups: true,
            triage: true,
            triage_backlog: true,
            triage_rules: String::new(),
            context_optimization: true,
            follow_up_approval: false,
            worker_sub_agents: false,
            worker_mcp_servers: Vec::new(),
            worktree_files: Vec::new(),
            checkout_files: Vec::new(),
            forge_language: None,
            weight: RepoWeight::Normal,
            merge_method: None,
        }
    }
}

/// Why a routing rule was refused; `index` is its position in the submitted list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RouteProblem {
    pub index: usize,
    /// `label` or `to`.
    pub field: RouteField,
    pub problem: Problem,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RouteField {
    Label,
    To,
}

/// The routing rules as stored: trimmed, `@` dropped from the login, blank rows left out, a
/// repeated label (any case) kept once (first wins).
///
/// # Errors
/// The first refused rule: a label without a login or the other way round, a control character
/// in the label, a login no forge accepts, or more than [`MAX_ROUTES`] rules.
pub fn clean_routes(routes: &[Route]) -> Result<Vec<Route>, RouteProblem> {
    let mut out: Vec<Route> = Vec::new();
    for (index, route) in routes.iter().enumerate() {
        let label = route.label.trim();
        let to = route.to.trim().trim_start_matches('@').trim();
        if label.is_empty() && to.is_empty() {
            continue;
        }
        let refuse = |field, problem| RouteProblem {
            index,
            field,
            problem,
        };
        if label.is_empty() {
            return Err(refuse(RouteField::Label, Problem::Empty));
        }
        if label.chars().any(char::is_control) {
            return Err(refuse(RouteField::Label, Problem::Control));
        }
        if to.is_empty() {
            return Err(refuse(RouteField::To, Problem::Empty));
        }
        if let Some(problem) = login_problem(to) {
            return Err(refuse(RouteField::To, problem));
        }
        if out.len() >= MAX_ROUTES {
            return Err(refuse(
                RouteField::Label,
                Problem::Range {
                    min: 0,
                    max: MAX_ROUTES as u64,
                },
            ));
        }
        if !out.iter().any(|r| r.label.eq_ignore_ascii_case(label)) {
            out.push(Route {
                label: label.to_owned(),
                to: to.to_owned(),
            });
        }
    }
    Ok(out)
}

/// Who a worker's question on an issue with `labels` goes to (#704): the first routing rule
/// whose label the issue carries (any case), else the repo's `human`, else `None` (the worker's
/// own choice stays).
#[must_use]
pub fn route_for(repo: Option<&RepoConfig>, labels: &[String]) -> Option<String> {
    let repo = repo?;
    repo.routes
        .iter()
        .find(|r| labels.iter().any(|l| l.eq_ignore_ascii_case(&r.label)))
        .map(|r| r.to.clone())
        .or_else(|| repo.human.clone())
}

/// Per-repo dispatcher policy (#569): an optional score override and extra merge-gate checks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoPolicy {
    /// The repo's own weights; `None` follows `global_score`.
    pub score: Option<ScoreWeights>,
    /// The global weights, shown as the starting point of an override.
    pub global_score: ScoreWeights,
    /// Check names that must be green on top of the forge's required checks.
    pub required_checks: Vec<String>,
}

/// Built-in rules that can be switched off per repo (#347).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Rule {
    /// Assigning pending questions to the human and unblocking issues whose dependencies closed.
    QueueCare,
    /// Repo label catalog and label normalization (status, classification).
    LabelHygiene,
    /// Removing `needs-human`/`blocked` once the human answered.
    AnswerDetection,
    /// Cleaning up finished worker leases and flagging unmerged work.
    Sweep,
    /// Merging reviewed pull requests.
    MergeGate,
    /// Plan issue and milestone assignment.
    Milestones,
    /// Approval questions on contributions of authors without write access (#705). Off: no new
    /// question is posted and such contributions wait untouched; answers already given still count.
    ForeignIntake,
    /// Approval questions on follow-ups Gitoodo's own workers proposed (#950). Not one of the
    /// generic rules any more: the choice is [`RepoConfig::follow_up_approval`], off by default.
    /// The name stays readable, so a repo that switched it off earlier keeps it off, and
    /// [`Config::set_rule`] with it sets the repo's choice.
    FollowUpApproval,
    /// The resolver (`docs/orchestrator/resolver.md`): one automatic attempt of a coding agent on a
    /// stuck issue before a human is asked. Runs only while the repo's Autopilot is on and
    /// [`DispatchConfig::resolver`] is on.
    Resolver,
    /// Overlap wait (#1576, `dispatch::overlap`): an issue whose files a running branch of the
    /// repo already changes waits up to 30 minutes for that branch to land before it starts.
    OverlapWait,
}

impl Rule {
    /// The generic rules, on unless a repo switches them off.
    pub const ALL: [Self; 9] = [
        Self::QueueCare,
        Self::LabelHygiene,
        Self::AnswerDetection,
        Self::Sweep,
        Self::MergeGate,
        Self::Milestones,
        Self::ForeignIntake,
        Self::Resolver,
        Self::OverlapWait,
    ];
}

/// The single decision every built-in rule checks before a forge write (#347).
pub const fn rule_writes(state: RepoState, switched_on: bool) -> bool {
    state.writes() && switched_on
}

const fn yes() -> bool {
    true
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's `skip_serializing_if` passes a reference"
)]
const fn is_yes(value: &bool) -> bool {
    *value
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Profile {
    /// Canonical label -> actual label name. Missing keys keep the canonical name. Keys may be
    /// legacy names (`status:bereit`); they are read as their canonical English name.
    pub names: BTreeMap<String, String>,
    /// Additional labels kept in the repository catalog.
    pub extra_labels: Vec<LabelSpec>,
}

impl Profile {
    pub fn name<'a>(&'a self, canonical: &'a str) -> &'a str {
        self.names
            .iter()
            .find(|(key, _)| catalog::alias(key) == canonical)
            .map_or(canonical, |(_, name)| name.as_str())
    }

    /// Canonical English name of an actual label: the role it is configured for, else its legacy
    /// meaning ([`catalog::alias`]: `status:bereit` is `ready`, `prio:1` is `priority:p1`,
    /// `an:mensch` is `needs-human`), else the label itself. Legacy names are read so a repo whose
    /// issues still carry them works without a bulk rewrite; Gitoodo writes only the catalog
    /// names and removes a legacy alias together with its role ([`Self::actual_names`]).
    pub fn canonical<'a>(&'a self, actual: &'a str) -> &'a str {
        self.names
            .iter()
            .find(|(_, name)| name.as_str() == actual)
            .map_or_else(|| catalog::alias(actual), |(key, _)| catalog::alias(key))
    }

    /// The labels of `present` (an issue's actual labels) that stand for `canonical`: the
    /// configured or catalog name and any legacy alias of it. Removing a role removes all of
    /// them, so an `an:mensch` cannot keep an answered issue waiting for a human.
    pub fn actual_names<'a>(&self, canonical: &str, present: &'a [String]) -> Vec<&'a str> {
        present
            .iter()
            .filter(|label| self.canonical(label) == canonical)
            .map(String::as_str)
            .collect()
    }

    pub fn labels(&self, actual: &[String]) -> BTreeSet<String> {
        actual
            .iter()
            .map(|name| self.canonical(name).to_owned())
            .collect()
    }

    pub fn catalog(&self) -> Vec<LabelSpec> {
        let mut labels: Vec<_> = include_str!("labels.tsv")
            .lines()
            .filter_map(|line| {
                let mut parts = line.splitn(3, '\t');
                Some(LabelSpec {
                    name: self.name(parts.next()?).to_owned(),
                    color: parts.next()?.to_owned(),
                    description: parts.next().unwrap_or_default().to_owned(),
                })
            })
            .collect();
        labels.extend(self.extra_labels.clone());
        labels
    }

    /// The catalog of one repository: [`Self::catalog`], with the `needs-human` description
    /// linking the question format spec when the repo switched that on (#705).
    pub fn catalog_for(&self, repo: &RepoConfig) -> Vec<LabelSpec> {
        let mut labels = self.catalog();
        if repo.label_spec_link {
            let name = self.name(catalog::NEEDS_HUMAN);
            for label in labels.iter_mut().filter(|l| l.name == name) {
                label.description = catalog::NEEDS_HUMAN_LINKED.to_owned();
            }
        }
        labels
    }

    /// Uses the repository label `existing` for the catalog role shown as `catalog` (spec 5.6,
    /// setup assistant); `None` restores the canonical name. Earlier names of the role, legacy
    /// keys included, are replaced. Unknown roles are refused; [`Config::validate`] checks the rest.
    pub fn map_label(&mut self, catalog: &str, existing: Option<&str>) -> Result<(), String> {
        let canonical = self.canonical(catalog).to_owned();
        if !Self::default()
            .catalog()
            .iter()
            .any(|l| l.name == canonical)
        {
            return Err("unknown catalog label".into());
        }
        self.names.retain(|key, _| catalog::alias(key) != canonical);
        if let Some(name) = existing.filter(|name| *name != canonical) {
            self.names.insert(canonical, name.to_owned());
        }
        Ok(())
    }
}

/// File name of the orchestration configuration below the config folder.
pub const FILE_NAME: &str = "orchestration.json";

/// Why `orchestration.json` cannot be used (release-gate review M9): the file, what is wrong and,
/// for a parse error, where. Never a quote of the file, so no token pasted into it leaks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConfigProblem {
    pub path: PathBuf,
    pub kind: ProblemKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub column: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProblemKind {
    /// The file exists but cannot be read.
    Unreadable,
    /// Not valid JSON.
    Syntax,
    /// Ends too early.
    Truncated,
    /// Valid JSON, but a value has the wrong type or an unknown name.
    Value,
    /// Parsed, but a rule is broken (Gitoodo's own wording).
    Invalid(String),
}

impl std::fmt::Display for ConfigProblem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let what = match &self.kind {
            ProblemKind::Unreadable => "cannot be read".to_owned(),
            ProblemKind::Syntax => "is not valid JSON".to_owned(),
            ProblemKind::Truncated => "ends too early".to_owned(),
            ProblemKind::Value => "has a value of the wrong type or name".to_owned(),
            ProblemKind::Invalid(reason) => format!("is invalid: {reason}"),
        };
        write!(f, "{} {what}", self.path.display())?;
        if let (Some(line), Some(column)) = (self.line, self.column) {
            write!(f, " (line {line}, column {column})")?;
        }
        Ok(())
    }
}

impl Config {
    /// Missing config leaves the daemon read-only. Invalid config fails closed. A config without
    /// this machine's name gets the default from the system's host name (#750), in memory; the
    /// app writes it once ([`Self::migrate_file`]).
    pub fn load(dir: &Path) -> Result<Self, String> {
        Self::load_checked(dir).map_err(|problem| problem.to_string())
    }

    /// [`Self::load`] with the reason as a [`ConfigProblem`]: the file, and for a parse error its
    /// line and column (release-gate review M9).
    ///
    /// # Errors
    /// The file exists but cannot be read, parsed or validated.
    pub fn load_checked(dir: &Path) -> Result<Self, ConfigProblem> {
        let path = dir.join(FILE_NAME);
        let problem = |kind: ProblemKind, at: Option<(usize, usize)>| ConfigProblem {
            path: path.clone(),
            kind,
            line: at.map(|a| a.0),
            column: at.map(|a| a.1),
        };
        let mut config: Self = match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| {
                // Only the category and the position: serde's message can quote the file.
                let kind = match e.classify() {
                    serde_json::error::Category::Data => ProblemKind::Value,
                    serde_json::error::Category::Eof => ProblemKind::Truncated,
                    _ => ProblemKind::Syntax,
                };
                problem(kind, (e.line() > 0).then(|| (e.line(), e.column())))
            })?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Self::default(),
            Err(_) => return Err(problem(ProblemKind::Unreadable, None)),
        };
        config.migrate_local_host(super::local_host::system_host_name().as_deref());
        config.migrate_test_desktop();
        config.dispatch.migrate_worker_program(Path::is_file);
        // The global "Language on the forge" lives in the app settings next to this file (#980).
        config.forge_writing = crate::forge_language::ForgeWriting::read(dir);
        config
            .validate()
            .map_err(|reason| problem(ProblemKind::Invalid(reason), None))?;
        Ok(config)
    }

    /// Validates and writes `orchestration.json` atomically; an invalid config is not written.
    /// A change made of a load and a save belongs in [`Self::update`], which holds the lock
    /// across both (`super::config_write`).
    pub fn save(&self, dir: &Path) -> Result<(), String> {
        self.validate()?;
        let bytes = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        // Under the lock and through a temp file of its own (#1382); keeps the last valid copy.
        Self::write_locked(dir, &bytes)
    }

    /// Stored states of the listed repositories of `account`, by full name. Unlisted
    /// repositories are `Observed` (see [`RepoState::resolve`]).
    pub fn states(&self, account: &str) -> BTreeMap<String, RepoState> {
        self.repos
            .iter()
            .filter(|r| r.account_id == account && !r.implicit_state)
            .map(|r| (r.full_name.clone(), r.state))
            .collect()
    }

    /// Stored non-normal worker-slot weights of the listed repositories of `account`, by full name.
    /// Absent repositories have [`RepoWeight::Normal`].
    pub fn weights(&self, account: &str) -> BTreeMap<String, RepoWeight> {
        self.repos
            .iter()
            .filter(|r| r.account_id == account && !r.weight.is_normal())
            .map(|r| (r.full_name.clone(), r.weight))
            .collect()
    }

    /// Listed repos of `account` the orchestrator does not work in (observed or paused): their
    /// foreign contributions need no approval, so the app leaves those approvals out (#705).
    /// Unlisted repos are not named: this config may not be the one that asked (another
    /// maintainer's orchestrator), and their approvals stay visible.
    pub fn ungated(&self, account: &str) -> Vec<String> {
        self.repos
            .iter()
            .filter(|r| r.account_id == account && !r.implicit_state && !r.state.dispatches())
            .map(|r| r.full_name.clone())
            .collect()
    }

    /// Listed repos of `account` with the autopilot on (`active`): only what waits there counts
    /// for "Fragen an mich" (#897).
    pub fn autopilot(&self, account: &str) -> Vec<String> {
        self.repos
            .iter()
            .filter(|r| r.account_id == account && r.state.dispatches())
            .map(|r| r.full_name.clone())
            .collect()
    }

    /// Sets the state of `account`/`repo`. An existing rule keeps its other fields; a new rule is
    /// only added for a state other than `Observed`, which unlisted repositories already have.
    /// `Off` belongs to the shared settings (`disabled_repos`), not to this file.
    ///
    /// A repo that starts writing here for the first time leaves its backlog alone
    /// (`Backlog::New` from now, #598); [`Config::adopt`] records another choice.
    pub fn set_state(&mut self, account: &str, repo: &str, state: RepoState) {
        self.set_state_at(account, repo, state, time::OffsetDateTime::now_utc());
    }

    fn set_state_at(
        &mut self,
        account: &str,
        repo: &str,
        state: RepoState,
        now: time::OffsetDateTime,
    ) {
        if let Some(rule) = self
            .repos
            .iter_mut()
            .find(|r| r.account_id == account && r.full_name == repo)
        {
            if rule.adopted_at.is_none() {
                if state.writes() && rule.state == RepoState::Observed {
                    rule.backlog = Backlog::New;
                    rule.adopted_at = Some(now);
                } else if state == RepoState::Active {
                    // One that wrote before without the line drawn (older files) keeps its
                    // backlog and gets the line when it is switched on, so the gates count
                    // from the moment it works (#337).
                    rule.adopted_at = Some(now);
                }
            }
            rule.state = state;
            rule.implicit_state = false;
        } else if state != RepoState::Observed {
            let first_write = state.writes();
            self.repos.push(RepoConfig {
                account_id: account.to_owned(),
                full_name: repo.to_owned(),
                human: None,
                releases: true,
                state,
                implicit_state: false,
                weight: RepoWeight::Normal,
                merge_method: None,
                rules_off: BTreeSet::new(),
                local_path: None,
                score: None,
                required_checks: Vec::new(),
                backlog: if first_write {
                    Backlog::New
                } else {
                    Backlog::Ask
                },
                adopted_at: first_write.then_some(now),
                label_spec_link: false,
                routes: Vec::new(),
                worker_permissions: WorkerPermissions::Unattended,
                worker_follow_ups: true,
                triage: true,
                triage_backlog: true,
                triage_rules: String::new(),
                context_optimization: true,
                follow_up_approval: None,
                worker_sub_agents: false,
                worker_mcp_servers: Vec::new(),
                worktree_files: Vec::new(),
                checkout_files: Vec::new(),
                forge_language: None,
                version: None,
                release_rules: None,
                release_automations: None,
                release_session_task: None,
                release_focus: Default::default(),
                release_focus_overflow: false,
                release_focus_admitted: Vec::new(),
                test_account: None,
                integration_branch: None,
                release_branch: None,
                pr_review: crate::pr_review::Settings::default(),
            });
        }
    }

    /// Turns `account`/`repo` to `state` with the backlog handling the maintainer confirmed in
    /// the preview (#598). The line between backlog and new issues is drawn now.
    pub fn adopt(&mut self, account: &str, repo: &str, state: RepoState, backlog: Backlog) {
        self.adopt_at(
            account,
            repo,
            state,
            backlog,
            time::OffsetDateTime::now_utc(),
        );
    }

    pub(crate) fn adopt_at(
        &mut self,
        account: &str,
        repo: &str,
        state: RepoState,
        backlog: Backlog,
        now: time::OffsetDateTime,
    ) {
        self.set_state_at(account, repo, state, now);
        if let Some(rule) = self
            .repos
            .iter_mut()
            .find(|r| r.account_id == account && r.full_name == repo)
        {
            rule.backlog = backlog;
            rule.adopted_at = Some(now);
        }
    }

    /// The merge style wanted for `account`/`repo` and whether the repo itself set it (#383): a
    /// repo's own style wins over the dispatcher's default.
    pub fn merge_style_for(&self, account: &str, repo: &str) -> (crate::model::MergeMethod, bool) {
        match self
            .repos
            .iter()
            .find(|r| r.account_id == account && r.full_name == repo)
            .and_then(|r| r.merge_method)
        {
            Some(method) => (method, true),
            None => (self.dispatch.merge_method, false),
        }
    }

    /// Stores (or with `None` clears) the merge style of one repo. A rule that would be empty is
    /// not created.
    pub fn set_merge_method(
        &mut self,
        account: &str,
        repo: &str,
        method: Option<crate::model::MergeMethod>,
    ) {
        if let Some(rule) = self
            .repos
            .iter_mut()
            .find(|r| r.account_id == account && r.full_name == repo)
        {
            rule.merge_method = method;
        } else if method.is_some() {
            self.repos.push(RepoConfig {
                account_id: account.to_owned(),
                full_name: repo.to_owned(),
                human: None,
                releases: true,
                state: RepoState::Observed,
                implicit_state: false,
                weight: RepoWeight::Normal,
                merge_method: method,
                rules_off: BTreeSet::new(),
                local_path: None,
                score: None,
                required_checks: Vec::new(),
                backlog: Backlog::Ask,
                adopted_at: None,
                label_spec_link: false,
                routes: Vec::new(),
                worker_permissions: WorkerPermissions::Unattended,
                worker_follow_ups: true,
                triage: true,
                triage_backlog: true,
                triage_rules: String::new(),
                context_optimization: true,
                follow_up_approval: None,
                worker_sub_agents: false,
                worker_mcp_servers: Vec::new(),
                worktree_files: Vec::new(),
                checkout_files: Vec::new(),
                forge_language: None,
                version: None,
                release_rules: None,
                release_automations: None,
                release_session_task: None,
                release_focus: Default::default(),
                release_focus_overflow: false,
                release_focus_admitted: Vec::new(),
                test_account: None,
                integration_branch: None,
                release_branch: None,
                pr_review: crate::pr_review::Settings::default(),
            });
        }
    }

    /// Sets (or with `None` or blank clears) the explicit working copy of `account`/`repo` (#427).
    pub fn set_local_path(&mut self, account: &str, repo: &str, path: Option<&str>) {
        let path = path
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .map(str::to_owned);
        if let Some(rule) = self
            .repos
            .iter_mut()
            .find(|r| r.account_id == account && r.full_name == repo)
        {
            rule.local_path = path;
        } else if path.is_some() {
            self.repos.push(RepoConfig {
                account_id: account.to_owned(),
                full_name: repo.to_owned(),
                human: None,
                releases: true,
                state: RepoState::Observed,
                implicit_state: false,
                weight: RepoWeight::Normal,
                merge_method: None,
                rules_off: BTreeSet::new(),
                local_path: path,
                score: None,
                required_checks: Vec::new(),
                backlog: Backlog::Ask,
                adopted_at: None,
                label_spec_link: false,
                routes: Vec::new(),
                worker_permissions: WorkerPermissions::Unattended,
                worker_follow_ups: true,
                triage: true,
                triage_backlog: true,
                triage_rules: String::new(),
                context_optimization: true,
                follow_up_approval: None,
                worker_sub_agents: false,
                worker_mcp_servers: Vec::new(),
                worktree_files: Vec::new(),
                checkout_files: Vec::new(),
                forge_language: None,
                version: None,
                release_rules: None,
                release_automations: None,
                release_session_task: None,
                release_focus: Default::default(),
                release_focus_overflow: false,
                release_focus_admitted: Vec::new(),
                test_account: None,
                integration_branch: None,
                release_branch: None,
                pr_review: crate::pr_review::Settings::default(),
            });
        }
    }

    /// The working copy of `account`/`repo` per [`repo_clone::resolve`]; `base_url` is the
    /// account's server. The single answer to "where is this repo on this host".
    #[must_use]
    pub fn local_copy(
        &self,
        home: &Path,
        account: &str,
        base_url: &str,
        repo: &str,
    ) -> crate::repo_clone::LocalCopy {
        let own = self
            .repos
            .iter()
            .find(|r| r.account_id == account && r.full_name == repo)
            .and_then(|r| r.local_path.as_deref());
        crate::repo_clone::resolve(
            own,
            &self.dispatch.projects_folders,
            &self.dispatch.clone_root,
            home,
            base_url,
            repo,
        )
    }

    /// The version logic of `account`/`repo` (#1142): its own, else the default (SemVer with
    /// every preset).
    #[must_use]
    pub fn version_config(&self, account: &str, repo: &str) -> super::version::VersionConfig {
        self.repos
            .iter()
            .find(|r| r.account_id == account && r.full_name == repo)
            .and_then(|r| r.version.clone())
            .unwrap_or_default()
    }

    /// Stores (or with `None` clears) the version logic of one repo (#1142) after
    /// [`super::version::validate`]; clearing an unlisted repo creates no entry.
    ///
    /// # Errors
    /// The problems of an invalid config; nothing is stored then.
    pub fn set_version_config(
        &mut self,
        account: &str,
        repo: &str,
        version: Option<super::version::VersionConfig>,
    ) -> Result<(), Vec<super::version::VersionProblem>> {
        if let Some(config) = &version {
            let problems = super::version::validate(config);
            if !problems.is_empty() {
                return Err(problems);
            }
        }
        if let Some(rule) = self
            .repos
            .iter_mut()
            .find(|r| r.account_id == account && r.full_name == repo)
        {
            rule.version = version;
        } else if version.is_some() {
            self.repos.push(RepoConfig {
                account_id: account.to_owned(),
                full_name: repo.to_owned(),
                human: None,
                releases: true,
                state: RepoState::Observed,
                implicit_state: false,
                weight: RepoWeight::Normal,
                merge_method: None,
                rules_off: BTreeSet::new(),
                local_path: None,
                score: None,
                required_checks: Vec::new(),
                backlog: Backlog::Ask,
                adopted_at: None,
                label_spec_link: false,
                routes: Vec::new(),
                worker_permissions: WorkerPermissions::Unattended,
                worker_follow_ups: true,
                triage: true,
                triage_backlog: true,
                triage_rules: String::new(),
                context_optimization: true,
                follow_up_approval: None,
                worker_sub_agents: false,
                worker_mcp_servers: Vec::new(),
                worktree_files: Vec::new(),
                checkout_files: Vec::new(),
                forge_language: None,
                version,
                release_rules: None,
                release_automations: None,
                release_session_task: None,
                release_focus: Default::default(),
                release_focus_overflow: false,
                release_focus_admitted: Vec::new(),
                test_account: None,
                integration_branch: None,
                release_branch: None,
                pr_review: crate::pr_review::Settings::default(),
            });
        }
        Ok(())
    }

    /// The assignment rules in effect for `account`/`repo` (#1143): its own list, else the
    /// default rules for its release planning switch.
    #[must_use]
    pub fn release_rules(
        &self,
        account: &str,
        repo: &str,
    ) -> Vec<super::assignment::AssignmentRule> {
        self.repo(account, repo).map_or_else(
            || super::assignment::default_rules(true),
            RepoConfig::effective_release_rules,
        )
    }

    /// Stores (or with `None` goes back to the default) the assignment rules of one repo
    /// (#1143) after [`super::assignment::validate`]; clearing an unlisted repo creates no entry.
    /// Whether a named release exists is checked by the caller against the forge.
    ///
    /// # Errors
    /// The problems of an invalid list; nothing is stored then.
    pub fn set_release_rules(
        &mut self,
        account: &str,
        repo: &str,
        rules: Option<Vec<super::assignment::AssignmentRule>>,
    ) -> Result<(), Vec<super::assignment::RuleProblem>> {
        if let Some(list) = &rules {
            let problems = super::assignment::validate(list);
            if !problems.is_empty() {
                return Err(problems);
            }
        }
        if let Some(entry) = self
            .repos
            .iter_mut()
            .find(|r| r.account_id == account && r.full_name == repo)
        {
            entry.release_rules = rules;
        } else if rules.is_some() {
            self.repos.push(RepoConfig {
                release_rules: rules,
                ..RepoConfig::observed(account, repo)
            });
        }
        Ok(())
    }

    /// The release automation steps of `account`/`repo` in effect (#1145): its own list, else
    /// [`super::release_run::default_steps`].
    #[must_use]
    pub fn release_steps(&self, account: &str, repo: &str) -> Vec<super::release_run::ReleaseStep> {
        self.repo(account, repo)
            .and_then(|r| r.release_automations.clone())
            .unwrap_or_else(super::release_run::default_steps)
    }

    /// Stores (or with `None` goes back to the default) the release automation steps of one repo
    /// (#1145) after [`super::release_run::validate`]; clearing an unlisted repo creates no
    /// entry.
    ///
    /// # Errors
    /// The problems of an invalid list; nothing is stored then.
    pub fn set_release_steps(
        &mut self,
        account: &str,
        repo: &str,
        steps: Option<Vec<super::release_run::ReleaseStep>>,
    ) -> Result<(), Vec<super::release_run::StepProblem>> {
        if let Some(list) = &steps {
            let problems = super::release_run::validate(list);
            if !problems.is_empty() {
                return Err(problems);
            }
        }
        if let Some(entry) = self
            .repos
            .iter_mut()
            .find(|r| r.account_id == account && r.full_name == repo)
        {
            entry.release_automations = steps;
        } else if steps.is_some() {
            self.repos.push(RepoConfig {
                release_automations: steps,
                ..RepoConfig::observed(account, repo)
            });
        }
        Ok(())
    }

    /// The release session task of `account`/`repo`, `None` when it has none of its own.
    #[must_use]
    pub fn release_session_task(&self, account: &str, repo: &str) -> Option<&str> {
        self.repo(account, repo)
            .and_then(|r| r.release_session_task.as_deref())
            .filter(|t| !t.trim().is_empty())
    }

    /// Stores the release session task of `account`/`repo`; `None` or an empty text goes back to
    /// the default.
    ///
    /// # Errors
    /// Why the text cannot be stored (too long, control characters).
    pub fn set_release_session_task(
        &mut self,
        account: &str,
        repo: &str,
        task: Option<String>,
    ) -> Result<(), &'static str> {
        let task = task
            .map(|t| t.trim().replace("\r\n", "\n"))
            .filter(|t| !t.is_empty());
        if let Some(problem) = task
            .as_deref()
            .and_then(super::release_run::session::task_problem)
        {
            return Err(problem);
        }
        if let Some(entry) = self
            .repos
            .iter_mut()
            .find(|r| r.account_id == account && r.full_name == repo)
        {
            entry.release_session_task = task;
        } else if task.is_some() {
            self.repos.push(RepoConfig {
                release_session_task: task,
                ..RepoConfig::observed(account, repo)
            });
        }
        Ok(())
    }

    /// The release focus of `account`/`repo` (#1442); [`ReleaseFocus::Next`] for a repo without
    /// an entry.
    #[must_use]
    pub fn release_focus(&self, account: &str, repo: &str) -> ReleaseFocus {
        self.repo(account, repo)
            .map(|r| r.release_focus.clone())
            .unwrap_or_default()
    }

    /// Stores the release focus of one repo (#1442). A chosen release keeps a title of at most
    /// 200 characters, trimmed.
    pub fn set_release_focus(&mut self, account: &str, repo: &str, focus: ReleaseFocus) {
        let focus = match focus {
            ReleaseFocus::Release { id, title } => ReleaseFocus::Release {
                id,
                title: title.trim().chars().take(200).collect(),
            },
            other => other,
        };
        if let Some(entry) = self
            .repos
            .iter_mut()
            .find(|r| r.account_id == account && r.full_name == repo)
        {
            entry.release_focus = focus;
        } else if !focus.is_next() {
            self.repos.push(RepoConfig {
                release_focus: focus,
                ..RepoConfig::observed(account, repo)
            });
        }
    }

    /// Whether `account`/`repo` lets the autopilot take ready issues in no release while its
    /// release focus has nothing to start ([`RepoConfig::release_focus_overflow`]).
    #[must_use]
    pub fn release_focus_overflow(&self, account: &str, repo: &str) -> bool {
        self.repo(account, repo)
            .is_some_and(|r| r.release_focus_overflow)
    }

    /// Adds `numbers` to [`RepoConfig::release_focus_admitted`] of one repo.
    pub fn admit_release_focus(&mut self, account: &str, repo: &str, numbers: &[u64]) {
        if numbers.is_empty() {
            return;
        }
        let index = self
            .repos
            .iter()
            .position(|r| r.account_id == account && r.full_name == repo)
            .unwrap_or_else(|| {
                self.repos.push(RepoConfig::observed(account, repo));
                self.repos.len() - 1
            });
        let admitted = &mut self.repos[index].release_focus_admitted;
        admitted.extend(numbers);
        admitted.sort_unstable();
        admitted.dedup();
    }

    /// The pull request review settings of `account`/`repo` (#2134); unlisted repos have the
    /// defaults (report only, standard level, the worker's agent and model).
    #[must_use]
    pub fn pr_review_for(&self, account: &str, repo: &str) -> crate::pr_review::Settings {
        self.repo(account, repo)
            .map(|r| r.pr_review.clone())
            .unwrap_or_default()
    }

    /// Stores the pull request review settings of one repo (#2134), cleaned
    /// ([`crate::pr_review::Settings::cleaned`]); the defaults on an unlisted repo create no
    /// entry.
    pub fn set_pr_review(
        &mut self,
        account: &str,
        repo: &str,
        settings: crate::pr_review::Settings,
    ) {
        let settings = settings.cleaned();
        if let Some(entry) = self
            .repos
            .iter_mut()
            .find(|r| r.account_id == account && r.full_name == repo)
        {
            entry.pr_review = settings;
        } else if !settings.is_default() {
            self.repos.push(RepoConfig {
                pr_review: settings,
                ..RepoConfig::observed(account, repo)
            });
        }
    }

    /// The repository's own target and release branch settings (#2715, [`crate::repo_branches`]);
    /// `None` where it has none.
    #[must_use]
    pub fn branch_settings_for(
        &self,
        account: &str,
        repo: &str,
    ) -> (Option<String>, Option<String>) {
        self.repo(account, repo)
            .map(|r| (r.integration_branch.clone(), r.release_branch.clone()))
            .unwrap_or_default()
    }

    /// Stores the repository's target and release branch (#2715); `None` (or a blank name) goes
    /// back to automatic. Unset values on an unlisted repo create no entry.
    pub fn set_branch_settings(
        &mut self,
        account: &str,
        repo: &str,
        integration: Option<&str>,
        release: Option<&str>,
    ) {
        let clean = |v: Option<&str>| {
            v.map(str::trim)
                .filter(|b| !b.is_empty())
                .map(str::to_owned)
        };
        let (integration, release) = (clean(integration), clean(release));
        if let Some(entry) = self
            .repos
            .iter_mut()
            .find(|r| r.account_id == account && r.full_name == repo)
        {
            entry.integration_branch = integration;
            entry.release_branch = release;
        } else if integration.is_some() || release.is_some() {
            self.repos.push(RepoConfig {
                integration_branch: integration,
                release_branch: release,
                ..RepoConfig::observed(account, repo)
            });
        }
    }

    /// Stores a repository's worker-slot weight without changing its other settings.
    pub fn set_repo_weight(&mut self, account: &str, repo: &str, weight: RepoWeight) {
        if let Some(index) = self
            .repos
            .iter()
            .position(|r| r.account_id == account && r.full_name == repo)
        {
            let entry = &mut self.repos[index];
            entry.weight = weight;
            if weight.is_normal()
                && entry.implicit_state
                && *entry == RepoConfig::weight_preference(account, repo, weight)
            {
                self.repos.remove(index);
            }
        } else if weight != RepoWeight::Normal {
            self.repos
                .push(RepoConfig::weight_preference(account, repo, weight));
        }
    }

    /// Stores [`RepoConfig::release_focus_overflow`] of one repo.
    pub fn set_release_focus_overflow(&mut self, account: &str, repo: &str, on: bool) {
        if let Some(entry) = self
            .repos
            .iter_mut()
            .find(|r| r.account_id == account && r.full_name == repo)
        {
            entry.release_focus_overflow = on;
        } else if on {
            self.repos.push(RepoConfig {
                release_focus_overflow: true,
                test_account: None,
                integration_branch: None,
                release_branch: None,
                pr_review: crate::pr_review::Settings::default(),
                ..RepoConfig::observed(account, repo)
            });
        }
    }

    /// The score weights for `account`/`repo`: its own override, else the global ones (#569).
    #[must_use]
    pub fn score_for(&self, account: &str, repo: &str) -> &ScoreWeights {
        self.repos
            .iter()
            .find(|r| r.account_id == account && r.full_name == repo)
            .and_then(|r| r.score.as_ref())
            .unwrap_or(&self.score)
    }

    /// Stores (or with `None` clears) the score override of one repo (#569); clearing an
    /// unlisted repo creates no entry.
    pub fn set_repo_score(&mut self, account: &str, repo: &str, score: Option<ScoreWeights>) {
        if let Some(rule) = self
            .repos
            .iter_mut()
            .find(|r| r.account_id == account && r.full_name == repo)
        {
            rule.score = score;
        } else if score.is_some() {
            self.repos.push(RepoConfig {
                account_id: account.to_owned(),
                full_name: repo.to_owned(),
                human: None,
                releases: true,
                state: RepoState::Observed,
                implicit_state: false,
                weight: RepoWeight::Normal,
                merge_method: None,
                rules_off: BTreeSet::new(),
                local_path: None,
                score,
                required_checks: Vec::new(),
                backlog: Backlog::Ask,
                adopted_at: None,
                label_spec_link: false,
                routes: Vec::new(),
                worker_permissions: WorkerPermissions::Unattended,
                worker_follow_ups: true,
                triage: true,
                triage_backlog: true,
                triage_rules: String::new(),
                context_optimization: true,
                follow_up_approval: None,
                worker_sub_agents: false,
                worker_mcp_servers: Vec::new(),
                worktree_files: Vec::new(),
                checkout_files: Vec::new(),
                forge_language: None,
                version: None,
                release_rules: None,
                release_automations: None,
                release_session_task: None,
                release_focus: Default::default(),
                release_focus_overflow: false,
                release_focus_admitted: Vec::new(),
                test_account: None,
                integration_branch: None,
                release_branch: None,
                pr_review: crate::pr_review::Settings::default(),
            });
        }
    }

    /// Extra checks that must be green before `account`/`repo` is merged (#569).
    #[must_use]
    pub fn required_checks_for(&self, account: &str, repo: &str) -> Vec<String> {
        self.repos
            .iter()
            .find(|r| r.account_id == account && r.full_name == repo)
            .map_or_else(Vec::new, |r| r.required_checks.clone())
    }

    /// Stores the extra required checks of one repo (#569): names are trimmed, blanks and
    /// duplicates dropped.
    pub fn set_required_checks(&mut self, account: &str, repo: &str, names: &[String]) {
        let mut clean: Vec<String> = Vec::new();
        for name in names.iter().map(|n| n.trim()).filter(|n| !n.is_empty()) {
            if !clean.iter().any(|c| c == name) {
                clean.push(name.to_owned());
            }
        }
        if let Some(rule) = self
            .repos
            .iter_mut()
            .find(|r| r.account_id == account && r.full_name == repo)
        {
            rule.required_checks = clean;
        } else if !clean.is_empty() {
            self.repos.push(RepoConfig {
                account_id: account.to_owned(),
                full_name: repo.to_owned(),
                human: None,
                releases: true,
                state: RepoState::Observed,
                implicit_state: false,
                weight: RepoWeight::Normal,
                merge_method: None,
                rules_off: BTreeSet::new(),
                local_path: None,
                score: None,
                required_checks: clean,
                backlog: Backlog::Ask,
                adopted_at: None,
                label_spec_link: false,
                routes: Vec::new(),
                worker_permissions: WorkerPermissions::Unattended,
                worker_follow_ups: true,
                triage: true,
                triage_backlog: true,
                triage_rules: String::new(),
                context_optimization: true,
                follow_up_approval: None,
                worker_sub_agents: false,
                worker_mcp_servers: Vec::new(),
                worktree_files: Vec::new(),
                checkout_files: Vec::new(),
                forge_language: None,
                version: None,
                release_rules: None,
                release_automations: None,
                release_session_task: None,
                release_focus: Default::default(),
                release_focus_overflow: false,
                release_focus_admitted: Vec::new(),
                test_account: None,
                integration_branch: None,
                release_branch: None,
                pr_review: crate::pr_review::Settings::default(),
            });
        }
    }

    /// The score override and extra required checks of `account`/`repo` (#569).
    #[must_use]
    pub fn repo_policy(&self, account: &str, repo: &str) -> RepoPolicy {
        RepoPolicy {
            score: self
                .repos
                .iter()
                .find(|r| r.account_id == account && r.full_name == repo)
                .and_then(|r| r.score.clone()),
            global_score: self.score.clone(),
            required_checks: self.required_checks_for(account, repo),
        }
    }

    /// The config-only options of `account`/`repo` (#569); unlisted repos have the defaults.
    #[must_use]
    pub fn repo_options(&self, account: &str, repo: &str) -> RepoOptions {
        self.repos
            .iter()
            .find(|r| r.account_id == account && r.full_name == repo)
            .map_or_else(
                || RepoOptions {
                    follow_up_approval: self.dispatch.follow_up_approval,
                    ..RepoOptions::default()
                },
                |r| RepoOptions {
                    human: r.human.clone(),
                    releases: r.releases,
                    label_spec_link: r.label_spec_link,
                    routes: r.routes.clone(),
                    worker_permissions: r.worker_permissions,
                    worker_follow_ups: r.worker_follow_ups,
                    triage: r.triage,
                    triage_backlog: r.triage_backlog,
                    triage_rules: r.triage_rules.clone(),
                    context_optimization: r.context_optimization,
                    follow_up_approval: self.follow_up_approval_of(r),
                    worker_sub_agents: r.worker_sub_agents,
                    worker_mcp_servers: r.worker_mcp_servers.clone(),
                    worktree_files: r.worktree_files.clone(),
                    checkout_files: r.checkout_files.clone(),
                    forge_language: r.forge_language,
                    weight: r.weight,
                    merge_method: r.merge_method,
                },
            )
    }

    /// Stores the config-only options of `account`/`repo` (#569). A blank human clears the rule
    /// and a leading `@` is dropped; a login that no forge accepts is refused. Defaults on an
    /// unlisted repo create no entry.
    pub fn set_repo_options(
        &mut self,
        account: &str,
        repo: &str,
        human: Option<&str>,
        releases: bool,
        label_spec_link: bool,
    ) -> Result<(), Problem> {
        let human = human
            .map(|h| h.trim().trim_start_matches('@'))
            .filter(|h| !h.is_empty());
        if let Some(problem) = human.and_then(login_problem) {
            return Err(problem);
        }
        let human = human.map(str::to_owned);
        if let Some(rule) = self
            .repos
            .iter_mut()
            .find(|r| r.account_id == account && r.full_name == repo)
        {
            rule.human = human;
            rule.releases = releases;
            rule.label_spec_link = label_spec_link;
        } else if human.is_some() || !releases || label_spec_link {
            self.repos.push(RepoConfig {
                account_id: account.to_owned(),
                full_name: repo.to_owned(),
                human,
                releases,
                state: RepoState::Observed,
                implicit_state: false,
                weight: RepoWeight::Normal,
                merge_method: None,
                rules_off: BTreeSet::new(),
                local_path: None,
                score: None,
                required_checks: Vec::new(),
                backlog: Backlog::Ask,
                adopted_at: None,
                label_spec_link,
                routes: Vec::new(),
                worker_permissions: WorkerPermissions::Unattended,
                worker_follow_ups: true,
                triage: true,
                triage_backlog: true,
                triage_rules: String::new(),
                context_optimization: true,
                follow_up_approval: None,
                worker_sub_agents: false,
                worker_mcp_servers: Vec::new(),
                worktree_files: Vec::new(),
                checkout_files: Vec::new(),
                forge_language: None,
                version: None,
                release_rules: None,
                release_automations: None,
                release_session_task: None,
                release_focus: Default::default(),
                release_focus_overflow: false,
                release_focus_admitted: Vec::new(),
                test_account: None,
                integration_branch: None,
                release_branch: None,
                pr_review: crate::pr_review::Settings::default(),
            });
        }
        Ok(())
    }

    /// Stores the question routing rules of `account`/`repo` (#704), cleaned by
    /// [`clean_routes`]. No rules on an unlisted repo create no entry.
    ///
    /// # Errors
    /// The first refused rule; nothing is changed then.
    pub fn set_repo_routes(
        &mut self,
        account: &str,
        repo: &str,
        routes: &[Route],
    ) -> Result<(), RouteProblem> {
        let routes = clean_routes(routes)?;
        if let Some(entry) = self
            .repos
            .iter_mut()
            .find(|r| r.account_id == account && r.full_name == repo)
        {
            entry.routes = routes;
        } else if !routes.is_empty() {
            self.repos.push(RepoConfig {
                account_id: account.to_owned(),
                full_name: repo.to_owned(),
                human: None,
                releases: true,
                state: RepoState::Observed,
                implicit_state: false,
                weight: RepoWeight::Normal,
                merge_method: None,
                rules_off: BTreeSet::new(),
                local_path: None,
                score: None,
                required_checks: Vec::new(),
                backlog: Backlog::Ask,
                adopted_at: None,
                label_spec_link: false,
                routes,
                worker_permissions: WorkerPermissions::Unattended,
                worker_follow_ups: true,
                triage: true,
                triage_backlog: true,
                triage_rules: String::new(),
                context_optimization: true,
                follow_up_approval: None,
                worker_sub_agents: false,
                worker_mcp_servers: Vec::new(),
                worktree_files: Vec::new(),
                checkout_files: Vec::new(),
                forge_language: None,
                version: None,
                release_rules: None,
                release_automations: None,
                release_session_task: None,
                release_focus: Default::default(),
                release_focus_overflow: false,
                release_focus_admitted: Vec::new(),
                test_account: None,
                integration_branch: None,
                release_branch: None,
                pr_review: crate::pr_review::Settings::default(),
            });
        }
        Ok(())
    }

    /// How the workers of `account`/`repo` run; unlisted repos run unattended.
    #[must_use]
    pub fn worker_permissions(&self, account: &str, repo: &str) -> WorkerPermissions {
        self.repo(account, repo)
            .map_or(WorkerPermissions::Unattended, |r| r.worker_permissions)
    }

    /// Stores how the workers of `account`/`repo` run. The default on an unlisted repo creates
    /// no entry.
    pub fn set_worker_permissions(
        &mut self,
        account: &str,
        repo: &str,
        permissions: WorkerPermissions,
    ) {
        if let Some(rule) = self
            .repos
            .iter_mut()
            .find(|r| r.account_id == account && r.full_name == repo)
        {
            rule.worker_permissions = permissions;
        } else if !permissions.is_unattended() {
            let mut rule = RepoConfig::observed(account, repo);
            rule.worker_permissions = permissions;
            self.repos.push(rule);
        }
    }

    /// Whether the resolver may take a stuck issue of `account`/`repo`: the global switch, the
    /// repo's switch ([`Rule::Resolver`]) and the repo's Autopilot on (never paused or hidden).
    #[must_use]
    pub fn resolver_on(&self, account: &str, repo: &str) -> bool {
        self.dispatch.resolver
            && self.rule_on(account, repo, Rule::Resolver)
            && self
                .repo(account, repo)
                .is_some_and(|r| r.state.dispatches())
    }

    /// Whether the workers of `account`/`repo` may propose follow-up issues; unlisted repos may.
    #[must_use]
    pub fn worker_follow_ups(&self, account: &str, repo: &str) -> bool {
        self.repo(account, repo).is_none_or(|r| r.worker_follow_ups)
    }

    /// Stores whether the workers of `account`/`repo` may propose follow-up issues. The default
    /// (allowed) on an unlisted repo creates no entry.
    pub fn set_worker_follow_ups(&mut self, account: &str, repo: &str, allowed: bool) {
        if let Some(rule) = self
            .repos
            .iter_mut()
            .find(|r| r.account_id == account && r.full_name == repo)
        {
            rule.worker_follow_ups = allowed;
        } else if !allowed {
            let mut rule = RepoConfig::observed(account, repo);
            rule.worker_follow_ups = false;
            self.repos.push(rule);
        }
    }

    /// Whether new and changed issues of `account`/`repo` are triaged; unlisted repos are.
    #[must_use]
    pub fn triage(&self, account: &str, repo: &str) -> bool {
        self.repo(account, repo).is_none_or(|r| r.triage)
    }

    /// Stores whether `account`/`repo` triages new issues. The default (on) on an unlisted repo
    /// creates no entry.
    pub fn set_triage(&mut self, account: &str, repo: &str, on: bool) {
        if let Some(rule) = self
            .repos
            .iter_mut()
            .find(|r| r.account_id == account && r.full_name == repo)
        {
            rule.triage = on;
        } else if !on {
            let mut rule = RepoConfig::observed(account, repo);
            rule.triage = false;
            self.repos.push(rule);
        }
    }

    /// Stores whether `account`/`repo` works through its older issues (#1471). The default (on)
    /// on an unlisted repo creates no entry.
    pub fn set_triage_backlog(&mut self, account: &str, repo: &str, on: bool) {
        if let Some(rule) = self
            .repos
            .iter_mut()
            .find(|r| r.account_id == account && r.full_name == repo)
        {
            rule.triage_backlog = on;
        } else if !on {
            let mut rule = RepoConfig::observed(account, repo);
            rule.triage_backlog = false;
            self.repos.push(rule);
        }
    }

    /// Stores the own triage rules of `account`/`repo`, cleaned (`crate::triage::rules::check`).
    /// Empty rules on an unlisted repo create no entry.
    ///
    /// # Errors
    /// The rules are longer than [`crate::triage::rules::MAX_RULES_CHARS`]; nothing is stored.
    pub fn set_triage_rules(
        &mut self,
        account: &str,
        repo: &str,
        text: &str,
    ) -> Result<(), crate::triage::rules::TooLong> {
        let text = crate::triage::rules::check(text)?;
        if let Some(rule) = self
            .repos
            .iter_mut()
            .find(|r| r.account_id == account && r.full_name == repo)
        {
            rule.triage_rules = text;
        } else if !text.is_empty() {
            let mut rule = RepoConfig::observed(account, repo);
            rule.triage_rules = text;
            self.repos.push(rule);
        }
        Ok(())
    }

    /// Stores whether the context optimisation curates `account`/`repo` (#2241). The default
    /// (on) on an unlisted repo creates no entry.
    pub fn set_context_optimization(&mut self, account: &str, repo: &str, on: bool) {
        if let Some(rule) = self
            .repos
            .iter_mut()
            .find(|r| r.account_id == account && r.full_name == repo)
        {
            rule.context_optimization = on;
        } else if !on {
            let mut rule = RepoConfig::observed(account, repo);
            rule.context_optimization = false;
            self.repos.push(rule);
        }
    }

    /// Whether the context optimisation curates `account`/`repo` (#2241): on unless switched off.
    #[must_use]
    pub fn context_optimization(&self, account: &str, repo: &str) -> bool {
        self.repo(account, repo)
            .is_none_or(|r| r.context_optimization)
    }

    /// Whether a follow-up a worker of `account`/`repo` proposed waits for a maintainer's approval
    /// before a worker picks it up: the repo's own choice, else the default for all repos.
    #[must_use]
    pub fn follow_up_approval(&self, account: &str, repo: &str) -> bool {
        self.repo(account, repo)
            .map_or(self.dispatch.follow_up_approval, |r| {
                self.follow_up_approval_of(r)
            })
    }

    /// [`Self::follow_up_approval`] of a listed repo. A repo that switched the former rule
    /// `follow_up_approval` off and made no choice since stays off, whatever the default says.
    #[must_use]
    pub fn follow_up_approval_of(&self, repo: &RepoConfig) -> bool {
        repo.follow_up_approval.unwrap_or_else(|| {
            self.dispatch.follow_up_approval && !repo.rules_off.contains(&Rule::FollowUpApproval)
        })
    }

    /// Stores whether worker follow-ups of `account`/`repo` wait for approval. The repo keeps its
    /// own choice even when it equals the default, so changing the default later does not change
    /// it; an unlisted repo gets an entry only for a choice other than the default. The former
    /// rule entry is dropped, the choice replaces it.
    pub fn set_follow_up_approval(&mut self, account: &str, repo: &str, approve: bool) {
        if let Some(rule) = self
            .repos
            .iter_mut()
            .find(|r| r.account_id == account && r.full_name == repo)
        {
            rule.follow_up_approval = Some(approve);
            rule.rules_off.remove(&Rule::FollowUpApproval);
        } else if approve != self.dispatch.follow_up_approval {
            let mut rule = RepoConfig::observed(account, repo);
            rule.follow_up_approval = Some(approve);
            self.repos.push(rule);
        }
    }

    /// Whether the workers of `account`/`repo` may use sub-agents (#952); unlisted repos may not.
    #[must_use]
    pub fn worker_sub_agents(&self, account: &str, repo: &str) -> bool {
        self.repo(account, repo)
            .is_some_and(|r| r.worker_sub_agents)
    }

    /// Stores whether the workers of `account`/`repo` may use sub-agents. The default (not
    /// allowed) on an unlisted repo creates no entry.
    pub fn set_worker_sub_agents(&mut self, account: &str, repo: &str, allowed: bool) {
        if let Some(rule) = self
            .repos
            .iter_mut()
            .find(|r| r.account_id == account && r.full_name == repo)
        {
            rule.worker_sub_agents = allowed;
        } else if allowed {
            let mut rule = RepoConfig::observed(account, repo);
            rule.worker_sub_agents = true;
            self.repos.push(rule);
        }
    }

    /// The MCP servers the workers of `account`/`repo` may load; none for unlisted repos.
    #[must_use]
    pub fn worker_mcp_servers(&self, account: &str, repo: &str) -> Vec<String> {
        self.repo(account, repo)
            .map(|r| r.worker_mcp_servers.clone())
            .unwrap_or_default()
    }

    /// Stores the MCP servers the workers of `account`/`repo` may load, trimmed and each once.
    /// None on an unlisted repo creates no entry.
    ///
    /// # Errors
    /// A name that cannot be a server name, or too many names ([`crate::agent::lean`]).
    pub fn set_worker_mcp_servers(
        &mut self,
        account: &str,
        repo: &str,
        names: &[String],
    ) -> Result<(), String> {
        let names = crate::agent::lean::normalize_servers(names)?;
        if let Some(rule) = self
            .repos
            .iter_mut()
            .find(|r| r.account_id == account && r.full_name == repo)
        {
            rule.worker_mcp_servers = names;
        } else if !names.is_empty() {
            let mut rule = RepoConfig::observed(account, repo);
            rule.worker_mcp_servers = names;
            self.repos.push(rule);
        }
        Ok(())
    }

    /// The test account of `account`/`repo` for approved test runs (#2083); `None` when it has
    /// none or is not listed.
    #[must_use]
    pub fn test_account(&self, account: &str, repo: &str) -> Option<TestAccount> {
        self.repo(account, repo)
            .and_then(|r| r.test_account.clone())
            .filter(|test| !test.id().trim().is_empty())
    }

    /// Sets (or with `None` clears) the test account of a listed `account`/`repo`; `false` when
    /// the repo is not listed.
    pub fn set_test_account(
        &mut self,
        account: &str,
        repo: &str,
        test: Option<TestAccount>,
    ) -> bool {
        match self
            .repos
            .iter_mut()
            .find(|r| r.account_id == account && r.full_name == repo)
        {
            Some(entry) => {
                entry.test_account = test.filter(|test| !test.id().trim().is_empty());
                true
            }
            None => false,
        }
    }

    /// The local files that go into every new worktree of `account`/`repo` (#1583); none for
    /// unlisted repos.
    #[must_use]
    pub fn worktree_files(&self, account: &str, repo: &str) -> Vec<String> {
        self.repo(account, repo)
            .map(|r| r.worktree_files.clone())
            .unwrap_or_default()
    }

    /// Stores the local files for every new worktree of `account`/`repo`
    /// ([`crate::inputs::normalize_repo_files`]). None on an unlisted repo creates no entry.
    ///
    /// # Errors
    /// A path that is none inside the repository, or too many.
    pub fn set_worktree_files(
        &mut self,
        account: &str,
        repo: &str,
        paths: &[String],
    ) -> Result<(), String> {
        let paths = crate::inputs::normalize_repo_files(paths)?;
        if let Some(rule) = self
            .repos
            .iter_mut()
            .find(|r| r.account_id == account && r.full_name == repo)
        {
            rule.worktree_files = paths;
        } else if !paths.is_empty() {
            let mut rule = RepoConfig::observed(account, repo);
            rule.worktree_files = paths;
            self.repos.push(rule);
        }
        Ok(())
    }

    /// The checkout files of `account`/`repo` (`crate::checkout_files`); none for unlisted repos.
    #[must_use]
    pub fn checkout_files(
        &self,
        account: &str,
        repo: &str,
    ) -> Vec<crate::checkout_files::CheckoutFile> {
        self.repo(account, repo)
            .map(|r| r.checkout_files.clone())
            .unwrap_or_default()
    }

    /// Stores the checkout files of `account`/`repo` ([`crate::checkout_files::normalize`]). None
    /// on an unlisted repo creates no entry.
    ///
    /// # Errors
    /// A source that is no full path, a target outside the repository, or too many.
    pub fn set_checkout_files(
        &mut self,
        account: &str,
        repo: &str,
        files: &[crate::checkout_files::CheckoutFile],
    ) -> Result<(), String> {
        let files = crate::checkout_files::normalize(files)?;
        if let Some(rule) = self
            .repos
            .iter_mut()
            .find(|r| r.account_id == account && r.full_name == repo)
        {
            rule.checkout_files = files;
        } else if !files.is_empty() {
            let mut rule = RepoConfig::observed(account, repo);
            rule.checkout_files = files;
            self.repos.push(rule);
        }
        Ok(())
    }

    /// The repo's own "Language on the forge" (#980); `None` follows the app setting.
    #[must_use]
    pub fn forge_language(&self, account: &str, repo: &str) -> Option<ForgeLanguage> {
        self.repo(account, repo).and_then(|r| r.forge_language)
    }

    /// Stores the language override of `account`/`repo`; `None` follows the app setting again.
    /// Following the app setting on an unlisted repo creates no entry.
    pub fn set_forge_language(
        &mut self,
        account: &str,
        repo: &str,
        language: Option<ForgeLanguage>,
    ) {
        if let Some(rule) = self
            .repos
            .iter_mut()
            .find(|r| r.account_id == account && r.full_name == repo)
        {
            rule.forge_language = language;
        } else if language.is_some() {
            let mut rule = RepoConfig::observed(account, repo);
            rule.forge_language = language;
            self.repos.push(rule);
        }
    }

    /// The language Gitoodo writes in on an issue of `account`/`repo` (#980): the repo's
    /// override, else the app setting; `issue` (title and body) decides "language of the issue".
    #[must_use]
    pub fn forge_locale(&self, account: &str, repo: &str, issue: &str) -> Locale {
        self.forge_writing
            .locale(self.forge_language(account, repo), issue)
    }

    /// The repo entry of `account`/`repo`, if listed.
    #[must_use]
    pub fn repo(&self, account: &str, repo: &str) -> Option<&RepoConfig> {
        self.repos
            .iter()
            .find(|r| r.account_id == account && r.full_name == repo)
    }

    /// Switched-off built-in rules of the listed repositories of `account` that have any (#347).
    pub fn rules_off(&self, account: &str) -> BTreeMap<String, BTreeSet<Rule>> {
        self.repos
            .iter()
            .filter(|r| r.account_id == account && !r.rules_off.is_empty())
            .map(|r| (r.full_name.clone(), r.rules_off.clone()))
            .collect()
    }

    /// Whether the built-in `rule` is switched on for `account`/`repo`; rules are on unless a
    /// repo switched them off (#347). Callers combine this with the repo state.
    pub fn rule_on(&self, account: &str, repo: &str, rule: Rule) -> bool {
        if rule == Rule::FollowUpApproval {
            return self.follow_up_approval(account, repo);
        }
        !self
            .repos
            .iter()
            .any(|r| r.account_id == account && r.full_name == repo && r.rules_off.contains(&rule))
    }

    /// Switches one built-in rule of `account`/`repo` on or off. Switching a rule on for an
    /// unlisted repo changes nothing, so no rule entry is created for it.
    pub fn set_rule(&mut self, account: &str, repo: &str, rule: Rule, on: bool) {
        if rule == Rule::FollowUpApproval {
            self.set_follow_up_approval(account, repo, on);
            return;
        }
        if let Some(entry) = self
            .repos
            .iter_mut()
            .find(|r| r.account_id == account && r.full_name == repo)
        {
            if on {
                entry.rules_off.remove(&rule);
            } else {
                entry.rules_off.insert(rule);
            }
        } else if !on {
            self.repos.push(RepoConfig {
                account_id: account.to_owned(),
                full_name: repo.to_owned(),
                human: None,
                releases: true,
                state: RepoState::Observed,
                implicit_state: false,
                weight: RepoWeight::Normal,
                merge_method: None,
                rules_off: BTreeSet::from([rule]),
                local_path: None,
                score: None,
                required_checks: Vec::new(),
                backlog: Backlog::Ask,
                adopted_at: None,
                label_spec_link: false,
                routes: Vec::new(),
                worker_permissions: WorkerPermissions::Unattended,
                worker_follow_ups: true,
                triage: true,
                triage_backlog: true,
                triage_rules: String::new(),
                context_optimization: true,
                follow_up_approval: None,
                worker_sub_agents: false,
                worker_mcp_servers: Vec::new(),
                worktree_files: Vec::new(),
                checkout_files: Vec::new(),
                forge_language: None,
                version: None,
                release_rules: None,
                release_automations: None,
                release_session_task: None,
                release_focus: Default::default(),
                release_focus_overflow: false,
                release_focus_admitted: Vec::new(),
                test_account: None,
                integration_branch: None,
                release_branch: None,
                pr_review: crate::pr_review::Settings::default(),
            });
        }
    }

    /// Problems of the dispatcher settings and the trusted authors, in field order.
    pub fn field_errors(&self) -> Vec<FieldError> {
        let mut errors = self.dispatch.field_errors();
        if let Some(problem) = self.trusted_authors.iter().find_map(|l| login_problem(l)) {
            errors.push(FieldError {
                field: DispatchField::TrustedAuthors,
                problem,
            });
        }
        errors
    }

    pub fn validate(&self) -> Result<(), String> {
        if !(60..=604_800).contains(&self.lease_seconds) {
            return Err("lease_seconds must be between 60 and 604800".into());
        }
        if let Some(error) = self.field_errors().first() {
            return Err(error.message());
        }
        let mut seen = BTreeSet::new();
        for host in &self.hosts {
            validate_host_name(&host.name)?;
            validate_ssh_target(&host.ssh)?;
            if !seen.insert(&host.name) {
                return Err(format!("host {} is configured twice", host.name));
            }
            for alias in &host.aliases {
                validate_host_name(alias).map_err(|m| format!("host {}: {m}", host.name))?;
            }
            check_max_workers(host.max_workers).map_err(|m| format!("host {}: {m}", host.name))?;
            host.desktop
                .validate()
                .map_err(|m| format!("host {}: {m}", host.name))?;
        }
        self.validate_local_host()?;
        self.validate_host_aliases()?;
        check_max_workers(self.local_host.max_workers).map_err(|m| format!("local_host: {m}"))?;
        self.local_host
            .desktop
            .validate()
            .map_err(|m| format!("local_host: {m}"))?;
        let canonical = Profile::default().catalog();
        if self
            .profile
            .names
            .keys()
            .any(|key| !canonical.iter().any(|l| l.name == catalog::alias(key)))
        {
            return Err("profile.names contains an unknown canonical label".into());
        }
        let labels = self.profile.catalog();
        let names: BTreeSet<_> = labels.iter().map(|l| &l.name).collect();
        if names.len() != labels.len()
            || labels.iter().any(|l| {
                l.name.trim().is_empty()
                    || l.name.contains(['\n', '\r'])
                    || l.color.len() != 6
                    || !l.color.bytes().all(|c| c.is_ascii_hexdigit())
                    || l.description.chars().count() > 100
            })
        {
            return Err("label catalog requires unique nonempty names, six-digit colors and descriptions of at most 100 characters".into());
        }
        let repos: BTreeSet<_> = self
            .repos
            .iter()
            .map(|r| (&r.account_id, &r.full_name))
            .collect();
        if repos.len() != self.repos.len()
            || self.repos.iter().any(|r| {
                r.account_id.is_empty()
                    || !r.full_name.contains('/')
                    || r.human.as_ref().is_some_and(|h| h.trim().is_empty())
            })
        {
            return Err("repositories require unique account_id/full_name entries and a nonempty human login".into());
        }
        if self
            .repos
            .iter()
            .any(|r| clean_routes(&r.routes).as_ref() != Ok(&r.routes))
        {
            return Err("routes require a nonempty label, a valid login and unique labels".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod worker_program_tests {
    use super::*;

    #[test]
    fn agents_are_found_automatically_and_env_wins() {
        let mut config = Config::default();
        assert!(config.validate().is_ok());
        let d = &mut config.dispatch;
        assert!(d.agent_programs.is_empty());
        for kind in AgentKind::ALL {
            assert_eq!(d.configured_program(kind), None);
        }
        assert_eq!(d.claude_program(None), "claude");
        assert_eq!(d.claude_program(Some("  ")), "claude");
        assert_eq!(d.claude_program(Some("/bin/fake")), "/bin/fake");
        assert!(!d.custom_claude_program());
        d.agent_programs
            .set(AgentKind::Codex, " /opt/codex/bin/codex ");
        assert_eq!(
            d.configured_program(AgentKind::Codex),
            Some("/opt/codex/bin/codex")
        );
        // Codex's path never starts a Claude worker.
        assert_eq!(d.claude_program(None), "claude");
        assert!(!d.custom_claude_program());
        d.agent_programs.set(AgentKind::ClaudeCode, "/opt/stub");
        assert_eq!(d.claude_program(None), "/opt/stub");
        assert_eq!(d.claude_program(Some("/bin/fake")), "/bin/fake");
        assert!(d.custom_claude_program());
        // Control characters are refused per agent; empty is fine.
        d.agent_programs.set(AgentKind::Gemini, "gem\u{7}ini");
        assert!(
            d.field_errors()
                .iter()
                .any(|e| e.field == DispatchField::GeminiProgram && e.problem == Problem::Control)
        );
    }

    /// The former single `worker_program` moves to Claude Code once (#963).
    #[test]
    fn the_former_worker_program_moves_to_claude_code_once() {
        let exists = |p: &Path| p == Path::new("/opt/tools/claude-wrapper");
        let migrate = |legacy: &str, own: &str| {
            let mut d = DispatchConfig {
                worker_program: legacy.to_owned(),
                ..DispatchConfig::default()
            };
            d.agent_programs.claude_code = own.to_owned();
            let outcome = d.migrate_worker_program(exists);
            assert!(d.worker_program.is_empty());
            (outcome, d.agent_programs.claude_code)
        };
        // Empty: nothing to do.
        assert_eq!(migrate("", ""), (None, String::new()));
        assert_eq!(migrate("   ", ""), (None, String::new()));
        // The old default: found automatically.
        assert_eq!(
            migrate(" claude ", ""),
            (Some(ProgramMigration::Automatic), String::new())
        );
        // An absolute path to an existing file moves.
        assert_eq!(
            migrate("/opt/tools/claude-wrapper", ""),
            (
                Some(ProgramMigration::Moved),
                "/opt/tools/claude-wrapper".to_owned()
            )
        );
        // A path to a missing file is dropped: the CLI is found automatically instead.
        assert_eq!(
            migrate("/gone/claude", ""),
            (Some(ProgramMigration::Missing), String::new())
        );
        // A bare name other than claude is a command on PATH: kept.
        assert_eq!(
            migrate("claude-wrapper", ""),
            (Some(ProgramMigration::Moved), "claude-wrapper".to_owned())
        );
        // An own Claude Code path wins.
        assert_eq!(
            migrate("/opt/tools/claude-wrapper", "/usr/local/bin/claude"),
            (
                Some(ProgramMigration::AlreadySet),
                "/usr/local/bin/claude".to_owned()
            )
        );
    }

    /// Before the move, an unmigrated file starts Claude workers the same way; after it the old
    /// field is never written again.
    #[test]
    fn an_unmigrated_file_behaves_the_same_and_is_written_without_the_old_field() {
        let old: DispatchConfig =
            serde_json::from_str(r#"{"worker_program":"/opt/stub-agent"}"#).unwrap();
        assert_eq!(old.claude_program(None), "/opt/stub-agent");
        assert!(old.custom_claude_program());
        assert_eq!(old.configured_program(AgentKind::Codex), None);
        let default: DispatchConfig =
            serde_json::from_str(r#"{"worker_program":"claude"}"#).unwrap();
        assert!(!default.custom_claude_program());
        let written = serde_json::to_value(DispatchConfig::default()).unwrap();
        assert!(written.get("worker_program").is_none());
        assert!(written.get("agent_programs").is_none());
        let mut set = DispatchConfig::default();
        set.agent_programs.set(AgentKind::Gemini, "/opt/gemini");
        let written = serde_json::to_value(&set).unwrap();
        assert_eq!(written["agent_programs"]["gemini"], "/opt/gemini");
    }

    #[test]
    fn worktrees_stay_apart_from_the_users_copies() {
        let mut d = DispatchConfig::default();
        assert_eq!(d.clone_root, "~/gitoodo/repos");
        assert!(!d.worktrees_overlap());
        for (worktrees, clones, projects) in [
            ("~/Developer/repos", "~/Developer/repos/", vec![]),
            ("~/Developer/repos/wt", "~/Developer/repos", vec![]),
            ("~/Developer", "~/Developer/repos", vec![]),
            ("~/src/wt", "~/gitoodo/repos", vec!["~/src".to_owned()]),
            ("/x", "/", vec![]),
        ] {
            d.worktree_root = worktrees.into();
            d.clone_root = clones.into();
            d.projects_folders = projects;
            assert!(d.worktrees_overlap(), "{worktrees} vs {clones}");
            assert!(
                d.field_errors().iter().any(
                    |e| e.field == DispatchField::WorktreeRoot && e.problem == Problem::Overlap
                )
            );
        }
        d.worktree_root = "~/gitoodo/worktrees".into();
        d.clone_root = "~/gitoodo/repos".into();
        d.projects_folders = vec!["~/Developer".into(), "~/gitoodo/work".into()];
        assert!(!d.worktrees_overlap());
    }

    #[test]
    fn usage_threshold_defaults_to_90_and_must_be_a_percentage() {
        let mut config = Config::default();
        assert_eq!(config.dispatch.usage_threshold_percent, 90);
        for (value, ok) in [(0, false), (1, true), (100, true), (101, false)] {
            config.dispatch.usage_threshold_percent = value;
            assert_eq!(config.validate().is_ok(), ok, "{value}");
        }
    }
}

#[cfg(test)]
mod host_tests {
    use super::*;

    /// The case table the app's twin (`src/core/hostName.ts`) runs too.
    #[test]
    fn host_names_follow_the_shared_contract() {
        const CONTRACT: &str = include_str!("../../../../tests/host-names.contract.json");
        let table: serde_json::Value = serde_json::from_str(CONTRACT).unwrap();
        assert_eq!(table["maxLength"], HOST_NAME_MAX);
        assert_eq!(table["reserved"], RESERVED_HOST_NAME);
        let prefix = table["labelPrefix"].as_str().unwrap();
        let label_max = table["labelMaxLength"].as_u64().unwrap();
        assert!((prefix.len() + HOST_NAME_MAX) as u64 <= label_max);
        for name in table["valid"].as_array().unwrap() {
            let name = name.as_str().unwrap();
            assert_eq!(host_name_problem(name), None, "{name:?}");
            assert!(validate_host_name(name).is_ok(), "{name:?}");
            assert!((prefix.len() + name.len()) as u64 <= label_max, "{name:?}");
        }
        for case in table["invalid"].as_array().unwrap() {
            let name = case["name"].as_str().unwrap();
            let problem = host_name_problem(name).unwrap_or_else(|| panic!("{name:?} passed"));
            assert_eq!(problem.code(), case["problem"], "{name:?}");
            let chars: Vec<String> = problem.chars().iter().map(char::to_string).collect();
            let want: Vec<String> = serde_json::from_value(case["chars"].clone()).unwrap();
            assert_eq!(chars, want, "{name:?}");
            let message = validate_host_name(name).unwrap_err();
            assert!(message.contains(problem.code()), "{message}");
            assert!(message.contains(&format!("{name:?}")), "{message}");
        }
        for pair in table["normalize"].as_array().unwrap() {
            assert_eq!(normalize_host_name(pair[0].as_str().unwrap()), pair[1]);
        }
    }

    #[test]
    fn host_names_and_targets_table() {
        let names: [(&str, bool); 7] = [
            ("nas", true),
            ("build-2", true),
            ("local", false),
            ("", false),
            ("-x", false),
            ("Big", false),
            ("a b", false),
        ];
        for (name, ok) in names {
            assert_eq!(validate_host_name(name).is_ok(), ok, "name {name:?}");
        }
        let targets: [(&str, bool); 8] = [
            ("nas", true),
            ("me@nas.lan", true),
            ("-oProxyCommand=x", false),
            ("a b", false),
            ("", false),
            ("me:secret@nas", false),
            ("nas\n", false),
            ("me@nas:22", true),
        ];
        for (target, ok) in targets {
            assert_eq!(validate_ssh_target(target).is_ok(), ok, "target {target:?}");
        }
    }

    #[test]
    fn duplicate_hosts_are_rejected() {
        let mut config = Config::default();
        let host = |n: &str| HostConfig {
            name: n.into(),
            ssh: "nas".into(),
            ..HostConfig::default()
        };
        config.hosts = vec![host("a"), host("b")];
        assert!(config.validate().is_ok());
        config.hosts.push(host("a"));
        assert!(config.validate().is_err());
    }

    /// A test machine allows no agent at all: not by a list of switched-off agents (one
    /// supported later would slip through) but by its role. The match below stops the build
    /// when an agent is added without being listed in `AgentKind::ALL`, so the loop covers it.
    #[test]
    fn a_test_machine_allows_no_agent_and_the_role_defaults_to_worker() {
        use crate::agent::AgentKind;
        let listed = |agent: AgentKind| match agent {
            AgentKind::ClaudeCode
            | AgentKind::Gemini
            | AgentKind::Antigravity
            | AgentKind::Codex
            | AgentKind::OpenCode
            | AgentKind::Pi
            | AgentKind::Acp => AgentKind::ALL.contains(&agent),
        };
        let old: HostConfig = serde_json::from_str(r#"{"name":"lab","ssh":"lab"}"#).unwrap();
        assert_eq!(old.role, HostRole::Worker);
        let test: HostConfig =
            serde_json::from_str(r#"{"name":"lab","ssh":"lab","role":"test"}"#).unwrap();
        assert_eq!(test.role, HostRole::Test);
        assert!(test.agents_off.is_empty());
        for agent in AgentKind::ALL {
            assert!(listed(agent));
            assert!(old.allows(agent), "{agent:?}");
            assert!(!test.allows(agent), "{agent:?}");
            assert!(!test.transfers_login(agent), "{agent:?}");
        }
        assert_eq!(
            serde_json::to_string(&test).unwrap(),
            r#"{"name":"lab","ssh":"lab","role":"test"}"#
        );
        assert_eq!(
            serde_json::to_string(&old).unwrap(),
            r#"{"name":"lab","ssh":"lab"}"#
        );
        assert!(
            serde_json::from_str::<HostConfig>(r#"{"name":"lab","ssh":"lab","role":"ci"}"#)
                .is_err()
        );
        assert_eq!(HostRole::parse("test"), Ok(HostRole::Test));
        assert_eq!(
            HostRole::parse(HostRole::Worker.as_str()),
            Ok(HostRole::Worker)
        );
        assert!(HostRole::parse("agent").is_err());
    }

    /// #957, #958: the shell and the switched-off agents survive a save; defaults stay out.
    #[test]
    fn host_shell_and_agents_round_trip() {
        use crate::agent::AgentKind;
        let host = HostConfig {
            name: "pc".into(),
            ssh: "me@pc".into(),
            shell: RemoteShell::PowerShell,
            agents_off: vec![AgentKind::Gemini],
            ..HostConfig::default()
        };
        let text = serde_json::to_string(&host).unwrap();
        assert_eq!(
            text,
            r#"{"name":"pc","ssh":"me@pc","shell":"powershell","agents_off":["gemini"]}"#
        );
        let back: HostConfig = serde_json::from_str(&text).unwrap();
        assert_eq!(back, host);
        assert!(back.allows(AgentKind::ClaudeCode) && back.allows(AgentKind::Codex));
        assert!(!back.allows(AgentKind::Gemini));
        assert_eq!(back.link_with("/app".into()).shell, RemoteShell::PowerShell);
        let cmd: HostConfig =
            serde_json::from_str(r#"{"name":"pc","ssh":"pc","shell":"cmd"}"#).unwrap();
        assert_eq!(cmd.shell, RemoteShell::Cmd);
        assert!(
            serde_json::from_str::<HostConfig>(r#"{"name":"pc","ssh":"pc","shell":"fish"}"#)
                .is_err()
        );
    }

    #[test]
    fn stored_hosts_without_remote_fields_still_load() {
        let old: HostConfig = serde_json::from_str(r#"{"name":"nas","ssh":"me@nas"}"#).unwrap();
        assert_eq!((old.port, old.password), (None, false));
        assert_eq!(
            serde_json::to_string(&old).unwrap(),
            r#"{"name":"nas","ssh":"me@nas"}"#
        );
        let new = HostConfig {
            port: Some(2222),
            password: true,
            ..old
        };
        let back: HostConfig = serde_json::from_str(&serde_json::to_string(&new).unwrap()).unwrap();
        assert_eq!(back, new);
    }
}

#[cfg(test)]
mod host_link_tests {
    use super::*;
    use crate::remote_machine::SignIn;

    /// Contract: the stored port and the kept-password flag decide how a machine is reached.
    #[test]
    fn stored_port_and_sign_in_become_the_link() {
        let key = HostConfig {
            name: "box".into(),
            ssh: "me@box".into(),
            port: Some(2222),
            password: false,
            max_workers: None,
            ..HostConfig::default()
        };
        let link = key.link_with("/app".into());
        assert_eq!((link.target.as_str(), link.port), ("me@box", Some(2222)));
        assert_eq!(link.sign_in, SignIn::Key);
        let kept = HostConfig {
            password: true,
            port: None,
            ..key
        };
        let link = kept.link_with("/app".into());
        assert_eq!(link.port, None);
        assert_eq!(
            link.sign_in,
            SignIn::Password {
                helper: "/app".into(),
                account: crate::remote_machine::password_account("box"),
            }
        );
    }
}

#[cfg(test)]
mod map_label_tests {
    use super::*;

    #[test]
    fn legacy_names_are_read_as_their_role_unless_mapped() {
        let mut profile = Profile::default();
        assert_eq!(profile.canonical("status:bereit"), "ready");
        assert_eq!(profile.canonical("prio:1"), "priority:p1");
        assert_eq!(profile.canonical("an:mensch"), "needs-human");
        assert_eq!(profile.canonical("ready-for-human"), "needs-human");
        assert_eq!(profile.canonical("typ:bug"), "typ:bug");
        let present: Vec<String> = ["needs-human", "an:mensch", "typ:bug"]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        assert_eq!(
            profile.actual_names("needs-human", &present),
            ["needs-human", "an:mensch"]
        );
        // A configured name wins over the legacy table.
        profile.map_label("ready", Some("go")).unwrap();
        assert_eq!(profile.canonical("go"), "ready");
        assert_eq!(profile.canonical("status:bereit"), "ready");
    }

    #[test]
    fn mapping_replaces_earlier_names_and_refuses_unknown_roles() {
        let mut profile = Profile::default();
        profile.names.insert("status:bereit".into(), "old".into());
        profile.map_label("old", Some("go")).unwrap();
        assert_eq!(profile.name("ready"), "go");
        assert_eq!(profile.names.len(), 1);
        profile.map_label("go", None).unwrap();
        assert!(profile.names.is_empty());
        assert!(profile.map_label("wontfix", Some("x")).is_err());
        let mut config = Config::default();
        config.profile.map_label("ready", Some("blocked")).unwrap();
        assert!(config.validate().is_err(), "two roles share one label");
    }

    #[test]
    fn rule_writes_only_when_the_state_writes_and_the_rule_is_on() {
        // (state, switched on, writes)
        let table = [
            (RepoState::Off, true, false),
            (RepoState::Off, false, false),
            (RepoState::Observed, true, false),
            (RepoState::Observed, false, false),
            (RepoState::Paused, true, true),
            (RepoState::Paused, false, false),
            (RepoState::Active, true, true),
            (RepoState::Active, false, false),
        ];
        for rule in Rule::ALL {
            for (state, on, writes) in table {
                let mut config = Config::default();
                config.set_state("a", "o/r", state);
                config.set_rule("a", "o/r", rule, on);
                let entry = config.repos.iter().find(|r| r.full_name == "o/r");
                let repo = entry.cloned().unwrap_or(RepoConfig {
                    account_id: "a".into(),
                    full_name: "o/r".into(),
                    human: None,
                    releases: true,
                    state,
                    implicit_state: false,
                    weight: RepoWeight::Normal,
                    merge_method: None,
                    rules_off: BTreeSet::new(),
                    local_path: None,
                    score: None,
                    required_checks: Vec::new(),
                    backlog: Backlog::Ask,
                    adopted_at: None,
                    label_spec_link: false,
                    routes: Vec::new(),
                    worker_permissions: WorkerPermissions::Unattended,
                    worker_follow_ups: true,
                    triage: true,
                    triage_backlog: true,
                    triage_rules: String::new(),
                    context_optimization: true,
                    follow_up_approval: None,
                    worker_sub_agents: false,
                    worker_mcp_servers: Vec::new(),
                    worktree_files: Vec::new(),
                    checkout_files: Vec::new(),
                    forge_language: None,
                    version: None,
                    release_rules: None,
                    release_automations: None,
                    release_session_task: None,
                    release_focus: Default::default(),
                    release_focus_overflow: false,
                    release_focus_admitted: Vec::new(),
                    test_account: None,
                    integration_branch: None,
                    release_branch: None,
                    pr_review: crate::pr_review::Settings::default(),
                });
                assert_eq!(rule_writes(state, on), writes, "{rule:?} {state:?} {on}");
                assert_eq!(repo.rule_writes(rule), writes, "{rule:?} {state:?} {on}");
                for other in Rule::ALL.into_iter().filter(|r| *r != rule) {
                    assert_eq!(
                        repo.rule_writes(other),
                        state.writes(),
                        "{other:?} untouched"
                    );
                }
            }
        }
    }

    #[test]
    fn rule_switches_round_trip_and_default_on() {
        let json = r#"{"repos":[{"account_id":"a","full_name":"o/r"}]}"#;
        let mut config: Config = serde_json::from_str(json).unwrap();
        assert!(Rule::ALL.iter().all(|r| config.repos[0].rule_writes(*r)));
        config.set_rule("a", "o/r", Rule::MergeGate, false);
        config.set_rule("a", "x/y", Rule::Sweep, true);
        assert_eq!(config.repos.len(), 1, "switching on creates no entry");
        let back: Config = serde_json::from_str(&serde_json::to_string(&config).unwrap()).unwrap();
        assert_eq!(
            back.rules_off("a"),
            BTreeMap::from([("o/r".to_owned(), BTreeSet::from([Rule::MergeGate]))])
        );
        let mut on = back;
        on.set_rule("a", "o/r", Rule::MergeGate, true);
        assert!(!serde_json::to_string(&on).unwrap().contains("rules_off"));
    }
}

#[cfg(test)]
mod repo_options_tests {
    use super::*;

    #[test]
    fn forge_language_override_per_repo_round_trips() {
        use crate::forge_language::ForgeWriting;
        let mut config = Config {
            forge_writing: ForgeWriting {
                language: ForgeLanguage::En,
                app: Locale::De,
            },
            ..Config::default()
        };
        assert_eq!(config.forge_language("a", "o/r"), None);
        assert_eq!(
            config.forge_locale("a", "o/r", ""),
            Locale::En,
            "global choice"
        );
        config.set_forge_language("a", "o/r", None);
        assert!(config.repos.is_empty(), "the default creates no entry");
        config.set_forge_language("a", "o/r", Some(ForgeLanguage::App));
        assert_eq!(
            config.forge_locale("a", "o/r", ""),
            Locale::De,
            "override: app"
        );
        assert_eq!(config.forge_locale("a", "o/other", ""), Locale::En);
        config.set_forge_language("a", "o/r", Some(ForgeLanguage::Es));
        assert_eq!(
            config.repo_options("a", "o/r").forge_language,
            Some(ForgeLanguage::Es)
        );
        let text = serde_json::to_string(&config).unwrap();
        assert!(text.contains(r#""forge_language":"es""#), "{text}");
        assert!(
            !text.contains("forge_writing"),
            "the app setting is not copied: {text}"
        );
        let back: Config = serde_json::from_str(&text).unwrap();
        assert_eq!(back.forge_language("a", "o/r"), Some(ForgeLanguage::Es));
        config.set_forge_language("a", "o/r", None);
        let text = serde_json::to_string(&config).unwrap();
        assert!(
            !text.contains("forge_language"),
            "following the app is not written"
        );
        let old: Config =
            serde_json::from_str(r#"{"repos":[{"account_id":"a","full_name":"o/r"}]}"#).unwrap();
        assert_eq!(
            old.forge_language("a", "o/r"),
            None,
            "older files follow the app"
        );
    }

    #[test]
    fn checkout_files_are_stored_per_repository() {
        use crate::checkout_files::CheckoutFile;
        let mut config = Config::default();
        assert!(config.checkout_files("a", "o/r").is_empty());
        config.set_checkout_files("a", "o/r", &[]).unwrap();
        assert!(config.repos.is_empty(), "nothing stored creates no entry");
        let files = [CheckoutFile {
            source: "~/.config/app/checkout/".into(),
            target: ".".into(),
        }];
        config.set_checkout_files("a", "o/r", &files).unwrap();
        let stored = config.checkout_files("a", "o/r");
        assert_eq!(stored[0].source, "~/.config/app/checkout");
        assert_eq!(stored[0].target, "");
        assert_eq!(config.repo_options("a", "o/r").checkout_files, stored);
        let text = serde_json::to_string(&config).unwrap();
        assert!(text.contains(r#""checkout_files":[{"#), "{text}");
        let bad = [CheckoutFile {
            source: "relative.env".into(),
            target: String::new(),
        }];
        assert!(config.set_checkout_files("a", "o/r", &bad).is_err());
        assert_eq!(config.checkout_files("a", "o/r"), stored);
        config.set_checkout_files("a", "o/r", &[]).unwrap();
        let text = serde_json::to_string(&config).unwrap();
        assert!(!text.contains("checkout_files"), "{text}");
    }

    #[test]
    fn worktree_files_are_paths_in_the_repository() {
        let mut config = Config::default();
        assert!(config.worktree_files("a", "o/r").is_empty());
        config.set_worktree_files("a", "o/r", &[]).unwrap();
        assert!(config.repos.is_empty(), "nothing to store");
        let paths = [
            " ./.env ".to_owned(),
            "fixtures/".to_owned(),
            ".env".to_owned(),
            String::new(),
        ];
        config.set_worktree_files("a", "o/r", &paths).unwrap();
        assert_eq!(config.worktree_files("a", "o/r"), [".env", "fixtures"]);
        assert_eq!(
            config.repo_options("a", "o/r").worktree_files,
            [".env", "fixtures"]
        );
        let text = serde_json::to_string(&config).unwrap();
        assert!(
            text.contains(r#""worktree_files":[".env","fixtures"]"#),
            "{text}"
        );
        for bad in [
            "/etc/hosts",
            "../x",
            "~/.ssh/id",
            "data/*.csv",
            "a/.git/config",
        ] {
            assert!(
                config
                    .set_worktree_files("a", "o/r", &[bad.to_owned()])
                    .is_err(),
                "{bad}"
            );
        }
        assert_eq!(config.worktree_files("a", "o/r"), [".env", "fixtures"]);
        config.set_worktree_files("a", "o/r", &[]).unwrap();
        let text = serde_json::to_string(&config).unwrap();
        assert!(!text.contains("worktree_files"), "{text}");
    }

    #[test]
    fn worker_mcp_servers_default_none_and_round_trip() {
        let mut config = Config::default();
        assert!(config.worker_mcp_servers("a", "o/r").is_empty());
        assert!(
            config
                .repo_options("a", "o/r")
                .worker_mcp_servers
                .is_empty()
        );
        config.set_worker_mcp_servers("a", "o/r", &[]).unwrap();
        assert!(
            config.repos.is_empty(),
            "none on an unlisted repo stores nothing"
        );
        let names = vec![" docs ".to_owned(), "db".to_owned(), "docs".to_owned()];
        config.set_worker_mcp_servers("a", "o/r", &names).unwrap();
        assert_eq!(config.worker_mcp_servers("a", "o/r"), ["docs", "db"]);
        assert_eq!(
            config.repo_options("a", "o/r").worker_mcp_servers,
            ["docs", "db"]
        );
        assert!(config.worker_mcp_servers("a", "o/other").is_empty());
        let text = serde_json::to_string(&config).unwrap();
        assert!(
            text.contains(r#""worker_mcp_servers":["docs","db"]"#),
            "{text}"
        );
        let back: Config = serde_json::from_str(&text).unwrap();
        assert_eq!(back.worker_mcp_servers("a", "o/r"), ["docs", "db"]);
        assert!(
            config
                .set_worker_mcp_servers("a", "o/r", &["a b".to_owned()])
                .is_err()
        );
        assert_eq!(
            config.worker_mcp_servers("a", "o/r"),
            ["docs", "db"],
            "kept"
        );
        config.set_worker_mcp_servers("a", "o/r", &[]).unwrap();
        let text = serde_json::to_string(&config).unwrap();
        assert!(!text.contains("worker_mcp_servers"), "{text}");
    }

    #[test]
    fn worker_sub_agents_default_off_and_round_trip() {
        let mut config = Config::default();
        assert!(!config.worker_sub_agents("a", "o/r"));
        assert!(!config.repo_options("a", "o/r").worker_sub_agents);
        config.set_worker_sub_agents("a", "o/r", false);
        assert!(config.repos.is_empty(), "the default creates no entry");
        config.set_worker_sub_agents("a", "o/r", true);
        assert!(config.worker_sub_agents("a", "o/r"));
        assert!(config.repo_options("a", "o/r").worker_sub_agents);
        assert!(!config.worker_sub_agents("a", "o/other"));
        let text = serde_json::to_string(&config).unwrap();
        assert!(text.contains(r#""worker_sub_agents":true"#), "{text}");
        let back: Config = serde_json::from_str(&text).unwrap();
        assert!(back.worker_sub_agents("a", "o/r"));
        config.set_worker_sub_agents("a", "o/r", false);
        let text = serde_json::to_string(&config).unwrap();
        assert!(!text.contains("worker_sub_agents"), "off is not written");
        let old: Config =
            serde_json::from_str(r#"{"repos":[{"account_id":"a","full_name":"o/r"}]}"#).unwrap();
        assert!(!old.worker_sub_agents("a", "o/r"), "older files allow none");
    }

    #[test]
    fn triage_default_on_and_round_trip() {
        let mut config = Config::default();
        assert!(config.triage("a", "o/r"));
        assert!(config.repo_options("a", "o/r").triage);
        config.set_triage("a", "o/r", true);
        assert!(config.repos.is_empty(), "the default creates no entry");
        config.set_triage("a", "o/r", false);
        assert!(!config.triage("a", "o/r"));
        assert!(!config.repo_options("a", "o/r").triage);
        let text = serde_json::to_string(&config).unwrap();
        assert!(text.contains(r#""triage":false"#));
        config.set_triage("a", "o/r", true);
        let text = serde_json::to_string(&config).unwrap();
        assert!(!text.contains("triage"), "on is not written");
        let old: Config =
            serde_json::from_str(r#"{"repos":[{"account_id":"a","full_name":"o/r"}]}"#).unwrap();
        assert!(old.triage("a", "o/r"), "older files triage");
    }

    /// #1471: the older issues are on by default, switched per repository.
    #[test]
    fn triage_backlog_default_on_and_round_trip() {
        let mut config = Config::default();
        assert!(config.repo_options("a", "o/r").triage_backlog);
        config.set_triage_backlog("a", "o/r", true);
        assert!(config.repos.is_empty(), "the default creates no entry");
        config.set_triage_backlog("a", "o/r", false);
        assert!(!config.repo_options("a", "o/r").triage_backlog);
        assert!(config.repo_options("a", "o/r").triage, "new issues still");
        let text = serde_json::to_string(&config).unwrap();
        assert!(text.contains(r#""triage_backlog":false"#));
        config.set_triage_backlog("a", "o/r", true);
        let text = serde_json::to_string(&config).unwrap();
        assert!(!text.contains("triage_backlog"), "on is not written");
        let old: Config =
            serde_json::from_str(r#"{"repos":[{"account_id":"a","full_name":"o/r"}]}"#).unwrap();
        assert!(old.repos[0].triage_backlog, "older files work through them");
    }

    /// Own triage rules per repository: none by default, stored cleaned, refused over the limit,
    /// round-trip through the file and are not written when empty.
    #[test]
    fn triage_rules_round_trip_per_repo() {
        use crate::triage::rules::MAX_RULES_CHARS;
        let mut config = Config::default();
        assert_eq!(config.repo_options("a", "o/r").triage_rules, "");
        config.set_triage_rules("a", "o/r", "  \n").unwrap();
        assert!(config.repos.is_empty(), "empty rules create no entry");
        config
            .set_triage_rules("a", "o/r", "UI cosmetics p3\r\n")
            .unwrap();
        assert_eq!(
            config.repo_options("a", "o/r").triage_rules,
            "UI cosmetics p3"
        );
        assert_eq!(config.repo_options("a", "o/other").triage_rules, "");
        let too_long = "x".repeat(MAX_RULES_CHARS + 1);
        assert!(config.set_triage_rules("a", "o/r", &too_long).is_err());
        assert_eq!(
            config.repo_options("a", "o/r").triage_rules,
            "UI cosmetics p3",
            "a refused text changes nothing"
        );
        let text = serde_json::to_string(&config).unwrap();
        assert!(
            text.contains(r#""triage_rules":"UI cosmetics p3""#),
            "{text}"
        );
        let back: Config = serde_json::from_str(&text).unwrap();
        assert_eq!(
            back.repo_options("a", "o/r").triage_rules,
            "UI cosmetics p3"
        );
        config.set_triage_rules("a", "o/r", "").unwrap();
        let text = serde_json::to_string(&config).unwrap();
        assert!(!text.contains("triage_rules"), "empty is not written");
    }

    #[test]
    fn worker_follow_ups_default_on_and_round_trip() {
        let mut config = Config::default();
        assert!(config.worker_follow_ups("a", "o/r"));
        assert!(config.repo_options("a", "o/r").worker_follow_ups);
        assert_eq!(config.dispatch.max_follow_ups_per_run, 3);
        config.set_worker_follow_ups("a", "o/r", true);
        assert!(config.repos.is_empty(), "the default creates no entry");
        config.set_worker_follow_ups("a", "o/r", false);
        assert!(!config.worker_follow_ups("a", "o/r"));
        assert!(!config.repo_options("a", "o/r").worker_follow_ups);
        let text = serde_json::to_string(&config).unwrap();
        assert!(text.contains(r#""worker_follow_ups":false"#));
        let back: Config = serde_json::from_str(&text).unwrap();
        assert!(!back.worker_follow_ups("a", "o/r"));
        config.set_worker_follow_ups("a", "o/r", true);
        let text = serde_json::to_string(&config).unwrap();
        assert!(!text.contains("worker_follow_ups"), "on is not written");
        let old: Config =
            serde_json::from_str(r#"{"repos":[{"account_id":"a","full_name":"o/r"}]}"#).unwrap();
        assert!(old.worker_follow_ups("a", "o/r"), "older files allow them");
        config.dispatch.max_follow_ups_per_run = 21;
        assert!(
            config
                .field_errors()
                .iter()
                .any(|e| e.field == DispatchField::MaxFollowUpsPerRun)
        );
    }

    #[test]
    fn options_round_trip_and_defaults_create_no_entry() {
        let mut config = Config::default();
        assert_eq!(config.repo_options("a", "o/r"), RepoOptions::default());
        assert_eq!(
            config.worker_permissions("a", "o/r"),
            WorkerPermissions::Unattended
        );
        config.set_worker_permissions("a", "o/r", WorkerPermissions::Guarded);
        config.set_worker_permissions("a", "other/new", WorkerPermissions::Guarded);
        config.set_worker_permissions("a", "other/none", WorkerPermissions::Unattended);
        assert_eq!(
            config.repo_options("a", "o/r").worker_permissions,
            WorkerPermissions::Guarded
        );
        assert_eq!(
            config.worker_permissions("a", "other/new"),
            WorkerPermissions::Guarded
        );
        assert!(config.repo("a", "other/none").is_none());
        let text = serde_json::to_string(&config).unwrap();
        assert!(text.contains(r#""worker_permissions":"guarded""#));
        config.set_worker_permissions("a", "o/r", WorkerPermissions::Unattended);
        config.repos.clear();
        config
            .set_repo_options("a", "o/r", Some("  "), true, false)
            .unwrap();
        assert!(config.repos.is_empty());
        config
            .set_repo_options("a", "o/r", Some(" @alice "), false, false)
            .unwrap();
        assert_eq!(
            config.repo_options("a", "o/r"),
            RepoOptions {
                human: Some("alice".into()),
                releases: false,
                label_spec_link: false,
                routes: Vec::new(),
                worker_permissions: WorkerPermissions::Unattended,
                worker_follow_ups: true,
                triage: true,
                triage_backlog: true,
                triage_rules: String::new(),
                context_optimization: true,
                follow_up_approval: false,
                worker_sub_agents: false,
                worker_mcp_servers: Vec::new(),
                worktree_files: Vec::new(),
                checkout_files: Vec::new(),
                forge_language: None,
                weight: RepoWeight::Normal,
                merge_method: None,
            }
        );
        assert!(config.validate().is_ok());
        config.set_state("a", "o/r", RepoState::Active);
        config
            .set_repo_options("a", "o/r", None, true, false)
            .unwrap();
        assert_eq!(config.repos[0].state, RepoState::Active);
        assert_eq!(config.repo_options("a", "o/r"), RepoOptions::default());
    }

    #[test]
    fn repo_weight_round_trip_preserves_legacy_options() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        std::fs::write(
            &path,
            r#"{"repos":[{"account_id":"a","full_name":"o/r","human":"alice","releases":false}]}"#,
        )
        .unwrap();
        let mut config = Config::load(dir.path()).unwrap();
        let legacy = config.repo_options("a", "o/r");
        assert_eq!(legacy.weight, RepoWeight::Normal);
        for (weight, wire) in [
            (RepoWeight::High, Some("high")),
            (RepoWeight::Low, Some("low")),
            (RepoWeight::Normal, None),
        ] {
            config.set_repo_weight("a", "o/r", weight);
            config.save(dir.path()).unwrap();
            config = Config::load(dir.path()).unwrap();
            let stored: serde_json::Value =
                serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
            assert_eq!(
                stored["repos"][0].get("weight"),
                wire.map(serde_json::Value::from).as_ref()
            );
            assert_eq!(
                config.repo_options("a", "o/r"),
                RepoOptions {
                    weight,
                    ..legacy.clone()
                }
            );
        }
    }

    #[test]
    fn repo_weight_preserves_unlisted_approvals() {
        let mut config = Config::default();
        config.set_repo_weight("a", "o/r", RepoWeight::High);
        let dir = tempfile::tempdir().unwrap();
        config.save(dir.path()).unwrap();
        config = Config::load(dir.path()).unwrap();
        assert!(config.ungated("a").is_empty());
        assert_eq!(
            config.weights("a"),
            BTreeMap::from([("o/r".into(), RepoWeight::High)])
        );
        config.set_repo_weight("a", "o/r", RepoWeight::Normal);
        assert!(config.repos.is_empty());
        assert!(config.weights("a").is_empty());
        config.set_repo_weight("a", "o/r", RepoWeight::Low);
        config.set_state("a", "o/r", RepoState::Paused);
        assert_eq!(config.ungated("a"), ["o/r"]);
        assert_eq!(
            config.weights("a"),
            BTreeMap::from([("o/r".into(), RepoWeight::Low)])
        );
    }

    #[test]
    fn repo_options_carry_the_own_merge_style() {
        let mut config = Config::default();
        config.repos.clear();
        assert_eq!(config.repo_options("a", "o/r").merge_method, None);
        config.set_merge_method("a", "o/r", Some(crate::model::MergeMethod::Rebase));
        assert_eq!(
            config.repo_options("a", "o/r").merge_method,
            Some(crate::model::MergeMethod::Rebase)
        );
        // Back to the default: the entry stays, the style follows the dispatcher again.
        config.set_merge_method("a", "o/r", None);
        assert_eq!(config.repo_options("a", "o/r").merge_method, None);
        assert!(!config.merge_style_for("a", "o/r").1);
    }

    fn route(label: &str, to: &str) -> Route {
        Route {
            label: label.into(),
            to: to.into(),
        }
    }

    #[test]
    fn routes_are_cleaned_validated_and_stored() {
        let mut config = Config::default();
        config
            .set_repo_routes("a", "o/r", &[route(" ", "")])
            .unwrap();
        assert!(config.repos.is_empty(), "blank rows create no entry");
        config
            .set_repo_routes(
                "a",
                "o/r",
                &[
                    route(" area:design ", " @maik "),
                    route("", ""),
                    route("AREA:DESIGN", "other"),
                    route("area:docs", "silvio"),
                ],
            )
            .unwrap();
        assert_eq!(
            config.repo_options("a", "o/r").routes,
            [route("area:design", "maik"), route("area:docs", "silvio")]
        );
        assert!(config.validate().is_ok());
        let json = serde_json::to_string(&config).unwrap();
        assert!(json.contains(r#""routes":[{"label":"area:design","to":"maik"}"#));

        let refused = |routes: &[Route]| Config::default().set_repo_routes("a", "o/r", routes);
        let problem = refused(&[route("ok", "x"), route("area", "")]).unwrap_err();
        assert_eq!((problem.index, problem.field), (1, RouteField::To));
        assert_eq!(problem.problem, Problem::Empty);
        let problem = refused(&[route("", "maik")]).unwrap_err();
        assert_eq!(problem.field, RouteField::Label);
        let problem = refused(&[route("a", "two words")]).unwrap_err();
        assert!(matches!(problem.problem, Problem::Login { .. }));
        let many: Vec<Route> = (0..=MAX_ROUTES)
            .map(|i| route(&i.to_string(), "x"))
            .collect();
        assert!(refused(&many).is_err());

        config.repos[0].routes.push(route("bad", "a b"));
        assert!(config.validate().is_err());
    }

    #[test]
    fn a_question_goes_to_the_first_matching_route_else_the_human() {
        let mut config = Config::default();
        assert_eq!(route_for(config.repo("a", "o/r"), &[]), None);
        config
            .set_repo_routes(
                "a",
                "o/r",
                &[route("area:design", "maik"), route("area:docs", "eva")],
            )
            .unwrap();
        let repo = config.repo("a", "o/r");
        let labels = |l: &[&str]| l.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert_eq!(
            route_for(repo, &labels(&["bug", "Area:Docs", "area:design"])).as_deref(),
            Some("maik")
        );
        assert_eq!(route_for(repo, &labels(&["bug"])), None);
        config
            .set_repo_options("a", "o/r", Some("silvio"), true, false)
            .unwrap();
        let repo = config.repo("a", "o/r");
        assert_eq!(
            route_for(repo, &labels(&["bug"])).as_deref(),
            Some("silvio")
        );
        assert_eq!(
            route_for(repo, &labels(&["area:docs"])).as_deref(),
            Some("eva")
        );
        // Saving the human keeps the rules.
        assert_eq!(config.repo_options("a", "o/r").routes.len(), 2);
    }

    #[test]
    fn the_label_spec_link_is_off_by_default_and_kept_per_repo() {
        let mut config = Config::default();
        assert!(!config.repo_options("a", "o/r").label_spec_link);
        let old: RepoConfig =
            serde_json::from_str(r#"{"account_id":"a","full_name":"o/r"}"#).unwrap();
        assert!(
            !old.label_spec_link,
            "configs without the field keep it off"
        );
        config
            .set_repo_options("a", "o/r", None, true, true)
            .unwrap();
        assert!(config.repo_options("a", "o/r").label_spec_link);
        assert!(!config.repo_options("a", "x/y").label_spec_link);
        let json = serde_json::to_string(&config).unwrap();
        assert!(json.contains("\"label_spec_link\":true"), "{json}");
        config
            .set_repo_options("a", "o/r", None, true, false)
            .unwrap();
        assert!(
            !serde_json::to_string(&config)
                .unwrap()
                .contains("label_spec_link")
        );
    }

    #[test]
    fn only_listed_repos_without_dispatching_are_ungated() {
        let mut config = Config::default();
        config.set_state("a", "o/active", RepoState::Active);
        config.set_state("a", "o/paused", RepoState::Paused);
        config.set_state("a", "o/observed", RepoState::Active);
        config.set_state("a", "o/observed", RepoState::Observed);
        config.set_state("b", "o/other", RepoState::Paused);
        assert_eq!(config.ungated("a"), ["o/paused", "o/observed"]);
        assert!(config.ungated("c").is_empty());
        assert_eq!(config.autopilot("a"), ["o/active"]);
        assert!(config.autopilot("b").is_empty());
    }

    #[test]
    fn the_resolver_follows_the_autopilot_and_both_switches() {
        let mut config = Config::default();
        assert!(config.dispatch.resolver, "on by default");
        // Only where the Autopilot is on: never unlisted, observed, paused or hidden.
        assert!(!config.resolver_on("a", "o/r"));
        config.set_state("a", "o/r", RepoState::Paused);
        assert!(!config.resolver_on("a", "o/r"));
        config.set_state("a", "o/r", RepoState::Active);
        assert!(config.resolver_on("a", "o/r"));
        config.set_rule("a", "o/r", Rule::Resolver, false);
        assert!(!config.resolver_on("a", "o/r"));
        config.set_rule("a", "o/r", Rule::Resolver, true);
        config.dispatch.resolver = false;
        assert!(!config.resolver_on("a", "o/r"));
        // The default is not written; an older file without the field reads as on.
        let json = serde_json::to_value(DispatchConfig::default()).unwrap();
        assert!(json.get("resolver").is_none(), "{json}");
        let read: DispatchConfig = serde_json::from_str("{}").unwrap();
        assert!(read.resolver);
        let off: DispatchConfig = serde_json::from_str("{\"resolver\": false}").unwrap();
        assert!(!off.resolver);
    }

    #[test]
    fn replacing_a_rebased_branch_is_on_by_default_and_not_written() {
        assert!(DispatchConfig::default().replace_rebased, "on by default");
        let json = serde_json::to_value(DispatchConfig::default()).unwrap();
        assert!(json.get("replace_rebased").is_none(), "{json}");
        let read: DispatchConfig = serde_json::from_str("{}").unwrap();
        assert!(read.replace_rebased);
        let off: DispatchConfig = serde_json::from_str("{\"replace_rebased\": false}").unwrap();
        assert!(!off.replace_rebased);
    }

    #[test]
    fn the_foreign_intake_is_on_by_default_and_switchable_per_repo() {
        let mut config = Config::default();
        assert!(config.rule_on("a", "o/r", Rule::ForeignIntake));
        config.set_rule("a", "o/r", Rule::ForeignIntake, false);
        assert!(!config.rule_on("a", "o/r", Rule::ForeignIntake));
        assert!(config.rule_on("a", "x/y", Rule::ForeignIntake));
        let json = serde_json::to_string(&config).unwrap();
        assert!(json.contains("foreign_intake"), "{json}");
        assert!(
            !config.rule_on("a", "o/r", Rule::FollowUpApproval),
            "follow-ups go into the queue by default"
        );
    }

    /// Worker follow-ups go into the queue without approval by default; approval is the repo's
    /// opt-in, with a default for all repos, and an earlier "off" of the former rule stays off.
    #[test]
    fn follow_up_approval_is_off_by_default_and_an_opt_in_per_repo() {
        let mut config = Config::default();
        assert!(!config.follow_up_approval("a", "o/r"));
        assert!(!config.repo_options("a", "o/r").follow_up_approval);
        config.set_follow_up_approval("a", "o/r", false);
        assert!(config.repos.is_empty(), "the default creates no entry");
        config.set_follow_up_approval("a", "o/r", true);
        assert!(config.follow_up_approval("a", "o/r"));
        assert!(config.repo_options("a", "o/r").follow_up_approval);
        assert!(!config.follow_up_approval("a", "x/y"));
        let text = serde_json::to_string(&config).unwrap();
        assert!(text.contains(r#""follow_up_approval":true"#), "{text}");
        let back: Config = serde_json::from_str(&text).unwrap();
        assert!(back.follow_up_approval("a", "o/r"));
        // The default for all repos: repos without a choice follow it, the others keep theirs.
        config.set_follow_up_approval("a", "o/r", false);
        config.dispatch.follow_up_approval = true;
        assert!(config.follow_up_approval("a", "x/y"));
        assert!(config.repo_options("a", "x/y").follow_up_approval);
        assert!(!config.follow_up_approval("a", "o/r"), "own choice wins");
        // Older files: a repo without a choice follows the new default (off); one that switched
        // the former rule off stays off even when the default is on.
        let old: Config = serde_json::from_str(
            r#"{"repos":[{"account_id":"a","full_name":"o/r"},
                {"account_id":"a","full_name":"o/off","rules_off":["follow_up_approval"]}],
                "dispatch":{"follow_up_approval":true}}"#,
        )
        .unwrap();
        assert!(old.follow_up_approval("a", "o/r"));
        assert!(!old.follow_up_approval("a", "o/off"));
        let old: Config =
            serde_json::from_str(r#"{"repos":[{"account_id":"a","full_name":"o/r"}]}"#).unwrap();
        assert!(
            !old.follow_up_approval("a", "o/r"),
            "flipped to the new default"
        );
        // The rule API sets the repo's choice.
        let mut config = old;
        config.set_rule("a", "o/r", Rule::FollowUpApproval, true);
        assert!(config.rule_on("a", "o/r", Rule::FollowUpApproval));
        assert_eq!(config.repos[0].follow_up_approval, Some(true));
    }

    #[test]
    fn turning_a_repo_on_leaves_its_backlog_alone_unless_the_preview_chose_otherwise() {
        let now = time::OffsetDateTime::UNIX_EPOCH + time::Duration::days(100);
        let mut config = Config::default();
        config.set_state_at("a", "o/new", RepoState::Active, now);
        assert_eq!(config.repos[0].backlog, Backlog::New);
        assert_eq!(config.repos[0].adopted_at, Some(now));
        assert!(config.repos[0].in_backlog(now - time::Duration::seconds(1)));
        assert!(!config.repos[0].in_backlog(now));
        // Pausing and resuming later does not move the line.
        config.set_state_at(
            "a",
            "o/new",
            RepoState::Paused,
            now + time::Duration::days(1),
        );
        config.set_state_at(
            "a",
            "o/new",
            RepoState::Active,
            now + time::Duration::days(2),
        );
        assert_eq!(config.repos[0].adopted_at, Some(now));
        // The preview's choice is recorded with a fresh line.
        config.adopt_at("a", "o/ask", RepoState::Active, Backlog::Ask, now);
        let ask = config
            .repos
            .iter()
            .find(|r| r.full_name == "o/ask")
            .unwrap();
        assert_eq!((ask.backlog, ask.adopted_at), (Backlog::Ask, Some(now)));
        // A legacy rule without the fields keeps classifying everything.
        let legacy: RepoConfig =
            serde_json::from_str(r#"{"account_id":"a","full_name":"o/old"}"#).unwrap();
        assert_eq!(legacy.backlog, Backlog::Ask);
        assert!(!legacy.in_backlog(time::OffsetDateTime::UNIX_EPOCH));
        let text = serde_json::to_string(&config.repos[0]).unwrap();
        assert!(text.contains(r#""backlog":"new""#), "{text}");
        let back: RepoConfig = serde_json::from_str(&text).unwrap();
        assert_eq!(back.adopted_at, Some(now));
    }

    #[test]
    fn switching_on_a_paused_repo_without_a_line_draws_it_now_and_keeps_its_backlog() {
        let now = time::OffsetDateTime::UNIX_EPOCH + time::Duration::days(100);
        let mut config = Config::default();
        let mut legacy: RepoConfig =
            serde_json::from_str(r#"{"account_id":"a","full_name":"o/old"}"#).unwrap();
        legacy.state = RepoState::Paused;
        config.repos.push(legacy);
        config.set_state_at("a", "o/old", RepoState::Active, now);
        assert_eq!(config.repos[0].state, RepoState::Active);
        assert_eq!(config.repos[0].adopted_at, Some(now));
        assert_eq!(config.repos[0].backlog, Backlog::Ask);
        // Pausing never draws or moves it.
        config.set_state_at(
            "a",
            "o/old",
            RepoState::Paused,
            now + time::Duration::days(1),
        );
        assert_eq!(config.repos[0].adopted_at, Some(now));
        config.repos[0].adopted_at = None;
        config.set_state_at(
            "a",
            "o/old",
            RepoState::Paused,
            now + time::Duration::days(2),
        );
        assert_eq!(config.repos[0].adopted_at, None);
    }

    #[test]
    fn invalid_login_is_refused_and_changes_nothing() {
        let mut config = Config::default();
        assert!(
            config
                .set_repo_options("a", "o/r", Some("al ice"), false, false)
                .is_err()
        );
        assert!(
            config
                .set_repo_options("a", "o/r", Some("-x"), true, false)
                .is_err()
        );
        assert!(config.repos.is_empty());
    }
}

#[cfg(test)]
mod repo_policy_tests {
    use super::*;

    #[test]
    fn score_falls_back_to_global_and_override_wins() {
        let mut config = Config::default();
        config.score.p0 = 7;
        assert_eq!(config.score_for("a", "o/r").p0, 7);
        config.set_repo_score("a", "o/r", None);
        assert!(config.repos.is_empty());
        let own = ScoreWeights {
            p0: 5000,
            ..ScoreWeights::default()
        };
        config.set_repo_score("a", "o/r", Some(own));
        assert_eq!(config.score_for("a", "o/r").p0, 5000);
        assert_eq!(config.score_for("a", "o/other").p0, 7);
        assert_eq!(config.repo_policy("a", "o/r").global_score.p0, 7);
        assert!(config.validate().is_ok());
        config.set_repo_score("a", "o/r", None);
        assert_eq!(config.score_for("a", "o/r").p0, 7);
        assert!(config.repo_policy("a", "o/r").score.is_none());
    }

    #[test]
    fn branch_settings_are_stored_per_repo_and_go_back_to_automatic() {
        let mut config = Config::default();
        config.set_branch_settings("a", "o/r", None, Some("  "));
        assert!(config.repos.is_empty(), "automatic creates no entry");
        config.set_branch_settings("a", "o/r", Some(" develop "), Some("release"));
        assert_eq!(
            config.branch_settings_for("a", "o/r"),
            (Some("develop".into()), Some("release".into()))
        );
        config.set_branch_settings("a", "o/r", None, Some("release"));
        assert_eq!(
            config.branch_settings_for("a", "o/r"),
            (None, Some("release".into()))
        );
        config.set_branch_settings("a", "o/r", Some(""), None);
        assert_eq!(config.branch_settings_for("a", "o/r"), (None, None));
        assert_eq!(config.branch_settings_for("a", "o/other"), (None, None));
    }

    #[test]
    fn pr_review_settings_are_stored_per_repo() {
        use crate::pr_review::{Level, Mode, Settings};
        let mut config = Config::default();
        config.set_pr_review("a", "o/r", Settings::default());
        assert!(config.repos.is_empty(), "the defaults create no entry");
        assert_eq!(config.pr_review_for("a", "o/r").mode, Mode::Report);
        config.set_pr_review(
            "a",
            "o/r",
            Settings {
                mode: Mode::Require,
                level: Level::Thorough,
                agent: Some(crate::agent::AgentKind::Codex),
                model: Some("  ".into()),
            },
        );
        let stored = config.pr_review_for("a", "o/r");
        assert_eq!(
            (stored.mode, stored.level, stored.model),
            (Mode::Require, Level::Thorough, None)
        );
        let text = serde_json::to_string(&config.repos[0]).unwrap();
        assert!(
            text.contains(r#""pr_review":{"mode":"require","level":"thorough","agent":"codex"}"#),
            "{text}"
        );
        assert_eq!(config.pr_review_for("a", "o/x"), Settings::default());
    }

    #[test]
    fn required_checks_are_cleaned_and_empty_creates_no_entry() {
        let mut config = Config::default();
        config.set_required_checks("a", "o/r", &["  ".to_owned()]);
        assert!(config.repos.is_empty());
        config.set_required_checks(
            "a",
            "o/r",
            &[" ci ".to_owned(), "ci".to_owned(), "lint".to_owned()],
        );
        assert_eq!(config.required_checks_for("a", "o/r"), ["ci", "lint"]);
        assert!(config.required_checks_for("a", "o/x").is_empty());
        config.set_required_checks("a", "o/r", &[]);
        assert!(config.required_checks_for("a", "o/r").is_empty());
    }
}

#[cfg(test)]
mod problem_tests {
    use super::*;

    /// M9: a broken file names itself and the position, never its content.
    #[test]
    fn a_broken_file_reports_path_and_position_without_its_content() {
        let dir = tempfile::tempdir().unwrap();
        let secret = concat!("ghp", "_abcdefghijklmnopqrstuvwxyz0123456789");
        std::fs::write(
            dir.path().join(FILE_NAME),
            format!("{{\n  \"lease_seconds\": \"{secret}\"\n}}"),
        )
        .unwrap();
        let problem = Config::load_checked(dir.path()).unwrap_err();
        assert_eq!(problem.kind, ProblemKind::Value);
        assert_eq!(problem.line, Some(2));
        assert!(problem.column.is_some());
        let text = problem.to_string();
        assert!(
            text.contains(FILE_NAME) && text.contains("line 2"),
            "{text}"
        );
        assert!(!text.contains(secret), "{text}");
        assert_eq!(Config::load(dir.path()).unwrap_err(), text);

        std::fs::write(dir.path().join(FILE_NAME), "{\n  \"repos\": [\n").unwrap();
        let problem = Config::load_checked(dir.path()).unwrap_err();
        assert_eq!(problem.kind, ProblemKind::Truncated);

        std::fs::write(dir.path().join(FILE_NAME), "{\"lease_seconds\": 1}").unwrap();
        let problem = Config::load_checked(dir.path()).unwrap_err();
        assert!(matches!(problem.kind, ProblemKind::Invalid(_)));
        assert!(problem.to_string().contains("lease_seconds"));
    }
}

#[cfg(test)]
mod desktop_use_tests {
    use super::*;

    /// Contract (#995): every machine defaults to "when idle for 2 min", which is not written; a
    /// changed setting round-trips per machine.
    #[test]
    fn default_is_unwritten_and_settings_round_trip_per_machine() {
        let mut config = Config::default();
        config.hosts.push(HostConfig {
            name: "lab".into(),
            ssh: "lab".into(),
            ..HostConfig::default()
        });
        let text = serde_json::to_string(&config).unwrap();
        assert!(!text.contains("desktop"), "{text}");
        assert_eq!(config.local_host.desktop.guard(), Some(120));
        config.hosts[0].desktop = DesktopUse::Always;
        config.local_host.desktop = DesktopUse::Off;
        let text = serde_json::to_string(&config).unwrap();
        assert!(text.contains(r#""desktop":{"mode":"always"}"#), "{text}");
        let back: Config = serde_json::from_str(&text).unwrap();
        assert_eq!(back.hosts[0].desktop.guard(), Some(0));
        assert_eq!(back.local_host.desktop.guard(), None);
        let idle: DesktopUse =
            serde_json::from_str(r#"{"mode":"when_idle","idle_seconds":300}"#).unwrap();
        assert_eq!(idle.guard(), Some(300));
        assert!(serde_json::from_str::<DesktopUse>(r#"{"mode":"sometimes"}"#).is_err());
    }

    #[test]
    fn score_weights_refuse_values_outside_their_range() {
        assert_eq!(ScoreWeights::default().validate(), Ok(()));
        let negative = ScoreWeights {
            p2: -9_999_999,
            ..ScoreWeights::default()
        };
        assert_eq!(negative.validate(), Err("p2 must be 0-10000".to_owned()));
        let fast = ScoreWeights {
            age_per_hour: 1_001,
            ..ScoreWeights::default()
        };
        assert_eq!(
            fast.validate(),
            Err("age_per_hour must be 0-1000".to_owned())
        );
        let edge = ScoreWeights {
            p0: 10_000,
            boost: 0,
            age_per_hour: 1_000,
            ..ScoreWeights::default()
        };
        assert_eq!(edge.validate(), Ok(()));
        // The due-date curve (#1850): a window of at least a day, a percent.
        for (days, percent, want) in [
            (0, 25, Err("release_due_days must be 1-365")),
            (366, 25, Err("release_due_days must be 1-365")),
            (14, -1, Err("release_far_percent must be 0-100")),
            (14, 101, Err("release_far_percent must be 0-100")),
            (1, 0, Ok(())),
            (365, 100, Ok(())),
        ] {
            let weights = ScoreWeights {
                release_due_days: days,
                release_far_percent: percent,
                ..ScoreWeights::default()
            };
            assert_eq!(
                weights.validate(),
                want.map_err(str::to_owned),
                "{days} days, {percent} %"
            );
        }
    }

    /// The release bonus by due distance (#1850), default weights: 200 in full, 50 far away.
    #[test]
    fn the_release_bonus_grows_as_the_due_date_nears() {
        let w = ScoreWeights::default();
        for (name, due, want) in [
            ("no due date keeps the full bonus", None, 200),
            ("30 days away", Some(30), 50),
            ("exactly the window", Some(14), 50),
            ("13 days", Some(13), 61),
            ("7 days", Some(7), 130),
            ("2 days", Some(2), 188),
            ("tomorrow", Some(1), 200),
            ("today", Some(0), 200),
            ("overdue", Some(-3), 200),
        ] {
            assert_eq!(w.release_bonus_at(due), want, "{name}");
        }
        // Never lower for a nearer date.
        let bonuses: Vec<i64> = (-2..40)
            .rev()
            .map(|d| w.release_bonus_at(Some(d)))
            .collect();
        assert!(bonuses.windows(2).all(|p| p[0] <= p[1]), "{bonuses:?}");
        // A window of one day: anything further than a day is far.
        let short = ScoreWeights {
            release_due_days: 1,
            release_far_percent: 0,
            ..ScoreWeights::default()
        };
        assert_eq!(short.release_bonus_at(Some(1)), 200);
        assert_eq!(short.release_bonus_at(Some(2)), 0);
        // A window of two days: no step in between.
        let two = ScoreWeights {
            release_due_days: 2,
            ..ScoreWeights::default()
        };
        assert_eq!(two.release_bonus_at(Some(2)), 50);
    }

    #[test]
    fn validate_rejects_odd_thresholds() {
        let idle = |idle_seconds| DesktopUse::WhenIdle { idle_seconds }.validate().is_ok();
        assert!(idle(30) && idle(3600));
        assert!(!idle(10) && !idle(7200));
        let mut config = Config::default();
        config.local_host.desktop = DesktopUse::WhenIdle { idle_seconds: 5 };
        assert!(config.validate().unwrap_err().contains("idle seconds"));
    }

    /// Migration (#995): the former single test desktop moves to its machine and is never
    /// written again; a target that is no longer a machine is dropped.
    #[test]
    fn the_former_test_desktop_moves_to_its_machine() {
        let dir = tempfile::tempdir().unwrap();
        let write = |text: &str| std::fs::write(dir.path().join(FILE_NAME), text).unwrap();
        write(
            r#"{"hosts":[{"name":"lab","ssh":"lab"}],
               "test_desktop":{"target":"lab","while_in_use":true}}"#,
        );
        let config = Config::load(dir.path()).unwrap();
        assert_eq!(config.hosts[0].desktop, DesktopUse::Always);
        assert!(config.local_host.desktop.is_default());
        assert!(config.legacy_test_desktop.is_none());
        assert!(
            !serde_json::to_string(&config)
                .unwrap()
                .contains("test_desktop")
        );
        write(r#"{"test_desktop":{"idle_seconds":600}}"#);
        let config = Config::load(dir.path()).unwrap();
        assert_eq!(
            config.local_host.desktop,
            DesktopUse::WhenIdle { idle_seconds: 600 }
        );
        write(r#"{"test_desktop":{"target":"gone","while_in_use":true}}"#);
        assert!(
            Config::load(dir.path())
                .unwrap()
                .local_host
                .desktop
                .is_default()
        );
        // Unknown fields in the old block still fail as before.
        write(r#"{"test_desktop":{"machine":"lab"}}"#);
        assert!(Config::load(dir.path()).is_err());
        // The one-time file migration writes the moved setting.
        write(r#"{"local_host":{"name":"desk"},"test_desktop":{"idle_seconds":300}}"#);
        assert!(Config::migrate_file(dir.path()).unwrap());
        let text = std::fs::read_to_string(dir.path().join(FILE_NAME)).unwrap();
        assert!(!text.contains("test_desktop"), "{text}");
        assert!(text.contains(r#""idle_seconds": 300"#), "{text}");
    }
}

#[cfg(test)]
mod platform_tests {
    use super::*;

    #[test]
    fn a_machine_keeps_the_system_its_checks_report() {
        let mut host = HostConfig::default();
        assert!(host.note_platform("darwin"));
        assert_eq!(host.platform.as_deref(), Some("macos"));
        assert!(!host.note_platform("macos"), "same system, nothing to save");
        assert!(
            !host.note_platform(""),
            "an empty answer keeps what is known"
        );
        assert!(
            !host.note_platform("plan9"),
            "an unknown system keeps what is known"
        );
        assert!(host.note_platform("Windows x86_64"));
        assert_eq!(host.platform.as_deref(), Some("windows"));
        assert!(!host.note_platform("windows"));
        let mut linux = HostConfig::default();
        assert!(linux.note_platform("Linux aarch64"));
        assert_eq!(linux.platform.as_deref(), Some("linux"));
        let saved = serde_json::to_string(&host).unwrap();
        assert!(saved.contains("\"platform\":\"windows\""));
        let read: HostConfig = serde_json::from_str(&saved).unwrap();
        assert_eq!(read.platform.as_deref(), Some("windows"));
        let old: HostConfig = serde_json::from_str(r#"{"name":"a","ssh":"a"}"#).unwrap();
        assert_eq!(old.platform, None);
        assert!(!serde_json::to_string(&old).unwrap().contains("platform"));
    }
}
