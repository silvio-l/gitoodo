//! A remote machine as self-hosted CI runner of a repository or its owner, only on the user's
//! explicit choice per machine (meant for test machines).
//!
//! The flow is [`plan`] → [`install`] → [`status`] → [`remove`]:
//!
//! - [`plan`] changes nothing. It looks at the machine over ssh (system, account, systemd user
//!   session) and reads the published checksum of the forge's official runner, and returns the
//!   full preview: program, version, download and checksum address, install folder, service,
//!   account, scope, labels, the warning that jobs run code on the machine, and how to remove it.
//! - [`install`] takes the checksum the user saw as confirmation and refuses when the plan has
//!   changed since. The machine downloads the program from the official address, checks its
//!   SHA-256, registers it (the registration token travels only on the ssh session's standard
//!   input, see [`script`]) and starts it as a service of the user. Running it again repairs or
//!   updates the installation and keeps the registration.
//! - [`remove`] stops the service, deletes the files on the machine and then unregisters the
//!   runner at the forge.
//!
//! The machine keeps the runner's own credentials (the runner's files); Gitoodo keeps only
//! [`CiRunnerConfig`] in the machine's entry, never a token.

pub mod release;
pub mod script;

use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::forge::ForgeError;
use crate::forge::runner_api::{GitlabRunnerSettings, RunnerApi, RunnerScope, web_root};
use crate::model::ForgeKind;
use crate::orchestration::config::HostConfig;
use crate::orchestration::dispatch::satellite::{Link, ssh_exec_args};
use crate::satellite_host::Tools;

use release::Asset;

/// The LaunchAgent of the runner on a Mac.
pub const LAUNCH_AGENT_LABEL: &str = concat!(crate::app_identifier!(), ".ci-runner");
/// The systemd user unit of the runner on Linux.
pub const SYSTEMD_UNIT: &str = "gitoodo-ci-runner.service";
/// The scheduled task of the runner on Windows.
pub const TASK_NAME: &str = "Gitoodo CI runner";
/// The runner's folder (in `~/.local/share`, on Windows in `%LOCALAPPDATA%`).
pub const FOLDER: &str = "gitoodo-ci-runner";
/// The label that the repository setup's gate workflow picks (`repo_setup::label_rank`).
pub const GATE_LABEL: &str = "gitoodo-gate";

const PROBE_TIMEOUT: Duration = Duration::from_secs(60);
const INSTALL_TIMEOUT: Duration = Duration::from_secs(15 * 60);
const MAX_MESSAGE: usize = 600;

/// The forge's official runner program.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunnerKind {
    Forgejo,
    Gitea,
    Github,
    Gitlab,
}

impl RunnerKind {
    /// The runner of a forge (Forgejo and Gitea share one API but each has its own runner).
    #[must_use]
    pub const fn of(forge: ForgeKind, forgejo: bool) -> Self {
        match forge {
            ForgeKind::Gitea if forgejo => Self::Forgejo,
            ForgeKind::Gitea => Self::Gitea,
            ForgeKind::GitHub => Self::Github,
            ForgeKind::GitLab => Self::Gitlab,
        }
    }

    /// The program's name.
    #[must_use]
    pub const fn program(self) -> &'static str {
        match self {
            Self::Forgejo => "Forgejo Runner",
            Self::Gitea => "Gitea Runner",
            Self::Github => "GitHub Actions Runner",
            Self::Gitlab => "GitLab Runner",
        }
    }

    /// The forge the runner belongs to.
    #[must_use]
    pub const fn forge(self) -> ForgeKind {
        match self {
            Self::Forgejo | Self::Gitea => ForgeKind::Gitea,
            Self::Github => ForgeKind::GitHub,
            Self::Gitlab => ForgeKind::GitLab,
        }
    }
}

/// A machine's operating system.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Os {
    Linux,
    Macos,
    Windows,
}

impl Os {
    /// The name in Go-style release assets.
    #[must_use]
    pub const fn go_name(self) -> &'static str {
        match self {
            Self::Linux => "linux",
            Self::Macos => "darwin",
            Self::Windows => "windows",
        }
    }
}

/// A machine's processor family.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Arch {
    X64,
    Arm64,
}

/// System and processor of a machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Platform {
    pub os: Os,
    pub arch: Arch,
}

impl Platform {
    /// From `uname -sm` (`Linux x86_64`, `Darwin arm64`, `Windows aarch64`); `None` for any other
    /// system or processor.
    #[must_use]
    pub fn from_uname(text: &str) -> Option<Self> {
        let mut words = text.split_whitespace();
        let os = match words.next()?.to_ascii_lowercase().as_str() {
            "linux" => Os::Linux,
            "darwin" => Os::Macos,
            "windows" => Os::Windows,
            _ => return None,
        };
        let arch = match words.next()? {
            "x86_64" | "amd64" | "AMD64" => Arch::X64,
            "aarch64" | "arm64" | "ARM64" => Arch::Arm64,
            _ => return None,
        };
        Some(Self { os, arch })
    }

    /// The label naming system and processor: `linux-x64`, `macos-arm64`, `windows-x64` …
    #[must_use]
    pub fn label(self) -> String {
        let os = match self.os {
            Os::Linux => "linux",
            Os::Macos => "macos",
            Os::Windows => "windows",
        };
        let arch = match self.arch {
            Arch::X64 => "x64",
            Arch::Arm64 => "arm64",
        };
        format!("{os}-{arch}")
    }
}

/// How the runner runs on the machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ServiceKind {
    /// A LaunchAgent of the user (macOS): runs while the user is signed in.
    LaunchAgent,
    /// A systemd user service (Linux): runs at boot when lingering is on, else while the user is
    /// signed in.
    SystemdUser,
    /// A scheduled task of the user started at sign-in (Windows): runs while the user is signed in.
    ScheduledTask,
}

/// The CI runner a machine is set up as, kept in its [`HostConfig`]. Never holds a token.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CiRunnerConfig {
    /// The Gitoodo account (forge sign-in) it was registered with.
    pub account: String,
    pub runner: RunnerKind,
    pub scope: RunnerScope,
    /// Its name at the forge.
    pub name: String,
    pub labels: Vec<String>,
    /// The installed version.
    pub version: String,
    /// Its id at the forge, used to unregister it; absent when the forge did not tell.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forge_id: Option<u64>,
}

/// What went wrong.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorKind {
    /// `ssh` cannot be started.
    ToolMissing,
    /// The machine does not answer over ssh.
    Unreachable,
    /// The runner is not published for the machine's system, or the machine lacks what the
    /// service needs (systemd user session).
    Unsupported,
    /// The forge publishes no checksum for the build: nothing is installed.
    ChecksumMissing,
    /// The download's SHA-256 differs from the published one: nothing was installed.
    ChecksumMismatch,
    /// The plan changed since the user saw it (new checksum, other machine); look again.
    PlanChanged,
    /// The machine is already a runner of another scope, forge or account; remove it first.
    OtherRunner,
    /// The machine has no runner set up.
    NotSetUp,
    /// The machine could not download the program.
    DownloadFailed,
    /// The runner could not register.
    RegisterFailed,
    /// The service could not be set up or started.
    ServiceFailed,
    /// A tool the machine needs is missing (curl or wget).
    MachineToolMissing,
    /// The forge refused or could not be reached.
    Forge,
    /// Another failure on the machine.
    CommandFailed,
}

impl ErrorKind {
    /// The wire name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ToolMissing => "tool_missing",
            Self::Unreachable => "unreachable",
            Self::Unsupported => "unsupported",
            Self::ChecksumMissing => "checksum_missing",
            Self::ChecksumMismatch => "checksum_mismatch",
            Self::PlanChanged => "plan_changed",
            Self::OtherRunner => "other_runner",
            Self::NotSetUp => "not_set_up",
            Self::DownloadFailed => "download_failed",
            Self::RegisterFailed => "register_failed",
            Self::ServiceFailed => "service_failed",
            Self::MachineToolMissing => "machine_tool_missing",
            Self::Forge => "forge",
            Self::CommandFailed => "command_failed",
        }
    }
}

/// A failure with its kind and a message that names the fix. Never holds a token.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CiRunnerError {
    pub kind: ErrorKind,
    pub message: String,
}

impl CiRunnerError {
    #[must_use]
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }

    fn forge(err: &ForgeError, what: &str) -> Self {
        let hint = match err {
            ForgeError::Forbidden { .. } | ForgeError::Unauthorized => {
                "; the account's token needs the right to manage runners of this repository or owner"
            }
            _ => "",
        };
        Self::new(ErrorKind::Forge, format!("{what}: {err}{hint}"))
    }
}

impl std::fmt::Display for CiRunnerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for CiRunnerError {}

/// What a machine said about itself.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Machine {
    /// `uname -sm`.
    pub system: String,
    pub user: String,
    pub home: String,
    /// `%LOCALAPPDATA%` (Windows).
    pub data: String,
    /// Whether a systemd user session answers (Linux).
    pub systemd: Option<bool>,
    /// Whether the user's services run without a sign-in (Linux).
    pub linger: Option<bool>,
}

/// `key=value` lines of a machine's answer (pure).
fn values(output: &str) -> Vec<(&str, &str)> {
    output
        .lines()
        .filter_map(|l| l.trim_end_matches('\r').split_once('='))
        .collect()
}

fn value<'a>(output: &'a str, key: &str) -> Option<&'a str> {
    values(output)
        .into_iter()
        .rev()
        .find(|(k, _)| *k == key)
        .map(|(_, v)| v.trim())
}

fn yes(v: Option<&str>) -> Option<bool> {
    v.filter(|v| !v.is_empty()).map(|v| v == "yes")
}

/// The probe's answer (pure).
#[must_use]
pub fn parse_probe(output: &str) -> Machine {
    let get = |k| value(output, k).unwrap_or_default().to_owned();
    Machine {
        system: get("os"),
        user: get("user"),
        home: get("home"),
        data: get("data"),
        systemd: yes(value(output, "systemd")),
        linger: yes(value(output, "linger")),
    }
}

/// Where everything of the runner is on one machine (pure, see [`layout`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    pub kind: RunnerKind,
    pub platform: Platform,
    pub home: String,
    /// The runner's folder.
    pub dir: String,
    /// The program the service starts.
    pub program: String,
    /// The file that exists once the runner is registered.
    pub marker: String,
    pub service: ServiceKind,
    /// The service's definition file (Windows: the task's name).
    pub service_file: String,
    /// The address the runner registers with.
    pub register_url: String,
    pub name: String,
    pub labels: Vec<String>,
    pub asset: Asset,
}

impl Layout {
    /// The path separator on the machine.
    #[must_use]
    pub const fn sep(&self) -> char {
        if matches!(self.platform.os, Os::Windows) {
            '\\'
        } else {
            '/'
        }
    }
}

/// The labels the runner registers with (pure): the gate label on Linux and macOS (the gate's
/// checks need a POSIX shell) and the system label. Forgejo and Gitea runners run them in host
/// mode, without containers.
#[must_use]
pub fn labels(platform: Platform) -> Vec<String> {
    let mut labels = Vec::new();
    if platform.os != Os::Windows {
        labels.push(GATE_LABEL.to_owned());
    }
    labels.push(platform.label());
    labels
}

/// The runner's name at the forge (pure).
#[must_use]
pub fn runner_name(host: &str) -> String {
    format!("gitoodo-{host}")
}

/// The address the runner registers with (pure): the forge's web address; GitHub's runner the
/// repository's or organisation's page.
#[must_use]
pub fn register_url(kind: RunnerKind, base_url: &str, scope: &RunnerScope) -> String {
    let root = web_root(kind.forge(), base_url);
    if kind == RunnerKind::Github {
        format!("{root}/{}", scope.name())
    } else {
        root
    }
}

/// Where the runner goes on a machine (pure); an error when the runner is not published for its
/// system or the machine lacks a service manager Gitoodo can use.
///
/// # Errors
/// [`ErrorKind::Unsupported`].
pub fn layout(
    kind: RunnerKind,
    version: &str,
    host: &str,
    machine: &Machine,
    base_url: &str,
    scope: &RunnerScope,
) -> Result<Layout, CiRunnerError> {
    let platform = Platform::from_uname(&machine.system).ok_or_else(|| {
        CiRunnerError::new(
            ErrorKind::Unsupported,
            format!(
                "{host} runs \"{}\", a system the CI runner does not support",
                machine.system
            ),
        )
    })?;
    let asset = release::asset(kind, version, platform).ok_or_else(|| {
        CiRunnerError::new(
            ErrorKind::Unsupported,
            format!(
                "no configured {} build for {host} ({})",
                kind.program(),
                platform.label()
            ),
        )
    })?;
    if platform.os == Os::Linux && machine.systemd == Some(false) {
        return Err(CiRunnerError::new(
            ErrorKind::Unsupported,
            format!(
                "{host} has no systemd user session for {}, which the runner's service needs",
                machine.user
            ),
        ));
    }
    let windows = platform.os == Os::Windows;
    let (dir, sep) = if windows {
        let data = if machine.data.is_empty() {
            format!("{}\\AppData\\Local", machine.home)
        } else {
            machine.data.clone()
        };
        (format!("{data}\\{FOLDER}"), '\\')
    } else {
        (format!("{}/.local/share/{FOLDER}", machine.home), '/')
    };
    let exe = if windows { ".exe" } else { "" };
    let program = match kind {
        RunnerKind::Forgejo => format!("{dir}{sep}forgejo-runner{exe}"),
        RunnerKind::Gitea => format!("{dir}{sep}gitea-runner{exe}"),
        RunnerKind::Gitlab => format!("{dir}{sep}gitlab-runner{exe}"),
        RunnerKind::Github => {
            let run = if windows { "run.cmd" } else { "run.sh" };
            format!("{dir}{sep}runner{sep}{run}")
        }
    };
    let marker = match kind {
        RunnerKind::Forgejo | RunnerKind::Gitea => format!("{dir}{sep}.runner"),
        RunnerKind::Github => format!("{dir}{sep}runner{sep}.runner"),
        RunnerKind::Gitlab => format!("{dir}{sep}config.toml"),
    };
    let (service, service_file) = match platform.os {
        Os::Macos => (
            ServiceKind::LaunchAgent,
            format!(
                "{}/Library/LaunchAgents/{LAUNCH_AGENT_LABEL}.plist",
                machine.home
            ),
        ),
        Os::Linux => (
            ServiceKind::SystemdUser,
            format!("{}/.config/systemd/user/{SYSTEMD_UNIT}", machine.home),
        ),
        Os::Windows => (ServiceKind::ScheduledTask, TASK_NAME.to_owned()),
    };
    Ok(Layout {
        kind,
        platform,
        home: machine.home.clone(),
        dir,
        program,
        marker,
        service,
        service_file,
        register_url: register_url(kind, base_url, scope),
        name: runner_name(host),
        labels: labels(platform),
        asset,
    })
}

/// Everything the user sees before anything is installed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CiRunnerPlan {
    pub host: String,
    pub account: String,
    pub runner: RunnerKind,
    /// The program's name.
    pub program: String,
    pub version: String,
    pub download_url: String,
    pub release_page: String,
    pub checksum_url: String,
    /// The published SHA-256 the download must match; install takes it as confirmation.
    pub sha256: String,
    /// `linux-x64`, `macos-arm64` …
    pub system: String,
    /// The account the service runs as.
    pub user: String,
    pub install_dir: String,
    pub service: ServiceKind,
    /// LaunchAgent label, systemd unit or task name.
    pub service_name: String,
    /// The service's definition file (Windows: the task's name).
    pub service_file: String,
    /// Linux: whether the user's services already run without a sign-in.
    pub linger: Option<bool>,
    pub scope: RunnerScope,
    /// The address the runner registers with.
    pub forge_url: String,
    pub runner_name: String,
    pub labels: Vec<String>,
    /// GitLab: the runner also takes jobs without tags (the gate has none).
    pub run_untagged: bool,
    /// What the machine is set up as now, if anything.
    pub existing: Option<CiRunnerConfig>,
}

/// The preview from its parts (pure).
#[must_use]
pub fn build_plan(
    host: &HostConfig,
    account: &str,
    layout: &Layout,
    machine: &Machine,
    scope: &RunnerScope,
    sha256: &str,
) -> CiRunnerPlan {
    let service_name = match layout.service {
        ServiceKind::LaunchAgent => LAUNCH_AGENT_LABEL,
        ServiceKind::SystemdUser => SYSTEMD_UNIT,
        ServiceKind::ScheduledTask => TASK_NAME,
    };
    CiRunnerPlan {
        host: host.name.clone(),
        account: account.to_owned(),
        runner: layout.kind,
        program: layout.kind.program().to_owned(),
        version: layout.asset.version.clone(),
        download_url: layout.asset.url.clone(),
        release_page: layout.asset.release_page.clone(),
        checksum_url: layout.asset.checksum.url().to_owned(),
        sha256: sha256.to_owned(),
        system: layout.platform.label(),
        user: machine.user.clone(),
        install_dir: layout.dir.clone(),
        service: layout.service,
        service_name: service_name.to_owned(),
        service_file: layout.service_file.clone(),
        linger: (layout.platform.os == Os::Linux).then_some(machine.linger.unwrap_or(false)),
        scope: scope.clone(),
        forge_url: layout.register_url.clone(),
        runner_name: layout.name.clone(),
        labels: layout.labels.clone(),
        run_untagged: layout.kind == RunnerKind::Gitlab,
        existing: host.ci_runner.clone(),
    }
}

/// The preview as text, for the command line (pure).
#[must_use]
pub fn preview_text(plan: &CiRunnerPlan) -> String {
    let service = match plan.service {
        ServiceKind::LaunchAgent => format!(
            "LaunchAgent {} ({}), runs while {} is signed in",
            plan.service_name, plan.service_file, plan.user
        ),
        ServiceKind::SystemdUser => format!(
            "systemd user service {} ({}){}",
            plan.service_name,
            plan.service_file,
            if plan.linger == Some(true) {
                ", runs from boot (lingering is on)"
            } else {
                "; Gitoodo turns on lingering so it runs from boot, else it runs only while the user is signed in"
            }
        ),
        ServiceKind::ScheduledTask => format!(
            "scheduled task \"{}\", starts at {}'s sign-in and runs while they are signed in",
            plan.service_name, plan.user
        ),
    };
    let scope = match &plan.scope {
        RunnerScope::Repo { full_name } => format!("repository {full_name}"),
        RunnerScope::Owner { owner } => {
            format!("{owner} (every repository of this owner may use it)")
        }
    };
    let untagged = if plan.run_untagged {
        " and jobs without tags"
    } else {
        ""
    };
    let mut out = format!(
        "CI runner on {host}\n\n\
Program:   {program} {version} ({distributor})\n\
Source:    {url}\n\
Release:   {page}\n\
Checksum:  SHA-256 {sha} from {sum}; the machine verifies the download before installing it\n\
Machine:   {host} ({system}), account {user}\n\
Folder:    {dir}\n\
Service:   {service}\n\
Registers: {scope} at {forge} as \"{name}\"\n\
Labels:    {labels}{untagged} (host mode, no containers)\n\n\
Warning: every job of {scope_name} that is routed to these labels, including jobs of pull \
requests, runs its code on {host} as {user}, with that account's files and network access. \
Only set this up on a machine meant for tests, and for repositories whose contributors you trust.\n\n\
Remove: `gitoodo host runner {host} remove` (or \"Remove\" in Settings > Machines) stops the \
service, deletes {dir} and the service, and unregisters the runner at the forge.\n",
        host = plan.host,
        distributor =
            if plan.runner == RunnerKind::Forgejo && plan.service == ServiceKind::ScheduledTask {
                "Windows community build by Crown0815"
            } else {
                "the forge's official runner"
            },
        program = plan.program,
        version = plan.version,
        url = plan.download_url,
        page = plan.release_page,
        sha = plan.sha256,
        sum = plan.checksum_url,
        system = plan.system,
        user = plan.user,
        dir = plan.install_dir,
        forge = plan.forge_url,
        name = plan.runner_name,
        labels = plan.labels.join(", "),
        scope_name = plan.scope.name(),
    );
    if let Some(existing) = &plan.existing {
        out.push_str(&format!(
            "\nAlready set up: {} {} for {}; installing again updates and repairs it.\n",
            existing.runner.program(),
            existing.version,
            existing.scope.name()
        ));
    }
    out
}

/// Runs one command on the machine over ssh; `input` goes to its standard input (then closed).
/// Its output is scrubbed of `secret` before anything is kept, so a token never reaches a message.
async fn remote(
    tools: &Tools,
    link: &Link,
    command: &str,
    input: Option<&str>,
    timeout: Duration,
    secret: Option<&str>,
) -> Result<String, CiRunnerError> {
    use tokio::io::AsyncWriteExt as _;
    let scrub = |text: &str| match secret {
        Some(s) if !s.is_empty() => text.replace(s, "[redacted]"),
        _ => text.to_owned(),
    };
    let mut child = tokio::process::Command::new(&tools.ssh)
        .args(ssh_exec_args(link, command))
        .envs(link.env())
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| {
            CiRunnerError::new(
                ErrorKind::ToolMissing,
                format!("cannot run {}: {e}", tools.ssh),
            )
        })?;
    if let Some(mut stdin) = child.stdin.take() {
        let line = input.map(|i| format!("{i}\n")).unwrap_or_default();
        // A command that does not read its input may close it first; that is fine.
        let _ = stdin.write_all(line.as_bytes()).await;
        drop(stdin);
    }
    let out = tokio::time::timeout(timeout, child.wait_with_output())
        .await
        .map_err(|_| {
            CiRunnerError::new(
                ErrorKind::CommandFailed,
                format!(
                    "{} did not finish within {} minutes",
                    link.target,
                    timeout.as_secs() / 60
                ),
            )
        })?
        .map_err(|e| CiRunnerError::new(ErrorKind::CommandFailed, e.to_string()))?;
    let stdout = scrub(&String::from_utf8_lossy(&out.stdout));
    if out.status.success() {
        return Ok(stdout);
    }
    let stderr = scrub(&String::from_utf8_lossy(&out.stderr));
    Err(machine_failure(&link.target, out.status.code(), &stderr))
}

/// The error of a failed command on the machine (pure): ssh's own failure, or the step the
/// script names after [`script::ERROR_MARKER`], with the lines after it.
#[must_use]
pub fn machine_failure(target: &str, code: Option<i32>, stderr: &str) -> CiRunnerError {
    if code == Some(crate::remote_machine::SSH_FAILED) {
        return CiRunnerError::new(
            ErrorKind::Unreachable,
            format!("{target} does not answer over ssh: {}", cap(stderr.trim())),
        );
    }
    let lines: Vec<&str> = stderr.lines().collect();
    let marked = lines
        .iter()
        .rposition(|l| l.starts_with(script::ERROR_MARKER));
    let Some(at) = marked else {
        return CiRunnerError::new(
            ErrorKind::CommandFailed,
            format!("the command failed on {target}: {}", cap(stderr.trim())),
        );
    };
    let why = lines[at].trim_start_matches(script::ERROR_MARKER).trim();
    let kind = match why {
        "download" => ErrorKind::DownloadFailed,
        "checksum" => ErrorKind::ChecksumMismatch,
        "register" => ErrorKind::RegisterFailed,
        "service" => ErrorKind::ServiceFailed,
        "tool" => ErrorKind::MachineToolMissing,
        _ => ErrorKind::CommandFailed,
    };
    // The runner's own output before the marker explains a failed registration.
    let before: Vec<&str> = lines[..at].iter().rev().take(4).rev().copied().collect();
    let after = lines[at + 1..].join(" ");
    let detail = [after.trim(), before.join(" ").trim()]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" — ");
    CiRunnerError::new(kind, format!("{target}: {}", cap(&detail)))
}

fn cap(text: &str) -> String {
    if text.chars().count() <= MAX_MESSAGE {
        return text.to_owned();
    }
    let mut s: String = text.chars().take(MAX_MESSAGE).collect();
    s.push('…');
    s
}

/// Asks the machine about itself.
async fn probe(tools: &Tools, link: &Link) -> Result<Machine, CiRunnerError> {
    let out = remote(
        tools,
        link,
        &script::probe_command(link.shell),
        None,
        PROBE_TIMEOUT,
        None,
    )
    .await?;
    Ok(parse_probe(&out))
}

/// The forge side of a plan: which runner, whether the account may manage runners of `scope`.
async fn forge_side(
    api: &RunnerApi,
    forge: ForgeKind,
    scope: &RunnerScope,
) -> Result<RunnerKind, CiRunnerError> {
    let forgejo = api
        .is_forgejo()
        .await
        .map_err(|e| CiRunnerError::forge(&e, "cannot ask the forge"))?;
    match api.list(scope).await {
        Ok(_) => {}
        // An older server without the list: the registration itself tells later.
        Err(ForgeError::NotFound) if forge == ForgeKind::Gitea => {}
        Err(e) => {
            return Err(CiRunnerError::forge(
                &e,
                &format!("cannot manage the runners of {}", scope.name()),
            ));
        }
    }
    Ok(RunnerKind::of(forge, forgejo))
}

/// One account on a forge, for the calls that talk to it.
pub struct Forge<'a> {
    /// The Gitoodo account id.
    pub account: &'a str,
    pub kind: ForgeKind,
    pub base_url: &'a str,
    pub api: &'a RunnerApi,
}

/// The preview: changes nothing, neither on the machine nor at the forge.
///
/// # Errors
/// The machine cannot be reached or is not supported, the account may not manage runners of
/// `scope`, or no checksum is published.
pub async fn plan(
    tools: &Tools,
    host: &HostConfig,
    forge: &Forge<'_>,
    scope: &RunnerScope,
) -> Result<(CiRunnerPlan, Layout), CiRunnerError> {
    let kind = forge_side(forge.api, forge.kind, scope).await?;
    let link = crate::last_address::reach(&tools.ssh, &host.link()).await;
    let machine = probe(tools, &link).await?;
    let layout = layout(
        kind,
        release::pinned(kind),
        &host.name,
        &machine,
        forge.base_url,
        scope,
    )?;
    let sha = release::published_checksum(&layout.asset).await?;
    Ok((
        build_plan(host, forge.account, &layout, &machine, scope, &sha),
        layout,
    ))
}

/// Why an existing runner of the machine stands in the way of a new one (pure); `None` when it
/// is the same runner (install again repairs or updates it).
#[must_use]
pub fn conflict(existing: Option<&CiRunnerConfig>, plan: &CiRunnerPlan) -> Option<CiRunnerError> {
    let existing = existing?;
    (existing.account != plan.account
        || existing.runner != plan.runner
        || existing.scope != plan.scope)
        .then(|| {
            CiRunnerError::new(
                ErrorKind::OtherRunner,
                format!(
                    "{} is already a CI runner of {} ({}); remove it first",
                    plan.host,
                    existing.scope.name(),
                    existing.runner.program()
                ),
            )
        })
}

/// The result of an install.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Installed {
    /// What to keep in the machine's entry.
    pub config: CiRunnerConfig,
    /// Linux: whether the service runs without a sign-in.
    pub linger: Option<bool>,
    /// Whether it registered anew (false: it kept its registration).
    pub registered: bool,
}

/// Installs and registers the runner as the user confirmed. `confirmed_sha256` is the checksum
/// of the plan the user saw; a changed plan is refused.
///
/// # Errors
/// The plan changed, another runner is set up, or a step failed (nothing of a failed download
/// stays; a runner GitLab created for a failed install is deleted again).
pub async fn install(
    tools: &Tools,
    host: &HostConfig,
    forge: &Forge<'_>,
    scope: &RunnerScope,
    confirmed_sha256: &str,
) -> Result<Installed, CiRunnerError> {
    let (plan, layout) = self::plan(tools, host, forge, scope).await?;
    if !plan.sha256.eq_ignore_ascii_case(confirmed_sha256.trim()) {
        return Err(CiRunnerError::new(
            ErrorKind::PlanChanged,
            format!(
                "the published checksum is now {}, not the confirmed one; look at the plan again",
                plan.sha256
            ),
        ));
    }
    if let Some(err) = conflict(host.ci_runner.as_ref(), &plan) {
        return Err(err);
    }
    let link = crate::last_address::reach(&tools.ssh, &host.link()).await;
    // The same runner already registered keeps its registration: no new token, and on GitLab no
    // second runner.
    let keep = match &host.ci_runner {
        Some(_) => {
            let out = remote(
                tools,
                &link,
                &script::status_command(link.shell, &layout),
                None,
                PROBE_TIMEOUT,
                None,
            )
            .await?;
            value(&out, "registered") == Some("yes")
        }
        None => false,
    };
    let registration =
        if keep {
            None
        } else {
            let settings = GitlabRunnerSettings {
                description: layout.name.clone(),
                tags: layout.labels.clone(),
                run_untagged: plan.run_untagged,
            };
            Some(
                forge.api.register(scope, &settings).await.map_err(|e| {
                    CiRunnerError::forge(&e, "the forge gave no registration token")
                })?,
            )
        };
    let token = registration.as_ref().map(|r| r.token.expose());
    let command = script::install_command(link.shell, &layout, &plan.sha256, !keep);
    let result = remote(
        tools,
        &link,
        &command,
        Some(token.unwrap_or("")),
        INSTALL_TIMEOUT,
        token,
    )
    .await;
    let out = match result {
        Ok(out) => out,
        Err(err) => {
            // GitLab created the runner up front; do not leave it behind.
            if let Some(id) = registration.as_ref().and_then(|r| r.runner_id) {
                let _ = forge.api.unregister(scope, id).await;
            }
            return Err(err);
        }
    };
    let mut forge_id = value(&out, "runner-id")
        .and_then(|v| v.parse().ok())
        .or_else(|| registration.as_ref().and_then(|r| r.runner_id));
    if keep {
        forge_id = forge_id.or_else(|| host.ci_runner.as_ref().and_then(|c| c.forge_id));
    }
    if forge_id.is_none() {
        forge_id = forge.api.list(scope).await.ok().and_then(|all| {
            all.into_iter()
                .find(|r| r.name == layout.name)
                .map(|r| r.id)
        });
    }
    Ok(Installed {
        config: CiRunnerConfig {
            account: plan.account.clone(),
            runner: plan.runner,
            scope: scope.clone(),
            name: layout.name.clone(),
            labels: layout.labels.clone(),
            version: plan.version.clone(),
            forge_id,
        },
        linger: yes(value(&out, "linger")).or(plan.linger),
        registered: !keep,
    })
}

/// The runner's state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CiRunnerStatus {
    pub config: CiRunnerConfig,
    pub program: String,
    pub install_dir: String,
    /// The version on the machine; empty when none is installed.
    pub version: String,
    /// Whether the machine holds a registration.
    pub registered: bool,
    /// `running`, `stopped` or `missing`.
    pub service: String,
    pub linger: Option<bool>,
    /// What the forge says; `None` when it could not be asked.
    pub online: Option<bool>,
}

fn not_set_up(host: &HostConfig) -> CiRunnerError {
    CiRunnerError::new(
        ErrorKind::NotSetUp,
        format!("{} is not set up as a CI runner", host.name),
    )
}

/// Where the configured runner is on the machine.
async fn current_layout(
    tools: &Tools,
    link: &Link,
    host: &HostConfig,
    config: &CiRunnerConfig,
    base_url: &str,
) -> Result<Layout, CiRunnerError> {
    let machine = probe(tools, link).await?;
    let mut layout = layout(
        config.runner,
        &config.version,
        &host.name,
        &machine,
        base_url,
        &config.scope,
    )?;
    layout.name.clone_from(&config.name);
    layout.labels.clone_from(&config.labels);
    Ok(layout)
}

/// The state of the machine's runner, on the machine and, with `api`, at the forge.
///
/// # Errors
/// The machine is not set up or cannot be reached.
pub async fn status(
    tools: &Tools,
    host: &HostConfig,
    base_url: &str,
    api: Option<&RunnerApi>,
) -> Result<CiRunnerStatus, CiRunnerError> {
    let config = host.ci_runner.clone().ok_or_else(|| not_set_up(host))?;
    let link = crate::last_address::reach(&tools.ssh, &host.link()).await;
    let layout = current_layout(tools, &link, host, &config, base_url).await?;
    let out = remote(
        tools,
        &link,
        &script::status_command(link.shell, &layout),
        None,
        PROBE_TIMEOUT,
        None,
    )
    .await?;
    let online = match api {
        Some(api) => api.list(&config.scope).await.ok().map(|all| {
            all.iter()
                .any(|r| r.online && (Some(r.id) == config.forge_id || r.name == config.name))
        }),
        None => None,
    };
    Ok(CiRunnerStatus {
        program: config.runner.program().to_owned(),
        install_dir: layout.dir.clone(),
        version: value(&out, "version").unwrap_or_default().to_owned(),
        registered: value(&out, "registered") == Some("yes"),
        service: value(&out, "service").unwrap_or("missing").to_owned(),
        linger: yes(value(&out, "linger")),
        online,
        config,
    })
}

/// Stops the service, deletes the runner's files on the machine and unregisters it at the
/// forge. The caller drops the machine's [`CiRunnerConfig`] only when this succeeds.
///
/// # Errors
/// The machine is not set up or cannot be reached (nothing is unregistered then, so the runner
/// can be removed again later), or the forge refused to unregister it.
pub async fn remove(
    tools: &Tools,
    host: &HostConfig,
    forge: &Forge<'_>,
) -> Result<(), CiRunnerError> {
    let config = host.ci_runner.clone().ok_or_else(|| not_set_up(host))?;
    let link = crate::last_address::reach(&tools.ssh, &host.link()).await;
    let layout = current_layout(tools, &link, host, &config, forge.base_url).await?;
    remote(
        tools,
        &link,
        &script::remove_command(link.shell, &layout),
        None,
        PROBE_TIMEOUT,
        None,
    )
    .await?;
    let id = match config.forge_id {
        Some(id) => Some(id),
        None => forge
            .api
            .list(&config.scope)
            .await
            .map_err(|e| CiRunnerError::forge(&e, "cannot find the runner at the forge"))?
            .into_iter()
            .find(|r| r.name == config.name)
            .map(|r| r.id),
    };
    if let Some(id) = id {
        forge.api.unregister(&config.scope, id).await.map_err(|e| {
            CiRunnerError::forge(
                &e,
                "the runner was removed from the machine but not unregistered at the forge",
            )
        })?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
