//! Satellite hosts managed from one place (#357): probe a host for its state and install a
//! `gitoodo` binary there. Used by `gitoodo host` and the app's Settings → Hosts page.
//!
//! All access is the system `ssh`/`scp` (spec 7.9) with `BatchMode`, so nothing prompts and no
//! secret is stored or sent. Every failure carries a stable [`HostErrorKind`] next to a message
//! that names the fix.

use std::path::Path;

/// Shell snippet that sets `$s` to the machine's `uname -sm`. An Apple silicon Mac reports
/// `Darwin arm64` even when the login shell runs under Rosetta (where `uname -m` says `x86_64`),
/// so Gitoodo never picks or starts Intel code there.
macro_rules! remote_system {
    () => {
        "s=\"$(uname -sm)\"; case \"$s\" in Darwin*) \
[ \"$(sysctl -in hw.optional.arm64 2>/dev/null)\" = 1 ] && s='Darwin arm64';; esac; "
    };
}
pub(crate) use remote_system;

use serde::Serialize;

use crate::orchestration::dispatch::satellite::{
    Link, activate_command, checksum_command, mkdir_command, parse_checksum_output, parse_restart,
    platform_matches, remote_upload, remove_upload_command, restart_idle_command, scp_args,
    sha256_hex, ssh_exec_args, system_command,
};
use crate::remote_machine::{RemoteShell, SHELL_PROBE, parse_shell};
use crate::satellite_client::{HelloError, HostFacts, handshake, ssh_program_name};

/// The programs used in place of `ssh` and `scp`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tools {
    pub ssh: String,
    pub scp: String,
}

impl Tools {
    /// `GITOODO_SSH` / `GITOODO_SCP` when set, else the system `ssh` and `scp`.
    #[must_use]
    pub fn from_env() -> Self {
        let scp = std::env::var("GITOODO_SCP")
            .ok()
            .filter(|p| !p.trim().is_empty())
            .unwrap_or_else(|| "scp".to_owned());
        Self {
            ssh: ssh_program_name(),
            scp,
        }
    }
}

/// Stable name of a failed host operation; the app translates it, the CLI prints the message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HostErrorKind {
    /// `ssh` or `scp` cannot be started.
    ToolMissing,
    /// The host does not answer over ssh (down, login refused, unknown host key).
    Unreachable,
    /// The host runs another operating system or CPU than the binary.
    PlatformMismatch,
    /// The local binary to copy cannot be read.
    BinaryMissing,
    /// Creating the folder or copying the binary failed.
    UploadFailed,
    /// The copy on the host differs from the local binary; nothing was installed.
    ChecksumMismatch,
    /// The verified copy could not be made the installed binary.
    ActivateFailed,
    /// No published build fits the host's system and processor (#441).
    NoBuild,
    /// The host answered, but a command failed there (#958); not "unreachable".
    CommandFailed,
    /// The matching release build could not be downloaded or did not match its checksum.
    DownloadFailed,
    /// Another system without a release of this build, and no Rust toolchain there to build it
    /// (#1465): installing one (rustup) lets Gitoodo build it there by itself.
    NoToolchain,
    /// Building this build's source on the machine failed (#1465).
    BuildFailed,
    /// Another system without a release of this build, and its source is not available here to
    /// build it there (#1465).
    NoSource,
}

impl HostErrorKind {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ToolMissing => "tool_missing",
            Self::Unreachable => "unreachable",
            Self::PlatformMismatch => "platform_mismatch",
            Self::BinaryMissing => "binary_missing",
            Self::UploadFailed => "upload_failed",
            Self::ChecksumMismatch => "checksum_mismatch",
            Self::ActivateFailed => "activate_failed",
            Self::NoBuild => "no_build",
            Self::CommandFailed => "command_failed",
            Self::DownloadFailed => "download_failed",
            Self::NoToolchain => "no_toolchain",
            Self::BuildFailed => "build_failed",
            Self::NoSource => "no_source",
        }
    }
}

/// A failed host operation.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct HostError {
    pub kind: HostErrorKind,
    pub message: String,
}

impl HostError {
    pub(crate) fn new(kind: HostErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }
}

/// A reachable machine's system and load, as its service reported them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MachineFacts {
    pub os: String,
    pub cores: u32,
    pub free_memory_mb: u64,
    /// Workers running there now.
    pub workers: u32,
    /// The Git commit its build was made from (#1465); absent from older services.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
}

/// What a handshake with a host found out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum HostState {
    /// Reachable and the same version as this build.
    Online {
        version: String,
        os: String,
        cores: u32,
        free_memory_mb: u64,
        workers: u32,
        /// The Git commit its build was made from (#1465); absent from older services.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        commit: Option<String>,
    },
    /// Reachable, but another version runs there (`version`), or another build of this version
    /// on this build's system (`message` says which); install this one.
    VersionMismatch {
        version: String,
        message: String,
        /// The update is installed there; the service takes it up by itself once the workers
        /// running there are done (nothing to do).
        #[serde(default)]
        updating: bool,
        /// What the older service there reported (its system and running workers), so the
        /// page shows the machine as it is while it waits; absent when it could not say.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        facts: Option<MachineFacts>,
    },
    /// The bridge did not come up; `cause` names why and the app shows its step (#2538), absent
    /// when `ssh` itself could not be started here.
    Unreachable {
        message: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cause: Option<crate::ssh_failure::Cause>,
    },
    /// The host answered something unexpected.
    Protocol { message: String },
    /// Reached, but Gitoodo is not installed there yet: "Install" is the next step, no fault.
    Missing { message: String },
}

impl HostState {
    /// Maps a handshake result (pure).
    #[must_use]
    pub fn from_handshake(result: Result<HostFacts, HelloError>) -> Self {
        match result {
            // Outdated, also on another system behind this build's commit (#1435, #1465):
            // offered as an update, which runs by itself.
            Ok(HostFacts {
                outdated: Some(message),
                updating,
                os,
                cores,
                free_memory_mb,
                workers,
                commit,
                ..
            }) => Self::VersionMismatch {
                version: crate::version().to_owned(),
                message,
                updating,
                facts: Some(MachineFacts {
                    os,
                    cores,
                    free_memory_mb,
                    workers,
                    commit,
                }),
            },
            Ok(facts) => Self::Online {
                version: crate::version().to_owned(),
                os: facts.os,
                cores: facts.cores,
                free_memory_mb: facts.free_memory_mb,
                workers: facts.workers,
                commit: facts.commit,
            },
            Err(HelloError::Mismatch {
                remote,
                message,
                updating,
            }) => Self::VersionMismatch {
                version: remote,
                message,
                updating,
                facts: None,
            },
            Err(HelloError::Start(message)) => Self::Unreachable {
                message,
                cause: None,
            },
            Err(HelloError::Unreachable { cause, message }) => Self::Unreachable {
                message,
                cause: Some(cause),
            },
            Err(HelloError::NotStarted(message) | HelloError::Protocol(message)) => {
                Self::Protocol { message }
            }
            Err(HelloError::Missing(message)) => Self::Missing { message },
        }
    }

    #[must_use]
    pub const fn is_online(&self) -> bool {
        matches!(self, Self::Online { .. })
    }
}

/// Connects once and reports the host's state.
pub async fn probe(tools: &Tools, link: &Link) -> HostState {
    HostState::from_handshake(
        handshake(&tools.ssh, link)
            .await
            .map(|(_session, facts)| facts),
    )
}

/// Connects once for an explicit manual wake, sending Wake-on-LAN even right after an earlier
/// wake round gave up, and reports the host's state.
pub async fn probe_waking(tools: &Tools, link: &Link) -> HostState {
    HostState::from_handshake(
        crate::satellite_client::handshake_waking(&tools.ssh, link)
            .await
            .map(|(_session, facts)| facts),
    )
}

enum ToolError {
    Start(String),
    /// The message and the exit status (`None` after a signal).
    Failed(String, Option<i32>),
}

async fn run_tool(
    program: &str,
    args: &[String],
    env: &[(String, String)],
) -> Result<String, ToolError> {
    let out = tokio::process::Command::new(program)
        .args(args)
        .envs(env.iter().map(|(k, v)| (k, v)))
        .stdin(std::process::Stdio::null())
        // A step given up (a build past its bound) ends its ssh with it.
        .kill_on_drop(true)
        .output()
        .await
        .map_err(|e| ToolError::Start(format!("cannot run {program}: {e}")))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        Err(ToolError::Failed(
            format!(
                "{program} failed: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ),
            out.status.code(),
        ))
    }
}

/// Runs a step; a tool that cannot start is [`HostErrorKind::ToolMissing`], a failing one `kind`.
/// An `ssh` step meant to be [`HostErrorKind::Unreachable`] that failed with another status than
/// `ssh`'s own 255 reached the host: the command failed there ([`HostErrorKind::CommandFailed`]).
pub(crate) async fn step(
    program: &str,
    args: &[String],
    env: &[(String, String)],
    kind: HostErrorKind,
) -> Result<String, HostError> {
    run_tool(program, args, env).await.map_err(|e| match e {
        ToolError::Start(message) => HostError::new(HostErrorKind::ToolMissing, message),
        ToolError::Failed(message, code) => HostError::new(failed_kind(kind, code), message),
    })
}

/// The kind of a failed step from its intended kind and exit status (pure).
#[must_use]
pub fn failed_kind(kind: HostErrorKind, code: Option<i32>) -> HostErrorKind {
    if kind == HostErrorKind::Unreachable
        && code.is_some_and(|c| c != crate::remote_machine::SSH_FAILED)
    {
        HostErrorKind::CommandFailed
    } else {
        kind
    }
}

/// Asks the host which shell runs its commands (#958), for a host added without the assistant.
///
/// # Errors
/// [`HostErrorKind::Unreachable`] or [`HostErrorKind::CommandFailed`] when the probe fails.
pub async fn detect_shell(tools: &Tools, link: &Link) -> Result<RemoteShell, HostError> {
    let link = &crate::last_address::reach(&tools.ssh, link).await;
    let out = step(
        &tools.ssh,
        &ssh_exec_args(link, SHELL_PROBE),
        &link.env(),
        HostErrorKind::Unreachable,
    )
    .await?;
    parse_shell(&out).ok_or_else(|| {
        HostError::new(
            HostErrorKind::CommandFailed,
            format!("{} answered the shell probe unexpectedly", link.target),
        )
    })
}

/// Checks a saved host again (#957): its shell, system, git and every coding agent with its
/// login, the same check as the "Add remote machine" assistant.
///
/// # Errors
/// [`HostErrorKind::Unreachable`] when `ssh` cannot reach it, [`HostErrorKind::CommandFailed`]
/// when the check fails there, [`HostErrorKind::ToolMissing`] without `ssh`.
pub async fn machine_check(
    tools: &Tools,
    link: &Link,
) -> Result<crate::remote_machine::Report, HostError> {
    use crate::remote_machine::{check_command, parse_report};
    let link = &crate::last_address::reach(&tools.ssh, link).await;
    let shell = detect_shell(tools, link).await?;
    let out = step(
        &tools.ssh,
        &ssh_exec_args(link, &check_command(shell)),
        &link.env(),
        HostErrorKind::Unreachable,
    )
    .await?;
    Ok(parse_report(&out, shell))
}

/// Copies `binary` to `~/.local/bin/gitoodo` on the host, verifies its SHA-256 there and only
/// then replaces the installed one. Returns the host's state after a handshake: not online means
/// the copy is in place but the check failed (usually `~/.local/bin` is not in the PATH of
/// non-interactive ssh).
///
/// `binary` must be this build's CLI: the platform check compares the host with this process.
///
/// # Errors
/// A named step failed; see [`HostErrorKind`].
pub async fn install(tools: &Tools, link: &Link, binary: &Path) -> Result<HostState, HostError> {
    use HostErrorKind as K;
    let link = &crate::last_address::reach(&tools.ssh, link).await;
    let bytes = std::fs::read(binary).map_err(|e| {
        HostError::new(
            K::BinaryMissing,
            format!("cannot read {}: {e}", binary.display()),
        )
    })?;
    let want = sha256_hex(&bytes);
    let env = link.env();
    let remote = |command: &str, kind: HostErrorKind| {
        let args = ssh_exec_args(link, command);
        let env = env.clone();
        async move { step(&tools.ssh, &args, &env, kind).await }
    };
    let uname = remote(&system_command(link.shell), K::Unreachable).await?;
    let (os, arch) = (std::env::consts::OS, std::env::consts::ARCH);
    if !platform_matches(os, arch, &uname) {
        return Err(HostError::new(
            K::PlatformMismatch,
            format!(
                "{} runs `{}`, this build is {os} {arch}: build gitoodo for that system and copy it by hand",
                link.target,
                uname.trim()
            ),
        ));
    }
    upload_verified(tools, link, binary, &want).await
}

/// Copies `file` to the host's upload name, compares the SHA-256 computed there with `want`
/// and only then makes it the installed `gitoodo`; finishes with a handshake. A mismatch deletes
/// the upload and leaves the installed binary untouched.
///
/// # Errors
/// [`HostErrorKind::UploadFailed`], [`HostErrorKind::ChecksumMismatch`] or
/// [`HostErrorKind::ActivateFailed`]; [`HostErrorKind::ToolMissing`] without `ssh`/`scp`.
pub(crate) async fn upload_verified(
    tools: &Tools,
    link: &Link,
    file: &Path,
    want: &str,
) -> Result<HostState, HostError> {
    use HostErrorKind as K;
    let link = &crate::last_address::reach(&tools.ssh, link).await;
    let env = link.env();
    let remote = |command: &str, kind: HostErrorKind| {
        let args = ssh_exec_args(link, command);
        let env = env.clone();
        async move { step(&tools.ssh, &args, &env, kind).await }
    };
    remote(&mkdir_command(link.shell), K::UploadFailed).await?;
    step(
        &tools.scp,
        &scp_args(&file.display().to_string(), link, remote_upload(link.shell)),
        &env,
        K::UploadFailed,
    )
    .await?;
    let got = parse_checksum_output(&remote(&checksum_command(link.shell), K::UploadFailed).await?);
    if got.as_deref() != Some(want) {
        let _ = remote(&remove_upload_command(link.shell), K::UploadFailed).await;
        return Err(HostError::new(
            K::ChecksumMismatch,
            format!(
                "checksum mismatch after upload to {} (local {want}, remote {}); nothing was installed",
                link.target,
                got.unwrap_or_else(|| "unreadable".into())
            ),
        ));
    }
    remote(&activate_command(link.shell), K::ActivateFailed).await?;
    Ok(take_over(tools, link).await)
}

/// What [`restart_idle`] found on the machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Restart {
    /// The service runs the installed build now (it already did, was restarted, or none ran).
    Current,
    /// Workers run there: the service takes up the installed build once they are done.
    Busy,
    /// An older service that cannot be ended from here; it takes up the installed build when it
    /// ends.
    Pending,
}

/// Lets the machine's idle satellite service take up the installed build (`gitoodo satellite
/// --restart-idle` there): a service that runs another build and no worker ends, and the
/// installed build starts. Running workers are never stopped.
///
/// # Errors
/// [`HostErrorKind::Unreachable`], or [`HostErrorKind::CommandFailed`] when the installed
/// binary there cannot do it (an older build).
pub async fn restart_idle(tools: &Tools, link: &Link) -> Result<Restart, HostError> {
    let link = &crate::last_address::reach(&tools.ssh, link).await;
    let out = step(
        &tools.ssh,
        &ssh_exec_args(link, &restart_idle_command(link.shell)),
        &link.env(),
        HostErrorKind::Unreachable,
    )
    .await?;
    Ok(match parse_restart(&out) {
        Some("busy") => Restart::Busy,
        Some("unsupported") => Restart::Pending,
        Some(_) => Restart::Current,
        None => {
            return Err(HostError::new(
                HostErrorKind::CommandFailed,
                format!("{} did not report its restart", link.target),
            ));
        }
    })
}

/// After a binary was installed: the service takes up the new build when it is idle
/// ([`restart_idle`]), then the handshake reports the state. A service still busy with workers
/// says so in the state's message instead of looking like a failed install.
pub(crate) async fn take_over(tools: &Tools, link: &Link) -> HostState {
    let restart = restart_idle(tools, link).await;
    if let Err(err) = &restart {
        tracing::warn!(event = "satellite.restart_failed", host = %link.target, error = %err, "the satellite service was not restarted");
    }
    let state = probe(tools, link).await;
    match (state, restart) {
        (HostState::VersionMismatch { version, facts, .. }, Ok(Restart::Busy)) => {
            HostState::VersionMismatch {
                version,
                facts,
                message: format!(
                    "Gitoodo was updated on {}; its service keeps the previous build until the workers running there are done, then takes up the new one by itself",
                    link.target
                ),
                updating: true,
            }
        }
        (HostState::VersionMismatch { version, facts, .. }, Ok(Restart::Pending)) => {
            HostState::VersionMismatch {
                version,
                facts,
                message: format!(
                    "Gitoodo was updated on {}; its older service takes up the new build once it ends (restart that computer or end gitoodo.exe there)",
                    link.target
                ),
                updating: true,
            }
        }
        (state, _) => state,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handshake_results_map_to_states() {
        let facts = HostFacts {
            os: "linux".into(),
            cores: 8,
            free_memory_mb: 4096,
            workers: 2,
            commit: Some("c".repeat(40)),
            ..HostFacts::default()
        };
        // Same version, another build: offered as an update like another version.
        let outdated = HostFacts {
            outdated: Some("outdated build: box runs another build".into()),
            ..facts.clone()
        };
        assert_eq!(
            HostState::from_handshake(Ok(outdated)),
            HostState::VersionMismatch {
                version: crate::version().into(),
                message: "outdated build: box runs another build".into(),
                updating: false,
                facts: Some(MachineFacts {
                    os: "linux".into(),
                    cores: 8,
                    free_memory_mb: 4096,
                    workers: 2,
                    commit: Some("c".repeat(40)),
                }),
            }
        );
        // Updated already; the service there waits for its workers.
        let waiting = HostFacts {
            outdated: Some("outdated build".into()),
            updating: true,
            ..facts.clone()
        };
        assert!(matches!(
            HostState::from_handshake(Ok(waiting)),
            HostState::VersionMismatch { updating: true, .. }
        ));
        assert_eq!(
            HostState::from_handshake(Ok(facts)),
            HostState::Online {
                version: crate::version().into(),
                os: "linux".into(),
                cores: 8,
                free_memory_mb: 4096,
                workers: 2,
                commit: Some("c".repeat(40)),
            }
        );
        // Another system behind this build's commit: offered as an update that runs by
        // itself (#1465), the facts stay visible.
        let behind = HostFacts {
            outdated: Some("outdated build: hp runs gitoodo 0.1.0 from dddddddddddd".into()),
            updating: true,
            ..HostFacts::default()
        };
        assert!(matches!(
            HostState::from_handshake(Ok(behind)),
            HostState::VersionMismatch { updating: true, message, facts: Some(_), .. }
                if message.contains("dddddddddddd")
        ));
        assert_eq!(
            HostState::from_handshake(Err(HelloError::Mismatch {
                remote: "0.0.1".into(),
                message: "older".into(),
                updating: false,
            })),
            HostState::VersionMismatch {
                version: "0.0.1".into(),
                message: "older".into(),
                updating: false,
                facts: None,
            }
        );
        assert!(matches!(
            HostState::from_handshake(Err(HelloError::Start("no ssh".into()))),
            HostState::Unreachable { cause: None, .. }
        ));
        assert_eq!(
            HostState::from_handshake(Err(HelloError::Unreachable {
                cause: crate::ssh_failure::Cause::NoAnswer,
                message: "down".into(),
            })),
            HostState::Unreachable {
                message: "down".into(),
                cause: Some(crate::ssh_failure::Cause::NoAnswer),
            }
        );
        assert!(matches!(
            HostState::from_handshake(Err(HelloError::NotStarted("x".into()))),
            HostState::Protocol { .. }
        ));
        assert!(matches!(
            HostState::from_handshake(Err(HelloError::Protocol("x".into()))),
            HostState::Protocol { .. }
        ));
    }

    #[test]
    fn wire_names_are_stable() {
        let kinds = [
            HostErrorKind::ToolMissing,
            HostErrorKind::Unreachable,
            HostErrorKind::PlatformMismatch,
            HostErrorKind::BinaryMissing,
            HostErrorKind::UploadFailed,
            HostErrorKind::ChecksumMismatch,
            HostErrorKind::ActivateFailed,
            HostErrorKind::NoBuild,
            HostErrorKind::DownloadFailed,
            HostErrorKind::NoToolchain,
            HostErrorKind::BuildFailed,
            HostErrorKind::NoSource,
        ];
        for kind in kinds {
            assert_eq!(
                serde_json::to_value(kind).unwrap(),
                serde_json::json!(kind.as_str())
            );
        }
        let state = serde_json::to_value(HostState::Unreachable {
            message: "m".into(),
            cause: None,
        })
        .unwrap();
        assert_eq!(
            state,
            serde_json::json!({ "state": "unreachable", "message": "m" })
        );
        let state = serde_json::to_value(HostState::Unreachable {
            message: "m".into(),
            cause: Some(crate::ssh_failure::Cause::SshClosed),
        })
        .unwrap();
        assert_eq!(
            state,
            serde_json::json!({ "state": "unreachable", "message": "m", "cause": "ssh_closed" })
        );
    }

    #[cfg(unix)]
    mod install_steps {
        use super::super::*;
        use std::os::unix::fs::PermissionsExt;
        use std::path::PathBuf;

        fn local_uname() -> String {
            let os = if std::env::consts::OS == "macos" {
                "Darwin"
            } else {
                "Linux"
            };
            let arch = match std::env::consts::ARCH {
                "aarch64" => "arm64",
                other => other,
            };
            format!("{os} {arch}")
        }

        fn script(dir: &Path, name: &str, body: &str) -> String {
            let path = dir.join(name);
            std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            path.display().to_string()
        }

        /// Fake `ssh` and `scp` that record what ran on the "host" as marker files in `dir`.
        fn fake_tools(dir: &Path, uname: &str, remote_hash: &str, scp_ok: bool) -> Tools {
            let d = dir.display();
            let ssh = script(
                dir,
                "ssh",
                &format!(
                    r#"for last in "$@"; do :; done
case "$last" in
  s=*) echo "{uname}" ;;
  "mkdir -p "*) : ;;
  f=*) echo "{remote_hash}  .local/bin/gitoodo.upload" ;;
  "rm -f "*) touch "{d}/removed" ;;
  chmod*) touch "{d}/activated" ;;
  *) exit 1 ;;
esac"#
                ),
            );
            let scp = script(
                dir,
                "scp",
                if scp_ok {
                    "exit 0"
                } else {
                    "echo 'permission denied' >&2; exit 1"
                },
            );
            Tools { ssh, scp }
        }

        fn binary(dir: &Path) -> (PathBuf, String) {
            let path = dir.join("gitoodo-bin");
            std::fs::write(&path, b"binary").unwrap();
            (path, sha256_hex(b"binary"))
        }

        /// #958: `ssh`'s own failure (255) is "unreachable"; a bridge that did not start on a
        /// reached machine is not.
        #[tokio::test]
        async fn only_an_ssh_failure_is_unreachable() {
            let dir = tempfile::tempdir().unwrap();
            for (code, unreachable) in [(255, true), (127, false)] {
                let ssh = script(dir.path(), &format!("ssh{code}"), &format!("exit {code}"));
                let tools = Tools {
                    ssh,
                    scp: "scp".into(),
                };
                let state = probe(&tools, &Link::key("me@box")).await;
                assert_eq!(
                    matches!(state, HostState::Unreachable { .. }),
                    unreachable,
                    "{code}: {state:?}"
                );
            }
        }

        /// #957: "Check again" asks for the shell, then runs the check written for it.
        #[tokio::test]
        async fn a_saved_machine_is_checked_again() {
            let dir = tempfile::tempdir().unwrap();
            let ssh = script(
                dir.path(),
                "ssh",
                r#"for last in "$@"; do :; done
case "$last" in
  "echo gitoodo-shell"*) printf 'gitoodo-shell\n%%OS%%\nDesktop\n' ;;
  powershell*) printf 'os=Windows x86_64\ncores=8\ngit=C:/git.exe\nagent.codex=C:/codex.cmd\nversion.codex=codex-cli 0.1\nlogin.codex=yes\n' ;;
  *) exit 1 ;;
esac"#,
            );
            let tools = Tools {
                ssh,
                scp: "scp".into(),
            };
            let report = machine_check(&tools, &Link::key("me@pc")).await.unwrap();
            assert_eq!(report.shell, RemoteShell::PowerShell);
            assert_eq!(report.cores, Some(8));
            let ready: Vec<_> = report.agents.iter().filter(|a| a.ready).collect();
            assert_eq!(ready.len(), 1);
            assert_eq!(ready[0].version.as_deref(), Some("codex-cli 0.1"));

            let failing = script(dir.path(), "ssh-fail", "echo 'denied' >&2; exit 1");
            let tools = Tools {
                ssh: failing,
                scp: "scp".into(),
            };
            let err = machine_check(&tools, &Link::key("me@pc"))
                .await
                .unwrap_err();
            assert_eq!(err.kind, HostErrorKind::CommandFailed, "{err:?}");
        }

        #[tokio::test]
        async fn verified_copy_is_activated_and_checked() {
            let dir = tempfile::tempdir().unwrap();
            let (bin, hash) = binary(dir.path());
            let tools = fake_tools(dir.path(), &local_uname(), &hash, true);
            let state = install(&tools, &Link::key("me@box"), &bin).await.unwrap();
            assert!(dir.path().join("activated").exists());
            // The fake host has no `gitoodo satellite`, so the closing handshake fails – after a
            // working connection, so it is not "unreachable" (#958).
            assert!(
                matches!(&state, HostState::Protocol { message } if message.contains("did not start")),
                "{state:?}"
            );
        }

        #[tokio::test]
        async fn each_failed_step_is_named() {
            let dir = tempfile::tempdir().unwrap();
            let (bin, hash) = binary(dir.path());
            let uname = local_uname();

            let tools = fake_tools(dir.path(), "Plan9 mips", &hash, true);
            let err = install(&tools, &Link::key("me@box"), &bin)
                .await
                .unwrap_err();
            assert_eq!(err.kind, HostErrorKind::PlatformMismatch);

            let tools = fake_tools(dir.path(), &uname, &hash, false);
            let err = install(&tools, &Link::key("me@box"), &bin)
                .await
                .unwrap_err();
            assert_eq!(err.kind, HostErrorKind::UploadFailed);
            assert!(err.message.contains("permission denied"));

            let tools = fake_tools(dir.path(), &uname, &"0".repeat(64), true);
            let err = install(&tools, &Link::key("me@box"), &bin)
                .await
                .unwrap_err();
            assert_eq!(err.kind, HostErrorKind::ChecksumMismatch);
            assert!(dir.path().join("removed").exists());
            assert!(!dir.path().join("activated").exists());

            let err = install(&tools, &Link::key("me@box"), &dir.path().join("missing"))
                .await
                .unwrap_err();
            assert_eq!(err.kind, HostErrorKind::BinaryMissing);

            let missing = Tools {
                ssh: dir.path().join("no-ssh").display().to_string(),
                scp: tools.scp.clone(),
            };
            let err = install(&missing, &Link::key("me@box"), &bin)
                .await
                .unwrap_err();
            assert_eq!(err.kind, HostErrorKind::ToolMissing);
        }
    }
}
